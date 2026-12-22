//! Strand mutations, yearly growth rolls, fade and life-log lines.

use super::{
    FRIEND, HATRED, LOVE, LOVER, RIVAL, ScopedLines, age_at, date_of, day_start, is_bond,
    kind_index, year_of,
};
use crate::{
    ArchiveSink, CharacterStore, Error, Populations, Tier, UNKNOWN, character_stream,
    events::{EventError, FirstError, LogSink, World, conclude, keep},
    genetics::roll,
    ties::{Link, MAX_STRENGTH},
};
use ck_economy::events::BOND_KINDS;
use ck_sim::GameTime;
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------------------------------------------------
// Writing strands: growth, fade, the life-log lines

impl CharacterStore {
    /// The name a strand line gives a character (CK-370 §1): its derived name, the name and its patronymic. A figure's authored patronymic and
    /// a father's authored genitive take precedence over the pool's forms, and a generated character's line carries the pool's.
    fn name_of<P: Populations, A: ArchiveSink, L: LogSink>(
        &self,
        world: &World<'_, P, A, L>,
        id: u64,
    ) -> String {
        let Some(c) = self.live.get(&id) else {
            return String::new();
        };
        let father = (c.father != UNKNOWN)
            .then(|| self.record(&*world.archive, c.father).ok().flatten())
            .flatten();
        crate::cycle::derived_name(c, father.as_ref(), world.lifecycle)
    }

    fn link_mut(&mut self, holder: u64, partner: u64) -> Option<&mut Link> {
        Some(
            self.live
                .get_mut(&holder)?
                .ties
                .links
                .entry(partner)
                .or_default(),
        )
    }

    /// Raise a marker of the pair (on both members) and never lower it.
    fn mark_pair(&mut self, a: u64, b: u64, mark: impl Fn(&mut Link) -> &mut u16, year: u16) {
        for (x, y) in [(a, b), (b, a)] {
            if let Some(link) = self.link_mut(x, y) {
                let slot = mark(link);
                *slot = (*slot).max(year);
            }
        }
    }

    /// Set the strand of `kind` between two live characters to an authored `strength` (CK-370 §3 step 8), overriding what the burn-in made for
    /// the pair and kind: a bond (friend, rival, lover) on both members, a feeling on `holder` alone. The strand's last growth is `year`.
    ///
    /// # Errors
    /// Refuses a kind that is not slice 6's, a strength above 10 and a character that is not live.
    pub(crate) fn set_authored_strand(
        &mut self,
        holder: u64,
        partner: u64,
        kind: &str,
        strength: u8,
        year: u16,
    ) -> Result<(), Error> {
        let kind = kind_index(kind).ok_or(Error::Event)?;
        if strength > MAX_STRENGTH
            || !self.live.contains_key(&holder)
            || !self.live.contains_key(&partner)
        {
            return Err(Error::Event);
        }
        let sides: Vec<(u64, u64)> = if is_bond(kind) {
            vec![(holder, partner), (partner, holder)]
        } else {
            vec![(holder, partner)]
        };
        for (x, y) in sides {
            let link = self.link_mut(x, y).ok_or(Error::MissingCharacter)?;
            link.strands[kind].strength = strength;
            link.strands[kind].grew = link.strands[kind].grew.max(year);
        }
        Ok(())
    }

    /// Add 1 to the strand `holder` has toward `partner` (a new strand starts at 1, at most 10) and set its last growth year; a bond is
    /// written on both members. Returns the strength before and after.
    pub(crate) fn bump(
        &mut self,
        holder: u64,
        partner: u64,
        kind: usize,
        year: u16,
    ) -> Option<(u8, u8)> {
        let old = self
            .live
            .get(&holder)?
            .ties
            .links
            .get(&partner)
            .map_or(0, |link| link.strands[kind].strength);
        let new = (old + 1).min(MAX_STRENGTH);
        let sides: Vec<(u64, u64)> = if is_bond(kind) {
            vec![(holder, partner), (partner, holder)]
        } else {
            vec![(holder, partner)]
        };
        for (x, y) in sides {
            let link = self.link_mut(x, y)?;
            link.strands[kind].strength = new;
            link.strands[kind].grew = link.strands[kind].grew.max(year);
        }
        Some((old, new))
    }

