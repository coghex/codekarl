//! Independent `GroupMarket` clearing engine (one intact `impl`) and pop fuel heat targets.

use super::{
    BTreeMap, Bid, DataError, Destination, Exchange, MarketFill, Participant, ParticipantKind,
    PlaceDay, PlacePool, PlaceState, Route, RoutedReceipt, Rules, Sale, Want, asking_price,
    building_good_cap, capacity_bound, fuel, largest_remainder, live_species, missing_data,
    pop_store_limits, receipt_capacity_ml, volume_used, willing_price,
};

#[cfg(test)]
mod turn_demand_tests;

/// Cached seller valuation of a buyer's surplus goods (rules 15a, 19).
pub(super) struct SellerValuation {
    /// Total worth `B` to the seller of the buyer's maximum feasible payment basket.
    total_worth: u128,
    /// Buyer's surplus goods in payment priority order: `(good, buyer_surplus, seller_willing_price, max_units_seller_can_take)`.
    goods: Vec<(usize, u128, u128, u128)>,
}

/// Planned source debits for one side giving `units` of `good`.
struct SourceDebit {
    /// `(source, units)`: `source == 0` is personal store/account (or given-up job); `source > 0` is `building = source - 1`.
    sources: Vec<(usize, u64)>,
    /// Units leaving the pop's own store (freeing personal store volume).
    from_own_store: u64,
}

/// Planned payment leg into a seller.
struct PaymentLeg {
    good: usize,
    units: u64,
    buyer_debit: SourceDebit,
    /// For resident sellers: one or more `(to_building, units, route)` deliveries.
    /// Empty for caravan sellers.
    seller_deliveries: Vec<(Option<usize>, u64, Route)>,
}

/// Exact failure detail from `plan_seller_receipts` for zero-false-negative scan skipping.
#[derive(Clone, Copy)]
struct SellerReceiptFail {
    leg_index: usize,
    accepted: u64,
    exact_cap: bool,
}

type BuyerReceiptPlan = (Vec<Want>, Vec<(Option<usize>, u64, Route)>);

type SellerReceiptPlan = (Vec<Want>, Vec<Vec<(Option<usize>, u64, Route)>>);

/// Outcome of testing one quantity `q` during rule 18's descending scan.
enum PlanAttempt {
    Feasible(TradePlan),
    /// No quantity in `(next_q + 1)..=q` can be feasible.
    SkipTo(u64),
    TryNext,
}

/// Complete verified trade plan produced by rule 18's feasibility check and executed by `commit_trade`.
pub(super) struct TradePlan {
    sale_idx: usize,
    buyer: usize,
    quantity: u64,
    price: u128,
    pool_volume_ml: u128,
    pool_weight_g: u128,
    seller_debit: SourceDebit,
    /// For resident buyers: `(target_building, units, route)` into buyer's accounts. Empty for caravan buyers.
    buyer_deliveries: Vec<(Option<usize>, u64, Route)>,
    /// Updated buyer funded rows after receiving `quantity` (for resident buyers).
    buyer_final_rows: Option<Vec<Want>>,
    /// Updated seller funded rows after all payment legs (for resident sellers).
    seller_final_rows: Option<Vec<Want>>,
    /// Payment basket legs in buyer surplus order.
    payments: Vec<PaymentLeg>,
}

pub(super) struct GroupMarket<'a> {
    #[cfg(test)]
    pub(super) suppress_barred_record: bool,
    rules: &'a Rules,
    live: Vec<Option<usize>>,
    group_first_place: usize,
    global_places: &'a [usize],
    pub(super) places: Vec<PlaceState>,
    pub(super) days: Vec<PlaceDay>,
    local_adj: Vec<Vec<bool>>,
    pub(super) participants: Vec<Participant>,
    pub(super) sales: Vec<Sale>,
    posted_goods: Vec<Vec<bool>>,
    pub(super) trace: Vec<MarketFill>,
}

impl<'a> GroupMarket<'a> {
    fn mark_visit(&mut self, participant: usize, barred: bool) {
        let part = self.participants[participant];
        if let ParticipantKind::Caravan { visit_index, .. } = part.kind {
            let visit = &mut self.days[part.local_place].visitors[visit_index];
            if barred {
                visit.pool_barred = true;
            } else {
                visit.traded_today = true;
            }
        }
    }

    fn record_barred_bid(
        &mut self,
        sale_idx: usize,
        bid: &Bid,
        price: u128,
        valuation: &SellerValuation,
    ) -> Result<(), DataError> {
        #[cfg(test)]
        if self.suppress_barred_record {
            return Ok(());
        }
        let seller = self.sales[sale_idx].seller;
        if !self.participants[seller].is_caravan() && !self.participants[bid.buyer].is_caravan() {
            return Ok(());
        }
        let lp = self.sales[sale_idx].local_place;
        let remaining = self.days[lp].pool;
        self.days[lp].pool = PlacePool::for_place(self.rules, &self.places[lp]);
        let feasible =
            self.find_best_quantity(sale_idx, bid.buyer, price, Some(bid.want), true, valuation);
        self.days[lp].pool = remaining;
        if feasible?.is_some() {
            self.mark_visit(seller, true);
            self.mark_visit(bid.buyer, true);
        }
        Ok(())
    }

    pub(super) fn record_barred_closure(&mut self, sale_idx: usize) -> Result<(), DataError> {
        let sale = &self.sales[sale_idx];
        let (seller, good, ask, bids) = (sale.seller, sale.good, sale.ask, sale.bids.clone());
        for bid in bids {
            if !self.participants[seller].is_caravan() && !self.participants[bid.buyer].is_caravan()
            {
                continue;
            }
            let willing = self.participant_willing_price(bid.buyer, good);
            if willing < ask {
                continue;
            }
            let valuation = self.seller_valuation(bid.buyer, seller, good)?;
            if willing.min(valuation.total_worth).min(bid.quote) >= ask {
                self.record_barred_bid(sale_idx, &bid, ask, &valuation)?;
            }
        }
        Ok(())
    }
    pub(super) fn new(
        rules: &'a Rules,
        group_first_place: usize,
        global_places: &'a [usize],
        places: Vec<PlaceState>,
        days: Vec<PlaceDay>,
        local_adj: Vec<Vec<bool>>,
    ) -> Self {
        let mut participants = Vec::new();
        for (lp, place) in places.iter().enumerate() {
            for (p, pop) in place.pops.iter().enumerate() {
                participants.push(Participant {
                    local_place: lp,
                    kind: ParticipantKind::Pop(p),
                    status_pm: pop.consumption.status_pm,
                    turn_idx: 0,
                });
            }
        }
        for (lp, day) in days.iter().enumerate() {
            for (vi, visit) in day.visitors.iter().enumerate() {
                participants.push(Participant {
                    local_place: lp,
                    kind: ParticipantKind::Caravan {
                        visit_index: vi,
                        expedition_number: visit.expedition.number,
                    },
                    status_pm: visit.trader_status_pm,
                    turn_idx: 0,
                });
            }
        }
        // Rule 11: lowest status first; equal status: pops (places in economy order, pops in place
        // order), then caravans in rule 5d's arrival order.
        participants.sort_by_key(|p| {
            let inner = match p.kind {
                ParticipantKind::Pop(idx) => (0_u8, p.local_place, idx),
                ParticipantKind::Caravan { visit_index, .. } => (1_u8, p.local_place, visit_index),
            };
            (p.status_pm, inner)
        });
        for (idx, part) in participants.iter_mut().enumerate() {
            part.turn_idx = idx;
        }
        let posted_goods = vec![vec![false; rules.goods.len()]; participants.len()];
        Self {
            #[cfg(test)]
            suppress_barred_record: false,
            rules,
            live: live_species(rules),
            group_first_place,
            global_places,
            places,
            days,
            local_adj,
            participants,
            sales: Vec::new(),
            posted_goods,
            trace: Vec::new(),
        }
    }

