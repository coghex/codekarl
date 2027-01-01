//! Trade, part F: the opening (CK-434; trade spec section 10 with rules 11b.6 and 11c.5, and the owner's r134 to r142).
//!
//! A new game opens with trade already under way, made procedurally at every start (r134): after the herds are set and before the first
//! tick, in this order, with every draw keyed by the seed, the ids and the purpose (never a list position, as CK-426's are):
//!
//! 1. each pop is given, free, goods it wants and its place does not make but another place does, fewer the farther that place is;
//! 2. each noble and monastic pop is given its fleet, already built with its animal;
//! 3. prices settle against the frozen opening stocks and memberships;
//! 4. every trader looks once, in a seeded order, with missing vehicles given free; started trips receive a played history and an opening market;
//! 5. a trader whose first look made no job is given a seeded last look within the look timer before the start, so that its next looks
//!    spread over the first 30 days.

pub(crate) mod imports;

use std::collections::{BTreeMap, BTreeSet};

use crate::choose::{FirstLooks, LookObserver, Party, Ways, run_first_looks};
use crate::expedition::{self, Hours, Phase, ratio, whole};
use crate::trade::{self, Look};
use crate::{DataError, EconomyState, Rules, herd_levels, missing_data};

/// What the opening did, for the evidence and the cases.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpeningReport {
    /// Goods given, by good in rules order: the units and the pops that were given any.
    pub goods: Vec<(u64, u64)>,
    /// Units and recipient buildings, by good in rules order.
    pub building_goods: Vec<(u64, u64)>,
    /// The vehicles given as fleets: `(place, pop slot, vehicle kind)`.
    pub fleets: Vec<(usize, u32, usize)>,
    /// Price iterations performed for each place, in place order.
    pub price_iterations: Vec<u16>,
    /// The first looks.
    pub looks: FirstLooks,
    /// Traders given a last look before the start (those whose first look made no job).
    pub last_looks: u64,
}

