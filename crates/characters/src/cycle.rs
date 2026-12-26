//! Death, conception and delivery, and the names a character shows (CK-364, characters slice 5a).
//!
//! A day's character work runs in phases around the economy's step: **before** it the certain deaths and, on the 1st, the monthly
//! mortality and the deliveries ([`CharacterStore::run_pre_economy`]); **after** it, on the 1st, the conceptions
//! ([`CharacterStore::run_conceptions`]). Every chance is evaluated exactly (parts per billion, one rounding down) and rolled on the
//! stream of its purpose, so the work is deterministic under the master seed. No floating point.
//!
//! The life log is output, not simulation state: a line that cannot be appended after a committed change does not undo the change,
//! and a pass never retries a committed change and always goes on to the next character; the first failure is returned at the end.
#![deny(clippy::float_arithmetic)]

mod delivery;
#[cfg(test)]
mod tests;

use crate::{
    ArchiveSink, Character, CharacterStore, Error, PopLocator, Populations, Sex, UNKNOWN,
    character_stream,
    events::{EventError, FirstError, LogSink, World, age_years, exact_ppb, keep, render},
    genetics::roll,
};
use ck_economy::{
    Genetics, LifeCycle,
    genetics::{ATTRIBUTES, PPB},
    lifecycle::DeathInputs,
};
use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Date, GameTime};
use num_bigint::BigInt;
use std::collections::BTreeMap;

/// The line of a death under two years of age (the owner checks the wording).
pub const DIED_IN_INFANCY: &str = "{name} died in infancy.";
/// The line of a death from two to fourteen (the owner checks the wording).
pub const DIED_YOUNG: &str = "{name} died young.";
/// The line of a death from fifteen to fifty-nine (the owner checks the wording).
pub const DIED: &str = "{name} died.";
/// The line of a death at sixty or more (the owner checks the wording).
pub const DIED_IN_OLD_AGE: &str = "{name} died in old age.";
/// The line of a mother who dies at a delivery (the owner checks the wording).
pub const DIED_IN_CHILDBIRTH: &str = "{name} died in childbirth.";
/// The cause recorded for a generated historical death by the all-cause roll.
pub const CAUSE_NATURAL: &str = "natural";
/// The cause recorded for a death at `certain_at`.
pub const CAUSE_OLD_AGE: &str = "age";
/// The cause recorded for a mother's death at a delivery.
pub const CAUSE_CHILDBIRTH: &str = "childbirth";

/// The product of a pop's three death multipliers, in ‰ each, that its characters die under: `1_000_000_000` is a product of 1.
pub const NEUTRAL_PRESSURE: u64 = 1_000_000_000;
/// The pressure of each pop at the start of the day's pass (CK-364 §2: read once, before the pass changes any head).
pub type Pressure = BTreeMap<PopLocator, u64>;

/// Per-character hourly death chances, in stable cause order.
pub type HourlyDeathOdds = BTreeMap<u64, Vec<(String, ExactRatio)>>;

fn hourly_death_cause(
    odds: &[(String, ExactRatio)],
    hit: u64,
    choice: u64,
) -> Result<Option<&str>, Error> {
    let zero = ExactRatio::ZERO;
    if odds.iter().any(|(_, chance)| chance < &zero) {
        return Err(Error::Lifecycle);
    }
    let scale = BigInt::from(1_u8) << 64;
    // The sum of the individually rounded-up thresholds is an upper bound on
    // the exact hit threshold. Most rolls miss by far, so avoid constructing a
    // large common denominator unless the draw can actually fall below it.
    let upper: BigInt = odds
        .iter()
        .map(|(_, chance)| (chance.numer() * &scale + chance.denom() - 1_u8) / chance.denom())
        .sum();
    if BigInt::from(hit) >= upper {
        return Ok(None);
    }
    let total: ExactRatio = odds.iter().map(|(_, chance)| chance).sum();
    if total == zero || BigInt::from(hit) * total.denom() >= total.numer() * &scale {
        return Ok(None);
    }
    let target = &total * ExactRatio::new(BigInt::from(choice), scale);
    let mut accumulated = zero;
    for (cause, chance) in odds {
        accumulated += chance;
        if target < accumulated {
            return Ok(Some(cause));
        }
    }
    Err(Error::Lifecycle)
}

