use super::*;
use crate::swap_tests::good;

fn q(n: i128, d: i128) -> ExactRatio {
    ExactRatio::from_signed(n, d)
}

/// A farm with one level of a method, empty, in a place of 769.
fn farm(rules: &Rules, method: &str) -> crate::BuildingState {
    let mut place = crate::swap_tests::place(rules, 1);
    let farm = crate::swap_tests::add_building(rules, &mut place, "farm", 1);
    let definition = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let mut farm = place.buildings.remove(farm);
    farm.method_levels = definition
        .methods
        .iter()
        .map(|item| u32::from(item.id == method))
        .collect();
    crate::fixtures::sync_levels(rules, &mut farm);
    farm
}

fn prices(rules: &Rules) -> Vec<u64> {
    rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect()
}

fn month(rules: &Rules, farm: &crate::BuildingState) -> RecipeMonth {
    RecipeMonth::new(rules, farm, 769, &prices(rules), &farm.stock).unwrap()
}

#[test]
fn a_pan_has_a_gap_for_fuel_and_one_for_containers() {
    let rules = crate::fixtures::shipped();
    let [wood, turf, tallow] = ["hardwood", "peat", "tallow"].map(|id| good(&rules, id));
    let farm = farm(&rules, "salt_boiling");
    let mut month = month(&rules, &farm);
    // 503 lb of salt in thirty of the year's days: 153 of them at the pan, 40 lb each.
    let salt = q(153 * 40 * 30, 365);
    assert_eq!(month.0.len(), 2);
    assert_eq!(month.0[0].month, &salt * q(127, 2000));
    assert_eq!(month.0[1].month, &salt * q(1, 2000));
    assert_eq!(
        [wood, turf, tallow].map(|good| month.room(good).unwrap()),
        [33, 46, 0]
    );
    // A whole load serves one of the two.
    month.fill(wood, 32).unwrap();
    assert_eq!([wood, turf].map(|good| month.room(good).unwrap()), [1, 0]);
    month.fill(wood, 1).unwrap();
    assert_eq!(month.room(wood).unwrap(), 0);
}

#[test]
fn alternatives_are_packed_for_the_batches_of_the_month_that_run() {
    let mut rules = crate::fixtures::shipped();
    for item in &mut rules.goods {
        if item.id == "sheep_milk" {
            item.spoil_ppm = 0;
        }
    }
    let [wood, sheep] = ["hardwood", "sheep_milk"].map(|id| good(&rules, id));
    let mut farm = farm(&rules, "cheese_making");
    let (year, _) = super::super::annual_targets_parts(
        &rules,
        rules.buildings.iter().find(|def| def.id == "farm").unwrap(),
        &farm,
        769,
        &prices(&rules),
    )
    .unwrap();
    // The purposes are milk and salt for each kind of cheese; a pound of cheese takes 1/32 of salt and 1/2000 of a container.
    let packed = |month: &RecipeMonth| month.0.last().unwrap().month.clone();
    let empty = packed(&month(&rules, &farm));
    let whole = |at: usize| &year[at].target * q(32, 2000) * q(30, 365);
    assert!(empty == whole(1) || empty == whole(3), "{empty}");
    // A year of the other milk makes the other cheese, and only its containers are needed.
    farm.stock[sheep] = 100_000;
    farm.stock[good(&rules, "sea_salt")] = 100_000;
    let other = month(&rules, &farm);
    assert_eq!(other.0.len(), 1);
    assert!(packed(&other) == whole(1) || packed(&other) == whole(3));
    assert_eq!(other.room(wood).unwrap(), 1);
}

#[test]
fn the_year_s_plan_bounds_the_month_and_milk_counts_for_every_species() {
    let rules = crate::fixtures::shipped();
    let [cow, sheep] = ["cow_milk", "sheep_milk"].map(|id| good(&rules, id));
    let mut farm = farm(&rules, "butter_making");
    let days = month(&rules, &farm).room(cow).unwrap();
    // Ten gallons of sheep's milk make as much butter as seventeen of cow's.
    farm.stock[sheep] = 10;
    let mut held = month(&rules, &farm);
    let rooms = |month: &RecipeMonth| [cow, sheep].map(|good| month.room(good).unwrap());
    assert_eq!(rooms(&held), [days - 17, ((days - 17) * 10).div_ceil(17)]);
    held.fill(cow, 4).unwrap();
    assert_eq!(rooms(&held), [days - 21, ((days - 21) * 10).div_ceil(17)]);
    // What the walls take of the stock is not there for the month, but the year has it all.
    farm.stock[sheep] = 100_000;
    let bound = RecipeMonth::new(
        &rules,
        &farm,
        769,
        &prices(&rules),
        &vec![0; rules.goods.len()],
    );
    assert_eq!(bound.unwrap().room(cow).unwrap(), 0);
}
