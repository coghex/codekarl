//! Live character store, indexes, creation and relationship changes.

#[cfg(feature = "test-fixtures")]
use crate::Visits;
use crate::{
    Archive, ArchiveSink, Character, Context, Error, FULL_GRACE_YEARS, LifeLog, Lineage,
    NewCharacter, Office, PopLocator, Populations, Sex, StartMode, Tier, UNKNOWN, connections,
    genetics, life, names, personality,
};
use ck_economy::PopGenetics;
use ck_sim::{Canonical, CanonicalError, Date, GameTime, Reader, Stream};
use std::collections::{BTreeMap, BTreeSet};

/// Live state. Archive and logs are owned separately by the game session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterStore {
    pub(super) next_id: u64,
    pub(super) live: BTreeMap<u64, Character>,
    /// The game's own seed for draws that must not depend on the day they are taken on (CK-368: a calendar year's lover mode, the
    /// strand rolls of a year and their replay): fixed once by [`fix_seed`](Self::fix_seed) from the first pass's draw and saved, 0 until
    /// then.
    pub(super) root: u64,
    play_root: u64,
    scenario_start: Option<GameTime>,
    /// The display names of the **generated minor houses**, by house key (CK-375): made when the generator creates the house, from its
    /// founder, and never changed after (an archived founder, members who marry in or move, a suffixed key all keep it). Saved, so that the UI
    /// reads a house's name without touching the archive.
    pub(super) house_names: BTreeMap<String, String>,
    /// The live characters by place (location id): derived from `live`, never saved, rebuilt on load (CK-368: a character's candidates
    /// for strands are the characters at its location, so the work does not grow with the characters elsewhere).
    pub(super) by_place: BTreeMap<String, BTreeSet<u64>>,
    /// The live characters by pop: derived like `by_place`.
    by_pop: BTreeMap<PopLocator, BTreeSet<u64>>,
    /// The live characters by house (a commoner is in none): derived like `by_place`, so a house's head and ruling status are found
    /// among its members, not among everyone.
    pub(super) by_house: BTreeMap<String, BTreeSet<u64>>,
    /// The settings of the 768 start, off outside it: derived, never saved.
    pub(crate) start: StartMode,
    pub(super) ancestry: connections::ScopedLines,
    /// How many characters candidate discovery has visited (a test-only count of the work done).
    #[cfg(feature = "test-fixtures")]
    pub(super) visited: Visits,
}

impl Default for CharacterStore {
    fn default() -> Self {
        Self {
            next_id: 1,
            live: BTreeMap::new(),
            root: 0,
            play_root: 0,
            scenario_start: None,
            house_names: BTreeMap::new(),
            by_place: BTreeMap::new(),
            by_pop: BTreeMap::new(),
            by_house: BTreeMap::new(),
            start: StartMode::default(),
            ancestry: connections::ScopedLines::default(),
            #[cfg(feature = "test-fixtures")]
            visited: Visits::default(),
        }
    }
}

impl Canonical for CharacterStore {
    fn encode(&self, o: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.next_id.encode(o)?;
        self.live.encode(o)?;
        self.root.encode(o)?;
        self.play_root.encode(o)?;
        self.scenario_start.encode(o)?;
        self.house_names.encode(o)
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let next_id = u64::decode(r)?;
        let live: BTreeMap<u64, Character> = BTreeMap::decode(r)?;
        let root = u64::decode(r)?;
        let play_root = u64::decode(r)?;
        let scenario_start = Option::<GameTime>::decode(r)?;
        let house_names: BTreeMap<String, String> = BTreeMap::decode(r)?;
        let mut store = Self {
            next_id,
            root,
            play_root,
            scenario_start,
            house_names,
            ..Self::default()
        };
        for (_, record) in live {
            store.put(record);
        }
        Ok(store)
    }
}

/// An independent stream for a character and purpose. Re-requesting the same tuple restarts at the first draw;
/// callers needing several draws hold one stream or use distinct purposes.
#[must_use]
pub fn character_stream(seed: u64, id: u64, purpose: &str, tick: GameTime) -> Stream {
    Stream::new(seed, format!("character:{id}:{purpose}"), tick)
}

/// First raw 64-bit draw (`counter == 0`) of [`character_stream`] without heap allocation.
#[must_use]
pub(crate) fn character_stream_first_draw(
    seed: u64,
    id: u64,
    purpose: &str,
    tick: GameTime,
) -> u64 {
    let mut id_buf = [0_u8; 20];
    let id_bytes = ck_sim::u64_decimal(id, &mut id_buf);
    ck_sim::draw_first_from_parts(
        seed,
        &[b"character:", id_bytes, b":", purpose.as_bytes()],
        tick,
    )
}

/// The culture means of the pop a character is created into: its pop's culture key resolves through `populations`, and the
/// personality data must hold the culture. Either failing refuses the creation.
pub(super) fn culture_means<'a>(
    ctx: &Context<'a>,
    populations: &impl Populations,
    pop: &PopLocator,
) -> Result<&'a [i64; ck_economy::personality::PAIR_COUNT], Error> {
    let culture = populations.culture(pop).ok_or(Error::Culture)?;
    ctx.personality
        .culture_means
        .get(&culture)
        .ok_or(Error::Culture)
}

