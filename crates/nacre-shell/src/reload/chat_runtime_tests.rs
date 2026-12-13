// SPDX-License-Identifier: GPL-3.0-only
//! B0043: the real sidebar template, typing and keys, against a fake daemon.
// One test at a time owns the process-wide `send_failed` queue, across awaits.
#![allow(clippy::await_holding_lock)]
use super::*;
use crate::chat::tests::{Frame, call_with_timeout, chat_for, lab, meter, root, serial};
use serde_json::json;
use std::time::Duration;

fn runtime(chat: crate::chat::Chat) -> Runtime {
    runtime_section(chat, "chat")
}
fn runtime_section(chat: crate::chat::Chat, section: &str) -> Runtime {
    let chat = chat.with_memory(std::sync::Arc::new(std::sync::Mutex::new(BTreeMap::from(
        [(
            "chat.section".into(),
            bead::core::Value::Text(section.into()),
        )],
    ))));
    let palette = root().join("palette.json");
    let colors = bead::render::Palette::read(&palette).unwrap();
    let cold = crate::sound::fallback(colors.get("surface").unwrap());
    let session = bead::ui::Session::new(root(), "chat/main.luau".into(), palette, colors, cold);
    let mut runtime = Runtime::new(session).with_chat(chat).unwrap();
    runtime.state_file = None;
    runtime.session.restore_on_start(BTreeMap::new());
    runtime.services(Box::new(|_| {}));
    runtime
        .stage(UiEvent::Reload)
        .unwrap()
        .expect("chat template loads");
    runtime.commit();
    runtime
}
fn step(runtime: &mut Runtime, event: UiEvent) {
    runtime.stage(event).unwrap();
    runtime.commit();
}
fn draft(runtime: &Runtime) -> String {
    match runtime.session.stores.get("chat.draft") {
        Some(bead::core::Value::Text(t)) => t.clone(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "current_thread")]
async fn launcher_search_arrows_and_enter_open_service_chat_without_starting_inline_worker() {
    let _guard = serial();
    let mut lab = lab(json!({"available":true,"channels":{}})).await;
    let chat = chat_for(&lab).await;
    let mut runtime = runtime_section(chat, "launcher");
    runtime.viewport(420, 300);
    step(&mut runtime, UiEvent::PanelDetached(true));
    assert_eq!(
        runtime.session.stores.get("view.detached"),
        Some(&bead::core::Value::Bool(true))
    );
    // Detached is the window form (B0521): below its minimum height the view's stage scrolls over the minimum's layout.
    assert_eq!(
        runtime.session.stores.get("chat.height"),
        Some(&bead::core::Value::Number(480.))
    );
    assert_eq!(
        runtime.session.stores.get("bead.focused"),
        Some(&bead::core::Value::Text("chat.search".into()))
    );
    runtime.viewport(534, 600);
    for _ in 0..300 {
        step(&mut runtime, UiEvent::Model(BTreeMap::new()));
        if matches!(runtime.session.stores.get("launcher.chats"), Some(bead::core::Value::List(rows)) if rows.len() == 12)
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        runtime
            .session
            .view_nodes()
            .iter()
            .find(|node| node.id == "chat.recent-chats")
            .and_then(|node| node.scroll_limit)
            .is_some_and(|limit| limit > 0.)
    );
    assert_eq!(call_with_timeout(&mut lab).await.0, "ai.launcher.list");
    step(
        &mut runtime,
        UiEvent::Key {
            text: "brain".into(),
            backspace: false,
        },
    );
    assert_eq!(
        runtime.session.stores.get("launcher.search"),
        Some(&bead::core::Value::Text("brain".into()))
    );
    for _ in 0..5 {
        step(
            &mut runtime,
            UiEvent::Key {
                text: String::new(),
                backspace: true,
            },
        );
    }
    step(
        &mut runtime,
        UiEvent::Command {
            command: "up".into(),
            shift: false,
        },
    );
    assert_eq!(
        runtime.session.stores.get("launcher.selected"),
        Some(&bead::core::Value::Text("k1".into()))
    );
    for _ in 0..8 {
        step(
            &mut runtime,
            UiEvent::Command {
                command: "down".into(),
                shift: false,
            },
        );
    }
    assert_eq!(
        runtime.session.stores.get("launcher.selected"),
        Some(&bead::core::Value::Text("k9".into()))
    );
    assert!(
        matches!(runtime.session.stores.get("launcher.scroll"), Some(bead::core::Value::Number(scroll)) if *scroll > 0.)
    );
    let nodes = runtime.session.view_nodes();
    let viewport = nodes
        .iter()
        .find(|node| {
            node.scroll_store.as_deref() == Some("launcher.scroll") && node.scroll_limit.is_some()
        })
        .expect("launcher list viewport");
    let viewport_rect = bead::ui::rect(&viewport.draw);
    let selected_row = nodes.iter().find(|node| matches!(&node.action_arg, Some(bead::core::Value::Text(arg)) if arg == "launcher:open:k9")).expect("selected row remains rendered");
    let selected_rect = bead::ui::rect(&selected_row.draw);
    assert!(
        selected_rect.y >= viewport_rect.y
            && selected_rect.y + selected_rect.h <= viewport_rect.y + viewport_rect.h,
        "selected row is scrolled into view: selected={selected_rect:?} viewport={viewport_rect:?} scroll={:?}",
        runtime.session.stores.get("launcher.scroll")
    );
    step(
        &mut runtime,
        UiEvent::Command {
            command: "enter".into(),
            shift: false,
        },
    );
    assert_eq!(
        call_with_timeout(&mut lab).await,
        ("ai.launcher.open".into(), json!({"key":"k9"}))
    );
    assert_eq!(
        runtime.session.stores.get("chat.section"),
        Some(&bead::core::Value::Text("launcher".into()))
    );
    assert!(
        lab.calls.try_recv().is_err(),
        "launcher interaction does not start ai.chat.open"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn typing_shift_enter_and_enter_send_the_exact_text_once() {
    let _guard = serial();
    let mut lab = lab(
        json!({"available":true,"channels":{"":{"state":{"defaultProvider":"claude","inWorkspace":false,"provider":"claude","account":"A","title":"T","threadId":"t","model":"","features":[],"composerKey":"k","busy":false,"status":"","error":""},"messages":{}}}}),
    )
    .await;
    let chat = chat_for(&lab).await;
    let _ = meter;
    let mut runtime = runtime(chat);
    for _ in 0..300 {
        step(&mut runtime, UiEvent::Model(BTreeMap::new()));
        if matches!(
            runtime.session.stores.get("chat.can_new"),
            Some(bead::core::Value::Bool(true))
        ) && matches!(runtime.session.stores.get("chat.subtitle"), Some(bead::core::Value::Text(t)) if t.starts_with("Claude"))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        runtime.session.stores.get("bead.focused"),
        Some(&bead::core::Value::Text("chat.composer".into()))
    );
    step(
        &mut runtime,
        UiEvent::Key {
            text: "héllo".into(),
            backspace: false,
        },
    );
    step(
        &mut runtime,
        UiEvent::Command {
            command: "enter".into(),
            shift: true,
        },
    );
    step(
        &mut runtime,
        UiEvent::Key {
            text: "wörld".into(),
            backspace: false,
        },
    );
    assert_eq!(
        draft(&runtime),
        "héllo\nwörld",
        "Shift+Enter breaks the line and sends nothing"
    );
    assert!(lab.calls.try_recv().map_or(true, |c| c.0 == "ai.chat.open"));
    step(
        &mut runtime,
        UiEvent::Command {
            command: "enter".into(),
            shift: false,
        },
    );
    let sent = loop {
        let call = lab.calls.recv().await.unwrap();
        if call.0 == "ai.chat.send" {
            break call;
        }
    };
    assert_eq!(
        sent.1,
        json!({"channel":"","text":"héllo\nwörld","attachments":[]})
    );
    assert_eq!(
        draft(&runtime),
        "",
        "the composer clears once the call is queued"
    );
    // A reply streams in, then Esc closes the panel.
    lab.push
        .send(Frame::Msg(nacre_protocol::Message::Snap {
            topic: "ai.chat".into(),
            seq: 0,
            data: json!({"available":true,"channels":{"":{"state":{"defaultProvider":"claude","inWorkspace":false,"provider":"claude","account":"A","title":"T","threadId":"t","model":"","features":[],"composerKey":"k","busy":true,"status":"Working","error":""},"messages":{"0000000001":{"id":"u","role":"user","text":"héllo\nwörld"},"0000000002":{"id":"a","role":"assistant","text":"hi `there`"}}}}}),
        }))
        .unwrap();
    for _ in 0..300 {
        step(&mut runtime, UiEvent::Model(BTreeMap::new()));
        if matches!(
            runtime.session.stores.get("chat.empty"),
            Some(bead::core::Value::Bool(false))
        ) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        runtime
            .session
            .view_nodes()
            .iter()
            .any(|n| n.id == "chat.actions.stop")
    );
    step(
        &mut runtime,
        UiEvent::Command {
            command: "escape".into(),
            shift: false,
        },
    );
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&bead::core::Value::Bool(false))
    );
}

#[test]
fn unpinned_sidebar_leaves_with_grace_reentry_and_detached_exemption() {
    let _guard = serial();
    let (_, chat) = crate::chat::tests::offline(json!({"available":true,"channels":{}}));
    let mut runtime = runtime(chat);
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "bead.focused".into(),
            bead::core::Value::Text(String::new()),
        )])),
    );
    // Explicit key/click opens stay open on leave; only hover opens auto-close.
    step(&mut runtime, UiEvent::PointerRegion(false));
    assert!(runtime.session.hover_close_deadline().is_none());
    step(&mut runtime, UiEvent::PointerRegion(true));
    step(&mut runtime, UiEvent::PointerRegion(false));
    assert!(runtime.session.hover_close_deadline().is_none());
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "panel.hover_opened".into(),
            bead::core::Value::Bool(true),
        )])),
    );
    let deadline = runtime.session.hover_close_deadline().expect("leave grace");
    assert!(deadline > std::time::Instant::now());
    step(&mut runtime, UiEvent::PointerRegion(true));
    assert!(
        runtime.session.hover_close_deadline().is_none(),
        "reenter cancels close"
    );
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "chat.pinned".into(),
            bead::core::Value::Bool(true),
        )])),
    );
    step(&mut runtime, UiEvent::PointerRegion(false));
    assert!(
        runtime.session.hover_close_deadline().is_none(),
        "pin prevents close"
    );
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "chat.pinned".into(),
            bead::core::Value::Bool(false),
        )])),
    );
    assert!(
        runtime.session.hover_close_deadline().is_some(),
        "unpin outside starts grace"
    );
    step(&mut runtime, UiEvent::PanelDetached(true));
    assert!(
        runtime.session.hover_close_deadline().is_none(),
        "detached panels stay open"
    );
    step(&mut runtime, UiEvent::PanelDetached(false));
    let deadline = runtime.wakeup_at().expect("reattach grace starts");
    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
    assert!(
        remaining > Duration::from_millis(400) && remaining <= Duration::from_millis(450),
        "dock animation outlasts the ordinary leave delay: {remaining:?}"
    );
    std::thread::sleep(
        deadline.saturating_duration_since(std::time::Instant::now()) + Duration::from_millis(5),
    );
    step(&mut runtime, UiEvent::Model(BTreeMap::new()));
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&bead::core::Value::Bool(false))
    );
}