    /// Take 1 from the strand `holder` has toward `partner` (a bond from both members) and set a feeling's last fade year. Returns the
    /// strength before and after; the strand ends at 0.
    fn lose(&mut self, holder: u64, partner: u64, kind: usize, year: u16) -> Option<(u8, u8)> {
        let old = self.live.get(&holder)?.ties.links.get(&partner)?.strands[kind].strength;
        let new = old.saturating_sub(1);
        let sides: Vec<(u64, u64)> = if is_bond(kind) {
            vec![(holder, partner), (partner, holder)]
        } else {
            vec![(holder, partner)]
        };
        for (x, y) in sides {
            let link = self.link_mut(x, y)?;
            link.strands[kind].strength = new;
            if !is_bond(kind) {
                link.strands[kind].faded = link.strands[kind].faded.max(year);
            }
        }
        Some((old, new))
    }

    /// Write the log lines of a strand that went from `old` to `new` (CK-368 §8): when made, on reaching 5 and 10, and when ended; a
    /// bond to both lives' logs, a feeling to the holder's.
    #[expect(
        clippy::too_many_arguments,
        reason = "the world, the strand's kind and change, both ends, the date and the first error are all inputs"
    )]
    pub(super) fn strand_lines<P: Populations, A: ArchiveSink, L: LogSink>(
        &self,
        world: &mut World<'_, P, A, L>,
        kind: usize,
        change: (u8, u8),
        holder: u64,
        partner: u64,
        date: GameTime,
        first: &mut FirstError,
    ) {
        let lifecycle = world.lifecycle;
        let Some(text) = lifecycle
            .connections
            .log
            .get(ck_economy::events::ALL_KINDS[kind])
        else {
            return;
        };
        let (old, new) = change;
        let line = if new == 0 && old > 0 {
            &text.ended
        } else if old == 0 {
            &text.made
        } else if old < 5 && (5..10).contains(&new) {
            &text.at_5
        } else if old < 10 && new == 10 {
            &text.at_10
        } else {
            return;
        };
        let owners: Vec<(u64, u64)> = if is_bond(kind) {
            vec![(holder, partner), (partner, holder)]
        } else {
            vec![(holder, partner)]
        };
        for (owner, other) in owners {
            let rendered = line
                .replace("{name}", &self.name_of(world, owner))
                .replace("{other}", &self.name_of(world, other));
            Self::line(world, owner, date, &rendered, first);
        }
    }
}

/// The rolls one birthday would take with one partner (CK-368 §4): the feeling and bond kinds with a positive chance.
struct Planned {
    partner: u64,
    feelings: Vec<(usize, u32)>,
    bonds: Vec<(usize, u32)>,
}

// ---------------------------------------------------------------------------------------------------------------------
// The yearly rolls and the feeling fade