fn grace_end(day: GameTime) -> Result<GameTime, Error> {
    let d = day.date().map_err(|_| Error::Overflow)?;
    let year = d
        .year
        .checked_add(FULL_GRACE_YEARS)
        .ok_or(Error::Overflow)?;
    let (month, day) = if d.month == 2 && d.day == 29 {
        (3, 1)
    } else {
        (d.month, d.day)
    };
    GameTime::from_date(Date {
        year,
        month,
        day,
        hour: 0,
    })
    .map_err(|_| Error::Overflow)
}

/// The pool key of the pop's culture and the base name of a character about to be created (CK-364): the name the caller gave, or
/// a draw from the culture's pool on the character's own stream (purpose `name`). The draw is among the pool's names that are not in
/// `excluded` (each equally likely), or among all of them when every name is excluded (CK-365).
fn base_name(
    ctx: &Context<'_>,
    populations: &impl Populations,
    new: &NewCharacter,
    id: u64,
    excluded: &BTreeSet<String>,
) -> Result<(String, String), Error> {
    let culture = populations.culture(&new.pop).ok_or(Error::Culture)?;
    let pool = ctx
        .lifecycle
        .pool_key(&culture)
        .unwrap_or_default()
        .to_owned();
    if !new.name.is_empty() {
        return Ok((pool, new.name.clone()));
    }
    let names = ctx.lifecycle.pools.get(&pool).ok_or(Error::Culture)?;
    let all: Vec<&String> = match new.sex {
        Sex::Male => names.men.iter().map(|(name, _)| name).collect(),
        Sex::Female => names.women.iter().collect(),
    };
    let open: Vec<&String> = all
        .iter()
        .copied()
        .filter(|name| !excluded.contains(*name))
        .collect();
    let list = if open.is_empty() { all } else { open };
    let mut stream = genetics::site(ctx, id, "", "name");
    let at = genetics::below(&mut stream, list.len() as u64)?;
    let drawn = list
        .get(usize::try_from(at).map_err(|_| Error::Overflow)?)
        .map(|name| (*name).clone());
    Ok((pool, drawn.ok_or(Error::Culture)?))
}

/// The record of a child of `parents` (father, mother; `None` is an unknown parent, replaced by a synthetic founder of the child's
/// pop), with the identifier `id`. Pure: it changes no store.
pub(super) fn child_record(
    ctx: &Context<'_>,
    mut new: NewCharacter,
    id: u64,
    parents: [Option<&Character>; 2],
    pop_genetics: &PopGenetics,
    populations: &impl Populations,
    excluded: &BTreeSet<String>,
) -> Result<Character, Error> {
    let means = culture_means(ctx, populations, &new.pop)?;
    let (pool, name) = base_name(ctx, populations, &new, id, excluded)?;
    new.name = name;
    let kinds = [
        (Sex::Male, "synthetic_father."),
        (Sex::Female, "synthetic_mother."),
    ];
    let mut records = Vec::with_capacity(2);
    for (parent, (sex, prefix)) in parents.into_iter().zip(kinds) {
        records.push(match parent {
            None => (
                genetics::make_founder(ctx, id, prefix, sex, pop_genetics)?,
                personality::make_founder(ctx, id, prefix, means)?,
            ),
            Some(found) => {
                if found.sex != sex {
                    return Err(Error::WrongSex);
                }
                ((*found.genetics).clone(), found.personality)
            }
        });
    }
    let genetics = genetics::make_child(ctx, id, new.sex, &records[0].0, &records[1].0)?;
    let personality = personality::make_child(ctx, id, means, &records[0].1, &records[1].1)?;
    let mut life = life::make(ctx, id, new.sex, populations.kind(&new.pop).as_deref())?;
    life.pool = pool;
    // The house of birth (CK-366): the father's house, else the mother's; the child's house is its house of birth.
    life.house_of_birth = parents[0]
        .map(|father| father.life.house.clone())
        .filter(|house| !house.is_empty())
        .or_else(|| parents[1].map(|mother| mother.life.house.clone()))
        .unwrap_or_default();
    life.house.clone_from(&life.house_of_birth);
    let ties = connections::make_ties(ctx, id, new.sex, parents)?;
    let mut record = new.into_record(
        id,
        parents[0].map_or(UNKNOWN, |parent| parent.id),
        parents[1].map_or(UNKNOWN, |parent| parent.id),
        genetics,
        personality,
        life,
        ties,
    );
    // The body (CK-367): its weight and the first sample of its food record.
    CharacterStore::start_body(ctx, &mut record, populations)?;
    Ok(record)
}

