//! Tests for clothing.

use super::*;

#[test]
fn fabric_categories_choose_a_whole_affordable_substitute() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let rules = Rules::load(path).unwrap();
    let hide = rules.goods.iter().find(|g| g.id == "hides").unwrap();
    assert_eq!(hide.units_for_category("fabric", 10), Some(2));
    assert_eq!(hide.units_for_category("food", 10), None);
    assert_eq!(hide.units_for_category("clothing", 10), None);
    let hemp = rules.goods.iter().find(|g| g.id == "hemp").unwrap();
    assert_eq!(hemp.units_for_category("fabric", 10), Some(10));
    let herbs = rules.goods.iter().find(|g| g.id == "herbs").unwrap();
    assert_eq!(herbs.units_for_category("fabric", 10), None);
    let prices = BTreeMap::from([
        ("linen".to_owned(), 120),
        ("hemp".to_owned(), 30),
        ("hides".to_owned(), 200),
    ]);
    assert_eq!(
        rules
            .choose_category("fabric", 10, &prices, None)
            .unwrap()
            .0
            .id,
        "hemp"
    );
    let mut prices = prices;
    prices.insert("hemp".to_owned(), 40);
    assert_eq!(
        rules
            .choose_category("fabric", 10, &prices, None)
            .unwrap()
            .0
            .id,
        "hides"
    );
    let stock = BTreeMap::from([("hemp".to_owned(), 4), ("hides".to_owned(), 2)]);
    assert_eq!(
        rules
            .choose_category("fabric", 10, &prices, Some(&stock))
            .unwrap()
            .0
            .id,
        "hides"
    );
    let stock = BTreeMap::from([("hemp".to_owned(), 4), ("hides".to_owned(), 1)]);
    assert!(
        rules
            .choose_category("fabric", 10, &prices, Some(&stock))
            .is_none()
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The shipped farm and nunnery outputs share one seasonal witness."
)]
fn flax_and_hemp_are_fixed_seasonal_farm_outputs() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let mut rules = Rules::load(path).unwrap();
    flatten_pasture(&mut rules);
    let index = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
    for (id, price, amount, share) in [("flax", 30, 57, 9), ("hemp", 50, 3, 1)] {
        let good = &rules.goods[index(id)];
        assert_eq!(
            (
                good.unit.as_str(),
                good.weight_g,
                good.volume_ml,
                good.base_price,
                good.pop_limit_milli
            ),
            ("pound of fibre", 450, 4000, price, 5000)
        );
        assert_eq!(
            (
                good.hunger_centi,
                good.necessities_centi,
                good.niceties_centi,
                good.luxuries_centi
            ),
            (0, 0, 0, 0)
        );
        assert_eq!(
            rules.seasons[id].iter().map(|v| u64::from(*v)).sum::<u64>(),
            1000
        );
        for building in &rules.buildings {
            for method in &building.methods {
                let expected = building.id == "farm" && method.id == "mixed_farming";
                let nunnery =
                    building.id == "nunnery" && method.id == "nunnery_farming" && id == "flax";
                assert_eq!(
                    method.annual_output.get(id).copied(),
                    if expected {
                        Some(amount)
                    } else if nunnery {
                        Some(300)
                    } else {
                        None
                    },
                    "{}.{} {id}",
                    building.id,
                    method.id
                );
                if expected {
                    assert_eq!(method.score_share_pm[id], share);
                    assert_eq!(
                        method
                            .score_share_pm
                            .values()
                            .map(|v| u64::from(*v))
                            .sum::<u64>(),
                        1000
                    );
                }
            }
        }
    }
    for workers in [10, 5] {
        let mut state = shipped_production_fixture(&rules);
        stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
        let entry = Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), workers)]),
            workers,
            labour: BTreeMap::new(),
        };
        state.places[0].buildings[0].employment[0] = entry.clone();
        state.places[0].pops[0].employment[0] = entry;
        for record in &mut state.places[0].buildings[0].level_records {
            for account in record.unpaid_work.values_mut() {
                *account = bigint::Big::new(12 * 144_000);
            }
        }
        prepare_test_people(&mut state.places[0]);
        rehydrate_market_prices(&rules, &mut state).unwrap();
        for month in [6, 9, 10, 11] {
            let mut day_state = state.clone();
            let date = Date {
                year: 768,
                month,
                day: 15,
                hour: 12,
            };
            let ledger = run_daily_economy(&rules, &mut day_state, date).unwrap();
            for (good, amount) in [("hemp", 3), ("flax", 57)] {
                let index = index(good);
                let ticks = u128::from(ledger.produced[index]) * daily_production::TICKS_PER_UNIT
                    + day_state.places[0].buildings[0].production_carries[0][index];
                let days = u128::from(days_in_month(768, month).unwrap());
                let expected = amount
                    * u128::from(rules.seasons[good][usize::from(month - 1)])
                    * u128::from(workers)
                    * daily_production::TICKS_PER_UNIT
                    / (1000 * 10 * days);
                assert_eq!(ticks, expected, "{good}, month {month}, staffing {workers}");
            }
        }
    }
}

