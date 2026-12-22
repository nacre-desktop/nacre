// SPDX-License-Identifier: GPL-3.0-only
//! Opaque widget layout transport. The shell's Luau registry owns validation/composition.
use bead::core::{Value, source::Snapshot};
use std::collections::BTreeMap;

pub const TOPIC: &str = "settings.store.widgets";

fn window_state_path() -> Option<std::path::PathBuf> {
    crate::state::shell_dir()
        .ok()
        .map(|state| state.join("widgets-window.json"))
}

pub(crate) fn restored_window_size(path: &std::path::Path) -> Option<(u32, u32)> {
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    if value.get("version")?.as_u64()? != 1 {
        return None;
    }
    let width = u32::try_from(value.get("width")?.as_u64()?).ok()?;
    let height = u32::try_from(value.get("height")?.as_u64()?).ok()?;
    ((420..=4096).contains(&width) && (360..=4096).contains(&height)).then_some((width, height))
}

fn save_window_size(path: &std::path::Path, (width, height): (u32, u32)) -> std::io::Result<()> {
    if !(420..=4096).contains(&width) || !(360..=4096).contains(&height) {
        return Err(std::io::Error::other("invalid window size"));
    }
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("window size needs a parent"))?;
    std::fs::create_dir_all(parent)?;
    let bytes = serde_json::to_vec(&serde_json::json!({
        "version":1,"width":width,"height":height
    }))
    .map_err(std::io::Error::other)?;
    bead_widgets::atomic_replace(path, &bytes).map_err(widget_store_error)
}

/// Read the active presentation poster for the Widgets app's wallpaper preview fallback.
pub(crate) fn presentation_wallpaper_path() -> Option<String> {
    let state = crate::state::state_home().ok()?;
    presentation_wallpaper_path_from(&state)
}

fn presentation_wallpaper_path_from(state: &std::path::Path) -> Option<String> {
    let path = state.join("nacre/presentation.json");
    let record: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let poster = record.get("poster")?.as_str()?;
    let poster_path = std::path::Path::new(poster);
    (poster_path.is_absolute() && poster_path.is_file())
        .then(|| format!("wallpaper:current:{poster}"))
}

#[path = "widget_drag.rs"]
pub mod widget_drag;

#[path = "status_quick.rs"]
pub mod status_quick;

