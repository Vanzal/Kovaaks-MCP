//! Playlist JSON reading and writing.
//!
//! Real playlist files come in two encodings: plain UTF-8 and UTF-16 with a
//! byte-order mark (the game writes either). `parse` accepts both. `to_json`
//! always produces UTF-8 text indented with tabs, like the game's own files.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// One scenario inside a playlist. KovaaK's uses these odd key spellings.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistEntry {
    pub scenario_name: String,
    #[serde(rename = "play_Count")]
    pub play_count: u32,
}

/// A whole playlist file. Field order here is the order written by `to_json`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Playlist {
    pub playlist_name: String,
    pub playlist_id: i64,
    pub author_steam_id: String,
    pub author_name: String,
    pub scenario_list: Vec<PlaylistEntry>,
    pub description: String,
    pub has_offline_scenarios: bool,
    pub has_edited: bool,
    pub share_code: String,
    pub version: i64,
    pub updated: i64,
    pub is_private: bool,
    /// Any keys this program does not know about, kept so they are written
    /// back unchanged.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Turns the raw file bytes into text, honouring a byte-order mark.
fn decode(bytes: &[u8]) -> Result<String, String> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        decode_utf16(rest, u16::from_le_bytes)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        decode_utf16(rest, u16::from_be_bytes)
    } else {
        let rest = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
        String::from_utf8(rest.to_vec()).map_err(|_| "the text is not valid UTF-8".to_string())
    }
}

/// Reads UTF-16 text; `to_unit` says how two bytes make one 16-bit unit.
fn decode_utf16(bytes: &[u8], to_unit: fn([u8; 2]) -> u16) -> Result<String, String> {
    if !bytes.len().is_multiple_of(2) {
        return Err("the UTF-16 text is cut off".to_string());
    }
    // The length is even (checked above), so there is no leftover byte.
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|pair| to_unit(*pair)).collect();
    String::from_utf16(&units).map_err(|_| "the UTF-16 text is not valid".to_string())
}

/// Parses a playlist file. The error text has no trailing period.
pub fn parse(bytes: &[u8]) -> std::result::Result<Playlist, String> {
    let text = decode(bytes)?;
    serde_json::from_str(&text).map_err(|e| format!("the playlist JSON is invalid ({e})"))
}

/// Writes a playlist as tab-indented JSON.
pub fn to_json(p: &Playlist) -> String {
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"\t");
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    p.serialize(&mut serializer)
        .expect("a playlist always serializes to JSON");
    String::from_utf8(out).expect("serde_json writes valid UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MICRO: &[u8] = include_bytes!("../../tests/fixtures/playlists/MICRO GOLD MINE.json");
    const UTF16: &[u8] =
        include_bytes!("../../tests/fixtures/playlists/4BangerKovaaks Val - CS.json");

    #[test]
    fn parse_real_fixture() {
        let p = parse(MICRO).unwrap();
        assert_eq!(p.playlist_name, "MICRO GOLD MINE");
        assert_eq!(p.playlist_id, 225278);
        assert_eq!(p.author_steam_id, "76561190000000000");
        assert_eq!(p.scenario_list[0].scenario_name, "Amare GarfMicroTS");
        assert_eq!(p.scenario_list[0].play_count, 1);
        assert!(!p.is_private);
        assert!(p.extra.is_empty());
    }

    #[test]
    fn parse_utf16_fixture() {
        assert_eq!(&UTF16[..2], &[0xFF, 0xFE], "fixture should be UTF-16");
        let p = parse(UTF16).unwrap();
        assert_eq!(p.playlist_name, "4BangerKovaaks Val - CS");
        assert!(p.author_name.contains('♰'));
        assert_eq!(
            p.scenario_list[0].scenario_name,
            "Pokeball Frenzy Auto Extra Small"
        );
        assert_eq!(p.version, 31);
    }

    #[test]
    fn roundtrip_semantic() {
        for bytes in [MICRO, UTF16] {
            let first = parse(bytes).unwrap();
            let second = parse(to_json(&first).as_bytes()).unwrap();
            assert_eq!(first, second);
        }
    }

    #[test]
    fn unknown_fields_preserved() {
        let json = r#"{"playlistName":"X","futureThing":{"a":[1,2]},"scenarioList":[]}"#;
        let p = parse(json.as_bytes()).unwrap();
        assert_eq!(p.extra["futureThing"]["a"][1], 2);
        let again = parse(to_json(&p).as_bytes()).unwrap();
        assert_eq!(again.extra["futureThing"]["a"][1], 2);
    }

    #[test]
    fn to_json_uses_tabs() {
        let text = to_json(&parse(MICRO).unwrap());
        assert!(text.starts_with("{\n\t\"playlistName\": \"MICRO GOLD MINE\""));
        assert!(text.contains("\n\t\t\t\"scenario_name\""));
        assert!(!text.contains("  "), "no space indentation expected");
    }

    #[test]
    fn invalid_json_is_an_error_not_a_panic() {
        assert!(parse(b"{ not json").unwrap_err().contains("invalid"));
        assert!(parse(&[0xFF, 0xFE, 0x7B]).is_err());
    }

    const SMALL: &str =
        r#"{"playlistName":"Bom","scenarioList":[{"scenario_name":"ä","play_Count":2}]}"#;

    #[test]
    fn utf8_bom_is_accepted() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(SMALL.as_bytes());
        let p = parse(&bytes).unwrap();
        assert_eq!(p.playlist_name, "Bom");
        assert_eq!(p.scenario_list[0].play_count, 2);
    }

    #[test]
    fn utf16_big_endian_is_accepted() {
        let mut bytes = vec![0xFE, 0xFF];
        for unit in SMALL.encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        let p = parse(&bytes).unwrap();
        assert_eq!(p.scenario_list[0].scenario_name, "ä");
    }

    #[test]
    fn odd_length_utf16_is_a_readable_error() {
        let err = parse(&[0xFF, 0xFE, b'{', 0x00, b'}']).unwrap_err();
        assert!(err.contains("cut off"), "{err}");
    }
}
