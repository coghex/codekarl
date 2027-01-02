//! CK-697: a salt level of the start boils in the replayed year from the wood that its building was given.

use super::super::pantry::Bucket;
use super::calendar_production::{method_mut, only_output};
use super::recipes::stock;
use super::*;
use crate::fixtures::material_makers::staffed;
use crate::{ReceiptCaps, building_records::unclaimed, fixtures::home_fuel::flat_rules};

/// What a farm with one salt level makes of salt in the year before, and what the homes then hold of it.
fn boiled(camps: usize) -> (u64, u64) {
    let rules = shipped();
    let salt = good(&rules, "sea_salt");
    let mut place = empty_fixture(&rules, farm(&rules, &[("salt_boiling", 1)], "pasture"));
    for _ in 0..camps {
        let camp = staffed(&rules, "lumber_camp", Some("forest"));
        place.pops[0].employment.push(camp.employment[0].clone());
        place.buildings.push(camp);
    }
    let land = LandCounts {
        sea: 1,
        land_cells: BTreeMap::from([("forest".into(), 100)]),
        ..land(1000)
    };
    let ledger = replay_place(&rules, &mut place, &land, 530_000, date(769, 10, 9, 0)).unwrap();
    assert_eq!(ledger.gross_recipe[salt], ledger.gross_produced[salt]);
    (ledger.gross_recipe[salt], place.pops[0].stock[salt])
}

#[test]
fn salt_is_made_from_may_to_september_and_the_homes_start_with_it() {
    // Two workers boil 40 lb a day on 153 days. Work in any other month would make more.
    let (made, held) = boiled(6);
    assert_eq!(made, 6120);
    assert!(held > 0);
    // Without wood nothing is made and nothing is granted.
    assert_eq!(boiled(0), (0, 0));
}

/// Clay holds the salt here, so that only the fuel can stop the pan. The camp cuts the homes' whole year of wood in winter.
pub(super) fn turf_rules() -> Rules {
    let mut rules = flat_rules();
    rules.comfort_heat_pm = 0;
    let [peat, clay] = ["peat", "clay"].map(|id| good(&rules, id));
    rules.goods[peat].supplies.insert("fuel".into(), 1000);
    rules.goods[clay].tags.push("container".into());
    only_output(method_mut(&mut rules, "turf_cutting"), "peat", 100);
    let camp = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "lumber_camp")
        .and_then(|building| building.methods.iter_mut().find(|m| m.id == "woodcutting"));
    only_output(camp.unwrap(), "hardwood", 7300);
    rules
}

fn shore() -> LandCounts {
    LandCounts {
        sea: 1,
        land_cells: BTreeMap::from([("forest".into(), 100), ("bog".into(), 100)]),
        ..land(1000)
    }
}

/// A place of two homes of 100, which need two loads a day each. The first works in every building and owns it, and has no fuel.
/// The second owns nothing. The buildings are farms with these levels, and a camp.
pub(super) fn two_homes(rules: &Rules, farms: &[&[(&str, u32)]]) -> PlaceState {
    let mut buildings = farms
        .iter()
        .map(|levels| farm(rules, levels, "bog"))
        .collect::<Vec<_>>();
    buildings.push(staffed(rules, "lumber_camp", Some("forest")));
    let mut place = empty_fixture(rules, buildings.remove(0));
    for building in buildings {
        place.pops[0]
            .employment
            .push(building.employment[0].clone());
        place.buildings.push(building);
    }
    for building in &mut place.buildings {
        let kind = rules.buildings.iter().find(|kind| kind.id == building.kind);
        let methods = &kind.unwrap().methods;
        let sizes = building.method_levels.iter().zip(methods);
        building.units = sizes
            .map(|(levels, method)| levels * method.size_units)
            .sum();
    }
    (place.pops[0].workers, place.pops[0].dependents) = (100, 0);
    let mut other = place.pops[0].clone();
    other.employment.fill(Employment::default());
    place.pops.push(other);
    for building in &mut place.buildings {
        building.employment.push(Employment::default());
    }
    place
}

fn august(rules: &Rules, place: &PlaceState, day: u8) -> HomeDay {
    let start = date(770, 10, 9, 12);
    HomeDay::new(rules, place, &shore(), date(770, 8, day, 0), start).unwrap()
}

/// Two mornings run through production, the recipes and the homes.
struct Mornings {
    /// The turf the homes open on each day.
    turf: [u64; 2],
    /// The tallow they open on both.
    tallow: u64,
    salt: u64,
    make: MonthMake,
}

