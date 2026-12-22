//! Connections and historical character generator data.

use super::{
    DataError, Files, LifeCycle, Registry, connections_text, edit, epithets_text, generator_text,
    life_text, names_text, shipped_rules,
};

// --- connections.toml (CK-368) -----------------------------------------------------------------------------------------------

fn parse_connections(text: &str) -> Result<LifeCycle, DataError> {
    let rules = shipped_rules();
    let pop_types: Vec<&str> = rules.pop_types.iter().map(|p| p.id.as_str()).collect();
    LifeCycle::parse(
        &Files {
            life: ("life-cycle.toml", life_text()),
            names: ("names.toml", names_text()),
            epithets: ("epithets.toml", epithets_text()),
            connections: ("connections.toml", text),
            generator: ("generator.toml", generator_text()),
        },
        &Registry {
            events: &rules.events,
            genetics: &rules.genetics,
            peoples: &rules.peoples,
            pop_types: &pop_types,
            religions: &rules.religions,
        },
    )
}

fn refused_connections(from: &str, to: &str, entry: &str, problem: &str) {
    let error = parse_connections(&edit(connections_text(), from, to)).unwrap_err();
    assert!(
        error.entry.contains(entry) && error.problem.contains(problem),
        "expected `{entry}` / `{problem}`, got {error:?}"
    );
    assert_eq!(error.file, "connections.toml");
}

#[test]
fn the_shipped_connections_load_inert_entries_included_and_state_what_the_file_says() {
    let data = &shipped_rules().lifecycle.connections;
    assert!(data.loaded);
    // Four settings act, four are inert.
    let live: Vec<&str> = data
        .settings
        .iter()
        .filter(|(_, setting)| setting.live)
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(live, ["court", "household", "monastery", "same_location"]);
    assert_eq!(data.settings["household"].contact_ppb, 900_000_000);
    assert_eq!(data.extra_setting_ppb, 50_000_000);
    assert_eq!(
        (
            data.circle.floor_ppb,
            data.circle.size,
            data.circle.min_age,
            data.circle.lover_min_age
        ),
        (100_000_000, 20, 6, 16)
    );
    assert_eq!(data.strands.base_ppb["friend"], 120_000_000);
    assert_eq!(data.strands.friend_withdrawn[6], 400_000_000);
    assert_eq!(data.strands.friend_age_gap, 20);
    assert_eq!(data.strands.rival_at, 5);
    assert_eq!(data.strands.hatred_chance_ppb, 100_000_000);
    assert_eq!(data.strands.happenings["rescue"].kinds, ["love", "respect"]);
    assert_eq!(data.orientation.weights, [92, 4, 3, 1]);
    assert_eq!(data.orientation.parent_boost_ppb, 1_500_000_000);
    assert_eq!(
        (data.passions.full_ppb, data.passions.coarse_ppb),
        (1_000_000_000, 100_000_000)
    );
    assert_eq!(
        (data.passions.start_strength, data.passions.fade_years),
        (3, 10)
    );
    // Four live moments and three inert ones, the inert ones with their deferred targets.
    let live_moments: Vec<&str> = data
        .passions
        .moments
        .iter()
        .filter(|m| m.live)
        .map(|m| m.key.as_str())
        .collect();
    assert_eq!(
        live_moments,
        ["cleric_fervour", "house_glory", "kin_killed", "long_rule"]
    );
    assert_eq!(data.passions.moments.iter().filter(|m| !m.live).count(), 3);
    assert!(data.passions.moments.iter().any(|m| matches!(
        &m.target,
        crate::events::Target::Deferred(text) if text == "the victor's tag"
    )));
    let rule = data
        .passions
        .moments
        .iter()
        .find(|m| m.key == "long_rule")
        .expect("long_rule");
    assert_eq!(rule.when.ruler_years_min, Some(10));
    let glory = data
        .passions
        .moments
        .iter()
        .find(|m| m.key == "house_glory")
        .expect("house_glory");
    assert!(glory.when.in_ruling_house);
    assert_eq!(glory.when.fame_min, Some(10_000));
    assert_eq!((data.max_years, data.burn_in_years), (15, 15));
    assert_eq!(data.opinion_strands["hatred"], -4000);
    assert_eq!(data.opinion_passions["loyalty"], 2000);
    assert_eq!(
        data.log["friend"].made,
        "{name} and {other} became friends."
    );
    assert_eq!(data.passion_faded, "{name}'s {kind} for {target} faded.");
}

