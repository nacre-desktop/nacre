// SPDX-License-Identifier: GPL-3.0-only
//! Explicit date fixtures; no compositor, wall clock or hardware service.
use bead::core::Value;
use bead_test::{Config, Harness, Input, Result};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell")
}

#[test]
fn overview_hover_title_and_app_glyph_render_through_topic_projection_at_both_scales() -> Result<()>
{
    for scale in [1., 1.5] {
        let mut topic = serde_json::json!({
            "overviewOpen":true,
            "overviewHoveredWindowId":"niri-window:window-a",
            "windows":{
                "niri-window:window-focused":{"id":"niri-window:window-focused","title":"Focused title","appId":"nacre-ai","focused":true,"workspaceId":"desk-a"},
                "niri-window:window-a":{"id":"niri-window:window-a","title":"Tile A","appId":"nacre-control","focused":false,"workspaceId":"desk-b"},
                "niri-window:window-b":{"id":"niri-window:window-b","title":"Tile B","appId":"nacre-brain","focused":false,"workspaceId":"desk-c"}
            }
        });
        let mut values = super::initial_models()?;
        values.extend(crate::reload::overview_title_values(
            &topic,
            &crate::workspace_rows::Rows::default(),
        ));
        values.insert(
            "bead.focused_title".into(),
            Value::Text("Focused title".into()),
        );
        let mut h = Harness::load(
            &root(),
            Path::new("bar/main.luau"),
            &root().join("palette.json"),
            values,
            Config {
                width: 1920,
                height: 70,
                scale,
            },
        )?;
        settle_harness_animations(&mut h)?;
        let band = |h: &Harness| {
            h.session
                .view_nodes()
                .iter()
                .find(|node| node.id.ends_with("title-band"))
                .map(|node| bead::ui::rect(&node.draw))
        };
        let title_is = |h: &Harness, text: &str| {
            h.scene().primitives.iter().any(|primitive| {
                matches!(primitive,
            bead::render::Primitive::Text { text: actual, .. } if actual == text)
            })
        };
        let before_band = band(&h).ok_or("bar title band missing")?;
        assert!(title_is(&h, "Tile A"));
        assert!(title_is(&h, "tune"));
        let before_pixels = h.render()?.pixels;

        topic["overviewHoveredWindowId"] = serde_json::json!("niri-window:window-b");
        h.update(crate::reload::overview_title_values(
            &topic,
            &crate::workspace_rows::Rows::default(),
        ))?;
        settle_harness_animations(&mut h)?;
        assert!(title_is(&h, "Tile B"));
        assert!(title_is(&h, "psychology"));
        assert_ne!(
            h.render()?.pixels,
            before_pixels,
            "hovered title/icon must change painted pixels"
        );
        let long_title =
            "A very long hovered window title that must remain within the established title width";
        topic["windows"]["niri-window:window-b"]["title"] = serde_json::json!(long_title);
        h.update(crate::reload::overview_title_values(
            &topic,
            &crate::workspace_rows::Rows::default(),
        ))?;
        settle_harness_animations(&mut h)?;
        let (shown, title_rect) = h
            .scene()
            .primitives
            .iter()
            .find_map(|primitive| match primitive {
                bead::render::Primitive::Text { text, rect, .. }
                    if text.starts_with("A very long hovered") =>
                {
                    Some((text.clone(), *rect))
                }
                _ => None,
            })
            .ok_or("long hovered title primitive missing")?;
        assert!(
            title_rect.w <= 550.,
            "hovered title exceeded the configured max width"
        );
        assert_ne!(shown, long_title, "long hovered title should be ellipsized");
        assert!(
            shown.contains('…') && !shown.ends_with('…'),
            "long hovered title should ellipsize in the middle: {shown}"
        );
        assert_eq!(
            band(&h).ok_or("bar title band missing after long title")?,
            before_band
        );

        topic["overviewHoveredWindowId"] = serde_json::Value::Null;
        h.update(crate::reload::overview_title_values(
            &topic,
            &crate::workspace_rows::Rows::default(),
        ))?;
        settle_harness_animations(&mut h)?;
        assert!(
            title_is(&h, "Focused title"),
            "empty overview space falls back to focused title"
        );
        assert!(title_is(&h, "neurology"));

        topic["overviewHoveredWindowId"] = serde_json::json!("niri-window:window-b");
        topic["windows"]
            .as_object_mut()
            .unwrap()
            .remove("niri-window:window-b");
        h.update(crate::reload::overview_title_values(
            &topic,
            &crate::workspace_rows::Rows::default(),
        ))?;
        settle_harness_animations(&mut h)?;
        assert!(
            title_is(&h, "Focused title"),
            "closing hovered window falls back to focus"
        );

        topic["overviewHoveredWindowId"] = serde_json::Value::Null;
        topic["windows"]["niri-window:window-focused"]["title"] =
            serde_json::json!("Renamed focus");
        h.update(crate::reload::overview_title_values(
            &topic,
            &crate::workspace_rows::Rows::default(),
        ))?;
        h.update(BTreeMap::from([(
            "bead.focused_title".into(),
            Value::Text("Renamed focus".into()),
        )]))?;
        settle_harness_animations(&mut h)?;
        assert!(title_is(&h, "Renamed focus"));
        // The focused window's own glyph waits behind the overview's choice.
        h.update(BTreeMap::from([(
            "bead.focused_app_glyph".into(),
            Value::Text("terminal".into()),
        )]))?;
        assert!(!title_is(&h, "terminal"));

        topic["overviewOpen"] = serde_json::Value::Bool(false);
        h.update(crate::reload::overview_title_values(
            &topic,
            &crate::workspace_rows::Rows::default(),
        ))?;
        settle_harness_animations(&mut h)?;
        assert!(
            title_is(&h, "Renamed focus"),
            "leaving overview restores the focused title"
        );
        assert!(
            title_is(&h, "terminal"),
            "outside the overview the title shows its window's app glyph"
        );
        assert_eq!(
            band(&h).ok_or("bar title band missing after hover")?,
            before_band
        );
        let title_rect = h
            .scene()
            .primitives
            .iter()
            .find_map(|primitive| match primitive {
                bead::render::Primitive::Text { text, rect, .. } if text == "Renamed focus" => {
                    Some(*rect)
                }
                _ => None,
            })
            .ok_or("focused title primitive missing")?;
        assert!(
            title_rect.w <= 550.,
            "focused title exceeded the configured max width"
        );

        topic["overviewOpen"] = serde_json::Value::Bool(true);
        topic["overviewHoveredWindowId"] = serde_json::json!("niri-window:window-a");
        topic["windows"]["niri-window:window-a"]["title"] = serde_json::json!("");
        topic["windows"]["niri-window:window-a"]["appId"] = serde_json::json!("");
        h.update(crate::reload::overview_title_values(
            &topic,
            &crate::workspace_rows::Rows::default(),
        ))?;
        settle_harness_animations(&mut h)?;
        assert!(
            title_is(&h, "Active window"),
            "a titleless existing window must not become Desktop"
        );
        topic["windows"] = serde_json::json!({});
        topic["overviewHoveredWindowId"] = serde_json::Value::Null;
        h.update(crate::reload::overview_title_values(
            &topic,
            &crate::workspace_rows::Rows::default(),
        ))?;
        h.update(BTreeMap::from([(
            "bead.focused_title".into(),
            Value::Text(String::new()),
        )]))?;
        settle_harness_animations(&mut h)?;
        assert!(
            title_is(&h, "Desktop"),
            "Desktop is reserved for no-window state"
        );
    }
    Ok(())
}

#[test]
fn idle_bar_minute_model_changes_damage_the_real_clock_widget() -> Result<()> {
    use bead::render::{damage::FrameDamage, tree::TreeCache};
    for scale in [1., 1.5] {
        let mut values = super::initial_models()?;
        values.insert("bead.desktop.clock".into(), Value::Text("10:11".into()));
        let h = Harness::load(
            &root(),
            Path::new("bar/main.luau"),
            &root().join("palette.json"),
            values,
            Config {
                width: 1920,
                height: 70,
                scale,
            },
        )?;
        let mut cache = TreeCache::default();
        let mut damage = FrameDamage::default();
        let width = (1920. * scale) as u32;
        let height = (70. * scale) as u32;
        cache.prepare(h.scene(), scale)?;
        damage.update(cache.frame.as_ref().unwrap(), (0., 0.), 1., width, height)?;
        let mut session = h.session;
        for minute in ["10:12", "10:13", "11:14", "09:15"] {
            let scene = session
                .update_model(BTreeMap::from([(
                    "bead.desktop.clock".into(),
                    Value::Text(minute.into()),
                )]))?
                .ok_or("idle clock update was filtered out")?;
            assert!(scene.primitives.iter().any(|p| matches!(p,
                bead::render::Primitive::Text {text,..} if text == minute)));
            cache.prepare(&scene, scale)?;
            let regions =
                damage.update(cache.frame.as_ref().unwrap(), (0., 0.), 1., width, height)?;
            assert!(!regions.is_empty(), "changed minute needs surface damage");
            session.commit(scene);
            assert!(
                session
                    .update_model(BTreeMap::from([(
                        "bead.desktop.clock".into(),
                        Value::Text(minute.into())
                    ),]))?
                    .is_none(),
                "unchanged minute must stay idle"
            );
        }
    }
    Ok(())
}

fn settle_harness_animations(harness: &mut Harness) -> Result<usize> {
    let mut frames = 0;
    while let Some(deadline) = harness.session.preview_deadline() {
        if frames >= 64 {
            return Err("harness animations did not settle within 64 frames".into());
        }
        let now = std::time::Instant::now();
        if deadline > now {
            std::thread::sleep(deadline.duration_since(now));
        }
        harness.update(BTreeMap::new())?;
        frames += 1;
    }
    Ok(frames)
}
fn calendar(year: u16, month: u8, first: u8, scale: f32) -> Result<Harness> {
    Harness::load(
        &root(),
        Path::new("popouts/main.luau"),
        &root().join("palette.json"),
        BTreeMap::from([
            ("calendar.ready".into(), Value::Bool(true)),
            ("calendar.year".into(), Value::Number(year.into())),
            ("calendar.month".into(), Value::Number(month.into())),
            ("calendar.first_weekday".into(), Value::Number(first.into())),
            ("calendar.today".into(), Value::Text("2024-02-29".into())),
        ]),
        Config {
            width: 380,
            height: 380,
            scale,
        },
    )
}
fn dates(h: &Harness) -> BTreeMap<String, String> {
    h.scene()
        .layers
        .iter()
        .filter_map(|layer| {
            let (parent, tail) = layer.id.split_once("dates.k")?;
            let hex = tail.split('.').next()?;
            let bytes = hex
                .as_bytes()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok())
                .collect::<Option<Vec<_>>>()?;
            let date = String::from_utf8(bytes).ok()?;
            Some((date, format!("{parent}dates.k{hex}")))
        })
        .collect()
}
fn month(h: &mut Harness, label: &str) -> Result<()> {
    let node = h
        .session
        .view_nodes()
        .iter()
        .find(|n| n.label == label)
        .ok_or("month button missing")?;
    let r = bead::ui::rect(&node.draw);
    h.script([Input::Click {
        x: r.x + r.w / 2.,
        y: r.y + r.h / 2.,
    }])
}
#[test]
fn calendar_fixture_pixels_and_navigation_keep_stable_date_ids() -> Result<()> {
    for scale in [1., 1.5] {
        let mut h = calendar(2024, 2, 1, scale)?;
        let before = dates(&h);
        assert_eq!(before.len(), 42);
        assert_eq!(
            before.keys().filter(|k| k.starts_with("2024-02-")).count(),
            29
        );
        assert!(before.contains_key("2024-01-29") && before.contains_key("2024-03-10"));
        assert_eq!(
            h.session.view_nodes().len(),
            2,
            "dates are static; only month buttons act"
        );
        let frame = h.render()?;
        let golden = root()
            .join("tests/goldens")
            .join(format!("calendar-{scale}.png"));
        if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
            frame.save(&golden)?;
        }
        let artifacts = std::env::temp_dir().join(format!("bead-calendar-golden-{scale}"));
        frame.compare(&golden, bead_test::Tolerance::default(), &artifacts)?;
        month(&mut h, "Next month")?;
        assert_eq!(
            h.session.stores.get("calendar.month"),
            Some(&Value::Number(3.))
        );
        assert_eq!(dates(&h).get("2024-02-29"), before.get("2024-02-29"));
        month(&mut h, "Previous month")?;
        assert_eq!(dates(&h), before);
    }
    Ok(())
}
#[test]
fn calendar_century_leaps_week_start_and_year_bounds() -> Result<()> {
    for (year, days, first) in [(1900, 28, 0), (2000, 29, 1), (2100, 28, 1), (2400, 29, 0)] {
        let h = calendar(year, 2, first, 1.)?;
        let prefix = format!("{year}-02-");
        assert_eq!(
            dates(&h).keys().filter(|k| k.starts_with(&prefix)).count(),
            days
        );
    }
    let sunday = calendar(2024, 2, 0, 1.)?;
    assert_eq!(
        dates(&sunday).keys().next().map(String::as_str),
        Some("2024-01-28")
    );
    let mut lower = calendar(1, 1, 1, 1.)?;
    month(&mut lower, "Previous month")?;
    assert_eq!(
        lower.session.stores.get("calendar.year"),
        Some(&Value::Number(1.))
    );
    assert_eq!(
        lower.session.stores.get("calendar.month"),
        Some(&Value::Number(1.))
    );
    let mut upper = calendar(9999, 12, 0, 1.)?;
    month(&mut upper, "Next month")?;
    assert_eq!(
        upper.session.stores.get("calendar.year"),
        Some(&Value::Number(9999.))
    );
    assert_eq!(
        upper.session.stores.get("calendar.month"),
        Some(&Value::Number(12.))
    );
    Ok(())
}
#[test]
fn calendar_missing_source_is_unavailable_with_no_navigation() -> Result<()> {
    let h = Harness::load(
        &root(),
        Path::new("popouts/main.luau"),
        &root().join("palette.json"),
        BTreeMap::new(),
        Config {
            width: 380,
            height: 380,
            scale: 1.,
        },
    )?;
    assert!(h.session.view_nodes().is_empty());
    assert!(dates(&h).is_empty());
    Ok(())
}

#[test]
fn calendar_today_changes_do_not_reset_the_browsed_month_or_date_identity() -> Result<()> {
    let mut h = calendar(2024, 2, 1, 1.5)?;
    let before = dates(&h);
    let pixels = h.render()?.pixels;
    h.update(BTreeMap::from([(
        "calendar.today".into(),
        Value::Text("2024-03-01".into()),
    )]))?;
    assert_eq!(dates(&h), before);
    assert_eq!(
        h.session.stores.get("calendar.month"),
        Some(&Value::Number(2.))
    );
    assert_ne!(
        h.render()?.pixels,
        pixels,
        "today highlight must follow the supplied date"
    );
    month(&mut h, "Previous month")?;
    h.update(BTreeMap::from([(
        "calendar.today".into(),
        Value::Text("2024-03-02".into()),
    )]))?;
    assert_eq!(
        h.session.stores.get("calendar.month"),
        Some(&Value::Number(1.))
    );
    Ok(())
}

#[test]
fn calendar_source_recovers_without_overwriting_a_browsed_month() -> Result<()> {
    use bead::core::source::Source;
    use bead_test::source::FakeSource;
    use std::{rc::Rc, sync::Arc};
    let source = Arc::new(FakeSource::new(
        serde_json::json!({"date":{"year":2024,"month":2,"day":29}}),
    )?);
    let calendar = Rc::new(crate::calendar::Calendar::new(source.clone()));
    let mut h = Harness::load(
        &root(),
        Path::new("popouts/main.luau"),
        &root().join("palette.json"),
        BTreeMap::new(),
        Config {
            width: 380,
            height: 380,
            scale: 1.5,
        },
    )?;
    let projector = calendar.clone();
    h.session
        .set_projector(Box::new(move |stores| Ok(projector.project(stores))));
    h.update(BTreeMap::new())?;
    assert_eq!(
        h.session.stores.get("calendar.today"),
        Some(&Value::Text("2024-02-29".into()))
    );
    assert_eq!(dates(&h).len(), 42);
    month(&mut h, "Previous month")?;
    source.publish(serde_json::json!({"date":{"year":2024,"month":3,"day":1}}))?;
    h.update(BTreeMap::new())?;
    assert_eq!(
        h.session.stores.get("calendar.month"),
        Some(&Value::Number(1.))
    );
    assert_eq!(
        h.session.stores.get("calendar.today"),
        Some(&Value::Text("2024-03-01".into()))
    );
    let before = h.render()?.pixels;
    source.disconnect()?;
    assert!(!source.snapshot().connected);
    h.update(BTreeMap::new())?;
    assert_eq!(
        h.render()?.pixels,
        before,
        "disconnect keeps the last date snapshot"
    );
    source.publish(serde_json::json!({"date":{"year":1900,"month":2,"day":29}}))?;
    h.update(BTreeMap::new())?;
    assert!(
        h.session.view_nodes().is_empty(),
        "invalid source date must not become a usable calendar"
    );
    source.publish(serde_json::json!({"date":{"year":2000,"month":2,"day":29}}))?;
    h.update(BTreeMap::new())?;
    assert_eq!(
        h.session.stores.get("calendar.month"),
        Some(&Value::Number(1.))
    );
    assert_eq!(
        h.session.stores.get("calendar.year"),
        Some(&Value::Number(2024.))
    );
    assert_eq!(
        source.calls(),
        0,
        "calendar month navigation is view state, not a service mutation"
    );
    Ok(())
}

/// Records the host events a test routes. Background watchers (panels, wallpaper luma,
/// graphs) send `Model` wakeups at any time, which raced the exact event checks under load.
/// A launcher model addressed to the launcher's own group (never the popout or another app's group).
fn launcher_model(event: &bead::wayland::UiEvent) -> bool {
    use bead::wayland::UiEvent;
    matches!(event, UiEvent::CompanionView { view, event }
        if view == "launcher" && matches!(**event, UiEvent::CompanionModel(_)))
}
fn routed(
    events: &std::sync::Arc<std::sync::Mutex<Vec<bead::wayland::UiEvent>>>,
) -> Box<dyn Fn(bead::wayland::UiEvent) + Send + Sync> {
    let events = events.clone();
    Box::new(move |event| {
        // Service data, not routing: the desktop source's first snapshot lands whenever its thread gets there.
        if !matches!(
            event,
            bead::wayland::UiEvent::Model(_) | bead::wayland::UiEvent::Desktop(_)
        ) {
            events.lock().unwrap().push(event);
        }
    })
}

#[test]
fn real_bar_calendar_action_enqueues_a_view_and_audio_scroll_does_not_toggle_it() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::sync::{Arc, Mutex};
    let mut values = super::initial_models()?;
    values.insert("bar.popouts".into(), Value::Bool(true));
    let h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 70,
            scale: 1.5,
        },
    )?;
    let center = |label: &str| -> Result<(f32, f32)> {
        let node = h
            .session
            .view_nodes()
            .iter()
            .find(|node| node.label == label)
            .ok_or("bar action missing")?;
        let r = bead::ui::rect(&node.draw);
        Ok((r.x + r.w / 2., r.y + r.h / 2.))
    };
    let calendar = center("Open calendar")?;
    let audio = center("Open sound panel")?;
    let notifications = center("Open notifications")?;
    let clock = h
        .session
        .view_nodes()
        .iter()
        .find(|n| n.label == "Open calendar")
        .ok_or("clock button missing")?;
    let clock = bead::ui::rect(&clock.draw);
    let time = h
        .scene()
        .layers
        .iter()
        .find(|layer| layer.id.ends_with(".clock.time"))
        .ok_or("clock time must remain visible")?;
    let time = h.scene().primitives[time.own.clone()]
        .iter()
        .find_map(|p| {
            if let bead::render::Primitive::Text { rect, .. } = p {
                Some(*rect)
            } else {
                None
            }
        })
        .ok_or("clock text geometry missing")?;
    assert!(
        time.y >= clock.y && time.y + time.h <= clock.y + clock.h,
        "time must fit vertically inside the bar clock button"
    );
    // No pills (owner pick 2026-12-12): no divider before the time.
    assert!(
        h.scene()
            .layers
            .iter()
            .all(|layer| !layer.id.ends_with(".clock.separator") || layer.own.is_empty()),
        "the clock has no divider"
    );
    let host = crate::desktop::start_services();
    let mut runtime = crate::reload::Runtime::new(h.session)
        .with_shared_desktop(host.clone(), true)?
        .with_popout_trigger()?;
    let events = Arc::new(Mutex::new(Vec::new()));
    runtime.services(routed(&events));
    let regions = runtime.input_regions();
    // A click opens the control centre (lead 2026-12-23): in click mode no status icon prepares a dropdown.
    let prepared: Vec<_> = regions
        .iter()
        .filter_map(|r| r.prepare_view.as_deref())
        .collect();
    assert!(
        !prepared.iter().any(|view| matches!(
            *view,
            "calendar"
                | "session"
                | "sound"
                | "network"
                | "bluetooth"
                | "battery"
                | "notifications"
                | "updates"
        )),
        "{prepared:?}"
    );
    // Nor does it prepare with no name, which would warm the catalog default (the launcher).
    let status: Vec<String> = runtime
        .session
        .view_nodes()
        .iter()
        .filter(|n| n.action.as_deref() == Some("status.pill.open"))
        .map(|n| n.id.clone())
        .collect();
    assert!(!status.is_empty());
    let preparing: Vec<_> = regions
        .iter()
        .filter(|r| r.prepare_panel && status.contains(&r.id))
        .map(|r| r.id.clone())
        .collect();
    assert!(preparing.is_empty(), "{preparing:?}");
    events.lock().unwrap().clear();
    runtime.stage(UiEvent::Click {
        x: calendar.0,
        y: calendar.1,
    })?;
    runtime.commit();
    assert!(
        events.lock().unwrap().is_empty(),
        "the draggable click waits for release"
    );
    runtime.stage(UiEvent::Release)?;
    runtime.commit();
    // Owner 2026-12-17: the clock click opens the control centre on its Calendar page, once.
    assert!(
        matches!(events.lock().unwrap().as_slice(),[UiEvent::CompanionSelect{view,toggle:false,center:None,..},
            UiEvent::CompanionView{view:group,event}]
            if view=="control" && group=="control" && matches!(&**event, UiEvent::CompanionModel(model)
                if model.get("cc.detail")==Some(&Value::Text("calendar".into()))))
    );
    let error = runtime
        .stage(UiEvent::Scroll {
            x: audio.0,
            y: audio.1,
            delta: 1.,
        })
        .err()
        .ok_or("fixture has no audio endpoint")?;
    // N0227: no in-process audio path; without daemon routes the scroll is refused.
    assert!(error.to_string().contains("unknown desktop action"));
    assert_eq!(
        events.lock().unwrap().len(),
        2,
        "scroll must not open or toggle a popout (the click's select and model only)"
    );
    events.lock().unwrap().clear();
    runtime.stage(UiEvent::Click {
        x: notifications.0,
        y: notifications.1,
    })?;
    runtime.commit();
    assert!(
        events.lock().unwrap().is_empty(),
        "the draggable click waits for release"
    );
    runtime.stage(UiEvent::Release)?;
    runtime.commit();
    // Owner 2026-12-14: a status click opens its section of the control centre.
    let received = events.lock().unwrap();
    assert!(
        matches!(received.as_slice(),
            [UiEvent::CompanionSelect { view, toggle:false, center:None, .. }, UiEvent::CompanionView { view: target, event }]
                if view == "control" && target == "control" && matches!(&**event,
                    UiEvent::CompanionModel(model) if model.get("cc.detail") == Some(&Value::Text("notifications".into())))),
        "{received:?}"
    );
    drop(received);
    host.stop();
    Ok(())
}

