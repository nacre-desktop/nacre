//! The Settings registry's value contract, shared by RPC and hand-edit validation.
use serde_json::Value;
use std::sync::OnceLock;

pub fn descriptors() -> &'static [Value] {
    static REGISTRY: OnceLock<Value> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../../shell/settings/registry/settings.json"
        ))
        .expect("checked-in Settings registry")
    })["settings"]
        .as_array()
        .expect("settings array")
}

fn js_space(c: char) -> bool {
    matches!(c, '\u{0009}'..='\u{000d}' | '\u{0020}' | '\u{00a0}' | '\u{1680}' |
        '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' |
        '\u{3000}' | '\u{feff}')
}

pub fn valid_value(setting: &Value, value: &Value) -> bool {
    let kind = setting["type"].as_str().unwrap_or("");
    let valid = match kind {
        "boolean" => value.is_boolean(),
        // Free text (a path, a font, a place name) is one bounded line.
        "string" => value.as_str().is_some_and(|text| {
            text.encode_utf16().count() <= 4096 && !text.chars().any(char::is_control)
        }),
        "array" => value.is_array(),
        "integer" => value
            .as_f64()
            .is_some_and(|n| n.is_finite() && n.fract() == 0.0),
        "number" => value.as_f64().is_some_and(f64::is_finite),
        "enum" => setting["options"].as_array().is_some_and(|options| {
            options.iter().any(|option| {
                let expected = &option["value"];
                expected == value
                    || expected.is_number()
                        && value.is_number()
                        && expected.as_f64() == value.as_f64()
            }) || nacre_protocol::settings::saved_source(setting, value)
        }),
        _ => false,
    };
    if !valid {
        return false;
    }
    if kind == "array" {
        let items = value.as_array().expect("checked array");
        let entity = setting["entityType"].as_str().unwrap_or("");
        if [
            "app",
            "command",
            "text-list",
            "navigation-order",
            "navigation-hidden",
        ]
        .contains(&entity)
            && (items.len() > 512
                || items.iter().any(|item| {
                    item.as_str()
                        .is_none_or(|s| s.encode_utf16().count() > 4096 || s.contains('\0'))
                }))
        {
            return false;
        }
        if entity == "command"
            && items
                .first()
                .and_then(Value::as_str)
                .is_none_or(|s| s.trim_matches(js_space).is_empty())
        {
            return false;
        }
        // The session runner refuses the whole list for one bad row (10 = its workspace cap).
        // Keep the frozen JavaScript corpus exact for planned rows: they remain generic arrays
        // until a consumer exists. Apply the stronger contracts only once the backend is live.
        let live = setting["backend"] != "planned";
        if live
            && entity == "startup"
            && (items.len() > 64
                || items
                    .iter()
                    .any(|row| crate::launchers::validate_startup(row, 10).is_err()))
        {
            return false;
        }
        // A closed list (top-bar modules): known values only, each once.
        if live {
            if let Some(choices) = setting["choices"].as_array() {
                let mut seen = std::collections::BTreeSet::new();
                if !items.iter().all(|item| {
                    choices.iter().any(|c| &c["value"] == item) && seen.insert(item.to_string())
                }) {
                    return false;
                }
            }
        }
    }
    if let Some(range) = setting.get("range") {
        // All registry ranges currently have numeric types; no JS coercion is needed.
        let Some(number) = value.as_f64() else {
            return false;
        };
        let (Some(min), Some(max), Some(step)) = (
            range["min"].as_f64(),
            range["max"].as_f64(),
            range["step"].as_f64(),
        ) else {
            return false;
        };
        let steps = (number - min) / step;
        if number < min || number > max || (steps - steps.round()).abs() > 0.00001 {
            return false;
        }
    }
    true
}

fn developer_mode() -> bool {
    std::env::var("NACRE_DEVELOPER_MODE").is_ok_and(|value| value == "1")
}

