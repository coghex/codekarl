//! Market entry points, visit staging, and connected component grouping.

use super::{
    BTreeMap, DataError, DigDay, EconomyState, GroupInput, GroupOutcome, IntoParallelIterator,
    MarketFill, MarketStockFlow, NearbyPlace, ParallelIterator, PlaceDay, PlaceEstateLocks,
    PlaceState, Rules, VecDeque, Visit, finish_place_visitors_with_mode, missing_data,
    run_group_market,
};

/// The entry of a market segment for the units dug by the day, which are the place's own make. It is there only if any were dug.
pub const DUG: &str = "dug to order";

/// What the noon market reads of its day.
pub struct NoonDay<'a> {
    pub(super) date: crate::Date,
    pub(super) quality_by_place: &'a BTreeMap<String, crate::FarmlandQuality>,
    /// None where the rules have no dug goods.
    pub(super) dig: Option<DigDay>,
    /// The owners' lots of food by place, where jobs have taken from them already this noon (CK-810).
    pub(super) food: Vec<crate::food_lots::FoodLots>,
    /// The places' latitudes, for the food that their homes lack.
    latitudes: Option<&'a BTreeMap<String, i32>>,
}

impl<'a> NoonDay<'a> {
    /// The noon market of `date`, with the ground that can be dug where the rules have dug goods.
    #[must_use]
    pub fn new(
        rules: &Rules,
        places: &[PlaceState],
        date: crate::Date,
        lands: &BTreeMap<String, crate::LandCounts>,
        quality_by_place: &'a BTreeMap<String, crate::FarmlandQuality>,
    ) -> Self {
        let digs = !rules.dug_goods.is_empty();
        Self {
            date,
            quality_by_place,
            dig: digs.then(|| DigDay::new(rules, places, date, lands)),
            food: Vec::new(),
            latitudes: None,
        }
    }

    /// Goes on with the food lots that the noon divided before its jobs loaded, one for each place.
    #[must_use]
    pub fn with_food(mut self, food: Vec<crate::food_lots::FoodLots>) -> Self {
        self.food = food;
        self
    }

    /// Has the homes order for the sun of their places.
    #[must_use]
    pub fn with_latitudes(mut self, latitudes: &'a BTreeMap<String, i32>) -> Self {
        self.latitudes = Some(latitudes);
        self
    }

    pub(super) fn latitude_e4(&self, place: &str) -> Option<i32> {
        self.latitudes?.get(place).copied()
    }
}

/// Result of running the noon market across all groups.
pub struct NoonMarketOutcome {
    pub(crate) segments: Vec<crate::daily_ledger::Segment>,
    /// The trades, in the order in which they were settled.
    pub trace: Vec<MarketFill>,
}

/// Runs the noon market in three phases (CK-473 rules 5c–5d):
/// 1. Stage ready visiting caravans from their home places.
/// 2. Run connected-component group markets in parallel via Rayon.
/// 3. Hand off caravans sequentially in group order then arrival order, returning each once to its
///    home list, and reconcile each place's daily ledger segment.
pub(crate) fn run_noon_market(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<NearbyPlace>>,
    now: u64,
    reservations: Option<&[PlaceEstateLocks]>,
    day: Option<&NoonDay<'_>>,
) -> Result<NoonMarketOutcome, DataError> {
    run_market(
        rules,
        state,
        prices,
        neighbours,
        now,
        reservations,
        day,
        false,
    )
}

/// The noon market of no given day: nobody digs, and no home keeps fuel for the days ahead.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn run_noon_market_traced(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<NearbyPlace>>,
    now: u64,
    reservations: Option<&[PlaceEstateLocks]>,
) -> Result<NoonMarketOutcome, DataError> {
    run_noon_market(rules, state, prices, neighbours, now, reservations, None)
}

