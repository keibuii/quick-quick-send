//! `QQS_<SECTION>__<KEY>` environment overrides, applied to the raw TOML table.

use super::ConfigError;

/// Prefix of environment overrides.
const ENV_PREFIX: &str = "QQS_";
/// Separator between sections and the key in an override name.
const ENV_SEPARATOR: &str = "__";

/// Applies `QQS_<SECTION>__<KEY>=value` overrides. Variables without the
/// separator (such as the benchmark's `QQS_WS_ADDR`) are not overrides.
///
/// The value is parsed as a TOML value (`5`, `0.9`, `true`, `["a"]`), or kept
/// as a string if it does not parse or the key already holds a string, so
/// `QQS_BUDGET__MONTHLY_EGRESS=6TB` works without quoting.
pub(super) fn apply(
    table: &mut toml::Table,
    env: impl IntoIterator<Item = (String, String)>,
) -> Result<(), ConfigError> {
    for (var, raw) in env {
        let Some(name) = var.strip_prefix(ENV_PREFIX) else {
            continue;
        };
        if !name.contains(ENV_SEPARATOR) {
            continue;
        }
        let err = |reason: &str| ConfigError::Env {
            var: var.clone(),
            reason: reason.to_owned(),
        };
        let path: Vec<String> = name.split(ENV_SEPARATOR).map(str::to_lowercase).collect();
        if path.iter().any(String::is_empty) {
            return Err(err("empty section or key"));
        }
        let Some((key, sections)) = path.split_last() else {
            return Err(err("empty name"));
        };
        let mut node = &mut *table;
        for section in sections {
            node = node
                .entry(section.clone())
                .or_insert_with(|| toml::Value::Table(toml::Table::new()))
                .as_table_mut()
                .ok_or_else(|| err(&format!("{section} is not a section")))?;
        }
        let value = match node.get(key) {
            Some(toml::Value::String(_)) => toml::Value::String(raw),
            Some(toml::Value::Table(_)) => return Err(err("cannot replace a whole section")),
            _ => parse_env_value(&raw),
        };
        node.insert(key.clone(), value);
    }
    Ok(())
}

fn parse_env_value(raw: &str) -> toml::Value {
    format!("v = {raw}")
        .parse::<toml::Table>()
        .ok()
        .and_then(|mut t| t.remove("v"))
        .unwrap_or_else(|| toml::Value::String(raw.to_owned()))
}
