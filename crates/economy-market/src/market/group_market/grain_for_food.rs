//! A home gives grain of its last resort for ready food, in one exchange and for nothing else (CK-895).
//!
//! Nobody is offered that grain. Only when the home buys food that it needs, and its free goods do not pay for it, may so many whole units of
//! the grain as the rest of the price needs go with them. The food goes into its own store, or the whole deal is not made.

use super::{
    Basket, Bid, BuyerReceiptPlan, DataError, GrainPlace, GroupMarket, ParticipantKind, Sale,
    SellerValuation, SourceDebit, TradePlan, Want, Ware, missing_data,
};
use crate::budget::{food_need, needs_food};
use crate::food_plan::Kept;

impl GroupMarket<'_> {
    /// What a participant may give for food of what it keeps, by where it lies and by good. None where no grain must be milled.
    fn held(&self, part: usize) -> &[(GrainPlace, usize, u64)] {
        let participant = self.participants[part];
        let ParticipantKind::Pop(pop) = participant.kind else {
            return &[];
        };
        let home = self.days[participant.local_place].parts.food.home(pop);
        home.map_or(&[], |home| home.grain.for_food())
    }

    pub(super) fn has_held(&self, part: usize) -> bool {
        self.held(part).iter().any(|row| row.2 > 0)
    }

    /// What all of that is worth to the budget, which prices it as it prices the home's free goods.
    pub(super) fn held_money(&self, lp: usize, pop: usize) -> Result<u128, DataError> {
        let mut money = 0_u128;
        for &(_, good, units) in self.days[lp].parts.food.home(pop)?.grain.for_food() {
            let price = u128::from(self.rules.goods[good].base_price);
            let value = u128::from(units).checked_mul(price * 1000);
            let sum = value.and_then(|value| money.checked_add(value));
            money = sum.ok_or_else(|| missing_data("market.budget".into(), "value overflow"))?;
        }
        Ok(money)
    }

    /// The units of a food that a home has money for because it needs them to eat.
    pub(super) fn food_wanted(&self, buyer: usize, good: usize) -> u128 {
        let participant = self.participants[buyer];
        let ParticipantKind::Pop(pop) = participant.kind else {
            return 0;
        };
        let rows = self.days[participant.local_place].book.funded.as_ref();
        let rows = rows.and_then(|rows| rows.get(pop));
        rows.map_or(0, |rows| food_need(self.rules, rows, good))
    }

    /// Whether such grain may go for what a bid asks for.
    pub(super) fn gives_held(&self, sale_idx: usize, bid: &Bid) -> bool {
        let good = self.sales[sale_idx].good;
        bid.repair.is_none() && self.has_held(bid.buyer) && self.food_wanted(bid.buyer, good) > 0
    }

    /// The seller's valuation of the buyer's free goods, and then of the grain that it may give for the food on sale.
    pub(super) fn value_with_held(
        &self,
        sale: &Sale,
        buyer: usize,
        free: &[(u128, Ware, u128)],
    ) -> Result<SellerValuation, DataError> {
        let mut units = std::collections::BTreeMap::<usize, u128>::new();
        for &(_, good, held) in self.held(buyer) {
            *units.entry(good).or_default() += u128::from(held);
        }
        let units = units.into_iter().filter(|row| row.1 > 0);
        let value = |good, units: u128| units.saturating_mul(self.day_price(buyer, good));
        let mut held: Vec<_> = units
            .map(|(good, units)| (value(good, units), Ware::from(good), units))
            .collect();
        held.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.good.cmp(&b.1.good)));
        let all: Vec<_> = free.iter().chain(&held).copied().collect();
        let mut valuation = self.value_sorted_surpluses(sale.seller, sale.good, &all, false)?;
        // Of a good that it has both of, the free units come first. The seller takes no kept ones where it does not take all of those.
        for at in 0..valuation.goods.len() {
            let ware = valuation.goods[at].ware;
            let second = valuation.goods[..at].iter().any(|item| item.ware == ware);
            let kept = second || !free.iter().any(|row| row.1 == ware);
            valuation.goods[at].held = kept;
            valuation.held |= kept;
        }
        Ok(valuation)
    }

    /// Plans how a buyer gives each part of its payment: what it has free, and only then what it may let go.
    pub(super) fn plan_payment_debits(
        &self,
        buyer: usize,
        basket: &Basket,
    ) -> Result<Option<Vec<SourceDebit>>, DataError> {
        let with_held = self.has_held(buyer);
        let mut debits: Vec<SourceDebit> = Vec::with_capacity(basket.len());
        for (at, &(ware, units)) in basket.iter().enumerate() {
            let good = ware.good;
            let kept = self.held(buyer).iter().filter(|row| row.1 == good);
            let mut kept: Vec<_> = kept.map(|row| (row.0, row.2)).collect();
            let mut free = units;
            if with_held && !kept.is_empty() {
                let spent = basket[..at].iter().filter(|row| row.0 == ware);
                let spent = spent.map(|row| u128::from(row.1)).sum();
                let left = self.participant_surplus(buyer, good)?.saturating_sub(spent);
                free = units.min(u64::try_from(left).unwrap_or(u64::MAX));
            }
            let Some(mut debit) = self.plan_source_debit(buyer, ware, free)? else {
                return Ok(None);
            };
            let mut open = units - free;
            for (_, most) in &mut kept {
                *most = open.min(*most);
                open -= *most;
            }
            if open > 0 {
                return Ok(None);
            }
            kept.retain(|row| row.1 > 0);
            for &(from, units) in &kept {
                let source = match from {
                    GrainPlace::Share(building) => building + 1,
                    GrainPlace::Store | GrainPlace::Account(_) => 0,
                };
                match debit.sources.iter_mut().find(|row| row.0 == source) {
                    Some((_, sum)) => *sum += units,
                    None => debit.sources.push((source, units)),
                }
                if from == GrainPlace::Store {
                    debit.from_own_store += units;
                }
            }
            debit.sources.sort_unstable();
            debit.held = kept;
            debits.push(debit);
        }
        Ok(Some(debits))
    }

    /// Whether a home can receive all `units` of a food in its own store for its need alone, after its payment has left.
    pub(super) fn plan_food_receipt(
        &self,
        lp: usize,
        pop: usize,
        good: usize,
        units: u64,
        basket: &Basket,
        debits: &[SourceDebit],
    ) -> Result<Option<BuyerReceiptPlan>, DataError> {
        let need = |row: &&mut Want| needs_food(self.rules, row) == Some(good);
        self.plan_own_receipt(lp, pop, (good, units), basket, debits, need)
    }

    /// What a home keeps without the units that it lets go with a payment, each from where it lies.
    pub(super) fn kept_beside(
        &self,
        lp: usize,
        pop: usize,
        good: usize,
        held: &[(GrainPlace, u64)],
    ) -> Result<Kept, DataError> {
        let mut kept = self.days[lp].parts.food.home(pop)?.grain.clone();
        for &(at, units) in held {
            kept.release(at, good, units).ok_or_else(|| {
                missing_data("market.food".into(), "grain that the home may not give")
            })?;
        }
        Ok(kept)
    }

    /// The food that a trade takes out of buildings, by seller and buyer: the building, the household, the good and the units.
    pub(super) fn food_out(&self, plan: &TradePlan) -> [Vec<(usize, usize, usize, u64)>; 2] {
        let sale = &self.sales[plan.sale_idx];
        let foods = self.rules.market_foods();
        let of = |part: usize, debits: &[(usize, &SourceDebit)]| {
            let ParticipantKind::Pop(pop) = self.participants[part].kind else {
                return Vec::new();
            };
            let debits = debits.iter().filter(|row| foods.contains(&row.0));
            let rows = debits.flat_map(|&(good, debit)| {
                let buildings = debit.sources.iter().filter(|row| row.0 > 0);
                buildings.map(move |&(source, units)| (source - 1, pop, good, units))
            });
            rows.collect()
        };
        let paid: Vec<_> = plan
            .payments
            .iter()
            .map(|leg| (leg.ware.good, &leg.buyer_debit))
            .collect();
        [
            of(sale.seller, &[(sale.good, &plan.seller_debit)]),
            of(plan.buyer, &paid),
        ]
    }

    /// Reckons again what both sides of a deal keep of their grain, once they have their goods, and with them the other owners of their
    /// stocks. Nothing is offered anew, but what was on offer and is kept now is so no longer.
    pub(super) fn food_moved(
        &mut self,
        sides: [usize; 2],
        out: [Vec<(usize, usize, usize, u64)>; 2],
    ) -> Result<(), DataError> {
        let mut by_place = std::collections::BTreeMap::<usize, (Vec<usize>, Vec<_>)>::new();
        for (side, out) in sides.into_iter().zip(out) {
            let participant = self.participants[side];
            if let ParticipantKind::Pop(pop) = participant.kind {
                let here = by_place.entry(participant.local_place).or_default();
                here.0.push(pop);
                here.1.extend(out);
            }
        }
        for (lp, (homes, out)) in by_place {
            self.keep_again(lp, &homes, &out)?;
        }
        Ok(())
    }

    fn keep_again(
        &mut self,
        lp: usize,
        homes: &[usize],
        out: &[(usize, usize, usize, u64)],
    ) -> Result<(), DataError> {
        let fail = || missing_data("market.food".into(), "grain hold beyond its stock");
        let day = &mut self.days[lp];
        let (rules, place, locks) = (self.rules, &self.places[lp], &day.estate_locks);
        let again = day.parts.food_moved(rules, place, locks, homes, out)?;
        for &(pop, good, was, is) in &again.changes {
            let moved = |units: u128| units.checked_sub(was.into())?.checked_add(is.into());
            let target = &mut day.book.target[pop][good];
            *target = moved(*target).ok_or_else(fail)?;
            if let Some(floors) = &mut day.book.sale_floor
                && floors[pop][good] != u128::MAX
            {
                floors[pop][good] = moved(floors[pop][good]).ok_or_else(fail)?;
            }
        }
        // The market looks for a home's goods only where it had some to spare so far.
        let goods = 0..rules.goods.len();
        let grains: Vec<_> = goods
            .filter(|&good| rules.goods[good].is_unmilled())
            .collect();
        let spare = day.parts.spare.iter().enumerate();
        let sells: Vec<_> = spare
            .flat_map(|(building, rows)| {
                let homes = again.homes.iter().copied();
                let sells = |&pop: &usize| grains.iter().any(|&good| rows[pop][good] > 0);
                homes
                    .filter(sells)
                    .map(move |pop| (pop, building))
                    .collect::<Vec<_>>()
            })
            .collect();
        for (pop, building) in sells {
            self.record_pop_building(lp, pop, building);
        }
        for sale in 0..self.sales.len() {
            let Sale { seller, good, .. } = self.sales[sale];
            let part = self.participants[seller];
            let here = part.local_place == lp && grains.contains(&good);
            if here && matches!(part.kind, ParticipantKind::Pop(pop) if again.homes.contains(&pop))
            {
                let limit = self.sale_limit(&self.sales[sale])?;
                self.sales[sale].amount = self.sales[sale].amount.min(limit);
            }
        }
        Ok(())
    }
}
