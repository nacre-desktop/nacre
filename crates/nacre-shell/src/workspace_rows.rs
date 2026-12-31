// SPDX-License-Identifier: GPL-3.0-only
//! B0037: the bar's workspace rows, as Nacre's `NacreWorkspaceRow` lists them. Which
//! workspaces show (`workspaceCount`, named slots, occupied extras), the per-row icon
//! (`workspaceIcons`) and the active workspace's window hints (`workspaceWindowHints`)
//! are decided here from the compositor snapshot, so the Luau capsule only draws fields.
//! Window hints are Material category glyphs from the app's desktop entry (as QML), so no
//! image is decoded; the only cache is a bounded map of app id to glyph.
use bead::backends::{Snapshot, Window, Workspace};
use bead::core::Value;
use serde_json::{Value as Json, json};
use std::{cell::RefCell, collections::BTreeMap, collections::HashMap, path::PathBuf};

/// QML `NacreBar.workspaceCount || 6`, `workspaceIcons`, `workspaceWindowHints !== false`.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub count: u32,
    pub icons: Vec<String>,
    pub hints: bool,
    /// Owner 2026-11-14: hints as real app icons (`bar.workspace.style == "icons"`).
    pub app_icons: bool,
    /// Owner 2026-11-14: no three-hint cap and no "+N" (`bar.workspace.overflow == false`).
    pub show_all: bool,
    /// The daemon `compositor` topic's niri origin fields (N0040); empty on Hyprland.
    pub origins: Vec<Origin>,
    /// Terminal windows that run an AI chat, by the daemon's window id.
    pub chats: Vec<String>,
}
/// A workspace's home output and index; `visiting` when it is shown on another output.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    /// Topic workspace id (`niri-workspace:<native id>`).
    pub id: String,
    pub output: String,
    pub index: i64,
    pub visiting: bool,
}
/// Bound on the origin rows kept from the topic (a visitor group per output at most).
const MAX_ORIGINS: usize = 64;
impl Default for View {
    fn default() -> Self {
        Self {
            count: 6,
            icons: Vec::new(),
            hints: true,
            app_icons: false,
            show_all: false,
            origins: Vec::new(),
            chats: Vec::new(),
        }
    }
}
/// The topic workspace rows that carry `originOutput`/`originIndex`, as the
/// `bar.workspace.origins` store. A missing `visiting` is false.
pub fn origin_rows(topic: &Json) -> Vec<Json> {
    topic["workspaces"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, row)| {
            Some(json!({
                "id": id,
                "output": row["originOutput"].as_str()?,
                "index": row["originIndex"].as_i64()?,
                "visiting": row["visiting"] == true,
            }))
        })
        .take(MAX_ORIGINS)
        .collect()
}

/// The topic's terminal windows that run Claude or Codex, as the `bar.workspace.chats` store.
pub fn chat_rows(topic: &Json) -> Vec<Json> {
    topic["windows"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, window)| window["aiChat"] == true)
        .map(|(id, _)| json!({ "id": id }))
        .take(MAX_ORIGINS)
        .collect()
}

/// Current and available Nacre-Niri collections for the collection switcher.
/// The wire snapshot includes detached collections; those remain selectable.
pub fn collection_rows(topic: &Json) -> Vec<Json> {
    topic["collections"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let id = row["id"].as_str()?.to_owned();
            let index = row["index"].as_u64()?;
            let name = row["name"].as_str().filter(|name| !name.trim().is_empty());
            let mut group = serde_json::json!({
                "id": id,
                "label": name.map(str::to_owned).unwrap_or_else(|| index.to_string()),
                "index": index,
                "active": row["active"] == true,
            });
            if let Some(name) = name {
                group["name"] = json!(name);
            }
            if let Some(output) = row["output"].as_str() {
                group["output"] = json!(output);
            }
            Some(group)
        })
        .collect()
}

