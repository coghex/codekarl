//! Population access, stable pop locators and economy ledgers.

use crate::{Error, events};
use ck_economy::{HeadUndo, MoveUndo, NearbyPlace, PopGenetics};
use ck_sim::{Canonical, CanonicalError, Reader};
use std::{cell::RefCell, collections::BTreeMap};

/// Stable location of a pop: economy slots must only be appended, never removed or reordered.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PopLocator {
    /// Economy place identifier.
    pub place: String,
    /// Index within the place's pop slots.
    pub slot: u32,
}

/// Read population sizes by stable location.
pub trait Populations {
    /// Whether in-play character creation checks populated cells.
    fn has_cells(&self) -> bool {
        false
    }
    /// Anonymous people at home for in-play character generation; provisional openings may omit cells.
    ///
    /// # Errors
    /// Refuses an inconsistent pop or named census.
    fn anonymous_cells(
        &self,
        _locator: &PopLocator,
        _named: &ck_economy::population::Population,
    ) -> Result<Option<ck_economy::population::Population>, Error> {
        Ok(None)
    }
    /// Move a named character between its exact age cells.
    ///
    /// # Errors
    /// Refuses an invalid population crossing.
    fn age_person(
        &self,
        _locator: &PopLocator,
        _from: ck_economy::population::PersonCell,
        _to: ck_economy::population::PersonCell,
    ) -> Result<(), Error> {
        Ok(())
    }
    /// Food fulfilment for childhood samples; before the first noon it is full.
    fn food_part_pm(&self, locator: &PopLocator) -> Option<u16> {
        self.necessities_pm(locator)
    }
    /// The pop's childhood protein record in millionths of a permille of kcal (CK-459 §1.5), none when the source keeps no
    /// record; the character's height offset then has no protein term.
    fn protein_record_upm(&self, _locator: &PopLocator) -> Option<i64> {
        None
    }
    /// Authored food and nutrient parameters for character outcomes.
    fn food_energy_rules(&self) -> ck_economy::food_energy::FoodEnergyRules {
        ck_economy::food_energy::FoodEnergyRules::default()
    }
    /// The pop's protein share of its last meal in per-mille of kcal; none when the source keeps no meal.
    fn protein_pm(&self, _locator: &PopLocator) -> Option<u16> {
        None
    }
    /// Authored body parameters (CK-459): obesity and its effects for character outcomes.
    fn body_rules(&self) -> ck_economy::body::BodyRules {
        ck_economy::body::BodyRules::default()
    }
    /// Read one of the pop's six nutrient stores in whole millionths of full (CK-538 rule 17).
    fn nutrient_status(&self, _locator: &PopLocator, _nutrient: usize) -> Option<i64> {
        None
    }
    /// Return the current head count, or `None` when the place or slot does not exist.
    fn heads(&self, locator: &PopLocator) -> Option<u64>;
    /// Return the culture key of the pop, or `None` when the place or slot does not exist. A character is created with the
    /// culture of the pop it is created into (CK-362).
    fn culture(&self, locator: &PopLocator) -> Option<String>;
    /// Return the pop type key of the pop (`noble`, `peasant`, ...), or `None` when it is unknown. A character's focus of
    /// education is drawn from the odds of its pop type; a pop whose type is unknown gives a balanced one, and the event engine
    /// refuses a character whose pop type it cannot resolve (CK-363).
    fn kind(&self, _locator: &PopLocator) -> Option<String> {
        None
    }
    /// Return the pop's luxuries fulfilment in permille, or `None` when it is unknown (CK-363, `pop_luxuries_min`).
    fn luxuries_pm(&self, _locator: &PopLocator) -> Option<u16> {
        None
    }
    /// Read event facts, allowing an indexed source to avoid cloning the culture key.
    /// # Errors
    /// Returns an error for an unknown pop or culture.
    fn event_facts(
        &self,
        rules: &ck_economy::events::EventRules,
        locator: &PopLocator,
    ) -> Result<events::PopFacts, Error> {
        let culture = self.culture(locator).ok_or(Error::Pop)?;
        Ok(events::PopFacts {
            kind: self.kind(locator).ok_or(Error::Pop)?,
            group: rules
                .culture_group
                .get(&culture)
                .ok_or(Error::Culture)?
                .clone(),
            luxuries_pm: i64::from(self.luxuries_pm(locator).ok_or(Error::Pop)?),
        })
    }
    /// Return the display name of a passion's target (CK-368 §8: the `{target}` of a log line): `kind` is `place`, `religion`, `house` or
    /// `culture` and `key` the canonical key that state and opinion keep. `None` shows the key itself. The economy holds no display names,
    /// so a source with names (the UI's) overrides this; a source that wraps another should forward it.
    fn target_name(&self, _kind: &str, _key: &str) -> Option<String> {
        None
    }
    /// Return the religion key of the pop, or `None` when it is unknown (CK-364: the Latin church's days of abstinence).
    fn religion(&self, _locator: &PopLocator) -> Option<String> {
        None
    }
    /// Return the pop's necessities fulfilment in permille, or `None` when it is unknown (CK-364: a couple avoids conception
    /// when its household's necessities are low).
    fn necessities_pm(&self, _locator: &PopLocator) -> Option<u16> {
        None
    }
    /// Return the pop's genetic state, or `None` when it is unknown (CK-364: a child's genetics need its parents' pop only for a
    /// synthetic parent, but a delivery is refused without it).
    fn genetics(&self, _locator: &PopLocator) -> Option<PopGenetics> {
        None
    }
    /// Add `count` dependents to the pop for character births, counted as pending births (CK-364). A source with no ledger has
    /// nothing to change. Nothing changes on an error.
    ///
    /// # Errors
    /// Refuses a missing pop or a count that overflows.
    fn add_births(&self, _locator: &PopLocator, _count: u64) -> Result<(), Error> {
        Ok(())
    }
    /// Add named newborns in their sex-specific cells.
    ///
    /// # Errors
    /// Refuses an invalid pop or newborn count.
    fn add_birth_people(
        &self,
        locator: &PopLocator,
        people: &[ck_economy::population::PersonCell],
    ) -> Result<(), Error> {
        self.add_births(
            locator,
            u64::try_from(people.len()).map_err(|_| Error::Lifecycle)?,
        )
    }
    /// Commit live named newborns and stillborn babies from one delivery.
    ///
    /// # Errors
    /// Refuses invalid populations or overflowing counts without mutation.
    fn add_named_delivery(
        &self,
        locator: &PopLocator,
        people: &[ck_economy::population::PersonCell],
        _stillborn: &[ck_economy::population::Sex],
    ) -> Result<(), Error> {
        self.add_birth_people(locator, people)
    }
    /// Remove the head of a dying character from the pop, counted as a pending death (CK-364): see
    /// [`ck_economy::EconomyState::remove_character_head`]. A source with no ledger has nothing to change. Nothing changes on an
    /// error.
    ///
    /// # Errors
    /// Refuses a missing pop or one with no head to remove.
    fn remove_head(&self, _locator: &PopLocator, _minor: bool) -> Result<HeadUndo, Error> {
        Ok(HeadUndo::default())
    }
    /// Remove a named character using its exact population cell.
    ///
    /// # Errors
    /// Refuses a missing pop or an invalid removal.
    fn remove_head_person(
        &self,
        locator: &PopLocator,
        minor: bool,
        _person: ck_economy::population::PersonCell,
        _cause: &str,
    ) -> Result<HeadUndo, Error> {
        self.remove_head(locator, minor)
    }
    /// Put back a head removed by [`remove_head`](Self::remove_head) whose death did not commit (CK-364). A source with no ledger has
    /// nothing to put back.
    fn restore_head(&self, _undo: &HeadUndo) {}
    /// The start-only safety net (CK-370 §3 step 1, from the approved rule that a pop never falls below its characters): when placing a live
    /// character would leave a pop with fewer heads than characters, the creation asks here first. A source that **raises the pop by one
    /// dependent** returns `true`; the default raises nothing, so the creation refuses a full pop (slice 7's rule, which stands in play).
    /// The addition is not a birth, and a transaction that rolls back does not take it back: the start is all or nothing.
    ///
    /// # Errors
    /// Refuses a missing pop or a count that overflows.
    fn make_room(&self, _locator: &PopLocator) -> Result<bool, Error> {
        Ok(false)
    }
    /// The dependents the start's safety net has added, by pop (CK-370 §3 step 1), for the start log. A source with no safety net returns none.
    fn raised_at_start(&self) -> Vec<(PopLocator, u64)> {
        Vec::new()
    }
    /// Every pop of the map as `(locator, pop type, culture)` in place and slot order, for the 768 start's placement of generated relatives
    /// (CK-370 §3 step 2). A source that does not list its pops returns none, so no pop is found.
    fn all_pops(&self) -> Vec<(PopLocator, String, String)> {
        Vec::new()
    }
    /// Return the distance in whole metres between the places of two pops (CK-366: the marriage pool), 0 for pops of one place, or
    /// `None` when either is unknown or the places are beyond what the source measures. There is no default: a source that wraps
    /// another must forward the query, so that it cannot silently report every place as out of reach.
    fn distance_m(&self, a: &PopLocator, b: &PopLocator) -> Option<u64>;
    /// Move the head of a married character from the pop `from` to the pop `to`, in the same cohort, blending the destination's
    /// genetics with one head of the source's: see [`ck_economy::EconomyState::move_character_head`]. A source that cannot write
    /// the pops (a shared reference to the economy, a bare function) **refuses**: a marriage between two pops moves a head, and one
    /// that did not would leave the pops' counts and genetics wrong. Nothing changes on an error. There is no default: a source that
    /// wraps another must forward the move.
    ///
    /// # Errors
    /// Refuses a missing pop, one with no head to take, a source that cannot write the pops, or a move the economy cannot make.
    fn move_head(&self, from: &PopLocator, to: &PopLocator, minor: bool)
    -> Result<MoveUndo, Error>;
    /// Move a named character using its exact population cell.
    ///
    /// # Errors
    /// Refuses a missing pop or an invalid move.
    fn move_head_person(
        &self,
        from: &PopLocator,
        to: &PopLocator,
        minor: bool,
        _person: ck_economy::population::PersonCell,
    ) -> Result<MoveUndo, Error> {
        self.move_head(from, to, minor)
    }
    /// Put back a move made by [`move_head`](Self::move_head) whose marriage did not commit (CK-366). A source with no ledger has
    /// nothing to put back. There is no default.
    fn restore_move(&self, undo: &MoveUndo);
}

