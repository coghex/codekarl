//! A building keeps the inputs of its next thirty days at payday (CK-795).

use super::*;
use crate::{
    contracts::PlaceEstateLocks,
    payday_plan::{Lots, Payday, month_of_inputs, plan},
    swap_tests::{add_building, building_state},
};
use ck_sim::exact_ratio::ExactRatio;

/// A store and a clip to pay from, with prices in whole value.
struct Store {
    rules: Rules,
    building: BuildingState,
    prices: Vec<u64>,
    clip: Vec<u64>,
    kept: Vec<u64>,
}

impl Store {
    fn new() -> Self {
        let rules = shipped_rules();
        let goods = rules.goods.len();
        let building = building_state(&rules, "smithy", 1, 0);
        Self {
            building,
            prices: vec![0; goods],
            clip: vec![0; goods],
            kept: vec![0; goods],
            rules,
        }
    }

    /// `old` and `made` units of a good in the store, `kept` of them for the building's own month.
    fn good(mut self, id: &str, price: u64, old: u64, made: u64, kept: u64) -> Self {
        let good = good_at(&self.rules, id);
        self.prices[good] = price;
        self.building.stock[good] = old + made;
        if made > 0 {
            let id = u32::try_from(good).unwrap();
            self.building.monthly_make.insert(id, made);
        }
        self.kept[good] = kept;
        self
    }

    fn clip(mut self, id: &str, units: u64) -> Self {
        self.clip[good_at(&self.rules, id)] = units;
        self
    }

    fn lots(&self, locks: &PlaceEstateLocks) -> Lots {
        Lots::of(&self.rules, &self.building, 0, &self.clip, locks).unwrap()
    }

    fn pays(&self, arrears: &[u64], current: &[u64], owners: &[u64]) -> Paid<'_> {
        self.pays_from(
            self.lots(&PlaceEstateLocks::default()),
            arrears,
            current,
            owners,
        )
    }

    fn pays_from(&self, lots: Lots, arrears: &[u64], current: &[u64], owners: &[u64]) -> Paid<'_> {
        let claims = [arrears.to_vec(), current.to_vec()];
        let (rules, prices) = (&self.rules, &self.prices);
        let payday = plan(rules, prices, lots, &self.kept, &claims, owners.to_vec()).unwrap();
        Paid { rules, payday }
    }
}

struct Paid<'a> {
    rules: &'a Rules,
    payday: Payday,
}

impl Paid<'_> {
    /// The units of a good that each home got, for hired work or for the owners' own.
    fn got(&self, hired: bool, id: &str) -> Vec<u64> {
        let good = good_at(self.rules, id);
        let mut all = vec![0; self.payday.owing[0].len()];
        for payment in &self.payday.payments {
            if payment.good == good && payment.hired == hired {
                for (all, units) in all.iter_mut().zip(&payment.units) {
                    *all += units;
                }
            }
        }
        all
    }

    fn owed(&self) -> Vec<u64> {
        let [arrears, current] = &self.payday.owing;
        arrears.iter().zip(current).map(|(a, b)| a + b).collect()
    }
}

#[test]
fn hired_homes_may_take_the_barley_of_the_ale_and_owners_may_not() {
    let store = Store::new()
        .good("barley", 120, 38, 0, 38)
        .good("hides", 200, 40, 0, 0);
    let paid = store.pays(&[0], &[3_000], &[0]);
    assert_eq!(paid.got(true, "barley"), [25]);
    assert_eq!((paid.got(true, "hides"), paid.owed()), (vec![0], vec![0]));

    let store = Store::new().good("barley", 120, 0, 38, 38);
    let paid = store.pays(&[0], &[0], &[3_000]);
    assert_eq!(paid.got(false, "barley"), [0]);
    // After a hired home has taken some, the owners still leave all the rest, and take what is past the month.
    let paid = store.pays(&[0, 0], &[1_200, 0], &[0, 3_000]);
    assert_eq!(paid.got(true, "barley"), [10, 0]);
    assert_eq!(paid.got(false, "barley"), [0, 0]);
    let store = Store::new().good("barley", 120, 0, 40, 38);
    let paid = store.pays(&[0], &[0], &[3_000]);
    assert_eq!(paid.got(false, "barley"), [2]);
}

