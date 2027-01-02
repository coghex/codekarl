//! The condition of animals: what a day's feed does to it, what it gives, and how it moves with the animals (CK-886).
//!
//! Condition is kept for a group: the animals of one species at one building, or in one lot. It is counted in thousandths of a
//! point, from nothing to a thousand points. Below 250 points a group also owes deaths, in parts of a head.

use std::collections::BTreeMap;

use ck_sim::{Canonical, CanonicalError, Reader, exact_ratio::ExactRatio};

use crate::{DataError, Rules, missing_data};

/// Full condition: a thousand points.
pub const FULL: u32 = 1_000_000;
/// Animals below this condition starve.
const STARVES_BELOW: u32 = 250_000;
/// The parts of one head in which deaths by starvation are owed.
const HEAD: u64 = 2_500_000;
/// What a day costs, and what a fully fed day gives for each thousandth of its feed.
const DAY_COST: i64 = 25_000;
const DAY_GAIN: i64 = 30;
/// The fat that the table counts apart from meat.
const TALLOW: &str = "tallow";

/// What a group in some condition gives, in thousandths of what it gives in full condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Give {
    /// Milk of the day.
    Milk,
    /// Births of the month.
    Births,
    /// Meat of a carcass.
    Meat,
    /// Tallow of a carcass.
    Tallow,
}

/// Milk, births, meat and tallow at 0, 250, 500, 750 and 1,000 points.
const TABLE: [[u64; 4]; 5] = [
    [0, 0, 250, 0],
    [0, 0, 500, 100],
    [500, 250, 750, 500],
    [1000, 1000, 1000, 1000],
    [1000, 1000, 1000, 1000],
];

/// The share, in thousandths, of `give` that animals in this condition keep, between the table's rows in a straight line.
#[must_use]
pub fn share_pm(points: u32, give: Give) -> u64 {
    let step = u64::from(FULL / 4);
    let points = u64::from(points.min(FULL));
    let row = usize::try_from(points / step).map_or(3, |row| row.min(3));
    let column = give as usize;
    let (low, high) = (TABLE[row][column], TABLE[row + 1][column]);
    low + (high - low) * (points - row as u64 * step) / step
}

/// The share, in thousandths, that a carcass keeps of one of its goods. Hide, skin, bone and wool do not shrink.
#[must_use]
pub fn carcass_pm(rules: &Rules, good: &str, points: u32) -> u64 {
    if good == TALLOW {
        return share_pm(points, Give::Tallow);
    }
    let food = rules
        .good_index_by_id(good)
        .is_some_and(|index| rules.goods[index].kcal > 0);
    if food {
        share_pm(points, Give::Meat)
    } else {
        1000
    }
}

/// What the carcass of one animal in this condition gives, from what a healthy one gives, in thousandths of a unit.
#[must_use]
pub fn carcass_milli(
    rules: &Rules,
    healthy: &BTreeMap<String, u64>,
    points: u32,
) -> BTreeMap<String, u64> {
    if points == FULL {
        return healthy.clone();
    }
    healthy
        .iter()
        .map(|(good, &milli)| {
            (
                good.clone(),
                share_of(milli, carcass_pm(rules, good, points)),
            )
        })
        .filter(|(_, milli)| *milli > 0)
        .collect()
}

/// What `heads` animals in this condition give of one good when each healthy one gives `units`, in whole units.
#[must_use]
pub fn carcass_units(
    rules: &Rules,
    good: &str,
    units: u64,
    heads: u64,
    points: u32,
) -> Option<u64> {
    let whole = heads.checked_mul(units)?;
    Some(share_of(whole, carcass_pm(rules, good, points)))
}