impl CharacterStore {
    /// Begin a pass-local ancestry cache.
    pub fn begin_ancestry_scope(&self) {
        *self.ancestry.0.borrow_mut() = Some((0, BTreeMap::new()));
    }
    /// Discard pass-local ancestry.
    pub fn end_ancestry_scope(&self) {
        *self.ancestry.0.borrow_mut() = None;
    }
    pub(super) fn invalidate_ancestry(&self) {
        if let Some((_, cache)) = self.ancestry.0.borrow_mut().as_mut() {
            cache.clear();
        }
    }
    /// Insert or replace the live record of `id`, keeping the indexes by place, pop and house current.
    pub(crate) fn put(&mut self, record: Character) {
        let id = record.id;
        if self
            .live
            .get(&id)
            .is_none_or(|old| old.father != record.father || old.mother != record.mother)
        {
            self.invalidate_ancestry();
        }
        let (pop, house) = (record.pop.clone(), record.life.house.clone());
        if let Some(old) = self.live.insert(id, record) {
            self.unindex(id, &old.pop, &old.life.house);
        }
        self.index(id, &pop, &house);
    }
    fn index(&mut self, id: u64, pop: &PopLocator, house: &str) {
        self.by_place
            .entry(pop.place.clone())
            .or_default()
            .insert(id);
        self.by_pop.entry(pop.clone()).or_default().insert(id);
        if !house.is_empty() {
            self.by_house
                .entry(house.to_owned())
                .or_default()
                .insert(id);
        }
    }
    fn unindex(&mut self, id: u64, pop: &PopLocator, house: &str) {
        fn drop_from<K: Ord + Clone>(map: &mut BTreeMap<K, BTreeSet<u64>>, key: &K, id: u64) {
            if let Some(ids) = map.get_mut(key) {
                ids.remove(&id);
                if ids.is_empty() {
                    map.remove(key);
                }
            }
        }
        drop_from(&mut self.by_place, &pop.place, id);
        drop_from(&mut self.by_pop, pop, id);
        if !house.is_empty() {
            drop_from(&mut self.by_house, &house.to_owned(), id);
        }
    }
    /// Remove the live record of `id`, keeping the indexes current.
    pub(crate) fn take(&mut self, id: u64) -> Option<Character> {
        let old = self.live.remove(&id)?;
        self.invalidate_ancestry();
        self.unindex(id, &old.pop, &old.life.house);
        Some(old)
    }
    /// Retain only live people in these places for a test fixture, keeping the saved seed and indexes.
    #[cfg(feature = "test-fixtures")]
    pub fn retain_test_places(&mut self, places: &BTreeSet<String>) {
        let removed = self
            .live
            .values()
            .filter(|person| !places.contains(&person.pop.place))
            .map(|person| person.id)
            .collect::<Vec<_>>();
        for id in removed {
            self.take(id);
        }
    }

    /// Set the house of the live character `id`, keeping the house index current.
    pub(crate) fn set_house(&mut self, id: u64, house: &str) {
        let Some(mut record) = self.live.get(&id).cloned() else {
            return;
        };
        house.clone_into(&mut record.life.house);
        self.put(record);
    }
    /// Move the live character `id` into `pop` on `day`: its pop, the place index and the dates it joined the pop and the place.
    pub(crate) fn relocate(&mut self, id: u64, pop: PopLocator, day: GameTime) {
        let Some(mut record) = self.live.get(&id).cloned() else {
            return;
        };
        if record.pop == pop {
            return;
        }
        if record.pop.place != pop.place {
            record.ties.location_since = day;
        }
        record.ties.in_pop_since = day;
        record.pop = pop;
        self.put(record);
    }
    /// Fix the game's own seed from `seed` (the first pass's draw) unless it is fixed already. It is saved with the store, so every later
    /// draw that must be the same whenever it is taken (an annual mode, a year's rolls and their replay) is a function of the game, the
    /// character and the date alone.
    pub fn fix_seed(&mut self, seed: u64) {
        if self.root == 0 {
            self.root = seed | 1;
        }
    }
    /// Fix the starting world's and play's stable seeds and their period boundary.
    pub fn set_play_seed(&mut self, start_seed: u64, play_seed: u64, start: GameTime) {
        self.fix_seed(start_seed);
        self.play_root = play_seed | 1;
        self.scenario_start = Some(start);
    }
    /// Select the stable seed for a period ending at `end` (exclusive).
    pub(crate) fn period_seed(&self, pass_seed: u64, end: GameTime) -> u64 {
        match self.scenario_start {
            Some(start) if end > start => self.play_root,
            _ => self.stable_seed(pass_seed),
        }
    }
    pub(crate) fn daily_seed(&self, pass_seed: u64, day: GameTime) -> Result<u64, Error> {
        let Some(start) = self.scenario_start else {
            return Ok(self.stable_seed(pass_seed));
        };
        let d = day.date().map_err(|_| Error::Overflow)?;
        let s = start.date().map_err(|_| Error::Overflow)?;
        Ok(if (d.year, d.month, d.day) < (s.year, s.month, s.day) {
            self.stable_seed(pass_seed)
        } else {
            self.play_root
        })
    }
    pub(crate) fn yearly_seed(&self, pass_seed: u64, day: GameTime) -> Result<u64, Error> {
        let Some(start) = self.scenario_start else {
            return Ok(self.stable_seed(pass_seed));
        };
        Ok(
            if day.date().map_err(|_| Error::Overflow)?.year
                < start.date().map_err(|_| Error::Overflow)?.year
            {
                self.stable_seed(pass_seed)
            } else {
                self.play_root
            },
        )
    }
    /// Begin the 768 start (CK-370 §3): generated pasts and the simulated lives of living figures stop at `past_until` (the end of 752), and
    /// the generated living relatives of a character in a clergy pop live outside the clergy pop (or abroad). Not saved. Call
    /// [`end_start`](Self::end_start) when the start is done, whether it succeeded or not.
    pub fn begin_start(&mut self, past_until: GameTime) {
        self.start = StartMode {
            past_until: Some(past_until),
            relatives_beside_clergy: true,
            ..StartMode::default()
        };
    }
    /// End the 768 start: a store plays by slice 7's rules again.
    pub fn end_start(&mut self) {
        self.start = StartMode::default();
    }
    /// The seed of draws that must not depend on the day they are taken: the game's own once fixed, else the pass's.
    #[must_use]
    pub(crate) const fn stable_seed(&self, pass_seed: u64) -> u64 {
        if self.root == 0 { pass_seed } else { self.root }
    }
    /// Look up a live record.
    #[must_use]
    pub fn get(&self, id: u64) -> Option<&Character> {
        self.live.get(&id)
    }
    /// The saved display name of a generated minor house (CK-375), or `None` for a key that is not one.
    #[must_use]
    pub fn house_name(&self, key: &str) -> Option<&str> {
        self.house_names.get(key).map(String::as_str)
    }
    /// Iterate live records in identifier order.
    pub fn iter(&self) -> impl Iterator<Item = &Character> {
        self.live.values()
    }

