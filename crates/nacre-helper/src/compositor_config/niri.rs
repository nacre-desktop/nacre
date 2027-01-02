use super::*;
use std::collections::HashSet;

fn unsupported(message: impl Into<String>) -> Error {
    Error {
        kind: "NotImplementedError",
        message: message.into(),
    }
}
pub(super) fn quoted(value: &Value) -> Result<String> {
    let value = value
        .as_str()
        .filter(|s| !s.contains('\0'))
        .ok_or_else(|| invalid("Invalid KDL string"))?;
    let mut text = String::from("\"");
    for c in value.chars() {
        match c {
            '\\' | '"' => {
                text.push('\\');
                text.push(c)
            }
            '\n' => text.push_str("\\n"),
            '\r' => text.push_str("\\r"),
            '\t' => text.push_str("\\t"),
            c if (c as u32) < 32 => text.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => text.push(c),
        }
    }
    text.push('"');
    Ok(text)
}
fn launch(command: &str) -> Result<String> {
    for (generated, action) in [
        (action_command("close_window", &[]), "close-window"),
        (
            action_command("fullscreen_window", &["--mode".into(), "fullscreen".into()]),
            "fullscreen-window",
        ),
        (
            action_command("fullscreen_window", &["--mode".into(), "maximized".into()]),
            "maximize-window-to-edges",
        ),
        (
            action_command("float_window", &["--action".into(), "toggle".into()]),
            "toggle-window-floating",
        ),
    ] {
        if command == generated {
            return Ok(action.into());
        }
    }
    // These are Niri's built-in actions. Emit them as KDL actions directly so
    // key presses do not fork a shell and run `niri msg` back into the compositor.
    if let Some(action) = command.strip_prefix("niri msg action ") {
        if matches!(
            action,
            "toggle-column-tabbed-display"
                | "focus-window-up-or-bottom"
                | "focus-window-down-or-top"
        ) {
            return Ok(action.to_owned());
        }
    }
    if !command.starts_with("nacrectl ui ") {
        return Ok(format!("spawn-sh {}", quoted(&json!(command))?));
    }
    let argv = crate::menu_actions::editor_words(command)
        .map_err(|_| invalid("Invalid native UI arguments"))?;
    if !(4..=20).contains(&argv.len()) {
        return Err(invalid("Invalid native UI argument count"));
    }
    Ok(format!(
        "spawn {}",
        argv.iter()
            .map(|value| quoted(&json!(value)))
            .collect::<Result<Vec<_>>>()?
            .join(" ")
    ))
}
pub(super) fn keys(value: &Value) -> Result<String> {
    let value = value.as_str().ok_or_else(|| invalid("Invalid binding"))?;
    let mut pieces = Vec::new();
    for piece in value.split('+') {
        let piece = piece.trim();
        if piece.is_empty() || !piece.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(invalid("Invalid binding key"));
        }
        pieces.push(match piece {
            "SUPER" => "Super",
            "CTRL" => "Ctrl",
            "ALT" => "Alt",
            "SHIFT" => "Shift",
            "mouse_down" => "WheelScrollDown",
            "mouse_up" => "WheelScrollUp",
            "left" => "Left",
            "right" => "Right",
            "up" => "Up",
            "down" => "Down",
            "return" => "Return",
            "escape" => "Escape",
            other => other,
        });
    }
    Ok(pieces.join("+"))
}
pub(crate) const STACK_ACTIONS: &str = concat!(
    "binds {\n",
    "    Super+Ctrl+Tab repeat=false hotkey-overlay-title=\"Nacre:stack-next\" { focus-stack-next; }\n",
    "    Super+Ctrl+Shift+Tab repeat=false hotkey-overlay-title=\"Nacre:stack-previous\" { focus-stack-previous; }\n",
    "    Super+Shift+Tab repeat=false hotkey-overlay-title=\"Nacre:stack-view\" { toggle-stacks-view; }\n",
    "    Super+Ctrl+N repeat=false hotkey-overlay-title=\"Nacre:stack-create\" { create-stack; }\n",
    "    Super+Ctrl+Shift+Page_Down repeat=false hotkey-overlay-title=\"Nacre:stack-move-next\" { move-window-to-stack-next; }\n",
    "    Super+Ctrl+Shift+Page_Up repeat=false hotkey-overlay-title=\"Nacre:stack-move-previous\" { move-window-to-stack-previous; }\n",
    "    Super+Ctrl+R repeat=false hotkey-overlay-title=\"Nacre:stack-rotate-next\" { rotate-stacks-next; }\n",
    "    Super+Ctrl+Shift+R repeat=false hotkey-overlay-title=\"Nacre:stack-rotate-previous\" { rotate-stacks-previous; }\n",
    "    Super+Ctrl+Alt+Left repeat=false hotkey-overlay-title=\"Nacre:stack-swap-previous\" { swap-stack-with-monitor-previous; }\n",
    "    Super+Ctrl+Alt+Right repeat=false hotkey-overlay-title=\"Nacre:stack-swap-next\" { swap-stack-with-monitor-next; }\n",
    "    Super+Ctrl+1 repeat=false hotkey-overlay-title=\"Nacre:stack-1\" { focus-stack 1; }\n",
    "    Super+Ctrl+Shift+1 repeat=false hotkey-overlay-title=\"Nacre:stack-move-1\" { move-window-to-stack 1; }\n",
    "    Super+Ctrl+2 repeat=false hotkey-overlay-title=\"Nacre:stack-2\" { focus-stack 2; }\n",
    "    Super+Ctrl+Shift+2 repeat=false hotkey-overlay-title=\"Nacre:stack-move-2\" { move-window-to-stack 2; }\n",
    "    Super+Ctrl+3 repeat=false hotkey-overlay-title=\"Nacre:stack-3\" { focus-stack 3; }\n",
    "    Super+Ctrl+Shift+3 repeat=false hotkey-overlay-title=\"Nacre:stack-move-3\" { move-window-to-stack 3; }\n",
    "    Super+Ctrl+4 repeat=false hotkey-overlay-title=\"Nacre:stack-4\" { focus-stack 4; }\n",
    "    Super+Ctrl+Shift+4 repeat=false hotkey-overlay-title=\"Nacre:stack-move-4\" { move-window-to-stack 4; }\n",
    "    Super+Ctrl+5 repeat=false hotkey-overlay-title=\"Nacre:stack-5\" { focus-stack 5; }\n",
    "    Super+Ctrl+Shift+5 repeat=false hotkey-overlay-title=\"Nacre:stack-move-5\" { move-window-to-stack 5; }\n",
    "    Super+Ctrl+6 repeat=false hotkey-overlay-title=\"Nacre:stack-6\" { focus-stack 6; }\n",
    "    Super+Ctrl+Shift+6 repeat=false hotkey-overlay-title=\"Nacre:stack-move-6\" { move-window-to-stack 6; }\n",
    "    Super+Ctrl+7 repeat=false hotkey-overlay-title=\"Nacre:stack-7\" { focus-stack 7; }\n",
    "    Super+Ctrl+Shift+7 repeat=false hotkey-overlay-title=\"Nacre:stack-move-7\" { move-window-to-stack 7; }\n",
    "    Super+Ctrl+8 repeat=false hotkey-overlay-title=\"Nacre:stack-8\" { focus-stack 8; }\n",
    "    Super+Ctrl+Shift+8 repeat=false hotkey-overlay-title=\"Nacre:stack-move-8\" { move-window-to-stack 8; }\n",
    "    Super+Ctrl+9 repeat=false hotkey-overlay-title=\"Nacre:stack-9\" { focus-stack 9; }\n",
    "    Super+Ctrl+Shift+9 repeat=false hotkey-overlay-title=\"Nacre:stack-move-9\" { move-window-to-stack 9; }\n",
    "}\n",
);
const SCRATCHPAD_PIN_ACTIONS: &str = concat!(
    "    Super+h repeat=false hotkey-overlay-title=\"Nacre:hide\" { move-window-to-scratchpad; }\n",
    "    Super+Shift+H repeat=false hotkey-overlay-title=\"Nacre:restore\" { restore-last-hidden-window; }\n",
    "    Super+p repeat=false hotkey-overlay-title=\"Nacre:pin\" { toggle-window-pinned; }\n",
);
const PINNED_WINDOW_RULES: &str = concat!(
    "\nwindow-rule {\n    match app-id=\"^org[.]pulseaudio[.]pavucontrol$\"\n    open-pinned true\n}\n",
    "window-rule {\n    match app-id=\"^hyprland-share-picker$\"\n    open-pinned true\n}\n",
    "window-rule {\n    match title=\"^[Pp]icture[ -]?[Ii]n[ -]?[Pp]icture.*$\"\n    open-pinned true\n}\n",
);

