//! Epithets, namesakes, marriage, upbringing and nutrition data.

use super::{
    Files, LifeCycle, Registry, connections_text, edit, epithets_text, generator_text, life_text,
    names_text, parse, parse_all, refused_life, refused_names, shipped_rules,
};

// ---------------------------------------------------------------------------------------------------------------------
// Epithets and namesakes (CK-365, characters slice 5b).

use crate::{EpithetScope, EpithetTrigger, lifecycle::KIN_KINDS};

fn refused_epithets(from: &str, to: &str, entry: &str, problem: &str) {
    let error = parse_all(life_text(), names_text(), &edit(epithets_text(), from, to)).unwrap_err();
    assert!(
        error.entry.contains(entry) && error.problem.contains(problem),
        "expected `{entry}` / `{problem}`, got {error:?}"
    );
    assert_eq!(error.file, "epithets.toml");
}

#[test]
fn the_shipped_epithets_load_in_file_order_ten_of_them_gainable() {
    let epithets = &shipped_rules().lifecycle.epithets;
    assert_eq!(epithets.len(), 30);
    // The file's own order, not the key order: `frossach` is first, `gluindub` the third.
    let keys: Vec<&str> = epithets.iter().map(|e| e.key.as_str()).collect();
    assert_eq!(&keys[..4], ["frossach", "caech", "gluindub", "of_place"]);
    assert_eq!(keys.last(), Some(&"the_monk"));
    let gainable: Vec<&str> = epithets
        .iter()
        .filter(|e| e.trigger != EpithetTrigger::Later)
        .map(|e| e.key.as_str())
        .collect();
    assert_eq!(
        gainable,
        [
            "gluindub",
            "find",
            "becc",
            "the_wise",
            "the_bold",
            "the_blind",
            "the_lame",
            "the_fat",
            "the_old",
            "the_pilgrim"
        ]
    );
    let by = |key: &str| epithets.iter().find(|e| e.key == key).expect(key);
    // The three kinds of scope.
    assert_eq!(by("the_wise").scope, EpithetScope::Universal);
    assert_eq!(
        by("find").scope,
        EpithetScope::Subgroup("gaelic".to_owned())
    );
    assert_eq!(
        by("the_pilgrim").scope,
        EpithetScope::Religion("christianity".to_owned())
    );
    assert_eq!(
        by("the_pilgrim").trigger,
        EpithetTrigger::Happening("pilgrimage".to_owned())
    );
    assert_eq!(
        (by("find").importance, by("find").chance_ppb),
        (20, 200_000_000)
    );
    assert_eq!(by("gluindub").chance_ppb, 300_000);
    // The four keys beyond slice 4's vocabulary, and `adult`.
    assert_eq!(by("find").when.grade_min, [("beauty".to_owned(), 2)]);
    assert_eq!(by("the_fat").when.weight_ratio_min, Some(1300));
    assert_eq!(
        by("the_bold").when.count_min,
        [("battles_survived".to_owned(), 3)]
    );
    assert!(by("becc").when.adult);
    // Height is the first genetic stat; the limits are in thousandths, a man's then a woman's.
    assert_eq!(by("becc").when.stat_max_by_sex, [(0, 160_000, 150_000)]);
}

#[test]
fn the_shipped_namesake_order_loads() {
    let namesakes = &shipped_rules().lifecycle.namesakes;
    assert_eq!(
        namesakes.order,
        [
            ("father".to_owned(), 100_000_000),
            ("grandfather".to_owned(), 100_000_000),
            ("uncle".to_owned(), 60_000_000),
            ("fathers_friend".to_owned(), 40_000_000),
            ("ancestor".to_owned(), 50_000_000),
        ]
    );
}

