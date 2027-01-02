//! Independent market group execution, visitor packing, and unsold cargo handling.

use super::{
    BTreeMap, DataError, Exchange, GroupMarket, MarketFill, MarketStockFlow, NoonDay, PlaceDay,
    PlaceDigging, PlaceEstateLocks, PlaceState, Rules, TasteSnapshot, Visit, capacity_bound,
    max_fitting, missing_data,
};
use crate::herd_condition::{Conditions, Group, HerdTransfer};

pub(super) struct GroupInput {
    pub(super) place_indices: Vec<usize>,
    pub(super) places: Vec<PlaceState>,
    pub(super) opening_prices: Vec<Vec<u64>>,
    pub(super) locks: Vec<PlaceEstateLocks>,
    pub(super) visits: Vec<Vec<Visit>>,
    pub(super) presence: Vec<Vec<bool>>,
    pub(super) local_adj: Vec<Vec<bool>>,
    /// The same links as a list for each place.
    pub(super) beside: Vec<Vec<usize>>,
}

pub(super) struct GroupOutcome {
    pub(super) place_indices: Vec<usize>,
    pub(super) places: Vec<PlaceState>,
    pub(super) days: Vec<Option<PlaceDay>>,
    pub(super) flows: Vec<MarketStockFlow>,
    /// Units dug at each place, by good.
    pub(super) dug: Vec<Vec<u64>>,
    pub(super) trace: Vec<MarketFill>,
}

/// Phase 2 for one independent market group (rules 5a, 6–22).
#[expect(
    clippy::too_many_lines,
    reason = "Coordinates per-place own-supply, noon order price stepping, group clearing, and repair steps in one sequence."
)]
pub(super) fn run_group_market(
    rules: &Rules,
    cultures: &BTreeMap<String, Vec<crate::culture_goods::CultureGood>>,
    mut input: GroupInput,
    noon: Option<&NoonDay<'_>>,
    opening: bool,
) -> Result<GroupOutcome, DataError> {
    let local_count = input.places.len();
    if opening && input.visits.iter().all(Vec::is_empty) {
        return Ok(GroupOutcome {
            place_indices: input.place_indices,
            places: input.places,
            days: (0..local_count).map(|_| None).collect(),
            flows: vec![MarketStockFlow::new(rules.goods.len()); local_count],
            dug: vec![vec![0; rules.goods.len()]; local_count],
            trace: Vec::new(),
        });
    }
    let mut days = Vec::with_capacity(local_count);
    let mut digging = Vec::new();
    for lp in 0..local_count {
        let taste = (!cultures.is_empty()).then(|| TasteSnapshot {
            cultures,
            present: &input.presence[lp],
            latitude_e4: noon.and_then(|noon| noon.latitude_e4(&input.places[lp].id)),
        });
        // The opening's single market is before the first noon, so nobody supplies a building there.
        let parts = if opening {
            None
        } else {
            Some(super::own_supply::supply_own_buildings(
                rules,
                &mut input.places[lp],
                &input.opening_prices[lp],
                &input.locks[lp],
                taste.as_ref(),
                noon.and_then(|noon| noon.food.get(input.place_indices[lp]))
                    .cloned(),
            )?)
        };
        if let Some(dig_day) = noon.and_then(|noon| noon.dig.as_ref()) {
            let mut here =
                PlaceDigging::new(rules, &input.places[lp], dig_day, input.place_indices[lp]);
            here.dig_for_own_buildings(
                rules,
                &mut input.places[lp],
                &input.opening_prices[lp],
                &input.locks[lp],
            )?;
            digging.push(here);
        }
        let collect_orders = !opening && noon.is_some_and(|noon| noon.date.day != 1);
        let mut day = PlaceDay::new_with_locks_and_orders(
            rules,
            &input.places[lp],
            &input.opening_prices[lp],
            std::mem::take(&mut input.visits[lp]),
            taste.as_ref(),
            input.locks[lp].clone(),
            parts,
            collect_orders,
        )?;
        if let Some((orders, pop_orders)) = day.collected_orders.take() {
            crate::apply_daily_price_step(
                rules,
                &mut input.places[lp],
                !cultures.is_empty(),
                orders,
                pop_orders,
            )?;
        }
        day.record_status_read(rules, &mut input.places[lp]);
        days.push(day);
    }

    let mut group = GroupMarket::new(
        rules,
        input.place_indices[0],
        &input.place_indices,
        input.places,
        days,
        input.local_adj,
    );
    if !opening {
        group.set_fuel_bars(noon, input.beside)?;
    }
    // What is dug to order is on offer, so the money set aside for it stays where it is.
    group.dig_for_paying_orders(&mut digging)?;
    group.share_out_again()?;
    if !opening {
        group.note_unpaid();
    }
    group.run()?;
    if !opening {
        group.run_repair_step()?;
        group.leave_lots_for_looks(noon.map(|noon| noon.date))?;
    }

    let flows = group
        .days
        .iter_mut()
        .map(|day| MarketStockFlow {
            entered: std::mem::take(&mut day.book.stock_entered),
            left: std::mem::take(&mut day.book.stock_left),
        })
        .collect();

    let mut dug = digging
        .iter()
        .map(|place| place.made(rules))
        .collect::<Vec<_>>();
    dug.resize(local_count, vec![0; rules.goods.len()]);
    let group_places = group.places;
    let group_days = group.days;
    let group_trace = group.trace;

    Ok(GroupOutcome {
        place_indices: input.place_indices,
        places: group_places,
        days: group_days.into_iter().map(Some).collect(),
        flows,
        dug,
        trace: group_trace,
    })
}

