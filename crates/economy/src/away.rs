//! Saved away hands and their disease memberships.

use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
use std::collections::BTreeMap;

use crate::{
    conditions::ConditionStates, disease::DiseaseStates, population::Sex, roster::SelectedHands,
};

/// Workers released at home and held places to flag, in original away-row order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settlement {
    /// Men and women whose home job places are lost.
    pub home_released: crate::SexCounts,
    /// Sex of each lost home place, in the order the settlement chose it.
    pub home_order: Vec<Sex>,
    /// Number of people to flag in each away row.
    pub flags: Vec<u64>,
}

/// Settle one job's whole-place and sex limits, keeping home workers first and
/// older away records before newer ones. `away` is in oldest-first order.
/// The tie callback chooses women when both next victims have the same status.
/// Returns none on overflow or an invalid target.
pub fn settle(
    home: &crate::SexCounts,
    away: &[AwayRow],
    places: u64,
    sex_max: &crate::SexCounts,
    target_women: Option<u16>,
    mut tie: impl FnMut() -> bool,
) -> Option<Settlement> {
    fn next_away(away: &[AwayRow], flags: &[u64], sex: usize) -> Option<usize> {
        away.iter().enumerate().rev().find_map(|(index, row)| {
            (usize::from(row.sex == Sex::Woman) == sex
                && flags[index] < row.count.saturating_sub(row.flagged))
            .then_some(index)
        })
    }
    fn remove(
        away: &[AwayRow],
        flags: &mut [u64],
        present: &mut [u64; 2],
        home: &mut [u64; 2],
        sex: usize,
        order: &mut Vec<Sex>,
    ) -> Option<()> {
        if let Some(index) = next_away(away, flags, sex) {
            flags[index] += 1;
        } else {
            home[sex] = home[sex].checked_sub(1)?;
            order.push(if sex == 0 { Sex::Man } else { Sex::Woman });
        }
        present[sex] = present[sex].checked_sub(1)?;
        Some(())
    }
    if target_women.is_some_and(|target| target > 1000) {
        return None;
    }
    let mut present = [home.men, home.women];
    let mut flags = vec![0_u64; away.len()];
    let mut home_left = present;
    let mut home_order = Vec::new();
    for row in away {
        let i = usize::from(row.sex == Sex::Woman);
        present[i] = present[i].checked_add(row.count.checked_sub(row.flagged)?)?;
    }
    for (sex, limit) in [sex_max.men, sex_max.women].into_iter().enumerate() {
        while present[sex] > limit {
            remove(
                away,
                &mut flags,
                &mut present,
                &mut home_left,
                sex,
                &mut home_order,
            )?;
        }
    }
    let targets = if let Some(women) = target_women {
        let men_pm = 1000 - u32::from(women);
        let women = u64::try_from(u128::from(places) * u128::from(women) / 1000).ok()?;
        let men = u64::try_from(u128::from(places) * u128::from(men_pm) / 1000).ok()?;
        [men, women]
    } else {
        [0, 0]
    };
    while u128::from(present[0]) + u128::from(present[1]) > u128::from(places) {
        let excess = [
            i128::from(present[0]) - i128::from(targets[0]),
            i128::from(present[1]) - i128::from(targets[1]),
        ];
        let sex = if present[0] == 0 {
            1
        } else if present[1] == 0 || excess[0] > excess[1] {
            0
        } else if excess[1] > excess[0] {
            1
        } else {
            match (
                next_away(away, &flags, 0).is_some(),
                next_away(away, &flags, 1).is_some(),
            ) {
                (true, false) => 0,
                (false, true) => 1,
                _ => usize::from(tie()),
            }
        };
        remove(
            away,
            &mut flags,
            &mut present,
            &mut home_left,
            sex,
            &mut home_order,
        )?;
    }
    Some(Settlement {
        home_released: crate::SexCounts {
            men: home.men - home_left[0],
            women: home.women - home_left[1],
        },
        home_order,
        flags,
    })
}

