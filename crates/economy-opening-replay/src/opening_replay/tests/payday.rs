//! Monthly distribution witnesses, on the pay boundary directly.

use super::*;
use crate::{StorageIdentity, receipt_capacity_ml, spoilage::Ages};
use ck_sim::exact_ratio::ExactRatio;

pub(super) fn def_mut<'a>(rules: &'a mut Rules, kind: &str) -> &'a mut crate::BuildingType {
    rules
        .buildings
        .iter_mut()
        .find(|def| def.id == kind)
        .unwrap()
}

pub(super) fn staffed(place: &mut PlaceState, b: usize, p: usize, job: &str, workers: u64) {
    let entry = Employment {
        workers,
        jobs: BTreeMap::from([(job.into(), workers)]),
        ..Employment::default()
    };
    place.buildings[b].employment[p] = entry.clone();
    place.pops[p].employment[b] = entry;
}

pub(super) fn working_building(
    rules: &Rules,
    place: &mut PlaceState,
    kind: &str,
    method: usize,
    levels: u32,
) -> usize {
    let b = add_building(rules, place, kind, levels);
    place.buildings[b].method_levels[method] = levels;
    sync_levels(rules, &mut place.buildings[b]);
    b
}

pub(super) fn fixture(rules: &Rules, kind: &str, method: usize, count: usize) -> PlaceState {
    let mut place = place(rules, count.min(3));
    if count > 3 {
        place.pops.resize(count, place.pops[2].clone());
    }
    for pop in &mut place.pops {
        pop.cells = crate::population::Population::default();
    }
    let b = working_building(rules, &mut place, kind, method, 1);
    place.buildings[b].heir = Some(u32::try_from(count - 1).unwrap());
    let def = rules.buildings.iter().find(|def| def.id == kind).unwrap();
    let job = &def.methods[method].jobs[0].id;
    staffed(&mut place, b, 0, job, 1);
    place
}

fn pay(
    rules: &Rules,
    place: &mut PlaceState,
    payday: &mut Payday,
    make: &mut MonthMake,
) -> PlaceLedger {
    pay_on(rules, place, payday, make, date(769, 1, 1, 0))
}

fn pay_on(
    rules: &Rules,
    place: &mut PlaceState,
    payday: &mut Payday,
    make: &mut MonthMake,
    day: Date,
) -> PlaceLedger {
    let mut ledger = PlaceLedger::new(rules, place).unwrap();
    let receipts = Receipts::new(rules, place);
    make.part.begin_day(day);
    payday
        .pay(rules, place, day, make, &mut ledger, &receipts)
        .unwrap();
    let counts = make.kept.iter().chain(&make.made).flatten();
    assert!(counts.copied().all(|units| units == 0));
    assert!((0..place.buildings.len()).all(|building| make.part.foods(building).is_empty()));
    ledger.finish(rules, place).unwrap();
    ledger
}

fn make_and_pay(
    rules: &Rules,
    place: &mut PlaceState,
    payday: &mut Payday,
    g: usize,
    amount: u64,
) -> PlaceLedger {
    let mut make = made_and_kept(rules, place, &[(0, g, amount)]);
    place.buildings[0].stock[g] += amount;
    pay(rules, place, payday, &mut make)
}

#[test]
fn worker_carry_survives_twelve_months() {
    let mut rules = shipped();
    def_mut(&mut rules, "farm").labour_share_pm = 400;
    let g = good(&rules, "oats");
    let mut place = fixture(&rules, "farm", 0, 2);
    let mut payday = Payday::new(&rules, &place);
    let mut paid = Vec::new();
    let mut make = MonthMake::new(&rules, &place).unwrap();
    for month in 1..=12 {
        let before = place.pops[0].stock[g];
        add_make(&mut make, 0, g, 1);
        place.buildings[0].stock[g] += 1;
        let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
        let receipts = Receipts::new(&rules, &place);
        payday
            .pay(
                &rules,
                &mut place,
                date(769, month, 1, 0),
                &mut make,
                &mut ledger,
                &receipts,
            )
            .unwrap();
        ledger.finish(&rules, &place).unwrap();
        if place.pops[0].stock[g] > before {
            paid.push(month);
        }
    }
    assert_eq!(paid, [3, 5, 8, 10]);
    assert_eq!(place.pops[0].stock[g], 4);
    assert_eq!(place.pops[1].stock[g], 8);
    assert_eq!(make.part.owed(0, g), [800_000_000, 0]);
}

