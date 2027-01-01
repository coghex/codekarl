//! What the start asks of a place's demand where its clothing goes before extra fields (CK-816).

use super::{Candidate, FOOD, NUTRIENTS, OwnPart, Share, StartDemand};
use crate::{BuildingType, DataError, Rules, missing_data};

/// How far a building has come in its division, so that it can go on later with the share it had.
#[derive(Clone)]
pub(crate) struct Turn {
    own: Option<OwnPart>,
    nutrients: Option<([u128; NUTRIENTS], Share)>,
}

impl StartDemand {
    /// Where the building that is now divided has come to.
    pub(crate) fn turn(&self) -> Turn {
        Turn {
            own: self.own.clone(),
            nutrients: self
                .nourishment
                .as_ref()
                .map(|nourishment| (nourishment.base, nourishment.share)),
        }
    }

    /// Go on with a building where it stopped. What the place has, its years and its targets stay as they are now.
    pub(crate) fn resume(&mut self, turn: &Turn) {
        self.own.clone_from(&turn.own);
        if let (Some(nourishment), Some((base, share))) = (&mut self.nourishment, turn.nutrients) {
            nourishment.base = base;
            nourishment.share = share;
        }
    }

    /// Whether the building works to its own part still.
    pub(crate) fn is_on_its_own(&self) -> bool {
        self.own.is_some()
    }

    /// Work to so many calories for the whole place. The orders, the rooms and the years stay.
    pub(crate) fn work_to_food(&mut self, kcal: u128) {
        self.own = None;
        self.target_need[FOOD] = kcal;
    }

    /// One year's food need times `pm` thousandths, rounded up.
    pub(crate) fn food_times(&self, pm: u16) -> Result<u128, DataError> {
        self.need[FOOD]
            .checked_mul(pm.into())
            .map(|kcal| kcal.div_ceil(1000))
            .ok_or_else(|| missing_data("opening_food_before_clothing_pm".into(), "food overflow"))
    }

    /// The pan among `pans` that fills most of the empty orders with the fuel and the containers there.
    pub(crate) fn next_pan(&self, rules: &Rules, pans: &[Candidate]) -> Option<usize> {
        let mut best: Option<(u128, usize)> = None;
        for (position, pan) in pans.iter().enumerate() {
            if pan.burnt.is_none_or(|burnt| !self.may_burn(rules, &burnt)) {
                continue;
            }
            let value = self.empty_order_value(rules, &pan.output);
            if value > 0 && best.is_none_or(|(most, _)| value > most) {
                best = Some((value, position));
            }
        }
        best.map(|(_, position)| position)
    }

    /// As `choose`, with the value of the orders that the level fills where no unmet need chose it.
    pub(crate) fn choose_with_value(
        &self,
        rules: &Rules,
        building: &BuildingType,
        candidates: &[Candidate],
        levels: &[u32],
    ) -> Option<(usize, Option<u128>)> {
        self.by_need(rules, building, candidates, levels)
            .map(|position| (position, None))
            .or_else(|| {
                let (value, position) = self.by_order(rules, building, candidates)?;
                Some((position, Some(value)))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_building_goes_on_with_the_share_it_had() {
        let rules = crate::fixtures::shipped_rules();
        let mut demand = StartDemand::fixture_ordering(&rules, 4_000, 800, 100);
        demand.begin_building(&rules, 1, 4);
        let first = demand.turn();
        demand.go_to_whole();
        let whole = demand.turn();
        demand.raise(&rules);
        demand.begin_building(&rules, 1, 1);
        let own = |demand: &StartDemand| demand.own.as_ref().map(|own| (own.kcal, own.order[0]));
        assert_eq!(own(&demand), Some((8_000, 200)));
        demand.resume(&first);
        assert_eq!(own(&demand), Some((1_000, 25)));
        assert_eq!(demand.target_need[FOOD], 8_000);
        let share = |demand: &StartDemand| demand.nourishment.as_ref().unwrap().share;
        assert_eq!(share(&demand), Share { free: 1, left: 4 });
        demand.resume(&whole);
        assert_eq!(own(&demand), None);
        assert_eq!(share(&demand), Share { free: 1, left: 4 });
    }

    #[test]
    fn a_margin_of_food_is_rounded_up_and_raises_nothing_else() {
        let rules = crate::fixtures::shipped_rules();
        let mut demand = StartDemand::fixture_ordering(&rules, 4_001, 800, 100);
        let times = [1_000, 1_250].map(|pm| demand.food_times(pm).unwrap());
        assert_eq!(times, [4_001, 5_002]);
        assert_eq!(rules.opening_food_before_clothing_pm, 1_250);
        let before = demand.clone();
        demand.work_to_food(5_002);
        assert_eq!(demand.target_need, [5_002, 800]);
        assert_eq!(demand.target_order, before.target_order);
        assert_eq!(demand.nourishment, before.nourishment);
    }
}