    /// Group live records by home pop place using the maintained `by_pop` index, avoiding
    /// per-hour string hashing while preserving exact coverage of `live`.
    #[must_use]
    pub fn live_groups_by_pop_place(&self) -> Vec<(&str, Vec<&Character>)> {
        if self.live.is_empty() {
            return Vec::new();
        }
        let mut groups: Vec<(&str, Vec<&Character>)> = Vec::new();
        let mut current: Option<(&str, Vec<&Character>)> = None;
        let mut counted = 0_usize;
        let mut stale = false;
        for (pop, ids) in &self.by_pop {
            if ids.is_empty() {
                continue;
            }
            let place = pop.place.as_str();
            if let Some((last_place, _)) = &current
                && *last_place != place
                && let Some(group) = current.take()
                && !group.1.is_empty()
            {
                groups.push(group);
            }
            let (_, list) = current.get_or_insert_with(|| (place, Vec::with_capacity(ids.len())));
            for id in ids {
                if let Some(character) = self.live.get(id)
                    && character.pop == *pop
                {
                    list.push(character);
                    counted += 1;
                } else {
                    stale = true;
                }
            }
        }
        if let Some(group) = current
            && !group.1.is_empty()
        {
            groups.push(group);
        }
        if stale || counted != self.live.len() {
            // Defensive fallback if an external test mutated `live` without `by_pop`.
            let mut by_place: BTreeMap<&str, Vec<&Character>> = BTreeMap::new();
            for character in self.live.values() {
                by_place
                    .entry(character.pop.place.as_str())
                    .or_default()
                    .push(character);
            }
            return by_place.into_iter().collect();
        }
        groups
    }
    /// Count living named people by pop, sex and exact life stage.
    ///
    /// # Errors
    /// Refuses an invalid character cell or an overflowing census.
    pub fn population_census(
        &self,
        when: GameTime,
    ) -> Result<BTreeMap<PopLocator, ck_economy::population::Population>, Error> {
        if self.live.is_empty() {
            return Ok(BTreeMap::new());
        }
        let Ok(today) = when.date() else {
            return self.population_census_id_order(when);
        };
        let mut census = BTreeMap::<PopLocator, ck_economy::population::Population>::new();
        for (pop, ids) in &self.by_pop {
            if ids.is_empty() {
                continue;
            }
            let mut population = ck_economy::population::Population::default();
            for id in ids {
                let Some(character) = self.live.get(id) else {
                    return self
                        .population_census_id_order(when)
                        .and(Err(Error::Lifecycle));
                };
                let Ok(cell) = character.population_cell_on(today) else {
                    return self.population_census_id_order(when);
                };
                if !population.add_person(cell) {
                    return self.population_census_id_order(when);
                }
            }
            census.insert(pop.clone(), population);
        }
        Ok(census)
    }

