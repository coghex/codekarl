//! Before the first round, money set aside for goods that nobody sells goes to the household's other wishes (CK-678), and an order
//! for a class whose members may each fill it is split by what is on offer of each (CK-802).

use super::{DataError, Destination, GroupMarket, ParticipantKind, missing_data};
use crate::budget::fund_again;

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
            let mut changed = false;
            for order in book.class_orders.iter().filter(|order| order.payer == pop) {
                changed |= order.split(self.rules, rows, &offered)?;
            }
            fund_again(rows, budget, changed, |destination| match destination {
                Destination::Fuel => fuel,
                Destination::ComfortFuel => comfort,
                Destination::Clothing => clothing,
                Destination::Household(good)
                | Destination::Mend { good, .. }
                | Destination::Herd { good, .. }
                | Destination::BuildingInput { good, .. }
                | Destination::Job { good, .. } => on_offer[good],
            })?;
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
