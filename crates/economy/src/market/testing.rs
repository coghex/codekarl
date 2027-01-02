//! The noon market as the tests of the crates above this one reach it (CK-925). It is in no production build.
//!
//! The market's own types stay private: each wrapper here holds one of them and passes single calls on. The builders at the end are shared
//! with the market's own tests.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use std::collections::BTreeMap;

use super::{
    Bid, DataError, Destination, EconomyState, GroupInput, GroupMarket, GroupOutcome, MarketFill,
    MarketStockFlow, NoonDay, ParticipantKind, PlaceDay, PlaceEstateLocks, PlacePool, PlaceState,
    Rules, Sale, Visit, Want, can_stay,
    fair_payment::Terms,
    finish_place_visitors,
    group_market::{SellerValuation, TradePlan},
    run_group_market, stage_visits,
};
use crate::{
    budget::{HandedOn, fund},
    fixtures::{
        PEASANT,
        dairy::{Dairy, SALT},
        good,
    },
    trade_data::expedition::Expedition,
};

/// A trip that waits at a place for its noon market.
#[derive(Clone)]
pub struct NoonVisit(Visit);

impl NoonVisit {
    /// A trip from `home`, the place of this index, with all its cargo to trade.
    ///
    /// # Errors
    /// Returns an error for a trader that is not of the place.
    pub fn new(
        rules: &Rules,
        home_place: &PlaceState,
        home: usize,
        trip: Expedition,
    ) -> Result<Self, DataError> {
        Visit::new(rules, home_place, home, trip).map(Self)
    }

    /// The trip itself.
    #[must_use]
    pub const fn trip(&self) -> &Expedition {
        &self.0.expedition
    }

    /// The trip itself, to change.
    pub const fn trip_mut(&mut self) -> &mut Expedition {
        &mut self.0.expedition
    }

    /// The trip itself, after the market.
    #[must_use]
    pub fn into_trip(self) -> Expedition {
        self.0.expedition
    }

    /// What it still has to trade.
    #[must_use]
    pub fn cargo(&self) -> &[u64] {
        &self.0.cargo
    }

    /// What it still has to trade, to change.
    pub const fn cargo_mut(&mut self) -> &mut Vec<u64> {
        &mut self.0.cargo
    }

    /// What it has traded for so far.
    #[must_use]
    pub fn received(&self) -> &[u64] {
        &self.0.received
    }

    /// Its cargo, what it has received and the trip, to change together.
    pub const fn parts_mut(&mut self) -> (&mut Vec<u64>, &mut Vec<u64>, &mut Expedition) {
        (
            &mut self.0.cargo,
            &mut self.0.received,
            &mut self.0.expedition,
        )
    }

    /// Whether the remaining pool barred a trade that was feasible.
    #[must_use]
    pub const fn pool_barred(&self) -> bool {
        self.0.pool_barred
    }

    /// Sets whether the remaining pool barred a trade.
    pub const fn set_pool_barred(&mut self, barred: bool) {
        self.0.pool_barred = barred;
    }

    /// Whether the trip can wait for another noon and still come home with food.
    ///
    /// # Errors
    /// Returns an error for a trip that does not fit the rules.
    pub fn can_stay(&self, rules: &Rules, prices: &[u64], now: u64) -> Result<bool, DataError> {
        can_stay(rules, prices, &self.0, now)
    }

    /// Whether this noon filled a trade for it.
    #[must_use]
    pub const fn traded_today(&self) -> bool {
        self.0.traded_today
    }
}

/// Takes the trips that arrived before `now` from their homes, by the place that they visit.
///
/// # Errors
/// Returns an error for a trip that does not fit the places or the rules.
pub fn noon_visits(
    rules: &Rules,
    state: &mut EconomyState,
    now: u64,
) -> Result<Vec<Vec<NoonVisit>>, DataError> {
    let visits = stage_visits(rules, state, now)?;
    let wrap = |list: Vec<Visit>| list.into_iter().map(NoonVisit).collect();
    Ok(visits.into_iter().map(wrap).collect())
}

fn inner(visits: Vec<NoonVisit>) -> Vec<Visit> {
    visits.into_iter().map(|visit| visit.0).collect()
}

