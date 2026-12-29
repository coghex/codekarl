//! A worker's share of the food is theirs from the day it is made (CK-796): the year before the start.

use super::super::{consumption::draw::DayDraw, payday::pay_the_rest};
use super::consumption::no_keeper;
use super::payday::{def_mut, fixture, staffed, working_building};
use super::recipes::{Case, synthetic};
use super::*;
use crate::{
    RecipeInput,
    food_energy::{YearFood, last_helping::if_hungry, plate::Foods},
};
use ck_sim::exact_ratio::ExactRatio as Q;

const DAY: (u16, u8, u8) = (769, 6, 10);
const LABOURERS: usize = 0;
const OWNERS: usize = 1;

fn day() -> Date {
    date(DAY.0, DAY.1, DAY.2, 0)
}

/// Every store has room for any amount of these goods.
fn room_for(rules: &mut Rules, ids: &[&str]) {
    for id in ids {
        let g = good(rules, id);
        rules.goods[g].volume_ml = 1;
        rules.goods[g].pop_limit_milli = 1_000_000_000;
    }
}

/// A farm that one home of ten labourers works and one home of ten peasants owns. 40% of its make is the labourers'.
struct Farm {
    rules: Rules,
    place: PlaceState,
    make: MonthMake,
    ledger: PlaceLedger,
    homes: Households,
    payday: Payday,
}

impl Farm {
    /// Every home eats by this diet, and has room for any amount of these foods.
    fn new(diet: &[(&str, u16)]) -> Self {
        let mut rules = shipped();
        def_mut(&mut rules, "farm").labour_share_pm = 400;
        for kind in ["labourer", "peasant"] {
            let diet = diet.iter().map(|&(id, share)| (id.to_owned(), share));
            rules.diet_profiles.insert(kind.into(), diet.collect());
        }
        room_for(&mut rules, &["oats", "cow_milk", "butter"]);
        let mut place = fixture(&rules, "farm", 0, 2);
        for (pop, kind) in place.pops.iter_mut().zip(["labourer", "peasant"]) {
            pop.kind = kind.into();
            (pop.workers, pop.dependents) = (10, 0);
        }
        Self::of(rules, place)
    }

    fn of(rules: Rules, place: PlaceState) -> Self {
        let mut make = MonthMake::new(&rules, &place).unwrap();
        make.part.begin_day(day());
        Self {
            make,
            ledger: PlaceLedger::new(&rules, &place).unwrap(),
            homes: Households::new(&rules, &place).unwrap(),
            payday: Payday::new(&rules, &place),
            rules,
            place,
        }
    }

    /// The farm makes this much of a food today.
    fn makes(&mut self, id: &str, units: u64) {
        let g = good(&self.rules, id);
        let mut receipts = Receipts::new(&self.rules, &self.place);
        self.make.part.grow(0, g, units).unwrap();
        receipts
            .route_output(
                &self.rules,
                &self.place,
                &mut self.make.part,
                0,
                Origin::Raw,
                (g, units),
            )
            .unwrap();
        receipts
            .commit(&self.rules, &mut self.place, &mut self.make)
            .unwrap();
    }

    /// All homes eat. Returns the units of a good that each opened.
    fn meal(&mut self, id: &str) -> [u64; 2] {
        let mut draw = DayDraw::new(
            &self.rules,
            &mut self.place,
            &mut self.make,
            &mut self.ledger,
            768,
        )
        .unwrap();
        self.homes
            .meal(&mut draw, (530_000, DAY.1), &mut no_keeper)
            .unwrap();
        [LABOURERS, OWNERS].map(|pop| draw.consumed[pop][good(&self.rules, id)])
    }

    fn pay(&mut self) {
        let receipts = Receipts::new(&self.rules, &self.place);
        let (make, ledger) = (&mut self.make, &mut self.ledger);
        self.payday
            .pay(&self.rules, &mut self.place, day(), make, ledger, &receipts)
            .unwrap();
    }

    fn part(&self, id: &str) -> u64 {
        self.make.part.held(0, good(&self.rules, id))
    }

