//! What the other places ask of those that boil salt, in the year before the start (CK-787).

use super::{BTreeMap, DataError, EconomyState, PlaceState, Rules, food_energy, missing_data};
use crate::{
    choose::Ways,
    expedition::ratio,
    opening::{clipped_hours, nearness, shipped_parties},
};

/// The hours there and back within which a home may have had its table salt brought: the longest limit that any kind of
/// household has, or none if no kind has one.
pub(crate) fn salt_reach(rules: &Rules) -> Option<u64> {
    rules.expedition.limit_hours.values().copied().max()
}

/// Whether a level of the place makes table salt.
fn boils(rules: &Rules, place: &PlaceState) -> bool {
    let salt = |good: &String| {
        let mut goods = rules.goods.iter();
        goods.any(|item| item.id == *good && food_energy::is_table_salt(item))
    };
    place.buildings.iter().any(|building| {
        let kind = rules.buildings.iter().find(|kind| kind.id == building.kind);
        building.level_records.iter().any(|level| {
            kind.and_then(|kind| kind.methods.get(level.method as usize))
                .is_some_and(|method| {
                    let mut recipes = method.recipes.iter();
                    recipes.any(|recipe| recipe.outputs_milli.keys().any(salt))
                })
        })
    })
}

/// The pounds of table salt that each place with a salt level is asked for by the others, from the places as a start with
/// nothing asked leaves them.
///
/// A place's year of salt is asked for by its nearness and the middle of the seeded share, split evenly among the salt
/// places it reaches, and rounded down once.
pub(super) fn asks(
    rules: &Rules,
    state: &EconomyState,
    ways: &mut dyn Ways,
) -> Result<BTreeMap<String, u128>, DataError> {
    let mut asked = BTreeMap::new();
    let (Some(limit), Some(salt)) = (
        salt_reach(rules),
        rules
            .goods
            .iter()
            .find(|good| food_energy::is_table_salt(good)),
    ) else {
        return Ok(asked);
    };
    let (makers, homes): (Vec<_>, Vec<_>) =
        state.places.iter().partition(|place| boils(rules, place));
    let overflow = || missing_data("opening.salt_asks".to_owned(), "overflow");
    let opening = &rules.expedition.opening;
    let farthest = (opening.reach_pm > 0)
        .then(|| ratio(999 * u128::from(limit), u128::from(opening.reach_pm)));
    let parties = shipped_parties(rules);
    for home in homes {
        let mut near = Vec::new();
        for maker in &makers {
            let hours = clipped_hours(ways, &parties, &home.id, &maker.id, farthest.as_ref())?;
            let nearness = hours.map_or(0, |hours| nearness(opening, &hours, limit));
            if nearness > 0 {
                near.push((&maker.id, nearness));
            }
        }
        let people = home
            .pops
            .iter()
            .try_fold(0_u64, |sum, pop| {
                sum.checked_add(pop.workers)?.checked_add(pop.dependents)
            })
            .ok_or_else(overflow)?;
        let year = food_energy::table_salt_for_a_year(salt, people);
        // The middle of the share is half the sum of its ends.
        let shares = u128::from(opening.share_pm[0]) + u128::from(opening.share_pm[1]);
        let parts = 2 * 1000 * 1000 * near.len() as u128;
        for (maker, nearness) in near {
            let part = year
                .checked_mul(u128::from(nearness))
                .and_then(|part| part.checked_mul(shares))
                .ok_or_else(overflow)?
                / parts;
            let sum = asked.entry(maker.clone()).or_insert(0_u128);
            *sum = sum.checked_add(part).ok_or_else(overflow)?;
        }
    }
    asked.retain(|_, sum| *sum > 0);
    Ok(asked)
}
