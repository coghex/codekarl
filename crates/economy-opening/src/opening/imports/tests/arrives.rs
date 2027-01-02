//! C. What arrives.

use std::collections::BTreeMap;

use super::common::{Table, add_workshop, good, handoff, ok, place, recipe_of, rules, state};
use crate::opening::imports::ship::best_quantity;

/// (spoilage ppm, days, most sent, room) -> (sent, arrived, age) for the four shipments of design §9.2.
#[test]
fn the_four_shipments_of_the_design_are_chosen_as_it_works_them() {
    for ((rate, days, most, room), (sent, arrived, age)) in [
        ((150_000, 3, 207, 115), (187, 115, 300_000)),
        ((70_000, 2, 629, 532), (615, 532, 90_000)),
        ((400_000, 3, 9, 2), (6, 2, 800_000)),
        ((300_000, 4, 19, 5), (18, 5, 800_000)),
    ] {
        assert_eq!(
            best_quantity(most, room, rate, days).unwrap(),
            Some((sent, arrived, age)),
            "{rate} ppm over {days} days"
        );
    }
}

#[test]
fn a_perishable_shipment_arrives_as_the_design_works_it_with_its_age() {
    let mut rules = rules();
    // A producer 84 hours away is 4 days on the way; the nearness is 998 per-mille.
    rules.expedition.opening.reach_pm = 1;
    // The diet's oats stand for the white fish of the case, which spoil at 300,000 ppm: of 19 sent, 18 is the most that arrives.
    let fish = good(&rules, "oats");
    rules.goods[fish].spoil_ppm = 300_000;
    let mut home = place(&rules, "home", 600, 400);
    let wanted = ck_economy_consumption::fixtures::target(&rules, &home, 0, "oats");
    assert!(wanted > 19, "{wanted}");
    // The pop lacks 19 of its target and has room for 5 more.
    let held = wanted - 19;
    home.pops[0].stock[fish] = held;
    rules.goods[fish].pop_limit_milli = held + 5;
    let mut state = state(vec![home, place(&rules, "maker", 6, 4)]);
    let handoff = handoff(&rules, &state, &[("maker", "oats", 1000, 1000)]);
    let report = ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 84)]),
    );
    let pop = &state.places[0].pops[0];
    assert_eq!(pop.stock[fish], held + 5);
    assert_eq!(
        pop.consumption
            .stock_spoilage
            .get(u32::try_from(fish).unwrap()),
        800_000
    );
    assert_eq!(report.dispatched[fish], 18);
    assert_eq!(report.lost[fish], 13);
    assert_eq!(report.goods[fish], (5, 1));
}

/// A place of one pop and a storehouse of one level in each of its kinds, with an empty account for the pop.
fn with_storehouse(rules: &crate::Rules, id: &str) -> (crate::PlaceState, usize) {
    let mut home = place(rules, id, 600, 400);
    let house = crate::fixtures::add_building(rules, &mut home, "storehouse", 1);
    let building = &mut home.buildings[house];
    building.method_levels = vec![1; 3];
    building.storehouse_accounts = Some(crate::empty_storehouse_accounts(rules, 1));
    (home, house)
}

#[test]
fn survivors_land_in_the_pops_own_store_first_and_the_rest_in_its_storehouse_account_with_their_share_of_the_age()
 {
    use crate::opening::imports::ship::{Ask, Candidate, Room, Who, land};
    let rules = rules();
    let beef = good(&rules, "beef");
    let (home, house) = with_storehouse(&rules, "home");
    let mut state = state(vec![home]);
    let ask = Ask {
        who: Who::Pop(0),
        limit: 48,
        good: beef,
        target: 0,
        deficit: 5,
    };
    let found = Candidate {
        place: 0,
        sent: 5,
        arrived: 5,
        age: 500_000,
        hours: crate::expedition::whole(0),
        left: 0,
    };
    // The pop's own store has room for two of the five.
    land(
        &rules,
        &mut state,
        0,
        &ask,
        &Room {
            personal: 2,
            account: 3,
        },
        &found,
    )
    .unwrap();
    let key = u32::try_from(beef).unwrap();
    let place = &state.places[0];
    assert_eq!(place.pops[0].stock[beef], 2);
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(key), 200_000);
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.pops[0][beef], 3);
    assert_eq!(
        place.buildings[house].recipe_state.account_spoilage[&0].get(key),
        300_000
    );
    // The storehouse's physical stock is rebuilt from its accounts.
    assert_eq!(place.buildings[house].stock[beef], 3);
}