/// The economy's pops as the passes use them: reads and, through a [`Ledger`], head changes.
impl Populations for ck_economy::EconomyState {
    fn nutrient_status(&self, locator: &PopLocator, nutrient: usize) -> Option<i64> {
        let store = &self
            .places
            .iter()
            .find(|place| place.id == locator.place)?
            .pops
            .get(locator.slot as usize)?
            .consumption
            .nutrients;
        (nutrient < 6).then(|| store.millionths(nutrient))
    }
    fn heads(&self, locator: &PopLocator) -> Option<u64> {
        let place = self.places.iter().find(|place| place.id == locator.place)?;
        let pop = place.pops.get(locator.slot as usize)?;
        pop.workers.checked_add(pop.dependents)
    }
    fn culture(&self, locator: &PopLocator) -> Option<String> {
        let place = self.places.iter().find(|place| place.id == locator.place)?;
        Some(place.pops.get(locator.slot as usize)?.culture.clone())
    }
    fn kind(&self, locator: &PopLocator) -> Option<String> {
        let place = self.places.iter().find(|place| place.id == locator.place)?;
        Some(place.pops.get(locator.slot as usize)?.kind.clone())
    }
    fn luxuries_pm(&self, locator: &PopLocator) -> Option<u16> {
        let place = self.places.iter().find(|place| place.id == locator.place)?;
        Some(
            place
                .pops
                .get(locator.slot as usize)?
                .consumption
                .luxuries_pm,
        )
    }
    fn religion(&self, locator: &PopLocator) -> Option<String> {
        let place = self.places.iter().find(|place| place.id == locator.place)?;
        Some(place.pops.get(locator.slot as usize)?.religion.clone())
    }
    fn protein_pm(&self, locator: &PopLocator) -> Option<u16> {
        let place = self.places.iter().find(|place| place.id == locator.place)?;
        Some(
            place
                .pops
                .get(locator.slot as usize)?
                .consumption
                .protein_pm,
        )
    }
    fn protein_record_upm(&self, locator: &PopLocator) -> Option<i64> {
        let place = self.places.iter().find(|place| place.id == locator.place)?;
        Some(
            place
                .pops
                .get(locator.slot as usize)?
                .cell_weights
                .childhood
                .protein_upm(),
        )
    }
    fn food_part_pm(&self, locator: &PopLocator) -> Option<u16> {
        let place = self.places.iter().find(|place| place.id == locator.place)?;
        let food = &place.pops.get(locator.slot as usize)?.consumption;
        Some(if food.sustainability.is_some() {
            food.food_part_pm
        } else {
            1000
        })
    }
    fn necessities_pm(&self, locator: &PopLocator) -> Option<u16> {
        let place = self.places.iter().find(|place| place.id == locator.place)?;
        Some(
            place
                .pops
                .get(locator.slot as usize)?
                .consumption
                .necessities_pm,
        )
    }
    fn genetics(&self, locator: &PopLocator) -> Option<PopGenetics> {
        pop_genetics(self, locator).cloned()
    }
    fn all_pops(&self) -> Vec<(PopLocator, String, String)> {
        self.places
            .iter()
            .flat_map(|place| {
                place.pops.iter().enumerate().map(|(slot, pop)| {
                    (
                        PopLocator {
                            place: place.id.clone(),
                            slot: u32::try_from(slot).unwrap_or(u32::MAX),
                        },
                        pop.kind.clone(),
                        pop.culture.clone(),
                    )
                })
            })
            .collect()
    }
    /// The economy holds no map positions: only pops of one place have a known distance (0).
    fn distance_m(&self, a: &PopLocator, b: &PopLocator) -> Option<u64> {
        (a.place == b.place
            && Populations::heads(self, a).is_some()
            && Populations::heads(self, b).is_some())
        .then_some(0)
    }
    /// A shared reference cannot change a pop: a head cannot be moved through it, so the move is refused.
    fn move_head(
        &self,
        _from: &PopLocator,
        _to: &PopLocator,
        _minor: bool,
    ) -> Result<MoveUndo, Error> {
        Err(Error::Lifecycle)
    }
    fn restore_move(&self, _undo: &MoveUndo) {}
}

