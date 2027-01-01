//! What the craft workshops of a household keep for one another, so that nobody else is offered it (CK-712).

use std::collections::BTreeMap;

use crate::{DataError, PlaceState, Rules, ownership_shares::wide_shares};

/// How much of what a workshop wants its owners keep for it in their other workshops, by receiving building and good.
pub(crate) type Cover = BTreeMap<(usize, usize), u128>;

/// What each craft workshop of a place still wants of the goods another one may keep for it, divided among its owners.
#[derive(Default)]
pub struct Claims {
    /// The craft workshops, in the order of the list of buildings.
    workshops: Vec<usize>,
    /// By good, each receiver in the order of the list with each household's part of its want.
    by_good: BTreeMap<usize, Vec<(usize, Vec<u128>)>>,
}

impl Claims {
    /// The claims on what `offered` says a workshop has of a good. `wants` gives a standing workshop's want of every good.
    ///
    /// A place where no workshop has anything another could use plans nothing.
    pub(crate) fn new(
        rules: &Rules,
        place: &PlaceState,
        prices: &[u64],
        offered: impl Fn(usize, usize) -> bool,
        mut wants: impl FnMut(usize) -> Result<Option<Vec<u64>>, DataError>,
    ) -> Result<Self, DataError> {
        let workshops = (0..place.buildings.len())
            .filter(|&building| crate::is_craft_workshop(&place.buildings[building].kind))
            .collect::<Vec<_>>();
        if workshops.len() < 2 {
            return Ok(Self::default());
        }
        let goods = (0..rules.goods.len())
            .filter(|&good| may_be_kept(rules, good))
            .filter(|&good| workshops.iter().any(|&source| offered(source, good)))
            .collect::<Vec<_>>();
        let mut owners_memo =
            crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
        let mut by_good = BTreeMap::<_, Vec<_>>::new();
        for &receiver in workshops.iter().filter(|_| !goods.is_empty()) {
            let materials = crate::supply::workshop_materials(rules, place, receiver, prices)?;
            let elsewhere = |good| {
                let mut sources = workshops.iter().filter(|&&source| source != receiver);
                sources.any(|&source| offered(source, good))
            };
            let useful = goods
                .iter()
                .copied()
                .filter(|&good| materials.contains(&good) && elsewhere(good))
                .collect::<Vec<_>>();
            if useful.is_empty() {
                continue;
            }
            let Some(wants) = wants(receiver)? else {
                continue;
            };
            let weights = crate::ownership_shares::owner_shares_readonly_cached(
                place,
                receiver,
                &mut owners_memo,
            )?;
            for good in useful {
                let parts = wide_shares(u128::from(wants[good]), weights)
                    .map_err(|problem| crate::missing_data("supply.kept".into(), problem))?;
                by_good.entry(good).or_default().push((receiver, parts));
            }
        }
        Ok(Self { workshops, by_good })
    }

    /// The claims as the place stands, with the workshops' plans for the stock in `supply`.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn standing(
        rules: &Rules,
        place: &PlaceState,
        supply: &PlaceState,
        prices: &[u64],
        offered: impl Fn(usize, usize) -> bool,
    ) -> Result<Self, DataError> {
        Self::new(rules, supply, prices, offered, |receiver| {
            let plan =
                crate::budget::building_plan_readonly(rules, place, supply, receiver, prices)?;
            Ok(plan.map(|plan| plan.wants.clone()))
        })
    }

    /// Takes what is kept off the households' parts, by building, household and good, and returns what it covers.
    pub(crate) fn keep(&self, spare: &mut [Vec<Vec<u128>>]) -> Cover {
        let mut cover = Cover::new();
        for (&good, receivers) in &self.by_good {
            let households = receivers.first().map_or(&[][..], |(_, parts)| parts);
            for (pop, _) in households.iter().enumerate() {
                let kept = self.kept_for(pop, good, |source| spare[source][pop][good], &mut cover);
                for (source, units) in kept {
                    spare[source][pop][good] -= units;
                }
            }
        }
        cover
    }

    /// What one household keeps of every good that is claimed, by source and good, out of its `part` of each source.
    pub fn kept_by(
        &self,
        pop: usize,
        part: impl Fn(usize, usize) -> u128,
    ) -> BTreeMap<(usize, usize), u128> {
        let mut kept = BTreeMap::new();
        for &good in self.by_good.keys() {
            let units = self.kept_for(pop, good, |source| part(source, good), &mut Cover::new());
            kept.extend(
                units
                    .into_iter()
                    .map(|(source, units)| ((source, good), units)),
            );
        }
        kept
    }

    fn kept_for(
        &self,
        pop: usize,
        good: usize,
        part: impl Fn(usize) -> u128,
        cover: &mut Cover,
    ) -> Vec<(usize, u128)> {
        let sources = self.workshops.iter().map(|&source| (source, part(source)));
        let sources = sources.filter(|&(_, part)| part > 0).collect::<Vec<_>>();
        let claims = self.by_good[&good]
            .iter()
            .map(|(receiver, parts)| (*receiver, parts[pop]))
            .collect::<Vec<_>>();
        let (kept, covered) = set_against(&sources, &claims);
        for ((receiver, _), units) in claims.into_iter().zip(covered) {
            if units > 0 {
                *cover.entry((receiver, good)).or_default() += units;
            }
        }
        sources
            .into_iter()
            .map(|(source, _)| source)
            .zip(kept)
            .collect()
    }
}

/// Goods dug from the ground go to a workshop by the year already, and wood is felled for the market and the hearth as well.
fn may_be_kept(rules: &Rules, good: usize) -> bool {
    !rules.dug_goods.iter().any(|dug| dug.good == good)
        && !rules.goods[good].tags.iter().any(|tag| tag == "wood")
}

/// Sets one household's parts of a good against its workshops' claims on it, both by building in the order of the list.
///
/// A unit is kept once and a claim met once, and no building serves itself. Returns what each part keeps and what of each claim
/// is covered.
fn set_against(parts: &[(usize, u128)], claims: &[(usize, u128)]) -> (Vec<u128>, Vec<u128>) {
    let mut kept = vec![0; parts.len()];
    let covered = claims
        .iter()
        .map(|&(receiver, claim)| {
            let mut left = claim;
            for (kept, &(source, part)) in kept.iter_mut().zip(parts) {
                if source != receiver {
                    let units = left.min(part - *kept);
                    *kept += units;
                    left -= units;
                }
            }
            claim - left
        })
        .collect();
    (kept, covered)
}

#[cfg(test)]
mod tests;