#[test]
fn protection_precedes_shares_and_paid_ages_are_proportional() {
    let mut rules = shipped();
    let def = def_mut(&mut rules, "farm");
    def.labour_share_pm = 400;
    let m = def
        .methods
        .iter()
        .position(|m| m.id == "butter_making")
        .unwrap();
    def.methods[m].recipes = vec![crate::Recipe {
        input: crate::RecipeInput::Good("oats".into()),
        input_units: 1,
        input_denominator: 1,
        work_milli: 6000,
        outputs_milli: BTreeMap::from([("butter".into(), 1000)]),
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        season: None,
    }];
    def.methods[m].containers_per_output.clear();
    let g = good(&rules, "oats");
    let key = u32::try_from(g).unwrap();
    let mut place = fixture(&rules, "farm", m, 2);
    let mut payday = Payday::new(&rules, &place);
    place.buildings[0].stock[g] = 10;
    place.buildings[0]
        .recipe_state
        .stock_spoilage
        .set(key, 500_000);
    let stock = stock_rows(&place).unwrap();
    let protection = compute_protection(&rules, &place, &stock, 769, None).unwrap();
    assert_eq!(protection.free[&Holding::Building(0)][g], 5);
    // The workers have 3 of the 8 from the day they were made, and the reserve falls on what the owners get.
    let mut make = made_and_kept(&rules, &place, &[(0, g, 8)]);
    pay(&rules, &mut place, &mut payday, &mut make);
    assert_eq!(
        (
            place.pops[0].stock[g],
            place.pops[1].stock[g],
            place.buildings[0].stock[g]
        ),
        (3, 2, 5)
    );
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(key), 150_000);
    assert_eq!(place.pops[1].consumption.stock_spoilage.get(key), 100_000);
    assert_eq!(
        place.buildings[0].recipe_state.stock_spoilage.get(key),
        250_000
    );
}

#[test]
fn replacement_receipts_are_never_paid_as_make() {
    let mut rules = shipped();
    let g = good(&rules, "cow_milk");
    rules.goods[g].spoil_ppm = 1_000_000;
    let m = def_mut(&mut rules, "farm")
        .methods
        .iter()
        .position(|m| m.id == "butter_making")
        .unwrap();
    let method = &mut def_mut(&mut rules, "farm").methods[m];
    method.recipes = vec![crate::Recipe {
        input: crate::RecipeInput::Good("cow_milk".into()),
        input_units: 1,
        input_denominator: 1,
        work_milli: 50,
        outputs_milli: BTreeMap::from([("butter".into(), 1000)]),
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        season: None,
    }];
    method.containers_per_output.clear();
    let mut place = fixture(&rules, "farm", m, 2);
    let source = add_building(&rules, &mut place, "farm", 0);
    let mut payday = Payday::new(&rules, &place);
    place.buildings[0].stock[g] = 10;
    let mut make = made_and_kept(&rules, &place, &[(0, g, 10)]);
    let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
    // A neutral building spoilage multiplier makes the ten made units expire.
    def_mut(&mut rules, "farm")
        .spoil_pm
        .goods
        .insert("cow_milk".into(), 1000);
    losses::spoil(
        &rules,
        &mut place,
        &mut make,
        &mut ledger,
        &mut Pantries::default(),
        &caps::CapTable::default(),
    )
    .unwrap();
    assert_eq!(place.buildings[0].stock[g], 0);
    assert_eq!(make.kept[0][g], 0);
    ledger.finish(&rules, &place).unwrap();
    // The churner has no target for fresh food (CK-775), so what replaces the milk is milk that keeps.
    rules.goods[g].spoil_ppm = 0;
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(receipts.route(&rules, &place, source, g, 10).unwrap(), 0);
    receipts.commit(&rules, &mut place, &mut make).unwrap();
    assert_eq!(place.buildings[0].stock[g], 10);
    assert_eq!(make.kept[0][g], 0);
    pay(&rules, &mut place, &mut payday, &mut make);
    assert_eq!(place.buildings[0].stock[g], 10);
    assert!(place.pops.iter().all(|pop| pop.stock[g] == 0));
}

#[test]
fn worker_ties_and_zero_weights_follow_pop_order() {
    let mut rules = shipped();
    def_mut(&mut rules, "farm").labour_share_pm = 1000;
    let g = good(&rules, "oats");
    let mut place = fixture(&rules, "farm", 0, 4);
    staffed(&mut place, 0, 1, "peasant_labour", 1);
    let mut payday = Payday::new(&rules, &place);
    make_and_pay(&rules, &mut place, &mut payday, g, 5);
    assert_eq!(
        place.pops.iter().map(|p| p.stock[g]).collect::<Vec<_>>(),
        [3, 2, 0, 0]
    );
}

