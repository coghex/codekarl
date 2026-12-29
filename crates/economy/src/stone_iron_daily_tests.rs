//! CK-497: daily craft production on CK-519's live recipe stages.

use super::*;
use std::path::Path;

fn opening_smithy() -> (Rules, PlaceState, usize) {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    let mut scenario =
        ScenarioEconomy::load(assets.join("scenarios/ireland-768/economy.toml")).unwrap();
    scenario.horses_always.clear();
    scenario.stone_built.clear(); // This fixture supplies Armagh alone.
    scenario.opening_contracts.clear();
    scenario.places.get_mut("armagh").unwrap().craft_workshops =
        BTreeMap::from([("smithy".into(), 1)]);
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 100), ("forest".into(), 100)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 100_000), ("forest".into(), 100_000)]),
        fertile_cells: 200,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 100), ("forest".into(), 100)]),
        ..LandCounts::default()
    };
    let location = StartLocation {
        id: "armagh".into(),
        kind: "monastery".into(),
        size: 4,
        latitude_e4: 530_000,
        land,
    };
    let date = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 0,
    };
    let (mut state, _) = starting_state_at(&rules, &scenario, &[location], date).unwrap();
    let mut place = state.places.remove(0);
    let index = place
        .buildings
        .iter()
        .position(|building| building.kind == "smithy")
        .unwrap();
    // The first-day recipe needs the same inputs as the old grant supplied.
    // One load of wood gives the handles.
    for (id, units) in [("wrought_iron", 1000), ("charcoal", 1220), ("hardwood", 1)] {
        let good = rules.goods.iter().position(|good| good.id == id).unwrap();
        place.buildings[index].stock[good] = units;
        place.buildings[index]
            .recipe_state
            .stock_spoilage
            .set(u32::try_from(good).unwrap(), 0);
    }
    (rules, place, index)
}

#[test]
fn opening_smithy_keeps_its_first_days_tools_with_two_smiths() {
    let (rules, mut place, index) = opening_smithy();
    let good = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    let (iron, charcoal, wood, tools) = (
        good("wrought_iron"),
        good("charcoal"),
        good("hardwood"),
        good("iron_tools"),
    );
    assert_eq!(
        (
            place.buildings[index].stock[iron],
            place.buildings[index].stock[charcoal],
            place.buildings[index].stock[wood]
        ),
        (1000, 1220, 1)
    );
    // Keep the existing full-upkeep production witness independent of the
    // opening's limited room for iron tools.
    place.buildings[index]
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    let mut hands = place.buildings[index].employment.iter();
    let pop = hands.position(|entry| entry.workers == 2).unwrap();
    assert_eq!(place.pops[pop].kind, "labourer");
    let today = BTreeMap::from([(
        (
            u32::try_from(index).unwrap(),
            u32::try_from(pop).unwrap(),
            "smiths".into(),
        ),
        2_000_000,
    )]);
    let prices = place.prices_milli.clone();
    let date = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 12,
    };
    let book = contracts::ContractBook::default();
    let mut morning = daily_stage::plan_place_morning_at(
        &rules,
        &place,
        &book,
        &prices,
        date,
        &today,
        &daily_production::PresentCrews::new(),
    )
    .unwrap();
    let reserved_stock: Vec<_> = morning
        .iter()
        .map(|b| b.recipes.reservation.stock.clone())
        .collect();
    let reserved_pantry: Vec<_> = morning
        .iter()
        .map(|b| b.recipes.reservation.pantry_milli.clone())
        .collect();
    let waters = PlaceWaters::default();
    let stage = daily_stage::RawPlaceDay {
        rules: &rules,
        contracts: &book,
        waters: &waters,
        seed: 42,
        date,
        quality_pm: &FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        crews: &daily_production::PresentCrews::new(),
        reserved_stock: &reserved_stock,
        reserved_pantry_milli: &reserved_pantry,
    };
    let raw = stage.settle(&mut place).unwrap();
    assert_eq!(raw.level_factors_pm[index], [1000]);
    let definition = rules.buildings.iter().find(|b| b.id == "smithy").unwrap();
    let rates = daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let result = morning[index]
        .process_reserved(
            &rules,
            &mut place,
            index,
            &prices,
            10,
            &raw.level_factors_pm[index],
            &rates,
        )
        .unwrap();
    let smithy = &place.buildings[index];
    assert_eq!(result.produced[tools], 3);
    assert_eq!(smithy.recipe_state.output_milli["iron_tools"], 333);
    assert_eq!(smithy.stock[iron], 996);
    assert_eq!(
        smithy.stock[tools], 3,
        "the smithy has room for all it makes in two months"
    );
    assert_eq!(smithy.recipe_state.pantry_milli["charcoal"], 666);
}

