//! The whole ledger: every unit is in exactly one account.

use super::*;

fn rules() -> Rules {
    let mut rules = shipped();
    let method = method_of(farm_def(&mut rules), "butter_making");
    method.recipes = vec![recipe("oats", "butter")];
    method.containers_per_output.clear();
    method.gear_annual_milli.insert("tools".into(), 72_876);
    rules
}

/// One pop, a storehouse with accounts, a working farm, a barn and an abandoned farm, each holding something.
fn village(rules: &Rules) -> (PlaceState, usize, usize, usize, usize) {
    let (mut place, farm) = place_with(rules, "farm", &[("butter_making", 1)]);
    let house = storehouse(rules, &mut place);
    let barn = add_building(rules, &mut place, "barn", 1);
    place.buildings[barn].storage = Some(crate::StorageIdentity {
        owner_type: "peasant".into(),
    });
    let gone = add_building(rules, &mut place, "farm", 0);
    place.buildings[gone].abandoned = true;
    place.buildings[gone].stock.fill(7);
    place.buildings[farm].stock[good(rules, "oats")] = 50;
    place.buildings[farm].stock[good(rules, "iron_tools")] = 10;
    place.buildings[barn].stock[good(rules, "barley")] = 40;
    place.buildings[barn].stock[good(rules, "iron_tools")] = 5;
    let accounts = place.buildings[house].storehouse_accounts.as_mut().unwrap();
    accounts.communal[good(rules, "peat")] = 30;
    accounts.communal[good(rules, "iron_tools")] = 20;
    accounts.pops[0][good(rules, "wool")] = 9;
    for (id, held) in [("barley", 100), ("hardwood", 100), ("hides", 4)] {
        place.pops[0].stock[good(rules, id)] = held;
    }
    (place, farm, house, barn, gone)
}

fn household() -> Household {
    Household {
        daily_kcal: 2_400,
        daily_heat_milli: 1_000,
        daily_wear_tenths: 100,
        ..Household::default()
    }
}

/// The units of one row that the five accounts hold between them.
fn accounted(protection: &Protection, holding: Holding, index: usize) -> u64 {
    let building = match holding {
        Holding::Communal(building) | Holding::Building(building) => Some(building),
        _ => None,
    };
    let kept = |accounts: &BTreeMap<(usize, usize), Vec<u64>>| -> u64 {
        accounts
            .iter()
            .filter(|((owner, _), _)| Some(*owner) == building)
            .map(|(_, row)| row[index])
            .sum()
    };
    protection.free[&holding][index]
        + protection.reserved_household[&holding][index]
        + kept(&protection.reserved_recipe)
        + kept(&protection.reserved_upkeep)
        + building
            .and_then(|building| protection.reserved_light.get(&building))
            .map_or(0, |row| row[index])
}

#[test]
fn every_unit_is_in_one_account_and_each_account_is_used() {
    let rules = rules();
    let (place, farm, _, _, gone) = village(&rules);
    let stock = stock_rows(&place).unwrap();
    let protection = compute_protection(&rules, &place, &stock, YEAR, Some(&household())).unwrap();
    for (&holding, row) in &stock {
        for (index, &given) in row.iter().enumerate() {
            assert_eq!(
                accounted(&protection, holding, index),
                given,
                "{holding:?} {index}"
            );
        }
    }
    assert!(protection.free.values().flatten().any(|&units| units > 0));
    assert!(!protection.reserved_recipe.is_empty());
    assert!(!protection.reserved_upkeep.is_empty());
    assert!(
        protection
            .reserved_household
            .values()
            .flatten()
            .any(|&units| units > 0)
    );
    assert!(
        protection
            .reserved_recipe
            .keys()
            .all(|(building, _)| *building != gone)
    );
    assert!(
        protection
            .reserved_recipe
            .keys()
            .any(|(building, _)| *building == farm)
    );
}

#[test]
fn without_step_r2_the_household_account_is_zero_and_the_rest_is_unchanged() {
    let rules = rules();
    let (place, ..) = village(&rules);
    let with = compute(&rules, &place, YEAR, Some(&household()));
    let without = compute(&rules, &place, YEAR, None);
    assert!(
        without
            .reserved_household
            .values()
            .flatten()
            .all(|&units| units == 0)
    );
    assert_eq!(
        without.reserved_household.keys().collect::<Vec<_>>(),
        with.reserved_household.keys().collect::<Vec<_>>()
    );
    assert_eq!(without.reserved_recipe, with.reserved_recipe);
    assert_eq!(without.reserved_upkeep, with.reserved_upkeep);
}

#[test]
fn an_abandoned_building_and_a_storehouses_physical_stock_are_in_no_account() {
    let rules = rules();
    let (place, _, house, _, gone) = village(&rules);
    let protection = compute(&rules, &place, YEAR, Some(&household()));
    for rows in [&protection.free, &protection.reserved_household] {
        assert!(!rows.contains_key(&Holding::Building(gone)));
        assert!(!rows.contains_key(&Holding::Building(house)));
    }
    assert!(
        protection
            .reserved_upkeep
            .keys()
            .all(|(building, _)| *building != gone)
    );
}

#[test]
fn the_ledger_changes_nothing_and_a_second_call_is_equal() {
    let rules = rules();
    let (place, ..) = village(&rules);
    let before = format!("{place:?}");
    let first = compute(&rules, &place, YEAR, Some(&household()));
    assert_eq!(format!("{place:?}"), before);
    assert_eq!(compute(&rules, &place, YEAR, Some(&household())), first);
}

#[test]
fn rows_that_do_not_match_the_holdings_are_refused() {
    let rules = rules();
    let (place, ..) = village(&rules);
    let mut stock = stock_rows(&place).unwrap();
    stock.remove(&Holding::Pop(0));
    assert!(compute_protection(&rules, &place, &stock, YEAR, None).is_err());
    let mut stock = stock_rows(&place).unwrap();
    stock.get_mut(&Holding::Pop(0)).unwrap().pop();
    assert!(compute_protection(&rules, &place, &stock, YEAR, None).is_err());
}
