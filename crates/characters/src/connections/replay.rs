//! Late arrivals, burn-in replays and public connection queries.

use super::{
    PopTargets, age_at, birthday_in, date_of, is_bond, kind_index, opinion, time_of,
    top_up_chance_ppb, year_of,
};
use crate::{
    ArchiveSink, CharacterStore, Error, Populations,
    events::{EventError, FirstError, LogSink, World, conclude, holds, keep, pop_facts},
    genetics::roll,
};
use ck_economy::events::MomentTrigger;
use ck_sim::GameTime;
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------------------------------------------------
// Settling in and the burn-in (CK-368 §9)

impl CharacterStore {
    /// Backfill the passions of a character promoted to the full tier (CK-368 §9). On the first pass after the promotion the **window** is
    /// fixed and saved on the character as its own commit. `from` is the later of `last_full_year + 1`, the unadjusted calendar cutoff
    /// (the last completed year that day minus `max_years - 1`) and the year after birth. `to` is that last completed year, stopping before
    /// any year a full-tier birthday already rolled live since the promotion; this does not change the cutoff. An empty window saves nothing
    /// and backfills nothing. Then each
    /// yearly live moment whose condition holds for a year of the window rolls once at the top-up chance (purpose
    /// `passion.backfill.<moment>.<year>`, seeded by the saved game seed and that year's birthday), and a success is the gain or renewal of
    /// §6 as of that birthday. All of it is **one commit** with the clearing of the saved window and the last full-tier year set to the later
    /// of its current value and `to` (never lowered)
    /// (a character's own passions and record only); a failure before it commits nothing, keeps the window and is tried again by the next
    /// pass with the same years and draws. A failed life-log line after the commit is not retried. No strand is replayed and no fade applied.
    ///
    /// # Errors
    /// Refuses a pop the engine cannot resolve and arithmetic that does not fit, before anything is committed.
    pub(crate) fn backfill_passions<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        id: u64,
        last_full_year: u16,
        today: GameTime,
        first: &mut FirstError,
    ) -> Result<(), EventError> {
        let lifecycle = world.lifecycle;
        let rules = &lifecycle.connections;
        if !rules.loaded {
            return Ok(());
        }
        self.fix_seed(world.seed);
        let Some(c) = self.live.get(&id).cloned() else {
            return Ok(());
        };
        let (mut from, mut to) = c.ties.backfill;
        if from == 0 {
            // The window, fixed on this first pass.
            let current = year_of(today)?;
            let reach = u16::try_from(rules.max_years).unwrap_or(u16::MAX);
            // The calendar's last completed year, from which the lookback counts whatever else shortens the window.
            let calendar = current.saturating_sub(1);
            to = calendar;
            // A full-tier birthday that ran after the promotion (the marker is ahead of the baseline) already gave its year its live roll: the
            // window stops before it, so that year is never topped up as well.
            if c.ties.last_full > last_full_year {
                to = to.min(c.ties.last_full.saturating_sub(1));
            }
            from = last_full_year
                .saturating_add(1)
                .max(calendar.saturating_add(1).saturating_sub(reach))
                .max(date_of(c.birth)?.year.saturating_add(1));
            if from > to {
                if let Some(live) = self.live.get_mut(&id) {
                    live.ties.promoted = None;
                    live.ties.last_full = live.ties.last_full.max(to);
                }
                return Ok(());
            }
            if let Some(live) = self.live.get_mut(&id) {
                live.ties.promoted = None;
                live.ties.backfill = (from, to);
            }
        }
        let pop = pop_facts(world.rules, world.populations, &c.pop)?;
        let mut wins: Vec<(GameTime, usize)> = Vec::new();
        for year in from..=to {
            let when = birthday_in(&c, year)?;
            for (index, moment) in rules.passions.moments.iter().enumerate() {
                if !moment.live || moment.trigger != MomentTrigger::Yearly {
                    continue;
                }
                // The conditions for that year: the years of a marker, a move or a pop are counted up to its birthday; the rest are the
                // values on the day of the attempt (no history is stored).
                if !holds(&moment.when, &c, &pop, age_at(&c, when)?)
                    || !self.moment_holds(&c, moment, when)?
                {
                    continue;
                }
                let q = top_up_chance_ppb(
                    moment.chance_ppb,
                    rules.passions.full_ppb,
                    rules.passions.coarse_ppb,
                );
                if q == 0 {
                    continue;
                }
                let purpose = format!("passion.backfill.{}.{year}", moment.key);
                let mut stream = self.dated_stream(world.seed, id, &purpose, when)?;
                if roll(&mut stream, q)? {
                    wins.push((when, index));
                }
            }
        }
        // Everything is decided: one commit, then the output.
        if let Some(live) = self.live.get_mut(&id) {
            live.ties.backfill = (0, 0);
            live.ties.last_full = live.ties.last_full.max(to);
        }
        for (when, index) in wins {
            self.gain_passion(world, id, &rules.passions.moments[index], None, when, first);
        }
        Ok(())
    }

    /// Settle in a character promoted to the full tier, named by its caller with the year of its last full-tier roll (CK-368 §9): its passions
    /// are backfilled for the years it missed, and nothing else (a character keeps its strands and rolls as full tier from its next birthday).
    ///
    /// # Errors
    /// Refuses a pop the engine cannot resolve and arithmetic that does not fit: nothing of the backfill is committed on a failure (the saved
    /// window, fixed on the first attempt, stays for the next pass).
    pub fn settle_in<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        id: u64,
        last_full_year: u16,
        today: GameTime,
    ) -> Result<(), EventError> {
        let mut first: FirstError = None;
        // A year already completed (the character's recorded progress) is never backfilled again, whatever baseline the caller gives.
        let baseline = self
            .live
            .get(&id)
            .map_or(last_full_year, |c| last_full_year.max(c.ties.last_full));
        self.backfill_passions(world, id, baseline, today, &mut first)?;
        conclude(first)
    }

    /// Backfill the passions of every character that has been promoted to the full tier since its last full-tier roll, at the start of a daily
    /// pass and before its other work (CK-368 §9): the first daily pass after the promotion does it once, and records the last completed year.
    ///
    /// # Errors
    /// The first failure, once every promoted character has been looked at; a failed one commits nothing and is tried again by the next pass.
    pub fn backfill_promotions<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        today: GameTime,
    ) -> Result<(), EventError> {
        if !world.lifecycle.connections.loaded {
            return Ok(());
        }
        // The characters whose promotion is not yet backfilled, and those with a saved window still to finish.
        let promoted: Vec<(u64, u16)> = self
            .live
            .values()
            .filter(|c| c.ties.promoted.is_some() || c.ties.backfill.0 > 0)
            .map(|c| (c.id, c.ties.promoted.unwrap_or(c.ties.last_full)))
            .collect();
        let mut first: FirstError = None;
        for (id, last) in promoted {
            if let Err(error) = self.backfill_passions(world, id, last, today, &mut first) {
                keep(&mut first, error);
            }
        }
        conclude(first)
    }

    /// The burn-in (CK-368 §9): `years` yearly rolls for every live character in date order, the passion moments included, ending with the
    /// last completed year before `today`; slice 8 calls it at the 768 start. Each year every character rolls on its birthday of that year
    /// (in date order, then id), and the closed year is then resolved for every linked pair.
    ///
    /// # Errors
    /// The first failure, once every year has been run.
    pub fn burn_in<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        years: u32,
        today: GameTime,
    ) -> Result<(), EventError> {
        self.burn_in_with(world, years, today, |_, _, _, _, _| Ok(()))
    }

    /// The burn-in with a step of the caller's own at the head of every character's year (CK-370 §3 step 7): `yearly(store, world, id, day,
    /// age)` runs on the character's birthday of the year, **before** its strand and passion stages, so that one pass over the years does
    /// slice 4's yearly stages (events, crafts, skills, standing) and slice 6's (strands, passions) together. A failure is kept and the years
    /// go on, as for the stages themselves.
    ///
    /// # Errors
    /// The first failure, once every year has been run.
    pub(crate) fn burn_in_with<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        years: u32,
        today: GameTime,
        mut yearly: impl FnMut(
            &mut Self,
            &mut World<'_, P, A, L>,
            u64,
            GameTime,
            u32,
        ) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        if !world.lifecycle.connections.loaded {
            return Ok(());
        }
        self.fix_seed(world.seed);
        let current = year_of(today)?;
        let from = current.saturating_sub(u16::try_from(years).unwrap_or(u16::MAX));
        let mut first: FirstError = None;
        for year in from..current {
            let mut order: Vec<(GameTime, u64)> = Vec::new();
            for c in self.live.values() {
                if date_of(c.birth)?.year < year {
                    order.push((birthday_in(c, year)?, c.id));
                }
            }
            order.sort();
            for (when, id) in order {
                let Some(born) = self.live.get(&id).map(|c| c.birth) else {
                    continue;
                };
                let age = u32::from(year.saturating_sub(date_of(born)?.year));
                if let Err(error) = yearly(self, world, id, when, age) {
                    keep(&mut first, error);
                }
                for step in [0, 1, 2] {
                    let result = match step {
                        0 => self.connection_rolls(world, id, when, &mut first),
                        1 => self.connection_fade(world, id, when, &mut first),
                        _ => self.connection_passions(world, id, when, &mut first),
                    };
                    if let Err(error) = result {
                        keep(&mut first, error);
                    }
                }
            }
            let closing = time_of(year.saturating_add(1), 1, 1)?;
            for (a, b) in self.linked_pairs() {
                if let Err(error) = self.resolve_pair_year(world, a, b, year, closing, &mut first) {
                    keep(&mut first, error);
                }
            }
        }
        conclude(first)
    }
}