fn staffed_workshop(kind: &str, workers: u64) -> (Rules, PlaceState) {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    let job = rules
        .buildings
        .iter()
        .find(|b| b.id == kind)
        .unwrap()
        .methods[0]
        .jobs[0]
        .id
        .clone();
    let mut building = craft_workshop(&rules, 1, kind, 1, Some("isles".into())).unwrap();
    let employment = Employment {
        workers,
        jobs: BTreeMap::from([(job, workers)]),
        ..Employment::default()
    };
    building.employment[0] = employment.clone();
    place.pops[0].employment.push(employment);
    place.buildings.push(building);
    (rules, place)
}

fn craft_day(
    rules: &Rules,
    place: &mut PlaceState,
    day: u8,
    workers: u64,
) -> PlaceProductionLedger {
    let building = &place.buildings[0];
    let definition = rules
        .buildings
        .iter()
        .find(|b| b.id == building.kind)
        .unwrap();
    let job = definition.methods[0].jobs[0].id.clone();
    let today = BTreeMap::from([((0, 0, job), workers * 1_000_000)]);
    let prices = place.prices_milli.clone();
    let date = Date {
        year: 769,
        month: 4,
        day,
        hour: 12,
    };
    let book = contracts::ContractBook::default();
    let mut morning = daily_stage::plan_place_morning_at(
        rules,
        place,
        &book,
        &prices,
        date,
        &today,
        &daily_production::PresentCrews::new(),
    )
    .unwrap();
    let reserved_stock: Vec<_> = morning
        .iter()
        .map(|b| b.recipes.reservation.stock.clone())
        .collect();
    let reserved_pantry: Vec<_> = morning
        .iter()
        .map(|b| b.recipes.reservation.pantry_milli.clone())
        .collect();
    let waters = PlaceWaters::default();
    let stage = daily_stage::RawPlaceDay {
        rules,
        contracts: &book,
        waters: &waters,
        seed: 42,
        date,
        quality_pm: &FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        crews: &daily_production::PresentCrews::new(),
        reserved_stock: &reserved_stock,
        reserved_pantry_milli: &reserved_pantry,
    };
    let raw = stage.settle(place).unwrap();
    for (record, factor) in place.buildings[0]
        .level_records
        .iter()
        .zip(&raw.level_factors_pm[0])
    {
        if !record.paused {
            assert_eq!(*factor, 1000);
        }
    }
    let rates = daily_recipe::recipe_credit_rates(rules, definition).unwrap();
    morning[0]
        .process_reserved(
            rules,
            place,
            0,
            &prices,
            4,
            &raw.level_factors_pm[0],
            &rates,
        )
        .unwrap()
}

#[test]
fn charcoal_pile_daily_april_work_uses_wood_and_iron_tools() {
    let (rules, mut place) = staffed_workshop("charcoal_pile", 4);
    let wood = rules.goods.iter().position(|g| g.id == "hardwood").unwrap();
    let charcoal = rules.goods.iter().position(|g| g.id == "charcoal").unwrap();
    place.buildings[0].stock[wood] = 640;
    place.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    let mut made = 0;
    for day in 1..=30 {
        made += craft_day(&rules, &mut place, day, 4).produced[charcoal];
    }
    assert_eq!(made, 480);
    assert_eq!(place.buildings[0].stock[wood], 1);
    assert_eq!(
        place.buildings[0].recipe_state.pantry_milli["hardwood"],
        600
    );
    assert_eq!(
        place.buildings[0].level_records[0].upkeep_year["tools"].scheduled_milli,
        33
    );
}

