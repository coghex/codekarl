//! Tests for burn, weight, stores, single meals, salt credit, history, and rules data.

#[cfg(test)]
use crate::food_energy::burn_and_staffing::FeedingCell;
#[cfg(test)]
use crate::food_energy::burn_and_staffing::HouseholdBurn;
#[cfg(test)]
use crate::food_energy::burn_and_staffing::apply_weight;
#[cfg(test)]
use crate::food_energy::burn_and_staffing::cohort_burn;
#[cfg(test)]
use crate::food_energy::burn_and_staffing::requested_intake;
#[cfg(test)]
use crate::food_energy::burn_and_staffing::sustainability;
use crate::food_energy::draws_intake_and_targets::eat_kcal;
use crate::food_energy::draws_intake_and_targets::eat_kcal_with_diet;
#[cfg(test)]
use crate::food_energy::draws_intake_and_targets::food_target;
use crate::food_energy::draws_intake_and_targets::meal_diet;
use crate::food_energy::draws_intake_and_targets::minimum_food_month;
use crate::food_energy::food_ahead::FoodAhead;
#[cfg(test)]
use crate::food_energy::meals_and_nutrients::MealNutrients;
#[cfg(test)]
use crate::food_energy::meals_and_nutrients::apply_meal_nutrients;
#[cfg(test)]
use crate::food_energy::meals_and_nutrients::cell_energies;
use crate::food_energy::meals_and_nutrients::feed_noon;
#[cfg(test)]
use crate::food_energy::meals_and_nutrients::household_needs;
#[cfg(test)]
use crate::food_energy::meals_and_nutrients::meal_nutrients;
#[cfg(test)]
use crate::food_energy::meals_and_nutrients::shortage;
#[cfg(test)]
use crate::food_energy::meals_and_nutrients::sun_millionths;
#[cfg(test)]
use ck_economy::body::Activity;
#[cfg(test)]
use ck_economy::food_energy::FoodEnergyRules;
#[cfg(test)]
use ck_economy::food_energy::NutrientStatus;
#[cfg(test)]
use ck_economy::food_energy::daily_burn;
#[cfg(test)]
use ck_economy::food_energy::delivery_effects;
#[cfg(test)]
use ck_economy::food_energy::scurvy_onset;
#[cfg(test)]
use ck_economy::food_energy::vulnerability;
#[cfg(test)]
use ck_economy::population::Sex;
#[cfg(test)]
use ck_economy::population::Stage;
#[cfg(test)]
use ck_sim::Canonical;
use ck_sim::exact_ratio::ExactRatio;

/// A pop of the shipped rules on a man of 170 cm and 68 kg, the record at its reference, at his normal weight.
#[cfg(test)]
pub(crate) fn pop_at(grams: i64) -> (crate::Rules, crate::PopState) {
    let rules = ck_economy::fixtures::shipped();
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let mut pop = place.pops.remove(0);
    pop.genetics.mean[0] = 170_000;
    pop.genetics.mean[1] = 68_000;
    pop.genetics.mean[2] = 10_000;
    pop.cell_weights = ck_economy::weight::CellWeights::at_genetics(&rules, &pop.genetics).unwrap();
    pop.cell_weights.childhood = ck_economy::body::ChildhoodRecord::seeded(900, 120);
    pop.cell_weights.grams = grams;
    (rules, pop)
}

/// 40 men, 40 women, 15 children and 5 infants fed 300 kcal short a day (CK-538 rule 15's example).
#[cfg(test)]
pub(crate) fn the_example_household(burn: u64) -> HouseholdBurn {
    let mut cells = vec![FeedingCell { people: 0, burn: 0 }; 10];
    cells[0].people = 5;
    cells[2].people = 15;
    cells[4].people = 40;
    cells[5].people = 40;
    cells[4].burn = burn;
    HouseholdBurn { cells, total: burn }
}

/// The whole-number burn, the asking, the weight step and the stores, kept in one test to stay under the harness table cap.
#[test]
fn the_food_system_works_in_whole_numbers() {
    a_person_burns_the_rule_12_formula_rounded_once();
    a_household_asks_for_its_sustainability_band();
    the_weight_moves_by_the_whole_balance_and_carries_what_is_too_small();
    the_floor_stops_a_loss_and_empties_the_carry();
    the_stores_take_the_meal_and_the_needs_in_thousandths();
    a_store_is_read_as_a_multiplier_in_millionths();
    stores_average_by_head_count_rounded();
    a_groups_intake_is_rounded_once_from_its_own_exact_value();
}

