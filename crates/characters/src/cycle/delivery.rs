//! Deliveries, individual newborn outcomes and maternal childbirth risk.

use super::{
    CAUSE_CHILDBIRTH, DIED_IN_CHILDBIRTH, Delivery, first_after, named_birth_roll, on_or_before,
};
use crate::{
    ArchiveSink, Character, CharacterStore, Context, Error, NewCharacter, PopLocator, Populations,
    Sex, character_stream,
    events::{EventError, FirstError, LogSink, Occurrence, World, keep},
    genetics::{below, roll},
};
use ck_economy::{PopGenetics, genetics::PPB};
use ck_sim::{GameTime, exact_ratio::ExactRatio};
use num_bigint::BigInt;
use std::collections::{BTreeMap, BTreeSet};

fn add_named_births<P: Populations>(
    populations: &P,
    locator: &PopLocator,
    records: &[Character],
    today: GameTime,
) -> Result<(), Error> {
    let newborns = records
        .iter()
        .map(|child| child.population_cell(today))
        .collect::<Result<Vec<_>, _>>()?;
    populations.add_birth_people(locator, &newborns)
}

/// The conditions a mother's chance of dying is multiplied by under 16 or over 40, as a fraction.
const EXTREME_AGE_RISK: (u32, u32) = (3, 2);

/// How many `child_born` happenings each parent has had in one pass of deliveries, whoever the mother.
type BirthCounts = BTreeMap<u64, usize>;

