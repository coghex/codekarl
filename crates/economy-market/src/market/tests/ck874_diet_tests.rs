//! CK-874 at the noon market: a class of a diet is bought by the price of its calories, as far as each food is on offer.

use super::*;
use crate::budget::{Destination, Want};
use crate::culture_goods::CultureGood;
use crate::fixtures::{place, rules, set_price};
use crate::food_energy::FULL_STORE;
use crate::swap_tests::{capacity, small};
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::spare;
use ck_economy_consumption::fixtures::{settle_the_rest, target};

const A: &str = "oats";
const B: &str = "barley";
const CLASS: &str = "gruel";
/// What a unit of either food holds, more than a unit of apples does.
const KCAL: u64 = 60_000;

/// A place whose peasants eat a class of two foods, A for 4 and B for 5, and lack five units of A in all. They like B twice as well.
struct Noon {
    rules: Rules,
    place: PlaceState,
    cultures: BTreeMap<String, Vec<CultureGood>>,
    latitude_e4: Option<i32>,
}

fn noon() -> Noon {
    let mut rules = rules();
    let [a, b, herbs] = [A, B, "herbs"].map(|id| good(&rules, id));
    rules.goods[herbs].base_price = 1;
    for (good, price) in [(a, 4), (b, 5)] {
        let item = &mut rules.goods[good];
        item.tags.push(CLASS.to_owned());
        item.base_price = price;
        item.kcal = KCAL;
        item.volume_ml = 100;
        item.spoil_ppm = 0;
        item.pop_limit_milli = 1_000_000_000;
    }
    let diet = BTreeMap::from([(CLASS.to_owned(), 1000)]);
    rules.diet_profiles.insert("peasant".to_owned(), diet);
    // The sellers eat neither.
    for kind in ["clergy", "labourer"] {
        let diet = BTreeMap::from([("honey".to_owned(), 1000)]);
        rules.diet_profiles.insert(kind.to_owned(), diet);
    }
    let mut place = place(&rules, 3);
    small(&mut place, 5);
    place.pops[PEASANT].consumption.status_pm = 1000;
    for (id, price) in [(A, 4), (B, 5), ("herbs", 1)] {
        set_price(&rules, &mut place, id, price);
    }
    for pop in [PEASANT, CLERGY, THIRD] {
        capacity(&mut rules, &mut place, pop, 1_000_000_000);
    }
    settle_the_rest(&rules, &mut place, &[]);
    let known = CultureGood {
        known: true,
        factor_pm: 1000,
        used_year: 0,
        wanted_year: 0,
        arrival: None,
        comparison: None,
        skipped_year: None,
    };
    let mut culture = vec![known; rules.goods.len()];
    culture[b].factor_pm = 2000;
    let all = target(&rules, &place, PEASANT, A) + target(&rules, &place, PEASANT, B);
    place.pops[PEASANT].stock[a] = all - 5;
    place.pops[PEASANT].stock[b] = 0;
    spare(&rules, &mut place, PEASANT, "herbs", 500);
    for seller in [CLERGY, THIRD] {
        place.pops[seller].consumption.status_pm = 0;
        place.pops[seller].stock[herbs] = 0;
    }
    let cultures = BTreeMap::from([(place.pops[PEASANT].culture.clone(), culture)]);
    Noon {
        rules,
        place,
        cultures,
        latitude_e4: None,
    }
}

impl Noon {
    /// The units that the peasants ask for of A, B and apples before and after the sharing by what is on offer, and what they get.
    fn sold(&self, offers: &[(&str, u64)]) -> [[u128; 3]; 3] {
        let goods = [A, B, "apples"].map(|id| good(&self.rules, id));
        let mut place = self.place.clone();
        for &(id, units) in offers {
            // Neither seller wants the pay for everything.
            let seller = if id == "apples" { THIRD } else { CLERGY };
            spare(&self.rules, &mut place, seller, id, units);
        }
        let taste = TasteSnapshot {
            cultures: &self.cultures,
            present: &vec![true; self.rules.goods.len()],
            latitude_e4: self.latitude_e4,
        };
        let day = PlaceDay::new_with_locks(
            &self.rules,
            &place,
            &place.prices_milli,
            Vec::new(),
            Some(&taste),
            PlaceEstateLocks::default(),
            None,
        )
        .unwrap();
        let held = goods.map(|good| place.pops[PEASANT].stock[good]);
        let joined = vec![vec![false]];
        let mut group = GroupMarket::new(&self.rules, 0, &[0], vec![place], vec![day], joined);
        let asked = |group: &GroupMarket<'_>| {
            let rows: &[Want] = &group.days[0].book.funded.as_ref().unwrap()[PEASANT];
            goods.map(|good| {
                let of = |row: &&Want| match row.destination {
                    Destination::Household(food) | Destination::Mend { good: food, .. } => {
                        food == good && row.tier < 2
                    }
                    _ => false,
                };
                rows.iter().filter(of).map(|row| row.units).sum::<u128>()
            })
        };
        let first = asked(&group);
        group.share_out_again().unwrap();
        let second = asked(&group);
        group.run().unwrap();
        let mut bought = goods.map(|good| group.places[0].pops[PEASANT].stock[good]);
        for (bought, held) in bought.iter_mut().zip(held) {
            *bought -= held;
        }
        [first, second, bought.map(u128::from)]
    }
}

