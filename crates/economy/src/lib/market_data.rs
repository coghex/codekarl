//! What is saved and shared of the markets: prices, orders and wants. What a market does with them is above this crate.

use std::collections::BTreeMap;

use ck_sim::{Canonical, CanonicalError, Reader};

use crate::{
    BuildingState, DataError, EconomyState, PlaceState, PopState, Rules, culture_goods,
    live_food_targets, missing_data, storehouse_physical_stock_checked, tier_target_units,
};

/// The saved price state of one market member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Price in thousandths of value.
    pub price_milli: u64,
    /// Price at the current month's opening, or base when entering later.
    pub month_opening_milli: u64,
    /// Saved price-drift remainder.
    pub drift_carry: i64,
    /// Consecutive days neither present nor wanted.
    pub absent_days: u16,
    /// Whether the good was present at the start of this economy day.
    pub present_today: bool,
}

impl Canonical for Entry {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.price_milli.encode(out)?;
        self.month_opening_milli.encode(out)?;
        self.drift_carry.encode(out)?;
        self.absent_days.encode(out)?;
        self.present_today.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            price_milli: u64::decode(input)?,
            month_opening_milli: u64::decode(input)?,
            drift_carry: i64::decode(input)?,
            absent_days: u16::decode(input)?,
            present_today: bool::decode(input)?,
        })
    }
}

/// Only goods in this map have place-specific price state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Market(pub BTreeMap<u32, Entry>);

impl Canonical for Market {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.0.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self(BTreeMap::decode(input)?))
    }
}

impl Market {
    /// Enter a good at its base price if absent, preserving existing state otherwise.
    pub fn enter(&mut self, good: u32, base_milli: u64) {
        self.0.entry(good).or_insert(Entry {
            price_milli: base_milli,
            month_opening_milli: base_milli,
            drift_carry: 0,
            absent_days: 0,
            present_today: false,
        });
    }

    /// Price only if the good is a current member.
    #[must_use]
    #[inline]
    pub fn price(&self, good: u32) -> Option<u64> {
        self.0.get(&good).map(|entry| entry.price_milli)
    }

    /// Rebuild the day's sparse presence snapshot in rules order.
    #[must_use]
    pub fn day_presence(&self, goods: usize) -> Option<Vec<bool>> {
        let mut present = vec![false; goods];
        for (&good, entry) in &self.0 {
            *present.get_mut(usize::try_from(good).ok()?)? = entry.present_today;
        }
        Some(present)
    }
}

/// Presence and functional demand known from a resident place before adding visitors and tastes.
/// Returns `None` for inconsistent saved dimensions or references.
#[must_use]
pub(crate) fn resident_signals(
    rules: &Rules,
    place: &PlaceState,
) -> Option<(Vec<bool>, Vec<bool>)> {
    resident_signals_with_estates(rules, place, &crate::contracts::ContractBook::default())
}

