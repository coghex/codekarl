//! B. What is asked for.

use std::collections::BTreeMap;

use super::common::{Table, add_workshop, good, handoff, ok, place, recipe_of, rules, state};
use crate::{RecipeInput, Rules};

/// The shipped brushwood supplies fuel, as the rules of the game say; the fixtures turn it off.
fn with_brushwood_fuel(rules: &mut Rules) {
    rules
        .goods
        .iter_mut()
        .find(|item| item.id == "brushwood")
        .unwrap()
        .supplies
        .insert("fuel".to_owned(), 250);
}

fn tools_only(rules: &mut Rules, input: RecipeInput, batches: u64) {
    recipe_of(rules, input, 1000, 1, batches);
}

/// A pop of 10 people holding 87 of its 92 sea salt, and a maker `hours` away that may send plenty: what the pop holds after, and the
/// report.
fn salt_run(hours: u64) -> (u64, crate::opening::imports::ImportReport) {
    let rules = rules();
    let salt = good(&rules, "sea_salt");
    let mut home = place(&rules, "home", 6, 4);
    home.pops[0].stock[salt] = 87;
    let maker = place(&rules, "maker", 6, 4);
    let mut world = state(vec![home, maker]);
    let made = handoff(&rules, &world, &[("maker", "sea_salt", 9, 1000)]);
    let report = ok(
        &rules,
        &mut world,
        &made,
        &mut Table::new(&[("home", "maker", hours)]),
    );
    (world.places[0].pops[0].stock[salt], report)
}

#[test]
fn salt_asks_for_the_five_a_pop_lacks_of_its_year() {
    let (held, report) = salt_run(0);
    assert_eq!(held, 92);
    assert_eq!(report.goods[good(&rules(), "sea_salt")], (5, 1));
    // At 71 hours the nearness is 13 per-mille, so the 92 of the year give 1 and not the 5 that lack.
    assert_eq!(salt_run(71).0, 88);
}

#[test]
fn a_building_is_asked_for_one_member_at_a_time_and_the_ones_it_cannot_get_are_passed_over() {
    for (fuel, expected) in [("hardwood", 10), ("peat", 15), ("brushwood", 40)] {
        let mut rules = rules();
        with_brushwood_fuel(&mut rules);
        tools_only(&mut rules, RecipeInput::Class("fuel".to_owned()), 100);
        let mut home = place(&rules, "home", 6, 4);
        let works = add_workshop(&rules, &mut home);
        home.buildings[works].stock[good(&rules, "hardwood")] = 90;
        let maker = place(&rules, "maker", 6, 4);
        let mut state = state(vec![home, maker]);
        let handoff = handoff(&rules, &state, &[("maker", fuel, 1_000_000, 1_000_000)]);
        ok(
            &rules,
            &mut state,
            &handoff,
            &mut Table::new(&[("home", "maker", 0)]),
        );
        let held = state.places[0].buildings[works].stock[good(&rules, fuel)];
        let before = if fuel == "hardwood" { 90 } else { 0 };
        assert_eq!(held - before, expected, "{fuel}");
    }
}

#[test]
fn pooled_fuel_partly_met_asks_for_the_next_fuel_for_what_is_left() {
    let mut rules = rules();
    let hardwood = good(&rules, "hardwood");
    let peat = good(&rules, "peat");
    // Hardwood is the cheaper heat per unit supplied, peat the next.
    rules.goods[hardwood].base_price = 5;
    let mut home = place(&rules, "home", 6, 4);
    let target = {
        let pop = &home.pops[0];
        crate::fuel::fuel_year_target(&rules, &home, pop).unwrap()
            + crate::fuel::comfort_target(&rules, &home, pop).unwrap()
    };
    assert!(target > 10_000);
    home.pops[0].consumption.hearth_milli = u64::try_from(target - 10_000).unwrap();
    let wood = place(&rules, "wood", 6, 4);
    let bog = place(&rules, "bog", 6, 4);
    let mut state = state(vec![home, wood, bog]);
    let handoff = handoff(
        &rules,
        &state,
        &[("wood", "hardwood", 10, 6), ("bog", "peat", 10, 1_000_000)],
    );
    let table = &mut Table::new(&[("home", "wood", 0), ("home", "bog", 0)]);
    let report = ok(&rules, &mut state, &handoff, table);
    // 6 hardwood is 6,000 milliheat; the 4,000 left are 6 peat at 700 a unit.
    assert_eq!(state.places[0].pops[0].stock[hardwood], 6);
    assert_eq!(state.places[0].pops[0].stock[peat], 6);
    assert_eq!(report.goods[hardwood], (6, 1));
}

