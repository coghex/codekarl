//! Places and rules that the tests of more than one crate share (from `church_light.rs`).

use crate::fixtures::{add_building, flatten_pasture, shipped_production_fixture, shipped_rules};
use crate::{EconomyState, Rules};
use ck_sim::Date;

pub fn on(year: u16, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour: 12,
    }
}

/// The shipped rules with even pasture, as the shared fixture needs them.
pub fn even_rules() -> Rules {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    rules
}

/// Monks who own these churches and have nothing, on days without cold, at the rules' prices.
pub fn choir(rules: &Rules, people: u64, churches: &[&str]) -> EconomyState {
    let mut state = shipped_production_fixture(rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.dh_months.fill(0);
    place.supply_year = 767;
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let pop = &mut place.pops[0];
    pop.kind = "clergy".into();
    pop.employment.clear();
    pop.workers = people;
    pop.dependents = 0;
    pop.stock.fill(0);
    #[cfg(any(test, feature = "legacy-hunger"))]
    {
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    }
    pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    pop.consumption.hearth_milli = 0;
    pop.consumption.comfort_milli = 0;
    for church in churches {
        let b = add_building(rules, place, church, 1);
        place.buildings[b].heir = Some(0);
    }
    state
}
