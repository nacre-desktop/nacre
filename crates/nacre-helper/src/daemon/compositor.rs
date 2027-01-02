//! Read-only topic adapter. The existing compositor reducers and transports own semantics.
use super::{compositor_control::Control, hub::Shared};
use crate::{
    compositor::{backend, hyprland, hyprland_runtime, niri_events, niri_state},
    Result,
};
use serde_json::{json, Map, Value};
use std::{
    cell::RefCell, collections::BTreeMap, io::Cursor, path::PathBuf, rc::Rc, time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, BufReader},
    net::UnixStream,
    sync::oneshot,
};
const MAXIMUM: usize = 4 * 1024 * 1024;
pub type Ready = Rc<RefCell<Option<oneshot::Sender<()>>>>;

fn id(value: &Value) -> Option<String> {
    match value {
        Value::String(id) if !id.is_empty() => Some(id.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
}
fn collection(rows: &Value, keys: &[&str]) -> Result<(Map<String, Value>, Vec<String>)> {
    let mut map = Map::new();
    let mut order = Vec::new();
    for row in rows.as_array().ok_or("Invalid compositor collection")? {
        let key = keys
            .iter()
            .find_map(|key| id(&row[*key]))
            .ok_or("Missing compositor entity ID")?;
        if map.insert(key.clone(), row.clone()).is_some() {
            return Err("Duplicate compositor entity ID".into());
        }
        order.push(key);
    }
    Ok((map, order))
}
/// Project a complete legacy snapshot into stable-key collections, hiding unresolved references.
pub fn project(snapshot: &Value, backend: &str, keyboard: &Value) -> Result<Value> {
    let (mut outputs, output_order) = collection(&snapshot["monitors"], &["name", "id"])?;
    let mut native_outputs = BTreeMap::new();
    for (key, row) in &mut outputs {
        if let Some(native) = id(&row["id"]) {
            native_outputs.insert(native, key.clone());
        }
        if backend == "hyprland" {
            row["nativeId"] = row["id"].clone();
            row["id"] = json!(key);
            row["outputId"] = json!(key);
            let scale = row["scale"]
                .as_f64()
                .filter(|s| s.is_finite() && *s > 0.0)
                .unwrap_or(1.0);
            let (w, h) = (
                row["width"].as_f64().unwrap_or(0.0),
                row["height"].as_f64().unwrap_or(0.0),
            );
            let rotated = row["transform"].as_u64().is_some_and(|t| t % 2 == 1);
            row["logicalWidth"] = json!(if rotated { h / scale } else { w / scale });
            row["logicalHeight"] = json!(if rotated { w / scale } else { h / scale });
        }
    }
    let (mut workspaces, mut workspace_order) =
        collection(&snapshot["workspaces"], &["id", "workspaceId"])?;
    for (key, row) in &mut workspaces {
        if backend == "hyprland" {
            row["nativeId"] = row["id"].clone();
            row["id"] = json!(key);
            row["workspaceId"] = json!(key);
            row["outputId"] = row["monitor"].clone();
        }
    }
    workspaces
        .retain(|_, row| id(&row["outputId"]).is_none_or(|output| outputs.contains_key(&output)));
    workspace_order.retain(|id| workspaces.contains_key(id));
    let (mut windows, mut window_order) =
        collection(&snapshot["windows"], &["windowId", "id", "address"])?;
    for row in windows.values_mut() {
        if backend == "hyprland" {
            row["workspaceId"] = id(&row["workspaceId"])
                .map(Value::String)
                .unwrap_or(Value::Null);
            row["outputId"] = id(&row["outputId"])
                .and_then(|native| native_outputs.get(&native).cloned())
                .map(Value::String)
                .unwrap_or(Value::Null);
            row["nativeMonitorId"] = row["monitor"].clone();
            row["monitor"] = row["outputId"].clone();
        }
    }
    windows.retain(|_, row| {
        id(&row["workspaceId"]).is_none_or(|workspace| workspaces.contains_key(&workspace))
            && id(&row["outputId"]).is_none_or(|output| outputs.contains_key(&output))
    });
    window_order.retain(|id| windows.contains_key(id));
    for row in workspaces.values_mut() {
        if id(&row["activeWindowId"]).is_some_and(|id| !windows.contains_key(&id)) {
            row["activeWindowId"] = Value::Null;
        }
    }
    for row in windows.values_mut() {
        if let Some(workspace) = id(&row["workspaceId"]) {
            row["workspace"] = workspaces.get(&workspace).cloned().unwrap_or(Value::Null);
        }
    }
    for row in outputs.values_mut() {
        if let Some(workspace) = id(&row["activeWorkspace"]["id"]) {
            row["activeWorkspace"] = workspaces.get(&workspace).cloned().unwrap_or(Value::Null);
        }
    }
    let window = id(&snapshot["activeWindow"]["windowId"])
        .or_else(|| id(&snapshot["activeWindow"]["id"]))
        .filter(|id| windows.contains_key(id));
    let workspace = id(&snapshot["activeWorkspace"]["id"])
        .filter(|id| workspaces.contains_key(id))
        .or_else(|| {
            window
                .as_ref()
                .and_then(|window| id(&windows[window]["workspaceId"]))
        });
    let output = id(&snapshot["focusedMonitor"]["name"])
        .filter(|id| outputs.contains_key(id))
        .or_else(|| {
            outputs
                .iter()
                .find(|(_, row)| row["focused"] == true)
                .map(|(id, _)| id.clone())
        });
    let mut capabilities = if backend == "hyprland" {
        hyprland::capabilities()
    } else {
        niri_state::capabilities()
    };
    if backend == "niri" {
        capabilities["workspaceStacks"] = json!(false);
        if let Some(snapshot_capabilities) = snapshot.get("capabilities") {
            for key in [
                "workspaceStacks",
                "pinWindow",
                "windowHide",
                "windowForceKill",
                "windowForceCloseWayland",
                "windowRestore",
                "monitorWorkspaceActions",
            ] {
                if let Some(value) = snapshot_capabilities.get(key) {
                    capabilities[key] = value.clone();
                }
            }
        }
    }
    Ok(
        json!({"backend":backend,"available":true,"error":"","connectionId":snapshot.get("connectionId").cloned().unwrap_or(Value::Null),"outputs":outputs,"outputOrder":output_order,"workspaces":workspaces,"workspaceOrder":workspace_order,"windows":windows,"windowOrder":window_order,"focus":{"windowId":window,"workspaceId":workspace,"outputId":output},"keyboard":keyboard,"capabilities":capabilities,"stacks":snapshot.get("stacks").cloned().unwrap_or_else(||json!([])),"activeStack":snapshot.get("activeStack").cloned().unwrap_or(Value::Null),"overviewOpen":snapshot.get("overviewOpen").cloned().unwrap_or(json!(false)),"overviewHoverSupported":snapshot.get("overviewHoverSupported").cloned().unwrap_or(json!(false)),"overviewHoveredWindowId":snapshot.get("overviewHoveredWindowId").cloned().unwrap_or(Value::Null),"configFailed":snapshot.get("configFailed").cloned().unwrap_or(json!(false))}),
    )
}
fn publish(
    hub: &Shared,
    snapshot: &Value,
    backend: &str,
    keyboard: &Value,
    ready: &Ready,
) -> Result<()> {
    let mut topic = project(snapshot, backend, keyboard)?;
    super::terminal_chats::mark(&mut topic);
    hub.borrow_mut().publish("compositor", topic)?;
    let failures = hub
        .borrow()
        .services
        .get("compositor")
        .and_then(|s| s["failures"].as_u64())
        .unwrap_or(0) as usize;
    hub.borrow_mut()
        .service("compositor", "running", failures)?;
    if let Some(ready) = ready.borrow_mut().take() {
        if ready.send(()).is_err() {
            tracing::debug!("Daemon readiness waiter ended");
        }
    }
    Ok(())
}
async fn line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    partial: &mut Vec<u8>,
) -> Result<Option<Vec<u8>>> {
    loop {
        let bytes = reader.fill_buf().await?;
        if bytes.is_empty() {
            if partial.is_empty() {
                return Ok(None);
            }
            return Err("Incomplete compositor event".into());
        }
        let newline = bytes.iter().position(|byte| *byte == b'\n');
        let count = newline.map_or(bytes.len(), |n| n + 1);
        if partial.len() + count > MAXIMUM {
            return Err("Compositor event exceeds its limit".into());
        }
        partial.extend_from_slice(&bytes[..count]);
        reader.consume(count);
        if newline.is_some() {
            return Ok(Some(std::mem::take(partial)));
        }
    }
}
async fn outputs(control: &Control) -> Result<Map<String, Value>> {
    control
        .with(|backend| {
            let backend::Backend::Niri(backend) = backend else {
                return Err("Expected niri request transport".into());
            };
            let value =
                backend
                    .actions
                    .transport
                    .response("Outputs", Duration::from_secs(10), MAXIMUM)?;
            let outputs = value
                .as_object()
                .cloned()
                .ok_or("Invalid compositor output reply")?;
            Ok(outputs)
        })
        .await
}
fn schedule(due: &mut Option<tokio::time::Instant>, last: tokio::time::Instant, title_only: bool) {
    let now = tokio::time::Instant::now();
    let target = if title_only {
        (last + Duration::from_millis(100)).max(now)
    } else {
        now
    };
    *due = Some(due.map_or(target, |old| old.min(target)));
}
/// Hover and overview captions publish at most once per display frame. A close,
/// focus change, or window removal still uses the immediate semantic schedule.
fn schedule_overview(
    due: &mut Option<tokio::time::Instant>,
    last: tokio::time::Instant,
    state: &niri_state::State,
    event: &Value,
) {
    if event["type"] == "overview-hover" || (state.overview_open == true && title_event(event)) {
        let refresh = state
            .outputs
            .values()
            .filter_map(|output| {
                let mode = output["current_mode"].as_u64()? as usize;
                output["modes"][mode]["refresh_rate"]
                    .as_u64()
                    .filter(|rate| *rate > 0)
            })
            .max()
            .unwrap_or(60_000);
        let frame = Duration::from_nanos(1_000_000_000_000 / refresh);
        let target = (last + frame).max(tokio::time::Instant::now());
        *due = Some(due.map_or(target, |old| old.min(target)));
    } else {
        schedule(due, last, title_event(event));
    }
}
async fn wait_due(due: Option<tokio::time::Instant>) {
    if let Some(due) = due {
        tokio::time::sleep_until(due).await;
    } else {
        std::future::pending::<()>().await;
    }
}
fn niri_keyboard(event: &Value, keyboard: &mut Value) -> Result<bool> {
    let mut changed = false;
    if let Some(payload) = event.get("KeyboardLayoutsChanged") {
        let layouts = payload
            .get("keyboard_layouts")
            .ok_or("Missing keyboard layout snapshot")?;
        let names = layouts["names"]
            .as_array()
            .filter(|names| names.iter().all(Value::is_string))
            .ok_or("Invalid keyboard layouts")?;
        let current = layouts["current_idx"]
            .as_u64()
            .ok_or("Invalid keyboard layout index")?;
        keyboard["names"] = json!(names);
        keyboard["currentIndex"] = json!(current);
        changed = true;
    }
    if let Some(payload) = event.get("KeyboardLayoutSwitched") {
        keyboard["currentIndex"] = json!(payload["idx"]
            .as_u64()
            .ok_or("Invalid keyboard layout index")?);
        changed = true;
    }
    if changed {
        let active = keyboard["currentIndex"]
            .as_u64()
            .and_then(|idx| keyboard["names"].get(idx as usize))
            .cloned();
        if active.is_none() {
            keyboard["currentIndex"] = Value::Null;
        }
        keyboard["activeName"] = active.unwrap_or(json!(""));
    }
    Ok(changed)
}
fn title_event(event: &Value) -> bool {
    event["type"] == "window-title"
        && event
            .get("changes")
            .and_then(Value::as_array)
            .is_none_or(|changes| changes.len() == 1)
}
fn queue_event(events: &mut Vec<Value>, event: Value) -> Result<bool> {
    // Semantic deltas contain only a kind, IDs and small scalar flags. This
    // bounds the pre-publication batch to 256 KiB even for malformed IPC input.
    if serde_json::to_vec(&event)?.len() > 1024 {
        return Err("Niri semantic event exceeds its bound".into());
    }
    if event["type"] == "overview-hover" {
        // The current State holds the latest pointer target; intermediate targets
        // have no semantic side effect and must not fill the bounded event batch.
        if let Some(previous) = events
            .iter_mut()
            .find(|row| row["type"] == "overview-hover")
        {
            *previous = event;
            return Ok(true);
        }
    }
    if title_event(&event) {
        if let Some(previous) = events
            .iter_mut()
            .find(|previous| title_event(previous) && previous["windowId"] == event["windowId"])
        {
            *previous = event;
            return Ok(true);
        }
        if events.len() == nacre_protocol::MAX_EVENTS {
            if let Some(index) = events.iter().position(title_event) {
                events.remove(index);
            } else {
                // State still contains every latest title; intermediate title
                // notifications may coalesce behind the pending semantic burst.
                return Ok(true);
            }
        }
    } else if events.len() == nacre_protocol::MAX_EVENTS {
        return Ok(false);
    }
    events.push(event);
    Ok(true)
}
/// Add the policy ledger's `originOutput`/`originIndex`/`visiting` to niri workspace rows.
/// Additive and optional: absent without a ledger for this socket or an entry for the row.
fn annotate_origins(snapshot: &mut Value, ledger: &Value, socket: &str) {
    if ledger["socket"].as_str() != Some(socket) {
        return;
    }
    let Some(rows) = snapshot["workspaces"].as_array_mut() else {
        return;
    };
    for row in rows {
        let origin = id(&row["id"]).and_then(|id| ledger["origins"].get(&id));
        if let (Some(output), Some(index)) = (
            origin.and_then(|o| o[0].as_str()),
            origin.and_then(|o| o[1].as_u64()),
        ) {
            row["visiting"] = json!(row["outputId"]
                .as_str()
                .is_some_and(|owner| owner != output));
            row["originOutput"] = json!(output);
            row["originIndex"] = json!(index);
        }
    }
}
#[derive(Clone, Copy)]
struct NiriMetadata<'a> {
    connection: &'a str,
    socket: &'a str,
    edge_triggers_active: Option<bool>,
    proportional_x11_widths: bool,
    native: crate::compositor::niri_transport::NacreCapabilities,
}
/// The workspace-session ledger, parsed again only when the file's length or mtime changes: every
/// flush read and parsed it, a few times per workspace switch (interaction CPU D2).
fn with_session_ledger(path: &std::path::Path, use_ledger: impl FnOnce(&Value)) {
    type Stamp = (u64, std::time::SystemTime);
    thread_local! {
        static LEDGER: RefCell<Option<(PathBuf, Stamp, Value)>> = const { RefCell::new(None) };
    }
    let Some(stamp) = std::fs::metadata(path)
        .ok()
        .and_then(|meta| Some((meta.len(), meta.modified().ok()?)))
    else {
        return;
    };
    LEDGER.with(|cached| {
        let mut cached = cached.borrow_mut();
        let current = matches!(&*cached, Some((seen, at, _)) if seen == path && *at == stamp);
        if !current {
            *cached = std::fs::read(path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .map(|ledger| (path.to_path_buf(), stamp, ledger));
        }
        if let Some((_, _, ledger)) = &*cached {
            use_ledger(ledger);
        }
    });
}
fn flush_niri(
    hub: &Shared,
    state: &niri_state::State,
    keyboard: &Value,
    ready: &Ready,
    metadata: NiriMetadata<'_>,
    events: &mut Vec<Value>,
) -> Result<()> {
    let mut snapshot = state.snapshot()?;
    let stacks = snapshot["capabilities"]["workspaceStacks"].clone();
    snapshot["capabilities"] = crate::compositor::niri::capabilities_with_native(metadata.native);
    if metadata.native.workspace_stacks && !stacks.is_null() {
        snapshot["capabilities"]["workspaceStacks"] = stacks;
    } else {
        snapshot["stacks"] = json!([]);
        snapshot["activeStack"] = Value::Null;
    }
    snapshot["connectionId"] = json!(metadata.connection);
    if metadata.native.edge_trigger_cues {
        snapshot["capabilities"]["edge_trigger_cues"] = json!(true);
    }
    if let Ok(paths) = crate::paths::Paths::environment() {
        with_session_ledger(&paths.state.join("workspace-session.json"), |ledger| {
            annotate_origins(&mut snapshot, ledger, metadata.socket)
        });
    }
    publish(hub, &snapshot, "niri", keyboard, ready)?;
    let mut hub = hub.borrow_mut();
    let mut event_metadata = json!({
        "backend":"niri",
        "available":true,
        "connectionId":metadata.connection,
        "capabilities":snapshot["capabilities"]
    });
    if let Some(active) = metadata.edge_triggers_active {
        event_metadata["edgeTriggersActive"] = json!(active);
    }
    if metadata.proportional_x11_widths {
        event_metadata["proportionalX11Widths"] = json!(true);
    }
    hub.publish(super::niri_events::TOPIC, event_metadata)?;
    for event in events.drain(..) {
        hub.event_after(super::niri_events::TOPIC, "niri", event, Some("compositor"))?;
    }
    Ok(())
}
async fn niri(
    hub: Shared,
    control: Control,
    environment: BTreeMap<String, String>,
    ready: Ready,
) -> Result<()> {
    let path = PathBuf::from(
        environment
            .get("NIRI_SOCKET")
            .filter(|s| !s.is_empty())
            .ok_or("Missing compositor socket")?,
    );
    let connection_id = super::niri_events::identity(&path)?;
    let socket = path.to_string_lossy().into_owned();
    let hover = environment
        .get("NACRE_NIRI_HOVER_STREAM")
        .is_none_or(|value| value != "0");
    let capabilities = control
        .with(|backend| {
            let backend::Backend::Niri(backend) = backend else {
                return Err("Expected niri request transport".into());
            };
            let capabilities = backend
                .actions
                .transport
                .nacre_capabilities(Duration::from_millis(500));
            if capabilities.stack_names {
                if let Err(error) =
                    crate::classic_state::publish_stack_names(&backend.paths, backend)
                {
                    tracing::warn!(%error, "Stack names keep Lamella's own colors");
                }
            }
            Ok(capabilities)
        })
        .await?;
    let mut native_capabilities = capabilities;
    let event_path = path.clone();
    let reader = tokio::task::spawn_blocking(move || {
        // Stack support may become available after startup (ConfigLoaded).
        // Negotiate the richer stream independently of the bounded capability probe.
        let socket = niri_events::EventSocket::connect_stacks(&event_path, hover);
        socket.map(niri_events::EventSocket::into_stream)
    })
    .await??;
    let prefix = reader.buffer().to_vec();
    let stream = reader.into_inner();
    stream.set_nonblocking(true)?;
    let mut reader = BufReader::new(Cursor::new(prefix).chain(UnixStream::from_std(stream)?));
    let mut proportional_x11_widths = capabilities.proportional_x11_widths;
    let edge_enabled = capabilities.edge_triggers && capabilities.edge_trigger_cues;
    let edge_socket = if edge_enabled {
        let edge_path = path.clone();
        tokio::task::spawn_blocking(move || {
            niri_events::EventSocket::connect_edge_triggers(&edge_path)
        })
        .await
        .ok()
        .and_then(std::result::Result::ok)
    } else {
        None
    };
    let mut edge_reader = if let Some(edge_socket) = edge_socket {
        let edge_socket = edge_socket.into_stream();
        let prefix = edge_socket.buffer().to_vec();
        let stream = edge_socket.into_inner();
        stream.set_nonblocking(true)?;
        Some(BufReader::new(
            Cursor::new(prefix).chain(UnixStream::from_std(stream)?),
        ))
    } else {
        None
    };
    let initial = outputs(&control).await?;
    let mut state = niri_state::State::new(initial);
    let mut edge_triggers_active = edge_enabled.then_some(edge_reader.is_some());
    let mut partial = Vec::new();
    let mut edge_partial = Vec::new();
    let mut keyboard = json!({"names":[],"currentIndex":null,"activeName":""});
    let mut events = Vec::new();
    let mut due = None;
    let mut last = tokio::time::Instant::now() - Duration::from_millis(100);
    loop {
        // D2: buffered events first, so one switch's burst is applied before the flush timer fires
        // (unbiased, `due` raced the lines already read and one switch flushed two or three times).
        tokio::select! {
                    biased;
                    bytes=line(&mut reader,&mut partial)=>{
                        let event:Value=serde_json::from_slice(&bytes?.ok_or("Compositor event stream ended")?)?;
                        let keyboard_changed=niri_keyboard(&event,&mut keyboard)?;
                        // NN0036: Lamella reports the lock keys; the OSD stops reading the LED once it hears this.
                        if let Some(on)=event["KeyboardLockStateChanged"]["caps_lock"].as_bool() {super::osd::capslock(&hub,Some(on));}
                        let normalized=state.apply(&event)?;
                        if hub.borrow().services.contains_key("niri-widths") {
                            hub.borrow_mut().niri_width_source.update(&state.windows,&event)?;
                        }
                        let refresh=event.get("WorkspacesChanged").is_some()||event.get("ConfigLoaded").is_some();
                        let mut outputs_changed=false;
                        if refresh {let updated=outputs(&control).await?;outputs_changed=state.outputs!=updated;state.outputs=updated;}
                        if event.get("ConfigLoaded").is_some() {
                                    let capabilities=control.with(|backend| {
                                        let backend::Backend::Niri(backend)=backend else {return Err("Expected niri request transport".into());};
                                        Ok(backend.actions.transport.nacre_capabilities(Duration::from_millis(500)))
                                    }).await?;
                                    native_capabilities=capabilities;
                                    // Keep subscribed stacks; flush_niri gates their publication.
                                    proportional_x11_widths=capabilities.proportional_x11_widths;
                                    let enabled=capabilities.edge_triggers && capabilities.edge_trigger_cues;
                            let next=if enabled {
                                let edge_path=path.clone();
                                tokio::task::spawn_blocking(move || niri_events::EventSocket::connect_edge_triggers(&edge_path)).await.ok().and_then(std::result::Result::ok)
                            } else {None};
                            let next_reader=if let Some(socket)=next {
                                let socket=socket.into_stream();
                                let prefix=socket.buffer().to_vec();
                                let stream=socket.into_inner();
                                stream.set_nonblocking(true)?;
                                Some(BufReader::new(Cursor::new(prefix).chain(UnixStream::from_std(stream)?)))
                            } else {None};
                            let next_active=enabled.then_some(next_reader.is_some());
                            if next_active!=edge_triggers_active {
                                edge_triggers_active=next_active;
                                if state.ready.contains("window")&&state.ready.contains("workspace") {
        flush_niri(&hub,&state,&keyboard,&ready,NiriMetadata{connection:&connection_id,socket:&socket,edge_triggers_active,proportional_x11_widths,native:native_capabilities},&mut events)?;
                                    last=tokio::time::Instant::now();due=None;
                                }
                            }
                            edge_reader=next_reader;
                            edge_partial.clear();
                        }
                        if state.ready.contains("window") && state.ready.contains("workspace") && (normalized["type"]!="other" || keyboard_changed || refresh) {
                            if normalized["type"]!="other" {
                                let mut next=vec![normalized.clone()];
                                if let Some(changes)=normalized.get("changes").and_then(Value::as_array) {
                                    for kind in changes.iter().skip(1) {
                                        next.push(json!({"type":kind,"windowId":normalized["windowId"]}));
                                    }
                                }
                                if outputs_changed {next.push(json!({"type":"outputs-changed"}));}
                                for event in next {
                                    if !queue_event(&mut events,event.clone())? {
        flush_niri(&hub,&state,&keyboard,&ready,NiriMetadata{connection:&connection_id,socket:&socket,edge_triggers_active,proportional_x11_widths,native:native_capabilities},&mut events)?;
                                        last=tokio::time::Instant::now();
                                        if !queue_event(&mut events,event)? {return Err("Compositor event batch exceeded its bound".into());}
                                    }
                                }
                            }
                            schedule_overview(&mut due,last,&state,&normalized);
                        }
                    },
                    edge=async {
                        if let Some(reader)=edge_reader.as_mut() {
                            line(reader,&mut edge_partial).await
                        } else {
                            std::future::pending::<Result<Option<Vec<u8>>>>().await
                        }
                    }=>{
                        match edge {
                            Ok(Some(bytes))=>{
                                let event=std::str::from_utf8(&bytes)
                                    .ok()
                                    .and_then(|text|serde_json::from_str::<Value>(text).ok())
                                    .map(|value|niri_events::edge_trigger(&value));
                                match event {
                                    Some(Ok(None))=>{},
                                    Some(Ok(Some(event)))=>{
                                        if state.ready.contains("window")&&state.ready.contains("workspace") {
                                            if !queue_event(&mut events,event.clone())? {
        flush_niri(&hub,&state,&keyboard,&ready,NiriMetadata{connection:&connection_id,socket:&socket,edge_triggers_active,proportional_x11_widths,native:native_capabilities},&mut events)?;
                                                last=tokio::time::Instant::now();
                                                if !queue_event(&mut events,event)? {return Err("Compositor event batch exceeded its bound".into());}
                                            }
                                            schedule(&mut due,last,false);
                                        }
                                    }
                                    _=>{
                                        edge_reader=None;
                                        edge_triggers_active=Some(false);
                                        if state.ready.contains("window")&&state.ready.contains("workspace") {
        flush_niri(&hub,&state,&keyboard,&ready,NiriMetadata{connection:&connection_id,socket:&socket,edge_triggers_active,proportional_x11_widths,native:native_capabilities},&mut events)?;
                                            last=tokio::time::Instant::now();due=None;
                                        }
                                    }
                                }
                            }
                            _=>{
                                edge_reader=None;
                                if edge_triggers_active==Some(true) {
                                    edge_triggers_active=Some(false);
                                    if state.ready.contains("window")&&state.ready.contains("workspace") {
        flush_niri(&hub,&state,&keyboard,&ready,NiriMetadata{connection:&connection_id,socket:&socket,edge_triggers_active,proportional_x11_widths,native:native_capabilities},&mut events)?;
                                        last=tokio::time::Instant::now();due=None;
                                    }
                                }
                            }
                        }
                    },
                    _=wait_due(due)=>{
        flush_niri(&hub,&state,&keyboard,&ready,NiriMetadata{connection:&connection_id,socket:&socket,edge_triggers_active,proportional_x11_widths,native:native_capabilities},&mut events)?;
                        last=tokio::time::Instant::now();due=None;
                    },
                }
    }
}
fn devices(backend: &mut hyprland_runtime::Backend) -> Result<Value> {
    use crate::compositor::hyprland::Transport;
    let reply = backend
        .actions
        .transport
        .run(vec!["devices".into(), "-j".into()], 10.0, true)?;
    Ok(serde_json::from_str(
        reply["stdout"]
            .as_str()
            .ok_or("Missing compositor input reply")?,
    )?)
}
fn hypr_keyboard(devices: &Value) -> Value {
    let mut keyboard = json!({"names":[],"currentIndex":null,"activeName":""});
    if let Some(device) = devices["keyboards"].as_array().and_then(|devices| {
        devices
            .iter()
            .find(|d| d["main"] == true)
            .or_else(|| devices.first())
    }) {
        keyboard["names"] = json!(device["layout"]
            .as_str()
            .unwrap_or("")
            .split(',')
            .filter(|name| !name.is_empty())
            .collect::<Vec<_>>());
        keyboard["activeName"] = json!(device["active_keymap"].as_str().unwrap_or(""));
    }
    keyboard
}
async fn hyprland(hub: Shared, control: Control, ready: Ready) -> Result<()> {
    let (events, initial, initial_keyboard) = control
        .with(move |backend| -> Result<_> {
            let backend::Backend::Hyprland(backend) = backend else {
                return Err("Expected Hyprland request transport".into());
            };
            let mut events = backend.events()?;
            let initial = events
                .next_value()?
                .ok_or("Missing initial compositor snapshot")?;
            let keyboard = hypr_keyboard(&devices(backend)?);
            Ok((events.into_stream(), initial, keyboard))
        })
        .await?;
    let prefix = events.buffer().to_vec();
    let stream = events.into_inner();
    stream.set_nonblocking(true)?;
    let mut reader = BufReader::new(Cursor::new(prefix).chain(UnixStream::from_std(stream)?));
    let mut partial = Vec::new();
    let mut keyboard = initial_keyboard;
    publish(&hub, &initial, "hyprland", &keyboard, &ready)?;
    let mut due = None;
    let mut last = tokio::time::Instant::now();
    let mut keyboard_changed = false;
    let mut outputs_pending = 0;
    loop {
        tokio::select! {
            bytes=line(&mut reader,&mut partial)=>{
                let bytes=bytes?.ok_or("Compositor event stream ended")?;
                let raw=std::str::from_utf8(&bytes)?.trim_end();let event=hyprland::parse_event(raw);
                if event["type"]=="outputs-changed" {
                    outputs_pending+=1;
                    if outputs_pending>nacre_protocol::MAX_EVENTS {return Err("Compositor output event burst exceeds its limit".into());}
                }
                let layout=raw.starts_with("activelayout>>");
                if event["type"]!="other" || layout {keyboard_changed|=layout;schedule(&mut due,last,event["type"]=="window-title");}
            },
            _=wait_due(due)=>{
                let updated=control.with(move|backend|->Result<_>{
                    let backend::Backend::Hyprland(backend)=backend else {return Err("Expected Hyprland request transport".into());};
                    let snapshot=json!({"type":"snapshot","monitors":backend.actions.query("monitors",10.0,None)?,"workspaces":backend.actions.query("workspaces",10.0,None)?,"windows":backend.actions.query("windows",10.0,None)?,"activeWindow":backend.actions.query("active_window",10.0,None)?});
                    let keyboard=if keyboard_changed{Some(hypr_keyboard(&devices(backend)?))}else{None};
                    Ok((snapshot,keyboard))
                }).await?;
                if let Some(updated)=updated.1 {keyboard=updated;}
                publish(&hub,&updated.0,"hyprland",&keyboard,&ready)?;
                for _ in 0..outputs_pending {hub.borrow_mut().event("compositor","outputs-changed",json!({}))?;}
                outputs_pending=0;
                keyboard_changed=false;last=tokio::time::Instant::now();due=None;
            },
        }
    }
}

pub async fn run(
    hub: Shared,
    control: Control,
    environment: BTreeMap<String, String>,
    ready: Ready,
) -> Result<()> {
    let result = match backend::select(&environment)? {
        "niri" => niri(hub.clone(), control, environment, ready).await,
        _ => hyprland(hub.clone(), control, ready).await,
    };
    // NN0036: until a new stream reports Caps Lock, the OSD reads the LED again.
    super::osd::capslock(&hub, None);
    if result.is_err() {
        let mut last = hub
            .borrow()
            .snapshot("compositor")
            .unwrap_or_else(|| json!({}));
        last["available"] = json!(false);
        last["error"] = json!("Compositor connection failed");
        if let Err(error) = hub.borrow_mut().publish("compositor", last) {
            tracing::error!(code=?error.code,"Cannot publish compositor disconnect");
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    /// D2: a flush reuses the parsed session ledger until the file's length or mtime changes.
    #[test]
    fn the_session_ledger_is_parsed_again_only_after_its_file_changes() {
        let path = std::env::temp_dir().join(format!("nacre-ledger-{}.json", std::process::id()));
        let read = || {
            let mut seen = None;
            with_session_ledger(&path, |ledger| seen = Some(ledger.clone()));
            seen
        };
        std::fs::write(&path, br#"{"a":1}"#).unwrap();
        assert_eq!(read(), Some(json!({"a": 1})));
        std::fs::write(&path, br#"{"a":22}"#).unwrap();
        assert_eq!(read(), Some(json!({"a": 22})), "a new length is read");
        let stamp = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::write(&path, br#"{"a":33}"#).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        assert_eq!(
            read(),
            Some(json!({"a": 22})),
            "same length and mtime: the parsed ledger is reused"
        );
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read(), None, "no ledger, no annotation");
    }
    #[test]
    fn overview_hover_events_keep_live_window_data_in_the_topic() -> Result<()> {
        let mut state = niri_state::State::new(Default::default());
        let window = |id, title: &str, focused| {
            json!({
                "id":id,"title":title,"app_id":format!("app-{id}"),
                "workspace_id":null,"is_focused":focused
            })
        };
        state.apply(&json!({"WindowsChanged":{"windows":[
            window(1,"Alpha",true),window(2,"Beta",false)
        ]}}))?;
        state.apply(&json!({"OverviewOpenedOrClosed":{"is_open":true}}))?;
        for id in [Some(1), Some(2), None] {
            state.apply(&json!({"NacreOverviewHoverChanged":{"id":id}}))?;
            let topic = project(&state.snapshot()?, "niri", &json!({}))?;
            assert_eq!(topic["overviewOpen"], true);
            assert_eq!(topic["overviewHoverSupported"], true);
            assert_eq!(
                topic["overviewHoveredWindowId"],
                id.map(|id| json!(format!("niri-window:{id}")))
                    .unwrap_or(Value::Null)
            );
            assert_eq!(topic["focus"]["windowId"], "niri-window:1");
        }
        state.apply(&json!({"NacreOverviewHoverChanged":{"id":2}}))?;
        state.apply(&json!({"WindowOpenedOrChanged":{"window":window(2,"Renamed Beta",false)}}))?;
        let topic = project(&state.snapshot()?, "niri", &json!({}))?;
        assert_eq!(topic["windows"]["niri-window:2"]["title"], "Renamed Beta");
        state.apply(&json!({"WindowClosed":{"id":2}}))?;
        let topic = project(&state.snapshot()?, "niri", &json!({}))?;
        assert!(topic["windows"].get("niri-window:2").is_none());
        assert_eq!(topic["focus"]["windowId"], "niri-window:1");
        state.apply(&json!({"OverviewOpenedOrClosed":{"is_open":false}}))?;
        // A late hover event cannot resurrect a caption after leaving overview.
        state.apply(&json!({"NacreOverviewHoverChanged":{"id":1}}))?;
        let topic = project(&state.snapshot()?, "niri", &json!({}))?;
        assert_eq!(topic["overviewOpen"], false);
        assert_eq!(topic["overviewHoveredWindowId"], Value::Null);
        Ok(())
    }

    #[test]
    fn overview_hover_is_coalesced_at_refresh_rate_and_close_is_immediate() -> Result<()> {
        let mut state = niri_state::State::new(serde_json::from_value(json!({
            "DP-1":{"current_mode":0,"modes":[{"refresh_rate":120000}]}
        }))?);
        state.overview_open = json!(true);
        let hover = json!({"type":"overview-hover"});
        let last = tokio::time::Instant::now() + Duration::from_secs(1);
        let mut due = None;
        let mut events = Vec::new();
        for _ in 0..1000 {
            schedule_overview(&mut due, last, &state, &hover);
            assert!(queue_event(&mut events, hover.clone())?);
        }
        assert_eq!(events.len(), 1);
        assert_eq!(
            due,
            Some(last + Duration::from_nanos(1_000_000_000_000 / 120000))
        );
        let title = json!({"type":"window-title","windowId":"niri-window:2"});
        schedule_overview(&mut due, last, &state, &title);
        assert!(due.unwrap() < last + Duration::from_millis(10));
        state.overview_open = json!(false);
        schedule_overview(&mut due, last, &state, &json!({"type":"overview-changed"}));
        assert!(due.unwrap() < last);
        Ok(())
    }

    #[test]
    fn niri_stack_state_survives_compositor_topic_projection() -> Result<()> {
        let snapshot = json!({
            "monitors":[], "workspaces":[], "windows":[],
            "capabilities":{"workspaceStacks":true},
            "stacks":[{"id":"niri-stack:17","index":1,"name":"work","label":"work","output":"DP-1","active":true,"workspaceIds":["niri-workspace:4"]}],
            "activeStack":"niri-stack:17"
        });
        let projected = project(&snapshot, "niri", &json!({}))?;
        assert_eq!(projected["capabilities"]["workspaceStacks"], true);
        assert_eq!(projected["stacks"][0]["name"], "work");
        assert_eq!(projected["activeStack"], "niri-stack:17");
        let stock = project(
            &json!({"monitors":[],"workspaces":[],"windows":[]}),
            "niri",
            &json!({}),
        )?;
        assert_eq!(stock["capabilities"]["workspaceStacks"], false);
        assert_eq!(stock["stacks"], json!([]));
        Ok(())
    }
    #[test]
    fn niri_origins_come_from_the_ledger_for_this_socket_only() {
        let ledger = json!({"socket":"/run/niri.sock","origins":{"niri-workspace:1":["A",2],"niri-workspace:2":["B",1]}});
        let rows = || json!({"workspaces":[{"id":"niri-workspace:1","outputId":"A"},{"id":"niri-workspace:2","outputId":"A"},{"id":"niri-workspace:3","outputId":"A"}]});
        let mut snapshot = rows();
        annotate_origins(&mut snapshot, &ledger, "/run/niri.sock");
        let w = &snapshot["workspaces"];
        assert_eq!(
            (
                &w[0]["visiting"],
                &w[0]["originOutput"],
                &w[0]["originIndex"]
            ),
            (&json!(false), &json!("A"), &json!(2))
        );
        assert_eq!(
            (&w[1]["visiting"], &w[1]["originOutput"]),
            (&json!(true), &json!("B"))
        );
        assert!(w[2].get("visiting").is_none());
        let mut other = rows();
        annotate_origins(&mut other, &ledger, "/run/other.sock");
        assert_eq!(other, rows());
        let projected = project(
            &{
                let mut s = snapshot.clone();
                s["monitors"] = json!([{"name":"A"}]);
                s["windows"] = json!([]);
                s
            },
            "niri",
            &json!({}),
        )
        .unwrap();
        assert_eq!(
            projected["workspaces"]["niri-workspace:2"]["originOutput"],
            "B"
        );
    }
    #[test]
    fn semantic_batches_bound_bytes_and_count_and_coalesce_only_titles() -> Result<()> {
        let mut events = Vec::new();
        for version in 0..300 {
            assert!(queue_event(
                &mut events,
                json!({"type":"window-title","windowId":"w1","version":version})
            )?);
        }
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["version"], 299);
        for id in 0..255 {
            assert!(queue_event(
                &mut events,
                json!({"type":"window-close","windowId":id})
            )?);
        }
        assert_eq!(events.len(), 256);
        assert!(!queue_event(
            &mut events,
            json!({"type":"window-open","windowId":"next"})
        )?);
        assert!(queue_event(
            &mut events,
            json!({"type":"configuration-reloaded","failed":"x".repeat(1024)})
        )
        .is_err());
        Ok(())
    }
    fn consistent(data: &Value) {
        for row in data["workspaces"].as_object().unwrap().values() {
            if let Some(output) = id(&row["outputId"]) {
                assert!(data["outputs"].get(output).is_some());
            }
            if let Some(window) = id(&row["activeWindowId"]) {
                assert!(data["windows"].get(window).is_some());
            }
        }
        for row in data["windows"].as_object().unwrap().values() {
            if let Some(workspace) = id(&row["workspaceId"]) {
                assert!(data["workspaces"].get(workspace).is_some());
            }
            if let Some(output) = id(&row["outputId"]) {
                assert!(data["outputs"].get(output).is_some());
            }
        }
        for (field, collection) in [
            ("windowId", "windows"),
            ("workspaceId", "workspaces"),
            ("outputId", "outputs"),
        ] {
            if let Some(key) = id(&data["focus"][field]) {
                assert!(data[collection].get(key).is_some());
            }
        }
    }
    #[test]
    fn all_frozen_niri_snapshots_project_without_inventing_or_dangling_entities() -> Result<()> {
        let reference: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/niri-state-reference.json"
        ))?;
        let mut count = 0;
        for case in reference["cases"].as_array().ok_or("Missing cases")? {
            for observation in case["observations"]
                .as_array()
                .ok_or("Missing observations")?
            {
                let snapshot = &observation["snapshot"];
                let data = project(
                    snapshot,
                    "niri",
                    &json!({"names":[],"currentIndex":null,"activeName":""}),
                )?;
                consistent(&data);
                for original in snapshot["windows"].as_array().ok_or("Missing windows")? {
                    if let Some(window) =
                        data["windows"].get(original["windowId"].as_str().ok_or("Missing ID")?)
                    {
                        for field in [
                            "title",
                            "appId",
                            "pid",
                            "geometry",
                            "geometryKnown",
                            "floating",
                            "urgent",
                        ] {
                            assert_eq!(window[field], original[field], "{field}");
                        }
                    }
                }
                count += 1;
            }
        }
        assert!(count > 20);
        Ok(())
    }
    #[test]
    fn hyprland_ids_rotation_and_workspace_references_share_the_same_contract() -> Result<()> {
        let data = project(
            &json!({"monitors":[{"id":7,"name":"output-A","width":1920,"height":1080,"scale":2,"transform":1,"focused":true}],"workspaces":[{"id":1,"monitor":"output-A"}],"windows":[{"id":"0x1","windowId":"0x1","workspaceId":1,"outputId":7,"monitor":7,"title":"Example"},{"id":"0x2","windowId":"0x2","workspaceId":99,"outputId":7}],"activeWindow":{"windowId":"0x1"}}),
            "hyprland",
            &json!({}),
        )?;
        consistent(&data);
        assert_eq!(data["outputs"]["output-A"]["logicalWidth"], 540.0);
        assert_eq!(data["outputs"]["output-A"]["logicalHeight"], 960.0);
        assert_eq!(data["windows"]["0x1"]["workspaceId"], "1");
        assert_eq!(data["windows"]["0x1"]["monitor"], "output-A");
        assert_eq!(data["windows"]["0x1"]["workspace"]["id"], "1");
        assert!(data["windows"].get("0x2").is_none());
        Ok(())
    }
    #[test]
    fn keyboard_events_are_validated_and_a_non_title_update_is_not_delayed() -> Result<()> {
        let mut keyboard = json!({"names":[],"currentIndex":null,"activeName":""});
        niri_keyboard(
            &json!({"KeyboardLayoutsChanged":{"keyboard_layouts":{"names":["One","Two"],"current_idx":0}}}),
            &mut keyboard,
        )?;
        niri_keyboard(&json!({"KeyboardLayoutSwitched":{"idx":1}}), &mut keyboard)?;
        assert_eq!(keyboard["activeName"], "Two");
        assert!(niri_keyboard(
            &json!({"KeyboardLayoutSwitched":{"idx":"invalid"}}),
            &mut keyboard
        )
        .is_err());
        let last = tokio::time::Instant::now();
        let mut due = None;
        schedule(&mut due, last, true);
        assert!(due.unwrap() >= last + Duration::from_millis(100));
        schedule(&mut due, last, false);
        assert!(due.unwrap() < last + Duration::from_millis(100));
        Ok(())
    }
}
