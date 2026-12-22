//! Connections and passions (CK-368, characters slice 6): contact, the circle, the yearly strand rolls, growth and fade, the
//! happenings that make strands, passions, opinion terms, log lines, and the replays a late arrival and the start of the game need.
//!
//! No floating point. A chance is `base x contact x factors` evaluated as one exact rational (a **negative** result is 0), capped at 1,
//! converted once to parts per billion rounded down, and rolled on the stream of the rolling character with the purpose the spec names.
//! The life log is output, not simulation state: a line that cannot be appended after a committed change does not undo the change.
#![deny(clippy::float_arithmetic)]

use crate::{
    Character, Error, Office, Populations, Sex,
    events::{age_years, product_ppb},
    genetics::{self, Context},
    ties::{Orientation, PassionTarget, Ties},
};
use ck_economy::{
    events::{Connections, ORIENTATIONS, PASSION_KINDS},
    genetics::PPB,
    personality::{MANNER_PAIRS, VICE_PAIRS},
};
use ck_sim::{Date, GameTime, is_leap_year};
use std::collections::{BTreeMap, BTreeSet};

mod contact;
mod passions;
mod replay;
mod strands;
#[cfg(test)]
mod tests;

const FRIEND: usize = 0;

const RIVAL: usize = 1;

const LOVER: usize = 2;

const LOVE: usize = 3;

const RESPECT: usize = 4;

const ENVY: usize = 5;

const FEAR: usize = 6;

const HATRED: usize = 7;

/// Index of the first humour (blood) in a genetic attribute array.
const HUMOURS_AT: usize = 9;

/// One, in parts per billion, as a wide integer.
const ONE: i128 = 1_000_000_000;

/// The kinds of passion target, by [`PassionTarget::kind`].
pub const TARGET_KINDS: [&str; 4] = ["place", "religion", "house", "culture"];

fn is_bond(kind: usize) -> bool {
    kind < 3
}

fn vice(c: &Character, name: &str) -> i128 {
    VICE_PAIRS
        .iter()
        .position(|known| *known == name)
        .map_or(0, |at| i128::from(c.personality.vice[at]))
}

fn manner(c: &Character, name: &str) -> i128 {
    MANNER_PAIRS
        .iter()
        .position(|known| *known == name)
        .map_or(0, |at| i128::from(c.personality.manner[at]))
}

fn power(c: &Character) -> i128 {
    if c.office == Some(Office::Ruler) {
        2
    } else {
        0
    }
}

fn date_of(time: GameTime) -> Result<Date, Error> {
    time.date().map_err(|_| Error::Event)
}

fn year_of(time: GameTime) -> Result<u16, Error> {
    Ok(date_of(time)?.year)
}

/// The start of `month`/`day` in `year`; 29 February falls on 1 March in a common year.
fn time_of(year: u16, month: u8, day: u8) -> Result<GameTime, Error> {
    let (month, day) = if month == 2 && day == 29 && !is_leap_year(year) {
        (3, 1)
    } else {
        (month, day)
    };
    GameTime::from_date(Date {
        year,
        month,
        day,
        hour: 0,
    })
    .map_err(|_| Error::Overflow)
}

/// The start of the day of `time`: a draw's tick, so that the draw is the same at noon, when the scheduler takes it, and at midnight,
/// when a replay addresses the same date.
fn day_start(time: GameTime) -> Result<GameTime, Error> {
    let date = date_of(time)?;
    GameTime::from_date(Date { hour: 0, ..date }).map_err(|_| Error::Overflow)
}

/// The start of 1 January of the year of `time`.
pub(crate) fn new_year(time: GameTime) -> Result<GameTime, Error> {
    time_of(year_of(time)?, 1, 1)
}

/// `time` plus `years` calendar years.
fn plus_years(time: GameTime, years: u32) -> Result<GameTime, Error> {
    let date = date_of(time)?;
    let year =
        u16::try_from(u32::from(date.year).saturating_add(years)).map_err(|_| Error::Overflow)?;
    time_of(year, date.month, date.day)
}

/// The day of `c`'s birthday in `year`.
fn birthday_in(c: &Character, year: u16) -> Result<GameTime, Error> {
    let birth = date_of(c.birth)?;
    time_of(year, birth.month, birth.day)
}

fn age_at(c: &Character, when: GameTime) -> Result<u32, Error> {
    Ok(age_years(date_of(c.birth)?, date_of(when)?))
}

/// The exact product of a chance: non-negative ratios, and a sign.
#[derive(Default)]
struct Chance {
    ratios: Vec<(u128, u128)>,
    negative: bool,
    zero: bool,
}

