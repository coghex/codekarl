use super::*;
use crate::Rules;
use ck_economy::fixtures;

/// Five people with 12,000 kcal a day, a plan of 60 days, and only the stores of `short` below full.
struct Case {
    rules: Rules,
    foods: Foods,
    needs: Needs,
    days: u128,
    short: [bool; STORES],
    counted: Vec<u128>,
    room: Vec<u128>,
    prices: Vec<u64>,
}

const BURN: u64 = 12_000;
const IRON: usize = 2;
const IODINE: usize = 3;

impl Case {
    fn new(short: usize) -> Self {
        let rules = fixtures::shipped();
        let goods = rules.goods.len();
        let mut stores = [false; STORES];
        stores[short] = true;
        Self {
            foods: Foods::new(&rules.goods).unwrap(),
            needs: Needs {
                // 200 mg of vitamin C, 3,500 ug of vitamin A, 60 mg of iron, 750 ug of iodine, 75 ug of vitamin D and 4,000 mg of calcium.
                amounts: [200_000, 3_500_000, 60_000, 750_000, 75_000, 4_000_000],
                sun: 0,
            },
            days: 60,
            short: stores,
            counted: vec![0; goods],
            room: vec![0; goods],
            prices: rules
                .goods
                .iter()
                .map(|good| good.base_price * 1000)
                .collect(),
            rules,
        }
    }

    fn good(&self, id: &str) -> usize {
        fixtures::good(&self.rules, id)
    }

    fn holds(mut self, id: &str, units: u128) -> Self {
        let good = self.good(id);
        self.counted[good] = units * u128::from(self.rules.goods[good].kcal);
        self
    }

    fn may(mut self, id: &str, units: u128) -> Self {
        let good = self.good(id);
        self.room[good] = units;
        self
    }

    fn costs(mut self, id: &str, price: u64) -> Self {
        let good = self.good(id);
        self.prices[good] = price;
        self
    }

    fn plan(&self) -> Plan<'_> {
        Plan {
            goods: &self.rules.goods,
            foods: &self.foods,
            needs: self.needs,
            burn: BURN,
            kcal: self.days * u128::from(BURN),
            short: self.short,
            counted: &self.counted,
            room: &self.room,
            prices: &self.prices,
        }
    }

    fn mends(&self) -> Vec<Mend> {
        self.plan().mends().unwrap()
    }

    /// What the home would buy of a food if nothing else were bought before it, with this many calories left.
    fn first_helping(&self, good: usize, left: u128) -> Option<(u128, ExactRatio)> {
        let plan = self.plan();
        let held = Held {
            amounts: plan.amounts(&self.counted).unwrap(),
            kcal: self.counted.clone(),
        };
        let covers = plan.covers(&held.amounts, plan.short).unwrap();
        let enough = plan.enough().unwrap();
        plan.helping(&held, &covers, &enough, self.short, good, left)
            .unwrap()
    }

    fn buys(&self) -> Vec<(String, u128)> {
        let named = |mend: Mend| (self.rules.goods[mend.good].id.clone(), mend.units);
        self.mends().into_iter().map(named).collect()
    }
}

fn named(rows: &[(&str, u128)]) -> Vec<(String, u128)> {
    rows.iter()
        .map(|&(id, units)| (id.to_owned(), units))
        .collect()
}

#[test]
fn a_home_short_of_vitamin_c_buys_two_bushels_of_vegetables() {
    let case = Case::new(0).may("vegetables", 20).may("oats", 50);
    assert_eq!(case.buys(), named(&[("vegetables", 2)]));
}

#[test]
fn vegetables_come_before_cheese_for_calcium() {
    // Oats have calcium too, but too little for their calories: those it holds count, and it buys no more of them for it.
    let case = Case::new(FIFTH)
        .holds("oats", 10)
        .may("oats", 50)
        .may("vegetables", 20)
        .may("cow_cheese", 100);
    let mends = case.mends();
    assert_eq!(case.buys(), named(&[("vegetables", 20), ("cow_cheese", 2)]));
    assert_ne!(mends[0].rank, mends[1].rank);
}

