//! Hands that share out the work of the opening.

use crate::fixtures::{flatten_pasture, shipped_rules};
use crate::opening_hands::FreeHands;
use ck_economy::internal::opening::make_pop;
use ck_economy::{Method, Rules};

/// The shipped rules with `milli` thousandths of a fuel unit for each person and day.
pub fn rules(milli: u64) -> Rules {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = milli;
    }
    rules
}

/// So many adults of each kind.
pub fn hands(rules: &Rules, people: &[(&str, u64)]) -> FreeHands {
    let pops = people.iter().map(|(kind, adults)| {
        let mut pop = make_pop(rules, kind, "ulaid", "christianity", 1).unwrap();
        pop.workers = *adults;
        pop
    });
    FreeHands::of(&pops.collect::<Vec<_>>())
}

/// The shipped rules where labourers and monks or nuns do not stand in for each other: each job of their house has its first kind alone.
pub fn each_their_own() -> Rules {
    let mut rules = shipped_rules();
    let houses = rules.buildings.iter_mut();
    for house in houses.filter(|kind| ["monastery", "nunnery"].contains(&&*kind.id)) {
        for job in house.methods.iter_mut().flat_map(|method| &mut method.jobs) {
            job.pop_types.truncate(1);
        }
    }
    rules
}

pub fn method<'a>(rules: &'a Rules, kind: &str, id: &str) -> &'a Method {
    let kind = rules.buildings.iter().find(|item| item.id == kind);
    let mut methods = kind.unwrap().methods.iter();
    methods.find(|method| method.id == id).unwrap()
}