#[test]
fn real_bar_equal_width_title_spinner_patches_only_the_text_primitive() -> Result<()> {
    let mut values = super::initial_models()?;
    values.insert("bead.focused_title".into(), Value::Text("◐ …".into()));
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 70,
            scale: 1.5,
        },
    )?;
    let before = h.scene().primitives.clone();
    let before_rect = before
        .iter()
        .find_map(|primitive| match primitive {
            bead::render::Primitive::Text { text, rect, .. } if text == "◐ …" => Some(*rect),
            _ => None,
        })
        .ok_or("initial bar title primitive missing")?;
    let node_geometry = |h: &Harness| {
        h.session
            .view_nodes()
            .iter()
            .map(|node| {
                (
                    node.id.clone(),
                    (bead::ui::rect(&node.draw), node.label.clone()),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    let before_nodes = node_geometry(&h);
    let before_layouts = h.counters().layouts;
    assert!(
        h.session
            .update_model(BTreeMap::from([(
                "bead.focused_title".into(),
                Value::Text("◐ …".into()),
            )]))?
            .is_none()
    );
    h.update(BTreeMap::from([(
        "bead.focused_title".into(),
        Value::Text("◑ …".into()),
    )]))?;
    assert_eq!(
        h.counters().layouts,
        before_layouts,
        "spinner ran Taffy layout"
    );
    let after = h.scene();
    let after_rect = after
        .primitives
        .iter()
        .find_map(|primitive| match primitive {
            bead::render::Primitive::Text { text, rect, .. } if text == "◑ …" => Some(*rect),
            _ => None,
        })
        .ok_or("updated bar title primitive missing")?;
    assert_eq!(
        after_rect, before_rect,
        "equal-width spinner moved the title"
    );
    assert_eq!(node_geometry(&h), before_nodes);
    let mut expected = before;
    for primitive in &mut expected {
        if let bead::render::Primitive::Text { text, .. } = primitive
            && text == "◐ …"
        {
            *text = "◑ …".into();
        }
    }
    assert_eq!(
        serde_json::to_value(&after.primitives)?,
        serde_json::to_value(&expected)?
    );
    assert!(before_nodes.keys().any(|id| id.ends_with(".title-band")));
    Ok(())
}

/// The parity fixture: the owner's bar at a glance (updates 9, Wi-Fi on, Bluetooth off, battery 56 %,
/// 15 notifications, 11:02).
fn parity_models() -> BTreeMap<String, Value> {
    BTreeMap::from([
        ("bar.popouts".into(), Value::Bool(true)),
        ("bar.launcher".into(), Value::Bool(true)),
        ("bar.updates.count".into(), Value::Number(9.)),
        ("bar.notifications.count".into(), Value::Number(15.)),
        (
            "bead.desktop.battery".into(),
            Value::Text("battery_android_full".into()),
        ),
        ("bead.desktop.network".into(), Value::Text("wifi".into())),
        (
            "bead.desktop.battery.value".into(),
            Value::Text("56".into()),
        ),
        ("bead.desktop.clock".into(), Value::Text("11:02".into())),
        (
            "bead.desktop.battery.value.width".into(),
            Value::Number(30.),
        ),
        (
            "bead.workspaces".into(),
            Value::list(vec![
                serde_json::json!({"id":"one","index":1,"label":"1","active":true,"hinted":true,"shown":1,"app1":"terminal"}),
                serde_json::json!({"id":"two","index":2,"label":"2","occupied":true}),
                serde_json::json!({"id":"three","index":3,"label":"3"}),
            ]),
        ),
    ])
}

fn bar_golden(frame: &bead_test::Frame, name: &str) -> Result<()> {
    let golden = root().join("tests/goldens").join(format!("{name}.png"));
    if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
        frame.save(&golden)?;
    }
    frame.compare(
        &golden,
        bead_test::Tolerance::default(),
        &std::env::temp_dir().join(format!("bead-{name}")),
    )
}

/// The stack circles at rest, left to right (spec 0253): the alpha of each circle's accent light (0 dim, 255 lit).
fn stack_lights(scene: &bead::render::Scene) -> Vec<u8> {
    let fill = |id: String| {
        let layer = scene.layers.iter().find(|layer| layer.id.ends_with(&id))?;
        scene.primitives[layer.own.clone()]
            .iter()
            .find_map(|primitive| match primitive {
                bead::render::Primitive::Rounded { fill, .. } => Some(fill[3]),
                _ => None,
            })
    };
    (1..)
        .map_while(|k| {
            fill(format!("stack-circle-{k}")).map(|_| fill(format!("stack-lit-{k}")).unwrap_or(0))
        })
        .collect()
}

/// The parity bar with `stacks` stacks on eDP-1, the `current`-th this output's current one, settled.
fn stack_bar(
    frame: bool,
    palette: &str,
    width: u32,
    stacks: usize,
    current: usize,
    scale: f32,
) -> Result<Harness> {
    let mut values = super::initial_models()?;
    values.extend(parity_models());
    let rows: Vec<_> = (1..=stacks)
        .map(|i| serde_json::json!({"id":format!("stack:{i}"),"label":i.to_string(),"index":i,"output":"eDP-1","active":i == current}))
        .collect();
    values.extend([
        ("bar.frame".into(), Value::Bool(frame)),
        (
            "bar.height".into(),
            Value::Number(if frame { 50. } else { 44. }),
        ),
        ("bar.collections".into(), Value::list(rows)),
        ("bar.collection.output".into(), Value::Text("eDP-1".into())),
        (
            "bar.collection.current".into(),
            Value::Text(format!("stack:{current}")),
        ),
    ]);
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join(palette),
        values,
        Config {
            width,
            height: if frame { 50 } else { 44 },
            scale,
        },
    )?;
    settle_harness_animations(&mut h)?;
    Ok(h)
}

/// The fanned stack control's numerals, left to right (spec 0253): one per stack.
fn stack_numbers(h: &Harness) -> Vec<String> {
    let mut numbers: Vec<_> = h
        .scene()
        .layers
        .iter()
        .filter(|layer| layer.id.contains("stack-number"))
        .flat_map(|layer| &h.scene().primitives[layer.own.clone()])
        .filter_map(|primitive| match primitive {
            bead::render::Primitive::Text { rect, text, .. } => Some((rect.x, text.clone())),
            _ => None,
        })
        .collect();
    numbers.sort_by(|a, b| a.0.total_cmp(&b.0));
    numbers.into_iter().map(|(_, text)| text).collect()
}

fn bar_texts(h: &Harness) -> Vec<(String, bead::render::Rect)> {
    let mut texts = Vec::new();
    for layer in &h.scene().layers {
        for primitive in &h.scene().primitives[layer.own.clone()] {
            if let bead::render::Primitive::Text { rect, text, .. } = primitive {
                texts.push((text.clone(), *rect));
            }
        }
    }
    texts
}

/// D1 (spec 0237): the status cluster tiles its hit targets without seams, centres each 24 px glyph
/// box in its target, badges the two inbox counts, separates the clock, and keeps the power
/// button outside the pill; dark and light goldens.
#[test]
fn bar_counts_share_icon_hit_areas_and_centered_line_boxes() -> Result<()> {
    for scale in [1., 1.5] {
        let mut values = super::initial_models()?;
        values.extend(parity_models());
        let mut h = Harness::load(
            &root(),
            Path::new("bar/main.luau"),
            &root().join("palette.json"),
            values,
            Config {
                width: 1920,
                height: 50,
                scale,
            },
        )?;
        settle_harness_animations(&mut h)?;
        assert!(
            h.session.preview_deadline().is_none(),
            "bar geometry must be at its authored animation endpoint before golden capture"
        );
        assert!(crate::icon_centre_tests::assert_buttons(&h, scale, false)? >= 2);
        // The pill's buttons tile its full width.
        let mut targets: Vec<_> = h
            .session
            .view_nodes()
            .iter()
            .filter(|node| node.id.contains("system-pill") && node.action.is_some())
            .filter_map(|node| {
                let rect = bead::ui::rect(&node.draw);
                let expected_action = node.action.as_deref()?;
                h.session
                    .action_at(rect.x + rect.w / 2., rect.y + rect.h / 2.)
                    .filter(|(_, action, _)| action == expected_action)
                    .map(|(_, _, argument)| {
                        assert!(
                            !crate::widgets::dropdown_hover(&argument),
                            "click is the default"
                        );
                        (argument, rect)
                    })
            })
            .collect();
        targets.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        targets.dedup_by(|a, b| a.1.x == b.1.x);
        assert_eq!(
            targets.len(),
            7,
            "every status widget owns one hit target; power sits outside the pill"
        );
        let pill = h
            .scene()
            .layers
            .iter()
            .find(|layer| layer.id.ends_with("system-pill"))
            .ok_or("status pill layer missing")?;
        // No pill is drawn (owner pick 2026-12-12): the group's box is its layer.
        let pill_rect = pill.bounds;
        // The end items' hit areas (and hovers) reach the group's outer edge; no end pad on the bare bar
        // (7 px from the edge to the first glyph box, as between any two icons).
        assert!(
            (targets[0].1.x - pill_rect.x).abs() < 0.01,
            "first hit area starts at the pill's edge: {:?} in {pill_rect:?}",
            targets[0].1
        );
        let last = targets.last().ok_or("status targets missing")?.1;
        assert!(
            (last.x + last.w - (pill_rect.x + pill_rect.w)).abs() < 0.01,
            "last hit area ends at the pill's edge"
        );
        for pair in targets.windows(2) {
            assert!(
                (pair[0].1.x + pair[0].1.w - pair[1].1.x).abs() < 0.01,
                "pill buttons must not leave a gap: {pair:?}"
            );
            assert!(
                h.session.action_at(pair[1].1.x, 25.).is_some(),
                "the seam between two pill buttons is a hit target"
            );
        }
        assert!(
            h.session.action_at(pill_rect.x - 2., 25.).is_none(),
            "space outside the pill is inert"
        );
        // One 20 px glyph in a 24 px box, centred in each of the six icon targets; the clock has a
        // separator and the time instead.
        let texts = bar_texts(&h);
        let mut glyphs: Vec<_> = texts
            .iter()
            .filter(|(text, rect)| {
                matches!(
                    text.as_str(),
                    "deployed_code_update"
                        | "volume_up"
                        | "volume_mute"
                        | "volume_off"
                        | "wifi"
                        | "wifi_off"
                        | "bluetooth"
                        | "bluetooth_disabled"
                        | "battery_android_full"
                        | "notifications"
                ) && rect.x >= pill_rect.x
            })
            .collect();
        glyphs.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        assert_eq!(glyphs.len(), 6, "every status glyph is present: {glyphs:?}");
        // the bare bar has no end padding: every glyph is centred in its 38 px target alike
        for ((text, glyph), (_, target)) in glyphs.iter().zip(&targets) {
            assert!((glyph.w - 24.).abs() < 0.01, "{text} box is 24 px");
            assert!(
                (glyph.x + glyph.w / 2. - (target.x + target.w / 2.)).abs() < 0.51,
                "status glyph {text} is not centred in its target {target:?}: {glyph:?}"
            );
        }
        // The inbox counts are 15 px primary badges lifted above the glyph's top-right corner.
        for (suffix, count) in [
            ("updates.package.badge", "9"),
            ("notifications.glyph.badge", "15"),
        ] {
            let layer = h
                .scene()
                .layers
                .iter()
                .find(|l| l.id.ends_with(suffix))
                .ok_or("badge layer missing")?;
            let badge = h.scene().primitives[layer.own.clone()]
                .iter()
                .find_map(|p| match p {
                    bead::render::Primitive::Rounded { rect, .. } => Some(*rect),
                    _ => None,
                })
                .ok_or("badge background missing")?;
            assert!(
                (badge.h - 15.).abs() < 0.01 && badge.w >= 15.,
                "{suffix}: {badge:?}"
            );
            let (glyph_text, glyph) = glyphs
                .iter()
                .find(|(_, glyph)| glyph.x < badge.x && badge.x < glyph.x + glyph.w)
                .ok_or("badge sits over no glyph")?;
            assert!(
                badge.y < glyph.y + 2. && badge.x + badge.w > glyph.x + glyph.w,
                "{suffix} overhangs {glyph_text}'s top-right corner: {badge:?} over {glyph:?}"
            );
            assert!(
                texts.iter().any(|(text, rect)| text == count
                    && rect.x >= badge.x - 0.01
                    && rect.x + rect.w <= badge.x + badge.w + 0.01),
                "{suffix} shows {count}"
            );
        }
        // No pills (owner pick 2026-12-12): no divider before the time either.
        assert!(
            h.scene()
                .layers
                .iter()
                .all(|l| !l.id.ends_with("clock.separator") || l.own.is_empty()),
            "the clock has no divider"
        );
        assert!(
            texts.iter().any(|(text, _)| text == "11:02"),
            "the clock is the only text in the pill"
        );
        let power = h
            .session
            .view_nodes()
            .iter()
            .find(|node| node.id.ends_with(".power") && node.action.is_some())
            .map(|node| bead::ui::rect(&node.draw))
            .ok_or_else(|| {
                format!(
                    "power button missing among {:?}",
                    h.session
                        .view_nodes()
                        .iter()
                        .filter(|node| node.action.is_some())
                        .map(|node| (
                            node.id.clone(),
                            node.action.clone(),
                            node.action_arg.clone()
                        ))
                        .collect::<Vec<_>>()
                )
            })?;
        assert!(
            (power.w - 38.).abs() < 0.01
                && (power.h - 34.).abs() < 0.01
                && (power.x - (pill_rect.x + pill_rect.w)).abs() < 0.01,
            "power is a 38 x 34 button flush after the group (equal gaps): {power:?} vs {pill_rect:?}"
        );
        assert_eq!(h.session.pointer_cursor(960., 25.), "pointer");
        assert!(h.session.allows_edge_hover(960., 25.));
        let frame = h.pose((0., 0.), 1.)?;
        bar_golden(&frame, &format!("bar-parity-{scale}"))?;
        h.script([Input::Pointer { x: 960., y: 25. }])?;
        assert_eq!(
            h.session.stores.get("bead.hovered"),
            Some(&Value::Text("bar.title-band".into()))
        );
        // The host feeds the dwell fill: half way, cue fully faded in.
        h.update(std::collections::BTreeMap::from([
            ("bead.edge.dwell".into(), Value::Number(0.5)),
            ("bead.edge.fade".into(), Value::Number(1.)),
        ]))?;
        let trace = h
            .scene()
            .layers
            .iter()
            .find(|l| l.id.ends_with("title-trace"))
            .ok_or("title underline missing")?;
        // Owner pick 2026-12-12: Inlay's pearl trace stands under the title.
        assert!(!trace.own.is_empty(), "the title trace must paint");
        // Every capture waits for the view's own motions (hover washes, the title trace) to end, so
        // the golden never depends on how fast the runner reaches `pose`.
        settle_harness_animations(&mut h)?;
        let hover = h.pose((0., 0.), 1.)?;
        bar_golden(&hover, &format!("bar-parity-hover-{scale}"))?;

        let first = targets[0].1;
        h.script([Input::Pointer {
            x: first.x + first.w / 2.,
            y: first.y + first.h / 2.,
        }])?;
        settle_harness_animations(&mut h)?;
        let status_hover = h.pose((0., 0.), 1.)?;
        bar_golden(&status_hover, &format!("status-pill-hover-{scale}"))?;
        // The power button turns error-red only under the pointer.
        h.script([Input::Pointer {
            x: power.x + power.w / 2.,
            y: power.y + power.h / 2.,
        }])?;
        settle_harness_animations(&mut h)?;
        let power_hover = h.pose((0., 0.), 1.)?;
        assert_ne!(
            power_hover.pixels, frame.pixels,
            "power hover changes pixels"
        );
        if scale == 1. {
            bar_golden(&power_hover, "bar-power-hover-1")?;
        }
    }
    // Light scheme (D17 lands the rest): the same bar on the Orient light fixture.
    let mut values = super::initial_models()?;
    values.extend(parity_models());
    let mut light = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("tests/fixtures/palette-light.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.,
        },
    )?;
    settle_harness_animations(&mut light)?;
    assert!(
        light.scene().input_islands.is_none(),
        "the frame bar keeps its one full-width input rect"
    );
    bar_golden(&light.pose((0., 0.), 1.)?, "bar-parity-light-1")
}

/// The status groups ("pills", drawn without a background since 2026-12-12) of a bar: their boxes, left to right.
fn status_pills(h: &Harness) -> Vec<bead::render::Rect> {
    let mut pills: Vec<_> = h
        .scene()
        .layers
        .iter()
        .filter(|layer| layer.id.ends_with("system-pill"))
        .map(|layer| layer.bounds)
        .collect();
    pills.sort_by(|a, b| a.x.total_cmp(&b.x));
    pills
}

/// D.1: today's saved layout (one status pill holding power, as before D1) split on load by
/// `widgets::values` draws the new default bar exactly: its modules share one pill again.
#[test]
fn a_saved_status_pill_split_on_load_draws_todays_bar() -> Result<()> {
    use bead::core::source::Source;
    let item = |iid: &str, host: &str, region: &str, start: u32| serde_json::json!({"iid":iid,"widget":iid,"host":host,"slot":{"region":region,"start":start,"span":1},"settings":{}});
    let mut pill = item("status-pill", "top_bar", "right", 0);
    pill["widget"] = "pill".into();
    pill["children"] = serde_json::json!([
        item("updates", "status-pill", "left", 0),
        item("sound", "status-pill", "centre", 0),
        item("wifi", "status-pill", "centre", 1),
        item("bluetooth", "status-pill", "centre", 2),
        item("battery", "status-pill", "centre", 3),
        item("notifications", "status-pill", "centre", 4),
        item("clock", "status-pill", "right", 0),
        item("power", "status-pill", "right", 1),
    ]);
    let mut launcher = item("launcher", "top_bar", "left", 0);
    launcher["settings"] =
        serde_json::json!({"icon":"nacre","custom_path":"","action":"launcher","route":""});
    let saved = serde_json::json!({"version":1,"preset":"Nacre default","hosts":{"top_bar":{"tiles":60,"mode":"content",
        "regions":{"left":{"start":0,"span":60},"centre":{"start":0,"span":60},"right":{"start":0,"span":60}},
        "instances":[launcher,item("workspaces","top_bar","left",1),item("title","top_bar","centre",0),pill]}}});
    let source = bead_test::source::FakeSource::new(
        serde_json::json!({"store":"widgets","rev":2,"data":{"layout":saved},"error":null}),
    )?;
    let split = crate::widgets::values(&source.snapshot());
    let bar = |layout: Option<Value>| -> Result<Harness> {
        let mut values = super::initial_models()?;
        values.extend(parity_models());
        if let Some(layout) = layout {
            values.insert("widgets.layout".into(), layout);
        }
        let mut h = Harness::load(
            &root(),
            Path::new("bar/main.luau"),
            &root().join("palette.json"),
            values,
            Config {
                width: 1920,
                height: 50,
                scale: 1.,
            },
        )?;
        settle_harness_animations(&mut h)?;
        Ok(h)
    };
    let split = bar(Some(split["widgets.layout"].clone()))?;
    let mut default = bar(None)?;
    assert_eq!(status_pills(&default).len(), 1, "one status pill");
    assert_eq!(
        serde_json::to_value(&split.scene().primitives)?,
        serde_json::to_value(&default.scene().primitives)?,
        "the split layout draws the default bar"
    );
    // The default is today's bar: the D1 golden (bar-parity-1) is unchanged.
    bar_golden(&default.pose((0., 0.), 1.)?, "bar-parity-1")
}

/// D.1 (owner pick "share pill"): status modules side by side share one pill wherever they stand.
/// Moved before the window title in Settings > Top bar, Wi-Fi and sound share a pill of their own
/// on the left; the rest keep theirs, and power (not a status module) stays outside both. A status
/// module standing alone, here the clock at the left edge, gets its own small pill.
#[test]
fn moved_status_modules_share_a_pill_where_they_stand() -> Result<()> {
    // As `prefs` publishes a saved order (`desktop.moduleOrder`): each module with its place in it.
    let modules = |order: &[&str]| {
        Value::list(
            order
                .iter()
                .enumerate()
                .map(|(at, id)| serde_json::json!({ "id": id, "at": at + 1 }))
                .collect(),
        )
    };
    let mut values = super::initial_models()?;
    values.extend(parity_models());
    values.insert(
        "bar.modules".into(),
        modules(&[
            "launcher",
            "workspaces",
            "sound",
            "wifi",
            "title",
            "updates",
            "bluetooth",
            "battery",
            "notifications",
            "clock",
            "power",
        ]),
    );
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.,
        },
    )?;
    settle_harness_animations(&mut h)?;
    let target = |h: &Harness, label: &str| -> Result<bead::render::Rect> {
        h.session
            .view_nodes()
            .iter()
            .find(|node| node.label == label && node.action.is_some())
            .map(|node| bead::ui::rect(&node.draw))
            .ok_or_else(|| format!("{label} missing").into())
    };
    let inside = |r: bead::render::Rect, pill: bead::render::Rect| {
        r.x >= pill.x - 0.01 && r.x + r.w <= pill.x + pill.w + 0.01
    };
    let pills = status_pills(&h);
    assert_eq!(pills.len(), 2, "{pills:?}");
    assert!(
        pills[0].x + pills[0].w < 960.,
        "the moved pair sits left of the title"
    );
    for label in ["Open sound panel", "Open network status"] {
        assert!(inside(target(&h, label)?, pills[0]), "{label} in {pills:?}");
    }
    for label in [
        "Open Bluetooth status",
        "Open battery status",
        "Open notifications",
    ] {
        assert!(inside(target(&h, label)?, pills[1]), "{label} in {pills:?}");
    }
    let power = target(&h, "Open session menu")?;
    assert!(!inside(power, pills[0]) && !inside(power, pills[1]));
    bar_golden(&h.pose((0., 0.), 1.)?, "bar-status-moved-1")?;
    // Moving the clock to the far left regroups at once: it stands alone in a small pill of its own.
    h.update(BTreeMap::from([(
        "bar.modules".into(),
        modules(&[
            "clock",
            "launcher",
            "workspaces",
            "sound",
            "wifi",
            "title",
            "updates",
            "bluetooth",
            "battery",
            "notifications",
            "power",
        ]),
    )]))?;
    settle_harness_animations(&mut h)?;
    let pills = status_pills(&h);
    assert_eq!(pills.len(), 3, "{pills:?}");
    assert!(
        pills[0].w < 120.,
        "the lone clock's pill is small: {pills:?}"
    );
    Ok(())
}

/// The real bar at 1920 px with the parity models and `extra` stores on top.
fn status_bar(extra: BTreeMap<String, Value>) -> Result<Harness> {
    let mut values = super::initial_models()?;
    values.extend(parity_models());
    values.extend(extra);
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.,
        },
    )?;
    settle_harness_animations(&mut h)?;
    Ok(h)
}

/// A list an older shell saved after Wi-Fi was hidden and shown again: it appended the module to
/// the end, and it never named the recorder. A switch off and on still appends.
const OLD_MODULES: [&str; 11] = [
    "launcher",
    "workspaces",
    "title",
    "updates",
    "sound",
    "bluetooth",
    "battery",
    "notifications",
    "clock",
    "power",
    "wifi",
];

fn module_list(ids: &[&str]) -> Value {
    Value::list(
        ids.iter()
            .map(|id| serde_json::json!({ "id": id }))
            .collect(),
    )
}

/// Review 1: the shown list (`desktop.modules`) only shows and hides, whatever its order. The
/// older shell's list draws exactly the default bar, and a saved layout keeps its drag offsets
/// under it; so does a saved order (`at`) that is the bar's own.
#[test]
fn a_saved_module_list_never_reorders_the_bar() -> Result<()> {
    let primitives = |h: &Harness| serde_json::to_value(&h.scene().primitives);
    let old = module_list(&OLD_MODULES);
    let default = status_bar(BTreeMap::new())?;
    let listed = status_bar(BTreeMap::from([("bar.modules".into(), old.clone())]))?;
    assert_eq!(
        primitives(&listed)?,
        primitives(&default)?,
        "the older list draws the default bar"
    );
    let stock = [
        "launcher",
        "workspaces",
        "title",
        "updates",
        "sound",
        "wifi",
        "bluetooth",
        "battery",
        "notifications",
        "clock",
        "power",
    ];
    let ordered = Value::list(
        OLD_MODULES
            .iter()
            .map(|id| {
                let at = stock.iter().position(|s| s == id).unwrap() + 1;
                serde_json::json!({ "id": id, "at": at })
            })
            .collect(),
    );
    let ordered = status_bar(BTreeMap::from([("bar.modules".into(), ordered)]))?;
    assert_eq!(
        primitives(&ordered)?,
        primitives(&default)?,
        "the bar's own order moves nothing"
    );
    // The pill a drag stood 200 px from the right edge (`widgets::values` hands each module the offset).
    let mut document: serde_json::Value =
        serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    for at in 3..=10 {
        document["hosts"]["top_bar"]["instances"][at]["slot"]["offset"] = 200.into();
    }
    let layout = Value::list(vec![document]);
    let placed = status_bar(BTreeMap::from([("widgets.layout".into(), layout.clone())]))?;
    assert_ne!(primitives(&placed)?, primitives(&default)?);
    let listed = status_bar(BTreeMap::from([
        ("widgets.layout".into(), layout),
        ("bar.modules".into(), old),
    ]))?;
    assert_eq!(
        primitives(&listed)?,
        primitives(&placed)?,
        "the drag offsets stay"
    );
    Ok(())
}

/// Review 2: the recording stop button has no switch. It shows while recording for every saved
/// list, the older ones (which never named it) included.
#[test]
fn the_stop_button_shows_while_recording_whatever_the_module_list_holds() -> Result<()> {
    for list in [&OLD_MODULES[..], &["clock"][..]] {
        let mut values = BTreeMap::from([("bar.modules".into(), module_list(list))]);
        values.extend(crate::bar_recording::values(true, 42));
        let h = status_bar(values)?;
        assert!(
            bar_texts(&h).iter().any(|(text, _)| text == "0:42"),
            "the elapsed time shows with {list:?}"
        );
    }
    Ok(())
}

/// Review 5: a stock module a Widgets-editor drag placed (an offset) stays where it was dropped
/// when Settings > Top bar orders the others (here Wi-Fi before sound).
#[test]
fn a_dragged_module_stays_where_it_was_dropped_under_a_changed_order() -> Result<()> {
    let mut document: serde_json::Value =
        serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    let clock = &mut document["hosts"]["top_bar"]["instances"][10];
    assert_eq!(clock["iid"], "clock");
    clock["slot"] = serde_json::json!({"region":"left","start":2,"span":1,"offset":300});
    let layout = Value::list(vec![document]);
    let dropped = status_bar(BTreeMap::from([("widgets.layout".into(), layout.clone())]))?;
    let order = [
        "launcher",
        "workspaces",
        "title",
        "updates",
        "wifi",
        "sound",
        "bluetooth",
        "battery",
        "notifications",
        "clock",
        "power",
    ];
    let ordered = Value::list(
        order
            .iter()
            .enumerate()
            .map(|(at, id)| serde_json::json!({ "id": id, "at": at + 1 }))
            .collect(),
    );
    let moved = status_bar(BTreeMap::from([
        ("widgets.layout".into(), layout),
        ("bar.modules".into(), ordered),
    ]))?;
    let lone = status_pills(&dropped)[0];
    assert!(
        lone.x < 400. && lone.w < 120.,
        "the dropped clock: {lone:?}"
    );
    assert_eq!(status_pills(&moved)[0], lone, "the clock stays");
    let x = |h: &Harness, label: &str| {
        h.session
            .view_nodes()
            .iter()
            .find(|node| node.label == label && node.action.is_some())
            .map(|node| bead::ui::rect(&node.draw).x)
    };
    let (wifi, sound) = ("Open network status", "Open sound panel");
    assert!(x(&dropped, sound) < x(&dropped, wifi));
    assert!(
        x(&moved, wifi) < x(&moved, sound),
        "the order still applies"
    );
    Ok(())
}

