//! What a place knows today of the food and the grain of its homes.

use crate::contracts::{PlaceEstateLocks, Resource};
use crate::core_errors::DataError;
use crate::economy_state::PlaceState;
use crate::food_energy::FoodEnergyRules;
use crate::population::{Sex, Stage};
use crate::rules_data::missing_data;
use crate::state_records::body::{Activity, nearest};
use crate::state_records::spoilage::moved_remainder;
use ck_sim::exact_ratio::ExactRatio;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

/// Units by building, household and good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoodLots {
    pops: usize,
    /// How many goods the rules have.
    pub goods: usize,
    /// The units, in the order of [`FoodLots::at`].
    pub units: Vec<u64>,
}

impl FoodLots {
    /// Lots of this size with nothing in them.
    pub fn empty(place: &PlaceState, goods: usize) -> Self {
        let pops = place.pops.len();
        Self {
            pops,
            goods,
            units: vec![0; place.buildings.len() * pops * goods],
        }
    }

    /// Where the units of a household stand.
    #[must_use]
    pub fn at(&self, building: usize, pop: usize, good: usize) -> usize {
        (building * self.pops + pop) * self.goods + good
    }

    /// A household's units of a food in a building.
    #[must_use]
    #[inline]
    pub fn of(&self, building: usize, pop: usize, good: usize) -> u64 {
        self.units[self.at(building, pop, good)]
    }

    /// All the units of a food in a building that are divided.
    pub fn free(&self, building: usize, good: usize) -> Option<u64> {
        let mut lots = (0..self.pops).map(|pop| self.of(building, pop, good));
        lots.try_fold(0_u64, u64::checked_add)
    }

    /// Takes units that leave a building off their owner's lot.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn take(
        &mut self,
        building: usize,
        pop: usize,
        good: usize,
        units: u64,
    ) -> Result<(), DataError> {
        let at = self.at(building, pop, good);
        self.units[at] = self.units[at]
            .checked_sub(units)
            .ok_or_else(|| missing_data("market.food".into(), "food lot underflow"))?;
        Ok(())
    }

    /// How many buildings they cover.
    #[must_use]
    pub fn buildings(&self) -> usize {
        self.units
            .len()
            .checked_div(self.pops * self.goods)
            .unwrap_or(0)
    }
}

/// Food that a home lacks on some days on end, evenly: what its ordinary food does not cover, with the flour that is on its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    /// The first day whose meals lack it, counted from today as 0.
    pub from: u32,
    /// How many days lack it.
    pub days: u32,
    /// The kcal of all these days together.
    pub kcal: u128,
}

/// Where a home's grain lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GrainPlace {
    /// Its own store.
    Store,
    /// Its account in this storehouse.
    Account(usize),
    /// Its share of what this building has to spare, or of a storehouse's common stock.
    Share(usize),
}

/// Whole units of a grain that lie together, and whose they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GrainSource {
    /// The slot of the pop that they belong to.
    pub pop: usize,
    /// Where they lie.
    pub at: GrainPlace,
    /// The good's index.
    pub good: usize,
}

/// What may be used of a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsableGrain {
    /// Where it lies.
    pub source: GrainSource,
    /// Whole units that are free for any use.
    pub free: u64,
    /// Whole units that are held for the home's last resort. They may be used for nothing but its own food in time.
    pub own_food_only: u64,
    /// What the lot loses a day, in millionths. The lot that loses most is used first.
    pub loses_ppm: u32,
}

/// Grain that a delivery takes from a source, in units of the good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrainUse {
    /// Where it is taken.
    pub source: GrainSource,
    /// How much of it. Work to order divides its inputs as finely as it needs.
    pub units: ExactRatio,
}

/// Whole bags of flour that a mill can finish for a home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    /// The slot of the pop that they are for.
    pub pop: usize,
    /// The flour's index.
    pub good: usize,
    /// How many bags.
    pub bags: u64,
    /// The first day whose meals can use them, counted from today as 0.
    pub by: u32,
    /// What they are ground from.
    pub grain: Vec<GrainUse>,
}

