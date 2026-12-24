// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use bead_test::{Config, Harness, Result, source::FakeSource};

pub(super) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell")
}
pub(super) fn fixture(name: &str) -> Json {
    let name = match name {
        "today" => "calendar",
        "devices" => "bluetooth",
        "customize" => "settings",
        other => other,
    };
    let folder = if matches!(
        name,
        "notifications"
            | "bluetooth"
            | "audio"
            | "network"
            | "focus"
            | "clipboard"
            | "screenshots"
            | "ai-usage"
            | "brain"
            | "settings"
            | "player"
    ) {
        "dashboard-extras"
    } else {
        "dashboard"
    };
    serde_json::from_slice(
        &std::fs::read(root().join(format!("tests/fixtures/{folder}/{name}.json"))).unwrap(),
    )
    .unwrap()
}
// Fixed clock: relative times in rows ("now", "3h") must not drift with the real date.
fn fixed_now() -> u64 {
    1709193600000 - 750_000
}
fn view(page: Page, data: Json, updates: Option<Json>) -> Dashboard {
    Dashboard::new(
        page,
        Arc::new(FakeSource::new(data).unwrap()),
        updates.map(|data| Arc::new(FakeSource::new(data).unwrap()) as Arc<dyn Source>),
        true,
    )
    .with_now(fixed_now)
}

#[test]
fn published_dashboard_frames_match_and_merge_to_valid_typed_states() -> Result<()> {
    use bead::core::source::{Applied, Mirror};
    use nacre_protocol::{Message, framing};
    use std::time::Instant;
    let generated = nacre_protocol::artifacts::generate();
    let mut count = 0;
    for (name, text) in [
        (
            "calendar",
            include_str!("../tests/protocol-v1/core-dashboard-calendar.jsonl"),
        ),
        (
            "weather",
            include_str!("../tests/protocol-v1/core-dashboard-weather.jsonl"),
        ),
        (
            "updates",
            include_str!("../tests/protocol-v1/core-dashboard-updates.jsonl"),
        ),
        (
            "media",
            include_str!("../tests/protocol-v1/core-dashboard-media.jsonl"),
        ),
        (
            "system",
            include_str!("../tests/protocol-v1/core-dashboard-system.jsonl"),
        ),
    ] {
        // serde_json map ordering depends on feature unification in the host.
        // Keep committed upstream bytes; compare decoded JSON object contents.
        let frames = |text: &str| {
            text.lines()
                .map(serde_json::from_str::<Json>)
                .collect::<std::result::Result<Vec<_>, _>>()
        };
        assert_eq!(
            frames(&generated[&format!("protocol/fixtures/core-dashboard-{name}.jsonl")])?,
            frames(text)?
        );
        let mut mirror = Mirror::new(Instant::now());
        mirror.reconnected("dashboard-golden", Instant::now())?;
        for line in text.lines() {
            let frame = framing::decode(line.as_bytes()).map_err(|e| e.message)?;
            assert_eq!(
                framing::decode(&framing::encode(&frame).map_err(|e| e.message)?)
                    .map_err(|e| e.message)?,
                frame
            );
            match frame {
                Message::Snap { topic, seq, data } => {
                    assert!(checked(&topic, &data)?.valid());
                    mirror.accept(
                        Arc::new(Snapshot {
                            epoch: "dashboard-golden".into(),
                            revision: seq,
                            data: Arc::new(data),
                            connected: true,
                        }),
                        Instant::now(),
                    )?;
                }
                Message::Patch {
                    topic,
                    base,
                    seq,
                    data,
                } => {
                    assert_eq!(
                        mirror.patch("dashboard-golden", base, seq, &data, Instant::now())?,
                        Applied::Updated
                    );
                    assert!(checked(&topic, &mirror.snapshot().unwrap().data)?.valid());
                }
                // Reserved refresh calls are contract examples, not permission
                // to send them to a daemon that does not advertise the method.
                Message::Call { .. } | Message::Ret { .. } => {}
                _ => panic!("unexpected dashboard transcript frame"),
            }
            count += 1;
        }
    }
    assert_eq!(count, 18);
    Ok(())
}

#[tokio::test(flavor = "current_thread")]
async fn preview_fixtures_use_canonical_types_and_cannot_call_services() -> Result<()> {
    let choice = Choice {
        client: None,
        fixtures: Some(root().join("tests/fixtures/dashboard")),
        prefs: None,
    };
    for page in Page::ALL {
        let source = choice.open(page)?;
        assert!(checked(&page.topic(), &source.snapshot().data)?.valid());
        let error = source
            .invoke("audio.set_volume".into(), json!({"volume":1}))
            .await
            .unwrap_err();
        assert_eq!(error.code, "unavailable");
        assert!(!error.retry);
    }
    assert!(checked("dashboard.updates", &fixture("updates"))?.valid());
    let mut malformed = fixture("system");
    malformed["processes"]["order"] = json!(["missing-entity"]);
    assert!(checked("dashboard.system", &malformed).is_err());
    malformed = fixture("weather");
    malformed["current"]["temperature"] = json!("warm");
    assert!(checked("dashboard.weather", &malformed).is_err());
    Ok(())
}

#[test]
fn unknown_weather_updates_and_hardware_values_never_become_zero() -> Result<()> {
    let unavailable = Dashboard::new(
        Page::System,
        Arc::new(ReadOnly::unavailable()?),
        None,
        false,
    )
    .project();
    assert_eq!(unavailable["dashboard.ready"], Value::Bool(false));
    assert_eq!(
        unavailable["dashboard.stale"],
        Value::Bool(false),
        "unknown is not old data"
    );
    assert_eq!(unavailable["dashboard.metric"], Value::Text("—".into()));
    let mut weather = fixture("weather");
    weather["current"]["temperature"] = Json::Null;
    weather["current"]["feels_like"] = Json::Null;
    let projection = view(Page::Weather, weather, None).project();
    assert_eq!(projection["dashboard.metric"], Value::Text("—".into()));
    let mut updates = fixture("updates");
    updates.as_object_mut().unwrap().remove("count");
    updates["health"]["stale"] = json!(true);
    let projection = view(Page::System, fixture("system"), Some(updates)).project();
    assert_eq!(
        projection["dashboard.updates"],
        Value::Text("Updates unavailable".into())
    );
    assert_eq!(
        projection["dashboard.updates_detail"],
        Value::Text("Stale data".into())
    );
    assert_eq!(projection["dashboard.metric"], Value::Text("—".into()));
    Ok(())
}

/// A fresh profile has no weather reading and no player: that is "nothing yet", not "stale data",
/// and the idle media line must fit the 190 px card text box (about 32 characters at 12 px).
#[test]
fn a_fresh_profile_shows_no_stale_label_and_a_media_line_that_fits() -> Result<()> {
    let weather =
        json!({"health":{"available":false,"stale":true},"checked":null,"provider":"Open-Meteo"});
    let today = Dashboard::new(
        Page::Today,
        Arc::new(FakeSource::new(fixture("calendar"))?),
        Some(Arc::new(FakeSource::new(weather)?) as Arc<dyn Source>),
        true,
    )
    .with_now(fixed_now)
    .project();
    assert_eq!(today["dashboard.stale"], Value::Bool(false));
    let detail = crate::i18n::tr("bead.dashboard.playback-unavailable-detail", &[]);
    assert!(detail.chars().count() <= 32, "{detail:?} would be cut off");
    Ok(())
}

#[test]
fn every_dashboard_page_handles_bar_pointer_and_timer_events() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    for page in Page::every() {
        let harness = Harness::load(
            &root(),
            Path::new(&format!("dashboard/{}/main.luau", page.name())),
            &root().join("palette.json"),
            BTreeMap::new(),
            Config {
                width: 1048,
                height: 714,
                scale: 1.5,
            },
        )?;
        let dashboard = view(page, fixture(page.name()), None);
        let mut runtime =
            crate::reload::Runtime::new(harness.session).with_dashboard_view(dashboard)?;
        for event in [
            UiEvent::PointerRegion(true),
            UiEvent::Hover { x: 24., y: 24. },
            UiEvent::PointerRegion(false),
            UiEvent::Timer { token: 0 },
            UiEvent::PanelSelected(format!("dashboard-{}", page.name())),
            UiEvent::PanelDismissed,
            UiEvent::Reload,
        ] {
            if let Some(scene) = runtime.stage(event)? {
                runtime.session.commit(scene);
            }
        }
        assert!(runtime.session.stores.get("status.hovered").is_none());
    }
    Ok(())
}