/// Run the single synthetic opening market, always departing after its exchange.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn run_opening_market(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<NearbyPlace>>,
    now: u64,
) -> Result<NoonMarketOutcome, DataError> {
    run_market(rules, state, prices, neighbours, now, None, None, true)
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The three ordered phases share staging, parallel group assembly, and ledger reconciliation."
)]
fn run_market(
    rules: &Rules,
    state: &mut EconomyState,
    prices: &[Vec<u64>],
    neighbours: &BTreeMap<String, Vec<NearbyPlace>>,
    now: u64,
    reservations: Option<&[PlaceEstateLocks]>,
    day: Option<&NoonDay<'_>>,
    opening: bool,
) -> Result<NoonMarketOutcome, DataError> {
    let place_count = state.places.len();
    let goods_count = rules.goods.len();

    // Capture opening stored goods before any movement (read-only).
    let opening_stock = state
        .places
        .iter()
        .map(|place| crate::total_stored_goods(rules, place))
        .collect::<Result<Vec<_>, _>>()?;

    // Phase 1: Stage visiting caravans from their home places (rule 5c, 5d).
    // Staging runs before group validation so any staging error is reported before any market error.
    if opening && !state.culture_goods.is_empty() {
        crate::good_market::opening_trade_presence(rules, state, now).ok_or_else(|| {
            missing_data("market.presence".into(), "invalid opening market signals")
        })?;
    }
    let mut staged_visits = stage_visits(rules, state, now)?;

    if reservations.is_some_and(|locks| locks.len() != place_count) {
        return Err(missing_data(
            "swap.reservation".into(),
            "place dimensions differ",
        ));
    }
    if prices.len() != place_count {
        return Err(missing_data(
            "swap.prices".to_owned(),
            "price dimensions do not match places",
        ));
    }

    let cultures = state.culture_goods.clone();
    let mut presence = Vec::with_capacity(place_count);
    if !cultures.is_empty() {
        for place in &state.places {
            presence.push(
                place.market.day_presence(goods_count).ok_or_else(|| {
                    missing_data("market.presence".into(), "invalid saved snapshot")
                })?,
            );
        }
    }
    // Validate saved price dimensions (and dense clamps) in global place order before grouping
    // so noncontiguous connected components never invert first-place error precedence.
    if !opening && day.is_some_and(|day| day.date.day != 1) {
        for place in &state.places {
            crate::validate_saved_prices_for_step(rules, place, !cultures.is_empty())?;
        }
    }

    // Partition places into independent connected-component groups (rule 5).
    let (groups, adjacent, links) = connected_groups(&state.places, neighbours);

    // Keep staged expeditions' away cohorts visible to their home places throughout Phase 2
    // so household staffing, food demand, and daily price stepping do not count away crew as home.
    for list in &staged_visits {
        for visit in list {
            state.places[visit.home]
                .trade
                .staged_away
                .extend(visit.expedition.groups.iter().cloned());
        }
    }

    // Move each place's state, opening prices, locks and visits into its group bundle.
    let mut place_slots: Vec<Option<PlaceState>> = state.places.drain(..).map(Some).collect();
    let mut group_inputs = Vec::with_capacity(groups.len());
    for place_indices in &groups {
        let mut g_places = Vec::with_capacity(place_indices.len());
        let mut g_prices = Vec::with_capacity(place_indices.len());
        let mut g_locks = Vec::with_capacity(place_indices.len());
        let mut g_visits = Vec::with_capacity(place_indices.len());
        let mut g_presence = Vec::with_capacity(place_indices.len());
        for &global in place_indices {
            let mut place = place_slots[global]
                .take()
                .expect("each place belongs to exactly one group");
            let locks = if let Some(res) = reservations {
                res[global].clone()
            } else {
                PlaceEstateLocks::snapshot(&place, &state.contracts)
                    .ok_or_else(|| missing_data("swap.estate".into(), "invalid estate locks"))?
            };
            // What the homes can give depends on what is held for others today.
            crate::food_plan::tell(rules, &mut place, &locks);
            g_places.push(place);
            g_prices.push(prices[global].clone());
            g_locks.push(locks);
            g_visits.push(std::mem::take(&mut staged_visits[global]));
            if !cultures.is_empty() {
                g_presence.push(presence[global].clone());
            }
        }
        let local_len = place_indices.len();
        let mut local_adj = vec![vec![false; local_len]; local_len];
        for (la, &ga) in place_indices.iter().enumerate() {
            for (lb, &gb) in place_indices.iter().enumerate() {
                local_adj[la][lb] = adjacent[ga][gb];
            }
        }
        let beside = place_indices
            .iter()
            .map(|&global| {
                let links = links[global].iter();
                links
                    .filter_map(|other| place_indices.binary_search(other).ok())
                    .collect()
            })
            .collect();
        group_inputs.push(GroupInput {
            place_indices: place_indices.clone(),
            places: g_places,
            opening_prices: g_prices,
            locks: g_locks,
            visits: g_visits,
            presence: g_presence,
            local_adj,
            beside,
        });
    }

    // Phase 2: Work groups side by side on all cores with Rayon (rules 5a, 5b, 5c).
    // Rayon's `into_par_iter().collect()` preserves exact group order, so inspecting results in
    // order always reports the first failing group regardless of thread scheduling.
    let group_results: Vec<Result<GroupOutcome, DataError>> = group_inputs
        .into_par_iter()
        .map(|input| run_group_market(rules, &cultures, input, day, opening))
        .collect();

    let mut outcomes = Vec::with_capacity(group_results.len());
    for result in group_results {
        outcomes.push(result?);
    }

    // Reassemble places and flows in global place order before Phase 3 hand-off.
    let mut restored_places: Vec<Option<PlaceState>> = vec![None; place_count];
    let mut flows = vec![MarketStockFlow::new(goods_count); place_count];
    let mut dug = vec![vec![0; goods_count]; place_count];
    let mut all_trace = Vec::new();
    let mut handoff_bundles: Vec<(usize, PlaceDay)> = Vec::new();

    for outcome in outcomes {
        all_trace.extend(outcome.trace);
        for (&global, made) in outcome.place_indices.iter().zip(outcome.dug) {
            dug[global] = made;
        }
        for ((global, place), (day, flow)) in outcome
            .place_indices
            .into_iter()
            .zip(outcome.places)
            .zip(outcome.days.into_iter().zip(outcome.flows))
        {
            restored_places[global] = Some(place);
            flows[global] = flow;
            if let Some(day) = day
                && !day.visitors.is_empty()
            {
                handoff_bundles.push((global, day));
            }
        }
    }
    state.places = restored_places
        .into_iter()
        .map(|p| p.expect("every place returned from its group"))
        .collect();

    // Phase 3: Sequential hand-off in group order, destination order, then arrival order (rules 5c, 5d, 23).
    for (dest_global, mut day) in handoff_bundles {
        let finished_visits = finish_place_visitors_with_mode(
            rules,
            &mut state.places[dest_global],
            &mut day,
            &mut flows[dest_global],
            now,
            opening,
        )?;
        for visit in finished_visits {
            let list = &mut state.places[visit.home].trade.expeditions;
            let at = list
                .iter()
                .position(|other| other.number > visit.expedition.number)
                .unwrap_or(list.len());
            list.insert(at, visit.expedition);
        }
    }
    for place in &mut state.places {
        place.trade.staged_away.clear();
    }

    // Build and verify daily ledger segments.
    let mut segments = Vec::with_capacity(place_count);
    for (index, place) in state.places.iter().enumerate() {
        let mut entered =
            BTreeMap::from([("exchange receipts".into(), flows[index].entered.clone())]);
        if dug[index].iter().any(|&units| units > 0) {
            entered.insert(DUG.into(), std::mem::take(&mut dug[index]));
        }
        let segment = crate::daily_ledger::Segment {
            phase: crate::daily_ledger::Phase::Market,
            opening: opening_stock[index].clone(),
            entered,
            left: BTreeMap::from([("exchange payments".into(), flows[index].left.clone())]),
            closing: crate::total_stored_goods(rules, place)?,
        };
        if !segment.reconciles() {
            return Err(missing_data(
                "ledger.market".into(),
                "exchange stock movements do not reconcile",
            ));
        }
        segments.push(segment);
    }

    Ok(NoonMarketOutcome {
        segments,
        trace: all_trace,
    })
}

