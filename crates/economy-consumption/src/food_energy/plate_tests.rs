//! The plate by itself (CK-793): what gives way to a helping, how far, and in which order hungry helpings are taken.

use super::*;
use ck_economy::fixtures;

const C: usize = 0;
const IRON: usize = 2;

/// A food of a hundred calories a unit that spoils at `rate`, with these nutrients in it.
fn food(rate: u32, nutrients: &[(usize, u64)]) -> Good {
    let mut good = fixtures::shipped().goods[0].clone();
    good.kcal = 100;
    good.spoil_ppm = rate;
    let of = |nutrient| {
        let found = nutrients.iter().find(|row| row.0 == nutrient);
        found.map_or(0, |row| row.1)
    };
    good.vitamin_c_mg = of(C);
    good.vitamin_a_ug = of(1);
    good.iron_mg = of(IRON);
    good.iodine_ug = of(3);
    good.vitamin_d_ug = of(VITAMIN_D);
    good.calcium_mg = of(CALCIUM);
    good
}

#[test]
fn a_hungry_helping_and_a_second_one_come_off_one_portion() {
    // Eight units of a food that keeps two days, past a plate of grain that has room for all of it.
    let goods = [food(0, &[]), food(300_000, &[(C, 1)])];
    let foods = Foods::new(&goods).unwrap();
    let mut plate = HomePlate::new(vec![2000, 0], needs(&[(C, 1000)]));
    let there = [5000, 800];
    assert!(plate.hungry(&foods, &there).unwrap());
    assert_eq!(plate.kcal, [1600, 400]);
    assert!(!plate.second(&foods, &there).unwrap());
    assert_eq!(plate.kcal, [1600, 400]);
}

/// Rates of foods that keep a year, and the rate of one that is gone in a day.
const KEEPS: [u32; 2] = [0, 1];
const MILK: u32 = 1_000_000;

fn needs(rows: &[(usize, u64)]) -> Needs {
    let mut needs = Needs {
        amounts: [0; 6],
        sun: 0,
    };
    for &(nutrient, units) in rows {
        needs.amounts[nutrient] = units * 1000;
    }
    needs
}

/// The clergy's usual plate of 24,000 calories in the spec's example, and a portion of milk past its share.
struct Monastery {
    foods: Foods,
    plate: Vec<u64>,
    /// Oats, barley, peas and milk.
    goods: [usize; 4],
}

impl Monastery {
    fn new() -> Self {
        let rules = fixtures::shipped();
        let usual = [
            ("oats", 8400),
            ("barley", 3600),
            ("cow_milk", 4800),
            ("beef", 1200),
            ("peas_beans", 1680),
            ("vegetables", 1920),
            ("white_fish", 2400),
        ];
        let mut plate = vec![0; rules.goods.len()];
        for (id, kcal) in usual {
            plate[fixtures::good(&rules, id)] = kcal;
        }
        Self {
            foods: Foods::new(&rules.goods).unwrap(),
            plate,
            goods: ["oats", "barley", "peas_beans", "cow_milk"]
                .map(|id| fixtures::good(&rules, id)),
        }
    }

    /// The need of ten grown people with this much iron each.
    fn needs(iron: u64) -> Needs {
        let rules = fixtures::shipped();
        let reference = rules.food_energy.nutrient_reference;
        let mut amounts = reference.map(|need| u64::from(need) * 10_000);
        amounts[IRON] = iron * 10_000;
        Needs { amounts, sun: 0 }
    }

    /// What is left of the oats, barley and peas, and the milk drunk past its share.
    fn drink(&self, needs: &Needs, kcal: u64) -> ([u64; 3], u64) {
        let [oats, barley, peas, milk] = self.goods;
        let mut plate = self.plate.clone();
        let portion = self.foods.portion(milk, kcal);
        assert_eq!(portion, kcal);
        let taken = second_helpings(&self.foods, needs, &mut plate, &[(milk, portion)]).unwrap();
        assert_eq!(plate.iter().sum::<u64>(), 24_000);
        assert!(covers(&self.foods, needs, &plate).unwrap()[IRON] >= ExactRatio::ONE);
        ([oats, barley, peas].map(|good| plate[good]), taken[0].1)
    }
}

