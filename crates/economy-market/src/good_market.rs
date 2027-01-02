//! Sparse per-place goods markets, in canonical good order.
use rayon::prelude::*;

use std::collections::BTreeMap;

#[cfg(test)]
pub(crate) use crate::market_data::resident_signals;
use crate::market_data::resident_signals_with_estates;
pub(crate) use crate::market_data::{Market, visitor_signals};

/// Add each pop's known profile goods and present unknown profile goods under trial.
#[must_use]
pub(crate) fn taste_signals(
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
pub fn opening_markets(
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
                snapshot(
                    market,
                    &present,
                    &wanted,
                    &base,
                    rules.goods_foundation.expiry_days,
                )
            } else {
                opening_snapshot(market, &present, &wanted, &base)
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
            enter_present(market, &present, &base)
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

fn opening_snapshot(
    market: &mut Market,
    present: &[bool],
    wanted: &[bool],
    base: &[u64],
) -> Option<()> {
    if present.len() != wanted.len() || present.len() != base.len() {
        return None;
    }
    if market
        .0
        .keys()
        .any(|good| usize::try_from(*good).map_or(true, |i| i >= present.len()))
    {
        return None;
    }
    let mut next = market.clone();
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
    *market = next;
    Some(())
}

/// Admit goods that became present after today's price step, at base when new.
/// Existing members retain their prices and their absence is cleared.
#[must_use]
pub(crate) fn enter_present(
    market: &mut Market,
    present: &[bool],
    base_milli: &[u64],
) -> Option<()> {
    if present.len() != base_milli.len() {
        return None;
    }
    let mut next = market.clone();
    for (index, (&has, &base)) in present.iter().zip(base_milli).enumerate() {
        if has {
            let good = u32::try_from(index).ok()?;
            next.enter(good, base);
            next.0.get_mut(&good)?.absent_days = 0;
        }
    }
    *market = next;
    Some(())
}

/// Set membership at the day's snapshot, aging absences and dropping the 365th.
/// Returns `None` for inconsistent good dimensions or arithmetic overflow.
#[must_use]
pub(crate) fn snapshot(
    market: &mut Market,
    present: &[bool],
    wanted: &[bool],
    base_milli: &[u64],
    expiry_days: u16,
) -> Option<()> {
    if present.len() != wanted.len() || present.len() != base_milli.len() || expiry_days == 0 {
        return None;
    }
    if market
        .0
        .keys()
        .any(|good| usize::try_from(*good).map_or(true, |index| index >= present.len()))
    {
        return None;
    }
    let mut next = market.clone();
    for (index, ((has, wants), base)) in present.iter().zip(wanted).zip(base_milli).enumerate() {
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
    *market = next;
    Some(())
}

/// Move only current members' prices using resident orders; commit together on success.
///
/// # Errors
/// Returns an error when saved prices, arithmetic, or order dimensions are invalid.
pub(crate) fn step_prices(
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
    use ck_sim::Canonical;

    #[test]
    fn ck477_opening_snapshot_preserves_absence_and_existing_prices() {
        let mut market = Market::default();
        market.enter(0, 1_000);
        let existing = market.0.get_mut(&0).unwrap();
        existing.price_milli = 1_234;
        existing.drift_carry = 47;
        existing.absent_days = 8;
        opening_snapshot(&mut market, &[false, true], &[false, true], &[1_000, 2_000]).unwrap();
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
        snapshot(&mut market, &[false], &[true], &[1000], 365).unwrap();
        enter_present(&mut market, &[true], &[1000]).unwrap();
        assert_eq!(market.day_presence(1).unwrap(), [false]);
        let mut loaded = Market::from_bytes(&market.to_bytes().unwrap()).unwrap();
        assert_eq!(loaded.day_presence(1).unwrap(), [false]);
        snapshot(&mut loaded, &[true], &[true], &[1000], 365).unwrap();
        assert_eq!(loaded.day_presence(1).unwrap(), [true]);
        enter_present(&mut loaded, &[false], &[1000]).unwrap();
        assert_eq!(loaded.day_presence(1).unwrap(), [true]);
    }
    #[test]
    fn resident_stock_and_stockless_functional_demand_are_distinct() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        place.buildings.clear();
        place.pops[0].stock.fill(0);
        let oats = ck_economy::fixtures::good(&rules, "oats");
        let wood = ck_economy::fixtures::good(&rules, "hardwood");
        let peat = ck_economy::fixtures::good(&rules, "peat");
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
        let fish = ck_economy::fixtures::good(&rules, "white_fish");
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
        let horse_good = ck_economy::fixtures::good(&rules, "horses");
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
        let oats = ck_economy::fixtures::good(&rules, "oats");
        let fish = ck_economy::fixtures::good(&rules, "white_fish");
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
        let cow = ck_economy::fixtures::good(&rules, "cow_milk");
        let butter = ck_economy::fixtures::good(&rules, "butter");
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
        let plan = crate::fixtures::expeditions::the_plan(&rules, 4, 4);
        let barley = ck_economy::fixtures::good(&rules, "barley");
        let fish = ck_economy::fixtures::good(&rules, "white_fish");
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
        let honey = ck_economy::fixtures::good(&rules, "honey");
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
        let fish = ck_economy::fixtures::good(&rules, "white_fish");
        let wood = ck_economy::fixtures::good(&rules, "hardwood");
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
        let oats = ck_economy::fixtures::good(&rules, "oats");
        let fish = ck_economy::fixtures::good(&rules, "white_fish");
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
        snapshot(
            &mut market,
            &[true, false],
            &[false, true],
            &[100, 200],
            365,
        )
        .unwrap();
        assert_eq!(market.price(0), Some(100));
        assert_eq!(market.price(1), Some(200));
        market.0.get_mut(&0).unwrap().month_opening_milli = 140;
        market.0.get_mut(&0).unwrap().absent_days = 364;
        market = Market::from_bytes(&market.to_bytes().unwrap()).unwrap();
        snapshot(
            &mut market,
            &[false, false],
            &[false, true],
            &[100, 200],
            365,
        )
        .unwrap();
        assert_eq!(market.price(0), None);
        assert_eq!(market.price(1), Some(200));
        market.enter(0, 100);
        assert_eq!(market.0[&0].month_opening_milli, 100);
        market.0.get_mut(&0).unwrap().absent_days = 364;
        snapshot(
            &mut market,
            &[true, false],
            &[false, true],
            &[100, 200],
            365,
        )
        .unwrap();
        assert_eq!(market.0[&0].absent_days, 0);
    }
    #[test]
    fn late_presence_enters_at_base_and_does_not_move_an_existing_price() {
        let mut market = Market::default();
        market.enter(0, 100);
        market.0.get_mut(&0).unwrap().price_milli = 130;
        market.0.get_mut(&0).unwrap().absent_days = 5;
        enter_present(&mut market, &[true, true], &[100, 200]).unwrap();
        assert_eq!(market.price(0), Some(130));
        assert_eq!(market.0[&0].absent_days, 0);
        assert_eq!(market.price(1), Some(200));
        assert_eq!(market.0[&1].drift_carry, 0);
    }
}
