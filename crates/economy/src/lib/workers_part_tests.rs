//! The workers' part of the food in play (CK-796).

use super::*;
use crate::{
    DailyConsumptionLedger, EconomyState,
    contracts::{ContractBook, EstateHold, Resource},
    evening_keeping::{EveningWork, work_left, work_place},
    fixtures,
    food_energy::{FoodHistory, plate::Foods, supper::Table},
    run_noon_economy, run_supper, run_trade_hour, swap_tests, tests as support, total_stored_goods,
};

#[path = "workers_part_tests/paths.rs"]
mod paths;

const OWNERS: usize = 0;
const HANDS: usize = 1;
const MORE_HANDS: usize = 2;

fn at(month: u8, day: u8, hour: u8) -> Date {
    Date {
        year: 768,
        month,
        day,
        hour,
    }
}

fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

/// A farm that a home of ten peasants owns, and where a home of ten labourers works for wages. 400 thousandths of its food are the
/// labourers'. Every good costs 1, every nutrient is in the oats, and the homes have room for any amount of these foods.
struct Farm {
    rules: Rules,
    place: PlaceState,
    book: ContractBook,
}

const FOODS: [&str; 6] = [
    "oats",
    "cow_milk",
    "white_fish",
    "butter",
    "buttermilk",
    "ale",
];

