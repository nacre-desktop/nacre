//! Semantic compositor and session actions exposed to independent shells.
use super::hub::{failure, Shared};
use nacre_protocol::{
    shell_actions::{
        is_automatic_stack_name, stack_name, SessionAction, SessionRequest, StackAction,
        StackOperation, WindowFocus, WorkspaceActivate, WorkspaceDirection, WorkspaceScroll,
        WorkspaceTarget,
    },
    ErrorCode, Failure, Method,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::Duration};

fn invalid() -> Failure {
    failure(ErrorCode::Validation, "Invalid shell action", false).dispatch_state(false)
}
fn unavailable() -> Failure {
    failure(ErrorCode::Unavailable, "Compositor is unavailable", true).dispatch_state(false)
}
fn action_error() -> Failure {
    failure(
        ErrorCode::Io,
        "Desktop action failed; it may already have completed",
        false,
    )
    .dispatch_state(true)
}
fn confirmation_required(action: &SessionAction) -> bool {
    *action != SessionAction::Lock
}
fn confirm(request: &SessionRequest) -> Result<(), Failure> {
    if confirmation_required(&request.action) && !request.confirmed {
        Err(failure(
            ErrorCode::PermissionDenied,
            "Confirmation required for this session action",
            false,
        )
        .dispatch_state(false))
    } else {
        Ok(())
    }
}

pub fn methods() -> BTreeMap<String, Method> {
    nacre_protocol::shell_actions::methods()
}

pub fn available_methods(hub: &super::hub::Hub) -> BTreeMap<String, Method> {
    if hub.safe
        || hub.compositor.is_none()
        || hub
            .snapshot_ref("compositor")
            .is_none_or(|topic| topic["available"] != true)
    {
        BTreeMap::new()
    } else {
        let mut methods = methods();
        if hub.snapshot_ref("compositor").is_none_or(|topic| {
            topic["backend"] != "niri" || topic["capabilities"]["workspaceStacks"] != true
        }) {
            methods.remove("stack.action");
        }
        methods
    }
}

fn output<'a>(snapshot: &'a Value, output: &str) -> Result<&'a Value, Failure> {
    snapshot["outputs"][output]
        .as_object()
        .map(|_| &snapshot["outputs"][output])
        .ok_or_else(invalid)
}
fn workspace<'a>(
    snapshot: &'a Value,
    output_id: &str,
    workspace_id: &str,
) -> Result<&'a Value, Failure> {
    let _ = output(snapshot, output_id)?;
    snapshot["workspaces"][workspace_id]
        .as_object()
        .filter(|row| row["outputId"] == output_id)
        .map(|_| &snapshot["workspaces"][workspace_id])
        .ok_or_else(invalid)
}
/// The window's own output and native target; an optional `output` must match it.
fn window(snapshot: &Value, request: &WindowFocus) -> Result<(String, Value), Failure> {
    let row = snapshot["windows"][&request.window]
        .as_object()
        .map(|_| &snapshot["windows"][&request.window])
        .ok_or_else(invalid)?;
    let owner = row["outputId"].as_str().ok_or_else(invalid)?;
    if request
        .output
        .as_deref()
        .is_some_and(|guard| guard != owner)
    {
        return Err(invalid());
    }
    let _ = output(snapshot, owner)?;
    let target = row
        .get("nativeId")
        .filter(|id| !id.is_null())
        .or_else(|| row.get("windowId"))
        .or_else(|| row.get("address"))
        .or_else(|| row.get("id"))
        .cloned()
        .unwrap_or_else(|| json!(request.window));
    Ok((owner.to_owned(), target))
}
/// The new name of a stack, or none when it keeps the one it has.
fn renamed_stack(stacks: &Value, row: &Value, wanted: Option<&str>) -> Option<String> {
    let old = row["name"].as_str().filter(|name| !name.trim().is_empty());
    let wanted = wanted
        .map(str::trim)
        .filter(|name| !name.is_empty() && !is_automatic_stack_name(name));
    if wanted.is_none() && old.is_none_or(is_automatic_stack_name)
        || wanted.is_some() && wanted == old
    {
        return None;
    }
    let others = stacks.as_array().into_iter().flatten();
    let others = others.filter(|other| other["id"] != row["id"]);
    Some(stack_name(
        wanted,
        others.filter_map(|other| other["name"].as_str()),
    ))
}
fn native(value: &Value) -> Value {
    value
        .get("nativeId")
        .filter(|id| !id.is_null())
        .cloned()
        .unwrap_or_else(|| value["id"].clone())
}

