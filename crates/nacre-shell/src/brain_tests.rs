// SPDX-License-Identifier: GPL-3.0-only
//! N0217 Brain app: view models per screen over a synthetic fixture (never the owner's vault),
//! the adapter over a fake worker socket, the reader's markdown-lite and the screen goldens.
use super::*;
use crate::settings_tests::golden;
use bead_test::{Config as HarnessConfig, Harness};
use std::path::Path;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell")
}
/// A fresh private directory under the system temp dir.
fn private_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("n0217-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// ---- synthetic fixture: 3 worlds, 5 areas, 10 notes, 3 loops -------------------------------------

const WORLDS: [(&str, &[&str]); 3] = [
    ("Cooking", &["Bread", "Fermentation"]),
    ("Health", &["Sleep"]),
    ("Tools", &["Rust", "Shell"]),
];
const TITLES: [&str; 10] = [
    "Sourdough starter hydration",
    "Autolyse timing for whole wheat",
    "Kimchi salt ratio",
    "Sleep debt and caffeine half-life",
    "Rust ownership rules",
    "Shell startup order",
    "Baking stone preheat",
    "Lacto-fermented hot sauce",
    "Melatonin timing",
    "Cargo workspace layout",
];

fn note_id(i: usize) -> String {
    format!("note:{i:016x}")
}
fn note_node(i: usize) -> Json {
    let (world, areas) = WORLDS[i % 3];
    json!({"id":note_id(i),"label":TITLES[i],"kind":"note","path":format!("{}/{}.md",world.to_lowercase(),TITLES[i].to_lowercase().replace(' ', "-")),
        "date":format!("2026-11-{:02}",12-i),"worlds":[world],"areas":[areas[i % areas.len()]],"new":i<3})
}
fn brain_summary() -> Json {
    let worlds = WORLDS
        .iter()
        .enumerate()
        .map(|(i, (world, areas))| {
            let count = [4, 3, 3][i];
            json!({"id":world.to_lowercase(),"label":world,"count":count,
                "areas":areas.iter().enumerate().map(|(j,a)| json!({"id":a.to_lowercase(),"label":a,"count":2-j%2})).collect::<Vec<_>>()})
        })
        .collect::<Vec<_>>();
    let mut nodes = WORLDS
        .iter()
        .map(|(world, _)| json!({"id":world.to_lowercase(),"label":world,"kind":"world"}))
        .collect::<Vec<_>>();
    nodes.extend((0..10).map(note_node));
    json!({"nodes":nodes,"links":[],"noteCount":10,"worlds":worlds,"reviewCount":2})
}
fn loops() -> Json {
    json!({"loops":[
        {"id":"loop-1","title":TITLES[0],"text":"Try a 78% hydration bake and compare the crumb","date":"2026-11-10","source":note_id(0),"path":note_node(0)["path"],"worlds":["Cooking"]},
        {"id":"loop-2","text":"Waiting for the sleep tracker export","date":"2026-11-08","source":note_id(3),"path":note_node(3)["path"],"worlds":["Health"]},
        {"id":"loop-3","text":"Which crate owns the shell startup order?","date":"2026-11-07","source":note_id(5),"path":note_node(5)["path"],"worlds":["Tools"]},
    ],"timeline":[]})
}
fn page() -> Json {
    json!({"id":note_id(0),"kind":"note","title":TITLES[0],"page":{"id":note_id(0),"path":note_node(0)["path"],"title":TITLES[0]},
        "world":{"id":"cooking","label":"Cooking"},"area":{"id":"bread","label":"Bread"},
        "intro":"A starter kept at 100% hydration doubles in about six hours at 24 °C.",
        "facts":[{"text":"Feed 1:1:1 twice a day at room temperature.","stale":null,"superseded":null},
                 {"text":"Peak rise comes at four hours in summer.","stale":{"days":40},"superseded":null},
                 {"text":"Use 80% hydration.","stale":null,"superseded":{"date":"2026-10-01","by":[]}}],
        "body":"## Notes\n\nSee [[kimchi-salt-ratio|Kimchi salt ratio]] for the brine maths and **never** skip the autolyse.\n\n- Whole wheat drinks more water.\n- Rye ferments faster.\n<!-- brain:generated:start (x) -->\n## Evidence index\n- [[a]]\n<!-- brain:generated:end -->\n",
        "links":{},"state":"ready"})
}
fn near() -> Json {
    json!({"state":"ready","nodes":[note_node(0),note_node(1),note_node(2),note_node(6)],
        "links":[{"source":note_id(1),"target":note_id(0),"kind":"wiki"},{"source":note_id(6),"target":note_id(0),"kind":"mention"},
                 {"source":note_id(0),"target":note_id(2),"kind":"wiki"},{"source":"cooking","target":note_id(0),"kind":"membership"}]})
}
fn graph_all() -> Json {
    let mut nodes = vec![json!({"id":"cooking","label":"Cooking","kind":"world"})];
    nodes.extend([0, 1, 2, 6].map(note_node));
    json!({"state":"ready","nodes":nodes,"links":[
        {"source":"cooking","target":note_id(0),"kind":"membership"},
        {"source":note_id(1),"target":note_id(0),"kind":"wiki"},
        {"source":note_id(6),"target":note_id(0),"kind":"mention"},
        {"source":note_id(0),"target":note_id(2),"kind":"wiki"},
        {"source":note_id(2),"target":"gone","kind":"wiki"}]})
}
fn graph_world() -> Json {
    let mut nodes = vec![
        json!({"id":"cooking","label":"Cooking","kind":"world"}),
        json!({"id":"area:bread","label":"Bread","kind":"area"}),
    ];
    nodes.extend([0, 1, 6].map(note_node));
    json!({"state":"ready","nodes":nodes,"links":[
        {"source":"cooking","target":"area:bread","kind":"membership"},
        {"source":"area:bread","target":note_id(0),"kind":"membership"},
        {"source":note_id(1),"target":note_id(0),"kind":"wiki"},
        {"source":note_id(6),"target":note_id(0),"kind":"mention"}]})
}
fn search(query: &str) -> Json {
    let results = [0usize, 6, 1]
        .iter()
        .enumerate()
        .map(|(rank, &i)| {
            let mut r = note_node(i);
            r["title"] = r["label"].clone();
            r["rank"] = json!(rank + 1);
            r["snippet"] = json!(format!("…the {query} temperature matters more than the flour; keep the dough at 26 °C and the starter lively…"));
            r["archived"] = json!(false);
            r
        })
        .collect::<Vec<_>>();
    json!({"query":query,"count":3,"results":results,"didYouMean":null})
}
fn fixture() -> BTreeMap<&'static str, Json> {
    BTreeMap::from([
        ("brain:", brain_summary()),
        ("loops:", loops()),
        ("ask:", json!({"enabled":true})),
        ("wiki.page:note:0000000000000000", page()),
        ("graph:note:0000000000000000", near()),
        ("graph:all", graph_all()),
        ("graph:world:Cooking", graph_world()),
        ("search:bread\u{1}", search("bread")),
    ])
}
fn brain() -> Brain {
    Brain::new(None, PathBuf::from("/bin/false")).with_replies(fixture())
}
fn stores(values: &[(&str, Value)]) -> Stores {
    let mut map: BTreeMap<String, Value> = [
        ("brain.screen", "overview"),
        ("brain.query", ""),
        ("brain.world", ""),
        ("brain.note", ""),
        ("brain.note_path", ""),
        ("brain.open", ""),
        ("brain.ask.text", ""),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), Value::Text(v.into())))
    .collect();
    map.insert("brain.history".into(), Value::list(vec![]));
    map.extend(values.iter().map(|(k, v)| (k.to_string(), v.clone())));
    Stores::default().reconcile(&map).unwrap()
}
fn list(model: &BTreeMap<String, Value>, key: &str) -> Vec<Json> {
    match &model[key] {
        Value::List(items) => items.to_vec(),
        other => panic!("{key}: {other:?}"),
    }
}
fn text(model: &BTreeMap<String, Value>, key: &str) -> String {
    match &model[key] {
        Value::Text(t) => t.clone(),
        other => panic!("{key}: {other:?}"),
    }
}
fn t(s: &str) -> Value {
    Value::Text(s.into())
}