#[test]
fn cheese_alone_fills_the_whole_lack() {
    let case = Case::new(FIFTH).holds("oats", 10).may("cow_cheese", 100);
    assert_eq!(case.buys(), named(&[("cow_cheese", 58)]));
    let little = Case::new(FIFTH).holds("oats", 10).may("cow_cheese", 40);
    assert_eq!(little.buys(), named(&[("cow_cheese", 40)]));
}

#[test]
fn the_prices_of_the_place_turn_the_order_round() {
    let case = Case::new(FIFTH)
        .holds("oats", 10)
        .may("vegetables", 20)
        .may("cow_cheese", 100)
        .costs("vegetables", 4_000_000);
    assert_eq!(case.buys(), named(&[("cow_cheese", 58)]));
}

#[test]
fn nothing_is_bought_where_nothing_is_lacking() {
    let mut full = Case::new(0).may("vegetables", 20);
    full.short = [false; STORES];
    assert_eq!(full.mends(), []);
    // The body's store is low, but the plan gives what it needs.
    let planned = Case::new(0).holds("vegetables", 2).may("vegetables", 20);
    assert_eq!(planned.mends(), []);
    // The need is met by the sun.
    let mut summer = Case::new(FIFTH).may("cow_cheese", 100);
    summer.needs.sun = 1_000_000;
    assert_eq!(summer.mends(), []);
}

#[test]
fn a_food_that_will_not_keep_counts_for_what_is_left_half_way() {
    let case = Case::new(0);
    let (vegetables, cheese) = (case.good("vegetables"), case.good("cow_cheese"));
    let plan = case.plan();
    assert_eq!(plan.good_kcal(vegetables, 20 * 7_000), Some(15 * 7_000));
    assert_eq!(plan.good_kcal(vegetables, 2 * 7_000), Some(2 * 7_000));
    let whole = 58 * u128::from(case.rules.goods[cheese].kcal);
    assert_eq!(case.foods.keeps(cheese), None);
    assert_eq!(plan.good_kcal(cheese, whole), Some(whole));
}

#[test]
fn what_is_held_and_what_is_found_are_one_lot() {
    // 10 held and 10 more count as 15, not as 10 and 10.
    let case = Case::new(FIFTH)
        .holds("vegetables", 10)
        .may("vegetables", 10);
    let plan = case.plan();
    let vegetables = case.good("vegetables");
    let (units, worth) = case.first_helping(vegetables, plan.kcal).unwrap();
    assert_eq!(units, 10);
    let held = plan.good_kcal(vegetables, 70_000).unwrap() / 7_000;
    // 12,000 mg a bushel, against 240,000.
    assert_eq!(worth, ExactRatio::from_unsigned(15 - held, 20_u128));
}

#[test]
fn a_food_that_keeps_two_days_is_bought_for_two_days_only() {
    let case = Case::new(FIFTH).may("oily_fish", 1_000);
    let fish = case.good("oily_fish");
    assert_eq!(case.foods.keeps(fish), Some(2));
    let buys = case.mends();
    assert_eq!(buys.len(), 1);
    let kcal = buys[0].units * u128::from(case.rules.goods[fish].kcal);
    assert!(kcal <= 2 * u128::from(BURN));
}

#[test]
fn no_unit_passes_the_calories_of_the_plan() {
    let case = Case::new(FIFTH).may("cow_cheese", 1_000);
    let cheese = case.good("cow_cheese");
    let kcal = u128::from(case.rules.goods[cheese].kcal);
    let units = |left: u128| case.first_helping(cheese, left).map(|(units, _)| units);
    // 240,000 mg at 3,180 a pound.
    assert_eq!(units(720_000), Some(76));
    assert_eq!(units(4 * kcal - 1), Some(3));
    assert_eq!(units(kcal - 1), None);
}

