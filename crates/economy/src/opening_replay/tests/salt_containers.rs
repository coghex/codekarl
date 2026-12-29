//! CK-823, CK-836: in the year before the start the salt boilers are offered hardwood for their containers and their fires from the day's
//! own cut.

use super::super::salt_containers::Lying;
use super::homes_before_workshops::camp_and_wright;
use super::recipes::Case;
use super::salt::{turf_rules, two_homes};
use super::*;
use crate::{
    ReceiptCaps,
    fuel::{Schedule, surplus::tests::flat_rules},
};
use ck_sim::exact_ratio::ExactRatio;

const START: (u16, u8, u8) = (770, 10, 9);

fn window() -> Vec<Date> {
    calendar::window(date(START.0, START.1, START.2, 12)).unwrap()
}

/// The boilers of the place and what they may be sent on a day, where they hold no spare wood.
fn offers(boilers: &SaltContainers, day: Date) -> Vec<(usize, u64)> {
    boilers.offers(day, |_| Ok(0)).unwrap()
}

/// What the boilers may be sent for their fires on a day, with this much spare wood and firewood in each of their buildings.
fn fires(boilers: &mut SaltContainers, day: Date, spare: u64, firewood: u64) -> Vec<(usize, u64)> {
    boilers
        .fires(day, |_| Ok(Lying { spare, firewood }))
        .unwrap()
}

/// The boilers of a farm with these levels, in the year before a start.
fn boilers_of(rules: &Rules, levels: &[(&str, u32)], hands: u64, start: Date) -> SaltContainers {
    let mut place = empty_fixture(rules, farm(rules, levels, "pasture"));
    let employment = &mut place.buildings[0].employment[0];
    employment.workers = hands;
    for places in employment.jobs.values_mut() {
        *places = hands;
    }
    SaltContainers::new(rules, &place, &calendar::window(start).unwrap()).unwrap()
}

#[test]
fn a_season_of_fires_is_counted_once_and_not_filled_again() {
    let rules = shipped();
    let (start, winter) = (date(770, 10, 9, 12), date(769, 11, 15, 0));
    let pan = |levels, hands| boilers_of(&rules, &[("salt_boiling", levels)], hands, start);
    // Two hands boil 40 lb a day at 0.0635 loads a pound on 153 days, which is 388.62 loads. One hand burns 194.31.
    for (levels, hands, all, last) in [(1, 2, 389, 3), (2, 4, 778, 6), (1, 1, 195, 2)] {
        let mut boilers = pan(levels, hands);
        assert_eq!(fires(&mut boilers, winter, 0, 0), [(0, all)]);
        // One day is left, and then none.
        assert_eq!(fires(&mut boilers, date(770, 9, 29, 0), 0, 0), [(0, last)]);
        assert_eq!(fires(&mut boilers, date(770, 9, 30, 0), 0, 0), [(0, 0)]);
    }
    assert_eq!(offers(&pan(2, 4), winter), [(0, 7)]);
    // Four spare loads are for the containers. The 24 beyond them are so much less to send in the whole year.
    let mut boilers = pan(1, 2);
    assert_eq!(fires(&mut boilers, winter, 28, 0), [(0, 365)]);
    boilers.fired(0, 100).unwrap();
    // The hundred lie there, or are gone with all the rest.
    for (spare, firewood) in [(28, 100), (4, 100), (4, 0), (0, 0)] {
        let open = fires(&mut boilers, winter, spare, firewood);
        assert_eq!(open, [(0, 265)], "{spare} {firewood}");
    }
    // Curing fish is no boiling, though it burns fuel.
    let mut curer = boilers_of(&rules, &[("fish_curing", 1)], 1, start);
    assert_eq!(fires(&mut curer, winter, 0, 0), []);
}

#[test]
fn a_season_that_the_start_divides_has_one_ceiling() {
    let rules = shipped();
    // The year from 1 July to 30 June boils in its first summer and in May and June.
    let mut boilers = boilers_of(&rules, &[("salt_boiling", 1)], 2, date(770, 7, 1, 0));
    assert_eq!(fires(&mut boilers, date(769, 7, 1, 0), 0, 0), [(0, 387)]);
    boilers.fired(0, 300).unwrap();
    // The 61 days that are left need 155 loads, and 20 lie there. No more than 89 may still come.
    assert_eq!(fires(&mut boilers, date(769, 9, 30, 0), 0, 0), [(0, 89)]);
    let winter = date(769, 12, 10, 0);
    assert_eq!(fires(&mut boilers, winter, 0, 20), [(0, 89)]);
    assert_eq!(fires(&mut boilers, winter, 0, 100), [(0, 55)]);
    let done = |day| boilers.done_on(day).collect::<Vec<_>>();
    assert_eq!(done(date(769, 9, 30, 0)), []);
    assert_eq!(done(date(770, 6, 30, 0)), [0]);
}