/// The economy with its head changes enabled: the passes read the pops through [`Populations`] and change their heads through the
/// same shared reference, so the economy sits behind a cell for the length of a pass.
#[derive(Debug)]
pub struct Ledger<'a> {
    economy: RefCell<&'a mut ck_economy::EconomyState>,
    economy_rules: Option<(&'a ck_economy::Rules, &'a dyn ck_economy::MovedAssets)>,
    places: BTreeMap<String, usize>,
    /// The places within reach of each place, nearest first, for the marriage pool (CK-366); none known without a map.
    nearby: Option<&'a BTreeMap<String, Vec<NearbyPlace>>>,
    /// The display names of places by id, for the log lines that name a place (CK-368); none known without a map.
    place_names: Option<&'a BTreeMap<String, String>>,
    /// The start's safety net (CK-370): `Some` while pops are raised by a dependent instead of refusing a character, holding each pop's
    /// additions; `None` in play, where slice 7's refusal stands.
    raised: RefCell<Option<BTreeMap<PopLocator, u64>>>,
    /// The head moves between pops made while the start's safety net is on, in order, and not undone (CK-370: the slots' fosterlings and
    /// students move with their heads): `(from, to)`.
    moved: RefCell<Vec<(PopLocator, PopLocator)>>,
}

impl<'a> Ledger<'a> {
    fn place_index(economy: &ck_economy::EconomyState) -> BTreeMap<String, usize> {
        let mut places = BTreeMap::new();
        for (index, place) in economy.places.iter().enumerate() {
            places.entry(place.id.clone()).or_insert(index);
        }
        places
    }
    fn with_pop<T>(
        &self,
        locator: &PopLocator,
        f: impl FnOnce(&ck_economy::PopState) -> T,
    ) -> Option<T> {
        let economy = self.economy.borrow();
        let place = economy.places.get(*self.places.get(&locator.place)?)?;
        Some(f(place.pops.get(locator.slot as usize)?))
    }
    /// Lend the economy to a pass. Without a map, only pops of one place are a known distance apart.
    pub fn new(economy: &'a mut ck_economy::EconomyState) -> Self {
        let places = Self::place_index(economy);
        Self {
            economy: RefCell::new(economy),
            economy_rules: None,
            places,
            nearby: None,
            place_names: None,
            raised: RefCell::new(None),
            moved: RefCell::new(Vec::new()),
        }
    }
    /// Lend the economy to a pass together with the places within reach of each place and their distances in ground metres.
    pub fn with_nearby(
        economy: &'a mut ck_economy::EconomyState,
        nearby: &'a BTreeMap<String, Vec<NearbyPlace>>,
    ) -> Self {
        let places = Self::place_index(economy);
        Self {
            economy: RefCell::new(economy),
            economy_rules: None,
            places,
            nearby: Some(nearby),
            place_names: None,
            raised: RefCell::new(None),
            moved: RefCell::new(Vec::new()),
        }
    }
    /// Give the pass the display names of places by id, which the log lines that name a place show.
    #[must_use]
    pub fn with_place_names(mut self, names: &'a BTreeMap<String, String>) -> Self {
        self.place_names = Some(names);
        self
    }
    /// Give the ledger the economy rules for sex-specific job releases, and who carries the goods of a character who moves.
    #[must_use]
    pub fn with_economy_rules(
        mut self,
        rules: &'a ck_economy::Rules,
        assets: &'a dyn ck_economy::MovedAssets,
    ) -> Self {
        self.economy_rules = Some((rules, assets));
        self
    }
    /// Turn on the start's safety net (CK-370 §3 step 1): a pop that would hold fewer heads than characters is raised by one dependent
    /// instead of refusing the character, and each addition is counted ([`raised`](Self::raised)). For the 768 start only.
    #[must_use]
    pub fn with_start_safety_net(self) -> Self {
        self.economy.borrow_mut().begin_provisional_opening();
        *self.raised.borrow_mut() = Some(BTreeMap::new());
        self
    }
    /// The head moves between pops made since the start's safety net was turned on and not undone, in order, as `(from, to)`.
    #[must_use]
    pub fn moved(&self) -> Vec<(PopLocator, PopLocator)> {
        self.moved.borrow().clone()
    }
    /// The dependents the safety net has added, by pop, in pop order (empty when it is off or nothing was needed).
    #[must_use]
    pub fn raised(&self) -> Vec<(PopLocator, u64)> {
        self.raised
            .borrow()
            .as_ref()
            .map(|counts| counts.iter().map(|(pop, n)| (pop.clone(), *n)).collect())
            .unwrap_or_default()
    }
}

