//! Library scanning and the read-only library tools, against a fake install.

mod common;

use common::FakeInstall;
use kovaaks_mcp::config::ProfileKind;
use kovaaks_mcp::library::{
    fuzzy_match, list_profiles, scenario_detail, status, Library, Match, Source,
};
use kovaaks_mcp::server::KovaaksServer;
use serde_json::Value;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn scan_finds_local_and_workshop() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();

    let local = lib.scenarios.iter().filter(|s| s.source == Source::Local);
    assert_eq!(local.count(), 4);
    let workshop: Vec<_> = lib
        .scenarios
        .iter()
        .filter(|s| s.source == Source::Workshop)
        .collect();
    assert_eq!(workshop.len(), 1);

    let easy = lib.find_scenario("reflex flick - EASY").unwrap();
    assert_eq!(easy.name, "Reflex Flick - Easy");
    assert_eq!(easy.timelimit, Some(60.0));
    assert_eq!(easy.bot_count, 1);
    assert_eq!(easy.difficulty_tag, "3");
    assert_eq!(easy.map_name, "cube_1wall.map");
    assert!(easy.map_data_size > 0);

    let ten = lib.find_scenario("Pressure Aiming - 10 Targets").unwrap();
    assert_eq!(ten.bot_count, 10);
    assert!(lib.name_taken("1WALL 6TARGETS SMALL"));
    assert!(!lib.name_taken("nothing like this"));
}

#[test]
fn workshop_id_set() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let w = lib.find_scenario("1wall 6targets small").unwrap();
    assert_eq!(w.source, Source::Workshop);
    assert_eq!(w.workshop_id.as_deref(), Some("123456"));
    assert_eq!(w.bot_count, 6);
    assert_eq!(w.game_tag, "Mouse Control");
    let local = lib.find_scenario("Reflex Flick - Easy").unwrap();
    assert_eq!(local.workshop_id, None);
}

#[test]
fn duplicate_names_reported() {
    let fake = FakeInstall::new();
    // A workshop copy of a scenario that also exists locally.
    let item = fake.cfg.workshop_root.as_ref().unwrap().join("999");
    std::fs::create_dir_all(&item).unwrap();
    let local = fake.cfg.scenarios_dir().join("Reflex Flick - Easy.sce");
    std::fs::copy(&local, item.join("copy.sce")).unwrap();

    let lib = Library::scan(&fake.cfg).unwrap();
    assert_eq!(lib.duplicates, vec!["Reflex Flick - Easy".to_string()]);
    // The local one wins.
    let kept = lib.find_scenario("Reflex Flick - Easy").unwrap();
    assert_eq!(kept.source, Source::Local);
    assert_eq!(lib.scenarios.len(), 5);
}

#[test]
fn playlist_present_and_missing() {
    let fake = FakeInstall::new();
    let json = r#"{"playlistName":"Mixed","playlistId":1,"scenarioList":[
        {"scenario_name":"reflex flick - easy","play_Count":0},
        {"scenario_name":"1wall 6targets small","play_Count":0},
        {"scenario_name":"Not Installed Scenario","play_Count":0}]}"#;
    std::fs::write(fake.cfg.playlists_dir().join("Mixed.json"), json).unwrap();

    let lib = Library::scan(&fake.cfg).unwrap();
    let p = lib.playlists.iter().find(|p| p.name == "Mixed").unwrap();
    assert_eq!(p.scenarios.len(), 3);
    assert_eq!(
        p.present,
        names(&["reflex flick - easy", "1wall 6targets small"])
    );
    assert_eq!(p.missing, names(&["Not Installed Scenario"]));

    // The UTF-16 fixture playlist and the plain one both loaded too.
    assert!(lib.playlists.iter().any(|p| p.name == "MICRO GOLD MINE"));
    assert_eq!(lib.playlists.len(), 3);
    assert!(lib.skipped.is_empty(), "skipped: {:?}", lib.skipped);
}