pub async fn compositor(hub: Shared, method: &str, params: Value) -> Result<Value, Failure> {
    static STACK_ACTIONS: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    let _stack_action_guard = if method == "stack.action" {
        Some(
            STACK_ACTIONS
                .get_or_init(|| tokio::sync::Mutex::new(()))
                .lock()
                .await,
        )
    } else {
        None
    };
    if hub.borrow().safe {
        return Err(failure(
            ErrorCode::PermissionDenied,
            "Compositor actions are disabled in safe mode",
            false,
        )
        .dispatch_state(false));
    }
    let control = hub.borrow().compositor.clone().ok_or_else(unavailable)?;
    let snapshot = hub
        .borrow()
        .snapshot("compositor")
        .ok_or_else(unavailable)?;
    if snapshot["available"] != true {
        return Err(unavailable());
    }
    let result = match method {
        "workspace.activate" => {
            let request: WorkspaceActivate =
                serde_json::from_value(params).map_err(|_| invalid())?;
            request.validate()?;
            let (kind, target) = match request.workspace {
                WorkspaceTarget::Opaque(workspace_id) => {
                    let row = workspace(&snapshot, &request.output, &workspace_id)?;
                    ("workspace", native(row))
                }
                WorkspaceTarget::Index(index) => ("workspace_index", Value::from(index)),
            };
            control
                .scoped_action(kind, request.output, target)
                .await
                .map_err(|_| action_error())?
        }
        "workspace.scroll" => {
            let request: WorkspaceScroll = serde_json::from_value(params).map_err(|_| invalid())?;
            request.validate()?;
            let _ = output(&snapshot, &request.output)?;
            control
                .scoped_action(
                    if request.direction == WorkspaceDirection::Next {
                        "scroll_next"
                    } else {
                        "scroll_prev"
                    },
                    request.output,
                    Value::Null,
                )
                .await
                .map_err(|_| action_error())?
        }
        "window.focus" => {
            let request: WindowFocus = serde_json::from_value(params).map_err(|_| invalid())?;
            request.validate()?;
            let (window_output, target) = window(&snapshot, &request)?;
            control
                .scoped_action("window", window_output, target)
                .await
                .map_err(|_| action_error())?
        }
        "stack.action" => {
            let request: StackAction = serde_json::from_value(params).map_err(|_| invalid())?;
            request.validate()?;
            if snapshot["backend"] != "niri" || snapshot["capabilities"]["workspaceStacks"] != true
            {
                return Err(invalid());
            }
            let _ = output(&snapshot, &request.output)?;
            match &request.action {
                StackOperation::Activate { stack } | StackOperation::Rename { stack, .. } => {
                    if !snapshot["stacks"].as_array().is_some_and(|rows| {
                        rows.iter()
                            .any(|row| row["id"].as_str() == Some(stack.as_str()))
                    }) {
                        return Err(invalid());
                    }
                }
                StackOperation::SetWallpaper { stack } => {
                    if !snapshot["stacks"].as_array().is_some_and(|rows| {
                        rows.iter().any(|row| {
                            row["id"].as_str() == Some(stack.as_str())
                                && row["name"]
                                    .as_str()
                                    .is_some_and(|name| !name.trim().is_empty())
                        })
                    }) {
                        return Err(invalid());
                    }
                }
                StackOperation::SetAccent { stack, .. } => {
                    if !snapshot["stacks"].as_array().is_some_and(|rows| {
                        rows.iter().any(|row| {
                            row["id"].as_str() == Some(stack.as_str())
                                && row["name"]
                                    .as_str()
                                    .is_some_and(|name| !name.trim().is_empty())
                        })
                    }) {
                        return Err(invalid());
                    }
                }
                StackOperation::Create { .. } => {}
            }
            match request.action {
                StackOperation::SetWallpaper { stack } => {
                    let row = snapshot["stacks"]
                        .as_array()
                        .and_then(|rows| {
                            rows.iter()
                                .find(|row| row["id"].as_str() == Some(stack.as_str()))
                        })
                        .ok_or_else(invalid)?;
                    let name = row["name"].as_str().ok_or_else(invalid)?;
                    let wallpaper = hub
                        .borrow()
                        .snapshot(super::active_wallpaper::TOPIC)
                        .and_then(|data| {
                            serde_json::from_value::<nacre_protocol::wallpaper::WallpaperActive>(
                                data,
                            )
                            .ok()
                        })
                        .filter(|state| state.available && !state.stale)
                        .and_then(|state| state.outputs.get(&request.output).cloned())
                        .ok_or_else(unavailable)?;
                    let paths = crate::paths::Paths::environment().map_err(|_| unavailable())?;
                    super::active_wallpaper::set_stack_wallpaper(&hub, &paths, name, &wallpaper)
                        .map_err(|_| action_error())?;
                }
                StackOperation::SetAccent { stack, enabled } => {
                    let row = snapshot["stacks"]
                        .as_array()
                        .and_then(|rows| {
                            rows.iter()
                                .find(|row| row["id"].as_str() == Some(stack.as_str()))
                        })
                        .ok_or_else(invalid)?;
                    let name = row["name"].as_str().ok_or_else(invalid)?;
                    let paths = crate::paths::Paths::environment().map_err(|_| unavailable())?;
                    super::active_wallpaper::set_stack_accent(&hub, &paths, name, enabled)
                        .map_err(|_| action_error())?;
                }
                StackOperation::Rename { stack, name } => {
                    let row = snapshot["stacks"]
                        .as_array()
                        .and_then(|rows| {
                            rows.iter()
                                .find(|row| row["id"].as_str() == Some(stack.as_str()))
                        })
                        .ok_or_else(invalid)?;
                    let paths = crate::paths::Paths::environment().map_err(|_| unavailable())?;
                    let old_name = row["name"]
                        .as_str()
                        .filter(|name| !name.trim().is_empty())
                        .map(str::to_owned);
                    let Some(name) = renamed_stack(&snapshot["stacks"], row, name.as_deref())
                    else {
                        return Ok(nacre_protocol::shell_actions::success(true));
                    };
                    let previous_profiles = if let Some(old_name) = old_name.as_deref() {
                        Some(
                            super::active_wallpaper::rename_stack_wallpaper(
                                &paths, old_name, &name,
                            )
                            .map_err(|_| action_error())?,
                        )
                    } else {
                        None
                    };
                    if control
                        .stack_action(
                            request.output,
                            StackOperation::Rename {
                                stack,
                                name: Some(name),
                            },
                        )
                        .await
                        .is_err()
                    {
                        if let Some(previous) = previous_profiles.as_ref() {
                            super::active_wallpaper::rollback_stack_wallpapers(
                                &hub, &paths, previous,
                            )
                            .map_err(|_| action_error())?;
                        }
                        return Err(action_error());
                    }
                    if previous_profiles.is_some() {
                        super::active_wallpaper::refresh_stack_wallpapers(&hub, &paths)
                            .map_err(|_| action_error())?;
                    }
                }
                action => {
                    control
                        .stack_action(request.output, action)
                        .await
                        .map_err(|_| action_error())?;
                }
            }
            Value::Null
        }
        _ => return Err(invalid()),
    };
    let _ = result;
    Ok(nacre_protocol::shell_actions::success(true))
}