/// A wright whose costs are all zero but wood, and the walk of its purposes: `(class, target)`.
fn structural(cost: &crate::BuildingCost) -> (Rules, crate::PlaceState, usize) {
    let mut rules = rules();
    tools_only(&mut rules, RecipeInput::Good("oats".to_owned()), 1);
    for costs in rules.building_costs.values_mut() {
        for item in costs.values_mut() {
            *item = cost.clone();
        }
    }
    let mut home = place(&rules, "home", 6, 4);
    let works = add_workshop(&rules, &mut home);
    (rules, home, works)
}

fn walked_target(
    rules: &Rules,
    home: &crate::PlaceState,
    works: usize,
    class: &str,
) -> (ck_sim::exact_ratio::ExactRatio, Vec<String>) {
    let prices: Vec<u64> = rules
        .goods
        .iter()
        .map(|item| item.base_price * 1000)
        .collect();
    let walked = crate::supply::walk_purposes(
        rules,
        &home.buildings[works],
        home.supply_year,
        &prices,
        &home.buildings[works].stock,
    )
    .unwrap();
    let found = walked
        .iter()
        .find(|item| matches!(&item.purpose.input, crate::supply::Input::BuildingClass(id) if id == class))
        .unwrap_or_else(|| panic!("no {class} purpose"));
    (
        found.purpose.target.clone(),
        found
            .members
            .iter()
            .map(|(member, _)| rules.goods[*member].id.clone())
            .collect(),
    )
}

#[test]
fn a_structural_wood_purpose_short_ten_effective_units_receives_ten_brushwood() {
    let cost = crate::BuildingCost {
        wood: 10_000,
        work_days: 1,
        ..crate::BuildingCost::default()
    };
    let (rules, mut home, works) = structural(&cost);
    let (target, members) = walked_target(&rules, &home, works, "wood");
    assert!(members.contains(&"brushwood".to_owned()));
    // Three loads of hardwood stand for ten faggots, by their weight (CK-825), and ten more are missing.
    let whole = u64::try_from(target.ceil().to_integer()).unwrap();
    let faggots = whole.checked_sub(20).unwrap();
    home.buildings[works].stock[good(&rules, "hardwood")] = 3;
    home.buildings[works].stock[good(&rules, "brushwood")] = faggots;
    let maker = place(&rules, "maker", 6, 4);
    let mut state = state(vec![home, maker]);
    let handoff = handoff(&rules, &state, &[("maker", "brushwood", 1000, 1000)]);
    ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    assert_eq!(
        state.places[0].buildings[works].stock[good(&rules, "brushwood")],
        faggots + 10
    );
}

#[test]
fn the_members_of_cut_stone_and_lime_purposes_include_those_goods() {
    let cost = crate::BuildingCost {
        cut_stone: 5,
        lime: 5,
        work_days: 1,
        ..crate::BuildingCost::default()
    };
    let (rules, home, works) = structural(&cost);
    for class in ["cut_stone", "lime"] {
        let (target, members) = walked_target(&rules, &home, works, class);
        assert!(target > ck_sim::exact_ratio::ExactRatio::ZERO, "{class}");
        assert!(members.contains(&class.to_owned()), "{class}: {members:?}");
    }
}

