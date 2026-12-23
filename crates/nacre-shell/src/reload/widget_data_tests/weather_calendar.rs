// SPDX-License-Identifier: GPL-3.0-only
//! The weather and calendar desktop tiles: what they show from the fixture projections, the
//! calendar's month grid and buttons, and every state in the light and dark palettes. With
//! `NACRE_WIDGET_SHOTS=<folder>` the states are also saved there as PNGs over a flat wallpaper.
use super::*;

const MARGIN: u32 = 24;

/// One tile alone on a canvas of its size plus a margin: the fixture projection, then `values`.
fn tile(
    widget: &str,
    (w, h): (u32, u32),
    palette: &str,
    values: BTreeMap<String, Value>,
) -> Harness {
    let mut doc = with_instances(&seed(), &[widget]);
    let canvas = &mut doc["hosts"]["canvas"];
    canvas["width"] = json!(w + 2 * MARGIN);
    canvas["height"] = json!(h + 2 * MARGIN);
    canvas["instances"][0]["slot"] = json!({"x": MARGIN, "y": MARGIN, "w": w, "h": h});
    let mut stores = crate::desktop::values(&Default::default(), "");
    stores.insert("bead.windows".into(), Value::list(Vec::new()));
    stores.insert("bead.workspaces".into(), Value::list(Vec::new()));
    stores.insert("bead.focused_title".into(), Value::Text(String::new()));
    stores.insert("widgets.layout".into(), Value::list(vec![doc.clone()]));
    stores.insert("widgets.editing".into(), Value::Bool(false));
    let mut harness = Harness::load(
        &shell(),
        Path::new("widgets/editor/canvas.luau"),
        &shell().join(palette),
        stores,
        Config {
            width: w + 2 * MARGIN,
            height: h + 2 * MARGIN,
            scale: 1.,
        },
    )
    .unwrap_or_else(|error| panic!("{widget} canvas loads: {error}"));
    let mut model = data(&fixtures()).project(&bead::core::Stores::default(), &placed(&doc, false));
    model.extend(values);
    harness.update(model).unwrap();
    harness
}

/// February 2024 with today on the 29th (the calendar fixture's date).
fn february() -> BTreeMap<String, Value> {
    BTreeMap::from([
        ("calendar.ready".into(), Value::Bool(true)),
        ("calendar.initialized".into(), Value::Bool(true)),
        ("calendar.today".into(), Value::Text("2024-02-29".into())),
        ("calendar.year".into(), Value::Number(2024.)),
        ("calendar.month".into(), Value::Number(2.)),
        ("calendar.first_weekday".into(), Value::Number(1.)),
    ])
}

/// The 42 day labels, after the weekday header that ends on Sunday.
fn grid(harness: &Harness) -> Vec<String> {
    let texts = texts(harness);
    let from = texts
        .iter()
        .position(|text| text == "Sun")
        .expect("weekday header")
        + 1;
    texts[from..from + 42].to_vec()
}

#[test]
fn the_weather_tile_shows_the_reading_and_the_next_days_when_they_fit() {
    let texts = texts(&tile(
        "weather",
        (360, 180),
        "palette.json",
        BTreeMap::new(),
    ));
    // WMO 3 is the Weather page's `cloud` glyph. The fixture's 2024-03-01..03 are Friday to
    // Sunday; today's row is not repeated.
    for expected in [
        "cloud", "9°C", "Cloudy", "Harbour", "Fri", "Sat", "Sun", "11°C", "4°C",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "{expected} in {texts:?}"
        );
    }
    assert!(!texts.iter().any(|text| text == "Thu"), "{texts:?}");
    let short = super::texts(&tile(
        "weather",
        (360, 100),
        "palette.json",
        BTreeMap::new(),
    ));
    assert!(short.iter().any(|text| text == "9°C"), "{short:?}");
    assert!(
        !short.iter().any(|text| text == "Fri"),
        "a short tile drops the outlook: {short:?}"
    );
}

