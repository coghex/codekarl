//! Plans of supply that are kept for two price lists.

use ck_economy::internal::consumption_tests::cache_counts;
use ck_economy_consumption::fixtures::supply_support::survival_draw_fixture;
use ck_economy_production::fixtures::supply_support::cold_plan;
use ck_economy_production::supply::cached_plan;

#[test]
fn two_slot_mru_cache_avoids_thrash_between_two_price_vectors() {
    let (rules, place, farm, wood) = survival_draw_fixture();
    let day_prices = place.prices_milli.clone();
    let mut moved_prices = day_prices.clone();
    moved_prices[wood] = moved_prices[wood].saturating_add(500);
    let mut third_prices = day_prices.clone();
    third_prices[wood] = third_prices[wood].saturating_add(1000);

    let first_day = cached_plan(&rules, &place, farm, &day_prices, "supply.protection").unwrap();
    let first_moved =
        cached_plan(&rules, &place, farm, &moved_prices, "supply.protection").unwrap();
    assert_eq!(first_day, cold_plan(&rules, &place, farm, &day_prices));
    assert_eq!(first_moved, cold_plan(&rules, &place, farm, &moved_prices));
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 2);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().1, 2);

    // Alternating between the two active price vectors hits both MRU slots without recomputing.
    for _ in 0..4 {
        assert_eq!(
            cached_plan(&rules, &place, farm, &day_prices, "supply.protection").unwrap(),
            first_day
        );
        assert_eq!(
            cached_plan(&rules, &place, farm, &moved_prices, "supply.protection").unwrap(),
            first_moved
        );
    }
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 2);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().1, 2);

    // Promote the older vector (`day_prices`, currently in LRU slot 1) to slot 0 right before
    // inserting `third_prices`, so `moved_prices` becomes the LRU entry to be evicted.
    assert_eq!(
        cached_plan(&rules, &place, farm, &day_prices, "supply.protection").unwrap(),
        first_day
    );
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 2);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().1, 2);

    // Inserting a third distinct price vector evicts the LRU slot (`moved_prices`).
    let third = cached_plan(&rules, &place, farm, &third_prices, "supply.protection").unwrap();
    assert_eq!(third, cold_plan(&rules, &place, farm, &third_prices));
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 3);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().1, 3);

    // The promoted vector (`day_prices`) remains a hit with zero extra computations.
    assert_eq!(
        cached_plan(&rules, &place, farm, &day_prices, "supply.protection").unwrap(),
        first_day
    );
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 3);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().1, 3);

    // The evicted vector (`moved_prices`) misses and causes exactly one new target + plan.
    assert_eq!(
        cached_plan(&rules, &place, farm, &moved_prices, "supply.protection").unwrap(),
        first_moved
    );
    assert_eq!(cache_counts(&place.supply_cache).unwrap().0, 4);
    assert_eq!(cache_counts(&place.supply_cache).unwrap().1, 4);
}
