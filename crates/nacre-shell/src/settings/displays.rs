// SPDX-License-Identifier: GPL-3.0-only
//! B0089: the Displays page over the Nacre N0063 contract (`displays` topic, `display.apply`,
//! `display.confirm`, `display.revert`). A card per part: with several monitors a "Displays"
//! part (primary chips, Extend right/left, Mirror), a part per output (Scale, Resolution, Refresh
//! rate) and, while a change is pending, "Keep this display change?" with Keep and Revert first
//! (below the fold a 20 s question is missed), counting down as text and as a draining bar.
//!
//! Nothing here positions anything: it emits generic rows (`actions`, `select`) that
//! `shell/settings/main.luau` maps to kit components. Output names, scales and modes in a click
//! are re-resolved against the published topic and never trusted.
use super::pages::{actions, healthy, help, opt, part, select, short};
use super::*;
use nacre_protocol::displays::{DisplayOutput, DisplaysState};

/// Stops the one-second countdown wake when dropped.
pub(super) struct Ticker {
    _stop: std::sync::mpsc::Sender<()>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
fn percent(scale: f64) -> String {
    format!("{}%", (scale * 100.).round() as u32)
}
/// A name that survives the `do:op|name|value` argument split.
fn splittable(name: &str) -> bool {
    !name.contains('|')
}

impl Settings {
    /// The `displays` topic as the contract's type, when it is live, healthy and valid.
    fn displays(&self) -> Option<DisplaysState> {
        let topic = self.topic("displays").filter(healthy)?;
        let state: DisplaysState = serde_json::from_value(topic).ok()?;
        state.validate().ok()?;
        Some(state)
    }
    /// Changes are refused while one is pending, another call is in flight, or the compositor
    /// cannot configure outputs (QML `blocked`).
    fn display_blocked(&self, display: &DisplaysState) -> bool {
        !display.can_configure
            || display.pending.is_some()
            || self.state.borrow().pending.is_some()
            || !self.can("display.apply")
    }
    /// The chosen primary output, else the first (QML `primary`).
    fn display_primary<'a>(&self, display: &'a DisplaysState) -> Option<&'a DisplayOutput> {
        let chosen = self.state.borrow().display_primary.clone();
        display
            .outputs
            .iter()
            .find(|o| o.name == chosen)
            .or_else(|| display.outputs.first())
    }

    /// The rows of the Displays page, one heading per part the QML page drew.
    pub(super) fn display_rows(&self) -> Vec<Json> {
        let title = tr("bead.settings.displays-title", &[]);
        let Some(display) = self.displays() else {
            return vec![help(
                "displays.unavailable",
                &tr("bead.settings.unavailable-now", &[]),
            )];
        };
        let blocked = self.display_blocked(&display);
        let primary = self.display_primary(&display).map(|o| o.name.clone());
        // The arrangement part is for several monitors; mirroring is only mentioned to them.
        let several = display.outputs.len() > 1;
        let description = if !display.can_configure {
            "bead.settings.displays-unavailable"
        } else if !display.can_mirror {
            "bead.settings.displays-no-mirror"
        } else {
            "bead.settings.displays-description"
        };
        let mut rows = Vec::new();
        if several || !display.can_configure {
            rows.push(part("displays", &title, &tr(description, &[])));
        }
        if several {
            rows.push(chips(
                actions(
                    "displays.primary",
                    "",
                    "",
                    display
                        .outputs
                        .iter()
                        .map(|o| {
                            opt(
                                format!("do:disp-primary|{}", o.name),
                                &short(&o.name, 40),
                                primary.as_deref() == Some(o.name.as_str()),
                                splittable(&o.name),
                            )
                        })
                        .collect(),
                    true,
                ),
                4,
            ));
            let can = !blocked && primary.as_deref().is_some_and(splittable);
            let mut arrange = vec![
                ("extend-right", "bead.settings.displays-extend-right"),
                ("extend-left", "bead.settings.displays-extend-left"),
            ];
            if display.can_mirror {
                arrange.push(("mirror", "bead.settings.displays-mirror"));
            }
            rows.push(chips(
                actions(
                    "displays.arrange",
                    "",
                    "",
                    arrange
                        .into_iter()
                        .map(|(how, label)| {
                            opt(
                                format!("do:disp-arrange|{how}"),
                                &tr(label, &[]),
                                false,
                                can,
                            )
                        })
                        .collect(),
                    can,
                ),
                4,
            ));
        }
        for output in &display.outputs {
            rows.extend(self.output_rows(output, &display, blocked));
        }
        if let Some(pending) = display.pending {
            let left = pending.deadline_ms.saturating_sub(now_ms());
            let seconds = left.div_ceil(1000);
            let whole = nacre_protocol::displays::CONFIRM_SECONDS as f64 * 1000.;
            let keep = |arg: &str, label: &str| opt(arg.into(), &tr(label, &[]), false, true);
            let mut first = vec![
                part(
                    "displays.keep",
                    &tr("bead.settings.displays-keep-title", &[]),
                    &tr(
                        "bead.settings.displays-countdown",
                        &[("seconds", &seconds.to_string())],
                    ),
                ),
                json!({"id": "displays.keep.left", "kind": "level",
                    "value": (left as f64 / whole).clamp(0., 1.)}),
                chips(
                    actions(
                        "displays.keep.buttons",
                        "",
                        "",
                        vec![
                            keep("do:disp-keep", "bead.settings.displays-keep"),
                            keep("do:disp-revert", "bead.settings.displays-revert"),
                        ],
                        true,
                    ),
                    4,
                ),
            ];
            first.extend(rows);
            rows = first;
        }
        rows
    }

    /// "DP-1 · 2560×1440 · 60 Hz": Scale, Resolution and Refresh rate.
    fn output_rows(
        &self,
        output: &DisplayOutput,
        display: &DisplaysState,
        blocked: bool,
    ) -> Vec<Json> {
        let name = short(&output.name, 40);
        let id = format!("displays.out.{}", output.name);
        let can = !blocked && splittable(&output.name);
        let title = tr(
            "bead.settings.displays-monitor",
            &[
                ("name", &name),
                ("width", &output.width.to_string()),
                ("height", &output.height.to_string()),
                ("rate", &(output.refresh_hz.round() as u64).to_string()),
            ],
        );
        let note = tr(
            "bead.settings.displays-revert-note",
            &[(
                "seconds",
                &nacre_protocol::displays::CONFIRM_SECONDS.to_string(),
            )],
        );
        // Drop-downs, as QML drew them (`NacreSelect`): the scale, then the resolution and its rates.
        let scale_options: Vec<Json> = display
            .scales
            .iter()
            .map(|scale| {
                opt(
                    format!("do:disp-scale|{}|{scale}", output.name),
                    &percent(*scale),
                    (*scale - output.scale).abs() < 1e-9,
                    can,
                )
            })
            .collect();
        let mut rows = vec![select(
            &format!("{id}.scale"),
            &tr("bead.settings.displays-scale", &[]),
            scale_options,
            can,
        )];
        rows.extend(mode_rows(output, &id, can));
        rows.insert(0, part(&id, &title, &note));
        rows
    }

    /// The buttons of the page: `do:disp-<op>|<a>|<b>`. Every name, scale and mode is looked up
    /// in the published topic; an unknown one sends nothing.
    pub(super) fn display_op(&self, op: &str, a: &str, b: &str, wake: CallWake) {
        let Some(display) = self.displays() else {
            return;
        };
        let output = |name: &str| display.outputs.iter().find(|o| o.name == name);
        match op {
            "disp-primary" if output(a).is_some() => {
                self.state.borrow_mut().display_primary = a.into();
            }
            "disp-arrange" if !self.display_blocked(&display) && display.outputs.len() > 1 => {
                if !(matches!(a, "extend-right" | "extend-left")
                    || a == "mirror" && display.can_mirror)
                {
                    return;
                }
                let Some(primary) = self.display_primary(&display) else {
                    return;
                };
                self.call(
                    "display.apply",
                    json!({"output": primary.name, "arrangement": a}),
                    wake,
                    "",
                );
            }
            "disp-scale" if !self.display_blocked(&display) => {
                let scale = b.parse::<f64>().ok().filter(|s| display.scales.contains(s));
                if let (Some(target), Some(scale)) = (output(a), scale) {
                    self.call(
                        "display.apply",
                        json!({"output": target.name, "scale": scale}),
                        wake,
                        "",
                    );
                }
            }
            "disp-mode" if !self.display_blocked(&display) => {
                let mode =
                    output(a).and_then(|o| Some((o, o.modes.get(b.parse::<usize>().ok()?)?)));
                if let Some((target, mode)) = mode {
                    // The scale goes along while it is a listed one: a daemon from before mode-only
                    // edits refuses a request without it. An unlisted scale is kept by omission.
                    let mut params = json!({"output": target.name, "mode": mode});
                    if display.scales.contains(&target.scale) {
                        params["scale"] = json!(target.scale);
                    }
                    self.call("display.apply", params, wake, "");
                }
            }
            "disp-keep" if display.pending.is_some() => {
                self.call("display.confirm", json!({}), wake, "");
            }
            "disp-revert" if display.pending.is_some() => {
                self.call("display.revert", json!({}), wake, "");
            }
            _ => {}
        }
    }

    /// One wake per second while the Keep card is on screen; none otherwise.
    pub(super) fn display_tick(&self, page: &str) {
        let live = page == "displays"
            && self
                .displays()
                .and_then(|d| d.pending)
                .is_some_and(|p| p.deadline_ms + 2000 > now_ms());
        let mut state = self.state.borrow_mut();
        if !live {
            state.display_ticker = None;
            return;
        }
        let Some(wake) = self
            .wake
            .borrow()
            .clone()
            .filter(|_| state.display_ticker.is_none())
        else {
            return;
        };
        let (stop, wait) = std::sync::mpsc::channel::<()>();
        let spawned = std::thread::Builder::new()
            .name("display-tick".into())
            .stack_size(128 * 1024)
            .spawn(move || {
                while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                    wait.recv_timeout(Duration::from_secs(1))
                {
                    wake();
                }
            });
        if spawned.is_ok() {
            state.display_ticker = Some(Ticker { _stop: stop });
        }
    }
}