#[test]
fn a_food_mends_only_what_its_calories_can_fill() {
    // A pound of cheese has 3,180 mg of calcium in 1,800 kcal. At 12,000 kcal a day that fills a need of 21,200 mg, and not a hair more.
    let mut case = Case::new(FIFTH).may("cow_cheese", 1_000);
    case.needs.amounts[CALCIUM] = 21_200_000;
    assert_eq!(case.buys(), named(&[("cow_cheese", 400)]));
    case.needs.amounts[CALCIUM] += 1;
    assert_eq!(case.mends(), []);
}

#[test]
fn a_nursing_mother_asks_for_richer_food() {
    let mut case = Case::new(IODINE).may("cow_cheese", 1_000);
    assert!(!case.mends().is_empty());
    // Two of the five are nursing, and each needs 100 ug more.
    case.needs.amounts[IODINE] += 200_000;
    assert_eq!(case.mends(), []);
}

#[test]
fn grain_mends_no_lack_of_iodine() {
    let case = Case::new(IODINE).may("oats", 100).may("barley", 100);
    assert_eq!(case.mends(), []);
}

#[test]
fn oats_are_bought_for_their_iron_and_their_calcium_counts_after() {
    let mut case = Case::new(IRON)
        .may("oats", 100)
        .may("cow_cheese", 100)
        .costs("cow_cheese", 4_000_000);
    case.short[FIFTH] = true;
    let (oats, cheese) = (case.good("oats"), case.good("cow_cheese"));
    let goods = &case.rules.goods;
    // 60 mg of iron a day.
    let bushels = 3_600_u128.div_ceil(goods[oats].iron_mg.into());
    let (units, worth) = case.first_helping(oats, 720_000).unwrap();
    assert_eq!((units, worth), (bushels, ExactRatio::ONE));
    let calcium = 240_000 - bushels * u128::from(goods[oats].calcium_mg);
    let pounds = calcium.div_ceil(goods[cheese].calcium_mg.into());
    assert_eq!(
        case.buys(),
        named(&[("oats", bushels), ("cow_cheese", pounds)])
    );
}

#[test]
fn the_sun_does_not_make_a_food_richer() {
    // Half the vitamin D comes from the sun, and a calorie of this food has six tenths of what the home needs for each it burns.
    let of = |vitamin_d_ug| {
        let mut case = Case::new(FIFTH).may("cow_cheese", 100);
        let cheese = case.good("cow_cheese");
        let good = &mut case.rules.goods[cheese];
        (good.kcal, good.vitamin_d_ug, good.calcium_mg) = (16_000, vitamin_d_ug, 0);
        case.foods = Foods::new(&case.rules.goods).unwrap();
        case.needs.sun = 500_000;
        case.mends()
    };
    assert_eq!(of(60), []);
    // Full measure passes, and then the sun's half need not be bought.
    let rich = of(100);
    assert_eq!(rich.len(), 1);
    assert_eq!(rich[0].units, 23);
}

#[test]
fn a_home_that_burns_nothing_has_no_plan() {
    let case = Case::new(0).may("vegetables", 20);
    let idle = Plan {
        burn: 0,
        ..case.plan()
    };
    assert_eq!(idle.mends(), Some(Vec::new()));
}

#[test]
fn a_great_home_is_counted_as_exactly_as_a_small_one() {
    // 500 times the home of the other tests, with a plan of 400 days.
    let mut case = Case::new(0).may("vegetables", 100_000);
    case.needs.amounts = case.needs.amounts.map(|need| need * 500);
    let great = Plan {
        burn: BURN * 500,
        kcal: 400 * 500 * u128::from(BURN),
        ..case.plan()
    };
    let buys = great.mends().unwrap();
    let vegetables = case.good("vegetables");
    assert_eq!(buys.len(), 1);
    assert_eq!(buys[0].good, vegetables);
    // 100 g a day for the 72 days that they keep, at 7 g a bushel.
    let days = u128::from(case.foods.keeps(vegetables).unwrap());
    assert_eq!(buys[0].units, (days * 100_000).div_ceil(7_000));
}

