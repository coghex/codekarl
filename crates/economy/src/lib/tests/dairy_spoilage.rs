//! Dairy inputs, spoilage, butter production and milk accounting tests.

use super::*;

#[test]
fn dairy_and_salt_goods_carry_their_authored_nutrients_and_classes() {
    let rules = shipped_rules();
    for (id, kcal, protein, nutrients, price, limit, class) in [
        (
            "butter",
            3250,
            4,
            [0, 3100, 0, 10, 7, 110],
            250,
            10_000,
            "dairy",
        ),
        (
            "buttermilk",
            1850,
            150,
            [47, 700, 1, 230, 0, 5400],
            20,
            10_000,
            "dairy",
        ),
        (
            "cow_cheese",
            1800,
            113,
            [0, 1180, 3, 135, 3, 3180],
            90,
            20_000,
            "dairy",
        ),
        (
            "sheep_cheese",
            1750,
            118,
            [0, 900, 3, 135, 2, 4800],
            130,
            20_000,
            "dairy",
        ),
        ("sea_salt", 0, 0, [0, 0, 0, 450, 0, 0], 15, 20_000, "salt"),
    ] {
        let good = rules.goods.iter().find(|good| good.id == id).unwrap();
        assert_eq!((good.kcal, good.protein_g), (kcal, protein));
        assert_eq!(
            [
                good.vitamin_c_mg,
                good.vitamin_a_ug,
                good.iron_mg,
                good.iodine_ug,
                good.vitamin_d_ug,
                good.calcium_mg
            ],
            nutrients
        );
        assert_eq!((good.base_price, good.pop_limit_milli), (price, limit));
        assert_eq!(good.category_supplied(class, 1), 1000);
        assert_eq!(good.category, class);
        assert_eq!(good.learn_pm, 50);
        assert!(
            rules.culture_goods["isles"]
                .known
                .iter()
                .any(|known| known == id)
        );
    }
}
