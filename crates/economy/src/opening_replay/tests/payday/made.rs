//! The workers' share is of what the building made (CK-689), paid from what it still keeps.

use super::super::super::consumption::draw::DayDraw;
use super::super::recipes::Case;
use super::*;
use crate::{Recipe, RecipeInput};

/// A demesne that one household works and another owns. A labour share of 40%, room for any pay, nothing protected.
struct Demesne {
    rules: Rules,
    place: PlaceState,
    payday: Payday,
    make: MonthMake,
    oats: usize,
}

impl Demesne {
    fn new() -> Self {
        let mut rules = shipped();
        def_mut(&mut rules, "demesne").labour_share_pm = 400;
        for id in ["oats", "barley"] {
            let g = good(&rules, id);
            rules.goods[g].volume_ml = 1;
            rules.goods[g].pop_limit_milli = 1_000_000_000;
        }
        let place = fixture(&rules, "demesne", 0, 2);
        Self {
            payday: Payday::new(&rules, &place),
            make: MonthMake::new(&rules, &place).unwrap(),
            oats: good(&rules, "oats"),
            rules,
            place,
        }
    }

    /// It makes `made` units, keeps `kept` of them and sends the rest on.
    fn make(&mut self, g: usize, made: u64, kept: u64) {
        self.place.buildings[0].stock[g] += kept;
        self.make.kept[0][g] += kept;
        self.make.made[0][g] += made;
        self.make.part.grow(0, g, made).unwrap();
        self.make.part.stored();
        let stock = self.place.buildings[0].stock[g];
        self.make.part.clip(0, g, stock).unwrap();
    }

    /// The owning household takes units out of the building.
    fn take(&mut self, units: u64) {
        let mut ledger = PlaceLedger::new(&self.rules, &self.place).unwrap();
        DayDraw::new(
            &self.rules,
            &mut self.place,
            &mut self.make,
            &mut ledger,
            768,
        )
        .unwrap()
        .withdraw(Holding::Building(0), self.oats, units)
        .unwrap();
    }

    /// What payday brings the workers and the owners of a good.
    fn pay(&mut self, g: usize) -> (u64, u64) {
        let before = [self.place.pops[0].stock[g], self.place.pops[1].stock[g]];
        pay(
            &self.rules,
            &mut self.place,
            &mut self.payday,
            &mut self.make,
        );
        (
            self.place.pops[0].stock[g] - before[0],
            self.place.pops[1].stock[g] - before[1],
        )
    }

    fn owed(&self, g: usize) -> ExactRatio {
        self.payday.carry[0][g].clone()
    }
}

#[test]
fn the_share_is_of_all_that_was_made() {
    for (kept, workers, owners) in [(400, 400, 0), (1000, 400, 600)] {
        let mut case = Demesne::new();
        case.make(case.oats, 1000, kept);
        assert_eq!(case.pay(case.oats), (workers, owners), "kept {kept}");
        assert_eq!(case.owed(case.oats), ExactRatio::ZERO);
    }
}

#[test]
fn the_daily_route_counts_what_goes_on() {
    let mut case = Demesne::new();
    let g = case.oats;
    let mut receipts = Receipts::new(&case.rules, &case.place);
    let room = receipts
        .source_room(&case.rules, &case.place, 0, g)
        .unwrap();
    assert!(room > 0);
    let offered = room * 3;
    let part = &mut case.make.part;
    part.grow(0, g, offered).unwrap();
    receipts
        .route_output(&case.rules, &case.place, part, 0, Origin::Raw, (g, offered))
        .unwrap();
    receipts
        .commit(&case.rules, &mut case.place, &mut case.make)
        .unwrap();
    assert_eq!(
        (case.make.kept[0][g], case.make.made[0][g]),
        (room, offered)
    );
    // 40% of three times the room is more than the building keeps. What is beyond it went home on the day (CK-796).
    assert_eq!(case.place.pops[0].stock[g], offered * 2 / 5 - room);
    assert_eq!(case.pay(g), (room, 0));
    assert_eq!(case.make.part.owed(0, g), [0, 0]);
}

/// CK-681's own route of a workshop's main good counts it as the daily route does.
#[test]
fn a_main_good_counts_as_made_too() {
    let mut case = Demesne::new();
    let g = case.oats;
    let mut receipts = Receipts::new(&case.rules, &case.place);
    let room = receipts
        .source_room(&case.rules, &case.place, 0, g)
        .unwrap();
    let left = receipts
        .route_main_good(&case.rules, &case.place, 0, g, room * 2)
        .unwrap();
    assert_eq!(left, room);
    case.make.part.grow(0, g, room * 2).unwrap();
    receipts
        .commit(&case.rules, &mut case.place, &mut case.make)
        .unwrap();
    assert_eq!(
        (case.make.kept[0][g], case.make.made[0][g]),
        (room, room * 2)
    );
    // 40% of twice the room, out of what was kept.
    let share = room * 4 / 5;
    assert_eq!(case.pay(g), (share, room - share));
}