#[test]
fn boilers_need_whole_loads_for_the_season_that_is_left() {
    let rules = shipped();
    let winter = date(769, 11, 15, 0);
    // Two hands at 20 lb a day on 153 days make 6,120 lb and fill 3.06 loads. Four levels fill 12.24.
    for (levels, whole) in [(1, 4), (4, 13)] {
        let place = empty_fixture(&rules, farm(&rules, &[("salt_boiling", levels)], "pasture"));
        let mut boilers = SaltContainers::new(&rules, &place, &window()).unwrap();
        assert_eq!(offers(&boilers, winter), [(0, whole)]);
        // Nothing is boiled after the last day of September.
        assert_eq!(offers(&boilers, date(770, 9, 30, 0)), [(0, 0)]);
        // What the building holds above its own target serves for later days.
        assert_eq!(boilers.offers(winter, |_| Ok(3)).unwrap(), [(0, whole - 3)]);
        // What was sent once is not sent again, whoever has used it.
        boilers.sent(0, whole).unwrap();
        assert_eq!(offers(&boilers, winter), [(0, 0)]);
    }
    let mut place = empty_fixture(&rules, farm(&rules, &[("salt_boiling", 1)], "pasture"));
    place.buildings[0].employment.fill(Employment::default());
    let idle = SaltContainers::new(&rules, &place, &window()).unwrap();
    assert_eq!(offers(&idle, winter), []);
}

/// The hardwood a building holds for its own tools and walls, and nothing for its pans.
fn ordinary(rules: &Rules, place: &PlaceState, index: usize) -> u64 {
    let receipts = Receipts::new(rules, place);
    let building = &place.buildings[index];
    let target = receipts.caps.at(index);
    target
        .target(rules, building, good(rules, "hardwood"))
        .unwrap()
}

/// A camp of the first home's and a wright, both full, and farms with a salt level. The first home has its year of wood. The second has
/// no heat and owns no farm. The first farm alone digs more turf than the year of both. Each farm holds its ordinary hardwood.
fn shore(rules: &Rules, farms: usize) -> (PlaceState, usize) {
    let (mut place, camp, wright) = camp_and_wright(rules);
    let wood = good(rules, "hardwood");
    place.buildings[wright].stock[wood] = 1_000_000;
    place.pops[0].stock[wood] = 2000;
    for _ in 0..farms {
        let levels = [("salt_boiling", 1), ("turf_cutting", 20)];
        let mut farm = farm(rules, &levels, "bog");
        farm.heir = Some(0);
        farm.employment.push(Employment::default());
        place.pops[0].employment.push(farm.employment[0].clone());
        place.pops[1].employment.push(Employment::default());
        place.buildings.push(farm);
    }
    for index in wright + 1..place.buildings.len() {
        place.buildings[index].stock[wood] = ordinary(rules, &place, index);
    }
    (place, camp)
}

struct Cut<'a> {
    rules: &'a Rules,
    place: &'a PlaceState,
    camp: usize,
    receipts: Receipts,
}

impl Cut<'_> {
    /// What the cold home and each farm receive of a lot, without what comes to the farms for their fires.
    fn lot(&mut self, boilers: &mut SaltContainers, units: u64) -> Vec<u64> {
        let wood = good(self.rules, "hardwood");
        let held = |receipts: &Receipts| {
            let farms = self.place.buildings.iter().enumerate();
            let farms = farms.filter(|(_, building)| building.kind == "farm");
            let farms = farms.map(|(index, _)| {
                let farm = receipts.building_projection(self.rules, self.place, index);
                farm.unwrap().stock[wood] - receipts.coming.of(index, wood)
            });
            std::iter::once(receipts.pop_other[1][wood])
                .chain(farms)
                .collect::<Vec<_>>()
        };
        let before = held(&self.receipts);
        let camp = self.receipts.today_own_make[self.camp][wood];
        self.receipts
            .route_cut(
                self.rules,
                self.place,
                &mut WorkersPart::new(self.rules, self.place).unwrap(),
                self.camp,
                (wood, units),
                boilers,
            )
            .unwrap();
        assert_eq!(self.receipts.today_own_make[self.camp][wood], camp);
        let after = held(&self.receipts);
        after.iter().zip(before).map(|(a, b)| a - b).collect()
    }

    /// What has come to each farm today for its fires.
    fn fires(&self) -> Vec<u64> {
        let farms = self.place.buildings.iter().enumerate();
        let farms = farms.filter(|(_, building)| building.kind == "farm");
        let wood = good(self.rules, "hardwood");
        let loads = farms.map(|(index, _)| self.receipts.coming.of(index, wood));
        loads.collect()
    }
}