impl Chance {
    fn push(&mut self, numerator: i128, denominator: u128) {
        match numerator {
            0 => self.zero = true,
            n if n < 0 => {
                self.negative = !self.negative;
                self.ratios.push((n.unsigned_abs(), denominator));
            }
            n => self.ratios.push((n.unsigned_abs(), denominator)),
        }
    }
    /// A table factor in parts per billion.
    fn ppb(&mut self, value: u64) {
        self.push(i128::from(value), ONE.unsigned_abs());
    }
    /// `1 + per x sum / (scale x n)` with `per` in ppb and `sum` in thousandths, held at `floor` (in ppb) when one is given.
    fn linear(&mut self, per: i64, sum: i128, n: i128, floor: Option<i128>) {
        let denominator = n * 1000 * ONE;
        let mut numerator = denominator + i128::from(per) * sum;
        if let Some(floor) = floor {
            numerator = numerator.max(floor * n * 1000);
        }
        self.push(numerator, denominator.unsigned_abs());
    }
    fn finish(self, base: u32) -> u32 {
        if self.zero || self.negative {
            return 0;
        }
        product_ppb(base, &self.ratios)
    }
}

/// The ancestors of a character that kinship reads: its parents and its grandparents.
type Lines = [BTreeSet<u64>; 2];

/// Derived ancestry used only during a pass; it never contributes to saved state or equality.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScopedLines(pub(crate) std::cell::RefCell<Option<(u64, BTreeMap<u64, Lines>)>>);

impl PartialEq for ScopedLines {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for ScopedLines {}

impl ScopedLines {
    fn select<'a>(
        scope: &'a mut Option<(u64, BTreeMap<u64, Lines>)>,
        revision: Option<u64>,
        local: &'a mut BTreeMap<u64, Lines>,
    ) -> &'a mut BTreeMap<u64, Lines> {
        match (scope.as_mut(), revision) {
            (Some((seen, cache)), Some(revision)) => {
                if *seen != revision {
                    cache.clear();
                    *seen = revision;
                }
                cache
            }
            _ => local,
        }
    }
}

/// What a pop gives a character's passions and opinion terms that a record does not hold: its religion and culture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PopTargets {
    /// The religion key of the pop.
    pub religion: Option<String>,
    /// The culture key of the pop.
    pub culture: Option<String>,
}

impl PopTargets {
    /// The religion and culture of the pop of `c`.
    #[must_use]
    pub fn of(populations: &impl Populations, c: &Character) -> Self {
        Self {
            religion: populations.religion(&c.pop),
            culture: populations.culture(&c.pop),
        }
    }
}

/// Whether the strand kind `name` is a bond (friend, rival, lover: stored on both members) and not a feeling (stored on its holder alone).
pub(crate) fn is_bond_kind(name: &str) -> bool {
    kind_index(name).is_some_and(is_bond)
}

/// Whether `name` is a strand kind of slice 6 (`friend`, `rival`, `lover`, `love`, `respect`, `envy`, `fear` or `hatred`).
pub(crate) fn is_strand_kind(name: &str) -> bool {
    kind_index(name).is_some()
}

/// The strand kind named `name`.
fn kind_index(name: &str) -> Option<usize> {
    ck_economy::events::ALL_KINDS
        .iter()
        .position(|known| *known == name)
}

/// How the clergy weights of the data apply to a drawn orientation (CK-369 §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Clergy {
    /// A character of any other pop: the weights of the data alone.
    No,
    /// A character generated in a clergy pop: gay, bisexual and asexual weighted by the data's clergy factors.
    Member,
    /// A cleric who has children: only straight and bisexual are drawn (the clergy factors apply to bisexual).
    WithChildren,
}

/// The orientation of a character created by `ctx` with the id `id`, drawn once on its stream (purpose `orientation`): the data's weights,
/// the boost for a child of a gay or bisexual parent and, for a generated cleric, the clergy factors (CK-369).
pub(crate) fn draw_orientation(
    ctx: &Context<'_>,
    id: u64,
    parents: [Option<&Character>; 2],
    clergy: Clergy,
) -> Result<Orientation, Error> {
    let orientation = &ctx.lifecycle.connections.orientation;
    let boosted = parents.iter().flatten().any(|parent| {
        matches!(
            parent.ties.orientation,
            Orientation::Gay | Orientation::Bisexual
        )
    });
    let weights: Vec<u64> = orientation
        .weights
        .iter()
        .zip(ORIENTATIONS)
        .zip(Orientation::ALL)
        .zip(orientation.clergy_ppb)
        .map(|(((weight, name), which), clergy_ppb)| {
            let factor = if boosted && (name == "gay" || name == "bisexual") {
                orientation.parent_boost_ppb
            } else {
                u64::from(PPB)
            };
            let base = u64::from(*weight).saturating_mul(factor);
            if clergy == Clergy::No {
                return base;
            }
            if clergy == Clergy::WithChildren
                && matches!(which, Orientation::Gay | Orientation::Asexual)
            {
                return 0;
            }
            // A clergy factor scales the weight; a sum of four such weights still fits 64 bits.
            let scaled = u128::from(base) * u128::from(clergy_ppb) / u128::from(PPB);
            u64::try_from(scaled.min(u128::from(u64::MAX / 8))).unwrap_or(u64::MAX / 8)
        })
        .collect();
    let total: u64 = weights.iter().sum();
    let mut pick = genetics::below(&mut genetics::site(ctx, id, "", "orientation"), total)?;
    for (weight, which) in weights.iter().zip(Orientation::ALL) {
        if pick < *weight {
            return Ok(which);
        }
        pick -= *weight;
    }
    Ok(Orientation::default())
}

