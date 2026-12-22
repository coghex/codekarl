//! Lifecycle data loading and validation.

use super::{Ages, edit, life_text, names_text, parse, refused_life, refused_names, shipped_rules};

#[test]
fn the_shipped_files_load_with_what_they_state() {
    let data = &shipped_rules().lifecycle;
    assert_eq!(&parse(life_text(), names_text()).expect("shipped"), data);
    let death = &data.generation_death;
    assert_eq!(
        (
            death.infant_ppb,
            death.infant_years,
            death.base_ppb,
            death.old_ppb
        ),
        (200_000_000, 2, 7_000_000, 500_000)
    );
    assert_eq!(
        (death.old_from, death.old_doubling, death.certain_at),
        (20, 8, 105)
    );
    assert_eq!(
        (death.longevity_per_point, death.constitution_per_point),
        (-50_000, -40_000)
    );
    assert!(death.use_pop_curves);
    assert_eq!(
        (death.weight_low, death.weight_factor, death.weight_step),
        (800, 1200, 100)
    );
    assert_eq!(death.childbirth_ppb, 15_000_000);
    assert_eq!(data.majority.default, Ages { m: 17, f: 14 });
    assert_eq!(data.majority.of_group("english"), Ages { m: 15, f: 12 });
    assert_eq!(data.majority.of_group("brittonic"), Ages { m: 14, f: 12 });
    assert_eq!(data.majority.of_group("unlisted"), Ages { m: 17, f: 14 });
    assert_eq!(data.marriageable["christianity"], Ages { m: 14, f: 12 });
    let relations = &data.relations;
    assert_eq!(
        relations.mode_factor,
        [1_000_000_000, 500_000_000, 100_000_000]
    );
    assert_eq!(relations.wanted_children["noble"], 4);
    assert_eq!(relations.wanted_children["clergy"], 2);
    assert_eq!(
        (relations.avoid_age, relations.avoid_necessities),
        (42, 600)
    );
    assert_eq!(relations.shift_at, 5000);
    let conception = &data.conception;
    assert_eq!(conception.monthly_ppb, 200_000_000);
    assert_eq!(conception.women[0], (15, 0));
    assert_eq!(conception.women.len(), 8);
    assert_eq!(conception.women[3], (35, 850_000_000));
    assert_eq!(conception.men.last(), Some(&(80, 50_000_000)));
    assert_eq!(conception.nursing_months, 12);
    assert_eq!(conception.church_abstinence_ppb, 850_000_000);
    assert_eq!(
        (
            conception.twins_ppb,
            conception.triplets_ppb,
            conception.twin_bearer_milli
        ),
        (12_500_000, 160_000, 3000)
    );
    assert_eq!(data.pools.len(), 4);
    assert_eq!(data.pools["irish"].men.len(), 48);
    assert_eq!(data.pools["irish"].women.len(), 18);
    assert_eq!(
        data.pools["irish"].patronym.as_ref().map(|p| p.m.as_str()),
        Some("mac")
    );
    assert_eq!(data.pools["english"].patronym, None);
    assert_eq!(data.pool_key("ulaid"), Some("irish"));
    assert_eq!(data.pool_key("northumbrian"), Some("english"));
    assert_eq!(data.pool_key("pictish"), Some("pictish"));
    assert_eq!(data.pool_key("nowhere"), None);
    // Every culture of the registry has a pool.
    for culture in &shipped_rules().peoples.cultures {
        assert!(data.pool_key(&culture.id).is_some(), "{}", culture.id);
    }
}

#[test]
fn a_probability_outside_zero_to_one_is_refused() {
    refused_life(
        "base = 0.007",
        "base = 1.5",
        "death.base",
        "must lie in 0..1",
    );
    refused_life(
        "childbirth = 0.015",
        "childbirth = -0.1",
        "death.childbirth",
        "",
    );
    refused_life(
        "monthly = 0.2 ",
        "monthly = 2.0 ",
        "conception.monthly",
        "must lie in 0..1",
    );
    refused_life(
        "twins = 0.0125",
        "twins = 1.25",
        "conception.twins",
        "must lie in 0..1",
    );
}

