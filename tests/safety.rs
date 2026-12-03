//! Tests for the write guards. Every test builds its own temporary
//! KovaaK's folder; the real install is never touched.

use std::fs;
use std::path::PathBuf;

use kovaaks_mcp::config::Config;
use kovaaks_mcp::error::Error;
use kovaaks_mcp::safety::{resolve_target, sanitize_file_stem, write_new_file, WriteDir};

/// A fake install with empty Scenarios and Playlists folders.
fn fake_install(writes_enabled: bool) -> (tempfile::TempDir, Config) {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = Config {
        install_root: tmp.path().join("FPSAimTrainer"),
        workshop_root: None,
        writes_enabled,
        log_dir: tmp.path().join("logs"),
        notes: vec![],
    };
    fs::create_dir_all(cfg.scenarios_dir()).unwrap();
    fs::create_dir_all(cfg.playlists_dir()).unwrap();
    (tmp, cfg)
}

fn is_unsafe(err: &Error) -> bool {
    matches!(err, Error::UnsafePath(_))
}

#[test]
fn rejects_reserved_names() {
    for name in [
        "CON",
        "con",
        "PRN",
        "AUX",
        "NUL",
        "COM1",
        "com9",
        "LPT1",
        "lpt9",
        "CON.txt",
        "nul.tar.gz",
        "Aux .x",
    ] {
        let err = sanitize_file_stem(name).unwrap_err();
        assert!(is_unsafe(&err), "{name} should be rejected, got {err}");
    }
    // Names that merely start with a reserved word are fine.
    assert_eq!(sanitize_file_stem("CONSOLE").unwrap(), "CONSOLE");
    assert_eq!(sanitize_file_stem("COM10").unwrap(), "COM10");
}

#[test]
fn rejects_empty_dot_and_too_long() {
    for name in ["", "   ", ".", "..", "...", "<>:|?*", "\u{1}\u{2}"] {
        assert!(
            is_unsafe(&sanitize_file_stem(name).unwrap_err()),
            "{name:?}"
        );
    }
    assert!(sanitize_file_stem(&"a".repeat(200)).is_ok());
    assert!(is_unsafe(
        &sanitize_file_stem(&"a".repeat(201)).unwrap_err()
    ));
    // The limit counts bytes, not characters: 101 two-byte chars is 202 bytes.
    assert!(is_unsafe(
        &sanitize_file_stem(&"é".repeat(101)).unwrap_err()
    ));
}

#[test]
fn strips_trailing_dots_and_spaces() {
    assert_eq!(
        sanitize_file_stem("  My Scenario. . ").unwrap(),
        "My Scenario"
    );
    assert_eq!(sanitize_file_stem("name...").unwrap(), "name");
    assert_eq!(sanitize_file_stem("a.b").unwrap(), "a.b");
}

#[test]
fn strips_forbidden_chars() {
    assert_eq!(
        sanitize_file_stem("a<b>c:d\"e/f\\g|h?i*j\tk\nl").unwrap(),
        "abcdefghijkl"
    );
}

#[test]
fn rejects_dotdot_and_absolute() {
    let (_tmp, cfg) = fake_install(true);
    for name in [
        "..\\x.sce",
        "C:\\x.sce",
        "/etc/x.sce",
        "../x.sce",
        "sub/x.sce",
        "sub\\x.sce",
        "x.json",     // wrong extension for Scenarios
        "x",          // no extension
        ".sce",       // empty stem
        "con.sce",    // reserved
        "x .sce",     // not already in sanitised form
        "x.sce.sce.", // trailing dot
    ] {
        let err = resolve_target(&cfg, WriteDir::Scenarios, name).unwrap_err();
        assert!(is_unsafe(&err), "{name} should be unsafe, got {err}");
    }
    let err = resolve_target(&cfg, WriteDir::Playlists, "x.sce").unwrap_err();
    assert!(is_unsafe(&err), "{err}");
}

#[test]
fn accepts_plain_names_in_the_right_folder() {
    let (_tmp, cfg) = fake_install(true);
    let sce = resolve_target(&cfg, WriteDir::Scenarios, "My Scenario.sce").unwrap();
    assert_eq!(sce, cfg.scenarios_dir().join("My Scenario.sce"));
    let json = resolve_target(&cfg, WriteDir::Playlists, "Warmup.json").unwrap();
    assert_eq!(json, cfg.playlists_dir().join("Warmup.json"));
}

#[test]
fn rejects_existing_target() {
    let (_tmp, cfg) = fake_install(true);
    fs::write(cfg.scenarios_dir().join("a.sce"), "x").unwrap();
    let err = resolve_target(&cfg, WriteDir::Scenarios, "a.sce").unwrap_err();
    assert!(matches!(err, Error::AlreadyExists(_)), "{err}");
}

#[test]
fn refuses_when_writes_disabled() {
    let (_tmp, cfg) = fake_install(false);
    let err = write_new_file(&cfg, WriteDir::Scenarios, "a.sce", b"data").unwrap_err();
    assert!(matches!(err, Error::WritesDisabled), "{err}");
    assert_eq!(fs::read_dir(cfg.scenarios_dir()).unwrap().count(), 0);
    assert!(!cfg.log_dir.exists(), "nothing should be logged either");
}