#[test]
fn a_monastery_drinks_milk_until_its_iron_is_the_days_need() {
    let monks = Monastery::new();
    let needs = Monastery::needs(10);
    assert_eq!(monks.drink(&needs, 6000), ([2400, 3600, 1680], 6000));
    assert_eq!(monks.drink(&needs, 20_000), ([0, 0, 1382], 12_298));
    // Women need twice the iron, and drink less.
    let (_, women) = monks.drink(&Monastery::needs(20), 20_000);
    assert!((3000..3500).contains(&women), "{women}");
}

#[test]
fn a_portion_is_one_part_in_as_many_as_the_food_keeps_days() {
    let rules = fixtures::shipped();
    let foods = Foods::new(&rules.goods).unwrap();
    for (id, part) in [("cow_milk", 1), ("white_fish", 2), ("beef", 5), ("ale", 10)] {
        let good = fixtures::good(&rules, id);
        assert!(foods.are_fresh()[good]);
        assert_eq!(foods.portion(good, 9000), 9000 / part, "{id}");
    }
}

#[test]
fn second_helpings_count_together_and_shrink_together() {
    // The food that keeps holds all the iron, and half of it may go.
    let goods = [food(0, &[(IRON, 10)]), food(MILK, &[]), food(MILK, &[])];
    let foods = Foods::new(&goods).unwrap();
    let mut plate = vec![200, 0, 0];
    let taken = second_helpings(
        &foods,
        &needs(&[(IRON, 10)]),
        &mut plate,
        &[(1, 60), (2, 180)],
    );
    assert_eq!(taken.unwrap(), [(1, 25), (2, 75)]);
    assert_eq!(plate, [100, 25, 75]);
}

#[test]
fn helpings_in_whole_calories_do_not_cost_a_need() {
    // The two fresh foods have together what the grain has for a calorie, but the first has none of it.
    let goods = [
        food(0, &[(IRON, 10)]),
        food(MILK, &[]),
        food(MILK, &[(IRON, 20)]),
    ];
    let foods = Foods::new(&goods).unwrap();
    let take = |grain: u64, need: u64, portions: [u64; 2]| {
        let mut needs = needs(&[]);
        needs.amounts[IRON] = need;
        let mut plate = vec![grain, 0, 0];
        let portions = [(1, portions[0]), (2, portions[1])];
        let before = covers(&foods, &needs, &plate).unwrap()[IRON].clone();
        let taken = second_helpings(&foods, &needs, &mut plate, &portions).unwrap();
        assert_eq!(plate.iter().sum::<u64>(), grain);
        let after = covers(&foods, &needs, &plate).unwrap()[IRON].clone();
        assert!(after >= before.min(ExactRatio::ONE));
        (taken, plate)
    };
    // One calorie of grain with all its iron needed. Shared out it would be the food without iron.
    assert_eq!(take(1, 100, [1, 1]), (vec![], vec![1, 0, 0]));
    // Of three calories two can go, one to each.
    assert_eq!(take(3, 300, [2, 2]), (vec![(1, 1), (2, 1)], vec![1, 1, 1]));
    // A home that lacks the iron from the start loses none of what it has.
    assert_eq!(take(3, 900, [2, 2]), (vec![(1, 1), (2, 1)], vec![1, 1, 1]));
    // What is asked in full is not shared out anew.
    assert_eq!(take(4, 400, [2, 2]), (vec![(1, 2), (2, 2)], vec![0, 2, 2]));
}