pub(crate) fn value_with_developer(setting: &Value, value: &Value, developer: bool) -> bool {
    valid_value(setting, value)
        || developer
            && value == "pseudo"
            && setting["store"]["id"] == "desktop"
            && setting["store"]["key"]
                .as_array()
                .is_some_and(|key| key.len() == 1 && key[0] == "language")
}

/// The controller's existing developer-only language is not a public enum option.
/// Keep the raw registry validator exact while sharing its explicit runtime gate.
pub fn configured_value(setting: &Value, value: &Value) -> bool {
    value_with_developer(setting, value, developer_mode())
}

/// Lists checked beyond the frozen registry contract (which accepts any array). Dashboard page
/// lists: at most 32 lowercase page identifiers. Launcher workflow lists: what the workflow
/// tool itself writes. Other keys always pass.
pub fn extras_list(store: &str, key: &str, value: &Value) -> bool {
    let items = value.as_array();
    match (store, key) {
        ("dashboard-extras", "enabled" | "order") => items.is_some_and(|items| {
            items.len() <= 32
                && items.iter().all(|item| {
                    item.as_str().is_some_and(|id| {
                        !id.is_empty()
                            && id.len() <= 64
                            && id
                                .bytes()
                                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
                    })
                })
        }),
        ("launcher-workflows", "entries") => items.is_some_and(|items| {
            items.len() <= 300
                && items
                    .iter()
                    .all(|v| crate::launcher_workflows::validate(v).is_ok())
        }),
        ("launcher-workflows", "roots") => items.is_some_and(|items| {
            items.len() <= 32
                && items.iter().all(|v| {
                    v.as_str().is_some_and(|s| {
                        std::path::Path::new(s).is_absolute()
                            && s != "/"
                            && s.len() <= 4096
                            && !s.contains('\0')
                    })
                })
        }),
        _ => true,
    }
}

pub fn descriptor(store: &str, key: &[String]) -> Option<&'static Value> {
    descriptors().iter().find(|setting| {
        setting["backend"] != "planned"
            && setting["store"]["id"] == store
            && setting["store"]["key"].as_array().is_some_and(|path| {
                path.iter()
                    .map(Value::as_str)
                    .eq(key.iter().map(|s| Some(s.as_str())))
            })
    })
}

pub fn document(store: &str, data: &Value) -> bool {
    document_with_developer(store, data, developer_mode())
}

pub fn power_idle_minutes(data: &Value, key: &str) -> u64 {
    data["idle"][key]
        .as_f64()
        .filter(|n| n.is_finite() && n.fract() == 0.0 && (0.0..=60.0).contains(n))
        .unwrap_or(0.0) as u64
}

/// The idle sleep minutes the user chose (plugged in, on battery); None is a key never set.
/// The legacy `idle.sleep` is ignored: Settings has no control for it and shows only the two new keys.
fn power_idle_sleep_chosen(data: &Value) -> (Option<u64>, Option<u64>) {
    let chosen = |key: &str| data["idle"].get(key).map(|_| power_idle_minutes(data, key));
    (chosen("sleep_ac"), chosen("sleep_battery"))
}

/// Idle sleep minutes (plugged in, on battery), 0 = never; unset keys read as the registry defaults.
pub fn power_idle_sleep(data: &Value) -> (u64, u64) {
    let (ac, battery) = power_idle_sleep_chosen(data);
    (ac.unwrap_or(0), battery.unwrap_or(30))
}

pub fn power_idle_valid(data: &Value) -> bool {
    let dim = power_idle_minutes(data, "dim");
    // Only chosen values: the 30-minute battery default must not reject an older dim of 30 or more.
    let (ac, battery) = power_idle_sleep_chosen(data);
    [ac, battery]
        .into_iter()
        .flatten()
        .all(|sleep| dim == 0 || sleep == 0 || dim < sleep)
}

/// The critical-battery threshold (percent) and grace (seconds), None when switched off.
/// Missing keys read as the registry defaults (on, 5 %, 60 s); its ranges keep the rest in bounds.
pub fn power_critical(data: &Value) -> Option<(u32, u32)> {
    let critical = &data["critical"];
    let number = |key: &str, default: f64| critical[key].as_f64().unwrap_or(default) as u32;
    (critical["enabled"] != false).then(|| (number("percent", 5.0), number("grace", 60.0)))
}