#[test]
fn tab_navigation_keeps_runtime_open_and_releases_previous_page_sources() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let harness = Harness::load(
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
    let first = Arc::new(FakeSource::new(fixture("today"))?);
    let next_sources = Arc::new(std::sync::Mutex::new(Vec::<Arc<FakeSource>>::new()));
    let datasets = BTreeMap::from([
        ("weather", fixture("weather")),
        ("media", fixture("media")),
        ("system", fixture("system")),
    ]);
    let observed_sources = next_sources.clone();
    let factory: crate::dashboard::Factory = Arc::new(move |page| {
        let data = datasets
            .get(page.name())
            .cloned()
            .ok_or_else(|| format!("missing test fixture for {}", page.name()))?;
        let source = Arc::new(FakeSource::new(data).map_err(|error| error.to_string())?);
        observed_sources.lock().unwrap().push(source.clone());
        Ok(Dashboard::new(page, source, None, true))
    });
    let mut runtime = crate::reload::Runtime::new(harness.session).with_dashboard_factory(
        Dashboard::new(Page::Today, first.clone(), None, true),
        factory,
    )?;
    let notifications = Arc::new(AtomicUsize::new(0));
    let emitted = Arc::new(std::sync::Mutex::new(Vec::<UiEvent>::new()));
    let observed = notifications.clone();
    let events = emitted.clone();
    runtime.services(Box::new(move |event| {
        observed.fetch_add(1, Ordering::Relaxed);
        events.lock().unwrap().push(event);
    }));
    let identity = std::ptr::from_ref(&runtime.session);
    let first_scene = runtime
        .stage(UiEvent::Model(BTreeMap::new()))?
        .ok_or("initial dashboard scene")?;
    let strip_ids = |scene: &bead::render::Scene| {
        scene
            .layers
            .iter()
            .filter(|layer| layer.id.starts_with("dashboard.navigation"))
            .map(|layer| layer.id.clone())
            .collect::<Vec<_>>()
    };
    let before_strip = strip_ids(&first_scene);
    runtime.commit();
    assert!(
        runtime
            .session
            .resource_counts()
            .split_whitespace()
            .any(|part| part == "sources=16")
    );
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&Value::Bool(true))
    );
    let tab = runtime
        .session
        .view_nodes()
        .iter()
        .find(|node| {
            node.action.as_deref() == Some("dashboard.select")
                && node.action_arg == Some(Value::Text("weather".into()))
        })
        .ok_or("Weather tab action")?;
    let rect = bead::ui::rect(&tab.draw);
    if let Some(scene) = runtime.stage(UiEvent::Click {
        x: rect.x + rect.w / 2.,
        y: rect.y + rect.h / 2.,
    })? {
        assert_eq!(
            strip_ids(&scene),
            before_strip,
            "the strip retains all stable layer IDs"
        );
        runtime.commit();
        drop(scene);
    }
    assert_eq!(std::ptr::from_ref(&runtime.session), identity);
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        runtime.session.stores.get("dashboard.page"),
        Some(&Value::Text("weather".into()))
    );
    // The second of four 234 px slots (the docked strip; no Detach button while the window form is off), at its caption's centre.
    assert_eq!(
        runtime.session.stores.get("dashboard.pearl.target"),
        Some(&Value::Number(358.))
    );
    assert_eq!(
        runtime.session.stores.get("dashboard.pearl.x"),
        Some(&Value::Number(358.))
    );
    assert_eq!(
        runtime.session.stores.get("dashboard.pearl.moving"),
        Some(&Value::Bool(false))
    );
    let weather = Harness::load(
        &root(),
        Path::new("dashboard/weather/main.luau"),
        &root().join("palette.json"),
        BTreeMap::new(),
        Config {
            width: 1048,
            height: 714,
            scale: 1.5,
        },
    )?;
    let source_count = |session: &bead::ui::Session| {
        session
            .resource_counts()
            .split_whitespace()
            .find(|part| part.starts_with("sources="))
            .unwrap()
            .to_owned()
    };
    assert_eq!(
        source_count(&runtime.session),
        source_count(&weather.session)
    );
    assert!(emitted.lock().unwrap().iter().any(|event| {
        matches!(event, UiEvent::PanelNavigated(view) if view == "dashboard-weather")
    }));
    let constructed = next_sources.lock().unwrap().len();
    assert!(runtime.select_dashboard_page(Page::Weather)?.is_none());
    assert_eq!(next_sources.lock().unwrap().len(), constructed);
    let before_old_publish = notifications.load(Ordering::Relaxed);
    let mut old_update = fixture("today");
    old_update["health"]["stale"] = json!(true);
    first.publish(old_update)?;
    assert_eq!(notifications.load(Ordering::Relaxed), before_old_publish);
    let current = next_sources.lock().unwrap()[0].clone();
    let mut current_update = fixture("weather");
    current_update["health"]["stale"] = json!(true);
    current.publish(current_update)?;
    assert!(notifications.load(Ordering::Relaxed) > before_old_publish);
    // A renderer/source validation rejection must restore the accepted page's
    // projector and subscriptions, as well as its stores and entry.
    assert!(runtime.select_dashboard_page(Page::Media)?.is_some());
    runtime.error_scene("rejected navigation fixture".into());
    assert_eq!(
        runtime.session.stores.get("dashboard.page"),
        Some(&Value::Text("weather".into()))
    );
    let before_rejected_publish = notifications.load(Ordering::Relaxed);
    let mut rejected_update = fixture("media");
    rejected_update["health"]["stale"] = json!(true);
    next_sources
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .publish(rejected_update)?;
    assert_eq!(
        notifications.load(Ordering::Relaxed),
        before_rejected_publish
    );
    current.publish(fixture("weather"))?;
    assert!(notifications.load(Ordering::Relaxed) > before_rejected_publish);
    if let Some(scene) = runtime.stage(UiEvent::Reload)? {
        drop(scene);
        runtime.commit();
    }
    assert!(!emitted.lock().unwrap().iter().any(|event| {
        matches!(event, UiEvent::PanelNavigated(view) if view == "dashboard-media")
    }));
    Ok(())
}

