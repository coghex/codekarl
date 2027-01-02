//! CK-874: a household's food at noon by its uses, one count of offers and one budget.

use super::*;
use crate::budget::noon_food::FoodRows;
use crate::diet_classes::{Entry, FoodOrder, FoodUseKind, KnownRoom, Purchase};
use crate::food_lots::HomeFood;

/// Two goods of 200 kcal, with prices of 4 and 5, and what is made into the first.
const A: usize = 0;
const B: usize = 1;
const FLOUR: usize = 2;

fn rules_of_two() -> Rules {
    let mut rules = crate::fixtures::shipped();
    for good in [A, B] {
        rules.goods[good].kcal = 200;
        rules.goods[good].spoil_ppm = 0;
    }
    rules
}

fn order(kind: FoodUseKind, good: usize, units: u128) -> FoodOrder {
    FoodOrder { kind, good, units }
}

/// What the class of a diet that names A and has a class of A and B lacks, in units, within the limits.
fn room(class: u128, limits: &[u128]) -> KnownRoom {
    let entry = |shortfall: u128, members: &[usize]| Entry {
        shortfall,
        share_ppm: 500_000,
        members: members.to_vec(),
    };
    let entries = [entry(0, &[A]), entry(class * 200, &[A, B])];
    let buying = [false, true].map(|class| Purchase {
        class,
        members: if class { vec![A, B] } else { vec![A] },
    });
    let none = [0; 2];
    crate::known_room(&entries, &buying, &none, &none, limits).unwrap()
}

/// A home with that diet. It lacks this many units for the class, with these orders before it.
fn home(rules: &Rules, before: &[FoodOrder], class: u128) -> HomeFood {
    let goods = rules.goods.len();
    let known = room(class, &vec![1000; goods]);
    let mut orders = before.to_vec();
    orders.push(order(FoodUseKind::Class(1), A, class));
    let mut targets = vec![0; goods];
    for order in &orders {
        targets[order.good] += order.units;
    }
    HomeFood {
        targets,
        barn: vec![0; goods],
        mends: Vec::new(),
        mend_plan: None,
        grain: crate::food_plan::Kept::default(),
        orders,
        known: Some(Box::new(known)),
    }
}

fn offers(rules: &Rules, a: u128, b: u128) -> Vec<u128> {
    let mut offered = vec![0; rules.goods.len()];
    (offered[A], offered[B]) = (a, b);
    offered
}

/// What the home wants of A and B, and the portions as good, units and units on offer.
fn noon(
    rules: &Rules,
    home: &HomeFood,
    offered: &[u128],
) -> (bool, [u128; 2], Vec<(usize, u128, u128)>) {
    let noon = noon_food(rules, home, offered).unwrap();
    let targets = noon.targets.as_ref().unwrap_or(&home.targets);
    let portions = noon.portions.iter();
    (
        noon.targets.is_some(),
        [targets[A], targets[B]],
        portions
            .map(|portion| (portion.good, portion.units, portion.offered))
            .collect(),
    )
}

#[test]
fn ck874_a_class_takes_the_next_food_and_an_earlier_use_comes_first() {
    let rules = rules_of_two();
    let run = |home: &HomeFood, a, b| noon(&rules, home, &offers(&rules, a, b));
    let class = home(&rules, &[], 5);
    assert_eq!(run(&class, 5, 0), (false, [5, 0], vec![(A, 5, 5)]));
    assert_eq!(
        run(&class, 2, 9),
        (true, [2, 3], vec![(A, 2, 2), (B, 3, 3)])
    );
    assert_eq!(run(&class, 0, 9), (true, [0, 5], vec![(B, 5, 5)]));
    // With nothing on offer the first wish stands.
    assert_eq!(run(&class, 0, 0), (false, [5, 0], vec![(A, 5, 0)]));
    // A named use has one of the two A, and the class still lacks all of its five.
    let named = home(&rules, &[order(FoodUseKind::Direct, A, 1)], 5);
    assert_eq!(
        run(&named, 2, 9),
        (true, [2, 4], vec![(A, 1, 1), (A, 1, 1), (B, 4, 4)])
    );
    // It has the only one, and there is no B: the class keeps a wish that nothing is on offer for.
    assert_eq!(
        run(&named, 1, 0),
        (false, [6, 0], vec![(A, 1, 1), (A, 5, 0)])
    );
}