/// A debounced writer of the last window size, shared by the Widgets and Brain windows.
pub(crate) fn window_size_saver(
    path: std::path::PathBuf,
    thread: &str,
) -> std::sync::Arc<dyn Fn((u32, u32)) + Send + Sync> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name(thread.into())
        .spawn(move || {
            while let Ok(mut size) = receiver.recv() {
                loop {
                    match receiver.recv_timeout(std::time::Duration::from_millis(300)) {
                        Ok(next) => size = next,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                if let Err(error) = save_window_size(&path, size) {
                    eprintln!("WINDOW_SIZE_SAVE_ERROR {error}");
                }
            }
        })
        .expect("window size writer starts");
    std::sync::Arc::new(move |size| {
        let _ = sender.send(size);
    })
}

/// The catalogue and the user's canonical layout share the standalone app's warm first frame.
pub fn window_spec(
    root: std::path::PathBuf,
    palette: std::path::PathBuf,
    colors: bead::render::Palette,
    client: Option<crate::nacre_source::Client>,
    trace: bool,
) -> Result<bead::wayland::WindowSpec, Box<dyn std::error::Error>> {
    use std::sync::Arc;
    let behavior = root.join("widgets/app/behavior.luau");
    let schema = bead::ui::script::Script::load(&std::fs::read(&behavior)?, &behavior)?.schema()?;
    let number = |key: &str| -> Result<u32, Box<dyn std::error::Error>> {
        match schema.get(key) {
            Some(Value::Number(value)) if value.is_finite() && *value > 0. && *value <= 4096. => {
                Ok(*value as u32)
            }
            _ => Err(format!("invalid Widgets app dimension: {key}").into()),
        }
    };
    let default_size = (number("window.width")?, number("window.height")?);
    let state_path = window_state_path();
    let size = state_path
        .as_deref()
        .and_then(restored_window_size)
        .unwrap_or(default_size);
    let min_size = (number("window.min_width")?, number("window.min_height")?);
    let fraction = match (
        schema.get("window.width_fraction"),
        schema.get("window.height_fraction"),
    ) {
        (Some(Value::Number(width)), Some(Value::Number(height)))
            if width.is_finite()
                && height.is_finite()
                && (0.1..=1.).contains(width)
                && (0.1..=1.).contains(height) =>
        {
            (*width, *height)
        }
        _ => return Err("invalid Widgets app output size fraction".into()),
    };
    let mut blank = crate::sound::fallback(colors.get("surface")?);
    blank.motion = None;
    blank.primitives.clear();
    blank.offset = (0., 0.);
    blank.width = size.0 as f32;
    blank.bounds = bead::render::Rect::new(0., 0., size.0 as f32, size.1 as f32);
    let mut warm = bead::ui::Session::new(
        root.clone(),
        "widgets/app/main.luau".into(),
        palette.clone(),
        colors.clone(),
        blank.clone(),
    );
    warm.set_viewport(size.0, size.1);
    let warm_runtime = crate::reload::Runtime::new(warm)
        .with_trace(trace)
        .with_shared_desktop(crate::desktop::start_services(), false)?
        .with_widget_app(client.clone().as_ref(), &root)?;
    let mut warm_runtime = warm_runtime;
    let fallback = warm_runtime
        .warm_frame()
        .map_err(|error| format!("Widgets app first-frame compile failed: {error}"))?;
    drop(warm_runtime);
    let cold = blank;
    let app_root = root.clone();
    let app_palette = palette.clone();
    let app_colors = colors.clone();
    let factory: bead::wayland::WindowFactory = Arc::new(move |_: &[serde_json::Value]| {
        let mut session = bead::ui::Session::new(
            app_root.clone(),
            "widgets/app/main.luau".into(),
            app_palette.clone(),
            app_colors.clone(),
            cold.clone(),
        );
        session.set_viewport(size.0, size.1);
        crate::reload::Runtime::new(session)
            .with_trace(trace)
            .with_shared_desktop(crate::desktop::start_services(), false)
            .and_then(|runtime| runtime.with_widget_app(client.as_ref(), &app_root))
            .map(|runtime| Box::new(runtime) as Box<dyn bead::wayland::SceneSource>)
            .map_err(|error| error.to_string())
    });
    let mut spec =
        bead::wayland::WindowSpec::new("nacre-widgets", "Nacre Widgets", size, fallback, factory);
    spec.command_targets = vec!["bead.widgets".into()];
    spec.min_size = min_size;
    spec.size_for_output = Some(Arc::new(move |output| {
        (
            ((f64::from(output.0) * fraction.0) as u32)
                .max(min_size.0)
                .min(size.0),
            ((f64::from(output.1) * fraction.1) as u32)
                .max(min_size.1)
                .min(size.1),
        )
    }));
    spec.on_resize = state_path.map(|path| window_size_saver(path, "nacre-widgets-size-save"));
    spec.model = Arc::new(|args| open_model(args.first()));
    Ok(spec)
}
/// An open request: a gallery search string, or (B0208 edit mode) the placed instance the user
/// clicked, `{widget, group}`, which opens that widget's page on that copy.
pub(crate) fn open_model(arg: Option<&serde_json::Value>) -> BTreeMap<String, Value> {
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    match arg {
        Some(target @ serde_json::Value::Object(_)) if target["widget"].is_string() => {
            BTreeMap::from([
                ("widgets.search".into(), Value::Text(String::new())),
                (
                    "widgets.selected".into(),
                    Value::Text(text(&target["widget"])),
                ),
                ("widgets.group".into(), Value::Text(text(&target["group"]))),
            ])
        }
        other => BTreeMap::from([(
            "widgets.search".into(),
            Value::Text(other.map(text).unwrap_or_default()),
        )]),
    }
}
/// Compatibility with the original bar's string arguments and instance-owned dropdowns.
pub fn dropdown_view(argument: &Value) -> Option<&str> {
    match argument {
        Value::Text(view) => Some(view),
        Value::List(records) => records.first()?.get("view")?.as_str(),
        _ => None,
    }
}
/// The control centre section a bar click opens, if it has one: each status icon's own (owner
/// 2026-12-14, back from the quick dropdowns of panel-apps D.1), the power button's Session page and
/// the clock's Calendar page (owner 2026-12-17).
/// `status_quick::open_control` maps the kind to its page.
pub fn control_page(kind: &str) -> Option<&'static str> {
    match kind {
        "network" => Some("network"),
        "bluetooth" => Some("bluetooth"),
        "audio" | "sound" => Some("audio"),
        "battery" => Some("battery"),
        "notifications" => Some("notifications"),
        "updates" => Some("updates"),
        "session" => Some("session"),
        "calendar" => Some("calendar"),
        _ => None,
    }
}
pub fn dropdown_hover(argument: &Value) -> bool {
    match argument {
        Value::List(records) => records
            .first()
            .is_some_and(|record| record["trigger"] == "hover"),
        // Legacy authored controls retain their original dwell policy.
        _ => true,
    }
}
/// `settings.set {store:"widgets", key:"layout", value:<document>, rev:<widgets.rev>}`.
/// A singleton record list carries the opaque document through the general UI store.
/// Disconnection/errors retain the previous accepted UI, rather than resetting it.
pub fn values(snapshot: &Snapshot) -> BTreeMap<String, Value> {
    if !snapshot.connected
        || snapshot.data["store"] != "widgets"
        || !snapshot.data["error"].is_null()
    {
        return BTreeMap::new();
    }
    let layout = &snapshot.data["data"]["layout"];
    let documents = if layout.is_null() {
        Vec::new()
    } else if layout.is_object() {
        let mut layout = layout.clone();
        split_status_pill(&mut layout);
        vec![layout]
    } else {
        eprintln!(
            "WIDGET_LAYOUT_ERROR file=settings.store.widgets line=1 message=layout must be an object"
        );
        return BTreeMap::new();
    };
    BTreeMap::from([
        ("widgets.layout".into(), Value::list(documents)),
        (
            "widgets.rev".into(),
            Value::Number(snapshot.data["rev"].as_u64().unwrap_or(0) as f64),
        ),
    ])
}

