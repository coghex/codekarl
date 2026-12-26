//! Lifecycle data loading and validation.

use super::{
    ADULT_AGE, Ages, BTreeMap, ConceptionRules, DataError, DeathRules, DeathTables, Files,
    KIN_KINDS, LifeCycle, LiveDeathRules, MODES, MOST_CERTAIN_AT, MOST_YEARS, MarriageAccept,
    MarriageKinship, MarriagePool, MarriageRules, MarriageScore, MarriageWish, NAMESAKE_KINDS,
    NamePool, Namesakes, Node, NutritionRules, PPB, Path, Patronym, Registry, RelationRules,
    Source, Table, UpbringingRules, death_powers, events, fs,
};

fn table_keys(
    source: &Source<'_>,
    table: &Table,
    section: &str,
    allowed: &[&str],
) -> Result<(), DataError> {
    for key in table.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(source.error(format!("{section}.{key}"), "unknown key"));
        }
    }
    for key in allowed {
        if !table.contains_key(*key) {
            return Err(source.error(format!("{section}.{key}"), "missing value"));
        }
    }
    Ok(())
}

fn whole(source: &Source<'_>, node: &Node, entry: &str) -> Result<u32, DataError> {
    u32::try_from(source.integer(node, entry)?).map_err(|_| {
        source.error(
            entry,
            "expected a whole number, not negative and below 2^32",
        )
    })
}

fn positive(source: &Source<'_>, node: &Node, entry: &str) -> Result<u32, DataError> {
    match whole(source, node, entry)? {
        0 => Err(source.error(entry, "the value must be a positive whole number")),
        value => Ok(value),
    }
}

/// A non-negative factor in ppb, not limited to 1 (at most 1000).
fn factor(source: &Source<'_>, node: &Node, entry: &str) -> Result<u64, DataError> {
    let value = source.scaled(node, entry, 9)?;
    u64::try_from(value)
        .ok()
        .filter(|value| *value <= 1000 * u64::from(PPB))
        .ok_or_else(|| source.error(entry, "a factor lies in 0..1000"))
}

/// A signed per-point value in millionths.
fn per_point(source: &Source<'_>, node: &Node, entry: &str) -> Result<i64, DataError> {
    let value = source.scaled(node, entry, 6)?;
    i64::try_from(value)
        .ok()
        .filter(|value| value.unsigned_abs() <= 1_000_000)
        .ok_or_else(|| source.error(entry, "a per-point value lies in -1..1"))
}

fn array<'t>(source: &Source<'_>, node: &'t Node, entry: &str) -> Result<&'t [Node], DataError> {
    match node {
        Node::Array(items) => Ok(items),
        _ => Err(source.error(entry, "expected an array")),
    }
}

fn ages(source: &Source<'_>, node: &Node, entry: &str) -> Result<Ages, DataError> {
    let table = source.table(node, entry)?;
    table_keys(source, table, entry, &["m", "f"])?;
    Ok(Ages {
        m: positive(source, &table["m"], &format!("{entry}.m"))?,
        f: positive(source, &table["f"], &format!("{entry}.f"))?,
    })
}

/// An age curve: `(age, factor)` points with strictly increasing ages and non-negative factors.
fn curve(source: &Source<'_>, node: &Node, entry: &str) -> Result<Vec<(u32, u64)>, DataError> {
    let mut points: Vec<(u32, u64)> = Vec::new();
    for item in array(source, node, entry)? {
        let [age, value] = array(source, item, entry)? else {
            return Err(source.error(entry, "a point is `[age, factor]`"));
        };
        let age = whole(source, age, entry)?;
        let negative = source.scaled(value, entry, 9)? < 0;
        if negative {
            return Err(source.error(entry, "a factor must not be negative"));
        }
        if points.last().is_some_and(|(last, _)| *last >= age) {
            return Err(source.error(entry, "the ages must be strictly increasing"));
        }
        points.push((age, factor(source, value, entry)?));
    }
    if points.is_empty() {
        return Err(source.error(entry, "a curve needs at least one point"));
    }
    Ok(points)
}

