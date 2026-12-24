//! Last summer's digging: in the replayed year too, ore, clay and stone are dug to order, on the same day's work (CK-681).

use std::cmp::Reverse;

use super::{DataError, Date, LandCounts, PlaceLedger, PlaceState, Receipts, Rules, add, error};
use crate::digging::{
    DugGood, DugGround, add_dug, charge, dug_in_year, ground_limit, month_open, most_units,
    same_owners,
};
use ck_sim::exact_ratio::ExactRatio;

/// The digging buildings' allowances and the year's ground, through the replayed year.
pub(super) struct DiggingYear {
    /// By building, nothing for one that does not dig. Levels and staff do not change in the replayed year.
    diggers: Vec<Option<Digger>>,
    ground: Vec<DugGround>,
}

struct Digger {
    /// Its producers' worker-days of one day, in millionths.
    worker_days: u64,
    state: crate::Digging,
    /// Worker-days not yet dug away today.
    left: u64,
    /// Units dug today, in the order of the rules' dug goods.
    today: Vec<u64>,
}

impl Digger {
    fn most(&self, index: usize, dug: &DugGood, asked: u64, ground: u64) -> Result<u64, DataError> {
        most_units(
            dug.rate,
            self.today[index],
            asked,
            ground,
            self.state.allowance,
            self.left,
        )
    }
}

impl DiggingYear {
    pub(super) fn new(rules: &Rules, place: &PlaceState) -> Result<Self, DataError> {
        let mut diggers = Vec::with_capacity(place.buildings.len());
        for building in &place.buildings {
            let def = rules
                .buildings
                .iter()
                .find(|def| def.id == building.kind)
                .ok_or_else(|| error("unknown digging building"))?;
            if !def.digs || building.abandoned || building.level_records.is_empty() {
                diggers.push(None);
                continue;
            }
            let pools = crate::building_job_pools(def, &crate::working_method_levels(building)?)?;
            let away = vec![0; building.employment.len()];
            let staffed = crate::pool_staffing(&pools, &building.employment, &away, 1_000_000)?;
            let mut worker_days = 0;
            for (pool, days) in pools.iter().zip(staffed) {
                if !pool.job.manager {
                    add(&mut worker_days, days)?;
                }
            }
            diggers.push(Some(Digger {
                worker_days,
                state: crate::Digging::default(),
                left: 0,
                today: vec![0; rules.dug_goods.len()],
            }));
        }
        Ok(Self {
            diggers,
            ground: Vec::new(),
        })
    }

    /// Dig what the place's buildings want today, straight into them, and return the share of its work each building has left.
    pub(super) fn day(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        land: &LandCounts,
        date: Date,
        receipts: &mut Receipts,
        ledger: &mut PlaceLedger,
    ) -> Result<Vec<ExactRatio>, DataError> {
        for digger in self.diggers.iter_mut().flatten() {
            digger.state.start_morning(
                digger.worker_days,
                u64::from(rules.digging_limit_pm),
                date.day == 1,
            );
            digger.left = digger.worker_days;
            digger.today.fill(0);
        }
        for (index, dug) in rules.dug_goods.iter().enumerate() {
            let year = ground_limit(dug, land);
            if year == 0 || !month_open(rules, dug.good, date.month) {
                continue;
            }
            for wanting in 0..place.buildings.len() {
                let mut asked = receipts.order_room(rules, place, wanting, dug.good)?;
                if asked == 0 {
                    continue;
                }
                for b in self.in_turn(place, index, dug, wanting)? {
                    let ground = year.saturating_sub(dug_in_year(&self.ground, index, date.year));
                    let Some(digger) = &mut self.diggers[b] else {
                        continue;
                    };
                    let units = digger.most(index, dug, asked, ground)?;
                    if units == 0 {
                        continue;
                    }
                    let before = digger.today[index];
                    let cost = charge(before + units, dug.rate)? - charge(before, dug.rate)?;
                    digger.today[index] += units;
                    digger.state.allowance -= cost;
                    digger.left -= cost;
                    add_dug(rules, &mut self.ground, index, date.year, units)?;
                    receipts.receive_dug(wanting, dug.good, units)?;
                    add(&mut ledger.gross_produced[dug.good], units)?;
                    add(&mut ledger.gross_raw[dug.good], units)?;
                    asked = receipts.order_room(rules, place, wanting, dug.good)?;
                    if asked == 0 {
                        break;
                    }
                }
            }
        }
        Ok(self
            .diggers
            .iter()
            .map(|digger| match digger {
                Some(digger) if digger.left < digger.worker_days => {
                    ExactRatio::from_unsigned(digger.left.into(), digger.worker_days.into())
                }
                _ => ExactRatio::ONE,
            })
            .collect())
    }

    /// The buildings that can dig a unit today for `wanting`: itself, then those with its owners in the same shares, then the rest,
    /// the largest allowance first in each.
    fn in_turn(
        &self,
        place: &PlaceState,
        index: usize,
        dug: &DugGood,
        wanting: usize,
    ) -> Result<Vec<usize>, DataError> {
        let mut turns = Vec::new();
        for (b, digger) in self.diggers.iter().enumerate() {
            let Some(digger) = digger else { continue };
            if digger.most(index, dug, 1, 1)? == 0 {
                continue;
            }
            let stranger = b != wanting && !same_owners(place, b, wanting)?;
            turns.push((b != wanting, stranger, Reverse(digger.state.allowance), b));
        }
        turns.sort_unstable();
        Ok(turns.into_iter().map(|(_, _, _, b)| b).collect())
    }

    /// What the game goes on with. Every day dug here has already come off the work.
    pub(super) fn hand_over(self, place: &mut PlaceState) {
        for (building, digger) in place.buildings.iter_mut().zip(self.diggers) {
            building.digging = crate::Digging {
                allowance: digger.map_or(0, |digger| digger.state.allowance),
                ..crate::Digging::default()
            };
        }
        place.dug_ground = self.ground;
    }
}