/// Review 6: a saved status pill that also holds another widget (the Widgets app adds new ones to
/// the first pill) is not split apart: it stays the container it was, in its order, and only the
/// recorder joins it, so the stop button shows there too.
#[test]
fn a_saved_status_pill_holding_another_widget_stays_one_container() -> Result<()> {
    use bead::core::source::Source;
    let item = |iid: &str, host: &str, region: &str, start: u32| serde_json::json!({"iid":iid,"widget":iid,"host":host,"slot":{"region":region,"start":start,"span":1},"settings":{}});
    let mut pill = item("status-pill", "top_bar", "right", 0);
    pill["widget"] = "pill".into();
    pill["children"] = serde_json::json!([
        item("sound", "status-pill", "centre", 0),
        item("wifi", "status-pill", "centre", 1),
        item("weather", "status-pill", "centre", 2),
        item("clock", "status-pill", "right", 0),
    ]);
    let saved = serde_json::json!({"version":1,"preset":"Mine","hosts":{"top_bar":{"tiles":60,"mode":"content",
        "regions":{"left":{"start":0,"span":60},"centre":{"start":0,"span":60},"right":{"start":0,"span":60}},
        "instances":[item("workspaces","top_bar","left",0),item("title","top_bar","centre",0),pill,
            item("power","top_bar","right",1)]}}});
    let source = bead_test::source::FakeSource::new(
        serde_json::json!({"store":"widgets","rev":2,"data":{"layout":saved},"error":null}),
    )?;
    let loaded = crate::widgets::values(&source.snapshot());
    let Value::List(documents) = &loaded["widgets.layout"] else {
        panic!("the layout loads");
    };
    let top = documents[0]["hosts"]["top_bar"]["instances"]
        .as_array()
        .unwrap();
    let iids = |items: &[serde_json::Value]| -> Vec<String> {
        items
            .iter()
            .map(|item| item["iid"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(iids(top), ["workspaces", "title", "status-pill", "power"]);
    assert_eq!(
        iids(top[2]["children"].as_array().unwrap()),
        ["recorder", "sound", "wifi", "weather", "clock"]
    );
    // The bar draws it as the one pill it was, with the stop button while recording.
    let mut values = BTreeMap::from([("widgets.layout".into(), loaded["widgets.layout"].clone())]);
    values.extend(crate::bar_recording::values(true, 42));
    let h = status_bar(values)?;
    assert_eq!(status_pills(&h).len(), 1);
    assert!(bar_texts(&h).iter().any(|(text, _)| text == "0:42"));
    Ok(())
}

#[test]
fn the_title_trace_gives_way_to_the_top_handle() -> Result<()> {
    // The trace is the palette accent; with the top lip's handle shown it is dropped (one cue, not two lines).
    for (handle, painted) in [(false, true), (true, false)] {
        let mut values = super::initial_models()?;
        values.extend(parity_models());
        values.insert("bar.title.handle".into(), Value::Bool(handle));
        let mut h = Harness::load(
            &root(),
            Path::new("bar/main.luau"),
            &root().join("palette.json"),
            values,
            Config {
                width: 1920,
                height: 50,
                scale: 1.,
            },
        )?;
        settle_harness_animations(&mut h)?;
        let trace = h
            .scene()
            .layers
            .iter()
            .find(|l| l.id.ends_with("title-trace"));
        assert_eq!(
            trace.is_some_and(|l| !l.own.is_empty()),
            painted,
            "handle {handle}"
        );
    }
    Ok(())
}
/// The first item can draw nothing (updates off): the first VISIBLE item reaches the group's edge, with its glyph
/// its own 7 px padding in.
#[test]
fn bar_first_status_item_absent_the_next_one_reaches_the_pill_edge() -> Result<()> {
    let mut values = super::initial_models()?;
    values.extend(parity_models());
    values.insert("bar.updates.enabled".into(), Value::Bool(false));
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.,
        },
    )?;
    settle_harness_animations(&mut h)?;
    let pill = h
        .scene()
        .layers
        .iter()
        .find(|layer| layer.id.ends_with("system-pill"))
        .ok_or("status pill layer missing")?;
    let pill_rect = pill.bounds;
    let first = h
        .session
        .view_nodes()
        .iter()
        .filter(|node| node.id.contains("system-pill") && node.action.is_some())
        .map(|node| bead::ui::rect(&node.draw))
        .min_by(|a, b| a.x.total_cmp(&b.x))
        .ok_or("status targets missing")?;
    assert!(
        (first.x - pill_rect.x).abs() < 0.01,
        "the first visible item reaches the pill's edge: {first:?} in {pill_rect:?}"
    );
    let glyph = bar_texts(&h)
        .into_iter()
        .find(|(text, rect)| text.starts_with("volume") && rect.x >= pill_rect.x)
        .ok_or("sound glyph missing")?
        .1;
    assert!(
        (glyph.x - pill_rect.x - 7.).abs() < 0.51,
        "the glyph is its own 7 px padding from the pill edge: {glyph:?} in {pill_rect:?}"
    );
    h.script([Input::Pointer {
        x: first.x + first.w / 2.,
        y: first.y + first.h / 2.,
    }])?;
    settle_harness_animations(&mut h)?;
    bar_golden(&h.pose((0., 0.), 1.)?, "status-pill-hover-no-updates-1")
}

/// Screen border "none" (the default): transparent bar, three islands and the power button on the silk
/// thread. Goldens: dark at 1 and 1.5, light, a 21:9 width, and a busy desktop (thread at 30 %).
#[test]
fn no_border_bar_floats_islands_on_a_thread_that_fades_with_windows() -> Result<()> {
    let island_bar = |palette: &str,
                      width,
                      scale,
                      busy: bool,
                      extras: bool|
     -> Result<bead_test::Frame> {
        let mut values = super::initial_models()?;
        values.extend(parity_models());
        values.extend([
            ("bar.frame".into(), Value::Bool(false)),
            ("bar.height".into(), Value::Number(44.)),
        ]);
        if extras {
            values.extend(crate::bar_recording::values(true, 75));
            values.extend([
                ("bar.tray.visible".into(), Value::Bool(true)),
                (
                    "bead.desktop.tray".into(),
                    Value::list(vec![
                        serde_json::json!({"id":"a","title":"Chat","icon":"mail-unread","attention":false}),
                        serde_json::json!({"id":"b","title":"Sync","icon":"folder","attention":true}),
                    ]),
                ),
            ]);
        }
        if busy {
            values.insert(
                "bead.workspaces".into(),
                Value::list(vec![
                    serde_json::json!({"id":"one","index":1,"label":"1","active":true,"occupied":true,"hinted":true,"shown":1,"app1":"terminal"}),
                    serde_json::json!({"id":"two","index":2,"label":"2"}),
                ]),
            );
        }
        let mut h = Harness::load_with_icons(
            &root(),
            Path::new("bar/main.luau"),
            &root().join(palette),
            values,
            Config {
                width,
                height: 44,
                scale,
            },
            BTreeMap::from(
                ["mail-unread", "folder"].map(|icon| (icon.to_owned(), root().join("sample.svg"))),
            ),
        )?;
        settle_harness_animations(&mut h)?;
        // B0321: only the islands (and the thread strip) take input; the gaps reach the windows.
        let islands = h.scene().input_islands.clone().unwrap_or_default();
        assert!(
            (3..=8).contains(&islands.len()) && islands.iter().all(|r| r.h <= 44.),
            "island input rects: {islands:?}"
        );
        h.pose((0., 0.), 1.)
    };
    bar_golden(
        &island_bar("palette.json", 1920, 1., false, false)?,
        "bar-islands-1",
    )?;
    bar_golden(
        &island_bar("palette.json", 1920, 1.5, false, false)?,
        "bar-islands-1.5",
    )?;
    bar_golden(
        &island_bar("tests/fixtures/palette-light.json", 1920, 1., false, false)?,
        "bar-islands-light-1",
    )?;
    bar_golden(
        &island_bar("palette.json", 3440, 1., false, false)?,
        "bar-islands-wide-1",
    )?;
    bar_golden(
        &island_bar("palette.json", 1920, 1., true, false)?,
        "bar-islands-busy-1",
    )?;
    bar_golden(
        &island_bar("palette.json", 1920, 1., false, true)?,
        "bar-islands-extras-1",
    )
}

/// Spec 0253: the stack circles at 2 and 5 stacks (the current one lit at rest, every stack's numeral fanned on hover),
/// in both bar variants and both schemes, and the narrow 1366 px bar that keeps the app icons.
#[test]
fn bar_stack_circles_fan_and_narrow_bars_keep_app_icons() -> Result<()> {
    let bar = |frame, palette, width, stacks: usize, scale| {
        stack_bar(frame, palette, width, stacks, stacks.min(3), scale)
    };
    let has_icons = |h: &Harness| bar_texts(h).iter().any(|(text, _)| text == "terminal");
    for (frame, tag) in [(false, "a"), (true, "b")] {
        for scale in [1., 1.5] {
            let mut h = bar(frame, "palette.json", 1920, 5, scale)?;
            assert!(
                has_icons(&h),
                "the 1920 px bar shows the active pearl's app icon"
            );
            assert_eq!(
                stack_lights(h.scene()),
                [0, 0, 255, 0, 0],
                "at rest five circles, the current stack's (3) lit"
            );
            bar_golden(
                &h.pose((0., 0.), 1.)?,
                &format!("bar-stacks-{tag}5-{scale}"),
            )?;
        }
        let mut two = bar(frame, "tests/fixtures/palette-light.json", 1920, 2, 1.)?;
        bar_golden(
            &two.pose((0., 0.), 1.)?,
            &format!("bar-stacks-{tag}2-light-1"),
        )?;
        let mut narrow = bar(frame, "palette.json", 1366, 2, 1.)?;
        assert!(
            has_icons(&narrow),
            "the 1366 px bar keeps the active pearl's app icon"
        );
        bar_golden(&narrow.pose((0., 0.), 1.)?, &format!("bar-narrow-{tag}-1"))?;
    }
    // The first hover frame shows no name tooltip: the fan replaces the strand after 400 ms, and a tooltip circle under
    // the pointer until then flashed as a dark circle (owner 2026-11-20).
    for (frame, scale) in [(false, 1.), (false, 1.5), (true, 1.5)] {
        for palette in ["palette.json", "tests/fixtures/palette-light.json"] {
            let mut h = bar(frame, palette, 1920, 5, scale)?;
            let strand = h
                .session
                .view_nodes()
                .iter()
                .find(|node| node.action.as_deref() == Some("collection.fan"))
                .map(|node| bead::ui::rect(&node.draw))
                .ok_or("stack strand missing")?;
            h.script([Input::Pointer {
                x: strand.x + strand.w / 2.,
                y: strand.y + strand.h / 2.,
            }])?;
            assert!(
                !h.scene()
                    .layers
                    .iter()
                    .any(|layer| layer.id.ends_with("collection-tooltip")),
                "no tooltip circle on the first hover frame: {palette} {scale}"
            );
            if !frame && palette == "palette.json" {
                bar_golden(
                    &h.pose((0., 0.), 1.)?,
                    &format!("bar-stacks-hover-0-{scale}"),
                )?;
            }
        }
    }
    // Hover fans the five stacks out (the 400 ms wait is the animation; a click fans at once); each other pearl goes to its stack.
    let mut h = bar(false, "palette.json", 1920, 5, 1.)?;
    let strand = h
        .session
        .view_nodes()
        .iter()
        .find(|node| node.action.as_deref() == Some("collection.fan"))
        .map(|node| bead::ui::rect(&node.draw))
        .ok_or("stack strand missing")?;
    h.script([Input::Pointer {
        x: strand.x + strand.w / 2.,
        y: strand.y + strand.h / 2.,
    }])?;
    // The fan opens when the hover animation passes 1: wait a clear margin past its 400 ms from the pointer, then
    // render once (settling alone ended a frame short of it under load).
    std::thread::sleep(std::time::Duration::from_millis(500));
    h.update(BTreeMap::new())?;
    let active_x = |h: &Harness| {
        h.scene()
            .layers
            .iter()
            .find(|layer| layer.id.ends_with("active-capsule"))
            .map(|layer| layer.bounds.x)
    };
    let opened = active_x(&h).ok_or("active capsule missing")?;
    settle_harness_animations(&mut h)?;
    // The active capsule moves with the pearls in the fan's first frame; sliding after them it trailed as a dark circle.
    assert!(
        (opened - active_x(&h).ok_or("active capsule missing")?).abs() < 0.5,
        "the active capsule jumps with the fan"
    );
    let goes = |h: &Harness| {
        h.session
            .view_nodes()
            .iter()
            .filter(|node| node.action.as_deref() == Some("collection.switch"))
            .count()
    };
    assert_eq!(
        goes(&h),
        4,
        "fanned, each other stack has its own pearl button"
    );
    assert!(
        !h.session
            .view_nodes()
            .iter()
            .any(|node| node.action.as_deref() == Some("collection.switcher.open")),
        "a fanned strand never opens the desk switcher on a click"
    );
    assert_eq!(stack_numbers(&h), ["1", "2", "3", "4", "5"]);
    bar_golden(&h.pose((0., 0.), 1.)?, "bar-stacks-fan-1")?;
    // Three stacks fanned on the frame bar: three number buttons, the current one (3) in the accent; dark and light.
    for (palette, name) in [
        ("palette.json", "bar-stacks-fan3-1.5"),
        (
            "tests/fixtures/palette-light.json",
            "bar-stacks-fan3-light-1.5",
        ),
    ] {
        let mut h = bar(true, palette, 1920, 3, 1.5)?;
        let badge = h
            .session
            .view_nodes()
            .iter()
            .find(|node| node.action.as_deref() == Some("collection.fan"))
            .map(|node| bead::ui::rect(&node.draw))
            .ok_or("stack mark missing")?;
        h.script([Input::Pointer {
            x: badge.x + badge.w / 2.,
            y: badge.y + badge.h / 2.,
        }])?;
        std::thread::sleep(std::time::Duration::from_millis(500));
        h.update(BTreeMap::new())?;
        settle_harness_animations(&mut h)?;
        assert_eq!(stack_numbers(&h), ["1", "2", "3"], "{name}");
        assert_eq!(goes(&h), 2, "{name}: each other stack is a button");
        bar_golden(&h.pose((0., 0.), 1.)?, name)?;
    }
    // A click counts on the strand's store and fans it at once (the 3 s pin), no hover wait.
    let mut h = bar(false, "palette.json", 1920, 5, 1.)?;
    h.script([
        Input::Click {
            x: strand.x + strand.w / 2.,
            y: strand.y + strand.h / 2.,
        },
        Input::Release,
    ])?;
    assert_eq!(
        h.session.stores.get("bar.stack.fan"),
        Some(&Value::Number(1.))
    );
    h.update(BTreeMap::new())?;
    assert_eq!(goes(&h), 4, "a click fans without the hover wait");
    Ok(())
}

/// Spec 0253 (owner pick A, 2026-11-25): one circle per stack, overlapping left to right, the current one lit: 1, 2 and 3
/// stacks with each position lit, stacked in one sheet per scheme (the frame bar's left 300 px at 1.5), each named for
/// screen readers. Seven stacks show five circles around the current one.
#[test]
fn bar_stack_circles_light_the_current_stack() -> Result<()> {
    for (palette, name) in [
        ("palette.json", "bar-stacks-venn-1.5"),
        (
            "tests/fixtures/palette-light.json",
            "bar-stacks-venn-light-1.5",
        ),
    ] {
        let mut sheet = bead_test::Frame {
            width: 450,
            height: 0,
            pixels: Vec::new(),
        };
        for (stacks, current) in [(1, 1), (2, 1), (2, 2), (3, 1), (3, 2), (3, 3)] {
            let mut h = stack_bar(true, palette, 1920, stacks, current, 1.5)?;
            let mut lit = vec![0u8; stacks];
            lit[current - 1] = 255;
            assert_eq!(stack_lights(h.scene()), lit, "{name}: {current}/{stacks}");
            h.assert_accessible(
                &format!("Stack {current} of {stacks}"),
                accesskit::Role::Button,
            )?;
            let frame = h.pose((0., 0.), 1.)?;
            for row in frame.pixels.chunks(frame.width as usize * 4) {
                sheet
                    .pixels
                    .extend_from_slice(&row[..sheet.width as usize * 4]);
            }
            sheet.height += frame.height;
        }
        bar_golden(&sheet, name)?;
    }
    let h = stack_bar(true, "palette.json", 1920, 7, 6, 1.5)?;
    assert_eq!(
        stack_lights(h.scene()),
        [0, 0, 0, 255, 0],
        "seven stacks show five circles, the current one (6) among them"
    );
    Ok(())
}

/// Spec 0253: a stack switch eases the light from the old circle to the new one (180 ms, out-cubic) through
/// `ui.animated` markers. The switch is one Luau build; every frame after it is a relayout, which runs no Luau, and
/// patches the two fills with no layout pass (the old odometer's eager roll stood still on such frames).
#[test]
fn a_stack_switch_eases_the_light_with_no_luau_per_frame() -> Result<()> {
    let mut h = stack_bar(true, "palette.json", 1920, 3, 1, 1.5)?;
    assert_eq!(stack_lights(h.scene()), [255, 0, 0]);
    let built = h
        .session
        .update(BTreeMap::from([(
            "bar.collection.current".into(),
            Value::Text("stack:2".into()),
        )]))?
        .ok_or("a switch rebuilds the bar")?;
    let started = std::time::Instant::now();
    h.session.commit(built);
    let layouts = h.counters().layouts;
    let (mut between, mut lights) = (0, Vec::new());
    while started.elapsed() < std::time::Duration::from_millis(300) {
        std::thread::sleep(std::time::Duration::from_millis(4));
        let scene = h.session.relayout()?.ok_or("a frame")?;
        h.session.commit(scene.clone());
        lights = stack_lights(&scene);
        if matches!(lights.as_slice(), &[old, new, 0] if old > 0 && old < 255 && new > 0 && new < 255)
        {
            between += 1;
        }
    }
    assert_eq!(
        h.counters().layouts,
        layouts,
        "the ease patches its frames: no Luau, no layout"
    );
    assert!(between > 0, "no frame between the two circles");
    assert_eq!(lights, [0, 255, 0], "the light settles on the new circle");
    Ok(())
}

/// The apply glint starts only from `bar.wallpaper_applied`; a wallpaper-luma change alone (Strand previews, login) never does.
#[test]
fn apply_glint_ignores_luma_changes_and_starts_on_the_applied_counter() -> Result<()> {
    let mut values = super::initial_models()?;
    values.extend(parity_models());
    values.extend([
        ("bar.frame".into(), Value::Bool(false)),
        ("bar.height".into(), Value::Number(44.)),
    ]);
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 44,
            scale: 1.,
        },
    )?;
    settle_harness_animations(&mut h)?;
    let glint = |h: &Harness| h.scene().layers.iter().any(|l| l.id.contains("glint"));
    assert!(!glint(&h), "no glint at rest");
    let grid = |v: f64| {
        Value::list(vec![
            serde_json::json!({"cols":2,"rows":1,"on_surface":0.8,"surface":0.02,"cells":[v,v]}),
        ])
    };
    for v in [0.2, 0.7] {
        h.update(BTreeMap::from([(
            "bead.desktop.wallpaper.luma".into(),
            grid(v),
        )]))?;
        assert!(!glint(&h), "a luma change alone must not start the glint");
    }
    h.update(BTreeMap::from([(
        "bar.wallpaper_applied".into(),
        Value::Number(1.),
    )]))?;
    assert!(glint(&h), "the applied counter starts the glint");
    Ok(())
}

/// Owner 2026-11-14: Settings > Top bar > Workspace style "App icons" with the +N fold off: the active
/// workspace lists every window. The harness has no deterministic desktop-icon fixtures, so the rows
/// carry empty icon names and the goldens show the category-glyph fallback of that style.
#[test]
fn workspace_app_icons_style_shows_every_window() -> Result<()> {
    for (name, palette) in [
        ("bar-workspace-icons-1", "palette.json"),
        (
            "bar-workspace-icons-light-1",
            "tests/fixtures/palette-light.json",
        ),
    ] {
        let mut values = super::initial_models()?;
        values.extend(parity_models());
        values.insert("bar.workspace.style".into(), Value::Text("icons".into()));
        values.insert("bar.workspace.overflow".into(), Value::Bool(false));
        values.insert(
            "bead.workspaces".into(),
            Value::list(vec![
                serde_json::json!({"id":"one","index":1,"label":"1","active":true,"hinted":true,"shown":5,"overflow":"",
                    "app1":"terminal","icon1":"","app2":"language","icon2":"","app3":"code","icon3":"",
                    "app4":"mail","icon4":"","app5":"apps","icon5":""}),
                serde_json::json!({"id":"two","index":2,"label":"2","occupied":true}),
                serde_json::json!({"id":"three","index":3,"label":"3"}),
            ]),
        );
        let mut h = Harness::load(
            &root(),
            Path::new("bar/main.luau"),
            &root().join(palette),
            values,
            Config {
                width: 1920,
                height: 50,
                scale: 1.,
            },
        )?;
        settle_harness_animations(&mut h)?;
        let texts = bar_texts(&h);
        assert!(
            ["language", "code", "mail", "apps"]
                .iter()
                .all(|glyph| texts.iter().any(|(t, _)| t == glyph)),
            "every window shows: {texts:?}"
        );
        assert!(
            !texts.iter().any(|(t, _)| t.starts_with('+')),
            "no +N with the fold off"
        );
        bar_golden(&h.pose((0., 0.), 1.)?, name)?;
    }
    Ok(())
}

/// SH-1204-1: a pearl's numeral takes the ink, dark or light, that reads best on its enamel. A light theme's accents
/// are mid to dark (they hold 3:1 on its light grounds), and one dark ink fell to about 1:1 on them (2026-12-04,
/// accent option D). Every numeral now holds 3:1 on its pearl: the nacre body pulled 40 % toward the accent.
#[test]
fn workspace_numerals_read_on_their_pearls_in_a_light_theme() -> Result<()> {
    fn luminance(c: [u8; 4]) -> f64 {
        let lin = |v: u8| {
            let v = f64::from(v) / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    }
    let contrast = |a: [u8; 4], b: [u8; 4]| {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    };
    let mut doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(
        root().join("tests/fixtures/palette-light.json"),
    )?)?;
    for (role, hex) in [
        ("primaryVivid", "3a46b8"),
        ("secondaryVivid", "7a2f90"),
        ("tertiaryVivid", "1f5a75"),
    ] {
        doc["colours"][role] = hex.into();
    }
    let dir = std::env::temp_dir().join(format!("pearl-numerals-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let palette = dir.join("palette-light-dark-accents.json");
    std::fs::write(&palette, doc.to_string())?;
    let mut values = super::initial_models()?;
    values.extend(parity_models());
    values.insert(
        "bead.workspaces".into(),
        Value::list(
            (1..=6)
                .map(|i| serde_json::json!({"id":format!("ws{i}"),"index":i,"label":i.to_string(),"active":i==1,"occupied":true}))
                .collect(),
        ),
    );
    let config = Config {
        width: 1920,
        height: 50,
        scale: 1.,
    };
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &palette,
        values,
        config,
    )?;
    settle_harness_animations(&mut h)?;
    let _ = std::fs::remove_dir_all(&dir);
    // bar/pearl.luau `ground`: the recipe's mid tone under the numeral.
    let body = [230, 222, 231, 255];
    let glossed = |fill: [u8; 4]| -> [u8; 4] {
        std::array::from_fn(|i| (f64::from(body[i]) * 0.6 + f64::from(fill[i]) * 0.4).round() as u8)
    };
    let scene = h.scene();
    let mut pearls = Vec::new();
    let mut numerals = Vec::new();
    // The workspace row sits in the bar's left island.
    for layer in &scene.layers {
        for primitive in &scene.primitives[layer.own.clone()] {
            match primitive {
                bead::render::Primitive::Rounded { rect, fill, .. }
                    if (18. ..=24.).contains(&rect.w) && fill[3] == 255 && rect.x < 600. =>
                {
                    pearls.push((*rect, *fill))
                }
                bead::render::Primitive::Text {
                    rect, text, color, ..
                } if text.len() == 1 && ("1"..="6").contains(&text.as_str()) && rect.x < 600. => {
                    numerals.push((text.clone(), *rect, *color))
                }
                _ => {}
            }
        }
    }
    let mut checked = 0;
    for (text, rect, ink) in &numerals {
        let (x, y) = (rect.x + rect.w / 2., rect.y + rect.h / 2.);
        let Some((_, fill)) = pearls
            .iter()
            .find(|(p, _)| x >= p.x && x <= p.x + p.w && y >= p.y && y <= p.y + p.h)
        else {
            continue;
        };
        let ratio = contrast(*ink, glossed(*fill));
        assert!(
            ratio >= 3.,
            "numeral {text} {ink:?} on {fill:?}: {ratio:.2}"
        );
        checked += 1;
    }
    assert_eq!(checked, 6, "every pearl's numeral: {numerals:?}");
    Ok(())
}

/// The numeral ink `pearl_dark` keeps 4.5:1 (small text) on the pearl ground of every accent the workspace row
/// blends (primary, secondary, tertiary and the two midpoints), in every shipped Orient palette, light and dark.
#[test]
fn pearl_dark_ink_holds_4_5_on_every_palettes_accents() -> Result<()> {
    let lin = |v: f64| {
        let v = v / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let lum = |c: [f64; 3]| 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]);
    let hex = |s: &str| -> [f64; 3] {
        std::array::from_fn(|i| f64::from(u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()))
    };
    let mix = |a: [f64; 3], b: [f64; 3], t: f64| -> [f64; 3] {
        std::array::from_fn(|i| a[i] * (1. - t) + b[i] * t)
    };
    let tokens = std::fs::read_to_string(root().join("bar/tokens.luau"))?;
    let token = |name: &str| -> [f64; 3] {
        let n: Vec<f64> = tokens
            .split(&format!("{name}={{"))
            .nth(1)
            .expect("pearl token")
            .split('}')
            .next()
            .unwrap()
            .split(',')
            .take(3)
            .map(|v| v.trim().parse().unwrap())
            .collect();
        [n[0], n[1], n[2]]
    };
    let (ink, cream) = (token("pearl_dark"), token("pearl_cream"));
    let ratio = |a: [f64; 3], b: [f64; 3]| {
        let (a, b) = (lum(a), lum(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    };
    let body = [230., 222., 231.]; // bar/pearl.luau `ground`: the body's mid stop, pulled 40 % toward the accent
    let palettes: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(
        root().join("../deps/orient/tests/orient-gallery/palettes.json"),
    )?)?;
    let (mut worst, mut worst_flat, mut cases) = (f64::MAX, f64::MAX, 0);
    let mut worst_case = String::new();
    for (name, variants) in palettes.as_object().unwrap() {
        for (variant, doc) in variants.as_object().unwrap() {
            let c = |role: &str| hex(doc["colours"][role].as_str().unwrap());
            let (p, s, t) = (c("primaryVivid"), c("secondaryVivid"), c("tertiaryVivid"));
            for accent in [p, mix(p, s, 0.5), s, mix(s, t, 0.5), t] {
                let r = ratio(mix(body, accent, 0.4), ink);
                assert!(r >= 4.5, "{name} {variant}: {r:.2}");
                worst = worst.min(r);
                // Gradients off: the flat fill (accent warmed toward cream, .4 current / .1 other), black or white.
                for warm in [0.1, 0.4] {
                    let ground = mix(accent, cream, warm);
                    let flat = ratio(ground, [0.; 3]).max(ratio(ground, [255.; 3]));
                    if flat < worst_flat {
                        (worst_flat, worst_case) = (flat, format!("{name} {variant} flat {warm}"));
                    }
                }
                cases += 1;
            }
        }
    }
    println!("pearl_dark lowest {worst:.3}, flat {worst_flat:.3} over {cases} accents");
    assert!(worst_flat >= 4.5, "{worst_case}: {worst_flat:.2}");
    assert!(cases >= 100, "palettes read: {cases}");
    Ok(())
}

/// Owner bug 2026-11-24: a measured wallpaper with a fully dark or bright cell (0.0, 1.0) in
/// bead.desktop.wallpaper.luma made every bar action fail ("Rust-owned and read-only to actions":
/// Luau hands 0.0 back as 0), so a press-drag on any bar item blanked the bar. Bead B0393 compares
/// store numbers numerically; this guards it end to end with a real Luau action (the stack click).
#[test]
fn bar_actions_survive_whole_numbers_in_the_wallpaper_luma() -> Result<()> {
    let mut cells = vec![0.5; crate::wallpaper_luma::COLS * crate::wallpaper_luma::ROWS];
    (cells[0], cells[1]) = (0., 1.);
    let mut values = super::initial_models()?;
    values.extend(parity_models());
    let rows: Vec<_> = (1..=5)
        .map(|i| serde_json::json!({"id":format!("stack:{i}"),"label":i.to_string(),"index":i,"output":"eDP-1","active":i == 3}))
        .collect();
    values.extend([
        ("bar.frame".into(), Value::Bool(false)),
        ("bar.height".into(), Value::Number(44.)),
        ("bar.collections".into(), Value::list(rows)),
        ("bar.collection.output".into(), Value::Text("eDP-1".into())),
        (
            "bar.collection.current".into(),
            Value::Text("stack:3".into()),
        ),
        (
            crate::wallpaper_luma::STORE.into(),
            crate::wallpaper_luma::store_value_for_test(1., 0., cells),
        ),
    ]);
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 44,
            scale: 1.,
        },
    )?;
    settle_harness_animations(&mut h)?;
    let strand = h
        .session
        .view_nodes()
        .iter()
        .find(|node| node.action.as_deref() == Some("collection.fan"))
        .map(|node| bead::ui::rect(&node.draw))
        .ok_or("stack strand missing")?;
    h.script([
        Input::Click {
            x: strand.x + strand.w / 2.,
            y: strand.y + strand.h / 2.,
        },
        Input::Release,
    ])?;
    assert_eq!(
        h.session.stores.get("bar.stack.fan"),
        Some(&Value::Number(1.)),
        "the stack click's Luau action ran"
    );
    Ok(())
}

/// Owner bug 2026-11-24: hovering a long title showed a full-width grey tooltip over the title that ran
/// past the bar. Hover keeps the middle-ellipsized title in its slot and draws nothing below the bar.
#[test]
fn hovering_a_long_title_keeps_it_in_the_bar() -> Result<()> {
    let full = "nacre-desktop/nacre: A wallpaper-themed desktop shell for niri built on the Bead framework. - Brave Origin";
    let mut values = super::initial_models()?;
    values.insert("bead.focused_title".into(), Value::Text(full.into()));
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.,
        },
    )?;
    settle_harness_animations(&mut h)?;
    let band = h
        .session
        .view_nodes()
        .iter()
        .find(|node| node.id.ends_with("title-band"))
        .map(|node| bead::ui::rect(&node.draw))
        .ok_or("bar title band missing")?;
    h.script([Input::Pointer {
        x: band.x + band.w / 2.,
        y: band.y + band.h / 2.,
    }])?;
    settle_harness_animations(&mut h)?;
    let texts: Vec<_> = h
        .scene()
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            bead::render::Primitive::Text { text, rect, .. } => Some((text.clone(), *rect)),
            _ => None,
        })
        .collect();
    assert!(
        !texts.iter().any(|(text, _)| text == full),
        "no full-width copy of the title on hover: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|(text, _)| text.starts_with("nacre-desktop") && text.contains('…')),
        "the hovered title stays middle-ellipsized: {texts:?}"
    );
    assert!(
        texts.iter().all(|(_, rect)| rect.y + rect.h <= 50.),
        "nothing draws below the bar: {texts:?}"
    );
    Ok(())
}

