//! What a place knows today of its spare fuel, and a day whose surplus fuel is shared out.

use crate::household_state::PopState;
use ck_sim::Date;
use std::collections::BTreeMap;

/// A building's hold of one home fuel, in thousandths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spare {
    /// What the building's other purposes still claim.
    pub claimed: u64,
    /// What is left for the method.
    pub left: u64,
    /// The account of a look ahead.
    pub look: Reckoning,
}

/// What a look ahead has charged for one home fuel (CK-809 rule 6), in thousandths. Other work pays a whole unit when it opens one;
/// a method on spare fuel pays for what it burns, also of what lay open before, and nothing for the rest of a unit it opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reckoning {
    /// The opened stock that other work has already paid for.
    paid: u64,
    /// The opened stock that the method opened, not paid for yet.
    unpaid: u64,
    /// What is to be paid by use.
    pub(crate) charged: u64,
    /// What the method opened, in whole units, which is not to be paid as opened.
    pub(crate) opened: u64,
    /// What the method burnt.
    pub(crate) burnt: u64,
}

/// What one piece of work takes of a fuel in a look ahead.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Taken {
    /// The opened stock before it, in thousandths.
    pub opened: u64,
    /// What it takes, in thousandths.
    pub milli: u64,
    /// The whole units it opens.
    pub units: u64,
    /// How much of `milli` the building made in the same month, which its output leaves out already.
    pub internal: u64,
}

impl Reckoning {
    /// Reckon one take, by the method itself (`own`) or by other work. Returns what it pays by use.
    pub(crate) fn take(&mut self, taken: Taken, own: bool) -> Option<u64> {
        // Upkeep may have used opened stock in between.
        self.paid = self.paid.min(taken.opened);
        self.unpaid = self.unpaid.min(taken.opened - self.paid);
        let from_opened = taken.milli.min(taken.opened);
        let from_stock = taken.milli - from_opened;
        let rest = taken.units.checked_mul(1000)?.checked_sub(from_stock)?;
        // What lay open at the start goes first, then what the method opened, last what is paid for.
        let first = from_opened.min(taken.opened - self.paid - self.unpaid);
        let second = (from_opened - first).min(self.unpaid);
        self.unpaid -= second;
        self.paid -= from_opened - first - second;
        let pays = if own {
            self.unpaid = self.unpaid.checked_add(rest)?;
            self.opened = self.opened.checked_add(taken.units)?;
            self.burnt = self.burnt.checked_add(taken.milli)?;
            (first + second + from_stock).saturating_sub(taken.internal)
        } else {
            self.paid = self.paid.checked_add(rest)?;
            second
        };
        self.charged = self.charged.checked_add(pays)?;
        Some(pays)
    }
}

/// A building's daily tallow allowance for soap on spare fuel, in thousandths (CK-820).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpareTallow {
    /// Good index of tallow.
    pub good: u32,
    /// What other purposes at the building claimed at the first morning plan.
    pub claimed: u64,
    /// Personal + church light month reserve frozen at the first morning plan.
    pub reserve: u64,
    /// Remaining soap allowance for the day (or look ahead).
    pub left: u64,
    /// The whole units that soap opened in a look ahead. They are paid as opened, but heat nothing.
    pub opened: u64,
}

/// The home fuels and tallow allowance left by the morning's check of the homes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MorningSpare {
    /// The home fuels that are spare.
    pub fuels: SpareFuel,
    /// The tallow that is spare.
    pub tallow: Option<SpareTallow>,
}

/// What the homes' answer of the morning leaves for the looks of the same day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LookFuel {
    /// Nobody has asked, as in a look outside a day's sequence.
    #[default]
    NotAsked,
    /// A home lacked a month of heat this morning.
    Refused,
    /// What the method may still burn and boil.
    Spare(MorningSpare),
}

/// The spare home fuels of a building, by good.
pub type SpareFuel = BTreeMap<u32, Spare>;

/// Where a day's output of a building comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Cut, dug or gathered, by the season of its good.
    Raw,
    /// Made by a recipe, on any day.
    Recipe,
}

/// The day of a building's output, and the place's record of its last twelve completed months, by which the homes' need from that
/// day on is reckoned.
#[derive(Clone, Copy)]
pub struct SurplusDay<'a> {
    /// Where the lot came from.
    pub origin: Origin,
    /// The day.
    pub date: Date,
    /// The month of the record's first entry.
    pub anchor: u8,
    /// The cold of each month of the record, in degree hours.
    pub degree_hours: &'a [u64],
    /// How many days of each month the record holds.
    pub days: &'a [u8],
}

/// The rounds in which a lot is shared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounds {
    /// Every day of the time that the lot covers.
    All,
    /// This day's, which on the last day of a month closes the month too.
    Today,
    /// All but this day's.
    Later,
}

/// The homes that share a lot.
pub struct Homes<'a> {
    /// The homes.
    pub pops: &'a [PopState],
    /// What each holds, with anything already on its way to it.
    pub stocks: Vec<Vec<u64>>,
    /// Each home's share of the building that made the lot.
    pub owners: &'a [u64],
}
