//! CK-497: daily craft production on CK-519's live recipe stages.

use ck_economy::{FarmlandQuality, LandCounts, PlaceState, PlaceWaters, Rules, ScenarioEconomy};
use ck_economy_consumption::internal::testing::plan_place_morning_at;
use ck_economy_opening::{StartLocation, starting_state_at};
use ck_sim::Date;
use std::collections::BTreeMap;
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
    let book = ck_economy::contracts::ContractBook::default();
    let mut morning = plan_place_morning_at(
        &rules,
        &place,
        &book,
        &prices,
        date,
        &today,
        &BTreeMap::new(),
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
    let stage = ck_economy_consumption::daily_stage::RawPlaceDay {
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
    let raw = stage.settle(&mut place).unwrap();
    assert_eq!(raw.level_factors_pm[index], [1000]);
    let definition = rules.buildings.iter().find(|b| b.id == "smithy").unwrap();
    let rates =
        ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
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
