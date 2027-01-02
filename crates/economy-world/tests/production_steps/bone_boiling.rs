//! The fuel that bone boiling may take, and what it makes of it (CK-809).

use ck_economy::PlaceState;
use ck_economy::contracts::ContractBook;
use ck_economy_consumption::fixtures::bone_boiling::{boil, morning, noon, whole};
use ck_economy_production::fixtures::bone_boiling::{asked_in_the_morning, for_the_look};
use ck_economy_production::internal::consumption_tests::after_homes::spare_fuel;
use ck_economy_production::internal::fuel::after_homes::spend_upkeep;
use ck_economy_world::fixtures::bone_boiling::{BOILER, farm, good};
use ck_economy_world::fixtures::{rules_without_farm_upkeep, shipped_rules};
use std::collections::BTreeMap;

#[test]
fn ck809_the_boiler_spends_its_spare_once_over_the_day() {
    let rules = shipped_rules();
    let wood = good(&rules, "hardwood");
    let index = u32::try_from(wood).unwrap();
    let held = |place: &PlaceState| {
        let building = &place.buildings[0];
        spare_fuel(&rules, building, 768, &place.prices_milli).unwrap()[&index]
    };
    // The farm's own upkeep claims some wood; one load and a part of another are more than that.
    let mut place = farm(&rules, &BOILER, &[("bone", 200), ("hardwood", 1)]);
    while held(&place).left < 1000 {
        place.buildings[0].stock[wood] += 1;
    }
    let spare = held(&place);
    assert!(spare.claimed > 0 && spare.left < 2000, "{spare:?}");

    let mut plan = morning(&rules, &place);
    let left = plan.recipes.spare_fuel.as_ref().unwrap()[&index];
    assert_eq!(left.claimed, spare.claimed);
    // Upkeep uses the claimed wood, and fresh wood comes at noon.
    let account = plan.recipes.spare_fuel.as_mut();
    let before = BTreeMap::from([(wood, spare.claimed)]);
    spend_upkeep(account, &before, &BTreeMap::from([(wood, 0)]));
    assert_eq!(plan.recipes.spare_fuel.as_ref().unwrap()[&index].claimed, 0);
    place.buildings[0].stock[wood] += 5;
    noon(&rules, &mut place, &mut plan);
    let burned = 200 - whole(&rules, &place, "bone");
    // Twenty pounds of bone to 272 thousandths of a load, whole pounds and thousandths rounded up.
    assert!(
        burned > 0 && burned * 272 <= (spare.left + 1) * 20 + 272,
        "{burned}"
    );
}

#[test]
fn ck809_the_days_boiling_leaves_the_look_the_rest() {
    let rules = rules_without_farm_upkeep();
    let book = ContractBook::default();
    let mut place = farm(&rules, &BOILER, &[("bone", 20), ("hardwood", 1)]);
    asked_in_the_morning(&rules, &mut place, &book);
    assert_eq!(boil(&rules, &mut place), 1);
    // New wood does not refill what the day has burnt.
    place.buildings[0].stock[good(&rules, "hardwood")] = 3;
    assert_eq!(for_the_look(&rules, &mut place, &book), [728]);
}