/// Draw an `actions` row as left-aligned wrapping chips, `per_row` to a line (QML's buttons flow).
fn chips(mut row: Json, per_row: u64) -> Json {
    row["chips"] = true.into();
    row["per_row"] = per_row.into();
    row
}
/// Resolution and refresh rate as two menus over the one mode list (`WIDTHxHEIGHT@RATEHz`; the
/// contract applies nothing else). A resolution keeps the current rate where that size has it,
/// else takes the first listed; a rate keeps the size. Every option is an index into `modes`.
fn mode_rows(output: &DisplayOutput, id: &str, can: bool) -> Vec<Json> {
    let modes = output.modes.iter().enumerate();
    let parts: Vec<(usize, &str, &str)> = modes
        .filter_map(|(i, mode)| mode.split_once('@').map(|(size, rate)| (i, size, rate)))
        .collect();
    let current = output.mode.as_deref().and_then(|mode| mode.split_once('@'));
    let (size, rate) = current.unwrap_or_default();
    let pick = |i: usize| format!("do:disp-mode|{}|{i}", output.name);
    let mut sizes: Vec<Json> = Vec::new();
    let mut seen = Vec::new();
    let mut rates = Vec::new();
    for (i, s, r) in parts {
        if s == size {
            let hz = r.trim_end_matches("Hz").parse::<f64>().unwrap_or(0.);
            let text = format!("{hz:.2}");
            let text = text.trim_end_matches('0').trim_end_matches('.');
            rates.push(opt(pick(i), &format!("{text} Hz"), r == rate, can));
        }
        match seen.iter().position(|known| *known == s) {
            // The entry of this size at the current rate replaces the first one listed.
            Some(at) if r == rate => sizes[at]["id"] = pick(i).into(),
            Some(_) => {}
            None => {
                seen.push(s);
                sizes.push(opt(pick(i), &s.replace('x', " × "), s == size, can));
            }
        }
    }
    let menu = |part: &str, label: &str, options: Vec<Json>| {
        select(&format!("{id}.{part}"), &tr(label, &[]), options, can)
    };
    let mut rows = Vec::new();
    if !sizes.is_empty() {
        rows.push(menu("size", "bead.settings.displays-size", sizes));
    }
    if !rates.is_empty() {
        rows.push(menu("rate", "bead.settings.displays-rate", rates));
    }
    rows
}