fn row(tier: usize, units: u128, value: u128, destination: Destination) -> Want {
    Want {
        tier,
        units,
        value,
        funded: 0,
        funded_value: 0,
        destination,
    }
}

fn portion(units: u128, offered: u128) -> Portion {
    Portion {
        good: A,
        units,
        offered,
    }
}

/// A named use and a class want one A each, worth 4, out of a purse of 8. One A is on offer, and flour worth 4 to make another.
#[test]
fn ck874_the_money_for_a_late_use_pays_for_what_makes_the_food() {
    let rules = rules_of_two();
    let flour = Destination::BuildingInput {
        building: 0,
        good: FLOUR,
    };
    let offered = offers(&rules, 1, 0);
    let share = |purse: u128, with_flour: bool| {
        let mut rows = vec![row(1, 2, 8, Destination::Household(A)), row(2, 1, 4, flour)];
        fund(&mut rows, purse).unwrap();
        let food = food_rows(&rows, &[portion(1, 1), portion(1, 0)], &offered).unwrap();
        assert_eq!(food.fewer.units, BTreeMap::from([(0, 1)]));
        assert_eq!(food.taken[&0], 1, "the late use takes nothing on offer");
        let makes: &[usize] = &[A];
        let inputs = [(1, vec![(ExactRatio::from(4_u128), makes)])];
        let inputs = if with_flour { &inputs[..] } else { &[] };
        let handed = fund_again(&mut rows, purse, false, &food.fewer, inputs, |_| true).unwrap();
        assert_eq!((rows[0].units, rows[0].value), (2, 8), "the wish stands");
        let paid = [rows[0].funded_value, rows[1].funded_value];
        (paid, handed.redirect[&A], handed.later)
    };
    // One of each for 8, and nothing is left.
    assert_eq!(share(8, true), ([4, 4], 0, 0));
    // Nothing but what makes the food may have the money, though the needs that can be filled are paid.
    assert_eq!(share(8, false), ([4, 0], 4, 0));
}

#[test]
fn ck874_portions_fill_the_near_need_then_the_mend_then_the_rest() {
    let rules = rules_of_two();
    let mend = Destination::Mend { good: A, rank: 0 };
    let home = Destination::Household(A);
    let mut rows = vec![
        row(1, 2, 20, mend),
        row(0, 1, 10, home),
        row(1, 4, 40, home),
        row(4, 9, 90, home),
    ];
    fund(&mut rows, 70).unwrap();
    // Three to mend, two for a named use, and two for a class that comes too late.
    let portions = [portion(3, 3), portion(2, 2), portion(2, 0)];
    let food = food_rows(&rows, &portions, &offers(&rules, 5, 0)).unwrap();
    assert_eq!(food.taken, BTreeMap::from([(0, 2), (1, 1), (2, 2)]));
    assert_eq!(food.fewer.units, BTreeMap::from([(2, 2)]));
    assert_eq!(food.fewer.unsold, BTreeMap::from([(A, 20)]));
    // A use with a part of its goods on offer bids for all of them, as one that has the good to itself does.
    let food = food_rows(&rows, &[portion(7, 5)], &offers(&rules, 5, 0)).unwrap();
    assert_eq!(food.fewer, Fewer::default());
    assert_eq!(food.taken.values().sum::<u128>(), 5);
    // Where nobody sells the food its rows are as they were.
    let food = food_rows(&rows, &[portion(7, 0)], &offers(&rules, 0, 0)).unwrap();
    assert_eq!(food, FoodRows::default());
}

