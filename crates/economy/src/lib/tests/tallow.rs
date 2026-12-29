//! Tests for tallow in a household: light and its class (CK-728), the comfort set-aside, the hearth's order and the start's forecast
//! (CK-724).

use super::*;

/// One pop of this kind with these goods and nothing else, on a day without cold, at the rules' prices.
fn household(rules: &Rules, kind: &str, people: u64, stock: &[(&str, u64)]) -> EconomyState {
    let mut state = shipped_production_fixture(rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.dh_months.fill(0);
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let pop = &mut place.pops[0];
    pop.kind = kind.to_owned();
    pop.employment.clear();
    pop.workers = people;
    pop.dependents = 0;
    pop.stock.fill(0);
    for &(id, units) in stock {
        pop.stock[good_at(rules, id)] = units;
    }
    pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    pop.consumption.hearth_milli = 0;
    pop.consumption.comfort_milli = 0;
    state
}

fn noon(rules: &Rules, state: &mut EconomyState) -> DailyConsumptionLedger {
    let noon = Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 12,
    };
    run_daily_consumption_with_ledger(rules, state, noon)
        .unwrap()
        .1
}

#[test]
fn ck724_a_household_burns_tallow_for_light_once_and_wood_for_heat() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let tallow = good_at(&rules, "tallow");
    let wood = good_at(&rules, "hardwood");
    // 375 monks: cooking takes 7,500, light three pounds.
    let mut state = household(&rules, "clergy", 375, &[("hardwood", 20), ("tallow", 10)]);
    let ledger = noon(&rules, &mut state);
    assert_eq!((ledger.opened[wood], ledger.opened[tallow]), (8, 0));
    assert_eq!(ledger.ticked[tallow], 3);
    assert_eq!(ledger.ticked_benefits_centi, [0, 300, 0]);
    let pop = &state.places[0].pops[0];
    assert_eq!((pop.stock[wood], pop.stock[tallow]), (12, 7));
    assert_eq!(pop.consumption.hearth_milli, 500, "no heat for the light");
}

#[test]
fn ck728_monks_burn_tallow_before_wax_when_the_two_cost_the_same_for_their_light() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let (tallow, wax) = (good_at(&rules, "tallow"), good_at(&rules, "beeswax"));
    // 625 monks burn five of light a day.
    let mut state = household(
        &rules,
        "clergy",
        625,
        &[("hardwood", 100), ("tallow", 5), ("beeswax", 3)],
    );
    for (burned, left) in [((5, 0), (0, 3)), ((0, 1), (0, 2))] {
        let ledger = noon(&rules, &mut state);
        assert_eq!((ledger.ticked[tallow], ledger.ticked[wax]), burned);
        assert_eq!(ledger.ticked_benefits_centi, [0, 500, 0]);
        let pop = &state.places[0].pops[0];
        assert_eq!((pop.stock[tallow], pop.stock[wax]), left);
    }
}

#[test]
fn ck728_monks_burn_wax_first_where_it_is_cheaper_for_its_light() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let (tallow, wax) = (good_at(&rules, "tallow"), good_at(&rules, "beeswax"));
    let mut state = household(
        &rules,
        "clergy",
        625,
        &[("hardwood", 100), ("tallow", 5), ("beeswax", 3)],
    );
    state.places[0].prices_milli[wax] = 149_000;
    let ledger = noon(&rules, &mut state);
    assert_eq!((ledger.ticked[tallow], ledger.ticked[wax]), (0, 1));
}

#[test]
fn ck728_peasants_and_labourers_burn_no_light_and_herbs_as_before() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let [tallow, wax, herbs] = ["tallow", "beeswax", "herbs"].map(|id| good_at(&rules, id));
    for (kind, herbs_burned) in [("peasant", 1), ("labourer", 2)] {
        let stock = [
            ("hardwood", 100),
            ("tallow", 9),
            ("beeswax", 9),
            ("herbs", 9),
        ];
        let mut state = household(&rules, kind, 1000, &stock);
        let ledger = noon(&rules, &mut state);
        assert_eq!(
            (
                ledger.ticked[tallow],
                ledger.ticked[wax],
                ledger.ticked[herbs]
            ),
            (0, 0, herbs_burned),
            "{kind}"
        );
        assert_eq!(state.places[0].pops[0].stock[tallow], 9, "{kind}");
    }
}

