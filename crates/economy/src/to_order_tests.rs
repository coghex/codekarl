//! Hand querns: grain ground to order, the stone it wears and what is left begun (CK-877).

use super::*;
use crate::{
    PlaceState,
    daily_production::HoldSplit,
    fixtures::{building_wants, good, place, run_day_on, shipped, world},
    swap_tests, tests as support,
};

const OAT_BAGS: &str = "oatmeal";
const BARLEY_BAGS: &str = "barley_flour";

/// A farm with one level of querns and nothing else.
struct Mill {
    rules: Rules,
    place: PlaceState,
    method: usize,
}

impl Mill {
    /// A mill and homes with room for all that is made, for the cases that count what is used and made.
    fn new(stock: &[(&str, u64)]) -> Self {
        let mut rules = shipped();
        for good in &mut rules.goods {
            good.stacked_outside = true;
            if [OAT_BAGS, BARLEY_BAGS, "husks"].contains(&good.id.as_str()) {
                good.pop_limit_milli = 1_000_000;
            }
        }
        Self::with(rules, stock)
    }

    /// A mill whose store is limited by its space alone, with two homes.
    fn cramped(stock: &[(&str, u64)]) -> Self {
        let mut rules = shipped();
        for id in [OAT_BAGS, BARLEY_BAGS, "husks", "straw", "oats", "barley"] {
            let good = good(&rules, id);
            rules.goods[good].stacked_outside = false;
            rules.goods[good].pop_limit_milli = 1_000_000;
        }
        // Straw in bundles as large as a bag of barley flour, to leave room for so many bags.
        let straw = good(&rules, "straw");
        rules.goods[straw].volume_ml = 7600;
        Self::of(rules, stock, 2)
    }

    fn with(rules: Rules, stock: &[(&str, u64)]) -> Self {
        Self::of(rules, stock, 1)
    }

    fn of(rules: Rules, stock: &[(&str, u64)], homes: usize) -> Self {
        let farm = rules.building_def("farm").unwrap();
        let mut methods = farm.methods.iter();
        let method = methods.position(|item| item.id == "hand_milling").unwrap();
        let mut place = place(&rules, homes);
        let at = swap_tests::add_building(&rules, &mut place, "farm", 1);
        assert_eq!(at, 0);
        swap_tests::own(&mut place, at, 0, 1);
        let building = &mut place.buildings[at];
        building.employment[0].jobs = BTreeMap::from([("miller".into(), 1)]);
        building.method_levels.fill(0);
        building.method_levels[method] = 1;
        support::sync_levels(&rules, building);
        building.stock.fill(0);
        for &(id, units) in stock {
            building.stock[good(&rules, id)] = units;
        }
        support::prepare_test_people(&mut place);
        Self {
            rules,
            place,
            method,
        }
    }

    /// Straw up to the roof, so that the store takes no flour.
    fn fill_store(&mut self) {
        let (straw, barley) = (good(&self.rules, "straw"), self.key(BARLEY_BAGS));
        self.rules.goods[straw].stacked_outside = false;
        let building = &self.place.buildings[0];
        let capacity = crate::storage_capacity::store_capacity_ml(&self.rules, building).unwrap();
        let units = capacity / u128::from(self.rules.goods[straw].volume_ml) + 1;
        self.place.buildings[0].stock[straw] = u64::try_from(units).unwrap();
        assert_eq!(self.room(barley), 0);
    }

    /// The units of a flour that the store takes now.
    fn room(&self, good: u32) -> u64 {
        let building = &self.place.buildings[0];
        crate::stock_receipts::own_make_room(&self.rules, building, good as usize).unwrap()
    }

    /// The plans of a morning on which the miller works all day.
    fn morning(&self) -> crate::daily_stage::PlaceMorning {
        let date = ck_sim::Date {
            year: 768,
            month: 6,
            day: 2,
            hour: 6,
        };
        let book = crate::contracts::ContractBook::default();
        let today: BTreeMap<_, _> = (0_u32..)
            .zip(&self.place.buildings)
            .flat_map(|(at, building)| {
                let jobs = building.employment.iter().flat_map(|it| &it.jobs);
                jobs.map(move |(job, workers)| ((at, 0, job.clone()), *workers * 1_000_000))
            })
            .collect();
        let crews = today
            .iter()
            .map(|(key, days)| (key.clone(), [days / 1_000_000; 2]));
        let crews = crews.collect();
        let prices = &self.place.prices_milli;
        crate::daily_stage::PlaceMorning::plan(
            &self.rules,
            &self.place,
            &book,
            prices,
            date,
            &today,
            &crews,
            None,
        )
        .unwrap()
    }

    fn key(&self, id: &str) -> u32 {
        u32::try_from(good(&self.rules, id)).unwrap()
    }

    fn state(&mut self) -> &mut RecipeState {
        &mut self.place.buildings[0].recipe_state
    }

    fn stock(&self, id: &str) -> u64 {
        self.place.buildings[0].stock[good(&self.rules, id)]
    }

    /// Bags by good for one home or for sale, the first first.
    fn wants(&mut self, orders: &[(&str, Option<u32>, u64)]) {
        let orders = self.orders(orders);
        self.state().to_order.orders = orders;
    }

    fn orders(&self, orders: &[(&str, Option<u32>, u64)]) -> Vec<Order> {
        let orders = orders.iter().map(|&(id, recipient, wanted)| Order {
            good: self.key(id),
            recipient,
            wanted,
            made: 0,
        });
        orders.collect()
    }

    /// One pass over this many days of a miller's work. Returns the whole units it finished, by good.
    fn grinds(&mut self, work: Fraction) -> BTreeMap<u32, u64> {
        self.pass(work).0
    }

    /// As `grinds`, and with the workers' share of the barley flour, in billionths.
    fn pass(&mut self, work: Fraction) -> (BTreeMap<u32, u64>, u64) {
        let definition = self.rules.building_def("farm").unwrap().clone();
        let prices = self.place.prices_milli.clone();
        let none = vec![HoldSplit::default(); self.rules.goods.len()];
        let mut days = vec![Fraction::integer(0); definition.methods.len()];
        days[self.method] = work;
        let building = &mut self.place.buildings[0];
        let plan = crate::daily_recipe::plan_morning(
            &self.rules,
            &definition,
            building,
            &prices,
            6,
            &none,
            &days,
        )
        .unwrap();
        let taken = plan.reservation.stock.iter();
        let split: Vec<_> = taken.map(|&old| HoldSplit { old, made: 0 }).collect();
        let (_, theirs) = plan
            .consume_shared(&self.rules, &definition, building, &split, &none)
            .unwrap();
        let barley = good(&self.rules, BARLEY_BAGS);
        let mut bag = vec![0; self.rules.goods.len()];
        bag[barley] = 1000;
        let share = crate::workers_part::growth(&self.rules, &definition, &bag, &theirs).unwrap();
        let share = share[&u32::try_from(barley).unwrap()];
        let finished = std::mem::take(&mut building.recipe_state.to_order.finished);
        (finished, share)
    }

    fn payday(&mut self) {
        close_month(&self.rules, &mut self.place.buildings[0]).unwrap();
    }

    fn reload(&mut self) {
        let saved = world(vec![self.place.clone()]).to_bytes().unwrap();
        let mut read = crate::EconomyState::from_bytes(&saved).unwrap();
        // Prices are worked out again after loading.
        let prices = std::mem::take(&mut self.place.prices_milli);
        self.place = read.places.remove(0);
        self.place.prices_milli = prices;
    }

    /// The stone in the pantry that no work has worn yet, in thousandths of a load.
    fn stone_open(&self) -> ExactRatio {
        let state = &self.place.buildings[0].recipe_state;
        let stone = good(&self.rules, "stone");
        let credit = state
            .monthly_inputs
            .get(&u32::try_from(self.method).unwrap())
            .and_then(|goods| goods.get(&u32::try_from(stone).unwrap()))
            .map_or(ExactRatio::ZERO, |round| {
                round.prepaid().unwrap().to_exact_ratio()
            });
        credit + ExactRatio::from(state.pantry_milli.get("stone").copied().unwrap_or(0))
    }

