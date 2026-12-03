//! Personal bests, trends, sessions and weakness detection.
//!
//! Everything here works on plain lists of [`Run`]s, so it can be tested with
//! made-up data and never needs the game folder. Only [`load_runs`] touches
//! the disk.

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate, NaiveDateTime};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::error::{Error, Result};
use crate::formats::stats_csv::{self, StatsFile};
use crate::library::{fold, fuzzy_match, Library, Match};

/// A new session starts when two runs are more than this many minutes apart.
const SESSION_GAP_MINUTES: i64 = 30;

/// One played run of a scenario, boiled down from a stats file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Run {
    pub scenario: String,
    pub played_at: NaiveDateTime,
    pub score: Option<f64>,
    pub accuracy: Option<f64>,
    pub kills: Option<u32>,
    pub avg_ttk: Option<f64>,
    pub sens: Option<f64>,
    pub sens_scale: Option<String>,
    pub dpi: Option<u32>,
    pub fov: Option<f64>,
    pub crosshair: Option<String>,
}

impl From<&StatsFile> for Run {
    fn from(f: &StatsFile) -> Self {
        Run {
            scenario: f.scenario.clone(),
            played_at: f.played_at,
            score: f.score(),
            accuracy: f.accuracy(),
            kills: f.kills_count(),
            avg_ttk: f.avg_ttk(),
            sens: f.horiz_sens(),
            sens_scale: f.sens_scale(),
            dpi: f.dpi(),
            fov: f.fov(),
            crosshair: f.crosshair(),
        }
    }
}

/// Reads every stats file of the install, oldest first. A missing stats
/// folder is an error; single unreadable files are skipped (and logged).
pub fn load_runs(cfg: &Config) -> Result<Vec<Run>> {
    let dir = cfg.stats_dir();
    if !dir.is_dir() {
        return Err(Error::NotFound(format!(
            "the KovaaK's stats folder at {}",
            dir.display()
        )));
    }
    let (files, skipped) = stats_csv::load_dir(&dir);
    for s in skipped {
        tracing::warn!("skipped stats file {}: {}", s.file, s.reason);
    }
    Ok(files.iter().map(Run::from).collect())
}

/// Reads a `YYYY-MM-DD` date given by the client.
pub fn parse_date(text: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").map_err(|_| {
        Error::Validation(format!(
            "\"{text}\" is not a date; please use the form YYYY-MM-DD, for example 2026-11-09"
        ))
    })
}

// ---------------------------------------------------------------- categories

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Clicking,
    Tracking,
    Switching,
    Other,
}

/// One keyword and whether it must be a whole word (`true`) or may sit
/// anywhere inside the text (`false`).
type Keyword = (&'static str, bool);

/// The words that decide a scenario's category, checked in this order:
/// the first category with a hit wins. Tune the lists here.
const CATEGORY_KEYWORDS: [(Category, &[Keyword]); 3] = [
    (
        Category::Tracking,
        &[
            ("track", false),
            ("smooth", false),
            ("strafe", false),
            ("reactive", false),
            ("control", false),
        ],
    ),
    (
        Category::Switching,
        &[
            ("switch", false),
            ("ts", true),
            ("target switch", false),
            ("tile", false),
            ("evasive", false),
        ],
    ),
    (
        Category::Clicking,
        &[
            ("click", false),
            ("flick", false),
            ("static", false),
            ("1w", false),
            ("wall", false),
            ("pasu", false),
            ("micro", false),
            ("popcorn", false),
        ],
    ),
];

/// Cuts text into lower-case words. Words break at anything that is not a
/// letter or digit, and where a capital follows a small letter ("waldoTS"
/// becomes "waldo" and "ts").
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut previous_lower = false;
    for c in text.chars() {
        if !c.is_alphanumeric() {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            previous_lower = false;
            continue;
        }
        if c.is_uppercase() && previous_lower && !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
        previous_lower = c.is_lowercase();
        current.extend(c.to_lowercase());
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Guesses a scenario's category from its game tag and name, and says which
/// keyword decided it. No keyword at all gives `Other`.
pub fn categorize(name: &str, game_tag: &str) -> (Category, Option<&'static str>) {
    let text = format!("{game_tag} {name}");
    let lowered = fold(&text);
    let whole_words = words(&text);
    for (category, keywords) in CATEGORY_KEYWORDS {
        for (keyword, whole_word) in keywords.iter() {
            let hit = if *whole_word {
                whole_words.iter().any(|w| w == keyword)
            } else {
                lowered.contains(keyword)
            };
            if hit {
                return (category, Some(*keyword));
            }
        }
    }
    (Category::Other, None)
}

/// The category of a scenario by name, using its file's game tag when the
/// library has the scenario. Unknown scenarios are `Other`.
fn categorize_in_library(name: &str, lib: &Library) -> (Category, Option<&'static str>, String) {
    match lib.find_scenario(name) {
        Some(info) => {
            let (category, keyword) = categorize(name, &info.game_tag);
            (category, keyword, info.game_tag.clone())
        }
        None => (Category::Other, None, String::new()),
    }
}

// ------------------------------------------------------------ small helpers

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn average(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        None
    } else {
        Some(values.iter().sum::<f64>() / values.len() as f64)
    }
}

/// Least-squares slope of the values against their position (0, 1, 2, ...):
/// how much the value changes per run. Needs at least two values.
fn slope(values: &[f64]) -> Option<f64> {
    if values.len() < 2 {
        return None;
    }
    let n = values.len() as f64;
    let mean_x = (n - 1.0) / 2.0;
    let mean_y = values.iter().sum::<f64>() / n;
    let mut top = 0.0;
    let mut bottom = 0.0;
    for (i, y) in values.iter().enumerate() {
        let dx = i as f64 - mean_x;
        top += dx * (y - mean_y);
        bottom += dx * dx;
    }
    Some(top / bottom)
}

/// Population standard deviation (divides by n, not n - 1).
fn stdev(values: &[f64]) -> Option<f64> {
    let mean = average(values)?;
    let variance = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len() as f64;
    Some(variance.sqrt())
}

/// All runs of one scenario, oldest first.
struct Group<'a> {
    /// The name as spelled in the newest run.
    name: String,
    runs: Vec<&'a Run>,
}

