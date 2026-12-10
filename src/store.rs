//! Private SQLite session storage and explicit database lifecycle operations.
use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const SCHEMA_VERSION: i64 = 2;
pub const APPLICATION_ID: i64 = 0x424d434c;
const DB_NAME: &str = "bmcli.sqlite3";
const LOCK_NAME: &str = "bmcli.sqlite3.lock";

// Never derive Debug or Serialize: these fields contain provider credentials.
pub struct Session {
    pub issuer: String,
    pub client_id: String,
    pub resource: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    pub expires_at: i64,
    pub scope: String,
    pub subject: Option<String>,
}

pub struct Store {
    connection: Connection,
    _guard: Guard,
}
struct Guard {
    _file: File,
}
struct Paths {
    root: PathBuf,
    db: PathBuf,
}

fn private_file(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .context("Cannot restrict database file permissions")?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
fn regular_or_missing(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                bail!("A database-related path is not a regular file; refusing the operation");
            }
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => bail!("Cannot inspect the database files; check directory permissions"),
    }
}
fn resolve(data_root: &Path, create: bool) -> Result<Option<Paths>> {
    if !data_root.is_absolute() {
        bail!("The data root must be an absolute directory path");
    }
    if !data_root.exists() {
        if !create {
            return Ok(None);
        }
        fs::create_dir_all(data_root).context("Cannot create the data directory")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(data_root, fs::Permissions::from_mode(0o700))?;
        }
    }
    if !data_root.is_dir() {
        bail!("The data root is not a directory");
    }
    let root = fs::canonicalize(data_root).context("Cannot resolve the data directory")?;
    let db = root.join(DB_NAME);
    for file in [DB_NAME, "bmcli.sqlite3-wal", "bmcli.sqlite3-shm", LOCK_NAME] {
        regular_or_missing(&root.join(file))?;
    }
    Ok(Some(Paths { root, db }))
}
fn guard(paths: &Paths, exclusive: bool) -> Result<Guard> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let path = paths.root.join(LOCK_NAME);
    regular_or_missing(&path)?;
    let file = options
        .open(&path)
        .context("Cannot open the database lifecycle lock")?;
    let result = if exclusive {
        fs2::FileExt::try_lock_exclusive(&file)
    } else {
        fs2::FileExt::try_lock_shared(&file)
    };
    result.map_err(|_| {
        anyhow!("The database is active or being managed; close active clients and retry")
    })?;
    private_file(&path)?;
    Ok(Guard { _file: file })
}
fn connect(path: &Path, readonly: bool) -> Result<Connection> {
    let flags = if readonly {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let connection = Connection::open_with_flags(path, flags)
        .context("Cannot open the SQLite session database")?;
    connection.busy_timeout(Duration::from_millis(500))?;
    Ok(connection)
}
fn metadata(connection: &Connection) -> Result<(i64, i64)> {
    let application: i64 =
        connection.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok((application, version))
}
fn recognized(connection: &Connection) -> Result<i64> {
    let (application, version) =
        metadata(connection).context("The database header is unreadable or corrupt")?;
    if version > SCHEMA_VERSION {
        bail!("The database uses a newer schema version ({version}); refusing to downgrade it");
    }
    if application != APPLICATION_ID || !(1..=SCHEMA_VERSION).contains(&version) {
        bail!("The file is not a supported BoringMokeCli session database");
    }
    schema(connection, version)?;
    Ok(version)
}
fn schema(connection: &Connection, version: i64) -> Result<()> {
    let mut statement = connection.prepare("PRAGMA table_info(sessions)")?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut required = vec![
        "id",
        "issuer",
        "client_id",
        "resource",
        "access_token",
        "refresh_token",
        "expires_at",
        "scope",
    ];
    if version >= 2 {
        required.extend(["id_token", "subject"]);
    }
    if required
        .iter()
        .any(|name| !names.iter().any(|column| column == name))
    {
        bail!("The session database schema is incomplete; no data was cleared");
    }
    Ok(())
}
fn integrity(connection: &Connection) -> Result<()> {
    let mut statement = connection
        .prepare("PRAGMA integrity_check")
        .context("Cannot inspect SQLite database integrity")?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if rows.as_slice() != ["ok"] {
        bail!("SQLite integrity check failed; preserve a backup before attempting repair");
    }
    Ok(())
}
fn backup_destination(paths: &Paths, supplied: Option<&Path>, prefix: &str) -> Result<PathBuf> {
    let path = if let Some(path) = supplied {
        if !path.is_absolute() {
            bail!("The backup destination must be an absolute file path");
        }
        path.to_owned()
    } else {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_micros();
        paths
            .root
            .join("backups")
            .join(format!("{prefix}-{stamp}-{}.sqlite3", uuid::Uuid::new_v4()))
    };
    if path == paths.db
        || path == paths.root.join(LOCK_NAME)
        || path == paths.root.join("bmcli.sqlite3-wal")
        || path == paths.root.join("bmcli.sqlite3-shm")
    {
        bail!("A backup cannot replace a live database-related file");
    }
    if regular_or_missing(&path)? {
        bail!("The backup destination already exists; choose a fresh path");
    }
    Ok(path)
}
fn online_backup(source: &Connection, destination: &Path, require_integrity: bool) -> Result<()> {
    let parent = destination
        .parent()
        .context("The backup destination has no parent directory")?;
    fs::create_dir_all(parent).context("Cannot create the backup directory")?;
    let temporary = tempfile::Builder::new()
        .prefix(".bmcli-backup-")
        .tempfile_in(parent)?;
    private_file(temporary.path())?;
    {
        let mut output = Connection::open(temporary.path())?;
        let copier = rusqlite::backup::Backup::new(source, &mut output)?;
        copier.run_to_completion(64, Duration::from_millis(5), None)?;
        drop(copier);
        recognized(&output)?;
        if require_integrity {
            integrity(&output)?;
        }
    }
    temporary.as_file().sync_all()?;
    temporary.persist_noclobber(destination).map_err(|_| {
        anyhow!("Cannot save the private backup; an existing file was not overwritten")
    })?;
    private_file(destination)?;
    Ok(())
}
const V2_SCHEMA: &str = "CREATE TABLE sessions (
 id INTEGER PRIMARY KEY CHECK(id=1), issuer TEXT NOT NULL, client_id TEXT NOT NULL,
 resource TEXT NOT NULL, access_token TEXT NOT NULL, refresh_token TEXT,
 expires_at INTEGER NOT NULL, scope TEXT NOT NULL, id_token TEXT, subject TEXT
);";
fn migrate(connection: &mut Connection, paths: &Paths) -> Result<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (application, version) = metadata(&transaction)?;
    if version > SCHEMA_VERSION {
        bail!("The database uses a newer schema version ({version}); refusing to downgrade it");
    }
    if version == 0 && application == 0 {
        let tables: i64 = transaction.query_row(
            "SELECT count(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'",
            [],
            |row| row.get(0),
        )?;
        if tables != 0 {
            bail!("Unrecognized database contents; refusing to initialize over existing data");
        }
        transaction.execute_batch(V2_SCHEMA)?;
        transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
        transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    } else {
        recognized(&transaction)?;
        if version == 1 {
            let backup = backup_destination(paths, None, "bmcli-pre-v2")?;
            let source = connect(&paths.db, true)?;
            online_backup(&source, &backup, true)
                .context("Cannot back up the old schema; upgrade was not started")?;
            transaction.execute_batch("ALTER TABLE sessions ADD COLUMN id_token TEXT; ALTER TABLE sessions ADD COLUMN subject TEXT;")?;
            transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
    }
    schema(&transaction, SCHEMA_VERSION)?;
    transaction
        .commit()
        .context("Cannot commit the schema upgrade; the transaction was rolled back")?;
    Ok(())
}