impl Farm {
    fn new(diet: &[(&str, u16)], levels: &[&str], stock: &[(&str, u64)]) -> Self {
        let mut rules = fixtures::shipped();
        support::flatten_pasture(&mut rules);
        fixtures::enrich(&mut rules, "oats");
        for kind in ["peasant", "labourer"] {
            let diet = diet.iter().map(|&(id, share)| (id.to_owned(), share));
            rules.diet_profiles.insert(kind.into(), diet.collect());
        }
        for id in FOODS {
            let good = fixtures::good(&rules, id);
            rules.goods[good].volume_ml = 1;
            rules.goods[good].pop_limit_milli = 1_000_000_000;
        }
        for kind in &mut rules.buildings {
            kind.labour_share_pm = 400;
        }
        let mut place = fixtures::place(&rules, 3);
        for (pop, kind) in place
            .pops
            .iter_mut()
            .zip(["peasant", "labourer", "labourer"])
        {
            pop.kind = kind.into();
            (pop.workers, pop.dependents) = (10, 0);
        }
        (
            place.pops[MORE_HANDS].workers,
            place.pops[MORE_HANDS].dependents,
        ) = (0, 0);
        let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
        swap_tests::own(&mut place, farm, OWNERS, 1);
        let building = &mut place.buildings[farm];
        // Without an heir all who work at a farm own it.
        building.heir = Some(0);
        building.method_levels.fill(0);
        for id in levels {
            building.method_levels[method(&rules, id)] = 1;
        }
        support::sync_levels(&rules, building);
        for &(id, units) in stock {
            building.stock[fixtures::good(&rules, id)] = units;
        }
        support::prepare_test_people(&mut place);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = ck_sim::pop_id(index as u64 + 1);
        }
        place.prices_milli.fill(1);
        Self {
            rules,
            place,
            book: ContractBook::default(),
        }
    }

    fn good(&self, id: &str) -> usize {
        fixtures::good(&self.rules, id)
    }

    fn key(&self, id: &str) -> u32 {
        u32::try_from(self.good(id)).unwrap()
    }

    /// The farm owes a home this much for the month so far.
    fn owes(&mut self, pop: usize, claim: u64) {
        let slot = u32::try_from(pop).unwrap();
        self.place.buildings[0].wage_current.insert(slot, claim);
    }

    /// The store has room for this many units of a food and for the other foods besides.
    fn room(&mut self, id: &str, units: u64) {
        let good = self.good(id);
        let farm = &self.place.buildings[0];
        let capacity = crate::receipt_capacity_ml(&self.rules, farm).unwrap();
        let volume = u64::try_from(capacity).unwrap() / (units + 1) + 1;
        self.rules.goods[good].volume_ml = volume;
        let room = stock_receipts::own_make_accepts(&self.rules, farm, &farm.stock, good, 1_000);
        assert_eq!(room.unwrap(), units);
    }

    /// Runs `with` on the farm's receipts of one hour.
    fn day<T>(&mut self, with: impl FnOnce(&PartDay<'_>, &mut PlaceState) -> T) -> T {
        let holds = PlaceEstateLocks::before_parts(&self.place, &self.book).unwrap();
        let day = PartDay {
            rules: &self.rules,
            prices: &self.place.prices_milli.clone(),
            date: at(6, 6, 12),
            estate: &holds.building_rows(0, self.rules.goods.len()).unwrap(),
        };
        with(&day, &mut self.place)
    }

    /// The farm makes a food of nothing with a part. Returns the units that its owners' side sent on its way, those it kept among them.
    fn makes(&mut self, id: &str, units: u64) -> u64 {
        let good = self.good(id);
        let mut ledger = crate::PlaceProductionLedger::new(
            &self.place.id,
            self.rules.goods.len(),
            self.rules.herd_species.len(),
        );
        self.day(|day, place| {
            let mut output = vec![0; day.rules.goods.len()];
            output[good] = units;
            let growth = raw_growth(day.rules, &place.buildings[0], &output).unwrap();
            let mut routed = 0;
            day.receive(place, 0, &output, &growth, |place, output| {
                routed = output[good];
                crate::route_daily_raw(day.rules, place, 0, output, day.date, &mut ledger)
            })
            .unwrap();
            routed
        })
    }

    /// The next reckoning, as the day begins.
    fn reckon(&mut self) {
        let prices = self.place.prices_milli.clone();
        let day = at(6, 7, 12);
        begin_day(&self.rules, &mut self.place, &self.book, &prices, day).unwrap();
    }

    fn store(&self, id: &str) -> u64 {
        self.place.buildings[0].stock[self.good(id)]
    }

    fn home(&self, pop: usize, id: &str) -> u64 {
        self.place.pops[pop].stock[self.good(id)]
    }

    fn part(&self, id: &str) -> u64 {
        self.place.buildings[0].workers_part.counts(self.key(id))
    }

    fn drawn(&self, pop: usize) -> u64 {
        let drawn = &self.place.buildings[0].workers_part.drawn;
        drawn
            .get(&u32::try_from(pop).unwrap())
            .copied()
            .unwrap_or(0)
    }

    fn balance(&self, pop: usize) -> u64 {
        let crew = Crew::of(&self.place, 0, at(6, 6, 18)).unwrap();
        crew.map_or(0, |crew| crew.balances[pop])
    }

    /// An owner or the market takes units of a food past all holds. None if they are not there.
    fn sells(&mut self, id: &str, units: u64) -> Option<()> {
        let (good, key) = (self.good(id), self.key(id));
        let locks = PlaceEstateLocks::snapshot(&self.place, &self.book).unwrap();
        let held = locks.building_good_split(0, key).unwrap();
        let ordinary = daily_production::DrawSource::Ordinary;
        let farm = &mut self.place.buildings[0];
        daily_production::debit_building(farm, good, units, held, ordinary)
    }

    /// All homes eat, and between the first pass and the third `keeper` works and returns what it put into the store. `seen` looks at
    /// the evening as the first pass and as the third begins.
    fn supper(
        &mut self,
        keeper: impl FnOnce(&mut Self) -> Vec<Vec<u64>>,
        mut seen: impl FnMut(&crate::food_energy::supper::Evening),
    ) {
        let rules = self.rules.clone();
        let foods = Foods::new(&rules.goods).unwrap();
        let prices = self.place.prices_milli.clone();
        let (owners, allowances) =
            crate::daily_ownership(&mut self.place, rules.goods.len()).unwrap();
        let table = Table {
            rules: &rules,
            foods: &foods,
            prices: &prices,
            owners: &owners,
            no_supper: &[false; 3],
            latitude: 530_000,
            date: at(6, 6, 18),
        };
        let mut ledger = DailyConsumptionLedger::place_totals(&rules);
        let locks = PlaceEstateLocks::snapshot(&self.place, &self.book).unwrap();
        let mut evening = table.lay(&self.place, locks, allowances).unwrap();
        seen(&evening);
        let meals: Vec<_> = (0..3)
            .map(|pop| table.begin(&mut self.place, &mut evening, pop, None, &mut ledger))
            .collect();
        let received = keeper(self);
        let locks = PlaceEstateLocks::snapshot(&self.place, &self.book).unwrap();
        table
            .after_keeper(&self.place, &mut evening, locks, &received)
            .unwrap();
        seen(&evening);
        for (pop, meal) in meals.into_iter().enumerate() {
            let place = &mut self.place;
            let mut meal = meal.unwrap();
            if let Some(meal) = &mut meal {
                let eaten = table.finish(place, &mut evening, pop, meal, &mut ledger);
                eaten.unwrap();
            }
            let day = table.settle(place, &evening, pop, meal, None, &mut ledger);
            day.unwrap();
        }
    }

    fn eat(&mut self) {
        self.supper(|farm| vec![vec![0; farm.rules.goods.len()]], |_| ());
    }

    /// A day's work of the farm's keeping levels.
    fn keep(&mut self) -> Vec<Vec<u64>> {
        let rows = self.work();
        let prices = self.place.prices_milli.clone();
        let opening = total_stored_goods(&self.rules, &self.place).unwrap();
        let (rules, place) = (&self.rules, &mut self.place);
        let kept = work_place(
            rules,
            place,
            &self.book,
            &prices,
            at(6, 6, 18),
            &rows,
            opening,
            0,
        );
        kept.unwrap().received
    }

    fn work(&self) -> Vec<EveningWork> {
        let farm = &self.place.buildings[0];
        let kind = self.rules.buildings.iter().find(|kind| kind.id == "farm");
        let mut left = vec![Vec::new(); kind.unwrap().methods.len()];
        for level in &farm.level_records {
            left[level.method as usize].push((level.number, Fraction::integer(1)));
        }
        let levels = farm.level_records.len();
        let tools = vec![Fraction::integer(1); levels];
        work_left(&self.rules, farm, 0, &left, &vec![1000; levels], &tools).unwrap()
    }

    /// Payday at the farm, from its store. Returns what the homes are still owed.
    fn payday(&mut self) -> BTreeMap<u32, u64> {
        let definition = self.rules.buildings.iter().find(|kind| kind.id == "farm");
        let (owners, _) = owner_shares_readonly(&self.place, 0).unwrap();
        let farm = &mut self.place.buildings[0];
        crate::wage_payments::pay_committed_wages(
            &self.rules,
            &self.place.prices_milli,
            &mut self.place.pops,
            farm,
            definition.unwrap(),
            0,
            &vec![0; self.rules.goods.len()],
            &[],
            30,
            &owners,
        )
        .unwrap();
        farm.wage_arrears.clone()
    }
}