#[cfg(test)]
pub(crate) fn a_person_burns_the_rule_12_formula_rounded_once() {
    let rules = FoodEnergyRules::default();
    let man = |met: u64, hours: u32| {
        daily_burn(
            &rules,
            Stage::Adult,
            Sex::Man,
            68_000,
            Activity {
                sum: met,
                places: 1,
            },
            hours,
        )
    };
    // (11.6 x 68 + 879) x 1.1 + 68 x 6 = 2,242.58 for no job at 2 MET for six hours, and 4,282.58 at a job of 4 MET.
    assert_eq!(man(2, 6), Some(2243));
    assert_eq!(man(4, 12), Some(4283));
    // A job's activity is the sum of its methods' METs over its places, used inside the formula: 7 over 2 is 3.5.
    let half_job = daily_burn(
        &rules,
        Stage::Adult,
        Sex::Man,
        68_000,
        Activity { sum: 7, places: 2 },
        12,
    );
    assert_eq!(half_job, Some(3_875));
    assert_eq!(
        daily_burn(
            &rules,
            Stage::Adult,
            Sex::Man,
            68_000,
            Activity { sum: 1, places: 2 },
            6
        ),
        None
    );
    // Infants burn their nursing and weaned energy by the authored share: three infants 2,800 kcal, one of them 933.
    let infants = |people: u64| {
        let mut counts = [0_u64; 10];
        counts[0] = people;
        cohort_burn(&rules, counts, &[0; 10], &[]).unwrap().total
    };
    assert_eq!((infants(3), infants(1)), (2800, 933));
}

#[cfg(test)]
pub(crate) fn a_household_asks_for_its_sustainability_band() {
    let rules = FoodEnergyRules::default();
    // A burn of 1,000 over 365 days: under a half, a half to one, one to three, and above three.
    for (available, requested) in [
        (100_000, 500),
        (250_000, 685),
        (730_000, 1500),
        (1_095_000, 2000),
        (2_000_000, 2000),
    ] {
        assert_eq!(
            requested_intake(&rules, 1000, available, 365),
            Some(requested)
        );
    }
    assert_eq!(sustainability(730_000, 365_000), Some(2_000_000));
    assert_eq!(requested_intake(&rules, 0, 10, 365), None);
    // The target is what is needed today, held between 60 and 365 days' burn.
    assert_eq!(food_target(&rules, 200, 0), Some(12_000));
    assert_eq!(food_target(&rules, 200, 33_000), Some(33_000));
    assert_eq!(food_target(&rules, 200, 78_000), Some(73_000));
}

#[cfg(test)]
pub(crate) fn the_weight_moves_by_the_whole_balance_and_carries_what_is_too_small() {
    // The man's normal weight is 68,000 g, the people fed weigh 5,550,000 g together, and the household is 300 kcal short.
    let (rules, mut pop) = pop_at(68_000);
    let household = the_example_household(100_000);
    let mut seen = Vec::new();
    for _ in 0..3 {
        apply_weight(&rules, &mut pop, &household, 99_700).unwrap();
        seen.push((pop.cell_weights.grams, pop.cell_weights.carry_kcal));
    }
    // Days 1 and 2 move nothing and carry -300 and -600; day 3 moves one gram, worth 628 kcal, and carries -272.
    assert_eq!(seen, [(68_000, -300), (68_000, -600), (67_999, -272)]);
    let (rules, mut pop) = pop_at(68_000);
    for _ in 0..365 {
        apply_weight(&rules, &mut pop, &household, 99_700).unwrap();
    }
    assert_eq!(pop.cell_weights.grams, 68_000 - 174);
    // A surplus is a gain at the gain's kcal a kilogram: 1,700 kcal is two grams, worth 1,698 kcal.
    let (rules, mut pop) = pop_at(68_000);
    apply_weight(&rules, &mut pop, &household, 101_700).unwrap();
    assert_eq!(pop.cell_weights.grams, 68_002);
    assert_eq!(pop.cell_weights.carry_kcal, 2);
    // Nothing is changed for a household with nobody to weigh.
    let nobody = HouseholdBurn {
        cells: vec![FeedingCell { people: 0, burn: 0 }; 10],
        total: 0,
    };
    let before = pop.cell_weights.clone();
    assert!(apply_weight(&rules, &mut pop, &nobody, 0).is_none());
    assert_eq!(pop.cell_weights, before);
}

