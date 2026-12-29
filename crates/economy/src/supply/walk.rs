//! The one non-overlapping assignment walk over a building's stock, with what each purpose was given (CK-579, design §8.2).
//!
//! The live planner computes this walk and keeps only what it needs: the protected stock and the wants. The opening's
//! imports need the rest: for every purpose, the units assigned to it, its shortfall, its target and its daily use. The walk
//! here is `grouped_plan`'s own, in the same order and with the same container adjustment, so that the two cannot differ.

use super::{
    Assignment, DataError, ExactRatio, Input, Purpose, Rules, annual_targets_parts, assign, group,
    missing_data,
};

/// One purpose of a building, with what the walk gave it.
#[derive(Clone, Debug)]
pub(crate) struct Walked {
    /// The purpose: its input, yearly target and daily use.
    pub purpose: Purpose,
    /// Whole units and open pantry balances assigned to it, and its remaining shortfall.
    pub assignment: Assignment,
    /// The members of its input in rank order, each with what a unit of it contributes to the purpose.
    pub members: Vec<(usize, ExactRatio)>,
}

/// Walk `building`'s purposes over `stock` for `year`, with no pantry.
///
/// `stock` is the stock the purposes are assigned from (a storehouse's communal account, say) and is left as given. Each
/// physical unit is assigned to at most one purpose. A recipe group yields the purposes of its preferred recipe.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub(crate) fn walk_purposes(
    rules: &Rules,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
    stock: &[u64],
) -> Result<Vec<Walked>, DataError> {
    let pantry = vec![ExactRatio::ZERO; stock.len()];
    let (recipes, upkeep) = walk(rules, building, year, prices, stock, pantry)?;
    recipes
        .into_iter()
        .chain(upkeep)
        .map(|(purpose, assignment)| {
            let members = group::members(rules, prices, &purpose.input)?;
            Ok(Walked {
                purpose,
                assignment,
                members,
            })
        })
        .collect()
}

/// Purposes, each with what a walk gave it.
pub(super) type Given = Vec<(Purpose, Assignment)>;

/// The walk itself: what the recipes were given, and what the upkeep was given after them.
pub(super) fn walk(
    rules: &Rules,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
    stock: &[u64],
    mut pantry: Vec<ExactRatio>,
) -> Result<(Given, Given), DataError> {
    if stock.len() != rules.goods.len() {
        return Err(missing_data(
            "supply.walk".into(),
            "stock dimensions differ",
        ));
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| missing_data("supply.walk".into(), "unknown building"))?;
    let (mut purposes, upkeep) = annual_targets_parts(rules, definition, building, year, prices)?;
    let recipe_count = purposes.len();
    purposes.extend(upkeep);
    let groups = group::groups(rules, definition, building, year, prices)?;
    let mut stock = stock.to_vec();
    let mut recipes = Given::new();
    let mut upkeep = Given::new();
    let mut adjustment = ExactRatio::ZERO;
    let mut index = 0;
    while index < purposes.len() {
        if let Some(found) = groups.iter().find(|item| item.start == index) {
            let result = group::plan(rules, building, prices, &mut stock, &mut pantry, found)?;
            adjustment += result.container_delta;
            recipes.extend(result.purposes);
            index = found.end;
            continue;
        }
        let mut purpose = purposes[index].clone();
        if index >= recipe_count
            && matches!(&purpose.input, Input::Class { id, .. } if id == "container")
        {
            purpose.target += &adjustment;
        }
        let assignment = assign(
            rules,
            prices,
            &mut stock,
            &mut pantry,
            std::slice::from_ref(&purpose),
        )?
        .remove(0);
        let walked = if index < recipe_count {
            &mut recipes
        } else {
            &mut upkeep
        };
        walked.push((purpose, assignment));
        index += 1;
    }
    Ok((recipes, upkeep))
}

/// How much of each good a building's own purposes take, in units.
pub(crate) struct Claims {
    /// Of its whole stock.
    pub(crate) whole: Vec<u64>,
    /// Of its whole and its opened stock together.
    pub(crate) total: Vec<ExactRatio>,
}

/// What `building`'s own purposes take of its stock.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub(crate) fn claimed_stock(
    rules: &Rules,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<Claims, DataError> {
    let pantry = super::planning::opened_goods(rules, building)?;
    let (recipes, upkeep) = walk(rules, building, year, prices, &building.stock, pantry)?;
    let mut claims = Claims {
        whole: vec![0; rules.goods.len()],
        total: vec![ExactRatio::ZERO; rules.goods.len()],
    };
    for (_, given) in recipes.iter().chain(&upkeep) {
        for (good, total) in claims.total.iter_mut().enumerate() {
            // Stock is given once, so the whole units given never add up to more than the building holds.
            claims.whole[good] += given.stock[good];
            *total += ExactRatio::from(given.stock[good]) + &given.pantry[good];
        }
    }
    Ok(claims)
}