/// What is known of the days ahead while a surplus finds its way through a place.
#[derive(Clone, Debug, Default)]
pub enum AlmsDay {
    /// Only the food that a home holds counts. So it is where no grain must be milled, and in the year before the start, whose homes have no
    /// records to look ahead with.
    #[default]
    Held,
    /// The food on its way counts from the day on which it comes: by home, the kcal that it must hold today not to miss a meal. None for a
    /// home that nobody eats in.
    Dated(Vec<Option<u128>>),
}

/// Kcal that a home lacks on some days on end, evenly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lack {
    /// The first of the days, counted from today as 0.
    pub from: u64,
    /// How many days it lasts.
    pub days: u64,
    /// What is lacking on all of them together.
    pub kcal: u128,
    /// Whether it is food to pay out before the meals. Nobody goes hungry for what is not paid.
    pub pays: bool,
}

impl Lack {
    /// What is lacking by the end of the first `days` days.
    #[must_use]
    pub fn by(&self, days: u64) -> Option<u128> {
        Some(self.kcal.checked_mul(days.into())? / u128::from(self.days))
    }

    /// The first `days` days and the rest, each without one that lacks nothing.
    #[must_use]
    pub fn split(self, days: u64) -> Option<[Option<Self>; 2]> {
        let days = days.min(self.days);
        let before = self.by(days)?;
        let part = |from, days, kcal| {
            (kcal > 0).then_some(Self {
                from,
                days,
                kcal,
                ..self
            })
        };
        Some([
            part(self.from, days, before),
            part(self.from + days, self.days - days, self.kcal - before),
        ])
    }
}

/// Whole units of a food in one place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lot {
    /// The whole units.
    pub units: u64,
    /// The kcal of a unit.
    pub value: u64,
    /// The losses that have not yet made a whole unit, in millionths of a unit, and what it loses a day, in millionths.
    pub wear: Wear,
    /// The same where less may be lost than is reckoned with: in a share of what lies together with other people's, nobody knows whose unit
    /// goes first. It is the same as `wear` where there is nothing to doubt.
    pub least: Wear,
    /// Whether the first unit that is lost of what lies together may be one of these, however few of them stay.
    pub first: bool,
    /// What an opened unit loses a day at home, in millionths.
    pub open_rate: u32,
    /// The first day whose meals can use it, counted from today as 0.
    pub from: u64,
    /// Whether it still loses once before the meals of that day.
    pub early: bool,
}

/// How a store loses food.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wear {
    /// The losses that have not yet made a whole unit, in millionths of a unit.
    pub lost: u128,
    /// What a unit loses a day, in millionths.
    pub rate: u32,
    /// Units that lie there too and are not the home's to eat. They lose with its own, and it is the home's that go.
    pub beside: u64,
}

impl Wear {
    /// The most that can be left of the losses begun when only so many of the units stay. What leaves takes its part along, rounded down each
    /// time, so that each unit may leave a millionth too much behind.
    #[must_use]
    pub fn left(self, units: u64, stay: u64) -> Option<Self> {
        let leave = units.checked_sub(stay)?;
        let lies = units.checked_add(self.beside)?;
        let gone = moved_remainder(lies, self.lost, leave)?;
        let most = (self.lost - gone).checked_add(leave.saturating_sub(1).into())?;
        let lost = if lies == leave {
            0
        } else {
            most.min(self.lost)
        };
        Some(Self { lost, ..self })
    }

    /// The least that can be left of them.
    pub(crate) fn least_left(self, units: u64, stay: u64) -> Option<Self> {
        let leave = units.checked_sub(stay)?;
        let lies = units.checked_add(self.beside)?;
        let lost = moved_remainder(lies, self.lost, lies - leave)?;
        Some(Self { lost, ..self })
    }
}

impl Lot {
    /// A lot whose losses are known.
    #[must_use]
    pub const fn sure(units: u64, value: u64, wear: Wear, open_rate: u32) -> Self {
        Self {
            units,
            value,
            wear,
            least: wear,
            first: false,
            open_rate,
            from: 0,
            early: false,
        }
    }

