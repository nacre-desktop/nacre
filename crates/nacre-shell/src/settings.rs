// SPDX-License-Identifier: GPL-3.0-only
//! B0045 Settings window adapter. Nacre's settings registry (data) plus the published
//! store contract (`settings.store.<id>` topics, `settings.set {store,key,value,rev}`)
//! become generic form rows; `shell/settings/*.luau` and the bead-ui form kit draw them.
//! A new page or widget is registry data or Luau, never Rust: this file only knows
//! value types (boolean, number, enum, string, array). Nothing is resident until the
//! window opens, and the registry, store leases and subscriptions go with it.
//!
//! Registry keys that only choose the control (the stored key and type stay as they are):
//! `options` on a number (a menu of named values), `source` on a string (a menu of fonts or
//! outputs), `choices` or `list` on an array (a row and a switch per choice; `list.items` names
//! them, `list.toggles` keeps on/off in a second list, `list.then` appends another list),
//! `chips` (several switches as one chip row), `levels` (two switches as one three-way choice),
//! `table` (this list and the `table.short` list as the two columns of one table, `table.count`
//! rows), `partOf` (drawn inside that row, no row of its own) and `dependsValue` beside `dependsOn`.
mod displays;
mod pages;
use crate::i18n::tr;
use crate::nacre_source::{CallGuard, CallTicket, CallWake, Client};
use bead::core::{
    Stores, Value,
    source::{Source, Subscription},
};
use serde_json::{Value as Json, json};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc, time::Duration};

/// Registry files are read from the shell bundle when the window opens and dropped on close,
/// so they cost nothing in the binary or while the window is closed.
const REGISTRY_DIR: &str = "settings/registry";
const MAX_REGISTRY_FILE: u64 = 1 << 20;
pub const METHOD: &str = "settings.set";
const MAX_TEXT: usize = 200;
/// Most options QML draws as a segmented row; more are a drop-down.
const SEGMENTS: usize = 4;
const MAX_ITEMS: usize = 64;
const MAX_RESULTS: usize = 40;
/// Followed while the window is open: the registry's capability flags (N0051 C1 publishes
/// `bluetooth` and `battery` there too).
const ALWAYS: &[&str] = &["capabilities"];