#[test]
fn helpings_that_gave_too_much_back_come_halfway_again() {
    // All the iron of the grain is needed. For a calorie the fresh foods have 99 and 199 hundredths of it, and together as much as it has.
    let goods = [
        food(0, &[(IRON, 100)]),
        food(MILK, &[(IRON, 99)]),
        food(MILK, &[(IRON, 199)]),
    ];
    let foods = Foods::new(&goods).unwrap();
    let mut needs = needs(&[]);
    needs.amounts[IRON] = 149 * 1000;
    let mut plate = vec![149, 0, 0];
    let taken = second_helpings(&foods, &needs, &mut plate, &[(1, 198), (2, 2)]).unwrap();
    // Of 118 calories the second is still given one, which is short by 18. The most that fits is 99 and one.
    assert_eq!(taken, [(1, 99), (2, 1)]);
    assert_eq!(plate, [49, 99, 1]);
}

#[test]
fn a_helping_is_left_where_two_floors_bind_against_two_foods() {
    let goods = [
        food(KEEPS[0], &[(IRON, 10)]),
        food(KEEPS[1], &[(C, 10)]),
        food(MILK, &[(IRON, 4), (C, 4)]),
    ];
    let foods = Foods::new(&goods).unwrap();
    let mut plate = vec![100, 100, 0];
    let needs = needs(&[(IRON, 10), (C, 10)]);
    let taken = second_helpings(&foods, &needs, &mut plate, &[(2, 100)]).unwrap();
    assert_eq!((taken, plate), (vec![], vec![100, 100, 0]));
}

#[test]
fn a_need_that_is_short_is_not_lowered() {
    // The peas hold a little vitamin C, and the beef none.
    let goods = [food(0, &[(C, 1)]), food(150_000, &[(IRON, 9)])];
    let foods = Foods::new(&goods).unwrap();
    let mut plate = vec![100, 20];
    let needs = needs(&[(C, 10)]);
    assert!(
        hungry_helpings(&foods, &needs, &mut plate, &[(1, 50)])
            .unwrap()
            .is_empty()
    );
    assert!(
        second_helpings(&foods, &needs, &mut plate, &[(1, 50)])
            .unwrap()
            .is_empty()
    );
    assert_eq!(plate, [100, 20]);
}

#[test]
fn a_food_that_may_not_give_way_lets_the_next_one_go() {
    let goods = [
        food(KEEPS[0], &[(C, 10)]),
        food(KEEPS[1], &[]),
        food(MILK, &[(C, 5)]),
    ];
    let foods = Foods::new(&goods).unwrap();
    let mut plate = vec![100, 100, 0];
    let taken = hungry_helpings(&foods, &needs(&[(C, 40)]), &mut plate, &[(2, 60)]);
    assert_eq!(taken.unwrap(), [(2, 60)]);
    assert_eq!(plate, [100, 40, 60]);
}

#[test]
fn a_gain_that_another_need_forbids_is_no_gain() {
    let goods = [food(0, &[(IRON, 10)]), food(MILK, &[(C, 50)])];
    let foods = Foods::new(&goods).unwrap();
    let mut plate = vec![100, 0];
    let needs = needs(&[(IRON, 10), (C, 10)]);
    assert!(
        hungry_helpings(&foods, &needs, &mut plate, &[(1, 50)])
            .unwrap()
            .is_empty()
    );
    assert_eq!(plate, [100, 0]);
}

#[test]
fn the_helping_that_fills_most_of_what_is_short_comes_first() {
    // Three tenths of one need, against a fifth of each of two.
    let goods = [
        food(0, &[]),
        food(MILK, &[(C, 30)]),
        food(MILK, &[(1, 20), (IRON, 20)]),
    ];
    let foods = Foods::new(&goods).unwrap();
    let needs = needs(&[(C, 100), (1, 100), (IRON, 100)]);
    let mut plate = vec![1000, 0, 0];
    let taken = hungry_helpings(&foods, &needs, &mut plate, &[(1, 100), (2, 100)]);
    assert_eq!(taken.unwrap(), [(2, 100), (1, 100)]);
}