#[test]
fn a_tool_stays_while_other_goods_pay_all_but_a_hundredth() {
    let store = Store::new()
        .good("iron_tools", 100, 0, 1, 1)
        .good("wool", 99, 6, 0, 0);
    let paid = store.pays(&[0; 3], &[100, 200, 300], &[0; 3]);
    assert_eq!(paid.got(true, "wool"), [1, 2, 3]);
    assert_eq!(paid.got(true, "iron_tools"), [0; 3]);
    assert_eq!(paid.owed(), [1, 2, 3]);
    // Without the month the third home takes the tool.
    let mut usual = Store::new()
        .good("iron_tools", 100, 0, 1, 0)
        .good("wool", 99, 6, 0, 0);
    let paid = usual.pays(&[0; 3], &[100, 200, 300], &[0; 3]);
    assert_eq!(paid.got(true, "iron_tools"), [0, 0, 1]);
    assert_eq!(paid.owed(), [1, 2, 2]);
    // What stays owing is paid first next month.
    usual = Store::new().good("wool", 1, 4, 0, 0);
    let paid = usual.pays(&[1, 2, 3], &[50, 50, 50], &[0; 3]);
    assert_eq!(paid.payday.owing[1], [50; 3]);
    assert_eq!(paid.payday.owing[0].iter().sum::<u64>(), 2);
}

#[test]
fn a_whole_tool_pays_where_smaller_goods_would_leave_more_than_a_hundredth() {
    let tool_and = |tool: u64, wool: u64, held: u64| {
        Store::new()
            .good("iron_tools", tool, 0, 1, 1)
            .good("wool", wool, held, 0, 0)
    };
    let one = |store: Store, arrears: u64, current: u64| {
        let paid = store.pays(&[arrears], &[current], &[0]);
        let units = (paid.got(true, "iron_tools")[0], paid.got(true, "wool")[0]);
        (units, paid.owed()[0])
    };
    assert_eq!(one(tool_and(100, 99, 1), 0, 100), ((0, 1), 1));
    assert_eq!(one(tool_and(100, 98, 1), 0, 100), ((1, 0), 0));
    assert_eq!(one(tool_and(10, 6, 1), 0, 10), ((1, 0), 0));
    // The arrears alone come out worse, but one is owed either way.
    assert_eq!(one(tool_and(50, 49, 1), 50, 50), ((1, 1), 1));
    let store = tool_and(50, 49, 1);
    let paid = store.pays(&[50], &[50], &[0]);
    assert_eq!(paid.payday.owing, [vec![1], vec![0]]);
    // The tool still pays what nothing else can.
    assert_eq!(one(tool_and(100, 99, 0), 0, 150), ((1, 0), 50));
}

#[test]
fn what_is_held_for_others_pays_nobody_and_the_clip_is_never_kept() {
    let store = Store::new()
        .good("iron_tools", 10, 5, 4, 0)
        .good("wool", 1, 3, 0, 3)
        .clip("wool", 7);
    let tools = u32::try_from(good_at(&store.rules, "iron_tools")).unwrap();
    let mut place = fixtures::place(&store.rules, 1);
    place.buildings = vec![store.building.clone()];
    let mut locks = PlaceEstateLocks::default();
    // Seven are held: the five old ones and two that were made.
    locks.reserve_building_good(0, tools, 9, 4, 7).unwrap();
    let paid = store.pays_from(store.lots(&locks), &[0], &[100], &[0]);
    assert_eq!(paid.got(true, "iron_tools"), [2]);
    // The clip goes first, and the three units of the month only since nothing else is left.
    assert_eq!(paid.got(true, "wool"), [10]);
    assert_eq!(paid.owed(), [70]);
    let paid = store.pays_from(store.lots(&locks), &[0], &[0], &[100]);
    assert_eq!(paid.got(false, "iron_tools"), [2]);
    assert_eq!(paid.got(false, "wool"), [7]);
}

