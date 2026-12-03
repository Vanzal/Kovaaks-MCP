//! Parser for the multi-block stats CSV files.
//!
//! A stats file is several small CSV tables separated by blank lines (kills,
//! weapons, then `Key:,Value` summary and settings lines), so it is split into
//! blocks first and each block is read with its own CSV reader.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::NaiveDateTime;
use serde::Serialize;

/// One row of the per-kill table.
#[derive(Debug, Clone, PartialEq)]
pub struct KillRow {
    pub kill: u32,
    pub timestamp: String,
    pub bot: String,
    pub weapon: String,
    /// Time to kill in seconds (the file writes it like `0.833172s`).
    pub ttk: Option<f64>,
    pub shots: u32,
    pub hits: u32,
    pub accuracy: f64,
    pub damage_done: f64,
    pub damage_possible: f64,
    pub efficiency: f64,
    pub cheated: bool,
    pub overshots: u32,
}

/// One row of the per-weapon table.
#[derive(Debug, Clone, PartialEq)]
pub struct WeaponRow {
    pub weapon: String,
    pub shots: u32,
    pub hits: u32,
    pub damage_done: f64,
    pub damage_possible: f64,
}

/// One parsed stats file (one scenario run).
#[derive(Debug, Clone, PartialEq)]
pub struct StatsFile {
    pub file_name: String,
    pub scenario: String,
    pub played_at: NaiveDateTime,
    pub kills: Vec<KillRow>,
    pub weapons: Vec<WeaponRow>,
    /// Summary and settings lines together, keys without the trailing `:`.
    pub summary: BTreeMap<String, String>,
}

impl StatsFile {
    fn number(&self, key: &str) -> Option<f64> {
        self.summary.get(key)?.trim().parse().ok()
    }

    fn text(&self, key: &str) -> Option<String> {
        self.summary.get(key).map(|v| v.trim().to_string())
    }

    pub fn score(&self) -> Option<f64> {
        self.number("Score")
    }

    pub fn avg_ttk(&self) -> Option<f64> {
        self.number("Avg TTK")
    }

    pub fn horiz_sens(&self) -> Option<f64> {
        self.number("Horiz Sens")
    }

    pub fn vert_sens(&self) -> Option<f64> {
        self.number("Vert Sens")
    }

    pub fn fov(&self) -> Option<f64> {
        self.number("FOV")
    }

    /// Hits divided by all shots (hits + misses). `None` if either count is
    /// missing or no shots were fired.
    pub fn accuracy(&self) -> Option<f64> {
        let hits = self.number("Hit Count")?;
        let misses = self.number("Miss Count")?;
        let total = hits + misses;
        if total > 0.0 {
            Some(hits / total)
        } else {
            None
        }
    }

    pub fn kills_count(&self) -> Option<u32> {
        self.summary.get("Kills")?.trim().parse().ok()
    }

    pub fn dpi(&self) -> Option<u32> {
        self.summary.get("DPI")?.trim().parse().ok()
    }

    pub fn sens_scale(&self) -> Option<String> {
        self.text("Sens Scale")
    }

    pub fn crosshair(&self) -> Option<String> {
        self.text("Crosshair")
    }

    pub fn game_version(&self) -> Option<String> {
        self.text("Game Version")
    }

    pub fn resolution(&self) -> Option<String> {
        self.text("Resolution")
    }
}

const CHALLENGE_SEPARATOR: &str = " - Challenge - ";
const FILE_SUFFIX: &str = " Stats.csv";
const DATE_FORMAT: &str = "%Y.%m.%d-%H.%M.%S";

/// Splits `<Scenario> - Challenge - YYYY.MM.DD-HH.MM.SS Stats.csv` into the
/// scenario name and the time. Scenario names may contain ` - `, so the split
/// is done from the right.
pub fn parse_file_name(name: &str) -> Option<(String, NaiveDateTime)> {
    let stem = name.strip_suffix(FILE_SUFFIX)?;
    let (scenario, date) = stem.rsplit_once(CHALLENGE_SEPARATOR)?;
    let played_at = NaiveDateTime::parse_from_str(date, DATE_FORMAT).ok()?;
    if scenario.is_empty() {
        return None;
    }
    Some((scenario.to_string(), played_at))
}

/// Reads the rows of one block with a forgiving CSV reader (rows may have
/// different lengths; unreadable rows are skipped).
fn block_records(block: &str) -> Vec<csv::StringRecord> {
    csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(block.as_bytes())
        .records()
        .filter_map(|r| r.ok())
        .collect()
}

