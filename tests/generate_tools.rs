//! Scenario variant and playlist generation, against a fake install.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use common::FakeInstall;
use kovaaks_mcp::error::Error;
use kovaaks_mcp::formats::{ini_like, playlist};
use kovaaks_mcp::generate::{create_playlist, create_scenario_variant, VariantRequest};
use kovaaks_mcp::library::Library;

fn request(new_name: &str, overrides: &[(&str, &str)]) -> VariantRequest {
    VariantRequest {
        template: "Reflex Flick - Easy".to_string(),
        new_name: new_name.to_string(),
        overrides: overrides
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        profile_overrides: None,
        allow_new_keys: false,
        dry_run: true,
    }
}

fn validation_message(result: Result<impl std::fmt::Debug, Error>) -> String {
    match result {
        Err(Error::Validation(message)) => message,
        other => panic!("expected a validation error, got {other:?}"),
    }
}

/// Every file under `root` with its bytes and modification time.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let modified = fs::metadata(&path).unwrap().modified().unwrap();
                found.insert(path.clone(), (fs::read(&path).unwrap(), modified));
            }
        }
    }
    found
}

#[test]
fn dry_run_diff_shows_name_and_timelimit() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let before = snapshot(fake.dir.path());

    let result = create_scenario_variant(
        &fake.cfg,
        &lib,
        &request("Quick Flick", &[("Timelimit", "30.0")]),
    )
    .unwrap();

    assert!(!result.written);
    assert!(result.diff.contains("-Timelimit=60.0"), "{}", result.diff);
    assert!(result.diff.contains("+Timelimit=30.0"), "{}", result.diff);
    assert!(result.diff.contains("+Name=Quick Flick"), "{}", result.diff);
    assert!(!result.diff.contains('\r'));
    assert!(result.target_path.ends_with("Quick Flick.sce"));
    assert!(result.notes.iter().any(|n| n.contains("restart")));
    // Writing is off in this install, and the dry run says so.
    assert!(result
        .warnings
        .iter()
        .any(|w| w.contains("KOVAAKS_MCP_WRITE=1")));
    assert_eq!(before, snapshot(fake.dir.path()));
}

#[test]
fn real_write_roundtrip() {
    let fake = FakeInstall::new().with_writes();
    let lib = Library::scan(&fake.cfg).unwrap();
    let mut req = request("Quick Flick", &[("Timelimit", "30.0")]);
    req.dry_run = false;

    let result = create_scenario_variant(&fake.cfg, &lib, &req).unwrap();
    assert!(result.written);

    let bytes = fs::read(&result.target_path).unwrap();
    let doc = ini_like::parse(&bytes);
    assert_eq!(doc.top().get("Name").as_deref(), Some("Quick Flick"));
    assert_eq!(doc.top().get("Timelimit").as_deref(), Some("30.0"));
    assert!(doc
        .top()
        .get("AuthorsTag")
        .unwrap()
        .ends_with("kovaaks-mcp"));

    let template = fs::read(fake.cfg.scenarios_dir().join("Reflex Flick - Easy.sce")).unwrap();
    assert_eq!(doc.map_data, ini_like::parse(&template).map_data);
    assert!(doc.map_data.is_some());

    // Every line break before the map data is CRLF.
    let head = &bytes[..bytes.len() - doc.map_data_len()];
    assert_eq!(
        head.iter().filter(|b| **b == b'\n').count(),
        head.windows(2).filter(|w| w == b"\r\n").count()
    );
    // The write was logged.
    assert!(fake.cfg.log_dir.join("writes.log").exists());
}

#[test]
fn authors_tag_is_appended_when_not_empty() {
    let fake = FakeInstall::new().with_writes();
    let lib = Library::scan(&fake.cfg).unwrap();
    let mut req = request("Credited", &[]);
    req.template = "1wall 6targets small".to_string();
    req.dry_run = false;
    let result = create_scenario_variant(&fake.cfg, &lib, &req).unwrap();
    let doc = ini_like::parse(&fs::read(&result.target_path).unwrap());
    let old = ini_like::parse(&fs::read(&lib.find_scenario(&req.template).unwrap().path).unwrap());
    let old_tag = old.top().get("AuthorsTag").unwrap();
    assert!(!old_tag.is_empty());
    assert_eq!(
        doc.top().get("AuthorsTag").unwrap(),
        format!("{old_tag}, kovaaks-mcp")
    );
}

