//! Lossless parser and serializer for `.sce` and profile files.
//!
//! The goal is that `serialize(&parse(bytes)) == bytes` for every input.
//! To get that, the parser never normalises anything: every line keeps its
//! exact bytes and its own line ending, and the `[Map Data]` tail (which is
//! opaque) is kept as one untouched blob.
//!
//! Files look like INI, but with no escaping rules, so we only ever look at
//! the `Key=` part of a line and leave everything else alone.

/// UTF-8 byte-order mark. If a file starts with one it stays inside the first
/// line's content; we only skip over it when matching keys.
const BOM: &[u8] = b"\xEF\xBB\xBF";

/// The line that starts the opaque map blob.
const MAP_DATA_HEADER: &[u8] = b"[Map Data]";

/// Line ending used when a file has none to copy from.
const DEFAULT_ENDING: &[u8] = b"\r\n";

/// One line of the file, split into its text and its line ending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub content: Vec<u8>,
    /// `b"\r\n"`, `b"\n"`, or empty for a last line with no newline.
    pub ending: Vec<u8>,
}

/// A block of lines that starts at a `[Header]` line (or the top of the file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// Text inside the brackets; `None` for the top-level block. The header
    /// line itself is stored as `lines[0]`.
    pub header: Option<String>,
    pub lines: Vec<Line>,
}

/// A whole parsed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// `sections[0]` is always the top-level block.
    pub sections: Vec<Section>,
    /// Every byte from the start of the `[Map Data]` line to the end of the
    /// file, exactly as read.
    pub map_data: Option<Vec<u8>>,
}

/// Splits a file into sections. Never fails: anything odd is just kept as a
/// line of bytes.
pub fn parse(bytes: &[u8]) -> Document {
    let mut sections = vec![Section {
        header: None,
        lines: Vec::new(),
    }];
    let mut map_data = None;

    let mut start = 0;
    while start < bytes.len() {
        // The line runs up to (and including) the next `\n`, or to the end.
        let (end, next) = match bytes[start..].iter().position(|&b| b == b'\n') {
            Some(i) => (start + i, start + i + 1),
            None => (bytes.len(), bytes.len()),
        };
        // A `\r` right before the `\n` belongs to the line ending.
        let has_newline = next > end;
        let content_end = if has_newline && end > start && bytes[end - 1] == b'\r' {
            end - 1
        } else {
            end
        };
        let content = &bytes[start..content_end];

        if content == MAP_DATA_HEADER {
            map_data = Some(bytes[start..].to_vec());
            break;
        }

        let line = Line {
            content: content.to_vec(),
            ending: bytes[content_end..next].to_vec(),
        };
        match header_text(content) {
            Some(header) => sections.push(Section {
                header: Some(header),
                lines: vec![line],
            }),
            None => sections
                .last_mut()
                .expect("always one section")
                .lines
                .push(line),
        }
        start = next;
    }

    Document { sections, map_data }
}

/// Puts the bytes back together in the original order.
pub fn serialize(doc: &Document) -> Vec<u8> {
    let mut out = Vec::new();
    for section in &doc.sections {
        for line in &section.lines {
            out.extend_from_slice(&line.content);
            out.extend_from_slice(&line.ending);
        }
    }
    if let Some(map) = &doc.map_data {
        out.extend_from_slice(map);
    }
    out
}

/// Returns the text inside `[...]` if the line is a section header.
fn header_text(content: &[u8]) -> Option<String> {
    let trimmed = content.trim_ascii_end();
    if trimmed.len() >= 2 && trimmed[0] == b'[' && trimmed[trimmed.len() - 1] == b']' {
        Some(String::from_utf8_lossy(&trimmed[1..trimmed.len() - 1]).into_owned())
    } else {
        None
    }
}

/// Splits a line at the first `=`. Returns the key bytes (without any BOM)
/// and the offset just after the `=`.
fn split_key(content: &[u8]) -> Option<(&[u8], usize)> {
    let eq = content.iter().position(|&b| b == b'=')?;
    let key_start = if content.starts_with(BOM) {
        BOM.len()
    } else {
        0
    };
    Some((&content[key_start..eq], eq + 1))
}

impl Section {
    /// Lines that can hold `Key=Value` (everything except the header line).
    fn body(&self) -> &[Line] {
        let skip = usize::from(self.header.is_some());
        &self.lines[skip..]
    }

    fn body_start(&self) -> usize {
        usize::from(self.header.is_some())
    }

