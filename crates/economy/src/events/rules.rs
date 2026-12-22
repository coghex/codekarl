//! Load and validate the event catalog, deeds, skills and precedence.

use super::{
    BTreeMap, BTreeSet, CatalogEntry, DataError, Deed, EventRules, Kind, MAX_FOCUS, MAX_GAIN_RATE,
    MAX_UNIT, Parser, Path, Registry, SLICE_THREE_TRAITS, Source, Table, Vocabulary, array,
    attribute_index, fs, only_keys, positive_u64, required, small_u32, strings,
};

/// The catalog's keys in the order the file writes them. The validated map keeps no file order, so the order is read from the key
/// positions of the parsed source itself (a key's spelling, quoted or not, is the parser's).
fn catalog_order(source: &Source<'_>, text: &str, table: &Table) -> Result<Vec<String>, DataError> {
    let parsed = toml::de::DeTable::parse(text)
        .map_err(|error| source.error("<document>", error.message().to_owned()))?;
    let Some(catalog) = parsed.get_ref().get("catalog") else {
        return Err(source.error("catalog", "missing value"));
    };
    let toml::de::DeValue::Table(entries) = catalog.get_ref() else {
        return Err(source.error("catalog", "expected a table"));
    };
    let mut positions: Vec<(usize, String)> = entries
        .iter()
        .map(|(key, _)| (key.span().start, key.get_ref().as_ref().to_owned()))
        .collect();
    positions.sort();
    let order: Vec<String> = positions.into_iter().map(|(_, key)| key).collect();
    let mut sorted = order.clone();
    sorted.sort();
    if sorted.iter().ne(table.keys()) {
        return Err(source.error("catalog", "the catalog's keys cannot be read in file order"));
    }
    Ok(order)
}

/// Which events and counters exist, for the cross-checks.
fn parse_catalog(
    source: &Source<'_>,
    table: &Table,
) -> Result<BTreeMap<String, CatalogEntry>, DataError> {
    let mut out = BTreeMap::new();
    for (key, node) in table {
        let entry = format!("catalog.{key}");
        let item = source.table(node, &entry)?;
        only_keys(
            source,
            item,
            &entry,
            &["kind", "graded", "stress_moves", "inherited"],
        )?;
        let kind_text = source.text(
            required(source, item, &entry, "kind")?,
            &format!("{entry}.kind"),
        )?;
        let kind = Kind::parse(kind_text).ok_or_else(|| {
            source.error(
                format!("{entry}.kind"),
                format!("`{kind_text}` is not a kind"),
            )
        })?;
        let flag = |name: &str| -> Result<bool, DataError> {
            item.get(name).map_or(Ok(false), |node| {
                source.boolean(node, &format!("{entry}.{name}"))
            })
        };
        let graded = source.boolean(
            required(source, item, &entry, "graded")?,
            &format!("{entry}.graded"),
        )?;
        let stress_moves = flag("stress_moves")?;
        if stress_moves && !(graded && kind == Kind::MindTrait) {
            return Err(source.error(
                format!("{entry}.stress_moves"),
                "only a graded mind trait is moved by stress",
            ));
        }
        if matches!(kind, Kind::Deed | Kind::Craft | Kind::MindTrait) && !graded {
            return Err(source.error(
                format!("{entry}.graded"),
                "a deed, craft or mind trait is graded",
            ));
        }
        if matches!(kind, Kind::Calling | Kind::Station | Kind::Background) && graded {
            return Err(source.error(
                format!("{entry}.graded"),
                "a calling, station or background is ungraded",
            ));
        }
        out.insert(
            key.clone(),
            CatalogEntry {
                kind,
                graded,
                stress_moves,
                inherited: flag("inherited")?,
            },
        );
    }
    Ok(out)
}