    fn orders_stone(&self) -> u64 {
        building_wants(&self.rules, &self.place, 0).wants[good(&self.rules, "stone")]
    }
}

fn days(numerator: u128, denominator: u128) -> Fraction {
    Fraction::ratio(numerator, denominator)
}

#[test]
fn ten_bushels_of_barley_give_fifty_bags_and_seven_sacks_whatever_the_days() {
    let mut mill = Mill::new(&[("barley", 10), ("stone", 1)]);
    let (flour, husks) = (mill.key(BARLEY_BAGS), mill.key("husks"));
    let mut made = BTreeMap::<u32, u64>::new();
    for day in 0..12 {
        let left = 50 - made.get(&flour).copied().unwrap_or(0);
        mill.wants(&[(BARLEY_BAGS, None, left)]);
        for (good, units) in mill.grinds(Fraction::integer(1)) {
            *made.entry(good).or_default() += units;
        }
        // The month ends in the middle of a bushel, a bag and a sack, and the game is saved and read again.
        if day == 4 {
            mill.payday();
            mill.reload();
        }
    }
    assert_eq!(made, BTreeMap::from([(flour, 50), (husks, 7)]));
    assert_eq!(mill.stock("barley"), 0);
    assert_eq!(mill.state().to_order.unfinished, BTreeMap::new());
    // 10.9 days of work have worn 10.9 thousandths of the load.
    let worn = ExactRatio::from(1000_u64) - mill.stone_open();
    assert_eq!(worn, ExactRatio::from_unsigned(109, 10));
}

#[test]
fn a_day_goes_from_one_grain_to_the_next_and_no_bag_is_finished_with_the_other() {
    let mut mill = Mill::new(&[("oats", 5), ("barley", 5), ("stone", 1)]);
    let (oats, barley) = (mill.key(OAT_BAGS), mill.key(BARLEY_BAGS));
    mill.wants(&[(OAT_BAGS, Some(0), 5), (BARLEY_BAGS, None, 50)]);
    // One bushel of oats takes 0.725 days, and 0.275 days are left for the barley.
    let made = mill.grinds(Fraction::integer(1));
    let husks = mill.key("husks");
    assert_eq!(made, BTreeMap::from([(oats, 5), (barley, 1), (husks, 1)]));
    let begun = ExactRatio::from_unsigned(275 * 5, 1090) - ExactRatio::ONE;
    assert_eq!(mill.state().to_order.begun(barley, None).unwrap(), begun);
    assert_eq!(mill.stone_open(), ExactRatio::from(999_u64));

    // Payday and a night on disk leave the bag as it is. The next day's oats do not fill it.
    mill.payday();
    mill.reload();
    mill.wants(&[(OAT_BAGS, None, 5)]);
    assert_eq!(mill.grinds(Fraction::integer(1))[&oats], 5);
    assert_eq!(mill.state().to_order.begun(barley, None).unwrap(), begun);
    // A home's bag of barley is not finished with what is begun for sale either.
    mill.wants(&[(BARLEY_BAGS, Some(0), 1)]);
    mill.grinds(days(1090, 5000 * 2));
    let state = &mill.state().to_order;
    assert_eq!(state.begun(barley, None).unwrap(), begun);
    let half = ExactRatio::from_unsigned(1, 2);
    assert_eq!(state.begun(barley, Some(0)).unwrap(), half);

    // The rest of the bag for sale takes only the rest of its work.
    mill.wants(&[(BARLEY_BAGS, None, 1)]);
    let before = mill.stone_open();
    assert_eq!(mill.grinds(Fraction::integer(1))[&barley], 1);
    let worn = (ExactRatio::ONE - begun) * ExactRatio::from_unsigned(109, 500);
    assert_eq!(before - mill.stone_open(), worn);
}

#[test]
fn nothing_is_ground_without_stone_or_an_order() {
    for (stone, wanted) in [(0, 50), (1, 0)] {
        let mut mill = Mill::new(&[("oats", 10), ("barley", 10), ("stone", stone)]);
        // Iron is no stone.
        mill.place.buildings[0].stock[good(&mill.rules, "iron_tools")] = 10;
        mill.wants(&[(OAT_BAGS, None, wanted), (BARLEY_BAGS, None, wanted)]);
        let before = mill.place.clone();
        assert_eq!(mill.grinds(Fraction::integer(1)), BTreeMap::new());
        assert_eq!(mill.place, before);
    }
}

#[test]
fn half_a_thousandth_of_a_load_grinds_ten_kilograms() {
    let mut mill = Mill::new(&[("oats", 10)]);
    mill.state().pantry_milli.insert("stone".into(), 1);
    mill.wants(&[(OAT_BAGS, None, 50)]);
    mill.grinds(days(1, 2));
    assert_eq!(mill.stone_open(), days(1, 2).to_exact_ratio());
    mill.payday();
    let bags = |mill: &mut Mill| {
        let oats = mill.key(OAT_BAGS);
        mill.state().to_order.begun(oats, None).unwrap()
    };
    let begun = bags(&mut mill);
    let made = mill.grinds(Fraction::integer(1));
    assert_eq!(mill.stone_open(), ExactRatio::ZERO);
    let whole = made.get(&mill.key(OAT_BAGS)).copied().unwrap_or(0);
    let bushels = (ExactRatio::from(whole) + bags(&mut mill) - begun) / ExactRatio::from(5_u64);
    // At 14.5 kilograms a bushel.
    let kilograms = bushels * ExactRatio::from_unsigned(29, 2);
    assert_eq!(kilograms, ExactRatio::from(10_u64));
    let after = mill.place.clone();
    assert_eq!(mill.grinds(Fraction::integer(1)), BTreeMap::new());
    assert_eq!(mill.place, after);
}

#[test]
fn a_mill_that_rests_keeps_what_it_has_begun_and_one_that_is_gone_loses_it() {
    let mut mill = Mill::new(&[("barley", 5), ("stone", 1)]);
    let barley = mill.key(BARLEY_BAGS);
    mill.wants(&[(BARLEY_BAGS, None, 50)]);
    let finished = mill.grinds(days(1, 4));
    // The bags that are finished have their husks too.
    let sack = ExactRatio::from(finished.values().sum::<u64>() * 140);
    let begun = mill.state().to_order.begun(barley, None).unwrap();
    let open = mill.stone_open();
    assert!(begun > ExactRatio::ZERO);
    mill.place.buildings[0].level_records[0].paused = true;
    for _ in 0..3 {
        mill.payday();
        mill.reload();
    }
    assert_eq!(mill.state().to_order.begun(barley, None).unwrap(), begun);
    assert_eq!(mill.stone_open(), open);

    let building = &mut mill.place.buildings[0];
    building.method_levels[mill.method] = 0;
    support::sync_levels(&mill.rules, building);
    mill.payday();
    let state = mill.state().clone();
    assert_eq!(state.to_order, ToOrder::default());
    assert_eq!(state.monthly_inputs, BTreeMap::new());
    // The bag's part and the stone's paid part are counted as lost, and the open stone stays.
    let lost = |id: &str| {
        let whole = state.spoiled_milli.get(id).copied().unwrap_or(0);
        ExactRatio::from(whole) + fraction_value(state.spoiled_fractions.get(id)).unwrap()
    };
    assert_eq!(lost(BARLEY_BAGS), &begun * ExactRatio::from(1000_u64));
    // A fifth of a bushel to the bag, and 700 thousandths of a sack to the bushel.
    assert_eq!(lost("husks"), begun * ExactRatio::from(140_u64) + sack);
    assert!(state.output_milli.is_empty() && state.output_fractions.is_empty());
    let in_pantry = ExactRatio::from(state.pantry_milli["stone"]);
    assert_eq!(lost("stone") + in_pantry, open);
}