const OATS: &[(&str, u16)] = &[("oats", 1000)];

#[test]
fn the_part_is_cut_to_the_wages_before_anything_goes_home() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    farm.room("oats", 30);
    farm.owes(HANDS, 25);
    assert_eq!(farm.makes("oats", 100), 100);
    assert_eq!((farm.store("oats"), farm.part("oats")), (30, 25));
    assert_eq!((farm.home(HANDS, "oats"), farm.drawn(HANDS)), (0, 0));
    assert_eq!(farm.home(OWNERS, "oats"), 70);
    // The owners may take the five that are past the part, and no more.
    assert!(farm.sells("oats", 6).is_none());
    farm.sells("oats", 5).unwrap();
    assert!(farm.sells("oats", 1).is_none());
    assert_eq!(farm.part("oats"), 25);
}

#[test]
fn what_the_store_cannot_hold_of_the_part_goes_home_or_stays_owed() {
    for has_room in [true, false] {
        let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
        farm.room("oats", 30);
        farm.owes(HANDS, 40);
        if !has_room {
            farm.place.pops[HANDS].workers = 0;
            farm.place.pops[HANDS].dependents = 0;
        }
        let home = if has_room { 10 } else { 0 };
        assert_eq!(farm.makes("oats", 100), 100 - home);
        assert_eq!((farm.store("oats"), farm.part("oats")), (30, 30));
        assert_eq!((farm.home(HANDS, "oats"), farm.drawn(HANDS)), (home, home));
        assert_eq!(farm.balance(HANDS), 40 - home);
        assert_eq!(farm.home(OWNERS, "oats"), 70 - home);
        assert!(farm.sells("oats", 1).is_none());
    }
}

/// The spec's two receipts of one day: ten oats and ten of forty fish count 2 and 8 against a balance of 10.
fn two_receipts() -> Farm {
    let mut farm = Farm::new(&[("oats", 500), ("fish", 500)], &["mixed_farming"], &[]);
    farm.room("oats", 10);
    farm.owes(HANDS, 25);
    assert_eq!(farm.makes("oats", 100), 85);
    assert_eq!((farm.store("oats"), farm.part("oats")), (10, 10));
    assert_eq!((farm.home(HANDS, "oats"), farm.drawn(HANDS)), (15, 15));
    assert_eq!(farm.balance(HANDS), 10);
    assert_eq!(farm.makes("white_fish", 100), 100);
    assert_eq!((farm.part("oats"), farm.part("white_fish")), (2, 8));
    assert_eq!((farm.home(HANDS, "oats"), farm.drawn(HANDS)), (15, 15));
    farm
}

#[test]
fn a_second_receipt_cuts_the_first_food_too() {
    let mut farm = two_receipts();
    // Nothing at home, so that the hands are hungry and open all that they may.
    let oats = farm.good("oats");
    farm.place.pops[HANDS].stock[oats] = 0;
    farm.place.pops[HANDS].workers = 100;
    support::prepare_test_people(&mut farm.place);
    farm.place.pops[OWNERS].stock[oats] = 10_000;
    let mut rights = Vec::new();
    let (oats, fish) = (farm.good("oats"), farm.good("white_fish"));
    farm.supper(
        |farm| vec![vec![0; farm.rules.goods.len()]],
        |evening| {
            rights.push([oats, fish].map(|good| evening.right_at_work(HANDS, 0, good).0));
        },
    );
    assert_eq!(rights[0], [2, 8]);
    assert_eq!((farm.balance(HANDS), farm.drawn(HANDS)), (0, 25));
    assert_eq!((farm.part("oats"), farm.part("white_fish")), (0, 0));
    assert_eq!(farm.payday(), BTreeMap::new());
    assert_eq!(farm.home(HANDS, "oats"), 0);
}

#[test]
fn what_is_bought_after_a_sale_makes_no_part() {
    let mut farm = two_receipts();
    farm.sells("oats", 8).unwrap();
    assert_eq!(farm.part("oats"), 2);
    let oats = farm.good("oats");
    farm.place.buildings[0].stock[oats] += 8;
    farm.owes(HANDS, 1_000);
    farm.reckon();
    assert_eq!((farm.part("oats"), farm.part("white_fish")), (2, 40));
}

