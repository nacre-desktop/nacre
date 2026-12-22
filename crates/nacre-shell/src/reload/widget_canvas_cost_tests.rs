// SPDX-License-Identifier: GPL-3.0-only
//! B0211: the desktop widget canvas repaint cost. A digital clock's minute tick re-rasters its
//! glowing face (text + shadow blur); the blur must not dominate that redraw.
use bead::core::Value;
use bead::render::{Damage, PixelFormat, Primitive, RenderTarget, Scene, ShmTarget};
use bead_test::{Config, Harness};
use serde_json::json;
use std::{collections::BTreeMap, path::Path, time::Duration};

fn clock_canvas() -> Harness {
    clock_canvas_at("digital", 320, 300, "12:00", "12:00:00")
}

fn clock_canvas_at(style: &str, w: u32, h: u32, time: &str, seconds: &str) -> Harness {
    let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let doc = json!({"version":1,"preset":"Nacre default","hosts":{
        "top_bar":{"tiles":60,"mode":"content","regions":{"left":{"start":0,"span":60},
            "centre":{"start":0,"span":60},"right":{"start":0,"span":60}},"instances":[]},
        "canvas":{"width":w+80,"height":h+100,"instances":[{"iid":"clock-2","widget":"clock","group":"clock-2",
            "host":"canvas","style":style,"settings":{},"slot":{"x":40,"y":50,"w":w,"h":h}}]}},
        "widgets":{"clock-2":{"widget":"clock","settings":{},"forms":{"desktop":{"enabled":true,"style":style,"placement":{}}}}}});
    let mut stores = crate::desktop::values(&Default::default(), "");
    stores.insert("widgets.layout".into(), Value::list(vec![doc]));
    stores.insert("bead.desktop.clock".into(), Value::Text(time.into()));
    stores.insert(
        "bead.desktop.clock.seconds".into(),
        Value::Text(seconds.into()),
    );
    stores.insert(
        "bead.desktop.clock.date".into(),
        Value::Text("2026-10-30".into()),
    );
    Harness::load(
        &shell,
        Path::new("widgets/editor/canvas.luau"),
        &shell.join("palette.json"),
        stores,
        Config {
            width: w + 80,
            height: h + 100,
            scale: 1.5,
        },
    )
    .unwrap()
}

/// The desktop clock's face is drawn whole: no time, in any style or slot, is wider than its box
/// (a clipped last digit was seen at 00:24 to 00:30).
#[test]
fn the_desktop_clock_face_fits_its_box_at_every_size() {
    for (style, w, h) in [
        ("digital", 420, 220),
        ("time", 220, 92),
        ("seconds", 240, 92),
    ] {
        for time in ["00:24", "00:30", "08:08", "23:59"] {
            let harness = clock_canvas_at(style, w, h, time, &format!("{time}:30"));
            let mut faces = 0;
            let mut seen = Vec::new();
            for primitive in &harness.scene().primitives {
                let Primitive::Text {
                    rect,
                    text,
                    family,
                    size,
                    ..
                } = primitive
                else {
                    continue;
                };
                seen.push(format!("{family}:{text}"));
                // The face is the digits (the harness may substitute the display font).
                if !text.starts_with(|c: char| c.is_ascii_digit()) {
                    continue;
                }
                faces += 1;
                let drawn = bead::render::text_width(harness.scene(), text, family, *size).unwrap();
                assert!(
                    drawn <= rect.w + 0.5,
                    "{style} {w}x{h} {time}: {text:?} is {drawn}px in a {}px box",
                    rect.w
                );
            }
            assert!(faces >= 1, "{style} {time}: the face is drawn: {:?}", seen);
        }
    }
}

/// Median redraw time of the canvas over minute ticks, one renderer as on the live surface.
fn tick_cost(keep_shadow: bool) -> Duration {
    let mut harness = clock_canvas();
    let mut renderer = bead::render::renderer(bead::render::RendererKind::Cpu).unwrap();
    let mut pixels = vec![0u8; 600 * 600 * 4];
    let mut samples = Vec::new();
    for minute in 1..=7 {
        harness
            .update(BTreeMap::from([(
                "bead.desktop.clock".into(),
                Value::Text(format!("12:{minute:02}")),
            )]))
            .unwrap();
        let mut scene: Scene = harness.scene().clone();
        let shadows = scene
            .primitives
            .iter_mut()
            .filter_map(|primitive| match primitive {
                Primitive::Text { shadow, .. } => Some(shadow),
                _ => None,
            })
            .filter(|shadow| shadow.is_some())
            .map(|shadow| {
                if !keep_shadow {
                    *shadow = None;
                }
            })
            .count();
        assert!(shadows >= 1, "the digital clock face glows");
        let started = std::time::Instant::now();
        renderer.prepare(&scene, 1.5).unwrap();
        let target = ShmTarget {
            bytes: &mut pixels,
            width: 600,
            height: 600,
            scale: 1.5,
            format: PixelFormat::Rgba,
        };
        renderer
            .draw(&scene, RenderTarget::Shm(target), Damage::full(600, 600))
            .unwrap();
        samples.push(started.elapsed());
    }
    samples.sort();
    samples[samples.len() / 2]
}

