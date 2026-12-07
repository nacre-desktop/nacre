// SPDX-License-Identifier: GPL-3.0-only
//! W0 desktop data widgets (media, weather, calendar, system): leases follow placement and cover,
//! every session that draws the forms loads them, the weather placeholder, the seed layout for
//! Platform's idle rig and the opt-in default.
use bead::core::Value;
use bead_test::{Config, Harness};
use serde_json::{Value as Json, json};
use std::{collections::BTreeMap, path::Path};

const WIDGETS: [&str; 4] = ["media", "weather", "calendar", "system"];

fn shell() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell")
}

/// The file Platform seeds as `$XDG_CONFIG_HOME/nacre/widgets.json`.
fn seed() -> Json {
    let file: Json = serde_json::from_str(include_str!("widget_data_seed_fixture.json")).unwrap();
    file["layout"].clone()
}

fn data(fixtures: &Path) -> crate::widgets::Data {
    crate::widgets::Data::new(
        crate::dashboard::Choice {
            client: None,
            fixtures: Some(fixtures.into()),
            prefs: None,
        },
        None,
    )
}

fn fixtures() -> std::path::PathBuf {
    shell().join("tests/fixtures/dashboard")
}

fn placed(doc: &Json, covered: bool) -> BTreeMap<String, Value> {
    BTreeMap::from([
        ("widgets.layout".into(), Value::list(vec![doc.clone()])),
        ("bead.desktop.covered".into(), Value::Bool(covered)),
    ])
}

fn with_instances(doc: &Json, keep: &[&str]) -> Json {
    let mut doc = doc.clone();
    let instances: Vec<Json> = doc["hosts"]["canvas"]["instances"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| keep.contains(&item["widget"].as_str().unwrap()))
        .cloned()
        .collect();
    doc["hosts"]["canvas"]["instances"] = Json::Array(instances);
    doc
}

fn harness(entry: &str, values: BTreeMap<String, Value>, width: u32, height: u32) -> Harness {
    let mut stores = crate::desktop::values(&Default::default(), "");
    stores.insert("bead.windows".into(), Value::list(Vec::new()));
    stores.insert("bead.workspaces".into(), Value::list(Vec::new()));
    stores.insert("bead.focused_title".into(), Value::Text(String::new()));
    stores.extend(values);
    Harness::load(
        &shell(),
        Path::new(entry),
        &shell().join("palette.json"),
        stores,
        Config {
            width,
            height,
            scale: 1.,
        },
    )
    .unwrap_or_else(|error| panic!("{entry} loads: {error}"))
}

/// The live (not editing) canvas showing `doc`, with the host's projected data applied as a model.
fn canvas(doc: &Json, data: BTreeMap<String, Value>) -> Harness {
    let mut harness = harness(
        "widgets/editor/canvas.luau",
        BTreeMap::from([
            ("widgets.layout".into(), Value::list(vec![doc.clone()])),
            ("widgets.editing".into(), Value::Bool(false)),
        ]),
        1920,
        1080,
    );
    // Commit checks every projected store is declared with the projected type.
    harness.update(data).unwrap();
    harness
}

