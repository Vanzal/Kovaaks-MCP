# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- Project scaffold: an MCP server that talks over stdio and offers a `ping` tool.
- Shared error type with readable messages.
- GitHub Actions CI (Windows and Ubuntu) and a release workflow for `kovaaks-mcp.exe`.
- Issue templates, pull request template and project docs.
- Lossless `.sce`/profile parser that preserves every byte, including `[Map Data]`.
- Parsers for KovaaK's playlist JSON (UTF-8 and UTF-16) and multi-block stats CSV files, tolerant of bad or truncated files.
- Install discovery: `KOVAAKS_PATH`, Steam library lookup (app 824270), default path; `KOVAAKS_WORKSHOP_PATH`, `KOVAAKS_MCP_WRITE` and `KOVAAKS_MCP_LOG_DIR` settings.
- Read-only library tools: `get_status`, `list_local_scenarios`, `get_scenario`, `list_playlists`, `get_playlist` and `list_profiles`, covering local and Steam Workshop scenarios.
- Guarded write layer: new scenario and playlist files can only be created (never overwritten) inside the real Scenarios/Playlists folders, only when writing is enabled, and every write is logged.
- Read-only stats tools: `list_played_scenarios`, `get_scenario_history`, `get_personal_bests`, `get_progress`, `summarize_sessions`, `find_weaknesses` and `get_settings_history`.
- Generation tools `create_scenario_variant` and `create_playlist`: preview a change as a diff (the default), then create it as a brand-new file once writing is switched on with `KOVAAKS_MCP_WRITE=1`.
- `suggest_training_playlist` tool and the `weekly_review` and `make_easier_variant` prompts, so the assistant can plan a practice session from what you are weak at.