/// DASHPERF: the host action `nacre tab N` sends an open dashboard switches its page in this runtime, as a click on
/// the strip does: one page projection per switch and no view open (Bead builds a new runtime for each). Stores outlive
/// the page: System, its lease still without data, must not draw Today's gauge list (no readings), nor Today System's.
/// A page the strip does not show switches in place too; its strip adds it.
#[test]
fn a_host_tab_action_switches_the_open_page_in_place() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::sync::Mutex;
    let harness = Harness::load(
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
    let built = Arc::new(Mutex::new(Vec::<Page>::new()));
    let system = Arc::new(Mutex::new(None::<Arc<FakeSource>>));
    let lease = |data: Json| {
        FakeSource::new(data)
            .map(Arc::new)
            .map_err(|e| e.to_string())
    };
    let factory: crate::dashboard::Factory = {
        let (built, system) = (built.clone(), system.clone());
        // A switch leases anew: System's topic, and the one Today's gauges read, have no data yet.
        Arc::new(move |page| {
            built.lock().unwrap().push(page);
            Ok(match page {
                Page::System => {
                    let source = lease(json!({}))?;
                    *system.lock().unwrap() = Some(source.clone());
                    Dashboard::new(page, source, None, true)
                }
                Page::Today => Dashboard::new(page, lease(fixture("today"))?, None, true)
                    .with_overview(Some(lease(json!({}))? as Arc<dyn Source>), None, None),
                _ => Dashboard::new(page, lease(fixture(page.name()))?, None, true),
            })
        })
    };
    // Today's system reading makes its gauge list: ids and labels only.
    let today = view(Page::Today, fixture("today"), None).with_overview(
        Some(lease(fixture("system"))? as Arc<dyn Source>),
        None,
        None,
    );
    let mut runtime =
        crate::reload::Runtime::new(harness.session).with_dashboard_factory(today, factory)?;
    let emitted = Arc::new(Mutex::new(Vec::<UiEvent>::new()));
    let events = emitted.clone();
    runtime.services(Box::new(move |event| events.lock().unwrap().push(event)));
    if let Some(scene) = runtime.stage(UiEvent::Model(BTreeMap::new()))? {
        drop(scene);
        runtime.commit();
    }
    let select = |page: Page| UiEvent::Action {
        name: "dashboard.select".into(),
        argument: Value::Text(page.name().into()),
    };
    for page in [Page::Media, Page::System, Page::Today] {
        if page == Page::Today {
            // System's reading lands before the way back: its full gauge list.
            let source = system.lock().unwrap().clone().ok_or("System lease")?;
            source.publish(fixture("system"))?;
            if let Some(scene) = runtime.stage(UiEvent::Model(BTreeMap::new()))? {
                drop(scene);
                runtime.commit();
            }
        }
        let scene = runtime.stage(select(page))?;
        assert!(scene.is_some(), "{page:?} is drawn in place");
        runtime.commit();
        assert_eq!(
            runtime.session.stores.get("dashboard.page"),
            Some(&Value::Text(page.name().into()))
        );
    }
    assert_eq!(
        *built.lock().unwrap(),
        [Page::Media, Page::System, Page::Today]
    );
    let heard = |emitted: &[UiEvent]| -> (usize, Vec<String>) {
        let navigated = emitted
            .iter()
            .filter(|e| matches!(e, UiEvent::PanelNavigated(_)))
            .count();
        let opened = emitted.iter().filter_map(|e| match e {
            UiEvent::CompanionSelect { view, .. } => Some(view.clone()),
            _ => None,
        });
        (navigated, opened.collect())
    };
    assert_eq!(heard(emitted.lock().unwrap().as_slice()), (3, vec![]));
    // Notifications is no tab of the fixed strip (`nacre tab 5` opened it as its own view before).
    emitted.lock().unwrap().clear();
    runtime.stage(select(Page::Notifications))?;
    runtime.commit();
    assert_eq!(
        runtime.session.stores.get("dashboard.page"),
        Some(&Value::Text("notifications".into()))
    );
    assert_eq!(heard(emitted.lock().unwrap().as_slice()), (1, vec![]));
    assert_eq!(built.lock().unwrap().len(), 4);
    Ok(())
}

#[test]
fn closed_dashboard_holds_no_lease_and_reopens_on_the_values_it_showed() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::sync::{
        Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    };
    let harness = Harness::load(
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
    // A fake daemon: each source the factory opens is one lease; `pending` ones have no data yet.
    let leases = Arc::new(Mutex::new(Vec::<Weak<FakeSource>>::new()));
    let pending = Arc::new(AtomicBool::new(false));
    let factory: Factory = {
        let (leases, pending) = (leases.clone(), pending.clone());
        Arc::new(move |page| {
            let lease = |name: &str| -> std::result::Result<Arc<dyn Source>, String> {
                let pending = pending.load(Ordering::Relaxed);
                let data = if pending { json!({}) } else { fixture(name) };
                let source = Arc::new(FakeSource::new(data).map_err(|e| e.to_string())?);
                if pending {
                    source.disconnect().map_err(|e| e.to_string())?;
                }
                leases.lock().unwrap().push(Arc::downgrade(&source));
                Ok(source)
            };
            Ok(
                Dashboard::new(page, lease("today")?, Some(lease("weather")?), true)
                    .with_now(fixed_now)
                    .with_overview(Some(lease("system")?), None, Some(lease("updates")?)),
            )
        })
    };
    let held = || {
        let leases = leases.lock().unwrap();
        leases.iter().filter(|l| l.strong_count() > 0).count()
    };
    let shown = |runtime: &mut crate::reload::Runtime, event| -> Result<BTreeMap<String, Value>> {
        if let Some(scene) = runtime.stage(event)? {
            runtime.session.commit(scene);
        }
        let values = runtime.session.stores.values().iter();
        Ok(values
            .filter(|(id, _)| id.starts_with("dashboard."))
            .map(|(id, value)| (id.clone(), value.clone()))
            .collect())
    };
    let initial = factory(Page::Today)?;
    let mut runtime =
        crate::reload::Runtime::new(harness.session).with_dashboard_factory(initial, factory)?;
    runtime.services(Box::new(|_| {}));
    let open = shown(&mut runtime, UiEvent::Model(BTreeMap::new()))?;
    assert_eq!(held(), 4);
    let count = |n| Value::Text(tr_n("bead.dashboard.updates-count", n, &[]));
    assert_eq!(open["dashboard.updates"], count(12));

    let closed = shown(&mut runtime, UiEvent::PanelVisibility(false))?;
    assert_eq!(held(), 0, "a closed dashboard holds no daemon lease");
    assert_eq!(closed, open, "closing changes no dashboard value");
    pending.store(true, Ordering::Relaxed);
    let reopened = shown(&mut runtime, UiEvent::PanelVisibility(true))?;
    assert_eq!(held(), 4, "reopening leases again");
    assert_eq!(
        reopened, open,
        "the first frame after reopening draws the values the page closed on"
    );

    // The fresh snapshot replaces its parked one; the other topics still wait for theirs.
    let fresh = leases.lock().unwrap()[7]
        .upgrade()
        .ok_or("fresh updates lease")?;
    let mut update = fixture("updates");
    update["count"] = json!(3);
    fresh.publish(update)?;
    drop(fresh);
    let now = shown(&mut runtime, UiEvent::Model(BTreeMap::new()))?;
    assert_eq!(now["dashboard.updates"], count(3));
    assert_eq!(now["dashboard.summary"], open["dashboard.summary"]);
    shown(&mut runtime, UiEvent::PanelVisibility(false))?;
    assert_eq!(held(), 0);
    Ok(())
}

#[test]
fn dashboard_pearl_centers_under_each_caption_at_fractional_scale() -> Result<()> {
    use bead::render::Primitive;
    crate::i18n::init();
    for scale in [1., 1.5] {
        for page in Page::ALL {
            let mut h = Harness::load(
                &root(),
                Path::new(&format!("dashboard/{}/main.luau", page.name())),
                &root().join("palette.json"),
                BTreeMap::from([("dashboard.page".into(), Value::Text(page.name().into()))]),
                Config {
                    width: 1048,
                    height: 714,
                    scale,
                },
            )?;
            h.render()?;
            let scene = h.scene();
            let title = if page == Page::Today {
                crate::i18n::tr("bead.dashboard.nav-dashboard", &[])
            } else {
                page.title()
            };
            let caption = scene
                .primitives
                .iter()
                .find_map(|p| match p {
                    Primitive::Text { text, rect, .. } if text == &title && rect.y < 68. => {
                        Some(*rect)
                    }
                    _ => None,
                })
                .ok_or("navigation caption")?;
            let pearl = scene
                .layers
                .iter()
                .find(|l| l.id.ends_with(".tab-pearl"))
                .and_then(|l| {
                    l.own.clone().find_map(|i| match &scene.primitives[i] {
                        Primitive::Rounded { rect, .. } => Some(*rect),
                        _ => None,
                    })
                })
                .ok_or("selection pearl")?;
            let difference = ((pearl.x + pearl.w / 2.) - (caption.x + caption.w / 2.)) * scale;
            assert!(
                difference.abs() <= 1.,
                "{page:?} at {scale}: pearl-caption offset {difference} physical pixels"
            );
        }
    }
    Ok(())
}

