use nacre_menu::{config, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
#[test]
fn frozen_js_menu_overrides_errors_and_builtin_fallback_match() -> Result<()> {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(include_bytes!("fixtures/config.json.gz").as_slice())
        .read_to_end(&mut bytes)?;
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        "0fe6d2de867204a54f7156c44e1a8f7f440ca5fbad460b9660a31ee5bf3aaa58"
    );
    let r: Value = serde_json::from_slice(&bytes)?;
    for case in r["cases"].as_array().unwrap() {
        let actual = config::merge(r["base"].as_str().unwrap(), case["input"].as_str().unwrap())
            .map_err(|e| -> nacre_menu::Error { e.into() })?;
        assert_eq!(actual, case["result"], "{}", case["name"]);
    }
    Ok(())
}

/// SH-1203-14: a user row at or under a retired page (a hide, a label, a child) is skipped; it must not
/// reject the whole extension and with it every other user customisation.
#[test]
fn user_rows_naming_retired_pages_keep_the_rest_of_the_extension() -> Result<()> {
    let base = include_str!("../../../nacre/shell-tools/launcher-menu.json");
    let mine = r#"{"id":"setup.mine","kind":"action","label":"Mine","operation":"url","value":"https://example.org"}"#;
    for retired in [
        r#"{"id":"setup.wifi-networks","hidden":true}"#,
        r#"{"id":"setup.bluetooth-devices","label":"Devices"}"#,
        r#"{"id":"style.accents.teal","kind":"action","label":"Teal","operation":"url","value":"https://example.org"}"#,
    ] {
        let user = format!(r#"{{"version":1,"entries":[{retired},{mine}]}}"#);
        let merged = config::merge(base, &user).map_err(|e| -> nacre_menu::Error { e.into() })?;
        assert_eq!(merged["error"], "", "{retired}");
        let ids: Vec<_> = merged["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        assert!(ids.contains(&"setup.mine"), "{retired}");
        assert!(
            !ids.iter().any(|id| id.starts_with("style.accents")
                || id.starts_with("setup.wifi-networks")
                || id.starts_with("setup.bluetooth-devices")),
            "{retired}"
        );
    }
    Ok(())
}
