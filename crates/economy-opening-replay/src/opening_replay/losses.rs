//! Daily holding-specific spoilage, keeping retained make within physical stock.

use super::{
    PlaceLedger, add, caps::CapTable, error, make::MonthMake, pantry::Pantries, workers_part,
};
use crate::{
    DataError, PlaceState, Rules, open_stack,
    spoilage::{
        self, Ages,
        eaten_early::{EatenEarly, NightLoss, night_loss},
    },
    storehouse_physical_stock_checked,
};

/// Returns the pass over each good of which something was eaten early.
fn spoil_holding(
    rules: &Rules,
    (stock, ages): (&mut [u64], &mut Ages),
    rates: &[u32],
    stacks: &[(u64, u32)],
    early: &EatenEarly,
    losses: &mut [u64],
) -> Result<Vec<(usize, NightLoss)>, DataError> {
    let mut nights = Vec::new();
    for (g, (units, &rate)) in stock.iter_mut().zip(rates).enumerate() {
        if crate::trade_data::expedition::species_of(rules, g).is_some() {
            continue;
        }
        let id = u32::try_from(g).map_err(|_| error("good index exceeds u32"))?;
        let pile = stacks.get(g).copied().unwrap_or_default();
        let early = early.get(id);
        let night = night_loss(*units, pile, ages.get(id), rate, early)
            .ok_or_else(|| error("invalid spoilage holding or rate"))?;
        add(&mut losses[g], night.lost)?;
        *units -= night.lost;
        ages.set(id, night.age);
        if early.units > 0 {
            nights.push((g, night));
        }
    }
    Ok(nights)
}

pub(super) fn spoil(
    rules: &Rules,
    place: &mut PlaceState,
    monthly_make: &mut MonthMake,
    ledger: &mut PlaceLedger,
    pantries: &mut Pantries,
    caps: &CapTable,
) -> Result<(), DataError> {
    let rates = rules.goods.iter().map(|g| g.spoil_ppm).collect::<Vec<_>>();
    let nothing = EatenEarly::default();
    for pop in &mut place.pops {
        spoil_holding(
            rules,
            (&mut pop.stock, &mut pop.consumption.stock_spoilage),
            &rates,
            &[],
            &nothing,
            &mut ledger.physical_loss,
        )?;
        pop.consumption.open_feed.spoil(|good| Ok(rates[good]))?;
    }
    for (b, building) in place.buildings.iter_mut().enumerate() {
        let part = monthly_make.part.foods(b).into_iter();
        let before = part
            .map(|g| (g, workers_part::stock(building, g)))
            .collect::<Vec<_>>();
        let def = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .ok_or_else(|| error("unknown building for spoilage"))?;
        let rates = rules
            .goods
            .iter()
            .map(|good| {
                let multiplier =
                    spoilage::multiplier(&def.spoil_pm, good).map_err(|e| error(&e))?;
                spoilage::effective_rate(good.spoil_ppm, multiplier, building.condition.value)
                    .ok_or_else(|| error("invalid building spoilage rate"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        pantries.spoil_building(b, &rates, &mut ledger.pantry_spoiled_milli)?;
        // What was eaten early counts for this pass alone.
        let early = std::mem::take(&mut building.recipe_state.eaten_early);
        let stacks = rules.goods.iter().enumerate().map(|(g, _)| {
            let id = u32::try_from(g).map_err(|_| error("good index exceeds u32"))?;
            open_stack(rules, building, g, early.get(id).units, &caps.at(b))
        });
        let stacks = stacks.collect::<Result<Vec<_>, _>>()?;
        let recipe = &mut building.recipe_state;
        crate::stored_feed::spoil_all(&mut recipe.open_feed, |good| Ok(rates[good]))?;
        let nights;
        let retained_stock = if let Some(accounts) = &mut building.storehouse_accounts {
            for (p, stock) in accounts.pops.iter_mut().enumerate() {
                let key = u32::try_from(p).map_err(|_| error("pop index exceeds u32"))?;
                let ages = recipe.account_spoilage.entry(key).or_default();
                let losses = &mut ledger.physical_loss;
                spoil_holding(rules, (stock, ages), &rates, &[], &nothing, losses)?;
                if ages.is_empty() {
                    recipe.account_spoilage.remove(&key);
                }
            }
            nights = spoil_holding(
                rules,
                (&mut accounts.communal, &mut recipe.communal_spoilage),
                &rates,
                &[],
                &early,
                &mut ledger.physical_loss,
            )?;
            building.stock = storehouse_physical_stock_checked(rules, accounts)?;
            &accounts.communal
        } else {
            nights = spoil_holding(
                rules,
                (&mut building.stock, &mut recipe.stock_spoilage),
                &rates,
                &stacks,
                &early,
                &mut ledger.physical_loss,
            )?;
            &building.stock
        };
        // Old stock is lost first. Only the part of loss in excess of old
        // stock can reduce the month's retained make.
        for (g, (made, &remaining)) in monthly_make.kept[b]
            .iter_mut()
            .zip(retained_stock)
            .enumerate()
        {
            *made = (*made).min(remaining);
            monthly_make.firewood.clip(b, g, remaining - *made);
        }
        // What the workers have in the store spoils as the rest of it does, and as if what was eaten early had lain there still.
        for (g, held) in before {
            let night = nights.iter().find(|(good, _)| *good == g);
            let (whole, lost) = night.map_or((held, held - retained_stock[g]), |(_, night)| {
                (night.whole, night.reckoned)
            });
            monthly_make.part.spoil(b, g, whole, lost)?;
            monthly_make.part.clip(b, g, retained_stock[g])?;
        }
    }
    Ok(())
}