#[test]
fn a_good_a_storehouse_has_no_group_for_but_wants_lands_in_its_communal_account() {
    let mut rules = rules();
    recipe_of(
        &mut rules,
        crate::RecipeInput::Good("oats".to_owned()),
        1000,
        1,
        1,
    );
    for costs in rules.building_costs.values_mut() {
        for cost in costs.values_mut() {
            *cost = crate::BuildingCost {
                lime: 10_000,
                work_days: 1,
                ..crate::BuildingCost::default()
            };
        }
    }
    let lime = good(&rules, "lime");
    let (mut home, house) = with_storehouse(&rules, "home");
    home.supply_year = 769;
    home.buildings[house].stock[good(&rules, "iron_tools")] = 1;
    home.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[good(&rules, "iron_tools")] = 1;
    let mut state = state(vec![home, place(&rules, "maker", 6, 4)]);
    let handoff = handoff(&rules, &state, &[("maker", "lime", 1000, 1000)]);
    let report = ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    let building = &state.places[0].buildings[house];
    let accounts = building.storehouse_accounts.as_ref().unwrap();
    assert!(accounts.communal[lime] > 0);
    assert_eq!(building.stock[lime], accounts.communal[lime]);
    assert_eq!(report.building_goods[lime], (accounts.communal[lime], 1));
}

#[test]
fn an_unowned_building_reaches_as_far_as_the_peasants_do_and_the_pops_of_the_place_get_nothing_from_that_far()
 {
    let mut rules = rules();
    rules.expedition.opening.reach_pm = 1000;
    rules.expedition.limit_hours =
        BTreeMap::from([("clergy".to_owned(), 100), ("peasant".to_owned(), 200)]);
    recipe_of(
        &mut rules,
        crate::RecipeInput::Class("fuel".to_owned()),
        1000,
        1,
        100,
    );
    let hardwood = good(&rules, "hardwood");
    let mut home = place(&rules, "home", 6, 4);
    home.pops[0].kind = "clergy".to_owned();
    let works = add_workshop(&rules, &mut home);
    home.buildings[works].stock[hardwood] = 90;
    let mut state = state(vec![home, place(&rules, "far", 6, 4)]);
    let handoff = handoff(&rules, &state, &[("far", "hardwood", 1000, 1000)]);
    let table = &mut Table::new(&[("home", "far", 150)]);
    let report = ok(&rules, &mut state, &handoff, table);
    // Nearness 1000 - 1000 * 150 / 200 = 250 per-mille: the building gets its 10; the pops' limit of 100 gives them none.
    assert_eq!(state.places[0].buildings[works].stock[hardwood], 100);
    assert_eq!(state.places[0].pops[0].stock[hardwood], 0);
    assert_eq!(report.goods[hardwood], (0, 0));
    // The farthest a way is proved no farther than is the greatest limit of the place, the peasants' 200, and not the pops' 100.
    let farthest = crate::expedition::ratio(999 * 200, 1000);
    assert!(!table.farthest.is_empty());
    assert!(table.farthest.iter().all(|asked| *asked == farthest));
}

#[test]
fn pop_and_building_receipts_are_counted_apart_and_a_building_is_one_recipient_however_many_purposes()
 {
    let mut rules = rules();
    recipe_of(
        &mut rules,
        crate::RecipeInput::Class("fuel".to_owned()),
        1000,
        1,
        365,
    );
    let hardwood = good(&rules, "hardwood");
    rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "wright")
        .unwrap()
        .methods[0]
        .recipes[0]
        .extra_inputs
        .push(crate::RecipeIngredient {
            input: crate::RecipeInput::Class("fuel".to_owned()),
            quantity: crate::ProductionRatio {
                numerator: 1000,
                denominator: 1,
            },
        });
    let mut home = place(&rules, "home", 6, 4);
    let works = add_workshop(&rules, &mut home);
    let mut state = state(vec![home, place(&rules, "maker", 6, 4)]);
    let handoff = handoff(&rules, &state, &[("maker", "hardwood", 1000, 1_000_000)]);
    let report = ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    assert_eq!(
        report.goods[hardwood],
        (state.places[0].pops[0].stock[hardwood], 1)
    );
    // Both purposes of the workshop were given hardwood, and it is counted once.
    assert_eq!(
        report.building_goods[hardwood],
        (state.places[0].buildings[works].stock[hardwood], 1)
    );
    assert!(report.building_goods[hardwood].0 > 240);
}
