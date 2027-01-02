//! CK-582: exact goods recipe transactions, pantry ages and day isolation.
use super::super::{allocation::Assignment, pantry::Bucket};
use super::*;
use crate::{Method, ProductionRatio, Recipe, RecipeIngredient, RecipeInput};
use ck_sim::exact_ratio::ExactRatio as Q;

pub(super) fn q(n: u64, d: u64) -> Q {
    Q::from_unsigned(n.into(), d.into())
}
fn method_index(rules: &Rules, id: &str) -> usize {
    rules
        .buildings
        .iter()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|m| m.id == id)
        .unwrap()
}
fn method(rules: &Rules, mi: usize) -> &Method {
    &rules
        .buildings
        .iter()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods[mi]
}
fn method_mut(rules: &mut Rules, mi: usize) -> &mut Method {
    &mut rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods[mi]
}
fn ingredient(class: &str, amount: u64) -> RecipeIngredient {
    RecipeIngredient {
        input: RecipeInput::Class(class.into()),
        quantity: ProductionRatio {
            numerator: amount,
            denominator: 1,
        },
    }
}
pub(super) fn synthetic(input: RecipeInput, units: u64) -> Recipe {
    Recipe {
        input,
        input_units: units,
        input_denominator: 1,
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("butter".into(), 1000)]),
        extra_inputs: vec![],
        physical_byproducts: vec![],
        season: None,
    }
}
fn farm_place(rules: &Rules, id: &str) -> PlaceState {
    empty_fixture(rules, farm(rules, &[(id, 1)], "pasture"))
}
pub(super) fn stock(rules: &Rules, place: &mut PlaceState, b: usize, amounts: &[(&str, u64)]) {
    for &(id, units) in amounts {
        place.buildings[b].stock[good(rules, id)] = units;
    }
}

pub(super) struct Case {
    pub(super) place: PlaceState,
    pub(super) production: Production,
    pub(super) pantries: Pantries,
    pub(super) receipts: Receipts,
    pub(super) ledger: PlaceLedger,
    pub(super) protection: Protection,
    pub(super) make: MonthMake,
    pub(super) credit: Credit,
}
impl Case {
    pub(super) fn new(rules: &Rules, place: PlaceState) -> Self {
        let protection = Protection {
            free: stock_rows(&place).unwrap(),
            ..Protection::default()
        };
        Self {
            production: Production::new(rules, &place, date(769, 1, 2, 12)).unwrap(),
            receipts: Receipts::new(rules, &place),
            ledger: PlaceLedger::new(rules, &place).unwrap(),
            make: MonthMake::new(rules, &place).unwrap(),
            pantries: Pantries::default(),
            credit: Credit::default(),
            protection,
            place,
        }
    }
    fn reserve(&mut self, rules: &Rules, b: usize, mi: usize, held: &[(&str, u64)]) {
        let row = self
            .protection
            .reserved_recipe
            .entry((b, mi))
            .or_insert_with(|| vec![0; rules.goods.len()]);
        for &(id, units) in held {
            let g = good(rules, id);
            self.protection.free.get_mut(&Holding::Building(b)).unwrap()[g] -= units;
            row[g] += units;
        }
    }
    pub(super) fn setup_work(&mut self, b: usize, mi: usize, recipe: &Recipe, batches: Q) {
        self.production.work[b][mi] = batches * q(recipe.work_milli, 1000);
    }
    pub(super) fn day<'a>(&'a mut self, rules: &'a Rules) -> RecipeDay<'a> {
        RecipeDay {
            rules,
            production: &mut self.production,
            pantries: &mut self.pantries,
            receipts: &mut self.receipts,
            credit: &mut self.credit,
            withdrawal: Withdrawal {
                place: &mut self.place,
                monthly_make: &mut self.make,
                protection: &mut self.protection,
                ledger: &mut self.ledger,
            },
            salting: None,
        }
    }
    fn execute(&mut self, rules: &Rules, mi: usize, recipe: &Recipe) -> Assignment {
        self.day(rules)
            .execute(0, mi, method(rules, mi), recipe)
            .unwrap()
    }
    pub(super) fn commit(&mut self, rules: &Rules) {
        let receipts = std::mem::replace(&mut self.receipts, Receipts::new(rules, &self.place));
        receipts
            .commit(rules, &mut self.place, &mut self.make)
            .unwrap();
    }
    pub(super) fn finish(&mut self, rules: &Rules) {
        self.ledger.pantry_remaining_milli = self.pantries.remaining(rules.goods.len());
        self.ledger.finish(rules, &self.place).unwrap();
    }
}

