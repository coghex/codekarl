//! What is saved of a herd beside its heads: its condition, its opened feed and its drying manure.

use crate::core_errors::DataError;
use crate::economy_state::PlaceState;
use crate::rules_data::{Rules, missing_data};
use crate::state_records::spoilage::{Ages, SCALE, daily_loss, moved_remainder};
use crate::trade_data::Job;
use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader};
use std::collections::BTreeMap;

/// Full condition: a thousand points.
pub const FULL: u32 = 1_000_000;

/// Animals below this condition starve.
pub(crate) const STARVES_BELOW: u32 = 250_000;

/// The parts of one head in which deaths by starvation are owed.
pub(crate) const HEAD: u64 = 2_500_000;

/// What a day costs, and what a fully fed day gives for each thousandth of its feed.
pub(crate) const DAY_COST: i64 = 25_000;

pub(crate) const DAY_GAIN: i64 = 30;

/// How a group of animals stands. A group that has no record is healthy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Condition {
    /// Thousandths of a point, up to [`FULL`].
    pub points: u32,
    /// Deaths by starvation owed but not yet a whole head, in 1/2,500,000 of a head.
    pub starving: u32,
    /// The day on which the group last fed, as year, month and day in one number. Nothing before its first day.
    pub fed_on: u32,
    /// The share of its need that it ate on that day, in thousandths.
    pub fed_pm: u16,
    /// The part of that share which it found on common ground (CK-880).
    pub common_pm: u16,
    /// The part of it which came out of the stores (CK-887).
    pub stored_pm: u16,
    /// Heads that starved since the month began.
    pub starved: u32,
    /// Whether the group has formed since the last feeding at home, so that its day of feeding may be an older one or none.
    pub new_here: bool,
}

impl Default for Condition {
    fn default() -> Self {
        Self {
            points: FULL,
            starving: 0,
            fed_on: 0,
            fed_pm: 1000,
            common_pm: 0,
            stored_pm: 0,
            starved: 0,
            new_here: false,
        }
    }
}

/// What a group eats on a day, as shares of its need in thousandths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meal {
    /// All that it eats.
    pub fed_pm: u16,
    /// What of it comes from common ground.
    pub common_pm: u16,
    /// What of it comes out of the stores.
    pub stored_pm: u16,
}

impl From<u16> for Meal {
    fn from(fed_pm: u16) -> Self {
        Self {
            fed_pm,
            common_pm: 0,
            stored_pm: 0,
        }
    }
}

impl Condition {
    /// A group's day: its feed as a share of its need moves its condition, and the weak owe deaths. Returns the heads that die.
    ///
    /// # Errors
    /// Returns an error for a share above the whole or an overflowing count.
    ///
    /// # Panics
    /// Panics if points held between nothing and full do not fit, which they always do.
    pub fn feed(&mut self, heads: u64, meal: impl Into<Meal>, on: u32) -> Result<u64, DataError> {
        let Meal {
            fed_pm,
            common_pm,
            stored_pm,
        } = meal.into();
        if fed_pm > 1000 || u32::from(common_pm) + u32::from(stored_pm) > fed_pm.into() {
            return Err(missing_data(
                "herds.feed".into(),
                "a group ate more than its need",
            ));
        }
        self.fed_on = on;
        (self.fed_pm, self.common_pm, self.stored_pm) = (fed_pm, common_pm, stored_pm);
        self.new_here = false;
        let points = i64::from(self.points) - DAY_COST + DAY_GAIN * i64::from(fed_pm);
        self.points = u32::try_from(points.clamp(0, i64::from(FULL))).expect("clamped");
        if self.points == 0 {
            return Ok(heads);
        }
        let owed = u128::from(self.starving)
            + u128::from(heads) * u128::from(STARVES_BELOW.saturating_sub(self.points));
        let (dead, left) = whole_heads(owed)?;
        self.starving = left;
        Ok(dead)
    }

