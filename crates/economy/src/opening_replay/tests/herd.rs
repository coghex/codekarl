use super::*;
use crate::Method;
use crate::opening_replay::herd::{HerdMethod, work_budgets};
use ck_sim::exact_ratio::ExactRatio;

fn method_index(rules: &Rules, id: &str) -> usize {
    rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|m| m.id == id)
        .unwrap()
}

fn method_mut<'a>(rules: &'a mut Rules, id: &str) -> &'a mut Method {
    let index = method_index(rules, id);
    &mut rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[index]
}

fn species(rules: &Rules, animal: &str) -> usize {
    rules
        .herd_species
        .iter()
        .position(|s| s.animal == animal)
        .unwrap()
}

fn herd_rules() -> Rules {
    let mut rules = shipped();
    let culture = rules
        .peoples
        .cultures
        .iter_mut()
        .find(|c| c.id == "ulaid")
        .unwrap();
    culture.milked_species = Some(vec!["cattle".into(), "sheep".into()]);
    culture.eaten_species = Some(vec!["cattle".into(), "pigs".into(), "sheep".into()]);
    rules
}

fn fixture(
    rules: &Rules,
    methods: &[(&str, u32)],
    heads: &[(&str, u64)],
    staffed: u64,
    first_day: Date,
) -> (PlaceState, Production) {
    let mut building = farm(rules, methods, "pasture");
    building.herds = vec![0; rules.herd_species.len()];
    for &(animal, count) in heads {
        building.herds[species(rules, animal)] = count;
    }
    building.recipe_state.culture = Some("ulaid".into());
    building.employment[0].workers = staffed;
    building.employment[0].jobs = BTreeMap::from([("peasant_labour".into(), staffed)]);
    let place = empty_fixture(rules, building);
    let production = Production::new(rules, &place, first_day).unwrap();
    (place, production)
}

fn step(rules: &Rules, place: &PlaceState, production: &mut Production, day: Date) -> Vec<u64> {
    production.advance_month(rules, day).unwrap();
    production
        .day(rules, &place.buildings[0], &land(1000), 0, day)
        .unwrap()
}

fn ratio(n: u128, d: u128) -> ExactRatio {
    ExactRatio::from_unsigned(n, d)
}

#[test]
fn pooled_method_work_is_debited_only_by_its_recipe() {
    let mut rules = herd_rules();
    for id in ["shearing", "milking"] {
        method_mut(&mut rules, id).jobs[0].places = 10;
    }
    // Put the shearing recipe on the first declared method, before a cattle-only method.
    let cattle = method_mut(&mut rules, "milking").recipes[0].clone();
    let recipes = method_mut(&mut rules, "shearing").recipes.clone();
    method_mut(&mut rules, "milking").recipes = recipes;
    method_mut(&mut rules, "shearing").recipes = vec![cattle];
    let day = date(769, 6, 1, 0);
    let (place, mut production) = fixture(
        &rules,
        &[("shearing", 1), ("milking", 1)],
        &[("sheep", 60)],
        10,
        day,
    );
    let shear = method_index(&rules, "shearing");
    let milk = method_index(&rules, "milking");
    let building = &place.buildings[0];
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pools =
        crate::level_job_pools(def, &crate::working_method_levels(building).unwrap()).unwrap();
    let budgets = work_budgets(def, building, &pools, &[10], 1000).unwrap();
    assert_eq!(budgets[milk], ratio(5, 1));
    assert_eq!(budgets[shear], ratio(5, 1));
    production.herds[0].fleece[species(&rules, "sheep")] = 720_000;
    let output = step(&rules, &place, &mut production, day);
    assert_eq!(output[good(&rules, "wool")], 90);
    assert_eq!(production.work[0][milk], ratio(2, 1));
    assert_eq!(production.work[0][shear], ratio(5, 1));
}

#[test]
fn shipped_october_cattle_milk_is_exact() {
    let rules = herd_rules();
    let first = date(769, 10, 1, 0);
    let (place, mut production) = fixture(&rules, &[("milking", 1)], &[("cattle", 10)], 2, first);
    let cow_milk = good(&rules, "cow_milk");
    let mut emitted = 0;
    for d in 1..=31 {
        emitted += step(&rules, &place, &mut production, date(769, 10, d, 0))[cow_milk];
    }
    assert_eq!(emitted, 96);
    assert!(production.carry[0][method_index(&rules, "milking")][cow_milk].is_zero());
}

