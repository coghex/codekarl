//! Homes whose grain must be milled, and what they count on of it (CK-894, CK-895).
//!
//! The tests of the food plan, of the swap and of the noon market share these with the tests of trade in the crates above (CK-925).

use crate::food_lots::PlaceFood;
use crate::food_plan::home::{kept_at, line};
use crate::food_plan::work::{accept, tell};
use crate::{PlaceState, Rules};
use ck_economy::contracts::{ContractBook, EstateHold, PlaceEstateLocks, Resource};
use ck_economy::fixtures;
use ck_economy::fixtures::food_homes::{HOME, OAT_MEAL, SELLER, key, marked, waits};
use ck_economy::fixtures::{account, capacity, good};
use ck_economy::food_energy::FoodHistory;
use ck_economy::food_plan::{Delivery, GrainPlace, GrainSource, GrainUse, MilledBefore};
use ck_economy::internal::consumption::state_records::food::FoodLots;
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

pub struct Case {
    pub rules: Rules,
    pub place: PlaceState,
    pub oats: usize,
    pub meal: usize,
    pub burn: u64,
}

/// Peasant homes without any food at noon of a day in 768. Nothing spoils. The grain is harvested in September.
pub fn case(pops: usize, month: u8, day: u8) -> Case {
    let mut rules = marked();
    let [oats, meal] = ["oats", OAT_MEAL].map(|id| good(&rules, id));
    let mut place = fixtures::place(&rules, pops);
    fixtures::small(&mut place, 1);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.kind = "peasant".into();
        fixtures::clear_fixture_pop_stock(pop);
        pop.consumption.food_history = FoodHistory::default();
        pop.consumption.food_out_history = FoodHistory::default();
    }
    place.now = ck_sim::GameTime::from_date(fixtures::noon(768, month, day)).unwrap();
    let burn = crate::food_energy::burn_and_staffing::household_burn(&rules, &place, 0)
        .unwrap()
        .total;
    rules.goods[oats].unmilled_kcal = burn / 2;
    rules.goods[meal].kcal = burn;
    for at in [oats, meal] {
        rules.goods[at].spoil_ppm = 0;
    }
    Case {
        rules: rules.clone(),
        place,
        oats,
        meal,
        burn,
    }
}

impl Case {
    /// Ready food for so many days, already opened.
    pub fn feed(&mut self, pop: usize, days: u64) {
        self.place.pops[pop].consumption.pantry_kcal[self.meal] = days * self.burn;
    }

    /// Bags for the meals from this day on, each source giving its part of the grain in fifths of a bushel.
    pub fn bags(&self, by: u32, fifths: &[(GrainPlace, u64)]) -> Delivery {
        let grain = fifths.iter().map(|&(at, fifths)| GrainUse {
            source: GrainSource {
                pop: 0,
                at,
                good: self.oats,
            },
            units: ExactRatio::from_unsigned(fifths.into(), 5),
        });
        Delivery {
            pop: 0,
            good: self.meal,
            bags: fifths.iter().map(|part| part.1).sum(),
            by,
            grain: grain.collect(),
        }
    }

    pub fn accept(&mut self, new: &[Delivery], milled: &[MilledBefore]) -> Option<Vec<Delivery>> {
        let locks = PlaceEstateLocks::default();
        accept(&self.rules, &mut self.place, &locks, new, milled).ok()
    }

    /// The days of food that the hungry line asks for, the days that keep alms away, the ordinary order, and the bushels that are not free,
    /// by the plan and by what a market offers.
    pub fn readers(&self) -> [u128; 5] {
        let Self { rules, place, .. } = self;
        let burn = u128::from(self.burn);
        let alms = crate::food_plan::alms::alms_day_of(rules, place).unwrap();
        let fed = (0..=60).find(|&days| {
            !ck_economy::internal::consumption_tests::in_need(&alms, 0, days * burn, burn).unwrap()
        });
        let locks = PlaceEstateLocks::default();
        let food = PlaceFood::now(rules, place, &place.prices_milli, None).unwrap();
        [
            line(rules, place, 0, (self.burn, 20), None, None).unwrap() / burn,
            fed.unwrap(),
            crate::food_total(rules, place, 0).unwrap().0 / burn,
            kept_at(rules, place, 0, &locks)
                .unwrap()
                .of(self.oats, false)
                .into(),
            food.home(0).unwrap().grain.of(self.oats, false).into(),
        ]
    }

    /// The bushels that are not free.
    pub fn kept(&self) -> u64 {
        let locks = PlaceEstateLocks::default();
        kept_at(&self.rules, &self.place, 0, &locks)
            .unwrap()
            .of(self.oats, false)
    }

    /// The days of the next ten that lack food.
    pub fn hungry(&self) -> Vec<u32> {
        let plan =
            crate::food_plan::home::plan_of(&self.rules, &self.place, 0, None, None).unwrap();
        let gaps = crate::food_plan::home::gaps_in(&plan.unwrap(), 10).unwrap();
        gaps.iter()
            .flat_map(|gap| gap.from..gap.from + gap.days)
            .collect()
    }

    pub fn standing(&self) -> Vec<Delivery> {
        self.place.food_day.deliveries(self.place.now).collect()
    }
}