    /// Whether `heads` animals can stand so anywhere when `last` was the last day with a feeding. Who is away keeps an older day.
    #[must_use]
    pub fn valid(&self, heads: u64, last: u32) -> bool {
        let fed = self.fed_on > 0;
        let elsewhere = u32::from(self.common_pm) + u32::from(self.stored_pm);
        let healthy =
            (self.points, self.starving, self.fed_pm) == (FULL, 0, 1000) && elsewhere == 0;
        self.points <= FULL
            && u64::from(self.starving) < HEAD
            && self.fed_pm <= 1000
            && elsewhere <= self.fed_pm.into()
            && (!fed || (self.fed_on <= last && is_day(self.fed_on)))
            && if heads == 0 {
                // All that an empty group keeps is the count of its dead, and the day that counted them.
                healthy && !self.new_here && fed == (self.starved > 0)
            } else {
                self.points > 0 && (fed || healthy)
            }
    }

    /// The same for animals at home, which have all been fed on that day unless their group is newer.
    #[must_use]
    pub fn valid_at_home(&self, heads: u64, last: u32) -> bool {
        self.valid(heads, last) && (heads == 0 || self.new_here || self.fed_on == last)
    }

    fn is_untouched(&self) -> bool {
        *self == Self::default()
    }
}

pub(crate) fn whole_heads(owed: u128) -> Result<(u64, u32), DataError> {
    let heads = u64::try_from(owed / u128::from(HEAD))
        .map_err(|_| missing_data("herds.starving".into(), "starved heads overflow"))?;
    let left = u32::try_from(owed % u128::from(HEAD)).expect("less than one head");
    Ok((heads, left))
}

impl Canonical for Condition {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.points.encode(out)?;
        self.starving.encode(out)?;
        self.fed_on.encode(out)?;
        self.fed_pm.encode(out)?;
        self.common_pm.encode(out)?;
        self.stored_pm.encode(out)?;
        self.starved.encode(out)?;
        self.new_here.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            points: u32::decode(input)?,
            starving: u32::decode(input)?,
            fed_on: u32::decode(input)?,
            fed_pm: u16::decode(input)?,
            common_pm: u16::decode(input)?,
            stored_pm: u16::decode(input)?,
            starved: u32::decode(input)?,
            new_here: bool::decode(input)?,
        })
    }
}

/// What is known of the last day on which a group of animals can have fed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fed {
    /// Nothing: the game hour is not given.
    AnyDay,
    /// It is at home, where all were fed on this day.
    Home(u32),
    /// It is on the road, and fed at home on some day up to this one.
    Away(u32),
}

/// The condition of the groups at one building or in one lot, by species. It is empty while nothing about them needs saying.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Conditions(Vec<Condition>);

impl std::fmt::Debug for Conditions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(&self.0).finish()
    }
}

impl Conditions {
    /// How the group of a species stands.
    #[must_use]
    #[inline]
    pub fn of(&self, species: usize) -> Condition {
        self.0.get(species).copied().unwrap_or_default()
    }

    /// The condition of a species in thousandths of a point.
    #[must_use]
    pub fn points(&self, species: usize) -> u32 {
        self.of(species).points
    }

    /// Sets how the animals of a species stand.
    pub fn set(&mut self, species: usize, condition: Condition) {
        if species >= self.0.len() {
            if condition.is_untouched() {
                return;
            }
            self.0.resize(species + 1, Condition::default());
        }
        self.0[species] = condition;
        while self.0.last().is_some_and(Condition::is_untouched) {
            self.0.pop();
        }
    }

    /// Forget all but the heads that the group has lost to hunger this month, and the day on which it last fed if there are any.
    pub fn emptied(&mut self, species: usize) {
        let Condition {
            starved, fed_on, ..
        } = self.of(species);
        let kept = Condition {
            starved,
            fed_on: if starved > 0 { fed_on } else { 0 },
            ..Condition::default()
        };
        self.set(species, kept);
    }