#[test]
fn dressing_smelting_and_smithing_run_at_their_exact_daily_rates() {
    for (kind, workers, inputs, product, expected) in [
        (
            "masons_yard",
            4,
            vec![("quarry_stone", 432)],
            "cut_stone",
            360,
        ),
        (
            "bloomery",
            4,
            vec![("bog_ore", 9), ("charcoal", 180)],
            "wrought_iron",
            30,
        ),
        (
            "smithy",
            2,
            vec![("wrought_iron", 120), ("charcoal", 100), ("hardwood", 5)],
            "iron_tools",
            100,
        ),
    ] {
        let (rules, mut place) = staffed_workshop(kind, workers);
        let find = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
        for (id, amount) in inputs {
            place.buildings[0].stock[find(id)] = amount;
        }
        place.buildings[0].stock[find("iron_tools")] += 1;
        let mut made = 0;
        for day in 1..=30 {
            made += craft_day(&rules, &mut place, day, workers).produced[find(product)];
        }
        assert_eq!(made, expected, "{kind}");
    }
}

#[test]
fn exact_three_days_of_smithing_do_not_lose_prepaid_rounding() {
    for charcoal in [11, 10] {
        let (rules, mut place) = staffed_workshop("smithy", 2);
        let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
        place.buildings[0].stock[good("wrought_iron")] = 12;
        place.buildings[0].stock[good("charcoal")] = charcoal;
        place.buildings[0].stock[good("hardwood")] = 1;
        place.buildings[0].stock[good("iron_tools")] = 1;
        let mut made = 0;
        for day in 1..=3 {
            made += craft_day(&rules, &mut place, day, 2).produced[good("iron_tools")];
        }
        assert_eq!(made, 10, "{charcoal} charcoal");
    }
}

#[test]
fn daily_dressing_accepts_freestone_but_not_rough_stone() {
    for (input, expected) in [("quarry_stone", 4), ("limestone", 4), ("stone", 0)] {
        let (rules, mut place) = staffed_workshop("masons_yard", 4);
        let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
        place.buildings[0].stock[good(input)] = 5;
        place.buildings[0].stock[good("iron_tools")] = 1;
        let ledger = craft_day(&rules, &mut place, 1, 4);
        assert_eq!(ledger.produced[good("cut_stone")], expected, "{input}");
        if input == "stone" {
            assert_eq!(place.buildings[0].stock[good(input)], 5);
        }
    }
}

#[test]
fn daily_kiln_uses_cheapest_fuel_and_leaves_fraction_in_pantry() {
    for source in ["limestone", "shells"] {
        let (rules, mut place) = staffed_workshop("lime_kiln", 2);
        let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
        for (id, amount) in [
            (source, 2),
            ("peat", 2),
            ("hardwood", 1),
            ("iron_tools", 1),
            ("charcoal", 1),
        ] {
            place.buildings[0].stock[good(id)] = amount;
        }
        let ledger = craft_day(&rules, &mut place, 1, 2);
        assert_eq!(ledger.produced[good("lime")], 1, "{source}");
        assert_eq!(place.buildings[0].stock[good(source)], 0);
        assert_eq!(place.buildings[0].stock[good("peat")], 0);
        assert_eq!(place.buildings[0].recipe_state.pantry_milli["peat"], 928);
        assert_eq!(place.buildings[0].stock[good("charcoal")], 1);
    }
}

#[test]
fn daily_bloomery_only_debits_joint_inputs_and_carries_half_a_bar() {
    for (sacks, expected_carry) in [(0, 0), (3, 500), (6, 0)] {
        let (rules, mut place) = staffed_workshop("bloomery", 4);
        let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
        place.buildings[0].stock[good("bog_ore")] = 9;
        place.buildings[0].stock[good("charcoal")] = sacks;
        place.buildings[0].stock[good("iron_tools")] = 1;
        let ledger = craft_day(&rules, &mut place, 1, 4);
        assert_eq!(ledger.produced[good("wrought_iron")], u64::from(sacks == 6));
        assert_eq!(
            place.buildings[0]
                .recipe_state
                .output_milli
                .get("wrought_iron")
                .copied()
                .unwrap_or(0),
            expected_carry
        );
        if sacks == 0 {
            assert_eq!(place.buildings[0].stock[good("bog_ore")], 9);
        } else {
            assert_eq!(place.buildings[0].stock[good("bog_ore")], 8);
            assert_eq!(
                place.buildings[0].recipe_state.pantry_milli["bog_ore"],
                if sacks == 3 { 850 } else { 700 }
            );
        }
    }
}