fn kill_row(r: &csv::StringRecord) -> Option<KillRow> {
    if r.len() < 13 {
        return None;
    }
    Some(KillRow {
        kill: r[0].trim().parse().ok()?,
        timestamp: r[1].to_string(),
        bot: r[2].to_string(),
        weapon: r[3].to_string(),
        ttk: r[4].trim().trim_end_matches('s').parse().ok(),
        shots: r[5].trim().parse().ok()?,
        hits: r[6].trim().parse().ok()?,
        accuracy: r[7].trim().parse().ok()?,
        damage_done: r[8].trim().parse().ok()?,
        damage_possible: r[9].trim().parse().ok()?,
        efficiency: r[10].trim().parse().ok()?,
        cheated: matches!(r[11].trim(), "1" | "true" | "True"),
        overshots: r[12].trim().parse().ok()?,
    })
}

/// The weapon table shares its header line with the settings header, but data
/// rows only fill the first five columns, so only those are read.
fn weapon_row(r: &csv::StringRecord) -> Option<WeaponRow> {
    if r.len() < 5 {
        return None;
    }
    Some(WeaponRow {
        weapon: r[0].to_string(),
        shots: r[1].trim().parse().ok()?,
        hits: r[2].trim().parse().ok()?,
        damage_done: r[3].trim().parse().ok()?,
        damage_possible: r[4].trim().parse().ok()?,
    })
}

/// Summary keys whose presence shows a file really is a stats file.
const KNOWN_SUMMARY_KEYS: [&str; 8] = [
    "Kills",
    "Deaths",
    "Score",
    "Scenario",
    "Hit Count",
    "Miss Count",
    "Avg TTK",
    "Game Version",
];

/// Parses one stats file. The error text has no trailing period.
pub fn parse(file_name: &str, bytes: &[u8]) -> std::result::Result<StatsFile, String> {
    let (file_scenario, played_at) = parse_file_name(file_name).ok_or_else(|| {
        "the file name is not like \"<Scenario> - Challenge - YYYY.MM.DD-HH.MM.SS Stats.csv\""
            .to_string()
    })?;

    // Be lenient about odd bytes and a leading byte-order mark.
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');

    // Group lines into blocks; a blank line ends the current block.
    let mut blocks: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if !current.is_empty() {
                blocks.push(std::mem::take(&mut current));
            }
        } else {
            current.push_str(line);
            current.push('\n');
        }
    }
    if !current.is_empty() {
        blocks.push(current);
    }

    let mut kills = Vec::new();
    let mut weapons = Vec::new();
    let mut summary = BTreeMap::new();
    let mut recognised = false;
    for block in &blocks {
        let records = block_records(block);
        let Some(first) = records.first() else {
            continue;
        };
        let first_cell = first.get(0).unwrap_or("").trim();
        if first_cell == "Kill #" {
            recognised = true;
            kills.extend(records.iter().skip(1).filter_map(kill_row));
        } else if first_cell == "Weapon" {
            recognised = true;
            weapons.extend(records.iter().skip(1).filter_map(weapon_row));
        } else {
            // `Key:,Value` lines: keep everything after the first comma.
            for r in &records {
                let key = r.get(0).unwrap_or("").trim();
                if let Some(key) = key.strip_suffix(':') {
                    // Only keys the game really writes count as proof that
                    // this is a stats file (a stray `Note:,x` does not).
                    if KNOWN_SUMMARY_KEYS.contains(&key) {
                        recognised = true;
                    }
                    let value: Vec<&str> = r.iter().skip(1).collect();
                    summary.insert(key.to_string(), value.join(","));
                }
            }
        }
    }
    if !recognised {
        return Err("the file has no kill table or summary lines".to_string());
    }

    // The summary's own scenario name wins over the one in the file name.
    let scenario = summary
        .get("Scenario")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(file_scenario);

    Ok(StatsFile {
        file_name: file_name.to_string(),
        scenario,
        played_at,
        kills,
        weapons,
        summary,
    })
}

/// A stats file that could not be used, and why.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SkippedFile {
    pub file: String,
    pub reason: String,
}