    /// The same lot when only so many of its units are there.
    #[must_use]
    pub fn left(&self, units: u64) -> Option<Self> {
        Some(Self {
            units,
            wear: self.wear.left(self.units, units)?,
            least: self.least.least_left(self.units, units)?,
            ..*self
        })
    }

    /// The same lot when so many of its units are for something else and lie there until then.
    pub(crate) fn without(&self, units: u64) -> Option<Self> {
        let aside = |wear: Wear| {
            Some(Wear {
                beside: wear.beside.checked_add(units)?,
                ..wear
            })
        };
        Some(Self {
            units: self.units.checked_sub(units)?,
            wear: aside(self.wear)?,
            // In a share nobody knows whose units go first, so at best the others bear their own losses.
            least: if self.least == self.wear {
                aside(self.least)?
            } else {
                self.least
            },
            ..*self
        })
    }
}

/// What a home keeps of its lots.
#[derive(Clone, Debug)]
pub struct Hold {
    /// The whole units of each lot.
    pub units: Vec<u64>,
    /// What it lacks with all of them, the earliest first.
    pub lacks: Vec<Lack>,
}

/// Days on end on which the same food comes in every day, after what comes on the first of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    /// How many days it lasts.
    pub days: u64,
    /// Net kcal that are there before the meals of the first day.
    pub first: i128,
    /// Net kcal that come in evenly over all the days.
    pub spread: i128,
}

impl Run {
    /// What has come in evenly by the end of the first `days` days.
    pub(crate) fn by(&self, days: u64) -> Option<i128> {
        let part = self.spread.checked_mul(i128::from(days))?;
        part.checked_div_euclid(i128::from(self.days))
    }

    /// The first `days` days and the rest.
    pub(crate) fn split(self, days: u64) -> Option<(Self, Self)> {
        let spread = self.by(days)?;
        let before = Self {
            days,
            first: self.first,
            spread,
        };
        let after = Self {
            days: self.days.checked_sub(days)?,
            first: 0,
            spread: self.spread.checked_sub(spread)?,
        };
        Some((before, after))
    }
}

/// The coming days of a home, in order from today.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Runs(pub Vec<Run>);

impl Runs {
    /// Leaves out what comes after the first `days` days.
    pub fn end_after(&mut self, days: u64) -> Option<()> {
        let mut left = days;
        let mut runs = Vec::with_capacity(self.0.len());
        for run in self.0.drain(..) {
            if left == 0 {
                break;
            }
            let run = if run.days > left {
                run.split(left)?.0
            } else {
                run
            };
            left -= run.days;
            runs.push(run);
        }
        self.0 = runs;
        Some(())
    }

    /// Adds food that is there before the meals of `day`. Food that comes after the last day is of no use here.
    pub fn add(&mut self, day: u64, kcal: i128) -> Option<()> {
        let mut from = 0_u64;
        for at in 0..self.0.len() {
            let run = self.0[at];
            let until = from.checked_add(run.days)?;
            if day < until {
                let run = if day == from {
                    &mut self.0[at]
                } else {
                    let (before, after) = run.split(day - from)?;
                    self.0[at] = before;
                    self.0.insert(at + 1, after);
                    &mut self.0[at + 1]
                };
                run.first = run.first.checked_add(kcal)?;
                return Some(());
            }
            from = until;
        }
        Some(())
    }

