//! Scenario variants and playlists (safe writes only).
//!
//! Both generators work the same way: check every input first, build the new
//! file in memory, then either report it (dry run) or hand it to
//! `safety::write_new_file`, the only code allowed to create files. Existing
//! files are only ever read.

use std::collections::BTreeMap;

use serde::Serialize;
use similar::TextDiff;

use crate::config::Config;
use crate::error::{Error, Result};
use crate::formats::ini_like::{self, Document, Section};
use crate::formats::playlist::{self, Playlist, PlaylistEntry};
use crate::library::{self, Library, Source};
use crate::safety::{self, WriteDir};

/// Said in every result: the game does not notice new files by itself.
const RESTART_NOTE: &str =
    "KovaaK's may need a restart or a refresh of the Offline Scenarios tab to show new files.";

/// Per-bot lists that hold numbers (AddedBots holds file names).
const PER_BOT_NUMBER_KEYS: [&str; 2] = ["BotMaxLives", "BotTeams"];

/// What `create_scenario_variant` is asked to do.
#[derive(Debug, Clone)]
pub struct VariantRequest {
    /// Name (or unique part of a name) of the scenario to copy.
    pub template: String,
    pub new_name: String,
    /// Top-level `Key -> new value` changes.
    pub overrides: BTreeMap<String, String>,
    /// Section changes: `"<Header>:<Name>" -> (Key -> new value)`,
    /// for example `"Character Profile:target"`.
    pub profile_overrides: Option<BTreeMap<String, BTreeMap<String, String>>>,
    /// Allow keys the template does not have yet.
    pub allow_new_keys: bool,
    /// Only report what would be written.
    pub dry_run: bool,
}

/// What a generator did (or, for a dry run, would do).
#[derive(Debug, Clone, Serialize)]
pub struct GenerateResult {
    pub target_path: String,
    pub written: bool,
    /// Unified diff (scenario) or the new file's text (playlist).
    pub diff: String,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
}

fn validation<T>(message: String) -> Result<T> {
    Err(Error::Validation(message))
}

/// Text that ends up on a single file line must not hold line breaks or
/// other control characters.
fn check_plain_text(what: &str, text: &str) -> Result<()> {
    if text.chars().any(char::is_control) {
        return validation(format!(
            "{what} must not contain line breaks or control characters"
        ));
    }
    Ok(())
}

/// A key must be non-empty, free of `=` (it would split the key) and must
/// not start with `[` (the line could then be read as a section header).
fn check_key(key: &str) -> Result<()> {
    check_plain_text(&format!("The key \"{key}\""), key)?;
    if key.trim().is_empty() || key.contains('=') || key.starts_with('[') || key != key.trim() {
        return validation(format!(
            "\"{key}\" is not a valid setting name (no empty names, \"=\", leading \"[\" or surrounding spaces)"
        ));
    }
    Ok(())
}

/// The new value must look like the old one: a number stays a number and
/// true/false stays true/false.
fn check_value_type(key: &str, old: &str, new: &str) -> Result<()> {
    let is_number = |s: &str| s.trim().parse::<f64>().is_ok_and(f64::is_finite);
    if is_number(old) && !is_number(new) {
        return validation(format!(
            "{key} is a number (currently {old}), but \"{new}\" is not a number"
        ));
    }
    if (old == "true" || old == "false") && new != "true" && new != "false" {
        return validation(format!(
            "{key} is true or false (currently {old}), but \"{new}\" is neither"
        ));
    }
    Ok(())
}

/// Applies `key -> value` changes to one section.
fn apply_overrides(
    section: &mut Section,
    changes: &BTreeMap<String, String>,
    allow_new_keys: bool,
    ending: &[u8],
    where_: &str,
) -> Result<()> {
    for (key, value) in changes {
        check_key(key)?;
        check_plain_text(&format!("The value for {key}"), value)?;
        if key == "Name" {
            return validation(format!(
                "Name cannot be overridden ({where_}); use new_name"
            ));
        }
        match section.get(key) {
            Some(old) => {
                if PER_BOT_NUMBER_KEYS.contains(&key.as_str()) {
                    // A list like "0;0": every entry must be a number if the
                    // old entries were.
                    for (old_entry, new_entry) in old.split(';').zip(value.split(';')) {
                        check_value_type(key, old_entry, new_entry)?;
                    }
                    let all_numbers = old.split(';').all(|e| e.trim().parse::<f64>().is_ok());
                    if all_numbers {
                        if let Some(bad) =
                            value.split(';').find(|e| e.trim().parse::<f64>().is_err())
                        {
                            return validation(format!(
                                "every entry of {key} must be a number, but \"{bad}\" is not"
                            ));
                        }
                    }
                } else if key != "AddedBots" {
                    check_value_type(key, &old, value)?;
                }
                section.set(key, value);
            }
            None if allow_new_keys => section.insert(key, value, ending),
            None => {
                return validation(format!(
                    "{where_} has no setting called {key}; set allow_new_keys to add it"
                ))
            }
        }
    }
    Ok(())
}

