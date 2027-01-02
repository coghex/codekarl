//! Tests of rules class index.

#[test]
fn market_foods_tracks_same_length_in_place_herd_id_mutations() {
    let mut rules = ck_economy::fixtures::shipped();
    let oats = rules
        .goods
        .iter()
        .position(|g| g.id == "oats")
        .expect("oats good");
    let orig_animal = rules.herd_species[0].animal.clone();
    let orig_idx = rules
        .goods
        .iter()
        .position(|g| g.id == orig_animal)
        .expect("original animal good");
    rules.goods[orig_idx].kcal = 500;
    rules.invalidate_derived_caches();

    // Warm index: oats is a market food, original herd species is not.
    assert!(rules.market_foods().contains(&oats));
    assert!(!rules.market_foods().contains(&orig_idx));

    // Mutate herd_species[0].animal in place (same length) to "oats" without invalidation.
    rules.herd_species[0].animal = "oats".into();
    let live = crate::live_species(&rules);
    assert!(!ck_economy::internal::consumption::food_rules::is_market_food(&rules, &live, oats));
    assert!(ck_economy::internal::consumption::food_rules::is_market_food(&rules, &live, orig_idx));
    assert!(!rules.market_foods().contains(&oats));
    assert!(rules.market_foods().contains(&orig_idx));

    let mut place = ck_economy::fixtures::place(&rules, 1);
    ck_economy::fixtures::fishery(&rules, &mut place);
    place.buildings[0].opening_owner = Some(0);
    let prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    place.prices_milli.clone_from(&prices);
    place.buildings[0].stock[oats] = 10;
    place.buildings[0].stock[orig_idx] = 10;
    let lots_mutated = crate::food_lots::divide_lots(&rules, &place, &prices).unwrap();
    assert_eq!(lots_mutated.of(0, 0, oats), 0);
    assert_eq!(lots_mutated.of(0, 0, orig_idx), 10);

    // Mutate back to original animal without invalidation: both goods flip back immediately.
    rules.herd_species[0].animal = orig_animal;
    assert!(rules.market_foods().contains(&oats));
    assert!(!rules.market_foods().contains(&orig_idx));
    let lots_restored = crate::food_lots::divide_lots(&rules, &place, &prices).unwrap();
    assert_eq!(lots_restored.of(0, 0, oats), 10);
    assert_eq!(lots_restored.of(0, 0, orig_idx), 0);
}