/// Panel-apps D.1 (owner 2026-12-11): a saved layout's stock status pill becomes its modules, in the
/// order it showed them, where it stood (a drag's offset goes to each of them, and the bar draws
/// status modules sharing a side or an offset in one pill again, `widgets/registry.luau`). The
/// recorder, a bar extra until now, joins at the front; a power button the pill held follows in
/// the packed row (D1). The first edit saves the split layout; other pills stay containers.
fn split_status_pill(layout: &mut serde_json::Value) {
    use serde_json::Value as Json;
    let Some(items) = layout
        .pointer_mut("/hosts/top_bar/instances")
        .and_then(Json::as_array_mut)
    else {
        return;
    };
    let Some(at) = items
        .iter()
        .position(|item| item["iid"] == "status-pill" && item["widget"] == "pill")
    else {
        return;
    };
    let recorded = |item: &Json| item["widget"] == "recorder" || item["iid"] == "recorder";
    let unrecorded = !items.iter().any(|item| {
        recorded(item)
            || item["children"]
                .as_array()
                .is_some_and(|nested| nested.iter().any(recorded))
    });
    // A pill that also holds another widget (the Widgets app adds new ones to the first pill, so
    // "weather in the status pill" is common) stays the container it was; only the recorder joins.
    let status = |child: &Json| {
        [
            "recorder",
            "updates",
            "sound",
            "wifi",
            "bluetooth",
            "battery",
            "notifications",
            "clock",
            "power",
        ]
        .iter()
        .any(|widget| child["widget"] == *widget)
    };
    if !items[at]["children"]
        .as_array()
        .is_some_and(|children| children.iter().all(status))
    {
        if let Some(children) = items[at]
            .get_mut("children")
            .and_then(Json::as_array_mut)
            .filter(|_| unrecorded)
        {
            children.insert(
                0,
                serde_json::json!({"iid":"recorder","widget":"recorder","host":"status-pill",
                    "slot":{"region":"left","start":0,"span":1},"settings":{}}),
            );
        }
        return;
    }
    let pill = items.remove(at);
    let order = |item: &Json| {
        let region = ["left", "centre", "right"]
            .iter()
            .position(|region| item["slot"]["region"] == *region)
            .unwrap_or(1);
        (region, item["slot"]["start"].as_f64().unwrap_or(0.))
    };
    let mut children = pill["children"].as_array().cloned().unwrap_or_default();
    // Stable sorts: equal slots keep their saved order, and power goes last.
    children.sort_by(|a, b| {
        order(a)
            .partial_cmp(&order(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    children.sort_by_key(|child| child["iid"] == "power");
    if unrecorded {
        children.insert(
            0,
            serde_json::json!({"iid":"recorder","widget":"recorder","settings":{}}),
        );
    }
    let region = pill["slot"]["region"].clone();
    let offset = pill["slot"]["offset"].clone();
    for child in &mut children {
        let span = child["slot"]["span"].as_u64().unwrap_or(1);
        child["host"] = "top_bar".into();
        child["slot"] = serde_json::json!({"region": region, "start": 0, "span": span});
        if offset.is_number() && child["iid"] != "power" {
            child["slot"]["offset"] = offset.clone();
        }
    }
    let start = pill["slot"]["start"].as_f64().unwrap_or(0.);
    let mut region_items: Vec<Json> = Vec::new();
    let mut index = 0;
    while index < items.len() {
        if items[index]["slot"]["region"] == region {
            region_items.push(items.remove(index));
        } else {
            index += 1;
        }
    }
    region_items.sort_by(|a, b| {
        order(a)
            .partial_cmp(&order(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let before = region_items
        .iter()
        .take_while(|item| order(item).1 < start)
        .count();
    region_items.splice(before..before, children);
    // Contiguous starts in the new order (the bar repacks them by content anyway).
    let mut cursor = 0;
    for item in &mut region_items {
        item["slot"]["start"] = cursor.into();
        cursor += item["slot"]["span"].as_u64().unwrap_or(1);
    }
    items.extend(region_items);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bead::core::source::Source;
    use bead_test::source::FakeSource;
    use serde_json::json;
    #[test]
    fn opaque_layout_preserves_unknown_packages_and_revision() {
        let doc = json!({"version":1,"hosts":{"top_bar":{"instances":[{"widget":"future","settings":{"opaque":[1,2]}}]}}});
        let source =
            FakeSource::new(json!({"store":"widgets","rev":7,"data":{"layout":doc},"error":null}))
                .unwrap();
        let mut snapshot = (*source.snapshot()).clone();
        let projected = values(&snapshot);
        assert_eq!(projected["widgets.rev"], Value::Number(7.));
        assert_eq!(projected["widgets.layout"], Value::list(vec![doc]));
        snapshot.connected = false;
        assert!(values(&snapshot).is_empty());
    }

    /// D.1: a saved stock status pill (here still holding power, as before D1) becomes its modules
    /// in the order it drew them, where it stood, after the recorder and before power; later
    /// widgets follow. A pill a drag stood at an offset hands it to each module but power.
    #[test]
    fn a_saved_status_pill_splits_into_its_modules_in_order() {
        let item = |iid: &str, host: &str, region: &str, start: u32| json!({"iid":iid,"widget":iid,"host":host,"slot":{"region":region,"start":start,"span":1},"settings":{"k":iid}});
        let mut pill = item("status-pill", "top_bar", "right", 0);
        pill["widget"] = "pill".into();
        pill["children"] = json!([
            item("clock", "status-pill", "right", 0),
            item("power", "status-pill", "right", 1),
            item("sound", "status-pill", "centre", 0),
            item("updates", "status-pill", "left", 0),
            item("wifi", "status-pill", "centre", 1),
        ]);
        let saved = |instances: Vec<serde_json::Value>| json!({"version":1,"hosts":{"top_bar":{"tiles":60,"instances":instances}}});
        let split = |pill: serde_json::Value| {
            let doc = saved(vec![
                item("title", "top_bar", "centre", 0),
                pill,
                item("weather", "top_bar", "right", 1),
            ]);
            let source = FakeSource::new(
                json!({"store":"widgets","rev":3,"data":{"layout":doc},"error":null}),
            )
            .unwrap();
            values(&source.snapshot())["widgets.layout"].clone()
        };
        let mut recorder = item("recorder", "top_bar", "right", 0);
        recorder["settings"] = json!({});
        let mut expected = saved(vec![
            item("title", "top_bar", "centre", 0),
            recorder,
            item("updates", "top_bar", "right", 1),
            item("sound", "top_bar", "right", 2),
            item("wifi", "top_bar", "right", 3),
            item("clock", "top_bar", "right", 4),
            item("power", "top_bar", "right", 5),
            item("weather", "top_bar", "right", 6),
        ]);
        assert_eq!(split(pill.clone()), Value::list(vec![expected.clone()]));
        // A layout without the stock pill (or an already split one) passes unchanged.
        let source = FakeSource::new(
            json!({"store":"widgets","rev":4,"data":{"layout":expected},"error":null}),
        )
        .unwrap();
        assert_eq!(
            values(&source.snapshot())["widgets.layout"],
            Value::list(vec![expected.clone()])
        );
        pill["slot"]["offset"] = 58.into();
        for at in 1..=5 {
            expected["hosts"]["top_bar"]["instances"][at]["slot"]["offset"] = 58.into();
        }
        assert_eq!(split(pill), Value::list(vec![expected]));
    }

    #[test]
    fn an_old_layout_split_on_load_keeps_a_recorder_it_already_has() {
        let item = |iid: &str, host: &str| json!({"iid":iid,"widget":iid,"host":host,"slot":{"region":"right","start":0,"span":1}});
        let mut pill = item("status-pill", "top_bar");
        pill["widget"] = "pill".into();
        pill["slot"]["start"] = 1.into();
        pill["children"] = json!([item("wifi", "status-pill")]);
        let doc = json!({"version":1,"hosts":{"top_bar":{"instances":[item("recorder","top_bar"),pill]}}});
        let source =
            FakeSource::new(json!({"store":"widgets","rev":1,"data":{"layout":doc},"error":null}))
                .unwrap();
        let Value::List(docs) = &values(&source.snapshot())["widgets.layout"] else {
            panic!("no layout");
        };
        let iids: Vec<_> = docs[0]["hosts"]["top_bar"]["instances"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["iid"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(iids, ["recorder", "wifi"]);
    }
}

/// Preserve Nacre's established layout error text at its storage adapter.
fn widget_store_error(error: std::io::Error) -> std::io::Error {
    let message = error.to_string();
    let compatible = match message.as_str() {
        "document path needs a file name" => "layout needs a file name",
        "document path needs a parent" => "layout needs a parent",
        "invalid revision stamp" => "invalid widget revision stamp",
        "document exceeds 64KiB" => "widget layout exceeds64KiB",
        "document must be an object" => "widget layout must be an object",
        "document must be an object under 64KiB" => "widget layout must be an object under64KiB",
        _ if message.starts_with("layout revision conflict:") => {
            return std::io::Error::new(
                error.kind(),
                message.replacen(
                    "layout revision conflict:",
                    "widget layout revision conflict:",
                    1,
                ),
            );
        }
        _ => return error,
    };
    std::io::Error::new(error.kind(), compatible)
}

pub fn file_values(path: &std::path::Path) -> BTreeMap<String, Value> {
    let store = bead_widgets::LayoutStore::new(path);
    match store.read_with_report(|error| {
        let error = widget_store_error(std::io::Error::new(error.kind(), error.to_string()));
        eprintln!(
            "WIDGET_LAYOUT_REVISION_ERROR file={} message={error}",
            path.display()
        );
    }) {
        Ok((mut doc, revision)) => {
            split_status_pill(&mut doc);
            BTreeMap::from([
                ("widgets.layout".into(), Value::list(vec![doc])),
                ("widgets.rev".into(), Value::Number(revision as f64)),
            ])
        }
        Err(error) => {
            if path.exists() {
                let error = widget_store_error(error);
                eprintln!(
                    "WIDGET_LAYOUT_ERROR file={} line=1 message={error}",
                    path.display()
                );
            }
            BTreeMap::new()
        }
    }
}

pub fn file_path() -> Option<std::path::PathBuf> {
    std::env::var_os("BEAD_WIDGET_LAYOUT")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(std::path::PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))
                })
                .map(|root| root.join("bead/widgets.json"))
        })
        .filter(|path| path.is_absolute())
}

/// Expected-revision compare-and-swap for Nacre's app-supplied layout path.
pub fn save_file_revisioned(
    path: &std::path::Path,
    document: &serde_json::Value,
    expected: u64,
) -> std::io::Result<u64> {
    bead_widgets::LayoutStore::new(path)
        .write_revisioned(document, expected)
        .map_err(widget_store_error)
}
/// W0: per opt-in data widget, the stores its forms read, as the dashboard projects them (the
/// Weather page's own generic keys gain a `dashboard.weather.` prefix). The editor, app and drag
/// behaviors declare each of them.
pub(crate) const DATA_STORES: [(&str, &[&str]); 5] = [
    (
        "media",
        &[
            "dashboard.state",
            "dashboard.track",
            "dashboard.track_detail",
            "dashboard.artist",
            "dashboard.album",
            "dashboard.metric",
            "dashboard.progress",
            "dashboard.progress.sweep",
            "dashboard.can_previous",
            "dashboard.can_toggle",
            "dashboard.can_next",
            "dashboard.art",
            "dashboard.control",
        ],
    ),
    (
        "weather",
        &[
            "dashboard.weather.ready",
            "dashboard.weather.stale",
            "dashboard.weather.heading",
            "dashboard.weather.summary",
            "dashboard.weather.detail",
            "dashboard.weather.metric",
            "dashboard.weather.rows",
            "dashboard.weather.secondary",
            "dashboard.weather.code",
            "dashboard.weather.day",
            "dashboard.weather.city",
            "dashboard.weather.metrics",
            "dashboard.weather.sun_times",
        ],
    ),
    (
        "calendar",
        &[
            "calendar.ready",
            "calendar.today",
            "calendar.initialized",
            "calendar.follow_today",
            "calendar.year",
            "calendar.month",
            "calendar.first_weekday",
            "dashboard.rows",
            "dashboard.detail",
        ],
    ),
    (
        "system",
        &[
            "dashboard.gauges",
            "dashboard.gauge.cpu.value",
            "dashboard.gauge.cpu.sweep",
            "dashboard.gauge.memory.value",
            "dashboard.gauge.memory.sweep",
            "dashboard.gauge.storage.value",
            "dashboard.gauge.storage.sweep",
            "dashboard.host",
            "dashboard.host.uptime",
        ],
    ),
    // The strip also reads media's stores; its bands come from the spectrum lease, not a view.
    ("media-strip", &SPECTRUM),
];
/// The media strip's visualizer (N0072 `audio.spectrum`): whether a frame is live, then bands 1 to
/// 32, low to high, as byte / 255 (0 while not live). One number store per bar, never a list: a
/// form iterating a list store reads it directly and re-runs the canvas view on every frame,
/// while a store only `ui.bind`-ed to its bar updates without a Luau run.
pub(crate) const SPECTRUM: [&str; 33] = [
    "media.spectrum.live",
    "media.spectrum.1",
    "media.spectrum.2",
    "media.spectrum.3",
    "media.spectrum.4",
    "media.spectrum.5",
    "media.spectrum.6",
    "media.spectrum.7",
    "media.spectrum.8",
    "media.spectrum.9",
    "media.spectrum.10",
    "media.spectrum.11",
    "media.spectrum.12",
    "media.spectrum.13",
    "media.spectrum.14",
    "media.spectrum.15",
    "media.spectrum.16",
    "media.spectrum.17",
    "media.spectrum.18",
    "media.spectrum.19",
    "media.spectrum.20",
    "media.spectrum.21",
    "media.spectrum.22",
    "media.spectrum.23",
    "media.spectrum.24",
    "media.spectrum.25",
    "media.spectrum.26",
    "media.spectrum.27",
    "media.spectrum.28",
    "media.spectrum.29",
    "media.spectrum.30",
    "media.spectrum.31",
    "media.spectrum.32",
];
/// Writes [`SPECTRUM`]: live with each band's byte / 255, or not live and all zero. A store that
/// already holds its value is left out (it would commit as no change), so an identical frame, as in
/// silence or while paused, projects nothing; comparing with `stores` also survives a session
/// rebuild, which resets them.
fn emit_spectrum(
    out: &mut BTreeMap<String, Value>,
    stores: &bead::core::Stores,
    bands: Option<Vec<u8>>,
) {
    let live = Value::Bool(bands.is_some());
    let bands = bands.unwrap_or_else(|| vec![0; 32]);
    let values = std::iter::once(live).chain(
        bands
            .into_iter()
            .map(|b| Value::Number(f64::from(b) / 255.)),
    );
    for (key, value) in SPECTRUM.iter().zip(values) {
        if stores.get(key) != Some(&value) {
            out.insert((*key).into(), value);
        }
    }
}
/// The versions of the stores a projection reads besides its views' sources.
fn inputs(stores: &bead::core::Stores) -> [Option<u64>; 5] {
    [
        "widgets.layout",
        "widgets.draft",
        "widgets.editing",
        "bead.desktop.covered",
        "panel.open",
    ]
    .map(|key| stores.version(key))
}
type Wakeup = std::sync::Arc<dyn Fn(bead::wayland::UiEvent) + Send + Sync>;
const RETRY_CONFIGURE: std::time::Duration = std::time::Duration::from_secs(10);
/// The `audio.spectrum` lease, held only while a strip's visualizer shows playing media.
struct Spectrum {
    topic: std::sync::Arc<dyn bead::core::source::Source>,
    _subscription: bead::core::source::Subscription,
    /// The rate the strips want, and the one this subscription runs at: 0 until configured and
    /// after the link drops (the daemon resets a repeated subscription to 32 bands at 60 Hz).
    want: u8,
    rate: std::sync::Arc<std::sync::atomic::AtomicU8>,
    /// Held until sent: dropping a queued ticket cancels its call.
    call: Option<(crate::nacre_source::CallTicket, u8, usize)>,
    /// Counts link drops: a reply for a call sent before a drop says nothing about the new link.
    epoch: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// After a refused configure, no new try before this.
    retry_at: Option<std::time::Instant>,
}
impl Spectrum {
    fn lease(client: &crate::nacre_source::Client, wakeup: &Wakeup) -> Option<Self> {
        let topic = client.view_topic("audio.spectrum").ok()?;
        let rate = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
        let epoch = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (reset, dropped, wakeup) = (rate.clone(), epoch.clone(), wakeup.clone());
        // An empty model: the worker folds a burst of frames into one staging.
        let subscription = topic
            .subscribe(std::sync::Arc::new(move |snapshot| {
                if !snapshot.connected {
                    reset.store(0, std::sync::atomic::Ordering::Release);
                    dropped.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                }
                wakeup(bead::wayland::UiEvent::Model(BTreeMap::new()));
            }))
            .ok()?;
        Some(Self {
            topic,
            _subscription: subscription,
            want: 0,
            rate,
            call: None,
            epoch,
            retry_at: None,
        })
    }
    /// Once per subscription and rate, after the daemon's first frame: it refuses a configure
    /// that reaches it before the subscription, and the link may send them in either order.
    fn configure(&mut self, client: &crate::nacre_source::Client) {
        use std::sync::atomic::Ordering;
        // The rate counts as set only when the daemon said yes; a failed call is sent again.
        let epoch = self.epoch.load(Ordering::Acquire);
        if let Some((ticket, rate, sent_at)) = &mut self.call {
            let Some(reply) = ticket.try_take() else {
                return;
            };
            // A reply from before a link drop is not about this subscription.
            if *sent_at == epoch {
                match reply {
                    Ok(_) => self.rate.store(*rate, Ordering::Release),
                    Err(_) => {
                        self.retry_at = Some(std::time::Instant::now() + RETRY_CONFIGURE);
                    }
                }
            }
            self.call = None;
        }
        if self.rate.load(Ordering::Acquire) == self.want
            || !self.topic.snapshot().connected
            || self
                .retry_at
                .is_some_and(|at| at > std::time::Instant::now())
        {
            return;
        }
        let Some(boot) = client.status().boot.clone() else {
            return;
        };
        self.call = client
            .begin_call(
                "audio.spectrum.configure".into(),
                serde_json::json!({"bands":"32","rate_hz":self.want}),
                std::time::Duration::from_secs(3),
                crate::nacre_source::CallGuard { boot, version: 1 },
                None,
            )
            .ok()
            .map(|ticket| (ticket, self.want, epoch));
    }
    /// The 32 band bytes, low to high, when they arrive from a connected, available topic.
    fn bands(&self) -> Option<Vec<u8>> {
        use base64::Engine;
        let snapshot = self.topic.snapshot();
        let data = &snapshot.data;
        data["bands"]
            .as_str()
            .filter(|_| snapshot.connected && data["health"]["available"] == true)
            .and_then(|bands| base64::engine::general_purpose::STANDARD.decode(bands).ok())
            .filter(|bytes| bytes.len() == 32)
    }
}
/// W0: the desktop canvas's media, weather, calendar and system data. A widget's page view (and
/// its daemon topic) lives only while the widget is placed on the canvas; while the output is
/// covered it is parked (no lease) and keeps what it showed. Nothing ticks: views wake only on
/// their topics, and project only when a host model reaches the canvas.
pub struct Data {
    choice: crate::dashboard::Choice,
    desktop: Option<std::sync::Arc<bead::services::Desktop>>,
    wakeup: Option<Wakeup>,
    views: BTreeMap<
        &'static str,
        (
            crate::dashboard::Dashboard,
            Vec<bead::core::source::Subscription>,
        ),
    >,
    spectrum: Option<Spectrum>,
    /// The views' epochs (summed) and [`inputs`] at the last full projection.
    seen: (u64, [Option<u64>; 5]),
}
impl Data {
    pub fn new(
        choice: crate::dashboard::Choice,
        desktop: Option<std::sync::Arc<bead::services::Desktop>>,
    ) -> Self {
        Self {
            choice,
            desktop,
            wakeup: None,
            views: BTreeMap::new(),
            spectrum: None,
            seen: Default::default(),
        }
    }
    pub fn set_wakeup(&mut self, wakeup: Wakeup) {
        self.wakeup = Some(wakeup);
    }
    fn subscribe(
        wakeup: &Option<Wakeup>,
        view: &crate::dashboard::Dashboard,
    ) -> Vec<bead::core::source::Subscription> {
        let Some(wakeup) = wakeup else {
            return Vec::new();
        };
        view.subscribe(wakeup.clone()).unwrap_or_else(|_| {
            eprintln!("SOURCE_ERROR code=widget_data_subscription");
            Vec::new()
        })
    }
    /// The data stores for this model update: `incoming` (the host's change) over the canvas's
    /// current `stores` decides what is placed and whether the output is covered.
    pub fn project(
        &mut self,
        stores: &bead::core::Stores,
        incoming: &BTreeMap<String, Value>,
    ) -> BTreeMap<String, Value> {
        let mut out = BTreeMap::new();
        // A spectrum frame: an empty wake that moved nothing the views or placement read.
        let epochs: u64 = self.views.values().map(|(view, _)| view.epoch()).sum();
        if incoming.is_empty() && self.spectrum.is_some() && self.seen == (epochs, inputs(stores)) {
            self.refresh_spectrum(stores, &mut out);
            return out;
        }
        let get = |key: &str| incoming.get(key).or_else(|| stores.get(key));
        let covered = get("bead.desktop.covered") == Some(&Value::Bool(true));
        let editing = get("widgets.editing") == Some(&Value::Bool(true));
        let mut placed = std::collections::BTreeSet::new();
        // The highest rate a strip's visualizer wants. It is opt-in, on only when `true`: at 30 Hz
        // the bars cost ~9 ms of shell CPU per update (Platform, 15b6331bc).
        let mut hz = None;
        for key in ["widgets.layout", "widgets.draft"] {
            if key == "widgets.draft" && !editing {
                continue;
            }
            if let Some(Value::List(documents)) = get(key)
                && let Some(instances) = documents
                    .first()
                    .and_then(|doc| doc["hosts"]["canvas"]["instances"].as_array())
            {
                for item in instances {
                    let Some(widget) = item["widget"].as_str() else {
                        continue;
                    };
                    placed.insert(widget);
                    let settings = &item["settings"];
                    if widget == "media-strip" && settings["visualizer"] == true {
                        let rate = settings["visualizer_hz"].as_f64().unwrap_or(30.);
                        hz = hz.max(Some(rate.round().clamp(1., 60.) as u8));
                    }
                }
            }
        }
        // The strip reads the media widget's data: one view and lease for either or both.
        if placed.contains("media-strip") {
            placed.insert("media");
        }
        // Each view's epoch before it projects: a source event after that forces the next wake.
        let mut epochs = 0;
        for (widget, keys) in DATA_STORES {
            if !placed.contains(widget) {
                self.views.remove(widget);
                continue;
            }
            let wakeup = &self.wakeup;
            match self.views.get_mut(widget) {
                Some((view, subscriptions)) if covered => {
                    if !view.parked() {
                        subscriptions.clear();
                        if view.park().is_err() {
                            self.views.remove(widget);
                        }
                    }
                    continue;
                }
                Some((view, subscriptions)) if view.parked() => {
                    if let Some(fresh) =
                        crate::dashboard::widget_view(&self.choice, widget, self.desktop.as_ref())
                    {
                        view.resume(fresh);
                    }
                    *subscriptions = Self::subscribe(wakeup, view);
                }
                Some(_) => {}
                None if covered => continue,
                None => {
                    let Some(view) =
                        crate::dashboard::widget_view(&self.choice, widget, self.desktop.as_ref())
                    else {
                        continue;
                    };
                    let subscriptions = Self::subscribe(wakeup, &view);
                    self.views.insert(widget, (view, subscriptions));
                }
            }
            let Some((view, _)) = self.views.get(widget) else {
                continue;
            };
            epochs += view.epoch();
            for (key, value) in view.project_with_stores(stores) {
                let key = if widget == "weather" && !key.starts_with("dashboard.weather.") {
                    key.replacen("dashboard.", "dashboard.weather.", 1)
                } else {
                    key
                };
                if keys.contains(&key.as_str()) {
                    out.insert(key, value);
                }
            }
        }
        // The visualizer's lease: a strip shows it, the output is uncovered and media plays.
        let playing = out.get("dashboard.state") == Some(&Value::Text("playing".into()));
        match (
            hz.filter(|_| playing && !covered),
            &self.choice.client,
            &self.wakeup,
        ) {
            (Some(hz), Some(client), Some(wakeup)) => {
                if self.spectrum.is_none() {
                    self.spectrum = Spectrum::lease(client, wakeup);
                }
                if let Some(spectrum) = &mut self.spectrum {
                    spectrum.want = hz;
                }
            }
            _ => {
                if self.spectrum.take().is_some() {
                    emit_spectrum(&mut out, stores, None);
                }
            }
        }
        self.refresh_spectrum(stores, &mut out);
        self.seen = (epochs, inputs(stores));
        out
    }
    fn refresh_spectrum(&mut self, stores: &bead::core::Stores, out: &mut BTreeMap<String, Value>) {
        if let (Some(spectrum), Some(client)) = (&mut self.spectrum, &self.choice.client) {
            spectrum.configure(client);
            emit_spectrum(out, stores, spectrum.bands());
        }
    }
    /// The media widget's cover art, as the dashboard gives its `player-art` image its pixels.
    pub fn attach_art(&self, scene: &mut bead::render::Scene) {
        if let Some((view, _)) = self.views.get("media") {
            view.attach_art(scene);
        }
    }
    /// `dashboard.do` from a canvas form: the dashboard's own transport handling.
    pub fn act(&self, arg: &str, wake: crate::nacre_source::CallWake) {
        if let Some((view, _)) = self.views.get("media").filter(|(view, _)| !view.parked()) {
            view.act(arg, wake);
        }
    }
    /// The leases held: the live views, then the spectrum's.
    #[cfg(test)]
    pub(crate) fn live(&self) -> Vec<&'static str> {
        self.views
            .iter()
            .filter(|(_, (view, _))| !view.parked())
            .map(|(widget, _)| *widget)
            .chain(self.spectrum.as_ref().map(|_| "audio.spectrum"))
            .collect()
    }
}

#[derive(Clone)]
pub struct Inputs {
    pub client: Option<crate::nacre_source::Client>,
    pub desktop: std::sync::Arc<std::sync::OnceLock<std::sync::Arc<bead::services::Desktop>>>,
    pub backend: std::sync::Arc<std::sync::OnceLock<std::sync::Arc<crate::backends::Native>>>,
    pub prefs: Option<std::sync::Arc<dyn bead::core::source::Source>>,
}

/// The desktop canvas is lazy and shares the layout and catalogue with the bar.
pub fn canvas(
    palette: std::path::PathBuf,
    colors: bead::render::Palette,
    inputs: Inputs,
    trace: bool,
) -> Result<bead::wayland::PanelSpec, Box<dyn std::error::Error>> {
    canvas_spec(
        palette,
        colors,
        inputs,
        trace,
        "widgets/editor/canvas.luau",
        false,
    )
}

pub fn drag_preview(
    palette: std::path::PathBuf,
    colors: bead::render::Palette,
    inputs: Inputs,
    trace: bool,
) -> Result<bead::wayland::PanelSpec, Box<dyn std::error::Error>> {
    canvas_spec(
        palette,
        colors,
        inputs,
        trace,
        "widgets/drag/ghost.luau",
        true,
    )
}

/// B0210: the static drop zones shown during a widget drag (above windows, input-empty).
pub fn drag_zones(
    palette: std::path::PathBuf,
    colors: bead::render::Palette,
    inputs: Inputs,
    trace: bool,
) -> Result<bead::wayland::PanelSpec, Box<dyn std::error::Error>> {
    canvas_spec(
        palette,
        colors,
        inputs,
        trace,
        "widgets/drag/zones.luau",
        true,
    )
}

fn canvas_spec(
    palette: std::path::PathBuf,
    colors: bead::render::Palette,
    inputs: Inputs,
    trace: bool,
    entry: &'static str,
    passive: bool,
) -> Result<bead::wayland::PanelSpec, Box<dyn std::error::Error>> {
    canvas_spec_with_root(
        "shell".into(),
        palette,
        colors,
        inputs,
        trace,
        entry,
        passive,
    )
}

pub(crate) fn canvas_spec_with_root(
    shell_root: std::path::PathBuf,
    palette: std::path::PathBuf,
    colors: bead::render::Palette,
    inputs: Inputs,
    trace: bool,
    entry: &'static str,
    passive: bool,
) -> Result<bead::wayland::PanelSpec, Box<dyn std::error::Error>> {
    use bead::{
        render::{Rect, RendererKind},
        wayland::PanelSpec,
    };
    let mut fallback = crate::sound::fallback(colors.get("surface")?);
    fallback.width = 1.;
    fallback.bounds = Rect::new(0., 0., 1., 1.);
    fallback.primitives.clear();
    fallback.motion = None;
    let cold = fallback.clone();
    Ok(PanelSpec {
        app: None,
        window: None,
        position: Some(
            crate::placement::Frame::default().positioner(crate::placement::Attachment::Popout),
        ),
        engages_decorations: false,
        overlay: false,
        // The passive preview retains its hidden, prepared scene briefly between
        // gestures. The host canvas is also retained for the bead retention window when a drop
        // empties it: its session owns the drag's 205 ms retire timer, and releasing it first
        // orphans the ghost overlay on screen.
        retain_when_closed: true,
        passive,
        keyboard_focus: false,
        text_focus_only: false,
        initial_open: false,
        fallback,
        fallback_factory: None,
        renderer: RendererKind::Cpu,
        factory: std::sync::Arc::new(move |open| {
            let session = bead::ui::Session::new(
                shell_root.clone(),
                entry.into(),
                palette.clone(),
                colors.clone(),
                cold.clone(),
            );
            let result = if passive {
                Ok(crate::reload::Runtime::new(session)
                    .with_trace(trace)
                    .with_widget_drag_preview(entry == "widgets/drag/ghost.luau"))
            } else {
                (|| -> Result<_, Box<dyn std::error::Error>> {
                    let mut runtime =
                        crate::reload::Runtime::panel_session(session, open).with_trace(trace);
                    if let Some(backend) = inputs.backend.get() {
                        runtime = runtime.with_backend(backend.clone())?;
                    }
                    if let Some(desktop) = inputs.desktop.get() {
                        runtime = runtime.with_shared_desktop(desktop.clone(), false)?;
                    }
                    runtime = runtime.with_widget_editor(inputs.client.as_ref(), true)?;
                    if let Some(client) = &inputs.client {
                        runtime = runtime.with_session_menu(client.clone())?;
                    }
                    if let Some(prefs) = &inputs.prefs {
                        runtime = runtime.with_prefs(prefs.clone())?;
                    }
                    let choice = crate::dashboard::Choice {
                        client: inputs.client.clone(),
                        fixtures: None,
                        prefs: inputs.prefs.clone(),
                    };
                    runtime = runtime
                        .with_widget_data(Data::new(choice, inputs.desktop.get().cloned()))?;
                    Ok(runtime)
                })()
            };
            let mut runtime = result.map_err(|error| error.to_string())?;
            if !passive {
                let restore = BTreeMap::from([("panel.open".into(), Value::Bool(open))]);
                runtime.session.restore_on_start(restore);
            }
            Ok(Box::new(runtime) as Box<dyn bead::wayland::SceneSource>)
        }),
    })
}

#[cfg(test)]
mod file_tests {
    use super::*;
    #[test]
    fn widget_store_errors_keep_product_wording() {
        assert_eq!(
            widget_store_error(std::io::Error::other("document exceeds 64KiB")).to_string(),
            "widget layout exceeds64KiB"
        );
        assert_eq!(
            widget_store_error(std::io::Error::other("document must be an object")).to_string(),
            "widget layout must be an object"
        );
        assert_eq!(
            widget_store_error(std::io::Error::other(
                "layout revision conflict: expected 2, found 3"
            ))
            .to_string(),
            "widget layout revision conflict: expected 2, found 3"
        );
    }

    #[test]
    fn widget_window_size_restore_accepts_only_bounded_versioned_dimensions() {
        let path = std::env::temp_dir().join(format!(
            "bead-widget-window-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, br#"{"version":1,"width":1080,"height":760}"#).unwrap();
        assert_eq!(restored_window_size(&path), Some((1080, 760)));
        std::fs::write(&path, br#"{"version":2,"width":1080,"height":760}"#).unwrap();
        assert_eq!(restored_window_size(&path), None);
        std::fs::write(&path, br#"{"version":1,"width":9000,"height":760}"#).unwrap();
        assert_eq!(restored_window_size(&path), None);
        save_window_size(&path, (960, 700)).unwrap();
        assert_eq!(restored_window_size(&path), Some((960, 700)));
        assert!(save_window_size(&path, (400, 300)).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn presentation_poster_fallback_requires_an_existing_absolute_file() {
        let parent =
            std::env::temp_dir().join(format!("bead-widget-poster-{}", std::process::id()));
        let state = parent.join("state");
        let poster = parent.join("wallpaper.jpg");
        let _ = std::fs::remove_dir_all(&parent);
        std::fs::create_dir_all(state.join("nacre")).unwrap();
        std::fs::write(&poster, b"fixture poster").unwrap();
        let record = state.join("nacre/presentation.json");
        std::fs::write(
            &record,
            serde_json::to_vec(&serde_json::json!({"poster":poster.to_string_lossy()})).unwrap(),
        )
        .unwrap();
        assert_eq!(
            presentation_wallpaper_path_from(&state),
            Some(format!("wallpaper:current:{}", poster.to_string_lossy()))
        );
        std::fs::write(
            &record,
            br#"{"poster":"https://example.invalid/wallpaper"}"#,
        )
        .unwrap();
        assert_eq!(presentation_wallpaper_path_from(&state), None);
        std::fs::remove_dir_all(parent).unwrap();
    }
}