/// Heads that starved, by species.
type StarvedHeads = Vec<(usize, u64)>;

/// Packs a visitor without changing destination stock, shared by departure and projection. Returns what it loads, and the heads of
/// each species that starved as its own animals joined the bought ones.
fn pack_visitor(
    rules: &Rules,
    prices: &[u64],
    visit: &mut Visit,
) -> Result<(Vec<u64>, StarvedHeads), DataError> {
    let goods = rules.goods.len();
    let mut loaded = visit.received.clone();
    let mut appended = vec![0_u64; goods];
    let mut lost = Vec::new();
    let mut worth: Vec<usize> = (0..goods).filter(|&g| visit.cargo[g] > 0).collect();
    worth.sort_by(|a, b| {
        let bulk = |good: usize| u128::from(rules.goods[good].volume_ml.max(1));
        // Animals by what they fetch as they are (CK-881).
        let price = |good: usize| {
            let pm = crate::trade_data::expedition::species_of(rules, good)
                .map_or(1000, |species| {
                    crate::herd_condition::price_pm(visit.cargo_conditions.points(species))
                });
            crate::herd_condition::worth_at(prices[good].into(), pm)
        };
        (price(*b) * bulk(*a))
            .cmp(&(price(*a) * bulk(*b)))
            .then(a.cmp(b))
    });
    for good in worth {
        let have = u128::from(visit.cargo[good]);
        let bound = capacity_bound(rules, &visit.expedition, good);
        let low = max_fitting(have.min(bound), &|units| {
            let mut trial = appended.clone();
            let Some(total) = u64::try_from(units)
                .ok()
                .and_then(|units| trial[good].checked_add(units))
            else {
                return false;
            };
            trial[good] = total;
            visit
                .expedition
                .assigns_home_appending(rules, &visit.received, &trial)
        });
        let take = u64::try_from(low).unwrap_or(0);
        let key = u32::try_from(good)
            .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?;
        visit
            .expedition
            .cargo_spoilage
            .transfer(
                &mut visit.expedition.received_spoilage,
                key,
                visit.cargo[good],
                take,
                loaded[good],
                1,
            )
            .ok_or_else(|| missing_data("swap.spoilage".into(), "invalid cargo packing age"))?;
        if let Some(species) = crate::trade_data::expedition::species_of(rules, good) {
            let animals = visit.cargo_herd(rules, species, good).take(take)?;
            let starved = Group {
                species,
                name: &rules.herd_species[species].animal,
                heads: &mut loaded[good],
                fleece: &mut visit.received_fleece,
                conditions: &mut visit.received_conditions,
            }
            .put(animals)?;
            appended[good] += take - starved;
            lost.push((species, starved));
            continue;
        }
        loaded[good] += take;
        appended[good] += take;
        visit.cargo[good] -= take;
    }
    visit.expedition.market_appended = appended;
    visit
        .expedition
        .market_departure_bought
        .clone_from(&visit.received);
    visit
        .expedition
        .market_departure_supplies
        .clone_from(&visit.expedition.supplies);
    Ok((loaded, lost))
}

