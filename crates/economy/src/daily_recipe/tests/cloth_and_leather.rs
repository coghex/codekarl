//! CK-812: weavers and tanners share a day's work between their materials.

use super::*;

/// What a method makes in these days of work from this stock at base prices, each in thousandths, and the days left.
fn made(
    method: &str,
    days: Fraction,
    held: &[(&str, u64)],
) -> (BTreeMap<String, u128>, Vec<u64>, Fraction) {
    let rules = crate::fixtures::shipped();
    let mut buildings = rules.buildings.iter();
    let farm = buildings.find(|kind| kind.id == "farm").unwrap();
    let method = farm.methods.iter().find(|item| item.id == method).unwrap();
    let base: Vec<u64> = rules.goods.iter().map(|good| good.base_price).collect();
    let prices: Vec<u64> = base.iter().map(|price| price * 1000).collect();
    let mut stock = vec![0; rules.goods.len()];
    for &(id, units) in held {
        stock[crate::fixtures::good(&rules, id)] = units * 1000;
    }
    let mut left = days;
    let mut state = crate::RecipeState::default();
    let mut found = BTreeMap::new();
    for index in recipe_order(&rules, &base, method).unwrap() {
        let recipe = &method.recipes[index];
        let (inputs, plan) = plan_recipe(&rules, &prices, method, recipe, &stock, &left).unwrap();
        for (id, milli) in plan.output_milli(&inputs, recipe).unwrap() {
            let whole = rational(&milli).floor().to_integer();
            *found.entry(id).or_insert(0) += u128::try_from(whole).unwrap();
        }
        let debits = plan.post_debits(&mut state, 0).unwrap();
        for (held, debit) in stock.iter_mut().zip(debits) {
            *held -= debit;
        }
        let work = Fraction::ratio(u128::from(recipe.work_milli), 1000);
        left = left.sub(&plan.batches.mul(&work)).unwrap();
    }
    found.retain(|_, milli| *milli > 0);
    let left_in_store = held
        .iter()
        .map(|&(id, _)| stock[crate::fixtures::good(&rules, id)])
        .collect();
    (found, left_in_store, left)
}

fn goods(milli: &[(&str, u128)]) -> BTreeMap<String, u128> {
    milli.iter().map(|&(id, m)| (id.to_owned(), m)).collect()
}

#[test]
fn ck812_each_material_gives_its_cloth_or_leather_for_its_days() {
    let days = |milli| Fraction::ratio(milli, 1000);
    for (method, work, held, output) in [
        ("weaving", 29_000, ("wool", 3), ("woollen_cloth", 2000)),
        ("weaving", 81_175, ("flax", 4), ("linen", 3400)),
        ("weaving", 18_700, ("hemp", 1), ("linen", 850)),
        ("tanning", 2_000, ("hides", 1), ("leather", 10_000)),
        ("tanning", 500, ("sheepskins", 1), ("leather", 1000)),
    ] {
        let whole = (goods(&[output]), vec![0], Fraction::integer(0));
        assert_eq!(made(method, days(work), &[held]), whole, "{held:?}");
        // No hands or no material make nothing.
        let (none, left, _) = made(method, days(0), &[held]);
        assert_eq!((none, left), (goods(&[]), vec![held.1 * 1000]));
        let (none, _, left) = made(method, days(work), &[(held.0, 0)]);
        assert_eq!((none, left), (goods(&[]), days(work)));
    }
}

#[test]
fn ck812_the_work_left_goes_to_the_next_material() {
    let days = |milli| Fraction::ratio(milli, 1000);
    let skins = [("hides", 1), ("sheepskins", 1)];
    let (made_of_both, left, rest) = made("tanning", days(2500), &skins);
    assert_eq!(made_of_both, goods(&[("leather", 11_000)]));
    assert_eq!((left, rest), (vec![0, 0], days(0)));
    // In two days only the hide goes.
    let (leather, left, _) = made("tanning", days(2000), &skins);
    assert_eq!(leather, goods(&[("leather", 10_000)]));
    assert_eq!(left, [0, 1000]);
    // Wool goes before hemp and hemp before flax, and the two give linen together.
    let yarns = [("wool", 3), ("flax", 4), ("hemp", 1)];
    let (cloth, left, _) = made("weaving", days(29_000 + 18_700), &yarns);
    assert_eq!(cloth, goods(&[("linen", 850), ("woollen_cloth", 2000)]));
    assert_eq!(left, [0, 4000, 0]);
    let (cloth, left, rest) = made("weaving", days(29_000 + 18_700 + 81_175), &yarns);
    assert_eq!(cloth, goods(&[("linen", 4250), ("woollen_cloth", 2000)]));
    assert_eq!((left, rest), (vec![0, 0, 0], days(0)));
}
