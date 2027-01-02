//! What a pop's last person takes along at a marriage, and where the rest goes.

use ck_economy::internal::{testing::supper_left, total_stored_goods};
use ck_sim::Canonical;

use crate::fixtures::last_hand::{MAN, people};
use crate::fixtures::month;
use crate::{fixtures::prepare_test_people, *};

/// At 14:00, a count to supper is pending. In `old` a man alone holds more goods than he can carry, in his store and on account, a
/// hand cart job that waits with two loads of wood, a hand cart and an ox cart. The clergy of `old` own its church. Two men are his
/// next pop, in `old` (slot 2) or in `new` (slot 0); neither they nor the clergy are hungry enough for alms.
fn one_man_household() -> (Rules, EconomyState) {
    one_man_household_by(fixtures::rules())
}

fn one_man_household_by(mut rules: Rules) -> (Rules, EconomyState) {
    let good = |id: &str| fixtures::good(&rules, id);
    let (butter, wine, ale, seaweed, oats, wood) = (
        good("butter"),
        good("wine"),
        good("ale"),
        good("seaweed"),
        good("oats"),
        good("hardwood"),
    );
    rules.goods[wine].pop_limit_milli = 10_000;
    let mut old = fixtures::place(&rules, 3);
    old.id = "old".into();
    old.pops[2].kind = "peasant".into();
    let mut new = fixtures::place(&rules, 1);
    new.id = "new".into();
    let church = swap_tests::add_building(&rules, &mut old, "monastery", 1);
    swap_tests::own(&mut old, church, 1, 1);
    old.buildings[church].herds = vec![0; rules.herd_species.len()];
    let house = swap_tests::storehouse(&rules, &mut old);
    swap_tests::storehouse(&rules, &mut new);
    for (index, pop) in old.pops.iter_mut().chain(&mut new.pops).enumerate() {
        pop.id = ck_sim::pop_id(u64::try_from(index + 1).unwrap());
        people(pop, 2);
        pop.stock[oats] = 10;
        pop.consumption.last_food_burn = 1;
        pop.clothing_state.balance_tenths = 7;
    }
    let mover = &mut old.pops[0];
    people(mover, 1);
    for (good, units) in [
        (butter, 200),
        (wine, 30),
        (ale, 5),
        (seaweed, 10),
        (oats, 30),
        (wood, 5),
    ] {
        mover.stock[good] = units;
    }
    let key = |good: usize| u32::try_from(good).unwrap();
    mover.consumption.stock_spoilage.set(key(butter), 2_000_000);
    mover.consumption.pantry_kcal[oats] = 900;
    mover.consumption.pantry_spoilage.set(key(oats), 300);
    mover.consumption.salt_pantry_milli = 70;
    mover.consumption.necessities_centi = 50;
    mover.consumption.comfort_milli = 400;
    swap_tests::account(&mut old, house, 0, wine, 50);
    swap_tests::account(&mut old, house, 0, ale, 15);
    old.buildings[house]
        .recipe_state
        .account_spoilage
        .entry(0)
        .or_default()
        .set(key(wine), 5_000_000);
    for (number, id) in [(1, "hand_cart"), (2, "ox_cart")] {
        let kind = rules.vehicles.iter().position(|kind| kind.id == id);
        old.trade
            .vehicles
            .push(Vehicle::given(&rules, (number, kind.unwrap(), 0), |_| true).unwrap());
    }
    let mut state = fixtures::world(vec![old, new]);
    state.next_pop_serial = 5;
    initialize_supper(&rules, &mut state, 14).unwrap();
    state
        .order_build(&rules, 0, 0, "hand_cart", 14)
        .expect("job");
    assert_eq!(state.places[0].trade.jobs[0].stock[wood], 2);
    assert_loads(&rules, &state);
    (rules, state)
}

