//! Loading figure research and structure, and validating relationships and locations.

use super::{
    AuthoredStrand, DeadParent, Figure, FigureData, FigureError, File, Houses, Node, Range, START,
    SlotData, Table, Year, day_of, thousandths, trait_entry,
};
use crate::{Office, PopLocator, Sex, connections::is_strand_kind};
use ck_economy::events::ROLES;
use std::collections::{BTreeMap, BTreeSet};

/// A member row of a slot: `count` people of a role.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotMember {
    /// The role, a key of [`ROLES`].
    pub role: String,
    /// How many.
    pub count: u32,
    /// The pop type of the place they join (`noble`, `clergy`, `labourer`, `peasant`).
    pub pop: String,
    /// The sex.
    pub sex: Sex,
    /// For a student: taken from noble families within reach.
    pub from_noble_families: bool,
}

// ---------------------------------------------------------------------------------------------------------------------
// The loader

/// What the research file says of one figure.
struct Research {
    name: String,
    genitive: String,
    byname: String,
    patronymic: String,
    sex: Sex,
    location: String,
    mother_tongue: String,
    second_languages: Vec<(String, Range)>,
    forced: Vec<(String, u8)>,
    excluded: Option<Vec<(String, u8)>>,
    beats: Vec<String>,
    role: String,
    note: String,
}

