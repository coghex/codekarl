//! Shared fixtures and helpers for pixel-font unit tests.

use std::{collections::BTreeSet, fs, path::PathBuf};

use ck_resources::Image;

use super::*;

fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ui/font")
}

fn shipped_text() -> String {
    fs::read_to_string(directory().join("font.toml")).expect("the shipped font.toml")
}

fn shipped() -> Font {
    parse(&shipped_text()).expect("the shipped font is valid")
}

fn shipped_set() -> FontSet {
    load_all(&directory().join("../..")).expect("the shipped font set")
}

/// The text with the block that starts at the line `header` removed (up to the next blank line).
fn without(text: &str, header: &str) -> String {
    let start = text.find(&format!("\n{header}\n")).expect("the block") + 1;
    let end = text[start..]
        .find("\n\n")
        .map_or(text.len(), |end| start + end + 2);
    format!("{}{}", &text[..start], &text[end..])
}

fn entry(texture: &str, x: i64, width: i64) -> ConfigValue {
    ConfigValue::Table(BTreeMap::from([
        (
            "texture".to_owned(),
            ConfigValue::String(texture.to_owned()),
        ),
        ("x".to_owned(), ConfigValue::Integer(x)),
        ("width".to_owned(), ConfigValue::Integer(width)),
    ]))
}

fn table(width: i64, glyphs: Vec<ConfigValue>) -> ConfigValue {
    ConfigValue::Table(BTreeMap::from([
        ("width".to_owned(), ConfigValue::Integer(width)),
        ("height".to_owned(), ConfigValue::Integer(11)),
        ("glyphs".to_owned(), ConfigValue::Array(glyphs)),
    ]))
}

fn art_fonts(art: &str, marker: char, height: usize) -> BTreeMap<Option<char>, Glyph> {
    let lines: Vec<_> = art.lines().collect();
    let mut result = BTreeMap::new();
    let mut index = 0;
    while index < lines.len() {
        let parts: Vec<_> = lines[index].split_whitespace().collect();
        if parts.first().copied() != Some(if marker == 'B' { "B" } else { "C" }) {
            index += 1;
            continue;
        }
        let label = parts[1];
        let character = if label == "replacement" {
            None
        } else {
            let code = parts[2].strip_prefix("U+").expect("art code point");
            Some(char::from_u32(u32::from_str_radix(code, 16).expect("hex code")).expect("scalar"))
        };
        let advance = parts
            .iter()
            .find_map(|part| part.strip_prefix("advance="))
            .expect("advance")
            .parse()
            .expect("integer advance");
        let top: usize = parts
            .iter()
            .find_map(|part| part.strip_prefix("top="))
            .expect("top row")
            .parse()
            .expect("integer top");
        index += 1;
        let mut rows = Vec::new();
        while index < lines.len() {
            let Some(row) = lines[index].strip_prefix("  ") else {
                break;
            };
            rows.push(row.to_owned());
            index += 1;
        }
        let width = rows.first().expect("art rows").len();
        assert!(rows.iter().all(|row| row.len() == width));
        assert!(top + rows.len() <= height);
        let mut padded = vec![".".repeat(width); top];
        padded.extend(rows);
        padded.extend(std::iter::repeat_n(
            ".".repeat(width),
            height - padded.len(),
        ));
        assert!(
            result
                .insert(
                    character,
                    Glyph {
                        rows: padded,
                        advance
                    }
                )
                .is_none()
        );
    }
    let space = Glyph {
        rows: vec![".".to_owned(); height],
        advance: if marker == 'B' { 3 } else { 2 },
    };
    assert!(result.insert(Some(' '), space).is_none());
    result
}

mod shipped_and_layout;
mod validation_and_art;