    /// Replay the canonical ID-ordered census validation on failure so conflicting errors
    /// across different pops preserve exact character-ID precedence.
    fn population_census_id_order(
        &self,
        when: GameTime,
    ) -> Result<BTreeMap<PopLocator, ck_economy::population::Population>, Error> {
        let mut census = BTreeMap::<PopLocator, ck_economy::population::Population>::new();
        for character in self.live.values() {
            if !census
                .entry(character.pop.clone())
                .or_default()
                .add_person(character.population_cell(when)?)
            {
                return Err(Error::Lifecycle);
            }
        }
        Ok(census)
    }
    /// Mark opening cells as already reconciled on the start date.
    pub fn mark_opening_population_cells(&mut self, start: GameTime) {
        let day = GameTime::from_hours(start.hours() / 24 * 24);
        for character in self.live.values_mut() {
            character.life.disability.last_crossing = Some(day);
        }
    }
    /// Number of live characters attached to a pop.
    #[must_use]
    pub fn pop_count(&self, pop: &PopLocator) -> usize {
        self.by_pop.get(pop).map_or(0, BTreeSet::len)
    }
    pub(super) fn check_room(
        &self,
        pop: &PopLocator,
        populations: &impl Populations,
    ) -> Result<(), Error> {
        let heads = populations.heads(pop).ok_or(Error::MissingPop)?;
        // A spouse still awaiting the household's timeline holds no head yet.
        let pending = self
            .start
            .pending
            .iter()
            .filter(|id| self.live.get(id).is_some_and(|c| c.pop == *pop))
            .count();
        let count = u64::try_from(self.pop_count(pop).saturating_sub(pending))
            .map_err(|_| Error::Overflow)?;
        if count >= heads {
            // Only the start's safety net (CK-370) raises a full pop; in play this refuses.
            if populations.make_room(pop)?
                && count < populations.heads(pop).ok_or(Error::MissingPop)?
            {
                return Ok(());
            }
            return Err(Error::PopFull);
        }
        Ok(())
    }
    pub(super) fn check_person_room(
        &self,
        person: &Character,
        when: GameTime,
        populations: &impl Populations,
    ) -> Result<(), Error> {
        self.check_room(&person.pop, populations)?;
        if !populations.has_cells() {
            return Ok(());
        }
        let named = self
            .population_census(when)?
            .remove(&person.pop)
            .unwrap_or_default();
        let Some(mut anonymous) = populations.anonymous_cells(&person.pop, &named)? else {
            return Ok(());
        };
        if anonymous.remove_person(person.population_cell(when)?) {
            Ok(())
        } else {
            Err(Error::PopFull)
        }
    }
    /// Create a founder: a character with no live or archived parents, whose genetics come from the pop's genetic state
    /// (haplogroups from its share sets, values from its baseline, copies from its carrier rates, graded levels from its
    /// founder rates). The record is stored with its genetics in one step: on any error nothing is created. A founder with no
    /// name given is named from the pool of its pop's culture (CK-364).
    /// # Errors
    /// Refuses a missing or full pop, an unseeded pop, a culture without a name pool when a name is drawn, and exhausted
    /// identifiers.
    pub fn create_founder(
        &mut self,
        ctx: &Context<'_>,
        mut new: NewCharacter,
        pop_genetics: &PopGenetics,
        populations: &impl Populations,
    ) -> Result<u64, Error> {
        self.check_room(&new.pop, populations)?;
        let means = culture_means(ctx, populations, &new.pop)?;
        let id = self.next_id;
        let next = id.checked_add(1).ok_or(Error::Overflow)?;
        let (pool, name) = base_name(ctx, populations, &new, id, &BTreeSet::new())?;
        new.name = name;
        let genetics = genetics::make_founder(ctx, id, "", new.sex, pop_genetics)?;
        let personality = personality::make_founder(ctx, id, "", means)?;
        let mut life = life::make(ctx, id, new.sex, populations.kind(&new.pop).as_deref())?;
        life.pool = pool;
        life.house.clone_from(&new.house);
        life.house_of_birth.clone_from(&new.house);
        let ties = connections::make_ties(ctx, id, new.sex, [None, None])?;
        let mut record = new.into_record(id, UNKNOWN, UNKNOWN, genetics, personality, life, ties);
        Self::start_body(ctx, &mut record, populations)?;
        self.check_person_room(&record, ctx.tick, populations)?;
        self.put(record);
        self.next_id = next;
        Ok(id)
    }
    /// Create a child of `lineage.father` and `lineage.mother`, live, archived or [`UNKNOWN`]. State only: the game calls
    /// [`create_child_with_events`](Self::create_child_with_events), which also emits `child_born`. An unknown parent is
    /// replaced by a synthetic parent of the right sex, made as a founder of the child's pop on the child's own stream
    /// (purposes `synthetic_father.*`, `synthetic_mother.*`); it is not stored. One transaction: the record, the child's
    /// parent ids and the child in each **live** parent's children list are written together and tiers re-evaluated. An
    /// archived parent is linked from the child only.
    /// # Errors
    /// Refuses, with nothing changed (no id allocated, no link, no record), a father who is not a man or a mother who is
    /// not a woman, a parent that is neither live, archived nor [`UNKNOWN`], a pop that does not resolve or is full, an
    /// archive read failure and an unseeded pop.
    pub(crate) fn create_child(
        &mut self,
        ctx: &Context<'_>,
        new: NewCharacter,
        pop_genetics: &PopGenetics,
        lineage: &Lineage<'_>,
        populations: &impl Populations,
    ) -> Result<u64, Error> {
        self.check_room(&new.pop, populations)?;
        let fetch = |parent: u64| -> Result<Option<Character>, Error> {
            if parent == UNKNOWN {
                return Ok(None);
            }
            self.lookup(parent, lineage.archive)
                .map_err(|_| Error::Archive)?
                .ok_or(Error::MissingCharacter)
                .map(Some)
        };
        let (father, mother) = (fetch(lineage.father)?, fetch(lineage.mother)?);
        let id = self.next_id;
        let next = id.checked_add(1).ok_or(Error::Overflow)?;
        let mut new = new;
        let mut excluded = BTreeSet::new();
        // A child created without a name is named by the namesake rules, else from the pool without its siblings' names (CK-365).
        if new.name.is_empty() {
            let plan = names::plan(
                ctx,
                self,
                lineage.archive,
                id,
                new.sex,
                new.birth,
                [father.as_ref(), mother.as_ref()],
                &BTreeSet::new(),
            )?;
            if let Some(name) = plan.namesake {
                new.name = name;
            }
            excluded = plan.excluded;
        }
        let record = child_record(
            ctx,
            new,
            id,
            [father.as_ref(), mother.as_ref()],
            pop_genetics,
            populations,
            &excluded,
        )?;
        self.check_person_room(&record, ctx.tick, populations)?;
        // Everything above is validated and computed, so the writes below cannot fail. A child can only add a
        // qualification (a live ruler's child is full at once, by `tier`'s derivation), never remove one, so no grace
        // period is started.
        self.put(record);
        self.next_id = next;
        for parent in [lineage.father, lineage.mother] {
            if let Some(c) = self.live.get_mut(&parent)
                && !c.children.contains(&id)
            {
                c.children.push(id);
            }
        }
        Ok(id)
    }
    fn qualifies(&self, id: u64) -> bool {
        #[cfg(feature = "test-fixtures")]
        self.visited.0.set(self.visited.0.get() + 1);
        let Some(c) = self.get(id) else {
            return false;
        };
        // A spouse or child of a living ruler: found through the character's own spouses and parents, whose lists name it back.
        c.office.is_some()
            || c.spouses.iter().chain([&c.father, &c.mother]).any(|other| {
                self.live.get(other).is_some_and(|r| {
                    r.office == Some(Office::Ruler)
                        && (r.spouses.contains(&id) || r.children.contains(&id))
                })
            })
    }
    /// Derived tier on the supplied day.
    #[must_use]
    pub fn tier(&self, id: u64, day: GameTime) -> Option<Tier> {
        self.get(id).map(|c| {
            if self.qualifies(id) || c.full_until.is_some_and(|end| day < end) {
                Tier::Full
            } else {
                Tier::Coarse
            }
        })
    }
    fn change(&mut self, day: GameTime, f: impl FnOnce(&mut Self)) -> Result<(), Error> {
        let before: Vec<_> = self
            .live
            .keys()
            .copied()
            .filter(|id| self.qualifies(*id))
            .collect();
        // Who was in the full tier, by the effective tier (a lapsed qualification still in its grace period is full), on the day of the change.
        let was: BTreeSet<u64> = self
            .live
            .keys()
            .copied()
            .filter(|id| self.tier(*id, day) == Some(Tier::Full))
            .collect();
        let end = grace_end(day)?;
        f(self);
        for id in before {
            if !self.qualifies(id)
                && let Some(c) = self.live.get_mut(&id)
            {
                c.full_until = Some(end);
            }
        }
        // A character in the full tier now that was coarse on the day of the change has been promoted: its passion backfill is due at the
        // first daily pass after it, with the baseline of that moment, recorded so that it survives a save (CK-368 §9). Regaining a
        // qualification during grace, or keeping one, is no promotion.
        let promoted: Vec<u64> = self
            .live
            .keys()
            .copied()
            .filter(|id| !was.contains(id) && self.tier(*id, day) == Some(Tier::Full))
            .collect();
        for id in promoted {
            if let Some(c) = self.live.get_mut(&id)
                && c.ties.promoted.is_none()
            {
                c.ties.promoted = Some(c.ties.last_full);
            }
        }
        Ok(())
    }
    /// Change an office, starting grace periods for every lost qualification.
    /// # Errors
    /// Refuses missing characters or an unrepresentable grace date.
    pub fn set_office(
        &mut self,
        id: u64,
        office: Option<Office>,
        day: GameTime,
    ) -> Result<(), Error> {
        if !self.live.contains_key(&id) {
            return Err(Error::MissingCharacter);
        }
        self.change(day, |s| {
            if let Some(c) = s.live.get_mut(&id) {
                if c.office != office {
                    c.ties.office_since = office.map(|_| day);
                }
                c.office = office;
            }
        })
    }
    /// Add a reciprocal marriage. State only: the game calls [`marry_with_events`](Self::marry_with_events), which also emits
    /// the `marriage` happening.
    /// # Errors
    /// Refuses missing or identical partners and unrepresentable dates.
    pub(crate) fn marry(&mut self, a: u64, b: u64, day: GameTime) -> Result<(), Error> {
        if a == b {
            return Err(Error::InvalidRelationship);
        }
        if !self.live.contains_key(&a) || !self.live.contains_key(&b) {
            return Err(Error::MissingCharacter);
        }
        self.change(day, |s| {
            for (x, y) in [(a, b), (b, a)] {
                if let Some(c) = s.live.get_mut(&x)
                    && !c.spouses.contains(&y)
                {
                    c.spouses.push(y);
                }
            }
        })
    }
    /// Set both parents, updating live parents' child links. It does **not** change genetics: a character's genetic record
    /// is final when it is created, so this only edits the recorded relationship.
    /// # Errors
    /// Refuses missing live parents, self-parentage or an unrepresentable date.
    pub fn set_parents(
        &mut self,
        child: u64,
        father: u64,
        mother: u64,
        day: GameTime,
    ) -> Result<(), Error> {
        if !self.live.contains_key(&child)
            || [father, mother]
                .iter()
                .any(|p| *p != UNKNOWN && !self.live.contains_key(p))
        {
            return Err(Error::MissingCharacter);
        }
        if father == child || mother == child {
            return Err(Error::InvalidRelationship);
        }
        self.invalidate_ancestry();
        self.change(day, |s| {
            for c in s.live.values_mut() {
                c.children.retain(|id| *id != child);
            }
            if let Some(c) = s.live.get_mut(&child) {
                c.father = father;
                c.mother = mother;
            }
            for p in [father, mother] {
                if let Some(c) = s.live.get_mut(&p)
                    && !c.children.contains(&child)
                {
                    c.children.push(child);
                }
            }
        })
    }
}

