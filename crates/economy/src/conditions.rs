//! Saved independent noninfectious conditions for anonymous home cells.

use ck_sim::{Canonical, CanonicalError, Reader};

use crate::population::Memberships;

/// Conditions share people, but each condition has exclusive, ordered states.
/// Joint states (such as PKU and a childhood mark) are represented in one row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConditionStates {
    ids: Vec<String>,
    cells: [Memberships; 10],
    onset_carries: Vec<[crate::disease::FlowCarry; 10]>,
    recovery_carries: Vec<[crate::disease::FlowCarry; 10]>,
}

impl ConditionStates {
    /// Construct a state only when every cell has the same named state schema.
    /// Condition names must be unique and sorted so membership vectors are stable.
    #[must_use]
    pub fn new(ids: Vec<String>, cells: [Memberships; 10]) -> Option<Self> {
        if ids.is_empty()
            || ids.iter().any(String::is_empty)
            || ids.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return None;
        }
        let schema = cells[0].states().map(<[u64]>::len).collect::<Vec<_>>();
        if schema.len() != ids.len()
            || schema.contains(&0)
            || cells
                .iter()
                .any(|cell| cell.states().map(<[u64]>::len).ne(schema.iter().copied()))
        {
            return None;
        }
        let onset_carries = ids
            .iter()
            .map(|_| std::array::from_fn(|_| crate::disease::FlowCarry::default()))
            .collect();
        let recovery_carries = ids
            .iter()
            .map(|_| std::array::from_fn(|_| crate::disease::FlowCarry::default()))
            .collect();
        Some(Self {
            ids,
            cells,
            onset_carries,
            recovery_carries,
        })
    }

    /// Create empty cells with the same condition schema and no carried progress.
    #[must_use]
    pub fn empty_like(&self) -> Option<Self> {
        let widths = self.cells[0].states().map(<[u64]>::len).collect::<Vec<_>>();
        let cells = (0..10)
            .map(|_| Memberships::new(0, widths.iter().map(|&width| vec![0; width]).collect()))
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()?;
        Self::new(self.ids.clone(), cells)
    }

    /// Stable condition identifiers.
    #[must_use]
    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    /// Add a named independent condition to all home cells atomically.
    pub fn insert_condition(&mut self, id: String, counts: [Vec<u64>; 10]) -> bool {
        if id.is_empty() {
            return false;
        }
        let Err(index) = self.ids.binary_search(&id) else {
            return false;
        };
        let width = counts[0].len();
        if width == 0 || counts.iter().any(|cell| cell.len() != width) {
            return false;
        }
        let mut next = self.clone();
        for (cell, states) in next.cells.iter_mut().zip(counts) {
            if !cell.insert_condition(index, states) {
                return false;
            }
        }
        next.recovery_carries.insert(
            index,
            std::array::from_fn(|_| crate::disease::FlowCarry::default()),
        );
        next.ids.insert(index, id);
        next.onset_carries.insert(
            index,
            std::array::from_fn(|_| crate::disease::FlowCarry::default()),
        );
        *self = next;
        true
    }

    /// Apply one condition's expected onset to the live source, preserving all other memberships.
    /// The saved fractional carry drops blocked whole people and is unchanged on invalid input.
    pub fn onset(
        &mut self,
        cell: usize,
        id: &str,
        from: usize,
        to: usize,
        expected: &num_rational::BigRational,
    ) -> Option<u64> {
        if from == to {
            return None;
        }
        let index = self
            .ids
            .binary_search_by(|name| name.as_str().cmp(id))
            .ok()?;
        let mut next = self.clone();
        let row = next.cells.get(cell)?;
        let states = row.states().nth(index)?;
        let source = *states.get(from)?;
        states.get(to)?;
        let moved = next
            .onset_carries
            .get_mut(index)?
            .get_mut(cell)?
            .take(expected, source)?;
        if !next.cells.get_mut(cell)?.transition(index, from, to, moved) {
            return None;
        }
        *self = next;
        Some(moved)
    }

    /// Onset that also fixes another independent condition on the selected people.
    pub fn onset_with_mark(
        &mut self,
        cell: usize,
        id: &str,
        mark: &str,
        expected: &num_rational::BigRational,
    ) -> Option<u64> {
        let index = self
            .ids
            .binary_search_by(|name| name.as_str().cmp(id))
            .ok()?;
        let mark_index = self
            .ids
            .binary_search_by(|name| name.as_str().cmp(mark))
            .ok()?;
        if index == mark_index {
            return None;
        }
        let mut next = self.clone();
        let row = next.cells.get(cell)?.states().nth(index)?;
        let source = *row.first()?;
        row.get(1)?;
        next.cells.get(cell)?.states().nth(mark_index)?.get(1)?;
        let moved = next
            .onset_carries
            .get_mut(index)?
            .get_mut(cell)?
            .take(expected, source)?;
        for _ in 0..moved {
            let mut states = next.take_restricted(cell, id, &[0])?;
            states[index] = 1;
            states[mark_index] = 1;
            if !next.put(cell, &states) {
                return None;
            }
        }
        *self = next;
        Some(moved)
    }

    /// Recover members with a carry independent of the condition's onset carry.
    pub fn recover(
        &mut self,
        cell: usize,
        id: &str,
        from: usize,
        to: usize,
        expected: &num_rational::BigRational,
    ) -> Option<u64> {
        if from == to {
            return None;
        }
        let index = self
            .ids
            .binary_search_by(|name| name.as_str().cmp(id))
            .ok()?;
        let mut next = self.clone();
        let states = next.cells.get(cell)?.states().nth(index)?;
        let source = *states.get(from)?;
        states.get(to)?;
        let moved = next
            .recovery_carries
            .get_mut(index)?
            .get_mut(cell)?
            .take(expected, source)?;
        if !next.cells.get_mut(cell)?.transition(index, from, to, moved) {
            return None;
        }
        *self = next;
        Some(moved)
    }

    /// Inspect one home cell without changing its allocation carries.
    #[must_use]
    pub fn cell(&self, index: usize) -> Option<&Memberships> {
        self.cells.get(index)
    }

    /// Remove an anonymous person, returning their states for an away roster.
    /// Fixed states can constrain a selected cause or a jointly marked condition.
    pub fn take(&mut self, index: usize, fixed: &[Option<usize>]) -> Option<Vec<usize>> {
        self.cells.get_mut(index)?.remove(fixed)
    }

    /// Remove a person while restricting one condition to an allowed state set.
    pub fn take_restricted(
        &mut self,
        index: usize,
        condition: &str,
        allowed: &[usize],
    ) -> Option<Vec<usize>> {
        let position = self
            .ids
            .binary_search_by(|id| id.as_str().cmp(condition))
            .ok()?;
        self.cells
            .get_mut(index)?
            .remove_restricted(position, allowed)
    }

    /// Add an anonymous person with their previously selected states.
    pub fn put(&mut self, index: usize, states: &[usize]) -> bool {
        self.cells
            .get_mut(index)
            .is_some_and(|cell| cell.add(states))
    }

    /// Transfer a person's condition states to another pop, leaving allocation carries at the source.
    /// Returns the selected states, or none without changing either pop.
    pub fn transfer_person_to(
        &mut self,
        destination: &mut Self,
        cell: usize,
        fixed: &[Option<usize>],
    ) -> Option<Vec<usize>> {
        if self.ids != destination.ids {
            return None;
        }
        let mut source = self.clone();
        let mut target = destination.clone();
        let states = source.take(cell, fixed)?;
        if !target.put(cell, &states) {
            return None;
        }
        *self = source;
        *destination = target;
        Some(states)
    }

    /// Carry all of one person's memberships between home cells atomically.
    pub fn move_person(&mut self, from: usize, to: usize, fixed: &[Option<usize>]) -> bool {
        if from >= self.cells.len() || to >= self.cells.len() || from == to {
            return false;
        }
        let mut next = self.clone();
        let Some(states) = next.take(from, fixed) else {
            return false;
        };
        if !next.put(to, &states) {
            return false;
        }
        *self = next;
        true
    }
}

