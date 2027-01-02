//! A group of animals outside any building (CK-886).

use std::collections::BTreeMap;

use crate::herd_condition::{Condition, Conditions, Group};

/// A group outside any building.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lot {
    /// Live animals.
    pub heads: u64,
    /// Wool on them.
    pub fleece: BTreeMap<String, u64>,
    /// How they have been fed.
    pub conditions: Conditions,
}

impl Lot {
    /// So many sheep in this condition, which owe so much of a death.
    #[must_use]
    pub fn new(heads: u64, points: u32, starving: u32) -> Self {
        let mut lot = Self {
            heads,
            ..Self::default()
        };
        lot.conditions.set(
            0,
            Condition {
                points,
                starving,
                ..Condition::default()
            },
        );
        lot
    }

    /// The group as the rules of animals take it.
    pub fn group(&mut self) -> Group<'_> {
        Group {
            species: 0,
            name: "sheep",
            heads: &mut self.heads,
            fleece: &mut self.fleece,
            conditions: &mut self.conditions,
        }
    }

    /// Their condition.
    #[must_use]
    pub fn condition(&self) -> Condition {
        self.conditions.of(0)
    }
}
