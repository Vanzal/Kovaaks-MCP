//! The analytics tools against a fake install, plus a snapshot of the
//! weakness report.

mod common;

use chrono::NaiveDateTime;
use common::FakeInstall;
use kovaaks_mcp::analytics::{played_scenarios, weaknesses, Run, SortBy};
use kovaaks_mcp::library::Library;
use kovaaks_mcp::server::KovaaksServer;
use rmcp::model::CallToolResult;
use serde_json::Value;

fn json_of(result: &CallToolResult) -> Value {
    let text = serde_json::to_value(&result.content[0]).unwrap()["text"]
        .as_str()
        .unwrap()
        .to_string();
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

fn run(scenario: &str, day: u32, score: f64) -> Run {
    Run {
        scenario: scenario.into(),
        played_at: NaiveDateTime::parse_from_str(
            &format!("2026-03-{day:02} 10:00"),
            "%Y-%m-%d %H:%M",
        )
        .unwrap(),
        score: Some(score),
        accuracy: None,
        kills: None,
        avg_ttk: None,
        sens: None,
        sens_scale: None,
        dpi: None,
        fov: None,
        crosshair: None,
    }
}

fn series(scenario: &str, scores: &[f64]) -> Vec<Run> {
    scores
        .iter()
        .enumerate()
        .map(|(i, s)| run(scenario, i as u32 + 1, *s))
        .collect()
}

#[test]
fn find_weaknesses_snapshot() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let mut runs = series(
        "Reflex Flick - Easy",
        &[100.0, 90.0, 80.0, 70.0, 60.0, 50.0],
    );
    runs.extend(series(
        "1wall 6targets small",
        &[10.0, 20.0, 30.0, 40.0, 50.0],
    ));
    runs.extend(series("Not In The Library", &[5.0, 5.0, 5.0, 5.0, 5.0]));
    runs.extend(series("Too Few Runs", &[1.0, 2.0]));
    let report = weaknesses(&runs, &lib, 5);
    insta::assert_json_snapshot!(report);
}

#[test]
fn played_scenarios_reports_game_tag_only_for_known_scenarios() {
    let fake = FakeInstall::new();
    let lib = Library::scan(&fake.cfg).unwrap();
    let mut runs = series("1wall 6targets small", &[1.0, 2.0]);
    runs.extend(series("Unknown One", &[3.0]));
    let list = played_scenarios(&runs, &lib, SortBy::Name, 50);
    assert_eq!(list[0].name, "1wall 6targets small");
    assert_eq!(list[0].game_tag.as_deref(), Some("Mouse Control"));
    assert_eq!(list[1].game_tag, None);
}

#[test]
fn stats_tools_read_the_fixture_stats() {
    let fake = FakeInstall::new();
    let server = KovaaksServer::with_config(fake.cfg.clone());

    let played = server.list_played_scenarios(rmcp::handler::server::wrapper::Parameters(
        kovaaks_mcp::server::ListPlayedArgs {
            sort_by: None,
            limit: None,
        },
    ));
    assert_eq!(played.is_error, Some(false));
    let names: Vec<String> = json_of(&played)
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect();
    assert!(
        names.contains(&"1w2ts Perfected 30% Larger".to_string()),
        "{names:?}"
    );

    let bests = server.get_personal_bests(rmcp::handler::server::wrapper::Parameters(
        kovaaks_mcp::server::PersonalBestsArgs {
            scenario: Some("4bk".into()),
        },
    ));
    assert_eq!(bests.is_error, Some(false));
    assert_eq!(json_of(&bests)[0]["scenario"], "4BK - 3D Click Adapt");

    let settings = server.get_settings_history();
    assert_eq!(settings.is_error, Some(false));
}

#[test]
fn stats_tools_work_without_a_scenarios_folder_but_not_without_stats() {
    let fake = FakeInstall::new();
    std::fs::remove_dir_all(fake.cfg.scenarios_dir()).unwrap();
    let server = KovaaksServer::with_config(fake.cfg.clone());
    let report = server.find_weaknesses(rmcp::handler::server::wrapper::Parameters(
        kovaaks_mcp::server::WeaknessesArgs { min_runs: Some(1) },
    ));
    assert_eq!(report.is_error, Some(false));
    for group in json_of(&report)["categories"].as_array().unwrap() {
        assert_eq!(group["category"], "other");
    }

    std::fs::remove_dir_all(fake.cfg.stats_dir()).unwrap();
    let missing = server.get_settings_history();
    assert_eq!(missing.is_error, Some(true));
    assert!(json_of(&missing).as_str().unwrap().contains("stats folder"));
}

#[test]
fn bad_date_is_a_readable_error() {
    let fake = FakeInstall::new();
    let server = KovaaksServer::with_config(fake.cfg.clone());
    let result = server.summarize_sessions(rmcp::handler::server::wrapper::Parameters(
        kovaaks_mcp::server::SessionsArgs {
            since: Some("yesterday".into()),
            until: None,
        },
    ));
    assert_eq!(result.is_error, Some(true));
    assert!(json_of(&result).as_str().unwrap().contains("YYYY-MM-DD"));
}