// ---- view models -----------------------------------------------------------------------------

#[test]
fn overview_projects_counts_worlds_and_recent_notes() {
    let model = brain().project(&stores(&[]));
    assert_eq!(text(&model, "brain.status"), "ready");
    let counts = &list(&model, "brain.counts")[0];
    assert_eq!(counts, &json!({"notes":10,"worlds":3,"review":2,"loops":3}));
    let worlds = list(&model, "brain.worlds");
    assert_eq!(worlds.len(), 3);
    assert_eq!(worlds[0]["label"], "Cooking");
    assert_eq!(worlds[0]["index"], 1);
    assert_eq!(worlds[0]["areas"][1]["label"], "Fermentation");
    let recent = list(&model, "brain.recent");
    assert_eq!(recent.len(), 8, "capped at {RECENT}");
    assert_eq!(recent[1]["world"], "Health");
    assert_eq!(recent[1]["world_index"], 2);
    assert_eq!(list(&model, "brain.loops")[0]["world_index"], 1);
    let share: f64 = worlds.iter().map(|w| w["share"].as_f64().unwrap()).sum();
    assert!((share - 1.).abs() < 1e-9, "bars add up to 100%: {share}");
    assert_eq!(worlds[0]["share"], 0.4);
}

#[test]
fn loops_carry_the_helper_title_then_the_notes_title() {
    let model = brain().project(&stores(&[]));
    let loops = list(&model, "brain.loops");
    assert_eq!(loops[0]["title"], TITLES[0]);
    assert_eq!(
        loops[1]["title"], TITLES[3],
        "looked up from the brain notes"
    );
}