#[test]
fn each_epithet_field_error_names_its_entry() {
    for (from, to, entry, problem) in [
        // An unknown key and a bad value.
        (
            "chance = 0.0003",
            "chance = 0.0003\nbogus = 1",
            "epithet.gluindub.bogus",
            "unknown key",
        ),
        (
            "chance = 0.0003",
            "chance = 1.5",
            "epithet.gluindub.chance",
            "0..1",
        ),
        (
            "importance = 30\nscope = \"gaelic\"\nfrom = \"event: a mark",
            "importance = -30\nscope = \"gaelic\"\nfrom = \"event: a mark",
            "epithet.gluindub.importance",
            "whole number",
        ),
        // A `later` epithet has neither `when` nor `chance`.
        (
            "trigger = \"later\"",
            "trigger = \"later\"\nwhen = {}",
            "epithet.frossach.when",
            "`later`",
        ),
        (
            "trigger = \"later\"",
            "trigger = \"later\"\nchance = 0.1",
            "epithet.frossach.chance",
            "`later`",
        ),
        // A gainable epithet needs both.
        (
            "when = {}\nchance = 0.0003",
            "chance = 0.0003",
            "epithet.gluindub.when",
            "missing value",
        ),
        (
            "when = {}\nchance = 0.0003",
            "when = {}",
            "epithet.gluindub.chance",
            "missing value",
        ),
    ] {
        refused_epithets(from, to, entry, problem);
    }
}

#[test]
fn each_epithet_scope_trigger_and_condition_error_names_its_entry() {
    for (from, to, entry, problem) in [
        // The scope and the trigger.
        (
            "scope = \"gaelic\"",
            "scope = \"nowhere\"",
            "epithet.frossach.scope",
            "not `universal`",
        ),
        (
            "trigger = \"later\"",
            "trigger = \"monthly\"",
            "epithet.frossach.trigger",
            "`yearly`",
        ),
        (
            "trigger = \"happening:pilgrimage\"",
            "trigger = \"happening:\"",
            "epithet.the_pilgrim.trigger",
            "`happening:<name>`",
        ),
        // The vocabulary.
        (
            "when = {}\nchance = 0.0003",
            "when = { mood = 1 }\nchance = 0.0003",
            "epithet.gluindub.when.mood",
            "unknown key",
        ),
        (
            "grade_min = { beauty = 2 }",
            "grade_min = { beauty = 7 }",
            "grade_min.beauty",
            "1 (C) to 6",
        ),
        (
            "grade_min = { beauty = 2 }",
            "grade_min = { blind = 2 }",
            "grade_min.blind",
            "not a graded trait",
        ),
        (
            "grade_min = { beauty = 2 }",
            "grade_min = { nonsense = 2 }",
            "grade_min.nonsense",
            "not a key of the catalog",
        ),
        (
            "count_min = { battles_survived = 3 }",
            "count_min = { duels = 3 }",
            "count_min.duels",
            "not a counter",
        ),
        (
            "stat_max_by_sex = { height = { m = 160, f = 150 } }",
            "stat_max_by_sex = { girth = { m = 160, f = 150 } }",
            "stat_max_by_sex.girth",
            "not a genetic stat",
        ),
        (
            "stat_max_by_sex = { height = { m = 160, f = 150 } }",
            "stat_max_by_sex = { height = { m = 160 } }",
            "stat_max_by_sex.height.f",
            "missing value",
        ),
        (
            "weight_ratio_min = 1.3",
            "weight_ratio_min = 0",
            "weight_ratio_min",
            "above 0",
        ),
        (
            "adult = true",
            "adult = false",
            "when.adult",
            "only ever true",
        ),
        (
            "skill_min = { scholarship = 18 }",
            "skill_min = { nonsense = 18 }",
            "skill_min.nonsense",
            "not in `[skills].list`",
        ),
    ] {
        refused_epithets(from, to, entry, problem);
    }
}

