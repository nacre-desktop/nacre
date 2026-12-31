//! Which terminal windows run an AI chat, so the bar can show them as one.
use serde_json::{json, Value};
use std::{cell::RefCell, collections::HashMap, path::Path};

/// Terminals by app id, lower case. The rest are never looked into.
const TERMINALS: [&str; 9] = [
    "kitty",
    "foot",
    "footclient",
    "alacritty",
    "ghostty",
    "com.mitchellh.ghostty",
    "org.wezfurlong.wezterm",
    "org.kde.konsole",
    "xterm",
];

thread_local! {
    /// Process to the title it was last checked at, and the answer.
    static SEEN: RefCell<HashMap<i64, (String, bool)>> = RefCell::default();
}

/// A program that starts or ends in a terminal changes its title. A spinner in front of the title is not a change.
fn settled(title: &str) -> &str {
    title.trim_start_matches(|c: char| !c.is_alphanumeric())
}

/// Adds `aiChat: true` to each terminal window that runs Claude or Codex.
pub fn mark(topic: &mut Value) {
    let uid = nix::unistd::getuid().as_raw();
    SEEN.with(|seen| {
        mark_with(topic, &mut seen.borrow_mut(), |pid| {
            crate::window_chat_title::runs_agent(pid, Path::new("/proc"), uid)
        });
    });
}

fn mark_with(
    topic: &mut Value,
    seen: &mut HashMap<i64, (String, bool)>,
    runs: impl Fn(i64) -> bool,
) {
    let Some(windows) = topic["windows"].as_object_mut() else {
        return;
    };
    let mut owned: HashMap<i64, usize> = HashMap::new();
    for pid in windows.values().filter_map(|w| w["pid"].as_i64()) {
        *owned.entry(pid).or_default() += 1;
    }
    let mut kept = HashMap::new();
    for window in windows.values_mut() {
        let app = window["appId"].as_str().unwrap_or_default().to_lowercase();
        let pid = window["pid"].as_i64().unwrap_or_default();
        // One process with several windows does not say which of them runs the chat.
        if pid <= 0 || !TERMINALS.contains(&app.as_str()) || owned[&pid] > 1 {
            continue;
        }
        let title = settled(window["title"].as_str().unwrap_or_default());
        let (title, chat) = match seen.remove(&pid) {
            Some(known) if known.0 == title => known,
            _ => (title.to_owned(), runs(pid)),
        };
        if chat {
            window["aiChat"] = json!(true);
        }
        kept.insert(pid, (title, chat));
    }
    *seen = kept;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminals_that_run_an_agent_are_marked_and_checked_once_per_title() {
        let topic = |title: &str| {
            json!({"windows":{
                "a":{"appId":"kitty","pid":10,"title":title},
                "b":{"appId":"foot","pid":11,"title":"~"},
                "c":{"appId":"firefox","pid":12,"title":"claude"},
                "d":{"appId":"kitty","pid":13,"title":"one"},
                "e":{"appId":"kitty","pid":13,"title":"two"}}})
        };
        let mut seen = HashMap::new();
        let asked = RefCell::new(Vec::new());
        let runs = |pid| {
            asked.borrow_mut().push(pid);
            pid != 11
        };
        let mut first = topic("\u{2733} Fix the bar");
        mark_with(&mut first, &mut seen, runs);
        assert_eq!(first["windows"]["a"]["aiChat"], true);
        for other in ["b", "c", "d", "e"] {
            assert!(first["windows"][other].get("aiChat").is_none(), "{other}");
        }
        assert_eq!(asked.take(), [10, 11]);
        // Another spinner frame asks nothing; another title asks again.
        let mut spun = topic("\u{2802} Fix the bar");
        mark_with(&mut spun, &mut seen, runs);
        assert_eq!(spun["windows"]["a"]["aiChat"], true);
        assert!(asked.take().is_empty());
        mark_with(&mut topic("~"), &mut seen, runs);
        assert_eq!(asked.take(), [10]);
        // A closed window is forgotten.
        mark_with(&mut json!({"windows":{}}), &mut seen, runs);
        assert!(seen.is_empty());
    }
}
