//! A home that holds more fuel than its place's bar sells what is above the bar to homes that hold less than the bar (CK-762).

use super::{
    Basket, Bid, BuyerReceiptPlan, DataError, Destination, GroupMarket, ParticipantKind, PlaceDay,
    Sale, SourceDebit, Want, Ware, willing_price,
};
use crate::{FarmlandQuality, fuel::floor::floors, market::NoonDay};

impl GroupMarket<'_> {
    /// The place itself and those directly beside it.
    fn in_reach_of(&self, place: usize) -> impl Iterator<Item = &PlaceDay> {
        std::iter::once(place)
            .chain(self.beside[place].iter().copied())
            .map(|other| &self.days[other])
    }

    /// Fixes every place's bar for the noon: the share of a year that the homes of the place and of the places beside it hold
    /// together, but no more than the near need (`fuel_near_pm`). With it every home's floor, the fuel it needs until its own camp or
    /// bog gives again; nobody has a floor where no day is given.
    pub(in crate::market) fn set_fuel_bars(
        &mut self,
        noon: Option<&NoonDay<'_>>,
        beside: Vec<Vec<usize>>,
    ) -> Result<(), DataError> {
        self.beside = beside;
        let near = u128::from(self.rules.fuel_near_pm);
        let mut bars = Vec::with_capacity(self.days.len());
        for place in 0..self.days.len() {
            let mut sums = (0_u128, 0_u128);
            for day in self.in_reach_of(place) {
                day.book.add_need_heat(&mut sums)?;
            }
            let line = sums.0.saturating_mul(1000).checked_div(sums.1);
            bars.push(line.unwrap_or(0).min(near));
        }
        for ((day, place), bar) in self.days.iter_mut().zip(&self.places).zip(bars) {
            let floors = match noon {
                Some(noon) if bar > 0 => {
                    let scale = FarmlandQuality::uniform(self.rules.fertility_reference_pm);
                    let quality = noon.quality_by_place.get(&place.id).unwrap_or(&scale);
                    floors(self.rules, place, quality, noon.date)?
                }
                _ => vec![0; place.pops.len()],
            };
            let locks = Some(&day.estate_locks);
            day.book
                .set_fuel_bar(self.rules, place, (bar, floors), locks)?;
        }
        Ok(())
    }

    /// Units of a good that a seller holds below its year and above its place's bar. They are never part of its surplus.
    fn under_year(&self, seller: usize, good: usize) -> u128 {
        let part = self.participants[seller];
        match part.kind {
            ParticipantKind::Pop(pop) => self.days[part.local_place].book.under_year(pop, good),
            ParticipantKind::Caravan { .. } => 0,
        }
    }

    /// The same, as far as some home in reach is under the bar.
    pub(super) fn under_year_offer(&self, seller: usize, good: usize) -> u128 {
        let units = self.under_year(seller, good);
        if units == 0 {
            return 0;
        }
        let place = self.participants[seller].local_place;
        let bar = self.days[place].book.fuel_bar_pm();
        let wanted = self.in_reach_of(place).any(|day| day.book.any_under(bar));
        if wanted { units } else { 0 }
    }

    /// All that a seller's sale of a good can still give: its surplus and its units under the year.
    pub(super) fn sale_limit(&self, sale: &Sale) -> Result<u128, DataError> {
        let under = self.under_year(sale.seller, sale.good);
        Ok(self.sale_surplus(sale)?.saturating_add(under))
    }

    /// Whether a seller has nothing left of a good that any buyer could take, only units under its year.
    pub(super) fn only_under_year(&self, seller: usize, good: usize) -> Result<bool, DataError> {
        Ok(self.under_year(seller, good) > 0 && self.participant_surplus(seller, good)? == 0)
    }

    /// The most a buyer may take from a sale for its own fire, units under the seller's year among them: a home under the bar of the
    /// sale's place, up to that bar. None for any other buyer.
    pub(super) fn most_for_need(&self, sale_idx: usize, buyer: usize, surplus: u128) -> u128 {
        let sale = &self.sales[sale_idx];
        let under = self.under_year(sale.seller, sale.good);
        let part = self.participants[buyer];
        let ParticipantKind::Pop(pop) = part.kind else {
            return 0;
        };
        if under == 0 {
            return 0;
        }
        let bar = self.days[sale.local_place].book.fuel_bar_pm();
        self.days[part.local_place]
            .book
            .need_units(pop, sale.good, bar)
            .min(surplus.saturating_add(under))
    }

    /// Whether a bid may take more than the seller's surplus.
    pub(super) fn sells_for_need(&self, sale_idx: usize, bid: &Bid) -> Result<bool, DataError> {
        let sale = &self.sales[sale_idx];
        if bid.repair.is_some() || bid.surplus_only || self.under_year(sale.seller, sale.good) == 0
        {
            return Ok(false);
        }
        let surplus = self.participant_surplus(sale.seller, sale.good)?;
        Ok(self.most_for_need(sale_idx, bid.buyer, surplus) > surplus)
    }

    /// Notes at every place what the budgets leave of the wishes that a seller of fuel from under its year reads whole.
    pub(in crate::market) fn note_unpaid(&mut self) {
        for day in &mut self.days {
            day.book.note_unpaid();
        }
    }

    /// What a seller counts one unit of a good as worth by its whole wishes.
    pub(super) fn whole_wish_price(&self, seller: usize, wishes: &[Want], ware: Ware) -> u128 {
        let good = ware.good;
        let place = self.participants[seller].local_place;
        let want = self.days[place].book.whole_want(wishes, good);
        willing_price(
            ware.worth(self.day_price(seller, good)),
            self.participant_target(seller, good),
            want,
        )
    }

    /// Whether the place's pool has room for one unit of a fuel from under the seller's year with one of a good that it wishes for.
    pub(super) fn whole_wish_fits_pool(&self, lp: usize, seller: usize, good: usize) -> bool {
        let ParticipantKind::Pop(pop) = self.participants[seller].kind else {
            return false;
        };
        if self.under_year_offer(seller, good) == 0 {
            return false;
        }
        let book = &self.days[lp].book;
        let wishes = book.whole_wishes(pop);
        let pool = self.days[lp].pool;
        let sold = &self.rules.goods[good];
        self.rules.goods.iter().enumerate().any(|(paid, item)| {
            paid != good
                && u128::from(sold.volume_ml) + u128::from(item.volume_ml) <= pool.volume_ml
                && u128::from(sold.weight_g) + u128::from(item.weight_g) <= pool.weight_g
                && book.whole_want(&wishes, paid) > 0
        })
    }

    /// How many of `units` sold come from under the seller's year, after its surplus.
    pub(super) fn units_under_year(
        &self,
        seller: usize,
        good: usize,
        units: u64,
    ) -> Result<u64, DataError> {
        if self.under_year(seller, good) == 0 {
            return Ok(0);
        }
        let surplus = self.participant_surplus(seller, good)?;
        Ok(u64::try_from(u128::from(units).saturating_sub(surplus)).unwrap_or(u64::MAX))
    }

    /// Plans how a seller gives `units` of the good on sale: its surplus as for a payment, the rest from its own store.
    pub(super) fn plan_sale_debit(
        &self,
        sale: &Sale,
        units: u64,
    ) -> Result<Option<SourceDebit>, DataError> {
        let (seller, good) = (sale.seller, sale.good);
        if let Some(species) = self.live[good] {
            return self.plan_animal_sale(sale, species, units);
        }
        let under = self.units_under_year(seller, good, units)?;
        if u128::from(under) > self.under_year(seller, good) {
            return Ok(None);
        }
        let mut debit = self.plan_source_debit(seller, good.into(), units - under)?;
        if under > 0
            && let Some(debit) = &mut debit
        {
            debit.from_own_store += under;
            match debit.sources.first_mut() {
                Some((0, own)) => *own += under,
                _ => debit.sources.insert(0, (0, under)),
            }
        }
        Ok(debit)
    }

    /// Whether a home can receive all `units` of a fuel in its own store for its order of fuel for need alone, after its payment has
    /// left. What is paid for with a building's animals goes into that building, so it is not for the home's fire.
    pub(super) fn plan_need_receipt(
        &self,
        lp: usize,
        pop: usize,
        good: usize,
        units: u64,
        basket: &Basket,
        debits: &[SourceDebit],
    ) -> Result<Option<BuyerReceiptPlan>, DataError> {
        let need = |row: &&mut Want| row.destination == Destination::Fuel;
        self.plan_own_receipt(lp, pop, (good, units), basket, debits, need)
    }

    /// Whether a home can receive all `units` of a good in its own store for some of its wishes alone, after its payment has left.
    pub(super) fn plan_own_receipt(
        &self,
        lp: usize,
        pop: usize,
        (good, units): (usize, u64),
        basket: &Basket,
        debits: &[SourceDebit],
        need: impl Fn(&&mut Want) -> bool,
    ) -> Result<Option<BuyerReceiptPlan>, DataError> {
        if self.paid_from_herds(good, basket, debits) {
            return Ok(None);
        }
        let funded = self.days[lp].book.funded.as_ref();
        let Some(mut rows) = funded.and_then(|rows| rows.get(pop)).cloned() else {
            return Ok(None);
        };
        let order: Vec<_> = rows.iter_mut().filter(&need).map(|row| *row).collect();
        let data = &self.rules.goods[good];
        let mut route = crate::budget::route(
            &order,
            good,
            self.good_supplies[good],
            data.base_price,
            u128::from(units),
            self.home_room_after(lp, pop, good, basket, debits)?,
            false,
            0,
            |_| 0,
        )?;
        if route.units != u128::from(units) {
            return Ok(None);
        }
        for (row, left) in rows.iter_mut().filter(&need).zip(&route.rows) {
            *row = *left;
        }
        route.rows.clone_from(&rows);
        Ok(Some((rows, vec![(None, units, route)])))
    }
}
