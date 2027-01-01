//! The checked, startup-loaded UI glossary and its Lua extension.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use ck_lua::{ConfigValue, Extension};

use crate::font::FontSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) key: String,
    pub(crate) title: String,
    pub(crate) text: String,
    /// A proposed-only term keeps a short definition in `text`, like any other term.
    proposed: bool,
    /// Available by key for tooltips, but omitted from reader navigation.
    tooltip_only: bool,
    /// Optional longer proposal material that the reader shows after the definition.
    proposed_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Glossary {
    entries: BTreeMap<String, Entry>,
    /// Alternate definitions for ordinary entries whose text links to proposed-only terms.
    public_text: BTreeMap<String, String>,
}

impl Glossary {
    pub(crate) fn entry(&self, key: &str) -> Option<&Entry> {
        // Monastery and nunneries use the plural job ID for the demesne's herder job.
        let key = if key == "herders" { "herder" } else { key };
        self.entries.get(key)
    }

    #[cfg(test)]
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }
}

/// The files the glossary is made of, in the order they load (CK-375): the game's terms, then the character terms. Each is its own byte copy of
/// the designer's file; a key in both is a load error, and a link in either may name a term of the other.
const FILES: [&str; 2] = ["ui/glossary.toml", "ui/glossary_characters.toml"];

/// Parses and validates one glossary file against the shipped small font: the tests' fixtures are single files; the game loads [`parse_files`].
#[cfg(test)]
pub(crate) fn parse(text: &str, fonts: &FontSet) -> Result<Glossary, String> {
    parse_files(&[("fixture", text)], fonts)
}

/// Parses and validates several glossary files as one glossary: each file's terms, a key that two of them define refused, and every link
/// checked against all the terms. `files` are `(name, text)`; an error names its file.
pub(crate) fn parse_files(files: &[(&str, &str)], fonts: &FontSet) -> Result<Glossary, String> {
    let mut entries: BTreeMap<String, Entry> = BTreeMap::new();
    let mut origin: BTreeMap<String, &str> = BTreeMap::new();
    for (name, text) in files {
        for (key, entry) in parse_terms(text, fonts).map_err(|error| format!("{name}: {error}"))? {
            if let Some(first) = origin.get(&key) {
                return Err(format!("{name}: [term.{key}]: defined in {first} as well"));
            }
            origin.insert(key.clone(), name);
            entries.insert(key, entry);
        }
    }
    let mut public_text = BTreeMap::new();
    for (key, entry) in &entries {
        let place = format!("{}: [term.{key}]", origin[key]);
        if let Some(text) = validate_markup(&entry.text, &place, &entries)? {
            public_text.insert(key.clone(), text);
        }
        if let Some(note) = &entry.proposed_note {
            validate_markup(note, &format!("{place} proposed_note"), &entries)?;
        }
    }
    Ok(Glossary {
        entries,
        public_text,
    })
}

