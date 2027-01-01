//! The owners' own people, back in their building the noon one of its levels resumes (CK-713).

use super::{
    CommitInputs, DataError, NextInputs, Population, Rules, fail, monthly::open_places, next_hire,
    turn::commit_hire_inner,
};

/// Fills the resumed buildings of a place with their owners' people who have no work at home, before the month's ordinary turns.
///
/// Nobody owes themselves a wage, so the owners' least pay is not asked, and the month's limit on hiring does not hold for them.
pub(super) fn fill_resumed(
    rules: &Rules,
    next: &mut crate::EconomyState,
    ledger: &mut crate::place_movement::StagedLedger,
    named: &mut [Vec<Population>],
    leave: &mut [Vec<u64>],
    destination: usize,
) -> Result<(), DataError> {
    let place = &mut next.places[destination];
    let resumed = (0..place.buildings.len())
        .filter(|&building| place.buildings[building].resumed)
        .collect::<Vec<_>>();
    // Read once for the whole turn: the first person placed would leave their household the only owner.
    let owners = resumed
        .into_iter()
        .map(|building| Ok((building, crate::resolve_owner_shares(place, building)?)))
        .collect::<Result<Vec<_>, DataError>>()?;
    for (building, shares) in owners {
        let state = &next.places[destination].buildings[building];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == state.kind)
            .ok_or_else(fail)?;
        for pool in crate::building_job_pools(definition, state)? {
            // The owners of a job's later kinds wait for the ordinary turns of the same noon (CK-818).
            let mut shares = shares.clone();
            for (share, pop) in shares.iter_mut().zip(&next.places[destination].pops) {
                if pool.job.is_mixed() && !pool.job.takes_ahead(&pop.kind) {
                    *share = 0;
                }
            }
            let mut turn = OwnersTurn {
                rules,
                next,
                ledger,
                named,
                leave,
                destination,
                building,
                pool: &pool,
            };
            turn.deal(shares)?;
        }
    }
    Ok(())
}

/// One job of a resumed building.
struct OwnersTurn<'a> {
    rules: &'a Rules,
    next: &'a mut crate::EconomyState,
    ledger: &'a mut crate::place_movement::StagedLedger,
    named: &'a mut [Vec<Population>],
    leave: &'a mut [Vec<u64>],
    destination: usize,
    building: usize,
    pool: &'a crate::JobPool,
}

impl OwnersTurn<'_> {
    /// Deals the open places among the owners by their shares, and again what those who ran out of people leave open.
    ///
    /// Every round fills a place or puts an owner out, so it ends.
    fn deal(&mut self, mut shares: Vec<u64>) -> Result<(), DataError> {
        loop {
            let building = &self.next.places[self.destination].buildings[self.building];
            let open = open_places(building, self.pool)?;
            if open == 0 || shares.iter().all(|&share| share == 0) {
                return Ok(());
            }
            let dealt = crate::largest_remainder(open, &shares)
                .map_err(|problem| crate::missing_data("employment.owners".into(), problem))?;
            for (pop, places) in dealt.into_iter().enumerate() {
                if places > self.fill(pop, places)? {
                    shares[pop] = 0;
                }
            }
        }
    }

    /// Places up to `places` people of one household and returns how many, by the ordinary turn's two passes.
    fn fill(&mut self, pop: usize, places: u64) -> Result<u64, DataError> {
        let first = if self.pool.job.sex_target.is_some() {
            1
        } else {
            2
        };
        let mut filled = 0;
        for pass in first..=2 {
            while filled < places && self.place_one(pop, pass)? {
                filled += 1;
            }
        }
        Ok(filled)
    }

    /// Hires one person without work of the household, if the job may take one.
    fn place_one(&mut self, pop: usize, pass: u8) -> Result<bool, DataError> {
        let place = &self.next.places[self.destination];
        let mut eligible = vec![false; place.pops.len()];
        eligible[pop] = true;
        let carry = place.buildings[self.building]
            .hire_carries
            .get(&self.pool.job.id)
            .cloned()
            .unwrap_or_default();
        let selected = next_hire(
            self.rules,
            place,
            &NextInputs {
                named: &self.named[self.destination],
                eligible: &eligible,
                // No leave and no movement: nobody is taken out of another job or from another place.
                leave: &vec![0; place.pops.len()],
                movement: &[],
                building: self.building,
                job: &self.pool.job,
                places: self.pool.places,
                offer: 0,
                pass,
                carry: &carry,
                placed: Some((self.destination, &*self.ledger)),
            },
        )?;
        let Some(selected) = selected else {
            return Ok(false);
        };
        commit_hire_inner(
            self.rules,
            self.next,
            self.ledger,
            self.named,
            self.leave,
            &CommitInputs {
                destination_place: self.destination,
                destination_building: self.building,
                job: &self.pool.job,
                places: self.pool.places,
                selected: &selected,
                degree_hours: 0,
            },
        )?;
        // They are workers like any other from now on, and a better job may still take them.
        let sex = selected.choice.sex;
        self.ledger
            .unmark(self.destination, pop, self.building, &self.pool.job.id, sex)?;
        Ok(true)
    }
}