pub fn collection_stores(topic: &Json, output: Option<&str>) -> BTreeMap<String, Value> {
    let rows = collection_rows(topic);
    let selected_output =
        output.unwrap_or_else(|| topic["focus"]["outputId"].as_str().unwrap_or_default());
    let logical_height = topic["outputs"][selected_output]["logicalHeight"]
        .as_f64()
        .or_else(|| topic["outputs"][selected_output]["height"].as_f64())
        .unwrap_or(360.);
    let current = rows
        .iter()
        .filter(|row| output.is_none_or(|output| row["output"].as_str() == Some(output)))
        .min_by_key(|row| row["active"] != true)
        .and_then(|row| row["id"].as_str())
        .unwrap_or_default()
        .to_owned();
    BTreeMap::from([
        ("bar.collections".into(), Value::list(rows)),
        ("bar.collection.current".into(), Value::Text(current)),
        (
            "bar.collection.connection".into(),
            Value::Text(topic["connectionId"].as_str().unwrap_or_default().into()),
        ),
        (
            "bar.collection.enabled".into(),
            Value::Bool(topic["capabilities"]["workspaceCollections"] == true),
        ),
        (
            "bar.collection.output".into(),
            Value::Text(selected_output.into()),
        ),
        (
            "bar.collection.height".into(),
            Value::Number((logical_height - 110.).clamp(120., 360.)),
        ),
    ])
}
/// While Strand's stock-niri fallback shows an empty workspace, the bar's pill keeps this workspace (a daemon
/// topic id) active, so it neither empties nor animates away; process-wide, one picker at a time.
static FROZEN_ACTIVE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
pub(crate) fn freeze_active(id: Option<String>) {
    *FROZEN_ACTIVE.lock().unwrap_or_else(|p| p.into_inner()) = id;
}
/// `niri-workspace:<n>`, the daemon's id for a local niri workspace id; other backends have none.
fn topic_id(id: &bead::backends::Id) -> Option<String> {
    let mut parts = id.0.split(':');
    (parts.next()? == "niri" && parts.nth(1)? == "workspace")
        .then(|| format!("niri-workspace:{}", parts.next().unwrap_or_default()))
}
/// `niri-window:<n>` or the Hyprland address: the daemon's id for a local window id.
pub fn daemon_window_id(id: &str) -> Option<String> {
    let mut parts = id.splitn(4, ':');
    let (backend, _, kind, native) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (kind == "window" && !native.is_empty()).then(|| match backend {
        "niri" => format!("niri-window:{native}"),
        _ => native.to_owned(),
    })
}
impl View {
    /// Takes the `bar.workspace.*` host stores `Prefs::bar_stores` publishes; true when
    /// the view changed.
    pub fn follow(&mut self, values: &BTreeMap<String, Value>) -> bool {
        let mut next = self.clone();
        if let Some(Value::Number(count)) = values.get("bar.workspace.count") {
            next.count = *count as u32;
        }
        if let Some(Value::List(icons)) = values.get("bar.workspace.icons") {
            next.icons = icons
                .iter()
                .map(|i| i["icon"].as_str().unwrap_or_default().to_owned())
                .collect();
        }
        if let Some(Value::Bool(hints)) = values.get("bar.workspace.hints") {
            next.hints = *hints;
        }
        if let Some(Value::Text(style)) = values.get("bar.workspace.style") {
            next.app_icons = style == "icons";
        }
        if let Some(Value::Bool(overflow)) = values.get("bar.workspace.overflow") {
            next.show_all = !overflow;
        }
        if let Some(Value::List(origins)) = values.get("bar.workspace.origins") {
            next.origins = origins
                .iter()
                .filter_map(|o| {
                    Some(Origin {
                        id: o["id"].as_str()?.to_owned(),
                        output: o["output"].as_str()?.to_owned(),
                        index: o["index"].as_i64()?,
                        visiting: o["visiting"] == true,
                    })
                })
                .take(MAX_ORIGINS)
                .collect();
        }
        if let Some(Value::List(chats)) = values.get("bar.workspace.chats") {
            next.chats = chats
                .iter()
                .filter_map(|c| c["id"].as_str().map(str::to_owned))
                .collect();
        }
        let changed = next != *self;
        *self = next;
        changed
    }
}

/// View plus the bounded glyph cache (the sole state; a few dozen short strings).
#[derive(Default)]
pub struct Rows {
    pub view: View,
    glyphs: RefCell<HashMap<String, &'static str>>,
}
const GLYPH_CACHE: usize = 64;
/// QML `NacreWorkspaceRow` cell and icon geometry (logical px).
const CELL: f64 = 32.;
const HINT: f64 = 18.;
const OVERFLOW: f64 = 20.;
const MAX_HINTS: usize = 3;
/// The bar's right cluster width the QML header subtracts (`root.width - right.width - 220`).
const RIGHT: f64 = 330.;

const SPECIFIC: [(&str, &str); 11] = [
    ("TerminalEmulator", "terminal"),
    ("InstantMessaging", "forum"),
    ("Email", "mail"),
    ("WebBrowser", "language"),
    ("Audio", "music_note"),
    ("Video", "movie"),
    ("Development", "code"),
    ("Game", "sports_esports"),
    ("Graphics", "palette"),
    ("Office", "description"),
    ("Settings", "tune"),
];
const GENERAL: [(&str, &str); 12] = [
    ("AudioVideo", "play_circle"),
    ("Audio", "music_note"),
    ("Video", "movie"),
    ("Development", "code"),
    ("Education", "school"),
    ("Game", "sports_esports"),
    ("Graphics", "palette"),
    ("Network", "language"),
    ("Office", "description"),
    ("Settings", "settings"),
    ("System", "computer"),
    ("Utility", "build"),
];
const OWN: [(&str, &str); 6] = [
    ("ai", "neurology"),
    ("brain", "psychology"),
    ("colors", "palette"),
    ("settings", "tune"),
    ("welcome", "waving_hand"),
    ("control", "tune"),
];

/// `NacreWorkspaceAppIcon.symbol` for a desktop entry's `Categories`.
fn glyph_for(app_id: &str, categories: &[String]) -> &'static str {
    let class = app_id.to_lowercase();
    if let Some(rest) = class.strip_prefix("nacre-") {
        let kind = rest.split('-').next().unwrap_or_default();
        if let Some((_, glyph)) = OWN.iter().find(|(name, _)| *name == kind) {
            return glyph;
        }
    }
    let has = |name: &str| categories.iter().any(|c| c == name);
    if let Some((_, glyph)) = SPECIFIC.iter().find(|(name, _)| has(name)) {
        return glyph;
    }
    categories
        .iter()
        .find_map(|c| GENERAL.iter().find(|(name, _)| name == c))
        .map_or("apps", |(_, glyph)| glyph)
}