#[test]
fn an_epithet_scope_that_is_both_a_subgroup_and_a_religion_is_refused() {
    // `gaelic` is a subgroup; a religion of the same key makes the scope ambiguous.
    let rules = shipped_rules();
    let pop_types: Vec<&str> = rules.pop_types.iter().map(|p| p.id.as_str()).collect();
    let mut religions = rules.religions.clone();
    religions.push("gaelic".to_owned());
    let error = LifeCycle::parse(
        &Files {
            life: ("life-cycle.toml", life_text()),
            names: ("names.toml", names_text()),
            epithets: ("epithets.toml", epithets_text()),
            connections: ("connections.toml", connections_text()),
            generator: ("generator.toml", generator_text()),
        },
        &Registry {
            events: &rules.events,
            genetics: &rules.genetics,
            peoples: &rules.peoples,
            pop_types: &pop_types,
            religions: &religions,
        },
    )
    .unwrap_err();
    assert!(
        error
            .problem
            .contains("both a culture subgroup and a religion"),
        "{error:?}"
    );
}

#[test]
fn each_namesake_validation_error_names_its_entry() {
    for (from, to, problem) in [
        (
            "[\"uncle\", 0.06]",
            "[\"cousin\", 0.06]",
            "not a kind of namesake",
        ),
        ("[\"uncle\", 0.06]", "[\"father\", 0.06]", "listed twice"),
        ("[\"uncle\", 0.06]", "[\"uncle\", 1.5]", "0..1"),
        ("[\"uncle\", 0.06]", "[\"uncle\"]", "`[kind, chance]`"),
    ] {
        refused_names(from, to, "namesakes.order", problem);
    }
    refused_names(
        "order = ",
        "weights = [] \norder = ",
        "namesakes.weights",
        "unknown key",
    );
}

#[test]
fn the_marriage_tables_load_with_what_they_state() {
    let marriage = &shipped_rules().lifecycle.marriage;
    let wish = &marriage.wish;
    assert_eq!(wish.women.len(), 7);
    assert_eq!(wish.women[0], (12, 50_000_000));
    assert_eq!(wish.women[2], (20, 400_000_000));
    assert_eq!(wish.women.last(), Some(&(60, 0)));
    assert_eq!(wish.men.len(), 7);
    assert_eq!(wish.men[0], (14, 20_000_000));
    assert_eq!(wish.men.last(), Some(&(70, 0)));
    assert_eq!(
        (wish.lust_per_point, wish.gregarious_per_point),
        (-50_000, 20_000)
    );
    assert_eq!(
        wish.pop_type.iter().collect::<Vec<_>>(),
        [(&"clergy".to_owned(), &300_000_000)]
    );
    let pool = &marriage.pool;
    assert_eq!(
        (pool.near_m, pool.far_m, pool.min_candidates),
        (50_000, 150_000, 3)
    );
    let score = &marriage.score;
    assert_eq!(
        score
            .rank
            .iter()
            .map(|(k, v)| (k.as_str(), *v))
            .collect::<Vec<_>>(),
        [("clergy", 2), ("labourer", 1), ("noble", 3), ("peasant", 1)]
    );
    assert_eq!(
        (score.rank_gap, score.age_gap_free, score.age_gap),
        (-15_000, 10, -2_000)
    );
    assert_eq!((score.opinion, score.fame), (500_000, 200_000));
    assert_eq!(score.child_age_penalty, -100_000);
    let kinship = &marriage.kinship;
    assert_eq!(kinship.by_religion.len(), 1);
    assert_eq!(
        KIN_KINDS.map(|kind| kinship.points("christianity", Some("gaelic"), kind)),
        [
            -1_000_000, -1_000_000, -1_000_000, -40_000, -40_000, -15_000, -10_000
        ]
        .map(Some)
    );
    assert!(kinship.by_group.is_empty());
    assert_eq!(marriage.accept.base_ppb, 500_000_000);
    assert_eq!(marriage.accept.per_score_ppb, 10_000_000);
}