#[test]
fn the_least_gain_is_a_gain() {
    let goods = [food(0, &[]), food(MILK, &[(C, 1)])];
    let foods = Foods::new(&goods).unwrap();
    let mut plate = vec![1000, 0];
    let taken = hungry_helpings(&foods, &needs(&[(C, 1_000_000)]), &mut plate, &[(1, 1)]);
    assert_eq!(taken.unwrap(), [(1, 1)]);
}

#[test]
fn what_a_hungry_helping_won_is_kept() {
    let goods = [
        food(KEEPS[0], &[(C, 10)]),
        food(KEEPS[1], &[(C, 20)]),
        food(MILK, &[(C, 20)]),
        food(MILK, &[(C, 10)]),
    ];
    let foods = Foods::new(&goods).unwrap();
    let needs = needs(&[(C, 20)]);
    let mut plate = vec![50, 50, 0, 0];
    let taken = hungry_helpings(&foods, &needs, &mut plate, &[(2, 50)]).unwrap();
    assert_eq!(taken, [(2, 50)]);
    assert!(
        second_helpings(&foods, &needs, &mut plate, &[(3, 50)])
            .unwrap()
            .is_empty()
    );
    assert_eq!(plate, [0, 50, 50, 0]);
}

#[test]
fn hungry_helpings_are_taken_one_after_another() {
    let goods = [food(0, &[]), food(MILK, &[(C, 10)]), food(MILK, &[(C, 20)])];
    let foods = Foods::new(&goods).unwrap();
    let mut plate = vec![100, 0, 0];
    let taken = hungry_helpings(&foods, &needs(&[(C, 100)]), &mut plate, &[(1, 80), (2, 80)]);
    assert_eq!(taken.unwrap(), [(2, 80), (1, 20)]);
    assert_eq!(plate, [0, 20, 80]);
}

/// A plate of a hundred calories that keep and a helping of a hundred that do not, with these amounts of vitamin D and calcium in each,
/// where a hundred of either fills the fifth need. Returns what gives way.
fn fifth(kept: [u64; 2], fresh: [u64; 2], sun: i64) -> u64 {
    let of = |rate, [d, calcium]: [u64; 2]| food(rate, &[(VITAMIN_D, d), (CALCIUM, calcium)]);
    let foods = Foods::new(&[of(0, kept), of(MILK, fresh)]).unwrap();
    let mut plate = vec![100, 0];
    let needs = Needs {
        sun,
        ..needs(&[(VITAMIN_D, 100), (CALCIUM, 100)])
    };
    second_helpings(&foods, &needs, &mut plate, &[(1, 100)]).unwrap();
    100 - plate[0]
}

#[test]
fn calcium_or_vitamin_d_fills_the_fifth_need() {
    // Calcium is enough by itself, so that the home is not hungry.
    let goods = [
        food(0, &[(VITAMIN_D, 10), (CALCIUM, 100)]),
        food(MILK, &[(VITAMIN_D, 90)]),
    ];
    let foods = Foods::new(&goods).unwrap();
    let mut plate = vec![100, 0];
    let short = needs(&[(VITAMIN_D, 100), (CALCIUM, 100)]);
    assert!(
        hungry_helpings(&foods, &short, &mut plate, &[(1, 50)])
            .unwrap()
            .is_empty()
    );
    // The two change places: at the half neither fills more than nine tenths, and at the end one fills all.
    assert_eq!(fifth([60, 120], [120, 60], 0), 100);
    // One that never fills it: a third gives way, as far as the calcium holds.
    assert_eq!(fifth([60, 120], [90, 60], 0), 33);
    // The sun of summer is enough for any plate, and that of winter is not.
    assert_eq!(fifth([0, 120], [0, 60], 1_000_000), 100);
    assert_eq!(fifth([0, 120], [0, 60], 0), 33);
}