#[test]
fn a_right_fixed_before_the_meal_is_a_ceiling() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    farm.owes(HANDS, 10);
    let oats = farm.good("oats");
    for pop in [OWNERS, HANDS] {
        farm.place.pops[pop].stock[oats] = 10_000;
    }
    farm.makes("white_fish", 25);
    assert_eq!(farm.part("white_fish"), 10);
    let (fish, milk) = (farm.good("white_fish"), farm.good("cow_milk"));
    let mut rights = Vec::new();
    let mut owners = Vec::new();
    farm.supper(
        |farm| {
            farm.makes("cow_milk", 100);
            assert_eq!((farm.part("white_fish"), farm.part("cow_milk")), (2, 8));
            let mut received = vec![0; farm.rules.goods.len()];
            received[milk] = 100;
            vec![received]
        },
        |evening| {
            rights.push([fish, milk].map(|good| evening.right_at_work(HANDS, 0, good)));
            owners.push([fish, milk].map(|good| evening.rights.most(OWNERS, 0, good, u64::MAX)));
        },
    );
    assert_eq!(rights, [[(10, 10), (0, 10)], [(2, 10), (8, 10)]]);
    assert_eq!(owners, [[15, 0], [15, 92]]);
    // What they had for a helping came off their pay.
    assert_eq!(farm.balance(HANDS) + farm.drawn(HANDS), 10);
}

#[test]
fn hungry_hands_have_no_claim_on_the_barley_for_ale() {
    for part in [0, 2] {
        let mut farm = Farm::new(OATS, &["brewing"], &[("barley", 50)]);
        let oats = farm.good("oats");
        farm.place.pops[OWNERS].stock[oats] = 10_000;
        farm.owes(HANDS, part);
        if part > 0 {
            let barley = farm.key("barley");
            let foods = &mut farm.place.buildings[0].workers_part.foods;
            let two = FoodPart {
                units: part,
                counts: part,
                carry: 0,
            };
            foods.insert(barley, two);
        }
        farm.eat();
        // Of the farm's fifty bushels the hands open none but their own part.
        let opened = farm.drawn(HANDS);
        assert_eq!(opened > 0, part > 0);
        assert!(opened <= part);
        assert_eq!(farm.store("barley"), 50 - opened);
    }
}

#[test]
fn hands_eat_at_work_within_what_they_are_owed() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    let (oats, slot) = (farm.good("oats"), u32::try_from(HANDS).unwrap());
    let kcal = farm.rules.goods[oats].kcal;
    let job = crate::Employment {
        workers: 10,
        jobs: BTreeMap::from([("peasant_labour".to_owned(), 10)]),
        ..crate::Employment::default()
    };
    farm.place.buildings[0].employment[HANDS] = job.clone();
    farm.place.pops[HANDS].employment[0] = job;
    farm.place.pops[OWNERS].stock[oats] = 10_000;
    // Ten hands have worked twelve of the thirty days of June at 10 a month each.
    let worked = &mut farm.place.trade.worked_days_millionths;
    worked.insert((0, slot, "peasant_labour".into()), 120_000_000);
    let offers = &mut farm.place.buildings[0].wage_offers;
    offers.insert("peasant_labour".into(), 10);
    assert_eq!(farm.balance(HANDS), 40);

    farm.makes("oats", 500);
    assert_eq!(farm.part("oats"), 40);
    farm.place.prices_milli[oats] = 13;
    farm.reckon();
    // At thirteen a bushel the forty that they are owed are three bushels, and the thirty-nine are what they draw at most.
    assert_eq!(farm.part("oats"), 3);
    farm.eat();
    let opened = farm.drawn(HANDS) / 13;
    assert!((1..=3).contains(&opened), "{opened}");
    assert_eq!(farm.drawn(HANDS), 13 * opened);
    assert_eq!(farm.store("oats"), 500 - opened);
    assert_eq!(farm.part("oats"), 3 - opened);
    let hands = &farm.place.pops[HANDS].consumption;
    assert_eq!(
        hands.food_history.expected_kcal(),
        u128::from(opened * kcal)
    );
    let owners = &farm.place.pops[OWNERS].consumption;
    assert_eq!(
        owners.food_out_history.expected_kcal(),
        u128::from(opened * kcal)
    );

    // They open no bushel that they are not yet owed.
    farm.place.buildings[0].workers_part.drawn.insert(slot, 28);
    farm.place.pops[HANDS].consumption.pantry_kcal.fill(0);
    farm.reckon();
    farm.eat();
    assert_eq!(farm.drawn(HANDS), 28);

    // The price moves, and payday goes by the worth on the days they drew.
    farm.place.prices_milli[oats] = 1;
    farm.place.buildings[0].wage_arrears.insert(slot, 20);
    farm.owes(HANDS, 30);
    let store = farm.store("oats");
    assert_eq!(farm.payday(), BTreeMap::new());
    let paid = farm.home(HANDS, "oats");
    // Payday reckons the ten hands' whole month of a hundred with what was owed, less the twenty-eight.
    assert_eq!(paid, 20 + 30 + 100 - 28);
    assert!(store - farm.store("oats") >= paid);
    let part = &farm.place.buildings[0].workers_part;
    assert!(part.drawn.is_empty());
    assert_eq!(part.foods.values().map(|food| food.units).sum::<u64>(), 0);
}

