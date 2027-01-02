//! Manure in the year before play (CK-739).
use super::super::consumption::{
    Households,
    draw::DayDraw,
    heat_and_clothing::{burn, fuel_ranking},
};
use super::*;
use crate::manure::MANURE;
use ck_sim::exact_ratio::ExactRatio;

const FUELS: [&str; 3] = ["hardwood", MANURE, "tallow"];

fn herd_farm(rules: &Rules, cattle: u64, staffed: u64) -> PlaceState {
    let mut building = farm(rules, &[("cattle_herding", 2)], "pasture");
    building.herds = rules
        .herd_species
        .iter()
        .map(|species| {
            if species.animal == "cattle" {
                cattle
            } else {
                0
            }
        })
        .collect();
    building.employment[0].workers = staffed;
    building.employment[0].jobs = BTreeMap::from([("peasant_labour".into(), staffed)]);
    empty_fixture(rules, building)
}

fn roomy() -> Rules {
    let mut rules = shipped();
    crate::fixtures::flatten_pasture(&mut rules);
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.herds.get_mut("cattle").unwrap().maximum = 100;
    rules
}

#[test]
fn the_year_before_dries_manure_from_its_first_day_and_hands_the_rest_to_play() {
    let rules = roomy();
    let manure = good(&rules, MANURE);
    // Year zero has 365 days, as 767 has.
    for (start, staffed, bundles) in [
        (date(0, 10, 9, 0), 4, [2, 2]),
        (date(767, 10, 9, 0), 4, [2, 2]),
        (date(767, 10, 9, 0), 2, [1, 1]),
        (date(767, 10, 9, 0), 0, [0, 0]),
    ] {
        let mut place = herd_farm(&rules, 100, staffed);
        let mut production = Production::new(&rules, &place, start).unwrap();
        let mut made = Vec::new();
        for day in 0..16 {
            let day = date(start.year, 10, 9 + day, 0);
            let building = &place.buildings[0];
            let output = production.day(&rules, building, &land(1000), 0, day);
            made.push(output.unwrap()[manure]);
        }
        assert_eq!(made[..14], [0; 14]);
        assert_eq!(made[14..], bundles, "{start:?} with {staffed} herders");
        assert!(production.hand_over(&rules, &mut place).is_empty());
        let drying = &place.buildings[0].recipe_state.drying;
        assert_eq!(drying.is_empty(), staffed == 0);
        assert!(ck_economy::internal::replay_testing::manure::valid(drying));
        // The next day of play finds what the third day gathered.
        let next = place.buildings[0].recipe_state.drying.advance(0).unwrap();
        assert_eq!(next, [0, 1, 3][usize::try_from(staffed / 2).unwrap()]);
        let able = staffed_made_goods(&rules, &place).unwrap();
        assert_eq!(able.contains(&manure), staffed > 0);
    }
}

#[test]
fn a_replayed_year_keeps_its_drying_and_starts_without_any() {
    let rules = roomy();
    let mut place = herd_farm(&rules, 100, 4);
    place.buildings[0].recipe_state.culture = Some("ulaid".into());
    let start = date(768, 10, 9, 12);
    let ledger = replay_place(&rules, &mut place, &land(1000), 530_000, start).unwrap();
    // 366 days of gathering less the fourteen that are still drying.
    let made = ledger.gross_produced[good(&rules, MANURE)];
    assert!((864..=868).contains(&made), "{made}");
    assert!(!place.buildings[0].recipe_state.drying.is_empty());
}

/// Burn one day's heat in the year before, for one person without extra fires.
fn burned(rules: &Rules, mut place: PlaceState) -> ([u64; 3], u128, PlaceState) {
    place.dh_months.fill(0);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    let mut history = Households::new(rules, &place).unwrap();
    let mut make = MonthMake::new(rules, &place).unwrap();
    let mut ledger = PlaceLedger::new(rules, &place).unwrap();
    let mut draw = DayDraw::new(rules, &mut place, &mut make, &mut ledger, 768).unwrap();
    let ranking = fuel_ranking(rules);
    burn(&mut draw, 0, &mut history.pops[0], 0, 365, &ranking).unwrap();
    let opened = FUELS.map(|id| draw.ledger.household_opened[good(rules, id)]);
    (opened, history.pops[0].hearth, place)
}

#[test]
fn the_year_before_burns_wood_then_manure_then_tallow_from_every_source() {
    for (need, opened, hearth) in [(1110, [1, 1, 1], 12), (1050, [1, 1, 0], 50)] {
        let mut rules = shipped();
        rules.comfort_heat_pm = 0;
        for (id, price) in [("tallow", 1), (MANURE, 10), ("hardwood", 1000)] {
            let index = good(&rules, id);
            rules.goods[index].base_price = price;
        }
        for kind in &mut rules.pop_types {
            kind.fuel_need_milli_day = need;
        }
        let mut home = place(&rules, 1);
        for id in FUELS {
            home.pops[0].stock[good(&rules, id)] = 1;
        }
        // The same with the wood in a building of the home.
        let mut apart = home.clone();
        let farm = add_building(&rules, &mut apart, "farm", 1);
        apart.buildings[farm].heir = Some(0);
        let wood = good(&rules, "hardwood");
        apart.buildings[farm].stock[wood] = std::mem::take(&mut apart.pops[0].stock[wood]);
        for place in [home, apart] {
            let (units, left, place) = burned(&rules, place);
            assert_eq!((units, left), (opened, hearth));
            assert_eq!(place.pops[0].stock[good(&rules, "tallow")], 1 - opened[2]);
        }
    }
}