pub async fn session(hub: Shared, params: Value) -> Result<Value, Failure> {
    let request: SessionRequest = serde_json::from_value(params).map_err(|_| invalid())?;
    request.validate()?;
    if hub.borrow().safe {
        return Err(failure(
            ErrorCode::PermissionDenied,
            "Session actions are disabled in safe mode",
            false,
        )
        .dispatch_state(false));
    }
    confirm(&request)?;
    match request.action {
        SessionAction::Lock => {
            let result = run_command("loginctl", vec!["lock-session".into()]).await?;
            if !result.status.success() {
                return Err(action_error());
            }
        }
        SessionAction::Logout => {
            let control = hub.borrow().compositor.clone().ok_or_else(unavailable)?;
            control
                .with(|backend| {
                    backend
                        .action("logout", &[], &json!({}))
                        .map_err(|_| "Logout failed".into())
                })
                .await
                .map_err(|_| action_error())?;
        }
        action => {
            let command = match action {
                SessionAction::Suspend => "suspend",
                SessionAction::Reboot => "reboot",
                SessionAction::Shutdown => "poweroff",
                _ => return Err(invalid()),
            };
            let result = run_command("systemctl", vec![command.into()]).await?;
            if !result.status.success() {
                return Err(action_error());
            }
        }
    }
    Ok(nacre_protocol::shell_actions::success(true))
}