#[test]
fn rejects_name_collision_local_and_workshop() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    for taken in ["reflex flick - hard", "1WALL 6TARGETS SMALL"] {
        let message = validation_message(create_scenario_variant(
            &fake.cfg,
            &lib,
            &request(taken, &[]),
        ));
        assert!(message.contains("already exists"), "{message}");
    }
}

#[test]
fn rejects_unknown_key_unless_allowed() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let mut req = request("Extra Key", &[("NoSuchKey", "1")]);
    let message = validation_message(create_scenario_variant(&fake.cfg, &lib, &req));
    assert!(message.contains("NoSuchKey"), "{message}");

    req.allow_new_keys = true;
    let result = create_scenario_variant(&fake.cfg, &lib, &req).unwrap();
    assert!(result.diff.contains("+NoSuchKey=1"), "{}", result.diff);
}

#[test]
fn rejects_bad_number_and_bad_bool() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let message = validation_message(create_scenario_variant(
        &fake.cfg,
        &lib,
        &request("Bad Number", &[("Timelimit", "fast")]),
    ));
    assert!(message.contains("Timelimit"), "{message}");
    let message = validation_message(create_scenario_variant(
        &fake.cfg,
        &lib,
        &request("Bad Bool", &[("IsChallenge", "maybe")]),
    ));
    assert!(message.contains("IsChallenge"), "{message}");
}

#[test]
fn per_bot_length_mismatch_rejected() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    // One bot in the template, two entries given.
    let message = validation_message(create_scenario_variant(
        &fake.cfg,
        &lib,
        &request("Too Many Teams", &[("BotTeams", "2;2")]),
    ));
    assert!(message.contains("BotTeams"), "{message}");
    // Matching lists are fine.
    let mut req = request(
        "Two Bots",
        &[
            ("AddedBots", "a.bot;b.bot"),
            ("BotTeams", "2;2"),
            ("BotMaxLives", "0;0"),
        ],
    );
    req.dry_run = true;
    create_scenario_variant(&fake.cfg, &lib, &req).unwrap();
}

#[test]
fn profile_override_applies_to_named_section() {
    let fake = FakeInstall::new().with_writes();
    let lib = Library::scan(&fake.cfg).unwrap();
    let mut req = request("Tougher Player", &[]);
    req.profile_overrides = Some(BTreeMap::from([(
        "Character Profile:Clicker".to_string(),
        BTreeMap::from([("MaxHealth".to_string(), "250.0".to_string())]),
    )]));
    req.dry_run = false;
    let result = create_scenario_variant(&fake.cfg, &lib, &req).unwrap();

    let mut doc = ini_like::parse(&fs::read(&result.target_path).unwrap());
    let health = doc
        .find_section_mut("Character Profile", "Clicker")
        .unwrap()
        .get("MaxHealth");
    assert_eq!(health.as_deref(), Some("250.0"));
    // The other character section is untouched.
    let other = doc
        .find_section_mut("Character Profile", "target_decay")
        .unwrap()
        .get("MaxHealth");
    assert_ne!(other.as_deref(), Some("250.0"));

    // Unknown sections and malformed targets are refused.
    req.dry_run = true;
    req.new_name = "Other".to_string();
    req.profile_overrides = Some(BTreeMap::from([(
        "Character Profile:nobody".to_string(),
        BTreeMap::new(),
    )]));
    assert!(create_scenario_variant(&fake.cfg, &lib, &req).is_err());
    req.profile_overrides = Some(BTreeMap::from([("NoColon".to_string(), BTreeMap::new())]));
    assert!(create_scenario_variant(&fake.cfg, &lib, &req).is_err());
}

#[test]
fn name_and_authors_tag_are_not_overridable() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    for key in ["Name", "AuthorsTag"] {
        let message = validation_message(create_scenario_variant(
            &fake.cfg,
            &lib,
            &request("Sneaky", &[(key, "x")]),
        ));
        assert!(message.contains(key), "{message}");
    }
}

#[test]
fn line_breaks_and_section_lines_cannot_be_injected() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    for (name, overrides) in [
        ("Evil\r\n[Map Data]", vec![]),
        ("Fine", vec![("Timelimit", "30.0\r\n[Map Data]")]),
        ("Fine", vec![("Bad\nKey", "1")]),
        ("Fine", vec![("[Evil=x]", "1")]),
    ] {
        let mut req = request(name, &overrides);
        req.allow_new_keys = true;
        assert!(
            matches!(
                create_scenario_variant(&fake.cfg, &lib, &req),
                Err(Error::Validation(_) | Error::UnsafePath(_))
            ),
            "{name} {overrides:?}"
        );
    }
}