#[test]
fn the_calendar_tile_draws_the_monday_first_month_and_browses_with_its_buttons() {
    let mut harness = tile("calendar", (360, 240), "palette.json", february());
    let texts = texts(&harness);
    assert!(texts.iter().any(|text| text == "February"), "{texts:?}");
    assert!(texts.iter().any(|text| text.trim() == "2024"), "{texts:?}");
    let days = grid(&harness);
    // 1 February 2024 is a Thursday: three January days lead, 29 February is followed by March.
    assert_eq!(days[..4], ["29", "30", "31", "1"]);
    assert_eq!(
        (days[31].as_str(), days[32].as_str(), days[41].as_str()),
        ("29", "1", "10")
    );
    let next = harness
        .session
        .view_nodes()
        .iter()
        .find(|node| node.label == "Next month")
        .map(|node| bead::ui::rect(&node.draw))
        .expect("next month button");
    // A canvas widget is a drag source, so its buttons act on the release.
    harness
        .script([
            bead_test::Input::Click {
                x: next.x + next.w / 2.,
                y: next.y + next.h / 2.,
            },
            bead_test::Input::Release,
        ])
        .unwrap();
    assert_eq!(
        harness.session.stores.get("calendar.month"),
        Some(&Value::Number(3.))
    );
    assert_eq!(
        harness.session.stores.get("calendar.follow_today"),
        Some(&Value::Bool(false))
    );
    assert!(super::texts(&harness).iter().any(|text| text == "March"));
    // 1 March 2024 is a Friday, after the leap day.
    assert_eq!(grid(&harness)[..5], ["26", "27", "28", "29", "1"]);
}

/// Every state renders in both palettes; with NACRE_WIDGET_SHOTS set they are saved for review.
#[test]
fn the_weather_and_calendar_tiles_render_every_state_in_light_and_dark() {
    let shots = std::env::var_os("NACRE_WIDGET_SHOTS").map(std::path::PathBuf::from);
    let not_ready = |key: &str| BTreeMap::from([(key.to_owned(), Value::Bool(false))]);
    for (mode, palette, wallpaper) in [
        ("dark", "palette.json", [24u8, 28, 40]),
        (
            "light",
            "tests/fixtures/palette-light.json",
            [214, 218, 226],
        ),
    ] {
        for (name, widget, size, values) in [
            ("weather", "weather", (360, 180), BTreeMap::new()),
            ("weather-short", "weather", (360, 110), BTreeMap::new()),
            (
                "weather-unavailable",
                "weather",
                (360, 180),
                not_ready("dashboard.weather.ready"),
            ),
            ("calendar", "calendar", (360, 240), february()),
            (
                "calendar-unavailable",
                "calendar",
                (360, 240),
                not_ready("calendar.ready"),
            ),
        ] {
            // At the canvas origin: the harness scene carries a presentation offset.
            let mut frame = tile(widget, size, palette, values)
                .pose((0., 0.), 1.)
                .unwrap();
            let Some(folder) = &shots else { continue };
            // Straight alpha over a flat wallpaper, so the PNG shows the tile as it sits on a desktop.
            for pixel in frame.pixels.as_chunks_mut::<4>().0 {
                let alpha = u32::from(pixel[3]);
                for (channel, under) in pixel[..3].iter_mut().zip(wallpaper) {
                    *channel = ((u32::from(*channel) * alpha + u32::from(under) * (255 - alpha))
                        / 255) as u8;
                }
                pixel[3] = 255;
            }
            std::fs::create_dir_all(folder).unwrap();
            frame
                .save(&folder.join(format!("{name}-{mode}.png")))
                .unwrap();
        }
    }
}

/// The tile follows the one first-weekday store: Sunday first when a setting says so.
#[test]
fn the_calendar_tile_starts_the_week_on_the_projected_first_weekday() {
    let mut stores = february();
    stores.insert("calendar.first_weekday".into(), Value::Number(0.));
    let texts = texts(&tile("calendar", (360, 240), "palette.json", stores));
    let sunday = texts.iter().position(|text| text == "Sun").unwrap();
    assert_eq!(
        texts[sunday..sunday + 7],
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
    );
    // 1 February 2024 is a Thursday: four January days lead.
    assert_eq!(
        texts[sunday + 7..sunday + 12],
        ["28", "29", "30", "31", "1"]
    );
}
