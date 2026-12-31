//! Tabular digits, glyph art metrics, invalid-font refusals, shipped scenario coverage, and startup tests.

use super::*;

#[test]
fn the_digits_are_tabular() {
    let font = shipped();
    let advances: BTreeSet<u32> = ('0'..='9').map(|digit| font.glyph(digit).advance).collect();
    assert_eq!(advances.len(), 1, "{advances:?}");
}

#[test]
fn outer_rows_are_used_only_for_accents_superscripts_descenders_and_subscripts() {
    let font = shipped();
    let blank = |glyph: &Glyph, rows: std::ops::Range<usize>| {
        glyph.rows[rows].iter().all(|row| !row.contains('#'))
    };
    let accented: BTreeSet<char> = "áéíóúÁÉÍÓÚ".chars().collect();
    let descending: BTreeSet<char> = "gjpqyþ,;".chars().collect();
    let raised: BTreeSet<char> = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻".chars().collect();
    let lowered: BTreeSet<char> = "₀₁₂₃₄₅₆₇₈₉".chars().collect();
    for character in font_set() {
        let glyph = font.glyph(character);
        if !blank(glyph, 0..2) {
            assert!(
                accented.contains(&character) || raised.contains(&character),
                "{character:?} above"
            );
        }
        if !blank(glyph, 9..11) {
            assert!(
                descending.contains(&character) || lowered.contains(&character),
                "{character:?} below"
            );
        }
        // Every glyph has something on its baseline side of the cap line, except the space.
        if character != ' ' {
            assert!(
                !blank(glyph, 2..9),
                "{character:?} has no pixel in the glyph box"
            );
        }
    }
    // A fada vowel is its plain vowel with an accent above and nothing else changed (the dot of the i aside).
    for (fada, plain) in "áéóúÁÉÓÚ".chars().zip("aeouAEOU".chars()) {
        assert_eq!(
            font.glyph(fada).rows[2..],
            font.glyph(plain).rows[2..],
            "{fada:?}"
        );
        assert_eq!(
            font.glyph(fada).advance,
            font.glyph(plain).advance,
            "{fada:?}"
        );
    }
}

#[test]
fn small_superscript_and_subscript_glyphs_match_the_approved_shapes() {
    let font = shipped();
    let digits = [
        ["###", "#.#", "#.#", "#.#", "###"],
        [".#.", "##.", ".#.", ".#.", "###"],
        ["##.", "..#", ".#.", "#..", "###"],
        ["##.", "..#", ".#.", "..#", "##."],
        ["#.#", "#.#", "###", "..#", "..#"],
        ["###", "#..", "##.", "..#", "##."],
        [".##", "#..", "###", "#.#", "###"],
        ["###", "..#", ".#.", ".#.", ".#."],
        ["###", "#.#", "###", "#.#", "###"],
        ["###", "#.#", "###", "..#", "##."],
    ];
    let signs = [
        ('⁺', ["...", ".#.", "###", ".#.", "..."]),
        ('⁻', ["...", "...", "###", "...", "..."]),
    ];
    for (index, character) in "⁰¹²³⁴⁵⁶⁷⁸⁹".chars().enumerate() {
        check_small_glyph(&font, character, &digits[index], 1);
    }
    for (character, rows) in signs {
        check_small_glyph(&font, character, &rows, 1);
    }
    for (index, character) in "₀₁₂₃₄₅₆₇₈₉".chars().enumerate() {
        check_small_glyph(&font, character, &digits[index], 6);
    }
}

fn check_small_glyph(font: &Font, character: char, shape: &[&str; 5], first_row: usize) {
    let glyph = font.glyph(character);
    let expected: Vec<String> = (0..GLYPH_HEIGHT)
        .map(|row| {
            if (first_row..first_row + shape.len()).contains(&row) {
                shape[row - first_row].to_owned()
            } else {
                "...".to_owned()
            }
        })
        .collect();
    assert_eq!(glyph.width(), 3, "{character:?}");
    assert_eq!(glyph.advance, 4, "{character:?}");
    assert_eq!(glyph.rows, expected, "{character:?}");
}

