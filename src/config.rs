//! Install-path discovery and settings.
//!
//! The install root is the Steam game folder (`...\steamapps\common\FPSAimTrainer`);
//! the game's own data lives one level deeper, in another `FPSAimTrainer` folder.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Steam's app id for KovaaK's.
const APP_ID: &str = "824270";

/// Where Steam puts the game by default on Windows.
const DEFAULT_INSTALL: &str = r"C:\Program Files (x86)\Steam\steamapps\common\FPSAimTrainer";

/// Settings found at startup. Fields are public because tests (and the write
/// guards) build one directly.
#[derive(Debug, Clone)]
pub struct Config {
    /// `<library>\steamapps\common\FPSAimTrainer`.
    pub install_root: PathBuf,
    /// `<library>\steamapps\workshop\content\824270`, if it exists.
    pub workshop_root: Option<PathBuf>,
    /// True only when `KOVAAKS_MCP_WRITE=1`.
    pub writes_enabled: bool,
    /// Where log files go.
    pub log_dir: PathBuf,
    /// Human-readable remarks (shown in `get_status`), e.g. "no workshop folder".
    pub notes: Vec<String>,
}

/// The kinds of profile file the game stores next to scenarios.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ProfileKind {
    Bot,
    Character,
    Weapon,
    Dodge,
    Aim,
    Ability,
}

impl ProfileKind {
    /// File extensions (without the dot) used by this kind of profile.
    pub fn extensions(&self) -> &'static [&'static str] {
        match self {
            ProfileKind::Bot => &["bot"],
            ProfileKind::Character => &["chr"],
            ProfileKind::Weapon => &["wep"],
            ProfileKind::Dodge => &["dodge"],
            ProfileKind::Aim => &["aim"],
            ProfileKind::Ability => &["abilmov", "abilwep"],
        }
    }

    /// Folder name under `SaveGames`.
    fn folder(&self) -> &'static str {
        match self {
            ProfileKind::Bot => "Bots",
            ProfileKind::Character => "Characters",
            ProfileKind::Weapon => "Weapons",
            ProfileKind::Dodge => "Dodge",
            ProfileKind::Aim => "Aim",
            ProfileKind::Ability => "Abilities",
        }
    }
}

impl Config {
    /// Looks at the real environment and (on Windows) the real registry.
    pub fn resolve() -> Result<Config> {
        Config::resolve_with(&|name| std::env::var(name).ok(), steam_path_from_registry())
    }

    /// Same as [`Config::resolve`] but with the environment and Steam path
    /// passed in, so tests never depend on this machine.
    pub fn resolve_with(
        env: &dyn Fn(&str) -> Option<String>,
        steam_path: Option<PathBuf>,
    ) -> Result<Config> {
        Config::resolve_inner(env, steam_path, Path::new(DEFAULT_INSTALL))
    }

    /// The real logic, with the default install path injectable for tests.
    fn resolve_inner(
        env: &dyn Fn(&str) -> Option<String>,
        steam_path: Option<PathBuf>,
        default_install: &Path,
    ) -> Result<Config> {
        let mut notes = Vec::new();
        let install_root = find_install_root(env, steam_path, default_install)?;
        let workshop_root = find_workshop_root(env, &install_root, &mut notes);

        Ok(Config {
            install_root,
            workshop_root,
            writes_enabled: env("KOVAAKS_MCP_WRITE").as_deref() == Some("1"),
            log_dir: find_log_dir(env),
            notes,
        })
    }

    /// `<install root>\FPSAimTrainer\Saved\SaveGames`.
    pub fn savegames_dir(&self) -> PathBuf {
        self.install_root
            .join("FPSAimTrainer")
            .join("Saved")
            .join("SaveGames")
    }

    pub fn scenarios_dir(&self) -> PathBuf {
        self.savegames_dir().join("Scenarios")
    }

    pub fn playlists_dir(&self) -> PathBuf {
        self.savegames_dir().join("Playlists")
    }

    /// `<install root>\FPSAimTrainer\stats`.
    pub fn stats_dir(&self) -> PathBuf {
        self.install_root.join("FPSAimTrainer").join("stats")
    }

    pub fn profiles_dir(&self, kind: ProfileKind) -> PathBuf {
        self.savegames_dir().join(kind.folder())
    }
}