/// An estate of the first home that holds so many units of a good in a place.
pub fn estate(case: &Case, at: GrainPlace, good: usize, units: u64) -> ContractBook {
    let mut hold = EstateHold {
        pop: case.place.pops[0].id,
        place: case.place.id.clone(),
        ..Default::default()
    };
    let goods = BTreeMap::from([(key(good), units)]);
    match at {
        GrainPlace::Store => hold.personal = goods,
        GrainPlace::Account(house) => hold.accounts = BTreeMap::from([(key(house), goods)]),
        GrainPlace::Share(building) => {
            let goods = BTreeMap::from([(Resource::Good(key(good)), units)]);
            hold.buildings = BTreeMap::from([(key(building), goods)]);
        }
    }
    let mut book = ContractBook::default();
    book.estates.insert(hold.pop, hold);
    book
}

/// The same place once it knows these holds, and the view of it without them.
pub fn both(case: &Case, book: &ContractBook) -> [PlaceState; 2] {
    let locks = PlaceEstateLocks::snapshot(&case.place, book).unwrap();
    let mut told = case.place.clone();
    tell(&case.rules, &mut told, &locks);
    let view = locks.supply_view(&case.place, &case.rules).unwrap();
    [told, view]
}

pub fn lay(case: &mut Case, at: GrainPlace, good: usize, units: u64, age: u128) {
    let ages = if let GrainPlace::Account(house) = at {
        account(&mut case.place, house, 0, good, units);
        let ages = &mut case.place.buildings[house].recipe_state.account_spoilage;
        ages.entry(0).or_default()
    } else {
        case.place.pops[0].stock[good] += units;
        &mut case.place.pops[0].consumption.stock_spoilage
    };
    ages.set(key(good), age);
}

/// Homes with a farm of these shares and so many bushels, six days before the harvest is over. The first home has other food for a year.
pub fn farm_of(shares: [u16; 2], bushels: u64) -> (Case, usize) {
    let mut case = case(2, 9, 25);
    let farm = fixtures::add_building(&case.rules, &mut case.place, "farm", 1);
    for (pop, share) in shares.into_iter().enumerate() {
        fixtures::own(&mut case.place, farm, pop, share.into());
    }
    case.place.buildings[farm].stock[case.oats] = bushels;
    case.feed(0, 400);
    (case, farm)
}

pub fn lots(case: &Case) -> FoodLots {
    crate::food_lots::divide_lots(&case.rules, &case.place, &case.place.prices_milli).unwrap()
}

/// What the second home's own plan keeps in the farm.
pub fn needs(case: &Case, farm: usize) -> u64 {
    let plan =
        crate::food_plan::home::plan_of(&case.rules, &case.place, 1, Some(&lots(case)), None)
            .unwrap();
    let rows = crate::food_plan::home::grain_of(&plan.unwrap()).unwrap();
    let at = |row: &&ck_economy::food_plan::UsableGrain| row.source.at == GrainPlace::Share(farm);
    rows.iter().find(at).map_or(0, |row| row.own_food_only)
}

/// A home with so many oats and nothing else, 21 days before the harvest month is over, so that a bushel a day is its last resort. The second
/// home has eaten for a year, has bags of meal to sell, and a job of it lacks `wanted` oats. A bag is a day's food. By what each side lacks and
/// has to spare, a bushel is worth 100 to the second home and a bag costs 26.
pub fn barter(pops: usize, oats: u64, bags: u64, wanted: u64) -> Case {
    let mut case = case(pops, 9, 10);
    for diet in case.rules.diet_profiles.values_mut() {
        *diet = BTreeMap::from([(OAT_MEAL.to_owned(), 1000)]);
    }
    capacity(&mut case.rules, &mut case.place, HOME, 1_000_000_000);
    // Budgets count by the base prices: 13 bushels and 50 bags are both worth 1,300.
    case.rules.goods[case.oats].base_price = 100;
    case.rules.goods[case.meal].base_price = 26;
    case.rules.goods[case.meal].pop_limit_milli = 1_000_000;
    case.rules.goods[case.meal].stacked_outside = true;
    case.rules = case.rules.clone();
    case.place.prices_milli[case.oats] = 66_667;
    case.place.prices_milli[case.meal] = 52_000;
    case.place.pops[HOME].stock[case.oats] = oats;
    case.place.pops[SELLER].stock[case.meal] = bags;
    // Money for all its orders, in a good that nobody wants.
    case.place.pops[SELLER].stock[good(&case.rules, "wool")] = 500;
    for pop in 1..pops {
        case.feed(pop, 400);
    }
    lacks(&mut case, SELLER, "oats", wanted);
    case
}

/// A job of this home lacks so many units.
pub fn lacks(case: &mut Case, pop: usize, id: &str, units: u64) {
    let at = good(&case.rules, id);
    waits(&case.rules, &mut case.place, at, units);
    case.place.trade.jobs.last_mut().unwrap().pop = u32::try_from(pop).unwrap();
}

/// Leaves a home of one grown man who is away, so that nobody eats there.
pub fn nobody_home(case: &mut Case, pop: usize) {
    let mut cells = ck_economy::population::Population::default();
    cells.men.adults = 1;
    case.place.pops[pop].cells = cells;
    let row = ck_economy::away::AwayRow {
        building: None,
        job: None,
        sex: ck_economy::population::Sex::Man,
        count: 1,
        flagged: 0,
        disease: BTreeMap::new(),
        conditions: BTreeMap::new(),
        plague: [1, 0, 0, 0],
    };
    case.place.trade.staged_away.push(ck_economy::Group {
        pop: u32::try_from(pop).unwrap(),
        count: 1,
        by_building: Vec::new(),
        rows: vec![row],
        paid: Vec::new(),
    });
    let burn = crate::food_energy::burn_and_staffing::household_burn(&case.rules, &case.place, pop);
    assert_eq!(burn.unwrap().total, 0);
}
