//! What every part of the economy refuses wrong data with.

use std::error::Error;
use std::fmt;

/// A fully qualified data error: its source file, entry and problem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataError {
    /// Source file or logical source name.
    pub file: String,
    /// Entry path within the file.
    pub entry: String,
    /// Description of the invalid value.
    pub problem: String,
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: {}", self.file, self.entry, self.problem)
    }
}

impl Error for DataError {}

pub(crate) fn unique_ids<'a>(
    file: &str,
    entry: &str,
    ids: impl Iterator<Item = &'a str>,
) -> Result<(), DataError> {
    let mut found = std::collections::BTreeSet::new();
    for id in ids {
        if id.is_empty() || !found.insert(id) {
            return Err(DataError {
                file: file.to_owned(),
                entry: entry.to_owned(),
                problem: format!("empty or duplicate id `{id}`"),
            });
        }
    }
    Ok(())
}