#[test]
fn the_marriage_tables_refuse_what_they_name() {
    // A bad curve: ages that do not increase, a negative chance, a chance outside 0..1, a point without a chance.
    refused_life(
        "women = [[12, 0.05], [15, 0.3]",
        "women = [[12, 0.05], [12, 0.3]",
        "marriage.wish.women",
        "strictly increasing",
    );
    refused_life(
        "men = [[14, 0.02], [17, 0.15]",
        "men = [[14, 0.02], [17, -0.15]",
        "marriage.wish.men",
        "must not be negative",
    );
    refused_life(
        "women = [[12, 0.05], [15, 0.3]",
        "women = [[12, 0.05], [15, 1.5]",
        "marriage.wish.women",
        "must lie in 0..1",
    );
    refused_life(
        "men = [[14, 0.02], [17, 0.15]",
        "men = [[14, 0.02], [17]",
        "marriage.wish.men",
        "a point is",
    );
    // A probability outside 0..1.
    refused_life("base = 0.5", "base = 1.5", "marriage.accept.base", "0..1");
    // An unknown pop type, in the wish and in the ranks; a rank left out.
    refused_life(
        "pop_type = { clergy = 0.3 }",
        "pop_type = { cleric = 0.3 }",
        "marriage.wish.pop_type.cleric",
        "not a population type",
    );
    refused_life(
        "rank = { noble = 3, clergy = 2, labourer = 1, peasant = 1 }",
        "rank = { noble = 3, clergy = 2, labourer = 1 }",
        "marriage.score.rank.peasant",
        "missing value",
    );
    refused_life(
        "rank = { noble = 3, clergy = 2, labourer = 1, peasant = 1 }",
        "rank = { noble = 3, clergy = 2, labourer = 1, peasant = 1, cleric = 2 }",
        "marriage.score.rank.cleric",
        "unknown key",
    );
    // The pool: its near reach may not exceed its far one; a distance is a positive whole number of kilometres.
    refused_life(
        "near_km = 50",
        "near_km = 200",
        "marriage.pool.near_km",
        "must not exceed far_km",
    );
    refused_life(
        "far_km = 150",
        "far_km = 0",
        "marriage.pool.far_km",
        "positive",
    );
    // A section or a key the contract does not have.
    refused_life(
        "[marriage.accept]",
        "[marriage.betrothal]",
        "marriage.betrothal",
        "unknown section",
    );
    refused_life(
        "per_score = 0.01",
        "per_score = 0.01\nflat = 1",
        "marriage.accept.flat",
        "unknown key",
    );
    refused_life(
        "age_gap_free = 10 ",
        "age_gap_free = -1 ",
        "marriage.score.age_gap_free",
        "whole number",
    );
}

#[test]
fn the_kinship_tables_refuse_what_they_name() {
    // A religion's kinship: an unknown key, one left out, a positive number, and no table for a religion of `[marriageable]`.
    refused_life(
        "first_cousin = -40,",
        "cousin = -40,",
        "marriage.kinship.by_religion.christianity.cousin",
        "unknown key",
    );
    refused_life(
        ", in_law = -10 }",
        " }",
        "marriage.kinship.by_religion.christianity.in_law",
        "missing value",
    );
    refused_life(
        "in_law = -10 }",
        "in_law = 10 }",
        "marriage.kinship.by_religion.christianity.in_law",
        "must not be positive",
    );
    refused_life(
        "christianity = { parent_child",
        "norse_paganism = { parent_child",
        "marriage.kinship.by_religion.christianity",
        "missing value",
    );
    // A custom: an unknown key, an unknown culture group, a positive number.
    for (custom, entry, problem) in [
        ("gaelic = { cousin = -5 }", "gaelic.cousin", "unknown key"),
        (
            "frankish = { in_law = -5 }",
            "frankish",
            "not a culture subgroup",
        ),
        (
            "gaelic = { in_law = 5 }",
            "gaelic.in_law",
            "must not be positive",
        ),
    ] {
        refused_life(
            "[marriage.kinship.by_culture_group]",
            &format!("[marriage.kinship.by_culture_group]\n{custom}"),
            &format!("marriage.kinship.by_culture_group.{entry}"),
            problem,
        );
    }
}

// --- Upbringing and nutrition (CK-367) -------------------------------------------------------------------------------------------