/// CK-686: the cutters are owed a share of stacked turf as of turf thrown away, and are paid no more of it.
#[test]
fn stacked_turf_is_owed_for_and_adds_nothing_to_what_is_paid() {
    for stacked in [700, 0] {
        let mut case = Demesne::new();
        let peat = good(&case.rules, "peat");
        case.rules.goods[peat].volume_ml = 1;
        case.rules.goods[peat].pop_limit_milli = 1_000_000_000;
        case.make(peat, 1000, 300);
        case.place.buildings[0].stock[peat] += stacked;
        assert_eq!(case.pay(peat), (300, 0), "stacked {stacked}");
        assert_eq!(case.owed(peat), ExactRatio::from(100_u64));
        assert_eq!(case.place.buildings[0].stock[peat], stacked);
    }
}

#[test]
fn what_the_owners_take_first_does_not_lower_the_share() {
    let mut case = Demesne::new();
    case.make(case.oats, 1000, 1000);
    case.take(600);
    assert_eq!(case.pay(case.oats), (400, 0));

    // Older grain, or grain from another building, leaves before the month's make and changes nothing.
    for (old, owners) in [(500, 500), (800, 600)] {
        let mut case = Demesne::new();
        case.place.buildings[0].stock[case.oats] = old;
        case.make(case.oats, 1000, 1000);
        case.take(600);
        assert_eq!(case.pay(case.oats), (400, owners), "older {old}");
    }
}

#[test]
fn the_buildings_own_recipe_lowers_the_share_and_anothers_does_not() {
    for (user, expected) in [(0, (320, 480)), (1, (400, 400))] {
        let mut case = Demesne::new();
        let g = case.oats;
        let def = def_mut(&mut case.rules, "demesne");
        let mi = def
            .methods
            .iter()
            .position(|m| m.id == "butter_making")
            .unwrap();
        def.methods[mi].containers_per_output.clear();
        let method = def.methods[mi].clone();
        add_building(&case.rules, &mut case.place, "demesne", 0);
        case.payday = Payday::new(&case.rules, &case.place);
        case.make = MonthMake::new(&case.rules, &case.place).unwrap();
        case.make(g, 1000, 1000);
        let recipe = Recipe {
            input: RecipeInput::Good("oats".into()),
            input_units: 1,
            input_denominator: 1,
            work_milli: 1000,
            outputs_milli: BTreeMap::from([("butter".into(), 1000)]),
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            season: None,
        };
        let mut day = Case::new(&case.rules, case.place.clone());
        day.make = case.make.clone();
        day.setup_work(user, mi, &recipe, ExactRatio::from(200_u64));
        day.day(&case.rules)
            .execute(user, mi, &method, &recipe)
            .unwrap();
        assert_eq!(day.place.buildings[0].stock[g], 800);
        case.place = day.place;
        case.make = day.make;
        assert_eq!(case.pay(g), expected, "used by building {user}");
    }
}

#[test]
fn spoiling_is_the_loss_of_both_sides() {
    let mut case = Demesne::new();
    let g = case.oats;
    case.rules.goods[g].spoil_ppm = 200_000;
    def_mut(&mut case.rules, "demesne")
        .spoil_pm
        .goods
        .insert("oats".into(), 1000);
    case.make(g, 1000, 1000);
    let mut ledger = PlaceLedger::new(&case.rules, &case.place).unwrap();
    losses::spoil(
        &case.rules,
        &mut case.place,
        &mut case.make,
        &mut ledger,
        &mut Pantries::default(),
        &caps::CapTable::default(),
    )
    .unwrap();
    assert_eq!(case.place.buildings[0].stock[g], 800);
    assert_eq!(case.pay(g), (320, 480));
}

#[test]
fn what_cannot_be_paid_stays_owed_in_the_same_good() {
    // Food is the workers' from the day it is made, and is never owed (CK-796).
    let turf_demesne = || {
        let mut case = Demesne::new();
        let peat = good(&case.rules, "peat");
        case.rules.goods[peat].volume_ml = 1;
        case.rules.goods[peat].pop_limit_milli = 1_000_000_000;
        (case, peat)
    };
    let (mut case, g) = turf_demesne();
    case.make(g, 1000, 300);
    assert_eq!(case.pay(g), (300, 0));
    assert_eq!(case.owed(g), ExactRatio::from(100_u64));
    case.make(g, 50, 50);
    assert_eq!(case.pay(g), (50, 0));
    assert_eq!(case.owed(g), ExactRatio::from(70_u64));
    assert!(case.place.buildings[0].wage_arrears.is_empty());

    // A hundred made and 25 kept: 40 are owed, 25 paid and 15 carried.
    let (mut case, g) = turf_demesne();
    case.make(g, 100, 25);
    assert_eq!(case.pay(g), (25, 0));
    assert_eq!(case.owed(g), ExactRatio::from(15_u64));

    // Nothing kept at all: the whole share is owed, and another good pays its own share only.
    let (mut case, g) = turf_demesne();
    let barley = good(&case.rules, "barley");
    case.make(g, 1000, 0);
    case.make(barley, 1000, 1000);
    assert_eq!(case.pay(barley), (400, 600));
    assert_eq!(case.place.pops[0].stock[g], 0);
    assert_eq!(case.owed(g), ExactRatio::from(400_u64));
    case.make(g, 1000, 1000);
    assert_eq!(case.pay(g), (800, 200));
    assert_eq!(case.owed(g), ExactRatio::ZERO);
}