/// D6 / N0239: the `inner-edge-push` block from the desktop store, only the keys the user changed
/// (Lamella's defaults apply with no config; a per-output override replaces the whole block).
pub(crate) fn inner_edge_push_config(desktop: &Value) -> String {
    // Off clears every edge rather than writing `off`: `off` drops the capability, which would hide
    // the very row that turns it back on.
    if desktop.get("innerEdgePush") == Some(&Value::Bool(false)) {
        return "    inner-edge-push { left false; right false; top false; bottom false; }\n"
            .into();
    }
    let changed = |key: &str, default: u64, range: std::ops::RangeInclusive<u64>| {
        desktop
            .get(key)
            .and_then(Value::as_u64)
            .filter(|value| range.contains(value) && *value != default)
    };
    let mut keys = Vec::new();
    if let Some(ms) = changed("innerEdgeHoldTime", 180, 60..=600) {
        keys.push(format!("hold-time-ms {ms}"));
    }
    if let Some(px) = changed("innerEdgePushDistance", 64, 16..=240) {
        keys.push(format!("cross-distance {px}"));
    }
    for (edge, key) in [
        ("left", "edgeHandleLeft"),
        ("right", "edgeHandleRight"),
        ("top", "edgeHandleTop"),
    ] {
        if desktop.get(key) == Some(&Value::Bool(false)) {
            keys.push(format!("{edge} false"));
        }
    }
    if keys.is_empty() {
        String::new()
    } else {
        format!("    inner-edge-push {{ {}; }}\n", keys.join("; "))
    }
}
pub(crate) fn stack_overlay(delay_ms: u64, inner_edge_push: &str) -> String {
    let delay_ms = delay_ms.min(800);
    let stack_actions = STACK_ACTIONS
        .strip_prefix("binds {\n")
        .and_then(|text| text.strip_suffix("}\n"))
        .unwrap_or(STACK_ACTIONS);
    format!(
        "include \"config.kdl\"\n\n// Generated offline for lamella; native feature flags default on.\nbinds {{\n{stack_actions}{SCRATCHPAD_PIN_ACTIONS}    Super+Ctrl+Shift+Q repeat=false hotkey-overlay-title=\"Nacre:force-close\" {{ force-close-window; }}\n    Super+Alt+H repeat=false hotkey-overlay-title=\"Nacre:restore-current\" {{ restore-current-workspace-hidden-windows; }}\n}}\n{PINNED_WINDOW_RULES}{}",
        edge_trigger_config(delay_ms, inner_edge_push)
    )
}