#[test]
fn enough_is_the_least_that_fills_a_need() {
    // An odd plan and an odd burn, with and without sun: one part less than enough does not fill the store.
    let mut case = Case::new(0);
    case.short = [true; STORES];
    case.needs.amounts = [199_999, 3_500_001, 60_007, 750_011, 75_013, 4_000_037];
    for sun in [0, 500_000, 1_000_000] {
        case.needs.sun = sun;
        let mut plan = case.plan();
        plan.burn = 11_987;
        plan.kcal = 719_993;
        let days = Plan {
            kcal: 7 * 11_987,
            ..plan
        };
        assert_eq!(plan.enough_for(7), days.enough());
        for plan in [plan, days] {
            let enough = plan.enough().unwrap().map(Option::unwrap);
            for nutrient in 0..6 {
                let store = nutrient.min(FIFTH);
                let fills = |amount| {
                    let mut amounts = [0; 6];
                    amounts[nutrient] = amount;
                    let cover = plan.covers(&amounts, [true; STORES]).unwrap()[store].clone();
                    cover >= ExactRatio::ONE
                };
                assert!(fills(enough[nutrient]));
                if let Some(less) = enough[nutrient].checked_sub(1) {
                    assert!(sun == 1_000_000 && store == FIFTH || !fills(less));
                }
            }
        }
    }
}

#[test]
fn missing_first_choice_turns_to_the_next_offered_healthy_food() {
    let mut case = Case::new(0);
    case.days = 37;
    let vegetables = case.good("vegetables");
    let apples = case.good("apples");
    // Five people's limit on apples (pop_limit_milli = 500 -> 2 bushels).
    let apple_limit = u128::from(case.rules.goods[apples].pop_limit_milli) * 5 / 1000;
    assert_eq!(apple_limit, 2);
    let case = case.may("vegetables", 20).may("apples", apple_limit);

    let plan = case.plan();
    let (first, ranking) = plan.mends_and_ranking().unwrap();
    assert_eq!(
        first,
        [Mend {
            good: vegetables,
            units: 2,
            rank: 0
        }]
    );
    assert_eq!(
        ranking,
        [
            RankedFood {
                good: vegetables,
                rank: 0
            },
            RankedFood {
                good: apples,
                rank: 1
            },
        ]
    );

    let with_offers = |veg_offer, apple_offer| {
        let mut offered = vec![0_u128; case.rules.goods.len()];
        offered[vegetables] = veg_offer;
        offered[apples] = apple_offer;
        plan.mends_on_offer(&ranking, &offered).unwrap()
    };

    // With one bushel of vegetables and plenty of apples, take one of each (7,000 + 830 >= 7,400 mg),
    // leaving 427,600 kcal for the diet.
    let one_each = with_offers(1, 100);
    assert_eq!(
        one_each,
        [
            Mend {
                good: vegetables,
                units: 1,
                rank: 0
            },
            Mend {
                good: apples,
                units: 1,
                rank: 1
            },
        ]
    );
    let diet_kcal = plan.kcal
        - one_each
            .iter()
            .map(|mend| mend.units * u128::from(case.rules.goods[mend.good].kcal))
            .sum::<u128>();
    assert_eq!(diet_kcal, 427_600);

    // With zero vegetables, take up to the five people's limit of apples (2 bushels).
    assert_eq!(
        with_offers(0, 100),
        [Mend {
            good: apples,
            units: 2,
            rank: 1
        }]
    );

    // With both vegetables available, take no apples first.
    assert_eq!(
        with_offers(2, 100),
        [Mend {
            good: vegetables,
            units: 2,
            rank: 0
        }]
    );

    // Existing calcium example with vegetables missing: cheese grows from 2 to 58 lb.
    check_missing_vegetables_turns_to_cheese();
}