#[test]
fn reattaching_under_the_pointer_cancels_transition_close_and_restores_normal_delay() {
    let _guard = serial();
    let (_, chat) = crate::chat::tests::offline(json!({"available":true,"channels":{}}));
    let mut runtime = runtime(chat);
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([
            (
                "bead.focused".into(),
                bead::core::Value::Text(String::new()),
            ),
            ("panel.hover_opened".into(), bead::core::Value::Bool(true)),
        ])),
    );
    step(&mut runtime, UiEvent::PanelDetached(true));
    step(&mut runtime, UiEvent::PanelDetached(false));
    step(&mut runtime, UiEvent::PointerRegion(true));
    assert!(runtime.reattach_hover_grace_until.is_none());
    assert!(runtime.session.hover_close_deadline().is_none());
    step(&mut runtime, UiEvent::PointerRegion(false));
    let deadline = runtime
        .session
        .hover_close_deadline()
        .expect("later real leave closes normally");
    // chat authors no leave_delay: the shared panel profile's 150 ms applies.
    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
    assert!(
        remaining > Duration::from_millis(135) && remaining <= Duration::from_millis(150),
        "{remaining:?}"
    );
}

#[test]
fn hover_open_leaving_the_lip_without_visiting_the_body_still_closes() {
    let _guard = serial();
    let (_, chat) = crate::chat::tests::offline(json!({"available":true,"channels":{}}));
    let mut runtime = runtime(chat);
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "bead.focused".into(),
            bead::core::Value::Text(String::new()),
        )])),
    );
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "panel.hover_opened".into(),
            bead::core::Value::Bool(true),
        )])),
    );
    assert!(
        runtime.session.hover_close_deadline().is_none(),
        "resting on lip stays open"
    );
    step(&mut runtime, UiEvent::PointerRegion(false));
    let deadline = runtime
        .session
        .hover_close_deadline()
        .expect("lip leave starts grace");
    std::thread::sleep(
        deadline.saturating_duration_since(std::time::Instant::now()) + Duration::from_millis(5),
    );
    step(&mut runtime, UiEvent::Model(BTreeMap::new()));
    assert_eq!(
        runtime.session.stores.get("panel.open"),
        Some(&bead::core::Value::Bool(false))
    );
}

