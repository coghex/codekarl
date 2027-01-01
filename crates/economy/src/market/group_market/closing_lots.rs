//! What the looks of the day may count on buying: what the noon leaves for sale in reach, as far as the building's payer had money
//! for it (CK-790). Nothing is bought or promised.

use super::{DataError, GroupMarket, missing_data};
use crate::supply::{Input, keeps_a_year};
use std::collections::{BTreeMap, BTreeSet};

impl GroupMarket<'_> {
    /// Leaves its lots at every building that looks on `date`, none where the market has no day. The noon's exchange and its repair step must be over.
    pub(in crate::market) fn leave_lots_for_looks(
        &mut self,
        date: Option<crate::Date>,
    ) -> Result<(), DataError> {
        let Some(date) = date else { return Ok(()) };
        for place in 0..self.places.len() {
            for building in 0..self.places[place].buildings.len() {
                if crate::switching::looks_today(self.rules, &self.places[place], building, date)? {
                    let lots = self.lots_for(place, building)?;
                    self.places[place].buildings[building]
                        .recipe_state
                        .look_lots = lots;
                }
            }
        }
        Ok(())
    }

    /// Of every good that keeps for a year in the building and that its kind of work takes, the smaller of what is still for sale
    /// and what the payer could pay.
    pub(in crate::market) fn lots_for(
        &self,
        place: usize,
        building: usize,
    ) -> Result<BTreeMap<usize, u64>, DataError> {
        let mut lots = BTreeMap::new();
        let standing = &self.places[place].buildings[building];
        for (good, money) in self.payers_money(place, building)? {
            let price = u128::from(self.rules.goods[good].base_price) * 1000;
            let affordable = money.checked_div(price).unwrap_or(0);
            if affordable == 0 || !keeps_a_year(self.rules, standing, good)? {
                continue;
            }
            let units = self.for_sale(place, building, good)?.min(affordable);
            if units > 0 {
                lots.insert(good, u64::try_from(units).unwrap_or(u64::MAX));
            }
        }
        Ok(lots)
    }

    /// What the building's payer could have spent at noon on each good that a recipe of the building's kind takes: what was left
    /// for the later steps, and what was left of the money for every food nobody sells that such a recipe makes with the good.
    fn payers_money(
        &self,
        place: usize,
        building: usize,
    ) -> Result<BTreeMap<usize, u128>, DataError> {
        let book = &self.days[place].book;
        let mut money = BTreeMap::new();
        let Some(Some((payer, _))) = book.plans.get(building) else {
            return Ok(money);
        };
        let Some(left) = book.handed_on.get(*payer) else {
            return Ok(money);
        };
        let kind = &self.places[place].buildings[building].kind;
        let definition = self
            .rules
            .building_def(kind)
            .ok_or_else(|| missing_data("market.lots".into(), "unknown building"))?;
        let mut foods = BTreeMap::<usize, BTreeSet<usize>>::new();
        // What is worked to order buys no lots of its own (CK-877).
        let methods = definition.methods.iter();
        for method in methods.filter(|method| method.made_to_order.is_none()) {
            for recipe in &method.recipes {
                if !matches!(
                    recipe.input,
                    crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_)
                ) {
                    continue;
                }
                let makes = crate::recipe_batch::makes(self.rules, recipe)?;
                for item in crate::recipe_batch::requirements(self.rules, method, recipe)? {
                    for (good, data) in self.rules.goods.iter().enumerate() {
                        let serves = match &item.input {
                            Input::Good(input) => *input == good,
                            Input::Class { id, .. } | Input::BuildingClass(id) => {
                                data.category_supplied(id, 1) > 0
                            }
                        };
                        if serves {
                            foods.entry(good).or_default().extend(&makes);
                        }
                    }
                }
            }
        }
        for (good, foods) in foods {
            let redirect = foods.iter().filter_map(|food| left.redirect.get(food));
            money.insert(good, redirect.sum::<u128>().saturating_add(left.later));
        }
        Ok(money)
    }

    /// What the households and traders of the building's place and of those joined to it could still sell of a good beyond their own
    /// wants, without what lies in the building itself.
    fn for_sale(&self, place: usize, building: usize, good: usize) -> Result<u128, DataError> {
        let mut units = 0_u128;
        for (part, participant) in self.participants.iter().enumerate() {
            let there = participant.local_place;
            if there != place && !self.local_adj[place][there] {
                continue;
            }
            let outside = (there == place).then_some(building);
            let spare = self.spare_outside(part, good, outside)?;
            let own = if participant.is_caravan() {
                0
            } else {
                self.participant_want(part, good)
            };
            units = units.saturating_add(spare.saturating_sub(own));
        }
        Ok(units)
    }
}