/// The same with the herds as the contracts of the estate in `book` leave them. Returns `None` for inconsistent saved data.
#[expect(
    clippy::too_many_lines,
    reason = "The market signal reads goods and the estate-aware herd view together."
)]
pub fn resident_signals_with_estates(
    rules: &Rules,
    place: &PlaceState,
    book: &crate::contracts::ContractBook,
) -> Option<(Vec<bool>, Vec<bool>)> {
    let count = rules.goods.len();
    let mut present = vec![false; count];
    let mut wanted = vec![false; count];
    let index = |id: &str| rules.goods.iter().position(|good| good.id == id);
    let mut add_stock = |stock: &[u64]| -> Option<()> {
        if stock.len() != count {
            return None;
        }
        for (out, units) in present.iter_mut().zip(stock) {
            *out |= *units > 0;
        }
        Some(())
    };
    for pop in &place.pops {
        add_stock(&pop.stock)?;
    }
    let locks = crate::contracts::PlaceEstateLocks::snapshot(place, book)?;
    let status = crate::status::herd_plan(rules, place, book, Some(&locks))?;
    let locked = !locks.is_empty();
    if locked {
        locks.validate_against(place, rules)?;
    }
    for building in &place.buildings {
        add_stock(&building.stock)?;
        if let Some(accounts) = &building.storehouse_accounts {
            add_stock(&accounts.communal)?;
            for account in &accounts.pops {
                add_stock(account)?;
            }
        }
    }
    for pop in &place.pops {
        if !pop.consumption.pantry_kcal.is_empty() && pop.consumption.pantry_kcal.len() != count {
            return None;
        }
        for (slot, kcal) in present.iter_mut().zip(&pop.consumption.pantry_kcal) {
            *slot |= *kcal > 0;
        }
    }
    if !place.pops.is_empty() {
        for (out, good) in wanted.iter_mut().zip(&rules.goods) {
            *out |= good.category_supplied("fuel", 1) > 0 || good.clothing_person_days > 0;
        }
    }
    for (building_index, building) in place.buildings.iter().enumerate() {
        let definition = rules
            .buildings
            .iter()
            .find(|kind| kind.id == building.kind)?;
        for animal in definition.herds.keys() {
            wanted[index(animal)?] = true;
        }
        // Only the herds are read, so a building without any is as good as its view.
        let available = if locked && building.herds.iter().any(|&heads| heads > 0) {
            locks.building_supply_view_unchecked(place, building_index, rules)?
        } else {
            std::borrow::Cow::Borrowed(building)
        };
        for (species_index, (species, (offered, _))) in rules
            .herd_species
            .iter()
            .zip(crate::herd_levels(rules, &available).ok()?)
            .enumerate()
        {
            let heads = available.herds.get(species_index).copied().unwrap_or(0);
            if offered.min(heads.saturating_sub(status.reserve[building_index][species_index])) > 0
            {
                present[index(&species.animal)?] = true;
            }
        }
        for (method_index, method) in definition.methods.iter().enumerate() {
            for recipe in &method.recipes {
                // Work to order asks for its grain when it is planned (CK-877).
                if method.made_to_order.is_none()
                    && let crate::RecipeInput::Good(id) = &recipe.input
                {
                    wanted[index(id)?] = true;
                }
            }
            if building
                .method_levels
                .get(method_index)
                .copied()
                .unwrap_or(0)
                == 0
            {
                continue;
            }
            for id in method.annual_output.keys() {
                present[index(id)?] = true;
            }
            for recipe in &method.recipes {
                for id in recipe.outputs_milli.keys() {
                    present[index(id)?] = true;
                }
            }
        }
    }
    for job in &place.trade.jobs {
        if job.need_goods.len() != count
            || job.stock.len() != count
            || job.need_animals.len() != rules.herd_species.len()
            || job.animals.len() != rules.herd_species.len()
        {
            return None;
        }
        for (good, out) in wanted.iter_mut().enumerate() {
            *out |= job.lack(good) > 0;
        }
        for (i, species) in rules.herd_species.iter().enumerate() {
            let good = index(&species.animal)?;
            wanted[good] |= job.animal_lack(i) > 0;
            present[good] |= job.given_up.is_some() && job.animals[i] > 0;
        }
    }
    Some((present, wanted))
}