    /// Value of the first `key=` line, decoded as UTF-8 (lossy).
    pub fn get(&self, key: &str) -> Option<String> {
        self.body().iter().find_map(|line| {
            let (k, value_at) = split_key(&line.content)?;
            (k == key.as_bytes())
                .then(|| String::from_utf8_lossy(&line.content[value_at..]).into_owned())
        })
    }

    /// Replaces the value of the first `key=` line. Returns false (and
    /// changes nothing) if the key is not there. Only that line's content
    /// changes; its line ending is kept.
    ///
    /// `key` and `value` must not contain `\r` or `\n`: the value is written
    /// as-is, so a line break would create extra lines. Callers check first.
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        let skip = self.body_start();
        for line in self.lines.iter_mut().skip(skip) {
            if let Some((k, value_at)) = split_key(&line.content) {
                if k == key.as_bytes() {
                    line.content.truncate(value_at);
                    line.content.extend_from_slice(value.as_bytes());
                    return true;
                }
            }
        }
        false
    }

    /// Adds a `key=value` line after the section's last non-blank line (so it
    /// stays above the blank separator line real files keep before the next
    /// header), using `ending` as its line ending.
    ///
    /// `key` and `value` must not contain `\r` or `\n`: they are written
    /// as-is, so a line break would create extra lines. Callers check first.
    pub fn insert(&mut self, key: &str, value: &str, ending: &[u8]) {
        // Walk back over trailing blank lines, but never past the header.
        let mut at = self.lines.len();
        while at > self.body_start() && self.lines[at - 1].content.trim_ascii().is_empty() {
            at -= 1;
        }

        let mut new_ending = ending.to_vec();
        if at == self.lines.len() {
            if let Some(last) = self.lines.last_mut() {
                if last.ending.is_empty() {
                    // The old last line had no newline; it needs one now, and
                    // the new line takes over the "no newline at end of file"
                    // state.
                    last.ending = ending.to_vec();
                    new_ending = Vec::new();
                }
            }
        }
        self.lines.insert(
            at,
            Line {
                content: format!("{key}={value}").into_bytes(),
                ending: new_ending,
            },
        );
    }

    /// Every key in the section, in file order (duplicates included).
    pub fn keys(&self) -> Vec<String> {
        self.body()
            .iter()
            .filter_map(|line| split_key(&line.content))
            .map(|(k, _)| String::from_utf8_lossy(k).into_owned())
            .collect()
    }

    /// The section's `Name=` value, if it has one.
    pub fn name(&self) -> Option<String> {
        self.get("Name")
    }
}

impl Document {
    /// The block before the first `[Header]`.
    pub fn top(&self) -> &Section {
        &self.sections[0]
    }

    pub fn top_mut(&mut self) -> &mut Section {
        &mut self.sections[0]
    }

    /// Finds the first section with this header whose `Name=` is `name`.
    pub fn find_section_mut(&mut self, header: &str, name: &str) -> Option<&mut Section> {
        self.sections
            .iter_mut()
            .find(|s| s.header.as_deref() == Some(header) && s.name().as_deref() == Some(name))
    }

    pub fn map_data_len(&self) -> usize {
        self.map_data.as_ref().map_or(0, Vec::len)
    }

    /// The first line ending seen in the file (CRLF if there is none).
    pub fn line_ending(&self) -> &[u8] {
        self.sections
            .iter()
            .flat_map(|s| s.lines.iter())
            .map(|l| l.ending.as_slice())
            .find(|e| !e.is_empty())
            .unwrap_or(DEFAULT_ENDING)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/scenarios")
            .join(name);
        std::fs::read(path).expect("fixture should exist")
    }

    fn easy() -> Vec<u8> {
        fixture("Reflex Flick - Easy.sce")
    }

    #[test]
    fn get_reads_top_level_name() {
        let doc = parse(&easy());
        assert_eq!(doc.top().get("Name"), Some("Reflex Flick - Easy".into()));
        assert_eq!(doc.top().name(), Some("Reflex Flick - Easy".into()));
        assert_eq!(doc.top().get("NoSuchKey"), None);
    }

    #[test]
    fn sections_in_order() {
        let doc = parse(&easy());
        let headers: Vec<&str> = doc
            .sections
            .iter()
            .filter_map(|s| s.header.as_deref())
            .collect();
        assert_eq!(
            headers,
            [
                "Aim Profile",
                "Aim Profile",
                "Bot Profile",
                "Character Profile",
                "Character Profile",
                "Dodge Profile",
                "Weapon Profile",
                "Weapon Profile",
                "Weapon Ability Profile"
            ]
        );
    }