#[test]
fn the_year_before_opens_no_manure_for_an_extra_fire() {
    let mut rules = shipped();
    rules.comfort_heat_pm = 1000;
    for (id, opened, hearth) in [(MANURE, 1, 80), ("hardwood", 1, 980 - 25)] {
        let mut place = place(&rules, 1);
        // More than the 16,700 of a year's need, so that a home could set comfort aside (CK-757).
        place.pops[0].stock[good(&rules, id)] = 500;
        // Extra fires take 9,400 over the year, 25 on a day.
        place.dh_months = vec![20_000; 12];
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        let mut history = Households::new(&rules, &place).unwrap();
        let mut make = MonthMake::new(&rules, &place).unwrap();
        let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
        let mut draw = DayDraw::new(&rules, &mut place, &mut make, &mut ledger, 768).unwrap();
        history.pops[0].hearth = 0;
        let ranking = fuel_ranking(&rules);
        burn(&mut draw, 0, &mut history.pops[0], 0, 365, &ranking).unwrap();
        assert_eq!(draw.ledger.household_opened[good(&rules, id)], opened);
        assert_eq!(history.pops[0].hearth, hearth);
    }
}

#[test]
fn ck886_the_dung_of_each_day_is_that_of_the_animals_left_and_the_old_goes_on_drying() {
    let mut rules = roomy();
    rules.grazing_pm = vec![0; 12];
    let manure = good(&rules, MANURE);
    let mut cattle = rules.herd_species.iter();
    let cattle = cattle.position(|item| item.animal == "cattle").unwrap();
    let mut place = herd_farm(&rules, 100, 4);
    let start = date(769, 10, 1, 0);
    let mut production = Production::new(&rules, &place, start).unwrap();
    // What so many cattle give in a day at this part of the herders' work.
    let gathered = |heads: u64, part: &ExactRatio| {
        let place = herd_farm(&rules, heads, 4);
        let building = &place.buildings[0];
        let def = rules.buildings.iter().find(|kind| kind.id == "farm");
        let pools = crate::building_job_pools(def.unwrap(), building).unwrap();
        let staffed = [&ExactRatio::from(4_u64) * part];
        let yearly =
            crate::manure::yearly_milli(&rules, def.unwrap(), building, &pools, &staffed, 1, 1000);
        crate::manure::day_parts(yearly.unwrap(), 365).unwrap()
    };
    let (whole, half) = (ExactRatio::ONE, ExactRatio::from_unsigned(1, 2));
    let mut expected = crate::manure::Drying::default();
    // An ordinary day, a day of digging on which three of the hundred starve, an ordinary one, and one that takes the rest.
    for (day, points, part, left) in [
        (1, 1_000_000, &whole, 100),
        (2, 200_000, &half, 97),
        (3, 1_000_000, &whole, 97),
        (4, 20_000, &whole, 0),
        (5, 1_000_000, &whole, 0),
    ] {
        let condition = crate::herd_condition::Condition {
            points,
            ..Default::default()
        };
        if production.herds[0].heads()[cattle] > 0 {
            production.herds[0].conditions.set(cattle, condition);
        }
        production.work_left[0] = part.clone();
        let today = date(769, 10, day, 0);
        let building = &place.buildings[0];
        let output = production.day(&rules, building, &land(1000), 0, today);
        assert_eq!(production.herds[0].heads()[cattle], left, "{day}");
        let parts = if left == 0 { 0 } else { gathered(left, part) };
        assert_eq!(output.unwrap()[manure], expected.advance(parts).unwrap());
    }
    assert!(gathered(97, &half) < gathered(97, &whole));
    assert!(gathered(97, &whole) < gathered(100, &whole));
    assert_eq!(production.hand_over(&rules, &mut place).len(), 1);
    assert_eq!(place.buildings[0].recipe_state.drying, expected);
    assert!(!expected.is_empty());
}

/// The homes' night soil in the year before (CK-875): into the home's store, then where its surplus goes, and the rest is lost.
#[test]
fn the_year_before_makes_night_soil_of_what_the_homes_ate() {
    let rules = shipped();
    let soil = good(&rules, "night_soil");
    // One person keeps four loads. The labourer takes what is given away.
    for (theirs, lost) in [(0, 0), (4, 1)] {
        let mut place = place(&rules, 2);
        for (pop, units) in place.pops.iter_mut().zip([3, theirs]) {
            (pop.workers, pop.dependents) = (1, 0);
            pop.stock[soil] = units;
        }
        place.pops[1].kind = "labourer".into();
        let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
        let mut households = Households::new(&rules, &place).unwrap();
        let caps = std::rc::Rc::default();
        for eaten in [[600_000, 0], [2_000_000, 7]] {
            households
                .make_night_soil(&rules, &mut place, &eaten, &caps, &mut ledger)
                .unwrap();
        }
        let parts: Vec<_> = households.pops.iter().map(|home| home.night_soil).collect();
        assert_eq!(parts, [600_000, 7]);
        assert_eq!(place.pops[0].stock[soil], 4);
        assert_eq!(place.pops[1].stock[soil], theirs + 1 - lost);
        assert_eq!(ledger.gross_produced[soil], 2);
        assert_eq!(
            (ledger.gross_raw[soil], ledger.overflow_loss[soil]),
            (2, lost)
        );
    }
}
