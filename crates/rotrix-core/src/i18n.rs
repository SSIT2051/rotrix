//! i18n catalogue and key lookup.
//!
//! The locale JSON files are the ones shipped by Motrix (`src/shared/locales/*`,
//! MIT licensed, see THIRD_PARTY_NOTICES.md). Keys resolve with a dotted path,
//! fall back to `en-US`, and finally to the key itself — the same behaviour as
//! i18next's `fallbackLng` chain.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

macro_rules! locales {
    ($($code:literal => $file:literal),+ $(,)?) => {
        pub const SUPPORTED_LOCALES: &[&str] = &[$($code),+];

        fn raw_locale(code: &str) -> Option<&'static str> {
            match code {
                $($code => Some(include_str!(concat!("../locales/", $file))),)+
                _ => None,
            }
        }
    };
}

locales! {
    "ar" => "ar.json",
    "bg" => "bg.json",
    "ca" => "ca.json",
    "de" => "de.json",
    "el" => "el.json",
    "en-US" => "en-US.json",
    "es" => "es.json",
    "fa" => "fa.json",
    "fr" => "fr.json",
    "hu" => "hu.json",
    "id" => "id.json",
    "it" => "it.json",
    "ja" => "ja.json",
    "ko" => "ko.json",
    "nb" => "nb.json",
    "nl" => "nl.json",
    "pl" => "pl.json",
    "pt-BR" => "pt-BR.json",
    "ro" => "ro.json",
    "ru" => "ru.json",
    "sv" => "sv.json",
    "th" => "th.json",
    "tr" => "tr.json",
    "uk" => "uk.json",
    "vi" => "vi.json",
    "zh-CN" => "zh-CN.json",
    "zh-TW" => "zh-TW.json",
}

pub const FALLBACK_LOCALE: &str = "en-US";

fn catalog() -> &'static HashMap<String, Value> {
    static CATALOG: OnceLock<HashMap<String, Value>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut map = HashMap::new();
        for code in SUPPORTED_LOCALES {
            if let Some(raw) = raw_locale(code) {
                match serde_json::from_str::<Value>(raw) {
                    Ok(value) => {
                        map.insert((*code).to_string(), value);
                    }
                    Err(error) => tracing::error!(locale = %code, %error, "locale failed to parse"),
                }
            }
        }
        map
    })
}

/// Resolve a language preference (`system` accepts the platform hint) to a
/// shipped locale. Mirrors Motrix `languagePreferenceSchema` resolution.
pub fn resolve_locale(preference: &str, platform_language: &str) -> String {
    if preference != "system" && SUPPORTED_LOCALES.contains(&preference) {
        return preference.to_string();
    }
    let normalized = platform_language.replace('_', "-");
    let lower = normalized.to_ascii_lowercase();
    for code in SUPPORTED_LOCALES {
        if code.to_ascii_lowercase() == lower {
            return (*code).to_string();
        }
    }
    let base = lower.split('-').next().unwrap_or("");
    if base == "zh" {
        return if lower.contains("tw") || lower.contains("hk") || lower.contains("hant") {
            "zh-TW".to_string()
        } else {
            "zh-CN".to_string()
        };
    }
    if base == "pt" {
        return "pt-BR".to_string();
    }
    for code in SUPPORTED_LOCALES {
        if code.split('-').next().unwrap_or("") == base {
            return (*code).to_string();
        }
    }
    FALLBACK_LOCALE.to_string()
}

fn lookup<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let mut current = value;
    for part in key.split('.') {
        current = current.get(part)?;
    }
    Some(current)
}

/// Translate `key` for `locale`, falling back to `en-US` and then the key.
pub fn translate(locale: &str, key: &str) -> String {
    let catalog = catalog();
    if let Some(value) = catalog.get(locale).and_then(|value| lookup(value, key)) {
        return render(value);
    }
    if locale != FALLBACK_LOCALE {
        if let Some(value) = catalog
            .get(FALLBACK_LOCALE)
            .and_then(|value| lookup(value, key))
        {
            return render(value);
        }
    }
    key.to_string()
}

fn render(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Substitute `{{name}}` placeholders like i18next.
pub fn interpolate(template: &str, params: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (key, value) in params {
        out = out.replace(&format!("{{{{{key}}}}}"), value);
    }
    out
}

/// A whole locale tree, for the settings language picker.
pub fn locale_catalog(locale: &str) -> Value {
    catalog().get(locale).cloned().unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_shipped_locales_parse_and_have_nav_keys() {
        let catalog = catalog();
        assert_eq!(catalog.len(), SUPPORTED_LOCALES.len());
        for code in SUPPORTED_LOCALES {
            let value = catalog.get(*code).expect("locale present");
            assert!(value.get("nav").is_some(), "{code} missing nav");
            assert!(
                value["nav"].get("downloads").is_some(),
                "{code} missing nav.downloads"
            );
        }
    }

    #[test]
    fn translation_falls_back_to_english_then_key() {
        assert_eq!(translate("en-US", "nav.downloads"), "Downloads");
        assert_eq!(translate("zh-CN", "nav.downloads"), "下载");
        // Missing in one locale: falls back to en-US.
        assert_eq!(translate("xx", "nav.downloads"), "Downloads");
        assert_eq!(translate("en-US", "does.not.exist"), "does.not.exist");
    }

    #[test]
    fn locale_resolution_matches_platform_tags() {
        assert_eq!(resolve_locale("system", "en_GB"), "en-US");
        assert_eq!(resolve_locale("system", "zh_Hant_TW"), "zh-TW");
        assert_eq!(resolve_locale("system", "zh-Hans-CN"), "zh-CN");
        assert_eq!(resolve_locale("system", "pt_PT"), "pt-BR");
        assert_eq!(resolve_locale("system", "de-DE"), "de");
        assert_eq!(resolve_locale("ja", "de-DE"), "ja");
        assert_eq!(resolve_locale("system", "xx-YY"), "en-US");
    }

    #[test]
    fn interpolation_matches_i18next_placeholders() {
        assert_eq!(
            interpolate("Removed {{count}} tasks", &[("count", "3")]),
            "Removed 3 tasks"
        );
    }
}