#[test]
fn daily_hewing_a_single_roundwood_load_carries_two_fifths_of_a_beam() {
    for (input, expected) in [("hardwood", 400), ("brushwood", 0)] {
        let (rules, mut place) = staffed_workshop("wright", 4);
        let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
        place.buildings[0].stock[good(input)] = 1;
        place.buildings[0].stock[good("iron_tools")] = 1;
        let ledger = craft_day(&rules, &mut place, 1, 4);
        assert_eq!(
            place.buildings[0]
                .recipe_state
                .output_milli
                .get("hewn_timber_hard")
                .copied()
                .unwrap_or(0),
            expected
        );
        assert_eq!(
            ledger.produced[good("brushwood")],
            u64::from(input == "hardwood")
        );
    }
}

#[test]
fn owner_survival_draw_takes_unopened_wood_but_not_pantry_or_charcoal() {
    let (rules, mut place) = staffed_workshop("charcoal_pile", 4);
    let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
    let (wood, charcoal, tools) = (good("hardwood"), good("charcoal"), good("iron_tools"));
    place.pops[0].workers = 4;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.hearth_milli = 0;
    place.pops[0].consumption.comfort_milli = 0;
    place.dh_months = vec![2400; 12];
    place.buildings[0].stock[wood] = 1;
    place.buildings[0].stock[charcoal] = 1;
    place.buildings[0].stock[tools] = 1;
    place.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 500);
    let prices = place.prices_milli.clone();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    let owners = vec![vec![1000]];
    let mut allowances = vec![vec![0; rules.goods.len()]];
    fuel::draw_and_burn_with_owners(
        &rules,
        &mut place,
        0,
        &prices,
        &mut ledger,
        &owners,
        &mut allowances,
        0,
    )
    .unwrap();
    assert_eq!(
        ledger.opened[wood], 1,
        "the drawn load was opened at the hearth"
    );
    assert!(place.pops[0].consumption.hearth_milli > 0);
    assert_eq!(place.pops[0].stock[charcoal], 0);
    assert_eq!(place.buildings[0].stock[wood], 0);
    assert_eq!(place.buildings[0].stock[charcoal], 1);
    assert_eq!(
        place.buildings[0].recipe_state.pantry_milli["hardwood"],
        500
    );
    let produced = craft_day(&rules, &mut place, 1, 4);
    assert_eq!(produced.produced[charcoal], 0);
    assert_eq!(
        place.buildings[0].recipe_state.output_milli["charcoal"],
        375
    );
    assert_eq!(
        place.buildings[0]
            .recipe_state
            .pantry_milli
            .get("hardwood")
            .copied()
            .unwrap_or(0),
        0
    );
}

fn three_wright_levels(reload_after_day_two: bool) -> (u64, u64) {
    let (rules, mut place) = staffed_workshop("wright", 4);
    let old_employment = place.buildings[0].employment.clone();
    place.buildings[0] = craft_workshop(&rules, 1, "wright", 3, Some("isles".into())).unwrap();
    place.buildings[0].employment = old_employment;
    let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
    place.buildings[0].stock[good("iron_tools")] = 1;
    let mut beams = 0;
    for day in 1..=3 {
        let level = usize::from(day - 1);
        place.buildings[0].level_records.swap(0, level);
        place.buildings[0].stock[good("hardwood")] += 1;
        beams += craft_day(&rules, &mut place, day, 4).produced[good("hewn_timber_hard")];
        place.buildings[0].level_records.swap(0, level);
        if day == 2 && reload_after_day_two {
            let state = fixtures::world(vec![place]);
            let encoded = state.to_bytes().unwrap();
            let mut loaded = EconomyState::from_bytes(&encoded).unwrap();
            rehydrate_market_prices(&rules, &mut loaded).unwrap();
            place = loaded.places.remove(0);
        }
    }
    let beam = u32::try_from(good("hewn_timber_hard")).unwrap();
    for level in 0..3 {
        assert_eq!(
            place.buildings[0].recipe_state.monthly_outputs[&level][&beam].as_fraction(),
            Some(switching::Fraction::integer(400))
        );
    }
    (
        beams,
        place.buildings[0].recipe_state.output_milli["hewn_timber_hard"],
    )
}