#[test]
fn a_whole_day_puts_the_bags_and_sacks_in_the_store_and_a_poor_mill_is_slower() {
    // By the building's condition and its iron tools, the bushels ground.
    let ground = |condition: u32, iron: u64| {
        let mut mill = Mill::new(&[("barley", 40), ("stone", 1)]);
        // The people need no grain of the farm's.
        for id in ["oats", "white_fish", "butter"] {
            mill.place.pops[0].stock[good(&mill.rules, id)] = 100_000;
        }
        mill.place.buildings[0].condition.value = condition;
        mill.place.buildings[0].stock[good(&mill.rules, "iron_tools")] = iron;
        mill.wants(&[(BARLEY_BAGS, Some(0), 100)]);
        let (barley, husks) = (mill.key(BARLEY_BAGS), mill.key("husks"));
        let mut state = world(vec![mill.place.clone()]);
        let date = ck_sim::Date {
            year: 768,
            month: 6,
            day: 2,
            hour: 12,
        };
        let land = crate::LandCounts::default();
        let ledger = run_day_on(&mill.rules, &mut state, date, &land).unwrap();
        let recipes = &state.places[0].buildings[0].recipe_state;
        // The day is over, and with it its orders. Only the bag that is begun is kept.
        assert!(recipes.to_order.finished.is_empty() && recipes.to_order.orders.is_empty());
        let bags = ledger.produced[barley as usize];
        let begun = recipes.to_order.begun(barley, Some(0)).unwrap();
        let bushels = (ExactRatio::from(bags) + begun) / ExactRatio::from(5_u64);
        // Each bushel leaves 700 thousandths of a sack.
        let part = recipes.output_milli.get("husks").copied().unwrap_or(0);
        let part =
            ExactRatio::from(part) + fraction_value(recipes.output_fractions.get("husks")).unwrap();
        let sacks = ExactRatio::from(ledger.produced[husks as usize] * 1000) + part;
        assert_eq!(sacks, &bushels * ExactRatio::from(700_u64));
        bushels
    };
    let good_mill = ground(100_000, 0);
    assert!(good_mill > ExactRatio::ZERO);
    // Iron makes the quern no faster.
    assert_eq!(ground(100_000, 10), good_mill);
    assert_eq!(ground(60_000, 0), good_mill);
    assert_eq!(ground(30_000, 0), good_mill / ExactRatio::from(2_u64));
}

#[test]
fn a_miller_wears_no_iron_and_the_weaver_beside_one_as_much_as_before() {
    // By method, the thousandths of a tool worn in a year, and what the farm wants to buy.
    let year = |methods: &[&str]| {
        let mut mill = Mill::new(&[]);
        let definition = mill.rules.building_def("farm").unwrap().clone();
        let building = &mut mill.place.buildings[0];
        building.levels = u32::try_from(methods.len()).unwrap();
        building.method_levels.fill(0);
        for id in methods {
            let mut all = definition.methods.iter();
            building.method_levels[all.position(|item| item.id == *id).unwrap()] = 1;
        }
        support::sync_levels(&mill.rules, building);
        let wants = building_wants(&mill.rules, &mill.place, 0).wants;
        let building = &mut mill.place.buildings[0];
        let pools = crate::level_job_pools(&definition, &building.method_levels).unwrap();
        let staffed = pools.iter().map(|pool| pool.places * 1_000_000);
        let staffed = staffed.collect::<Vec<_>>();
        let mut worn = BTreeMap::<String, u64>::new();
        for _ in 0..366 {
            let needs = crate::upkeep::schedule_daily(&definition, building, &pools, &staffed, 366);
            for need in needs.unwrap() {
                let method = building.level_records[need.level].method as usize;
                let worn = worn
                    .entry(definition.methods[method].id.clone())
                    .or_default();
                *worn += need.milli;
            }
        }
        (worn, wants)
    };
    let (alone, wants) = year(&["weaving"]);
    assert_eq!(alone, BTreeMap::from([("weaving".into(), 100)]));
    assert_eq!(year(&["weaving", "hand_milling"]), (alone, wants));
}

#[test]
fn rules_that_make_something_of_nothing_are_refused() {
    let rules = shipped();
    let check = |change: &dyn Fn(&mut Method)| {
        let mut farm = rules.building_def("farm").unwrap().clone();
        let mut methods = farm.methods.iter();
        let at = methods.position(|item| item.id == "hand_milling").unwrap();
        change(&mut farm.methods[at]);
        check_method(&rules, &farm, &farm.methods[at])
            .and_then(|()| check_amounts(&rules, &farm.methods[at]))
    };
    assert_eq!(check(&|_| ()), Ok(()));
    let more = |id: &'static str, milli: u64| {
        check(&move |method| {
            *method.recipes[0]
                .outputs_milli
                .entry(id.into())
                .or_default() = milli;
        })
    };
    for (id, milli) in [(OAT_BAGS, 5001), ("husks", 999), (BARLEY_BAGS, 1000)] {
        assert!(more(id, milli).is_err(), "{id}");
    }
    assert!(check(&|method| method.recipes[1] = method.recipes[0].clone()).is_err());
    assert!(check(&|method| method.recipes.clear()).is_err());
    assert!(check(&|method| method.made_to_order = Some("fuel".into())).is_err());
    // A quern that wears no stone.
    assert!(check(&|method| method.recipes[1].extra_inputs.clear()).is_err());
    assert!(check(&|method| method.recipes[0].extra_inputs[0].quantity.numerator = 0).is_err());
}

#[test]
fn rules_whose_flour_or_husks_take_no_room_are_not_loaded() {
    let shipped = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game");
    let text = std::fs::read_to_string(shipped.join("economy.toml")).unwrap();
    // The rules are read with the files beside them.
    let folder = std::env::temp_dir().join(format!("ck877-rules-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for entry in std::fs::read_dir(&shipped).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != "economy.toml" {
            std::os::unix::fs::symlink(entry.path(), folder.join(entry.file_name())).unwrap();
        }
    }
    let load = |text: &str| {
        let path = folder.join("economy.toml");
        std::fs::write(&path, text).unwrap();
        Rules::load(path)
    };
    let as_shipped = load(&text).map(|_| ());
    let changed = [
        (OAT_BAGS, "volume_ml=4200"),
        (BARLEY_BAGS, "volume_ml=7600"),
        ("husks", "volume_ml=32000"),
    ]
    .map(|(id, volume)| {
        let (before, after) = text.split_once(&format!("id=\"{id}\"")).unwrap();
        assert!(after.contains(volume));
        let after = after.replacen(volume, "volume_ml=0", 1);
        load(&format!("{before}id=\"{id}\"{after}")).map(|_| ())
    });
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(as_shipped, Ok(()));
    for refused in changed {
        let problem = refused.unwrap_err().problem;
        assert!(problem.contains("a weight and a volume"), "{problem}");
    }
}

#[test]
fn a_saved_part_of_a_bag_has_to_fit_the_rules() {
    let mut mill = Mill::new(&[]);
    let definition = mill.rules.building_def("farm").unwrap().clone();
    let (flour, oats) = (mill.key(BARLEY_BAGS), mill.key("oats"));
    let half = split_fraction(&ExactRatio::from_unsigned(1, 2)).unwrap().1;
    let half = half.unwrap();
    for (good, fits) in [(flour, true), (oats, false), (u32::MAX, false)] {
        let parts = BTreeMap::from([(None, half.clone())]);
        mill.state().to_order.unfinished = BTreeMap::from([(good, parts)]);
        assert_eq!(
            valid(&mill.rules, &definition, &mill.place.buildings[0]),
            fits
        );
    }
    mill.state().to_order.unfinished = BTreeMap::from([(flour, BTreeMap::new())]);
    assert!(!valid(&mill.rules, &definition, &mill.place.buildings[0]));
}