fn homes(rules: &Rules, place: &PlaceState, day: Date) -> HomeDay {
    let land = LandCounts {
        sea: 1,
        land_cells: BTreeMap::from([("forest".into(), 100), ("bog".into(), 100)]),
        ..land(1000)
    };
    HomeDay::new(
        rules,
        place,
        &land,
        day,
        date(START.0, START.1, START.2, 12),
    )
    .unwrap()
}

#[test]
fn todays_fires_come_before_the_containers_and_later_needs_after_them() {
    let rules = turf_rules();
    let (place, camp) = shore(&rules, 1);
    let cut = |day, scheduled: bool| {
        let mut homes = homes(&rules, &place, day);
        if !scheduled {
            homes = homes.with_schedule(Schedule::default());
        }
        Cut {
            rules: &rules,
            place: &place,
            camp,
            receipts: Receipts::new(&rules, &place).covering_homes(homes),
        }
    };
    // The last day of the month closes the month in the same round.
    for day in [date(769, 11, 15, 0), date(769, 11, 30, 0)] {
        let mut boilers = SaltContainers::new(&rules, &place, &window()).unwrap();
        // The coming turf covers the forecast, so the schedule gives the cold home nothing. It still gets its load for today.
        let mut scheduled = cut(day, true);
        assert_eq!(scheduled.lot(&mut boilers, 1), [1, 0], "{day:?}");
        assert_eq!(scheduled.lot(&mut boilers, 1), [0, 1], "{day:?}");
        // The fires come after the homes' later rounds too.
        assert_eq!(scheduled.lot(&mut boilers, 10), [7, 3], "{day:?}");
        assert_eq!(scheduled.fires(), [0], "{day:?}");
        // Without a schedule the homes' whole need comes first.
        let mut boilers = SaltContainers::new(&rules, &place, &window()).unwrap();
        let mut unscheduled = cut(day, false);
        assert_eq!(unscheduled.lot(&mut boilers, 1), [1, 0], "{day:?}");
        assert_eq!(unscheduled.lot(&mut boilers, 1), [1, 0], "{day:?}");
        assert_eq!(unscheduled.fires(), [0], "{day:?}");
        let got = unscheduled.lot(&mut boilers, 200);
        assert_eq!(got[1], 4, "{day:?}");
        assert_eq!(unscheduled.fires(), [200 - 4 - got[0]], "{day:?}");
        assert!(unscheduled.fires()[0] > 0);
    }
}

#[test]
fn a_short_lot_is_split_and_a_used_allowance_is_not_filled_again() {
    let rules = turf_rules();
    let wood = good(&rules, "hardwood");
    let (mut place, camp) = shore(&rules, 2);
    place.pops[1].stock[wood] = 200;
    // A second camp cuts on the second day. Both count against the same allowance.
    let second = place.buildings.len();
    place.buildings.push(place.buildings[camp].clone());
    for pop in &mut place.pops {
        pop.employment.push(pop.employment[camp].clone());
    }
    let mut boilers = SaltContainers::new(&rules, &place, &window()).unwrap();
    let mut make = MonthMake::new(&rules, &place).unwrap();
    // What the containers leave goes to the fires of both alike, the odd load to the first.
    for (day, camp, units, farms, burnt) in [
        (15, camp, 3, [2, 1], [0, 0]),
        (16, second, 100, [2, 3], [48, 47]),
        (17, camp, 101, [0, 0], [51, 50]),
    ] {
        let day = date(769, 11, day, 0);
        let mut cut = Cut {
            rules: &rules,
            place: &place,
            camp,
            receipts: Receipts::new(&rules, &place).covering_homes(homes(&rules, &place, day)),
        };
        assert_eq!(cut.lot(&mut boilers, units)[1..], farms, "{day:?}");
        assert_eq!(cut.fires(), burnt, "{day:?}");
        let receipts = cut.receipts;
        receipts.commit(&rules, &mut place, &mut make).unwrap();
        // Before the last day another workshop has used up the wood.
        if day.day == 16 {
            let farm = second - 2;
            let own = ordinary(&rules, &place, farm);
            let lying = make.firewood.of(farm, wood);
            assert_eq!(place.buildings[farm].stock[wood], own + 4 + lying);
            place.buildings[farm].stock[wood] = own + lying;
        }
    }
    assert_eq!(make.firewood.of(camp + 2, wood), 48 + 51);
    // It is nobody's make, so no payday hands it out.
    assert_eq!(make.kept[camp + 3][wood], 0);
    assert_eq!(make.made[camp + 3][wood], 0);
    // Wood that a farm holds above its own target counts, and a full store takes none.
    for held in [4, 1_000_000] {
        let own = ordinary(&rules, &place, camp + 2);
        place.buildings[camp + 2].stock[wood] = own + held;
        let mut boilers = SaltContainers::new(&rules, &place, &window()).unwrap();
        let mut cut = Cut {
            rules: &rules,
            place: &place,
            camp,
            receipts: Receipts::new(&rules, &place).covering_homes(homes(
                &rules,
                &place,
                date(769, 11, 18, 0),
            )),
        };
        assert_eq!(cut.lot(&mut boilers, 100)[1..], [0, 0], "{held}");
        // Nor does a full store take any for its fires, and the other farm gets it all.
        let fires = if held == 4 { [50, 50] } else { [0, 100] };
        assert_eq!(cut.fires(), fires, "{held}");
    }
}

