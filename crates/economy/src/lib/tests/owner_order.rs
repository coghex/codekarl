//! Goods that do not fit follow the owner's order (nobles-food r196, CK-661).

use super::*;
use crate::{
    fixtures::{good, place},
    fuel::surplus::tests::{flat_rules, four_homes},
    last_person_assets::pass_on_left_assets,
    swap_tests::{account, add_building, own, small, storehouse},
};

/// The shipped rules with one millilitre to a unit of grain, so room is a number of units. Peas fill stores and feed nobody.
pub(crate) fn unit_rules() -> Rules {
    let mut rules = shipped_rules();
    make_units(&mut rules, &["oats", "barley"]);
    rules
}

/// Give these goods one millilitre to a unit, and peas to fill stores with, which feed nobody.
fn make_units(rules: &mut Rules, goods: &[&str]) {
    for id in goods.iter().chain(&["peas_beans"]) {
        let index = good(rules, id);
        rules.goods[index].volume_ml = 1;
        rules.goods[index].stacked_outside = false;
        rules.goods[index].pop_limit_milli = 1_000_000_000;
    }
    let filler = good(rules, "peas_beans");
    rules.goods[filler].kcal = 0;
}

/// Fuel rules without heating, in which a load of hardwood takes one millilitre.
pub(crate) fn wood_rules() -> Rules {
    let mut rules = flat_rules();
    make_units(&mut rules, &["hardwood"]);
    rules
}

/// Single-person pops of these kinds with full personal stores.
pub(crate) fn full_pops(rules: &Rules, kinds: &[&str]) -> PlaceState {
    let mut place = place(rules, kinds.len());
    small(&mut place, 1);
    for (index, kind) in kinds.iter().enumerate() {
        place.pops[index].kind = (*kind).into();
        pop_room(rules, &mut place, index, 0);
    }
    place
}

/// Leave a pop's personal store room for `room` more units.
pub(crate) fn pop_room(rules: &Rules, place: &mut PlaceState, pop: usize, room: u64) {
    let filler = good(rules, "peas_beans");
    let pop = &mut place.pops[pop];
    let (_, capacity) = pop_store_limits(rules, pop.workers + pop.dependents, filler).unwrap();
    pop.stock[filler] = 0;
    let held = pop.stock.iter().sum::<u64>();
    pop.stock[filler] = u64::try_from(capacity).unwrap() - held - room;
}

/// A building of one working level that `owner` holds alone, with room for `room` units.
pub(crate) fn owned(
    rules: &Rules,
    place: &mut PlaceState,
    kind: &str,
    owner: u32,
    room: u64,
) -> usize {
    let index = add_building(rules, place, kind, 1);
    let building = &mut place.buildings[index];
    building.heir = Some(owner);
    if matches!(kind, "barn" | "granary") {
        building.storage = Some(StorageIdentity {
            owner_type: "peasant".into(),
        });
        assert!(building.employment[0].add_sex_job("keepers", population::Sex::Man, 1));
    } else {
        building.method_levels[0] = 1;
    }
    building_room(rules, place, index, room);
    index
}

pub(crate) fn building_room(rules: &Rules, place: &mut PlaceState, index: usize, room: u64) {
    let filler = good(rules, "peas_beans");
    let building = &mut place.buildings[index];
    building.stock[filler] = u64::try_from(receipt_capacity_ml(rules, building).unwrap()).unwrap()
        - building.stock.iter().sum::<u64>()
        + building.stock[filler]
        - room;
}

/// A storehouse that `owner` holds alone, with room for `room` units of grain.
pub(crate) fn owned_house(rules: &Rules, place: &mut PlaceState, owner: u32, room: u64) -> usize {
    let filler = good(rules, "peas_beans");
    let house = storehouse(rules, place);
    let building = &mut place.buildings[house];
    building.heir = Some(owner);
    building.stock[filler] = 36_000_000 - room;
    building.storehouse_accounts.as_mut().unwrap().communal[filler] = 36_000_000 - room;
    house
}

pub(crate) fn account_units(place: &PlaceState, house: usize, pop: usize, good: usize) -> u64 {
    let accounts = place.buildings[house].storehouse_accounts.as_ref();
    accounts.unwrap().pops[pop][good]
}