#[test]
fn ck874_the_cheap_food_is_bought_as_far_as_it_goes_and_then_the_next() {
    let noon = noon();
    let first = [5, 0, 0];
    for (offers, second, bought) in [
        (&[(A, 9), (B, 9)][..], first, first),
        (&[(A, 2), (B, 9)], [2, 3, 0], [2, 3, 0]),
        (&[(B, 9)], [0, 5, 0], [0, 5, 0]),
        (&[(A, 1), (B, 1)], [1, 1, 0], [1, 1, 0]),
        // The wish stays where there is nothing to buy.
        (&[], first, [0; 3]),
    ] {
        assert_eq!(noon.sold(offers), [first, second, bought], "{offers:?}");
    }
}

/// The people have all the B that they may take. That somebody sells more of it changes nothing for the A that they lack.
#[test]
fn ck874_a_food_that_the_people_may_not_take_is_no_offer_to_them() {
    let mut noon = noon();
    let b = good(&noon.rules, B);
    let a = good(&noon.rules, A);
    let all =
        target(&noon.rules, &noon.place, PEASANT, A) + target(&noon.rules, &noon.place, PEASANT, B);
    // One each.
    noon.rules.goods[b].pop_limit_milli = 1000;
    let held = noon.place.pops[PEASANT].workers;
    noon.place.pops[PEASANT].stock[b] = held;
    noon.place.pops[PEASANT].stock[a] = all - held - 5;
    let first = [5, 0, 0];
    for offers in [&[][..], &[(B, 1)]] {
        assert_eq!(noon.sold(offers), [first, first, [0; 3]], "{offers:?}");
    }
    assert_eq!(noon.sold(&[(A, 2), (B, 1)]), [first, [2, 0, 0], [2, 0, 0]]);
}

/// What mends the body is changed for a food on offer (CK-834), and the class is ordered again beside it, once.
#[test]
fn ck874_a_class_is_ordered_again_beside_another_mend() {
    let mut noon = noon();
    // With upfront interleaved posting, CLERGY buys herbs in round 1 up to its funded herbs
    // demand (previously capped at 53 by 2 oats + 9 barley). Keep PEASANT's 5-person fixture
    // unchanged while giving CLERGY 15 workers and 20 barley spare so it still wants herbs
    // enough to clear the entire re-ordered [2 oats, class - 2 barley, 1 apples] basket.
    noon.place.pops[CLERGY].workers = 15;
    noon.place.pops[CLERGY].cells.men.adults = 15;
    settle_the_rest(&noon.rules, &mut noon.place, &[]);
    let [a, b, herbs] = [A, B, "herbs"].map(|id| good(&noon.rules, id));
    let all =
        target(&noon.rules, &noon.place, PEASANT, A) + target(&noon.rules, &noon.place, PEASANT, B);
    noon.place.pops[PEASANT].stock[a] = all - 5;
    noon.place.pops[PEASANT].stock[b] = 0;
    spare(&noon.rules, &mut noon.place, PEASANT, "herbs", 500);
    noon.place.pops[CLERGY].stock[herbs] = 0;
    noon.place.pops[THIRD].stock[herbs] = 0;
    noon.latitude_e4 = Some(530_000);
    noon.place.pops[PEASANT].consumption.nutrients.units[0] = FULL_STORE / 2;
    let [first, second, bought] = noon.sold(&[(A, 2), (B, 20), ("apples", 1)]);
    assert_eq!(first[1], 0, "the first list has none of the dearer food");
    let apples = u128::from(noon.rules.goods[good(&noon.rules, "apples")].kcal);

    let class = (5 * u128::from(KCAL) - apples).div_ceil(KCAL.into());
    assert_eq!(second, [2, class - 2, 1]);
    assert_eq!(bought, second);
}