    /// What a home that burns `burn` a day lacks when it eats only what comes in, and pays out what goes out, the earliest first. What a
    /// full day leaves is carried on. Of today's meals it has already eaten `spent`.
    #[must_use]
    pub fn lacks(&self, burn: u64, spent: u64) -> Option<Vec<Lack>> {
        let mut runs = self.0.clone();
        if let Some(today) = runs.first().copied().filter(|run| run.days > 1) {
            let (today, rest) = today.split(1)?;
            runs[0] = today;
            runs.insert(1, rest);
        }
        let mut from = 0_u64;
        let mut left = 0_i128;
        let mut lacks = Vec::with_capacity(runs.len());
        let mut push = |from: u64, days: u64, kcal: i128, pays: bool| {
            if days > 0 && kcal > 0 {
                let kcal = kcal.unsigned_abs();
                lacks.push(Lack {
                    from,
                    days,
                    kcal,
                    pays,
                });
            }
        };
        for (index, run) in runs.iter().enumerate() {
            let daily = i128::from(burn.checked_sub(if index == 0 { spent } else { 0 })?);
            left = left.checked_add(run.first)?;
            push(from, 1, -left.min(0), true);
            left = left.max(0);
            // What the days need beside what comes in on them, by the end of each.
            let needs = |days: u64| {
                daily
                    .checked_mul(i128::from(days))?
                    .checked_sub(run.by(days)?)
            };
            let all = needs(run.days)?;
            if all <= left {
                left -= all;
            } else {
                let full = u64::try_from(left.checked_mul(run.days.into())? / all).ok()?;
                let first = needs(full + 1)?;
                push(from + full, 1, first - left, false);
                push(
                    from + full + 1,
                    run.days - full - 1,
                    all - first.max(left),
                    false,
                );
                left = 0;
            }
            from = from.checked_add(run.days)?;
        }
        Some(lacks)
    }
}

/// Food of one good that lies in one place, or that comes to a home at one time. Losses are in millionths of a kcal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Part {
    /// The food, in kcal.
    pub kcal: u128,
    /// The losses that the place has begun. They may take food from the first noon on.
    pub begun: u128,
    /// The most that it loses at a noon, in millionths.
    pub rate: u32,
    /// The kcal that lie with it and are not for the home.
    pub beside: u128,
    /// The first day whose meals can use it, counted from today as 0.
    pub from: u64,
    /// Whether a noon comes before the meals of that day.
    pub early: bool,
    /// Whether nothing more is laid in there. All that it loses is then no more than what the home has there.
    pub closed: bool,
}

/// All the food of one good that a home has or gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Food {
    /// The index of the good.
    pub good: usize,
    /// The kcal of a unit.
    pub unit: u64,
    /// What the good loses a day at home, in millionths.
    pub rate: u32,
    /// Its parts by the day on which they come.
    pub parts: Vec<Part>,
}

impl Food {
    /// What is there today, in kcal.
    pub fn today(&self) -> Option<u128> {
        let parts = self.parts.iter().filter(|part| part.from == 0);
        parts.map(|part| part.kcal).try_fold(0, u128::checked_add)
    }
}

/// The part of a home's food history that was flour of the same work as its deliveries. The history names no goods, so whoever plans the work
/// says how much it was. The deliveries of that month stand for it, and it is not counted again. As far as they bring less, the history
/// still counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MilledBefore {
    /// The slot of the pop.
    pub pop: usize,
    /// The calendar month, 1 to 12.
    pub month: u8,
    /// Kcal received on the first day of the month.
    pub first: u64,
    /// Kcal received on its other days.
    pub other: u64,
}

/// Deliveries that were accepted on a day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Work {
    /// The day from which the deliveries count their days, as days of the calendar.
    pub day: u64,
    /// The deliveries.
    pub deliveries: Vec<Delivery>,
    /// The flour of the food history for which they stand.
    pub milled: Vec<MilledBefore>,
}

/// The deliveries of one home, their days counted from today, and the flour of its food history for which they stand.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeWork {
    /// The deliveries.
    pub deliveries: Vec<Delivery>,
    /// The flour of the history that gives way to them.
    pub milled: Vec<MilledBefore>,
}

/// The plans and the lots of a place as they were last asked for. Each is used again only while all that it is made of is the same.
#[derive(Debug, Default)]
pub struct Seen {
    /// The plans by home, at most [`SEEN`] of each.
    pub homes: std::collections::BTreeMap<usize, Vec<Arc<HomePlan>>>,
    /// The lots, with the place and the locks that they were made of.
    pub lots: Option<(Box<PlaceState>, Arc<PlaceEstateLocks>, Arc<FoodLots>)>,
}

/// The plans of a home that are remembered: as it stands, with and without what lies in the buildings, and once goods have been drawn.
pub const SEEN: usize = 4;