    /// A new month counts its own dead. A group that last fed in the month of `today` has begun it already.
    pub fn begin_month(&mut self, heads: &[u64], today: u32) {
        for species in 0..self.0.len() {
            let mut condition = self.of(species);
            if condition.is_untouched() || condition.fed_on / 100 >= today / 100 {
                continue;
            }
            condition.starved = 0;
            if heads.get(species).is_none_or(|&heads| heads == 0) {
                condition = Condition::default();
            }
            self.set(species, condition);
        }
    }

    /// Whether no group has a record.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether these can be the groups with so many `heads` that fed as `fed` says. Where the day is known, every group that has
    /// animals has a record.
    #[must_use]
    pub fn valid(&self, heads: &[u64], fed: Fed) -> bool {
        self.0.len() <= heads.len()
            && self.0.last().is_none_or(|last| !last.is_untouched())
            && heads.iter().enumerate().all(|(species, &heads)| {
                let condition = self.of(species);
                match fed {
                    Fed::AnyDay => condition.valid(heads, u32::MAX),
                    Fed::Home(last) => condition.valid_at_home(heads, last),
                    Fed::Away(last) => {
                        condition.valid(heads, last) && (heads == 0 || !condition.is_untouched())
                    }
                }
            })
    }

    /// The animals of a species begin healthy at a new start, before they have fed.
    pub fn begin(&mut self, species: usize) {
        let condition = Condition {
            new_here: true,
            ..Condition::default()
        };
        self.set(species, condition);
    }
}

impl Canonical for Conditions {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.0.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self(Vec::decode(input)?))
    }
}

/// Whether a number is one that [`day_number`] gives.
pub(crate) fn is_day(number: u32) -> bool {
    let (year, month, day) = (number / 10_000, number / 100 % 100, number % 100);
    let year = u16::try_from(year).unwrap_or(0);
    let month = u8::try_from(month).unwrap_or(0);
    day > 0 && ck_sim::days_in_month(year, month).is_ok_and(|days| day <= u32::from(days))
}

/// The parts of one bundle: a year's bundle gathered over 365 or 366 days, in thousandths of full care.
pub const BUNDLE: u64 = 365 * 366 * 1000;

/// Days between gathering and burning.
pub(crate) const DRYING_DAYS: usize = 14;

/// Manure drying at one building, in parts of a bundle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drying {
    /// What each of the last fourteen days gathered, the next to be dry first. Empty when nothing dries and nothing is left over.
    pub(crate) due: Vec<u64>,
    /// Dry parts that do not yet make a bundle.
    pub(crate) carry: u64,
}

impl Drying {
    /// Whether nothing dries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.due.is_empty() && self.carry == 0
    }

    /// One day: what was gathered fourteen days ago is dry, today's gathering starts to dry, and whole dry bundles are given out.
    ///
    /// # Errors
    /// Returns an error when the dry manure overflows.
    pub fn advance(&mut self, gathered: u64) -> Result<u64, DataError> {
        if gathered == 0 && self.is_empty() {
            return Ok(0);
        }
        self.due.resize(DRYING_DAYS, 0);
        let ready = self
            .carry
            .checked_add(self.due[0])
            .ok_or_else(|| missing_data("manure.dry".into(), "dry manure overflow"))?;
        self.due.rotate_left(1);
        self.due[DRYING_DAYS - 1] = gathered;
        self.carry = ready % BUNDLE;
        if self.carry == 0 && self.due.iter().all(|&parts| parts == 0) {
            self.due.clear();
        }
        Ok(ready / BUNDLE)
    }

    /// Whether a loaded record is one that a day can leave behind.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.is_empty()
            || (self.due.len() == DRYING_DAYS
                && self.carry < BUNDLE
                && (self.carry != 0 || self.due.iter().any(|&parts| parts != 0))
                && self
                    .due
                    .iter()
                    .try_fold(self.carry, |sum, &parts| sum.checked_add(parts))
                    .is_some())
    }
}

impl Canonical for Drying {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.due.encode(out)?;
        self.carry.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            due: Vec::<u64>::decode(input)?,
            carry: u64::decode(input)?,
        })
    }
}

