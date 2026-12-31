//! Shipped font completeness, Lua layout, small/tiny font, and PNG pixel-parity tests.

use super::*;

#[test]
fn every_character_of_the_set_has_a_glyph_of_the_right_shape_and_nothing_else_has() {
    let font = shipped();
    let set = font_set();
    assert_eq!(set.len(), 95 + 10 + 4 + 4 + 22);
    assert_eq!(
        font.characters().collect::<BTreeSet<_>>(),
        set.iter().copied().collect()
    );
    for character in set {
        let glyph = font.glyph(character);
        assert_eq!(glyph.rows.len(), GLYPH_HEIGHT, "{character:?}");
        assert!(
            (1..=GLYPH_WIDTH_MAX).contains(&glyph.width()),
            "{character:?}"
        );
        assert!(
            glyph.rows.iter().all(|row| row.len() == glyph.width()),
            "{character:?}"
        );
        assert!(glyph.advance >= 1, "{character:?}");
    }
    let replacement = font.replacement();
    assert_eq!(replacement.rows.len(), GLYPH_HEIGHT);
    assert_eq!(replacement.width(), 5);
}

#[test]
fn layout_of_a_date_gives_the_entries_and_width_of_the_committed_font() {
    // The advances: the digits 6, space 4, O 6, c 6, t 5; the glyph widths are the row widths.
    assert_eq!(
        layout(&shipped(), "9 Oct 768"),
        table(
            49,
            vec![
                entry("ui/font/glyphs/U+0039.png", 0, 5),
                entry("ui/font/glyphs/U+004F.png", 10, 5),
                entry("ui/font/glyphs/U+0063.png", 16, 5),
                entry("ui/font/glyphs/U+0074.png", 22, 4),
                entry("ui/font/glyphs/U+0037.png", 31, 5),
                entry("ui/font/glyphs/U+0036.png", 37, 5),
                entry("ui/font/glyphs/U+0038.png", 43, 5),
            ]
        )
    );
    // The empty string and a string of spaces draw nothing and still take their room.
    assert_eq!(layout(&shipped(), ""), table(0, Vec::new()));
    assert_eq!(layout(&shipped(), "  "), table(8, Vec::new()));
}

#[test]
fn a_fada_vowel_has_its_own_glyph_and_an_unknown_character_the_replacement() {
    assert_eq!(
        layout(&shipped(), "á — ŵ"),
        table(
            26,
            vec![
                entry("ui/font/glyphs/U+00E1.png", 0, 5),
                entry("ui/font/glyphs/U+2014.png", 10, 5),
                entry("ui/font/glyphs/replacement.png", 20, 5),
            ]
        )
    );
    // The replacement takes the replacement's advance.
    assert_eq!(
        layout(&shipped(), "ŵŵ"),
        table(
            12,
            vec![
                entry("ui/font/glyphs/replacement.png", 0, 5),
                entry("ui/font/glyphs/replacement.png", 6, 5),
            ]
        )
    );
}

#[test]
fn the_lua_function_lays_out_a_string_and_refuses_anything_else() {
    use std::sync::{Mutex, PoisonError};

    use ck_lua::HostFunction;

    use crate::testing::{Extras, Harness};

    let seen: Arc<Mutex<Vec<ConfigValue>>> = Arc::default();
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            seen.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend(arguments.iter().flatten().cloned());
            Ok(Vec::new())
        })
    };
    let script = "local r = font.layout('9 Oct 768')\n\
        window.record(r.width, r.height, #r.glyphs, r.glyphs[2].texture, r.glyphs[2].x, r.glyphs[2].width)\n\
        local ok, message = pcall(font.layout, 7)\n\
        window.record(ok, tostring(message))\n\
        local none, text = pcall(font.layout)\n\
        window.record(none, tostring(text))";
    let _harness = Harness::new(
        script,
        Extras {
            functions: vec![("record", record)],
            extensions: vec![extension(Arc::new(shipped_set()))],
            ..Extras::default()
        },
    );
    let seen = seen.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let text = |value: &ConfigValue| match value {
        ConfigValue::String(text) => text.clone(),
        other => format!("{other:?}"),
    };
    assert_eq!(seen[0], ConfigValue::Integer(49));
    assert_eq!(seen[1], ConfigValue::Integer(11));
    assert_eq!(seen[2], ConfigValue::Integer(7));
    assert_eq!(text(&seen[3]), "ui/font/glyphs/U+004F.png");
    assert_eq!(seen[4], ConfigValue::Integer(10));
    assert_eq!(seen[5], ConfigValue::Integer(5));
    assert_eq!(seen[6], ConfigValue::Bool(false));
    assert!(
        text(&seen[7]).contains("font.layout: expected a string"),
        "{seen:?}"
    );
    assert_eq!(seen[8], ConfigValue::Bool(false));
    assert!(text(&seen[9]).contains("font.layout"), "{seen:?}");
}

