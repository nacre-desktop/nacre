// SPDX-License-Identifier: GPL-3.0-only
//! D1 Addendum B: a panel app in window form at its minimum size and at 0.9 and 0.6 of it on both axes
//! (`shell/ui/components/panel.luau`). Each view's test calls `check` with its own fixture.
use bead::{
    core::Value,
    render::{Primitive, Rect},
};
use bead_test::{Config, Harness, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell")
}

/// The view `entry` (root panel `panel`, window minimum `min`) with `model(size)` as a window of each size: the panel
/// is exactly the given size and square; at the minimum there is no stage; below it each overflowing axis scrolls
/// exactly the rest of the minimum layout and every control the minimum shows whole comes whole into view.
/// Goldens `stage-<name>-<factor>-<dark|light>` show the stage at rest.
pub(crate) fn check(
    name: &str,
    entry: &str,
    panel: &str,
    min: (f32, f32),
    model: impl Fn((f32, f32)) -> BTreeMap<String, Value>,
    icons: &BTreeMap<String, PathBuf>,
) -> Result<()> {
    crate::i18n::init();
    let load = |given: (f64, f64), palette: &str| -> Result<Harness> {
        let mut stores = model((given.0 as f32, given.1 as f32));
        stores.insert("view.form".into(), Value::Text("window".into()));
        stores.insert("view.width".into(), Value::Number(given.0));
        stores.insert("view.height".into(), Value::Number(given.1));
        // The panel's scene keeps Bead's 32 px surface margin on each side, as the docked card goldens do.
        Harness::load_with_icons(
            &root(),
            Path::new(entry),
            &root().join(palette),
            stores,
            Config {
                width: given.0 as u32 + 64,
                height: given.1 as u32 + 64,
                scale: 1.,
            },
            icons.clone(),
        )
    };
    let exact = |size: (f32, f32)| (f64::from(size.0), f64::from(size.1));
    let at_min = load(exact(min), "palette.json")?;
    let body = fits(&at_min, panel, min)?;
    assert!(
        stages(&at_min, panel).is_empty(),
        "{name}: a stage at its minimum"
    );
    // Within half a pixel is the minimum: an f32 metric's 1e-5 either way builds no stage.
    for nudge in [-1e-5, 1e-5] {
        let near = load((exact(min).0 + nudge, exact(min).1 - nudge), "palette.json")?;
        fits(&near, panel, min)?;
        assert!(
            stages(&near, panel).is_empty(),
            "{name}: a stage at its minimum {nudge:+}"
        );
    }
    let controls = whole(&at_min, panel, body);
    assert!(!controls.is_empty(), "{name}: no controls");
    for factor in [0.9_f32, 0.6] {
        let size = ((min.0 * factor).floor(), (min.1 * factor).floor());
        for (mode, palette) in [
            ("dark", "palette.json"),
            ("light", "tests/fixtures/palette-light.json"),
        ] {
            let mut h = load(exact(size), palette)?;
            let body = fits(&h, panel, size)?;
            golden(&format!("{name}-{factor}-{mode}"), &mut h)?;
            if mode == "dark" {
                reachable(&mut h, panel, body, (size, min), &controls, name)?;
            }
        }
    }
    Ok(())
}

/// The panel is the given size and shows nothing outside it, with a square body (the compositor draws a window's
/// border).
fn fits(h: &Harness, panel: &str, size: (f32, f32)) -> Result<Rect> {
    let body = h.session.paint_bounds(panel).ok_or("no panel layer")?;
    assert_eq!((body.w, body.h), size, "{panel}");
    for n in h.session.view_nodes() {
        let r = bead::ui::rect(&n.draw);
        let shown = n.clip.map_or(r, |c| r.intersect(c));
        assert!(
            shown.w <= 0.
                || shown.h <= 0.
                || (shown.x >= body.x - 0.5
                    && shown.y >= body.y - 0.5
                    && shown.x + shown.w <= body.x + body.w + 0.5
                    && shown.y + shown.h <= body.y + body.h + 0.5),
            "{panel}: {} shows {shown:?} outside {body:?}",
            n.id
        );
    }
    assert!(
        h.scene().primitives.iter().any(
            |p| matches!(p, Primitive::Rounded { rect, radius, .. } if *rect == body && *radius == 0.)
        ),
        "{panel}: no square body"
    );
    Ok(body)
}