#[test]
fn wage_weights_scale_each_staffed_job() {
    let mut rules = shipped();
    def_mut(&mut rules, "monastery").labour_share_pm = 1000;
    let g = good(&rules, "oats");
    let mut place = fixture(&rules, "monastery", 0, 3);
    place.pops[0].kind = "clergy".into();
    place.pops[1].kind = "labourer".into();
    staffed(&mut place, 0, 0, "prior", 1);
    staffed(&mut place, 0, 1, "field_hands", 1);
    let mut payday = Payday::new(&rules, &place);
    make_and_pay(&rules, &mut place, &mut payday, g, 5);
    assert_eq!(
        place.pops.iter().map(|p| p.stock[g]).collect::<Vec<_>>(),
        [3, 2, 0]
    );
}

#[test]
fn no_non_owner_worker_or_zero_labour_share_leaves_all_for_owner() {
    let mut rules = shipped();
    let g = good(&rules, "oats");
    for labour in [400, 0] {
        def_mut(&mut rules, "farm").labour_share_pm = labour;
        let mut place = fixture(&rules, "farm", 0, 2);
        if labour == 400 {
            place.buildings[0].heir = Some(0);
        }
        let owner = usize::try_from(place.buildings[0].heir.unwrap()).unwrap();
        let mut payday = Payday::new(&rules, &place);
        make_and_pay(&rules, &mut place, &mut payday, g, 10);
        assert_eq!(place.pops[owner].stock[g], 10);
        assert_eq!(place.pops[1 - owner].stock[g], 0);
        assert_eq!(payday.carry[0][g], ExactRatio::ZERO);
    }
}

#[test]
fn owners_receive_household_goods_by_share_and_other_goods_stay_old() {
    let mut rules = shipped();
    def_mut(&mut rules, "farm").labour_share_pm = 400;
    let food = good(&rules, "oats");
    let material = good(&rules, "hemp");
    rules.goods[material].kcal = 0;
    rules.goods[material].niceties_centi = 0;
    rules.goods[material].luxuries_centi = 0;
    rules.goods[material].clothing_person_days = 0;
    let mut place = fixture(&rules, "farm", 0, 3);
    place.pops[1].kind = "peasant".into();
    place.pops[0].kind = "labourer".into();
    place.pops[2].kind = "peasant".into();
    place.pops[1].workers = 1600;
    place.pops[1].dependents = 400;
    place.buildings[0].heir = None;
    place.buildings[0].owner_type = Some("peasant".into());
    let mut payday = Payday::new(&rules, &place);
    make_and_pay(&rules, &mut place, &mut payday, food, 10);
    assert_eq!(
        place.pops.iter().map(|p| p.stock[food]).collect::<Vec<_>>(),
        [4, 4, 2]
    );
    make_and_pay(&rules, &mut place, &mut payday, material, 10);
    assert_eq!(
        place
            .pops
            .iter()
            .map(|p| p.stock[material])
            .collect::<Vec<_>>(),
        [4, 0, 0]
    );
    assert_eq!(place.buildings[0].stock[material], 6);
    let mut make = MonthMake::new(&rules, &place).unwrap();
    pay(&rules, &mut place, &mut payday, &mut make);
    assert_eq!(place.buildings[0].stock[material], 6);

    def_mut(&mut rules, "smithy").labour_share_pm = 400;
    let mut workshop = fixture(&rules, "smithy", 0, 2);
    let mut payday = Payday::new(&rules, &workshop);
    make_and_pay(&rules, &mut workshop, &mut payday, food, 10);
    assert_eq!(workshop.pops[0].stock[food], 4);
    assert_eq!(workshop.pops[1].stock[food], 0);
    assert_eq!(workshop.buildings[0].stock[food], 6);
}

#[test]
fn each_estate_kind_pays_owners_in_household_goods() {
    let mut rules = shipped();
    let g = good(&rules, "oats");
    for kind in ["farm", "monastery", "nunnery", "demesne"] {
        def_mut(&mut rules, kind).labour_share_pm = 400;
        let mut place = fixture(&rules, kind, 0, 2);
        let mut payday = Payday::new(&rules, &place);
        make_and_pay(&rules, &mut place, &mut payday, g, 10);
        assert_eq!(place.pops[0].stock[g], 4, "{kind}");
        assert_eq!(place.pops[1].stock[g], 6, "{kind}");
    }
}

#[test]
fn zero_weight_owners_keep_an_eligible_good_as_old_stock() {
    let mut rules = shipped();
    def_mut(&mut rules, "farm").labour_share_pm = 400;
    let g = good(&rules, "oats");
    let mut place = fixture(&rules, "farm", 0, 2);
    place.buildings[0].heir = None;
    place.buildings[0].owner_type = Some("noble".into());
    place.buildings[0].employment[0] = Employment::default();
    place.pops[0].employment[0] = Employment::default();
    assert_eq!(crate::owner_shares_readonly(&place, 0).unwrap().0, [0, 0]);
    let mut payday = Payday::new(&rules, &place);
    make_and_pay(&rules, &mut place, &mut payday, g, 10);
    assert_eq!(place.buildings[0].stock[g], 10);
    let mut make = MonthMake::new(&rules, &place).unwrap();
    pay(&rules, &mut place, &mut payday, &mut make);
    assert_eq!(place.buildings[0].stock[g], 10);
    assert!(place.pops.iter().all(|p| p.stock[g] == 0));
}

