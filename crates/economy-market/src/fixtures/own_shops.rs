//! Workshops that one household owns, for the tests of what owners supply to their own buildings (CK-658, CK-712).

#![expect(
    clippy::unwrap_used,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use std::collections::BTreeMap;

use ck_economy::fixtures::{PEASANT, add_building, good, place, rules};
use ck_economy_consumption::fixtures::settle_the_rest;

use crate::{PlaceState, Rules, market::OwnSupplyLimits};

/// A one-level workshop nobody works in.
pub fn wright(rules: &Rules, place: &mut PlaceState) -> usize {
    let building =
        ck_economy::craft_workshop(rules, place.pops.len(), "wright", 1, Some("gaelic".into()))
            .unwrap();
    place.buildings.push(building);
    for pop in &mut place.pops {
        pop.employment.push(ck_economy::Employment::default());
    }
    place.buildings.len() - 1
}

pub fn owned(rules: &Rules, place: &mut PlaceState, kind: &str, units: u32, pop: usize) -> usize {
    let building = if kind == "wright" {
        wright(rules, place)
    } else {
        add_building(rules, place, kind, units)
    };
    place.buildings[building].opening_owner = Some(u32::try_from(pop).unwrap());
    building
}

pub fn want(rules: &Rules, place: &PlaceState, building: usize, good: usize) -> u64 {
    let mut view = place.clone();
    ck_economy_production::internal::testing::building_plan(
        rules,
        place,
        &mut view,
        building,
        &place.prices_milli,
    )
    .unwrap()
    .unwrap()
    .wants[good]
}

/// A one-level workshop of a household that lacks nothing for its repairs or a year's work.
pub fn full_shop(rules: &Rules, place: &mut PlaceState, kind: &str, pop: Option<usize>) -> usize {
    let mut building =
        ck_economy::craft_workshop(rules, place.pops.len(), kind, 1, Some("gaelic".into()))
            .unwrap();
    building.opening_owner = pop.map(|pop| u32::try_from(pop).unwrap());
    place.buildings.push(building);
    for pop in &mut place.pops {
        pop.employment.push(ck_economy::Employment::default());
    }
    let shop = place.buildings.len() - 1;
    fill(rules, place, shop);
    shop
}

pub fn fill(rules: &Rules, place: &mut PlaceState, building: usize) {
    for _ in 0..8 {
        for good in 0..rules.goods.len() {
            place.buildings[building].stock[good] += want(rules, place, building, good);
        }
    }
}

/// What a workshop's repairs and month still take of a good.
pub fn month_room(rules: &Rules, place: &PlaceState, building: usize, good: usize) -> u64 {
    let mut view = place.clone();
    let prices = &place.prices_milli;
    let plan = ck_economy_production::internal::testing::building_plan(
        rules, place, &mut view, building, prices,
    );
    let wants = plan.unwrap().unwrap().wants;
    let limits = OwnSupplyLimits::new(rules, place, &view, building, prices, &wants).unwrap();
    limits.room(good).unwrap()
}

/// Stocks a workshop so that its month lacks exactly `units` of a good, and returns what it holds then.
pub fn lacking(
    rules: &Rules,
    place: &mut PlaceState,
    building: usize,
    good: usize,
    units: u64,
) -> u64 {
    place.buildings[building].stock[good] = 0;
    let month = month_room(rules, place, building, good);
    place.buildings[building].stock[good] = month - units;
    assert_eq!(month_room(rules, place, building, good), units);
    assert!(want(rules, place, building, good) > units);
    month - units
}

/// Gives a workshop to two households, one worker each.
pub fn shared(place: &mut PlaceState, building: usize, job: &str, pops: [usize; 2]) {
    for pop in pops {
        let job = ck_economy::Employment {
            workers: 1,
            jobs: BTreeMap::from([(job.to_owned(), 1)]),
            ..ck_economy::Employment::default()
        };
        place.buildings[building].employment[pop] = job.clone();
        place.pops[pop].employment[building] = job;
    }
}

pub struct Shops {
    pub rules: Rules,
    pub place: PlaceState,
    pub coal: usize,
    pub pile: usize,
    pub bloomery: usize,
    pub smithy: usize,
}

/// A household's pile with 784 sacks, and its bloomery and smithy with a month of materials each.
#[must_use]
pub fn shops(pops: usize) -> Shops {
    let rules = rules();
    let [coal, bars] = ["charcoal", "wrought_iron"].map(|id| good(&rules, id));
    let mut place = place(&rules, pops);
    settle_the_rest(&rules, &mut place, &[]);
    let [pile, bloomery, smithy] = ["charcoal_pile", "bloomery", "smithy"]
        .map(|kind| full_shop(&rules, &mut place, kind, Some(PEASANT)));
    place.buildings[pile].stock[coal] = 784;
    for shop in [bloomery, smithy] {
        lacking(&rules, &mut place, shop, coal, 0);
    }
    lacking(&rules, &mut place, smithy, bars, 0);
    Shops {
        rules,
        place,
        coal,
        pile,
        bloomery,
        smithy,
    }
}
