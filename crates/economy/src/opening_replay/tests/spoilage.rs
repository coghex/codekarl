use super::*;

fn monthly_make(rules: &Rules, place: &PlaceState) -> Vec<Vec<u64>> {
    vec![vec![0; rules.goods.len()]; place.buildings.len()]
}

#[test]
fn pop_spoilage_matches_all_five_worked_rows() {
    let rules = shipped();
    for (id, units, days, survivors, age) in [
        ("cow_milk", 1, 1, 1, 500_000),
        ("cow_milk", 8, 3, 1, 0),
        ("butter", 1000, 6, 990, 208_716),
        ("seabird_eggs", 1500, 100, 71, 140_000),
        ("seabird_eggs", 1000, 130, 19, 450_000),
    ] {
        let g = good(&rules, id);
        let mut place = place(&rules, 1);
        place.pops[0].stock[g] = units;
        let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
        let mut make = monthly_make(&rules, &place);
        for _ in 0..days {
            losses::spoil(
                &rules,
                &mut place,
                &mut make,
                &mut ledger,
                &mut Pantries::default(),
                &caps::CapTable::default(),
            )
            .unwrap();
        }
        assert_eq!(place.pops[0].stock[g], survivors, "{id}");
        assert_eq!(
            place.pops[0]
                .consumption
                .stock_spoilage
                .get(u32::try_from(g).unwrap()),
            age
        );
        assert_eq!(ledger.physical_loss[g], units - survivors);
    }
}

#[test]
fn granary_oats_and_storehouse_account_ages_are_independent() {
    let rules = shipped();
    let oats = good(&rules, "oats");
    let milk = good(&rules, "cow_milk");
    let mut place = place(&rules, 1);
    let granary = add_building(&rules, &mut place, "granary", 1);
    place.buildings[granary].stock[oats] = 1000;
    let house = storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, milk, 4);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[milk] = 2;
    place.buildings[house].stock[milk] += 2;
    place.buildings[house]
        .recipe_state
        .account_spoilage
        .entry(0)
        .or_default()
        .set(u32::try_from(milk).unwrap(), 500_000);
    let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
    let mut make = monthly_make(&rules, &place);
    losses::spoil(
        &rules,
        &mut place,
        &mut make,
        &mut ledger,
        &mut Pantries::default(),
        &caps::CapTable::default(),
    )
    .unwrap();
    assert_eq!(
        place.buildings[granary]
            .recipe_state
            .stock_spoilage
            .get(u32::try_from(oats).unwrap()),
        70_000
    );
    let b = &place.buildings[house];
    let accounts = b.storehouse_accounts.as_ref().unwrap();
    assert_eq!((accounts.pops[0][milk], accounts.communal[milk]), (2, 2));
    assert!(!b.recipe_state.account_spoilage.contains_key(&0));
    assert_eq!(
        b.recipe_state
            .communal_spoilage
            .get(u32::try_from(milk).unwrap()),
        750_000
    );
    assert!(b.recipe_state.stock_spoilage.is_empty());
    assert_eq!(b.stock[milk], 4);
    assert_eq!(ledger.physical_loss[milk], 2);
}

#[test]
fn spoilage_debits_old_stock_before_this_months_make() {
    let mut rules = shipped();
    let g = good(&rules, "cow_milk");
    rules.goods[g].spoil_ppm = 700_000;
    let mut place = empty_fixture(&rules, farm(&rules, &[("mixed_farming", 1)], "pasture"));
    place.buildings[0].stock[g] = 10;
    let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
    let mut make = monthly_make(&rules, &place);
    make[0][g] = 4;
    losses::spoil(
        &rules,
        &mut place,
        &mut make,
        &mut ledger,
        &mut Pantries::default(),
        &caps::CapTable::default(),
    )
    .unwrap();
    assert_eq!(ledger.physical_loss[g], 7);
    assert_eq!(place.buildings[0].stock[g], 3);
    assert_eq!(make[0][g], 3);
}