/// One same-sex group holding a job, or leaving unemployed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AwayRow {
    /// Building whose place is held; absent for an unemployed hand.
    pub building: Option<u32>,
    /// Held job; absent together with `building`.
    pub job: Option<String>,
    /// Sex of the people in this row.
    pub sex: Sex,
    /// Number of people.
    pub count: u64,
    /// Number whose lost reservations are released on return.
    pub flagged: u64,
    /// Susceptible, infected and immune members of each non-plague disease.
    pub disease: BTreeMap<String, [u64; 3]>,
    /// Exclusive noninfectious memberships in each named condition.
    pub conditions: BTreeMap<String, Vec<u64>>,
    /// Susceptible, bubonic, pneumonic and immune plague members.
    pub plague: [u64; 4],
}

impl Canonical for AwayRow {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.building.encode(out)?;
        self.job.encode(out)?;
        u8::from(self.sex != Sex::Man).encode(out)?;
        self.count.encode(out)?;
        self.flagged.encode(out)?;
        encode_length(self.disease.len(), out)?;
        for (id, counts) in &self.disease {
            id.encode(out)?;
            for count in counts {
                count.encode(out)?;
            }
        }
        self.conditions.encode(out)?;
        for count in self.plague {
            count.encode(out)?;
        }
        Ok(())
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let building = Option::decode(input)?;
        let job = Option::<String>::decode(input)?;
        let sex = match u8::decode(input)? {
            0 => Sex::Man,
            1 => Sex::Woman,
            tag => {
                return Err(CanonicalError::BadTag {
                    ty: "away sex",
                    tag,
                });
            }
        };
        let count = u64::decode(input)?;
        let flagged = u64::decode(input)?;
        let size = input.length()?;
        let mut disease = BTreeMap::new();
        for _ in 0..size {
            let id = String::decode(input)?;
            let counts = [
                u64::decode(input)?,
                u64::decode(input)?,
                u64::decode(input)?,
            ];
            if disease.insert(id, counts).is_some() {
                return Err(CanonicalError::BadTag {
                    ty: "away disease",
                    tag: 0,
                });
            }
        }
        let conditions = BTreeMap::decode(input)?;
        let plague = [
            u64::decode(input)?,
            u64::decode(input)?,
            u64::decode(input)?,
            u64::decode(input)?,
        ];
        let row = Self {
            building,
            job,
            sex,
            count,
            flagged,
            disease,
            conditions,
            plague,
        };
        if !row.valid() {
            return Err(CanonicalError::BadTag {
                ty: "away row",
                tag: 0,
            });
        }
        Ok(row)
    }
}

impl AwayRow {
    /// Whether every condition accounts for this row's people exactly once.
    #[must_use]
    pub fn valid(&self) -> bool {
        fn total(counts: &[u64]) -> Option<u64> {
            counts.iter().try_fold(0_u64, |sum, &n| sum.checked_add(n))
        }
        self.count > 0
            && self.building.is_some() == self.job.is_some()
            && self.flagged <= self.count
            && (self.flagged == 0 || self.job.is_some())
            && total(&self.plague) == Some(self.count)
            && self
                .disease
                .values()
                .all(|counts| total(counts) == Some(self.count))
            && self
                .conditions
                .values()
                .all(|counts| !counts.is_empty() && total(counts) == Some(self.count))
    }
}