impl Group<'_> {
    /// The scored runs only, oldest first.
    fn scored(&self) -> Vec<(&Run, f64)> {
        self.runs
            .iter()
            .filter_map(|r| r.score.map(|s| (*r, s)))
            .collect()
    }
}

/// Groups runs by scenario name (case-insensitive), sorted by name.
fn group_runs(runs: &[Run]) -> Vec<Group<'_>> {
    let mut map: BTreeMap<String, Vec<&Run>> = BTreeMap::new();
    for run in runs {
        map.entry(fold(&run.scenario)).or_default().push(run);
    }
    map.into_values()
        .map(|mut runs| {
            runs.sort_by_key(|r| r.played_at);
            let name = runs.last().map(|r| r.scenario.clone()).unwrap_or_default();
            Group { name, runs }
        })
        .collect()
}

/// Index of the run that set the best score (the earliest one on a tie).
fn best_index(scores: &[f64]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, s) in scores.iter().enumerate() {
        if best.is_none_or(|b| *s > scores[b]) {
            best = Some(i);
        }
    }
    best
}

/// Finds the one group a scenario query means (exact name first, then a
/// unique part of it), or explains why not.
fn resolve_group<'a, 'b>(groups: &'b [Group<'a>], query: &str) -> Result<&'b Group<'a>> {
    let names: Vec<String> = groups.iter().map(|g| g.name.clone()).collect();
    match fuzzy_match(query, &names) {
        Match::Exact(name) => groups
            .iter()
            .find(|g| fold(&g.name) == fold(&name))
            .ok_or(Error::NotFound(name)),
        Match::Candidates(candidates) => Err(Error::Ambiguous {
            query: query.to_string(),
            candidates,
        }),
        Match::NoMatch => Err(Error::NotFound(format!(
            "a played scenario named \"{query}\""
        ))),
    }
}

