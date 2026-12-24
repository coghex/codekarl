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
            make: MonthMake::new(&rules, &place),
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
    }

    /// The owning household takes units out of the building.
    fn take(&mut self, units: u64) {
        let mut ledger = PlaceLedger::new(&self.rules, &self.place).unwrap();
        DayDraw::new(&self.rules, &mut self.place, &mut self.make, &mut ledger)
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
    receipts
        .route(&case.rules, &case.place, 0, g, offered)
        .unwrap();
    receipts
        .commit(&case.rules, &mut case.place, &mut case.make)
        .unwrap();
    assert_eq!(
        (case.make.kept[0][g], case.make.made[0][g]),
        (room, offered)
    );
    // 40% of three times the room is more than the building kept.
    assert_eq!(case.pay(g), (room, 0));
    assert_eq!(
        case.owed(g),
        ExactRatio::from(offered) * ExactRatio::from_signed(2, 5) - ExactRatio::from(room)
    );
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
        case.make = MonthMake::new(&case.rules, &case.place);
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
fn spoiling_is_the_owners_loss() {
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
        &mut case.make.kept,
        &mut ledger,
        &mut Pantries::default(),
        &caps::CapTable::default(),
    )
    .unwrap();
    assert_eq!(case.place.buildings[0].stock[g], 800);
    assert_eq!(case.pay(g), (400, 400));
}

#[test]
fn what_cannot_be_paid_stays_owed_in_the_same_good() {
    let mut case = Demesne::new();
    let g = case.oats;
    case.make(g, 1000, 300);
    assert_eq!(case.pay(g), (300, 0));
    assert_eq!(case.owed(g), ExactRatio::from(100_u64));
    case.make(g, 50, 50);
    assert_eq!(case.pay(g), (50, 0));
    assert_eq!(case.owed(g), ExactRatio::from(70_u64));
    assert!(case.place.buildings[0].wage_arrears.is_empty());

    // Nothing kept at all: the whole share is owed, and another good pays its own share only.
    let mut case = Demesne::new();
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
