//! Independent `GroupMarket` clearing engine (one intact `impl`) and pop fuel heat targets.

use super::fair_payment::{Basket, PayGood, Terms, Ware, search_above};
use super::repair_orders::Purse;
use super::{
    BTreeMap, Bid, DataError, Destination, Exchange, MarketFill, Participant, ParticipantKind,
    PlaceDay, PlacePool, PlaceState, Route, RoutedReceipt, Rules, Sale, Want, asking_price,
    building_good_cap, capacity_bound, fuel, largest_remainder, live_species, missing_data,
    pop_store_limits, receipt_capacity_ml, volume_used, willing_price,
};
use crate::animal_lots::{AnimalLot, Arrivals, Stand, heads};
use crate::swap::Coming;

mod animal_lots;
mod closing_lots;
mod fuel_under_year;
mod grain_for_food;
mod repair_step;
mod second_sharing;
#[cfg(test)]
mod turn_demand_tests;

use crate::food_plan::GrainPlace;
use crate::swap::Unpaid;
use repair_step::StepOrder;

/// Cached seller valuation of a buyer's surplus goods (rules 15a, 19).
pub(super) struct SellerValuation {
    /// Total worth `B` to the seller of the buyer's maximum feasible payment basket.
    pub(super) total_worth: u128,
    /// Buyer's surplus goods in payment order, at the seller's willing price.
    goods: Vec<PayGood>,
    /// What a buyer in the repair step may give. Nothing for any other buyer, or for one short of food, fuel or clothing.
    purse: Option<Purse>,
    /// By the seller's whole wishes, for a deal that takes fuel from under its year (CK-762).
    for_need: bool,
    /// With grain from the buyer's last resort among the goods, for a deal that brings it food (CK-895).
    held: bool,
}

/// Planned source debits for one side giving `units` of `good`.
#[derive(Default)]
struct SourceDebit {
    /// `(source, units)`: `source == 0` is personal store/account (or given-up job); `source > 0` is `building = source - 1`.
    sources: Vec<(usize, u64)>,
    /// The animals themselves, in the same order (CK-881).
    animals: Vec<AnimalLot>,
    /// Units leaving the pop's own store (freeing personal store volume).
    from_own_store: u64,
    /// Those of all the units that are let go from its last resort, by where they lie (CK-895).
    held: Vec<(GrainPlace, u64)>,
}

/// Planned payment leg into a seller.
struct PaymentLeg {
    ware: Ware,
    units: u64,
    buyer_debit: SourceDebit,
    /// For resident sellers: one or more `(to_building, units, route)` deliveries.
    /// Empty for caravan sellers.
    seller_deliveries: Vec<(Option<usize>, u64, Route)>,
}

type BuyerReceiptPlan = (Vec<Want>, Vec<(Option<usize>, u64, Route)>);

/// The same for any buyer. A caravan has no funded rows and needs no route.
type AnyReceiptPlan = (Option<Vec<Want>>, Vec<(Option<usize>, u64, Route)>);

type SellerReceiptPlan = (Vec<Want>, Vec<Vec<(Option<usize>, u64, Route)>>);

/// What a participant can put up for sale.
#[derive(Clone)]
struct Offer {
    lp: usize,
    ware: Ware,
    /// What the seller has past its own wants, of all the good's wares together.
    surplus: u128,
    amount: u128,
    animals: Vec<AnimalLot>,
}

/// What a deal settles at: the price of a unit, and what the whole deal is worth (CK-720).
#[derive(Clone, Copy)]
struct Agreed {
    price: u128,
    value: u128,
}

/// Complete verified trade plan produced by rule 18's feasibility check and executed by `commit_trade`.
pub(super) struct TradePlan {
    sale_idx: usize,
    buyer: usize,
    quantity: u64,
    agreed: Agreed,
    pool_volume_ml: u128,
    pool_weight_g: u128,
    seller_debit: SourceDebit,
    /// For resident buyers: `(target_building, units, route)` into buyer's accounts. Empty for caravan buyers.
    buyer_deliveries: Vec<(Option<usize>, u64, Route)>,
    /// Updated buyer funded rows after receiving `quantity` (for resident buyers).
    buyer_final_rows: Option<Vec<Want>>,
    /// Updated seller funded rows after all payment legs (for resident sellers).
    seller_final_rows: Option<Vec<Want>>,
    /// What the seller's budget still leaves of its wishes, if it gave fuel from under its year.
    seller_unpaid: Option<Vec<Unpaid>>,
    /// Payment basket legs in buyer surplus order.
    payments: Vec<PaymentLeg>,
    /// The order in the repair step that the trade fills, if any.
    repair: Option<usize>,
}

