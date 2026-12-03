//! Reads the player's scenarios (local and workshop), playlists and profiles
//! into plain structs. Everything here is read-only.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::config::{Config, ProfileKind};
use crate::error::{Error, Result};
use crate::formats::ini_like::{self, Document, Section};
use crate::formats::playlist;
use crate::formats::stats_csv::{self, SkippedFile};

/// Where a scenario file lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// In the game's own `SaveGames\Scenarios` folder.
    Local,
    /// Downloaded from the Steam Workshop (read-only for us).
    Workshop,
}

/// The facts about one scenario that the list tools show.
#[derive(Debug, Clone, Serialize)]
pub struct ScenarioInfo {
    pub name: String,
    pub file_name: String,
    /// Kept for reading the file again; never sent to the client.
    #[serde(skip)]
    pub path: PathBuf,
    pub source: Source,
    pub workshop_id: Option<String>,
    pub game_tag: String,
    pub difficulty_tag: String,
    pub authors_tag: String,
    pub timelimit: Option<f64>,
    pub bot_count: usize,
    pub description: String,
    pub map_name: String,
    /// Size of the `[Map Data]` block in bytes. The bytes themselves are never read out.
    pub map_data_size: usize,
}

/// A playlist and which of its scenarios exist on this machine.
#[derive(Debug, Clone, Serialize)]
pub struct PlaylistInfo {
    pub name: String,
    pub file_name: String,
    pub scenarios: Vec<String>,
    pub present: Vec<String>,
    pub missing: Vec<String>,
    pub description: String,
}

/// The short form of a playlist shown by `list_playlists`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlaylistSummary {
    pub name: String,
    pub file_name: String,
    pub scenario_count: usize,
    pub present_count: usize,
    pub missing_count: usize,
    pub description: String,
}

impl PlaylistInfo {
    pub fn summary(&self) -> PlaylistSummary {
        PlaylistSummary {
            name: self.name.clone(),
            file_name: self.file_name.clone(),
            scenario_count: self.scenarios.len(),
            present_count: self.present.len(),
            missing_count: self.missing.len(),
            description: self.description.clone(),
        }
    }
}

/// Everything found on disk by one scan.
#[derive(Debug, Clone, Serialize)]
pub struct Library {
    pub scenarios: Vec<ScenarioInfo>,
    /// Names that appear more than once; the first one found (local before
    /// workshop) is the one kept in `scenarios`.
    pub duplicates: Vec<String>,
    pub playlists: Vec<PlaylistInfo>,
    /// Files that could not be read, with the reason.
    pub skipped: Vec<SkippedFile>,
}

impl Library {
    /// A library with nothing in it (used when the scenarios folder cannot be read).
    pub fn empty() -> Library {
        Library {
            scenarios: Vec::new(),
            duplicates: Vec::new(),
            playlists: Vec::new(),
            skipped: Vec::new(),
        }
    }

    /// Reads the local scenarios, the workshop scenarios and the playlists.
    /// Fails only if the local scenarios folder itself is missing (a sign
    /// the install path is wrong); single bad files go into `skipped`.
    pub fn scan(cfg: &Config) -> Result<Library> {
        let mut skipped = Vec::new();
        let mut found = Vec::new();

        let scenarios_dir = cfg.scenarios_dir();
        if !scenarios_dir.is_dir() {
            return Err(Error::NotFound(format!(
                "the scenarios folder {}",
                scenarios_dir.display()
            )));
        }
        for path in sorted_files(&scenarios_dir, &["sce"], &mut skipped) {
            collect_scenario(&path, Source::Local, None, &mut found, &mut skipped);
        }

        if let Some(root) = &cfg.workshop_root {
            // One sub-folder per workshop item, named by its id.
            for item in sorted_subdirs(root, &mut skipped) {
                let id = file_name_of(&item);
                for path in sorted_files(&item, &["sce"], &mut skipped) {
                    collect_scenario(
                        &path,
                        Source::Workshop,
                        Some(id.clone()),
                        &mut found,
                        &mut skipped,
                    );
                }
            }
        }

        // Keep the first scenario for each name; remember the repeats.
        let mut seen = HashSet::new();
        let mut scenarios = Vec::new();
        let mut duplicates: Vec<String> = Vec::new();
        for info in found {
            if seen.insert(fold(&info.name)) {
                scenarios.push(info);
            } else if !duplicates.iter().any(|d| fold(d) == fold(&info.name)) {
                duplicates.push(info.name);
            }
        }

        let mut library = Library {
            scenarios,
            duplicates,
            playlists: Vec::new(),
            skipped,
        };
        library.playlists = library.scan_playlists(&cfg.playlists_dir());
        Ok(library)
    }

