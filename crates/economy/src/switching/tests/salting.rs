//! What the salters of a place are forecast to make: no more than the place wants, and at the speed of their tools (CK-835).

use super::chain_support::{FarmOf, place_of};
use super::chains::coast;
use super::fresh_food::people;
use super::*;
use crate::contracts::ContractBook;
use crate::salting::GOOD;
use crate::tests::good_at;

/// What one level can salt in a year, in pounds, with iron tools and enough of all it needs.
const LEVEL: u64 = 365 * 50;

/// Fresh pork, salt and barrels for more than a level can salt in a year.
const PLENTY: [(&str, u64); 4] = [
    ("pork", 40_000),
    ("sea_salt", 10_000),
    ("hardwood", 1000),
    ("iron_tools", 100),
];

/// The levels of a farm, and what its store holds.
type Farm = (Vec<(&'static str, u32)>, Vec<(&'static str, u64)>);

fn salters(levels: u32, stock: &[(&'static str, u64)]) -> Farm {
    (vec![("meat_salting", levels)], stock.to_vec())
}

/// The shipped rules, but everyone eats oats, and salted meat for a tenth of their food.
fn rules() -> Rules {
    let mut rules = crate::fixtures::shipped();
    for diet in rules.diet_profiles.values_mut() {
        *diet = BTreeMap::from([("oats".into(), 900), (GOOD.into(), 100)]);
    }
    let salted = good_at(&rules, GOOD);
    rules.goods[salted].pop_limit_milli = 1_000_000_000;
    rules
}

/// Farms with these levels and stores, and so many people beside them.
fn place(rules: &Rules, farms: &[Farm], eat: u64) -> PlaceState {
    let farms = farms.iter().map(|(levels, stock)| FarmOf {
        levels,
        units: levels.iter().map(|(_, count)| count).sum::<u32>() + 1,
        stock,
    });
    let mut place = place_of(rules, &farms.collect::<Vec<_>>());
    place.pops[0].workers = eat;
    place
}

fn prices(rules: &Rules) -> Vec<u64> {
    rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect()
}

fn base(rules: &Rules, place: &PlaceState) -> WantedBase {
    let quality = crate::FarmlandQuality::uniform(1000);
    let prices = prices(rules);
    wanted_base(
        rules,
        place,
        &BTreeMap::new(),
        1,
        &quality,
        769,
        &prices,
        None,
    )
    .unwrap()
}

/// The year of the first farm as it stands, if it may salt so many pounds.
fn year(rules: &Rules, place: &PlaceState, room: Option<u64>) -> JointProjection {
    let room = room.map(ExactRatio::from);
    let reserved = vec![0; rules.goods.len()];
    let context = LookUpkeep {
        place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: room.as_ref(),
    };
    let building = &place.buildings[0];
    let def = definition(rules, building).unwrap();
    current_joint_projection(rules, building, def, 769, 1, &prices(rules), &context).unwrap()
}

/// Whether an amount is so many units, but for what each month of the year leaves of a thousandth.
fn near(amount: &Fraction, units: &ExactRatio) -> bool {
    let amount = amount.to_exact_ratio();
    amount <= *units && amount > units - ExactRatio::from_unsigned(12, 1000)
}

fn salted_by(base: &WantedBase, index: usize, good: usize) -> Fraction {
    base.joint_by_building[index]
        .as_ref()
        .map_or_else(|| Fraction::integer(0), |joint| joint.output[good].clone())
}

#[test]
fn the_salters_of_a_place_share_its_room_in_building_order() {
    let rules = rules();
    let good = good_at(&rules, GOOD);
    let farms = [
        salters(1, &PLENTY),
        salters(1, &PLENTY),
        (vec![("beekeeping", 1)], Vec::new()),
    ];
    let mut place = place(&rules, &farms, 2000);
    let orders = u64::try_from(base(&rules, &place).salted_orders).unwrap();
    assert!(orders > 2 * LEVEL + 1000, "{orders}");
    // The people hold so much that there is room for these pounds.
    for (room, made) in [
        (2 * LEVEL + 1000, [LEVEL, LEVEL]),
        (LEVEL + 100, [LEVEL, 100]),
        (LEVEL, [LEVEL, 0]),
        (400, [400, 0]),
        (0, [0, 0]),
    ] {
        place.pops[0].stock[good] = orders - room;
        let base = base(&rules, &place);
        assert_eq!(
            base.salted_orders,
            orders.into(),
            "the orders are the people's year"
        );
        for (index, made) in made.into_iter().enumerate() {
            let output = salted_by(&base, index, good);
            assert!(
                near(&output, &ExactRatio::from(made)),
                "{room} {index} {output:?}"
            );
        }
        let left = room - made[0] - made[1];
        // Each is judged with what all the others leave.
        for (index, own) in [made[0], made[1], 0].into_iter().enumerate() {
            assert_eq!(base.salting_room(index), Some(ExactRatio::from(left + own)));
        }
        // The place's output is that of its buildings, and the salt they want is for what they may make.
        let total = salted_by(&base, 0, good).add(&salted_by(&base, 1, good));
        assert_eq!(base.produced[good], total);
        for (index, most) in [room, room - made[0]].into_iter().enumerate() {
            let salt = base.work_by_building[index].classes.get("salt").cloned();
            let wanted = Fraction::ratio(most.min(LEVEL).into(), 5);
            assert_eq!(salt.unwrap_or_default(), wanted, "{room} {index}");
        }
    }
}

#[test]
fn a_forecast_year_salts_what_it_may_and_opens_no_more_for_it() {
    let rules = rules();
    let place = place(&rules, &[salters(1, &PLENTY)], 0);
    let used = |year: &JointProjection, id: &str| year.used[good_at(&rules, id)];
    let good = good_at(&rules, GOOD);
    let free = year(&rules, &place, None);
    assert!(near(&free.output[good], &ExactRatio::from(LEVEL)));
    // Two thousand pounds are more than a month's work, so the room goes from month to month.
    for (room, most) in [(Some(2000), 2000), (Some(0), 0), (Some(LEVEL), LEVEL)] {
        let limited = year(&rules, &place, room);
        assert_eq!(*limited.salting.made(), ExactRatio::from(most));
        assert!(near(&limited.output[good], &ExactRatio::from(most)));
        // A fifth of a pound of salt, and 1,500 parts of meat at 1,350 to the pound of pork.
        assert_eq!(used(&limited, "sea_salt"), most.div_ceil(5));
        assert_eq!(used(&limited, "pork"), (most * 10).div_ceil(9));
        // Salted meat is never what a carcass gives: it is worth no more than its orders.
        assert!(!limited.cut[good].positive());
        // The hands and their tools are paid for all the same.
        assert!(room == Some(LEVEL) || limited.debit.cmp(&free.debit).is_lt());
    }
    let none = year(&rules, &place, Some(0));
    assert!(none.debit.positive());
    let level = year(&rules, &place, Some(LEVEL));
    assert_eq!((level.output, level.debit), (free.output, free.debit));
}

#[test]
fn a_salter_short_of_tools_makes_less_in_a_year_beside_a_butcher_or_alone() {
    let rules = rules();
    let (salted, pork) = (good_at(&rules, GOOD), good_at(&rules, "pork"));
    let stock = &PLENTY[..3];
    for butchers in [0, 1] {
        let levels = vec![("meat_salting", 1), ("butchering", butchers)];
        let made = [(100, false), (0, true), (0, false)].map(|(iron, ground)| {
            let mut place = place(&rules, &[(levels.clone(), stock.to_vec())], 0);
            let farm = &mut place.buildings[0];
            farm.stock[good_at(&rules, "iron_tools")] = iron;
            if ground {
                farm.local_tools = crate::fixtures::BOTH;
            }
            let free = year(&rules, &place, None);
            assert!(!free.cut[salted].positive() && !free.cut[pork].positive());
            // Room for a third of a year's work is enough for bare hands too, and all make it.
            let limited = year(&rules, &place, Some(LEVEL / 3));
            assert_eq!(*limited.salting.made(), ExactRatio::from(LEVEL / 3));
            assert_eq!(limited.used[pork], (LEVEL / 3 * 10).div_ceil(9));
            let salt = free.used[good_at(&rules, "sea_salt")];
            let made = free.salting.made();
            assert_eq!(
                ExactRatio::from(salt),
                (made / ExactRatio::from(5_u64)).ceil()
            );
            free.salting.made().clone()
        });
        let level = ExactRatio::from(LEVEL);
        let part = |parts: u64| &level * ExactRatio::from_unsigned(parts.into(), 4);
        assert_eq!(made, [part(4), part(3), part(2)], "{butchers}");
    }
}

/// What each of the first two buildings is forecast to salt, and the pounds that it wants salt for.
fn made_and_wanted(rules: &Rules, place: &PlaceState) -> [(Fraction, ExactRatio); 2] {
    let (base, good) = (base(rules, place), good_at(rules, GOOD));
    [0, 1].map(|index| {
        let salt = base.work_by_building[index].classes.get("salt").cloned();
        let pounds = salt.unwrap_or_default().to_exact_ratio() * ExactRatio::from(5_u64);
        (salted_by(&base, index, good), pounds)
    })
}

/// A demesne that farms and salts, before a farm that salts. Its steward's post is empty unless it has a `steward`.
fn demesne_and_farm(rules: &Rules, iron: u64, steward: bool) -> PlaceState {
    let mut place = place(rules, &[salters(1, &PLENTY)], 2000);
    let index = crate::swap_tests::add_building(rules, &mut place, "demesne", 1);
    let building = &mut place.buildings[index];
    let mut kinds = rules.buildings.iter();
    let def = kinds.find(|kind| kind.id == "demesne").unwrap();
    building.method_levels = def
        .methods
        .iter()
        .map(|method| u32::from(["demesne_farming", "meat_salting"].contains(&&*method.id)))
        .collect();
    building.units = 10;
    building.condition.value = 90_000;
    building.stock.fill(0);
    for (id, units) in PLENTY {
        building.stock[good_at(rules, id)] = units;
    }
    building.stock[good_at(rules, "iron_tools")] = iron;
    crate::tests::sync_levels(rules, building);
    building.levels = 2;
    for heads in [
        &mut building.herds,
        &mut building.herd_birth_carries,
        &mut building.herd_death_carries,
        &mut building.herd_product_carries,
    ] {
        *heads = vec![0; rules.herd_species.len()];
    }
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(rules, def, &building.level_records).unwrap();
    test_offers(def, building);
    let mut crew = crate::Employment::default();
    for (id, count) in [("field_hands", 4), ("butcher", 1), ("steward", 1)] {
        if id != "steward" || steward {
            crew.jobs.insert(id.into(), count);
            crew.workers += count;
        }
    }
    building.employment[0] = crew.clone();
    place.pops[0].employment[index] = crew;
    place.buildings.swap(0, index);
    place.pops[0].employment.swap(0, index);
    place
}

#[test]
fn a_demesne_without_a_steward_wants_salt_for_half_the_work() {
    let rules = rules();
    let good = good_at(&rules, GOOD);
    for (iron, steward, quarters) in [(100, true, 4), (100, false, 2), (0, true, 2), (0, false, 1)]
    {
        let mut place = demesne_and_farm(&rules, iron, steward);
        let orders = u64::try_from(base(&rules, &place).salted_orders).unwrap();
        place.pops[0].stock[good] = orders - LEVEL;
        let parts = [quarters, 4 - quarters]
            .map(|parts| ExactRatio::from_unsigned(u128::from(LEVEL) * parts, 4));
        let look = made_and_wanted(&rules, &place);
        for ((made, wanted), most) in look.iter().zip(&parts) {
            assert!(near(made, most), "{iron} {steward} {made:?}");
            assert_eq!(wanted, most, "{iron} {steward}");
        }
    }
}

#[test]
fn slow_salters_want_salt_only_for_what_they_can_make() {
    let rules = rules();
    let (good, iron) = (good_at(&rules, GOOD), good_at(&rules, "iron_tools"));
    let farms = [salters(1, &PLENTY), salters(1, &PLENTY)];
    let mut place = place(&rules, &farms, 2000);
    let orders = u64::try_from(base(&rules, &place).salted_orders).unwrap();
    let look = |place: &PlaceState| made_and_wanted(&rules, place);
    // There is room for one level's year with iron. Bare hands get through half of that, a stone and a stick through three quarters.
    place.pops[0].stock[good] = orders - LEVEL;
    for (tools, ground, first) in [(100, false, 4), (0, true, 3), (0, false, 2)] {
        place.buildings[0].stock[iron] = tools;
        if ground {
            place.buildings[0].local_tools = crate::fixtures::BOTH;
        } else {
            place.buildings[0].local_tools = crate::LocalTools::default();
        }
        // The second has iron and salts all that the first leaves.
        let parts =
            [first, 4 - first].map(|parts| ExactRatio::from_unsigned(u128::from(LEVEL) * parts, 4));
        for ((made, wanted), most) in look(&place).iter().zip(&parts) {
            assert!(near(made, most), "{tools} {ground}");
            assert_eq!(wanted, most, "{tools} {ground}");
        }
        // Without any salt it wants no more than that either: its tools are as slow.
        let salt = good_at(&rules, "sea_salt");
        let held = std::mem::take(&mut place.buildings[0].stock[salt]);
        let [(made, wanted), _] = look(&place);
        assert!(!made.positive());
        assert_eq!(wanted, parts[0], "{tools} {ground}");
        place.buildings[0].stock[salt] = held;
    }
    // Levels that stand idle want what a whole crew with iron would use.
    for record in &mut place.buildings[0].level_records {
        record.paused = true;
    }
    let [(made, wanted), _] = look(&place);
    assert!(!made.positive());
    assert_eq!(wanted, ExactRatio::from(LEVEL));
}

#[test]
fn a_wage_offer_counts_slow_salting_but_no_orders() {
    let rules = rules();
    let value = |butchers: u32, iron: u64, orders: u128, held: u64| {
        let levels = vec![("meat_salting", 1), ("butchering", butchers)];
        let mut place = place(&rules, &[(levels, PLENTY.to_vec())], 0);
        if butchers > 0 {
            // Work for a butcher for the whole year.
            let carcass = crate::WorkInHand {
                species: "cattle".into(),
                work_milli: 1_000_000,
                outputs_milli: BTreeMap::from([("hides".into(), 100_000)]),
                ..Default::default()
            };
            let cutting = &mut place.buildings[0].recipe_state.work_in_hand;
            cutting.insert("butchering".into(), carcass);
        }
        place.buildings[0].stock[good_at(&rules, "iron_tools")] = iron;
        place.salted_meat_orders = orders;
        place.pops[0].stock[good_at(&rules, GOOD)] = held;
        place.prices_milli = prices(&rules);
        let quality = crate::FarmlandQuality::uniform(1000);
        let date = Date {
            year: 769,
            month: 4,
            day: 1,
            hour: 12,
        };
        let year = business_value_at(&rules, &place, &place.buildings[0], 0, &quality, date);
        let def = definition(&rules, &place.buildings[0]).unwrap();
        let month = monthly_forecast_values(&rules, &place, 0, def, 4, 30, &quality).unwrap();
        (
            year.unwrap(),
            month
                .iter()
                .fold(ExactRatio::ZERO, |sum, level| sum + level),
        )
    };
    let [alone, beside] = [0, 1].map(|butchers| {
        let sold = value(butchers, 100, 1_000_000, 0);
        assert_eq!(value(butchers, 100, 0, 5000), sold);
        let bare = value(butchers, 0, 1_000_000, 0);
        assert_eq!(value(butchers, 0, 0, 5000), bare);
        assert!(bare.0 < sold.0 && bare.1 < sold.1);
        [sold, bare]
    });
    // The butcher's hides come on top of the salted meat, with good tools and with none.
    for (alone, beside) in alone.iter().zip(&beside) {
        assert!(alone.0 < beside.0, "{alone:?} {beside:?}");
        assert!(alone.1 < beside.1, "{alone:?} {beside:?}");
    }
}

#[test]
fn what_stands_and_what_is_tried_have_the_same_room() {
    let rules = rules();
    let good = good_at(&rules, GOOD);
    let brewers = |more: &[(&'static str, u32)]| {
        let levels = [&[("brewing", 1)], more].concat();
        (levels, PLENTY.to_vec())
    };
    let look = |farms: &[Farm], held| {
        let mut place = place(&rules, farms, 1000);
        place.pops[0].stock[good] = held;
        look_in_year(
            &rules,
            &place,
            &coast(),
            0,
            12,
            Some(769),
            &prices(&rules),
            &BTreeMap::new(),
        )
        .unwrap()
    };
    let method = |id: &str| {
        let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
        def.methods
            .iter()
            .position(|method| method.id == id)
            .unwrap()
    };
    let gain = |look: &Look, to: &str| {
        let mut moves = look.moves.iter().filter(|item| {
            let plan = item.plan.as_ref().unwrap();
            item.method == method(to) && plan.sources.len() == 1 && plan.grounds.len() == 1
        });
        let tried = moves.next().unwrap();
        SignedFraction::difference(&tried.switching, &tried.staying)
    };
    let orders = u64::try_from(base(&rules, &place(&rules, &[], 1000)).salted_orders).unwrap();
    // A second farm that salts all that the place wants leaves the first nothing to gain by it.
    let alone = [brewers(&[])];
    let beside = [
        brewers(&[]),
        salters(
            4,
            &[
                ("pork", 200_000),
                ("sea_salt", 40_000),
                ("hardwood", 1000),
                ("iron_tools", 100),
            ],
        ),
    ];
    assert!(orders < 4 * LEVEL, "{orders}");
    let zero = SignedFraction::difference(&Fraction::integer(0), &Fraction::integer(0));
    assert!(gain(&look(&alone, 0), "meat_salting").cmp(&zero).is_gt());
    assert!(!gain(&look(&beside, 0), "meat_salting").cmp(&zero).is_gt());
    assert!(
        !gain(&look(&alone, orders), "meat_salting")
            .cmp(&zero)
            .is_gt()
    );
}

#[test]
fn only_the_live_look_writes_what_the_homes_order() {
    let rules = rules();
    let fresh = place(&rules, &[(vec![("beekeeping", 1)], PLENTY.to_vec())], 2000);
    let orders = base(&rules, &fresh).salted_orders;
    assert!(orders > 0);
    let mut plain = fresh.clone();
    plain.salted_meat_orders = 7;
    look_in_year(
        &rules,
        &plain,
        &coast(),
        0,
        12,
        Some(769),
        &prices(&rules),
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(plain.salted_meat_orders, 7);
    // A farm looks on one day of the winter, and on no other.
    let mut place = plain;
    place.month_opening_prices_milli = prices(&rules);
    let mut written = Vec::new();
    for (month, days) in [(10, 31), (11, 30), (12, 31), (1, 31)] {
        for day in 1..=days {
            let date = Date {
                year: 769 + u16::from(month == 1),
                month,
                day,
                hour: 12,
            };
            plan_place_switches(
                &rules,
                &mut place,
                &coast(),
                date,
                0,
                None,
                &ContractBook::default(),
            )
            .unwrap();
            if place.salted_meat_orders != 7 {
                written.push(place.salted_meat_orders);
                place.salted_meat_orders = 7;
            }
        }
    }
    assert_eq!(written, [orders]);
    // The builder's forecast gives the start its first orders, for the homes alone.
    let mut start = people(&rules);
    assert_eq!(opening_salted_orders(&rules, &start).unwrap(), orders);
    start.pops.clear();
    assert_eq!(opening_salted_orders(&rules, &start).unwrap(), 0);
}