/// The same purse, where the class may also be B. The home has all the B that its people may take, for a named use.
#[test]
fn ck874_a_food_that_the_home_may_not_take_leaves_the_missing_wish_as_it_was() {
    let rules = rules_of_two();
    let mut home = home(&rules, &[order(FoodUseKind::Direct, A, 1)], 1);
    let mut limits = vec![1000; rules.goods.len()];
    limits[B] = 0;
    home.known = Some(Box::new(room(1, &limits)));
    let input = |building, good| Destination::BuildingInput { building, good };
    for b in [0, 1] {
        let offered = offers(&rules, 1, b);
        let noon = noon_food(&rules, &home, &offered).unwrap();
        assert_eq!(noon.targets, None, "{b}");
        assert_eq!(noon.portions, [portion(1, 1), portion(1, 0)], "{b}");
        // What makes A, and another input that nothing but the later step pays for.
        let mut rows = vec![
            row(1, 2, 8, Destination::Household(A)),
            row(2, 1, 4, input(0, FLOUR)),
            row(2, 1, 4, input(1, FLOUR)),
        ];
        fund(&mut rows, 8).unwrap();
        let food = food_rows(&rows, &noon.portions, &offered).unwrap();
        let makes: &[usize] = &[A];
        let inputs = [(1, vec![(ExactRatio::from(4_u128), makes)])];
        let handed = fund_again(&mut rows, 8, false, &food.fewer, &inputs, |_| true).unwrap();
        let paid = [0, 1, 2].map(|at| (rows[at].units, rows[at].funded, rows[at].funded_value));
        assert_eq!(paid, [(2, 1, 4), (1, 1, 4), (1, 0, 0)], "{b}");
        assert_eq!((handed.redirect[&A], handed.later), (0, 0), "{b}");
    }
    // Room for one B is taken, and the class of two bids for that alone.
    limits[B] = 1;
    home.known = Some(Box::new(room(2, &limits)));
    let noon = noon_food(&rules, &home, &offers(&rules, 1, 9)).unwrap();
    let of_b = Portion {
        good: B,
        units: 1,
        offered: 1,
    };
    assert_eq!(noon.portions, [portion(1, 1), of_b]);
}

/// Thirteen of one food have a near unit at 83 in a thousand. Six and seven of two have none.
#[test]
fn ck874_the_steps_are_reckoned_again_for_the_foods_that_are_bought() {
    let mut rules = crate::fixtures::rules();
    rules.food_near_pm = 83;
    let [a, b] = ["oats", "barley"].map(|id| ck_economy::fixtures::good(&rules, id));
    let place = crate::fixtures::place(&rules, 1);
    let goods = rules.goods.len();
    let mends = |units| {
        let mend = crate::food_energy::mends::Mend {
            good: a,
            units,
            rank: 0,
        };
        Vec::from_iter((units > 0).then_some(mend))
    };
    let steps = |of_a: u128, of_b: u128, mended: u128| {
        let mut targets = vec![0; goods];
        (targets[a], targets[b]) = (of_a, of_b);
        let home = HomeFood {
            targets: targets.clone(),
            barn: vec![0; goods],
            mends: mends(mended),
            mend_plan: None,
            grain: crate::food_plan::Kept::default(),
            orders: Vec::new(),
            known: None,
        };
        let mut rows = Vec::new();
        let none = vec![false; goods];
        rebuild_food_rows(&rules, &place, 0, &none, &home, &targets, &none, &mut rows).unwrap();
        let rows = rows.iter().map(|row| match row.destination {
            Destination::Mend { good, .. } => (row.tier, good, row.units, true),
            Destination::Household(good) => (row.tier, good, row.units, false),
            other => panic!("{other:?}"),
        });
        rows.collect::<Vec<_>>()
    };
    assert_eq!(steps(13, 0, 0), [(0, a, 1, false), (1, a, 12, false)]);
    assert_eq!(steps(13, 0, 1), [(0, a, 1, false), (1, a, 12, false)]);
    assert_eq!(steps(6, 7, 0), [(1, a, 6, false), (1, b, 7, false)]);
    assert_eq!(
        steps(6, 7, 1),
        [(1, a, 1, true), (1, a, 5, false), (1, b, 7, false)]
    );
}