/// What a place knows of its food today. It is a view of other records and is not saved: the supper is told again when a game is loaded, and
/// whoever plans the work owns its records, saves them, and has them accepted again.
#[derive(Debug, Default)]
pub struct FoodDay {
    /// The hour of the last supper.
    pub(crate) supper: Option<u64>,
    /// The deliveries that were accepted for the place.
    pub work: Option<Arc<Work>>,
    /// What estates and the workers' parts held in the place when it was last told.
    pub locks: Arc<PlaceEstateLocks>,
    /// Whether this is a view of the place without all that.
    pub apart: bool,
    seen: Mutex<Seen>,
}

// A copy of a place will soon be another place, so it remembers nothing.
impl Clone for FoodDay {
    fn clone(&self) -> Self {
        Self {
            supper: self.supper,
            work: self.work.clone(),
            locks: self.locks.clone(),
            apart: self.apart,
            seen: Mutex::default(),
        }
    }
}

// It holds nothing of its own, so two places are not told apart by it.
impl PartialEq for FoodDay {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for FoodDay {}

/// The day of an hour of the game.
#[must_use]
pub const fn day_of(hours: u64) -> u64 {
    hours / 24
}

impl FoodDay {
    /// Whether any flour is on its way.
    pub const fn has_work(&self) -> bool {
        self.work.is_some()
    }

    /// Whether today's supper is over.
    pub fn supper_is_over(&self, now: ck_sim::GameTime) -> bool {
        self.supper
            .is_some_and(|hour| day_of(hour) == day_of(now.hours()))
    }

    /// The deliveries that were accepted and are still to come, their days counted from today. Which of them find their grain as the place
    /// stands now, the plans of the homes say.
    pub fn deliveries(&self, now: ck_sim::GameTime) -> impl Iterator<Item = Delivery> + '_ {
        let passed = self
            .work
            .as_ref()
            .map(|work| day_of(now.hours()).saturating_sub(work.day));
        let rows = self.work.iter().flat_map(|work| &work.deliveries);
        rows.filter_map(move |row| {
            let by = row.by.checked_sub(u32::try_from(passed?).ok()?)?;
            Some(Delivery { by, ..row.clone() })
        })
    }

    /// What was accepted for one home.
    pub fn work_for(&self, now: ck_sim::GameTime, pop: usize) -> HomeWork {
        let Some(work) = &self.work else {
            return HomeWork::default();
        };
        let deliveries = self.deliveries(now).filter(|row| row.pop == pop);
        let milled = work.milled.iter().filter(|row| row.pop == pop);
        HomeWork {
            deliveries: deliveries.collect(),
            milled: milled.copied().collect(),
        }
    }

    /// The plans and the lots that are remembered.
    pub fn seen(&self) -> MutexGuard<'_, Seen> {
        // What is remembered is whole at every moment.
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What estates and workers held in the place when it was last told. None in a view that lacks it already.
    pub fn holds(&self) -> Option<&PlaceEstateLocks> {
        (!self.apart).then_some(&*self.locks)
    }

    /// Whether this is the day of a view that lacks what estates hold.
    pub const fn is_apart(&self) -> bool {
        self.apart
    }

    /// The units of a good that a view of the place leaves out of a building though they lie there.
    pub fn apart(&self, building: usize, good: usize) -> u64 {
        let good = u32::try_from(good).ok().filter(|_| self.apart);
        good.map_or(0, |good| {
            taken_by(|all| {
                self.locks
                    .building_available(building, Resource::Good(good), all)
            })
        })
    }

    /// Of `stock` units in a home's own store or account those that are free, and those that lie there for an estate.
    pub fn free(&self, pop: usize, at: GrainPlace, good: usize, stock: u64) -> (u64, u64) {
        let held = taken_by(|all| match at {
            GrainPlace::Store => self.locks.personal_available(pop, good, all),
            GrainPlace::Account(house) => self.locks.account_available(house, pop, good, all),
            GrainPlace::Share(_) => Some(all),
        });
        if self.apart {
            return (stock, held);
        }
        // If a hold no longer finds all that it had, nothing of it is the home's.
        let held = held.min(stock);
        (stock - held, held)
    }

