//! What two households open in one day of the year before from a farm they own together (CK-744).
use super::*;

const DAY: Date = Date {
    year: 767,
    month: 12,
    day: 1,
    hour: 12,
};

/// Households of `people` grown men who own one farm by `hands`, in this order. Only a home of `people` in the thousands salts much.
fn farm(rules: &Rules, households: &[(u64, u64)]) -> PlaceState {
    let mut place = fixture(rules, households.len());
    let farm = add_building(rules, &mut place, "farm", 1);
    place.dh_months.fill(0);
    for (pop, &(adults, hands)) in households.iter().enumerate() {
        people(&mut place, pop, adults, 0);
        crate::swap_tests::own(&mut place, farm, pop, hands);
    }
    place
}

/// The day's meal and its other passes; what each household opened of `good`, and the place after them.
fn day(rules: &Rules, place: PlaceState, good: usize) -> (Vec<u64>, PlaceState) {
    let mut case = Case::new(rules, place);
    let (mut draw, history) = case.draw(rules);
    history.meal(&mut draw, JUNE, &mut no_keeper).unwrap();
    history.passes(&mut draw, DAY, 0).unwrap();
    let opened = draw.consumed.iter().map(|row| row[good]).collect();
    (opened, case.place)
}

#[test]
fn ck744_a_farms_food_and_salt_are_opened_by_shares() {
    let mut rules = shipped();
    let (oats, salt) = (good(&rules, "oats"), good(&rules, "sea_salt"));
    // A person eats 50 units a day, and 1,000 people salt with 25 pounds.
    rules.goods[oats].kcal = 48;
    let run = |households: &[(u64, u64)], food: usize, stock: u64| {
        let mut place = farm(&rules, households);
        place.buildings[0].stock[food] = stock;
        day(&rules, place, food).0
    };
    assert_eq!(run(&[(1_000, 9), (1_000, 1)], oats, 1_000), [900, 100]);
    assert_eq!(run(&[(1_000, 1), (1_000, 9)], oats, 1_000), [100, 900]);
    assert_eq!(run(&[(1, 9), (10, 1)], oats, 1_000), [50, 500]);
    assert_eq!(run(&[(1_000, 9), (1_000, 1)], salt, 10), [9, 1]);
}

#[test]
fn ck744_the_need_burns_a_farms_wood_by_shares_and_comfort_none_of_it() {
    let mut rules = shipped();
    let wood = good(&rules, "hardwood");
    let kind = pop_type_mut(&mut rules, "peasant");
    // A load gives 1,000, so A's hundred need 50 loads a day.
    kind.fuel_need_milli_day = 500;
    kind.fuel_heat_micro_per_degree_day = 1_000;
    rules.comfort_heat_pm = 1_000;
    let mut place = farm(&rules, &[(100, 9), (1_000, 1)]);
    place.dh_months[0] = 100 * 365 * 240_000;
    let comfort = crate::fuel::comfort_target(&rules, &place, &place.pops[0]).unwrap() / 365;
    assert!(comfort > 100_000, "more than all the wood there is");
    // The other home needs 20 loads. An extra fire opens nothing at the farm (CK-757).
    for (stock, expected) in [(50, [45, 5]), (100, [50, 20])] {
        let mut place = place.clone();
        place.buildings[0].stock[wood] = stock;
        let (opened, place) = day(&rules, place, wood);
        assert_eq!(opened, expected);
        let left = stock - expected.iter().sum::<u64>();
        assert_eq!(place.buildings[0].stock[wood], left);
    }
}

#[test]
fn ck744_clothes_are_fetched_by_shares_and_then_worn() {
    let mut rules = shipped();
    let cloth = good(&rules, "linen");
    for good in &mut rules.goods {
        good.clothing_person_days = 0;
        good.pop_limit_milli = 1_000_000_000;
        good.volume_ml = 1;
    }
    rules.goods[cloth].clothing_person_days = 1;
    let run = |b_first: bool| {
        let (a, b) = if b_first { (1, 0) } else { (0, 1) };
        let mut households = [(1, 9); 2];
        households[b].1 = 1;
        let mut place = farm(&rules, &households);
        for pop in &mut place.pops {
            pop.cells.men.adults = 1;
        }
        place.pops[a].stock[cloth] = 365;
        place.pops[b].stock[cloth] = 1;
        place.buildings[0].stock[cloth] = 400;
        let (opened, place) = day(&rules, place, cloth);
        assert_eq!(opened[b], 1);
        (place.pops[b].stock[cloth], place.buildings[0].stock[cloth])
    };
    assert_eq!(run(true), (40, 360));
    assert_eq!(run(false), (364, 36));
}