/// Settle one lot from a building and return the units counted as lost.
pub(crate) fn settle(
    rules: &Rules,
    place: &mut PlaceState,
    source: usize,
    account_pop: Option<usize>,
    lot: food_credit::CreditLot,
    record_food: bool,
) -> u64 {
    let oats = good(rules, "oats");
    let mut ledger = PlaceProductionLedger::new("fixture", rules.goods.len(), 0);
    settle_overflow_credited(
        rules,
        &food_plan::AlmsDay::default(),
        &mut place.pops,
        &mut place.buildings,
        source,
        oats,
        &[(account_pop, lot)],
        &mut place.counters,
        &mut ledger,
        record_food,
    )
    .unwrap();
    assert_eq!(place.counters.current.losses, ledger.lost[oats]);
    ledger.lost[oats]
}

pub(crate) fn plain(units: u64) -> food_credit::CreditLot {
    food_credit::CreditLot::new(units, 0).unwrap()
}

#[test]
fn a_farms_surplus_fills_its_owners_barn_before_a_voucher() {
    let rules = unit_rules();
    let oats = good(&rules, "oats");
    // The farm's own output, then the owner's wage: both take the same order.
    for account_pop in [None, Some(0)] {
        for (room, stored, voucher) in [(100, 80, 0), (0, 0, 80)] {
            let mut place = full_pops(&rules, &["peasant", "clergy"]);
            let farm = owned(&rules, &mut place, "farm", 0, 0);
            let house = owned_house(&rules, &mut place, 1, 100);
            let barn = owned(&rules, &mut place, "barn", 0, room);
            assert_eq!(
                settle(&rules, &mut place, farm, account_pop, plain(80), false),
                0
            );
            assert_eq!(place.buildings[barn].stock[oats], stored);
            assert_eq!(account_units(&place, house, 0, oats), voucher);
        }
    }
}

#[test]
fn a_pop_fills_its_own_storehouse_before_another() {
    let rules = unit_rules();
    let oats = good(&rules, "oats");
    let mut place = full_pops(&rules, &["peasant", "clergy"]);
    let farm = owned(&rules, &mut place, "farm", 0, 0);
    let other = owned_house(&rules, &mut place, 1, 100);
    let own_house = owned_house(&rules, &mut place, 0, 100);
    assert_eq!(settle(&rules, &mut place, farm, None, plain(120), false), 0);
    assert_eq!(account_units(&place, own_house, 0, oats), 100);
    assert_eq!(account_units(&place, other, 0, oats), 20);
}

#[test]
fn a_worker_who_owns_nothing_takes_a_voucher_before_the_workplace() {
    let rules = unit_rules();
    let oats = good(&rules, "oats");
    let mut place = full_pops(&rules, &["peasant", "labourer"]);
    let payer = owned(&rules, &mut place, "farm", 0, 0);
    let workplace = owned(&rules, &mut place, "farm", 0, 100);
    place.buildings[workplace].employment[1].workers = 1;
    let house = owned_house(&rules, &mut place, 0, 30);
    assert_eq!(
        settle(&rules, &mut place, payer, Some(1), plain(80), false),
        0
    );
    assert_eq!(account_units(&place, house, 1, oats), 30);
    assert_eq!(place.buildings[workplace].stock[oats], 50);
}