/// D1/D2/D3 (spec 0237): every attention state the bar can show at once: Ethernet + VPN lock,
/// a connected Bluetooth device with its battery, a low battery with its percent, headphones,
/// Do Not Disturb (badge hidden), a running recording, the named stack cap, a real app icon
/// fallback glyph and a middle-ellipsized title; dark and light.
#[test]
fn bar_status_states_render_every_attention_state() -> Result<()> {
    let groups = Value::list(vec![
        serde_json::json!({"id":"niri-collection:1","label":"Personal","name":"Personal","index":1,"active":true}),
        serde_json::json!({"id":"niri-collection:2","label":"Research","name":"Research","index":2,"active":false}),
        serde_json::json!({"id":"niri-collection:3","label":"3","index":3,"active":false}),
    ]);
    for (palette, suffix) in [
        ("palette.json", ""),
        ("tests/fixtures/palette-light.json", "-light"),
    ] {
        let mut values = super::initial_models()?;
        values.extend(parity_models());
        values.extend(BTreeMap::from([
            ("bar.updates.count".into(), Value::Number(0.)),
            ("bar.dnd".into(), Value::Bool(true)),
            ("bead.desktop.network".into(), Value::Text("lan".into())),
            ("bead.desktop.network.vpn".into(), Value::Bool(true)),
            ("bead.desktop.bluetooth".into(), Value::Text("bluetooth_connected".into())),
            ("bead.desktop.bluetooth.value".into(), Value::Text("72".into())),
            ("bead.desktop.battery".into(), Value::Text("battery_android_alert".into())),
            ("bead.desktop.battery.value".into(), Value::Text("18".into())),
            ("bead.desktop.audio".into(), Value::Text("headphones".into())),
            ("bar.stack.style".into(), Value::Text("name".into())),
            ("bar.collections".into(), groups.clone()),
            ("bar.collection.current".into(), Value::Text("niri-collection:1".into())),
            ("bead.focused_app_glyph".into(), Value::Text("terminal".into())),
            (
                "bead.focused_title".into(),
                Value::Text(
                    "kitty · ~/Projects/nacre/crates/nacre-shell/src/service_views_tests.rs · nacre-shell"
                        .into(),
                ),
            ),
        ]));
        values.extend(crate::bar_recording::values(true, 42));
        let mut h = Harness::load(
            &root(),
            Path::new("bar/main.luau"),
            &root().join(palette),
            values,
            Config {
                width: 1920,
                height: 50,
                scale: 1.,
            },
        )?;
        settle_harness_animations(&mut h)?;
        let texts: Vec<String> = bar_texts(&h).into_iter().map(|(text, _)| text).collect();
        for expected in [
            "lan",
            "lock",
            "bluetooth_connected",
            "battery_android_alert",
            "18 %",
            "headphones",
            "do_not_disturb_on",
            "radio_button_checked",
            "0:42",
            "stacks",
            "Personal",
            "terminal",
            "11:02",
        ] {
            assert!(
                texts.iter().any(|t| t == expected),
                "{expected} missing from {texts:?}"
            );
        }
        assert!(
            !texts.iter().any(|t| t == "72 %"),
            "the Bluetooth device's number is off by default: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "15" || t == "0"),
            "Do Not Disturb hides the count and 0 updates show no badge: {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t.starts_with("kitty") && t.contains('…') && t.ends_with("nacre-shell")),
            "the title ellipsizes in the middle: {texts:?}"
        );
        bar_golden(&h.pose((0., 0.), 1.)?, &format!("bar-states{suffix}-1"))?;
    }
    Ok(())
}

/// Row 83 S1 (Bead B0418): the title's width moves on a sampled `ui.animated` marker, so a title change neither
/// re-runs the bar script on every animation frame nor re-keys the title text: the label is ellipsized once, at
/// its target width, and only the island grows around it (the eager `ui.animate` re-ellipsized it per frame).
#[test]
fn a_growing_title_keeps_its_label_while_the_island_moves() -> Result<()> {
    let mut values = super::initial_models()?;
    values.extend(parity_models());
    values.insert("bead.focused_title".into(), Value::Text("a".into()));
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.,
        },
    )?;
    settle_harness_animations(&mut h)?;
    let title = "A much longer window title than the one the bar showed before";
    h.update(BTreeMap::from([(
        "bead.focused_title".into(),
        Value::Text(title.into()),
    )]))?;
    let mut labels = std::collections::BTreeSet::new();
    for _ in 0..64 {
        labels.extend(
            bar_texts(&h)
                .into_iter()
                .filter(|(text, _)| text.starts_with("A much"))
                .map(|(text, _)| text),
        );
        let Some(deadline) = h.session.preview_deadline() else {
            break;
        };
        let now = std::time::Instant::now();
        if deadline > now {
            std::thread::sleep(deadline.duration_since(now));
        }
        h.update(BTreeMap::new())?;
    }
    assert_eq!(
        labels,
        std::collections::BTreeSet::from([title.to_owned()]),
        "the title label is re-ellipsized while its width animates"
    );
    Ok(())
}

/// The daemon's `recorder` topic reaches the bar: with the status modules placed at an offset (the owner's layout,
/// split from its old pill), the indicator leads their shared pill instead of standing at the right edge on top of it.
#[test]
fn recording_indicator_leads_a_placed_status_pill() -> Result<()> {
    let topic = bead::core::source::Snapshot {
        epoch: "test".into(),
        revision: 1,
        data: std::sync::Arc::new(serde_json::json!({"recording": true})),
        connected: true,
    };
    assert!(crate::bar_recording::recording(&topic));
    let mut document: serde_json::Value =
        serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    // The recorder through the clock (3..=10), as `widgets::values` splits a pill placed at 58.
    for at in 3..=10 {
        document["hosts"]["top_bar"]["instances"][at]["slot"]["offset"] = 58.into();
    }
    let mut values = super::initial_models()?;
    values.extend(parity_models());
    values.extend(crate::bar_recording::values(true, 42));
    values.insert("widgets.layout".into(), Value::list(vec![document]));
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.,
        },
    )?;
    let texts = bar_texts(&h);
    let elapsed = texts
        .iter()
        .find(|(t, _)| t == "0:42")
        .expect("elapsed drawn")
        .1;
    let icon = texts
        .iter()
        .find(|(t, _)| t == "radio_button_checked")
        .expect("icon drawn")
        .1;
    let pill_left = texts
        .iter()
        .filter(|(t, r)| r.x > elapsed.x && t != "0:42" && t != "radio_button_checked")
        .map(|(_, r)| r.x)
        .fold(f32::MAX, f32::min);
    assert!(
        icon.x < elapsed.x && elapsed.x + elapsed.w < pill_left,
        "indicator {icon:?} {elapsed:?} must end before the pill at {pill_left}"
    );
    // The time box is as wide as "0:00" (about 30 px), not the "00:00:00" (about 58 px) it used to reserve, so the
    // button sits beside the pill with the normal gap (owner 2026-11-26).
    assert!(
        elapsed.w < 40.,
        "the time box reserves no hours: {elapsed:?}"
    );
    bar_golden(&h.pose((0., 0.), 1.)?, "bar-recording-placed-1")
}

/// One setting ("Show percentages in the bar") shows or hides every number in the status cluster
/// (battery, the Bluetooth device's battery, volume); the charger bolt shows whenever plugged in,
/// also at 100 %, in its own accent rather than the battery glyph's colour.
#[test]
fn status_percentages_are_one_setting_and_the_bolt_has_its_own_accent() -> Result<()> {
    let render = |percent: bool, plugged: bool| -> Result<Vec<(String, [u8; 4])>> {
        let mut values = super::initial_models()?;
        values.extend(parity_models());
        values.extend(BTreeMap::from([
            ("bead.desktop.network".into(), Value::Text("lan".into())),
            (
                "bead.desktop.battery".into(),
                Value::Text("battery_full".into()),
            ),
            (
                "bead.desktop.battery.value".into(),
                Value::Text("100".into()),
            ),
            ("bead.desktop.battery.plugged".into(), Value::Bool(plugged)),
            (
                "bead.desktop.bluetooth".into(),
                Value::Text("bluetooth_connected".into()),
            ),
            (
                "bead.desktop.bluetooth.value".into(),
                Value::Text("72".into()),
            ),
            ("bead.desktop.audio".into(), Value::Text("volume_up".into())),
            ("bead.desktop.audio.label".into(), Value::Text("45%".into())),
            ("bar.status.percent".into(), Value::Bool(percent)),
        ]));
        let mut h = Harness::load(
            &root(),
            Path::new("bar/main.luau"),
            &root().join("palette.json"),
            values,
            Config {
                width: 1920,
                height: 50,
                scale: 1.,
            },
        )?;
        settle_harness_animations(&mut h)?;
        let mut texts = Vec::new();
        for layer in &h.scene().layers {
            for primitive in &h.scene().primitives[layer.own.clone()] {
                if let bead::render::Primitive::Text { text, color, .. } = primitive {
                    texts.push((text.clone(), *color));
                }
            }
        }
        Ok(texts)
    };
    let off = render(false, false)?;
    assert!(off.iter().any(|(t, _)| t == "battery_full"));
    assert!(
        !off.iter().any(|(t, _)| t.contains('%') || t == "bolt"),
        "no number and no bolt: {off:?}"
    );
    let on = render(true, true)?;
    for number in ["100 %", "72 %", "45%"] {
        assert!(
            on.iter().any(|(t, _)| t == number),
            "{number} missing: {on:?}"
        );
    }
    let colour = |name: &str| on.iter().find(|(t, _)| t == name).map(|(_, c)| *c);
    let (bolt, glyph) = (
        colour("bolt").ok_or("bolt missing")?,
        colour("battery_full"),
    );
    assert_ne!(
        Some(bolt),
        glyph,
        "the bolt shares the battery glyph's colour"
    );
    assert!(
        render(false, true)?.iter().any(|(t, _)| t == "bolt"),
        "bolt shows at 100 % while plugged in"
    );
    Ok(())
}

/// B0192: workspace motion schedules advancing frames and reaches both targets at 120 Hz.
/// NACRE_TEST_PERF=1 additionally checks real-time cadence on an idle host.
#[test]
fn workspace_switch_ticks_every_refresh_at_120_hz_in_both_directions() -> Result<()> {
    let refresh = std::time::Duration::from_nanos(8_333_333);
    let row = |active: usize| {
        Value::list(
            (1..=3)
                .map(|i| {
                    serde_json::json!({"id":format!("w{i}"),"index":i,"label":i.to_string(),"active":i == active,"icon_mode":false})
                })
                .collect(),
        )
    };
    let mut values = super::initial_models()?;
    values.insert("bead.workspaces".into(), row(3));
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.5,
        },
    )?;
    h.session.set_frame_interval(refresh);
    settle_harness_animations(&mut h)?;
    let capsule_x = |h: &Harness| -> Result<f32> {
        let layer = h
            .scene()
            .layers
            .iter()
            .find(|layer| layer.id.ends_with("active-capsule"))
            .ok_or("active workspace capsule missing")?;
        h.scene().primitives[layer.own.clone()]
            .iter()
            .find_map(|primitive| {
                if let bead::render::Primitive::Rounded { rect, .. } = primitive {
                    Some(rect.x)
                } else {
                    None
                }
            })
            .ok_or_else(|| "active workspace capsule geometry missing".into())
    };
    let original_x = capsule_x(&h)?;
    for (from, to) in [(3, 1), (1, 3)] {
        let start_x = capsule_x(&h)?;
        h.update(BTreeMap::from([("bead.workspaces".into(), row(to))]))?;
        assert!(
            h.session.preview_deadline().is_some(),
            "workspace {from}->{to} must animate"
        );
        let mut deadlines = Vec::new();
        let mut previous_x = start_x;
        while let Some(deadline) = h.session.preview_deadline() {
            assert!(
                deadlines.len() < 64,
                "workspace {from}->{to} did not settle"
            );
            if let Some(previous) = deadlines.last() {
                assert!(deadline > *previous, "workspace deadlines must advance");
            }
            deadlines.push(deadline);
            let now = std::time::Instant::now();
            if deadline > now {
                std::thread::sleep(deadline - now);
            }
            h.update(BTreeMap::new())?;
            let x = capsule_x(&h)?;
            assert!(
                (x - previous_x) * (to as f32 - from as f32) >= -0.01,
                "workspace {from}->{to} reversed direction: {previous_x} -> {x}"
            );
            previous_x = x;
        }
        let target_x = h
            .session
            .view_nodes()
            .iter()
            .find(|node| {
                node.action.as_deref() == Some("backend.workspace.switch")
                    && node.action_arg == Some(Value::Text(format!("w{to}")))
            })
            .map(|node| bead::ui::rect(&node.draw).x)
            .ok_or("workspace target missing")?;
        assert!(
            (previous_x - target_x).abs() < 0.01,
            "workspace {from}->{to} did not reach its target: {previous_x} != {target_x}"
        );
        if std::env::var("NACRE_TEST_PERF").as_deref() != Ok("1") {
            continue;
        }
        assert!(
            deadlines.len() >= 16,
            "workspace {from}->{to}: {} frames; a 60 Hz tick would give about 11",
            deadlines.len()
        );
        // Debug-build stages are slow enough to skip slots, so judge the schedule by its median gap.
        let mut gaps: Vec<_> = deadlines
            .windows(2)
            .map(|pair| pair[1].saturating_duration_since(pair[0]))
            .collect();
        gaps.sort();
        let median = gaps[gaps.len() / 2];
        assert!(
            median <= refresh + std::time::Duration::from_millis(1),
            "workspace {from}->{to}: median scheduled gap {median:?} exceeds one refresh"
        );
    }
    assert!(
        (capsule_x(&h)? - original_x).abs() < 0.01,
        "return motion reaches the original workspace"
    );
    Ok(())
}

/// Platform 2026-11-30: when the pearl the highlight leaves is removed in the same update (the
/// trailing one), the highlight fades in on its way instead of showing as an empty pill at the
/// vacated slot; a plain switch keeps it opaque.
#[test]
fn the_workspace_highlight_fades_in_when_the_pearl_it_leaves_is_removed() -> Result<()> {
    let row = |count: usize, active: usize| {
        Value::list(
            (1..=count)
                .map(|i| {
                    serde_json::json!({"id":format!("w{i}"),"index":i,"label":i.to_string(),"active":i == active,"icon_mode":false})
                })
                .collect(),
        )
    };
    let mut values = super::initial_models()?;
    values.insert("bead.workspaces".into(), row(4, 4));
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.,
        },
    )?;
    settle_harness_animations(&mut h)?;
    // A fully transparent capsule may draw nothing: that reads as 0.
    let alpha = |h: &Harness| -> u8 {
        let scene = h.scene();
        scene
            .layers
            .iter()
            .find(|layer| layer.id.ends_with("active-capsule"))
            .and_then(|layer| {
                scene.primitives[layer.own.clone()]
                    .iter()
                    .find_map(|primitive| match primitive {
                        bead::render::Primitive::Rounded { fill, .. } => Some(fill[3]),
                        _ => None,
                    })
            })
            .unwrap_or(0)
    };
    let opaque = alpha(&h);
    assert!(opaque > 0, "the resting highlight is drawn");
    h.update(BTreeMap::from([("bead.workspaces".into(), row(3, 2))]))?;
    let first = alpha(&h);
    assert!(
        first <= opaque / 4,
        "the highlight leaving removed pearl 4 starts hidden: alpha {first} of {opaque}"
    );
    settle_harness_animations(&mut h)?;
    assert_eq!(alpha(&h), opaque, "the highlight ends opaque");
    h.update(BTreeMap::from([("bead.workspaces".into(), row(3, 3))]))?;
    assert_eq!(
        alpha(&h),
        opaque,
        "a plain switch keeps the highlight opaque"
    );
    Ok(())
}

#[test]
fn workspace_overflow_and_app_icons_share_a_vertical_centre_at_both_scales() -> Result<()> {
    for scale in [1., 1.5] {
        let mut values = super::initial_models()?;
        values.insert(
            "bead.workspaces".into(),
            Value::list(vec![serde_json::json!({"id":"one","index":1,"label":"1",
                "active":true,"hinted":true,"shown":3,"overflow":"+2",
                "app1":"terminal","app2":"language","app3":"folder"})]),
        );
        let mut h = Harness::load(
            &root(),
            Path::new("bar/main.luau"),
            &root().join("palette.json"),
            values,
            Config {
                width: 1920,
                height: 50,
                scale,
            },
        )?;
        settle_harness_animations(&mut h)?;
        let centre = |text: &str| {
            h.scene()
                .primitives
                .iter()
                .find_map(|primitive| match primitive {
                    bead::render::Primitive::Text {
                        text: value, rect, ..
                    } if value == text => Some(rect.y + rect.h / 2.),
                    _ => None,
                })
                .expect("workspace hint text")
        };
        for icon in ["terminal", "language", "folder"] {
            assert!(
                (centre("+2") - centre(icon)).abs() <= 0.5,
                "scale {scale}: badge centre {} differs from {icon} centre {}",
                centre("+2"),
                centre(icon)
            );
        }
    }
    Ok(())
}

#[test]
fn workspace_icon_cells_share_one_bar_pill_at_both_scales() -> Result<()> {
    for scale in [1., 1.5] {
        let mut values = super::initial_models()?;
        // Icon mode is only reachable with icons configured (the prefs publish them); the thread hides then.
        values.insert(
            "bar.workspace.icons".into(),
            Value::list(vec![serde_json::json!({"icon":"apps"})]),
        );
        values.insert(
            "bead.workspaces".into(),
            Value::list(vec![
                serde_json::json!({"id":"one","index":1,"label":"1","active":true,"icon_mode":true}),
                serde_json::json!({"id":"apps","index":2,"label":"","icon":"apps","icon_mode":true}),
                serde_json::json!({"id":"two","index":3,"label":"2","icon_mode":true}),
            ]),
        );
        let mut h = Harness::load(
            &root(),
            Path::new("bar/main.luau"),
            &root().join("palette.json"),
            values,
            Config {
                width: 1920,
                height: 50,
                scale,
            },
        )?;
        settle_harness_animations(&mut h)?;
        assert!(
            h.scene()
                .layers
                .iter()
                .any(|layer| layer.id.ends_with("active-capsule")),
            "workspace row must expose one shared active capsule"
        );
        assert_eq!(
            h.session
                .view_nodes()
                .iter()
                .filter(|node| node.action.as_deref() == Some("backend.workspace.switch"))
                .count(),
            3,
            "each workspace remains independently clickable"
        );
        let frame = h.pose((0., 0.), 1.)?;
        let golden = root()
            .join("tests/goldens")
            .join(format!("workspaces-pill-{scale}.png"));
        if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
            frame.save(&golden)?;
        }
        frame.compare(
            &golden,
            bead_test::Tolerance::default(),
            &std::env::temp_dir().join(format!("bead-workspaces-pill-{scale}")),
        )?;

        let mut targets: Vec<_> = h
            .session
            .view_nodes()
            .iter()
            .filter(|node| node.action.as_deref() == Some("backend.workspace.switch"))
            .map(|node| bead::ui::rect(&node.draw))
            .collect();
        targets.sort_by(|a, b| a.x.total_cmp(&b.x));
        let rect = *targets.get(1).ok_or("workspace hover target missing")?;
        h.script([Input::Pointer {
            x: rect.x + rect.w / 2.,
            y: rect.y + rect.h / 2.,
        }])?;
        let hover = h.pose((0., 0.), 1.)?;
        let golden = root()
            .join("tests/goldens")
            .join(format!("workspaces-pill-hover-{scale}.png"));
        if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
            hover.save(&golden)?;
        }
        hover.compare(
            &golden,
            bead_test::Tolerance::default(),
            &std::env::temp_dir().join(format!("bead-workspaces-pill-hover-{scale}")),
        )?;

        let capsule_bounds = |h: &Harness| -> Result<(f32, f32)> {
            let layer = h
                .scene()
                .layers
                .iter()
                .find(|layer| layer.id.ends_with("active-capsule"))
                .ok_or("active workspace capsule layer missing")?;
            h.scene().primitives[layer.own.clone()]
                .iter()
                .find_map(|primitive| match primitive {
                    bead::render::Primitive::Rounded { rect, .. } => Some((rect.x, rect.w)),
                    _ => None,
                })
                .ok_or_else(|| "active workspace capsule geometry missing".into())
        };
        let pill_width = |h: &Harness| -> Result<f32> {
            let layer = h
                .scene()
                .layers
                .iter()
                .find(|layer| {
                    layer.id.ends_with("capsule") && !layer.id.ends_with("active-capsule")
                })
                .ok_or("workspace pill layer missing")?;
            // The strand draws no pill (owner pick 2026-12-12): its box is its layer.
            Ok(layer.bounds.w)
        };
        let move_capsule = |h: &mut Harness, model: Vec<serde_json::Value>| -> Result<()> {
            h.update(BTreeMap::from([(
                "bead.workspaces".into(),
                Value::list(model),
            )]))?;
            assert!(
                h.session.preview_deadline().is_some(),
                "workspace position or width change must animate"
            );
            Ok(())
        };
        // Steps the motion in ~4 ms wall-clock slices until `moving` sees it under way (a fixed 50 ms sleep overshot
        // the whole motion on a loaded host); the asserts below then judge that early frame.
        let until_moving =
            |h: &mut Harness, moving: &dyn Fn(&Harness) -> Result<bool>| -> Result<()> {
                for _ in 0..250 {
                    std::thread::sleep(std::time::Duration::from_millis(4));
                    h.update(BTreeMap::new())?;
                    if moving(h)? || h.session.preview_deadline().is_none() {
                        break;
                    }
                }
                Ok(())
            };
        let before_switch = capsule_bounds(&h)?;
        move_capsule(
            &mut h,
            vec![
                serde_json::json!({"id":"one","index":1,"label":"1","occupied":true,"icon_mode":false}),
                serde_json::json!({"id":"two","index":2,"label":"2","active":true,"icon_mode":false}),
                serde_json::json!({"id":"three","index":3,"label":"3","icon_mode":false}),
            ],
        )?;
        until_moving(&mut h, &|h: &Harness| {
            let at = capsule_bounds(h)?;
            Ok(at.0 > before_switch.0 && at.1 < before_switch.1)
        })?;
        let switch_mid = capsule_bounds(&h)?;
        assert!(
            switch_mid.0 > before_switch.0 && switch_mid.0 < before_switch.0 + 34.,
            "active capsule must travel between workspace cells: {before_switch:?} -> {switch_mid:?}"
        );
        assert!(
            switch_mid.1 < before_switch.1 && switch_mid.1 > 32.,
            "active capsule width must resize with changing window hints"
        );
        settle_harness_animations(&mut h)?;

        let before_add = capsule_bounds(&h)?;
        let pill_before_add = pill_width(&h)?;
        move_capsule(
            &mut h,
            vec![
                serde_json::json!({"id":"one","index":1,"label":"1","icon_mode":false}),
                serde_json::json!({"id":"two","index":2,"label":"2","icon_mode":false}),
                serde_json::json!({"id":"three","index":3,"label":"3","icon_mode":false}),
                serde_json::json!({"id":"four","index":4,"label":"4","active":true,"icon_mode":false}),
            ],
        )?;
        until_moving(&mut h, &|h: &Harness| {
            Ok(capsule_bounds(h)?.0 > before_add.0 + 1. && pill_width(h)? > pill_before_add + 1.)
        })?;
        let add_mid = capsule_bounds(&h)?;
        let pill_add_mid = pill_width(&h)?;
        assert!(
            add_mid.0 > before_add.0 + 1.,
            "new workspace must not make the active capsule jump directly to its slot"
        );
        assert!(
            pill_add_mid > pill_before_add + 1.,
            "outer pill width must animate as a workspace is added"
        );
        settle_harness_animations(&mut h)?;
        let pill_after_add = pill_width(&h)?;
        assert!(
            pill_after_add > pill_add_mid,
            "outer pill finishes its width expansion"
        );
        assert_eq!(
            h.session
                .view_nodes()
                .iter()
                .filter(|node| node.action.as_deref() == Some("backend.workspace.switch"))
                .count(),
            4,
            "new workspace cell appears in the repeated row"
        );

        let before_remove = capsule_bounds(&h)?;
        let pill_before_remove = pill_width(&h)?;
        move_capsule(
            &mut h,
            vec![
                serde_json::json!({"id":"one","index":1,"label":"1","occupied":true,"shown":1,"hinted":true,"app1":"apps","icon_mode":false}),
                serde_json::json!({"id":"two","index":2,"label":"2","active":true,"icon_mode":false}),
            ],
        )?;
        until_moving(&mut h, &|h: &Harness| {
            Ok(capsule_bounds(h)?.0 < before_remove.0 && pill_width(h)? < pill_before_remove)
        })?;
        let remove_mid = capsule_bounds(&h)?;
        let pill_remove_mid = pill_width(&h)?;
        assert!(
            remove_mid.0 < before_remove.0 && remove_mid.0 > before_remove.0 - 68.,
            "removing workspaces moves the active capsule smoothly to a remaining cell"
        );
        assert!(
            pill_remove_mid < pill_before_remove,
            "outer pill width must begin shrinking as workspaces are removed"
        );
        settle_harness_animations(&mut h)?;
        assert!(
            pill_width(&h)? < pill_remove_mid,
            "outer pill finishes its width contraction"
        );
        assert_eq!(
            h.session
                .view_nodes()
                .iter()
                .filter(|node| node.action.as_deref() == Some("backend.workspace.switch"))
                .count(),
            2,
            "removed workspace cell leaves the repeated row"
        );
    }
    Ok(())
}