async fn run_command(
    program: &'static str,
    arguments: Vec<String>,
) -> Result<std::process::Output, Failure> {
    crate::process::offload(move || {
        crate::process::run(program, &arguments, None, Duration::from_secs(10))
    })
    .await
    .map_err(|_| action_error())?
    .map_err(|_| action_error())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_renamed_stack_keeps_its_own_name_apart_from_the_others() {
        let stacks = json!([
            {"id":"niri-stack:1","name":null},
            {"id":"niri-stack:2","name":"Work"},
            {"id":"niri-stack:3","name":"Stack 2"}
        ]);
        let rename = |row: usize, name: Option<&str>| renamed_stack(&stacks, &stacks[row], name);
        assert_eq!(rename(0, Some(" work ")).as_deref(), Some("work 2"));
        assert_eq!(rename(1, Some("Music")).as_deref(), Some("Music"));
        // Without a name of its own it gets a stored one, so that it stays while it is empty.
        assert_eq!(rename(1, None).as_deref(), Some("Stack 3"));
        assert_eq!(rename(1, Some("stack4")).as_deref(), Some("Stack 3"));
        // Nothing to do.
        assert_eq!(rename(1, Some("Work")), None);
        assert_eq!(rename(0, Some("Stack 4")), None);
        assert_eq!(rename(2, Some("")), None);
    }

    #[test]
    fn window_focus_is_output_agnostic_with_an_optional_guard() {
        let state = json!({"outputs":{"A":{},"B":{}},"windows":{"w1":{"id":"w1","windowId":"niri-window:1","outputId":"A"},"w2":{"id":"w2","outputId":null}}});
        let request = |output: Option<&str>, window: &str| WindowFocus {
            output: output.map(Into::into),
            window: window.into(),
        };
        let (owner, target) = window(&state, &request(None, "w1")).unwrap();
        assert_eq!((owner.as_str(), target), ("A", json!("niri-window:1")));
        assert!(window(&state, &request(Some("A"), "w1")).is_ok());
        assert!(window(&state, &request(Some("B"), "w1")).is_err());
        assert!(window(&state, &request(None, "w2")).is_err());
        assert!(window(&state, &request(None, "missing")).is_err());
    }
    #[test]
    fn output_scope_rejects_missing_and_cross_output_entities() {
        let state = json!({"outputs":{"A":{"activeWorkspace":{"id":"w1"}}},"workspaces":{"w1":{"id":"w1","outputId":"A"},"w2":{"id":"w2","outputId":"B"}}});
        assert!(workspace(&state, "A", "w1").is_ok());
        assert!(workspace(&state, "A", "w2").is_err());
        assert!(output(&state, "B").is_err());
        for action in [
            SessionAction::Lock,
            SessionAction::Logout,
            SessionAction::Suspend,
            SessionAction::Reboot,
            SessionAction::Shutdown,
        ] {
            let request = SessionRequest {
                action: action.clone(),
                confirmed: false,
            };
            assert_eq!(confirm(&request).is_ok(), action == SessionAction::Lock);
        }
    }
}