fn mornings(rules: &Rules, place: &mut PlaceState, days: [u8; 2]) -> Mornings {
    let [peat, tallow, salt] = ["peat", "tallow", "sea_salt"].map(|id| good(rules, id));
    let days = days.map(|day| date(770, 8, day, 0));
    let homes = august(rules, place, days[0].day);
    let mut production = Production::new(rules, place, days[0]).unwrap();
    let mut pantries = Pantries::default();
    let opened = Bucket {
        milli: 20_000_000,
        ..Bucket::default()
    };
    pantries.free.insert((0, tallow), opened);
    let mut households = Households::new(rules, place).unwrap();
    let mut make = MonthMake::new(rules, place).unwrap();
    let mut ledger = PlaceLedger::new(rules, place).unwrap();
    let turf = days.map(|day| {
        let before = ledger.household_opened[peat];
        let mut receipts = Receipts::new(rules, place).covering_homes(homes.on(day));
        for (b, building) in place.buildings.iter().enumerate() {
            let output = production.day(rules, building, &shore(), b, day).unwrap();
            for lot in output
                .into_iter()
                .enumerate()
                .filter(|(_, units)| *units > 0)
            {
                receipts
                    .route_alone(rules, place, b, Origin::Raw, lot)
                    .unwrap();
            }
        }
        let mut protection =
            super::super::recipes::protection(rules, place, day, 0, &households).unwrap();
        protection.floors = pans::floors(rules, place, &protection, &make, 0, &households).unwrap();
        RecipeDay {
            rules,
            production: &mut production,
            pantries: &mut pantries,
            receipts: &mut receipts,
            credit: &mut Credit::default(),
            withdrawal: Withdrawal {
                place: &mut *place,
                monthly_make: &mut make,
                protection: &mut protection,
                ledger: &mut ledger,
            },
            salting: None,
        }
        .run(day, Hour::Noon)
        .unwrap();
        receipts.commit(rules, place, &mut make).unwrap();
        households
            .day(
                rules,
                place,
                &mut make,
                &mut ledger,
                (day, 530_000, 0),
                &mut consumption::no_keeper,
            )
            .unwrap();
        ledger.household_opened[peat] - before
    });
    assert_eq!(ledger.recipe_opened[tallow], 0);
    Mornings {
        turf,
        tallow: ledger.household_opened[tallow],
        salt: ledger.gross_recipe[salt],
        make,
    }
}

/// A place whose farm cuts turf and starts with `turf` loads of it, with `pan` beside a salt level. It holds tallow for the pan's
/// whole year.
fn turf_farm(rules: &Rules, pan: bool, turf: u64) -> PlaceState {
    let mut place = two_homes(
        rules,
        &[&[("turf_cutting", 1), ("salt_boiling", u32::from(pan))]],
    );
    let held = [("peat", turf), ("clay", 10), ("tallow", 20_000)];
    stock(rules, &mut place, 0, &held);
    place
}

/// The turf and tallow that the homes open on two August days, and the salt made on them. The second home has `wood` loads.
fn two_august_days(pan: bool, turf: u64, wood: u64) -> ([u64; 2], u64, u64) {
    let rules = turf_rules();
    let mut place = turf_farm(&rules, pan, turf);
    place.pops[1].stock[good(&rules, "hardwood")] = wood;
    let run = mornings(&rules, &mut place, [1, 2]);
    (run.turf, run.tallow, run.salt)
}

#[test]
fn a_home_burns_its_turf_before_the_pan_does() {
    // The owning home's thirty days are 60 loads. Its neighbour's wood, enough for the whole place, takes nothing off them.
    for (turf, wood, salt) in [(40, 0, 0), (40, 1000, 0), (100, 1000, 80)] {
        let (opened, tallow, made) = two_august_days(true, turf, wood);
        assert_eq!((opened, tallow, 0), two_august_days(false, turf, wood));
        assert_eq!(made, salt, "turf {turf} wood {wood}");
        if wood > 0 {
            assert_eq!(opened, [2, 2]);
        }
    }
}

/// The last two mornings of August and the pay on the first of September. The first home owns the farm, and the second does its work
/// for the pay alone.
#[test]
fn a_labourer_is_paid_the_same_turf_beside_a_pan() {
    let mut rules = turf_rules();
    let farms = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    farms.unwrap().labour_share_pm = 400;
    only_output(method_mut(&mut rules, "turf_cutting"), "peat", 3650);
    let [peat, wood] = ["peat", "hardwood"].map(|id| good(&rules, id));
    rules.goods[peat].volume_ml = 1;
    rules.goods[peat].pop_limit_milli = 1_000_000_000;
    let paid = |pan: bool| {
        let mut place = turf_farm(&rules, pan, 100);
        place.pops[1].stock[wood] = 1000;
        place.buildings[0].employment.swap(0, 1);
        let work = place.buildings[0].employment[1].clone();
        place.pops[0].employment[0] = Employment::default();
        place.pops[1].employment[0] = work;
        place.buildings[0].heir = Some(0);
        let mut run = mornings(&rules, &mut place, [30, 31]);
        assert!(run.make.made[0][peat] > 0);
        let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
        let receipts = Receipts::new(&rules, &place);
        Payday::new(&rules, &place)
            .pay(
                &rules,
                &mut place,
                date(770, 9, 1, 0),
                &mut run.make,
                &mut ledger,
                &receipts,
            )
            .unwrap();
        ((run.turf, place.pops[1].stock[peat]), run.salt)
    };
    let (with, without) = (paid(true), paid(false));
    assert_eq!(with.0, without.0);
    assert!(with.0.1 > 0 && with.1 > 0, "{with:?}");
}