/// Play another noon and the journey on a copy, with no market or random draws.
pub(crate) fn can_stay(
    rules: &Rules,
    prices: &[u64],
    visit: &Visit,
    now: u64,
) -> Result<bool, DataError> {
    let mut projected = visit.clone();
    let departure = now.saturating_add(24);
    if projected.expedition.gone {
        return Ok(false);
    }
    if departure > crate::trade_data::last_hour() {
        return Ok(true);
    }
    // The live visit has not yet committed today's market cargo into the trip.
    // Its projected stay must start from those actual holdings and their ages.
    projected.expedition.cargo.clone_from(&projected.cargo);
    projected
        .expedition
        .received_live
        .clone_from(&projected.received);
    projected
        .expedition
        .commit_market_packing(&projected.received);
    // Wait through this evening and tomorrow's noon before the return.
    for hour in now.saturating_add(1)..=departure {
        if hour % 24 == 12 {
            crate::spoilage::spoil_expedition(rules, &mut projected.expedition)?;
        }
        if hour % 24 == crate::food_expedition::SUPPER {
            crate::food_expedition::feed_one(rules, &mut projected.expedition, hour)?;
        }
        if projected.expedition.gone {
            return Ok(false);
        }
    }
    projected.cargo.clone_from(&projected.expedition.cargo);
    projected
        .received
        .clone_from(&projected.expedition.received_live);
    projected.expedition.cargo = pack_visitor(rules, prices, &mut projected)?.0;
    projected.expedition.cargo_spoilage =
        std::mem::take(&mut projected.expedition.received_spoilage);
    projected.expedition.received_live.fill(0);
    projected.expedition.start_back(rules)?;
    for hour in departure..=crate::trade_data::last_hour() {
        if hour > departure && hour % 24 == 12 {
            crate::spoilage::spoil_expedition(rules, &mut projected.expedition)?;
        }
        if hour % 24 == crate::food_expedition::SUPPER {
            crate::food_expedition::feed_one(rules, &mut projected.expedition, hour)?;
        }
        if projected.expedition.gone {
            return Ok(false);
        }
        if crate::trade_data::expedition::step(rules, &mut projected.expedition, hour)? {
            return Ok(true);
        }
    }
    Ok(true)
}

/// Phase 3 hand-off for one destination's visitors (rules 5d, 23): load unsold cargo that fits
/// alongside received goods, give away what does not fit, record remaining losses, mark traded,
/// and start home.
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) fn finish_place_visitors(
    rules: &Rules,
    place: &mut PlaceState,
    day: &mut PlaceDay,
    flow: &mut MarketStockFlow,
    now: u64,
) -> Result<Vec<Visit>, DataError> {
    finish_place_visitors_with_mode(rules, place, day, flow, now, false)
}

