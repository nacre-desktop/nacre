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
    let controls = whole(&at_min, body);
    assert!(!controls.is_empty(), "{name}: no controls");
    for factor in [0.9_f32, 0.6] {
        let size = ((min.0 * factor).floor(), (min.1 * factor).floor());
        for (mode, palette) in [
            ("dark", "palette.json"),
            ("light", "tests/fixtures/palette-light.json"),
        ] {
            let mut h = load(exact(size), palette)?;
            let body = fits(&h, panel, size)?;
            golden(&format!("stage-{name}-{factor}-{mode}"), &mut h)?;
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
    let ids = ["stage-y", "stage-x"].map(|s| format!("{panel}.{s}"));
    h.session
        .view_nodes()
        .iter()
        .filter(|n| n.scrollable && ids.contains(&n.id))
        .map(|n| (n.scroll_horizontal, n.scroll_limit.unwrap_or(0.)))
        .collect()
}

/// Controls (not scroll viewports) drawn whole inside their clip and the panel, by id: a stage adds nothing to an id
/// (its Scrolls are transparent scopes). On an axis where a control is larger than its clip, covering the whole clip
/// counts.
fn whole(h: &Harness, body: Rect) -> BTreeMap<String, Rect> {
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
            (fits(r.x, r.w, c.x, c.w) && fits(r.y, r.h, c.y, c.h)).then_some((n.id.clone(), r))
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
        // Exactly the rest: a nested Scroll (the launcher's 320-app grid) keeps its extent inside itself.
        assert!(
            match (limit, expected) {
                (Some(l), Some(e)) => l.round() == e.round(),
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
            for id in whole(h, body).keys() {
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

/// D1 section 5: the view as a window at each size (its minimum and a larger one), dark and light. The panel is the
/// given size and square, and its flush header holds the app's title (message `title`) and one Dock button
/// (`view.dock`), which Tab reaches; `more` checks the view's own part of it. Docked, the view has one Detach button
/// (`view.detach`) instead, unless `view.detachable` is false. Goldens
/// `window-<name>-<width>x<height>-<dark|light>`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn header(
    name: &str,
    entry: &str,
    panel: &str,
    title: &str,
    sizes: &[(f32, f32)],
    model: impl Fn((f32, f32)) -> BTreeMap<String, Value>,
    icons: &BTreeMap<String, PathBuf>,
    more: impl Fn(&Harness),
) -> Result<()> {
    crate::i18n::init();
    let mut header_top = None;
    for &size in sizes {
        for (mode, palette) in [
            ("dark", "palette.json"),
            ("light", "tests/fixtures/palette-light.json"),
        ] {
            let mut stores = model(size);
            stores.insert("view.form".into(), Value::Text("window".into()));
            stores.insert("view.width".into(), Value::Number(f64::from(size.0)));
            stores.insert("view.height".into(), Value::Number(f64::from(size.1)));
            let mut h = Harness::load_with_icons(
                &root(),
                Path::new(entry),
                &root().join(palette),
                stores,
                Config {
                    width: size.0 as u32 + 64,
                    height: size.1 as u32 + 64,
                    scale: 1.,
                },
                icons.clone(),
            )?;
            let body = fits(&h, panel, size)?;
            assert!(
                !h.scene().primitives.iter().any(|p| matches!(p,
                    Primitive::Shadow { rect, .. } if rect.x < body.x || rect.y < body.y
                        || rect.x + rect.w > body.x + body.w || rect.y + rect.h > body.y + body.h)),
                "{name} {size:?}: a shadow outside the window"
            );
            more(&h);
            // At rest, before Tab focuses anything.
            golden(
                &format!("window-{name}-{}x{}-{mode}", size.0, size.1),
                &mut h,
            )?;
            let nodes = h.session.view_nodes();
            // A window has no Detach button.
            let docks: Vec<String> = nodes
                .iter()
                .filter(|n| matches!(n.action.as_deref(), Some("view.dock" | "view.detach")))
                .map(|n| n.id.clone())
                .collect();
            assert_eq!(
                docks,
                [format!("{panel}.window-header.dock")],
                "{name} {size:?}"
            );
            // The title is drawn on the Dock button's row.
            let dock = nodes
                .iter()
                .find(|n| n.id == docks[0])
                .map(|n| bead::ui::rect(&n.draw))
                .ok_or("no dock")?;
            // Larger than its layout, a window keeps the layout at its top, where the docked card has it: tiling the
            // window and floating it back to dock never move the content.
            assert_eq!(
                *header_top.get_or_insert(dock.y - body.y),
                dock.y - body.y,
                "{name} {size:?}: the header moved"
            );
            let title = crate::i18n::tr(title, &[]);
            assert!(
                h.scene().primitives.iter().any(|p| matches!(p,
                    Primitive::Text { text, rect, .. } if *text == title
                        && rect.y + rect.h / 2. > dock.y && rect.y + rect.h / 2. < dock.y + dock.h)),
                "{name} {size:?}: no {title} beside {dock:?}"
            );
            let count = nodes.len();
            if mode == "dark" {
                let mut reached = false;
                for _ in 0..count {
                    h.script([bead_test::Input::Tab { backwards: false }])?;
                    if h.session.stores.get("bead.focused") == Some(&Value::Text(docks[0].clone()))
                    {
                        reached = true;
                        break;
                    }
                }
                assert!(reached, "{name} {size:?}: Tab never reaches {}", docks[0]);
            }
        }
    }
    // Docked (D1 section 6): no Dock button but one Detach button, which Settings' panel windows off hides. The control
    // centre's Edit page has no status row, so no Detach.
    for detachable in [true, false] {
        let shown = detachable && name != "control-edit";
        let mut stores = model(sizes[0]);
        stores.insert("view.detached".into(), Value::Bool(false));
        stores.insert("view.detachable".into(), Value::Bool(detachable));
        let h = Harness::load_with_icons(
            &root(),
            Path::new(entry),
            &root().join("palette.json"),
            stores,
            Config {
                width: 1200,
                height: 800,
                scale: 1.,
            },
            icons.clone(),
        )?;
        let actions: Vec<String> = h
            .session
            .view_nodes()
            .iter()
            .filter_map(|n| n.action.clone())
            .filter(|a| matches!(a.as_str(), "view.dock" | "view.detach"))
            .collect();
        assert_eq!(
            actions,
            if shown { vec!["view.detach"] } else { vec![] },
            "{name} docked, detachable {detachable}"
        );
    }
    Ok(())
}

fn golden(name: &str, h: &mut Harness) -> Result<()> {
    let frame = h.render()?;
    let path = root().join(format!("tests/goldens/{name}.png"));
    if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
        frame.save(&path)?;
    }
    frame.compare(
        &path,
        Default::default(),
        &std::env::temp_dir().join(format!("bead-{name}-diff")),
    )
}
