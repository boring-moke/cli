//! Native public-client device authorization. Credentials never enter returned JSON.
use crate::{
    paths::Layout,
    store::{self, Session, Store},
};
use anyhow::{Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::Jwk};
use reqwest::blocking::Client;
use serde_json::{Value, json};
use sha2::{Digest, Sha384};
use std::io::Read;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

const MAX_RESPONSE: usize = 1024 * 1024;
const MAX_TOKEN: usize = 64 * 1024;
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const CANCELLED: &str =
    "Authentication cancelled locally; provider authorization may remain active.";
struct AuthLock(std::fs::File);
impl Drop for AuthLock {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.0);
    }
}
fn auth_lock(layout: &Layout) -> Result<AuthLock> {
    std::fs::create_dir_all(&layout.data_root)
        .map_err(|_| anyhow!("Cannot open the authentication data directory"))?;
    let path = layout.data_root.join("auth-exchange.lock");
    if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink() || !m.is_file()) {
        bail!("Authentication lock is not a regular file");
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(path)
        .map_err(|_| anyhow!("Cannot open the authentication exchange lock"))?;
    fs2::FileExt::try_lock_exclusive(&file)
        .map_err(|_| anyhow!("Another authentication exchange is active; wait for it to finish"))?;
    Ok(AuthLock(file))
}