#[test]
fn the_graph_screen_projects_packed_nodes_and_edges_and_picks_open_notes() {
    let brain = brain();
    let on_graph = |extra: &[(&str, Value)]| {
        let mut v = vec![("brain.screen", t("graph")), ("brain.pick", t(""))];
        v.extend_from_slice(extra);
        stores(&v)
    };
    let model = brain.project(&on_graph(&[]));
    assert_eq!(text(&model, "brain.graph_state"), "ready");
    let nodes = list(&model, "brain.graph_nodes");
    assert_eq!(nodes[0]["rows"].as_array().unwrap().len(), 5);
    assert_eq!(
        nodes[0]["rows"][0],
        json!({"id":0,"label":"Cooking","weight":4,"group":1}),
        "worlds keep a minimum weight and take their own world's colour group"
    );
    let groups = nodes[0]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["group"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(groups, [1, 1, 2, 3, 1], "notes carry their world's index");
    assert_eq!(model["brain.graph_fit"], Value::Number(0.));
    assert_eq!(nodes[0]["rows"][1]["weight"], 4, "a note weighs its degree");
    assert_eq!(nodes[0]["rows"][2]["weight"], 1);
    // Membership stays an edge; the unknown end and nothing else is dropped.
    let edges = list(&model, "brain.graph_edges");
    let ends = edges[0]["rows"].as_str().unwrap().split(' ').count();
    assert_eq!(ends, 4 * 2, "each link is a pair of node positions");
    assert!(list(&brain.project(&stores(&[])), "brain.graph_nodes").is_empty());
    // Selecting a note node opens it, with the graph as the way back; a world node does not.
    let opened = brain.project(&on_graph(&[("brain.pick", t("1"))]));
    assert_eq!(text(&opened, "brain.screen"), "note");
    assert_eq!(text(&opened, "brain.note"), note_id(0));
    assert_eq!(text(&opened, "brain.pick"), "");
    assert_eq!(
        list(&opened, "brain.history"),
        vec![json!({"screen":"graph","note":"","path":"","scope":""})]
    );
    let world = brain.project(&on_graph(&[("brain.pick", t("0"))]));
    assert!(
        !world.contains_key("brain.note"),
        "a world node opens nothing"
    );
}

#[test]
fn the_3d_graph_shows_every_note_and_moves_to_what_is_found_or_was_read() {
    let graph = graph_all();
    let brain = Brain::new(None, PathBuf::from("/bin/false")).with_replies(BTreeMap::from([
        ("brain:", brain_summary()),
        ("graph:notes", graph),
        ("search:bread\u{1}graph", search("bread")),
    ]));
    let on = |extra: &[(&str, Value)]| {
        let mut v = vec![
            ("brain.screen", t("graph")),
            ("brain.graph_3d", Value::Bool(true)),
        ];
        v.extend_from_slice(extra);
        stores(&v)
    };
    let model = brain.project(&on(&[]));
    let rows = |m: &BTreeMap<String, Value>| list(m, "brain.graph_nodes")[0]["rows"].clone();
    assert_eq!(rows(&model).as_array().unwrap().len(), 5);
    assert_eq!(text(&model, "brain.graph_look"), "");
    assert!(list(&model, "brain.graph_lit").is_empty());
    // Coming from the reader, the note just read is in front (position 0 is the world).
    let read = brain.project(&on(&[("brain.note", t(&note_id(1)))]));
    assert_eq!(text(&read, "brain.graph_look"), "2");
    // Notes an assistant used light up; paths outside the view are skipped.
    brain.state.lock().unwrap().used = vec![text_of(&note_node(2), "path"), "gone.md".into()];
    let used = brain.project(&on(&[]));
    assert_eq!(list(&used, "brain.graph_lit"), [json!({"id":"3"})]);
    // A search lights up its hits, best first, and goes to the best one.
    let found = brain.project(&on(&[("brain.graph_query", t(" bread "))]));
    let lit = list(&found, "brain.graph_lit");
    assert_eq!(
        lit,
        [json!({"id":"1"}), json!({"id":"4"}), json!({"id":"2"})]
    );
    assert_eq!(text(&found, "brain.graph_look"), "1");
    assert!(!found.contains_key("brain.screen"), "the graph stays open");
    let toggled = brain.act("graph.3d", &on(&[]));
    assert_eq!(toggled["brain.graph_3d"], Value::Bool(false));
}
fn text_of(node: &Json, key: &str) -> String {
    node[key].as_str().unwrap().to_owned()
}

/// A vault of 2,000 notes and 12,000 links has to fit the view's memory limits.
#[test]
fn the_3d_graph_renders_a_large_vault() {
    crate::i18n::init();
    let mut nodes: Vec<Json> = WORLDS
        .iter()
        .map(|(w, _)| json!({"id":w,"label":w,"kind":"world","world":w}))
        .collect();
    nodes.extend((0..2000).map(|i| {
        json!({"id":format!("note:{i:016x}"),"label":format!("A synthetic note with a title of ordinary length {i}"),
            "kind":"note","path":format!("notes/{i}.md"),"worlds":[WORLDS[i % 3].0]})
    }));
    let links: Vec<Json> = (0..12_000usize)
        .map(|i| {
            let (from, to) = (i % 2000, (i * 7919 + i / 2000) % 2000);
            if i < 2000 {
                json!({"source":WORLDS[i % 3].0,"target":format!("note:{i:016x}"),"kind":"membership"})
            } else {
                json!({"source":format!("note:{from:016x}"),"target":format!("note:{to:016x}"),"kind":"mention"})
            }
        })
        .collect();
    let graph = json!({"state":"ready","nodes":nodes,"links":links});
    let summary = brain_summary();
    let brain = Brain::new(None, PathBuf::from("/bin/false")).with_replies(BTreeMap::from([
        ("brain:", summary),
        ("graph:notes", graph),
    ]));
    let mut model = brain.project(&stores(&[
        ("brain.screen", t("graph")),
        ("brain.graph_3d", Value::Bool(true)),
    ]));
    model.insert("brain.screen".into(), t("graph"));
    let mut h = harness(model, 1280, 800, 1.);
    let frame = h.pose((0., 0.), 1.).unwrap();
    // To look at it: the settled view, a note found, then the same from the side.
    if let Some(dir) = std::env::var_os("NACRE_BRAIN_SHOT") {
        let dir = PathBuf::from(dir);
        frame.save(&dir.join("start.png")).unwrap();
        for (name, look) in [("settled", ""), ("look", "700")] {
            h.update(BTreeMap::from([("brain.graph_look".into(), t(look))]))
                .unwrap();
            for _ in 0..60 {
                std::thread::sleep(Duration::from_millis(60));
                h.wake().unwrap();
            }
            h.pose((0., 0.), 1.)
                .unwrap()
                .save(&dir.join(format!("{name}.png")))
                .unwrap();
        }
    }
}

#[test]
fn a_world_node_drills_in_all_worlds_returns_and_back_keeps_the_scope() {
    let brain = brain();
    let on = |scope: &str, extra: &[(&str, Value)]| {
        let mut v = vec![
            ("brain.screen", t("graph")),
            ("brain.pick", t("")),
            ("brain.graph_scope", t(scope)),
        ];
        v.extend_from_slice(extra);
        stores(&v)
    };
    let all = brain.project(&on("", &[]));
    assert_eq!(
        list(&all, "brain.graph_nodes")[0]["rows"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    // Picking the world node (position 0) switches to its scope; the next projection shows its notes.
    let drilled = brain.project(&on("", &[("brain.pick", t("0"))]));
    assert_eq!(text(&drilled, "brain.graph_scope"), "world:Cooking");
    assert_eq!(
        drilled["brain.graph_fit"],
        Value::Number(1.),
        "a new scope re-frames"
    );
    // The area takes the scope's world; the same scope keeps `fit`, leaving it bumps again.
    let in_world = brain.project(&on("world:Cooking", &[]));
    assert_eq!(in_world["brain.graph_fit"], Value::Number(1.));
    assert_eq!(
        list(&in_world, "brain.graph_nodes")[0]["rows"][1]["group"],
        1
    );
    assert_eq!(
        brain.project(&on("world:Cooking", &[]))["brain.graph_fit"],
        Value::Number(1.)
    );
    assert_eq!(
        brain.project(&on("", &[]))["brain.graph_fit"],
        Value::Number(2.)
    );
    assert_eq!(
        list(&drilled, "brain.graph_nodes")[0]["rows"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    assert_eq!(
        list(&drilled, "brain.graph_nodes")[0]["rows"][1]["label"],
        "Bread"
    );
    // Picking a note inside the world opens it; Back returns to that world's graph.
    let opened = brain.project(&on("world:Cooking", &[("brain.pick", t("2"))]));
    assert_eq!(text(&opened, "brain.note"), note_id(0));
    let history = list(&opened, "brain.history");
    let back = brain.act(
        "back",
        &stores(&[
            ("brain.screen", t("note")),
            ("brain.history", Value::list(history)),
        ]),
    );
    assert_eq!(text(&back, "brain.screen"), "graph");
    assert_eq!(text(&back, "brain.graph_scope"), "world:Cooking");
    // "All worlds" clears the scope.
    assert_eq!(
        text(
            &brain.act("scope:", &on("world:Cooking", &[])),
            "brain.graph_scope"
        ),
        ""
    );
    assert_eq!(
        list(&brain.project(&on("", &[])), "brain.graph_nodes")[0]["rows"][0]["label"],
        "Cooking"
    );
}

#[test]
fn search_projects_results_for_the_typed_query_only() {
    let brain = brain();
    let hit = brain.project(&stores(&[
        ("brain.screen", t("search")),
        ("brain.query", t("bread")),
    ]));
    let results = list(&hit, "brain.results");
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["label"], TITLES[0]);
    assert_eq!(results[1]["world"], "Cooking");
    assert_eq!(hit["brain.result_count"], Value::Number(3.));
    let other = brain.project(&stores(&[
        ("brain.screen", t("search")),
        ("brain.query", t("rye")),
    ]));
    assert!(
        list(&other, "brain.results").is_empty(),
        "a stale reply is never shown"
    );
}

#[test]
fn typing_a_query_opens_the_search_screen() {
    let brain = brain();
    let model = brain.project(&stores(&[("brain.query", t("bre"))]));
    assert_eq!(text(&model, "brain.screen"), "search");
    let again = brain.project(&stores(&[
        ("brain.screen", t("overview")),
        ("brain.query", t("bre")),
    ]));
    assert!(
        !again.contains_key("brain.screen"),
        "only a change of query switches"
    );
}

#[test]
fn reader_projects_facts_blocks_and_neighbour_links() {
    let model = brain().project(&stores(&[
        ("brain.screen", t("note")),
        ("brain.note", t(&note_id(0))),
    ]));
    let page = &list(&model, "brain.page")[0];
    assert_eq!(page["title"], TITLES[0]);
    assert_eq!(
        (page["world"].as_str(), page["area"].as_str()),
        (Some("Cooking"), Some("Bread"))
    );
    assert_eq!(page["state"], "ready");
    assert_eq!(page["facts"].as_array().unwrap().len(), 3);
    assert_eq!(page["facts"][1]["stale"], true);
    assert_eq!(page["facts"][2]["superseded"], true);
    let blocks = page["blocks"].as_array().unwrap();
    assert_eq!(blocks[0]["kind"], "paragraph");
    assert_eq!(blocks[1], json!({"kind":"heading","text":"Notes"}));
    assert_eq!(
        blocks[2]["text"],
        "See Kimchi salt ratio for the brine maths and never skip the autolyse."
    );
    assert_eq!(
        blocks[3],
        json!({"kind":"bullet","text":"Whole wheat drinks more water."})
    );
    assert_eq!(blocks.len(), 5, "the generated block is skipped");
    let backlinks = page["backlinks"].as_array().unwrap();
    assert_eq!(
        backlinks
            .iter()
            .map(|n| n["label"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [TITLES[1], TITLES[6]]
    );
    assert_eq!(page["links_out"][0]["label"], TITLES[2]);
    assert_eq!(page["path"], note_node(0)["path"]);
}

#[test]
fn a_plain_note_reads_its_raw_text() {
    let brain = Brain::new(None, PathBuf::from("/bin/false")).with_replies(BTreeMap::from([
        ("brain:", brain_summary()),
        ("note:tools/rust-ownership-rules.md", json!({"text":"# Rust ownership rules\nKind: note\n\nOne owner at a time.\n\n- Borrows are shared or unique.\n"})),
    ]));
    let model = brain.project(&stores(&[
        ("brain.screen", t("note")),
        ("brain.note_path", t("tools/rust-ownership-rules.md")),
    ]));
    let page = &list(&model, "brain.page")[0];
    assert_eq!(page["title"], "Rust ownership rules");
    assert_eq!(
        page["blocks"],
        json!([{"kind":"paragraph","text":"One owner at a time."},{"kind":"bullet","text":"Borrows are shared or unique."}])
    );
    assert_eq!(page["state"], "ready");
}

#[test]
fn markdown_lite_strips_marks_and_links() {
    assert_eq!(
        blocks(
            "# T\nEntity: x\n\nSee [[a|A]] and [[b]] plus [c](http://c) `d` **e**.\nSecond line.\n\n### Deep\n* item"
        ),
        vec![
            json!({"kind":"paragraph","text":"See A and b plus c d e. Second line."}),
            json!({"kind":"heading","text":"Deep"}),
            json!({"kind":"bullet","text":"item"}),
        ]
    );
    assert!(blocks("").is_empty());
}

#[test]
fn deep_links_open_the_reader_by_id_or_path() {
    let brain = brain();
    let by_id = brain.project(&stores(&[("brain.open", t(&note_id(0)))]));
    assert_eq!(text(&by_id, "brain.screen"), "note");
    assert_eq!(text(&by_id, "brain.note"), note_id(0));
    assert_eq!(text(&by_id, "brain.note_path"), "");
    let by_path = brain.project(&stores(&[("brain.open", t("cooking/x.md"))]));
    assert_eq!(text(&by_path, "brain.note_path"), "cooking/x.md");
    assert_eq!(text(&by_path, "brain.note"), "");
    let same = brain.project(&stores(&[
        ("brain.open", t("cooking/x.md")),
        ("brain.screen", t("overview")),
    ]));
    assert!(
        !same.contains_key("brain.note"),
        "the same link is not reopened every frame"
    );
}

// ---- actions ---------------------------------------------------------------------------------

#[test]
fn a_full_history_drops_its_oldest_entry() {
    let full =
        (0..64).map(|i| json!({"screen":"note","note":format!("n{i}"),"path":"","scope":""}));
    let opened = brain().act(
        &format!("open:{}|a.md", note_id(1)),
        &stores(&[("brain.history", Value::list(full.collect::<Vec<_>>()))]),
    );
    let history = list(&opened, "brain.history");
    assert_eq!(
        (history.len(), history[0]["note"].as_str()),
        (64, Some("n1"))
    );
}

#[test]
fn open_and_back_keep_a_history() {
    let brain = brain();
    let opened = brain.act(
        &format!("open:{}|cooking/a.md", note_id(1)),
        &stores(&[("brain.screen", t("search"))]),
    );
    assert_eq!(text(&opened, "brain.screen"), "note");
    assert_eq!(text(&opened, "brain.note"), note_id(1));
    assert_eq!(text(&opened, "brain.note_path"), "cooking/a.md");
    let history = list(&opened, "brain.history");
    assert_eq!(
        history,
        vec![json!({"screen":"search","note":"","path":"","scope":""})]
    );
    let back = brain.act(
        "back",
        &stores(&[
            ("brain.screen", t("note")),
            ("brain.history", Value::list(history)),
        ]),
    );
    assert_eq!(text(&back, "brain.screen"), "search");
    assert!(list(&back, "brain.history").is_empty());
    assert!(
        brain.act("back", &stores(&[])).is_empty(),
        "nothing to go back to"
    );
}

#[test]
fn the_selected_world_chip_stays_selected_and_all_worlds_clears() {
    let brain = brain();
    let on = brain.act("world:Health", &stores(&[]));
    assert_eq!(text(&on, "brain.world"), "Health");
    assert_eq!(text(&on, "brain.screen"), "search");
    let again = brain.act("world:Health", &stores(&[("brain.world", t("Health"))]));
    assert_eq!(
        text(&again, "brain.world"),
        "Health",
        "a second click keeps it"
    );
    let all = brain.act("world:", &stores(&[("brain.world", t("Health"))]));
    assert_eq!(
        text(&all, "brain.world"),
        "",
        "All worlds clears the filter"
    );
    assert_eq!(
        text(&brain.act("screen:loops", &stores(&[])), "brain.screen"),
        "loops"
    );
    assert_eq!(
        text(&brain.act("screen:graph", &stores(&[])), "brain.screen"),
        "graph"
    );
    assert!(
        brain.act("action:rm", &stores(&[])).is_empty(),
        "only allow-listed actions"
    );
    let model = brain.project(&stores(&[("brain.screen", t("bogus"))]));
    assert_eq!(text(&model, "brain.screen"), "overview");
}

// ---- the adapter over a fake worker socket ----------------------------------------------------

/// A worker stand-in: answers ops from the fixture, pushes one `revision` event after the first
/// search, and records every request line.
fn fake_worker(socket: &Path) -> std::sync::mpsc::Receiver<Json> {
    let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut writer = stream.try_clone().unwrap();
        let reader = std::io::BufReader::new(stream);
        let mut pushed = false;
        for line in reader.lines() {
            let Ok(line) = line else { break };
            let call: Json = serde_json::from_str(&line).unwrap();
            let op = call["op"].as_str().unwrap();
            let body = match op {
                "brain" => brain_summary(),
                "loops" => loops(),
                "ask" if call["params"]["question"].is_string() => {
                    json!({"answer":"Keep it at 100% hydration.","citations":[note_id(0)],"confidence":"high","followups":[]})
                }
                "ask" => json!({"enabled":false}),
                "ask.settings" => json!({"enabled":call["params"]["enabled"]}),
                "search" => search(call["params"]["q"].as_str().unwrap()),
                "wiki.page" => page(),
                "note" => json!({"text":"# Sourdough starter hydration\n\nRaw text.\n"}),
                "graph" => near(),
                "action" => json!({"ok":true}),
                other => panic!("unexpected op {other}"),
            };
            use std::io::Write as _;
            writeln!(
                writer,
                "{}",
                json!({"id":call["id"],"status":200,"body":body})
            )
            .unwrap();
            if op == "search" && !pushed {
                pushed = true;
                writeln!(writer, "{}", json!({"event":"revision","revision":"r2"})).unwrap();
            }
            tx.send(call).unwrap();
        }
    });
    rx
}

#[test]
fn the_adapter_talks_json_lines_over_the_worker_socket() {
    let socket = private_dir("socket").join("brain.sock");
    let requests = fake_worker(&socket);
    let brain = Brain::new(Some(socket), PathBuf::from("/bin/false"));
    let (wake_tx, wake_rx) = std::sync::mpsc::channel();
    brain.subscribe(Arc::new(move || {
        let _ = wake_tx.send(());
    }));
    let wait = |brain: &Brain, stores: &Stores, done: &dyn Fn(&BTreeMap<String, Value>) -> bool| {
        for _ in 0..200 {
            let model = brain.project(stores);
            if done(&model) {
                return model;
            }
            let _ = wake_rx.recv_timeout(Duration::from_millis(100));
        }
        panic!("the adapter never settled");
    };
    let overview = wait(&brain, &stores(&[]), &|m| {
        text(m, "brain.status") == "ready"
            && !list(m, "brain.worlds").is_empty()
            && !list(m, "brain.loops").is_empty()
    });
    assert_eq!(list(&overview, "brain.worlds").len(), 3);
    assert_eq!(overview["brain.ask.enabled"], Value::Bool(false));
    let first = requests.recv().unwrap();
    assert_eq!(
        (first["id"].as_u64(), first["op"].as_str()),
        (Some(1), Some("brain"))
    );
    assert_eq!(requests.recv().unwrap()["op"], "loops");
    assert_eq!(requests.recv().unwrap()["op"], "ask");
    // Search: typed text drives the request; a revision event refetches the summary.
    let searching = stores(&[("brain.screen", t("search")), ("brain.query", t("bread"))]);
    let hits = wait(&brain, &searching, &|m| {
        !list(m, "brain.results").is_empty()
    });
    assert_eq!(list(&hits, "brain.results")[0]["label"], TITLES[0]);
    let search_call = requests.recv().unwrap();
    assert_eq!(
        search_call["params"],
        json!({"q":"bread","limit":SEARCH_LIMIT})
    );
    let refetched = (0..50).any(|_| {
        brain.project(&searching);
        requests
            .recv_timeout(Duration::from_millis(100))
            .is_ok_and(|c| c["op"] == "brain")
    });
    assert!(refetched, "a pushed revision refetches the summary");
    // Ask: the opt-in switch and a question.
    brain.act("ask.toggle", &searching);
    let enabled = wait(&brain, &searching, &|m| {
        m["brain.ask.enabled"] == Value::Bool(true)
    });
    assert_eq!(enabled["brain.ask.enabled"], Value::Bool(true));
    let asking = stores(&[
        ("brain.screen", t("search")),
        ("brain.query", t("bread")),
        ("brain.ask.text", t("How wet?")),
    ]);
    brain.act("ask", &asking);
    let answered = wait(&brain, &asking, &|m| {
        !text(m, "brain.ask.answer").is_empty()
    });
    assert_eq!(
        text(&answered, "brain.ask.answer"),
        "Keep it at 100% hydration."
    );
    assert_eq!(
        list(&answered, "brain.ask.citations")[0]["text"],
        note_id(0)
    );
    assert_eq!(answered["brain.ask.busy"], Value::Bool(false));
    // The reader fetches the page and the neighbourhood; an action posts its name.
    let reading = stores(&[
        ("brain.screen", t("note")),
        ("brain.note", t(&note_id(0))),
        ("brain.note_path", t("cooking/x.md")),
    ]);
    let page = wait(&brain, &reading, &|m| {
        list(m, "brain.page")[0]["state"] == "ready"
            && !list(m, "brain.page")[0]["backlinks"]
                .as_array()
                .unwrap()
                .is_empty()
    });
    assert_eq!(list(&page, "brain.page")[0]["title"], TITLES[0]);
    brain.act("action:open-note", &reading);
    let mut seen = Vec::new();
    while let Ok(call) = requests.recv_timeout(Duration::from_secs(5)) {
        seen.push(call.clone());
        if call["op"] == "action" {
            assert_eq!(
                call["params"],
                json!({"name":"open-note","value":"cooking/x.md"})
            );
            break;
        }
    }
    assert!(
        seen.iter()
            .any(|c| c["op"] == "wiki.page" && c["params"]["id"] == note_id(0))
    );
    assert!(
        seen.iter()
            .any(|c| c["op"] == "graph" && c["params"]["scope"] == format!("note:{}", note_id(0)))
    );
}

/// A worker that answers the filter-only search empty and then closes (an old server), followed
/// by a second connection that answers it properly.
#[test]
fn a_closed_link_reconnects_clears_the_caches_and_refetches() {
    let socket = private_dir("reconnect").join("brain.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        for connection in 0..2 {
            let (stream, _) = listener.accept().unwrap();
            let mut writer = stream.try_clone().unwrap();
            for line in std::io::BufReader::new(stream).lines() {
                let call: Json = serde_json::from_str(&line.unwrap()).unwrap();
                let body = match call["op"].as_str().unwrap() {
                    "brain" => brain_summary(),
                    "search" if connection == 0 => json!({"count":0,"results":[]}),
                    "search" => search(""),
                    _ => json!({}),
                };
                writeln!(
                    writer,
                    "{}",
                    json!({"id":call["id"],"status":200,"body":body})
                )
                .unwrap();
                if call["op"] == "search" && connection == 0 {
                    break;
                }
            }
        }
    });
    let brain = Brain::new(Some(socket), PathBuf::from("/bin/false"));
    let (wake_tx, wake_rx) = std::sync::mpsc::channel();
    brain.subscribe(Arc::new(move || {
        let _ = wake_tx.send(());
    }));
    let filtered = stores(&[("brain.screen", t("search")), ("brain.world", t("Cooking"))]);
    for _ in 0..200 {
        let model = brain.project(&filtered);
        if !list(&model, "brain.results").is_empty() {
            assert_eq!(text(&model, "brain.status"), "ready");
            assert_eq!(list(&model, "brain.worlds").len(), 3, "data stays shown");
            return;
        }
        let _ = wake_rx.recv_timeout(Duration::from_millis(100));
    }
    panic!("the search was never refetched after the reconnect");
}

#[test]
fn a_missing_worker_reports_an_error_instead_of_hanging() {
    let brain = Brain::new(
        Some(private_dir("absent").join("absent.sock")),
        PathBuf::from("/bin/false"),
    );
    let (wake_tx, wake_rx) = std::sync::mpsc::channel();
    brain.subscribe(Arc::new(move || {
        let _ = wake_tx.send(());
    }));
    let first = brain.project(&stores(&[]));
    assert_eq!(text(&first, "brain.status"), "connecting");
    let _ = wake_rx.recv_timeout(Duration::from_secs(20));
    let model = brain.project(&stores(&[]));
    assert_eq!(text(&model, "brain.status"), "error");
    assert!(text(&model, "brain.error").contains("did not start"));
}

// ---- layout store ----------------------------------------------------------------------------

// ---- goldens ---------------------------------------------------------------------------------

fn harness(model: BTreeMap<String, Value>, width: u32, height: u32, scale: f32) -> Harness {
    Harness::load_with_icons(
        &root(),
        Path::new("brain/main.luau"),
        &root().join("palette.json"),
        model,
        HarnessConfig {
            width,
            height,
            scale,
        },
        BTreeMap::new(),
    )
    .unwrap()
}

#[test]
fn brain_window_goldens() {
    crate::i18n::init();
    let brain = brain();
    for (name, view) in [
        ("brain-overview-1", vec![("brain.screen", t("overview"))]),
        (
            "brain-search-1",
            vec![
                ("brain.screen", t("search")),
                ("brain.query", t("bread")),
                ("brain.ask.text", t("How wet should the starter be?")),
            ],
        ),
        (
            "brain-note-1",
            vec![("brain.screen", t("note")), ("brain.note", t(&note_id(0)))],
        ),
        ("brain-loops-1", vec![("brain.screen", t("loops"))]),
        (
            "brain-graph-1",
            vec![
                ("brain.screen", t("graph")),
                ("brain.graph_3d", Value::Bool(false)),
            ],
        ),
        (
            "brain-graph-2",
            vec![
                ("brain.screen", t("graph")),
                ("brain.graph_scope", t("world:Cooking")),
                ("brain.graph_3d", Value::Bool(false)),
            ],
        ),
    ] {
        let stores = stores(&view);
        let mut model = brain.project(&stores);
        for (key, value) in &view {
            model
                .entry((*key).to_string())
                .or_insert_with(|| value.clone());
        }
        let mut h = harness(model, 1280, 800, 1.);
        golden(name, &mut h);
    }
    let down = Brain::new(None, PathBuf::from("/bin/false"));
    let mut model = down.project(&stores(&[]));
    model.insert("brain.status".into(), t("error"));
    model.insert(
        "brain.error".into(),
        t(&crate::i18n::tr("bead.brain.error-start", &[])),
    );
    golden("brain-unavailable-1", &mut harness(model, 1280, 800, 1.));
}

#[test]
fn the_brain_socket_refuses_a_peer_owned_by_another_user() {
    let (own, _peer) = UnixStream::pair().unwrap();
    assert!(Brain::check_peer(&own).is_ok());
    let uid = nix::unistd::geteuid().as_raw();
    assert!(Brain::check_peer_uid(uid).is_ok());
    assert!(Brain::check_peer_uid(uid.wrapping_add(1)).is_err());
}