fn named_birth_roll(
    seed: u64,
    mother: u64,
    purpose: &str,
    when: GameTime,
    chance: &ExactRatio,
) -> Result<bool, Error> {
    if chance < &ExactRatio::ZERO {
        return Err(Error::Lifecycle);
    }
    let mut stream = character_stream(seed, mother, purpose, when);
    Ok(BigInt::from(stream.draw()) * chance.denom() < chance.numer() * (BigInt::from(1_u8) << 64))
}

/// The index of a stat in a genetic attribute array.
fn stat(name: &str) -> usize {
    ATTRIBUTES.iter().position(|a| *a == name).unwrap_or(0)
}
/// The index of `lust_chastity` among the vice/virtue pairs.
const LUST_CHASTITY: usize = 2;
/// The pop's religion that keeps the Latin church's days of abstinence.
const LATIN: &str = "christianity";

/// The line of a death at an age (§2).
#[must_use]
pub fn death_line(age: u32) -> &'static str {
    match age {
        0..=1 => DIED_IN_INFANCY,
        2..=14 => DIED_YOUNG,
        15..=59 => DIED,
        _ => DIED_IN_OLD_AGE,
    }
}

/// The result of a delivery that committed: its children, and the first output failure after the commit (a life-log line that could
/// not be appended, or a happening that could not run), which does not undo it.
#[derive(Debug)]
pub struct Delivery {
    /// The children, in identifier order.
    pub children: Vec<u64>,
    /// The first failure after the commit.
    pub output: Option<EventError>,
}

/// The first of the month `months` after `day`'s month, at hour 0.
pub(crate) fn first_after(day: GameTime, months: u32) -> Result<GameTime, Error> {
    let d = day.date().map_err(|_| Error::Overflow)?;
    let index = u32::from(d.year) * 12 + u32::from(d.month) - 1 + months;
    GameTime::from_date(Date {
        year: u16::try_from(index / 12).map_err(|_| Error::Overflow)?,
        month: u8::try_from(index % 12 + 1).map_err(|_| Error::Overflow)?,
        day: 1,
        hour: 0,
    })
    .map_err(|_| Error::Overflow)
}

/// Whether the day of `a` is on or before the day of `b`.
fn on_or_before(a: GameTime, b: GameTime) -> Result<bool, Error> {
    let (a, b) = (
        a.date().map_err(|_| Error::Overflow)?,
        b.date().map_err(|_| Error::Overflow)?,
    );
    Ok((a.year, a.month, a.day) <= (b.year, b.month, b.day))
}

/// A fecundity curve at an age as the exact ratio `(numerator, denominator)` of a factor: linear between the points, the first
/// point's factor below the first age and the last point's above the last.
pub(crate) fn curve_ratio(points: &[(u32, u64)], age: u32) -> (u128, u128) {
    let ppb = u128::from(PPB);
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return (0, 1);
    };
    if age <= first.0 {
        return (u128::from(first.1), ppb);
    }
    if age >= last.0 {
        return (u128::from(last.1), ppb);
    }
    for pair in points.windows(2) {
        let ((a0, f0), (a1, f1)) = (pair[0], pair[1]);
        if age < a1 {
            let (span, along) = (i128::from(a1 - a0), i128::from(age - a0));
            let value = i128::from(f0) * span + (i128::from(f1) - i128::from(f0)) * along;
            return (
                u128::try_from(value).unwrap_or(0),
                u128::from(a1 - a0) * ppb,
            );
        }
    }
    (u128::from(last.1), ppb)
}

/// The shown name of `c`: its base name and, where its recorded pool has a patronym and its father's recorded pool has the father's
/// base name, the patronym and the father's genitive (CK-364 §5), then the `shown` text of its shown epithet if it holds one
/// (CK-365 §1). Derived, never stored, and never through a current pop or culture.
#[must_use]
pub fn shown_name(c: &Character, father: Option<&Character>, lifecycle: &LifeCycle) -> String {
    let name = derived_name(c, father, lifecycle);
    match epithet_text(c, lifecycle) {
        Some(epithet) => format!("{name} {epithet}"),
        None => name,
    }
}