/// What came into a place's stores and left them at the market.
pub struct NoonFlow(MarketStockFlow);

impl NoonFlow {
    /// Nothing yet, of so many goods.
    #[must_use]
    pub fn new(goods: usize) -> Self {
        Self(MarketStockFlow::new(goods))
    }

    /// The units of each good that came in.
    #[must_use]
    pub fn entered(&self) -> &[u64] {
        &self.0.entered
    }
}

/// One place's noon.
pub struct NoonPlace(PlaceDay);

impl NoonPlace {
    /// The noon of a place at these opening prices, with its visitors.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn new(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        visitors: Vec<NoonVisit>,
    ) -> Result<Self, DataError> {
        PlaceDay::new_with(rules, place, opening, inner(visitors)).map(Self)
    }

    /// The noon of a place where estates hold what these locks say, without visitors.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn new_with_locks(
        rules: &Rules,
        place: &PlaceState,
        opening: &[u64],
        locks: PlaceEstateLocks,
    ) -> Result<Self, DataError> {
        PlaceDay::new_with_locks(rules, place, opening, Vec::new(), None, locks, None).map(Self)
    }

    /// The units of a good that a pop orders with its money.
    #[must_use]
    pub fn want(&self, pop: usize, good: usize) -> u128 {
        self.0.book.position(pop, good).want
    }

    /// The units of a good that a pop lacks, whatever its money.
    #[must_use]
    pub fn raw_want(&self, pop: usize, good: usize) -> u128 {
        self.0.book.raw_position(pop, good).want
    }

    /// Loads what its visitors did not sell, gives away what does not fit, and sends home those that are done.
    ///
    /// # Errors
    /// Returns an error for cargo that does not fit the rules.
    pub fn finish_visitors(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        flow: &mut NoonFlow,
        now: u64,
    ) -> Result<Vec<NoonVisit>, DataError> {
        let left = finish_place_visitors(rules, place, &mut self.0, &mut flow.0, now)?;
        Ok(left.into_iter().map(NoonVisit).collect())
    }
}

/// What a seller makes of a buyer's goods.
pub struct NoonValuation(SellerValuation);

/// A deal that can be settled.
pub struct NoonPlan(TradePlan);

/// The market of a group of places. What is read or set by day is that of its first place.
pub struct NoonGroup<'a>(GroupMarket<'a>);

impl<'a> NoonGroup<'a> {
    /// The market of these places, of which `joined` tells which may trade with each other.
    #[must_use]
    pub fn new(
        rules: &'a Rules,
        first_place: usize,
        global_places: &'a [usize],
        places: Vec<PlaceState>,
        days: Vec<NoonPlace>,
        joined: Vec<Vec<bool>>,
    ) -> Self {
        let days = days.into_iter().map(|day| day.0).collect();
        Self(GroupMarket::new(
            rules,
            first_place,
            global_places,
            places,
            days,
            joined,
        ))
    }

    /// The market of one place where nobody wants anything yet.
    #[must_use]
    pub fn quiet(rules: &'a Rules, place: &PlaceState, visits: Vec<NoonVisit>) -> Self {
        Self(quiet(rules, place, inner(visits)))
    }

    /// The market of up to three places, with visitors at the first.
    #[must_use]
    pub fn joined(
        rules: &'a Rules,
        places: Vec<PlaceState>,
        visits: Vec<NoonVisit>,
        joins: Vec<Vec<bool>>,
    ) -> Self {
        Self(joined(rules, places, inner(visits), joins))
    }

    /// The noon of a dairy and the places in a row beside it.
    #[must_use]
    pub fn of_dairy(dairy: &'a Dairy, food: &str, units: u128, places: &[PlaceState]) -> Self {
        Self(dairy.noon(food, units, places))
    }

    /// Has a sale that closes leave no record of the bids that the pool barred, to compare with a market that does.
    pub const fn suppress_barred_record(&mut self, suppress: bool) {
        self.0.suppress_barred_record = suppress;
    }

    /// Who takes this turn.
    #[must_use]
    pub fn kind(&self, participant: usize) -> ParticipantKind {
        self.0.participants[participant].kind
    }