impl CharacterStore {
    #[cfg(feature = "test-fixtures")]
    /// Archive a character before removing it, leaving all live state intact on append failure. State only: the game calls
    /// [`die_with_events`](Self::die_with_events), which also emits `death_in_family`.
    /// # Errors
    /// Refuses missing characters, an unrepresentable grace date or an archive failure.
    pub(crate) fn die(
        &mut self,
        id: u64,
        day: GameTime,
        archive: &mut impl ArchiveSink,
    ) -> std::io::Result<()> {
        self.die_of(id, day, None, archive)
    }
    #[cfg(feature = "test-fixtures")]
    /// `die` with a cause, recorded in the archived record (CK-363).
    /// # Errors
    /// As `die`.
    pub(crate) fn die_of(
        &mut self,
        id: u64,
        day: GameTime,
        cause: Option<&str>,
        archive: &mut impl ArchiveSink,
    ) -> std::io::Result<()> {
        let dead = self
            .get(id)
            .cloned()
            .ok_or_else(|| std::io::Error::other(Error::MissingCharacter))?;
        self.bury(dead, day, cause, archive)
    }
    /// Archive `dead` (the live record of its id, possibly with an event's effects applied) and remove the live record.
    pub(crate) fn bury(
        &mut self,
        mut dead: Character,
        day: GameTime,
        cause: Option<&str>,
        archive: &mut impl ArchiveSink,
    ) -> std::io::Result<()> {
        let id = dead.id;
        grace_end(day).map_err(std::io::Error::other)?;
        dead.death = Some(day);
        dead.life.death_cause = cause.map(str::to_owned);
        archive.append(&dead)?;
        self.change(day, |s| {
            s.take(id);
        })
        .map_err(std::io::Error::other)?;
        // Its strands end without a line (CK-368 §4): no live character keeps a link to the dead.
        for c in self.live.values_mut() {
            c.ties.links.remove(&id);
        }
        Ok(())
    }
    /// End a marriage, updating both partners and any resulting grace periods.
    /// # Errors
    /// Refuses missing partners or an unrepresentable date.
    pub fn divorce(&mut self, a: u64, b: u64, day: GameTime) -> Result<(), Error> {
        if !self.live.contains_key(&a) || !self.live.contains_key(&b) {
            return Err(Error::MissingCharacter);
        }
        self.change(day, |s| {
            for (x, y) in [(a, b), (b, a)] {
                if let Some(c) = s.live.get_mut(&x) {
                    c.spouses.retain(|id| *id != y);
                }
            }
        })
    }
    /// Move a character to a caller-validated pop with the given number of heads. State only: the game calls
    /// [`move_to_with_events`](Self::move_to_with_events), which also runs precedence.
    /// # Errors
    /// Refuses missing characters and full destination pops.
    pub(crate) fn move_to(
        &mut self,
        id: u64,
        pop: PopLocator,
        day: GameTime,
        populations: &impl Populations,
    ) -> Result<(), Error> {
        let heads = populations.heads(&pop).ok_or(Error::MissingPop)?;
        let old = &self.get(id).ok_or(Error::MissingCharacter)?.pop;
        if *old == pop {
            return Ok(());
        }
        if u64::try_from(self.pop_count(&pop)).map_err(|_| Error::Overflow)? >= heads {
            return Err(Error::PopFull);
        }
        self.relocate(id, pop, day);
        Ok(())
    }
}