    /// Tells it what estates and workers hold in its place.
    pub fn tell_locks(&mut self, locks: PlaceEstateLocks) {
        self.locks = Arc::new(locks);
    }

    /// For a view of the place without what these hold: it is not to be taken off once more, though it lies there.
    pub(crate) fn set_apart(&mut self, locks: PlaceEstateLocks) {
        self.tell_locks(locks);
        self.apart = true;
    }
}

/// What holds take of as much as there may be.
pub(crate) fn taken_by(free: impl Fn(u64) -> Option<u64>) -> u64 {
    free(u64::MAX).map_or(0, |free| u64::MAX - free)
}

/// A lot of food of the home, and what of it is already on its way to a mill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Where it lies.
    pub at: GrainSource,
    /// The whole lot.
    pub lot: Lot,
    /// What of it is claimed for a mill, in units.
    pub claimed: ExactRatio,
}

impl Source {
    /// The whole units that claims have begun.
    fn begun(&self) -> Option<u64> {
        u64::try_from(self.claimed.ceil().to_integer()).ok()
    }

    /// The lot without the units that claims have begun. They lie there and lose until the mill takes them.
    #[must_use]
    pub fn left(&self) -> Option<Lot> {
        self.lot.without(self.begun()?)
    }
}

/// All that a home's plan is made of. Two states of a place in which these are the same have the same plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// What the home burns a day, in kcal.
    pub burn: u64,
    /// What it has eaten today of its burn.
    pub spent: u64,
    /// The days to the end of the harvest month.
    pub harvest: u64,
    /// The days of the whole plan.
    pub days: u64,
    /// What comes in and goes out by day without the flour of the deliveries, if all of them come.
    pub runs: Runs,
    /// All the food that is ready to eat, by good.
    pub ready: Vec<Food>,
    /// The kcal of it in its own store and accounts, opened food included, as whoever counts them in this place finds them. Where the place
    /// still has what estates hold there, that is among them.
    pub own: u128,
    /// What last resorts have left of their bushels, by good. Only the next last resort may eat it, and it eats it first (CK-895).
    pub opened: Vec<Food>,
    /// Its unmilled grain. Nothing of it is claimed yet.
    pub sources: Vec<Source>,
    /// The deliveries that it was promised, and the flour that each would bring.
    pub work: HomeWork,
    /// The flour of the deliveries, by good.
    pub flour: Vec<Food>,
}

/// The food plan of one home from today for the twelve months to come. Only what it keeps for its last resort ends with the harvest month.
///
/// The grain in it has one balance: what is claimed for a mill, what is kept for the last resort, and what is free. Nothing in it is saved.
/// It is made once for a state of the place, and every reader of the home's food has the same one: the ordinary order, the hungry line, the
/// alms, the tools and the free grain.
#[derive(Clone, Debug)]
pub struct HomePlan {
    /// What the plan is made of.
    pub facts: Facts,
    /// Its unmilled grain by where it lies.
    pub sources: Vec<Source>,
    /// The deliveries that stand, and the flour of the history that gives way to them.
    pub work: HomeWork,
    /// Its ready food and their flour, in the order in which they are eaten.
    pub foods: Vec<Food>,
    /// What the food that comes in leaves it lacking on all the days of the plan.
    pub lacks: Vec<Lack>,
    /// The meals that its ordinary food leaves out on them.
    pub missing: Vec<Lack>,
    /// What the home keeps of that grain, worked out when it is first asked for.
    pub held: OnceLock<Hold>,
}

impl HomePlan {
    /// What the plan is made of.
    pub const fn facts(&self) -> &Facts {
        &self.facts
    }

    /// The deliveries that stand.
    pub const fn work(&self) -> &HomeWork {
        &self.work
    }
}

/// The whole units of unmilled grain that a home keeps, by where they lie. Nothing else may take them. Empty where no grain must be milled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// The place, the good and the units.
    pub rows: Vec<(GrainPlace, usize, u64)>,
    /// Those of them for its last resort that it may still give for ready food, in the same exchange alone (CK-895).
    pub for_food: Vec<(GrainPlace, usize, u64)>,
}