pub struct Registry {
    navigation: Json,
    settings: Json,
    english: BTreeMap<String, String>,
    editable: Vec<String>,
    /// Array settings shown as a reorderable list (also lifts `editorOwned`).
    ordered: Vec<String>,
    default_page: String,
}
impl Registry {
    pub fn load(root: &std::path::Path) -> Result<Self, String> {
        use std::io::Read;
        let read = |name: &str| -> Result<Vec<u8>, String> {
            let path = root.join(REGISTRY_DIR).join(name);
            let mut bytes = Vec::new();
            std::fs::File::open(&path)
                .and_then(|f| f.take(MAX_REGISTRY_FILE + 1).read_to_end(&mut bytes))
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if bytes.len() as u64 > MAX_REGISTRY_FILE {
                return Err(format!("{}: too large", path.display()));
            }
            Ok(bytes)
        };
        let parse = |name: &str| {
            serde_json::from_slice::<Json>(&read(name)?).map_err(|e| format!("{name}: {e}"))
        };
        let overlay = parse("bead.json")?;
        Ok(Self {
            navigation: parse("navigation.json")?,
            settings: parse("settings.json")?,
            english: serde_json::from_slice(&read("en.json")?).map_err(|e| e.to_string())?,
            editable: overlay["editable"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            ordered: overlay["orderedLists"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            default_page: overlay["default"].as_str().unwrap_or("").into(),
        })
    }
    fn label(&self, id: &str) -> String {
        self.english.get(id).cloned().unwrap_or_else(|| tr(id, &[]))
    }
    fn text(&self, node: &Json, key: &str) -> String {
        node[key]
            .as_str()
            .map(|id| self.label(id))
            .unwrap_or_default()
    }
    fn array<'a>(&'a self, node: &'a Json, key: &str) -> impl Iterator<Item = &'a Json> {
        node[key].as_array().into_iter().flatten()
    }
    fn order(node: &Json) -> i64 {
        node["order"].as_i64().unwrap_or(0)
    }
    /// Top-level pages by group, in registry order.
    fn groups(&self) -> Vec<(&Json, Vec<&Json>)> {
        let mut groups: Vec<&Json> = self.array(&self.navigation, "groups").collect();
        groups.sort_by_key(|g| Self::order(g));
        groups
            .into_iter()
            .map(|group| {
                let mut pages: Vec<&Json> = self
                    .array(&self.navigation, "pages")
                    .filter(|p| p["group"] == group["id"] && p.get("parent").is_none())
                    .collect();
                pages.sort_by_key(|p| Self::order(p));
                (group, pages)
            })
            .collect()
    }
    fn page(&self, id: &str) -> Option<&Json> {
        self.array(&self.navigation, "pages")
            .find(|p| p["id"] == id)
    }
    fn first_page(&self) -> String {
        if self.page(&self.default_page).is_some() {
            return self.default_page.clone();
        }
        self.groups()
            .iter()
            .find_map(|(_, pages)| pages.first().and_then(|p| p["id"].as_str()))
            .unwrap_or("")
            .into()
    }
    fn setting(&self, id: &str) -> Option<&Json> {
        self.array(&self.settings, "settings")
            .find(|s| s["id"] == id)
    }
    /// Pages, then settings, then actions whose label, description or synonyms hold every word of `query`;
    /// `allowed` judges a `visibleWhen` condition. Also the control centre's Settings tab (NCV2).
    pub fn search(&self, query: &str, allowed: &dyn Fn(Option<&Json>) -> bool) -> Vec<Json> {
        // Case and punctuation do not count: "wifi" and "wi-fi" both find Wi-Fi.
        let plain = |text: &str| -> String {
            text.to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric() || c.is_whitespace())
                .collect()
        };
        let tokens: Vec<String> = query
            .split_whitespace()
            .map(plain)
            .filter(|t| !t.is_empty())
            .collect();
        if tokens.is_empty() {
            return Vec::new();
        }
        let registry = self;
        let matches = |hay: &str| {
            let hay = plain(hay);
            tokens.iter().all(|t| hay.contains(t))
        };
        let page_title = |id: &str| {
            registry
                .page(id)
                .map(|p| registry.text(p, "labelId"))
                .unwrap_or_default()
        };
        let mut out = Vec::new();
        for page in registry
            .array(&registry.navigation, "pages")
            .filter(|p| allowed(p.get("visibleWhen")))
        {
            let hay = format!(
                "{} {} {}",
                registry.text(page, "labelId"),
                registry.text(page, "descriptionId"),
                registry
                    .array(page, "keywords")
                    .filter_map(Json::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            if matches(&hay) {
                let id = page["id"].as_str().unwrap_or("");
                out.push(json!({"id": format!("page:{id}"), "kind": "link", "page": id,
                    "label": registry.text(page, "labelId"), "description": registry.text(page, "descriptionId")}));
            }
        }
        let shown = |page: &str| {
            registry
                .page(page)
                .is_some_and(|p| allowed(p.get("visibleWhen")))
        };
        for setting in registry.array(&registry.settings, "settings").filter(|s| {
            !Settings::planned(s)
                && allowed(s.get("visibleWhen"))
                && shown(s["page"].as_str().unwrap_or(""))
        }) {
            let label = registry.text(setting, "labelId");
            let synonyms = registry
                .array(setting, "synonyms")
                .filter_map(Json::as_str)
                .collect::<Vec<_>>()
                .join(" ");
            let hay = format!(
                "{label} {} {synonyms} {}",
                registry.text(setting, "descriptionId"),
                setting["key"].as_str().unwrap_or("")
            );
            if matches(&hay) {
                let id = setting["id"].as_str().unwrap_or("");
                let row = setting["partOf"].as_str().unwrap_or(id);
                out.push(json!({"id": format!("setting:{id}"), "kind": "link",
                    "page": setting["page"], "label": label,
                    "action": format!("page:{}#{row}", setting["page"].as_str().unwrap_or("")),
                    "description": page_title(setting["page"].as_str().unwrap_or(""))}));
            }
        }
        for action in registry.array(&registry.settings, "actions").filter(|a| {
            !Settings::planned(a)
                && allowed(a.get("visibleWhen"))
                && shown(a["page"].as_str().unwrap_or(""))
        }) {
            let label = registry.text(action, "labelId");
            let hay = format!("{label} {}", registry.text(action, "descriptionId"));
            if matches(&hay) {
                let id = action["id"].as_str().unwrap_or("");
                out.push(json!({"id": format!("action:{id}"), "kind": "link",
                    "page": action["page"], "label": label,
                    "action": format!("page:{}#{id}", action["page"].as_str().unwrap_or("")),
                    "description": page_title(action["page"].as_str().unwrap_or(""))}));
            }
        }
        out.truncate(MAX_RESULTS);
        out
    }
    /// The control centre's Settings tab (NCV2): with no query each group's caption and its top-level pages, else
    /// what the query finds. A row's `target` is what `nacre settings` takes: a page, or `page#row`.
    pub fn panel_rows(&self, query: &str, flags: Option<&Json>) -> Vec<Json> {
        // Settings' own rule (`Settings::allowed`): no condition, or no published flags, shows everything.
        let allowed = |condition: Option<&Json>| match (condition, flags) {
            (Some(condition), Some(flags)) => holds(flags, condition),
            _ => true,
        };
        if query.trim().is_empty() {
            let mut rows = Vec::new();
            for (group, mut pages) in self.groups() {
                pages.retain(|page| allowed(page.get("visibleWhen")));
                if pages.is_empty() {
                    continue;
                }
                rows.push(
                    json!({"id": format!("group:{}", group["id"].as_str().unwrap_or("")),
                    "kind": "group", "label": self.text(group, "labelId")}),
                );
                rows.extend(pages.into_iter().map(|page| {
                    json!({"id": format!("page:{}", page["id"].as_str().unwrap_or("")), "kind": "link",
                        "target": page["id"], "icon": page["icon"], "label": self.text(page, "labelId")})
                }));
            }
            return rows;
        }
        let mut rows = self.search(query, &allowed);
        for row in &mut rows {
            let page = row["page"].as_str().unwrap_or("").to_owned();
            row["icon"] = self.page(&page).map_or(Json::Null, |p| p["icon"].clone());
            row["target"] = match row["action"].as_str() {
                Some(action) => action.strip_prefix("page:").unwrap_or(action).into(),
                None => page.into(),
            };
        }
        rows
    }
    /// A page is editable only when the Bead overlay lists it (or its top-level parent).
    fn editable(&self, page: &str) -> bool {
        self.editable
            .iter()
            .any(|p| page == p || page.starts_with(&format!("{p}/")))
    }
}

/// A flag of the `capabilities` topic. A flag the topic does not name is false (as QML).
fn flag(flags: &Json, name: &str) -> bool {
    flags.get(name).and_then(Json::as_bool).unwrap_or(false)
}
fn holds(flags: &Json, condition: &Json) -> bool {
    if let Some(name) = condition["capability"].as_str() {
        return flag(flags, name);
    }
    if let Some(all) = condition["all"].as_array() {
        return all.iter().all(|c| holds(flags, c));
    }
    if let Some(any) = condition["any"].as_array() {
        return any.iter().any(|c| holds(flags, c));
    }
    if let Some(not) = condition.get("not") {
        return !holds(flags, not);
    }
    true
}
/// Dotted-path read of a store document.
fn dig<'a>(data: &'a Json, key: &[&str]) -> Option<&'a Json> {
    key.iter().try_fold(data, |at, k| at.get(*k))
}
fn key_of(setting: &Json) -> Vec<&str> {
    setting["store"]["key"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .collect()
}
fn number_step(setting: &Json) -> (f64, f64, f64) {
    let range = &setting["range"];
    (
        range["min"].as_f64().unwrap_or(0.),
        range["max"].as_f64().unwrap_or(100.),
        range["step"].as_f64().filter(|s| *s > 0.).unwrap_or(1.),
    )
}
/// Drops the float noise a step multiple leaves (0.05 * 1 - 1 + ...), as stored and as shown.
fn tidy(n: f64) -> f64 {
    (n * 1e6).round() / 1e6
}
fn hex_color(text: &str) -> Option<[u8; 4]> {
    let hex = text.strip_prefix('#')?;
    if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([
        byte(0)?,
        byte(2)?,
        byte(4)?,
        if hex.len() == 8 { byte(6)? } else { 255 },
    ])
}
fn clean_text(text: &str) -> Option<String> {
    let text = text.trim();
    (text.chars().count() <= MAX_TEXT && !text.chars().any(char::is_control)).then(|| text.into())
}

fn startup_choices(reply: Json) -> Option<Vec<(String, Json)>> {
    let order = reply["order"].as_array()?;
    if order.len() > MAX_ITEMS * 32 || !reply["items"].is_object() {
        return None;
    }
    Some(
        order
            .iter()
            .filter_map(|id| {
                let id = id.as_str()?;
                let item = reply["items"].get(id)?;
                if item["kind"] != "app" || item["disabled"] == true {
                    return None;
                }
                let app = &item["presentation"]["startup"];
                let label = app["label"].as_str()?.trim();
                if label.is_empty() || label.len() > MAX_TEXT || label.chars().any(char::is_control)
                {
                    return None;
                }
                let argv = app["argv"]
                    .as_array()?
                    .iter()
                    .map(|arg| arg.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()?;
                if argv.is_empty() || argv.len() > 32 || argv.iter().any(|arg| arg.contains('\0')) {
                    return None;
                }
                let classes = app["classes"]
                    .as_array()?
                    .iter()
                    .map(|class| class.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()?;
                if classes.len() > 32
                    || classes
                        .iter()
                        .any(|class| class.is_empty() || class.len() > 200 || class.contains('\0'))
                {
                    return None;
                }
                Some((
                    label.to_owned(),
                    json!({"label":label,"workspace":1,"argv":argv,"classes":classes}),
                ))
            })
            .collect(),
    )
}

fn startup_choice(state: &State, token: &str) -> Option<Json> {
    let (generation, index) = token.strip_prefix('g')?.split_once('i')?;
    let generation = generation.parse::<u64>().ok()?;
    let index = index.parse::<usize>().ok()?;
    (generation == state.startup_choices_generation)
        .then(|| {
            state
                .startup_choices
                .get(index)
                .map(|(_, value)| value.clone())
        })
        .flatten()
}

#[cfg(test)]
mod startup_choice_tests {
    use super::{State, startup_choice, startup_choices};
    use serde_json::json;

    #[test]
    fn installed_app_choices_keep_only_bounded_startup_records() {
        let result = startup_choices(json!({
            "order":["valid","bad-command","bad-class"],
            "items":{
                "valid":{"kind":"app","presentation":{"startup":{"label":"Browser","argv":["browser","--profile=work"],"classes":["Browser"]}}},
                "bad-command":{"kind":"app","presentation":{"startup":{"label":"Broken","argv":[],"classes":[]}}},
                "bad-class":{"kind":"app","presentation":{"startup":{"label":"Unsafe","argv":["app"],"classes":[""]}}}
            }
        }));
        assert_eq!(
            result,
            Some(vec![(
                "Browser".into(),
                json!({
                    "label":"Browser","workspace":1,"argv":["browser","--profile=work"],"classes":["Browser"]
                })
            )])
        );
    }

    #[test]
    fn stale_picker_generation_cannot_select_a_new_result_at_the_same_index() {
        let reply = |name| {
            json!({"order":["app"],"items":{"app":{"kind":"app",
            "presentation":{"startup":{"label":name,"argv":[name],"classes":[name]}}}}})
        };
        let mut state = State::default();
        state.accept_startup_catalogue(Some(reply("Old result")));
        let old_token = format!("g{}i0", state.startup_choices_generation);
        state.accept_startup_catalogue(Some(reply("New result")));
        assert_eq!(startup_choice(&state, &old_token), None);
        let current_token = format!("g{}i0", state.startup_choices_generation);
        assert_eq!(
            startup_choice(&state, &current_token).unwrap()["label"],
            "New result"
        );
    }

    #[test]
    fn failed_startup_catalogue_can_be_retried_for_the_same_query() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
        let settings = super::Settings::new(None, &root).unwrap();
        settings.state.borrow_mut().startup_choices_query = "browser".into();
        settings.state.borrow_mut().startup_choices_attempted = Some("boot".into());
        settings.state.borrow_mut().accept_startup_catalogue(None);
        let setting = settings
            .registry
            .setting("apps.startup.startup")
            .unwrap()
            .clone();
        assert!(
            settings
                .after_row(&setting, true, &settings.state.borrow())
                .iter()
                .any(|row| row["id"] == "startup.retry")
        );
        settings.do_op("retry-startup", std::sync::Arc::new(|| {}));
        let state = settings.state.borrow();
        assert!(!state.startup_choices_failed);
        assert_eq!(state.startup_choices_attempted, None);
        assert_eq!(state.startup_choices_query, "browser");
        assert!(settings.after_row(&setting, true, &state).is_empty());
    }

    #[test]
    fn a_switch_list_writes_the_whole_list_and_keeps_the_last_one_on() {
        use bead::core::source::Source;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
        let store = |id: &str, data: serde_json::Value| {
            let doc = json!({"store": id, "rev": 1, "data": data});
            (
                format!("settings.store.{id}"),
                std::sync::Arc::new(bead_test::source::FakeSource::new(doc).unwrap())
                    as std::sync::Arc<dyn Source>,
            )
        };
        let settings = super::Settings::new(None, &root).unwrap().with_sources(
            std::collections::BTreeMap::from([
                store("desktop", json!({"modules": ["clock"]})),
                store("launcher-layout", json!({"hidden": ["style"]})),
            ]),
        );
        settings.retain(&[
            "settings.store.desktop".into(),
            "settings.store.launcher-layout".into(),
        ]);
        // The only module left cannot go (an empty list means all of them); another joins it. The
        // rows stay in the bar's order: the shown list never orders.
        let modules = settings
            .registry
            .setting("panels/top-bar.panel.order")
            .unwrap();
        assert!(settings.switch_op(modules, "flip:9").is_none());
        let (target, value) = settings.switch_op(modules, "flip:0").unwrap();
        assert_eq!(
            (&target["id"], value),
            (
                &json!("panels/top-bar.panel.modules"),
                json!(["clock", "launcher"])
            )
        );
        // Showing a hidden category writes the hidden list; a move writes the order; Home stays.
        let order = settings.registry.setting("launcher.sidebar.order").unwrap();
        let (target, value) = settings.switch_op(order, "flip:3").unwrap();
        assert_eq!(
            (&target["id"], value),
            (&json!("launcher.sidebar.hidden"), json!([]))
        );
        assert_eq!(
            settings.switch_op(order, "down:1").unwrap().1,
            json!([
                "home", "actions", "apps", "style", "setup", "software", "health", "learn", "power"
            ])
        );
        assert!(settings.switch_op(order, "up:1").is_none());
        assert!(settings.switch_op(order, "flip:0").is_none());
    }

    /// D.1: the top bar's module list orders the bar too; the first move writes every module, here
    /// Wi-Fi before sound.
    #[test]
    fn top_bar_modules_move_and_write_the_whole_order() {
        use bead::core::source::Source;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
        let doc = json!({"store": "desktop", "rev": 1, "data": {}});
        let settings = super::Settings::new(None, &root).unwrap().with_sources(
            std::collections::BTreeMap::from([(
                "settings.store.desktop".to_owned(),
                std::sync::Arc::new(bead_test::source::FakeSource::new(doc).unwrap())
                    as std::sync::Arc<dyn Source>,
            )]),
        );
        settings.retain(&["settings.store.desktop".into()]);
        let modules = settings
            .registry
            .setting("panels/top-bar.panel.order")
            .unwrap();
        // A switch never writes an order: off, the shown list loses Wi-Fi and nothing else moves.
        let (target, value) = settings.switch_op(modules, "flip:5").unwrap();
        assert_eq!(target["id"], "panels/top-bar.panel.modules");
        assert_eq!(value.as_array().unwrap().len(), 10);
        let (target, value) = settings.switch_op(modules, "up:5").unwrap();
        assert_eq!(target["id"], "panels/top-bar.panel.order");
        assert_eq!(
            value,
            json!([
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
                "power"
            ])
        );
    }

    /// The module switches are the bar's own default widgets: one added there needs a choice here.
    #[test]
    fn module_choices_are_the_default_bar_widgets() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
        let text = std::fs::read_to_string(root.join("widgets/default.luau")).unwrap();
        let mut bar: Vec<&str> = text
            .split("instance(\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            // The stop button has no switch: it shows while recording.
            .filter(|id| *id != "recorder")
            .collect();
        bar.sort_unstable();
        let settings = super::Settings::new(None, &root).unwrap();
        let modules = settings
            .registry
            .setting("panels/top-bar.panel.modules")
            .unwrap();
        let mut choices: Vec<&str> = settings
            .registry
            .array(modules, "choices")
            .filter_map(|c| c["value"].as_str())
            .collect();
        choices.sort_unstable();
        assert_eq!(bar, choices);
    }

    #[test]
    fn failed_wallpaper_catalogue_can_be_retried_for_the_same_boot() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell");
        let settings = super::Settings::new(None, &root).unwrap();
        settings.state.borrow_mut().lock_catalogue_attempted = Some("boot".into());
        settings.state.borrow_mut().accept_wallpaper_catalogue(None);
        let setting = settings
            .registry
            .setting("wallpaper.motion.lockWallpaper")
            .unwrap()
            .clone();
        assert!(
            settings
                .after_row(&setting, true, &settings.state.borrow())
                .iter()
                .any(|row| row["id"] == "lock-wallpaper.retry")
        );
        settings.do_op("retry-wallpapers", std::sync::Arc::new(|| {}));
        let state = settings.state.borrow();
        assert!(!state.lock_catalogue_failed);
        assert_eq!(state.lock_catalogue_attempted, None);
        assert!(settings.after_row(&setting, true, &state).is_empty());
    }
}

#[derive(Default)]
struct State {
    pending: Option<CallTicket>,
    /// The pending call is a `settings.set` write (decides the failure wording).
    pending_write: bool,
    message: String,
    /// The row the call in flight changes, and the row `message` belongs to (empty: the page).
    target: String,
    failed: String,
    /// The page of the last projection (empty while searching), the page a sub-page was opened
    /// from, and the search result that was opened (its row is highlighted until the next action).
    page: String,
    origin: String,
    found: String,
    /// The found row is still to be scrolled into view (B0568), once, by the projection that lays it out.
    reveal_found: bool,
    editing: String,
    /// A value for a setting that needs an explicit apply.
    staged: Option<(String, Json)>,
    /// Page-local choices of the custom sections (`pages.rs`): armed destructive action, picked
    /// time zone, chosen workflow roles, the time zone list and the call that fetches it.
    confirm: String,
    picked: String,
    roles: Vec<String>,
    zones: Vec<String>,
    zones_fetch: Option<CallTicket>,
    zones_asked: bool,
    /// Theme targets `(id, status)` from `colors.targets` (B0064), the call that reads them and
    /// whether a `colors.set_target` is in flight (the list is read again when it finishes).
    targets: Vec<(String, String)>,
    targets_fetch: Option<CallTicket>,
    targets_asked: bool,
    retarget: bool,
    /// The keyboard layouts `(id, name)` of the host's `base.lst`, read when the page opens.
    layouts: Vec<(String, String)>,
    layouts_asked: bool,
    /// `system.status` and `shortcuts.refresh`: the calls are made when their page opens.
    status: Option<Json>,
    status_fetch: Option<CallTicket>,
    status_asked: bool,
    shortcuts_fetch: Option<CallTicket>,
    shortcuts_asked: bool,
    /// The current wallpaper id being hydrated from the bounded catalogue.
    wallpaper_catalogue: Option<(String, CallTicket)>,
    wallpaper_thumbnail: Option<(String, String)>,
    wallpaper_catalogue_attempted: Option<String>,
    wallpaper_boot: Option<String>,
    /// What to ask instead when the call in flight is answered `unavailable`.
    fallback: Option<(String, Json)>,
    /// The text of the picker's filter field, as of the last projection.
    pick: String,
    /// What the last finished call wants said (not an error), cleared by the next action.
    notice: String,
    /// The notice id the call in flight leaves when it succeeds.
    on_ok: String,
    /// The newest level change that waited for the call in flight.
    queued: Option<(String, Json)>,
    /// The access point whose password is being asked, the typed password (never traced or kept
    /// past the join) and whether it is shown.
    joining: String,
    secret: String,
    reveal: bool,
    /// The access point of the last join sent and until when its row reads "Connecting…"; a
    /// failed authentication asks for its password again.
    joined: Option<(String, std::time::Instant)>,
    /// One read per visit of a page: the Wi-Fi scan (Network), the capability refresh (Power).
    scan_fetch: Option<CallTicket>,
    scan_asked: bool,
    /// The form for a network that hides its name is open.
    hidden: bool,
    /// The Bluetooth device a `bluetooth.pair` in flight is for, the answer or cancel sent to its
    /// prompt, and whether the user gave the pairing up (its failure is then not reported).
    pairing: String,
    pair_reply: Option<CallTicket>,
    /// Device connect/disconnect calls in flight (BlueZ may take 30 s): one per device, apart from
    /// `pending`, so a slow headset does not freeze the rest of Settings.
    bt_links: Vec<(String, CallTicket)>,
    pair_cancelled: bool,
    /// About: the health details are open.
    expanded: bool,
    /// The Displays page: the chosen primary output and its countdown wake (B0089).
    display_primary: String,
    display_ticker: Option<displays::Ticker>,
    /// Trusted installed-app choices for the startup list. The menu query keeps command data
    /// in its bounded presentation payload; Settings stores only the validated launch record.
    startup_choices: Vec<(String, Json)>,
    startup_choices_fetch: Option<(String, CallTicket)>,
    startup_choices_attempted: Option<String>,
    startup_choices_query: String,
    startup_choices_generation: u64,
    startup_choices_failed: bool,
    lock_wallpapers: Vec<Json>,
    lock_catalogue_fetch: Option<(String, CallTicket)>,
    lock_catalogue_attempted: Option<String>,
    lock_catalogue_loaded: bool,
    lock_catalogue_failed: bool,
    /// List rows `(setting, value)` switched off during this visit: they stay listed, off.
    dropped: Vec<(String, Json)>,
    /// The second key of a two-key choice `(revision before the first write, setting, value)`.
    then: Option<(u64, String, Json)>,
    /// The helper's font families (interface, monospace), asked when Appearance first opens.
    fonts: [Vec<String>; 2],
    fonts_fetch: [Option<CallTicket>; 2],
    fonts_asked: bool,
}
/// One row of a list with known choices (N3).
struct Switch {
    value: Json,
    label: String,
    on: bool,
    locked: bool,
    movable: bool,
}
impl State {
    fn accept_startup_catalogue(&mut self, reply: Option<Json>) {
        self.startup_choices_generation = self.startup_choices_generation.wrapping_add(1);
        match reply.and_then(startup_choices) {
            Some(choices) => {
                self.startup_choices = choices;
                self.startup_choices_failed = false;
            }
            None => {
                self.startup_choices.clear();
                self.startup_choices_failed = true;
            }
        }
    }
    fn accept_wallpaper_catalogue(&mut self, reply: Option<Json>) {
        match reply
            .and_then(|reply| {
                serde_json::from_value::<nacre_protocol::wallpaper::WallpaperCatalogue>(reply).ok()
            })
            .filter(|catalogue| catalogue.validate().is_ok())
        {
            Some(catalogue) => {
                self.lock_wallpapers = catalogue
                    .entries
                    .into_iter()
                    .filter(|entry| !entry.id.is_empty())
                    .map(|entry| json!({"value":entry.id,"label":entry.title}))
                    .collect();
                self.lock_catalogue_failed = false;
            }
            None => self.lock_catalogue_failed = true,
        }
    }
    fn retry_startup_catalogue(&mut self) {
        self.startup_choices_failed = false;
        self.startup_choices_attempted = None;
        self.startup_choices_generation = self.startup_choices_generation.wrapping_add(1);
    }
    fn retry_wallpaper_catalogue(&mut self) {
        self.lock_catalogue_failed = false;
        self.lock_catalogue_attempted = None;
    }
}
type Wake = Arc<dyn Fn() + Send + Sync>;
type Opened = BTreeMap<String, (Arc<dyn Source>, Option<Subscription>)>;
pub struct Settings {
    client: Option<Client>,
    /// Fixed topic sources (by topic name) for previews and tests; they replace the daemon topics.
    fixtures: BTreeMap<String, Arc<dyn Source>>,
    registry: Registry,
    open: RefCell<Opened>,
    wake: RefCell<Option<Wake>>,
    state: RefCell<State>,
    /// The `capabilities` flags of the last projection (`None`: the daemon does not publish them).
    caps: RefCell<Option<Json>>,
    /// One bounded catalogue thumbnail, retained only while its preview row is visible.
    wallpaper_image: RefCell<Option<(std::path::PathBuf, Arc<[u8]>)>>,
    /// NCV2: the Dock call to the shell failed; the next projection says so.
    dock_failed: Arc<std::sync::atomic::AtomicBool>,
}

impl Settings {
    pub fn new(client: Option<Client>, root: &std::path::Path) -> Result<Self, String> {
        Ok(Self {
            client,
            fixtures: Default::default(),
            registry: Registry::load(root)?,
            open: Default::default(),
            wake: Default::default(),
            state: Default::default(),
            caps: Default::default(),
            wallpaper_image: Default::default(),
            dock_failed: Default::default(),
        })
    }

    /// Attach only the visible Current scene thumbnail. `wallpaper.catalogue` bounds it to
    /// 640x420 and 256 KiB; the settings view cannot load arbitrary paths as bundled assets.
    pub fn attach_images(&self, scene: &mut bead::render::Scene) {
        const LIMIT: u64 = 256 * 1024;
        let visible = scene
            .primitives
            .iter()
            .find_map(|primitive| match primitive {
                bead::render::Primitive::Image { path, .. } => path
                    .to_str()?
                    .strip_prefix("@icon:wallpaper:current:")
                    .map(std::path::PathBuf::from),
                _ => None,
            });
        let mut cached = self.wallpaper_image.borrow_mut();
        if cached
            .as_ref()
            .is_some_and(|(path, _)| Some(path) != visible.as_ref())
        {
            *cached = None;
        }
        let Some(file) = visible.clone() else { return };
        let bytes = if let Some((_, bytes)) = cached.as_ref().filter(|(path, _)| path == &file) {
            Some(bytes.clone())
        } else {
            let loaded = crate::desktop::read_icon_file(&file, LIMIT)
                .ok()
                .and_then(|bytes| {
                    let dimensions = image::ImageReader::new(std::io::Cursor::new(&bytes))
                        .with_guessed_format()
                        .ok()?
                        .into_dimensions()
                        .ok()?;
                    (dimensions.0 > 0
                        && dimensions.1 > 0
                        && dimensions.0 <= 640
                        && dimensions.1 <= 420)
                        .then(|| Arc::<[u8]>::from(bytes))
                });
            if let Some(bytes) = &loaded {
                *cached = Some((file.clone(), bytes.clone()));
            }
            loaded
        };
        let Some(bytes) = bytes else {
            scene.retain_primitives(|primitive| !matches!(primitive,
                bead::render::Primitive::Image { path, .. }
                    if path.to_str().is_some_and(|path| path.starts_with("@icon:wallpaper:current:"))));
            return;
        };
        scene.asset_data.insert(file.clone(), bytes);
        for primitive in &mut scene.primitives {
            if let bead::render::Primitive::Image { path, .. } = primitive
                && path
                    .to_str()
                    .is_some_and(|path| path.starts_with("@icon:wallpaper:current:"))
            {
                *path = file.clone();
            }
        }
    }
    /// The time zone list the daemon would have returned (previews and tests).
    #[cfg(test)]
    pub fn with_zones(self, zones: &[&str]) -> Self {
        {
            let mut state = self.state.borrow_mut();
            state.zones = zones.iter().map(|z| z.to_string()).collect();
            state.zones_asked = true;
        }
        self
    }
    /// The `system.status` reply the daemon would have given (previews and tests).
    #[cfg(test)]
    pub fn with_status(self, status: Json) -> Self {
        {
            let mut state = self.state.borrow_mut();
            state.status = Some(status);
            state.status_asked = true;
        }
        self
    }
    /// The keyboard layout list the host would have given (previews and tests).
    #[cfg(test)]
    pub fn with_layouts(self, layouts: &[(&str, &str)]) -> Self {
        {
            let mut state = self.state.borrow_mut();
            state.layouts = layouts
                .iter()
                .map(|(i, n)| (i.to_string(), n.to_string()))
                .collect();
            state.layouts_asked = true;
        }
        self
    }
    #[cfg(test)]
    pub fn with_fonts(self, fonts: &[&str]) -> Self {
        let fonts: Vec<String> = fonts.iter().map(|f| f.to_string()).collect();
        self.state.borrow_mut().fonts = [fonts.clone(), fonts];
        self
    }
    #[cfg(test)]
    pub fn with_startup_choices(self, choices: &[(&str, Json)]) -> Self {
        self.state.borrow_mut().startup_choices = choices
            .iter()
            .map(|(label, value)| ((*label).into(), value.clone()))
            .collect();
        self
    }
    #[cfg(test)]
    pub fn with_lock_wallpapers(self, choices: &[(&str, &str)]) -> Self {
        let mut state = self.state.borrow_mut();
        state.lock_wallpapers = choices
            .iter()
            .map(|(value, label)| json!({"value":value,"label":label}))
            .collect();
        state.lock_catalogue_loaded = true;
        drop(state);
        self
    }
    #[cfg(test)]
    pub fn with_sources(mut self, fixtures: BTreeMap<String, Arc<dyn Source>>) -> Self {
        self.fixtures = fixtures;
        self
    }
    /// The password field's text for the next action; it lives in the `settings.secret` store.
    pub fn secret(&self, text: &str) {
        let mut state = self.state.borrow_mut();
        if state.secret != text {
            state.secret = text.into();
        }
    }
    /// Store changes wake the window; sources opened later subscribe with the same wake.
    pub fn subscribe(&self, wake: Wake) {
        for (source, subscription) in self.open.borrow_mut().values_mut() {
            *subscription = Self::follow(source, &wake);
        }
        *self.wake.borrow_mut() = Some(wake);
    }
    fn follow(source: &Arc<dyn Source>, wake: &Wake) -> Option<Subscription> {
        let wake = wake.clone();
        source.subscribe(Arc::new(move |_| wake())).ok()
    }
    fn ready(&self) -> Option<(String, Duration)> {
        self.ready_for(METHOD)
    }
    /// The daemon's advertised method at v1 on a live link, with the boot it was seen on and
    /// its deadline (a polkit prompt may take up to the protocol's 120 s).
    fn ready_for(&self, method: &str) -> Option<(String, Duration)> {
        let client = self.client.as_ref()?;
        let status = client.status();
        let advertised = status.methods.get(method).filter(|m| m.v == 1)?;
        if !client.snapshot().connected {
            return None;
        }
        Some((
            status.boot.clone()?,
            Duration::from_millis(u64::from(advertised.timeout).clamp(1, 120_000)),
        ))
    }
    fn can(&self, method: &str) -> bool {
        self.ready_for(method).is_some()
    }
    /// Keep exactly the topics the shown rows read; everything else is released.
    fn retain(&self, wanted: &[String]) {
        let mut open = self.open.borrow_mut();
        open.retain(|topic, _| wanted.contains(topic));
        for topic in wanted {
            if open.contains_key(topic) {
                continue;
            }
            let source: Option<Arc<dyn Source>> = match (self.fixtures.get(topic), &self.client) {
                (Some(fixed), _) => Some(fixed.clone()),
                (None, Some(client)) => match client.topic(topic) {
                    Ok(t) => Some(Arc::new(t)),
                    Err(_) => client.lease_topic(topic).ok().map(|t| Arc::new(t) as _),
                },
                (None, None) => None,
            };
            if let Some(source) = source {
                let subscription = self
                    .wake
                    .borrow()
                    .as_ref()
                    .and_then(|wake| Self::follow(&source, wake));
                open.insert(topic.clone(), (source, subscription));
            }
        }
    }
    /// The data of a followed topic while it is live and an object.
    fn topic(&self, name: &str) -> Option<Json> {
        let source = self.open.borrow().get(name).map(|(s, _)| s.clone())?;
        let snapshot = source.snapshot();
        (snapshot.connected && snapshot.data.is_object()).then(|| (*snapshot.data).clone())
    }
    fn wallpaper_id(&self) -> Option<String> {
        let active = self.topic("wallpaper.active")?;
        if active["available"] != true || active["stale"] == true {
            return None;
        }
        let current = active.get("current")?;
        current["motion"]["path"]
            .as_str()
            .or_else(|| current["path"].as_str())
            .filter(|path| {
                path.starts_with('/')
                    && path.len() <= 4096
                    && !path.contains("://")
                    && !path.chars().any(char::is_control)
                    && !std::path::Path::new(path)
                        .components()
                        .any(|part| part == std::path::Component::ParentDir)
            })
            .map(str::to_owned)
    }
    fn fetch_wallpaper_thumbnail(&self, page: &str, searching: bool) {
        let id = (page == "wallpaper" && !searching)
            .then(|| self.wallpaper_id())
            .flatten();
        let mut state = self.state.borrow_mut();
        let boot = self.client.as_ref().and_then(|client| {
            let snapshot = client.snapshot();
            snapshot
                .connected
                .then(|| client.status().boot.clone())
                .flatten()
        });
        if state.wallpaper_boot != boot {
            state.wallpaper_catalogue = None;
            state.wallpaper_thumbnail = None;
            state.wallpaper_catalogue_attempted = None;
            state.wallpaper_boot = boot;
        }
        if id.is_none() {
            state.wallpaper_catalogue = None;
            state.wallpaper_thumbnail = None;
            state.wallpaper_catalogue_attempted = None;
            return;
        }
        let Some(id) = id else { return };
        if let Some((requested, ticket)) = &mut state.wallpaper_catalogue
            && let Some(reply) = ticket.try_take()
        {
            let requested = requested.clone();
            state.wallpaper_catalogue = None;
            if requested == id {
                state.wallpaper_thumbnail = reply
                    .ok()
                    .and_then(|reply| {
                        serde_json::from_value::<nacre_protocol::wallpaper::WallpaperCatalogue>(
                            reply,
                        )
                        .ok()
                    })
                    .filter(|catalogue| catalogue.validate().is_ok())
                    .and_then(|catalogue| {
                        catalogue.entries.into_iter().find(|entry| entry.id == id)
                    })
                    .and_then(|entry| {
                        (!entry.thumbnail.is_empty()).then(|| (id.clone(), entry.thumbnail))
                    });
            }
        }
        if state
            .wallpaper_thumbnail
            .as_ref()
            .is_some_and(|(known, _)| known != &id)
        {
            state.wallpaper_thumbnail = None;
        }
        if state.wallpaper_catalogue.is_some()
            || state.wallpaper_thumbnail.is_some()
            || state.wallpaper_catalogue_attempted.as_ref() == Some(&id)
        {
            return;
        }
        let (Some((boot, timeout)), Some(client), Some(wake)) = (
            self.ready_for("wallpaper.catalogue"),
            self.client.as_ref(),
            self.wake.borrow().clone(),
        ) else {
            return;
        };
        if let Ok(ticket) = client.begin_call(
            "wallpaper.catalogue".into(),
            json!({"ids": [id.clone()]}),
            timeout,
            CallGuard { boot, version: 1 },
            Some(wake),
        ) {
            state.wallpaper_catalogue_attempted = Some(id.clone());
            state.wallpaper_catalogue = Some((id, ticket));
        }
    }
    fn fetch_startup_choices(&self, page: &str, searching: bool) {
        if page != "apps" || searching {
            return;
        }
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let status = client.status();
        let Some(boot) = status.boot.clone() else {
            return;
        };
        let query = self.state.borrow().pick.trim().to_owned();
        let mut state = self.state.borrow_mut();
        if state
            .startup_choices_fetch
            .as_ref()
            .is_some_and(|(old, _)| old != &boot)
            || state
                .startup_choices_attempted
                .as_ref()
                .is_some_and(|old| old != &boot)
            || state.startup_choices_query != query
        {
            state.startup_choices_fetch = None;
            state.startup_choices.clear();
            state.startup_choices_attempted = None;
            state.startup_choices_failed = false;
            state.startup_choices_query = query.clone();
            state.startup_choices_generation = state.startup_choices_generation.wrapping_add(1);
        }
        if let Some((requested, ticket)) = &mut state.startup_choices_fetch
            && let Some(reply) = ticket.try_take()
        {
            let requested = requested.clone();
            state.startup_choices_fetch = None;
            if requested == boot {
                state.accept_startup_catalogue(reply.ok());
            }
        }
        if state.startup_choices_fetch.is_some()
            || state.startup_choices_attempted.as_ref() == Some(&boot)
        {
            return;
        }
        let Some((call_boot, timeout)) = self.ready_for("menu.query") else {
            return;
        };
        let Some(wake) = self.wake.borrow().clone() else {
            return;
        };
        if call_boot != boot {
            return;
        }
        if let Ok(ticket) = client.begin_call(
            "menu.query".into(),
            json!({"query":query,"mode":"apps","route":"apps","limit":64,"presentation":true,"startup":true}),
            timeout,
            CallGuard { boot: boot.clone(), version: 1 },
            Some(wake),
        ) {
            state.startup_choices_attempted = Some(boot.clone());
            state.startup_choices_fetch = Some((boot, ticket));
        }
    }
    fn fetch_lock_wallpapers(&self, page: &str, searching: bool) {
        if page != "lock-login" || searching {
            return;
        }
        let mut state = self.state.borrow_mut();
        if !state.lock_catalogue_loaded {
            state.lock_wallpapers = crate::wallpaper_catalogue_cache::load()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|entry| {
                    let id = entry["id"].as_str()?;
                    Some(json!({"value":id,"label":entry["title"].as_str().unwrap_or(id)}))
                })
                .collect();
            state.lock_catalogue_loaded = true;
        }
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let status = client.status();
        let Some(boot) = status.boot.clone() else {
            return;
        };
        if state
            .lock_catalogue_fetch
            .as_ref()
            .is_some_and(|(old, _)| old != &boot)
        {
            state.lock_catalogue_fetch = None;
            state.lock_catalogue_attempted = None;
        }
        if let Some((requested, ticket)) = &mut state.lock_catalogue_fetch
            && let Some(reply) = ticket.try_take()
        {
            let requested = requested.clone();
            state.lock_catalogue_fetch = None;
            if requested == boot {
                state.accept_wallpaper_catalogue(reply.ok());
            }
        }
        if state.lock_catalogue_fetch.is_some()
            || state.lock_catalogue_attempted.as_ref() == Some(&boot)
        {
            return;
        }
        let Some((call_boot, timeout)) = self.ready_for("wallpaper.catalogue") else {
            return;
        };
        let Some(wake) = self.wake.borrow().clone() else {
            return;
        };
        if call_boot != boot {
            return;
        }
        if let Ok(ticket) = client.begin_call(
            "wallpaper.catalogue".into(),
            json!({"ids": []}),
            timeout,
            CallGuard {
                boot: boot.clone(),
                version: 1,
            },
            Some(wake),
        ) {
            state.lock_catalogue_attempted = Some(boot.clone());
            state.lock_catalogue_fetch = Some((boot, ticket));
        }
    }
    /// `(rev, data, readable)` of a store document.
    fn document(&self, store: &str) -> (u64, Json, bool) {
        let Some(source) = self
            .open
            .borrow()
            .get(&format!("settings.store.{store}"))
            .map(|(s, _)| s.clone())
        else {
            return (0, Json::Null, false);
        };
        let snapshot = source.snapshot();
        let doc = &*snapshot.data;
        let ok = snapshot.connected
            && doc.get("store").and_then(Json::as_str) == Some(store)
            && doc.get("error").is_none_or(Json::is_null);
        (doc["rev"].as_u64().unwrap_or(0), doc["data"].clone(), ok)
    }
    /// F8: what is wrong with a store's file, as "<file>, line <n>: <message>".
    fn store_error(&self, store: &str) -> Option<String> {
        let source = self
            .open
            .borrow()
            .get(&format!("settings.store.{store}"))
            .map(|(s, _)| s.clone())?;
        let snapshot = source.snapshot();
        let error = snapshot.data.get("error").filter(|e| !e.is_null())?;
        let message = error["message"].as_str().or(error.as_str()).unwrap_or("");
        let file = error["file"].as_str().unwrap_or(store);
        Some(match error["line"].as_u64() {
            Some(line) => tr(
                "bead.settings.store-error",
                &[
                    ("file", file),
                    ("line", &line.to_string()),
                    ("message", message),
                ],
            ),
            None => format!("{file}: {message}"),
        })
    }
    fn current(&self, setting: &Json) -> Json {
        let (_, data, _) = self.document(setting["store"]["id"].as_str().unwrap_or(""));
        let default = setting["default"].clone();
        let value = dig(&data, &key_of(setting))
            .cloned()
            .unwrap_or(default.clone());
        let fits = match setting["type"].as_str() {
            Some("boolean") => value.is_boolean(),
            Some("integer" | "number") => value.is_number(),
            Some("string") => value.is_string(),
            Some("array") => value.is_array(),
            Some("enum") => {
                setting["options"]
                    .as_array()
                    .is_some_and(|o| o.iter().any(|o| o["value"] == value))
                    || nacre_protocol::settings::saved_source(setting, &value)
            }
            _ => false,
        };
        if fits { value } else { default }
    }
    fn depends_on(&self, setting: &Json) -> bool {
        match setting["dependsOn"]
            .as_str()
            .and_then(|id| self.registry.setting(id))
        {
            Some(parent) => {
                self.current(parent) == *setting.get("dependsValue").unwrap_or(&json!(true))
            }
            None => true,
        }
    }
    /// A9: why a dependent row is dimmed, in the row itself.
    fn needs(&self, setting: &Json) -> String {
        let parent = setting["dependsOn"]
            .as_str()
            .and_then(|id| self.registry.setting(id));
        let label = parent.map_or_else(String::new, |p| self.registry.text(p, "labelId"));
        match parent.and_then(|p| {
            self.registry
                .array(p, "options")
                .find(|o| Some(&o["value"]) == setting.get("dependsValue"))
        }) {
            Some(option) => tr(
                "bead.settings.needs-choice",
                &[
                    ("setting", &label),
                    ("choice", &self.registry.text(option, "labelId")),
                ],
            ),
            None => tr("bead.settings.needs-on", &[("setting", &label)]),
        }
    }
    /// The known values of a text setting as `(value, label)`: font families, connected outputs.
    fn source(&self, setting: &Json, state: &State) -> Vec<(String, String)> {
        let same = |list: &[String]| -> Vec<(String, String)> {
            list.iter().map(|f| (f.clone(), f.clone())).collect()
        };
        match setting["source"].as_str() {
            Some("fonts") => same(&state.fonts[0]),
            Some("mono-fonts") => same(&state.fonts[1]),
            Some("outputs") => self
                .topic("displays")
                .iter()
                .flat_map(|d| d["outputs"].as_array().into_iter().flatten())
                .filter_map(|o| {
                    let name = o["name"].as_str()?;
                    let model = o["model"].as_str().unwrap_or("");
                    Some((
                        name.to_owned(),
                        if model.is_empty() {
                            name.to_owned()
                        } else {
                            format!("{name} · {model}")
                        },
                    ))
                })
                .collect(),
            _ => Vec::new(),
        }
    }
    fn table_part(&self, setting: &Json, part: &str) -> Option<&Json> {
        setting["table"][part]
            .as_str()
            .and_then(|id| self.registry.setting(id))
    }
    /// A table cell "<row>:<column>" (rows from 1, as the kit names them): the list it lives in
    /// and its index there.
    fn cell<'a>(&'a self, setting: &'a Json, how: &str) -> Option<(&'a Json, usize)> {
        let (row, column) = how.split_once(':')?;
        let at = row.parse::<usize>().ok()?.checked_sub(1)?;
        let count = self.current(self.table_part(setting, "count")?).as_u64()?;
        let target = match column {
            "short" => self.table_part(setting, "short")?,
            "long" => setting,
            _ => return None,
        };
        (at < (count as usize).min(MAX_ITEMS)).then_some((target, at))
    }
    /// A list with known choices: one row per choice and the list as it would be written. An
    /// empty stored list shows its default (or every choice) as on. `list.toggles` names a second
    /// list that holds on/off while this one holds the order.
    fn switches(&self, setting: &Json, state: &State) -> (Vec<Switch>, Vec<Json>) {
        let id = setting["id"].as_str().unwrap_or("");
        let list = &setting["list"];
        let known: Vec<&Json> = self
            .registry
            .array(setting, "choices")
            .chain(self.registry.array(list, "items"))
            .collect();
        let array = |v: &Json| v.as_array().cloned().unwrap_or_default();
        let default = array(&setting["default"]);
        let closed = !default.is_empty() || !known.is_empty();
        let mut values = array(&self.current(setting));
        if values.is_empty() {
            values = default;
        }
        if values.is_empty() {
            values = known.iter().map(|k| k["value"].clone()).collect();
        }
        let label = |v: &Json| match known.iter().find(|k| k["value"] == *v) {
            Some(k) => k["labelId"]
                .as_str()
                .or(k["label"].as_str())
                .map(|l| self.registry.label(l)),
            // A list without known choices (startup apps) names its own rows.
            None if known.is_empty() => v["label"].as_str().or(v.as_str()).map(String::from),
            None => None,
        };
        let ordered = self.registry.ordered.iter().any(|o| o == id);
        let toggles = list["toggles"]
            .as_str()
            .and_then(|t| self.registry.setting(t));
        let marked = toggles.map(|t| self.marked(t));
        // An empty list would mean the defaults (or every choice) again.
        let closed = match toggles {
            Some(t) => t.get("choices").is_some(),
            None => closed,
        };
        let mut rows: Vec<Switch> = Vec::new();
        let off = known
            .iter()
            .copied()
            .map(|k| &k["value"])
            .chain(state.dropped.iter().filter(|d| d.0 == id).map(|d| &d.1))
            .filter(|_| marked.is_none());
        for (value, listed) in values
            .iter()
            .map(|v| (v, true))
            .chain(off.map(|v| (v, false)))
        {
            if rows.iter().any(|r| r.value == *value) {
                continue;
            }
            // A stored value the list does not know stays stored, without a row.
            let Some(label) = label(value) else { continue };
            let locked = list["locked"].as_array().is_some_and(|l| l.contains(value));
            let on = match &marked {
                Some(marked) => locked || marked.contains(value) != (list["hides"] == true),
                None => listed,
            };
            rows.push(Switch {
                value: value.clone(),
                label,
                on,
                locked,
                movable: ordered && !locked && (on || marked.is_some()),
            });
        }
        if marked.is_none() && !ordered {
            // Order means nothing to the reader of an unordered list: rows keep their place.
            rows.sort_by_key(|r| known.iter().position(|k| k["value"] == r.value));
        }
        // So the last one stays on.
        if closed && rows.iter().filter(|r| r.on).count() == 1 {
            rows.iter_mut()
                .filter(|r| r.on)
                .for_each(|r| r.locked = true);
        }
        (rows, values)
    }
    /// The on/off half of a `list.toggles` pair. Like any list with known choices, an empty one
    /// shows them all (the top bar's modules), so its first switch writes the others (D4).
    fn marked(&self, toggles: &Json) -> Vec<Json> {
        let stored = self
            .current(toggles)
            .as_array()
            .cloned()
            .unwrap_or_default();
        if stored.is_empty() {
            return self
                .registry
                .array(toggles, "choices")
                .map(|c| c["value"].clone())
                .collect();
        }
        stored
    }
    fn switch_rows(&self, setting: &Json, state: &State) -> Vec<Json> {
        let id = setting["id"].as_str().unwrap_or("");
        let (rows, _) = self.switches(setting, state);
        let arg = |verb: &str, i: usize, can: bool| {
            if can {
                format!("set:{id}|{verb}:{i}")
            } else {
                String::new()
            }
        };
        rows.iter()
            .enumerate()
            .map(|(i, r)| {
                let beside = |j: Option<usize>| {
                    r.movable && j.and_then(|j| rows.get(j)).is_some_and(|o| o.movable)
                };
                json!({"label": r.label, "on": r.on, "flip": arg("flip", i, !r.locked),
                    "up": arg("up", i, beside(i.checked_sub(1))),
                    "down": arg("down", i, beside(Some(i + 1)))})
            })
            .collect()
    }
    /// A switch or a move in such a list: the setting to write and its new value. The first
    /// change of a list that showed its defaults writes all of them (D4).
    fn switch_op<'a>(&'a self, setting: &'a Json, how: &str) -> Option<(&'a Json, Json)> {
        let (verb, index) = how.split_once(':')?;
        let index: usize = index.parse().ok()?;
        let (rows, mut values) = self.switches(setting, &self.state.borrow());
        let row = rows.get(index)?;
        let at = |values: &[Json], r: &Switch| values.iter().position(|v| *v == r.value);
        match verb {
            "flip" if !row.locked => {
                let mut target = setting;
                if let Some(other) = setting["list"]["toggles"]
                    .as_str()
                    .and_then(|t| self.registry.setting(t))
                {
                    target = other;
                    values = self.marked(other);
                }
                match at(&values, row) {
                    Some(i) => {
                        values.remove(i);
                        let id = setting["id"].as_str().unwrap_or("").to_owned();
                        self.state
                            .borrow_mut()
                            .dropped
                            .push((id, row.value.clone()));
                    }
                    None if values.len() < MAX_ITEMS => values.push(row.value.clone()),
                    None => return None,
                }
                Some((target, Json::Array(values)))
            }
            "up" | "down" => {
                let other = rows.get(if verb == "up" {
                    index.checked_sub(1)?
                } else {
                    index + 1
                })?;
                if !(row.movable && other.movable) {
                    return None;
                }
                let (a, b) = (at(&values, row)?, at(&values, other)?);
                values.swap(a, b);
                Some((setting, Json::Array(values)))
            }
            _ => None,
        }
    }
    /// The second key of a two-key choice (Animations), sent once the first write shows in the
    /// store; a failed first write drops it.
    fn follow_up(&self) {
        let Some((rev, id, value)) = self.state.borrow().then.clone() else {
            return;
        };
        if self.state.borrow().pending.is_some() {
            return;
        }
        let setting = self.registry.setting(&id);
        let failed = setting.is_none() || !self.state.borrow().message.is_empty();
        let written = setting
            .is_some_and(|s| self.document(s["store"]["id"].as_str().unwrap_or("")).0 != rev);
        if failed || written {
            self.state.borrow_mut().then = None;
        }
        if let (false, true, Some(setting), Some(wake)) =
            (failed, written, setting, self.wake.borrow().clone())
        {
            self.submit(setting, value, wake);
        }
    }
    /// Re-read the `capabilities` flags from the followed topic.
    fn refresh_caps(&self) {
        let flags = self
            .topic("capabilities")
            .map(|t| t["flags"].clone())
            .filter(Json::is_object);
        *self.caps.borrow_mut() = flags;
    }
    /// A registry `visibleWhen`/`enabledWhen` condition. No condition, or no published flags,
    /// allows everything.
    fn allowed(&self, condition: Option<&Json>) -> bool {
        match (condition, &*self.caps.borrow()) {
            (Some(condition), Some(flags)) => holds(flags, condition),
            _ => true,
        }
    }
    /// QML hides a `backend: "planned"` setting (and a section left empty) outside development.
    fn planned(setting: &Json) -> bool {
        setting["backend"] == "planned"
    }
    /// Rows the Settings app cannot edit as a plain control: helper adapters, object lists
    /// (launcher entries, startup apps) and editors only the QML shell has.
    fn unavailable(&self, setting: &Json) -> bool {
        let id = setting["id"].as_str().unwrap_or("");
        (setting.get("adapter").is_some()
            && !self.app_theme(setting)
            && !Self::input_adapter(setting))
            || setting.get("backend").is_some()
            || setting["entityType"] == "entry"
            || (setting.get("editorOwned").is_some()
                && setting["type"] == "array"
                && !self.registry.ordered.iter().any(|o| o == id))
    }

    /// The control a value gets: a setting with `options` is a choice whatever it stores.
    fn kind(setting: &Json) -> Option<&str> {
        if setting["options"].is_array() {
            Some("enum")
        } else {
            setting["type"].as_str()
        }
    }
    /// An array drawn as switches (N3): it names its choices, or is marked `list`.
    fn switched(setting: &Json) -> bool {
        setting.get("choices").is_some() || setting.get("list").is_some()
    }

    fn row(&self, setting: &Json, editable: bool, state: &State) -> Json {
        let id = setting["id"].as_str().unwrap_or("");
        let label = self.registry.text(setting, "labelId");
        let description = self.registry.text(setting, "descriptionId");
        let depends = self.depends_on(setting);
        let mut row = json!({"id": id, "label": label, "description": description,
            "enabled": editable && depends && self.allowed(setting.get("enabledWhen")),
            "editing": state.editing == id});
        // A9: a dependent row sits indented under its parent (when that is the row above it, in the
        // same section) and says what it waits for.
        if let Some(parent) = setting["dependsOn"]
            .as_str()
            .and_then(|id| self.registry.setting(id))
        {
            row["indent"] = (parent["section"] == setting["section"]).into();
            if !depends {
                row["description"] = self.needs(setting).into();
            }
        }
        if self.app_theme(setting) {
            return self.target_row(setting, row);
        }
        if self.unavailable(setting) {
            let reason = if setting["unavailableId"].is_string() {
                self.registry.text(setting, "unavailableId")
            } else if setting.get("adapter").is_some() {
                // A helper adapter in QML: Bead needs a published contract for it.
                tr("bead.settings.requires-contract", &[])
            } else {
                tr("bead.settings.not-here", &[])
            };
            // B0067: the QML row keeps its label and description and adds a muted caption with the reason.
            row["kind"] = "help".into();
            row["title"] = label.clone().into();
            row["note"] = reason.clone().into();
            row["label"] = format!("{label}: {reason}").into();
            return row;
        }
        if setting["adapter"] == "keyboard-layout" {
            return self.layout_row(setting, row);
        }
        // Several switches drawn as one chip row: each chip is its member's own toggle.
        if let Some(members) = setting["chips"]["members"].as_array() {
            row["kind"] = "actions".into();
            row["chips"] = true.into();
            row["label"] = self.registry.text(&setting["chips"], "labelId").into();
            row["description"] = self
                .registry
                .text(&setting["chips"], "descriptionId")
                .into();
            row["options"] = members
                .iter()
                .filter_map(|m| self.registry.setting(m.as_str()?))
                .map(|m| {
                    json!({"id": format!("set:{}", m["id"].as_str().unwrap_or("")),
                        "label": self.registry.text(m, "chipId"),
                        "selected": self.current(m) == json!(true), "enabled": true})
                })
                .collect();
            return row;
        }
        let value = self.current(setting);
        // Staged values show as the pending choice until applied or discarded.
        let staged = state
            .staged
            .as_ref()
            .filter(|(s, _)| s == id)
            .map(|(_, v)| v.clone());
        let shown = staged.clone().unwrap_or(value);
        row["staged"] = staged.is_some().into();
        row["apply"] = (setting["apply"] == "confirm").into();
        match Self::kind(setting) {
            // One choice kept in two switches: Full, Reduced (the second switch) or Off.
            Some("boolean") if setting.get("levels").is_some() => {
                let reduced = setting["levels"]["reduce"]
                    .as_str()
                    .and_then(|r| self.registry.setting(r))
                    .is_some_and(|r| self.current(r) == json!(true));
                let level = match (shown == json!(true), reduced) {
                    (true, false) => 0,
                    (true, true) => 1,
                    _ => 2,
                };
                row["kind"] = "choice".into();
                row["options"] = self
                    .registry
                    .array(&setting["levels"], "options")
                    .enumerate()
                    .map(|(i, o)| {
                        json!({"id": format!("set:{id}|level:{i}"), "label": self.registry.text(o, "labelId"),
                            "selected": i == level, "enabled": true})
                    })
                    .collect();
            }
            Some("boolean") => {
                row["kind"] = "toggle".into();
                row["checked"] = (shown == json!(true)).into();
            }
            Some(kind @ ("integer" | "number")) => {
                let (min, max, step) = number_step(setting);
                row["kind"] = "number".into();
                row["number"] = shown.clone();
                row["text"] = shown
                    .as_f64()
                    .map(|n| format!("{}", tidy(n)))
                    .unwrap_or_default()
                    .into();
                row["integer"] = (kind == "integer").into();
                row["min"] = json!(min);
                row["max"] = json!(max);
                row["step"] = json!(step);
                row["unit"] = setting["unit"].as_str().unwrap_or("").into();
                row["at_min"] = (shown.as_f64().unwrap_or(min) <= min).into();
                row["at_max"] = (shown.as_f64().unwrap_or(max) >= max).into();
            }
            Some("enum") => {
                let options: Vec<Json> = self
                    .registry
                    .array(setting, "options")
                    .enumerate()
                    .map(|(i, o)| {
                        json!({"id": format!("set:{id}|{i}"), "label": self.registry.text(o, "labelId"),
                            "selected": o["value"] == shown, "enabled": self.allowed(o.get("enabledWhen"))})
                    })
                    .collect();
                // QML (`SettingsRow`): up to four options are a segmented row, more are a drop-down.
                if options.len() > SEGMENTS {
                    row["kind"] = "select".into();
                    // A number outside the menu (set by hand) still reads as itself.
                    let other = shown.as_f64().map_or(Json::from(""), |n| {
                        format!("{n} {}", setting["unit"].as_str().unwrap_or("")).into()
                    });
                    row["text"] = options
                        .iter()
                        .find(|o| o["selected"] == true)
                        .map_or(other, |o| o["label"].clone());
                    if nacre_protocol::settings::saved_source(setting, &shown) {
                        row["text"] = tr("bead.settings.palette-saved", &[]).into();
                    }
                } else {
                    row["kind"] = "choice".into();
                }
                row["options"] = options.into();
            }
            Some("string") => {
                let text = shown.as_str().unwrap_or("").to_owned();
                if id == "wallpaper.motion.lockWallpaper" {
                    row["kind"] = "picker".into();
                    let mut items = vec![
                        json!({"id":"do:lock-wallpaper|", "label":tr("bead.settings.wallpaper-current", &[]), "selected":text.is_empty()}),
                    ];
                    let query = state.pick.trim().to_lowercase();
                    items.extend(state.lock_wallpapers.iter().filter(|choice| {
                        query.is_empty() || choice["label"].as_str().unwrap_or("").to_lowercase().contains(&query)
                    }).take(MAX_RESULTS).filter_map(|choice| {
                        let value = choice["value"].as_str()?;
                        Some(json!({"id":format!("do:lock-wallpaper|{value}"), "label":choice["label"], "selected":value == text}))
                    }));
                    row["items"] = items.into();
                    row["placeholder"] = tr("bead.settings.wallpaper-pick", &[]).into();
                    row["empty"] = tr("bead.settings.no-results", &[]).into();
                    return row;
                }
                row["kind"] = "text".into();
                row["text"] = if text.is_empty() {
                    tr("bead.settings.default-value", &[])
                } else {
                    text.clone()
                }
                .into();
                // Known values (fonts, monitors) are a menu; without the list it stays a text field.
                let choices = self.source(setting, state);
                if !choices.is_empty() {
                    let typed = state.pick.trim().to_lowercase();
                    let matching: Vec<Json> = choices
                        .iter()
                        .enumerate()
                        .filter(|(_, (_, label))| label.to_lowercase().contains(&typed))
                        .map(|(i, (value, label))| {
                            json!({"id": format!("set:{id}|pick:{i}"), "label": label,
                                "selected": *value == text, "enabled": true})
                        })
                        .collect();
                    let more = matching.len().saturating_sub(MAX_RESULTS);
                    let mut options = vec![json!({"id": format!("set:{id}|pick:"),
                        "label": tr("bead.settings.default-value", &[]),
                        "selected": text.is_empty(), "enabled": true})];
                    options.extend(matching.into_iter().take(MAX_RESULTS));
                    row["kind"] = "select".into();
                    row["wide"] = true.into();
                    row["options"] = options.into();
                    if choices.len() > 8 {
                        row["filter"] = tr("bead.settings.choice-filter", &[]).into();
                        row["empty"] = tr("bead.settings.no-results", &[]).into();
                    }
                    if more > 0 {
                        row["more"] =
                            tr("bead.settings.zone-more", &[("count", &more.to_string())]).into();
                    }
                    return row;
                }
                if let Some(color) = hex_color(&text) {
                    row["swatch"] = json!(color);
                }
            }
            // A4: one table over two lists: this one is the long column.
            Some("array") if setting.get("table").is_some() => {
                let list = |part: &str| {
                    self.table_part(setting, part)
                        .map(|s| self.current(s))
                        .unwrap_or_default()
                };
                let (short, count) = (list("short"), list("count").as_u64().unwrap_or(0));
                let text = |list: &Json, i: usize| list[i].as_str().unwrap_or("").to_owned();
                row["kind"] = "table".into();
                row["rows"] = (0..(count as usize).min(MAX_ITEMS))
                    .map(|i| json!({"index": (i + 1).to_string(), "short": text(&short, i), "long": text(&shown, i)}))
                    .collect::<Vec<_>>()
                    .into();
                if let Some((at, column)) = state
                    .editing
                    .strip_prefix(id)
                    .and_then(|cell| cell.strip_prefix('#')?.split_once(':'))
                {
                    row["cell"] =
                        json!({"row": at.parse::<usize>().unwrap_or(0), "column": column});
                }
            }
            Some("array") if Self::switched(setting) => {
                row["kind"] = "switches".into();
                row["reorder"] = self.registry.ordered.iter().any(|o| o == id).into();
                let mut items = self.switch_rows(setting, state);
                // A second list drawn in the same one (dashboard pages, then the extras).
                if let Some(more) = setting["list"]["then"]
                    .as_str()
                    .and_then(|more| self.registry.setting(more))
                {
                    items.extend(self.switch_rows(more, state));
                }
                row["items"] = items.into();
                if setting["entityType"] == "startup" {
                    row["add"] = tr("bead.settings.add-app", &[]).into();
                    row["choices"] = state.startup_choices.iter().enumerate().map(|(i, (label, value))| {
                        json!({"id": format!("do:list-add|{id}|g{}i{i}", state.startup_choices_generation), "label": label,
                            "selected": shown.as_array().is_some_and(|values| values.contains(value))})
                    }).collect::<Vec<_>>().into();
                }
            }
            Some("array") => {
                row["kind"] = "list".into();
                let items: Vec<Json> = shown
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(MAX_ITEMS)
                    .enumerate()
                    .map(|(i, v)| {
                        json!({"id": format!("{id}|rm:{i}"), "up": format!("{id}|up:{i}"),
                            "down": format!("{id}|down:{i}"),
                            "label": v.as_str().map_or_else(|| v.to_string(), String::from)})
                    })
                    .collect();
                row["reorder"] = self.registry.ordered.iter().any(|o| o == id).into();
                row["items"] = items.into();
            }
            _ => {
                row["kind"] = "help".into();
            }
        }
        row
    }

    fn page_items(&self, page: &str, state: &State) -> (Vec<Json>, Vec<String>) {
        let registry = &self.registry;
        let editable = registry.editable(page);
        let mut items = Vec::new();
        let mut topics: Vec<String> = Vec::new();
        // A `linked` sub-page has its link among the parent's own rows, not at the top.
        let mut children: Vec<&Json> = registry
            .array(&registry.navigation, "pages")
            .filter(|p| p["parent"] == page && self.allowed(p.get("visibleWhen")))
            .filter(|p| p["linked"] != true)
            .collect();
        children.sort_by_key(|p| Registry::order(p));
        for child in children {
            let id = child["id"].as_str().unwrap_or("");
            items.push(json!({"id": format!("link:{id}"), "kind": "link", "page": id,
                "label": registry.text(child, "labelId"), "description": registry.text(child, "descriptionId")}));
        }
        let mut sections: Vec<&Json> = registry
            .array(&registry.settings, "sections")
            .filter(|s| s["page"] == page && self.allowed(s.get("visibleWhen")))
            .collect();
        sections.sort_by_key(|s| Registry::order(s));
        for section in &sections {
            let sid = section["id"].as_str().unwrap_or("");
            let mut body = Vec::new();
            for setting in registry
                .array(&registry.settings, "settings")
                .filter(|s| s["page"] == page && s["section"].as_str() == Some(sid))
                .filter(|s| !Self::planned(s) && self.allowed(s.get("visibleWhen")))
            {
                if let Some(store) = setting["store"]["id"].as_str()
                    && !self.unavailable(setting)
                {
                    let topic = format!("settings.store.{store}");
                    if !topics.contains(&topic) {
                        topics.push(topic);
                    }
                }
                if setting["source"] == "outputs" && !topics.iter().any(|t| t == "displays") {
                    topics.push("displays".into());
                }
                // A setting drawn inside another row (a chip, a list's on/off half) has none of its own.
                if setting.get("partOf").is_some() {
                    continue;
                }
                body.push(self.row(setting, editable, state));
                body.extend(self.after_row(setting, editable, state));
            }
            if section.get("customType").is_some() {
                match self.custom_rows(section, editable, state) {
                    Some((rows, read)) => {
                        body.extend(rows);
                        for topic in read {
                            if !topics.contains(&topic) {
                                topics.push(topic);
                            }
                        }
                    }
                    None if body.is_empty() => body.push(json!({"id": format!("custom:{sid}"),
                        "kind": "help", "label": tr("bead.settings.custom-unavailable", &[])})),
                    None => {}
                }
            }
            for (rows, read) in self.extra_rows(page, sid, editable, state) {
                body.push(rows);
                for topic in read {
                    if !topics.contains(&topic) {
                        topics.push(topic);
                    }
                }
            }
            let mut actions: Vec<&Json> = registry
                .array(&registry.settings, "actions")
                .filter(|a| a["page"] == page && a["section"].as_str() == Some(sid))
                .filter(|a| !Self::planned(a) && self.allowed(a.get("visibleWhen")))
                .collect();
            actions.sort_by_key(|a| Registry::order(a));
            for action in actions {
                if let Some(row) = self.action_row(action, editable, state) {
                    body.push(row);
                }
            }
            if body.is_empty() {
                continue;
            }
            // A failed change says why on its own row; an opened search result is highlighted.
            let title = registry.text(section, "labelId");
            for row in &mut body {
                // A list under a card of the same name does not say it twice (A7).
                if row["kind"] == "switches" && row["label"] == *title {
                    row["label"] = "".into();
                }
                if !state.failed.is_empty() && row["id"] == *state.failed {
                    row["error"] = tr(&state.message, &[]).into();
                }
                if !state.found.is_empty() && row["id"] == *state.found {
                    row["found"] = true.into();
                }
            }
            // B0067: the rows travel inside their section, which the view draws as one raised card.
            // A7: a device page is a card per part (output, input, each monitor); rows before the
            // first part share a card without a title.
            if body.iter().any(|row| row["kind"] == "section") {
                let mut card = pages::part(sid, "", "");
                card["rows"] = json!([]);
                // A last, empty part closes the card before it.
                for row in body.into_iter().chain([pages::part("", "", "")]) {
                    if let (false, Some(rows)) =
                        (row["kind"] == "section", card["rows"].as_array_mut())
                    {
                        rows.push(row);
                        continue;
                    }
                    let done = std::mem::replace(&mut card, row);
                    card["rows"] = json!([]);
                    if done["label"] != "" || done["rows"] != json!([]) {
                        items.push(done);
                    }
                }
                continue;
            }
            items.push(json!({"id": format!("section:{sid}"), "kind": "section",
                "label": title, "description": registry.text(section, "descriptionId"),
                "rows": body}));
        }
        (items, topics)
    }

    fn search(&self, query: &str) -> Vec<Json> {
        self.registry.search(query, &|c| self.allowed(c))
    }

    /// The page shown for `settings.page`, or the registry default for anything unknown. QML
    /// page ids (`desktop`, `lock`, `time`, ...) resolve through the registry's `aliases` (B0197).
    /// A page its capability hides (an absent add-on) opens its group's first shown page (N0234).
    pub fn page_for(&self, requested: &str) -> String {
        let resolved = self.registry.navigation["aliases"][requested]
            .as_str()
            .unwrap_or(requested);
        let page = resolved.split('#').next().unwrap_or_default();
        match self.registry.page(page) {
            Some(found) if self.allowed(found.get("visibleWhen")) => page.into(),
            Some(found) => self
                .registry
                .groups()
                .into_iter()
                .filter(|(group, _)| group["id"] == found["group"])
                .flat_map(|(_, pages)| pages)
                .find(|p| self.allowed(p.get("visibleWhen")))
                .and_then(|p| p["id"].as_str())
                .map_or_else(|| self.registry.first_page(), String::from),
            None => self.registry.first_page(),
        }
    }

    pub fn project(&self, stores: &Stores) -> BTreeMap<String, Value> {
        let text = |name: &str| match stores.get(name) {
            Some(Value::Text(t)) => t.clone(),
            _ => String::new(),
        };
        let query = text("settings.search");
        let searching = !query.trim().is_empty();
        let ready = self.ready().is_some();
        self.state.borrow_mut().pick = text("settings.pick.text");
        // Which topics the page reads decides the leases; rows are built after they open. The
        // capability flags stay followed.
        self.refresh_caps();
        if self
            .dock_failed
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            self.say("bead.settings.unavailable-now");
        }
        // A deep link to a row (`nacre settings page#row`, the control centre's search) highlights it, as a
        // search result opened here does; the projected `settings.page` is the bare page again.
        // The one place a row is opened from outside: Bead's `bead.reveal` (B0568) can scroll to it from here.
        if let Some((_, row)) = text("settings.page").split_once('#') {
            let mut state = self.state.borrow_mut();
            (state.found, state.reveal_found) = (row.into(), true);
        }
        let page = self.page_for(&text("settings.page"));
        let mut wanted = if searching {
            Vec::new()
        } else {
            self.page_items(&page, &self.state.borrow()).1
        };
        for base in ALWAYS {
            if !wanted.iter().any(|t| t == base) {
                wanted.push((*base).into());
            }
        }
        self.retain(&wanted);
        self.refresh_caps();
        self.fetch_wallpaper_thumbnail(&page, searching);
        self.fetch_startup_choices(&page, searching);
        self.fetch_lock_wallpapers(&page, searching);
        let notice = self.settle();
        self.follow_up();
        self.fetch(&page);
        let items = if searching {
            self.search(&query)
        } else {
            self.page_items(&page, &self.state.borrow()).0
        };
        self.display_tick(&page);
        let editable = self.registry.editable(&page);
        let readable = wanted
            .iter()
            .filter_map(|t| t.strip_prefix("settings.store."))
            .all(|store| self.document(store).2);
        let writable = ready && editable && readable;
        // F8: a store whose file has an error says so; else the last failure, unless its row shows it.
        let on_row = items.iter().any(|section| {
            section["rows"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row.get("error").is_some()))
        });
        let message = wanted
            .iter()
            .filter_map(|t| t.strip_prefix("settings.store."))
            .find_map(|store| self.store_error(store))
            .unwrap_or_else(|| {
                let state = self.state.borrow();
                if state.message.is_empty() || on_row {
                    String::new()
                } else {
                    tr(&state.message, &[])
                }
            });
        // Back (A1) only on a sub-page: to the page that opened it, else to its parent.
        let back = (!searching)
            .then(|| self.back_from(&page))
            .flatten()
            .and_then(|to| {
                self.registry
                    .page(&to)
                    .map(|p| self.registry.text(p, "labelId"))
            })
            .unwrap_or_default();
        self.state.borrow_mut().page = if searching {
            String::new()
        } else {
            page.clone()
        };
        let busy = self.state.borrow().pending.is_some();
        let mut nav = Vec::new();
        for (group, pages) in self.registry.groups() {
            let pages: Vec<&Json> = pages
                .into_iter()
                .filter(|p| self.allowed(p.get("visibleWhen")))
                .collect();
            if pages.is_empty() {
                continue;
            }
            nav.push(json!({"id": format!("group:{}", group["id"].as_str().unwrap_or("")),
                "kind": "group", "label": self.registry.text(group, "labelId"), "icon": "", "selected": false}));
            for p in pages {
                let id = p["id"].as_str().unwrap_or("");
                let selected = !searching && (page == id || page.starts_with(&format!("{id}/")));
                nav.push(
                    json!({"id": id, "kind": "page", "label": self.registry.text(p, "labelId"),
                    "icon": p["icon"].as_str().unwrap_or(""), "selected": selected}),
                );
            }
        }
        let current = self.registry.page(&page);
        let (title, description) = if searching {
            (tr("bead.settings.search-results", &[]), String::new())
        } else {
            current.map_or_else(Default::default, |p| {
                (
                    self.registry.text(p, "labelId"),
                    self.registry.text(p, "descriptionId"),
                )
            })
        };
        let reveal = self.reveal(&items);
        let mut out = BTreeMap::from([
            ("settings.page".into(), Value::Text(page)),
            ("settings.nav".into(), Value::list(nav)),
            ("settings.items".into(), Value::list(items.clone())),
            ("settings.title".into(), Value::Text(title)),
            ("settings.description".into(), Value::Text(description)),
            ("settings.message".into(), Value::Text(message)),
            ("settings.back".into(), Value::Text(back)),
            ("settings.noticed".into(), Value::Bool(!notice.is_empty())),
            ("settings.notice".into(), Value::Text(notice)),
            ("settings.writable".into(), Value::Bool(writable && !busy)),
            (
                "settings.readonly".into(),
                Value::Bool(!searching && !editable),
            ),
            ("settings.searching".into(), Value::Bool(searching)),
            ("settings.empty".into(), Value::Bool(items.is_empty())),
        ]);
        out.extend(reveal.map(|id| ("bead.reveal".into(), Value::Text(id))));
        out
    }

    /// The node of the opened search result's row, once (B0568 scrolls it into view and clears the store): the
    /// items Repeat's child keyed by its card (B0561's `k` and the id's bytes in hex), then the row's slot in the card
    /// (`settings/main.luau`: `rows`, `section`, `r<n>`).
    fn reveal(&self, items: &[Json]) -> Option<String> {
        let mut state = self.state.borrow_mut();
        if !state.reveal_found {
            return None;
        }
        let found = state.found.as_str();
        let id = items.iter().find_map(|card| {
            let n = card["rows"]
                .as_array()?
                .iter()
                .position(|row| row["id"] == found)?;
            let key: String = card["id"]
                .as_str()?
                .bytes()
                .map(|b| format!("{b:02x}"))
                .collect();
            Some(format!(
                "settings.body.content.items-scroll.items.rows.k{key}.section.r{}",
                n + 1
            ))
        })?;
        state.reveal_found = false;
        Some(id)
    }

    /// Where Back goes from `page`: the page that opened it, else its parent. `None` on a top-level page.
    fn back_from(&self, page: &str) -> Option<String> {
        let parent = self.registry.page(page)?["parent"].as_str()?;
        let origin = &self.state.borrow().origin;
        Some(if origin.is_empty() {
            parent.into()
        } else {
            origin.clone()
        })
    }

    fn say(&self, id: &str) {
        let mut state = self.state.borrow_mut();
        state.message = id.into();
        state.failed.clear();
    }

    /// One host action `settings.do`, argument `op:payload`. Returns store changes for
    /// the window (page, text field). Ids are re-resolved against the registry; the
    /// argument text never names a store, key or method.
    pub fn act(&self, arg: &str, edit_text: &str, wake: CallWake) -> BTreeMap<String, Value> {
        let none = BTreeMap::new();
        // kit.TableEditor names only its cell ("<row>:<column>"): the page's table is the setting.
        let cell = arg
            .split_once(':')
            .filter(|(row, _)| row.parse::<usize>().is_ok());
        let cell = cell.and_then(|_| {
            let page = self.state.borrow().page.clone();
            self.registry
                .array(&self.registry.settings, "settings")
                .find(|s| s["page"] == *page && s.get("table").is_some())
                .map(|table| format!("edit:{}|{arg}", table["id"].as_str().unwrap_or("")))
        });
        let arg = cell.as_deref().unwrap_or(arg);
        let (op, payload) = arg.split_once(':').unwrap_or((arg, ""));
        self.state.borrow_mut().found.clear();
        match op {
            // NCV2, the header's Dock button: the control centre opens on this page's section. Only then is
            // `wake` called, which for this action closes the window (`reload.rs`); a failed call leaves the
            // window open with the error line.
            "dock" => {
                let section = dock_section(&self.state.borrow().page);
                let (failed, retry) = (self.dock_failed.clone(), self.wake.borrow().clone());
                // Off the UI thread: the shell may take its whole 800 ms to answer.
                std::thread::spawn(move || {
                    if crate::app::command_with("controls", &[section]) {
                        wake();
                    } else {
                        failed.store(true, std::sync::atomic::Ordering::Relaxed);
                        if let Some(retry) = retry {
                            retry();
                        }
                    }
                });
                return none;
            }
            "do" if payload == "net-join-hidden" => return self.join_hidden(edit_text, wake),
            "do" => return self.do_op(payload, wake),
            "back" => {
                let page = self.state.borrow().page.clone();
                return match self.back_from(&page) {
                    Some(to) => self.act(&format!("page:{to}"), edit_text, wake),
                    None => none,
                };
            }
            "page" => {
                // A pairing nobody watches is given up.
                self.pair_answer(false);
                {
                    let mut state = self.state.borrow_mut();
                    // A sub-page remembers the top-level page that opened it; the sidebar and
                    // search never do (no visit history).
                    let target = self.page_for(payload);
                    let top = |id: &str| {
                        self.registry
                            .page(id)
                            .is_some_and(|p| p.get("parent").is_none())
                    };
                    state.origin = if self.registry.page(&target).is_some()
                        && !top(&target)
                        && top(&state.page)
                    {
                        state.page.clone()
                    } else {
                        String::new()
                    };
                    state.found = payload.split_once('#').map_or("", |(_, row)| row).into();
                    state.reveal_found = !state.found.is_empty();
                    state.editing.clear();
                    state.dropped.clear();
                    state.then = None;
                    state.confirm.clear();
                    state.picked.clear();
                    state.joining.clear();
                    state.joined = None;
                    state.hidden = false;
                    state.expanded = false;
                    state.scan_asked = false;
                    state.secret.clear();
                    state.message.clear();
                    state.failed.clear();
                    state.notice.clear();
                    state.status_asked = false;
                    state.shortcuts_asked = false;
                    match self.page_for(payload).as_str() {
                        "apps" => {
                            state.retry_startup_catalogue();
                        }
                        "lock-login" => {
                            state.retry_wallpaper_catalogue();
                        }
                        _ => {}
                    }
                }
                // The new page opens at its top, not at the scroll the last one was left at.
                return BTreeMap::from([
                    ("settings.page".into(), Value::Text(self.page_for(payload))),
                    ("settings.search".into(), Value::Text(String::new())),
                    ("settings.edit.text".into(), Value::Text(String::new())),
                    ("settings.pick.text".into(), Value::Text(String::new())),
                    ("settings.scroll".into(), Value::Number(0.)),
                ]);
            }
            "cancel" => {
                let mut state = self.state.borrow_mut();
                state.editing.clear();
                state.staged = None;
                return BTreeMap::from([("settings.edit.text".into(), Value::Text(String::new()))]);
            }
            "discard" => {
                self.state.borrow_mut().staged = None;
                return none;
            }
            _ => {}
        }
        // Everything below writes: it needs the exact method, a connected daemon and
        // a readable store on an editable page.
        let (id, how) = payload.split_once('|').unwrap_or((payload, ""));
        let Some(setting) = self.registry.setting(id) else {
            return none;
        };
        let page = setting["page"].as_str().unwrap_or("");
        if self.unavailable(setting) || !self.registry.editable(page) || !self.depends_on(setting) {
            return none;
        }
        let store = setting["store"]["id"].as_str().unwrap_or("");
        let (_, _, readable) = self.document(store);
        if self.ready().is_none() || !readable {
            self.say("bead.settings.unavailable-now");
            return none;
        }
        let current = self.current(setting);
        if op == "edit" {
            let (editing, prefill) = match self.cell(setting, how) {
                Some((list, at)) => (format!("{id}#{how}"), self.current(list)[at].clone()),
                None => (id.to_owned(), current.clone()),
            };
            self.state.borrow_mut().editing = editing;
            let prefill = prefill.as_str().unwrap_or("").to_owned();
            return BTreeMap::from([("settings.edit.text".into(), Value::Text(prefill))]);
        }
        if op == "set" && setting.get("table").is_some() {
            let editing = std::mem::take(&mut self.state.borrow_mut().editing);
            let cell = editing
                .strip_prefix(id)
                .and_then(|cell| self.cell(setting, cell.strip_prefix('#')?));
            let (Some((list, at)), Some(text)) = (cell, clean_text(edit_text)) else {
                return none;
            };
            let mut values = self.current(list).as_array().cloned().unwrap_or_default();
            values.resize(values.len().max(at + 1), json!(""));
            values[at] = json!(text);
            // A list is as long as its last named row.
            while values.last().is_some_and(|v| v.as_str() == Some("")) {
                values.pop();
            }
            self.submit(list, Json::Array(values), wake);
            return BTreeMap::from([("settings.edit.text".into(), Value::Text(String::new()))]);
        }
        if op == "set" && Self::switched(setting) {
            if let Some((target, value)) = self.switch_op(setting, how) {
                self.submit(target, value, wake);
            }
            return none;
        }
        if let (Some(level), Some(reduce)) = (
            how.strip_prefix("level:").filter(|_| op == "set"),
            setting["levels"]["reduce"]
                .as_str()
                .and_then(|r| self.registry.setting(r)),
        ) {
            let (animate, calm) = match level {
                "0" => (true, Some(false)),
                "1" => (true, Some(true)),
                "2" => (false, None),
                _ => return none,
            };
            // Off is the first key alone; Full and Reduced may need both, one write at a time.
            let second = calm.filter(|c| self.current(reduce) != json!(c));
            if current != json!(animate) {
                let (rev, _, _) = self.document(store);
                self.state.borrow_mut().then =
                    second.map(|c| (rev, reduce["id"].as_str().unwrap_or("").into(), json!(c)));
                self.submit(setting, json!(animate), wake);
            } else if let Some(c) = second {
                self.submit(reduce, json!(c), wake);
            }
            return none;
        }
        let value: Option<Json> = match (op, Self::kind(setting)) {
            ("apply", _) => self
                .state
                .borrow_mut()
                .staged
                .take()
                .filter(|(s, _)| s == id)
                .map(|(_, v)| v),
            ("set", Some("boolean")) => Some(json!(current != json!(true))),
            ("set", Some(kind @ ("integer" | "number"))) => {
                how.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| {
                    let (min, max, step) = number_step(setting);
                    let snapped = (min + ((n - min) / step).round() * step).clamp(min, max);
                    if kind == "integer" {
                        json!(snapped.round() as i64)
                    } else {
                        json!(tidy(snapped))
                    }
                })
            }
            ("set", Some("enum")) => how
                .parse::<usize>()
                .ok()
                .and_then(|i| setting["options"].get(i))
                .map(|o| o["value"].clone()),
            // A menu choice is looked up again in the list it came from; an empty index is the default.
            ("set", Some("string")) => match how.strip_prefix("pick:") {
                Some("") => Some(json!("")),
                Some(index) => index.parse::<usize>().ok().and_then(|i| {
                    let choices = self.source(setting, &self.state.borrow());
                    choices.get(i).map(|(value, _)| json!(value))
                }),
                None => clean_text(edit_text).map(Json::String),
            },
            ("set", Some("array")) => {
                let mut list = current.as_array().cloned().unwrap_or_default();
                if let Some(index) = how
                    .strip_prefix("rm:")
                    .and_then(|i| i.parse::<usize>().ok())
                {
                    (index < list.len()).then(|| {
                        list.remove(index);
                        Json::Array(list.clone())
                    })
                } else if let Some((from, to)) = how
                    .split_once(':')
                    .filter(|_| self.registry.ordered.iter().any(|o| o == id))
                    .and_then(|(dir, i)| Some((dir, i.parse::<usize>().ok()?)))
                    .and_then(|(dir, i)| match dir {
                        "up" => i.checked_sub(1).map(|j| (i, j)),
                        "down" => Some((i, i + 1)),
                        _ => None,
                    })
                {
                    (from < list.len() && to < list.len()).then(|| {
                        list.swap(from, to);
                        Json::Array(list.clone())
                    })
                } else if how == "add" && list.len() < MAX_ITEMS {
                    clean_text(edit_text).filter(|t| !t.is_empty()).map(|t| {
                        list.push(Json::String(t));
                        Json::Array(list.clone())
                    })
                } else {
                    None
                }
            }
            _ => None,
        };
        let Some(value) = value else { return none };
        if setting["apply"] == "confirm" && op != "apply" {
            self.state.borrow_mut().staged = Some((id.into(), value));
            return none;
        }
        self.submit(setting, value, wake);
        let mut changes = BTreeMap::new();
        if matches!(setting["type"].as_str(), Some("string" | "array")) {
            self.state.borrow_mut().editing.clear();
            changes.insert("settings.edit.text".into(), Value::Text(String::new()));
        }
        changes
    }

    fn submit(&self, setting: &Json, value: Json, wake: CallWake) {
        let (rev, _, _) = self.document(setting["store"]["id"].as_str().unwrap_or(""));
        // The revision fence: a stale revision is refused and nothing is replayed.
        let params = json!({"store": setting["store"]["id"], "key": setting["store"]["key"],
            "value": value, "rev": rev});
        let free = self.state.borrow().pending.is_none();
        self.call(METHOD, params, wake, "");
        if free {
            self.state.borrow_mut().target = setting["id"].as_str().unwrap_or("").into();
        }
    }

    /// One daemon call at a time: the published method, its advertised deadline, the boot it was
    /// seen on. The reply is read by `settle` on a later projection.
    fn call(&self, method: &str, params: Json, wake: CallWake, ok: &str) {
        let mut state = self.state.borrow_mut();
        if state.pending.is_some() {
            return;
        }
        state.message.clear();
        state.failed.clear();
        state.notice.clear();
        let (Some((boot, timeout)), Some(client)) = (self.ready_for(method), &self.client) else {
            state.message = "bead.settings.unavailable-now".into();
            return;
        };
        match client.begin_call(
            method.into(),
            params,
            timeout,
            CallGuard { boot, version: 1 },
            Some(wake),
        ) {
            Ok(ticket) => {
                state.pending = Some(ticket);
                state.pending_write = method == METHOD;
                state.on_ok = ok.into();
            }
            Err(_) => state.message = "bead.settings.save-failed".into(),
        }
    }
}