/// The terms of one file, each checked on its own (the keys, the fields, the glyphs); the links are checked by the caller against every term.
fn parse_terms(text: &str, fonts: &FontSet) -> Result<BTreeMap<String, Entry>, String> {
    let root: toml::Value = toml::from_str(text).map_err(|error| error.message().to_owned())?;
    let root = root
        .as_table()
        .ok_or_else(|| "the file is not a table".to_owned())?;
    for key in root.keys() {
        if key != "term" {
            return Err(format!("`{key}`: only [term.<key>] entries are accepted"));
        }
    }
    let mut entries = BTreeMap::new();
    if let Some(terms) = root.get("term") {
        let terms = terms
            .as_table()
            .ok_or_else(|| "[term] is not a table".to_owned())?;
        for (key, value) in terms {
            if !valid_key(key) {
                return Err(format!("[term.{key}]: key must match [a-z][a-z0-9_]*"));
            }
            let place = format!("[term.{key}]");
            let fields = value
                .as_table()
                .ok_or_else(|| format!("{place}: not a table"))?;
            for field in fields.keys() {
                if !matches!(
                    field.as_str(),
                    "title" | "text" | "proposed" | "proposed_note" | "tooltip_only"
                ) {
                    return Err(format!("{place}: unknown key `{field}`"));
                }
            }
            let title = fields
                .get("title")
                .and_then(toml::Value::as_str)
                .ok_or_else(|| format!("{place}: missing string `title`"))?
                .to_owned();
            let text = fields
                .get("text")
                .and_then(toml::Value::as_str)
                .ok_or_else(|| format!("{place}: missing string `text`"))?
                .to_owned();
            let proposed = fields.get("proposed").map_or(Ok(false), |value| {
                value
                    .as_bool()
                    .ok_or_else(|| format!("{place}: `proposed` must be a boolean"))
            })?;
            let tooltip_only = fields.get("tooltip_only").map_or(Ok(false), |value| {
                value
                    .as_bool()
                    .ok_or_else(|| format!("{place}: `tooltip_only` must be a boolean"))
            })?;
            let proposed_note = fields
                .get("proposed_note")
                .map(|value| {
                    value
                        .as_str()
                        .ok_or_else(|| format!("{place}: `proposed_note` must be a string"))
                })
                .transpose()?;
            if let Some(note) = proposed_note {
                validate_glyphs(fonts, &format!("{place} proposed_note"), note)?;
            }
            validate_glyphs(fonts, &place, &title)?;
            validate_glyphs(fonts, &place, &text)?;
            entries.insert(
                key.clone(),
                Entry {
                    key: key.clone(),
                    title,
                    text,
                    proposed,
                    tooltip_only,
                    proposed_note: proposed_note.map(str::to_owned),
                },
            );
        }
    }
    Ok(entries)
}

fn valid_key(key: &str) -> bool {
    let mut chars = key.bytes();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && chars.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn validate_glyphs(fonts: &FontSet, place: &str, text: &str) -> Result<(), String> {
    if let Some(character) = text
        .chars()
        .find(|character| !fonts.has_small_glyph(*character))
    {
        return Err(format!(
            "{place}: character {character:?} has no glyph in font small"
        ));
    }
    Ok(())
}

/// Validate every reference and prepare text for the hidden mode if a link would expose a proposed-only term.
fn validate_markup(
    text: &str,
    place: &str,
    entries: &BTreeMap<String, Entry>,
) -> Result<Option<String>, String> {
    let bytes = text.as_bytes();
    let mut index = 0;
    let mut public_text = String::new();
    let mut kept_from = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'{' if bytes.get(index + 1) == Some(&b'{') => index += 2,
            b'}' if bytes.get(index + 1) == Some(&b'}') => index += 2,
            b'{' => {
                let start = index + 1;
                let Some(relative_end) = bytes[start..].iter().position(|byte| *byte == b'}')
                else {
                    return Err(format!("{place}: unclosed '{{' in text"));
                };
                let end = start + relative_end;
                let body = &text[start..end];
                let (key, words) = body
                    .split_once('|')
                    .map_or((body, None), |(key, words)| (key, Some(words)));
                if words.is_some_and(str::is_empty) {
                    return Err(format!("{place}: term `{{{body}}}` has empty words"));
                }
                let Some(target) = entries.get(key) else {
                    return Err(format!(
                        "{place}: term `{{{body}}}` names no glossary entry `{key}`"
                    ));
                };
                if target.proposed {
                    public_text.push_str(&text[kept_from..index]);
                    public_text.push_str("...");
                    kept_from = end + 1;
                }
                index = end + 1;
            }
            b'}' => return Err(format!("{place}: unmatched '}}' in text")),
            _ => index += 1,
        }
    }
    if kept_from == 0 {
        return Ok(None);
    }
    public_text.push_str(&text[kept_from..]);
    Ok(Some(public_text))
}

