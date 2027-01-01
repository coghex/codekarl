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

/// The same with an idle level of pasture, so that the animals have grass and nobody works more or less for it.
fn grazed(
    rules: &Rules,
    methods: &[(&str, u32)],
    heads: &[(&str, u64)],
    staffed: u64,
    first_day: Date,
) -> (PlaceState, Production) {
    let levels = [methods, &[("cattle_herding", 1)]].concat();
    let (mut place, _) = fixture(rules, &levels, heads, staffed, first_day);
    let herding = method_index(rules, "cattle_herding");
    for record in &mut place.buildings[0].level_records {
        record.paused |= record.method as usize == herding;
    }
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
    let (place, mut production) = grazed(&rules, &[("milking", 1)], &[("cattle", 10)], 2, first);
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
    let (place, mut production) = grazed(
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
    let (place, mut production) = grazed(&rules, &[("milking", 1)], &[("cattle", 10)], 2, first);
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

#[test]
fn ck886_a_start_spends_one_credit_and_leaves_the_flock_across_a_month() {
    let mut rules = herd_rules();
    let mutton = good(&rules, "mutton");
    rules.goods[mutton].base_price = 100;
    let first = date(769, 7, 29, 0);
    let (place, mut production) = fixture(
        &rules,
        &[("sheep_herding", 1), ("butchering", 1)],
        &[("sheep", 100)],
        4,
        first,
    );
    let sheep = species(&rules, "sheep");
    for (day, credit) in [
        (date(769, 7, 29, 0), 72),
        (date(769, 7, 30, 0), 144),
        (date(769, 7, 31, 0), 216),
        (date(769, 8, 1, 0), 288),
        (date(769, 8, 2, 0), 360),
        (date(769, 8, 3, 0), 67),
        (date(769, 8, 4, 0), 139),
    ] {
        let output = step(&rules, &place, &mut production, day);
        assert_eq!(output[mutton], if credit == 67 { 34 } else { 0 });
        assert_eq!(production.herds[0].offtake[sheep], ratio(credit, 365));
        assert_eq!(production.herds[0].heads()[sheep], 100);
    }
}

#[test]
fn ck886_credit_follows_the_condition_and_the_heads_left() {
    let rules = herd_rules();
    let first = date(769, 1, 1, 0);
    let sheep = species(&rules, "sheep");
    let begun = |heads, points, credit| {
        let (_, mut production) = fixture(&rules, &[], &[("sheep", heads)], 0, first);
        let herd = &mut production.herds[0];
        let condition = crate::herd_condition::Condition {
            points,
            ..Default::default()
        };
        herd.conditions.set(sheep, condition);
        herd.offtake[sheep] = credit;
        herd.begin_day(&rules, first);
        herd.offtake[sheep].clone()
    };
    assert_eq!(begun(100, 500_000, ExactRatio::ZERO), ratio(12, 365));
    assert_eq!(begun(100, 500_000, ratio(50, 1)), ratio(12, 1));
    assert_eq!(begun(99, 1_000_000, ratio(80, 1)), ratio(7128, 100));
    // Fewer births than deaths add nothing, and take nothing either.
    assert_eq!(begun(100, 300_000, ExactRatio::ZERO), ExactRatio::ZERO);
}

#[test]
fn ck886_hunger_takes_replayed_animals_and_leaves_the_authored_herd() {
    let rules = herd_rules();
    let first = date(769, 5, 1, 0);
    // A hundred cattle have the ground of twenty-five, and the pigs have none that feeds a pig in June but the same pasture.
    let herds = [("cattle", 100)];
    let methods = [("cattle_herding", 1), ("milking", 1)];
    let (mut place, mut production) = fixture(&rules, &methods, &herds, 6, first);
    let cattle = species(&rules, "cattle");
    let mut standing = Vec::new();
    let mut day = first;
    for number in 0..60 {
        day = date(769, 5 + number / 31, 1 + number % 31, 0);
        if day.month == 6 && day.day > 30 {
            break;
        }
        step(&rules, &place, &mut production, day);
        standing.push(production.herds[0].heads()[cattle]);
    }
    // A quarter fed, they lose 17.5 points a day: from the forty-third day they starve.
    assert_eq!(standing[41], 100);
    assert!(standing[45] < 100, "{standing:?}");
    let left = production.herds[0].heads()[cattle];
    assert!(left > 0);
    let condition = production.herds[0].conditions.of(cattle);
    assert_eq!(condition.fed_on, crate::herd_condition::day_number(day));
    assert!(production.hand_over(&rules, &mut place).is_empty());
    let begun = place.buildings[0].recipe_state.conditions.of(cattle);
    assert_eq!(
        (begun.points, begun.starving),
        (condition.points, condition.starving)
    );
    assert_eq!((begun.starved, place.buildings[0].herds[cattle]), (0, 100));
    // A start before or after that day's noon can be saved at once, for it has fed nobody yet.
    let last = crate::herd_condition::day_number(day);
    assert!(begun.valid_at_home(100, last) && begun.valid_at_home(100, last + 1));

    // Without any ground they are all gone in forty days. The opening's herd then begins healthy, and the record says so.
    let (mut place, mut production) =
        fixture(&rules, &[("milking", 1)], &[("cattle", 10)], 2, first);
    for number in 0..40 {
        let day = date(769, 5 + number / 31, 1 + number % 31, 0);
        step(&rules, &place, &mut production, day);
    }
    assert_eq!(production.herds[0].heads()[cattle], 0);
    assert!(production.herds[0].offtake[cattle].is_zero());
    let lines = production.hand_over(&rules, &mut place);
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].contains("cattle of farm 0 starved in the year before"),
        "{lines:?}"
    );
    let begun = place.buildings[0].recipe_state.conditions.of(cattle);
    let healthy = crate::herd_condition::Condition {
        new_here: true,
        ..Default::default()
    };
    assert_eq!((begun, place.buildings[0].herds[cattle]), (healthy, 10));
}