#[test]
fn three_wright_levels_share_whole_stock_carry_through_a_reload() {
    assert_eq!(three_wright_levels(false), (1, 200));
    assert_eq!(three_wright_levels(true), (1, 200));
}

fn noon_smithy_fixture() -> (Rules, PlaceState) {
    let (mut rules, _) = staffed_workshop("smithy", 2);
    let mut place = fixtures::place(&rules, 2);
    swap_tests::small(&mut place, 10);
    let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
    let (iron, charcoal, tools, oats) = (
        good("wrought_iron"),
        good("charcoal"),
        good("iron_tools"),
        good("oats"),
    );
    let mut smithy = craft_workshop(&rules, 2, "smithy", 1, Some("isles".into())).unwrap();
    let employed = Employment {
        workers: 2,
        jobs: BTreeMap::from([("smiths".into(), 2)]),
        ..Employment::default()
    };
    smithy.employment[0] = employed.clone();
    place.buildings.push(smithy);
    place.pops[0].employment.push(employed);
    place.pops[1].employment.push(Employment::default());
    swap_tests::capacity(&mut rules, &mut place, 0, 1_000_000);
    fixtures::settle_the_rest(&rules, &mut place, &["oats", "charcoal"]);
    place.pops[0].consumption.pantry_kcal[oats] = 1_000_000_000;
    fixtures::set_price(&rules, &mut place, "oats", 15);
    fixtures::spare(&rules, &mut place, 1, "apples", 40);
    fixtures::spare(&rules, &mut place, 0, "oats", 10_000);
    // Four sacks of charcoal pay for sixteen loads of oats.
    fixtures::want(&rules, &mut place, 1, "oats", 16);
    place.pops[1].stock[charcoal] = 4;
    place.buildings[0].stock[iron] = 990;
    place.buildings[0].stock[fixtures::good(&rules, "hardwood")] = 1;
    place.buildings[0].stock[tools] = 1;
    (rules, place)
}

#[test]
fn charcoal_bought_at_noon_is_worked_that_day_with_unused_smith_work() {
    let (rules, mut place) = noon_smithy_fixture();
    let iron = fixtures::good(&rules, "wrought_iron");
    let charcoal = fixtures::good(&rules, "charcoal");
    let tools = fixtures::good(&rules, "iron_tools");
    let prices = place.prices_milli.clone();
    let date = Date {
        year: 768,
        month: 4,
        day: 2,
        hour: 12,
    };
    let today = BTreeMap::from([((0, 0, "smiths".into()), 2_000_000)]);
    let book = contracts::ContractBook::default();
    let mut morning = daily_stage::plan_place_morning_at(
        &rules,
        &place,
        &book,
        &prices,
        date,
        &today,
        &daily_production::PresentCrews::new(),
    )
    .unwrap();
    assert_eq!(morning[0].recipes.reservation.stock[charcoal], 0);
    let reserved_stock: Vec<_> = morning
        .iter()
        .map(|b| b.recipes.reservation.stock.clone())
        .collect();
    let reserved_pantry: Vec<_> = morning
        .iter()
        .map(|b| b.recipes.reservation.pantry_milli.clone())
        .collect();
    let waters = PlaceWaters::default();
    let raw_day = daily_stage::RawPlaceDay {
        rules: &rules,
        contracts: &book,
        waters: &waters,
        seed: 42,
        date,
        quality_pm: &FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        crews: &daily_production::PresentCrews::new(),
        reserved_stock: &reserved_stock,
        reserved_pantry_milli: &reserved_pantry,
    };
    let noon_locks = raw_day.noon_locks(&place).unwrap();
    let raw = raw_day.settle(&mut place).unwrap();
    assert_eq!(raw.level_factors_pm[0], [1000]);
    let mut state = fixtures::world(vec![place]);
    let now = ck_sim::GameTime::from_date(date).unwrap().hours();
    swap::run_noon_exchange_with_locks(
        &rules,
        &mut state,
        std::slice::from_ref(&prices),
        &BTreeMap::new(),
        now,
        Some(&[noon_locks]),
    )
    .unwrap();
    let mut place = state.places.remove(0);
    assert_eq!(
        place.buildings[0].stock[charcoal], 4,
        "the noon exchange buys four sacks for the smithy"
    );
    let definition = rules.buildings.iter().find(|b| b.id == "smithy").unwrap();
    let rates = daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let ledger = morning[0]
        .process_reserved(
            &rules,
            &mut place,
            0,
            &prices,
            4,
            &raw.level_factors_pm[0],
            &rates,
        )
        .unwrap();
    assert_eq!(ledger.produced[tools], 3);
    assert_eq!(
        place.buildings[0].recipe_state.output_milli["iron_tools"],
        333
    );
    assert_eq!(place.buildings[0].stock[iron], 986);
}

