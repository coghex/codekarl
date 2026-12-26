//! Before the first round, money set aside for goods that nobody sells goes to the household's other wishes (CK-678).

use super::{DataError, Destination, GroupMarket, ParticipantKind};
use crate::budget::fund_again;

impl GroupMarket<'_> {
    /// Shares out every household's budget again among the wishes that some other participant has goods for. The books hold the
    /// result for this noon only, and prices and the traders' looks go on reading the day's first list.
    pub(in crate::market) fn share_out_again(&mut self) -> Result<(), DataError> {
        let sellers = self.sellers()?;
        let goods = self.rules.goods.len();
        // How many participants at each place have the good to sell.
        let mut at_place = vec![vec![0_usize; goods]; self.places.len()];
        for (participant, sells) in self.participants.iter().zip(&sellers) {
            for (count, &sold) in at_place[participant.local_place].iter_mut().zip(sells) {
                *count += usize::from(sold);
            }
        }
        for (participant, own) in self.participants.iter().zip(&sellers) {
            let ParticipantKind::Pop(pop) = participant.kind else {
                continue;
            };
            let home = participant.local_place;
            let on_offer: Vec<bool> = (0..goods)
                .map(|good| {
                    let sellers: usize = at_place
                        .iter()
                        .enumerate()
                        .filter(|&(place, _)| place == home || self.local_adj[home][place])
                        .map(|(_, counts)| counts[good])
                        .sum();
                    sellers > usize::from(own[good])
                })
                .collect();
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
            fund_again(rows, budget, |destination| match destination {
                Destination::Fuel => fuel,
                Destination::ComfortFuel => comfort,
                Destination::Clothing => clothing,
                Destination::Household(good)
                | Destination::Herd { good, .. }
                | Destination::BuildingInput { good, .. }
                | Destination::Job { good, .. } => on_offer[good],
            })?;
        }
        Ok(())
    }

    /// Which goods each participant has to sell, by its first list.
    fn sellers(&self) -> Result<Vec<Vec<bool>>, DataError> {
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
                    .map(|good| Ok(self.turn_surplus(part, good, turn_wants)? > 0))
                    .collect::<Result<Vec<bool>, DataError>>()?,
            );
        }
        Ok(found)
    }
}