/// What these animals give when they are cut up at once, by good, in whole units: the yields of their kind in their condition, and the
/// wool that has grown on them, whatever their condition (CK-886).
///
/// # Errors
/// Returns an error for a good that the rules do not know and for an amount beyond the numbers.
pub fn carcasses(
    rules: &Rules,
    species: usize,
    animals: &HerdTransfer,
) -> Result<Vec<(usize, u64)>, DataError> {
    let overflow = || missing_data("herds.slaughter".into(), "yield overflow");
    let index = |good: &str| {
        rules
            .good_index_by_id(good)
            .ok_or_else(|| missing_data(format!("goods.{good}"), "missing good"))
    };
    let kind = rules.herd_species.get(species).ok_or_else(overflow)?;
    let mut given = Vec::new();
    for item in &kind.yields {
        let (heads, points) = (animals.heads, animals.condition());
        let units = carcass_units(rules, &item.good, item.units, heads, points);
        given.push((index(&item.good)?, units.ok_or_else(overflow)?));
    }
    let wool = (animals.fleece > 0)
        .then(|| shearing(rules, &kind.animal))
        .flatten();
    for (good, &milli) in wool.into_iter().flatten() {
        let units = u128::from(milli) * u128::from(animals.fleece) / (12_000 * 1000);
        given.push((index(good)?, u64::try_from(units).map_err(|_| overflow())?));
    }
    given.retain(|&(_, units)| units > 0);
    Ok(given)
}

/// What the shearers take from an animal with a full year's fleece.
fn shearing<'a>(rules: &'a Rules, animal: &str) -> Option<&'a BTreeMap<String, u64>> {
    let methods = rules.buildings.iter().flat_map(|kind| &kind.methods);
    let recipe = methods.flat_map(|method| &method.recipes).find(
        |recipe| matches!(&recipe.input, crate::RecipeInput::Shear(name) if name == animal),
    )?;
    Some(&recipe.outputs_milli)
}

/// What animals in this condition fetch, in thousandths of the price of healthy ones: half at nothing, and all at full condition.
#[must_use]
pub fn price_pm(points: u32) -> u16 {
    let points = points.min(FULL);
    u16::try_from(500 + points / 2000).unwrap_or(1000)
}

/// The price of one animal that fetches `pm` thousandths of `healthy`, the price of a healthy one. Where that has a price, so has this.
#[must_use]
pub fn worth_at(healthy: u128, pm: u16) -> u128 {
    if pm >= 1000 || healthy == 0 {
        return healthy;
    }
    let pm = u128::from(pm);
    // The whole thousands and the rest apart, since the product may be too large.
    (healthy / 1000 * pm + healthy % 1000 * pm / 1000).max(1)
}

/// The price of one animal in this condition, from the price of a healthy one.
#[must_use]
pub fn worth(healthy: u64, points: u32) -> u64 {
    u64::try_from(worth_at(healthy.into(), price_pm(points))).unwrap_or(healthy)
}

/// The yearly births less the deaths of animals in this condition, in millionths of a head.
#[must_use]
pub fn net_births(species: &crate::HerdSpecies, points: u32) -> i128 {
    i128::from(species.births_pm_year) * i128::from(share_pm(points, Give::Births))
        - 1000 * i128::from(species.deaths_pm_year)
}

/// What animals in this condition give of the milk of `heads` healthy ones.
pub(crate) fn milk_share(heads: &ExactRatio, points: u32) -> ExactRatio {
    match share_pm(points, Give::Milk) {
        1000 => heads.clone(),
        share => heads * ExactRatio::from_unsigned(share.into(), 1000),
    }
}

fn share_of(amount: u64, pm: u64) -> u64 {
    u64::try_from(u128::from(amount) * u128::from(pm) / 1000).expect("a share fits")
}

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
    pub(crate) common_pm: u16,
    /// What of it comes out of the stores.
    pub(crate) stored_pm: u16,
}