/// Add the cargo and wishes of the visitors in the noon exchange book for a destination.
/// Visitors' own offers and bids are membership signals, not resident price-step orders.
#[must_use]
pub fn visitor_signals(
    state: &EconomyState,
    destination: usize,
    now: u64,
    present: &mut [bool],
    wanted: &mut [bool],
) -> Option<()> {
    if destination >= state.places.len() || present.len() != wanted.len() {
        return None;
    }
    let mut add_present = vec![false; present.len()];
    let mut add_wanted = vec![false; wanted.len()];
    for home in &state.places {
        for visit in &home.trade.expeditions {
            if visit.phase != crate::Phase::Waiting
                || visit.traded
                || visit.arrived.is_none_or(|hour| hour >= now)
                || usize::try_from(visit.plan.destination).ok()? != destination
            {
                continue;
            }
            if visit.cargo.len() != present.len()
                || visit.plan.wanted.len() != wanted.len()
                || visit.received.len() != wanted.len()
            {
                return None;
            }
            for (slot, &amount) in add_present.iter_mut().zip(&visit.cargo) {
                *slot |= amount > 0;
            }
            for ((slot, &amount), &received) in add_wanted
                .iter_mut()
                .zip(&visit.plan.wanted)
                .zip(&visit.received)
            {
                *slot |= amount > received;
            }
        }
    }
    for (slot, value) in present.iter_mut().zip(add_present) {
        *slot |= value;
    }
    for (slot, value) in wanted.iter_mut().zip(add_wanted) {
        *slot |= value;
    }
    Some(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
/// One pop's buy and sell orders from the latest daily price step, saved for display (CK-473 rule 25).
/// The simulation never reads these back; the noon market recomputes its own orders fresh.
pub struct PopMarketOrders {
    /// Funded buy units by good, in rules order.
    pub buy_orders: Vec<u128>,
    /// Offered sell units by good, in rules order (personal + owner parts of building sells).
    pub sell_orders: Vec<u128>,
}

impl Canonical for PopMarketOrders {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.buy_orders.encode(out)?;
        self.sell_orders.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            buy_orders: Vec::<u128>::decode(input)?,
            sell_orders: Vec::<u128>::decode(input)?,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
/// Orders used by a place's latest daily price step; cached for display, never canonicalized.
pub struct DailyMarketOrders {
    /// Units bought by local pops and buildings, in rules good order.
    pub buy_units: Vec<u128>,
    /// Units offered by local pops and buildings, in rules good order.
    pub sell_units: Vec<u128>,
    /// Funded status portions from this market read, indexed by pop, building and species.
    pub status_rows: Vec<StatusOrder>,
    /// Whether each pop had room for cattle and horses at this read.
    pub status_room: Vec<[bool; 2]>,
    /// Whether each pop still needed cattle and horses at this read.
    pub status_unmet: Vec<[bool; 2]>,
}

/// A funded status herd order, kept only for the current session's display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusOrder {
    /// Owner paying for this part.
    pub pop: usize,
    /// Building that will receive the animals.
    pub building: usize,
    /// Herd species in rules order.
    pub species: usize,
    /// Whole funded heads in the status part.
    pub heads: u64,
}

pub(crate) fn live_food_target_units(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    good_index: usize,
) -> Result<u128, DataError> {
    live_food_targets(rules, place, pop_index)?
        .get(good_index)
        .copied()
        .ok_or_else(|| missing_data("market.good".into(), "unknown good"))
}

/// How much of a good a home wants to hold.
///
/// # Errors
/// Returns an error for an inconsistent place.
pub fn live_pop_target_units(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    good_index: usize,
) -> Result<u128, DataError> {
    let food = live_food_target_units(rules, place, pop_index, good_index)?;
    let short_of_food = crate::food_plan::short_of_food(rules, place, place, pop_index)?;
    pop_target_from_food(
        rules,
        &place.pops[pop_index],
        good_index,
        food,
        short_of_food,
    )
}

/// Cultural tastes and actual goods present at one price or exchange snapshot.
pub struct TasteSnapshot<'a> {
    /// What each culture knows and likes of the goods.
    pub cultures: &'a BTreeMap<String, Vec<culture_goods::CultureGood>>,
    /// Whether the place has each good.
    pub present: &'a [bool],
    /// The place's latitude, for the sun on its homes. None in the opening's market, which does not ask what a body lacks (CK-799).
    pub latitude_e4: Option<i32>,
}

/// What a pop has of a good, at home and in storehouses.
///
/// # Errors
/// Returns an error for a pop or good outside the place.
pub fn pop_market_holding(
    place: &PlaceState,
    pop_index: usize,
    good_index: usize,
) -> Result<u128, DataError> {
    let pop = place
        .pops
        .get(pop_index)
        .ok_or_else(|| missing_data("market.pop".to_owned(), "pop index is outside place"))?;
    let mut holding =
        u128::from(*pop.stock.get(good_index).ok_or_else(|| {
            missing_data("market.pop.stock".to_owned(), "good dimension mismatch")
        })?);
    for building in &place.buildings {
        if let Some(accounts) = &building.storehouse_accounts {
            let account = accounts.pops.get(pop_index).ok_or_else(|| {
                missing_data(
                    format!("places.{}.storehouse.accounts", place.id),
                    "pop account dimension mismatch",
                )
            })?;
            let amount = account.get(good_index).ok_or_else(|| {
                missing_data(
                    "market.storehouse.account".to_owned(),
                    "good dimension mismatch",
                )
            })?;
            holding = holding.checked_add(u128::from(*amount)).ok_or_else(|| {
                missing_data("market.pop.holding".to_owned(), "holding sum overflow")
            })?;
        }
    }
    Ok(holding)
}

pub(crate) fn building_market_holding(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    good_index: usize,
) -> Result<u128, DataError> {
    if let Some(accounts) = &building.storehouse_accounts {
        if accounts.communal.len() != rules.goods.len()
            || accounts
                .pops
                .iter()
                .any(|account| account.len() != rules.goods.len())
            || storehouse_physical_stock_checked(rules, accounts)? != building.stock
        {
            return Err(missing_data(
                format!("places.{}.storehouse", place.id),
                "storehouse physical stock differs from its accounts",
            ));
        }
        return Ok(u128::from(*accounts.communal.get(good_index).ok_or_else(
            || {
                missing_data(
                    "market.storehouse.communal".to_owned(),
                    "good dimension mismatch",
                )
            },
        )?));
    }
    Ok(u128::from(*building.stock.get(good_index).ok_or_else(
        || {
            missing_data(
                "market.building.stock".to_owned(),
                "good dimension mismatch",
            )
        },
    )?))
}

/// What a pop wishes to hold of a good: the largest of its `food` target, its comforts and, unless it is short of food, a year of
/// table salt.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn pop_target_from_food(
    rules: &Rules,
    pop: &PopState,
    good_index: usize,
    food: u128,
    short_of_food: bool,
) -> Result<u128, DataError> {
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(|| missing_data("market.pop.size".into(), "population overflow"))?;
    let comfort = tier_target_units(rules, &pop.kind, people, good_index, 1)?
        .max(tier_target_units(rules, &pop.kind, people, good_index, 2)?);
    let salt = if short_of_food {
        0
    } else {
        crate::food_energy::table_salt_for_a_year(&rules.goods[good_index], people)
    };
    Ok(food.max(comfort).max(salt))
}

