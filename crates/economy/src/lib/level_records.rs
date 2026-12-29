//! The levels of a building, shared between the copies of its state until one of them is written to.

use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
};

use crate::LevelRecord;

/// A building's levels. Most copies of a place are only read, and the levels are the largest part of one: a copy shares them, and the first
/// writer of a shared list makes its own.
#[derive(Clone, Default)]
pub struct LevelRecords(Arc<Vec<LevelRecord>>);

impl Deref for LevelRecords {
    type Target = Vec<LevelRecord>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for LevelRecords {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}

impl PartialEq for LevelRecords {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl Eq for LevelRecords {}

// As the list prints, which the digest of a state's trace goes by.
impl std::fmt::Debug for LevelRecords {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl From<Vec<LevelRecord>> for LevelRecords {
    fn from(records: Vec<LevelRecord>) -> Self {
        Self(Arc::new(records))
    }
}

impl FromIterator<LevelRecord> for LevelRecords {
    fn from_iter<I: IntoIterator<Item = LevelRecord>>(records: I) -> Self {
        records.into_iter().collect::<Vec<_>>().into()
    }
}

impl<'a> IntoIterator for &'a LevelRecords {
    type Item = &'a LevelRecord;
    type IntoIter = std::slice::Iter<'a, LevelRecord>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut LevelRecords {
    type Item = &'a mut LevelRecord;
    type IntoIter = std::slice::IterMut<'a, LevelRecord>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_shares_the_levels_until_one_is_written_to() {
        let level = crate::tests::level(0, 0, None, 3);
        let first = LevelRecords::from(vec![level.clone()]);
        let mut second = first.clone();
        assert!(Arc::ptr_eq(&first.0, &second.0));
        assert_eq!(second[0], level);
        assert!(
            Arc::ptr_eq(&first.0, &second.0),
            "reading makes no copy of them"
        );
        second[0].paused = true;
        assert!(!Arc::ptr_eq(&first.0, &second.0));
        assert_eq!(first[..], [level]);
        assert_ne!(first, second);
        assert_eq!(format!("{first:?}"), format!("{:?}", &first[..]));
    }
}