#[test]
fn a_farm_with_nobody_hired_pays_its_owners_what_it_kept() {
    let mut rules = shipped();
    let g = good(&rules, "oats");
    rules.goods[g].pop_limit_milli = 1_000_000_000;
    def_mut(&mut rules, "farm").labour_share_pm = 400;
    let mut place = fixture(&rules, "farm", 0, 2);
    place.buildings[0].heir = Some(0);
    let mut payday = Payday::new(&rules, &place);
    let mut make = made_and_kept(&rules, &place, &[(0, g, 500)]);
    make.made[0][g] = 1000;
    place.buildings[0].stock[g] = 500;
    pay(&rules, &mut place, &mut payday, &mut make);
    assert_eq!((place.pops[0].stock[g], place.pops[1].stock[g]), (500, 0));
    assert_eq!(payday.carry[0][g], ExactRatio::ZERO);
}

#[test]
fn every_building_starts_the_month_from_nothing() {
    let mut case = Demesne::new();
    let g = case.oats;
    case.place.buildings[0].abandoned = true;
    case.make(g, 1000, 0);
    // `pay` checks that both counts are empty afterwards.
    assert_eq!(case.pay(g), (0, 0));
    case.place.buildings[0].abandoned = false;
    case.make(g, 100, 100);
    assert_eq!(case.pay(g), (40, 60));
}

/// The demesne with a salt pan, where every home has wood of its own, and room to pay any amount of a good.
fn with_pan(id: &str) -> (Demesne, usize) {
    let mut case = Demesne::new();
    let g = good(&case.rules, id);
    case.rules.goods[g].volume_ml = 1;
    case.rules.goods[g].pop_limit_milli = 1_000_000_000;
    let def = def_mut(&mut case.rules, "demesne");
    let salt = def.methods.iter().position(|m| m.id == "salt_boiling");
    case.place.buildings[0].method_levels[salt.unwrap()] = 1;
    case.place.buildings[0].levels += 1;
    case.place.buildings[0].units += 2;
    sync_levels(&case.rules, &mut case.place.buildings[0]);
    let wood = good(&case.rules, "hardwood");
    for pop in &mut case.place.pops {
        pop.stock[wood] = 100_000;
    }
    (case, g)
}

/// What the pan may open of a good on the last morning of August.
fn open_to_pan(case: &Demesne, g: usize) -> u64 {
    let (rules, place) = (&case.rules, &case.place);
    let homes = Households::new(rules, place).unwrap();
    let day = date(769, 8, 31, 0);
    let mut protection =
        super::super::super::recipes::protection(rules, place, day, 0, &homes).unwrap();
    protection.floors = pans::floors(rules, place, &protection, &case.make, 0, &homes).unwrap();
    pans::open_to_pan(rules, place, &protection, &case.make.firewood)[&Holding::Building(0)][g]
}

/// CK-697: a pan takes none of the month's make, and nothing is withheld for it, be it turf or the butcher's tallow.
#[test]
fn a_salt_pan_takes_nothing_from_the_pay() {
    for id in ["peat", "tallow"] {
        let (mut case, g) = with_pan(id);
        case.make(g, 5, 5);
        assert_eq!(open_to_pan(&case, g), 0, "{id}");
        assert_eq!(case.pay(g), (2, 3), "{id}");
    }
}

/// CK-697: a pan leaves the old fuel that stands behind a reserve, so that the reserve does not fall on the month's make.
#[test]
fn old_fuel_behind_a_reserve_is_left_for_the_pay() {
    let (mut case, g) = with_pan("brushwood");
    case.place.buildings[0].stock[g] = 1000;
    let reserved = 1000 - open_to_pan(&case, g);
    assert!(reserved > 0);
    // One old faggot more than the repairs hold, and five of this month.
    case.place.buildings[0].stock[g] = reserved + 1;
    case.make(g, 5, 5);
    assert_eq!(open_to_pan(&case, g), 1);
    case.place.buildings[0].stock[g] -= 1;
    assert_eq!(case.pay(g), (2, 3));
}

/// A home that is thought to make food and whose buildings made none gets it by the days of each month, also in a game that starts
/// in the calendar's first year, where the months after January are those of the year before it (CK-786).
#[test]
fn food_without_a_make_is_spread_in_the_calendars_first_year_too() {
    let demesne = Demesne::new();
    let made = |year| {
        let last = date(year, 1, 8, 0);
        FoodMade::new(&demesne.rules, &demesne.place, last)
            .unwrap()
            .spread(0, 12 * 28_000)
            .unwrap()
    };
    let first = made(1);
    assert_eq!(first.first.iter().chain(&first.other).sum::<u64>(), 336_000);
    // February before it has 28 days, as in the year before 770.
    assert_eq!((first.first[1], first.other[1]), (1_000, 27_000));
    assert_eq!(first, made(770));
}