#[test]
fn fractional_debit_retires_integer_age_and_spoilage_keeps_fraction_until_last_loss() {
    let mut bucket = Bucket {
        milli: 1000,
        fraction: Q::ZERO,
        age: 500_000_000,
    };
    bucket.debit(&q(1, 2)).unwrap();
    assert_eq!(
        bucket,
        Bucket {
            milli: 999,
            fraction: q(1, 2),
            age: 499_500_000
        }
    );
    bucket.debit(&Q::from(999)).unwrap();
    assert_eq!(
        bucket,
        Bucket {
            milli: 0,
            fraction: q(1, 2),
            age: 0
        }
    );
    assert_eq!(bucket.spoil(0).unwrap(), Q::ZERO);
    assert_eq!(bucket.fraction, q(1, 2));
    bucket.milli = 1;
    assert_eq!(bucket.spoil(1).unwrap(), Q::ZERO);
    assert_eq!(bucket.total(), q(3, 2));
    assert_eq!(bucket.spoil(1_000_000).unwrap(), q(3, 2));
    assert_eq!(bucket, Bucket::default());
}

#[test]
fn shipped_butter_uses_exact_quality_salt_and_physical_byproduct_then_existing_pantries() {
    let rules = shipped();
    let mi = method_index(&rules, "butter_making");
    let recipe = &method(&rules, mi).recipes[0];
    let (milk, salt, wood, butter, buttermilk) = (
        good(&rules, "sheep_milk"),
        good(&rules, "sea_salt"),
        good(&rules, "hardwood"),
        good(&rules, "butter"),
        good(&rules, "buttermilk"),
    );
    let mut place = farm_place(&rules, "butter_making");
    stock(
        &rules,
        &mut place,
        0,
        &[("sheep_milk", 3), ("sea_salt", 1), ("hardwood", 1)],
    );
    place.buildings[0]
        .recipe_state
        .stock_spoilage
        .set(u32::try_from(milk).unwrap(), 900_000);
    let mut case = Case::new(&rules, place);
    case.reserve(&rules, 0, mi, &[("sheep_milk", 3), ("sea_salt", 1)]);
    case.setup_work(0, mi, recipe, Q::ONE);
    let plan = case.execute(&rules, mi, recipe);
    assert_eq!(plan.batches, Q::ONE);
    assert_eq!(plan.physical[0][milk], q(25, 17));
    assert_eq!(case.ledger.recipe_opened[milk], 2);
    assert_eq!(case.ledger.recipe_opened[salt], 1);
    assert_eq!(case.ledger.recipe_opened[wood], 1);
    assert_eq!(case.pantries.reserved[&(0, mi, milk)].total(), q(9000, 17));
    assert_eq!(case.pantries.reserved[&(0, mi, salt)].total(), q(1875, 2));
    assert_eq!(case.pantries.free[&(0, wood)].total(), Q::from(999));
    assert_eq!(case.pantries.reserved[&(0, mi, milk)].age, 158_700_000);
    assert_eq!(case.ledger.gross_recipe[butter], 1);
    assert_eq!(case.ledger.gross_recipe[buttermilk], 1);
    assert_eq!(case.production.carry[0][mi][buttermilk], q(3, 17));
    case.commit(&rules);
    case.setup_work(0, mi, recipe, Q::ONE);
    let second = case.execute(&rules, mi, recipe);
    assert_eq!(second.batches, Q::ONE);
    assert_eq!(case.ledger.recipe_opened[milk], 3);
    assert_eq!(case.ledger.recipe_opened[salt], 1);
    assert_eq!(case.ledger.recipe_opened[wood], 1);
    assert_eq!(case.pantries.reserved[&(0, mi, milk)].total(), q(1000, 17));
    case.commit(&rules);
    case.finish(&rules);
}

