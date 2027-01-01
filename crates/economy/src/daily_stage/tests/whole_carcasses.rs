//! Butchers short of tools cut more slowly and take fewer animals, and every animal gives all its meat (CK-783).

use super::*;
use crate::fractions::Fraction;
use ck_sim::{Canonical, Date};

/// The work of a whole pig in the data, and here with a level's ten days of work in place of four pigs' work.
const PIG: u64 = 800;
const DAYS: u64 = 10;
/// A pig's pork, in thousandths of a pound.
const PORK: u64 = 117_333;

/// What a farm has to work with.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tools {
    Iron,
    /// A stone and a stick from the ground (CK-778).
    Local,
    Bare,
}

/// A farm with a butchers' level that has one man at work, so that `pigs` pigs are ten days' work with iron tools, and a
/// level that turns oats into mead.
fn butchers(tools: Tools, pigs: u64) -> (Rules, crate::EconomyState) {
    let (mut rules, mut state) = live_day_fixture();
    // Nobody is stronger or weaker than the data's worker, so a day's work is exactly a day.
    (rules.body.factor_min_pm, rules.body.factor_max_pm) = (1000, 1000);
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let methods = &mut rules.buildings[kind].methods;
    let at = |methods: &[crate::Method], id: &str| {
        methods.iter().position(|item| item.id == id).unwrap()
    };
    let (butchering, processor) = (at(methods, "butchering"), at(methods, "test_oat_processor"));
    methods[butchering].jobs[0].places = 1;
    methods[processor].jobs[0].places = 1;
    let carcass = methods[butchering]
        .recipes
        .iter_mut()
        .find(|recipe| matches!(&recipe.input, crate::RecipeInput::Butcher(animal) if animal == "pigs"))
        .unwrap();
    assert_eq!(carcass.work_milli, PIG);
    assert_eq!(carcass.outputs_milli["pork"], PORK);
    carcass.work_milli = DAYS * 1000 / pigs;
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    let place = &mut state.places[0];
    // They eat every animal that is kept here.
    place.pops[0].culture = "connachta".into();
    let farm = &mut place.buildings[0];
    farm.method_levels.fill(0);
    farm.method_levels[butchering] = 1;
    farm.method_levels[processor] = 1;
    crate::tests::sync_levels(&rules, farm);
    farm.recipe_state.culture = Some("connachta".into());
    for heads in [
        &mut farm.herds,
        &mut farm.herd_birth_carries,
        &mut farm.herd_death_carries,
        &mut farm.herd_grazing_sums,
    ] {
        *heads = vec![0; rules.herd_species.len()];
    }
    let products = rules.herd_species.iter();
    farm.herd_product_carries = vec![0; products.map(|item| item.products.len()).sum()];
    farm.herds[pig(&rules)] = 40;
    let good = |id| crate::fixtures::good(&rules, id);
    farm.stock[good("oats")] = 1000;
    for id in ["iron_tools", "stone", "hardwood"] {
        farm.stock[good(id)] = 0;
        for pop in &mut place.pops {
            pop.stock[good(id)] = 0;
        }
    }
    match tools {
        Tools::Iron => farm.stock[good("iron_tools")] = 5,
        Tools::Local => farm.local_tools = crate::fixtures::BOTH,
        // Stone and hardwood in the store are no tools (CK-778).
        Tools::Bare => (farm.stock[good("stone")], farm.stock[good("hardwood")]) = (5, 5),
    }
    (rules, state)
}

fn pig(rules: &Rules) -> usize {
    rules
        .herd_species
        .iter()
        .position(|item| item.animal == "pigs")
        .unwrap()
}

/// What the farm did over some days.
#[derive(Debug, Default)]
struct Cut {
    pigs: Vec<u64>,
    /// Thousandths of a pound, with what waits for a whole pound.
    pork: u64,
    mead: u64,
}

/// Run these days of March.
fn run(rules: &Rules, state: &mut crate::EconomyState, days: std::ops::Range<u8>) -> Cut {
    run_from(rules, state, &days.map(|day| (3, day)).collect::<Vec<_>>())
}

