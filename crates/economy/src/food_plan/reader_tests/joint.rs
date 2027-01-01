//! Nothing leaves a stock with several owners that one of them would miss when it is divided again (CK-895).

use super::*;
use crate::food_lots::FoodLots;

/// Homes with a farm of these shares and so many bushels, six days before the harvest is over. The first home has other food for a year.
fn farm_of(shares: [u16; 2], bushels: u64) -> (Case, usize) {
    let mut case = case(2, 9, 25);
    let farm = crate::swap_tests::add_building(&case.rules, &mut case.place, "farm", 1);
    for (pop, share) in shares.into_iter().enumerate() {
        crate::swap_tests::own(&mut case.place, farm, pop, share.into());
    }
    case.place.buildings[farm].stock[case.oats] = bushels;
    case.feed(0, 400);
    (case, farm)
}

/// Leaves a home of one grown man who is away, so that nobody eats there.
pub(crate) fn nobody_home(case: &mut Case, pop: usize) {
    let mut cells = crate::population::Population::default();
    cells.men.adults = 1;
    case.place.pops[pop].cells = cells;
    let row = crate::away::AwayRow {
        building: None,
        job: None,
        sex: crate::population::Sex::Man,
        count: 1,
        flagged: 0,
        disease: BTreeMap::new(),
        conditions: BTreeMap::new(),
        plague: [1, 0, 0, 0],
    };
    case.place
        .trade
        .staged_away
        .push(crate::trade_data::expedition::Group {
            pop: u32::try_from(pop).unwrap(),
            count: 1,
            by_building: Vec::new(),
            rows: vec![row],
            paid: Vec::new(),
        });
    let burn = crate::food_energy::household_burn(&case.rules, &case.place, pop);
    assert_eq!(burn.unwrap().total, 0);
}

fn lots(case: &Case) -> FoodLots {
    FoodLots::divide(&case.rules, &case.place, &case.place.prices_milli).unwrap()
}

/// What the second home's own plan keeps in the farm.
fn needs(case: &Case, farm: usize) -> u64 {
    let plan = HomePlan::of(&case.rules, &case.place, 1, Some(&lots(case)), None).unwrap();
    let rows = plan.unwrap().grain().unwrap();
    let at = |row: &&crate::food_plan::UsableGrain| row.source.at == GrainPlace::Share(farm);
    rows.iter().find(at).map_or(0, |row| row.own_food_only)
}

#[test]
fn ck895_sales_and_loads_leave_the_other_owner_its_grain_at_the_next_division() {
    for shares in [[1, 1], [3, 1], [1, 3]] {
        for bushels in [7, 12, 13, 25, 60] {
            let (case, farm) = farm_of(shares, bushels);
            let (rules, oats) = (&case.rules, case.oats);
            let before = needs(&case, farm);
            let prices = case.place.prices_milli.clone();
            let food = PlaceFood::now(rules, &case.place, &prices, None).unwrap();
            // What both may sell may go at once.
            let sold: u64 = (0..2).map(|pop| food.spare(farm, pop, oats)).sum();
            let mut after = Case {
                rules: rules.clone(),
                place: case.place.clone(),
                ..case
            };
            after.place.buildings[farm].stock[oats] -= sold;
            assert_eq!(needs(&after, farm), before, "{shares:?} {bushels} {sold}");
            // A job of the first home loads no more than its part of that, and the next one finds nothing that the other owner needs.
            let mut loaded = Case {
                rules: rules.clone(),
                place: case.place.clone(),
                ..case
            };
            for _ in 0..2 {
                waits(rules, &mut loaded.place, oats, 100);
                trade::take_waiting(rules, &mut loaded.place, &prices).unwrap();
                assert_eq!(needs(&loaded, farm), before, "{shares:?} {bushels}");
            }
            let taken: u64 = loaded
                .place
                .trade
                .jobs
                .iter()
                .map(|job| job.stock[oats])
                .sum();
            assert_eq!(bushels - taken, loaded.place.buildings[farm].stock[oats]);
            assert!(taken >= food.spare(farm, 0, oats));
        }
    }
}

#[test]
fn ck895_a_sole_owner_and_its_own_store_know_no_such_bound() {
    let (mut case, farm) = farm_of([1, 0], 12);
    case.place.pops[0].stock[case.oats] = 9;
    let locks = PlaceEstateLocks::default();
    let kept = kept_at(&case.rules, &case.place, 0, &locks).unwrap();
    assert_eq!(kept.of(case.oats, false), 0);
    let (mut case, farm_of_two) = farm_of([1, 1], 12);
    assert_eq!(farm, farm_of_two);
    case.place.pops[0].stock[case.oats] = 9;
    let kept = kept_at(&case.rules, &case.place, 0, &locks).unwrap();
    assert_eq!(kept.at(GrainPlace::Share(farm), case.oats), 6);
    assert_eq!(kept.at(STORE, case.oats), 0);
}

#[test]
fn ck895_flour_that_is_promised_keeps_its_grain_while_nobody_is_at_home() {
    let (mut case, farm) = farm_of([1, 1], 12);
    case.feed(1, 400);
    let mut bags = case.bags(3, &[(GrainPlace::Share(farm), 20)]);
    bags.pop = 1;
    bags.grain[0].source.pop = 1;
    assert_eq!(case.accept(&[bags], &[]).unwrap()[0].bags, 20);
    let locks = PlaceEstateLocks::default();
    let may = |case: &Case, pop| {
        let kept = kept_at(&case.rules, &case.place, pop, &locks).unwrap();
        6 - kept.at(GrainPlace::Share(farm), case.oats)
    };
    // Four bushels are for the mill, so eight have to stay, and each owner keeps half of them.
    assert_eq!([may(&case, 0), may(&case, 1)], [2, 2]);
    // All the grown people leave, and the home has no one else.
    nobody_home(&mut case, 1);
    assert_eq!([may(&case, 0), may(&case, 1)], [2, 2]);
}
