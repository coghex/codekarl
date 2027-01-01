//! Sparse per-place goods markets, in canonical good order.
use rayon::prelude::*;

use ck_sim::{Canonical, CanonicalError, Reader};
use std::collections::BTreeMap;

/// Presence and functional demand known from a resident place before adding visitors and tastes.
/// Returns `None` for inconsistent saved dimensions or references.
#[must_use]
pub fn resident_signals(
    rules: &crate::Rules,
    place: &crate::PlaceState,
) -> Option<(Vec<bool>, Vec<bool>)> {
    resident_signals_with_estates(rules, place, &crate::contracts::ContractBook::default())
}

#[expect(
    clippy::too_many_lines,
    reason = "The market signal reads goods and the estate-aware herd view together."
)]
fn resident_signals_with_estates(
    rules: &crate::Rules,
    place: &crate::PlaceState,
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
    state: &crate::EconomyState,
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

/// Add each pop's known profile goods and present unknown profile goods under trial.
#[must_use]
pub fn taste_signals(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    cultures: &BTreeMap<String, Vec<crate::culture_goods::CultureGood>>,
    present: &[bool],
    wanted: &mut [bool],
) -> Option<()> {
    if present.len() != rules.goods.len() || wanted.len() != rules.goods.len() {
        return None;
    }
    let mut added = vec![false; wanted.len()];
    for pop in &place.pops {
        let culture = cultures.get(&pop.culture)?;
        if culture.len() != rules.goods.len() {
            return None;
        }
        let diet = rules.diet_profiles.get(&pop.kind)?;
        let tiers = rules.comfort_profiles.get(&pop.kind)?;
        let knowledge = culture
            .iter()
            .zip(present)
            .map(|(good, &present)| crate::diet_classes::Knowledge {
                known: good.known,
                present,
                factor_pm: good.factor_pm,
            })
            .collect::<Vec<_>>();
        let weights = crate::diet_classes::profile_weights(rules, diet)?;
        let food = crate::diet_classes::wanted_members(
            &weights,
            &knowledge,
            rules.goods_foundation.trial_pm,
        )?;
        for (slot, wanted) in added.iter_mut().zip(food) {
            *slot |= wanted;
        }
        for id in tiers.values().flat_map(|tier| tier.keys()) {
            let Some(index) = rules.goods.iter().position(|good| good.id == *id) else {
                // Of a class every member the culture knows is wanted, and none is under trial (CK-729).
                for ((slot, good), entry) in added.iter_mut().zip(&rules.goods).zip(culture) {
                    *slot |= entry.known && good.category_supplied(id, 1) > 0;
                }
                continue;
            };
            added[index] |=
                culture[index].known || (rules.goods_foundation.trial_pm > 0 && present[index]);
        }
    }
    for (slot, value) in wanted.iter_mut().zip(added) {
        *slot |= value;
    }
    Some(())
}

/// Set all places' daily membership from one immutable world snapshot.
/// On invalid data no market is changed.
#[must_use]
pub fn advance_markets(
    rules: &crate::Rules,
    state: &crate::EconomyState,
    markets: &mut [Market],
    now: u64,
) -> Option<()> {
    snapshot_markets(rules, state, markets, now, true)
}

/// Initialize opening membership without treating a price iteration as a day.
pub(crate) fn opening_markets(
    rules: &crate::Rules,
    state: &crate::EconomyState,
    markets: &mut [Market],
    now: u64,
) -> Option<()> {
    snapshot_markets(rules, state, markets, now, false)
}

/// Prepare the opening market's own visitor presence without aging prices or absences.
pub(crate) fn opening_trade_presence(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    now: u64,
) -> Option<()> {
    let base = rules
        .goods
        .iter()
        .map(|good| good.base_price.checked_mul(1000))
        .collect::<Option<Vec<_>>>()?;
    let mut markets: Vec<_> = state
        .places
        .iter()
        .map(|place| place.market.clone())
        .collect();
    for (index, (place, market)) in state.places.iter().zip(&mut markets).enumerate() {
        let (mut present, mut wanted) =
            resident_signals_with_estates(rules, place, &state.contracts)?;
        visitor_signals(state, index, now, &mut present, &mut wanted)?;
        for (good, (&has, &price)) in present.iter().zip(&base).enumerate() {
            let key = u32::try_from(good).ok()?;
            if has {
                market.enter(key, price);
            }
            if let Some(entry) = market.0.get_mut(&key) {
                entry.present_today = has;
            }
        }
    }
    for (place, market) in state.places.iter_mut().zip(markets) {
        place.market = market;
    }
    Some(())
}

fn snapshot_markets(
    rules: &crate::Rules,
    state: &crate::EconomyState,
    markets: &mut [Market],
    now: u64,
    age: bool,
) -> Option<()> {
    if markets.len() != state.places.len() {
        return None;
    }
    let base = rules
        .goods
        .iter()
        .map(|good| good.base_price.checked_mul(1000))
        .collect::<Option<Vec<_>>>()?;
    let mut next = markets.to_vec();
    let results: Vec<Option<()>> = state
        .places
        .par_iter()
        .zip(next.par_iter_mut())
        .enumerate()
        .map(|(index, (place, market))| {
            let (mut present, mut wanted) =
                resident_signals_with_estates(rules, place, &state.contracts)?;
            visitor_signals(state, index, now, &mut present, &mut wanted)?;
            taste_signals(rules, place, &state.culture_goods, &present, &mut wanted)?;
            if age {
                market.snapshot(&present, &wanted, &base, rules.goods_foundation.expiry_days)
            } else {
                market.opening_snapshot(&present, &wanted, &base)
            }
        })
        .collect();
    for result in results {
        result?;
    }
    markets.clone_from_slice(&next);
    Some(())
}

/// Admit newly present goods after the price step, without aging any member twice.
#[must_use]
pub fn admit_present(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    now: u64,
) -> Option<()> {
    let base = rules
        .goods
        .iter()
        .map(|good| good.base_price.checked_mul(1000))
        .collect::<Option<Vec<_>>>()?;
    let mut markets: Vec<_> = state
        .places
        .iter()
        .map(|place| place.market.clone())
        .collect();
    let results: Vec<Option<()>> = state
        .places
        .par_iter()
        .zip(markets.par_iter_mut())
        .enumerate()
        .map(|(index, (place, market))| {
            let (mut present, mut wanted) =
                resident_signals_with_estates(rules, place, &state.contracts)?;
            visitor_signals(state, index, now, &mut present, &mut wanted)?;
            market.enter_present(&present, &base)
        })
        .collect();
    for result in results {
        result?;
    }
    for (place, market) in state.places.iter_mut().zip(markets) {
        place.market = market;
    }
    Some(())
}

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
    fn opening_snapshot(&mut self, present: &[bool], wanted: &[bool], base: &[u64]) -> Option<()> {
        if present.len() != wanted.len() || present.len() != base.len() {
            return None;
        }
        if self
            .0
            .keys()
            .any(|good| usize::try_from(*good).map_or(true, |i| i >= present.len()))
        {
            return None;
        }
        let mut next = self.clone();
        for (index, ((&has, &wants), &price)) in present.iter().zip(wanted).zip(base).enumerate() {
            let good = u32::try_from(index).ok()?;
            if has || wants {
                next.enter(good, price);
                next.0.get_mut(&good)?.absent_days = 0;
            }
            if let Some(entry) = next.0.get_mut(&good) {
                entry.present_today = has;
            }
        }
        *self = next;
        Some(())
    }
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
    /// Admit goods that became present after today's price step, at base when new.
    /// Existing members retain their prices and their absence is cleared.
    #[must_use]
    pub fn enter_present(&mut self, present: &[bool], base_milli: &[u64]) -> Option<()> {
        if present.len() != base_milli.len() {
            return None;
        }
        let mut next = self.clone();
        for (index, (&has, &base)) in present.iter().zip(base_milli).enumerate() {
            if has {
                let good = u32::try_from(index).ok()?;
                next.enter(good, base);
                next.0.get_mut(&good)?.absent_days = 0;
            }
        }
        *self = next;
        Some(())
    }
    /// Price only if the good is a current member.
    #[must_use]
    pub fn price(&self, good: u32) -> Option<u64> {
        self.0.get(&good).map(|entry| entry.price_milli)
    }
    /// Set membership at the day's snapshot, aging absences and dropping the 365th.
    /// Returns `None` for inconsistent good dimensions or arithmetic overflow.
    #[must_use]
    pub fn snapshot(
        &mut self,
        present: &[bool],
        wanted: &[bool],
        base_milli: &[u64],
        expiry_days: u16,
    ) -> Option<()> {
        if present.len() != wanted.len() || present.len() != base_milli.len() || expiry_days == 0 {
            return None;
        }
        if self
            .0
            .keys()
            .any(|good| usize::try_from(*good).map_or(true, |index| index >= present.len()))
        {
            return None;
        }
        let mut next = self.clone();
        for (index, ((has, wants), base)) in present.iter().zip(wanted).zip(base_milli).enumerate()
        {
            let good = u32::try_from(index).ok()?;
            if *has || *wants {
                next.enter(good, *base);
                let entry = next.0.get_mut(&good)?;
                entry.absent_days = 0;
                entry.present_today = *has;
            } else if let Some(entry) = next.0.get_mut(&good) {
                entry.present_today = false;
                entry.absent_days = entry.absent_days.checked_add(1)?;
                if entry.absent_days >= expiry_days {
                    next.0.remove(&good);
                }
            }
        }
        *self = next;
        Some(())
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

/// Move only current members' prices using resident orders; commit together on success.
///
/// # Errors
/// Returns an error when saved prices, arithmetic, or order dimensions are invalid.
pub fn step_prices(
    rules: &crate::Rules,
    market: &mut Market,
    orders: &crate::DailyMarketOrders,
) -> Result<(), crate::DataError> {
    let fail = || {
        crate::missing_data(
            "market.prices".into(),
            "invalid market prices or dimensions",
        )
    };
    if orders.buy_units.len() != rules.goods.len() || orders.sell_units.len() != rules.goods.len() {
        return Err(fail());
    }
    let mut next = market.clone();
    for (good_index, entry) in &mut next.0 {
        let index = usize::try_from(*good_index).map_err(|_| fail())?;
        let good = rules.goods.get(index).ok_or_else(fail)?;
        let maximum = good.base_price.checked_mul(5000).ok_or_else(fail)?;
        if entry.price_milli == 0 || entry.price_milli > maximum {
            return Err(fail());
        }
        let target = crate::daily_price_target(
            rules,
            good,
            entry.price_milli,
            orders.buy_units[index],
            orders.sell_units[index],
        )?;
        let value = i64::try_from(entry.price_milli).map_err(|_| fail())?;
        let target = i64::try_from(target).map_err(|_| fail())?;
        entry.price_milli = u64::try_from(crate::drift_value(
            value,
            target,
            100,
            1000,
            &mut entry.drift_carry,
            1,
            i64::try_from(maximum).unwrap_or(i64::MAX),
        )?)
        .map_err(|_| fail())?;
    }
    *market = next;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ck477_opening_snapshot_preserves_absence_and_existing_prices() {
        let mut market = Market::default();
        market.enter(0, 1_000);
        let existing = market.0.get_mut(&0).unwrap();
        existing.price_milli = 1_234;
        existing.drift_carry = 47;
        existing.absent_days = 8;
        market
            .opening_snapshot(&[false, true], &[false, true], &[1_000, 2_000])
            .unwrap();
        assert_eq!(market.0[&0].price_milli, 1_234);
        assert_eq!(market.0[&0].drift_carry, 47);
        assert_eq!(market.0[&0].absent_days, 8);
        assert!(!market.0[&0].present_today);
        assert_eq!(market.0[&1].price_milli, 2_000);
        assert_eq!(market.0[&1].absent_days, 0);
        assert!(market.0[&1].present_today);
    }

    #[test]
    fn day_presence_survives_reload_and_late_arrivals_wait_for_the_next_snapshot() {
        let mut market = Market::default();
        market.snapshot(&[false], &[true], &[1000], 365).unwrap();
        market.enter_present(&[true], &[1000]).unwrap();
        assert_eq!(market.day_presence(1).unwrap(), [false]);
        let mut loaded = Market::from_bytes(&market.to_bytes().unwrap()).unwrap();
        assert_eq!(loaded.day_presence(1).unwrap(), [false]);
        loaded.snapshot(&[true], &[true], &[1000], 365).unwrap();
        assert_eq!(loaded.day_presence(1).unwrap(), [true]);
        loaded.enter_present(&[false], &[1000]).unwrap();
        assert_eq!(loaded.day_presence(1).unwrap(), [true]);
    }
    #[test]
    fn resident_stock_and_stockless_functional_demand_are_distinct() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        place.buildings.clear();
        place.pops[0].stock.fill(0);
        let oats = crate::fixtures::good(&rules, "oats");
        let wood = crate::fixtures::good(&rules, "hardwood");
        let peat = crate::fixtures::good(&rules, "peat");
        place.pops[0].stock[oats] = 1;
        let (present, wanted) = resident_signals(&rules, &place).unwrap();
        assert!(present[oats]);
        assert!(!present[wood] && !present[peat]);
        assert!(wanted[wood] && wanted[peat]);
        place.pops[0].stock[oats] = 0;
        place.pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
        place.pops[0].consumption.pantry_kcal[oats] = 1;
        assert!(resident_signals(&rules, &place).unwrap().0[oats]);
        place.pops[0].stock.pop();
        assert_eq!(resident_signals(&rules, &place), None);
    }
    #[test]
    fn a_placed_method_makes_its_product_present_before_output() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].stock.fill(0);
        place.buildings.clear();
        crate::fixtures::fishery(&rules, &mut place);
        let fish = crate::fixtures::good(&rules, "white_fish");
        assert_eq!(place.buildings[0].stock[fish], 0);
        let (present, _) = resident_signals(&rules, &place).unwrap();
        assert!(present[fish]);
    }
    #[test]
    fn a_waiting_job_wants_its_missing_horse_without_requiring_knowledge() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        place.buildings.clear();
        let horse = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "horses")
            .unwrap();
        let horse_good = crate::fixtures::good(&rules, "horses");
        let mut animals = vec![0; rules.herd_species.len()];
        animals[horse] = 1;
        place.trade.jobs.push(crate::Job {
            number: 1,
            pop: 0,
            kind: crate::JobKind::Build {
                vehicle: 0,
                trip: None,
                parts: Vec::new(),
            },
            made: 0,
            need_goods: vec![0; rules.goods.len()],
            need_animals: animals,
            stock: vec![0; rules.goods.len()],
            animals: vec![0; rules.herd_species.len()],
            fleece: BTreeMap::new(),
            conditions: crate::herd_condition::Conditions::default(),
            hands: None,
            given_up: None,
        });
        let (_, wanted) = resident_signals(&rules, &place).unwrap();
        assert!(wanted[horse_good]);
    }
    #[test]
    fn taste_wants_known_goods_and_trials_only_when_present() {
        let rules = crate::fixtures::rules();
        let place = crate::fixtures::place(&rules, 1);
        let oats = crate::fixtures::good(&rules, "oats");
        let fish = crate::fixtures::good(&rules, "white_fish");
        let mut values = vec![
            crate::culture_goods::CultureGood {
                known: false,
                factor_pm: 1000,
                used_year: 0,
                wanted_year: 0,
                arrival: None,
                comparison: None,
                skipped_year: None,
            };
            rules.goods.len()
        ];
        values[fish].known = true;
        let cultures = BTreeMap::from([(place.pops[0].culture.clone(), values)]);
        let mut present = vec![false; rules.goods.len()];
        let mut wanted = vec![false; rules.goods.len()];
        taste_signals(&rules, &place, &cultures, &present, &mut wanted).unwrap();
        assert!(wanted[fish]);
        assert!(!wanted[oats]);
        present[oats] = true;
        taste_signals(&rules, &place, &cultures, &present, &mut wanted).unwrap();
        assert!(wanted[oats]);
    }
    #[test]
    fn diet_class_wants_known_members_and_present_unknown_trials() {
        let mut rules = crate::fixtures::rules();
        let place = crate::fixtures::place(&rules, 1);
        rules.diet_profiles.insert(
            place.pops[0].kind.clone(),
            BTreeMap::from([("dairy".into(), 1000)]),
        );
        let cow = crate::fixtures::good(&rules, "cow_milk");
        let butter = crate::fixtures::good(&rules, "butter");
        let mut values = vec![
            crate::culture_goods::CultureGood {
                known: false,
                factor_pm: 1000,
                used_year: 0,
                wanted_year: 0,
                arrival: None,
                comparison: None,
                skipped_year: None,
            };
            rules.goods.len()
        ];
        values[cow].known = true;
        let cultures = BTreeMap::from([(place.pops[0].culture.clone(), values)]);
        let mut present = vec![false; rules.goods.len()];
        let mut wanted = vec![false; rules.goods.len()];
        taste_signals(&rules, &place, &cultures, &present, &mut wanted).unwrap();
        assert!(wanted[cow]);
        assert!(!wanted[butter]);
        present[butter] = true;
        taste_signals(&rules, &place, &cultures, &present, &mut wanted).unwrap();
        assert!(wanted[butter]);
    }
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The visitor's whole trip is written out."
    )]
    fn visitor_cargo_and_wishes_follow_noon_exchange_eligibility() {
        let rules = crate::fixtures::rules();
        let mut state = crate::fixtures::world(vec![
            crate::fixtures::place(&rules, 1),
            crate::fixtures::place(&rules, 1),
        ]);
        let plan = crate::expedition_tests::the_plan(&rules, 4, 4);
        let barley = crate::fixtures::good(&rules, "barley");
        let fish = crate::fixtures::good(&rules, "white_fish");
        state.places[0].trade.expeditions.push(crate::Expedition {
            number: 1,
            trader: 0,
            food: plan.planning_food.clone(),
            cargo: plan.cargo.clone(),
            supplies: plan.supplies.clone(),
            plan,
            groups: vec![],
            vehicles: vec![],
            fleece: BTreeMap::new(),
            conditions: crate::herd_condition::Conditions::default(),
            gone: false,
            fed: None,
            phase: crate::Phase::Waiting,
            traded: false,
            received: vec![0; rules.goods.len()],
            received_live: vec![0; rules.goods.len()],
            received_spoilage: crate::spoilage::Ages::default(),
            sold: vec![0; rules.goods.len()],
            homeward_load: vec![0; rules.goods.len()],
            market_packed_cargo: vec![0; rules.goods.len()],
            market_packed_supplies: vec![0; rules.goods.len()],
            market_appended: vec![0; rules.goods.len()],
            market_departure_bought: vec![0; rules.goods.len()],
            market_departure_supplies: vec![0; rules.goods.len()],
            received_fleece: BTreeMap::new(),
            received_conditions: crate::herd_condition::Conditions::default(),
            cargo_spoilage: crate::spoilage::Ages::default(),
            leg: 0,
            done: ck_sim::exact_ratio::ExactRatio::default(),
            pace_pm: 1000,
            limiter: crate::Limiter::Nothing,
            reckoned: vec![],
            reckoned_cargo: vec![],
            reckoned_mode: crate::Mode::Land,
            left: 0,
            arrived: Some(11),
            daily: false,
            loaded: vec![],
        });
        let mut present = vec![false; rules.goods.len()];
        let mut wanted = present.clone();
        visitor_signals(&state, 1, 11, &mut present, &mut wanted).unwrap();
        assert!(!present[barley] && !wanted[fish]);
        visitor_signals(&state, 1, 12, &mut present, &mut wanted).unwrap();
        assert!(present[barley] && wanted[fish]);
        assert!(!present[fish] && !wanted[barley]);
        // The opening runs this snapshot with only staged visitors in the world.
        let mut staged = state.clone();
        staged.places[1].buildings.clear();
        staged.places[1].pops[0].stock.fill(0);
        staged.places[1].pops[0].consumption.pantry_kcal.fill(0);
        let old = u32::try_from(fish).unwrap();
        staged.places[1].market.enter(old, 1234);
        staged.places[1].market.0.get_mut(&old).unwrap().absent_days = 8;
        staged.places[1].market.0.get_mut(&old).unwrap().drift_carry = 37;
        let visitor = staged.places[0].trade.expeditions.remove(0);
        opening_trade_presence(&rules, &mut staged, 12).unwrap();
        assert!(
            !staged.places[1]
                .market
                .0
                .contains_key(&u32::try_from(barley).unwrap())
        );
        staged.places[0].trade.expeditions.push(visitor);
        opening_trade_presence(&rules, &mut staged, 12).unwrap();
        let market = &staged.places[1].market;
        assert_eq!(
            market.0[&u32::try_from(barley).unwrap()].price_milli,
            rules.goods[barley].base_price * 1000
        );
        assert!(market.0[&u32::try_from(barley).unwrap()].present_today);
        assert_eq!(
            (
                market.0[&old].price_milli,
                market.0[&old].drift_carry,
                market.0[&old].absent_days
            ),
            (1234, 37, 8)
        );
        let honey = crate::fixtures::good(&rules, "honey");
        let visitor = &mut state.places[0].trade.expeditions[0];
        visitor.plan.wanted[honey] = 1;
        visitor.received[fish] = visitor.plan.wanted[fish];
        let mut present = vec![false; rules.goods.len()];
        let mut wanted = present.clone();
        visitor_signals(&state, 1, 12, &mut present, &mut wanted).unwrap();
        assert!(present[barley]);
        assert!(!wanted[fish], "fulfilled goods no longer signal a bid");
        assert!(wanted[honey], "another unfilled good still signals a bid");
        state.places[0].trade.expeditions[0].traded = true;
        let mut present = vec![false; rules.goods.len()];
        let mut wanted = present.clone();
        visitor_signals(&state, 1, 12, &mut present, &mut wanted).unwrap();
        assert!(!present[barley] && !wanted[fish]);
    }
    #[test]
    fn world_snapshot_keeps_known_fish_and_stockless_fuel_at_base() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        place.buildings.clear();
        place.pops[0].stock.fill(0);
        let culture = place.pops[0].culture.clone();
        let mut state = crate::fixtures::world(vec![place]);
        let mut entries = vec![
            crate::culture_goods::CultureGood {
                known: false,
                factor_pm: 1000,
                used_year: 0,
                wanted_year: 0,
                arrival: None,
                comparison: None,
                skipped_year: None,
            };
            rules.goods.len()
        ];
        let fish = crate::fixtures::good(&rules, "white_fish");
        let wood = crate::fixtures::good(&rules, "hardwood");
        entries[fish].known = true;
        state.culture_goods.insert(culture, entries);
        let mut markets = vec![Market::default()];
        advance_markets(&rules, &state, &mut markets, 12).unwrap();
        assert_eq!(
            markets[0].price(u32::try_from(fish).unwrap()),
            Some(rules.goods[fish].base_price * 1000)
        );
        assert_eq!(
            markets[0].price(u32::try_from(wood).unwrap()),
            Some(rules.goods[wood].base_price * 1000)
        );
        state.culture_goods.clear();
        let before = markets.clone();
        assert_eq!(advance_markets(&rules, &state, &mut markets, 12), None);
        assert_eq!(markets, before);
    }
    #[test]
    fn ck480_world_market_passes_match_across_thread_counts() {
        let rules = crate::fixtures::rules();
        let first = crate::fixtures::place(&rules, 1);
        let mut second = crate::fixtures::place(&rules, 2);
        second.id = "second".into();
        let mut state = crate::fixtures::world(vec![first, second]);
        for place in &state.places {
            state
                .culture_goods
                .entry(place.pops[0].culture.clone())
                .or_insert_with(|| {
                    vec![
                        crate::culture_goods::CultureGood {
                            known: true,
                            factor_pm: 1000,
                            used_year: 0,
                            wanted_year: 0,
                            arrival: None,
                            comparison: None,
                            skipped_year: None,
                        };
                        rules.goods.len()
                    ]
                });
        }
        let mut outputs = Vec::new();
        for threads in [1, 8] {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            let mut candidate = state.clone();
            let markets = pool.install(|| {
                let mut markets = vec![Market::default(); candidate.places.len()];
                advance_markets(&rules, &candidate, &mut markets, 12).unwrap();
                admit_present(&rules, &mut candidate, 12).unwrap();
                markets
            });
            outputs.push((markets, candidate));
        }
        assert_eq!(outputs[0], outputs[1]);
    }

    #[test]
    fn price_step_moves_members_only_and_rejects_bad_orders_atomically() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let fish = crate::fixtures::good(&rules, "white_fish");
        let mut market = Market::default();
        market.enter(
            u32::try_from(oats).unwrap(),
            rules.goods[oats].base_price * 1000,
        );
        let mut orders = crate::DailyMarketOrders {
            buy_units: vec![0; rules.goods.len()],
            sell_units: vec![0; rules.goods.len()],
            status_rows: Vec::new(),
            status_room: Vec::new(),
            status_unmet: Vec::new(),
        };
        orders.buy_units[oats] = 10;
        orders.buy_units[fish] = 10;
        let before = market.price(u32::try_from(oats).unwrap()).unwrap();
        step_prices(&rules, &mut market, &orders).unwrap();
        assert!(market.price(u32::try_from(oats).unwrap()).unwrap() > before);
        assert_eq!(market.price(u32::try_from(fish).unwrap()), None);
        let before = market.clone();
        orders.buy_units.pop();
        assert!(step_prices(&rules, &mut market, &orders).is_err());
        assert_eq!(market, before);
    }
    #[test]
    fn membership_enters_at_base_keeps_wanted_and_expires_through_reload() {
        let mut market = Market::default();
        market
            .snapshot(&[true, false], &[false, true], &[100, 200], 365)
            .unwrap();
        assert_eq!(market.price(0), Some(100));
        assert_eq!(market.price(1), Some(200));
        market.0.get_mut(&0).unwrap().month_opening_milli = 140;
        market.0.get_mut(&0).unwrap().absent_days = 364;
        market = Market::from_bytes(&market.to_bytes().unwrap()).unwrap();
        market
            .snapshot(&[false, false], &[false, true], &[100, 200], 365)
            .unwrap();
        assert_eq!(market.price(0), None);
        assert_eq!(market.price(1), Some(200));
        market.enter(0, 100);
        assert_eq!(market.0[&0].month_opening_milli, 100);
        market.0.get_mut(&0).unwrap().absent_days = 364;
        market
            .snapshot(&[true, false], &[false, true], &[100, 200], 365)
            .unwrap();
        assert_eq!(market.0[&0].absent_days, 0);
    }
    #[test]
    fn late_presence_enters_at_base_and_does_not_move_an_existing_price() {
        let mut market = Market::default();
        market.enter(0, 100);
        market.0.get_mut(&0).unwrap().price_milli = 130;
        market.0.get_mut(&0).unwrap().absent_days = 5;
        market.enter_present(&[true, true], &[100, 200]).unwrap();
        assert_eq!(market.price(0), Some(130));
        assert_eq!(market.0[&0].absent_days, 0);
        assert_eq!(market.price(1), Some(200));
        assert_eq!(market.0[&1].drift_carry, 0);
    }
}
