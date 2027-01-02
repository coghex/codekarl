//! Saved independent noninfectious conditions for anonymous home cells.

use std::sync::Arc;

use ck_sim::{Canonical, CanonicalError, Reader};

use crate::population::Memberships;

/// Conditions share people, but each condition has exclusive, ordered states.
/// Joint states (such as PKU and a childhood mark) are represented in one row.
///
/// Backed by copy-on-write [`Arc`] storage so cloning a [`crate::PlaceState`] or
/// [`crate::PopState`] for read-only views shares the condition tables in O(1)
/// without heap allocation, cloning only on mutation when shared.
#[derive(Clone, PartialEq, Eq)]
pub struct ConditionStates(Arc<ConditionStatesInner>);

impl std::fmt::Debug for ConditionStates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConditionStates")
            .field("ids", &self.0.ids)
            .field("cells", &self.0.cells)
            .field("onset_carries", &self.0.onset_carries)
            .field("recovery_carries", &self.0.recovery_carries)
            .field("disability_carries", &self.0.disability_carries)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ConditionStatesInner {
    ids: Vec<String>,
    cells: [Memberships; 10],
    onset_carries: Vec<[crate::disease::FlowCarry; 10]>,
    recovery_carries: Vec<[crate::disease::FlowCarry; 10]>,
    disability_carries: Vec<[crate::disease::FlowCarry; 10]>,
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
        let disability_carries = ids
            .iter()
            .map(|_| std::array::from_fn(|_| crate::disease::FlowCarry::default()))
            .collect();
        Some(Self(Arc::new(ConditionStatesInner {
            ids,
            cells,
            onset_carries,
            recovery_carries,
            disability_carries,
        })))
    }

    /// Create empty cells with the same condition schema and no carried progress.
    #[must_use]
    pub fn empty_like(&self) -> Option<Self> {
        let widths = self.0.cells[0]
            .states()
            .map(<[u64]>::len)
            .collect::<Vec<_>>();
        let cells = (0..10)
            .map(|_| Memberships::new(0, widths.iter().map(|&width| vec![0; width]).collect()))
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()?;
        Self::new(self.0.ids.clone(), cells)
    }

    /// Stable condition identifiers.
    #[inline]
    #[must_use]
    pub fn ids(&self) -> &[String] {
        &self.0.ids
    }

    /// Add a named independent condition to all home cells atomically.
    ///
    /// # Panics
    /// Panics if a cell violates the shared schema after every new row has been validated.
    pub fn insert_condition(&mut self, id: String, counts: [Vec<u64>; 10]) -> bool {
        if id.is_empty() {
            return false;
        }
        let Err(index) = self.0.ids.binary_search(&id) else {
            return false;
        };
        let width = counts[0].len();
        if width == 0 || counts.iter().any(|cell| cell.len() != width) {
            return false;
        }
        // Check every total before changing any cell. The common schema guarantees the insertion index is valid.
        if self.0.cells.iter().zip(&counts).any(|(cell, states)| {
            states
                .iter()
                .try_fold(0_u64, |sum, &count| sum.checked_add(count))
                != Some(cell.people())
        }) {
            return false;
        }
        let inner = Arc::make_mut(&mut self.0);
        for (cell, states) in inner.cells.iter_mut().zip(counts) {
            assert!(cell.insert_condition(index, states));
        }
        inner.recovery_carries.insert(
            index,
            std::array::from_fn(|_| crate::disease::FlowCarry::default()),
        );
        inner.disability_carries.insert(
            index,
            std::array::from_fn(|_| crate::disease::FlowCarry::default()),
        );
        inner.ids.insert(index, id);
        inner.onset_carries.insert(
            index,
            std::array::from_fn(|_| crate::disease::FlowCarry::default()),
        );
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
        expected: &ck_sim::exact_ratio::ExactRatio,
    ) -> Option<u64> {
        if from == to {
            return None;
        }
        let index = self
            .0
            .ids
            .binary_search_by(|name| name.as_str().cmp(id))
            .ok()?;
        let states = self.0.cells.get(cell)?.states().nth(index)?;
        let source = *states.get(from)?;
        states.get(to)?;
        let mut next_carry = self.0.onset_carries.get(index)?.get(cell)?.clone();
        let moved = next_carry.take(expected, source)?;
        let inner = Arc::make_mut(&mut self.0);
        let group = inner.cells.get_mut(cell)?;
        if !group.transition(index, from, to, moved) {
            return None;
        }
        inner.onset_carries[index][cell] = next_carry;
        Some(moved)
    }

    /// Onset that also fixes another independent condition on the selected people.
    pub fn onset_with_mark(
        &mut self,
        cell: usize,
        id: &str,
        mark: &str,
        expected: &ck_sim::exact_ratio::ExactRatio,
    ) -> Option<u64> {
        let index = self
            .0
            .ids
            .binary_search_by(|name| name.as_str().cmp(id))
            .ok()?;
        let mark_index = self
            .0
            .ids
            .binary_search_by(|name| name.as_str().cmp(mark))
            .ok()?;
        if index == mark_index {
            return None;
        }
        let group_ref = self.0.cells.get(cell)?;
        let row = group_ref.states().nth(index)?;
        let source = *row.first()?;
        row.get(1)?;
        group_ref.states().nth(mark_index)?.get(1)?;
        let mut next_carry = self.0.onset_carries.get(index)?.get(cell)?.clone();
        let moved = next_carry.take(expected, source)?;
        let next_group = if moved != 0 {
            // Restricted selection also advances the allocation carries of the other conditions.
            let mut next_group = group_ref.clone();
            for _ in 0..moved {
                let mut states = next_group.remove_restricted(index, &[0])?;
                states[index] = 1;
                states[mark_index] = 1;
                if !next_group.add(&states) {
                    return None;
                }
            }
            Some(next_group)
        } else {
            None
        };
        let inner = Arc::make_mut(&mut self.0);
        if let Some(next_group) = next_group {
            inner.cells[cell] = next_group;
        }
        inner.onset_carries[index][cell] = next_carry;
        Some(moved)
    }

    /// Recover members with a carry independent of the condition's onset carry.
    pub fn recover(
        &mut self,
        cell: usize,
        id: &str,
        from: usize,
        to: usize,
        expected: &ck_sim::exact_ratio::ExactRatio,
    ) -> Option<u64> {
        if from == to {
            return None;
        }
        let index = self
            .0
            .ids
            .binary_search_by(|name| name.as_str().cmp(id))
            .ok()?;
        let states = self.0.cells.get(cell)?.states().nth(index)?;
        let source = *states.get(from)?;
        states.get(to)?;
        let mut next_carry = self.0.recovery_carries.get(index)?.get(cell)?.clone();
        let moved = next_carry.take(expected, source)?;
        let inner = Arc::make_mut(&mut self.0);
        let group = inner.cells.get_mut(cell)?;
        if !group.transition(index, from, to, moved) {
            return None;
        }
        inner.recovery_carries[index][cell] = next_carry;
        Some(moved)
    }

    /// One day's disability flow for a condition's sick people in a cell (CK-459 §4): the whole people the saved fractional
    /// carry gives from the expected number, taken against the cell's people in `state`. Nobody is moved here; the caller
    /// disables or marks that many. The carry is unchanged on invalid input.
    pub fn disability_flow(
        &mut self,
        cell: usize,
        id: &str,
        state: usize,
        expected: &ck_sim::exact_ratio::ExactRatio,
    ) -> Option<u64> {
        let index = self
            .0
            .ids
            .binary_search_by(|name| name.as_str().cmp(id))
            .ok()?;
        let source = *self.0.cells.get(cell)?.states().nth(index)?.get(state)?;
        let mut next_carry = self.0.disability_carries.get(index)?.get(cell)?.clone();
        let moved = next_carry.take(expected, source)?;
        Arc::make_mut(&mut self.0).disability_carries[index][cell] = next_carry;
        Some(moved)
    }

    /// Inspect one home cell without changing its allocation carries.
    #[inline]
    #[must_use]
    pub fn cell(&self, index: usize) -> Option<&Memberships> {
        self.0.cells.get(index)
    }

    /// Remove an anonymous person, returning their states for an away roster.
    /// Fixed states can constrain a selected cause or a jointly marked condition.
    pub fn take(&mut self, index: usize, fixed: &[Option<usize>]) -> Option<Vec<usize>> {
        if !self.0.cells.get(index)?.can_remove(fixed) {
            return None;
        }
        Arc::make_mut(&mut self.0).cells[index].remove(fixed)
    }

    /// Remove a person while restricting one condition to an allowed state set.
    pub fn take_restricted(
        &mut self,
        index: usize,
        condition: &str,
        allowed: &[usize],
    ) -> Option<Vec<usize>> {
        let position = self
            .0
            .ids
            .binary_search_by(|id| id.as_str().cmp(condition))
            .ok()?;
        if !self
            .0
            .cells
            .get(index)?
            .can_remove_restricted(position, allowed)
        {
            return None;
        }
        Arc::make_mut(&mut self.0).cells[index].remove_restricted(position, allowed)
    }

    /// Add an anonymous person with their previously selected states.
    pub fn put(&mut self, index: usize, states: &[usize]) -> bool {
        if !self.0.cells.get(index).is_some_and(|c| c.can_add(states)) {
            return false;
        }
        Arc::make_mut(&mut self.0).cells[index].add(states)
    }

    /// Transfer a person's condition states to another pop, leaving allocation carries at the source.
    /// Returns the selected states, or none without changing either pop.
    pub fn transfer_person_to(
        &mut self,
        destination: &mut Self,
        cell: usize,
        fixed: &[Option<usize>],
    ) -> Option<Vec<usize>> {
        if self.0.ids != destination.0.ids {
            return None;
        }
        let source_cell = self.0.cells.get(cell)?;
        let target_cell = destination.0.cells.get(cell)?;
        if !source_cell.can_remove(fixed) || !target_cell.can_accept_fixed(fixed) {
            return None;
        }
        let mut next_source = source_cell.clone();
        let states = next_source.remove(fixed)?;
        if !target_cell.can_add(&states) {
            return None;
        }
        let added = Arc::make_mut(&mut destination.0).cells[cell].add(&states);
        debug_assert!(added);
        Arc::make_mut(&mut self.0).cells[cell] = next_source;
        Some(states)
    }

    /// Carry all of one person's memberships between home cells atomically.
    pub fn move_person(&mut self, from: usize, to: usize, fixed: &[Option<usize>]) -> bool {
        if from >= self.0.cells.len() || to >= self.0.cells.len() || from == to {
            return false;
        }
        if !self.0.cells[from].can_remove(fixed) || self.0.cells[to].people() == u64::MAX {
            return false;
        }
        let mut source = self.0.cells[from].clone();
        let Some(states) = source.remove(fixed) else {
            return false;
        };
        if !self.0.cells[to].can_add(&states) {
            return false;
        }
        let inner = Arc::make_mut(&mut self.0);
        let added = inner.cells[to].add(&states);
        debug_assert!(added);
        inner.cells[from] = source;
        true
    }
}