/// Per-bot lists must have one entry per bot in `AddedBots`.
fn check_per_bot_lists(top: &Section, touched: &[&String]) -> Result<()> {
    let Some(bots) = top.get("AddedBots") else {
        return Ok(());
    };
    let expected = bots.matches(';').count();
    let bots_changed = touched.iter().any(|k| *k == "AddedBots");
    for key in ["BotMaxLives", "BotTeams"] {
        if !bots_changed && !touched.iter().any(|k| *k == key) {
            continue;
        }
        if let Some(list) = top.get(key) {
            if list.matches(';').count() != expected {
                return validation(format!(
                    "{key} must have one entry per bot in AddedBots ({} bots, separated by \";\"), but it is \"{list}\"",
                    expected + 1
                ));
            }
        }
    }
    Ok(())
}

/// The file text before `[Map Data]`, one line per row without line endings,
/// so a diff does not show CR characters.
fn text_lines(doc: &Document) -> String {
    let mut out = String::new();
    for line in doc.sections.iter().flat_map(|s| s.lines.iter()) {
        out.push_str(&String::from_utf8_lossy(&line.content));
        out.push('\n');
    }
    out
}

/// The file name (without extension) for a new item. A name that would need
/// changes to be a safe file name (path separators, `..` and so on) is
/// refused rather than quietly renamed.
fn file_stem_for(name: &str) -> Result<String> {
    let stem = safety::sanitize_file_stem(name)?;
    if stem != name {
        return Err(Error::UnsafePath(format!(
            "\"{name}\" cannot be used as a file name; remove these characters: \
             < > : \" / \\ | ? * and control characters, and avoid \"..\", names \
             ending in a dot or space, and reserved Windows names such as CON or NUL"
        )));
    }
    Ok(stem)
}

fn base_warnings(cfg: &Config, dry_run: bool) -> Vec<String> {
    let mut warnings = Vec::new();
    if dry_run && !cfg.writes_enabled {
        warnings.push(
            "Writing is currently disabled, so a real write would be refused. \
             Set KOVAAKS_MCP_WRITE=1 to allow it."
                .to_string(),
        );
    }
    warnings
}