/// The stage Scrolls: (horizontal, limit).
fn stages(h: &Harness, panel: &str) -> Vec<(bool, f64)> {
    let ids = ["stage-y", "stage-x", "stage-y.stage-x"].map(|s| format!("{panel}.{s}"));
    h.session
        .view_nodes()
        .iter()
        .filter(|n| n.scrollable && ids.contains(&n.id))
        .map(|n| (n.scroll_horizontal, n.scroll_limit.unwrap_or(0.)))
        .collect()
}

/// Controls (not scroll viewports) drawn whole inside their clip and the panel, by id without the stage's part. On an
/// axis where a control is larger than its clip, covering the whole clip counts.
fn whole(h: &Harness, panel: &str, body: Rect) -> BTreeMap<String, Rect> {
    let staged = ["stage-y.stage-x.", "stage-y.", "stage-x."].map(|s| format!("{panel}.{s}"));
    let fits = |r: f32, len: f32, c: f32, clen: f32| {
        (r >= c - 0.5 && r + len <= c + clen + 0.5)
            || (len > clen && r <= c + 0.5 && r + len >= c + clen - 0.5)
    };
    h.session
        .view_nodes()
        .iter()
        .filter(|n| n.focusable && !n.scrollable)
        .filter_map(|n| {
            let r = bead::ui::rect(&n.draw);
            let c = n.clip.map_or(body, |c| c.intersect(body));
            let id = staged
                .iter()
                .find_map(|p| n.id.strip_prefix(p.as_str()))
                .map_or_else(|| n.id.clone(), |rest| format!("{panel}.{rest}"));
            (fits(r.x, r.w, c.x, c.w) && fits(r.y, r.h, c.y, c.h)).then_some((id, r))
        })
        .collect()
}

/// One stage per overflowing axis, scrolling exactly the rest of the minimum; every control in `controls` comes
/// whole into view at some offset (each axis sampled at quarters of its limit).
fn reachable(
    h: &mut Harness,
    panel: &str,
    body: Rect,
    (size, min): ((f32, f32), (f32, f32)),
    controls: &BTreeMap<String, Rect>,
    name: &str,
) -> Result<()> {
    let rest = |given: f32, need: f32| (given < need).then(|| f64::from(need - given));
    let (rest_y, rest_x) = (rest(size.1, min.1), rest(size.0, min.0));
    let stages = stages(h, panel);
    for (horizontal, expected) in [(false, rest_y), (true, rest_x)] {
        let limit = stages.iter().find(|s| s.0 == horizontal).map(|s| s.1);
        // At least the rest: a nested Scroll's content (the launcher's 320-app grid) counts in a stage's limit too
        // (the shortcut in panel.luau); assert equality once Bead keeps a Scroll's extent inside it.
        assert!(
            match (limit, expected) {
                (Some(l), Some(e)) => l.round() >= e.round(),
                (l, e) => l.is_none() && e.is_none(),
            },
            "{name} at {size:?}, horizontal {horizontal}: {stages:?} for {expected:?}"
        );
    }
    let steps = |rest: Option<f64>| -> Vec<f64> {
        rest.map_or(vec![0.], |l| {
            (0..=4).map(|i| l * f64::from(i) / 4.).collect()
        })
    };
    let mut missing: BTreeSet<&String> = controls.keys().collect();
    for y in steps(rest_y) {
        for x in steps(rest_x) {
            h.update(BTreeMap::from([
                ("view.stage.y".into(), Value::Number(y)),
                ("view.stage.x".into(), Value::Number(x)),
            ]))?;
            for id in whole(h, panel, body).keys() {
                missing.remove(id);
            }
        }
    }
    assert!(
        missing.is_empty(),
        "{name} at {size:?}: never whole: {missing:?}"
    );
    Ok(())
}

fn golden(name: &str, h: &mut Harness) -> Result<()> {
    let frame = h.render()?;
    let path = root().join(format!("tests/goldens/stage-{name}.png"));
    if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
        frame.save(&path)?;
    }
    frame.compare(
        &path,
        Default::default(),
        &std::env::temp_dir().join(format!("bead-stage-{name}-diff")),
    )
}