#[test]
fn collection_switcher_badge_and_bounded_rename_menu_render() -> Result<()> {
    let groups = Value::list(vec![
        serde_json::json!({"id":"niri-collection:17","label":"Very long personal research and writing desk","name":"Very long personal research and writing desk","index":1,"output":"DP-1","active":true}),
        serde_json::json!({"id":"niri-collection:28","label":"2","index":2,"output":"DP-2","active":false}),
        serde_json::json!({"id":"niri-collection:39","label":"studio","name":"studio","index":3,"output":"DP-2","active":false}),
    ]);
    let capture = std::env::var_os("N0117_CAPTURE_DIR").map(PathBuf::from);
    let mut bar_models = super::initial_models()?;
    bar_models.insert("bar.collections".into(), groups.clone());
    bar_models.insert(
        "bar.collection.current".into(),
        Value::Text("niri-collection:17".into()),
    );
    bar_models.insert("bar.popouts".into(), Value::Bool(true));
    bar_models.insert("bar.workspace.enabled".into(), Value::Bool(false));
    bar_models.insert("widgets.preview".into(), Value::list(Vec::new()));
    bar_models.insert(
        "bead.workspaces".into(),
        Value::list(vec![serde_json::json!({
            "id":"niri-workspace:1","index":1,"label":"1","active":true,"icon_mode":false,"shown":3,"app1":"terminal","app2":"code","app3":"public"
        }), serde_json::json!({"id":"niri-workspace:2","index":2,"label":"2","occupied":true}),
            serde_json::json!({"id":"niri-workspace:3","index":3,"label":"3"})]),
    );
    let default_layout: serde_json::Value =
        serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    bar_models.insert("widgets.layout".into(), Value::list(vec![default_layout]));
    for scale in [1., 1.5] {
        for (name, current, single) in [
            ("long", "niri-collection:17", false),
            ("number", "niri-collection:28", false),
            ("single", "niri-collection:17", true),
        ] {
            let mut models = bar_models.clone();
            models.insert("bar.collection.current".into(), Value::Text(current.into()));
            if single {
                let Value::List(rows) = &groups else {
                    unreachable!()
                };
                // A short name, so the tooltip is centred on its square rather than clamped to the bar edge.
                let mut one = rows[..1].to_vec();
                one[0]["name"] = "1".into();
                one[0]["label"] = "1".into();
                models.insert("bar.collections".into(), Value::list(one));
            }
            let mut bar = Harness::load(
                &root(),
                Path::new("bar/main.luau"),
                &root().join("palette.json"),
                models,
                Config {
                    width: 1920,
                    height: 70,
                    scale,
                },
            )?;
            settle_harness_animations(&mut bar)?;
            let nodes = bar.session.view_nodes();
            let badge = nodes.iter().find(|node| {
                matches!(
                    node.action.as_deref(),
                    Some("collection.switcher.open" | "collection.fan")
                )
            });
            assert!(badge.is_some(), "stack segment visible at {scale}: {name}");
            // The one-stack frame is taken before its hover, which this test also looks at.
            let mut rest = None;
            if let Some(badge) = badge {
                let rect = bead::ui::rect(&badge.draw);
                assert!(matches!(
                    bar.session
                        .action_at(rect.x + rect.w / 2., rect.y + rect.h / 2.)
                        .map(|(_, action, _)| action),
                    Some(a) if a == "collection.switcher.open" || a == "collection.fan"
                ));
                // D2: the stack number replaces the chip; no icon, name or chevron in the pill.
                let texts: Vec<_> = bar
                    .scene()
                    .primitives
                    .iter()
                    .filter_map(|primitive| match primitive {
                        bead::render::Primitive::Text { text, .. } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect();
                assert!(
                    !texts.contains(&"layers") && !texts.contains(&"expand_more"),
                    "no chip at {scale}: {name}"
                );
                let bounds = |id: &str| -> Result<(f32, f32)> {
                    let layer = bar
                        .scene()
                        .layers
                        .iter()
                        .find(|layer| layer.id.ends_with(id))
                        .ok_or("stack layer missing")?;
                    bar.scene().primitives[layer.own.clone()]
                        .iter()
                        .find_map(|primitive| match primitive {
                            bead::render::Primitive::Rounded { rect, .. } => Some((rect.x, rect.w)),
                            _ => None,
                        })
                        .ok_or_else(|| "stack geometry missing".into())
                };
                let active_rect = bounds("active-capsule")?;
                // Spec 0253: a circle per stack, the current one lit, and the active workspace capsule after them.
                let lit: &[u8] = match name {
                    "single" => &[255],
                    "number" => &[0, 255, 0],
                    _ => &[255, 0, 0],
                };
                assert_eq!(
                    stack_lights(bar.scene()),
                    lit,
                    "the current stack's circle is lit at {scale}: {name}"
                );
                assert!(
                    active_rect.0 > rect.x + rect.w,
                    "the stack mark leads the active capsule: {scale}: {active_rect:?} after {rect:?}"
                );
                if single {
                    // The owner's case, one stack: hovering it shows no name tooltip (a dark pill-height circle over
                    // its square, owner 2026-11-20), on the first hover frame or after it settles.
                    let rect = bead::ui::rect(
                        &nodes
                            .iter()
                            .find(|node| node.action.as_deref() == Some("collection.switcher.open"))
                            .ok_or("desk badge missing")?
                            .draw,
                    );
                    rest = Some(bar.pose((0., 0.), 1.)?);
                    bar.script([Input::Pointer {
                        x: rect.x + rect.w / 2.,
                        y: rect.y + rect.h / 2.,
                    }])?;
                    let hover = bar.pose((0., 0.), 1.)?;
                    settle_harness_animations(&mut bar)?;
                    assert!(
                        !bar.scene()
                            .layers
                            .iter()
                            .any(|layer| layer.id.ends_with("collection-tooltip")),
                        "no stack tooltip over one stack at {scale}"
                    );
                    let golden =
                        root().join(format!("tests/goldens/desk-chip-single-hover-{scale}.png"));
                    if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
                        hover.save(&golden)?;
                    }
                    hover.compare(
                        &golden,
                        bead_test::Tolerance::default(),
                        &std::env::temp_dir().join(format!("nacre-desk-chip-single-hover-{scale}")),
                    )?;
                }
            }
            let frame = match rest {
                Some(frame) => frame,
                None => bar.pose((0., 0.), 1.)?,
            };
            let golden = root().join(format!("tests/goldens/desk-chip-{name}-{scale}.png"));
            if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
                frame.save(&golden)?;
            }
            frame.compare(
                &golden,
                bead_test::Tolerance::default(),
                &std::env::temp_dir().join(format!("nacre-desk-chip-{name}-{scale}")),
            )?;
            if let Some(dir) = &capture {
                std::fs::create_dir_all(dir)?;
                frame.save(&dir.join(format!("collections-bar-{name}-{scale}.png")))?;
            }
            if name == "long" {
                let nodes = bar.session.view_nodes();
                let badge = nodes
                    .iter()
                    .find(|node| {
                        matches!(
                            node.action.as_deref(),
                            Some("collection.switcher.open" | "collection.fan")
                        )
                    })
                    .ok_or("desk badge missing")?;
                let rect = bead::ui::rect(&badge.draw);
                bar.script([Input::Pointer {
                    x: rect.x + rect.w / 2.,
                    y: rect.y + rect.h / 2.,
                }])?;
                let full_name = "Very long personal research and writing desk";
                // Several stacks fan out on hover, so no name tooltip flashes first.
                assert!(
                    !bar.scene()
                        .primitives
                        .iter()
                        .any(|primitive| matches!(primitive,
                            bead::render::Primitive::Text { text, .. } if text == full_name
                        )),
                    "hover shows no tooltip over several stacks at {scale}"
                );
                assert!(
                    matches!(
                        bar.session
                            .action_at(rect.x + rect.w / 2., rect.y + rect.h / 2.)
                            .map(|(_, action, _)| action),
                        Some(a) if a == "collection.switcher.open" || a == "collection.fan"
                    ),
                    "hover tooltip must preserve menu click"
                );
            }
        }
    }

    let mut menu_models = BTreeMap::from([
        ("bar.collections".into(), groups.clone()),
        (
            "bar.collection.current".into(),
            Value::Text("niri-collection:17".into()),
        ),
        ("bar.collection.height".into(), Value::Number(140.into())),
        (
            "bar.collection.wallpapers.enabled".into(),
            Value::Bool(false),
        ),
        ("collection.operation".into(), Value::Text("rename".into())),
        (
            "collection.target".into(),
            Value::Text("niri-collection:17".into()),
        ),
        (
            "collection.draft".into(),
            Value::Text("Very long personal research and writing desk".into()),
        ),
        ("collection.scroll".into(), Value::Number(100.into())),
        ("panel.open".into(), Value::Bool(true)),
        ("view.edge".into(), Value::Text("top".into())),
    ]);
    let mut initial = super::initial_models()?;
    initial.append(&mut menu_models);
    let mut menu = Harness::load(
        &root(),
        Path::new("popouts/collections.luau"),
        &root().join("palette.json"),
        initial,
        Config {
            width: 360,
            height: 250,
            scale: 1.,
        },
    )?;
    settle_harness_animations(&mut menu)?;
    let menu_frame = menu.pose((0., 0.), 1.)?;
    if let Some(dir) = &capture {
        menu_frame.save(&dir.join("collections-rename-popout.png"))?;
    }
    let text: Vec<_> = menu
        .scene()
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            bead::render::Primitive::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        text.iter().any(|text| text.contains("Save"))
            && text.iter().any(|text| text.contains("Cancel")),
        "rename editor actions must render localized labels: {text:?}"
    );
    assert!(menu.scene().primitives.iter().any(|primitive| matches!(primitive,
        bead::render::Primitive::Text { text, .. } if text.contains("Very long personal research")
    )), "the selected long collection label must be present in the bounded popout");

    let Value::List(group_rows) = &groups else {
        unreachable!()
    };
    let mut create_models = BTreeMap::from([
        (
            "bar.collections".into(),
            Value::list(group_rows.iter().take(2).cloned().collect()),
        ),
        (
            "bar.collection.current".into(),
            Value::Text("niri-collection:17".into()),
        ),
        ("bar.collection.height".into(), Value::Number(210.into())),
        (
            "bar.collection.wallpapers.enabled".into(),
            Value::Bool(false),
        ),
        ("collection.scroll".into(), Value::Number(0.into())),
        ("collection.operation".into(), Value::Text(String::new())),
        ("panel.open".into(), Value::Bool(true)),
        ("view.edge".into(), Value::Text("top".into())),
    ]);
    let mut initial = super::initial_models()?;
    initial.append(&mut create_models);
    let mut create = Harness::load(
        &root(),
        Path::new("popouts/collections.luau"),
        &root().join("palette.json"),
        initial,
        Config {
            width: 360,
            height: 320,
            scale: 1.,
        },
    )?;
    settle_harness_animations(&mut create)?;
    let create_frame = create.pose((0., 0.), 1.)?;
    if let Some(dir) = &capture {
        create_frame.save(&dir.join("collections-create-popout.png"))?;
    }
    assert!(
        create
            .scene()
            .primitives
            .iter()
            .any(|primitive| matches!(primitive,
                bead::render::Primitive::Text { text, .. } if text.contains("Create desk")
            )),
        "create action must render localized label"
    );
    let create_button = create
        .session
        .view_nodes()
        .iter()
        .find(|node| node.id.ends_with("create"))
        .expect("create desk button");
    assert_eq!(
        create_button.action.as_deref(),
        Some("collection.begin-create")
    );
    let create_bounds = bead::ui::rect(&create_button.draw);
    assert!(
        create_bounds.x >= 0.
            && create_bounds.y >= 0.
            && create_bounds.x + create_bounds.w <= 360.
            && create_bounds.y + create_bounds.h <= 320.,
        "create button is outside the small popout: {create_bounds:?}"
    );
    let nodes = menu.session.view_nodes();
    let input = nodes
        .iter()
        .find(|node| node.id.ends_with("group-name"))
        .expect("rename input node");
    assert_eq!(
        input.action.as_deref(),
        Some("collection.commit"),
        "rename input semantic action"
    );
    for suffix in ["group-name", "save-name", "cancel-name"] {
        let node = nodes
            .iter()
            .find(|node| node.id.ends_with(suffix))
            .expect("visible editor control");
        let rect = bead::ui::rect(&node.draw);
        assert!(
            rect.x >= 0. && rect.y >= 0. && rect.x + rect.w <= 360. && rect.y + rect.h <= 250.,
            "{suffix} falls outside the popout viewport: {rect:?}"
        );
    }
    Ok(())
}

#[test]
fn desk_panel_name_required_rows_hold_their_labels() -> Result<()> {
    // The owner's panel: one unnamed desk, so its row, Rename with the name hint, and Create desk.
    for scale in [1., 1.5] {
        let mut models = super::initial_models()?;
        models.insert(
            "bar.collections".into(),
            Value::list(vec![
                serde_json::json!({"id":"niri-collection:17","label":"1","index":1,"output":"DP-1","active":true}),
            ]),
        );
        for (key, value) in [
            (
                "bar.collection.current",
                Value::Text("niri-collection:17".into()),
            ),
            ("bar.collection.height", Value::Number(260.into())),
            ("bar.collection.wallpapers.enabled", Value::Bool(false)),
            ("collection.scroll", Value::Number(0.into())),
            ("collection.operation", Value::Text(String::new())),
            ("panel.open", Value::Bool(true)),
            ("view.edge", Value::Text("top".into())),
        ] {
            models.insert(key.into(), value);
        }
        let mut panel = Harness::load(
            &root(),
            Path::new("popouts/collections.luau"),
            &root().join("palette.json"),
            models,
            Config {
                width: 360,
                height: 300,
                scale,
            },
        )?;
        settle_harness_animations(&mut panel)?;
        let frame = panel.pose((0., 0.), 1.)?;
        let golden = root().join(format!(
            "tests/goldens/desk-panel-name-required-{scale}.png"
        ));
        if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
            frame.save(&golden)?;
        }
        frame.compare(
            &golden,
            bead_test::Tolerance::default(),
            &std::env::temp_dir().join(format!("nacre-desk-panel-name-required-{scale}")),
        )?;
        let nodes = panel.session.view_nodes();
        let rect_of = |suffix: &str| -> Result<bead::render::Rect> {
            let node = nodes
                .iter()
                .find(|node| node.id.ends_with(suffix))
                .ok_or("desk panel control missing")?;
            Ok(bead::ui::rect(&node.draw))
        };
        let layer = panel
            .scene()
            .layers
            .iter()
            .find(|layer| layer.id.ends_with("collection-switcher"))
            .ok_or("desk panel layer missing")?;
        let panel_rect = panel.scene().primitives[layer.own.clone()]
            .iter()
            .find_map(|primitive| match primitive {
                bead::render::Primitive::Rounded { rect, .. } => Some(*rect),
                _ => None,
            })
            .ok_or("desk panel surface missing")?;
        // No label's text box is shorter than its line (it would clip) or leaves its row, and no row leaves the
        // panel's 12 px padded content box.
        for suffix in ["rename-niri-collection:17", "create"] {
            let row = rect_of(suffix)?;
            assert!(
                row.y + row.h <= panel_rect.y + panel_rect.h - 12. + 0.5,
                "{suffix} leaves the panel at {scale}: {row:?} in {panel_rect:?}"
            );
            let texts: Vec<_> = panel
                .scene()
                .primitives
                .iter()
                .filter_map(|primitive| match primitive {
                    bead::render::Primitive::Text { rect, size, .. }
                        if rect.y >= row.y - 0.5 && rect.y < row.y + row.h =>
                    {
                        Some((*rect, *size))
                    }
                    _ => None,
                })
                .collect();
            assert!(!texts.is_empty(), "{suffix} has a label at {scale}");
            for (text, size) in texts {
                assert!(
                    text.y + text.h <= row.y + row.h + 0.5 && text.h >= size * 1.2,
                    "{suffix} label clipped at {scale}: {text:?} (font {size}) in {row:?}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn desk_panel_named_and_editing_states_render() -> Result<()> {
    for scale in [1., 1.5] {
        for (name, operation) in [("three", ""), ("editing", "rename")] {
            let mut models = super::initial_models()?;
            models.insert(
                "bar.collections".into(),
                Value::list(vec![
                    serde_json::json!({"id":"niri-collection:1","label":"Personal","name":"Personal","index":1,"active":true}),
                    serde_json::json!({"id":"niri-collection:2","label":"Research","name":"Research","index":2,"active":false}),
                    serde_json::json!({"id":"niri-collection:3","label":"3","index":3,"active":false}),
                ]),
            );
            for (key, value) in [
                (
                    "bar.collection.current",
                    Value::Text("niri-collection:1".into()),
                ),
                ("bar.collection.height", Value::Number(260.into())),
                ("bar.collection.wallpapers.enabled", Value::Bool(true)),
                ("collection.scroll", Value::Number(0.into())),
                ("collection.operation", Value::Text(operation.into())),
                ("collection.draft", Value::Text("Personal".into())),
                ("panel.open", Value::Bool(true)),
                ("view.edge", Value::Text("top".into())),
            ] {
                models.insert(key.into(), value);
            }
            let mut panel = Harness::load(
                &root(),
                Path::new("popouts/collections.luau"),
                &root().join("palette.json"),
                models,
                Config {
                    width: 360,
                    height: 420,
                    scale,
                },
            )?;
            settle_harness_animations(&mut panel)?;
            let frame = panel.pose((0., 0.), 1.)?;
            let golden = root().join(format!("tests/goldens/desk-panel-{name}-{scale}.png"));
            if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
                frame.save(&golden)?;
            }
            frame.compare(
                &golden,
                bead_test::Tolerance::default(),
                &std::env::temp_dir().join(format!("nacre-desk-panel-{name}-{scale}")),
            )?;
        }
    }
    Ok(())
}

#[test]
fn status_pill_click_routes_switch_escape_and_reopen() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::sync::{Arc, Mutex};
    let mut values = super::initial_models()?;
    values.insert("bar.popouts".into(), Value::Bool(true));
    let h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 70,
            scale: 1.5,
        },
    )?;
    let target = |label: &str| -> Result<(f32, f32)> {
        let node = h
            .session
            .view_nodes()
            .iter()
            .find(|node| node.label == label)
            .ok_or("status target missing")?;
        let rect = bead::ui::rect(&node.draw);
        Ok((rect.x + rect.w / 2., rect.y + rect.h / 2.))
    };
    let network = target("Open network status")?;
    let bluetooth = target("Open Bluetooth status")?;
    let power = target("Open session menu")?;
    let network_id = h
        .session
        .view_nodes()
        .iter()
        .find(|node| node.label == "Open network status")
        .map(|node| node.id.clone())
        .ok_or("network target missing")?;
    let host = crate::desktop::start_services();
    let mut runtime = crate::reload::Runtime::new(h.session)
        .with_shared_desktop(host.clone(), true)?
        .with_popout_trigger()?;
    let events = Arc::new(Mutex::new(Vec::new()));
    runtime.services(routed(&events));
    events.lock().unwrap().clear();

    runtime.stage(UiEvent::Click {
        x: network.0,
        y: network.1,
    })?;
    runtime.commit();
    {
        let events = events.lock().unwrap();
        assert!(
            events.is_empty(),
            "the draggable click waits for release: {events:?}"
        );
    }
    runtime.stage(UiEvent::Release)?;
    runtime.commit();
    // Owner 2026-12-14: each status click opens that section of the control centre (the second
    // click on the section on screen closes it, judged in the panel: 0280).
    let opens = |page: &str| {
        let events = events.lock().unwrap();
        assert!(
            matches!(events.as_slice(),
                [UiEvent::CompanionSelect { view, toggle:false, center:None, .. }, UiEvent::CompanionView { view: target, event }]
                    if view == "control" && target == "control" && matches!(&**event,
                        UiEvent::CompanionModel(model) if model.get("cc.detail") == Some(&Value::Text(page.into())))),
            "{page}: {events:?}"
        );
    };
    opens("network");
    events.lock().unwrap().clear();
    runtime.stage(UiEvent::Click {
        x: bluetooth.0,
        y: bluetooth.1,
    })?;
    runtime.commit();
    {
        let events = events.lock().unwrap();
        assert!(
            events.is_empty(),
            "the draggable click waits for release: {events:?}"
        );
    }
    runtime.stage(UiEvent::Release)?;
    runtime.commit();
    opens("bluetooth");
    events.lock().unwrap().clear();
    runtime.stage(UiEvent::Click {
        x: network.0,
        y: network.1,
    })?;
    runtime.commit();
    runtime.stage(UiEvent::Release)?;
    runtime.commit();
    opens("network");
    // The power button opens the Session page of the same panel.
    events.lock().unwrap().clear();
    runtime.stage(UiEvent::Click {
        x: power.0,
        y: power.1,
    })?;
    runtime.commit();
    runtime.stage(UiEvent::Release)?;
    runtime.commit();
    {
        let events = events.lock().unwrap();
        assert!(
            events.iter().any(|event| matches!(event,
                UiEvent::CompanionView { view, event } if view == "control" && matches!(&**event,
                    UiEvent::CompanionModel(model) if model.get("cc.detail") == Some(&Value::Text("session".into()))))),
            "session: {events:?}"
        );
    }
    // Keyboard Enter on a focused status icon does what a click does (lead 2026-12-23).
    events.lock().unwrap().clear();
    if let Some(scene) = runtime.session.focus_id(&network_id)? {
        runtime.session.commit(scene);
    }
    runtime.stage(UiEvent::Command {
        command: "enter".into(),
        shift: false,
    })?;
    runtime.commit();
    opens("network");
    host.stop();
    Ok(())
}

/// Owner 2026-12-22: hover previews stay ("Open dropdowns on: Hover" in the Widgets app). A dwell on a
/// status icon or the clock opens its peek under it; a click, also while the peek shows, opens the
/// control centre on that section, which drops the peek; while the centre is open no peek opens over it.
#[test]
fn hover_mode_peeks_and_a_click_opens_the_control_centre_without_the_peek() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::sync::{Arc, Mutex};
    let mut document: serde_json::Value =
        serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    document["dropdown_trigger"] = "hover".into();
    let mut values = super::initial_models()?;
    values.insert("bar.popouts".into(), Value::Bool(true));
    values.insert("widgets.layout".into(), Value::list(vec![document]));
    let h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 70,
            scale: 1.5,
        },
    )?;
    let target = |label: &str| -> Result<(f32, f32)> {
        let node = h
            .session
            .view_nodes()
            .iter()
            .find(|node| node.label == label)
            .ok_or("status target missing")?;
        let rect = bead::ui::rect(&node.draw);
        Ok((rect.x + rect.w / 2., rect.y + rect.h / 2.))
    };
    let network = target("Open network status")?;
    let bluetooth = target("Open Bluetooth status")?;
    let clock = target("Open calendar")?;
    let power = target("Open session menu")?;
    let host = crate::desktop::start_services();
    let mut runtime = crate::reload::Runtime::new(h.session)
        .with_shared_desktop(host.clone(), true)?
        .with_popout_trigger()?;
    let events = Arc::new(Mutex::new(Vec::new()));
    runtime.services(routed(&events));
    // Stage `event`, then run the status pill's dwell and exit timers (they wake the runtime from a thread) until
    // the step's routes and peek state arrive (2 s cap); a step that expects nothing waits out a dwell and an
    // exit (600 ms). Timers still due from the step before run first instead of being dropped.
    let step = |runtime: &mut crate::reload::Runtime,
                event: UiEvent,
                want: &(Vec<String>, bool)|
     -> Result<(Vec<String>, bool)> {
        let stale: Vec<_> = events.lock().unwrap().drain(..).collect();
        for event in stale {
            if matches!(event, UiEvent::Timer { .. }) {
                runtime.stage(event)?;
                runtime.commit();
            }
        }
        runtime.stage(event)?;
        runtime.commit();
        let start = std::time::Instant::now();
        let mut routes = Vec::new();
        loop {
            let drained: Vec<_> = events.lock().unwrap().drain(..).collect();
            for event in drained {
                match event {
                    UiEvent::Timer { .. } => {
                        runtime.stage(event)?;
                        runtime.commit();
                    }
                    UiEvent::CompanionSelect { view, .. } => routes.push(format!("select {view}")),
                    UiEvent::CompanionView { view, event } => {
                        if let UiEvent::CompanionModel(model) = *event {
                            routes.push(format!("{view} {:?}", model.get("cc.detail")));
                        }
                    }
                    UiEvent::CompanionVisibility(open) => routes.push(format!("visible {open}")),
                    _ => {}
                }
            }
            routes.sort();
            let got = (
                routes.clone(),
                runtime.session.stores.get("status.peek.visible") == Some(&Value::Bool(true)),
            );
            let elapsed = start.elapsed();
            if elapsed >= std::time::Duration::from_secs(2)
                || if want.0.is_empty() {
                    elapsed >= std::time::Duration::from_millis(600)
                } else {
                    got == *want
                }
            {
                return Ok(got);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    enum Act {
        Hover((f32, f32)),
        Click((f32, f32)),
        Panel(bool),
    }
    // The clock peeks through the calendar's no-focus form (a focused popout takes the keyboard and
    // catches the next click outside it), and the power button through the session menu's. Routes are sorted.
    let route = |view: &str| (vec![format!("select {view}")], true);
    let hidden = || (vec!["visible false".to_owned()], false);
    let none = || (Vec::new(), false);
    let centre = |page: &str| {
        let routes = vec![
            format!("control Some(Text({page:?}))"),
            "select control".to_owned(),
        ];
        (routes, true)
    };
    let away = (960., 66.);
    let script = [
        ("dwell network", Act::Hover(network), route("peek-network")),
        ("click network", Act::Click(network), centre("network")),
        ("centre opened", Act::Panel(true), hidden()),
        ("dwell bluetooth", Act::Hover(bluetooth), none()),
        ("centre closed", Act::Panel(false), none()),
        ("away", Act::Hover(away), none()),
        (
            "dwell bluetooth again",
            Act::Hover(bluetooth),
            route("peek-bluetooth"),
        ),
        ("leave", Act::Hover(away), hidden()),
        ("dwell clock", Act::Hover(clock), route("peek-calendar")),
        ("click clock", Act::Click(clock), centre("calendar")),
        ("centre opened again", Act::Panel(true), hidden()),
        ("centre closed again", Act::Panel(false), none()),
        ("away again", Act::Hover(away), none()),
        ("dwell power", Act::Hover(power), route("peek-session")),
        ("leave power", Act::Hover(away), hidden()),
    ];
    let (mut got, mut want) = (Vec::new(), Vec::new());
    for (name, act, expected) in script {
        let event = match act {
            Act::Hover((x, y)) => UiEvent::Hover { x, y },
            Act::Click((x, y)) => {
                runtime.stage(UiEvent::Click { x, y })?;
                runtime.commit();
                UiEvent::Release
            }
            Act::Panel(true) => UiEvent::PanelOpened {
                view: "control".into(),
            },
            Act::Panel(false) => UiEvent::PanelClosed {
                view: "control".into(),
            },
        };
        got.push((name, step(&mut runtime, event, &expected)?));
        want.push((name, expected));
    }
    host.stop();
    assert_eq!(got, want, "hover mode routes (step, routes, peek shows)");
    Ok(())
}

/// Lead 2026-12-23: the old status dropdowns' IPC routes open the control centre on the section, as a click does.
#[test]
fn status_ipc_routes_open_the_control_centre_section() -> Result<()> {
    use bead::wayland::{CommandContext, Remote, SceneSource, UiEvent};
    use std::sync::{Arc, Mutex};
    let mut values = super::initial_models()?;
    values.insert("bar.popouts".into(), Value::Bool(true));
    let h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 70,
            scale: 1.5,
        },
    )?;
    let host = crate::desktop::start_services();
    let mut runtime = crate::reload::Runtime::new(h.session)
        .with_shared_desktop(host.clone(), true)?
        .with_popout_trigger()?;
    let events = Arc::new(Mutex::new(Vec::new()));
    runtime.services(routed(&events));
    for (target, method, args, page) in [
        ("nacre", "popout", &["network", "1512.5"][..], "network"),
        ("nacre", "popout", &["bluetooth", "1512.5"], "bluetooth"),
        ("nacre", "popout", &["battery", "1512.5"], "battery"),
        ("nacre", "popout", &["sound", "1512.5"], "audio"),
        ("drawers", "toggle", &["sound"], "audio"),
        ("nacre", "controls", &["updates"], "updates"),
        // An old raw bind names a view that left the catalog (coordinator 2026-12-23).
        ("bead.panel", "open", &["network"], "network"),
        ("bead.panel", "toggle", &["sound"], "audio"),
        ("bead.panel", "open", &["updates"], "updates"),
    ] {
        events.lock().unwrap().clear();
        let strings: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let call = crate::commands::map_views(crate::commands::from_strings(
            target.into(),
            method.into(),
            &strings,
        )?)
        .ok()
        .ok_or("route refused")?;
        let (reply, received) = std::sync::mpsc::sync_channel(1);
        runtime.stage(UiEvent::Remote(Arc::new(Remote {
            call,
            reply,
            context: CommandContext {
                panel_open: false,
                panel_configured: true,
                panel_view: None,
                hidden: false,
            },
        })))?;
        let response = received.recv_timeout(std::time::Duration::from_secs(1))?;
        assert!(
            response.error.is_none(),
            "{target} {method} {args:?}: {response:?}"
        );
        let events = events.lock().unwrap();
        assert!(
            matches!(events.as_slice(),
                [UiEvent::CompanionSelect { view, .. }, UiEvent::CompanionView { view: shown, event }]
                    if view == "control" && shown == "control" && matches!(&**event,
                        UiEvent::CompanionModel(model) if model.get("cc.detail") == Some(&Value::Text(page.into())))),
            "{target} {method} {args:?}: {events:?}"
        );
    }
    host.stop();
    Ok(())
}