/// The trade state and the count to supper of every place are valid, also once saved and loaded.
fn assert_loads(rules: &Rules, state: &EconomyState) {
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    for state in [state, &loaded] {
        validate_trade_state_at(rules, state, 14).unwrap();
        validate_supper_state_at(rules, state, 14).unwrap();
    }
}

fn units(rules: &Rules, goods: &[(&str, u64)]) -> Vec<u64> {
    let mut units = vec![0; rules.goods.len()];
    for &(id, count) in goods {
        units[fixtures::good(rules, id)] = count;
    }
    units
}

/// The goods of every place, in store, in its jobs and counted as lost.
fn all_goods(rules: &Rules, state: &EconomyState) -> Vec<u64> {
    let mut total = units(rules, &[]);
    for place in &state.places {
        let jobs = place.trade.jobs.iter().map(|job| &job.stock);
        let stored = total_stored_goods(rules, place).unwrap();
        for held in jobs.chain([&stored, &place.counters.current.lost]) {
            total.iter_mut().zip(held).for_each(|(sum, n)| *sum += n);
        }
    }
    total
}

/// The man's slot in `old` holds no goods, opened food, jobs or vehicles, and the clergy, who own the church, have his hand cart.
fn assert_left_nothing(old: &PlaceState) {
    let emptied = &old.pops[0];
    let accounts = old
        .buildings
        .iter()
        .filter_map(|b| b.storehouse_accounts.as_ref());
    let pantry = &emptied.consumption.pantry_kcal;
    for held in accounts.map(|a| &a.pops[0]).chain([&emptied.stock, pantry]) {
        assert!(held.iter().all(|units| *units == 0));
    }
    assert!(emptied.consumption.stock_spoilage.is_empty());
    assert_eq!(emptied.clothing_state.balance_tenths, 0);
    assert!(old.trade.jobs.is_empty());
    assert!(old.trade.vehicles.iter().all(|vehicle| vehicle.pop != 0));
    let hand_cart = old.trade.vehicles.iter().find(|v| v.number == 1).unwrap();
    assert_eq!(hand_cart.pop, 1, "the church's owner");
}

/// Moves the man to the pop `to` and checks what holds wherever it is. Of his goods he takes 525 kg, dearest for their weight first:
/// all the butter and wine, 14 of 20 ale (no 15th fits) and, lighter, 5 of 10 seaweed. The oats and wood are heavier than what is
/// left. Three people keep 30 wine, so the other 50 go on, to their account.
fn move_with_assets(rules: &Rules, before: &EconomyState, to: (&str, usize)) -> EconomyState {
    let mut state = before.clone();
    let undo = state
        .move_character_head_named_with_rules(
            ("old", 0),
            to,
            MAN,
            rules,
            &ck_economy_consumption::CarriedAssets,
        )
        .unwrap();
    assert_loads(rules, &state);
    let (old, slot) = (&state.places[0], to.1);
    let place = usize::from(to.0 != "old");
    let (home, pop) = (&state.places[place], &state.places[place].pops[slot]);
    let mut expected = units(
        rules,
        &[("butter", 200), ("wine", 30), ("ale", 14), ("seaweed", 5)],
    );
    expected[fixtures::good(rules, "oats")] = 10;
    assert_eq!(pop.stock, expected);
    let accounts = |place: &PlaceState| {
        let house = place.buildings.iter().find(|b| b.kind == "storehouse");
        house.unwrap().storehouse_accounts.clone().unwrap().pops
    };
    assert_eq!(accounts(home)[slot], units(rules, &[("wine", 50)]));
    let key = |id: &str| u32::try_from(fixtures::good(rules, id)).unwrap();
    assert_eq!(pop.consumption.stock_spoilage.get(key("butter")), 2_000_000);
    assert_eq!(pop.consumption.pantry_kcal, units(rules, &[("oats", 900)]));
    assert_eq!(pop.consumption.pantry_spoilage.get(key("oats")), 300);
    assert_eq!(pop.consumption.salt_pantry_milli, 70);
    assert_eq!(pop.consumption.necessities_centi, 50);
    assert_eq!(pop.clothing_state.balance_tenths, 14);
    // The comfort set aside is backed by fuel, and he left his behind.
    assert_eq!(pop.consumption.comfort_milli, 0);
    let ox_cart = home.trade.vehicles.iter().find(|v| v.number == 2).unwrap();
    assert_eq!((ox_cart.pop as usize, ox_cart.free), (slot, true));

    assert_left_nothing(old);
    assert_eq!(all_goods(rules, &state), all_goods(rules, before));

    let mut undone = state.clone();
    undone.restore_character_move(&undo);
    assert_eq!(&undone, before);
    state
}