/// The parts that a kilogram of feed is counted in. Any share of a day's feed that the seasons, the weather and the shipped weights can
/// ask for of a gram is whole in them, or is rounded up to the next by less than a grain of dust.
pub const TICKS_PER_KG: u128 = 8_190_000;

/// The same for a gram.
pub(crate) const TICKS_PER_G: u128 = TICKS_PER_KG / 1000;

/// The class of the goods that animals eat.
pub(crate) const CLASS: &str = "animal_feed";

/// The error of stored feed that is not valid.
#[must_use]
pub fn fail() -> DataError {
    missing_data("herds.stored_feed".into(), "invalid stored feed")
}

/// The ticks in a whole unit of a good.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
#[inline]
pub fn unit_ticks(rules: &Rules, good: usize) -> Result<u64, DataError> {
    let ticks = u128::from(rules.goods[good].weight_g) * TICKS_PER_G;
    u64::try_from(ticks).map_err(|_| fail())
}

/// The most whole units of a good that a home may have open. No load is larger, and what people bring to a new home comes nowhere near it.
pub(crate) const MOST_UNITS: u64 = crate::trade_data::expedition::MOST_UNITS;

/// Whose feed lies open in a building.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holder {
    /// What a pop has opened of its units in the joint stock of the building's owners.
    Share(u32),
    /// What a pop has opened of its account in a storehouse.
    Account(u32),
}

impl Holder {
    pub(crate) fn pop(self) -> u32 {
        match self {
            Self::Share(pop) | Self::Account(pop) => pop,
        }
    }
}

/// The opened feed in a building by whose it is.
pub type OpenHere = BTreeMap<Holder, OpenFeed>;

/// Feed in ticks with the loss that is still under one tick, as [`Ages`] count it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mass {
    /// The whole ticks.
    pub ticks: u64,
    /// The loss that is still under one tick.
    pub age: u128,
}

impl Mass {
    /// Takes a part of it away, with as much of its age.
    pub fn take(&mut self, ticks: u128) -> Option<Self> {
        let ticks = u64::try_from(ticks).ok()?;
        let age = moved_remainder(self.ticks, self.age, ticks)?;
        self.ticks = self.ticks.checked_sub(ticks)?;
        self.age = self.age.checked_sub(age)?;
        Some(Self { ticks, age })
    }
}

/// Feed that has been opened in one holding, by good. Animals may still eat it, and it is good for nothing else. A feeding leaves less than
/// one unit of each. People who move in may add theirs to what their new home has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenFeed {
    pub(crate) ticks: BTreeMap<u32, u64>,
    /// The loss that is still under one tick.
    pub(crate) ages: Ages,
}