#[test]
fn dashboard_four_tabs_have_complete_state_defaults() -> Result<()> {
    for page in Page::ALL {
        let harness = Harness::load(
            &root(),
            Path::new(&format!("dashboard/{}/main.luau", page.name())),
            &root().join("palette.json"),
            BTreeMap::new(),
            Config {
                width: 1048,
                height: 714,
                scale: 1.,
            },
        )?;
        let defaults = harness.session.stores.values();

        let unavailable =
            Dashboard::new(page, Arc::new(ReadOnly::unavailable()?), None, false).project();
        assert_eq!(unavailable["dashboard.ready"], Value::Bool(false));
        assert_eq!(unavailable["dashboard.stale"], Value::Bool(false));
        for key in unavailable
            .keys()
            .filter(|key| key.starts_with("dashboard."))
        {
            assert!(
                defaults.contains_key(key),
                "{} unavailable state key {key}",
                page.name()
            );
        }

        let primary_data = fixture(page.name());
        assert!(checked(&page.topic(), &primary_data)?.valid());
        let secondary = match page {
            Page::Today => {
                let data = fixture("weather");
                assert!(checked("dashboard.weather", &data)?.valid());
                Some(Arc::new(FakeSource::new(data)?) as Arc<dyn Source>)
            }
            Page::System => {
                let data = fixture("updates");
                assert!(checked("dashboard.updates", &data)?.valid());
                Some(Arc::new(FakeSource::new(data)?) as Arc<dyn Source>)
            }
            _ => None,
        };
        let dashboard = Dashboard::new(
            page,
            Arc::new(FakeSource::new(primary_data)?),
            secondary,
            true,
        );
        let projected = if page == Page::Today {
            let clock = Arc::new(FakeSource::new(
                json!({"clock":"10:00","date":{"year":2024,"month":2,"day":29}}),
            )?);
            let stores = bead::core::Stores::default().reconcile(&BTreeMap::from([
                ("calendar.initialized".into(), Value::Bool(true)),
                ("calendar.follow_today".into(), Value::Bool(false)),
                ("calendar.year".into(), Value::Number(2023.)),
                ("calendar.month".into(), Value::Number(12.)),
            ]))?;
            let projected = dashboard
                .with_clock(Some(clock))
                .project_with_stores(&stores);
            assert_eq!(projected["dashboard.clock"], Value::Text("10:00".into()));
            assert_eq!(
                projected["calendar.today"],
                Value::Text("2024-02-29".into())
            );
            projected
        } else {
            dashboard.project()
        };
        assert_eq!(projected["dashboard.ready"], Value::Bool(true));
        assert_eq!(projected["dashboard.stale"], Value::Bool(false));
        for key in projected.keys().filter(|key| key.starts_with("dashboard.")) {
            assert!(
                defaults.contains_key(key),
                "{} ready state key {key}",
                page.name()
            );
        }
        if page == Page::Today {
            assert!(defaults.contains_key("dashboard.clock"));
        } else {
            assert!(
                !unavailable.contains_key("dashboard.clock")
                    && !projected.contains_key("dashboard.clock"),
                "{} must not project Today-only clock state",
                page.name()
            );
            assert!(!defaults.contains_key("dashboard.clock"));
        }
    }
    Ok(())
}

#[test]
fn dashboard_navigation_routes_every_core_tab() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};

    for (index, page) in Page::ALL.into_iter().enumerate() {
        let route = format!("dashboard-{}", page.name());
        assert_eq!(Page::from_view(&route), Some(page));
        assert_eq!(page.tab(), index);

        let legacy =
            crate::commands::from_strings("nacre".into(), "tab".into(), &[index.to_string()])?;
        let mapped = crate::commands::map_views(legacy).expect("valid core dashboard tab route");
        assert_eq!(
            (mapped.target.as_str(), mapped.method.as_str()),
            ("nacre", "tab")
        );
        assert_eq!(crate::commands::tab_page(&mapped), Some(page));

        let model = Dashboard::new(page, Arc::new(ReadOnly::unavailable()?), None, false).project();
        let harness = Harness::load(
            &root(),
            Path::new(&format!("dashboard/{}/main.luau", page.name())),
            &root().join("palette.json"),
            model,
            Config {
                width: 1048,
                height: 714,
                scale: 1.,
            },
        )?;
        for tab in Page::ALL {
            if tab == page {
                let title = if tab == Page::Today {
                    tr("bead.dashboard.nav-dashboard", &[])
                } else {
                    tab.title()
                };
                assert!(
                    harness.scene().primitives.iter().any(|primitive| {
                        matches!(primitive, bead::render::Primitive::Text { text, .. } if *text == title)
                    }),
                    "selected {} tab must render its label",
                    tab.name()
                );
                assert!(
                    !harness.session.view_nodes().iter().any(|node| {
                        node.action.as_deref() == Some("dashboard.select")
                            && node.action_arg == Some(Value::Text(route.clone()))
                    }),
                    "selected tab is not an action"
                );
            } else {
                assert!(
                    harness.session.view_nodes().iter().any(|node| {
                        node.action.as_deref() == Some("dashboard.select")
                            && node.action_arg == Some(Value::Text(tab.name().into()))
                    }),
                    "unselected {} tab must open its dashboard route",
                    tab.name()
                );
            }
        }

        let mut runtime = crate::reload::Runtime::new(harness.session);
        if let Some(scene) = runtime.stage(UiEvent::PanelVisibility(false))? {
            runtime.session.commit(scene);
        }
        assert_eq!(
            runtime.session.stores.get("panel.open"),
            Some(&Value::Bool(false)),
            "closing a core tab hides the panel and returns to the bar"
        );
    }
    Ok(())
}

#[test]
fn dashboard_disconnect_keeps_last_good_stale() -> Result<()> {
    let unavailable = Dashboard::new(
        Page::Weather,
        Arc::new(ReadOnly::unavailable()?),
        None,
        false,
    )
    .project();
    assert_eq!(unavailable["dashboard.ready"], Value::Bool(false));
    assert_eq!(unavailable["dashboard.stale"], Value::Bool(false));
    assert_eq!(unavailable["dashboard.metric"], Value::Text("—".into()));

    for page in Page::ALL {
        let data = fixture(page.name());
        assert!(checked(&page.topic(), &data)?.valid());
        let source = Arc::new(FakeSource::new(data)?);
        let secondary = match page {
            Page::Today => {
                let data = fixture("weather");
                assert!(checked("dashboard.weather", &data)?.valid());
                Some(Arc::new(FakeSource::new(data)?) as Arc<dyn Source>)
            }
            Page::System => {
                let data = fixture("updates");
                assert!(checked("dashboard.updates", &data)?.valid());
                Some(Arc::new(FakeSource::new(data)?) as Arc<dyn Source>)
            }
            _ => None,
        };
        let dashboard = Dashboard::new(page, source.clone(), secondary, true);
        let before = dashboard.project();
        assert_eq!(
            before["dashboard.ready"],
            Value::Bool(true),
            "{} ready",
            page.name()
        );
        assert_eq!(
            before["dashboard.stale"],
            Value::Bool(false),
            "{} fresh",
            page.name()
        );

        source.disconnect()?;
        let after = dashboard.project();
        let mut expected = before;
        expected.insert("dashboard.stale".into(), Value::Bool(true));
        assert_eq!(after, expected, "{} lost last-good projection", page.name());
    }
    Ok(())
}

#[test]
fn hourly_chart_preserves_a_full_day_of_samples() -> Result<()> {
    let mut data = fixture("weather");
    let template = data["current"]["hours"]["items"]["hour-0"].clone();
    let mut items = serde_json::Map::new();
    let mut order = Vec::new();
    for hour in 0..24 {
        let id = format!("hour-{hour}");
        let mut row = template.clone();
        row["time"] = json!(format!("2024-02-29T{hour:02}:00:00"));
        items.insert(id.clone(), row);
        order.push(id);
    }
    data["current"]["hours"] = json!({"items":items,"order":order});
    let model = view(Page::Weather, data, None).project();
    let Value::List(rows) = &model["dashboard.rows"] else {
        panic!("hour rows")
    };
    assert_eq!(rows.len(), 24);
    let harness = Harness::load(
        &root(),
        Path::new("dashboard/weather/main.luau"),
        &root().join("palette.json"),
        model,
        Config {
            width: 1048,
            height: 714,
            scale: 1.5,
        },
    )?;
    assert!(
        harness
            .scene()
            .primitives
            .iter()
            .any(|primitive| matches!(primitive,
        bead::render::Primitive::Polyline { points, closed:false, .. } if points.len()==(24-1)*8+1)),
        "the monotone curve samples each hourly step 8 times (D9)"
    );
    Ok(())
}

