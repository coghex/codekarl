//! CK-799: a home short of a nutrient orders and pays for the food that has it before the rest.

use super::*;
use crate::{
    TasteSnapshot, culture_goods::CultureGood, fixtures::food_lots::farm, food_energy::FULL_STORE,
    food_lots::HomeFood,
};

/// One home of a thousand people at 53 degrees north, whose culture knows every good.
struct Home {
    rules: Rules,
    place: PlaceState,
    known: Vec<CultureGood>,
    present: Vec<bool>,
    latitude_e4: Option<i32>,
}

impl Home {
    /// Holds oats for this many days.
    fn with_oats_for(days: u64) -> Self {
        Self::of(1, days)
    }

    /// So many homes, each with oats for this many days. The first is the one asked about.
    fn of(homes: usize, days: u64) -> Self {
        let rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, homes);
        let burn = crate::food_energy::household_burn(&rules, &place, 0)
            .unwrap()
            .total;
        let oats = crate::fixtures::good(&rules, "oats");
        for pop in &mut place.pops {
            pop.stock[oats] = (burn * days).div_ceil(rules.goods[oats].kcal);
        }
        let known = CultureGood {
            known: true,
            factor_pm: 1000,
            used_year: 0,
            wanted_year: 0,
            arrival: None,
            comparison: None,
            skipped_year: None,
        };
        Self {
            known: vec![known; rules.goods.len()],
            present: vec![true; rules.goods.len()],
            latitude_e4: Some(530_000),
            rules,
            place,
        }
    }

    fn short_of(mut self, store: usize) -> Self {
        self.place.pops[0].consumption.nutrients.units[store] = FULL_STORE / 2;
        self
    }

    fn good(&self, id: &str) -> usize {
        crate::fixtures::good(&self.rules, id)
    }

    fn holds(mut self, id: &str, units: u64) -> Self {
        let good = self.good(id);
        self.place.pops[0].stock[good] = units;
        self
    }

    fn read<T>(&self, read: impl FnOnce(&TasteSnapshot<'_>) -> T) -> T {
        let culture = self.place.pops[0].culture.clone();
        read(&TasteSnapshot {
            cultures: &BTreeMap::from([(culture, self.known.clone())]),
            present: &self.present,
            latitude_e4: self.latitude_e4,
        })
    }

    fn food(&self) -> HomeFood {
        let prices = &self.place.prices_milli;
        self.read(|taste| {
            let food =
                crate::food_lots::PlaceFood::now(&self.rules, &self.place, prices, Some(taste));
            food.unwrap().home(0).unwrap().clone()
        })
    }

    fn rows(&self) -> Vec<Want> {
        let prices = &self.place.prices_milli;
        let mut rows = self
            .read(|taste| {
                orders_with_views(
                    &self.rules,
                    &self.place,
                    &self.place,
                    prices,
                    Some(taste),
                    None,
                )
            })
            .unwrap()
            .0;
        rows.swap_remove(0)
    }

    /// Every home's diet asks for oats and nothing else, and they may hold any number of them.
    fn eating_oats(mut self) -> Self {
        let oats = self.good("oats");
        self.rules.goods[oats].pop_limit_milli = u32::MAX.into();
        let diet = BTreeMap::from([("oats".to_owned(), 1000)]);
        for pop in &self.place.pops {
            let diets = &mut self.rules.diet_profiles;
            diets.insert(pop.kind.clone(), diet.clone());
        }
        self
    }

    /// Its culture has never eaten this, and may try it.
    fn trying(mut self, id: &str) -> Self {
        let good = self.good(id);
        self.known[good].known = false;
        self
    }

    /// The calories of all that it means to have.
    fn planned(&self) -> u128 {
        let goods = self.rules.goods.iter().zip(self.food().targets);
        goods
            .map(|(good, units)| units * u128::from(good.kcal))
            .sum()
    }

    fn bids(&self) -> Vec<u128> {
        let orders = self.read(|taste| {
            crate::daily_market_orders_with_taste(&self.rules, &self.place, Some(taste))
        });
        orders.unwrap().buy_units
    }

    fn offers(&self) -> Vec<u128> {
        let orders = self.read(|taste| {
            crate::daily_market_orders_with_taste(&self.rules, &self.place, Some(taste))
        });
        orders.unwrap().sell_units
    }

    /// The same home where nobody asks what a body lacks.
    fn as_before(&self) -> Self {
        Self {
            rules: self.rules.clone(),
            place: self.place.clone(),
            known: self.known.clone(),
            present: self.present.clone(),
            latitude_e4: None,
        }
    }

    fn assert_as_before(&self) {
        let before = self.as_before();
        assert_eq!(self.food(), before.food());
        assert_eq!(self.rows(), before.rows());
        assert_eq!(self.offers(), before.offers());
    }
}