#[test]
fn overlapping_requirements_choose_feasible_mix_then_price_and_lexicographic_optima() {
    let mut rules = shipped();
    let (x, y) = (
        good(&rules, "oats").min(good(&rules, "barley")),
        good(&rules, "oats").max(good(&rules, "barley")),
    );
    let ids = [rules.goods[x].id.clone(), rules.goods[y].id.clone()];
    let mi = method_index(&rules, "butter_making");
    method_mut(&mut rules, mi).containers_per_output.clear();
    let mut recipe = synthetic(RecipeInput::Class("test_a".into()), 1000);
    recipe.extra_inputs.push(ingredient("test_b", 1000));
    for g in [x, y] {
        rules.goods[g]
            .tags
            .extend(["test_a".into(), "test_b".into()]);
    }
    rules.goods[x].base_price = 1;
    rules.goods[y].base_price = 2;
    rules.goods[y].supplies.insert("test_b".into(), 500);
    let setup = |rules: &Rules, recipe: &Recipe| {
        let mut p = farm_place(rules, "butter_making");
        stock(rules, &mut p, 0, &[(&ids[0], 1), (&ids[1], 1)]);
        let mut case = Case::new(rules, p);
        case.setup_work(0, mi, recipe, Q::ONE);
        case
    };
    let mut case = setup(&rules, &recipe);
    case.reserve(&rules, 0, mi, &[(&ids[0], 1), (&ids[1], 1)]);
    let assignment = case.execute(&rules, mi, &recipe);
    assert_eq!(assignment.batches, Q::ONE);
    assert_eq!(
        (
            assignment.physical[0][x].clone(),
            assignment.physical[0][y].clone(),
            assignment.physical[1][x].clone(),
            assignment.physical[1][y].clone()
        ),
        (Q::ZERO, Q::ONE, Q::ONE, Q::ZERO)
    );
    assert_eq!(
        (case.ledger.recipe_opened[x], case.ledger.recipe_opened[y]),
        (1, 1)
    );

    let mut single = recipe.clone();
    single.extra_inputs.clear();
    let mut case = setup(&rules, &single);
    case.reserve(&rules, 0, mi, &[(&ids[1], 1)]);
    let assignment = case.execute(&rules, mi, &single);
    assert_eq!(assignment.batches, Q::ONE);
    assert_eq!(
        (
            assignment.physical[0][x].clone(),
            assignment.physical[0][y].clone()
        ),
        (Q::ONE, Q::ZERO)
    );
    assert_eq!(
        (case.ledger.recipe_opened[x], case.ledger.recipe_opened[y]),
        (1, 0)
    );
    assert_eq!(case.protection.reserved_recipe[&(0, mi)][y], 1);

    rules.goods[y].base_price = 1;
    rules.goods[y].supplies.insert("test_b".into(), 1000);
    let mut case = setup(&rules, &recipe);
    case.reserve(&rules, 0, mi, &[(&ids[0], 1), (&ids[1], 1)]);
    let assignment = case.execute(&rules, mi, &recipe);
    assert_eq!(assignment.batches, Q::ONE);
    assert_eq!(
        (
            assignment.physical[0][x].clone(),
            assignment.physical[0][y].clone(),
            assignment.physical[1][x].clone(),
            assignment.physical[1][y].clone()
        ),
        (Q::ONE, Q::ZERO, Q::ZERO, Q::ONE)
    );
    assert_eq!(
        (case.ledger.recipe_opened[x], case.ledger.recipe_opened[y]),
        (1, 1)
    );
}

