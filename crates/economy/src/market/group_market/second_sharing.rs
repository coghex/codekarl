//! Before the first round, money set aside for goods that nobody sells goes to the household's other wishes (CK-678), a home
//! short of a nutrient replaces missing first foods with the next offered ones (CK-834), and an order for a class whose members may
//! each fill it is split by what is on offer of each (CK-802). Money for a food that nobody sells pays first for what the
//! household's own work makes it from (CK-789).

use super::{DataError, Destination, GroupMarket, ParticipantKind, missing_data};
use crate::budget::{fund, fund_again, input_parts, rebuild_mend_rows};
use std::collections::BTreeMap;

impl GroupMarket<'_> {
    /// Shares out every household's budget again among the wishes that some other participant has goods for. The books hold the
    /// result for this noon only, and prices and the traders' looks go on reading the day's first list.
    pub(in crate::market) fn share_out_again(&mut self) -> Result<(), DataError> {
        let offers = self.offers()?;
        let goods = self.rules.goods.len();
        let at_place = self.offers_at_place(&offers)?;
        for (day, place) in self.days.iter_mut().zip(&self.places) {
            day.book.handed_on = vec![crate::budget::HandedOn::default(); place.pops.len()];
        }
        let mut foods = None;
        let mut views: Vec<Option<crate::PlaceState>> = vec![None; self.places.len()];
        for (part_idx, own) in offers.iter().enumerate() {
            let participant = self.participants[part_idx];
            let ParticipantKind::Pop(pop) = participant.kind else {
                continue;
            };
            let home = participant.local_place;
            if self.days[home]
                .book
                .funded
                .as_ref()
                .and_then(|rows| rows.get(pop))
                .is_none()
            {
                continue;
            }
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
            let mend_changed =
                self.revise_pop_mends(home, pop, &offered, &mut foods, &mut views)?;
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
            let handed_on = fund_again(
                rows,
                budget,
                mend_changed || !split.is_empty(),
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

    // How much of each good there is to sell at each place.
    fn offers_at_place(&self, offers: &[Vec<u128>]) -> Result<Vec<Vec<u128>>, DataError> {
        let mut at_place = vec![vec![0_u128; self.rules.goods.len()]; self.places.len()];
        for (participant, offer) in self.participants.iter().zip(offers) {
            for (sum, &units) in at_place[participant.local_place].iter_mut().zip(offer) {
                *sum = sum
                    .checked_add(units)
                    .ok_or_else(|| missing_data("market.budget".into(), "offers overflow"))?;
            }
        }
        Ok(at_place)
    }

    fn revise_pop_mends(
        &mut self,
        home: usize,
        pop: usize,
        offered: &[u128],
        foods: &mut Option<crate::food_energy::plate::Foods>,
        views: &mut [Option<crate::PlaceState>],
    ) -> Result<bool, DataError> {
        let (first_mends, plan_data, ctx) = {
            let day = &self.days[home];
            let first_home = day.parts.food.home(pop)?;
            if first_home.mends.is_empty()
                || first_home
                    .mends
                    .iter()
                    .all(|mend| offered[mend.good] >= mend.units)
            {
                return Ok(false);
            }
            let Some(plan_data) = first_home.mend_plan.as_ref() else {
                return Ok(false);
            };
            let Some(ctx) = day.book.mend_contexts.get(pop).and_then(Option::as_ref) else {
                return Ok(false);
            };
            (
                first_home.mends.clone(),
                plan_data.as_ref().clone(),
                ctx.clone(),
            )
        };
        let supply = if self.days[home].estate_locks.is_empty() {
            &self.places[home]
        } else {
            if views[home].is_none() {
                let view = self.days[home]
                    .estate_locks
                    .supply_view(&self.places[home], self.rules)
                    .ok_or_else(|| missing_data("swap.estate".into(), "invalid estate locks"))?;
                views[home] = Some(view);
            }
            views[home].as_ref().expect("inserted above")
        };
        let foods_ref = match foods {
            Some(foods) => foods,
            None => foods.insert(
                crate::food_energy::plate::Foods::new(&self.rules.goods)
                    .ok_or_else(|| missing_data("market.food".into(), "invalid food rules"))?,
            ),
        };
        let Some(revised_home) = crate::food_targets::revised_home_food(
            self.rules,
            supply,
            pop,
            foods_ref,
            self.days[home].parts.food.lots(),
            &plan_data,
            &first_mends,
            offered,
        )?
        else {
            return Ok(false);
        };
        let day = &mut self.days[home];
        let extra_mends: Vec<usize> = {
            let first_goods = &day.parts.food.home(pop)?.mends;
            revised_home
                .mends
                .iter()
                .map(|mend| mend.good)
                .filter(|&g| !first_goods.iter().any(|first| first.good == g))
                .collect()
        };
        if let Some(slot) = day.parts.revised_mends.get_mut(pop) {
            *slot = extra_mends;
        }
        let new_targets = apply_revised_home_protection(
            self.rules,
            day,
            self.places[home].buildings.len(),
            pop,
            &ctx,
            &first_mends,
            &revised_home,
        )?;
        let book = &mut day.book;
        let live = book.live.clone();
        let budget = book.budgets[pop];
        let rows = book
            .funded
            .as_mut()
            .and_then(|rows| rows.get_mut(pop))
            .ok_or_else(|| missing_data("market.budget".into(), "missing funded rows"))?;
        rebuild_mend_rows(
            self.rules,
            supply,
            pop,
            &live,
            &revised_home,
            &new_targets,
            &ctx.group_members,
            rows,
        )?;
        fund(rows, budget)?;
        Ok(true)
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

/// Applies the greater protection across pass-1 and pass-2 food holdings (barns, personal stock,
/// first-food sale bans) and subtracts newly withheld spare once from `day.book.budgets[pop]`.
fn apply_revised_home_protection(
    rules: &crate::Rules,
    day: &mut super::PlaceDay,
    buildings: usize,
    pop: usize,
    ctx: &crate::budget::MendPopContext,
    first_mends: &[crate::food_energy::mends::Mend],
    revised_home: &crate::food_lots::HomeFood,
) -> Result<Vec<u128>, DataError> {
    let revised_barn = day.parts.food.spare_with(rules, pop, revised_home)?;
    let mut withheld_value = 0_u128;
    let overflow = || missing_data("market.budget".into(), "value overflow");
    let mut add_withheld = |units: u128, base_price: u64| -> Result<(), DataError> {
        let value = units
            .checked_mul(u128::from(base_price))
            .and_then(|v| v.checked_mul(1000))
            .ok_or_else(overflow)?;
        withheld_value = withheld_value.checked_add(value).ok_or_else(overflow)?;
        Ok(())
    };
    for (g, item) in rules.goods.iter().enumerate() {
        if item.kcal == 0 || day.book.live[g] || item.category_supplied("fuel", 1) > 0 {
            continue;
        }
        for (b, revised_building) in revised_barn.iter().enumerate().take(buildings) {
            let lot = day.parts.food.lots().of(b, pop, g);
            let hold_1 = lot.saturating_sub(day.parts.food.spare(b, pop, g));
            let hold_2 = lot.saturating_sub(revised_building[g]);
            let extra_hold = u128::from(hold_2.saturating_sub(hold_1));
            if extra_hold == 0 {
                continue;
            }
            let old_spare = day.parts.spare[b][pop][g];
            let new_spare = old_spare.saturating_sub(extra_hold);
            day.parts.spare[b][pop][g] = new_spare;
            add_withheld(old_spare - new_spare, item.base_price)?;
        }
    }
    let book = &mut day.book;
    let floors = book.sale_floor.get_or_insert_with(|| book.target.clone());
    let mut new_targets = book.target[pop].clone();
    for (g, item) in rules.goods.iter().enumerate() {
        if book.live[g]
            || item.category_supplied("fuel", 1) > 0
            || item.clothing_person_days > 0
            || ctx.group_members[g]
        {
            continue;
        }
        let old_target = book.target[pop][g];
        let new_target = revised_home.targets[g].max(ctx.comfort_targets[g]);
        let held = book.holding[pop][g];
        let old_spare = held.saturating_sub(old_target);
        let new_floor = old_target.max(new_target);
        let new_spare = held.saturating_sub(new_floor);
        add_withheld(old_spare.saturating_sub(new_spare), item.base_price)?;
        book.target[pop][g] = new_target;
        new_targets[g] = new_target;
        floors[pop][g] = new_floor;
    }
    for mend in first_mends.iter().chain(&revised_home.mends) {
        floors[pop][mend.good] = u128::MAX;
    }
    book.budgets[pop] = book.budgets[pop].saturating_sub(withheld_value);
    Ok(new_targets)
}