/// Phase 1: takes from every place the expeditions waiting at their destination that arrived
/// before `now` (by 11:00), grouped by destination in arrival order `(arrived, number)`.
pub(crate) fn stage_visits(
    rules: &Rules,
    state: &mut EconomyState,
    now: u64,
) -> Result<Vec<Vec<Visit>>, DataError> {
    let place_count = state.places.len();
    let mut visits: Vec<Vec<Visit>> = vec![Vec::new(); place_count];
    for home in 0..place_count {
        let mut index = 0;
        while index < state.places[home].trade.expeditions.len() {
            let expedition = &state.places[home].trade.expeditions[index];
            let ready = expedition.phase == crate::Phase::Waiting
                && !expedition.traded
                && expedition.arrived.is_some_and(|hour| hour < now);
            if !ready {
                index += 1;
                continue;
            }
            let destination = expedition.plan.destination as usize;
            if destination >= place_count {
                return Err(missing_data(
                    format!("expeditions.{}.destination", expedition.number),
                    "expedition destination is outside places",
                ));
            }
            let trader = expedition.trader as usize;
            if trader >= state.places[home].pops.len() {
                return Err(missing_data(
                    format!("expeditions.{}.trader", expedition.number),
                    "expedition trader is outside home pops",
                ));
            }
            if expedition.cargo.len() != rules.goods.len()
                || expedition.supplies.len() != rules.goods.len()
                || expedition.received.len() != rules.goods.len()
                || expedition.plan.wanted.len() != rules.goods.len()
            {
                return Err(missing_data(
                    format!("expeditions.{}.goods", expedition.number),
                    "expedition dimensions do not match goods",
                ));
            }
            let expedition = state.places[home].trade.expeditions.remove(index);
            visits[destination].push(Visit::new(rules, &state.places[home], home, expedition)?);
        }
    }
    for list in &mut visits {
        list.sort_by_key(|visit| (visit.expedition.arrived, visit.expedition.number));
    }
    Ok(visits)
}