#[test]
fn two_homes_draw_within_their_own_and_a_claim_moves_with_its_worth() {
    let mut farm = Farm::new(&[("fish", 1000)], &["mixed_farming"], &[]);
    farm.place.pops[MORE_HANDS].workers = 10;
    support::prepare_test_people(&mut farm.place);
    farm.owes(HANDS, 30);
    farm.owes(MORE_HANDS, 10);
    farm.makes("white_fish", 100);
    assert_eq!(farm.part("white_fish"), 40);
    farm.eat();
    let drawn = [HANDS, MORE_HANDS].map(|pop| farm.drawn(pop));
    assert!(drawn[0] <= 30 && drawn[1] <= 10, "{drawn:?}");
    assert!(drawn[1] > 0, "{drawn:?}");

    // Half of a home goes to the other. Together they can draw no more than before.
    let farm_state = &mut farm.place.buildings[0];
    farm_state.workers_part.drawn = BTreeMap::from([(1, 20)]);
    farm_state.workers_part.month_days = 30;
    farm_state.wage_current = BTreeMap::from([(1, 30)]);
    let before = farm.balance(HANDS);
    crate::transfer_wage_claims(&mut farm.place, HANDS, Some(MORE_HANDS), 5, 10).unwrap();
    assert_eq!((farm.drawn(HANDS), farm.drawn(MORE_HANDS)), (10, 10));
    assert_eq!(farm.balance(HANDS) + farm.balance(MORE_HANDS), before);
    // Who leaves the place leaves the claim and its worth behind.
    crate::transfer_wage_claims(&mut farm.place, MORE_HANDS, None, 10, 10).unwrap();
    assert_eq!((farm.drawn(HANDS), farm.drawn(MORE_HANDS)), (10, 0));
}

#[test]
fn the_worth_drawn_goes_with_its_part_of_the_whole_claim() {
    for staged in [false, true] {
        let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
        let slot = u32::try_from(HANDS).unwrap();
        // Twenty are saved, and 240 days of the thirty of June at 10 a month have earned eighty.
        farm.owes(HANDS, 20);
        let worked = &mut farm.place.trade.worked_days_millionths;
        worked.insert((0, slot, "peasant_labour".into()), 240_000_000);
        let building = &mut farm.place.buildings[0];
        building.wage_offers.insert("peasant_labour".into(), 10);
        building.workers_part.drawn.insert(slot, 30);
        building.workers_part.month_days = 30;
        assert_eq!(farm.balance(HANDS), 70);

        // Half of the home takes ten of the hundred with it, and three of the thirty.
        let rules = farm.rules.clone();
        let half = |farm: &mut Farm| {
            if staged {
                let mut world = fixtures::world(vec![farm.place.clone()]);
                let mut snapshot =
                    crate::staged_assets::Snapshot::capture(&farm.place, HANDS).unwrap();
                let (from, to) = ((0, HANDS), (0, MORE_HANDS));
                crate::staged_assets::transfer(&rules, &mut world, from, to, &mut snapshot, 5)
                    .unwrap();
                farm.place = world.places.remove(0);
            } else {
                crate::transfer_wage_claims(&mut farm.place, HANDS, Some(MORE_HANDS), 5, 10)
                    .unwrap();
            }
        };
        half(&mut farm);
        assert_eq!((farm.drawn(HANDS), farm.drawn(MORE_HANDS)), (27, 3));
        assert_eq!((farm.balance(HANDS), farm.balance(MORE_HANDS)), (63, 7));
        // Five of ninety are one and a half of the twenty-seven, and the home that stays keeps the odd one.
        half(&mut farm);
        assert_eq!((farm.drawn(HANDS), farm.drawn(MORE_HANDS)), (26, 4));
    }
}

#[test]
fn a_home_takes_what_it_can_pay_for_though_it_cannot_pay_for_all_it_may_take() {
    for oats_at_home in [10_000, 0] {
        let mut farm = Farm::new(OATS, &["mixed_farming"], &[("cow_milk", 1), ("oats", 1)]);
        farm.place.pops[MORE_HANDS].workers = 10;
        support::prepare_test_people(&mut farm.place);
        let [milk, oats] = ["cow_milk", "oats"].map(|id| farm.good(id));
        farm.place.prices_milli[milk] = 10;
        farm.place.prices_milli[oats] = 6;
        farm.owes(HANDS, 10);
        farm.owes(MORE_HANDS, 6);
        for good in [milk, oats] {
            let one = FoodPart {
                units: 1,
                counts: 1,
                carry: 0,
            };
            let foods = &mut farm.place.buildings[0].workers_part.foods;
            foods.insert(u32::try_from(good).unwrap(), one);
        }
        for pop in [OWNERS, MORE_HANDS] {
            farm.place.pops[pop].stock[oats] = 10_000;
        }
        farm.place.pops[HANDS].stock[oats] = oats_at_home;
        let mut rights = Vec::new();
        farm.supper(
            |farm| vec![vec![0; farm.rules.goods.len()]],
            |evening| rights.push([milk, oats].map(|good| evening.right_at_work(HANDS, 0, good).0)),
        );
        // One of each is worth sixteen together. The home of the ten that are owed has the right to both.
        assert_eq!(rights[0], [1, 1]);
        // With its own oats it has the milk for a helping, for its ten. Without them its plate is the bushel, for six, and the four that
        // are left buy no milk.
        let left = if oats_at_home > 0 { [0, 1] } else { [1, 0] };
        assert_eq!([farm.store("cow_milk"), farm.store("oats")], left);
        let worth = if oats_at_home > 0 { 10 } else { 6 };
        assert_eq!(
            (farm.drawn(HANDS), farm.balance(HANDS)),
            (worth, 10 - worth)
        );
        assert_eq!((farm.drawn(MORE_HANDS), farm.balance(MORE_HANDS)), (0, 6));
    }
}

