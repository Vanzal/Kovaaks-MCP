# KovaaK's MCP — MVP Design

**Base spec:** `docs/specs/2026-12-03-kovaaks-mcp-brief.md` (the owner's full brief). Everything in the brief holds unless this document changes it. This document records what recon of the owner's real install changed, and the calls made on the owner's behalf.

## Intent

A local, single-binary (`kovaaks-mcp.exe`) MCP server over stdio that lets an AI assistant analyse a KovaaK's player's stats, browse their library, and create *new* scenario variants and playlists. Audience: the owner (beginner programmer, Windows 11, Steam) and other players who download the release exe with no runtime.

## Goals / non-goals / anti-goals

- Goals: everything in the brief's "MCP tools (MVP)" section, safety rules, testing and docs requirements, milestones 1–7.
- Non-goals: the brief's "out of scope" list (recorded in `docs/ROADMAP.md`).
- Anti-goals (failure even if it "works"): any modification of an existing file under the KovaaK's or Steam folders; any write to a workshop folder; any byte on stdout that is not MCP protocol; any real Steam ID or real stats file committed.

## Changes from the brief (from recon, 2026-12-03)

1. **Workshop scenarios are part of the library (read-only).** The owner's install has 28 `.sce` in `Saved\SaveGames\Scenarios` but 147 in `<steam library>\steamapps\workshop\content\824270\<workshop id>\*.sce` (one `.sce` per folder, only `.sce` files observed). `library.rs` scans both. Each scenario record carries `source: "local" | "workshop"` and, for workshop, `workshop_id`. Both count as "exists locally" for playlists, `list_played_scenarios` tag lookup, `find_weaknesses`, and as `create_scenario_variant` templates. Workshop folders are never write targets; `safety.rs` keeps only the brief's two allowed write folders. The workshop root is derived from the install root: `<install root>\..\..\workshop\content\824270` (install root is `<library>\steamapps\common\FPSAimTrainer`). Env var `KOVAAKS_WORKSHOP_PATH` overrides it; if it does not exist, workshop scanning is skipped with a note in `get_status`.
   - Name collisions: duplicates of the same `Name=` across local and workshop are allowed when reading (first local wins, others listed as `duplicates`). `create_scenario_variant` rejects a `new_name` that matches any scenario from either source (case-insensitive).
2. **`GameTag` is free text and often empty** (25 of ~70 sampled empty; values like `Reflex, Quake`, `click timing,flick,precise,...`, `Mouse Control`). `analytics.rs` derives a `category` per scenario: one of `Clicking`, `Tracking`, `Switching`, `Other` by case-insensitive keyword match over `GameTag` + scenario `Name`:
   - Tracking: `track`, `smooth`, `strafe`, `reactive`, `control`
   - Switching: `switch`, `ts` as a whole token, `target switch`, `tile`, `evasive`
   - Clicking: `click`, `flick`, `static`, `1w`, `wall`, `pasu`, `micro`, `popcorn`
   - First category with a hit in order Tracking, Switching, Clicking wins; none → `Other`. Scenarios without a local/workshop file → `Other`. `find_weaknesses` returns the matched keyword as part of its reasoning data. The keyword table lives in one `const` so it can be tuned.
3. **Stats CSV layout (verified on 115 real files):**
   - Block 1: per-kill header exactly as in the brief; TTK like `0.833172s`.
   - Block 2: header line `Weapon,Shots,Hits,Damage Done,Damage Possible,,Sens Scale,Horiz Sens,Vert Sens,FOV,Hide Gun,Crosshair,Crosshair Scale,Crosshair Color,ADS Sens,ADS Zoom Scale,Avg Target Scale,Avg Time Dilation` — the weapon table and a settings header share one line, separated by an empty column. Data rows only fill the first 5 columns plus a trailing comma (`BB Gun,85,72,72.0,85.0,`). Parse only columns up to the first empty header cell; ignore the rest.
   - Block 3: `Key:,Value` summary (Kills, Deaths, Fight Time, Time Remaining, Avg TTK, Damage Done, …, Score, Scenario, Hash, Game Version, Challenge Start, Pause Count, Pause Duration, Avg Target Scale, Avg Time Dilation).
   - Block 4: `Key:,Value` settings (Input Lag, Max FPS (config), Sens Scale, Sens Increment, Horiz Sens, Vert Sens, DPI, FOV, FOVScale, Hide Gun, Crosshair, Crosshair Scale, Crosshair Color, Resolution, Avg FPS, Resolution Scale).
   - Blocks 3 and 4 merge into one `BTreeMap<String,String>` (key without trailing `:`). Values may contain commas? Not observed; take everything after the first comma as the value.
   - Run timestamp = filename date `YYYY.MM.DD-HH.MM.SS`, local time (naive), parsed from the right of the filename. Scenario name = the filename part before ` - Challenge - `, cross-checked with summary `Scenario:` (summary wins when present).
   - Accuracy for a run = Hit Count / (Hit Count + Miss Count); `None` if both missing/zero.
4. **`.sce` observations:** CRLF confirmed; top-level keys then repeated sections (`[Aim Profile]` ×2, `[Bot Profile]`, `[Character Profile]` ×2, `[Dodge Profile]`, `[Weapon Profile]` ×2, `[Weapon Ability Profile]`, `[Map Data]` last). Real files up to ~1 MB. `Name=` inside sections identifies the profile; section override keys in `create_scenario_variant` use `"<Section Header>:<Name value>"`, e.g. `"Character Profile:target"`.
5. **Toolchain:** Rust 1.99.1 is installed at `C:\Users\noahb\.cargo\bin` but not on PATH in agent shells, and PATH there is `;`-separated Windows style; every shell command first runs `export PATH="C:\\Users\\noahb\\.cargo\\bin;$PATH"` (verified: `cargo --version` → 1.99.1). `rust-toolchain.toml` pins `channel = "stable"` (brief: stable toolchain) with `rustfmt`, `clippy` components. `rmcp` latest on crates.io is `3.12.1`; pin `rmcp = "=3.12.1"`.
6. **In-game verification** (playlist defaults load, variant playable, mtime check) cannot be performed by the agent; they become a written manual checklist in `docs/MANUAL_TESTS.md` that the owner runs, and FORMAT.md marks those items "unverified in game" until he reports back.

## Approach

One sensible way: the brief fixes the stack (Rust + `rmcp` + stdio) and the module layout. Alternatives (TypeScript/Python SDKs) are excluded by the single-exe requirement. The library crate holds all logic; `server.rs` is a thin `rmcp` tool router; integration tests drive the library against `tempfile` fake install trees.

## Calls made for the owner

- Workshop scanning (item 1) and the category keyword table (item 2).
- Read caching: the library and stats are re-scanned on every tool call (115 stats files, ~175 scenarios: cheap; parsing `.sce` stops at `[Map Data]` header for read tools so ~1 MB map blobs are not scanned line-by-line beyond finding the header). No cache, no file watcher in MVP.
- `get_scenario_history` fuzzy match: exact case-insensitive → unique substring → else return `candidates` (max 10).
- Sessions: gap > 30 min between consecutive run timestamps starts a new session; a run's "end" = filename timestamp (no duration known beyond Fight Time).
- Trend slope: least-squares slope of score vs run index over the window, reported per run.
- Windows of `get_progress`: `7d`/`30d` relative to the newest run timestamp in the data (not wall clock), so tests are deterministic.
- `suggest_training_playlist`: picks scenarios from `find_weaknesses` (declining/stagnating first), filling `minutes` using each scenario's `Timelimit` (default 60 s) × 3 plays + 15 s overhead per play; `focus` filters by derived category.
- Write log path: `%LOCALAPPDATA%\kovaaks-mcp\writes.log`; on non-Windows `$XDG_DATA_HOME` or `~/.local/share/kovaaks-mcp/writes.log`; `KOVAAKS_MCP_LOG_DIR` overrides (used by tests).
- Git: branch `feat/mvp-<milestone>` per milestone, PR into `main` via `gh`, merged by the agent after CI green. `main` gets an initial empty commit so PRs have a base.
- `rmcp` version: latest published on crates.io at build time, pinned with `=`; noted in DECISIONS.md and CHANGELOG.

## Left to the builder

Internal type names beyond the plan's interfaces, exact JSON field names of tool outputs (snake_case, documented in TOOLS.md), test fixture contents (trimmed from real files, Steam IDs replaced with `76561190000000000`).