fn holding_only_changes(before: &PlaceState, after: &PlaceState) {
    let mut expected = before.clone();
    for (old, new) in expected.pops.iter_mut().zip(&after.pops) {
        old.stock.clone_from(&new.stock);
        old.consumption
            .stock_spoilage
            .clone_from(&new.consumption.stock_spoilage);
    }
    for (old, new) in expected.buildings.iter_mut().zip(&after.buildings) {
        old.stock.clone_from(&new.stock);
        old.storehouse_accounts.clone_from(&new.storehouse_accounts);
        old.recipe_state
            .stock_spoilage
            .clone_from(&new.recipe_state.stock_spoilage);
        old.recipe_state
            .communal_spoilage
            .clone_from(&new.recipe_state.communal_spoilage);
        old.recipe_state
            .account_spoilage
            .clone_from(&new.recipe_state.account_spoilage);
    }
    assert_eq!(&expected, after);
}

#[test]
fn stale_heir_is_read_only_for_payer_and_other_pops_overflow() {
    let mut rules = shipped();
    def_mut(&mut rules, "farm").labour_share_pm = 400;
    let oats = good(&rules, "oats");
    let barley = good(&rules, "barley");
    rules.goods[barley].pop_limit_milli = 1000;
    rules.goods[barley].volume_ml = 1;
    let mut place = fixture(&rules, "farm", 0, 3);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[2].workers = 0;
    place.pops[2].dependents = 0;
    place.pops[0].stock[barley] = 1;
    place.buildings[0].owner_type = Some("peasant".into());
    staffed(&mut place, 0, 0, "peasant_labour", 0);
    staffed(&mut place, 0, 1, "peasant_labour", 1);
    let other = working_building(&rules, &mut place, "farm", 0, 1);
    place.buildings[other].heir = Some(1);
    staffed(&mut place, other, 0, "peasant_labour", 1);
    place.buildings[0].stock[oats] = 5;
    place.buildings[other].stock[barley] = 3;
    let mut make = made_and_kept(&rules, &place, &[(0, oats, 5), (other, barley, 3)]);
    let before = place.clone();
    let mut payday = Payday::new(&rules, &place);
    pay(&rules, &mut place, &mut payday, &mut make);
    assert_eq!(
        (place.pops[0].stock[oats], place.pops[1].stock[oats]),
        (3, 2)
    );
    assert_eq!(place.buildings[0].stock[barley], 1);
    assert_eq!(place.pops[1].stock[barley], 2);
    assert_eq!(place.buildings[0].heir, Some(2));
    holding_only_changes(&before, &place);
}

mod back;
mod food;
mod made;
pub(super) mod routes;
mod stacks;

#[test]
fn a_camps_hired_feller_gets_a_share_of_the_wood_beyond_what_is_set_aside() {
    for share in [0, 400] {
        let mut rules = shipped();
        def_mut(&mut rules, "lumber_camp").labour_share_pm = share;
        let wood = good(&rules, "hardwood");
        let mut place = fixture(&rules, "lumber_camp", 0, 2);
        staffed(&mut place, 0, 1, "fellers", 1);
        // What the camp sets aside for its own upkeep out of the month's 1,000.
        let mut full = place.clone();
        full.buildings[0].stock[wood] = 1000;
        let stock = stock_rows(&full).unwrap();
        let free = compute_protection(&rules, &full, &stock, 769, None)
            .unwrap()
            .free;
        let beyond = free[&Holding::Building(0)][wood];
        assert!((1..1000).contains(&beyond), "beyond {beyond}");
        let mut payday = Payday::new(&rules, &place);
        make_and_pay(&rules, &mut place, &mut payday, wood, 1000);
        let hired = beyond * u64::from(share) / 1000;
        assert_eq!(place.pops[0].stock[wood], hired, "share {share}");
        assert_eq!(place.pops[1].stock[wood], 0, "the owner's feller");
        assert_eq!(place.buildings[0].stock[wood], 1000 - hired);
    }
}

#[test]
fn a_workshop_worked_by_its_owners_pays_nothing() {
    let rules = shipped();
    let iron = good(&rules, "wrought_iron");
    let mut place = fixture(&rules, "bloomery", 0, 1);
    let mut payday = Payday::new(&rules, &place);
    make_and_pay(&rules, &mut place, &mut payday, iron, 100);
    assert_eq!(
        (place.pops[0].stock[iron], place.buildings[0].stock[iron]),
        (0, 100)
    );
}