/// A camp of two homes of 75 and 25, a farm with a pan that belongs to a third home, and a fourth home. No home has room for a load.
/// All have their fuel to the next felling, in turf what they have no room for in wood, but the one that is `short`. Of the camp's owners
/// the small one then lacks two loads, and the other 3.2. Returns what of ten loads goes to the fires and what is stacked at the camp.
fn ten_loads(short: usize, scheduled: bool) -> (u64, u64) {
    let mut rules = flat_rules();
    let [wood, peat] = ["hardwood", "peat"].map(|id| good(&rules, id));
    // From 14 November to the end of October are 352 days, at a load for fifty people a day: 7.04 loads each.
    rules.goods[wood].pop_limit_milli = 6960;
    let rules = rules;
    let (mut place, camp, wright) = camp_and_wright(&rules);
    place.buildings[wright].stock[wood] = 1_000_000;
    let mut farm = farm(&rules, &[("salt_boiling", 1), ("turf_cutting", 20)], "bog");
    farm.heir = Some(2);
    place.buildings.push(farm);
    let hands = place.buildings[wright + 1].employment[0].clone();
    place.pops[1].kind = "peasant".into();
    for _ in 2..4 {
        let mut home = place.pops[1].clone();
        home.kind = "labourer".into();
        place.pops.push(home);
    }
    for (index, building) in place.buildings.iter_mut().enumerate() {
        building.employment.resize(4, Employment::default());
        if index == wright + 1 {
            building.employment[0] = Employment::default();
            building.employment[2] = hands.clone();
        }
    }
    for (index, (pop, people)) in place.pops.iter_mut().zip([75, 25, 25, 25]).enumerate() {
        pop.workers = people;
        pop.employment = vec![Employment::default(); wright + 2];
        if index == 2 {
            pop.employment[wright + 1] = hands.clone();
        }
        pop.stock[wood] = people * 6960 / 1000;
        pop.stock[peat] = if index != short {
            100
        } else if index == 0 {
            4
        } else {
            0
        };
    }
    place.buildings[wright + 1].stock[wood] = ordinary(&rules, &place, wright + 1);
    let shares = crate::owner_shares_readonly(&place, camp).unwrap().0;
    assert_eq!(shares[0], 3 * shares[1]);
    assert_eq!(shares[2..], [0, 0]);

    let mut homes = homes(&rules, &place, date(769, 11, 14, 0));
    if !scheduled {
        homes = homes.with_schedule(Schedule::default());
    }
    let mut boilers = SaltContainers::new(&rules, &place, &window()).unwrap();
    boilers.sent(wright + 1, 4).unwrap();
    let mut receipts = Receipts::new(&rules, &place).covering_homes(homes);
    let mut part = WorkersPart::new(&rules, &place).unwrap();
    let lost = receipts
        .route_cut(&rules, &place, &mut part, camp, (wood, 10), &mut boilers)
        .unwrap();
    assert_eq!(lost, 0);
    let received = receipts.received().unwrap();
    let fires = receipts.coming.of(wright + 1, wood);
    assert_eq!(received[wright + 1][wood], fires);
    assert!(receipts.pop_other.iter().all(|home| home[wood] == 0));
    (fires, received[camp][wood])
}