#[test]
fn lip_and_body_hover_are_a_union_even_when_startup_delays_lip_events() {
    let _guard = serial();
    let (_, chat) = crate::chat::tests::offline(json!({"available":true,"channels":{}}));
    let mut runtime = runtime(chat);
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "bead.focused".into(),
            bead::core::Value::Text(String::new()),
        )])),
    );
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([
            ("panel.hover_opened".into(), bead::core::Value::Bool(true)),
            ("panel.anchor_hovered".into(), bead::core::Value::Bool(true)),
        ])),
    );
    step(&mut runtime, UiEvent::PointerRegion(true));
    // An earlier lip leave may be delivered after the body's Wayland enter.
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "panel.anchor_hovered".into(),
            bead::core::Value::Bool(false),
        )])),
    );
    assert!(
        runtime.session.hover_close_deadline().is_none(),
        "pointer remains in body"
    );
    step(&mut runtime, UiEvent::PointerRegion(false));
    assert!(runtime.session.hover_close_deadline().is_some());
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "panel.anchor_hovered".into(),
            bead::core::Value::Bool(true),
        )])),
    );
    assert!(
        runtime.session.hover_close_deadline().is_none(),
        "lip reentry cancels grace"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn panel_hover_lifecycle_preserves_sidebar_warm_policy() {
    let _guard = serial();
    let lab = lab(json!({"available":true,"channels":{}})).await;
    let mut runtime = runtime(chat_for(&lab).await);
    for (opened, anchor, want_opened) in [
        (Some(true), true, true),
        (None, false, true),
        (Some(false), false, false),
        (None, true, false),
    ] {
        step(&mut runtime, UiEvent::PanelHover { opened, anchor });
        assert_eq!(
            runtime.session.stores.get("panel.hover_opened"),
            Some(&bead::core::Value::Bool(want_opened))
        );
        assert_eq!(
            runtime.session.stores.get("panel.anchor_hovered"),
            Some(&bead::core::Value::Bool(anchor))
        );
    }
}

#[test]
fn hover_sidebar_keeps_a_focused_composer_open_outside_both_regions() {
    let _guard = serial();
    let (_, chat) = crate::chat::tests::offline(json!({"available":true,"channels":{}}));
    let mut runtime = runtime(chat);
    step(
        &mut runtime,
        UiEvent::PanelHover {
            opened: Some(true),
            anchor: false,
        },
    );
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "bead.focused".into(),
            bead::core::Value::Text("chat.composer".into()),
        )])),
    );
    step(&mut runtime, UiEvent::PointerRegion(false));
    assert!(runtime.session.hover_close_deadline().is_none());
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "bead.focused".into(),
            bead::core::Value::Text(String::new()),
        )])),
    );
    assert!(runtime.session.hover_close_deadline().is_some());
}