/// The text shown after the name of `c` (CK-365 §1, CK-370): the `shown` text of its shown epithet, or its byname (a real figure's byname is
/// an epithet held since birth) unless a held epithet is strictly more important; `None` when it has neither. Derived, never stored.
#[must_use]
pub fn epithet_text(c: &Character, lifecycle: &LifeCycle) -> Option<String> {
    let epithet = c.shown_epithet(&lifecycle.epithets);
    let byname = (!c.life.byname.is_empty()).then_some(c.life.byname.as_str());
    match (epithet, byname) {
        (Some(epithet), Some(byname)) => Some(
            if c.life.byname_importance >= epithet.importance {
                byname
            } else {
                epithet.shown.as_str()
            }
            .to_owned(),
        ),
        (Some(epithet), None) => Some(epithet.shown.clone()),
        (None, Some(byname)) => Some(byname.to_owned()),
        (None, None) => None,
    }
}

/// The name of `c` with its patronymic, without an epithet (CK-364 §5, CK-370 §1): its base name and, where its recorded pool has a patronym and
/// its father's genitive is known, the patronym and the father's genitive. A father's **authored** genitive takes precedence over the pool's, and
/// a real figure's own authored patronymic (`mac Fergaile`) over what the pool would derive. It is the name a log line gives a character.
#[must_use]
pub fn derived_name(c: &Character, father: Option<&Character>, lifecycle: &LifeCycle) -> String {
    let word = lifecycle
        .pools
        .get(&c.life.pool)
        .and_then(|pool| pool.patronym.as_ref())
        .map(|patronym| match c.sex {
            Sex::Male => patronym.m.as_str(),
            Sex::Female => patronym.f.as_str(),
        });
    // A father's authored genitive takes precedence over the pool's (CK-370 §1); a generated father's is the pool's.
    let genitive = father.and_then(|father| {
        if father.life.genitive.is_empty() {
            lifecycle
                .pools
                .get(&father.life.pool)?
                .men
                .iter()
                .find(|(name, _)| *name == father.name)
                .map(|(_, genitive)| genitive.as_str())
        } else {
            Some(father.life.genitive.as_str())
        }
    });
    // A real figure's authored patronymic (`mac Fergaile`) is its own and takes precedence over the form derived from the pool.
    if c.life.patronymic.is_empty() {
        match (word, genitive) {
            (Some(word), Some(genitive)) => format!("{} {word} {genitive}", c.name),
            _ => c.name.clone(),
        }
    } else {
        format!("{} {}", c.name, c.life.patronymic)
    }
}

impl CharacterStore {
    /// The shown name of a live or archived character (see [`shown_name`]).
    ///
    /// # Errors
    /// An archive read failure.
    pub fn shown_name_of(
        &self,
        c: &Character,
        lifecycle: &LifeCycle,
        archive: &impl ArchiveSink,
    ) -> std::io::Result<String> {
        let father = if c.father == UNKNOWN {
            None
        } else if let Some(live) = self.get(c.father) {
            Some(live.clone())
        } else {
            archive.get(c.father)?
        };
        Ok(shown_name(c, father.as_ref(), lifecycle))
    }

