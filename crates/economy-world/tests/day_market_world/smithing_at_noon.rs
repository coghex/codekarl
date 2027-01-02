//! CK-497: daily craft production on CK-519's live recipe stages.

use ck_economy::fixtures::craft_shops::staffed_workshop;
use ck_economy::{Employment, FarmlandQuality, PlaceState, PlaceWaters, Rules, craft_workshop};
use ck_sim::Date;
use std::collections::BTreeMap;

fn noon_smithy_fixture() -> (Rules, PlaceState) {
    let (mut rules, _) = staffed_workshop("smithy", 2);
    let mut place = ck_economy::fixtures::place(&rules, 2);
    ck_economy::fixtures::small(&mut place, 10);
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
    ck_economy::fixtures::capacity(&mut rules, &mut place, 0, 1_000_000);
    ck_economy_consumption::fixtures::settle_the_rest(&rules, &mut place, &["oats", "charcoal"]);
    place.pops[0].consumption.pantry_kcal[oats] = 1_000_000_000;
    ck_economy::fixtures::set_price(&rules, &mut place, "oats", 15);
    ck_economy_consumption::fixtures::spare(&rules, &mut place, 1, "apples", 40);
    ck_economy_consumption::fixtures::spare(&rules, &mut place, 0, "oats", 10_000);
    // Four sacks of charcoal pay for sixteen loads of oats.
    ck_economy_consumption::fixtures::want(&rules, &mut place, 1, "oats", 16);
    place.pops[1].stock[charcoal] = 4;
    place.buildings[0].stock[iron] = 990;
    place.buildings[0].stock[ck_economy::fixtures::good(&rules, "hardwood")] = 1;
    place.buildings[0].stock[tools] = 1;
    (rules, place)
}

#[test]
fn charcoal_bought_at_noon_is_worked_that_day_with_unused_smith_work() {
    let (rules, mut place) = noon_smithy_fixture();
    let iron = ck_economy::fixtures::good(&rules, "wrought_iron");
    let charcoal = ck_economy::fixtures::good(&rules, "charcoal");
    let tools = ck_economy::fixtures::good(&rules, "iron_tools");
    let prices = place.prices_milli.clone();
    let date = Date {
        year: 768,
        month: 4,
        day: 2,
        hour: 12,
    };
    let today = BTreeMap::from([((0, 0, "smiths".into()), 2_000_000)]);
    let book = ck_economy::contracts::ContractBook::default();
    let mut morning = ck_economy_consumption::internal::testing::plan_place_morning_at(
        &rules,
        &place,
        &book,
        &prices,
        date,
        &today,
        &BTreeMap::new(),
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
    let raw_day = ck_economy_consumption::daily_stage::RawPlaceDay {
        rules: &rules,
        contracts: &book,
        waters: &waters,
        seed: 42,
        date,
        quality_pm: &FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        crews: &BTreeMap::new(),
        reserved_stock: &reserved_stock,
        reserved_pantry_milli: &reserved_pantry,
    };
    let noon_locks = raw_day.noon_locks(&place).unwrap();
    let raw = raw_day.settle(&mut place).unwrap();
    assert_eq!(raw.level_factors_pm[0], [1000]);
    let mut state = ck_economy::fixtures::world(vec![place]);
    let now = ck_sim::GameTime::from_date(date).unwrap().hours();
    ck_economy_market::internal::testing::run_noon_exchange_with_locks(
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
    let rates =
        ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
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
fn ck802_two_pounds_of_bone_bought_at_noon_make_one_tool_that_day() {
    let (rules, mut place) = noon_smithy_fixture();
    let [iron, charcoal, wood, bone, tools] =
        ["wrought_iron", "charcoal", "hardwood", "bone", "iron_tools"]
            .map(|id| ck_economy::fixtures::good(&rules, id));
    ck_economy::fixtures::warm_by_turf(&rules, &mut place);
    ck_economy::fixtures::set_price(&rules, &mut place, "oats", 1);
    place.pops[1].stock[charcoal] = 0;
    place.pops[1].stock[bone] = 2;
    let stock = &mut place.buildings[0].stock;
    (stock[charcoal], stock[wood]) = (990, 0);
    let prices = place.prices_milli.clone();
    let date = ck_economy::fixtures::noon(768, 4, 2);
    // Time for two tools.
    let today = BTreeMap::from([((0, 0, "smiths".into()), 1_200_000)]);
    let book = ck_economy::contracts::ContractBook::default();
    let crews = BTreeMap::new();
    let mut morning = ck_economy_consumption::internal::testing::plan_place_morning_at(
        &rules, &place, &book, &prices, date, &today, &crews,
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
    let raw_day = ck_economy_consumption::daily_stage::RawPlaceDay {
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
    let mut state = ck_economy::fixtures::world(vec![place]);
    ck_economy_market::internal::testing::run_noon_exchange_with_locks(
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
    let rates =
        ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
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
