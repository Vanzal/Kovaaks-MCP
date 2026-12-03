//! The most important test in the repo: parsing then serializing must give
//! back the exact same bytes, so we never corrupt a player's scenario.

use std::fs;
use std::path::Path;

use kovaaks_mcp::formats::ini_like::{parse, serialize};

fn assert_roundtrip(bytes: &[u8], what: &str) {
    let out = serialize(&parse(bytes));
    assert!(out == bytes, "round trip changed the bytes of {what}");
}

fn roundtrip_dir(dir: &Path) {
    let mut count = 0;
    for entry in fs::read_dir(dir).expect("fixture dir should exist") {
        let path = entry.unwrap().path();
        if path.is_file() {
            let bytes = fs::read(&path).unwrap();
            assert_roundtrip(&bytes, &path.display().to_string());
            count += 1;
        }
    }
    assert!(count > 0, "no fixtures found in {}", dir.display());
}

fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

#[test]
fn roundtrip_all_fixtures() {
    roundtrip_dir(&fixtures().join("scenarios"));
    roundtrip_dir(&fixtures().join("profiles"));
}

#[test]
fn roundtrip_lf_only() {
    assert_roundtrip(b"Name=A\nTimelimit=60.0\n[Weapon Profile]\nName=W\n", "lf");
}

#[test]
fn roundtrip_no_trailing_newline() {
    assert_roundtrip(b"Name=A\r\nTimelimit=60.0", "no trailing newline");
    assert_roundtrip(b"Name=A\r\n[Map Data]\r\nbytes", "map data no newline");
}

#[test]
fn roundtrip_bom() {
    assert_roundtrip(b"\xEF\xBB\xBFName=A\r\nX=1\r\n", "bom");
}

#[test]
fn roundtrip_odd_input() {
    assert_roundtrip(b"", "empty");
    assert_roundtrip(b"\n\n\r\n", "blank lines");
    assert_roundtrip(b"a\rb\r\r\n\xFF\xFE=\x00\n", "stray CR and binary");
}

#[test]
fn roundtrip_large_if_present() {
    let dir = fixtures().join("large");
    if dir.exists() {
        roundtrip_dir(&dir);
    }
}
