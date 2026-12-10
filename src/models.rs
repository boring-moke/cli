use anyhow::{Result, anyhow};
use serde_json::Value;

pub const AUTO_IMAGE_MODEL: &str = "auto";

struct Candidate<'a> {
    id: &'a str,
    version: Vec<u32>,
    created: u64,
    canonical: bool,
}

fn candidate(model: &Value) -> Option<Candidate<'_>> {
    let id = model.get("id")?.as_str()?;
    if id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    {
        return None;
    }
    let suffix = id.strip_prefix("gpt-image-")?;
    let (number, variant) = suffix
        .split_once('-')
        .map_or((suffix, None), |(number, variant)| (number, Some(variant)));
    if number.is_empty() || variant.is_some_and(str::is_empty) {
        return None;
    }
    let mut version = number
        .split('.')
        .map(|part| {
            (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| part.parse::<u32>().ok())
                .flatten()
        })
        .collect::<Option<Vec<_>>>()?;
    while version.len() > 1 && version.last() == Some(&0) {
        version.pop();
    }
    Some(Candidate {
        id,
        version,
        created: model.get("created").and_then(Value::as_u64).unwrap_or(0),
        canonical: variant.is_none(),
    })
}

/// Select a concrete GPT Image ID supplied by this service. Response order has
/// no effect; explicit model settings never need this selector.
pub fn latest_image_model(models: &[Value]) -> Result<String> {
    models
        .iter()
        .filter_map(candidate)
        .max_by(|left, right| {
            left.version
                .cmp(&right.version)
                .then_with(|| left.created.cmp(&right.created))
                .then_with(|| left.canonical.cmp(&right.canonical))
                .then_with(|| left.id.cmp(right.id))
        })
        .map(|model| model.id.to_owned())
        .ok_or_else(|| {
            anyhow!(
                "模型列表中没有可自动选择的 GPT Image 版本；请在 BMCLI_IMAGE_MODEL 显式指定当前服务支持的图片模型。"
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn selects_numeric_image_versions_instead_of_chat_models_or_newly_listed_old_versions() {
        let models = json!([
            {"id":"gpt-image-2.9","created":999},
            {"id":"gpt-image-2.10-flare","created":1},
            {"id":"gpt-image-2","created":9999},
            {"id":"gpt-6.2-astra","created":99999}
        ]);
        assert_eq!(
            latest_image_model(models.as_array().unwrap()).unwrap(),
            "gpt-image-2.10-flare"
        );
    }

    #[test]
    fn same_version_uses_created_then_a_canonical_id_then_deterministic_id_order() {
        let recent = json!([
            {"id":"gpt-image-2.6-sunburst","created":10},
            {"id":"gpt-image-2.6-flare","created":20}
        ]);
        assert_eq!(
            latest_image_model(recent.as_array().unwrap()).unwrap(),
            "gpt-image-2.6-flare"
        );
        let canonical = json!([
            {"id":"gpt-image-2.6-sunburst"},
            {"id":"gpt-image-2.6"}
        ]);
        assert_eq!(
            latest_image_model(canonical.as_array().unwrap()).unwrap(),
            "gpt-image-2.6"
        );
        let mut tied = vec![
            json!({"id":"gpt-image-2.6-flare"}),
            json!({"id":"gpt-image-2.6-sunburst"}),
        ];
        let selected = latest_image_model(&tied).unwrap();
        tied.reverse();
        assert_eq!(latest_image_model(&tied).unwrap(), selected);
        assert_eq!(selected, "gpt-image-2.6-sunburst");
    }

    #[test]
    fn equivalent_numeric_versions_do_not_treat_zero_padding_as_a_new_release() {
        assert_eq!(
            latest_image_model(&[
                json!({"id":"gpt-image-2.0","created":10}),
                json!({"id":"gpt-image-2","created":20}),
            ])
            .unwrap(),
            "gpt-image-2"
        );
    }

    #[test]
    fn rejects_untrusted_or_unrankable_ids_without_falling_back_to_a_fixed_model() {
        let invalid = vec![
            Value::Null,
            json!({"id":123}),
            json!({"id":"gpt-image-latest"}),
            json!({"id":"gpt-image-2\nsecret"}),
            json!({"id":"gpt-image-2?key=private"}),
            json!({"id":"gpt-image-2-"}),
            json!({"id":"gpt-image-2..6"}),
            json!({"id":"gpt-image-4294967296"}),
            json!({"id":format!("gpt-image-2-{}", "x".repeat(128))}),
            json!({"id":"gpt-6.2-astra"}),
        ];
        let error = latest_image_model(&invalid).unwrap_err().to_string();
        assert!(error.contains("BMCLI_IMAGE_MODEL"));
        assert!(!error.contains("private"));
        assert!(latest_image_model(&[]).is_err());
    }

    #[test]
    fn malformed_created_metadata_does_not_replace_numeric_version_ordering() {
        assert_eq!(
            latest_image_model(&[
                json!({"id":"gpt-image-2","created":-1}),
                json!({"id":"gpt-image-2.6","created":"not a timestamp"}),
            ])
            .unwrap(),
            "gpt-image-2.6"
        );
    }
}