    fn store(&self, id: &str) -> u64 {
        self.place.buildings[0].stock[good(&self.rules, id)]
    }

    fn home(&mut self, pop: usize, id: &str) -> &mut u64 {
        &mut self.place.pops[pop].stock[good(&self.rules, id)]
    }
}

#[test]
fn labourers_eat_from_the_farm_on_the_day_and_hungry_owners_leave_their_part() {
    let mut farm = Farm::new(&[("oats", 650), ("dairy", 350)]);
    farm.place.pops[OWNERS].workers = 100;
    farm.makes("cow_milk", 30);
    assert_eq!((farm.store("cow_milk"), farm.part("cow_milk")), (30, 12));
    // The owners could drink eighty gallons, and get the eighteen that are not the labourers'.
    let [theirs, owners] = farm.meal("cow_milk");
    assert_eq!(owners, 18);
    assert!((1..=12).contains(&theirs), "{theirs}");
    assert_eq!(farm.part("cow_milk"), 12 - theirs);
    assert_eq!(farm.store("cow_milk"), 12 - theirs);

    // With only the part left there is nothing for the owners at all.
    farm.place.pops[LABOURERS].workers = 0;
    let left = farm.part("cow_milk");
    assert!(left > 0);
    assert_eq!(farm.meal("cow_milk"), [0, 0]);
    assert_eq!(farm.part("cow_milk"), left);
}

#[test]
fn what_they_eat_by_day_comes_off_their_pay_by_whole_units() {
    let plate = 24_000_u64;
    for at_home in [0, 1000] {
        let mut farm = Farm::new(&[("oats", 1000)]);
        let kcal = farm.rules.goods[good(&farm.rules, "oats")].kcal;
        *farm.home(LABOURERS, "oats") = at_home;
        *farm.home(OWNERS, "oats") = 1000;
        farm.makes("oats", 100);
        let mut opened = 0;
        for day in 1..=30 {
            opened += farm.meal("oats")[LABOURERS];
            assert_eq!(opened, (day * plate).div_ceil(kcal), "day {day}");
        }
        let from_part = if at_home == 0 { opened } else { 0 };
        assert_eq!(farm.part("oats"), 40 - from_part);
        farm.pay();
        let left_at_home = at_home - (opened - from_part);
        assert_eq!(*farm.home(LABOURERS, "oats"), left_at_home + 40 - from_part);
        assert_eq!((farm.part("oats"), farm.store("oats")), (0, 0));
        assert_eq!(
            farm.make.part.owed(0, good(&farm.rules, "oats")),
            [0, 0],
            "nothing is owed for what they ate"
        );
    }
}

#[test]
fn owners_drink_for_comfort_only_past_the_part() {
    let mut farm = Farm::new(&[("oats", 1000)]);
    let ale = good(&farm.rules, "ale");
    room_for(&mut farm.rules, &["ale"]);
    farm.place.pops[LABOURERS].workers = 0;
    farm.place.pops[OWNERS].kind = "noble".into();
    farm.place.pops[OWNERS].workers = 1_000_000;
    farm.makes("ale", 100);
    let mut draw = DayDraw::new(
        &farm.rules,
        &mut farm.place,
        &mut farm.make,
        &mut farm.ledger,
        768,
    )
    .unwrap();
    farm.homes.passes(&mut draw, day(), 0).unwrap();
    assert_eq!(draw.consumed[OWNERS][ale], 60);
    assert_eq!((farm.store("ale"), farm.part("ale")), (40, 40));
}

#[test]
fn the_part_spoils_as_the_store_does() {
    let mut farm = Farm::new(&[("oats", 1000)]);
    let milk = good(&farm.rules, "cow_milk");
    farm.rules.goods[milk].spoil_ppm = 500_000;
    let farms = def_mut(&mut farm.rules, "farm");
    farms.spoil_pm.goods.insert("cow_milk".into(), 1000);
    farm.makes("cow_milk", 30);
    losses::spoil(
        &farm.rules,
        &mut farm.place,
        &mut farm.make,
        &mut farm.ledger,
        &mut Pantries::default(),
        &caps::CapTable::default(),
    )
    .unwrap();
    assert_eq!((farm.store("cow_milk"), farm.part("cow_milk")), (15, 6));
    // What spoiled is not owed again.
    farm.pay();
    assert_eq!(*farm.home(LABOURERS, "cow_milk"), 6);
    assert_eq!(*farm.home(OWNERS, "cow_milk"), 9);
}