/// Reads every `.csv` in a folder, oldest run first. Files that cannot be
/// read or understood are reported in the second list instead of failing.
pub fn load_dir(dir: &Path) -> (Vec<StatsFile>, Vec<SkippedFile>) {
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            skipped.push(SkippedFile {
                file: dir.display().to_string(),
                reason: format!("could not read the folder: {e}"),
            });
            return (files, skipped);
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                skipped.push(SkippedFile {
                    file: dir.display().to_string(),
                    reason: format!("could not read a folder entry: {e}"),
                });
                continue;
            }
        };
        let path = entry.path();
        let is_csv = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"));
        if !path.is_file() || !is_csv {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let result = std::fs::read(&path)
            .map_err(|e| format!("could not read the file: {e}"))
            .and_then(|bytes| parse(&name, &bytes));
        match result {
            Ok(stats) => files.push(stats),
            Err(reason) => skipped.push(SkippedFile { file: name, reason }),
        }
    }
    files.sort_by(|a, b| {
        a.played_at
            .cmp(&b.played_at)
            .then_with(|| a.file_name.cmp(&b.file_name))
    });
    skipped.sort_by(|a, b| a.file.cmp(&b.file));
    (files, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL_NAME: &str =
        "1w2ts Perfected 30% Larger - Challenge - 2026.11.09-09.20.09 Stats.csv";
    const REAL: &[u8] = include_bytes!(
        "../../tests/fixtures/stats/1w2ts Perfected 30% Larger - Challenge - 2026.11.09-09.20.09 Stats.csv"
    );
    const DASH_NAME: &str = "4BK - 3D Click Adapt - Challenge - 2026.06.27-17.23.20 Stats.csv";
    const DASH: &[u8] = include_bytes!(
        "../../tests/fixtures/stats/4BK - 3D Click Adapt - Challenge - 2026.06.27-17.23.20 Stats.csv"
    );
    const NO_SUMMARY_NAME: &str = "NoSummary - Challenge - 2026.11.09-09.20.09 Stats.csv";
    const NO_SUMMARY: &[u8] = include_bytes!(
        "../../tests/fixtures/stats/NoSummary - Challenge - 2026.11.09-09.20.09 Stats.csv"
    );
    const TRUNCATED_NAME: &str = "Truncated - Challenge - 2026.11.09-09.20.10 Stats.csv";
    const TRUNCATED: &[u8] = include_bytes!(
        "../../tests/fixtures/stats/Truncated - Challenge - 2026.11.09-09.20.10 Stats.csv"
    );
    const FREE_PLAY_NAME: &str = "Foo - Free Play - 2026.01.01-00.00.00 Stats.csv";
    const FREE_PLAY: &[u8] = include_bytes!(
        "../../tests/fixtures/stats/Foo - Free Play - 2026.01.01-00.00.00 Stats.csv"
    );

    fn date(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap()
    }

    #[test]
    fn parse_file_name_with_dash_in_name() {
        let (scenario, at) = parse_file_name(DASH_NAME).unwrap();
        assert_eq!(scenario, "4BK - 3D Click Adapt");
        assert_eq!(at, date("2026-06-27 17:23:20"));
    }

    #[test]
    fn parse_file_name_rejects_other_shapes() {
        assert!(parse_file_name(FREE_PLAY_NAME).is_none());
        assert!(parse_file_name("X - Challenge - not-a-date Stats.csv").is_none());
        assert!(parse_file_name("X - Challenge - 2026.01.01-00.00.00.csv").is_none());
    }

    #[test]
    fn parse_real_fixture() {
        let s = parse(REAL_NAME, REAL).unwrap();
        assert_eq!(s.scenario, "1w2ts Perfected 30% Larger");
        assert_eq!(s.played_at, date("2026-11-09 09:20:09"));
        assert_eq!(s.score(), Some(72.0));
        assert_eq!(s.kills_count(), Some(72));
        assert!((s.accuracy().unwrap() - 72.0 / 85.0).abs() < 1e-9);
        assert_eq!(s.dpi(), Some(1600));
        assert_eq!(s.fov(), Some(103.0));
        assert_eq!(s.sens_scale().as_deref(), Some("Overwatch"));
        assert_eq!(s.horiz_sens(), Some(3.25));
        assert_eq!(s.vert_sens(), Some(3.25));
        assert_eq!(s.crosshair().as_deref(), Some("RoundDot1.png"));
        assert_eq!(s.resolution().as_deref(), Some("2560x1440"));
        assert_eq!(
            s.game_version().as_deref(),
            Some("3.9.13.2026-11-02-12-13-02-d55a490aabf9")
        );
        assert!((s.avg_ttk().unwrap() - 0.833172).abs() < 1e-9);
        assert_eq!(
            s.weapons,
            vec![WeaponRow {
                weapon: "BB Gun".into(),
                shots: 85,
                hits: 72,
                damage_done: 72.0,
                damage_possible: 85.0,
            }]
        );
        assert_eq!(s.kills.len(), 72);
        let first = &s.kills[0];
        assert_eq!(first.kill, 1);
        assert_eq!(first.weapon, "BB Gun");
        assert!(first.ttk.is_some());
        assert!(!first.cheated);
    }

    #[test]
    fn scenario_name_with_dash_parses_end_to_end() {
        let s = parse(DASH_NAME, DASH).unwrap();
        assert_eq!(s.scenario, "4BK - 3D Click Adapt");
        assert_eq!(s.kills_count(), Some(168));
        assert_eq!(s.weapons[0].weapon, "LG");
    }

    #[test]
    fn missing_summary_keys_are_none() {
        let s = parse(NO_SUMMARY_NAME, NO_SUMMARY).unwrap();
        assert_eq!(s.score(), None);
        assert_eq!(s.accuracy(), None);
        assert_eq!(s.kills_count(), Some(72));
        assert_eq!(s.dpi(), Some(1600));
        assert_eq!(s.kills.len(), 72);
    }

    #[test]
    fn truncated_file_keeps_parsed_rows() {
        let s = parse(TRUNCATED_NAME, TRUNCATED).unwrap();
        // 30 whole rows survive; the row cut off mid-line is dropped.
        assert_eq!(s.kills.len(), 30);
        assert!(s.weapons.is_empty());
        assert_eq!(s.score(), None);
        assert_eq!(s.dpi(), None);
        assert_eq!(s.scenario, "Truncated");
    }

    #[test]
    fn garbage_file_is_an_error() {
        let err = parse(REAL_NAME, b"hello\nworld\n").unwrap_err();
        assert!(err.contains("no kill table"), "{err}");
    }

    #[test]
    fn skips_non_challenge_filename() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FREE_PLAY_NAME), FREE_PLAY).unwrap();
        let (files, skipped) = load_dir(dir.path());
        assert!(files.is_empty());
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].file, FREE_PLAY_NAME);
        assert!(
            skipped[0].reason.contains("file name"),
            "{}",
            skipped[0].reason
        );
    }

    #[test]
    fn load_dir_sorted_and_reports_skips() {
        let dir = tempfile::tempdir().unwrap();
        // Written newest-first so the sort has real work to do.
        std::fs::write(dir.path().join(REAL_NAME), REAL).unwrap();
        std::fs::write(dir.path().join(DASH_NAME), DASH).unwrap();
        std::fs::write(dir.path().join(FREE_PLAY_NAME), FREE_PLAY).unwrap();
        std::fs::write(
            dir.path()
                .join("Broken - Challenge - 2026.01.01-00.00.00 Stats.csv"),
            b"nonsense",
        )
        .unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"ignored").unwrap();

        let (files, skipped) = load_dir(dir.path());
        let names: Vec<&str> = files.iter().map(|f| f.file_name.as_str()).collect();
        assert_eq!(names, vec![DASH_NAME, REAL_NAME]);
        assert_eq!(skipped.len(), 2);
        assert!(skipped.iter().any(|s| s.file.starts_with("Broken")));
        assert!(skipped.iter().any(|s| s.file == FREE_PLAY_NAME));
    }

    #[test]
    fn missing_dir_is_reported_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let (files, skipped) = load_dir(&dir.path().join("nope"));
        assert!(files.is_empty());
        assert_eq!(skipped.len(), 1);
    }

    const EDGE_NAME: &str = "File Name - Challenge - 2026.01.01-00.00.00 Stats.csv";
    const KILL_HEADER: &str = "Kill #,Timestamp,Bot,Weapon,TTK,Shots,Hits,Accuracy,Damage Done,Damage Possible,Efficiency,Cheated,OverShots";

    #[test]
    fn bom_crlf_and_quoted_comma_are_handled() {
        let text = format!(
            "\u{feff}{KILL_HEADER}\r\n1,00:00:01.000,\"Bot, Big\",LG,0.5s,1,1,1.0,100.0,100.0,1.0,0,0\r\n\r\nKills:,1\r\nScenario:,Real Name\r\n"
        );
        let s = parse(EDGE_NAME, text.as_bytes()).unwrap();
        assert_eq!(s.kills.len(), 1);
        assert_eq!(s.kills[0].bot, "Bot, Big");
        assert_eq!(s.kills[0].ttk, Some(0.5));
        assert_eq!(s.kills_count(), Some(1));
    }

    #[test]
    fn summary_scenario_wins_over_file_name() {
        let s = parse(EDGE_NAME, b"Kills:,1\nScenario:,Real Name\n").unwrap();
        assert_eq!(s.scenario, "Real Name");
        let s = parse(EDGE_NAME, b"Kills:,1\n").unwrap();
        assert_eq!(s.scenario, "File Name");
    }

    #[test]
    fn unknown_key_lines_alone_are_not_a_stats_file() {
        let err = parse(EDGE_NAME, b"Note:,x\n").unwrap_err();
        assert!(err.contains("no kill table"), "{err}");
    }
}