impl EventRules {
    /// Load `character-events.toml` and `attributes-skills.toml` from `directory` and validate them against the registry.
    ///
    /// # Errors
    /// Returns a source-qualified error for unreadable or invalid data.
    pub fn load(directory: &Path, registry: &Registry<'_>) -> Result<Self, DataError> {
        let read = |name: &str| -> Result<(String, String), DataError> {
            let path = directory.join(name);
            let file = path.display().to_string();
            fs::read_to_string(&path)
                .map(|text| (file.clone(), text))
                .map_err(|error| DataError {
                    file,
                    entry: "<file>".to_owned(),
                    problem: error.to_string(),
                })
        };
        let (events_file, events) = read("character-events.toml")?;
        let (attributes_file, attributes) = read("attributes-skills.toml")?;
        Self::parse(
            &events_file,
            &events,
            &attributes_file,
            &attributes,
            registry,
        )
    }

    /// Parse and validate both files' text; the file names appear in errors.
    ///
    /// # Errors
    /// Returns a source-qualified error for the first invalid entry.
    #[expect(
        clippy::too_many_lines,
        reason = "one pass over both files in the order the sections depend on each other"
    )]
    pub fn parse(
        events_file: &str,
        events_text: &str,
        attributes_file: &str,
        attributes_text: &str,
        registry: &Registry<'_>,
    ) -> Result<Self, DataError> {
        let attributes_source = Source {
            file: attributes_file,
        };
        let root = attributes_source.document(attributes_text)?;
        only_keys(
            &attributes_source,
            &root,
            "",
            &[
                "catalog",
                "catalog_names",
                "deeds",
                "craft_rise",
                "keep_while",
                "skills",
            ],
        )?;
        let section = |name: &str| -> Result<&Table, DataError> {
            attributes_source.table(required(&attributes_source, &root, "", name)?, name)
        };
        let catalog = parse_catalog(&attributes_source, section("catalog")?)?;
        for name in SLICE_THREE_TRAITS {
            if catalog
                .get(name)
                .is_none_or(|e| !(e.kind == Kind::MindTrait && e.graded))
            {
                return Err(attributes_source.error(
                    format!("catalog.{name}"),
                    "slice 3's trait must be a graded mind trait",
                ));
            }
        }
        for (name, graded) in registry
            .genetics
            .mendelian()
            .keys()
            .map(|n| (n, false))
            .chain(registry.genetics.graded().keys().map(|n| (n, true)))
        {
            match catalog.get(name) {
                Some(found) if found.graded == graded => {}
                Some(_) => {
                    return Err(attributes_source.error(
                        format!("catalog.{name}"),
                        "its graded flag disagrees with genetics/traits.toml",
                    ));
                }
                None => {
                    return Err(attributes_source.error(
                        "catalog",
                        format!("`{name}` of genetics/traits.toml is not a key of the catalog"),
                    ));
                }
            }
        }
        // The words of a chip (CK-375): a key that shows as other than itself; a key the catalog lacks is refused.
        let mut catalog_names = BTreeMap::new();
        if let Some(node) = root.get("catalog_names") {
            for (key, value) in attributes_source.table(node, "catalog_names")? {
                let entry = format!("catalog_names.{key}");
                if !catalog.contains_key(key) {
                    return Err(attributes_source
                        .error(&entry, format!("`{key}` is not a key of the catalog")));
                }
                let words = attributes_source.text(value, &entry)?;
                if words.is_empty() {
                    return Err(attributes_source.error(&entry, "the words are empty"));
                }
                catalog_names.insert(key.clone(), words.to_owned());
            }
        }
        let mut rules = Self {
            catalog,
            catalog_names,
            ..Self::default()
        };
        rules.culture_group = registry
            .peoples
            .cultures
            .iter()
            .map(|c| (c.id.clone(), c.subgroup.clone()))
            .collect();
        rules.parse_skills(&attributes_source, registry, section("skills")?)?;
        let mut parser = Parser {
            source: Source {
                file: attributes_file,
            },
            registry,
            catalog: rules.catalog.clone(),
            skills: rules.skills.list.clone(),
            counters: BTreeSet::new(),
        };
        rules.parse_deeds(&parser, section("deeds")?)?;
        parser.counters = rules.deeds.iter().map(|d| d.counter.clone()).collect();
        rules.parse_craft_rise(&parser, section("craft_rise")?)?;
        rules.catalog_order =
            catalog_order(&attributes_source, attributes_text, section("catalog")?)?;
        let mut kept = BTreeMap::new();
        for (key, node) in section("keep_while")? {
            let entry = format!("keep_while.{key}");
            parser.key(key, &entry)?;
            if !parser.catalog[key].kind.removable() {
                return Err(parser.error(&entry, format!("`{key}` is not a calling, station or background: only those can be removed by precedence")));
            }
            kept.insert(
                key.clone(),
                parser.conditions(node, &entry, Vocabulary::Keep)?,
            );
        }
        // Precedence scans in the authored catalog order.
        for key in &rules.catalog_order {
            if let Some(conditions) = kept.remove(key) {
                rules.keep_while.push((key.clone(), conditions));
            }
        }
        let events_source = Source { file: events_file };
        let events_root = events_source.document(events_text)?;
        only_keys(&events_source, &events_root, "", &["event"])?;
        parser.source = Source { file: events_file };
        let list = match events_root.get("event") {
            Some(node) => array(&events_source, node, "event")?,
            None => &[],
        };
        let mut seen = BTreeSet::new();
        for (index, node) in list.iter().enumerate() {
            let event = parser.event(node, index)?;
            if !seen.insert(event.id.clone()) {
                return Err(
                    events_source.error(format!("event.{}", event.id), "a duplicate event id")
                );
            }
            rules.events.push(event);
        }
        Ok(rules)
    }

    fn parse_deeds(&mut self, parser: &Parser<'_>, table: &Table) -> Result<(), DataError> {
        for (key, node) in table {
            let entry = format!("deeds.{key}");
            parser.key(key, &entry)?;
            if parser.catalog[key].kind != Kind::Deed {
                return Err(parser.error(&entry, format!("`{key}` is not a deed in the catalog")));
            }
            let item = parser.source.table(node, &entry)?;
            only_keys(&parser.source, item, &entry, &["counter", "thresholds"])?;
            let counter = parser
                .source
                .text(
                    required(&parser.source, item, &entry, "counter")?,
                    &format!("{entry}.counter"),
                )?
                .to_owned();
            let at = format!("{entry}.thresholds");
            let items = array(
                &parser.source,
                required(&parser.source, item, &entry, "thresholds")?,
                &at,
            )?;
            if items.len() != 6 {
                return Err(parser.error(&at, "a deed has six thresholds, for C to SSS"));
            }
            let mut thresholds = [0_u64; 6];
            for (slot, value) in thresholds.iter_mut().zip(items) {
                *slot = positive_u64(&parser.source, value, &at)?;
            }
            if thresholds[0] == 0 || thresholds.windows(2).any(|pair| pair[0] >= pair[1]) {
                return Err(parser.error(
                    &at,
                    "the thresholds must be strictly increasing from at least 1",
                ));
            }
            self.deeds.push(Deed {
                key: key.clone(),
                counter,
                thresholds,
            });
        }
        Ok(())
    }

    fn parse_craft_rise(&mut self, parser: &Parser<'_>, table: &Table) -> Result<(), DataError> {
        only_keys(&parser.source, table, "craft_rise", &["rise", "skills"])?;
        self.craft_rise.rise_ppb = parser.source.ppb(
            required(&parser.source, table, "craft_rise", "rise")?,
            "craft_rise.rise",
        )?;
        let skills = required(&parser.source, table, "craft_rise", "skills")?;
        for (craft, node) in parser.source.table(skills, "craft_rise.skills")? {
            let entry = format!("craft_rise.skills.{craft}");
            parser.key(craft, &entry)?;
            if parser.catalog[craft].kind != Kind::Craft {
                return Err(
                    parser.error(&entry, format!("`{craft}` is not a craft in the catalog"))
                );
            }
            let skill = parser.source.text(node, &entry)?;
            parser.skill(skill, &entry)?;
            self.craft_rise
                .skills
                .insert(craft.clone(), skill.to_owned());
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one section of the file, read in its own order"
    )]
    fn parse_skills(
        &mut self,
        source: &Source<'_>,
        registry: &Registry<'_>,
        table: &Table,
    ) -> Result<(), DataError> {
        only_keys(
            source,
            table,
            "skills",
            &[
                "list",
                "aptitude",
                "train_from",
                "gain_rate",
                "decay_used",
                "decay_unused",
                "use_spread",
                "use",
                "focus",
                "home_education",
            ],
        )?;
        let list = strings(
            source,
            required(source, table, "skills", "list")?,
            "skills.list",
        )?;
        if list.is_empty() || list.iter().enumerate().any(|(i, s)| list[..i].contains(s)) {
            return Err(source.error(
                "skills.list",
                "the skills are a non-empty list without repeats",
            ));
        }
        let rules = &mut self.skills;
        rules.list = list;
        let skill_names = rules.list.clone();
        let skill = |name: &str, entry: &str| -> Result<(), DataError> {
            if skill_names.iter().any(|s| s == name) {
                Ok(())
            } else {
                Err(source.error(entry, format!("`{name}` is not in `[skills].list`")))
            }
        };
        for (name, node) in source.table(
            required(source, table, "skills", "aptitude")?,
            "skills.aptitude",
        )? {
            let entry = format!("skills.aptitude.{name}");
            skill(name, &entry)?;
            let stat = source.text(node, &entry)?;
            rules.aptitude.insert(
                name.clone(),
                attribute_index(stat)
                    .filter(|index| *index < 9)
                    .ok_or_else(|| source.error(&entry, format!("`{stat}` is not a stat")))?,
            );
        }
        rules.train_from = small_u32(
            source,
            required(source, table, "skills", "train_from")?,
            "skills.train_from",
        )?;
        rules.gain_rate = source.milli_non_negative(
            required(source, table, "skills", "gain_rate")?,
            "skills.gain_rate",
        )?;
        if rules.gain_rate > MAX_GAIN_RATE {
            return Err(source.error(
                "skills.gain_rate",
                "the yearly growth rate is at most 100000",
            ));
        }
        rules.decay_used = i64::from(source.unit_milli(
            required(source, table, "skills", "decay_used")?,
            "skills.decay_used",
        )?);
        rules.decay_unused = i64::from(source.unit_milli(
            required(source, table, "skills", "decay_unused")?,
            "skills.decay_unused",
        )?);
        rules.use_spread = source.milli_non_negative(
            required(source, table, "skills", "use_spread")?,
            "skills.use_spread",
        )?;
        for (pop, node) in source.table(required(source, table, "skills", "use")?, "skills.use")? {
            let entry = format!("skills.use.{pop}");
            if !registry.pop_types.contains(&pop.as_str()) {
                return Err(source.error(&entry, format!("`{pop}` is not a pop type")));
            }
            for (sex, profile) in source.table(node, &entry)? {
                let at = format!("{entry}.{sex}");
                let sex = match sex.as_str() {
                    "m" => 'm',
                    "f" => 'f',
                    _ => return Err(source.error(&at, "a profile is for `m` or `f`")),
                };
                let mut values = BTreeMap::new();
                for (name, value) in source.table(profile, &at)? {
                    skill(name, &format!("{at}.{name}"))?;
                    values.insert(
                        name.clone(),
                        i64::from(source.unit_milli(value, &format!("{at}.{name}"))?),
                    );
                }
                rules.profiles.insert((pop.clone(), sex), values);
            }
        }
        let focus = source.table(required(source, table, "skills", "focus")?, "skills.focus")?;
        for (key, node) in focus {
            let entry = format!("skills.focus.{key}");
            match key.as_str() {
                "on" | "off" => {
                    let value = source.milli_non_negative(node, &entry)?;
                    if value > MAX_FOCUS {
                        return Err(source.error(&entry, "a focus multiplier is at most 10"));
                    }
                    if key == "on" {
                        rules.focus_on = value;
                    } else {
                        rules.focus_off = value;
                    }
                }
                "on_use" => rules.focus_on_use = source.boolean(node, &entry)?,
                "odds" => {
                    for (name, odds) in source.table(node, &entry)? {
                        let at = format!("{entry}.{name}");
                        let (pop, sex) = name
                            .rsplit_once('_')
                            .and_then(|(pop, sex)| match sex {
                                "m" => Some((pop, 'm')),
                                "f" => Some((pop, 'f')),
                                _ => None,
                            })
                            .filter(|(pop, _)| registry.pop_types.contains(pop))
                            .ok_or_else(|| {
                                source.error(&at, "odds are keyed `<pop type>_m` or `<pop type>_f`")
                            })?;
                        let mut weights = Vec::new();
                        for (focus_name, weight) in source.table(odds, &at)? {
                            weights.push((focus_name.clone(), small_u32(source, weight, &at)?));
                        }
                        if weights.iter().map(|(_, w)| u64::from(*w)).sum::<u64>() == 0 {
                            return Err(source.error(&at, "the odds are all zero"));
                        }
                        rules.focus_odds.insert((pop.to_owned(), sex), weights);
                    }
                }
                _ => {
                    let mut names = Vec::new();
                    for name in strings(source, node, &entry)? {
                        skill(&name, &entry)?;
                        names.push(name);
                    }
                    rules.focus_skills.insert(key.clone(), names);
                }
            }
        }
        rules.focus_skills.insert("balanced".to_owned(), Vec::new());
        for ((pop, sex), weights) in &rules.focus_odds {
            for (name, _) in weights {
                if !rules.focus_skills.contains_key(name) {
                    return Err(source.error(
                        format!("skills.focus.odds.{pop}_{sex}.{name}"),
                        "not a focus",
                    ));
                }
            }
        }
        let education = source.table(
            required(source, table, "skills", "home_education")?,
            "skills.home_education",
        )?;
        only_keys(
            source,
            education,
            "skills.home_education",
            &["rate", "age_factor", "scholarship_per_point"],
        )?;
        rules.education_rate = source.milli_non_negative(
            required(source, education, "skills.home_education", "rate")?,
            "skills.home_education.rate",
        )?;
        rules.scholarship_per_point = source.milli_non_negative(
            required(
                source,
                education,
                "skills.home_education",
                "scholarship_per_point",
            )?,
            "skills.home_education.scholarship_per_point",
        )?;
        if rules.education_rate > MAX_UNIT || rules.scholarship_per_point > MAX_UNIT {
            return Err(source.error(
                "skills.home_education",
                "the rate and the scholarship speed-up are at most 1",
            ));
        }
        let at = "skills.home_education.age_factor";
        for item in array(
            source,
            required(source, education, "skills.home_education", "age_factor")?,
            at,
        )? {
            let [age, factor] = array(source, item, at)? else {
                return Err(source.error(at, "an entry is [age, factor]"));
            };
            rules.age_factor.push((
                small_u32(source, age, at)?,
                source.milli_non_negative(factor, at)?,
            ));
        }
        if rules
            .age_factor
            .iter()
            .any(|(_, factor)| *factor > MAX_UNIT)
        {
            return Err(source.error(at, "an age factor is at most 1"));
        }
        if rules.age_factor.first().is_none_or(|(age, _)| *age != 0)
            || rules
                .age_factor
                .windows(2)
                .any(|pair| pair[0].0 >= pair[1].0)
        {
            return Err(source.error(at, "the ages start at 0 and increase"));
        }
        Ok(())
    }

    /// The deed whose grade follows `counter` for `key`, if any.
    #[must_use]
    pub fn deed(&self, key: &str) -> Option<&Deed> {
        self.deeds.iter().find(|deed| deed.key == key)
    }

    /// The index of a skill in [`SkillRules::list`](super::SkillRules::list).
    #[must_use]
    pub fn skill_index(&self, name: &str) -> Option<usize> {
        self.skills.list.iter().position(|skill| skill == name)
    }
}
