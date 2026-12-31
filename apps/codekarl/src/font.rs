//! The pixel font's data: `assets/ui/font/font.toml` parsed and checked.
//!
//! Each glyph is a table keyed by its character, holding `rows` (strings of `#` and `.`) and an `advance` in font pixels, plus one
//! `[replacement]` glyph. Every glyph is [`GLYPH_HEIGHT`] rows: the 5 by 7 glyph box with two rows above it for the fada accents
//! and two below for descenders, so the baseline is at row 9 for all of them. The checks here are the ones the application makes
//! when it loads the font and the ones the data tests make of the shipped file.

use std::collections::BTreeMap;
use std::sync::Arc;

use ck_lua::{ConfigValue, Extension};
use serde::Deserialize;

/// Rows in every glyph: two above the cap line, seven from the cap line to the baseline, two below.
pub(crate) const GLYPH_HEIGHT: usize = 11;

/// The widest a glyph may be, in font pixels.
pub(crate) const GLYPH_WIDTH_MAX: usize = 5;

/// The characters beyond printable ASCII the font draws: fada vowels, the letters Æ, æ, ð and þ, the middle dot, degree sign, ellipsis, em-dash, and small superscript and subscript digits and signs.
const EXTRA: [char; 40] = [
    'á', 'é', 'í', 'ó', 'ú', 'Á', 'É', 'Í', 'Ó', 'Ú', 'Æ', 'æ', 'ð', 'þ', '·', '°', '…', '—', '⁰',
    '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹', '⁺', '⁻', '₀', '₁', '₂', '₃', '₄', '₅', '₆', '₇',
    '₈', '₉',
];

/// Every character the font draws a glyph for: printable ASCII (U+0020 to U+007E), fada vowels, the letters Æ, æ, ð and þ, the middle dot, degree sign, ellipsis, em-dash, and small superscript and subscript digits and signs.
pub(crate) fn font_set() -> Vec<char> {
    (0x20_u8..=0x7E).map(char::from).chain(EXTRA).collect()
}

/// The texture name of `character`'s glyph, relative to the assets directory, as `texture.load` takes it.
pub(crate) fn glyph_texture(character: char) -> String {
    format!("ui/font/glyphs/U+{:04X}.png", u32::from(character))
}

/// The texture name of the replacement glyph.
pub(crate) const REPLACEMENT_TEXTURE: &str = "ui/font/glyphs/replacement.png";

/// One glyph.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Glyph {
    /// The rows, top first: `#` is a set pixel and `.` a clear one.
    pub(crate) rows: Vec<String>,
    /// How far the pen moves after the glyph, in font pixels (at least 1).
    pub(crate) advance: u32,
}

impl Glyph {
    /// The glyph's width: the width of every row.
    pub(crate) fn width(&self) -> usize {
        self.rows.first().map_or(0, String::len)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    height: Option<usize>,
    replacement: Glyph,
    glyph: BTreeMap<String, Glyph>,
}

/// The font: a glyph for each character of [`font_set`] and the replacement for any other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Font {
    glyphs: BTreeMap<char, Glyph>,
    replacement: Glyph,
    height: usize,
    directory: &'static str,
}

impl Font {
    /// The glyph of `character`, or the replacement when the font has none.
    pub(crate) fn glyph(&self, character: char) -> &Glyph {
        self.glyphs.get(&character).unwrap_or(&self.replacement)
    }

    /// The replacement glyph.
    pub(crate) const fn replacement(&self) -> &Glyph {
        &self.replacement
    }

    /// Every character with its own glyph, in code-point order.
    pub(crate) fn characters(&self) -> impl Iterator<Item = char> + '_ {
        self.glyphs.keys().copied()
    }
}

/// The standard, small and tiny fonts available to `font.layout`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FontSet {
    standard: Font,
    small: Font,
    tiny: Font,
}

impl FontSet {
    pub(crate) fn standard_glyph(&self, character: char) -> &Glyph {
        self.standard.glyph(character)
    }
    fn get(&self, name: &str) -> Option<&Font> {
        match name {
            "standard" => Some(&self.standard),
            "small" => Some(&self.small),
            "tiny" => Some(&self.tiny),
            _ => None,
        }
    }