#[test]
fn the_curer_takes_from_both_sides_and_each_keeps_its_own() {
    let stock = [("sea_salt", 50), ("hardwood", 5)];
    let mut farm = Farm::new(OATS, &["fish_curing"], &stock);
    farm.owes(HANDS, 1_000);
    farm.makes("white_fish", 100);
    let part = farm.part("white_fish");
    assert_eq!((farm.store("white_fish"), part), (100, 40));
    farm.keep();
    // The farm has room for little cured fish, and the rest of it went to the homes.
    let cured = |farm: &Farm| {
        let theirs = farm.part("cured_fish") + farm.home(HANDS, "cured_fish");
        let all = [OWNERS, HANDS].map(|pop| farm.home(pop, "cured_fish"));
        (theirs, all.iter().sum::<u64>() + farm.store("cured_fish"))
    };
    let left = farm.store("white_fish");
    let (theirs, made) = cured(&farm);
    assert!(made > 0 && left < 100);
    let used = 100 - left;
    let parts = largest_remainder(used, &[40, 60]).unwrap();
    assert_eq!(farm.part("white_fish"), 40 - parts[0]);
    // The proportion of the opened fish, on the pounds that were made.
    let expected = made * parts[0] / used;
    assert!(theirs.abs_diff(expected) <= 1, "{theirs} of {made}");

    // The hands take none and the owners sell all of theirs, so the next batch is the hands' alone.
    farm.sells("white_fish", left - farm.part("white_fish"))
        .unwrap();
    let fish = farm.part("white_fish");
    assert_eq!(farm.store("white_fish"), fish);
    farm.keep();
    assert!(farm.part("white_fish") < fish);
    let (next, all) = cured(&farm);
    assert!(all > made);
    assert!((next - theirs).abs_diff(all - made) <= 1);
}

#[test]
fn a_recipe_plans_past_an_older_hold_and_takes_from_the_part() {
    let stock = [("sea_salt", 50), ("hardwood", 5), ("white_fish", 20)];
    let mut farm = Farm::new(OATS, &["fish_curing"], &stock);
    farm.owes(HANDS, 1_000);
    let fish = farm.key("white_fish");
    let heir = farm.place.pops[MORE_HANDS].id;
    let hold = EstateHold {
        pop: heir,
        place: farm.place.id.clone(),
        buildings: BTreeMap::from([(0, BTreeMap::from([(Resource::Good(fish), 20)]))]),
        ..EstateHold::default()
    };
    farm.book.estates.insert(heir, hold);
    farm.makes("white_fish", 25);
    farm.sells("white_fish", 15).unwrap();
    assert_eq!(
        (farm.store("white_fish"), farm.part("white_fish")),
        (30, 10)
    );
    farm.keep();
    assert!(farm.store("cured_fish") > 0);
    let left = farm.store("white_fish");
    assert!((20..30).contains(&left), "{left}");
    assert_eq!(farm.part("white_fish"), left - 20);
    assert_eq!(farm.part("cured_fish"), farm.store("cured_fish"));
}

#[test]
fn what_lies_opened_in_the_pantry_is_nobodys() {
    let stock = [("cow_milk", 3), ("sea_salt", 5)];
    let mut farm = Farm::new(OATS, &["butter_making"], &stock);
    let (milk, butter) = (farm.good("cow_milk"), farm.key("butter"));
    let kind = farm.rules.buildings.iter().find(|kind| kind.id == "farm");
    let definition = kind.unwrap().clone();
    let churning = method(&farm.rules, "butter_making");
    let recipe = &definition.methods[churning].recipes[0];
    let mut days = vec![Fraction::integer(0); definition.methods.len()];
    days[churning] = Fraction::ratio(recipe.work_milli.into(), 1000);
    // Two and a half gallons to the pound. Returns what the workers' part of a pound of butter grows by.
    let batch = |farm: &mut Farm| {
        let zero = vec![HoldSplit::default(); farm.rules.goods.len()];
        let plan = crate::daily_recipe::plan_after(
            &farm.rules,
            &definition,
            &farm.place.buildings[0],
            &farm.place.prices_milli,
            6,
            &zero,
            &days,
            &BTreeMap::new(),
            Some(crate::daily_recipe::keeping::Keeper::new(
                &farm.rules,
                &farm.place,
                0,
            )),
        )
        .unwrap();
        let stock = plan.reservation.stock.iter();
        let split: Vec<_> = stock.map(|&old| HoldSplit { old, made: 0 }).collect();
        let (opened, theirs) = plan
            .consume_shared(
                &farm.rules,
                &definition,
                &mut farm.place.buildings[0],
                &split,
                &zero,
            )
            .unwrap();
        assert_eq!(opened[milk], 3);
        let mut made = vec![0; farm.rules.goods.len()];
        made[butter as usize] = 1000;
        growth(&farm.rules, &definition, &made, &theirs).unwrap()[&butter]
    };
    let all_theirs = FoodPart {
        units: 3,
        counts: 3,
        carry: 0,
    };
    let foods = &mut farm.place.buildings[0].workers_part.foods;
    foods.insert(u32::try_from(milk).unwrap(), all_theirs);
    assert_eq!(batch(&mut farm), UNIT);
    assert_eq!(farm.part("cow_milk"), 0);

    // Half a gallon is left of what was opened. With a quarter of it the dairy opens three gallons of the owners' milk.
    let building = &mut farm.place.buildings[0];
    assert_eq!(building.recipe_state.pantry_milli["cow_milk"], 500);
    building
        .recipe_state
        .pantry_milli
        .insert("cow_milk".into(), 250);
    building.stock[milk] = 3;
    // 400 thousandths of a tenth of the milk.
    assert_eq!(batch(&mut farm), UNIT / 25);
}

