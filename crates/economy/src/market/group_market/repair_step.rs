//! The last step of a noon: households pay for repairs from their stores (CK-659), then for the tools of buildings that have none left
//! (CK-833), and then for the light of their churches from what they have over (CK-801).

use super::{
    Agreed, Basket, Bid, DataError, Destination, GroupMarket, ParticipantKind, Route,
    SellerValuation, SourceDebit, Terms, TradePlan, willing_price,
};
use crate::market::repair_orders::{
    Purse, RepairOrder, light_orders, repair_orders_with_plans, tool_orders_with_plans,
};
use std::cmp::Reverse;

/// The turns of the step, in their order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Turn {
    Repairs,
    Tools,
    Light,
}

/// One building's order in the step. What it lacks goes down with every delivery.
pub(super) struct StepOrder {
    buyer: usize,
    pub(super) order: RepairOrder,
    /// Light for services, which is paid from the buyer's ordinary surplus alone.
    light: bool,
}

/// Units of a good that a trade brought into a building of a place.
pub(super) struct Delivery {
    pub(super) local_place: usize,
    pub(super) building: usize,
    pub(super) good: usize,
    pub(super) units: u64,
}

impl GroupMarket<'_> {
    /// Sells what the ordinary market left to households that can pay for repairs, until a round makes no trade, and then in the same way to
    /// those that pay for tools, and to those that pay for the light of a church.
    pub(in crate::market) fn run_repair_step(&mut self) -> Result<(), DataError> {
        self.repairs.clear();
        for turn in [Turn::Repairs, Turn::Tools, Turn::Light] {
            let first = self.repairs.len();
            let orders = self.step_orders(turn)?;
            self.repairs.extend(orders);
            self.fill_orders_from(first)?;
        }
        Ok(())
    }

    /// Fills the step's orders from the one at `first` on.
    fn fill_orders_from(&mut self, first: usize) -> Result<(), DataError> {
        let mut buyers = self.repairs[first..]
            .iter()
            .map(|item| item.buyer)
            .collect::<Vec<_>>();
        buyers.sort_unstable();
        buyers.dedup();
        let mut round = self.trace.last().map_or(0, |fill| fill.round);
        loop {
            round += 1;
            for &buyer in &buyers {
                self.place_repair_bid(buyer, first)?;
            }
            if self.settle_round(round)? == 0 {
                return Ok(());
            }
        }
    }

    /// The orders of a `turn`, of goods still on sale where the payer may buy. No new sale opens in the step, so no other
    /// order can be filled.
    fn step_orders(&self, turn: Turn) -> Result<Vec<StepOrder>, DataError> {
        let mut found = Vec::new();
        for (lp, place) in self.places.iter().enumerate() {
            let mut on_sale = vec![false; self.rules.goods.len()];
            let mut open = Vec::new();
            for sale in self.sales.iter().filter(|sale| sale.amount > 0) {
                if (sale.local_place == lp || self.local_adj[lp][sale.local_place])
                    && !self.only_under_year(sale.seller, sale.good)?
                {
                    on_sale[sale.good] = true;
                    open.push(sale);
                }
            }
            if !on_sale.contains(&true) {
                continue;
            }
            let day = &self.days[lp];
            let (locks, parts) = (&day.estate_locks, &day.parts);
            let wanted = |good: usize| on_sale[good];
            let buyer_of = |payer: usize| {
                let buyer = self.participants.iter().position(|part| {
                    part.local_place == lp
                        && matches!(part.kind, ParticipantKind::Pop(pop) if pop == payer)
                });
                buyer.expect("every household takes part in the market")
            };
            let global_lp = self.global_places[lp];
            let untouched = !self.dug_places[lp]
                && place.prices_milli == day.book.opening_prices()
                && !self
                    .trace
                    .iter()
                    .any(|fill| fill.buyer_place == global_lp || fill.seller_place == global_lp);
            let prebuilt = untouched.then_some(day.book.plans.as_slice());
            let orders = match turn {
                Turn::Repairs => {
                    repair_orders_with_plans(self.rules, place, locks, parts, prebuilt, wanted)?
                }
                Turn::Tools => {
                    tool_orders_with_plans(self.rules, place, locks, parts, prebuilt, wanted)?
                }
                Turn::Light => {
                    let may_buy = |payer: usize, good: usize| {
                        let buyer = buyer_of(payer);
                        let mut sales = open.iter().filter(|sale| sale.good == good);
                        sales.any(|sale| self.may_bid(buyer, sale))
                    };
                    light_orders(self.rules, place, locks, parts, wanted, may_buy)?
                }
            };
            for order in orders {
                found.push(StepOrder {
                    buyer: buyer_of(order.payer),
                    order,
                    light: turn == Turn::Light,
                });
            }
        }
        Ok(found)
    }

    /// Bids for the buyer's order, from the one at `first` on, with the largest missing value that some open sale can fill.
    fn place_repair_bid(&mut self, buyer: usize, first: usize) -> Result<(), DataError> {
        // The orders of one place are in building and good order, so a stable sort settles the ties.
        let mut mine = (first..self.repairs.len())
            .filter(|&index| {
                self.repairs[index].buyer == buyer && self.repairs[index].order.units > 0
            })
            .collect::<Vec<_>>();
        mine.sort_by_key(|&index| {
            let order = &self.repairs[index].order;
            Reverse(u128::from(order.units).saturating_mul(self.day_price(buyer, order.good)))
        });
        for index in mine {
            let order = self.repairs[index].order;
            let mut bid = Bid {
                repair: Some(index),
                ..Bid::new(buyer, 0, order.units.into())
            };
            let willing = self.bid_willing_price(&bid, order.good);
            if let Some((sale, quote)) = self.best_sale(&bid, order.good, willing)? {
                bid.quote = quote;
                self.sales[sale].bids.push(bid);
                return Ok(());
            }
        }
        Ok(())
    }

    pub(super) fn repair_willing_price(&self, index: usize) -> u128 {
        let StepOrder { buyer, order, .. } = &self.repairs[index];
        willing_price(
            self.day_price(*buyer, order.good),
            self.participant_target(*buyer, order.good),
            order.units.into(),
        )
    }

    /// What the seller makes of the goods the payer may give now, or of nothing if the payer is short of food, fuel or clothing.
    pub(super) fn repair_valuation(
        &self,
        index: usize,
        seller: usize,
    ) -> Result<SellerValuation, DataError> {
        let StepOrder {
            buyer,
            order,
            light,
        } = &self.repairs[index];
        if *light {
            return self.seller_valuation(*buyer, seller, order.good);
        }
        let lp = self.participants[*buyer].local_place;
        let day = &self.days[lp];
        let purse = Purse::new(
            self.rules,
            &self.places[lp],
            &day.estate_locks,
            &day.parts,
            order.payer,
            order.floors,
        )?;
        let mut offered = Vec::new();
        if let Some(purse) = &purse {
            let goods = purse.all.iter().zip(&purse.own).enumerate();
            for (good, (&units, &own)) in goods {
                if good != order.good && units > 0 {
                    offered.extend(self.household_wares((lp, order.payer), good, units, own)?);
                }
            }
        }
        let mut valuation = self.value_surpluses(*buyer, seller, order.good, offered)?;
        valuation.purse = purse;
        Ok(valuation)
    }

    /// The most the bid's building takes on these `terms`, paid from the payer's list, or for light from its ordinary surplus.
    pub(super) fn repair_quantity(
        &self,
        sale_idx: usize,
        index: usize,
        terms: Terms,
        check_pool: bool,
        valuation: &SellerValuation,
    ) -> Result<Option<TradePlan>, DataError> {
        let purse = valuation.purse.as_ref();
        if purse.is_none() && !self.repairs[index].light {
            return Ok(None);
        }
        let sale = &self.sales[sale_idx];
        let spare = self.sale_surplus(sale)?;
        let most = u128::from(self.repairs[index].order.units)
            .min(sale.amount)
            .min(spare);
        self.search_quantity(
            sale_idx,
            terms,
            (0, most),
            check_pool,
            valuation,
            |q, basket, agreed| {
                self.plan_repair_trade(sale_idx, index, agreed, q, check_pool, basket, purse)
            },
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "A trade names its sale, order, price, amount, capacity check, payment and the payer's list."
    )]
    fn plan_repair_trade(
        &self,
        sale_idx: usize,
        index: usize,
        agreed: Agreed,
        q: u64,
        check_pool: bool,
        basket: &Basket,
        purse: Option<&Purse>,
    ) -> Result<Option<TradePlan>, DataError> {
        let StepOrder { buyer, order, .. } = &self.repairs[index];
        let lp = self.participants[*buyer].local_place;
        let Some(size) = self.pool_share(sale_idx, q, basket, check_pool) else {
            return Ok(None);
        };
        // What it gives at once is looked at together, with the food that it has now.
        let place = &self.places[lp];
        let lots = Some(self.days[lp].parts.food.left());
        let floors = &order.floors;
        let goods: Vec<_> = basket
            .iter()
            .map(|&(ware, units)| (ware.good, units))
            .collect();
        if purse.is_some() && !floors.allow(self.rules, place, order.payer, &goods, lots)? {
            return Ok(None);
        }
        let mut debits = Vec::with_capacity(basket.len());
        for &(ware, units) in basket {
            let debit = match purse {
                Some(purse) => {
                    let own = purse.own[ware.good];
                    self.plan_household_debit(lp, order.payer, ware, units, own)?
                }
                None => self.plan_source_debit(*buyer, ware, units)?,
            };
            let Some(debit) = debit else {
                return Ok(None);
            };
            debits.push(debit);
        }
        if self.input_room(lp, order.building, order.good, basket, &debits)? < u128::from(q) {
            return Ok(None);
        }
        let rows = self.days[lp]
            .book
            .funded
            .as_ref()
            .and_then(|rows| rows.get(order.payer))
            .cloned()
            .unwrap_or_default();
        let destination = Destination::BuildingInput {
            building: order.building,
            good: order.good,
        };
        let route = Route {
            rows: rows.clone(),
            deliveries: vec![(destination, q.into())],
            units: q.into(),
        };
        let receipt = (Some(rows), vec![(None, q, route)]);
        let repair = Some(index);
        self.complete_plan(
            sale_idx, *buyer, agreed, q, size, basket, debits, receipt, repair,
        )
    }

    /// Takes the payment for an order in the step out of the seller's place and brings the `q` units bought into the order's
    /// building, so that both sides of the trade count on the same free room.
    pub(super) fn settle_repair_first(
        &self,
        index: usize,
        q: u64,
        basket: &[(super::Ware, u64)],
        debits: &[SourceDebit],
        used_ml: &mut [u128],
        stocks: &mut [Vec<u64>],
    ) {
        let order = &self.repairs[index].order;
        let volume = |good: usize, units: u64| {
            let item = &self.rules.goods[good];
            let each = if item.stacked_outside {
                0
            } else {
                item.volume_ml
            };
            u128::from(units).saturating_mul(each.into())
        };
        for (&(ware, _), debit) in basket.iter().zip(debits) {
            let good = ware.good;
            // Animals are not in a building's stock.
            if self.live[good].is_some() {
                continue;
            }
            for &(source, units) in &debit.sources {
                if let Some(building) = source.checked_sub(1) {
                    used_ml[building] = used_ml[building].saturating_sub(volume(good, units));
                    stocks[building][good] = stocks[building][good].saturating_sub(units);
                }
            }
        }
        let (building, good) = (order.building, order.good);
        used_ml[building] = used_ml[building].saturating_add(volume(good, q));
        stocks[building][good] = stocks[building][good].saturating_add(q);
    }

    /// What a trade is about to bring into buildings as inputs: the goods bought, and the goods paid to a resident seller.
    pub(super) fn building_deliveries(&self, plan: &TradePlan) -> Vec<Delivery> {
        let sale = &self.sales[plan.sale_idx];
        let bought = (self.participants[plan.buyer].local_place, sale.good);
        let paid = plan
            .payments
            .iter()
            .map(|leg| (sale.local_place, leg.ware.good));
        let routes = std::iter::once(&plan.buyer_deliveries)
            .chain(plan.payments.iter().map(|leg| &leg.seller_deliveries));
        let mut found = Vec::new();
        for ((local_place, good), legs) in std::iter::once(bought).chain(paid).zip(routes) {
            for (destination, units) in legs.iter().flat_map(|(_, _, route)| &route.deliveries) {
                if let Destination::BuildingInput { building, .. } = *destination {
                    found.push(Delivery {
                        local_place,
                        building,
                        good,
                        units: u64::try_from(*units).unwrap_or(u64::MAX),
                    });
                }
            }
        }
        found
    }

    /// Counts goods that reached a building towards its order in the step, and an order's goods towards the ordinary orders for
    /// the same building and good, so that no unit is asked for twice.
    pub(super) fn count_deliveries(&mut self, repair: Option<usize>, deliveries: &[Delivery]) {
        for delivery in deliveries {
            for item in &mut self.repairs {
                let order = &mut item.order;
                if self.participants[item.buyer].local_place == delivery.local_place
                    && (order.building, order.good) == (delivery.building, delivery.good)
                {
                    order.units = order.units.saturating_sub(delivery.units);
                }
            }
        }
        let Some(index) = repair else {
            return;
        };
        let StepOrder { buyer, order, .. } = &self.repairs[index];
        let lp = self.participants[*buyer].local_place;
        let bought = deliveries.iter().filter(|delivery| {
            (delivery.local_place, delivery.building, delivery.good)
                == (lp, order.building, order.good)
        });
        let mut left = bought
            .map(|delivery| u128::from(delivery.units))
            .sum::<u128>();
        let wanted = Destination::BuildingInput {
            building: order.building,
            good: order.good,
        };
        let rows = self.days[lp].book.funded.iter_mut().flatten().flatten();
        for row in rows.filter(|row| row.destination == wanted) {
            let filled = row.funded.min(left);
            row.funded -= filled;
            left -= filled;
        }
    }
}
