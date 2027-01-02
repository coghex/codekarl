//! The milling of a day, and what the noon market leaves of it (CK-877).

use crate::daily_stage::morning_planning::{BuildingMorning, PlaceMorning};
use crate::daily_stage::work_to_order::work_orders;
use ck_economy::contracts::ContractBook;
use ck_economy::fractions::Fraction;
use ck_economy::{BuildingState, PlaceProductionLedger, PlaceState};
use ck_economy_production::fixtures::querns::Mill;
use ck_sim::Date;
use std::collections::BTreeMap;

/// What the day plans for a mill.
pub trait Planned {
    /// The plans of a morning on which the miller works all day.
    fn morning(&self) -> PlaceMorning;
}

impl Planned for Mill {
    fn morning(&self) -> PlaceMorning {
        let date = Date {
            year: 768,
            month: 6,
            day: 2,
            hour: 6,
        };
        let book = ContractBook::default();
        let today: BTreeMap<_, _> = (0_u32..)
            .zip(&self.place.buildings)
            .flat_map(|(at, building)| {
                let jobs = building.employment.iter().flat_map(|it| &it.jobs);
                jobs.map(move |(job, workers)| ((at, 0, job.clone()), *workers * 1_000_000))
            })
            .collect();
        let crews = today
            .iter()
            .map(|(key, days)| (key.clone(), [days / 1_000_000; 2]));
        let crews = crews.collect();
        let prices = &self.place.prices_milli;
        PlaceMorning::plan(
            &self.rules,
            &self.place,
            &book,
            prices,
            date,
            &today,
            &crews,
            None,
        )
        .unwrap()
    }
}

/// The milling of a day once the noon market has done `market` to the place, and the plans that are left for its other work. Both together
/// use no more of any input than the morning has planned, and no more time.
pub fn after_the_market(
    mill: &mut Mill,
    market: impl FnOnce(&mut PlaceState),
) -> (Vec<PlaceProductionLedger>, Vec<BuildingMorning>) {
    let mut plans = mill.morning().plans;
    let held = |plan: &BuildingMorning| plan.recipes.reservation.clone();
    let morning: Vec<_> = plans.iter().map(held).collect();
    let work: Vec<_> = plans.iter().map(|plan| plan.level_work.clone()).collect();
    market(&mut mill.place);
    let before = mill.place.buildings.clone();
    let levels = before.iter().map(|building| building.level_records.len());
    let factors: Vec<_> = levels.clone().map(|levels| vec![1000; levels]).collect();
    let tools: Vec<_> = levels
        .map(|levels| vec![Fraction::integer(1); levels])
        .collect();
    let prices = mill.place.prices_milli.clone();
    let (rules, place) = (&mill.rules, &mut mill.place);
    let ledgers = work_orders(rules, place, &mut plans, &prices, &factors, &tools);
    for (at, (plan, morning)) in plans.iter().zip(&morning).enumerate() {
        let (before, now) = (&before[at], &mill.place.buildings[at]);
        let rest = &plan.recipes.reservation;
        for good in 0..mill.rules.goods.len() {
            let opened = before.stock[good].saturating_sub(now.stock[good]);
            assert!(opened + rest.stock[good] <= morning.stock[good]);
            let all = morning.pantry_milli[good] + 1000 * morning.stock[good];
            let id = &mill.rules.goods[good].id;
            let open = |it: &BuildingState| it.recipe_state.pantry_milli.get(id).copied();
            let used =
                (open(before).unwrap_or(0) + 1000 * opened).saturating_sub(open(now).unwrap_or(0));
            assert!(used + rest.pantry_milli[good] + 1000 * rest.stock[good] <= all + 999);
        }
        assert_eq!(plan.level_work, work[at]);
        let mut left = plan.recipes.recipes.iter();
        assert!(left.all(|item| item.order.is_none()));
    }
    (ledgers.unwrap(), plans)
}

/// The units of a good that were made.
pub fn made(ledgers: &[PlaceProductionLedger], good: usize) -> u64 {
    ledgers.iter().map(|ledger| ledger.produced[good]).sum()
}