impl Canonical for ConditionStates {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.0.ids.encode(out)?;
        for cell in &self.0.cells {
            cell.encode(out)?;
        }
        for condition in &self.0.onset_carries {
            for carry in condition {
                carry.encode(out)?;
            }
        }
        for condition in &self.0.recovery_carries {
            for carry in condition {
                carry.encode(out)?;
            }
        }
        for condition in &self.0.disability_carries {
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
        let inner = Arc::make_mut(&mut result.0);
        for condition in &mut inner.onset_carries {
            for carry in condition {
                *carry = crate::disease::FlowCarry::decode(input)?;
            }
        }
        for condition in &mut inner.recovery_carries {
            for carry in condition {
                *carry = crate::disease::FlowCarry::decode(input)?;
            }
        }
        for condition in &mut inner.disability_carries {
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

    use ck_sim::exact_ratio::ExactRatio;

    fn table(ids: &[&str], rows: &[Vec<u64>], people: u64) -> ConditionStates {
        let empty = rows.iter().map(|row| vec![0; row.len()]).collect();
        let empty = Memberships::new(0, empty).unwrap();
        let mut cells = std::array::from_fn(|_| empty.clone());
        cells[0] = Memberships::new(people, rows.to_vec()).unwrap();
        ConditionStates::new(ids.iter().map(|id| (*id).into()).collect(), cells).unwrap()
    }

    #[test]
    fn rejected_flows_leave_memberships_and_carries_unchanged() {
        let mut state = table(
            &["mark", "one_state", "scurvy"],
            &[vec![2, 0], vec![2], vec![1, 1]],
            2,
        );
        let half = ExactRatio::from_signed(1, 2);
        let negative = ExactRatio::from(-1);
        assert_eq!(state.onset(0, "scurvy", 0, 1, &half), Some(0));
        assert_eq!(state.recover(0, "scurvy", 1, 0, &half), Some(0));
        let before = state.clone();
        for (cell, id, from, to, expected) in [
            (10, "scurvy", 0, 1, &half),
            (0, "missing", 0, 1, &half),
            (0, "scurvy", 2, 1, &half),
            (0, "scurvy", 0, 2, &half),
            (0, "scurvy", 0, 0, &half),
            (0, "scurvy", 0, 1, &negative),
        ] {
            assert_eq!(state.onset(cell, id, from, to, expected), None);
            assert_eq!(state, before);
            assert_eq!(state.recover(cell, id, from, to, expected), None);
            assert_eq!(state, before);
        }
        for (cell, id, mark, expected) in [
            (10, "scurvy", "mark", &half),
            (0, "missing", "mark", &half),
            (0, "scurvy", "missing", &half),
            (0, "scurvy", "scurvy", &half),
            (0, "one_state", "mark", &half),
            (0, "scurvy", "one_state", &half),
            (0, "scurvy", "mark", &negative),
        ] {
            assert_eq!(state.onset_with_mark(cell, id, mark, expected), None);
            assert_eq!(state, before);
        }
    }

    #[test]
    fn marked_onset_keeps_the_third_conditions_allocation_across_save() {
        let mut state = table(
            &["pelvis_mark", "rickets", "scurvy"],
            &[vec![2, 0], vec![2, 0], vec![1, 1]],
            2,
        );
        assert_eq!(
            state.onset_with_mark(0, "rickets", "pelvis_mark", &ExactRatio::ONE),
            Some(1)
        );

        // A real unrestricted removal and return leaves the counts unchanged and sets the expected carries.
        let mut expected = table(
            &["pelvis_mark", "rickets", "scurvy"],
            &[vec![1, 1], vec![1, 1], vec![1, 1]],
            2,
        );
        let picked = expected.take(0, &[Some(0), Some(0), None]).unwrap();
        assert_eq!(picked, [0, 0, 0]);
        assert!(expected.put(0, &picked));
        assert_eq!(state, expected);

        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let mut loaded = ConditionStates::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(loaded, state);
        assert_eq!(state.take(0, &[None; 3]), Some(vec![0, 0, 1]));
        assert_eq!(loaded.take(0, &[None; 3]), Some(vec![0, 0, 1]));
    }

    #[test]
    fn rejected_insert_keeps_all_existing_rows() {
        let mut state = table(&["scurvy"], &[vec![1, 1]], 2);
        let before = state.clone();
        for id in ["", "scurvy"] {
            assert!(!state.insert_condition(
                id.into(),
                std::array::from_fn(|i| vec![if i == 0 { 2 } else { 0 }])
            ));
            assert_eq!(state, before);
        }
        assert!(!state.insert_condition("mark".into(), std::array::from_fn(|_| vec![])));
        assert_eq!(state, before);
        assert!(
            !state.insert_condition("mark".into(), std::array::from_fn(|i| vec![0; 1 + i % 2]))
        );
        assert_eq!(state, before);
        assert!(!state.insert_condition(
            "mark".into(),
            std::array::from_fn(|i| if i == 0 {
                vec![u64::MAX, 1]
            } else {
                vec![0, 0]
            })
        ));
        assert_eq!(state, before);
    }

    #[test]
    fn rejected_move_keeps_both_groups() {
        let mut state = table(&["scurvy"], &[vec![1, 1]], 2);
        Arc::make_mut(&mut state.0).cells[2] =
            Memberships::new(u64::MAX, vec![vec![u64::MAX, 0]]).unwrap();
        let before = state.clone();
        for (from, to, fixed) in [
            (10, 1, &[None][..]),
            (0, 10, &[None][..]),
            (0, 0, &[None][..]),
            (1, 0, &[None][..]),
            (0, 1, &[][..]),
            (0, 1, &[Some(2)][..]),
            (0, 2, &[None][..]),
        ] {
            assert!(!state.move_person(from, to, fixed));
            assert_eq!(state, before);
        }
    }

    #[test]
    fn rejected_transfer_keeps_both_tables_even_after_selection() {
        let mut source = table(&["scurvy"], &[vec![1, 1]], 2);
        for (ids, rows, people, cell, fixed) in [
            (vec!["mark"], vec![vec![0, 0]], 0, 0, &[None][..]),
            (vec!["scurvy"], vec![vec![0, 0]], 0, 10, &[None][..]),
            (vec!["scurvy"], vec![vec![0, 0]], 0, 0, &[][..]),
            (vec!["scurvy"], vec![vec![0, 0]], 0, 0, &[Some(2)][..]),
            (vec!["scurvy"], vec![vec![0]], 0, 0, &[Some(1)][..]),
            (
                vec!["scurvy"],
                vec![vec![u64::MAX, 0]],
                u64::MAX,
                0,
                &[None][..],
            ),
        ] {
            let mut destination = table(&ids, &rows, people);
            let before = (source.clone(), destination.clone());
            assert_eq!(
                source.transfer_person_to(&mut destination, cell, fixed),
                None
            );
            assert_eq!((&source, &destination), (&before.0, &before.1));
        }
    }

    #[test]
    fn onset_and_recovery_keep_independent_carries_through_save() {
        let mut cells = std::array::from_fn(|_| Memberships::new(0, vec![vec![0, 0]]).unwrap());
        cells[0] = Memberships::new(2, vec![vec![1, 1]]).unwrap();
        let mut state = ConditionStates::new(vec!["scurvy".into()], cells).unwrap();
        let fraction = |a: i32, b: i32| ExactRatio::from_signed(i128::from(a), i128::from(b));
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
        let mut cells =
            std::array::from_fn(|_| Memberships::new(0, vec![vec![0, 0], vec![0, 0, 0]]).unwrap());
        cells[4] = Memberships::new(3, vec![vec![3, 0], vec![1, 2, 0]]).unwrap();
        let mut state =
            ConditionStates::new(vec!["cancer".into(), "haemochromatosis".into()], cells).unwrap();
        let three_fifths = ExactRatio::from_signed(3, 5);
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
            loaded.onset(4, "haemochromatosis", 1, 2, &ExactRatio::from(3)),
            Some(2)
        );
        let before = loaded.clone();
        assert_eq!(loaded.onset(4, "cancer", 0, 1, &ExactRatio::from(-1)), None);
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

    #[test]
    fn clone_shares_backing_storage_and_mutates_independently_on_write() {
        let mut original = table(&["scurvy"], &[vec![2, 0]], 2);
        let snapshot = original.clone();
        assert!(Arc::ptr_eq(&original.0, &snapshot.0));
        // A rejected mutation must leave the shared backing untouched.
        assert!(
            original
                .onset(0, "scurvy", 0, 0, &ExactRatio::from(1_u64))
                .is_none()
        );
        assert!(Arc::ptr_eq(&original.0, &snapshot.0));
        // A real mutation clones on write and leaves the snapshot unchanged.
        assert_eq!(
            original.onset(0, "scurvy", 0, 1, &ExactRatio::from(1_u64)),
            Some(1)
        );
        assert!(!Arc::ptr_eq(&original.0, &snapshot.0));
        assert_eq!(original.cell(0).unwrap().states().next().unwrap(), [1, 1]);
        assert_eq!(snapshot.cell(0).unwrap().states().next().unwrap(), [2, 0]);
    }

    #[test]
    fn rejected_take_put_and_transfer_preserve_shared_arc_storage() {
        let mut source = table(&["scurvy"], &[vec![2, 0]], 2);
        let source_snap = source.clone();
        assert!(source.take(99, &[None]).is_none());
        assert!(Arc::ptr_eq(&source.0, &source_snap.0));
        assert!(source.take(0, &[Some(1)]).is_none());
        assert!(Arc::ptr_eq(&source.0, &source_snap.0));
        assert!(source.take_restricted(0, "scurvy", &[1]).is_none());
        assert!(Arc::ptr_eq(&source.0, &source_snap.0));
        assert!(!source.put(0, &[99]));
        assert!(Arc::ptr_eq(&source.0, &source_snap.0));
        assert!(!source.put(99, &[0]));
        assert!(Arc::ptr_eq(&source.0, &source_snap.0));

        // Transfer into a full destination cell (u64::MAX) must reject without detaching either Arc.
        let mut dest = table(&["scurvy"], &[vec![0, 0]], 0);
        Arc::make_mut(&mut dest.0).cells[0] =
            Memberships::new(u64::MAX, vec![vec![u64::MAX, 0]]).unwrap();
        let dest_snap = dest.clone();
        assert!(source.transfer_person_to(&mut dest, 0, &[None]).is_none());
        assert!(Arc::ptr_eq(&source.0, &source_snap.0));
        assert!(Arc::ptr_eq(&dest.0, &dest_snap.0));

        // Verify non-mutating membership pre-checks reject before any cell cloning.
        assert!(!source.cell(0).unwrap().can_remove(&[Some(1)]));
        assert!(!source.cell(0).unwrap().can_remove_restricted(0, &[1]));
        assert!(!source.cell(0).unwrap().can_add(&[99]));
        assert!(!dest.cell(0).unwrap().can_add(&[0]));
        assert!(source.cell(0).unwrap().can_remove(&[Some(0)]));
        assert!(source.cell(0).unwrap().can_remove_restricted(0, &[0]));
        assert!(source.cell(0).unwrap().can_add(&[0]));
    }
}