#[test]
fn ck886_a_thin_replayed_herd_gives_no_milk_and_fewer_cows_give_less_later() {
    let mut rules = herd_rules();
    rules.grazing_pm = vec![0; 12];
    let (cattle, milk) = (species(&rules, "cattle"), good(&rules, "cow_milk"));
    let first = date(769, 6, 10, 0);
    let open = |heads| fixture(&rules, &[("milking", 1)], &[("cattle", heads)], 4, first);
    let yield_of = |place: &PlaceState, production: &mut Production| {
        let standing = crate::herd_condition::Condition {
            points: 700_000,
            ..Default::default()
        };
        production.herds[0].conditions.set(cattle, standing);
        (11..18)
            .map(|day| step(&rules, place, production, date(769, 6, day, 0))[milk])
            .sum::<u64>()
    };
    let (place, mut production) = open(20);
    let weak = crate::herd_condition::Condition {
        points: 200_000,
        starving: 1_250_000,
        ..Default::default()
    };
    production.herds[0].conditions.set(cattle, weak);
    let output = step(&rules, &place, &mut production, first);
    assert_eq!((output[milk], production.herds[0].heads()[cattle]), (0, 19));
    let fewer = yield_of(&place, &mut production);
    let [same, more] = [19, 20].map(|heads| {
        let (place, mut production) = open(heads);
        yield_of(&place, &mut production)
    });
    assert!(fewer > 0);
    assert_eq!(fewer, same);
    assert!(more > fewer, "{more} {fewer}");
}

#[test]
fn ck886_a_carcass_in_hand_is_finished_when_the_last_animal_has_starved() {
    let mut rules = herd_rules();
    rules.grazing_pm = vec![0; 12];
    let pork = good(&rules, "pork");
    rules.goods[pork].base_price = 100;
    let recipe = method_mut(&mut rules, "butchering")
        .recipes
        .iter_mut()
        .find(|recipe| matches!(&recipe.input, crate::RecipeInput::Butcher(s) if s == "pigs"))
        .unwrap();
    recipe.outputs_milli = BTreeMap::from([("pork".into(), 10_000)]);
    recipe.work_milli = 2000;
    let recipe = recipe.clone();
    method_mut(&mut rules, "butchering").recipes = vec![recipe];
    let first = date(769, 5, 1, 0);
    let (place, mut production) = fixture(&rules, &[("butchering", 1)], &[("pigs", 10)], 1, first);
    let pigs = species(&rules, "pigs");
    production.herds[0].offtake[pigs] = ratio(3, 1);
    assert_eq!(step(&rules, &place, &mut production, first)[pork], 5);
    let mi = method_index(&rules, "butchering");
    assert!(production.herds[0].carcasses[mi].is_some());
    let spent = crate::herd_condition::Condition {
        points: 20_000,
        ..Default::default()
    };
    production.herds[0].conditions.set(pigs, spent);
    let made = [2, 3].map(|day| step(&rules, &place, &mut production, date(769, 5, day, 0))[pork]);
    assert_eq!(made, [5, 0]);
    assert_eq!(production.herds[0].heads()[pigs], 0);
    assert!(production.herds[0].carcasses[mi].is_none());
    assert!(production.herds[0].offtake[pigs].is_zero());
}

