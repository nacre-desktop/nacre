// SPDX-License-Identifier: GPL-3.0-only
//! B0114 app model coverage without constructing the gallery UI.
use super::*;
use bead::core::Value;
use bead::core::source::Source;
use bead_test::{Config, Harness};
use serde_json::{Value as Json, json};
use std::{collections::BTreeMap, path::Path};

fn model_harness() -> (Harness, std::path::PathBuf) {
    // Tests run in parallel: one directory per call, or one test deletes another's.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let call = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("bead-widget-app-{}-{call}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let app = root.join("widgets/app");
    std::fs::create_dir_all(&app).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    std::fs::copy(source.join("palette.json"), root.join("palette.json")).unwrap();
    std::fs::write(
        app.join("behavior.luau"),
        include_str!("../../../../shell/widgets/app/behavior.luau"),
    )
    .unwrap();
    std::fs::write(
        app.join("main.luau"),
        "local ui=require(\"bead.ui\")\nreturn ui.Box{id=\"root\",width=1,height=1}\n",
    )
    .unwrap();
    let harness = Harness::load(
        &root,
        Path::new("widgets/app/main.luau"),
        &root.join("palette.json"),
        BTreeMap::new(),
        Config {
            width: 800,
            height: 600,
            scale: 1.,
        },
    )
    .unwrap();
    (harness, root)
}

fn catalogue() -> Json {
    json!([{
        "id":"clock",
        "title":"Clock",
        "category":"bar",
        "defaults":{"format":"24","colour_role":"primary"},
        "settings":{"format":{"type":"choice","options":["24","12"]},
            "colour_role":{"type":"choice","options":["primary","secondary","tertiary","neutral"]}},
        "forms":{
            "bar":{"default_style":"time","styles":{"time":{"min_span":1,"max_span":4,"preferred_span":1}}},
            "desktop":{"default_style":"card","styles":{"card":{"min_span":160,"max_span":500,"preferred_span":240}}}
        }
    }])
}

fn document() -> Json {
    json!({
        "version":1,"preset":"Nacre default","future":{"opaque":[7,9]},
        "hosts":{"top_bar":{"tiles":60,"regions":{
            "left":{"start":0,"span":60},"centre":{"start":0,"span":60},"right":{"start":0,"span":60}
        },"instances":[{"iid":"clock","widget":"clock","host":"top_bar",
            "slot":{"region":"left","start":0,"span":1},"settings":{"format":"24","future":"keep"}}]}}
    })
}

fn with_desktop_clock(mut doc: Json) -> Json {
    doc["hosts"]["top_bar"]["instances"][0]["group"] = json!("clock");
    doc["hosts"]["canvas"] = json!({"width":1920,"height":1080,"instances":[{"iid":"clock:desktop",
        "widget":"clock","group":"clock","host":"canvas","slot":{"x":32,"y":32,"w":240,"h":96},
        "settings":{"format":"24","future":"keep"}}]});
    doc
}

fn act(harness: &mut Harness, mut request: Json, doc: &Json) {
    request["document"] = doc.clone();
    request["initial"] = doc.clone();
    request["catalogue"] = catalogue();
    let values = harness
        .session
        .action_values("widgets.edit", Value::list(vec![request]))
        .unwrap();
    harness.update(values).unwrap();
}