#[test]
fn the_shipped_upbringing_and_nutrition_load_with_what_they_state() {
    let data = &shipped_rules().lifecycle;
    let up = &data.upbringing;
    assert_eq!(
        (
            up.to_age,
            up.pull_ppb,
            up.noise_vice_virtue,
            up.noise_manner
        ),
        (14, 40_000_000, 480, 1280)
    );
    let n = &data.nutrition;
    // Thousandths of a centimetre per permille, of a centimetre, thousandths of a permille; shares in millionths.
    assert_eq!(n.height_per_food_milli, 30);
    assert_eq!((n.height_low, n.height_high), (-8000, 2000));
    assert_eq!(n.height_reference_milli, 900_000);
    // The pop's protein record adds 0.02 cm per permille of kcal above 120 (CK-459 §1.5).
    assert_eq!(
        (n.height_per_protein_milli, n.height_protein_reference_milli),
        (20, 120_000)
    );
    assert_eq!(n.weight_gluttony, 10_000);
}

#[test]
fn each_upbringing_domain_is_refused() {
    for (from, to, entry, problem) in [
        // `to_age` outside 1..18.
        ("to_age = 14", "to_age = 0", "upbringing.to_age", "1..18"),
        ("to_age = 14", "to_age = 19", "upbringing.to_age", "1..18"),
        (
            "to_age = 14",
            "to_age = -1",
            "upbringing.to_age",
            "whole number",
        ),
        // `pull` outside 0..1.
        ("pull = 0.04 ", "pull = 1.5 ", "upbringing.pull", "0..1"),
        ("pull = 0.04 ", "pull = -0.04 ", "upbringing.pull", "0..1"),
        // A negative noise spread.
        (
            "vice_virtue = 0.48",
            "vice_virtue = -0.48",
            "upbringing.noise.vice_virtue",
            "must not be negative",
        ),
        (
            "manner = 1.28",
            "manner = -1.28",
            "upbringing.noise.manner",
            "must not be negative",
        ),
    ] {
        refused_life(from, to, entry, problem);
    }
}

#[test]
fn each_nutrition_domain_is_refused() {
    for (from, to, entry, problem) in [
        // `height_range` is `[low, high]` with `low <= 0 <= high` and `low < high`.
        (
            "height_range = [-8, 2]",
            "height_range = [1, 2]",
            "nutrition.height_range",
            "low <= 0 <= high",
        ),
        (
            "height_range = [-8, 2]",
            "height_range = [-8, -1]",
            "nutrition.height_range",
            "low <= 0 <= high",
        ),
        (
            "height_range = [-8, 2]",
            "height_range = [0, 0]",
            "nutrition.height_range",
            "low < high",
        ),
        (
            "height_range = [-8, 2]",
            "height_range = [2, -8]",
            "nutrition.height_range",
            "low <= 0 <= high",
        ),
        (
            "height_range = [-8, 2]",
            "height_range = [-8]",
            "nutrition.height_range",
            "[low, high]",
        ),
        // A negative figure.
        (
            "height_per_food_point = 0.03",
            "height_per_food_point = -0.03",
            "nutrition.height_per_food_point",
            "must not be negative",
        ),
        (
            "height_reference = 900",
            "height_reference = -900",
            "nutrition.height_reference",
            "must not be negative",
        ),
        (
            "weight_gluttony = 0.01",
            "weight_gluttony = -0.01",
            "nutrition.weight_gluttony",
            "must not be negative",
        ),
        // A key the contract does not have.
        (
            "weight_gluttony = 0.01",
            "weight_gluttony = 0.01\nweight_daily = 1",
            "nutrition.weight_daily",
            "unknown key",
        ),
    ] {
        refused_life(from, to, entry, problem);
    }
}

#[test]
fn a_weight_coefficient_is_any_non_negative_value_the_representation_holds() {
    // No cap at 1000 (CK-367 §0 names only the sign): a coefficient above it loads, and one beyond the representation is refused.
    let key = "weight_gluttony = 0.01";
    let big = parse(
        &edit(life_text(), key, "weight_gluttony = 1000.000001"),
        names_text(),
    )
    .expect("a coefficient above 1000 loads")
    .nutrition;
    assert_eq!(big.weight_gluttony, 1_000_000_001);
    refused_life(
        key,
        "weight_gluttony = 99999999999999999",
        "weight_gluttony",
        "too large",
    );
}