/// ICPU-1 (row 83): the running dot's `ui.pulse` stages every display frame. Those stagings change
/// no store, so the chat projector runs at most every 100 ms of them, not on every frame.
#[test]
fn a_running_chats_pulse_does_not_project_every_frame() {
    let _guard = serial();
    let mut runtime = runtime_section(crate::chat::tests::running_chat(), "launcher");
    runtime.viewport(420, 600);
    step(&mut runtime, UiEvent::Model(BTreeMap::new()));
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = calls.clone();
    runtime.session.set_projector(Box::new(move |_| {
        counter.set(counter.get() + 1);
        Ok(BTreeMap::new())
    }));
    runtime.session.set_frame_interval(Duration::from_millis(1));
    step(&mut runtime, UiEvent::Model(BTreeMap::new()));
    calls.set(0);
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(2));
        step(&mut runtime, UiEvent::Model(BTreeMap::new()));
    }
    assert!(
        calls.get() <= 1,
        "the pulse projected on {} of 10 frames",
        calls.get()
    );
}

/// P1 2026-11-28: a running chat's dot breathes only while the sidebar is fully open. Through its slides
/// and while parked it holds still (a pulse in the sliding layer re-prepared the whole layer each frame).
#[test]
fn a_running_chats_pulse_holds_still_while_the_sidebar_slides() {
    let _guard = serial();
    let mut runtime = runtime_section(crate::chat::tests::running_chat(), "launcher");
    runtime.viewport(420, 600);
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "view.edge".into(),
            bead::core::Value::Text("left".into()),
        )])),
    );
    let pulsing = |runtime: &Runtime| runtime.session.preview_deadline().is_some();
    assert!(pulsing(&runtime), "a shown running chat breathes");
    step(&mut runtime, UiEvent::PanelVisibility(false));
    step(&mut runtime, UiEvent::Model(BTreeMap::new()));
    assert!(
        !pulsing(&runtime),
        "a closing or parked sidebar holds its dot still"
    );
    step(&mut runtime, UiEvent::PanelVisibility(true));
    assert!(
        runtime.session.motion_duration(true).is_some(),
        "the sidebar slides open"
    );
    runtime.presented(0);
    step(&mut runtime, UiEvent::Model(BTreeMap::new()));
    assert!(!pulsing(&runtime), "the opening slide holds the dot still");
    let hold = runtime
        .panel_animation_hold_until
        .expect("the slide holds the view");
    std::thread::sleep(hold.saturating_duration_since(std::time::Instant::now()));
    step(&mut runtime, UiEvent::Model(BTreeMap::new()));
    assert!(
        pulsing(&runtime),
        "the dot breathes again once the sidebar is fully open"
    );
}