/// Creates a copy of a scenario with changes (or previews it).
pub fn create_scenario_variant(
    cfg: &Config,
    lib: &Library,
    req: &VariantRequest,
) -> Result<GenerateResult> {
    let new_name = req.new_name.trim();
    if new_name.is_empty() {
        return validation("new_name must not be empty".to_string());
    }
    check_plain_text("new_name", new_name)?;
    if lib.name_taken(new_name) {
        return validation(format!("a scenario named \"{new_name}\" already exists"));
    }
    // Also refuses unsafe names such as "..\\..\\evil" before anything else.
    let file_name = format!("{}.sce", file_stem_for(new_name)?);

    let template = lib.resolve_scenario(&req.template)?;
    let original_bytes = std::fs::read(&template.path).map_err(|e| Error::io(&template.path, e))?;
    let original = ini_like::parse(&original_bytes);
    let mut doc = original.clone();
    let ending = doc.line_ending().to_vec();

    // Top-level settings.
    if let Some(key) = req.overrides.keys().find(|k| *k == "AuthorsTag") {
        return validation(format!(
            "{key} is set automatically and cannot be overridden"
        ));
    }
    apply_overrides(
        doc.top_mut(),
        &req.overrides,
        req.allow_new_keys,
        &ending,
        "the scenario",
    )?;
    doc.top_mut().set("Name", new_name);

    // Settings inside named sections.
    let touched: Vec<&String> = req.overrides.keys().collect();
    if let Some(profiles) = &req.profile_overrides {
        for (target, changes) in profiles {
            let Some((header, name)) = target.split_once(':') else {
                return validation(format!(
                    "profile override \"{target}\" must look like \"<Header>:<Name>\", e.g. \"Character Profile:target\""
                ));
            };
            let section = doc.find_section_mut(header, name).ok_or_else(|| {
                Error::Validation(format!(
                    "the template has no [{header}] section named \"{name}\""
                ))
            })?;
            apply_overrides(
                section,
                changes,
                req.allow_new_keys,
                &ending,
                &format!("[{header}] {name}"),
            )?;
        }
    }
    check_per_bot_lists(doc.top(), &touched)?;

    // Credit this tool in the authors tag.
    let authors = match doc.top().get("AuthorsTag") {
        Some(old) if !old.trim().is_empty() => format!("{old}, kovaaks-mcp"),
        _ => "kovaaks-mcp".to_string(),
    };
    if !doc.top_mut().set("AuthorsTag", &authors) {
        doc.top_mut().insert("AuthorsTag", &authors, &ending);
    }

    let diff = TextDiff::from_lines(&text_lines(&original), &text_lines(&doc))
        .unified_diff()
        .context_radius(2)
        .header(&template.file_name, &file_name)
        .to_string();

    let mut warnings = base_warnings(cfg, req.dry_run);
    let (target, written) = if req.dry_run {
        (
            safety::resolve_target(cfg, WriteDir::Scenarios, &file_name)?,
            false,
        )
    } else {
        let bytes = ini_like::serialize(&doc);
        (
            safety::write_new_file(cfg, WriteDir::Scenarios, &file_name, &bytes)?,
            true,
        )
    };
    if template.source == Source::Workshop {
        warnings.push(
            "The template is a workshop scenario; the copy is a separate local scenario."
                .to_string(),
        );
    }
    Ok(GenerateResult {
        target_path: target.display().to_string(),
        written,
        diff,
        warnings,
        notes: vec![RESTART_NOTE.to_string()],
    })
}

/// Seconds since 1970, for the playlist's `updated` field.
fn unix_now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Creates a playlist file (or previews it).
pub fn create_playlist(
    cfg: &Config,
    lib: &Library,
    name: &str,
    scenarios: &[String],
    description: &str,
    dry_run: bool,
) -> Result<GenerateResult> {
    let name = name.trim();
    if name.is_empty() {
        return validation("the playlist name must not be empty".to_string());
    }
    check_plain_text("The playlist name", name)?;
    if scenarios.is_empty() {
        return validation("a playlist needs at least one scenario".to_string());
    }
    let folded_name = library::fold(name);
    if lib
        .playlists
        .iter()
        .any(|p| library::fold(&p.name) == folded_name)
    {
        return validation(format!("a playlist named \"{name}\" already exists"));
    }
    let file_name = format!("{}.json", file_stem_for(name)?);

    let mut warnings = base_warnings(cfg, dry_run);
    let mut entries = Vec::new();
    let mut has_offline = false;
    for wanted in scenarios.iter().map(|s| s.trim()) {
        match lib.find_scenario(wanted) {
            Some(info) => {
                has_offline |= info.source == Source::Local;
                entries.push(PlaylistEntry {
                    scenario_name: info.name.clone(),
                    play_count: 1,
                });
            }
            None => {
                warnings.push(format!(
                    "\"{wanted}\" is not in the local library; it may be an online-only scenario."
                ));
                entries.push(PlaylistEntry {
                    scenario_name: wanted.to_string(),
                    play_count: 1,
                });
            }
        }
    }

    let list = Playlist {
        playlist_name: name.to_string(),
        playlist_id: 0,
        author_steam_id: String::new(),
        author_name: "kovaaks-mcp".to_string(),
        scenario_list: entries,
        description: description.to_string(),
        has_offline_scenarios: has_offline,
        has_edited: false,
        share_code: String::new(),
        version: 1,
        updated: unix_now(),
        is_private: true,
        extra: Default::default(),
    };
    let json = playlist::to_json(&list);

    let (target, written) = if dry_run {
        (
            safety::resolve_target(cfg, WriteDir::Playlists, &file_name)?,
            false,
        )
    } else {
        (
            safety::write_new_file(cfg, WriteDir::Playlists, &file_name, json.as_bytes())?,
            true,
        )
    };
    Ok(GenerateResult {
        target_path: target.display().to_string(),
        written,
        diff: json.lines().map(|l| format!("+{l}\n")).collect(),
        warnings,
        notes: vec![RESTART_NOTE.to_string()],
    })
}