#[test]
fn milk_competition_uses_value_per_work_and_one_method_budget() {
    let rules = herd_rules();
    let first = date(769, 5, 1, 0);
    let (place, mut production) = fixture(
        &rules,
        &[("milking", 1)],
        &[("cattle", 10), ("sheep", 40)],
        1,
        first,
    );
    let (cow, sheep) = (good(&rules, "cow_milk"), good(&rules, "sheep_milk"));
    let mut total = vec![0; rules.goods.len()];
    let mi = method_index(&rules, "milking");
    for d in 1..=31 {
        add_stock(
            &mut total,
            &step(&rules, &place, &mut production, date(769, 5, d, 0)),
        )
        .unwrap();
        if d == 1 {
            assert_eq!(total[sheep], 4);
            assert_eq!(production.carry[0][mi][sheep], ratio(20, 31));
            assert_eq!(total[cow], 0);
            assert_eq!(production.carry[0][mi][cow], ratio(13, 62));
        }
    }
    assert_eq!((total[sheep], total[cow]), (144, 6));
    assert!(production.carry[0][mi][sheep].is_zero());
    assert_eq!(production.carry[0][mi][cow], ratio(1, 2));
    assert!(production.work[0][mi].is_zero());
}

#[test]
fn milk_without_season_defaults_to_full_share() {
    let mut rules = herd_rules();
    let recipe = &mut method_mut(&mut rules, "milking").recipes[0];
    recipe.season = None;
    recipe.outputs_milli = BTreeMap::from([("cow_milk".into(), 3100)]);
    let first = date(769, 10, 1, 0);
    let (place, mut production) = fixture(&rules, &[("milking", 1)], &[("cattle", 10)], 2, first);
    let cow = good(&rules, "cow_milk");
    let total: u64 = (1..=31)
        .map(|d| step(&rules, &place, &mut production, date(769, 10, d, 0))[cow])
        .sum();
    assert_eq!(total, 31);
    assert!(production.carry[0][method_index(&rules, "milking")][cow].is_zero());
}

#[test]
fn culture_and_closed_milk_season_leave_work_untouched() {
    let mut rules = herd_rules();
    let culture = rules
        .peoples
        .cultures
        .iter_mut()
        .find(|c| c.id == "ulaid")
        .unwrap();
    culture.milked_species = Some(vec!["sheep".into()]);
    rules.seasons.get_mut("sheep_milk").unwrap()[4] = 0;
    let day = date(769, 5, 1, 0);
    let (place, mut production) = fixture(
        &rules,
        &[("milking", 1)],
        &[("cattle", 10), ("sheep", 40)],
        1,
        day,
    );
    assert_eq!(
        step(&rules, &place, &mut production, day),
        vec![0; rules.goods.len()]
    );
    let mi = method_index(&rules, "milking");
    assert_eq!(production.work[0][mi], ratio(1, 1));
    assert!(production.carry[0][mi].iter().all(ExactRatio::is_zero));
}

#[test]
fn milk_heads_are_shared_across_methods_and_reset_daily() {
    let mut rules = herd_rules();
    let cattle_milk = method_mut(&mut rules, "milking").recipes[0].clone();
    method_mut(&mut rules, "butchering").recipes = vec![cattle_milk.clone()];
    method_mut(&mut rules, "milking").recipes = vec![cattle_milk];
    let first = date(769, 10, 1, 0);
    let (place, mut production) = fixture(
        &rules,
        &[("butchering", 1), ("milking", 1)],
        &[("cattle", 10)],
        2,
        first,
    );
    let first_method = method_index(&rules, "butchering");
    let second_method = method_index(&rules, "milking");
    let cow = good(&rules, "cow_milk");
    for d in 1..=2 {
        let output = step(&rules, &place, &mut production, date(769, 10, d, 0));
        assert_eq!(output[cow], 3);
        assert_eq!(production.work[0][first_method], ratio(7, 31));
        assert_eq!(production.work[0][second_method], ratio(1, 1));
        assert_eq!(
            production.carry[0][first_method][cow],
            ratio(3 * u128::from(d), 31)
        );
        assert!(production.carry[0][second_method][cow].is_zero());
    }
}