    /// The turn of this participant.
    #[must_use]
    pub fn turn_of(&self, kind: ParticipantKind) -> Option<usize> {
        let mut parts = self.0.participants.iter();
        parts.position(|part| part.kind == kind)
    }

    /// The turn of the first caravan.
    #[must_use]
    pub fn caravan(&self) -> Option<usize> {
        let mut parts = self.0.participants.iter();
        parts.position(|part| part.is_caravan())
    }

    /// Gives a pop these funded wishes and no others.
    ///
    /// # Panics
    /// Panics in a noon without funded wishes.
    pub fn set_funded(&mut self, pop: usize, rows: Vec<Want>) {
        self.0.days[0].book.funded.as_mut().unwrap()[pop] = rows;
    }

    /// Sets what a pop aims for of a good.
    pub fn set_target(&mut self, pop: usize, good: usize, units: u128) {
        self.0.days[0].book.target[pop][good] = units;
    }

    /// Gives a pop one more funded wish for a good of its own, and its aim for it.
    pub fn wants(&mut self, pop: usize, good: usize, units: u128, target: u128) {
        wants(&mut self.0, pop, good, units, target);
    }

    /// Gives the peasants these wishes and this budget. Returns what the first list and the second give.
    pub fn share(&mut self, budget: u128, wishes: &[Wish]) -> (Given, Given) {
        share(&mut self.0, budget, wishes)
    }

    /// Shares out again the money for what nobody sells.
    ///
    /// # Errors
    /// Returns an error when an amount overflows.
    pub fn share_out_again(&mut self) -> Result<(), DataError> {
        self.0.share_out_again()
    }

    /// Runs all its rounds.
    ///
    /// # Errors
    /// Returns an error for stock or orders that do not fit the rules.
    pub fn run(&mut self) -> Result<(), DataError> {
        self.0.run()
    }

    /// Leaves the dairy's payer this much for a food nobody sells, and for the later steps.
    pub fn leave(&mut self, dairy: &Dairy, food: &str, redirect: u128, later: u128) {
        leave(dairy, &mut self.0, food, redirect, later);
    }

    /// The dairy's lot of salt in this noon.
    #[must_use]
    pub fn of_salt(&self, dairy: &Dairy) -> u64 {
        of_salt(dairy, &self.0)
    }

    /// What a participant has to sell of a good.
    ///
    /// # Errors
    /// Returns an error when an amount overflows.
    pub fn participant_surplus(&self, participant: usize, good: usize) -> Result<u128, DataError> {
        self.0.participant_surplus(participant, good)
    }

    /// What a participant asks for a good of which it has so much to sell.
    #[must_use]
    pub fn participant_asking_price(&self, participant: usize, good: usize, surplus: u128) -> u128 {
        self.0.participant_asking_price(participant, good, surplus)
    }

    /// Puts a good on sale at the first place, as the next sale, with these bids: the buyer, its quote and the units it wants.
    pub fn put_on_sale(
        &mut self,
        seller: usize,
        good: usize,
        (ask, amount): (u128, u128),
        bids: &[(usize, u128, u128)],
    ) {
        let bids = bids.iter();
        self.0.sales.push(Sale {
            id: self.0.sales.len(),
            seller,
            local_place: 0,
            good,
            pm: 1000,
            animals: Vec::new(),
            ask,
            amount,
            bids: bids
                .map(|&(buyer, quote, want)| Bid::new(buyer, quote, want))
                .collect(),
        });
    }

    /// Puts four units of a pop on sale at 50, as the only sale, with bids for four.
    pub fn offer(&mut self, seller: usize, good: usize, bids: &[(usize, u128)]) {
        let bids = bids.iter();
        let bids = bids.map(|&(buyer, quote)| Bid::new(buyer, quote, 4));
        offer(&mut self.0, seller, good, bids.collect());
    }

    /// The units that are left of a sale.
    #[must_use]
    pub fn sale_amount(&self, sale: usize) -> u128 {
        self.0.sales[sale].amount
    }