impl Store {
    pub fn open(data_root: &Path) -> Result<Self> {
        let paths = resolve(data_root, true)?.context("Missing data directory")?;
        let guard = guard(&paths, false)?;
        if !regular_or_missing(&paths.db)? {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&paths.db) {
                Ok(file) => drop(file),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => bail!("Cannot create the private SQLite database"),
            }
        }
        private_file(&paths.db)?;
        let mut connection = connect(&paths.db, false)?;
        migrate(&mut connection, &paths)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        for file in [DB_NAME, "bmcli.sqlite3-wal", "bmcli.sqlite3-shm"] {
            let path = paths.root.join(file);
            if regular_or_missing(&path)? {
                private_file(&path)?;
            }
        }
        Ok(Self {
            connection,
            _guard: guard,
        })
    }
    pub fn save_session(&self, session: &Session) -> Result<()> {
        if session.issuer.is_empty()
            || session.client_id.is_empty()
            || session.access_token.is_empty()
        {
            bail!("A session requires an issuer, client ID and access token");
        }
        self.connection.execute("INSERT INTO sessions (id,issuer,client_id,resource,access_token,refresh_token,expires_at,scope,id_token,subject)
 VALUES(1,?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(id) DO UPDATE SET issuer=excluded.issuer,
 client_id=excluded.client_id,resource=excluded.resource,access_token=excluded.access_token,
 refresh_token=excluded.refresh_token,expires_at=excluded.expires_at,scope=excluded.scope,
 id_token=excluded.id_token,subject=excluded.subject", params![session.issuer,session.client_id,session.resource,
 session.access_token,session.refresh_token,session.expires_at,session.scope,session.id_token,session.subject])
            .context("Cannot save the private session")?;
        Ok(())
    }
    pub fn load_session(&self) -> Result<Option<Session>> {
        self.connection.query_row("SELECT issuer,client_id,resource,access_token,refresh_token,id_token,expires_at,scope,subject FROM sessions WHERE id=1", [], |row| {
            Ok(Session { issuer:row.get(0)?, client_id:row.get(1)?, resource:row.get(2)?, access_token:row.get(3)?,
                refresh_token:row.get(4)?, id_token:row.get(5)?, expires_at:row.get(6)?, scope:row.get(7)?, subject:row.get(8)? })
        }).optional().context("Cannot read the private session")
    }
    pub fn delete_session(&self) -> Result<()> {
        self.connection
            .execute("DELETE FROM sessions WHERE id=1", [])
            .context("Cannot delete the private session")?;
        Ok(())
    }
}