#[test]
fn a_purpose_that_hemp_or_linen_can_serve_takes_the_cheaper_first_and_the_other_for_the_rest() {
    // (hemp offered at most, linen offered at most) -> (hemp received, linen received)
    for (hemp, linen, expected) in [(100, 0, (10, 0)), (0, 100, (0, 10)), (4, 100, (4, 6))] {
        let mut rules = rules();
        tools_only(&mut rules, RecipeInput::Class("cordage".to_owned()), 20);
        let mut home = place(&rules, "home", 6, 4);
        let works = add_workshop(&rules, &mut home);
        // The workshop holds 10 of the 20 the year wants.
        home.buildings[works].stock[good(&rules, "hemp")] = 10;
        let mut state = state(vec![
            home,
            place(&rules, "hempen", 6, 4),
            place(&rules, "flaxen", 6, 4),
        ]);
        let mut makers = Vec::new();
        if hemp > 0 {
            makers.push(("hempen", "hemp", 1000, hemp));
        }
        if linen > 0 {
            makers.push(("flaxen", "linen", 1000, linen));
        }
        let handoff = handoff(&rules, &state, &makers);
        let table = &mut Table::new(&[("home", "hempen", 0), ("home", "flaxen", 0)]);
        ok(&rules, &mut state, &handoff, table);
        let stock = &state.places[0].buildings[works].stock;
        let got = (
            stock[good(&rules, "hemp")] - 10,
            stock[good(&rules, "linen")],
        );
        assert_eq!(got, expected, "hemp {hemp} linen {linen}");
    }
}

/// A workshop of one recipe that asks for the fish class twice, so that two purposes share the stock of one perishable good.
fn two_fish_purposes() -> (Rules, crate::PlaceState, usize) {
    let mut rules = rules();
    recipe_of(
        &mut rules,
        RecipeInput::Class("fish".to_owned()),
        1000,
        1,
        365,
    );
    let recipe = &mut rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "wright")
        .unwrap()
        .methods[0]
        .recipes[0];
    recipe.extra_inputs.push(crate::RecipeIngredient {
        input: RecipeInput::Class("fish".to_owned()),
        quantity: crate::ProductionRatio {
            numerator: 1000,
            denominator: 1,
        },
    });
    let mut home = place(&rules, "home", 6, 4);
    // The pop has all the fish it wants, so that it asks for none.
    ck_economy_consumption::fixtures::spare(&rules, &mut home, 0, "white_fish", 0);
    let works = add_workshop(&rules, &mut home);
    (rules, home, works)
}

#[test]
fn a_second_purpose_with_nothing_assigned_is_allowed_by_its_own_holdings_and_not_the_stock() {
    let (rules, mut home, works) = two_fish_purposes();
    let fish = good(&rules, "white_fish");
    // The first purpose claims these two units. Fish keep two days, a day's use is one: the first is allowed none more and the second,
    // which holds none of its own, two.
    home.buildings[works].stock[fish] = 2;
    let maker = place(&rules, "maker", 6, 4);
    let mut state = state(vec![home, maker]);
    let handoff = handoff(&rules, &state, &[("maker", "white_fish", 1000, 1000)]);
    ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    assert_eq!(state.places[0].buildings[works].stock[fish], 4);
}

#[test]
fn perishable_members_share_the_days_a_purpose_may_hold_and_slow_ones_are_not_capped() {
    for brushwood_ppm in [0, 141] {
        let mut rules = rules();
        with_brushwood_fuel(&mut rules);
        tools_only(&mut rules, RecipeInput::Class("fuel".to_owned()), 365);
        // Three fuels ranked hardwood, peat, brushwood; the first two keep two days, the last a year or more.
        let prices = BTreeMap::from([("hardwood", 1), ("peat", 100), ("brushwood", 50)]);
        for item in &mut rules.goods {
            if let Some(price) = prices.get(item.id.as_str()) {
                item.base_price = *price;
            }
            if item.id == "hardwood" || item.id == "peat" {
                item.spoil_ppm = 300_000;
            }
            if item.id == "brushwood" {
                item.spoil_ppm = brushwood_ppm;
            }
        }
        let mut home = place(&rules, "home", 6, 4);
        let works = add_workshop(&rules, &mut home);
        let mut state = state(vec![home, place(&rules, "maker", 6, 4)]);
        let all = [
            ("maker", "hardwood", 1, 1_000_000),
            ("maker", "peat", 1, 1_000_000),
            ("maker", "brushwood", 1, 1_000_000),
        ];
        let mut handoff = handoff(&rules, &state, &all[..1]);
        for (_, id, gross, surplus) in &all {
            handoff.places[1].gross_produced[good(&rules, id)] = *gross;
            handoff.places[1].export_surplus[good(&rules, id)] = *surplus;
        }
        ok(
            &rules,
            &mut state,
            &handoff,
            &mut Table::new(&[("home", "maker", 0)]),
        );
        let stock = &state.places[0].buildings[works].stock;
        // A day's use is one effective unit and two days keep: two hardwood are all the purpose may hold of what spoils, so no peat,
        // and the rest comes as brushwood.
        assert_eq!(stock[good(&rules, "hardwood")], 2, "{brushwood_ppm}");
        assert_eq!(stock[good(&rules, "peat")], 0, "{brushwood_ppm}");
        assert!(stock[good(&rules, "brushwood")] > 100, "{brushwood_ppm}");
    }
}

