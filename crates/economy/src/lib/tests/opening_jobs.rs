//! Tests for opening jobs.

use super::*;

#[test]
fn shipped_building_recruitment_ranges_match_slice_contract() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Rules::load(root.join("game/economy.toml")).unwrap();
    let range = |id: &str| {
        rules
            .buildings
            .iter()
            .find(|building| building.id == id)
            .unwrap()
            .recruit_range_m
    };
    assert_eq!(range("farm"), Some(30_000));
    assert_eq!(range("monastery"), Some(100_000));
    assert_eq!(range("nunnery"), Some(100_000));
    assert_eq!(range("storehouse"), Some(0));
}

#[test]
fn job_sex_rules_validate_both_caps_and_target() {
    let mut rules = tiny_rules();
    let job = &mut rules.buildings[0].methods[0].jobs[0];
    job.sex_target = Some(SexShares {
        women: 200,
        men: 700,
    });
    assert!(rules.validate("test").is_err());
    let job = &mut rules.buildings[0].methods[0].jobs[0];
    job.sex_target = Some(SexShares {
        women: 200,
        men: 800,
    });
    job.sex_max = Some(SexShares {
        women: 1001,
        men: 1000,
    });
    assert!(rules.validate("test").is_err());
}

#[test]
fn employment_sex_counts_round_trip() {
    let item = Employment {
        jobs: BTreeMap::from([("field_hands".to_owned(), 3)]),
        workers: 3,
        sex_jobs: BTreeMap::from([("field_hands".to_owned(), SexCounts { women: 1, men: 2 })]),
        labour: BTreeMap::new(),
    };
    let mut bytes = Vec::new();
    encode_employment(std::slice::from_ref(&item), &mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    assert_eq!(decode_employment(&mut input).unwrap(), vec![item]);
}

#[test]
fn employment_changes_keep_job_and_sex_totals_together() {
    let mut entry = Employment::default();
    assert!(entry.add_sex_job("field_hands", population::Sex::Man, 2));
    assert!(entry.add_sex_job("field_hands", population::Sex::Woman, 1));
    assert_eq!(entry.jobs["field_hands"], 3);
    assert_eq!(
        entry.sex_jobs["field_hands"],
        SexCounts { women: 1, men: 2 }
    );
    assert!(!entry.remove_sex_job("field_hands", population::Sex::Woman, 2));
    assert_eq!(entry.workers, 3);
    assert!(entry.remove_sex_job("field_hands", population::Sex::Man, 2));
    assert_eq!(entry.workers, 1);
    assert_eq!(entry.jobs["field_hands"], 1);
    assert!(entry.sex_totals_valid());
    entry.sex_jobs.get_mut("field_hands").unwrap().men = 2;
    assert!(!entry.sex_totals_valid());
}

#[test]
fn shipped_sex_rules_cover_each_targeted_job() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let rules = Rules::load(path).unwrap();
    let expected = [
        ("milkers", (1000, 0), None),
        ("field_hands", (0, 1000), Some((100, 1000))),
        ("fishers", (100, 900), Some((100, 1000))),
        ("herder", (0, 1000), Some((500, 1000))),
        ("butcher", (0, 1000), Some((100, 1000))),
        ("monks", (0, 1000), Some((0, 1000))),
        ("prior", (0, 1000), Some((0, 1000))),
    ];
    for (id, target, max) in expected {
        let jobs: Vec<_> = rules
            .buildings
            .iter()
            .flat_map(|b| b.methods.iter())
            .flat_map(|m| m.jobs.iter())
            .filter(|j| j.id == id)
            .collect();
        assert!(!jobs.is_empty(), "missing {id}");
        for job in jobs {
            assert_eq!(
                job.sex_target.as_ref().map(|s| (s.women, s.men)),
                Some(target),
                "{id}"
            );
            assert_eq!(job.sex_max.as_ref().map(|s| (s.women, s.men)), max, "{id}");
        }
    }
}
