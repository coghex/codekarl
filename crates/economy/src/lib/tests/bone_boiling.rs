//! Tallow boiled out of old bones, on fuel the homes can spare (CK-809).

use super::*;
use crate::contracts::ContractBook;
use crate::fixtures::bone_boiling::{
    BOILER, asked_in_the_morning, farm, for_the_look, good, method, month_of_heat,
};
pub(crate) use crate::fixtures::rules_without_farm_upkeep;
use crate::fuel::after_homes;
use crate::supply;
use crate::swap_tests;
use std::collections::BTreeMap;

#[test]
fn ck809_the_boiler_leaves_what_other_work_claims() {
    let rules = shipped_rules();
    let store = [("bone", 200), ("hardwood", 30), ("peat", 2)];
    let place = farm(&rules, &["bone_boiling", "fish_curing"], &store);
    let building = &place.buildings[0];
    let prices = &place.prices_milli;
    let spare = after_homes::spare_fuel(&rules, building, 768, prices).unwrap();
    let claims = supply::claimed_stock(&rules, building, 768, prices).unwrap();
    for id in ["hardwood", "peat"] {
        let index = good(&rules, id);
        let held = spare[&u32::try_from(index).unwrap()];
        assert_eq!(
            held.claimed + held.left,
            building.stock[index] * 1000,
            "{id}"
        );
        assert!(claims.whole[index] <= building.stock[index]);
    }
    let bare = farm(&rules, &BOILER, &store);
    let alone = after_homes::spare_fuel(&rules, &bare.buildings[0], 768, prices).unwrap();
    let left = |spare: &fuel::SpareFuel| spare.values().map(|held| held.left).sum::<u64>();
    assert!(left(&spare) < left(&alone));
}

#[test]
fn ck809_a_claim_is_used_before_the_spare_fuel() {
    let mut spare = BTreeMap::from([(
        3,
        after_homes::Spare {
            claimed: 700,
            left: 500,
            ..after_homes::Spare::default()
        },
    )]);
    after_homes::spend(&mut spare, 3, 600, false);
    assert_eq!(
        spare[&3],
        after_homes::Spare {
            claimed: 100,
            left: 500,
            ..after_homes::Spare::default()
        }
    );
    after_homes::spend(&mut spare, 3, 200, false);
    assert_eq!(
        spare[&3],
        after_homes::Spare {
            claimed: 0,
            left: 400,
            ..after_homes::Spare::default()
        }
    );
    after_homes::spend(&mut spare, 3, 150, true);
    assert_eq!(
        spare[&3],
        after_homes::Spare {
            claimed: 0,
            left: 250,
            ..after_homes::Spare::default()
        }
    );
}

#[test]
fn ck809_no_fuel_is_ordered_for_the_boiler_and_bone_is() {
    let rules = shipped_rules();
    let place = farm(&rules, &BOILER, &[]);
    let definition = rules.buildings.iter().find(|kind| kind.id == "farm");
    let building = &place.buildings[0];
    let prices = &place.prices_milli;
    let targets =
        supply::annual_targets(&rules, definition.unwrap(), building, 768, prices).unwrap();
    let bone = good(&rules, "bone");
    let of = |wanted: &dyn Fn(&supply::Input) -> bool| {
        let mut found = targets.iter().filter(|purpose| wanted(&purpose.input));
        let target = found.next().unwrap().target.clone();
        assert!(found.next().is_none());
        target
    };
    // 366 days of ten batches, each of twenty pounds.
    assert_eq!(
        of(&|input| matches!(input, supply::Input::Good(good) if *good == bone)),
        73_200.into()
    );
    let fuels: Vec<_> = targets
        .iter()
        .filter(|purpose| matches!(&purpose.input, supply::Input::Class { id, .. } if id == "fuel"))
        .map(|purpose| purpose.target.clone())
        .collect();
    assert_eq!(fuels, vec![0.into(), 0.into()]);
    let soap_tallow = of(
        &|input| matches!(input, supply::Input::Good(good) if *good == fixtures::good(&rules, "tallow")),
    );
    assert_eq!(soap_tallow, 0.into());
}

#[test]
fn ck809_the_boiler_makes_no_room_for_fuel() {
    let rules = shipped_rules();
    let cap = |level: &str, id: &str| {
        let place = farm(&rules, &[level], &[]);
        let building = &place.buildings[0];
        let cap = daily_capacity::good_cap(&rules, building, good(&rules, id)).unwrap();
        assert_eq!(
            cap,
            building_good_cap(&rules, building, good(&rules, id)).unwrap()
        );
        cap
    };
    for (id, units) in [("peat", 8), ("manure", 2)] {
        assert_eq!(cap("bone_boiling", id), units, "{id}");
        assert_eq!(cap("meat_salting", id), units, "{id}");
    }
}

