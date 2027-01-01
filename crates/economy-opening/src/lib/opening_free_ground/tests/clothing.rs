//! CK-816: a place's clothing leaves it the wood of its camps, whether they stand before its buildings pick or come after them.

use super::*;

/// A fort of a hundred people with their year of oats, and a farm of `units` with pans, weavers and a field that gives three pounds of
/// wool. The people need 8,760 loads of wood, and one camp level gives 9,996.
fn wooded(units: u32, land: LandCounts) -> Fort {
    let mut fort = Fort::new(240, land);
    let oats = fort.rules.goods.iter().position(|good| good.id == "oats");
    let oats = oats.unwrap();
    fort.rules.goods[oats].pop_limit_milli = 1_000_000_000;
    let farm = fort
        .rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm");
    let farm = farm.unwrap();
    farm.methods
        .retain(|method| [SALT, "beekeeping", "weaving"].contains(&&*method.id));
    for method in farm
        .methods
        .iter_mut()
        .filter(|method| method.id == "beekeeping")
    {
        method.annual_output = [("wool".to_owned(), 3), ("oats".to_owned(), 1)].into();
    }
    let pops = [make_pop(&fort.rules, "peasant", "ulaid", "christianity", 100).unwrap()];
    fort.demand = StartDemand::new(&fort.rules, &pops).unwrap();
    let kcal = u128::from(fort.rules.goods[oats].kcal);
    let year = fort.demand.food_need().div_ceil(kcal);
    fort.demand.provide(&fort.rules, &vec![(oats, year)]);
    fort.units = units;
    fort
}

fn picked(fort: &Fort, place: &Division) -> Vec<String> {
    let farm = fort.rules.buildings.iter().find(|kind| kind.id == "farm");
    let records = farm_of(fort, place).level_records.into_iter();
    records
        .map(|record| farm.unwrap().methods[record.method as usize].id.clone())
        .collect()
}

#[test]
#[expect(
    clippy::large_stack_arrays,
    reason = "two places of a test, each tried once"
)]
fn a_camp_that_comes_later_is_kept_its_wood() {
    let inland = |cells| land(0, 0, &[(2_000, Forest, cells)]);
    let fort = wooded(2, inland(4));
    let food = fort.demand.food_need();
    let (clothed, stand) = fort.result_with(Some(food));
    assert_eq!(picked(&fort, &clothed), ["beekeeping", "weaving"]);
    // The camp itself has not been placed yet, and nothing of the trials is held.
    assert!(!stand && clothed.camps.is_empty());
    assert_eq!(clothed.free.left(), ["forest"]);
    assert!(clothed.demand.fuel_lacking() > 0);

    // Too little wood, or more food than the farm can give: the place is as it would be without clothing.
    for (fort, food) in [(wooded(2, inland(1)), food), (fort, food * 2)] {
        let ((clothed, _), (plain, _)) = (fort.result_with(Some(food)), fort.result());
        assert_eq!(whole(&fort, &clothed), whole(&fort, &plain));
        assert_eq!(picked(&fort, &clothed), ["beekeeping"; 2]);
    }
}

#[test]
fn camps_that_stand_give_the_pan_and_the_weavers_their_heat() {
    let fort = wooded(4, shore(0, &[(2_000, Forest, 8)]));
    let food = fort.demand.food_need();
    let (clothed, stand) = fort.result_with(Some(food));
    assert!(stand);
    assert_eq!(picked(&fort, &clothed), [SALT, "beekeeping", "weaving"]);
    assert_eq!(camps(&clothed)[0].1.len(), 1);
    assert_eq!(clothed.demand.fuel_lacking(), 0);
    let ((unclothed, _), (plain, _)) = (fort.result_with(Some(food * 2)), fort.result());
    assert_eq!(whole(&fort, &unclothed), whole(&fort, &plain));
}
