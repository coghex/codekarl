//! A monastery that owes its labourers wages, whose owners are about to die or leave.

use crate::population;

/// Buildings of production's `indebted_monastery`; its storehouse comes after them.
pub const FARM: usize = 0;

pub const MONASTERY: usize = 1;

pub const MAN: population::PersonCell = population::PersonCell {
    sex: population::Sex::Man,
    stage: population::Stage::Adult,
    childhood_mark: false,
};
