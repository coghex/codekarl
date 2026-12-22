//! Steady mortality, authored profiles and work risk tests.

use super::*;

#[test]
fn repeated_hourly_profiles_match_independent_original_sums() {
    let mut causes = Causes::parse(include_str!("../../../../../assets/game/causes.toml")).unwrap();
    for mode in 0..4 {
        if mode == 1 {
            for cause in &mut causes.cause {
                cause.hours.fill(1);
            }
        } else if mode == 2 {
            causes.cause[0].hours[5] = 7;
        } else if mode == 3 {
            causes.cause[0].hours.push(3);
        }
        let expected: Vec<_> = causes
            .cause
            .iter()
            .enumerate()
            .map(|(i, _)| match i % 4 {
                0 => ExactRatio::from_signed(0, 7),
                1 => ExactRatio::from_signed(2, 4),
                2 => ExactRatio::from_signed(-3, 7),
                _ => ExactRatio::new((BigInt::from(1_u8) << 150) + 1, 9.into()),
            })
            .collect();
        let actual = DayPlan::hourly_totals(&expected, &causes).unwrap();
        for (k, total) in actual.iter().enumerate() {
            let original: ExactRatio = causes
                .cause
                .iter()
                .zip(&expected)
                .filter(|(_, amount)| !amount.is_zero())
                .map(|(cause, amount)| amount * cause.share((k + 12) % 24).unwrap())
                .sum();
            assert_eq!(
                (total.numer(), total.denom()),
                (original.numer(), original.denom()),
                "mode={mode} hour={k}"
            );
        }
    }
    causes.cause[0].hours.fill(0);
    assert!(DayPlan::hourly_totals(&vec![ExactRatio::ZERO; causes.cause.len()], &causes).is_none());
}

#[test]
fn hourly_cause_share_matches_the_original_exact_reduction() {
    let mut profiles = vec![vec![], vec![0; 24], vec![1; 24], vec![u32::MAX; 24]];
    profiles.push(vec![0, 1, 2, u32::MAX, 17, 17, 240]);
    let mut seed = 42_u32;
    for _ in 0..64 {
        let profile = (0..24)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                seed
            })
            .collect();
        profiles.push(profile);
    }
    for hours in profiles {
        let cause = Cause {
            id: "test".into(),
            category: "test".into(),
            hours,
        };
        let sum: u64 = cause.hours.iter().map(|weight| u64::from(*weight)).sum();
        for hour in 0..=25 {
            let reference = cause.hours.get(hour).and_then(|weight| {
                (sum != 0).then(|| ExactRatio::from_signed(i128::from(*weight), i128::from(sum)))
            });
            let actual = cause.share(hour);
            assert_eq!(actual, reference, "hour={hour} profile={:?}", cause.hours);
            if let (Some(actual), Some(reference)) = (actual, reference) {
                assert_eq!(
                    (actual.numer(), actual.denom()),
                    (reference.numer(), reference.denom())
                );
            }
        }
    }
}

#[test]
fn steady_death_rates_use_age_sex_weight_and_curves() {
    use crate::population::{Sex, Stage};
    let q = |n: i64, d: i64| ExactRatio::from_signed(i128::from(n), i128::from(d));
    let rules = SteadyRules::default();
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    assert_eq!(crate::Rules::load(path).unwrap().steady_deaths, rules);
    let mut invalid = rules.clone();
    invalid.hunger[1][0] = i32::MIN;
    assert!(!invalid.valid());
    let mut missing = rules.clone();
    missing.genetic_ppm.remove("haemophilia");
    assert!(!missing.valid());
    // A weight at its normal weight: one million millionths.
    let weight = 1_000_000_i64;
    let nutrition = crate::weight::WeightRules::default();
    assert_eq!(
        rules.annual_ppm("age", Sex::Man, Stage::Elder, weight, &nutrition, 0, 1000),
        Some(q(15_000, 1))
    );
    assert_eq!(
        steady_daily_millionths(&q(15_000, 1), 10),
        Some(q(30_000, 73))
    );
    assert_eq!(steady_daily_millionths(&q(-1, 1), 10), None);
    assert_eq!(
        rules.annual_ppm(
            "accident",
            Sex::Woman,
            Stage::Child,
            weight,
            &nutrition,
            0,
            1000
        ),
        Some(q(600, 1))
    );
    assert_eq!(
        rules.annual_ppm(
            "homicide",
            Sex::Man,
            Stage::Adult,
            weight,
            &nutrition,
            -100,
            1000
        ),
        Some(q(1200, 1))
    );
    assert_eq!(
        rules.annual_ppm(
            "abandonment",
            Sex::Man,
            Stage::Infant,
            weight,
            &nutrition,
            0,
            500
        ),
        Some(q(3000, 1))
    );
    assert_eq!(
        rules.annual_ppm(
            "starvation",
            Sex::Man,
            Stage::Adult,
            weight,
            &nutrition,
            0,
            1000
        ),
        Some(q(0, 1))
    );
}

