// SPDX-License-Identifier: GPL-3.0-only
use super::tests::{fixture, root};
use super::*;
use bead_test::{Config, Harness, Result, source::FakeSource};

#[test]
fn today_companion_fallback_surface_matches_joined_frame_geometry() -> Result<()> {
    use bead::render::{Palette, Primitive};
    use bead::wayland::{SceneSource, UiEvent};

    let palette_path = root().join("palette.json");
    let colors = Arc::new(Palette::read(&palette_path)?);
    let harness = Harness::load(
        &root(),
        Path::new("dashboard/today/main.luau"),
        &palette_path,
        BTreeMap::new(),
        Config {
            width: 1048,
            height: 714,
            scale: 1.5,
        },
    )?;
    let dashboard = Dashboard::new(
        Page::Today,
        Arc::new(FakeSource::new(fixture("calendar"))?),
        None,
        true,
    );
    let mut runtime = crate::reload::Runtime::new(harness.session)
        .with_dashboard_view(dashboard)?
        .with_frame(
            crate::placement::Attachment::Attached(bead::core::Edge::Top),
            &colors,
        )?;
    let prepared = runtime
        .stage(UiEvent::Reload)?
        .ok_or("decorated Today runtime should produce its first scene")?;
    let spec = super::spec(
        Page::Today,
        Arc::new(palette_path),
        colors,
        Choice {
            client: None,
            fixtures: None,
            prefs: None,
        },
        Arc::new(std::sync::OnceLock::new()),
        false,
    )?;

    let fallback = &spec.fallback;
    assert_eq!(fallback.width, prepared.width);
    assert_eq!(fallback.bounds, prepared.bounds);
    assert_eq!(fallback.offset, prepared.offset);
    let fallback_surface_height = fallback.bounds.y + fallback.bounds.h + fallback.offset.1;
    let prepared_surface_height = prepared.bounds.y + prepared.bounds.h + prepared.offset.1;
    assert_eq!(fallback_surface_height, prepared_surface_height);
    let fallback_body = fallback
        .primitives
        .iter()
        .find_map(|primitive| match primitive {
            Primitive::Rounded { rect, .. } if rect.x == 0. && rect.y == 0. => Some(*rect),
            _ => None,
        });
    assert_eq!(fallback_body, Some(crate::placement::body(&prepared)));
    assert_eq!(fallback_surface_height, 714.);
    assert_eq!(crate::placement::body(&prepared).h, 650.);
    Ok(())
}