/// `Categories=` of `<app id>.desktop` (exact, then lower case) in the XDG data dirs.
fn categories(dirs: &[PathBuf], app_id: &str) -> Vec<String> {
    if app_id.is_empty()
        || app_id.len() > 128
        || app_id.contains(['/', '\0'])
        || app_id.starts_with('.')
    {
        return Vec::new();
    }
    for name in [app_id.to_owned(), app_id.to_lowercase()] {
        for dir in dirs {
            let Ok(file) = std::fs::File::open(dir.join(format!("{name}.desktop"))) else {
                continue;
            };
            let mut text = String::new();
            std::io::Read::read_to_string(&mut std::io::Read::take(file, 64 * 1024), &mut text)
                .ok();
            let mut entry = false;
            for line in text.lines() {
                if line.starts_with('[') {
                    entry = line.trim() == "[Desktop Entry]";
                } else if entry && let Some(list) = line.strip_prefix("Categories=") {
                    return list
                        .split(';')
                        .filter(|c| !c.is_empty())
                        .map(str::to_owned)
                        .collect();
                }
            }
            return Vec::new();
        }
    }
    Vec::new()
}
/// `Icon=` from the hinted desktop entry, when the entry is present in XDG data dirs.
pub(crate) fn desktop_icon_name(app_id: &str) -> Option<String> {
    let app_id = app_id.strip_suffix(".desktop").unwrap_or(app_id);
    if app_id.is_empty()
        || app_id.len() > 128
        || app_id.contains(['/', '\0'])
        || app_id.starts_with('.')
    {
        return None;
    }
    for name in [app_id.to_owned(), app_id.to_lowercase()] {
        for dir in data_dirs() {
            let Ok(file) = std::fs::File::open(dir.join(format!("{name}.desktop"))) else {
                continue;
            };
            let mut text = String::new();
            std::io::Read::read_to_string(&mut std::io::Read::take(file, 64 * 1024), &mut text)
                .ok()?;
            let mut entry = false;
            for line in text.lines() {
                if line.starts_with('[') {
                    entry = line.trim() == "[Desktop Entry]";
                } else if entry && let Some(icon) = line.strip_prefix("Icon=") {
                    let icon = icon.trim();
                    return (!icon.is_empty()).then(|| icon.to_owned());
                }
            }
            return None;
        }
    }
    None
}
fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter()
        .chain(system.split(':').map(PathBuf::from))
        .map(|d| d.join("applications"))
        .collect()
}