impl Meal {
    /// The meal of so many heads on grass of their own, on common ground and out of the stores, all in days of one head. They eat their
    /// own grass first, and what is stored last.
    #[must_use]
    pub fn of(
        heads: u64,
        own: &ExactRatio,
        common: Option<&ExactRatio>,
        stored: Option<&ExactRatio>,
    ) -> Self {
        let share = crate::grazing::fed_pm;
        let own_pm = share(heads, own);
        let grazed = common.map(|common| own + common);
        let grazed = grazed.as_ref().unwrap_or(own);
        let grazed_pm = common.map_or(own_pm, |_| share(heads, grazed));
        let fed_pm = stored.map_or(grazed_pm, |stored| share(heads, &(grazed + stored)));
        Self {
            fed_pm,
            common_pm: grazed_pm - own_pm,
            stored_pm: fed_pm - grazed_pm,
        }
    }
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

fn whole_heads(owed: u128) -> Result<(u64, u32), DataError> {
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
    pub(crate) fn begin_month(&mut self, heads: &[u64], today: u32) {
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

/// The last day on which the noon that feeds the animals has passed at the game hour `now`, whose systems have not yet run.
fn last_feeding(now: u64) -> Result<u32, DataError> {
    const AFTER_NOON: u64 = 13;
    let Some(hour) = now.checked_sub(AFTER_NOON) else {
        return Ok(0);
    };
    ck_sim::GameTime::from_hours(hour)
        .date()
        .map(day_number)
        .map_err(|_| missing_data("herds.condition".into(), "the hour is outside the calendar"))
}

/// Refuse a saved economy with animals that cannot stand as it says. With the game hour `now` all animals at home must have been fed
/// at the last noon before it, or have come since; without it no day of feeding is compared with the clock.
///
/// # Errors
/// Names the first place where they are.
pub(crate) fn validate(
    rules: &Rules,
    state: &crate::EconomyState,
    now: Option<u64>,
) -> Result<(), DataError> {
    const STAND: &str = "these animals cannot stand so";
    let last = now.map(last_feeding).transpose()?;
    let (home, away) = last.map_or((Fed::AnyDay, Fed::AnyDay), |last| {
        (Fed::Home(last), Fed::Away(last))
    });
    let refuse = |place: &str, holder: &str, problem| {
        Err(missing_data(
            format!("places.{place}.{holder}.condition"),
            problem,
        ))
    };
    let live = |goods: &[u64]| {
        let mut heads = vec![0; rules.herd_species.len()];
        for (good, &units) in goods.iter().enumerate() {
            if let Some(species) = crate::trade_data::expedition::species_of(rules, good) {
                heads[species] = units;
            }
        }
        heads
    };
    for place in &state.places {
        for building in &place.buildings {
            let conditions = &building.recipe_state.conditions;
            if !carries_fit(rules, building) {
                return refuse(
                    &place.id,
                    "buildings",
                    "the herds' counts or carries cannot be",
                );
            }
            if !building.herds.is_empty() && !conditions.valid(&building.herds, home) {
                return refuse(&place.id, "buildings", STAND);
            }
        }
        for job in &place.trade.jobs {
            if !job.conditions.valid(&job.animals, home) {
                return refuse(&place.id, "trade.jobs", STAND);
            }
        }
        for (vehicle, at_home) in place.trade.vehicles.iter().zip(place.trade.at_home()) {
            let fed = if at_home { home } else { away };
            if !vehicle.conditions.valid(&vehicle.animals, fed) {
                return refuse(&place.id, "trade.vehicles", STAND);
            }
        }
        for trip in &place.trade.expeditions {
            if !trip.conditions.valid(&live(&trip.cargo), away)
                || !trip
                    .received_conditions
                    .valid(&live(&trip.received_live), away)
            {
                return refuse(&place.id, "trade.expeditions", STAND);
            }
        }
    }
    Ok(())
}

/// Whether a building counts every species or none, and keeps only such births and deaths as the monthly step leaves.
fn carries_fit(rules: &Rules, building: &crate::BuildingState) -> bool {
    let species = rules.herd_species.len();
    let (births, deaths) = (&building.herd_birth_carries, &building.herd_death_carries);
    let counted = building.herds.iter().any(|&heads| heads > 0);
    let sized = |len: usize| len == species || (len == 0 && !counted);
    let empty = |index: usize| building.herds.get(index).is_none_or(|&heads| heads == 0);
    let fits = |carries: &[u64], whole: u64| {
        let carries = carries.iter().enumerate();
        carries
            .into_iter()
            .all(|(index, &carry)| carry < whole && (carry == 0 || !empty(index)))
    };
    sized(building.herds.len())
        && sized(births.len())
        && sized(deaths.len())
        && fits(births, crate::herd::BIRTH)
        && fits(deaths, crate::herd::DEATH)
        && (!building.herds.is_empty() || building.recipe_state.conditions.is_empty())
}

impl Canonical for Conditions {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.0.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self(Vec::decode(input)?))
    }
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
    starving: u64,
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
fn portion(starving: u64, heads: u64, leaving: u64) -> u64 {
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
    pub(crate) fn starve(self, dead: u64) -> Result<(), DataError> {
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

/// Animals that starved as they joined others on a movement count as lost at the place, and to the pop that received them if it lives
/// there. The day's own hunger and the payday's are in the production ledger instead.
///
/// # Errors
/// Returns an error when an amount is too large to count.
pub fn record_starved(
    rules: &Rules,
    place: &mut crate::PlaceState,
    pop: Option<usize>,
    species: usize,
    dead: u64,
) -> Result<(), DataError> {
    if dead == 0 {
        return Ok(());
    }
    let good = rules
        .good_index_by_id(&rules.herd_species[species].animal)
        .ok_or_else(|| missing_data("herds.starved".into(), "the animal is no good"))?;
    match pop {
        Some(pop) => crate::record_loss(rules, place, pop, good, dead),
        None => crate::record_place_loss(rules, place, good, dead),
    }
}

/// Some of `before` animals have died of another cause, and the deaths by starvation that they owed go with them.
pub(crate) fn retire(
    conditions: &mut Conditions,
    species: usize,
    before: u64,
    dead: u64,
    left: u64,
) {
    if left == 0 {
        conditions.emptied(species);
        return;
    }
    let mut condition = conditions.of(species);
    if condition.starving == 0 || dead == 0 {
        return;
    }
    let gone = portion(condition.starving.into(), before, dead);
    condition.starving -= u32::try_from(gone).expect("no more than before");
    conditions.set(species, condition);
}

/// Whether a number is one that [`day_number`] gives.
fn is_day(number: u32) -> bool {
    let (year, month, day) = (number / 10_000, number / 100 % 100, number % 100);
    let year = u16::try_from(year).unwrap_or(0);
    let month = u8::try_from(month).unwrap_or(0);
    day > 0 && ck_sim::days_in_month(year, month).is_ok_and(|days| day <= u32::from(days))
}

/// A day as one number that grows with time.
#[must_use]
pub fn day_number(date: ck_sim::Date) -> u32 {
    (u32::from(date.year) * 100 + u32::from(date.month)) * 100 + u32::from(date.day)
}

impl crate::BuildingState {
    /// The animals of a species at the building.
    ///
    /// # Errors
    /// Returns an error when the building keeps no count of the species.
    pub(crate) fn herd<'a>(
        &'a mut self,
        rules: &'a Rules,
        species: usize,
    ) -> Result<Group<'a>, DataError> {
        let heads = self
            .herds
            .get_mut(species)
            .ok_or_else(|| missing_data("herds".into(), "saved herd dimensions are missing"))?;
        Ok(Group {
            species,
            name: &rules.herd_species[species].animal,
            heads,
            fleece: &mut self.recipe_state.fleece,
            conditions: &mut self.recipe_state.conditions,
        })
    }

    /// Take animals away from the building. An emptied herd starts its births and deaths anew.
    ///
    /// # Errors
    /// Returns an error when there are not so many.
    pub fn take_heads(
        &mut self,
        rules: &Rules,
        species: usize,
        heads: u64,
    ) -> Result<HerdTransfer, DataError> {
        let taken = self.herd(rules, species)?.take(heads)?;
        self.clear_empty_herd(species);
        Ok(taken)
    }

    /// Bring animals to the building.
    ///
    /// # Errors
    /// Returns an error when a count overflows.
    pub fn put_heads(
        &mut self,
        rules: &Rules,
        species: usize,
        arriving: HerdTransfer,
    ) -> Result<u64, DataError> {
        self.herd(rules, species)?.put(arriving)
    }

    pub(crate) fn clear_empty_herd(&mut self, species: usize) {
        if self.herds.get(species) != Some(&0) {
            return;
        }
        for carries in [&mut self.herd_birth_carries, &mut self.herd_death_carries] {
            if let Some(carry) = carries.get_mut(species) {
                *carry = 0;
            }
        }
    }
}

impl crate::trade_data::Job {
    /// The animals of a species that the job holds.
    pub fn herd<'a>(&'a mut self, rules: &'a Rules, species: usize) -> Group<'a> {
        Group {
            species,
            name: &rules.herd_species[species].animal,
            heads: &mut self.animals[species],
            fleece: &mut self.fleece,
            conditions: &mut self.conditions,
        }
    }
}

#[cfg(test)]
#[path = "herd_condition_tests.rs"]
mod tests;