/// A day at a mill with a bag that is nine tenths done, and with grain and stone that are already paid for. The farm's own store has no room
/// for a bag. Gives the bags made, and whether the mill's work and materials are as they were.
fn a_day_with_a_nearly_whole_bag(home_is_full: bool, recipient: Option<u32>) -> (u64, bool) {
    let mut mill = Mill::with(shipped(), &[("barley", 1), ("stone", 1)]);
    let barley = mill.key(BARLEY_BAGS);
    mill.place.buildings[0].stock[barley as usize] = 0;
    // Something was ground before, so that grain and stone are open.
    mill.wants(&[(BARLEY_BAGS, recipient, 1)]);
    let mut roomy = Mill::new(&[("barley", 1), ("stone", 1)]);
    roomy.wants(&[(BARLEY_BAGS, recipient, 1)]);
    assert!(roomy.grinds(days(9 * 218, 10 * 1000)).is_empty());
    mill.place.buildings[0].clone_from(&roomy.place.buildings[0]);
    if home_is_full {
        let people = mill.place.pops[0].workers + mill.place.pops[0].dependents;
        let limit = mill.rules.goods[barley as usize].pop_limit_milli * people / 1000;
        // More than the limit, for some of it spoils before noon.
        mill.place.pops[0].stock[barley as usize] = limit * 2;
    }
    mill.wants(&[(BARLEY_BAGS, recipient, 1)]);
    let before = mill.place.buildings[0].recipe_state.clone();
    let store = mill.place.buildings[0].stock.clone();
    let mut state = world(vec![mill.place.clone()]);
    let date = ck_sim::Date {
        year: 768,
        month: 6,
        day: 2,
        hour: 12,
    };
    let land = crate::LandCounts::default();
    let ledger = run_day_on(&mill.rules, &mut state, date, &land).unwrap();
    let building = &state.places[0].buildings[0];
    let after = &building.recipe_state;
    let untouched = after.monthly_inputs == before.monthly_inputs
        && after.pantry_milli == before.pantry_milli
        && after.to_order.unfinished == before.to_order.unfinished
        && after.output_milli == before.output_milli
        && building.stock == store;
    (ledger.produced[barley as usize], untouched)
}

#[test]
fn a_nearly_whole_bag_is_finished_only_where_there_is_room_for_it() {
    // The home that ordered it has room, and then none.
    assert_eq!(a_day_with_a_nearly_whole_bag(false, Some(0)), (1, false));
    assert_eq!(a_day_with_a_nearly_whole_bag(true, Some(0)), (0, true));
    // What is for sale has to fit in the farm's own store.
    assert_eq!(a_day_with_a_nearly_whole_bag(false, None), (0, true));
}

/// The bags that two mills plan for the same home, which has room for three. The first has this much barley. With `cattle` both farms also
/// have a butcher, so that their morning is shared out between him and the miller.
fn bags_for_a_home_with_room_for_three(first_mills_barley: u64, cattle: bool) -> [u64; 2] {
    let mut mill = Mill::with(shipped(), &[("barley", 9), ("stone", 1)]);
    let (barley, key) = (good(&mill.rules, BARLEY_BAGS), mill.key(BARLEY_BAGS));
    mill.fill_store();
    let pop = &mut mill.place.pops[0];
    let people = pop.workers + pop.dependents;
    pop.stock.fill(0);
    pop.stock[barley] = mill.rules.goods[barley].pop_limit_milli * people / 1000 - 3;
    if cattle {
        let farm = mill.rules.building_def("farm").unwrap();
        let butchers = farm.methods.iter().position(|method| {
            let mut recipes = method.recipes.iter();
            recipes.any(|recipe| matches!(recipe.input, RecipeInput::Butcher(_)))
        });
        let building = &mut mill.place.buildings[0];
        building.method_levels[butchers.unwrap()] = 1;
        support::sync_levels(&mill.rules, building);
        building.herds = vec![5; mill.rules.herd_species.len()];
    }
    mill.wants(&[(BARLEY_BAGS, Some(0), 2)]);
    let mut second = mill.place.buildings[0].clone();
    second.recipe_state.to_order.orders[0].wanted = 5;
    mill.place.buildings.push(second);
    mill.place.buildings[0].stock[good(&mill.rules, "barley")] = first_mills_barley;
    let plans = mill.morning().plans;
    assert!(plans.iter().all(|plan| plan.has_herd == cattle));
    let definition = mill.rules.building_def("farm").unwrap();
    let mut made = [0; 2];
    for ((made, plan), building) in made.iter_mut().zip(&plans).zip(&mill.place.buildings) {
        let mut state = building.recipe_state.clone();
        let booked = plan
            .recipes
            .book_orders(&mill.rules, definition, &mut state);
        booked.unwrap();
        *made = state.to_order.finished.get(&key).copied().unwrap_or(0);
    }
    made
}

#[test]
fn two_mills_do_not_count_on_the_same_room_in_a_home() {
    for cattle in [false, true] {
        assert_eq!(bags_for_a_home_with_room_for_three(9, cattle), [2, 1]);
        // A mill without grain takes no room from the other.
        assert_eq!(bags_for_a_home_with_room_for_three(0, cattle), [0, 3]);
    }
}

#[test]
fn an_order_without_grain_takes_no_room_from_the_next() {
    let mut mill = Mill::cramped(&[]);
    let barley = mill.key(BARLEY_BAGS);
    // The barley lies open, so that grinding it frees no room.
    for id in ["barley", "stone"] {
        mill.state().pantry_milli.insert(id.into(), 1000);
    }
    mill.fill_store();
    let straw = good(&mill.rules, "straw");
    while mill.room(barley) == 0 {
        mill.place.buildings[0].stock[straw] -= 1;
    }
    assert_eq!(mill.room(barley), 1);
    mill.wants(&[(OAT_BAGS, None, 1), (BARLEY_BAGS, None, 1)]);
    let made = mill.grinds(Fraction::integer(5));
    assert_eq!(made.get(&barley), Some(&1));
    assert!(!made.contains_key(&mill.key(OAT_BAGS)));
}

#[test]
fn two_flours_share_the_room_of_a_home() {
    let mut mill = Mill::with(shipped(), &[("oats", 9), ("barley", 9), ("stone", 2)]);
    let (oats, barley) = (mill.key(OAT_BAGS), mill.key(BARLEY_BAGS));
    for flour in [oats, barley] {
        mill.rules.goods[flour as usize].pop_limit_milli = 1_000_000;
    }
    mill.fill_store();
    let pop = &mut mill.place.pops[0];
    pop.stock.fill(0);
    let straw = good(&mill.rules, "straw");
    mill.rules.goods[straw].pop_limit_milli = 1_000_000_000;
    let people = pop.workers + pop.dependents;
    let takes = |rules: &Rules, stock: &[u64], good: usize| {
        crate::stock_receipts::pop_store_accepts(rules, people, stock, good, u64::MAX).unwrap()
    };
    pop.stock[straw] = takes(&mill.rules, &pop.stock, straw);
    while takes(&mill.rules, &pop.stock, barley as usize) < 2 {
        pop.stock[straw] -= 1;
    }
    let room = takes(&mill.rules, &pop.stock, barley as usize);
    let wanted = room - 1;
    mill.wants(&[(BARLEY_BAGS, Some(0), wanted), (OAT_BAGS, Some(0), 100)]);
    note_rooms(&mut mill.place).unwrap();
    let made = mill.grinds(Fraction::integer(20));
    let bags = |good| made.get(&good).copied().unwrap_or(0);
    assert_eq!(bags(barley), wanted);
    let mut stock = mill.place.pops[0].stock.clone();
    stock[barley as usize] += bags(barley);
    assert!(bags(oats) <= takes(&mill.rules, &stock, oats as usize));
}

