// SPDX-License-Identifier: GPL-3.0-only
//! Shell strings: the built-in English table and `tr` for Rust-side text.
//! The same table backs the Luau `tr`, so a daemon-less preview reads correctly.
const BUILTIN: &str = include_str!("../../../shell/i18n/en.json");
pub fn init() {
    crate::theme::init();
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| bead::ui::i18n::set_builtin(BUILTIN));
}
/// The daemon's catalog. A fresh process already draws the built-in English, and installing a first
/// catalog that only repeats it reloads every open view (a cold chat's second Reload), so it is skipped.
pub fn install(revision: u64, entries: bead::ui::i18n::Entries) {
    if bead::ui::i18n::revision() == 0 && repeats_builtin(&entries) {
        return;
    }
    bead::ui::i18n::install(revision, entries);
}
fn repeats_builtin(entries: &bead::ui::i18n::Entries) -> bool {
    serde_json::from_str::<bead::ui::i18n::Entries>(BUILTIN).is_ok_and(|builtin| {
        entries
            .iter()
            .all(|(id, text)| builtin.get(id) == Some(text))
    })
}
pub fn tr(id: &str, args: &[(&str, &str)]) -> String {
    init();
    bead::ui::i18n::tr(id, args)
}
pub fn tr_n(id: &str, count: u64, args: &[(&str, &str)]) -> String {
    init();
    bead::ui::i18n::tr_n(id, count, args)
}
/// A key combo as every view shows it (the launcher chip, Settings, the Super+K sheet, Welcome's
/// caps): the `shortcuts` topic's `SUPER+SHIFT+RETURN` reads `Super+Shift+Enter`. Names in capitals
/// are title-cased and a few are renamed; mixed-case names such as `XF86AudioMute` or `Mod5` stay as
/// the compositor wrote them, and so does a single letter.
pub fn key_label(combo: &str) -> String {
    let parts = combo
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty());
    let label = |part: &str| {
        let upper = part.to_ascii_uppercase();
        match upper.as_str() {
            "RETURN" => "Enter".into(),
            "ESCAPE" => "Esc".into(),
            "PERIOD" => ".".into(),
            "COMMA" => ",".into(),
            _ if part.len() > 1 && part == upper => part
                .chars()
                .enumerate()
                .map(|(i, c)| if i == 0 { c } else { c.to_ascii_lowercase() })
                .collect(),
            _ => part.to_owned(),
        }
    };
    parts.map(label).collect::<Vec<String>>().join("+")
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs, path::Path};

    #[test]
    fn key_labels_title_case_capitals_rename_a_few_and_keep_mixed_case() {
        for (topic, label) in [
            ("SUPER+V", "Super+V"),
            (
                "SUPER+CTRL+ALT+SHIFT+Page_Down",
                "Super+Ctrl+Alt+Shift+Page_Down",
            ),
            ("SUPER+SPACE", "Super+Space"),
            ("SUPER+RETURN", "Super+Enter"),
            ("SUPER+Escape", "Super+Esc"),
            ("SUPER+PERIOD", "Super+."),
            ("SUPER+COMMA", "Super+,"),
            ("SUPER+Mod5+Space", "Super+Mod5+Space"),
            ("Super + K", "Super+K"),
            ("Print", "Print"),
            ("XF86AudioMute", "XF86AudioMute"),
            ("L", "L"),
            ("ÆØ+Å", "ÆØ+Å"),
        ] {
            assert_eq!(super::key_label(topic), label, "{topic}");
        }
    }

    const SURFACES: [&str; 14] = [
        "bar",
        "extras",
        "panel",
        "dashboard",
        "launcher",
        "osd",
        "notifications",
        "settings",
        "colors",
        "welcome",
        "prompt",
        "widgets",
        "brain",
        "common",
    ];
    fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if (path.extension().is_some_and(|e| e == "luau" || e == "rs")
                && !path.ends_with("i18n.rs"))
                // The Settings registry names its label ids in JSON (B0083).
                || (path.extension().is_some_and(|e| e == "json")
                    && path.parent().is_some_and(|p| p.ends_with("settings/registry")))
                // First-party plugins name their title ids in plugin.toml (B0203).
                || path.ends_with("plugin.toml")
            {
                out.push(path);
            }
        }
    }
    /// Every `bead.<surface>.<name>` literal in the shell sources.
    fn used() -> BTreeSet<String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        sources(&root.join("src"), &mut files);
        sources(&root.join("../../shell"), &mut files);
        let mut ids = BTreeSet::new();
        for file in files {
            let text = fs::read_to_string(&file).unwrap();
            for (at, _) in text.match_indices("\"bead.") {
                let rest = &text[at + 1..];
                let id = &rest[..rest.find('"').unwrap_or(0)];
                // Embedded widget module names are imports, not message IDs.
                if id
                    .strip_prefix("bead.widgets.")
                    .is_some_and(|name| bead::widgets::source(name).is_some())
                {
                    continue;
                }
                let mut parts = id.split('.');
                let (_, surface, name) = (parts.next(), parts.next(), parts.next());
                if surface.is_some_and(|s| SURFACES.contains(&s)) && name.is_some() {
                    ids.insert(id.to_owned());
                }
            }
        }
        ids
    }
    #[test]
    fn a_fresh_process_skips_the_daemons_english_catalog_so_no_open_view_reloads() {
        // What the daemon serves for English: the `bead.` ids of this same table.
        let english: bead::ui::i18n::Entries =
            serde_json::from_str::<bead::ui::i18n::Entries>(super::BUILTIN)
                .unwrap()
                .into_iter()
                .filter(|(id, _)| id.starts_with("bead."))
                .collect();
        super::init();
        super::install(1, english.clone());
        // Nothing installed, so no catalog listener ran: a cold chat's runtime gets no second Reload.
        assert_eq!(bead::ui::i18n::revision(), 0);
        let mut translated = english;
        let id = translated.keys().next().unwrap().clone();
        translated.insert(id, bead::ui::i18n::Message::Text("Oversatt".into()));
        assert!(!super::repeats_builtin(&translated));
    }
    #[test]
    fn the_english_table_and_the_sources_agree() {
        let english: std::collections::BTreeMap<String, bead::ui::i18n::Message> =
            serde_json::from_str(include_str!("../../../shell/i18n/en.json")).unwrap();
        let context: std::collections::BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../../shell/i18n/context.json")).unwrap();
        let used = used();
        let known: BTreeSet<_> = english.keys().cloned().collect();
        assert_eq!(
            used.difference(&known).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "ids used by the shell without English text"
        );
        assert_eq!(
            known.difference(&used).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "English ids no source uses"
        );
        assert_eq!(known, context.keys().cloned().collect::<BTreeSet<_>>());
        assert!(context.values().all(|note| note.len() >= 20));
        for id in &known {
            let parts: Vec<_> = id.split('.').collect();
            assert!(
                parts.len() == 3
                    && parts[0] == "bead"
                    && SURFACES.contains(&parts[1])
                    && parts[2].split('-').all(|w| {
                        !w.is_empty()
                            && w.bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                    }),
                "{id}"
            );
        }
    }
    #[test]
    fn plural_and_placeholder_text_comes_from_the_builtin_table() {
        assert_eq!(
            super::tr_n("bead.dashboard.updates-count", 1, &[]),
            "1 update"
        );
        assert_eq!(
            super::tr_n("bead.dashboard.updates-count", 3, &[]),
            "3 updates"
        );
        assert_eq!(
            super::tr("bead.panel.signal-strength", &[("percent", "40")]),
            "Signal strength 40%"
        );
        assert_eq!(super::tr("bead.nope.missing", &[]), "bead.nope.missing");
    }
}
