## What and why

<!-- Plain language: what changed, and why. -->

## Checklist

- [ ] `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass
- [ ] Tests added (a regression test for every bug fix)
- [ ] `CHANGELOG.md` updated under `## [Unreleased]`

## Safety checklist

- [ ] No writes to or deletes of existing files in the KovaaK's folder
- [ ] No `println!`/`print!` (stdout is the MCP channel)
- [ ] No real Steam IDs or real stats files in the repo or fixtures