fn read_research(file: &File<'_>, table: &Table) -> Result<(String, Research), FigureError> {
    let key = file.text("figure", table, "key")?.to_owned();
    let entry = format!("figure.{key}");
    let mut second_languages = Vec::new();
    match table.get("second_languages") {
        None => {}
        Some(Node::Table(languages)) => {
            for (language, range) in languages {
                let at = format!("{entry}.second_languages.{language}");
                let bounds = match range {
                    Node::Array(items) if items.len() == 2 => items
                        .iter()
                        .map(|item| match item {
                            Node::Int(text) | Node::Float(text) => thousandths(text)
                                .filter(|value| *value <= 1000)
                                .ok_or_else(|| {
                                    file.error(
                                        &at,
                                        "a strength lies in 0..1 with at most three decimals",
                                    )
                                }),
                            _ => Err(file.error(&at, "a strength is a number")),
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                    _ => return Err(file.error(&at, "a range is `[low, high]`")),
                };
                if bounds[0] > bounds[1] {
                    return Err(file.error(&at, "the low strength exceeds the high strength"));
                }
                second_languages.push((
                    language.clone(),
                    Range {
                        low: bounds[0],
                        high: bounds[1],
                    },
                ));
            }
        }
        Some(_) => return Err(file.error(&entry, "`second_languages` must be a table")),
    }
    let forced = file
        .strings(&entry, table, "forced")?
        .iter()
        .map(|text| trait_entry(file, &entry, text))
        .collect::<Result<Vec<_>, _>>()?;
    let excluded = if table.contains_key("excluded") {
        Some(
            file.strings(&entry, table, "excluded")?
                .iter()
                .map(|text| trait_entry(file, &entry, text))
                .collect::<Result<Vec<_>, _>>()?,
        )
    } else {
        None
    };
    Ok((
        key,
        Research {
            name: file.text(&entry, table, "name")?.to_owned(),
            genitive: file.optional_text(&entry, table, "genitive")?.to_owned(),
            byname: file.optional_text(&entry, table, "byname")?.to_owned(),
            patronymic: file.optional_text(&entry, table, "patronymic")?.to_owned(),
            sex: file.sex(&entry, table)?,
            location: file.text(&entry, table, "location")?.to_owned(),
            mother_tongue: file.text(&entry, table, "mother_tongue")?.to_owned(),
            second_languages,
            forced,
            excluded,
            beats: file.strings(&entry, table, "beats")?,
            role: file.optional_text(&entry, table, "role")?.to_owned(),
            note: file.optional_text(&entry, table, "note")?.to_owned(),
        },
    ))
}

impl FigureData {
    /// Read the two files and check what they say by themselves: the keys, the offices, the roles, the strand kinds, the parents' sexes,
    /// the parent cycle, the gaps between a mother's births, and that no forced trait is excluded. The places and pops are joined by
    /// [`check_pops`](Self::check_pops).
    ///
    /// # Errors
    /// The first refusal, named.
    #[expect(
        clippy::too_many_lines,
        reason = "the two files are read in one pass, each table with its own fields"
    )]
    pub fn parse(research: &str, load: &str) -> Result<Self, FigureError> {
        let research_file = File {
            name: "ireland-768.toml",
        };
        let load_file = File {
            name: "ireland-768-load.toml",
        };
        let research_doc = research_file.document(research)?;
        let load_doc = load_file.document(load)?;

        // The research file: the figures by key, and the defaults' exclusions.
        let defaults: Vec<(String, u8)> = match research_doc.get("defaults") {
            None => Vec::new(),
            Some(Node::Table(table)) => research_file
                .strings("defaults", table, "excluded")?
                .iter()
                .map(|text| trait_entry(&research_file, "defaults.excluded", text))
                .collect::<Result<_, _>>()?,
            Some(_) => return Err(research_file.error("defaults", "expected a table")),
        };
        let mut researched: BTreeMap<String, Research> = BTreeMap::new();
        for table in research_file.tables(&research_doc, "figure")? {
            let (key, figure) = read_research(&research_file, table)?;
            if researched.insert(key.clone(), figure).is_some() {
                return Err(FigureError::DuplicateKey {
                    entry: "figure".to_owned(),
                    key,
                });
            }
        }

        // The load file.
        let mut figures: Vec<Figure> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for table in load_file.tables(&load_doc, "figure")? {
            let key = load_file.text("figure", table, "key")?.to_owned();
            let entry = format!("figure.{key}");
            if !seen.insert(key.clone()) {
                return Err(FigureError::DuplicateKey {
                    entry: "figure".to_owned(),
                    key,
                });
            }
            let said = researched
                .remove(&key)
                .ok_or_else(|| FigureError::UnknownKey {
                    entry: format!("{entry} (the load file)"),
                    key: key.clone(),
                })?;
            let office = match load_file.optional_text(&entry, table, "office")? {
                "" => None,
                "ruler" => Some(Office::Ruler),
                "high_cleric" => Some(Office::HighCleric),
                other => {
                    return Err(FigureError::Office {
                        entry,
                        office: other.to_owned(),
                    });
                }
            };
            let born = Year {
                year: load_file
                    .year(&entry, table, "born")?
                    .ok_or_else(|| load_file.error(&entry, "`born` is missing"))?,
                estimated: load_file
                    .boolean(&entry, table, "born_estimated")?
                    .unwrap_or(false),
            };
            let died_estimated = load_file
                .boolean(&entry, table, "died_estimated")?
                .unwrap_or(false);
            let died = load_file.year(&entry, table, "died")?.map(|year| Year {
                year,
                estimated: died_estimated,
            });
            let died_date = match load_file.optional_text(&entry, table, "died_date")? {
                "" => None,
                text => Some(day_of(text).ok_or_else(|| FigureError::Date {
                    entry: entry.clone(),
                    value: text.to_owned(),
                })?),
            };
            let alive_at_start = load_file
                .boolean(&entry, table, "alive_at_start")?
                .ok_or_else(|| load_file.error(&entry, "`alive_at_start` is missing"))?;
            let died_before_start = load_file
                .boolean(&entry, table, "died_before_start")?
                .unwrap_or(false);
            // The defaults' list is kept when a figure lists its own: a figure's entries add to it (and a trait both lists keeps the stricter).
            let mut excluded = defaults.clone();
            for (key, from) in said.excluded.unwrap_or_default() {
                match excluded.iter_mut().find(|(known, _)| *known == key) {
                    Some(known) => known.1 = known.1.min(from),
                    None => excluded.push((key, from)),
                }
            }
            // A trait is refused only when the level it is given is one the exclusion forbids (`poet` at C is allowed beside `poet:B`).
            for (forced, level) in &said.forced {
                if excluded
                    .iter()
                    .any(|(key, from)| key == forced && level >= from)
                {
                    return Err(FigureError::ForcedExcluded {
                        entry,
                        key: forced.clone(),
                    });
                }
            }
            figures.push(Figure {
                key,
                name: said.name,
                genitive: said.genitive,
                byname: said.byname,
                patronymic: said.patronymic,
                sex: said.sex,
                location: said.location,
                mother_tongue: said.mother_tongue,
                second_languages: said.second_languages,
                forced: said.forced,
                excluded,
                beats: said.beats,
                role: said.role,
                note: said.note,
                house: load_file.optional_text(&entry, table, "house")?.to_owned(),
                subhouse: load_file
                    .optional_text(&entry, table, "subhouse")?
                    .to_owned(),
                house_of_birth: load_file
                    .optional_text(&entry, table, "house_of_birth")?
                    .to_owned(),
                office,
                father: load_file.optional_text(&entry, table, "father")?.to_owned(),
                mother: load_file.optional_text(&entry, table, "mother")?.to_owned(),
                spouse: load_file.optional_text(&entry, table, "spouse")?.to_owned(),
                pop_kind: load_file.pop_kind(&entry, table)?,
                born,
                died,
                died_date,
                died_before_start,
                alive_at_start,
            });
        }
        // A figure of the research file that the load file does not name has no structure to load.
        if let Some(key) = researched.keys().next() {
            return Err(FigureError::UnknownKey {
                entry: "figure (the research file)".to_owned(),
                key: key.clone(),
            });
        }

        let mut dead_parents: Vec<DeadParent> = Vec::new();
        for table in load_file.tables(&load_doc, "dead_parent")? {
            let key = load_file.text("dead_parent", table, "key")?.to_owned();
            let entry = format!("dead_parent.{key}");
            if !seen.insert(key.clone()) {
                return Err(FigureError::DuplicateKey {
                    entry: "dead_parent".to_owned(),
                    key,
                });
            }
            dead_parents.push(DeadParent {
                name: load_file.text(&entry, table, "name")?.to_owned(),
                genitive: load_file
                    .optional_text(&entry, table, "genitive")?
                    .to_owned(),
                sex: load_file.sex(&entry, table)?,
                born: Year {
                    year: load_file
                        .year(&entry, table, "born")?
                        .ok_or_else(|| load_file.error(&entry, "`born` is missing"))?,
                    estimated: load_file
                        .boolean(&entry, table, "born_estimated")?
                        .unwrap_or(false),
                },
                died: load_file.year(&entry, table, "died")?,
                house: load_file.optional_text(&entry, table, "house")?.to_owned(),
                pop_kind: load_file.pop_kind(&entry, table)?,
                location: load_file.text(&entry, table, "location")?.to_owned(),
                key,
            });
        }

        let mut strands: Vec<AuthoredStrand> = Vec::new();
        for table in load_file.tables(&load_doc, "strand")? {
            let entry = format!(
                "strand.{}-{}",
                load_file.optional_text("strand", table, "a")?,
                load_file.optional_text("strand", table, "b")?
            );
            let strength = load_file.number(&entry, table, "strength")?;
            let kind = load_file.text(&entry, table, "kind")?.to_owned();
            if !is_strand_kind(&kind) {
                return Err(FigureError::StrandKind { entry, kind });
            }
            strands.push(AuthoredStrand {
                a: load_file.text(&entry, table, "a")?.to_owned(),
                b: load_file.text(&entry, table, "b")?.to_owned(),
                kind,
                strength: u8::try_from(strength)
                    .ok()
                    .filter(|value| (1..=10).contains(value))
                    .ok_or_else(|| load_file.error(&entry, "`strength` lies in 1..=10"))?,
            });
        }

        let mut slots: Vec<SlotData> = Vec::new();
        let mut slot_keys: BTreeSet<String> = BTreeSet::new();
        for table in load_file.tables(&load_doc, "slot")? {
            let key = load_file.text("slot", table, "key")?.to_owned();
            let entry = format!("slot.{key}");
            if !slot_keys.insert(key.clone()) {
                return Err(FigureError::DuplicateKey {
                    entry: "slot".to_owned(),
                    key,
                });
            }
            let mut members = Vec::new();
            for member in load_file.tables(table, "member")? {
                let role = load_file.text(&entry, member, "role")?.to_owned();
                if !ROLES.contains(&role.as_str()) {
                    return Err(FigureError::Role { entry, role });
                }
                members.push(SlotMember {
                    count: load_file.number(&entry, member, "count")?,
                    pop: load_file.text(&entry, member, "pop")?.to_owned(),
                    sex: load_file.sex(&entry, member)?,
                    from_noble_families: load_file
                        .boolean(&entry, member, "from_noble_families")?
                        .unwrap_or(false),
                    role,
                });
            }
            slots.push(SlotData {
                location: load_file.text(&entry, table, "location")?.to_owned(),
                members,
                key,
            });
        }

        let data = Self {
            figures,
            dead_parents,
            strands,
            slots,
            excluded: defaults,
            houses: Houses::default(),
        };
        data.check_structure()?;
        Ok(data)
    }

    /// Joins the house names (`houses.toml`, CK-375, read by [`Houses::parse`]). Every house key the load file uses (a figure's house, house of
    /// birth and subhouse, a dead parent's house) must be named, except the empty house.
    ///
    /// # Errors
    /// The first refusal, named.
    pub fn with_houses(mut self, text: &str) -> Result<Self, FigureError> {
        let houses = Houses::parse(text)?;
        let named = |entry: String, key: &str, subhouse: bool| -> Result<(), FigureError> {
            let known = if subhouse {
                houses.subhouses.contains_key(key)
            } else {
                houses.houses.contains_key(key)
            };
            if key.is_empty() || known {
                Ok(())
            } else {
                Err(FigureError::UnknownKey {
                    entry,
                    key: key.to_owned(),
                })
            }
        };
        for figure in &self.figures {
            let entry = format!("figure.{}", figure.key);
            named(entry.clone(), &figure.house, false)?;
            named(entry.clone(), &figure.house_of_birth, false)?;
            named(entry, &figure.subhouse, true)?;
        }
        for parent in &self.dead_parents {
            named(format!("dead_parent.{}", parent.key), &parent.house, false)?;
        }
        self.houses = houses;
        Ok(self)
    }

    /// The figure of `key`.
    #[must_use]
    pub fn figure(&self, key: &str) -> Option<&Figure> {
        self.figures.iter().find(|figure| figure.key == key)
    }

    /// The sex and birth year of the figure or dead parent `key`.
    fn person(&self, key: &str) -> Option<(Sex, u16)> {
        self.figure(key)
            .map(|figure| (figure.sex, figure.born.year))
            .or_else(|| {
                self.dead_parents
                    .iter()
                    .find(|parent| parent.key == key)
                    .map(|parent| (parent.sex, parent.born.year))
            })
    }

    /// The checks the files make by themselves: every key resolves, the parents are of the right sex, no figure is its own ancestor, no mother
    /// bore two children less than nine months apart (unless twins), and the dates agree.
    fn check_structure(&self) -> Result<(), FigureError> {
        for figure in &self.figures {
            let entry = format!("figure.{}", figure.key);
            for (parent, sex) in [(&figure.father, Sex::Male), (&figure.mother, Sex::Female)] {
                if parent.is_empty() {
                    continue;
                }
                let (found, _) = self.person(parent).ok_or_else(|| FigureError::UnknownKey {
                    entry: entry.clone(),
                    key: parent.clone(),
                })?;
                if found != sex {
                    return Err(FigureError::ParentSex {
                        entry,
                        parent: parent.clone(),
                    });
                }
            }
            if !figure.spouse.is_empty() && self.figure(&figure.spouse).is_none() {
                return Err(FigureError::UnknownKey {
                    entry,
                    key: figure.spouse.clone(),
                });
            }
            // A figure alive at the start may carry a later death as history (the death curve runs as for anyone); one dated before the start
            // contradicts `alive_at_start`.
            if figure.alive_at_start
                && (figure.died_before_start
                    || figure.died_date.is_some_and(|date| date < START)
                    || figure.died.is_some_and(|died| died.year < START.0))
            {
                return Err(FigureError::Dates {
                    entry,
                    problem: "a figure alive at the start has a death before it".to_owned(),
                });
            }
            if let Some(died) = figure.died
                && !figure.alive_at_start
                && died.year < figure.born.year
            {
                return Err(FigureError::Dates {
                    entry,
                    problem: "died before it was born".to_owned(),
                });
            }
        }
        for parent in &self.dead_parents {
            if let Some(died) = parent.died
                && died < parent.born.year
            {
                return Err(FigureError::Dates {
                    entry: format!("dead_parent.{}", parent.key),
                    problem: "died before it was born".to_owned(),
                });
            }
        }
        for strand in &self.strands {
            for key in [&strand.a, &strand.b] {
                if self.figure(key).is_none() {
                    return Err(FigureError::UnknownKey {
                        entry: format!("strand.{}-{}", strand.a, strand.b),
                        key: key.clone(),
                    });
                }
            }
        }
        self.check_cycles()?;
        self.check_birth_gaps()
    }

    /// The parent of `key` that is named (a figure's father and mother); dead parents name none.
    fn parents_of(&self, key: &str) -> Vec<&str> {
        self.figure(key)
            .map(|figure| {
                [&figure.father, &figure.mother]
                    .into_iter()
                    .filter(|parent| !parent.is_empty())
                    .map(String::as_str)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn check_cycles(&self) -> Result<(), FigureError> {
        // 1 on the path being walked, 2 done.
        let mut state: BTreeMap<&str, u8> = BTreeMap::new();
        for figure in &self.figures {
            self.visit(&figure.key, &mut state)?;
        }
        Ok(())
    }

    fn visit<'a>(
        &'a self,
        key: &'a str,
        state: &mut BTreeMap<&'a str, u8>,
    ) -> Result<(), FigureError> {
        match state.get(key) {
            Some(2) => return Ok(()),
            Some(_) => {
                return Err(FigureError::ParentCycle {
                    key: key.to_owned(),
                });
            }
            None => {}
        }
        state.insert(key, 1);
        for parent in self.parents_of(key) {
            self.visit(parent, state)?;
        }
        state.insert(key, 2);
        Ok(())
    }

    fn check_birth_gaps(&self) -> Result<(), FigureError> {
        // Births carry a year alone (1 January), so two children of one mother are twins (the same year) or twelve months or more apart: the
        // nine-month rule of slice 7 refuses nothing in the shipped data. It is checked on the dates all the same, so that it binds when
        // a finer date arrives.
        let mut by_mother: BTreeMap<&str, Vec<(&str, u16)>> = BTreeMap::new();
        for figure in &self.figures {
            if !figure.mother.is_empty() {
                by_mother
                    .entry(figure.mother.as_str())
                    .or_default()
                    .push((figure.key.as_str(), figure.born.year));
            }
        }
        for (mother, children) in by_mother {
            for (index, (first, born)) in children.iter().enumerate() {
                for (second, other) in &children[index + 1..] {
                    let months = u32::from(born.abs_diff(*other)) * 12;
                    if months != 0 && months < 9 {
                        return Err(FigureError::BirthGap {
                            mother: mother.to_owned(),
                            children: [(*first).to_owned(), (*second).to_owned()],
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// Join the files to the pops of a scenario (CK-370 §1): every figure's and dead parent's place has a pop of its `pop_kind`, and every slot's
    /// place has a pop of each member's pop type. `pops` is every pop of the map as `(locator, pop type, culture)`.
    ///
    /// # Errors
    /// The first figure, dead parent or slot whose place or pop does not exist, named.
    pub fn check_pops(&self, pops: &[(PopLocator, String, String)]) -> Result<(), FigureError> {
        let places: BTreeSet<&str> = pops.iter().map(|(pop, _, _)| pop.place.as_str()).collect();
        let has = |place: &str, kind: &str| {
            pops.iter()
                .any(|(pop, of, _)| pop.place == place && of == kind)
        };
        let check = |entry: String, place: &str, kind: &str| -> Result<(), FigureError> {
            if !places.contains(place) {
                return Err(FigureError::Pop {
                    entry,
                    place: place.to_owned(),
                    kind: String::new(),
                });
            }
            if !has(place, kind) {
                return Err(FigureError::Pop {
                    entry,
                    place: place.to_owned(),
                    kind: kind.to_owned(),
                });
            }
            Ok(())
        };
        for figure in &self.figures {
            check(
                format!("figure.{}", figure.key),
                &figure.location,
                figure.pop_kind.key(),
            )?;
        }
        for parent in &self.dead_parents {
            check(
                format!("dead_parent.{}", parent.key),
                &parent.location,
                parent.pop_kind.key(),
            )?;
        }
        for slot in &self.slots {
            for member in &slot.members {
                check(format!("slot.{}", slot.key), &slot.location, &member.pop)?;
            }
        }
        Ok(())
    }
}