impl Rows {
    fn glyph(&self, app_id: &str, dirs: &dyn Fn() -> Vec<PathBuf>) -> &'static str {
        let mut cache = self.glyphs.borrow_mut();
        if let Some(glyph) = cache.get(app_id) {
            return glyph;
        }
        if cache.len() >= GLYPH_CACHE {
            cache.clear();
        }
        let glyph = glyph_for(app_id, &categories(&dirs(), app_id));
        cache.insert(app_id.to_owned(), glyph);
        glyph
    }
    /// A terminal with an AI chat in it shows as Nacre's own chat windows do.
    fn window_glyph(&self, window: &Window, dirs: &dyn Fn() -> Vec<PathBuf>) -> &'static str {
        let chat = !self.view.chats.is_empty()
            && daemon_window_id(&window.id.0).is_some_and(|id| self.view.chats.contains(&id));
        self.glyph(if chat { "nacre-ai" } else { &window.app_id }, dirs)
    }
    /// Shared window category glyph lookup; cache belongs to the open view.
    pub(crate) fn app_glyph(&self, app_id: &str) -> &'static str {
        self.glyph(app_id, &data_dirs)
    }
    /// The `bead.workspaces` model of one output (`None`: every output).
    pub fn rows(&self, snapshot: &Snapshot, output: Option<&str>) -> Vec<Json> {
        self.rows_with(snapshot, output, &data_dirs)
    }
    fn rows_with(
        &self,
        snapshot: &Snapshot,
        output: Option<&str>,
        dirs: &dyn Fn() -> Vec<PathBuf>,
    ) -> Vec<Json> {
        let view = &self.view;
        let output_id = output.and_then(|name| {
            snapshot
                .outputs
                .iter()
                .find(|o| o.name == name)
                .map(|o| &o.id)
        });
        let mine: Vec<&Workspace> = snapshot
            .workspaces
            .iter()
            .filter(|w| {
                output.is_none() || output_id.is_some_and(|id| w.output.as_ref() == Some(id))
            })
            .collect();
        let windows_of = |w: &Workspace| -> Vec<&Window> {
            snapshot
                .windows
                .iter()
                .filter(|win| win.workspace.as_ref() == Some(&w.id))
                .collect()
        };
        let occupied = |w: &Workspace| {
            snapshot
                .windows
                .iter()
                .any(|win| win.workspace.as_ref() == Some(&w.id))
        };
        let origin = |w: &Workspace| {
            let id = topic_id(&w.id)?;
            view.origins.iter().find(|o| o.id == id)
        };
        let visiting = |w: &Workspace| origin(w).map_or(w.visiting, |o| o.visiting);
        let shown: Vec<&Workspace> = if snapshot.capabilities.supports("perOutputWorkspaces") {
            let mut own: Vec<_> = mine.iter().copied().filter(|w| !visiting(w)).collect();
            own.sort_by_key(|w| w.index);
            // Owner 2026-11-30: positions 1..max(count, last with windows, focused), whatever their names, so an
            // unnamed workspace with windows in the middle no longer adds an empty one at the end.
            let last = own
                .iter()
                .filter(|w| w.active || occupied(w))
                .map(|w| w.index)
                .max()
                .unwrap_or(0)
                .max(i64::from(view.count));
            let mut local: Vec<_> = own.iter().copied().filter(|w| w.index <= last).collect();
            if local.is_empty()
                && let Some(first) = own.first()
            {
                local.push(first);
            }
            let mut visitors: Vec<_> = mine
                .iter()
                .copied()
                .filter(|w| visiting(w) && occupied(w))
                .collect();
            visitors.sort_by_key(|w| {
                origin(w).map_or((String::new(), w.index), |o| (o.output.clone(), o.index))
            });
            local.extend(visitors);
            local
        } else {
            let mut rows: Vec<_> = mine
                .iter()
                .copied()
                .filter(|w| {
                    w.index >= 1 && (w.index <= i64::from(view.count) || w.active || occupied(w))
                })
                .collect();
            rows.sort_by_key(|w| w.index);
            rows
        };
        let icon_mode = view.icons.iter().any(|i| !i.is_empty());
        let frozen = FROZEN_ACTIVE
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let held = frozen.as_deref().and_then(|id| {
            shown
                .iter()
                .find(|w| topic_id(&w.id).as_deref() == Some(id))
        });
        let active = held
            .or_else(|| shown.iter().find(|w| w.focused))
            .or_else(|| shown.iter().find(|w| w.active))
            .map(|w| w.id.clone());
        let width = output_id
            .and_then(|id| snapshot.outputs.iter().find(|o| &o.id == id))
            .filter(|o| o.scale > 0.)
            .map_or(1920., |o| f64::from(o.width) / o.scale);
        let available = 170f64.max(720f64.min(width / 2. - 130.).min(width - RIGHT - 220.));
        shown
            .iter()
            .enumerate()
            .map(|(at, w)| {
                let windows = windows_of(w);
                // QML `labelNumber`: a visitor keeps the number it has on its home output.
                let number = origin(w).map_or(w.index, |o| o.index);
                let visitor = visiting(w);
                let home = origin(w).map(|o| o.output.as_str()).filter(|_| visitor);
                let group_start = home.is_some()
                    && (at == 0
                        || shown.get(at - 1).and_then(|p| origin(p)).map(|o| &o.output)
                            != origin(w).map(|o| &o.output));
                let selected = active.as_ref() == Some(&w.id);
                let hinted = selected && view.hints && !icon_mode;
                let count = windows.len();
                let base = shown.len() as f64 * CELL
                    + shown.len().saturating_sub(1) as f64 * 2.
                    + if count > 0 { 4. } else { 0. };
                let cap = if view.show_all { count } else { MAX_HINTS };
                let mut fit = cap
                    .min(count)
                    .min((((available - base) / HINT).floor()).max(0.) as usize);
                while hinted
                    && fit > 0
                    && base + fit as f64 * HINT + if fit < count { OVERFLOW } else { 0. }
                        > available
                {
                    fit -= 1;
                }
                let fit = if hinted { fit } else { 0 };
                let mut row = serde_json::to_value(w).unwrap_or(Json::Null);
                if held.is_some() {
                    row["active"] = json!(selected);
                }
                row["label"] = json!(number.to_string());
                row["visiting"] = json!(visitor);
                row["origin"] = json!(home.unwrap_or_default());
                row["group_start"] = json!(group_start);
                row["icon"] = json!(
                    usize::try_from(number - 1)
                        .ok()
                        .and_then(|i| view.icons.get(i))
                        .map_or("", String::as_str)
                );
                row["icon_mode"] = json!(icon_mode);
                row["occupied"] = json!(count > 0);
                row["urgent"] = json!(w.urgent || windows.iter().any(|win| win.urgent));
                row["shown"] = json!(fit);
                row["hinted"] = json!(hinted && count > 0);
                row["overflow"] = json!(if hinted && count > fit && !view.show_all {
                    format!("+{}", count - fit)
                } else {
                    String::new()
                });
                for slot in 0..fit.max(MAX_HINTS) {
                    let shown_window = windows.get(slot).filter(|_| slot < fit);
                    row[format!("app{}", slot + 1)] =
                        json!(shown_window.map_or("", |win| self.window_glyph(win, dirs)));
                    // The real themed icon (the title's lookup) when the style asks for app icons.
                    row[format!("icon{}", slot + 1)] = json!(
                        shown_window
                            .filter(|_| view.app_icons)
                            .and_then(|win| desktop_icon_name(&win.app_id))
                            .unwrap_or_default()
                    );
                    // The local id; the focus route maps it to the daemon's.
                    row[format!("win{}", slot + 1)] =
                        json!(shown_window.map_or("", |win| win.id.0.as_str()));
                }
                row
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bead::backends::{Capabilities, Id, Output};

    fn workspace(i: i64, name: &str, fixed: bool, active: bool) -> Workspace {
        Workspace {
            id: Id(format!("ws{i}")),
            name: name.into(),
            index: i,
            output: Some(Id("out".into())),
            active,
            focused: active,
            urgent: false,
            fixed_slot: fixed,
            visiting: false,
        }
    }
    fn window(i: usize, ws: i64, app: &str) -> Window {
        Window {
            id: Id(format!("w{i}")),
            title: String::new(),
            app_id: app.into(),
            workspace: Some(Id(format!("ws{ws}"))),
            output: None,
            focused: false,
            floating: false,
            fullscreen: None,
            urgent: false,
        }
    }
    fn snapshot(workspaces: Vec<Workspace>, windows: Vec<Window>, per_output: bool) -> Snapshot {
        let mut capabilities = Capabilities::empty();
        capabilities
            .features
            .insert("perOutputWorkspaces".into(), per_output);
        Snapshot {
            outputs: vec![Output {
                id: Id("out".into()),
                name: "out".into(),
                width: 1920,
                height: 1080,
                scale: 1.,
                refresh_mhz: 60_000,
                x: 0,
                y: 0,
                focused: true,
            }],
            workspaces,
            windows,
            capabilities,
            ..Snapshot::default()
        }
    }
    fn labels(rows: &[Json]) -> Vec<String> {
        rows.iter()
            .map(|r| r["label"].as_str().unwrap().into())
            .collect()
    }
    fn no_dirs() -> Vec<PathBuf> {
        Vec::new()
    }

    #[test]
    fn the_fallbacks_empty_workspace_does_not_take_the_pill_from_the_one_the_user_came_from() {
        let mut came_from = workspace(1, "1", false, false);
        let mut empty = workspace(2, "2", false, true);
        (came_from.id, empty.id) = (
            Id("niri:x:workspace:1".into()),
            Id("niri:x:workspace:2".into()),
        );
        let snap = snapshot(vec![came_from, empty], vec![], false);
        let rows = Rows::default();
        freeze_active(Some("niri-workspace:1".into()));
        let held: Vec<_> = rows
            .rows_with(&snap, Some("out"), &no_dirs)
            .iter()
            .map(|r| r["active"] == true)
            .collect();
        freeze_active(None);
        assert_eq!(held, [true, false]);
    }
    #[test]
    fn follows_the_bar_stores_and_reports_only_real_changes() {
        let mut view = View::default();
        let stores = BTreeMap::from([
            ("bar.workspace.count".into(), Value::Number(4.)),
            (
                "bar.workspace.icons".into(),
                Value::list(vec![json!({"icon": "home"}), json!({"icon": ""})]),
            ),
            ("bar.workspace.hints".into(), Value::Bool(false)),
        ]);
        assert!(view.follow(&stores));
        assert_eq!((view.count, view.icons.len(), view.hints), (4, 2, false));
        assert!(!view.follow(&stores));
    }

    #[test]
    fn per_output_rows_keep_all_own_until_named_slots_fill_the_count() {
        let ws = |named: bool| {
            (1..=4)
                .map(|i| {
                    workspace(
                        i,
                        &if named {
                            format!("nacre-{i}")
                        } else {
                            i.to_string()
                        },
                        named,
                        i == 1,
                    )
                })
                .collect::<Vec<_>>()
        };
        let rows = Rows::default();
        let plain = snapshot(ws(false), vec![], true);
        assert_eq!(
            labels(&rows.rows_with(&plain, Some("out"), &no_dirs)),
            ["1", "2", "3", "4"]
        );
        // Past the count, empty positions are hidden whatever their names.
        let mut spare = ws(true);
        spare.push(workspace(5, "5", false, false));
        let mut crowded = Rows::default();
        crowded.view.count = 3;
        let named = snapshot(spare.clone(), vec![], true);
        assert_eq!(
            labels(&crowded.rows_with(&named, Some("out"), &no_dirs)),
            ["1", "2", "3"]
        );
        let used = snapshot(spare, vec![window(1, 5, "x")], true);
        assert_eq!(
            labels(&crowded.rows_with(&used, Some("out"), &no_dirs)),
            ["1", "2", "3", "4", "5"]
        );
    }

    /// Owner 2026-11-30: seven workspaces, six named and an unnamed one with windows at 2: the bar shows 1-6, not
    /// an empty 7; windows on 7 (or focusing it) show it.
    #[test]
    fn per_output_rows_end_at_the_last_workspace_with_windows_or_the_count() {
        let mut seven: Vec<_> = (1..=6)
            .map(|i| {
                workspace(
                    if i >= 2 { i + 1 } else { i },
                    &format!("nacre-{i}"),
                    true,
                    i == 1,
                )
            })
            .collect();
        seven.insert(1, workspace(2, "2", false, false));
        let busy: Vec<_> = (1..=5).map(|ws| window(ws as usize, ws, "x")).collect();
        let rows = Rows::default();
        let today = snapshot(seven.clone(), busy.clone(), true);
        assert_eq!(
            labels(&rows.rows_with(&today, Some("out"), &no_dirs)),
            ["1", "2", "3", "4", "5", "6"]
        );
        let mut on_seven = busy.clone();
        on_seven.push(window(9, 7, "x"));
        let used = snapshot(seven.clone(), on_seven, true);
        assert_eq!(rows.rows_with(&used, Some("out"), &no_dirs).len(), 7);
        seven[0].active = false;
        seven[6].active = true;
        let focused = snapshot(seven, busy, true);
        assert_eq!(rows.rows_with(&focused, Some("out"), &no_dirs).len(), 7);
    }

    #[test]
    fn each_output_shows_only_its_own_workspaces_and_stack() {
        let on = |i, output: &str, active| {
            let mut ws = workspace(i, &i.to_string(), false, active);
            ws.output = Some(Id(output.into()));
            ws
        };
        let mut two = snapshot(
            vec![on(1, "out", true), on(2, "out", false), on(3, "ext", true)],
            vec![],
            true,
        );
        let mut ext = two.outputs[0].clone();
        (ext.id, ext.name, ext.focused) = (Id("ext".into()), "ext".into(), false);
        two.outputs.push(ext);
        let rows = Rows::default();
        assert_eq!(
            labels(&rows.rows_with(&two, Some("out"), &no_dirs)),
            ["1", "2"]
        );
        assert_eq!(labels(&rows.rows_with(&two, Some("ext"), &no_dirs)), ["3"]);
        let topic = json!({"collections":[
            {"id":"niri-collection:1","index":1,"name":"work","output":"out","active":true},
            {"id":"niri-collection:2","index":2,"name":"play","output":"ext","active":false}
        ]});
        let current =
            |output| collection_stores(&topic, Some(output))["bar.collection.current"].clone();
        assert_eq!(current("out"), Value::Text("niri-collection:1".into()));
        assert_eq!(current("ext"), Value::Text("niri-collection:2".into()));
        // A switch swaps the stacks between the screens (CollectionsChanged): each bar's current follows.
        let swapped = json!({"collections":[
            {"id":"niri-collection:1","index":1,"name":"work","output":"ext","active":false},
            {"id":"niri-collection:2","index":2,"name":"play","output":"out","active":true}
        ]});
        let after =
            |output| collection_stores(&swapped, Some(output))["bar.collection.current"].clone();
        assert_eq!(after("out"), Value::Text("niri-collection:2".into()));
        assert_eq!(after("ext"), Value::Text("niri-collection:1".into()));
    }

    #[test]
    fn visitors_follow_local_rows_only_while_occupied() {
        let mut visitor = workspace(9, "9", false, false);
        visitor.visiting = true;
        let spare = snapshot(
            vec![workspace(1, "1", false, true), visitor.clone()],
            vec![],
            true,
        );
        let rows = Rows::default();
        assert_eq!(
            labels(&rows.rows_with(&spare, Some("out"), &no_dirs)),
            ["1"]
        );
        let used = snapshot(
            vec![workspace(1, "1", false, true), visitor],
            vec![window(1, 9, "x")],
            true,
        );
        assert_eq!(
            labels(&rows.rows_with(&used, Some("out"), &no_dirs)),
            ["1", "9"]
        );
    }

    #[test]
    fn topic_origins_group_visitors_by_home_output_with_their_home_number() {
        let niri = |native: i64, index: i64, active: bool| {
            let mut w = workspace(index, &index.to_string(), false, active);
            w.id = Id(format!("niri:3:workspace:{native}"));
            w
        };
        let on = |native: i64, ws: usize| {
            let mut win = window(ws, 0, "x");
            win.workspace = Some(Id(format!("niri:3:workspace:{native}")));
            win
        };
        let snap = snapshot(
            vec![
                niri(10, 1, true),
                niri(11, 2, false),
                niri(12, 3, false),
                niri(13, 4, false),
            ],
            vec![on(11, 1), on(12, 2), on(13, 3)],
            true,
        );
        let topic = json!({"workspaces":{
            "niri-workspace:10":{"originOutput":"A","originIndex":1,"visiting":false},
            "niri-workspace:11":{"originOutput":"B","originIndex":5,"visiting":true},
            "niri-workspace:12":{"originOutput":"B","originIndex":2,"visiting":true},
            "niri-workspace:13":{"originOutput":"C","originIndex":1,"visiting":true},
            "niri-workspace:14":{"originOutput":"C"},
        }});
        let mut rows = Rows::default();
        let stores = BTreeMap::from([(
            "bar.workspace.origins".to_owned(),
            Value::list(origin_rows(&topic)),
        )]);
        assert_eq!(origin_rows(&topic).len(), 4);
        assert!(rows.view.follow(&stores));
        let listed = rows.rows_with(&snap, Some("out"), &no_dirs);
        let flat = |key: &str| -> Vec<String> {
            listed
                .iter()
                .map(|r| {
                    r[key]
                        .as_str()
                        .map_or_else(|| r[key].to_string(), str::to_owned)
                })
                .collect()
        };
        // Own workspaces first, then visitors by home output and home number.
        assert_eq!(flat("label"), ["1", "2", "5", "1"]);
        assert_eq!(flat("origin"), ["", "B", "B", "C"]);
        assert_eq!(flat("group_start"), ["false", "true", "false", "true"]);
        assert_eq!(flat("visiting"), ["false", "true", "true", "true"]);
        // Without a ledger entry (absent fields) nothing is a visitor.
        let mut bare = Rows::default();
        assert_eq!(
            labels(&bare.rows_with(&snap, Some("out"), &no_dirs)),
            ["1", "2", "3", "4"]
        );
        bare.view.follow(&BTreeMap::from([(
            "bar.workspace.origins".to_owned(),
            Value::list(origin_rows(&json!({"workspaces":{"x":{"originOutput":1}}}))),
        )]));
        assert!(bare.view.origins.is_empty());
    }

    #[test]
    fn collection_topic_projection_uses_name_or_index_and_scopes_current_output() {
        let topic = json!({
            "connectionId":"8:9",
            "collections":[
                {"id":"niri-collection:17","index":1,"name":"work","label":"work","output":"DP-1","active":true},
                {"id":"niri-collection:28","index":2,"name":null,"label":"2","output":null,"active":false}
            ]
        });
        let stores = collection_stores(&topic, Some("DP-1"));
        assert_eq!(
            stores["bar.collections"],
            Value::list(collection_rows(&topic))
        );
        assert_eq!(
            stores["bar.collection.current"],
            Value::Text("niri-collection:17".into())
        );
        assert_eq!(
            stores["bar.collection.connection"],
            Value::Text("8:9".into())
        );
        let other = collection_stores(&topic, Some("DP-2"));
        assert_eq!(other["bar.collection.current"], Value::Text(String::new()));
    }

    #[test]
    fn local_ids_map_to_the_daemon_ids() {
        assert_eq!(
            daemon_window_id("niri:3:window:42").as_deref(),
            Some("niri-window:42")
        );
        assert_eq!(
            daemon_window_id("hyprland:3:window:0x55aa").as_deref(),
            Some("0x55aa")
        );
        assert_eq!(daemon_window_id("niri:3:workspace:4"), None);
        assert_eq!(daemon_window_id("w1"), None);
        assert_eq!(
            topic_id(&Id("niri:3:workspace:7".into())).as_deref(),
            Some("niri-workspace:7")
        );
        assert_eq!(topic_id(&Id("hyprland:3:workspace:7".into())), None);
    }

    #[test]
    fn global_backends_list_the_count_plus_active_and_occupied() {
        let ws: Vec<_> = [1, 2, 8, 12]
            .map(|i| workspace(i, &i.to_string(), false, i == 8))
            .into();
        let mut rows = Rows::default();
        rows.view.count = 3;
        let one = snapshot(ws, vec![window(1, 12, "x")], false);
        assert_eq!(
            labels(&rows.rows_with(&one, Some("out"), &no_dirs)),
            ["1", "2", "8", "12"]
        );
    }

    #[test]
    fn icons_per_number_switch_the_row_to_icon_mode_and_hide_hints() {
        let mut rows = Rows::default();
        rows.view.icons = vec!["home".into(), String::new(), "code".into()];
        let snap = snapshot(
            (1..=3)
                .map(|i| workspace(i, &i.to_string(), false, i == 1))
                .collect(),
            vec![window(1, 1, "x")],
            true,
        );
        let out = rows.rows_with(&snap, Some("out"), &no_dirs);
        let icons: Vec<_> = out.iter().map(|r| r["icon"].as_str().unwrap()).collect();
        assert_eq!(icons, ["home", "", "code"]);
        assert!(
            out.iter()
                .all(|r| r["icon_mode"] == true && r["shown"] == 0)
        );
        assert_eq!(out[0]["occupied"], true);
    }

    #[test]
    fn active_workspace_gets_up_to_three_hints_and_an_overflow_count() {
        let rows = Rows::default();
        // Workspace 2 is occupied too, but only the active pearl carries icons.
        let windows = (0..5)
            .map(|i| window(i, 1, "Foo"))
            .chain((5..7).map(|i| window(i, 2, "Foo")))
            .collect();
        let snap = snapshot(
            vec![
                workspace(1, "1", false, true),
                workspace(2, "2", false, false),
            ],
            windows,
            true,
        );
        let out = rows.rows_with(&snap, Some("out"), &no_dirs);
        assert_eq!(
            (out[0]["shown"].as_u64(), out[0]["overflow"].as_str()),
            (Some(3), Some("+2"))
        );
        assert_eq!(out[0]["app3"], "apps");
        assert_eq!(
            (out[1]["shown"].as_u64(), out[1]["app1"].as_str()),
            (Some(0), Some(""))
        );
        let mut off = Rows::default();
        off.view.hints = false;
        let none = off.rows_with(&snap, Some("out"), &no_dirs);
        assert_eq!(
            (none[0]["shown"].as_u64(), none[0]["overflow"].as_str()),
            (Some(0), Some(""))
        );
    }

    #[test]
    fn show_all_lifts_the_cap_and_app_icons_add_icon_fields() {
        // Owner 2026-11-14: Workspace style "App icons" + overflow off.
        let mut rows = Rows::default();
        rows.view.app_icons = true;
        rows.view.show_all = true;
        let windows = (0..5).map(|i| window(i, 1, "Foo")).collect();
        let snap = snapshot(
            vec![
                workspace(1, "1", false, true),
                workspace(2, "2", false, false),
            ],
            windows,
            true,
        );
        let out = rows.rows_with(&snap, Some("out"), &no_dirs);
        assert_eq!(
            (out[0]["shown"].as_u64(), out[0]["overflow"].as_str()),
            (Some(5), Some(""))
        );
        assert_eq!(out[0]["app5"], "apps");
        // The icon field is present per shown slot (empty when no desktop entry resolves here).
        assert!(out[0]["icon1"].is_string() && out[0]["icon5"].is_string());
        let capped = Rows::default().rows_with(&snap, Some("out"), &no_dirs);
        assert_eq!(capped[0]["overflow"], "+2");
        assert!(capped[0].get("icon1").is_some_and(|v| v == ""));
    }
    #[test]
    fn narrow_bars_allocate_fewer_hints_by_the_qml_width_rule() {
        let rows = Rows::default();
        let windows = (0..3).map(|i| window(i, 1, "Foo")).collect();
        let mut snap = snapshot(
            (1..=6)
                .map(|i| workspace(i, &i.to_string(), false, i == 1))
                .collect(),
            windows,
            true,
        );
        // 6 cells: base 6*32+5*2+4 = 206. Width 800 leaves 250: one hint and the overflow
        // mark fit (244); width 600 leaves the 170 minimum, below the base: none.
        snap.outputs[0].width = 800;
        assert_eq!(rows.rows_with(&snap, Some("out"), &no_dirs)[0]["shown"], 1);
        snap.outputs[0].width = 600;
        assert_eq!(rows.rows_with(&snap, Some("out"), &no_dirs)[0]["shown"], 0);
    }

    #[test]
    fn a_terminal_with_an_ai_chat_shows_the_chat_glyph() {
        let topic = json!({"windows":{
            "niri-window:4":{"appId":"kitty","aiChat":true},
            "niri-window:5":{"appId":"kitty"}}});
        assert_eq!(chat_rows(&topic), [json!({"id":"niri-window:4"})]);
        let mut rows = Rows::default();
        let store = Value::list(chat_rows(&topic));
        rows.view
            .follow(&BTreeMap::from([("bar.workspace.chats".to_owned(), store)]));
        let glyph = |native: u32| {
            let window = Window {
                id: Id(format!("niri:3:window:{native}")),
                title: String::new(),
                app_id: "kitty".into(),
                workspace: None,
                output: None,
                focused: false,
                floating: false,
                fullscreen: None,
                urgent: false,
            };
            rows.window_glyph(&window, &Vec::new)
        };
        assert_eq!((glyph(4), glyph(5)), ("neurology", "apps"));
    }

    #[test]
    fn glyphs_follow_desktop_entry_categories_and_nacre_names() {
        let c = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            glyph_for("kitty", &c(&["System", "TerminalEmulator"])),
            "terminal"
        );
        assert_eq!(
            glyph_for("x", &c(&["Network", "Chat", "InstantMessaging"])),
            "forum"
        );
        assert_eq!(glyph_for("x", &c(&["Utility"])), "build");
        assert_eq!(glyph_for("x", &c(&["AudioVideo", "Player"])), "play_circle");
        assert_eq!(glyph_for("x", &[]), "apps");
        assert_eq!(glyph_for("Nacre-Brain-1", &[]), "psychology");
        assert_eq!(glyph_for("nacre-other", &c(&["Office"])), "description");
    }

    #[test]
    fn desktop_entries_are_read_from_the_data_dirs_and_cached_within_a_bound() {
        let dir = std::env::temp_dir().join(format!("bead-ws-glyph-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("firefox.desktop"),
            "[Desktop Entry]\nName=Firefox\nCategories=Network;WebBrowser;\n[Desktop Action x]\nCategories=Game;\n",
        )
        .unwrap();
        let dirs = vec![dir.clone()];
        assert_eq!(categories(&dirs, "firefox"), ["Network", "WebBrowser"]);
        assert_eq!(categories(&dirs, "Firefox"), ["Network", "WebBrowser"]);
        assert!(categories(&dirs, "../firefox").is_empty());
        assert!(categories(&dirs, "missing").is_empty());
        let rows = Rows::default();
        let lookup = {
            let dirs = dirs.clone();
            move || dirs.clone()
        };
        assert_eq!(rows.glyph("firefox", &lookup), "language");
        for i in 0..2 * GLYPH_CACHE {
            rows.glyph(&format!("app{i}"), &lookup);
            assert!(rows.glyphs.borrow().len() <= GLYPH_CACHE);
        }
        std::fs::remove_dir_all(dir).ok();
    }
}