#[test]
fn dairy_and_salt_jobs_use_the_authored_risks_in_pools() {
    use crate::population::Sex;
    let q = |numerator: i64, denominator: i64| {
        ExactRatio::from_signed(i128::from(numerator), i128::from(denominator))
    };
    let rules = crate::Rules::load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
    )
    .unwrap();
    let mut farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .clone();
    let original = farm
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    let mut dairy = farm.methods[original].clone();
    dairy.id = "butter_making".into();
    dairy.jobs[0].places = 1;
    farm.methods.push(dairy.clone());
    let mut cheese = dairy.clone();
    cheese.id = "cheese_making".into();
    farm.methods.push(cheese);
    dairy.jobs[0].id = "dairy_maid".into();
    dairy.id = "butter_making".into();
    farm.methods.push(dairy);
    let mut salt = farm.methods[original].clone();
    salt.id = "salt_boiling".into();
    salt.jobs[0].id = "salt_boilers".into();
    salt.jobs[0].places = 2;
    farm.methods.push(salt);
    let mut levels = vec![0; farm.methods.len()];
    levels[original] = 1;
    levels[farm.methods.len() - 4] = 1;
    assert_eq!(
        rules
            .causes
            .work_rate(&farm, &levels, "peasant_labour", Sex::Man)
            .unwrap()
            .0,
        q(10_300, 11)
    );
    levels.fill(0);
    levels[farm.methods.len() - 3] = 1;
    assert_eq!(
        rules
            .causes
            .work_rate(&farm, &levels, "peasant_labour", Sex::Man)
            .unwrap(),
        (q(300, 1), q(600, 1))
    );
    levels.fill(0);
    levels[farm.methods.len() - 2] = 1;
    assert_eq!(
        rules
            .causes
            .work_rate(&farm, &levels, "dairy_maid", Sex::Woman)
            .unwrap(),
        (q(300, 1), q(600, 1))
    );
    levels.fill(0);
    levels[farm.methods.len() - 1] = 1;
    assert_eq!(
        rules
            .causes
            .work_rate(&farm, &levels, "salt_boilers", Sex::Woman)
            .unwrap(),
        (q(500, 1), q(1000, 1))
    );
}

#[test]
fn farm_animal_method_risks_pool_by_their_job_places() {
    use crate::population::Sex;
    let rules = crate::Rules::load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
    )
    .unwrap();
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let mut levels = vec![0; farm.methods.len()];
    for (method, count) in [
        ("mixed_farming", 1),
        ("cattle_herding", 1),
        ("butchering", 1),
        ("milking", 2),
        ("shearing", 1),
    ] {
        levels[farm
            .methods
            .iter()
            .position(|item| item.id == method)
            .unwrap()] = count;
    }
    // Ten crop places and four herding/butchering places at 1000/500, six dairy/shearing places at 300/300.
    assert_eq!(
        rules
            .causes
            .work_rate(farm, &levels, "peasant_labour", Sex::Man)
            .unwrap(),
        (ExactRatio::from(790), ExactRatio::from(1580))
    );
    assert_eq!(
        rules
            .causes
            .work_rate(farm, &levels, "peasant_labour", Sex::Woman)
            .unwrap(),
        (ExactRatio::from(440), ExactRatio::from(880))
    );
}

#[test]
fn material_work_risk_is_authored_and_pooled_by_job_places() {
    use crate::population::Sex;
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let rules = crate::Rules::load(path).unwrap();
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    for (id, men, women) in [
        ("clay_digging", [1000, 2000], [500, 1000]),
        ("stone_gathering", [1000, 2000], [500, 1000]),
        ("quarrying", [2000, 4000], [1000, 2000]),
        ("limestone_quarrying", [2000, 4000], [1000, 2000]),
        ("bog_ore_digging", [1000, 2000], [500, 1000]),
    ] {
        let index = farm
            .methods
            .iter()
            .position(|method| method.id == id)
            .unwrap();
        assert_eq!(farm.methods[index].jobs[0].activity, 4);
        let mut levels = vec![0; farm.methods.len()];
        levels[index] = 1;
        for (sex, expected) in [(Sex::Man, men), (Sex::Woman, women)] {
            let rate = rules
                .causes
                .work_rate(farm, &levels, "peasant_labour", sex)
                .unwrap();
            assert_eq!(
                rate,
                (ExactRatio::from(expected[0]), ExactRatio::from(expected[1]))
            );
        }
    }
    let mut levels = vec![0; farm.methods.len()];
    for id in ["mixed_farming", "quarrying"] {
        levels[farm
            .methods
            .iter()
            .position(|method| method.id == id)
            .unwrap()] = 1;
    }
    assert_eq!(
        rules
            .causes
            .work_rate(farm, &levels, "peasant_labour", Sex::Man)
            .unwrap()
            .0,
        ExactRatio::from(1500)
    );
}

