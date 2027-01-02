//! Tests for tallow in a household: light and its class (CK-728), the comfort set-aside, the hearth's order and the start's forecast
//! (CK-724).

use ck_economy::fixtures::tallow_homes::household;
use ck_economy::fixtures::{flatten_pasture, good_at, shipped_rules};
use ck_economy::validate_fuel_state;
use ck_economy_world::fixtures::tallow_homes::noon;

#[test]
fn ck724_a_household_burns_tallow_for_light_once_and_wood_for_heat() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let tallow = good_at(&rules, "tallow");
    let wood = good_at(&rules, "hardwood");
    // 375 monks: cooking takes 7,500, light three pounds.
    let mut state = household(&rules, "clergy", 375, &[("hardwood", 20), ("tallow", 10)]);
    let ledger = noon(&rules, &mut state);
    assert_eq!((ledger.opened[wood], ledger.opened[tallow]), (8, 0));
    assert_eq!(ledger.ticked[tallow], 3);
    assert_eq!(ledger.ticked_benefits_centi, [0, 300, 0]);
    let pop = &state.places[0].pops[0];
    assert_eq!((pop.stock[wood], pop.stock[tallow]), (12, 7));
    assert_eq!(pop.consumption.hearth_milli, 500, "no heat for the light");
}

#[test]
fn ck728_monks_burn_tallow_before_wax_when_the_two_cost_the_same_for_their_light() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let (tallow, wax) = (good_at(&rules, "tallow"), good_at(&rules, "beeswax"));
    // 625 monks burn five of light a day.
    let mut state = household(
        &rules,
        "clergy",
        625,
        &[("hardwood", 100), ("tallow", 5), ("beeswax", 3)],
    );
    for (burned, left) in [((5, 0), (0, 3)), ((0, 1), (0, 2))] {
        let ledger = noon(&rules, &mut state);
        assert_eq!((ledger.ticked[tallow], ledger.ticked[wax]), burned);
        assert_eq!(ledger.ticked_benefits_centi, [0, 500, 0]);
        let pop = &state.places[0].pops[0];
        assert_eq!((pop.stock[tallow], pop.stock[wax]), left);
    }
}

#[test]
fn ck728_monks_burn_wax_first_where_it_is_cheaper_for_its_light() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let (tallow, wax) = (good_at(&rules, "tallow"), good_at(&rules, "beeswax"));
    let mut state = household(
        &rules,
        "clergy",
        625,
        &[("hardwood", 100), ("tallow", 5), ("beeswax", 3)],
    );
    state.places[0].prices_milli[wax] = 149_000;
    let ledger = noon(&rules, &mut state);
    assert_eq!((ledger.ticked[tallow], ledger.ticked[wax]), (0, 1));
}

#[test]
fn ck728_peasants_and_labourers_burn_no_light_and_herbs_as_before() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let [tallow, wax, herbs] = ["tallow", "beeswax", "herbs"].map(|id| good_at(&rules, id));
    for (kind, herbs_burned) in [("peasant", 1), ("labourer", 2)] {
        let stock = [
            ("hardwood", 100),
            ("tallow", 9),
            ("beeswax", 9),
            ("herbs", 9),
        ];
        let mut state = household(&rules, kind, 1000, &stock);
        let ledger = noon(&rules, &mut state);
        assert_eq!(
            (
                ledger.ticked[tallow],
                ledger.ticked[wax],
                ledger.ticked[herbs]
            ),
            (0, 0, herbs_burned),
            "{kind}"
        );
        assert_eq!(state.places[0].pops[0].stock[tallow], 9, "{kind}");
    }
}

#[test]
fn ck728_light_owed_waits_for_a_whole_unit_and_only_while_a_member_is_held() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let (tallow, wax) = (good_at(&rules, "tallow"), good_at(&rules, "beeswax"));
    // 100 monks burn 0.8 of light a day, so a pound of wax lasts them a little over six days.
    let mut state = household(&rules, "clergy", 100, &[("hardwood", 100), ("beeswax", 2)]);
    state.places[0].pops[0].consumption.ticking_carries[wax] = 4_000_000;
    let mut day = |given: u64| {
        state.places[0].pops[0].stock[tallow] += given;
        let ledger = noon(&rules, &mut state);
        let owed = state.places[0].pops[0].consumption.ticking_carries[wax];
        (ledger.ticked[tallow], ledger.ticked[wax], owed)
    };
    assert_eq!(day(0), (0, 0, 4_800_000));
    assert_eq!(day(0), (0, 1, 600_000));
    // A pound of tallow serves what a pound of wax is too large for; then the wax is left alone.
    assert_eq!(day(1), (1, 0, 400_000));
    state.places[0].pops[0].stock[wax] = 0;
    let mut day = |given: u64| {
        state.places[0].pops[0].stock[tallow] += given;
        let ledger = noon(&rules, &mut state);
        let owed = state.places[0].pops[0].consumption.ticking_carries[wax];
        (ledger.ticked[tallow], owed)
    };
    // Days without light are not made up for.
    assert_eq!(day(0), (0, 0));
    assert_eq!(day(0), (0, 0));
    assert_eq!(day(9), (0, 800_000));
    assert_eq!(day(0), (1, 600_000));
}

#[test]
fn ck724_light_leaves_the_comfort_set_aside_no_greater_than_the_fuel() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let tallow = good_at(&rules, "tallow");
    let mut state = household(&rules, "clergy", 250, &[("tallow", 229)]);
    // A cold year keeps the set-aside; the day itself has no cold.
    state.places[0].dh_months.fill(2400);
    state.places[0].pops[0].consumption.comfort_milli = 38;
    validate_fuel_state(&rules, &state).unwrap();
    let ledger = noon(&rules, &mut state);
    assert_eq!((ledger.opened[tallow], ledger.ticked[tallow]), (228, 1));
    let pop = &state.places[0].pops[0];
    assert_eq!(pop.stock[tallow], 0);
    assert_eq!(pop.consumption.hearth_milli, 16);
    assert_eq!(pop.consumption.comfort_milli, 16);
    validate_fuel_state(&rules, &state).unwrap();
}
