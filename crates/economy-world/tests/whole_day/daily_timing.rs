//! Whole days: daily timing.

use super::*;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, target, want};
use ck_economy_market::internal::testing::run_daily_swaps;
use ck_economy_production::internal::opening::monthly_recipe_projection;
use ck_economy_production::internal::spoilage::spoil_place;
use ck_economy_production::internal::testing::cached_plan;
use ck_economy_world::fixtures::{position, swaps::hunger_rules};

// ---------------------------------------------------------------- the exchange in the day

fn pasture(cells: u32) -> LandCounts {
    LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), cells)]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), u64::from(cells) * 600)]),
        fertile_cells: cells,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".to_owned(), cells)]),
        sea: 0,
        ..Default::default()
    }
}

/// One ringfort `fort` of 100 peasants and a noble house of 40 on a demesne of two levels, with its 20 labourers.
pub(super) fn fort(rules: &Rules) -> EconomyState {
    let data = ScenarioEconomy {
        building_forms: BTreeMap::new(),
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        defaults: BTreeMap::from([(
            "ringfort".to_owned(),
            BTreeMap::from([(
                "1".to_owned(),
                StartDefaults {
                    peasants: 100,
                    clergy: 0,
                    labourers: 0,
                    farm_levels: 0,
                    monastery_levels: 0,
                    storehouse_levels: 0,
                    wright_levels: 0,
                },
            )]),
        )]),
        places: BTreeMap::from([(
            "fort".to_owned(),
            StartOverride {
                culture: Some("ulaid".to_owned()),
                religion: Some("christianity".to_owned()),
                clergy_religion: Some("christianity".to_owned()),
                ..StartOverride::default()
            },
        )]),
        nobles: BTreeMap::from([(
            "fort".to_owned(),
            NobleStart {
                culture: "ulaid".to_owned(),
                religion: "christianity".to_owned(),
                people: 40,
                demesne_levels: 2,
            },
        )]),
        opening_contracts: Vec::new(),
    };
    starting_state(
        rules,
        &data,
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: pasture(40),
        }],
        9,
    )
    .unwrap()
    .0
}

fn kind_of(place: &PlaceState, kind: &str) -> usize {
    place.pops.iter().position(|pop| pop.kind == kind).unwrap()
}

pub(super) fn on(month: u8, day: u8) -> Date {
    Date {
        year: 768,
        month,
        day,
        hour: 12,
    }
}

fn one_day(rules: &Rules, state: &mut EconomyState, date: Date) -> ProductionLedger {
    run_daily_economy_with_context(
        rules,
        state,
        date,
        &BTreeMap::new(),
        &BTreeMap::from([("fort".to_owned(), 30)]),
        &BTreeMap::new(),
    )
    .unwrap()
}

/// The same fort with the nobles' capacity taken away: no swap can be made.
fn without_capacity(rules: &Rules) -> Rules {
    let mut rules = rules.clone();
    for item in &mut rules.buildings {
        item.market_capacity_ml_per_unit = 0;
    }
    rules
}