/// Run days, each given by its month and day.
fn run_from(rules: &Rules, state: &mut crate::EconomyState, days: &[(u8, u8)]) -> Cut {
    let good = |id| crate::fixtures::good(rules, id);
    let waiting = |state: &crate::EconomyState, id: &str| {
        let made = &state.places[0].buildings[0].recipe_state;
        made.output_milli.get(id).copied().unwrap_or(0)
    };
    let before = [waiting(state, "pork"), waiting(state, "mead")];
    let mut cut = Cut::default();
    for &(month, day) in days {
        let date = Date {
            year: 768,
            month,
            day,
            hour: 12,
        };
        // Each morning asks the ground again.
        let land = if state.places[0].buildings[0].local_tools.both() {
            crate::fixtures::stony_wood()
        } else {
            crate::LandCounts::default()
        };
        let ledger = crate::fixtures::run_day_on(rules, state, date, &land).unwrap();
        cut.pigs.push(ledger.herd_slaughter[pig(rules)]);
        cut.pork += ledger.produced[good("pork")] * 1000;
        cut.mead += ledger.produced[good("mead")] * 1000;
    }
    cut.pork = cut.pork + waiting(state, "pork") - before[0];
    cut.mead = cut.mead + waiting(state, "mead") - before[1];
    cut
}

#[test]
fn a_level_short_of_tools_takes_fewer_pigs_and_gets_all_the_meat_of_each() {
    for (tools, pigs, pork) in [
        (Tools::Iron, 4, 469_332),
        (Tools::Local, 3, 351_999),
        (Tools::Bare, 2, 234_666),
    ] {
        let (rules, mut state) = butchers(tools, 4);
        let cut = run(&rules, &mut state, 2..12);
        assert_eq!(cut.pigs.iter().sum::<u64>(), pigs, "{tools:?}");
        assert_eq!(cut.pork, pork, "{tools:?}");
    }
}

#[test]
fn half_a_pig_waits_over_the_end_of_a_month_for_the_day_that_finishes_it() {
    // A day's work is one pig with iron. Bare hands get through half of it.
    let (rules, mut state) = butchers(Tools::Bare, DAYS);
    let pigs = |state: &crate::EconomyState| state.places[0].buildings[0].herds[pig(&rules)];
    let in_hand = |state: &crate::EconomyState| {
        let made = &state.places[0].buildings[0].recipe_state;
        made.work_in_hand.contains_key("butchering")
    };
    state.places[0].buildings[0].herds[pig(&rules)] = 1;
    let first = run_from(&rules, &mut state, &[(3, 31)]);
    assert_eq!((first.pigs, first.pork), (vec![1], PORK / 2));
    assert_eq!(pigs(&state), 0);
    assert!(in_hand(&state));
    let iron = crate::fixtures::good(&rules, "iron_tools");
    state.places[0].buildings[0].stock[iron] = 5;
    let second = run_from(&rules, &mut state, &[(4, 1), (4, 2)]);
    // The rest of the meat comes with no second animal, and then there is nothing left to cut. Each month rounds its own half.
    assert_eq!((second.pigs, second.pork), (vec![0, 0], PORK / 2));
    assert!(!in_hand(&state));
}

#[test]
fn a_day_without_work_takes_no_pig() {
    let (rules, mut state) = butchers(Tools::Bare, 4);
    let place = &mut state.places[0];
    place.buildings[0].employment[0].jobs.clear();
    place.buildings[0].employment[0].workers = 0;
    place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
    let cut = run(&rules, &mut state, 2..5);
    assert_eq!((cut.pigs, cut.pork), (vec![0; 3], 0));
}

