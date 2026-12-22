//! CK-584 historical household consumption, upkeep and feedback witnesses.
use super::super::consumption::{self as historical, Households, draw::DayDraw};
use super::*;
use crate::{StorageIdentity, population::Population};
use ck_sim::exact_ratio::ExactRatio as Q;

mod comfort;
mod food;
mod heat_clothing;
mod upkeep;

fn q(n: u64, d: u64) -> Q {
    Q::from_unsigned(n.into(), d.into())
}
fn people(place: &mut PlaceState, pop: usize, workers: u64, dependents: u64) {
    let local = &mut place.pops[pop];
    local.workers = workers;
    local.dependents = dependents;
    local.cells = Population::default();
}
fn fixture(rules: &Rules, count: usize) -> PlaceState {
    let mut place = place(rules, count);
    for p in 0..count {
        people(&mut place, p, 1, 0);
    }
    place
}
fn owned(rules: &Rules, place: &mut PlaceState, kind: &str, pop: usize) -> usize {
    let b = add_building(rules, place, kind, 1);
    place.buildings[b].heir = Some(u32::try_from(pop).unwrap());
    if matches!(kind, "barn" | "granary") {
        place.buildings[b].storage = Some(StorageIdentity {
            owner_type: "peasant".into(),
        });
    }
    b
}
fn communal(place: &mut PlaceState, b: usize, g: usize, units: u64) {
    place.buildings[b]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[g] += units;
    place.buildings[b].stock[g] += units;
}
fn pop_type_mut<'a>(rules: &'a mut Rules, kind: &str) -> &'a mut crate::PopType {
    rules
        .pop_types
        .iter_mut()
        .find(|pop| pop.id == kind)
        .unwrap()
}
struct Case {
    place: PlaceState,
    history: Households,
    make: Vec<Vec<u64>>,
    ledger: PlaceLedger,
}
impl Case {
    fn new(rules: &Rules, place: PlaceState) -> Self {
        Self {
            history: Households::new(rules, &place),
            make: vec![vec![0; rules.goods.len()]; place.buildings.len()],
            ledger: PlaceLedger::new(rules, &place).unwrap(),
            place,
        }
    }
    fn draw<'a>(&'a mut self, rules: &'a Rules) -> (DayDraw<'a>, &'a mut Households) {
        (
            DayDraw::new(rules, &mut self.place, &mut self.make, &mut self.ledger).unwrap(),
            &mut self.history,
        )
    }
    fn finish(&mut self, rules: &Rules) {
        self.ledger.food_pantry_remaining_kcal =
            self.history.remaining_food(rules.goods.len()).unwrap();
        self.ledger.finish(rules, &self.place).unwrap();
    }
}