#[test]
fn a_buildings_own_output_goes_to_its_owners_with_its_food_and_age() {
    let rules = unit_rules();
    let oats = good(&rules, "oats");
    let key = u32::try_from(oats).unwrap();
    for record_food in [true, false] {
        let mut place = full_pops(&rules, &["peasant", "peasant", "labourer"]);
        pop_room(&rules, &mut place, 0, 20);
        pop_room(&rules, &mut place, 1, 12);
        pop_room(&rules, &mut place, 2, 9);
        let farm = owned(&rules, &mut place, "farm", 0, 10);
        place.buildings[farm].heir = None;
        own(&mut place, farm, 0, 3);
        own(&mut place, farm, 1, 1);
        // The two peasant pops are the same size, so the barn is half each one's.
        let barn = owned(&rules, &mut place, "barn", 0, 4);
        place.buildings[barn].heir = None;
        // Alms come after both owners' parts. If the first owner's leftovers went out first, they would take room in the second owner's
        // home, and its own part would end in this barn.
        let second_barn = owned(&rules, &mut place, "barn", 1, 100);
        // The second owner has no food, so its home takes alms, after the labourer's.
        assert_eq!(
            alms_order(&rules, &food_plan::AlmsDay::default(), &place.pops, &[]).unwrap(),
            [2, 0, 1],
            "the second owner is eligible for alms"
        );
        let lot = food_credit::CreditLot {
            units: 60,
            per_unit: 2,
            extra: 57,
            spoilage_age: 600_000,
            owner_move: None,
            own_make: true,
        };
        // The farm keeps 10. Of the other 50, 38 are the first owner's: 20 go home, 4 in the barn. The second owner's 12 all go
        // home. The first owner's 14 left feed the labourer with 9, and 5 are lost.
        assert_eq!(settle(&rules, &mut place, farm, None, lot, record_food), 5);
        assert_eq!(
            place.pops.iter().map(|p| p.stock[oats]).collect::<Vec<_>>(),
            [20, 12, 9]
        );
        assert_eq!(place.buildings[farm].stock[oats], 10);
        assert_eq!(place.buildings[barn].stock[oats], 4);
        assert_eq!(place.buildings[second_barn].stock[oats], 0);
        assert_eq!(place.buildings[farm].monthly_make.get(&key), Some(&10));
        assert!(place.buildings[barn].monthly_make.is_empty());
        let ages = [farm, barn].map(|b| {
            let state = &place.buildings[b].recipe_state;
            state.stock_spoilage.get(key)
        });
        assert_eq!(ages, [100_000, 40_000]);
        let ages = place
            .pops
            .iter()
            .map(|pop| pop.consumption.stock_spoilage.get(key))
            .collect::<Vec<_>>();
        assert_eq!(ages, [200_000, 120_000, 90_000]);
        // The farm's 30 kcal split 23 and 7, the first owner's 60 at home, the barn's 12 split 6 and 6, the second owner's 33 at
        // home, the labourer's 27: the lot's 177 less the 15 of the 5 units lost.
        let food = place
            .pops
            .iter()
            .map(|pop| pop.consumption.food_history.expected_kcal())
            .collect::<Vec<_>>();
        assert_eq!(food, if record_food { [89, 46, 27] } else { [0; 3] });
        assert!(
            place
                .pops
                .iter()
                .all(|pop| pop.counters.current.losses == 0)
        );
    }
}

#[test]
fn an_ownerless_building_keeps_its_own_route() {
    let rules = unit_rules();
    let oats = good(&rules, "oats");
    let mut place = full_pops(&rules, &["peasant", "labourer"]);
    pop_room(&rules, &mut place, 1, 5);
    let ruin = owned(&rules, &mut place, "farm", 0, 10);
    place.buildings[ruin].abandoned = true;
    let barn = owned(&rules, &mut place, "barn", 0, 100);
    let house = owned_house(&rules, &mut place, 0, 7);
    assert_eq!(settle(&rules, &mut place, ruin, None, plain(30), false), 8);
    assert_eq!(place.buildings[ruin].stock[oats], 10);
    assert_eq!(place.pops[1].stock[oats], 5);
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.communal[oats], 7);
    assert!(accounts.pops.iter().all(|pop| pop[oats] == 0));
    assert_eq!(place.buildings[barn].stock[oats], 0);
}