#[test]
fn a_clock_tick_redraws_the_desktop_canvas_at_a_bounded_cost() {
    let (plain, glowing) = (tick_cost(false), tick_cost(true));
    eprintln!("CANVAS_TICK plain={plain:?} glowing={glowing:?}");
    assert!(
        glowing < plain * 4 + Duration::from_millis(1),
        "the glow costs {glowing:?} against {plain:?} without it"
    );
}

/// A running eager `ui.animate` turns off the view cache: every frame re-runs the whole view (Luau, layout).
/// `ui.animated` markers are sampled at paint. Only the uses that need the number in Luau may stay eager:
/// the analog hands (trigonometry), the drag ghost (Bead's geometry) and the workspace strand's hover timers.
#[test]
fn widgets_animate_with_markers_except_where_luau_needs_the_number() {
    let widgets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell/widgets");
    let mut eager = Vec::new();
    let mut pending = vec![widgets.clone()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e == "luau")
                && std::fs::read_to_string(&path)
                    .unwrap()
                    .contains("ui.animate(")
            {
                eager.push(
                    path.strip_prefix(&widgets)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    eager.sort();
    assert_eq!(
        eager,
        [
            "clock/widget.luau",
            "dragging.luau",
            "workspaces/widget.luau"
        ]
    );
}

fn battery_texts(style: &str, glyph: &str, value: &str, plugged: bool) -> Vec<String> {
    battery_canvas(style, glyph, value, plugged)
        .scene()
        .primitives
        .iter()
        .filter_map(|p| match p {
            Primitive::Text { text, .. } => Some(text.to_string()),
            _ => None,
        })
        .collect()
}

fn battery_canvas(style: &str, glyph: &str, value: &str, plugged: bool) -> Harness {
    crate::i18n::init();
    let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let doc = json!({"version":1,"preset":"Nacre default","hosts":{
        "top_bar":{"tiles":60,"mode":"content","regions":{"left":{"start":0,"span":60},
            "centre":{"start":0,"span":60},"right":{"start":0,"span":60}},"instances":[]},
        "canvas":{"width":500,"height":400,"instances":[{"iid":"battery-2","widget":"battery","group":"battery-2",
            "host":"canvas","style":style,"settings":{},"slot":{"x":40,"y":50,"w":360,"h":300}}]}},
        "widgets":{"battery-2":{"widget":"battery","settings":{},"forms":{"desktop":{"enabled":true,"style":style,"placement":{}}}}}});
    let mut stores = crate::desktop::values(&Default::default(), "");
    stores.insert("widgets.layout".into(), Value::list(vec![doc]));
    stores.insert("bead.desktop.battery".into(), Value::Text(glyph.into()));
    stores.insert(
        "bead.desktop.battery.value".into(),
        Value::Text(value.into()),
    );
    stores.insert("bead.desktop.battery.plugged".into(), Value::Bool(plugged));
    Harness::load(
        &shell,
        Path::new("widgets/editor/canvas.luau"),
        &shell.join("palette.json"),
        stores,
        Config {
            width: 500,
            height: 400,
            scale: 1.,
        },
    )
    .unwrap()
}

/// The desktop battery shows what the host knows: no made-up estimate or note, "Charging" only while
/// plugged in, and one calm line on a machine without a battery or without a reading.
#[test]
fn the_desktop_battery_shows_only_real_readings() {
    for style in ["ring", "card", "frameless"] {
        let texts = battery_texts(style, "battery_5_bar", "64", false);
        assert!(texts.iter().any(|t| t.contains("64")), "{style}: {texts:?}");
        for made_up in ["2 h 10 min left", "The fill pulses softly while charging."] {
            assert!(!texts.iter().any(|t| t == made_up), "{style}: {texts:?}");
        }
        assert!(!texts.iter().any(|t| t == "Charging"), "{style}: {texts:?}");
        let none = battery_texts(style, "", "", false);
        assert_eq!(none, ["No battery"], "{style}");
        let unknown = battery_texts(style, "battery_unknown", "", false);
        assert_eq!(unknown, ["Battery level unknown"], "{style}");
    }
    for style in ["ring", "card"] {
        let texts = battery_texts(style, "battery_5_bar", "64", true);
        assert!(texts.iter().any(|t| t == "Charging"), "{style}: {texts:?}");
    }
}

/// A text box shorter than about 1.2 times its font size cuts the glyphs. Seen in a nested session on the
/// minimal clock at its preferred size (80 px digits in 72 px rows) and on the battery line (96 px in 104).
#[test]
fn the_minimal_clock_and_the_battery_line_do_not_cut_their_digits() {
    let cut = |harness: &Harness| -> Vec<String> {
        harness
            .scene()
            .primitives
            .iter()
            .filter_map(|p| match p {
                Primitive::Text {
                    rect, text, size, ..
                } if rect.h < size * 1.15 => Some(format!("{text}: {size} px in {} px", rect.h)),
                _ => None,
            })
            .collect()
    };
    let clock = clock_canvas_at("minimal", 420, 190, "20:29", "20:29:00");
    assert_eq!(cut(&clock), Vec::<String>::new());
    let battery = battery_canvas("frameless", "battery_5_bar", "63", false);
    assert_eq!(cut(&battery), Vec::<String>::new());
}