/// B0521/B0534 on the host side: told before its first transaction that it opens as a window, the view's first scene
/// is already its window form at the window's size, with none of the docked chrome (fillets, the pearl border); a
/// detach answers with that layout too, a resize follows, only the compositor closes it, and docking back restores
/// the docked form and its chrome.
#[test]
fn a_window_lays_out_in_its_form_without_the_docked_chrome() -> Result<()> {
    use bead::core::Value;
    use bead::render::{Palette, Primitive, Scene};
    use bead::wayland::{SceneSource, UiEvent};
    let palette_path = root().join("palette.json");
    let colors = Palette::read(&palette_path)?;
    let today = || -> Result<crate::reload::Runtime> {
        let harness = Harness::load(
            &root(),
            Path::new("dashboard/today/main.luau"),
            &palette_path,
            BTreeMap::new(),
            Config {
                width: 1048,
                height: 714,
                scale: 1.,
            },
        )?;
        let source = Arc::new(FakeSource::new(fixture("calendar"))?);
        let dashboard = Dashboard::new(Page::Today, source, None, true);
        crate::reload::Runtime::new(harness.session)
            .with_dashboard_view(dashboard)?
            .with_frame(
                crate::placement::Attachment::Attached(bead::core::Edge::Top),
                &colors,
            )
    };
    let chrome = |scene: &Scene| {
        let piece = |p: &Primitive| matches!(p, Primitive::Image { path, .. } if path.to_string_lossy().starts_with("@pearl-edge-"));
        scene.motion.as_ref().is_some_and(|m| !m.parts.is_empty())
            || scene.primitives.iter().any(piece)
    };
    let form = |runtime: &crate::reload::Runtime| {
        ["view.form", "view.width", "view.height"]
            .map(|key| runtime.session.stores.get(key).cloned())
    };
    let window = |width: f64, height: f64| {
        [
            Some(Value::Text("window".into())),
            Some(Value::Number(width)),
            Some(Value::Number(height)),
        ]
    };
    let docked = [
        Some(Value::Text("docked".into())),
        Some(Value::Number(0.)),
        Some(Value::Number(0.)),
    ];
    let stage = |runtime: &mut crate::reload::Runtime, event: UiEvent| -> Result<Option<Scene>> {
        let scene = runtime.stage(event)?;
        if let Some(scene) = &scene {
            runtime.commit();
            assert!(!scene.primitives.is_empty());
        }
        Ok(scene)
    };
    let close = || UiEvent::Model(BTreeMap::from([("panel.open".into(), Value::Bool(false))]));
    let open = |runtime: &crate::reload::Runtime| runtime.session.stores.get("panel.open").cloned();

    // Opened as a window: Bead's open viewport is the window's size.
    let mut opened = today()?;
    opened.viewport(800, 600);
    opened.panel_form(true);
    let scene = stage(&mut opened, UiEvent::Reload)?.ok_or("no first scene")?;
    assert_eq!(form(&opened), window(800., 600.));
    assert!(!chrome(&scene), "a window has no docked chrome");

    // Docked first, then detached: the answer to the detach is the window's layout.
    let mut detached = today()?;
    detached.viewport(1920, 1200);
    let scene = stage(&mut detached, UiEvent::Reload)?.ok_or("no first scene")?;
    assert_eq!(form(&detached), docked);
    assert!(chrome(&scene), "docked, the frame's chrome is drawn");
    detached.viewport(900, 700);
    let scene = stage(&mut detached, UiEvent::PanelDetached(true))?.ok_or("no answer")?;
    assert_eq!(form(&detached), window(900., 700.));
    assert!(!chrome(&scene));
    detached.viewport(1000, 760);
    stage(&mut detached, UiEvent::Relayout)?;
    assert_eq!(form(&detached), window(1000., 760.));
    // Esc, a launch or a close rule never blanks the window.
    stage(&mut detached, close())?;
    assert_eq!(open(&detached), Some(Value::Bool(true)));
    // Docked again (Bead: the output's viewport, then the dock), the view closes as it always did.
    detached.viewport(1920, 1200);
    let scene = stage(&mut detached, UiEvent::PanelDetached(false))?.ok_or("no dock")?;
    assert_eq!(form(&detached), docked);
    assert!(chrome(&scene));
    stage(&mut detached, close())?;
    assert_eq!(open(&detached), Some(Value::Bool(false)));
    Ok(())
}

