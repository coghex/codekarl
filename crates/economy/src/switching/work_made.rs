//! What a level of a method makes, and whether a move makes more of any of it (CK-776).

use super::{DataError, Fraction, Method, Rules, missing_data};

/// The goods a level of `method` makes: by its yearly output, its by-products or its recipes, in good order.
pub(super) fn goods_made(rules: &Rules, method: &Method) -> Result<Vec<usize>, DataError> {
    let by_level = method
        .annual_output
        .keys()
        .chain(method.byproducts.keys())
        .chain(method.weight_byproducts.iter().map(|item| &item.good));
    let by_recipe = method.recipes.iter().flat_map(|recipe| {
        recipe.outputs_milli.keys().chain(
            recipe
                .physical_byproducts
                .iter()
                .map(|item| &item.output_good),
        )
    });
    let mut goods = by_level
        .chain(by_recipe)
        .map(|id| {
            rules
                .goods
                .iter()
                .position(|good| good.id == *id)
                .ok_or_else(|| missing_data(format!("goods.{id}"), "missing good"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    goods.sort_unstable();
    goods.dedup();
    Ok(goods)
}

/// Whether the building makes more after a move to `target` of at least one good that work makes. `before` and `after` are the
/// parts of the look's yearly count of the building that the move changes. Herding itself makes no good, and a new herd takes
/// years to grow, so a move that takes one up is not asked.
pub(super) fn makes_more(
    rules: &Rules,
    target: &Method,
    before: &[&[Fraction]],
    after: &[&[Fraction]],
) -> Result<bool, DataError> {
    if target.herding.is_some() {
        return Ok(true);
    }
    let sum = |parts: &[&[Fraction]], good: usize| {
        parts
            .iter()
            .fold(Fraction::integer(0), |sum, part| sum.add(&part[good]))
    };
    Ok(goods_made(rules, target)?
        .into_iter()
        .any(|good| sum(after, good).cmp(&sum(before, good)).is_gt()))
}