#[test]
fn write_disabled_without_env() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let mut req = request("No Writes", &[]);
    req.dry_run = false;
    let err = create_scenario_variant(&fake.cfg, &lib, &req).unwrap_err();
    assert!(matches!(err, Error::WritesDisabled));
    assert!(!fake.cfg.scenarios_dir().join("No Writes.sce").exists());
}

#[test]
fn path_escape_new_name_rejected() {
    let fake = FakeInstall::new().with_writes();
    let lib = Library::scan(&fake.cfg).unwrap();
    let before = snapshot(fake.dir.path());
    for dry_run in [true, false] {
        for evil in ["..\\..\\evil", "../../evil", "..", "C:\\evil", "CON"] {
            let mut req = request(evil, &[]);
            req.dry_run = dry_run;
            assert!(
                create_scenario_variant(&fake.cfg, &lib, &req).is_err(),
                "{evil}"
            );
        }
    }
    assert_eq!(before, snapshot(fake.dir.path()));
}

#[test]
fn existing_files_untouched() {
    let fake = FakeInstall::new().with_writes();
    let lib = Library::scan(&fake.cfg).unwrap();
    let before = snapshot(fake.dir.path());

    let mut req = request("Brand New", &[("Timelimit", "10.0")]);
    req.dry_run = false;
    let made = create_scenario_variant(&fake.cfg, &lib, &req).unwrap();
    let list = create_playlist(
        &fake.cfg,
        &lib,
        "Brand New List",
        &["Brand New".into()],
        "",
        false,
    )
    .unwrap();

    let after = snapshot(fake.dir.path());
    for (path, state) in &before {
        assert_eq!(after.get(path), Some(state), "{} changed", path.display());
    }
    // Only the two new files and the write log are new.
    let new_files: Vec<_> = after.keys().filter(|p| !before.contains_key(*p)).collect();
    assert_eq!(new_files.len(), 3, "{new_files:?}");
    assert!(Path::new(&made.target_path).exists());
    assert!(Path::new(&list.target_path).exists());

    // Creating the same name again never overwrites.
    let lib = Library::scan(&fake.cfg).unwrap();
    assert!(create_scenario_variant(&fake.cfg, &lib, &req).is_err());
}

#[test]
fn playlist_matches_case_insensitively() {
    let fake = FakeInstall::new().with_writes();
    let lib = Library::scan(&fake.cfg).unwrap();
    let result = create_playlist(
        &fake.cfg,
        &lib,
        "My List",
        &[
            "reflex flick - EASY".to_string(),
            "1WALL 6TARGETS SMALL".to_string(),
        ],
        "for testing",
        false,
    )
    .unwrap();
    assert!(result.warnings.is_empty(), "{:?}", result.warnings);

    let written = playlist::parse(&fs::read(&result.target_path).unwrap()).unwrap();
    let names: Vec<_> = written
        .scenario_list
        .iter()
        .map(|e| e.scenario_name.as_str())
        .collect();
    assert_eq!(names, ["Reflex Flick - Easy", "1wall 6targets small"]);
    assert!(written.has_offline_scenarios);
    assert_eq!(written.description, "for testing");
}

#[test]
fn playlist_with_only_workshop_scenarios_has_no_offline_flag() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let result = create_playlist(
        &fake.cfg,
        &lib,
        "Workshop Only",
        &["1wall 6targets small".into()],
        "",
        true,
    )
    .unwrap();
    assert!(
        result.diff.contains("\"hasOfflineScenarios\": false"),
        "{}",
        result.diff
    );
}

#[test]
fn playlist_unknown_scenario_warns() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let result = create_playlist(
        &fake.cfg,
        &lib,
        "With Online",
        &["Some Online Thing".into()],
        "",
        true,
    )
    .unwrap();
    assert!(!result.written);
    assert!(
        result.warnings.iter().any(|w| w.contains("online-only")),
        "{:?}",
        result.warnings
    );
    assert!(result.diff.contains("Some Online Thing"));
}

#[test]
fn playlist_name_collision_rejected() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let taken = lib.playlists[0].name.to_uppercase();
    let message = validation_message(create_playlist(
        &fake.cfg,
        &lib,
        &taken,
        &["Reflex Flick - Easy".into()],
        "",
        true,
    ));
    assert!(message.contains("already exists"), "{message}");
}