/// Tab in the Settings window (A12): the search field, then the page, then the sidebar. `ids` are
/// the focusable nodes in view order; the result is the one to focus.
pub fn tab_next(ids: &[&str], focused: Option<&str>, backward: bool) -> Option<String> {
    let zone = |id: &str| match (id.contains(".sidebar."), id.ends_with(".search")) {
        (true, true) => 0,
        (true, false) => 2,
        _ => 1,
    };
    let mut order = ids.to_vec();
    order.sort_by_key(|id| zone(id));
    let last = order.len().checked_sub(1)?;
    let next = match (
        focused.and_then(|f| order.iter().position(|id| *id == f)),
        backward,
    ) {
        (None, false) => 0,
        (None, true) => last,
        (Some(at), false) => (at + 1) % order.len(),
        (Some(at), true) => (at + last) % order.len(),
    };
    Some(order[next].into())
}

/// The control centre section (`nacre controls <section>`) that matches a Settings page; the overview for the rest.
pub(crate) fn dock_section(page: &str) -> &'static str {
    match page.split('/').next().unwrap_or("") {
        "network" => "network",
        "bluetooth" => "bluetooth",
        "power" => "battery",
        "sound" => "sound",
        "date-time-language" => "calendar",
        _ => "home",
    }
}

/// The Settings window as a framework `WindowSpec`: one factory, one deep-link mapping.
pub fn window_spec(
    root: std::path::PathBuf,
    palette: std::path::PathBuf,
    colors: bead::render::Palette,
    client: Option<Client>,
    trace: bool,
) -> Result<bead::wayland::WindowSpec, Box<dyn std::error::Error>> {
    let path = root.join("settings/behavior.luau");
    let dimensions = bead::ui::script::Script::load(&std::fs::read(&path)?, &path)?.schema()?;
    let number = |key: &str| -> Result<f64, Box<dyn std::error::Error>> {
        match dimensions.get(key) {
            Some(Value::Number(n)) if n.is_finite() && *n > 0. => Ok(*n),
            _ => Err(format!("invalid Settings window dimension: {key}").into()),
        }
    };
    let size = (
        number("window.width")? as u32,
        number("window.height")? as u32,
    );
    let min_size = (
        number("window.min_width")? as u32,
        number("window.min_height")? as u32,
    );
    let preferred_min = (
        number("window.preferred_min_width")? as u32,
        number("window.preferred_min_height")? as u32,
    );
    let fraction = (
        number("window.width_fraction")?,
        number("window.height_fraction")?,
    );
    let mut fallback = crate::sound::fallback(colors.get("surface")?);
    fallback.motion = None;
    fallback.primitives.clear();
    fallback.offset = (0., 0.);
    fallback.width = 800.;
    fallback.bounds = bead::render::Rect::new(0., 0., 800., 600.);
    let cold = fallback.clone();
    let mut spec = bead::wayland::WindowSpec::new(
        "nacre-settings",
        tr("bead.settings.title", &[]),
        size,
        fallback,
        Arc::new(move |_| {
            let session = bead::ui::Session::new(
                root.clone(),
                "settings/main.luau".into(),
                palette.clone(),
                colors.clone(),
                cold.clone(),
            );
            crate::reload::Runtime::new(session)
                .with_trace(trace)
                .with_settings(client.clone(), &root)
                .map(|r| Box::new(r) as Box<dyn bead::wayland::SceneSource>)
                .map_err(|e| e.to_string())
        }),
    );
    spec.min_size = min_size;
    spec.size_for_output = Some(Arc::new(move |output| {
        (
            ((f64::from(output.0) * fraction.0) as u32)
                .max(preferred_min.0)
                .min(size.0),
            ((f64::from(output.1) * fraction.1) as u32)
                .max(preferred_min.1)
                .min(size.1),
        )
    }));
    spec.model = Arc::new(|args| {
        args.first()
            .and_then(Json::as_str)
            .map(|page| {
                BTreeMap::from([
                    ("settings.page".into(), Value::Text(page.into())),
                    ("settings.search".into(), Value::Text(String::new())),
                    ("settings.scroll".into(), Value::Number(0.)),
                ])
            })
            .unwrap_or_default()
    });
    Ok(spec)
}