#[test]
fn ck809_the_rules_take_the_mark_only_beside_a_fuel() {
    let shipped = shipped_rules();
    let marked = shipped.buildings.iter().flat_map(|kind| {
        let methods = kind.methods.iter().filter(|method| method.fuel_after_homes);
        methods.map(|method| (kind.id.as_str(), method.id.as_str()))
    });
    let four = ["farm", "monastery", "nunnery", "demesne"].map(|kind| (kind, "bone_boiling"));
    assert_eq!(marked.collect::<Vec<_>>(), four);

    let refused = |change: &dyn Fn(&mut Method)| {
        let mut rules = shipped_rules();
        let boiler = method(&rules, "bone_boiling");
        let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
        change(&mut farm.unwrap().methods[boiler]);
        let error = rules.validate("economy rules").unwrap_err();
        assert!(
            error.problem.contains("fuel_after_homes"),
            "{}",
            error.problem
        );
    };
    refused(&|method| method.recipes[0].extra_inputs.clear());
    refused(&|method| method.recipes[0].input = RecipeInput::Good("hardwood".into()));
    refused(&|method| {
        let twice = method.recipes[0].extra_inputs[0].clone();
        method.recipes[0].extra_inputs.push(twice);
    });
}

#[test]
fn ck820_fuel_after_homes_allows_non_home_fuel_good_and_refuses_home_fuel() {
    let mut rules = shipped_rules();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let boiler = farm
        .methods
        .iter()
        .find(|method| method.id == "bone_boiling")
        .unwrap();
    assert!(boiler.fuel_after_homes);
    assert_eq!(boiler.recipes.len(), 2);

    // Non-home-fuel good (tallow) as primary input passes validation.
    rules.validate("economy rules").unwrap();

    // Home-fuel good (peat) as primary input is refused.
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let boiler = farm
        .methods
        .iter_mut()
        .find(|method| method.id == "bone_boiling")
        .unwrap();
    boiler.recipes[1].input = RecipeInput::Good("peat".into());
    let error = rules.validate("economy rules").unwrap_err();
    assert!(
        error.problem.contains("fuel_after_homes"),
        "{}",
        error.problem
    );
}

#[test]
fn ck809_a_farm_nobody_owns_has_nobody_to_ask() {
    let rules = shipped_rules();
    let mut place = farm(&rules, &BOILER, &[]);
    place.pops[0].consumption.hearth_milli = 0;
    let asked = |place: &PlaceState| {
        let book = ContractBook::default();
        let locks = contracts::PlaceEstateLocks::snapshot(place, &book).unwrap();
        after_homes::homes_have_a_month(&rules, place, 0, &locks).unwrap()
    };
    assert!(!asked(&place));
    swap_tests::own(&mut place, 0, 0, 0);
    let (shares, _) = resolved_owner_shares_readonly(&place, 0).unwrap();
    assert!(shares.iter().all(|&share| share == 0), "{shares:?}");
    assert!(asked(&place));
}

#[test]
fn ck809_a_months_reserve_beside_a_curer_keeps_bone_and_no_fuel_for_the_boiler() {
    let rules = shipped_rules();
    let store = [
        ("bone", 90_000),
        ("hardwood", 900),
        ("peat", 9000),
        ("white_fish", 90_000),
        ("sea_salt", 90_000),
    ];
    let reserve = |levels: &[&str]| {
        let place = farm(&rules, levels, &store);
        let building = &place.buildings[0];
        let month = ck_sim::exact_ratio::ExactRatio::from_signed(30, 366);
        let prices = &place.prices_milli;
        supply::reserve::thirty_day_reserve(&rules, building, 768, prices, &month, &building.stock)
            .unwrap()
    };
    let alone = reserve(&["fish_curing"]);
    let mut both = reserve(&["fish_curing", "bone_boiling"]);
    let boiler = method(&rules, "bone_boiling");
    let row = both.recipes.iter().position(|row| row.0 == boiler).unwrap();
    let (_, units) = both.recipes.remove(row);
    // A month of 73,200 pounds a year.
    assert_eq!(units[good(&rules, "bone")], 6000);
    assert_eq!(units.iter().sum::<u64>(), 6000);
    assert!(!alone.recipes.is_empty());
    assert_eq!(both.recipes, alone.recipes);
}