#[test]
fn an_estate_holds_what_stands_past_the_part() {
    for older in [0, 70] {
        let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
        farm.owes(HANDS, 1_000);
        farm.makes("oats", 100);
        let oats = farm.key("oats");
        if older > 0 {
            let heir = farm.place.pops[MORE_HANDS].id;
            let hold = EstateHold {
                pop: heir,
                place: farm.place.id.clone(),
                buildings: BTreeMap::from([(0, BTreeMap::from([(Resource::Good(oats), older)]))]),
                building_made: BTreeMap::from([(0, BTreeMap::from([(oats, older)]))]),
                ..EstateHold::default()
            };
            farm.book.estates.insert(heir, hold);
            farm.reckon();
            assert_eq!(farm.part("oats"), 30);
        }
        farm.book.capture_estate(&farm.place, OWNERS).unwrap();
        let estate = &farm.book.estates[&farm.place.pops[OWNERS].id];
        let held = estate
            .buildings
            .get(&0)
            .and_then(|row| row.get(&Resource::Good(oats)));
        let expected = if older > 0 { None } else { Some(60) };
        assert_eq!(held.copied().filter(|&units| units > 0), expected);
        let locks = PlaceEstateLocks::snapshot(&farm.place, &farm.book).unwrap();
        assert_eq!(locks.part(0, oats), farm.part("oats"));
        let free = locks.building_available(0, Resource::Good(oats), 100);
        assert_eq!(free, Some(0));
    }
}

#[test]
fn the_part_spoils_with_the_store_and_the_wage_stays_owed() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    farm.owes(HANDS, 1_000);
    let milk = farm.good("cow_milk");
    farm.rules.goods[milk].spoil_ppm = 500_000;
    let kind = farm
        .rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm");
    kind.unwrap().spoil_pm.goods.insert("cow_milk".into(), 1000);
    farm.makes("cow_milk", 30);
    assert_eq!((farm.store("cow_milk"), farm.part("cow_milk")), (30, 12));
    spoilage::spoil_place(&farm.rules, &mut farm.place, &mut farm.book).unwrap();
    let left = farm.store("cow_milk");
    assert!(left < 30);
    assert_eq!(farm.part("cow_milk"), 12 - 12 * (30 - left) / 30);
    assert_eq!((farm.balance(HANDS), farm.drawn(HANDS)), (1_000, 0));
}

#[test]
fn the_records_have_each_food_on_its_day_and_once() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    let oats = farm.good("oats");
    let kcal = farm.rules.goods[oats].kcal;
    farm.room("oats", 8);
    farm.owes(HANDS, 10);
    // Eight stay, and two of the ten that are the hands' go home.
    farm.makes("oats", 25);
    assert_eq!((farm.part("oats"), farm.home(HANDS, "oats")), (8, 2));
    farm.place.pops[HANDS].stock[oats] = 0;
    farm.place.pops[OWNERS].stock[oats] = 10_000;
    farm.eat();
    let opened = farm.drawn(HANDS) - 2;
    assert!(opened > 0);
    let day = FoodHistory::default();
    let mut expected = day.clone();
    assert!(expected.receive((2 + opened) * kcal));
    let records = |farm: &Farm| {
        [
            farm.place.pops[HANDS].consumption.food_history.clone(),
            farm.place.pops[OWNERS].consumption.food_out_history.clone(),
        ]
    };
    assert_eq!(records(&farm), [expected.clone(), expected.clone()]);
    for pop in &mut farm.place.pops {
        pop.consumption.food_history.advance_month();
        pop.consumption.food_out_history.advance_month();
    }
    assert_eq!(farm.payday(), BTreeMap::new());
    expected.advance_month();
    assert!(expected.receive((8 - opened) * kcal));
    assert_eq!(records(&farm), [expected.clone(), expected]);
}

fn world(farm: Farm) -> (Rules, EconomyState) {
    let mut place = farm.place;
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = ck_sim::pop_id(index as u64 + 1);
    }
    place.pops.truncate(2);
    for building in &mut place.buildings {
        building.employment.truncate(2);
    }
    (farm.rules, fixtures::world(vec![place]))
}

fn reloaded(part: &WorkersPart) -> WorkersPart {
    let mut bytes = Vec::new();
    part.encode(&mut bytes).unwrap();
    WorkersPart::decode(&mut Reader::new(&bytes)).unwrap()
}