#[cfg(feature = "test-fixtures")]
impl CharacterStore {
    /// How many characters candidate discovery has visited since the store was made or the count was reset: the work the circles did.
    #[must_use]
    pub fn candidates_visited(&self) -> u64 {
        self.visited.0.get()
    }

    /// Reset the count of [`candidates_visited`](Self::candidates_visited).
    pub fn reset_candidates_visited(&self) {
        self.visited.0.set(0);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The public reads

impl CharacterStore {
    /// The contact of two live characters now, in ppb (CK-368 §3): computed from where they are, never stored.
    ///
    /// # Errors
    /// Refuses a missing character.
    pub fn contact_ppb<P: Populations, A: ArchiveSink, L: LogSink>(
        &self,
        world: &World<'_, P, A, L>,
        a: u64,
        b: u64,
    ) -> Result<u32, Error> {
        let (a, b) = (
            self.live.get(&a).ok_or(Error::MissingCharacter)?,
            self.live.get(&b).ok_or(Error::MissingCharacter)?,
        );
        Ok(self.contact_now(&world.lifecycle.connections, world.populations, a, b))
    }

    /// The circle of a live character on `when` (CK-368 §4): the ids of its closest partners, by contact and then id.
    ///
    /// # Errors
    /// Refuses a missing character and a date outside the calendar.
    pub fn circle_of<P: Populations, A: ArchiveSink, L: LogSink>(
        &self,
        world: &World<'_, P, A, L>,
        id: u64,
        when: GameTime,
    ) -> Result<Vec<u64>, Error> {
        let a = self.live.get(&id).ok_or(Error::MissingCharacter)?;
        Ok(self
            .circle(&world.lifecycle.connections, world.populations, a, when)?
            .into_iter()
            .map(|(id, _, _)| id)
            .collect())
    }

    /// The yearly chance in ppb of a strand of `kind` from `from` toward `to` on `when` (CK-368 §4), with the pair's current contact: `base
    /// x contact x factors`, exact, a negative result 0, capped at 1. For a bond either end gives the same chance.
    ///
    /// # Errors
    /// Refuses a missing character, an unknown kind and an archive read that fails.
    pub fn strand_chance_ppb<P: Populations, A: ArchiveSink, L: LogSink>(
        &self,
        world: &World<'_, P, A, L>,
        from: u64,
        to: u64,
        kind: &str,
        when: GameTime,
    ) -> Result<u32, Error> {
        let rules = &world.lifecycle.connections;
        let kind = kind_index(kind).ok_or(Error::Event)?;
        let (a, b) = (
            self.live.get(&from).ok_or(Error::MissingCharacter)?,
            self.live.get(&to).ok_or(Error::MissingCharacter)?,
        );
        let contact = self.contact_now(rules, world.populations, a, b);
        let mut cache = BTreeMap::new();
        if is_bond(kind) {
            self.bond_chance(
                rules,
                &*world.archive,
                &mut cache,
                kind,
                a,
                b,
                contact,
                when,
            )
        } else {
            self.feeling_chance(rules, &*world.archive, &mut cache, kind, a, b, contact)
        }
    }

    /// `a`'s opinion of `b` with the terms of its strands and passions (CK-368 §7): a pure function of the two records and `b`'s pop.
    ///
    /// # Errors
    /// Refuses a missing character and arithmetic that does not fit.
    pub fn opinion<P: Populations, A: ArchiveSink, L: LogSink>(
        &self,
        world: &World<'_, P, A, L>,
        a: u64,
        b: u64,
    ) -> Result<i64, Error> {
        let (a, b) = (
            self.live.get(&a).ok_or(Error::MissingCharacter)?,
            self.live.get(&b).ok_or(Error::MissingCharacter)?,
        );
        opinion(
            world.personality,
            &world.lifecycle.connections,
            a,
            b,
            &PopTargets::of(world.populations, b),
        )
    }
}