/// Order: `KOVAAKS_PATH`, then the Steam library holding the game, then the default.
fn find_install_root(
    env: &dyn Fn(&str) -> Option<String>,
    steam_path: Option<PathBuf>,
    default_install: &Path,
) -> Result<PathBuf> {
    let mut tried = Vec::new();

    if let Some(value) = env("KOVAAKS_PATH").filter(|v| !v.trim().is_empty()) {
        let path = PathBuf::from(value);
        if path.is_dir() {
            return Ok(path);
        }
        // The user asked for this folder explicitly, so do not silently
        // fall back to something else.
        return Err(Error::EnvPathMissing {
            var: "KOVAAKS_PATH".into(),
            path: path.display().to_string(),
        });
    }

    if let Some(steam) = steam_path {
        let vdf = steam.join("steamapps").join("libraryfolders.vdf");
        tried.push(format!("Steam libraries listed in {}", vdf.display()));
        // A missing or unreadable vdf just means Steam gave us nothing.
        if let Ok(text) = std::fs::read_to_string(&vdf) {
            for (library, apps) in parse_library_folders(&text) {
                if apps.iter().any(|app| app == APP_ID) {
                    let candidate = library
                        .join("steamapps")
                        .join("common")
                        .join("FPSAimTrainer");
                    if candidate.is_dir() {
                        return Ok(candidate);
                    }
                    tried.push(candidate.display().to_string());
                }
            }
        }
    }

    tried.push(default_install.display().to_string());
    if default_install.is_dir() {
        return Ok(default_install.to_path_buf());
    }

    Err(Error::InstallNotFound { tried })
}

/// `KOVAAKS_WORKSHOP_PATH` wins; otherwise
/// `<install root>\..\..\workshop\content\824270`. A missing folder is a note, not an error.
fn find_workshop_root(
    env: &dyn Fn(&str) -> Option<String>,
    install_root: &Path,
    notes: &mut Vec<String>,
) -> Option<PathBuf> {
    let (candidate, source) = match env("KOVAAKS_WORKSHOP_PATH").filter(|v| !v.trim().is_empty()) {
        Some(value) => (Some(PathBuf::from(value)), "KOVAAKS_WORKSHOP_PATH"),
        None => (
            // Two levels up from `...\steamapps\common\FPSAimTrainer` is `...\steamapps`.
            install_root
                .parent()
                .and_then(Path::parent)
                .map(|steamapps| steamapps.join("workshop").join("content").join(APP_ID)),
            "the install location",
        ),
    };

    match candidate {
        Some(path) if path.is_dir() => Some(path),
        Some(path) => {
            notes.push(format!(
                "Workshop folder from {source} does not exist ({}), so workshop scenarios are skipped.",
                path.display()
            ));
            None
        }
        None => {
            notes.push(format!(
                "Could not work out a workshop folder from {source}, so workshop scenarios are skipped."
            ));
            None
        }
    }
}

/// `KOVAAKS_MCP_LOG_DIR`, then `%LOCALAPPDATA%`, then XDG, then `~/.local/share`.
fn find_log_dir(env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let get = |name: &str| env(name).filter(|v| !v.trim().is_empty());

    if let Some(dir) = get("KOVAAKS_MCP_LOG_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(dir) = get("LOCALAPPDATA") {
        return PathBuf::from(dir).join("kovaaks-mcp");
    }
    if let Some(dir) = get("XDG_DATA_HOME") {
        return PathBuf::from(dir).join("kovaaks-mcp");
    }
    if let Some(home) = get("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("kovaaks-mcp");
    }
    // Nothing usable in the environment: the temp folder always exists.
    std::env::temp_dir().join("kovaaks-mcp")
}

/// Reads Steam's install folder from the Windows registry.
#[cfg(windows)]
fn steam_path_from_registry() -> Option<PathBuf> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam")
        .ok()?;
    let value: String = key.get_value("SteamPath").ok()?;
    Some(PathBuf::from(value))
}

/// No registry off Windows.
#[cfg(not(windows))]
fn steam_path_from_registry() -> Option<PathBuf> {
    None
}

/// One piece of a Steam `.vdf` file.
enum VdfToken {
    Text(String),
    Open,
    Close,
}