impl CharacterStore {
    /// Validate every pop locator and its capacity against the current economy.
    /// # Errors
    /// Returns an error for a missing pop or a pop below its character floor.
    pub fn validate_pops(
        &self,
        mut heads: impl FnMut(&PopLocator) -> Option<u64>,
    ) -> Result<(), Error> {
        let mut counts = BTreeMap::<&PopLocator, u64>::new();
        for character in self.live.values() {
            *counts.entry(&character.pop).or_default() += 1;
        }
        for (locator, count) in counts {
            if heads(locator).is_none_or(|size| size < count) {
                return Err(Error::PopFull);
            }
        }
        Ok(())
    }
    /// Validate live identifiers against the archive and the next-id counter.
    /// # Errors
    /// Refuses invalid or duplicated identifiers.
    pub fn validate_archive(&self, archive: &Archive) -> std::io::Result<()> {
        if self.next_id == 0
            || self.live.iter().any(|(id, c)| {
                *id == UNKNOWN
                    || *id != c.id
                    || *id >= self.next_id
                    || !c.is_live_form()
                    || archive.contains(*id)
            })
            || archive.ids().any(|id| id >= self.next_id)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ARCH section: invalid character ids",
            ));
        }
        Ok(())
    }
}

impl CharacterStore {
    /// Resolve a live or archived character. The unknown placeholder has no record.
    /// # Errors
    /// Returns an archive I/O error.
    pub fn lookup(&self, id: u64, archive: &Archive) -> std::io::Result<Option<Character>> {
        if let Some(c) = self.get(id) {
            Ok(Some(c.clone()))
        } else {
            archive.get(id)
        }
    }
    /// Append a line for a known live or archived character.
    /// # Errors
    /// Refuses unknown identifiers and log I/O errors.
    pub fn log(
        &self,
        archive: &Archive,
        logs: &mut LifeLog,
        id: u64,
        day: GameTime,
        text: &str,
    ) -> std::io::Result<()> {
        if self.get(id).is_none() && !archive.contains(id) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "unknown character",
            ));
        }
        logs.append(id, day, text)
    }
}