#[test]
fn a_member_that_delivers_part_of_a_shared_allowance_leaves_the_rest_to_the_next() {
    let mut rules = rules();
    tools_only(&mut rules, RecipeInput::Class("cordage".to_owned()), 365);
    // Hemp and linen each supply one effective unit and keep two days; a day's use is one unit, so the purpose may hold two.
    for item in &mut rules.goods {
        if item.id == "hemp" || item.id == "linen" {
            item.spoil_ppm = 300_000;
        }
    }
    let mut home = place(&rules, "home", 6, 4);
    let works = add_workshop(&rules, &mut home);
    let mut state = state(vec![
        home,
        place(&rules, "hempen", 6, 4),
        place(&rules, "flaxen", 6, 4),
    ]);
    // The first maker, hemp, can send only one unit: the first member delivers one effective unit, and the second is allowed one more.
    let handoff = handoff(
        &rules,
        &state,
        &[
            ("hempen", "hemp", 1000, 1),
            ("flaxen", "linen", 1000, 1_000_000),
        ],
    );
    let table = &mut Table::new(&[("home", "hempen", 0), ("home", "flaxen", 0)]);
    ok(&rules, &mut state, &handoff, table);
    let stock = &state.places[0].buildings[works].stock;
    assert_eq!(stock[good(&rules, "hemp")], 1);
    assert_eq!(stock[good(&rules, "linen")], 1);
}

/// The shipped farm with a curing alternative: the fish are cured with salt and wood, or the hole is dug with clay (CK-576).
fn curing_group() -> (Rules, crate::PlaceState, usize) {
    let mut rules = rules();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    let curing = farm
        .methods
        .iter_mut()
        .find(|method| method.id == "fish_curing")
        .unwrap();
    let mut alternative = curing.recipes[0].clone();
    alternative.input = RecipeInput::Good("clay".into());
    alternative.input_units = 1;
    alternative.input_denominator = 1000;
    alternative.extra_inputs.clear();
    curing.recipes.push(alternative);
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "fish_curing")
        .unwrap();
    let mut home = place(&rules, "home", 6, 4);
    home.supply_year = 769;
    let index = crate::fixtures::add_building(&rules, &mut home, "farm", 1);
    home.buildings[index].method_levels[method] = 1;
    crate::fixtures::sync_levels(&rules, &mut home.buildings[index]);
    (rules, home, index)
}

#[test]
fn the_grouped_planner_assigns_a_building_whose_method_has_alternatives() {
    let (rules, mut home, farm) = curing_group();
    // The farm holds a whole batch of the salting alternative, which the walk completes before the preferred one (clay) is asked for.
    for (id, held) in [("white_fish", 3), ("sea_salt", 1), ("hardwood", 1)] {
        home.buildings[farm].stock[good(&rules, id)] = held;
    }
    let maker = place(&rules, "maker", 6, 4);
    let mut state = state(vec![home, maker]);
    let handoff = handoff(&rules, &state, &[("maker", "clay", 1000, 1000)]);
    let report = ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    assert!(report.building_goods[good(&rules, "clay")].0 > 0);
}