/// A table of keys each in `known`, giving `T` for every key of `known` (a complete table).
fn complete<T>(
    source: &Source<'_>,
    node: &Node,
    entry: &str,
    known: &[&str],
    mut parse: impl FnMut(&Node, &str) -> Result<T, DataError>,
) -> Result<BTreeMap<String, T>, DataError> {
    let table = source.table(node, entry)?;
    let mut out = BTreeMap::new();
    for (key, value) in table {
        if !known.contains(&key.as_str()) {
            return Err(source.error(format!("{entry}.{key}"), "unknown key"));
        }
        out.insert(key.clone(), parse(value, &format!("{entry}.{key}"))?);
    }
    for key in known {
        if !out.contains_key(*key) {
            return Err(source.error(format!("{entry}.{key}"), "missing value"));
        }
    }
    Ok(out)
}

fn parse_death(source: &Source<'_>, table: &Table) -> Result<LiveDeathRules, DataError> {
    table_keys(
        source,
        table,
        "death",
        &[
            "live_age_from",
            "live_age",
            "live_age_doubling",
            "live_death_age",
        ],
    )?;
    let from = whole(source, &table["live_age_from"], "death.live_age_from")?;
    let age_ppb = source.ppb(&table["live_age"], "death.live_age")?;
    let doubling = positive(
        source,
        &table["live_age_doubling"],
        "death.live_age_doubling",
    )?;
    let certain = positive(source, &table["live_death_age"], "death.live_death_age")?;
    if from >= certain {
        return Err(source.error("death.live_age_from", "must be below live_certain_at"));
    }
    if certain > MOST_CERTAIN_AT {
        return Err(source.error(
            "death.live_death_age",
            format!("must be at most {MOST_CERTAIN_AT}"),
        ));
    }
    if doubling > MOST_YEARS {
        return Err(source.error(
            "death.live_age_doubling",
            format!("must be at most {MOST_YEARS}"),
        ));
    }
    Ok(LiveDeathRules {
        live_age_from: from,
        live_age_ppb: age_ppb,
        live_age_doubling: doubling,
        live_certain_at: certain,
        live_exponent: death_powers(doubling, certain - from),
    })
}

fn parse_generation_death(source: &Source<'_>, table: &Table) -> Result<DeathRules, DataError> {
    table_keys(
        source,
        table,
        "generation_death",
        &[
            "infant",
            "infant_years",
            "base",
            "old",
            "old_from",
            "old_doubling",
            "certain_at",
            "longevity_per_point",
            "constitution_per_point",
            "use_pop_curves",
            "weight_low",
            "weight_factor",
            "weight_step",
            "childbirth",
        ],
    )?;
    let at = |key: &str| format!("generation_death.{key}");
    let milli = |key: &str| source.milli_non_negative(&table[key], &at(key));
    let death = DeathRules {
        infant_ppb: source.ppb(&table["infant"], "generation_death.infant")?,
        infant_years: positive(
            source,
            &table["infant_years"],
            "generation_death.infant_years",
        )?,
        base_ppb: source.ppb(&table["base"], "generation_death.base")?,
        old_ppb: source.ppb(&table["old"], "generation_death.old")?,
        old_from: whole(source, &table["old_from"], "generation_death.old_from")?,
        old_doubling: positive(
            source,
            &table["old_doubling"],
            "generation_death.old_doubling",
        )?,
        certain_at: positive(source, &table["certain_at"], "generation_death.certain_at")?,
        longevity_per_point: per_point(
            source,
            &table["longevity_per_point"],
            "generation_death.longevity_per_point",
        )?,
        constitution_per_point: per_point(
            source,
            &table["constitution_per_point"],
            "generation_death.constitution_per_point",
        )?,
        use_pop_curves: source
            .boolean(&table["use_pop_curves"], "generation_death.use_pop_curves")?,
        weight_low: milli("weight_low")?,
        weight_factor: milli("weight_factor")?,
        weight_step: milli("weight_step")?,
        childbirth_ppb: source.ppb(&table["childbirth"], "generation_death.childbirth")?,
        tables: DeathTables::default(),
    };
    if death.old_from >= death.certain_at {
        return Err(source.error("generation_death.old_from", "must be below certain_at"));
    }
    for (key, value, most) in [
        ("certain_at", death.certain_at, MOST_CERTAIN_AT),
        ("infant_years", death.infant_years, MOST_YEARS),
        ("old_doubling", death.old_doubling, MOST_YEARS),
    ] {
        if value > most {
            return Err(source.error(at(key), format!("must be at most {most}")));
        }
    }
    if death.weight_low > 1000 {
        return Err(source.error("generation_death.weight_low", "must be at most 1"));
    }
    let tables =
        DeathTables::build(&death).map_err(|problem| source.error("generation_death", problem))?;
    Ok(DeathRules { tables, ..death })
}