#[test]
fn the_store_keeps_the_room_for_the_days_bags_through_the_noon_market() {
    let mut mill = Mill::new(&[("barley", 9), ("stone", 1)]);
    let barley = mill.key(BARLEY_BAGS);
    let cap = own_cap(&mill);
    mill.place.buildings[0].stock[barley as usize] = cap - 2;
    mill.wants(&[(BARLEY_BAGS, None, 9)]);
    let held = BTreeMap::from([(barley, 9)]);
    let stock = mill.place.buildings[0].stock.clone();
    room::hold(&mill.rules, &mut mill.place.buildings[0], &held, &stock).unwrap();
    assert_eq!(
        mill.place.buildings[0].recipe_state.held_room,
        BTreeMap::from([(barley, 2)])
    );
    // It is theirs when they are ground. Only two more bags fit, whatever time there is.
    let farm = mill.rules.building_def("farm").unwrap();
    release(&mill.rules, farm, &mut mill.place.buildings[0]);
    let made = mill.grinds(Fraction::integer(30));
    assert_eq!(made[&barley], 2);
}

/// The milling of a day once the noon market has done `market` to the place, and the plans that are left for its other work. Both together
/// use no more of any input than the morning has planned, and no more time.
fn after_the_market(
    mill: &mut Mill,
    market: impl FnOnce(&mut PlaceState),
) -> (
    Vec<crate::PlaceProductionLedger>,
    Vec<crate::daily_stage::BuildingMorning>,
) {
    let mut plans = mill.morning().plans;
    let held = |plan: &crate::daily_stage::BuildingMorning| plan.recipes.reservation.clone();
    let morning: Vec<_> = plans.iter().map(held).collect();
    let work: Vec<_> = plans.iter().map(|plan| plan.level_work.clone()).collect();
    market(&mut mill.place);
    let before = mill.place.buildings.clone();
    let levels = before.iter().map(|building| building.level_records.len());
    let factors: Vec<_> = levels.clone().map(|levels| vec![1000; levels]).collect();
    let tools: Vec<_> = levels
        .map(|levels| vec![Fraction::integer(1); levels])
        .collect();
    let prices = mill.place.prices_milli.clone();
    let (rules, place) = (&mill.rules, &mut mill.place);
    let ledgers =
        crate::daily_stage::work_orders(rules, place, &mut plans, &prices, &factors, &tools);
    for (at, (plan, morning)) in plans.iter().zip(&morning).enumerate() {
        let (before, now) = (&before[at], &mill.place.buildings[at]);
        let rest = &plan.recipes.reservation;
        for good in 0..mill.rules.goods.len() {
            let opened = before.stock[good].saturating_sub(now.stock[good]);
            assert!(opened + rest.stock[good] <= morning.stock[good]);
            let all = morning.pantry_milli[good] + 1000 * morning.stock[good];
            let id = &mill.rules.goods[good].id;
            let open = |it: &BuildingState| it.recipe_state.pantry_milli.get(id).copied();
            let used =
                (open(before).unwrap_or(0) + 1000 * opened).saturating_sub(open(now).unwrap_or(0));
            assert!(used + rest.pantry_milli[good] + 1000 * rest.stock[good] <= all + 999);
        }
        assert_eq!(plan.level_work, work[at]);
        let mut left = plan.recipes.recipes.iter();
        assert!(left.all(|item| item.order.is_none()));
    }
    (ledgers.unwrap(), plans)
}

/// The units of a good that were made.
fn made(ledgers: &[crate::PlaceProductionLedger], good: usize) -> u64 {
    ledgers.iter().map(|ledger| ledger.produced[good]).sum()
}

#[test]
fn a_home_that_the_noon_market_has_filled_gets_nothing_ground_and_the_others_keep_their_part() {
    for (next, expected) in [(None, 0), (Some((BARLEY_BAGS, Some(1), 2)), 2)] {
        let mut mill = Mill::cramped(&[]);
        let barley = good(&mill.rules, BARLEY_BAGS);
        for pop in &mut mill.place.pops {
            pop.stock.fill(0);
        }
        // Grain and stone lie open, and the store is full.
        for id in ["barley", "stone"] {
            mill.state().pantry_milli.insert(id.into(), 1000);
        }
        mill.fill_store();
        let orders: Vec<_> = [(BARLEY_BAGS, Some(0), 2)]
            .into_iter()
            .chain(next)
            .collect();
        mill.wants(&orders);
        let before = mill.place.buildings[0].recipe_state.clone();
        let (ledgers, _) = after_the_market(&mut mill, |place| {
            place.pops[0].stock[barley] = 1_000_000;
        });
        assert_eq!(made(&ledgers, barley), expected);
        let after = &mill.place.buildings[0].recipe_state;
        let made: u64 = after.to_order.orders.iter().map(|order| order.made).sum();
        assert_eq!(made, expected);
        let untouched = after.pantry_milli == before.pantry_milli
            && after.monthly_inputs == before.monthly_inputs
            && after.to_order.unfinished == before.to_order.unfinished;
        assert_eq!(untouched, next.is_none());
    }
}

#[test]
fn a_home_that_has_room_for_less_at_noon_gets_so_many_whole_bags() {
    let mut mill = Mill::cramped(&[]);
    let barley = good(&mill.rules, BARLEY_BAGS);
    // So small that only the number of bags counts.
    mill.rules.goods[barley].volume_ml = 1;
    for pop in &mut mill.place.pops {
        pop.stock.fill(0);
    }
    for id in ["barley", "stone"] {
        mill.state().pantry_milli.insert(id.into(), 1000);
    }
    mill.fill_store();
    // Half a bag is begun for the first home, and the morning means to finish it and two more.
    let half = split_fraction(&ExactRatio::from_unsigned(1, 2)).unwrap().1;
    let begun = BTreeMap::from([(Some(0), half.unwrap())]);
    let key = mill.key(BARLEY_BAGS);
    mill.state().to_order.unfinished = BTreeMap::from([(key, begun)]);
    mill.wants(&[(BARLEY_BAGS, Some(0), 3)]);
    let pop = &mill.place.pops[0];
    let people = pop.workers + pop.dependents;
    let limit = mill.rules.goods[barley].pop_limit_milli * people / 1000;
    let (ledgers, _) = after_the_market(&mut mill, |place| {
        place.pops[0].stock[barley] = limit - 1;
    });
    // The half that was missing takes a tenth of a bushel.
    assert_eq!(made(&ledgers, barley), 1);
    assert_eq!(mill.state().pantry_milli["barley"], 900);
    let order = &mill.place.buildings[0].recipe_state.to_order;
    assert_eq!(order.begun(key, Some(0)).unwrap(), ExactRatio::ZERO);
}

#[test]
fn an_order_that_goes_at_noon_leaves_its_bushel_closed_and_no_room_for_the_next() {
    let meal = |filled: bool| {
        let mut mill = Mill::cramped(&[("barley", 1)]);
        let (oats, barley) = (good(&mill.rules, OAT_BAGS), good(&mill.rules, BARLEY_BAGS));
        for id in ["oats", "stone"] {
            mill.state().pantry_milli.insert(id.into(), 1000);
        }
        // The store has as much barley flour as it may have, and no space left. Only an opened bushel makes room, for the oatmeal.
        mill.rules.goods[barley].volume_ml = 1;
        let straw = good(&mill.rules, "straw");
        mill.rules.goods[straw].volume_ml = 1000;
        let building = &mut mill.place.buildings[0];
        let cap = crate::daily_capacity::good_cap(&mill.rules, building, barley).unwrap();
        building.stock[barley] = cap;
        mill.fill_store();
        // The bushel stands in the store too.
        mill.place.buildings[0].stock[straw] -= 35;
        assert_eq!(mill.room(mill.key(OAT_BAGS)), 0);
        for pop in &mut mill.place.pops {
            pop.stock.fill(0);
        }
        mill.wants(&[(BARLEY_BAGS, Some(0), 1), (OAT_BAGS, None, 1)]);
        let (ledgers, _) = after_the_market(&mut mill, |place| {
            if filled {
                place.pops[0].stock[barley] = 1_000_000;
            }
        });
        (made(&ledgers, oats), mill.stock("barley"))
    };
    assert_eq!(meal(false), (1, 0));
    assert_eq!(meal(true), (0, 1));
}

