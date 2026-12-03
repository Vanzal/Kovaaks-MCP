# KovaaK's MCP MVP Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship `kovaaks-mcp` 0.1.0: a single-exe Rust MCP stdio server that reads KovaaK's stats/library and creates new scenario variants and playlists safely.

**Architecture:** Library crate (`src/lib.rs`) holds all logic in focused modules; `src/server.rs` is a thin `rmcp` tool router that validates input, calls the library, and serialises results to JSON text. Every tool call re-resolves config and re-scans files (no cache). Writes go only through `safety.rs`.

**Tech Stack:** Rust stable (1.99.1 installed), edition 2021, `rmcp =3.12.1` (server, transport-io), tokio, serde/serde_json, schemars (version `rmcp` re-exports/expects), csv, thiserror, anyhow (main only), winreg (windows only), chrono, similar, tracing + tracing-subscriber (stderr). Dev: tempfile, insta (json feature).

**Spec:** `docs/specs/2026-12-03-kovaaks-mcp-design.md` (deltas + calls) on top of `docs/specs/2026-12-03-kovaaks-mcp-brief.md` (full brief). Executors read both.

## Global Constraints

- Shell setup before any cargo command: `export PATH="C:\\Users\\noahb\\.cargo\\bin;$PATH"`.
- `#![deny(clippy::print_stdout)]` in `lib.rs` and `main.rs`; logging via `tracing` to stderr only.
- No `unsafe`, no custom macros, no deep generics; owned types (`String`, `Vec`, `PathBuf`); comment non-obvious Rust in plain English.
- Library errors: `crate::error::Error` (thiserror) whose `Display` is a full readable sentence; `anyhow` only in `main.rs`.
- Every new crate gets a line in `docs/DECISIONS.md`; every user-visible change a line under `## [Unreleased]` in `CHANGELOG.md`.
- Conventional Commits. Tests never touch the real KovaaK's folder; all filesystem tests use `tempfile` trees. Set env vars only via the config `resolve_with` injection, never `std::env::set_var` in tests.
- Fixtures: trimmed real files; replace every Steam ID with `76561190000000000`; never commit the real stats folder.
- Each task ends green on: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`.
- Real install for read-only fixture copying: `C:\Program Files (x86)\Steam\steamapps\common\FPSAimTrainer\FPSAimTrainer\` and workshop `C:\Program Files (x86)\Steam\steamapps\workshop\content\824270\`. Copy only; never write there.
- Tool names and argument names exactly as in the brief (public API).

## Review Focus

1. Stats filename with a mode other than `Challenge` or no ` Stats.csv` suffix → file skipped and listed in `skipped` with a reason; never a crash. (Task 4 test `skips_non_challenge_filename`.)
2. `.sce` with LF-only endings, no trailing newline, or a UTF-8 BOM → byte-exact round-trip. (Task 2 tests `roundtrip_lf_only`, `roundtrip_no_trailing_newline`, `roundtrip_bom`.)
3. `new_name` like `CON`, `foo.`, `  `, `a/../b`, `C:\x` → rejected or sanitised to a safe stem; never written outside the allowed folder. (Task 7 tests `rejects_reserved_names`, `strips_trailing_dots_and_spaces`.)
4. `KOVAAKS_PATH` set to a missing folder → readable error naming `KOVAAKS_PATH`; no silent fallback to Steam. (Task 3 test `env_path_missing_is_error`.)
5. Playlist scenario names differing only in case from a library name → resolved to the canonical library name; truly unknown names produce a warning, not an error. (Task 8 test `playlist_matches_case_insensitively`.)

---

### Task 1: Scaffold, ping server, CI, repo docs

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `.gitignore`, `src/main.rs`, `src/lib.rs`, `src/server.rs`, `src/error.rs`, `src/formats/mod.rs`, `src/formats/ini_like.rs`, `src/formats/playlist.rs`, `src/formats/stats_csv.rs`, `src/config.rs`, `src/library.rs`, `src/analytics.rs`, `src/generate.rs`, `src/safety.rs` (module files after `error.rs` start as a one-line `//!` doc comment, so later tasks only edit their own file)
- Create: `tests/protocol_smoke.rs`, `.github/workflows/ci.yml`, `.github/workflows/release.yml`, `.github/ISSUE_TEMPLATE/bug_report.md`, `.github/ISSUE_TEMPLATE/feature_request.md`, `.github/pull_request_template.md`
- Create: `README.md` (stub: what it is, build, Claude Desktop snippet from brief), `AGENTS.md`, `CHANGELOG.md`, `docs/DECISIONS.md`, `docs/ROADMAP.md`