    /// The bids for a sale: the buyer, its quote and the units it wants.
    #[must_use]
    pub fn sale_bids(&self, sale: usize) -> Vec<(usize, u128, u128)> {
        let bids = self.0.sales[sale].bids.iter();
        bids.map(|bid| (bid.buyer, bid.quote, bid.want)).collect()
    }

    /// Lets a buyer bid.
    ///
    /// # Errors
    /// Returns an error when an amount overflows.
    pub fn place_bid_turn(
        &mut self,
        round: usize,
        buyer: usize,
        wants: Option<&[u128]>,
    ) -> Result<(), DataError> {
        self.0.place_bid_turn(round, buyer, wants)
    }

    /// Settles the sales. Returns how many deals were made.
    ///
    /// # Errors
    /// Returns an error when an amount overflows.
    pub fn settle_round(&mut self, round: usize) -> Result<usize, DataError> {
        self.0.settle_round(round)
    }

    /// Marks the caravans of a sale that closes, if the remaining pool barred a deal of theirs.
    ///
    /// # Errors
    /// Returns an error when an amount overflows.
    pub fn record_barred_closure(&mut self, sale: usize) -> Result<(), DataError> {
        self.0.record_barred_closure(sale)
    }

    /// What a seller makes of a buyer's goods when it pays for this one.
    ///
    /// # Errors
    /// Returns an error when an amount overflows.
    pub fn seller_valuation(
        &self,
        buyer: usize,
        seller: usize,
        good: usize,
    ) -> Result<NoonValuation, DataError> {
        self.0
            .seller_valuation(buyer, seller, good)
            .map(NoonValuation)
    }

    /// The largest deal that a sale allows a buyer at this price, with this bid as the most that it pays.
    ///
    /// # Errors
    /// Returns an error when an amount overflows.
    pub fn find_best_quantity(
        &self,
        (sale, buyer): (usize, usize),
        (price, bid): (u128, u128),
        want_cap: Option<u128>,
        check_pool: bool,
        valuation: &NoonValuation,
    ) -> Result<Option<NoonPlan>, DataError> {
        let terms = Terms { price, bid };
        let plan =
            self.0
                .find_best_quantity(sale, buyer, terms, want_cap, check_pool, &valuation.0)?;
        Ok(plan.map(NoonPlan))
    }

    /// Settles a deal.
    ///
    /// # Errors
    /// Returns an error for stock that does not fit the deal.
    pub fn commit_trade(&mut self, round: usize, plan: NoonPlan) -> Result<(), DataError> {
        self.0.commit_trade(round, plan.0)
    }

    /// The deals so far.
    #[must_use]
    pub fn trace(&self) -> &[MarketFill] {
        &self.0.trace
    }

    /// The amount, price, value and payment of each deal so far.
    #[must_use]
    pub fn deals(&self) -> Vec<Deal> {
        deals(&self.0)
    }

    /// The places as they stand.
    #[must_use]
    pub fn places(&self) -> &[PlaceState] {
        &self.0.places
    }

    /// What is left of the first place's pool.
    #[must_use]
    pub fn pool(&self) -> PlacePool {
        self.0.days[0].pool
    }

    /// Sets what is left of the first place's pool.
    pub fn set_pool(&mut self, pool: PlacePool) {
        self.0.days[0].pool = pool;
    }

    /// A visitor of the first place as it stands.
    #[must_use]
    pub fn visit(&self, visitor: usize) -> NoonVisit {
        NoonVisit(self.0.days[0].visitors[visitor].clone())
    }

    /// Sets whether the pool barred a trade of a visitor of the first place.
    pub fn set_visit_barred(&mut self, visitor: usize, barred: bool) {
        self.0.days[0].visitors[visitor].pool_barred = barred;
    }

    /// All that a sweep could change: the places, the pool, the sales, the deals, and the first visitor's cargo and receipts.
    #[must_use]
    pub fn sweep_snapshot(&self) -> String {
        let group = &self.0;
        format!(
            "{:?}",
            (
                &group.places,
                group.days[0].pool,
                &group.sales,
                &group.trace,
                &group.days[0].visitors[0].cargo,
                &group.days[0].visitors[0].received,
            )
        )
    }
}

/// What a group's noon comes to.
pub struct NoonOutcome(GroupOutcome);