#[test]
fn a_home_too_large_for_the_machines_numbers_eats_the_same_plate() {
    let monks = Monastery::new();
    let [oats, barley, peas, milk] = monks.goods;
    let many = 1_000_000_000;
    let mut plate: Vec<_> = monks.plate.iter().map(|kcal| kcal * many).collect();
    let mut needs = Monastery::needs(10);
    needs.amounts = needs.amounts.map(|need| need * many);
    let portion = [(milk, 20_000 * many)];
    second_helpings(&monks.foods, &needs, &mut plate, &portion).unwrap();
    assert_eq!((plate[oats], plate[barley]), (0, 0));
    assert_eq!(plate[peas] / many, 1381);
}

#[test]
fn an_entry_takes_what_keeps_fewest_days_and_no_more_than_its_share() {
    // Milk, butter and cheese are one entry, barley another. The home has a little barley of its own.
    let rules = fixtures::shipped();
    let foods = Foods::new(&rules.goods).unwrap();
    let [milk, butter, cheese, barley] =
        ["cow_milk", "butter", "cow_cheese", "barley"].map(|id| fixtures::good(&rules, id));
    let mut dairy = vec![cheese, butter, milk];
    foods.order(&mut dairy);
    assert_eq!(dairy[0], milk);
    let diet = [(400, dairy.clone()), (600, vec![barley])]
        .map(|(weight, foods)| DietShare { weight, foods });
    let store = |rows: &[(usize, u64)]| {
        let mut store = vec![0; rules.goods.len()];
        for &(good, kcal) in rows {
            store[good] = kcal;
        }
        store
    };
    let own = store(&[(barley, 100)]);
    let farm = store(&[(milk, 300), (butter, 5000), (cheese, 5000), (barley, 9000)]);
    let plate = usual_plate(1000, &diet, &[own.clone(), farm]).unwrap();
    assert_eq!(
        (plate[milk], plate[dairy[1]], plate[barley]),
        (300, 100, 600)
    );
    // What the dairy lacks comes from the rest, and a home eats no more than there is.
    let farm = store(&[(milk, 300), (barley, 9000)]);
    let plate = usual_plate(1000, &diet, &[own.clone(), farm]).unwrap();
    assert_eq!((plate[milk], plate[barley]), (300, 700));
    assert_eq!(usual_plate(1000, &diet, &[own]).unwrap()[barley], 100);
}

/// A gap of `gap` calories on `plate`, with this at home that no entry has claimed, and this that the entries have left.
fn mended(
    goods: &[Good],
    needs: &Needs,
    plate: &[u64],
    gap: u64,
    unclaimed: &[u128],
    spare: &[u128],
) -> (Vec<u64>, Larder) {
    let foods = Foods::new(goods).unwrap();
    let mut mended = plate.to_vec();
    let mut larder = Larder {
        unclaimed: unclaimed.to_vec(),
        spare: spare.to_vec(),
    };
    let taken = mend_gap(&foods, needs, &mut mended, &mut larder, gap).unwrap();
    let added: Vec<_> = mended
        .iter()
        .zip(plate)
        .map(|(all, had)| all - had)
        .collect();
    assert_eq!(added.iter().sum::<u64>(), taken);
    assert!(taken <= gap);
    for good in 0..plate.len() {
        let left = larder.unclaimed[good] + larder.spare[good];
        assert_eq!(
            left + u128::from(added[good]),
            unclaimed[good] + spare[good]
        );
    }
    (added, larder)
}

#[test]
fn a_gap_goes_to_what_helps_as_far_as_the_need() {
    // A calorie of the second food has a hundredth of a unit of vitamin C, and there is much more of the first.
    let goods = [food(0, &[]), food(0, &[(C, 1)])];
    let there = [1_000_000, 500];
    let run = |need: u64, gap: u64| {
        mended(
            &goods,
            &needs(&[(C, need)]),
            &[100, 0],
            gap,
            &there,
            &[0, 0],
        )
        .0
    };
    assert_eq!(run(3, 1000), [0, 300]);
    assert_eq!(run(3, 200), [0, 200]);
    assert_eq!(run(30, 1000), [0, 500]);
    assert_eq!(run(0, 1000), [0, 0]);
    // Nothing at home has what is lacking.
    let needs = needs(&[(IRON, 3)]);
    assert_eq!(
        mended(&goods, &needs, &[100, 0], 1000, &there, &[0, 0]).0,
        [0, 0]
    );
}