#[test]
fn dashboard_long_rows_scroll_without_clipping() -> Result<()> {
    let mut system_data = fixture("system");
    for index in 0..5 {
        system_data["processes"]["items"][format!("process-{index}")]["name"] =
            json!(format!("Process {index}"));
    }
    let system_model = view(Page::System, system_data, Some(fixture("updates"))).project();
    let mut system = Harness::load(
        &root(),
        Path::new("dashboard/system/main.luau"),
        &root().join("palette.json"),
        system_model,
        Config {
            width: 1048,
            height: 714,
            scale: 1.,
        },
    )?;
    system.render()?;
    let process_rect = system
        .scene()
        .primitives
        .iter()
        .find_map(|primitive| match primitive {
            bead::render::Primitive::Text { text, rect, .. } if text == "Process 4" => Some(rect),
            _ => None,
        })
        .ok_or("last bounded process row is absent")?;
    assert!(process_rect.y >= 342. && process_rect.y + process_rect.h <= 554.);

    let weather_model = view(Page::Weather, fixture("weather"), None).project();
    let mut weather = Harness::load(
        &root(),
        Path::new("dashboard/weather/main.luau"),
        &root().join("palette.json"),
        weather_model,
        Config {
            width: 1048,
            height: 714,
            scale: 1.,
        },
    )?;
    weather.render()?;
    let forecast_rect = weather
        .scene()
        .primitives
        .iter()
        .find_map(|primitive| match primitive {
            bead::render::Primitive::Text { text, rect, .. } if text == "Wed" => Some(rect),
            _ => None,
        })
        .ok_or("last bounded daily forecast row is absent")?;
    assert!(forecast_rect.y >= 68. && forecast_rect.y + forecast_rect.h <= 630.);
    Ok(())
}

#[test]
fn dashboard_closed_page_releases_sources() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::sync::atomic::{AtomicUsize, Ordering};

    for page in Page::ALL {
        let main = Arc::new(FakeSource::new(fixture(page.name()))?);
        let secondary = match page {
            Page::Today => Some(Arc::new(FakeSource::new(fixture("weather"))?)),
            Page::System => Some(Arc::new(FakeSource::new(fixture("updates"))?)),
            _ => None,
        };
        let clock = (page == Page::Today)
            .then(|| Arc::new(FakeSource::new(json!({"clock":"10:00"})).unwrap()));
        let retained_before = (
            Arc::strong_count(&main),
            secondary.as_ref().map(Arc::strong_count),
            clock.as_ref().map(Arc::strong_count),
        );
        let mut harness = Harness::load(
            &root(),
            Path::new(&format!("dashboard/{}/main.luau", page.name())),
            &root().join("palette.json"),
            BTreeMap::new(),
            Config {
                width: 1048,
                height: 714,
                scale: 1.,
            },
        )?;
        harness.render()?;
        let mut runtime = crate::reload::Runtime::new(harness.session).with_dashboard(
            page,
            main.clone(),
            secondary
                .as_ref()
                .map(|source| source.clone() as Arc<dyn Source>),
            clock
                .as_ref()
                .map(|source| source.clone() as Arc<dyn Source>),
            false,
        )?;
        // The dashboard starts asleep: project once (wakes it) before the sources subscribe.
        let scene = runtime
            .session
            .update_model(BTreeMap::new())?
            .ok_or("page Sources must materialize the page state")?;
        runtime.session.commit(scene);
        let events = Arc::new(AtomicUsize::new(0));
        let callback_events = events.clone();
        runtime.services(Box::new(move |_: UiEvent| {
            callback_events.fetch_add(1, Ordering::Relaxed);
        }));
        assert_eq!(
            runtime.session.stores.get("dashboard.ready"),
            Some(&Value::Bool(true)),
            "{page:?} fixture state must be live before retirement"
        );
        let subscribed = events.load(Ordering::Relaxed);
        assert!(
            subscribed > 0,
            "{page:?} page acquired source subscriptions"
        );

        // Keep every source alive while explicitly retiring the view. A shared
        // provider therefore cannot be mistaken for a leaked page owner.
        drop(runtime);
        assert_eq!(
            Arc::strong_count(&main),
            retained_before.0,
            "{page:?} page must release its primary Source lease"
        );
        assert_eq!(
            secondary.as_ref().map(Arc::strong_count),
            retained_before.1,
            "{page:?} page must release its secondary Source lease"
        );
        assert_eq!(
            clock.as_ref().map(Arc::strong_count),
            retained_before.2,
            "{page:?} page must release its clock Source lease"
        );
        main.publish(fixture(page.name()))?;
        if let Some(source) = &secondary {
            source.publish(source.snapshot().data.as_ref().clone())?;
        }
        if let Some(source) = &clock {
            source.publish(json!({"clock":"10:01"}))?;
        }
        assert_eq!(
            events.load(Ordering::Relaxed),
            subscribed,
            "{page:?} page callbacks must stop after Runtime retirement"
        );
        assert_eq!(main.calls(), 0, "dashboard pages are read-only");
    }
    Ok(())
}

#[test]
fn process_projection_preserves_ids_and_uses_memory_not_fake_cpu_percent() {
    let mut data = fixture("system");
    data["processes"]["order"] = json!([
        "process-4",
        "process-3",
        "process-2",
        "process-1",
        "process-0"
    ]);
    let projection = view(Page::System, data, None).project();
    let Value::List(rows) = &projection["dashboard.rows"] else {
        panic!("process rows");
    };
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["id"], "process-0");
    assert_eq!(rows[0]["value"], "320.0 MiB");
    assert_eq!(rows[0]["detail"], "1.0 s CPU");
    assert!(!serde_json::to_string(rows).unwrap().contains('%'));
}