fn check_missing_vegetables_turns_to_cheese() {
    let calcium = Case::new(FIFTH)
        .holds("oats", 10)
        .may("oats", 50)
        .may("vegetables", 20)
        .may("cow_cheese", 100);
    let cheese_plan = calcium.plan();
    let (cheese_first, cheese_ranking) = cheese_plan.mends_and_ranking().unwrap();
    let cheese = calcium.good("cow_cheese");
    assert_eq!(
        cheese_first,
        [
            Mend {
                good: calcium.good("vegetables"),
                units: 20,
                rank: 0
            },
            Mend {
                good: cheese,
                units: 2,
                rank: 1
            },
        ]
    );
    let mut cheese_offered = vec![0_u128; calcium.rules.goods.len()];
    cheese_offered[cheese] = 58;
    assert_eq!(
        cheese_plan
            .mends_on_offer(&cheese_ranking, &cheese_offered)
            .unwrap(),
        [Mend {
            good: cheese,
            units: 58,
            rank: 1
        }]
    );
}

#[test]
fn fewest_linear_matches_binary_search_fewest_across_edge_cases() {
    struct LinearCase {
        most: u128,
        base: Amounts,
        content: Amounts,
        kcal: u128,
        enough: Enough,
        feeds: [bool; STORES],
    }
    let cases = [
        // Single-store exact division and ceiling rounding.
        LinearCase {
            most: 100,
            base: [10, 0, 0, 0, 0, 0],
            content: [3, 0, 0, 0, 0, 0],
            kcal: 10,
            enough: [Some(100), None, None, None, None, None],
            feeds: [true, false, false, false, false],
        },
        // Already satisfied at 0 units.
        LinearCase {
            most: 50,
            base: [200, 0, 0, 0, 0, 0],
            content: [5, 0, 0, 0, 0, 0],
            kcal: 10,
            enough: [Some(100), None, None, None, None, None],
            feeds: [true, false, false, false, false],
        },
        // FIFTH store satisfied by whichever of vitamin D or calcium arrives sooner.
        LinearCase {
            most: 50,
            base: [0, 0, 0, 0, 10, 0],
            content: [0, 0, 0, 0, 1, 7],
            kcal: 10,
            enough: [None, None, None, None, Some(200), Some(140)],
            feeds: [false, false, false, false, true],
        },
        // Unfillable store (None enough or zero content) clamps to `most`.
        LinearCase {
            most: 25,
            base: [0, 0, 0, 0, 0, 0],
            content: [0, 2, 0, 0, 0, 0],
            kcal: 10,
            enough: [Some(100), Some(50), None, None, None, None],
            feeds: [true, true, false, false, false],
        },
        // Multiple stores: max of required units, clamped by `most`.
        LinearCase {
            most: 10,
            base: [0, 0, 0, 0, 0, 0],
            content: [2, 1, 0, 0, 0, 0],
            kcal: 10,
            enough: [Some(50), Some(300), None, None, None, None],
            feeds: [true, true, false, false, false],
        },
    ];
    for case in cases {
        let linear = fewest_linear(
            case.most,
            &case.base,
            &case.content,
            case.kcal,
            &case.enough,
            case.feeds,
        )
        .unwrap();
        let binary = fewest(case.most, |units| {
            let mut amounts = case.base;
            let added = units.checked_mul(case.kcal)?;
            for (slot, &c) in amounts.iter_mut().zip(&case.content) {
                *slot = slot.checked_add(c.checked_mul(added)?)?;
            }
            Some(filled(&amounts, &case.enough, case.feeds))
        })
        .unwrap();
        assert_eq!(linear, binary);
    }
    // Overflow returns None so caller falls back to binary search.
    assert_eq!(
        fewest_linear(
            10,
            &[u128::MAX - 5, 0, 0, 0, 0, 0],
            &[1, 0, 0, 0, 0, 0],
            10,
            &[Some(u128::MAX), None, None, None, None, None],
            [true, false, false, false, false],
        ),
        None
    );
}