#[test]
fn a_last_person_moving_within_a_place_takes_a_cartload_and_the_rest_passes_on() {
    let (rules, before) = one_man_household();
    let state = move_with_assets(&rules, &before, ("old", 2));
    assert_eq!(state.places[1], before.places[1]);
    assert_eq!(state.places[0].trade.vehicles.len(), 2);
}

#[test]
fn a_last_person_moving_away_before_supper_takes_goods_pantry_and_cart_to_the_new_place() {
    let (rules, before) = one_man_household();
    let state = move_with_assets(&rules, &before, ("new", 0));
    assert_eq!(state.places[0].trade.vehicles.len(), 1);
    let left = supper_left(&state.supper, "old").unwrap();
    let taken = units(
        &rules,
        &[("butter", 200), ("wine", 80), ("ale", 14), ("seaweed", 5)],
    );
    assert!(left.values().any(|goods| *goods == taken));
}

/// The household above with 100 million more seaweed than the man can take or `old` has room for, and one field hand wanted in `new`
/// (place 0), where the clergy cannot be one. `old` is place 1.
fn one_man_wanted_elsewhere() -> (Rules, EconomyState) {
    let (mut rules, mut state) = one_man_household();
    (rules.hire_pm, rules.leave_pm) = (1000, 1000);
    let methods = |rules: &mut Rules, kind: &str| {
        let kind = rules.buildings.iter_mut().find(|b| b.id == kind);
        std::mem::take(&mut kind.unwrap().methods)
    };
    let mut demesne = methods(&mut rules, "demesne");
    demesne.truncate(1);
    demesne[0].jobs.retain(|job| job.id == "field_hands");
    demesne[0].jobs[0].places = 1;
    let mut monastery = methods(&mut rules, "monastery");
    monastery.retain(|method| method.id == "monastic_garden");
    for (kind, methods) in [("demesne", demesne), ("monastery", monastery)] {
        let kind = rules.buildings.iter_mut().find(|b| b.id == kind);
        kind.unwrap().methods = methods;
    }
    state.places[0].pops[0].stock[fixtures::good(&rules, "seaweed")] += 100_000_000;
    let church = &mut state.places[0].buildings[0];
    church.method_levels = vec![1];
    church.wage_offers.insert("monks".into(), 0);
    state.places[1].pops[0].kind = "clergy".into();
    let field = swap_tests::add_building(&rules, &mut state.places[1], "demesne", 1);
    let field = &mut state.places[1].buildings[field];
    field.method_levels = vec![1];
    field.wage_offers.insert("field_hands".into(), 100_000);
    for place in &mut state.places {
        prepare_test_people(place);
        let house = place.buildings.iter_mut().find(|b| b.kind == "storehouse");
        house.unwrap().fee_carries = vec![units(&rules, &[]); place.pops.len() + 1];
    }
    state.places.swap(0, 1);
    state.supper = SupperState::default();
    initialize_supper(&rules, &mut state, 14).unwrap();
    assert_loads(&rules, &state);
    (rules, state)
}