#[test]
fn playlist_json_schema_snapshot() {
    let fake = FakeInstall::new().with_writes();
    let lib = Library::scan(&fake.cfg).unwrap();
    let result = create_playlist(
        &fake.cfg,
        &lib,
        "Snapshot List",
        &["Reflex Flick - Easy".into(), "Reflex Flick - Hard".into()],
        "snapshot",
        false,
    )
    .unwrap();
    let text = fs::read_to_string(&result.target_path).unwrap();
    // The raw text keeps the real file's tab indent and key order.
    assert!(text.starts_with("{\n\t\"playlistName\""), "{text}");
    let keys = [
        "playlistName",
        "playlistId",
        "authorSteamId",
        "authorName",
        "scenarioList",
        "description",
        "hasOfflineScenarios",
        "hasEdited",
        "shareCode",
        "version",
        "updated",
        "isPrivate",
    ];
    let positions: Vec<usize> = keys
        .iter()
        .map(|k| {
            text.find(&format!("\"{k}\""))
                .unwrap_or_else(|| panic!("{k} missing"))
        })
        .collect();
    assert!(positions.windows(2).all(|w| w[0] < w[1]), "{positions:?}");

    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(value["updated"].as_i64().unwrap() > 1_700_000_000);
    value["updated"] = serde_json::Value::String("[redacted timestamp]".into());
    insta::assert_json_snapshot!(value);
}

#[test]
fn only_added_bots_changed_leaves_other_lists_mismatched() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let message = validation_message(create_scenario_variant(
        &fake.cfg,
        &lib,
        &request("Two Bots Only", &[("AddedBots", "a.bot;b.bot")]),
    ));
    assert!(
        message.contains("BotMaxLives") || message.contains("BotTeams"),
        "{message}"
    );
}

#[test]
fn per_bot_list_entries_must_be_numbers() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let message = validation_message(create_scenario_variant(
        &fake.cfg,
        &lib,
        &request("Bad Lives", &[("BotMaxLives", "lots")]),
    ));
    assert!(message.contains("BotMaxLives"), "{message}");
}

#[test]
fn playlist_scenario_names_are_trimmed() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let result = create_playlist(
        &fake.cfg,
        &lib,
        "Trim",
        &["  Reflex Flick - Easy ".into(), " Online ".into()],
        "",
        true,
    )
    .unwrap();
    assert!(result
        .diff
        .contains("\"scenario_name\": \"Reflex Flick - Easy\""));
    assert!(result.diff.contains("\"scenario_name\": \"Online\""));
    assert!(result.warnings.iter().any(|w| w.starts_with("\"Online\"")));
}

fn tool_text(result: &rmcp::model::CallToolResult) -> String {
    serde_json::to_value(&result.content[0]).unwrap()["text"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn server_defaults_to_dry_run_and_no_new_keys() {
    use kovaaks_mcp::server::{CreatePlaylistArgs, CreateVariantArgs, KovaaksServer};
    use rmcp::handler::server::wrapper::Parameters;

    let fake = FakeInstall::new().with_writes();
    let before = snapshot(fake.dir.path());
    let server = KovaaksServer::with_config(fake.cfg.clone());

    let result = server.create_scenario_variant(Parameters(CreateVariantArgs {
        template: "Reflex Flick - Easy".into(),
        new_name: "Defaults".into(),
        overrides: BTreeMap::new(),
        profile_overrides: None,
        allow_new_keys: None,
        dry_run: None,
    }));
    assert_eq!(result.is_error, Some(false));
    assert!(tool_text(&result).contains("\"written\": false"));

    // Unknown keys are refused when allow_new_keys is omitted.
    let result = server.create_scenario_variant(Parameters(CreateVariantArgs {
        template: "Reflex Flick - Easy".into(),
        new_name: "Defaults".into(),
        overrides: BTreeMap::from([("NoSuchKey".to_string(), "1".to_string())]),
        profile_overrides: None,
        allow_new_keys: None,
        dry_run: None,
    }));
    assert_eq!(result.is_error, Some(true));

    let result = server.create_playlist(Parameters(CreatePlaylistArgs {
        name: "Defaults List".into(),
        scenarios: vec!["Reflex Flick - Easy".into()],
        description: None,
        dry_run: None,
    }));
    assert!(tool_text(&result).contains("\"written\": false"));
    assert_eq!(before, snapshot(fake.dir.path()));
}