impl NoonOutcome {
    /// Runs the market of a group of places, or an opening's, with visitors at the first place. The homes count on nothing and keep
    /// nothing for the days ahead.
    #[must_use]
    pub fn of(
        rules: &Rules,
        places: Vec<PlaceState>,
        joined: Vec<Vec<bool>>,
        visitors: Vec<NoonVisit>,
        opening: bool,
    ) -> Self {
        Self(market(
            rules,
            places,
            joined,
            inner(visitors),
            opening,
            None,
        ))
    }

    /// The places after it.
    #[must_use]
    pub fn places(&self) -> &[PlaceState] {
        &self.0.places
    }

    /// Its deals.
    #[must_use]
    pub fn trace(&self) -> &[MarketFill] {
        &self.0.trace
    }

    /// A visitor of the first place after it.
    ///
    /// # Panics
    /// Panics where the first place had no noon.
    #[must_use]
    pub fn visit(&self, visitor: usize) -> NoonVisit {
        NoonVisit(self.0.days[0].as_ref().unwrap().visitors[visitor].clone())
    }
}

/// Units by good.
pub type Paid = Vec<(usize, u64)>;

/// A step of the day's list, units, their worth, and what is wished for.
pub type Wish = (usize, u128, u128, Destination);

/// What each wish is given: units and worth.
pub type Given = Vec<(u128, u128)>;

pub(super) fn joined(
    rules: &Rules,
    places: Vec<PlaceState>,
    visits: Vec<Visit>,
    joined: Vec<Vec<bool>>,
) -> GroupMarket<'_> {
    let mut visits = Some(visits);
    let days = places
        .iter()
        .map(|place| {
            let visits = visits.take().unwrap_or_default();
            PlaceDay::new_with(rules, place, &place.prices_milli, visits).unwrap()
        })
        .collect();
    GroupMarket::new(rules, 0, &[0, 1, 2], places, days, joined)
}

/// Gives the peasants of the group's first place these wishes and this budget. Returns what the first list and the second give.
pub(super) fn share(group: &mut GroupMarket<'_>, budget: u128, wishes: &[Wish]) -> (Given, Given) {
    let given = |rows: &[Want]| {
        rows.iter()
            .map(|row| (row.funded, row.funded_value))
            .collect::<Given>()
    };
    let mut rows: Vec<Want> = wishes
        .iter()
        .map(|&(tier, units, value, destination)| Want {
            tier,
            units,
            value,
            funded: 0,
            funded_value: 0,
            destination,
        })
        .collect();
    fund(&mut rows, budget).unwrap();
    let first = given(&rows);
    let book = &mut group.days[0].book;
    book.funded.as_mut().unwrap()[PEASANT] = rows;
    book.budgets[PEASANT] = budget;
    group.share_out_again().unwrap();
    let second = given(&group.days[0].book.funded.as_ref().unwrap()[PEASANT]);
    (first, second)
}

pub(super) fn quiet<'a>(
    rules: &'a Rules,
    place: &PlaceState,
    visits: Vec<Visit>,
) -> GroupMarket<'a> {
    let day = PlaceDay::new_with(rules, place, &place.prices_milli, visits).unwrap();
    let places = vec![place.clone()];
    let mut group = GroupMarket::new(rules, 1, &[1], places, vec![day], vec![vec![false]]);
    let book = &mut group.days[0].book;
    book.funded.iter_mut().flatten().for_each(Vec::clear);
    book.hungry.fill(false);
    group
}

pub(super) fn wants(
    group: &mut GroupMarket<'_>,
    pop: usize,
    good: usize,
    units: u128,
    target: u128,
) {
    let book = &mut group.days[0].book;
    book.funded.as_mut().unwrap()[pop].push(Want {
        tier: 0,
        units,
        value: 1_000_000,
        funded: units,
        funded_value: 1_000_000,
        destination: Destination::Household(good),
    });
    book.target[pop][good] = target;
}

pub(super) fn offer(group: &mut GroupMarket<'_>, seller: usize, good: usize, bids: Vec<Bid>) {
    group.sales = vec![Sale {
        id: 0,
        seller: resident(group, seller),
        local_place: 0,
        good,
        pm: 1000,
        animals: Vec::new(),
        ask: 50,
        amount: 4,
        bids,
    }];
}

