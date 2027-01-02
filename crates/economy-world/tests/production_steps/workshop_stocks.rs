//! The month of work that a workshop beside a camp is filled to (CK-684).

use ck_economy::{PlaceState, Rules};
use ck_economy_consumption::fuel::Origin;
use ck_economy_consumption::internal::opening_replay::building_target_cap;
use ck_economy_opening_replay::fixtures::camp_side::{SHOP, beside_a_camp};
use ck_economy_opening_replay::internal::Receipts;
use ck_economy_production::daily_capacity::good_cap;
use ck_economy_production::internal::opening_replay::supply::reserve::{
    YearlyNeeds, workshop_lacks,
};
use ck_economy_world::fixtures::{good, shipped};

const CAMP: usize = 0;

/// The room of a workshop for `good` when it holds `held`: for its month of work, and in all.
fn room(rules: &Rules, place: &PlaceState, held: &[(usize, u64)], good: usize) -> (u64, u64) {
    let prices = rules.goods.iter().map(|g| g.base_price).collect::<Vec<_>>();
    let mut stock = vec![0; rules.goods.len()];
    for &(good, units) in held {
        stock[good] = units;
    }
    let shop = &place.buildings[SHOP];
    let needs = YearlyNeeds::with_a_year_of_ore(rules, shop, place.supply_year, &prices).unwrap();
    let lacks = workshop_lacks(rules, shop, &needs, &prices, &stock).unwrap();
    (lacks.month.room(good).unwrap(), lacks.room(good).unwrap())
}

/// Offer `amount` from the camp, whose own store has no room for it, and return what the workshop takes.
fn taken(
    rules: &Rules,
    place: &PlaceState,
    receipts: &mut Receipts,
    good: usize,
    amount: u64,
) -> u64 {
    amount
        - receipts
            .route_operational(
                rules,
                place,
                &mut ck_economy_opening_replay::internal::ReplayWorkersPart::new(rules, place)
                    .unwrap(),
                CAMP,
                Origin::Raw,
                (good, amount),
            )
            .unwrap()
}

fn fill_the_camp(rules: &Rules, place: &mut PlaceState, goods: &[usize]) {
    for &good in goods {
        let cap = good_cap(rules, &place.buildings[CAMP], good).unwrap();
        place.buildings[CAMP].stock[good] = cap;
    }
}

#[test]
fn one_walk_counts_every_load_once() {
    let rules = shipped();
    let wood = good(&rules, "hardwood");
    let mut place = beside_a_camp(&rules, &["wright"]);
    fill_the_camp(&rules, &mut place, &[wood]);
    // 750 loads for thirty days of work and one for a year of upkeep.
    for (held, month, both) in [(0, 750, 751), (750, 0, 1), (751, 0, 0)] {
        assert_eq!(room(&rules, &place, &[(wood, held)], wood), (month, both));
        place.buildings[SHOP].stock[wood] = held;
        let mut receipts = Receipts::new(&rules, &place);
        assert_eq!(taken(&rules, &place, &mut receipts, wood, 5000), both);
        assert_eq!(taken(&rules, &place, &mut receipts, wood, 5000), 0);
    }
    // Wood of another kind that came the same day counts towards the same lack.
    let mut rules = rules;
    let peat = good(&rules, "peat");
    rules.goods[peat].tags.push("roundwood".into());
    rules.invalidate_derived_caches();
    fill_the_camp(&rules, &mut place, &[wood, peat]);
    place.buildings[SHOP].stock[wood] = 0;
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(taken(&rules, &place, &mut receipts, peat, 300), 300);
    assert_eq!(taken(&rules, &place, &mut receipts, wood, 5000), 451);
}

#[test]
fn a_bloomery_takes_a_year_of_ore_and_a_month_of_charcoal() {
    let rules = shipped();
    let (ore, charcoal) = (good(&rules, "bog_ore"), good(&rules, "charcoal"));
    let mut place = beside_a_camp(&rules, &["bloomery"]);
    fill_the_camp(&rules, &mut place, &[ore, charcoal]);
    let year = |good| building_target_cap(&rules, &place.buildings[SHOP], good).unwrap();
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(taken(&rules, &place, &mut receipts, ore, 50_000), year(ore));
    let month = taken(&rules, &place, &mut receipts, charcoal, 50_000);
    assert_eq!(month, room(&rules, &place, &[], charcoal).0);
    assert!(month * 12 <= year(charcoal) + 12);
}
