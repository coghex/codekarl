//! Ordered, serial-oracle witnesses for the independent place-row build.
use super::*;
use crate::game::character_view::CharacterView;
use ck_economy::Employment;
use ck_economy::{
    PopMarketOrders,
    contracts::PlaceEstateLocks,
    population::{Population, Stages},
};

/// The accepted traversal: independent first-match search in state order.
pub(in crate::game) fn serial_build(
    rules: Option<&Rules>,
    state: &EconomyState,
    ids: &[String],
    land: &BTreeMap<String, LandCounts>,
    date: Date,
    census: Option<&BTreeMap<String, Vec<Population>>>,
) -> EconomyView {
    let context = ContractContext::new(state);
    let mut places = Vec::new();
    for id in ids {
        let row = state.places.iter().find(|row| &row.id == id);
        places.push(match (rules, row) {
            (Some(rules), Some(row)) => {
                let supply = PlaceEstateLocks::snapshot(row, &state.contracts)
                    .filter(|locks| !locks.is_empty())
                    .and_then(|locks| locks.supply_view(row, rules));
                place_view(
                    rules,
                    row,
                    supply.as_ref().unwrap_or(row),
                    &context,
                    land.get(id),
                    Moment::of(state, date),
                    census.and_then(|all| all.get(id)).map(Vec::as_slice),
                )
            }
            _ => PlaceView {
                id: id.clone(),
                ..PlaceView::default()
            },
        });
    }
    EconomyView {
        places,
        cultures: rules.map_or_else(Vec::new, |rules| culture_views(rules, state)),
        characters: CharacterView::default(),
    }
}

fn compare(
    rules: Option<&Rules>,
    state: &EconomyState,
    ids: &[String],
    land: &BTreeMap<String, LandCounts>,
    census: Option<&BTreeMap<String, Vec<Population>>>,
) -> EconomyView {
    let date = tests::test_date();
    let expected = serial_build(rules, state, ids, land, date, census);
    let before = state.clone();
    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        for _ in 0..2 {
            let actual = pool.install(|| build_with_census(rules, state, ids, land, date, census));
            assert_eq!(actual, expected, "{threads} threads");
            assert_eq!(actual.stockpile_values(), expected.stockpile_values());
            assert_eq!(actual.yield_values(), expected.yield_values());
            assert_eq!(
                actual
                    .places
                    .iter()
                    .map(|row| row.id.as_str())
                    .collect::<Vec<_>>(),
                ids.iter().map(String::as_str).collect::<Vec<_>>()
            );
            assert_eq!(*state, before);
        }
    }
    expected
}

fn row(rules: &Rules, id: &str, pop_id: u64, oats: u64) -> PlaceState {
    let mut place = tests::fixture(rules);
    place.id = id.into();
    let oat_slot = tests::index_of(rules, "oats");
    let pop = &mut place.pops[0];
    pop.id = pop_id;
    pop.stock[oat_slot] = oats;
    pop.consumption.last_food_burn = 200_000;
    pop.cells = Population {
        men: Stages {
            adults: 40,
            ..Default::default()
        },
        women: Stages {
            adults: 40,
            children: 40,
            ..Default::default()
        },
    };
    pop.employment.fill(Employment::default());
    for building in &mut place.buildings {
        building.employment.fill(Employment::default());
    }
    place
}