#[test]
fn slower_cutting_leaves_the_tools_and_the_other_job_as_they_were() {
    // Beside it the same farm without pigs, whose butchers wear their tools for nothing.
    for tools in [Tools::Iron, Tools::Local, Tools::Bare] {
        let (rules, mut cutting) = butchers(tools, 4);
        let (_, mut idle) = butchers(tools, 4);
        idle.places[0].buildings[0].herds.fill(0);
        let (cut, none) = (
            run(&rules, &mut cutting, 2..12),
            run(&rules, &mut idle, 2..12),
        );
        assert_eq!(none.pork, 0);
        assert!(cut.mead > 0);
        assert_eq!(cut.mead, none.mead, "{tools:?}");
        for id in ["iron_tools", "stone", "hardwood"] {
            let left = |state: &crate::EconomyState| {
                let farm = &state.places[0].buildings[0];
                let opened = farm.recipe_state.pantry_milli.get(id).copied();
                (farm.stock[crate::fixtures::good(&rules, id)], opened)
            };
            assert_eq!(left(&cutting), left(&idle), "{tools:?} {id}");
        }
    }
}

#[test]
fn a_sheep_cut_slowly_gives_its_fleece_once() {
    // A day's work is one sheep with iron, and half a sheep with bare hands.
    let mut yields = Vec::new();
    for (tools, days) in [(Tools::Iron, 1), (Tools::Bare, 2)] {
        let (mut rules, mut state) = butchers(tools, 4);
        let sheep = |rules: &Rules| {
            let flock = rules.herd_species.iter();
            flock
                .enumerate()
                .find(|(_, item)| item.animal == "sheep")
                .unwrap()
                .0
        };
        let farm = rules
            .buildings
            .iter_mut()
            .find(|kind| kind.id == "farm")
            .unwrap();
        let carcass = farm.methods.iter_mut().flat_map(|method| &mut method.recipes).find(
            |recipe| matches!(&recipe.input, crate::RecipeInput::Butcher(animal) if animal == "sheep"),
        );
        carcass.unwrap().work_milli = 1000;
        let building = &mut state.places[0].buildings[0];
        building.herds.fill(0);
        building.herds[sheep(&rules)] = 1;
        building.recipe_state.fleece.insert("sheep".into(), 12_000);
        let made = |state: &mut crate::EconomyState, day| {
            let date = Date {
                year: 768,
                month: 3,
                day,
                hour: 12,
            };
            let ledger = crate::run_daily_economy(&rules, state, date).unwrap();
            let waiting = &state.places[0].buildings[0].recipe_state.output_milli;
            let made = ["mutton", "tallow", "wool"].map(|id| {
                ledger.produced[crate::fixtures::good(&rules, id)] * 1000
                    + waiting.get(id).copied().unwrap_or(0)
            });
            (ledger.herd_slaughter[sheep(&rules)], made)
        };
        // One day more than the work takes: nothing comes of it.
        let mut all = [0; 3];
        let mut waited = [0; 3];
        for day in 0..=days {
            let (killed, made) = made(&mut state, day + 2);
            assert_eq!(killed, u64::from(day == 0), "{tools:?} {day}");
            for at in 0..3 {
                all[at] += made[at] - waited[at];
                waited[at] = made[at] % 1000;
            }
        }
        yields.push(all);
    }
    assert_eq!(yields[0], yields[1]);
    assert_eq!(yields[0][0], 34_320);
    assert!(yields[0][2] > 0);
}

/// A farm whose butchers cut two cattle a day with iron tools and one without, and its cattle's number among the species.
fn cattle_farm(heads: u64) -> (Rules, crate::EconomyState, usize) {
    let (mut rules, mut state) = butchers(Tools::Iron, 4);
    let mut species = rules.herd_species.iter();
    let cattle = species.position(|item| item.animal == "cattle").unwrap();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    for recipe in farm
        .methods
        .iter_mut()
        .flat_map(|method| &mut method.recipes)
    {
        if matches!(&recipe.input, crate::RecipeInput::Butcher(animal) if animal == "cattle") {
            recipe.work_milli = 500;
        }
    }
    let building = &mut state.places[0].buildings[0];
    building.herds.fill(0);
    building.herds[cattle] = heads;
    (rules, state, cattle)
}