impl CharacterStore {
    /// Commit a character delivery with individual seeded outcomes and no anonymous carries.
    ///
    /// # Errors
    /// A failed preflight or population update leaves the pregnancy and all children unchanged.
    pub fn deliver_named<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        mother: u64,
        today: GameTime,
    ) -> Result<Delivery, EventError> {
        self.deliver_named_in(world, mother, today, &mut BirthCounts::new())
    }

    /// [`deliver_named`](Self::deliver_named) as one of a pass's deliveries, whose births so far are `counts`.
    #[expect(
        clippy::too_many_lines,
        reason = "The whole delivery is staged before one population commit."
    )]
    fn deliver_named_in<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        mother: u64,
        today: GameTime,
        counts: &mut BirthCounts,
    ) -> Result<Delivery, EventError> {
        let m = self
            .live
            .get(&mother)
            .cloned()
            .ok_or(Error::MissingCharacter)?;
        let father_id = m.life.pregnant_by.ok_or(Error::Lifecycle)?;
        let father = match self.live.get(&father_id) {
            Some(live) => live.clone(),
            None => world
                .archive
                .get(father_id)
                .map_err(|_| Error::Archive)?
                .ok_or(Error::MissingCharacter)?,
        };
        let multiplier = if m.grade("twin_bearer") > 0 {
            world.lifecycle.conception.twin_bearer_milli
        } else {
            1000
        };
        let triplets = ExactRatio::from_signed(i128::from(multiplier), 6_400_000);
        let twins = ExactRatio::from_signed(i128::from(multiplier), 80_000);
        let mut multiplicity =
            character_stream(world.seed, mother, "named.delivery.multiplicity", today);
        let draw = ExactRatio::new(BigInt::from(multiplicity.draw()), BigInt::from(1_u8) << 64);
        let count = if draw < triplets {
            3_u64
        } else if draw < triplets + twins {
            2
        } else {
            1
        };
        let base = m.base_weight(world.genetics);
        if base <= 0 {
            return Err(Error::Lifecycle.into());
        }
        let weight = ExactRatio::new(BigInt::from(m.shown_weight()) * 1000, base.into());
        let hunger = ck_economy::births::stillbirth_hunger(&weight).ok_or(Error::Lifecycle)?;
        let defect_chance = (ExactRatio::from(2) + &hunger * BigInt::from(2)) / BigInt::from(1000);
        let mut still_chance = &hunger * ExactRatio::from_signed(i128::from(40 * count), 1000);
        let age = Self::age_on(&m, today)?;
        let mut mother_chance = ExactRatio::from_signed(i128::from(12 * count), 1000);
        if !(16..=40).contains(&age) {
            mother_chance *= ExactRatio::from_signed(3, 2);
        }
        let mother_cell = m.population_cell(today)?;
        let _ = mother_cell;
        let mut status = ck_economy::food_energy::NutrientStatus::default();
        for index in 0..5 {
            if let Some(value) = world.populations.nutrient_status(&m.pop, index) {
                status.units[index] = u32::try_from(value).map_err(|_| Error::Overflow)?;
            }
        }
        let food = world.populations.food_energy_rules();
        // A mother at 125% of her rolled weight is obese: her death at the delivery is the more likely (CK-459 §3.2).
        let body = world.populations.body_rules();
        let shown_millionths =
            i64::try_from(i128::from(m.shown_weight()) * 1_000_000 / i128::from(base))
                .map_err(|_| Error::Overflow)?;
        let obesity_pm = if ck_economy::body::is_obese(&body, shown_millionths) {
            body.obese_delivery_pm
        } else {
            1000
        };
        let (maternal_factor, stillbirth_factor, iodine_chance) =
            ck_economy::food_energy::delivery_effects(
                &food,
                &status,
                m.life.pelvis_mark,
                obesity_pm,
            )
            .ok_or(Error::Lifecycle)?;
        let as_fraction = |value: i64| ExactRatio::from_signed(i128::from(value), 1_000_000);
        mother_chance *= as_fraction(maternal_factor);
        still_chance *= as_fraction(stillbirth_factor);
        let iodine_chance = as_fraction(iodine_chance);
        let mother_dies = named_birth_roll(
            world.seed,
            mother,
            "named.delivery.mother",
            today,
            &mother_chance,
        )?;
        let pop_genetics = world.populations.genetics(&m.pop).unwrap_or_default();
        let ctx = Context {
            rules: world.genetics,
            personality: world.personality,
            events: world.rules,
            lifecycle: world.lifecycle,
            seed: world.seed,
            tick: today,
        };
        let mut records = Vec::new();
        let mut stillborn = Vec::new();
        let mut next = self.next_id;
        let mut chosen = BTreeSet::new();
        let archive: &A = &*world.archive;
        for baby in 0..count {
            let id = next;
            next = id.checked_add(1).ok_or(Error::Overflow)?;
            let mut sex_stream = character_stream(
                world.seed,
                mother,
                &format!("named.delivery.sex.{baby}"),
                today,
            );
            let sex = if below(&mut sex_stream, 1000)? < 512 {
                Sex::Male
            } else {
                Sex::Female
            };
            let plan = crate::names::plan(
                &ctx,
                self,
                archive,
                id,
                sex,
                today,
                [Some(&father), Some(&m)],
                &chosen,
            )?;
            let mut record = crate::child_record(
                &ctx,
                NewCharacter {
                    name: plan.namesake.unwrap_or_default(),
                    sex,
                    birth: today,
                    pop: m.pop.clone(),
                    house: String::new(),
                },
                id,
                [Some(&father), Some(&m)],
                &pop_genetics,
                world.populations,
                &plan.excluded,
            )?;
            let defect = named_birth_roll(
                world.seed,
                mother,
                &format!("named.delivery.defect.{baby}"),
                today,
                &defect_chance,
            )?;
            let iodine_defect = named_birth_roll(
                world.seed,
                mother,
                &format!("named.delivery.iodine.{baby}"),
                today,
                &iodine_chance,
            )?;
            let affected = record
                .genetics
                .mendelian
                .get("phenylketonuria")
                .is_some_and(|pku| pku.shows);
            record.life.disability.childhood_mark = defect || iodine_defect || affected;
            let dead = named_birth_roll(
                world.seed,
                mother,
                &format!("named.delivery.stillbirth.{baby}"),
                today,
                &still_chance,
            )?;
            if dead {
                stillborn.push(match sex {
                    Sex::Male => ck_economy::population::Sex::Man,
                    Sex::Female => ck_economy::population::Sex::Woman,
                });
            } else {
                chosen.insert(record.name.clone());
                records.push(record);
            }
        }
        let newborns = records
            .iter()
            .map(|child| child.population_cell(today))
            .collect::<Result<Vec<_>, _>>()?;
        let nursing = first_after(today, world.lifecycle.conception.nursing_months)?;
        world
            .populations
            .add_named_delivery(&m.pop, &newborns, &stillborn)?;
        let children: Vec<u64> = records.iter().map(|child| child.id).collect();
        for child in records {
            self.put(child);
        }
        self.next_id = next;
        for parent in [father_id, mother] {
            if let Some(c) = self.live.get_mut(&parent) {
                c.children.extend(children.iter().copied());
            }
        }
        if let Some(c) = self.live.get_mut(&mother) {
            c.life.pregnant_by = None;
            c.life.due = None;
            c.life.nursing_until = Some(nursing);
        }
        let mut first: FirstError = None;
        let parents = [mother, father_id];
        self.emit_births(world, parents, &children, today, counts, &mut first);
        if mother_dies
            && self.live.contains_key(&mother)
            && let Err(error) = self.die_of_cause(
                world,
                mother,
                today,
                CAUSE_CHILDBIRTH,
                DIED_IN_CHILDBIRTH,
                &mut first,
            )
        {
            keep(&mut first, error);
        }
        Ok(Delivery {
            children,
            output: first,
        })
    }

    /// Emit `child_born` to both parents for each child of one delivery, in order. A parent's births of one tick, by this mother or
    /// another, are each an occurrence of their own, numbered in `counts`: its rolls for one would otherwise repeat those for the first.
    fn emit_births<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        parents: [u64; 2],
        children: &[u64],
        today: GameTime,
        counts: &mut BirthCounts,
        first: &mut FirstError,
    ) {
        for _ in children {
            for parent in parents {
                let count = counts.entry(parent).or_default();
                let occurrence = Occurrence::Nth(*count);
                *count += 1;
                self.emit_nth(world, &[parent], "child_born", today, occurrence, first);
            }
        }
    }

    /// Run due character deliveries in identifier order during an hour.
    ///
    /// # Errors
    /// Returns the first failure after attempting all due mothers.
    pub fn run_named_deliveries<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        today: GameTime,
    ) -> Result<(), EventError> {
        let mut due = Vec::new();
        for c in self.live.values() {
            if c.life.pregnant_by.is_some()
                && let Some(day) = c.life.due
                && on_or_before(day, today)?
            {
                due.push(c.id);
            }
        }
        let mut first: FirstError = None;
        let mut counts = BirthCounts::new();
        for id in due {
            if !self.live.contains_key(&id) {
                continue;
            }
            match self.deliver_named_in(world, id, today, &mut counts) {
                Ok(delivery) => {
                    if let Some(error) = delivery.output {
                        keep(&mut first, error);
                    }
                }
                Err(error) => keep(&mut first, error),
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// The deliveries due on `today` (the 1st), for each pregnant woman whose due 1st has come, in identifier order. A delivery that is
    /// refused leaves the pregnancy as it was, to be tried again on the next 1st.
    ///
    /// # Errors
    /// The first failure, refused or after a commit, once every woman has been looked at.
    pub fn run_deliveries<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        today: GameTime,
    ) -> Result<(), EventError> {
        let mut due = Vec::new();
        for c in self.live.values() {
            if c.life.pregnant_by.is_some()
                && let Some(day) = c.life.due
                && on_or_before(day, today)?
            {
                due.push(c.id);
            }
        }
        let mut first: FirstError = None;
        let mut counts = BirthCounts::new();
        for id in due {
            if !self.live.contains_key(&id) {
                continue;
            }
            match self.deliver_in(world, id, today, &mut counts) {
                Ok(delivery) => {
                    if let Some(error) = delivery.output {
                        keep(&mut first, error);
                    }
                }
                Err(error) => keep(&mut first, error),
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// Deliver the child (or twins, or triplets) a pregnant woman carries (§3, §6): one roll `u` on purpose `delivery` gives triplets
    /// when `u < t`, twins when `u < t + w` and one child otherwise, with `t = triplets x b` and `w = twins x b` (`b = twin_bearer`
    /// when the mother shows it, else 1) and `t + w` capped at 1. Each child is made into the mother's **current** pop with the
    /// recorded father (live or archived).
    ///
    /// **One staged transition.** Every child's record, name, genetics, personality and parent links, the heads added, the pending
    /// counts, the cleared pregnancy and the nursing deadline are decided first and committed together, or nothing is: an error
    /// before the commit (a refused child, a father who cannot be read, a pop without room) leaves no id consumed, no link, no head,
    /// no counter and no line, and the pregnancy as it was. Only after the commit do the `child_born` happenings run (for the
    /// mother, then the father, children in identifier order); then the childbirth risk is rolled **once** (x1.5 under 16 or over 40)
    /// and a mother who dies, dies after the delivery.
    ///
    /// # Errors
    /// A refusal, with nothing changed. A failure after the commit is in [`Delivery::output`].
    pub fn deliver<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        mother: u64,
        today: GameTime,
    ) -> Result<Delivery, EventError> {
        self.deliver_in(world, mother, today, &mut BirthCounts::new())
    }

    /// [`deliver`](Self::deliver) as one of a pass's deliveries, whose births so far are `counts`.
    fn deliver_in<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        mother: u64,
        today: GameTime,
        counts: &mut BirthCounts,
    ) -> Result<Delivery, EventError> {
        let m = self
            .live
            .get(&mother)
            .cloned()
            .ok_or(Error::MissingCharacter)?;
        let father_id = m.life.pregnant_by.ok_or(Error::Lifecycle)?;
        let father = match self.live.get(&father_id) {
            Some(live) => live.clone(),
            None => world
                .archive
                .get(father_id)
                .map_err(|_| Error::Archive)?
                .ok_or(Error::MissingCharacter)?,
        };
        let count = Self::child_count(world, &m, today)?;
        // Room for the heads the delivery adds: the pop's heads after them still cover its live characters.
        let heads = world
            .populations
            .heads(&m.pop)
            .ok_or(Error::MissingPop)?
            .checked_add(count)
            .ok_or(Error::Overflow)?;
        let held = u64::try_from(self.pop_count(&m.pop)).map_err(|_| Error::Overflow)?;
        if held.checked_add(count).is_none_or(|needed| needed > heads) {
            return Err(Error::PopFull.into());
        }
        let pop_genetics: PopGenetics = world.populations.genetics(&m.pop).unwrap_or_default();
        let ctx = Context {
            rules: world.genetics,
            personality: world.personality,
            events: world.rules,
            lifecycle: world.lifecycle,
            seed: world.seed,
            tick: today,
        };
        let mut records = Vec::new();
        let mut next = self.next_id;
        // The base names chosen for the children so far: a later child of the delivery avoids them (CK-365 §2).
        let mut chosen: BTreeSet<String> = BTreeSet::new();
        let archive: &A = &*world.archive;
        for _ in 0..count {
            let id = next;
            next = id.checked_add(1).ok_or(Error::Overflow)?;
            let sex = if below(&mut character_stream(world.seed, id, "sex", today), 2)? == 0 {
                Sex::Male
            } else {
                Sex::Female
            };
            let plan = crate::names::plan(
                &ctx,
                self,
                archive,
                id,
                sex,
                today,
                [Some(&father), Some(&m)],
                &chosen,
            )?;
            let record = crate::child_record(
                &ctx,
                NewCharacter {
                    name: plan.namesake.unwrap_or_default(),
                    sex,
                    birth: today,
                    pop: m.pop.clone(),
                    house: String::new(),
                },
                id,
                [Some(&father), Some(&m)],
                &pop_genetics,
                world.populations,
                &plan.excluded,
            )?;
            chosen.insert(record.name.clone());
            records.push(record);
        }
        let nursing = first_after(today, world.lifecycle.conception.nursing_months)?;
        // Everything is decided: the heads are the one step that can still refuse, and nothing has changed yet.
        add_named_births(world.populations, &m.pop, &records, today)?;
        let children: Vec<u64> = records.iter().map(|child| child.id).collect();
        for child in records {
            self.put(child);
        }
        self.next_id = next;
        for parent in [father_id, mother] {
            if let Some(c) = self.live.get_mut(&parent) {
                c.children.extend(children.iter().copied());
            }
        }
        if let Some(c) = self.live.get_mut(&mother) {
            c.life.pregnant_by = None;
            c.life.due = None;
            c.life.nursing_until = Some(nursing);
        }
        let mut first: FirstError = None;
        let parents = [mother, father_id];
        self.emit_births(world, parents, &children, today, counts, &mut first);
        self.childbirth_risk(world, &m, today, &mut first);
        Ok(Delivery {
            children,
            output: first,
        })
    }

    /// The number of children of a delivery: one roll `u` on purpose `delivery` gives triplets when `u < t`, twins when `u < t + w` and
    /// one child otherwise, with `t = triplets x b` and `w = twins x b` (`b = twin_bearer` when the mother shows it, else 1) and
    /// `t + w` capped at 1.
    pub(crate) fn child_count<P: Populations, A: ArchiveSink, L: LogSink>(
        world: &World<'_, P, A, L>,
        mother: &Character,
        today: GameTime,
    ) -> Result<u64, Error> {
        let rules = &world.lifecycle.conception;
        let draw = below(
            &mut character_stream(world.seed, mother.id, "delivery", today),
            u64::from(PPB),
        )?;
        let bearer = if mother.grade("twin_bearer") > 0 {
            u128::from(rules.twin_bearer_milli)
        } else {
            1000
        };
        let scaled = |chance: u32| (u128::from(chance) * bearer / 1000).min(u128::from(PPB));
        let triplets = scaled(rules.triplets_ppb);
        let twins = scaled(rules.twins_ppb).min(u128::from(PPB) - triplets);
        Ok(if u128::from(draw) < triplets {
            3
        } else if u128::from(draw) < triplets + twins {
            2
        } else {
            1
        })
    }

    /// The chance in ppb that `mother` dies at a delivery on `today`: `childbirth` x1.5 under 16 or over 40.
    fn childbirth_chance<P: Populations, A: ArchiveSink, L: LogSink>(
        world: &World<'_, P, A, L>,
        mother: &Character,
        today: GameTime,
    ) -> Result<u32, Error> {
        let age = Self::age_on(mother, today)?;
        let base = u64::from(world.lifecycle.generation_death.childbirth_ppb);
        let chance = if (16..=40).contains(&age) {
            base
        } else {
            base * u64::from(EXTREME_AGE_RISK.0) / u64::from(EXTREME_AGE_RISK.1)
        };
        u32::try_from(chance.min(u64::from(PPB))).map_err(|_| Error::Lifecycle)
    }

    /// Whether a **generated** wife dies at the delivery of a child on `day` (CK-370 §5): the risk of a delivery, rolled once on purpose
    /// `relative.childbirth` on her own stream.
    pub(crate) fn relative_childbirth_death<P: Populations, A: ArchiveSink, L: LogSink>(
        world: &World<'_, P, A, L>,
        mother: &Character,
        day: GameTime,
    ) -> Result<bool, Error> {
        roll(
            &mut character_stream(world.seed, mother.id, "relative.childbirth", day),
            Self::childbirth_chance(world, mother, day)?,
        )
    }

    /// The mother's risk at a delivery, rolled once, on purpose `childbirth`: `childbirth` x1.5 under 16 or over 40.
    fn childbirth_risk<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        mother: &Character,
        today: GameTime,
        first: &mut FirstError,
    ) {
        if !self.live.contains_key(&mother.id) {
            return;
        }
        let risk = || -> Result<bool, Error> {
            roll(
                &mut character_stream(world.seed, mother.id, "childbirth", today),
                Self::childbirth_chance(world, mother, today)?,
            )
        };
        match risk() {
            Ok(true) => {
                if let Err(error) = self.die_of_cause(
                    world,
                    mother.id,
                    today,
                    CAUSE_CHILDBIRTH,
                    DIED_IN_CHILDBIRTH,
                    first,
                ) {
                    keep(first, error);
                }
            }
            Ok(false) => {}
            Err(error) => keep(first, error.into()),
        }
    }
}