    fn exchange_for(&self, lp: usize) -> Exchange<'_> {
        Exchange {
            rules: self.rules,
            estate_locks: Some(&self.days[lp].estate_locks),
            house: self.places[lp]
                .buildings
                .iter()
                .position(|b| b.storehouse_accounts.is_some()),
        }
    }

    fn day_price(&self, part: usize, good: usize) -> u128 {
        let lp = self.participants[part].local_place;
        u128::from(self.places[lp].prices_milli[good])
    }

    fn participant_target(&self, part: usize, good: usize) -> u128 {
        let p = self.participants[part];
        match p.kind {
            ParticipantKind::Pop(pop) => {
                let item = &self.rules.goods[good];
                let fuel_supply = item.category_supplied("fuel", 1);
                if fuel_supply > 0 {
                    self.days[p.local_place].book.fuel_target_heat[pop].div_ceil(fuel_supply)
                } else if item.clothing_person_days > 0 {
                    let cloth_supply = u128::from(item.clothing_person_days) * 10;
                    self.days[p.local_place].book.clothing_target_tenths[pop].div_ceil(cloth_supply)
                } else {
                    self.days[p.local_place].book.target[pop][good]
                }
            }
            ParticipantKind::Caravan { visit_index, .. } => u128::from(
                self.days[p.local_place].visitors[visit_index]
                    .expedition
                    .plan
                    .wanted[good],
            ),
        }
    }

    fn participant_want(&self, part: usize, good: usize) -> u128 {
        let p = self.participants[part];
        match p.kind {
            ParticipantKind::Pop(pop) => self.days[p.local_place].book.position(pop, good).want,
            ParticipantKind::Caravan { visit_index, .. } => {
                let visit = &self.days[p.local_place].visitors[visit_index];
                u128::from(
                    visit.expedition.plan.wanted[good]
                        .saturating_sub(visit.expedition.received[good]),
                )
            }
        }
    }

    fn turn_want(&self, part: usize, good: usize, wants: Option<&[u128]>) -> u128 {
        wants.map_or_else(|| self.participant_want(part, good), |wants| wants[good])
    }

    /// Total spare of `good` (personal + building parts respecting status reserves; for a caravan,
    /// only the cargo it brought).
    fn participant_spare(&self, part: usize, good: usize) -> Result<u128, DataError> {
        let p = self.participants[part];
        match p.kind {
            ParticipantKind::Pop(pop) => {
                let lp = p.local_place;
                let day = &self.days[lp];
                let mut total = day.book.raw_position(pop, good).spare;
                let exchange = self.exchange_for(lp);
                for b in 0..day.parts.spare.len() {
                    let nominal = day.parts.spare[b][pop][good];
                    if nominal > 0 {
                        let avail =
                            exchange.live_source_spare(&self.places[lp], b + 1, good, nominal)?;
                        total = total.saturating_add(avail);
                    }
                }
                Ok(total)
            }
            ParticipantKind::Caravan { visit_index, .. } => Ok(u128::from(
                self.days[p.local_place].visitors[visit_index].cargo[good],
            )),
        }
    }

    /// Surplus available to sell or pay with (rule 6, 13, 19):
    /// for a resident pop, `spare.saturating_sub(want)`; for a caravan, only the cargo it brought.
    pub(super) fn participant_surplus(&self, part: usize, good: usize) -> Result<u128, DataError> {
        self.turn_surplus(part, good, None)
    }

    fn turn_surplus(
        &self,
        part: usize,
        good: usize,
        wants: Option<&[u128]>,
    ) -> Result<u128, DataError> {
        let spare = self.participant_spare(part, good)?;
        if self.participants[part].is_caravan() {
            Ok(spare)
        } else {
            Ok(spare.saturating_sub(self.turn_want(part, good, wants)))
        }
    }

    fn participant_hungry(&self, part: usize) -> bool {
        let p = self.participants[part];
        match p.kind {
            ParticipantKind::Pop(pop) => self.days[p.local_place].book.hungry[pop],
            ParticipantKind::Caravan { .. } => false,
        }
    }

    /// Lowest active funded tier for `good` (CK-445, 0..=5), or `None` if not wanted.
    fn lowest_funded_tier(&self, part: usize, good: usize) -> Option<usize> {
        let p = self.participants[part];
        match p.kind {
            ParticipantKind::Caravan { .. } => (self.participant_want(part, good) > 0).then_some(0),
            ParticipantKind::Pop(pop) => {
                let day = &self.days[p.local_place];
                let rows = day.book.funded.as_ref()?.get(pop)?;
                let item = &self.rules.goods[good];
                let fuel_supply = item.category_supplied("fuel", 1);
                let cloth_supply = u128::from(item.clothing_person_days) * 10;
                let base = item.base_price;

                let mut best: Option<usize> = None;
                let mut surv_h = 0_u128;
                let mut surv_v = 0_u128;
                let mut surv_tier: Option<usize> = None;
                let mut comf_h = 0_u128;
                let mut comf_v = 0_u128;
                let mut comf_tier: Option<usize> = None;
                let mut cloth_u = 0_u128;
                let mut cloth_v = 0_u128;
                let mut cloth_tier: Option<usize> = None;

                for row in rows {
                    match row.destination {
                        Destination::Fuel if fuel_supply > 0 && row.funded > 0 => {
                            surv_h = surv_h.saturating_add(row.funded);
                            surv_v = surv_v.saturating_add(row.funded_value);
                            surv_tier = Some(surv_tier.map_or(row.tier, |t| t.min(row.tier)));
                        }
                        Destination::ComfortFuel if fuel_supply > 0 && row.funded > 0 => {
                            comf_h = comf_h.saturating_add(row.funded);
                            comf_v = comf_v.saturating_add(row.funded_value);
                            comf_tier = Some(comf_tier.map_or(row.tier, |t| t.min(row.tier)));
                        }
                        Destination::Clothing if cloth_supply > 0 && row.funded > 0 => {
                            cloth_u = cloth_u.saturating_add(row.funded);
                            cloth_v = cloth_v.saturating_add(row.funded_value);
                            cloth_tier = Some(cloth_tier.map_or(row.tier, |t| t.min(row.tier)));
                        }
                        Destination::Household(g)
                        | Destination::Herd { good: g, .. }
                        | Destination::BuildingInput { good: g, .. }
                        | Destination::Job { good: g, .. }
                            if g == good && row.funded > 0 =>
                        {
                            best = Some(best.map_or(row.tier, |t| t.min(row.tier)));
                        }
                        _ => {}
                    }
                }
                if fuel_supply > 0
                    && crate::budget::fuel_loads(surv_h, surv_v, fuel_supply, base) > 0
                    && let Some(t) = surv_tier
                {
                    best = Some(best.map_or(t, |cur| cur.min(t)));
                }
                if fuel_supply > 0
                    && crate::budget::fuel_loads(comf_h, comf_v, fuel_supply, base) > 0
                    && let Some(t) = comf_tier
                {
                    best = Some(best.map_or(t, |cur| cur.min(t)));
                }
                if cloth_supply > 0
                    && crate::budget::fuel_loads(cloth_u, cloth_v, cloth_supply, base) > 0
                    && let Some(t) = cloth_tier
                {
                    best = Some(best.map_or(t, |cur| cur.min(t)));
                }
                best
            }
        }
    }

    fn participant_willing_price(&self, part: usize, good: usize) -> u128 {
        self.turn_willing_price(part, good, None)
    }

    fn turn_willing_price(&self, part: usize, good: usize, wants: Option<&[u128]>) -> u128 {
        let want = self.turn_want(part, good, wants);
        if want == 0 {
            return 0;
        }
        let target = self.participant_target(part, good);
        let d = self.day_price(part, good);
        willing_price(d, target, want)
    }

    pub(super) fn participant_asking_price(&self, part: usize, good: usize, surplus: u128) -> u128 {
        let d = self.day_price(part, good);
        if self.participants[part].is_caravan() {
            // Rule 8: a caravan's cargo asks D * 500 / 1000.
            asking_price(d, 0, surplus)
        } else {
            let target = self.participant_target(part, good);
            asking_price(d, target, surplus)
        }
    }

    /// Whether `buyer` may bid on `sale` (rule 14).
    fn may_bid(&self, buyer: usize, sale: &Sale) -> bool {
        if buyer == sale.seller || sale.amount == 0 {
            return false;
        }
        let b = self.participants[buyer];
        match b.kind {
            ParticipantKind::Pop(_) => {
                b.local_place == sale.local_place || self.local_adj[b.local_place][sale.local_place]
            }
            ParticipantKind::Caravan { .. } => b.local_place == sale.local_place,
        }
    }

    /// Returns whether `lp`'s remaining pool can still fit at least one unit of `good` together
    /// with at least one unit of some single good `seller` wants (Rule 3).
    fn pool_can_fit_sale(
        &self,
        lp: usize,
        seller: usize,
        good: usize,
        wants: Option<&[u128]>,
    ) -> bool {
        let pool = self.days[lp].pool;
        let sold = &self.rules.goods[good];
        let sv = u128::from(sold.volume_ml);
        let sw = u128::from(sold.weight_g);
        if sv > pool.volume_ml || sw > pool.weight_g {
            return false;
        }
        let mut has_want = false;
        for g in 0..self.rules.goods.len() {
            if g == good || self.turn_want(seller, g, wants) == 0 {
                continue;
            }
            has_want = true;
            let pv = u128::from(self.rules.goods[g].volume_ml);
            let pw = u128::from(self.rules.goods[g].weight_g);
            if sv.saturating_add(pv) <= pool.volume_ml && sw.saturating_add(pw) <= pool.weight_g {
                return true;
            }
        }
        !has_want
    }

    /// Runs market rounds until a full round posts no new sale and makes zero trades
    /// (CK-473 rule 21 as clarified by owner to match r189/r191 'no transactions').
    pub(super) fn run(&mut self) -> Result<(), DataError> {
        let mut round = 0_usize;
        let mut wants = vec![0; self.rules.goods.len()];
        loop {
            round += 1;
            let mut sales_posted = 0_usize;
            for part in 0..self.participants.len() {
                let participant = self.participants[part];
                let turn_wants = match participant.kind {
                    ParticipantKind::Pop(pop) => {
                        self.days[participant.local_place]
                            .book
                            .fill_turn_wants(pop, &mut wants);
                        Some(wants.as_slice())
                    }
                    ParticipantKind::Caravan { .. } => None,
                };
                if self.post_sale_turn(part, turn_wants)? {
                    sales_posted += 1;
                }
                self.place_bid_turn(round, part, turn_wants)?;
            }
            let trades = self.settle_round(round)?;
            if sales_posted == 0 && trades == 0 {
                break;
            }
        }
        Ok(())
    }

    /// Posts the participant's biggest unposted surplus good (rule 13).
    /// Returns `true` if a new sale was posted.
    fn post_sale_turn(&mut self, part: usize, wants: Option<&[u128]>) -> Result<bool, DataError> {
        let lp = self.participants[part].local_place;
        let goods_count = self.rules.goods.len();
        let mut best: Option<(u128, usize, u128)> = None;
        for good in 0..goods_count {
            if self.posted_goods[part][good] {
                continue;
            }
            if !self.pool_can_fit_sale(lp, part, good, wants) {
                continue;
            }
            let surplus = self.turn_surplus(part, good, wants)?;
            if surplus == 0 {
                continue;
            }
            let value = surplus.saturating_mul(self.day_price(part, good));
            if best.is_none_or(|(best_val, best_good, _)| {
                value > best_val || (value == best_val && good < best_good)
            }) {
                best = Some((value, good, surplus));
            }
        }
        if let Some((_, good, surplus)) = best {
            let ask = self.participant_asking_price(part, good, surplus);
            let id = self.sales.len();
            self.sales.push(Sale {
                id,
                seller: part,
                local_place: lp,
                good,
                ask,
                amount: surplus,
                bids: Vec::new(),
            });
            self.posted_goods[part][good] = true;
            return Ok(true);
        }
        Ok(false)
    }

    /// Places at most one bid on an open sale for the highest-priority wanted good (rules 14–15b).
    /// Per owner direction (Option A), buyers skip unavailable goods across tiers (necessities first,
    /// then niceties/luxuries), holding tier 1/2 bids until Round 2+ when any tier-0 necessity is
    /// unmet so higher-status sellers can post Round-1 necessities first.
    fn place_bid_turn(
        &mut self,
        round: usize,
        buyer: usize,
        wants: Option<&[u128]>,
    ) -> Result<(), DataError> {
        let goods_count = self.rules.goods.len();
        let hungry = self.participant_hungry(buyer);
        let mut candidates: Vec<(usize, u128, usize, u128)> = Vec::new();
        for good in 0..goods_count {
            if hungry && self.rules.goods[good].kcal == 0 {
                continue;
            }
            let want = self.turn_want(buyer, good, wants);
            if want == 0 {
                continue;
            }
            let Some(tier) = self.lowest_funded_tier(buyer, good) else {
                continue;
            };
            let spare = self.participant_spare(buyer, good)?;
            let gap = want.saturating_sub(spare);
            let gap_val = gap.saturating_mul(self.day_price(buyer, good));
            candidates.push((tier, gap_val, good, want));
        }
        // Lowest funded tier first, then biggest gap valued at D, then lowest good index.
        candidates.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));

        let hold_comforts = round == 1 && candidates.first().is_some_and(|c| c.0 < 4);
        for (tier, _, good, want) in candidates {
            if hold_comforts && tier >= 4 {
                break;
            }
            let w = self.turn_willing_price(buyer, good, wants);
            if w == 0 {
                continue;
            }
            let mut best_sale: Option<(u128, usize, u128)> = None;
            for sale_idx in 0..self.sales.len() {
                if self.sales[sale_idx].good != good || !self.may_bid(buyer, &self.sales[sale_idx])
                {
                    continue;
                }
                let ask = self.sales[sale_idx].ask;
                let sale_id = self.sales[sale_idx].id;
                if w < ask {
                    continue;
                }
                if best_sale.is_some_and(|(best_ask, best_id, _)| {
                    ask > best_ask || (ask == best_ask && sale_id >= best_id)
                }) {
                    continue;
                }
                let seller = self.sales[sale_idx].seller;
                let valuation = self.seller_valuation(buyer, seller, good)?;
                let quote = w.min(valuation.total_worth);
                if quote < ask {
                    continue;
                }
                // Rule 15b: some positive quantity must be feasible at `ask` ignoring the pool.
                if self
                    .find_best_quantity(sale_idx, buyer, ask, Some(want), false, &valuation)?
                    .is_some()
                {
                    best_sale = Some((ask, sale_id, quote));
                }
            }
            if let Some((_, sale_idx, quote)) = best_sale {
                self.sales[sale_idx].bids.push(Bid { buyer, quote, want });
                return Ok(());
            }
        }
        Ok(())
    }

    /// Settles all bids of the round in sale posting order, one winner at a time (rules 16–20).
    pub(super) fn settle_round(&mut self, round: usize) -> Result<usize, DataError> {
        let mut trades = 0_usize;
        for sale_idx in 0..self.sales.len() {
            while self.sales[sale_idx].amount > 0 && !self.sales[sale_idx].bids.is_empty() {
                let good = self.sales[sale_idx].good;
                let seller = self.sales[sale_idx].seller;
                let ask = self.sales[sale_idx].ask;
                // Keep sale amount synced with seller's remaining surplus.
                let seller_surplus = self.participant_surplus(seller, good)?;
                if seller_surplus < self.sales[sale_idx].amount {
                    self.sales[sale_idx].amount = seller_surplus;
                }
                if self.sales[sale_idx].amount == 0 {
                    break;
                }

                // Rule 16: re-quote every remaining bid before each winner and drop infeasible bids.
                let pending = std::mem::take(&mut self.sales[sale_idx].bids);
                let mut live_bids: Vec<(Bid, u128, SellerValuation)> =
                    Vec::with_capacity(pending.len());
                for bid in pending {
                    let w = self.participant_willing_price(bid.buyer, good);
                    if w < ask {
                        continue;
                    }
                    let valuation = self.seller_valuation(bid.buyer, seller, good)?;
                    let requote = w.min(valuation.total_worth).min(bid.quote);
                    if requote < ask {
                        continue;
                    }
                    // Drop if no positive quantity is feasible at `ask` ignoring the pool.
                    if self
                        .find_best_quantity(
                            sale_idx,
                            bid.buyer,
                            ask,
                            Some(bid.want),
                            false,
                            &valuation,
                        )?
                        .is_none()
                    {
                        continue;
                    }
                    live_bids.push((bid, requote, valuation));
                }

                if live_bids.is_empty() {
                    break;
                }

                // Rank: highest re-quote first; ties: higher status first, then turn order (rule 16).
                live_bids.sort_by(|a, b| {
                    let status_a = self.participants[a.0.buyer].status_pm;
                    let status_b = self.participants[b.0.buyer].status_pm;
                    let turn_a = self.participants[a.0.buyer].turn_idx;
                    let turn_b = self.participants[b.0.buyer].turn_idx;
                    b.1.cmp(&a.1)
                        .then(status_b.cmp(&status_a))
                        .then(turn_a.cmp(&turn_b))
                });

                // Rule 17: second-price from live re-quotes, or ask when lone live bid.
                let price = live_bids.get(1).map_or(ask, |second| second.1).max(ask);

                // Winner is live_bids[0]; keep the remaining live bids for the next iteration.
                let mut iter = live_bids.into_iter();
                let (winner_bid, _, winner_val) = iter.next().expect("live_bids is non-empty");
                self.sales[sale_idx].bids = iter.map(|(b, _, _)| b).collect();

                // Rule 18: greatest feasible quantity including the pool.
                if let Some(plan) = self.find_best_quantity(
                    sale_idx,
                    winner_bid.buyer,
                    price,
                    Some(winner_bid.want),
                    true,
                    &winner_val,
                )? {
                    self.commit_trade(round, plan)?;
                    trades += 1;
                } else {
                    self.record_barred_bid(sale_idx, &winner_bid, price, &winner_val)?;
                    // Rule 3: if the seller's place pool can no longer fit any trade on this sale,
                    // close it so later rounds do not trap neighbour buyers on an exhausted place.
                    let sale_place = self.sales[sale_idx].local_place;
                    if !self.pool_can_fit_sale(sale_place, seller, good, None) {
                        self.record_barred_closure(sale_idx)?;
                        self.sales[sale_idx].amount = 0;
                        break;
                    }
                }
            }
            // Clear any leftover bids at the end of the round.
            self.sales[sale_idx].bids.clear();
        }
        Ok(trades)
    }

    /// Computes seller's valuation `B` of the buyer's maximum payment basket (rules 10, 15a, 19).
    #[expect(
        clippy::too_many_lines,
        reason = "Values buyer surplus goods in D-order against both resident funded routes and caravan plans."
    )]
    pub(super) fn seller_valuation(
        &self,
        buyer: usize,
        seller: usize,
        sale_good: usize,
    ) -> Result<SellerValuation, DataError> {
        let goods_count = self.rules.goods.len();
        let mut buyer_surpluses: Vec<(u128, usize, u128)> = Vec::new();
        for g in 0..goods_count {
            if g == sale_good {
                continue;
            }
            let s = self.participant_surplus(buyer, g)?;
            if s > 0 {
                let val_d = s.saturating_mul(self.day_price(buyer, g));
                buyer_surpluses.push((val_d, g, s));
            }
        }
        // Buyer's surplus goods ordered biggest surplus by buyer's D first, then good index.
        buyer_surpluses.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

        // Determine whether a resident seller's live-animal sale pays into a building (no personal
        // given-up-job animals on offer, so every unit comes from a building herd).
        let building_only_live_sale = match self.participants[seller].kind {
            ParticipantKind::Pop(sp) => {
                self.live[sale_good].is_some()
                    && self.days[self.participants[seller].local_place]
                        .book
                        .position(sp, sale_good)
                        .spare
                        == 0
            }
            ParticipantKind::Caravan { .. } => false,
        };

        let mut total_worth = 0_u128;
        let mut goods = Vec::new();

        match self.participants[seller].kind {
            ParticipantKind::Pop(sp) => {
                let slp = self.participants[seller].local_place;
                let mut sim_rows = self.days[slp]
                    .book
                    .funded
                    .as_ref()
                    .and_then(|rows| rows.get(sp))
                    .cloned()
                    .unwrap_or_default();
                let has_jobs = !self.places[slp].trade.jobs.is_empty();
                let mut job_lacks: Vec<Vec<u64>> = if has_jobs {
                    self.places[slp]
                        .trade
                        .jobs
                        .iter()
                        .map(|job| {
                            (0..goods_count)
                                .map(|g| {
                                    self.live[g].map_or_else(|| job.lack(g), |s| job.animal_lack(s))
                                })
                                .collect()
                        })
                        .collect()
                } else {
                    Vec::new()
                };

                for (_, g, buyer_surplus) in buyer_surpluses {
                    let w_seller = self.participant_willing_price(seller, g);
                    if w_seller == 0 {
                        continue;
                    }
                    let building_payment = building_only_live_sale && self.live[g].is_none();
                    let data = &self.rules.goods[g];
                    let route = crate::budget::route(
                        &sim_rows,
                        g,
                        (
                            data.category_supplied("fuel", 1),
                            u128::from(data.clothing_person_days) * 10,
                        ),
                        data.base_price,
                        buyer_surplus,
                        u128::MAX,
                        building_payment,
                        0,
                        |dest| match dest {
                            Destination::Job { job, good, .. } => u128::from(job_lacks[job][good]),
                            Destination::Herd { .. } | Destination::BuildingInput { .. } => {
                                u128::MAX
                            }
                            _ => 0,
                        },
                    )?;
                    if route.units == 0 {
                        continue;
                    }
                    for &(dest, amount) in &route.deliveries {
                        if let Destination::Job { job, good, .. } = dest {
                            let amt = u64::try_from(amount).unwrap_or(u64::MAX);
                            job_lacks[job][good] = job_lacks[job][good].saturating_sub(amt);
                        }
                    }
                    sim_rows = route.rows;
                    total_worth = total_worth.saturating_add(route.units.saturating_mul(w_seller));
                    goods.push((g, buyer_surplus, w_seller, route.units));
                }
            }
            ParticipantKind::Caravan { visit_index, .. } => {
                let slp = self.participants[seller].local_place;
                let visit = &self.days[slp].visitors[visit_index];
                for (_, g, buyer_surplus) in buyer_surpluses {
                    let w_seller = self.participant_willing_price(seller, g);
                    if w_seller == 0 {
                        continue;
                    }
                    let seller_want = u128::from(
                        visit.expedition.plan.wanted[g]
                            .saturating_sub(visit.expedition.received[g]),
                    );
                    let take = buyer_surplus.min(seller_want);
                    if take == 0 {
                        continue;
                    }
                    total_worth = total_worth.saturating_add(take.saturating_mul(w_seller));
                    goods.push((g, buyer_surplus, w_seller, take));
                }
            }
        }

        Ok(SellerValuation { total_worth, goods })
    }

    /// Rule 18 descending scan: finds the greatest feasible whole quantity `q` in `1..=cap`,
    /// using mathematically exact upper bounds and step skips that never skip a feasible `q`.
    pub(super) fn find_best_quantity(
        &self,
        sale_idx: usize,
        buyer: usize,
        price: u128,
        bid_want_cap: Option<u128>,
        check_pool: bool,
        valuation: &SellerValuation,
    ) -> Result<Option<TradePlan>, DataError> {
        let sale = &self.sales[sale_idx];
        let good = sale.good;
        let seller = sale.seller;

        let mut buyer_want = self.participant_want(buyer, good);
        if let Some(limit) = bid_want_cap {
            buyer_want = buyer_want.min(limit);
        }
        let seller_avail = sale.amount.min(self.participant_surplus(seller, good)?);
        let mut cap = buyer_want.min(seller_avail);
        if cap == 0 {
            return Ok(None);
        }

        if price > 0 {
            cap = cap.min(valuation.total_worth / price);
            if cap == 0 {
                return Ok(None);
            }
        }

        // Exact safe buyer room upper bound (never skips a feasible q).
        match self.participants[buyer].kind {
            ParticipantKind::Caravan { visit_index, .. } => {
                let visit = &self.days[self.participants[buyer].local_place].visitors[visit_index];
                let bound = capacity_bound(self.rules, &visit.expedition, good)
                    .min(u128::from(crate::expedition::MOST_UNITS));
                cap = cap.min(bound);
            }
            ParticipantKind::Pop(bp) => {
                let blp = self.participants[buyer].local_place;
                let max_room = self.max_buyer_room_upper_bound(blp, bp, good, valuation)?;
                cap = cap.min(max_room);
            }
        }
        if cap == 0 {
            return Ok(None);
        }

        // Exact safe pool upper bound: pool volume and weight are monotonically non-decreasing in q.
        if check_pool {
            let pool = self.days[sale.local_place].pool;
            let vol = u128::from(self.rules.goods[good].volume_ml);
            let wt = u128::from(self.rules.goods[good].weight_g);
            if vol > 0 {
                cap = cap.min(pool.volume_ml / vol);
            }
            if wt > 0 {
                cap = cap.min(pool.weight_g / wt);
            }
            if cap == 0 {
                return Ok(None);
            }
            if price > 0 {
                let mut max_pool_pay_val = 0_u128;
                for &(pg, _, w_s, max_u) in &valuation.goods {
                    let pv = u128::from(self.rules.goods[pg].volume_ml);
                    let pw = u128::from(self.rules.goods[pg].weight_g);
                    let mut u_bound = max_u;
                    if pv > 0 {
                        u_bound = u_bound.min(pool.volume_ml / pv);
                    }
                    if pw > 0 {
                        u_bound = u_bound.min(pool.weight_g / pw);
                    }
                    max_pool_pay_val = max_pool_pay_val.saturating_add(u_bound.saturating_mul(w_s));
                }
                cap = cap.min(max_pool_pay_val / price);
                if cap == 0 {
                    return Ok(None);
                }
            }
            // Binary search exact pool ceiling if `cap` exceeds pool.
            let cap_u64 = u64::try_from(cap).unwrap_or(u64::MAX);
            if !self.fits_pool_for(sale_idx, price, cap_u64, valuation)? {
                let mut lo = 0_u64;
                let mut hi = cap_u64;
                while lo + 1 < hi {
                    let mid = lo + (hi - lo) / 2;
                    if self.fits_pool_for(sale_idx, price, mid, valuation)? {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                cap = u128::from(lo);
                if cap == 0 {
                    return Ok(None);
                }
            }
        }

        let Ok(mut q) = u64::try_from(cap) else {
            return Ok(None);
        };
        while q >= 1 {
            match self.plan_trade_detailed(sale_idx, buyer, price, q, check_pool, valuation)? {
                PlanAttempt::Feasible(plan) => return Ok(Some(plan)),
                PlanAttempt::SkipTo(next_q) => {
                    q = next_q.min(q - 1);
                }
                PlanAttempt::TryNext => {
                    q -= 1;
                }
            }
        }
        Ok(None)
    }

    /// Exact safe upper bound on how many units of `good` a resident buyer could possibly receive,
    /// assuming the entire `valuation.goods` basket leaves its personal/building stores.
    fn max_buyer_room_upper_bound(
        &self,
        lp: usize,
        pop: usize,
        good: usize,
        valuation: &SellerValuation,
    ) -> Result<u128, DataError> {
        let place = &self.places[lp];
        let day = &self.days[lp];
        let Some(rows) = day.book.funded.as_ref().and_then(|rows| rows.get(pop)) else {
            return Ok(0);
        };
        let people = Exchange::people(place, pop)?;
        let (_, capacity) = pop_store_limits(self.rules, people, good)?;
        let mut used_ml = volume_used(self.rules, &place.pops[pop].stock, None)?;
        for &(pg, _, _, max_u) in &valuation.goods {
            if self.live[pg].is_none() && !self.rules.goods[pg].stacked_outside {
                let avail = day
                    .estate_locks
                    .personal_available(pop, pg, place.pops[pop].stock[pg])
                    .ok_or_else(|| missing_data("swap.estate".into(), "invalid personal lock"))?;
                let freed_u = max_u.min(u128::from(avail));
                used_ml = used_ml.saturating_sub(
                    freed_u.saturating_mul(u128::from(self.rules.goods[pg].volume_ml)),
                );
            }
        }
        let max_free = capacity.saturating_sub(used_ml);
        let mut total =
            self.pop_store_room_from(people, good, place.pops[pop].stock[good], max_free)?;
        for row in rows {
            match row.destination {
                Destination::Job {
                    job,
                    good: g,
                    species,
                } if g == good => {
                    let lack = place.trade.jobs.get(job).map_or(0, |j| {
                        u128::from(species.map_or_else(|| j.lack(g), |s| j.animal_lack(s)))
                    });
                    total = total.saturating_add(row.funded.min(lack));
                }
                Destination::Herd { good: g, .. } if g == good => {
                    total = total.saturating_add(row.funded);
                }
                Destination::BuildingInput { good: g, .. } if g == good => {
                    total = total.saturating_add(row.funded);
                }
                _ => {}
            }
        }
        // CK-430 symmetry: when paying for a non-animal good solely in heads drawn from owned
        // building herds, `plan_buyer_receipt` delivers into those buildings' communal stores.
        if self.live[good].is_none()
            && valuation
                .goods
                .iter()
                .any(|&(pg, _, _, _)| self.live[pg].is_some())
        {
            for (b, building) in place.buildings.iter().enumerate() {
                let owns_herd = valuation.goods.iter().any(|&(pg, _, _, _)| {
                    self.live[pg].is_some() && day.parts.spare[b][pop][pg] > 0
                });
                if !owns_herd {
                    continue;
                }
                let b_used = volume_used(self.rules, &building.stock, None)?;
                let b_cap = receipt_capacity_ml(self.rules, building)?;
                let b_free = b_cap.saturating_sub(b_used);
                let b_room =
                    self.building_store_room_from(building, good, building.stock[good], b_free)?;
                total = total.saturating_add(b_room);
            }
        }
        Ok(total)
    }

    /// Fast arithmetic check of whether `q` and its payment basket fit the seller's place pool.
    fn fits_pool_for(
        &self,
        sale_idx: usize,
        price: u128,
        q: u64,
        valuation: &SellerValuation,
    ) -> Result<bool, DataError> {
        let sale = &self.sales[sale_idx];
        let good = sale.good;
        let pool = self.days[sale.local_place].pool;
        let Some(cost) = u128::from(q).checked_mul(price) else {
            return Ok(false);
        };
        let Some(mut vol) = u128::from(q).checked_mul(u128::from(self.rules.goods[good].volume_ml))
        else {
            return Ok(false);
        };
        let Some(mut wt) = u128::from(q).checked_mul(u128::from(self.rules.goods[good].weight_g))
        else {
            return Ok(false);
        };
        if !pool.fits(vol, wt) {
            return Ok(false);
        }
        if cost == 0 {
            return Ok(true);
        }
        let Some(basket) = self.build_payment_basket(sale.seller, good, cost, valuation)? else {
            return Ok(false);
        };
        for (pg, pu) in basket {
            let Some(v) = u128::from(pu)
                .checked_mul(u128::from(self.rules.goods[pg].volume_ml))
                .and_then(|v| vol.checked_add(v))
            else {
                return Ok(false);
            };
            let Some(w) = u128::from(pu)
                .checked_mul(u128::from(self.rules.goods[pg].weight_g))
                .and_then(|w| wt.checked_add(w))
            else {
                return Ok(false);
            };
            vol = v;
            wt = w;
            if !pool.fits(vol, wt) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Builds the exact payment basket for `cost` using rule 10 and rule 19.
    #[expect(
        clippy::too_many_lines,
        reason = "Builds resident funded-route and caravan payment baskets with exact rule 10 fuel rounding."
    )]
    fn build_payment_basket(
        &self,
        seller: usize,
        good: usize,
        cost: u128,
        valuation: &SellerValuation,
    ) -> Result<Option<Vec<(usize, u64)>>, DataError> {
        let mut basket_items: Vec<(usize, u64)> = Vec::new();
        let mut remaining = cost;
        if remaining == 0 {
            return Ok(Some(basket_items));
        }
        match self.participants[seller].kind {
            ParticipantKind::Pop(sp) => {
                let slp = self.participants[seller].local_place;
                let building_only_live_sale =
                    self.live[good].is_some() && self.days[slp].book.position(sp, good).spare == 0;
                let mut sim_rows = self.days[slp]
                    .book
                    .funded
                    .as_ref()
                    .and_then(|rows| rows.get(sp))
                    .cloned()
                    .unwrap_or_default();
                let goods_count = self.rules.goods.len();
                let has_jobs = !self.places[slp].trade.jobs.is_empty();
                let mut job_lacks: Vec<Vec<u64>> = if has_jobs {
                    self.places[slp]
                        .trade
                        .jobs
                        .iter()
                        .map(|job| {
                            (0..goods_count)
                                .map(|g| {
                                    self.live[g].map_or_else(|| job.lack(g), |s| job.animal_lack(s))
                                })
                                .collect()
                        })
                        .collect()
                } else {
                    Vec::new()
                };

                for &(pg, buyer_surplus, w_seller, _) in &valuation.goods {
                    if remaining == 0 {
                        break;
                    }
                    let need = remaining.div_ceil(w_seller);
                    let cap_u = need.min(buyer_surplus);
                    if cap_u == 0 {
                        continue;
                    }
                    let building_payment = building_only_live_sale && self.live[pg].is_none();
                    let data = &self.rules.goods[pg];
                    let route = crate::budget::route(
                        &sim_rows,
                        pg,
                        (
                            data.category_supplied("fuel", 1),
                            u128::from(data.clothing_person_days) * 10,
                        ),
                        data.base_price,
                        cap_u,
                        u128::MAX,
                        building_payment,
                        0,
                        |dest| match dest {
                            Destination::Job { job, good, .. } => u128::from(job_lacks[job][good]),
                            Destination::Herd { .. } | Destination::BuildingInput { .. } => {
                                u128::MAX
                            }
                            _ => 0,
                        },
                    )?;
                    if route.units == 0 {
                        continue;
                    }
                    let Ok(take_u64) = u64::try_from(route.units) else {
                        return Ok(None);
                    };
                    for &(dest, amount) in &route.deliveries {
                        if let Destination::Job { job, good, .. } = dest {
                            let amt = u64::try_from(amount).unwrap_or(u64::MAX);
                            job_lacks[job][good] = job_lacks[job][good].saturating_sub(amt);
                        }
                    }
                    sim_rows = route.rows;
                    remaining = remaining.saturating_sub(route.units.saturating_mul(w_seller));
                    basket_items.push((pg, take_u64));
                }
            }
            ParticipantKind::Caravan { .. } => {
                for &(pg, _, w_seller, max_take) in &valuation.goods {
                    if remaining == 0 {
                        break;
                    }
                    let need = remaining.div_ceil(w_seller);
                    let take = need.min(max_take);
                    if take == 0 {
                        continue;
                    }
                    let Ok(take_u64) = u64::try_from(take) else {
                        return Ok(None);
                    };
                    remaining = remaining.saturating_sub(take.saturating_mul(w_seller));
                    basket_items.push((pg, take_u64));
                }
            }
        }
        if remaining > 0 {
            return Ok(None);
        }
        Ok(Some(basket_items))
    }

    /// Tests whether a single whole quantity `q` at `price` is feasible under every rule 18 test
    /// (with pool optional for bid/re-quote screening), returning either the exact plan or an
    /// exact safe skip bound for the descending scan.
    #[expect(
        clippy::too_many_lines,
        reason = "Feasibility tests basket, pool, both sides' store/route room, and caravan packing together."
    )]
    fn plan_trade_detailed(
        &self,
        sale_idx: usize,
        buyer: usize,
        price: u128,
        q: u64,
        check_pool: bool,
        valuation: &SellerValuation,
    ) -> Result<PlanAttempt, DataError> {
        let sale = &self.sales[sale_idx];
        let good = sale.good;
        let seller = sale.seller;
        let cost = u128::from(q)
            .checked_mul(price)
            .ok_or_else(|| missing_data("market.cost".into(), "trade cost overflow"))?;

        // 1. Build payment basket (rule 19) using rule 10's unified row allocation.
        let Some(basket_items) = self.build_payment_basket(seller, good, cost, valuation)? else {
            return Ok(PlanAttempt::TryNext);
        };

        // 2. Arithmetic pool check (rule 3, before any caravan packing).
        let mut pool_volume_ml = u128::from(q)
            .checked_mul(u128::from(self.rules.goods[good].volume_ml))
            .ok_or_else(|| missing_data("market.pool".into(), "volume overflow"))?;
        let mut pool_weight_g = u128::from(q)
            .checked_mul(u128::from(self.rules.goods[good].weight_g))
            .ok_or_else(|| missing_data("market.pool".into(), "weight overflow"))?;
        for &(pg, pu) in &basket_items {
            pool_volume_ml = pool_volume_ml
                .checked_add(
                    u128::from(pu)
                        .checked_mul(u128::from(self.rules.goods[pg].volume_ml))
                        .ok_or_else(|| missing_data("market.pool".into(), "volume overflow"))?,
                )
                .ok_or_else(|| missing_data("market.pool".into(), "volume overflow"))?;
            pool_weight_g = pool_weight_g
                .checked_add(
                    u128::from(pu)
                        .checked_mul(u128::from(self.rules.goods[pg].weight_g))
                        .ok_or_else(|| missing_data("market.pool".into(), "weight overflow"))?,
                )
                .ok_or_else(|| missing_data("market.pool".into(), "weight overflow"))?;
        }
        if check_pool
            && !self.days[sale.local_place]
                .pool
                .fits(pool_volume_ml, pool_weight_g)
        {
            return Ok(PlanAttempt::TryNext);
        }

        // 3. Plan source debits for seller giving `q` and buyer giving `basket_items`.
        let Some(seller_debit) = self.plan_source_debit(seller, good, q)? else {
            return Ok(PlanAttempt::TryNext);
        };
        let mut buyer_debits = Vec::with_capacity(basket_items.len());
        for &(pg, pu) in &basket_items {
            let Some(debit) = self.plan_source_debit(buyer, pg, pu)? else {
                return Ok(PlanAttempt::TryNext);
            };
            buyer_debits.push(debit);
        }

        // 4. Arithmetic check: resident buyer receipt room AFTER basket leaves buyer (rule 18).
        let (buyer_final_rows, buyer_deliveries) = match self.participants[buyer].kind {
            ParticipantKind::Pop(bp) => {
                let blp = self.participants[buyer].local_place;
                match self.plan_buyer_receipt(blp, bp, good, q, &basket_items, &buyer_debits)? {
                    Ok((rows, deliveries)) => (Some(rows), deliveries),
                    Err(Some(max_fit)) => return Ok(PlanAttempt::SkipTo(max_fit)),
                    Err(None) => return Ok(PlanAttempt::TryNext),
                }
            }
            ParticipantKind::Caravan { .. } => (None, Vec::new()),
        };

        // 5. Arithmetic check: resident seller receipt room AFTER `q` leaves seller (rule 18).
        let (seller_final_rows, seller_leg_deliveries) = match self.participants[seller].kind {
            ParticipantKind::Pop(sp) => {
                let slp = self.participants[seller].local_place;
                match self.plan_seller_receipts(slp, sp, good, &seller_debit, &basket_items)? {
                    Ok((rows, legs)) => (Some(rows), legs),
                    Err(fail) => {
                        if !fail.exact_cap || self.live[good].is_some() {
                            return Ok(PlanAttempt::TryNext);
                        }
                        let next_q = self.seller_room_skip_q(
                            slp,
                            sp,
                            good,
                            price,
                            &basket_items,
                            valuation,
                            fail,
                        )?;
                        return Ok(PlanAttempt::SkipTo(next_q));
                    }
                }
            }
            ParticipantKind::Caravan { .. } => {
                (None, (0..basket_items.len()).map(|_| Vec::new()).collect())
            }
        };

        // 6. Caravan packing checks ONLY after all arithmetic checks pass (rule 18).
        if let ParticipantKind::Caravan { visit_index, .. } = self.participants[buyer].kind {
            let visit = &self.days[self.participants[buyer].local_place].visitors[visit_index];
            let mut load = visit.received.clone();
            let Some(total) = load[good].checked_add(q) else {
                return Ok(PlanAttempt::TryNext);
            };
            load[good] = total;
            if !visit.expedition.assigns_home(self.rules, &load) {
                return Ok(PlanAttempt::TryNext);
            }
        }
        if let ParticipantKind::Caravan { visit_index, .. } = self.participants[seller].kind {
            let visit = &self.days[self.participants[seller].local_place].visitors[visit_index];
            let mut load = visit.received.clone();
            for &(pg, pu) in &basket_items {
                let Some(total) = load[pg].checked_add(pu) else {
                    return Ok(PlanAttempt::TryNext);
                };
                load[pg] = total;
            }
            if !visit.expedition.assigns_home(self.rules, &load) {
                return Ok(PlanAttempt::TryNext);
            }
        }

        let payments = basket_items
            .into_iter()
            .zip(buyer_debits)
            .zip(seller_leg_deliveries)
            .map(|(((pg, pu), buyer_debit), seller_deliveries)| PaymentLeg {
                good: pg,
                units: pu,
                buyer_debit,
                seller_deliveries,
            })
            .collect();

        Ok(PlanAttempt::Feasible(TradePlan {
            sale_idx,
            buyer,
            quantity: q,
            price,
            pool_volume_ml,
            pool_weight_g,
            seller_debit,
            buyer_deliveries,
            buyer_final_rows,
            seller_final_rows,
            payments,
        }))
    }

    /// Exact safe jump target when resident seller receipt fails for `basket_items`.
    /// Never skips any `q' < q` that could pass `plan_seller_receipts`.
    #[expect(
        clippy::too_many_arguments,
        reason = "Exact skip calculation combines seller place, good, price, basket, valuation, and failing leg."
    )]
    fn seller_room_skip_q(
        &self,
        slp: usize,
        sp: usize,
        sale_good: usize,
        price: u128,
        basket_items: &[(usize, u64)],
        valuation: &SellerValuation,
        fail: SellerReceiptFail,
    ) -> Result<u64, DataError> {
        if price == 0 || basket_items.is_empty() {
            return Ok(0);
        }
        let fail_idx = fail.leg_index.min(basket_items.len() - 1);
        let (fail_good, fail_units) = basket_items[fail_idx];
        let mut prev_val = 0_u128;
        let mut fail_w = 0_u128;
        for (i, &(pg, pu)) in basket_items.iter().enumerate().take(fail_idx + 1) {
            let w = valuation
                .goods
                .iter()
                .find(|&&(g, _, _, _)| g == pg)
                .map_or(0, |&(_, _, w, _)| w);
            if i < fail_idx {
                prev_val = prev_val.saturating_add(u128::from(pu).saturating_mul(w));
            } else {
                fail_w = w;
            }
        }
        if fail_w == 0 || fail_units == 0 {
            return Ok(0);
        }
        // For a single-target leg (not split across multiple herd buildings), legs 0..fail_idx stay
        // saturated for any q' * price > prev_val + accepted * fail_w and seller frees <= room, so
        // leg fail_idx can take at most `accepted` units. For multi-building herd splits, fall back
        // conservatively to `fail_units - 1`.
        let max_fail_units = if fail.exact_cap {
            fail.accepted.min(fail_units - 1)
        } else {
            fail_units - 1
        };
        let mut next_val =
            prev_val.saturating_add(u128::from(max_fail_units).saturating_mul(fail_w));
        let mut next_q = u64::try_from(next_val / price).unwrap_or(u64::MAX);

        // Additional exact linear acceleration when the failing leg is leg 0, pure inside-store
        // household good, and `price * vol_pay > fail_w * vol_sold`.
        let last_item = &self.rules.goods[fail_good];
        if fail_idx == 0
            && self.live[sale_good].is_none()
            && self.live[fail_good].is_none()
            && !last_item.stacked_outside
            && last_item.volume_ml > 0
        {
            let place = &self.places[slp];
            let has_non_house = self.days[slp]
                .book
                .funded
                .as_ref()
                .and_then(|r| r.get(sp))
                .is_some_and(|rows| {
                    rows.iter().any(|row| {
                        matches!(
                            row.destination,
                            Destination::Job { good: g, .. }
                                | Destination::Herd { good: g, .. }
                                | Destination::BuildingInput { good: g, .. }
                                if g == fail_good && row.funded > 0
                        )
                    })
                });
            if !has_non_house {
                let vol_pay = u128::from(last_item.volume_ml);
                let vol_sold = if self.rules.goods[sale_good].stacked_outside {
                    0_u128
                } else {
                    u128::from(self.rules.goods[sale_good].volume_ml)
                };
                let lhs = price.saturating_mul(vol_pay);
                let rhs = fail_w.saturating_mul(vol_sold);
                if lhs > rhs {
                    let people = Exchange::people(place, sp)?;
                    let (_, cap_ml) = pop_store_limits(self.rules, people, fail_good)?;
                    let used_ml = volume_used(self.rules, &place.pops[sp].stock, None)?;
                    let free_now = cap_ml.saturating_sub(used_ml);
                    let max_u = price.saturating_mul(free_now) / (lhs - rhs);
                    next_val = max_u.saturating_mul(fail_w);
                    next_q = next_q.min(u64::try_from(next_val / price).unwrap_or(u64::MAX));
                }
            }
        }

        Ok(next_q)
    }

    /// Plans how `part` gives `units` of `good`: personal store/account first, then buildings in
    /// index order.
    fn plan_source_debit(
        &self,
        part: usize,
        good: usize,
        units: u64,
    ) -> Result<Option<SourceDebit>, DataError> {
        if units == 0 {
            return Ok(Some(SourceDebit {
                sources: Vec::new(),
                from_own_store: 0,
            }));
        }
        let p = self.participants[part];
        match p.kind {
            ParticipantKind::Caravan { visit_index, .. } => {
                let have = self.days[p.local_place].visitors[visit_index].cargo[good];
                if have < units {
                    return Ok(None);
                }
                Ok(Some(SourceDebit {
                    sources: vec![(0, units)],
                    from_own_store: 0,
                }))
            }
            ParticipantKind::Pop(pop) => {
                let lp = p.local_place;
                let day = &self.days[lp];
                let place = &self.places[lp];
                let exchange = self.exchange_for(lp);
                let mut left = u128::from(units);
                let mut sources = Vec::new();
                let mut from_own_store = 0_u64;

                let personal_spare = day.book.position(pop, good).spare;
                let from_personal = left.min(personal_spare);
                if from_personal > 0 {
                    let fp = u64::try_from(from_personal).unwrap_or(u64::MAX);
                    sources.push((0, fp));
                    left -= from_personal;
                    if self.live[good].is_none() {
                        let avail = day
                            .estate_locks
                            .personal_available(pop, good, place.pops[pop].stock[good])
                            .ok_or_else(|| {
                                missing_data("swap.estate".into(), "invalid personal lock")
                            })?;
                        from_own_store = avail.min(fp);
                    }
                }
                for b in 0..day.parts.spare.len() {
                    if left == 0 {
                        break;
                    }
                    let nominal = day.parts.spare[b][pop][good];
                    if nominal == 0 {
                        continue;
                    }
                    let avail = exchange.live_source_spare(place, b + 1, good, nominal)?;
                    let take = left.min(avail);
                    if take > 0 {
                        let tk = u64::try_from(take).unwrap_or(u64::MAX);
                        sources.push((b + 1, tk));
                        left -= take;
                    }
                }
                if left > 0 {
                    return Ok(None);
                }
                Ok(Some(SourceDebit {
                    sources,
                    from_own_store,
                }))
            }
        }
    }

    /// Computes a pop's store room for `good` given its stock of `good`, its remaining free volume
    /// (after outgoing goods have left), and whether its store has free volume.
    fn pop_store_room_from(
        &self,
        people: u64,
        good: usize,
        stock_of_good: u64,
        free_ml: u128,
    ) -> Result<u128, DataError> {
        if self.live[good].is_some() {
            return Ok(u128::MAX);
        }
        let (good_cap, _) = pop_store_limits(self.rules, people, good)?;
        let by_limit = u128::from(good_cap.saturating_sub(stock_of_good));
        if self.rules.goods[good].stacked_outside {
            return Ok(by_limit);
        }
        if free_ml == 0 {
            return Ok(0);
        }
        let vol = u128::from(self.rules.goods[good].volume_ml);
        if vol == 0 {
            return Ok(by_limit);
        }
        Ok(by_limit.min(free_ml / vol))
    }

    /// Computes a building's store room for `good` given its stock of `good` and remaining free
    /// volume (after outgoing goods have left).
    fn building_store_room_from(
        &self,
        building: &crate::BuildingState,
        good: usize,
        stock_of_good: u64,
        free_ml: u128,
    ) -> Result<u128, DataError> {
        if building.storehouse_accounts.is_some() {
            let cap = crate::storehouse_good_cap(self.rules, building, good)?;
            return Ok(u128::from(cap.saturating_sub(stock_of_good)));
        }
        let cap = building_good_cap(self.rules, building, good)?;
        let by_limit = u128::from(cap.saturating_sub(stock_of_good));
        if self.rules.goods[good].stacked_outside {
            return Ok(by_limit);
        }
        if free_ml == 0 {
            return Ok(0);
        }
        let vol = u128::from(self.rules.goods[good].volume_ml);
        if vol == 0 {
            return Ok(by_limit);
        }
        Ok(by_limit.min(free_ml / vol))
    }

    /// Checks whether a resident buyer can receive `q` units of `good` by its funded routes,
    /// counted after the payment basket has left it (rule 18).
    /// Returns `Ok(route)` if all `q` units fit, `Err(Some(max_fit))` when `max_fit` is a
    /// mathematically safe upper bound for all smaller quantities, or `Err(None)` when smaller
    /// quantities must still be tested individually (e.g. live-animal payment splits).
    #[expect(
        clippy::too_many_lines,
        reason = "Handles CK-430 herd-payment building receipts alongside standard funded pop/building/job receipt routes."
    )]
    fn plan_buyer_receipt(
        &self,
        lp: usize,
        pop: usize,
        good: usize,
        q: u64,
        basket_items: &[(usize, u64)],
        buyer_debits: &[SourceDebit],
    ) -> Result<Result<BuyerReceiptPlan, Option<u64>>, DataError> {
        let place = &self.places[lp];
        let day = &self.days[lp];
        let Some(mut sim_rows) = day
            .book
            .funded
            .as_ref()
            .and_then(|rows| rows.get(pop))
            .cloned()
        else {
            return Ok(Err(Some(0)));
        };

        let has_live_payment = self.live[good].is_none()
            && basket_items.iter().any(|&(pg, _)| self.live[pg].is_some());

        // CK-430 symmetry: when a buyer pays solely in live animals drawn from building herds for
        // a non-animal good, the receipt goes into those buildings' communal stock.
        let herd_targets: Option<(Vec<Option<usize>>, Vec<u64>)> = if has_live_payment
            && basket_items.iter().all(|&(pg, _)| self.live[pg].is_some())
            && buyer_debits
                .iter()
                .all(|d| !d.sources.is_empty() && d.sources.iter().all(|&(src, _)| src > 0))
        {
            let mut by_bld: BTreeMap<usize, u64> = BTreeMap::new();
            for d in buyer_debits {
                for &(src, amt) in &d.sources {
                    *by_bld.entry(src - 1).or_default() += amt;
                }
            }
            let targets = by_bld.keys().map(|&b| Some(b)).collect();
            let weights = by_bld.values().copied().collect();
            Some((targets, weights))
        } else {
            None
        };

        if let Some((targets, weights)) = herd_targets {
            let splits: Vec<(Option<usize>, u64)> = if targets.len() == 1 {
                vec![(targets[0], q)]
            } else {
                let shares = largest_remainder(q, &weights)
                    .map_err(|e| missing_data("market.herd_payment".into(), e))?;
                targets
                    .iter()
                    .copied()
                    .zip(shares)
                    .filter(|&(_, amt)| amt > 0)
                    .collect()
            };
            let mut deliveries = Vec::with_capacity(splits.len());
            for (to_building, part_units) in splits {
                let b = to_building.expect("building herd target");
                let building = &place.buildings[b];
                let b_used = volume_used(self.rules, &building.stock, None)?;
                let b_cap = receipt_capacity_ml(self.rules, building)?;
                let b_free = b_cap.saturating_sub(b_used);
                let target_room =
                    self.building_store_room_from(building, good, building.stock[good], b_free)?;
                let data = &self.rules.goods[good];
                let route = crate::budget::route(
                    &sim_rows,
                    good,
                    (
                        data.category_supplied("fuel", 1),
                        u128::from(data.clothing_person_days) * 10,
                    ),
                    data.base_price,
                    u128::from(part_units),
                    target_room,
                    true,
                    0,
                    |_| 0,
                )?;
                if route.units != u128::from(part_units) {
                    // Multi-herd splits or changing herd debit weights are non-monotone in q, so
                    // never skip smaller quantities on a communal herd-receipt failure.
                    return Ok(Err(None));
                }
                sim_rows.clone_from(&route.rows);
                deliveries.push((Some(b), part_units, route));
            }
            return Ok(Ok((sim_rows, deliveries)));
        }

        let people = Exchange::people(place, pop)?;
        let (_, capacity) = pop_store_limits(self.rules, people, good)?;
        let mut used_ml = volume_used(self.rules, &place.pops[pop].stock, None)?;
        for (&(pg, _), debit) in basket_items.iter().zip(buyer_debits) {
            if debit.from_own_store > 0 && !self.rules.goods[pg].stacked_outside {
                let freed = u128::from(debit.from_own_store)
                    .saturating_mul(u128::from(self.rules.goods[pg].volume_ml));
                used_ml = used_ml.saturating_sub(freed);
            }
        }
        let free_ml = capacity.saturating_sub(used_ml);
        let house_room =
            self.pop_store_room_from(people, good, place.pops[pop].stock[good], free_ml)?;

        // Compute building input rooms after any basket units leave those buildings.
        let mut input_rooms = Vec::new();
        for row in &sim_rows {
            if let Destination::BuildingInput {
                building: b,
                good: wanted,
            } = row.destination
                && wanted == good
            {
                if input_rooms.is_empty() {
                    input_rooms.resize(place.buildings.len(), 0);
                }
                let building = &place.buildings[b];
                let mut b_used = volume_used(self.rules, &building.stock, None)?;
                for (&(pg, _), debit) in basket_items.iter().zip(buyer_debits) {
                    if !self.rules.goods[pg].stacked_outside {
                        for &(src, amt) in &debit.sources {
                            if src == b + 1 {
                                let freed = u128::from(amt)
                                    .saturating_mul(u128::from(self.rules.goods[pg].volume_ml));
                                b_used = b_used.saturating_sub(freed);
                            }
                        }
                    }
                }
                let b_cap = receipt_capacity_ml(self.rules, building)?;
                let b_free = b_cap.saturating_sub(b_used);
                input_rooms[b] =
                    self.building_store_room_from(building, good, building.stock[good], b_free)?;
            }
        }

        let data = &self.rules.goods[good];
        let route = crate::budget::route(
            &sim_rows,
            good,
            (
                data.category_supplied("fuel", 1),
                u128::from(data.clothing_person_days) * 10,
            ),
            data.base_price,
            u128::from(q),
            house_room,
            false,
            0,
            |dest| match dest {
                Destination::Job { job, good, species } => {
                    place.trade.jobs.get(job).map_or(0, |j| {
                        u128::from(species.map_or_else(|| j.lack(good), |s| j.animal_lack(s)))
                    })
                }
                Destination::Herd { .. } => u128::MAX,
                Destination::BuildingInput { building, .. } => input_rooms[building],
                _ => 0,
            },
        )?;
        if route.units != u128::from(q) {
            if has_live_payment {
                // A smaller q could drop non-animal payment legs and switch into CK-430 herd
                // building communal receipt, so test smaller quantities without skipping.
                return Ok(Err(None));
            }
            return Ok(Err(Some(u64::try_from(route.units).unwrap_or(0))));
        }
        let final_rows = route.rows.clone();
        Ok(Ok((final_rows, vec![(None, q, route)])))
    }

    /// Checks whether a resident seller can receive the entire payment basket by its funded routes
    /// in CK-445 §5.1 tier order, counted after `q` units of `sale_good` have left it (rules 10, 18, 20).
    #[expect(
        clippy::too_many_lines,
        reason = "Multi-good basket routing tracks shared household, building, job and fuel-order capacity together."
    )]
    fn plan_seller_receipts(
        &self,
        lp: usize,
        pop: usize,
        sale_good: usize,
        seller_debit: &SourceDebit,
        basket_items: &[(usize, u64)],
    ) -> Result<Result<SellerReceiptPlan, SellerReceiptFail>, DataError> {
        let place = &self.places[lp];
        let day = &self.days[lp];
        let Some(mut sim_rows) = day
            .book
            .funded
            .as_ref()
            .and_then(|rows| rows.get(pop))
            .cloned()
        else {
            return Ok(Err(SellerReceiptFail {
                leg_index: 0,
                accepted: 0,
                exact_cap: true,
            }));
        };
        if basket_items.is_empty() {
            return Ok(Ok((sim_rows, Vec::new())));
        }

        let people = Exchange::people(place, pop)?;
        let (_, pop_capacity) = pop_store_limits(self.rules, people, sale_good)?;
        let mut pop_used_ml = volume_used(self.rules, &place.pops[pop].stock, None)?;
        if seller_debit.from_own_store > 0 && !self.rules.goods[sale_good].stacked_outside {
            let freed = u128::from(seller_debit.from_own_store)
                .saturating_mul(u128::from(self.rules.goods[sale_good].volume_ml));
            pop_used_ml = pop_used_ml.saturating_sub(freed);
        }
        let mut pop_stock = place.pops[pop].stock.clone();
        pop_stock[sale_good] = pop_stock[sale_good].saturating_sub(seller_debit.from_own_store);

        // Live-animal sales from buildings pay non-animal goods into those buildings' communal
        // accounts (CK-430, rule 20).
        let live_targets: Option<(Vec<Option<usize>>, Vec<u64>)> = if self.live[sale_good].is_some()
            && seller_debit.sources.iter().any(|&(src, _)| src > 0)
        {
            let targets = seller_debit
                .sources
                .iter()
                .map(|&(src, _)| src.checked_sub(1))
                .collect();
            let weights = seller_debit.sources.iter().map(|&(_, amt)| amt).collect();
            Some((targets, weights))
        } else {
            None
        };

        let needs_buildings = live_targets.is_some()
            || sim_rows.iter().any(|row| {
                matches!(row.destination, Destination::BuildingInput { .. }) && row.funded > 0
            });
        let (mut building_used_ml, building_caps_ml, mut building_stocks) = if needs_buildings {
            let mut used = Vec::with_capacity(place.buildings.len());
            let mut caps = Vec::with_capacity(place.buildings.len());
            let mut stocks = Vec::with_capacity(place.buildings.len());
            for (b, building) in place.buildings.iter().enumerate() {
                let mut b_used = volume_used(self.rules, &building.stock, None)?;
                let mut b_stock = building.stock.clone();
                if self.live[sale_good].is_none() {
                    for &(src, amt) in &seller_debit.sources {
                        if src == b + 1 {
                            if !self.rules.goods[sale_good].stacked_outside {
                                let freed = u128::from(amt).saturating_mul(u128::from(
                                    self.rules.goods[sale_good].volume_ml,
                                ));
                                b_used = b_used.saturating_sub(freed);
                            }
                            b_stock[sale_good] = b_stock[sale_good].saturating_sub(amt);
                        }
                    }
                }
                used.push(b_used);
                caps.push(receipt_capacity_ml(self.rules, building)?);
                stocks.push(b_stock);
            }
            (used, caps, stocks)
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };

        let goods_count = self.rules.goods.len();
        let mut job_lacks: Vec<Vec<u64>> = if place.trade.jobs.is_empty() {
            Vec::new()
        } else {
            place
                .trade
                .jobs
                .iter()
                .map(|job| {
                    (0..goods_count)
                        .map(|g| self.live[g].map_or_else(|| job.lack(g), |s| job.animal_lack(s)))
                        .collect()
                })
                .collect()
        };

        let mut all_legs = Vec::with_capacity(basket_items.len());
        for (leg_index, &(pg, pu)) in basket_items.iter().enumerate() {
            let splits: Vec<(Option<usize>, u64)> = if self.live[pg].is_some() {
                vec![(None, pu)]
            } else if let Some((targets, weights)) = &live_targets {
                if targets.len() == 1 {
                    vec![(targets[0], pu)]
                } else {
                    let shares = largest_remainder(pu, weights)
                        .map_err(|e| missing_data("market.herd_payment".into(), e))?;
                    targets
                        .iter()
                        .copied()
                        .zip(shares)
                        .filter(|&(_, amt)| amt > 0)
                        .collect()
                }
            } else {
                vec![(None, pu)]
            };
            let single_split = live_targets.is_none() && splits.len() == 1;

            let mut leg_deliveries = Vec::with_capacity(splits.len());
            for (to_building, part_units) in splits {
                let target_room = if let Some(b) = to_building {
                    let b_free = building_caps_ml[b].saturating_sub(building_used_ml[b]);
                    self.building_store_room_from(
                        &place.buildings[b],
                        pg,
                        building_stocks[b][pg],
                        b_free,
                    )?
                } else {
                    let pop_free = pop_capacity.saturating_sub(pop_used_ml);
                    self.pop_store_room_from(people, pg, pop_stock[pg], pop_free)?
                };

                let mut input_rooms = Vec::new();
                if to_building.is_none() && needs_buildings {
                    for row in &sim_rows {
                        if let Destination::BuildingInput {
                            building: b,
                            good: wanted,
                        } = row.destination
                            && wanted == pg
                            && row.funded > 0
                        {
                            if input_rooms.is_empty() {
                                input_rooms.resize(place.buildings.len(), 0);
                            }
                            let b_free = building_caps_ml[b].saturating_sub(building_used_ml[b]);
                            input_rooms[b] = self.building_store_room_from(
                                &place.buildings[b],
                                pg,
                                building_stocks[b][pg],
                                b_free,
                            )?;
                        }
                    }
                }

                let data = &self.rules.goods[pg];
                let route = crate::budget::route(
                    &sim_rows,
                    pg,
                    (
                        data.category_supplied("fuel", 1),
                        u128::from(data.clothing_person_days) * 10,
                    ),
                    data.base_price,
                    u128::from(part_units),
                    target_room,
                    to_building.is_some(),
                    0,
                    |dest| match dest {
                        Destination::Job { job, good, .. } => u128::from(job_lacks[job][good]),
                        Destination::Herd { .. } => u128::MAX,
                        Destination::BuildingInput { building, .. } => {
                            input_rooms.get(building).copied().unwrap_or(0)
                        }
                        _ => 0,
                    },
                )?;
                if route.units != u128::from(part_units) {
                    return Ok(Err(SellerReceiptFail {
                        leg_index,
                        accepted: u64::try_from(route.units).unwrap_or(0),
                        exact_cap: single_split,
                    }));
                }

                // Advance running store/building/job state for subsequent basket goods.
                for &(dest, amount) in &route.deliveries {
                    let amt = u64::try_from(amount).unwrap_or(u64::MAX);
                    match dest {
                        Destination::Fuel
                        | Destination::ComfortFuel
                        | Destination::Clothing
                        | Destination::Household(_) => {
                            let added_vol = if self.rules.goods[pg].stacked_outside {
                                0
                            } else {
                                amount.saturating_mul(u128::from(self.rules.goods[pg].volume_ml))
                            };
                            if let Some(b) = to_building {
                                building_stocks[b][pg] = building_stocks[b][pg].saturating_add(amt);
                                building_used_ml[b] = building_used_ml[b].saturating_add(added_vol);
                            } else {
                                pop_stock[pg] = pop_stock[pg].saturating_add(amt);
                                pop_used_ml = pop_used_ml.saturating_add(added_vol);
                            }
                        }
                        Destination::BuildingInput { building: b, .. } => {
                            let added_vol = if self.rules.goods[pg].stacked_outside {
                                0
                            } else {
                                amount.saturating_mul(u128::from(self.rules.goods[pg].volume_ml))
                            };
                            building_stocks[b][pg] = building_stocks[b][pg].saturating_add(amt);
                            building_used_ml[b] = building_used_ml[b].saturating_add(added_vol);
                        }
                        Destination::Job { job, good, .. } => {
                            job_lacks[job][good] = job_lacks[job][good].saturating_sub(amt);
                        }
                        Destination::Herd { .. } => {}
                    }
                }
                sim_rows.clone_from(&route.rows);
                leg_deliveries.push((to_building, part_units, route));
            }
            all_legs.push(leg_deliveries);
        }

        Ok(Ok((sim_rows, all_legs)))
    }

    /// Executes a verified `TradePlan`, updating stocks, accounts, herds, jobs, funded rows,
    /// market pool, open sale amounts, ledger flows and trace (rules 18–20).
    #[expect(
        clippy::too_many_lines,
        reason = "One atomic commit updates both sides' inventories, books, open sales, pool, and trace."
    )]
    pub(super) fn commit_trade(&mut self, round: usize, plan: TradePlan) -> Result<(), DataError> {
        let sale_idx = plan.sale_idx;
        let sale_id = self.sales[sale_idx].id;
        let seller = self.sales[sale_idx].seller;
        let seller_lp = self.sales[sale_idx].local_place;
        let good = self.sales[sale_idx].good;
        let buyer = plan.buyer;
        let buyer_lp = self.participants[buyer].local_place;
        let q = plan.quantity;
        self.mark_visit(seller, false);
        self.mark_visit(buyer, false);

        let mut seller_touched_fuel_or_cloth = self.is_fuel_or_clothing(good);
        let mut buyer_touched_fuel_or_cloth = seller_touched_fuel_or_cloth;

        // 1. Debit seller for `q` units of `good`.
        let (seller_fleece, seller_age) =
            self.debit_participant(seller, good, &plan.seller_debit)?;

        // 2. Debit buyer for each payment leg.
        let mut payment_fleece = Vec::with_capacity(plan.payments.len());
        let mut payment_trace = Vec::with_capacity(plan.payments.len());
        for leg in &plan.payments {
            if self.is_fuel_or_clothing(leg.good) {
                seller_touched_fuel_or_cloth = true;
                buyer_touched_fuel_or_cloth = true;
            }
            let payment = self.debit_participant(buyer, leg.good, &leg.buyer_debit)?;
            payment_fleece.push(payment);
            payment_trace.push((leg.good, leg.units));
        }

        // 3. Credit buyer with `q` units of `good`.
        self.credit_buyer(
            buyer,
            good,
            q,
            seller_fleece,
            seller_age,
            plan.buyer_deliveries,
            plan.buyer_final_rows,
        )?;

        // 4. Credit seller with every payment leg.
        match self.participants[seller].kind {
            ParticipantKind::Pop(sp) => {
                let locks = self.days[seller_lp].estate_locks.clone();
                let exchange = Exchange {
                    rules: self.rules,
                    estate_locks: Some(&locks),
                    house: self.places[seller_lp]
                        .buildings
                        .iter()
                        .position(|b| b.storehouse_accounts.is_some()),
                };
                for (leg, (total_fleece, mut age)) in plan.payments.into_iter().zip(payment_fleece)
                {
                    let mut age_units = leg.units;
                    let mut rem_heads = leg.units;
                    let mut rem_fleece = total_fleece;
                    for (to_building, part_units, route) in leg.seller_deliveries {
                        let carried = if self.live[leg.good].is_some() {
                            let c = crate::herd::fleece_share(rem_fleece, rem_heads, part_units)?;
                            rem_heads -= part_units;
                            rem_fleece -= c;
                            c
                        } else {
                            0
                        };
                        let mut part_age = crate::spoilage::Ages::default();
                        let key = u32::try_from(leg.good).map_err(|_| {
                            missing_data("swap.spoilage".into(), "good index overflow")
                        })?;
                        age.transfer(&mut part_age, key, age_units, part_units, 0, 1)
                            .ok_or_else(|| {
                                missing_data("swap.spoilage".into(), "invalid payment age")
                            })?;
                        age_units -= part_units;
                        let day = &mut self.days[seller_lp];
                        let delivered = exchange.receive_funded(
                            &mut self.places[seller_lp],
                            &mut day.book,
                            &mut day.herds,
                            sp,
                            leg.good,
                            part_units,
                            carried,
                            part_age,
                            to_building,
                            Some(route),
                        )?;
                        self.record_resident_receipt(
                            seller_lp,
                            sp,
                            leg.good,
                            part_units,
                            to_building.is_some(),
                            delivered,
                        )?;
                    }
                }
                if let Some(final_rows) = plan.seller_final_rows {
                    self.days[seller_lp]
                        .book
                        .funded
                        .as_mut()
                        .expect("funded rows present")[sp] = final_rows;
                }
            }
            ParticipantKind::Caravan { visit_index, .. } => {
                let visit = &mut self.days[seller_lp].visitors[visit_index];
                for (leg, (fleece, mut age)) in plan.payments.into_iter().zip(payment_fleece) {
                    let key = u32::try_from(leg.good)
                        .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?;
                    age.transfer(
                        &mut visit.expedition.received_spoilage,
                        key,
                        leg.units,
                        leg.units,
                        visit.received[leg.good],
                        1,
                    )
                    .ok_or_else(|| {
                        missing_data("swap.spoilage".into(), "invalid caravan receipt age")
                    })?;
                    visit.received[leg.good] += leg.units;
                    visit.expedition.received[leg.good] = visit.expedition.received[leg.good]
                        .checked_add(leg.units)
                        .ok_or_else(|| {
                            missing_data("swap.received".into(), "receipt total overflow")
                        })?;
                    if fleece > 0 {
                        let total = visit
                            .received_fleece
                            .entry(self.rules.goods[leg.good].id.clone())
                            .or_default();
                        *total = total
                            .checked_add(fleece)
                            .ok_or_else(|| missing_data("swap.fleece".into(), "fleece overflow"))?;
                    }
                }
                visit.expedition.commit_market_packing(&visit.received);
            }
        }

        // 5. Refresh fuel/clothing positions on resident participants when touched.
        if seller_touched_fuel_or_cloth
            && let ParticipantKind::Pop(sp) = self.participants[seller].kind
        {
            let locks = self.days[seller_lp].estate_locks.clone();
            self.days[seller_lp].book.refresh_fuel(
                self.rules,
                &self.places[seller_lp],
                sp,
                Some(&locks),
            )?;
        }
        if buyer_touched_fuel_or_cloth
            && let ParticipantKind::Pop(bp) = self.participants[buyer].kind
        {
            let locks = self.days[buyer_lp].estate_locks.clone();
            self.days[buyer_lp].book.refresh_fuel(
                self.rules,
                &self.places[buyer_lp],
                bp,
                Some(&locks),
            )?;
        }

        // 6. Deduct seller's place pool (rule 3) and immediately close any open sales whose place
        // pool is now conclusively exhausted so later rounds never waste a bid on them.
        self.days[seller_lp]
            .pool
            .spend(plan.pool_volume_ml, plan.pool_weight_g);

        // 7. Shrink seller's sale and any open sale of buyer for goods paid (rules 13, 19).
        self.sales[sale_idx].amount = self.sales[sale_idx].amount.saturating_sub(u128::from(q));
        let seller_surplus = self.participant_surplus(seller, good)?;
        self.sales[sale_idx].amount = self.sales[sale_idx].amount.min(seller_surplus);

        for &(pg, pu) in &payment_trace {
            let buyer_surplus = self.participant_surplus(buyer, pg)?;
            for open in &mut self.sales {
                if open.seller == buyer && open.good == pg {
                    open.amount = open
                        .amount
                        .saturating_sub(u128::from(pu))
                        .min(buyer_surplus);
                }
            }
        }

        for idx in 0..self.sales.len() {
            if self.sales[idx].amount > 0
                && !self.pool_can_fit_sale(
                    self.sales[idx].local_place,
                    self.sales[idx].seller,
                    self.sales[idx].good,
                    None,
                )
            {
                self.record_barred_closure(idx)?;
                self.sales[idx].amount = 0;
            }
        }

        // 8. Record trace fill.
        self.trace.push(MarketFill {
            group_first_place: self.group_first_place,
            round,
            sale_id,
            seller_place: self.global_places[seller_lp],
            seller: self.participants[seller].kind,
            buyer_place: self.global_places[buyer_lp],
            buyer: self.participants[buyer].kind,
            good,
            quantity: q,
            price_milli: plan.price,
            payment: payment_trace,
        });

        Ok(())
    }

    fn is_fuel_or_clothing(&self, good: usize) -> bool {
        let item = &self.rules.goods[good];
        item.category_supplied("fuel", 1) > 0 || item.clothing_person_days > 0
    }

    /// Debits `debit` from `part` (updating physical stock/herds/cargo, `book.holding`,
    /// `parts.spare`, and `book.stock_left`), returning carried fleece for live animals.
    fn debit_participant(
        &mut self,
        part: usize,
        good: usize,
        debit: &SourceDebit,
    ) -> Result<(u64, crate::spoilage::Ages), DataError> {
        let p = self.participants[part];
        let lp = p.local_place;
        match p.kind {
            ParticipantKind::Caravan { visit_index, .. } => {
                let total_units: u64 = debit.sources.iter().map(|&(_, u)| u).sum();
                let visit = &mut self.days[lp].visitors[visit_index];
                let fleece = if self.live[good].is_some() {
                    let name = &self.rules.goods[good].id;
                    let total = visit.cargo_fleece.get(name).copied().unwrap_or(0);
                    let carried = crate::herd::fleece_share(total, visit.cargo[good], total_units)?;
                    visit.cargo_fleece.insert(name.clone(), total - carried);
                    carried
                } else {
                    0
                };
                let key = u32::try_from(good)
                    .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?;
                let mut age = crate::spoilage::Ages::default();
                visit
                    .expedition
                    .cargo_spoilage
                    .transfer(&mut age, key, visit.cargo[good], total_units, 0, 1)
                    .ok_or_else(|| {
                        missing_data("swap.spoilage".into(), "invalid caravan cargo age")
                    })?;
                visit.cargo[good] -= total_units;
                visit.expedition.sold[good] = visit.expedition.sold[good]
                    .checked_add(total_units)
                    .ok_or_else(|| missing_data("swap.sold".into(), "sales total overflow"))?;
                Ok((fleece, age))
            }
            ParticipantKind::Pop(pop) => {
                let locks = self.days[lp].estate_locks.clone();
                let exchange = Exchange {
                    rules: self.rules,
                    estate_locks: Some(&locks),
                    house: self.places[lp]
                        .buildings
                        .iter()
                        .position(|b| b.storehouse_accounts.is_some()),
                };
                let mut total_fleece = 0_u64;
                let mut age = crate::spoilage::Ages::default();
                let mut age_units = 0;
                let key = u32::try_from(good)
                    .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?;
                for &(src, amt) in &debit.sources {
                    let (fleece, mut part_age) =
                        exchange.pay_source(&mut self.places[lp], src, pop, good, amt)?;
                    part_age
                        .transfer(&mut age, key, amt, amt, age_units, 1)
                        .ok_or_else(|| {
                            missing_data("swap.spoilage".into(), "invalid combined sale age")
                        })?;
                    age_units += amt;
                    total_fleece = total_fleece
                        .checked_add(fleece)
                        .ok_or_else(|| missing_data("swap.fleece".into(), "fleece overflow"))?;
                    if src == 0 {
                        self.days[lp].book.holding[pop][good] -= u128::from(amt);
                    } else {
                        self.days[lp].parts.spare[src - 1][pop][good] -= u128::from(amt);
                    }
                    if self.live[good].is_none() {
                        self.days[lp].book.stock_left[good] = self.days[lp].book.stock_left[good]
                            .checked_add(amt)
                            .ok_or_else(|| {
                                missing_data("ledger.market".into(), "market sales overflow")
                            })?;
                    }
                }
                Ok((total_fleece, age))
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The transaction carries stock and its spoilage age together. "
    )]
    fn credit_buyer(
        &mut self,
        buyer: usize,
        good: usize,
        q: u64,
        fleece: u64,
        mut age: crate::spoilage::Ages,
        deliveries: Vec<(Option<usize>, u64, Route)>,
        final_rows: Option<Vec<Want>>,
    ) -> Result<(), DataError> {
        let p = self.participants[buyer];
        let lp = p.local_place;
        match p.kind {
            ParticipantKind::Caravan { visit_index, .. } => {
                let visit = &mut self.days[lp].visitors[visit_index];
                let key = u32::try_from(good)
                    .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?;
                age.transfer(
                    &mut visit.expedition.received_spoilage,
                    key,
                    q,
                    q,
                    visit.received[good],
                    1,
                )
                .ok_or_else(|| {
                    missing_data("swap.spoilage".into(), "invalid caravan receipt age")
                })?;
                visit.received[good] += q;
                visit.expedition.received[good] = visit.expedition.received[good]
                    .checked_add(q)
                    .ok_or_else(|| {
                        missing_data("swap.received".into(), "receipt total overflow")
                    })?;
                if fleece > 0 {
                    let total = visit
                        .received_fleece
                        .entry(self.rules.goods[good].id.clone())
                        .or_default();
                    *total = total
                        .checked_add(fleece)
                        .ok_or_else(|| missing_data("swap.fleece".into(), "fleece overflow"))?;
                }
                visit.expedition.commit_market_packing(&visit.received);
                Ok(())
            }
            ParticipantKind::Pop(bp) => {
                let locks = self.days[lp].estate_locks.clone();
                let exchange = Exchange {
                    rules: self.rules,
                    estate_locks: Some(&locks),
                    house: self.places[lp]
                        .buildings
                        .iter()
                        .position(|b| b.storehouse_accounts.is_some()),
                };
                let mut rem_heads = q;
                let mut age_units = q;
                let mut rem_fleece = fleece;
                for (to_building, part_units, route) in deliveries {
                    let carried = if self.live[good].is_some() {
                        let c = crate::herd::fleece_share(rem_fleece, rem_heads, part_units)?;
                        rem_heads -= part_units;
                        rem_fleece -= c;
                        c
                    } else {
                        0
                    };
                    let mut part_age = crate::spoilage::Ages::default();
                    let key = u32::try_from(good)
                        .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?;
                    age.transfer(&mut part_age, key, age_units, part_units, 0, 1)
                        .ok_or_else(|| missing_data("swap.spoilage".into(), "invalid buyer age"))?;
                    age_units -= part_units;
                    let day = &mut self.days[lp];
                    let delivered = exchange.receive_funded(
                        &mut self.places[lp],
                        &mut day.book,
                        &mut day.herds,
                        bp,
                        good,
                        part_units,
                        carried,
                        part_age,
                        to_building,
                        Some(route),
                    )?;
                    self.record_resident_receipt(
                        lp,
                        bp,
                        good,
                        part_units,
                        to_building.is_some(),
                        delivered,
                    )?;
                }
                if let Some(rows) = final_rows {
                    self.days[lp]
                        .book
                        .funded
                        .as_mut()
                        .expect("funded rows present")[bp] = rows;
                }
                Ok(())
            }
        }
    }

    fn record_resident_receipt(
        &mut self,
        lp: usize,
        pop: usize,
        good: usize,
        units: u64,
        to_building: bool,
        delivered: RoutedReceipt,
    ) -> Result<(), DataError> {
        let book = &mut self.days[lp].book;
        if to_building {
            book.communal[pop][good] += u128::from(units);
        } else if !book.live[good] {
            book.holding[pop][good] += u128::from(units);
        }
        book.deliver(pop, good, delivered);
        if self.live[good].is_none() {
            let entered = units
                .checked_sub(delivered.job)
                .ok_or_else(|| missing_data("ledger.market".into(), "job receipt exceeds trade"))?;
            book.stock_entered[good] = book.stock_entered[good]
                .checked_add(entered)
                .ok_or_else(|| missing_data("ledger.market".into(), "market receipts overflow"))?;
        }
        Ok(())
    }
}

/// Computes `fuel_year_target + comfort_target` for a pop, used as rule 8/9's fuel target `T`.
pub(crate) fn pop_fuel_target_heat(
    rules: &Rules,
    place: &PlaceState,
    pop: &crate::PopState,
) -> Result<u128, DataError> {
    let surv = fuel::fuel_year_target(rules, place, pop)?;
    let comf = fuel::comfort_target(rules, place, pop)?;
    surv.checked_add(comf)
        .ok_or_else(|| missing_data("fuel.target".into(), "fuel target overflow"))
}