impl CharacterStore {
    /// A character's yearly feeling and bond rolls on `when` (its birthday; CK-368 §4), after its marriage wish: with its whole circle if
    /// it is full tier, otherwise only with full-tier partners that share a setting other than the same location. Each (a, b) pair of
    /// feelings is rolled at most once a year, each pair of bonds once a calendar year at the first birthday of either member that
    /// permits it; a marker is claimed only when a roll happens.
    ///
    /// # Errors
    /// Refuses arithmetic or an archive read that fails; a life-log failure is kept in `first`.
    pub(crate) fn connection_rolls<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        id: u64,
        when: GameTime,
        first: &mut FirstError,
    ) -> Result<(), EventError> {
        let lifecycle = world.lifecycle;
        let rules = &lifecycle.connections;
        let Some(a) = self.live.get(&id).cloned() else {
            return Ok(());
        };
        if !rules.loaded || age_at(&a, when)? < rules.circle.min_age {
            return Ok(());
        }
        let year = year_of(when)?;
        let coarse = self.tier(id, when) != Some(Tier::Full);
        let circle = self.circle(rules, world.populations, &a, when)?;
        // Plan first: for each partner the rolls this birthday would actually take (a positive chance, a marker still unclaimed, the tier
        // rule met), before any deferred year is touched.
        let mut plan: Vec<Planned> = Vec::new();
        {
            let archive = &*world.archive;
            let mut local = BTreeMap::new();
            let mut scoped = self.ancestry.0.borrow_mut();
            let cache = ScopedLines::select(&mut scoped, archive.revision(), &mut local);
            for (b_id, contact, elsewhere) in circle {
                if coarse && !(elsewhere && self.tier(b_id, when) == Some(Tier::Full)) {
                    continue;
                }
                let Some(b) = self.live.get(&b_id) else {
                    continue;
                };
                let link = a.ties.links.get(&b_id).copied().unwrap_or_default();
                // A pair's year is claimed only when a roll actually happens (a chance of 0 rolls nothing).
                let mut feelings = Vec::new();
                if link.feeling_roll < year {
                    for kind in LOVE..=HATRED {
                        let chance =
                            self.feeling_chance(rules, archive, cache, kind, &a, b, contact)?;
                        if chance > 0 {
                            feelings.push((kind, chance));
                        }
                    }
                }
                let mut bonds = Vec::new();
                if link.mutual_roll < year {
                    for kind in FRIEND..=LOVER {
                        let chance =
                            self.bond_chance(rules, archive, cache, kind, &a, b, contact, when)?;
                        if chance > 0 {
                            bonds.push((kind, chance));
                        }
                    }
                }
                if !feelings.is_empty() || !bonds.is_empty() {
                    plan.push(Planned {
                        partner: b_id,
                        feelings,
                        bonds,
                    });
                }
            }
        }
        let mut feeling_rolled = Vec::new();
        let mut bond_rolled = Vec::new();
        let mut hits: Vec<(u64, usize)> = Vec::new();
        for planned in &plan {
            let b_id = planned.partner;
            for (kind, chance) in &planned.feelings {
                let purpose = format!("strand.{}.{b_id}", ck_economy::events::ALL_KINDS[*kind]);
                let mut stream = self.dated_stream(world.seed, id, &purpose, when)?;
                if roll(&mut stream, *chance)? {
                    hits.push((b_id, *kind));
                }
            }
            if !planned.feelings.is_empty() {
                feeling_rolled.push(b_id);
            }
            for (kind, chance) in &planned.bonds {
                let purpose = format!("bond.{}.{b_id}", BOND_KINDS[*kind]);
                let mut stream = self.dated_stream(world.seed, id, &purpose, when)?;
                if roll(&mut stream, *chance)? {
                    hits.push((b_id, *kind));
                }
            }
            if !planned.bonds.is_empty() {
                bond_rolled.push(b_id);
            }
        }
        for b_id in feeling_rolled {
            if let Some(link) = self.link_mut(id, b_id) {
                link.feeling_roll = link.feeling_roll.max(year);
            }
        }
        for b_id in bond_rolled {
            self.mark_pair(id, b_id, |link| &mut link.mutual_roll, year);
        }
        for (b_id, kind) in hits {
            if let Some(change) = self.bump(id, b_id, kind, year) {
                self.strand_lines(world, kind, change, id, b_id, when, first);
            }
        }
        Ok(())
    }

    /// The feeling fade of `id` on `when` (CK-368 §4): each of its feelings, in or out of its circle, whose partner's contact is now below
    /// `fade_below`, which did not grow this year and has not faded this year, loses 1 and sets its last fade year; at 0 it ends.
    ///
    /// # Errors
    /// Refuses a date outside the calendar; a life-log failure is kept in `first`.
    pub(crate) fn connection_fade<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        id: u64,
        when: GameTime,
        first: &mut FirstError,
    ) -> Result<(), EventError> {
        let lifecycle = world.lifecycle;
        let rules = &lifecycle.connections;
        if !rules.loaded || !self.live.contains_key(&id) {
            return Ok(());
        }
        let year = year_of(when)?;
        let Some(a) = self.live.get(&id).cloned() else {
            return Ok(());
        };
        let ruler_here = self.ruler_at(&a.pop.place);
        let mut fading = Vec::new();
        for (b_id, link) in &a.ties.links {
            let Some(b) = self.live.get(b_id) else {
                continue;
            };
            let (contact, _) = Self::contact(rules, world.populations, &a, b, ruler_here);
            if contact >= rules.strands.fade_below_ppb {
                continue;
            }
            for kind in LOVE..=HATRED {
                let strand = link.strands[kind];
                if strand.strength > 0 && strand.grew < year && strand.faded < year {
                    fading.push((*b_id, kind));
                }
            }
        }
        for (b_id, kind) in fading {
            if let Some(change) = self.lose(id, b_id, kind, year) {
                self.strand_lines(world, kind, change, id, b_id, when, first);
            }
        }
        Ok(())
    }

    /// The resolution of the closed year `closed` for one pair, on `when` (CK-368 §4): each of its bonds that did not grow in `closed` and
    /// whose pair's contact is now below `fade_below` loses 1 (at 0 it ends); then a rivalry at `rival_at` or more adds hatred +1 each way
    /// with its chance; then the pair's last resolved year becomes `closed`. A pair already resolved for `closed` is left alone.
    ///
    /// # Errors
    /// Refuses a date outside the calendar and a failed roll; a life-log failure is kept in `first`.
    pub(crate) fn resolve_pair_year<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        a_id: u64,
        b_id: u64,
        closed: u16,
        when: GameTime,
        first: &mut FirstError,
    ) -> Result<(), EventError> {
        let lifecycle = world.lifecycle;
        let rules = &lifecycle.connections;
        let (Some(a), Some(b)) = (self.live.get(&a_id).cloned(), self.live.get(&b_id).cloned())
        else {
            return Ok(());
        };
        let resolved = [(&a, b_id), (&b, a_id)]
            .iter()
            .filter_map(|(c, other)| c.ties.links.get(other))
            .map(|link| link.resolved)
            .max()
            .unwrap_or(0);
        if resolved >= closed || !rules.loaded {
            return Ok(());
        }
        let year = year_of(when)?;
        let contact = self.contact_now(rules, world.populations, &a, &b);
        let strands = a.ties.links.get(&b_id).copied().unwrap_or_default().strands;
        if contact < rules.strands.fade_below_ppb {
            for (kind, strand) in strands.iter().copied().enumerate().take(LOVER + 1) {
                if strand.strength > 0
                    && strand.grew < closed
                    && let Some(change) = self.lose(a_id, b_id, kind, year)
                {
                    self.strand_lines(world, kind, change, a_id, b_id, when, first);
                }
            }
        }
        let rivalry = self
            .live
            .get(&a_id)
            .and_then(|c| c.ties.links.get(&b_id))
            .map_or(0, |link| link.strands[RIVAL].strength);
        if u32::from(rivalry) >= rules.strands.rival_at && rivalry > 0 {
            // One roll for the rivalry (the canonical unordered pair and the closed year), on the lower identifier's stream with the filed
            // purpose and the other's identifier, so separate rivalries of one character are separate draws; a hit adds hatred each way.
            let (low, high) = (a_id.min(b_id), a_id.max(b_id));
            let purpose = format!("rivalry_hatred.{closed}.{high}");
            let mut stream = character_stream(
                self.period_seed(world.seed, when),
                low,
                &purpose,
                day_start(when)?,
            );
            if roll(&mut stream, rules.strands.hatred_chance_ppb)? {
                for (holder, other) in [(low, high), (high, low)] {
                    if let Some(change) = self.bump(holder, other, HATRED, year) {
                        self.strand_lines(world, HATRED, change, holder, other, when, first);
                    }
                }
            }
        }
        self.mark_pair(a_id, b_id, |link| &mut link.resolved, closed);
        Ok(())
    }

    /// Every unordered pair of live characters that holds a link, in id order.
    pub(super) fn linked_pairs(&self) -> BTreeSet<(u64, u64)> {
        let mut pairs = BTreeSet::new();
        for c in self.live.values() {
            for partner in c.ties.links.keys() {
                if self.live.contains_key(partner) {
                    pairs.insert((c.id.min(*partner), c.id.max(*partner)));
                }
            }
        }
        pairs
    }

    /// The resolution of the closed year of every linked pair, run on 1 January (CK-368 §4): `today` is 1 January of the year after the
    /// one it closes. A closed year is resolved exactly once.
    ///
    /// # Errors
    /// The first failure, once every pair has been looked at.
    pub fn run_new_year<P: Populations, A: ArchiveSink, L: LogSink>(
        &mut self,
        world: &mut World<'_, P, A, L>,
        today: GameTime,
    ) -> Result<(), EventError> {
        let date = date_of(today)?;
        if (date.month, date.day) != (1, 1) || !world.lifecycle.connections.loaded {
            return Ok(());
        }
        self.fix_seed(world.seed);
        let closed = date.year.saturating_sub(1);
        let mut first: FirstError = None;
        for (a, b) in self.linked_pairs() {
            if let Err(error) = self.resolve_pair_year(world, a, b, closed, today, &mut first) {
                keep(&mut first, error);
            }
        }
        conclude(first)
    }
}