/// The morning of a place where the crews of its farms cut at these speeds, and which farms were planned again for it.
fn slowed(
    rules: &Rules,
    place: &mut crate::PlaceState,
    speeds: &[&Fraction],
) -> (PlaceMorning, Vec<bool>) {
    let today = daily_production::sample_attendance(place, false).unwrap();
    let book = crate::contracts::ContractBook::default();
    let prices = place.prices_milli.clone();
    let crews = daily_production::PresentCrews::new();
    let date = crate::fixtures::noon(768, 3, 2);
    let mut morning =
        PlaceMorning::plan(rules, place, &book, &prices, date, &today, &crews, None).unwrap();
    let locks = crate::contracts::PlaceEstateLocks::snapshot(place, &book).unwrap();
    let speeds = place
        .buildings
        .iter()
        .zip(speeds)
        .map(|(building, speed)| vec![(*speed).clone(); building.level_records.len()])
        .collect::<Vec<_>>();
    let again = morning
        .slow_butchers(rules, place, &locks, &prices, &speeds)
        .unwrap();
    (morning, again)
}

#[test]
fn a_second_plan_takes_a_household_s_cattle_from_the_morning_s_herds() {
    let (rules, mut state, cattle) = cattle_farm(10);
    let place = &mut state.places[0];
    place.buildings.push(place.buildings[0].clone());
    let work = place.pops[0].employment[0].clone();
    place.pops[0].employment.push(work);
    let (one, bare) = (Fraction::integer(1), Fraction::ratio(1, 2));
    // The household keeps the cattle of its first farm before those of its second.
    for (keeps, speeds, taken, again) in [
        (8, [&one, &one], [2, 2], [false, false]),
        (8, [&bare, &one], [1, 2], [true, true]),
        (8, [&one, &bare], [2, 1], [false, true]),
        (8, [&bare, &bare], [1, 1], [true, true]),
        (17, [&one, &one], [0, 2], [false, false]),
        (17, [&one, &bare], [0, 1], [false, true]),
        (19, [&one, &bare], [0, 1], [false, true]),
    ] {
        place.pops[0].consumption.status = Some(crate::status::Snapshot {
            status_pm: 0,
            wanted_pm: 900,
            culture: "connachta".into(),
            components: Vec::new(),
            targets: [Some(Fraction::integer(keeps)), None],
        });
        let (morning, planned) = slowed(&rules, place, &speeds);
        let plans = morning.plans.iter();
        let cut = plans
            .map(|plan| plan.slaughtered[cattle])
            .collect::<Vec<_>>();
        assert_eq!((cut, planned), (taken.to_vec(), again.to_vec()), "{keeps}");
    }
}

#[test]
fn a_second_plan_milks_the_morning_s_cows() {
    let (mut rules, mut state, cattle) = cattle_farm(10);
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let milking = farm
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    for recipe in &mut farm.methods[milking].recipes {
        recipe.season = None;
        recipe.work_milli = 1;
    }
    let place = &mut state.places[0];
    place.buildings[0].method_levels[milking] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[0]);
    let mut milk = |speed: &Fraction| {
        let (morning, _) = slowed(&rules, place, &[speed]);
        let made = morning.plans[0]
            .milk_nominal
            .iter()
            .flat_map(|levels| levels.values());
        let milk = made.filter_map(|goods| goods.get("cow_milk"));
        let milk = milk.fold(Fraction::integer(0), |sum, amount| sum.add(amount));
        (morning.plans[0].slaughtered[cattle], milk)
    };
    let (iron, bare) = (milk(&Fraction::integer(1)), milk(&Fraction::ratio(1, 2)));
    assert_eq!((iron.0, bare.0), (2, 1));
    assert!(iron.1.positive());
    assert_eq!(iron.1, bare.1);
}

