//! What goods a place has and can use, from its homes, its buildings and its herds.

use crate::contract_data::book::ContractBook;
use crate::contract_data::locks::PlaceEstateLocks;
use crate::economy_state::PlaceState;
use crate::rules_data::Rules;

/// Presence and functional demand known from a resident place before adding visitors and tastes.
/// Returns `None` for inconsistent saved dimensions or references.
#[must_use]
pub fn resident_signals(rules: &Rules, place: &PlaceState) -> Option<(Vec<bool>, Vec<bool>)> {
    resident_signals_with_estates(rules, place, &ContractBook::default())
}

/// The same with the herds as the contracts of the estate in `book` leave them. Returns `None` for inconsistent saved data.
#[expect(
    clippy::too_many_lines,
    reason = "The market signal reads goods and the estate-aware herd view together."
)]
pub fn resident_signals_with_estates(
    rules: &Rules,
    place: &PlaceState,
    book: &ContractBook,
) -> Option<(Vec<bool>, Vec<bool>)> {
    let count = rules.goods.len();
    let mut present = vec![false; count];
    let mut wanted = vec![false; count];
    let index = |id: &str| rules.goods.iter().position(|good| good.id == id);
    let mut add_stock = |stock: &[u64]| -> Option<()> {
        if stock.len() != count {
            return None;
        }
        for (out, units) in present.iter_mut().zip(stock) {
            *out |= *units > 0;
        }
        Some(())
    };
    for pop in &place.pops {
        add_stock(&pop.stock)?;
    }
    let locks = PlaceEstateLocks::snapshot(place, book)?;
    let status = crate::status::herd_plan(rules, place, book, Some(&locks))?;
    let locked = !locks.is_empty();
    if locked {
        locks.validate_against(place, rules)?;
    }
    for building in &place.buildings {
        add_stock(&building.stock)?;
        if let Some(accounts) = &building.storehouse_accounts {
            add_stock(&accounts.communal)?;
            for account in &accounts.pops {
                add_stock(account)?;
            }
        }
    }
    for pop in &place.pops {
        if !pop.consumption.pantry_kcal.is_empty() && pop.consumption.pantry_kcal.len() != count {
            return None;
        }
        for (slot, kcal) in present.iter_mut().zip(&pop.consumption.pantry_kcal) {
            *slot |= *kcal > 0;
        }
    }
    if !place.pops.is_empty() {
        for (out, good) in wanted.iter_mut().zip(&rules.goods) {
            *out |= good.category_supplied("fuel", 1) > 0 || good.clothing_person_days > 0;
        }
    }
    for (building_index, building) in place.buildings.iter().enumerate() {
        let definition = rules
            .buildings
            .iter()
            .find(|kind| kind.id == building.kind)?;
        for animal in definition.herds.keys() {
            wanted[index(animal)?] = true;
        }
        // Only the herds are read, so a building without any is as good as its view.
        let available = if locked && building.herds.iter().any(|&heads| heads > 0) {
            locks.building_supply_view_unchecked(place, building_index, rules)?
        } else {
            std::borrow::Cow::Borrowed(building)
        };
        for (species_index, (species, (offered, _))) in rules
            .herd_species
            .iter()
            .zip(crate::herd_levels(rules, &available).ok()?)
            .enumerate()
        {
            let heads = available.herds.get(species_index).copied().unwrap_or(0);
            if offered.min(heads.saturating_sub(status.reserve[building_index][species_index])) > 0
            {
                present[index(&species.animal)?] = true;
            }
        }
        for (method_index, method) in definition.methods.iter().enumerate() {
            for recipe in &method.recipes {
                // Work to order asks for its grain when it is planned (CK-877).
                if method.made_to_order.is_none()
                    && let crate::RecipeInput::Good(id) = &recipe.input
                {
                    wanted[index(id)?] = true;
                }
            }
            if building
                .method_levels
                .get(method_index)
                .copied()
                .unwrap_or(0)
                == 0
            {
                continue;
            }
            for id in method.annual_output.keys() {
                present[index(id)?] = true;
            }
            for recipe in &method.recipes {
                for id in recipe.outputs_milli.keys() {
                    present[index(id)?] = true;
                }
            }
        }
    }
    for job in &place.trade.jobs {
        if job.need_goods.len() != count
            || job.stock.len() != count
            || job.need_animals.len() != rules.herd_species.len()
            || job.animals.len() != rules.herd_species.len()
        {
            return None;
        }
        for (good, out) in wanted.iter_mut().enumerate() {
            *out |= job.lack(good) > 0;
        }
        for (i, species) in rules.herd_species.iter().enumerate() {
            let good = index(&species.animal)?;
            wanted[good] |= job.animal_lack(i) > 0;
            present[good] |= job.given_up.is_some() && job.animals[i] > 0;
        }
    }
    Some((present, wanted))
}