#[test]
fn a_pop_that_swaps_for_food_at_noon_eats_it_the_same_day() {
    let mut rules = hunger_rules();
    // No building pays, so the labourers have no share of its food to eat at work (CK-796).
    for building in &mut rules.buildings {
        building.labour_share_pm = 0;
    }
    // Isolate noon exchange ordering; CK-518 has separate daily spoilage witnesses.
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    let wool = good(&rules, "wool");
    rules.goods[wool].stacked_outside = true;
    let mut state = fort(&rules);
    let place = &mut state.places[0];
    let (labourers, nobles) = (kind_of(place, "labourer"), kind_of(place, "noble"));
    // The labourers hold no food, only beeswax the nobles want; the nobles hold fish above their target, which the labourers want.
    for pop in 0..place.pops.len() {
        place.pops[pop].stock = vec![0; rules.goods.len()];
        place.pops[pop].consumption.stock_spoilage = spoilage::Ages::default();
    }
    spare(&rules, place, nobles, "wool", 100_000);
    let fish_target = |place: &PlaceState, pop: usize| target(&rules, place, pop, "white_fish");
    spare(&rules, place, labourers, "beeswax", 6);
    want(&rules, place, nobles, "beeswax", 6);
    let held = fish_target(place, nobles) + 60;
    place.pops[nobles].stock[good(&rules, "white_fish")] = held;
    for id in ["white_fish", "beeswax"] {
        set_price(&rules, place, id, 10);
    }
    let day = on(9, 15);
    let mut swapped = state.clone();
    let ledger = one_day(&rules, &mut swapped, day);
    let mut idle = state;
    let idle_ledger = one_day(&without_capacity(&rules), &mut idle, day);
    // Without the exchange the labourers have nothing to eat; with it they ate at supper the fish they swapped for at noon.
    assert_eq!(idle_ledger.intake_pm[0][labourers], 1000);
    assert_eq!(idle.places[0].pops[labourers].consumption.food_part_pm, 0);
    assert_eq!(ledger.intake_pm[0][labourers], 1000);
    assert!(swapped.places[0].pops[labourers].consumption.food_part_pm > 0);
    let fish = good(&rules, "white_fish");
    assert!(swapped.places[0].pops[nobles].stock[fish] < held);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The live market, spoilage and processing fixture stays together."
)]
fn ck518_curer_buys_fresh_fish_after_spoilage_and_processes_it() {
    let mut rules = hunger_rules();
    // This witness uses the shipped fresh-fish rate, not hunger_rules' stable unit.
    let fresh_fish = good(&rules, "white_fish");
    rules.goods[fresh_fish].spoil_ppm = 300_000;
    for kind in ["peasant", "clergy", "labourer", "noble"] {
        rules
            .diet_profiles
            .insert(kind.into(), BTreeMap::from([("oats".into(), 1000)]));
    }
    // Nobody lacks a nutrient, so the curer comes before the homes' helpings of its fish (CK-793).
    enrich(&mut rules, "oats");
    let oats = good(&rules, "oats");
    rules.goods[oats].weight_g = 1;
    rules.goods[oats].volume_ml = 1;
    rules.goods[oats].kcal = 1_000_000;
    let fish = good(&rules, "white_fish");
    let beeswax = good(&rules, "beeswax");
    let salt = good(&rules, "sea_salt");
    // Keep the salt reserve from consuming the receipt room under test.
    rules.goods[salt].volume_ml = 1;
    let wood = good(&rules, "hardwood");
    let tools = good(&rules, "iron_tools");
    let method = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|m| m.id == "fish_curing")
        .unwrap();
    // Ample non-fish inputs prevent a competing fuel or salt order.
    rules.goods[wood].spoil_ppm = 0;
    let mut state = fort(&rules);
    let place = &mut state.places[0];
    let peasant = kind_of(place, "peasant");
    let noble = kind_of(place, "noble");
    let farm = add_building(&rules, place, "farm", 1);
    place.buildings[farm].method_levels.fill(0);
    place.buildings[farm].method_levels[method] = 1;
    sync_levels(&rules, &mut place.buildings[farm]);
    own(place, farm, peasant, 1);
    place.buildings[farm].stock[fish] = 4;
    place.buildings[farm].units = 5;
    place.buildings[farm].stock[salt] = 4_000;
    place.buildings[farm].stock[wood] = 100_000;
    place.buildings[farm].stock[tools] = 1;
    for pop in &mut place.pops {
        pop.stock.fill(0);
        pop.consumption.stock_spoilage = spoilage::Ages::default();
    }
    // Settle the households' other needs so the curer's order is funded.
    settle_the_rest(&rules, place, &["white_fish", "beeswax", "oats"]);
    for index in 0..place.pops.len() {
        let heat = fuel::fuel_year_target(&rules, place, &place.pops[index]).unwrap();
        place.pops[index].consumption.hearth_milli = u64::try_from(heat).unwrap();
    }
    place.pops[noble].stock[fish] = 20_000;
    place.pops[peasant].stock[oats] = target(&rules, place, peasant, "oats");
    // Nor do the households, who are no longer short of food, want the farm's salt (CK-696).
    for pop in 0..place.pops.len() {
        place.pops[pop].stock[salt] = target(&rules, place, pop, "sea_salt");
    }
    spare(&rules, place, peasant, "beeswax", 1_000);
    want(&rules, place, noble, "beeswax", 4);
    // Make white fish the selected fresh-fish class member at this market.
    for (index, good) in rules.goods.iter().enumerate() {
        if good.category_supplied("fresh_fish", 1) > 0 {
            place.prices_milli[index] = good.base_price * 5_000;
        }
    }
    place.prices_milli[fish] = 6_500;
    set_price(&rules, place, "beeswax", 1);
    prepare_test_people(place);
    let judging = forecast_rules(&rules);
    let definition = judging.buildings.iter().find(|b| b.id == "farm").unwrap();
    let forecast = monthly_recipe_projection(
        judging,
        definition,
        &place.buildings[farm],
        3,
        31,
        &place.prices_milli,
        None,
    )
    .unwrap();
    assert!(
        forecast.nominal[0]
            .get("cured_fish")
            .is_some_and(|n| n > &ck_sim::exact_ratio::ExactRatio::ZERO)
    );
    let mut first = place.clone();
    save_fixture_prices(&mut state);
    let mut book = state.contracts.clone();
    spoil_place(&rules, &mut first, &mut book).unwrap();
    assert_eq!(first.buildings[farm].stock[fish], 3);
    let plan = cached_plan(&rules, &first, farm, &first.prices_milli, "fixture").unwrap();
    assert!(plan.wants[fish] >= 10, "curer plan {plan:?}");
    assert_eq!(
        first.buildings[farm]
            .recipe_state
            .stock_spoilage
            .get(u32::try_from(fish).unwrap()),
        200_000
    );
    let ledger = one_day(&rules, &mut state, on(3, 6));
    let daily = ledger.places[0].daily.as_ref().unwrap();
    assert!(daily.reconciles(false));
    // The curer works in the evening (CK-792).
    assert_eq!(ledger.places[0].recipe_inputs_opened[fish], 0);
    assert_eq!(
        ledger.supper_segments[2].left["inputs opened"][fish],
        13,
        "fresh inputs opened; orders {:?}, farm fish {}, farm age {:?}; fish {:?} and beeswax {:?}",
        state.places[0].last_market_orders,
        state.places[0].buildings[farm].stock[fish],
        state.places[0].buildings[farm].recipe_state.stock_spoilage,
        state.places[0]
            .pops
            .iter()
            .map(|p| p.stock[fish])
            .collect::<Vec<_>>(),
        state.places[0]
            .pops
            .iter()
            .map(|p| p.stock[beeswax])
            .collect::<Vec<_>>()
    );
}