    #[test]
    fn set_changes_only_one_line() {
        let input = easy();
        let mut doc = parse(&input);
        assert!(doc.top_mut().set("Timelimit", "30.0"));
        assert!(!doc.top_mut().set("NoSuchKey", "1"));
        let output = serialize(&doc);

        let split = |b: &[u8]| -> Vec<Vec<u8>> {
            b.split_inclusive(|&c| c == b'\n')
                .map(<[u8]>::to_vec)
                .collect()
        };
        let (a, b) = (split(&input), split(&output));
        assert_eq!(a.len(), b.len());
        let changed: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        assert_eq!(changed.len(), 1);
        assert_eq!(a[changed[0]], b"Timelimit=60.0\r\n");
        assert_eq!(b[changed[0]], b"Timelimit=30.0\r\n");
    }

    #[test]
    fn map_data_untouched() {
        let input = easy();
        let doc = parse(&input);
        let map = doc.map_data.as_ref().expect("fixture has map data");
        assert!(map.starts_with(b"[Map Data]"));
        assert_eq!(map.as_slice(), &input[input.len() - map.len()..]);
        assert_eq!(doc.map_data_len(), map.len());
    }

    #[test]
    fn unknown_keys_survive() {
        let input = b"Name=A\r\nMadeUpKey=weird value; with=equals\r\nTimelimit=5\r\n";
        let mut doc = parse(input);
        assert_eq!(
            doc.top().get("MadeUpKey"),
            Some("weird value; with=equals".into())
        );
        assert!(doc.top_mut().set("Timelimit", "6"));
        assert_eq!(
            serialize(&doc),
            b"Name=A\r\nMadeUpKey=weird value; with=equals\r\nTimelimit=6\r\n"
        );
        assert_eq!(doc.top().keys(), ["Name", "MadeUpKey", "Timelimit"]);
    }

    #[test]
    fn duplicate_keys_get_first() {
        let mut doc = parse(b"K=1\nK=2\n");
        assert_eq!(doc.top().get("K"), Some("1".into()));
        assert!(doc.top_mut().set("K", "9"));
        assert_eq!(serialize(&doc), b"K=9\nK=2\n");
    }

    #[test]
    fn bom_stays_but_key_still_matches() {
        let mut doc = parse(b"\xEF\xBB\xBFName=A\r\n");
        assert_eq!(doc.top().get("Name"), Some("A".into()));
        assert!(doc.top_mut().set("Name", "B"));
        assert_eq!(serialize(&doc), b"\xEF\xBB\xBFName=B\r\n");
    }

    #[test]
    fn find_section_mut_matches_header_and_name() {
        let mut doc = parse(&easy());
        let section = doc
            .find_section_mut("Weapon Profile", "selfdamage 500 ms")
            .expect("second weapon profile");
        assert_eq!(section.get("Type"), Some("Projectile".into()));
        assert!(doc.find_section_mut("Weapon Profile", "nope").is_none());
        assert!(doc.find_section_mut("Bot Profile", "pistol").is_none());
    }

    #[test]
    fn insert_adds_line_in_section_with_given_ending() {
        let mut doc = parse(b"A=1\r\n[S]\r\nName=x\r\n");
        doc.sections[1].insert("B", "2", b"\r\n");
        assert_eq!(serialize(&doc), b"A=1\r\n[S]\r\nName=x\r\nB=2\r\n");

        // File without a final newline stays without one.
        let mut doc = parse(b"A=1");
        doc.top_mut().insert("B", "2", b"\n");
        assert_eq!(serialize(&doc), b"A=1\nB=2");
    }

    #[test]
    fn insert_goes_above_trailing_blank_line() {
        let mut doc = parse(b"[A]\r\nName=x\r\nLast=1\r\n\r\n[B]\r\nName=y\r\n");
        doc.sections[1].insert("New", "1", b"\r\n");
        assert_eq!(
            serialize(&doc),
            b"[A]\r\nName=x\r\nLast=1\r\nNew=1\r\n\r\n[B]\r\nName=y\r\n"
        );
        // A header-only section gets the line right after the header.
        let mut doc = parse(b"[A]\n\n[B]\n");
        doc.sections[1].insert("K", "v", b"\n");
        assert_eq!(serialize(&doc), b"[A]\nK=v\n\n[B]\n");
    }

    #[test]
    fn line_ending_is_first_seen_or_crlf() {
        assert_eq!(parse(b"A=1\nB=2\r\n").line_ending(), b"\n");
        assert_eq!(parse(b"A=1").line_ending(), b"\r\n");
        assert_eq!(parse(&easy()).line_ending(), b"\r\n");
    }
}