pub fn status(data_root: &Path) -> Result<Value> {
    let Some(paths) = resolve(data_root, false)? else {
        return Ok(json!({"status":"missing","exists":false,"database":data_root.join(DB_NAME)}));
    };
    if !paths.db.exists() {
        return Ok(json!({"status":"missing","exists":false,"database":paths.db}));
    }
    let _guard = guard(&paths, false)?;
    let connection = connect(&paths.db, true)?;
    let version = recognized(&connection)?;
    let present: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE id=1)",
        [],
        |row| row.get(0),
    )?;
    let session = if present {
        let query = if version >= 2 {
            "SELECT issuer,client_id,resource,expires_at,scope,subject FROM sessions WHERE id=1"
        } else {
            "SELECT issuer,client_id,resource,expires_at,scope,NULL FROM sessions WHERE id=1"
        };
        connection.query_row(query, [], |row| {
            Ok(json!({
                "issuer":row.get::<_,String>(0)?, "client_id":row.get::<_,String>(1)?,
                "resource":row.get::<_,String>(2)?, "expires_at":row.get::<_,i64>(3)?,
                "scope":row.get::<_,String>(4)?, "subject":row.get::<_,Option<String>>(5)?,
            }))
        })?
    } else {
        Value::Null
    };
    Ok(
        json!({"status":"ok","exists":true,"database":paths.db,"schema_version":version,
        "application_id":APPLICATION_ID,"upgrade_available":version<SCHEMA_VERSION,"sqlite_version":rusqlite::version(),"session_present":present,"session":session}),
    )
}
pub fn check(data_root: &Path) -> Result<Value> {
    let paths = resolve(data_root, false)?.context("The session database does not exist")?;
    let _guard = guard(&paths, false)?;
    let connection = connect(&paths.db, true)?;
    let version = recognized(&connection)?;
    integrity(&connection)?;
    Ok(json!({"status":"ok","database":paths.db,"schema_version":version,"integrity":"ok"}))
}
pub fn backup(data_root: &Path, destination: Option<&Path>) -> Result<PathBuf> {
    let paths = resolve(data_root, false)?.context("The session database does not exist")?;
    let _guard = guard(&paths, false)?;
    let connection = connect(&paths.db, true)?;
    recognized(&connection)?;
    integrity(&connection)?;
    let destination = backup_destination(&paths, destination, "bmcli-backup")?;
    online_backup(&connection, &destination, true)?;
    Ok(destination)
}
fn idle(connection: &Connection) -> Result<()> {
    connection.busy_timeout(Duration::ZERO)?;
    connection
        .execute_batch("BEGIN EXCLUSIVE; ROLLBACK;")
        .map_err(|_| anyhow!("The SQLite database is active; close active clients and retry"))?;
    let busy: i64 = connection
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
        .map_err(|_| anyhow!("Cannot safely checkpoint the database; no files were replaced"))?;
    if busy != 0 {
        bail!("The SQLite database has active readers; close active clients and retry");
    }
    Ok(())
}
pub fn repair(data_root: &Path) -> Result<Value> {
    let paths = resolve(data_root, false)?.context("The session database does not exist")?;
    let _guard = guard(&paths, true)?;
    let connection = connect(&paths.db, false)?;
    recognized(&connection)?;
    idle(&connection)?;
    let before = backup_destination(&paths, None, "bmcli-pre-repair")?;
    online_backup(&connection, &before, false)
        .context("Cannot preserve a pre-repair backup; no repair was attempted")?;
    connection.execute_batch("REINDEX; VACUUM;")
        .context("SQLite repair did not finish; the pre-repair backup was retained and no tables were cleared")?;
    recognized(&connection)?;
    integrity(&connection)
        .context("Repair did not restore database integrity; no tables were cleared")?;
    Ok(json!({"status":"ok","database":paths.db,"backup_file":before,"integrity":"ok"}))
}