/// The groups, the links between all places as a table, and the same links as a list for each place.
type LinkedGroups = (Vec<Vec<usize>>, Vec<Vec<bool>>, Vec<Vec<usize>>);

/// Partitions places into connected components under `< 4000` m neighbours, sorted by each group's
/// smallest place index, with places inside each group in global index order.
pub(super) fn connected_groups(
    places: &[PlaceState],
    neighbours: &BTreeMap<String, Vec<NearbyPlace>>,
) -> LinkedGroups {
    let count = places.len();
    let mut adjacent = vec![vec![false; count]; count];
    let mut links = vec![Vec::new(); count];
    for (a, place) in places.iter().enumerate() {
        if let Some(list) = neighbours.get(&place.id) {
            for other in list {
                if other.distance_m < 4000
                    && let Some(b) = places.iter().position(|p| p.id == other.id)
                    && a != b
                    && !adjacent[a][b]
                {
                    links[a].push(b);
                    links[b].push(a);
                    adjacent[a][b] = true;
                    adjacent[b][a] = true;
                }
            }
        }
    }
    let mut visited = vec![false; count];
    let mut groups = Vec::new();
    for start in 0..count {
        if visited[start] {
            continue;
        }
        let mut queue = VecDeque::new();
        let mut component = Vec::new();
        visited[start] = true;
        queue.push_back(start);
        while let Some(node) = queue.pop_front() {
            component.push(node);
            for (next, &linked) in adjacent[node].iter().enumerate() {
                if linked && !visited[next] {
                    visited[next] = true;
                    queue.push_back(next);
                }
            }
        }
        component.sort_unstable();
        groups.push(component);
    }
    (groups, adjacent, links)
}