#[test]
fn age_curves_must_increase_and_not_be_negative() {
    refused_life(
        "women = [[15, 0.0], [20, 1.0]",
        "women = [[15, 0.0], [15, 1.0]",
        "conception.women",
        "strictly increasing",
    );
    refused_life(
        "women = [[15, 0.0], [20, 1.0]",
        "women = [[20, 0.0], [15, 1.0]",
        "conception.women",
        "strictly increasing",
    );
    refused_life(
        "men = [[15, 0.0], [18, 1.0]",
        "men = [[15, 0.0], [18, -1.0]",
        "conception.men",
        "must not be negative",
    );
    refused_life(
        "men = [[15, 0.0], [18, 1.0]",
        "men = [[15, 0.0], [18]",
        "conception.men",
        "a point is",
    );
}

#[test]
fn death_scales_must_be_positive_whole_numbers() {
    refused_life(
        "infant_years = 2",
        "infant_years = 0",
        "generation_death.infant_years",
        "positive",
    );
    refused_life(
        "infant_years = 2",
        "infant_years = 1.5",
        "generation_death.infant_years",
        "integer",
    );
    refused_life(
        "old_doubling = 8 ",
        "old_doubling = 0 ",
        "generation_death.old_doubling",
        "positive",
    );
    refused_life(
        "certain_at = 105",
        "certain_at = 20",
        "generation_death.old_from",
        "below certain_at",
    );
    refused_life(
        "weight_low = 0.80",
        "weight_low = 1.30",
        "generation_death.weight_low",
        "at most 1",
    );
}

#[test]
fn registry_keys_are_checked() {
    refused_life(
        "christianity = {",
        "druidry = {",
        "marriageable.druidry",
        "not a religion",
    );
    refused_life(
        "gaelic = {",
        "welsh = {",
        "majority.by_culture_group.welsh",
        "not a culture subgroup",
    );
    refused_life(
        "clergy = 2,",
        "",
        "relations.wanted_children.clergy",
        "missing value",
    );
    refused_life(
        "clergy = 2,",
        "clergy = 2, cleric = 1,",
        "relations.wanted_children.cleric",
        "unknown key",
    );
    refused_life(
        "trying = 1.0, ",
        "",
        "relations.mode_factor.trying",
        "missing value",
    );
}

#[test]
fn names_need_pools_for_every_culture_men_women_and_genitives() {
    refused_names(
        "ulaid = \"irish\"\n",
        "",
        "culture_pool.ulaid",
        "no name pool",
    );
    refused_names(
        "ulaid = \"irish\"",
        "ulaid = \"welsh\"",
        "culture_pool.ulaid",
        "is not a pool",
    );
    refused_names(
        "pictish = \"pictish\"",
        "atlantean = \"pictish\"",
        "culture_pool.atlantean",
        "not a culture",
    );
    refused_names(
        "women = [\"Der-Ilei\", \"Muirenn\", \"Eithne\"]",
        "women = []",
        "pool.pictish.women",
        "needs women",
    );
    refused_names(
        "men = [[\"Alpín\", \"Alpín\"], [\"Bridei\", \"Bridei\"],",
        "men = [[\"Alpín\", \"\"], [\"Bridei\", \"Bridei\"],",
        "pool.pictish.men",
        "no genitive",
    );
    refused_names(
        "men = [[\"Cadell\", \"Cadell\"],",
        "men = [[\"Cadell\"],",
        "pool.brittonic.men",
        "[name, genitive]",
    );
    // A pool without a patronym needs no genitive.
    parse(
        life_text(),
        &edit(names_text(), "[\"Offa\", \"Offaes\"]", "[\"Offa\", \"\"]"),
    )
    .expect("the English pool has no patronym");
}