#[test]
fn the_lua_layout_selects_a_named_font_and_reports_its_texture_namespace() {
    use std::sync::{Mutex, PoisonError};

    use ck_lua::HostFunction;

    use crate::testing::{Extras, Harness};

    let seen: Arc<Mutex<Vec<ConfigValue>>> = Arc::default();
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            seen.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend(arguments.iter().flatten().cloned());
            Ok(Vec::new())
        })
    };
    let script = "local r = font.layout('Nóis', 'small')\n\
        window.record(r.width, r.height, #r.glyphs, r.glyphs[2].texture)\n\
        local ok, bad = pcall(font.layout, 'x', 'big')\n\
        window.record(ok, tostring(bad))\n\
        local typed, type_error = pcall(font.layout, 'x', 7)\n\
        window.record(typed, tostring(type_error))";
    let _harness = Harness::new(
        script,
        Extras {
            functions: vec![("record", record)],
            extensions: vec![extension(Arc::new(shipped_set()))],
            ..Extras::default()
        },
    );
    let seen = seen.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(seen[0], ConfigValue::Integer(19));
    assert_eq!(seen[1], ConfigValue::Integer(9));
    assert_eq!(seen[2], ConfigValue::Integer(4));
    assert_eq!(
        seen[3],
        ConfigValue::String("ui/font/small/U+00F3.png".to_owned())
    );
    let error = |index| match &seen[index] {
        ConfigValue::String(error) => error,
        other => panic!("error string: {other:?}"),
    };
    assert_eq!(seen[4], ConfigValue::Bool(false));
    assert!(error(5).contains("standard, small, tiny"));
    assert_eq!(seen[6], ConfigValue::Bool(false));
    assert!(error(7).contains("standard, small, tiny"));
}

#[test]
fn the_shipped_small_and_tiny_fonts_are_complete_and_keep_their_box_heights() {
    let small_text = fs::read_to_string(directory().join("small.toml")).unwrap();
    let tiny_text = fs::read_to_string(directory().join("tiny.toml")).unwrap();
    for (name, text, height, folder) in [
        ("small.toml", small_text.as_str(), 9, "small"),
        ("tiny.toml", tiny_text.as_str(), 8, "tiny"),
    ] {
        let font = parse_named(text, name, height, folder).expect("the named font parses");
        assert_eq!(font.height, height);
        assert_eq!(
            font.characters().collect::<BTreeSet<_>>(),
            font_set().into_iter().collect()
        );
        assert_eq!(font.glyph(' ').width(), 1);
        assert_eq!(font.glyph(' ').rows, vec!["."; height]);
        assert_eq!(
            font.glyph(' ').advance,
            if folder == "small" { 3 } else { 2 }
        );
        assert!(
            font_set()
                .into_iter()
                .all(|character| font.glyph(character).rows.len() == height)
        );
        assert_eq!(font.glyph('0').advance, font.glyph('9').advance);
    }

    let small = parse_named(&small_text, "small.toml", 9, "small").unwrap();
    assert_eq!(small.glyph('a').advance, 5);
    assert_eq!(
        small.glyph('a').rows,
        [
            "....", "....", "....", ".###", "#..#", "#..#", ".###", "....", "...."
        ]
    );
    assert_eq!(small.glyph('M').width(), 5);

    let tiny = parse_named(&tiny_text, "tiny.toml", 8, "tiny").unwrap();
    assert_eq!(tiny.glyph('e').advance, 4);
    assert_eq!(&tiny.glyph('e').rows[3..6], [".##", "###", "##."]);
}

#[test]
fn degree_sign_uses_its_own_texture_in_each_font() {
    let fonts = shipped_set();
    for (name, folder) in [("standard", "glyphs"), ("small", "small"), ("tiny", "tiny")] {
        let font = fonts.get(name).unwrap();
        let ConfigValue::Table(result) = layout(font, "°") else {
            panic!("layout table")
        };
        assert_eq!(
            result["glyphs"],
            ConfigValue::Array(vec![entry(&format!("ui/font/{folder}/U+00B0.png"), 0, 3)])
        );
    }
}

#[test]
fn ellipsis_uses_its_own_texture_in_each_font() {
    let fonts = shipped_set();
    for (name, folder) in [("standard", "glyphs"), ("small", "small"), ("tiny", "tiny")] {
        let font = fonts.get(name).unwrap();
        let ConfigValue::Table(result) = layout(font, "…") else {
            panic!("layout table")
        };
        assert_eq!(
            result["glyphs"],
            ConfigValue::Array(vec![entry(&format!("ui/font/{folder}/U+2026.png"), 0, 5)])
        );
    }
}