#[test]
fn work_rates_are_authored_by_method_and_pooled_by_places() {
    use crate::population::Sex;
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let rules = crate::Rules::load(path).unwrap();
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let mut levels = vec![0; farm.methods.len()];
    levels[0] = 1;
    levels[1] = 3;
    let men = rules
        .causes
        .work_rate(farm, &levels, "peasant_labour", Sex::Man)
        .unwrap();
    let women = rules
        .causes
        .work_rate(farm, &levels, "peasant_labour", Sex::Woman)
        .unwrap();
    assert_eq!(
        men,
        (
            ExactRatio::from_signed(25_000, 7),
            ExactRatio::from_signed(50_000, 7)
        )
    );
    assert_eq!(women, (ExactRatio::from(500), ExactRatio::from(1000)));
    assert!(
        rules
            .causes
            .work_rate(
                farm,
                &vec![0; farm.methods.len()],
                "peasant_labour",
                Sex::Man
            )
            .is_none()
    );
    assert!(
        rules
            .causes
            .work_rate(farm, &[1], "peasant_labour", Sex::Man)
            .is_none()
    );
    for building in &rules.buildings {
        if building.methods.is_empty() {
            for job in &building.jobs {
                assert!(
                    rules
                        .causes
                        .work_rate(building, &[1], &job.id, Sex::Man)
                        .is_some(),
                    "{} / {}",
                    building.id,
                    job.id
                );
                assert!(
                    rules
                        .causes
                        .work_rate(building, &[1], &job.id, Sex::Woman)
                        .is_some(),
                    "{} / {}",
                    building.id,
                    job.id
                );
            }
        } else {
            for (index, method) in building.methods.iter().enumerate() {
                let mut levels = vec![0; building.methods.len()];
                levels[index] = 1;
                for job in &method.jobs {
                    assert!(
                        rules
                            .causes
                            .work_rate(building, &levels, &job.id, Sex::Man)
                            .is_some(),
                        "{} / {}",
                        method.id,
                        job.id
                    );
                    assert!(
                        rules
                            .causes
                            .work_rate(building, &levels, &job.id, Sex::Woman)
                            .is_some(),
                        "{} / {}",
                        method.id,
                        job.id
                    );
                }
            }
        }
    }
    let source = include_str!("../../../../../assets/game/causes.toml");
    let duplicate = format!(
        "{source}\n[[work_risk]]\nmethod = \"mixed_farming\"\njob = \"peasant_labour\"\ndeath_ppm_year = [1000, 500]\ninjury_ppm_year = [2000, 1000]\n"
    );
    assert!(Causes::parse(&duplicate).is_err());
}

#[test]
fn authored_profiles_sum_to_one_and_preserve_the_specified_shapes() {
    let table = Causes::parse(include_str!("../../../../../assets/game/causes.toml")).unwrap();
    assert_eq!(table.cause.len(), 30);
    assert!(table.cause.iter().any(|cause| cause.id == "scurvy"));
    for cause in &table.cause {
        let sum: ExactRatio = (0..24).map(|h| cause.share(h).unwrap()).sum();
        assert_eq!(sum, ExactRatio::ONE);
    }
    let get = |id: &str| table.cause.iter().find(|c| c.id == id).unwrap();
    let homicide = get("homicide");
    let evening: ExactRatio = (18..24)
        .chain(0..2)
        .map(|h| homicide.share(h).unwrap())
        .sum();
    assert_eq!(evening, ExactRatio::from_signed(3, 5));
    let age = get("age");
    assert_eq!(
        age.share(0).unwrap() / age.share(6).unwrap(),
        ExactRatio::from_signed(4, 3)
    );
    assert_eq!(get("accident").share(5).unwrap(), ExactRatio::ZERO);
}

#[test]
fn invalid_profiles_and_duplicate_causes_are_rejected() {
    let valid = include_str!("../../../../../assets/game/causes.toml");
    assert!(Causes::parse(&valid.replacen("id = \"childbirth\"", "id = \"age\"", 1)).is_err());
    assert!(Causes::parse(&valid.replacen("hours = [12, 12", "hours = [12", 1)).is_err());
}