#[test]
fn dashboard_pages_have_deterministic_pixels_and_only_navigation_actions() -> Result<()> {
    for page in Page::ALL {
        for scale in [1., 1.5] {
            let mut model = view(
                page,
                fixture(page.name()),
                match page {
                    Page::Today => Some(fixture("weather")),
                    Page::System => Some(fixture("updates")),
                    _ => None,
                },
            )
            .project();
            if page == Page::Today {
                let source = Arc::new(FakeSource::new(
                    json!({"clock":"10:00","date":{"year":2024,"month":2,"day":29}}),
                )?);
                let stores = bead::core::Stores::default().reconcile(&BTreeMap::from([(
                    "calendar.initialized".into(),
                    Value::Bool(false),
                )]))?;
                model.extend(crate::calendar::Calendar::new(source).project(&stores));
                model.insert("dashboard.clock".into(), Value::Text("10:00".into()));
            }
            let mut h = Harness::load(
                &root(),
                Path::new(&format!("dashboard/{}/main.luau", page.name())),
                &root().join("palette.json"),
                model,
                Config {
                    width: 1048,
                    height: 714,
                    scale,
                },
            )?;
            for node in h.session.view_nodes() {
                assert!(
                    matches!(
                        node.action.as_deref(),
                        None | Some(
                            "view.open" | "view.detach" | "dashboard.select" | "calendar_month"
                        )
                    ),
                    "no hidden device/update/playback executor"
                );
            }
            assert_eq!(
                h.session
                    .view_nodes()
                    .iter()
                    .filter(|node| node.action.is_some())
                    .count(),
                if page == Page::Today { 5 } else { 3 },
                "three other core pages (no Detach while the window form is off), plus two calendar controls on Today"
            );
            assert!(
                h.session
                    .resource_counts()
                    .split_whitespace()
                    .any(|part| part
                        == if page == Page::Today {
                            "sources=16"
                        } else if page == Page::Weather {
                            "sources=31"
                        } else if page == Page::Media {
                            "sources=12"
                        } else {
                            "sources=11"
                        }),
                "selected-page modules and image snapshots remain lazy: {}",
                h.session.resource_counts()
            );
            if page == Page::Media {
                // the preview has no player, so the page shows the empty state (no transport)
                crate::icon_centre_tests::assert_buttons(&h, scale, true)?;
            }
            let frame = h.render()?;
            if page == Page::Today {
                assert!(
                    h.scene().primitives.iter().any(|p| matches!(p,
                    bead::render::Primitive::Text { text, .. } if text == "10:00")),
                    "the wallpaper fallback must retain the clock content"
                );
            }
            let rect = h
                .scene()
                .primitives
                .iter()
                .find_map(|p| match p {
                    bead::render::Primitive::Text { text, rect, .. } if text == "Preview data" => {
                        Some(rect)
                    }
                    _ => None,
                })
                .ok_or("fixture data must be visibly labeled")?;
            let (dx, dy) = h.scene().offset;
            let left = ((rect.x + dx) * scale).max(0.) as u32;
            let top = ((rect.y + dy) * scale).max(0.) as u32;
            let right = (((rect.x + rect.w + dx) * scale).ceil() as u32).min(frame.width);
            let bottom = (((rect.y + rect.h + dy) * scale).ceil() as u32).min(frame.height);
            let width = frame.width;
            let visible_ink = (top..bottom)
                .flat_map(|y| (left..right).map(move |x| (y * width + x) as usize * 4))
                .filter(|&i| frame.pixels[i..i + 3].iter().all(|&c| c > 100))
                .count();
            assert!(
                visible_ink > 20,
                "fixture label must have actual visible pixels"
            );
            let golden = root().join(format!(
                "tests/goldens/dashboard-{}-{scale}.png",
                page.name()
            ));
            if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
                frame.save(&golden)?;
            }
            frame.compare(
                &golden,
                Default::default(),
                &std::env::temp_dir().join(format!("bead-dashboard-{}-{scale}-diff", page.name())),
            )?;
        }
    }
    Ok(())
}

/// The lacquer standard in light mode on the floating card (rim, lit edge, short shadow).
#[test]
fn dashboard_light_card_matches_golden() -> Result<()> {
    for page in [Page::System, Page::Weather] {
        let mut model = view(
            page,
            fixture(page.name()),
            (page == Page::System).then(|| fixture("updates")),
        )
        .project();
        model.insert("view.detached".into(), Value::Bool(true));
        let mut h = Harness::load(
            &root(),
            Path::new(&format!("dashboard/{}/main.luau", page.name())),
            &root().join("tests/fixtures/palette-light.json"),
            model,
            Config {
                width: 1048,
                height: 714,
                scale: 1.,
            },
        )?;
        let frame = h.render()?;
        let golden = root().join(format!(
            "tests/goldens/dashboard-{}-light-card-1.png",
            page.name()
        ));
        if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
            frame.save(&golden)?;
        }
        frame.compare(
            &golden,
            Default::default(),
            &std::env::temp_dir().join(format!("bead-dashboard-{}-light-diff", page.name())),
        )?;
    }
    Ok(())
}

/// D1 Addendum B: the dashboard as a window at its 984 x 650 minimum and at 0.9 and 0.6 of it.
#[test]
fn dashboard_window_keeps_its_layout_in_a_scroll_stage_below_its_minimum() -> Result<()> {
    let mut model = view(Page::System, fixture("system"), Some(fixture("updates"))).project();
    // A window draws no floating-card chrome, even when the host also says detached.
    model.insert("view.detached".into(), Value::Bool(true));
    crate::headless::panel_stage_tests::check(
        "dashboard",
        "dashboard/system/main.luau",
        "dashboard",
        (984., 650.),
        |_| model.clone(),
        &BTreeMap::new(),
    )
}

/// D1 section 5: the dashboard as a window, at its minimum and centred in a larger tile: its header is the page
/// strip itself, between the title and the Dock button, never a second strip.
#[test]
fn dashboard_window_header_holds_its_page_strip_and_a_dock_button() -> Result<()> {
    let model = view(Page::System, fixture("system"), Some(fixture("updates"))).project();
    crate::headless::panel_stage_tests::header(
        "dashboard",
        "dashboard/system/main.luau",
        "dashboard",
        "bead.dashboard.window-title",
        &[(984., 650.), (1280., 800.)],
        |_| model.clone(),
        &BTreeMap::new(),
        |h| {
            let tabs: Vec<&str> = h
                .session
                .view_nodes()
                .iter()
                .filter(|n| n.action.as_deref() == Some("dashboard.select"))
                .map(|n| n.id.as_str())
                .collect();
            assert_eq!(tabs.len(), 3, "the three other pages: {tabs:?}");
            assert!(
                tabs.iter()
                    .all(|id| id.starts_with("dashboard.window-header.navigation.")),
                "{tabs:?}"
            );
        },
    )
}

#[test]
fn dashboard_source_wakes_keep_last_good_data_and_drop_with_page() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::{sync::mpsc, time::Duration};
    for page in Page::ALL {
        let source = Arc::new(FakeSource::new(fixture(page.name()))?);
        let weak = Arc::downgrade(&source);
        let mut h = Harness::load(
            &root(),
            Path::new(&format!("dashboard/{}/main.luau", page.name())),
            &root().join("palette.json"),
            BTreeMap::new(),
            Config {
                width: 1048,
                height: 714,
                scale: 1.,
            },
        )?;
        h.render()?;
        let mut runtime = crate::reload::Runtime::new(h.session).with_dashboard(
            page,
            source.clone(),
            None,
            None,
            true,
        )?;
        // The dashboard starts asleep; the first projection with the panel open wakes it.
        if let Some(scene) = runtime.stage(UiEvent::Model(BTreeMap::new()))? {
            runtime.session.commit(scene);
        }
        let (tx, rx) = mpsc::channel();
        runtime.services(Box::new(move |event| {
            let _ = tx.send(event);
        }));
        if let Some(scene) = runtime.stage(rx.recv_timeout(Duration::from_millis(200))?)? {
            runtime.session.commit(scene);
        }
        assert!(
            runtime.stage(UiEvent::Model(BTreeMap::new()))?.is_none(),
            "unchanged source is no layout/bake"
        );
        source.disconnect()?;
        if let Some(scene) = runtime.stage(rx.recv_timeout(Duration::from_millis(200))?)? {
            runtime.session.commit(scene);
        }
        assert_eq!(
            runtime.session.stores.get("dashboard.stale"),
            Some(&Value::Bool(true))
        );
        assert_eq!(
            source.calls(),
            0,
            "views do not poll or infer service calls"
        );
        drop(source);
        drop(runtime);
        assert!(
            weak.upgrade().is_none(),
            "page/projector/subscription must not keep source alive"
        );
    }
    Ok(())
}