#[test]
fn superscript_two_has_its_own_layout_and_the_location_line_uses_it() {
    let font = shipped();
    assert_eq!(
        layout(&font, "m²"),
        table(
            10,
            vec![
                entry("ui/font/glyphs/U+006D.png", 0, 5),
                entry("ui/font/glyphs/U+00B2.png", 6, 3),
            ]
        )
    );
    let ConfigValue::Table(fields) = layout(&font, "building land: 4200 / 24200 m²") else {
        panic!("font.layout returns a table");
    };
    let ConfigValue::Array(glyphs) = &fields["glyphs"] else {
        panic!("font.layout returns glyph entries");
    };
    let Some(ConfigValue::Table(last)) = glyphs.last() else {
        panic!("the location line has a final glyph");
    };
    assert_eq!(
        last.get("texture"),
        Some(&ConfigValue::String("ui/font/glyphs/U+00B2.png".to_owned()))
    );
    assert_eq!(last.get("width"), Some(&ConfigValue::Integer(3)));
    assert!(!glyphs.iter().any(|glyph| matches!(
        glyph,
        ConfigValue::Table(fields)
            if fields.get("texture") == Some(&ConfigValue::String(REPLACEMENT_TEXTURE.to_owned()))
    )));
}

#[test]
fn each_glyph_png_equals_its_rows_pixel_for_pixel_and_no_other_png_is_there() {
    let font = shipped();
    let check = |path: PathBuf, glyph: &Glyph| {
        let image = Image::decode(fs::File::open(&path).expect("the glyph PNG"))
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert_eq!(image.width() as usize, glyph.width(), "{}", path.display());
        assert_eq!(image.height() as usize, GLYPH_HEIGHT, "{}", path.display());
        let expected: Vec<u8> = glyph
            .rows
            .iter()
            .flat_map(|row| row.chars())
            .flat_map(|cell| match cell {
                '#' => [0xFF, 0xFF, 0xFF, 0xFF],
                _ => [0, 0, 0, 0],
            })
            .collect();
        assert_eq!(image.pixels(), expected, "{}", path.display());
    };
    let assets = directory().join("../..");
    let mut names = BTreeSet::new();
    for character in font_set() {
        let name = glyph_texture(character);
        check(assets.join(&name), font.glyph(character));
        names.insert(name);
    }
    check(assets.join(REPLACEMENT_TEXTURE), font.replacement());
    names.insert(REPLACEMENT_TEXTURE.to_owned());
    let on_disk: BTreeSet<String> = fs::read_dir(directory().join("glyphs"))
        .expect("the glyphs directory")
        .map(|entry| {
            format!(
                "ui/font/glyphs/{}",
                entry.unwrap().file_name().to_string_lossy()
            )
        })
        .collect();
    assert_eq!(on_disk, names);
}

#[test]
fn the_panel_is_one_opaque_pixel() {
    let image = Image::decode(fs::File::open(directory().join("panel.png")).unwrap()).unwrap();
    assert_eq!((image.width(), image.height()), (1, 1));
    assert_eq!(image.pixels(), [0x2A, 0x21, 0x19, 0xFF]);
}

#[test]
fn texture_names_are_the_code_point_in_four_upper_case_hex_digits() {
    assert_eq!(glyph_texture('A'), "ui/font/glyphs/U+0041.png");
    assert_eq!(glyph_texture('á'), "ui/font/glyphs/U+00E1.png");
    assert_eq!(glyph_texture('·'), "ui/font/glyphs/U+00B7.png");
    assert_eq!(glyph_texture(' '), "ui/font/glyphs/U+0020.png");
}

#[test]
fn a_character_outside_the_set_draws_the_replacement() {
    let font = shipped();
    assert_eq!(font.glyph('ŵ'), font.replacement());
    assert_ne!(font.glyph('w'), font.replacement());
}

#[test]
fn the_readout_format_uses_only_characters_the_font_has() {
    let font = shipped();
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let text = format!("0123456789 {} · : speed paused", months.join(" "));
    for character in text.chars() {
        assert!(
            font.characters().any(|have| have == character),
            "{character:?}"
        );
    }
}

#[test]
fn a_bad_font_is_refused_naming_the_problem() {
    let text = shipped_text();
    let refused = |text: &str| parse(text).expect_err("refused");

    assert!(refused(&without(&text, "[glyph.\"A\"]")).contains("'A'"));
    assert!(refused(&without(&text, "[replacement]")).contains("replacement"));
    assert!(refused("").contains("font.toml"));
    // A glyph outside the set, and one that is not a single character.
    let extra = format!(
        "{text}\n[glyph.\"ŵ\"]\nadvance = 6\nrows = {}\n",
        rows_literal(".....")
    );
    assert!(refused(&extra).contains("outside the font's set"));
    let long = format!(
        "{text}\n[glyph.\"ab\"]\nadvance = 6\nrows = {}\n",
        rows_literal(".....")
    );
    assert!(refused(&long).contains("not one character"));
    // Shape: rows, width, cells, advance.
    let one_row_short = text.replacen("    \".###.\",\n", "", 1);
    assert!(refused(&one_row_short).contains("rows, not 11"));
    assert!(refused(&text.replacen("\".###.\"", "\".###..\"", 1)).contains("wide"));
    assert!(refused(&text.replacen("\".###.\"", "\".#x#.\"", 1)).contains("not '#' or '.'"));
    assert!(refused(&text.replacen("advance = 6", "advance = 0", 1)).contains("advance 0"));
    // Digits must have one advance.
    let digit = text.find("[glyph.\"7\"]\nadvance = 6").expect("the 7");
    let skewed = format!(
        "{}{}",
        &text[..digit],
        text[digit..].replacen("advance = 6", "advance = 5", 1)
    );
    assert!(refused(&skewed).contains("tabular"));
    // An unknown key in a glyph.
    assert!(
        refused(&text.replacen("advance = 4\n", "advance = 4\nkerning = 1\n", 1))
            .contains("kerning")
    );
}