pub(super) fn finish_place_visitors_with_mode(
    rules: &Rules,
    place: &mut PlaceState,
    day: &mut PlaceDay,
    flow: &mut MarketStockFlow,
    now: u64,
    force_departure: bool,
) -> Result<Vec<Visit>, DataError> {
    let locks = day.estate_locks.clone();
    let exchange = Exchange {
        estate_locks: Some(&locks),
        rules,
        accounts: true,
        kept: crate::food_plan::Kept::default(),
    };
    let goods = rules.goods.len();
    let visitors = std::mem::take(&mut day.visitors);
    let mut finished = Vec::with_capacity(visitors.len());
    for mut visit in visitors {
        let complete = visit
            .expedition
            .plan
            .wanted
            .iter()
            .zip(&visit.expedition.received)
            .all(|(want, got)| got >= want);
        if !force_departure
            && !complete
            && (visit.traded_today || visit.pool_barred)
            && can_stay(rules, &place.prices_milli, &visit, now)?
        {
            visit.expedition.cargo.clone_from(&visit.cargo);
            visit.expedition.fleece.clone_from(&visit.cargo_fleece);
            let trip = &mut visit.expedition;
            trip.conditions.clone_from(&visit.cargo_conditions);
            trip.received_conditions
                .clone_from(&visit.received_conditions);
            visit.expedition.received_live.clone_from(&visit.received);
            visit
                .expedition
                .received_fleece
                .clone_from(&visit.received_fleece);
            finished.push(visit);
            continue;
        }
        let (loaded, starved) = pack_visitor(rules, &place.prices_milli, &mut visit)?;
        for (species, starved) in starved {
            crate::herd_condition::record_starved(rules, place, None, species, starved)?;
        }
        for good in 0..goods {
            let mut left = visit.cargo[good];
            if left == 0 {
                continue;
            }
            let animals = if let Some(species) = exchange.live(good) {
                visit.cargo_herd(rules, species, good).take(left)?
            } else {
                HerdTransfer::default()
            };
            left = give_unsold(
                &exchange,
                place,
                day,
                flow,
                good,
                left,
                animals,
                &mut visit.expedition.cargo_spoilage,
            )?;
            visit.expedition.cargo_spoilage.set(
                u32::try_from(good)
                    .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?,
                0,
            );
            if left > 0 {
                place.counters.current.losses = place
                    .counters
                    .current
                    .losses
                    .checked_add(left)
                    .ok_or_else(|| {
                        missing_data("counters.losses".to_owned(), "place loss counter overflow")
                    })?;
                crate::add_counter_units(
                    &mut place.counters.current.lost,
                    goods,
                    good,
                    left,
                    "counters.lost",
                )?;
            }
            visit.cargo[good] = 0;
        }
        visit.expedition.cargo = loaded;
        visit.expedition.cargo_spoilage = std::mem::take(&mut visit.expedition.received_spoilage);
        visit.expedition.fleece = std::mem::take(&mut visit.received_fleece);
        visit.expedition.conditions = std::mem::take(&mut visit.received_conditions);
        visit.expedition.received_live.fill(0);
        visit.expedition.received_fleece.clear();
        visit.expedition.received_conditions = Conditions::default();
        visit.expedition.traded = true;
        visit.expedition.start_back(rules)?;
        finished.push(visit);
    }
    Ok(finished)
}

/// Free cargo follows unbudgeted need and does not spend purchase orders (r5 3.6).
#[expect(
    clippy::too_many_arguments,
    reason = "The transaction carries stock and its spoilage age together. "
)]
pub(crate) fn give_unsold(
    exchange: &Exchange<'_>,
    place: &mut PlaceState,
    day: &mut PlaceDay,
    flow: &mut MarketStockFlow,
    good: usize,
    mut left: u64,
    mut animals: HerdTransfer,
    age: &mut crate::spoilage::Ages,
) -> Result<u64, DataError> {
    let mut takers: Vec<(u128, usize)> = (0..day.book.pops)
        .filter_map(|pop| {
            let want = day.book.raw_position(pop, good).want;
            (want > 0).then_some((want, pop))
        })
        .collect();
    takers.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (want, pop) in takers {
        let room = exchange.room(place, pop, good)?;
        let give = u128::from(left).min(want).min(room);
        if give == 0 {
            continue;
        }
        let give = u64::try_from(give).unwrap_or(0);
        let carried = if exchange.live(good).is_some() {
            animals.split(give)?
        } else {
            HerdTransfer::default()
        };
        let key = u32::try_from(good)
            .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?;
        let mut gift_age = crate::spoilage::Ages::default();
        age.transfer(&mut gift_age, key, left, give, 0, 1)
            .ok_or_else(|| missing_data("swap.spoilage".into(), "invalid cargo gift"))?;
        let job = exchange.receive(
            place,
            &mut day.herds,
            pop,
            good,
            give,
            carried,
            &mut gift_age,
            None,
        )?;
        if exchange.live(good).is_none() {
            let received = give
                .checked_sub(job)
                .ok_or_else(|| missing_data("ledger.market".into(), "job receipt exceeds gift"))?;
            flow.entered[good] = flow.entered[good]
                .checked_add(received)
                .ok_or_else(|| missing_data("ledger.market".into(), "visitor gifts overflow"))?;
        }
        left -= give;
    }
    Ok(left)
}
