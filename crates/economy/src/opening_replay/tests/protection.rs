//! CK-580 (opening stocks, slice 4): the protection ledger, its R1 and R2 steps and the climate segments.
//!
//! Every case calls the ledger directly on a small place; no day is stepped. Rule edits are made on the shipped rules.

use super::*;
use crate::{Method, Recipe, RecipeInput};

mod climate;
mod household;
mod recipes;
mod whole;

const YEAR: u16 = 769;

fn farm_def(rules: &mut Rules) -> &mut crate::BuildingType {
    building_def(rules, "farm")
}

fn building_def<'a>(rules: &'a mut Rules, kind: &str) -> &'a mut crate::BuildingType {
    rules
        .buildings
        .iter_mut()
        .find(|definition| definition.id == kind)
        .unwrap()
}

fn method_of<'a>(definition: &'a mut crate::BuildingType, id: &str) -> &'a mut Method {
    definition
        .methods
        .iter_mut()
        .find(|method| method.id == id)
        .unwrap()
}

/// A recipe of `input` alone whose batch takes one work-day, so that a level at one place makes one batch a day.
fn recipe(input: &str, output: &str) -> Recipe {
    Recipe {
        input: RecipeInput::Good(input.into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        work_milli: 1000,
        outputs_milli: BTreeMap::from([(output.into(), 1000)]),
        season: None,
    }
}

/// A place of one pop holding nothing, with one building of `kind` working `levels` on the given methods.
fn place_with(rules: &Rules, kind: &str, levels: &[(&str, u32)]) -> (PlaceState, usize) {
    let mut place = place(rules, 1);
    place.supply_year = YEAR;
    place.pops[0].stock.fill(0);
    let index = add_building(rules, &mut place, kind, levels.iter().map(|l| l.1).sum());
    let definition = rules.buildings.iter().find(|item| item.id == kind).unwrap();
    for (id, count) in levels {
        let method = definition.methods.iter().position(|m| m.id == *id).unwrap();
        place.buildings[index].method_levels[method] = *count;
    }
    sync_levels(rules, &mut place.buildings[index]);
    (place, index)
}

fn compute(
    rules: &Rules,
    place: &PlaceState,
    year: u16,
    household: Option<&Household>,
) -> Protection {
    compute_protection(rules, place, &stock_rows(place).unwrap(), year, household).unwrap()
}

fn units(rows: &Rows, holding: Holding, rules: &Rules, id: &str) -> u64 {
    rows[&holding][good(rules, id)]
}

fn recipe_units(
    protection: &Protection,
    rules: &Rules,
    building: usize,
    method: usize,
    id: &str,
) -> u64 {
    protection
        .reserved_recipe
        .get(&(building, method))
        .map_or(0, |row| row[good(rules, id)])
}