impl OpenFeed {
    /// Whether nothing is open.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ticks.is_empty()
    }

    /// The ticks of a good that are open.
    #[must_use]
    pub fn of(&self, good: usize) -> u64 {
        let key = u32::try_from(good).ok();
        key.and_then(|key| self.ticks.get(&key))
            .copied()
            .unwrap_or(0)
    }

    /// What is open of each good, in whole grams, rounded down.
    pub fn grams(&self) -> impl Iterator<Item = (u32, u64)> + '_ {
        let grams = |ticks: u64| ticks / u64::try_from(TICKS_PER_G).unwrap_or(u64::MAX);
        self.ticks
            .iter()
            .map(move |(&good, &ticks)| (good, grams(ticks)))
    }

    /// Take feed of a good out, with as much of its age.
    pub fn take(&mut self, good: usize, ticks: u128) -> Option<Mass> {
        let key = u32::try_from(good).ok()?;
        let mut mass = Mass {
            ticks: self.of(good),
            age: self.ages.get(key),
        };
        let taken = mass.take(ticks)?;
        self.set(key, mass.ticks, mass.age);
        Some(taken)
    }

    /// Put feed of a good with what is open.
    pub fn add(&mut self, good: usize, more: Mass) -> Option<()> {
        let key = u32::try_from(good).ok()?;
        let ticks = self.of(good).checked_add(more.ticks)?;
        let age = self.ages.get(key).checked_add(more.age)?;
        self.set(key, ticks, age);
        Some(())
    }

    pub(crate) fn set(&mut self, good: u32, ticks: u64, age: u128) {
        if ticks == 0 {
            self.ticks.remove(&good);
            self.ages.set(good, 0);
        } else {
            self.ticks.insert(good, ticks);
            self.ages.set(good, age);
        }
    }

    /// Hand over the part of each good that `people` of `size` have in `theirs`, rounded down, as far as it is still here and finds `room`, in
    /// millilitres.
    pub(crate) fn give(
        &mut self,
        rules: &Rules,
        to: &mut Self,
        theirs: &mut Self,
        (people, size): (u64, u64),
        room: &mut u128,
    ) -> Result<(), DataError> {
        for (good, all) in theirs.ticks.clone() {
            let index = usize::try_from(good).map_err(|_| fail())?;
            let item = rules.goods.get(index).ok_or_else(fail)?;
            let (unit, there) = (unit_ticks(rules, index)?, to.of(index));
            let part = u128::from(all) * u128::from(people) / u128::from(size);
            let most = u128::from(unit) * u128::from(MOST_UNITS);
            let mut most = most.saturating_sub(there.into());
            let bulk = |ticks: u128| (ticks * u128::from(item.volume_ml)).div_ceil(unit.into());
            let indoors = !item.stacked_outside && item.volume_ml > 0;
            if indoors {
                let fits = (bulk(there.into()) + *room) * u128::from(unit);
                let fits = fits / u128::from(item.volume_ml);
                most = most.min(fits.saturating_sub(there.into()));
            }
            let part = part.min(self.of(index).into()).min(most);
            let part = self.take(index, part).ok_or_else(fail)?;
            if indoors {
                let more = bulk(u128::from(there) + u128::from(part.ticks)) - bulk(there.into());
                *room = room.checked_sub(more).ok_or_else(fail)?;
            }
            theirs.set(good, all - part.ticks, 0);
            to.add(index, part).ok_or_else(fail)?;
        }
        Ok(())
    }

    /// The loss of one day, by the daily loss of each good in millionths.
    ///
    /// # Errors
    /// Returns an error for a good without a valid loss or an overflow.
    pub fn spoil(
        &mut self,
        rate: impl Fn(usize) -> Result<u32, DataError>,
    ) -> Result<(), DataError> {
        for (good, ticks) in std::mem::take(&mut self.ticks) {
            let rate = rate(usize::try_from(good).map_err(|_| fail())?)?;
            let (lost, age) = daily_loss(ticks, self.ages.get(good), rate).ok_or_else(fail)?;
            self.set(good, ticks - lost, age);
        }
        Ok(())
    }

    /// The room that it takes, in whole millilitres, rounded up for each good. What stands outside takes none.
    ///
    /// # Errors
    /// Returns an error for feed that does not fit the rules.
    pub fn volume_ml(&self, rules: &Rules) -> Result<u128, DataError> {
        self.ticks.iter().try_fold(0_u128, |sum, (&good, &ticks)| {
            let item = rules.goods.get(good as usize).ok_or_else(fail)?;
            if item.stacked_outside {
                return Ok(sum);
            }
            let unit = u128::from(unit_ticks(rules, good as usize)?);
            let room = (u128::from(ticks) * u128::from(item.volume_ml)).div_ceil(unit);
            Ok(sum + room)
        })
    }

    /// Whether it is feed under these rules, with no more of a good than `most` allows for the ticks of its unit.
    pub(crate) fn valid(&self, rules: &Rules, most: impl Fn(u64) -> Option<u64>) -> bool {
        let sound = |(&key, &ticks): (&u32, &u64)| {
            let good = key as usize;
            let item = rules.goods.get(good);
            let feed = item.is_some_and(|item| item.tags.iter().any(|tag| tag == CLASS));
            let most = unit_ticks(rules, good).ok().and_then(&most);
            feed && ticks > 0
                && most.is_some_and(|most| ticks <= most)
                && self.ages.get(key) <= (u128::from(ticks) + 1) * SCALE
        };
        self.ticks.iter().all(sound) && self.ages.goods().all(|good| self.ticks.contains_key(&good))
    }

    /// Whether a home can have it open: of each good no more than `MOST_UNITS` units in all.
    pub(crate) fn valid_at_home(&self, rules: &Rules) -> bool {
        self.valid(rules, |unit| unit.checked_mul(MOST_UNITS))
    }
}

