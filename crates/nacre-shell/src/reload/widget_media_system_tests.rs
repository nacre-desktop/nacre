// SPDX-License-Identifier: GPL-3.0-only
//! The media and system desktop tiles: every state renders calmly at the preferred and resized
//! slots, and the media progress line follows its bound fraction. With `NACRE_WIDGET_SHOTS=<dir>`
//! each tile is also saved at its preferred size in the dark and light palettes for review.
use bead::core::Value;
use bead::render::{Primitive, Rect};
use bead_test::{Config, Harness};
use serde_json::json;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::OnceLock,
};

const MARGIN: u32 = 24;
const DARK: &str = "palette.json";
const LIGHT: &str = "tests/fixtures/palette-light.json";

fn shell() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell")
}

/// A stand-in cover: a violet-to-blue gradient.
fn art() -> PathBuf {
    static ART: OnceLock<PathBuf> = OnceLock::new();
    ART.get_or_init(|| {
        let path =
            std::env::temp_dir().join(format!("nacre-widget-art-{}.png", std::process::id()));
        image::RgbaImage::from_fn(240, 240, |x, y| {
            image::Rgba([
                (150 - x / 4) as u8,
                (60 + y / 6) as u8,
                (170 + x / 4) as u8,
                255,
            ])
        })
        .save_with_format(&path, image::ImageFormat::Png)
        .unwrap();
        path
    })
    .clone()
}

/// The live canvas with only `widget`, placed `w`x`h` at `MARGIN`, after `data` arrives as a model.
fn tile(widget: &str, (w, h): (u32, u32), data: &[(&str, Value)], palette: &str) -> Harness {
    let doc = json!({"version":1,"preset":"Nacre default","hosts":{
        "top_bar":{"tiles":60,"mode":"content","regions":{"left":{"start":0,"span":60},
            "centre":{"start":0,"span":60},"right":{"start":0,"span":60}},"instances":[]},
        "canvas":{"width":w+2*MARGIN,"height":h+2*MARGIN,"instances":[{"iid":widget,"widget":widget,
            "host":"canvas","settings":{},"slot":{"x":MARGIN,"y":MARGIN,"w":w,"h":h}}]}}});
    let mut stores = crate::desktop::values(&Default::default(), "");
    stores.insert("widgets.layout".into(), Value::list(vec![doc]));
    stores.insert("widgets.editing".into(), Value::Bool(false));
    let mut harness = Harness::load_with_icons(
        &shell(),
        Path::new("widgets/editor/canvas.luau"),
        &shell().join(palette),
        stores,
        Config {
            width: w + 2 * MARGIN,
            height: h + 2 * MARGIN,
            scale: 1.,
        },
        BTreeMap::from([("player-art".into(), art())]),
    )
    .unwrap_or_else(|error| panic!("{widget} loads: {error}"));
    harness
        .update(
            data.iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        )
        .unwrap_or_else(|error| panic!("{widget} takes its data: {error}"));
    harness
}

fn text(value: &str) -> Value {
    Value::Text(value.into())
}

fn playing(state: &str, title: &str, art: bool, progress: f64) -> Vec<(&'static str, Value)> {
    vec![
        ("dashboard.state", text(state)),
        ("dashboard.track", text(title)),
        ("dashboard.track_detail", text("The Paper Lanterns")),
        ("dashboard.artist", text("The Paper Lanterns")),
        ("dashboard.metric", text("1:08 / 2:59")),
        ("dashboard.progress", Value::Number(progress)),
        ("dashboard.progress.sweep", Value::Number(progress * 360.)),
        ("dashboard.can_previous", Value::Bool(true)),
        ("dashboard.can_toggle", Value::Bool(true)),
        ("dashboard.can_next", Value::Bool(true)),
        ("dashboard.art", Value::Bool(art)),
        ("dashboard.control", Value::Bool(true)),
    ]
}