#[test]
fn fuzzy_exact_substring_ambiguous() {
    let all = names(&["Reflex Flick - Easy", "Reflex Flick - Hard", "Gridshot"]);
    assert_eq!(
        fuzzy_match("reflex flick - hard", &all),
        Match::Exact("Reflex Flick - Hard".into())
    );
    assert_eq!(fuzzy_match("grid", &all), Match::Exact("Gridshot".into()));
    assert_eq!(
        fuzzy_match("reflex", &all),
        Match::Candidates(names(&["Reflex Flick - Easy", "Reflex Flick - Hard"]))
    );
    assert_eq!(fuzzy_match("zzz", &all), Match::NoMatch);
    assert_eq!(fuzzy_match("", &all), Match::NoMatch);
    assert_eq!(fuzzy_match("   ", &all), Match::NoMatch);

    // Never more than 10 candidates.
    let many: Vec<String> = (0..25).map(|i| format!("Scenario {i}")).collect();
    match fuzzy_match("scenario", &many) {
        Match::Candidates(c) => assert_eq!(c.len(), 10),
        other => panic!("expected candidates, got {other:?}"),
    }
}

#[test]
fn scenario_detail_never_contains_map_data() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let all = scenario_detail(&lib, "Reflex Flick - Easy", &names(&["all"])).unwrap();
    let text = serde_json::to_string(&all).unwrap();
    assert!(!text.contains("reflex map version"));
    assert!(!text.contains("Map Data"));
    assert!(all["map_data_size"].as_u64().unwrap() > 0);
    assert_eq!(all["map_name"], "cube_1wall.map");
    assert_eq!(all["top"]["Timelimit"], "60.0");
    assert!(all["sections"].as_array().unwrap().len() > 3);

    // The default view has the top keys and no sections.
    let top = scenario_detail(&lib, "reflex flick - easy", &names(&["top"])).unwrap();
    assert!(top.get("sections").is_none());
    assert_eq!(top["top"]["Name"], "Reflex Flick - Easy");

    // A named section comes back with header, name and keys.
    let bot = scenario_detail(&lib, "Reflex Flick - Easy", &names(&["Bot Profile"])).unwrap();
    assert!(bot.get("top").is_none());
    let sections = bot["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0]["header"], "Bot Profile");
    assert_eq!(sections[0]["name"], "target_decay");
    assert!(sections[0]["keys"].is_object());
}

#[test]
fn scenario_detail_explains_unknown_and_ambiguous_names() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let ambiguous = scenario_detail(&lib, "reflex flick", &names(&["top"])).unwrap_err();
    assert!(ambiguous.to_string().contains("Reflex Flick - Hard"));
    let missing = scenario_detail(&lib, "no such scenario", &names(&["top"])).unwrap_err();
    assert!(missing.to_string().contains("no such scenario"));
}

#[test]
fn list_profiles_bot() {
    let fake = FakeInstall::new();
    let bots = list_profiles(&fake.cfg, ProfileKind::Bot).unwrap();
    assert_eq!(bots.len(), 1);
    assert_eq!(bots[0].name, "air1_UFO");
    assert_eq!(bots[0].file_name, "air1_UFO.bot");
    assert_eq!(bots[0].fields.len(), 6);
    assert_eq!(
        bots[0].fields.get("DodgeProfileNames").map(String::as_str),
        Some("Very Short Strafes + Jump;Long Strafes Close")
    );
    assert!(!bots[0].fields.contains_key("Name"));

    // A kind with no folder is just empty.
    assert!(list_profiles(&fake.cfg, ProfileKind::Weapon)
        .unwrap()
        .is_empty());
}

/// Swaps the machine-specific temp paths for fixed text so the snapshot is
/// the same on every computer.
fn redact_paths(value: &mut Value) {
    for key in ["install_path", "workshop_path"] {
        if value[key].is_string() {
            value[key] = Value::String("[redacted path]".into());
        }
    }
}

#[test]
fn status_snapshot() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let mut value = status(&fake.cfg, &lib);
    redact_paths(&mut value);
    insta::assert_json_snapshot!(value);
}