#[test]
fn what_the_hungry_eat_early_costs_the_part_nothing() {
    let mut left = Vec::new();
    for early in [0, 2, 4] {
        let mut farm = Farm::new(&[("oats", 1000)]);
        room_for(&mut farm.rules, &["white_fish"]);
        let fish = good(&farm.rules, "white_fish");
        farm.rules.goods[fish].spoil_ppm = 400_000;
        let farms = def_mut(&mut farm.rules, "farm");
        farms.spoil_pm.goods.insert("white_fish".into(), 1000);
        farm.makes("white_fish", 10);
        assert_eq!((farm.store("white_fish"), farm.part("white_fish")), (10, 4));
        let (make, ledger) = (&mut farm.make, &mut farm.ledger);
        let mut draw = DayDraw::new(&farm.rules, &mut farm.place, make, ledger, 768).unwrap();
        draw.open_early(0, fish, early).unwrap();
        let (caps, mut pantries) = (caps::CapTable::default(), Pantries::default());
        losses::spoil(
            &farm.rules,
            &mut farm.place,
            make,
            ledger,
            &mut pantries,
            &caps,
        )
        .unwrap();
        assert_eq!(ledger.physical_loss[fish], 4 - early);
        left.push((farm.store("white_fish"), farm.part("white_fish")));
    }
    assert_eq!(left, [left[0]; 3]);
    assert_eq!(left[0].0, 6);
    assert!((1..4).contains(&left[0].1), "the part loses with the store");
}

#[test]
fn the_part_is_not_the_hungrys_to_eat() {
    let mut farm = Farm::new(&[("oats", 1000)]);
    room_for(&mut farm.rules, &["white_fish"]);
    let fish = good(&farm.rules, "white_fish");
    farm.rules.goods[fish].spoil_ppm = 900_000;
    let farms = def_mut(&mut farm.rules, "farm");
    farms.spoil_pm.goods.insert("white_fish".into(), 1000);
    farm.makes("white_fish", 10);
    let foods = Foods::new(&farm.rules.goods).unwrap();
    let (make, ledger) = (&mut farm.make, &mut farm.ledger);
    let mut draw = DayDraw::new(&farm.rules, &mut farm.place, make, ledger, 768).unwrap();
    // Nine pounds would spoil, and four of the ten are the labourers'.
    let offers = draw.would_spoil(&foods).unwrap();
    let mut hungry = Vec::new();
    let nothing = vec![0; farm.rules.goods.len()];
    if_hungry(&mut hungry, OWNERS, &nothing, 1_000_000, &[]).unwrap();
    let helpings = offers.serve(&farm.rules, hungry).unwrap();
    assert_eq!(helpings.opened, [(0, fish, 6)]);
}

#[test]
fn what_a_full_store_cannot_hold_of_the_part_goes_home_as_pay() {
    let mut farm = Farm::new(&[("oats", 1000)]);
    let oats = good(&farm.rules, "oats");
    // Two fifths of the make are ten or eleven units more than the store holds, and the labourers' home has room for four.
    farm.place.pops[LABOURERS].workers = 1;
    farm.rules.goods[oats].pop_limit_milli = 4000;
    let receipts = Receipts::new(&farm.rules, &farm.place);
    let room = receipts
        .source_room(&farm.rules, &farm.place, 0, oats)
        .unwrap();
    assert!(room > 0);
    farm.makes("oats", (room + 10).div_ceil(2) * 5);
    assert_eq!((farm.store("oats"), farm.part("oats")), (room, room));
    assert_eq!(*farm.home(LABOURERS, "oats"), 4);
    // Payday pays what is left in the store. The rest that nobody had room for are not owed again.
    farm.rules.goods[oats].pop_limit_milli = 1_000_000_000;
    farm.pay();
    assert_eq!(*farm.home(LABOURERS, "oats"), room + 4);
    assert_eq!(farm.make.part.owed(0, oats), [0, 0]);
}