pub struct LoginOptions {
    pub endpoint: Option<String>,
    pub client_id: Option<String>,
    pub resources: Vec<String>,
    pub scopes: Vec<String>,
    pub timeout: Duration,
    pub no_browser: bool,
}
fn now() -> Result<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| anyhow!("System clock is invalid"))?
        .as_secs()
        .try_into()
        .map_err(|_| anyhow!("System clock is invalid"))
}
fn check(cancel: &AtomicBool, deadline: Instant) -> Result<()> {
    if cancel.load(Ordering::SeqCst) {
        bail!(CANCELLED);
    }
    if Instant::now() >= deadline {
        bail!("Authentication timed out; no authorization completion was assumed.");
    }
    Ok(())
}
fn pause(duration: Duration, cancel: &AtomicBool, deadline: Instant) -> Result<()> {
    let until = Instant::now()
        .checked_add(duration)
        .ok_or_else(|| anyhow!("Invalid polling interval"))?;
    loop {
        check(cancel, deadline)?;
        let current = Instant::now();
        if current >= until {
            return Ok(());
        }
        std::thread::sleep(
            until
                .saturating_duration_since(current)
                .min(deadline.saturating_duration_since(current))
                .min(Duration::from_millis(100)),
        );
    }
}
fn text(value: &Value, key: &str, max: usize) -> Result<String> {
    let value = value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Identity provider response is missing a required field"))?;
    if value.is_empty() || value.len() > max || value.chars().any(char::is_control) {
        bail!("Identity provider returned an invalid field");
    }
    Ok(value.to_owned())
}
fn https(value: &str, query: bool) -> Result<Url> {
    if value.chars().any(char::is_control) {
        bail!("Identity provider URL is invalid");
    }
    let url = Url::parse(value).map_err(|_| anyhow!("Identity provider URL is invalid"))?;
    let authority = value
        .split_once("://")
        .map(|(_, tail)| tail.split(['/', '?', '#']).next().unwrap_or(""));
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || authority.is_some_and(|s| s.contains('@'))
        || url.fragment().is_some()
        || (!query && url.query().is_some())
    {
        bail!("Identity provider URLs must use HTTPS without credentials or fragments");
    }
    Ok(url)
}
fn endpoint(value: &str) -> Result<String> {
    Ok(https(value, false)?
        .as_str()
        .trim_end_matches('/')
        .to_owned())
}
fn trusted_url(value: &str, origin: &Url, query: bool) -> Result<Url> {
    let value = https(value, query)?;
    if value.origin() != origin.origin() {
        bail!("Identity provider attempted to use an endpoint on another origin");
    }
    Ok(value)
}
fn resource(value: &str) -> Result<String> {
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.len() > 8192 || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("Resource must be an absolute URI without whitespace");
    }
    let u = Url::parse(value).map_err(|_| anyhow!("Resource must be an absolute URI"))?;
    if u.fragment().is_some() {
        bail!("Resource URI must not contain a fragment");
    }
    Ok(value.to_owned())
}
fn resources(layout: &Layout, supplied: &[String]) -> Result<Vec<String>> {
    let supplied = if supplied.is_empty() {
        layout
            .logto_resource
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    } else {
        supplied.to_vec()
    };
    let mut output = Vec::new();
    for value in supplied {
        let value = resource(&value)?;
        if !value.is_empty() && !output.contains(&value) {
            output.push(value);
        }
    }
    Ok(output)
}
fn scopes(supplied: &[String]) -> Result<String> {
    let mut output = vec![
        "openid".to_owned(),
        "profile".to_owned(),
        "offline_access".to_owned(),
    ];
    for group in supplied {
        if group.len() > 8192 || group.chars().any(char::is_control) {
            bail!("Scope contains invalid characters");
        }
        for scope in group.split_whitespace() {
            if !output.iter().any(|s| s == scope) {
                output.push(scope.to_owned());
            }
        }
    }
    Ok(output.join(" "))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Method {
    Get,
    Post,
}
struct Response {
    status: u16,
    value: Value,
}
trait Network {
    fn request(
        &mut self,
        method: Method,
        url: &Url,
        form: &[(String, String)],
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<Response>;
    fn wait(&mut self, duration: Duration, cancel: &AtomicBool, deadline: Instant) -> Result<()> {
        pause(duration, cancel, deadline)
    }
}
struct Http {
    client: Client,
}
impl Http {
    fn new() -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(15))
                .build()
                .map_err(|_| anyhow!("Cannot initialize the authentication HTTP client"))?,
        })
    }
}
impl Network for Http {
    fn request(
        &mut self,
        method: Method,
        url: &Url,
        form: &[(String, String)],
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<Response> {
        check(cancel, deadline)?;
        let timeout = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(15));
        let builder = if method == Method::Get {
            self.client.get(url.clone())
        } else {
            self.client.post(url.clone()).form(form)
        };
        let mut response=builder.timeout(timeout).send().map_err(|_|anyhow!("Authentication response was not received. Side-effecting token requests are not automatically retried."))?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            bail!("Authentication HTTP redirects are not accepted");
        }
        if response
            .content_length()
            .is_some_and(|size| size > MAX_RESPONSE as u64)
        {
            bail!("Identity provider response exceeds the size limit");
        }
        let mut bytes = Vec::new();
        let mut part = [0u8; 16384];
        loop {
            check(cancel, deadline)?;
            let count = response
                .read(&mut part)
                .map_err(|_| anyhow!("Cannot read the identity provider response"))?;
            if count == 0 {
                break;
            }
            if bytes.len() + count > MAX_RESPONSE {
                bail!("Identity provider response exceeds the size limit");
            }
            bytes.extend_from_slice(&part[..count]);
        }
        check(cancel, deadline)?;
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .map_err(|_| anyhow!("Identity provider response is not valid JSON"))?
        };
        Ok(Response { status, value })
    }
}
struct Provider {
    issuer: String,
    origin: Url,
    device: Url,
    token: Url,
    jwks: Url,
    revocation: Option<Url>,
}
fn discovery(
    net: &mut impl Network,
    base: &str,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<Provider> {
    let base = endpoint(base)?;
    let origin = https(&base, false)?;
    let expected = format!("{base}/oidc");
    let url = https(
        &format!("{expected}/.well-known/openid-configuration"),
        false,
    )?;
    let response = net.request(Method::Get, &url, &[], cancel, deadline)?;
    if response.status != 200 || !response.value.is_object() {
        bail!("Cannot obtain identity provider discovery metadata");
    }
    let value = response.value;
    let issuer = text(&value, "issuer", 8192)?;
    if issuer != expected {
        bail!("Identity provider issuer does not match the configured issuer");
    }
    trusted_url(&issuer, &origin, false)?;
    let algorithms = value
        .get("id_token_signing_alg_values_supported")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("Discovery metadata has no signing algorithms"))?;
    if !algorithms.iter().any(|a| a.as_str() == Some("ES384")) {
        bail!("The identity provider does not support the allowed ES384 signature algorithm");
    }
    let device = trusted_url(
        &text(&value, "device_authorization_endpoint", 8192)?,
        &origin,
        false,
    )?;
    let token = trusted_url(&text(&value, "token_endpoint", 8192)?, &origin, false)?;
    let jwks = trusted_url(&text(&value, "jwks_uri", 8192)?, &origin, false)?;
    let revocation = value
        .get("revocation_endpoint")
        .map(|v| {
            v.as_str()
                .ok_or_else(|| anyhow!("Invalid revocation endpoint"))
                .and_then(|u| trusted_url(u, &origin, false))
        })
        .transpose()?;
    Ok(Provider {
        issuer,
        origin,
        device,
        token,
        jwks,
        revocation,
    })
}
fn jwks(
    net: &mut impl Network,
    p: &Provider,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<Value> {
    let response = net.request(Method::Get, &p.jwks, &[], cancel, deadline)?;
    if response.status != 200
        || response
            .value
            .get("keys")
            .and_then(Value::as_array)
            .is_none_or(|keys| keys.is_empty() || keys.len() > 100)
    {
        bail!("Cannot obtain the trusted signing keys");
    }
    Ok(response.value)
}

fn verified(
    token: &str,
    keys: &Value,
    issuer: &str,
    audience: &str,
    subject: Option<&str>,
) -> Result<Value> {
    if token.len() > MAX_TOKEN {
        bail!("JWT exceeds the size limit");
    }
    let header = decode_header(token).map_err(|_| anyhow!("JWT header is invalid"))?;
    if header.alg != Algorithm::ES384 {
        bail!("JWT signature algorithm is not allowed");
    }
    let kid = header
        .kid
        .filter(|k| !k.is_empty() && k.len() <= 256)
        .ok_or_else(|| anyhow!("JWT has no valid signing-key identifier"))?;
    let matching: Vec<&Value> = keys["keys"]
        .as_array()
        .ok_or_else(|| anyhow!("Trusted JWKS is invalid"))?
        .iter()
        .filter(|key| key["kid"].as_str() == Some(&kid))
        .collect();
    if matching.len() != 1 {
        bail!("JWT signing key is unknown or ambiguous");
    }
    let key = matching[0];
    if key["kty"] != "EC"
        || key["crv"] != "P-384"
        || key.get("alg").is_some_and(|v| v != "ES384")
        || key.get("use").is_some_and(|v| v != "sig")
        || key.get("key_ops").is_some_and(|v| {
            !v.as_array()
                .is_some_and(|a| a.iter().any(|v| v == "verify"))
        })
    {
        bail!("JWT signing-key metadata is not suitable for verification");
    }
    let jwk: Jwk = serde_json::from_value(key.clone())
        .map_err(|_| anyhow!("Trusted signing key is malformed"))?;
    let decoding =
        DecodingKey::from_jwk(&jwk).map_err(|_| anyhow!("Cannot read the trusted signing key"))?;
    let mut validation = Validation::new(Algorithm::ES384);
    validation.set_issuer(&[issuer]);
    validation.set_audience(&[audience]);
    validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    validation.validate_nbf = true;
    validation.leeway = 30;
    let claims = decode::<Value>(token, &decoding, &validation)
        .map_err(|_| anyhow!("JWT signature, issuer, audience or expiry validation failed"))?
        .claims;
    let exact = claims["aud"].as_str() == Some(audience)
        || claims["aud"]
            .as_array()
            .is_some_and(|a| a.len() == 1 && a[0].as_str() == Some(audience));
    if !exact {
        bail!("JWT audience must exactly match the requested audience");
    }
    let current = now()?;
    let issued = claims["iat"]
        .as_i64()
        .filter(|iat| *iat > 0 && *iat <= current + 30)
        .ok_or_else(|| anyhow!("JWT issued-at claim is missing or in the future"))?;
    let expires = claims["exp"]
        .as_i64()
        .filter(|exp| *exp > issued)
        .ok_or_else(|| anyhow!("JWT expiry claim is invalid"))?;
    if expires <= current {
        bail!("JWT has expired");
    }
    let sub = claims["sub"]
        .as_str()
        .filter(|sub| !sub.is_empty() && sub.len() <= 1024)
        .ok_or_else(|| anyhow!("JWT subject is invalid"))?;
    if subject.is_some_and(|expected| expected != sub) {
        bail!("JWT subject changed unexpectedly");
    }
    Ok(claims)
}
fn verify_id(
    id: &str,
    access: &str,
    keys: &Value,
    p: &Provider,
    client: &str,
    subject: Option<&str>,
) -> Result<Value> {
    let claims = verified(id, keys, &p.issuer, client, subject)?;
    if let Some(hash) = claims.get("at_hash") {
        let digest = Sha384::digest(access.as_bytes());
        let expected = URL_SAFE_NO_PAD.encode(&digest[..digest.len() / 2]);
        if hash.as_str() != Some(&expected) {
            bail!("ID token access-token hash does not match");
        }
    }
    Ok(claims)
}
type TokenValues = (String, Option<String>, Option<String>, i64, String);
fn token_values(value: &Value) -> Result<TokenValues> {
    if value["token_type"]
        .as_str()
        .is_none_or(|v| !v.eq_ignore_ascii_case("Bearer"))
    {
        bail!("Identity provider returned an unsupported token type");
    }
    let access = text(value, "access_token", MAX_TOKEN)?;
    let optional = |key: &str| {
        value
            .get(key)
            .map(|v| {
                v.as_str()
                    .filter(|s| {
                        !s.is_empty() && s.len() <= MAX_TOKEN && !s.chars().any(char::is_control)
                    })
                    .map(str::to_owned)
                    .ok_or_else(|| anyhow!("Identity provider returned an invalid token field"))
            })
            .transpose()
    };
    let refresh = optional("refresh_token")?;
    let id = optional("id_token")?;
    let seconds = value["expires_in"]
        .as_u64()
        .filter(|v| *v > 0)
        .ok_or_else(|| anyhow!("Token lifetime is missing or invalid"))?;
    let expires = now()?
        .checked_add(
            seconds
                .try_into()
                .map_err(|_| anyhow!("Token lifetime is invalid"))?,
        )
        .ok_or_else(|| anyhow!("Token lifetime is invalid"))?;
    let scope = value
        .get("scope")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if scope.len() > 16384 || scope.chars().any(char::is_control) {
        bail!("Token scope is invalid");
    }
    Ok((access, refresh, id, expires, scope))
}
fn public(session: &Session, status: &str) -> Value {
    json!({"status":status,"issuer":session.issuer,"client_id":session.client_id,"resource":session.resource,"expires_at":session.expires_at,"scope":session.scope,"subject":session.subject,"refresh_available":session.refresh_token.is_some()})
}

fn exchange(
    net: &mut impl Network,
    p: &Provider,
    keys: &Value,
    session: &Session,
    target: &str,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<Session> {
    let rt = session
        .refresh_token
        .as_ref()
        .ok_or_else(|| anyhow!("No refresh token is stored; sign in again"))?;
    let mut form = vec![
        ("client_id".into(), session.client_id.clone()),
        ("grant_type".into(), "refresh_token".into()),
        ("refresh_token".into(), rt.clone()),
    ];
    if !target.is_empty() {
        form.push(("resource".into(), target.to_owned()));
    }
    let response = net.request(Method::Post, &p.token, &form, cancel, deadline)?;
    if response.status != 200 || response.value.get("error").is_some() {
        bail!("Refresh was rejected or incomplete; no automatic refresh retry was performed");
    }
    let (access, refresh, id, mut expires, scope) = token_values(&response.value)?;
    if !target.is_empty() {
        let claims = verified(&access, keys, &p.issuer, target, session.subject.as_deref())?;
        expires = expires.min(claims["exp"].as_i64().unwrap());
    }
    let mut subject = session.subject.clone();
    if let Some(id) = &id {
        let claims = verify_id(id, &access, keys, p, &session.client_id, subject.as_deref())?;
        subject = claims["sub"].as_str().map(str::to_owned);
    }
    Ok(Session {
        issuer: session.issuer.clone(),
        client_id: session.client_id.clone(),
        resource: target.to_owned(),
        access_token: access,
        refresh_token: refresh.or_else(|| session.refresh_token.clone()),
        id_token: id.or_else(|| session.id_token.clone()),
        expires_at: expires,
        scope: if scope.is_empty() {
            session.scope.clone()
        } else {
            scope
        },
        subject,
    })
}
fn login_inner(
    layout: &Layout,
    options: LoginOptions,
    cancel: Arc<AtomicBool>,
    net: &mut impl Network,
    present: &mut impl FnMut(&str, &str, bool),
) -> Result<Value> {
    if options.timeout.is_zero() {
        bail!("Login timeout must be positive");
    }
    let deadline = Instant::now()
        .checked_add(options.timeout)
        .ok_or_else(|| anyhow!("Invalid login timeout"))?;
    let base = options
        .endpoint
        .as_deref()
        .unwrap_or(&layout.logto_endpoint);
    let client = options
        .client_id
        .as_deref()
        .unwrap_or(&layout.logto_client_id)
        .trim()
        .to_owned();
    if client.is_empty()
        || client.len() > 1024
        || client.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        bail!("Configure a valid public Native application client ID");
    }
    let targets = resources(layout, &options.resources)?;
    let scope = scopes(&options.scopes)?;
    let provider = discovery(net, base, &cancel, deadline)?;
    // Keep the database lifecycle guard for the whole device grant, so a clear or
    // restore cannot be followed by an old in-flight login writing tokens back.
    let _guard = auth_lock(layout)?;
    let store = Store::open(&layout.data_root)?;
    let mut form = vec![
        ("client_id".into(), client.clone()),
        ("scope".into(), scope.clone()),
    ];
    for target in &targets {
        form.push(("resource".into(), target.clone()));
    }
    let response = net.request(Method::Post, &provider.device, &form, &cancel, deadline)?;
    if response.status != 200 {
        bail!(
            "Device authorization was rejected; check the Native application and enabled device flow"
        );
    }
    let code = text(&response.value, "device_code", 4096)?;
    let user_code = text(&response.value, "user_code", 128)?;
    let verification = trusted_url(
        &text(&response.value, "verification_uri", 8192)?,
        &provider.origin,
        true,
    )?;
    let complete = response
        .value
        .get("verification_uri_complete")
        .map(|v| {
            v.as_str()
                .ok_or_else(|| anyhow!("Invalid verification URL"))
                .and_then(|s| trusted_url(s, &provider.origin, true))
        })
        .transpose()?;
    let seconds = response.value["expires_in"]
        .as_u64()
        .filter(|v| *v > 0)
        .ok_or_else(|| anyhow!("Device authorization expiry is invalid"))?;
    let device_deadline = Instant::now()
        .checked_add(Duration::from_secs(seconds))
        .ok_or_else(|| anyhow!("Device authorization expiry is invalid"))?
        .min(deadline);
    let mut interval = Duration::from_secs(
        response
            .value
            .get("interval")
            .and_then(Value::as_u64)
            .unwrap_or(5)
            .max(5),
    );
    present(
        &user_code,
        complete.as_ref().unwrap_or(&verification).as_str(),
        options.no_browser,
    );
    let target = targets.first().map(String::as_str).unwrap_or("");
    let token = loop {
        net.wait(interval, &cancel, device_deadline)?;
        check(&cancel, device_deadline)?;
        let mut poll = vec![
            ("client_id".into(), client.clone()),
            ("grant_type".into(), DEVICE_GRANT.into()),
            ("device_code".into(), code.clone()),
        ];
        if !target.is_empty() {
            poll.push(("resource".into(), target.to_owned()));
        }
        let response = net.request(
            Method::Post,
            &provider.token,
            &poll,
            &cancel,
            device_deadline,
        )?;
        match response.value.get("error").and_then(Value::as_str) {
            Some("authorization_pending") => continue,
            Some("slow_down") => {
                interval = interval
                    .checked_add(Duration::from_secs(5))
                    .ok_or_else(|| anyhow!("Polling interval is invalid"))?;
                continue;
            }
            Some("expired_token") => bail!("Device authorization expired; start login again"),
            Some("access_denied") => bail!("Device authorization was denied"),
            Some(_) => bail!("Device token request was rejected"),
            None if response.status == 200 => break response.value,
            _ => bail!("Device token request failed"),
        }
    };
    let keys = jwks(net, &provider, &cancel, deadline)?;
    let (access, refresh, id, mut expires, returned_scope) = token_values(&token)?;
    let id =
        id.ok_or_else(|| anyhow!("No ID token was returned for the requested OpenID login"))?;
    let claims = verify_id(&id, &access, &keys, &provider, &client, None)?;
    let subject = claims["sub"].as_str().map(str::to_owned);
    let initial_resource = if target.is_empty() {
        String::new()
    } else if access.split('.').count() == 3 {
        let claims = verified(&access, &keys, &provider.issuer, target, subject.as_deref())?;
        expires = expires.min(claims["exp"].as_i64().unwrap());
        target.to_owned()
    } else {
        String::new()
    };
    let mut session = Session {
        issuer: provider.issuer.clone(),
        client_id: client,
        resource: initial_resource,
        access_token: access,
        refresh_token: refresh,
        id_token: Some(id),
        expires_at: expires,
        scope: if returned_scope.is_empty() {
            scope
        } else {
            returned_scope
        },
        subject,
    };
    store.save_session(&session)?;
    if !target.is_empty() && session.resource != target {
        session = exchange(net, &provider, &keys, &session, target, &cancel, deadline)?;
        store.save_session(&session)?;
    }
    Ok(public(&session, "authenticated"))
}
fn open_browser(link: &str) {
    let mut command = if cfg!(windows) {
        let mut c = std::process::Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else {
        std::process::Command::new("xdg-open")
    };
    command
        .arg(link)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    if let Ok(mut child) = command.spawn() {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}
pub fn login(layout: &Layout, options: LoginOptions, cancel: Arc<AtomicBool>) -> Result<Value> {
    login_inner(
        layout,
        options,
        cancel,
        &mut Http::new()?,
        &mut |code, link, no_browser| {
            eprintln!(
                "Open this verification URL: {link}\nUser code: {code}\nComplete sign-in in the browser. Tokens will not be printed."
            );
            if !no_browser {
                open_browser(link);
            }
        },
    )
}
pub fn status(layout: &Layout) -> Result<Value> {
    let metadata = store::status(&layout.data_root)?;
    let present = metadata["session_present"].as_bool().unwrap_or(false);
    let expires = metadata
        .pointer("/session/expires_at")
        .and_then(Value::as_i64);
    Ok(
        json!({"status":if !present{"not-authenticated"}else if expires.is_some_and(|t|now().is_ok_and(|now|t<=now)){"expired"}else{"authenticated"},"session_present":present,"session":metadata.get("session").cloned().unwrap_or(Value::Null),"database":metadata["database"]}),
    )
}
pub fn refresh(layout: &Layout, target: Option<&str>, cancel: Arc<AtomicBool>) -> Result<Value> {
    refresh_inner(layout, target, cancel, &mut Http::new()?)
}
fn refresh_inner(
    layout: &Layout,
    target: Option<&str>,
    cancel: Arc<AtomicBool>,
    net: &mut impl Network,
) -> Result<Value> {
    let metadata = store::status(&layout.data_root)?;
    if metadata["session_present"] != true {
        bail!("No saved session; sign in first");
    }
    let _guard = auth_lock(layout)?;
    let store = Store::open(&layout.data_root)?;
    let session = store
        .load_session()?
        .ok_or_else(|| anyhow!("No saved session; sign in first"))?;
    if layout.logto_client_id.trim() != session.client_id {
        bail!("Configured client ID differs from the saved session; no refresh token was sent");
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    let provider = discovery(net, &layout.logto_endpoint, &cancel, deadline)?;
    if provider.issuer != session.issuer {
        bail!("Configured issuer differs from the saved session; no refresh token was sent");
    }
    let keys = jwks(net, &provider, &cancel, deadline)?;
    let configured = resources(layout, &[])?;
    let target = resource(target.unwrap_or_else(|| {
        if session.resource.is_empty() {
            configured.first().map(String::as_str).unwrap_or("")
        } else {
            &session.resource
        }
    }))?;
    let updated = exchange(net, &provider, &keys, &session, &target, &cancel, deadline)?;
    store.save_session(&updated)?;
    Ok(public(&updated, "refreshed"))
}
pub fn logout(layout: &Layout, local_only: bool) -> Result<Value> {
    logout_inner(layout, local_only, &mut Http::new()?)
}
fn logout_inner(layout: &Layout, local_only: bool, net: &mut impl Network) -> Result<Value> {
    let metadata = store::status(&layout.data_root)?;
    if metadata["session_present"] != true {
        return Ok(
            json!({"status":"logged-out","local_deleted":false,"remote_revocation":"not-needed"}),
        );
    }
    let _guard = auth_lock(layout)?;
    let store = Store::open(&layout.data_root)?;
    let session = store
        .load_session()?
        .ok_or_else(|| anyhow!("Saved session is unavailable"))?;
    if !local_only {
        if layout.logto_client_id.trim() != session.client_id {
            bail!("Configured client ID differs from the saved session; no token was sent");
        }
        let cancel = AtomicBool::new(false);
        let deadline = Instant::now() + Duration::from_secs(30);
        let provider = discovery(net, &layout.logto_endpoint, &cancel, deadline)?;
        if provider.issuer != session.issuer {
            bail!("Configured issuer differs from the saved session; no token was sent");
        }
        let url=provider.revocation.as_ref().ok_or_else(||anyhow!("Provider has no revocation endpoint; use --local-only to remove just the local session"))?;
        let token = session.refresh_token.as_ref().ok_or_else(|| {
            anyhow!("No refresh token is stored; use --local-only to remove just the local session")
        })?;
        let form = vec![
            ("client_id".into(), session.client_id.clone()),
            ("token".into(), token.clone()),
            ("token_type_hint".into(), "refresh_token".into()),
        ];
        let response = net.request(Method::Post, url, &form, &cancel, deadline)?;
        if !(200..300).contains(&response.status) {
            bail!("Remote revocation did not succeed; the local session was retained");
        }
    }
    store.delete_session()?;
    Ok(
        json!({"status":"logged-out","local_deleted":true,"remote_revocation":if local_only{"not-requested"}else{"confirmed"}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::STANDARD;
    use jsonwebtoken::{EncodingKey, Header, encode};
    use std::collections::VecDeque;
    // Fixed, public jwt.io demonstration key from jsonwebtoken's ES384 test fixture.
    const DER: &str = "MIG2AgEAMBAGByqGSM49AgEGBSuBBAAiBIGeMIGbAgEBBDCAHpFQ62QnGCEvYh/pE9QmR1C9aLcDItRbslbmhen/h1tt8AyMhskeenT+rAyyPhGhZANiAAQLW5ZJePZzMIPAxMtZXkEWbDF0zo9f2n4+T1h/2sh/fviblc/VTyrv10GEtIi5qiOy85Pf1RRw8lE5IPUWpgu553SteKigiKLUPeNpbqmYZUkWGh3MLfVzLmx85ii2vMU=";
    fn key() -> EncodingKey {
        EncodingKey::from_ec_der(&STANDARD.decode(DER).unwrap())
    }
    fn keys() -> Value {
        let mut value =
            serde_json::to_value(Jwk::from_encoding_key(&key(), Algorithm::ES384).unwrap())
                .unwrap();
        value["kid"] = json!("fixture-key");
        value["alg"] = json!("ES384");
        value["use"] = json!("sig");
        json!({"keys":[value]})
    }
    fn jwt(aud: &str) -> String {
        let mut header = Header::new(Algorithm::ES384);
        header.kid = Some("fixture-key".into());
        encode(&header,&json!({"iss":"https://auth.example.test/oidc","aud":aud,"sub":"fixture-subject","iat":now().unwrap(),"exp":now().unwrap()+3600}),&key()).unwrap()
    }
    fn layout(path: &std::path::Path) -> Layout {
        Layout {
            bootstrap_file: path.join("global.env"),
            env_root: path.join("env"),
            data_root: path.join("data"),
            logto_endpoint: "https://auth.example.test".into(),
            logto_client_id: "test-client".into(),
            logto_resource: "https://api.one.test https://api.two.test".into(),
        }
    }
    fn metadata() -> Value {
        json!({"issuer":"https://auth.example.test/oidc","device_authorization_endpoint":"https://auth.example.test/oidc/device/auth","token_endpoint":"https://auth.example.test/oidc/token","jwks_uri":"https://auth.example.test/oidc/jwks","revocation_endpoint":"https://auth.example.test/oidc/token/revocation","id_token_signing_alg_values_supported":["ES384"]})
    }
    struct Fake {
        responses: VecDeque<Response>,
        calls: Vec<(String, Vec<(String, String)>)>,
        waits: Vec<Duration>,
    }
    impl Fake {
        fn new(values: Vec<(u16, Value)>) -> Self {
            Self {
                responses: values
                    .into_iter()
                    .map(|(status, value)| Response { status, value })
                    .collect(),
                calls: vec![],
                waits: vec![],
            }
        }
    }
    impl Network for Fake {
        fn request(
            &mut self,
            _: Method,
            url: &Url,
            form: &[(String, String)],
            cancel: &AtomicBool,
            deadline: Instant,
        ) -> Result<Response> {
            check(cancel, deadline)?;
            self.calls.push((url.path().into(), form.to_vec()));
            let result = self
                .responses
                .pop_front()
                .ok_or_else(|| anyhow!("fixture response queue empty"))?;
            if (300..400).contains(&result.status) {
                bail!("Authentication HTTP redirects are not accepted");
            }
            Ok(result)
        }
        fn wait(&mut self, d: Duration, cancel: &AtomicBool, deadline: Instant) -> Result<()> {
            check(cancel, deadline)?;
            self.waits.push(d);
            Ok(())
        }
    }
    fn options() -> LoginOptions {
        LoginOptions {
            endpoint: None,
            client_id: None,
            resources: vec![],
            scopes: vec!["read:api".into()],
            timeout: Duration::from_secs(60),
            no_browser: true,
        }
    }
    fn device() -> Value {
        json!({"device_code":"DEVICE_SECRET_FIXTURE","user_code":"ABCD-EFGH","verification_uri":"https://auth.example.test/device","expires_in":600,"interval":1})
    }
    fn tokens(aud: &str, rt: &str, id: bool) -> Value {
        let mut value = json!({"access_token":jwt(aud),"refresh_token":rt,"token_type":"Bearer","expires_in":3600,"scope":"openid profile offline_access read:api"});
        if id {
            value["id_token"] = json!(jwt("test-client"));
        }
        value
    }
    #[test]
    fn es384_signature_issuer_audience_and_key_metadata_are_verified() {
        let token = jwt("test-client");
        assert!(
            verified(
                &token,
                &keys(),
                "https://auth.example.test/oidc",
                "test-client",
                None
            )
            .is_ok()
        );
        assert!(
            verified(
                &token,
                &keys(),
                "https://auth.example.test/oidc",
                "wrong",
                None
            )
            .is_err()
        );
        assert!(
            verified(
                &token,
                &keys(),
                "https://other.example.test/oidc",
                "test-client",
                None
            )
            .is_err()
        );
        let mut bad = token.into_bytes();
        let at = bad.len() - 4;
        bad[at] = if bad[at] == b'A' { b'B' } else { b'A' };
        assert!(
            verified(
                std::str::from_utf8(&bad).unwrap(),
                &keys(),
                "https://auth.example.test/oidc",
                "test-client",
                None
            )
            .is_err()
        );
        let mut badkey = keys();
        badkey["keys"][0]["use"] = json!("enc");
        assert!(
            verified(
                &jwt("test-client"),
                &badkey,
                "https://auth.example.test/oidc",
                "test-client",
                None
            )
            .is_err()
        );
    }
    #[test]
    fn pending_and_slowdown_keep_minimum_intervals_and_do_not_leak_tokens() {
        let d = tempfile::tempdir().unwrap();
        let l = layout(d.path());
        let mut f = Fake::new(vec![
            (200, metadata()),
            (200, device()),
            (400, json!({"error":"authorization_pending"})),
            (400, json!({"error":"slow_down"})),
            (200, tokens("https://api.one.test", "RT_ROTATED", true)),
            (200, keys()),
        ]);
        let output = login_inner(
            &l,
            options(),
            Arc::new(AtomicBool::new(false)),
            &mut f,
            &mut |_, _, _| {},
        )
        .unwrap();
        assert_eq!(
            f.waits,
            vec![
                Duration::from_secs(5),
                Duration::from_secs(5),
                Duration::from_secs(10)
            ]
        );
        assert_eq!(output["resource"], "https://api.one.test");
        assert!(!output.to_string().contains("RT_ROTATED"));
        assert_eq!(
            f.calls[1].1.iter().filter(|(k, _)| k == "resource").count(),
            2
        );
        let s = Store::open(&l.data_root)
            .unwrap()
            .load_session()
            .unwrap()
            .unwrap();
        assert_eq!(s.refresh_token.as_deref(), Some("RT_ROTATED"));
    }
    #[test]
    fn expired_and_cancelled_login_save_no_session() {
        for error in ["expired_token", "access_denied"] {
            let d = tempfile::tempdir().unwrap();
            let l = layout(d.path());
            let mut f = Fake::new(vec![
                (200, metadata()),
                (200, device()),
                (400, json!({"error":error})),
            ]);
            assert!(
                login_inner(
                    &l,
                    options(),
                    Arc::new(AtomicBool::new(false)),
                    &mut f,
                    &mut |_, _, _| {}
                )
                .is_err()
            );
            assert_eq!(
                store::status(&l.data_root).unwrap()["session_present"],
                false
            );
        }
        let d = tempfile::tempdir().unwrap();
        let l = layout(d.path());
        let mut f = Fake::new(vec![]);
        assert!(
            login_inner(
                &l,
                options(),
                Arc::new(AtomicBool::new(true)),
                &mut f,
                &mut |_, _, _| {}
            )
            .is_err()
        );
        assert!(f.calls.is_empty());
    }
    #[test]
    fn redirects_fake_issuer_and_cross_origin_endpoints_are_rejected() {
        for (status, mut value) in [(302, metadata()), (200, metadata()), (200, metadata())] {
            if status == 200 {
                if value["issuer"] == "https://auth.example.test/oidc" {
                    value["issuer"] = json!("https://evil.example.test/oidc");
                } else {
                    value["token_endpoint"] = json!("https://evil.example.test/token");
                }
            }
            let mut f = Fake::new(vec![(status, value)]);
            assert!(
                discovery(
                    &mut f,
                    "https://auth.example.test",
                    &AtomicBool::new(false),
                    Instant::now() + Duration::from_secs(5)
                )
                .is_err()
            );
        }
        let mut value = metadata();
        value["jwks_uri"] = json!("https://evil.example.test/jwks");
        let mut f = Fake::new(vec![(200, value)]);
        assert!(
            discovery(
                &mut f,
                "https://auth.example.test",
                &AtomicBool::new(false),
                Instant::now() + Duration::from_secs(5)
            )
            .is_err()
        );
    }
    #[test]
    fn refresh_rotates_tokens_and_never_relabels_the_old_resource_token() {
        let d = tempfile::tempdir().unwrap();
        let l = layout(d.path());
        let store = Store::open(&l.data_root).unwrap();
        store
            .save_session(&Session {
                issuer: "https://auth.example.test/oidc".into(),
                client_id: "test-client".into(),
                resource: "https://api.one.test".into(),
                access_token: jwt("https://api.one.test"),
                refresh_token: Some("RT_OLD".into()),
                id_token: None,
                expires_at: now().unwrap() + 300,
                scope: "openid profile offline_access read:api".into(),
                subject: Some("fixture-subject".into()),
            })
            .unwrap();
        drop(store);
        let mut f = Fake::new(vec![
            (200, metadata()),
            (200, keys()),
            (200, tokens("https://api.two.test", "RT_NEW", false)),
        ]);
        let result = refresh_inner(
            &l,
            Some("https://api.two.test"),
            Arc::new(AtomicBool::new(false)),
            &mut f,
        )
        .unwrap();
        assert_eq!(result["resource"], "https://api.two.test");
        let store = Store::open(&l.data_root).unwrap();
        let session = store.load_session().unwrap().unwrap();
        assert_eq!(session.refresh_token.as_deref(), Some("RT_NEW"));
        assert_eq!(session.resource, "https://api.two.test");
        drop(store);
        let mut wrong = Fake::new(vec![
            (200, metadata()),
            (200, keys()),
            (
                200,
                tokens("https://api.one.test", "RT_INVALID_RESPONSE", false),
            ),
        ]);
        assert!(
            refresh_inner(
                &l,
                Some("https://api.two.test"),
                Arc::new(AtomicBool::new(false)),
                &mut wrong
            )
            .is_err()
        );
        let session = Store::open(&l.data_root)
            .unwrap()
            .load_session()
            .unwrap()
            .unwrap();
        assert_eq!(session.refresh_token.as_deref(), Some("RT_NEW"));
        assert_eq!(session.resource, "https://api.two.test");
    }
    #[test]
    fn status_and_logout_without_a_database_do_not_create_it() {
        let d = tempfile::tempdir().unwrap();
        let l = layout(d.path());
        assert_eq!(status(&l).unwrap()["status"], "not-authenticated");
        let mut f = Fake::new(vec![]);
        assert_eq!(
            logout_inner(&l, true, &mut f).unwrap()["status"],
            "logged-out"
        );
        assert!(!l.data_root.exists());
        assert!(f.calls.is_empty());
    }
    #[test]
    fn opaque_initial_access_token_is_exchanged_for_the_first_resource() {
        let d = tempfile::tempdir().unwrap();
        let l = layout(d.path());
        let mut first = tokens("test-client", "RT_INITIAL", true);
        first["access_token"] = json!("OPAQUE_INITIAL_ACCESS");
        let mut f = Fake::new(vec![
            (200, metadata()),
            (200, device()),
            (200, first),
            (200, keys()),
            (200, tokens("https://api.one.test", "RT_EXCHANGED", false)),
        ]);
        let result = login_inner(
            &l,
            options(),
            Arc::new(AtomicBool::new(false)),
            &mut f,
            &mut |_, _, _| {},
        )
        .unwrap();
        assert_eq!(result["resource"], "https://api.one.test");
        assert_eq!(
            f.calls
                .last()
                .unwrap()
                .1
                .iter()
                .find(|(k, _)| k == "resource")
                .unwrap()
                .1,
            "https://api.one.test"
        );
        assert_eq!(
            Store::open(&l.data_root)
                .unwrap()
                .load_session()
                .unwrap()
                .unwrap()
                .refresh_token
                .as_deref(),
            Some("RT_EXCHANGED")
        );
    }
    fn seed_session(l: &Layout) {
        Store::open(&l.data_root)
            .unwrap()
            .save_session(&Session {
                issuer: "https://auth.example.test/oidc".into(),
                client_id: "test-client".into(),
                resource: "https://api.one.test".into(),
                access_token: jwt("https://api.one.test"),
                refresh_token: Some("ROTATION_SECRET_FIXTURE".into()),
                id_token: None,
                expires_at: now().unwrap() + 300,
                scope: "openid profile offline_access".into(),
                subject: Some("fixture-subject".into()),
            })
            .unwrap();
    }
    #[test]
    fn id_token_access_hash_is_verified_when_present() {
        let access = "OPAQUE_ACCESS_FIXTURE";
        let digest = Sha384::digest(access.as_bytes());
        let hash = URL_SAFE_NO_PAD.encode(&digest[..24]);
        let mut header = Header::new(Algorithm::ES384);
        header.kid = Some("fixture-key".into());
        let claims = json!({"iss":"https://auth.example.test/oidc","aud":"test-client","sub":"fixture-subject","iat":now().unwrap(),"exp":now().unwrap()+300,"at_hash":hash});
        let token = encode(&header, &claims, &key()).unwrap();
        let mut fake = Fake::new(vec![(200, metadata())]);
        let p = discovery(
            &mut fake,
            "https://auth.example.test",
            &AtomicBool::new(false),
            Instant::now() + Duration::from_secs(5),
        )
        .unwrap();
        assert!(verify_id(&token, access, &keys(), &p, "test-client", None).is_ok());
        assert!(verify_id(&token, "WRONG_ACCESS", &keys(), &p, "test-client", None).is_err());
    }
    #[test]
    fn symmetric_algorithm_and_multiple_audiences_are_rejected() {
        let mut h = Header::new(Algorithm::HS384);
        h.kid = Some("fixture-key".into());
        let token = encode(
            &h,
            &json!({"sub":"fixture-subject","exp":now().unwrap()+300}),
            &EncodingKey::from_secret(&[0x42; 64]).unwrap(),
        )
        .unwrap();
        assert!(
            verified(
                &token,
                &keys(),
                "https://auth.example.test/oidc",
                "test-client",
                None
            )
            .is_err()
        );
        let mut h = Header::new(Algorithm::ES384);
        h.kid = Some("fixture-key".into());
        let claims = json!({"iss":"https://auth.example.test/oidc","aud":["https://api.one.test","https://api.two.test"],"sub":"fixture-subject","iat":now().unwrap(),"exp":now().unwrap()+300});
        let token = encode(&h, &claims, &key()).unwrap();
        assert!(
            verified(
                &token,
                &keys(),
                "https://auth.example.test/oidc",
                "https://api.one.test",
                None
            )
            .is_err()
        );
    }
    #[test]
    fn saved_client_changes_prevent_refresh_and_remote_logout_before_networking() {
        let d = tempfile::tempdir().unwrap();
        let mut l = layout(d.path());
        seed_session(&l);
        l.logto_client_id = "other-client".into();
        let mut f = Fake::new(vec![]);
        assert!(refresh_inner(&l, None, Arc::new(AtomicBool::new(false)), &mut f).is_err());
        assert!(logout_inner(&l, false, &mut f).is_err());
        assert!(f.calls.is_empty());
        assert_eq!(
            logout_inner(&l, true, &mut f).unwrap()["local_deleted"],
            true
        );
    }
    #[test]
    fn revocation_accepts_empty_success_and_preserves_session_on_failure() {
        let d = tempfile::tempdir().unwrap();
        let l = layout(d.path());
        seed_session(&l);
        let mut failure = Fake::new(vec![
            (200, metadata()),
            (503, json!({"error":"server_error"})),
        ]);
        assert!(logout_inner(&l, false, &mut failure).is_err());
        assert_eq!(
            store::status(&l.data_root).unwrap()["session_present"],
            true
        );
        let mut success = Fake::new(vec![(200, metadata()), (200, Value::Null)]);
        let output = logout_inner(&l, false, &mut success).unwrap();
        assert_eq!(output["remote_revocation"], "confirmed");
        assert!(!output.to_string().contains("ROTATION_SECRET_FIXTURE"));
        assert_eq!(
            store::status(&l.data_root).unwrap()["session_present"],
            false
        );
    }
    #[test]
    fn token_rotation_transport_failure_is_not_automatically_retried() {
        let d = tempfile::tempdir().unwrap();
        let l = layout(d.path());
        seed_session(&l);
        let mut f = Fake::new(vec![(200, metadata()), (200, keys())]);
        assert!(refresh_inner(&l, None, Arc::new(AtomicBool::new(false)), &mut f).is_err());
        assert_eq!(f.calls.len(), 3);
        assert_eq!(
            Store::open(&l.data_root)
                .unwrap()
                .load_session()
                .unwrap()
                .unwrap()
                .refresh_token
                .as_deref(),
            Some("ROTATION_SECRET_FIXTURE")
        );
    }
    #[test]
    fn in_flight_device_login_blocks_database_clear_and_serializes_token_exchanges() {
        let d = tempfile::tempdir().unwrap();
        let l = layout(d.path());
        let mut f = Fake::new(vec![
            (200, metadata()),
            (200, device()),
            (200, tokens("https://api.one.test", "RT_READY", true)),
            (200, keys()),
        ]);
        let output = login_inner(
            &l,
            options(),
            Arc::new(AtomicBool::new(false)),
            &mut f,
            &mut |_, _, _| {
                assert!(store::clear(&l.data_root, true).is_err());
                assert!(auth_lock(&l).is_err());
            },
        )
        .unwrap();
        assert_eq!(output["status"], "authenticated");
        assert!(auth_lock(&l).is_ok());
    }
}