#[cfg(test)]
mod census_tests {
    use super::*;

    fn test_character(id: u64, place: &str, birth: GameTime, childhood_mark: bool) -> Character {
        let mut life = Box::<crate::LifeRecord>::default();
        life.disability.childhood_mark = childhood_mark;
        Character {
            id,
            name: format!("P{id}"),
            sex: Sex::Male,
            birth,
            death: None,
            pop: PopLocator {
                place: place.into(),
                slot: 0,
            },
            father: UNKNOWN,
            mother: UNKNOWN,
            spouses: Vec::new(),
            children: Vec::new(),
            office: None,
            full_until: None,
            genetics: Box::default(),
            personality: crate::PersonalityRecord::default(),
            life,
            ties: Box::default(),
        }
    }

    #[test]
    fn population_census_preserves_character_id_error_precedence_across_pops() {
        let when = GameTime::from_date(Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 12,
        })
        .unwrap();
        let adult_birth = GameTime::from_date(Date {
            year: 738,
            month: 1,
            day: 1,
            hour: 0,
        })
        .unwrap();
        let invalid_birth = GameTime::from_hours(u64::MAX);

        // ID 1 in "zeta" triggers Error::Lifecycle (adult with childhood_mark);
        // ID 2 in "alpha" (earlier locator order) triggers Error::Event (invalid birth).
        let mut store = CharacterStore::default();
        store.put(test_character(1, "zeta", adult_birth, true));
        store.put(test_character(2, "alpha", invalid_birth, false));
        assert_eq!(store.population_census(when), Err(Error::Lifecycle));

        // Reversing the IDs reverses the winning error to Error::Event.
        let mut reversed = CharacterStore::default();
        reversed.put(test_character(1, "zeta", invalid_birth, false));
        reversed.put(test_character(2, "alpha", adult_birth, true));
        assert_eq!(reversed.population_census(when), Err(Error::Event));
    }

    #[test]
    fn live_groups_by_pop_place_covers_all_live_characters_across_pops() {
        let birth = GameTime::from_date(Date {
            year: 738,
            month: 1,
            day: 1,
            hour: 0,
        })
        .unwrap();
        let mut store = CharacterStore::default();
        let mut c1 = test_character(1, "beta", birth, false);
        c1.pop.slot = 1;
        let mut c2 = test_character(2, "alpha", birth, false);
        c2.pop.slot = 0;
        let mut c3 = test_character(3, "beta", birth, false);
        c3.pop.slot = 0;
        let mut c4 = test_character(4, "alpha", birth, false);
        c4.pop.slot = 2;
        for c in [c1, c2, c3, c4] {
            store.put(c);
        }
        let groups = store.live_groups_by_pop_place();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, "alpha");
        let alpha_ids: Vec<u64> = groups[0].1.iter().map(|c| c.id).collect();
        assert_eq!(alpha_ids, vec![2, 4]);
        assert_eq!(groups[1].0, "beta");
        let beta_ids: Vec<u64> = groups[1].1.iter().map(|c| c.id).collect();
        assert_eq!(beta_ids, vec![3, 1]);

        // Index drift where two same-place slots both index character 2 while character 4 is
        // omitted keeps total indexed entries equal to `live.len()`; exact `PopLocator` check
        // must detect the mismatch and fall back to returning every live character once.
        let alpha_slot_2 = PopLocator {
            place: "alpha".to_owned(),
            slot: 2,
        };
        let drifted = store.by_pop.get_mut(&alpha_slot_2).unwrap();
        drifted.remove(&4);
        drifted.insert(2);
        let fallback = store.live_groups_by_pop_place();
        assert_eq!(fallback.len(), 2);
        assert_eq!(fallback[0].0, "alpha");
        let alpha_fallback: Vec<u64> = fallback[0].1.iter().map(|c| c.id).collect();
        assert_eq!(alpha_fallback, vec![2, 4]);
        assert_eq!(fallback[1].0, "beta");
        let beta_fallback: Vec<u64> = fallback[1].1.iter().map(|c| c.id).collect();
        assert_eq!(beta_fallback, vec![1, 3]);
    }
}