#[test]
fn a_ticking_good_is_asked_for_against_the_larger_target() {
    let mut rules = rules();
    let herbs = good(&rules, "herbs");
    rules.goods[herbs].pop_limit_milli = 1_000_000_000;
    // No pop here wants herbs for comfort, so the trader's view has no target for them.
    for profile in rules.comfort_profiles.values_mut() {
        for goods in profile.values_mut() {
            goods.clear();
        }
    }
    // 2,083 people of a type that ticks a thousandth of a unit a day want 500 over 240 days.
    let mut home = place(&rules, "home", 1250, 833);
    let view = crate::swap::trader_view_with_taste(&rules, &home, 0, None).unwrap();
    assert!(view.target[herbs] < 500, "the view's own target is smaller");
    home.pops[0].stock[herbs] = u64::try_from(view.target[herbs]).unwrap();
    assert_eq!(
        crate::swap::trader_view_with_taste(&rules, &home, 0, None)
            .unwrap()
            .deficit[herbs],
        0
    );
    let maker = place(&rules, "maker", 6, 4);
    let mut state = state(vec![home, maker]);
    let handoff = handoff(&rules, &state, &[("maker", "herbs", 1000, 1000)]);
    ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    assert_eq!(state.places[0].pops[0].stock[herbs], 500);
}

#[test]
fn ck728_a_class_burned_daily_is_asked_for_once_as_its_wax_less_every_member_held() {
    let mut rules = rules();
    let (tallow, wax) = (good(&rules, "tallow"), good(&rules, "beeswax"));
    rules.goods[wax].pop_limit_milli = 1_000_000_000;
    // 625 monks burn five of light a day, 1,200 in 240 days: 240 pounds of wax. Tallow they hold counts.
    for (kind, held, given) in [
        ("clergy", 0, 240),
        ("clergy", 201, 200),
        ("clergy", 1200, 0),
        ("peasant", 0, 0),
    ] {
        let mut home = place(&rules, "home", 625, 0);
        home.pops[0].kind = kind.to_owned();
        home.pops[0].stock[tallow] = held;
        let maker = place(&rules, "maker", 6, 4);
        let mut state = state(vec![home, maker]);
        let handoff = handoff(&rules, &state, &[("maker", "beeswax", 1000, 1000)]);
        ok(
            &rules,
            &mut state,
            &handoff,
            &mut Table::new(&[("home", "maker", 0)]),
        );
        assert_eq!(state.places[0].pops[0].stock[wax], given, "{kind} {held}");
    }
}

#[test]
fn pooled_clothing_asks_the_dearest_per_person_day_first_and_stops_when_the_year_is_covered() {
    let mut rules = rules();
    rules.expedition.opening.target_days = 365;
    rules.expedition.opening.goods_days = 365;
    // Three adults wear 30 tenths a day: 10,950 a year. They hold 950 and one linen of 1,500: 8,500 short.
    let mut home = place(&rules, "home", 3, 0);
    home.pops[0].clothing_state.balance_tenths = 950;
    home.pops[0].stock[good(&rules, "linen")] = 1;
    let mut state = state(vec![
        home,
        place(&rules, "tanner", 6, 4),
        place(&rules, "weaver", 6, 4),
        place(&rules, "flaxen", 6, 4),
        place(&rules, "herder", 6, 4),
        place(&rules, "butcher", 6, 4),
        place(&rules, "grower", 6, 4),
    ]);
    let handoff = handoff(
        &rules,
        &state,
        &[
            ("tanner", "leather", 10, 10),
            ("weaver", "woollen_cloth", 1000, 1000),
            ("flaxen", "linen", 1000, 1000),
            ("herder", "wool", 1000, 1000),
            ("butcher", "hides", 1000, 1000),
            ("grower", "flax", 1000, 1000),
        ],
    );
    let table = &mut Table::new(&[
        ("home", "tanner", 0),
        ("home", "weaver", 0),
        ("home", "flaxen", 0),
        ("home", "herder", 0),
        ("home", "butcher", 0),
        ("home", "grower", 0),
    ]);
    ok(&rules, &mut state, &handoff, table);
    // Leather (800 a unit at price 25) ranks before woollen cloth (2,250 at 210) before linen (1,500 at 275): the ten leather leave
    // 500, one woollen cloth covers it, and no more linen is asked for. Nobody wears what the crafts work.
    let stock = &state.places[0].pops[0].stock;
    let held = ["leather", "woollen_cloth", "linen", "wool", "hides", "flax"];
    assert_eq!(held.map(|id| stock[good(&rules, id)]), [10, 1, 1, 0, 0, 0]);
}