#[test]
fn each_live_connections_entry_is_validated_and_names_its_entry() {
    refused_connections(
        "[circle]\n",
        "[circle]\nsurprise = 1\n",
        "circle.surprise",
        "unknown key",
    );
    refused_connections(
        "floor = 0.1 ",
        "floor = 1.5 ",
        "circle.floor",
        "probability",
    );
    refused_connections("size = 20 ", "size = -1 ", "circle.size", "whole number");
    refused_connections(
        "max_years = 15",
        "max_years = -1",
        "settling_in.max_years",
        "whole number",
    );
    refused_connections(
        "skills_divisor = 60",
        "skills_divisor = 0",
        "respect.skills_divisor",
        "positive",
    );
    refused_connections(
        "envy_divisor = 3",
        "envy_divisor = 0",
        "envy.envy_divisor",
        "positive",
    );
    refused_connections(
        "age_gap_years = 20 ",
        "age_gap_years = 0 ",
        "friend.age_gap_years",
        "positive",
    );
    refused_connections(
        "withdrawn = [1, 0.8, 0.8, 0.7, 0.6, 0.5, 0.4]",
        "withdrawn = [1, 0.8, 0.8]",
        "friend.withdrawn",
        "seven values",
    );
    refused_connections(
        "weights = { straight = 92, gay = 4, bisexual = 3, asexual = 1 }",
        "weights = { straight = 0, gay = 0, bisexual = 0, asexual = 0 }",
        "orientation.weights",
        "sum above 0",
    );
    refused_connections(
        "value = 0.9, live = true",
        "value = 1.5, live = true",
        "household.value",
        "probability",
    );
    refused_connections(
        "start_strength = 3 ",
        "start_strength = 0 ",
        "start_strength",
        "1..10",
    );
}

#[test]
fn a_live_moment_is_checked_against_the_vocabulary_and_the_targets_the_engine_resolves_an_inert_one_is_not()
 {
    // A condition outside slice 4's vocabulary plus the four of this slice.
    refused_connections(
        "when = { ruler_years_min = 10 }",
        "when = { ruler_years_min = 10, ransomed_by_church = true }",
        "long_rule.when",
        "unknown key",
    );
    // A target the engine does not resolve.
    refused_connections(
        "passion = { kind = \"love\", target = \"the character's location\" }",
        "passion = { kind = \"love\", target = \"the victor's tag\" }",
        "long_rule.passion.target",
        "resolves",
    );
    // A negative condition value.
    refused_connections(
        "years_in_pop_min = 10",
        "years_in_pop_min = -1",
        "years_in_pop_min",
        "whole number",
    );
    // An inert moment may carry a deferred condition and target: the shipped `church_shelter` does, and it loads.
    assert!(parse_connections(connections_text()).is_ok());
    // But even an inert entry has its shape checked: a chance outside 0..1.
    refused_connections(
        "chance = 0.1\nlive = false",
        "chance = 2.0\nlive = false",
        "defeat.chance",
        "probability",
    );
}

// --- generator.toml (CK-369) -------------------------------------------------------------------------------------------------

fn parse_generator(text: &str) -> Result<LifeCycle, DataError> {
    let rules = shipped_rules();
    let pop_types: Vec<&str> = rules.pop_types.iter().map(|p| p.id.as_str()).collect();
    LifeCycle::parse(
        &Files {
            life: ("life-cycle.toml", life_text()),
            names: ("names.toml", names_text()),
            epithets: ("epithets.toml", epithets_text()),
            connections: ("connections.toml", connections_text()),
            generator: ("generator.toml", text),
        },
        &Registry {
            events: &rules.events,
            genetics: &rules.genetics,
            peoples: &rules.peoples,
            pop_types: &pop_types,
            religions: &rules.religions,
        },
    )
}