#[test]
fn a_days_turf_goes_past_a_pan_to_the_cold_home() {
    let rules = turf_rules();
    let peat = good(&rules, "peat");
    let taken = |pan: u32| {
        let mut place = two_homes(
            &rules,
            &[
                &[("turf_cutting", 1)],
                &[("salt_boiling", pan), ("turf_cutting", 1)],
            ],
        );
        for farm in [0, 1] {
            place.buildings[farm].stock[peat] = 100_000;
        }
        let mut receipts = Receipts::new(&rules, &place).covering_homes(august(&rules, &place, 1));
        receipts
            .route_alone(&rules, &place, 0, Origin::Raw, (peat, 3))
            .unwrap();
        receipts.pop_other[1][peat]
    };
    assert!(taken(0) > 0);
    assert_eq!(taken(1), taken(0));
}

#[test]
fn a_pan_makes_no_room_for_fuel_and_burns_from_the_stack() {
    let rules = shipped();
    let [wood, salt] = ["hardwood", "sea_salt"].map(|id| good(&rules, id));
    let place = two_homes(&rules, &[&[("shore_gathering", 4), ("salt_boiling", 1)]]);
    let farm = &place.buildings[0];
    let receipts = Receipts::new(&rules, &place);
    // The gatherers' own containers and repairs. In the game the pan would order its own year of fuel too.
    let target = receipts.caps.at(0).target(&rules, farm, wood).unwrap();
    assert_eq!(target, 1);
    assert!(crate::building_target_cap(&rules, farm, wood).unwrap() > 380);

    let mut place = place;
    let ledger = replay_place(&rules, &mut place, &shore(), 530_000, date(769, 10, 9, 0)).unwrap();
    assert!(ledger.gross_recipe[salt] > 0);
    assert!(ledger.recipe_opened[wood] > 0);
    assert!(place.buildings[0].stock[wood] <= target);
}

/// The loads of hardwood that a pan may open in another farm's store, of `held` loads of which `kept` were made this month. The first
/// home owns `part` in a hundred of that farm and lacks `lack` loads for its thirty days. The second owns the rest and lacks nothing.
fn opened_at_the_store(held: u64, kept: u64, part: u64, lack: u64) -> (u64, u64) {
    let rules = turf_rules();
    let wood = good(&rules, "hardwood");
    let mut place = two_homes(&rules, &[&[("salt_boiling", 1)], &[("shore_gathering", 1)]]);
    for (home, share) in [(0, part), (1, 100 - part)] {
        crate::fixtures::own(&mut place, 1, home, share);
    }
    place.buildings[1].stock[wood] = held;
    place.pops[0].stock[wood] = 60 - lack;
    place.pops[1].stock[wood] = 1000;
    let day = date(770, 8, 1, 0);
    let households = Households::new(&rules, &place).unwrap();
    let make = made_and_kept(&rules, &place, &[(1, wood, kept)]);
    let mut protection =
        super::super::recipes::protection(&rules, &place, day, 0, &households).unwrap();
    let reserved = held - protection.free[&Holding::Building(1)][wood];
    protection.floors = pans::floors(&rules, &place, &protection, &make, 0, &households).unwrap();
    let open = pans::open_to_pan(&rules, &place, &protection, &make.firewood);
    (open[&Holding::Building(1)][wood], reserved)
}

#[test]
fn a_pan_leaves_the_floor_of_a_store() {
    // A hundredth of 150 loads covers no home that lacks sixty.
    assert_eq!(opened_at_the_store(150, 0, 1, 60).0, 0);
    let (open, repairs) = opened_at_the_store(6100, 0, 1, 60);
    assert_eq!(open + repairs, 100);
    // The month's make, the repairs and what the home lacks lie one on top of the other.
    let (open, repairs) = opened_at_the_store(30, 5, 100, 3);
    assert_eq!(open, 30 - 5 - repairs - 3);
    assert_eq!(opened_at_the_store(30, 5, 100, 0).0, open + 3);
    assert_eq!(opened_at_the_store(8, 5, 100, 3).0, 0);
}