fn parse_relations(
    source: &Source<'_>,
    table: &Table,
    registry: &Registry<'_>,
) -> Result<RelationRules, DataError> {
    table_keys(
        source,
        table,
        "relations",
        &[
            "mode_factor",
            "wanted_children",
            "avoid_age",
            "avoid_necessities",
            "personality_shift_at",
            "lover_trying",
        ],
    )?;
    let factors = complete(
        source,
        &table["mode_factor"],
        "relations.mode_factor",
        &MODES,
        |node, entry| factor(source, node, entry),
    )?;
    let wanted = complete(
        source,
        &table["wanted_children"],
        "relations.wanted_children",
        registry.pop_types,
        |node, entry| whole(source, node, entry),
    )?;
    Ok(RelationRules {
        mode_factor: [factors["trying"], factors["neutral"], factors["avoidance"]],
        wanted_children: wanted,
        avoid_age: positive(source, &table["avoid_age"], "relations.avoid_age")?,
        avoid_necessities: u32::try_from(
            source.integer(&table["avoid_necessities"], "relations.avoid_necessities")?,
        )
        .ok()
        .filter(|value| *value <= 1000)
        .ok_or_else(|| source.error("relations.avoid_necessities", "must lie in 0..1000"))?,
        shift_at: source.milli_non_negative(
            &table["personality_shift_at"],
            "relations.personality_shift_at",
        )?,
        lover_trying_ppb: source.ppb(&table["lover_trying"], "relations.lover_trying")?,
    })
}

fn parse_conception(source: &Source<'_>, table: &Table) -> Result<ConceptionRules, DataError> {
    table_keys(
        source,
        table,
        "conception",
        &[
            "monthly",
            "women",
            "men",
            "nursing_months",
            "church_abstinence",
            "twins",
            "triplets",
            "twin_bearer",
        ],
    )?;
    let multiplier = source.multiplier(&table["twin_bearer"], "conception.twin_bearer")?;
    Ok(ConceptionRules {
        monthly_ppb: source.ppb(&table["monthly"], "conception.monthly")?,
        women: curve(source, &table["women"], "conception.women")?,
        men: curve(source, &table["men"], "conception.men")?,
        nursing_months: whole(
            source,
            &table["nursing_months"],
            "conception.nursing_months",
        )?,
        church_abstinence_ppb: factor(
            source,
            &table["church_abstinence"],
            "conception.church_abstinence",
        )?,
        twins_ppb: source.ppb(&table["twins"], "conception.twins")?,
        triplets_ppb: source.ppb(&table["triplets"], "conception.triplets")?,
        twin_bearer_milli: multiplier,
    })
}

/// A signed weight in millionths, at most 1000 in size.
fn weight(source: &Source<'_>, node: &Node, entry: &str) -> Result<i64, DataError> {
    let value = source.scaled(node, entry, 6)?;
    i64::try_from(value)
        .ok()
        .filter(|value| value.unsigned_abs() <= 1_000_000_000)
        .ok_or_else(|| source.error(entry, "a weight lies in -1000..1000"))
}

/// An age curve whose every value is a probability.
fn probability_curve(
    source: &Source<'_>,
    node: &Node,
    entry: &str,
) -> Result<Vec<(u32, u64)>, DataError> {
    let points = curve(source, node, entry)?;
    if points.iter().any(|(_, chance)| *chance > u64::from(PPB)) {
        return Err(source.error(entry, "a probability must lie in 0..1"));
    }
    Ok(points)
}

/// A whole number of kilometres as metres.
fn kilometres(source: &Source<'_>, node: &Node, entry: &str) -> Result<u64, DataError> {
    u64::from(positive(source, node, entry)?)
        .checked_mul(1000)
        .ok_or_else(|| source.error(entry, "the distance is too large"))
}

