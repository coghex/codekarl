//! Shared supply test fixtures and exact-ratio helpers.

use super::*;

#[cfg(test)]
pub(super) fn q(n: i64, d: i64) -> ExactRatio {
    ExactRatio::from_signed(i128::from(n), i128::from(d))
}

#[cfg(test)]
pub(super) fn class(id: &str, target: ExactRatio) -> Purpose {
    Purpose {
        input: Input::Class {
            id: id.into(),
            quality: BTreeMap::new(),
        },
        target,
        daily_use: None,
        backed: BTreeMap::new(),
        makes: Vec::new(),
    }
}

#[expect(
    clippy::unwrap_used,
    reason = "test-fixture helper shared via test-fixtures"
)]
pub(super) fn rules() -> Rules {
    Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
        .unwrap()
}

// These generic assignment tests deliberately use one good in two classes.
#[cfg(test)]
pub(super) fn generic_test_wood_tool(rules: &mut Rules) {
    let good = rules
        .goods
        .iter_mut()
        .find(|good| good.id == "hardwood")
        .unwrap();
    good.tags.push("tools".into());
    good.supplies.insert("tools".into(), 1000);
}

#[cfg(test)]
pub(super) fn cold_plan(
    rules: &Rules,
    place: &crate::PlaceState,
    index: usize,
    prices: &[u64],
) -> StockPlan {
    let building = &place.buildings[index];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    let targets = annual_targets(rules, definition, building, place.supply_year, prices).unwrap();
    plan_stock(rules, building, prices, &targets).unwrap()
}

#[cfg(test)]
pub(super) fn cheese_plan_fixture() -> (Rules, crate::PlaceState, usize, Vec<u64>) {
    use crate::fixtures::{add_building, good, place};
    let mut rules = rules();
    // These CK-523 allocation fixtures isolate alternative work from spoilage;
    // the CK-518 cases set their rates explicitly.
    for item in &mut rules.goods {
        if matches!(item.id.as_str(), "cow_milk" | "sheep_milk") {
            item.spoil_ppm = 0;
        }
    }
    let mut place = place(&rules, 1);
    place.supply_year = 769;
    let farm = add_building(&rules, &mut place, "farm", 1);
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let cheese = def
        .methods
        .iter()
        .position(|method| method.id == "cheese_making")
        .unwrap();
    place.buildings[farm].method_levels[cheese] = 1;
    place.buildings[farm]
        .level_records
        .push(crate::fixtures::level(
            0,
            u32::try_from(cheese).unwrap(),
            None,
            13,
        ));
    let mut prices = place.prices_milli.clone();
    prices[good(&rules, "cow_milk")] = 1;
    prices[good(&rules, "sheep_milk")] = 2;
    prices[good(&rules, "sea_salt")] = 1;
    // The price of the milk alone decides which cheese it buys for.
    prices[good(&rules, "sheep_cheese")] = prices[good(&rules, "cow_cheese")];
    (rules, place, farm, prices)
}

/// Shared supply fixture for daily price and owner-draw tests.
#[expect(
    clippy::unwrap_used,
    reason = "test-fixture helper shared via test-fixtures"
)]
pub(crate) fn survival_draw_fixture() -> (Rules, crate::PlaceState, usize, usize) {
    use crate::fixtures::{add_building, good, own, place};
    let rules = rules();
    let mut place = place(&rules, 1);
    let farm = add_building(&rules, &mut place, "farm", 2);
    own(&mut place, farm, 0, 1);
    let method = rules
        .buildings
        .iter()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].units = 100;
    place.buildings[farm].method_levels[method] = 2;
    for number in 0..2 {
        place.buildings[farm]
            .level_records
            .push(crate::fixtures::level(
                number,
                u32::try_from(method).unwrap(),
                Some("pasture"),
                13,
            ));
    }
    let definition = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    for record in &mut place.buildings[farm].level_records {
        record.unpaid_work =
            crate::seasonal_accounts(&rules, definition, &definition.methods[method]);
    }
    let wood = good(&rules, "hardwood");
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].stock[wood] = 9;
    place.pops[0].consumption.comfort_milli = 0;
    place.pops[0].consumption.hearth_milli = 600;
    place.dh_months = vec![0; 12];
    place.dh_months[0] = 61_277;
    assert_eq!(
        fuel::fuel_year_target(&rules, &place, &place.pops[0]).unwrap(),
        9_700
    );
    assert_eq!(
        fuel::comfort_target(&rules, &place, &place.pops[0]).unwrap(),
        1_200
    );
    place.buildings[farm].stock[wood] = 2;
    (rules, place, farm, wood)
}