/// Gives a building one worker of the first home in each of these jobs, and no others.
fn staff(place: &mut PlaceState, at: usize, jobs: &[&str]) {
    place.buildings[at].employment[0] = crate::Employment {
        workers: jobs.len().try_into().unwrap(),
        jobs: jobs.iter().map(|job| ((*job).into(), 1)).collect(),
        ..Default::default()
    };
    support::prepare_test_people(place);
}

/// A farm that grinds and brews.
fn brewery(stock: &[(&str, u64)]) -> Mill {
    let mut mill = Mill::cramped(stock);
    let farm = mill.rules.building_def("farm").unwrap();
    let mut methods = farm.methods.iter();
    let brewing = methods.position(|item| item.id == "brewing").unwrap();
    let building = &mut mill.place.buildings[0];
    building.method_levels[brewing] = 1;
    support::sync_levels(&mill.rules, building);
    staff(&mut mill.place, 0, &["miller", "peasant_labour"]);
    mill
}

#[test]
fn a_bushel_that_the_brewer_opens_later_makes_no_room_for_the_miller() {
    // The store is full in the morning, or the noon market fills it. Gives the bags made, and the bushels that are held for the ale.
    let meal = |noon: bool, full: bool| {
        let mut mill = brewery(&[("barley", 1)]);
        let (oats, barley) = (mill.key(OAT_BAGS), good(&mill.rules, "barley"));
        for id in ["oats", "stone"] {
            mill.state().pantry_milli.insert(id.into(), 1000);
        }
        let straw = good(&mill.rules, "straw");
        mill.rules.goods[straw].volume_ml = 1000;
        mill.fill_store();
        mill.place.buildings[0].stock[straw] -= 35;
        assert_eq!(mill.room(oats), 0);
        let free = |place: &mut PlaceState| place.buildings[0].stock[straw] -= 30;
        let fill = |place: &mut PlaceState| place.buildings[0].stock[straw] += 30;
        if noon || !full {
            free(&mut mill.place);
        }
        mill.wants(&[(OAT_BAGS, None, 1)]);
        let (ledgers, plans) = after_the_market(&mut mill, |place| {
            if noon && full {
                fill(place);
            }
        });
        let held = plans[0].recipes.reservation.stock[barley];
        (made(&ledgers, oats as usize), held)
    };
    for noon in [false, true] {
        assert_eq!(meal(noon, false), (1, 1));
        assert_eq!(meal(noon, true), (0, 1));
    }
}

#[test]
fn the_miller_and_the_brewer_share_the_open_grain_and_open_no_bushel_twice() {
    let mut mill = brewery(&[("barley", 3)]);
    let flour = good(&mill.rules, BARLEY_BAGS);
    for id in ["barley", "stone"] {
        mill.state().pantry_milli.insert(id.into(), 1000);
    }
    mill.wants(&[(BARLEY_BAGS, None, 4)]);
    let barley = good(&mill.rules, "barley");
    let planned = mill.morning().plans.remove(0).recipes;
    let debit = planned.debits(&mill.rules, &mill.place.buildings[0]);
    let debit = debit.unwrap()[barley];
    let (ledgers, mut plans) = after_the_market(&mut mill, |_| {});
    // Four bags take eight tenths of the open bushel, and none is opened for them.
    assert_eq!((made(&ledgers, flour), mill.stock("barley")), (4, 3));
    assert_eq!(mill.state().pantry_milli["barley"], 200);
    assert!(debit > 800);
    let prices = mill.place.prices_milli.clone();
    let farm = mill.rules.building_def("farm").unwrap();
    let rates = crate::daily_recipe::recipe_credit_rates(&mill.rules, farm).unwrap();
    let factors = vec![1000; mill.place.buildings[0].level_records.len()];
    // The brewer has used all his time, so he takes no more than he planned.
    let (rules, place) = (&mill.rules, &mut mill.place);
    for levels in &mut plans[0].level_work {
        levels.clear();
    }
    let ale = plans[0].process_reserved(rules, place, 0, &prices, 6, &factors, &rates);
    assert!(ale.unwrap().produced[good(&mill.rules, "ale")] > 0);
    let left = mill.stock("barley") * 1000 + mill.state().pantry_milli["barley"];
    assert_eq!(left, 4000 - debit);
}

#[test]
fn a_sack_of_husks_from_one_mill_takes_the_room_that_the_next_one_counted_on() {
    // The first mill grinds half a bag for the second home. Its husks make a whole sack if there were enough of them before, and with both
    // stores full it goes to its owner. That is the first home, which has room for one sack or one bag and has ordered a bag at the other mill.
    let bags = |sack: bool| {
        let mut mill = Mill::cramped(&[]);
        let (key, husks) = (mill.key(BARLEY_BAGS), good(&mill.rules, "husks"));
        for id in [key as usize, husks] {
            mill.rules.goods[id].volume_ml = 8000;
        }
        mill.state().pantry_milli.insert("stone".into(), 1000);
        mill.fill_store();
        for pop in &mut mill.place.pops {
            pop.stock.fill(0);
        }
        let mut second = mill.place.buildings[0].clone();
        let order = |recipient| Order {
            good: key,
            recipient: Some(recipient),
            wanted: 1,
            made: 0,
        };
        second.recipe_state.to_order.orders = vec![order(0)];
        let open = &mut second.recipe_state.pantry_milli;
        open.insert("barley".into(), 200);
        mill.place.buildings.push(second);
        mill.state().to_order.orders = vec![order(1)];
        mill.state().pantry_milli.insert("barley".into(), 100);
        if sack {
            mill.state().output_milli.insert("husks".into(), 990);
        }
        let straw = good(&mill.rules, "straw");
        mill.rules.goods[straw].pop_limit_milli = 1_000_000_000;
        mill.rules.goods[straw].volume_ml = 1000;
        let pop = &mut mill.place.pops[0];
        let people = pop.workers + pop.dependents;
        let takes = |rules: &Rules, stock: &[u64], good: usize| {
            crate::stock_receipts::pop_store_accepts(rules, people, stock, good, u64::MAX).unwrap()
        };
        pop.stock[straw] = takes(&mill.rules, &pop.stock, straw) - 8;
        assert_eq!(takes(&mill.rules, &pop.stock, key as usize), 1);
        // Both stores are full of straw in the larger bundles.
        for building in &mut mill.place.buildings {
            building.stock[straw] *= 8;
        }
        assert_eq!(mill.room(key), 0);
        let planned = mill.morning().plans;
        assert!(planned.iter().all(|plan| plan.recipes.recipes.len() == 1));
        let (ledgers, _) = after_the_market(&mut mill, |_| {});
        let second = &mill.place.buildings[1].recipe_state;
        (
            made(&ledgers, husks),
            made(&ledgers, key as usize),
            second.pantry_milli.get("barley").copied().unwrap_or(0),
        )
    };
    assert_eq!(bags(false), (0, 1, 0));
    assert_eq!(bags(true), (1, 0, 200));
}