#[cfg(test)]
pub(crate) fn the_floor_stops_a_loss_and_empties_the_carry() {
    let household = the_example_household(100_000);
    // The least weight at index 12 and 1,700 mm is 34,680 g.
    let (rules, mut pop) = pop_at(34_700);
    pop.cell_weights.carry_kcal = -50;
    apply_weight(&rules, &mut pop, &household, 0).unwrap();
    assert_eq!(pop.cell_weights.grams, 34_680);
    assert_eq!(pop.cell_weights.carry_kcal, 0);
    // A weight already below the floor is never raised by a loss.
    let (rules, mut pop) = pop_at(34_000);
    apply_weight(&rules, &mut pop, &household, 0).unwrap();
    assert_eq!(
        (pop.cell_weights.grams, pop.cell_weights.carry_kcal),
        (34_000, 0)
    );
    // A gain lifts it again.
    apply_weight(&rules, &mut pop, &household, 200_000).unwrap();
    assert!(pop.cell_weights.grams > 34_000);
}

#[cfg(test)]
pub(crate) fn the_stores_take_the_meal_and_the_needs_in_thousandths() {
    let rules = FoodEnergyRules::default();
    // Ten women fed 2,400 kcal each and three infants (one nursing) fed 2,800 together.
    let mut cells = vec![FeedingCell { people: 0, burn: 0 }; 10];
    cells[0].people = 3;
    cells[0].burn = 2800;
    cells[5].people = 10;
    cells[5].burn = 24_000;
    let household = HouseholdBurn {
        cells,
        total: 26_800,
    };
    // Vitamin C 40 mg a 2,400 kcal, iron 20 mg for a woman and 10 mg for the rest, and the nursing share one in ten
    // lifts the women's iodine by 100 of the 150 reference: 26,800 x 150 / 2,400 + 24,000 x 0.1 x 100 / 2,400.
    let needs = household_needs(&rules, &household).unwrap();
    assert_eq!(needs[0], 446_667);
    assert_eq!(needs[2], 211_667);
    assert_eq!(needs[3], 1_775_000);
    // Half the vitamin C need met moves the store a forty-fifth of the way: 500,000 / 45 rounded up.
    let (shipped, mut pop) = pop_at(68_000);
    let mut meal = MealNutrients::default();
    meal.amounts[0] = 223_333;
    meal.protein_milli_g = 1_000_000;
    apply_meal_nutrients(
        &shipped.food_energy,
        &mut pop,
        &household,
        8000,
        &meal,
        530_000,
        1,
    )
    .unwrap();
    assert_eq!(pop.consumption.nutrients.units[0], 1_000_000 - 11_112);
    // Four grams of protein per 1,000 kcal share: 1,000 g x 4 kcal over 8,000 kcal is a half.
    assert_eq!(pop.consumption.protein_pm, 500);
    // Goods give a thousandth of the nutrient for each kcal eaten of their share, rounded once.
    let oats = shipped.goods.iter().find(|g| g.id == "oats").unwrap();
    let eaten = meal_nutrients(&[(oats, u128::from(oats.kcal) * 3)]).unwrap();
    assert_eq!(eaten.protein_milli_g, u128::from(oats.protein_g) * 3000);
    assert_eq!(eaten.amounts[2], u128::from(oats.iron_mg) * 3000);
    // The sun's share of the vitamin D need: two half-needs in summer at the equator band, none in a northern winter.
    assert_eq!(sun_millionths(&rules, 100_000, 6), Some(1_000_000));
    assert_eq!(sun_millionths(&rules, 530_000, 1), Some(0));
    // A day moves nothing for an invalid ratio and never crosses its target.
    let mut status = NutrientStatus::default();
    assert!(!status.day(&[-1, 0, 0, 0, 0, 0], [45; 6]));
    assert_eq!(status, NutrientStatus::default());
    assert!(status.day(&[999_999; 6], [90; 6]));
    assert_eq!(status.units, [999_999; 6]);
}