/// A farm with butter-making and its milk, worked by a home of ten labourers for each of `homes`, and owned by the last home.
fn dairy(homes: usize) -> (Rules, PlaceState, usize) {
    let mut rules = shipped();
    room_for(&mut rules, &["cow_milk", "butter", "buttermilk"]);
    def_mut(&mut rules, "farm").labour_share_pm = 400;
    let methods = &mut def_mut(&mut rules, "farm").methods;
    let churning = methods.iter().position(|m| m.id == "butter_making");
    let churning = churning.unwrap();
    // Two and a half gallons give a pound of butter and two gallons of buttermilk.
    let mut recipe = synthetic(RecipeInput::Good("cow_milk".into()), 5);
    recipe.input_denominator = 2;
    recipe.outputs_milli = BTreeMap::from([("butter".into(), 1000), ("buttermilk".into(), 2000)]);
    methods[churning].recipes = vec![recipe];
    methods[churning].containers_per_output.clear();
    let mut place = fixture(&rules, "farm", churning, homes + 1);
    let job = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let job = job.methods[churning].jobs[0].id.clone();
    for home in 0..homes {
        staffed(&mut place, 0, home, &job, 1);
        place.pops[home].kind = "labourer".into();
    }
    (rules, place, churning)
}

fn churn(rules: &Rules, case: &mut Case, method: usize, batches: u64) {
    let farm = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let work = &farm.methods[method];
    case.protection.free = stock_rows(&case.place).unwrap();
    case.setup_work(0, method, &work.recipes[0], Q::from(batches));
    case.day(rules)
        .execute(0, method, work, &work.recipes[0])
        .unwrap();
    case.commit(rules);
}

#[test]
fn butter_is_theirs_whose_milk_was_churned() {
    let (rules, place, churning) = dairy(2);
    let [milk, butter, buttermilk] =
        ["cow_milk", "butter", "buttermilk"].map(|id| good(&rules, id));
    let mut case = Case::new(&rules, place);
    case.place.buildings[0].stock[milk] = 20;
    case.make.part.put(0, milk, &[10, 10, 0]);
    // The first home drinks its milk, and the second leaves its own to the keeper.
    case.make.part.take(0, milk, 0, 10).unwrap();
    case.place.buildings[0].stock[milk] = 10;
    churn(&rules, &mut case, churning, 4);
    let part = &case.make.part;
    assert_eq!([0, 1].map(|home| part.portion(0, milk, home)), [0, 0]);
    assert_eq!([0, 1].map(|home| part.portion(0, butter, home)), [0, 4]);
    assert_eq!([0, 1].map(|home| part.portion(0, buttermilk, home)), [0, 8]);
}

#[test]
fn a_recipe_takes_from_both_sides_as_they_stand() {
    let (rules, place, churning) = dairy(1);
    let [milk, butter] = ["cow_milk", "butter"].map(|id| good(&rules, id));
    let mut case = Case::new(&rules, place);
    case.place.buildings[0].stock[milk] = 100;
    case.make.part.put(0, milk, &[40, 0]);
    churn(&rules, &mut case, churning, 20);
    assert_eq!(case.place.buildings[0].stock[milk], 50);
    assert_eq!(case.make.part.held(0, milk), 20);
    assert_eq!(case.make.part.held(0, butter), 8);
    // The owners have drunk their side, so all that is left to churn is the labourers'.
    case.place.buildings[0].stock[milk] = 20;
    churn(&rules, &mut case, churning, 4);
    assert_eq!(case.make.part.held(0, milk), 10);
    assert_eq!(case.make.part.held(0, butter), 12);
}

