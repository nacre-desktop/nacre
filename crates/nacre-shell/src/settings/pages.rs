// SPDX-License-Identifier: GPL-3.0-only
//! B0063: the registry's custom sections (`customType`) and action rows. This is the Nacre edge of
//! the Settings window: it knows which topics and methods the published contracts (N0042, N0046,
//! N0047, N0049) give each section and turns them into generic rows (`info`, `actions`, `device`,
//! `picker`, `help`) that `shell/settings/main.luau` draws with kit components. B0070: the
//! contracts of N0051 (history clears, input store, shortcuts, status, tools, launches) replace
//! the "requires a Nacre contract" lines; a control with no contract left is still a `help` row.
use super::*;

/// The controller's fixed presets (N0049) and their texts.
const PRESETS: [(&str, &str); 7] = [
    ("normal", "bead.settings.preset-normal"),
    ("focused", "bead.settings.preset-focused"),
    ("presentation", "bead.settings.preset-presentation"),
    ("minimal", "bead.settings.preset-minimal"),
    ("meeting", "bead.settings.preset-meeting"),
    ("music", "bead.settings.preset-music"),
    ("docked", "bead.settings.preset-docked"),
];
const ROLES: [&str; 6] = ["Browser", "Nacre AI", "Discord", "Spotify", "Mail", "Brain"];
const CLOCKS: [&str; 2] = ["12-hour", "24-hour"];
const MAX_ZONES: usize = 2048;
const ZONE_ROWS: usize = 8;
const HISTORY_ROWS: usize = 20;
const NODE_NAME_LEN: usize = 128;
const SHORTCUT_ROWS: usize = 150;
const SERVICE_ROWS: usize = 16;
const LAYOUT_ROWS: usize = 8;
const MAX_LAYOUTS: usize = 1024;
const LAYOUT_LIST: &str = "/usr/share/X11/xkb/rules/base.lst";
const MAX_LAYOUT_FILE: u64 = 4 << 20;
const MAX_LAYOUT_TEXT: usize = 160;
/// How long a Wi-Fi row reads "Connecting…" without an outcome (the status popout's readback wait).
const JOIN_WAIT: Duration = Duration::from_secs(30);

/// A history the Privacy page clears: the confirm/op name, the method and the texts.
struct History {
    op: &'static str,
    method: &'static str,
    params: fn() -> Json,
    confirm: &'static str,
    done: &'static str,
}
const HISTORIES: [History; 3] = [
    History {
        op: "clear-history",
        method: "notifications.clear",
        params: || json!({"scope": "history"}),
        confirm: "bead.settings.history-confirm",
        done: "",
    },
    History {
        op: "clear-clipboard",
        method: "clipboard.clear_history",
        params: || json!({}),
        confirm: "bead.settings.clipboard-confirm",
        done: "bead.settings.history-cleared",
    },
    History {
        op: "clear-launcher",
        method: "launcher.clear_history",
        params: || json!({}),
        confirm: "bead.settings.launcher-confirm",
        done: "bead.settings.history-cleared",
    },
];
/// A launch button: the closed set of what a Settings control may start, by key. The first is
/// the daemon method and its parameters, the second what to ask instead when the daemon
/// answers `unavailable` (the power service fix without `powerprofilesctl` opens the packages menu).
type Launch = (&'static str, Json, Option<(&'static str, Json)>);
fn launch(key: &str) -> Option<Launch> {
    let dispatch = |target: &str, method: &str, args: Json| json!({"target": target, "method": method, "args": args});
    Some(match key {
        "widgets" => ("ui.dispatch", dispatch("widgets", "open", json!([])), None),
        "sidebar" => ("ui.dispatch", dispatch("nacre", "left", json!([])), None),
        "welcome" => (
            "ui.dispatch",
            dispatch("welcomeApp", "open", json!([])),
            None,
        ),
        "colors" => (
            "ui.dispatch",
            dispatch("colorsApp", "open", json!([])),
            None,
        ),
        "wallpaper" => (
            "ui.dispatch",
            dispatch("nacre", "mode", json!(["wallpaper"])),
            None,
        ),
        "control-tiles" => (
            "ui.dispatch",
            dispatch("nacre", "controls", json!(["edit"])),
            None,
        ),
        "brain" => ("brain.open", json!({}), None),
        "power-service" => (
            "tools.launch",
            json!({"tool": key}),
            Some((
                "ui.dispatch",
                dispatch(
                    "nacre",
                    "menu",
                    json!(["software.packages", "power-profiles-daemon"]),
                ),
            )),
        ),
        "audio-manager" | "connection-editor" | "setup" | "ai-workspace" | "aur-review-policy"
        | "updates" => ("tools.launch", json!({"tool": key}), None),
        _ => return None,
    })
}
/// The ids of the `! layout` section of an XKB `base.lst`, with their names.
fn parse_layouts(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if let Some(section) = line.strip_prefix('!') {
            inside = section.trim() == "layout";
        } else if inside && let Some((id, name)) = line.trim().split_once(char::is_whitespace) {
            let ok = (1..=16).contains(&id.len())
                && id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if ok && out.len() < MAX_LAYOUTS {
                out.push((id.to_owned(), short(name, 60)));
            }
        }
    }
    out
}

/// The `(id, topic)` pairs a section reads besides the stores its settings name.
type Rows = (Vec<Json>, Vec<String>);