/// Rules with the shipped class diet and sheep's milk the cheapest food: then the pop's buttermilk and cow's cheese, both of the
/// dairy class, draw on one another's holdings (found by a search over every food made cheapest, in this data; the shipped prices give
/// no pair in which a food asked for earlier changes the deficit of a later one).
fn class_diet() -> Rules {
    let mut rules = rules();
    let shipped = crate::fixtures::shipped();
    rules.diet_profiles = shipped.diet_profiles;
    rules.comfort_profiles = shipped.comfort_profiles;
    let milk = good(&rules, "sheep_milk");
    rules.goods[milk].base_price = 1;
    rules
}

#[test]
fn after_a_receipt_the_next_food_asks_against_the_new_holdings_and_not_the_starting_ones() {
    let rules = class_diet();
    let first = good(&rules, "buttermilk");
    let second = good(&rules, "cow_cheese");
    assert!(
        first < second,
        "the first food is asked for before the second"
    );
    let home = place(&rules, "home", 600, 400);
    let start = crate::swap::trader_view_with_taste(&rules, &home, 0, None).unwrap();
    // The first food is given whole: the pop's deficit of it.
    let given = u64::try_from(start.deficit[first]).unwrap();
    assert!(given > 0);
    let mut received = home.clone();
    received.pops[0].stock[first] = given;
    let changed = crate::swap::trader_view_with_taste(&rules, &received, 0, None).unwrap();
    assert_ne!(start.deficit[second], changed.deficit[second]);
    assert_ne!(start.target[second], changed.target[second]);
    // The first maker has just that many buttermilk to send; the second plenty of cow's cheese.
    let mut state = state(vec![home, place(&rules, "maker", 6, 4)]);
    let handoff = handoff(
        &rules,
        &state,
        &[
            ("maker", "buttermilk", 1000, given),
            ("maker", "cow_cheese", 1000, 1_000_000),
        ],
    );
    ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    let pop = &state.places[0].pops[0];
    assert_eq!(pop.stock[first], given);
    // A stale view would have asked for the starting deficit, and been given it.
    assert_eq!(u128::from(pop.stock[second]), changed.deficit[second]);
    assert_ne!(u128::from(pop.stock[second]), start.deficit[second]);
}

#[test]
fn trade_finalizes_cold_after_imports_and_looks_off_finalizes_without_imports() {
    let mut rules = rules();
    let peat = good(&rules, "peat");
    rules.vehicles.clear();
    let home = place(&rules, "home", 6, 4);
    let bog = place(&rules, "bog", 6, 4);
    let base = state(vec![home, bog]);
    let handoff = handoff(&rules, &base, &[("bog", "peat", 100, 100)]);
    let hours = BTreeMap::from([("home".into(), 100)]);
    let mut net = Table::new(&[("home", "bog", 0)]);
    let mut trade = base.clone();
    let report = crate::run_opening(
        &rules,
        &mut trade,
        &handoff,
        Some(&hours),
        1,
        42,
        &mut net,
        &mut (),
    )
    .unwrap();
    assert!(report.goods[peat].0 > 0);
    let pop = &trade.places[0].pops[0];
    let coverage = crate::initial_cold_coverage(&rules, pop, 100).unwrap();
    assert_eq!(pop.cold_state.cover_pm, coverage);
    assert_ne!(coverage, base.places[0].pops[0].cold_state.cover_pm);
    rules.expedition.looks = false;
    let mut alone = base.clone();
    let mut expected = base;
    expected.places[0].pops[0].stock[peat] = 3;
    alone.places[0].pops[0].stock[peat] = 3;
    let before = alone.clone();
    crate::finalize_opening_cold(&rules, &mut expected, Some(&hours)).unwrap();
    assert_eq!(
        crate::run_opening(
            &rules,
            &mut alone,
            &handoff,
            Some(&hours),
            1,
            42,
            &mut net,
            &mut ()
        )
        .unwrap(),
        crate::OpeningReport::default()
    );
    assert_eq!(alone, expected);
    assert_ne!(
        alone.places[0].pops[0].cold_state.cover_pm,
        before.places[0].pops[0].cold_state.cover_pm
    );
}