/// A building of one kind with one level of a method, and what stands in its store.
fn standing(rules: &Rules, kind: &str, method: &str, held: &[(&str, u64)]) -> BuildingState {
    let mut place = fixtures::place(rules, 1);
    let index = add_building(rules, &mut place, kind, 1);
    let definition = rules.buildings.iter().find(|item| item.id == kind).unwrap();
    let at = definition.methods.iter().position(|item| item.id == method);
    let mut building = place.buildings.swap_remove(index);
    building.method_levels[at.unwrap()] = 1;
    building.units = definition.methods[at.unwrap()].size_units;
    building.level_records = vec![level(0, u32::try_from(at.unwrap()).unwrap(), None, 13)].into();
    building.stock.fill(0);
    for (id, units) in held {
        building.stock[good_at(rules, id)] = *units;
    }
    building
}

fn base_prices(rules: &Rules) -> Vec<u64> {
    rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect()
}

fn month(rules: &Rules, building: &BuildingState, year: u16) -> Vec<u64> {
    let locks = PlaceEstateLocks::default();
    month_of_inputs(rules, building, 0, &locks, year, &base_prices(rules), None).unwrap()
}

#[test]
fn a_smith_who_owns_the_forge_leaves_one_tool() {
    let rules = shipped_rules();
    let tools = good_at(&rules, "iron_tools");
    let id = u32::try_from(tools).unwrap();
    let prices = base_prices(&rules);
    assert_eq!(prices[tools], 353_000);
    // Old tools in the store, whether the smith is hired, then what goes home and what stays.
    for (old, hired, home, stays) in [(0, false, 2, 1), (1, false, 3, 1), (0, true, 3, 0)] {
        let mut place = fixtures::place(&rules, 1);
        place.buildings.clear();
        let mut smithy = standing(&rules, "smithy", "smithing", &[("iron_tools", old + 3)]);
        smithy.monthly_make.insert(id, 3);
        smithy.wage_offers.insert("smiths".into(), 1_059_000);
        let job = Employment {
            jobs: BTreeMap::from([("smiths".into(), 1)]),
            workers: 1,
            ..Employment::default()
        };
        smithy.employment = vec![job];
        let pop = &mut place.pops[0];
        pop.workers = 40;
        pop.stock.fill(0);
        for paused in [false, true] {
            smithy.level_records[0].paused = paused;
            assert_eq!(month(&rules, &smithy, 768)[tools], 1);
        }
        smithy.level_records[0].paused = false;
        let kept = month(&rules, &smithy, 768);
        let kind = rules.buildings.iter().find(|item| item.id == "smithy");
        let mut wages = vec![0; rules.goods.len()];
        let overflow = pay_committed_wages_with_locks(
            &rules,
            &prices,
            &mut place.pops,
            &mut smithy,
            kind.unwrap(),
            0,
            &vec![0; rules.goods.len()],
            &[],
            30,
            &[if hired { 0 } else { 1000 }],
            &PlaceEstateLocks::default(),
            &kept,
            None,
            None,
            None,
            &mut wages,
        )
        .unwrap();
        assert!(overflow.is_empty());
        assert_eq!(
            (place.pops[0].stock[tools], smithy.stock[tools]),
            (home, stays)
        );
        assert_eq!(wages[tools], home);
        // The one that stays with an old tool is the old one.
        let made = smithy.monthly_make.get(&id).copied().unwrap_or(0);
        assert_eq!(made, if old == 0 { stays } else { 0 });
        assert!(smithy.wage_arrears.is_empty());
    }
}