// ---------------------------------------------------------- played scenarios

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SortBy {
    LastPlayed,
    Plays,
    Name,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayedScenario {
    pub name: String,
    pub plays: usize,
    pub pb_score: Option<f64>,
    pub last_played: NaiveDateTime,
    /// The GameTag from the scenario file, if the scenario exists locally
    /// and has one.
    pub game_tag: Option<String>,
}

/// Every scenario that has at least one run, sorted and cut to `limit`.
pub fn played_scenarios(
    runs: &[Run],
    lib: &Library,
    sort_by: SortBy,
    limit: usize,
) -> Vec<PlayedScenario> {
    let mut list: Vec<PlayedScenario> = group_runs(runs)
        .iter()
        .filter_map(|g| {
            let last_played = g.runs.last()?.played_at;
            let scores: Vec<f64> = g.scored().iter().map(|(_, s)| *s).collect();
            let game_tag = lib
                .find_scenario(&g.name)
                .map(|info| info.game_tag.clone())
                .filter(|tag| !tag.is_empty());
            Some(PlayedScenario {
                name: g.name.clone(),
                plays: g.runs.len(),
                pb_score: best_index(&scores).map(|i| scores[i]),
                last_played,
                game_tag,
            })
        })
        .collect();
    match sort_by {
        SortBy::LastPlayed => list.sort_by_key(|p| std::cmp::Reverse(p.last_played)),
        SortBy::Plays => list.sort_by(|a, b| {
            b.plays
                .cmp(&a.plays)
                .then(fold(&a.name).cmp(&fold(&b.name)))
        }),
        SortBy::Name => list.sort_by_key(|p| fold(&p.name)),
    }
    list.truncate(limit);
    list
}

// ------------------------------------------------------------------- history

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryRun {
    pub played_at: NaiveDateTime,
    pub score: Option<f64>,
    pub accuracy: Option<f64>,
    pub kills: Option<u32>,
    pub avg_ttk: Option<f64>,
    pub sens: Option<f64>,
    pub fov: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct History {
    pub scenario: String,
    pub total_runs: usize,
    /// The newest `limit` runs, oldest first.
    pub runs: Vec<HistoryRun>,
}

/// The runs of one scenario. An unclear name gives `Error::Ambiguous` with
/// the candidates; an unknown one `Error::NotFound`.
pub fn history(runs: &[Run], scenario: &str, limit: usize) -> Result<History> {
    let groups = group_runs(runs);
    let group = resolve_group(&groups, scenario)?;
    let skip = group.runs.len().saturating_sub(limit);
    Ok(History {
        scenario: group.name.clone(),
        total_runs: group.runs.len(),
        runs: group
            .runs
            .iter()
            .skip(skip)
            .map(|r| HistoryRun {
                played_at: r.played_at,
                score: r.score,
                accuracy: r.accuracy,
                kills: r.kills,
                avg_ttk: r.avg_ttk,
                sens: r.sens,
                fov: r.fov,
            })
            .collect(),
    })
}

// ------------------------------------------------------------ personal bests

/// The settings a run was played with.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunSettings {
    pub sens: Option<f64>,
    pub sens_scale: Option<String>,
    pub dpi: Option<u32>,
    pub fov: Option<f64>,
    pub crosshair: Option<String>,
}

impl From<&Run> for RunSettings {
    fn from(r: &Run) -> Self {
        RunSettings {
            sens: r.sens,
            sens_scale: r.sens_scale.clone(),
            dpi: r.dpi,
            fov: r.fov,
            crosshair: r.crosshair.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PersonalBest {
    pub scenario: String,
    pub score: f64,
    pub played_at: NaiveDateTime,
    pub accuracy: Option<f64>,
    pub settings: RunSettings,
}

/// The best score per scenario (sorted by name), or just for one scenario.
/// Scenarios without any scored run are left out.
pub fn personal_bests(runs: &[Run], scenario: Option<&str>) -> Result<Vec<PersonalBest>> {
    let groups = group_runs(runs);
    let chosen: Vec<&Group> = match scenario {
        Some(query) => vec![resolve_group(&groups, query)?],
        None => groups.iter().collect(),
    };
    Ok(chosen
        .into_iter()
        .filter_map(|g| {
            let scored = g.scored();
            let scores: Vec<f64> = scored.iter().map(|(_, s)| *s).collect();
            let (run, score) = scored[best_index(&scores)?];
            Some(PersonalBest {
                scenario: g.name.clone(),
                score,
                played_at: run.played_at,
                accuracy: run.accuracy,
                settings: RunSettings::from(run),
            })
        })
        .collect())
}

// ------------------------------------------------------------------ progress

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
pub enum Window {
    #[serde(rename = "7d")]
    D7,
    #[serde(rename = "30d")]
    D30,
    #[serde(rename = "all")]
    All,
}

impl Window {
    fn days(self) -> Option<i64> {
        match self {
            Window::D7 => Some(7),
            Window::D30 => Some(30),
            Window::All => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Window::D7 => "7d",
            Window::D30 => "30d",
            Window::All => "all",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Progress {
    pub scenario: String,
    pub window: &'static str,
    /// Start of the window (`None` for "all").
    pub window_start: Option<NaiveDateTime>,
    /// End of the window: the newest run of any scenario, which stands in for
    /// "now" (`None` for "all").
    pub window_end: Option<NaiveDateTime>,
    pub runs: usize,
    /// How many runs the two averages use (up to 5, at most half the runs).
    pub compared_runs: usize,
    pub first_avg: Option<f64>,
    pub recent_avg: Option<f64>,
    pub best: Option<f64>,
    /// Score change per run (least-squares line through the window).
    pub slope_per_run: Option<f64>,
    /// Population standard deviation of the scores: lower means steadier.
    pub stdev: Option<f64>,
}

/// How one scenario's scores moved inside a window. Windows count back from
/// the newest run across all scenarios (not from today's date, and not from
/// this scenario's own newest run). No runs inside the window gives `runs: 0`
/// and empty statistics, not an error.
pub fn progress(runs: &[Run], scenario: &str, window: Window) -> Result<Progress> {
    let groups = group_runs(runs);
    let group = resolve_group(&groups, scenario)?;
    let mut scored = group.scored();
    let window_end = runs.iter().map(|r| r.played_at).max();
    let window_start = match (window.days(), window_end) {
        (Some(days), Some(end)) => Some(end - Duration::days(days)),
        _ => None,
    };
    if let Some(start) = window_start {
        scored.retain(|(r, _)| r.played_at >= start);
    }
    let window_end = window_start.and(window_end);
    let scores: Vec<f64> = scored.iter().map(|(_, s)| *s).collect();
    let n = (scores.len() / 2).min(5);
    let (first_avg, recent_avg) = if n == 0 {
        (None, None)
    } else {
        (average(&scores[..n]), average(&scores[scores.len() - n..]))
    };
    Ok(Progress {
        scenario: group.name.clone(),
        window: window.label(),
        window_start,
        window_end,
        runs: scores.len(),
        compared_runs: n,
        first_avg: first_avg.map(round3),
        recent_avg: recent_avg.map(round3),
        best: best_index(&scores).map(|i| scores[i]),
        slope_per_run: slope(&scores).map(round3),
        stdev: stdev(&scores).map(round3),
    })
}

// ------------------------------------------------------------------ sessions

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScenarioCount {
    pub scenario: String,
    pub runs: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PbHit {
    pub scenario: String,
    pub score: f64,
    pub played_at: NaiveDateTime,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Session {
    pub start: NaiveDateTime,
    /// Time of the last run in the session (a run's own length is not known).
    pub end: NaiveDateTime,
    pub duration_minutes: i64,
    pub runs: usize,
    pub scenarios: Vec<ScenarioCount>,
    pub personal_bests: Vec<PbHit>,
}

/// Groups runs into sessions: more than 30 minutes between two runs starts a
/// new one. `since` and `until` (whole days, both included) pick which runs
/// are shown. A personal best is a run that beat every earlier score in its
/// scenario (a scenario's first run only sets the starting mark).
pub fn sessions(runs: &[Run], since: Option<NaiveDate>, until: Option<NaiveDate>) -> Vec<Session> {
    let mut ordered: Vec<&Run> = runs.iter().collect();
    ordered.sort_by_key(|r| r.played_at);

    // Walk through all runs in time order, so a PB is judged against the
    // whole history even when the dates only show part of it.
    let mut best_so_far: BTreeMap<String, f64> = BTreeMap::new();
    let mut flagged: Vec<(&Run, bool)> = Vec::new();
    for run in ordered {
        let mut is_pb = false;
        if let Some(score) = run.score {
            let key = fold(&run.scenario);
            match best_so_far.get(&key) {
                Some(best) if score > *best => {
                    is_pb = true;
                    best_so_far.insert(key, score);
                }
                Some(_) => {}
                None => {
                    best_so_far.insert(key, score);
                }
            }
        }
        flagged.push((run, is_pb));
    }

    let shown: Vec<(&Run, bool)> = flagged
        .into_iter()
        .filter(|(r, _)| since.is_none_or(|d| r.played_at.date() >= d))
        .filter(|(r, _)| until.is_none_or(|d| r.played_at.date() <= d))
        .collect();

    let mut result = Vec::new();
    let mut current: Vec<(&Run, bool)> = Vec::new();
    for item in shown {
        if let Some((last, _)) = current.last() {
            if item.0.played_at - last.played_at > Duration::minutes(SESSION_GAP_MINUTES) {
                result.push(make_session(&current));
                current.clear();
            }
        }
        current.push(item);
    }
    if !current.is_empty() {
        result.push(make_session(&current));
    }
    result
}

fn make_session(items: &[(&Run, bool)]) -> Session {
    let start = items[0].0.played_at;
    let end = items[items.len() - 1].0.played_at;
    let mut counts: BTreeMap<String, ScenarioCount> = BTreeMap::new();
    let mut personal_bests = Vec::new();
    for (run, is_pb) in items {
        counts
            .entry(fold(&run.scenario))
            .or_insert_with(|| ScenarioCount {
                scenario: run.scenario.clone(),
                runs: 0,
            })
            .runs += 1;
        if let (true, Some(score)) = (*is_pb, run.score) {
            personal_bests.push(PbHit {
                scenario: run.scenario.clone(),
                score,
                played_at: run.played_at,
            });
        }
    }
    Session {
        start,
        end,
        duration_minutes: (end - start).num_minutes(),
        runs: items.len(),
        scenarios: counts.into_values().collect(),
        personal_bests,
    }
}

// ---------------------------------------------------------- settings history

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettingChange {
    pub played_at: NaiveDateTime,
    /// The scenario of the first run played with the new value.
    pub scenario: String,
    /// "sens", "sens_scale", "dpi", "fov" or "crosshair".
    pub setting: &'static str,
    pub old: String,
    pub new: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettingsHistory {
    /// The settings of the oldest run.
    pub first_seen: Option<RunSettings>,
    pub changes: Vec<SettingChange>,
}

/// Lists every time sens, sens scale, DPI, FOV or crosshair differed from
/// the last run that had a value for it. Runs missing a value are ignored
/// for that setting.
pub fn settings_history(runs: &[Run]) -> SettingsHistory {
    let mut ordered: Vec<&Run> = runs.iter().collect();
    ordered.sort_by_key(|r| r.played_at);

    let mut known = RunSettings {
        sens: None,
        sens_scale: None,
        dpi: None,
        fov: None,
        crosshair: None,
    };
    let mut changes = Vec::new();
    for run in &ordered {
        let mut record = |setting: &'static str, old: Option<String>, new: Option<String>| {
            if let (Some(old), Some(new)) = (old, new) {
                if old != new {
                    changes.push(SettingChange {
                        played_at: run.played_at,
                        scenario: run.scenario.clone(),
                        setting,
                        old,
                        new,
                    });
                }
            }
        };
        record(
            "sens",
            known.sens.map(|v| v.to_string()),
            run.sens.map(|v| v.to_string()),
        );
        record(
            "sens_scale",
            known.sens_scale.clone(),
            run.sens_scale.clone(),
        );
        record(
            "dpi",
            known.dpi.map(|v| v.to_string()),
            run.dpi.map(|v| v.to_string()),
        );
        record(
            "fov",
            known.fov.map(|v| v.to_string()),
            run.fov.map(|v| v.to_string()),
        );
        record("crosshair", known.crosshair.clone(), run.crosshair.clone());

        known.sens = run.sens.or(known.sens);
        known.sens_scale = run.sens_scale.clone().or(known.sens_scale);
        known.dpi = run.dpi.or(known.dpi);
        known.fov = run.fov.or(known.fov);
        known.crosshair = run.crosshair.clone().or(known.crosshair);
    }
    SettingsHistory {
        first_seen: ordered.first().map(|r| RunSettings::from(*r)),
        changes,
    }
}

// --------------------------------------------------------------- weaknesses

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Declining,
    Stagnating,
    Improving,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Weakness {
    pub scenario: String,
    pub runs: usize,
    pub pb: f64,
    /// Average of the last 5 scored runs.
    pub recent_avg: f64,
    /// `recent_avg / pb` (1.0 means playing at PB level). Absent if the PB is 0 or less.
    pub ratio: Option<f64>,
    /// Score change per run over the last 10 runs.
    pub slope_last_10: Option<f64>,
    /// How many runs ago the PB was set (0 = the newest run).
    pub runs_since_pb: usize,
    pub status: Status,
    /// The keyword that decided the category, if any.
    pub matched_keyword: Option<&'static str>,
    pub game_tag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CategoryGroup {
    pub category: Category,
    /// Declining first, then stagnating, then improving; the weakest ratio first.
    pub scenarios: Vec<Weakness>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Weaknesses {
    pub min_runs: usize,
    pub categories: Vec<CategoryGroup>,
}

/// Compares recent play with the PB for every scenario that has at least
/// `min_runs` scored runs, grouped by category.
pub fn weaknesses(runs: &[Run], lib: &Library, min_runs: usize) -> Weaknesses {
    let mut by_category: BTreeMap<u8, CategoryGroup> = BTreeMap::new();
    for group in group_runs(runs) {
        let scores: Vec<f64> = group.scored().iter().map(|(_, s)| *s).collect();
        if scores.len() < min_runs.max(1) {
            continue;
        }
        let Some(best) = best_index(&scores) else {
            continue;
        };
        let pb = scores[best];
        let recent = &scores[scores.len().saturating_sub(5)..];
        let recent_avg = average(recent).unwrap_or(0.0);
        let ratio = if pb > 0.0 {
            Some(recent_avg / pb)
        } else {
            None
        };
        let last_10 = &scores[scores.len().saturating_sub(10)..];
        let trend = slope(last_10);
        let pb_in_last_10 = best + 10 >= scores.len();

        let status = match (trend, ratio) {
            (Some(t), Some(r)) if t < 0.0 && r < 0.9 => Status::Declining,
            (Some(t), _) if t.abs() < 0.005 * pb.abs() && !pb_in_last_10 => Status::Stagnating,
            _ => Status::Improving,
        };

        let (category, keyword, tag) = categorize_in_library(&group.name, lib);
        let entry = Weakness {
            scenario: group.name.clone(),
            runs: scores.len(),
            pb,
            recent_avg: round3(recent_avg),
            ratio: ratio.map(round3),
            slope_last_10: trend.map(round3),
            runs_since_pb: scores.len() - 1 - best,
            status,
            matched_keyword: keyword,
            game_tag: Some(tag).filter(|t| !t.is_empty()),
        };
        let order = match category {
            Category::Clicking => 0,
            Category::Tracking => 1,
            Category::Switching => 2,
            Category::Other => 3,
        };
        by_category
            .entry(order)
            .or_insert_with(|| CategoryGroup {
                category,
                scenarios: Vec::new(),
            })
            .scenarios
            .push(entry);
    }

    let mut categories: Vec<CategoryGroup> = by_category.into_values().collect();
    for group in &mut categories {
        group.scenarios.sort_by(|a, b| {
            let rank = |s: Status| match s {
                Status::Declining => 0,
                Status::Stagnating => 1,
                Status::Improving => 2,
            };
            rank(a.status).cmp(&rank(b.status)).then(
                a.ratio
                    .unwrap_or(f64::MAX)
                    .total_cmp(&b.ratio.unwrap_or(f64::MAX)),
            )
        });
    }
    Weaknesses {
        min_runs,
        categories,
    }
}

// -------------------------------------------------------------- suggestions

/// Seconds assumed for a scenario whose file has no time limit.
const DEFAULT_TIMELIMIT_SECONDS: f64 = 60.0;

impl Category {
    /// Reads a category name such as "Clicking" (any capitalisation).
    pub fn parse(text: &str) -> Result<Category> {
        match fold(text.trim()).as_str() {
            "clicking" => Ok(Category::Clicking),
            "tracking" => Ok(Category::Tracking),
            "switching" => Ok(Category::Switching),
            "other" => Ok(Category::Other),
            _ => Err(Error::Validation(format!(
                "\"{text}\" is not a category; please use one of Clicking, Tracking, Switching or Other"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SuggestedScenario {
    pub name: String,
    pub category: Category,
    /// Why this scenario was picked, in a sentence.
    pub reason: String,
    /// Rough time to play it: three runs of the time limit plus 45 seconds.
    pub est_minutes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Suggestion {
    pub scenarios: Vec<SuggestedScenario>,
    pub total_minutes: f64,
}

/// Picks scenarios for a short practice session that fits into `minutes`.
///
/// Order: declining scenarios, then stagnating ones, then the ones you have
/// not played for the longest time. Only scenarios that exist in the
/// library are used, because only those can be put in a playlist. Picking
/// stops at the first scenario that would not fit any more.
pub fn suggest_training_playlist(
    runs: &[Run],
    lib: &Library,
    focus: Option<Category>,
    minutes: u32,
) -> Suggestion {
    // (name, reason) in priority order, before filtering by time.
    let mut ordered: Vec<(String, String)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();

    let report = weaknesses(runs, lib, 5);
    for wanted in [Status::Declining, Status::Stagnating] {
        let mut matching: Vec<&Weakness> = report
            .categories
            .iter()
            .flat_map(|group| group.scenarios.iter())
            .filter(|w| w.status == wanted)
            .collect();
        matching.sort_by(|a, b| {
            a.ratio
                .unwrap_or(f64::MAX)
                .total_cmp(&b.ratio.unwrap_or(f64::MAX))
        });
        for w in matching {
            let reason = match (wanted, w.ratio) {
                (Status::Declining, Some(r)) => format!(
                    "Declining: your recent average is {:.0}% of your personal best.",
                    r * 100.0
                ),
                (Status::Declining, None) => "Declining over your last runs.".to_string(),
                _ => format!(
                    "Stagnating: no new personal best in the last {} runs.",
                    w.runs_since_pb
                ),
            };
            seen.push(fold(&w.scenario));
            ordered.push((w.scenario.clone(), reason));
        }
    }

    // Everything else, the longest-unplayed first.
    let mut by_age = played_scenarios(runs, lib, SortBy::LastPlayed, usize::MAX);
    by_age.reverse();
    for p in by_age {
        if !seen.contains(&fold(&p.name)) {
            let reason = format!("Last played on {}.", p.last_played.date());
            ordered.push((p.name, reason));
        }
    }

    let limit_seconds = f64::from(minutes) * 60.0;
    let mut used_seconds = 0.0;
    let mut scenarios = Vec::new();
    for (name, reason) in ordered {
        let Some(info) = lib.find_scenario(&name) else {
            continue;
        };
        let (category, _, _) = categorize_in_library(&name, lib);
        if focus.is_some_and(|f| f != category) {
            continue;
        }
        let seconds = info.timelimit.unwrap_or(DEFAULT_TIMELIMIT_SECONDS) * 3.0 + 45.0;
        if used_seconds + seconds > limit_seconds {
            break;
        }
        used_seconds += seconds;
        scenarios.push(SuggestedScenario {
            name: info.name.clone(),
            category,
            reason,
            est_minutes: round3(seconds / 60.0),
        });
    }
    Suggestion {
        scenarios,
        total_minutes: round3(used_seconds / 60.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap()
    }

    fn run(scenario: &str, when: &str, score: f64) -> Run {
        Run {
            scenario: scenario.into(),
            played_at: at(when),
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

    fn empty_library() -> Library {
        Library::empty()
    }

    /// `count` runs of one scenario, one per day from 2026-01-01 at 10:00.
    fn daily(scenario: &str, scores: &[f64]) -> Vec<Run> {
        scores
            .iter()
            .enumerate()
            .map(|(i, s)| run(scenario, &format!("2026-01-{:02} 10:00", i + 1), *s))
            .collect()
    }

    #[test]
    fn pb_picks_max_and_date() {
        let runs = vec![
            run("A", "2026-01-01 10:00", 50.0),
            run("A", "2026-01-02 10:00", 90.0),
            run("A", "2026-01-03 10:00", 70.0),
            run("B", "2026-01-01 11:00", 5.0),
        ];
        let all = personal_bests(&runs, None).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].scenario, "A");
        assert_eq!(all[0].score, 90.0);
        assert_eq!(all[0].played_at, at("2026-01-02 10:00"));

        let one = personal_bests(&runs, Some("b")).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].score, 5.0);
    }

    #[test]
    fn sessions_split_on_31_min_gap_not_29() {
        let split = vec![
            run("A", "2026-01-01 10:00", 1.0),
            run("A", "2026-01-01 10:31", 2.0),
        ];
        assert_eq!(sessions(&split, None, None).len(), 2);

        let joined = vec![
            run("A", "2026-01-01 10:00", 1.0),
            run("A", "2026-01-01 10:29", 2.0),
        ];
        let s = sessions(&joined, None, None);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].runs, 2);
        assert_eq!(s[0].duration_minutes, 29);
    }

    #[test]
    fn sessions_flag_pbs_and_filter_by_date() {
        let runs = vec![
            run("A", "2026-01-01 10:00", 10.0),
            run("A", "2026-01-02 10:00", 20.0),
            run("A", "2026-01-02 10:05", 15.0),
        ];
        let s = sessions(&runs, Some(parse_date("2026-01-02").unwrap()), None);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].runs, 2);
        assert_eq!(s[0].personal_bests.len(), 1);
        assert_eq!(s[0].personal_bests[0].score, 20.0);
    }

    #[test]
    fn trend_slope_positive_for_rising_scores() {
        let runs = daily("A", &[10.0, 20.0, 30.0]);
        let p = progress(&runs, "A", Window::All).unwrap();
        assert_eq!(p.slope_per_run, Some(10.0));
        assert_eq!(p.runs, 3);
        assert_eq!(p.best, Some(30.0));
        // 3 runs: N = 1, so first vs last single run.
        assert_eq!(p.first_avg, Some(10.0));
        assert_eq!(p.recent_avg, Some(30.0));
        assert_eq!(p.stdev, Some(8.165));
    }

    #[test]
    fn progress_window_relative_to_newest() {
        let runs = vec![
            run("A", "2025-06-01 10:00", 1.0),
            run("A", "2025-06-20 10:00", 2.0),
            run("A", "2025-06-30 10:00", 3.0),
        ];
        // "Now" is years later, but the window is measured from 2025-06-30.
        let week = progress(&runs, "A", Window::D7).unwrap();
        assert_eq!(week.runs, 1);
        assert_eq!(week.window_end, Some(at("2025-06-30 10:00")));
        assert_eq!(week.window_start, Some(at("2025-06-23 10:00")));
        let month = progress(&runs, "A", Window::D30).unwrap();
        assert_eq!(month.runs, 3);
        let all = progress(&runs, "A", Window::All).unwrap();
        assert_eq!((all.window_start, all.window_end), (None, None));
    }

    #[test]
    fn progress_window_counts_from_newest_run_of_any_scenario() {
        let runs = vec![
            run("Old", "2026-01-01 10:00", 1.0),
            run("Old", "2026-01-02 10:00", 2.0),
            run("Busy", "2026-03-01 10:00", 5.0),
        ];
        // "Old" was last played two months before the newest run overall.
        let week = progress(&runs, "Old", Window::D7).unwrap();
        assert_eq!(week.runs, 0);
        assert_eq!(week.best, None);
        assert_eq!(week.slope_per_run, None);
        assert_eq!(week.window_end, Some(at("2026-03-01 10:00")));
        assert_eq!(progress(&runs, "Old", Window::All).unwrap().runs, 2);
    }

    #[test]
    fn history_ambiguous_returns_candidates() {
        let runs = vec![
            run("Pasu Easy", "2026-01-01 10:00", 1.0),
            run("Pasu Hard", "2026-01-01 10:10", 1.0),
        ];
        match history(&runs, "pasu", 100) {
            Err(Error::Ambiguous { candidates, .. }) => {
                assert_eq!(candidates.len(), 2);
                assert!(candidates.contains(&"Pasu Easy".to_string()));
            }
            other => panic!("expected Ambiguous, got {other:?}"),
        }
        let h = history(&runs, "pasu hard", 100).unwrap();
        assert_eq!(h.scenario, "Pasu Hard");
        assert!(matches!(
            history(&runs, "nothing here", 100),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn history_limit_keeps_newest_runs() {
        let runs = daily("A", &[1.0, 2.0, 3.0, 4.0]);
        let h = history(&runs, "A", 2).unwrap();
        assert_eq!(h.total_runs, 4);
        let scores: Vec<_> = h.runs.iter().map(|r| r.score).collect();
        assert_eq!(scores, vec![Some(3.0), Some(4.0)]);
    }

    #[test]
    fn settings_change_detected_once() {
        let mut runs = daily("A", &[1.0, 2.0, 3.0]);
        for (i, r) in runs.iter_mut().enumerate() {
            r.sens = Some(if i < 2 { 0.5 } else { 0.6 });
            r.dpi = Some(800);
        }
        let h = settings_history(&runs);
        assert_eq!(h.changes.len(), 1);
        let c = &h.changes[0];
        assert_eq!(c.setting, "sens");
        assert_eq!((c.old.as_str(), c.new.as_str()), ("0.5", "0.6"));
        assert_eq!(c.played_at, at("2026-01-03 10:00"));
    }

    #[test]
    fn weakness_declining() {
        // PB 100 early, then a steady fall.
        let runs = daily("Smoothbot", &[100.0, 90.0, 80.0, 70.0, 60.0, 50.0]);
        let w = weaknesses(&runs, &empty_library(), 5);
        assert_eq!(w.categories.len(), 1);
        // A scenario with no file in the library is always "other".
        assert_eq!(w.categories[0].category, Category::Other);
        let s = &w.categories[0].scenarios[0];
        assert_eq!(s.status, Status::Declining);
        assert_eq!(s.pb, 100.0);
        assert_eq!(s.matched_keyword, None);
        assert_eq!(s.runs_since_pb, 5);
    }

    #[test]
    fn weakness_needs_min_runs() {
        let runs = daily("A", &[1.0, 2.0, 3.0]);
        assert!(weaknesses(&runs, &empty_library(), 5).categories.is_empty());
    }

    #[test]
    fn weakness_stagnating_when_flat_and_pb_is_old() {
        let mut scores = vec![100.0];
        scores.extend(std::iter::repeat_n(95.0, 12));
        let runs = daily("Foo", &scores);
        let w = weaknesses(&runs, &empty_library(), 5);
        let s = &w.categories[0].scenarios[0];
        assert_eq!(w.categories[0].category, Category::Other);
        // ratio 0.95 is not below 0.9, and the slope is zero.
        assert_eq!(s.status, Status::Stagnating);
    }

    #[test]
    fn categorize_keywords() {
        assert_eq!(
            categorize("1wall 6targets small", ""),
            (Category::Clicking, Some("1w"))
        );
        assert_eq!(categorize("Smoothbot", "").0, Category::Tracking);
        assert_eq!(categorize("waldoTS", "").0, Category::Switching);
        assert_eq!(categorize("Foo", ""), (Category::Other, None));
        // "ts" must be a whole word, so "Pistols" is not Switching.
        assert_eq!(categorize("Pistols", "").0, Category::Other);
        // The game tag counts too, and tracking beats clicking.
        assert_eq!(categorize("Foo", "Mouse Control").0, Category::Tracking);
        assert_eq!(categorize("Click Track", "").0, Category::Tracking);
    }

    #[test]
    fn played_scenarios_sorts() {
        let runs = vec![
            run("Beta", "2026-01-01 10:00", 5.0),
            run("Beta", "2026-01-02 10:00", 9.0),
            run("alpha", "2026-01-03 10:00", 1.0),
            run("Gamma", "2026-01-02 12:00", 2.0),
        ];
        let lib = empty_library();
        let names = |sort| {
            played_scenarios(&runs, &lib, sort, 50)
                .into_iter()
                .map(|p| p.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(SortBy::LastPlayed), ["alpha", "Gamma", "Beta"]);
        assert_eq!(names(SortBy::Plays)[0], "Beta");
        assert_eq!(names(SortBy::Name), ["alpha", "Beta", "Gamma"]);
        let top = played_scenarios(&runs, &lib, SortBy::Plays, 1);
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].pb_score, Some(9.0));
        assert_eq!(top[0].plays, 2);
    }
}