#[test]
fn shearing_drains_full_or_work_limited_fleece() {
    let rules = herd_rules();
    let day = date(769, 6, 1, 0);
    let mi = method_index(&rules, "shearing");
    let sheep = species(&rules, "sheep");
    let wool = good(&rules, "wool");
    for (heads, staffed, emitted, carry, remaining_fleece, remaining_work) in [
        (1, 2, 1, ratio(1, 2), 0, ratio(39, 20)),
        (60, 1, 30, ExactRatio::ZERO, 480_000, ExactRatio::ZERO),
    ] {
        let (place, mut production) = fixture(
            &rules,
            &[("shearing", 1)],
            &[("sheep", heads)],
            staffed,
            day,
        );
        production.herds[0].fleece[sheep] = heads * 12_000;
        let output = step(&rules, &place, &mut production, day);
        assert_eq!(output[wool], emitted);
        assert_eq!(production.carry[0][mi][wool], carry);
        assert_eq!(production.herds[0].fleece[sheep], remaining_fleece);
        assert_eq!(production.work[0][mi], remaining_work);
    }
}

#[test]
fn first_day_fleece_and_month_boundaries() {
    let rules = herd_rules();
    let first = calendar::window(date(770, 6, 1, 0)).unwrap()[0];
    let (place, mut production) = fixture(&rules, &[("shearing", 1)], &[("sheep", 1)], 0, first);
    let sheep = species(&rules, "sheep");
    assert_eq!(production.herds[0].fleece[sheep], 11_000);
    step(&rules, &place, &mut production, first);
    assert_eq!(production.herds[0].fleece[sheep], 11_000);
    production
        .advance_month(&rules, date(769, 7, 1, 0))
        .unwrap();
    assert_eq!(production.herds[0].fleece[sheep], 0);
    production
        .advance_month(&rules, date(769, 8, 1, 0))
        .unwrap();
    assert_eq!(production.herds[0].fleece[sheep], 1000);
    production.herds[0].fleece[sheep] = 11_500;
    production
        .advance_month(&rules, date(769, 9, 1, 0))
        .unwrap();
    assert_eq!(production.herds[0].fleece[sheep], 12_000);
}

#[test]
fn closed_shearing_season_preserves_fleece_and_work() {
    let mut rules = herd_rules();
    rules.seasons.insert("closed_shearing".into(), vec![0; 12]);
    method_mut(&mut rules, "shearing").recipes[0].season = Some("closed_shearing".into());
    let day = date(769, 6, 1, 0);
    let (place, mut production) = fixture(&rules, &[("shearing", 1)], &[("sheep", 1)], 2, day);
    assert_eq!(
        step(&rules, &place, &mut production, day),
        vec![0; rules.goods.len()]
    );
    assert_eq!(production.herds[0].fleece[species(&rules, "sheep")], 11_000);
    assert_eq!(
        production.work[0][method_index(&rules, "shearing")],
        ratio(2, 1)
    );
}

#[test]
fn one_carcass_spans_two_days_and_commits_only_one_head() {
    let mut rules = herd_rules();
    let pork = good(&rules, "pork");
    // Its value must exceed the animal's price independently of the small yield.
    rules.goods[pork].base_price = 100;
    let recipe = &mut method_mut(&mut rules, "butchering").recipes[1];
    recipe.work_milli = 2000;
    recipe.outputs_milli = BTreeMap::from([("pork".into(), 10_000)]);
    let recipe = recipe.clone();
    method_mut(&mut rules, "butchering").recipes = vec![recipe];
    let day = date(769, 5, 1, 0);
    let (_, mut production) = fixture(&rules, &[("butchering", 1)], &[("pigs", 10)], 1, day);
    let pigs = species(&rules, "pigs");
    let mi = method_index(&rules, "butchering");
    let method = &rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[mi];
    let herd = &mut production.herds[0];
    herd.offtake[pigs] = ratio(3, 1);
    // Drive the recipe step with one work-day on each day, holding off-take
    // accrual apart from the carcass recurrence.
    for d in 1..=2 {
        let context = HerdMethod {
            rules: &rules,
            method,
            culture: Some("ulaid"),
            date: date(769, 5, d, 0),
        };
        let mut output = vec![ExactRatio::ZERO; rules.goods.len()];
        let mut work = ratio(1, 1);
        herd.run(&context, mi, &mut work, &mut output).unwrap();
        assert_eq!(output[pork], ratio(5, 1));
        assert_eq!(herd.offtake[pigs], ratio(2, 1));
        assert!(work.is_zero());
        assert_eq!(herd.carcasses[mi].is_some(), d == 1);
    }
}