#[test]
fn ck886_the_animals_left_after_the_final_cut_are_fed_once_and_milked_in_their_condition() {
    let (mut rules, mut state, cattle) = cattle_farm(10);
    let kind = rules.buildings.iter().position(|kind| kind.id == "farm");
    let farm = &mut rules.buildings[kind.unwrap()];
    let at = |id: &str| {
        farm.methods
            .iter()
            .position(|method| method.id == id)
            .unwrap()
    };
    let (milking, herding) = (at("milking"), at("cattle_herding"));
    for recipe in &mut farm.methods[milking].recipes {
        recipe.season = None;
        recipe.work_milli = 1;
    }
    state.places[0].buildings[0].method_levels[milking] = 1;
    crate::tests::sync_levels(&rules, &mut state.places[0].buildings[0]);
    let half_well = crate::herd_condition::Condition {
        points: 505_000,
        ..Default::default()
    };
    let conditions = &mut state.places[0].buildings[0].recipe_state.conditions;
    conditions.set(cattle, half_well);
    // The same farm with a level of pasture beside it.
    let mut grazed = state.places[0].clone();
    grazed.buildings[0].method_levels[herding] = 1;
    crate::tests::sync_levels(&rules, &mut grazed.buildings[0]);
    for record in &mut grazed.buildings[0].level_records {
        record.ground = (record.method as usize == herding).then(|| "pasture".into());
    }
    let date = crate::fixtures::noon(768, 3, 2);
    let book = crate::contracts::ContractBook::default();
    let places = std::slice::from_ref(&grazed);
    let part = [(&*grazed.id, "pasture", 400)];
    let access = crate::grazing::GrazingAccess::new(&rules, places, part).unwrap();
    let milk = |plan: &BuildingMorning| {
        let made = plan.milk_nominal.iter().flat_map(|levels| levels.values());
        made.filter_map(|goods| goods.get("cow_milk"))
            .fold(Fraction::integer(0), |sum, amount| sum.add(amount))
    };
    // In March the level feeds 18.75 cattle, and with 400 thousandths open 7.5. Nothing is open to the farm without it.
    for (speed, ground, left, points, gives) in [
        (Fraction::integer(1), &grazed, 8, 508_110, 516),
        (Fraction::ratio(1, 2), &grazed, 9, 504_990, 509),
        (Fraction::ratio(1, 2), &state.places[0], 9, 480_000, 460),
    ] {
        let mut place = state.places[0].clone();
        let (mut morning, _) = slowed(&rules, &mut place, &[&speed]);
        let healthy = milk(&morning.plans[0]);
        let room = crate::herd_rooms(&rules, &place.buildings[0]).unwrap();
        let grass = crate::grazing::allot(&rules, ground, date, &access).unwrap();
        // Nothing that an animal could eat lies in any store.
        let none = vec![vec![0; rules.goods.len()]; place.buildings.len()];
        let prices = place.prices_milli.clone();
        let serve = |place: &mut crate::PlaceState, plans: &mut [BuildingMorning]| {
            let day = (date, &prices[..]);
            feed_place(&rules, place, plans, grass.clone(), day, &book, &none)
        };
        let fed = serve(&mut place, &mut morning.plans).unwrap();
        assert_eq!(fed.ledger.herds_before[cattle], 10);
        assert_eq!(fed.ledger.herd_slaughter[cattle], 10 - left);
        assert_eq!(fed.ledger.herds_after[cattle], left);
        assert_eq!(place.buildings[0].herds[cattle], left);
        assert_eq!(
            crate::herd_rooms(&rules, &place.buildings[0]).unwrap(),
            room
        );
        let condition = place.buildings[0].recipe_state.conditions.of(cattle);
        assert_eq!((condition.points, condition.fed_on), (points, 7_680_302));
        let part = Fraction::ratio(u128::from(left * gives), 10_000);
        assert_eq!(milk(&morning.plans[0]), healthy.mul(&part));
        // The same plans cut and feed nothing a second time, and a reload keeps the day.
        assert!(serve(&mut place, &mut morning.plans).is_err());
        let mut saved = state.clone();
        saved.places[0] = place;
        let loaded = crate::EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
        let mut place = loaded.places[0].clone();
        let grass = crate::grazing::allot(&rules, &place, date, &access).unwrap();
        crate::grazing::feed(&rules, &mut place, &grass, date).unwrap();
        assert_eq!(place, loaded.places[0]);
    }
}

