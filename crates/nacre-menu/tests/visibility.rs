use nacre_menu::{config, context::Context, Result};
use serde_json::{json, Value};

fn context() -> Result<Context> {
    custom("")
}
fn custom(user: &str) -> Result<Context> {
    Context::new(
        config::merge(
            include_str!("../../../nacre/shell-tools/launcher-menu.json"),
            user,
        )?,
        serde_json::from_str(include_str!("../data/defaults.json"))?,
        "en-US",
        0.,
    )
}
fn ids(rows: &[Value]) -> Vec<&str> {
    rows.iter().filter_map(|row| row["id"].as_str()).collect()
}

#[test]
fn optional_rows_and_empty_static_groups_follow_capabilities() -> Result<()> {
    let mut c = context()?;
    for (ai, brain) in [(false, false), (true, false), (false, true), (true, true)] {
        c.snapshot = json!({"capabilities":{"ai":ai,"brain":brain}});
        let rows = c.all_static();
        assert_eq!(ids(&rows).contains(&"actions.assistant"), ai || brain);
        for row in c.rows() {
            if matches!(row["brand"].as_str(), Some("ai" | "brain")) {
                let enabled = if row["brand"] == "ai" { ai } else { brain };
                assert_eq!(ids(&rows).contains(&row["id"].as_str().unwrap()), enabled);
            }
        }
        assert_eq!(
            !c.content("home", "? question", "all", "all")?.is_empty(),
            ai
        );
    }
    // The rule works for custom groups too; it does not depend on a Nacre group ID.
    c.catalog = json!({"rows":[{"id":"custom","kind":"group"},
        {"id":"custom.ai","kind":"action","brand":"ai"}]});
    c.snapshot = json!({"capabilities":{"ai":false}});
    assert!(c.all_static().is_empty());
    Ok(())
}

#[test]
fn empty_prefix_scopes_show_useful_defaults_and_keep_optional_gates() -> Result<()> {
    let mut c = context()?;
    c.snapshot = json!({"capabilities":{"ai":true,"brain":true}});
    c.can_ask = true;
    let ai = c.content("home", "?", "all", "all")?;
    assert!(ai.iter().any(|row| row["value"] == "new"));
    assert!(ai.iter().any(|row| row["value"] == "resume"));
    assert!(ai.iter().any(|row| row["value"] == "load"));
    assert!(ai
        .iter()
        .any(|row| row["operation"] == "scope" && row["value"] == "? "));
    c.snapshot["capabilities"]["ai"] = json!(false);
    assert!(c.content("home", "?", "all", "all")?.is_empty());

    c.snapshot["capabilities"]["brain"] = json!(true);
    assert!(!c.content("home", "#", "all", "all")?.is_empty());
    c.snapshot["capabilities"]["brain"] = json!(false);
    assert!(c.content("home", "#", "all", "all")?.is_empty());
    Ok(())
}

#[test]
fn backend_rows_are_hidden_instead_of_disabled() -> Result<()> {
    let mut c = context()?;
    for backend in ["niri", "hyprland", ""] {
        c.compositor = json!({"backendName":backend});
        let rows = c.all_static();
        for (id, expected) in [
            ("learn.niri", backend == "niri"),
            ("learn.hyprland", backend == "hyprland"),
            ("actions.bring-visitors", backend == "niri"),
        ] {
            assert_eq!(ids(&rows).contains(&id), expected, "{backend}: {id}");
        }
    }
    Ok(())
}

#[test]
fn brain_results_need_both_source_and_capability_and_open_the_absolute_file() -> Result<()> {
    let mut c = context()?;
    c.brain_query = "note".into();
    c.notes = vec![json!({"path":"folder/note.md","file":"/brain/folder/note.md","title":"Note"})];
    for enabled in [false, true] {
        for source in [false, true] {
            c.snapshot = json!({"capabilities":{"brain":enabled}});
            c.source_options["brain"] = json!(source);
            let rows = c.brain_rows("note");
            assert_eq!(rows.len(), usize::from(enabled && source));
            if enabled && source {
                assert_eq!(rows[0]["operation"], "note");
                assert_eq!(rows[0]["value"], "/brain/folder/note.md");
            }
        }
    }
    Ok(())
}

/// A context with one matching row of the page and louder global matches: emoji, an app, catalogue rows.
fn page_context(term: &str) -> Result<Context> {
    let mut c = context()?;
    c.library["themes"] = json!([
        {"id":"bundle:rose-pine","name":"Rosé Pine","bundle":true},
        {"id":"ocean","name":"Ocean"}
    ]);
    c.snapshot["packages"] = json!([
        {"name":"pinentry","version":"1"},
        {"name":"zlib","version":"2"},
        {"name":"firefox","version":"3"}
    ]);
    c.snapshot["webapps"] = json!([{"id":"1","label":"Pinboard","url":"https://marks.example"}]);
    c.visible_apps = vec![std::sync::Arc::new(
        json!({"id":"lone.desktop","name":"Lone Pine"}),
    )];
    c.previews["emojiQuery"] = json!(term);
    c.previews["emojiMatches"] = json!([
        {"value":"🍍","name":"pineapple","aliases":["pine"],"category":"Food"},
        {"value":"🎍","name":"pine decoration","aliases":["pine"],"category":"Objects"}
    ]);
    Ok(c)
}
fn searched(c: &Context, route: &str, query: &str) -> Result<Vec<Value>> {
    let rows = c.indexed_content(route, query, "all", "all")?;
    assert_eq!(
        rows,
        c.content(route, query, "all", "all")?,
        "{route} {query}"
    );
    let mut seen = std::collections::HashSet::new();
    for row in &rows {
        let id = nacre_menu::model::stable(row);
        assert!(seen.insert(id.clone()), "{route} {query}: {id} twice");
    }
    Ok(rows)
}