#[test]
fn fewest_linear_overflow_falls_back_to_binary_search_and_propagates_midpoint_overflow() {
    // Production fallback through Plan::helping: upper bound `most` overflows `base + most * step`,
    // while smaller representable unit counts succeed via binary-search `fewest` (matching direct `fewest`).
    let mut case = Case::new(0);
    let veg = case.good("vegetables");
    case.rules.goods[veg].spoil_ppm = 0; // non-spoiling so `lot.half.is_none()` takes the linear path
    case.foods = Foods::new(&case.rules.goods).unwrap();
    let kcal = u128::from(case.rules.goods[veg].kcal);
    let content_c = case.foods.content(veg)[0];
    assert!(content_c > 0 && kcal > 0);
    let step = content_c * kcal;
    // Choose `room` so `most * step` overflows u128, while `mid = most / 2` stays representable.
    let overflow_most = (u128::MAX / step) + 1;
    let huge_days = overflow_most
        .checked_mul(kcal)
        .unwrap()
        .div_ceil(u128::from(BURN));
    case.days = huge_days;
    case.room[veg] = overflow_most;
    // Pre-fill nearly all vitamin C so the true minimum is small, while `most * step` overflows.
    let plan = case.plan();
    let enough = plan.enough().unwrap();
    let needed_c = enough[0].unwrap();
    let held_units = needed_c.saturating_sub(step * 3) / step;
    let mut held_kcal = vec![0; case.rules.goods.len()];
    held_kcal[veg] = held_units * kcal;
    let held = Held {
        amounts: plan.amounts(&held_kcal).unwrap(),
        kcal: held_kcal,
    };
    let covers = plan.covers(&held.amounts, plan.short).unwrap();
    let lot = plan.lot(&held, veg).unwrap();
    let mut base = lot.others;
    plan.add(&mut base, veg, lot.kcal).unwrap();
    assert_eq!(
        fewest_linear(
            overflow_most,
            &base,
            &case.foods.content(veg),
            kcal,
            &enough,
            case.short
        ),
        None
    );
    let expected_units = fewest(overflow_most, |units| {
        Some(filled(&plan.with(&lot, veg, units)?, &enough, case.short))
    })
    .unwrap();
    let (got_units, _) = plan
        .helping(&held, &covers, &enough, case.short, veg, plan.kcal)
        .unwrap()
        .unwrap();
    assert_eq!(got_units, expected_units);

    // Midpoint overflow: if `mid * step` overflows during binary search, Plan::helping propagates None.
    let mid_overflow_most = (u128::MAX / step).saturating_mul(3);
    case.room[veg] = mid_overflow_most;
    let mut plan2 = case.plan();
    plan2.kcal = mid_overflow_most.saturating_mul(kcal);
    let enough2 = plan2.enough().unwrap();
    let empty_held = Held {
        amounts: [0; 6],
        kcal: vec![0; case.rules.goods.len()],
    };
    let covers2 = plan2.covers(&empty_held.amounts, plan2.short).unwrap();
    assert_eq!(
        plan2.helping(&empty_held, &covers2, &enough2, case.short, veg, plan2.kcal),
        None
    );
}

#[test]
fn ck894_grain_that_must_be_milled_mends_nothing() {
    let without = Case::new(FIFTH)
        .may("vegetables", 20)
        .may("cow_cheese", 100);
    let mut with = Case::new(FIFTH);
    let oats = with.good("oats");
    fixtures::mark_unmilled(&mut with.rules.goods[oats]);
    with.foods = Foods::new(&with.rules.goods).unwrap();
    let with = with
        .holds("oats", 10)
        .may("vegetables", 20)
        .may("cow_cheese", 100)
        .may("oats", 50);
    assert_eq!(with.buys(), without.buys());
}