/// CK-697: a salt pan asks for no fuel of the homes, neither to burn nor for its containers, and a later home finds what it would.
#[test]
fn a_salt_pan_is_brought_no_wood() {
    let rules = rules();
    let wood = good(&rules, "hardwood");
    let brought = |pan: bool| {
        let mut shore = place(&rules, "shore", 6, 4);
        shore.supply_year = 769;
        shore.pops[0].stock[wood] = 100_000;
        let farm = crate::fixtures::add_building(&rules, &mut shore, "farm", 1);
        let methods = &rules
            .buildings
            .iter()
            .find(|building| building.id == "farm")
            .unwrap()
            .methods;
        let of = |id: &str| methods.iter().position(|method| method.id == id).unwrap();
        let method = of(if pan {
            "salt_boiling"
        } else {
            "shore_gathering"
        });
        shore.buildings[farm].method_levels[method] = 1;
        shore.buildings[farm]
            .level_records
            .push(crate::fixtures::level(
                0,
                u32::try_from(method).unwrap(),
                None,
                13,
            ));
        let mut state = state(vec![
            shore,
            place(&rules, "camp", 6, 4),
            place(&rules, "later", 6, 4),
        ]);
        let handoff = handoff(&rules, &state, &[("camp", "hardwood", 30, 30)]);
        let mut table = Table::new(&[("shore", "camp", 0), ("later", "camp", 0)]);
        ok(&rules, &mut state, &handoff, &mut table);
        [
            state.places[0].buildings[farm].stock[wood],
            state.places[2].pops[0].stock[wood],
        ]
    };
    let [farm, later] = brought(false);
    assert!(farm <= 1 && later > 0);
    assert_eq!(brought(true), [farm, later]);
}

/// CK-697: in a farm that is full without its salt pan, the pan makes no room for tallow, but it does for barley.
#[test]
fn a_salt_pan_makes_no_room_for_tallow_brought_in() {
    use crate::opening::imports::ship::{Ask, Who, room};
    let rules = rules();
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let methods = &kind.unwrap().methods;
    let of = |id: &str| methods.iter().position(|method| method.id == id).unwrap();
    let found = |pan: bool, id: &str| {
        let mut shore = place(&rules, "shore", 6, 4);
        let index = crate::fixtures::add_building(&rules, &mut shore, "farm", 1);
        let farm = &mut shore.buildings[index];
        let add = |farm: &mut crate::BuildingState, method: usize| {
            farm.method_levels[method] = 1;
            let method = u32::try_from(method).unwrap();
            farm.level_records
                .push(crate::fixtures::level(0, method, None, 13));
        };
        add(farm, of("turf_cutting"));
        let bare = crate::store_capacity_ml(&rules, farm).unwrap();
        if pan {
            add(farm, of("salt_boiling"));
        }
        let beef = good(&rules, "beef");
        let volume = u128::from(rules.goods[beef].volume_ml);
        assert_eq!(bare % volume, 0);
        shore.buildings[index].stock[beef] = u64::try_from(bare / volume).unwrap();
        let ask = Ask {
            who: Who::Building(index),
            limit: 0,
            good: good(&rules, id),
            target: 12,
            deficit: 12,
        };
        room(&rules, &shore, &ask).unwrap().personal
    };
    assert_eq!([true, false].map(|pan| found(pan, "tallow")), [0, 0]);
    assert_eq!([true, false].map(|pan| found(pan, "barley")), [5, 0]);
}