    /// Whether the small font has a real glyph for `character` (not merely a replacement glyph).
    pub(crate) fn has_small_glyph(&self, character: char) -> bool {
        self.small.glyphs.contains_key(&character)
    }
}

/// Reads and checks `<assets>/ui/font/font.toml`.
///
/// # Errors
/// A message naming the file: it cannot be read, or it is not a valid font (see [`parse`]).
pub(crate) fn load(assets: &std::path::Path) -> Result<Font, String> {
    let path = assets.join("ui/font/font.toml");
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    parse(&text).map_err(|error| format!("{}: {error}", path.display()))
}

/// Reads all three shipped font files from `<assets>/ui/font`.
pub(crate) fn load_all(assets: &std::path::Path) -> Result<FontSet, String> {
    let standard = load(assets)?;
    let small = load_named(assets, "small.toml", 9, "small")?;
    let tiny = load_named(assets, "tiny.toml", 8, "tiny")?;
    Ok(FontSet {
        standard,
        small,
        tiny,
    })
}

fn load_named(
    assets: &std::path::Path,
    file_name: &str,
    expected_height: usize,
    directory: &'static str,
) -> Result<Font, String> {
    let path = assets.join("ui/font").join(file_name);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    parse_named(&text, file_name, expected_height, directory)
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// The `font` extension of the UI VM: `font.layout(string [, font name])`.
///
/// It decodes the string and returns `{width = W, height = 11, glyphs = {...}}` in font pixels. `W` is the sum of the advances and
/// `height` the glyph box's height. Each non-space character contributes one entry, in order: `{texture = <name>, x = <the running
/// advance before it>, width = <the glyph's width>}`; a character without a glyph uses the replacement. It never fails for a
/// string, and an argument that is not a string is a Lua error.
pub(crate) fn extension(fonts: Arc<FontSet>) -> Extension {
    Extension::new("font").function(
        "layout",
        Arc::new(move |arguments: &[Option<ConfigValue>]| match arguments {
            [Some(ConfigValue::String(text))] => Ok(vec![layout(&fonts.standard, text)]),
            [
                Some(ConfigValue::String(text)),
                Some(ConfigValue::String(name)),
            ] => fonts
                .get(name)
                .map(|font| vec![layout(font, text)])
                .ok_or_else(|| {
                    format!("font.layout: unknown font {name:?}; expected standard, small, tiny")
                }),
            [Some(ConfigValue::String(_)), Some(_)] => {
                Err("font.layout: font name must be a string: standard, small, tiny".to_owned())
            }
            _ => Err(
                "font.layout: expected a string and optional font name: standard, small, tiny"
                    .to_owned(),
            ),
        }),
    )
}

fn integer(value: usize) -> ConfigValue {
    ConfigValue::Integer(i64::try_from(value).unwrap_or(i64::MAX))
}

/// The layout of `text`: the table `font.layout` returns.
pub(crate) fn layout(font: &Font, text: &str) -> ConfigValue {
    let mut pen = 0_usize;
    let mut glyphs = Vec::new();
    for character in text.chars() {
        let known = font.glyphs.contains_key(&character);
        let glyph = font.glyph(character);
        if character != ' ' {
            let texture = if known {
                format!(
                    "ui/font/{}/U+{:04X}.png",
                    font.directory,
                    u32::from(character)
                )
            } else {
                format!("ui/font/{}/replacement.png", font.directory)
            };
            glyphs.push(ConfigValue::Table(BTreeMap::from([
                ("texture".to_owned(), ConfigValue::String(texture)),
                ("x".to_owned(), integer(pen)),
                ("width".to_owned(), integer(glyph.width())),
            ])));
        }
        pen += usize::try_from(glyph.advance).unwrap_or(usize::MAX);
    }
    ConfigValue::Table(BTreeMap::from([
        ("width".to_owned(), integer(pen)),
        ("height".to_owned(), integer(font.height)),
        ("glyphs".to_owned(), ConfigValue::Array(glyphs)),
    ]))
}

fn check_glyph(name: &str, glyph: &Glyph, height: usize) -> Result<(), String> {
    if glyph.rows.len() != height {
        return Err(format!(
            "glyph {name}: {} rows, not {height}",
            glyph.rows.len()
        ));
    }
    let width = glyph.width();
    if width == 0 || width > GLYPH_WIDTH_MAX {
        return Err(format!(
            "glyph {name}: width {width} is outside 1 to {GLYPH_WIDTH_MAX}"
        ));
    }
    for (index, row) in glyph.rows.iter().enumerate() {
        if row.len() != width {
            return Err(format!(
                "glyph {name}: row {index} is {} wide, not {width}",
                row.len()
            ));
        }
        if let Some(bad) = row.chars().find(|cell| !matches!(cell, '#' | '.')) {
            return Err(format!(
                "glyph {name}: row {index} holds {bad:?}, not '#' or '.'"
            ));
        }
    }
    if glyph.advance == 0 {
        return Err(format!("glyph {name}: advance 0, not at least 1"));
    }
    Ok(())
}

/// Parses `font.toml` and checks it.
///
/// # Errors
/// A message naming the problem: not valid TOML of the expected shape, a glyph that is not one character, a character outside
/// [`font_set`], a missing glyph, a glyph that is not 11 rows of equal width of at most 5 cells of `#` and `.`, an advance below
/// 1, or digits whose advances differ.
pub(crate) fn parse(text: &str) -> Result<Font, String> {
    parse_font(text, "font.toml", None, "glyphs")
}

fn parse_named(
    text: &str,
    file_name: &str,
    expected_height: usize,
    directory: &'static str,
) -> Result<Font, String> {
    parse_font(text, file_name, Some(expected_height), directory).map_err(|error| {
        if error.starts_with(file_name) {
            error
        } else {
            format!("{file_name}: {error}")
        }
    })
}

fn parse_font(
    text: &str,
    file_name: &str,
    expected_height: Option<usize>,
    directory: &'static str,
) -> Result<Font, String> {
    let file: File =
        toml::from_str(text).map_err(|error| format!("{file_name}: {}", error.message()))?;
    let height = match (file.height, expected_height) {
        (None, None) => GLYPH_HEIGHT,
        (Some(_), None) => return Err("font.toml: standard font must omit height".to_owned()),
        (None, Some(_)) => return Err(format!("{file_name}: height is missing")),
        (Some(height), Some(_)) if !(5..=GLYPH_HEIGHT).contains(&height) => {
            return Err(format!(
                "{file_name}: height {height} is outside 5 to {GLYPH_HEIGHT}"
            ));
        }
        (Some(height), Some(expected)) if height != expected => {
            return Err(format!("{file_name}: height {height}, expected {expected}"));
        }
        (Some(height), Some(_)) => height,
    };
    let set = font_set();
    let mut glyphs = BTreeMap::new();
    for (key, glyph) in file.glyph {
        let mut characters = key.chars();
        let (Some(character), None) = (characters.next(), characters.next()) else {
            return Err(format!("glyph {key:?} is not one character"));
        };
        if !set.contains(&character) {
            return Err(format!("glyph {key:?} is outside the font's set"));
        }
        check_glyph(&key, &glyph, height)?;
        glyphs.insert(character, glyph);
    }
    if let Some(missing) = set.iter().find(|character| !glyphs.contains_key(character)) {
        return Err(format!("glyph {missing:?} is missing"));
    }
    check_glyph("[replacement]", &file.replacement, height)?;
    let digit_advance = glyphs[&'0'].advance;
    if let Some(digit) = ('1'..='9').find(|digit| glyphs[digit].advance != digit_advance) {
        return Err(format!(
            "digit {digit} advances {}, not {digit_advance} like 0: digits must be tabular",
            glyphs[&digit].advance
        ));
    }
    Ok(Font {
        glyphs,
        replacement: file.replacement,
        height,
        directory,
    })
}

#[cfg(test)]
mod tests;