/// The docked sidebar is as wide as the frame's side panels on its output (the control centre's width on the
/// other edge); as a pearl it keeps its designed width. It parks warm.
#[test]
fn the_docked_sidebar_is_side_width_wide_and_parks_warm() {
    use crate::placement::Frame;
    let _guard = serial();
    let mut runtime = runtime_section(crate::chat::tests::running_chat(), "launcher");
    let width = |runtime: &Runtime| {
        let number = |key: &str| match runtime.session.stores.get(key) {
            Some(bead::core::Value::Number(n)) => *n,
            other => panic!("{key}: {other:?}"),
        };
        number("chat.inner") + 2. * number("chat.edge")
    };
    step(&mut runtime, UiEvent::Model(BTreeMap::new()));
    assert_eq!(width(&runtime), crate::chat::WIDTH);
    for output in [1920, 2560, 1366] {
        runtime.viewport(output, 1200);
        // An output change on a live sidebar shows at its next projection (at most 100 ms apart, ICPU-1).
        std::thread::sleep(Duration::from_millis(120));
        step(&mut runtime, UiEvent::Model(BTreeMap::new()));
        let side = f64::from(Frame::current().side_width(output as f32));
        assert!((width(&runtime) - side).abs() < 0.01, "{output}");
    }
    std::thread::sleep(Duration::from_millis(120));
    step(&mut runtime, UiEvent::PanelDetached(true));
    step(&mut runtime, UiEvent::Model(BTreeMap::new()));
    assert_eq!(width(&runtime), crate::chat::WIDTH);
    assert_eq!(runtime.warm_retained_bytes(), Some(WARM_CHAT_BYTES));
    // Rule 3's exception: the one outside press that closes every panel leaves a pinned sidebar.
    assert!(runtime.outside_dismiss());
    step(
        &mut runtime,
        UiEvent::Model(BTreeMap::from([(
            "chat.pinned".into(),
            bead::core::Value::Bool(true),
        )])),
    );
    assert!(!runtime.outside_dismiss());
}