/// The whole units that were opened this noon for animals out of each owner's part of a building's joint stock, by good and owner. Whoever
/// divides what is left among the owners again on the same noon divides it with this, and then takes it off those who had it.
pub(crate) type FedUnits = BTreeMap<u32, BTreeMap<u32, u64>>;

impl Canonical for Holder {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        matches!(self, Self::Account(_)).encode(out)?;
        self.pop().encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let account = bool::decode(input)?;
        let pop = u32::decode(input)?;
        Ok(if account {
            Self::Account(pop)
        } else {
            Self::Share(pop)
        })
    }
}

impl Canonical for OpenFeed {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.ticks.encode(out)?;
        self.ages.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            ticks: BTreeMap::decode(input)?,
            ages: Ages::decode(input)?,
        })
    }
}

/// Whose animals a group are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Home {
    /// The herd of a building.
    Building(usize),
    /// Animals held for a job of this pop, by the order of the job.
    Lot {
        /// The place of the job among the jobs.
        job: usize,
        /// The pop that holds the animals.
        pop: usize,
    },
    /// The team of a vehicle of this pop, by the order of the vehicle (CK-882).
    Team {
        /// The place of the vehicle among the vehicles.
        vehicle: usize,
        /// The pop that holds the vehicle.
        pop: usize,
    },
}

impl Home {
    /// Whether these animals are fed before the others: those of a vehicle, and those held to pull one.
    #[inline]
    pub fn in_harness(self, place: &PlaceState) -> bool {
        match self {
            Self::Building(_) => false,
            Self::Lot { job, .. } => place.trade.jobs.get(job).is_some_and(Job::for_harness),
            Self::Team { .. } => true,
        }
    }

    /// The pop whose animals they are, if they are of one.
    #[inline]
    #[must_use]
    pub fn pop(self) -> Option<usize> {
        match self {
            Self::Building(_) => None,
            Self::Lot { pop, .. } | Self::Team { pop, .. } => Some(pop),
        }
    }
}

/// The animals of one species in one place to stand, which grazing has left hungry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Eater {
    /// Whose they are.
    pub home: Home,
    /// Their species, by its place among the species of the rules.
    pub species: usize,
    /// How many they are.
    pub heads: u64,
    /// What they have grazed, in days of one head.
    pub grazed: ExactRatio,
}

/// What animals in this condition fetch, in thousandths of the price of healthy ones: half at nothing, and all at full condition.
#[inline]
#[must_use]
pub fn price_pm(points: u32) -> u16 {
    let points = points.min(FULL);
    u16::try_from(500 + points / 2000).unwrap_or(1000)
}

/// The price of one animal that fetches `pm` thousandths of `healthy`, the price of a healthy one. Where that has a price, so has this.
#[inline]
#[must_use]
pub fn worth_at(healthy: u128, pm: u16) -> u128 {
    if pm >= 1000 || healthy == 0 {
        return healthy;
    }
    let pm = u128::from(pm);
    // The whole thousands and the rest apart, since the product may be too large.
    (healthy / 1000 * pm + healthy % 1000 * pm / 1000).max(1)
}

/// Heads on their way from one group to another, with their fleece and how they stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HerdTransfer {
    /// Whole animals.
    pub heads: u64,
    /// Their allocated saved fleece in the herd model's unit.
    pub fleece: u64,
    /// The sum of their condition over the heads, in thousandths of a point.
    points: u128,
    /// The deaths by starvation that they owe, in 1/2,500,000 of a head.
    pub(crate) starving: u64,
    /// The latest day on which any of them fed.
    fed_on: u32,
    fed_pm: u16,
    common_pm: u16,
    stored_pm: u16,
}