#[test]
fn a_brewer_before_the_mill_does_not_take_the_room_for_a_bag_after_its_grain_is_used() {
    // On a whole day. Both farms are the first home's, which has room for one bag. The brewer's store is full, so his ale goes there too.
    let day = |orders: bool| {
        let mut mill = brewery(&[]);
        let key = mill.key(BARLEY_BAGS);
        let [husks, ale] = ["husks", "ale"].map(|id| good(&mill.rules, id));
        for good in &mut mill.rules.goods {
            good.spoil_ppm = 0;
        }
        for (good, litres) in [(husks, 1), (key as usize, 8)] {
            mill.rules.goods[good].volume_ml = litres * 1000;
        }
        for id in ["barley", "stone"] {
            mill.state().pantry_milli.insert(id.into(), 1000);
        }
        mill.fill_store();
        let (rules, place) = (&mill.rules, &mut mill.place);
        let at = swap_tests::add_building(rules, place, "farm", 1);
        swap_tests::own(place, at, 0, 1);
        place.buildings[at] = place.buildings[0].clone();
        staff(place, 0, &["peasant_labour"]);
        staff(place, at, &["miller"]);
        crate::fixtures::settle_the_rest(rules, place, &["ale", "husks", BARLEY_BAGS, OAT_BAGS]);
        let pop = &mut place.pops[0];
        pop.stock[ale] = 0;
        let people = pop.workers + pop.dependents;
        let takes = |stock: &[u64], id: usize| {
            crate::stock_receipts::pop_store_accepts(rules, people, stock, id, u64::MAX).unwrap()
        };
        pop.stock[husks] = takes(&pop.stock, husks) - 8;
        assert_eq!(takes(&pop.stock, key as usize), 1);
        if orders {
            place.buildings[at].recipe_state.to_order.orders = vec![Order {
                good: key,
                recipient: Some(0),
                wanted: 1,
                made: 0,
            }];
        }
        let mut state = world(vec![place.clone()]);
        let date = crate::fixtures::noon(768, 6, 2);
        let land = crate::LandCounts::default();
        let ledger = run_day_on(rules, &mut state, date, &land).unwrap();
        let home = &state.places[0].pops[0].stock;
        assert!(ledger.produced[ale] > 1);
        (ledger.produced[key as usize], home[key as usize], home[ale])
    };
    // His ale would fill the room, and the bag comes before it.
    assert_eq!(day(false), (0, 0, 1));
    assert_eq!(day(true), (1, 1, 0));
}

#[test]
fn two_mills_make_no_more_for_a_home_than_the_market_of_the_day_leaves_room_for() {
    // The bags that mills with orders for so many make on a whole day for the second home, which has room for four in the morning. With
    // `sale` the first home has cheese to sell, and the second buys some of it for oats. The mills are the first home's.
    let day = |wants: &[u64], sale: bool| {
        let mut mill = Mill::cramped(&[]);
        let key = mill.key(BARLEY_BAGS);
        let [oats, husks, cheese] = ["oats", "husks", "cow_cheese"].map(|id| good(&mill.rules, id));
        // Only what is made, bought and paid changes the room.
        for good in &mut mill.rules.goods {
            good.spoil_ppm = 0;
        }
        for (good, litres) in [(oats, 1), (husks, 1), (key as usize, 8)] {
            mill.rules.goods[good].volume_ml = litres * 1000;
        }
        for id in ["barley", "stone"] {
            mill.state().pantry_milli.insert(id.into(), 1000);
        }
        mill.fill_store();
        let (rules, place) = (&mill.rules, &mut mill.place);
        for _ in 1..wants.len() {
            let at = swap_tests::add_building(rules, place, "farm", 1);
            swap_tests::own(place, at, 0, 1);
            place.buildings[at] = place.buildings[0].clone();
        }
        let set = ["oats", "cow_cheese", "husks", BARLEY_BAGS, OAT_BAGS];
        crate::fixtures::settle_the_rest(rules, place, &set);
        crate::fixtures::want(rules, place, 0, "oats", 4000);
        let spare = if sale { 10_000 } else { 0 };
        crate::fixtures::spare(rules, place, 0, "cow_cheese", spare);
        crate::fixtures::spare(rules, place, 1, "oats", 10_000);
        place.prices_milli[cheese] = place.prices_milli[oats];
        let pop = &mut place.pops[1];
        pop.stock[cheese] = 0;
        let people = pop.workers + pop.dependents;
        let takes = |stock: &[u64], id: usize| {
            crate::stock_receipts::pop_store_accepts(rules, people, stock, id, u64::MAX).unwrap()
        };
        pop.stock[husks] = takes(&pop.stock, husks) - 4 * 8;
        assert_eq!(takes(&pop.stock, key as usize), 4);
        for (building, &wanted) in place.buildings.iter_mut().zip(wants) {
            building.recipe_state.to_order.orders = vec![Order {
                good: key,
                recipient: Some(1),
                wanted,
                made: 0,
            }];
        }
        let mut state = world(vec![place.clone()]);
        let date = crate::fixtures::noon(768, 6, 2);
        let land = crate::LandCounts::default();
        let ledger = run_day_on(rules, &mut state, date, &land).unwrap();
        ledger.produced[key as usize]
    };
    for wants in [&[4][..], &[2, 2], &[3, 4]] {
        assert_eq!((day(wants, false), day(wants, true)), (4, 3), "{wants:?}");
    }
}

#[test]
fn each_home_has_the_room_for_its_own_bag() {
    // Half a bag of barley flour is begun for each of two homes with room for one, and the store is full.
    let day = |oatmeal_for: u32| {
        let mut mill = Mill::cramped(&[]);
        let (barley, oats) = (mill.key(BARLEY_BAGS), mill.key(OAT_BAGS));
        for flour in [barley, oats] {
            mill.rules.goods[flour as usize].volume_ml = 8000;
        }
        for id in ["barley", "oats", "stone"] {
            mill.state().pantry_milli.insert(id.into(), 1000);
        }
        mill.fill_store();
        let straw = good(&mill.rules, "straw");
        mill.rules.goods[straw].pop_limit_milli = 1_000_000_000;
        mill.rules.goods[straw].volume_ml = 1000;
        mill.place.buildings[0].stock[straw] *= 8;
        let rules = &mill.rules;
        for pop in &mut mill.place.pops {
            pop.stock.fill(0);
            let people = pop.workers + pop.dependents;
            let takes = |stock: &[u64], good: usize| {
                crate::stock_receipts::pop_store_accepts(rules, people, stock, good, u64::MAX)
            };
            pop.stock[straw] = takes(&pop.stock, straw).unwrap() - 8;
            assert_eq!(takes(&pop.stock, barley as usize).unwrap(), 1);
        }
        let half = split_fraction(&ExactRatio::from_unsigned(1, 2)).unwrap().1;
        let begun = [0, 1].map(|home| (Some(home), half.clone().unwrap()));
        mill.state().to_order.unfinished = BTreeMap::from([(barley, begun.into())]);
        mill.wants(&[
            (BARLEY_BAGS, Some(0), 1),
            (BARLEY_BAGS, Some(1), 1),
            (OAT_BAGS, Some(oatmeal_for), 1),
        ]);
        note_rooms(&mut mill.place).unwrap();
        let made = mill.grinds(Fraction::integer(1));
        [barley, oats].map(|bags| made.get(&bags).copied().unwrap_or(0))
    };
    for home in [0, 1] {
        assert_eq!(day(home), [2, 0]);
    }
}

/// Half a bag of barley flour begun for each of two homes. The first has room for one bag, the second for none and the store for one.
fn one_bag_for_a_home_and_one_for_the_store() -> Mill {
    let mut mill = Mill::cramped(&[]);
    let (barley, straw) = (mill.key(BARLEY_BAGS), good(&mill.rules, "straw"));
    for id in ["barley", "oats", "stone"] {
        mill.state().pantry_milli.insert(id.into(), 1000);
    }
    // A bag takes as much room as eight bundles of straw.
    for flour in [BARLEY_BAGS, OAT_BAGS] {
        let flour = good(&mill.rules, flour);
        mill.rules.goods[flour].volume_ml = 8000;
    }
    mill.rules.goods[straw].volume_ml = 1000;
    mill.rules.goods[straw].pop_limit_milli = 1_000_000_000;
    for (pop, room) in mill.place.pops.iter_mut().zip([1, 0]) {
        pop.stock.fill(0);
        let people = pop.workers + pop.dependents;
        let takes = |stock: &[u64], good: usize| {
            crate::stock_receipts::pop_store_accepts(&mill.rules, people, stock, good, u64::MAX)
        };
        pop.stock[straw] = takes(&pop.stock, straw).unwrap() - 8 * room;
        assert_eq!(takes(&pop.stock, barley as usize).unwrap(), room);
    }
    mill.fill_store();
    while mill.room(barley) == 0 {
        mill.place.buildings[0].stock[straw] -= 1;
    }
    assert_eq!(mill.room(barley), 1);
    let half = split_fraction(&ExactRatio::from_unsigned(1, 2)).unwrap().1;
    let begun = [0, 1].map(|home| (Some(home), half.clone().unwrap()));
    mill.state().to_order.unfinished = BTreeMap::from([(barley, begun.into())]);
    mill
}