/// The man becomes a field hand in `new`, and what he could not take leaves his slot: no unit is missing, and what `old` had no room for
/// is counted as lost. The month checks its report against every place's stored goods itself, before anything here looks at the result.
#[test]
fn a_pop_emptied_by_the_monthly_hiring_leaves_nothing_in_its_slot() {
    let (rules, mut before) = one_man_wanted_elsewhere();
    let worked = &mut before.places[1].trade.worked_days_millionths;
    worked.insert((0, 0, "monks".into()), 1_000_000);
    let mut state = before.clone();
    let segments = month(&rules, &mut state);
    let (new, old) = (&state.places[0], &state.places[1]);
    assert_eq!((new.pops[1].workers, old.pops[0].workers), (1, 0));
    assert_left_nothing(old);
    assert!(old.trade.worked_days_millionths.is_empty());
    assert_eq!(all_goods(&rules, &state), all_goods(&rules, &before));
    let seaweed = fixtures::good(&rules, "seaweed");
    let (taken, lost) = (
        new.pops[1].stock[seaweed],
        old.counters.current.lost[seaweed],
    );
    assert!(taken > 0 && lost > 0);
    let (arrived, departed) = (
        &segments[1].entered["household goods arrived"],
        &segments[1].left["household goods departed"],
    );
    assert_eq!(*arrived, units(&rules, &[("hardwood", 2)]), "the job's");
    assert_eq!(departed[seaweed], taken + lost);
    // The month reports nothing to the count for supper, which noon takes only now, after it.
    assert_eq!(state.supper, before.supper);
    ck_economy_consumption::finish_noon(&mut state.supper, &rules, &state.places).unwrap();
    assert_loads(&rules, &state);
}

/// The man's part of a load of night soil goes with him. In the new home it fills a load, which the count to supper knows (CK-875).
#[test]
fn a_last_person_brings_what_is_eaten_towards_a_load_of_night_soil() {
    let (rules, mut before) = one_man_household();
    before.places[0].pops[0].consumption.night_soil_kcal = 50_000;
    before.places[1].pops[0].consumption.night_soil_kcal = 980_000;
    let mut state = before.clone();
    let undo = state
        .move_character_head_named_with_rules(
            ("old", 0),
            ("new", 0),
            MAN,
            &rules,
            &ck_economy_consumption::CarriedAssets,
        )
        .unwrap();
    assert_loads(&rules, &state);
    let soil = fixtures::good(&rules, "night_soil");
    let new = &state.places[1];
    assert_eq!(state.places[0].pops[0].consumption.night_soil_kcal, 0);
    assert_eq!(new.pops[0].consumption.night_soil_kcal, 30_000);
    assert_eq!(
        (new.pops[0].stock[soil], new.counters.current.produced[soil]),
        (1, 1)
    );
    state.restore_character_move(&undo);
    assert_eq!(state, before);
}

/// One of three takes a third of the unfinished load along, once, and what the new home has no room for is lost (CK-875).
#[test]
fn a_person_who_leaves_others_takes_their_part_of_a_load_of_night_soil() {
    let (mut rules, mut before) = one_man_household();
    let soil = fixtures::good(&rules, "night_soil");
    rules.goods[soil].pop_limit_milli = 4_000;
    people(&mut before.places[0].pops[0], 3);
    before.places[0].pops[0].consumption.night_soil_kcal = 150_000;
    before.places[1].pops[0].consumption.night_soil_kcal = 980_000;
    // Three people keep twelve loads. With their account too full for more, nobody is there to have the next one.
    for (held, lost) in [(0, 0), (12, 1)] {
        let new = &mut before.places[1];
        new.pops[0].stock[soil] = held;
        if held > 0 {
            swap_tests::account(new, 0, 0, soil, 100_000_000);
        }
        before.supper = SupperState::default();
        initialize_supper(&rules, &mut before, 14).unwrap();
        let mut state = before.clone();
        let undo = state
            .move_character_head_named_with_rules(
                ("old", 0),
                ("new", 0),
                MAN,
                &rules,
                &ck_economy_consumption::CarriedAssets,
            )
            .unwrap();
        assert_loads(&rules, &state);
        let (old, new) = (&state.places[0].pops[0], &state.places[1]);
        assert_eq!((old.workers, new.pops[0].workers), (2, 3));
        assert_eq!(old.consumption.night_soil_kcal, 100_000);
        assert_eq!(new.pops[0].consumption.night_soil_kcal, 30_000);
        assert_eq!(new.pops[0].stock[soil], held + 1 - lost);
        let counters = &new.counters.current;
        assert_eq!((counters.produced[soil], counters.lost[soil]), (1, lost));
        // The household keeps its goods and its opened food, as ever.
        assert_eq!(old.stock, before.places[0].pops[0].stock);
        state.restore_character_move(&undo);
        assert_eq!(state, before);
    }
}