fn refused_generator(from: &str, to: &str, entry: &str, problem: &str) {
    let error = parse_generator(&edit(generator_text(), from, to)).unwrap_err();
    assert!(
        error.entry.contains(entry) && error.problem.contains(problem),
        "expected `{entry}` / `{problem}`, got {error:?}"
    );
    assert_eq!(error.file, "generator.toml");
}

#[test]
fn the_shipped_generator_data_loads_and_states_what_the_file_says() {
    let data = &shipped_rules().lifecycle.generator;
    assert!(data.loaded);
    let past = &data.past;
    assert_eq!(
        (past.upbringing_to, past.skills_from, past.yearly_check_from),
        (14, 7, 15)
    );
    assert_eq!(past.happenings["death_in_family"], 40_000_000);
    assert_eq!(past.happenings["feast"], 150_000_000);
    assert_eq!(past.happenings["captured"], 6_000_000);
    assert_eq!(past.new_friend_ppb, 80_000_000);
    assert_eq!(past.battles["noble_m"], 100_000_000);
    assert_eq!(past.battles["labourer_m"], 20_000_000);
    assert_eq!(past.battle_defeat_ppb, 350_000_000);
    assert_eq!(
        (past.command_leadership_min, past.command_chance_ppb),
        (14_000, 300_000_000)
    );
    assert_eq!(
        (
            past.raids_noble_m_ppb,
            past.raids_martial_focus_ppb,
            past.raids_ages
        ),
        (50_000_000, 150_000_000, [16, 50])
    );
    assert_eq!(
        (past.duel_prowess_min, past.duel_chance_ppb),
        (14_000, 30_000_000)
    );
    assert_eq!((past.strain_mean, past.strain_sd), (15_000, 8_000));
    assert_eq!(data.reference["veteran_noble_men_45"].rate_ppb, 690_000_000);
    assert_eq!(data.reference["veteran_noble_men_45"].band_ppb, 80_000_000);
    assert_eq!(
        data.orientation.rates_ppb,
        [920_000_000, 40_000_000, 30_000_000, 10_000_000]
    );
    assert_eq!(data.orientation.band_ppb, 15_000_000);
    let latin = &data.languages.latin_by_office;
    assert_eq!((latin["bishop"].low, latin["bishop"].high), (600, 950));
    assert_eq!((latin["student"].low, latin["student"].high), (0, 200));
    assert_eq!(latin.len(), 11);
    assert_eq!(data.languages.latinist.low, 800);
    assert_eq!(data.languages.fostered_among.high, 800);
    let slots = &data.slots;
    assert_eq!(slots.reach_km, 60);
    assert_eq!((slots.kin_milli, slots.subject_house_milli), (3000, 2000));
    let fosterling = slots.kinds["fosterling"];
    assert_eq!((fosterling.age_m, fosterling.age_f), ([7, 17], [7, 14]));
    assert!(fosterling.fostered_out);
    assert_eq!(slots.kinds["hostage"].age_m, [7, 30]);
    assert_eq!(slots.kinds["student"].age_f, [10, 20]);
}