#[test]
fn a_short_owner_of_the_camp_finds_its_share_on_the_stack() {
    for scheduled in [true, false] {
        // Of eight stacked loads a home that owns a quarter can draw the two it lacks. The other owns three quarters and needs five there.
        assert_eq!(ten_loads(1, scheduled), (2, 8));
        assert_eq!(ten_loads(0, scheduled), (5, 5));
        // The farm's own home and the fourth have no right to the stack.
        assert_eq!(ten_loads(2, scheduled), (10, 0));
        assert_eq!(ten_loads(3, scheduled), (10, 0));
    }
}

#[test]
fn a_wright_and_a_cold_owner_draw_what_a_boiler_was_sent() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    let hewing = |def: &&crate::BuildingType| def.id == "wright";
    let method = &rules.buildings.iter().find(hewing).unwrap().methods[0];
    let mut wright = building_state(&rules, "wright", 1, 1);
    wright.method_levels[0] = 1;
    sync_levels(&rules, &mut wright);
    let mut place = empty_fixture(&rules, wright);
    let farm = farm(&rules, &[("salt_boiling", 1)], "pasture");
    place.pops[0].employment.push(farm.employment[0].clone());
    place.buildings.push(farm);
    place.buildings[1].stock[wood] = 4;
    let mut boilers = SaltContainers::new(&rules, &place, &window()).unwrap();
    boilers.sent(1, 4).unwrap();
    let mut case = Case::new(&rules, place);
    case.setup_work(0, 0, &method.recipes[0], ExactRatio::from(10));
    let done = case.day(&rules).execute(0, 0, method, &method.recipes[0]);
    assert!(done.unwrap().batches > ExactRatio::ZERO);
    assert_eq!(case.place.buildings[1].stock[wood], 0);
    // The wood is gone, and no other is sent for it.
    assert_eq!(offers(&boilers, date(770, 3, 1, 0)), [(1, 0)]);

    // Two loads a day keep this home, which owns the farm.
    let mut place = two_homes(&rules, &[&[("salt_boiling", 1)]]);
    let held = ordinary(&rules, &place, 0) + 4;
    place.buildings[0].stock[wood] = held;
    let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
    let mut make = MonthMake::new(&rules, &place).unwrap();
    let day = date(770, 3, 1, 0);
    Households::new(&rules, &place)
        .unwrap()
        .day(
            &rules,
            &mut place,
            &mut make,
            &mut ledger,
            (day, 530_000, 0),
            &mut consumption::no_keeper,
        )
        .unwrap();
    assert_eq!(ledger.household_opened[wood], 2);
    assert_eq!(place.buildings[0].stock[wood], held - 2);
}

#[test]
fn thirteen_loads_lie_through_every_payday_to_may() {
    let rules = shipped();
    let wood = good(&rules, "hardwood");
    let key = u32::try_from(wood).unwrap();
    // Fresh wood loses 28 ppm a day for 181 days, which is no whole load. Older wood has lost most of one before.
    for (age, left) in [(0, 13), (950_000, 12)] {
        let mut place = empty_fixture(&rules, farm(&rules, &[("salt_boiling", 4)], "pasture"));
        place.buildings[0].stock[wood] = 13;
        place.buildings[0].recipe_state.stock_spoilage.set(key, age);
        let mut make = MonthMake::new(&rules, &place).unwrap();
        let mut payday = Payday::new(&rules, &place);
        let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
        let mut pantries = Pantries::default();
        let caps = caps::CapTable::default();
        let winter = date(769, 11, 1, 0)..date(770, 5, 1, 0);
        for day in window().into_iter().filter(|day| winter.contains(day)) {
            losses::spoil(
                &rules,
                &mut place,
                &mut make,
                &mut ledger,
                &mut pantries,
                &caps,
            )
            .unwrap();
            if day.day == 1 {
                let receipts = Receipts::new(&rules, &place);
                payday
                    .pay(&rules, &mut place, day, &mut make, &mut ledger, &receipts)
                    .unwrap();
            }
        }
        assert_eq!(place.buildings[0].stock[wood], left);
        assert_eq!(ledger.physical_loss[wood], 13 - left);
        if age == 0 {
            assert_eq!(
                place.buildings[0].recipe_state.stock_spoilage.get(key),
                65_884
            );
        }
    }
}