#[test]
fn container_opening_is_used_before_opening_reserved_fuel() {
    let rules = shipped();
    let mi = method_index(&rules, "butter_making");
    let recipe = synthetic(RecipeInput::Class("fuel".into()), 500);
    let wood = good(&rules, "hardwood");
    let mut place = farm_place(&rules, "butter_making");
    stock(&rules, &mut place, 0, &[("hardwood", 2)]);
    let mut case = Case::new(&rules, place);
    case.reserve(&rules, 0, mi, &[("hardwood", 1)]);
    case.setup_work(0, mi, &recipe, Q::ONE);
    let assignment = case.execute(&rules, mi, &recipe);
    assert_eq!(assignment.batches, Q::ONE);
    assert_eq!(
        (
            assignment.physical[0][wood].clone(),
            assignment.physical[1][wood].clone()
        ),
        (q(1, 2), q(1, 1000))
    );
    assert_eq!(case.ledger.recipe_opened[wood], 1);
    assert_eq!(case.protection.free[&Holding::Building(0)][wood], 0);
    assert_eq!(case.protection.reserved_recipe[&(0, mi)][wood], 1);
    assert_eq!(case.pantries.free[&(0, wood)].total(), Q::from(499));
    assert_eq!(case.pantries.reserved[&(0, mi, wood)].total(), Q::ZERO);
    case.commit(&rules);
    case.finish(&rules);
}

#[test]
fn fish_curing_requires_free_container_even_with_reserved_fuel() {
    let rules = shipped();
    let mi = method_index(&rules, "fish_curing");
    let recipe = &method(&rules, mi).recipes[0];
    let (fish, salt, wood, cured) = (
        good(&rules, "white_fish"),
        good(&rules, "sea_salt"),
        good(&rules, "hardwood"),
        good(&rules, "cured_fish"),
    );
    // The reserved load is the fuel of 200 lb (5/1000 of a load each); the 200 lb also need a fifth of a load in containers.
    for free in [0, 1] {
        let mut place = farm_place(&rules, "fish_curing");
        stock(
            &rules,
            &mut place,
            0,
            &[
                ("white_fish", 541),
                ("sea_salt", 50),
                ("hardwood", 1 + free),
            ],
        );
        let mut case = Case::new(&rules, place);
        case.reserve(
            &rules,
            0,
            mi,
            &[("white_fish", 541), ("sea_salt", 50), ("hardwood", 1)],
        );
        case.setup_work(0, mi, recipe, Q::from(200));
        let assignment = case.execute(&rules, mi, recipe);
        assert_eq!(assignment.batches, Q::from(200 * free));
        assert_eq!(case.ledger.gross_recipe[cured], 200 * free);
        assert_eq!(
            (
                case.ledger.recipe_opened[fish],
                case.ledger.recipe_opened[salt],
                case.ledger.recipe_opened[wood]
            ),
            (541 * free, 50 * free, 2 * free)
        );
        if free == 1 {
            assert_eq!(case.pantries.free[&(0, wood)].total(), Q::ZERO);
            assert_eq!(case.pantries.reserved[&(0, mi, wood)].total(), Q::from(800));
        }
        case.commit(&rules);
        case.finish(&rules);
    }
}