/// What a wish is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    /// A good that the home keeps, by its index.
    Household(usize),
    /// A food that the home buys before the rest of its second step, for what its body is short of (CK-799). Rows of one rank are equal.
    Mend {
        /// The food.
        good: usize,
        /// Its rank: the lowest comes first.
        rank: usize,
    },
    /// Heat against the cold.
    Fuel,
    /// Heat of an extra fire.
    ComfortFuel,
    /// Clothing.
    Clothing,
    /// Animals for a building's herd.
    Herd {
        /// The building.
        building: usize,
        /// The species in rules order.
        species: usize,
        /// The live animal good.
        good: usize,
    },
    /// Materials for a building.
    BuildingInput {
        /// The building.
        building: usize,
        /// The material.
        good: usize,
    },
    /// What a trade job lacks.
    Job {
        /// The job's place in the list of jobs.
        job: usize,
        /// The good, or the live animal good of a species.
        good: usize,
        /// The species, where animals are wanted.
        species: Option<usize>,
    },
}

impl Destination {
    /// Whether it is an ordinary want of the household, for its own stock.
    #[must_use]
    #[inline]
    pub fn is_kept_at_home(self) -> bool {
        matches!(self, Self::Household(_) | Self::Mend { .. })
    }
}

/// One line of the list of what a pop wants today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want {
    /// The step of the list that it belongs to.
    pub tier: usize,
    /// The units wanted.
    pub units: u128,
    /// What they cost, in thousandths.
    pub value: u128,
    /// The units that the money pays for.
    pub funded: u128,
    /// What those units cost, in thousandths.
    pub funded_value: u128,
    /// What it is for.
    pub destination: Destination,
}

/// Rebuild dense price caches after decoding sparse markets, using rules for absent goods.
///
/// # Errors
/// Rejects a missing good, invalid saved price or carry, and overflow in base prices.
pub fn rehydrate_market_prices(rules: &Rules, state: &mut EconomyState) -> Result<(), DataError> {
    let base = rules
        .goods
        .iter()
        .map(|good| good.base_price.checked_mul(1000))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| missing_data("market.price".into(), "base price overflow"))?;
    let mut rebuilt = Vec::with_capacity(state.places.len());
    for place in &state.places {
        let mut prices = base.clone();
        let mut opening = base.clone();
        let mut carries = vec![0_i64; base.len()];
        for (&good, entry) in &place.market.0 {
            let index = usize::try_from(good)
                .map_err(|_| missing_data("market.good".into(), "index overflow"))?;
            let definition = rules
                .goods
                .get(index)
                .ok_or_else(|| missing_data("market.good".into(), "unknown saved good"))?;
            let maximum = definition
                .base_price
                .checked_mul(5000)
                .ok_or_else(|| missing_data("market.price".into(), "price clamp overflow"))?;
            if entry.price_milli == 0
                || entry.price_milli > maximum
                || entry.month_opening_milli == 0
                || entry.month_opening_milli > maximum
                || entry.drift_carry.unsigned_abs() >= 1000
                || entry.absent_days >= rules.goods_foundation.expiry_days
            {
                return Err(missing_data(
                    format!("places.{}.market.{}", place.id, definition.id),
                    "invalid saved market state",
                ));
            }
            prices[index] = entry.price_milli;
            opening[index] = entry.month_opening_milli;
            carries[index] = entry.drift_carry;
        }
        rebuilt.push((prices, opening, carries));
    }
    for (place, (prices, opening, carries)) in state.places.iter_mut().zip(rebuilt) {
        place.prices_milli = prices;
        place.month_opening_prices_milli = opening;
        place.price_drift_carries = carries;
    }
    Ok(())
}