#[cfg(test)]
pub(crate) fn a_store_is_read_as_a_multiplier_in_millionths() {
    let rules = FoodEnergyRules::default();
    let mut status = NutrientStatus::default();
    assert_eq!(vulnerability(&rules, "measles", &status), Some(1_000_000));
    // Vitamin A at 200,000 against a threshold of 400 is half short, and the A multiplier of measles is 2.
    status.units[1] = 200_000;
    assert_eq!(shortage(200_000, 400), Some(500_000));
    assert_eq!(vulnerability(&rules, "measles", &status), Some(1_500_000));
    assert_eq!(
        vulnerability(&rules, "no such cause", &status),
        Some(1_000_000)
    );
    // CK-538 review 2: the multiplier is rounded once from the exact stores. Vitamin C at 100,000 against a threshold
    // of 300,000 is two thirds short, and pneumonia's C maximum of 1.5 gives 1 + 2/3 x 0.5 = 1,333,333 millionths.
    let mut thin = NutrientStatus::default();
    thin.units[0] = 100_000;
    assert_eq!(vulnerability(&rules, "pneumonia", &thin), Some(1_333_333));
    assert_eq!(shortage(100_000, 300), Some(666_667));
    // Iron at a quarter of the 500 threshold's half, and a marked mother with an obese pop.
    let mut iron = NutrientStatus::default();
    iron.units[2] = 250_000;
    let (maternal, stillbirth, disability) = delivery_effects(&rules, &iron, true, 1300).unwrap();
    // Iron half short: 1 + 0.5 x 1 (anaemia 2,000) is 1.5; a pelvis mark 3; obesity 1.3.
    assert_eq!(maternal, 5_850_000);
    assert_eq!(stillbirth, 2_000_000);
    assert_eq!(disability, 0);
    // The onset of scurvy at the authored points: full at nothing, nothing from 300.
    assert_eq!(scurvy_onset(&rules, 0), Some(ExactRatio::ONE));
    assert_eq!(scurvy_onset(&rules, 300_000), Some(ExactRatio::ZERO));
}

#[cfg(test)]
pub(crate) fn a_groups_intake_is_rounded_once_from_its_own_exact_value() {
    // Two infants burning 1,867 kcal together and one adult 2,243, with 2,877 of 4,110 kcal eaten: each infant eats
    // 653.45 kcal, which is 653, not the 654 that the rounded burn of 934 gives.
    let mut cells = vec![FeedingCell { people: 0, burn: 0 }; 10];
    cells[0] = FeedingCell {
        people: 2,
        burn: 1867,
    };
    cells[4] = FeedingCell {
        people: 1,
        burn: 2243,
    };
    let household = HouseholdBurn { cells, total: 4110 };
    let energy = cell_energies(&household, 2877).unwrap();
    let infant = energy[0].as_ref().unwrap();
    assert_eq!((infant.intake, infant.burn), (653, 934));
    let adult = energy[4].as_ref().unwrap();
    assert_eq!((adult.intake, adult.burn), (1570, 2243));
    assert!(energy[1].is_none());
}

#[cfg(test)]
pub(crate) fn stores_average_by_head_count_rounded() {
    let mut own = NutrientStatus::default();
    let other = NutrientStatus {
        units: [0, 1, 500_000, 999_999, 3, 7],
    };
    assert!(own.mix(3, &other, 1));
    // (3 x 1,000,000 + 0) / 4 and the halves away from zero.
    assert_eq!(
        own.units,
        [750_000, 750_000, 875_000, 1_000_000, 750_001, 750_002]
    );
    assert!(!own.mix(0, &other, 0));
    let mut empty = NutrientStatus::default();
    assert!(empty.mix(0, &other, 5));
    assert_eq!(empty, other);
    // A saved store round-trips.
    let mut bytes = Vec::new();
    empty.encode(&mut bytes).unwrap();
    assert_eq!(
        NutrientStatus::decode(&mut ck_sim::Reader::new(&bytes)).unwrap(),
        empty
    );
}

/// Runs the shared CK-518 opened-and-pantry household meal check.
#[expect(
    clippy::unwrap_used,
    reason = "test-fixture check shared via test-fixtures"
)]
pub(crate) fn ck518_household_meal_opens_and_consumes_proportional_age() {
    let mut rules = ck_economy::fixtures::rules();
    let food = ck_economy::fixtures::good(&rules, "oats");
    rules.goods[food].kcal = 3000;
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let pop = &mut place.pops[0];
    pop.stock.fill(0);
    pop.stock[food] = 1;
    let key = u32::try_from(food).unwrap();
    pop.consumption.stock_spoilage.set(key, 500_000);
    assert_eq!(eat_kcal(&rules, pop, 1000).unwrap()[food], 1000);
    assert_eq!(pop.stock[food], 0);
    assert_eq!(pop.consumption.stock_spoilage.get(key), 0);
    assert_eq!(pop.consumption.pantry_kcal[food], 2000);
    assert_eq!(pop.consumption.pantry_spoilage.get(key), 1_000_000_000);
    assert_eq!(
        ck_economy::spoilage::daily_loss(2000, 1_000_000_000, 500_000),
        Some((2000, 0))
    );
}