    /// Commit the death of a live character with `cause` and write its line: the archive append first (a failure refuses the death
    /// with nothing changed), then the removal of its head from its pop, its line and the bereavement of its relatives.
    pub(super) fn die_of_cause<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        id: u64,
        date: GameTime,
        cause: &str,
        text: &str,
        first: &mut FirstError,
    ) -> Result<(), EventError> {
        let dead = self.live.get(&id).cloned().ok_or(Error::MissingCharacter)?;
        self.commit_death(world, &dead, date, cause)?;
        Self::line(world, id, date, &render(text, &dead.name, "", "", 0), first);
        self.bereave(world, &dead, date, first);
        Ok(())
    }

    /// Roll independent named deaths for an hour, without touching anonymous death plans.
    /// Each character has one hit roll and, on a hit, a cause weighted by the supplied chances.
    /// A 105th birthday takes precedence over both rolls.
    ///
    /// # Errors
    /// Rejects missing or negative odds before committing any deaths, and reports the first
    /// archive or output failure after processing the remaining characters.
    pub fn run_hourly_deaths<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        when: GameTime,
        odds: &HourlyDeathOdds,
    ) -> Result<(), EventError> {
        if self.live.is_empty() {
            return Ok(());
        }
        let now = when.date().map_err(|_| Error::Event)?;
        let certain_at = world.lifecycle.death.live_certain_at;
        let mut active: Vec<(u64, bool)> = Vec::new();
        for (&id, person) in &self.live {
            let birth = person.birth.date().map_err(|_| Error::Event)?;
            let certain = (u32::from(now.year), now.month, now.day, now.hour)
                >= (
                    u32::from(birth.year) + certain_at,
                    birth.month,
                    birth.day,
                    birth.hour,
                );
            let chances = odds.get(&id).ok_or(Error::Lifecycle)?;
            if chances.iter().any(|(_, chance)| chance < &ExactRatio::ZERO) {
                return Err(Error::Lifecycle.into());
            }
            if certain || !chances.is_empty() {
                active.push((id, certain));
            }
        }
        let mut first: FirstError = None;
        for (id, certain) in active {
            let Some(person) = self.live.get(&id) else {
                continue;
            };
            let birth = person.birth.date().map_err(|_| Error::Event)?;
            let age = age_years(birth, now);
            let cause = if certain {
                Some(CAUSE_OLD_AGE)
            } else {
                let mut stream = character_stream(world.seed, id, "hourly.death", when);
                let hit = stream.draw();
                if hourly_death_cause(&odds[&id], hit, 0)?.is_some() {
                    hourly_death_cause(&odds[&id], hit, stream.draw())?
                } else {
                    None
                }
            };
            if let Some(cause) = cause
                && let Err(error) =
                    self.die_of_cause(world, id, when, cause, death_line(age), &mut first)
            {
                keep(&mut first, error);
            }
        }
        first.map_or(Ok(()), Err)
    }

    pub(super) fn age_on(c: &Character, date: GameTime) -> Result<u32, Error> {
        Ok(age_years(
            c.birth.date().map_err(|_| Error::Event)?,
            date.date().map_err(|_| Error::Event)?,
        ))
    }

    /// Phase A of a day, before the economy's step (§4): the certain deaths and, on the 1st, the monthly mortality and then the
    /// deliveries. Each part runs whatever the others reported; the first failure is returned when all are done.
    ///
    /// # Errors
    /// The first failure of a part.
    pub fn run_pre_economy<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        today: GameTime,
        pressure: &Pressure,
    ) -> Result<(), EventError> {
        let mut first: FirstError = None;
        let mut parts = vec![
            self.run_named_age_crossings(world.populations, today),
            self.run_certain_deaths(world, today),
        ];
        if today.date().map_err(|_| Error::Event)?.day == 1 {
            parts.push(self.run_monthly_deaths(world, today, pressure));
            parts.push(self.run_deliveries(world, today));
        }
        for part in parts {
            if let Err(error) = part {
                keep(&mut first, error);
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// Apply the seeded rickets mark after the economy has updated today's nutrient status.
    ///
    /// # Errors
    /// Refuses a missing population, invalid date or invalid probability without changing characters.
    pub fn run_named_rickets<P: Populations>(
        &mut self,
        populations: &P,
        food: &ck_economy::food_energy::FoodEnergyRules,
        seed: u64,
        today: GameTime,
    ) -> Result<(), Error> {
        if !food.valid() {
            return Err(Error::Lifecycle);
        }
        let mut marked = Vec::new();
        for person in self.live.values() {
            if !person.is_live_form() || person.sex != Sex::Female || person.life.pelvis_mark {
                continue;
            }
            let cell = person.population_cell(today)?;
            if !matches!(
                cell.stage,
                ck_economy::population::Stage::Infant | ck_economy::population::Stage::Child
            ) {
                continue;
            }
            let status = populations
                .nutrient_status(&person.pop, 4)
                .ok_or(Error::Pop)?;
            if status < i64::from(food.rickets_threshold_pm) * 1000 {
                let chance =
                    ExactRatio::from_signed(i128::from(food.rickets_onset_pm_month), 30_000);
                if named_birth_roll(seed, person.id, "named.rickets", today, &chance)? {
                    marked.push(person.id);
                }
            }
        }
        for id in marked {
            self.live
                .get_mut(&id)
                .ok_or(Error::MissingCharacter)?
                .life
                .pelvis_mark = true;
        }
        Ok(())
    }

    /// Move named people on their stage-crossing day, once even if the pass is retried.
    ///
    /// # Errors
    /// Rejects an invalid character or population crossing.
    pub fn run_named_age_crossings<P: Populations>(
        &mut self,
        populations: &P,
        today: GameTime,
    ) -> Result<(), EventError> {
        let Some(previous) = today.hours().checked_sub(24).map(GameTime::from_hours) else {
            return Ok(());
        };
        let day = GameTime::from_hours(today.hours() / 24 * 24);
        for person in self.live.values_mut() {
            if person.life.disability.last_crossing == Some(day) {
                continue;
            }
            let from = person.population_cell(previous)?;
            let mut to = person.population_cell(today)?;
            if from.stage == to.stage {
                continue;
            }
            if from.stage == ck_economy::population::Stage::Child {
                to.childhood_mark = false;
                if from.childhood_mark {
                    to.stage = ck_economy::population::Stage::Disabled;
                }
            }
            populations.age_person(&person.pop, from, to)?;
            if from.stage == ck_economy::population::Stage::Child {
                person.life.disability.disabled |= from.childhood_mark;
                person.life.disability.childhood_mark = false;
            }
            person.life.disability.last_crossing = Some(day);
        }
        Ok(())
    }

    /// The certain deaths: a character alive on the day it reaches `certain_at` (or found past it) dies that day, cause `age`, with
    /// no roll, in identifier order.
    ///
    /// # Errors
    /// The first failure, once every character has been looked at.
    pub fn run_certain_deaths<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        today: GameTime,
    ) -> Result<(), EventError> {
        let certain = world.lifecycle.death.live_certain_at;
        let ids: Vec<u64> = self.live.keys().copied().collect();
        let mut first: FirstError = None;
        for id in ids {
            let Some(c) = self.live.get(&id) else {
                continue;
            };
            let age = match Self::age_on(c, today) {
                Ok(age) => age,
                Err(error) => {
                    keep(&mut first, error.into());
                    continue;
                }
            };
            if age >= certain
                && let Err(error) =
                    self.die_of_cause(world, id, today, CAUSE_OLD_AGE, death_line(age), &mut first)
            {
                keep(&mut first, error);
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// The generated-relative all-cause chance in ppb on `today`, under the pressure of its pop.
    ///
    /// # Errors
    /// Refuses a date outside the calendar.
    pub fn annual_death_ppb(
        c: &Character,
        genetics: &Genetics,
        lifecycle: &LifeCycle,
        pressure: &Pressure,
        today: GameTime,
    ) -> Result<u32, Error> {
        let death = &lifecycle.generation_death;
        // The shown weight against the base weight (the genetic value and a woman's offset), through the one route (CK-367 §3a).
        let weight = death.weight_multiplier(c.shown_weight(), c.base_weight(genetics));
        Ok(death.annual_ppb(&DeathInputs {
            age: Self::age_on(c, today)?,
            constitution: c.genetics.value[stat("constitution")],
            longevity: c.genetics.value[stat("longevity")],
            pressure: pressure.get(&c.pop).copied().unwrap_or(NEUTRAL_PRESSURE),
            weight,
        }))
    }

    fn live_age_annual_ppb(
        c: &Character,
        lifecycle: &LifeCycle,
        today: GameTime,
    ) -> Result<u32, Error> {
        let death = &lifecycle.death;
        let age = Self::age_on(c, today)?;
        if age < death.live_age_from {
            return Ok(0);
        }
        let factor = death
            .live_age_factor(age)
            .to_u128()
            .ok_or(Error::Overflow)?;
        let longevity = (1_000_000_000_i128
            - 50_000_i128 * (i128::from(c.genetics.value[stat("longevity")]) - 10_000))
            .max(300_000_000);
        let rate = u128::from(death.live_age_ppb)
            .checked_mul(factor)
            .and_then(|value| value.checked_mul(u128::try_from(longevity).ok()?))
            .ok_or(Error::Overflow)?
            / 1_000_000_000_000_000_000_u128;
        u32::try_from(rate.min(1_000_000_000)).map_err(|_| Error::Overflow)
    }

    /// The legacy monthly age-cause roll, retained for older isolated callers. The live game uses hourly causes.
    ///
    /// # Errors
    /// The first failure, once every character has been rolled.
    pub fn run_monthly_deaths<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        today: GameTime,
        _pressure: &Pressure,
    ) -> Result<(), EventError> {
        let ids: Vec<u64> = self.live.keys().copied().collect();
        let mut first: FirstError = None;
        for id in ids {
            let Some(c) = self.live.get(&id) else {
                continue;
            };
            // A character at or past `certain_at` belongs to the certain path, with no roll, even when its death was refused.
            if Self::age_on(c, today).is_ok_and(|age| age >= world.lifecycle.death.live_certain_at)
            {
                continue;
            }
            let rolled = Self::live_age_annual_ppb(c, world.lifecycle, today).and_then(|annual| {
                roll(
                    &mut character_stream(world.seed, id, "death", today),
                    ck_economy::lifecycle::DeathRules::monthly_ppb(annual),
                )
            });
            match rolled {
                Ok(false) => {}
                Ok(true) => {
                    let age = Self::age_on(c, today).unwrap_or(0);
                    if let Err(error) = self.die_of_cause(
                        world,
                        id,
                        today,
                        CAUSE_OLD_AGE,
                        death_line(age),
                        &mut first,
                    ) {
                        keep(&mut first, error);
                    }
                }
                Err(error) => keep(&mut first, error.into()),
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// The conceptions, on the 1st after the economy's step: each woman who is not pregnant and past her nursing deadline, with her live
    /// husbands in identifier order, the first success winning.
    ///
    /// # Errors
    /// The first failure, once every woman has been looked at.
    pub fn run_conceptions<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        today: GameTime,
    ) -> Result<(), EventError> {
        // A lover's mode for a calendar year is drawn on the game's own seed: fixed now if no pass has fixed it yet.
        self.fix_seed(world.seed);
        let women: Vec<u64> = self
            .live
            .values()
            .filter(|c| c.sex == Sex::Female)
            .map(|c| c.id)
            .collect();
        let mut first: FirstError = None;
        for id in women {
            if let Err(error) = self.conceive(world, id, today) {
                keep(&mut first, error.into());
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// The relation mode of a couple: 0 trying, 1 neutral, 2 avoidance (the index of [`ck_economy::lifecycle::MODES`]).
    fn mode<P: Populations, A: ArchiveSink, L: LogSink>(
        world: &World<'_, P, A, L>,
        woman: &Character,
        husband: &Character,
        age: u32,
    ) -> Result<usize, Error> {
        let relations = &world.lifecycle.relations;
        // Trying until the couple has the children its standing wants (live or dead, together), then neutral.
        let kind = world.populations.kind(&husband.pop).ok_or(Error::Pop)?;
        let wanted = relations.wanted_children.get(&kind).copied().unwrap_or(0);
        let together = woman
            .children
            .iter()
            .filter(|child| husband.children.contains(child))
            .count();
        let mut mode = usize::from(u32::try_from(together).unwrap_or(u32::MAX) >= wanted);
        // Avoidance when the wife is of the age or her household's necessities are low.
        let poor = world
            .populations
            .necessities_pm(&woman.pop)
            .is_some_and(|necessities| u32::from(necessities) < relations.avoid_necessities);
        if age >= relations.avoid_age || poor {
            mode = 2;
        }
        // Her lust or chastity moves it a step: chastity toward avoidance, lust toward trying.
        let lust = woman.personality.vice[LUST_CHASTITY];
        if lust >= relations.shift_at {
            mode = (mode + 1).min(2);
        } else if lust <= -relations.shift_at {
            mode = mode.saturating_sub(1);
        }
        Ok(mode)
    }

    /// The monthly chance in ppb that a couple conceives (§3): `min(1, monthly x women(age) x men(age) x (her fecundity / 10) x (his
    /// fecundity / 10) x mode factor x church abstinence)`, exact, rounded down once.
    ///
    /// # Errors
    /// Refuses a pop the rules cannot resolve and a date outside the calendar.
    pub fn conception_ppb<P: Populations, A: ArchiveSink, L: LogSink>(
        &self,
        world: &World<'_, P, A, L>,
        woman: &Character,
        husband: &Character,
        today: GameTime,
    ) -> Result<u32, Error> {
        let age_f = Self::age_on(woman, today)?;
        let mode = Self::mode(world, woman, husband, age_f)?;
        self.conception_ppb_in(world, woman, husband, today, mode)
    }

    /// [`conception_ppb`](Self::conception_ppb) for a couple whose relation mode is `mode` (0 trying, 1 neutral, 2 avoidance): a lover
    /// is not married to the woman, and his mode is the year's draw (CK-368 §10).
    ///
    /// # Errors
    /// As [`conception_ppb`](Self::conception_ppb).
    pub fn conception_ppb_in<P: Populations, A: ArchiveSink, L: LogSink>(
        &self,
        world: &World<'_, P, A, L>,
        woman: &Character,
        husband: &Character,
        today: GameTime,
        mode: usize,
    ) -> Result<u32, Error> {
        let rules = &world.lifecycle.conception;
        let (age_f, age_m) = (Self::age_on(woman, today)?, Self::age_on(husband, today)?);
        let fecundity = |c: &Character| {
            let shown = c.shown_stat(world.genetics, stat("fecundity"));
            (u128::try_from(shown.max(0)).unwrap_or(0), 10_000)
        };
        let mut ratios = vec![
            curve_ratio(&rules.women, age_f),
            curve_ratio(&rules.men, age_m),
            fecundity(woman),
            fecundity(husband),
            (
                u128::from(world.lifecycle.relations.mode_factor[mode]),
                u128::from(PPB),
            ),
        ];
        if world.populations.religion(&woman.pop).as_deref() == Some(LATIN) {
            ratios.push((u128::from(rules.church_abstinence_ppb), u128::from(PPB)));
        }
        Ok(exact_ppb(rules.monthly_ppb, &ratios))
    }

    fn conceive<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &World<'_, P, A, L>,
        id: u64,
        today: GameTime,
    ) -> Result<(), Error> {
        let woman = self.live.get(&id).ok_or(Error::MissingCharacter)?;
        if woman.life.pregnant_by.is_some() {
            return Ok(());
        }
        if let Some(until) = woman.life.nursing_until
            && !on_or_before(until, today)?
        {
            return Ok(());
        }
        let mut husbands: Vec<&Character> = woman
            .spouses
            .iter()
            .filter_map(|spouse| self.live.get(spouse))
            .filter(|spouse| spouse.sex == Sex::Male)
            .collect();
        husbands.sort_by_key(|husband| husband.id);
        // Then her live male lovers who are not also her spouse, in identifier order (CK-368 §10): each pair's mode for the calendar year
        // is one draw at 1 January, so it is the same on every monthly check and after a reload.
        let mut lovers: Vec<&Character> = woman
            .ties
            .links
            .iter()
            .filter(|(partner, link)| {
                link.strands[2].strength > 0 && !woman.spouses.contains(partner)
            })
            .filter_map(|(partner, _)| self.live.get(partner))
            .filter(|partner| partner.sex == Sex::Male)
            .collect();
        lovers.sort_by_key(|lover| lover.id);
        let mut conceived = None;
        for husband in husbands {
            let chance = self.conception_ppb(world, woman, husband, today)?;
            let hit = roll(
                &mut character_stream(world.seed, id, &format!("conception.{}", husband.id), today),
                chance,
            )?;
            if hit {
                conceived = Some(husband.id);
                break;
            }
        }
        if conceived.is_none() {
            let new_year = crate::connections::new_year(today)?;
            for lover in lovers {
                let trying = roll(
                    &mut character_stream(
                        self.yearly_seed(world.seed, new_year)?,
                        id,
                        &format!("lover_mode.{}", lover.id),
                        new_year,
                    ),
                    world.lifecycle.relations.lover_trying_ppb,
                )?;
                let chance =
                    self.conception_ppb_in(world, woman, lover, today, usize::from(!trying))?;
                let hit = roll(
                    &mut character_stream(
                        world.seed,
                        id,
                        &format!("conception.{}", lover.id),
                        today,
                    ),
                    chance,
                )?;
                if hit {
                    conceived = Some(lover.id);
                    break;
                }
            }
        }
        if let Some(father) = conceived {
            let due = first_after(today, 9)?;
            if let Some(c) = self.live.get_mut(&id) {
                c.life.pregnant_by = Some(father);
                c.life.due = Some(due);
            }
        }
        Ok(())
    }
}
