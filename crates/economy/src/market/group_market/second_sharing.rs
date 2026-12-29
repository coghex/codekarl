//! Before the first round, money set aside for goods that nobody sells goes to the household's other wishes (CK-678), and an order
//! for a class whose members may each fill it is split by what is on offer of each (CK-802). Money for a food that nobody sells pays
//! first for what the household's own work makes it from (CK-789).

use super::{DataError, Destination, GroupMarket, ParticipantKind, missing_data};
use crate::budget::{fund_again, input_parts};
use std::collections::BTreeMap;

impl GroupMarket<'_> {
    /// Shares out every household's budget again among the wishes that some other participant has goods for. The books hold the
    /// result for this noon only, and prices and the traders' looks go on reading the day's first list.
    pub(in crate::market) fn share_out_again(&mut self) -> Result<(), DataError> {
        let offers = self.offers()?;
        let goods = self.rules.goods.len();
        // How much of the good there is to sell at each place.
        let mut at_place = vec![vec![0_u128; goods]; self.places.len()];
        for (participant, offer) in self.participants.iter().zip(&offers) {
            for (sum, &units) in at_place[participant.local_place].iter_mut().zip(offer) {
                *sum = sum
                    .checked_add(units)
                    .ok_or_else(|| missing_data("market.budget".into(), "offers overflow"))?;
            }
        }
        for (day, place) in self.days.iter_mut().zip(&self.places) {
            day.book.handed_on = vec![crate::budget::HandedOn::default(); place.pops.len()];
        }
        for (participant, own) in self.participants.iter().zip(&offers) {
            let ParticipantKind::Pop(pop) = participant.kind else {
                continue;
            };
            let home = participant.local_place;
            let in_reach = |good: usize| {
                at_place
                    .iter()
                    .enumerate()
                    .filter(|&(place, _)| place == home || self.local_adj[home][place])
                    .try_fold(0_u128, |sum, (_, offers)| sum.checked_add(offers[good]))
                    .ok_or_else(|| missing_data("market.budget".into(), "offers overflow"))
            };
            let offered = (0..goods)
                .map(|good| Ok(in_reach(good)? - own[good]))
                .collect::<Result<Vec<_>, DataError>>()?;
            let on_offer: Vec<bool> = offered.iter().map(|&units| units > 0).collect();
            let any = |supplies: &dyn Fn(&crate::Good) -> bool| {
                self.rules
                    .goods
                    .iter()
                    .zip(&on_offer)
                    .any(|(good, &offered)| offered && supplies(good))
            };
            let fuel = any(&|good| good.category_supplied("fuel", 1) > 0);
            let comfort = any(&|good| crate::fuel::comfort_heat(good, 1) > 0);
            let clothing = any(&|good| good.clothing_person_days > 0);
            let book = &mut self.days[home].book;
            let budget = book.budgets[pop];
            let Some(rows) = book.funded.as_mut().and_then(|rows| rows.get_mut(pop)) else {
                continue;
            };
            let mut split = BTreeMap::new();
            for order in book.class_orders.iter().filter(|order| order.payer == pop) {
                for (good, units) in order.split(self.rules, rows, &offered)? {
                    split.insert((order.building, good), units);
                }
            }
            let mut inputs = Vec::new();
            for (at, row) in rows.iter().enumerate() {
                let Destination::BuildingInput { building, good } = row.destination else {
                    continue;
                };
                let Some(Some((_, plan))) = book.plans.get(building) else {
                    continue;
                };
                let parts = input_parts(plan, good, row, split.get(&(building, good)).copied());
                let standing = &self.places[home].buildings[building];
                if on_offer[good]
                    && !parts.is_empty()
                    && crate::supply::keeps_a_year(self.rules, standing, good)?
                {
                    inputs.push((at, parts));
                }
            }
            let handed_on =
                fund_again(
                    rows,
                    budget,
                    !split.is_empty(),
                    &inputs,
                    |destination| match destination {
                        Destination::Fuel => fuel,
                        Destination::ComfortFuel => comfort,
                        Destination::Clothing => clothing,
                        Destination::Household(good)
                        | Destination::Mend { good, .. }
                        | Destination::Herd { good, .. }
                        | Destination::BuildingInput { good, .. }
                        | Destination::Job { good, .. } => on_offer[good],
                    },
                )?;
            book.handed_on[pop] = handed_on;
        }
        Ok(())
    }

    /// How much of each good each participant has to sell, by its first list.
    fn offers(&self) -> Result<Vec<Vec<u128>>, DataError> {
        let mut wants = vec![0; self.rules.goods.len()];
        let mut found = Vec::with_capacity(self.participants.len());
        for (part, participant) in self.participants.iter().enumerate() {
            let turn_wants = match participant.kind {
                ParticipantKind::Pop(pop) => {
                    let book = &self.days[participant.local_place].book;
                    book.fill_turn_wants(pop, &mut wants);
                    Some(wants.as_slice())
                }
                ParticipantKind::Caravan { .. } => None,
            };
            found.push(
                (0..self.rules.goods.len())
                    .map(|good| self.turn_surplus(part, good, turn_wants))
                    .collect::<Result<Vec<_>, _>>()?,
            );
        }
        Ok(found)
    }
}