#[test]
fn what_no_entry_has_claimed_goes_first() {
    let goods = [food(0, &[]), food(0, &[(C, 1)])];
    let needs = needs(&[(C, 1)]);
    let (added, larder) = mended(&goods, &needs, &[0, 0], 1000, &[70, 40], &[5, 500]);
    assert_eq!(added, [0, 100]);
    assert_eq!(
        (larder.unclaimed, larder.spare),
        (vec![70, 0], vec![5, 440])
    );
}

#[test]
fn foods_for_a_gap_go_by_worth_then_by_days_then_by_the_list() {
    let needs = needs(&[(C, 1000)]);
    let run = |goods: [Good; 3]| mended(&goods, &needs, &[0; 3], 150, &[100; 3], &[0; 3]).0;
    // The second has most of it.
    let of = |rate, c| food(rate, &[(C, c)]);
    assert_eq!(run([of(0, 1), of(0, 3), of(0, 2)]), [0, 100, 50]);
    // As much in each: the last keeps fewest days, and of the others the first is taken.
    assert_eq!(run([of(0, 1), of(0, 1), of(9544, 1)]), [50, 0, 100]);
    // A food that nothing more is needed of after the first is not taken.
    let few = one_unit();
    let goods = [of(0, 1), of(0, 2), of(0, 0)];
    assert_eq!(
        mended(&goods, &few, &[0; 3], 150, &[100; 3], &[0; 3]).0,
        [0, 50, 0]
    );
}

#[test]
fn calcium_and_vitamin_d_mend_one_need() {
    let goods = [
        food(0, &[(CALCIUM, 1)]),
        food(0, &[(VITAMIN_D, 2)]),
        food(0, &[(CALCIUM, 4), (VITAMIN_D, 1)]),
    ];
    let needs = needs(&[(CALCIUM, 10), (VITAMIN_D, 10)]);
    let one = |good: usize, needs: &Needs, plate: [u64; 3]| {
        let mut there = [0; 3];
        there[good] = 100_000;
        mended(&goods, needs, &plate, 5000, &there, &[0; 3]).0[good]
    };
    // Each by itself fills it, and the third by its calcium, of which it needs fewer calories.
    assert_eq!(
        [0, 1, 2].map(|good| one(good, &needs, [0; 3])),
        [1000, 500, 250]
    );
    // Half a sun leaves half the vitamin D. A whole one leaves nothing lacking.
    let sunny = |sun| Needs { sun, ..needs };
    assert_eq!(one(1, &sunny(500_000), [0; 3]), 250);
    assert_eq!(one(0, &sunny(1_000_000), [0; 3]), 0);
    // Calcium under its need, and enough vitamin D.
    assert_eq!(one(0, &needs, [100, 500, 0]), 0);
}

#[test]
fn the_fifth_need_gains_by_the_better_of_its_two_ways() {
    // Calcium at 80 hundredths, and vitamin D with the sun at 20.
    let goods = [food(0, &[(CALCIUM, 1)]), food(0, &[(VITAMIN_D, 1)])];
    let needs = Needs {
        sun: 200_000,
        ..needs(&[(CALCIUM, 10), (VITAMIN_D, 10)])
    };
    let foods = Foods::new(&goods).unwrap();
    let gain = |kcal| {
        mending(&foods, &needs, &[800, 0], 1, kcal)
            .unwrap()
            .map(|(taken, worth)| (taken, worth * ExactRatio::from(taken)))
    };
    assert_eq!(gain(300), None);
    assert_eq!(gain(700), Some((700, ExactRatio::from_unsigned(1, 10))));
    assert_eq!(gain(9000), Some((800, ExactRatio::from_unsigned(1, 5))));
}

fn one_unit() -> Needs {
    needs(&[(C, 1)])
}