// Preserve an unreadable database as bytes only when online backup is impossible.
// This is a recovery safety archive, never advertised as an integrity-checked backup.
fn preserve_current(paths: &Paths) -> Result<Option<PathBuf>> {
    if !paths.db.exists() {
        return Ok(None);
    }
    if let Ok(connection) = connect(&paths.db, true)
        && recognized(&connection).is_ok()
    {
        let before = backup_destination(paths, None, "bmcli-pre-restore")?;
        online_backup(&connection, &before, false)?;
        return Ok(Some(before));
    }
    let directory = paths
        .root
        .join("backups")
        .join(format!("bmcli-unreadable-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&directory)?;
    for name in [DB_NAME, "bmcli.sqlite3-wal", "bmcli.sqlite3-shm"] {
        let from = paths.root.join(name);
        if regular_or_missing(&from)? {
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(directory.join(name))?;
            private_file(&directory.join(name))?;
            let mut input = File::open(from)?;
            std::io::copy(&mut input, &mut output)?;
            output.sync_all()?;
        }
    }
    Ok(Some(directory))
}
fn reject_future_or_foreign(paths: &Paths) -> Result<()> {
    if !paths.db.exists() {
        return Ok(());
    }
    let corrupt = |error: &anyhow::Error| {
        error.chain().any(|source| matches!(source.downcast_ref::<rusqlite::Error>(),
            Some(rusqlite::Error::SqliteFailure(native, _))
                if matches!(native.code, rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)))
    };
    let connection = match connect(&paths.db, false) {
        Ok(connection) => connection,
        Err(error) if corrupt(&error) => return Ok(()),
        Err(error) => {
            return Err(error).context("Cannot verify database activity; no files were replaced");
        }
    };
    let (application, version) = match metadata(&connection) {
        Ok(metadata) => metadata,
        Err(error) if corrupt(&error) => return Ok(()),
        Err(error) => {
            return Err(error).context("Cannot verify database activity; no files were replaced");
        }
    };
    if version > SCHEMA_VERSION {
        bail!("The database uses a newer schema; refusing to replace it");
    }
    if application != APPLICATION_ID && (application != 0 || version != 0) {
        bail!("The file belongs to a different application; refusing to replace it");
    }
    if application == 0 && version == 0 {
        let tables: i64 = connection.query_row(
            "SELECT count(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'",
            [],
            |row| row.get(0),
        )?;
        if tables != 0 {
            bail!("Unrecognized database contents; refusing to replace another application's data");
        }
    }
    idle(&connection)?;
    Ok(())
}
fn remove_auxiliary(paths: &Paths) -> Result<()> {
    for name in ["bmcli.sqlite3-wal", "bmcli.sqlite3-shm"] {
        let path = paths.root.join(name);
        if regular_or_missing(&path)? {
            fs::remove_file(path).context("Cannot remove an inactive SQLite auxiliary file")?;
        }
    }
    Ok(())
}
pub fn restore(data_root: &Path, backup_file: &Path) -> Result<Value> {
    if !backup_file.is_absolute() || !regular_or_missing(backup_file)? {
        bail!("Choose an existing absolute backup file path");
    }
    let source = connect(backup_file, true)?;
    recognized(&source)?;
    integrity(&source)?;
    let paths = resolve(data_root, true)?.context("Missing data directory")?;
    if fs::canonicalize(backup_file)? == paths.db {
        bail!("The backup cannot be the live database file");
    }
    let _guard = guard(&paths, true)?;
    reject_future_or_foreign(&paths)?;
    let before = preserve_current(&paths)?;
    let temporary_path = tempfile::Builder::new()
        .prefix(".bmcli-restore-")
        .tempfile_in(&paths.root)?
        .into_temp_path();
    // Keep a cleanup guard for the random sibling name after making it available
    // to online_backup, including any migration or integrity-check failure.
    fs::remove_file(&temporary_path)?;
    online_backup(&source, &temporary_path, true)?;
    drop(source);
    let mut restored = connect(&temporary_path, false)?;
    let staging_paths = Paths {
        root: paths.root.clone(),
        db: temporary_path.to_path_buf(),
    };
    migrate(&mut restored, &staging_paths)?;
    integrity(&restored)?;
    drop(restored);
    remove_auxiliary(&paths)?;
    temporary_path.persist(&paths.db).map_err(|_| {
        anyhow!("Cannot replace the inactive database; the previous backup was retained")
    })?;
    private_file(&paths.db)?;
    Ok(
        json!({"status":"ok","database":paths.db,"schema_version":SCHEMA_VERSION,"previous_backup":before}),
    )
}
pub fn clear(data_root: &Path, force: bool) -> Result<Value> {
    if !force {
        bail!("Clearing sessions requires the explicit --force option");
    }
    let paths = resolve(data_root, true)?.context("Missing data directory")?;
    let _guard = guard(&paths, true)?;
    reject_future_or_foreign(&paths)?;
    let temporary = tempfile::Builder::new()
        .prefix(".bmcli-empty-")
        .tempfile_in(&paths.root)?;
    {
        let mut connection = Connection::open(temporary.path())?;
        let staging_paths = Paths {
            root: paths.root.clone(),
            db: temporary.path().to_owned(),
        };
        migrate(&mut connection, &staging_paths)?;
        integrity(&connection)?;
    }
    temporary.as_file().sync_all()?;
    remove_auxiliary(&paths)?;
    temporary
        .persist(&paths.db)
        .map_err(|_| anyhow!("Cannot replace the inactive database"))?;
    private_file(&paths.db)?;
    Ok(
        json!({"status":"ok","database":paths.db,"schema_version":SCHEMA_VERSION,"session_deleted":true}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn session(token: &str) -> Session {
        Session {
            issuer: "https://issuer.example.test".into(),
            client_id: "client".into(),
            resource: "resource".into(),
            access_token: token.into(),
            refresh_token: Some("DUMMY_REFRESH_PRIVATE".into()),
            id_token: Some("DUMMY_ID_PRIVATE".into()),
            expires_at: 123456,
            scope: "openid offline_access".into(),
            subject: Some("subject".into()),
        }
    }
    fn old_database(root: &Path) {
        let connection = Connection::open(root.join(DB_NAME)).unwrap();
        connection.execute_batch("CREATE TABLE sessions(id INTEGER PRIMARY KEY CHECK(id=1),issuer TEXT NOT NULL,client_id TEXT NOT NULL,resource TEXT NOT NULL,access_token TEXT NOT NULL,refresh_token TEXT,expires_at INTEGER NOT NULL,scope TEXT NOT NULL);").unwrap();
        connection
            .pragma_update(None, "application_id", APPLICATION_ID)
            .unwrap();
        connection.pragma_update(None, "user_version", 1).unwrap();
        connection.execute("INSERT INTO sessions VALUES(1,'issuer','client','resource','OLD_DUMMY_PRIVATE','refresh',42,'scope')",[]).unwrap();
    }
    #[test]
    fn opens_current_schema_and_round_trips_a_session_without_public_token_output() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        assert!(store.load_session().unwrap().is_none());
        store
            .save_session(&session("DUMMY_ACCESS_PRIVATE"))
            .unwrap();
        let saved = store.load_session().unwrap().unwrap();
        assert_eq!(saved.access_token, "DUMMY_ACCESS_PRIVATE");
        assert_eq!(saved.id_token.as_deref(), Some("DUMMY_ID_PRIVATE"));
        let public = status(root.path()).unwrap().to_string();
        for secret in [
            "DUMMY_ACCESS_PRIVATE",
            "DUMMY_REFRESH_PRIVATE",
            "DUMMY_ID_PRIVATE",
        ] {
            assert!(!public.contains(secret));
        }
        store.delete_session().unwrap();
        assert!(store.load_session().unwrap().is_none());
    }
    #[test]
    fn v1_upgrade_preserves_sessions_and_creates_an_online_pre_upgrade_backup() {
        let root = tempfile::tempdir().unwrap();
        old_database(root.path());
        let store = Store::open(root.path()).unwrap();
        let saved = store.load_session().unwrap().unwrap();
        assert_eq!(saved.access_token, "OLD_DUMMY_PRIVATE");
        assert!(saved.id_token.is_none());
        assert!(saved.subject.is_none());
        assert_eq!(
            metadata(&store.connection).unwrap(),
            (APPLICATION_ID, SCHEMA_VERSION)
        );
        let backups = fs::read_dir(root.path().join("backups"))
            .unwrap()
            .collect::<std::io::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(backups.len(), 1);
        let connection = connect(&backups[0].path(), true).unwrap();
        assert_eq!(metadata(&connection).unwrap().1, 1);
        integrity(&connection).unwrap();
    }
    #[test]
    fn future_schemas_are_rejected_without_changing_the_version_or_session() {
        let root = tempfile::tempdir().unwrap();
        {
            let store = Store::open(root.path()).unwrap();
            store.save_session(&session("FUTURE_PRIVATE")).unwrap();
            store
                .connection
                .pragma_update(None, "user_version", 99)
                .unwrap();
        }
        assert!(Store::open(root.path()).is_err());
        assert!(clear(root.path(), true).is_err());
        let connection = connect(&root.path().join(DB_NAME), true).unwrap();
        assert_eq!(metadata(&connection).unwrap().1, 99);
        assert_eq!(
            connection
                .query_row("SELECT access_token FROM sessions", [], |row| row
                    .get::<_, String>(0))
                .unwrap(),
            "FUTURE_PRIVATE"
        );
    }
    #[test]
    fn an_incomplete_v1_schema_is_not_partially_upgraded() {
        let root = tempfile::tempdir().unwrap();
        old_database(root.path());
        {
            let connection = connect(&root.path().join(DB_NAME), false).unwrap();
            connection
                .execute_batch("ALTER TABLE sessions RENAME COLUMN scope TO broken_scope")
                .unwrap();
        }
        assert!(Store::open(root.path()).is_err());
        let connection = connect(&root.path().join(DB_NAME), true).unwrap();
        assert_eq!(metadata(&connection).unwrap().1, 1);
        assert_eq!(
            connection
                .query_row("SELECT access_token FROM sessions", [], |row| row
                    .get::<_, String>(0))
                .unwrap(),
            "OLD_DUMMY_PRIVATE"
        );
    }
    #[test]
    fn a_failed_second_migration_statement_rolls_back_the_first_and_retains_the_old_session() {
        let root = tempfile::tempdir().unwrap();
        old_database(root.path());
        {
            let connection = connect(&root.path().join(DB_NAME), false).unwrap();
            connection
                .execute_batch("ALTER TABLE sessions ADD COLUMN subject TEXT")
                .unwrap();
        }
        assert!(Store::open(root.path()).is_err());
        let connection = connect(&root.path().join(DB_NAME), true).unwrap();
        assert_eq!(metadata(&connection).unwrap().1, 1);
        let id_token_columns: i64 = connection
            .query_row(
                "SELECT count(*) FROM pragma_table_info('sessions') WHERE name='id_token'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(id_token_columns, 0);
        assert_eq!(
            connection
                .query_row("SELECT access_token FROM sessions", [], |row| row
                    .get::<_, String>(0))
                .unwrap(),
            "OLD_DUMMY_PRIVATE"
        );
        assert_eq!(
            fs::read_dir(root.path().join("backups")).unwrap().count(),
            1
        );
    }
    #[test]
    fn online_backup_includes_committed_wal_data_and_restore_preserves_current_state_first() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        store.save_session(&session("FIRST_PRIVATE")).unwrap();
        let snapshot = backup(root.path(), None).unwrap();
        store.save_session(&session("SECOND_PRIVATE")).unwrap();
        drop(store);
        let public = restore(root.path(), &snapshot).unwrap();
        assert!(public["previous_backup"].is_string());
        assert!(!public.to_string().contains("PRIVATE"));
        let store = Store::open(root.path()).unwrap();
        assert_eq!(
            store.load_session().unwrap().unwrap().access_token,
            "FIRST_PRIVATE"
        );
        let previous =
            connect(Path::new(public["previous_backup"].as_str().unwrap()), true).unwrap();
        assert_eq!(
            previous
                .query_row("SELECT access_token FROM sessions", [], |row| row
                    .get::<_, String>(0))
                .unwrap(),
            "SECOND_PRIVATE"
        );
    }
    #[test]
    fn active_stores_prevent_clear_repair_and_restore_but_allow_online_backups() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        store.save_session(&session("ACTIVE_PRIVATE")).unwrap();
        let snapshot = backup(root.path(), None).unwrap();
        assert!(clear(root.path(), true).is_err());
        assert!(repair(root.path()).is_err());
        assert!(restore(root.path(), &snapshot).is_err());
        assert_eq!(
            store.load_session().unwrap().unwrap().access_token,
            "ACTIVE_PRIVATE"
        );
    }
    #[test]
    fn an_external_sqlite_writer_also_prevents_database_replacement() {
        let root = tempfile::tempdir().unwrap();
        {
            let store = Store::open(root.path()).unwrap();
            store
                .save_session(&session("EXTERNAL_BUSY_PRIVATE"))
                .unwrap();
        }
        let external = connect(&root.path().join(DB_NAME), false).unwrap();
        external.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(clear(root.path(), true).is_err());
        assert!(repair(root.path()).is_err());
        external.execute_batch("ROLLBACK").unwrap();
        assert_eq!(
            Store::open(root.path())
                .unwrap()
                .load_session()
                .unwrap()
                .unwrap()
                .access_token,
            "EXTERNAL_BUSY_PRIVATE"
        );
    }
    #[test]
    fn an_external_exclusive_rollback_journal_lock_is_not_misclassified_as_corruption() {
        let root = tempfile::tempdir().unwrap();
        old_database(root.path());
        let external = connect(&root.path().join(DB_NAME), false).unwrap();
        external.execute_batch("BEGIN EXCLUSIVE").unwrap();
        assert!(clear(root.path(), true).is_err());
        external.execute_batch("ROLLBACK").unwrap();
        assert_eq!(
            external
                .query_row("SELECT access_token FROM sessions", [], |row| row
                    .get::<_, String>(0))
                .unwrap(),
            "OLD_DUMMY_PRIVATE"
        );
    }
    #[test]
    fn an_external_wal_reader_with_an_old_snapshot_prevents_clearing() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        store
            .save_session(&session("OLD_SNAPSHOT_PRIVATE"))
            .unwrap();
        let external = connect(&root.path().join(DB_NAME), true).unwrap();
        external.execute_batch("BEGIN").unwrap();
        let _: String = external
            .query_row("SELECT access_token FROM sessions", [], |row| row.get(0))
            .unwrap();
        store
            .save_session(&session("NEW_SNAPSHOT_PRIVATE"))
            .unwrap();
        drop(store);
        assert!(clear(root.path(), true).is_err());
        external.execute_batch("ROLLBACK").unwrap();
        assert_eq!(
            Store::open(root.path())
                .unwrap()
                .load_session()
                .unwrap()
                .unwrap()
                .access_token,
            "NEW_SNAPSHOT_PRIVATE"
        );
    }
    #[test]
    fn foreign_application_metadata_or_unversioned_tables_are_not_overwritten() {
        for application in [0, APPLICATION_ID + 1] {
            let root = tempfile::tempdir().unwrap();
            let connection = Connection::open(root.path().join(DB_NAME)).unwrap();
            connection.execute_batch("CREATE TABLE unrelated(value TEXT); INSERT INTO unrelated VALUES('KEEP_OTHER_APP')").unwrap();
            connection
                .pragma_update(None, "application_id", application)
                .unwrap();
            drop(connection);
            assert!(Store::open(root.path()).is_err());
            assert!(clear(root.path(), true).is_err());
            let connection = connect(&root.path().join(DB_NAME), true).unwrap();
            assert_eq!(
                connection
                    .query_row("SELECT value FROM unrelated", [], |row| row
                        .get::<_, String>(0))
                    .unwrap(),
                "KEEP_OTHER_APP"
            );
        }
    }
    #[test]
    fn clear_is_explicit_and_only_replaces_the_database_files() {
        let root = tempfile::tempdir().unwrap();
        {
            let store = Store::open(root.path()).unwrap();
            store.save_session(&session("DELETE_PRIVATE")).unwrap();
        }
        fs::write(root.path().join(".env"), "keep").unwrap();
        fs::write(root.path().join("media.png"), "keep-media").unwrap();
        assert!(clear(root.path(), false).is_err());
        clear(root.path(), true).unwrap();
        let store = Store::open(root.path()).unwrap();
        assert!(store.load_session().unwrap().is_none());
        assert_eq!(
            fs::read_to_string(root.path().join(".env")).unwrap(),
            "keep"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("media.png")).unwrap(),
            "keep-media"
        );
    }
    #[test]
    fn corrupt_databases_are_not_reported_repaired_and_only_explicit_clear_rebuilds_them() {
        let root = tempfile::tempdir().unwrap();
        let original = b"NOT_SQLITE_PRIVATE_DUMMY";
        fs::write(root.path().join(DB_NAME), original).unwrap();
        assert!(check(root.path()).is_err());
        assert!(repair(root.path()).is_err());
        assert_eq!(fs::read(root.path().join(DB_NAME)).unwrap(), original);
        assert!(clear(root.path(), false).is_err());
        clear(root.path(), true).unwrap();
        assert_eq!(check(root.path()).unwrap()["integrity"], "ok");
    }
    #[test]
    fn healthy_repair_backs_up_and_checks_integrity_without_losing_the_session() {
        let root = tempfile::tempdir().unwrap();
        {
            let store = Store::open(root.path()).unwrap();
            store.save_session(&session("REPAIR_PRIVATE")).unwrap();
        }
        let result = repair(root.path()).unwrap();
        assert!(Path::new(result["backup_file"].as_str().unwrap()).is_file());
        assert_eq!(result["integrity"], "ok");
        assert_eq!(
            Store::open(root.path())
                .unwrap()
                .load_session()
                .unwrap()
                .unwrap()
                .access_token,
            "REPAIR_PRIVATE"
        );
    }
    #[test]
    fn backup_destinations_cannot_overwrite_the_database_or_an_existing_file() {
        let root = tempfile::tempdir().unwrap();
        let _store = Store::open(root.path()).unwrap();
        assert!(backup(root.path(), Some(&root.path().join(DB_NAME))).is_err());
        let target = root.path().join("existing.sqlite3");
        fs::write(&target, "keep").unwrap();
        assert!(backup(root.path(), Some(&target)).is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "keep");
    }
    #[test]
    fn restoring_a_future_or_corrupt_backup_never_changes_the_current_session() {
        let root = tempfile::tempdir().unwrap();
        {
            let store = Store::open(root.path()).unwrap();
            store.save_session(&session("KEEP_PRIVATE")).unwrap();
        }
        let snapshot = backup(root.path(), None).unwrap();
        {
            let connection = connect(&snapshot, false).unwrap();
            connection.pragma_update(None, "user_version", 99).unwrap();
        }
        assert!(restore(root.path(), &snapshot).is_err());
        fs::write(&snapshot, b"bad").unwrap();
        assert!(restore(root.path(), &snapshot).is_err());
        assert_eq!(
            Store::open(root.path())
                .unwrap()
                .load_session()
                .unwrap()
                .unwrap()
                .access_token,
            "KEEP_PRIVATE"
        );
    }
    #[test]
    fn restore_can_recover_an_unreadable_database_after_preserving_its_original_bytes() {
        let root = tempfile::tempdir().unwrap();
        {
            let store = Store::open(root.path()).unwrap();
            store.save_session(&session("RESTORED_PRIVATE")).unwrap();
        }
        let snapshot = backup(root.path(), None).unwrap();
        fs::write(root.path().join(DB_NAME), b"UNREADABLE_ORIGINAL_BYTES").unwrap();
        let result = restore(root.path(), &snapshot).unwrap();
        let archive = Path::new(result["previous_backup"].as_str().unwrap());
        assert!(archive.is_dir());
        assert_eq!(
            fs::read(archive.join(DB_NAME)).unwrap(),
            b"UNREADABLE_ORIGINAL_BYTES"
        );
        assert_eq!(
            Store::open(root.path())
                .unwrap()
                .load_session()
                .unwrap()
                .unwrap()
                .access_token,
            "RESTORED_PRIVATE"
        );
    }
    #[test]
    fn missing_status_is_read_only_and_relative_data_roots_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("missing");
        assert_eq!(status(&missing).unwrap()["status"], "missing");
        assert!(!missing.exists());
        assert!(Store::open(Path::new("relative")).is_err());
    }
    #[test]
    fn v1_status_exposes_only_public_session_metadata_without_upgrading() {
        let root = tempfile::tempdir().unwrap();
        old_database(root.path());
        let result = status(root.path()).unwrap();
        assert_eq!(result["schema_version"], 1);
        assert_eq!(result["session"]["client_id"], "client");
        assert_eq!(result["session"]["resource"], "resource");
        assert_eq!(result["session"]["expires_at"], 42);
        assert_eq!(result["session"]["subject"], Value::Null);
        assert!(!result.to_string().contains("OLD_DUMMY_PRIVATE"));
        for field in ["access_token", "refresh_token", "id_token"] {
            assert!(result["session"].get(field).is_none());
        }
        assert!(!root.path().join("backups").exists());
        let connection = connect(&root.path().join(DB_NAME), true).unwrap();
        assert_eq!(metadata(&connection).unwrap().1, 1);
    }
    #[cfg(unix)]
    #[test]
    fn database_and_online_backups_have_private_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let _store = Store::open(root.path()).unwrap();
        let snapshot = backup(root.path(), None).unwrap();
        for file in [root.path().join(DB_NAME), snapshot] {
            assert_eq!(
                fs::metadata(file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
    #[cfg(unix)]
    #[test]
    fn database_symlinks_are_rejected_without_touching_their_target() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("keep");
        fs::write(&target, "keep").unwrap();
        symlink(&target, root.path().join(DB_NAME)).unwrap();
        assert!(Store::open(root.path()).is_err());
        assert!(clear(root.path(), true).is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "keep");
    }
}