pub(super) fn resident(group: &GroupMarket<'_>, pop: usize) -> usize {
    let kind = ParticipantKind::Pop(pop);
    let mut parts = group.participants.iter();
    parts.position(|part| part.kind == kind).unwrap()
}

/// A deal's amount, price, value and payment.
pub type Deal = (u64, u128, u128, Paid);

pub(super) fn deals(group: &GroupMarket<'_>) -> Vec<Deal> {
    let fills = group.trace.iter();
    fills
        .map(|fill| {
            (
                fill.quantity,
                fill.price_milli,
                fill.value_milli,
                fill.payment.clone(),
            )
        })
        .collect()
}

/// The market of a group of places, or an opening's, with visitors at the first place. Where no day is given a home counts on nothing
/// and keeps nothing for the days ahead.
pub(super) fn market(
    rules: &Rules,
    places: Vec<PlaceState>,
    local_adj: Vec<Vec<bool>>,
    visitors: Vec<Visit>,
    opening: bool,
    noon: Option<&NoonDay<'_>>,
) -> GroupOutcome {
    let count = places.len();
    let mut visits = vec![Vec::new(); count];
    visits[0] = visitors;
    let beside = local_adj
        .iter()
        .map(|row| (0..count).filter(|&other| row[other]).collect())
        .collect();
    let input = GroupInput {
        place_indices: (0..count).collect(),
        opening_prices: places
            .iter()
            .map(|place| place.prices_milli.clone())
            .collect(),
        locks: vec![PlaceEstateLocks::default(); count],
        presence: Vec::new(),
        places,
        visits,
        local_adj,
        beside,
    };
    run_group_market(rules, &BTreeMap::new(), input, noon, opening).unwrap()
}

impl Dairy {
    /// The noon of these places in a row, each joined to the next. The peasants of the first have all their money set aside for a
    /// `food`, and their list has `units` of salt for the farm in its step.
    pub(super) fn noon(&self, food: &str, units: u128, places: &[PlaceState]) -> GroupMarket<'_> {
        let day = |place: &PlaceState| {
            PlaceDay::new_with(&self.rules, place, &place.prices_milli, Vec::new()).unwrap()
        };
        let days = places.iter().map(day).collect();
        let near = |a: usize, b: usize| a.abs_diff(b) == 1;
        let row = |a| (0..places.len()).map(|b| near(a, b)).collect();
        let joined = (0..places.len()).map(row).collect();
        let mut group = GroupMarket::new(&self.rules, 0, &[0, 1, 2], places.to_vec(), days, joined);
        let salt = good(&self.rules, SALT);
        let value = units * u128::from(self.rules.goods[salt].base_price) * 1000;
        let input = Destination::BuildingInput {
            building: self.farm,
            good: salt,
        };
        let wish = Destination::Household(good(&self.rules, food));
        let mut rows = [(0, wish), (2, input)].map(|(tier, destination)| Want {
            tier,
            units,
            value,
            funded: 0,
            funded_value: 0,
            destination,
        });
        fund(&mut rows, value).unwrap();
        let book = &mut group.days[0].book;
        book.funded.as_mut().unwrap()[PEASANT] = rows.to_vec();
        book.budgets[PEASANT] = value;
        group.share_out_again().unwrap();
        group
    }
}

/// Leaves the farm's payer this much for a food nobody sells, and for the later steps.
pub(super) fn leave(
    dairy: &Dairy,
    group: &mut GroupMarket<'_>,
    food: &str,
    redirect: u128,
    later: u128,
) {
    let food = good(&dairy.rules, food);
    group.days[0].book.handed_on[PEASANT] = HandedOn {
        redirect: BTreeMap::from([(food, redirect)]),
        later,
    };
}

pub(super) fn of_salt(dairy: &Dairy, group: &GroupMarket<'_>) -> u64 {
    let lots = group.lots_for(0, dairy.farm).unwrap();
    let salt = good(&dairy.rules, SALT);
    lots.get(&salt).copied().unwrap_or(0)
}