fn parse_marriage(
    source: &Source<'_>,
    table: &Table,
    registry: &Registry<'_>,
    marriageable: &BTreeMap<String, Ages>,
) -> Result<MarriageRules, DataError> {
    for key in table.keys() {
        if !["wish", "pool", "score", "kinship", "accept"].contains(&key.as_str()) {
            return Err(source.error(format!("marriage.{key}"), "unknown section"));
        }
    }
    let section = |name: &str| {
        let entry = format!("marriage.{name}");
        table
            .get(name)
            .ok_or_else(|| source.error(entry.clone(), "missing section"))
            .and_then(|node| source.table(node, &entry))
    };
    Ok(MarriageRules {
        wish: parse_wish(source, section("wish")?, registry)?,
        pool: parse_pool_rules(source, section("pool")?)?,
        score: parse_score(source, section("score")?, registry)?,
        kinship: parse_kinship(source, section("kinship")?, registry, marriageable)?,
        accept: parse_accept(source, section("accept")?)?,
    })
}

/// `[marriage.wish]`.
fn parse_wish(
    source: &Source<'_>,
    table: &Table,
    registry: &Registry<'_>,
) -> Result<MarriageWish, DataError> {
    table_keys(
        source,
        table,
        "marriage.wish",
        &[
            "women",
            "men",
            "lust_per_point",
            "gregarious_per_point",
            "pop_type",
        ],
    )?;
    let mut pop_type = BTreeMap::new();
    for (kind, node) in source.table(&table["pop_type"], "marriage.wish.pop_type")? {
        let entry = format!("marriage.wish.pop_type.{kind}");
        if !registry.pop_types.contains(&kind.as_str()) {
            return Err(source.error(entry, "not a population type"));
        }
        pop_type.insert(kind.clone(), factor(source, node, &entry)?);
    }
    Ok(MarriageWish {
        women: probability_curve(source, &table["women"], "marriage.wish.women")?,
        men: probability_curve(source, &table["men"], "marriage.wish.men")?,
        lust_per_point: per_point(
            source,
            &table["lust_per_point"],
            "marriage.wish.lust_per_point",
        )?,
        gregarious_per_point: per_point(
            source,
            &table["gregarious_per_point"],
            "marriage.wish.gregarious_per_point",
        )?,
        pop_type,
    })
}

/// `[marriage.pool]`.
fn parse_pool_rules(source: &Source<'_>, table: &Table) -> Result<MarriagePool, DataError> {
    table_keys(
        source,
        table,
        "marriage.pool",
        &["near_km", "far_km", "min_candidates"],
    )?;
    let pool = MarriagePool {
        near_m: kilometres(source, &table["near_km"], "marriage.pool.near_km")?,
        far_m: kilometres(source, &table["far_km"], "marriage.pool.far_km")?,
        min_candidates: whole(
            source,
            &table["min_candidates"],
            "marriage.pool.min_candidates",
        )?,
    };
    if pool.near_m > pool.far_m {
        return Err(source.error("marriage.pool.near_km", "must not exceed far_km"));
    }
    Ok(pool)
}

/// `[marriage.score]`.
fn parse_score(
    source: &Source<'_>,
    table: &Table,
    registry: &Registry<'_>,
) -> Result<MarriageScore, DataError> {
    table_keys(
        source,
        table,
        "marriage.score",
        &[
            "rank",
            "rank_gap",
            "age_gap_free",
            "age_gap",
            "opinion",
            "fame",
            "child_age_penalty",
        ],
    )?;
    let rank = complete(
        source,
        &table["rank"],
        "marriage.score.rank",
        registry.pop_types,
        |node, entry| {
            i64::try_from(source.integer(node, entry)?)
                .map_err(|_| source.error(entry, "the rank is too large"))
        },
    )?;
    Ok(MarriageScore {
        rank,
        rank_gap: source.milli(&table["rank_gap"], "marriage.score.rank_gap")?,
        age_gap_free: whole(
            source,
            &table["age_gap_free"],
            "marriage.score.age_gap_free",
        )?,
        age_gap: source.milli(&table["age_gap"], "marriage.score.age_gap")?,
        opinion: weight(source, &table["opinion"], "marriage.score.opinion")?,
        fame: weight(source, &table["fame"], "marriage.score.fame")?,
        child_age_penalty: source.milli(
            &table["child_age_penalty"],
            "marriage.score.child_age_penalty",
        )?,
    })
}