#[test]
fn every_small_and_tiny_glyph_matches_the_frozen_art_after_box_padding() {
    let art_path = directory().join("tooltip-fonts-art.txt");
    let art = fs::read_to_string(&art_path).expect("the copied frozen art");
    for (marker, name, height, folder) in [
        ('B', "small.toml", 9, "small"),
        ('C', "tiny.toml", 8, "tiny"),
    ] {
        let text = fs::read_to_string(directory().join(name)).expect("font TOML");
        let font = parse_named(&text, name, height, folder).expect("valid named font");
        let expected = art_fonts(&art, marker, height);
        assert_eq!(
            font.replacement(),
            expected.get(&None).expect("replacement")
        );
        for character in font_set() {
            assert_eq!(
                font.glyph(character),
                expected.get(&Some(character)).expect("every art glyph"),
                "{name} {character:?}"
            );
        }
    }
}

#[test]
fn named_font_refusals_name_the_file_and_the_bad_height_or_glyph() {
    let text = fs::read_to_string(directory().join("small.toml")).expect("small font");
    let missing_height = text.replacen("height = 9\n", "", 1);
    assert!(
        parse_named(&missing_height, "small.toml", 9, "small")
            .unwrap_err()
            .contains("small.toml: height is missing")
    );
    let high = text.replacen("height = 9", "height = 12", 1);
    assert!(
        parse_named(&high, "small.toml", 9, "small")
            .unwrap_err()
            .contains("small.toml: height 12 is outside 5 to 11")
    );
    let missing = without(&text, "[glyph.\"ó\"]");
    let error = parse_named(&missing, "small.toml", 9, "small").unwrap_err();
    assert!(
        error.contains("small.toml") && error.contains("'ó'") && error.contains("missing"),
        "{error}"
    );

    let mut too_tall = text.clone();
    let replacement = too_tall.find("[replacement]").expect("replacement");
    let rows = too_tall[replacement..]
        .find("\nrows = [")
        .expect("replacement rows")
        + replacement;
    let start = rows + "\nrows = [".len();
    let end = too_tall[start..].find(']').expect("rows end") + start;
    too_tall.insert_str(end, ", \".\"");
    let error = parse_named(&too_tall, "small.toml", 9, "small").unwrap_err();
    assert!(
        error.contains("small.toml")
            && error.contains("replacement")
            && error.contains("10 rows, not 9"),
        "{error}"
    );
}

#[test]
fn every_small_and_tiny_png_is_their_font_data_and_no_extra_image_exists() {
    let assets = directory().join("../..");
    for (name, height, folder) in [("small.toml", 9, "small"), ("tiny.toml", 8, "tiny")] {
        let text = fs::read_to_string(directory().join(name)).expect("font TOML");
        let font = parse_named(&text, name, height, folder).expect("valid named font");
        let image_dir = directory().join(folder);
        let mut expected = BTreeSet::new();
        let check = |path: PathBuf, glyph: &Glyph| {
            let image = Image::decode(fs::File::open(&path).expect("glyph PNG"))
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            assert_eq!(image.width() as usize, glyph.width(), "{}", path.display());
            assert_eq!(image.height() as usize, height, "{}", path.display());
            let pixels: Vec<u8> = glyph
                .rows
                .iter()
                .flat_map(|row| row.chars())
                .flat_map(|cell| {
                    if cell == '#' {
                        [0xFF, 0xFF, 0xFF, 0xFF]
                    } else {
                        [0, 0, 0, 0]
                    }
                })
                .collect();
            assert_eq!(image.pixels(), pixels, "{}", path.display());
        };
        for character in font_set() {
            let file = format!("U+{:04X}.png", u32::from(character));
            check(
                assets.join(format!("ui/font/{folder}/{file}")),
                font.glyph(character),
            );
            expected.insert(file);
        }
        check(
            assets.join(format!("ui/font/{folder}/replacement.png")),
            font.replacement(),
        );
        if folder == "small" {
            let image =
                Image::decode(fs::File::open(assets.join("ui/font/small/U+0061.png")).unwrap())
                    .unwrap();
            assert_eq!((image.width(), image.height()), (4, 9));
            let pixel = |x: usize, y: usize| {
                let offset = (y * image.width() as usize + x) * 4;
                &image.pixels()[offset..offset + 4]
            };
            assert_eq!(pixel(1, 3), [255, 255, 255, 255]);
            assert_eq!(pixel(0, 3), [0, 0, 0, 0]);
        }
        expected.insert("replacement.png".to_owned());
        let actual: BTreeSet<String> = fs::read_dir(image_dir)
            .expect("font image directory")
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(actual, expected, "{folder}");
    }
}