#[test]
fn the_rest_of_an_opened_gallon_is_nobodys() {
    let (rules, place, churning) = dairy(1);
    let [milk, butter, buttermilk] =
        ["cow_milk", "butter", "buttermilk"].map(|id| good(&rules, id));
    let mut case = Case::new(&rules, place);
    case.place.buildings[0].stock[milk] = 3;
    case.make.part.put(0, milk, &[3, 0]);
    churn(&rules, &mut case, churning, 1);
    let held = |case: &Case| [milk, butter, buttermilk].map(|g| case.make.part.held(0, g));
    assert_eq!(held(&case), [0, 1, 2]);
    assert_eq!(case.pantries.free[&(0, milk)].milli, 500);

    // A quarter gallon of the rest is left when the dairy opens three gallons of the owners' milk.
    case.pantries.free.get_mut(&(0, milk)).unwrap().milli = 250;
    case.place.buildings[0].stock[milk] = 3;
    churn(&rules, &mut case, churning, 1);
    assert_eq!(held(&case), [0, 1, 2]);
    let thousandth = 1_000_000;
    assert_eq!(case.make.part.owed(0, butter), [40 * thousandth, 0]);
    assert_eq!(case.make.part.owed(0, buttermilk), [80 * thousandth, 0]);
}

#[test]
fn milk_from_elsewhere_makes_no_part_and_another_farm_gives_none() {
    let (rules, mut place, churning) = dairy(1);
    let [milk, butter] = ["cow_milk", "butter"].map(|id| good(&rules, id));
    let raising = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let raising = &raising.methods[0].jobs[0].id;
    let other = working_building(&rules, &mut place, "farm", 0, 1);
    place.buildings[other].heir = Some(1);
    staffed(&mut place, other, 0, raising, 1);
    // A dairy that has never made milk of its own works on what it was sent.
    let mut case = Case::new(&rules, place.clone());
    case.place.buildings[0].stock[milk] = 25;
    churn(&rules, &mut case, churning, 10);
    assert_eq!(case.make.part.held(0, milk), 0);
    assert_eq!(case.make.part.held(0, butter), 4);

    // And another farm's milk stays there, workers' part and all (CK-775).
    let mut case = Case::new(&rules, place.clone());
    case.place.buildings[other].stock[milk] = 25;
    case.make.part.put(other, milk, &[10, 0]);
    churn(&rules, &mut case, churning, 10);
    assert_eq!(case.place.buildings[other].stock[milk], 25);
    assert_eq!(case.ledger.gross_recipe[butter], 0);

    // Of a food that keeps, a recipe takes only what lies past the other farm's workers' part. So it is the owners', and what is made of it
    // with it, whether or not the building has portions of its own.
    let mut rules = rules;
    let barley = good(&rules, "barley");
    room_for(&mut rules, &["barley"]);
    let method = &mut def_mut(&mut rules, "farm").methods[churning];
    method.recipes[0].input = RecipeInput::Good("barley".into());
    for own_barley in [false, true] {
        let mut case = Case::new(&rules, place.clone());
        case.place.buildings[other].stock[barley] = 25;
        case.make.part.put(other, barley, &[10, 0]);
        if own_barley {
            case.make.part.put(0, barley, &[0, 0]);
        }
        churn(&rules, &mut case, churning, 10);
        assert_eq!(case.place.buildings[other].stock[barley], 10);
        assert_eq!(case.make.part.held(other, barley), 10);
        assert_eq!(case.ledger.gross_recipe[butter], 6);
        assert_eq!(case.make.part.held(0, butter), 0, "{own_barley}");
        assert_eq!(case.make.part.owed(0, butter), [0, 0]);
    }
}