#[test]
fn ck802_bone_from_elsewhere_makes_up_the_handle_that_a_smithy_lacks() {
    let rules = rules();
    let bone = good(&rules, "bone");
    let mut home = place(&rules, "home", 6, 4);
    home.supply_year = 769;
    let smithy = ck_economy_consumption::fixtures::full_smithy(&rules, &mut home, 0);
    crate::fixtures::handles_short(&rules, &mut home, smithy, 1);
    let held = home.buildings[smithy].stock[bone];
    let mut state = state(vec![home, place(&rules, "maker", 6, 4)]);
    let handoff = handoff(&rules, &state, &[("maker", "bone", 1000, 2)]);
    ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    let home = &state.places[0];
    assert_eq!(home.buildings[smithy].stock[bone], held + 2);
    // A market after it asks for no handle more.
    assert_eq!(crate::fixtures::handles_needed(&rules, home, smithy), 0);
    let wants = crate::fixtures::building_wants(&rules, home, smithy).wants;
    assert_eq!((wants[bone], wants[good(&rules, "hardwood")]), (0, 0));
}

#[test]
fn ck813_a_craft_is_brought_the_material_that_leaves_the_most_and_no_other() {
    let mut rules = rules();
    // There is room for whatever they lack.
    for item in &mut rules.goods {
        item.volume_ml = 1;
    }
    // A year is 183 hides or 38 pounds of wool, and 240 days of it are brought. Only the market goes on to the next material.
    let skins = ["hides", "sheepskins"];
    for (method, ids, offered, in_store, brought) in [
        ("tanning", skins, 1000, 0, 120),
        ("tanning", skins, 100, 0, 100),
        // With 400 skins in store the year lacks 165 days, or 83 hides.
        ("tanning", skins, 1000, 400, 54),
        ("weaving", ["wool", "flax"], 1000, 0, 24),
        ("weaving", ["wool", "flax"], 0, 0, 0),
    ] {
        let goods = ids.map(|id| good(&rules, id));
        let mut home = place(&rules, "home", 6, 4);
        home.supply_year = 769;
        let farm = crate::fixtures::add_building(&rules, &mut home, "farm", 1);
        let mut kinds = rules.buildings.iter();
        let kind = kinds.find(|kind| kind.id == "farm").unwrap();
        let at = kind.methods.iter().position(|item| item.id == method);
        home.buildings[farm].method_levels[at.unwrap()] = 1;
        crate::fixtures::sync_levels(&rules, &mut home.buildings[farm]);
        home.buildings[farm].stock[goods[1]] = in_store;
        let mut state = state(vec![home, place(&rules, "maker", 6, 4)]);
        let made = [(ids[0], offered), (ids[1], 1000)];
        let made = made.map(|(id, units)| ("maker", id, units, units));
        let handoff = handoff(&rules, &state, &made);
        let mut near = Table::new(&[("home", "maker", 0)]);
        ok(&rules, &mut state, &handoff, &mut near);
        let got = goods.map(|good| state.places[0].buildings[farm].stock[good]);
        assert_eq!(got, [brought, in_store], "{method} {offered}");
    }
}

/// CK-887: an import is promised no room that the open feed of a home takes, as what arrives finds none there.
#[test]
fn ck887_open_feed_leaves_an_import_the_room_that_it_finds_on_arrival() {
    use crate::opening::imports::ship::{Ask, Who, room};
    let mut rules = crate::fixtures::shipped();
    let [hemp, husks] = ["hemp", "husks"].map(|id| good(&rules, id));
    (
        rules.goods[hemp].volume_ml,
        rules.goods[hemp].pop_limit_milli,
    ) = (1000, 10_000_000);
    rules.goods[hemp].stacked_outside = false;
    let mut shore = place(&rules, "shore", 1, 0);
    let pop = &mut shore.pops[0];
    crate::fixtures::clear_fixture_pop_stock(pop);
    pop.stock[hemp] = 719;
    let fits = |shore: &crate::PlaceState| {
        let ask = Ask {
            who: Who::Pop(0),
            limit: 0,
            good: hemp,
            target: 5,
            deficit: 5,
        };
        let promised = room(&rules, shore, &ask).unwrap().personal;
        let left = crate::receive_pop(&rules, &mut shore.pops[0].clone(), hemp, 5).unwrap();
        assert_eq!(promised, 5 - left);
        promised
    };
    assert_eq!(fits(&shore), 1);
    // 875 grams of husks are seven litres.
    shore.pops[0].consumption.open_feed = crate::fixtures::lying(&rules, husks, 875, 0);
    assert_eq!(fits(&shore), 0);
}