/// `[marriage.kinship]`: all of [`KIN_KINDS`] for a religion, and every religion of `[marriageable]`; any of them for a culture group.
fn parse_kinship(
    source: &Source<'_>,
    table: &Table,
    registry: &Registry<'_>,
    marriageable: &BTreeMap<String, Ages>,
) -> Result<MarriageKinship, DataError> {
    const RELIGIONS: &str = "marriage.kinship.by_religion";
    const GROUPS: &str = "marriage.kinship.by_culture_group";
    table_keys(
        source,
        table,
        "marriage.kinship",
        &["by_religion", "by_culture_group"],
    )?;
    let points = |node: &Node, entry: &str| match source.milli(node, entry)? {
        value if value > 0 => Err(source.error(entry, "the points must not be positive")),
        value => Ok(value),
    };
    let mut kinship = MarriageKinship::default();
    for (religion, node) in source.table(&table["by_religion"], RELIGIONS)? {
        let entry = format!("{RELIGIONS}.{religion}");
        if !registry.religions.contains(religion) {
            return Err(source.error(entry, "not a religion of the rules"));
        }
        let numbers = complete(source, node, &entry, &KIN_KINDS, points)?;
        kinship.by_religion.insert(religion.clone(), numbers);
    }
    for religion in marriageable.keys() {
        if !kinship.by_religion.contains_key(religion) {
            return Err(source.error(format!("{RELIGIONS}.{religion}"), "missing value"));
        }
    }
    for (group, node) in source.table(&table["by_culture_group"], GROUPS)? {
        let entry = format!("{GROUPS}.{group}");
        if !registry.peoples.subgroups.contains(group) {
            return Err(source.error(entry, "not a culture subgroup of the registry"));
        }
        let mut custom = BTreeMap::new();
        for (kind, node) in source.table(node, &entry)? {
            let entry = format!("{entry}.{kind}");
            if !KIN_KINDS.contains(&kind.as_str()) {
                return Err(source.error(entry, "unknown key"));
            }
            custom.insert(kind.clone(), points(node, &entry)?);
        }
        kinship.by_group.insert(group.clone(), custom);
    }
    Ok(kinship)
}

/// `[marriage.accept]`.
fn parse_accept(source: &Source<'_>, table: &Table) -> Result<MarriageAccept, DataError> {
    table_keys(source, table, "marriage.accept", &["base", "per_score"])?;
    let per_score = source.scaled(&table["per_score"], "marriage.accept.per_score", 9)?;
    Ok(MarriageAccept {
        base_ppb: source.ppb(&table["base"], "marriage.accept.base")?,
        per_score_ppb: i64::try_from(per_score)
            .ok()
            .filter(|value| value.unsigned_abs() <= u64::from(PPB))
            .ok_or_else(|| {
                source.error(
                    "marriage.accept.per_score",
                    "a change per point lies in -1..1",
                )
            })?,
    })
}

/// `[upbringing]` (CK-367): `to_age` in 1..=18, `pull` in 0..1, and a spread of each noise that is not negative.
fn parse_upbringing(source: &Source<'_>, table: &Table) -> Result<UpbringingRules, DataError> {
    table_keys(source, table, "upbringing", &["to_age", "pull", "noise"])?;
    let to_age = whole(source, &table["to_age"], "upbringing.to_age")?;
    if !(1..=ADULT_AGE).contains(&to_age) {
        return Err(source.error("upbringing.to_age", "must lie in 1..18"));
    }
    let pull = source.scaled(&table["pull"], "upbringing.pull", 9)?;
    let pull_ppb = u32::try_from(pull)
        .ok()
        .filter(|value| *value <= PPB)
        .ok_or_else(|| source.error("upbringing.pull", "the pull must lie in 0..1"))?;
    let noise = source.table(&table["noise"], "upbringing.noise")?;
    table_keys(
        source,
        noise,
        "upbringing.noise",
        &["vice_virtue", "manner"],
    )?;
    Ok(UpbringingRules {
        to_age,
        pull_ppb,
        noise_vice_virtue: source
            .milli_non_negative(&noise["vice_virtue"], "upbringing.noise.vice_virtue")?,
        noise_manner: source.milli_non_negative(&noise["manner"], "upbringing.noise.manner")?,
    })
}

/// A non-negative weight share in millionths: any value the representation holds (the target's arithmetic is checked where it is used).
fn share(source: &Source<'_>, node: &Node, entry: &str) -> Result<i64, DataError> {
    let value = source.scaled(node, entry, 6)?;
    if value < 0 {
        return Err(source.error(entry, "the value must not be negative"));
    }
    i64::try_from(value).map_err(|_| source.error(entry, "the value is too large"))
}