#[test]
fn ck518_perishable_food_trades_after_morning_spoilage() {
    let mut rules = hunger_rules();
    // No building pays, so the labourers have no share of its food to eat at work (CK-796).
    for building in &mut rules.buildings {
        building.labour_share_pm = 0;
    }
    // This witness uses the shipped fresh-fish rate, not hunger_rules' stable unit.
    let fresh_fish = good(&rules, "white_fish");
    rules.goods[fresh_fish].spoil_ppm = 300_000;
    let wool = good(&rules, "wool");
    rules.goods[wool].stacked_outside = true;
    let mut state = fort(&rules);
    let place = &mut state.places[0];
    let (labourers, nobles) = (kind_of(place, "labourer"), kind_of(place, "noble"));
    // The labourers hold no food, only beeswax the nobles want; the nobles hold fish above their target, which the labourers want.
    for pop in 0..place.pops.len() {
        place.pops[pop].stock = vec![0; rules.goods.len()];
        place.pops[pop].consumption.stock_spoilage = spoilage::Ages::default();
    }
    spare(&rules, place, nobles, "wool", 100_000);
    let fish_target = |place: &PlaceState, pop: usize| target(&rules, place, pop, "white_fish");
    spare(&rules, place, labourers, "beeswax", 6);
    want(&rules, place, nobles, "beeswax", 6);
    // Held food still counts toward the ordinary diet entry; stock must exceed
    // that entry before a seller offers its surplus despite the shorter buy cap.
    let held = fish_target(place, nobles) + 20_000;
    place.pops[nobles].stock[good(&rules, "white_fish")] = held;
    for id in ["white_fish", "beeswax"] {
        set_price(&rules, place, id, 10);
    }
    let fish = good(&rules, "white_fish");
    let day = on(9, 15);
    let mut swapped = state.clone();
    let ledger = one_day(&rules, &mut swapped, day);
    let day_ledger = ledger.places[0].daily.as_ref().unwrap();
    assert_eq!(
        day_ledger.segments[0].phase,
        ck_economy_world::daily_ledger::Phase::Spoilage
    );
    assert!(day_ledger.segments[0].left["spoiled"][fish] > 0);
    assert!(day_ledger.reconciles(false));
    let mut idle = state;
    let idle_ledger = one_day(&without_capacity(&rules), &mut idle, day);
    // Without the exchange the labourers have nothing to eat; with it they ate at supper the fish they swapped for at noon.
    assert_eq!(idle_ledger.intake_pm[0][labourers], 1000);
    assert_eq!(idle.places[0].pops[labourers].consumption.food_part_pm, 0);
    assert!(
        swapped.places[0].pops[labourers].consumption.food_part_pm > 0,
        "no fish bought after spoilage: orders {:?}, stocks {:?}",
        swapped.places[0].last_market_orders,
        swapped.places[0]
            .pops
            .iter()
            .map(|p| (&p.kind, p.stock[fish], p.stock[good(&rules, "beeswax")]))
            .collect::<Vec<_>>()
    );
    let fish = good(&rules, "white_fish");
    assert!(swapped.places[0].pops[nobles].stock[fish] < held);
}