/// Settle prices on the frozen opening state, stopping each place independently.
pub(crate) fn settle_prices(
    rules: &Rules,
    state: &mut EconomyState,
    start: u64,
) -> Result<Vec<u16>, DataError> {
    rules.validate("economy rules")?;
    if !state.culture_goods.is_empty() {
        let mut markets: Vec<_> = state
            .places
            .iter()
            .map(|place| place.market.clone())
            .collect();
        crate::good_market::opening_markets(rules, state, &mut markets, start).ok_or_else(
            || missing_data("market.snapshot".into(), "invalid opening market signals"),
        )?;
        for (place, market) in state.places.iter_mut().zip(markets) {
            place.market = market;
        }
        crate::rehydrate_market_prices(rules, state)?;
    }
    let locks = state
        .places
        .iter()
        .map(|place| {
            crate::contracts::PlaceEstateLocks::snapshot(place, &state.contracts)
                .ok_or_else(|| missing_data("market.estate".into(), "invalid estate locks"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut active = vec![true; state.places.len()];
    let mut iterations = vec![0_u16; state.places.len()];
    for _ in 0..240 {
        if !active.iter().any(|item| *item) {
            break;
        }
        let before: Vec<_> = state
            .places
            .iter()
            .map(|place| {
                (
                    place.prices_milli.clone(),
                    place.price_drift_carries.clone(),
                )
            })
            .collect();
        crate::update_daily_prices_selected(
            rules,
            state,
            start,
            Some(&active),
            Some(&locks),
            None,
        )?;
        for (index, place) in state.places.iter().enumerate() {
            if active[index] {
                iterations[index] += 1;
                active[index] = before[index].0 != place.prices_milli
                    || before[index].1 != place.price_drift_carries;
            }
        }
    }
    for place in &mut state.places {
        place
            .month_opening_prices_milli
            .clone_from(&place.prices_milli);
        for entry in place.market.0.values_mut() {
            entry.month_opening_milli = entry.price_milli;
        }
    }
    Ok(iterations)
}

/// A draw in `[0, bound)` for a purpose, keyed by the seed, the pop's place id and slot, and any more keys (11b.6 rule 6).
#[must_use]
pub fn draw(seed: u64, place: &str, slot: u32, purpose: &str, more: &[&str], bound: u64) -> u64 {
    let slot = slot.to_string();
    let mut keys = vec![place, slot.as_str(), purpose];
    keys.extend_from_slice(more);
    crate::herd_draw(seed, &keys) % bound.max(1)
}

/// An expedition held at its historical departure noon for the one opening market.
pub struct OpeningVisitor {
    home: usize,
    number: u64,
    departure: u64,
}

pub(crate) fn opening_departure(arrival: u64, market_days: u16) -> Option<u64> {
    let day = arrival / 24 + u64::from(arrival % 24 > 11);
    day.checked_mul(24)?
        .checked_add(12)?
        .checked_add(u64::from(market_days.checked_sub(1)?).checked_mul(24)?)
}

/// The sampled departure is bounded by the first calendar tick.
pub(crate) fn sampled_departure(start: u64, fraction: u64, round: u64) -> u64 {
    let offset = (u128::from(fraction) * u128::from(round) / 1000).min(u128::from(start));
    start - u64::try_from(offset).unwrap_or(start)
}

/// Place every first-look expedition up to the first unrun tick, stopping visitors before their opening trade.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn place_outbound_histories(
    rules: &Rules,
    state: &mut EconomyState,
    start: u64,
    seed: u64,
    report: &mut FirstLooks,
) -> Result<Vec<OpeningVisitor>, DataError> {
    let mut visitors = Vec::new();
    for (home, number, elapsed) in &mut report.started {
        let place = &mut state.places[*home];
        let trip = place
            .trade
            .expeditions
            .iter_mut()
            .find(|trip| trip.number == *number)
            .ok_or_else(|| missing_data("trade.opening".into(), "first-look expedition missing"))?;
        let first = start
            .checked_add(1)
            .ok_or_else(|| missing_data("trade.opening".into(), "start clock overflow"))?;
        let (_, _, home_tick) =
            expedition::plan_ticks(rules, &trip.vehicles, trip.people(), &trip.plan, first)
                .ok_or_else(|| missing_data("trade.opening".into(), "cannot time opening plan"))?;
        let round = home_tick
            .checked_add(rules.expedition.rest_hours)
            .and_then(|end| end.checked_sub(start))
            .ok_or_else(|| missing_data("trade.opening".into(), "opening round clock overflow"))?;
        let fraction = draw(seed, &place.id, trip.trader, "opening-start", &[], 1000);
        let left = sampled_departure(start, fraction, round);
        trip.left = left;
        *elapsed = start - left;
        let mut market_departure = None;
        for hour in left.saturating_add(1)..start {
            if hour % 24 == 12 {
                crate::spoilage::spoil_expedition(rules, trip)?;
            }
            if trip.phase == Phase::Waiting && market_departure == Some(hour) {
                visitors.push(OpeningVisitor {
                    home: *home,
                    number: *number,
                    departure: hour,
                });
                break;
            }
            if hour % 24 == expedition::SUPPER {
                expedition::feed_one(rules, trip, hour)?;
            }
            if trip.phase == Phase::Outbound {
                expedition::step(rules, trip, hour)?;
                if trip.phase == Phase::Waiting {
                    market_departure = opening_departure(
                        trip.arrived.ok_or_else(|| {
                            missing_data("trade.opening".into(), "missing arrival")
                        })?,
                        trip.plan.market_days,
                    );
                    if market_departure.is_none() {
                        return Err(missing_data(
                            "trade.opening".into(),
                            "market clock overflow",
                        ));
                    }
                }
            }
        }
    }
    Ok(visitors)
}

fn play_opening_market(
    rules: &Rules,
    state: &mut EconomyState,
    start: u64,
    ways: &dyn Ways,
    visitors: &[OpeningVisitor],
) -> Result<(), DataError> {
    if visitors.is_empty() {
        return Ok(());
    }
    let staged: BTreeSet<_> = visitors
        .iter()
        .map(|visit| (visit.home, visit.number))
        .collect();
    let mut held = Vec::with_capacity(state.places.len());
    for (home, place) in state.places.iter_mut().enumerate() {
        let mut keep = Vec::new();
        let mut other = Vec::new();
        for trip in std::mem::take(&mut place.trade.expeditions) {
            if staged.contains(&(home, trip.number)) {
                keep.push(trip);
            } else {
                other.push(trip);
            }
        }
        place.trade.expeditions = keep;
        held.push(other);
    }
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    let prior_presence = opening_presence(state);
    let neighbours = opening_neighbours(state, ways);
    let result = crate::market::run_opening_market(rules, state, &prices, &neighbours, start);
    for (place, other) in state.places.iter_mut().zip(held) {
        place.trade.expeditions.extend(other);
        place.trade.expeditions.sort_by_key(|trip| trip.number);
    }
    result?;
    // Visitor presence is for the synthetic market alone. New members stay at base price,
    // but the next live day supplies their first ordinary presence snapshot.
    restore_opening_presence(state, prior_presence);
    let mut ordered: Vec<_> = visitors.iter().collect();
    ordered.sort_by_key(|visitor| (visitor.home, visitor.number));
    let mut returned = vec![false; ordered.len()];
    let first = ordered
        .iter()
        .map(|visitor| visitor.departure)
        .min()
        .unwrap_or(start);
    for hour in first..start {
        for (at, visitor) in ordered.iter().enumerate() {
            if returned[at] || hour < visitor.departure {
                continue;
            }
            let place = &mut state.places[visitor.home];
            let index = place
                .trade
                .expeditions
                .iter()
                .position(|trip| trip.number == visitor.number)
                .ok_or_else(|| missing_data("trade.opening".into(), "market expedition missing"))?;
            if hour % 24 == 12 && hour != visitor.departure {
                crate::spoilage::spoil_expedition(rules, &mut place.trade.expeditions[index])?;
            }
            if hour % 24 == expedition::SUPPER {
                expedition::feed_one(rules, &mut place.trade.expeditions[index], hour)?;
            }
            if expedition::step(rules, &mut place.trade.expeditions[index], hour)? {
                let trip = place.trade.expeditions.remove(index);
                let market = place.market.clone();
                let prices = place.prices_milli.clone();
                let carries = place.price_drift_carries.clone();
                let opening_prices = place.month_opening_prices_milli.clone();
                let locks = crate::contracts::PlaceEstateLocks::snapshot(place, &state.contracts)
                    .ok_or_else(|| {
                    missing_data("trade.estate".into(), "invalid estate locks")
                })?;
                let month = ck_sim::GameTime::from_hours(hour)
                    .date()
                    .map_err(|_| missing_data("trade.opening".into(), "invalid historical date"))?
                    .month;
                // Opening crews have no flagged returns, so fertility quality cannot affect their release.
                expedition::complete_return(
                    rules,
                    place,
                    &mut state.trade,
                    &trip,
                    hour,
                    month,
                    &crate::FarmlandQuality::uniform(1000),
                    &locks,
                    &mut BTreeMap::new(),
                )?;
                // The first live day, not a historical unloading, updates membership.
                place.market = market;
                place.prices_milli = prices;
                place.price_drift_carries = carries;
                place.month_opening_prices_milli = opening_prices;
                if let Some(look) = place.trade.looks.get_mut(&trip.trader) {
                    look.rest = look.rest.map(|rest| rest.max(start));
                }
                returned[at] = true;
            }
        }
    }
    Ok(())
}

fn opening_neighbours(
    state: &EconomyState,
    ways: &dyn Ways,
) -> BTreeMap<String, Vec<crate::NearbyPlace>> {
    state
        .places
        .iter()
        .map(|place| {
            let near = state
                .places
                .iter()
                .filter(|other| other.id != place.id && ways.neighbours(&place.id, &other.id))
                .map(|other| crate::NearbyPlace {
                    id: other.id.clone(),
                    distance_m: 0,
                })
                .collect();
            (place.id.clone(), near)
        })
        .collect()
}

fn opening_presence(state: &EconomyState) -> Vec<BTreeMap<u32, bool>> {
    state
        .places
        .iter()
        .map(|place| {
            place
                .market
                .0
                .iter()
                .map(|(&good, entry)| (good, entry.present_today))
                .collect()
        })
        .collect()
}

fn restore_opening_presence(state: &mut EconomyState, saved: Vec<BTreeMap<u32, bool>>) {
    for (place, presence) in state.places.iter_mut().zip(saved) {
        for (good, entry) in &mut place.market.0 {
            entry.present_today = presence.get(good).copied().unwrap_or(false);
        }
    }
}

/// Opens a new game with historical imports and trade under way (section 10). `start` is the hour of the first tick; `ways` is the network. Trade is skipped
/// when looks are off, while cold and comfort finalization still runs.
///
/// # Errors
/// A malformed state or rules, or a way the network cannot give. The state is left as far as it got: a new game that fails to open is
/// not played.
#[expect(
    clippy::too_many_arguments,
    reason = "The opening receives the replay handoff, first-day weather and live trade context explicitly."
)]
pub fn run_opening(
    rules: &Rules,
    state: &mut EconomyState,
    handoff: &crate::opening_replay::StageAHandoff,
    first_day_degree_hours: Option<&BTreeMap<String, u64>>,
    start: u64,
    seed: u64,
    ways: &mut dyn Ways,
    observer: &mut dyn LookObserver,
) -> Result<OpeningReport, DataError> {
    if !rules.expedition.looks {
        crate::finalize_opening_cold(rules, state, first_day_degree_hours)?;
        return Ok(OpeningReport::default());
    }
    let hour = start.saturating_sub(1);
    let imports = imports::import_goods(rules, state, handoff, ways, seed)?;
    crate::finalize_opening_cold(rules, state, first_day_degree_hours)?;
    let mut report = OpeningReport {
        goods: imports.goods,
        building_goods: imports.building_goods,
        ..OpeningReport::default()
    };
    give_fleets(rules, state, ways, &mut report)?;
    report.price_iterations = settle_prices(rules, state, start)?;
    let order = first_look_order(state, seed);
    report.looks = run_first_looks(rules, state, hour, start, &order, ways, observer)?;
    let visitors = place_outbound_histories(rules, state, start, seed, &mut report.looks)?;
    play_opening_market(rules, state, start, ways, &visitors)?;
    // A trader whose look made no job looked at some hour in the timer before the start, so its next look is in the first 30 days.
    for &(place, slot) in &report.looks.idle {
        let id = state.places[place].id.clone();
        let before = draw(
            seed,
            &id,
            slot,
            "opening-last-look",
            &[],
            rules.expedition.look_hours,
        );
        state.places[place].trade.looks.insert(
            slot,
            Look {
                last: start - before.min(start),
                rest: None,
                rotation: None,
            },
        );
        report.last_looks += 1;
    }
    // This display cache is not serialized; both built and loaded openings must start alike.
    for place in &mut state.places {
        place.last_market_orders = None;
        // The opening's market comes before the game: no workshop starts with earnings (CK-655).
        for building in &mut place.buildings {
            building.earnings = crate::workshop_earnings::WorkshopEarnings::begin(rules, building)?;
        }
    }
    Ok(report)
}

/// The traders in the order they first look (11b.6 rule 23): by a hash of the seed and the pop's place id and slot, ties by place id and
/// then slot.
fn first_look_order(state: &EconomyState, seed: u64) -> Vec<(usize, usize)> {
    let mut order: Vec<(u64, &str, usize, usize)> = Vec::new();
    for (place, item) in state.places.iter().enumerate() {
        for pop in 0..item.pops.len() {
            let key = draw(
                seed,
                &item.id,
                trade::convert(pop),
                "opening-look-order",
                &[],
                u64::MAX,
            );
            order.push((key, item.id.as_str(), pop, place));
        }
    }
    order.sort_unstable();
    order
        .into_iter()
        .map(|(_, _, pop, place)| (place, pop))
        .collect()
}

/// The parties whose reach the opening reads the nearness of a producer by: the shipped profiles, the cart's and each boat's.
pub(crate) fn shipped_parties(rules: &Rules) -> Vec<Party> {
    let mut profiles = BTreeSet::from(["cart".to_owned()]);
    for vehicle in &rules.vehicles {
        if let Some(water) = &vehicle.water {
            profiles.insert(water.clone());
        }
    }
    profiles
        .into_iter()
        .map(|profile| Party {
            profile,
            boat_only: false,
        })
        .collect()
}

/// The hours of the clipped one-way way from `home` to `other` at walking pace by the quickest of the parties (the designer: the
/// clipped hours, the quickest of the cart, barge and currach), or none if no party has a way.
pub(crate) fn clipped_hours(
    ways: &mut dyn Ways,
    parties: &[Party],
    home: &str,
    other: &str,
    farthest: Option<&Hours>,
) -> Result<Option<Hours>, DataError> {
    let mut best: Option<Hours> = None;
    for party in parties {
        // A party whose way is proved over the greatest clipped time any pop of the place gives a share for gives none (CK-460): left
        // out, so its way is not made. If every party is left out the producer is as far as an unreachable one, which gives none too,
        // and no pop's share would have been positive for it.
        if let Some(farthest) = farthest
            && ways
                .farther_than(home, other, party, farthest)
                .map_err(|problem| missing_data("trade.opening.nearness".to_owned(), &problem))?
        {
            continue;
        }
        let found = ways
            .clipped_hours(home, other, party)
            .map_err(|problem| missing_data("trade.opening.nearness".to_owned(), &problem))?;
        if let Some(hours) = found
            && best.as_ref().is_none_or(|least| hours < *least)
        {
            best = Some(hours);
        }
    }
    Ok(best)
}

/// The units of a good a pop is given (11b.6 rule 22, 11c.5 rule 17): the base amount, `target` (the pop's 240-day target) over the target
/// days times the goods days, times the seeded `share` per-mille and the nearness, the whole per-mille `floor(1000 - reach * t / limit)`
/// of the producer `t` hours away for a pop whose round-trip limit is `limit` (rule 17 floors it, as its example does), the units
/// rounded down at the end. A producer half the limit away or farther gives none.
pub(crate) fn opening_amount(
    opening: &expedition::OpeningRules,
    target: u128,
    share: u64,
    t: &Hours,
    limit: u64,
) -> u64 {
    // The base amount is whole first (rule 22: the floor of the target over its 240 days times 30), then the share and the nearness.
    let base = target * u128::from(opening.goods_days) / u128::from(opening.target_days);
    amount_of(opening, base, share, t, limit)
}

/// `base` units times the seeded `share` per-mille and the nearness, rounded down at the end.
pub(crate) fn amount_of(
    opening: &expedition::OpeningRules,
    base: u128,
    share: u64,
    t: &Hours,
    limit: u64,
) -> u64 {
    let nearness = whole(nearness(opening, t, limit));
    let base = whole(u64::try_from(base).unwrap_or(u64::MAX)) * ratio(u128::from(share), 1000);
    u64::try_from((base * nearness / whole(1000)).floor().to_integer()).unwrap_or(u64::MAX)
}

/// The nearness of a place `t` hours away for a round-trip limit of `limit` hours: the whole per-mille
/// `floor(1000 - reach * t / limit)`, and 0 where that is below it.
pub(crate) fn nearness(opening: &expedition::OpeningRules, t: &Hours, limit: u64) -> u64 {
    let nearness = (ratio(1000, 1) - t * ratio(u128::from(opening.reach_pm), u128::from(limit)))
        .floor()
        .to_integer();
    if nearness <= 0.into() {
        return 0;
    }
    u64::try_from(nearness).unwrap_or(u64::MAX)
}

/// Whether a pop of `culture` may build the vehicle kind (a kind with no cultures named may be built by anyone).
fn may_build(rules: &Rules, kind: usize, culture: &str) -> bool {
    let cultures = &rules.vehicles[kind].cultures;
    cultures.is_empty() || cultures.iter().any(|name| name == culture)
}

/// The id of a vehicle kind in the rules.
fn kind_of(rules: &Rules, id: Option<&String>) -> Option<usize> {
    let id = id?;
    rules.vehicles.iter().position(|vehicle| vehicle.id == *id)
}

/// Gives the fleets (section 10 rule 2, r141 and r142): each noble pop a covered wagon if its demesne's horses are above the standard
/// level, else an ox-cart; and a simple barge if its place has a landing a barge can use, else a currach if its place is on an island;
/// each monastic pop an ox-cart, or a currach if its place is on an island. Free, with their animals, no herd losing one.
fn give_fleets(
    rules: &Rules,
    state: &mut EconomyState,
    ways: &mut dyn Ways,
    report: &mut OpeningReport,
) -> Result<(), DataError> {
    let fleets = &rules.expedition.opening.fleets;
    let horses = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "horses");
    let mut counters = state.trade.clone();
    for place in 0..state.places.len() {
        let id = state.places[place].id.clone();
        let island = ways.island(&id);
        let mut gifts: Vec<(usize, usize)> = Vec::new();
        for pop in 0..state.places[place].pops.len() {
            match state.places[place].pops[pop].kind.as_str() {
                "noble" => {
                    let above = match horses {
                        Some(species) => {
                            let mut above = false;
                            for building in state.places[place]
                                .buildings
                                .iter()
                                .filter(|building| building.kind == "demesne")
                            {
                                above |= herd_levels(rules, building)?[species].0 > 0;
                            }
                            above
                        }
                        None => false,
                    };
                    let land = if above {
                        kind_of(rules, fleets.noble_horses.as_ref())
                    } else {
                        kind_of(rules, fleets.noble.as_ref())
                    };
                    gifts.extend(land.map(|kind| (pop, kind)));
                    // A landing a barge can use is one from which a barge alone reaches another place.
                    let barge = kind_of(rules, fleets.barge.as_ref());
                    let landing = match barge.and_then(|kind| rules.vehicles[kind].water.clone()) {
                        Some(profile) => !ways
                            .destinations(
                                &id,
                                &Party {
                                    profile,
                                    boat_only: true,
                                },
                            )
                            .map_err(|problem| {
                                missing_data("trade.opening.fleets".to_owned(), &problem)
                            })?
                            .is_empty(),
                        None => false,
                    };
                    let boat = if landing {
                        barge
                    } else if island {
                        kind_of(rules, fleets.sea.as_ref())
                    } else {
                        None
                    };
                    gifts.extend(boat.map(|kind| (pop, kind)));
                }
                "clergy" => {
                    // On an island a currach where its culture may build one, else the cart (the designer).
                    let culture = &state.places[place].pops[pop].culture;
                    let boat = kind_of(rules, fleets.monastic_island.as_ref())
                        .filter(|kind| island && may_build(rules, *kind, culture));
                    let kind = boat.or_else(|| kind_of(rules, fleets.monastic.as_ref()));
                    gifts.extend(kind.map(|kind| (pop, kind)));
                }
                _ => {}
            }
        }
        for (pop, kind) in gifts {
            // A kind its culture may not build is not given (r47: only the Irish build currachs).
            if !may_build(rules, kind, &state.places[place].pops[pop].culture) {
                continue;
            }
            let home = &mut state.places[place];
            trade::give_vehicle(rules, home, &mut counters, pop, kind)?;
            report.fleets.push((place, trade::convert(pop), kind));
        }
    }
    state.trade = counters;
    Ok(())
}

#[cfg(test)]
mod tests;