#[test]
fn recipe_order_uses_remaining_method_work_and_skips_closed_season() {
    let mut rules = shipped();
    let mi = method_index(&rules, "butter_making");
    let high = good(&rules, "butter");
    let low = good(&rules, "oats");
    rules.goods[high].base_price = 100;
    rules.goods[low].base_price = 1;
    let mut cheap = synthetic(RecipeInput::Good("barley".into()), 1);
    cheap.outputs_milli = BTreeMap::from([("oats".into(), 1000)]);
    let rich = synthetic(RecipeInput::Good("barley".into()), 1);
    let mut closed = rich.clone();
    closed.outputs_milli = BTreeMap::from([("butter".into(), 10_000)]);
    closed.season = Some("closed_replay".into());
    rules.seasons.insert("closed_replay".into(), vec![0; 12]);
    let method = method_mut(&mut rules, mi);
    method.containers_per_output.clear();
    method.recipes = vec![cheap, rich, closed];
    let mut place = farm_place(&rules, "butter_making");
    stock(&rules, &mut place, 0, &[("barley", 10)]);
    let mut case = Case::new(&rules, place);
    // One work-day remains after the already-completed step 3 herd work.
    case.production.work[0][mi] = Q::ONE;
    case.day(&rules)
        .run(date(769, 1, 2, 12), Hour::Noon)
        .unwrap();
    assert_eq!(case.ledger.gross_recipe[high], 1);
    assert_eq!(case.ledger.gross_recipe[low], 0);
    assert_eq!(case.ledger.recipe_opened[good(&rules, "barley")], 1);
    assert_eq!(case.production.work[0][mi], Q::ZERO);
    case.commit(&rules);
    case.finish(&rules);
}

#[test]
fn donor_order_opens_only_free_stock() {
    let mut rules = shipped();
    let mi = method_index(&rules, "butter_making");
    method_mut(&mut rules, mi).containers_per_output.clear();
    let recipe = synthetic(RecipeInput::Good("barley".into()), 1);
    let barley = good(&rules, "barley");
    let mut place = farm_place(&rules, "butter_making");
    for _ in 0..3 {
        place
            .buildings
            .push(farm(&rules, &[("mixed_farming", 1)], "pasture"));
    }
    for donor in 1..4 {
        stock(&rules, &mut place, donor, &[("barley", 1)]);
    }
    let mut case = Case::new(&rules, place);
    case.reserve(&rules, 1, mi, &[("barley", 1)]);
    case.setup_work(0, mi, &recipe, Q::ONE);
    assert_eq!(case.execute(&rules, mi, &recipe).batches, Q::ONE);
    assert_eq!(
        case.place
            .buildings
            .iter()
            .map(|b| b.stock[barley])
            .collect::<Vec<_>>(),
        vec![0, 1, 0, 1]
    );
    assert_eq!(case.protection.reserved_recipe[&(1, mi)][barley], 1);
    assert_eq!(case.ledger.recipe_opened[barley], 1);
    case.commit(&rules);
    case.finish(&rules);
}

#[test]
fn same_day_receipts_do_not_become_recipe_inputs_or_monthly_make() {
    let mut rules = shipped();
    let mi = method_index(&rules, "butter_making");
    method_mut(&mut rules, mi).containers_per_output.clear();
    let recipe = synthetic(RecipeInput::Good("barley".into()), 1);
    let barley = good(&rules, "barley");
    let mut place = farm_place(&rules, "butter_making");
    stock(&rules, &mut place, 0, &[("barley", 1)]);
    place
        .buildings
        .push(farm(&rules, &[("mixed_farming", 1)], "pasture"));
    // Fill donor's room to drive the real route into the operational consumer.
    method_mut(&mut rules, mi).recipes = vec![recipe.clone()];
    let cap = crate::daily_capacity::good_cap(&rules, &place.buildings[1], barley).unwrap();
    place.buildings[1].stock[barley] = cap;
    let mut case = Case::new(&rules, place);
    // The donor's pre-existing stock is held for the household.
    let mut household = vec![0; rules.goods.len()];
    household[barley] = cap;
    case.protection
        .reserved_household
        .insert(Holding::Building(1), household);
    case.protection.free.get_mut(&Holding::Building(1)).unwrap()[barley] = 0;
    assert!(crate::building_target_cap(&rules, &case.place.buildings[0], barley).unwrap() > 1);
    assert_eq!(
        case.receipts
            .route(&rules, &case.place, 1, barley, 1)
            .unwrap(),
        0
    );
    case.ledger.gross_raw[barley] = 1;
    case.ledger.gross_produced[barley] = 1;
    case.make = made_and_kept(&rules, &case.place, &[(0, barley, 1)]);
    case.setup_work(0, mi, &recipe, Q::from(2));
    assert_eq!(case.execute(&rules, mi, &recipe).batches, Q::ONE);
    assert_eq!(case.place.buildings[0].stock[barley], 0);
    assert_eq!(case.make.kept[0][barley], 0);
    case.commit(&rules);
    assert_eq!(case.place.buildings[0].stock[barley], 1);
    assert_eq!(case.make.kept[0][barley], 0);
    case.finish(&rules);
}