impl Canonical for ConditionStates {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.ids.encode(out)?;
        for cell in &self.cells {
            cell.encode(out)?;
        }
        for condition in &self.onset_carries {
            for carry in condition {
                carry.encode(out)?;
            }
        }
        for condition in &self.recovery_carries {
            for carry in condition {
                carry.encode(out)?;
            }
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let ids = Vec::<String>::decode(input)?;
        let mut cells = Vec::with_capacity(10);
        for _ in 0..10 {
            cells.push(Memberships::decode(input)?);
        }
        let cells = cells.try_into().map_err(|_| CanonicalError::BadTag {
            ty: "condition cells",
            tag: 0,
        })?;
        let mut result = Self::new(ids, cells).ok_or(CanonicalError::BadTag {
            ty: "condition schema",
            tag: 0,
        })?;
        for condition in &mut result.onset_carries {
            for carry in condition {
                *carry = crate::disease::FlowCarry::decode(input)?;
            }
        }
        for condition in &mut result.recovery_carries {
            for carry in condition {
                *carry = crate::disease::FlowCarry::decode(input)?;
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onset_and_recovery_keep_independent_carries_through_save() {
        let mut cells = std::array::from_fn(|_| Memberships::new(0, vec![vec![0, 0]]).unwrap());
        cells[0] = Memberships::new(2, vec![vec![1, 1]]).unwrap();
        let mut state = ConditionStates::new(vec!["scurvy".into()], cells).unwrap();
        let fraction = |a: i32, b: i32| num_rational::BigRational::new(a.into(), b.into());
        assert_eq!(
            state.onset(0, "scurvy", 0, 1, &fraction(3_i32, 4_i32)),
            Some(0)
        );
        assert_eq!(
            state.recover(0, "scurvy", 1, 0, &fraction(1_i32, 2_i32)),
            Some(0)
        );
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        state = ConditionStates::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(
            state.onset(0, "scurvy", 0, 1, &fraction(1_i32, 4_i32)),
            Some(1)
        );
        assert_eq!(
            state.recover(0, "scurvy", 1, 0, &fraction(1_i32, 2_i32)),
            Some(1)
        );
    }

    #[test]
    fn movement_transfers_joint_and_independent_states_atomically() {
        let mut cells =
            std::array::from_fn(|_| Memberships::new(0, vec![vec![0; 4], vec![0; 2]]).unwrap());
        cells[2] = Memberships::new(1, vec![vec![0, 0, 1, 0], vec![0, 1]]).unwrap();
        let ids = vec!["pku_mark".into(), "smoke_lung".into()];
        let mut source = ConditionStates::new(ids.clone(), cells).unwrap();
        let cells =
            std::array::from_fn(|_| Memberships::new(0, vec![vec![0; 4], vec![0; 2]]).unwrap());
        let mut destination = ConditionStates::new(ids, cells).unwrap();
        assert_eq!(
            source.transfer_person_to(&mut destination, 2, &[Some(2), Some(1)]),
            Some(vec![2, 1])
        );
        assert_eq!(source.cell(2).unwrap().people(), 0);
        assert_eq!(
            destination.cell(2).unwrap().states().collect::<Vec<_>>(),
            vec![&[0, 0, 1, 0][..], &[0, 1][..]]
        );
        let before = (source.clone(), destination.clone());
        assert!(
            source
                .transfer_person_to(&mut destination, 2, &[None, None])
                .is_none()
        );
        assert_eq!((source, destination), before);
    }

    #[test]
    fn onset_carry_survives_save_and_changes_only_its_condition() {
        use num_rational::BigRational;
        let mut cells =
            std::array::from_fn(|_| Memberships::new(0, vec![vec![0, 0], vec![0, 0, 0]]).unwrap());
        cells[4] = Memberships::new(3, vec![vec![3, 0], vec![1, 2, 0]]).unwrap();
        let mut state =
            ConditionStates::new(vec!["cancer".into(), "haemochromatosis".into()], cells).unwrap();
        let three_fifths = BigRational::new(3.into(), 5.into());
        assert_eq!(state.onset(4, "cancer", 0, 1, &three_fifths), Some(0));
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let mut loaded = ConditionStates::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(loaded.onset(4, "cancer", 0, 1, &three_fifths), Some(1));
        assert_eq!(
            loaded.cell(4).unwrap().states().collect::<Vec<_>>(),
            vec![&[2, 1][..], &[1, 2, 0][..]]
        );
        assert_eq!(
            loaded.onset(
                4,
                "haemochromatosis",
                1,
                2,
                &BigRational::from_integer(3.into())
            ),
            Some(2)
        );
        let before = loaded.clone();
        assert_eq!(
            loaded.onset(4, "cancer", 0, 1, &BigRational::from_integer((-1).into())),
            None
        );
        assert_eq!(loaded, before);
        assert_eq!(loaded.onset(4, "cancer", 0, 0, &three_fifths), None);
        assert_eq!(loaded, before);
    }

    #[test]
    fn joint_mark_and_independent_disease_follow_a_person_and_roundtrip() {
        // Three exclusive joint states: neither, marked alone, marked with PKU.
        let mut cells =
            std::array::from_fn(|_| Memberships::new(0, vec![vec![0; 3], vec![0; 2]]).unwrap());
        cells[0] = Memberships::new(3, vec![vec![1, 1, 1], vec![2, 1]]).unwrap();
        let mut state =
            ConditionStates::new(vec!["child_mark_pku".into(), "smoke_lung".into()], cells)
                .unwrap();
        assert!(state.move_person(0, 1, &[Some(2), Some(1)]));
        assert_eq!(state.cell(0).unwrap().people(), 2);
        assert_eq!(
            state.cell(1).unwrap().states().collect::<Vec<_>>(),
            vec![&[0, 0, 1][..], &[0, 1][..]]
        );
        let before = state.clone();
        assert!(!state.move_person(0, 1, &[Some(2), None]));
        assert_eq!(state, before);
        let away = state.take(1, &[None, None]).unwrap();
        assert_eq!(away, vec![2, 1]);
        assert!(state.put(1, &away));
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        assert_eq!(
            ConditionStates::decode(&mut Reader::new(&bytes)).unwrap(),
            state
        );
    }

    #[test]
    fn inconsistent_schemas_are_rejected() {
        let cells = std::array::from_fn(|i| {
            Memberships::new(0, vec![vec![0; if i == 9 { 3 } else { 2 }]]).unwrap()
        });
        assert!(ConditionStates::new(vec!["cancer".into()], cells).is_none());
    }

    #[test]
    fn restricted_selection_takes_only_a_matching_marked_state() {
        let mut cells = std::array::from_fn(|_| Memberships::new(0, vec![vec![0; 4]]).unwrap());
        cells[0] = Memberships::new(4, vec![vec![2, 1, 1, 0]]).unwrap();
        let mut conditions = ConditionStates::new(vec!["pku_mark".into()], cells).unwrap();
        let first = conditions.take_restricted(0, "pku_mark", &[1, 2]).unwrap();
        let second = conditions.take_restricted(0, "pku_mark", &[1, 2]).unwrap();
        assert_ne!(first, second);
        let before = conditions.clone();
        assert!(conditions.take_restricted(0, "pku_mark", &[1, 2]).is_none());
        assert_eq!(conditions, before);
        assert_eq!(
            conditions.cell(0).unwrap().states().next().unwrap(),
            [2, 0, 0, 0]
        );
    }

    #[test]
    fn adding_a_condition_preserves_existing_members_and_rejects_partial_rows() {
        let cells = std::array::from_fn(|_| Memberships::new(2, vec![vec![1, 1]]).unwrap());
        let mut conditions = ConditionStates::new(vec!["pku_mark".into()], cells).unwrap();
        let mut bad = std::array::from_fn(|_| vec![2, 0]);
        bad[9] = vec![1, 0];
        let before = conditions.clone();
        assert!(!conditions.insert_condition("cancer".into(), bad));
        assert_eq!(conditions, before);
        assert!(conditions.insert_condition("cancer".into(), std::array::from_fn(|_| vec![1, 1])));
        assert_eq!(conditions.ids(), ["cancer", "pku_mark"]);
        assert_eq!(
            conditions.cell(9).unwrap().states().collect::<Vec<_>>(),
            vec![&[1, 1][..], &[1, 1][..]]
        );
    }
}
