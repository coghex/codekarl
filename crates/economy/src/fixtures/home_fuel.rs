//! A place of four homes round a building that makes fuel (CK-757).

use super::{add_building, good, own, place, shipped, sync_levels};
use crate::{PlaceState, Rules, population::Population};

/// The shipped rules, with 20 thousandths of a load of fuel a person and day and no heating.
pub fn flat_rules() -> Rules {
    let mut rules = shipped();
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 20;
        kind.fuel_heat_micro_per_degree_day = 0;
    }
    rules
}

/// Two peasant homes of 90 and 10 people, 10 labourers and 10 clergy, who hold 100, 0, 50 and 10 loads of hardwood. The first two own
/// a building of `kind` nine parts to one, which works the method `method` and has no room for another load.
pub fn four_homes(rules: &Rules, kind: &str, method: &str) -> (PlaceState, usize) {
    let mut place = place(rules, 3);
    place.pops.push(place.pops[0].clone());
    let wood = good(rules, "hardwood");
    for (pop, (kind, people, held)) in place.pops.iter_mut().zip([
        ("peasant", 90, 100),
        ("peasant", 10, 0),
        ("labourer", 10, 50),
        ("clergy", 10, 10),
    ]) {
        pop.kind = kind.into();
        pop.workers = people;
        pop.dependents = 0;
        pop.cells = Population::default();
        pop.stock.fill(0);
        pop.stock[wood] = held;
        pop.consumption.hearth_milli = 0;
    }
    let source = add_building(rules, &mut place, kind, 1);
    own(&mut place, source, 0, 9);
    own(&mut place, source, 1, 1);
    if kind == "lumber_camp" {
        // The peasants of the place own a camp by their numbers, which are nine to one too.
        place.buildings[source].owner_type = Some("peasant".into());
    }
    let shares = crate::owner_shares_readonly(&place, source).unwrap().0;
    assert_eq!(shares, [900, 100, 0, 0]);
    let definition = rules.buildings.iter().find(|item| item.id == kind).unwrap();
    let working = definition
        .methods
        .iter()
        .position(|item| item.id == method)
        .unwrap();
    let building = &mut place.buildings[source];
    building.method_levels = vec![0; definition.methods.len()];
    building.method_levels[working] = 1;
    sync_levels(rules, building);
    building.stock[wood] = crate::daily_capacity::good_cap(rules, building, wood).unwrap();
    (place, source)
}