#[test]
fn unchanged_source_and_store_revisions_do_not_reproject_dashboard_over_animation_ticks()
-> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::sync::{atomic::Ordering, mpsc};
    let source = Arc::new(FakeSource::new(fixture("today"))?);
    let mut harness = Harness::load(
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
    harness.render()?;
    harness
        .session
        .stores
        .commit(BTreeMap::from([("panel.open".into(), Value::Bool(false))]))?;
    let dashboard = Dashboard::new(Page::Today, source, None, true);
    let (project_calls, chrome_calls) = dashboard.test_projection_counters();
    let mut runtime =
        crate::reload::Runtime::new(harness.session).with_dashboard_view(dashboard)?;
    let (tx, rx) = mpsc::channel();
    runtime.services(Box::new(move |event| {
        let _ = tx.send(event);
    }));
    let theme_refreshes = || crate::notice_service::ICON_THEME_REFRESHES.get();
    let before = theme_refreshes();
    if let Some(scene) = runtime.stage(UiEvent::Reload)? {
        runtime.session.commit(scene);
    }
    assert_eq!(
        theme_refreshes(),
        before,
        "a panel's first build is not a shell reload: no gsettings process"
    );
    assert!(rx.try_recv().is_err(), "a closed dashboard stays asleep");
    assert_eq!(
        runtime.test_reload_events(),
        1,
        "only the explicit first build reloads"
    );
    if let Some(scene) = runtime.stage(UiEvent::PanelVisibility(true))? {
        runtime.session.commit(scene);
    }
    assert_eq!(project_calls.load(Ordering::Relaxed), 2);
    assert_eq!(chrome_calls.load(Ordering::Relaxed), 2);
    runtime.presented(0);
    let held_until = runtime
        .wakeup_at()
        .expect("panel slide holds scalar animation wakeup");
    assert!(held_until > std::time::Instant::now());

    for _ in 0..40 {
        assert!(runtime.stage(UiEvent::Model(BTreeMap::new()))?.is_none());
    }
    assert_eq!(
        project_calls.load(Ordering::Relaxed),
        2,
        "the 40 slide wakeups must not rebuild dashboard projection"
    );
    assert_eq!(
        chrome_calls.load(Ordering::Relaxed),
        2,
        "the 40 slide wakeups must not rebuild dashboard chrome"
    );
    assert_eq!(runtime.test_reload_events(), 1);
    runtime.stage(UiEvent::Reload)?;
    assert_eq!(
        theme_refreshes(),
        before + 1,
        "a shell reload reads the theme again"
    );
    Ok(())
}

#[test]
fn today_uses_published_calendar_identity_and_keeps_unknown_and_empty_distinct() -> Result<()> {
    let mut data = fixture("calendar");
    let original = data["events"]["order"].as_array().unwrap().clone();
    let projection = view(Page::Today, data.clone(), Some(fixture("weather"))).project();
    let Value::List(rows) = &projection["dashboard.rows"] else {
        panic!("agenda rows")
    };
    assert_eq!(
        rows.iter().map(|r| r["id"].clone()).collect::<Vec<_>>(),
        original
    );
    assert_eq!(
        projection["dashboard.heading"],
        Value::Text("Upcoming events".into())
    );
    data["events"] = json!({"items":{},"order":[]});
    data["configured"] = json!(false);
    let projection = view(Page::Today, data.clone(), None).project();
    assert_eq!(
        projection["dashboard.detail"],
        Value::Text("Calendar is not configured".into())
    );
    data["configured"] = json!(true);
    let projection = view(Page::Today, data.clone(), None).project();
    assert_eq!(
        projection["dashboard.detail"],
        Value::Text("No upcoming events".into())
    );
    data["events"]["order"] = json!(["missing"]);
    assert!(checked("dashboard.calendar", &data).is_err());
    Ok(())
}

#[test]
fn today_clock_and_secondary_source_drop_with_page_and_preserve_browsed_month() -> Result<()> {
    let clock = Arc::new(FakeSource::new(
        json!({"clock":"10:00","date":{"year":2024,"month":2,"day":29}}),
    )?);
    let weather = Arc::new(FakeSource::new(fixture("weather"))?);
    let weak_clock = Arc::downgrade(&clock);
    let weak_weather = Arc::downgrade(&weather);
    let page = Dashboard::new(
        Page::Today,
        Arc::new(FakeSource::new(fixture("calendar"))?),
        Some(weather.clone()),
        true,
    )
    .with_clock(Some(clock.clone()));
    let stores = bead::core::Stores::default().reconcile(&BTreeMap::from([
        ("calendar.initialized".into(), Value::Bool(true)),
        ("calendar.follow_today".into(), Value::Bool(false)),
        ("calendar.year".into(), Value::Number(2023.)),
        ("calendar.month".into(), Value::Number(12.)),
    ]))?;
    let values = page.project_with_stores(&stores);
    assert_eq!(values["dashboard.clock"], Value::Text("10:00".into()));
    assert_eq!(values["calendar.today"], Value::Text("2024-02-29".into()));
    assert!(
        !values.contains_key("calendar.month"),
        "clock cannot reset a browsed month"
    );
    assert!(!values.contains_key("calendar.year"));
    weather.disconnect()?;
    assert_eq!(
        page.project_with_stores(&stores)["dashboard.stale"],
        Value::Bool(true)
    );
    let subscriptions = page.subscribe(Arc::new(|_| {}))?;
    drop(clock);
    drop(weather);
    drop(subscriptions);
    drop(page);
    assert!(weak_clock.upgrade().is_none());
    assert!(weak_weather.upgrade().is_none());
    Ok(())
}

#[test]
fn today_calendar_navigation_uses_real_input() -> Result<()> {
    let mut data = fixture("calendar");
    use bead_test::Input;
    data["events"]["items"] = json!({});
    data["events"]["order"] = json!([]);
    for i in 0..40 {
        let id = format!("event-{i}");
        data["events"]["items"][&id] = json!({"title":format!("Event {i}"),"start":1800000000+i,"time":"08:00","date":"2027-01-15"});
        data["events"]["order"]
            .as_array_mut()
            .unwrap()
            .push(json!(id));
    }
    let mut model = view(Page::Today, data, None).project();
    model.extend(BTreeMap::from([
        ("calendar.initialized".into(), Value::Bool(true)),
        ("calendar.ready".into(), Value::Bool(true)),
        ("calendar.today".into(), Value::Text("2024-02-29".into())),
        ("calendar.year".into(), Value::Number(2024.)),
        ("calendar.month".into(), Value::Number(2.)),
    ]));
    let mut h = Harness::load(
        &root(),
        Path::new("dashboard/today/main.luau"),
        &root().join("palette.json"),
        model,
        Config {
            width: 1048,
            height: 714,
            scale: 1.,
        },
    )?;
    h.render()?;
    assert_eq!(
        h.session.stores.get("calendar.first_weekday"),
        Some(&Value::Number(0.)),
        "Today follows the QML reference's Sunday-first default; the store remains configurable"
    );
    let next = h
        .session
        .view_nodes()
        .iter()
        .find(|n| n.label == "Next month")
        .ok_or("next month")?;
    let r = bead::ui::rect(&next.draw);
    h.script([Input::Click {
        x: r.x + r.w / 2.,
        y: r.y + r.h / 2.,
    }])?;
    assert_eq!(
        h.session.stores.get("calendar.month"),
        Some(&Value::Number(3.))
    );
    assert_eq!(
        h.session.stores.get("calendar.today"),
        Some(&Value::Text("2024-02-29".into()))
    );
    let previous = h
        .session
        .view_nodes()
        .iter()
        .find(|n| n.label == "Previous month")
        .ok_or("previous month")?;
    let r = bead::ui::rect(&previous.draw);
    h.script([Input::Click {
        x: r.x + r.w / 2.,
        y: r.y + r.h / 2.,
    }])?;
    assert_eq!(
        h.session.stores.get("calendar.month"),
        Some(&Value::Number(2.))
    );
    // Calendar/date/palette is presentation only; events cannot execute labels.
    assert!(
        h.session
            .view_nodes()
            .iter()
            .filter_map(|n| n.action.as_deref())
            .all(|a| matches!(
                a,
                "view.open" | "view.detach" | "dashboard.select" | "calendar_month"
            ))
    );
    Ok(())
}

fn extra_secondary(page: Page) -> Option<Json> {
    (page == Page::Devices).then(|| fixture("audio"))
}
pub(super) fn extra_harness(
    page: Page,
    model: BTreeMap<String, Value>,
    scale: f32,
) -> Result<Harness> {
    Harness::load(
        &root(),
        Path::new(&format!("dashboard/{}/main.luau", page.name())),
        &root().join("palette.json"),
        model,
        Config {
            width: 1048,
            height: 714,
            scale,
        },
    )
}