const VITAMIN_C: usize = 0;
const IODINE: usize = 3;

#[test]
fn a_home_with_nothing_lacking_orders_as_before() {
    Home::with_oats_for(40).assert_as_before();
    // Its body is short, but it has what it needs for the whole plan.
    let stocked = Home::with_oats_for(40).short_of(VITAMIN_C);
    let limit = stocked.rules.goods[stocked.good("vegetables")].pop_limit_milli;
    stocked.holds("vegetables", limit).assert_as_before();
}

#[test]
fn a_home_short_of_a_nutrient_has_the_mend_on_top_of_what_it_holds() {
    let home = Home::with_oats_for(40).short_of(VITAMIN_C);
    let vegetables = home.good("vegetables");
    let food = home.food();
    assert!(home.as_before().food().mends.is_empty());
    assert_eq!(food.mends[0].good, vegetables);
    let first = food.mends[0].units;
    assert!(first > 0 && food.targets[vegetables] >= first);

    let held = home.holds("vegetables", 100);
    let food = held.food();
    let mend = food.mends.iter().find(|mend| mend.good == vegetables);
    assert!(food.targets[vegetables] >= 100 + mend.unwrap().units);
    assert_eq!(held.offers()[vegetables], 0);
}

#[test]
fn a_home_short_of_food_orders_as_before() {
    Home::with_oats_for(19)
        .short_of(VITAMIN_C)
        .assert_as_before();
    let enough = Home::with_oats_for(20).short_of(VITAMIN_C);
    assert!(!enough.food().mends.is_empty());
}

#[test]
fn only_food_that_is_known_and_present_mends() {
    let vegetables = Home::with_oats_for(40).good("vegetables");
    let mends = |home: &Home| {
        let mends = home.food().mends;
        mends.iter().any(|mend| mend.good == vegetables)
    };
    let mut unknown = Home::with_oats_for(40).short_of(VITAMIN_C);
    assert!(mends(&unknown));
    unknown.known[vegetables].known = false;
    assert!(!mends(&unknown));
    let mut absent = Home::with_oats_for(40).short_of(VITAMIN_C);
    absent.present[vegetables] = false;
    assert!(!mends(&absent));
}

#[test]
fn a_home_with_grain_and_no_fish_does_not_swap_grain_for_grain() {
    // Grain has iodine, but never enough for its calories.
    let mut home = Home::with_oats_for(60)
        .eating_oats()
        .short_of(IODINE)
        .holds("barley", 20);
    let grain = [home.good("oats"), home.good("barley")];
    for good in 0..home.present.len() {
        let there = grain.contains(&good);
        home.present[good] = there;
        home.known[good].known = there;
    }
    assert!(home.food().mends.is_empty());
    assert!(home.offers()[grain[1]] > 0);
    home.assert_as_before();
}

#[test]
fn a_home_sells_none_of_what_it_buys_first_that_day() {
    // Seaweed and cured fish are no part of its diet, and both have iodine. Seaweed has more for its price, and is enough.
    let mut home = Home::with_oats_for(40)
        .eating_oats()
        .short_of(IODINE)
        .holds("seaweed", 10)
        .holds("cured_fish", 1);
    let [seaweed, fish] = ["seaweed", "cured_fish"].map(|id| home.good(id));
    farm(&home.rules, &mut home.place, &[(0, 1)], seaweed, 5);
    let ordinary = home.as_before().offers();
    assert_eq!((ordinary[seaweed], ordinary[fish]), (15, 1));
    let mends = home.food().mends;
    assert!(mends.iter().any(|mend| mend.good == seaweed));
    assert!(mends.iter().all(|mend| mend.good != fish));
    let offers = home.offers();
    assert_eq!((offers[seaweed], offers[fish]), (0, 1));
}