#[test]
fn a_bag_that_goes_to_the_store_finishes_what_is_begun_for_its_own_home() {
    let mut mill = one_bag_for_a_home_and_one_for_the_store();
    mill.wants(&[(BARLEY_BAGS, Some(0), 1), (BARLEY_BAGS, Some(1), 2)]);
    note_rooms(&mut mill.place).unwrap();
    let barley = mill.key(BARLEY_BAGS);
    // Half a bag of work for each. The store has no room for the second bag of the second home.
    let made = mill.grinds(Fraction::integer(1));
    assert_eq!(made[&barley], 2);
    assert_eq!(mill.state().to_order.unfinished, BTreeMap::new());
    assert_eq!(mill.state().pantry_milli["barley"], 800);
}

/// What no forecast can know yet: who will want flour. So a mill makes, uses and asks for nothing in one.
#[test]
fn a_mill_gives_nothing_in_a_forecast_and_asks_for_no_stone() {
    let mut mill = Mill::new(&[("barley", 30), ("oats", 30)]);
    mill.wants(&[(BARLEY_BAGS, None, 50), (OAT_BAGS, None, 50)]);
    note_rooms(&mut mill.place).unwrap();
    let stone = good(&mill.rules, "stone");
    assert_eq!(mill.orders_stone(), 0);
    mill.place.buildings[0].stock[stone] = 1;
    let (rules, building) = (mill.rules.judging(), &mill.place.buildings[0]);
    let definition = rules.building_def("farm").unwrap();
    let prices = &mill.place.prices_milli;
    let month =
        crate::recipe::monthly_recipe_projection(rules, definition, building, 6, 30, prices, None);
    let month = month.unwrap();
    assert!(month.nominal.iter().all(BTreeMap::is_empty));
    assert!(month.values.iter().all(|value| *value == ExactRatio::ZERO));
    assert_eq!(month.projected.stock, building.stock);
    let year = crate::recipe::yearly_recipe_value(rules, definition, building, 768, 6, prices);
    assert_eq!(year.unwrap(), ExactRatio::ZERO);
    // On the day itself it grinds.
    assert!(!mill.grinds(Fraction::integer(1)).is_empty());
}

/// The bags of barley flour that the mill's own store takes when it has none.
fn own_cap(mill: &Mill) -> u64 {
    let mut empty = mill.place.buildings[0].clone();
    let good = mill.key(BARLEY_BAGS) as usize;
    empty.stock[good] = 0;
    super::super::stock_receipts::own_make_room(&mill.rules, &empty, good).unwrap()
}

#[test]
fn an_order_without_room_makes_way_for_the_next() {
    let mut mill = Mill::with(shipped(), &[("barley", 9), ("stone", 1)]);
    let barley = mill.key(BARLEY_BAGS);
    mill.place.pops[0].stock[barley as usize] = 1_000_000;
    mill.wants(&[(BARLEY_BAGS, Some(0), 3)]);
    let pop = mill.place.pops[0].clone();
    mill.place.pops.push(pop);
    mill.place.pops[1].stock.fill(0);
    let orders = [(BARLEY_BAGS, Some(0), 3), (BARLEY_BAGS, Some(1), 1)];
    mill.wants(&orders);
    note_rooms(&mut mill.place).unwrap();
    assert_eq!(
        mill.grinds(Fraction::integer(1)),
        BTreeMap::from([(barley, 1)])
    );
    let orders = &mill.state().to_order.orders;
    assert_eq!((orders[0].made, orders[1].made), (0, 1));
}

#[test]
fn a_full_store_takes_flour_where_the_grain_it_comes_from_lay() {
    let mut mill = Mill::new(&[("stone", 1)]);
    let (grain, barley) = (good(&mill.rules, "barley"), mill.key(BARLEY_BAGS));
    for id in [grain, barley as usize] {
        mill.rules.goods[id].stacked_outside = false;
    }
    // Barley up to the roof.
    let room = |mill: &Mill, good| {
        crate::stock_receipts::own_make_room(&mill.rules, &mill.place.buildings[0], good).unwrap()
    };
    mill.rules.goods[grain].pop_limit_milli = 1_000_000;
    mill.place.buildings[0].stock[grain] = room(&mill, grain);
    // Less than what a bushel gives.
    assert!(room(&mill, barley as usize) < 5);
    // One bag takes a fifth of a bushel, and the whole sack leaves its place in the store.
    let mut full = Mill {
        rules: mill.rules.clone(),
        place: mill.place.clone(),
        method: mill.method,
    };
    while room(&full, barley as usize) > 0 {
        full.place.buildings[0].stock[grain] += 1;
    }
    full.wants(&[(BARLEY_BAGS, None, 1)]);
    assert_eq!(
        full.grinds(Fraction::integer(1)),
        BTreeMap::from([(barley, 1)])
    );
    mill.wants(&[(BARLEY_BAGS, None, 100)]);
    // Work that ends while the last bushel is still open, at any point, leaves nothing that the store does not take.
    for work in 1..=12 {
        let mut mill = Mill {
            rules: mill.rules.clone(),
            place: mill.place.clone(),
            method: mill.method,
        };
        let made = mill.grinds(Fraction::ratio(work, 4));
        let bags = made.get(&barley).copied().unwrap_or(0);
        assert!(bags <= room(&mill, barley as usize), "{work} {bags}");
        assert!(work < 12 || bags > 5);
    }
}

#[test]
fn flour_is_the_workers_as_far_as_the_grain_was_when_it_was_opened() {
    let grind = |mill: &mut Mill, bags: u128| mill.pass(days(bags * 218, 1000)).1;
    let mut mill = Mill::new(&[("barley", 1), ("stone", 1)]);
    let grain = mill.key("barley");
    mill.wants(&[(BARLEY_BAGS, Some(0), 100)]);
    let part = |units| crate::workers_part::FoodPart {
        units,
        counts: units,
        carry: 0,
    };
    let foods = &mut mill.place.buildings[0].workers_part.foods;
    foods.insert(grain, part(1));
    // A bushel that is all the workers'.
    assert_eq!(grind(&mut mill, 1), 1_000_000_000);
    mill.payday();
    mill.reload();
    let farm = mill.rules.building_def("farm").unwrap();
    assert!(valid(&mill.rules, farm, &mill.place.buildings[0]));
    mill.wants(&[(BARLEY_BAGS, Some(0), 100)]);
    assert_eq!(grind(&mut mill, 3), 1_000_000_000);
    // The next one is all the owner's.
    let building = &mut mill.place.buildings[0];
    building.stock[grain as usize] = 1;
    building.workers_part.foods.insert(grain, part(0));
    assert_eq!(grind(&mut mill, 2), 500_000_000);
    assert_eq!(grind(&mut mill, 1), 0);
}

#[test]
fn grain_without_a_row_for_the_workers_is_none_of_theirs() {
    let owners = |row: bool| {
        let mut mill = Mill::new(&[("barley", 2), ("stone", 1)]);
        let grain = mill.key("barley");
        mill.wants(&[(BARLEY_BAGS, Some(0), 100)]);
        let foods = &mut mill.place.buildings[0].workers_part.foods;
        foods.clear();
        if row {
            foods.insert(grain, crate::workers_part::FoodPart::default());
        }
        // Part of the first bushel, and then the rest of it with a part of the second.
        [2, 4].map(|bags| mill.pass(days(bags * 218, 1000)).1)
    };
    assert_eq!(owners(true), [0, 0]);
    assert_eq!(owners(false), [0, 0]);
}
