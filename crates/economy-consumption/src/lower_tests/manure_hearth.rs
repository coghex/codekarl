//! Manure in the hearth, the extra fire and the market, in play.

use crate::fixtures::hearths::{cold_homes, fire};
use crate::{EconomyState, PlaceState, Rules};
use ck_economy::contracts::PlaceEstateLocks;
use ck_economy::fixtures::hearths::{FUELS, MANURE, homes, only_fuels, stock_of};
use ck_economy::fixtures::{add_building, good as at, own, shipped, storehouse, world};
use ck_sim::Canonical;

/// The rules without extra fires, where a person needs this much heat on a day without cold.
fn heat_rules(need: u64) -> Rules {
    let mut rules = shipped();
    rules.comfort_heat_pm = 0;
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = need;
    }
    rules
}

fn hold(rules: &Rules, stock: &mut [u64], units: [u64; 3]) {
    for (id, units) in FUELS.iter().zip(units) {
        stock[at(rules, id)] = units;
    }
}

#[test]
fn a_home_burns_wood_then_manure_then_tallow_whatever_they_cost() {
    for (need, opened, hearth) in [(1110, [1, 1, 1], 12), (1050, [1, 1, 0], 50)] {
        let rules = heat_rules(need);
        let mut place = homes(&rules, 1);
        hold(&rules, &mut place.pops[0].stock, [1, 1, 1]);
        let burned = fire(&rules, &mut place, 0, 0, &mut PlaceEstateLocks::default());
        assert_eq!(burned, opened);
        let pop = &place.pops[0];
        assert_eq!(pop.consumption.hearth_milli, hearth);
        assert_eq!(stock_of(&rules, &pop.stock)[2], 1 - opened[2]);
        assert_eq!(pop.consumption.fuel_burned_month, need);
        assert_eq!(pop.consumption.niceties_centi, 0);
    }
}

#[test]
fn an_owner_draws_wood_before_manure_in_each_building() {
    // A year's target of 730 is one load of wood or eight bundles.
    let rules = heat_rules(2);
    let good = |id: &str| u32::try_from(at(&rules, id)).unwrap();
    let owned = |place: &mut PlaceState, units: [u64; 3]| {
        let farm = add_building(&rules, place, "farm", 1);
        place.buildings[farm].heir = Some(0);
        hold(&rules, &mut place.buildings[farm].stock, units);
        farm
    };
    let mut place = homes(&rules, 1);
    let farm = owned(&mut place, [1, 20, 100]);
    let mut locked = place.clone();
    assert_eq!(
        fire(&rules, &mut place, 0, 0, &mut PlaceEstateLocks::default()),
        [1, 0, 0]
    );
    assert_eq!(stock_of(&rules, &place.buildings[farm].stock), [0, 20, 100]);
    // Locked wood is passed over, for the manure beside it.
    let mut locks = PlaceEstateLocks::default();
    locks
        .reserve_building_good(farm, good("hardwood"), 1, 0, 1)
        .unwrap();
    assert_eq!(fire(&rules, &mut locked, 0, 0, &mut locks), [0, 1, 0]);
    assert_eq!(
        stock_of(&rules, &locked.buildings[farm].stock),
        [1, 12, 100]
    );
    // The order of the buildings comes first: the manure of the first is taken before the wood of the second. But at home the
    // wood burns first.
    let mut two = homes(&rules, 1);
    let first = owned(&mut two, [0, 3, 0]);
    let second = owned(&mut two, [1, 0, 0]);
    assert_eq!(
        fire(&rules, &mut two, 0, 0, &mut PlaceEstateLocks::default()),
        [1, 0, 0]
    );
    assert_eq!(stock_of(&rules, &two.buildings[first].stock), [0; 3]);
    assert_eq!(stock_of(&rules, &two.buildings[second].stock), [0; 3]);
    assert_eq!(stock_of(&rules, &two.pops[0].stock), [0, 3, 0]);
}

#[test]
fn a_storehouse_gives_each_owner_wood_before_manure_within_its_part() {
    let rules = heat_rules(2);
    let mut place = homes(&rules, 2);
    // The storehouse serves the farmers of the place, of whom each home has one.
    let farm = add_building(&rules, &mut place, "farm", 1);
    for pop in 0..2 {
        own(&mut place, farm, pop, 1);
    }
    let house = storehouse(&rules, &mut place);
    let units = [2, 20, 0];
    hold(&rules, &mut place.buildings[house].stock, units);
    let accounts = place.buildings[house].storehouse_accounts.as_mut().unwrap();
    hold(&rules, &mut accounts.communal, units);
    // Its part is one load and ten bundles; a day that needs more than the load takes some of the bundles too.
    let mut rules = rules;
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 3;
    }
    fire(&rules, &mut place, 0, 0, &mut PlaceEstateLocks::default());
    let left = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(stock_of(&rules, &left.communal), [1, 19, 0]);
    assert_eq!(stock_of(&rules, &place.pops[0].stock), [0, 1, 0]);
}