#[test]
fn generator_data_r2_gives_the_ages_of_slot_members_and_turns_the_death_curve_on_for_relatives() {
    let data = &shipped_rules().lifecycle.generator;
    // `[slots.ages]`: a role of the table has its range, and a role absent from it takes `other`.
    assert_eq!(data.slots.ages_of("retainer"), [16, 45]);
    assert_eq!(data.slots.ages_of("abbot"), [35, 70]);
    assert_eq!(data.slots.ages_of("household_woman"), [14, 45]);
    assert_eq!(data.slots.ages_of("lord"), [25, 60]);
    assert_eq!(
        data.slots.ages_of("spouse_of_ruler"),
        [18, 55],
        "not in the table: `other`"
    );
    assert_eq!(data.slots.member_ages["other"], [18, 55]);
    // Every role of the table is in the registry (the loader refuses one that is not).
    assert!(
        data.slots
            .member_ages
            .keys()
            .all(|role| role == "other" || crate::events::ROLES.contains(&role.as_str()))
    );
    // `[relatives]`: the death curve is on.
    assert!(data.relatives.survive_by_death_curve);
    // The two roles §1 adds to the registry are valid keys of the table (the shipped file names both).
    assert_eq!(data.slots.member_ages["court_cleric"], [25, 60]);
    assert_eq!(data.slots.member_ages["household_woman"], [14, 45]);
    // A `[relatives]` table without the key, and no table at all, mean the curve is off: the parser, not only the default rules.
    let empty = parse_generator(&edit(generator_text(), "survive_by_death_curve = true", ""))
        .expect("an empty table loads");
    assert!(!empty.generator.relatives.survive_by_death_curve);
    let absent = {
        let text = generator_text();
        let at = text.find("[relatives]").expect("the table");
        parse_generator(&text[..at]).expect("no table loads")
    };
    assert!(!absent.generator.relatives.survive_by_death_curve);
    // A file with neither table: no ages (the fallback) and every relative survives.
    let bare = crate::events::SlotRules::default();
    assert_eq!(
        bare.ages_of("retainer"),
        crate::events::FALLBACK_MEMBER_AGES
    );
    assert!(!crate::events::RelativeRules::default().survive_by_death_curve);
}

#[test]
fn generator_data_r2_refuses_an_unknown_role_a_reversed_range_and_a_flag_that_is_not_a_boolean() {
    refused_generator(
        "retainer = [16, 45]",
        "squire = [16, 45]",
        "slots.ages.squire",
        "role",
    );
    refused_generator(
        "retainer = [16, 45]",
        "retainer = [46, 45]",
        "slots.ages.retainer",
        "low age exceeds",
    );
    refused_generator(
        "retainer = [16, 45]",
        "retainer = [16]",
        "slots.ages.retainer",
        "[low, high]",
    );
    // A present table must name `other`: the ages of a role it does not name.
    refused_generator("other = [18, 55]", "", "slots.ages", "must contain `other`");
    refused_generator(
        "survive_by_death_curve = true",
        "survive_by_death_curve = 1",
        "relatives.survive_by_death_curve",
        "true or false",
    );
    refused_generator(
        "survive_by_death_curve = true",
        "survive_by_death_curve = true\nmore = 1",
        "relatives.more",
        "unknown key",
    );
}

#[test]
fn the_role_vocabulary_is_the_fixed_list_and_every_shipped_latin_role_is_in_it() {
    assert_eq!(crate::events::ROLES.len(), 29);
    assert!(crate::events::ROLES.contains(&"household_woman"));
    assert!(crate::events::ROLES.contains(&"court_cleric"));
    assert!(
        crate::events::ROLES
            .windows(2)
            .all(|pair| pair[0] < pair[1])
    );
    for role in shipped_rules()
        .lifecycle
        .generator
        .languages
        .latin_by_office
        .keys()
    {
        assert!(crate::events::ROLES.contains(&role.as_str()), "{role}");
    }
}

#[test]
fn a_recipe_order_that_is_not_exactly_the_eleven_steps_is_refused() {
    refused_generator(
        "\"focus\",          #",
        "#",
        "recipe.order",
        "exactly the shipped steps",
    );
    refused_generator(
        "\"lineage\",        # haplogroups and genetic baseline from the parents (genetics, slice 2)\n  \"body\",",
        "\"body\",\n  \"lineage\",",
        "recipe.order",
        "exactly the shipped steps",
    );
    refused_generator(
        "  \"past\",           # the generated life to today (below)\n",
        "  \"past\",\n  \"retire\",\n",
        "recipe.order",
        "exactly the shipped steps",
    );
}