impl Populations for Ledger<'_> {
    fn nutrient_status(&self, locator: &PopLocator, nutrient: usize) -> Option<i64> {
        self.with_pop(locator, |pop| {
            (nutrient < 6).then(|| pop.consumption.nutrients.millionths(nutrient))
        })
        .flatten()
    }
    fn food_energy_rules(&self) -> ck_economy::food_energy::FoodEnergyRules {
        self.economy_rules.map_or_else(
            ck_economy::food_energy::FoodEnergyRules::default,
            |(rules, _)| rules.food_energy.clone(),
        )
    }
    fn body_rules(&self) -> ck_economy::body::BodyRules {
        self.economy_rules
            .map_or_else(ck_economy::body::BodyRules::default, |(rules, _)| {
                rules.body.clone()
            })
    }
    fn has_cells(&self) -> bool {
        self.raised.borrow().is_none()
    }
    fn anonymous_cells(
        &self,
        locator: &PopLocator,
        named: &ck_economy::population::Population,
    ) -> Result<Option<ck_economy::population::Population>, Error> {
        if self.raised.borrow().is_some() {
            return Ok(None);
        }
        let economy = self.economy.borrow();
        let place = economy
            .places
            .iter()
            .find(|place| place.id == locator.place)
            .ok_or(Error::MissingPop)?;
        let index = locator.slot as usize;
        let pop = place.pops.get(index).ok_or(Error::MissingPop)?;
        place
            .trade
            .anonymous_at_home(index, &pop.cells, named)
            .map(Some)
            .ok_or(Error::Lifecycle)
    }
    fn age_person(
        &self,
        locator: &PopLocator,
        from: ck_economy::population::PersonCell,
        to: ck_economy::population::PersonCell,
    ) -> Result<(), Error> {
        self.economy
            .borrow_mut()
            .age_character_head(&locator.place, locator.slot as usize, from, to)
            .map_err(|_| Error::MissingPop)
    }
    fn target_name(&self, kind: &str, key: &str) -> Option<String> {
        if kind == "place"
            && let Some(name) = self.place_names.and_then(|names| names.get(key))
        {
            return Some(name.clone());
        }
        Populations::target_name(&**self.economy.borrow(), kind, key)
    }
    fn heads(&self, locator: &PopLocator) -> Option<u64> {
        self.with_pop(locator, |p| p.workers.checked_add(p.dependents))
            .flatten()
    }
    fn culture(&self, locator: &PopLocator) -> Option<String> {
        self.with_pop(locator, |p| p.culture.clone())
    }
    fn kind(&self, locator: &PopLocator) -> Option<String> {
        self.with_pop(locator, |p| p.kind.clone())
    }
    fn luxuries_pm(&self, locator: &PopLocator) -> Option<u16> {
        self.with_pop(locator, |p| p.consumption.luxuries_pm)
    }
    fn religion(&self, locator: &PopLocator) -> Option<String> {
        self.with_pop(locator, |p| p.religion.clone())
    }
    fn protein_record_upm(&self, locator: &PopLocator) -> Option<i64> {
        self.with_pop(locator, |pop| pop.cell_weights.childhood.protein_upm())
    }
    fn food_part_pm(&self, locator: &PopLocator) -> Option<u16> {
        self.with_pop(locator, |pop| {
            if pop.consumption.sustainability.is_some() {
                pop.consumption.food_part_pm
            } else {
                1000
            }
        })
    }
    fn necessities_pm(&self, locator: &PopLocator) -> Option<u16> {
        self.with_pop(locator, |p| p.consumption.necessities_pm)
    }
    fn genetics(&self, locator: &PopLocator) -> Option<PopGenetics> {
        self.with_pop(locator, |p| p.genetics.clone())
    }
    fn event_facts(
        &self,
        rules: &ck_economy::events::EventRules,
        locator: &PopLocator,
    ) -> Result<events::PopFacts, Error> {
        self.with_pop(locator, |p| {
            Ok(events::PopFacts {
                kind: p.kind.clone(),
                group: rules
                    .culture_group
                    .get(&p.culture)
                    .ok_or(Error::Culture)?
                    .clone(),
                luxuries_pm: i64::from(p.consumption.luxuries_pm),
            })
        })
        .ok_or(Error::Pop)?
    }
    fn all_pops(&self) -> Vec<(PopLocator, String, String)> {
        Populations::all_pops(&**self.economy.borrow())
    }
    fn raised_at_start(&self) -> Vec<(PopLocator, u64)> {
        self.raised()
    }
    fn add_births(&self, locator: &PopLocator, count: u64) -> Result<(), Error> {
        self.economy
            .borrow_mut()
            .add_character_births(&locator.place, locator.slot as usize, count)
            .map_err(|_| Error::MissingPop)
    }
    fn add_birth_people(
        &self,
        locator: &PopLocator,
        people: &[ck_economy::population::PersonCell],
    ) -> Result<(), Error> {
        if self.raised.borrow().is_some() {
            return self.add_births(
                locator,
                u64::try_from(people.len()).map_err(|_| Error::Lifecycle)?,
            );
        }
        self.economy
            .borrow_mut()
            .add_character_births_named(&locator.place, locator.slot as usize, people)
            .map_err(|_| Error::MissingPop)
    }
    fn add_named_delivery(
        &self,
        locator: &PopLocator,
        people: &[ck_economy::population::PersonCell],
        stillborn: &[ck_economy::population::Sex],
    ) -> Result<(), Error> {
        self.economy
            .borrow_mut()
            .add_character_delivery_named(&locator.place, locator.slot as usize, people, stillborn)
            .map_err(|_| Error::MissingPop)
    }
    fn make_room(&self, locator: &PopLocator) -> Result<bool, Error> {
        let mut raised = self.raised.borrow_mut();
        let Some(counts) = raised.as_mut() else {
            return Ok(false);
        };
        self.economy
            .borrow_mut()
            .add_start_dependent(&locator.place, locator.slot as usize)
            .map_err(|_| Error::MissingPop)?;
        *counts.entry(locator.clone()).or_default() += 1;
        Ok(true)
    }
    fn remove_head(&self, locator: &PopLocator, minor: bool) -> Result<HeadUndo, Error> {
        self.economy
            .borrow_mut()
            .remove_character_head(&locator.place, locator.slot as usize, minor)
            .map_err(|_| Error::MissingPop)
    }
    fn remove_head_person(
        &self,
        locator: &PopLocator,
        minor: bool,
        person: ck_economy::population::PersonCell,
        cause: &str,
    ) -> Result<HeadUndo, Error> {
        if self.raised.borrow().is_none() {
            let mut economy = self.economy.borrow_mut();
            let (place, slot) = (locator.place.as_str(), locator.slot as usize);
            // With the economy's rules a pop's last death ends its waiting trade jobs into its estate.
            let result = if let Some((rules, _)) = self.economy_rules {
                economy.remove_character_head_named_with_rules(place, slot, person, cause, rules)
            } else {
                economy.remove_character_head_named(place, slot, person, cause)
            };
            return result.map_err(|_| Error::MissingPop);
        }
        let (rules, _) = self.economy_rules.ok_or(Error::Lifecycle)?;
        self.economy
            .borrow_mut()
            .remove_character_head_provisional(
                &locator.place,
                locator.slot as usize,
                minor,
                person,
                rules,
            )
            .map_err(|_| Error::MissingPop)
    }
    fn restore_head(&self, undo: &HeadUndo) {
        self.economy.borrow_mut().restore_character_head(undo);
    }
    fn distance_m(&self, a: &PopLocator, b: &PopLocator) -> Option<u64> {
        if a.place == b.place {
            return (self.heads(a).is_some() && self.heads(b).is_some()).then_some(0);
        }
        let heads = |locator: &PopLocator| self.heads(locator);
        heads(a)?;
        heads(b)?;
        self.nearby?
            .get(&a.place)?
            .iter()
            .find(|place| place.id == b.place)
            .map(|place| u64::from(place.distance_m))
    }
    fn move_head(
        &self,
        from: &PopLocator,
        to: &PopLocator,
        minor: bool,
    ) -> Result<MoveUndo, Error> {
        let mut economy = self.economy.borrow_mut();
        let from_slot = (from.place.as_str(), from.slot as usize);
        let to_slot = (to.place.as_str(), to.slot as usize);
        // With the economy's rules the pop's body and stores are settled with the head (CK-538 rule 11).
        let undo = if let Some((rules, assets)) = self.economy_rules {
            economy.move_character_head_with_rules(from_slot, to_slot, minor, rules, assets)
        } else {
            economy.move_character_head(from_slot, to_slot, minor)
        }
        .map_err(|_| Error::MissingPop)?;
        drop(economy);
        if self.raised.borrow().is_some() {
            self.moved.borrow_mut().push((from.clone(), to.clone()));
        }
        Ok(undo)
    }
    fn move_head_person(
        &self,
        from: &PopLocator,
        to: &PopLocator,
        minor: bool,
        person: ck_economy::population::PersonCell,
    ) -> Result<MoveUndo, Error> {
        if self.raised.borrow().is_none() {
            let mut economy = self.economy.borrow_mut();
            let result = if let Some((rules, assets)) = self.economy_rules {
                economy.move_character_head_named_with_rules(
                    (&from.place, from.slot as usize),
                    (&to.place, to.slot as usize),
                    person,
                    rules,
                    assets,
                )
            } else {
                economy.move_character_head_named(
                    (&from.place, from.slot as usize),
                    (&to.place, to.slot as usize),
                    person,
                )
            };
            return result.map_err(|_| Error::MissingPop);
        }
        let (rules, assets) = self.economy_rules.ok_or(Error::Lifecycle)?;
        let undo = self
            .economy
            .borrow_mut()
            .move_character_head_provisional(
                (&from.place, from.slot as usize),
                (&to.place, to.slot as usize),
                minor,
                person,
                rules,
                assets,
            )
            .map_err(|_| Error::MissingPop)?;
        self.moved.borrow_mut().push((from.clone(), to.clone()));
        Ok(undo)
    }
    fn restore_move(&self, undo: &MoveUndo) {
        self.economy.borrow_mut().restore_character_move(undo);
        if self.raised.borrow().is_some() {
            self.moved.borrow_mut().pop();
        }
    }
}