fn gauges() -> Vec<(&'static str, Value)> {
    let list = ["cpu", "memory", "storage"]
        .map(|id| json!({"id":id,"label":id}))
        .to_vec();
    vec![
        ("dashboard.gauges", Value::list(list)),
        ("dashboard.gauge.cpu.value", text("7%")),
        ("dashboard.gauge.cpu.sweep", Value::Number(25.2)),
        ("dashboard.gauge.memory.value", text("26%")),
        ("dashboard.gauge.memory.sweep", Value::Number(93.6)),
        ("dashboard.gauge.storage.value", text("65%")),
        ("dashboard.gauge.storage.sweep", Value::Number(234.)),
    ]
}

fn texts(harness: &Harness) -> Vec<String> {
    harness
        .scene()
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            Primitive::Text { text, .. } if !text.is_empty() => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// The cover: the one sharp image (the media tile also pours it, blurred, under its face).
fn cover(harness: &Harness) -> Option<Rect> {
    harness
        .scene()
        .primitives
        .iter()
        .find_map(|primitive| match primitive {
            Primitive::Image { rect, blur, .. } if *blur == 0. => Some(*rect),
            _ => None,
        })
}

/// The 2 px bars, widest first: the strand's thread, then its played part when that is drawn.
fn line(harness: &Harness) -> Vec<Rect> {
    let mut bars: Vec<Rect> = harness
        .scene()
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            Primitive::Rounded { rect, .. } if (rect.h - 2.).abs() < 0.01 => Some(*rect),
            _ => None,
        })
        .collect();
    bars.sort_by(|a, b| b.w.total_cmp(&a.w));
    bars
}

/// Saves the frame over a plain wallpaper-like gradient when `NACRE_WIDGET_SHOTS` names a folder.
fn shot(harness: &mut Harness, name: &str, dark: bool) {
    let Some(dir) = std::env::var_os("NACRE_WIDGET_SHOTS") else {
        return;
    };
    // At the origin: render() poses at the canvas scene's own offset, which moved the tile 32 px.
    let mut frame = harness.pose((0., 0.), 1.).unwrap();
    let (from, to): ([f32; 3], [f32; 3]) = if dark {
        ([24., 28., 48.], [52., 40., 78.])
    } else {
        ([206., 214., 232.], [236., 224., 210.])
    };
    let (width, height) = (frame.width as usize, frame.height as f32);
    for (i, pixel) in frame.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let y = (i / width) as f32 / height;
        let alpha = f32::from(pixel[3]) / 255.;
        for (channel, (top, bottom)) in pixel[..3].iter_mut().zip(from.into_iter().zip(to)) {
            let backdrop = top + (bottom - top) * y;
            *channel = (f32::from(*channel) * alpha + backdrop * (1. - alpha)).round() as u8;
        }
        pixel[3] = 255;
    }
    std::fs::create_dir_all(&dir).unwrap();
    frame
        .save(&Path::new(&dir).join(format!("{name}.png")))
        .unwrap();
}