#[test]
fn ck809_a_look_burns_no_locked_wood_and_counts_no_locked_heat() {
    let rules = rules_without_farm_upkeep();
    let wood = good(&rules, "hardwood");
    let free = ContractBook::default();
    let mut place = farm(&rules, &[], &[("hardwood", 4)]);
    place.pops[0].id = 42;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    // The farm's four loads belong to the estate; one more comes free.
    let mut one_free = place.clone();
    one_free.buildings[0].stock[wood] += 1;
    asked_in_the_morning(&rules, &mut one_free, &book);
    assert_eq!(for_the_look(&rules, &mut one_free, &book), [1000]);
    let mut without = one_free.clone();
    asked_in_the_morning(&rules, &mut without, &free);
    assert_eq!(for_the_look(&rules, &mut without, &free), [5000]);

    // The home's month of heat is all in loads that the estate holds.
    let mut home = farm(&rules, &[], &[]);
    home.pops[0].id = 42;
    home.pops[0].consumption.hearth_milli = 0;
    home.pops[0].stock[wood] = month_of_heat(&rules, &home, 0).div_ceil(1000);
    let mut book = ContractBook::default();
    book.capture_estate(&home, 0).unwrap();
    home.buildings[0].stock[wood] = 5;
    asked_in_the_morning(&rules, &mut home, &free);
    assert_eq!(for_the_look(&rules, &mut home, &free), [5000]);
    asked_in_the_morning(&rules, &mut home, &book);
    assert_eq!(
        home.buildings[0].recipe_state.look_fuel,
        fuel::LookFuel::Refused
    );
    assert!(for_the_look(&rules, &mut home, &book).is_empty());
}

#[test]
fn ck809_the_evenings_look_keeps_the_mornings_answer() {
    let rules = rules_without_farm_upkeep();
    let wood = good(&rules, "hardwood");
    let book = ContractBook::default();
    // A home short in the morning and warm in the evening.
    let mut cold = farm(&rules, &[], &[("hardwood", 5)]);
    let line = cold.pops[0].consumption.hearth_milli;
    cold.pops[0].consumption.hearth_milli = line - 1;
    asked_in_the_morning(&rules, &mut cold, &book);
    cold.pops[0].consumption.hearth_milli = line;
    assert!(for_the_look(&rules, &mut cold, &book).is_empty());
    // The next morning has its own answer, and so has a look outside the day.
    after_homes::forget(&mut cold);
    assert_eq!(
        cold.buildings[0].recipe_state.look_fuel,
        fuel::LookFuel::NotAsked
    );
    assert_eq!(for_the_look(&rules, &mut cold, &book), [5000]);
    // Warm in the morning and short in the evening: the morning's yes holds.
    asked_in_the_morning(&rules, &mut cold, &book);
    cold.pops[0].consumption.hearth_milli = 0;
    assert_eq!(for_the_look(&rules, &mut cold, &book), [5000]);

    // Wood that comes during the day is not spare today; wood that goes is gone.
    let mut later = farm(&rules, &[], &[]);
    asked_in_the_morning(&rules, &mut later, &book);
    later.buildings[0].stock[wood] = 5;
    assert!(for_the_look(&rules, &mut later, &book).is_empty());
    let mut more = farm(&rules, &[], &[("hardwood", 2)]);
    asked_in_the_morning(&rules, &mut more, &book);
    more.buildings[0].stock[wood] = 7;
    assert_eq!(for_the_look(&rules, &mut more.clone(), &book), [2000]);
    more.buildings[0].stock[wood] = 1;
    assert_eq!(for_the_look(&rules, &mut more, &book), [1000]);
}

#[test]
fn ck809_a_look_pays_once_for_what_is_burnt() {
    let mut spare = BTreeMap::from([(3, after_homes::Spare::default())]);
    let mut take = |opened, milli, units, own| {
        let taken = after_homes::Taken {
            opened,
            milli,
            units,
            internal: 0,
        };
        after_homes::reckon(&mut spare, 3, taken, own).unwrap()
    };
    // The boiler pays for wood that lay open, and other work does not.
    assert_eq!(take(400, 272, 0, true), 272);
    assert_eq!(take(128, 28, 0, false), 0);
    // It opens a load and pays for its part; other work then pays for what it uses of the rest.
    assert_eq!(take(100, 300, 1, true), 300);
    assert_eq!(take(800, 500, 0, false), 500);
    // Other work opens a load, which it pays for whole; the boiler pays nothing for the rest of that one.
    assert_eq!(take(300, 400, 1, false), 300);
    assert_eq!(take(900, 272, 0, true), 0);
    // By use 272 + 300 + 500 + 300; of the two loads opened, the boiler's is not paid for as such.
    assert_eq!(after_homes::paid_by_use(Some(&spare), 3), (1372, 1));
}