/// `nacre close` closes the sidebar as the outside press does: a pinned one stays (rule 3).
#[test]
fn nacre_close_leaves_a_pinned_sidebar_open() {
    let _guard = serial();
    let (_, chat) = crate::chat::tests::offline(json!({"available":true,"channels":{}}));
    let mut runtime = runtime(chat);
    let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let events = sent.clone();
    runtime.wakeup = Some(std::sync::Arc::new(move |event: UiEvent| {
        events.lock().unwrap().push(event)
    }));
    let model = |key: &str, on: bool| {
        UiEvent::Model(BTreeMap::from([(key.into(), bead::core::Value::Bool(on))]))
    };
    let closes = || {
        let sent = std::mem::take(&mut *sent.lock().unwrap());
        let close = |event: &&UiEvent| matches!(event, UiEvent::CompanionVisibility(false));
        sent.iter().filter(close).count()
    };
    for (pinned, expected) in [(true, 0), (false, 1)] {
        step(&mut runtime, model("chat.pinned", pinned));
        closes();
        step(&mut runtime, model(CLOSE_UNPINNED, true));
        assert_eq!(closes(), expected, "pinned: {pinned}");
    }
}

/// Platform stage 6 (hover-open mode): a lip hover opens the in-shell sidebar without telling it (Bead sends a group
/// no PanelHover), and Bead's leave keeps a hover-opened panel open while it reports a focused input. The composer
/// focused ahead for the key must not count until the sidebar is used, or it never closes on leave. The key's open,
/// a press or a key in it do count; and its own leave timer never closes a key- or click-opened sidebar.
#[test]
fn a_lip_opened_sidebar_holds_no_focused_input_until_it_is_used() {
    let _guard = serial();
    let (_, chat) = crate::chat::tests::offline(json!({"available":true,"channels":{}}));
    let mut runtime = runtime(chat);
    assert!(
        runtime.session.surrounding_text().is_some(),
        "the composer is focused ahead"
    );
    step(&mut runtime, UiEvent::PanelVisibility(true));
    assert!(runtime.surrounding_text().is_none() && runtime.outside_dismiss());
    step(
        &mut runtime,
        UiEvent::Key {
            text: "a".into(),
            backspace: false,
        },
    );
    assert!(runtime.surrounding_text().is_some(), "typed in");
    step(&mut runtime, UiEvent::PanelVisibility(false));
    step(&mut runtime, UiEvent::PanelVisibility(true));
    assert!(runtime.surrounding_text().is_none(), "reopened by the lip");
    step(
        &mut runtime,
        UiEvent::PanelHover {
            opened: Some(false),
            anchor: false,
        },
    );
    assert!(runtime.surrounding_text().is_some(), "opened by its key");
    step(&mut runtime, UiEvent::PointerRegion(false));
    assert!(runtime.session.hover_close_deadline().is_none());
}