#[test]
fn ck623_serial_oracle_preserves_order_aliases_locks_contracts_and_census() {
    let rules = tests::shipped_rules();
    let mut first = row(&rules, "first", 1, 1000);
    let other = row(&rules, "omitted", 2, 700);
    let mut duplicate = row(&rules, "first", 1, 9999);
    duplicate.pops[0].kind = "clergy".into();
    let last = row(&rules, "last", 3, 50);
    let oats = tests::index_of(&rules, "oats");
    let mut buys = vec![0; rules.goods.len()];
    let mut sells = buys.clone();
    buys[oats] = u128::from(u64::MAX) + 5;
    sells[oats] = 1240;
    first.pops[0].consumption.market_orders = Some(PopMarketOrders {
        buy_orders: buys,
        sell_orders: sells,
    });
    let mut state = EconomyState {
        places: vec![first, other, duplicate, last],
        ..Default::default()
    };
    let date = tests::test_date();
    let debt = state
        .contracts
        .add_keeper_debt(1, 2, date, 100_000)
        .unwrap();
    let ids = ["last", "first", "missing", "first"].map(str::to_owned);
    let named = Population {
        women: Stages {
            adults: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let census = BTreeMap::from([("first".to_owned(), vec![named])]);
    let land = BTreeMap::from([(
        "first".to_owned(),
        LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 10)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 20_000)]),
            fertile_cells: 10,
            ..Default::default()
        },
    )]);
    let unlocked = compare(Some(&rules), &state, &ids, &land, Some(&census));
    state.contracts.capture_estate(&state.places[0], 0).unwrap();
    assert!(
        !PlaceEstateLocks::snapshot(&state.places[0], &state.contracts)
            .unwrap()
            .is_empty()
    );
    let locked = compare(Some(&rules), &state, &ids, &land, Some(&census));
    assert_eq!(locked.places[1], locked.places[3]);
    assert_eq!(
        locked.places[2],
        PlaceView {
            id: "missing".into(),
            ..Default::default()
        }
    );
    assert_eq!(
        locked.places[1].pops[0].stock,
        unlocked.places[1].pops[0].stock
    );
    assert_eq!(
        locked.places[1].storage_used_ml,
        unlocked.places[1].storage_used_ml
    );
    assert_ne!(
        locked.places[1].pops[0].food_energy.year,
        unlocked.places[1].pops[0].food_energy.year
    );
    assert!(!unlocked.places[1].pops[0].food_energy.year.is_empty());
    assert_ne!(
        locked.places[1].pops[0].stock,
        locked.places[0].pops[0].stock
    );
    assert_eq!(locked.places[1].pops[0].kind, "peasant");
    let order = &locked.places[1].prices[oats];
    assert_eq!(order.bought, Some(u128::from(u64::MAX) + 5));
    assert_eq!(order.offered, Some(1240));
    assert_eq!(locked.places[0].prices[oats].bought, None);
    let contract = locked.places[1].pops[0]
        .contracts
        .iter()
        .find(|c| c.number == debt)
        .unwrap();
    assert_eq!(contract.parties[0].pop_kind, "clergy");
    assert_eq!(contract.parties[1].place, "omitted");
    let absent = compare(Some(&rules), &state, &ids, &BTreeMap::new(), None);
    assert_ne!(absent.places[1].land, locked.places[1].land);
    assert_eq!(locked.places[1].pops[0].demography.free.women, 39);
    assert_eq!(absent.places[1].pops[0].demography.free.women, 0);
    let frozen = locked.clone();
    state.places[0].pops[0].stock[oats] += 10;
    let changed = compare(Some(&rules), &state, &ids, &land, Some(&census));
    assert_ne!(
        changed.places[1].pops[0].stock,
        frozen.places[1].pops[0].stock
    );
    assert_eq!(locked, frozen);
}

#[test]
fn ck623_serial_oracle_handles_empty_single_missing_and_many_rows() {
    let rules = tests::shipped_rules();
    let empty = EconomyState::default();
    let no_land = BTreeMap::new();
    let ids = ["one".to_owned(), "missing".to_owned(), "one".to_owned()];
    compare(Some(&rules), &empty, &ids, &no_land, None);
    compare(Some(&rules), &empty, &[], &no_land, None);
    let state = EconomyState {
        places: (0..40)
            .map(|i| row(&rules, &format!("p{i}"), i + 1, i * 100 + 1))
            .collect(),
        ..Default::default()
    };
    let many: Vec<String> = (0..40).rev().map(|i| format!("p{i}")).collect();
    let view = compare(Some(&rules), &state, &many, &no_land, None);
    assert_eq!(view.places.len(), 40);
    assert_ne!(
        view.places[0].storage_used_ml,
        view.places[39].storage_used_ml
    );
    compare(Some(&rules), &state, &many[..1], &no_land, None);
    compare(Some(&rules), &state, &[], &no_land, None);
    let defaults = compare(None, &state, &many, &no_land, None);
    assert!(defaults.cultures.is_empty());
    assert!(
        defaults
            .places
            .iter()
            .all(|p| !p.has_economy && p.pops.is_empty())
    );
}