fn entities(node: &Json) -> impl Iterator<Item = (&str, &Json)> {
    node["order"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .filter_map(move |id| node["items"].get(id).map(|item| (id, item)))
}
pub(super) fn healthy(topic: &Json) -> bool {
    topic["health"]["available"] == true
}
pub(super) fn short(text: &str, chars: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let clean = clean.trim();
    if clean.chars().count() <= chars {
        clean.into()
    } else {
        format!("{}…", clean.chars().take(chars).collect::<String>())
    }
}
fn info(id: &str, label: &str, value: &str, description: &str) -> Json {
    json!({"id": id, "kind": "info", "label": label, "value": value, "description": description,
        "enabled": true, "own": true})
}
pub(super) fn opt(arg: String, label: &str, selected: bool, enabled: bool) -> Json {
    json!({"id": arg, "label": label, "selected": selected, "enabled": enabled})
}
pub(super) fn actions(
    id: &str,
    label: &str,
    description: &str,
    options: Vec<Json>,
    enabled: bool,
) -> Json {
    json!({"id": id, "kind": "actions", "label": label, "description": description,
        "options": options, "enabled": enabled, "own": true})
}
/// A drop-down row (`NacreSelect`): `options` are `opt` entries, `text` shows the chosen one.
pub(super) fn select(id: &str, label: &str, options: Vec<Json>, enabled: bool) -> Json {
    let text = options
        .iter()
        .find(|o| o["selected"] == true)
        .map_or(Json::from(""), |o| o["label"].clone());
    json!({"id": id, "kind": "select", "label": label, "description": "", "text": text,
        "options": options, "enabled": enabled, "own": true})
}
pub(super) fn help(id: &str, label: &str) -> Json {
    json!({"id": id, "kind": "help", "label": label})
}
fn requires(id: &str, label: &str) -> Json {
    help(
        id,
        &format!("{label}: {}", tr("bead.settings.requires-contract", &[])),
    )
}
/// A switch whose press is a `do:` op (device power, an app's theme), not a store write (A8).
fn switch(id: &str, label: &str, description: &str, on: bool, arg: &str, enabled: bool) -> Json {
    json!({"id": id, "kind": "toggle", "label": label, "description": description, "checked": on,
        "action": format!("do:{arg}|{}", if on { "off" } else { "on" }), "enabled": enabled, "own": true})
}
/// A part of a device page: a heading with a note. `page_items` gives each part its own card (A7).
pub(super) fn part(id: &str, label: &str, description: &str) -> Json {
    json!({"id": format!("section:{id}"), "kind": "section", "label": label, "description": description})
}
/// A device or network line: `tags` say its state, `buttons` (`opt` entries) act on it.
fn device_row(
    id: String,
    icon: &str,
    title: &str,
    detail: String,
    tags: Vec<String>,
    buttons: Vec<Json>,
) -> Json {
    json!({"id": id, "kind": "device", "own": true, "enabled": true, "icon": icon, "title": title,
        "detail": detail, "tags": tags, "buttons": buttons})
}
/// Forget asks once more in place: the first press arms `armed`, the second one sends `arg`.
fn forget_buttons(armed: &str, arg: String, confirm: &str, state: &State, can: bool) -> Vec<Json> {
    if state.confirm == armed {
        let cancel = opt(
            "do:cancel".into(),
            &tr("bead.common.cancel", &[]),
            false,
            true,
        );
        vec![opt(arg, &tr(confirm, &[]), true, can), cancel]
    } else {
        let forget = tr("bead.settings.forget", &[]);
        vec![opt(format!("do:confirm|{armed}"), &forget, false, can)]
    }
}
/// A PipeWire node name the daemon accepts: `[A-Za-z0-9._:@+-]{1,128}`.
fn node_name(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= NODE_NAME_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:@+-".contains(&b))
}
fn ago(created_ms: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let minutes = now.saturating_sub(created_ms) / 60_000;
    let count = |n: u64| n.to_string();
    match minutes {
        0 => tr("bead.settings.ago-now", &[]),
        1..=59 => tr("bead.settings.ago-minutes", &[("count", &count(minutes))]),
        60..=1439 => tr(
            "bead.settings.ago-hours",
            &[("count", &count(minutes / 60))],
        ),
        _ => tr(
            "bead.settings.ago-days",
            &[("count", &count(minutes / 1440))],
        ),
    }
}

impl Settings {
    fn rev(&self, store: &str) -> u64 {
        self.document(store).0
    }

    // ---- rows ------------------------------------------------------------------------------

    /// The rows of a `customType` section and the topics they read; `None` when Bead has no
    /// builder for it (the page then says so).
    pub(super) fn custom_rows(
        &self,
        section: &Json,
        editable: bool,
        state: &State,
    ) -> Option<Rows> {
        let sid = section["id"].as_str().unwrap_or("");
        let topic = |name: &str| vec![name.to_owned()];
        Some(match sid {
            "wallpaper.scene" => {
                let active = self.topic("wallpaper.active").unwrap_or(Json::Null);
                let current = if active["available"] == true && active["stale"] != true {
                    active.get("current").filter(|current| current.is_object())
                } else {
                    None
                };
                let path = current
                    .and_then(|current| current["motion"]["path"].as_str())
                    .or_else(|| current.and_then(|current| current["path"].as_str()))
                    .unwrap_or("");
                let wallpaper_id = path;
                let poster = state
                    .wallpaper_thumbnail
                    .as_ref()
                    .filter(|(id, _)| id == wallpaper_id)
                    .map(|(_, thumbnail)| format!("wallpaper:current:{thumbnail}"))
                    .unwrap_or_default();
                let name = std::path::Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| short(name, 96))
                    .unwrap_or_default();
                let kind = if current.is_some_and(|current| !current["motion"].is_null()) {
                    self.registry
                        .label("settings.registry.wallpaper.kind.dynamic")
                } else if current.is_some() {
                    self.registry
                        .label("settings.registry.wallpaper.kind.static")
                } else {
                    String::new()
                };
                (
                    vec![
                        json!({"id":"wallpaper-scene", "kind":"wallpaper-scene", "name":name,
                        "scene_kind":kind, "preview":poster,
                        "open_label":self.registry.label("settings.registry.wallpaper.label"),
                        "enabled":self.can("ui.dispatch"), "own":true}),
                    ],
                    topic("wallpaper.active"),
                )
            }
            "date-time-language.clock" => (
                self.time_rows(editable, state),
                vec!["time".into(), "settings.store.desktop".into()],
            ),
            "notifications.history" => (self.history_rows(editable, state), topic("notifications")),
            "windows-workspaces/workflows.workflow" => (
                self.workflow_rows(editable, state),
                vec!["settings.desktop".into(), "settings.store.desktop".into()],
            ),
            "displays.devices" => {
                let mut rows = self.display_rows();
                rows.extend(self.night_rows());
                (rows, vec!["displays".into(), "controls".into()])
            }
            // The microphone is captured for its level only while it is live (N0061).
            "sound.devices" => {
                let mut topics = topic("audio");
                topics.extend(self.live_mic().map(|_| "audio.peak".to_owned()));
                (self.sound_rows(editable), topics)
            }
            "network.devices" => (self.network_rows(editable, state), topic("network")),
            "network/saved.networks" => (self.saved_rows(editable, state), topic("network")),
            // The agent's prompt is followed only while this page pairs a device (N0045).
            "bluetooth.devices" => {
                let mut topics = topic("bluetooth");
                if !state.pairing.is_empty() {
                    topics.push("bluetooth.pairing".into());
                }
                (self.bluetooth_rows(editable, state), topics)
            }
            "system.about" => (self.about_rows(state), vec![]),
            "system.health" => (self.status_rows(state), vec![]),
            "keyboard-mouse.shortcuts" => (self.shortcut_rows(), topic("shortcuts")),
            "addons.optional" => (self.addon_rows(), vec![]),
            "nacre-ai.assistant" => (self.assistant_rows(), vec![]),
            _ => return None,
        })
    }

    /// Rows Bead adds to a registry section that no registry entry describes.
    pub(super) fn extra_rows(
        &self,
        page: &str,
        section: &str,
        editable: bool,
        _state: &State,
    ) -> Vec<(Json, Vec<String>)> {
        let mut out = Vec::new();
        if (page, section) == ("lock-login", "lock-login.widgets")
            && self.can("login.install_theme")
        {
            out.push((
                actions(
                    "login-theme",
                    &tr("bead.settings.login-theme", &[]),
                    &tr("bead.settings.login-theme-description", &[]),
                    vec![opt(
                        "do:install-login".into(),
                        &tr("bead.settings.login-install", &[]),
                        false,
                        editable,
                    )],
                    editable,
                ),
                vec![],
            ));
        }
        out
    }

    /// A registry action: a link to its page, a button, or the "requires" line.
    pub(super) fn action_row(&self, action: &Json, editable: bool, state: &State) -> Option<Json> {
        let registry = &self.registry;
        let id = action["id"].as_str().unwrap_or("");
        let label = registry.text(action, "labelId");
        let description = registry.text(action, "descriptionId");
        if let Some(route) = action["route"].as_str() {
            let page = route.split('#').next().unwrap_or("");
            // A child page already has its link at the top of the page.
            let child = registry
                .page(page)
                .is_some_and(|p| p["parent"] == action["page"]);
            return (!child && registry.page(page).is_some()).then(|| {
                json!({"id": format!("action:{id}"), "kind": "link", "page": page,
                    "label": label, "description": description})
            });
        }
        let mut row = match action["adapter"].as_str().unwrap_or("") {
            "lock-now" => actions(
                id,
                &label,
                &description,
                vec![opt(
                    "do:lock".into(),
                    &label,
                    false,
                    editable && self.can("session.request"),
                )],
                editable,
            ),
            "notifications-history" => {
                self.clear_history_row(&HISTORIES[0], id, &label, &description, state, editable)
            }
            "clipboard-history" => {
                self.clear_history_row(&HISTORIES[1], id, &label, &description, state, editable)
            }
            "launcher-history" => {
                self.clear_history_row(&HISTORIES[2], id, &label, &description, state, editable)
            }
            // One notice with the way out, where three dimmed rows were.
            "power-fix" => {
                let can = self.can("tools.launch");
                let fix = opt(
                    "do:open|power-service".into(),
                    &tr("bead.settings.set-up", &[]),
                    false,
                    can,
                );
                actions(id, &label, &description, vec![fix], can)
            }
            "setup" => self.launch_row(id, &label, &description, "setup"),
            "brain" => self.launch_row(id, &label, &description, "brain"),
            "welcome" => self.launch_row(id, &label, &description, "welcome"),
            "control-tiles" => self.launch_row(id, &label, &description, "control-tiles"),
            "colors-studio" => self.launch_row(id, &label, &description, "colors"),
            "aur-review-policy" => self.aur_row(id, &label),
            // Bead has no updates view (B0068): the route is refused, so there is no button.
            "updates" => return None,
            // Bead previews its own lock; the idle policy and the font list have no Bead page.
            "lock-preview" | "idle-policy" | "fonts" => return None,
            _ => requires(id, &label),
        };
        row["id"] = json!(id);
        Some(row)
    }

    /// A row that opens one of the closed set of `launch` targets (D12: a titled link); the
    /// daemon method must be advertised, else the row is dim.
    fn launch_row(&self, id: &str, label: &str, description: &str, key: &str) -> Json {
        let method = launch(key).map_or("", |(method, ..)| method);
        // A tool outside the shell is marked as leaving it.
        let mark = if method == "tools.launch" {
            "open_in_new"
        } else {
            "chevron_right"
        };
        json!({"id": id, "kind": "link", "label": label, "description": description, "chevron": mark,
            "action": format!("do:open|{key}"), "enabled": self.can(method), "own": true})
    }
    /// The AUR review policy: the daemon's provenance when `system.status` has it, and the
    /// button that opens the policy view.
    fn aur_row(&self, id: &str, label: &str) -> Json {
        let policy = self
            .state
            .borrow()
            .status
            .as_ref()
            .map(|s| s["aur_review"].clone())
            .filter(Json::is_object)
            .map(|p| {
                format!(
                    "{} · {} · {}",
                    short(p["mode"].as_str().unwrap_or(""), 32),
                    short(p["source"].as_str().unwrap_or(""), 64),
                    short(p["profile"].as_str().unwrap_or(""), 64)
                )
            })
            .unwrap_or_default();
        self.launch_row(id, label, &policy, "aur-review-policy")
    }

    fn clear_history_row(
        &self,
        history: &History,
        id: &str,
        label: &str,
        description: &str,
        state: &State,
        editable: bool,
    ) -> Json {
        let can = editable && self.can(history.method);
        if state.confirm == history.op {
            return actions(
                id,
                label,
                description,
                vec![
                    opt(
                        format!("do:{}", history.op),
                        &tr(history.confirm, &[]),
                        true,
                        can,
                    ),
                    opt(
                        "do:cancel".into(),
                        &tr("bead.common.cancel", &[]),
                        false,
                        true,
                    ),
                ],
                can,
            );
        }
        actions(
            id,
            label,
            description,
            vec![opt(
                format!("do:confirm|{}", history.op),
                &tr("bead.settings.history-clear", &[]),
                false,
                can,
            )],
            can,
        )
    }

    fn time_rows(&self, editable: bool, state: &State) -> Vec<Json> {
        let Some(time) = self.topic("time").filter(healthy) else {
            return vec![help("time", &tr("bead.settings.time-unavailable", &[]))];
        };
        let zone = time["timezone"].as_str().unwrap_or("");
        let mut rows = vec![info(
            "time.zone",
            &tr("bead.settings.time-zone", &[]),
            zone,
            "",
        )];
        let ntp = &time["ntp"];
        let can_ntp = editable && ntp["supported"] == true && self.can("time.set_ntp");
        rows.push(switch(
            "time.ntp",
            &tr("bead.settings.ntp", &[]),
            &tr(
                if ntp["supported"] == true {
                    "bead.settings.ntp-description"
                } else {
                    "bead.settings.ntp-unsupported"
                },
                &[],
            ),
            ntp["enabled"] == true,
            "ntp",
            can_ntp,
        ));
        let (_, store, _) = self.document("desktop");
        let clock = store["clockFormat"]
            .as_str()
            .filter(|c| CLOCKS.contains(c))
            .unwrap_or("24-hour");
        rows.push(actions(
            "time.clock",
            &tr("bead.settings.clock-format", &[]),
            "",
            CLOCKS
                .iter()
                .map(|c| {
                    let label = tr(
                        if *c == "12-hour" {
                            "bead.settings.clock-12"
                        } else {
                            "bead.settings.clock-24"
                        },
                        &[],
                    );
                    opt(format!("do:clock|{c}"), &label, clock == *c, editable)
                })
                .collect(),
            editable,
        ));
        // The zone picker: the daemon's list, filtered by what is typed.
        let tokens: Vec<String> = state
            .pick
            .split_whitespace()
            .map(|t| t.to_lowercase().replace('_', " "))
            .collect();
        let matching: Vec<&String> = state
            .zones
            .iter()
            .filter(|z| {
                let hay = z.to_lowercase().replace('_', " ");
                tokens.iter().all(|t| hay.contains(t))
            })
            .collect();
        let picked = if state.picked.is_empty() {
            zone
        } else {
            &state.picked
        };
        let shown: Vec<Json> = matching
            .iter()
            .take(ZONE_ROWS)
            .map(|z| {
                json!({"id": format!("do:zone-pick|{z}"), "label": z.replace('_', " "),
                    "selected": z.as_str() == picked})
            })
            .collect();
        let empty = if state.zones.is_empty() {
            tr(
                if self.can("time.zones") {
                    "bead.settings.zone-loading"
                } else {
                    "bead.settings.time-unavailable"
                },
                &[],
            )
        } else {
            tr("bead.settings.zone-none", &[])
        };
        let more = matching.len().saturating_sub(ZONE_ROWS);
        rows.push(json!({"id": "time.picker", "kind": "picker", "enabled": editable, "own": true,
            "label": tr("bead.settings.zone-pick", &[]),
            "placeholder": tr("bead.settings.zone-filter", &[]),
            "items": shown, "empty": empty,
            "more": if more > 0 { tr("bead.settings.zone-more", &[("count", &more.to_string())]) } else { String::new() }}));
        let can_set = editable
            && !state.picked.is_empty()
            && state.picked != zone
            && state.zones.contains(&state.picked)
            && self.can("time.set_timezone");
        rows.push(actions(
            "time.set",
            "",
            "",
            vec![opt(
                "do:zone-set".into(),
                &tr("bead.settings.zone-set", &[]),
                false,
                can_set,
            )],
            can_set,
        ));
        rows.push(help("time.auth", &tr("bead.settings.zone-auth", &[])));
        rows
    }

    fn history_rows(&self, editable: bool, state: &State) -> Vec<Json> {
        let Some(topic) = self.topic("notifications").filter(healthy) else {
            return vec![help("history", &tr("bead.settings.unavailable-now", &[]))];
        };
        let count = topic["history_count"].as_u64().unwrap_or_else(|| {
            topic["history"]["order"]
                .as_array()
                .map_or(0, |o| o.len() as u64)
        });
        let mut clear = self.clear_history_row(
            &HISTORIES[0],
            "history.clear",
            &tr("bead.settings.history-clear", &[]),
            "",
            state,
            editable,
        );
        // The count is the row's label; the button sits where a value would.
        clear["label"] = json!(tr(
            "bead.settings.history-count",
            &[("count", &count.to_string())]
        ));
        if count == 0 {
            clear["enabled"] = json!(false);
            clear["options"][0]["enabled"] = json!(false);
        }
        let mut rows = vec![clear];
        let mut shown = 0;
        for (id, notice) in entities(&topic["history"]).take(HISTORY_ROWS) {
            shown += 1;
            let summary = notice["summary"].as_str().unwrap_or("");
            let body = notice["body"].as_str().unwrap_or("");
            let app = notice["app_name"].as_str().unwrap_or("");
            let detail = if body.is_empty() {
                short(app, 40)
            } else {
                format!("{} · {}", short(app, 24), short(body, 80))
            };
            rows.push(info(
                &format!("history:{id}"),
                &short(summary, 60),
                &notice["created_ms"].as_u64().map(ago).unwrap_or_default(),
                &detail,
            ));
        }
        if shown == 0 {
            rows.push(help(
                "history.empty",
                &tr("bead.settings.history-empty", &[]),
            ));
        } else if topic["history_more"] == true || count > shown {
            rows.push(help("history.more", &tr("bead.settings.history-more", &[])));
        }
        rows
    }

    fn preset(&self) -> String {
        self.topic("settings.desktop")
            .and_then(|t| t["data"]["preset"].as_str().map(String::from))
            .filter(|p| PRESETS.iter().any(|(name, _)| name == p))
            .unwrap_or_else(|| "normal".into())
    }
    fn workflow_rows(&self, editable: bool, state: &State) -> Vec<Json> {
        let can = editable && self.can("settings.desktop");
        let preset = self.preset();
        let mut rows = vec![actions(
            "workflow.presets",
            &tr("bead.settings.presets", &[]),
            "",
            PRESETS
                .iter()
                .map(|(name, text)| {
                    opt(
                        format!("do:preset|{name}"),
                        &tr(text, &[]),
                        *name == preset,
                        can,
                    )
                })
                .collect(),
            can,
        )];
        rows.push(actions(
            "workflow.roles",
            &tr("bead.settings.workflow-setup", &[]),
            &tr("bead.settings.workflow-description", &[]),
            ROLES
                .iter()
                .map(|r| {
                    opt(
                        format!("do:role|{r}"),
                        r,
                        state.roles.iter().any(|x| x == r),
                        can,
                    )
                })
                .collect(),
            can,
        ));
        rows.push(actions(
            "workflow.save",
            "",
            "",
            vec![opt(
                "do:save-workflow".into(),
                &tr("bead.settings.workflow-save", &[]),
                false,
                can,
            )],
            can,
        ));
        if let Some(message) = self
            .topic("settings.desktop")
            .and_then(|t| t["message"].as_str().map(|m| short(m, 160)))
            .filter(|m| !m.is_empty())
        {
            rows.push(help("workflow.message", &message));
        }
        rows
    }

    /// A card per add-on that is not installed, with the way to install it (`nacre setup` in a
    /// terminal). An installed add-on has its own registry section.
    fn addon_rows(&self) -> Vec<Json> {
        let flags = self.caps.borrow().clone();
        let missing = |flag: &str| {
            flags
                .as_ref()
                .is_some_and(|f| f.get(flag).and_then(Json::as_bool) != Some(true))
        };
        let can = self.can("tools.launch");
        let mut rows = Vec::new();
        for (flag, page) in [("ai", "nacre-ai"), ("brain", "brain")] {
            if missing(flag) {
                let text = |what: &str| {
                    self.registry
                        .label(&format!("settings.registry.{page}.{what}"))
                };
                rows.push(part(
                    &format!("addon.{flag}"),
                    &text("label"),
                    &text("description"),
                ));
                let install = opt(
                    "do:open|setup".into(),
                    &tr("bead.settings.addon-install", &[]),
                    false,
                    can,
                );
                rows.push(actions(
                    &format!("addon.{flag}"),
                    &tr("bead.settings.addon-missing", &[]),
                    "",
                    vec![install],
                    can,
                ));
            }
        }
        rows
    }
    fn assistant_rows(&self) -> Vec<Json> {
        let sidebar = self
            .registry
            .page("panels/ai-sidebar")
            .map(|p| self.registry.text(p, "descriptionId"))
            .unwrap_or_default();
        vec![
            json!({"id": "ai.sidebar", "kind": "link", "page": "panels/ai-sidebar",
                "label": tr("bead.settings.ai-sidebar", &[]), "description": sidebar}),
            self.launch_row(
                "ai.open",
                &tr("bead.settings.ai-open", &[]),
                &tr("bead.settings.ai-open-detail", &[]),
                "sidebar",
            ),
            self.launch_row(
                "ai.accounts",
                &tr("bead.settings.ai-accounts", &[]),
                &tr("bead.settings.ai-accounts-detail", &[]),
                "ai-workspace",
            ),
        ]
    }

    /// The default microphone while it is ready and not muted: only then is its level captured.
    fn live_mic(&self) -> Option<String> {
        let audio = self.topic("audio").filter(healthy)?;
        let id = audio["default_input"].as_str()?;
        let node = &audio["nodes"]["items"][id];
        (node["ready"] == true && node["muted"] != true).then(|| id.to_owned())
    }
    fn sound_rows(&self, editable: bool) -> Vec<Json> {
        let Some(audio) = self.topic("audio").filter(healthy) else {
            return vec![help("sound", &tr("bead.settings.unavailable-now", &[]))];
        };
        let mic = self.live_mic();
        let peak = self
            .topic("audio.peak")
            .filter(healthy)
            .and_then(|peak| peak["level"].as_f64());
        let mut rows = Vec::new();
        let groups = [
            (
                "output",
                "bead.settings.sound-output",
                "bead.settings.sound-none-devices",
            ),
            (
                "input",
                "bead.settings.sound-input",
                "bead.settings.sound-none-devices",
            ),
            (
                "stream",
                "bead.settings.sound-streams",
                "bead.settings.sound-none-streams",
            ),
        ];
        for (kind, title, none) in groups {
            rows.push(part(&format!("sound:{kind}"), &tr(title, &[]), ""));
            let mut any = false;
            for (id, node) in entities(&audio["nodes"]) {
                let node_kind = node["kind"].as_str().unwrap_or("");
                let stream = matches!(node_kind, "playback" | "capture");
                if (kind == "stream") != stream || (!stream && node_kind != kind) {
                    continue;
                }
                any = true;
                let mut row = self.node_row(&audio, id, node, stream, editable);
                // A measured level or none: the meter is never drawn from the volume.
                if let (true, Some(level)) = (mic.as_deref() == Some(id), peak) {
                    row["meter"] = json!(level.clamp(0., 1.));
                }
                rows.push(row);
            }
            if !any {
                rows.push(help(&format!("sound:{kind}:none"), &tr(none, &[])));
            }
        }
        rows.push(part("sound:more", "", ""));
        rows.push(self.launch_row(
            "sound.routing",
            &tr("bead.settings.sound-routing", &[]),
            "",
            "audio-manager",
        ));
        rows
    }
    fn node_row(&self, audio: &Json, id: &str, node: &Json, stream: bool, editable: bool) -> Json {
        let ready = node["ready"] == true;
        let muted = node["readback"]["muted"]
            .as_bool()
            .unwrap_or(node["muted"] == true);
        let linear = node["readback"]["linear_volume"]
            .as_f64()
            .unwrap_or_else(|| node["volume"].as_f64().unwrap_or(0.));
        // The slider is perceptual: the cube root of the linear level.
        let percent = (linear.max(0.).cbrt() * 100.).round().clamp(0., 100.);
        let default = audio["default_output"] == id || audio["default_input"] == id;
        let writable = editable && ready && node_name(id);
        let mute = json!({"id": format!("do:mute|{id}"), "icon": if muted { "volume_off" } else { "volume_up" },
            "label": tr(if muted { "bead.settings.sound-unmute" } else { "bead.settings.sound-mute" }, &[]),
            "selected": muted, "enabled": writable && self.can("audio.set_mute")});
        let mut row = json!({"id": format!("node:{id}"), "kind": "device", "own": true, "enabled": writable,
            "title": node["name"].as_str().map(|n| short(n, 60)).unwrap_or_default(),
            "detail": "", "buttons": [mute],
            "slider": {"value": percent, "min": 0, "max": 100, "step": 5,
                "label": tr("bead.settings.sound-volume", &[]), "prefix": format!("do:vol|{id}|"),
                "text": if ready { format!("{percent}%") } else { "—".into() },
                "enabled": writable && self.can("audio.set_volume")}});
        if !stream {
            // The default device carries the radio mark; another device's mark makes it the default.
            row["mark"] = json!({"on": default, "id": format!("do:default|{id}"),
                "label": tr("bead.settings.sound-default", &[]),
                "enabled": editable && ready && !default && self.can("audio.set_default")});
        }
        row
    }

    fn network_rows(&self, editable: bool, state: &State) -> Vec<Json> {
        let Some(net) = self.topic("network").filter(healthy) else {
            return vec![help("network", &tr("bead.settings.unavailable-now", &[]))];
        };
        let wifi = net["wireless_enabled"] == true;
        let mut rows = vec![switch(
            "network.wifi",
            &tr("bead.settings.wifi", &[]),
            "",
            wifi,
            "wifi",
            editable && self.can("network.set_wifi"),
        )];
        if wifi {
            self.wifi_rows(&net, editable, state, &mut rows);
        } else {
            rows.push(help("network.off", &tr("bead.settings.network-off", &[])));
        }
        // D7: wired devices and VPN profiles, when the system has any.
        let tags = |on: bool| Vec::from_iter(on.then(|| tr("bead.settings.connected", &[])));
        let ethernet = tr("bead.settings.network-ethernet", &[]);
        let name = |item: &Json| short(item["name"].as_str().unwrap_or(""), 40);
        let mut wired: Vec<Json> = entities(&net["devices"])
            .filter(|(_, device)| device["kind"] == "ethernet")
            .map(|(id, device)| {
                let on = tags(device["connected"] == true);
                device_row(
                    format!("wired:{id}"),
                    "lan",
                    &ethernet,
                    name(device),
                    on,
                    vec![],
                )
            })
            .collect();
        wired.extend(
            entities(&net["connections"])
                .filter(|(_, c)| matches!(c["kind"].as_str(), Some("vpn" | "wireguard")))
                .map(|(id, c)| {
                    let on = tags(c["active"] == true);
                    device_row(
                        format!("vpn:{id}"),
                        "vpn_key",
                        &name(c),
                        String::new(),
                        on,
                        vec![],
                    )
                }),
        );
        if !wired.is_empty() {
            rows.push(part(
                "network:wired",
                &tr("bead.settings.network-wired", &[]),
                "",
            ));
            rows.extend(wired);
        }
        rows.push(part("network:more", "", ""));
        if let Some(saved) = self.registry.page("network/saved") {
            rows.push(
                json!({"id": "network.saved", "kind": "link", "page": "network/saved",
                "label": self.registry.text(saved, "labelId"),
                "description": self.registry.text(saved, "descriptionId")}),
            );
        }
        rows.push(self.launch_row(
            "network.editor",
            &tr("bead.settings.network-editor", &[]),
            "",
            "connection-editor",
        ));
        rows
    }
    /// The connected network under the switch, then the others as their own card. One row per
    /// network; a join in flight or refused shows on its row (A10).
    fn wifi_rows(&self, net: &Json, editable: bool, state: &State, rows: &mut Vec<Json>) {
        let can_join = editable && self.can("network.connect");
        // The daemon's topic error for a refused password (N0016).
        let refused =
            net["health"]["error"]["message"] == "Network authentication required or cancelled";
        let network = |ap: &Json| {
            (
                ap["name"].as_str().unwrap_or("").to_owned(),
                ap["secured"] == true,
            )
        };
        let password = |label: String, join: &str| {
            json!({"id": "network.password", "kind": "secret", "own": true, "enabled": can_join,
                "label": label, "join": join, "cancel": "do:cancel",
                "join_label": tr("bead.settings.join", &[]),
                "cancel_label": tr("bead.common.cancel", &[])})
        };
        let connected: Vec<_> = entities(&net["access_points"])
            .filter(|(_, ap)| ap["active"] == true)
            .map(|(_, ap)| network(ap))
            .collect();
        let mut listed = Vec::new();
        let mut others = Vec::new();
        let mut asking = false;
        for (id, ap) in entities(&net["access_points"]) {
            let active = ap["active"] == true;
            let name = ap["name"].as_str().unwrap_or("");
            // One row per network: NetworkManager lists every radio of it (2.4 and 5 GHz, mesh
            // nodes); the connected one, else the first, stands for it. A network that hides its
            // name cannot be joined from its access point.
            if name.is_empty()
                || (!active && (connected.contains(&network(ap)) || listed.contains(&network(ap))))
            {
                continue;
            }
            listed.push(network(ap));
            let joined = state.joined.as_ref().filter(|(ap, _)| ap == id && !active);
            let waiting =
                !refused && joined.is_some_and(|(_, until)| std::time::Instant::now() < *until);
            let secured = ap["secured"] == true;
            let retry = refused && joined.is_some() && secured;
            // A join whose call already failed says why; it does not also read as connecting.
            let busy = waiting && state.failed != format!("ap:{id}");
            let mut detail = Vec::new();
            if busy {
                detail.push(tr("bead.panel.network-connecting", &[]));
            }
            if secured {
                detail.push(tr("bead.settings.secured", &[]));
            }
            match ap["frequency_mhz"].as_u64() {
                Some(0..3000) => detail.push("2.4 GHz".into()),
                Some(3000..5900) => detail.push("5 GHz".into()),
                Some(_) => detail.push("6 GHz".into()),
                None => {}
            }
            let icon = match ap["strength"].as_u64().unwrap_or(0) {
                0..34 => "wifi_1_bar",
                34..67 => "wifi_2_bar",
                _ => "wifi",
            };
            let (tags, buttons) = if active {
                (vec![tr("bead.settings.connected", &[])], vec![])
            } else {
                let saved = ap["connection"].is_string();
                let connect = opt(
                    format!("do:net-connect|{id}"),
                    &tr("bead.settings.connect", &[]),
                    false,
                    can_join && !waiting,
                );
                (
                    Vec::from_iter(saved.then(|| tr("bead.settings.network-saved-tag", &[]))),
                    vec![connect],
                )
            };
            let mut row = device_row(
                format!("ap:{id}"),
                icon,
                &short(name, 40),
                detail.join(" · "),
                tags,
                buttons,
            );
            row["enabled"] = can_join.into();
            row["lock"] = secured.into();
            row["busy"] = busy.into();
            if retry {
                row["error"] = tr("bead.panel.network-wrong-password", &[]).into();
            }
            let list = if active { &mut *rows } else { &mut others };
            list.push(row);
            if state.joining == id || retry {
                asking = true;
                let label = tr(
                    "bead.settings.network-password",
                    &[("name", &short(name, 28))],
                );
                list.push(password(label, "do:net-join"));
            }
        }
        rows.push(part(
            "network:available",
            &tr("bead.settings.network-available", &[]),
            "",
        ));
        if listed.is_empty() {
            rows.push(help("network.none", &tr("bead.settings.network-none", &[])));
        }
        rows.extend(others);
        // A network that hides its name is joined by typing it. The link stays above its form:
        // the pressed row keeps the focus, so the name field can take it.
        rows.push(
            json!({"id": "network.hidden", "kind": "link", "own": true, "enabled": can_join,
            "label": tr("bead.settings.network-hidden", &[]), "description": "",
            "action": "do:net-hidden"}),
        );
        if state.hidden && !asking {
            rows.push(
                json!({"id": "network.hidden.name", "kind": "field", "own": true,
                "enabled": can_join, "label": tr("bead.settings.network-hidden-name", &[])}),
            );
            rows.push(password(
                tr("bead.settings.network-hidden-password", &[]),
                "do:net-join-hidden",
            ));
        }
    }
    /// The Saved networks sub-page: what each profile does on its own, and a Forget that asks twice.
    fn saved_rows(&self, editable: bool, state: &State) -> Vec<Json> {
        let Some(net) = self.topic("network").filter(healthy) else {
            return vec![help("network", &tr("bead.settings.unavailable-now", &[]))];
        };
        let can_forget = editable && self.can("network.forget");
        let mut rows: Vec<Json> = entities(&net["connections"])
            .filter(|(_, c)| c["ssid"].is_string())
            .map(|(id, c)| {
                let mut tags = Vec::new();
                if c["active"] == true {
                    tags.push(tr("bead.settings.connected", &[]));
                }
                if c["autoconnect"] == true {
                    tags.push(tr("bead.settings.network-auto", &[]));
                }
                let buttons = forget_buttons(
                    &format!("forget:{id}"),
                    format!("do:net-forget|{id}"),
                    "bead.settings.forget-confirm",
                    state,
                    can_forget,
                );
                let title = short(c["ssid"].as_str().unwrap_or(""), 40);
                let mut row = device_row(
                    format!("saved:{id}"),
                    "wifi",
                    &title,
                    String::new(),
                    tags,
                    buttons,
                );
                row["enabled"] = can_forget.into();
                row
            })
            .collect();
        if rows.is_empty() {
            rows.push(help(
                "network.saved.none",
                &tr("bead.settings.network-saved-none", &[]),
            ));
        }
        rows
    }

    fn bluetooth_rows(&self, editable: bool, state: &State) -> Vec<Json> {
        let Some(bt) = self.topic("bluetooth").filter(healthy) else {
            return vec![help("bluetooth", &tr("bead.settings.unavailable-now", &[]))];
        };
        let can_power = editable && self.can("bluetooth.set_power");
        let can_scan = editable && self.can("bluetooth.set_discovery");
        let can_pair = [
            "bluetooth.pair",
            "bluetooth.pair.respond",
            "bluetooth.pair.cancel",
        ]
        .iter()
        .all(|method| self.can(method));
        let can_forget = self.can("bluetooth.forget");
        let single = bt["adapters"]["order"].as_array().map_or(0, Vec::len) == 1;
        let mut rows = Vec::new();
        let mut nearby = Vec::new();
        for (id, adapter) in entities(&bt["adapters"]) {
            let on = adapter["powered"] == true;
            let name = short(adapter["name"].as_str().unwrap_or(id), 40);
            // One adapter is "Bluetooth"; several go by their names.
            let title = tr("bead.settings.bluetooth", &[]);
            let (label, detail) = if single {
                (title.as_str(), name.as_str())
            } else {
                (name.as_str(), "")
            };
            rows.push(switch(
                &format!("bt:{id}"),
                label,
                detail,
                on,
                &format!("bt-power|{id}"),
                can_power,
            ));
            if on {
                let scanning = adapter["discovering"] == true;
                let (hint, verb, text) = if scanning {
                    ("bead.settings.bt-scanning", "off", "bead.settings.bt-stop")
                } else {
                    (
                        "bead.settings.bt-nearby-hint",
                        "on",
                        "bead.settings.bt-scan",
                    )
                };
                let scan = opt(
                    format!("do:bt-scan|{id}|{verb}"),
                    &tr(text, &[]),
                    scanning,
                    can_scan,
                );
                nearby.push(actions(
                    &format!("bt-scan:{id}"),
                    &tr(hint, &[]),
                    "",
                    vec![scan],
                    can_scan,
                ));
            }
        }
        if nearby.is_empty() {
            rows.push(help("bluetooth.off", &tr("bead.settings.bt-off", &[])));
            return rows;
        }
        let mut mine = Vec::new();
        for (id, device) in entities(&bt["devices"]) {
            let connected = device["connected"] == true;
            let pairing = state.pairing == id;
            let linking = state.bt_links.iter().any(|(link, _)| link == id);
            let idle = editable && device["pairing"] != true && !pairing && !linking;
            let title = short(device["name"].as_str().unwrap_or(id), 48);
            let row = format!("btdev:{id}");
            if device["paired"] != true {
                let pair = opt(
                    format!("do:bt-pair|{id}"),
                    &tr("bead.settings.bt-pair", &[]),
                    false,
                    idle && can_pair,
                );
                let mut row =
                    device_row(row, "bluetooth", &title, String::new(), vec![], vec![pair]);
                row["busy"] = (!idle && editable).into();
                nearby.push(row);
                if pairing {
                    nearby.push(self.pairing_row(id));
                }
                continue;
            }
            let detail = device["battery"]
                .as_u64()
                .map_or_else(String::new, |battery| {
                    tr(
                        "bead.settings.bt-battery",
                        &[("percent", &battery.to_string())],
                    )
                });
            let tags = Vec::from_iter(connected.then(|| tr("bead.settings.connected", &[])));
            let armed = format!("bt-forget:{id}");
            // Connect is the main action; an armed Forget takes its place until answered.
            let buttons = if state.confirm == armed {
                forget_buttons(
                    &armed,
                    format!("do:bt-forget|{id}"),
                    "bead.settings.bt-forget-confirm",
                    state,
                    idle && can_forget,
                )
            } else if connected {
                let label = tr("bead.settings.disconnect", &[]);
                let can = idle && self.can("bluetooth.disconnect");
                vec![opt(format!("do:bt-disconnect|{id}"), &label, false, can)]
            } else {
                let label = tr("bead.settings.connect", &[]);
                let can = idle && self.can("bluetooth.connect");
                vec![opt(format!("do:bt-connect|{id}"), &label, false, can)]
            };
            let trusted = device["trusted"] == true;
            let trust = if trusted {
                "bead.settings.untrust"
            } else {
                "bead.settings.trust"
            };
            let mut row = device_row(row, "bluetooth", &title, detail, tags, buttons);
            row["enabled"] = idle.into();
            row["busy"] = linking.into();
            // Trust and Forget are rare: they sit behind the row's overflow button.
            row["more"] = json!([
                opt(
                    format!("do:bt-trust|{id}|{}", if trusted { "off" } else { "on" }),
                    &tr(trust, &[]),
                    false,
                    idle && self.can("bluetooth.set_trusted"),
                ),
                opt(
                    format!("do:confirm|{armed}"),
                    &tr("bead.settings.forget", &[]),
                    false,
                    idle && can_forget,
                ),
            ]);
            mine.push(row);
        }
        rows.push(part(
            "bluetooth:mine",
            &tr("bead.settings.bt-mine", &[]),
            "",
        ));
        if mine.is_empty() {
            mine.push(help("bluetooth.none", &tr("bead.settings.bt-none", &[])));
        }
        rows.extend(mine);
        rows.push(part(
            "bluetooth:nearby",
            &tr("bead.settings.bt-nearby", &[]),
            "",
        ));
        rows.extend(nearby);
        rows
    }
    /// What the daemon's pairing agent waits for (N0045), under the device being paired.
    fn pairing_row(&self, id: &str) -> Json {
        let prompt = self
            .topic("bluetooth.pairing")
            .filter(healthy)
            .map(|topic| topic["prompt"].clone())
            .filter(|prompt| prompt["device"] == id)
            .unwrap_or_default();
        let code = [("code", prompt["code"].as_str().unwrap_or(""))];
        let cancel = tr("bead.common.cancel", &[]);
        let pair = tr("bead.settings.bt-pair", &[]);
        let ask = |text: String, answer: bool| {
            let mut options = vec![opt("do:bt-pair-cancel".into(), &cancel, false, true)];
            if answer {
                options.insert(0, opt("do:bt-pair-answer".into(), &pair, true, true));
            }
            actions("bluetooth.prompt", &text, "", options, true)
        };
        match prompt["kind"].as_str() {
            Some(kind @ ("pin" | "passkey")) => {
                let label = if kind == "pin" {
                    "bead.panel.bluetooth-pair-enter-pin"
                } else {
                    "bead.panel.bluetooth-pair-enter-passkey"
                };
                json!({"id": "bluetooth.prompt", "kind": "secret", "own": true, "enabled": true,
                    "label": tr(label, &[]), "join": "do:bt-pair-answer",
                    "cancel": "do:bt-pair-cancel", "join_label": pair, "cancel_label": cancel})
            }
            Some("confirm") => ask(tr("bead.panel.bluetooth-pair-confirm-code", &code), true),
            Some("authorize") => ask(tr("bead.panel.bluetooth-pair-authorize", &[]), true),
            Some("display") => ask(tr("bead.panel.bluetooth-pair-display", &code), false),
            _ => ask(tr("bead.panel.bluetooth-pair-waiting", &[]), false),
        }
    }
    /// Answer the pairing prompt (`bluetooth.pair.respond`) or give the pairing up (`.cancel`).
    /// A typed PIN or passkey goes into this one call and is not kept.
    pub(super) fn pair_answer(&self, accept: bool) -> BTreeMap<String, Value> {
        let (device, secret) = {
            let mut state = self.state.borrow_mut();
            (state.pairing.clone(), std::mem::take(&mut state.secret))
        };
        let changes = BTreeMap::from([
            ("settings.secret".into(), Value::Text(String::new())),
            ("settings.reveal".into(), Value::Bool(false)),
        ]);
        if device.is_empty() {
            return changes;
        }
        let mut params = json!({"device": device});
        if accept {
            params["accept"] = true.into();
            let kind = self
                .topic("bluetooth.pairing")
                .map(|topic| topic["prompt"]["kind"].clone())
                .unwrap_or_default();
            match kind.as_str() {
                Some("pin") if !nacre_protocol::core_services::pairing_text_valid(&secret) => {
                    self.say("bead.panel.bluetooth-pair-pin-invalid");
                    return changes;
                }
                Some("pin") => params["pin"] = secret.into(),
                Some("passkey") => match secret.parse::<u32>() {
                    Ok(passkey) if passkey <= 999_999 => params["passkey"] = passkey.into(),
                    _ => {
                        self.say("bead.panel.bluetooth-pair-passkey-invalid");
                        return changes;
                    }
                },
                _ => {}
            }
        }
        let method = if accept {
            "bluetooth.pair.respond"
        } else {
            "bluetooth.pair.cancel"
        };
        let reply = self.begin_read(method, params);
        let mut state = self.state.borrow_mut();
        state.pair_reply = reply;
        if !accept {
            // Back to the list at once; the waiting `bluetooth.pair` ends on its own, unreported.
            state.pair_cancelled = true;
            state.pairing.clear();
        }
        changes
    }

    // ---- N0051 pages: shortcuts, status, input store ------------------------------------------

    /// `software-input` settings with an adapter in the registry that `settings.set` now writes.
    pub(super) fn input_adapter(setting: &Json) -> bool {
        setting["store"]["id"] == "software-input"
            && matches!(
                setting["adapter"].as_str(),
                Some("keyboard-layout" | "touchpad-enabled")
            )
    }

    fn shortcut_rows(&self) -> Vec<Json> {
        let Some(topic) = self.topic("shortcuts").filter(healthy) else {
            return vec![help("shortcuts", &tr("bead.settings.shortcuts-none", &[]))];
        };
        let mut rows: Vec<Json> = entities(&topic["items"])
            .take(SHORTCUT_ROWS)
            .map(|(id, item)| {
                let key = short(
                    &crate::i18n::key_label(item["key"].as_str().unwrap_or("")),
                    64,
                );
                let description = short(item["description"].as_str().unwrap_or(""), 120);
                let label = if description.is_empty() {
                    key.clone()
                } else {
                    description
                };
                info(&format!("key:{id}"), &label, &key, "")
            })
            .collect();
        let total = topic["items"]["order"].as_array().map_or(0, Vec::len);
        if rows.is_empty() {
            rows.push(help("shortcuts", &tr("bead.settings.shortcuts-none", &[])));
        } else if total > rows.len() {
            rows.push(help(
                "shortcuts.more",
                &tr("bead.settings.shortcuts-more", &[]),
            ));
        }
        rows
    }

    /// About: the installed release and the way to update it (`system.status`, read when the
    /// page opens). The Welcome link follows from the registry.
    fn about_rows(&self, state: &State) -> Vec<Json> {
        let status = state.status.as_ref();
        let release = status
            .and_then(|s| s["release"].as_str())
            .map(|r| short(&r.chars().take(12).collect::<String>(), 12))
            .unwrap_or_else(|| tr("bead.settings.status-unknown", &[]));
        let checked = status
            .and_then(|s| s["updates_age_seconds"].as_u64())
            .map(|age| {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                let when = ago(now.saturating_sub(age.saturating_mul(1000)));
                tr("bead.settings.status-updates", &[("when", &when)])
            })
            .unwrap_or_default();
        vec![
            info(
                "status.release",
                &tr("bead.settings.status-release", &[]),
                &release,
                "",
            ),
            self.launch_row(
                "system.update",
                &tr("bead.settings.update", &[]),
                &checked,
                "updates",
            ),
        ]
    }
    /// Desktop health as one line that says how many things need a look; it opens to the
    /// read-only details.
    fn status_rows(&self, state: &State) -> Vec<Json> {
        let Some(status) = &state.status else {
            let text = if self.can("system.status") {
                "bead.settings.status-loading"
            } else {
                "bead.settings.status-unavailable"
            };
            return vec![help("system.health", &tr(text, &[]))];
        };
        let text = |v: &Json, max| short(v.as_str().unwrap_or(""), max);
        let line = |id: &str, label: &str, value: String, detail: &str| {
            info(&format!("status.{id}"), &tr(label, &[]), &value, detail)
        };
        let failed: Vec<String> = status["failed_services"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
            .map(|unit| short(unit.trim_end_matches(".service"), 48))
            .collect();
        let errors = text(&status["config_errors"], 200);
        let issues = failed.len() + usize::from(!errors.is_empty());
        let summary = if issues == 0 {
            tr("bead.settings.health-ok", &[])
        } else {
            tr(
                "bead.settings.health-issues",
                &[("count", &issues.to_string())],
            )
        };
        let mut rows = vec![json!({"id": "system.health", "kind": "link", "own": true,
            "label": summary, "description": failed.join(", "), "action": "do:expand",
            "chevron": if state.expanded { "expand_less" } else { "expand_more" }})];
        if !state.expanded {
            return rows;
        }
        if let Some(services) = status["services"].as_object() {
            let mut names: Vec<&String> = services.keys().collect();
            names.sort();
            for name in names.into_iter().take(SERVICE_ROWS) {
                let unit = short(name.trim_end_matches(".service"), 48);
                rows.push(info(
                    &format!("status.service:{unit}"),
                    &unit,
                    &text(&services[name], 32),
                    "",
                ));
            }
        }
        rows.push(line(
            "config",
            "bead.settings.status-config",
            if errors.is_empty() {
                tr("bead.settings.status-config-ok", &[])
            } else {
                errors
            },
            "",
        ));
        let drift: Vec<&str> = status["drift"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
            .collect();
        rows.push(line(
            "drift",
            "bead.settings.status-drift",
            drift.len().to_string(),
            &drift
                .iter()
                .take(3)
                .map(|d| short(d, 60))
                .collect::<Vec<_>>()
                .join(", "),
        ));
        rows.push(line(
            "sync",
            "bead.settings.status-sync",
            status["brain_sync"]
                .as_str()
                .map(|s| short(s, 120))
                .unwrap_or_else(|| tr("bead.settings.status-none", &[])),
            "",
        ));
        if let Some(event) = status["session_event"].as_str() {
            rows.push(line(
                "event",
                "bead.settings.status-event",
                short(event, 120),
                "",
            ));
        }
        if let Some(sample) = status["performance"].as_object() {
            let number = |k: &str| sample.get(k).and_then(Json::as_f64).unwrap_or(0.);
            rows.push(line(
                "sample",
                "bead.settings.status-sample",
                tr(
                    "bead.settings.status-sample-value",
                    &[
                        ("cpu", &format!("{:.0}", number("cpu_core_percent"))),
                        ("memory", &format!("{:.0}", number("memory_mib"))),
                    ],
                ),
                "",
            ));
        }
        rows
    }
    /// Night light in Displays (owner 2026-12-07): the state the control centre's tile shows and
    /// the call it makes. Absent where the compositor has none; fixed while another tool owns it.
    fn night_rows(&self) -> Vec<Json> {
        let controls = self.topic("controls").filter(healthy);
        let Some(night) = controls
            .as_ref()
            .map(|c| &c["night_light"])
            .filter(|n| n.is_object())
        else {
            return Vec::new();
        };
        let external = night["external"] == true;
        let note = if external {
            "bead.settings.night-light-external"
        } else {
            "bead.settings.night-light-description"
        };
        vec![
            part("displays.night", "", ""),
            switch(
                "displays.night-light",
                &tr("bead.panel.control-night", &[]),
                &tr(note, &[]),
                night["enabled"] == true,
                "night-light",
                !external && self.can("night_light.set"),
            ),
        ]
    }

    /// Rows that follow a registry setting: the keyboard layout picker.
    pub(super) fn after_row(&self, setting: &Json, editable: bool, state: &State) -> Vec<Json> {
        let mut rows = Vec::new();
        if setting["id"] == "apps.startup.startup" && state.startup_choices_failed {
            let retry = editable && self.can("menu.query");
            rows.push(actions(
                "startup.retry",
                &tr("bead.settings.catalogue-failed", &[]),
                "",
                vec![opt(
                    "do:retry-startup".into(),
                    &tr("bead.settings.retry", &[]),
                    false,
                    retry,
                )],
                retry,
            ));
        }
        if setting["id"] == "wallpaper.motion.lockWallpaper" && state.lock_catalogue_failed {
            let retry = editable && self.can("wallpaper.catalogue");
            rows.push(actions(
                "lock-wallpaper.retry",
                &tr("bead.settings.catalogue-failed", &[]),
                "",
                vec![opt(
                    "do:retry-wallpapers".into(),
                    &tr("bead.settings.retry", &[]),
                    false,
                    retry,
                )],
                retry,
            ));
        }
        if setting["adapter"] != "keyboard-layout" || !Self::input_adapter(setting) {
            return rows;
        }
        let can = editable && self.document("software-input").2 && self.can(super::METHOD);
        let current = self.layout_list();
        let tokens: Vec<String> = state
            .pick
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let matching: Vec<&(String, String)> = state
            .layouts
            .iter()
            .filter(|(id, name)| {
                let hay = format!("{id} {}", name.to_lowercase());
                tokens.iter().all(|t| hay.contains(t))
            })
            .collect();
        let shown: Vec<Json> = matching
            .iter()
            .take(LAYOUT_ROWS)
            .map(|(id, name)| {
                json!({"id": format!("do:layout|{id}"), "label": format!("{name} ({id})"),
                    "selected": current.contains(id)})
            })
            .collect();
        let more = matching.len().saturating_sub(LAYOUT_ROWS);
        let empty = if state.layouts.is_empty() {
            tr("bead.settings.layout-unavailable", &[])
        } else {
            tr("bead.settings.layout-none", &[])
        };
        rows.extend([
            json!({"id": "layout.picker", "kind": "picker", "enabled": can,
                "label": tr("bead.settings.layout-pick", &[]),
                "placeholder": tr("bead.settings.layout-filter", &[]),
                "items": shown, "empty": empty,
                "more": if more > 0 { tr("bead.settings.zone-more", &[("count", &more.to_string())]) } else { String::new() }}),
            actions(
                "layout.reset",
                "",
                "",
                vec![opt(
                    "do:layout-reset".into(),
                    &tr("bead.settings.layout-reset", &[]),
                    false,
                    can && !current.is_empty(),
                )],
                can && !current.is_empty(),
            ),
        ]);
        rows
    }
    /// The info row of the layout setting: the chosen ids, or the system default.
    pub(super) fn layout_row(&self, setting: &Json, mut row: Json) -> Json {
        let list = self.layout_list().join(", ");
        row["kind"] = "info".into();
        row["value"] = if list.is_empty() {
            tr("bead.settings.default-value", &[])
        } else {
            list
        }
        .into();
        row["own"] = json!(true);
        row["id"] = setting["id"].clone();
        row
    }
    /// The layout ids of the `software-input` store, in order.
    fn layout_list(&self) -> Vec<String> {
        let (_, data, _) = self.document("software-input");
        data["keyboardLayouts"]
            .as_str()
            .unwrap_or("")
            .split(',')
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect()
    }
    /// Add or remove one known layout; an empty list is the system default.
    fn toggle_layout(&self, id: &str, wake: CallWake) {
        if !self.state.borrow().layouts.iter().any(|(l, _)| l == id) {
            return;
        }
        let mut list = self.layout_list();
        if let Some(at) = list.iter().position(|l| l == id) {
            list.remove(at);
        } else {
            list.push(id.into());
        }
        let joined = list.join(",");
        if joined.len() <= MAX_LAYOUT_TEXT {
            self.set_layouts(&joined, wake);
        } else {
            self.say("bead.settings.layout-too-long");
        }
    }
    fn set_layouts(&self, value: &str, wake: CallWake) {
        let Some(setting) = self
            .registry
            .setting("keyboard-mouse.keyboard.keyboardLayouts")
        else {
            return;
        };
        if self.registry.editable("keyboard-mouse") && self.document("software-input").2 {
            self.submit(setting, json!(value), wake);
        }
    }

    // ---- theme targets (B0064) ---------------------------------------------------------------

    /// A registry row Bead can drive with `colors.set_target`: the `app-theme` adapter, with the
    /// method advertised. (`settings.set colors appThemes.<id>` only writes the store; it does not
    /// re-theme the target.)
    pub(super) fn app_theme(&self, setting: &Json) -> bool {
        setting["adapter"] == "app-theme" && self.can("colors.set_target")
    }
    /// One target: a switch per app with the published status as a tag (`current`,
    /// `not-published`, `tool-missing`, `paused`; unknown until `colors.targets` answers). The
    /// registry description (an app's one-time setup) stays under the name.
    pub(super) fn target_row(&self, setting: &Json, mut row: Json) -> Json {
        let key = setting["key"].as_str().unwrap_or("");
        let status = self
            .state
            .borrow()
            .targets
            .iter()
            .find(|(id, _)| id == key)
            .map(|(_, status)| status.clone());
        let text = match status.as_deref() {
            Some("current") => "bead.settings.target-current",
            Some("not-published") => "bead.settings.target-not-published",
            Some("tool-missing") => "bead.settings.target-tool-missing",
            Some("paused") => "bead.settings.target-paused",
            _ => "bead.settings.target-unknown",
        };
        let on = self.current(setting) == json!(true);
        row["kind"] = "toggle".into();
        row["checked"] = on.into();
        row["tag"] = tr(text, &[]).into();
        row["action"] = format!("do:app-theme|{key}|{}", if on { "off" } else { "on" }).into();
        row["enabled"] = (row["enabled"] == true && status.is_some()).into();
        row
    }

    // ---- calls -----------------------------------------------------------------------------

    /// Collect the reply of the call in flight and of the time zone list; start a queued level
    /// change. Returns the notice to show.
    pub(super) fn settle(&self) -> String {
        let mut queued = None;
        {
            let mut state = self.state.borrow_mut();
            if let Some(ticket) = &mut state.pending
                && let Some(reply) = ticket.try_take()
            {
                state.pending = None;
                if std::mem::take(&mut state.retarget) {
                    state.targets_asked = false;
                }
                let fallback = state.fallback.take();
                let paired = std::mem::take(&mut state.pairing);
                let cancelled = std::mem::take(&mut state.pair_cancelled);
                match reply {
                    Ok(_) => {
                        state.message.clear();
                        state.target.clear();
                        state.notice = std::mem::take(&mut state.on_ok);
                        // BlueZ drops the bare link pairing leaves unless a profile connects.
                        if !paired.is_empty() {
                            let connect = json!({"device": paired});
                            state.queued = Some(("bluetooth.connect".into(), connect));
                        }
                    }
                    // The user's own cancel of a pairing is not a failure to report.
                    Err(_) if cancelled => state.target.clear(),
                    Err(e) if e.code == "unavailable" && fallback.is_some() => {
                        state.on_ok.clear();
                        state.queued = fallback;
                    }
                    Err(e) => {
                        state.on_ok.clear();
                        state.failed = std::mem::take(&mut state.target);
                        // F11: the daemon's own reason; the generic lines only when it gave none.
                        let reason = short(&e.message, 160);
                        state.message = match e.code.as_str() {
                            "stale_revision" => "bead.settings.changed-elsewhere".into(),
                            "permission_denied" => "bead.settings.permission-denied".into(),
                            "busy" if state.page == "displays" => {
                                "bead.settings.displays-busy".into()
                            }
                            _ if !reason.is_empty() => reason,
                            _ if state.pending_write => "bead.settings.save-failed".into(),
                            _ => "bead.settings.action-failed".into(),
                        };
                    }
                }
                queued = state.queued.take();
            }
            if let Some(ticket) = &mut state.targets_fetch
                && let Some(reply) = ticket.try_take()
            {
                state.targets_fetch = None;
                if let Ok(reply) = reply {
                    state.targets = reply["targets"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .take(64)
                        .filter_map(|t| {
                            Some((
                                t["id"].as_str()?.to_owned(),
                                t["status"].as_str()?.to_owned(),
                            ))
                        })
                        .collect();
                }
            }
            if let Some(ticket) = &mut state.status_fetch
                && let Some(reply) = ticket.try_take()
            {
                state.status_fetch = None;
                if let Ok(reply) = reply {
                    state.status = Some(reply).filter(Json::is_object);
                }
            }
            if let Some(ticket) = &mut state.shortcuts_fetch
                && ticket.try_take().is_some()
            {
                state.shortcuts_fetch = None;
            }
            if let Some(ticket) = &mut state.scan_fetch
                && ticket.try_take().is_some()
            {
                state.scan_fetch = None;
            }
            if let Some(ticket) = &mut state.pair_reply
                && ticket.try_take().is_some()
            {
                state.pair_reply = None;
            }
            let mut links = std::mem::take(&mut state.bt_links);
            // A failure is said on the Bluetooth page only; elsewhere it would read as unrelated.
            let on_page = state.page == "bluetooth";
            links.retain_mut(|(id, ticket)| match ticket.try_take() {
                None => true,
                Some(Err(e)) if on_page => {
                    state.failed = format!("btdev:{id}");
                    let reason = short(&e.message, 160);
                    state.message = if reason.is_empty() {
                        "bead.settings.action-failed".into()
                    } else {
                        reason
                    };
                    false
                }
                Some(_) => false,
            });
            state.bt_links = links;
            let State {
                fonts, fonts_fetch, ..
            } = &mut *state;
            for (families, fetch) in fonts.iter_mut().zip(fonts_fetch) {
                if let Some(reply) = fetch.as_mut().and_then(CallTicket::try_take) {
                    *fetch = None;
                    // Rows that set an installed family, not the ones that offer to install one.
                    *families = entities(&reply.unwrap_or_default())
                        .filter_map(|(_, item)| {
                            let row = &item["presentation"];
                            matches!(row["operation"].as_str(), Some("font" | "mono-font"))
                                .then(|| row["value"].as_str())
                                .flatten()
                        })
                        .filter(|f| !f.is_empty() && f.chars().count() <= 80)
                        .map(String::from)
                        .collect();
                }
            }
            if let Some(ticket) = &mut state.zones_fetch
                && let Some(reply) = ticket.try_take()
            {
                state.zones_fetch = None;
                if let Ok(reply) = reply {
                    state.zones = reply["zones"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Json::as_str)
                        .filter(|z| z.len() <= 100)
                        .take(MAX_ZONES)
                        .map(String::from)
                        .collect();
                }
            }
        }
        if let Some((method, params)) = queued
            && let Some(wake) = self.wake.borrow().clone()
        {
            self.call(&method, params, wake, "");
        }
        let state = self.state.borrow();
        if state.notice.is_empty() {
            String::new()
        } else {
            tr(&state.notice, &[])
        }
    }

    /// Start the reads a page needs: the time zone list, the theme target statuses, the system
    /// status, the shortcuts refresh and the keyboard layout list.
    pub(super) fn fetch(&self, page: &str) {
        match page {
            "colors" => self.fetch_targets(),
            // The helper's font catalogue, as the launcher's Style pages list it.
            "appearance" => {
                let mut state = self.state.borrow_mut();
                if !state.fonts_asked {
                    state.fonts_fetch = ["style.fonts", "style.mono-fonts"].map(|route| {
                        self.begin_read(
                            "menu.query",
                            json!({"query": "", "mode": "apps", "route": route, "presentation": true}),
                        )
                    });
                    state.fonts_asked = state.fonts_fetch.iter().any(Option::is_some);
                }
            }
            "date-time-language" => {
                let mut state = self.state.borrow_mut();
                if !state.zones_asked && state.zones_fetch.is_none() {
                    state.zones_fetch = self.begin_read("time.zones", json!({}));
                    state.zones_asked = state.zones_fetch.is_some();
                }
            }
            // NetworkManager does not scan on its own while connected: without a scan the page
            // lists networks that are long gone and misses the ones here now.
            "network" => {
                let device = self.topic("network").and_then(|net| {
                    let wifi = net["wireless_enabled"] == true;
                    let mut devices = entities(&net["devices"]);
                    let id = devices
                        .find(|(_, d)| d["kind"] == "wifi")
                        .map(|(id, _)| id.to_owned());
                    id.filter(|_| wifi)
                });
                let mut state = self.state.borrow_mut();
                if let (false, Some(device)) = (state.scan_asked, device) {
                    state.scan_fetch = self.begin_read("network.scan", json!({"device": device}));
                    state.scan_asked = true;
                }
            }
            // The profile service may have been set up since the last visit.
            "power" => {
                let mut state = self.state.borrow_mut();
                if !state.scan_asked {
                    state.scan_fetch = self.begin_read("capabilities.refresh", json!({}));
                    state.scan_asked = true;
                }
            }
            "system" => {
                let mut state = self.state.borrow_mut();
                if !state.status_asked && state.status_fetch.is_none() {
                    state.status_fetch = self.begin_read("system.status", json!({}));
                    state.status_asked = state.status_fetch.is_some();
                }
            }
            "keyboard-mouse" => {
                let mut state = self.state.borrow_mut();
                // The compositor config is not watched: the list is asked for when the page opens.
                if !state.shortcuts_asked && state.shortcuts_fetch.is_none() {
                    state.shortcuts_fetch = self.begin_read("shortcuts.refresh", json!({}));
                    state.shortcuts_asked = state.shortcuts_fetch.is_some();
                }
                if !state.layouts_asked {
                    state.layouts_asked = true;
                    state.layouts = std::fs::File::open(LAYOUT_LIST)
                        .and_then(|f| {
                            let mut text = String::new();
                            std::io::Read::read_to_string(
                                &mut std::io::Read::take(f, MAX_LAYOUT_FILE),
                                &mut text,
                            )
                            .map(|_| parse_layouts(&text))
                        })
                        .unwrap_or_default();
                }
            }
            _ => {}
        }
    }

    /// Begin a read-only call with no parameters, if the daemon advertises it.
    fn begin_read(&self, method: &str, params: Json) -> Option<CallTicket> {
        let ((boot, timeout), client) = (self.ready_for(method)?, self.client.as_ref()?);
        client
            .begin_call(
                method.into(),
                params,
                timeout,
                CallGuard { boot, version: 1 },
                self.wake.borrow().clone(),
            )
            .ok()
    }

    fn fetch_targets(&self) {
        let mut state = self.state.borrow_mut();
        if state.targets_asked || state.targets_fetch.is_some() {
            return;
        }
        state.targets_fetch = self.begin_read("colors.targets", json!({}));
        state.targets_asked = state.targets_fetch.is_some();
    }

    /// A level change: one call at a time, the newest target waits for the one in flight.
    fn level(&self, method: &str, params: Json, wake: CallWake) {
        if self.state.borrow().pending.is_some() {
            self.state.borrow_mut().queued = Some((method.into(), params));
        } else {
            self.call(method, params, wake, "");
        }
    }

    /// `do:<op>|<a>|<b>`: the buttons of the custom sections and action rows. Ids are
    /// re-checked against the published state, never trusted from the argument.
    pub(super) fn do_op(&self, payload: &str, wake: CallWake) -> BTreeMap<String, Value> {
        let mut parts = payload.splitn(3, '|');
        let (op, a, b) = (
            parts.next().unwrap_or(""),
            parts.next().unwrap_or(""),
            parts.next().unwrap_or(""),
        );
        let mut changes = BTreeMap::new();
        if let Some(history) = HISTORIES.iter().find(|h| h.op == op) {
            let armed = std::mem::take(&mut self.state.borrow_mut().confirm) == op;
            if armed {
                self.call(history.method, (history.params)(), wake, history.done);
            }
            return changes;
        }
        match op {
            "retry-startup" => {
                let mut state = self.state.borrow_mut();
                if state.startup_choices_failed {
                    state.retry_startup_catalogue();
                    drop(state);
                    wake();
                }
            }
            "retry-wallpapers" => {
                let mut state = self.state.borrow_mut();
                if state.lock_catalogue_failed {
                    state.retry_wallpaper_catalogue();
                    drop(state);
                    wake();
                }
            }
            "lock-wallpaper" => {
                let setting_id = "wallpaper.motion.lockWallpaper";
                let Some(setting) = self.registry.setting(setting_id) else {
                    return changes;
                };
                let value = if b.is_empty() {
                    a.to_owned()
                } else {
                    format!("{a}|{b}")
                };
                let available = value.is_empty()
                    || self
                        .state
                        .borrow()
                        .lock_wallpapers
                        .iter()
                        .any(|choice| choice["value"].as_str() == Some(&value));
                if available
                    && self.registry.editable("lock-login")
                    && self.document("wallpaper-picker").2
                {
                    self.submit(setting, json!(value), wake);
                }
            }
            "list-add" => {
                let Some(setting) = self.registry.setting(a) else {
                    return changes;
                };
                // Lists with known choices are switches now; only the app catalogue adds.
                let Some(value) = (setting["entityType"] == "startup")
                    .then(|| startup_choice(&self.state.borrow(), b))
                    .flatten()
                else {
                    return changes;
                };
                self.state.borrow_mut().editing.clear();
                let page = setting["page"].as_str().unwrap_or("");
                let store = setting["store"]["id"].as_str().unwrap_or("");
                if setting["type"] != "array"
                    || !self.registry.editable(page)
                    || !self.document(store).2
                {
                    return changes;
                }
                let current = self.current(setting);
                let mut values = current.as_array().cloned().unwrap_or_default();
                if values.len() < MAX_ITEMS && !values.contains(&value) {
                    values.push(value);
                    self.submit(setting, Json::Array(values), wake);
                }
            }
            "confirm" => self.state.borrow_mut().confirm = a.into(),
            "expand" => {
                let mut state = self.state.borrow_mut();
                state.expanded = !state.expanded;
            }
            "net-hidden" => {
                let mut state = self.state.borrow_mut();
                state.hidden = true;
                state.joining.clear();
                state.joined = None;
            }
            "cancel" => {
                let mut state = self.state.borrow_mut();
                state.confirm.clear();
                state.hidden = false;
                state.joining.clear();
                state.joined = None;
                state.secret.clear();
                changes.insert("settings.secret".into(), Value::Text(String::new()));
            }
            "open" if self.state.borrow().pending.is_none() => {
                if let Some((method, params, fallback)) = launch(a) {
                    self.call(method, params, wake, "");
                    let mut state = self.state.borrow_mut();
                    state.fallback = fallback
                        .filter(|_| state.pending.is_some())
                        .map(|(m, p)| (m.to_owned(), p));
                }
            }
            "disp-primary" | "disp-arrange" | "disp-scale" | "disp-mode" | "disp-keep"
            | "disp-revert" => self.display_op(op, a, b, wake),
            "night-light"
                if (a == "on" || a == "off")
                    && self
                        .topic("controls")
                        .is_some_and(|c| c["night_light"]["external"] != true) =>
            {
                self.call("night_light.set", json!({"enabled": a == "on"}), wake, "");
            }
            "layout" => self.toggle_layout(a, wake),
            "layout-reset" => self.set_layouts("", wake),
            "bt-trust" if self.known("bluetooth", "devices", a) && (b == "on" || b == "off") => {
                self.call_at(
                    &format!("btdev:{a}"),
                    "bluetooth.set_trusted",
                    json!({"device": a, "trusted": b == "on"}),
                    wake,
                );
            }
            "bt-pair"
                if self.known("bluetooth", "devices", a)
                    && self.can("bluetooth.pair.respond")
                    && self.can("bluetooth.pair.cancel") =>
            {
                let row = format!("btdev:{a}");
                if self.call_at(&row, "bluetooth.pair", json!({"device": a}), wake) {
                    self.state.borrow_mut().pairing = a.into();
                }
            }
            "bt-pair-answer" | "bt-pair-cancel" => return self.pair_answer(op == "bt-pair-answer"),
            "bt-forget" => {
                let armed = std::mem::take(&mut self.state.borrow_mut().confirm)
                    == format!("bt-forget:{a}");
                if armed && self.known("bluetooth", "devices", a) {
                    let row = format!("btdev:{a}");
                    self.call_at(&row, "bluetooth.forget", json!({"device": a}), wake);
                }
            }
            "app-theme"
                if (b == "on" || b == "off")
                    && self.state.borrow().targets.iter().any(|(id, _)| id == a) =>
            {
                self.call(
                    "colors.set_target",
                    json!({"id": a, "enabled": b == "on"}),
                    wake,
                    "",
                );
                let mut state = self.state.borrow_mut();
                state.retarget = state.pending.is_some();
            }
            "lock" => self.call("session.request", json!({"action": "lock"}), wake, ""),
            "install-login" => {
                self.call(
                    "login.install_theme",
                    json!({}),
                    wake,
                    "bead.settings.login-installed",
                );
            }
            "ntp" if a == "on" || a == "off" => {
                self.call("time.set_ntp", json!({"enabled": a == "on"}), wake, "");
            }
            "zone-pick" if self.state.borrow().zones.iter().any(|z| z == a) => {
                self.state.borrow_mut().picked = a.into();
            }
            "zone-set" => {
                let zone = self.state.borrow().picked.clone();
                if self.state.borrow().zones.contains(&zone) {
                    self.call(
                        "time.set_timezone",
                        json!({"zone": zone}),
                        wake,
                        "bead.settings.zone-done",
                    );
                }
            }
            "clock" if CLOCKS.contains(&a) && self.document("desktop").2 => {
                let setting = json!({"store": {"id": "desktop", "key": ["clockFormat"]}});
                self.submit(&setting, json!(a), wake);
            }
            "preset" if PRESETS.iter().any(|(name, _)| *name == a) => {
                let rev = self.rev("desktop");
                self.call(
                    "settings.desktop",
                    json!({"arguments": ["preset", a], "rev": rev}),
                    wake,
                    "",
                );
            }
            "role" if ROLES.contains(&a) => {
                let mut state = self.state.borrow_mut();
                if let Some(at) = state.roles.iter().position(|r| r == a) {
                    state.roles.remove(at);
                } else {
                    state.roles.push(a.into());
                }
            }
            "save-workflow" => {
                let roles = serde_json::to_string(&self.state.borrow().roles).unwrap_or_default();
                let rev = self.rev("desktop");
                self.call(
                    "settings.desktop",
                    json!({"arguments": ["save-workflow", self.preset(), roles], "rev": rev}),
                    wake,
                    "",
                );
            }
            "vol" if node_name(a) => {
                if let Ok(percent) = b.parse::<f64>()
                    && percent.is_finite()
                {
                    let linear = (percent.clamp(0., 100.) / 100.).powi(3);
                    self.level(
                        "audio.set_volume",
                        self.node_target(a, json!({"value": linear})),
                        wake,
                    );
                }
            }
            "mute" if node_name(a) => {
                if let Some(muted) = self.topic("audio").and_then(|t| {
                    let node = t["nodes"]["items"].get(a)?.clone();
                    Some(
                        node["readback"]["muted"]
                            .as_bool()
                            .unwrap_or(node["muted"] == true),
                    )
                }) {
                    self.call(
                        "audio.set_mute",
                        self.node_target(a, json!({"muted": !muted})),
                        wake,
                        "",
                    );
                }
            }
            "default" if node_name(a) => {
                self.call("audio.set_default", json!({"node": a}), wake, "");
            }
            "wifi" if a == "on" || a == "off" => {
                self.call("network.set_wifi", json!({"enabled": a == "on"}), wake, "");
            }
            "net-connect" => {
                self.net_connect(a, "", wake);
            }
            "net-join" => {
                let joining = {
                    let state = self.state.borrow();
                    let again = state.joined.as_ref().map(|(ap, _)| ap.clone());
                    Some(state.joining.clone())
                        .filter(|ap| !ap.is_empty())
                        .or(again)
                        .unwrap_or_default()
                };
                let secret = std::mem::take(&mut self.state.borrow_mut().secret);
                if self.net_connect(&joining, &secret, wake) {
                    changes.insert("settings.secret".into(), Value::Text(String::new()));
                    changes.insert("settings.reveal".into(), Value::Bool(false));
                } else {
                    self.state.borrow_mut().secret = secret;
                }
            }
            "reveal" => {
                let mut state = self.state.borrow_mut();
                state.reveal = !state.reveal;
                changes.insert("settings.reveal".into(), Value::Bool(state.reveal));
            }
            "net-forget" => {
                let armed =
                    std::mem::take(&mut self.state.borrow_mut().confirm) == format!("forget:{a}");
                if armed && self.known("network", "connections", a) {
                    let row = format!("saved:{a}");
                    self.call_at(&row, "network.forget", json!({"connection": a}), wake);
                }
            }
            "bt-power" if self.known("bluetooth", "adapters", a) && (b == "on" || b == "off") => {
                self.call(
                    "bluetooth.set_power",
                    json!({"adapter": a, "powered": b == "on"}),
                    wake,
                    "",
                );
            }
            "bt-scan" if self.known("bluetooth", "adapters", a) && (b == "on" || b == "off") => {
                self.call(
                    "bluetooth.set_discovery",
                    json!({"adapter": a, "discovering": b == "on"}),
                    wake,
                    "",
                );
            }
            "bt-connect" | "bt-disconnect" if self.known("bluetooth", "devices", a) => {
                let method = if op == "bt-connect" {
                    "bluetooth.connect"
                } else {
                    "bluetooth.disconnect"
                };
                let linking = self.state.borrow().bt_links.iter().any(|(id, _)| id == a);
                if !linking {
                    match self.begin_read(method, json!({"device": a})) {
                        Some(ticket) => {
                            let mut state = self.state.borrow_mut();
                            state.message.clear();
                            state.failed.clear();
                            state.bt_links.push((a.into(), ticket));
                        }
                        None => self.say("bead.settings.unavailable-now"),
                    }
                }
            }
            _ => {}
        }
        changes
    }

    /// A call from a device row: a failure is said on that row (A10). Returns whether it was sent.
    fn call_at(&self, row: &str, method: &str, params: Json, wake: CallWake) -> bool {
        if self.state.borrow().pending.is_some() {
            return false;
        }
        self.call(method, params, wake, "");
        let mut state = self.state.borrow_mut();
        let sent = state.pending.is_some();
        if sent {
            state.target = row.into();
        }
        sent
    }

    /// Join a network that hides its name (N0042): the typed name, and the password if one was
    /// typed, go to the daemon once.
    pub(super) fn join_hidden(&self, name: &str, wake: CallWake) -> BTreeMap<String, Value> {
        let device = self.topic("network").and_then(|net| {
            let mut devices = entities(&net["devices"]);
            let wifi = devices.find(|(_, device)| device["kind"] == "wifi");
            wifi.map(|(id, _)| id.to_owned())
        });
        let secret = std::mem::take(&mut self.state.borrow_mut().secret);
        let name = name.trim();
        if let (Some(device), 1..=32) = (device, name.len()) {
            let mut params =
                json!({"device": device, "target": {"kind": "hidden_ssid", "id": name}});
            if !secret.is_empty() {
                params["secret"] = secret.into();
            }
            if self.call_at("network.hidden", "network.connect", params, wake) {
                self.state.borrow_mut().hidden = false;
            }
        }
        BTreeMap::from([
            ("settings.secret".into(), Value::Text(String::new())),
            ("settings.reveal".into(), Value::Bool(false)),
            ("settings.edit.text".into(), Value::Text(String::new())),
        ])
    }

    /// Is `id` an entity of `topic.collection` right now.
    fn known(&self, topic: &str, collection: &str, id: &str) -> bool {
        self.topic(topic)
            .is_some_and(|t| t[collection]["items"].get(id).is_some())
    }

    /// The target of an audio call: the default device of the node's kind, else the node itself.
    fn node_target(&self, id: &str, mut params: Json) -> Json {
        let audio = self.topic("audio").unwrap_or(Json::Null);
        let target = if audio["default_output"] == id {
            json!({"target": "sink"})
        } else if audio["default_input"] == id {
            json!({"target": "source"})
        } else {
            json!({"target": "node", "node": id})
        };
        if let (Some(p), Some(t)) = (params.as_object_mut(), target.as_object()) {
            p.extend(t.clone());
        }
        params
    }

    /// Join an access point: open and saved ones at once, a secured new one asks for the password
    /// first. The password is sent once and never kept. Returns false only when another call was
    /// in flight, so nothing was sent and the typed password should stay.
    fn net_connect(&self, id: &str, secret: &str, wake: CallWake) -> bool {
        let Some(net) = self.topic("network") else {
            return true;
        };
        let Some(ap) = net["access_points"]["items"].get(id) else {
            return true;
        };
        let device = ap["device"].clone();
        if !device.is_string() {
            return true;
        }
        let saved = ap["connection"].is_string();
        if ap["secured"] == true && !saved && secret.is_empty() {
            let mut state = self.state.borrow_mut();
            state.joining = id.into();
            return true;
        }
        let mut params = json!({"device": device, "target": {"kind": "access_point", "id": id}});
        if !secret.is_empty() {
            params["secret"] = json!(secret);
        }
        if !self.call_at(&format!("ap:{id}"), "network.connect", params, wake.clone()) {
            return false;
        }
        let mut state = self.state.borrow_mut();
        state.joining.clear();
        state.joined = Some((id.into(), std::time::Instant::now() + JOIN_WAIT));
        // Wake the page at the deadline so the row stops reading "Connecting…" on its own.
        std::thread::spawn(move || {
            std::thread::sleep(JOIN_WAIT + Duration::from_millis(20));
            wake();
        });
        true
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn layout_list_is_the_layout_section_of_base_lst() {
        let text = "! model\n  pc105  Generic\n\n! layout\n  us   English (US)\n  no   Norwegian\n  BAD! x\n\n! variant\n  nodeadkeys no: Norwegian (no dead keys)\n";
        assert_eq!(
            super::parse_layouts(text),
            [
                ("us".to_string(), "English (US)".to_string()),
                ("no".into(), "Norwegian".into())
            ]
        );
    }
}