pub(crate) fn native_unsupported_report(text: &str) -> Result<String> {
    let mut document: Value = serde_json::from_str(text)
        .map_err(|error| invalid(format!("Invalid niri unsupported report: {error}")))?;
    let rows = document["unsupported"]
        .as_array_mut()
        .ok_or_else(|| invalid("Invalid niri unsupported report rows"))?;
    for row in rows {
        let id = row["id"].as_str().unwrap_or("");
        let capability = if row["source"] == "hypr/conf/keybinding.lua" {
            match id {
                "SUPER + H" => Some("scratchpad"),
                "SUPER + SHIFT + H" | "SUPER + ALT + H" => Some("window_restore"),
                "SUPER + P" => Some("window_pinning"),
                "SUPER + CTRL + SHIFT + Q" => Some("force_close"),
                _ => None,
            }
        } else if row["source"] == "hypr/conf/nacre.lua"
            && row["kind"] == "window-rule"
            && [
                "nacre-audio-mixer",
                "nacre-share-picker",
                "nacre-picture-in-picture",
            ]
            .contains(&id)
        {
            Some("window_pinning")
        } else {
            None
        };
        if let Some(capability) = capability {
            row["stockNiriUnsupported"] = json!(true);
            row["nacreNiriCapability"] = json!(capability);
            if capability == "force_close" {
                row["nacreNiriLimitation"] = json!("Disconnects the owning Wayland client and its sibling windows; X11 clients are unsupported");
            }
        }
    }
    serde_json::to_string_pretty(&document)
        .map(|value| value + "\n")
        .map_err(|error| invalid(error.to_string()))
}
fn edge_trigger_config(delay_ms: u64, inner_edge_push: &str) -> String {
    format!(
        "edge-triggers {{\n{inner_edge_push}    left {{ action {{ event; }}; dwell-time-ms {delay_ms}; }}\n    right {{ action {{ event; }}; dwell-time-ms {delay_ms}; }}\n    top {{ action {{ event; }}; dwell-time-ms {delay_ms}; }}\n    bottom {{ action {{ event; }}; dwell-time-ms {delay_ms}; }}\n}}\n"
    )
}
fn shell_quote(text: &str) -> String {
    if !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c))
    {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\"'\"'"))
    }
}
pub(super) fn action_command(name: &str, arguments: &[String]) -> String {
    let args = std::iter::once(name.to_owned())
        .chain(arguments.iter().map(|s| shell_quote(s)))
        .collect::<Vec<_>>()
        .join(" ");
    format!("exec env NACRE_COMPOSITOR=niri \"${{NACRE_COMPOSITOR_TOOLS:-$HOME/.local/share/nacre/shell/tools}}/nacre-helper\" compositor action {args}")
}
pub(super) fn workspace_args(value: &Value) -> Result<Vec<String>> {
    match value["kind"].as_str() {
        Some("number") => {
            let number = member(value, "number")?;
            if !number.as_u64().is_some_and(|n| (1..=255).contains(&n)) {
                return Err(invalid("Invalid workspace index"));
            }
            Ok(vec!["--workspace".into(), python_text(number)])
        }
        Some("relative") => {
            let offset = member(value, "offset")?;
            if !offset.as_i64().is_some_and(|n| n == 1 || n == -1) {
                return Err(invalid("Invalid relative workspace step"));
            }
            Ok(vec![
                "--workspace".into(),
                crate::json::encode(&json!({"relative":offset}))
                    .map_err(|e| invalid(e.to_string()))?,
            ])
        }
        Some("name") => Ok(vec![
            "--workspace".into(),
            python_text(member(value, "name")?),
        ]),
        _ => Err(unsupported(
            "Niri has no Hyprland special/scratchpad workspaces",
        )),
    }
}
pub(super) fn binding(row: &Value) -> Result<String> {
    let action = member(row, "action")?
        .as_str()
        .ok_or_else(|| invalid("Invalid compositor action"))?;
    let empty = json!({});
    let params = row.get("parameters").unwrap_or(&empty);
    let options = row.get("options").unwrap_or(&empty);
    if options.get("mouse").is_some_and(truthy) {
        return Err(unsupported(
            "Keep niri's native move/resize gestures; no pointer-hook substitution",
        ));
    }
    if [
        "window.pin",
        "window.pseudo",
        "layout.toggle-split",
        "workspace.scratchpad",
        "keymap.switch",
        "panel.drag.begin",
        "panel.drag.finish",
    ]
    .contains(&action)
        || row.get("keymap").is_some_and(truthy)
    {
        return Err(unsupported(format!(
            "No equivalent niri capability for {action}"
        )));
    }
    if options.get("non_consuming").is_some_and(truthy) {
        return Err(unsupported(
            "Niri bindings consume input; non-consuming hooks are unsupported",
        ));
    }
    if action == "application.launch" {
        let command = member(params, "command")?;
        let description = options
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        match description{
            "Nacre:close"=>return Ok(action_command("close_window",&[])),"Nacre:overview"=>return Ok("niri msg action toggle-overview".into()),"Nacre:screenshot"=>return Ok("g=$(slurp) || exit 0; grim -g \"$g\" - | wl-copy --type image/png && notify-send -a \"Nacre Capture\" -i nacre-notifications \"Screenshot\" \"Copied to clipboard\"".into()),
            "Nacre:save-screenshot"=>return Ok("mkdir -p \"$HOME/Pictures/Screenshots\" && niri msg action screenshot-screen --show-pointer false --path \"$HOME/Pictures/Screenshots/screenshot_$(date +%Y%m%d_%H%M%S_%N).png\"".into()),
            _=>{}
        }
        if [
            "Nacre:put-away",
            "Nacre:restore",
            "Nacre:restore-all",
            "Nacre:force-close",
            "Nacre:hide",
            "Nacre:unhide",
        ]
        .contains(&description)
            || command
                .as_str()
                .is_some_and(|s| s.contains("/window-minimize.sh"))
        {
            return Err(unsupported(
                "Hyprland hide/trash/force-kill operation is not available",
            ));
        }
        return command
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| invalid("Invalid launch command"));
    }
    if action.starts_with("group.") {
        let name = match action {
            "group.toggle" => "toggle-column-tabbed-display",
            "group.previous" => "focus-window-up-or-bottom",
            "group.next" => "focus-window-down-or-top",
            _ => return Err(missing(action)),
        };
        return Ok(format!("niri msg action {name}"));
    }
    if action == "window.cycle" {
        return Ok(action_command(
            "cycle_window",
            &[
                "--direction".into(),
                if truthy(member(params, "next")?) {
                    "next"
                } else {
                    "previous"
                }
                .into(),
            ],
        ));
    }
    if action == "shell.shortcut" {
        // N0048: the shipped contract has no niri `shell.shortcut` (Hyprland uses a
        // global shortcut); this QML-only `qs ipc` form is a documented fallback.
        // Expiry: delete in the Group F QML deletion pass.
        let name = member(params, "name")?
            .as_str()
            .ok_or_else(|| invalid("Invalid shortcut name"))?;
        let name = shell_quote(name);
        return Ok(format!("if [ -n \"${{NACRE_QS_CONFIG:-}}\" ]; then exec \"${{NACRE_QS_BIN:-$HOME/.local/share/nacre/shell/bin/qs}}\" -p \"$NACRE_QS_CONFIG\" ipc call nacreCompositor shortcut {name}; else exec \"${{NACRE_QS_BIN:-$HOME/.local/share/nacre/shell/bin/qs}}\" -c nacre ipc call nacreCompositor shortcut {name}; fi"));
    }
    let (operation, args) = match action {
        "compositor.reload" => ("reload", vec![]),
        "window.close" => ("close_window", vec![]),
        "workspace.switch" => (
            "switch_workspace",
            workspace_args(member(params, "workspace")?)?,
        ),
        "window.move" if params.get("workspace").is_some() => {
            ("move_window", workspace_args(member(params, "workspace")?)?)
        }
        "window.move" => (
            "move_direction",
            vec![
                "--direction".into(),
                python_text(member(params, "direction")?),
            ],
        ),
        "window.focus-direction" => (
            "focus_direction",
            vec![
                "--direction".into(),
                python_text(member(params, "direction")?),
            ],
        ),
        "window.fullscreen" => (
            "fullscreen_window",
            vec!["--mode".into(), python_text(member(params, "mode")?)],
        ),
        "window.floating" => (
            "float_window",
            vec!["--action".into(), python_text(member(params, "action")?)],
        ),
        "window.resize" => (
            "resize_window",
            vec![
                "--width".into(),
                python_text(member(params, "x")?),
                "--height".into(),
                python_text(member(params, "y")?),
                "--relative".into(),
                params.get("relative").is_some_and(truthy).to_string(),
            ],
        ),
        _ => {
            return Err(unsupported(format!(
                "No equivalent niri action for {action}"
            )))
        }
    };
    Ok(action_command(operation, &args))
}
pub(super) fn rule(row: &Value) -> Result<String> {
    let empty = json!({});
    let selectors = row
        .get("selector")
        .unwrap_or(&empty)
        .as_object()
        .ok_or_else(|| invalid("Invalid window selector"))?;
    if selectors
        .keys()
        .any(|key| !["app_id_regex", "title_regex"].contains(&key.as_str()))
    {
        return Err(unsupported("No matching window selector on niri"));
    }
    let effects = row
        .get("effects")
        .unwrap_or(&empty)
        .as_object()
        .ok_or_else(|| invalid("Unknown window rule effect"))?;
    if effects.keys().any(|key| {
        ![
            "floating",
            "centered",
            "pinned",
            "size",
            "workspace",
            "corner_radius",
            "client_border",
            "focused",
            "floating_position",
        ]
        .contains(&key.as_str())
    }) {
        return Err(invalid("Unknown window rule effect"));
    }
    let mut parts = vec!["window-rule {".to_owned()];
    if !selectors.is_empty() {
        let values = selectors
            .iter()
            .map(|(key, value)| {
                Ok(format!(
                    "{}={}",
                    if key == "app_id_regex" {
                        "app-id"
                    } else {
                        "title"
                    },
                    quoted(value)?
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        parts.push("    match ".to_owned() + &values.join(" "));
    }
    if let Some(floating) = effects.get("floating") {
        if !floating.is_boolean() {
            return Err(invalid("Invalid floating rule"));
        }
        parts.push(format!("    open-floating {floating}"));
    }
    if let Some(focused) = effects.get("focused") {
        if !focused.is_boolean() {
            return Err(invalid("Invalid focused rule"));
        }
        parts.push(format!("    open-focused {focused}"));
    }
    if let Some(position) = effects.get("floating_position") {
        parts.push(format!("    {}", floating_position(position)?));
    }
    if let Some(radius) = effects.get("corner_radius") {
        if !nonnegative(radius) {
            return Err(invalid("Corner radius must be a nonnegative integer"));
        }
        parts.push(format!("    geometry-corner-radius {radius}"));
        parts.push("    clip-to-geometry true".into());
    }
    if let Some(border) = effects.get("client_border") {
        if !border.is_boolean() {
            return Err(invalid("Client border must be a boolean"));
        }
        if border == true {
            parts.extend(
                [
                    "    border { off; }",
                    "    focus-ring { off; }",
                    "    shadow { off; }",
                ]
                .map(str::to_owned),
            );
        }
    }
    if let Some(workspace) = effects.get("workspace") {
        let target = member(workspace, "target")?;
        if target["kind"] != "name" {
            return Err(unsupported(
                "Niri initial window routes require a named workspace, not a changing index",
            ));
        }
        parts.push(format!(
            "    open-on-workspace {}",
            quoted(member(target, "name")?)?
        ));
    }
    if let Some(size) = effects.get("size") {
        let dimensions = if let Some(text) = size.as_str() {
            text.split_whitespace()
                .map(|s| json!(s))
                .collect::<Vec<_>>()
        } else {
            size.as_array()
                .cloned()
                .ok_or_else(|| invalid("Invalid window size rule"))?
        };
        if dimensions.len() != 2 {
            return Err(invalid("Invalid window size rule"));
        }
        for (key, dimension, axis) in [
            ("default-column-width", &dimensions[0], "w"),
            ("default-window-height", &dimensions[1], "h"),
        ] {
            let dimension = python_text(dimension);
            let regex = |pattern: &str| {
                regex::Regex::new(pattern)
                    .map(|r| r.is_match(&dimension))
                    .map_err(|e| invalid(e.to_string()))
            };
            let value = if regex(r"\A[1-9]\d*\z")? {
                format!("fixed {dimension}")
            } else if regex(r"\A(?:\d+(?:\.\d+)?)%\z")? {
                let number = dimension[..dimension.len() - 1]
                    .parse::<f64>()
                    .map_err(|_| invalid("Invalid size proportion"))?
                    / 100.0;
                format!("proportion {}", json!(number))
            } else if regex(&format!(r"\Amonitor_{axis}\*(?:\d+(?:\.\d+)?)\z"))? {
                format!(
                    "proportion {}",
                    dimension
                        .split_once('*')
                        .ok_or_else(|| invalid("Invalid size expression"))?
                        .1
                )
            } else {
                return Err(unsupported(format!(
                    "Unmapped size expression: {dimension}"
                )));
            };
            parts.push(format!("    {key} {{ {value}; }}"));
        }
    }
    parts.push("}".into());
    Ok(parts.join("\n"))
}
pub(super) fn render(contract: &Value) -> Result<Value> {
    if !contract.is_object()
        || !(contract["version"] == 1
            || contract["version"] == true
            || contract["version"].as_f64() == Some(1.0))
        || !contract["outputs"].is_object()
    {
        return Err(invalid("Invalid compositor contract"));
    }
    let mut binds = Vec::new();
    let mut rules = Vec::new();
    let mut unsupported_rows = Vec::new();
    let mut seen = HashSet::new();
    for (source, rows) in contract["outputs"]
        .as_object()
        .ok_or_else(|| invalid("Invalid compositor contract"))?
    {
        for row in rows
            .as_array()
            .ok_or_else(|| invalid("Invalid compositor declarations"))?
        {
            if !row.is_object() || row.get("kind").is_none() {
                return Err(invalid("Invalid compositor declaration"));
            }
            let kind = row["kind"]
                .as_str()
                .ok_or_else(|| invalid("Unknown compositor declaration kind"))?;
            let result: Result<()> = (|| {
                match kind {
                    "binding" => {
                        let command = binding(row)?;
                        let key = keys(member(row, "keys")?)?;
                        if !seen.insert(key.clone()) {
                            return Err(invalid(format!("Repeated niri binding: {key}")));
                        }
                        let empty = json!({});
                        let options = row.get("options").unwrap_or(&empty);
                        let mut flags = vec![format!(
                            "repeat={}",
                            options.get("repeating").is_some_and(truthy)
                        )];
                        let mut body = launch(&command)?;
                        if row["action"] == "window.focus-direction"
                            && row["parameters"]["direction"]
                                .as_str()
                                .is_some_and(|v| ["left", "right"].contains(&v))
                        {
                            body = format!(
                                "focus-column-{}",
                                row["parameters"]["direction"]
                                    .as_str()
                                    .ok_or_else(|| invalid("Invalid direction"))?
                            );
                            flags.push("cooldown-ms=120".into());
                        }
                        if options.get("locked").is_some_and(truthy) {
                            flags.push("allow-when-locked=true".into());
                        }
                        if let Some(description) = options.get("description").filter(|v| truthy(v))
                        {
                            flags.push(format!("hotkey-overlay-title={}", quoted(description)?));
                        }
                        binds.push(format!("    {key} {} {{ {body}; }}", flags.join(" ")));
                    }
                    "window-rule" => {
                        rules.push(rule(row)?);
                        let mut differing: Vec<String> = Vec::new();
                        let effects = &row["effects"];
                        if effects.get("pinned").is_some() {
                            differing.push("pinned".into());
                        }
                        if effects.get("centered") == Some(&json!(false)) {
                            differing
                                .push("centered=false (niri centers new floating windows)".into());
                        }
                        if let Some(size) = effects.get("size") {
                            let text = python_text(size);
                            if text.contains('%') || text.contains("monitor_") {
                                differing.push("size proportions use niri's working area".into());
                            }
                        }
                        if !differing.is_empty() {
                            unsupported_rows.push(json!({"source":source,"kind":kind,"id":row.get("id").cloned().unwrap_or(json!("")),"reason":format!("Unmapped window effects: {}",differing.join(", "))}));
                        }
                    }
                    "layer-rule" if row["backend"].get("niri").is_some_and(truthy) => {
                        let effect = &row["backend"]["niri"];
                        if fields(effect, &["blur", "namespace_regex"], &[]).is_err()
                            || !effect.get("blur").is_some_and(Value::is_boolean)
                        {
                            return Err(invalid("Invalid niri layer effect"));
                        }
                        let namespace = effect
                            .get("namespace_regex")
                            .unwrap_or(member(&row["selector"], "namespace_regex")?);
                        rules.push(format!("layer-rule {{\n    match namespace={}\n    background-effect {{ blur {}; }}\n}}",quoted(namespace)?,effect["blur"]));
                    }
                    "extension" | "layer-rule" | "backend-config" | "unbind" | "event" => {
                        return Err(unsupported(format!(
                            "Backend-specific {kind} is not emitted for niri"
                        )))
                    }
                    _ => return Err(invalid("Unknown compositor declaration kind")),
                }
                Ok(())
            })();
            if let Err(error) = result {
                if error.kind != "NotImplementedError" {
                    return Err(error);
                }
                unsupported_rows.push(json!({"source":source,"kind":kind,"id":row.get("id").cloned().unwrap_or_else(||row.get("keys").cloned().unwrap_or(json!(""))),"reason":error.message}));
            }
        }
    }
    let header="// Generated from compositor-contract.json; edit the neutral source.\n// Include before user bindings/rules so user-owned choices take precedence.\n";
    let unsupported =
        serde_json::to_string_pretty(&json!({"backend":"niri","unsupported":unsupported_rows}))
            .map_err(|e| invalid(e.to_string()))?
            + "\n";
    let mut outputs = Map::new();
    outputs.insert(
        NIRI_OUTPUTS[0].into(),
        json!(format!("{header}binds {{\n{}\n}}\n", binds.join("\n"))),
    );
    outputs.insert(
        NIRI_OUTPUTS[1].into(),
        json!(format!("{header}{}\n", rules.join("\n\n"))),
    );
    outputs.insert(NIRI_OUTPUTS[2].into(), json!(unsupported));
    Ok(Value::Object(outputs))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_ui_bindings_use_literal_argv_and_legacy_commands_keep_their_shell() -> Result<()> {
        assert_eq!(
            launch("nacrectl ui nacre launcher ''")?,
            r#"spawn "nacrectl" "ui" "nacre" "launcher" """#
        );
        assert_eq!(
            launch("nacrectl ui nacre launcher '$(touch forbidden);$HOME'")?,
            r#"spawn "nacrectl" "ui" "nacre" "launcher" "$(touch forbidden);$HOME""#
        );
        assert_eq!(launch("printf fixture")?, r#"spawn-sh "printf fixture""#);
        for action in [
            "toggle-column-tabbed-display",
            "focus-window-up-or-bottom",
            "focus-window-down-or-top",
        ] {
            assert_eq!(
                launch(&format!("niri msg action {action}"))?,
                action.to_owned()
            );
        }
        for (command, action) in [
            (action_command("close_window", &[]), "close-window"),
            (
                action_command("fullscreen_window", &["--mode".into(), "fullscreen".into()]),
                "fullscreen-window",
            ),
            (
                action_command("fullscreen_window", &["--mode".into(), "maximized".into()]),
                "maximize-window-to-edges",
            ),
            (
                action_command("float_window", &["--action".into(), "toggle".into()]),
                "toggle-window-floating",
            ),
        ] {
            assert_eq!(launch(&command)?, action);
        }
        assert!(launch("nacrectl ui nacre").is_err());
        assert!(launch("nacrectl ui nacre launcher '").is_err());
        Ok(())
    }
    fn panel_rule(effects: Value) -> Value {
        json!({"kind":"window-rule","id":"panel","selector":{"app_id_regex":"^nacre-chat$"},"effects":effects})
    }
    #[test]
    fn focused_opens_the_window_focused_and_must_be_a_boolean() -> Result<()> {
        assert_eq!(
            rule(&panel_rule(json!({"focused":true})))?,
            "window-rule {\n    match app-id=\"^nacre-chat$\"\n    open-focused true\n}"
        );
        assert!(rule(&panel_rule(json!({"focused":false})))?.contains("open-focused false"));
        assert!(rule(&panel_rule(json!({"focused":"true"}))).is_err());
        Ok(())
    }
    #[test]
    fn floating_position_places_the_window_on_a_working_area_edge() -> Result<()> {
        assert_eq!(
            rule(&panel_rule(json!({"floating":true,"focused":true,
                "floating_position":{"x":0,"y":0,"relative_to":"left"}})))?,
            "window-rule {\n    match app-id=\"^nacre-chat$\"\n    open-floating true\n    open-focused true\n    default-floating-position x=0 y=0 relative-to=\"left\"\n}"
        );
        for bad in [
            json!({"x":0,"y":0}),
            json!({"x":0,"y":0,"relative_to":"middle"}),
            json!({"x":"0","y":0,"relative_to":"left"}),
            json!({"x":0,"y":0.5,"relative_to":"left"}),
            json!({"x":0,"y":0,"relative_to":"left","size":1}),
            json!("left"),
        ] {
            let error = rule(&panel_rule(json!({"floating_position":bad}))).unwrap_err();
            assert_eq!(error.message, "Invalid floating position", "{bad}");
        }
        Ok(())
    }
}