impl Kept {
    /// What is kept of a good in one place.
    #[must_use]
    #[inline]
    pub fn at(&self, place: GrainPlace, good: usize) -> u64 {
        let mut rows = self.rows.iter();
        rows.find(|row| (row.0, row.1) == (place, good))
            .map_or(0, |row| row.2)
    }

    /// What is kept in the buildings, by building and good.
    pub fn in_buildings(&self) -> impl Iterator<Item = (usize, usize, u64)> + '_ {
        self.rows.iter().filter_map(|&(at, good, units)| match at {
            GrainPlace::Share(building) => Some((building, good, units)),
            _ => None,
        })
    }

    /// What is kept of a good in all places, or in its own store and accounts alone.
    #[must_use]
    pub fn of(&self, good: usize, own: bool) -> u64 {
        let rows = self.rows.iter().filter(|row| row.1 == good);
        let rows = rows.filter(|row| !(own && matches!(row.0, GrainPlace::Share(_))));
        // They are no more than what the home holds.
        rows.map(|row| row.2).sum()
    }

    /// What it may still give for ready food, by where it lies and by good.
    #[must_use]
    #[inline]
    pub fn for_food(&self) -> &[(GrainPlace, usize, u64)] {
        &self.for_food
    }

    /// Lets go of units that go for ready food. None of them where the home may not give them.
    pub fn release(&mut self, at: GrainPlace, good: usize, units: u64) -> Option<()> {
        let of = |rows: &[(GrainPlace, usize, u64)]| {
            let row = rows.iter().position(|row| (row.0, row.1) == (at, good))?;
            Some((row, rows[row].2.checked_sub(units)?))
        };
        let (row, left) = of(&self.rows)?;
        let (given, still) = of(&self.for_food)?;
        self.rows[row].2 = left;
        self.for_food[given].2 = still;
        Some(())
    }
}

/// What a person burns in a day, in whole kcal (CK-538 rule 12): `(slope / 10 x kg + intercept) x basal_pm / 1000 +
/// (MET - 1) x kg x hours` on the person's weight in grams, with the job's activity kept as its whole sum over its
/// whole count of places and rounded once.
#[must_use]
pub fn daily_burn(
    rules: &FoodEnergyRules,
    stage: Stage,
    sex: Sex,
    grams: i64,
    activity: Activity,
    hours: u32,
) -> Option<i64> {
    if !rules.valid() || grams < 0 || activity.places == 0 || activity.sum < activity.places {
        return None;
    }
    let age = match stage {
        Stage::Infant => return None,
        Stage::Child => 0,
        Stage::Adult | Stage::Disabled => 1,
        Stage::Elder => 2,
    };
    let sex_index = usize::from(sex == Sex::Woman);
    let [slope, intercept] = rules.basal[age][sex_index];
    let grams = i128::from(grams);
    let places = i128::from(activity.places);
    let basal = (i128::from(slope)
        .checked_mul(grams)?
        .checked_add(i128::from(intercept) * 10_000)?)
    .checked_mul(i128::from(rules.basal_pm))?
    .checked_mul(places)?;
    let work = (i128::from(activity.sum) - places)
        .checked_mul(grams)?
        .checked_mul(i128::from(hours))?
        .checked_mul(10_000)?;
    i64::try_from(nearest(
        basal.checked_add(work)?,
        10_000_000_i128.checked_mul(places)?,
    )?)
    .ok()
}

/// The days that a home must be able to eat in full not to need alms.
pub const DAYS: u64 = 60;

/// Whether a home with this much food ready and this daily burn lacks a meal of the coming sixty days.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub(crate) fn in_need(
    alms: &AlmsDay,
    index: usize,
    food: u128,
    burn: u128,
) -> Result<bool, DataError> {
    let held = food / burn < u128::from(DAYS);
    let AlmsDay::Dated(lines) = alms else {
        return Ok(held);
    };
    let line = lines
        .get(index)
        .ok_or_else(|| missing_data("alms.food".into(), "invalid food ahead"))?;
    Ok(line.map_or(held, |line| food < line))
}