/// CK-697: for everything that gives heat, tallow too, a farm with a pan is read as the same farm without the pan: neither the pan's
/// fuel nor its units' repairs nor its workers count.
#[test]
fn a_farm_with_a_pan_is_read_as_the_farm_without_it() {
    for pan in ["salt_boiling", "bone_boiling"] {
        read_as_without(pan);
    }
}

fn read_as_without(method: &str) {
    let rules = shipped();
    let peat = good(&rules, "peat");
    let read = |pan: u32| {
        let mut place = two_homes(&rules, &[&[("turf_cutting", 1), (method, pan)]]);
        let held = [
            ("peat", 5000),
            ("hardwood", 60),
            ("brushwood", 900),
            ("tallow", 90),
        ];
        stock(&rules, &mut place, 0, &held);
        let caps = Receipts::new(&rules, &place).caps;
        let (caps, farm) = (caps.at(0), &place.buildings[0]);
        let day = date(770, 8, 1, 0);
        let households = Households::new(&rules, &place).unwrap();
        let protection =
            super::super::recipes::protection(&rules, &place, day, 0, &households).unwrap();
        let prices = rules.goods.iter().map(|good| good.base_price);
        let prices = prices.collect::<Vec<_>>();
        let bare = pans::bare_buildings(&rules, &place).unwrap();
        let hearth = pans::kept_from_hearth(&rules, &place, &prices, &bare).unwrap();
        let heat = (0..rules.goods.len()).filter(|&good| unclaimed(&rules.goods[good]));
        let found = heat
            .map(|good| {
                (
                    caps.target(&rules, farm, good).unwrap(),
                    caps.own_make(&rules, farm, good).unwrap(),
                    crate::building_good_cap_with_caps(&rules, farm, good, &caps).unwrap(),
                    crate::open_stack(&rules, farm, good, 0, &caps).unwrap(),
                    protection.free[&Holding::Building(0)][good],
                    hearth[0][good],
                )
            })
            .collect::<Vec<_>>();
        (found, crate::building_good_cap(&rules, farm, peat).unwrap())
    };
    let (with, without) = (read(1), read(0));
    assert_eq!(with.0, without.0, "{method}");
    // In play the pan's people have room for turf of their own.
    assert_eq!((without.1, with.1 > without.1), (80, true));
}

/// CK-697: a full store has no room for tallow on a pan's account, neither for its own butcher's nor from outside, so the tallow goes on to
/// the poor. Food may still use the room that the pan brings.
#[test]
fn a_full_farm_gives_its_tallow_to_the_poor_beside_a_pan() {
    let rules = shipped();
    let [tallow, oats] = ["tallow", "oats"].map(|id| good(&rules, id));
    let goes = |pan: u32| {
        let levels = [
            ("turf_cutting", 1),
            ("butchering", 1),
            ("salt_boiling", pan),
        ];
        let mut place = empty_fixture(&rules, farm(&rules, &levels, "bog"));
        let held = [("oats", 30), ("barley", 4), ("beef", 20)];
        stock(&rules, &mut place, 0, &held);
        let mut poor = place.pops[0].clone();
        poor.employment.fill(Employment::default());
        (poor.workers, poor.dependents) = (3, 0);
        place.pops.push(poor);
        place.buildings[0].employment.push(Employment::default());
        let mut receipts = Receipts::new(&rules, &place);
        let given = |receipts: &Receipts| receipts.pop_other.iter().map(|row| row[tallow]).sum();
        let lost = receipts.route(&rules, &place, 0, tallow, 12).unwrap();
        let (kept, given): (u64, u64) = (receipts.today_own_make[0][tallow], given(&receipts));
        let caps = Receipts::new(&rules, &place).caps;
        let outside = |good| {
            let mut farm = place.buildings[0].clone();
            let caps = caps.at(0);
            12 - crate::receive_building_with_caps(&rules, &mut farm, good, 12, &caps).unwrap()
        };
        ((kept, given, lost, outside(tallow)), outside(oats))
    };
    assert_eq!(goes(0), ((0, 12, 0, 0), 0));
    let (fuel, food) = goes(1);
    assert_eq!(fuel, (0, 12, 0, 0));
    assert!(food > 0);
}

#[test]
fn another_recipe_keeps_its_containers_beside_a_pan() {
    let rules = shipped();
    let wood = good(&rules, "hardwood");
    let target = |levels: &[(&str, u32)]| {
        let place = two_homes(&rules, &[levels]);
        let caps = Receipts::new(&rules, &place).caps;
        caps.at(0)
            .target(&rules, &place.buildings[0], wood)
            .unwrap()
    };
    let cheese = target(&[("cheese_making", 4)]);
    assert!(cheese > target(&[("shore_gathering", 4)]));
    let both = target(&[("cheese_making", 4), ("salt_boiling", 1)]);
    assert_eq!(both, cheese);
}