impl HerdTransfer {
    /// Animals in full condition.
    #[must_use]
    pub fn healthy(heads: u64, fleece: u64) -> Self {
        Self {
            heads,
            fleece,
            points: u128::from(heads) * u128::from(FULL),
            starving: 0,
            fed_on: 0,
            fed_pm: 1000,
            common_pm: 0,
            stored_pm: 0,
        }
    }

    /// Animals that stand so together, for tests.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn standing(heads: u64, fleece: u64, points: u32, starving: u64) -> Self {
        Self {
            points: u128::from(heads) * u128::from(points),
            starving,
            ..Self::healthy(heads, fleece)
        }
    }

    /// The condition that they have together.
    #[must_use]
    pub fn condition(&self) -> u32 {
        self.points
            .checked_div(u128::from(self.heads))
            .map_or(FULL, |points| u32::try_from(points).unwrap_or(FULL))
    }

    /// Animals from another source join these on the way. All of them are averaged once, where they arrive.
    ///
    /// # Errors
    /// Returns an error when the sums overflow.
    pub fn join(&mut self, other: Self) -> Result<(), DataError> {
        if other.heads == 0 {
            return Ok(());
        }
        let overflow = || missing_data("herds.transfer".into(), "animals on the way overflow");
        // The newest feeding stands for all, and of one day the one of those who were here first.
        if self.heads == 0 || other.fed_on > self.fed_on {
            (self.fed_on, self.fed_pm) = (other.fed_on, other.fed_pm);
            (self.common_pm, self.stored_pm) = (other.common_pm, other.stored_pm);
        }
        self.heads = self.heads.checked_add(other.heads).ok_or_else(overflow)?;
        self.fleece = self.fleece.checked_add(other.fleece).ok_or_else(overflow)?;
        self.points = self.points.checked_add(other.points).ok_or_else(overflow)?;
        self.starving = self
            .starving
            .checked_add(other.starving)
            .ok_or_else(overflow)?;
        Ok(())
    }

    /// Part `heads` of them from the rest, with their share of the fleece and of the deaths owed. Both stand alike, and what does not
    /// divide stays with the rest, so that the parts of one arrival still add up to it.
    ///
    /// # Errors
    /// Returns an error when there are not so many, or their fleece is impossible.
    pub fn split(&mut self, heads: u64) -> Result<Self, DataError> {
        let fleece = crate::herd::fleece_share(self.fleece, self.heads, heads)?;
        if heads == self.heads {
            return Ok(std::mem::take(self));
        }
        if heads == 0 {
            return Ok(Self::default());
        }
        // Whole points a head first, so that no count of heads overflows.
        let (each, rest) = (
            self.points / u128::from(self.heads),
            self.points % u128::from(self.heads),
        );
        let points = each * u128::from(heads) + rest * u128::from(heads) / u128::from(self.heads);
        let part = Self {
            heads,
            fleece,
            points,
            starving: portion(self.starving, self.heads, heads),
            ..*self
        };
        self.heads -= heads;
        self.fleece -= fleece;
        self.points -= points;
        self.starving -= part.starving;
        Ok(part)
    }
}

/// The part of the deaths owed by `heads` animals that goes with `leaving` of them, rounded down.
///
/// # Panics
/// Panics when more animals leave than there are and their part does not fit.
#[inline]
#[must_use]
pub fn portion(starving: u64, heads: u64, leaving: u64) -> u64 {
    if heads == 0 {
        return 0;
    }
    u64::try_from(u128::from(starving) * u128::from(leaving) / u128::from(heads))
        .expect("a part fits")
}

/// The animals of one species in one place to stand: at a building, or in a lot.
pub struct Group<'a> {
    /// The species in rules order.
    pub species: usize,
    /// Its name, as the fleece is saved.
    pub name: &'a str,
    /// The animals.
    pub heads: &'a mut u64,
    /// The wool that has grown on them, by species.
    pub fleece: &'a mut BTreeMap<String, u64>,
    /// How they stand, by species.
    pub conditions: &'a mut Conditions,
}