pub(super) struct GroupMarket<'a> {
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(super) suppress_barred_record: bool,
    #[cfg(test)]
    pub(super) rounds_run: usize,
    pub(super) rules: &'a Rules,
    live: Vec<Option<usize>>,
    good_supplies: Vec<crate::budget::Supplies>,
    group_first_place: usize,
    global_places: &'a [usize],
    pub(super) places: Vec<PlaceState>,
    pub(super) days: Vec<PlaceDay>,
    pub(super) local_adj: Vec<Vec<bool>>,
    /// The places directly beside each, by local number. Set with the fuel bars.
    beside: Vec<Vec<usize>>,
    pub(super) participants: Vec<Participant>,
    pub(super) sales: Vec<Sale>,
    sales_by_good: Vec<Vec<usize>>,
    sales_indexed_len: usize,
    /// Per `[lp][pop]` list of building indices with nonzero initial `day.parts.spare[b][pop]`.
    pop_buildings: Vec<Vec<Vec<usize>>>,
    posted_goods: Vec<Vec<bool>>,
    /// The animals that each participant has offered of a good, as they were then.
    posted_animals: BTreeMap<(usize, usize), Vec<AnimalLot>>,
    /// The buildings' orders in the repair step. Empty during the ordinary market.
    repairs: Vec<StepOrder>,
    /// Local places whose buildings gained stock during `dig_for_paying_orders`.
    pub(super) dug_places: Vec<bool>,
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
        terms: Terms,
        valuation: &SellerValuation,
    ) -> Result<(), DataError> {
        #[cfg(any(test, feature = "test-fixtures"))]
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
        let feasible = self.bid_quantity(sale_idx, bid, terms, true, valuation);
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
        let ware = sale.ware();
        for bid in bids {
            if !self.participants[seller].is_caravan() && !self.participants[bid.buyer].is_caravan()
            {
                continue;
            }
            let willing = self.bid_willing_price(&bid, ware);
            if willing < ask {
                continue;
            }
            let valuation = self.bid_valuation(&bid, seller, good)?;
            let quote = willing.min(valuation.total_worth).min(bid.quote);
            if quote >= ask {
                let terms = Terms {
                    price: ask,
                    bid: quote,
                };
                self.record_barred_bid(sale_idx, &bid, terms, &valuation)?;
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
        let good_supplies = rules
            .goods
            .iter()
            .map(crate::budget::Supplies::of)
            .collect();
        let beside = vec![Vec::new(); places.len()];
        let dug_places = vec![false; places.len()];
        let pop_buildings: Vec<Vec<Vec<usize>>> = places
            .iter()
            .zip(&days)
            .map(|(place, day)| {
                let mut by_pop = vec![Vec::new(); place.pops.len()];
                for (b, b_spare) in day.parts.spare.iter().enumerate() {
                    for (pop, row) in by_pop.iter_mut().enumerate() {
                        if b_spare[pop].iter().any(|&v| v > 0) {
                            row.push(b);
                        }
                    }
                }
                by_pop
            })
            .collect();
        let sales_by_good = vec![Vec::new(); rules.goods.len()];
        Self {
            #[cfg(any(test, feature = "test-fixtures"))]
            suppress_barred_record: false,
            #[cfg(test)]
            rounds_run: 0,
            rules,
            live: live_species(rules),
            good_supplies,
            group_first_place,
            global_places,
            places,
            days,
            beside,
            local_adj,
            participants,
            sales: Vec::new(),
            sales_by_good,
            sales_indexed_len: 0,
            pop_buildings,
            posted_goods,
            posted_animals: BTreeMap::new(),
            repairs: Vec::new(),
            dug_places,
            trace: Vec::new(),
        }
    }

    fn exchange_for(&self, lp: usize) -> Exchange<'_> {
        Exchange {
            rules: self.rules,
            estate_locks: Some(&self.days[lp].estate_locks),
            accounts: true,
            kept: crate::food_plan::Kept::default(),
        }
    }

    fn day_price(&self, part: usize, good: usize) -> u128 {
        let lp = self.participants[part].local_place;
        u128::from(self.places[lp].prices_milli[good])
    }

    fn participant_target(&self, part: usize, good: usize) -> u128 {
        let p = self.participants[part];
        match p.kind {
            ParticipantKind::Pop(pop) => self.days[p.local_place]
                .book
                .price_target(self.rules, pop, good),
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
    pub(super) fn participant_spare(&self, part: usize, good: usize) -> Result<u128, DataError> {
        self.spare_outside(part, good, None)
    }

    /// The same without what lies in one building of its place.
    fn spare_outside(
        &self,
        part: usize,
        good: usize,
        outside: Option<usize>,
    ) -> Result<u128, DataError> {
        let p = self.participants[part];
        match p.kind {
            ParticipantKind::Pop(pop) => {
                let lp = p.local_place;
                let day = &self.days[lp];
                let mut total = day.book.raw_position(pop, good).spare;
                let exchange = self.exchange_for(lp);
                for &b in &self.pop_buildings[lp][pop] {
                    let nominal = day.parts.spare[b][pop][good];
                    if nominal > 0 && outside != Some(b) {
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
                let supplies = self.good_supplies[good];
                let fuel_supply = supplies.fuel;
                let comfort_supply = supplies.comfort;
                let cloth_supply = supplies.clothing;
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
                        Destination::ComfortFuel if comfort_supply > 0 && row.funded > 0 => {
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
                        | Destination::Mend { good: g, .. }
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
                if comfort_supply > 0
                    && crate::budget::fuel_loads(comf_h, comf_v, comfort_supply, base) > 0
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

    fn participant_willing_price(&self, part: usize, ware: impl Into<Ware>) -> u128 {
        self.turn_willing_price(part, ware, None)
    }

    fn turn_willing_price(
        &self,
        part: usize,
        ware: impl Into<Ware>,
        wants: Option<&[u128]>,
    ) -> u128 {
        let ware = ware.into();
        let good = ware.good;
        let want = self.turn_want(part, good, wants);
        if want == 0 {
            return 0;
        }
        let target = self.participant_target(part, good);
        let d = ware.worth(self.day_price(part, good));
        willing_price(d, target, want)
    }

    pub(super) fn participant_asking_price(
        &self,
        part: usize,
        ware: impl Into<Ware>,
        surplus: u128,
    ) -> u128 {
        let ware = ware.into();
        let good = ware.good;
        let d = ware.worth(self.day_price(part, good));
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
        !has_want || self.whole_wish_fits_pool(lp, seller, good)
    }

    /// Runs market rounds by posting all eligible surplus up front (interleaved by rank for fair
    /// round-robin settlement order), then bidding and settling until a round makes zero trades.
    pub(super) fn run(&mut self) -> Result<(), DataError> {
        let mut round = 0_usize;
        let mut wants = vec![0; self.rules.goods.len()];
        let mut tiers = vec![None; self.rules.goods.len()];
        loop {
            round += 1;
            #[cfg(test)]
            {
                self.rounds_run += 1;
            }
            let _sales_posted = self.post_all_sales_interleaved(&mut wants, &mut tiers)?;
            for part in 0..self.participants.len() {
                let participant = self.participants[part];
                let (turn_wants, turn_tiers) = match participant.kind {
                    ParticipantKind::Pop(pop) => {
                        self.days[participant.local_place]
                            .book
                            .fill_turn_wants_and_tiers(pop, &mut wants, &mut tiers);
                        (Some(wants.as_slice()), Some(tiers.as_slice()))
                    }
                    ParticipantKind::Caravan { .. } => (None, None),
                };
                self.place_bid_turn_with_tiers(round, part, turn_wants, turn_tiers)?;
            }
            let trades = self.settle_round(round)?;
            if trades == 0 {
                break;
            }
        }
        Ok(())
    }

    /// Collects all unposted eligible surplus goods for `part`, sorted by descending value then good index.
    fn collect_part_sales(
        &self,
        part: usize,
        wants: Option<&[u128]>,
    ) -> Result<Vec<Offer>, DataError> {
        let lp = self.participants[part].local_place;
        let goods_count = self.rules.goods.len();
        let pool = self.days[lp].pool;
        let mut wanted_sizes: Vec<(usize, u128, u128)> = Vec::new();
        for g in 0..goods_count {
            if self.turn_want(part, g, wants) > 0 {
                let item = &self.rules.goods[g];
                wanted_sizes.push((g, u128::from(item.volume_ml), u128::from(item.weight_g)));
            }
        }
        let mut candidates: Vec<(u128, Offer)> = Vec::new();
        for good in 0..goods_count {
            if self.posted_goods[part][good] {
                continue;
            }
            let sold = &self.rules.goods[good];
            let sv = u128::from(sold.volume_ml);
            let sw = u128::from(sold.weight_g);
            if sv > pool.volume_ml || sw > pool.weight_g {
                continue;
            }
            let mut has_other_want = false;
            let mut fits_pair = false;
            for &(g, pv, pw) in &wanted_sizes {
                if g == good {
                    continue;
                }
                has_other_want = true;
                if sv.saturating_add(pv) <= pool.volume_ml && sw.saturating_add(pw) <= pool.weight_g
                {
                    fits_pair = true;
                    break;
                }
            }
            if has_other_want && !fits_pair && !self.whole_wish_fits_pool(lp, part, good) {
                continue;
            }
            let price = self.day_price(part, good);
            let mut offer = |ware: Ware, surplus, amount: u128, animals| {
                let value = amount.saturating_mul(ware.worth(price));
                let offer = Offer {
                    lp,
                    ware,
                    surplus,
                    amount,
                    animals,
                };
                candidates.push((value, offer));
            };
            if let Some(species) = self.live[good] {
                let (wares, surplus) = self.new_animals(part, good, species, wants)?;
                for (ware, animals) in wares {
                    offer(ware, surplus, heads(&animals), animals);
                }
                continue;
            }
            let surplus = self.turn_surplus(part, good, wants)?;
            let amount = surplus.saturating_add(self.under_year_offer(part, good));
            if amount > 0 {
                offer(good.into(), surplus, amount, Vec::new());
            }
        }
        candidates.sort_by(|(a, x), (b, y)| b.cmp(a).then(x.ware.good.cmp(&y.ware.good)));
        Ok(candidates.into_iter().map(|(_, offer)| offer).collect())
    }

    /// Opens the sale of an offer. Each ware of a seller is posted once.
    fn post(&mut self, seller: usize, offer: Offer) {
        let Ware { good, pm } = offer.ware;
        if self.live[good].is_some() {
            let posted = self.posted_animals.entry((seller, good)).or_default();
            posted.extend(&offer.animals);
        } else {
            self.posted_goods[seller][good] = true;
        }
        self.sales.push(Sale {
            id: self.sales.len(),
            seller,
            local_place: offer.lp,
            good,
            pm,
            ask: self.participant_asking_price(seller, offer.ware, offer.surplus),
            amount: offer.amount,
            animals: offer.animals,
            bids: Vec::new(),
        });
    }

    #[cfg(test)]
    fn post_sale_turn(&mut self, part: usize, wants: Option<&[u128]>) -> Result<bool, DataError> {
        let candidates = self.collect_part_sales(part, wants)?;
        if let Some(offer) = candidates.first() {
            self.post(part, offer.clone());
            self.sync_sales_index();
            return Ok(true);
        }
        Ok(false)
    }

    /// Posts all unposted eligible surplus goods across all participants, interleaved by rank
    /// (every participant's #1 surplus first, then #2, etc.) to preserve fair round-robin posting order.
    fn post_all_sales_interleaved(
        &mut self,
        wants: &mut [u128],
        tiers: &mut [Option<usize>],
    ) -> Result<usize, DataError> {
        let mut per_part: Vec<Vec<Offer>> = Vec::with_capacity(self.participants.len());
        let mut max_rank = 0_usize;
        for part in 0..self.participants.len() {
            let participant = self.participants[part];
            let turn_wants = match participant.kind {
                ParticipantKind::Pop(pop) => {
                    self.days[participant.local_place]
                        .book
                        .fill_turn_wants_and_tiers(pop, wants, tiers);
                    Some(wants as &[u128])
                }
                ParticipantKind::Caravan { .. } => None,
            };
            let list = self.collect_part_sales(part, turn_wants)?;
            max_rank = max_rank.max(list.len());
            per_part.push(list);
        }
        let mut posted = 0_usize;
        for rank in 0..max_rank {
            for (part, list) in per_part.iter().enumerate() {
                if let Some(offer) = list.get(rank) {
                    self.post(part, offer.clone());
                    posted += 1;
                }
            }
        }
        if posted > 0 {
            self.sync_sales_index();
        }
        Ok(posted)
    }

    /// Record that `building` in `lp` now holds a positive share for `pop` (e.g. after digging),
    /// keeping `pop_buildings[lp][pop]` sorted in ascending building order.
    pub(super) fn record_pop_building(&mut self, lp: usize, pop: usize, building: usize) {
        let list = &mut self.pop_buildings[lp][pop];
        if let Err(pos) = list.binary_search(&building) {
            list.insert(pos, building);
        }
    }

    /// Synchronize any sales pushed directly onto `self.sales` (e.g. by tests) into `sales_by_good`
    /// in posting order, keeping `self.sales` authoritative.
    fn sync_sales_index(&mut self) {
        if self.sales_indexed_len > self.sales.len() {
            for list in &mut self.sales_by_good {
                list.clear();
            }
            self.sales_indexed_len = 0;
        }
        for idx in self.sales_indexed_len..self.sales.len() {
            let sale = &self.sales[idx];
            if sale.amount > 0 {
                self.sales_by_good[sale.good].push(idx);
            }
        }
        self.sales_indexed_len = self.sales.len();
    }

    /// Remove closed (`amount == 0`) sales from `sales_by_good` while preserving posting order.
    fn prune_closed_sales(&mut self) {
        self.sync_sales_index();
        for list in &mut self.sales_by_good {
            list.retain(|&idx| self.sales[idx].amount > 0);
        }
    }

    /// Places at most one bid on an open sale for the highest-priority wanted good (rules 14–15b).
    /// Per owner direction (Option A), buyers skip unavailable goods across tiers (necessities first,
    /// then niceties/luxuries), holding tier 1/2 bids until Round 2+ when any tier-0 necessity is
    /// unmet so higher-status sellers can post Round-1 necessities first.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(super) fn place_bid_turn(
        &mut self,
        round: usize,
        buyer: usize,
        wants: Option<&[u128]>,
    ) -> Result<(), DataError> {
        self.place_bid_turn_with_tiers(round, buyer, wants, None)
    }

    fn place_bid_turn_with_tiers(
        &mut self,
        _round: usize,
        buyer: usize,
        wants: Option<&[u128]>,
        tiers: Option<&[Option<usize>]>,
    ) -> Result<(), DataError> {
        self.sync_sales_index();
        let goods_count = self.rules.goods.len();
        let hungry = self.participant_hungry(buyer);
        let use_index = self.sales_indexed_len == self.sales.len();
        let mut candidates: Vec<(usize, usize, u128, usize, u128)> = Vec::new();
        for good in 0..goods_count {
            if hungry && self.rules.goods[good].kcal == 0 {
                continue;
            }
            let want = self.turn_want(buyer, good, wants);
            if want == 0 {
                continue;
            }
            let Some(tier) = tiers.map_or_else(
                || self.lowest_funded_tier(buyer, good),
                |cached| cached[good],
            ) else {
                continue;
            };
            if use_index
                && !self.sales_by_good[good]
                    .iter()
                    .any(|&idx| self.sales[idx].amount > 0)
            {
                // `participant_spare` is infallible for non-livestock goods; preserve live-animal
                // herd-plan / estate-lock validation before skipping unavailable sales.
                if self.live[good].is_some() {
                    let _ = self.participant_spare(buyer, good)?;
                }
                continue;
            }
            let spare = self.participant_spare(buyer, good)?;
            let gap = want.saturating_sub(spare);
            let gap_val = gap.saturating_mul(self.day_price(buyer, good));
            candidates.push((tier, self.mend_place(buyer, good), gap_val, good, want));
        }
        if candidates.is_empty() {
            return Ok(());
        }
        // Lowest funded tier first, then the food that mends what the home is short of, then biggest gap valued at D, then lowest good index.
        candidates.sort_by(|a, b| {
            (a.0, a.1)
                .cmp(&(b.0, b.1))
                .then(b.2.cmp(&a.2))
                .then(a.3.cmp(&b.3))
        });

        let mut buyer_surpluses: Option<Vec<(u128, Ware, u128)>> = None;
        let mut has_zero_ask: Option<bool> = None;
        for (_, _, _, good, want) in candidates {
            if buyer_surpluses.as_ref().is_some_and(Vec::is_empty)
                && !self.has_held(buyer)
                && !*has_zero_ask
                    .get_or_insert_with(|| self.sales.iter().any(|s| s.amount > 0 && s.ask == 0))
            {
                break;
            }
            let w = self.turn_willing_price(buyer, good, wants);
            if w == 0 {
                continue;
            }
            let mut bid = Bid::new(buyer, 0, want);
            if let Some((sale_idx, quote)) =
                self.best_sale_cached(&bid, good, w, wants, &mut buyer_surpluses)?
            {
                bid.quote = quote;
                self.sales[sale_idx].bids.push(bid);
                return Ok(());
            }
        }
        Ok(())
    }

    /// The place of a food among those that the buyer has money for before the rest of its food (CK-799), and after them all for any
    /// other good.
    fn mend_place(&self, buyer: usize, good: usize) -> usize {
        let participant = self.participants[buyer];
        let ParticipantKind::Pop(pop) = participant.kind else {
            return usize::MAX;
        };
        let rows = self.days[participant.local_place].book.funded.as_ref();
        rows.and_then(|rows| rows.get(pop))
            .and_then(|rows| {
                rows.iter().position(|row| {
                    row.funded > 0
                        && matches!(row.destination, Destination::Mend { good: mends, .. } if mends == good)
                })
            })
            .unwrap_or(usize::MAX)
    }

    /// The cheapest open sale of `good` that can fill some of the bid, the earlier on a tie, and what the buyer can quote for it.
    fn best_sale(
        &self,
        bid: &Bid,
        good: usize,
        willing: u128,
    ) -> Result<Option<(usize, u128)>, DataError> {
        let mut buyer_surpluses = None;
        self.best_sale_cached(bid, good, willing, None, &mut buyer_surpluses)
    }

    fn best_sale_cached(
        &self,
        bid: &Bid,
        good: usize,
        willing: u128,
        buyer_wants: Option<&[u128]>,
        buyer_surpluses: &mut Option<Vec<(u128, Ware, u128)>>,
    ) -> Result<Option<(usize, u128)>, DataError> {
        let mut best: Option<(u128, usize, u128)> = None;
        if self.sales_indexed_len == self.sales.len() {
            for &sale_idx in &self.sales_by_good[good] {
                let sale = &self.sales[sale_idx];
                let ask = sale.ask;
                let willing = self.willing_for(bid, sale, willing, buyer_wants);
                if !self.may_bid(bid.buyer, sale)
                    || willing < ask
                    || best.is_some_and(|(least, _, _)| ask >= least)
                {
                    continue;
                }
                if let Some((quote, _)) = self.quote_at_ask_with_wants(
                    sale_idx,
                    bid,
                    willing,
                    buyer_wants,
                    buyer_surpluses,
                )? {
                    best = Some((ask, sale_idx, quote));
                }
            }
        } else {
            for (sale_idx, sale) in self.sales.iter().enumerate() {
                let ask = sale.ask;
                let willing = self.willing_for(bid, sale, willing, buyer_wants);
                if sale.good != good
                    || !self.may_bid(bid.buyer, sale)
                    || willing < ask
                    || best.is_some_and(|(least, _, _)| ask >= least)
                {
                    continue;
                }
                if let Some((quote, _)) = self.quote_at_ask_with_wants(
                    sale_idx,
                    bid,
                    willing,
                    buyer_wants,
                    buyer_surpluses,
                )? {
                    best = Some((ask, sale_idx, quote));
                }
            }
        }
        Ok(best.map(|(_, sale_idx, quote)| (sale_idx, quote)))
    }

    /// What a buyer pays at most for a unit of a sale, if it pays `healthy` for one in full condition.
    fn willing_for(&self, bid: &Bid, sale: &Sale, healthy: u128, wants: Option<&[u128]>) -> u128 {
        if sale.pm == 1000 || bid.repair.is_some() {
            return healthy;
        }
        self.turn_willing_price(bid.buyer, sale.ware(), wants)
    }

    fn bid_willing_price(&self, bid: &Bid, ware: impl Into<Ware>) -> u128 {
        bid.repair.map_or_else(
            || self.participant_willing_price(bid.buyer, ware),
            |order| self.repair_willing_price(order),
        )
    }

    /// What a buyer who pays no more than `most` for one unit can quote on a sale, and the seller's valuation for it. Nothing if no
    /// amount is feasible at the asking price, ignoring the pool (rule 15b). A deal that takes fuel from under the seller's year
    /// comes first; else the buyer has the surplus, as any other. Only where its free goods buy nothing may it add its last resort. `buyer_surpluses` keeps what the buyer can give while nothing is traded.
    fn quote_at_ask(
        &self,
        sale_idx: usize,
        bid: &Bid,
        most: u128,
        buyer_surpluses: &mut Option<Vec<(u128, Ware, u128)>>,
    ) -> Result<Option<(u128, SellerValuation)>, DataError> {
        self.quote_at_ask_with_wants(sale_idx, bid, most, None, buyer_surpluses)
    }

    fn quote_at_ask_with_wants(
        &self,
        sale_idx: usize,
        bid: &Bid,
        most: u128,
        buyer_wants: Option<&[u128]>,
        buyer_surpluses: &mut Option<Vec<(u128, Ware, u128)>>,
    ) -> Result<Option<(u128, SellerValuation)>, DataError> {
        let sale = &self.sales[sale_idx];
        for (for_need, with_held) in [(true, false), (false, false), (false, true)] {
            if for_need && !self.sells_for_need(sale_idx, bid)? {
                continue;
            }
            if with_held && !self.gives_held(sale_idx, bid) {
                continue;
            }
            let valuation = if bid.repair.is_some() {
                self.bid_valuation(bid, sale.seller, sale.good)?
            } else {
                let sorted = if let Some(cached) = buyer_surpluses.as_deref() {
                    cached
                } else {
                    let built = self.sorted_buyer_surpluses_with_wants(bid.buyer, buyer_wants)?;
                    buyer_surpluses.insert(built).as_slice()
                };
                if with_held {
                    self.value_with_held(sale, bid.buyer, sorted)?
                } else {
                    self.value_sorted_surpluses(sale.seller, sale.good, sorted, for_need)?
                }
            };
            let quote = most.min(valuation.total_worth);
            if quote < sale.ask {
                continue;
            }
            let terms = Terms {
                price: sale.ask,
                bid: quote,
            };
            if self
                .bid_quantity(sale_idx, bid, terms, false, &valuation)?
                .is_some()
            {
                return Ok(Some((quote, valuation)));
            }
        }
        Ok(None)
    }

    fn bid_valuation(
        &self,
        bid: &Bid,
        seller: usize,
        good: usize,
    ) -> Result<SellerValuation, DataError> {
        match bid.repair {
            Some(order) => self.repair_valuation(order, seller),
            None => self.seller_valuation(bid.buyer, seller, good),
        }
    }

    fn bid_quantity(
        &self,
        sale_idx: usize,
        bid: &Bid,
        terms: Terms,
        check_pool: bool,
        valuation: &SellerValuation,
    ) -> Result<Option<TradePlan>, DataError> {
        match bid.repair {
            Some(order) => self.repair_quantity(sale_idx, order, terms, check_pool, valuation),
            None => self.find_best_quantity(
                sale_idx,
                bid.buyer,
                terms,
                Some(bid.want),
                check_pool,
                valuation,
            ),
        }
    }

    /// Settles all bids of the round in sale posting order, one winner at a time (rules 16–20).
    pub(super) fn settle_round(&mut self, round: usize) -> Result<usize, DataError> {
        let mut trades = 0_usize;
        for sale_idx in 0..self.sales.len() {
            while self.sales[sale_idx].amount > 0 && !self.sales[sale_idx].bids.is_empty() {
                let good = self.sales[sale_idx].good;
                let seller = self.sales[sale_idx].seller;
                let ask = self.sales[sale_idx].ask;
                // Keep sale amount synced with what the seller still offers.
                let ware = self.sales[sale_idx].ware();
                let limit = self.sale_limit(&self.sales[sale_idx])?;
                if limit < self.sales[sale_idx].amount {
                    self.sales[sale_idx].amount = limit;
                }
                if self.sales[sale_idx].amount == 0 {
                    break;
                }

                // Rule 16: re-quote every remaining bid before each winner and drop infeasible bids.
                let pending = std::mem::take(&mut self.sales[sale_idx].bids);
                let mut live_bids: Vec<(Bid, u128, SellerValuation)> =
                    Vec::with_capacity(pending.len());
                for bid in pending {
                    let w = self.bid_willing_price(&bid, ware);
                    if w < ask {
                        continue;
                    }
                    // Drop if no positive quantity is feasible at `ask` ignoring the pool.
                    let most = w.min(bid.quote);
                    if let Some((requote, valuation)) =
                        self.quote_at_ask(sale_idx, &bid, most, &mut None)?
                    {
                        live_bids.push((bid, requote, valuation));
                    }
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
                let (winner_bid, quote, winner_val) = iter.next().expect("live_bids is non-empty");
                let terms = Terms { price, bid: quote };
                self.sales[sale_idx].bids = iter.map(|(b, _, _)| b).collect();

                // Rule 18: greatest feasible quantity including the pool.
                if let Some(plan) =
                    self.bid_quantity(sale_idx, &winner_bid, terms, true, &winner_val)?
                {
                    self.commit_trade(round, plan)?;
                    trades += 1;
                } else {
                    if winner_val.for_need {
                        // Without fuel from under the seller's year it is a bid as any other: it is quoted, ranked and priced anew.
                        self.sales[sale_idx].bids.push(Bid {
                            surplus_only: true,
                            ..winner_bid
                        });
                    } else {
                        self.record_barred_bid(sale_idx, &winner_bid, terms, &winner_val)?;
                    }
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
        self.prune_closed_sales();
        Ok(trades)
    }

    /// All nonzero buyer surpluses sorted by buyer's day-price value descending, then good index.
    fn sorted_buyer_surpluses_with_wants(
        &self,
        buyer: usize,
        wants: Option<&[u128]>,
    ) -> Result<Vec<(u128, Ware, u128)>, DataError> {
        let mut buyer_surpluses = Vec::new();
        for g in 0..self.rules.goods.len() {
            for (ware, s) in self.ware_surpluses(buyer, g, wants)? {
                let price = ware.worth(self.day_price(buyer, g));
                buyer_surpluses.push((s.saturating_mul(price), ware, s));
            }
        }
        buyer_surpluses.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.good.cmp(&b.1.good)));
        Ok(buyer_surpluses)
    }

    /// Computes seller's valuation `B` of the buyer's maximum payment basket (rules 10, 15a, 19).
    pub(super) fn seller_valuation(
        &self,
        buyer: usize,
        seller: usize,
        sale_good: usize,
    ) -> Result<SellerValuation, DataError> {
        let surpluses = self.means(buyer, sale_good)?;
        self.value_surpluses(buyer, seller, sale_good, surpluses)
    }

    /// The `(ware, units)` a buyer can give for the good on sale.
    fn means(&self, buyer: usize, sale_good: usize) -> Result<Vec<(Ware, u128)>, DataError> {
        let mut surpluses = Vec::new();
        for g in (0..self.rules.goods.len()).filter(|&g| g != sale_good) {
            surpluses.extend(self.ware_surpluses(buyer, g, None)?);
        }
        Ok(surpluses)
    }

    /// The seller's valuation of the `(ware, units)` a buyer can give, none of them the good on sale.
    fn value_surpluses(
        &self,
        buyer: usize,
        seller: usize,
        sale_good: usize,
        surpluses: Vec<(Ware, u128)>,
    ) -> Result<SellerValuation, DataError> {
        let mut buyer_surpluses: Vec<(u128, Ware, u128)> = surpluses
            .into_iter()
            .map(|(ware, s)| {
                let price = ware.worth(self.day_price(buyer, ware.good));
                (s.saturating_mul(price), ware, s)
            })
            .collect();
        // Buyer's surplus goods ordered biggest surplus by buyer's D first, then good index.
        buyer_surpluses.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.good.cmp(&b.1.good)));
        self.value_sorted_surpluses(seller, sale_good, &buyer_surpluses, false)
    }

    /// The seller's valuation of pre-sorted `(value, ware, units)` buyer surpluses, skipping `sale_good`. With `for_need` it
    /// reads all that the seller wishes for its own home, since the fuel from under its year is its means.
    #[expect(
        clippy::too_many_lines,
        reason = "Values buyer surplus goods in D-order against both resident funded routes and caravan plans."
    )]
    fn value_sorted_surpluses(
        &self,
        seller: usize,
        sale_good: usize,
        buyer_surpluses: &[(u128, Ware, u128)],
        for_need: bool,
    ) -> Result<SellerValuation, DataError> {
        let goods_count = self.rules.goods.len();

        let mut total_worth = 0_u128;
        let mut goods = Vec::new();

        match self.participants[seller].kind {
            ParticipantKind::Pop(sp) => {
                let slp = self.participants[seller].local_place;
                let book = &self.days[slp].book;
                let whole = for_need.then(|| book.whole_wishes(sp));
                let base_rows = whole
                    .as_ref()
                    .or_else(|| book.funded.as_ref().and_then(|rows| rows.get(sp)));
                let Some(base_rows) = base_rows.filter(|rows| !rows.is_empty()) else {
                    return Ok(SellerValuation {
                        total_worth: 0,
                        goods,
                        purse: None,
                        for_need,
                        held: false,
                    });
                };
                // Filter to goods the seller actually values before cloning funded rows or job lacks.
                let mut candidates = Vec::new();
                for &(_, ware, buyer_surplus) in buyer_surpluses {
                    if ware.good == sale_good {
                        continue;
                    }
                    let w_seller = if for_need {
                        self.whole_wish_price(seller, base_rows, ware)
                    } else {
                        self.participant_willing_price(seller, ware)
                    };
                    if w_seller > 0 {
                        candidates.push((ware, buyer_surplus, w_seller));
                    }
                }
                if candidates.is_empty() {
                    return Ok(SellerValuation {
                        total_worth: 0,
                        goods,
                        purse: None,
                        for_need,
                        held: false,
                    });
                }
                // Determine whether a resident seller's live-animal sale pays into a building (no personal
                // given-up-job animals on offer, so every unit comes from a building herd).
                let building_only_live_sale =
                    self.live[sale_good].is_some() && book.raw_position(sp, sale_good).spare == 0;
                let mut sim_rows = base_rows.clone();
                let needs_jobs = !self.places[slp].trade.jobs.is_empty()
                    && sim_rows
                        .iter()
                        .any(|r| matches!(r.destination, Destination::Job { .. }));
                let mut job_lacks: Vec<Vec<u64>> = if needs_jobs {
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

                for (ware, buyer_surplus, w_seller) in candidates {
                    let g = ware.good;
                    let building_payment = building_only_live_sale && self.live[g].is_none();
                    let data = &self.rules.goods[g];
                    let route = crate::budget::route(
                        &sim_rows,
                        g,
                        self.good_supplies[g],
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
                    goods.push(PayGood {
                        ware,
                        worth: w_seller,
                        most: route.units,
                        held: false,
                    });
                }
            }
            ParticipantKind::Caravan { visit_index, .. } => {
                let slp = self.participants[seller].local_place;
                let visit = &self.days[slp].visitors[visit_index];
                // A good may come more than once: animals by what they fetch, and grain by what is free of it and what is kept. The plan counts
                // units, in whatever condition they are, so all of them are for the same demand.
                let mut taken = BTreeMap::<usize, u128>::new();
                for &(_, ware, buyer_surplus) in buyer_surpluses {
                    let g = ware.good;
                    if g == sale_good {
                        continue;
                    }
                    let w_seller = self.participant_willing_price(seller, ware);
                    if w_seller == 0 {
                        continue;
                    }
                    let seller_want = u128::from(
                        visit.expedition.plan.wanted[g]
                            .saturating_sub(visit.expedition.received[g]),
                    );
                    let taken = taken.entry(g).or_default();
                    let take = buyer_surplus.min(seller_want.saturating_sub(*taken));
                    if take == 0 {
                        continue;
                    }
                    *taken += take;
                    total_worth = total_worth.saturating_add(take.saturating_mul(w_seller));
                    goods.push(PayGood {
                        ware,
                        worth: w_seller,
                        most: take,
                        held: false,
                    });
                }
            }
        }

        Ok(SellerValuation {
            total_worth,
            goods,
            purse: None,
            for_need,
            held: false,
        })
    }

    /// Finds how much the buyer takes on these `terms`: starts at a simple upper limit and searches down
    /// for an amount with a fair payment that passes every rule 18 check (CK-656). Without the pool
    /// this only screens a bid, so the first amount that passes is enough.
    pub(super) fn find_best_quantity(
        &self,
        sale_idx: usize,
        buyer: usize,
        terms: Terms,
        bid_want_cap: Option<u128>,
        check_pool: bool,
        valuation: &SellerValuation,
    ) -> Result<Option<TradePlan>, DataError> {
        let sale = &self.sales[sale_idx];
        let good = sale.good;

        let mut buyer_want = self.participant_want(buyer, good);
        if let Some(limit) = bid_want_cap {
            buyer_want = buyer_want.min(limit);
        }
        if valuation.held {
            buyer_want = buyer_want.min(self.food_wanted(buyer, good));
        }
        let surplus = self.sale_surplus(sale)?;
        // A home short of fuel may take more than the surplus, for its own fire alone (CK-762).
        let (above, limit) = if valuation.for_need {
            (surplus, self.most_for_need(sale_idx, buyer, surplus))
        } else {
            (0, surplus)
        };
        let mut cap = buyer_want.min(sale.amount).min(limit);
        if cap <= above || valuation.total_worth < terms.price {
            return Ok(None);
        }

        // Exact safe buyer room upper bound (never skips a feasible q).
        match self.participants[buyer].kind {
            ParticipantKind::Caravan { visit_index, .. } => {
                let visit = &self.days[self.participants[buyer].local_place].visitors[visit_index];
                let bound = capacity_bound(self.rules, &visit.expedition, good)
                    .min(u128::from(crate::trade_data::expedition::MOST_UNITS));
                cap = cap.min(bound);
            }
            ParticipantKind::Pop(bp) => {
                let blp = self.participants[buyer].local_place;
                let max_room = self.max_buyer_room_upper_bound(blp, bp, good, valuation)?;
                cap = cap.min(max_room);
            }
        }
        self.search_quantity(
            sale_idx,
            terms,
            (above, cap),
            check_pool,
            valuation,
            |q, basket, agreed| self.plan_trade(sale_idx, buyer, agreed, q, check_pool, basket),
        )
    }

    /// The search from `cap` down to more than `above`, as far as the payment and the pool reach.
    fn search_quantity(
        &self,
        sale_idx: usize,
        terms: Terms,
        (above, mut cap): (u128, u128),
        check_pool: bool,
        valuation: &SellerValuation,
        mut check: impl FnMut(u64, &Basket, Agreed) -> Result<Option<TradePlan>, DataError>,
    ) -> Result<Option<TradePlan>, DataError> {
        let price = terms.price;
        let (good, lp) = (self.sales[sale_idx].good, self.sales[sale_idx].local_place);
        if price > 0 {
            cap = cap.min(valuation.total_worth / price);
        }
        if cap == 0 {
            return Ok(None);
        }

        // Exact safe pool upper bound: pool volume and weight are monotonically non-decreasing in q.
        if check_pool {
            let pool = self.days[lp].pool;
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
                for item in &valuation.goods {
                    let pv = u128::from(self.rules.goods[item.ware.good].volume_ml);
                    let pw = u128::from(self.rules.goods[item.ware.good].weight_g);
                    let mut u_bound = item.most;
                    if pv > 0 {
                        u_bound = u_bound.min(pool.volume_ml / pv);
                    }
                    if pw > 0 {
                        u_bound = u_bound.min(pool.weight_g / pw);
                    }
                    max_pool_pay_val =
                        max_pool_pay_val.saturating_add(u_bound.saturating_mul(item.worth));
                }
                cap = cap.min(max_pool_pay_val / price);
                if cap == 0 {
                    return Ok(None);
                }
            }
        }

        let (Ok(above), Ok(start)) = (u64::try_from(above), u64::try_from(cap)) else {
            return Ok(None);
        };
        search_above(
            &valuation.goods,
            terms,
            (above, start),
            !check_pool,
            |q, basket, value| check(q, basket, Agreed { price, value }),
        )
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
        let mut used_ml = self.home_volume(place, pop)?;
        for item in &valuation.goods {
            let pg = item.ware.good;
            if self.live[pg].is_none() && !self.rules.goods[pg].stacked_outside {
                let avail = day
                    .estate_locks
                    .personal_available(pop, pg, place.pops[pop].stock[pg])
                    .ok_or_else(|| missing_data("swap.estate".into(), "invalid personal lock"))?;
                let freed_u = item.most.min(u128::from(avail));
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
                .any(|item| self.live[item.ware.good].is_some())
        {
            for (b, building) in place.buildings.iter().enumerate() {
                let owns_herd = valuation.goods.iter().any(|item| {
                    self.live[item.ware.good].is_some()
                        && day.parts.spare[b][pop][item.ware.good] > 0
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

    /// Tests one amount and its payment under every rule 18 check (with the pool optional for bid
    /// and re-quote screening) and returns the exact plan if they all pass.
    fn plan_trade(
        &self,
        sale_idx: usize,
        buyer: usize,
        agreed: Agreed,
        q: u64,
        check_pool: bool,
        basket: &Basket,
    ) -> Result<Option<TradePlan>, DataError> {
        let good = self.sales[sale_idx].good;

        // 1. Arithmetic pool check (rule 3, before any caravan packing).
        let Some(size) = self.pool_share(sale_idx, q, basket, check_pool) else {
            return Ok(None);
        };

        // 2. Plan source debits for the buyer giving the payment.
        let Some(buyer_debits) = self.plan_payment_debits(buyer, basket)? else {
            return Ok(None);
        };

        // 3. Arithmetic check: resident buyer receipt room AFTER basket leaves buyer (rule 18).
        let receipt = match self.participants[buyer].kind {
            ParticipantKind::Pop(bp) => {
                let blp = self.participants[buyer].local_place;
                let seller = self.sales[sale_idx].seller;
                let planned = if self.units_under_year(seller, good, q)? > 0 {
                    self.plan_need_receipt(blp, bp, good, q, basket, &buyer_debits)?
                } else if buyer_debits.iter().any(|debit| !debit.held.is_empty()) {
                    self.plan_food_receipt(blp, bp, good, q, basket, &buyer_debits)?
                } else {
                    self.plan_buyer_receipt(blp, bp, good, q, basket, &buyer_debits)?
                };
                match planned {
                    Some((rows, deliveries)) => (Some(rows), deliveries),
                    None => return Ok(None),
                }
            }
            ParticipantKind::Caravan { .. } => (None, Vec::new()),
        };
        self.complete_plan(
            sale_idx,
            buyer,
            agreed,
            q,
            size,
            basket,
            buyer_debits,
            receipt,
            None,
        )
    }

    /// The seller's side of a trade whose payment and delivery the buyer can manage, and the whole plan if every check passes.
    #[expect(
        clippy::too_many_arguments,
        reason = "The plan joins the sale, price, amount and capacity with the buyer's payment, receipt and repair."
    )]
    fn complete_plan(
        &self,
        sale_idx: usize,
        buyer: usize,
        agreed: Agreed,
        q: u64,
        (pool_volume_ml, pool_weight_g): (u128, u128),
        basket: &Basket,
        buyer_debits: Vec<SourceDebit>,
        (buyer_final_rows, buyer_deliveries): AnyReceiptPlan,
        repair: Option<usize>,
    ) -> Result<Option<TradePlan>, DataError> {
        let good = self.sales[sale_idx].good;
        let seller = self.sales[sale_idx].seller;
        let Some(seller_debit) = self.plan_sale_debit(&self.sales[sale_idx], q)? else {
            return Ok(None);
        };

        // 4. Arithmetic check: resident seller receipt room AFTER `q` leaves seller (rule 18).
        let for_need = self.units_under_year(seller, good, q)? > 0;
        let mut seller_unpaid = None;
        let (seller_final_rows, seller_leg_deliveries) = match self.participants[seller].kind {
            ParticipantKind::Pop(sp) => {
                let slp = self.participants[seller].local_place;
                let repair = repair
                    .filter(|_| self.participants[buyer].local_place == slp)
                    .map(|index| (index, q, buyer_debits.as_slice()));
                let book = &self.days[slp].book;
                let rows = if for_need {
                    Some(book.whole_wishes(sp))
                } else {
                    book.funded.as_ref().and_then(|rows| rows.get(sp)).cloned()
                };
                let Some(rows) = rows else {
                    return Ok(None);
                };
                let source = (good, &seller_debit);
                match self.plan_seller_receipts(slp, sp, rows, source, basket, repair)? {
                    Some((left, legs)) if for_need => {
                        let (rows, unpaid) = book.split_wishes(sp, left);
                        seller_unpaid = Some(unpaid);
                        (Some(rows), legs)
                    }
                    Some((rows, legs)) => (Some(rows), legs),
                    None => return Ok(None),
                }
            }
            ParticipantKind::Caravan { .. } => {
                (None, (0..basket.len()).map(|_| Vec::new()).collect())
            }
        };

        // 5. Caravan packing checks ONLY after all arithmetic checks pass (rule 18).
        if let ParticipantKind::Caravan { visit_index, .. } = self.participants[buyer].kind {
            let visit = &self.days[self.participants[buyer].local_place].visitors[visit_index];
            let mut load = visit.received.clone();
            let Some(total) = load[good].checked_add(q) else {
                return Ok(None);
            };
            load[good] = total;
            if !visit.expedition.assigns_home(self.rules, &load) {
                return Ok(None);
            }
        }
        if let ParticipantKind::Caravan { visit_index, .. } = self.participants[seller].kind {
            let visit = &self.days[self.participants[seller].local_place].visitors[visit_index];
            let mut load = visit.received.clone();
            for &(ware, pu) in basket {
                let load = &mut load[ware.good];
                let Some(total) = load.checked_add(pu) else {
                    return Ok(None);
                };
                *load = total;
                let paid = basket.iter().filter(|row| row.0.good == ware.good);
                let paid: u128 = paid.map(|row| u128::from(row.1)).sum();
                let trip = &visit.expedition;
                let lacks = trip.plan.wanted[ware.good].saturating_sub(trip.received[ware.good]);
                if paid > u128::from(lacks) {
                    return Ok(None);
                }
            }
            if !visit.expedition.assigns_home(self.rules, &load) {
                return Ok(None);
            }
        }

        let payments = basket
            .iter()
            .copied()
            .zip(buyer_debits)
            .zip(seller_leg_deliveries)
            .map(
                |(((ware, pu), buyer_debit), seller_deliveries)| PaymentLeg {
                    ware,
                    units: pu,
                    buyer_debit,
                    seller_deliveries,
                },
            )
            .collect();

        Ok(Some(TradePlan {
            sale_idx,
            buyer,
            quantity: q,
            agreed,
            pool_volume_ml,
            pool_weight_g,
            seller_debit,
            buyer_deliveries,
            buyer_final_rows,
            seller_final_rows,
            seller_unpaid,
            payments,
            repair,
        }))
    }

    /// The volume and weight of a trade, unless they are checked against the sale's pool and do not fit.
    fn pool_share(
        &self,
        sale_idx: usize,
        q: u64,
        basket: &Basket,
        check_pool: bool,
    ) -> Option<(u128, u128)> {
        let sale = &self.sales[sale_idx];
        let (volume_ml, weight_g) = self.trade_size(sale.good, q, basket)?;
        let fits = !check_pool || self.days[sale.local_place].pool.fits(volume_ml, weight_g);
        fits.then_some((volume_ml, weight_g))
    }

    /// Volume and weight that a trade carries through the place's market, both ways.
    fn trade_size(&self, good: usize, q: u64, basket: &Basket) -> Option<(u128, u128)> {
        let mut volume_ml = 0_u128;
        let mut weight_g = 0_u128;
        for &(ware, units) in std::iter::once(&(good.into(), q)).chain(basket) {
            let data = &self.rules.goods[ware.good];
            let units = u128::from(units);
            volume_ml = volume_ml.checked_add(units.checked_mul(u128::from(data.volume_ml))?)?;
            weight_g = weight_g.checked_add(units.checked_mul(u128::from(data.weight_g))?)?;
        }
        Some((volume_ml, weight_g))
    }

    /// Plans how `part` gives `units` of `good`: personal store/account first, then buildings in
    /// index order.
    fn plan_source_debit(
        &self,
        part: usize,
        ware: Ware,
        units: u64,
    ) -> Result<Option<SourceDebit>, DataError> {
        let good = ware.good;
        if units == 0 {
            return Ok(Some(SourceDebit::default()));
        }
        let p = self.participants[part];
        match p.kind {
            ParticipantKind::Caravan { visit_index, .. } => {
                if let Some(species) = self.live[good] {
                    return self.plan_hold_debit(part, ware, species, units);
                }
                let visit = &self.days[p.local_place].visitors[visit_index];
                Ok((visit.cargo[good] >= units).then(|| SourceDebit {
                    sources: vec![(0, units)],
                    ..SourceDebit::default()
                }))
            }
            ParticipantKind::Pop(pop) => {
                let spare = self.days[p.local_place].book.raw_position(pop, good).spare;
                self.plan_household_debit(p.local_place, pop, ware, units, spare)
            }
        }
    }

    /// Takes `units` from a household's own `personal_spare` first, then from its parts of the buildings' spare goods.
    fn plan_household_debit(
        &self,
        lp: usize,
        pop: usize,
        ware: Ware,
        units: u64,
        personal_spare: u128,
    ) -> Result<Option<SourceDebit>, DataError> {
        let good = ware.good;
        if let Some(species) = self.live[good] {
            return self.plan_animal_debit((lp, pop), ware, species, units, personal_spare);
        }
        let day = &self.days[lp];
        let place = &self.places[lp];
        let exchange = self.exchange_for(lp);
        let mut left = u128::from(units);
        let mut sources = Vec::new();
        let mut from_own_store = 0_u64;

        let from_personal = left.min(personal_spare);
        if from_personal > 0 {
            let fp = u64::try_from(from_personal).unwrap_or(u64::MAX);
            sources.push((0, fp));
            left -= from_personal;
            let avail = day
                .estate_locks
                .personal_available(pop, good, place.pops[pop].stock[good])
                .ok_or_else(|| missing_data("swap.estate".into(), "invalid personal lock"))?;
            // The grain that it keeps there stays, and what is free may lie in an account.
            let kept = day.parts.food.home(pop)?.grain.at(GrainPlace::Store, good);
            from_own_store = avail.saturating_sub(kept).min(fp);
        }
        for &b in &self.pop_buildings[lp][pop] {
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
            animals: Vec::new(),
            from_own_store,
            held: Vec::new(),
        }))
    }

    /// Room in a building for `good` as an input, counted after the payment's goods have left the building.
    fn input_room(
        &self,
        lp: usize,
        building_index: usize,
        good: usize,
        basket: &[(Ware, u64)],
        buyer_debits: &[SourceDebit],
    ) -> Result<u128, DataError> {
        let building = &self.places[lp].buildings[building_index];
        let mut used = volume_used(self.rules, &building.stock, None)?;
        for (&(ware, _), debit) in basket.iter().zip(buyer_debits) {
            let pg = ware.good;
            if self.rules.goods[pg].stacked_outside {
                continue;
            }
            for &(_, amt) in debit
                .sources
                .iter()
                .filter(|item| item.0 == building_index + 1)
            {
                let freed =
                    u128::from(amt).saturating_mul(u128::from(self.rules.goods[pg].volume_ml));
                used = used.saturating_sub(freed);
            }
        }
        let free = receipt_capacity_ml(self.rules, building)?.saturating_sub(used);
        self.building_store_room_from(building, good, building.stock[good], free)
    }

    /// The room that a home's stock and the feed that lies open with it take.
    fn home_volume(&self, place: &PlaceState, pop: usize) -> Result<u128, DataError> {
        let home = &place.pops[pop];
        crate::HomeSize::of(self.rules, home)?.used_ml(self.rules, &home.stock)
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
    /// volume (after outgoing goods have left). Room held for the building's own work is not free.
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
        let held = crate::workshop_store::held_units(building, good);
        let by_limit = u128::from(cap.saturating_sub(stock_of_good).saturating_sub(held));
        let free_ml = free_ml.saturating_sub(crate::workshop_store::held_ml(self.rules, building));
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
    /// Returns the route if all `q` units fit.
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
        basket_items: &[(Ware, u64)],
        buyer_debits: &[SourceDebit],
    ) -> Result<Option<BuyerReceiptPlan>, DataError> {
        let place = &self.places[lp];
        let day = &self.days[lp];
        let Some(mut sim_rows) = day
            .book
            .funded
            .as_ref()
            .and_then(|rows| rows.get(pop))
            .cloned()
        else {
            return Ok(None);
        };

        let herd_targets: Option<(Vec<Option<usize>>, Vec<u64>)> =
            if self.paid_from_herds(good, basket_items, buyer_debits) {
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
                    self.good_supplies[good],
                    data.base_price,
                    u128::from(part_units),
                    target_room,
                    true,
                    0,
                    |_| 0,
                )?;
                if route.units != u128::from(part_units) {
                    return Ok(None);
                }
                sim_rows.clone_from(&route.rows);
                deliveries.push((Some(b), part_units, route));
            }
            return Ok(Some((sim_rows, deliveries)));
        }

        let house_room = self.home_room_after(lp, pop, good, basket_items, buyer_debits)?;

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
                input_rooms[b] = self.input_room(lp, b, good, basket_items, buyer_debits)?;
            }
        }

        let data = &self.rules.goods[good];
        let route = crate::budget::route(
            &sim_rows,
            good,
            self.good_supplies[good],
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
            return Ok(None);
        }
        let final_rows = route.rows.clone();
        Ok(Some((final_rows, vec![(None, q, route)])))
    }

    /// Whether a buyer pays for a good that is no animal solely in animals drawn from building herds. The receipt then goes into
    /// those buildings' communal stock (CK-430 symmetry).
    fn paid_from_herds(
        &self,
        good: usize,
        basket: &[(Ware, u64)],
        buyer_debits: &[SourceDebit],
    ) -> bool {
        self.live[good].is_none()
            && !basket.is_empty()
            && basket
                .iter()
                .all(|&(ware, _)| self.live[ware.good].is_some())
            && buyer_debits
                .iter()
                .all(|d| !d.sources.is_empty() && d.sources.iter().all(|&(src, _)| src > 0))
    }

    /// Room for `good` in a home's own store, counted after the payment has left it.
    fn home_room_after(
        &self,
        lp: usize,
        pop: usize,
        good: usize,
        basket: &[(Ware, u64)],
        buyer_debits: &[SourceDebit],
    ) -> Result<u128, DataError> {
        let place = &self.places[lp];
        let people = Exchange::people(place, pop)?;
        let (_, capacity) = pop_store_limits(self.rules, people, good)?;
        let mut used_ml = self.home_volume(place, pop)?;
        for (&(ware, _), debit) in basket.iter().zip(buyer_debits) {
            let pg = ware.good;
            if debit.from_own_store > 0 && !self.rules.goods[pg].stacked_outside {
                let freed = u128::from(debit.from_own_store)
                    .saturating_mul(u128::from(self.rules.goods[pg].volume_ml));
                used_ml = used_ml.saturating_sub(freed);
            }
        }
        let free_ml = capacity.saturating_sub(used_ml);
        self.pop_store_room_from(people, good, place.pops[pop].stock[good], free_ml)
    }

    /// Checks whether a resident seller can receive the entire payment basket by its funded routes
    /// in CK-445 §5.1 tier order, counted after `q` units of `sale_good` have left it (rules 10, 18, 20). A `repair` in the same
    /// place, an order of the last step with the units bought and the payment's sources, is brought in first (CK-659).
    #[expect(
        clippy::too_many_lines,
        reason = "Multi-good basket routing tracks shared household, building, job and fuel-order capacity together."
    )]
    fn plan_seller_receipts(
        &self,
        lp: usize,
        pop: usize,
        mut sim_rows: Vec<Want>,
        (sale_good, seller_debit): (usize, &SourceDebit),
        basket_items: &[(Ware, u64)],
        repair: Option<(usize, u64, &[SourceDebit])>,
    ) -> Result<Option<SellerReceiptPlan>, DataError> {
        let place = &self.places[lp];
        if basket_items.is_empty() {
            return Ok(Some((sim_rows, Vec::new())));
        }

        let people = Exchange::people(place, pop)?;
        let (_, pop_capacity) = pop_store_limits(self.rules, people, sale_good)?;
        let mut pop_used_ml = self.home_volume(place, pop)?;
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
            if let Some((index, units, debits)) = repair {
                self.settle_repair_first(
                    index,
                    units,
                    basket_items,
                    debits,
                    &mut used,
                    &mut stocks,
                );
            }
            (used, caps, stocks)
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };

        let goods_count = self.rules.goods.len();
        let needs_jobs = !place.trade.jobs.is_empty()
            && sim_rows
                .iter()
                .any(|r| matches!(r.destination, Destination::Job { .. }));
        let mut job_lacks: Vec<Vec<u64>> = if needs_jobs {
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
        } else {
            Vec::new()
        };

        let mut all_legs = Vec::with_capacity(basket_items.len());
        for &(ware, pu) in basket_items {
            let pg = ware.good;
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
                    self.good_supplies[pg],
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
                    return Ok(None);
                }

                // Advance running store/building/job state for subsequent basket goods.
                for &(dest, amount) in &route.deliveries {
                    let amt = u64::try_from(amount).unwrap_or(u64::MAX);
                    match dest {
                        Destination::Fuel
                        | Destination::ComfortFuel
                        | Destination::Clothing
                        | Destination::Household(_)
                        | Destination::Mend { .. } => {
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

        Ok(Some((sim_rows, all_legs)))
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
        let ware = self.sales[sale_idx].ware();
        let good = ware.good;
        let buyer = plan.buyer;
        let buyer_lp = self.participants[buyer].local_place;
        let q = plan.quantity;
        let repair = plan.repair;
        let deliveries = self.building_deliveries(&plan);
        self.mark_visit(seller, false);
        self.mark_visit(buyer, false);

        let mut seller_touched_fuel_or_cloth = self.is_fuel_or_clothing(good);
        let mut buyer_touched_fuel_or_cloth = seller_touched_fuel_or_cloth;

        self.credit_workshops(&plan)?;
        let mut goods = plan.payments.iter().map(|leg| leg.ware.good).chain([good]);
        let food = goods.any(|good| self.rules.goods[good].food_value() > 0);
        let food_out =
            (food && crate::food_plan::milling_active(self.rules)).then(|| self.food_out(&plan));

        // 1. Debit seller for `q` units of `good`.
        let (seller_animals, seller_age) =
            self.debit_participant(seller, good, &plan.seller_debit)?;

        // 2. Debit buyer for each payment leg.
        let mut payment_animals = Vec::with_capacity(plan.payments.len());
        let mut payment_trace = Vec::with_capacity(plan.payments.len());
        for leg in &plan.payments {
            if self.is_fuel_or_clothing(leg.ware.good) {
                seller_touched_fuel_or_cloth = true;
                buyer_touched_fuel_or_cloth = true;
            }
            let payment = self.debit_participant(buyer, leg.ware.good, &leg.buyer_debit)?;
            payment_animals.push(payment);
            payment_trace.push((leg.ware, leg.units, leg.buyer_debit.animals.clone()));
        }

        // 3. Credit buyer with `q` units of `good`.
        self.credit_buyer(
            buyer,
            good,
            q,
            seller_animals,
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
                    accounts: true,
                    kept: crate::food_plan::Kept::default(),
                };
                let mut coming = Coming::new();
                for (leg, (mut animals, mut age)) in plan.payments.into_iter().zip(payment_animals)
                {
                    let mut age_units = leg.units;
                    for (to_building, part_units, route) in leg.seller_deliveries {
                        let mut part_age = crate::spoilage::Ages::default();
                        let key = u32::try_from(leg.ware.good).map_err(|_| {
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
                            leg.ware.good,
                            part_units,
                            &mut animals,
                            &mut coming,
                            part_age,
                            to_building,
                            Some(route),
                        )?;
                        self.record_resident_receipt(
                            seller_lp,
                            sp,
                            leg.ware.good,
                            part_units,
                            to_building.is_some(),
                            delivered,
                        )?;
                    }
                    if !animals.is_empty() {
                        return Err(missing_data(
                            "swap.fleece".into(),
                            "animals of a payment were not delivered",
                        ));
                    }
                }
                let place = &mut self.places[seller_lp];
                exchange.join_herds(place, sp, coming)?;
                if let Some(unpaid) = plan.seller_unpaid {
                    self.days[seller_lp].book.set_unpaid(sp, unpaid);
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
                let mut coming = BTreeMap::<(usize, usize), Arrivals>::new();
                for (leg, (animals, mut age)) in plan.payments.into_iter().zip(payment_animals) {
                    let visit = &mut self.days[seller_lp].visitors[visit_index];
                    let key = u32::try_from(leg.ware.good)
                        .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?;
                    age.transfer(
                        &mut visit.expedition.received_spoilage,
                        key,
                        leg.units,
                        leg.units,
                        visit.received[leg.ware.good],
                        1,
                    )
                    .ok_or_else(|| {
                        missing_data("swap.spoilage".into(), "invalid caravan receipt age")
                    })?;
                    if let Some(species) = self.live[leg.ware.good] {
                        let coming = coming.entry((leg.ware.good, species)).or_default();
                        coming.extend(animals);
                    } else {
                        visit.received[leg.ware.good] += leg.units;
                    }
                    visit.expedition.received[leg.ware.good] = visit.expedition.received
                        [leg.ware.good]
                        .checked_add(leg.units)
                        .ok_or_else(|| {
                            missing_data("swap.received".into(), "receipt total overflow")
                        })?;
                }
                for ((good, species), mut animals) in coming {
                    self.credit_hold((seller_lp, visit_index), good, species, animals.rest()?)?;
                }
                let visit = &mut self.days[seller_lp].visitors[visit_index];
                visit.expedition.commit_market_packing(&visit.received);
            }
        }

        self.count_deliveries(repair, &deliveries);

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

        // 7. Shrink seller's sale and any open sale of buyer for goods paid (rules 13, 19). First what has left comes off.
        self.sales[sale_idx].amount = self.sales[sale_idx].amount.saturating_sub(u128::from(q));
        if self.live[good].is_some() {
            self.sales[sale_idx].withdraw(&plan.seller_debit.animals);
        }
        for (ware, pu, animals) in &payment_trace {
            for open in &mut self.sales {
                if open.seller != buyer || open.ware() != *ware {
                    continue;
                }
                if self.live[ware.good].is_some() {
                    open.withdraw(animals);
                } else {
                    open.amount = open.amount.saturating_sub(u128::from(*pu));
                }
            }
        }
        // What both sides keep of their grain follows from what they have now (CK-895), and the limits follow from that.
        if let Some(out) = food_out {
            self.food_moved([seller, buyer], out)?;
        }
        let limit = self.sale_limit(&self.sales[sale_idx])?;
        self.sales[sale_idx].amount = self.sales[sale_idx].amount.min(limit);
        for (ware, ..) in &payment_trace {
            for index in 0..self.sales.len() {
                if self.sales[index].seller != buyer || self.sales[index].ware() != *ware {
                    continue;
                }
                let limit = self.sale_limit(&self.sales[index])?;
                self.sales[index].amount = self.sales[index].amount.min(limit);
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
            pm: ware.pm,
            quantity: q,
            price_milli: plan.agreed.price,
            value_milli: plan.agreed.value,
            payment: payment_trace
                .into_iter()
                .map(|(ware, units, _)| (ware.good, units))
                .collect(),
        });

        Ok(())
    }

    /// Credits each workshop that supplies either side of a committed trade with its share of what the deal is worth (CK-655, CK-720).
    fn credit_workshops(&mut self, plan: &TradePlan) -> Result<(), DataError> {
        let sale = &self.sales[plan.sale_idx];
        let (good, seller, seller_lp) = (sale.good, sale.seller, sale.local_place);
        let value = plan.agreed.value;
        if matches!(self.participants[seller].kind, ParticipantKind::Pop(_)) {
            for &(source, units) in plan.seller_debit.sources.iter().filter(|item| item.0 > 0) {
                let building = &mut self.places[seller_lp].buildings[source - 1];
                let share = value
                    .checked_mul(units.into())
                    .ok_or_else(|| missing_data("market.cost".into(), "trade cost overflow"))?
                    / u128::from(plan.quantity);
                crate::workshop_earnings::sold(self.rules, building, good, share)?;
            }
        }
        let payer = self.participants[plan.buyer];
        if matches!(payer.kind, ParticipantKind::Pop(_)) {
            let mut parts = Vec::new();
            for leg in &plan.payments {
                let price_milli = self.places[seller_lp].prices_milli[leg.ware.good];
                let price_milli = u64::try_from(leg.ware.worth(price_milli.into()))
                    .map_err(|_| missing_data("market.cost".into(), "price overflow"))?;
                for &(source, units) in &leg.buyer_debit.sources {
                    parts.push(crate::workshop_earnings::PaymentPart {
                        building: source.checked_sub(1),
                        good: leg.ware.good,
                        units,
                        price_milli,
                    });
                }
            }
            crate::workshop_earnings::payment(
                self.rules,
                &mut self.places[payer.local_place].buildings,
                value,
                &parts,
            )?;
        }
        Ok(())
    }

    fn is_fuel_or_clothing(&self, good: usize) -> bool {
        let item = &self.rules.goods[good];
        item.category_supplied("fuel", 1) > 0 || item.clothing_person_days > 0
    }

    /// Debits `debit` from `part` (updating physical stock/herds/cargo, `book.holding`,
    /// `parts.spare`, and `book.stock_left`), returning the animals themselves for a live good.
    fn debit_participant(
        &mut self,
        part: usize,
        good: usize,
        debit: &SourceDebit,
    ) -> Result<(Arrivals, crate::spoilage::Ages), DataError> {
        let p = self.participants[part];
        let lp = p.local_place;
        match p.kind {
            ParticipantKind::Caravan { visit_index, .. } => {
                let total_units: u64 = debit.sources.iter().map(|&(_, u)| u).sum();
                let visit = &mut self.days[lp].visitors[visit_index];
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
                let animals = if let Some(species) = self.live[good] {
                    let taken = visit
                        .cargo_herd(self.rules, species, good)
                        .take(total_units)?;
                    Arrivals::of(Stand::Apart, taken)
                } else {
                    visit.cargo[good] -= total_units;
                    Arrivals::default()
                };
                visit.expedition.sold[good] = visit.expedition.sold[good]
                    .checked_add(total_units)
                    .ok_or_else(|| missing_data("swap.sold".into(), "sales total overflow"))?;
                Ok((animals, age))
            }
            ParticipantKind::Pop(pop) => {
                if let Some(species) = self.live[good] {
                    let animals = self.debit_animals((lp, pop), good, species, &debit.animals)?;
                    return Ok((animals, crate::spoilage::Ages::default()));
                }
                let locks = self.days[lp].estate_locks.clone();
                let exchange = Exchange {
                    rules: self.rules,
                    estate_locks: Some(&locks),
                    accounts: true,
                    kept: self.kept_beside(lp, pop, good, &debit.held)?,
                };
                let mut age = crate::spoilage::Ages::default();
                let mut age_units = 0;
                let key = u32::try_from(good)
                    .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?;
                for &(src, amt) in &debit.sources {
                    let mut part_age =
                        exchange.pay_source(&mut self.places[lp], src, pop, good, amt)?;
                    part_age
                        .transfer(&mut age, key, amt, amt, age_units, 1)
                        .ok_or_else(|| {
                            missing_data("swap.spoilage".into(), "invalid combined sale age")
                        })?;
                    age_units += amt;
                    if src == 0 {
                        self.days[lp].book.holding[pop][good] -= u128::from(amt);
                    } else {
                        // What it kept there was no part of its spare goods.
                        let at = GrainPlace::Share(src - 1);
                        let held = debit.held.iter().filter(|row| row.0 == at);
                        let free = amt - held.map(|row| row.1).sum::<u64>();
                        self.days[lp].parts.spare[src - 1][pop][good] -= u128::from(free);
                    }
                    let left = &mut self.days[lp].book.stock_left[good];
                    *left = left.checked_add(amt).ok_or_else(|| {
                        missing_data("ledger.market".into(), "market sales overflow")
                    })?;
                }
                Ok((Arrivals::default(), age))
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
        mut animals: Arrivals,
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
                if let Some(species) = self.live[good] {
                    self.credit_hold((lp, visit_index), good, species, animals.rest()?)?;
                } else {
                    visit.received[good] += q;
                }
                let visit = &mut self.days[lp].visitors[visit_index];
                visit.expedition.received[good] = visit.expedition.received[good]
                    .checked_add(q)
                    .ok_or_else(|| {
                        missing_data("swap.received".into(), "receipt total overflow")
                    })?;
                visit.expedition.commit_market_packing(&visit.received);
                Ok(())
            }
            ParticipantKind::Pop(bp) => {
                let locks = self.days[lp].estate_locks.clone();
                let exchange = Exchange {
                    rules: self.rules,
                    estate_locks: Some(&locks),
                    accounts: true,
                    kept: crate::food_plan::Kept::default(),
                };
                let mut coming = Coming::new();
                let mut age_units = q;
                for (to_building, part_units, route) in deliveries {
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
                        &mut animals,
                        &mut coming,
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
                exchange.join_herds(&mut self.places[lp], bp, coming)?;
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
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg_attr(
    not(any(test, feature = "test-fixtures")),
    expect(unreachable_pub, reason = "only tests of the crates above read it")
)]
pub fn pop_fuel_target_heat(
    rules: &Rules,
    place: &PlaceState,
    pop: &crate::PopState,
) -> Result<u128, DataError> {
    let surv = fuel::fuel_year_target(rules, place, pop)?;
    let comf = fuel::comfort_target(rules, place, pop)?;
    surv.checked_add(comf)
        .ok_or_else(|| missing_data("fuel.target".into(), "fuel target overflow"))
}