#[test]
fn each_owner_of_a_barn_keeps_or_sells_its_own_part() {
    let mut home = Home::of(2, 40).eating_oats().short_of(VITAMIN_C);
    let vegetables = home.good("vegetables");
    farm(
        &home.rules,
        &mut home.place,
        &[(0, 1), (1, 1)],
        vegetables,
        2,
    );
    assert_eq!(home.as_before().offers()[vegetables], 2);
    // The price step.
    assert_eq!(home.offers()[vegetables], 1);
    // The exchange.
    let surplus = home.read(|taste| {
        let locks = crate::contracts::PlaceEstateLocks::default();
        swap::PlaceMarketSnapshot::new(&home.rules, &home.place, Some(taste), &locks)
            .unwrap()
            .households()
            .iter()
            .map(|market| market.surplus[vegetables])
            .collect::<Vec<_>>()
    });
    assert_eq!(surplus, [0, 1]);
}

#[test]
fn the_rows_say_what_is_bought_first() {
    let home = Home::with_oats_for(40).short_of(VITAMIN_C);
    let vegetables = home.good("vegetables");
    let food = home.food();
    let units = |row_of: &dyn Fn(&Want) -> bool| {
        let rows = home.rows();
        rows.iter()
            .filter(|row| row_of(row))
            .map(|row| row.units)
            .sum::<u128>()
    };
    let first = units(
        &|row| matches!(row.destination, Destination::Mend { good, .. } if good == vegetables),
    );
    let near = units(&|row| row.tier == 0 && row.destination == Destination::Household(vegetables));
    let all = units(&|row| match row.destination {
        Destination::Household(good) | Destination::Mend { good, .. } => {
            good == vegetables && row.tier < NEED_TIERS
        }
        _ => false,
    });
    assert_eq!(all, food.targets[vegetables]);
    assert_eq!(first, food.mends[0].units.saturating_sub(near));
    assert!(home.rows().iter().all(|row| {
        !matches!(row.destination, Destination::Mend { .. }) || row.tier == NEED_TIERS - 1
    }));
}

#[test]
#[expect(
    clippy::large_stack_arrays,
    reason = "two homes with all their rules, in a test"
)]
fn a_home_that_tries_a_food_mends_as_others_do() {
    let plain = Home::with_oats_for(40).short_of(VITAMIN_C);
    let trying = Home::with_oats_for(40).short_of(VITAMIN_C).trying("barley");
    assert_ne!(plain.as_before().food(), trying.as_before().food());
    assert_eq!(plain.food().mends, trying.food().mends);
    for home in [plain, trying] {
        let vegetables = home.good("vegetables");
        let first = home.food().mends[0].units;
        let without = home.as_before();
        // The diet's own order of the food comes on top, and is no greater than before.
        let (all, before) = (
            home.food().targets[vegetables],
            without.food().targets[vegetables],
        );
        assert!(
            first < all && all <= first + before,
            "{first} {all} {before}"
        );
        // The one order at the market has both.
        let rows = home.rows();
        let paid = rows.iter().filter(|row| match row.destination {
            Destination::Household(good) | Destination::Mend { good, .. } => good == vegetables,
            _ => false,
        });
        assert_eq!(home.bids()[vegetables], paid.map(|row| row.funded).sum());
    }
}

#[test]
fn a_mend_leaves_the_calories_of_the_plan_as_they_are() {
    let home = Home::with_oats_for(40).eating_oats().short_of(VITAMIN_C);
    let today = home.as_before().planned();
    let food = home.food();
    // Whole units round up: one of oats today, and one now.
    let oats = u128::from(home.rules.goods[home.good("oats")].kcal);
    assert!(home.planned().abs_diff(today) <= oats);
    let first = food.mends.iter().map(|mend| {
        let kcal = home.rules.goods[mend.good].kcal;
        mend.units * u128::from(kcal)
    });
    assert!(first.sum::<u128>() > oats);
}