#[test]
fn ck728_light_owed_waits_for_a_whole_unit_and_only_while_a_member_is_held() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let (tallow, wax) = (good_at(&rules, "tallow"), good_at(&rules, "beeswax"));
    // 100 monks burn 0.8 of light a day, so a pound of wax lasts them a little over six days.
    let mut state = household(&rules, "clergy", 100, &[("hardwood", 100), ("beeswax", 2)]);
    state.places[0].pops[0].consumption.ticking_carries[wax] = 4_000_000;
    let mut day = |given: u64| {
        state.places[0].pops[0].stock[tallow] += given;
        let ledger = noon(&rules, &mut state);
        let owed = state.places[0].pops[0].consumption.ticking_carries[wax];
        (ledger.ticked[tallow], ledger.ticked[wax], owed)
    };
    assert_eq!(day(0), (0, 0, 4_800_000));
    assert_eq!(day(0), (0, 1, 600_000));
    // A pound of tallow serves what a pound of wax is too large for; then the wax is left alone.
    assert_eq!(day(1), (1, 0, 400_000));
    state.places[0].pops[0].stock[wax] = 0;
    let mut day = |given: u64| {
        state.places[0].pops[0].stock[tallow] += given;
        let ledger = noon(&rules, &mut state);
        let owed = state.places[0].pops[0].consumption.ticking_carries[wax];
        (ledger.ticked[tallow], owed)
    };
    // Days without light are not made up for.
    assert_eq!(day(0), (0, 0));
    assert_eq!(day(0), (0, 0));
    assert_eq!(day(9), (0, 800_000));
    assert_eq!(day(0), (1, 600_000));
}

#[test]
fn ck728_a_good_burned_by_two_rows_is_refused() {
    let mut rules = shipped_rules();
    let light = rules.ticking_rates_million["light"].clone();
    rules
        .ticking_rates_million
        .insert("tallow".to_owned(), light);
    assert_eq!(
        rules.validate("economy rules").unwrap_err().entry,
        "ticking_rates_million.tallow"
    );
}

#[test]
fn ck724_light_leaves_the_comfort_set_aside_no_greater_than_the_fuel() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let tallow = good_at(&rules, "tallow");
    let mut state = household(&rules, "clergy", 250, &[("tallow", 229)]);
    // A cold year keeps the set-aside; the day itself has no cold.
    state.places[0].dh_months.fill(2400);
    state.places[0].pops[0].consumption.comfort_milli = 38;
    validate_fuel_state(&rules, &state).unwrap();
    let ledger = noon(&rules, &mut state);
    assert_eq!((ledger.opened[tallow], ledger.ticked[tallow]), (228, 1));
    let pop = &state.places[0].pops[0];
    assert_eq!(pop.stock[tallow], 0);
    assert_eq!(pop.consumption.hearth_milli, 16);
    assert_eq!(pop.consumption.comfort_milli, 16);
    validate_fuel_state(&rules, &state).unwrap();
}

#[test]
fn ck724_tallow_is_the_last_fuel_at_the_rules_prices() {
    let rules = shipped_rules();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let ranking = fuel::fuel_ranking(&rules, &prices, false).unwrap();
    assert!(ranking.len() > 1);
    assert_eq!(ranking.last(), Some(&good_at(&rules, "tallow")));
}