#[test]
fn goods_paid_on_the_first_are_swapped_that_noon_and_not_before_the_payday() {
    let mut rules = rules();
    // Use the original keeping fish as a trade commodity; the witness is
    // about payday timing, not fresh-food spoilage.
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    rules.goods[fish].base_price = 30;
    // A pop's room is its store as it stands (rule 13): at the shipped 35 litres a bushel the payday would fill the labourers' store
    // and leave no room for the fish, so the oats are made small, the case being about the order of the day.
    let oats = good(&rules, "oats");
    rules.goods[oats].volume_ml = 1;
    rules.goods[oats].kcal = 100;
    // The nobles' day's capacity is ample: the case is about the order of the day, not its limit.
    rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "demesne")
        .unwrap()
        .market_capacity_ml_per_unit = 1_000_000_000_000;
    let mut state = fort(&rules);
    prepare_test_people(&mut state.places[0]);
    seed_test_worked_days(&mut state.places[0], 31);
    let (labourers, nobles) = (
        kind_of(&state.places[0], "labourer"),
        kind_of(&state.places[0], "noble"),
    );
    let oats = good(&rules, "oats");
    let fish = good(&rules, "white_fish");
    let demesne = state.places[0]
        .buildings
        .iter()
        .position(|b| b.kind == "demesne")
        .unwrap();
    state.places[0].buildings[demesne].stock[oats] = 10_000;
    // What the demesne's payday gives the labourers in oats.
    let mut paid = state.clone();
    run_closing_payday(&rules, &mut paid, on(9, 1)).unwrap();
    let pay =
        paid.places[0].pops[labourers].stock[oats] - state.places[0].pops[labourers].stock[oats];
    assert!(pay >= 2, "the labourers are paid oats on the 1st: {pay}");
    // Nobody expects food, so that the turn of the month leaves every target as it was (CK-786).
    for pop in &mut state.places[0].pops {
        pop.consumption.food_history = food_energy::FoodHistory::seeded(0);
    }
    // The labourers hold exactly their target of oats before the payday, so the pay is all spare after it; the nobles want a few bushels
    // of it and have fish above their target, which the labourers want.
    let place = &mut state.places[0];
    for pop in 0..place.pops.len() {
        place.pops[pop].stock = vec![0; rules.goods.len()];
        place.pops[pop].consumption.stock_spoilage = spoilage::Ages::default();
        for item in &rules.goods {
            let goal = target(&rules, place, pop, &item.id);
            place.pops[pop].stock[good(&rules, &item.id)] = goal;
        }
    }
    place.pops[nobles].stock[oats] = 0;
    spare(&rules, place, nobles, "white_fish", 8_000);
    place.pops[labourers].stock[fish] = 0;
    let spare_oats = u64::try_from(position(&rules, place, labourers, "oats").0).unwrap();
    place.pops[labourers].stock[oats] -= spare_oats;
    // Before the payday the labourers have nothing to give: a swap run then makes none.
    let mut early = state.clone();
    run_daily_swaps(&rules, &mut early).unwrap();
    assert_eq!(early.places[0].pops, state.places[0].pops);
    // Apply the payday, then inspect the same-noon exchange before meals spend the receipts.
    let mut idle = state.clone();
    run_closing_payday(&rules, &mut idle, on(9, 1)).unwrap();
    let mut day = idle.clone();
    run_daily_swaps(&rules, &mut day).unwrap();
    let gained = |after: &EconomyState, pop: usize, index: usize| {
        i128::from(after.places[0].pops[pop].stock[index])
    };
    let payday_want = target(&rules, &idle.places[0], nobles, "oats")
        .saturating_sub(idle.places[0].pops[nobles].stock[oats]);
    assert!(payday_want > 0);
    let oats_moved = gained(&day, nobles, oats) - gained(&idle, nobles, oats);
    assert!(
        oats_moved > 0 && oats_moved <= i128::from(payday_want),
        "pay={pay} wanted={payday_want} oats_moved={oats_moved} labourer_oats={:?} noble_fish={:?} labourer_fish={:?} noble_oats={:?}",
        position(&rules, &idle.places[0], labourers, "oats"),
        position(&rules, &idle.places[0], nobles, "white_fish"),
        position(&rules, &idle.places[0], labourers, "white_fish"),
        position(&rules, &idle.places[0], nobles, "oats")
    );
    assert_eq!(
        gained(&idle, labourers, oats) - gained(&day, labourers, oats),
        oats_moved
    );
    // The fish went the other way, from the nobles to the labourers, in whole units.
    let moved = gained(&day, labourers, fish) - gained(&idle, labourers, fish);
    assert!(moved > 0);
    let noble_fish = gained(&idle, nobles, fish) - gained(&day, nobles, fish);
    assert!(noble_fish > 0 && noble_fish <= moved);
}

#[test]
fn the_noon_step_runs_with_the_largest_building_allowance_the_rules_accept() {
    // Two to the sixty-second ml a level is a valid number (a TOML integer): it must not stop the day at noon, whatever the levels.
    let mut rules = hunger_rules();
    for item in &mut rules.buildings {
        item.market_capacity_ml_per_unit = 1 << 62;
    }
    rules.validate("rules").unwrap();
    let mut state = fort(&rules);
    for building in &mut state.places[0].buildings {
        building.levels = 4;
    }
    let day = on(1, 2);
    let ledger = run_daily_economy_with_context(
        &rules,
        &mut state,
        day,
        &BTreeMap::new(),
        &BTreeMap::from([("fort".to_owned(), 30)]),
        &BTreeMap::new(),
    );
    assert!(ledger.is_ok(), "{:?}", ledger.err());
}
