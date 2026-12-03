# Decisions

Short log of why things are the way they are. One line per dependency; add a
line here before adding any crate.

## Dependencies

- **rmcp `=3.12.1`**: the official Rust MCP SDK. Pinned to an exact version because its API changes between releases; upgrade deliberately and note it in the changelog. Features: `server` (tool system) and `transport-io` (stdio).
- **tokio**: async runtime that rmcp requires.
- **serde / serde_json**: reading and writing JSON (playlists, tool results).
- **schemars**: JSON Schemas for tool inputs; version 1, the one rmcp 3.12.1 uses, so the types match.
- **csv**: reading the per-kill table in stats files.
- **thiserror**: readable error enum in the library.
- **anyhow**: error handling in `main.rs` only.
- **chrono**: dates and times for runs, sessions and playlists.
- **similar**: text diffs for dry-run output.
- **tracing / tracing-subscriber**: logging to stderr only (stdout is the MCP channel); `env-filter` lets `RUST_LOG` control verbosity.
- **winreg** (Windows only): reads the Steam install path from the registry.
- **tempfile** (dev): fake KovaaK's install folders in tests, so tests never touch the real one.
- **insta** (dev, `json` feature): snapshot tests of tool output.

## Other

- **`.gitattributes` keeps fixtures byte-exact**: real `.sce` files use CRLF and the round-trip test compares bytes, so fixtures are marked `-text` and must not be converted on Windows or Ubuntu CI.
- **CI uses `actions/checkout@v7`**: this repository uses SHA-256 git object IDs, and checkout only supports those from v6.0.3 onward (actions/checkout#2439). Older versions fail with "couldn't find remote ref".
- **Minimum Rust 1.88** (`rust-version` in `Cargo.toml`): the playlist decoder uses `slice::as_chunks`, stable since 1.88, so older toolchains get a clear "requires rustc 1.88" message instead of a confusing compile error.