fn document_with_developer(store: &str, data: &Value, developer: bool) -> bool {
    if store == "power" && !power_idle_valid(data) {
        return false;
    }
    if store == "widgets" {
        return data.as_object().is_some_and(|object| {
            object.len() == 1
                && object.get("layout").is_some_and(|value| {
                    (value.is_null() || value.is_object())
                        && serde_json::to_vec(value).is_ok_and(|bytes| bytes.len() <= 256 * 1024)
                })
        });
    }
    if store == "battery-alerts" {
        return data.is_object()
            && data
                .get("severity")
                .is_none_or(|v| v.as_u64().is_some_and(|n| n <= 2));
    }
    descriptors()
        .iter()
        .filter(|s| s["store"]["id"] == store && s["backend"] != "planned")
        .all(|s| {
            let Some(path) = s["store"]["key"].as_array() else {
                return false;
            };
            let mut value = data;
            for key in path {
                let Some(next) = key.as_str().and_then(|key| value.get(key)) else {
                    return true;
                };
                value = next;
            }
            value_with_developer(s, value, developer)
        })
}

/// A cold start's per-key fallback: each registry key that fails its descriptor, then every
/// key of a failed power idle order, takes its value in `defaults` or is removed (the registry
/// default). Other keys keep their values. Returns the dotted names of the keys it reset.
pub fn fallback(store: &str, data: &mut Value, defaults: &Value) -> Vec<String> {
    fn reset(data: &mut Value, defaults: &Value, keys: &[Vec<&str>]) {
        for path in keys {
            let Some((last, parents)) = path.split_last() else {
                continue;
            };
            let default = path.iter().try_fold(defaults, |value, key| value.get(key));
            let parent = parents
                .iter()
                .try_fold(&mut *data, |value, key| value.get_mut(key));
            if let Some(parent) = parent.and_then(Value::as_object_mut) {
                match default {
                    Some(default) => parent.insert((*last).into(), default.clone()),
                    None => parent.remove(*last),
                };
            }
        }
    }
    let developer = developer_mode();
    let mut keys: Vec<Vec<&str>> = descriptors()
        .iter()
        .filter(|s| s["store"]["id"] == store && s["backend"] != "planned")
        .filter_map(|s| {
            let path: Vec<&str> = s["store"]["key"]
                .as_array()?
                .iter()
                .map(Value::as_str)
                .collect::<Option<_>>()?;
            let value = path.iter().try_fold(&*data, |value, key| value.get(key))?;
            (!value_with_developer(s, value, developer)).then_some(path)
        })
        .collect();
    reset(data, defaults, &keys);
    if store == "power" && !power_idle_valid(data) {
        let idle: Vec<Vec<&str>> = ["dim", "sleep_ac", "sleep_battery"]
            .into_iter()
            .filter(|key| data["idle"].get(key).is_some())
            .map(|key| vec!["idle", key])
            .collect();
        reset(data, defaults, &idle);
        keys.extend(idle);
    }
    keys.iter().map(|path| path.join(".")).collect()
}

/// The existing confirmed launcher-history action clears these two owned
/// fields. It does not grant callers a generic writer for unregistered keys.
pub fn history_reset(key: &[String], value: &Value) -> bool {
    key.len() == 1
        && match key[0].as_str() {
            "recent" => value.as_array().is_some_and(Vec::is_empty),
            "usage" => value.as_object().is_some_and(serde_json::Map::is_empty),
            _ => false,
        }
}

