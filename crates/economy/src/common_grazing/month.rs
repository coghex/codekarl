//! The common ground of a month, shared once and read by trials of a change (CK-880).

use std::collections::{BTreeMap, BTreeSet};

use ck_sim::exact_ratio::ExactRatio;

use super::{Award, Pool, TURNS, hungry, pools, share_out};
use crate::{
    DataError, Date, LandCounts, PlaceState, Rules,
    grazing::{self, GrazingAccess, Hungry},
};

/// The common ground of a month shared once among the animals as they stand, which trials of a change read and never spend.
///
/// The reserves of fodder and the reviews of buildings ask it (CK-868 D).
pub(crate) struct Month<'a> {
    rules: &'a Rules,
    pools: Vec<Pool>,
    pub(super) asked: Vec<Vec<Hungry<'a>>>,
    /// What each pool gave in each turn.
    awards: [Vec<Vec<Award>>; 2],
}

impl<'a> Month<'a> {
    /// Share the month's common ground among the animals of all places in ordinary weather.
    ///
    /// # Errors
    /// Returns an error for levels, species or owners that do not fit the rules.
    pub(crate) fn new(
        rules: &'a Rules,
        places: &[PlaceState],
        lands: &BTreeMap<String, LandCounts>,
        date: Date,
    ) -> Result<Self, DataError> {
        let open = GrazingAccess::all_open();
        let grass = places
            .iter()
            .map(|place| grazing::allot(rules, place, date, open))
            .collect::<Result<Vec<_>, _>>()?;
        let asked = hungry(rules, places, &grass)?;
        let pools = pools(rules, places, lands, date.month, open, |_| true)?;
        let mut groups = asked.clone();
        let mut left = pools.iter().map(|pool| pool.area).collect::<Vec<_>>();
        let mut awards = [Vec::new(), Vec::new()];
        for (awards, first) in awards.iter_mut().zip(TURNS) {
            for (pool, left) in pools.iter().zip(&mut left) {
                awards.push(share_out(rules, pool, left, first, &mut groups)?);
            }
        }
        Ok(Self {
            rules,
            pools,
            asked,
            awards,
        })
    }

    /// What every group finds if `groups` stand hungry at one place instead of those that do. Pools that the change does not reach
    /// keep their shares. What the change gains is taken from the others that stand there.
    ///
    /// The ground itself stays as it was. A change that claims common ground, or gives some back, needs a new [`Month`] of the places as they
    /// would be, and so does the next trial once any change has been accepted.
    ///
    /// # Errors
    /// Returns an error for areas beyond the numbers.
    pub(crate) fn with(
        &self,
        place: usize,
        groups: Vec<Hungry<'a>>,
    ) -> Result<Vec<Vec<Hungry<'a>>>, DataError> {
        let mut now = self.asked.clone();
        now[place] = groups;
        let mut before = self.asked.clone();
        let mut changed = BTreeSet::from([place]);
        let mut left = self.pools.iter().map(|pool| pool.area).collect::<Vec<_>>();
        for (awards, first) in self.awards.iter().zip(TURNS) {
            for ((pool, left), awards) in self.pools.iter().zip(&mut left).zip(awards) {
                give(self.rules, pool, awards, &mut before);
                // A pool that the first turn shared anew is shared anew in the second too, since its places have changed by then.
                if !pool.places.iter().any(|place| changed.contains(place)) {
                    give(self.rules, pool, awards, &mut now);
                    *left -= awards.iter().map(|(_, area)| area).sum::<u128>();
                    continue;
                }
                share_out(self.rules, pool, left, first, &mut now)?;
                changed.extend(
                    pool.places
                        .iter()
                        .filter(|&&place| now[place] != before[place]),
                );
            }
        }
        Ok(now)
    }
}

/// Repeat the shares of a pool that stand as they were.
fn give(rules: &Rules, pool: &Pool, awards: &[Award], groups: &mut [Vec<Hungry<'_>>]) {
    for &((place, number), area) in awards {
        let group = &mut groups[place][number];
        if let Some(need) = group.need(rules, &pool.terrain) {
            let fed = (ExactRatio::from_unsigned(area, 1) / need).min(group.unfed.clone());
            group.unfed -= &fed;
            group.found += fed;
        }
    }
}