/// DASHPERF: `nacre tab N` changes an open dashboard's page in place, docked or a window, as its tab strip does. It
/// opened another view before, and Bead builds a new runtime for each. A closed dashboard opens on the page.
#[test]
fn dashboard_tab_ipc_switches_an_open_dashboard_in_place() -> Result<()> {
    use bead::wayland::{CommandContext, Remote, SceneSource, UiEvent};
    use std::sync::{Arc, Mutex};
    let mut values = super::initial_models()?;
    values.insert("bar.popouts".into(), Value::Bool(true));
    let h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 70,
            scale: 1.5,
        },
    )?;
    let mut runtime = crate::reload::Runtime::new(h.session).with_popout_trigger()?;
    let events = Arc::new(Mutex::new(Vec::new()));
    runtime.services(routed(&events));
    let tab = |runtime: &mut crate::reload::Runtime, index: &str| -> Result<Vec<UiEvent>> {
        events.lock().unwrap().clear();
        let call = crate::commands::from_strings("nacre".into(), "tab".into(), &[index.into()])?;
        let call = crate::commands::map_views(call)
            .ok()
            .ok_or("route refused")?;
        let (reply, received) = std::sync::mpsc::sync_channel(1);
        runtime.stage(UiEvent::Remote(Arc::new(Remote {
            call,
            reply,
            context: CommandContext {
                panel_open: false,
                panel_configured: true,
                panel_view: None,
                hidden: false,
            },
        })))?;
        let response = received.recv_timeout(std::time::Duration::from_secs(1))?;
        assert!(response.error.is_none(), "tab {index}: {response:?}");
        Ok(std::mem::take(&mut *events.lock().unwrap()))
    };
    let opened = tab(&mut runtime, "2")?;
    assert!(
        matches!(opened.as_slice(),
            [UiEvent::ShellHidden(Some(false)), UiEvent::CompanionSelect { view, toggle: false, .. }]
                if view == "dashboard-media"),
        "closed: {opened:?}"
    );
    runtime.stage(UiEvent::PanelOpened {
        view: "dashboard-today".into(),
    })?;
    for (form, index, page) in [
        ("docked", "2", "media"),
        ("docked", "0", "today"),
        ("window", "3", "system"),
    ] {
        if form == "window" {
            runtime.stage(UiEvent::PanelForm {
                view: "dashboard-today".into(),
                window: true,
                switched: false,
            })?;
        }
        let switched = tab(&mut runtime, index)?;
        assert!(
            matches!(switched.as_slice(), [UiEvent::CompanionView { view, event }]
                if view == "dashboard-today" && matches!(&**event,
                    UiEvent::CompanionAction { name, argument }
                        if name == "dashboard.select" && *argument == Value::Text(page.into()))),
            "{form} tab {index}: {switched:?}"
        );
    }
    // Focus, AI usage, Screenshots and Brain have no view of their own: Bead cannot follow the open dashboard onto
    // them (PANEL_NAVIGATION_ERROR). Their `nacre tab` names their view, as before, and the dashboard hears nothing.
    for (index, page) in [
        ("4", "focus"),
        ("9", "ai-usage"),
        ("10", "screenshots"),
        ("11", "brain"),
    ] {
        let call = crate::commands::from_strings("nacre".into(), "tab".into(), &[index.into()])?;
        let call = crate::commands::map_views(call)
            .ok()
            .ok_or("route refused")?;
        // Bead serves `bead.panel open` itself; only a kept `nacre tab` reaches this runtime.
        let heard = if call.target == "nacre" {
            tab(&mut runtime, index)?
        } else {
            Vec::new()
        };
        assert!(
            !heard
                .iter()
                .any(|event| matches!(event, UiEvent::CompanionView { .. })),
            "tab {index}: {heard:?}"
        );
        assert_eq!(
            (call.target.as_str(), call.method.as_str()),
            ("bead.panel", "open")
        );
        assert_eq!(call.args, [serde_json::json!(format!("dashboard-{page}"))]);
    }
    Ok(())
}

#[test]
fn legacy_state_distinguishes_named_views_on_one_host() -> Result<()> {
    use bead::wayland::{CommandContext, Remote, SceneSource, UiEvent};
    let h = calendar(2024, 2, 1, 1.)?;
    let mut runtime = crate::reload::Runtime::new(h.session)
        .with_launcher_trigger(Default::default())?
        .with_popout_trigger()?;
    for (view, open, launcher, edge) in [
        ("calendar", true, false, "calendar"),
        ("sound", true, false, "sound"),
        ("launcher", true, true, ""),
        ("network", true, false, "network"),
        ("bluetooth", true, false, "bluetooth"),
        ("battery", true, false, "battery"),
        ("calendar", false, false, ""),
        ("dashboard-today", true, false, ""),
        ("dashboard-weather", true, false, ""),
        ("dashboard-media", true, false, ""),
        ("dashboard-system", true, false, ""),
        ("dashboard-media", false, false, ""),
    ] {
        let (reply, received) = std::sync::mpsc::sync_channel(1);
        runtime.stage(UiEvent::Remote(std::sync::Arc::new(Remote {
            call: bead::services::ipc::Call {
                version: 1,
                id: 1,
                target: "nacre".into(),
                method: "state".into(),
                args: vec![],
                output: None,
            },
            reply,
            context: CommandContext {
                panel_open: open,
                panel_configured: true,
                panel_view: Some(view.into()),
                hidden: false,
            },
        })))?;
        let response = received.recv_timeout(std::time::Duration::from_secs(1))?;
        assert!(response.error.is_none());
        let state: serde_json::Value = serde_json::from_str(
            response
                .result
                .as_ref()
                .and_then(serde_json::Value::as_str)
                .ok_or("legacy state should be JSON text")?,
        )?;
        let page = crate::dashboard::Page::from_view(view);
        assert_eq!(state["dashboard"], open && page.is_some());
        assert_eq!(state["tab"], page.map(|p| p.tab()).unwrap_or(0));
        assert_eq!(state["launcher"], launcher);
        assert_eq!(state["edgeMenu"], edge);
        assert_eq!(state["bead"]["panelOpen"], open);
        assert_eq!(
            state["bead"]["available"],
            serde_json::json!([
                "bar",
                "launcher",
                "sound-output",
                "calendar",
                "network-status",
                "bluetooth-status",
                "battery-status",
                "dashboard"
            ])
        );
    }
    Ok(())
}

#[test]
fn bar_logo_and_super_space_apply_the_same_home_favorites_request() -> Result<()> {
    use bead::wayland::{CommandContext, Remote, SceneSource, UiEvent};
    use std::sync::{Arc, Mutex};
    let mut values = super::initial_models()?;
    values.insert("bar.launcher".into(), Value::Bool(true));
    let h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.,
        },
    )?;
    let logo = h
        .session
        .view_nodes()
        .iter()
        .find(|node| node.action.as_deref() == Some("launcher.open"))
        .expect("bar logo launcher action");
    let action = logo.action.clone().unwrap();
    let argument = logo.action_arg.clone().unwrap();
    assert_eq!(argument, Value::Text(String::new()));
    let memory = crate::launcher::Memory::default();
    let mut runtime =
        crate::reload::Runtime::new(h.session).with_launcher_trigger(memory.clone())?;
    runtime.isolate_state(&std::env::temp_dir().join(format!("n0219-logo-{}", std::process::id())));
    let events = Arc::new(Mutex::new(Vec::new()));
    runtime.services(routed(&events));
    events.lock().unwrap().clear();
    memory
        .lock()
        .unwrap()
        .insert("launcher.engine_route".into(), Value::Text("apps".into()));
    runtime.stage(UiEvent::Action {
        name: action,
        argument,
    })?;
    let logo_state = memory.lock().unwrap().clone();
    assert_eq!(
        logo_state["launcher.engine_route"],
        Value::Text("home".into())
    );
    assert_eq!(logo_state["launcher.mode"], Value::Text("apps".into()));
    assert_eq!(
        logo_state["launcher.search.text"],
        Value::Text(String::new())
    );
    assert!(
        matches!(events.lock().unwrap().as_slice(), [UiEvent::ShellHidden(Some(false)), UiEvent::CompanionModel(model), UiEvent::CompanionVisibility(true)] if model == &logo_state)
    );
    events.lock().unwrap().clear();
    let (reply, received) = std::sync::mpsc::sync_channel(1);
    runtime.stage(UiEvent::Remote(Arc::new(Remote {
        call: crate::commands::from_strings("nacre".into(), "launcher".into(), &[String::new()])?,
        reply,
        context: CommandContext {
            panel_open: false,
            panel_configured: true,
            panel_view: None,
            hidden: false,
        },
    })))?;
    assert!(
        received
            .recv_timeout(std::time::Duration::from_secs(1))?
            .error
            .is_none()
    );
    assert_eq!(*memory.lock().unwrap(), logo_state);
    assert!(
        matches!(events.lock().unwrap().as_slice(), [UiEvent::ShellHidden(Some(false)), UiEvent::CompanionModel(model), UiEvent::CompanionVisibility(true)] if model == &logo_state)
    );
    Ok(())
}

#[test]
fn owner_key_routes_open_the_launcher_with_routes_and_toggle_like_qml() -> Result<()> {
    use bead::wayland::{CommandContext, Remote, SceneSource, UiEvent};
    use std::sync::{Arc, Mutex};
    let h = calendar(2024, 2, 1, 1.)?;
    let memory = crate::launcher::Memory::default();
    let mut runtime = crate::reload::Runtime::new(h.session)
        .with_launcher_trigger(memory.clone())?
        .with_popout_trigger()?;
    let events = Arc::new(Mutex::new(Vec::new()));
    runtime.services(routed(&events));
    events.lock().unwrap().clear();
    let mut send = |target: &str,
                    method: &str,
                    args: &[&str],
                    open: bool|
     -> Result<bead::services::ipc::Reply> {
        let (reply, received) = std::sync::mpsc::sync_channel(1);
        runtime.stage(UiEvent::Remote(std::sync::Arc::new(Remote {
            call: crate::commands::from_strings(
                target.into(),
                method.into(),
                &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            )?,
            reply,
            context: CommandContext {
                panel_open: open,
                panel_configured: true,
                panel_view: Some("launcher".into()),
                hidden: false,
            },
        })))?;
        Ok(received.recv_timeout(std::time::Duration::from_secs(1))?)
    };
    let route =
        |memory: &crate::launcher::Memory| memory.lock().unwrap()["launcher.engine_route"].clone();
    // Super+X: menu route, never a toggle.
    for open in [false, true] {
        events.lock().unwrap().clear();
        assert!(send("nacre", "menu", &["power", ""], open)?.error.is_none());
        assert!(matches!(
            events.lock().unwrap().as_slice(),
            [
                UiEvent::ShellHidden(Some(false)),
                model,
                UiEvent::CompanionVisibility(true)
            ] if launcher_model(model)
        ));
        assert_eq!(route(&memory), Value::Text("power".into()));
    }
    // Extras now leave the launcher family in the command map before Runtime admission.
    for (mode, view) in [
        ("overview", "overview"),
        ("palette", "palette"),
        ("keys", "keybindings"),
    ] {
        let mapped = crate::commands::map_views(crate::commands::from_strings(
            "nacre".into(),
            "mode".into(),
            &[mode.into()],
        )?)
        .unwrap();
        assert_eq!(mapped.target, "bead.panel");
        assert_eq!(mapped.method, "toggle");
        assert_eq!(mapped.args, vec![serde_json::json!(view)]);
        assert_eq!(route(&memory), Value::Text("power".into()));
    }
    // Super+Space twice: the second identical press closes the open launcher.
    events.lock().unwrap().clear();
    assert!(send("nacre", "launcher", &[""], false)?.error.is_none());
    assert!(send("nacre", "launcher", &[""], true)?.error.is_none());
    assert!(matches!(
        events.lock().unwrap().as_slice(),
        [
            UiEvent::ShellHidden(Some(false)),
            model,
            UiEvent::CompanionVisibility(true),
            UiEvent::CompanionVisibility(false)
        ] if launcher_model(model)
    ));
    // Super+V is the clipboard route and a different request replaces the launcher.
    events.lock().unwrap().clear();
    assert!(send("nacre", "clipboard", &[], true)?.error.is_none());
    assert_eq!(route(&memory), Value::Text("actions.clipboard".into()));
    assert!(matches!(
        events.lock().unwrap().as_slice(),
        [
            UiEvent::ShellHidden(Some(false)),
            model,
            UiEvent::CompanionVisibility(true)
        ] if launcher_model(model)
    ));
    // Refused or unpublished routes fail explicitly and leave the launcher alone.
    events.lock().unwrap().clear();
    for (target, method, args) in [
        ("nacre", "mode", &["legacy"][..]),
        ("nacre", "left", &[][..]),
        ("keyboardLight", "step", &["up"][..]),
        ("brightness", "step", &["up"][..]),
    ] {
        let reply = send(target, method, args, false)?;
        assert_eq!(
            reply.error.as_ref().map(|e| e.code.as_str()),
            Some("unavailable")
        );
    }
    assert!(events.lock().unwrap().is_empty());
    Ok(())
}

/// A wallpaper-driven palette reaches panel executors too: `bead-wayland` stages
/// the same `WallpaperPalette` event into an open or newly opened panel.
#[test]
fn live_palette_overlay_recolors_panel_views_without_reload_or_file_write() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    const SURFACE: [u8; 4] = [1, 2, 3, 255];
    let palette_file = root().join("palette.json");
    let before = std::fs::read(&palette_file)?;
    let entries = [
        ("popouts/main.luau", BTreeMap::new()),
        ("session/main.luau", BTreeMap::new()),
    ];
    for (entry, fixture) in entries {
        let h = Harness::load(
            &root(),
            Path::new(entry),
            &palette_file,
            fixture,
            Config {
                width: 380,
                height: 380,
                scale: 1.,
            },
        )?;
        let fills = |scene: &bead::render::Scene| {
            scene.primitives.iter().any(
                |p| matches!(p, bead::render::Primitive::Rounded { fill, .. } if *fill == SURFACE),
            )
        };
        assert!(!fills(h.scene()), "{entry} starts with the file palette");
        let mut runtime = crate::reload::Runtime::new(h.session);
        let scene = runtime
            .stage(UiEvent::WallpaperPalette(BTreeMap::from([(
                "surface".to_string(),
                SURFACE,
            )])))?
            .ok_or("palette stage produced no scene")?;
        assert!(
            fills(&scene),
            "{entry} did not take the live palette: {:?}",
            scene
                .primitives
                .iter()
                .filter_map(|p| match p {
                    bead::render::Primitive::Rounded { fill, .. } => Some(*fill),
                    _ => None,
                })
                .collect::<Vec<_>>()
        );
        // A later reload keeps the overlay; the committed file is never rewritten.
        assert!(runtime.commit());
        let reloaded = runtime
            .stage(UiEvent::Reload)?
            .ok_or("reload produced no scene")?;
        assert!(fills(&reloaded), "{entry} lost the live palette on reload");
    }
    assert_eq!(std::fs::read(&palette_file)?, before);
    Ok(())
}

/// B0541: `kit.Panel` without an edge opens from the top (it was the left). The desk switcher and the session menu
/// pass `view.edge`: their behaviours always declare it, so it is set before the host's, and the host's edge wins.
#[test]
fn view_edge_popouts_always_have_an_edge() -> Result<()> {
    use bead::core::Edge;
    for entry in ["popouts/collections.luau", "session/main.luau"] {
        for (given, edge) in [(None, Edge::Top), (Some("bottom"), Edge::Bottom)] {
            let mut stores = super::initial_models()?;
            if let Some(given) = given {
                stores.insert("view.edge".into(), Value::Text(given.into()));
            }
            let h = Harness::load(
                &root(),
                Path::new(entry),
                &root().join("palette.json"),
                stores,
                Config {
                    width: 380,
                    height: 380,
                    scale: 1.,
                },
            )?;
            assert_eq!(
                h.session.stores.get("view.edge"),
                Some(&Value::Text(given.unwrap_or("top").into())),
                "{entry}"
            );
            assert_eq!(
                h.scene().motion.as_ref().map(|m| m.edge),
                Some(edge),
                "{entry} {given:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn panel_retirement_releases_launcher_mirror_but_bar_does_not() -> Result<()> {
    let memory = crate::launcher::Memory::default();
    let initial = BTreeMap::from([(
        "launcher.search.text".into(),
        bead::core::Value::Text("panel query".into()),
    )]);
    *memory.lock().unwrap() = initial.clone();
    let h = calendar(2026, 10, 0, 1.)?;
    let mut panel = crate::reload::Runtime::new(h.session)
        .with_launcher(None)?
        .with_launcher_memory(memory.clone())?;
    let panel_values = BTreeMap::from([
        (
            "launcher.search.text".into(),
            bead::core::Value::Text("kept query".into()),
        ),
        (
            "launcher.selection".into(),
            bead::core::Value::Text("app-id".into()),
        ),
        (
            "launcher.mode".into(),
            bead::core::Value::Text("apps".into()),
        ),
        (
            "launcher.route".into(),
            bead::core::Value::Text("apps".into()),
        ),
        (
            "launcher.engine_route".into(),
            bead::core::Value::Text(String::new()),
        ),
        ("launcher.scroll.y".into(), bead::core::Value::Number(42.)),
        (
            "launcher.apps".into(),
            bead::core::Value::list(vec![
                serde_json::json!({"id":"large","payload":"not retained"}),
            ]),
        ),
    ]);
    panel.session.stores = panel.session.stores.reconcile(&panel_values)?;
    panel.session.stores.commit(panel_values)?;
    let h = calendar(2026, 10, 0, 1.)?;
    let bar = crate::reload::Runtime::new(h.session).with_launcher_trigger(memory.clone())?;
    drop(bar);
    assert_eq!(
        *memory.lock().unwrap(),
        initial,
        "bar does not own panel state"
    );
    drop(panel);
    let saved = memory.lock().unwrap();
    assert_eq!(
        saved["launcher.search.text"],
        bead::core::Value::Text("kept query".into())
    );
    assert_eq!(
        saved["launcher.selection"],
        bead::core::Value::Text("app-id".into())
    );
    assert_eq!(saved["launcher.scroll.y"], bead::core::Value::Number(42.));
    assert!(
        !saved.contains_key("launcher.apps"),
        "row payload is released after worker retirement"
    );
    Ok(())
}

#[test]
fn bar_bundle_does_not_load_closed_panel_modules_or_assets() -> Result<()> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
    let mut values = super::initial_models()?;
    values.insert("bar.popouts".into(), Value::Bool(true));
    values.insert("bar.launcher".into(), Value::Bool(true));
    let stores = bead::core::Stores::default().reconcile(&values)?;
    let (bar, _) =
        bead::ui::Generation::load(&root, std::path::Path::new("bar/main.luau"), &stores, 1)?;
    for path in bar.sources.keys() {
        assert!(
            !["popouts", "sound", "ui", "status"]
                .iter()
                .any(|prefix| path.starts_with(prefix)),
            "closed panel content eagerly loaded: {}",
            path.display()
        );
    }
    assert!(!bar.sources.is_empty());
    Ok(())
}

#[test]
fn calendar_runtime_consumes_source_wakes_for_date_readiness_and_recovery() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use bead_test::source::FakeSource;
    use std::{
        sync::{Arc, mpsc},
        time::Duration,
    };
    let source = Arc::new(FakeSource::new(serde_json::json!({
        "date":{"year":2026,"month":12,"day":31}
    }))?);
    let h = calendar(2024, 2, 1, 1.)?;
    let mut runtime = crate::reload::Runtime::new(h.session).with_calendar(source.clone())?;
    let (send, receive) = mpsc::channel();
    runtime.services(Box::new(move |event| {
        send.send(event).unwrap();
    }));
    let event = receive.recv_timeout(Duration::from_millis(200))?;
    assert!(matches!(&event, UiEvent::Model(values) if values.is_empty()));
    let scene = runtime
        .stage(event)?
        .ok_or("calendar wake did not stage changed Source data")?;
    // Commit the headless session without writing the runtime's durable UI file
    // or invoking presentation/recovery side effects.
    runtime.session.commit(scene);
    assert_eq!(
        runtime.session.stores.get("calendar.today"),
        Some(&Value::Text("2026-12-31".into()))
    );
    assert_eq!(
        runtime.session.stores.get("calendar.year"),
        Some(&Value::Number(2026.))
    );
    source.publish(serde_json::json!({"date":{"year":1900,"month":2,"day":29}}))?;
    let event = receive.recv_timeout(Duration::from_millis(200))?;
    let scene = runtime
        .stage(event)?
        .ok_or("invalid date did not invalidate the view")?;
    runtime.session.commit(scene);
    assert_eq!(
        runtime.session.stores.get("calendar.ready"),
        Some(&Value::Bool(false))
    );
    source.publish(serde_json::json!({"date":{"year":2027,"month":1,"day":1}}))?;
    let event = receive.recv_timeout(Duration::from_millis(200))?;
    let scene = runtime
        .stage(event)?
        .ok_or("recovered date did not restore the view")?;
    runtime.session.commit(scene);
    assert_eq!(
        runtime.session.stores.get("calendar.ready"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        runtime.session.stores.get("calendar.today"),
        Some(&Value::Text("2027-01-01".into()))
    );
    assert_eq!(
        runtime.session.stores.get("calendar.year"),
        Some(&Value::Number(2027.))
    );
    assert_eq!(
        runtime.session.stores.get("calendar.month"),
        Some(&Value::Number(1.))
    );
    assert!(
        runtime.stage(UiEvent::Model(BTreeMap::new()))?.is_none(),
        "unchanged external data must not stage another layout or raster"
    );
    assert_eq!(source.calls(), 0);
    Ok(())
}

#[test]
fn calendar_follows_today_until_the_user_browses_then_keeps_that_month() -> Result<()> {
    use bead_test::source::FakeSource;
    use std::sync::Arc;
    let source = Arc::new(FakeSource::new(serde_json::json!({
        "date":{"year":2024,"month":2,"day":29}
    }))?);
    let projector = crate::calendar::Calendar::new(source.clone());
    let mut h = calendar(2024, 2, 1, 1.)?;
    h.session
        .set_projector(Box::new(move |stores| Ok(projector.project(stores))));
    h.update(BTreeMap::new())?;
    source.publish(serde_json::json!({"date":{"year":2024,"month":3,"day":1}}))?;
    h.update(BTreeMap::new())?;
    assert_eq!(
        h.session.stores.get("calendar.month"),
        Some(&Value::Number(3.))
    );
    month(&mut h, "Previous month")?;
    source.publish(serde_json::json!({"date":{"year":2025,"month":1,"day":1}}))?;
    h.update(BTreeMap::new())?;
    assert_eq!(
        h.session.stores.get("calendar.month"),
        Some(&Value::Number(2.))
    );
    assert_eq!(
        h.session.stores.get("calendar.year"),
        Some(&Value::Number(2024.))
    );
    assert_eq!(
        h.session.stores.get("calendar.today"),
        Some(&Value::Text("2025-01-01".into()))
    );
    assert_eq!(source.calls(), 0);
    Ok(())
}

#[test]
fn calendar_old_bundle_without_follow_flag_keeps_its_navigation_behavior() -> Result<()> {
    use bead_test::source::FakeSource;
    use std::sync::Arc;
    let source = Arc::new(FakeSource::new(serde_json::json!({
        "date":{"year":2025,"month":1,"day":1}
    }))?);
    let projector = crate::calendar::Calendar::new(source.clone());
    let stores = bead::core::Stores::default().reconcile(&BTreeMap::from([
        ("calendar.initialized".into(), Value::Bool(true)),
        ("calendar.year".into(), Value::Number(2024.)),
        ("calendar.month".into(), Value::Number(2.)),
    ]))?;
    let changes = projector.project(&stores);
    assert!(!changes.contains_key("calendar.year"));
    assert!(!changes.contains_key("calendar.month"));
    assert_eq!(changes["calendar.today"], Value::Text("2025-01-01".into()));
    // Also preserve an already-open older view when the NEW bundle supplies
    // its optional follow flag. Calendar month/year are not durable page state.
    let mut h = calendar(2024, 2, 1, 1.)?;
    h.update(BTreeMap::from([(
        "calendar.initialized".into(),
        Value::Bool(true),
    )]))?;
    let projector = crate::calendar::Calendar::new(source);
    h.session
        .set_projector(Box::new(move |stores| Ok(projector.project(stores))));
    h.update(BTreeMap::new())?;
    assert_eq!(
        h.session.stores.get("calendar.year"),
        Some(&Value::Number(2024.))
    );
    assert_eq!(
        h.session.stores.get("calendar.month"),
        Some(&Value::Number(2.))
    );
    assert_eq!(
        h.session.stores.get("calendar.today"),
        Some(&Value::Text("2025-01-01".into()))
    );
    Ok(())
}

/// B0042: session menu idle, inline confirmation, and disabled (route not advertised).
#[test]
fn session_menu_goldens_idle_confirming_and_disabled() -> Result<()> {
    crate::i18n::init();
    let states = [
        ("idle", true, "", ""),
        ("confirm", true, "logout", "Confirm log out"),
        ("disabled", false, "", ""),
    ];
    for scale in [1., 1.5] {
        for (name, enabled, action, question) in states {
            let mut h = Harness::load(
                &root(),
                Path::new("session/main.luau"),
                &root().join("palette.json"),
                BTreeMap::from([
                    ("panel.open".into(), Value::Bool(true)),
                    ("session.enabled".into(), Value::Bool(enabled)),
                    ("session.confirm".into(), Value::Text(question.into())),
                    ("session.confirm_action".into(), Value::Text(action.into())),
                ]),
                Config {
                    width: 490,
                    height: 500,
                    scale,
                },
            )?;
            let acting = h
                .session
                .view_nodes()
                .iter()
                .filter(|n| n.action.is_some())
                .count();
            // Five power actions; asking adds Cancel and confirmation; unavailable is inert.
            let expected = match (enabled, action) {
                (true, "") => 5,
                (true, _) => 7,
                (false, _) => 0,
            };
            assert_eq!(acting, expected, "{name}");
            let frame = h.render()?;
            let golden = root()
                .join("tests/goldens")
                .join(format!("session-{name}-{scale}.png"));
            if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
                frame.save(&golden)?;
            }
            let artifacts =
                std::env::temp_dir().join(format!("bead-session-golden-{name}-{scale}"));
            frame.compare(&golden, bead_test::Tolerance::default(), &artifacts)?;
        }
    }
    Ok(())
}

#[test]
fn widget_preset_roundtrip_live_move_unknown_preservation_and_atomic_rejection() -> Result<()> {
    use serde_json::{Value as Json, json};
    let mut values = super::initial_models()?;
    values.insert("bead.desktop.clock".into(), Value::Text("11:02".into()));
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.5,
        },
    )?;
    settle_harness_animations(&mut h)?;
    let baseline = serde_json::to_value(&h.scene().primitives)?;
    let preset: Json = serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    let roundtrip: Json = serde_json::from_str(&serde_json::to_string(&preset)?)?;
    let apply = |doc: Json| BTreeMap::from([("widgets.layout".into(), Value::list(vec![doc]))]);
    h.update(apply(roundtrip))?;
    settle_harness_animations(&mut h)?;
    assert_eq!(
        serde_json::to_value(&h.scene().primitives)?,
        baseline,
        "explicit preset must reproduce the implicit preset"
    );
    let mut edited = preset.clone();
    edited["hosts"]["top_bar"]["instances"][0]["settings"]["future_setting"] =
        json!({"opaque": [1, 2]});
    let instances = edited["hosts"]["top_bar"]["instances"]
        .as_array_mut()
        .unwrap();
    // D.1: the clock is a module of its own; it moves to the left region.
    assert_eq!(instances[10]["iid"], "clock");
    instances[10]["slot"] = json!({"region":"left","start":2,"span":1});
    instances.push(json!({"iid":"future","widget":"future-package","host":"top_bar","slot":{"region":"right","start":3,"span":1},"settings":{"opaque":[1,{"x":true}]}}));
    h.update(apply(edited.clone()))?;
    let moved_clock = h
        .scene()
        .layers
        .iter()
        .find(|layer| layer.id.starts_with("bar.left.") && layer.id.ends_with(".clock.time"))
        .ok_or("moved clock's time content is rendered in the left region")?;
    assert!(
        moved_clock.bounds.x > 0.,
        "the moved clock keeps its left-slot geometry"
    );
    assert!(
        h.scene()
            .primitives
            .iter()
            .any(|primitive| matches!(primitive,
            bead::render::Primitive::Text {text,..} if text=="11:02")),
        "the moved clock keeps rendering its live text"
    );
    assert_eq!(
        h.session.stores.get("widgets.layout"),
        Some(&Value::list(vec![edited.clone()]))
    );
    let transition_frame = serde_json::to_value(&h.scene().primitives)?;
    let settling = h.session.preview_deadline().is_some();
    settle_harness_animations(&mut h)?;
    assert!(h.session.preview_deadline().is_none());
    let accepted = serde_json::to_value(&h.scene().primitives)?;
    if settling {
        assert_ne!(
            transition_frame, accepted,
            "the accepted widget move should reach its animated layout endpoint"
        );
    }
    for invalid in [
        {
            let mut d = edited.clone();
            d["version"] = json!(99);
            d
        },
        {
            let mut d = edited.clone();
            d["hosts"]["top_bar"]["instances"][0]["iid"] = json!("clock");
            d
        },
        {
            let mut d = edited.clone();
            d["hosts"]["top_bar"]["instances"][0]["settings"]["icon"] = json!("invalid");
            d
        },
        // B0198: slot geometry (e.g. span 61) is repaired on load, not rejected.
    ] {
        assert!(h.update(apply(invalid)).is_err());
        assert_eq!(serde_json::to_value(&h.scene().primitives)?, accepted);
        assert_eq!(
            h.session.stores.get("widgets.layout"),
            Some(&Value::list(vec![edited.clone()]))
        );
    }
    h.update(apply(preset))?;
    let returning_frame = serde_json::to_value(&h.scene().primitives)?;
    let returning = h.session.preview_deadline().is_some();
    settle_harness_animations(&mut h)?;
    assert!(h.session.preview_deadline().is_none());
    let restored = serde_json::to_value(&h.scene().primitives)?;
    if returning {
        assert_ne!(
            returning_frame, restored,
            "returning the widget must settle its animated layout endpoint"
        );
    }
    assert_eq!(
        restored, baseline,
        "moving the clock back must restore the bar"
    );
    Ok(())
}