#[test]
fn each_food_is_written_on_its_day_and_once() {
    let mut farm = Farm::new(&[("oats", 1000)]);
    let oats = good(&farm.rules, "oats");
    let kcal = farm.rules.goods[oats].kcal;
    farm.makes("oats", 100);
    farm.make.part.take(0, oats, LABOURERS, 1).unwrap();
    farm.place.buildings[0].stock[oats] -= 1;
    farm.make.left(0, oats, 99).unwrap();
    farm.make.part.paid(0, oats, LABOURERS, 2).unwrap();
    farm.make.part.begin_day(date(769, 7, 1, 0));
    farm.pay();
    // The year ends on 8 July, and what the farm has made by then is paid on that day.
    farm.make.part.begin_day(date(769, 7, 8, 0));
    farm.makes("oats", 10);
    let receipts = Receipts::new(&farm.rules, &farm.place);
    pay_the_rest(
        &farm.rules,
        &mut farm.place,
        &mut farm.make,
        &mut farm.ledger,
        &receipts,
    )
    .unwrap();
    assert_eq!((farm.store("oats"), farm.part("oats")), (6, 0));

    let made = FoodMade::new(&farm.rules, &farm.place, date(769, 7, 8, 0)).unwrap();
    farm.make.part.pay.write(&mut farm.place, &made).unwrap();
    let mut year = YearFood::default();
    year.other[5] = 3 * kcal;
    year.first[6] = 39 * kcal;
    (year.other[6], year.so_far) = (4 * kcal, 4 * kcal);
    let expected = crate::food_energy::FoodHistory::of_year(&year, 7).unwrap();
    let [labourers, owners] = [LABOURERS, OWNERS].map(|pop| &farm.place.pops[pop].consumption);
    assert_eq!(labourers.food_history, expected);
    assert_eq!(owners.food_out_history, expected);
}

#[test]
fn small_makes_reach_every_home_by_its_weight() {
    let (rules, place, _) = dairy(2);
    let milk = good(&rules, "cow_milk");
    let mut place = place;
    staffed(&mut place, 0, 1, "peasant_labour", 3);
    let mut make = MonthMake::new(&rules, &place).unwrap();
    let weights = [0, 1].map(|home| make.part.works(0, home));
    assert_eq!(weights, [true, true]);
    // A gallon a day for a hundred days: forty are the workers', and no home gets a whole gallon more than its own.
    for day in 1..=100 {
        make.part.grow(0, milk, 1).unwrap();
        place.buildings[0].stock[milk] += 1;
        make.part.arrive(&place).unwrap();
        assert_eq!(make.part.held(0, milk), day * 2 / 5, "day {day}");
        let owed = make.part.owed(0, milk);
        assert!(owed.iter().all(|&home| home > -1_000_000_000), "{owed:?}");
        assert!(owed.iter().sum::<i128>() < 1_000_000_000, "{owed:?}");
    }
}

#[test]
fn the_hungry_are_offered_what_the_morning_would_take_of_a_stack() {
    let (mut rules, mut place, churning) = dairy(1);
    let milk = good(&rules, "cow_milk");
    rules.goods[milk].spoil_ppm = 100_000;
    rules.goods[milk].stack_spoil_ppm = Some(900_000);
    rules.goods[milk].pop_limit_milli = 1;
    let farms = def_mut(&mut rules, "farm");
    farms.spoil_pm.goods.insert("cow_milk".into(), 1000);
    let own = &mut farms.methods[churning].annual_output;
    own.insert("cow_milk".into(), 1);
    place.buildings[0].stock[milk] = 1000;
    // The game keeps the churn's milk indoors. The year before the start has no such target for fresh food.
    let caps = caps::CapTable::default();
    let building = &place.buildings[0];
    let live = crate::open_stack(&rules, building, milk, 0, &crate::LiveCaps).unwrap();
    let replayed = crate::open_stack(&rules, building, milk, 0, &caps.at(0)).unwrap();
    assert!(live.0 < replayed.0, "{live:?} {replayed:?}");

    let mut make = MonthMake::new(&rules, &place).unwrap();
    let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
    let foods = Foods::new(&rules.goods).unwrap();
    let mut draw = DayDraw::new(&rules, &mut place, &mut make, &mut ledger, 768).unwrap();
    let offers = draw.would_spoil(&foods).unwrap();
    let mut hungry = Vec::new();
    let nothing = vec![0; rules.goods.len()];
    if_hungry(&mut hungry, 1, &nothing, 1_000_000_000, &[]).unwrap();
    let opened = offers.serve(&rules, hungry).unwrap().opened;
    let mut pantries = Pantries::default();
    losses::spoil(
        &rules,
        &mut place,
        &mut make,
        &mut ledger,
        &mut pantries,
        &caps,
    )
    .unwrap();
    assert_eq!(opened, [(0, milk, ledger.physical_loss[milk])]);
}