/// The same move, where the count to supper cannot take one load more. By then the load is made and has found no room, and all of that is
/// put back (CK-926).
#[test]
fn a_move_whose_load_of_night_soil_cannot_be_counted_changes_nothing() {
    let (mut rules, mut before) = one_man_household();
    let soil = fixtures::good(&rules, "night_soil");
    rules.goods[soil].pop_limit_milli = 4_000;
    people(&mut before.places[0].pops[0], 3);
    before.places[0].pops[0].consumption.night_soil_kcal = 150_000;
    before.places[1].pops[0].consumption.night_soil_kcal = 980_000;
    before.places[1].pops[0].stock[soil] = 12;
    swap_tests::account(&mut before.places[1], 0, 0, soil, 100_000_000);
    before.supper = SupperState::default();
    initialize_supper(&rules, &mut before, 14).unwrap();
    let full = units(&rules, &[("night_soil", u64::MAX)]);
    for (reason, entering) in [("made from meals", true), ("moved goods lost", false)] {
        let mut before = before.clone();
        before
            .supper
            .interval_flow("new", reason, &full, entering)
            .unwrap();
        let mut state = before.clone();
        state
            .move_character_head_named_with_rules(
                ("old", 0),
                ("new", 0),
                MAN,
                &rules,
                &ck_economy_consumption::CarriedAssets,
            )
            .unwrap_err();
        assert_eq!(state, before, "{reason}");
    }
}

/// Where grain must be milled, the cart that a man leaves goes to those who have no food to eat, though their barley is worth more than
/// the cheese of the others. Where it is eaten as it is, the others are the needy. What fails later puts the cart back too (CK-926).
#[test]
fn a_cart_left_behind_goes_by_the_food_that_can_be_eaten_where_grain_is_milled() {
    for (rules, receiver) in [
        (fixtures::food_homes::marked(), 1),
        (fixtures::shipped(), 2),
    ] {
        assert_eq!(ck_economy::food_plan::milling_active(&rules), receiver == 1);
        let (rules, mut before) = one_man_household_by(rules);
        let [oats, barley, cheese] =
            ["oats", "barley", "cow_cheese"].map(|id| fixtures::good(&rules, id));
        let old = &mut before.places[0];
        // Nobody owns the church, and so it has no claim to the cart.
        swap_tests::own(old, 0, 1, 0);
        old.pops[1].kind = "peasant".into();
        for (pop, good) in [(1, barley), (2, cheese)] {
            let pop = &mut old.pops[pop];
            pop.stock[oats] = 0;
            pop.stock[good] = 2;
            pop.consumption.last_food_burn = 1_000_000;
        }
        before.supper = SupperState::default();
        initialize_supper(&rules, &mut before, 14).unwrap();
        let moved = |before: &EconomyState| {
            let mut state = before.clone();
            let undo = state.move_character_head_named_with_rules(
                ("old", 0),
                ("new", 0),
                MAN,
                &rules,
                &ck_economy_consumption::CarriedAssets,
            );
            (state, undo)
        };
        let (mut state, undo) = moved(&before);
        let cart = state.places[0].trade.vehicles.iter();
        let cart = cart.clone().find(|cart| cart.number == 1).unwrap();
        assert_eq!(cart.pop, receiver);
        assert_loads(&rules, &state);
        state.restore_character_move(&undo.unwrap());
        assert_eq!(state, before);

        // The goods that he takes cannot be counted, which shows only after the cart and the goods have passed on.
        let full = units(&rules, &[("butter", u64::MAX)]);
        before
            .supper
            .interval_flow("old", "goods taken to another place", &full, false)
            .unwrap();
        let (state, undo) = moved(&before);
        undo.unwrap_err();
        assert_eq!(state, before);
    }
}