/// Check saved away rows against their group count, buildings and disease table.
#[must_use]
pub fn valid_rows(
    states: &DiseaseStates,
    conditions: Option<&ConditionStates>,
    rows: &[AwayRow],
    count: u64,
    by_building: &[(u32, u64)],
) -> bool {
    if rows.is_empty() {
        return states.diseases.is_empty() && by_building.is_empty();
    }
    let mut total = 0_u64;
    let mut buildings = BTreeMap::<u32, u64>::new();
    for row in rows {
        if !row.valid()
            || !row.disease.keys().eq(states.diseases.keys())
            || conditions.map_or(!row.conditions.is_empty(), |conditions| {
                !conditions.ids().iter().eq(row.conditions.keys())
                    || conditions
                        .cell(crate::deaths::DeathPlans::index(
                            row.sex,
                            crate::population::Stage::Adult,
                        ))
                        .is_none_or(|cell| {
                            cell.states()
                                .zip(row.conditions.values())
                                .any(|(home, away)| home.len() != away.len())
                        })
            })
        {
            return false;
        }
        let Some(next) = total.checked_add(row.count) else {
            return false;
        };
        total = next;
        if let Some(building) = row.building {
            let entry = buildings.entry(building).or_default();
            let Some(next) = entry.checked_add(row.count) else {
                return false;
            };
            *entry = next;
        }
    }
    total == count && buildings.into_iter().eq(by_building.iter().copied())
}

/// Add a settlement's flags without changing any away person's memberships.
/// Returns false without mutation if a flag exceeds its held row.
pub fn flag_rows(rows: &mut [AwayRow], flags: &[u64]) -> bool {
    if rows.len() != flags.len()
        || rows.iter().zip(flags).any(|(row, &count)| {
            !row.valid() || count > row.count - row.flagged || (count > 0 && row.job.is_none())
        })
    {
        return false;
    }
    for (row, count) in rows.iter_mut().zip(flags) {
        row.flagged += count;
    }
    true
}

/// Move selected adult hands out of the home's disease counts atomically.
/// Returns none if a condition cannot supply the selected people.
pub fn depart(
    states: &mut DiseaseStates,
    conditions: &mut Option<ConditionStates>,
    selection: &[SelectedHands],
) -> Option<Vec<AwayRow>> {
    let mut next = states.clone();
    let mut next_conditions = conditions.clone();
    let condition_ids = next_conditions
        .as_ref()
        .map_or_else(Vec::new, |value| value.ids().to_vec());
    let unfixed = vec![None; condition_ids.len()];
    let mut rows = Vec::new();
    for selected in selection {
        if selected.count == 0 {
            return None;
        }
        let index = crate::deaths::DeathPlans::index(selected.sex, crate::population::Stage::Adult);
        let condition_counts = if let Some(conditions) = &next_conditions {
            conditions
                .ids()
                .iter()
                .zip(conditions.cell(index)?.states())
                .map(|(id, states)| (id.clone(), vec![0; states.len()]))
                .collect()
        } else {
            BTreeMap::new()
        };
        let mut row = AwayRow {
            building: selected.job.as_ref().map(|(building, _)| *building),
            job: selected.job.as_ref().map(|(_, job)| job.clone()),
            sex: selected.sex,
            count: selected.count,
            flagged: 0,
            disease: next
                .diseases
                .keys()
                .map(|id| (id.clone(), [0; 3]))
                .collect(),
            conditions: condition_counts,
            plague: [0; 4],
        };
        for _ in 0..selected.count {
            for (id, track) in &mut next.diseases {
                let membership = track.cells[index].take_membership(None)?;
                row.disease.get_mut(id)?[membership] += 1;
            }
            let membership = next.plague[index].take_membership(None)?;
            row.plague[membership] += 1;
            if let Some(conditions) = &mut next_conditions {
                let states = conditions.take(index, &unfixed)?;
                for (id, state) in condition_ids.iter().zip(states) {
                    *row.conditions.get_mut(id)?.get_mut(state)? += 1;
                }
            }
        }
        if !row.valid() {
            return None;
        }
        rows.push(row);
    }
    *states = next;
    *conditions = next_conditions;
    Some(rows)
}