#[test]
fn ck724_the_forecast_of_a_herd_and_a_butcher_gives_beef_hides_and_tallow() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let mut herd = state.places[0].buildings[0].level_records[0].clone();
    let mut butcher = herd.clone();
    let method = |wanted: &dyn Fn(&Method) -> bool| {
        u32::try_from(farm.methods.iter().position(wanted).unwrap()).unwrap()
    };
    herd.method = method(&|method| method.herding.as_deref() == Some("cattle"));
    butcher.method = method(&|method| method.id == "butchering");
    butcher.ground = None;
    let made =
        opening_recipes::project(&rules, farm, &[herd, butcher], "connachta", 768, 10).unwrap();
    for id in ["beef", "hides", "tallow"] {
        assert!(
            made[good_at(&rules, id)] > ck_sim::exact_ratio::ExactRatio::ZERO,
            "{id}"
        );
    }
}

/// One monk with a year's wood, his monastery holding this and his own account in a storehouse this. The lamps of the monastery have light
/// opened for more than a month, so its services take nothing (CK-801).
fn monk(rules: &Rules, monastery: &[(&str, u64)], account: &[(&str, u64)]) -> EconomyState {
    let mut state = household(rules, "clergy", 1, &[("hardwood", 100)]);
    let place = &mut state.places[0];
    let house = swap_tests::add_building(rules, place, "monastery", 1);
    swap_tests::own(place, house, 0, 1);
    place.buildings[house].stock.fill(0);
    place.buildings[house].recipe_state.church_light = 4000;
    for &(id, units) in monastery {
        place.buildings[house].stock[good_at(rules, id)] = units;
    }
    let store = swap_tests::add_building(rules, place, "storehouse", 1);
    let mut accounts = empty_storehouse_accounts(rules, 1);
    place.buildings[store].stock.fill(0);
    for &(id, units) in account {
        accounts.pops[0][good_at(rules, id)] = units;
        place.buildings[store].stock[good_at(rules, id)] = units;
    }
    place.buildings[store].storehouse_accounts = Some(accounts);
    state
}

/// Tallow and wax at the monk's home, in his monastery, in his account and in the storehouse, what he orders of each, and what he
/// owes of light.
fn light(rules: &Rules, state: &EconomyState) -> ([[u64; 2]; 4], [u128; 2], u64) {
    let place = &state.places[0];
    let goods = ["tallow", "beeswax"].map(|id| good_at(rules, id));
    let store = &place.buildings[1];
    let account = &store.storehouse_accounts.as_ref().unwrap().pops[0];
    let stocks = [
        &place.pops[0].stock,
        &place.buildings[0].stock,
        account,
        &store.stock,
    ];
    let orders = daily_market_orders(rules, place).unwrap().buy_units;
    (
        stocks.map(|stock| goods.map(|good| stock[good])),
        goods.map(|good| orders[good]),
        place.pops[0].consumption.ticking_carries[goods[1]],
    )
}

#[test]
fn ck729_light_comes_home_from_the_account_first_and_then_from_the_buildings() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = monk(&rules, &[("tallow", 2)], &[("beeswax", 1)]);
    for owed in [8_000, 16_000] {
        noon(&rules, &mut state);
        let stocks = [[0, 1], [2, 0], [0, 0], [0, 0]];
        assert_eq!(light(&rules, &state), (stocks, [0, 0], owed));
    }
    // The day the pound is burned he holds none; the next both pounds of tallow come home.
    let wax = good_at(&rules, "beeswax");
    state.places[0].pops[0].consumption.ticking_carries[wax] = 4_992_000;
    noon(&rules, &mut state);
    let stocks = [[0, 0], [2, 0], [0, 0], [0, 0]];
    assert_eq!(light(&rules, &state).0, stocks);
    noon(&rules, &mut state);
    let stocks = [[2, 0], [0, 0], [0, 0], [0, 0]];
    assert_eq!(light(&rules, &state), (stocks, [0, 0], 8_000));
}