#[test]
fn dashboard_extras_map_nacre_indices_and_refuse_unpublished_pages() -> Result<()> {
    for (index, page) in [
        (5, Page::Notifications),
        (7, Page::Devices),
        (8, Page::Network),
    ] {
        assert_eq!(Page::from_tab(index), Some(page));
        assert_eq!(page.tab(), index);
        assert_eq!(
            Page::from_view(&format!("dashboard-{}", page.name())),
            Some(page)
        );
        let call =
            crate::commands::from_strings("nacre".into(), "tab".into(), &[index.to_string()])?;
        let mapped = crate::commands::map_views(call).expect("published extra routes");
        assert_eq!(crate::commands::tab_page(&mapped), Some(page));
    }
    // Only the twelve registry slots exist; the B0027 pages are covered separately.
    for index in [12, 13] {
        assert_eq!(Page::from_tab(index), None);
        let call =
            crate::commands::from_strings("nacre".into(), "tab".into(), &[index.to_string()])?;
        assert!(crate::commands::map_views(call).is_err());
    }
    Ok(())
}

#[test]
fn dashboard_extras_have_complete_state_defaults_and_project_rows() -> Result<()> {
    for page in Page::EXTRAS {
        let harness = extra_harness(page, BTreeMap::new(), 1.)?;
        let defaults = harness.session.stores.values();
        let unavailable =
            Dashboard::new(page, Arc::new(ReadOnly::unavailable()?), None, false).project();
        assert_eq!(unavailable["dashboard.ready"], Value::Bool(false));
        assert!(!unavailable.contains_key("dashboard.clock"));

        let data = fixture(page.name());
        assert!(checked(&page.topic(), &data)?.valid());
        let secondary = extra_secondary(page);
        if let Some(audio) = &secondary {
            assert!(checked("audio", audio)?.valid());
        }
        let projected = view(page, data, secondary).project();
        assert_eq!(projected["dashboard.ready"], Value::Bool(true));
        assert_eq!(projected["dashboard.stale"], Value::Bool(false));
        for key in projected.keys().filter(|key| key.starts_with("dashboard.")) {
            assert!(
                defaults.contains_key(key),
                "{} state key {key}",
                page.name()
            );
        }
        let rows = |key: &str| match &projected[key] {
            Value::List(list) => list.len(),
            other => panic!("{other:?}"),
        };
        match page {
            // Active first, then history in service order.
            Page::Notifications => assert_eq!(rows("dashboard.rows"), 3),
            // Unpaired devices are hidden; connected devices sort first.
            Page::Devices => {
                assert_eq!(rows("dashboard.rows"), 2);
                assert_eq!(rows("dashboard.secondary"), 2, "outputs and inputs only");
                assert_eq!(
                    projected["dashboard.summary"],
                    Value::Text("Powered on".into())
                );
            }
            Page::Network => {
                assert_eq!(rows("dashboard.rows"), 2);
                assert_eq!(rows("dashboard.secondary"), 2);
                assert_eq!(projected["dashboard.metric"], Value::Text("72%".into()));
                assert_eq!(
                    projected["dashboard.heading"],
                    Value::Text("Preview network".into())
                );
            }
            _ => unreachable!(),
        }
    }
    Ok(())
}

#[test]
fn dashboard_extras_keep_unknown_and_invalid_data_unavailable_and_stale_on_disconnect() -> Result<()>
{
    for page in Page::EXTRAS {
        let invalid = view(
            page,
            json!({"health":{"available":true,"stale":false}}),
            None,
        )
        .project();
        assert_eq!(invalid["dashboard.ready"], Value::Bool(false), "{page:?}");
        let mut stale = fixture(page.name());
        stale["health"]["stale"] = json!(true);
        let projected = view(page, stale, extra_secondary(page)).project();
        assert_eq!(projected["dashboard.stale"], Value::Bool(true), "{page:?}");
        let source = Arc::new(FakeSource::new(fixture(page.name()))?);
        let dashboard = Dashboard::new(page, source.clone(), None, true);
        let before = dashboard.project();
        source.disconnect()?;
        let mut after = dashboard.project();
        assert_eq!(
            after.insert("dashboard.stale".into(), Value::Bool(false)),
            Some(Value::Bool(true))
        );
        assert_eq!(before, after, "{page:?} keeps the last good projection");
    }
    // Network without a primary connection or active AP never invents a signal.
    let mut data = fixture("network");
    data["primary_connection"] = Json::Null;
    data["access_points"]["items"]["ap1"]["active"] = json!(false);
    let projected = view(Page::Network, data, None).project();
    assert_eq!(projected["dashboard.metric"], Value::Text("—".into()));
    assert_eq!(
        projected["dashboard.heading"],
        Value::Text("Not connected".into())
    );
    Ok(())
}

#[test]
fn dashboard_extras_release_sources_on_retirement() -> Result<()> {
    use bead::wayland::{SceneSource, UiEvent};
    use std::sync::atomic::{AtomicUsize, Ordering};
    for page in Page::EXTRAS {
        let main = Arc::new(FakeSource::new(fixture(page.name()))?);
        let secondary = extra_secondary(page).map(|d| Arc::new(FakeSource::new(d).unwrap()));
        let before = (
            Arc::strong_count(&main),
            secondary.as_ref().map(Arc::strong_count),
        );
        let mut harness = extra_harness(page, BTreeMap::new(), 1.)?;
        harness.render()?;
        let mut runtime = crate::reload::Runtime::new(harness.session).with_dashboard(
            page,
            main.clone(),
            secondary.as_ref().map(|s| s.clone() as Arc<dyn Source>),
            None,
            false,
        )?;
        // The dashboard starts asleep: project once (wakes it) before the sources subscribe.
        let scene = runtime
            .session
            .update_model(BTreeMap::new())?
            .ok_or("page state")?;
        runtime.session.commit(scene);
        let events = Arc::new(AtomicUsize::new(0));
        let counter = events.clone();
        runtime.services(Box::new(move |_: UiEvent| {
            counter.fetch_add(1, Ordering::Relaxed);
        }));
        assert_eq!(
            runtime.session.stores.get("dashboard.ready"),
            Some(&Value::Bool(true))
        );
        let subscribed = events.load(Ordering::Relaxed);
        assert!(subscribed > 0);
        drop(runtime);
        assert_eq!(
            (
                Arc::strong_count(&main),
                secondary.as_ref().map(Arc::strong_count)
            ),
            before
        );
        main.publish(fixture(page.name()))?;
        assert_eq!(
            events.load(Ordering::Relaxed),
            subscribed,
            "{page:?} callbacks stop"
        );
        assert_eq!(main.calls(), 0, "extras are read-only");
    }
    Ok(())
}

#[test]
fn dashboard_extras_have_deterministic_pixels_and_only_navigation_actions() -> Result<()> {
    for page in Page::EXTRAS {
        for scale in [1., 1.5] {
            let model = view(page, fixture(page.name()), extra_secondary(page)).project();
            let mut h = extra_harness(page, model, scale)?;
            for node in h.session.view_nodes() {
                assert!(
                    matches!(
                        node.action.as_deref(),
                        None | Some("view.open" | "view.detach" | "dashboard.select")
                    ),
                    "extras execute nothing"
                );
            }
            assert_eq!(
                h.session
                    .view_nodes()
                    .iter()
                    .filter(|n| n.action.is_some())
                    .count(),
                4,
                "four core tabs (no Detach while the window form is off); the selected extra tab is not an action"
            );
            let frame = h.render()?;
            assert!(h.scene().primitives.iter().any(|p| matches!(
                p, bead::render::Primitive::Text { text, .. } if *text == page.title())));
            let golden = root().join(format!(
                "tests/goldens/dashboard-{}-{scale}.png",
                page.name()
            ));
            if std::env::var("BEAD_UPDATE_GOLDENS").as_deref() == Ok("1") {
                frame.save(&golden)?;
            }
            frame.compare(
                &golden,
                Default::default(),
                &std::env::temp_dir().join(format!("bead-dashboard-{}-{scale}-diff", page.name())),
            )?;
        }
    }
    Ok(())
}

#[test]
fn clock_text_follows_the_clock_format() {
    assert_eq!(clock_text("17:57", false), "17:57");
    assert_eq!(clock_text("17:57", true), "5:57 PM");
    assert_eq!(clock_text("00:05", true), "12:05 AM");
    assert_eq!(clock_text("12:00", true), "12:00 PM");
    assert_eq!(clock_text("—", true), "—");
}