#[test]
fn the_media_tile_renders_playing_paused_and_unavailable_at_any_size() {
    // The last slot is too short for the whole stack: the column clips its bottom, nothing spills.
    for size in [(360, 180), (240, 380), (520, 200), (200, 90)] {
        let live = tile(
            "media",
            size,
            &playing("playing", "Midnight Static", true, 0.38),
            DARK,
        );
        let shown = texts(&live);
        let roomy = size.1 >= 180;
        for expected in [
            "Midnight Static",
            "The Paper Lanterns",
            "1:08 / 2:59",
            "skip_previous",
            "pause",
            "skip_next",
        ] {
            assert!(
                !roomy || shown.iter().any(|t| t == expected),
                "{size:?} {expected}: {shown:?}"
            );
        }
        assert!(
            shown.iter().any(|t| t == "Midnight Static"),
            "{size:?}: {shown:?}"
        );
        // The art leads unless the slot is too small for it; tall slots put it above the text.
        let art = cover(&live);
        assert_eq!(art.is_some(), size != (200, 90), "{size:?}");
        if let (Some(art), Some(bar)) = (art, line(&live).first()) {
            assert!((art.w - art.h).abs() < 1., "square art {art:?}");
            if size.1 > size.0 {
                assert!(bar.y > art.y + art.h, "{size:?}: art {art:?} above {bar:?}");
            } else {
                assert!(
                    bar.x > art.x + art.w,
                    "{size:?}: art {art:?} beside {bar:?}"
                );
            }
        }

        let paused = tile(
            "media",
            size,
            &playing("paused", &"Long title ".repeat(8), false, 0.),
            DARK,
        );
        let shown = texts(&paused);
        assert!(
            !roomy || shown.iter().any(|t| t == "play_arrow"),
            "{shown:?}"
        );
        assert!(
            shown
                .iter()
                .any(|t| t.starts_with("Long title") && t.ends_with('…')),
            "{shown:?}"
        );
        assert!(cover(&paused).is_none());
        assert!(line(&paused).get(1).is_none_or(|played| played.w < 0.5));

        // No daemon (the declared defaults): the calm empty state, no transport and no line.
        let idle = tile("media", size, &[], DARK);
        let shown = texts(&idle);
        for expected in ["Playback unavailable", "Playback controls unavailable"] {
            // A narrow slot ellipsizes the wording.
            assert!(
                shown
                    .iter()
                    .any(|t| t == expected || !roomy && t.ends_with('…')),
                "{size:?} {expected}: {shown:?}"
            );
        }
        assert!(
            !shown.iter().any(|t| t == "skip_next" || t == "play_arrow"),
            "{shown:?}"
        );
        assert!(line(&idle).is_empty());
    }
}

#[test]
fn the_media_progress_line_follows_its_bound_fraction() {
    let mut live = tile(
        "media",
        (360, 180),
        &playing("playing", "Midnight Static", true, 0.38),
        DARK,
    );
    let [track, played] = line(&live)[..] else {
        panic!("the progress line and its played part: {:?}", line(&live));
    };
    assert!(
        (played.w - 0.38 * track.w).abs() < 1.,
        "{played:?} of {track:?}"
    );
    assert_eq!((played.x, played.y), (track.x, track.y));
    live.update(BTreeMap::from([(
        "dashboard.progress".into(),
        Value::Number(0.75),
    )]))
    .unwrap();
    let played = line(&live)[1];
    assert!(
        (played.w - 0.75 * track.w).abs() < 1.,
        "{played:?} of {track:?}"
    );
}

#[test]
fn the_system_tile_draws_three_rings_and_keeps_their_tracks_when_unavailable() {
    for size in [(360, 160), (300, 120), (480, 220)] {
        let ready = tile("system", size, &gauges(), DARK);
        let shown = texts(&ready);
        for expected in ["7%", "26%", "65%", "CPU", "Memory", "Storage"] {
            assert!(
                shown.iter().any(|t| t == expected),
                "{size:?} {expected}: {shown:?}"
            );
        }
        let arcs: Vec<f32> = ready
            .scene()
            .primitives
            .iter()
            .filter_map(|primitive| match primitive {
                Primitive::Arc { sweep_angle, .. } => Some(*sweep_angle),
                _ => None,
            })
            .collect();
        for sweep in [25.2, 93.6, 234.] {
            assert!(
                arcs.iter().any(|a| (a - sweep).abs() < 0.01),
                "{size:?} {sweep}: {arcs:?}"
            );
        }

        let idle = tile("system", size, &[], DARK);
        let shown = texts(&idle);
        assert_eq!(shown.iter().filter(|t| *t == "—").count(), 3, "{shown:?}");
        assert!(shown.iter().any(|t| t == "CPU"), "{shown:?}");
        let tracks = idle
            .scene()
            .primitives
            .iter()
            .filter(|primitive| matches!(primitive, Primitive::Arc { sweep_angle, .. } if *sweep_angle == 360.))
            .count();
        assert_eq!(tracks, 3);
    }
}

