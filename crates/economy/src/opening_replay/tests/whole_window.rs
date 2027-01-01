#[path = "cap_tests.rs"]
mod cap_tests;

use super::*;
use crate::{
    NobleStart, ScenarioEconomy, StartDefaults, StartLocation, StartOverride,
    build_structural_state,
};

pub(super) fn shipped_place(rules: &Rules) -> (PlaceState, LandCounts) {
    let data = ScenarioEconomy {
        building_forms: BTreeMap::new(),
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        defaults: BTreeMap::from([(
            "ringfort".to_owned(),
            BTreeMap::from([(
                "1".to_owned(),
                StartDefaults {
                    peasants: 1500,
                    clergy: 24,
                    labourers: 0,
                    farm_levels: 12,
                    monastery_levels: 6,
                    storehouse_levels: 3,
                    wright_levels: 1,
                },
            )]),
        )]),
        places: BTreeMap::from([(
            "fort".to_owned(),
            StartOverride {
                culture: Some("ulaid".to_owned()),
                religion: Some("christianity".to_owned()),
                clergy_religion: Some("christianity".to_owned()),
                // All shipped stock recipes need containers. The original
                // fixture had no producer of hardwood, their sole good.
                lumber_camps: vec![crate::CampStart {
                    levels: 3,
                    owner_type: "peasant".into(),
                }],
                ..StartOverride::default()
            },
        )]),
        nobles: BTreeMap::from([(
            "fort".to_owned(),
            NobleStart {
                culture: "ulaid".into(),
                religion: "christianity".into(),
                people: 40,
                demesne_levels: 4,
            },
        )]),
        opening_contracts: Vec::new(),
    };
    let land = LandCounts {
        land_cells: BTreeMap::from([
            ("pasture".into(), 300),
            ("forest".into(), 300),
            ("bog".into(), 300),
        ]),
        fertility_pm: BTreeMap::from([
            ("pasture".into(), 300_000),
            ("forest".into(), 300_000),
            ("bog".into(), 300_000),
        ]),
        fertile_cells: 900,
        sea: 300,
        ..LandCounts::default()
    };
    let locations = [StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: land.clone(),
    }];
    let start = date(768, 10, 9, 0);
    let (mut state, _) =
        build_structural_state(rules, &data, &locations, start, 0, &BTreeMap::new()).unwrap();
    // The workshops and the camp have their hands only after the last turn of the start's hiring (CK-821).
    let people = crate::opening_house_places::OpeningPeople::unnamed(0);
    crate::opening_house_places::fill_house_places(
        rules, &data, &locations, start, &people, &mut state,
    )
    .unwrap();
    let mut place = state.places.remove(0);
    clear_holdings(&mut place);
    (place, land)
}

pub(super) fn clear_holdings(place: &mut PlaceState) {
    for pop in &mut place.pops {
        pop.stock.fill(0);
        pop.consumption.stock_spoilage = crate::spoilage::Ages::default();
    }
    // The replayed year also hands over what its digging left of the allowances and the ground (CK-681).
    place.dug_ground.clear();
    for building in &mut place.buildings {
        building.digging = crate::Digging::default();
        building.stock.fill(0);
        building.recipe_state.stock_spoilage = crate::spoilage::Ages::default();
        building.recipe_state.account_spoilage.clear();
        building.recipe_state.communal_spoilage = crate::spoilage::Ages::default();
        // The manure still drying is handed over too (CK-739).
        building.recipe_state.drying = crate::manure::Drying::default();
        // So is how the animals stand (CK-886).
        building.recipe_state.conditions = crate::herd_condition::Conditions::default();
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.communal.fill(0);
            for stock in &mut accounts.pops {
                stock.fill(0);
            }
        }
    }
}

#[test]
fn shipped_one_place_replay_balances_is_deterministic_and_changes_only_holdings() {
    let rules = shipped();
    let (mut before, land) = shipped_place(&rules);
    // A live carcass already in hand must survive the historical replay unchanged.
    let farm = before
        .buildings
        .iter_mut()
        .find(|b| b.kind == "farm")
        .unwrap();
    farm.recipe_state.work_in_hand.insert(
        "butchering".into(),
        crate::WorkInHand {
            species: "pigs".into(),
            work_milli: 400,
            outputs_milli: BTreeMap::from([("pork".into(), 58_667)]),
            work_fraction: None,
            output_fractions: BTreeMap::new(),
        },
    );
    for kind in ["farm", "monastery", "demesne", "storehouse", "wright"] {
        assert!(before.buildings.iter().any(|b| b.kind == kind));
    }
    let mut first = before.clone();
    let start = date(768, 10, 9, 0);
    let started = std::time::Instant::now();
    let ledger = replay_place(&rules, &mut first, &land, 530_000, start).unwrap();
    let elapsed = started.elapsed();
    println!(
        "opening replay frame: {:.9} seconds, debug_assertions={}",
        elapsed.as_secs_f64(),
        cfg!(debug_assertions)
    );
    assert_eq!(ledger.start_stock, vec![0; rules.goods.len()]);
    let end_stock = (0..rules.goods.len())
        .map(|g| {
            let pops: u64 = first.pops.iter().map(|pop| pop.stock[g]).sum();
            let buildings: u64 = first.buildings.iter().map(|b| b.stock[g]).sum();
            pops + buildings
        })
        .collect::<Vec<_>>();
    assert_eq!(ledger.end_stock, end_stock);
    assert!(ledger.gross_produced.iter().any(|&n| n > 0));
    assert!(ledger.gross_recipe.iter().any(|&n| n > 0));
    assert!(
        rules
            .goods
            .iter()
            .zip(&ledger.household_opened)
            .any(|(good, &units)| good.kcal > 0 && units > 0)
    );
    assert!(
        rules
            .goods
            .iter()
            .zip(&ledger.household_opened)
            .any(|(good, &units)| good.category_supplied("fuel", 1) > 0 && units > 0)
    );
    assert!(first.pops.iter().any(|pop| {
        pop.stock
            .iter()
            .zip(&ledger.gross_produced)
            .any(|(&held, &made)| held > 0 && made > 0)
    }));
    assert!(
        ["cow_milk", "sheep_milk", "wool", "beef", "pork", "mutton"]
            .iter()
            .any(|id| ledger.gross_produced[good(&rules, id)] > 0)
    );
    let handoff = StageAHandoff::from_ledgers(std::slice::from_ref(&ledger));
    assert_eq!(handoff.rule_version, OPENING_STOCKS_RULE_VERSION);
    assert_eq!(handoff.places[0].place_id, before.id);
    assert_eq!(handoff.places[0].gross_produced, ledger.gross_produced);
    assert_eq!(handoff.places[0].export_surplus, vec![0; rules.goods.len()]);
    let mut second = before.clone();
    let second_ledger = replay_place(&rules, &mut second, &land, 530_000, start).unwrap();
    assert_eq!(first, second);
    assert_eq!(ledger, second_ledger);
    clear_holdings(&mut first);
    assert_eq!(first, before);
}
