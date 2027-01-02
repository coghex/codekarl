//! Purposes of a building that goods from elsewhere fill at the start.

use ck_economy::BuildingCost;
use ck_economy_consumption::fixtures::full_smithy;
use ck_economy_opening::fixtures::imports::{Table, handoff, ok, state};
use ck_economy_production::fixtures::imported_goods::{place, rules, structural, walked_target};
use ck_economy_production::fixtures::{building_wants, handles_needed, handles_short};
use ck_economy_world::fixtures::good;

#[test]
fn a_structural_wood_purpose_short_ten_effective_units_receives_ten_brushwood() {
    let cost = BuildingCost {
        wood: 10_000,
        work_days: 1,
        ..BuildingCost::default()
    };
    let (rules, mut home, works) = structural(&cost);
    let (target, members) = walked_target(&rules, &home, works, "wood");
    assert!(members.contains(&"brushwood".to_owned()));
    // Three loads of hardwood stand for ten faggots, by their weight (CK-825), and ten more are missing.
    let whole = u64::try_from(target.ceil().to_integer()).unwrap();
    let faggots = whole.checked_sub(20).unwrap();
    home.buildings[works].stock[good(&rules, "hardwood")] = 3;
    home.buildings[works].stock[good(&rules, "brushwood")] = faggots;
    let maker = place(&rules, "maker", 6, 4);
    let mut state = state(vec![home, maker]);
    let handoff = handoff(&rules, &state, &[("maker", "brushwood", 1000, 1000)]);
    ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    assert_eq!(
        state.places[0].buildings[works].stock[good(&rules, "brushwood")],
        faggots + 10
    );
}

#[test]
fn ck802_bone_from_elsewhere_makes_up_the_handle_that_a_smithy_lacks() {
    let rules = rules();
    let bone = good(&rules, "bone");
    let mut home = place(&rules, "home", 6, 4);
    home.supply_year = 769;
    let smithy = full_smithy(&rules, &mut home, 0);
    handles_short(&rules, &mut home, smithy, 1);
    let held = home.buildings[smithy].stock[bone];
    let mut state = state(vec![home, place(&rules, "maker", 6, 4)]);
    let handoff = handoff(&rules, &state, &[("maker", "bone", 1000, 2)]);
    ok(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
    );
    let home = &state.places[0];
    assert_eq!(home.buildings[smithy].stock[bone], held + 2);
    // A market after it asks for no handle more.
    assert_eq!(handles_needed(&rules, home, smithy), 0);
    let wants = building_wants(&rules, home, smithy).wants;
    assert_eq!((wants[bone], wants[good(&rules, "hardwood")]), (0, 0));
}