#[test]
fn craft_forecasts_count_fractional_bloomery_and_wright_output() {
    use ck_sim::exact_ratio::ExactRatio;
    for (kind, workers, inputs, output, expected) in [
        (
            "bloomery",
            4,
            vec![("bog_ore", 9), ("charcoal", 3)],
            "wrought_iron",
            ExactRatio::from_signed(1, 2),
        ),
        (
            "wright",
            4,
            vec![("hardwood", 1)],
            "hewn_timber_hard",
            ExactRatio::from_signed(2, 5),
        ),
    ] {
        let (rules, mut place) = staffed_workshop(kind, workers);
        for (id, units) in inputs {
            place.buildings[0].stock[fixtures::good(&rules, id)] = units;
        }
        let definition = rules
            .buildings
            .iter()
            .find(|building| building.id == kind)
            .unwrap();
        let projection = recipe::monthly_recipe_projection(
            &rules,
            definition,
            &place.buildings[0],
            4,
            30,
            &place.prices_milli,
            None,
        )
        .unwrap();
        assert_eq!(
            projection.nominal[0].get(output),
            Some(&expected),
            "{kind} forecast"
        );
    }
    let (rules, mut place) = staffed_workshop("wright", 4);
    place.buildings[0] = craft_workshop(&rules, 1, "wright", 3, Some("isles".into())).unwrap();
    place.buildings[0].stock[fixtures::good(&rules, "hardwood")] = 3;
    let definition = rules
        .buildings
        .iter()
        .find(|building| building.id == "wright")
        .unwrap();
    let projection = recipe::monthly_recipe_projection(
        &rules,
        definition,
        &place.buildings[0],
        4,
        30,
        &place.prices_milli,
        None,
    )
    .unwrap();
    let total: ExactRatio = projection
        .nominal
        .iter()
        .filter_map(|level| level.get("hewn_timber_hard"))
        .cloned()
        .sum();
    assert_eq!(total, ExactRatio::from_signed(6, 5));
}

/// Three days of a smithy of two smiths with ten tools' iron and charcoal, this wood and bone, and these prices for the two. Gives the
/// tools made, and what is left of iron, charcoal, wood and bone in thousandths, in the store and opened.
fn three_days_of_smithing(held: [u64; 2], prices: [u64; 2]) -> (u64, [u64; 4]) {
    let (rules, mut place) = staffed_workshop("smithy", 2);
    let materials = ["wrought_iron", "charcoal", "hardwood", "bone"];
    let materials = materials.map(|id| fixtures::good(&rules, id));
    for (good, units) in materials.into_iter().zip([12, 10, held[0], held[1]]) {
        place.buildings[0].stock[good] = units;
    }
    for (id, price) in ["hardwood", "bone"].into_iter().zip(prices) {
        fixtures::set_price(&rules, &mut place, id, price);
    }
    let tools = fixtures::good(&rules, "iron_tools");
    place.buildings[0].stock[tools] = 1;
    let mut made = 0;
    for day in 1..=3 {
        made += craft_day(&rules, &mut place, day, 2).produced[tools];
    }
    let smithy = &place.buildings[0];
    let left = materials.map(|good| {
        let opened = &smithy.recipe_state.pantry_milli;
        smithy.stock[good] * 1000 + opened.get(&rules.goods[good].id).copied().unwrap_or(0)
    });
    (made, left)
}