#[test]
fn shots_of_the_media_and_system_tiles_in_both_palettes() {
    for (palette, mode) in [(DARK, "dark"), (LIGHT, "light")] {
        let dark = mode == "dark";
        for (name, widget, size, data) in [
            (
                "media-playing",
                "media",
                (360, 180),
                playing("playing", "Midnight Static", true, 0.38),
            ),
            (
                "media-no-art",
                "media",
                (360, 180),
                playing("paused", "Midnight Static", false, 0.62),
            ),
            ("media-unavailable", "media", (360, 180), vec![]),
            (
                "media-tall",
                "media",
                (240, 380),
                playing("playing", "Midnight Static", true, 0.38),
            ),
            ("system", "system", (360, 160), gauges()),
            ("system-unavailable", "system", (360, 160), vec![]),
            (
                "media-strip",
                "media-strip",
                (1440, 88),
                playing("playing", "Midnight Static", true, 0.38),
            ),
            ("media-strip-unavailable", "media-strip", (1440, 88), vec![]),
        ] {
            let mut harness = tile(widget, size, &data, palette);
            shot(&mut harness, &format!("{name}-{mode}"), dark);
        }
    }
}

/// Square boxes drawn as pearls (the bar's pearl recipe: four radial layers) with this side, or
/// of any side for `None`.
fn pearls(harness: &Harness, side: Option<f32>) -> Vec<Rect> {
    harness
        .scene()
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            Primitive::Rounded {
                rect,
                radial: Some(layers),
                ..
            } if layers.len() == 4
                && (rect.w - rect.h).abs() < 0.01
                && side.is_none_or(|side| (rect.w - side).abs() < 0.01) =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_media_tile_labels_its_state_and_pours_the_cover_only_when_there_is_one() {
    let images = |harness: &Harness| {
        harness
            .scene()
            .primitives
            .iter()
            .filter(|primitive| matches!(primitive, Primitive::Image { .. }))
            .count()
    };
    let live = tile(
        "media",
        (360, 180),
        &playing("playing", "Midnight Static", true, 0.38),
        DARK,
    );
    assert!(texts(&live).iter().any(|t| t == "NOW PLAYING"));
    assert_eq!(images(&live), 2, "the cover and its blurred copy");
    // The knob is the one pearl; the strand's beads are flat.
    assert_eq!(pearls(&live, None).len(), 1);
    assert_eq!(pearls(&live, Some(42.)).len(), 1);
    for state in ["paused", "stopped"] {
        let held = tile(
            "media",
            (360, 180),
            &playing(state, "Midnight Static", false, 0.38),
            DARK,
        );
        let shown = texts(&held);
        assert!(shown.iter().any(|t| t == "PAUSED"), "{state}: {shown:?}");
        assert!(shown.iter().any(|t| t == "play_arrow"), "{state}");
        assert_eq!(images(&held), 0, "{state}");
    }
    // A player that takes no commands: the transport is drawn, and its knob is no pearl.
    let mut locked = playing("playing", "Midnight Static", true, 0.38);
    locked.push(("dashboard.control", Value::Bool(false)));
    let locked = tile("media", (360, 180), &locked, DARK);
    assert!(texts(&locked).iter().any(|t| t == "pause"));
    assert!(pearls(&locked, Some(42.)).is_empty());
}

/// Small plain rounded boxes: the strand's dots and the visualizer bars, two halves per band, at most 10 px wide
/// and visible (the strand's pearls have a border); a half at level 0 has no height and is not drawn.
fn bars(harness: &Harness) -> Vec<Rect> {
    let mut bars: Vec<Rect> = harness
        .scene()
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            Primitive::Rounded {
                rect,
                radial: None,
                border: None,
                ..
            } if rect.w <= 10.5 && rect.h > 0.5 => Some(*rect),
            _ => None,
        })
        .collect();
    bars.sort_by(|a, b| a.x.total_cmp(&b.x));
    bars
}

fn spectrum(live: bool) -> BTreeMap<String, Value> {
    let mut stores = BTreeMap::from([("media.spectrum.live".to_string(), Value::Bool(live))]);
    for band in 1..=32 {
        let level = if live { f64::from(band) / 32. } else { 0. };
        stores.insert(format!("media.spectrum.{band}"), Value::Number(level));
    }
    stores
}