#[test]
fn pay_stays_pay_wherever_it_lands() {
    let mut rules = unit_rules();
    let oats = good(&rules, "oats");
    let kcal = rules.goods[oats].kcal;
    let unit = u128::from(kcal);
    let wright = rules.buildings.iter_mut().find(|item| item.id == "wright");
    wright.unwrap().methods[0].recipes[0]
        .outputs_milli
        .insert("oats".into(), 1);
    // A wright's shop whose owner has a share in the second storehouse only. The first one is full.
    let fixture = || {
        let mut place = full_pops(&rules, &["peasant", "peasant", "labourer"]);
        let shop = add_building(&rules, &mut place, "wright", 1);
        place.buildings[shop].opening_owner = Some(0);
        owned_house(&rules, &mut place, 2, 0);
        let second = owned_house(&rules, &mut place, 0, 10);
        (place, shop, second)
    };
    let (mut place, shop, second) = fixture();
    pop_room(&rules, &mut place, 2, 5);
    let barn = owned(&rules, &mut place, "barn", 0, 20);
    place.buildings[barn].heir = None;
    let mut lot = food_credit::CreditLot::new(40, 40 * kcal).unwrap();
    lot.owner_move = Some(1_000);
    assert_eq!(settle(&rules, &mut place, shop, Some(0), lot, true), 5);
    assert_eq!(place.buildings[barn].stock[oats], 20);
    assert_eq!(account_units(&place, second, 0, oats), 10);
    assert_eq!(place.pops[2].stock[oats], 5);
    // The barn's food is both peasants'. The account's food was already the owner's, and the other 30 units left its holding.
    let food = |place: &PlaceState| {
        place
            .pops
            .iter()
            .map(|pop| {
                let eaten = &pop.consumption;
                (
                    eaten.food_history.expected_kcal() / unit,
                    eaten.food_out_history.expected_kcal() / unit,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(food(&place), [(10, 30), (10, 0), (5, 0)]);
    assert_eq!(place.buildings[shop].earnings.figures().0, 10_000);

    // A hired worker's 40 units are income in full, though 10 fit in an account and 30 are lost.
    let (mut place, shop, second) = fixture();
    place.buildings[shop].stock[oats] = 40;
    let mut prices = vec![0; rules.goods.len()];
    prices[oats] = 1_000;
    let mut pending = Vec::new();
    settle_claim_class(
        &rules,
        &prices,
        &mut place.pops,
        &mut place.buildings[shop],
        &mut vec![0; rules.goods.len()],
        &mut [0, 0, 40_000],
        true,
        shop,
        &mut pending,
    )
    .unwrap();
    let (_, _, lots) = pending.pop().unwrap();
    let (pop, lot) = lots.into_iter().next().unwrap();
    assert_eq!((pop, lot.units), (Some(2), 40));
    assert_eq!(settle(&rules, &mut place, shop, pop, lot, true), 30);
    assert_eq!(account_units(&place, second, 2, oats), 10);
    assert_eq!(food(&place)[2].0, 10);
    assert_eq!(place.buildings[shop].earnings.figures().0, 40_000);
}

#[test]
fn what_the_caller_leaves_out_receives_nothing_and_alms_count_every_account() {
    let rules = unit_rules();
    let oats = good(&rules, "oats");
    // A closing: the debtor is a monastery, held by the giver or by the former owner, whose staff the giver is.
    for holder in [0, 1] {
        let mut place = full_pops(&rules, &["clergy", "labourer", "labourer"]);
        pop_room(&rules, &mut place, 1, 100);
        pop_room(&rules, &mut place, 2, 5);
        let debtor = owned(&rules, &mut place, "monastery", holder, 100);
        place.buildings[debtor].employment[0].workers = 1;
        let house = owned_house(&rules, &mut place, holder, 100);
        for (left_out, account, lost) in [(debtor, 20, 0), (house, 0, 0)] {
            let mut place = place.clone();
            let left = route_pop_surplus_excluding(
                &rules,
                &food_plan::AlmsDay::default(),
                &mut place.pops,
                &mut place.buildings,
                0,
                oats,
                20,
                Some(left_out),
                &[1],
                &mut spoilage::Ages::default(),
            );
            assert_eq!(left.unwrap(), lost);
            assert_eq!(account_units(&place, house, 0, oats), account);
            assert_eq!(place.buildings[left_out].stock[oats], 0);
            assert_eq!(place.pops[1].stock[oats], 0);
        }
        building_room(&rules, &mut place, debtor, 100);
        place.buildings[house].method_levels = vec![0; 3];
        let left = route_pop_surplus_excluding(
            &rules,
            &food_plan::AlmsDay::default(),
            &mut place.pops,
            &mut place.buildings,
            0,
            oats,
            20,
            Some(debtor),
            &[1],
            &mut spoilage::Ages::default(),
        );
        assert_eq!(left.unwrap(), 15);
        assert_eq!(place.buildings[debtor].stock[oats], 0);
        assert_eq!([1, 2].map(|pop: usize| place.pops[pop].stock[oats]), [0, 5]);
    }

    let mut place = full_pops(&rules, &["peasant", "peasant"]);
    owned_house(&rules, &mut place, 0, 10);
    let second = owned_house(&rules, &mut place, 0, 10);
    account(&mut place, second, 0, oats, 1);
    assert_eq!(
        alms_order(
            &rules,
            &food_plan::AlmsDay::default(),
            &place.pops,
            &storehouse_accounts(&place.buildings)
        )
        .unwrap(),
        [1, 0]
    );
}

#[test]
fn workshops_and_lumber_camps_take_only_their_own_goods() {
    let rules = unit_rules();
    let oats = good(&rules, "oats");
    let give = |place: &mut PlaceState, giver: usize, good: usize, units: u64| {
        route_pop_surplus_excluding(
            &rules,
            &food_plan::AlmsDay::default(),
            &mut place.pops,
            &mut place.buildings,
            giver,
            good,
            units,
            None,
            &[],
            &mut spoilage::Ages::default(),
        )
        .unwrap()
    };
    let target = |place: &PlaceState, index: usize, good: usize| {
        building_target_cap(&rules, &place.buildings[index], good).unwrap()
    };

    // The smithy uses wrought iron and makes iron tools. The pile makes charcoal and has no use for it.
    for (kind, id, uses) in [
        ("smithy", "wrought_iron", true),
        ("smithy", "iron_tools", true),
        ("charcoal_pile", "charcoal", false),
    ] {
        let own_good = good(&rules, id);
        let mut place = full_pops(&rules, &["peasant"]);
        let workshop = owned(&rules, &mut place, kind, 0, 100_000);
        // A target needs a standing level.
        place.buildings[workshop].level_records = vec![level(0, 0, None, 13)].into();
        // What it only uses enters beside two months of its own make (CK-821), so nothing else fills its store here.
        place.buildings[workshop].stock[good(&rules, "peas_beans")] = 0;
        let barn = owned(&rules, &mut place, "barn", 0, 100_000);
        assert_eq!(target(&place, workshop, own_good) > 0, uses, "{id}");
        assert_eq!(target(&place, workshop, oats), 0);
        assert_eq!(give(&mut place, 0, own_good, 1), 0);
        assert_eq!(give(&mut place, 0, oats, 60), 0);
        let held = |index: usize| {
            let stock = &place.buildings[index].stock;
            (stock[own_good], stock[oats])
        };
        assert_eq!([held(workshop), held(barn)], [(1, 0), (0, 60)], "{id}");
    }

    // The smithy's part goes to the owner's two farms by their shares, and only then to the barn.
    for (room, farms, barn_units) in [(100, 30, 0), (20, 20, 20)] {
        let mut place = full_pops(&rules, &["peasant"]);
        let smithy = owned(&rules, &mut place, "smithy", 0, 100);
        let first = owned(&rules, &mut place, "farm", 0, room);
        let second = owned(&rules, &mut place, "farm", 0, room);
        let barn = owned(&rules, &mut place, "barn", 0, 100);
        assert_eq!(give(&mut place, 0, oats, 60), 0);
        assert_eq!(
            [smithy, first, second, barn].map(|index| place.buildings[index].stock[oats]),
            [0, farms, farms, barn_units]
        );
    }

    // A worker who owns nothing gives nothing to the lumber camp he works at; the monastery gets it.
    let mut place = full_pops(&rules, &["peasant", "labourer", "clergy"]);
    let camp = owned(&rules, &mut place, "lumber_camp", 0, 100);
    place.buildings[camp].employment[1].workers = 1;
    let monastery = owned(&rules, &mut place, "monastery", 2, 100);
    assert_eq!(give(&mut place, 1, oats, 20), 0);
    assert_eq!(
        [camp, monastery].map(|index| place.buildings[index].stock[oats]),
        [0, 20]
    );
}

#[test]
fn a_camps_wood_covers_the_homes_before_its_owners_stores_and_the_stack() {
    let rules = wood_rules();
    let wood = good(&rules, "hardwood");
    let key = u32::try_from(wood).unwrap();
    // To 31 October the owner's 90 people lack 503 loads and the labourers 17. With no room anywhere the rest is stacked.
    for (owner_room, barn_room, expected) in [(510, 40, [7, 30, 0]), (503, 0, [0, 0, 37])] {
        let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
        place.pops.remove(3);
        place.pops.remove(1);
        place.buildings[camp].employment.truncate(2);
        let barn = owned(&rules, &mut place, "barn", 0, barn_room);
        pop_room(&rules, &mut place, 0, owner_room);
        pop_room(&rules, &mut place, 1, if barn_room > 0 { 40 } else { 17 });
        let kept = place.buildings[camp].stock[wood];
        let mut output = vec![0; rules.goods.len()];
        output[wood] = 503 + 17 + 37;
        let mut ledger =
            PlaceProductionLedger::new("fixture", rules.goods.len(), rules.herd_species.len());
        route_daily_raw(
            &rules,
            &mut place,
            camp,
            &output,
            fixtures::noon(769, 12, 1),
            &mut ledger,
        )
        .unwrap();
        let [home, stored, stacked] = expected;
        assert_eq!(place.pops[0].stock[wood], 100 + 503 + home);
        assert_eq!(place.pops[1].stock[wood], 50 + 17);
        assert_eq!(place.buildings[barn].stock[wood], stored);
        assert_eq!(place.buildings[camp].stock[wood], kept + stacked);
        assert_eq!(place.buildings[camp].monthly_make.get(&key), None);
        assert_eq!(ledger.lost[wood], 0);
    }
}

#[test]
fn a_pop_with_nobody_left_puts_nothing_on_account() {
    let rules = unit_rules();
    let oats = good(&rules, "oats");
    // The storehouse has room, and a pop with people would have an account there.
    let fixture = || {
        let mut place = full_pops(&rules, &["peasant", "clergy", "labourer"]);
        pop_room(&rules, &mut place, 2, 5);
        let church = owned(&rules, &mut place, "monastery", 1, 10);
        let house = owned_house(&rules, &mut place, 1, 100);
        (place, church, house)
    };
    let (mut place, church, house) = fixture();
    let farm = owned(&rules, &mut place, "farm", 0, 7);
    let mut age = spoilage::Ages::default();
    let (pops, buildings) = (&mut place.pops, &mut place.buildings);
    let left = route_past_account(
        &rules,
        &food_plan::AlmsDay::default(),
        pops,
        buildings,
        0,
        oats,
        25,
        &mut age,
    );
    assert_eq!(left.unwrap(), 3);
    assert_eq!(place.buildings[farm].stock[oats], 7);
    assert_eq!(place.buildings[church].stock[oats], 10);
    assert_eq!(place.pops[2].stock[oats], 5);
    assert_eq!(account_units(&place, house, 0, oats), 0);

    // What it still holds, in store and on account, and the cargo of its trip.
    for cargo in [false, true] {
        let (mut place, church, house) = fixture();
        let gone = &mut place.pops[0];
        gone.stock.fill(0);
        gone.cells = population::Population::default();
        (gone.workers, gone.dependents) = (0, 0);
        let lost = if cargo {
            let mut age = spoilage::Ages::default();
            expedition::receive_goods(&rules, &mut place, 0, oats, 20, &mut age).unwrap()
        } else {
            place.pops[0].stock[oats] = 12;
            account(&mut place, house, 0, oats, 8);
            pass_on_left_assets(&rules, &mut place, 0).unwrap()[oats]
        };
        assert_eq!(lost, 5);
        assert_eq!(place.buildings[church].stock[oats], 10);
        assert_eq!(place.pops[2].stock[oats], 5);
        assert_eq!(place.pops[0].stock[oats], 0);
        assert_eq!(account_units(&place, house, 0, oats), 0);
    }
}

#[test]
fn ck894_grain_that_must_be_milled_is_no_alms() {
    let mut rules = unit_rules();
    let oats = good(&rules, "oats");
    for (marked, lost) in [(false, 0), (true, 5)] {
        if marked {
            food_plan::tests::mark(&mut rules.goods[oats]);
        }
        let mut place = full_pops(&rules, &["peasant", "labourer"]);
        pop_room(&rules, &mut place, 1, 10);
        let left = route_pop_surplus(
            &rules,
            &food_plan::AlmsDay::default(),
            &mut place.pops,
            &mut place.buildings,
            0,
            oats,
            5,
        );
        assert_eq!(left.unwrap(), lost);
        assert_eq!(place.pops[1].stock[oats], 5 - lost);
    }
}