impl Group<'_> {
    /// Take `heads` of the group away. What is left keeps its condition; a group that is empty has none.
    ///
    /// # Errors
    /// Returns an error when there are not so many, or their fleece is impossible.
    ///
    /// # Panics
    /// Never: what is left of the starving is no more than before.
    pub fn take(self, heads: u64) -> Result<HerdTransfer, DataError> {
        if heads > *self.heads {
            return Err(missing_data(
                "herds.transfer".into(),
                "more animals leave than there are",
            ));
        }
        if heads == 0 {
            return Ok(HerdTransfer::default());
        }
        let mut condition = self.conditions.of(self.species);
        let mut all = HerdTransfer {
            heads: *self.heads,
            fleece: self.fleece.get(self.name).copied().unwrap_or(0),
            points: u128::from(condition.points) * u128::from(*self.heads),
            starving: condition.starving.into(),
            fed_on: condition.fed_on,
            fed_pm: condition.fed_pm,
            common_pm: condition.common_pm,
            stored_pm: condition.stored_pm,
        };
        let part = all.split(heads)?;
        *self.heads = all.heads;
        if let Some(fleece) = self.fleece.get_mut(self.name) {
            *fleece = all.fleece;
        }
        if all.heads == 0 {
            self.conditions.emptied(self.species);
        } else {
            condition.starving = u32::try_from(all.starving).expect("no more than before");
            self.conditions.set(self.species, condition);
        }
        Ok(part)
    }

    /// Animals arrive all at once: the group and they take the average condition, and deaths that together make a whole head
    /// happen now. Returns the heads that starved.
    ///
    /// # Errors
    /// Returns an error when a count overflows.
    pub fn put(self, arriving: HerdTransfer) -> Result<u64, DataError> {
        if arriving.heads == 0 {
            return if arriving.fleece == 0 {
                Ok(0)
            } else {
                Err(missing_data(
                    "herds.fleece".into(),
                    "fleece arrives without an animal",
                ))
            };
        }
        let mut condition = self.conditions.of(self.species);
        condition.new_here |= *self.heads == 0;
        let mut all = HerdTransfer {
            heads: *self.heads,
            fleece: self.fleece.get(self.name).copied().unwrap_or(0),
            points: u128::from(condition.points) * u128::from(*self.heads),
            starving: condition.starving.into(),
            fed_on: condition.fed_on,
            fed_pm: condition.fed_pm,
            common_pm: condition.common_pm,
            stored_pm: condition.stored_pm,
        };
        all.join(arriving)?;
        condition.points = all.condition();
        (condition.fed_on, condition.fed_pm) = (all.fed_on, all.fed_pm);
        (condition.common_pm, condition.stored_pm) = (all.common_pm, all.stored_pm);
        let (dead, left) = whole_heads(all.starving.into())?;
        condition.starving = left;
        *self.heads = all.heads;
        if all.fleece > 0 {
            self.fleece.insert(self.name.to_owned(), all.fleece);
        }
        self.conditions.set(self.species, condition);
        self.starve(dead)?;
        Ok(dead)
    }

    /// Lose `dead` heads to hunger. They give nothing, and their fleece is lost.
    ///
    /// # Errors
    /// Returns an error when there are not so many.
    pub fn starve(self, dead: u64) -> Result<(), DataError> {
        if dead == 0 {
            return Ok(());
        }
        let mut condition = self.conditions.of(self.species);
        let total = self.fleece.get(self.name).copied().unwrap_or(0);
        let lost = crate::herd::fleece_share(total, *self.heads, dead)?;
        *self.heads -= dead;
        if let Some(fleece) = self.fleece.get_mut(self.name) {
            *fleece -= lost;
        }
        condition.starved = u32::try_from(dead)
            .ok()
            .and_then(|dead| condition.starved.checked_add(dead))
            .ok_or_else(|| missing_data("herds.starved".into(), "starved heads overflow"))?;
        self.conditions.set(self.species, condition);
        if *self.heads == 0 {
            self.conditions.emptied(self.species);
        }
        Ok(())
    }
}