#[test]
fn widget_launcher_settings_select_dashboard_and_custom_view_routes() -> Result<()> {
    let mut values = super::initial_models()?;
    values.insert("bar.launcher".into(), Value::Bool(true));
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.5,
        },
    )?;
    let mut preset: serde_json::Value =
        serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    for (action, route, expected) in [
        ("dashboard", "", "dashboard-today"),
        ("custom", "calendar", "calendar"),
    ] {
        preset["hosts"]["top_bar"]["instances"][0]["settings"]["action"] = action.into();
        preset["hosts"]["top_bar"]["instances"][0]["settings"]["route"] = route.into();
        h.update(BTreeMap::from([(
            "widgets.layout".into(),
            Value::list(vec![preset.clone()]),
        )]))?;
        let node = h
            .session
            .view_nodes()
            .iter()
            .find(|n| n.id == "bar.left.brand")
            .ok_or("launcher widget missing")?;
        assert_eq!(node.action.as_deref(), Some("view.open"));
        assert_eq!(node.action_arg, Some(Value::Text(expected.into())));
    }
    Ok(())
}

#[test]
fn widget_editor_transactions_keep_pills_unknown_data_and_cancel_is_not_a_write() -> Result<()> {
    use serde_json::{Value as Json, json};
    let mut preset: Json = serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    // D.1: the default has no pill container any more; a user's own pill takes widgets in.
    preset["hosts"]["top_bar"]["instances"]
        .as_array_mut()
        .ok_or("instances")?
        .push(json!({"iid":"status-pill","widget":"pill","host":"top_bar",
            "slot":{"region":"right","start":9,"span":1},"settings":{},"children":[]}));
    let mut h = Harness::load(
        &root(),
        Path::new("widgets/editor/main.luau"),
        &root().join("palette.json"),
        super::initial_models()?,
        Config {
            width: 1920,
            height: 1080,
            scale: 1.5,
        },
    )?;
    let apply = |h: &mut Harness, mut request: Json| -> Result<()> {
        request["document"] = preset.clone();
        request["initial"] = preset.clone();
        request["rev"] = json!(7);
        let changes = h
            .session
            .action_values("widgets.edit", Value::list(vec![request]))?;
        h.update(changes)
    };
    let doc = |h: &Harness| -> Json {
        match h.session.stores.get("widgets.draft").unwrap() {
            Value::List(items) => items[0].clone(),
            _ => panic!("draft must be a document list"),
        }
    };
    apply(
        &mut h,
        json!({"op":"move","iid":"clock","host":"top_bar","region":"left","start":2}),
    )?;
    assert!(
        doc(&h)["hosts"]["top_bar"]["instances"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["iid"] == "clock" && item["host"] == "top_bar")
    );
    apply(
        &mut h,
        json!({"op":"setting","iid":"launcher","key":"future","value":{"opaque":[1,2],"empty_object":{},"empty_array":[],"nothing":null,"large":18446744073709551615_u64}}),
    )?;
    let accepted = doc(&h);
    assert_eq!(
        accepted["hosts"]["top_bar"]["instances"][0]["settings"]["future"],
        json!({"opaque":[1,2],"empty_object":{},"empty_array":[],"nothing":null,"large":18446744073709551615_u64})
    );
    assert!(
        apply(
            &mut h,
            json!({"op":"setting","iid":"launcher","key":"icon","value":"invalid"})
        )
        .is_err()
    );
    assert_eq!(
        doc(&h),
        accepted,
        "invalid settings must preserve the accepted draft"
    );
    apply(
        &mut h,
        json!({"op":"move","iid":"clock","host":"status-pill","region":"right","start":0}),
    )?;
    let restored = doc(&h);
    let pill = restored["hosts"]["top_bar"]["instances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["iid"] == "status-pill")
        .unwrap();
    assert!(
        pill["children"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["iid"] == "clock" && item["host"] == "status-pill")
    );
    apply(
        &mut h,
        json!({"op":"move","iid":"status-pill","host":"status-pill","region":"left","start":0}),
    )?;
    assert_eq!(doc(&h), restored, "cyclic moves must be refused");
    apply(
        &mut h,
        json!({"op":"add","widget":"clock","host":"top_bar","region":"left","start":2,"span":1}),
    )?;
    let first = doc(&h);
    apply(
        &mut h,
        json!({"op":"add","widget":"clock","host":"top_bar","region":"left","start":3,"span":1}),
    )?;
    assert_ne!(doc(&h), first, "copies need unique instance IDs");
    apply(&mut h, json!({"op":"undo"}))?;
    assert_eq!(doc(&h), first);
    apply(&mut h, json!({"op":"done"}))?;
    assert_eq!(
        h.session.stores.get("widgets.write"),
        Some(&Value::list(vec![first]))
    );
    // Cancel a fresh editing session: it never creates an external-write request.
    h.update(BTreeMap::from([(
        "widgets.write".into(),
        Value::list(Vec::new()),
    )]))?;
    apply(&mut h, json!({"op":"cancel"}))?;
    assert_eq!(
        h.session.stores.get("widgets.write"),
        Some(&Value::list(Vec::new()))
    );
    assert_eq!(
        h.session.stores.get("widgets.draft"),
        Some(&Value::list(Vec::new()))
    );
    Ok(())
}

#[test]
fn widget_canvas_move_roundtrip_snaps_preserves_ids_and_rejects_duplicates() -> Result<()> {
    use serde_json::{Value as Json, json};
    let preset: Json = serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    let mut h = Harness::load(
        &root(),
        Path::new("widgets/editor/main.luau"),
        &root().join("palette.json"),
        super::initial_models()?,
        Config {
            width: 1920,
            height: 1080,
            scale: 1.5,
        },
    )?;
    let apply = |h: &mut Harness, mut request: Json| -> Result<()> {
        request["document"] = preset.clone();
        request["canvas_width"] = json!(1920);
        request["canvas_height"] = json!(1080);
        let values = h
            .session
            .action_values("widgets.edit", Value::list(vec![request]))?;
        h.update(values)
    };
    apply(
        &mut h,
        json!({"op":"move","iid":"clock","host":"canvas","x":100,"y":100,"w":88,"h":34,"snap":32}),
    )?;
    let Value::List(draft) = h.session.stores.get("widgets.draft").unwrap() else {
        panic!("missing draft")
    };
    let document = draft[0].clone();
    assert_eq!(document["hosts"]["canvas"]["instances"][0]["iid"], "clock");
    assert_eq!(
        document["hosts"]["canvas"]["instances"][0]["slot"],
        json!({"x":96,"y":96,"w":88,"h":34})
    );
    let mut idle = super::initial_models()?;
    idle.insert("widgets.layout".into(), Value::list(vec![document.clone()]));
    idle.insert("widgets.editing".into(), Value::Bool(false));
    let mut canvas = Harness::load(
        &root(),
        Path::new("widgets/editor/canvas.luau"),
        &root().join("palette.json"),
        idle,
        Config {
            width: 1920,
            height: 1080,
            scale: 1.5,
        },
    )?;
    assert!(
        canvas
            .scene()
            .layers
            .iter()
            .any(|layer| layer.id.contains("clock-desktop")),
        "the moved clock must render its desktop form"
    );
    assert!(
        canvas
            .session
            .view_nodes()
            .iter()
            .all(|node| node.action.is_none() && node.input.is_none()),
        "passive fixture canvas cannot capture keyboard input"
    );
    let mut invalid = document.clone();
    invalid["hosts"]["canvas"]["instances"]
        .as_array_mut()
        .unwrap()[0]["iid"] = json!("launcher");
    assert!(
        canvas
            .update(BTreeMap::from([(
                "widgets.layout".into(),
                Value::list(vec![invalid])
            )]))
            .is_err()
    );
    assert_eq!(
        canvas.session.stores.get("widgets.layout"),
        Some(&Value::list(vec![document]))
    );
    apply(
        &mut h,
        json!({"op":"move","iid":"clock","host":"top_bar","region":"left","start":2,"span":1}),
    )?;
    let Value::List(draft) = h.session.stores.get("widgets.draft").unwrap() else {
        panic!("missing draft")
    };
    assert!(
        draft[0]["hosts"]["canvas"]["instances"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        draft[0]["hosts"]["top_bar"]["instances"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["iid"] == "clock" && item["host"] == "top_bar")
    );
    Ok(())
}

#[test]
fn canvas_resize_handles_follow_the_widgets_app_open_state() -> Result<()> {
    use serde_json::{Value as Json, json};
    let mut document: Json = serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    document["hosts"]["canvas"] = json!({"width":1920,"height":1080,"instances":[{
        "iid":"desktop-clock","widget":"clock","host":"canvas",
        "slot":{"x":96,"y":96,"w":240,"h":96},"settings":{}
    }]});
    let mut values = super::initial_models()?;
    values.insert("widgets.layout".into(), Value::list(vec![document]));
    values.insert("bead.desktop.clock".into(), Value::Text("11:02".into()));
    values.insert("bead.hovered".into(), Value::Text("desktop-clock".into()));
    let mut canvas = Harness::load(
        &root(),
        Path::new("widgets/editor/canvas.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 1080,
            scale: 1.5,
        },
    )?;
    assert_eq!(
        canvas.session.stores.get("widgets.app.open"),
        Some(&Value::Bool(false)),
        "canvas behavior seed declares app-open state even when the app is absent"
    );

    let has_resize_handle = |h: &Harness| {
        h.session
            .view_nodes()
            .iter()
            .any(|node| node.id.contains("resize-desktop-clock"))
    };
    assert!(
        !has_resize_handle(&canvas),
        "closed app hides canvas resize handles"
    );
    canvas.update(BTreeMap::from([(
        "widgets.app.open".into(),
        Value::Bool(true),
    )]))?;
    assert!(
        has_resize_handle(&canvas),
        "open app exposes the hovered canvas handle"
    );
    canvas.update(BTreeMap::from([(
        "widgets.app.open".into(),
        Value::Bool(false),
    )]))?;
    assert!(
        !has_resize_handle(&canvas),
        "closing app removes canvas resize handles"
    );
    Ok(())
}

#[test]
fn panel_hover_lifecycle_does_not_add_undeclared_popout_state() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    for entry in ["status/peek.luau", "popouts/main.luau"] {
        let h = Harness::load(
            &root(),
            Path::new(entry),
            &root().join("palette.json"),
            super::initial_models()?,
            Config {
                width: 1920,
                height: 1200,
                scale: 1.5,
            },
        )?;
        let mut runtime = crate::reload::Runtime::new(h.session);
        for (opened, anchor) in [
            (Some(false), false),
            (Some(true), true),
            (None, false),
            (None, true),
        ] {
            runtime.stage(UiEvent::PanelHover { opened, anchor })?;
            runtime.commit();
            assert!(runtime.session.stores.get("panel.anchor_hovered").is_none());
            assert!(runtime.session.stores.get("panel.hover_opened").is_none());
        }
    }
    Ok(())
}

#[test]
fn configured_form_styles_are_validated_and_seconds_demand_follows_the_visible_host() -> Result<()>
{
    use serde_json::{Value as Json, json};
    fn clock_style(document: &mut Json, style: &str) {
        document["hosts"]["top_bar"]["instances"][10]["style"] = style.into();
    }
    fn seconds(h: &Harness) -> bool {
        h.session.view_nodes().iter().any(|node| {
            matches!(&node.metadata, Some(Value::List(records))
                if records.first().is_some_and(|seed| seed["widget_clock_seconds"] == true))
        })
    }
    let mut document: Json = serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    let mut values = super::initial_models()?;
    values.insert("bead.desktop.clock".into(), Value::Text("12:34".into()));
    values.insert(
        "bead.desktop.clock.seconds".into(),
        Value::Text("12:34:56".into()),
    );
    values.insert("widgets.layout".into(), Value::list(vec![document.clone()]));
    let config = Config {
        width: 1920,
        height: 1080,
        scale: 1.5,
    };
    let mut bar = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values.clone(),
        config,
    )?;
    assert!(!seconds(&bar));
    clock_style(&mut document, "seconds");
    bar.update(BTreeMap::from([(
        "widgets.layout".into(),
        Value::list(vec![document.clone()]),
    )]))?;
    assert!(seconds(&bar));
    assert!(bar.scene().primitives.iter().any(|p| matches!(p,
        bead::render::Primitive::Text {text,..} if text == "12:34:56")));
    let accepted = document.clone();
    clock_style(&mut document, "nonexistent");
    assert!(
        bar.update(BTreeMap::from([(
            "widgets.layout".into(),
            Value::list(vec![document])
        )]))
        .is_err()
    );
    assert_eq!(
        bar.session.stores.get("widgets.layout"),
        Some(&Value::list(vec![accepted.clone()]))
    );
    document = accepted;
    clock_style(&mut document, "time");
    document["hosts"]["canvas"] = json!({"width":1920,"height":1080,"instances":[{
        "iid":"desktop-clock","widget":"clock","host":"canvas","style":"seconds",
        "settings":{},"slot":{"x":96,"y":96,"w":240,"h":96}}]});
    bar.update(BTreeMap::from([(
        "widgets.layout".into(),
        Value::list(vec![document.clone()]),
    )]))?;
    assert!(
        !seconds(&bar),
        "desktop-only seconds must not lease the bar clock"
    );
    values.insert("widgets.layout".into(), Value::list(vec![document.clone()]));
    values.insert("widgets.editing".into(), Value::Bool(false));
    let mut canvas = Harness::load(
        &root(),
        Path::new("widgets/editor/canvas.luau"),
        &root().join("palette.json"),
        values,
        config,
    )?;
    assert!(seconds(&canvas));
    document["hosts"]["canvas"]["instances"][0]["widget"] = "workspaces".into();
    document["hosts"]["canvas"]["instances"][0]["style"] = "pearls".into();
    assert!(
        canvas
            .update(BTreeMap::from([(
                "widgets.layout".into(),
                Value::list(vec![document])
            )]))
            .is_err(),
        "a widget without a desktop form cannot become a floating card"
    );
    Ok(())
}

/// B0189: analog clocks do not animate between ticks, ease the minute hand for a fraction
/// of a second once a minute, and give each hand its own tight damage box.
#[test]
fn analog_clock_redraws_only_on_ticks_and_hands_hug_their_pixels() -> Result<()> {
    use serde_json::{Value as Json, json};
    fn analog(style: &str) -> Json {
        let mut document: Json =
            serde_json::from_str(include_str!("../tests/widgets-default.json")).unwrap();
        document["hosts"]["canvas"] = json!({"width":1920,"height":1080,"instances":[{
            "iid":"desktop-analog","widget":"clock","host":"canvas","style":style,
            "settings":{},"slot":{"x":96,"y":96,"w":420,"h":300}}]});
        document
    }
    fn seconds(h: &Harness) -> bool {
        h.session.view_nodes().iter().any(|node| {
            matches!(&node.metadata, Some(Value::List(records))
                if records.first().is_some_and(|seed| seed["widget_clock_seconds"] == true))
        })
    }
    fn clock(time: &str, second: &str) -> BTreeMap<String, Value> {
        BTreeMap::from([
            ("bead.desktop.clock".into(), Value::Text(time.into())),
            (
                "bead.desktop.clock.seconds".into(),
                Value::Text(second.into()),
            ),
            (
                "bead.desktop.clock.date".into(),
                Value::Text("2026-10-29".into()),
            ),
        ])
    }
    let config = Config {
        width: 1920,
        height: 1080,
        scale: 1.5,
    };
    let load = |style: &str| -> Result<Harness> {
        let mut values = super::initial_models()?;
        values.extend(clock("12:34", "12:34:56"));
        values.insert("widgets.layout".into(), Value::list(vec![analog(style)]));
        values.insert("widgets.editing".into(), Value::Bool(false));
        Harness::load(
            &root(),
            Path::new("widgets/editor/canvas.luau"),
            &root().join("palette.json"),
            values,
            config,
        )
    };
    let mut plain = load("analog")?;
    assert!(
        !seconds(&plain),
        "hour and minute hands need no seconds ticks"
    );
    assert!(
        plain.session.preview_deadline().is_none(),
        "a settled analog clock schedules no frames"
    );
    plain.update(clock("12:35", "12:35:00"))?;
    let eased = plain
        .session
        .preview_deadline()
        .expect("the minute hand eases after a tick");
    assert!(
        eased.saturating_duration_since(std::time::Instant::now())
            <= std::time::Duration::from_millis(450),
        "the minute ease lasts a fraction of a second"
    );
    let hands: Vec<_> = plain
        .scene()
        .primitives
        .iter()
        .filter_map(|p| match p {
            bead::render::Primitive::Polyline { rect, .. } if rect.w < 300. && rect.h < 300. => {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    assert!(
        hands.iter().all(|r| r.w * r.h < 0.5 * 284. * 284.),
        "each hand's box is smaller than half of the dial: {hands:?}"
    );
    let ticking = load("analog-seconds")?;
    assert!(seconds(&ticking), "only the seconds style leases the clock");
    Ok(())
}

/// B0193: the digital clock's ink is the palette role that reads on the wallpaper under it
/// (luminance grid from the host), with a translucent scrim only when neither role reaches
/// the contrast floor, and it follows a wallpaper change.
#[test]
fn desktop_clock_ink_follows_wallpaper_luminance() -> Result<()> {
    use serde_json::{Value as Json, json};
    // Relative luminance of the dark palette's onSurface and surface.
    const ON_SURFACE: f64 = 0.83;
    const SURFACE: f64 = 0.006;
    const ON: [u8; 4] = [0xf2, 0xed, 0xf0, 255];
    const SURF: [u8; 4] = [0x24, 0x21, 0x12, 255];
    fn luma(cell: f64) -> Value {
        Value::list(vec![
            json!({"cols":16,"rows":9,"on_surface":ON_SURFACE,"surface":SURFACE,
            "cells":(0..16 * 9).map(|_| cell).collect::<Vec<_>>()}),
        ])
    }
    fn ink(h: &Harness) -> ([u8; 4], bool) {
        let ink = h
            .scene()
            .primitives
            .iter()
            .find_map(|p| match p {
                bead::render::Primitive::Text { text, color, .. } if text == "12:34" => {
                    Some(*color)
                }
                _ => None,
            })
            .expect("the time text");
        let scrim = h.scene().primitives.iter().any(|p| {
            matches!(p, bead::render::Primitive::Rounded { rect, fill, .. }
                if rect.w >= 419. && rect.h >= 189. && fill[3] > 0 && fill[3] < 255)
        });
        (ink, scrim)
    }
    let mut document: Json =
        serde_json::from_str(include_str!("../tests/widgets-default.json")).unwrap();
    document["hosts"]["canvas"] = json!({"width":1920,"height":1080,"instances":[{
        "iid":"desktop-digital","widget":"clock","host":"canvas","style":"digital",
        "settings":{},"slot":{"x":96,"y":96,"w":420,"h":190}}]});
    let mut values = super::initial_models()?;
    values.insert("bead.desktop.clock".into(), Value::Text("12:34".into()));
    values.insert(
        "bead.desktop.clock.date".into(),
        Value::Text("2026-10-29".into()),
    );
    values.insert("widgets.layout".into(), Value::list(vec![document]));
    values.insert("widgets.editing".into(), Value::Bool(false));
    let mut canvas = Harness::load(
        &root(),
        Path::new("widgets/editor/canvas.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 1080,
            scale: 1.5,
        },
    )?;
    let set = |canvas: &mut Harness, cell: f64| {
        canvas.update(BTreeMap::from([(
            "bead.desktop.wallpaper.luma".into(),
            luma(cell),
        )]))
    };
    assert_eq!(ink(&canvas), (ON, false), "no luminance yet: the theme ink");
    set(&mut canvas, 0.02)?;
    assert_eq!(ink(&canvas), (ON, false), "dark wallpaper keeps light ink");
    set(&mut canvas, 0.9)?;
    assert_eq!(
        ink(&canvas),
        (SURF, false),
        "bright wallpaper switches to dark ink"
    );
    set(&mut canvas, 0.2)?;
    assert!(ink(&canvas).1, "mid luminance reads on neither role: scrim");
    set(&mut canvas, 0.02)?;
    assert_eq!(
        ink(&canvas),
        (ON, false),
        "a wallpaper change brings the light ink back"
    );
    Ok(())
}

#[test]
fn title_width_reservation_uses_configured_instance_settings() -> Result<()> {
    let mut document: serde_json::Value =
        serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    document["hosts"]["top_bar"]["instances"][2]["settings"] =
        serde_json::json!({"min_width":0,"max_width":128});
    let mut values = super::initial_models()?;
    values.insert("widgets.layout".into(), Value::list(vec![document]));
    let bar = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 70,
            scale: 1.5,
        },
    )?;
    let width = bar
        .session
        .view_nodes()
        .iter()
        .find_map(|node| {
            let Some(Value::List(records)) = &node.metadata else {
                return None;
            };
            records.first()?["reservations"]
                .as_array()?
                .iter()
                .find(|reservation| reservation["iid"] == "title")?["width"]
                .as_f64()
        })
        .ok_or("title reservation missing")?;
    assert!(
        (128. ..200.).contains(&width),
        "configured title reserved {width} px"
    );
    Ok(())
}

#[test]
fn status_value_styles_keep_icons_and_values_on_the_same_bar_line() -> Result<()> {
    let mut document: serde_json::Value =
        serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    // Sound, Wi-Fi and Bluetooth.
    for index in [5, 6, 7] {
        document["hosts"]["top_bar"]["instances"][index]["style"] = "icon+value".into();
    }
    let mut values = super::initial_models()?;
    values.extend(BTreeMap::from([
        ("widgets.layout".into(), Value::list(vec![document])),
        ("bar.popouts".into(), Value::Bool(true)),
        ("bead.desktop.audio".into(), Value::Text("volume_up".into())),
        ("bead.desktop.audio.label".into(), Value::Text("45%".into())),
        ("bead.desktop.network".into(), Value::Text("wifi".into())),
        (
            "bead.desktop.bluetooth".into(),
            Value::Text("bluetooth".into()),
        ),
    ]));
    let bar = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 70,
            scale: 1.5,
        },
    )?;
    let text_rect = |value: &str| {
        bar.scene()
            .primitives
            .iter()
            .find_map(|primitive| match primitive {
                bead::render::Primitive::Text { text, rect, .. } if text == value => Some(*rect),
                _ => None,
            })
            .expect("status text missing")
    };
    for (icon, value) in [
        ("volume_up", "45%"),
        ("wifi", "Connected"),
        ("bluetooth", "On"),
    ] {
        let icon = text_rect(icon);
        let value = text_rect(value);
        assert!(value.x > icon.x);
        assert!((value.y + value.h / 2. - icon.y - icon.h / 2.).abs() < 2.5);
    }
    Ok(())
}

/// N0147: one bar's labels, on the laptop (1.5) and on an external output (1), with the counts given.
fn n0147_bar(width: u32, scale: f32, updates: u64, notifications: u64) -> Result<Harness> {
    let layout: serde_json::Value =
        serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
    let mut models = super::initial_models()?;
    models.insert("widgets.layout".into(), Value::list(vec![layout]));
    models.insert("bar.popouts".into(), Value::Bool(true));
    models.insert("bar.updates.count".into(), Value::Number(updates as f64));
    models.insert(
        "bar.notifications.count".into(),
        Value::Number(notifications as f64),
    );
    models.insert(
        "bar.notifications.text".into(),
        Value::Text(notifications.min(999).to_string()),
    );
    let mut bar = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        models,
        Config {
            width,
            height: 70,
            scale,
        },
    )?;
    settle_harness_animations(&mut bar)?;
    Ok(bar)
}

/// N0147: every bar label stays on its one line at this output scale, and `label` paints its last glyph.
fn assert_bar_label_whole(bar: &mut Harness, scale: f32, label: &str, case: &str) -> Result<()> {
    let scene = bar.scene().clone();
    let mut found = None;
    for primitive in &scene.primitives {
        let bead::render::Primitive::Text {
            rect,
            text,
            family,
            size,
            ..
        } = primitive
        else {
            continue;
        };
        if family.contains("Symbols") || text.is_empty() {
            continue;
        }
        // Layout snaps boxes to whole logical pixels and the renderer wraps at the box's
        // device width: a box below the glyph run drops the last glyph ("34" drew as "3").
        let run = bead::render::text_width(&scene, text, family, *size)?;
        let lines =
            bead::render::text_lines(&scene, text, family, size * scale, (rect.w * scale).ceil())?;
        assert!(
            rect.w >= run && lines == 1,
            "{case}: {text:?} needs {run} px but its box is {} px and paints {lines} lines at scale {scale}",
            rect.w
        );
        if text == label {
            found = Some((*rect, family.clone(), *size, run));
        }
    }
    let (rect, family, size, run) = found.ok_or_else(|| format!("{case}: missing {label:?}"))?;
    let last = label
        .char_indices()
        .next_back()
        .map_or(0, |(index, _)| index);
    let before = bead::render::text_width(&scene, &label[..last], &family, size)?;
    let frame = bar.render()?;
    let (ox, oy) = scene.offset;
    let x0 = ((rect.x + ox + before + 1.) * scale).floor() as u32;
    let x1 = ((rect.x + ox + run - 1.) * scale).ceil() as u32;
    let y0 = ((rect.y + oy) * scale).floor() as u32;
    let y1 = ((rect.y + oy + rect.h) * scale).ceil() as u32;
    let (mut low, mut high) = (u32::MAX, 0);
    for y in y0..y1.min(frame.height) {
        for x in x0..x1.min(frame.width) {
            let i = (y * frame.width + x) as usize * 4;
            let luma = frame.pixels[i..i + 3]
                .iter()
                .map(|c| u32::from(*c))
                .sum::<u32>();
            low = low.min(luma);
            high = high.max(luma);
        }
    }
    assert!(
        high.saturating_sub(low) > 96,
        "{case}: the last glyph of {label:?} paints no ink at scale {scale} (luma {low}..{high})"
    );
    Ok(())
}

#[test]
fn bar_counts_stay_whole_on_every_output_scale_and_after_hotplug() -> Result<()> {
    for (width, scale) in [(3440, 1.), (1920, 1.5)] {
        for (count, label) in [(7, "7"), (34, "34"), (154, "154"), (1000, "999+")] {
            let mut bar = n0147_bar(width, scale, count, count)?;
            let case = format!("{width}@{scale} count {count}");
            assert_bar_label_whole(&mut bar, scale, label, &case)?;
        }
    }
    // The laptop bar runs first; the external output is plugged in later, starts before the
    // count arrives and then animates to it. Both show the whole count.
    let mut laptop = n0147_bar(1920, 1.5, 34, 154)?;
    assert_bar_label_whole(&mut laptop, 1.5, "34", "laptop before hotplug")?;
    let mut external = n0147_bar(3440, 1., 0, 154)?;
    external.update(BTreeMap::from([(
        "bar.updates.count".into(),
        Value::Number(34.),
    )]))?;
    settle_harness_animations(&mut external)?;
    assert_bar_label_whole(&mut external, 1., "34", "hotplugged external")?;
    laptop.update(BTreeMap::new())?;
    assert_bar_label_whole(&mut laptop, 1.5, "34", "laptop after hotplug")?;
    assert_bar_label_whole(
        &mut external,
        1.,
        "154",
        "hotplugged external notifications",
    )?;
    Ok(())
}