    fn scan_playlists(&mut self, dir: &Path) -> Vec<PlaylistInfo> {
        let mut playlists = Vec::new();
        // A missing playlists folder just means "no playlists yet".
        if !dir.is_dir() {
            return playlists;
        }
        let mut skipped = Vec::new();
        for path in sorted_files(dir, &["json"], &mut skipped) {
            let file_name = file_name_of(&path);
            let parsed = std::fs::read(&path)
                .map_err(|e| format!("could not read the file: {e}"))
                .and_then(|bytes| playlist::parse(&bytes));
            match parsed {
                Ok(p) => {
                    let scenarios: Vec<String> = p
                        .scenario_list
                        .iter()
                        .map(|e| e.scenario_name.clone())
                        .collect();
                    let (present, missing): (Vec<String>, Vec<String>) = scenarios
                        .iter()
                        .cloned()
                        .partition(|n| self.find_scenario(n).is_some());
                    let name = if p.playlist_name.is_empty() {
                        stem_of(&path)
                    } else {
                        p.playlist_name
                    };
                    playlists.push(PlaylistInfo {
                        name,
                        file_name,
                        scenarios,
                        present,
                        missing,
                        description: p.description,
                    });
                }
                Err(reason) => skipped.push(SkippedFile {
                    file: file_name,
                    reason,
                }),
            }
        }
        self.skipped.extend(skipped);
        playlists
    }

    /// Case-insensitive exact name lookup.
    pub fn find_scenario(&self, name: &str) -> Option<&ScenarioInfo> {
        let wanted = fold(name);
        self.scenarios.iter().find(|s| fold(&s.name) == wanted)
    }

    /// Scenarios filtered for `list_local_scenarios`: `query` must be part of
    /// the name, `tag` part of the game, difficulty or authors tag (both
    /// case-insensitive). Returns how many matched in total and the first
    /// `limit` of them.
    pub fn filter_scenarios(
        &self,
        query: Option<&str>,
        tag: Option<&str>,
        limit: usize,
    ) -> (usize, Vec<&ScenarioInfo>) {
        let query = query.map(fold);
        let tag = tag.map(fold);
        let matching: Vec<&ScenarioInfo> = self
            .scenarios
            .iter()
            .filter(|s| query.as_ref().is_none_or(|q| fold(&s.name).contains(q)))
            .filter(|s| {
                tag.as_ref().is_none_or(|t| {
                    [&s.game_tag, &s.difficulty_tag, &s.authors_tag]
                        .iter()
                        .any(|v| fold(v).contains(t))
                })
            })
            .collect();
        let total = matching.len();
        (total, matching.into_iter().take(limit).collect())
    }

    /// True if any scenario (local or workshop) already uses this name.
    pub fn name_taken(&self, name: &str) -> bool {
        self.find_scenario(name).is_some()
    }

    /// Finds a scenario by exact or unique-partial name, or explains why not.
    pub fn resolve_scenario(&self, query: &str) -> Result<&ScenarioInfo> {
        let names: Vec<String> = self.scenarios.iter().map(|s| s.name.clone()).collect();
        match fuzzy_match(query, &names) {
            Match::Exact(name) => self.find_scenario(&name).ok_or(Error::NotFound(name)),
            Match::Candidates(candidates) => Err(Error::Ambiguous {
                query: query.to_string(),
                candidates,
            }),
            Match::NoMatch => Err(Error::NotFound(format!("a scenario named \"{query}\""))),
        }
    }

    /// Finds a playlist by exact or unique-partial name, or explains why not.
    pub fn resolve_playlist(&self, query: &str) -> Result<&PlaylistInfo> {
        let names: Vec<String> = self.playlists.iter().map(|p| p.name.clone()).collect();
        match fuzzy_match(query, &names) {
            Match::Exact(name) => self
                .playlists
                .iter()
                .find(|p| fold(&p.name) == fold(&name))
                .ok_or(Error::NotFound(name)),
            Match::Candidates(candidates) => Err(Error::Ambiguous {
                query: query.to_string(),
                candidates,
            }),
            Match::NoMatch => Err(Error::NotFound(format!("a playlist named \"{query}\""))),
        }
    }
}