#[test]
fn equal_slaughter_value_uses_recipe_declaration_order() {
    let mut rules = herd_rules();
    let recipes = &mut method_mut(&mut rules, "butchering").recipes;
    recipes.truncate(2);
    recipes.swap(0, 1);
    for recipe in recipes {
        recipe.work_milli = 1000;
        recipe.outputs_milli = BTreeMap::from([("pork".into(), 1_000_000)]);
    }
    let day = date(769, 5, 1, 0);
    let (place, mut production) = fixture(
        &rules,
        &[("butchering", 1)],
        &[("cattle", 100), ("pigs", 100)],
        1,
        day,
    );
    let cattle = species(&rules, "cattle");
    let pigs = species(&rules, "pigs");
    for s in [cattle, pigs] {
        let herd = &mut rules.herd_species[s];
        herd.births_pm_year = herd.deaths_pm_year + 1000;
        production.herds[0].offtake[s] = ratio(2, 1);
    }
    step(&rules, &place, &mut production, day);
    assert_eq!(
        production.herds[0].offtake[cattle],
        ratio(2, 1) + ratio(100, 365)
    );
    assert_eq!(
        production.herds[0].offtake[pigs],
        ratio(1, 1) + ratio(100, 365)
    );
}

#[test]
fn shipped_slaughter_prices_and_culture_gate() {
    let mut rules = herd_rules();
    let day = date(769, 5, 1, 0);
    let (place, mut production) = fixture(
        &rules,
        &[("butchering", 1)],
        &[("cattle", 100), ("pigs", 100), ("sheep", 100)],
        2,
        day,
    );
    for animal in ["cattle", "pigs", "sheep"] {
        let s = species(&rules, animal);
        production.herds[0].offtake[s] = ratio(1, 1);
    }
    let output = step(&rules, &place, &mut production, day);
    assert_eq!(output[good(&rules, "beef")], 220);
    assert_eq!(output[good(&rules, "hides")], 1);
    assert_eq!(output[good(&rules, "tallow")], 12);
    assert_eq!(output[good(&rules, "bone")], 100);
    assert_eq!(output[good(&rules, "sheepskins")], 0);
    assert_eq!(output[good(&rules, "pork")], 0);
    assert_eq!(output[good(&rules, "mutton")], 0);
    for animal in ["cattle", "pigs", "sheep"] {
        let s = species(&rules, animal);
        let herd = &rules.herd_species[s];
        let accrued = ratio(
            u128::from(herd.births_pm_year - herd.deaths_pm_year) * 100,
            365_000,
        );
        assert_eq!(
            production.herds[0].offtake[s],
            ExactRatio::from(u64::from(animal != "cattle")) + accrued
        );
    }
    let culture = rules
        .peoples
        .cultures
        .iter_mut()
        .find(|c| c.id == "ulaid")
        .unwrap();
    culture.eaten_species = Some(Vec::new());
    production.herds[0].offtake[species(&rules, "pigs")] = ratio(1, 1);
    let output = step(&rules, &place, &mut production, date(769, 5, 2, 0));
    assert_eq!(output, vec![0; rules.goods.len()]);
    assert_eq!(
        production.work[0][method_index(&rules, "butchering")],
        ratio(2, 1)
    );
}

#[test]
fn sustainable_offtake_accrues_exactly_and_is_capped() {
    let rules = herd_rules();
    let first = date(769, 1, 1, 0);
    let (_, mut production) = fixture(&rules, &[("shearing", 1)], &[("sheep", 100)], 0, first);
    let sheep = species(&rules, "sheep");
    let herd = &mut production.herds[0];
    herd.begin_day(&rules, first);
    assert_eq!(herd.offtake[sheep], ratio(72, 365));
    for _ in 1..365 {
        herd.begin_day(&rules, first);
    }
    assert_eq!(herd.offtake[sheep], ratio(72, 1));
    herd.begin_day(&rules, first);
    assert_eq!(herd.offtake[sheep], ratio(72, 1));
}