#[test]
fn clothing_orders_share_one_year_target_across_goods_and_tiers() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    let pop = &mut place.pops[0];
    pop.workers = 100;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.cells.men.adults = 100;
    pop.stock.fill(0);
    pop.employment.clear();
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let rows = budget::orders(&rules, place, &place.prices_milli).unwrap();
    let clothing = rows[0]
        .iter()
        .filter(|row| row.destination == budget::Destination::Clothing)
        .collect::<Vec<_>>();
    assert_eq!(clothing.len(), 2);
    assert_eq!((clothing[0].tier, clothing[0].units), (0, 30_295));
    assert_eq!((clothing[1].tier, clothing[1].units), (1, 334_705));
    assert_eq!(
        clothing.iter().map(|row| row.value).sum::<u128>(),
        11_406_251
    );
}

#[test]
fn clothing_draws_owned_stock_only_below_sixty_days() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.truncate(1);
    place.buildings[0].employment.truncate(1);
    place.pops[0].workers = 100;
    place.pops[0].dependents = 0;
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 100;
    place.pops[0].stock.fill(0);
    let cloth = good_at(&rules, "woollen_cloth");
    place.buildings[0].stock[cloth] = 1000;
    let prices: Vec<_> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let (owners, mut allowances) = daily_ownership(place, rules.goods.len()).unwrap();
    clothing::draw(&rules, place, 0, &prices, &owners, &mut allowances).unwrap();
    assert_eq!(place.pops[0].stock[cloth], 163);
    assert_eq!(place.buildings[0].stock[cloth], 837);
    place.pops[0].stock[cloth] = 27;
    clothing::draw(&rules, place, 0, &prices, &owners, &mut allowances).unwrap();
    assert_eq!(place.pops[0].stock[cloth], 27);
    place.pops[0].stock[cloth] = 26;
    clothing::draw(&rules, place, 0, &prices, &owners, &mut allowances).unwrap();
    assert_eq!(place.pops[0].stock[cloth], 163);
}

#[test]
fn ck462_clothing_use_is_recorded_on_opening_not_later_wear() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let pop = &mut state.places[0].pops[0];
    let cloth = good_at(&rules, "woollen_cloth");
    pop.cells = population::Population::default();
    pop.cells.men.adults = 1;
    pop.stock.fill(0);
    pop.stock[cloth] = 1;
    pop.clothing_state = clothing::ClothingState::default();
    let culture = pop.culture.clone();
    let prices = rules
        .goods
        .iter()
        .map(|g| g.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    clothing::consume(&rules, pop, &prices, &mut ledger).unwrap();
    assert_eq!(
        ledger.culture_used.get(&(culture.clone(), cloth)),
        Some(&1000)
    );
    clothing::consume(&rules, pop, &prices, &mut ledger).unwrap();
    assert_eq!(ledger.culture_used.get(&(culture, cloth)), Some(&1000));
    assert_eq!(ledger.opened[cloth], 1);
}

#[test]
fn daily_clothing_opens_whole_goods_and_preserves_the_balance() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].stock.fill(0);
    let cloth = good_at(&rules, "woollen_cloth");
    place.pops[0].stock[cloth] = 1;
    place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    place.pops[0].consumption.ticking_carries = vec![0; rules.goods.len()];
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place.price_drift_carries = vec![0; rules.goods.len()];
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(ledger.daily_consumption.unwrap().opened[cloth], 1);
    assert_eq!(state.places[0].pops[0].stock[cloth], 0);
    assert_eq!(state.places[0].pops[0].clothing_state.balance_tenths, 2240);
    assert_eq!(state.places[0].pops[0].clothing_state.condition_pm, 1000);
}