/// `[nutrition]`: childhood height and the gluttony intake adjustment.
fn parse_nutrition(source: &Source<'_>, table: &Table) -> Result<NutritionRules, DataError> {
    const KEYS: [&str; 6] = [
        "height_per_food_point",
        "height_per_protein_point",
        "height_protein_reference",
        "height_range",
        "height_reference",
        "weight_gluttony",
    ];
    for key in table.keys() {
        if !KEYS.contains(&key.as_str()) {
            return Err(source.error(format!("nutrition.{key}"), "unknown key"));
        }
    }
    for key in &KEYS {
        if !table.contains_key(*key) {
            return Err(source.error(format!("nutrition.{key}"), "missing value"));
        }
    }
    let range = array(source, &table["height_range"], "nutrition.height_range")?;
    let [low, high] = range else {
        return Err(source.error("nutrition.height_range", "the range is `[low, high]`"));
    };
    let (low, high) = (
        source.milli(low, "nutrition.height_range")?,
        source.milli(high, "nutrition.height_range")?,
    );
    if low > 0 || high < 0 || low >= high {
        return Err(source.error(
            "nutrition.height_range",
            "the range must satisfy low <= 0 <= high and low < high",
        ));
    }
    Ok(NutritionRules {
        height_per_food_milli: source.milli_non_negative(
            &table["height_per_food_point"],
            "nutrition.height_per_food_point",
        )?,
        height_low: low,
        height_high: high,
        height_reference_milli: source
            .milli_non_negative(&table["height_reference"], "nutrition.height_reference")?,
        height_per_protein_milli: source.milli_non_negative(
            &table["height_per_protein_point"],
            "nutrition.height_per_protein_point",
        )?,
        height_protein_reference_milli: source.milli_non_negative(
            &table["height_protein_reference"],
            "nutrition.height_protein_reference",
        )?,
        weight_gluttony: share(
            source,
            &table["weight_gluttony"],
            "nutrition.weight_gluttony",
        )?,
    })
}

fn text_list(source: &Source<'_>, node: &Node, entry: &str) -> Result<Vec<String>, DataError> {
    array(source, node, entry)?
        .iter()
        .map(|item| source.text(item, entry).map(str::to_owned))
        .collect()
}

fn parse_pool(source: &Source<'_>, node: &Node, key: &str) -> Result<NamePool, DataError> {
    let entry = format!("pool.{key}");
    let table = source.table(node, &entry)?;
    for name in table.keys() {
        if !["patronym", "men", "women"].contains(&name.as_str()) {
            return Err(source.error(format!("{entry}.{name}"), "unknown key"));
        }
    }
    let field = |name: &str| {
        table
            .get(name)
            .ok_or_else(|| source.error(format!("{entry}.{name}"), "missing value"))
    };
    let patronym_entry = format!("{entry}.patronym");
    let words = source.table(field("patronym")?, &patronym_entry)?;
    let patronym = if words.is_empty() {
        None
    } else {
        table_keys(source, words, &patronym_entry, &["m", "f"])?;
        Some(Patronym {
            m: source.text(&words["m"], &patronym_entry)?.to_owned(),
            f: source.text(&words["f"], &patronym_entry)?.to_owned(),
        })
    };
    let men_entry = format!("{entry}.men");
    let mut men = Vec::new();
    for item in array(source, field("men")?, &men_entry)? {
        let [name, genitive] = array(source, item, &men_entry)? else {
            return Err(source.error(&men_entry, "a man's name is `[name, genitive]`"));
        };
        let (name, genitive) = (
            source.text(name, &men_entry)?,
            source.text(genitive, &men_entry)?,
        );
        if name.is_empty() {
            return Err(source.error(&men_entry, "a name must not be empty"));
        }
        if patronym.is_some() && genitive.is_empty() {
            return Err(source.error(
                &men_entry,
                format!("`{name}` has no genitive, and the pool has a patronym"),
            ));
        }
        men.push((name.to_owned(), genitive.to_owned()));
    }
    let women_entry = format!("{entry}.women");
    let women = text_list(source, field("women")?, &women_entry)?;
    if women.iter().any(String::is_empty) {
        return Err(source.error(&women_entry, "a name must not be empty"));
    }
    if men.is_empty() {
        return Err(source.error(men_entry, "a pool needs men's names"));
    }
    if women.is_empty() {
        return Err(source.error(women_entry, "a pool needs women's names"));
    }
    Ok(NamePool {
        patronym,
        men,
        women,
    })
}