#[test]
fn the_media_strip_shows_the_player_and_stands_bars_behind_the_strand_only_while_live() {
    for palette in [DARK, LIGHT] {
        for size in [(1440, 88), (1920, 92), (800, 72)] {
            let mut strip = tile(
                "media-strip",
                size,
                &playing("playing", "Midnight Static", true, 0.38),
                palette,
            );
            let shown = texts(&strip);
            for expected in ["Midnight Static", "1:08 / 2:59", "skip_previous", "pause"] {
                assert!(
                    shown.iter().any(|t| t == expected),
                    "{size:?} {expected}: {shown:?}"
                );
            }
            // Not live: the strand alone is the position; its dots are the only small boxes.
            let dots = bars(&strip);
            let [thread, played] = line(&strip)[..] else {
                panic!("{size:?}: the thread and its played part");
            };
            assert!((played.w - 0.38 * thread.w).abs() < 1.);

            // Live: 32 bands of two halves, standing up from and hanging down from the strand's
            // centre; a band reaches level x MAX_HALF either side of it; the layout does not move.
            strip.update(spectrum(true)).unwrap();
            let standing: Vec<Rect> = bars(&strip)
                .into_iter()
                .filter(|b| !dots.contains(b))
                .collect();
            assert_eq!(standing.len(), 64, "{size:?}: {standing:?}");
            let centre = thread.y + thread.h / 2.;
            for (band, pair) in standing.chunks(2).enumerate() {
                let (a, b) = (pair[0], pair[1]);
                // Each half runs 4 px past the centre line, so the pair together spans level x
                // MAX_HALF (24 px, a literal in the behaviors) either side of the centre, and no less than
                // the overlap itself for a band that is barely up.
                let reach = ((band + 1) as f32 / 32. * 24.).max(4.);
                assert!(a.x == b.x && a.w == b.w, "{size:?}: {pair:?}");
                assert!(
                    (a.y.min(b.y) - (centre - reach)).abs() < 1.
                        && ((a.y + a.h).max(b.y + b.h) - (centre + reach)).abs() < 1.,
                    "{size:?} band {band}: {pair:?}"
                );
                assert!(a.x >= thread.x - 1. && a.x + a.w <= thread.x + thread.w + 1.);
            }
            assert_eq!(line(&strip)[0], thread, "{size:?}");

            strip.update(spectrum(false)).unwrap();
            assert_eq!(bars(&strip), dots);
        }
        // No player: the calm band, no transport, no strand and no bars even if levels arrive.
        let mut idle = tile("media-strip", (1440, 88), &[], palette);
        idle.update(spectrum(true)).unwrap();
        let shown = texts(&idle);
        assert!(
            shown.iter().any(|t| t == "Playback unavailable"),
            "{shown:?}"
        );
        assert!(!shown.iter().any(|t| t == "skip_next" || t == "play_arrow"));
        assert!(line(&idle).is_empty() && bars(&idle).is_empty());
    }
}

#[test]
fn the_calendar_marks_today_with_a_pearl_and_the_rings_close_on_one() {
    let month = [
        ("calendar.ready", Value::Bool(true)),
        ("calendar.initialized", Value::Bool(true)),
        ("calendar.today", text("2024-02-29")),
        ("calendar.year", Value::Number(2024.)),
        ("calendar.month", Value::Number(2.)),
    ];
    let pearl_count = |harness: &Harness| pearls(harness, None).len();
    assert_eq!(pearl_count(&tile("calendar", (360, 240), &month, DARK)), 1);
    // Another month than today's: no pearl.
    let mut march = month.to_vec();
    march[4].1 = Value::Number(3.);
    assert_eq!(pearl_count(&tile("calendar", (360, 240), &march, DARK)), 0);
    assert_eq!(
        pearl_count(&tile("system", (360, 160), &gauges(), LIGHT)),
        3
    );
}
