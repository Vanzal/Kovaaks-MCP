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