/// `[namesakes]`: `order = [[kind, chance], ...]`, each kind one of [`NAMESAKE_KINDS`] at most once and each chance in 0..1.
fn parse_namesakes(source: &Source<'_>, node: &Node) -> Result<Namesakes, DataError> {
    let table = source.table(node, "namesakes")?;
    for key in table.keys() {
        if key != "order" {
            return Err(source.error(format!("namesakes.{key}"), "unknown key"));
        }
    }
    let entry = "namesakes.order";
    let list = table
        .get("order")
        .ok_or_else(|| source.error(entry, "missing value"))?;
    let mut order: Vec<(String, u32)> = Vec::new();
    for item in array(source, list, entry)? {
        let [kind, chance] = array(source, item, entry)? else {
            return Err(source.error(entry, "an entry is `[kind, chance]`"));
        };
        let kind = source.text(kind, entry)?;
        if !NAMESAKE_KINDS.contains(&kind) {
            return Err(source.error(entry, format!("`{kind}` is not a kind of namesake")));
        }
        if order.iter().any(|(seen, _)| seen == kind) {
            return Err(source.error(entry, format!("`{kind}` is listed twice")));
        }
        order.push((kind.to_owned(), source.ppb(chance, entry)?));
    }
    Ok(Namesakes { order })
}