#[test]
fn server_tools_return_json_and_readable_errors() {
    let fake = FakeInstall::new();
    let server = KovaaksServer::with_config(fake.cfg.clone());
    let result = server.get_status();
    assert_eq!(result.is_error, Some(false));

    // A config pointing at an empty folder gives a sentence, not a crash.
    let mut broken = fake.cfg.clone();
    broken.install_root = fake.dir.path().join("missing");
    let result = KovaaksServer::with_config(broken).list_playlists();
    assert_eq!(result.is_error, Some(true));
    let text = serde_json::to_value(&result.content[0]).unwrap()["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text.contains("scenarios folder"), "text was: {text}");
}

fn result_text(result: &rmcp::model::CallToolResult) -> String {
    serde_json::to_value(&result.content[0]).unwrap()["text"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Copies "Reflex Flick - Easy" under a new name with an authors tag, so a
/// scenario with a non-empty AuthorsTag exists.
fn add_authored_scenario(fake: &FakeInstall) {
    let src = fake.cfg.scenarios_dir().join("Reflex Flick - Easy.sce");
    let mut bytes = std::fs::read(src).unwrap();
    let replace_first = |bytes: &mut Vec<u8>, from: &[u8], to: &[u8]| {
        let at = bytes.windows(from.len()).position(|w| w == from).unwrap();
        bytes.splice(at..at + from.len(), to.iter().copied());
    };
    replace_first(
        &mut bytes,
        b"Name=Reflex Flick - Easy",
        b"Name=Authored One",
    );
    replace_first(&mut bytes, b"AuthorsTag=", b"AuthorsTag=zoomer");
    std::fs::write(fake.cfg.scenarios_dir().join("Authored One.sce"), bytes).unwrap();
}

#[test]
fn filter_scenarios_by_query_tag_and_limit() {
    let fake = FakeInstall::new();
    add_authored_scenario(&fake);
    let lib = Library::scan(&fake.cfg).unwrap();

    // Query: case-insensitive part of the name.
    let (total, found) = lib.filter_scenarios(Some("REFLEX flick"), None, 50);
    assert_eq!(total, 3);
    assert_eq!(found.len(), 3);

    // Tag: each of the three tag fields.
    let (_, by_game) = lib.filter_scenarios(None, Some("mouse control"), 50);
    assert_eq!(by_game.len(), 1);
    assert_eq!(by_game[0].name, "1wall 6targets small");
    assert_eq!(by_game[0].source, Source::Workshop);
    let (_, by_difficulty) = lib.filter_scenarios(None, Some("5"), 50);
    let mut diff_names: Vec<&str> = by_difficulty.iter().map(|s| s.name.as_str()).collect();
    diff_names.sort();
    assert_eq!(
        diff_names,
        ["Pressure Aiming - 10 Targets", "Reflex Flick - Hard"]
    );
    let (_, by_author) = lib.filter_scenarios(None, Some("ZOOMER"), 50);
    assert_eq!(by_author.len(), 1);
    assert_eq!(by_author[0].name, "Authored One");

    // Query and tag together must both hold.
    let (total, _) = lib.filter_scenarios(Some("reflex"), Some("5"), 50);
    assert_eq!(total, 1);

    // The limit cuts the list but not the total.
    let (total, limited) = lib.filter_scenarios(None, None, 2);
    assert_eq!(total, lib.scenarios.len());
    assert_eq!(limited.len(), 2);
}

#[test]
fn list_local_scenarios_tool_marks_workshop_source() {
    let fake = FakeInstall::new();
    let server = KovaaksServer::with_config(fake.cfg.clone());
    let result = server.list_local_scenarios(rmcp::handler::server::wrapper::Parameters(
        kovaaks_mcp::server::ListScenariosArgs {
            query: Some("1wall".into()),
            tag: None,
            limit: Some(5),
        },
    ));
    let value: Value = serde_json::from_str(&result_text(&result)).unwrap();
    assert_eq!(value["total_matching"], 1);
    assert_eq!(value["scenarios"][0]["source"], "workshop");
    assert_eq!(value["scenarios"][0]["workshop_id"], "123456");
    assert!(value["scenarios"][0].get("path").is_none());
}

#[test]
fn playlist_summary_counts() {
    let fake = FakeInstall::new();
    let json = r#"{"playlistName":"Mixed","playlistId":1,"scenarioList":[
        {"scenario_name":"reflex flick - easy","play_Count":0},
        {"scenario_name":"Not Installed","play_Count":0}]}"#;
    std::fs::write(fake.cfg.playlists_dir().join("Mixed.json"), json).unwrap();
    let lib = Library::scan(&fake.cfg).unwrap();
    let summary = lib.resolve_playlist("Mixed").unwrap().summary();
    assert_eq!(summary.scenario_count, 2);
    assert_eq!(summary.present_count, 1);
    assert_eq!(summary.missing_count, 1);
    assert_eq!(summary.file_name, "Mixed.json");

    let server = KovaaksServer::with_config(fake.cfg.clone());
    let listed: Value = serde_json::from_str(&result_text(&server.list_playlists())).unwrap();
    let mixed = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Mixed")
        .unwrap();
    assert_eq!(mixed["missing_count"], 1);
}

fn get_playlist(server: &KovaaksServer, name: &str) -> rmcp::model::CallToolResult {
    server.get_playlist(rmcp::handler::server::wrapper::Parameters(
        kovaaks_mcp::server::GetPlaylistArgs { name: name.into() },
    ))
}

#[test]
fn get_playlist_exact_partial_unknown_and_ambiguous() {
    let fake = FakeInstall::new();
    for name in ["Mixed A", "Mixed B"] {
        let json = format!(r#"{{"playlistName":"{name}","scenarioList":[]}}"#);
        std::fs::write(fake.cfg.playlists_dir().join(format!("{name}.json")), json).unwrap();
    }
    let server = KovaaksServer::with_config(fake.cfg.clone());

    let exact = get_playlist(&server, "micro gold mine");
    assert_eq!(exact.is_error, Some(false));
    let value: Value = serde_json::from_str(&result_text(&exact)).unwrap();
    assert_eq!(value["name"], "MICRO GOLD MINE");
    assert_eq!(
        value["missing"].as_array().unwrap().len(),
        value["scenarios"].as_array().unwrap().len()
    );

    let partial = get_playlist(&server, "gold");
    let value: Value = serde_json::from_str(&result_text(&partial)).unwrap();
    assert_eq!(value["name"], "MICRO GOLD MINE");

    let unknown = get_playlist(&server, "does not exist");
    assert_eq!(unknown.is_error, Some(true));
    assert!(result_text(&unknown).contains("does not exist"));

    let ambiguous = get_playlist(&server, "mixed");
    assert_eq!(ambiguous.is_error, Some(true));
    let text = result_text(&ambiguous);
    assert!(
        text.contains("Mixed A") && text.contains("Mixed B"),
        "{text}"
    );
}

#[test]
fn list_profiles_dedupes_keys_before_taking_six() {
    let fake = FakeInstall::new();
    let dir = fake.cfg.profiles_dir(ProfileKind::Bot);
    std::fs::write(
        dir.join("dupes.bot"),
        "Name=dupes\nA=1\nA=2\nB=1\nC=1\nD=1\nE=1\nF=1\nG=1\n",
    )
    .unwrap();
    let bots = list_profiles(&fake.cfg, ProfileKind::Bot).unwrap();
    let dupes = bots.iter().find(|b| b.name == "dupes").unwrap();
    let keys: Vec<&str> = dupes.fields.keys().map(String::as_str).collect();
    assert_eq!(keys, ["A", "B", "C", "D", "E", "F"]);
    assert_eq!(dupes.fields["A"], "1");
}

#[test]
fn status_lists_skipped_entries_with_short_labels() {
    let fake = FakeInstall::new();
    std::fs::write(fake.cfg.playlists_dir().join("broken.json"), "not json").unwrap();
    let lib = Library::scan(&fake.cfg).unwrap();
    let value = status(&fake.cfg, &lib);
    let skipped = value["skipped"].as_array().unwrap();
    assert_eq!(
        skipped.len() as u64,
        value["skipped_files"].as_u64().unwrap()
    );
    assert!(skipped.iter().any(|s| s["file"] == "broken.json"));
    // Labels are file or folder names, never full paths.
    assert!(skipped
        .iter()
        .all(|s| !s["file"].as_str().unwrap().contains(['/', '\\'])));
}
