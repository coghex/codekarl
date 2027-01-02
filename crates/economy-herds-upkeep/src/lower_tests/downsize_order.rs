//! The order in which a building that shrinks loses its levels.

use crate::building_condition::plan_downsize;
use crate::fixtures::level_farms::beekeepers_farm as farm;
use ck_economy::internal::staffed_production::definition;

#[test]
fn the_saved_order_is_applied_as_it_stands() {
    // Records 7 and 9 both work at the look; 7 is the lower earner and is saved. Pausing 9 afterwards leaves the order alone.
    let (rules, mut place, farm) = farm(3, false, 8);
    let building = &mut place.buildings[farm];
    building.level_records[3].paused = true;
    let def = definition(&rules, building).unwrap();
    let sizes = building
        .level_records
        .iter()
        .map(|record| {
            (
                record.number,
                def.methods[record.method as usize].size_units,
            )
        })
        .collect::<Vec<_>>();
    let plan = plan_downsize(8, &sizes, &[3, 1, 2, 0]).unwrap().unwrap();
    // 8 units, all used (5 + 3): three single units and then the 5-unit level reach the five lost, in the saved order.
    assert_eq!(plan.lost_units, 5);
    assert_eq!(plan.removed_records, [3, 1, 2, 0]);
    assert_eq!(plan.free_units, 3);
}