fn texts(harness: &Harness) -> Vec<String> {
    harness
        .scene()
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            bead::render::Primitive::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn instance_ids(harness: &Harness) -> Vec<String> {
    harness
        .session
        .view_nodes()
        .iter()
        .filter_map(|node| match &node.metadata {
            Some(Value::List(rows))
                if rows
                    .first()
                    .is_some_and(|row| row["widget_instance"] == true) =>
            {
                rows[0]["iid"].as_str().map(str::to_owned)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn data_leases_follow_canvas_placement_and_cover() {
    let doc = seed();
    let stores = bead::core::Stores::default();
    let mut data = data(&fixtures());
    let projected = data.project(&stores, &placed(&doc, false));
    assert_eq!(data.live(), ["calendar", "media", "system", "weather"]);
    // The dashboard's own projections, with the Weather page's generic keys prefixed.
    assert_eq!(
        projected["dashboard.track"],
        Value::Text("Preview track".into())
    );
    assert_eq!(
        projected["dashboard.weather.metric"],
        Value::Text("9°C".into())
    );
    assert_eq!(
        projected["dashboard.weather.heading"],
        Value::Text("Harbour".into())
    );
    assert!(projected.contains_key("dashboard.gauge.storage.value"));
    assert!(projected.contains_key("dashboard.rows"));
    let declared: Vec<&str> = crate::widgets::DATA_STORES
        .iter()
        .flat_map(|(_, keys)| keys.iter().copied())
        .collect();
    assert!(projected.keys().all(|key| declared.contains(&key.as_str())));

    // Covered: every view parks (no lease) and nothing is projected or rebuilt.
    assert!(data.project(&stores, &placed(&doc, true)).is_empty());
    assert!(data.live().is_empty());
    assert!(!data.project(&stores, &placed(&doc, false)).is_empty());
    assert_eq!(data.live().len(), 4);

    // Only what is placed is leased; an unplaced widget's view (and topic) is dropped.
    data.project(&stores, &placed(&with_instances(&doc, &["weather"]), false));
    assert_eq!(data.live(), ["weather"]);
    let none = with_instances(&doc, &[]);
    assert!(data.project(&stores, &placed(&none, false)).is_empty());
    assert!(data.live().is_empty());

    // A widget placed in the editing draft counts while editing, and only then.
    let mut model = placed(&none, false);
    model.insert("widgets.draft".into(), Value::list(vec![doc.clone()]));
    data.project(&stores, &model);
    assert!(data.live().is_empty());
    model.insert("widgets.editing".into(), Value::Bool(true));
    data.project(&stores, &model);
    assert_eq!(data.live().len(), 4);

    // Covered before any view exists leases nothing either.
    let mut fresh = self::data(&fixtures());
    assert!(fresh.project(&stores, &placed(&doc, true)).is_empty());
    assert!(fresh.live().is_empty());
}

#[test]
fn every_session_that_draws_the_forms_declares_their_data() {
    for behavior in [
        "widgets/editor/behavior.luau",
        "widgets/app/behavior.luau",
        "widgets/drag/behavior.luau",
    ] {
        let path = shell().join(behavior);
        let schema = bead::ui::script::Script::load(&std::fs::read(&path).unwrap(), &path)
            .unwrap()
            .schema()
            .unwrap();
        for (_, keys) in crate::widgets::DATA_STORES {
            for key in keys {
                assert!(schema.contains_key(*key), "{behavior} declares {key}");
            }
        }
    }
}

#[test]
fn the_seed_layout_loads_all_four_widgets_with_their_data_on_the_canvas() {
    let doc = seed();
    let mut data = data(&fixtures());
    let projected = data.project(&bead::core::Stores::default(), &placed(&doc, false));
    let harness = canvas(&doc, projected);
    let ids = instance_ids(&harness);
    for widget in WIDGETS {
        assert!(
            ids.iter().any(|id| id == widget),
            "{widget} placed: {ids:?}"
        );
    }
    let texts = texts(&harness);
    for expected in [
        "Preview track",
        "Preview artist",
        "9°C",
        "Harbour",
        "CPU",
        "Storage",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "{expected} in {texts:?}"
        );
    }
}

/// No location, a failed fetch, a stale snapshot or no daemon: the calm placeholder, no Luau error.
#[test]
fn the_weather_widget_shows_a_calm_placeholder_without_a_fresh_reading() {
    let fixture: Json = serde_json::from_str(include_str!(
        "../../../../shell/tests/fixtures/dashboard/weather.json"
    ))
    .unwrap();
    let failure = json!({"code":"unavailable","message":"Weather unavailable","retry":true});
    let mut stale = fixture.clone();
    stale["health"] = json!({"available":true,"stale":true,"error":failure});
    let mut failed = fixture.clone();
    failed["health"] = json!({"available":false,"stale":false,"error":failure});
    failed.as_object_mut().unwrap().remove("current");
    let mut unset = failed.clone();
    unset["health"] = json!({"available":false,"stale":false});
    let doc = with_instances(&seed(), &["weather"]);
    for (case, snapshot) in [
        ("stale", Some(stale)),
        ("failed", Some(failed)),
        ("unset", Some(unset)),
        ("no daemon", None),
    ] {
        let directory = std::env::temp_dir().join(format!(
            "nacre-widget-weather-{}-{}",
            std::process::id(),
            case.replace(' ', "-")
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let projected = match snapshot {
            Some(snapshot) => {
                std::fs::write(directory.join("weather.json"), snapshot.to_string()).unwrap();
                data(&directory).project(&bead::core::Stores::default(), &placed(&doc, false))
            }
            None => crate::widgets::Data::new(
                crate::dashboard::Choice {
                    client: None,
                    fixtures: None,
                    prefs: None,
                },
                None,
            )
            .project(&bead::core::Stores::default(), &placed(&doc, false)),
        };
        std::fs::remove_dir_all(&directory).unwrap();
        let texts = texts(&canvas(&doc, projected));
        assert!(
            texts.iter().any(|text| text == "Weather unavailable")
                && texts
                    .iter()
                    .any(|text| text == "Set a city to show weather."),
            "{case}: {texts:?}"
        );
        assert!(!texts.iter().any(|text| text == "9°C"), "{case}: {texts:?}");
    }
}

/// A gallery drag of `widget` to the desktop over `doc`.
fn ghost(doc: &Json, widget: &str) -> Harness {
    harness(
        "widgets/drag/ghost.luau",
        BTreeMap::from([
            ("widgets.layout".into(), Value::list(vec![doc.clone()])),
            ("widgets.drag.base".into(), Value::list(vec![doc.clone()])),
            ("widgets.drag.active".into(), Value::Bool(true)),
            ("widgets.drag.phase".into(), Value::Text("dragging".into())),
            (
                "widgets.drag.destination".into(),
                Value::Text("desktop".into()),
            ),
            (
                "widgets.drag.source".into(),
                Value::list(vec![json!({"widget":widget,"host":"canvas",
                    "form":"desktop","settings":{}})]),
            ),
            ("widgets.drag.app_origin_valid".into(), Value::Bool(true)),
            ("widgets.drag.x".into(), Value::Number(400.)),
            ("widgets.drag.y".into(), Value::Number(300.)),
            ("widgets.drag.width".into(), Value::Number(240.)),
            ("widgets.drag.height".into(), Value::Number(160.)),
            ("widgets.drag.grab_x".into(), Value::Number(16.)),
            ("widgets.drag.grab_y".into(), Value::Number(8.)),
        ]),
        1920,
        1080,
    )
}

#[test]
fn the_four_widgets_load_in_the_widgets_app_the_bar_and_the_drag_ghost() {
    // The gallery renders every package's bar and desktop forms; each page renders its own.
    for selected in ["", "media", "media-strip", "weather", "calendar", "system"] {
        let app = harness(
            "widgets/app/main.luau",
            BTreeMap::from([("widgets.selected".into(), Value::Text(selected.into()))]),
            1200,
            800,
        );
        if !selected.is_empty() {
            let title = selected[..1].to_uppercase() + &selected[1..].replace('-', " ");
            assert!(texts(&app).contains(&title), "{selected} page");
        }
    }
    let mut doc = seed();
    let bar = doc["hosts"]["top_bar"]["instances"].as_array_mut().unwrap();
    let all: Vec<&str> = WIDGETS.into_iter().chain(["media-strip"]).collect();
    for (start, widget) in all.iter().enumerate() {
        bar.push(
            json!({"iid":format!("bar-{widget}"),"widget":widget,"host":"top_bar",
            "slot":{"region":"left","start":start + 2,"span":1},"settings":{}}),
        );
    }
    let bar_view = harness(
        "bar/main.luau",
        BTreeMap::from([("widgets.layout".into(), Value::list(vec![doc.clone()]))]),
        1920,
        50,
    );
    let ids = instance_ids(&bar_view);
    for widget in &all {
        assert!(
            ids.contains(&format!("bar-{widget}")),
            "bar {widget}: {ids:?}"
        );
    }
    // A gallery drag to the desktop: the ghost paints the placeholder with the declared defaults.
    for (widget, painted) in [
        ("media", "Playback unavailable"),
        ("media-strip", "Playback unavailable"),
        ("weather", "Weather unavailable"),
        ("calendar", "Calendar"),
        ("system", "CPU"),
    ] {
        let ghost = ghost(&doc, widget);
        let texts = texts(&ghost);
        assert!(
            texts.iter().any(|text| text == painted),
            "{widget} ghost: {texts:?} {:?}",
            ghost
                .session
                .view_nodes()
                .iter()
                .map(|node| &node.id)
                .collect::<Vec<_>>()
        );
    }
}

/// Opt-in: a fresh login (no saved layout) places none of the four, on the bar or the desktop.
#[test]
fn the_default_layout_places_none_of_the_data_widgets() {
    let harness = harness(
        "bar/main.luau",
        BTreeMap::from([("widgets.layout".into(), Value::list(Vec::new()))]),
        1920,
        50,
    );
    let ids = instance_ids(&harness);
    assert!(
        ids.iter().any(|id| id == "launcher"),
        "the default bar renders: {ids:?}"
    );
    assert!(
        ids.iter().all(|id| !WIDGETS.contains(&id.as_str())),
        "{ids:?}"
    );
    let default = include_str!("../../../../shell/widgets/default.luau");
    assert!(
        !default.contains("canvas"),
        "the default places nothing on the desktop"
    );
    for widget in WIDGETS {
        assert!(
            !default.contains(&format!("\"{widget}\"")),
            "default.luau places {widget}"
        );
    }
}

mod spectrum;
mod weather_calendar;

/// A canvas holding only the media strip, at `slot`.
fn strip(x: u32, w: u32) -> Json {
    let mut doc = with_instances(&seed(), &[]);
    doc["hosts"]["canvas"]["instances"] = json!([{"iid":"strip","widget":"media-strip","host":"canvas",
        "settings":{},"slot":{"x":x,"y":96,"w":w,"h":88}}]);
    doc
}

/// The strip shares the media view: one lease for either or both, none when covered or removed.
#[test]
fn the_media_strip_shares_the_media_lease() {
    let stores = bead::core::Stores::default();
    let mut data = data(&fixtures());
    let projected = data.project(&stores, &placed(&strip(0, 1920), false));
    assert_eq!(data.live(), ["media"]);
    assert_eq!(
        projected["dashboard.track"],
        Value::Text("Preview track".into())
    );
    assert!(
        data.project(&stores, &placed(&strip(0, 1920), true))
            .is_empty()
    );
    assert!(data.live().is_empty());
    data.project(&stores, &placed(&strip(0, 1920), false));
    assert_eq!(data.live(), ["media"]);
    data.project(&stores, &placed(&with_instances(&seed(), &[]), false));
    assert!(data.live().is_empty());
    // Media and the strip together: still one view.
    let mut both = with_instances(&seed(), &["media"]);
    both["hosts"]["canvas"]["instances"]
        .as_array_mut()
        .unwrap()
        .extend(
            strip(0, 1920)["hosts"]["canvas"]["instances"]
                .as_array()
                .unwrap()
                .clone(),
        );
    data.project(&stores, &placed(&both, false));
    assert_eq!(data.live(), ["media"]);
}

/// A full-width slot validates and the placeholder shows the track, or the unavailable wording.
#[test]
fn the_media_strip_renders_full_width() {
    let doc = strip(0, 1920);
    let mut data = data(&fixtures());
    let projected = data.project(&bead::core::Stores::default(), &placed(&doc, false));
    let harness = canvas(&doc, projected);
    assert_eq!(instance_ids(&harness), ["strip"]);
    assert!(texts(&harness).iter().any(|text| text == "Preview track"));
    let idle = texts(&canvas(&doc, BTreeMap::new()));
    assert!(
        idle.iter().any(|text| text == "Playback unavailable"),
        "{idle:?}"
    );
    let default = include_str!("../../../../shell/widgets/default.luau");
    assert!(!default.contains("media-strip"));
}