#[test]
fn ck880_replayed_animals_use_no_more_common_ground_than_their_part() {
    let rules = herd_rules();
    let first = date(769, 5, 1, 0);
    let cattle = species(&rules, "cattle");
    let (place, mut production) = fixture(&rules, &[], &[("cattle", 100)], 0, first);
    // Common ground for forty on each day of May, and for none afterwards.
    let mut found = vec![ExactRatio::ZERO; rules.herd_species.len()];
    found[cattle] = ratio(40, 1);
    let mut year = vec![Vec::new(); 12];
    year[4] = vec![found];
    production.graze_common(&year);
    let meal = |production: &Production| {
        let condition = production.herds[0].conditions.of(cattle);
        (condition.fed_pm, condition.common_pm)
    };
    step(&rules, &place, &mut production, first);
    assert_eq!(meal(&production), (400, 400));
    step(&rules, &place, &mut production, date(769, 6, 1, 0));
    assert_eq!(meal(&production), (0, 0));
}

#[test]
fn ck887_the_year_before_feeds_its_herds_from_the_stores_and_hands_over_what_lies_open() {
    let rules = herd_rules();
    let start = date(768, 10, 9, 12);
    let hay = good(&rules, "hay");
    let cattle = species(&rules, "cattle");
    // Ten cattle without any ground eat 62.5 kg of hay a day, which is two and a half trusses.
    let (mut place, _) = fixture(&rules, &[], &[("cattle", 10)], 1, start);
    place.buildings[0].stock[hay] = 1000;
    let ledger = replay_place(&rules, &mut place, &land(1000), 530_000, start).unwrap();
    let eaten = ledger.feed_opened[hay];
    assert!((915..=916).contains(&eaten), "{eaten}");
    let left = place.buildings[0].stock[hay];
    assert_eq!(left, 1000 - eaten - ledger.physical_loss[hay]);
    let state = &place.buildings[0].recipe_state;
    let condition = state.conditions.of(cattle);
    assert_eq!((condition.fed_pm, condition.stored_pm), (1000, 1000));
    assert_eq!(condition.points, 1_000_000);
    assert!(stored_feed::valid_in(
        &rules,
        place.pops.len(),
        &place.buildings[0]
    ));

    // With hay for forty days they live, and without any they are gone.
    for (trusses, some) in [(100, true), (0, false)] {
        let (place, mut production) = fixture(&rules, &[], &[("cattle", 10)], 1, start);
        let mut place = place;
        place.buildings[0].stock[hay] = trusses;
        let households = Households::new(&rules, &place).unwrap();
        let mut make = MonthMake::new(&rules, &place).unwrap();
        let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
        for number in 0..40 {
            let day = date(769, 5 + number / 31, 1 + number % 31, 0);
            let books = (&households, &mut make);
            feed_herds(
                &rules,
                &mut place,
                (day, 0),
                &mut production,
                books,
                &mut ledger,
            )
            .unwrap();
            step(&rules, &place, &mut production, day);
        }
        assert_eq!(production.herds[0].heads()[cattle] == 10, some);
        assert_eq!(ledger.feed_opened[hay], trusses);
        assert_eq!(place.buildings[0].stock[hay], 0);
        assert!(place.buildings[0].recipe_state.open_feed.is_empty());
        assert!(place.buildings[0].recipe_state.fed_units.is_empty());
    }
}