/// Runs the shared profiled-meal proportional unassigned-food check.
#[expect(
    clippy::unwrap_used,
    reason = "test-fixture check shared via test-fixtures"
)]
pub(crate) fn profiled_meal_uses_unassigned_food_in_proportion() {
    use std::collections::BTreeMap;
    let mut rules = ck_economy::fixtures::rules();
    let seaweed = ck_economy::fixtures::good(&rules, "seaweed");
    let apples = ck_economy::fixtures::good(&rules, "apples");
    rules.goods[seaweed].kcal = 100;
    rules.goods[apples].kcal = 100;
    let mut place = ck_economy::fixtures::place(&rules, 1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.pantry_kcal.fill(0);
    place.pops[0].stock[seaweed] = 1;
    place.pops[0].stock[apples] = 1;
    rules.diet_profiles.insert(
        place.pops[0].kind.clone(),
        BTreeMap::from([("fish".into(), 1000)]),
    );
    let diet = meal_diet(&rules, &place, 0, &place.prices_milli, None).unwrap();
    let eaten = eat_kcal_with_diet(&rules, &mut place.pops[0], 100, Some(&diet)).unwrap();
    assert_eq!((eaten[seaweed], eaten[apples]), (50, 50));
}

/// Runs the shared CK-462 opened-and-pantry food count check.
#[expect(
    clippy::unwrap_used,
    reason = "test-fixture check shared via test-fixtures"
)]
pub(crate) fn ck462_food_use_counts_opened_and_pantry_kcal_in_thousandths() {
    use ck_sim::Canonical;
    let mut rules = ck_economy::fixtures::rules();
    let food = ck_economy::fixtures::good(&rules, "oats");
    rules.goods[food].kcal = 300;
    let mut place = ck_economy::fixtures::place(&rules, 1);
    place.pops[0].stock.fill(0);
    place.pops[0].stock[food] = 1;
    let mut history = ck_economy::internal::consumption::state_records::culture::CultureGood {
        known: false,
        factor_pm: 1000,
        used_year: 0,
        wanted_year: 0,
        arrival: None,
        comparison: None,
        skipped_year: None,
    };
    for _ in 0..2 {
        let eaten = eat_kcal(&rules, &mut place.pops[0], 100).unwrap();
        assert_eq!(eaten[food], 100);
        history.used_year += eaten[food] * 1000 / u128::from(rules.goods[food].kcal);
        history =
            ck_economy::internal::consumption::state_records::culture::CultureGood::from_bytes(
                &history.to_bytes().unwrap(),
            )
            .unwrap();
    }
    assert_eq!(history.used_year, 666);
    assert_eq!(place.pops[0].stock[food], 0);
    assert_eq!(place.pops[0].consumption.pantry_kcal[food], 100);
}

/// Runs the shared salt-iodine noon credit check.
#[expect(
    clippy::unwrap_used,
    reason = "test-fixture check shared via test-fixtures"
)]
pub(crate) fn noon_credits_iodine_from_held_salt() {
    let mut rules = ck_economy::fixtures::shipped();
    let food = ck_economy::fixtures::good(&rules, "oats");
    let salt = ck_economy::fixtures::good(&rules, "sea_salt");
    for (index, good) in rules.goods.iter_mut().enumerate() {
        if index != salt {
            good.iodine_ug = 0;
        }
    }
    let mut base = ck_economy::fixtures::place(&rules, 1);
    base.pops[0].cells = ck_economy::population::Population::default();
    base.pops[0].cells.men.adults = 1;
    base.pops[0].workers = 1;
    base.pops[0].dependents = 0;
    base.pops[0].stock[food] = 10;
    let mut salted = base.clone();
    salted.pops[0].stock[salt] = 1;
    let run = |place: &mut crate::PlaceState| {
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..Default::default()
        };
        let mut allowances = vec![vec![0; rules.goods.len()]];
        feed_noon(
            &rules,
            place,
            0,
            &[],
            &mut allowances,
            &FoodAhead::year(0),
            530_000,
            1,
            &mut ledger,
        )
        .unwrap();
        ledger
    };
    run(&mut base);
    let ledger = run(&mut salted);
    assert!(
        salted.pops[0].consumption.nutrients.units[3] > base.pops[0].consumption.nutrients.units[3]
    );
    assert_eq!(
        (
            ledger.opened[salt],
            salted.pops[0].consumption.salt_pantry_milli
        ),
        (1, 975)
    );
}

/// Runs the shared opening-price cheapest-kcal minimum month check.
pub(crate) fn minimum_month_uses_the_cheapest_kcal_at_opening_prices() {
    let rules = ck_economy::fixtures::rules();
    let mut prices = vec![u64::MAX; rules.goods.len()];
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let fish = ck_economy::fixtures::good(&rules, "white_fish");
    prices[oats] = 406;
    prices[fish] = 132;
    assert_eq!(
        minimum_food_month(&rules.goods, &prices),
        Some(ExactRatio::from(720))
    );
}