/// Stacks belong to an output on nacre-niri (owner 2026-11-18: "the laptop and the external monitor should have
/// different ones"): each bar lights its own output's current stack's circle and names it for screen readers by its
/// index, the switcher's "Stack N" (spec 0253). A switch swaps stacks between screens, so each bar's light follows.
#[test]
fn every_output_bar_lights_its_own_current_stack() -> Result<()> {
    let lights = |collections: Value,
                  output: &str,
                  current: &str,
                  label: &str,
                  shot: Option<&str>|
     -> Result<Vec<u8>> {
        let mut values = super::initial_models()?;
        values.extend(parity_models());
        values.extend(BTreeMap::from([
            ("bar.collections".into(), collections),
            ("bar.collection.current".into(), Value::Text(current.into())),
            ("bar.collection.output".into(), Value::Text(output.into())),
        ]));
        let mut h = Harness::load(
            &root(),
            Path::new("bar/main.luau"),
            &root().join("palette.json"),
            values,
            Config {
                width: 1920,
                height: 50,
                scale: 1.,
            },
        )?;
        settle_harness_animations(&mut h)?;
        h.assert_accessible(label, accesskit::Role::Button)?;
        if let Some(name) = shot {
            bar_golden(&h.pose((0., 0.), 1.)?, name)?;
        }
        Ok(stack_lights(h.scene()))
    };
    let live = Value::list(vec![
        serde_json::json!({"id":"niri-collection:1","label":"1","index":1,"active":true,"output":"DP-1"}),
        serde_json::json!({"id":"niri-collection:4","label":"2","index":2,"active":false,"output":"eDP-1"}),
    ]);
    assert_eq!(
        lights(
            live.clone(),
            "eDP-1",
            "niri-collection:4",
            "Stack 2 of 2",
            Some("bar-screens-edp")
        )?,
        [0, 255]
    );
    assert_eq!(
        lights(
            live.clone(),
            "DP-1",
            "niri-collection:1",
            "Stack 1 of 2",
            Some("bar-screens-dp")
        )?,
        [255, 0]
    );
    // Super+Ctrl+Tab on DP-1 swaps the two stacks between the screens: each bar's light follows.
    assert_eq!(
        lights(
            live.clone(),
            "DP-1",
            "niri-collection:4",
            "Stack 2 of 2",
            None
        )?,
        [0, 255]
    );
    assert_eq!(
        lights(live, "eDP-1", "niri-collection:1", "Stack 1 of 2", None)?,
        [255, 0]
    );
    let more = Value::list(vec![
        serde_json::json!({"id":"d1","label":"1","index":1,"output":"DP-1"}),
        serde_json::json!({"id":"d2","label":"2","index":2,"output":"DP-1"}),
        serde_json::json!({"id":"d3","label":"3","index":3,"output":"DP-1"}),
        serde_json::json!({"id":"e1","label":"1","index":1,"output":"eDP-1"}),
        serde_json::json!({"id":"e2","label":"2","index":2,"output":"eDP-1"}),
    ]);
    assert_eq!(
        lights(more.clone(), "DP-1", "d3", "Stack 3 of 5", None)?,
        [0, 0, 255, 0, 0],
        "every bar lists all the stacks"
    );
    assert_eq!(
        lights(more, "eDP-1", "e2", "Stack 2 of 5", None)?,
        [0, 0, 0, 0, 255],
        "the light at the stack's place in the list, the label with its own index (the switcher's \"Stack N\")"
    );
    let single = Value::list(vec![
        serde_json::json!({"id":"a","label":"1","index":1,"output":"eDP-1"}),
    ]);
    assert_eq!(
        lights(single, "eDP-1", "a", "Stack 1 of 1", None)?,
        [255],
        "one output, one stack"
    );
    Ok(())
}

/// Bead stages a launcher model on the bottom group's live source: opened over an extra there, the launcher
/// must send none (the extra rejects launcher state and Bead then retires it cold, B0409), and start
/// from its memory instead; over a live launcher the model still comes first, addressed to the launcher's
/// group whatever else is open.
#[test]
fn a_launcher_opened_over_another_view_sends_it_no_launcher_model() -> Result<()> {
    use bead::wayland::{CommandContext, Remote, SceneSource, UiEvent};
    use std::sync::{Arc, Mutex};
    let h = calendar(2024, 2, 1, 1.)?;
    let memory = crate::launcher::Memory::default();
    let mut runtime = crate::reload::Runtime::new(h.session)
        .with_launcher_trigger(memory.clone())?
        .with_popout_trigger()?;
    let events = Arc::new(Mutex::new(Vec::new()));
    runtime.services(routed(&events));
    let send = |runtime: &mut crate::reload::Runtime, view: &str| -> Result<()> {
        let (reply, received) = std::sync::mpsc::sync_channel(1);
        runtime.stage(UiEvent::Remote(Arc::new(Remote {
            call: crate::commands::from_strings(
                "nacre".into(),
                "menu".into(),
                &["power".into(), String::new()],
            )?,
            reply,
            context: CommandContext {
                panel_open: true,
                panel_configured: true,
                panel_view: Some(view.into()),
                hidden: false,
            },
        })))?;
        assert!(
            received
                .recv_timeout(std::time::Duration::from_secs(1))?
                .error
                .is_none()
        );
        Ok(())
    };
    let view = |view: &str| view.to_owned();
    // The Overview holds the bottom group, open and then closed but still live.
    for open in [true, false] {
        runtime.stage(if open {
            UiEvent::PanelOpened {
                view: view("overview"),
            }
        } else {
            UiEvent::PanelClosed {
                view: view("overview"),
            }
        })?;
        events.lock().unwrap().clear();
        send(&mut runtime, "calendar")?;
        let events = events.lock().unwrap();
        assert!(
            matches!(
                events.as_slice(),
                [
                    UiEvent::ShellHidden(Some(false)),
                    UiEvent::CompanionVisibility(true)
                ]
            ),
            "no launcher model reaches the Overview: {events:?}"
        );
    }
    assert_eq!(
        memory.lock().unwrap()["launcher.engine_route"],
        Value::Text("power".into()),
        "the launcher starts from its memory"
    );
    // The launcher holds it, beside the open control centre and a popout: the model goes to the launcher alone.
    for opened in ["launcher", "control"] {
        runtime.stage(UiEvent::PanelOpened { view: view(opened) })?;
    }
    runtime.stage(UiEvent::PanelSelected("calendar".into()))?;
    events.lock().unwrap().clear();
    send(&mut runtime, "calendar")?;
    assert!(matches!(
        events.lock().unwrap().as_slice(),
        [
            UiEvent::ShellHidden(Some(false)),
            model,
            UiEvent::CompanionVisibility(true)
        ] if launcher_model(model)
    ));
    Ok(())
}
/// Interaction CPU S1: a notification count change patches the bar's badge instead of re-running the
/// bar script (it read the count and the badge text; now a shown flag and a measured binding).
#[test]
fn a_notification_count_change_reruns_no_bar_luau() -> Result<()> {
    let mut values = super::initial_models()?;
    values.extend(parity_models());
    values.insert("bar.notifications.count".into(), Value::Number(11.));
    values.insert("bar.dnd".into(), Value::Bool(false));
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.,
        },
    )?;
    settle_harness_animations(&mut h)?;
    let luau = |h: &mut Harness, key: &str, value: Value| -> Result<u64> {
        bead::core::profile::take_phases();
        h.update(BTreeMap::from([(key.to_owned(), value)]))?;
        Ok(bead::core::profile::take_phases()[1])
    };
    let mut counted = vec![luau(&mut h, "bar.notifications.count", Value::Number(12.))?];
    let texts: Vec<String> = bar_texts(&h).into_iter().map(|(text, _)| text).collect();
    assert!(
        texts.iter().any(|t| t == "12"),
        "the badge shows the new count: {texts:?}"
    );
    // A same-width count change takes Bead's cached-view path (build_stamped returns the cached view, the text is
    // patched): its Luau phase is only the computed badge and the text measure, ~0.2-0.5 ms against a re-run's
    // 3.4-9.8 ms on dev-1, and any one sample can carry an incremental GC step (0.7-1.4 ms). Medians of several.
    let mut rerun = Vec::new();
    for i in 0..11 {
        if i > 0 {
            let count = if i % 2 == 1 { 11. } else { 12. };
            counted.push(luau(
                &mut h,
                "bar.notifications.count",
                Value::Number(count),
            )?);
        }
        let title = Value::Text(format!("Window {i}"));
        rerun.push(luau(&mut h, "bead.focused_title", title)?);
    }
    let median = |mut samples: Vec<u64>| {
        samples.sort_unstable();
        samples[samples.len() / 2]
    };
    let (counted, rerun) = (median(counted), median(rerun));
    assert!(rerun > 0, "a title change re-runs the bar's Luau");
    assert!(
        counted * 4 < rerun,
        "a count change re-ran the bar's Luau: median {counted} ns against a re-run's {rerun} ns"
    );
    Ok(())
}

/// The owner's coexistence rules for every ordered pair of the dashboard, the control centre, the AI sidebar,
/// the launcher and a popout: the shell's half. Bead stacks the panels, hands the keyboard on, owns the one
/// outside-click catcher and draws the frames (its B0518 and B0519 suites; Platform's capture checks them on a
/// compositor). What the shell must do for those to hold is asserted here against the real routes and the real
/// bar runtime: every key addresses its own panel only, the shell never closes or even messages one panel
/// because another opened or closed, and it keeps the whole open set.
mod panel_pairs {
    use super::*;
    use bead::wayland::{CommandContext, Remote, SceneSource, UiEvent};
    use std::sync::{Arc, Mutex};

    /// (name, view, the key or IPC route that toggles it)
    type Panel = (
        &'static str,
        &'static str,
        (&'static str, &'static str, &'static [&'static str]),
    );
    const PANELS: [Panel; 5] = [
        (
            "dashboard",
            "dashboard-today",
            ("drawers", "toggle", &["dashboard"]),
        ),
        ("control", "control", ("drawers", "toggle", &["right"])),
        ("chat", "chat", ("drawers", "toggle", &["left"])),
        ("launcher", "launcher", ("nacre", "launcher", &[""])),
        (
            "popout",
            "calendar",
            ("nacre", "popout", &["calendar", "100"]),
        ),
    ];
    const POPOUT: &str = "calendar";

    struct Desk {
        runtime: crate::reload::Runtime,
        events: Arc<Mutex<Vec<UiEvent>>>,
        gate: Arc<crate::shell_control::Gate>,
        woken: Arc<std::sync::atomic::AtomicU32>,
        /// The popout Bead shows (its resident panel), which it reports with every command.
        popout: bool,
    }
    impl Desk {
        fn new() -> Result<Self> {
            use bead::wayland::ShellControl;
            let gate = crate::shell_control::Gate::new();
            let woken = Arc::new(std::sync::atomic::AtomicU32::new(0));
            let counter = woken.clone();
            gate.watch(Box::new(move || {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }));
            let mut runtime = crate::reload::Runtime::new(calendar(2024, 2, 1, 1.)?.session)
                .with_launcher_trigger(Default::default())?
                .with_popout_trigger()?
                .with_groups(gate.groups());
            let events = Arc::new(Mutex::new(Vec::new()));
            runtime.services(routed(&events));
            events.lock().unwrap().clear();
            Ok(Self {
                runtime,
                events,
                gate,
                woken,
                popout: false,
            })
        }
        /// What a panel's key asks for: (the view it addresses, "open" | "toggle" | "close" | "model").
        fn key(&mut self, panel: Panel) -> Result<Vec<(String, &'static str)>> {
            let (_, _, (target, method, args)) = panel;
            let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
            let call = crate::commands::from_strings(target.into(), method.into(), &args)?;
            let call = crate::commands::map_views(call)
                .map_err(|reply| format!("{:?}", reply.error.map(|error| error.message)))?;
            // Routes the command map hands straight to Bead, which resolves the view, then its app's group.
            if call.target == "bead.panel" {
                let view = call.args[0].as_str().unwrap_or_default().to_owned();
                let kind = if call.method == "toggle" {
                    "toggle"
                } else {
                    "open"
                };
                return Ok(vec![(view, kind)]);
            }
            let (reply, received) = std::sync::mpsc::sync_channel(1);
            self.events.lock().unwrap().clear();
            self.runtime.stage(UiEvent::Remote(Arc::new(Remote {
                call,
                reply,
                context: CommandContext {
                    panel_open: self.popout,
                    panel_configured: true,
                    panel_view: Some(POPOUT.into()),
                    hidden: false,
                },
            })))?;
            let reply = received.recv_timeout(std::time::Duration::from_secs(1))?;
            assert!(reply.error.is_none(), "{:?}", reply.error);
            let events = std::mem::take(&mut *self.events.lock().unwrap());
            Ok(events.into_iter().filter_map(effect).collect())
        }
        /// What Bead tells the bar once the panel is open or closed.
        fn bead(&mut self, panel: Panel, open: bool) -> Result<()> {
            let view = panel.1.to_owned();
            let event = match (panel.0 == "popout", open) {
                (true, true) => UiEvent::PanelSelected(view),
                (true, false) => UiEvent::PanelDismissed,
                (false, true) => UiEvent::PanelOpened { view },
                (false, false) => UiEvent::PanelClosed { view },
            };
            if panel.0 == "popout" {
                self.popout = open;
            }
            use bead::wayland::ShellControl;
            let before = (
                self.woken.load(std::sync::atomic::Ordering::SeqCst),
                self.gate.decoration_variant(),
            );
            self.events.lock().unwrap().clear();
            let scene = self.runtime.stage(event)?;
            // Rule 6, the shell's half: a panel opening or closing redraws no bar, wakes no frame watcher,
            // changes no frame art and sends no panel anything.
            assert!(scene.is_none(), "{}: the bar redrew", panel.0);
            let after = (
                self.woken.load(std::sync::atomic::Ordering::SeqCst),
                self.gate.decoration_variant(),
            );
            assert_eq!(before, after, "{}: the frame was rebuilt", panel.0);
            let sent = std::mem::take(&mut *self.events.lock().unwrap());
            assert!(sent.is_empty(), "{}: the shell sent {sent:?}", panel.0);
            Ok(())
        }
        fn open_groups(&self) -> Vec<String> {
            let mut open = self.gate.groups().open();
            open.sort();
            open
        }
    }
    /// The view an event addresses and what it asks of it; `None` for events that address no panel.
    fn effect(event: UiEvent) -> Option<(String, &'static str)> {
        Some(match event {
            UiEvent::CompanionSelect { view, toggle, .. } => {
                (view, if toggle { "toggle" } else { "open" })
            }
            UiEvent::CompanionView { view, event } => match *event {
                UiEvent::CompanionVisibility(false) => (view, "close"),
                UiEvent::CompanionModel(_) => (view, "model"),
                other => panic!("{view}: {other:?}"),
            },
            // Unaddressed transactions are the resident panel's: Bead opens its default view (the launcher, in
            // its own group) and closes only the popout.
            UiEvent::CompanionVisibility(true) => ("launcher".into(), "open"),
            UiEvent::CompanionVisibility(false) => (POPOUT.into(), "close"),
            UiEvent::CompanionModel(_) => (POPOUT.into(), "model"),
            UiEvent::ShellHidden(Some(false)) => return None,
            other => panic!("unexpected {other:?}"),
        })
    }

    #[test]
    fn every_ordered_pair_of_panels_coexists() -> Result<()> {
        // Each app has its own group; the popout stays in Bead's one resident panel.
        let apps: Vec<_> = PANELS
            .iter()
            .map(|panel| crate::popouts::panel_app(panel.1))
            .collect();
        assert_eq!(
            apps,
            [
                Some("dashboard"),
                Some("control"),
                Some("chat"),
                Some("bottom"),
                None
            ]
        );
        for a in PANELS {
            for b in PANELS.into_iter().filter(|b| b.0 != a.0) {
                let pair = format!("{} then {}", a.0, b.0);
                let groups = |open: &[Panel]| {
                    let mut views: Vec<String> = open
                        .iter()
                        .filter(|panel| panel.0 != "popout")
                        .map(|panel| panel.1.to_owned())
                        .collect();
                    views.sort();
                    views
                };
                let mut desk = Desk::new()?;
                // Open A, then B: each key addresses its own view only, and never closes anything.
                for (panel, open) in [(a, vec![a]), (b, vec![a, b])] {
                    let asked = desk.key(panel)?;
                    assert!(!asked.is_empty(), "{pair}: {} asked nothing", panel.0);
                    for (view, kind) in &asked {
                        assert_eq!(view, panel.1, "{pair}: {} addressed {view}", panel.0);
                        assert_ne!(*kind, "close", "{pair}: {} closed {view}", panel.0);
                    }
                    desk.bead(panel, true)?;
                    // Rules 1 and 5: A stays open beside B, panel or popout.
                    assert_eq!(desk.open_groups(), groups(&open), "{pair}");
                    assert_eq!(desk.popout, open.iter().any(|p| p.0 == "popout"), "{pair}");
                }
                // Rule 2: Escape closes the focused panel, B, in Bead; the shell keeps A and sends nothing.
                desk.bead(b, false)?;
                assert_eq!(desk.open_groups(), groups(&[a]), "{pair}: Escape on B");
                desk.bead(b, true)?;
                // Rule 4: A's key closes A only (a toggle of its own view, or its own close).
                let asked = desk.key(a)?;
                assert!(!asked.is_empty(), "{pair}: A's key asked nothing");
                for (view, kind) in &asked {
                    assert_eq!(view, a.1, "{pair}: A's key addressed {view}");
                    assert!(
                        matches!(*kind, "toggle" | "close"),
                        "{pair}: A's key asked {kind}"
                    );
                }
                desk.bead(a, false)?;
                assert_eq!(desk.open_groups(), groups(&[b]), "{pair}: A's key");
                desk.bead(a, true)?;
                // Rule 3: one outside press closes both in Bead; the shell follows and reopens neither.
                desk.bead(a, false)?;
                desk.bead(b, false)?;
                assert!(desk.open_groups().is_empty() && !desk.popout, "{pair}");
                // `nacre close` asks for every open panel, each by its own address.
                desk.bead(a, true)?;
                desk.bead(b, true)?;
                let mut closed: Vec<String> = desk
                    .key(("close", "", ("nacre", "close", &[])))?
                    .into_iter()
                    .map(|(view, kind)| {
                        assert_eq!(kind, "close", "{pair}");
                        view
                    })
                    .collect();
                closed.sort();
                let mut expected = groups(&[a, b]);
                expected.push(POPOUT.into());
                expected.sort();
                assert_eq!(closed, expected, "{pair}: nacre close");
            }
        }
        Ok(())
    }

    /// B0521: windows are the compositor's. With each app a window, the dashboard key asks Bead for nothing (it
    /// focuses the window), the launcher key hands the launcher window its route and never closes it, `nacre close`
    /// closes only the popout, and a view switch inside a window (Bead's close of one view, then the form, marked
    /// `switched`, and the open of another: B0549, B0554) keeps all of that.
    #[test]
    fn windows_keep_out_of_the_docked_rules() -> Result<()> {
        let mut desk = Desk::new()?;
        for panel in PANELS {
            if panel.0 != "popout" {
                let (view, window, switched) = (panel.1.to_owned(), true, false);
                let form = UiEvent::PanelForm {
                    view,
                    window,
                    switched,
                };
                assert!(desk.runtime.stage(form)?.is_none());
            }
            desk.bead(panel, true)?;
        }
        assert!(desk.open_groups().is_empty() && desk.popout);
        let [dashboard, _, _, launcher, _] = PANELS;
        let keys = |desk: &mut Desk| -> Result<()> {
            assert_eq!(desk.key(dashboard)?, []);
            let launcher_key = desk.key(launcher)?;
            assert_eq!(launcher_key, [("launcher".to_owned(), "model")]);
            // Super+K's keybindings switch the launcher window to them, not to the launcher's Home.
            let keybindings: Panel = (
                "keybindings",
                "keybindings",
                ("nacre", "menu", &["learn.shortcuts", ""]),
            );
            let shown = desk.key(keybindings)?;
            assert_eq!(shown, [("keybindings".to_owned(), "open")]);
            let close = desk.key(("close", "", ("nacre", "close", &[])))?;
            assert_eq!(close, [(POPOUT.to_owned(), "close")]);
            Ok(())
        };
        keys(&mut desk)?;
        // A tab inside the dashboard window, as Bead B0549 and B0554 tell it.
        let switch = |desk: &mut Desk, from: &str, to: &str| -> Result<()> {
            let (view, window, switched) = (to.to_owned(), true, true);
            for event in [
                UiEvent::PanelClosed { view: from.into() },
                UiEvent::PanelForm {
                    view,
                    window,
                    switched,
                },
                UiEvent::PanelOpened { view: to.into() },
            ] {
                assert!(desk.runtime.stage(event)?.is_none());
            }
            Ok(())
        };
        switch(&mut desk, dashboard.1, "dashboard-media")?;
        keys(&mut desk)?;
        // A window restarting in place on another view is no popout opening (Bead B0550 sends no PanelSelected for
        // it), so Super+Ctrl+D still finds the newest docked panel.
        let [_, control, _, _, popout] = PANELS;
        desk.bead(popout, false)?;
        let (view, window, switched) = (control.1.to_owned(), false, false);
        let dock = UiEvent::PanelForm {
            view,
            window,
            switched,
        };
        assert!(desk.runtime.stage(dock)?.is_none());
        let newest = |desk: &Desk| desk.gate.groups().newest_docked();
        assert_eq!(newest(&desk).as_deref(), Some("control"));
        switch(&mut desk, "dashboard-media", "dashboard-weather")?;
        assert_eq!(newest(&desk).as_deref(), Some("control"));
        assert!(desk.gate.groups().window("dashboard"));
        Ok(())
    }
}

/// A value the bar shows changes on a timer or a daemon event: the bar patches it into its cached scene (no Luau
/// run, no layout), and the patched scene is the scene a fresh bar builds from the new values. A Luau run is told by
/// its thread CPU time beside a real re-run of the same bar (a Do Not Disturb flip, which the view reads).
#[test]
fn volatile_bar_values_patch_into_the_scene_a_fresh_bar_builds() -> Result<()> {
    let text = |value: &str| Value::Text(value.into());
    // (case, percentages shown, clock style, store, next value)
    #[rustfmt::skip]
    let cases = [
        ("clock tick", false, "time", "bead.desktop.clock", text("11:03")),
        ("clock tick, tens", false, "time", "bead.desktop.clock", text("11:10")),
        ("clock tick, with date", false, "time+date", "bead.desktop.clock", text("11:03")),
        ("clock second", false, "seconds", "bead.desktop.clock.seconds", text("11:02:08")),
        ("volume glyph", false, "time", "bead.desktop.audio", text("volume_down")),
        ("volume level, hidden", false, "time", "bead.desktop.audio.label", text("46%")),
        ("volume level, shown", true, "time", "bead.desktop.audio.label", text("46%")),
        ("network glyph", false, "time", "bead.desktop.network", text("wifi_off")),
        ("bluetooth glyph", false, "time", "bead.desktop.bluetooth", text("bluetooth_disabled")),
        ("headset level, hidden", false, "time", "bead.desktop.bluetooth.value", text("71")),
        ("notification count", false, "time", "bar.notifications.count", Value::Number(16.)),
    ];
    let mut misses = Vec::new();
    for (case, percent, style, key, next) in cases {
        let mut document: serde_json::Value =
            serde_json::from_str(include_str!("../tests/widgets-default.json"))?;
        document["hosts"]["top_bar"]["instances"][10]["style"] = style.into();
        let mut values = super::initial_models()?;
        values.extend(parity_models());
        values.extend(BTreeMap::from([
            ("widgets.layout".into(), Value::list(vec![document])),
            ("bead.desktop.clock.seconds".into(), text("11:02:07")),
            ("bead.desktop.clock.date".into(), text("2026-12-22")),
            ("bead.desktop.audio".into(), text("volume_up")),
            ("bead.desktop.audio.label".into(), text("45%")),
            ("bead.desktop.bluetooth".into(), text("bluetooth_connected")),
            ("bead.desktop.bluetooth.value".into(), text("72")),
            ("bar.status.percent".into(), Value::Bool(percent)),
        ]));
        let load = |values: BTreeMap<String, Value>| -> Result<Harness> {
            let mut h = Harness::load(
                &root(),
                Path::new("bar/main.luau"),
                &root().join("palette.json"),
                values,
                Config {
                    width: 1920,
                    height: 50,
                    scale: 1.,
                },
            )?;
            settle_harness_animations(&mut h)?;
            Ok(h)
        };
        let mut h = load(values.clone())?;
        let before = serde_json::to_value(&h.scene().primitives)?;
        let luau = |h: &mut Harness, key: &str, value: Value| -> Result<u64> {
            bead::core::profile::take_phases();
            h.update(BTreeMap::from([(key.into(), value)]))?;
            Ok(bead::core::profile::take_phases()[1])
        };
        luau(&mut h, "bar.dnd", Value::Bool(true))?;
        let rerun = luau(&mut h, "bar.dnd", Value::Bool(false))?;
        let layouts = h.counters().layouts;
        let spent = luau(&mut h, key, next.clone())?;
        let ran = h.counters().layouts - layouts;
        values.insert(key.into(), next);
        let patched = serde_json::to_value(&h.scene().primitives)?;
        let fresh = serde_json::to_value(&load(values)?.scene().primitives)?;
        // `changed` is false only where the value is not drawn (a hidden percentage).
        let line = format!(
            "{case}: luau_us={} rerun_us={} layouts={ran} same_as_fresh={} changed={}",
            spent / 1000,
            rerun / 1000,
            patched == fresh,
            patched != before
        );
        eprintln!("BAR_PATCH {line}");
        if spent * 4 > rerun || ran != 0 || patched != fresh {
            misses.push(line);
        }
    }
    assert!(misses.is_empty(), "{misses:#?}");
    Ok(())
}

/// A machine without a battery (the daemon reports none: an empty glyph) has no battery module on the bar; an
/// unknown reading keeps it.
#[test]
fn a_machine_without_a_battery_has_no_battery_module_on_the_bar() -> Result<()> {
    let shown = |glyph: &str| -> Result<bool> {
        let mut values = super::initial_models()?;
        values.extend(parity_models());
        values.insert("bead.desktop.battery".into(), Value::Text(glyph.into()));
        let mut h = Harness::load(
            &root(),
            Path::new("bar/main.luau"),
            &root().join("palette.json"),
            values,
            Config {
                width: 1920,
                height: 50,
                scale: 1.,
            },
        )?;
        settle_harness_animations(&mut h)?;
        Ok(h.session
            .view_nodes()
            .iter()
            .any(|node| node.label == "Open battery status"))
    };
    assert!(shown("battery_unknown")?);
    assert!(shown("battery_full")?);
    assert!(!shown("")?);
    // A running bar follows the glyph both ways.
    let mut values = super::initial_models()?;
    values.extend(parity_models());
    let mut h = Harness::load(
        &root(),
        Path::new("bar/main.luau"),
        &root().join("palette.json"),
        values,
        Config {
            width: 1920,
            height: 50,
            scale: 1.,
        },
    )?;
    for (glyph, there) in [("battery_full", true), ("", false), ("battery_full", true)] {
        h.update(BTreeMap::from([(
            "bead.desktop.battery".into(),
            Value::Text(glyph.into()),
        )]))?;
        settle_harness_animations(&mut h)?;
        let shown = h
            .session
            .view_nodes()
            .iter()
            .any(|node| node.label == "Open battery status");
        assert_eq!(shown, there, "{glyph:?}");
    }
    Ok(())
}