/// The fields the existing native providers already produce. No new store or
/// path permission is granted; unrelated fields may only survive unchanged.
pub fn provider_field(store: &str, key: &str, value: &Value) -> bool {
    if let Some(setting) = descriptor(store, &[key.into()]) {
        return valid_value(setting, value) && extras_list(store, key, value);
    }
    match (store, key) {
        ("colors", "favorites") => value.as_array().is_some_and(|v| v.len() <= 64),
        ("colors", "history") => value.as_array().is_some_and(|v| v.len() <= 20),
        ("colors", "wallpapers") => value.is_object(),
        ("colors", "appThemes") => value.as_object().is_some_and(|values| {
            values.iter().all(|(key, value)| {
                [
                    "gtk3", "gtk4", "qt", "kde", "kitty", "rofi", "lock", "login", "chromium",
                    "discord", "spotify",
                ]
                .contains(&key.as_str())
                    && value.is_boolean()
            })
        }),
        ("colors", "lastApplied") => value.as_str().is_some_and(|s| s.len() <= 128),
        // dashboard-data writes them although Settings hides their rows (backend: planned):
        // the tool's own rule, the one each dashboard snapshot applies.
        ("dashboard", "homeZone" | "homeCity") => {
            crate::dashboard_data::validate(&serde_json::json!({ key: value })).is_ok()
        }
        ("apps", "emoji") => value.as_array().is_some_and(|items| {
            !items.is_empty()
                && items.len() <= 32
                && items.iter().all(|v| {
                    v.as_str()
                        .is_some_and(|s| !s.contains('\0') && s.len() <= 4096)
                })
        }),
        ("launcher-workflows", "entries" | "roots") => extras_list(store, key, value),
        ("wallpaper-picker", "rotationAnchorMs") => value.as_i64().is_some_and(|v| v >= 0),
        ("wallpaper-picker", "kind") => value
            .as_str()
            .is_some_and(|s| ["static", "dynamic"].contains(&s)),
        ("wallpaper-picker", "rotationKind") => value
            .as_str()
            .is_some_and(|s| ["all", "static", "dynamic"].contains(&s)),
        ("wallpaper-picker", "motionMode") => value
            .as_str()
            .is_some_and(|s| ["full", "battery", "still"].contains(&s)),
        ("wallpaper-picker", "paletteMode") => value
            .as_str()
            .is_some_and(|s| ["dark", "light"].contains(&s)),
        ("wallpaper-picker", "palettePersonality") => value.as_str().is_some_and(|s| {
            [
                "natural", "pigment", "harmony", "pop", "mist", "vivid", "pearl", "tide",
            ]
            .contains(&s)
        }),
        (
            "wallpaper-picker",
            "paused"
            | "pauseCovered"
            | "rotationEnabled"
            | "rotationShuffle"
            | "paletteHarmony"
            | "paletteAutoMode"
            | "paletteBackgroundFromWallpaper",
        ) => value.is_boolean(),
        ("wallpaper-picker", "rotationMinutes") => {
            value.as_i64().is_some_and(|n| (5..=1440).contains(&n))
        }
        _ => false,
    }
}

pub fn provider_key(store: &str, key: &str) -> bool {
    descriptor(store, &[key.into()]).is_some()
        || match store {
            "apps" => key == "emoji",
            "launcher-workflows" => ["entries", "roots"].contains(&key),
            "dashboard" => ["homeZone", "homeCity"].contains(&key),
            "colors" => [
                "favorites",
                "history",
                "wallpapers",
                "lastApplied",
                "appThemes",
            ]
            .contains(&key),
            "wallpaper-picker" => [
                "kind",
                "rotationKind",
                "motionMode",
                "paletteMode",
                "palettePersonality",
                "palettePreset",
                "paused",
                "pauseCovered",
                "rotationEnabled",
                "rotationShuffle",
                "paletteHarmony",
                "paletteAutoMode",
                "paletteBackgroundFromWallpaper",
                "rotationMinutes",
                "rotationAnchorMs",
            ]
            .contains(&key),
            _ => false,
        }
}