fn rows_literal(row: &str) -> String {
    format!("[{}]", vec![format!("\"{row}\""); GLYPH_HEIGHT].join(", "))
}

/// The characters of `name` the font has no glyph for.
fn unsupported(font: &Font, name: &str) -> Vec<char> {
    let have: BTreeSet<char> = font.characters().collect();
    name.chars()
        .filter(|character| !have.contains(character))
        .collect()
}

/// Every unsupported character of every location name, local and English (CK-423), of every scenario under `scenarios`, as
/// `scenario: name: chars`.
fn unsupported_names(font: &Font, scenarios: &std::path::Path) -> Vec<String> {
    #[derive(Deserialize)]
    struct Scenario {
        locations: String,
    }
    #[derive(Deserialize, Default)]
    struct Locations {
        #[serde(default)]
        location: Vec<Named>,
    }
    #[derive(Deserialize)]
    struct Named {
        name: String,
        name_en: Option<String>,
    }
    let mut problems = Vec::new();
    let Ok(entries) = fs::read_dir(scenarios) else {
        return problems;
    };
    let mut directories: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
    directories.sort();
    for directory in directories.into_iter().filter(|path| path.is_dir()) {
        let scenario: Scenario = toml::from_str(
            &fs::read_to_string(directory.join("scenario.toml")).expect("scenario.toml"),
        )
        .expect("a valid scenario.toml");
        let locations: Locations = toml::from_str(
            &fs::read_to_string(directory.join(&scenario.locations)).expect("the locations file"),
        )
        .expect("a valid locations file");
        for named in locations.location {
            for shown in std::iter::once(&named.name).chain(named.name_en.as_ref()) {
                let missing = unsupported(font, shown);
                if !missing.is_empty() {
                    problems.push(format!(
                        "{}: {}: {missing:?}",
                        directory.file_name().unwrap().to_string_lossy(),
                        shown
                    ));
                }
            }
        }
    }
    problems
}

#[test]
fn every_location_name_of_every_shipped_scenario_is_fully_supported() {
    let scenarios = directory().join("../../scenarios");
    assert_eq!(
        unsupported_names(&shipped(), &scenarios),
        Vec::<String>::new()
    );
}

#[test]
fn every_name_pool_and_status_source_is_fully_supported_by_all_three_fonts() {
    #[derive(Deserialize)]
    struct Names {
        pool: BTreeMap<String, Pool>,
    }
    #[derive(Deserialize)]
    struct Pool {
        patronym: BTreeMap<String, String>,
        men: Vec<(String, String)>,
        women: Vec<String>,
    }
    #[derive(Deserialize)]
    struct Economy {
        status_profile: BTreeMap<String, Profile>,
    }
    #[derive(Deserialize)]
    struct Profile {
        sources: Vec<String>,
    }
    let game = directory().join("../../game");
    let read = |name: &str| fs::read_to_string(game.join(name)).expect("the shipped data file");
    let names: Names = toml::from_str(&read("lifecycle/names.toml")).expect("the name pools");
    let economy: Economy = toml::from_str(&read("economy.toml")).expect("the status profiles");
    let mut texts = Vec::new();
    for (key, pool) in names.pool {
        let men = pool
            .men
            .into_iter()
            .flat_map(|(name, genitive)| [name, genitive]);
        let shown = men.chain(pool.women).chain(pool.patronym.into_values());
        texts.extend(shown.map(|text| (format!("pool {key}"), text)));
    }
    for (key, profile) in economy.status_profile {
        let shown = profile.sources.into_iter();
        texts.extend(shown.map(|text| (format!("status profile {key}"), text)));
    }
    let fonts = shipped_set();
    let mut problems = Vec::new();
    for font_name in ["standard", "small", "tiny"] {
        let font = fonts.get(font_name).unwrap();
        for (place, text) in &texts {
            let missing = unsupported(font, text);
            if !missing.is_empty() {
                problems.push(format!("{font_name}: {place}: {text}: {missing:?}"));
            }
        }
    }
    assert_eq!(problems, Vec::<String>::new());
}