#[test]
fn a_page_puts_its_own_matches_before_everything_else() -> Result<()> {
    let c = page_context("pine")?;
    let rows = searched(&c, "software.themes", "pine")?;
    assert_eq!(rows[0]["name"], "Rosé Pine");
    // Everything the global search finds follows in its own order, nothing is lost.
    let global = searched(&c, "home", "pine")?;
    let rest: Vec<_> = rows.iter().filter(|r| r["id"] != rows[0]["id"]).collect();
    let others: Vec<_> = global.iter().filter(|r| r["id"] != rows[0]["id"]).collect();
    assert_eq!(rest, others);
    Ok(())
}

#[test]
fn a_page_finds_rows_the_global_search_does_not_have() -> Result<()> {
    let c = page_context("pin")?;
    for (route, query, name) in [
        ("software.installed", "pin", "pinentry"),
        ("software.webapps", "pin", "Pinboard"),
        // An installed program is no install offer.
        ("software.discover", "firefox", "Firefox"),
    ] {
        let rows = searched(&c, route, query)?;
        assert_eq!(rows[0]["name"], name, "{route}");
        let found = |rows: &[Value]| rows.iter().any(|row| row["name"] == name);
        assert!(!found(&searched(&c, "home", query)?), "{route}");
    }
    // A web app's address is its description: found, but not ahead of better matches.
    let rows = searched(&c, "software.webapps", "marks.example")?;
    assert!(rows.iter().any(|row| row["name"] == "Pinboard"));
    Ok(())
}

#[test]
fn a_page_whose_rows_do_not_match_by_name_keeps_the_global_result() -> Result<()> {
    let c = page_context("pine")?;
    let ids =
        |rows: &[Value]| -> Vec<String> { rows.iter().map(nacre_menu::model::stable).collect() };
    // No match at all, and a match only on the page's own name in every row's path.
    for (route, query) in [
        ("software.installed", "pineapple"),
        ("software.themes", "pineapple"),
        ("software.themes", "software"),
        ("style.fonts", "pine"),
    ] {
        assert_eq!(
            ids(&searched(&c, route, query)?),
            ids(&searched(&c, "home", query)?),
            "{route} {query}"
        );
    }
    Ok(())
}

#[test]
fn home_and_apps_search_as_before() -> Result<()> {
    let c = page_context("pine")?;
    for query in ["pine", "pin", "s", "themes", "ocean"] {
        assert_eq!(
            searched(&c, "home", query)?,
            searched(&c, "apps", query)?,
            "{query}"
        );
    }
    Ok(())
}

#[test]
fn a_searched_page_never_shows_old_rows() -> Result<()> {
    let mut c = page_context("pin")?;
    let first = |c: &Context, route: &str, query: &str| -> Result<String> {
        Ok(nacre_menu::text::field(
            &searched(c, route, query)?[0],
            "name",
        ))
    };
    let window = |title: &str| json!({"windows":[{"windowId":"1","title":title,"wmClass":"w"}]});
    // Windows change and installed packages follow the query without a reset of the prepared rows.
    c.compositor = window("Pine window");
    assert_eq!(first(&c, "actions.windows", "pine")?, "Pine window");
    c.compositor = window("Pin board");
    assert_eq!(first(&c, "actions.windows", "pin")?, "Pin board");
    assert_eq!(first(&c, "software.installed", "pin")?, "pinentry");
    assert_eq!(first(&c, "software.installed", "zlib")?, "zlib");
    // Another page, and back after its inputs changed.
    assert_eq!(first(&c, "software.themes", "ocean")?, "Ocean");
    assert_eq!(first(&c, "software.webapps", "pin")?, "Pinboard");
    c.library["themes"] = json!([{"id":"sea","name":"Pin sea"}]);
    c.inputs_changed();
    assert_eq!(first(&c, "software.themes", "pin")?, "Pin sea");
    c.library["themes"] = json!([{"id":"sea","name":"Pink sand"}]);
    c.inputs_changed();
    assert_eq!(first(&c, "software.themes", "pin")?, "Pink sand");
    Ok(())
}

/// SH-1203-14: Wallpapers and Media and audio lost their providers but still list their own rows.
#[test]
fn wallpapers_and_media_pages_still_list_their_static_rows() -> Result<()> {
    let c = context()?;
    for (route, expected) in [
        ("style.wallpapers", vec!["style.wallpapers.next"]),
        (
            "actions.media",
            vec![
                "actions.media.next",
                "actions.media.play-pause",
                "actions.media.previous",
            ],
        ),
    ] {
        let rows = c.content(route, "", "all", "all")?;
        let mut listed = ids(&rows);
        listed.sort_unstable();
        assert_eq!(listed, expected, "{route}");
    }
    Ok(())
}

/// SH-1203-14: user menus may still name a retired provider; the page opens empty and a favourite
/// under it keeps Home working.
#[test]
fn a_user_group_with_a_retired_provider_opens_empty() -> Result<()> {
    for provider in ["wifi", "bluetooth", "audio", "wallpapers", "accents"] {
        let user = json!({"version":1,"entries":[{"id":"setup.mine","kind":"group","label":"Mine","provider":provider}]});
        let mut c = custom(&user.to_string())?;
        assert!(
            c.rows().iter().any(|row| row["id"] == "setup.mine"),
            "{provider}"
        );
        assert!(
            c.content("setup.mine", "", "all", "all")?.is_empty(),
            "{provider}"
        );
        c.preferences["favorites"] = json!(["nacre-menu:setup.mine.gone"]);
        c.favorites()?;
        c.content("home", "", "all", "all")?;
    }
    Ok(())
}