#[test]
fn a_near_need_of_oats_comes_before_the_mends() {
    let mut home = Home::with_oats_for(25).short_of(VITAMIN_C);
    let (oats, barley) = (home.good("oats"), home.good("barley"));
    let stock = &mut home.place.pops[0].stock;
    stock[barley] = stock[oats] * home.rules.goods[oats].kcal / home.rules.goods[barley].kcal;
    stock[oats] = 0;
    let rows = home.rows();
    let near = rows
        .iter()
        .position(|row| row.tier == 0 && row.destination == Destination::Household(oats));
    let near = near.unwrap();
    let mended = rows
        .iter()
        .any(|row| matches!(row.destination, Destination::Mend { .. }));
    assert!(mended);
    // With money for the near needs alone, nothing is left for a mend.
    let budget = rows
        .iter()
        .filter(|row| row.tier == 0)
        .map(|row| row.value)
        .sum();
    let paid = funded(&rows, budget);
    assert_eq!(paid[near].0, rows[near].units);
    for (row, paid) in rows.iter().zip(paid) {
        assert_eq!(paid.1 > 0, row.tier == 0 && row.value > 0);
    }
}

fn want(tier: usize, units: u128, value: u128, destination: Destination) -> Want {
    Want {
        tier,
        units,
        value,
        funded: 0,
        funded_value: 0,
        destination,
    }
}

fn mend(good: usize, rank: usize) -> Destination {
    Destination::Mend { good, rank }
}

fn funded(rows: &[Want], budget: u128) -> Vec<(u128, u128)> {
    let mut rows = rows.to_vec();
    fund(&mut rows, budget).unwrap();
    rows.iter()
        .map(|row| (row.funded, row.funded_value))
        .collect()
}

#[test]
fn a_poor_home_buys_the_first_mend_whole() {
    let (cheap, dear) = (want(1, 1, 40, mend(0, 0)), want(1, 1, 90, mend(1, 1)));
    let oats = want(1, 10, 100, Destination::Household(2));
    assert_eq!(funded(&[cheap, dear, oats], 40), [(1, 40), (0, 0), (0, 0)]);
    // The dear one first: 40 does not pay for it, and goes on to the next.
    let (dear, cheap) = (want(1, 1, 90, mend(1, 0)), want(1, 1, 40, mend(0, 1)));
    assert_eq!(funded(&[dear, cheap, oats], 40), [(0, 0), (1, 40), (0, 0)]);
    // What is left after them goes to the rest of the step.
    assert_eq!(
        funded(&[dear, cheap, oats], 180),
        [(1, 90), (1, 40), (5, 50)]
    );
}

#[test]
fn equal_mends_share_in_proportion() {
    let rows = [want(1, 6, 60, mend(0, 0)), want(1, 3, 30, mend(1, 0))];
    assert_eq!(funded(&rows, 60), [(4, 40), (2, 20)]);
}

#[test]
fn the_near_needs_are_paid_before_the_mends() {
    let rows = [
        want(1, 4, 40, mend(0, 0)),
        want(0, 5, 50, Destination::Household(1)),
        want(0, 50, 50, Destination::Fuel),
        want(0, 50, 50, Destination::Clothing),
    ];
    assert_eq!(funded(&rows, 170), [(2, 20), (5, 50), (50, 50), (50, 50)]);
}

#[test]
fn a_mend_that_nobody_sells_passes_its_money_to_the_next() {
    let rows = [
        want(1, 4, 40, mend(0, 0)),
        want(1, 4, 40, mend(1, 1)),
        want(1, 4, 40, Destination::Household(2)),
    ];
    let mut rows = rows.to_vec();
    fund(&mut rows, 60).unwrap();
    fund_again(
        &mut rows,
        60,
        false,
        &Fewer::default(),
        &[],
        |destination| destination != mend(0, 0),
    )
    .unwrap();
    let paid = rows.iter().map(|row| row.funded).collect::<Vec<_>>();
    // The first keeps its row for the report.
    assert_eq!(paid, [4, 4, 2]);
}

#[test]
fn a_trade_counts_against_the_mend_before_the_rest_of_the_food() {
    let mut rows = vec![
        want(1, 3, 30, mend(0, 0)),
        want(1, 5, 50, Destination::Household(0)),
    ];
    fund(&mut rows, 80).unwrap();
    let supplies = Supplies::default();
    let bought = |units| {
        let route = route(&rows, 0, supplies, 10, units, 100, false, 0, |_| 0).unwrap();
        let left = route.rows.iter().map(|row| row.funded).collect::<Vec<_>>();
        (route.units, left)
    };
    assert_eq!(bought(2), (2, vec![1, 5]));
    assert_eq!(bought(4), (4, vec![0, 4]));
}