#[test]
fn the_month_is_what_the_replay_reserves_in_every_kind_of_building() {
    let rules = shipped_rules();
    let mut chance = ck_sim::Stream::new(795, "payday", ck_sim::GameTime::from_hours(0));
    let mut kept = 0;
    for kind in &rules.buildings {
        for method in &kind.methods {
            let mut building = standing(&rules, &kind.id, &method.id, &[]);
            for (units, good) in building.stock.iter_mut().zip(&rules.goods) {
                // Live animals are no stock to keep.
                if !rules.herd_species.iter().any(|kind| kind.animal == good.id) {
                    *units = chance.below(60).unwrap();
                }
            }
            for year in [767_u16, 768] {
                let days = if year == 768 { 366 } else { 365 };
                let replay = supply::reserve::thirty_day_reserve(
                    &rules,
                    &building,
                    year,
                    &base_prices(&rules),
                    &ExactRatio::from_signed(30, days),
                    &building.stock,
                )
                .unwrap();
                let mut sum = vec![0; rules.goods.len()];
                for (_, units) in replay.recipes.iter().chain(&replay.upkeep) {
                    sum.iter_mut()
                        .zip(units)
                        .for_each(|(sum, units)| *sum += units);
                }
                assert_eq!(
                    month(&rules, &building, year),
                    sum,
                    "{} {}",
                    kind.id,
                    method.id
                );
                assert!(
                    sum.iter()
                        .zip(&building.stock)
                        .all(|(kept, held)| kept <= held)
                );
                kept += sum.iter().sum::<u64>();
            }
            building.abandoned = true;
            assert!(
                month(&rules, &building, 768)
                    .iter()
                    .all(|&units| units == 0)
            );
        }
    }
    assert!(kept > 0);
}

#[test]
fn a_month_of_a_leap_year_is_smaller_and_backed_repairs_are_not_kept_twice() {
    let rules = shipped_rules();
    let mut farm = standing(&rules, "farm", "mixed_farming", &[("straw", 5_000)]);
    let straw = good_at(&rules, "straw");
    let need = |need: i128| building_condition::RepairAmount(ExactRatio::from_signed(need, 1));
    farm.condition.value = 60_000;
    let before = month(&rules, &farm, 767)[straw];
    let intent = |materials: i128| building_condition::RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::from([("straw".into(), need(materials))]),
        plan: None,
    };
    farm.condition.repair_intent = Some(intent(36_500));
    let whole = month(&rules, &farm, 767)[straw];
    assert!(
        whole >= before + 2_999 && whole <= before + 3_000,
        "{before} {whole}"
    );
    assert!(month(&rules, &farm, 768)[straw] < whole);
    // Of these 36,500 the store has backed 18,250 already: half of the month is left to keep.
    farm.condition.repair_reserve.insert(
        building_condition::RepairSource::Building,
        BTreeMap::from([(
            u32::try_from(straw).unwrap(),
            building_condition::RepairReserveLot {
                pantry_milli: 0,
                earmarked_units: 18_250,
                reserved_milli: 18_250_000,
            },
        )]),
    );
    let half = month(&rules, &farm, 767)[straw];
    assert!(
        half >= before + 1_499 && half <= before + 1_501,
        "{before} {half}"
    );
}

#[test]
fn a_cutter_keeps_the_hides_of_the_boat_after_all_other_needs() {
    let mut camp = boat_wear::tests::Camp::new("currach", 1, false);
    let hides = good_at(&camp.rules, "hides");
    for held in [0, 1, 5] {
        camp.state.places[0].buildings[0].stock[hides] = held;
        let building = &camp.state.places[0].buildings[0];
        // 511/648 of a hide in the year: one whole hide for a month's part of it, if there is one.
        assert_eq!(month(&camp.rules, building, 768)[hides], held.min(1));
    }
    camp.state.places[0].buildings[0].level_records[0].boat = None;
    assert_eq!(
        month(&camp.rules, &camp.state.places[0].buildings[0], 768)[hides],
        0
    );
}