impl LifeCycle {
    /// Load `life-cycle.toml`, `names.toml`, `epithets.toml`, `connections.toml` and `generator.toml` from `directory` and validate them against the registry.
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
        let (life_file, life) = read("life-cycle.toml")?;
        let (names_file, names) = read("names.toml")?;
        let (epithets_file, epithets) = read("epithets.toml")?;
        let (connections_file, connections) = read("connections.toml")?;
        let (generator_file, generator) = read("generator.toml")?;
        Self::parse(
            &Files {
                life: (&life_file, &life),
                names: (&names_file, &names),
                epithets: (&epithets_file, &epithets),
                connections: (&connections_file, &connections),
                generator: (&generator_file, &generator),
            },
            registry,
        )
    }

    /// Parse and validate the five files' text; the file names appear in errors.
    ///
    /// # Errors
    /// Returns a source-qualified error for the first invalid entry.
    pub fn parse(files: &Files<'_>, registry: &Registry<'_>) -> Result<Self, DataError> {
        let (life_file, life) = files.life;
        let (names_file, names) = files.names;
        let (epithets_file, epithets) = files.epithets;
        let (connections_file, connections) = files.connections;
        let (generator_file, generator) = files.generator;
        let source = Source { file: life_file };
        let root = source.document(life)?;
        for key in root.keys() {
            if ![
                "death",
                "generation_death",
                "majority",
                "marriageable",
                "relations",
                "conception",
                "marriage",
                "upbringing",
                "nutrition",
            ]
            .contains(&key.as_str())
            {
                return Err(source.error(key.clone(), "unknown section"));
            }
        }
        let section = |name: &str| {
            root.get(name)
                .ok_or_else(|| source.error(name, "missing section"))
                .and_then(|node| source.table(node, name))
        };
        let mut rules = Self {
            death: parse_death(&source, section("death")?)?,
            generation_death: parse_generation_death(&source, section("generation_death")?)?,
            ..Self::default()
        };
        rules.parse_majority(&source, section("majority")?, registry)?;
        rules.marriageable = complete_known(
            &source,
            section("marriageable")?,
            "marriageable",
            registry.religions.iter().map(String::as_str),
        )?;
        rules.relations = parse_relations(&source, section("relations")?, registry)?;
        rules.conception = parse_conception(&source, section("conception")?)?;
        rules.marriage =
            parse_marriage(&source, section("marriage")?, registry, &rules.marriageable)?;
        rules.upbringing = parse_upbringing(&source, section("upbringing")?)?;
        rules.nutrition = parse_nutrition(&source, section("nutrition")?)?;
        rules.parse_names(names_file, names, registry)?;
        rules.epithets = registry.events.parse_epithets(
            epithets_file,
            epithets,
            &events::Registry {
                peoples: registry.peoples,
                genetics: registry.genetics,
                pop_types: registry.pop_types,
            },
            registry.religions,
        )?;
        rules.connections = registry.events.parse_connections(
            connections_file,
            connections,
            &events::Registry {
                peoples: registry.peoples,
                genetics: registry.genetics,
                pop_types: registry.pop_types,
            },
        )?;
        rules.generator = registry.events.parse_generator(
            generator_file,
            generator,
            &events::Registry {
                peoples: registry.peoples,
                genetics: registry.genetics,
                pop_types: registry.pop_types,
            },
        )?;
        Ok(rules)
    }

    fn parse_majority(
        &mut self,
        source: &Source<'_>,
        table: &Table,
        registry: &Registry<'_>,
    ) -> Result<(), DataError> {
        for key in table.keys() {
            if key != "default" && key != "by_culture_group" {
                return Err(source.error(format!("majority.{key}"), "unknown key"));
            }
        }
        let missing = |key: &str| source.error(format!("majority.{key}"), "missing value");
        self.majority.default = ages(
            source,
            table.get("default").ok_or_else(|| missing("default"))?,
            "majority.default",
        )?;
        let groups = source.table(
            table
                .get("by_culture_group")
                .ok_or_else(|| missing("by_culture_group"))?,
            "majority.by_culture_group",
        )?;
        for (group, node) in groups {
            let entry = format!("majority.by_culture_group.{group}");
            if !registry.peoples.subgroups.contains(group) {
                return Err(source.error(entry, "not a culture subgroup of the registry"));
            }
            self.majority
                .by_group
                .insert(group.clone(), ages(source, node, &entry)?);
        }
        Ok(())
    }

    fn parse_names(
        &mut self,
        file: &str,
        text: &str,
        registry: &Registry<'_>,
    ) -> Result<(), DataError> {
        let source = Source { file };
        let root = source.document(text)?;
        for key in root.keys() {
            if !["pool", "culture_pool", "namesakes"].contains(&key.as_str()) {
                return Err(source.error(key.clone(), "unknown section"));
            }
        }
        let pools = source.table(
            root.get("pool")
                .ok_or_else(|| source.error("pool", "missing section"))?,
            "pool",
        )?;
        for (key, node) in pools {
            self.pools
                .insert(key.clone(), parse_pool(&source, node, key)?);
        }
        let assignments = source.table(
            root.get("culture_pool")
                .ok_or_else(|| source.error("culture_pool", "missing section"))?,
            "culture_pool",
        )?;
        for (culture, node) in assignments {
            let entry = format!("culture_pool.{culture}");
            if !registry.peoples.cultures.iter().any(|c| c.id == *culture) {
                return Err(source.error(entry, "not a culture of the registry"));
            }
            let pool = source.text(node, &entry)?;
            if !self.pools.contains_key(pool) {
                return Err(source.error(entry, format!("`{pool}` is not a pool")));
            }
            self.culture_pool.insert(culture.clone(), pool.to_owned());
        }
        for culture in &registry.peoples.cultures {
            if !self.culture_pool.contains_key(&culture.id) {
                return Err(source.error(
                    format!("culture_pool.{}", culture.id),
                    "the culture has no name pool",
                ));
            }
        }
        self.namesakes = parse_namesakes(
            &source,
            root.get("namesakes")
                .ok_or_else(|| source.error("namesakes", "missing section"))?,
        )?;
        Ok(())
    }

    /// The pool key of a culture, when it has one.
    #[must_use]
    pub fn pool_key(&self, culture: &str) -> Option<&str> {
        self.culture_pool.get(culture).map(String::as_str)
    }
}

/// The `[marriageable]` table: ages for religions, each a known religion (a religion may be left out).
fn complete_known<'a>(
    source: &Source<'_>,
    table: &Table,
    section: &str,
    known: impl Iterator<Item = &'a str>,
) -> Result<BTreeMap<String, Ages>, DataError> {
    let known: Vec<&str> = known.collect();
    let mut out = BTreeMap::new();
    for (key, node) in table {
        let entry = format!("{section}.{key}");
        if !known.contains(&key.as_str()) {
            return Err(source.error(entry, "not a religion of the rules"));
        }
        out.insert(key.clone(), ages(source, node, &entry)?);
    }
    Ok(out)
}