#[test]
fn a_cold_home_takes_its_workshops_wood_before_the_manure_beside_it() {
    let rules = heat_rules(20);
    let mut place = homes(&rules, 1);
    let shop = ck_economy::craft_workshop(&rules, 1, "wright", 1, Some("gaelic".into())).unwrap();
    place.buildings.push(shop);
    place.pops[0].employment.push(crate::Employment::default());
    place.buildings[0].opening_owner = Some(0);
    let wood = at(&rules, "hardwood");
    let mut view = place.clone();
    let want = ck_economy::supply::building_plan(&rules, &place, &mut view, 0, &place.prices_milli)
        .unwrap()
        .unwrap()
        .wants[wood];
    assert!(want > 0);
    // Three loads are part of the month's materials, so only the pass for a cold home reaches them; its near need is one load.
    place.buildings[0].stock[wood] = 3;
    assert_eq!(
        fire(&rules, &mut place, 0, 0, &mut PlaceEstateLocks::default()),
        [1, 0, 0]
    );
    let taken = 3 - place.buildings[0].stock[wood];
    assert_eq!(taken, 1);
    // With manure in the shop, which is nobody's material, the home takes its own limit of twenty and leaves the month alone.
    let mut both = homes(&rules, 1);
    both.buildings.push(place.buildings[0].clone());
    both.pops[0].employment.push(crate::Employment::default());
    hold(&rules, &mut both.buildings[0].stock, [3, 80, 0]);
    fire(&rules, &mut both, 0, 0, &mut PlaceEstateLocks::default());
    assert_eq!(stock_of(&rules, &both.buildings[0].stock), [3, 60, 0]);
}

#[test]
fn manure_alone_keeps_out_cold_and_makes_no_extra_fire() {
    let rules = only_fuels(&[MANURE]);
    let mut place = cold_homes(&rules, 1);
    place.pops[0].stock[at(&rules, MANURE)] = 200;
    crate::fuel::assign_comfort(&rules, &mut place).unwrap();
    assert_eq!(place.pops[0].consumption.comfort_milli, 0);
    let burned = fire(
        &rules,
        &mut place,
        0,
        2400,
        &mut PlaceEstateLocks::default(),
    );
    assert_eq!(burned, [0, 2, 0], "114 of heat and no more");
    assert_eq!(place.pops[0].consumption.niceties_centi, 0);
    assert_eq!(place.pops[0].cold_state.cover_pm, 1000);

    // With wood the fire is of wood, and the same need is met as well.
    let rules = shipped();
    let mut place = cold_homes(&rules, 1);
    hold(&rules, &mut place.pops[0].stock, [2, 200, 0]);
    crate::fuel::assign_comfort(&rules, &mut place).unwrap();
    let burned = fire(
        &rules,
        &mut place,
        0,
        2400,
        &mut PlaceEstateLocks::default(),
    );
    assert_eq!(burned, [1, 0, 0]);
    let pop = &place.pops[0].consumption;
    assert_eq!((pop.hearth_milli, pop.comfort_milli), (839, 423));
    assert_eq!(pop.niceties_centi, 5);
    assert_eq!(place.pops[0].cold_state.cover_pm, 1000);
}

#[test]
fn a_home_sells_only_the_load_beyond_its_year_and_its_reserve() {
    let rules = shipped();
    let mut place = cold_homes(&rules, 1);
    hold(&rules, &mut place.pops[0].stock, [8, 20, 0]);
    crate::fuel::assign_comfort(&rules, &mut place).unwrap();
    assert_eq!(place.pops[0].consumption.comfort_milli, 470);
    let spare = |place: &PlaceState| {
        let stock = &place.pops[0].stock;
        let spare = crate::fuel::fuel_spare(&rules, stock, 0, 8710, &place.prices_milli).unwrap();
        stock_of(&rules, &spare)
    };
    let wood = at(&rules, "hardwood");
    assert_eq!(spare(&place)[0], 1);
    place.pops[0].stock[wood] -= 1;
    crate::fuel::debit_comfort_first(&rules, &mut place.pops[0], wood, 1);
    assert_eq!(spare(&place)[0], 0);
    crate::fuel::assign_comfort(&rules, &mut place).unwrap();
    let pop = &place.pops[0];
    assert_eq!(
        ck_economy::fuel::fuel_holding(&rules, &pop.stock, 0).unwrap(),
        9000
    );
    assert_eq!(pop.consumption.comfort_milli, 470);
}

#[test]
fn giving_manure_away_spends_the_reserve_and_a_new_day_clears_what_it_cannot_back() {
    let rules = shipped();
    let mut place = cold_homes(&rules, 1);
    let manure = at(&rules, MANURE);
    place.pops[0].stock[manure] = 10;
    place.pops[0].consumption.comfort_milli = 900;
    crate::fuel::debit_comfort_first(&rules, &mut place.pops[0], manure, 6);
    place.pops[0].stock[manure] -= 6;
    let state = world(vec![place]);
    let mut loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    ck_economy::validate_fuel_state(&rules, &loaded).unwrap();
    let pop = &loaded.places[0].pops[0];
    assert_eq!(
        ck_economy::fuel::fuel_holding(&rules, &pop.stock, 0).unwrap(),
        400
    );
    assert_eq!(pop.consumption.comfort_milli, 300);
    crate::fuel::assign_comfort(&rules, &mut loaded.places[0]).unwrap();
    assert_eq!(loaded.places[0].pops[0].consumption.comfort_milli, 0);
}