**Interfaces:**
- Produces: `kovaaks_mcp::error::{Error, Result}`; `kovaaks_mcp::server::KovaaksServer` with `KovaaksServer::new() -> Self`; helper `fn json_result<T: serde::Serialize>(value: &T) -> CallToolResult` (pretty JSON as text content) and `fn error_result(err: &Error) -> CallToolResult` (`is_error: true`, Display text) inside `server.rs`, used by every later tool.
- `Error` variants (all later tasks use these; add none without updating this list): `InstallNotFound { tried: Vec<String> }`, `EnvPathMissing { var: String, path: String }`, `NotFound(String)`, `Ambiguous { query: String, candidates: Vec<String> }`, `Parse { path: String, message: String }`, `Validation(String)`, `WritesDisabled`, `UnsafePath(String)`, `AlreadyExists(String)`, `Io { path: String, source: std::io::Error }`.

- [ ] **Step 1:** Read the `rmcp` 3.12.1 docs and examples (`cargo doc` or docs.rs `rmcp/3.12.1`, repo `examples/servers`) for the stdio server + `#[tool_router]`/`#[tool]` API before writing tool code.
- [ ] **Step 2: Write failing test** `tests/protocol_smoke.rs::initialize_and_list_tools`: spawn `env!("CARGO_BIN_EXE_kovaaks-mcp")`, write `initialize` (protocolVersion per rmcp's latest), `notifications/initialized`, `tools/list` as newline-delimited JSON-RPC; read stdout lines with a 10 s timeout; assert every stdout line parses as JSON, the `tools/list` result contains a tool named `ping`, then close stdin and assert the process exits.
- [ ] **Step 3:** Run `cargo test --test protocol_smoke` → FAIL (no binary/tool).
- [ ] **Step 4:** Implement `main.rs` (tracing-subscriber to stderr, env-filter default `info`, serve `KovaaksServer` over stdio, `anyhow::Result<()>`), `server.rs` with tool `ping() -> "pong"`, `error.rs` with the variants above and unit test `display_is_sentence` (each variant's Display ends with `.` and contains no `{`/`Debug` artefacts; `InstallNotFound` text mentions `KOVAAKS_PATH`).
- [ ] **Step 5:** Run fmt/clippy/test → PASS.
- [ ] **Step 6:** CI `ci.yml`: matrix `windows-latest`, `ubuntu-latest`; `dtolnay/rust-toolchain@stable` with rustfmt, clippy; `Swatinem/rust-cache`; run fmt check, clippy `--all-targets -- -D warnings`, test; a separate job running `cargo llvm-cov --summary-only` (ubuntu) that reports coverage. `release.yml`: on tag `v*`, windows-latest builds `--release`, uploads `target/release/kovaaks-mcp.exe` to the GitHub Release via `softprops/action-gh-release`.
- [ ] **Step 7:** Write `AGENTS.md` (PATH setup line, test commands, conventions, safety rules from brief, "never commit real stats files or Steam IDs", release process: bump version, changelog, tag `vX.Y.Z`), `DECISIONS.md` entries for every crate and `rmcp =3.12.1` pin, `ROADMAP.md` with the brief's out-of-scope list, issue/PR templates (PR template has the safety checklist: no existing-file writes, no stdout prints, no real Steam IDs, tests added).
- [ ] **Step 8:** Commit `chore: scaffold rmcp stdio server with ping tool and CI`.

### Task 2: Lossless `.sce` / profile parser (`ini_like.rs`)

**Review:** per-task — persisted format

**Files:** Modify `src/formats/ini_like.rs`; Create `tests/fixtures/scenarios/*.sce` (4 real files copied from the install, `[Map Data]` trimmed to ~10 lines; include `Reflex Flick - Easy.sce` and one with `[Weapon Ability Profile]`), `tests/fixtures/profiles/*.bot`/`*.chr` (1 each), `tests/ini_like_roundtrip.rs`.

**Interfaces:**
- Produces:
  - `pub struct Line { pub content: Vec<u8>, pub ending: Vec<u8> }` (ending is `b"\r\n"`, `b"\n"`, or empty for last line).
  - `pub struct Section { pub header: Option<String>, pub lines: Vec<Line> }` (`header` is the text inside `[...]`; the header line itself is stored as `lines[0]`; `None` for the top-level block).
  - `pub struct Document { pub sections: Vec<Section>, pub map_data: Option<Vec<u8>> }` (`sections[0]` is top-level; `map_data` is every byte from the start of the `[Map Data]` line to EOF, verbatim).
  - `pub fn parse(bytes: &[u8]) -> Document` (infallible), `pub fn serialize(doc: &Document) -> Vec<u8>`.
  - `impl Section { pub fn get(&self, key: &str) -> Option<String>; pub fn set(&mut self, key: &str, value: &str) -> bool /* false if key absent */; pub fn insert(&mut self, key: &str, value: &str, ending: &[u8]); pub fn keys(&self) -> Vec<String>; pub fn name(&self) -> Option<String> }` — `get`/`set` act on the first matching `Key=` line; value decoding is lossy UTF-8 for reading only; `set` rewrites only that line's content.
  - `impl Document { pub fn top(&self) -> &Section; pub fn top_mut(&mut self) -> &mut Section; pub fn find_section_mut(&mut self, header: &str, name: &str) -> Option<&mut Section>; pub fn map_data_len(&self) -> usize; pub fn line_ending(&self) -> &[u8] /* first ending seen, default CRLF */ }`.
  - Profile files (`.bot`, `.chr`, …) parse with the same `parse` into a single top-level section.
  - A `UTF-8 BOM` at the start stays in `sections[0].lines[0].content` (never stripped).

- [ ] **Step 1: Failing tests** in `tests/ini_like_roundtrip.rs`: `roundtrip_all_fixtures` (for every file in `tests/fixtures/scenarios` and `profiles`: `serialize(&parse(&b)) == b`), `roundtrip_lf_only`, `roundtrip_no_trailing_newline`, `roundtrip_bom`, `roundtrip_large_if_present` (iterates `tests/fixtures/large/` if it exists). Unit tests in module: `get_reads_top_level_name` (`Reflex Flick - Easy` fixture → `Some("Reflex Flick - Easy")`), `sections_in_order` (headers equal `["Aim Profile","Aim Profile","Bot Profile","Character Profile","Character Profile","Dodge Profile","Weapon Profile","Weapon Profile","Weapon Ability Profile"]` for that fixture), `set_changes_only_one_line` (set `Timelimit` to `30.0`; serialized output differs from input in exactly that line), `map_data_untouched` (`map_data` starts with `[Map Data]` and is byte-equal to the input tail), `unknown_keys_survive`, `duplicate_keys_get_first`.
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement; split on `\n` keeping `\r` inside `ending`; a line whose content (after trimming `\r`) is exactly `[Map Data]` ends parsing and everything from it is `map_data`.
- [ ] **Step 4:** Run → PASS. Also add a full real file < 2 MB under `tests/fixtures/large/` (largest local scenario is ~1 MB) with Steam IDs scrubbed if any.
- [ ] **Step 5:** Commit `feat(formats): lossless .sce and profile parser`.

### Task 3: Install discovery (`config.rs`)

**Files:** Modify `src/config.rs`; Test: unit tests in module, `tests/fixtures/steam/libraryfolders.vdf` (trimmed real file, contentid scrubbed).

**Interfaces:**
- Produces:
  - `pub struct Config { pub install_root: PathBuf, pub workshop_root: Option<PathBuf>, pub writes_enabled: bool, pub log_dir: PathBuf, pub notes: Vec<String> }`.
  - `impl Config { pub fn resolve() -> Result<Config>; pub fn resolve_with(env: &dyn Fn(&str) -> Option<String>, steam_path: Option<PathBuf>) -> Result<Config>; pub fn savegames_dir(&self) -> PathBuf /* install_root/FPSAimTrainer/Saved/SaveGames */; pub fn scenarios_dir(&self) -> PathBuf; pub fn playlists_dir(&self) -> PathBuf; pub fn stats_dir(&self) -> PathBuf /* install_root/FPSAimTrainer/stats */; pub fn profiles_dir(&self, kind: ProfileKind) -> PathBuf }`.
  - `pub enum ProfileKind { Bot, Character, Weapon, Dodge, Aim, Ability }` (serde lowercase, schemars) with `pub fn extensions(&self) -> &'static [&'static str]` (`ability` → `["abilmov","abilwep"]`) and folder names from the brief table.
  - `pub fn parse_library_folders(text: &str) -> Vec<(PathBuf, Vec<String>)>` (library path, app ids).
  - `#[cfg(windows)] fn steam_path_from_registry() -> Option<PathBuf>` (winreg `HKCU\Software\Valve\Steam`, value `SteamPath`); `resolve()` passes it plus `std::env::var` into `resolve_with`.
- Rules: order is `KOVAAKS_PATH` → Steam (library containing app `824270` → `<lib>/steamapps/common/FPSAimTrainer`) → default path. If `KOVAAKS_PATH` is set but missing → `Error::EnvPathMissing`. Workshop root per design item 1 (`KOVAAKS_WORKSHOP_PATH` override; absent → `None` + note). `writes_enabled` iff `KOVAAKS_MCP_WRITE == "1"`. `log_dir`: `KOVAAKS_MCP_LOG_DIR` → `%LOCALAPPDATA%\kovaaks-mcp` → `$XDG_DATA_HOME/kovaaks-mcp` → `$HOME/.local/share/kovaaks-mcp`.

- [ ] **Step 1: Failing tests:** `env_path_wins`, `env_path_missing_is_error` (error Display contains `KOVAAKS_PATH`), `steam_library_with_824270_used` (tempdir steam with vdf pointing to a second tempdir library containing the game folder), `falls_back_to_default_then_errors` (`InstallNotFound` lists all tried paths), `writes_enabled_only_for_1` (`"1"` → true; `"true"`, `"0"`, unset → false), `workshop_root_derived` and `workshop_override`, `parse_library_folders_real_fixture` (contains `824270` in library `C:\\Program Files (x86)\\Steam`).
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit `feat(config): install path discovery via env, Steam, default`.

### Task 4: Playlist + stats formats

**Files:** Modify `src/formats/playlist.rs`, `src/formats/stats_csv.rs`; Create `tests/fixtures/playlists/*.json` (2 real files, `authorSteamId` → `76561190000000000`), `tests/fixtures/stats/*.csv`: one real file, one real file whose scenario name contains ` - ` (e.g. `4BK - 3D Click Adapt - Challenge - ...`), one with summary keys `Score:` and `Hit Count:` removed, one truncated mid kill table, one non-challenge name `Foo - Free Play - 2026.01.01-00.00.00 Stats.csv`.

**Interfaces:**
- Produces (`playlist.rs`):
  - `pub struct Playlist { playlist_name: String, playlist_id: i64, author_steam_id: String, author_name: String, scenario_list: Vec<PlaylistEntry>, description: String, has_offline_scenarios: bool, has_edited: bool, share_code: String, version: i64, updated: i64, is_private: bool, extra: serde_json::Map<String, Value> /* #[serde(flatten)] */ }` — all `pub`, camelCase renames per brief JSON, `#[serde(default)]` on fields; `pub struct PlaylistEntry { pub scenario_name: String, #[serde(rename = "play_Count")] pub play_count: u32 }`.
  - `pub fn parse(bytes: &[u8]) -> std::result::Result<Playlist, String>`; `pub fn to_json(p: &Playlist) -> String` (tab indent, field order as in brief).
- Produces (`stats_csv.rs`):
  - `pub struct KillRow { pub kill: u32, pub timestamp: String, pub bot: String, pub weapon: String, pub ttk: Option<f64>, pub shots: u32, pub hits: u32, pub accuracy: f64, pub damage_done: f64, pub damage_possible: f64, pub efficiency: f64, pub cheated: bool, pub overshots: u32 }`.
  - `pub struct WeaponRow { pub weapon: String, pub shots: u32, pub hits: u32, pub damage_done: f64, pub damage_possible: f64 }`.
  - `pub struct StatsFile { pub file_name: String, pub scenario: String, pub played_at: chrono::NaiveDateTime, pub kills: Vec<KillRow>, pub weapons: Vec<WeaponRow>, pub summary: BTreeMap<String, String> }` with accessors `score(), avg_ttk(), horiz_sens(), vert_sens(), fov(), accuracy() -> Option<f64>`, `kills_count(), dpi() -> Option<u32>`, `sens_scale(), crosshair(), game_version(), resolution() -> Option<String>`.
  - `pub fn parse_file_name(name: &str) -> Option<(String, chrono::NaiveDateTime)>` (rsplit on ` - Challenge - `, strip ` Stats.csv`).
  - `pub fn parse(file_name: &str, bytes: &[u8]) -> std::result::Result<StatsFile, String>`.
  - `pub struct SkippedFile { pub file: String, pub reason: String }` (Serialize); `pub fn load_dir(dir: &Path) -> (Vec<StatsFile>, Vec<SkippedFile>)` sorted by `played_at`.
- Layout per design item 3. A truncated kill table keeps the rows that parse; a file with no summary block still parses (accessors `None`). Bad rows are dropped, not fatal.

- [ ] **Step 1: Failing tests:** playlist `parse_real_fixture`, `roundtrip_semantic` (parse → to_json → parse equal), `unknown_fields_preserved`, `to_json_uses_tabs`. Stats: `parse_file_name_with_dash_in_name` (→ `"4BK - 3D Click Adapt"`, `2026-06-27 17:23:20`), `parse_real_fixture` (score 72.0, kills 72, accuracy ≈ 72/85, dpi 1600, fov 103.0, sens_scale `Overwatch`, weapons `[BB Gun,85,72,72.0,85.0]`, kills.len() 72), `missing_summary_keys_are_none`, `truncated_file_keeps_parsed_rows`, `skips_non_challenge_filename` (in `load_dir` skipped list with reason), `load_dir_sorted_and_reports_skips`.
- [ ] **Step 2:** FAIL. **Step 3:** Implement (use `csv` reader with `flexible(true)` per block). **Step 4:** PASS.
- [ ] **Step 5:** Commit `feat(formats): playlist JSON and stats CSV parsers`.

### Task 5: Library scan + `get_status` + library tools

**Files:** Modify `src/library.rs`, `src/server.rs`; Create `tests/common/mod.rs` (fake install builder), `tests/library_tools.rs`, insta snapshots under `tests/snapshots/`.

**Interfaces:**
- Consumes: Task 2 `parse`/`Section::get`, Task 3 `Config`, `ProfileKind`, Task 4 `Playlist`, `load_dir`.
- Produces:
  - `pub enum Source { Local, Workshop }` (serde lowercase).
  - `pub struct ScenarioInfo { pub name: String, pub file_name: String, pub path: PathBuf, pub source: Source, pub workshop_id: Option<String>, pub game_tag: String, pub difficulty_tag: String, pub authors_tag: String, pub timelimit: Option<f64>, pub bot_count: usize, pub description: String, pub map_name: String, pub map_data_size: usize }` (Serialize; `path` skipped in JSON).
  - `pub struct PlaylistInfo { pub name: String, pub file_name: String, pub scenarios: Vec<String>, pub present: Vec<String>, pub missing: Vec<String>, pub description: String }`.
  - `pub struct Library { pub scenarios: Vec<ScenarioInfo>, pub duplicates: Vec<String>, pub playlists: Vec<PlaylistInfo>, pub skipped: Vec<SkippedFile> }`; `impl Library { pub fn scan(cfg: &Config) -> Result<Library>; pub fn find_scenario(&self, name: &str) -> Option<&ScenarioInfo> /* case-insensitive exact */; pub fn name_taken(&self, name: &str) -> bool }`.
  - `pub enum Match { Exact(String), Candidates(Vec<String>), NoMatch }`; `pub fn fuzzy_match(query: &str, names: &[String]) -> Match` (case-insensitive exact → unique substring → up to 10 candidates).
  - `pub struct ProfileInfo { pub name: String, pub file_name: String, pub fields: BTreeMap<String, String> }`; `pub fn list_profiles(cfg: &Config, kind: ProfileKind) -> Result<Vec<ProfileInfo>>` (key fields: first 6 keys after `Name`).
  - `pub fn scenario_detail(lib: &Library, name: &str, include_sections: &[String]) -> Result<serde_json::Value>` (top keys map; requested sections as `{"header", "name", "keys"}`; `map_name` + `map_data_size`; never map bytes. `include_sections` values: `"top"`, `"all"`, or a header like `"Bot Profile"`).
  - `pub fn status(cfg: &Config, lib: &Library) -> serde_json::Value` (install path, workshop path, writes_enabled, counts of local/workshop scenarios, playlists, stats files, game_version from newest stats file, notes).
  - `tests/common/mod.rs`: `pub struct FakeInstall { pub dir: TempDir, pub cfg: Config }` with `FakeInstall::new() -> Self` (creates folder tree, copies fixtures for scenarios/playlists/stats/profiles, a workshop folder with one `.sce` under `123456/`) and `pub fn with_writes(self) -> Self`.
- Server tools: `get_status`, `list_local_scenarios(query, tag, limit=50)`, `get_scenario(name, include_sections=["top"])`, `list_playlists`, `get_playlist(name)`, `list_profiles(kind)`. Install errors become `error_result` sentences.

- [ ] **Step 1: Failing tests** (`tests/library_tools.rs`): `scan_finds_local_and_workshop`, `workshop_id_set`, `duplicate_names_reported`, `playlist_present_and_missing`, `fuzzy_exact_substring_ambiguous` (unit), `scenario_detail_never_contains_map_data` (JSON string does not contain `reflex map version`), `list_profiles_bot`, `status_snapshot` (insta JSON with paths redacted).
- [ ] **Step 2:** FAIL. **Step 3:** Implement library + tool wrappers. **Step 4:** PASS (`cargo insta accept` only after inspecting snapshots).
- [ ] **Step 5:** Commit `feat(library): scan local and workshop scenarios, library tools`.

### Task 6: Analytics + analytics tools

**Files:** Modify `src/analytics.rs`, `src/server.rs`; Create `tests/analytics_tools.rs`.

**Interfaces:**
- Consumes: `StatsFile`, `Library`, `fuzzy_match`, `Match`.
- Produces:
  - `pub struct Run { pub scenario: String, pub played_at: NaiveDateTime, pub score: Option<f64>, pub accuracy: Option<f64>, pub kills: Option<u32>, pub avg_ttk: Option<f64>, pub sens: Option<f64>, pub sens_scale: Option<String>, pub dpi: Option<u32>, pub fov: Option<f64>, pub crosshair: Option<String> }` + `impl From<&StatsFile> for Run`.
  - `pub enum Category { Clicking, Tracking, Switching, Other }`; `pub fn categorize(name: &str, game_tag: &str) -> (Category, Option<&'static str>)` using one `const CATEGORY_KEYWORDS` table exactly as design item 2.
  - `pub enum SortBy { LastPlayed, Plays, Name }`, `pub enum Window { D7, D30, All }` (serde `"7d"`, `"30d"`, `"all"`).
  - Functions (all pure over `&[Run]`, return Serialize structs): `played_scenarios(runs, lib: &Library, sort_by, limit)`, `history(runs, scenario: &str, limit) -> Result<…>` (`Error::Ambiguous` → server returns candidates as a normal JSON result `{ "ambiguous": true, "candidates": [...] }`), `personal_bests(runs, scenario: Option<&str>)`, `progress(runs, scenario, window)` (first-N vs last-N average with N = min(5, runs/2), best, least-squares slope per run, population stdev, run count; window relative to newest run), `sessions(runs, since: Option<NaiveDate>, until: Option<NaiveDate>)` (gap > 30 min splits; PB hit = run that set a new running max for its scenario), `settings_history(runs)` (one entry per change of sens/sens_scale/dpi/fov/crosshair, with date and old/new), `weaknesses(runs, lib, min_runs)` (per scenario with ≥ min_runs: PB, recent avg of last 5, ratio recent/PB, slope of last 10, status `declining` if slope < 0 and ratio < 0.9, `stagnating` if |slope| small (< 0.5 % of PB per run) and no PB in last 10 runs, else `improving`; grouped by category with matched keyword).
- Server tools: `list_played_scenarios`, `get_scenario_history`, `get_personal_bests`, `get_progress`, `summarize_sessions`, `find_weaknesses`, `get_settings_history`, with brief's argument names and defaults.

- [ ] **Step 1: Failing tests** with synthetic `Run` vectors: `pb_picks_max_and_date`, `sessions_split_on_31_min_gap_not_29`, `trend_slope_positive_for_rising_scores` (scores 10,20,30 → slope 10.0), `progress_window_relative_to_newest`, `history_ambiguous_returns_candidates`, `settings_change_detected_once`, `weakness_declining`, `categorize_keywords` (`("1wall 6targets small","")` → Clicking; `("Smoothbot","")` → Tracking; `("waldoTS","")` → Switching; `("Foo","")` → Other), `played_scenarios_sorts` and one insta snapshot of `find_weaknesses` JSON.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS.
- [ ] **Step 5:** Commit `feat(analytics): history, PBs, progress, sessions, settings, weaknesses`.

### Task 7: Safety (`safety.rs`)

**Review:** per-task — security

**Files:** Modify `src/safety.rs`; Create `tests/safety.rs`.

**Interfaces:**
- Consumes: `Config`.
- Produces:
  - `pub enum WriteDir { Scenarios, Playlists }`.
  - `pub fn sanitize_file_stem(name: &str) -> Result<String>`: remove `<>:"/\|?*` and control chars, trim spaces and trailing dots; reject empty result, `.`/`..`, Windows reserved stems (`CON PRN AUX NUL COM1-9 LPT1-9`, case-insensitive, also with extension), and stems > 200 bytes → `Error::UnsafePath`.
  - `pub fn resolve_target(cfg: &Config, dir: WriteDir, file_name: &str) -> Result<PathBuf>`: `file_name` must equal its own sanitised form + allowed extension (`.sce` or `.json`) and contain no separators; canonicalize the folder; reject if the folder or any ancestor up to `install_root` is a symlink/junction (`symlink_metadata`), if the canonical folder isn't the canonical `scenarios_dir`/`playlists_dir`, or if the target exists (`Error::AlreadyExists`).
  - `pub fn write_new_file(cfg: &Config, dir: WriteDir, file_name: &str, bytes: &[u8]) -> Result<PathBuf>`: `WritesDisabled` unless `cfg.writes_enabled`; `OpenOptions::new().write(true).create_new(true)`; on success append `"<RFC3339 local time>\t<path>\n"` to `cfg.log_dir/writes.log` (creating dir).
- [ ] **Step 1: Failing tests:** `rejects_reserved_names`, `strips_trailing_dots_and_spaces`, `strips_forbidden_chars`, `rejects_dotdot_and_absolute` (`..\\x.sce`, `C:\\x.sce`, `/etc/x.sce`), `rejects_existing_target`, `refuses_when_writes_disabled` (no file created), `create_new_never_overwrites` (pre-create file → `AlreadyExists`, content unchanged), `writes_log_line`, `#[cfg(unix)] rejects_symlinked_scenarios_dir`, `#[cfg(windows)]` same with `std::os::windows::fs::symlink_dir` skipped gracefully if privilege missing.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS.
- [ ] **Step 5:** Commit `feat(safety): guarded create-only writes with write log`.

### Task 8: Generation + generation tools

**Review:** per-task — persisted format, destructive-operation guard

**Files:** Modify `src/generate.rs`, `src/server.rs`; Create `tests/generate_tools.rs`.

**Interfaces:**
- Consumes: Tasks 2, 4, 5, 7 interfaces.
- Produces:
  - `pub struct VariantRequest { pub template: String, pub new_name: String, pub overrides: BTreeMap<String, String>, pub profile_overrides: Option<BTreeMap<String, BTreeMap<String, String>>>, pub allow_new_keys: bool, pub dry_run: bool }`.
  - `pub struct GenerateResult { pub target_path: String, pub written: bool, pub diff: String, pub warnings: Vec<String>, pub notes: Vec<String> }` (`notes` always includes the brief's "KovaaK's may need a restart or a refresh of the Offline Scenarios tab" sentence).
  - `pub fn create_scenario_variant(cfg: &Config, lib: &Library, req: &VariantRequest) -> Result<GenerateResult>`.
  - `pub fn create_playlist(cfg: &Config, lib: &Library, name: &str, scenarios: &[String], description: &str, dry_run: bool) -> Result<GenerateResult>`.
- Rules: template resolved via `fuzzy_match` over library names (ambiguous → `Error::Ambiguous`); `new_name` taken in library (case-insensitive) → `Validation`; override key absent in template → `Validation` unless `allow_new_keys` (then `insert` with document line ending); `Name` and `AuthorsTag` not overridable; per-bot keys `BotMaxLives`, `BotTeams` must have `;`-count equal to `AddedBots` after overrides; if old value parses as f64 the new must too, if old is `true`/`false` the new must be too; profile override key format `"<Header>:<Name>"`; `AuthorsTag` → `kovaaks-mcp` if empty else `<old>, kovaaks-mcp`; `map_data` copied verbatim; diff via `similar` unified diff of the text before `[Map Data]` only; dry-run works with writes disabled (adds a warning that real writes need `KOVAAKS_MCP_WRITE=1`); real write → `write_new_file(.., "<sanitized new_name>.sce", ..)`. Playlist: each name resolved case-insensitively to the library name; unknown → warning "may be an online-only scenario"; `hasOfflineScenarios` = any resolved scenario has `Source::Local`; `playlistId` 0, `shareCode` "", `authorSteamId` "", `authorName` "kovaaks-mcp", `version` 1, `updated` = now unix secs, `isPrivate` true, `hasEdited` false, `play_Count` 1; playlist name taken by an existing playlist → `Validation`.
- Server tools: `create_scenario_variant` (args per brief + `allow_new_keys=false`), `create_playlist`.

- [ ] **Step 1: Failing tests** on `FakeInstall`: `dry_run_diff_shows_name_and_timelimit` (diff contains `-Timelimit=60.0` and `+Timelimit=30.0`, nothing written), `real_write_roundtrip` (written bytes parse; `map_data` equals template's; CRLF everywhere; AuthorsTag ends `kovaaks-mcp`), `rejects_name_collision_local_and_workshop`, `rejects_unknown_key_unless_allowed`, `rejects_bad_number`, `per_bot_length_mismatch_rejected`, `profile_override_applies_to_named_section`, `write_disabled_without_env`, `path_escape_new_name_rejected` (`..\\..\\evil`), `existing_files_untouched` (hash + mtime of every pre-existing file in the fake tree equal before/after a real write), `playlist_matches_case_insensitively`, `playlist_unknown_scenario_warns`, `playlist_json_schema_snapshot` (insta, `updated` redacted).
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS.
- [ ] **Step 5:** Commit `feat(generate): scenario variants and playlists with dry-run diffs`.

### Task 9: Training suggestions + MCP prompts

**Files:** Modify `src/analytics.rs` (append), `src/server.rs`; Test in `tests/analytics_tools.rs`.

**Interfaces:**
- Consumes: `weaknesses`, `Category`, `Library`.
- Produces: `pub fn suggest_training_playlist(runs: &[Run], lib: &Library, focus: Option<Category>, minutes: u32) -> Suggestion` with `pub struct Suggestion { pub scenarios: Vec<SuggestedScenario { name, category, reason, est_minutes }>, pub total_minutes: f64 }`. Order: declining, then stagnating, then least-recently-played scenarios that exist locally; per-scenario time = timelimit (default 60 s) × 3 + 45 s; stop before exceeding `minutes`.
- Server: tool `suggest_training_playlist(focus=None, minutes=20)`; prompts `weekly_review` and `make_easier_variant(scenario)` via rmcp prompt router (text messages instructing which tools to call).

- [ ] **Step 1: Failing tests:** `suggestion_respects_minutes`, `suggestion_focus_filters_category`, `suggestion_orders_declining_first`; smoke test extended: `prompts/list` contains both prompts.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS.
- [ ] **Step 5:** Commit `feat: training playlist suggestions and MCP prompts`.

### Task 10: Docs + release

**Files:** Create `docs/TOOLS.md` (every tool: args, defaults, sample JSON from snapshots), `docs/FORMAT.md` (brief format section + design item 3/4 deltas + workshop location; in-game items marked "unverified in game"), `docs/MANUAL_TESTS.md` (owner checklist: generated variant shows in Offline Scenarios and plays; generated playlist loads; mtime comparison PowerShell one-liner before/after); Modify `README.md` (beginner guide per brief: download, `cargo install --git https://github.com/Vanzal/kovaaks-mcp`, Claude Desktop + OMP config snippets, enabling writes, example prompts, troubleshooting), `CHANGELOG.md` (`## [0.1.0] - <date>`), `Cargo.toml` version `0.1.0`.

- [ ] **Step 1:** Write docs. **Step 2:** `cargo build --release` → `target/release/kovaaks-mcp.exe` exists; run the smoke test against it.
- [ ] **Step 3:** Run `cargo llvm-cov --summary-only` if installed; record per-file coverage of `formats/`, `safety.rs`, `generate.rs` in the PR (target ≥ 85 %); add tests where below.
- [ ] **Step 4:** Commit `docs: tools, formats, README for 0.1.0`. Tagging `v0.1.0` happens after the owner's approval of the final review.

## Parallelism

Task 1 first. Then Tasks 2, 3, 4 in parallel (disjoint files). Task 7 after Task 3 (needs `Config`), in parallel with Task 5. Then 5 → 6 → 8 → 9 → 10 (each touches `server.rs`; 8 also needs 7).