#[test]
fn ck729_a_monastery_fills_its_monks_store_and_a_peasant_fetches_no_light() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let held = [("tallow", 9), ("beeswax", 9)];
    let mut state = monk(&rules, &held, &[]);
    noon(&rules, &mut state);
    let (stocks, orders, _) = light(&rules, &state);
    assert_eq!((stocks[0], stocks[1], orders), ([2, 0], [7, 9], [0, 0]));
    let mut state = monk(&rules, &held, &[]);
    state.places[0].pops[0].kind = "peasant".into();
    noon(&rules, &mut state);
    assert_eq!(light(&rules, &state).0[0], [0, 0]);
}

/// The gaels' tastes, with only these light goods known.
fn knowing(rules: &Rules, known: &[&str]) -> BTreeMap<String, Vec<culture_goods::CultureGood>> {
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let defaults = culture_goods::Defaults::default();
    let mut culture = culture_goods::opening(&ids, &rules.culture_goods["isles"], &defaults);
    for id in ["tallow", "beeswax"] {
        culture[good_at(rules, id)].known = known.contains(&id);
    }
    BTreeMap::from([("connachta".to_owned(), culture)])
}

#[test]
fn ck729_only_a_known_member_is_ordered_and_an_unknown_one_held_still_counts() {
    let rules = {
        let mut rules = shipped_rules();
        flatten_pasture(&mut rules);
        rules
    };
    let present = vec![true; rules.goods.len()];
    let goods = ["tallow", "beeswax"].map(|id| good_at(&rules, id));
    let orders = |known: &[&str], wax: u64| {
        let mut state = household(
            &rules,
            "clergy",
            1,
            &[("hardwood", 10_000), ("beeswax", wax)],
        );
        // Wax is the cheaper for its light, so knowledge alone keeps it from being ordered.
        state.places[0].prices_milli[goods[1]] = 100_000;
        let cultures = knowing(&rules, known);
        let taste = TasteSnapshot {
            cultures: &cultures,
            present: &present,
            latitude_e4: None,
        };
        let rows = daily_market_orders_with_taste(&rules, &state.places[0], Some(&taste)).unwrap();
        goods.map(|good| rows.buy_units[good])
    };
    assert_eq!(orders(&["tallow", "beeswax"], 0), [0, 1]);
    assert_eq!(orders(&["tallow"], 0), [2, 0]);
    assert_eq!(orders(&["tallow"], 1), [0, 0]);
    assert_eq!(orders(&[], 0), [0, 0]);
    // The culture's yearly want of a member does not rise by the class.
    let mut state = household(&rules, "clergy", 1000, &[("beeswax", 9)]);
    state.culture_goods = knowing(&rules, &["tallow"]);
    culture_goods::accrue_daily_wanted(&rules, &mut state, 0).unwrap();
    let entries = &state.culture_goods["connachta"];
    assert_eq!(goods.map(|good| entries[good].wanted_year), [0, 0]);
    assert!(entries[good_at(&rules, "ale")].wanted_year > 0);
    // What is held of an unknown member burns.
    state.culture_goods.clear();
    let ledger = noon(&rules, &mut state);
    assert_eq!(ledger.ticked[goods[1]], 1);
}

#[test]
fn ck729_a_class_of_comforts_with_unlike_members_or_a_member_listed_itself_is_refused() {
    let entry = |change: &dyn Fn(&mut Rules)| {
        let mut rules = shipped_rules();
        change(&mut rules);
        rules.validate("economy rules").unwrap_err().entry
    };
    let light = "comfort_profiles.clergy.niceties.light";
    let unlike = |rules: &mut Rules| {
        let wax = good_at(rules, "beeswax");
        rules.goods[wax].niceties_centi = 501;
    };
    assert_eq!(entry(&unlike), light);
    let twice = |rules: &mut Rules| {
        let list = rules.comfort_profiles.get_mut("clergy").unwrap();
        let list = list.get_mut("niceties").unwrap();
        list.insert("ale".into(), 676);
        list.insert("beeswax".into(), 1);
    };
    assert_eq!(entry(&twice), light);
}