#[test]
fn a_building_loads_as_it_was_after_its_last_draw_has_left() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    farm.owes(HANDS, 20);
    let part = &mut farm.place.buildings[0].workers_part;
    part.drawn = BTreeMap::from([(1, 10)]);
    part.month_days = 30;
    let before = farm.place.clone();
    let gone = |place: &PlaceState| {
        let building = &place.buildings[0];
        assert!(building.workers_part.drawn.is_empty() && building.wage_current.is_empty());
        assert!(building.workers_part.valid_for(&building.stock, 3));
        assert_eq!(reloaded(&building.workers_part), building.workers_part);
    };
    // The whole home leaves the place.
    crate::transfer_wage_claims(&mut farm.place, HANDS, None, 10, 10).unwrap();
    gone(&farm.place);
    // It dies out, and that is undone.
    farm.place = before.clone();
    let lapsed = crate::place_deaths::LapsedWork::clear(&mut farm.place, HANDS);
    gone(&farm.place);
    lapsed.restore(&mut farm.place, HANDS);
    assert_eq!(farm.place, before);
}

/// Whole days up to the payday of 1 July, saved and read again each evening. The hands catch fish, and a curer works what is left of it.
#[test]
fn a_month_of_whole_days_keeps_the_part_within_the_store_and_the_wages() {
    let stock = [("oats", 200), ("sea_salt", 50), ("hardwood", 500)];
    let diet = [("oats", 650), ("fish", 350)];
    let mut farm = Farm::new(&diet, &["mixed_farming", "fish_curing"], &stock);
    let all_year = farm.rules.seasons["stone"].clone();
    farm.rules.seasons.insert("white_fish".into(), all_year);
    let making = method(&farm.rules, "mixed_farming");
    let mut kinds = farm.rules.buildings.iter_mut();
    let kind = kinds.find(|kind| kind.id == "farm");
    let making = &mut kind.unwrap().methods[making];
    making.producer = Some("peasant_labour".into());
    making.annual_output = BTreeMap::from([("white_fish".into(), 10_950)]);
    making.made_by.clear();
    making.byproducts.clear();
    making.weight_byproducts.clear();
    let job = crate::Employment {
        workers: 5,
        jobs: BTreeMap::from([("peasant_labour".to_owned(), 5)]),
        ..crate::Employment::default()
    };
    farm.place.buildings[0].employment[HANDS] = job.clone();
    farm.place.pops[HANDS].employment[0] = job;
    support::prepare_test_people(&mut farm.place);
    let offers = &mut farm.place.buildings[0].wage_offers;
    offers.insert("peasant_labour".into(), 100_000);
    support::sync_levels(&farm.rules, &mut farm.place.buildings[0]);
    let (fish, slot) = (farm.good("white_fish"), u32::try_from(HANDS).unwrap());
    let (rules, mut state) = world(farm);
    let mut drew = 0;
    for day in 25..=31 {
        let (month, day) = if day > 30 { (7, day - 30) } else { (6, day) };
        run_noon_economy(&rules, &mut state, at(month, day, 12)).unwrap();
        let part = state.places[0].buildings[0].workers_part.clone();
        if month == 7 {
            // Payday took what they drew off the claim, and the month begins with the first day's make.
            assert!(!part.drawn.contains_key(&slot));
            break;
        }
        assert!(part.foods[&u32::try_from(fish).unwrap()].units > 0);
        for hour in 12..18 {
            run_trade_hour(&rules, &mut state, at(month, day, hour)).unwrap();
        }
        run_supper(&rules, &mut state, at(month, day, 18), &BTreeMap::new()).unwrap();
        let building = &state.places[0].buildings[0];
        assert!(building.workers_part.valid_for(&building.stock, 2));
        let now = building.workers_part.drawn.get(&slot).copied().unwrap_or(0);
        assert!(now >= drew);
        drew = now;
        let crew = Crew::of(&state.places[0], 0, at(month, day, 18)).unwrap();
        assert!(crew.unwrap().balances[HANDS] < 1_000_000);
        crate::trade::validate_trade_state(&rules, &state).unwrap();
        assert_eq!(reloaded(&building.workers_part), building.workers_part);
    }
    assert!(drew > 0);
}

#[test]
fn a_part_that_does_not_fit_its_building_is_refused() {
    let part = |units, counts, carry, pop, worth| WorkersPart {
        foods: BTreeMap::from([(
            1,
            FoodPart {
                units,
                counts,
                carry,
            },
        )]),
        drawn: BTreeMap::from([(pop, worth)]),
        month_days: 30,
    };
    let store = [0, 5];
    assert!(part(5, 4, UNIT - 1, 1, 1).valid_for(&store, 2));
    for bad in [
        part(6, 4, 0, 1, 1),
        part(4, 5, 0, 1, 1),
        part(5, 4, UNIT, 1, 1),
        part(5, 4, 0, 2, 1),
        part(5, 4, 0, 1, 0),
    ] {
        assert!(!bad.valid_for(&store, 2), "{bad:?}");
    }
    assert!(!part(5, 4, 0, 1, 1).valid_for(&store[..1], 2));
    let mut no_month = part(5, 4, 0, 1, 1);
    no_month.month_days = 0;
    assert!(!no_month.valid_for(&store, 2));
    no_month.drawn.clear();
    assert!(no_month.valid_for(&store, 2));
    no_month.month_days = 27;
    assert!(!no_month.valid_for(&store, 2));
}

#[test]
fn a_farm_without_hands_keeps_no_part() {
    let mut farm = Farm::new(OATS, &["mixed_farming"], &[]);
    assert_eq!(farm.makes("oats", 100), 100);
    farm.eat();
    assert_eq!(farm.place.buildings[0].workers_part, WorkersPart::default());
}