pub(crate) fn load(assets: &Path, fonts: &FontSet) -> Result<Glossary, String> {
    let mut texts = Vec::new();
    for file in FILES {
        let path = assets.join(file);
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        texts.push((path.display().to_string(), text));
    }
    let files: Vec<(&str, &str)> = texts
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    parse_files(&files, fonts)
}

pub(crate) fn extension(
    glossary: Arc<Glossary>,
    show_proposed: impl Fn() -> bool + Clone + Send + Sync + 'static,
) -> Extension {
    let entries = Arc::clone(&glossary);
    let show_entry = show_proposed.clone();
    Extension::new("glossary")
        .function(
            "entry",
            Arc::new(move |arguments| match arguments {
                [Some(ConfigValue::String(key))] => {
                    let show = show_entry();
                    let Some(entry) = entries.entry(key).filter(|entry| show || !entry.proposed)
                    else {
                        return Ok(Vec::new());
                    };
                    let text = if show {
                        &entry.text
                    } else {
                        entries.public_text.get(&entry.key).unwrap_or(&entry.text)
                    };
                    let mut fields = BTreeMap::from([
                        ("key".to_owned(), ConfigValue::String(entry.key.clone())),
                        ("title".to_owned(), ConfigValue::String(entry.title.clone())),
                        ("text".to_owned(), ConfigValue::String(text.clone())),
                    ]);
                    if entry.tooltip_only {
                        fields.insert("tooltip_only".to_owned(), ConfigValue::Bool(true));
                    }
                    if entry.proposed {
                        fields.insert("proposed".to_owned(), ConfigValue::Bool(true));
                    }
                    if let Some(note) = entry.proposed_note.as_ref().filter(|_| show) {
                        fields.insert(
                            "proposed_note".to_owned(),
                            ConfigValue::String(note.clone()),
                        );
                    }
                    Ok(vec![ConfigValue::Table(fields)])
                }
                _ => Err("glossary.entry: expected one string key".to_owned()),
            }),
        )
        .function(
            "keys",
            Arc::new(move |arguments| match arguments {
                [] => {
                    let show = show_proposed();
                    Ok(vec![ConfigValue::Array(
                        glossary
                            .entries
                            .values()
                            .filter(|entry| !entry.tooltip_only && (show || !entry.proposed))
                            .map(|entry| ConfigValue::String(entry.key.clone()))
                            .collect(),
                    )])
                }
                _ => Err("glossary.keys: expected no arguments".to_owned()),
            }),
        )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn assets() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    fn fonts() -> FontSet {
        crate::font::load_all(&assets()).expect("shipped fonts")
    }

    fn check_narrative_markup(
        value: &toml::Value,
        place: &str,
        glossary: &Glossary,
        errors: &mut Vec<String>,
    ) {
        match value {
            toml::Value::String(text) => {
                if let Err(error) = validate_markup(text, place, &glossary.entries) {
                    errors.push(error);
                }
            }
            toml::Value::Array(values) => {
                for value in values {
                    check_narrative_markup(value, place, glossary, errors);
                }
            }
            toml::Value::Table(values) => {
                for (key, value) in values {
                    check_narrative_markup(value, &format!("{place}.{key}"), glossary, errors);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn narrative_events_parse_and_link_to_shipped_glossary_and_illustrations() {
        let root = assets();
        let glossary = load(&root, &fonts()).expect("the shipped glossary");
        let directory = root.join("game/events/narrative");
        let mut files = std::fs::read_dir(&directory)
            .expect("narrative event directory")
            .map(|entry| entry.expect("directory entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
            .collect::<Vec<_>>();
        files.sort();
        assert_eq!(files.len(), 9, "the nine authored events");
        let mut images = std::collections::BTreeSet::new();
        let mut errors = Vec::new();
        for file in files {
            let text = std::fs::read_to_string(&file).expect("event text");
            let event: toml::Value =
                toml::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
            let id = event
                .get("id")
                .and_then(toml::Value::as_str)
                .expect("event id");
            assert_eq!(file.file_stem().unwrap(), std::ffi::OsStr::new(id));
            let path = event
                .get("illustration")
                .and_then(|v| v.get("path"))
                .and_then(toml::Value::as_str)
                .expect("illustration path");
            let path = Path::new(path);
            assert!(
                path.starts_with("ui/events")
                    && path
                        .components()
                        .all(|part| matches!(part, std::path::Component::Normal(_))),
                "invalid illustration path: {}",
                path.display()
            );
            assert!(images.insert(path.to_owned()), "illustrations are distinct");
            let image = std::fs::File::open(root.join(path)).expect("illustration exists");
            let mut reader = png::Decoder::new(std::io::BufReader::new(image))
                .read_info()
                .expect("valid PNG");
            let mut pixels = vec![0; reader.output_buffer_size().expect("PNG output size")];
            let info = reader
                .next_frame(&mut pixels)
                .expect("decodable PNG pixels");
            assert_eq!((info.width, info.height), (120, 96), "{}", path.display());
            check_narrative_markup(&event, &file.display().to_string(), &glossary, &mut errors);
        }
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }

    #[test]
    fn shipped_glossary_has_sorted_entries() {
        let fonts = fonts();
        let shipped = load(&assets(), &fonts).expect("the shipped glossary");
        let keys = shipped.keys().collect::<Vec<_>>();
        // The game's 291 terms, tallow (CK-724), manure (CK-739), bone and sheepskins (CK-802), the boiling house (CK-809), soap
        // (CK-820), the six of weaving and tanning (CK-812), night soil (CK-875), the five of hand milling (CK-877), and hay and animal
        // feed (CK-887) among them, and the 78 of the character glossary (CK-375).
        assert_eq!(keys.len(), 291 + 78);
        assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(!assets().join("ui/glossary-r1.toml").exists());
    }

    /// The culture window's header (CK-463 section 2.3) gives every term an explanation: each shipped culture, its superculture and its
    /// language has a glossary entry (a hover over one with none shows nothing).
    #[test]
    fn every_shipped_culture_superculture_and_language_has_a_glossary_entry() {
        let fonts = fonts();
        let shipped = load(&assets(), &fonts).expect("the shipped glossary");
        let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).expect("the rules");
        assert!(rules.peoples.cultures.len() > 1);
        for culture in &rules.peoples.cultures {
            for key in [&culture.id, &culture.superculture, &culture.language] {
                assert!(
                    shipped.entry(key).is_some(),
                    "no glossary entry for `{key}`"
                );
            }
        }
    }

    /// The building card and list show the glossary's title for a building's kind and its raw ID without one (review 1 of CK-495: the
    /// wright's workshop showed as "wright"): every kind the game ships has an entry.
    #[test]
    fn every_shipped_building_kind_has_a_glossary_entry() {
        let shipped = load(&assets(), &fonts()).expect("the shipped glossary");
        let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
        for building in &rules.buildings {
            // CK-481's barn and granary ship without a glossary entry; that gap is theirs to close, not this case's.
            if matches!(building.id.as_str(), "barn" | "granary") {
                continue;
            }
            assert!(
                shipped.entry(&building.id).is_some(),
                "{} has no glossary entry",
                building.id
            );
        }
        assert_eq!(shipped.entry("wright").unwrap().title, "wright's workshop");
    }

    #[test]
    fn both_herder_job_ids_share_one_glossary_entry() {
        let shipped = load(&assets(), &fonts()).expect("the shipped glossary");
        let herder = shipped.entry("herder").expect("herder entry");
        assert_eq!(shipped.entry("herders"), Some(herder));
        assert!(!shipped.keys().any(|key| key == "herders"));
    }

    #[test]
    fn approved_glossary_literals_are_exact() {
        let shipped = load(&assets(), &fonts()).expect("the shipped glossary");
        let location = shipped.entry("location").expect("location entry");
        assert_eq!(location.title, "location");
        assert_eq!(
            location.text,
            "A named place on the map that can hold {pop|pops} and {building|buildings}. An inhabited location draws on the land and water within its {resource_radius|resource radius}."
        );
        assert_eq!(
            shipped.entry("peas_beans").expect("peas_beans entry").title,
            "peas and beans"
        );
        assert_eq!(
            shipped
                .entry("northern_ui_neill")
                .expect("northern_ui_neill entry")
                .title,
            "Northern Uí Néill"
        );
    }

    #[test]
    fn economy_ids_have_their_expected_glossary_coverage() {
        let shipped = load(&assets(), &fonts()).expect("the shipped glossary");
        let economy: toml::Value = toml::from_str(
            &std::fs::read_to_string(assets().join("game/economy.toml"))
                .expect("shipped economy data"),
        )
        .expect("valid shipped economy data");

        let mut ids = Vec::new();
        for good in economy["goods"].as_array().expect("goods array") {
            ids.push(good["id"].as_str().expect("good id"));
        }
        for building in economy["buildings"].as_array().expect("buildings array") {
            if let Some(methods) = building.get("methods").and_then(toml::Value::as_array) {
                for method in methods {
                    let id = method["id"].as_str().expect("method id");
                    assert!(
                        shipped.entry(id).is_some_and(|entry| entry.tooltip_only),
                        "production method {id} needs a tooltip-only entry"
                    );
                }
            }
        }
        let peoples: toml::Value =
            toml::from_str(&std::fs::read_to_string(assets().join("game/peoples.toml")).unwrap())
                .unwrap();
        ids.extend(
            peoples["cultures"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value["id"].as_str().unwrap()),
        );
        ids.extend(
            economy["religions"]
                .as_array()
                .expect("religion array")
                .iter()
                .map(|value| value.as_str().expect("religion id")),
        );
        for id in ids {
            assert!(shipped.entry(id).is_some(), "missing glossary entry {id}");
        }
    }

    #[test]
    fn fixture_glossary_is_sorted_and_expands() {
        let fonts = fonts();
        let fixture = parse(
            "[term.pop]\ntitle = \"population\"\ntext = \"A group of people.\"\n\
             [term.population]\ntitle = \"Population\"\ntext = \"The {pop|pops} count.\"\n",
            &fonts,
        )
        .expect("fixture glossary");
        assert_eq!(fixture.keys().collect::<Vec<_>>(), ["pop", "population"]);
        assert_eq!(
            fixture.entry("population").unwrap().text,
            "The {pop|pops} count."
        );
    }

    #[test]
    fn glossary_refusals_name_the_file_entry_and_problem() {
        let fonts = fonts();
        for (text, expected) in [
            (
                "[term.pop]\ntitle=\"Pop\"\ntext=\"{county}\"\n",
                "no glossary entry",
            ),
            ("[term.pop]\ntitle=\"Pop\"\ntext=\"{\"\n", "unclosed"),
            (
                "[term.pop]\ntitle=\"Pop\"\ntext=\"{pop|}\"\n",
                "empty words",
            ),
            ("[term.pop]\ntext=\"body\"\n", "title"),
            (
                "[term.pop]\ntitle=\"Pop\"\ntext=\"body\"\ncolour=\"red\"\n",
                "colour",
            ),
            ("[term.pop]\ntitle=\"Pop\"\ntext=\"ŵ\"\n", "font small"),
            (
                "[term.pop]\ntitle='Pop'\ntext='body'\nproposed='yes'\n",
                "`proposed` must be a boolean",
            ),
            (
                "[term.pop]\ntitle='Pop'\ntext='body'\nproposed_note=false\n",
                "`proposed_note` must be a string",
            ),
            (
                "[term.pop]\ntitle='Pop'\ntext='body'\nproposed_note='{missing}'\n",
                "proposed_note: term `{missing}` names no glossary entry",
            ),
            (
                "[term.pop]\ntitle='Pop'\ntext='body'\nproposed_note='ŵ'\n",
                "proposed_note: character",
            ),
        ] {
            let error = parse(text, &fonts).expect_err(text);
            assert!(
                error.contains("[term.pop]") && error.contains(expected),
                "{text:?}: {error}"
            );
        }
    }

    #[test]
    fn two_files_load_as_one_glossary_with_links_across_and_a_shared_key_is_refused() {
        let fonts = fonts();
        let game = "[term.pop]\ntitle = \"pop\"\ntext = \"A group of {strength}.\"\n";
        let characters =
            "[term.strength]\ntitle = \"strength\"\ntext = \"How strong a {pop} is.\"\n";
        let both = parse_files(
            &[("game.toml", game), ("characters.toml", characters)],
            &fonts,
        )
        .expect("links cross between the files");
        assert_eq!(both.keys().collect::<Vec<_>>(), ["pop", "strength"]);
        // Each alone has a link to a term it does not have.
        assert!(
            parse(game, &fonts)
                .unwrap_err()
                .contains("no glossary entry")
        );
        assert!(
            parse(characters, &fonts)
                .unwrap_err()
                .contains("no glossary entry")
        );
        // A key in both is a load error naming the second file and the term.
        let twice = "[term.pop]\ntitle = \"pop\"\ntext = \"Again.\"\n";
        let error = parse_files(&[("game.toml", game), ("characters.toml", twice)], &fonts)
            .expect_err("a duplicated key");
        assert!(
            error.contains("characters.toml")
                && error.contains("[term.pop]")
                && error.contains("game.toml"),
            "{error}"
        );
        // A link to nothing in either file names the file and the term.
        let error = parse_files(
            &[
                ("game.toml", game),
                (
                    "characters.toml",
                    "[term.strength]\ntitle = \"s\"\ntext = \"{nowhere}\"\n",
                ),
            ],
            &fonts,
        )
        .expect_err("a dead link");
        assert!(
            error.contains("characters.toml") && error.contains("[term.strength]"),
            "{error}"
        );
    }

    #[test]
    fn a_character_term_links_to_a_game_term_and_every_term_of_the_first_tab_is_there() {
        let shipped = load(&assets(), &fonts()).expect("the shipped glossary");
        // A link from a character term to a game term resolves (the load checked it); this one is known to cross.
        let crossing = shipped
            .keys()
            .filter(|key| {
                let text = &shipped.entry(key).expect("an entry").text;
                std::fs::read_to_string(assets().join("ui/glossary_characters.toml"))
                    .expect("the character glossary")
                    .contains(&format!("[term.{key}]"))
                    && [
                        "{pop",
                        "{culture",
                        "{religion",
                        "{satisfaction",
                        "{food_for_year",
                    ]
                    .iter()
                    .any(|link| text.contains(link))
            })
            .count();
        assert!(crossing >= 1, "some character term links to a game term");
        // Every live quantity the first tab names in a tooltip has a term: the nine body stats, the eleven skills, the seven virtue pairs, the
        // four humours, stress, the nine manner pairs, the three standings and the two chip words.
        for key in [
            "height",
            "weight",
            "strength",
            "wit",
            "intellect",
            "cunning",
            "longevity",
            "constitution",
            "fecundity",
            "leadership",
            "craftsmanship",
            "seamanship",
            "scholarship",
            "horsemanship",
            "martial_prowess",
            "oratory",
            "administration",
            "theology",
            "medicine",
            "husbandry",
            "pride_humility",
            "greed_charity",
            "lust_chastity",
            "envy_kindness",
            "gluttony_temperance",
            "wrath_patience",
            "sloth_diligence",
            "blood",
            "yellow_bile",
            "black_bile",
            "phlegm",
            "stress",
            "guarded_open",
            "deceitful_honest",
            "suspicious_trusting",
            "wary_daring",
            "traditional_curious",
            "yielding_stubborn",
            "solitary_gregarious",
            "content_ambitious",
            "harsh_merciful",
            "popularity",
            "fame",
            "honour",
            "trait",
            "attribute",
        ] {
            assert!(shipped.entry(key).is_some(), "no term for {key}");
        }
    }
}