/// Restore previously selected people and their exact disease states atomically.
pub fn return_home(
    states: &mut DiseaseStates,
    conditions: &mut Option<ConditionStates>,
    rows: &[AwayRow],
) -> bool {
    let mut next = states.clone();
    let mut next_conditions = conditions.clone();
    for row in rows {
        if !row.valid() || row.disease.len() != next.diseases.len() {
            return false;
        }
        let index = crate::deaths::DeathPlans::index(row.sex, crate::population::Stage::Adult);
        for (id, counts) in &row.disease {
            let Some(track) = next.diseases.get_mut(id) else {
                return false;
            };
            for (state, &count) in counts.iter().enumerate() {
                for _ in 0..count {
                    if !track.cells[index].put_membership(state) {
                        return false;
                    }
                }
            }
        }
        for (state, &count) in row.plague.iter().enumerate() {
            for _ in 0..count {
                if !next.plague[index].put_membership(state) {
                    return false;
                }
            }
        }
        match &mut next_conditions {
            Some(conditions) => {
                if !conditions.ids().iter().eq(row.conditions.keys()) {
                    return false;
                }
                let mut counts = row.conditions.values().cloned().collect::<Vec<_>>();
                for _ in 0..row.count {
                    let mut states = Vec::with_capacity(counts.len());
                    for counts in &mut counts {
                        let Some(index) = counts.iter().position(|&count| count > 0) else {
                            return false;
                        };
                        counts[index] -= 1;
                        states.push(index);
                    }
                    if !conditions.put(index, &states) {
                        return false;
                    }
                }
            }
            None if !row.conditions.is_empty() => return false,
            None => {}
        }
    }
    *states = next;
    *conditions = next_conditions;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        disease::{DiseaseCell, DiseaseTrack, PlagueCell},
        roster::SelectedHands,
    };

    fn held(sex: Sex) -> AwayRow {
        AwayRow {
            building: Some(0),
            job: Some("field".into()),
            sex,
            count: 1,
            flagged: 0,
            disease: BTreeMap::new(),
            conditions: BTreeMap::new(),
            plague: [1, 0, 0, 0],
        }
    }

    #[test]
    fn settlement_applies_both_limits_and_flags_newer_holds_first() {
        let rows = [held(Sex::Man), held(Sex::Man), held(Sex::Woman)];
        let result = settle(
            &crate::SexCounts { men: 2, women: 1 },
            &rows,
            4,
            &crate::SexCounts { men: 3, women: 4 },
            Some(500),
            || false,
        )
        .unwrap();
        assert_eq!(result.flags, [1, 1, 0]);
        assert_eq!(result.home_released, crate::SexCounts::default());
    }

    #[test]
    fn ck456_targeted_settlement_releases_the_sex_with_more_excess() {
        let result = settle(
            &crate::SexCounts { men: 6, women: 4 },
            &[],
            6,
            &crate::SexCounts { men: 6, women: 6 },
            Some(800),
            || panic!("excess is unequal"),
        )
        .unwrap();
        assert_eq!(result.home_released, crate::SexCounts { men: 4, women: 0 });
        assert_eq!(result.home_order, [Sex::Man; 4]);
    }

    #[test]
    fn settlement_tie_flags_an_away_person_before_releasing_someone_home() {
        let rows = [held(Sex::Woman)];
        let result = settle(
            &crate::SexCounts { men: 1, women: 0 },
            &rows,
            1,
            &crate::SexCounts { men: 1, women: 1 },
            None,
            || panic!("no random tie needed"),
        )
        .unwrap();
        assert_eq!(result.flags, [1]);
        assert_eq!(result.home_released, crate::SexCounts::default());
    }

    #[test]
    fn home_losses_keep_the_sex_order_used_for_replacement_offers() {
        let result = settle(
            &crate::SexCounts { men: 3, women: 2 },
            &[],
            2,
            &crate::SexCounts { men: 3, women: 2 },
            Some(500),
            || false,
        )
        .unwrap();
        assert_eq!(result.home_order, [Sex::Man, Sex::Man, Sex::Woman]);
        assert_eq!(result.home_released, crate::SexCounts { men: 2, women: 1 });
    }

    #[test]
    fn a_partial_flag_survives_a_save_and_leaves_other_memberships_unchanged() {
        let mut row = held(Sex::Man);
        row.count = 3;
        row.plague = [1, 1, 0, 1];
        row.disease.insert("smallpox".into(), [1, 1, 1]);
        let mut rows = vec![row];
        assert!(flag_rows(&mut rows, &[1]));
        let after = rows.clone();
        assert!(!flag_rows(&mut rows, &[3]));
        assert_eq!(rows, after);
        let mut bytes = Vec::new();
        rows[0].encode(&mut bytes).unwrap();
        assert_eq!(AwayRow::decode(&mut Reader::new(&bytes)).unwrap(), rows[0]);
        let result = settle(
            &crate::SexCounts::default(),
            &rows,
            1,
            &crate::SexCounts { men: 3, women: 3 },
            None,
            || false,
        )
        .unwrap();
        assert_eq!(result.flags, [1]);
    }

    #[test]
    fn departure_and_return_keep_every_condition_and_preserve_allocation_carries() {
        let index = crate::deaths::DeathPlans::index(Sex::Man, crate::population::Stage::Adult);
        let mut states = DiseaseStates::default();
        let mut track = DiseaseTrack {
            introduction_ppm: 900_000,
            cells: std::array::from_fn(|_| DiseaseCell::default()),
        };
        track.cells[index] = DiseaseCell::new(2, 1, 1);
        states.diseases.insert("smallpox".into(), track);
        states.plague[index] = PlagueCell::new(3, 1, 0, 0);
        let selection = [SelectedHands {
            job: Some((2, "field".into())),
            sex: Sex::Man,
            count: 2,
        }];
        let mut cells = std::array::from_fn(|_| {
            crate::population::Memberships::new(0, vec![vec![0, 0], vec![0, 0, 0, 0]]).unwrap()
        });
        cells[index] =
            crate::population::Memberships::new(4, vec![vec![2, 2], vec![3, 0, 0, 1]]).unwrap();
        let mut conditions =
            Some(ConditionStates::new(vec!["cancer".into(), "pku_mark".into()], cells).unwrap());
        let rows = depart(&mut states, &mut conditions, &selection).unwrap();
        assert!(valid_rows(
            &states,
            conditions.as_ref(),
            &rows,
            2,
            &[(2, 2)]
        ));
        assert!(!valid_rows(
            &states,
            conditions.as_ref(),
            &rows,
            2,
            &[(2, 1)]
        ));
        assert_eq!(rows[0].conditions["cancer"].iter().sum::<u64>(), 2);
        assert_eq!(rows[0].conditions["pku_mark"].iter().sum::<u64>(), 2);
        assert_eq!(rows[0].disease["smallpox"].iter().sum::<u64>(), 2);
        assert_eq!(rows[0].plague.iter().sum::<u64>(), 2);
        let mut bytes = Vec::new();
        rows[0].encode(&mut bytes).unwrap();
        let loaded = AwayRow::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(loaded, rows[0]);
        assert!(return_home(&mut states, &mut conditions, &[loaded]));
        let cell = conditions.as_ref().unwrap().cell(index).unwrap();
        assert_eq!(
            cell.states().collect::<Vec<_>>(),
            vec![&[2, 2][..], &[3, 0, 0, 1][..]]
        );
        let home = &states.diseases["smallpox"].cells[index];
        assert_eq!((home.susceptible, home.infected, home.immune), (2, 1, 1));
        assert_eq!(
            (
                states.plague[index].susceptible,
                states.plague[index].bubonic
            ),
            (3, 1)
        );
        let before = states.clone();
        let conditions_before = conditions.clone();
        let invalid = [SelectedHands {
            job: None,
            sex: Sex::Man,
            count: 5,
        }];
        assert!(depart(&mut states, &mut conditions, &invalid).is_none());
        assert_eq!(states, before);
        assert_eq!(conditions, conditions_before);
    }
}
