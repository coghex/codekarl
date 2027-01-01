//! Butchers short of tools cut more slowly and take fewer animals, and every animal gives all its meat (CK-783).

use super::*;
use ck_sim::Date;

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
            set_herd_condition(farm, species, condition);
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
