//! Exact character event conditions, effects and event parsing.

use super::{
    BTreeMap, CatalogEntry, Conditions, DataError, Effect, Event, Factor, HUMOURS, Kind,
    MANNER_PAIRS, MAX_GRADE, Node, Parser, SexRule, StandingKind, StressFactor, Trigger,
    VICE_PAIRS, Vocabulary, array, attribute_index, only_keys, positive_u64, required, small_u32,
    strings,
};

impl Parser<'_> {
    pub(super) fn error(&self, entry: impl Into<String>, problem: impl Into<String>) -> DataError {
        self.source.error(entry, problem)
    }

    pub(super) fn key(&self, name: &str, entry: &str) -> Result<(), DataError> {
        if self.catalog.contains_key(name) {
            Ok(())
        } else {
            Err(self.error(entry, format!("`{name}` is not a key of the catalog")))
        }
    }

    pub(super) fn skill(&self, name: &str, entry: &str) -> Result<(), DataError> {
        if self.skills.iter().any(|skill| skill == name) {
            Ok(())
        } else {
            Err(self.error(entry, format!("`{name}` is not in `[skills].list`")))
        }
    }

    fn pop_type(&self, name: &str, entry: &str) -> Result<(), DataError> {
        if self.registry.pop_types.contains(&name) {
            Ok(())
        } else {
            Err(self.error(entry, format!("`{name}` is not a pop type")))
        }
    }

    fn subgroup(&self, name: &str, entry: &str) -> Result<(), DataError> {
        if self.registry.peoples.subgroups.iter().any(|g| g == name) {
            Ok(())
        } else {
            Err(self.error(entry, format!("`{name}` is not a culture subgroup")))
        }
    }

    fn pair(names: &[&str], name: &str) -> Option<usize> {
        names.iter().position(|known| *known == name)
    }

    fn pair_values(
        &self,
        node: &Node,
        entry: &str,
        names: &[&str],
    ) -> Result<Vec<(usize, i64)>, DataError> {
        let mut out = Vec::new();
        for (name, value) in self.source.table(node, entry)? {
            let at = format!("{entry}.{name}");
            let index = Self::pair(names, name)
                .ok_or_else(|| self.error(&at, format!("`{name}` is not a known pair")))?;
            out.push((index, self.source.milli(value, &at)?));
        }
        Ok(out)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one arm per condition of the vocabulary, in the file's own order"
    )]
    pub(super) fn conditions(
        &self,
        node: &Node,
        entry: &str,
        vocabulary: Vocabulary,
    ) -> Result<Conditions, DataError> {
        let table = self.source.table(node, entry)?;
        let mut allowed = vec![
            "age",
            "sex",
            "pop_type",
            "culture_group",
            "has",
            "lacks",
            "skill_min",
            "virtue_min",
            "virtue_max",
            "manner_min",
            "manner_max",
            "over_threshold_min",
            "over_threshold",
        ];
        match vocabulary {
            Vocabulary::Event => {}
            Vocabulary::Keep => allowed.extend(["lacks_land", "pop_luxuries_min"]),
            Vocabulary::Epithet => allowed.extend([
                "grade_min",
                "stat_max_by_sex",
                "weight_ratio_min",
                "count_min",
                "adult",
            ]),
            Vocabulary::Moment => allowed.extend([
                "ruler_years_min",
                "years_in_pop_min",
                "in_ruling_house",
                "standing_min",
            ]),
        }
        only_keys(&self.source, table, entry, &allowed)?;
        let mut out = Conditions::default();
        for (key, node) in table {
            let at = format!("{entry}.{key}");
            match key.as_str() {
                "age" => {
                    let items = array(&self.source, node, &at)?;
                    let [low, high] = items else {
                        return Err(self.error(&at, "an age range has exactly two numbers"));
                    };
                    let range = [
                        small_u32(&self.source, low, &at)?,
                        small_u32(&self.source, high, &at)?,
                    ];
                    if range[0] > range[1] {
                        return Err(self.error(&at, "the low age is above the high age"));
                    }
                    out.age = Some(range);
                }
                "sex" => {
                    out.sex = Some(match self.source.text(node, &at)? {
                        "m" => SexRule::Male,
                        "f" => SexRule::Female,
                        _ => return Err(self.error(&at, "a sex is \"m\" or \"f\"")),
                    });
                }
                "pop_type" => {
                    for name in strings(&self.source, node, &at)? {
                        self.pop_type(&name, &at)?;
                        out.pop_type.push(name);
                    }
                }
                "culture_group" => {
                    for name in strings(&self.source, node, &at)? {
                        self.subgroup(&name, &at)?;
                        out.culture_group.push(name);
                    }
                }
                "has" | "lacks" => {
                    let names = strings(&self.source, node, &at)?;
                    for name in &names {
                        self.key(name, &at)?;
                    }
                    if key == "has" {
                        out.has = names;
                    } else {
                        out.lacks = names;
                    }
                }
                "skill_min" => {
                    for (name, value) in self.source.table(node, &at)? {
                        let item = format!("{at}.{name}");
                        self.skill(name, &item)?;
                        out.skill_min
                            .push((name.clone(), self.source.milli(value, &item)?));
                    }
                }
                "virtue_min" => out.virtue_min = self.pair_values(node, &at, &VICE_PAIRS)?,
                "virtue_max" => out.virtue_max = self.pair_values(node, &at, &VICE_PAIRS)?,
                "manner_min" => out.manner_min = self.pair_values(node, &at, &MANNER_PAIRS)?,
                "manner_max" => out.manner_max = self.pair_values(node, &at, &MANNER_PAIRS)?,
                "over_threshold_min" => {
                    out.over_threshold_min = Some(self.source.milli_non_negative(node, &at)?);
                }
                "over_threshold" => {
                    if !self.source.boolean(node, &at)? {
                        return Err(self.error(&at, "`over_threshold` is only ever true"));
                    }
                    out.over_threshold = true;
                }
                "grade_min" => {
                    for (name, value) in self.source.table(node, &at)? {
                        let item = format!("{at}.{name}");
                        self.key(name, &item)?;
                        if !self.catalog[name].graded {
                            return Err(self.error(item, format!("`{name}` is not a graded trait")));
                        }
                        let level = u8::try_from(self.source.integer(value, &item)?)
                            .ok()
                            .filter(|level| (1..=MAX_GRADE).contains(level))
                            .ok_or_else(|| self.error(&item, "a grade is 1 (C) to 6 (SSS)"))?;
                        out.grade_min.push((name.clone(), level));
                    }
                }
                "stat_max_by_sex" => {
                    for (name, value) in self.source.table(node, &at)? {
                        let item = format!("{at}.{name}");
                        let stat = attribute_index(name).ok_or_else(|| {
                            self.error(&item, format!("`{name}` is not a genetic stat"))
                        })?;
                        let limits = self.source.table(value, &item)?;
                        only_keys(&self.source, limits, &item, &["m", "f"])?;
                        let limit = |sex: &str| -> Result<i64, DataError> {
                            self.source.milli_non_negative(
                                required(&self.source, limits, &item, sex)?,
                                &format!("{item}.{sex}"),
                            )
                        };
                        out.stat_max_by_sex.push((stat, limit("m")?, limit("f")?));
                    }
                }
                "weight_ratio_min" => {
                    let ratio = self.source.milli_non_negative(node, &at)?;
                    if ratio == 0 {
                        return Err(self.error(&at, "a weight ratio is above 0"));
                    }
                    out.weight_ratio_min = Some(ratio);
                }
                "count_min" => {
                    for (name, value) in self.source.table(node, &at)? {
                        let item = format!("{at}.{name}");
                        if !self.counters.contains(name) {
                            return Err(
                                self.error(item, format!("`{name}` is not a counter of `[deeds]`"))
                            );
                        }
                        out.count_min
                            .push((name.clone(), positive_u64(&self.source, value, &item)?));
                    }
                }
                "adult" => {
                    if !self.source.boolean(node, &at)? {
                        return Err(self.error(&at, "`adult` is only ever true"));
                    }
                    out.adult = true;
                }
                "lacks_land" => {
                    if !self.source.boolean(node, &at)? {
                        return Err(self.error(&at, "`lacks_land` is only ever true"));
                    }
                    out.lacks_land = true;
                }
                "ruler_years_min" => {
                    out.ruler_years_min = Some(small_u32(&self.source, node, &at)?);
                }
                "years_in_pop_min" => {
                    out.years_in_pop_min = Some(small_u32(&self.source, node, &at)?);
                }
                "in_ruling_house" => {
                    if !self.source.boolean(node, &at)? {
                        return Err(self.error(&at, "`in_ruling_house` is only ever true"));
                    }
                    out.in_ruling_house = true;
                }
                "standing_min" => {
                    let table = self.source.table(node, &at)?;
                    only_keys(&self.source, table, &at, &["fame"])?;
                    out.fame_min = Some(self.source.milli(
                        required(&self.source, table, &at, "fame")?,
                        &format!("{at}.fame"),
                    )?);
                }
                _ => {
                    let value = self.source.integer(node, &at)?;
                    if !(0..=1000).contains(&value) {
                        return Err(self.error(&at, "luxuries are in permille, 0..1000"));
                    }
                    out.pop_luxuries_min = Some(i64::try_from(value).unwrap_or(0));
                }
            }
        }
        Ok(out)
    }

    fn multipliers(
        &self,
        node: &Node,
        entry: &str,
        pop: bool,
    ) -> Result<BTreeMap<String, i64>, DataError> {
        let mut out = BTreeMap::new();
        for (name, value) in self.source.table(node, entry)? {
            let at = format!("{entry}.{name}");
            if pop {
                self.pop_type(name, &at)?;
            } else {
                self.subgroup(name, &at)?;
            }
            out.insert(name.clone(), self.source.milli_non_negative(value, &at)?);
        }
        Ok(out)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one arm per factor of the vocabulary"
    )]
    fn factor(&self, node: &Node, entry: &str) -> Result<Factor, DataError> {
        let table = self.source.table(node, entry)?;
        let first = [
            "humour",
            "stress",
            "virtue",
            "manner",
            "skill",
            "pop_type",
            "culture_group",
            "grade",
        ]
        .into_iter()
        .find(|name| table.contains_key(*name))
        .ok_or_else(|| self.error(entry, "unknown factor"))?;
        let value = |key: &str| required(&self.source, table, entry, key);
        let at = |key: &str| format!("{entry}.{key}");
        let factor = match first {
            "humour" => {
                only_keys(&self.source, table, entry, &["humour"])?;
                let name = self.source.text(value("humour")?, &at("humour"))?;
                Factor::Humour(
                    HUMOURS.iter().position(|h| *h == name).ok_or_else(|| {
                        self.error(at("humour"), format!("`{name}` is not a humour"))
                    })?,
                )
            }
            "stress" => {
                only_keys(&self.source, table, entry, &["stress"])?;
                match self.source.text(value("stress")?, &at("stress"))? {
                    "cause" => Factor::Stress(StressFactor::Cause),
                    "lift" => Factor::Stress(StressFactor::Lift),
                    _ => {
                        return Err(
                            self.error(at("stress"), "a stress factor is \"cause\" or \"lift\"")
                        );
                    }
                }
            }
            "virtue" | "manner" => {
                let is_virtue = first == "virtue";
                only_keys(&self.source, table, entry, &[first, "per"])?;
                let name = self.source.text(value(first)?, &at(first))?;
                let pair = Self::pair(
                    if is_virtue {
                        &VICE_PAIRS
                    } else {
                        &MANNER_PAIRS
                    },
                    name,
                )
                .ok_or_else(|| self.error(at(first), format!("`{name}` is not a known pair")))?;
                let per = self.source.milli(value("per")?, &at("per"))?;
                if is_virtue {
                    Factor::Virtue { pair, per }
                } else {
                    Factor::Manner { pair, per }
                }
            }
            "skill" => {
                only_keys(&self.source, table, entry, &["skill", "craft"])?;
                if !self.source.boolean(value("craft")?, &at("craft"))? {
                    return Err(self.error(
                        at("craft"),
                        "the skill factor is the craft form: `craft = true`",
                    ));
                }
                let name = self.source.text(value("skill")?, &at("skill"))?;
                self.skill(name, &at("skill"))?;
                Factor::Craft(name.to_owned())
            }
            "pop_type" => {
                only_keys(&self.source, table, entry, &["pop_type"])?;
                Factor::PopType(self.multipliers(value("pop_type")?, &at("pop_type"), true)?)
            }
            "culture_group" => {
                only_keys(&self.source, table, entry, &["culture_group"])?;
                Factor::CultureGroup(self.multipliers(
                    value("culture_group")?,
                    &at("culture_group"),
                    false,
                )?)
            }
            "grade" => {
                only_keys(&self.source, table, entry, &["grade", "by"])?;
                let key = self.source.text(value("grade")?, &at("grade"))?;
                self.key(key, &at("grade"))?;
                if !self.catalog[key].graded {
                    return Err(self.error(at("grade"), format!("`{key}` is not graded")));
                }
                let items = array(&self.source, value("by")?, &at("by"))?;
                if items.len() != 7 {
                    return Err(
                        self.error(at("by"), "a grade factor has seven values, none to SSS")
                    );
                }
                let mut by = [0_i64; 7];
                for (slot, item) in by.iter_mut().zip(items) {
                    *slot = self.source.milli_non_negative(item, &at("by"))?;
                }
                Factor::Grade {
                    key: key.to_owned(),
                    by,
                }
            }
            _ => return Err(self.error(entry, "unknown factor")),
        };
        Ok(factor)
    }

    fn graded_kind(&self, key: &str, entry: &str, effect: &str) -> Result<CatalogEntry, DataError> {
        self.key(key, entry)?;
        let found = self.catalog[key];
        let allowed = match effect {
            "raise_grade" | "lower_grade" => found.kind == Kind::MindTrait && found.graded,
            "grant" => matches!(
                found.kind,
                Kind::Craft | Kind::Calling | Kind::Station | Kind::Background
            ),
            _ => found.kind.removable(),
        };
        if allowed {
            Ok(found)
        } else {
            Err(self.error(
                entry,
                format!(
                    "`{effect}` does not apply to `{key}`: its kind is {:?}",
                    found.kind
                ),
            ))
        }
    }

    fn effect(&self, node: &Node, entry: &str) -> Result<Effect, DataError> {
        let table = self.source.table(node, entry)?;
        let first = [
            "raise_grade",
            "lower_grade",
            "grant",
            "remove",
            "count",
            "stress",
            "standing",
            "die",
        ]
        .into_iter()
        .find(|name| table.contains_key(*name))
        .ok_or_else(|| self.error(entry, "unknown effect"))?;
        let at = |key: &str| format!("{entry}.{key}");
        let text = |key: &str| -> Result<String, DataError> {
            Ok(self
                .source
                .text(required(&self.source, table, entry, key)?, &at(key))?
                .to_owned())
        };
        Ok(match first {
            "raise_grade" | "lower_grade" | "grant" | "remove" => {
                only_keys(&self.source, table, entry, &[first])?;
                let key = text(first)?;
                self.graded_kind(&key, &at(first), first)?;
                match first {
                    "raise_grade" => Effect::RaiseGrade(key),
                    "lower_grade" => Effect::LowerGrade(key),
                    "grant" => Effect::Grant(key),
                    _ => Effect::Remove(key),
                }
            }
            "count" => {
                only_keys(&self.source, table, entry, &["count", "add"])?;
                let counter = text("count")?;
                if !self.counters.contains(&counter) {
                    return Err(self.error(
                        at("count"),
                        format!("`{counter}` is not a counter of `[deeds]`"),
                    ));
                }
                let add = positive_u64(
                    &self.source,
                    required(&self.source, table, entry, "add")?,
                    &at("add"),
                )?;
                if add == 0 {
                    return Err(self.error(at("add"), "a count adds at least 1"));
                }
                Effect::Count { counter, add }
            }
            "stress" => {
                only_keys(&self.source, table, entry, &["stress"])?;
                Effect::Stress(self.source.milli(&table["stress"], &at("stress"))?)
            }
            "standing" => {
                only_keys(&self.source, table, entry, &["standing", "add"])?;
                let which = match text("standing")?.as_str() {
                    "popularity" => StandingKind::Popularity,
                    "fame" => StandingKind::Fame,
                    "honour" => StandingKind::Honour,
                    _ => {
                        return Err(
                            self.error(at("standing"), "a standing is popularity, fame or honour")
                        );
                    }
                };
                let add = self
                    .source
                    .milli(required(&self.source, table, entry, "add")?, &at("add"))?;
                Effect::Standing { which, add }
            }
            "die" => {
                only_keys(&self.source, table, entry, &["die"])?;
                Effect::Die(text("die")?)
            }
            _ => return Err(self.error(entry, "unknown effect")),
        })
    }

    fn placeholders(&self, event: &Event, entry: &str) -> Result<(), DataError> {
        // Effects after a `die` never run, so only the ones before it can set a field.
        let reachable = match event
            .effects
            .iter()
            .position(|effect| matches!(effect, Effect::Die(_)))
        {
            Some(death) => &event.effects[..death],
            None => &event.effects[..],
        };
        let sets_trait = reachable.iter().any(|e| {
            matches!(
                e,
                Effect::RaiseGrade(_)
                    | Effect::LowerGrade(_)
                    | Effect::Grant(_)
                    | Effect::Remove(_)
            )
        });
        let sets_count = reachable.iter().any(|e| matches!(e, Effect::Count { .. }));
        let mut rest = event.text.as_str();
        while let Some(open) = rest.find(['{', '}']) {
            if rest.as_bytes()[open] == b'}' {
                return Err(self.error(
                    format!("{entry}.text"),
                    "a closing brace without an opening one",
                ));
            }
            let Some(close) = rest[open..].find('}') else {
                return Err(self.error(format!("{entry}.text"), "an unclosed placeholder"));
            };
            let name = &rest[open + 1..open + close];
            let settable = match name {
                "name" => true,
                "trait" | "grade" => sets_trait,
                "count" => sets_count,
                _ => {
                    return Err(self.error(
                        format!("{entry}.text"),
                        format!("unknown placeholder `{{{name}}}`"),
                    ));
                }
            };
            if !settable {
                return Err(self.error(
                    format!("{entry}.text"),
                    format!("`{{{name}}}` is a field no effect of this event can set"),
                ));
            }
            rest = &rest[open + close + 1..];
        }
        Ok(())
    }

    pub(super) fn event(&self, node: &Node, index: usize) -> Result<Event, DataError> {
        let table = self.source.table(node, &format!("event[{index}]"))?;
        let id = self
            .source
            .text(
                required(&self.source, table, &format!("event[{index}]"), "id")?,
                "event.id",
            )?
            .to_owned();
        let entry = format!("event.{id}");
        only_keys(
            &self.source,
            table,
            &entry,
            &[
                "id", "trigger", "when", "chance", "factors", "effects", "text",
            ],
        )?;
        let trigger = match self.source.text(
            required(&self.source, table, &entry, "trigger")?,
            &format!("{entry}.trigger"),
        )? {
            "yearly" => Trigger::Yearly,
            other => match other.strip_prefix("happening:") {
                Some(name) if !name.is_empty() => Trigger::Happening(name.to_owned()),
                _ => {
                    return Err(self.error(
                        format!("{entry}.trigger"),
                        "a trigger is `yearly` or `happening:<name>`",
                    ));
                }
            },
        };
        let when = match table.get("when") {
            Some(node) => self.conditions(node, &format!("{entry}.when"), Vocabulary::Event)?,
            None => Conditions::default(),
        };
        let chance_ppb = self.source.ppb(
            required(&self.source, table, &entry, "chance")?,
            &format!("{entry}.chance"),
        )?;
        let mut factors = Vec::new();
        if let Some(node) = table.get("factors") {
            let at = format!("{entry}.factors");
            for (position, item) in array(&self.source, node, &at)?.iter().enumerate() {
                factors.push(self.factor(item, &format!("{at}[{position}]"))?);
            }
        }
        let mut effects = Vec::new();
        let at = format!("{entry}.effects");
        for (position, item) in array(
            &self.source,
            required(&self.source, table, &entry, "effects")?,
            &at,
        )?
        .iter()
        .enumerate()
        {
            effects.push(self.effect(item, &format!("{at}[{position}]"))?);
        }
        let text = self
            .source
            .text(
                required(&self.source, table, &entry, "text")?,
                &format!("{entry}.text"),
            )?
            .to_owned();
        let event = Event {
            id,
            trigger,
            when,
            chance_ppb,
            factors,
            effects,
            text,
        };
        for item in &event.factors {
            if let Factor::Grade { key, .. } = item {
                self.key(key, &format!("{entry}.factors"))?;
            }
        }
        self.placeholders(&event, &entry)?;
        Ok(event)
    }
}
