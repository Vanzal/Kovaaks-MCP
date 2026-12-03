//! A fake KovaaK's install built in a temporary folder, for tests.
//!
//! It never touches the real game folder: every file is copied from
//! `tests/fixtures` into a fresh temp tree that is deleted when the
//! `FakeInstall` is dropped.

// Each test file uses a different part of this module.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use kovaaks_mcp::config::Config;
use tempfile::TempDir;

pub struct FakeInstall {
    /// Keeps the temp folder alive; dropping it deletes everything.
    pub dir: TempDir,
    pub cfg: Config,
}

impl FakeInstall {
    /// Builds the folder tree and copies the fixtures in:
    /// 4 local scenarios, 2 playlists, 5 stats files, a bot and a character
    /// profile, and one workshop scenario under `123456/`.
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let install_root = dir
            .path()
            .join("steamapps")
            .join("common")
            .join("FPSAimTrainer");
        let workshop_root = dir
            .path()
            .join("steamapps")
            .join("workshop")
            .join("content")
            .join("824270");

        let cfg = Config {
            install_root,
            workshop_root: Some(workshop_root.clone()),
            writes_enabled: false,
            log_dir: dir.path().join("logs"),
            notes: Vec::new(),
        };

        let fixtures = fixtures_dir();
        copy_dir(&fixtures.join("scenarios"), &cfg.scenarios_dir());
        copy_dir(&fixtures.join("playlists"), &cfg.playlists_dir());
        copy_dir(&fixtures.join("stats"), &cfg.stats_dir());

        let profiles = fixtures.join("profiles");
        let bots = cfg.profiles_dir(kovaaks_mcp::config::ProfileKind::Bot);
        let characters = cfg.profiles_dir(kovaaks_mcp::config::ProfileKind::Character);
        fs::create_dir_all(&bots).expect("bots dir");
        fs::create_dir_all(&characters).expect("characters dir");
        fs::copy(profiles.join("air1_UFO.bot"), bots.join("air1_UFO.bot")).expect("copy bot");
        fs::copy(profiles.join("Dodgey.chr"), characters.join("Dodgey.chr")).expect("copy chr");

        let item = workshop_root.join("123456");
        fs::create_dir_all(&item).expect("workshop dir");
        let large = "1wall 6targets small.sce";
        fs::copy(fixtures.join("large").join(large), item.join(large)).expect("copy workshop");

        FakeInstall { dir, cfg }
    }

    /// The same install with writing switched on.
    pub fn with_writes(mut self) -> Self {
        self.cfg.writes_enabled = true;
        self
    }
}

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create dir");
    for entry in fs::read_dir(from).expect("read fixture dir") {
        let entry = entry.expect("entry");
        if entry.path().is_file() {
            fs::copy(entry.path(), to.join(entry.file_name())).expect("copy fixture");
        }
    }
}
