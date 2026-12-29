//! The people of the kept levels: they are counted before those of any other work (CK-815).

use super::{KeptLevels, Opening, Placing, salt_pans::burns_only_fuel, shearing_method};
use crate::{
    BuildingType,
    opening_hands::{FreeHands, LevelHands, crew},
};

/// The people of a building's kept levels.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptHands {
    /// For each herd its own level and then each one placed with it.
    pub(super) herds: Vec<Vec<LevelHands>>,
    pub(super) shearer: Option<LevelHands>,
}

/// Give the `kept` levels of a place their people from `free`: the herds of all its buildings with the levels placed with them, then
/// the shearers. A demesne takes nobody.
pub(super) fn staff_kept(
    openings: &[Opening],
    kept: &[KeptLevels],
    free: Option<&FreeHands>,
) -> Vec<KeptHands> {
    let (mut free, mut uncounted) = (free.cloned(), None);
    let mut staffed = vec![KeptHands::default(); openings.len()];
    for ((opening, kept), staffed) in openings.iter().zip(kept).zip(&mut staffed) {
        let free = if opening.counts_hands() {
            &mut free
        } else {
            &mut uncounted
        };
        for level in &kept.herds {
            let levels = std::iter::once(&level.method).chain(&level.companions);
            let hands = levels.map(|method| crew(free, &opening.building.methods[*method], None));
            staffed.herds.push(hands.collect());
        }
    }
    for ((opening, kept), staffed) in openings.iter().zip(kept).zip(&mut staffed) {
        let free = if opening.counts_hands() {
            &mut free
        } else {
            &mut uncounted
        };
        staffed.shearer = shearing_method(opening.building)
            .filter(|_| kept.shearing)
            .map(|method| crew(free, &opening.building.methods[method], None));
    }
    staffed
}

/// Whether the place's people can work the herd or the milkers that `with` has more than `kept`, at herd `herd` of building `index`,
/// with no kept level losing a hand for them.
pub(super) fn can_staff(
    openings: &[Opening],
    (kept, with): (&[KeptLevels], &[KeptLevels]),
    (index, herd): (usize, usize),
    free: Option<&FreeHands>,
) -> Option<Vec<LevelHands>> {
    let before = staff_kept(openings, kept, free);
    let mut after = staff_kept(openings, with, free);
    let mut buildings = openings.iter().zip(kept).zip(before.iter().zip(&after));
    let stand = buildings.all(|((opening, kept), (before, after))| {
        let methods = &opening.building.methods;
        let mut herds = kept.herds.iter().zip(before.herds.iter().zip(&after.herds));
        let shearing = shearing_method(opening.building);
        herds.all(|(level, (before, after))| {
            let levels = std::iter::once(&level.method).chain(&level.companions);
            let mut hands = levels.zip(before.iter().zip(after));
            hands.all(|(method, (before, after))| after.works_as(before, &methods[*method]))
        }) && match (shearing, &before.shearer, &after.shearer) {
            (Some(method), Some(before), Some(after)) => after.works_as(before, &methods[method]),
            _ => true,
        }
    });
    let level = &with[index].herds[herd];
    let had = before[index].herds.get(herd).map_or(0, Vec::len);
    let methods = std::iter::once(&level.method).chain(&level.companions);
    let hands = after[index].herds.swap_remove(herd);
    let works = !openings[index].counts_hands()
        || free.is_none()
        || methods
            .zip(&hands)
            .skip(had)
            .all(|(method, hands)| hands.works(&openings[index].building.methods[*method]));
    (stand && works).then_some(hands)
}

impl Placing {
    /// Whether the kept levels have all the people at work that they have in `first`, which has the same ones.
    pub(crate) fn keeps_the_hands_of(&self, first: &Self, building: &BuildingType) -> bool {
        let records = self.levels.records.iter().take(self.kept);
        records
            .zip(self.levels.hands.iter().zip(&first.levels.hands))
            .all(|(record, (now, first))| {
                now.works_as(first, &building.methods[record.method as usize])
            })
    }

    /// Whether a kept level holds somebody of the `kinds`.
    pub(crate) fn keeps_one(&self, kinds: &[String]) -> bool {
        let levels = self.levels.hands.iter().take(self.kept);
        levels
            .flat_map(|level| &level.jobs)
            .any(|job| job.has(kinds))
    }

    /// Give up one person of the `kinds` from the last pick that has one, its last level and last job first. A pick with a pan gives
    /// none. Returns whether it did.
    pub(crate) fn give_one(&mut self, building: &BuildingType, kinds: &[String]) -> bool {
        let mut end = self.levels.records.len();
        for start in self.picks.iter().rev().copied() {
            let pan = self.levels.records[start..end]
                .iter()
                .any(|record| burns_only_fuel(&building.methods[record.method as usize]));
            let mut jobs = self.levels.hands[start..end]
                .iter_mut()
                .rev()
                .flat_map(|level| level.jobs.iter_mut().rev());
            if !pan && jobs.any(|job| job.give_one(kinds)) {
                return true;
            }
            end = start;
        }
        false
    }
}

#[cfg(test)]
#[path = "kept_hands_tests.rs"]
mod tests;