/// The orientation, the dates and the empty strands of a character created by `ctx`, whose parents are `parents`.
pub(crate) fn make_ties(
    ctx: &Context<'_>,
    id: u64,
    sex: Sex,
    parents: [Option<&Character>; 2],
) -> Result<Ties, Error> {
    let _ = sex;
    let mut ties = Ties {
        location_since: ctx.tick,
        in_pop_since: ctx.tick,
        last_full: ctx.tick.date().map_or(0, |date| date.year),
        ..Ties::default()
    };
    if !ctx.lifecycle.connections.loaded {
        return Ok(ties);
    }
    ties.orientation = draw_orientation(ctx, id, parents, Clergy::No)?;
    Ok(ties)
}

/// `a`'s opinion of `b` (CK-368 §7), the complete calculation: the slice 3 personality opinion ([`crate::personality_opinion`]) plus the terms of its strands and passions (CK-368 §7), in thousandths of a point: the slice 3 opinion, plus
/// per point of strength the weight of each strand `a` holds toward `b` (bonds are stored on both, a feeling on its holder) and of each of
/// `a`'s passions whose target is `b`'s house, religion, culture or location. A pure function of the records and `b_pop`.
///
/// # Errors
/// Refuses arithmetic that does not fit.
pub fn opinion(
    personality: &ck_economy::Personality,
    connections: &Connections,
    a: &Character,
    b: &Character,
    b_pop: &PopTargets,
) -> Result<i64, Error> {
    let base = i128::from(crate::personality::personality_opinion(personality, a, b)?);
    if !connections.loaded {
        return i64::try_from(base).map_err(|_| Error::Arithmetic);
    }
    let mut total = base;
    if let Some(link) = a.ties.links.get(&b.id) {
        for (kind, name) in ck_economy::events::ALL_KINDS.iter().enumerate() {
            let weight = connections.opinion_strands.get(*name).copied().unwrap_or(0);
            total += i128::from(link.strands[kind].strength) * i128::from(weight);
        }
    }
    for passion in &a.ties.passions {
        let aimed = match (
            TARGET_KINDS.get(usize::from(passion.target.kind)),
            &passion.target.key,
        ) {
            (Some(&"place"), key) => *key == b.pop.place,
            (Some(&"religion"), key) => b_pop.religion.as_deref() == Some(key.as_str()),
            (Some(&"house"), key) => !key.is_empty() && *key == b.life.house,
            (Some(&"culture"), key) => b_pop.culture.as_deref() == Some(key.as_str()),
            _ => false,
        };
        if aimed {
            let name = PASSION_KINDS
                .get(usize::from(passion.kind))
                .copied()
                .unwrap_or("");
            let weight = connections.opinion_passions.get(name).copied().unwrap_or(0);
            total += i128::from(passion.strength) * i128::from(weight);
        }
    }
    i64::try_from(total).map_err(|_| Error::Arithmetic)
}

/// A candidate of a circle: its id, the contact in ppb and whether the pair shares a setting other than the same location.
type Candidate = (u64, u32, bool);

/// The top-up chance in ppb that makes a coarse year's roll and one more together the full tier's (CK-368 §9): for a moment of chance `p`
/// before the tier factor and tier factors `full` and `coarse`, `q = p x (full - coarse) / (1 - p x coarse)`, so that
/// `1 - (1 - p x coarse)(1 - q) = p x full`. Exact, rounded down once; 0 when the coarse roll is already certain.
#[must_use]
pub fn top_up_chance_ppb(p: u32, full: u32, coarse: u32) -> u32 {
    let (p, full, coarse) = (u128::from(p), u128::from(full), u128::from(coarse));
    let scale = u128::from(PPB);
    let denominator = (scale * scale).saturating_sub(p * coarse);
    if denominator == 0 {
        return 0;
    }
    u32::try_from((scale * p * full.saturating_sub(coarse) / denominator).min(scale)).unwrap_or(PPB)
}