/// All direct top-level keys owned by an existing native provider. This is
/// used only to verify a whole-document replacement's deletion intent.
pub fn provider_keys(store: &str) -> Vec<String> {
    let mut keys = descriptors()
        .iter()
        .filter(|setting| setting["store"]["id"] == store && setting["backend"] != "planned")
        .filter_map(|setting| {
            let path = setting["store"]["key"].as_array()?;
            (path.len() == 1)
                .then(|| path[0].as_str())
                .flatten()
                .filter(|key| provider_key(store, key))
                .map(str::to_owned)
        })
        .collect::<std::collections::BTreeSet<_>>();
    let extra: &[&str] = match store {
        "apps" => &["emoji"],
        "launcher-workflows" => &["entries", "roots"],
        "dashboard" => &["homeZone", "homeCity"],
        "colors" => &[
            "favorites",
            "history",
            "wallpapers",
            "lastApplied",
            "appThemes",
        ],
        "wallpaper-picker" => &[
            "kind",
            "rotationKind",
            "motionMode",
            "paletteMode",
            "palettePersonality",
            "palettePreset",
            "paused",
            "pauseCovered",
            "rotationEnabled",
            "rotationShuffle",
            "paletteHarmony",
            "paletteAutoMode",
            "paletteBackgroundFromWallpaper",
            "rotationMinutes",
            "rotationAnchorMs",
        ],
        _ => &[],
    };
    keys.extend(extra.iter().map(|key| (*key).to_owned()));
    keys.into_iter().collect()
}

