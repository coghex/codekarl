//! Place-wide opening allocation of PKU and childhood disability marks.

use crate::disease::opening_allocation;
use crate::population::Stage;

/// Anonymous people in one opening cell, ordered by stage, sex, then pop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpeningCell {
    /// People in the cell, excluding named characters.
    pub people: u64,
    /// The cell's life stage.
    pub stage: Stage,
    /// Able adults of the same pop and sex, supplied only on a disabled cell.
    pub able_adults: u64,
    /// The pop's PKU two-copy share, in millionths.
    pub pku_ppm: u32,
}

/// Joint states in a cell: neither, marked alone, marked with PKU, PKU alone.
#[must_use]
pub fn joint_pku_marks(
    cells: &[OpeningCell],
    pku_draw: u32,
    mark_draw: u32,
) -> Option<Vec<[u64; 4]>> {
    let mut people = cells
        .iter()
        .map(|cell| match cell.stage {
            Stage::Disabled => cell.people.checked_add(cell.able_adults),
            Stage::Adult if cell.able_adults == 0 => Some(0),
            _ if cell.able_adults == 0 => Some(cell.people),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let mut shares = cells.iter().map(|cell| cell.pku_ppm).collect::<Vec<_>>();
    if shares.iter().any(|&share| share > 1_000_000) {
        return None;
    }
    // A disabled cell's quota is capped before place-wide rounding; excess
    // affected adults must not be reassigned to children or another pop.
    for (index, cell) in cells.iter().enumerate() {
        if cell.stage == Stage::Disabled
            && u128::from(people[index]) * u128::from(shares[index])
                > u128::from(cell.people) * 1_000_000
        {
            people[index] = cell.people;
            shares[index] = 1_000_000;
        }
    }
    // PKU-affected adults belong in the disabled cell; its capacity is firm.
    let caps = cells
        .iter()
        .map(|cell| {
            if cell.stage == Stage::Adult {
                0
            } else {
                cell.people
            }
        })
        .collect::<Vec<_>>();
    let pku = opening_allocation(&people, &shares, &caps, pku_draw)?;
    let eligible = cells
        .iter()
        .zip(&pku)
        .map(|(cell, &affected)| {
            if matches!(cell.stage, Stage::Infant | Stage::Child) {
                cell.people - affected
            } else {
                0
            }
        })
        .collect::<Vec<_>>();
    let marks = opening_allocation(&eligible, &vec![4_000; cells.len()], &eligible, mark_draw)?;
    cells
        .iter()
        .zip(pku)
        .zip(marks)
        .map(|((cell, pku), mark)| {
            let child = matches!(cell.stage, Stage::Infant | Stage::Child);
            Some([
                cell.people.checked_sub(pku)?.checked_sub(mark)?,
                mark,
                if child { pku } else { 0 },
                if child { 0 } else { pku },
            ])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pku_children_are_marked_and_affected_adults_are_disabled() {
        let cells = [
            OpeningCell {
                people: 1000,
                stage: Stage::Child,
                able_adults: 0,
                pku_ppm: 1_000,
            },
            OpeningCell {
                people: 1000,
                stage: Stage::Adult,
                able_adults: 0,
                pku_ppm: 1_000,
            },
            OpeningCell {
                people: 10,
                stage: Stage::Disabled,
                able_adults: 1000,
                pku_ppm: 1_000,
            },
        ];
        let states = joint_pku_marks(&cells, 0, 0).unwrap();
        assert_eq!(states[0][2], 1);
        assert_eq!(states[0][1], 4);
        assert_eq!(states[1][3], 0);
        assert_eq!(states[2][3], 2);
        assert!(
            states
                .iter()
                .zip(cells)
                .all(|(state, cell)| state.iter().sum::<u64>() == cell.people)
        );
    }

    #[test]
    fn pku_above_disabled_capacity_does_not_spill_into_children() {
        let cells = [
            OpeningCell {
                people: 10,
                stage: Stage::Child,
                able_adults: 0,
                pku_ppm: 0,
            },
            OpeningCell {
                people: 1000,
                stage: Stage::Adult,
                able_adults: 0,
                pku_ppm: 1_000_000,
            },
            OpeningCell {
                people: 10,
                stage: Stage::Disabled,
                able_adults: 1000,
                pku_ppm: 1_000_000,
            },
        ];
        let states = joint_pku_marks(&cells, 500_000, 500_000).unwrap();
        assert_eq!(states, vec![[10, 0, 0, 0], [1000, 0, 0, 0], [0, 0, 0, 10]]);
    }
}