/// The outcome of looking a name up among a list of names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Match {
    /// One clear winner (the name as it is spelled in the list).
    Exact(String),
    /// Several names fit; at most 10, so the caller can ask which one.
    Candidates(Vec<String>),
    NoMatch,
}

/// Lower-cases a name so comparisons ignore case. Every name comparison
/// in this file goes through here.
pub fn fold(s: &str) -> String {
    s.to_lowercase()
}

/// Case-insensitive exact match first, then a unique substring match,
/// otherwise up to 10 candidates. An empty query matches nothing.
pub fn fuzzy_match(query: &str, names: &[String]) -> Match {
    let q = fold(query.trim());
    if q.is_empty() {
        return Match::NoMatch;
    }
    if let Some(exact) = names.iter().find(|n| fold(n) == q) {
        return Match::Exact(exact.clone());
    }
    let mut partial: Vec<String> = names
        .iter()
        .filter(|n| fold(n).contains(&q))
        .cloned()
        .collect();
    match partial.len() {
        0 => Match::NoMatch,
        1 => Match::Exact(partial.remove(0)),
        _ => {
            partial.truncate(10);
            Match::Candidates(partial)
        }
    }
}

/// One profile file (bot, character, ...) with a few of its settings.
#[derive(Debug, Clone, Serialize)]
pub struct ProfileInfo {
    pub name: String,
    pub file_name: String,
    pub fields: BTreeMap<String, String>,
}

/// Lists the profiles of one kind, sorted by file name. A missing folder
/// gives an empty list. `fields` holds the first 6 keys after `Name`.
pub fn list_profiles(cfg: &Config, kind: ProfileKind) -> Result<Vec<ProfileInfo>> {
    let dir = cfg.profiles_dir(kind);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut skipped = Vec::new();
    let mut profiles = Vec::new();
    for path in sorted_files(&dir, kind.extensions(), &mut skipped) {
        // One unreadable profile must not hide the others.
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("skipped {}: could not read the file: {e}", path.display());
                continue;
            }
        };
        let doc = ini_like::parse(&bytes);
        let top = doc.top();
        let mut fields = BTreeMap::new();
        let mut seen = HashSet::new();
        let keys = top
            .keys()
            .into_iter()
            .filter(|k| k != "Name")
            .filter(|k| seen.insert(k.clone()))
            .take(6);
        for key in keys {
            if let Some(value) = top.get(&key) {
                fields.insert(key, value);
            }
        }
        profiles.push(ProfileInfo {
            name: top.name().unwrap_or_else(|| stem_of(&path)),
            file_name: file_name_of(&path),
            fields,
        });
    }
    // Entries that could not be listed are not fatal for a profile list.
    for s in skipped {
        tracing::warn!("skipped {}: {}", s.file, s.reason);
    }
    Ok(profiles)
}

/// Details of one scenario. `include_sections` may hold `"top"` (the
/// top-level keys), `"all"` (top plus every section) or section headers such
/// as `"Bot Profile"`. The map bytes are never included, only their size.
pub fn scenario_detail(lib: &Library, name: &str, include_sections: &[String]) -> Result<Value> {
    let info = lib.resolve_scenario(name)?;
    let bytes = std::fs::read(&info.path).map_err(|e| Error::io(&info.path, e))?;
    let doc: Document = ini_like::parse(&bytes);

    let wants = |what: &str| {
        include_sections
            .iter()
            .any(|s| s.eq_ignore_ascii_case(what))
    };
    let all = wants("all");

    let mut out = Map::new();
    out.insert("name".into(), json!(info.name));
    out.insert("file_name".into(), json!(info.file_name));
    out.insert("source".into(), json!(info.source));
    out.insert("workshop_id".into(), json!(info.workshop_id));
    out.insert("map_name".into(), json!(info.map_name));
    out.insert("map_data_size".into(), json!(info.map_data_size));

    if all || wants("top") {
        out.insert("top".into(), Value::Object(key_map(doc.top())));
    }

    let sections: Vec<Value> = doc
        .sections
        .iter()
        .skip(1)
        .filter(|s| {
            let header = s.header.as_deref().unwrap_or("");
            all || wants(header)
        })
        .map(|s| {
            json!({
                "header": s.header,
                "name": s.name(),
                "keys": key_map(s),
            })
        })
        .collect();
    if !sections.is_empty() {
        out.insert("sections".into(), Value::Array(sections));
    }
    Ok(Value::Object(out))
}