/// B0419 U5a2: the runtime hands Bead its scroll viewports, or a worker-path scroll burst never
/// sends ScrollSettled (no on_settle, no plane re-bake at rest).
#[test]
fn the_runtime_forwards_its_scroll_viewports() {
    let _guard = serial();
    let mut runtime = runtime_section(crate::chat::tests::running_chat(), "launcher");
    runtime.viewport(420, 600);
    step(&mut runtime, UiEvent::Model(BTreeMap::new()));
    assert!(
        !bead::wayland::SceneSource::scroll_viewports(&runtime).is_empty(),
        "the chat list's ui.Scroll is not handed to Bead"
    );
}

/// D1 section 5: Esc in the chat's window is its header's back (the chat's own host action: a quick chat goes back
/// to the list), never a close.
#[test]
fn esc_in_a_chat_window_goes_back_to_the_list() {
    let _guard = serial();
    let (_, chat) = crate::chat::tests::offline(json!({"available":true,"channels":{}}));
    let mut runtime = runtime(chat);
    runtime.viewport(470, 700);
    step(&mut runtime, UiEvent::PanelDetached(true));
    let quick = ("launcher.quick_chat".into(), bead::core::Value::Bool(true));
    step(&mut runtime, UiEvent::Model(BTreeMap::from([quick])));
    let nodes = runtime.session.view_nodes();
    let back = |id: &str| id == "back" || id.ends_with(".back");
    assert!(
        nodes.iter().any(|node| back(&node.id)),
        "a quick chat has its back"
    );
    step(
        &mut runtime,
        UiEvent::Command {
            command: "escape".into(),
            shift: false,
        },
    );
    let store = |key: &str| runtime.session.stores.get(key).cloned();
    assert_eq!(
        store("chat.section"),
        Some(bead::core::Value::Text("launcher".into()))
    );
    assert_eq!(store("panel.open"), Some(bead::core::Value::Bool(true)));
}

/// B0521: the chat as a window lays out at the window's height, and a resize (Bead's viewport, then Relayout) projects
/// it again; below its minimum the view's stage scrolls over the minimum's layout.
#[test]
fn a_chat_window_follows_its_height() {
    let _guard = serial();
    let (_, chat) = crate::chat::tests::offline(json!({"available":true,"channels":{}}));
    let mut runtime = runtime(chat);
    let height = |runtime: &Runtime| runtime.session.stores.get("chat.height").cloned();
    runtime.viewport(470, 700);
    step(&mut runtime, UiEvent::PanelDetached(true));
    assert_eq!(height(&runtime), Some(bead::core::Value::Number(700.)));
    // Bead's viewport came while the sidebar was still docked (side width of a 470 px output); the window's form
    // then gives it its own width, so nothing is cut at the window's edges.
    let number = |runtime: &Runtime, key: &str| match runtime.session.stores.get(key) {
        Some(bead::core::Value::Number(n)) => *n,
        other => panic!("{key}: {other:?}"),
    };
    assert_eq!(
        number(&runtime, "chat.inner") + 2. * number(&runtime, "chat.edge"),
        crate::chat::WIDTH
    );
    for (window, chat) in [(900, 900.), (300, 480.)] {
        runtime.viewport(470, window);
        step(&mut runtime, UiEvent::Relayout);
        assert_eq!(height(&runtime), Some(bead::core::Value::Number(chat)));
    }
}