/// Splits VDF text into quoted strings and braces. Inside quotes, `\\`
/// becomes `\` (Windows paths are written that way) and other escapes keep
/// the escaped character.
fn tokenize_vdf(text: &str) -> Vec<VdfToken> {
    let mut tokens = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' => tokens.push(VdfToken::Open),
            '}' => tokens.push(VdfToken::Close),
            '"' => {
                let mut s = String::new();
                while let Some(ch) = chars.next() {
                    match ch {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(other) => s.push(other),
                            None => break,
                        },
                        other => s.push(other),
                    }
                }
                tokens.push(VdfToken::Text(s));
            }
            _ => {} // whitespace and anything else between tokens
        }
    }
    tokens
}

/// Reads `libraryfolders.vdf` and returns, for each Steam library, its folder
/// and the app ids installed there. Only the `path` value and the keys inside
/// `apps` are looked at; everything else is skipped.
pub fn parse_library_folders(text: &str) -> Vec<(PathBuf, Vec<String>)> {
    let tokens = tokenize_vdf(text);
    let mut libraries: Vec<(PathBuf, Vec<String>)> = Vec::new();
    // Names of the blocks we are currently inside, outermost first.
    let mut stack: Vec<String> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        match (&tokens[i], tokens.get(i + 1)) {
            // `"key" {` starts a nested block.
            (VdfToken::Text(key), Some(VdfToken::Open)) => {
                stack.push(key.clone());
                // A new numbered library block: start a fresh entry.
                if stack.len() == 2 {
                    libraries.push((PathBuf::new(), Vec::new()));
                }
                i += 2;
            }
            // `"key" "value"` pair.
            (VdfToken::Text(key), Some(VdfToken::Text(value))) => {
                if let Some(entry) = libraries.last_mut() {
                    if stack.len() == 2 && key == "path" {
                        entry.0 = PathBuf::from(value);
                    } else if stack.len() == 3 && stack[2] == "apps" {
                        entry.1.push(key.clone());
                    }
                }
                i += 2;
            }
            (VdfToken::Close, _) => {
                stack.pop();
                i += 1;
            }
            _ => i += 1,
        }
    }
    // Drop blocks that never got a path (e.g. malformed input).
    libraries.retain(|(path, _)| !path.as_os_str().is_empty());
    libraries
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::fs;

    fn env_from(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| map.get(name).cloned()
    }

    /// A default path that certainly does not exist.
    fn no_default() -> PathBuf {
        PathBuf::from("Z:/definitely/not/here/FPSAimTrainer")
    }

    #[test]
    fn env_path_wins() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap().to_string();
        let env = env_from(&[("KOVAAKS_PATH", &root)]);
        let cfg = Config::resolve_inner(&env, None, &no_default()).unwrap();
        assert_eq!(cfg.install_root, dir.path());
    }

    #[test]
    fn env_path_missing_is_error() {
        let env = env_from(&[("KOVAAKS_PATH", "Z:/nope/nothing")]);
        let err = Config::resolve_inner(&env, None, &no_default()).unwrap_err();
        assert!(matches!(err, Error::EnvPathMissing { .. }));
        assert!(err.to_string().contains("KOVAAKS_PATH"), "{err}");
    }

    #[test]
    fn steam_library_with_824270_used() {
        let steam = tempfile::tempdir().unwrap();
        let library = tempfile::tempdir().unwrap();
        let game = library
            .path()
            .join("steamapps")
            .join("common")
            .join("FPSAimTrainer");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(steam.path().join("steamapps")).unwrap();

        // Escape backslashes the way Steam does when writing the vdf.
        let lib_text = library.path().display().to_string().replace('\\', "\\\\");
        let vdf = format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{lib_text}\"\n\t\t\"apps\"\n\t\t{{\n\t\t\t\"824270\"\t\t\"1\"\n\t\t}}\n\t}}\n}}\n"
        );
        fs::write(steam.path().join("steamapps/libraryfolders.vdf"), vdf).unwrap();

        let cfg = Config::resolve_inner(
            &env_from(&[]),
            Some(steam.path().to_path_buf()),
            &no_default(),
        )
        .unwrap();
        assert_eq!(cfg.install_root, game);
    }

    #[test]
    fn falls_back_to_default_then_errors() {
        let default = tempfile::tempdir().unwrap();
        let cfg = Config::resolve_inner(&env_from(&[]), None, default.path()).unwrap();
        assert_eq!(cfg.install_root, default.path());

        let steam = tempfile::tempdir().unwrap();
        let missing = no_default();
        let err = Config::resolve_inner(&env_from(&[]), Some(steam.path().to_path_buf()), &missing)
            .unwrap_err();
        match &err {
            Error::InstallNotFound { tried } => {
                assert_eq!(tried.len(), 2, "{tried:?}");
                assert!(tried[0].contains("libraryfolders.vdf"), "{tried:?}");
                assert!(tried[1].contains("definitely"), "{tried:?}");
            }
            other => panic!("wrong error: {other}"),
        }
        assert!(err.to_string().contains("KOVAAKS_PATH"));
    }

    #[test]
    fn writes_enabled_only_for_1() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap().to_string();
        let check = |value: Option<&str>| {
            let mut pairs = vec![("KOVAAKS_PATH", root.as_str())];
            if let Some(v) = value {
                pairs.push(("KOVAAKS_MCP_WRITE", v));
            }
            Config::resolve_inner(&env_from(&pairs), None, &no_default())
                .unwrap()
                .writes_enabled
        };
        assert!(check(Some("1")));
        assert!(!check(Some("true")));
        assert!(!check(Some("0")));
        assert!(!check(None));
    }

    #[test]
    fn workshop_root_derived() {
        let library = tempfile::tempdir().unwrap();
        let steamapps = library.path().join("steamapps");
        let install = steamapps.join("common").join("FPSAimTrainer");
        let workshop = steamapps.join("workshop").join("content").join("824270");
        fs::create_dir_all(&install).unwrap();
        fs::create_dir_all(&workshop).unwrap();
        let env = env_from(&[("KOVAAKS_PATH", install.to_str().unwrap())]);
        let cfg = Config::resolve_inner(&env, None, &no_default()).unwrap();
        assert_eq!(cfg.workshop_root, Some(workshop));
        assert!(cfg.notes.is_empty());
    }

    #[test]
    fn workshop_override() {
        let install = tempfile::tempdir().unwrap();
        let workshop = tempfile::tempdir().unwrap();
        let env = env_from(&[
            ("KOVAAKS_PATH", install.path().to_str().unwrap()),
            ("KOVAAKS_WORKSHOP_PATH", workshop.path().to_str().unwrap()),
        ]);
        let cfg = Config::resolve_inner(&env, None, &no_default()).unwrap();
        assert_eq!(cfg.workshop_root, Some(workshop.path().to_path_buf()));

        // An override that does not exist gives no workshop root plus a note.
        let env = env_from(&[
            ("KOVAAKS_PATH", install.path().to_str().unwrap()),
            ("KOVAAKS_WORKSHOP_PATH", "Z:/no/workshop"),
        ]);
        let cfg = Config::resolve_inner(&env, None, &no_default()).unwrap();
        assert_eq!(cfg.workshop_root, None);
        assert_eq!(cfg.notes.len(), 1);
        assert!(cfg.notes[0].contains("KOVAAKS_WORKSHOP_PATH"));
    }

    #[test]
    fn log_dir_order() {
        let get = |pairs: &[(&str, &str)]| find_log_dir(&env_from(pairs));
        assert_eq!(
            get(&[("KOVAAKS_MCP_LOG_DIR", "/logs"), ("LOCALAPPDATA", "/app")]),
            PathBuf::from("/logs")
        );
        assert_eq!(
            get(&[("LOCALAPPDATA", "/app"), ("XDG_DATA_HOME", "/xdg")]),
            PathBuf::from("/app").join("kovaaks-mcp")
        );
        assert_eq!(
            get(&[("XDG_DATA_HOME", "/xdg"), ("HOME", "/home/me")]),
            PathBuf::from("/xdg").join("kovaaks-mcp")
        );
        assert_eq!(
            get(&[("HOME", "/home/me")]),
            PathBuf::from("/home/me")
                .join(".local")
                .join("share")
                .join("kovaaks-mcp")
        );
    }

    #[test]
    fn directory_helpers() {
        let cfg = Config {
            install_root: PathBuf::from("root"),
            workshop_root: None,
            writes_enabled: false,
            log_dir: PathBuf::from("log"),
            notes: vec![],
        };
        let save = Path::new("root")
            .join("FPSAimTrainer")
            .join("Saved")
            .join("SaveGames");
        assert_eq!(cfg.scenarios_dir(), save.join("Scenarios"));
        assert_eq!(cfg.playlists_dir(), save.join("Playlists"));
        assert_eq!(
            cfg.stats_dir(),
            Path::new("root").join("FPSAimTrainer").join("stats")
        );
        assert_eq!(
            cfg.profiles_dir(ProfileKind::Ability),
            save.join("Abilities")
        );
        assert_eq!(ProfileKind::Ability.extensions(), &["abilmov", "abilwep"]);
        assert_eq!(ProfileKind::Bot.extensions(), &["bot"]);
    }

    /// Builds a two-library vdf: library 0 (no game) and library 1 (has 824270).
    fn two_library_vdf(lib0: &Path, lib1: &Path) -> String {
        let esc = |p: &Path| p.display().to_string().replace('\\', "\\\\");
        format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\"\n\t\t{{\n\t\t\t\"730\"\t\t\"1\"\n\t\t}}\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\"\n\t\t{{\n\t\t\t\"824270\"\t\t\"2\"\n\t\t\t\"440\"\t\t\"3\"\n\t\t}}\n\t}}\n}}\n",
            esc(lib0),
            esc(lib1)
        )
    }

    #[test]
    fn decoy_library_is_skipped_and_parsed_separately() {
        let steam = tempfile::tempdir().unwrap();
        let lib0 = tempfile::tempdir().unwrap();
        let lib1 = tempfile::tempdir().unwrap();
        let vdf = two_library_vdf(lib0.path(), lib1.path());

        let libs = parse_library_folders(&vdf);
        assert_eq!(libs.len(), 2);
        assert_eq!(
            libs[0],
            (lib0.path().to_path_buf(), vec!["730".to_string()])
        );
        assert_eq!(
            libs[1],
            (
                lib1.path().to_path_buf(),
                vec!["824270".to_string(), "440".to_string()]
            )
        );

        // Both libraries have a game folder, but only library 1 lists the app.
        let game = |lib: &Path| lib.join("steamapps").join("common").join("FPSAimTrainer");
        fs::create_dir_all(game(lib0.path())).unwrap();
        fs::create_dir_all(game(lib1.path())).unwrap();
        fs::create_dir_all(steam.path().join("steamapps")).unwrap();
        fs::write(steam.path().join("steamapps/libraryfolders.vdf"), vdf).unwrap();

        let cfg = Config::resolve_inner(
            &env_from(&[]),
            Some(steam.path().to_path_buf()),
            &no_default(),
        )
        .unwrap();
        assert_eq!(cfg.install_root, game(lib1.path()));
    }

    #[test]
    fn listed_library_without_game_folder_is_reported() {
        let steam = tempfile::tempdir().unwrap();
        let lib0 = tempfile::tempdir().unwrap();
        let lib1 = tempfile::tempdir().unwrap(); // lists 824270 but has no game folder
        fs::create_dir_all(steam.path().join("steamapps")).unwrap();
        fs::write(
            steam.path().join("steamapps/libraryfolders.vdf"),
            two_library_vdf(lib0.path(), lib1.path()),
        )
        .unwrap();

        let err = Config::resolve_inner(
            &env_from(&[]),
            Some(steam.path().to_path_buf()),
            &no_default(),
        )
        .unwrap_err();
        let missing = lib1
            .path()
            .join("steamapps")
            .join("common")
            .join("FPSAimTrainer")
            .display()
            .to_string();
        match err {
            Error::InstallNotFound { tried } => {
                assert!(tried.contains(&missing), "{tried:?}");
                assert_eq!(tried.len(), 3, "{tried:?}"); // vdf, candidate, default
            }
            other => panic!("wrong error: {other}"),
        }
    }

    #[test]
    fn parse_library_folders_real_fixture() {
        let text = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/steam/libraryfolders.vdf"),
        )
        .unwrap();
        let libs = parse_library_folders(&text);
        assert_eq!(libs.len(), 1);
        assert_eq!(libs[0].0, PathBuf::from(r"C:\Program Files (x86)\Steam"));
        assert!(libs[0].1.iter().any(|a| a == "824270"));
    }
}