/// How many skipped entries `get_status` lists in full.
const STATUS_SKIPPED_LIMIT: usize = 20;

/// Install facts and counts for `get_status`.
pub fn status(cfg: &Config, lib: &Library) -> Value {
    let (stats, stats_skipped) = stats_csv::load_dir(&cfg.stats_dir());
    // Stats are oldest first, so search from the end for the newest version.
    let game_version = stats.iter().rev().find_map(|s| s.game_version());
    let count = |source: Source| lib.scenarios.iter().filter(|s| s.source == source).count();
    let all_skipped: Vec<&SkippedFile> = lib.skipped.iter().chain(stats_skipped.iter()).collect();
    json!({
        "install_path": cfg.install_root.display().to_string(),
        "workshop_path": cfg.workshop_root.as_ref().map(|p| p.display().to_string()),
        "writes_enabled": cfg.writes_enabled,
        "local_scenarios": count(Source::Local),
        "workshop_scenarios": count(Source::Workshop),
        "duplicate_scenario_names": lib.duplicates.len(),
        "playlists": lib.playlists.len(),
        "stats_files": stats.len(),
        "skipped_files": all_skipped.len(),
        "skipped": all_skipped.iter().take(STATUS_SKIPPED_LIMIT).collect::<Vec<_>>(),
        "game_version": game_version,
        "notes": cfg.notes,
    })
}

/// `key -> value` for every key in a section (first one wins on repeats).
fn key_map(section: &Section) -> Map<String, Value> {
    let mut map = Map::new();
    for key in section.keys() {
        if !map.contains_key(&key) {
            if let Some(value) = section.get(&key) {
                map.insert(key, Value::String(value));
            }
        }
    }
    map
}

/// Reads one `.sce` file into a record, or notes why it was skipped.
fn collect_scenario(
    path: &Path,
    source: Source,
    workshop_id: Option<String>,
    found: &mut Vec<ScenarioInfo>,
    skipped: &mut Vec<SkippedFile>,
) {
    let file_name = file_name_of(path);
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            skipped.push(SkippedFile {
                file: file_name,
                reason: format!("could not read the file: {e}"),
            });
            return;
        }
    };
    let doc = ini_like::parse(&bytes);
    let top = doc.top();
    let get = |key: &str| top.get(key).unwrap_or_default();
    found.push(ScenarioInfo {
        name: top
            .name()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| stem_of(path)),
        file_name,
        path: path.to_path_buf(),
        source,
        workshop_id,
        game_tag: get("GameTag"),
        difficulty_tag: get("DifficultyTag"),
        authors_tag: get("AuthorsTag"),
        timelimit: top.get("Timelimit").and_then(|v| v.trim().parse().ok()),
        bot_count: get("AddedBots")
            .split(';')
            .filter(|b| !b.is_empty())
            .count(),
        description: get("Description"),
        map_name: get("MapName"),
        map_data_size: doc.map_data_len(),
    });
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Files directly inside `dir` with one of the extensions (case-insensitive),
/// sorted by name so results are stable.
fn sorted_files(dir: &Path, extensions: &[&str], skipped: &mut Vec<SkippedFile>) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = read_entries(dir, skipped)
        .into_iter()
        .filter(|p| p.is_file())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| extensions.iter().any(|x| x.eq_ignore_ascii_case(e)))
        })
        .collect();
    files.sort();
    files
}

fn sorted_subdirs(dir: &Path, skipped: &mut Vec<SkippedFile>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = read_entries(dir, skipped)
        .into_iter()
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs
}

/// Paths of a folder's entries; problems are noted in `skipped`.
fn read_entries(dir: &Path, skipped: &mut Vec<SkippedFile>) -> Vec<PathBuf> {
    let reader = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => {
            skipped.push(SkippedFile {
                file: file_name_of(dir),
                reason: format!("could not read the folder: {e}"),
            });
            return Vec::new();
        }
    };
    let mut paths = Vec::new();
    for entry in reader {
        match entry {
            Ok(e) => paths.push(e.path()),
            Err(e) => skipped.push(SkippedFile {
                file: file_name_of(dir),
                reason: format!("could not read a folder entry: {e}"),
            }),
        }
    }
    paths
}