pub fn provider_change(store: &str, key: &str, value: &Value, previous: Option<&Value>) -> bool {
    if store == "cli" && key == "orient" {
        let Some(incoming) = value.as_object() else {
            return false;
        };
        let mut incoming = incoming.clone();
        let Some(accents) = incoming.remove("accents") else {
            return false;
        };
        let Some(accents) = accents.as_object() else {
            return false;
        };
        if accents.iter().any(|(path, value)| {
            path.contains('\0')
                || value
                    .as_str()
                    .is_none_or(|s| s.len() > 4096 || s.contains('\0'))
        }) {
            return false;
        }
        let mut old = previous
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        old.remove("accents");
        return incoming == old;
    }
    if store == "colors" && key == "appThemes" {
        return value.as_object().is_some_and(|values| {
            values.iter().all(|(key, value)| {
                ([
                    "gtk3", "gtk4", "qt", "kde", "kitty", "rofi", "lock", "login", "chromium",
                    "discord", "spotify",
                ]
                .contains(&key.as_str())
                    && value.is_boolean())
                    || previous.and_then(|p| p.get(key)) == Some(value)
            })
        });
    }
    provider_field(store, key, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The dashboard's own keys take dashboard-data's rule, the one its snapshot applies.
    #[test]
    fn dashboard_home_keys_take_the_tools_rule() {
        assert!(!provider_field("dashboard", "homeZone", &json!("Bad/Zone")));
        assert!(provider_field(
            "dashboard",
            "homeZone",
            &json!("Europe/Oslo")
        ));
        // DEL is not below 32: the tool takes it, so the daemon does too.
        assert!(provider_field(
            "dashboard",
            "homeCity",
            &json!("Oslo\u{7f}")
        ));
        assert!(!provider_field("dashboard", "homeCity", &json!("a\nb")));
    }

    #[test]
    fn pseudo_language_keeps_the_existing_explicit_developer_gate() {
        let language = descriptor("desktop", &["language".into()]).unwrap();
        assert!(!valid_value(language, &json!("pseudo")));
        assert!(!value_with_developer(language, &json!("pseudo"), false));
        assert!(value_with_developer(language, &json!("pseudo"), true));
        assert!(value_with_developer(language, &json!("en"), false));
        assert!(!value_with_developer(language, &json!("unknown"), true));
        let other = json!({"type":"enum","options":[],"store":{"id":"desktop","key":["other"]}});
        assert!(!value_with_developer(&other, &json!("pseudo"), true));
    }

    #[test]
    fn the_palette_source_takes_saved_palettes_and_bundles_but_no_free_text() {
        let picker = |value: &str| json!({"palettePreset":value,"rotationMinutes":15});
        for value in [
            "wallpaper",
            "ocean",
            "favorite:0123456789abcdef",
            "bundle:rose-pine",
        ] {
            assert!(document_with_developer(
                "wallpaper-picker",
                &picker(value),
                false
            ));
            assert!(provider_field(
                "wallpaper-picker",
                "palettePreset",
                &json!(value)
            ));
        }
        let long = format!("bundle:{}", "a".repeat(65));
        for value in [
            "unknown",
            "favorite:0123456789ABCDEF",
            "favorite:0123",
            "favorite:0123456789abcde/",
            "bundle:",
            "bundle:../x",
            "bundle:a\0",
            long.as_str(),
        ] {
            assert!(!document_with_developer(
                "wallpaper-picker",
                &picker(value),
                false
            ));
            assert!(!provider_field(
                "wallpaper-picker",
                "palettePreset",
                &json!(value)
            ));
        }
        let other = descriptor("wallpaper-picker", &["kind".into()]);
        assert!(other.is_none_or(|s| !valid_value(s, &json!("bundle:rose-pine"))));
    }

    #[test]
    fn developer_documents_keep_all_other_registry_checks() {
        let pseudo = json!({"language":"pseudo","dnd":true});
        assert!(!document_with_developer("desktop", &pseudo, false));
        assert!(document_with_developer("desktop", &pseudo, true));
        assert!(!document_with_developer(
            "desktop",
            &json!({"language":"pseudo","dnd":"invalid"}),
            true
        ));
    }

    // Keep the frozen JavaScript corpus unchanged; new descriptors receive live coverage here.
    #[test]
    fn app_theming_targets_have_fresh_boolean_validation_coverage() {
        for target in ["chromium", "discord", "spotify"] {
            let setting = descriptor("colors", &["appThemes".into(), target.into()]).unwrap();
            let expected_id = format!("colors/app-theming.targets.{target}");
            assert_eq!(setting["id"].as_str(), Some(expected_id.as_str()));
            assert!(valid_value(setting, &json!(true)));
            assert!(valid_value(setting, &json!(false)));
            assert!(!valid_value(setting, &json!("true")));
            let mut values = serde_json::Map::new();
            values.insert(target.into(), json!(true));
            let value = Value::Object(values);
            assert!(provider_field("colors", "appThemes", &value));
            assert!(provider_change(
                "colors",
                "appThemes",
                &value,
                Some(&json!({}))
            ));
        }
    }

    #[test]
    fn startup_entries_and_top_bar_modules_are_validated_as_closed_lists() {
        let startup = descriptor("profile", &["startup".into()]).unwrap();
        let row = json!({"label":"Browser","workspace":1,"argv":["browser"],"classes":["Browser"]});
        assert!(valid_value(startup, &json!([row.clone()])));
        assert!(valid_value(startup, &json!([])));
        let mut extra = row.clone();
        extra["unexpected"] = json!(true);
        assert!(!valid_value(startup, &json!([extra])));
        let mut invalid_workspace = row.clone();
        invalid_workspace["workspace"] = json!(0);
        assert!(!valid_value(startup, &json!([invalid_workspace])));
        let mut invalid_argv = row;
        invalid_argv["argv"] = json!([]);
        assert!(!valid_value(startup, &json!([invalid_argv])));

        let modules = descriptor("desktop", &["modules".into()]).unwrap();
        assert!(valid_value(modules, &json!(["launcher", "clock"])));
        assert!(valid_value(modules, &json!([])));
        assert!(!valid_value(modules, &json!(["unknown"])));
        assert!(!valid_value(modules, &json!(["clock", "clock"])));
    }

    /// F10: free text is bounded and single-line where it enters, whatever its reader does.
    #[test]
    fn strings_are_capped_and_take_no_control_characters() {
        // Home city is hidden (backend: planned), so it has no descriptor; weather location is live free text.
        for (store, key) in [
            ("dashboard", "calendarFile"),
            ("desktop", "weatherLocation"),
        ] {
            let setting = descriptor(store, &[key.into()]).unwrap();
            assert!(valid_value(setting, &json!("")));
            assert!(valid_value(setting, &json!("/home/user/Kalender ø.ics")));
            assert!(valid_value(setting, &json!("x".repeat(4096))));
            for bad in [
                "a\nb".to_owned(),
                "a\0b".into(),
                "a\u{1b}b".into(),
                "x".repeat(4097),
            ] {
                assert!(!valid_value(setting, &json!(bad)), "{bad:?}");
            }
        }
        let folder = descriptor("cli", &["wallpaper".into(), "directory".into()]).unwrap();
        assert!(!valid_value(folder, &json!("~/Pictures\n")));
        assert!(!document_with_developer(
            "dashboard",
            &json!({"calendarFile":"/tmp/a\n.ics"}),
            false
        ));
    }

    /// F10: launcher workflow lists take what their own tool writes, and nothing else.
    #[test]
    fn workflow_lists_are_checked_like_the_workflow_tool_checks_them() {
        let entry = json!({"id":"a","type":"bookmark","label":"Docs","icon":"","url":"https://example.org"});
        assert!(extras_list(
            "launcher-workflows",
            "entries",
            &json!([entry])
        ));
        assert!(extras_list(
            "launcher-workflows",
            "roots",
            &json!(["/srv/projects"])
        ));
        for (key, bad) in [
            ("entries", json!([42])),
            ("entries", json!([""])),
            ("entries", json!([{"id":"a","type":"unknown","label":"x"}])),
            ("roots", json!([""])),
            ("roots", json!(["relative"])),
            ("roots", json!(["/"])),
            ("roots", json!([42])),
        ] {
            assert!(!extras_list("launcher-workflows", key, &bad), "{key} {bad}");
            assert!(
                !provider_field("launcher-workflows", key, &bad),
                "{key} {bad}"
            );
        }
        assert!(provider_field(
            "launcher-workflows",
            "entries",
            &json!([entry])
        ));
    }

    /// F10: once the registry lists `choices` for a plain list, only those values pass.
    #[test]
    fn a_plain_list_with_choices_is_closed() {
        let pages = json!({"type":"array","choices":[{"value":"today"},{"value":"media"}]});
        assert!(valid_value(&pages, &json!(["media", "today"])));
        for bad in [
            json!(["bogus"]),
            json!([42]),
            json!([{}]),
            json!(["today", "today"]),
        ] {
            assert!(!valid_value(&pages, &bad), "{bad}");
        }
    }

    #[test]
    fn ui_and_helper_load_the_same_registry_files() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for (name, embedded) in [
            (
                "settings.json",
                include_str!("../../../../shell/settings/registry/settings.json"),
            ),
            (
                "navigation.json",
                include_str!("../../../../shell/settings/registry/navigation.json"),
            ),
        ] {
            assert_eq!(
                std::fs::read(root.join("../../shell/settings/registry").join(name)).unwrap(),
                embedded.as_bytes()
            );
        }
    }

    #[test]
    fn frozen_javascript_values_match_exactly() {
        let reference: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/settings-values-reference.json"
        ))
        .unwrap();
        let cases = reference["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 2185);
        for (index, case) in cases.iter().enumerate() {
            let setting = &reference["settings"][case["setting"].as_u64().unwrap() as usize];
            let value = &reference["values"][case["value"].as_u64().unwrap() as usize];
            assert_eq!(
                valid_value(setting, value),
                case["valid"].as_bool().unwrap(),
                "case {index}: {}",
                setting["id"]
            );
        }
    }

    #[test]
    fn power_idle_defaults_and_cross_field_order_are_validated() {
        assert!(power_idle_valid(&json!({})));
        assert!(power_idle_valid(
            &json!({"idle":{"dim":0,"sleep_battery":5}})
        ));
        assert!(power_idle_valid(
            &json!({"idle":{"dim":5,"sleep_battery":30}})
        ));
        assert!(!power_idle_valid(
            &json!({"idle":{"dim":30,"sleep_battery":30}})
        ));
        assert!(!power_idle_valid(
            &json!({"idle":{"dim":31,"sleep_battery":30}})
        ));
        assert_eq!(power_idle_minutes(&json!({"idle":{"dim":5.0}}), "dim"), 5);
        assert!(!power_idle_valid(
            &json!({"idle":{"dim":30.0,"sleep_battery":30.0}})
        ));
        // Split sleep: dim precedes each chosen non-zero value; the battery default never rejects.
        assert!(power_idle_valid(
            &json!({"idle":{"dim":10,"sleep_ac":0,"sleep_battery":30}})
        ));
        assert!(!power_idle_valid(
            &json!({"idle":{"dim":20,"sleep_ac":20,"sleep_battery":30}})
        ));
        assert!(!power_idle_valid(
            &json!({"idle":{"dim":45,"sleep_battery":30}})
        ));
        assert!(power_idle_valid(&json!({"idle":{"dim":45}})));
        // A legacy `sleep` is ignored by the validation too.
        assert!(power_idle_valid(&json!({"idle":{"dim":20,"sleep":10}})));
    }

    #[test]
    fn idle_sleep_defaults_never_on_ac_and_30_minutes_on_battery_and_ignores_the_legacy_key() {
        for (idle, expected) in [
            (json!({}), (0, 30)),
            // What Settings shows for a store holding only the legacy key.
            (json!({"sleep":15}), (0, 30)),
            (json!({"sleep":0}), (0, 30)),
            (json!({"sleep":10,"sleep_ac":20}), (20, 30)),
            (json!({"sleep":10,"sleep_battery":0}), (0, 0)),
            (json!({"sleep_ac":20,"sleep_battery":45}), (20, 45)),
        ] {
            assert_eq!(
                power_idle_sleep(&json!({ "idle": idle })),
                expected,
                "{idle}"
            );
        }
        assert_eq!(power_idle_sleep(&Value::Null), (0, 30));
        for (key, default) in [("sleep_ac", 0), ("sleep_battery", 30)] {
            let setting = descriptor("power", &["idle".into(), key.into()]).unwrap();
            assert_eq!(setting["default"], default, "{key}");
            assert_eq!(setting["visibleWhen"]["capability"], "powerIdle", "{key}");
        }
        assert!(descriptor("power", &["idle".into(), "sleep".into()]).is_none());
    }

    #[test]
    fn critical_battery_keys_default_on_and_stay_in_bounds() {
        assert_eq!(power_critical(&json!({})), Some((5, 60)));
        assert_eq!(power_critical(&Value::Null), Some((5, 60)));
        assert_eq!(
            power_critical(&json!({"critical":{"percent":10,"grace":120.0}})),
            Some((10, 120))
        );
        assert_eq!(power_critical(&json!({"critical":{"enabled":false}})), None);
        for (key, default) in [
            ("enabled", json!(true)),
            ("percent", json!(5)),
            ("grace", json!(60)),
        ] {
            let setting = descriptor("power", &["critical".into(), key.into()]).unwrap();
            assert_eq!(setting["default"], default, "{key}");
        }
        for (critical, valid) in [
            (json!({"enabled":true,"percent":2,"grace":15}), true),
            (json!({"percent":15,"grace":300}), true),
            (json!({"percent":1}), false),
            (json!({"percent":16}), false),
            (json!({"percent":5.5}), false),
            (json!({"grace":10}), false),
            (json!({"grace":305}), false),
            (json!({"enabled":"yes"}), false),
        ] {
            let document = json!({"critical": critical});
            assert_eq!(
                document_with_developer("power", &document, false),
                valid,
                "{critical}"
            );
        }
        // An RPC set checks the one key against the same registry range.
        let grace = descriptor("power", &["critical".into(), "grace".into()]).unwrap();
        assert!(valid_value(grace, &json!(300)));
        assert!(!valid_value(grace, &json!(301)) && !valid_value(grace, &json!(14)));
    }
}
