//! CK-584 historical household consumption, upkeep and feedback witnesses.
use super::super::consumption::{self as historical, Households, draw::DayDraw};
use super::*;
use ck_economy_test_support::churches::homes as fixture;
use ck_economy_test_support::churches::owned;
use ck_economy_test_support::churches::people;
use ck_sim::exact_ratio::ExactRatio as Q;

mod comfort;
mod food;
mod heat_clothing;
mod last_helping;
mod plates;
mod services;
mod shared_store;
mod upkeep;

fn q(n: u64, d: u64) -> Q {
    Q::from_unsigned(n.into(), d.into())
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
const JUNE: historical::food::Sky = (530_000, 6);

#[expect(
    clippy::unnecessary_wraps,
    reason = "It stands in for a keeper, whose work can fail."
)]
pub(super) fn no_keeper(
    _: &Households,
    place: &mut PlaceState,
    _: &mut MonthMake,
    _: &mut PlaceLedger,
    _: u128,
) -> Result<Vec<Vec<u64>>, DataError> {
    Ok(place
        .buildings
        .iter()
        .map(|building| vec![0; building.stock.len()])
        .collect())
}

struct Case {
    place: PlaceState,
    history: Households,
    make: MonthMake,
    ledger: PlaceLedger,
}
impl Case {
    fn new(rules: &Rules, place: PlaceState) -> Self {
        Self {
            history: Households::new(rules, &place).unwrap(),
            make: MonthMake::new(rules, &place).unwrap(),
            ledger: PlaceLedger::new(rules, &place).unwrap(),
            place,
        }
    }
    fn draw<'a>(&'a mut self, rules: &'a Rules) -> (DayDraw<'a>, &'a mut Households) {
        (
            DayDraw::new(
                rules,
                &mut self.place,
                &mut self.make,
                &mut self.ledger,
                768,
            )
            .unwrap(),
            &mut self.history,
        )
    }
    /// One meal of all the homes, on a June day in Ireland, with nobody at work between its passes.
    fn meal(&mut self, rules: &Rules) {
        let (mut draw, homes) = self.draw(rules);
        homes.meal(&mut draw, JUNE, &mut no_keeper).unwrap();
    }
    fn finish(&mut self, rules: &Rules) {
        self.ledger.food_pantry_remaining_kcal =
            self.history.remaining_food(rules.goods.len()).unwrap();
        self.ledger.finish(rules, &self.place).unwrap();
    }
}