#[test]
fn grouped_recipe_uses_real_daily_protection_and_conserves_both_ledgers() {
    let mut rules = shipped();
    let mi = method_index(&rules, "fish_curing");
    let mut alternative = method(&rules, mi).recipes[0].clone();
    alternative.input = RecipeInput::Good("clay".into());
    alternative.input_units = 1;
    alternative.input_denominator = 1000;
    alternative.extra_inputs.clear();
    method_mut(&mut rules, mi).recipes.push(alternative);
    let (fish, salt, wood, cured) = (
        good(&rules, "white_fish"),
        good(&rules, "sea_salt"),
        good(&rules, "hardwood"),
        good(&rules, "cured_fish"),
    );
    let day = date(769, 1, 2, 12);
    // 540 fish make 199.8 lb, which take 49.95 lb of salt, 0.999 of a load of fuel and 0.1998 of a load in containers.
    for free in [0, 1] {
        let mut place = farm_place(&rules, "fish_curing");
        stock(
            &rules,
            &mut place,
            0,
            &[("white_fish", 540), ("sea_salt", 50), ("hardwood", free)],
        );
        place.pops[0].stock[wood] = 100_000;
        place.buildings.push(farm(&rules, &[], "pasture"));
        stock(&rules, &mut place, 1, &[("hardwood", free)]);
        let mut case = Case::new(&rules, place);
        case.protection = super::super::recipes::protection(
            &rules,
            &case.place,
            day,
            0,
            &Households::new(&rules, &case.place).unwrap(),
        )
        .unwrap();
        // The homes have eaten, and what they left of the fish is open to the curer.
        case.protection.open_fresh_food(&rules).unwrap();
        let row = case.protection.reserved_recipe.get(&(0, mi));
        let row = row.map(|row| (row[fish], row[salt], row[wood]));
        // A farm's recipe has no claim on the fuel of the homes (CK-697): it burns what is free. Nor is fresh fish kept for it (CK-775).
        assert_eq!(row, (free > 0).then_some((0, 50, 0)));
        assert_eq!(
            case.protection.free[&Holding::Building(0)][wood]
                + case.protection.free[&Holding::Building(1)][wood],
            2 * free
        );
        case.production.work[0][mi] = Q::from(6);
        case.day(&rules).run(day, Hour::Evening).unwrap();
        assert_eq!(case.ledger.gross_recipe[cured], 199 * free);
        assert_eq!(
            (
                case.ledger.recipe_opened[fish],
                case.ledger.recipe_opened[salt],
                case.ledger.recipe_opened[wood]
            ),
            (540 * free, 50 * free, 2 * free)
        );
        if free == 1 {
            assert_eq!(case.pantries.reserved[&(0, mi, fish)].total(), Q::ZERO);
            assert_eq!(case.pantries.reserved[&(0, mi, salt)].total(), Q::from(50));
            assert_eq!(case.pantries.free[&(0, wood)].total(), q(4006, 5));
            assert_eq!(case.pantries.reserved[&(0, mi, wood)].total(), Q::ZERO);
            assert_eq!(case.production.carry[0][mi][cured], q(4, 5));
        }
        case.commit(&rules);
        case.finish(&rules);
    }
}