#[test]
fn form_toggle_shared_settings_undo_and_unknown_json_round_trip() {
    let (mut harness, root) = model_harness();
    // B0198: placement is drag-only; start from a clock already on the bar and desktop.
    let mut doc = with_desktop_clock(document());
    assert_eq!(doc["future"], json!({"opaque":[7,9]}));
    act(
        &mut harness,
        json!({"op":"setting","widget":"clock","form":"bar","key":"format","value":"12"}),
        &doc,
    );
    let Value::List(draft) = harness.session.stores.get("widgets.draft").unwrap() else {
        panic!("draft is a document list")
    };
    doc = draft[0].clone();
    assert_eq!(
        doc["hosts"]["top_bar"]["instances"][0]["settings"]["format"],
        "12"
    );
    assert_eq!(
        doc["hosts"]["canvas"]["instances"][0]["settings"]["format"],
        "12"
    );

    act(&mut harness, json!({"op":"undo"}), &doc);
    let Value::List(draft) = harness.session.stores.get("widgets.draft").unwrap() else {
        panic!("draft is a document list")
    };
    assert_eq!(
        draft[0]["hosts"]["top_bar"]["instances"][0]["settings"]["format"],
        "24"
    );
    assert_eq!(
        draft[0]["hosts"]["canvas"]["instances"][0]["settings"]["format"],
        "24"
    );
    act(
        &mut harness,
        json!({"op":"default-trigger","value":"hover"}),
        &doc,
    );
    let Value::List(draft) = harness.session.stores.get("widgets.draft").unwrap() else {
        panic!("draft missing")
    };
    assert_eq!(draft[0]["dropdown_trigger"], "hover");
    act(&mut harness, json!({"op":"undo"}), &doc);
    let Value::List(draft) = harness.session.stores.get("widgets.draft").unwrap() else {
        panic!("draft missing")
    };
    assert!(draft[0]["dropdown_trigger"].is_null());
    drop(harness);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn colour_role_is_saved_per_widget_instance_and_shared_by_its_forms() {
    let (mut harness, _root) = model_harness();
    let doc = with_desktop_clock(document());
    act(
        &mut harness,
        json!({"op":"setting","widget":"clock","group":"clock","form":"bar",
            "key":"colour_role","value":"secondary"}),
        &doc,
    );
    let Value::List(draft) = harness.session.stores.get("widgets.draft").unwrap() else {
        panic!("draft missing")
    };
    let doc = &draft[0];
    assert_eq!(
        doc["widgets"]["clock"]["settings"]["colour_role"],
        "secondary"
    );
    assert_eq!(
        doc["hosts"]["top_bar"]["instances"][0]["settings"]["colour_role"],
        "secondary"
    );
    assert_eq!(
        doc["hosts"]["canvas"]["instances"][0]["settings"]["colour_role"],
        "secondary"
    );
}

#[test]
fn display_preview_uses_primary_output_logical_dimensions() {
    let source = bead_test::source::FakeSource::new(json!({
        "health":{"available":true},
        "outputs":[
            {"name":"panel","primary":true,"width":3840,"height":2160,"scale":2.0},
            {"name":"side","width":1920,"height":1080,"scale":1.0}
        ]
    }))
    .unwrap();
    let values = widget_screen_values(&source.snapshot());
    assert_eq!(values["widgets.screen_width"], Value::Number(1920.));
    assert_eq!(values["widgets.screen_height"], Value::Number(1080.));
}

#[test]
fn late_widget_write_ack_preserves_newer_canonical_edits_and_reports_errors() {
    let layout = |name: &str| Value::list(vec![json!({"version":1,"name":name})]);
    let old = layout("old");
    let requested = layout("requested");
    let newer = layout("another writer");
    let canonical = BTreeMap::from([
        ("widgets.layout".into(), newer.clone()),
        ("widgets.rev".into(), Value::Number(9.)),
    ]);
    for error in [None, Some("revision conflict".to_owned())] {
        let changes = widget_write_resolution(
            Some(requested.clone()),
            Some((old.clone(), Value::list(Vec::new()), 7)),
            Some(8),
            error.clone(),
            canonical.clone(),
            true,
        );
        assert_eq!(changes["widgets.layout"], newer);
        assert_eq!(changes["widgets.rev"], Value::Number(9.));
        assert_eq!(
            changes["widgets.error"],
            Value::Text(error.unwrap_or_default())
        );
        assert_eq!(changes["widgets.busy"], Value::Bool(false));
    }
    let changes = widget_write_resolution(
        Some(requested),
        Some((old.clone(), Value::list(Vec::new()), 7)),
        None,
        Some("store unavailable".into()),
        BTreeMap::new(),
        true,
    );
    assert_eq!(changes["widgets.layout"], old);
    assert_eq!(changes["widgets.rev"], Value::Number(7.));
    assert_eq!(
        changes["widgets.error"],
        Value::Text("store unavailable".into())
    );
}

#[test]
fn real_widgets_gallery_shows_descriptions_and_a_persistent_colour_role_control() {
    crate::i18n::init();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let mut values = crate::desktop::values(&Default::default(), "");
    values.insert("bead.desktop.audio".into(), Value::Text("volume_up".into()));
    let mut harness = Harness::load(
        &root,
        Path::new("widgets/app/main.luau"),
        &root.join("palette.json"),
        values,
        Config {
            width: 1200,
            height: 800,
            scale: 1.5,
        },
    )
    .unwrap();
    let has_text = |h: &Harness, value: &str| {
        h.scene().primitives.iter().any(|primitive|
        matches!(primitive, bead::render::Primitive::Text {text,..} if text == value))
    };
    assert!(
        has_text(&harness, "Choose a widget"),
        "first scene: {:?}; nodes: {:?}",
        harness
            .scene()
            .primitives
            .iter()
            .filter_map(|p| match p {
                bead::render::Primitive::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>(),
        harness
            .session
            .view_nodes()
            .iter()
            .map(|n| (&n.label, bead::ui::rect(&n.draw)))
            .collect::<Vec<_>>()
    );
    assert!(has_text(&harness, "Clock"));
    assert!(
        harness
            .session
            .stores
            .get("bead.focused")
            .is_none_or(|value| value == &Value::Text(String::new()))
    );
    harness
        .update(BTreeMap::from([(
            "widgets.selected".into(),
            Value::Text("clock".into()),
        )]))
        .unwrap();
    // B0198b: the stage is a live preview only; the style cards are the drag sources.
    assert!(
        !harness
            .session
            .view_nodes()
            .iter()
            .any(|node| node.drag_action.is_some() && node.id.ends_with("stage-bar"))
    );
    for (suffix, form) in [("style-time", "bar"), ("style-digital-desktop", "desktop")] {
        let source = harness
            .session
            .view_nodes()
            .iter()
            .find(|node| {
                node.drag_action.as_deref() == Some("widgets.drag") && node.id.ends_with(suffix)
            })
            .unwrap_or_else(|| panic!("{suffix} style card is a widget drag source"));
        let rect = bead::ui::rect(&source.draw);
        let candidate = harness
            .session
            .transfer_candidate_at(rect.x + rect.w / 2., rect.y + rect.h / 2.)
            .expect("the visible preview accepts a real pointer drag");
        let Value::List(payload) = candidate.payload else {
            panic!("preview drag payload is a widget record list")
        };
        assert_eq!(payload[0]["widget"], "clock");
        assert_eq!(payload[0]["form"], form);
        assert_eq!(payload[0]["settings"]["colour_role"], "tertiary");
    }
    for expected in ["Colour", "Primary", "Secondary", "Tertiary", "Neutral"] {
        assert!(
            has_text(&harness, expected),
            "clock detail must show the per-instance colour-role choice {expected}"
        );
    }
    let role_button = harness
        .session
        .view_nodes()
        .iter()
        .find(|node| node.label == "Secondary")
        .expect("the colour-role segmented control exposes Secondary");
    let rect = bead::ui::rect(&role_button.draw);
    harness
        .script([bead_test::Input::Click {
            x: rect.x + rect.w / 2.,
            y: rect.y + rect.h / 2.,
        }])
        .unwrap();
    let Value::List(draft) = harness.session.stores.get("widgets.draft").unwrap() else {
        panic!("draft missing after colour-role selection")
    };
    assert_eq!(
        draft[0]["widgets"]["clock"]["settings"]["colour_role"],
        "secondary"
    );
    // D.1: the clock is a top-bar module of its own (index 10 of the default).
    assert_eq!(
        draft[0]["hosts"]["top_bar"]["instances"][10]["settings"]["colour_role"],
        "secondary"
    );
    // B0198b: the style cards (drag sources) sit at the top of the page, no scroll needed.
    let button = harness
        .session
        .view_nodes()
        .iter()
        .find(|node| {
            node.id.ends_with("style-seconds-placed")
                && node.action.as_deref() == Some("widgets.edit")
        })
        .expect("the placed clock's own style tile must be present");
    let rect = bead::ui::rect(&button.draw);
    let rect = button.clip.map_or(rect, |clip| rect.intersect(clip));
    let (x, y) = (rect.x + rect.w / 2., rect.y + rect.h / 2.);
    let action = button
        .action_arg
        .clone()
        .expect("the style card selects its style");
    harness
        .script([bead_test::Input::Pointer { x, y }])
        .unwrap();
    assert!(
        matches!(harness.session.stores.get("bead.hovered"), Some(Value::Text(value)) if value.contains("style-seconds")),
        "style tile receives pointer hover; hovered={:?}, rect={:?}",
        harness.session.stores.get("bead.hovered"),
        rect
    );
    // B0198b: the card is also a drag source, so its click activates on release through the
    // host's transfer path (the bar's widget buttons use the same pattern). Activate the
    // card's own action here; the shell host covers the release routing.
    let values = harness
        .session
        .action_values("widgets.edit", action)
        .unwrap();
    harness.update(values).unwrap();
    let Value::List(draft) = harness.session.stores.get("widgets.draft").unwrap() else {
        panic!("draft missing after style selection")
    };
    assert_eq!(
        draft[0]["hosts"]["top_bar"]["instances"][10]["style"],
        "seconds"
    );
}

#[test]
fn clock_detail_stage_and_style_previews_keep_all_content_inside_their_clips() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let mut stores = crate::desktop::values(&Default::default(), "");
    stores.insert("widgets.selected".into(), Value::Text("clock".into()));
    stores.insert("widgets.preview".into(), Value::list(Vec::new()));
    stores.insert("bar.clock.text".into(), Value::Text("09:08".into()));
    stores.insert("bead.desktop.clock".into(), Value::Text("09:08".into()));
    stores.insert(
        "bead.desktop.clock.seconds".into(),
        Value::Text("09:08:07".into()),
    );
    stores.insert(
        "bead.desktop.clock.date".into(),
        Value::Text("2026-10-25".into()),
    );
    let mut harness = Harness::load(
        &root,
        Path::new("widgets/app/main.luau"),
        &root.join("palette.json"),
        stores,
        Config {
            width: 1200,
            height: 800,
            scale: 1.5,
        },
    )
    .unwrap();
    let detail_scroll = harness
        .session
        .view_nodes()
        .iter()
        .find(|node| node.scroll_store.as_deref() == Some("widgets.detail.scroll"))
        .map(|node| bead::ui::rect(&node.draw))
        .expect("widget detail exposes its scroll region");
    harness
        .script([bead_test::Input::Scroll {
            x: detail_scroll.x + detail_scroll.w / 2.,
            y: detail_scroll.y + detail_scroll.h / 2.,
            delta: 900.,
        }])
        .unwrap();
    let scene = harness.scene();
    let text = |expected: &str| {
        scene.primitives.iter().any(
            |primitive| matches!(primitive,bead::render::Primitive::Text{text,..} if text==expected),
        )
    };
    assert!(
        text("Your screen"),
        "clock detail stage caption was omitted"
    );

    for expected in ["09:08:07", "2026-10-25"] {
        let matches: Vec<_> = scene
            .primitives
            .iter()
            .enumerate()
            .filter_map(|(index, primitive)| match primitive {
                bead::render::Primitive::Text { rect, text, .. } if text == expected => {
                    Some((index, *rect))
                }
                _ => None,
            })
            .collect();
        assert!(!matches.is_empty(), "style previews omitted {expected}");
        for (index, rect) in matches {
            let clip = scene
                .clips
                .get(&index)
                .unwrap_or_else(|| panic!("{expected} preview is missing its clipping frame"));
            // Style cards sit above the stage (B0198b); once scrolled past they are fully clipped.
            if clip.h <= 0. || clip.w <= 0. {
                continue;
            }
            assert!(
                rect.x >= clip.x - 0.01
                    && rect.y >= clip.y - 0.01
                    && rect.x + rect.w <= clip.x + clip.w + 0.01
                    && rect.y + rect.h <= clip.y + clip.h + 0.01,
                "{expected} preview content {rect:?} exceeds its clip {clip:?}"
            );
        }
    }
}

#[test]
fn pill_detail_builds_with_two_pill_copies_on_the_bar() {
    // N0233 B7: the preview bar must scope copies like the live bar, or the second
    // pill's fixed `system-pill` id collides and the detail page fails to build.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let mut doc: Json =
        serde_json::from_str(include_str!("../../tests/widgets-default.json")).unwrap();
    doc["hosts"]["top_bar"]["instances"]
        .as_array_mut()
        .unwrap()
        .push(
            json!({"iid":"pill-2","widget":"pill","group":"pill-2","host":"top_bar","style":"pill",
            "slot":{"region":"right","start":9,"span":1},"children":[]}),
        );
    let mut stores = crate::desktop::values(&Default::default(), "");
    stores.insert("widgets.selected".into(), Value::Text("pill".into()));
    stores.insert("widgets.layout".into(), Value::list(vec![doc]));
    let harness = Harness::load(
        &root,
        Path::new("widgets/app/main.luau"),
        &root.join("palette.json"),
        stores,
        Config {
            width: 1200,
            height: 800,
            scale: 1.5,
        },
    )
    .expect("pill detail builds with two pill copies");
    let ids: Vec<&str> = harness
        .session
        .view_nodes()
        .iter()
        .map(|node| node.id.as_str())
        .filter(|id| id.contains("instance-options.instance-"))
        .collect();
    // D.1: the status pill is drawn from adjacent modules, not placed; the detail lists the pill
    // the user placed.
    assert!(
        ids.iter().any(|id| id.ends_with("instance-pill-2")),
        "the detail lists the placed pill: {ids:?}"
    );
}

#[test]
fn widget_app_stage_uses_the_settings_wallpaper_thumbnail() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let dir = std::env::temp_dir().join(format!("widget-app-wallpaper-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let thumbnail = dir.join("thumbnail.png");
    image::DynamicImage::new_rgb8(32, 18)
        .save(&thumbnail)
        .unwrap();
    let preview = format!("wallpaper:current:{}", thumbnail.display());
    let mut stores = crate::desktop::values(&Default::default(), "");
    stores.insert("widgets.selected".into(), Value::Text("clock".into()));
    stores.insert(
        "settings.items".into(),
        Value::list(vec![json!({
            "id":"section:wallpaper.scene","kind":"section","rows":[
                {"id":"wallpaper-scene","kind":"wallpaper-scene","preview":preview}
            ]
        })]),
    );
    let mut icons = BTreeMap::new();
    icons.insert(preview, thumbnail.clone());
    let harness = Harness::load_with_icons(
        &root,
        Path::new("widgets/app/main.luau"),
        &root.join("palette.json"),
        stores,
        Config {
            width: 1200,
            height: 800,
            scale: 1.,
        },
        icons,
    )
    .unwrap();
    let images: Vec<_> = harness
        .scene()
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            bead::render::Primitive::Image { path, fit, .. } if path == &thumbnail => Some(*fit),
            _ => None,
        })
        .collect();
    assert_eq!(
        images.len(),
        1,
        "the stage renders the current Settings thumbnail once"
    );
    assert!(matches!(images[0], bead::render::ImageFit::Cover));
    let stage_rect = harness
        .scene()
        .primitives
        .iter()
        .find_map(|primitive| match primitive {
            bead::render::Primitive::Image { path, rect, .. } if path == &thumbnail => Some(*rect),
            _ => None,
        })
        .expect("screen-sized wallpaper stage image");
    assert!(
        stage_rect.w > 500.,
        "the output preview should use the taller available stage area"
    );
    assert!(
        (stage_rect.w / stage_rect.h - 1920. / 1080.).abs() < 0.01,
        "stage preserves the output aspect ratio"
    );
    drop(harness);

    let mut plain_stores = crate::desktop::values(&Default::default(), "");
    plain_stores.insert("widgets.selected".into(), Value::Text("clock".into()));
    let plain = Harness::load(
        &root,
        Path::new("widgets/app/main.luau"),
        &root.join("palette.json"),
        plain_stores,
        Config {
            width: 1200,
            height: 800,
            scale: 1.,
        },
    )
    .unwrap();
    assert!(!plain.scene().primitives.iter().any(|primitive|matches!(primitive,
        bead::render::Primitive::Image{path,..} if path.to_string_lossy().contains("wallpaper:current:"))),
        "without the live Settings row, the fake preview remains unchanged");
    drop(plain);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn widget_app_stage_uses_the_presentation_poster_when_no_catalogue_thumbnail_is_ready() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let dir =
        std::env::temp_dir().join(format!("widget-app-poster-fallback-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let poster = dir.join("poster.png");
    image::DynamicImage::new_rgb8(32, 18).save(&poster).unwrap();
    let mut stores = crate::desktop::values(&Default::default(), "");
    stores.insert("widgets.selected".into(), Value::Text("clock".into()));
    let wallpaper_path = format!("wallpaper:current:{}", poster.display());
    stores.insert(
        "widgets.wallpaper.path".into(),
        Value::Text(wallpaper_path.clone()),
    );
    let mut icons = BTreeMap::new();
    icons.insert(wallpaper_path.clone(), poster.clone());
    let harness = Harness::load_with_icons(
        &root,
        Path::new("widgets/app/main.luau"),
        &root.join("palette.json"),
        stores,
        Config {
            width: 1200,
            height: 800,
            scale: 1.,
        },
        icons,
    )
    .unwrap();
    assert!(harness.scene().primitives.iter().any(|primitive| matches!(
        primitive,
        bead::render::Primitive::Image { path, .. } if path == &poster
    )));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The app receives the Settings window's model, so it must declare every key `Settings::project`
/// emits: an undeclared one fails its first frame ("unknown state settings.back", 2026-12-09).
#[test]
fn the_widgets_app_accepts_the_settings_model() {
    let (mut harness, root) = model_harness();
    let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let settings = crate::settings::Settings::new(None, &shell).unwrap();
    let stores = bead::core::Stores::default()
        .reconcile(&BTreeMap::from([(
            "settings.page".into(),
            Value::Text("wallpaper".into()),
        )]))
        .unwrap();
    let model = settings.project(&stores);
    assert!(model.contains_key("settings.back"), "{:?}", model.keys());
    harness.update(model).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

/// The gallery's chips filter on each widget's own category, so a new widget needs no list in the app. The
/// desktop tiles (weather, calendar) used to be reachable only under "All".
#[test]
fn the_gallery_has_a_desktop_category_with_weather_and_calendar() {
    crate::i18n::init();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let mut values = crate::desktop::values(&Default::default(), "");
    values.insert("widgets.category".into(), Value::Text("desktop".into()));
    let harness = Harness::load(
        &root,
        Path::new("widgets/app/main.luau"),
        &root.join("palette.json"),
        values,
        Config {
            width: 1200,
            height: 800,
            scale: 1.5,
        },
    )
    .unwrap();
    let texts: Vec<&str> = harness
        .scene()
        .primitives
        .iter()
        .filter_map(|p| match p {
            bead::render::Primitive::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    // The clock is a default bar module and is listed with the bar's.
    assert!(texts.contains(&"2 widgets"), "{texts:?}");
    // The chip, next to the sidebar's and the cards' own "Desktop" labels.
    let node = harness
        .session
        .view_nodes()
        .iter()
        .any(|node| node.label == "Desktop" && node.action.is_some());
    assert!(node, "no Desktop chip");
}

/// Seen in a nested session: with a digital clock on the desktop at its own preferred size, opening a
/// widget's page failed ("Reload failed", attempt to modify a readonly table). The clock grew its slot in
/// place, and the app's layout document is read-only.
#[test]
fn a_widget_page_opens_with_a_digital_clock_on_the_desktop_at_its_preferred_size() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let doc = json!({"version":1,"preset":"Nacre default","hosts":{
        "top_bar":{"tiles":60,"mode":"content","regions":{"left":{"start":0,"span":60},
            "centre":{"start":0,"span":60},"right":{"start":0,"span":60}},"instances":[]},
        "canvas":{"width":1920,"height":1200,"instances":[{"iid":"clock-2","widget":"clock","group":"clock-2",
            "host":"canvas","style":"digital","settings":{},"slot":{"x":40,"y":60,"w":420,"h":220}}]}},
        "widgets":{"clock-2":{"widget":"clock","settings":{},"forms":{"desktop":{"enabled":true,"style":"digital","placement":{}}}}}});
    let mut stores = crate::desktop::values(&Default::default(), "");
    stores.insert("widgets.layout".into(), Value::list(vec![doc]));
    stores.insert("widgets.selected".into(), Value::Text("clock".into()));
    stores.insert("widgets.preview".into(), Value::list(Vec::new()));
    stores.insert("bead.desktop.clock".into(), Value::Text("21:21".into()));
    stores.insert(
        "bead.desktop.clock.date".into(),
        Value::Text("2026-12-22".into()),
    );
    let harness = Harness::load(
        &root,
        Path::new("widgets/app/main.luau"),
        &root.join("palette.json"),
        stores,
        Config {
            width: 1200,
            height: 800,
            scale: 1.5,
        },
    )
    .unwrap();
    // The page is there: the style strip names the clock's desktop styles.
    assert!(harness.scene().primitives.iter().any(
        |primitive| matches!(primitive, bead::render::Primitive::Text { text, .. } if text == "Digital")
    ));
}

/// The Containers filter holds one widget: "1 widget", not "1 widgets".
#[test]
fn the_gallery_counts_one_widget_in_the_singular() {
    crate::i18n::init();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let mut values = crate::desktop::values(&Default::default(), "");
    values.insert("widgets.category".into(), Value::Text("containers".into()));
    let harness = Harness::load(
        &root,
        Path::new("widgets/app/main.luau"),
        &root.join("palette.json"),
        values,
        Config {
            width: 1200,
            height: 800,
            scale: 1.5,
        },
    )
    .unwrap();
    let texts: Vec<&str> = harness
        .scene()
        .primitives
        .iter()
        .filter_map(|p| match p {
            bead::render::Primitive::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.contains(&"1 widget"), "{texts:?}");
}