#[test]
fn ck802_a_tool_takes_the_cheaper_handle_and_without_one_nothing_is_taken() {
    // At the rules' prices a handle is half a coin of wood and two of bone. Ten tools take half a load, or twenty pounds.
    let days = three_days_of_smithing;
    assert_eq!(days([1, 40], [10, 1]), (10, [0, 0, 500, 40_000]));
    assert_eq!(days([1, 40], [100, 1]), (10, [0, 0, 1000, 20_000]));
    assert_eq!(days([0, 40], [10, 1]), (10, [0, 0, 0, 20_000]));
    assert_eq!(days([0, 0], [10, 1]), (0, [12_000, 10_000, 0, 0]));
}

#[test]
fn ck802_two_pounds_of_bone_bought_at_noon_make_one_tool_that_day() {
    let (rules, mut place) = noon_smithy_fixture();
    let [iron, charcoal, wood, bone, tools] =
        ["wrought_iron", "charcoal", "hardwood", "bone", "iron_tools"]
            .map(|id| fixtures::good(&rules, id));
    fixtures::warm_by_turf(&rules, &mut place);
    fixtures::set_price(&rules, &mut place, "oats", 1);
    place.pops[1].stock[charcoal] = 0;
    place.pops[1].stock[bone] = 2;
    let stock = &mut place.buildings[0].stock;
    (stock[charcoal], stock[wood]) = (990, 0);
    let prices = place.prices_milli.clone();
    let date = fixtures::noon(768, 4, 2);
    // Time for two tools.
    let today = BTreeMap::from([((0, 0, "smiths".into()), 1_200_000)]);
    let book = contracts::ContractBook::default();
    let crews = daily_production::PresentCrews::new();
    let mut morning =
        daily_stage::plan_place_morning_at(&rules, &place, &book, &prices, date, &today, &crews)
            .unwrap();
    let reserved_stock: Vec<_> = morning
        .iter()
        .map(|b| b.recipes.reservation.stock.clone())
        .collect();
    let reserved_pantry: Vec<_> = morning
        .iter()
        .map(|b| b.recipes.reservation.pantry_milli.clone())
        .collect();
    let waters = PlaceWaters::default();
    let raw_day = daily_stage::RawPlaceDay {
        rules: &rules,
        contracts: &book,
        waters: &waters,
        seed: 42,
        date,
        quality_pm: &FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        crews: &crews,
        reserved_stock: &reserved_stock,
        reserved_pantry_milli: &reserved_pantry,
    };
    let noon_locks = raw_day.noon_locks(&place).unwrap();
    let raw = raw_day.settle(&mut place).unwrap();
    let mut state = fixtures::world(vec![place]);
    swap::run_noon_exchange_with_locks(
        &rules,
        &mut state,
        std::slice::from_ref(&prices),
        &BTreeMap::new(),
        ck_sim::GameTime::from_date(date).unwrap().hours(),
        Some(&[noon_locks]),
    )
    .unwrap();
    let mut place = state.places.remove(0);
    let stock = &place.buildings[0].stock;
    assert_eq!((stock[bone], stock[wood]), (2, 0));
    let held = (stock[iron], stock[charcoal], stock[tools]);
    let definition = rules.buildings.iter().find(|b| b.id == "smithy").unwrap();
    let rates = daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let factors = &raw.level_factors_pm[0];
    let ledger = morning[0]
        .process_reserved(&rules, &mut place, 0, &prices, 4, factors, &rates)
        .unwrap();
    assert_eq!(ledger.produced[tools], 1);
    let smithy = &place.buildings[0];
    let opened = |id: &str| {
        smithy
            .recipe_state
            .pantry_milli
            .get(id)
            .copied()
            .unwrap_or(0)
    };
    let taken =
        |before: u64, good: usize, id: &str| (before - smithy.stock[good]) * 1000 - opened(id);
    assert_eq!(taken(held.0, iron, "wrought_iron"), 1200);
    assert_eq!(taken(held.1, charcoal, "charcoal"), 1000);
    assert_eq!(
        (smithy.stock[bone], opened("bone"), opened("hardwood")),
        (0, 0, 0)
    );
    assert_eq!(
        smithy
            .recipe_state
            .output_milli
            .get("iron_tools")
            .copied()
            .unwrap_or(0),
        0
    );
}