#[test]
fn ten_butter_accumulates_once_and_opened_inputs_balance() {
    let rules = shipped();
    let mi = method_index(&rules, "butter_making");
    let recipe = &method(&rules, mi).recipes[0];
    let (milk, butter) = (good(&rules, "sheep_milk"), good(&rules, "butter"));
    let mut place = farm_place(&rules, "butter_making");
    stock(
        &rules,
        &mut place,
        0,
        &[("sheep_milk", 20), ("sea_salt", 1), ("hardwood", 1)],
    );
    let mut case = Case::new(&rules, place);
    case.reserve(&rules, 0, mi, &[("sheep_milk", 20), ("sea_salt", 1)]);
    for _ in 0..10 {
        case.setup_work(0, mi, recipe, Q::ONE);
        assert_eq!(case.execute(&rules, mi, recipe).batches, Q::ONE);
        case.commit(&rules);
    }
    case.finish(&rules);
    assert_eq!(case.ledger.gross_produced[butter], 10);
    assert_eq!(case.ledger.gross_recipe[butter], 10);
    assert_eq!(case.ledger.gross_raw[butter], 0);
    assert_eq!(case.ledger.end_stock[butter], 10);
    assert_eq!(case.ledger.recipe_opened[milk], 15);
}

#[test]
fn real_herd_pass_leaves_fractional_work_for_stock_recipe_in_same_method() {
    let mut rules = shipped();
    let mi = method_index(&rules, "milking");
    let culture = rules
        .peoples
        .cultures
        .iter_mut()
        .find(|c| c.id == "ulaid")
        .unwrap();
    culture.milked_species = Some(vec!["cattle".into()]);
    let recipe = synthetic(RecipeInput::Good("barley".into()), 1);
    method_mut(&mut rules, mi).recipes.push(recipe.clone());
    let mut place = farm_place(&rules, "milking");
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    place.buildings[0].herds = vec![0; rules.herd_species.len()];
    place.buildings[0].herds[cattle] = 10;
    place.buildings[0].recipe_state.culture = Some("ulaid".into());
    stock(&rules, &mut place, 0, &[("barley", 10)]);
    let mut case = Case::new(&rules, place);
    let day = date(769, 10, 2, 12);
    let raw = case
        .production
        .day(&rules, &case.place.buildings[0], &land(1000), 0, day)
        .unwrap();
    for (g, units) in raw.into_iter().enumerate().filter(|(_, units)| *units > 0) {
        case.ledger.gross_raw[g] = units;
        case.ledger.gross_produced[g] = units;
        case.ledger.overflow_loss[g] = case
            .receipts
            .route(&rules, &case.place, 0, g, units)
            .unwrap();
    }
    assert_eq!(case.production.work[0][mi], q(38, 31));
    let plan = case.execute(&rules, mi, &recipe);
    assert_eq!(plan.batches, q(38, 31));
    assert_eq!(case.production.work[0][mi], Q::ZERO);
    assert_eq!(case.ledger.gross_recipe[good(&rules, "butter")], 1);
    assert_eq!(
        case.production.carry[0][mi][good(&rules, "butter")],
        q(7, 31)
    );
    case.commit(&rules);
    case.finish(&rules);
}

#[test]
fn ck820_replay_pan_protection_keeps_stripping_tallow_on_boiling() {
    let rules = shipped();
    let mut place = empty_fixture(&rules, farm(&rules, &[("bone_boiling", 1)], "pasture"));
    stock(&rules, &mut place, 0, &[("tallow", 10), ("hardwood", 10)]);
    let ledger = replay_place(
        &rules,
        &mut place,
        &land(1000),
        530_000,
        date(769, 10, 9, 0),
    )
    .unwrap();
    assert_eq!(ledger.gross_recipe[good(&rules, "soap")], 0);
    assert_eq!(ledger.recipe_opened[good(&rules, "tallow")], 0);
}