#[test]
fn today_wallpaper_transport_buttons_fill_and_center_in_the_pill() -> Result<()> {
    use bead::render::Primitive;

    let palette = root().join("palette.json");
    for scale in [1., 1.5] {
        let mut h = Harness::load(
            &root(),
            Path::new("dashboard/today/main.luau"),
            &palette,
            BTreeMap::new(),
            Config {
                width: 1048,
                height: 714,
                scale,
            },
        )?;
        let dashboard = Dashboard::new(
            Page::Today,
            Arc::new(FakeSource::new(fixture("calendar"))?),
            None,
            true,
        );
        let mut values = dashboard.project_with_stores(&h.session.stores);
        for key in [
            "dashboard.can_wallpaper_previous",
            "dashboard.can_wallpaper_pause",
            "dashboard.can_wallpaper_next",
        ] {
            values.insert(key.into(), Value::Bool(true));
        }
        values.insert("dashboard.wallpaper_dynamic".into(), Value::Bool(true));
        values.insert("dashboard.wallpaper_paused".into(), Value::Bool(false));
        let scene = h.session.update_model(values)?.ok_or("Today scene")?;
        h.session.commit(scene.clone());
        let rect = |id: &str| {
            h.session
                .view_nodes()
                .iter()
                .find(|node| node.id == id || node.id.ends_with(&format!(".{id}")))
                .map(|node| bead::ui::rect(&node.draw))
                .unwrap_or_else(|| panic!("missing node {id}"))
        };
        // Passive containers have no input node; inspect the actual pill paint.
        let pill = scene
            .primitives
            .iter()
            .find_map(|primitive| match primitive {
                Primitive::Rounded { rect, .. } if rect.w == 228. && rect.h == 38. => Some(*rect),
                _ => None,
            })
            .expect("default token wallpaper pill paint");
        for id in ["wallpaper-previous", "wallpaper-pause", "wallpaper-next"] {
            let button = rect(id);
            assert_eq!(
                (button.y, button.h),
                (pill.y, pill.h),
                "{id} fills pill height at scale {scale}"
            );
        }
        for (glyph, id) in [
            ("chevron_left", "wallpaper-previous"),
            ("pause", "wallpaper-pause"),
            ("chevron_right", "wallpaper-next"),
        ] {
            let button = rect(id);
            let icon = scene
                .primitives
                .iter()
                .find_map(|primitive| match primitive {
                    Primitive::Text { text, rect, .. }
                        if text == glyph && rect.x >= button.x && rect.x < button.x + button.w =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing glyph {glyph}"));
            assert!(
                (icon.x + icon.w / 2. - (button.x + button.w / 2.)).abs() <= 1.,
                "{glyph} is horizontally centered at scale {scale}"
            );
            assert!(
                (icon.y + icon.h / 2. - (button.y + button.h / 2.)).abs() <= 1.,
                "{glyph} is vertically centered at scale {scale}"
            );
        }
    }
    Ok(())
}

#[test]
fn today_projects_host_storage_and_releases_overview_sources_and_poster() -> Result<()> {
    use nacre_protocol::wallpaper::{ActiveWallpaper, WallpaperFileIdentity};
    let dir = std::env::temp_dir().join(format!("bead-today-poster-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let image_path = dir.join("poster.png");
    image::RgbaImage::from_pixel(32, 32, image::Rgba([80, 130, 180, 255])).save(&image_path)?;
    let mut pair: ActiveWallpaper = serde_json::from_value(
        json!({"revision":1,"palette_revision":1,
        "path":image_path,"file_identity":{"device":"1","inode":"2","size":4,"mtime_sec":0,"mtime_nsec":0,"ctime_sec":0,"ctime_nsec":0},
        "presentation":"crop","palette":{"mode":"dark","colours":{"background":"#000000","onSurface":"#ffffff","primary":"#112233"}}}),
    )?;
    pair.file_identity = WallpaperFileIdentity::from_metadata(&std::fs::metadata(&image_path)?);
    pair.presentation = nacre_protocol::wallpaper::Presentation::Fit;
    let wallpaper = Arc::new(FakeSource::new(
        json!({"available":true,"stale":false,"revision":1,
        "current":pair,"outputs":{"fixture":pair}}),
    )?);
    let mut system_data = fixture("system");
    system_data["host"] =
        json!({"user":"Fixture user","os":"Fixture Linux","kernel":"6.10","uptime_s":3660});
    let system = Arc::new(FakeSource::new(system_data)?);
    let updates = Arc::new(FakeSource::new(fixture("updates"))?);
    let dashboard = Dashboard::new(
        Page::Today,
        Arc::new(FakeSource::new(fixture("calendar"))?),
        None,
        true,
    )
    .with_overview(
        Some(system.clone()),
        Some(wallpaper.clone()),
        Some(updates.clone()),
    );
    let mut h = Harness::load(
        &root(),
        Path::new("dashboard/today/main.luau"),
        &root().join("palette.json"),
        BTreeMap::new(),
        Config {
            width: 1048,
            height: 714,
            scale: 1.5,
        },
    )?;
    dashboard.set_raster_scale(1.5);
    let values = dashboard.project_with_stores(&h.session.stores);
    assert_eq!(
        values["dashboard.wallpaper"],
        Value::Bool(false),
        "first projection returns the layout without waiting for image decoding"
    );
    let finish = |stores: &bead::core::Stores| {
        dashboard
            .poster_job
            .borrow_mut()
            .as_mut()
            .unwrap()
            .thread
            .take()
            .unwrap()
            .join()
            .unwrap();
        dashboard.project_with_stores(stores)
    };
    let values = finish(&h.session.stores);
    assert_eq!(values["dashboard.wallpaper"], Value::Bool(true));
    let held = dashboard.poster.borrow();
    let poster = held.as_ref().unwrap();
    assert_eq!(
        (poster.1, poster.2),
        (1410, 384),
        "decode at the effective raster scale"
    );
    assert_eq!(
        poster.0.presentation,
        nacre_protocol::wallpaper::Presentation::Fit
    );
    let pixels = image::load_from_memory(poster.3.as_ref().unwrap())?.to_rgba8();
    assert_eq!(
        pixels.get_pixel(0, 0).0,
        [80, 130, 180, 255],
        "the hero crops a square poster instead of inheriting desktop fit letterboxing"
    );
    drop(held);
    let Value::List(host) = &values["dashboard.host"] else {
        panic!("host rows")
    };
    assert!(host.iter().any(|row| row["text"] == "Fixture Linux"));
    let Value::List(gauges) = &values["dashboard.gauges"] else {
        panic!("gauges")
    };
    assert_eq!(gauges[2]["id"], "storage");
    assert_eq!(gauges[2]["label"], "Storage");
    let mut visible = values.clone();
    visible.insert("dashboard.wallpaper".into(), Value::Bool(false));
    let scene = h.session.update_model(visible)?.ok_or("Today projection")?;
    let text_y = |wanted: &str| {
        scene
            .primitives
            .iter()
            .find_map(|p| match p {
                bead::render::Primitive::Text { text, rect, .. } if text == wanted => Some(rect.y),
                _ => None,
            })
            .expect("host text in layout")
    };
    let Value::Text(update_text) = &values["dashboard.updates"] else {
        panic!("updates text")
    };
    assert!(
        text_y(update_text) < text_y("6.10"),
        "updates precede the kernel in the QML host card"
    );

    let bytes = Arc::downgrade(
        dashboard
            .poster
            .borrow()
            .as_ref()
            .unwrap()
            .3
            .as_ref()
            .unwrap(),
    );
    dashboard.project_with_stores(&h.session.stores);
    assert_eq!(
        bytes.strong_count(),
        1,
        "repeat projection reuses the bounded poster"
    );
    wallpaper.disconnect()?;
    assert_eq!(
        dashboard.project_with_stores(&h.session.stores)["dashboard.wallpaper"],
        Value::Bool(false)
    );
    assert!(bytes.upgrade().is_none(), "disconnect releases the poster");
    wallpaper.publish((*wallpaper.snapshot().data).clone())?;
    dashboard.project_with_stores(&h.session.stores);
    finish(&h.session.stores);
    let closing = Arc::downgrade(
        dashboard
            .poster
            .borrow()
            .as_ref()
            .unwrap()
            .3
            .as_ref()
            .unwrap(),
    );
    let closed = bead::core::Stores::default()
        .reconcile(&BTreeMap::from([("panel.open".into(), Value::Bool(false))]))?;
    assert_eq!(
        dashboard.project_with_stores(&closed)["dashboard.wallpaper"],
        Value::Bool(true),
        "the ready poster remains visible during the closing reveal"
    );
    drop(dashboard);
    assert!(
        closing.upgrade().is_none(),
        "closing releases a connected poster"
    );
    assert_eq!(Arc::strong_count(&system), 1);
    assert_eq!(Arc::strong_count(&wallpaper), 1);
    assert_eq!(Arc::strong_count(&updates), 1);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn unavailable_wallpaper_keeps_an_in_flight_poster_receiver() -> Result<()> {
    let dashboard = Dashboard::new(
        Page::Today,
        Arc::new(FakeSource::new(fixture("calendar"))?),
        None,
        true,
    );
    let (_send, result) = std::sync::mpsc::channel();
    *dashboard.poster_job.borrow_mut() = Some(PosterJob {
        result,
        thread: None,
    });
    let mut out = BTreeMap::new();
    dashboard.project_wallpaper(&bead::core::Stores::default(), &mut out);
    assert_eq!(out["dashboard.wallpaper"], Value::Bool(false));
    assert!(
        dashboard.poster_job.borrow().is_some(),
        "an empty receiver must stay pending when the source or geometry disappears"
    );
    Ok(())
}

/// The 1 Hz `dashboard.system` and the player wake a hidden Today page for nothing: no
/// projection, no Model stage. Showing it stages once with the latest reading. Open, a sample
/// that moves no shown digit (the listing's disk bytes, a few memory pages, CPU tenths) wakes nothing.
/// A reopened Today first sees the system topic's idle reset (published when its last subscriber left:
/// unavailable, no error, no host), then the first sample. The idle state must not drop the host card, or every
/// open re-runs the page twice and the card flickers out and back (Platform's rig, 2026-11-30).
#[test]
fn an_idle_system_topic_keeps_the_host_card() -> Result<()> {
    let mut data = fixture("system");
    data["host"] =
        json!({"user":"Fixture user","os":"Fixture Linux","kernel":"6.10","uptime_s":3660});
    let system = Arc::new(FakeSource::new(data)?);
    let dashboard = Dashboard::new(
        Page::Today,
        Arc::new(FakeSource::new(fixture("calendar"))?),
        None,
        true,
    )
    .with_now(|| 1709193600000)
    .with_overview(Some(system.clone() as Arc<dyn Source>), None, None);
    let Value::List(host) = &dashboard.project()["dashboard.host"] else {
        panic!("host rows")
    };
    assert!(!host.is_empty(), "the fixture has a host block");
    let mut idle = fixture("system");
    idle["health"] = json!({"available": false, "stale": false});
    idle.as_object_mut().expect("system object").remove("host");
    system.publish(idle)?;
    let projected = dashboard.project();
    assert!(
        !projected.contains_key("dashboard.host"),
        "the idle reset keeps the shown host card: {:?}",
        projected.get("dashboard.host")
    );
    Ok(())
}

/// The uptime's minute tick patches one bound text: no Luau, no layout. In the row text it re-ran the
/// page on every open a minute or more after the last, prewarmed or not (first open, 2026-12-02).
/// A playing track's progress arc is bound the same way.
#[test]
fn an_uptime_minute_patches_the_today_host_card() -> Result<()> {
    static NOW: AtomicU64 = AtomicU64::new(1_800_000_000_000);
    let mut data = fixture("system");
    data["host"] = json!({"os":"Fixture Linux","kernel":"6.10","boot_ms":1_799_996_340_000_u64});
    let mut player = fixture("player");
    player["players"]["items"]["player-1"]["position_updated_ms"] = json!(1_800_000_000_000_u64);
    let dashboard = Dashboard::new(
        Page::Today,
        Arc::new(FakeSource::new(fixture("calendar"))?),
        None,
        true,
    )
    .with_now(|| NOW.load(Ordering::Relaxed))
    .with_player(Some(Arc::new(FakeSource::new(player)?)))
    .with_overview(Some(Arc::new(FakeSource::new(data)?)), None, None);
    let mut h = Harness::load(
        &root(),
        Path::new("dashboard/today/main.luau"),
        &root().join("palette.json"),
        BTreeMap::new(),
        Config {
            width: 1048,
            height: 714,
            scale: 1.5,
        },
    )?;
    let shows = |h: &mut Harness, wanted: &str, sweep: f32| -> Result<bool> {
        use bead::render::Primitive;
        let values = dashboard.project_with_stores(&h.session.stores);
        let scene = h.session.update_model(values)?.ok_or("Today projection")?;
        h.session.commit(scene.clone());
        let shown = |p: &Primitive| matches!(p, Primitive::Text { text, .. } if text == wanted);
        let swept = |p: &Primitive| match p {
            Primitive::Arc { sweep_angle, .. } => (sweep_angle - sweep).abs() < 0.01,
            _ => false,
        };
        Ok(scene.primitives.iter().any(shown) && scene.primitives.iter().any(swept))
    };
    // 42 s into the 180 s fixture track, then a minute later.
    assert!(
        shows(&mut h, "Up 1h 1m", 84.)?,
        "the card shows the uptime and progress"
    );
    NOW.fetch_add(60_000, Ordering::Relaxed);
    let layouts = h.counters().layouts;
    assert!(
        shows(&mut h, "Up 1h 2m", 204.)?,
        "the tick reaches the card and the arc"
    );
    assert_eq!(
        h.counters().layouts,
        layouts,
        "the tick takes the patch path: no layout"
    );
    Ok(())
}

#[test]
fn today_stages_system_samples_only_while_open_and_only_when_a_shown_reading_moves() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::sync::{atomic::Ordering, mpsc};
    let sample = |cpu: f64, memory: u64, disk: u64| {
        let mut data = fixture("system");
        data["cpu_percent"] = json!(cpu);
        data["memory"] = json!({"used": memory, "total": 16u64 << 30});
        data["disks"]["items"]["disk-main"]["used"] = json!(disk);
        data
    };
    let system = Arc::new(FakeSource::new(sample(5., 6 << 30, 50 << 30))?);
    let player = Arc::new(FakeSource::new(fixture("player"))?);
    let mut h = Harness::load(
        &root(),
        Path::new("dashboard/today/main.luau"),
        &root().join("palette.json"),
        BTreeMap::new(),
        Config {
            width: 1048,
            height: 714,
            scale: 1.,
        },
    )?;
    h.session
        .stores
        .commit(BTreeMap::from([("panel.open".into(), Value::Bool(false))]))?;
    let dashboard = Dashboard::new(
        Page::Today,
        Arc::new(FakeSource::new(fixture("calendar"))?),
        None,
        true,
    )
    .with_now(|| 1709193600000)
    .with_player(Some(player.clone() as Arc<dyn Source>))
    .with_overview(Some(system.clone() as Arc<dyn Source>), None, None);
    let (projections, _) = dashboard.test_projection_counters();
    let mut runtime = crate::reload::Runtime::new(h.session).with_dashboard_view(dashboard)?;
    let (tx, rx) = mpsc::channel();
    runtime.services(Box::new(move |event| {
        let _ = tx.send(event);
    }));
    if let Some(scene) = runtime.stage(UiEvent::Reload)? {
        runtime.session.commit(scene);
    }
    let hidden = projections.load(Ordering::Relaxed);
    for n in 1..=10u64 {
        system.publish(sample(
            5. + n as f64,
            (6 << 30) + n * 4096,
            (50 << 30) + n * 8192,
        ))?;
        let mut playing = fixture("player");
        playing["players"]["items"]["player-1"]["position_ms"] = json!(42_000 + n * 1000);
        player.publish(playing)?;
    }
    assert!(rx.try_recv().is_err(), "hidden: no wake, so no Model stage");
    assert_eq!(
        projections.load(Ordering::Relaxed),
        hidden,
        "hidden: no projection"
    );
    let cpu = |runtime: &crate::reload::Runtime| match runtime
        .session
        .stores
        .get("dashboard.gauge.cpu.value")
    {
        Some(Value::Text(value)) => json!(value),
        _ => Json::Null,
    };
    let scene = runtime
        .stage(UiEvent::PanelVisibility(true))?
        .ok_or("showing stages")?;
    runtime.session.commit(scene);
    assert_eq!(
        cpu(&runtime),
        json!("15%"),
        "one catch-up with the latest sample"
    );
    let projected = projections.load(Ordering::Relaxed);
    system.publish(sample(15.2, (6 << 30) + 99 * 4096, (50 << 30) + 99 * 8192))?;
    assert!(
        rx.recv_timeout(std::time::Duration::from_millis(200))
            .is_err(),
        "open: a sample that moves no shown digit wakes nothing"
    );
    assert_eq!(
        projections.load(Ordering::Relaxed),
        projected,
        "open: so it projects nothing either"
    );
    system.publish(sample(42., 6 << 30, 50 << 30))?;
    let wake = rx.recv_timeout(std::time::Duration::from_millis(500))?;
    bead::core::profile::take_phases();
    let scene = runtime
        .stage(wake)?
        .ok_or("open: a shown reading restages")?;
    let sample_luau = bead::core::profile::take_phases()[1];
    assert!(
        scene
            .primitives
            .iter()
            .any(|p| matches!(p, bead::render::Primitive::Text { text, .. } if text == "42%")),
        "the reading patches into the scene"
    );
    runtime.session.commit(scene);
    assert_eq!(cpu(&runtime), json!("42%"));
    // Red before the bound gauge stores: the sample re-ran the whole page (~1.5 ms of Luau in a debug
    // build); bound, it patches (~30 us).
    assert!(
        sample_luau < 300_000,
        "a gauge sample patches without the page's Luau: {sample_luau} ns"
    );
    Ok(())
}