#[test]
fn a_probability_or_band_outside_zero_to_one_is_refused() {
    refused_generator(
        "new_friend = 0.08",
        "new_friend = 1.5",
        "past.new_friend",
        "0..1",
    );
    refused_generator(
        "battle_defeat = 0.35",
        "battle_defeat = -0.1",
        "past.battle_defeat",
        "0..1",
    );
    refused_generator(
        "veteran_noble_men_45 = { rate = 0.69, band = 0.08 }",
        "veteran_noble_men_45 = { rate = 0.69, band = 1.08 }",
        "reference.veteran_noble_men_45.band",
        "0..1",
    );
    refused_generator(
        "happenings = { death_in_family = 0.04,",
        "happenings = { death_in_family = 4.0,",
        "past.happenings.death_in_family",
        "0..1",
    );
}

#[test]
fn a_reference_key_the_tests_cannot_build_is_refused() {
    refused_generator(
        "madness_any_men_45 = { rate = 0.004, band = 0.004 }",
        "madness_any_men_45 = { rate = 0.004, band = 0.004 }\nsaint_any_men_45 = { rate = 0.1, band = 0.1 }",
        "reference.saint_any_men_45",
        "cannot build",
    );
}

#[test]
fn a_language_range_outside_zero_to_one_or_with_low_above_high_is_refused() {
    refused_generator(
        "latinist = [0.80, 0.95]",
        "latinist = [0.80, 1.20]",
        "languages.latinist",
        "0..1",
    );
    refused_generator(
        "latinist = [0.80, 0.95]",
        "latinist = [0.95, 0.80]",
        "languages.latinist",
        "low strength exceeds",
    );
    refused_generator(
        "exile = [0.30, 0.70]",
        "exile = [-0.30, 0.70]",
        "languages.exile",
        "0..1",
    );
}

#[test]
fn a_role_of_latin_by_office_outside_the_fixed_role_vocabulary_is_refused() {
    refused_generator(
        "monk = [0.20, 0.60],",
        "monk = [0.20, 0.60], cardinal = [0.9, 0.95],",
        "languages.latin_by_office.cardinal",
        "role vocabulary",
    );
    // `latinist` is a craft attribute, not a role.
    refused_generator(
        "monk = [0.20, 0.60],",
        "monk = [0.20, 0.60], latinist = [0.9, 0.95],",
        "languages.latin_by_office.latinist",
        "role vocabulary",
    );
}

#[test]
fn a_slot_kind_other_than_the_three_or_a_negative_reach_or_weight_is_refused() {
    refused_generator(
        "reach_km = 60 ",
        "reach_km = 60\nsquire = { age = [10, 20], from = \"x\" }\n#",
        "slots.squire",
        "slot kind",
    );
    refused_generator(
        "reach_km = 60 ",
        "reach_km = -1 ",
        "slots.reach_km",
        "negative",
    );
    refused_generator(
        "weights = { kin = 3.0,",
        "weights = { kin = -3.0,",
        "slots.weights.kin",
        "negative",
    );
    refused_generator(
        "subject_house = 2.0 }",
        "subject_house = -2.0 }",
        "slots.weights.subject_house",
        "negative",
    );
}

#[test]
fn a_past_that_kills_or_names_a_skill_or_pop_type_that_does_not_exist_is_refused() {
    refused_generator(
        "no_deaths = true",
        "no_deaths = false",
        "past.no_deaths",
        "never kills",
    );
    refused_generator(
        "battles = { noble_m",
        "battles = { knight_m = 0.1, noble_m",
        "past.battles.knight_m",
        "pop type",
    );
    refused_generator(
        "battle_won_in_command = { leadership_min = 14, chance = 0.3 }",
        "battle_won_in_command = { leadership_min = 14, chance = 0.3, extra = 1 }",
        "past.battle_won_in_command.extra",
        "unknown key",
    );
}