/// A bare head-count function knows no cultures, so a character cannot be created into its pops.
impl<F: Fn(&PopLocator) -> Option<u64>> Populations for F {
    fn heads(&self, locator: &PopLocator) -> Option<u64> {
        self(locator)
    }
    fn culture(&self, _locator: &PopLocator) -> Option<String> {
        None
    }
    /// A bare head-count function knows no places: only pops of one place are a known distance apart.
    fn distance_m(&self, a: &PopLocator, b: &PopLocator) -> Option<u64> {
        (a.place == b.place && self(a).is_some() && self(b).is_some()).then_some(0)
    }
    /// A bare head-count function cannot change a pop: a head cannot be moved through it, so the move is refused.
    fn move_head(
        &self,
        _from: &PopLocator,
        _to: &PopLocator,
        _minor: bool,
    ) -> Result<MoveUndo, Error> {
        Err(Error::Lifecycle)
    }
    fn restore_move(&self, _undo: &MoveUndo) {}
}

impl Canonical for PopLocator {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.place.encode(out)?;
        self.slot.encode(out)
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            place: String::decode(r)?,
            slot: u32::decode(r)?,
        })
    }
}

/// The genetic state of the pop at `locator` in an economy.
#[must_use]
pub fn pop_genetics<'a>(
    economy: &'a ck_economy::EconomyState,
    locator: &PopLocator,
) -> Option<&'a PopGenetics> {
    let place = economy
        .places
        .iter()
        .find(|place| place.id == locator.place)?;
    Some(&place.pops.get(locator.slot as usize)?.genetics)
}
