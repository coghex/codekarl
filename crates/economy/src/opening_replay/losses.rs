//! Daily holding-specific spoilage, keeping retained make within physical stock.

use super::{
    PlaceLedger, add, caps::CapTable, error, make::MonthMake, pantry::Pantries, workers_part,
};
use crate::{
    DataError, PlaceState, Rules, open_stack,
    spoilage::{self, Ages},
    storehouse_physical_stock_checked,
};

fn spoil_holding(
    rules: &Rules,
    stock: &mut [u64],
    ages: &mut Ages,
    rates: &[u32],
    stacks: &[(u64, u32)],
    losses: &mut [u64],
) -> Result<(), DataError> {
    for (g, (units, &rate)) in stock.iter_mut().zip(rates).enumerate() {
        if crate::expedition::species_of(rules, g).is_some() {
            continue;
        }
        let id = u32::try_from(g).map_err(|_| error("good index exceeds u32"))?;
        let (lost, age) = spoilage::daily_loss_with_stack(
            *units,
            stacks.get(g).copied().unwrap_or_default(),
            ages.get(id),
            rate,
        )
        .ok_or_else(|| error("invalid spoilage holding or rate"))?;
        add(&mut losses[g], lost)?;
        *units -= lost;
        ages.set(id, age);
    }
    Ok(())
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
    for pop in &mut place.pops {
        spoil_holding(
            rules,
            &mut pop.stock,
            &mut pop.consumption.stock_spoilage,
            &rates,
            &[],
            &mut ledger.physical_loss,
        )?;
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
        let stacks = (0..rules.goods.len())
            .map(|g| open_stack(rules, building, g, &caps.at(b)))
            .collect::<Result<Vec<_>, _>>()?;
        let recipe = &mut building.recipe_state;
        let retained_stock = if let Some(accounts) = &mut building.storehouse_accounts {
            for (p, stock) in accounts.pops.iter_mut().enumerate() {
                let key = u32::try_from(p).map_err(|_| error("pop index exceeds u32"))?;
                let ages = recipe.account_spoilage.entry(key).or_default();
                spoil_holding(rules, stock, ages, &rates, &[], &mut ledger.physical_loss)?;
                if ages.is_empty() {
                    recipe.account_spoilage.remove(&key);
                }
            }
            spoil_holding(
                rules,
                &mut accounts.communal,
                &mut recipe.communal_spoilage,
                &rates,
                &[],
                &mut ledger.physical_loss,
            )?;
            building.stock = storehouse_physical_stock_checked(rules, accounts)?;
            &accounts.communal
        } else {
            spoil_holding(
                rules,
                &mut building.stock,
                &mut recipe.stock_spoilage,
                &rates,
                &stacks,
                &mut ledger.physical_loss,
            )?;
            &building.stock
        };
        // Old stock is lost first. Only the part of loss in excess of old
        // stock can reduce the month's retained make.
        for (made, &remaining) in monthly_make.kept[b].iter_mut().zip(retained_stock) {
            *made = (*made).min(remaining);
        }
        // What the workers have in the store spoils as the rest of it does.
        for (g, held) in before {
            monthly_make
                .part
                .spoil(b, g, held, held - retained_stock[g])?;
        }
    }
    Ok(())
}
