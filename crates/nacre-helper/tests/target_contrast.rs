//! The accent roles each exporter paints must keep their contrast through Orient plus lacquer.
//! The roles come from the shipped templates, so a template that paints the wrong role fails here.
use nacre_helper::lacquer::{apply, recolour};
use orient_core::{colour::contrast, palette::generate, text};
use serde_json::{json, Map, Value};
use std::{fs, path::Path};

const SEEDS: [&str; 5] = ["ec114d", "99122d", "9e2b29", "471211", "6e393c"];

/// Every role named in `{{...}}` between each `start` and the next `end` of a shipped template.
fn roles_in(file: &str, start: &str, end: &str) -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../nacre/shell-tools")
        .join(file);
    let source = fs::read_to_string(path).unwrap();
    let mut roles = Vec::new();
    for (at, _) in source.match_indices(start) {
        let rest = &source[at..];
        for part in rest[..rest.find(end).unwrap_or(rest.len())]
            .split("{{")
            .skip(1)
        {
            roles.push(part[..part.find("}}").unwrap()].to_owned());
        }
    }
    assert!(!roles.is_empty(), "{file}: no role after {start:?}");
    roles
}

#[test]
fn exporter_roles_hold_their_contrast() {
    for seed in SEEDS {
        for light in [false, true] {
            for neutral in [false, true] {
                let mode = if light { "light" } else { "dark" };
                let mut colours = generate(seed, &json!({"mode": mode})).unwrap();
                recolour(&mut colours, light, "e6d9c4", neutral);
                holds(&colours, light, &format!("{seed} {mode} neutral={neutral}"));
                // A wallpaper document: the accents, text ones included, start from its clusters (a big yellow, a
                // small blue and the seed), so the primary the exporters paint is a fitted cluster, not the key.
                let clusters = [("e0c020", 0.3), ("3060e0", 0.01), (seed, 0.01)]
                    .map(|(hex, coverage)| json!({"hex": hex, "coverage": coverage}));
                let mut palette = json!({
                    "mode": mode,
                    "source": {"body": {"dark": {"hex": "201414"}, "light": {"hex": "e6d9c4"}}, "clusters": clusters},
                    "roleSources": {"primary": {"type": "derived"}, "secondary": {"type": "derived"}, "tertiary": {"type": "derived"}},
                    "colours": generate(seed, &json!({"mode": mode})).unwrap(),
                });
                apply(&mut palette, neutral).unwrap();
                let colours = palette["colours"].as_object().unwrap();
                holds(
                    colours,
                    light,
                    &format!("{seed} {mode} neutral={neutral} clusters"),
                );
            }
        }
    }
}

fn holds(colours: &Map<String, Value>, light: bool, tag: &str) {
    let ratio = |fg: &str, bg: &str, min: f64| {
        let r = contrast(text(colours, fg).unwrap(), text(colours, bg).unwrap()).unwrap();
        assert!(r >= min, "{fg} on {bg} = {r:.2} < {min}: {tag}");
    };
    // text accents on the surfaces they sit on, and their labels
    for bg in [
        "surface",
        "surfaceContainerLow",
        "surfaceContainerLowest",
        "surfaceContainer",
    ] {
        ratio("primary", bg, 4.5);
    }
    ratio("onPrimary", "primary", 4.5);
    // GTK3 and GTK4 accent button
    for file in ["gtk3-colors.css.in", "gtk4-colors.css.in"] {
        let bg = &roles_in(file, "@define-color accent_bg_color", ";")[0];
        let fg = &roles_in(file, "@define-color accent_fg_color", ";")[0];
        ratio(fg, bg, 4.5);
        ratio(bg, "surface", 3.0);
    }
    // niri and Hyprland active borders
    let borders = [
        roles_in(
            "compositor_backends/niri/palette.kdl.in",
            " active-color",
            "\n",
        ),
        roles_in(
            "compositor_backends/niri/palette.kdl.in",
            " active-gradient",
            "angle",
        ),
        roles_in(
            "compositor_backends/hyprland/palette.lua.in",
            "active_border={",
            "angle",
        ),
    ];
    for role in borders.concat() {
        ratio(&role, "surface", 3.0);
    }
    // kitty paints the vivid role on its own ground (the dark ground; light uses a dark inverse ground)
    if !light {
        ratio("primaryVivid", "surfaceContainerLow", 3.0);
    }
    // Discord mention: text on the accent container
    let fg = &roles_in("discord-theme.css.in", "--mention-foreground:", ";")[0];
    let bg = &roles_in("discord-theme.css.in", "--mention-background:", ";")[0];
    ratio(fg, bg, 4.5);
    // rofi accent, Chromium text, Spicetify button
    for role in roles_in("rofi-colors.rasi.in", "accent:", ";") {
        for ground in ["surface", "surfaceContainer"] {
            ratio(&role, ground, 4.5);
        }
    }
    ratio("onSurface", "frame", 4.5);
    for role in roles_in("spicetify-colors.ini.in", "button ", "\n") {
        ratio(&role, "surface", 3.0);
    }
}