/// Two peasants become labourers where they live. The load that their part fills is reported as made there, not as brought (CK-875).
#[test]
fn a_load_filled_by_a_move_within_a_place_is_no_transport() {
    let (mut rules, mut before) = one_man_wanted_elsewhere();
    let soil = fixtures::good(&rules, "night_soil");
    rules.goods[soil].pop_limit_milli = 4_000;
    let mut field = before.places[0].buildings.pop().unwrap();
    for pop in &mut before.places[0].pops {
        pop.employment.pop();
    }
    let place = &mut before.places[1];
    field.employment = vec![Employment::default(); place.pops.len()];
    field.herds = vec![0; rules.herd_species.len()];
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    place.pops[0].kind = "peasant".into();
    people(&mut place.pops[0], 2);
    place.pops[0].consumption.night_soil_kcal = 37_500;
    place.pops[2].kind = "labourer".into();
    people(&mut place.pops[2], 0);
    place.pops[2].cells.men.children = 2;
    place.pops[2].dependents = 2;
    place.pops[2].consumption.night_soil_kcal = 980_000;
    place.buildings.push(field);
    prepare_test_people(place);
    for full in [false, true] {
        let place = &mut before.places[1];
        if full {
            // The surplus may go to every other home and store, so all hold far more than they may, whatever goes in rent. The movers
            // bring no load that was made before.
            for pop in &mut place.pops[1..] {
                pop.stock[soil] = 100_000_000;
            }
            for building in &mut place.buildings {
                if building.storehouse_accounts.is_none() {
                    building.stock[soil] = 100_000_000;
                }
            }
            swap_tests::account(place, 1, 2, soil, 100_000_000);
        }
        let mut state = before.clone();
        let segments = month(&rules, &mut state);
        let place = &state.places[1];
        let parts: Vec<_> = place
            .pops
            .iter()
            .map(|pop| pop.consumption.night_soil_kcal)
            .collect();
        assert_eq!(parts, [0, 0, 17_500]);
        let lost = u64::from(full);
        let segment = &segments[1];
        assert_eq!(segment.entered["made from meals"][soil], 1);
        let homes: Vec<_> = place.pops.iter().map(|pop| pop.stock[soil]).collect();
        let stores: Vec<_> = place.buildings.iter().map(|b| b.stock[soil]).collect();
        let lost_now = segment.left["moved goods lost"][soil];
        assert_eq!(lost_now, lost, "homes {homes:?}, stores {stores:?}");
        assert_eq!(segment.entered["household goods arrived"][soil], 0);
        assert_eq!(segment.left["household goods departed"][soil], 0);
        // Rent and the storehouse's fee are taken of the great stocks, and nobody has room for them.
        let paid = segment.left["rent paid"][soil] + segment.left["fees paid"][soil];
        let received =
            segment.entered["rent received"][soil] + segment.entered["fees received"][soil];
        let closing = segment.opening[soil] + 1 + received - lost - paid;
        assert_eq!(segment.closing[soil], closing);
        assert_eq!(place.counters.current.lost[soil], lost + paid - received);
    }
}