#[test]
fn create_new_never_overwrites() {
    let (_tmp, cfg) = fake_install(true);
    let path = cfg.scenarios_dir().join("a.sce");
    fs::write(&path, "original").unwrap();
    let err = write_new_file(&cfg, WriteDir::Scenarios, "a.sce", b"new").unwrap_err();
    assert!(matches!(err, Error::AlreadyExists(_)), "{err}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "original");
    assert!(!cfg.log_dir.join("writes.log").exists());
}

#[test]
fn writes_new_file_and_log_line() {
    let (_tmp, cfg) = fake_install(true);
    let path = write_new_file(&cfg, WriteDir::Playlists, "Warmup.json", b"{}").unwrap();
    assert_eq!(path, cfg.playlists_dir().join("Warmup.json"));
    assert_eq!(fs::read(&path).unwrap(), b"{}");

    let log = fs::read_to_string(cfg.log_dir.join("writes.log")).unwrap();
    assert!(log.ends_with('\n'));
    let line = log.trim_end_matches('\n');
    let (time, logged) = line.split_once('\t').expect("tab-separated");
    assert!(
        chrono::DateTime::parse_from_rfc3339(time).is_ok(),
        "not RFC3339: {time}"
    );
    assert_eq!(PathBuf::from(logged), path);

    // A second write appends rather than replacing.
    write_new_file(&cfg, WriteDir::Scenarios, "b.sce", b"x").unwrap();
    let log = fs::read_to_string(cfg.log_dir.join("writes.log")).unwrap();
    assert_eq!(log.lines().count(), 2);
}

#[cfg(unix)]
#[test]
fn rejects_symlinked_scenarios_dir() {
    let (tmp, cfg) = fake_install(true);
    let elsewhere = tmp.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::remove_dir(cfg.scenarios_dir()).unwrap();
    std::os::unix::fs::symlink(&elsewhere, cfg.scenarios_dir()).unwrap();

    let err = write_new_file(&cfg, WriteDir::Scenarios, "a.sce", b"x").unwrap_err();
    assert!(is_unsafe(&err), "{err}");
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn rejects_symlinked_ancestor() {
    let (tmp, cfg) = fake_install(true);
    // Replace SaveGames with a link to a copy of the tree.
    let moved = tmp.path().join("moved");
    fs::rename(cfg.savegames_dir(), &moved).unwrap();
    std::os::unix::fs::symlink(&moved, cfg.savegames_dir()).unwrap();

    let err = resolve_target(&cfg, WriteDir::Scenarios, "a.sce").unwrap_err();
    assert!(is_unsafe(&err), "{err}");
}

#[cfg(windows)]
#[test]
fn rejects_symlinked_scenarios_dir() {
    let (tmp, cfg) = fake_install(true);
    let elsewhere = tmp.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::remove_dir(cfg.scenarios_dir()).unwrap();
    if let Err(e) = std::os::windows::fs::symlink_dir(&elsewhere, cfg.scenarios_dir()) {
        // Creating symlinks needs Developer Mode or admin rights. Without
        // them there is nothing to test, so skip quietly.
        assert!(
            e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(1314),
            "unexpected error creating symlink: {e}"
        );
        return;
    }

    let err = write_new_file(&cfg, WriteDir::Scenarios, "a.sce", b"x").unwrap_err();
    assert!(is_unsafe(&err), "{err}");
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[cfg(windows)]
#[test]
fn rejects_junctioned_scenarios_dir() {
    // Junctions need no privilege; `mklink /J` creates one.
    let (tmp, cfg) = fake_install(true);
    let elsewhere = tmp.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::remove_dir(cfg.scenarios_dir()).unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(cfg.scenarios_dir())
        .arg(&elsewhere)
        .output();
    match made {
        Ok(out) if out.status.success() => {}
        _ => return, // cannot create a junction here, so skip
    }

    let err = write_new_file(&cfg, WriteDir::Scenarios, "a.sce", b"x").unwrap_err();
    assert!(is_unsafe(&err), "{err}");
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[test]
fn strips_invisible_format_characters() {
    // Right-to-left override, zero-width space, BOM, soft hyphen.
    assert_eq!(
        sanitize_file_stem("a\u{202E}b\u{200B}c\u{FEFF}d\u{00AD}e\u{2066}f").unwrap(),
        "abcdef"
    );
    // Only invisible characters left means empty, which is rejected.
    assert!(is_unsafe(
        &sanitize_file_stem("\u{202E}\u{200B}").unwrap_err()
    ));
    // Hiding a reserved name behind invisible characters does not work.
    assert!(is_unsafe(&sanitize_file_stem("C\u{200B}ON").unwrap_err()));
}

#[test]
fn rejects_more_reserved_names() {
    for name in [
        "CONIN$",
        "conout$",
        "COM\u{B9}",
        "COM\u{B2}.txt",
        "LPT\u{B3}",
        "lpt\u{B9}",
    ] {
        let err = sanitize_file_stem(name).unwrap_err();
        assert!(is_unsafe(&err), "{err} {name}");
    }
}

#[cfg(windows)]
#[test]
fn folder_case_difference_is_accepted_on_windows() {
    let (_tmp, mut cfg) = fake_install(true);
    // Same folder, different letter case in the configured root.
    let upper = cfg.install_root.to_string_lossy().to_uppercase();
    cfg.install_root = PathBuf::from(upper);
    assert!(resolve_target(&cfg, WriteDir::Scenarios, "a.sce").is_ok());
}
