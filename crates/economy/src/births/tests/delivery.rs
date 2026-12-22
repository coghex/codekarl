//! Birth expectations, delivery credits, inherited conditions and maternal risk.

use super::*;

#[test]
fn r8_maternal_largest_remainder_credits_and_reload() {
    let mut plan = DeliveryPlan::default();
    let expected = [
        (false, [-333_333, 333_333]),
        (true, [333_334, -333_334]),
        (false, [1, -1]),
    ];
    for (i, (marked, credits)) in expected.into_iter().enumerate() {
        assert_eq!(plan.maternal_mark(2, 1), Some(marked));
        assert_eq!(plan.maternal_mark_selection, credits);
        if i == 0 {
            let mut bytes = Vec::new();
            plan.encode(&mut bytes).unwrap();
            plan = DeliveryPlan::decode(&mut Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!(
        plan.maternal_stage(1, 0),
        Some(crate::population::Stage::Adult)
    );
    assert_eq!(plan.maternal_selection, [0, 0]);
}

#[test]
fn maternal_stage_allocation_is_proportional_and_survives_reload() {
    let mut plan = DeliveryPlan::default();
    let mut counts = [0, 0];
    let mut marked = 0;
    for i in 0..420 {
        marked += usize::from(plan.maternal_mark(3, 1).unwrap());
        let stage = plan.maternal_stage(3, 1).unwrap();
        counts[usize::from(stage == crate::population::Stage::Disabled)] += 1;
        if i == 198 {
            let mut bytes = Vec::new();
            plan.encode(&mut bytes).unwrap();
            plan = DeliveryPlan::decode(&mut Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!(counts, [360, 60]);
    assert_eq!(marked, 105);
    assert_eq!(plan.maternal_stage(0, 0), None);
}

#[test]
fn marked_mother_has_triple_death_probability() {
    let mut normal = DeliveryPlan::default();
    let mut marked = DeliveryPlan::default();
    let mut deaths = [0, 0];
    for _ in 0..1000 {
        deaths[0] += usize::from(normal.mother_dies(1).unwrap());
        deaths[1] += usize::from(
            marked
                .mother_dies_with_factor(1, &ExactRatio::from(3))
                .unwrap(),
        );
    }
    assert_eq!(deaths, [12, 36]);
}

#[test]
fn shipped_delivery_rules_name_base_rates_and_partner_limits() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let rules = crate::Rules::load(path).unwrap();
    assert_eq!(rules.birth_rules.base_pm_year["peasant"], 133);
    assert_eq!(rules.birth_rules.base_pm_year["labourer"], 133);
    assert_eq!(rules.birth_rules.base_pm_year["noble"], 146);
    assert_eq!(rules.birth_rules.base_pm_year["clergy"], 1);
    assert_eq!(
        rules
            .birth_rules
            .women_per_man("ulaid", "christianity", false),
        Some(1200)
    );
    assert_eq!(
        rules
            .birth_rules
            .women_per_man("ulaid", "christianity", true),
        Some(1000)
    );
    assert_eq!(
        rules.birth_rules.women_per_man("norse", "islam", true),
        Some(1300)
    );
}

#[test]
fn daily_births_use_home_partners_and_half_weight_for_disabled_women() {
    let mut input = DailyInputs {
        adult_women: 100,
        disabled_women: 10,
        place_men: 110,
        place_women: 110,
        pop_men: 110,
        pop_women: 110,
        women_per_man_pm: 1200,
        annual_rate_pm: 133,
        factors_pm: std::array::from_fn(|_| ExactRatio::from(1000)),
    };
    assert_eq!(
        daily_expectation(&input).unwrap(),
        ExactRatio::from_signed(i128::from(105 * 133), 365_000)
    );
    input.place_men = 22;
    input.pop_men = 22;
    assert_eq!(
        daily_expectation(&input).unwrap(),
        ExactRatio::from_signed(i128::from(105 * 133 * 6), i128::from(365_000 * 25))
    );
    // Named women and men enter the partner ratios, not the eligible-mother count.
    input.place_women = 120;
    input.pop_women = 120;
    input.place_men = 60;
    input.pop_men = 30;
    assert_eq!(
        daily_expectation(&input).unwrap(),
        ExactRatio::from_signed(i128::from(105 * 133 * 51), i128::from(365_000 * 100))
    );
    input.place_men = 0;
    input.pop_men = 0;
    assert_eq!(daily_expectation(&input).unwrap(), ExactRatio::ZERO);
    input.adult_women = 111;
    assert!(daily_expectation(&input).is_none());
}

#[test]
fn held_food_modifier_interpolates_and_clamps() {
    for (n, d, expected) in [
        (0, 1, 900),
        (1, 2, 900),
        (3, 4, 950),
        (1, 1, 1000),
        (3, 2, 1050),
        (2, 1, 1100),
        (3, 1, 1100),
    ] {
        assert_eq!(
            held_factor(Some(n * 1_000_000 / d)),
            ExactRatio::from(expected)
        );
    }
    assert_eq!(held_factor(None), ExactRatio::from(1000));
}

#[test]
fn multiplicity_has_separate_exact_shares_and_stable_ties() {
    let mut plan = DeliveryPlan::default();
    let mut counts = [0_u64; 3];
    let mut first_twin = 0;
    let mut first_triplet = 0;
    for delivery in 1..=6400 {
        let babies = plan.multiplicity();
        counts[usize::from(babies - 1)] += 1;
        if babies == 2 && first_twin == 0 {
            first_twin = delivery;
        }
        if babies == 3 && first_triplet == 0 {
            first_triplet = delivery;
        }
    }
    assert_eq!(counts, [6319, 80, 1]);
    assert_eq!((first_twin, first_triplet), (40, 2186));
    assert_eq!(plan.multiplicity, [0; 3]);
}

#[test]
fn hourly_credit_waits_for_a_woman_and_noon_discards_only_whole_blocked_deliveries() {
    let mut plan = DeliveryPlan::default();
    plan.plan_day(1_500_000);
    for _ in 0..24 {
        assert!(plan.accrue_hour());
    }
    assert!(!plan.take_delivery(false));
    let mut bytes = Vec::new();
    plan.encode(&mut bytes).unwrap();
    let mut loaded = DeliveryPlan::decode(&mut Reader::new(&bytes)).unwrap();
    assert!(loaded.take_delivery(true));
    assert!(!loaded.take_delivery(true));
    plan.plan_day(500_000);
    loaded.plan_day(500_000);
    assert_eq!(plan, loaded);
    for _ in 0..24 {
        assert!(loaded.accrue_hour());
    }
    assert!(loaded.take_delivery(true));
}

#[test]
fn noon_rounds_once_and_spreads_whole_millionths_without_loss() {
    let mut plan = DeliveryPlan::default();
    assert!(plan.plan_exact(&ExactRatio::from_signed(7, 2_000_000)));
    assert_eq!(plan.daily_millionths, 4);
    assert!(plan.plan_exact(&ExactRatio::from_signed(3, 1_000_000)));
    for hour in 1_u8..=24 {
        assert!(plan.accrue_hour());
        assert_eq!(plan.credit, u128::from(hour / 8));
    }
    assert!(!plan.accrue_hour());
    let before = plan.clone();
    assert!(!plan.plan_exact(&ExactRatio::from(-1)));
    assert_eq!(plan, before);
}

#[test]
fn sex_carry_allocates_512_boys_per_thousand_babies() {
    let mut plan = DeliveryPlan::default();
    let boys = (0..1000)
        .filter(|_| plan.baby_sex() == crate::population::Sex::Man)
        .count();
    assert_eq!(boys, 512);
}

#[test]
fn stillbirth_and_maternal_carries_follow_the_delivery_size_and_survive_save() {
    let mut plan = DeliveryPlan::default();
    let hunger = ExactRatio::from(3);
    let mut stillborn = 0;
    let mut maternal = 0;
    for index in 0..1000 {
        stillborn += usize::from(plan.stillborn(3, &hunger).unwrap());
        maternal += usize::from(plan.mother_dies(3).unwrap());
        if index == 420 {
            let mut bytes = Vec::new();
            plan.encode(&mut bytes).unwrap();
            plan = DeliveryPlan::decode(&mut Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!((stillborn, maternal), (360, 36));
    let before = plan.clone();
    assert!(plan.stillborn(4, &hunger).is_none());
    assert!(plan.mother_dies(0).is_none());
    assert_eq!(plan, before);
}

#[test]
fn stillbirth_hunger_interpolates_at_the_specified_weights() {
    for (weight, numerator, denominator) in [
        (1000, 1, 1),
        (925, 5, 4),
        (850, 3, 2),
        (775, 9, 4),
        (700, 3, 1),
        (600, 3, 1),
    ] {
        assert_eq!(
            stillbirth_hunger(&ExactRatio::from(weight)),
            Some(ExactRatio::from_signed(
                i128::from(numerator),
                i128::from(denominator)
            ))
        );
    }
    assert!(stillbirth_hunger(&ExactRatio::from(-1)).is_none());
}

#[test]
fn inherited_conditions_use_recessive_and_x_linked_rates_with_saved_sex_carries() {
    use crate::genetics::{Dominance, Mendelian, Mode, ShowsIn};
    use crate::population::Sex;
    let mut rule = Mendelian {
        mode: Mode::Ordinary,
        dominance: Dominance::Recessive,
        penetrance: 1_000_000_000,
        allele: 20_000_000,
        shows_in: ShowsIn::Both,
    };
    assert_eq!(
        genetic_probability(&rule, rule.allele, Sex::Man),
        Some(ExactRatio::from_signed(1, 2500))
    );
    let mut plan = DeliveryPlan::default();
    let mut affected = 0;
    let mut women_affected = 0;
    for index in 0..2500 {
        affected += usize::from(
            plan.genetic_affects("cystic_fibrosis", &rule, rule.allele, Sex::Man)
                .unwrap(),
        );
        women_affected += usize::from(
            plan.genetic_affects("cystic_fibrosis", &rule, rule.allele, Sex::Woman)
                .unwrap(),
        );
        if index == 1249 {
            let mut bytes = Vec::new();
            plan.encode(&mut bytes).unwrap();
            plan = DeliveryPlan::decode(&mut Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!((affected, women_affected), (1, 1));
    rule.mode = Mode::X;
    rule.allele = 200_000;
    assert_eq!(
        genetic_probability(&rule, rule.allele, Sex::Man),
        Some(ExactRatio::from_signed(1, 5000))
    );
    assert_eq!(
        genetic_probability(&rule, rule.allele, Sex::Woman),
        Some(ExactRatio::from_signed(1, 25_000_000))
    );
    let before = plan.clone();
    assert!(
        plan.genetic_affects("", &rule, rule.allele, Sex::Man)
            .is_none()
    );
    assert!(
        plan.genetic_affects("bleeder", &rule, 1_000_000_001, Sex::Man)
            .is_none()
    );
    assert_eq!(plan, before);
}

#[test]
fn birth_defect_combines_both_sources_and_marks_live_babies_only_once() {
    let mut plan = DeliveryPlan::default();
    let hunger = ExactRatio::from(3);
    let mut defects = 0;
    for index in 0..1000 {
        defects += usize::from(plan.birth_defect(&hunger).unwrap());
        if index == 499 {
            let mut bytes = Vec::new();
            plan.encode(&mut bytes).unwrap();
            plan = DeliveryPlan::decode(&mut Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!(defects, 8);
    assert!(childhood_mark(true, true, true));
    assert!(childhood_mark(true, true, false));
    assert!(childhood_mark(true, false, true));
    assert!(!childhood_mark(false, true, true));
    assert!(!childhood_mark(true, false, false));
    let before = plan.clone();
    assert!(plan.birth_defect(&ExactRatio::from(-1)).is_none());
    assert_eq!(plan, before);
}