#[test]
fn ck886_a_month_opens_with_its_own_deaths_then_the_cut_and_then_the_starved() {
    // One man cuts up a pig a day, and pork is dear enough to pay him for a thin one. Men gather the dung of the cattle beside them,
    // on whose ground nothing grows, and nobody is born.
    let (mut rules, mut state) = butchers(Tools::Iron, 10);
    let pork = crate::fixtures::good(&rules, "pork");
    rules.goods[pork].base_price *= 20;
    state.places[0].prices_milli[pork] *= 20;
    let pigs = pig(&rules);
    let mut species = rules.herd_species.iter();
    let cattle = species.position(|item| item.animal == "cattle").unwrap();
    rules.herd_species[pigs].deaths_pm_year = 36;
    rules.herd_species[cattle].deaths_pm_year = 36;
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = kind.unwrap().methods.iter();
    let herding = methods
        .position(|method| method.id == "cattle_herding")
        .unwrap();
    state.places[0].buildings[0].method_levels[herding] = 1;
    crate::tests::sync_levels(&rules, &mut state.places[0].buildings[0]);
    rules.grazing_pm = vec![0; 12];
    let run = |day: u8, heads: [u64; 2], condition: crate::herd_condition::Condition| {
        let mut state = state.clone();
        let farm = &mut state.places[0].buildings[0];
        for (species, heads) in [pigs, cattle].into_iter().zip(heads) {
            farm.herds[species] = heads;
            farm.recipe_state.conditions.set(species, condition);
        }
        let date = crate::fixtures::noon(768, 4, day);
        let ledger =
            crate::fixtures::run_day_on(&rules, &mut state, date, &crate::LandCounts::default())
                .unwrap();
        (ledger, state.places[0].buildings[0].clone())
    };
    // Each herd owes half a head already, and a day without grass takes them to 175 points.
    let weak = crate::herd_condition::Condition {
        points: 200_000,
        starving: 1_250_000,
        ..crate::herd_condition::Condition::default()
    };
    let (ledger, farm) = run(1, [400, 20], weak);
    for (species, heads, cut) in [(pigs, 400, 1), (cattle, 20, 0)] {
        let died = ledger.herd_deaths[species];
        assert_eq!(died > 0, species == pigs);
        assert_eq!(ledger.herd_slaughter[species], cut);
        // Those that died or were cut take what they owed with them. The rest owe three hundredths of a head more each.
        let fed = heads - died - cut;
        let mut owed = 1_250_000;
        for (before, gone) in [(heads, died), (heads - died, cut)] {
            owed -= owed * gone / before;
        }
        owed += fed * 75_000;
        assert_eq!(ledger.herd_starved[species], owed / 2_500_000);
        assert_eq!(farm.herds[species], fed - owed / 2_500_000);
        let left = farm.recipe_state.conditions.of(species);
        assert_eq!(left.points, 175_000);
        assert_eq!(u64::from(left.starving), owed % 2_500_000);
    }
    // A pig at 200 points gives 45 parts of a hundred of its pork and all its bone, and the starved give nothing.
    let good = |id: &str| crate::fixtures::good(&rules, id);
    assert_eq!(ledger.produced[good("pork")], 52);
    assert_eq!(farm.recipe_state.output_milli["pork"], 799);
    assert_eq!(ledger.produced[good("bone")], 15);
    // On a day without payday the herders gather the dung of the living only: so many healthy cattle give the same.
    let healthy = crate::herd_condition::Condition::default();
    let (_, thin) = run(2, [400, 20], weak);
    assert_eq!(thin.herds[cattle], 19);
    let (_, sound) = run(2, [400, 19], healthy);
    assert_eq!(thin.recipe_state.drying, sound.recipe_state.drying);
    let (_, more) = run(2, [400, 20], healthy);
    assert_ne!(thin.recipe_state.drying, more.recipe_state.drying);
}