#[test]
fn the_names_check_accepts_a_fada_and_names_a_character_the_font_lacks() {
    let root = crate::testing::Dir::new();
    let scenario = root.0.join("scenarios/fixture");
    fs::create_dir_all(&scenario).unwrap();
    fs::write(
        scenario.join("scenario.toml"),
        "locations = \"locations.toml\"\n",
    )
    .unwrap();
    let location = |name: &str| format!("[[location]]\nname = \"{name}\"\n");
    let english = |name: &str| format!("[[location]]\nname = \"Fixture\"\nname_en = \"{name}\"\n");
    fs::write(
        scenario.join("locations.toml"),
        format!(
            "{}{}",
            location("Gaillimh \u{b7} Cill \u{c1}ine"),
            location("Ward\u{175}")
        ) + &english("Cork \u{1e03}")
            + &english("Cork"),
    )
    .unwrap();
    // The fada and the middle dot are drawn; the w with a circumflex is not.
    assert_eq!(
        unsupported_names(&shipped(), &root.0.join("scenarios")),
        [
            "fixture: Ward\u{175}: ['\u{175}']",
            "fixture: Cork \u{1e03}: ['\u{1e03}']"
        ]
    );
    // No scenarios directory is nothing to check.
    assert!(unsupported_names(&shipped(), &root.0.join("none")).is_empty());
}

/// A configuration beside an assets directory holding a scenario and (when `font` is some) the font file, headless.
fn run_with_font(font: Option<&str>) -> crate::lifecycle::Status {
    use std::sync::atomic::AtomicBool;

    let root = crate::testing::Dir::new();
    crate::game::tests::write_scenario(
        &root.0.join("assets/scenarios/fixture"),
        ck_sim::Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 0,
        },
    );
    // The scenario helper provides the shipped font and theme; this test decides what the run finds of the font.
    fs::remove_dir_all(root.0.join("assets/ui/font")).unwrap();
    if let Some(text) = font {
        fs::create_dir_all(root.0.join("assets/ui/font")).unwrap();
        fs::write(root.0.join("assets/ui/font/font.toml"), text).unwrap();
        for name in ["small.toml", "tiny.toml"] {
            fs::copy(
                directory().join(name),
                root.0.join("assets/ui/font").join(name),
            )
            .unwrap();
        }
    }
    let config = root.0.join("config.toml");
    fs::write(&config, "[game]\nscenario = \"assets/scenarios/fixture\"\n").unwrap();
    let options = crate::cli::RunOptions {
        export_ore_claims: None,
        config: Some(config),
        headless: true,
        backend: None,
        load: None,
        seed: Some(1),
        save: None,
    };
    crate::execute_with(
        &options,
        crate::Shared {
            quit: Arc::new(AtomicBool::new(false)),
            notifier: ck_window::Notifier::new(),
        },
        &[],
        |_| panic!("a headless run has no window plan"),
    )
}

#[test]
fn a_scenario_run_reads_the_font_at_start_up_and_refuses_a_missing_or_invalid_one() {
    assert_eq!(run_with_font(Some(&shipped_text())).code, 0);
    assert_eq!(run_with_font(None).code, 1, "a missing font.toml");
    assert_eq!(run_with_font(Some("")).code, 1, "an empty font.toml");
    assert_eq!(
        run_with_font(Some(&without(&shipped_text(), "[glyph.\"A\"]"))).code,
        1,
        "a font without a glyph"
    );
}

#[test]
fn without_a_scenario_no_font_is_read() {
    use std::sync::atomic::AtomicBool;

    let root = crate::testing::Dir::new();
    let config = root.0.join("config.toml");
    // The assets directory does not exist and nothing minds.
    fs::write(&config, "[render]\nassets = \"nowhere\"\n").unwrap();
    let options = crate::cli::RunOptions {
        export_ore_claims: None,
        config: Some(config),
        headless: true,
        backend: None,
        load: None,
        seed: None,
        save: None,
    };
    let status = crate::execute_with(
        &options,
        crate::Shared {
            quit: Arc::new(AtomicBool::new(false)),
            notifier: ck_window::Notifier::new(),
        },
        &[],
        |_| panic!("a headless run has no window plan"),
    );
    assert_eq!(status.code, 0);
}
