//! Shipped rules and Ireland noble starting data.

use super::*;

// ---------------------------------------------------------------- the shipped rules

#[test]
fn shipped_population_minimum_wage_rates() {
    let rules = rules();
    for (id, expected) in [
        ("peasant", 250),
        ("labourer", 500),
        ("clergy", 0),
        ("noble", 3000),
    ] {
        assert_eq!(
            rules
                .pop_types
                .iter()
                .find(|pop| pop.id == id)
                .unwrap()
                .min_wage_pm,
            expected
        );
    }
}

#[test]
fn the_noble_pop_type_loads_at_exactly_the_approved_values() {
    let rules = rules();
    let noble = rules
        .pop_types
        .iter()
        .find(|pop| pop.id == "noble")
        .expect("the noble pop type");
    assert_eq!(noble.dependent_pm, 400);
    // The former worker birth and aggregate death rates are replaced by the joint model.
    assert_eq!(rules.birth_rules.base_pm_year["noble"], 146);
    assert!(rules.steady_deaths.valid());
    assert_eq!(noble.necessities_expectation_pm, 1000);
    assert_eq!(noble.niceties_expectation_pm, 700);
    assert_eq!(noble.luxuries_expectation_pm, 300);
    assert_eq!(rules.starting_needs_pm["noble"], [1000, 700, 300]);
    assert_eq!(
        rules.diet_profiles["noble"],
        BTreeMap::from([
            ("oats".to_owned(), 250),
            ("barley".to_owned(), 100),
            ("dairy".to_owned(), 250),
            // CK-518 r27 §4.4 combines direct meat entries in one class.
            ("meat".to_owned(), 270),
            ("peas_beans".to_owned(), 40),
            ("vegetables".to_owned(), 40),
            ("fish".to_owned(), 50),
        ])
    );
    assert_eq!(
        rules.comfort_profiles["noble"]["niceties"],
        BTreeMap::from([
            ("light".to_owned(), 12),
            ("washing".to_owned(), 11),
            ("ale".to_owned(), 577),
            ("mead".to_owned(), 200),
            ("honey".to_owned(), 100),
            ("apples".to_owned(), 100),
        ])
    );
    assert_eq!(
        rules.comfort_profiles["noble"]["luxuries"],
        BTreeMap::from([
            ("mead".to_owned(), 600),
            ("honey".to_owned(), 200),
            ("apples".to_owned(), 200),
        ])
    );
    assert_eq!(rules.ticking_rates_million["herbs"]["noble"], 2000);
    assert_eq!(rules.ticking_rates_million["light"]["noble"], 8000);
}

#[test]
fn the_demesne_loads_crop_and_animal_methods_at_the_approved_values() {
    let rules = rules();
    let demesne = building(&rules, "demesne");
    assert_eq!(ordinary_places_per_level(demesne), 4);
    assert_eq!(demesne.land_per_level, 2);
    assert_eq!(demesne.methods[0].jobs[0].id, "steward");
    assert_eq!(demesne.penalty_pm, 500);
    assert_eq!(demesne.labour_share_pm, 400);
    assert_eq!(demesne.recruit_range_m, Some(30_000));
    assert_eq!(rules.footprint_m2_per_unit["demesne"], 800);
    assert_eq!(rules.housing_milli_per_unit["demesne"], 7400);
    assert_eq!(rules.housing_class["demesne"], "basic");
    // CK-518 r27 §4.5 adds fish curing and meat salting, CK-809 the boiling of bones, CK-812 weaving and tanning,
    // CK-877 hand milling.
    assert_eq!(demesne.methods.len(), 25);
    let method = &demesne.methods[0];
    assert_eq!(method.id, "demesne_farming");
    assert_eq!(method.resource, "usable_land");
    assert_eq!(method.suitability, "crops");
    assert_eq!(
        method.annual_output,
        BTreeMap::from(
            [
                ("oats", 900),
                ("barley", 240),
                ("peas_beans", 18),
                ("vegetables", 60),
                ("apples", 60),
            ]
            .map(|(id, units)| (id.to_owned(), units))
        )
    );
    assert_eq!(
        method.score_share_pm,
        BTreeMap::from(
            [
                ("oats", 700),
                ("barley", 180),
                ("peas_beans", 40),
                ("vegetables", 40),
                ("apples", 40),
            ]
            .map(|(id, share)| (id.to_owned(), share))
        )
    );

    assert_eq!(
        building(&rules, "monastery").methods[0]
            .jobs
            .iter()
            .map(|job| u64::from(job.places))
            .sum::<u64>(),
        6
    );
    assert_eq!(building(&rules, "monastery").penalty_pm, 500);
    assert_eq!(building(&rules, "monastery").labour_share_pm, 400);
}

#[test]
fn a_job_must_name_a_known_population_type() {
    let mut rules = rules();
    let index = rules
        .buildings
        .iter()
        .position(|item| item.id == "demesne")
        .unwrap();
    rules.buildings[index].methods[0].jobs[0].pop_types = vec!["ghost".to_owned()];
    let error = rules.validate("fixture/economy.toml").unwrap_err();
    assert_eq!(error.entry, format!("buildings[{index}].jobs.steward"));
    assert_eq!(
        error.problem,
        "job needs positive places and wage weight and known eligible types"
    );
}

#[test]
fn ck818_a_job_names_no_kind_twice() {
    let mut rules = rules();
    let job = |rules: &mut Rules, kinds: [&str; 2]| {
        let demesne = rules.buildings.iter_mut().find(|item| item.id == "demesne");
        demesne.unwrap().methods[0].jobs[0].pop_types = kinds.map(str::to_owned).to_vec();
    };
    job(&mut rules, ["labourer", "noble"]);
    rules.validate("fixture/economy.toml").unwrap();
    job(&mut rules, ["labourer", "labourer"]);
    let error = rules.validate("fixture/economy.toml").unwrap_err();
    assert!(error.entry.ends_with(".jobs.steward"));
}

#[test]
fn ck818_monks_and_nuns_may_do_the_labourers_work_of_their_house() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let mut mixed = BTreeMap::new();
    for house in ["monastery", "nunnery"] {
        for method in &building(&rules, house).methods {
            for job in &method.jobs {
                if ["prior", "abbess"].contains(&job.id.as_str()) {
                    assert_eq!(job.pop_types, ["clergy"], "{house} {}", job.id);
                } else if ["monks", "nuns", "miller"].contains(&job.id.as_str()) {
                    assert_eq!(job.pop_types, ["clergy", "labourer"], "{house} {}", job.id);
                } else {
                    assert_eq!(job.pop_types, ["labourer", "clergy"], "{house} {}", job.id);
                    *mixed.entry(house).or_insert(0) += 1;
                }
            }
        }
    }
    // CK-809 adds the boiling of bones to each, CK-812 weaving and tanning.
    assert_eq!(mixed, BTreeMap::from([("monastery", 20), ("nunnery", 12)]));
}

#[test]
fn ck821_farms_and_workshops_name_who_works_there_after_whom() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    for kind in &rules.buildings {
        for job in kind.methods.iter().flat_map(|method| &method.jobs) {
            let expected: &[&str] = match kind.id.as_str() {
                "farm" => &["peasant", "labourer"],
                id if is_workshop_or_camp(id) => &["labourer", "clergy"],
                "demesne" if job.manager => &["noble", "labourer"],
                "demesne" => &["labourer"],
                _ => continue,
            };
            assert_eq!(job.pop_types, expected, "{} {}", kind.id, job.id);
        }
    }
}

// ---------------------------------------------------------------- the 768 start data

#[test]
fn the_shipped_768_start_data_holds_34_noble_houses() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Rules::load(root.join("game/economy.toml")).unwrap();
    let data = ScenarioEconomy::load(root.join("scenarios/ireland-768/economy.toml")).unwrap();
    data.validate_cultures(&rules.peoples, "economy.toml")
        .unwrap();
    // CK-370 added Carraig Aille (20 nobles, one level, ten labourers) to the 33 houses of the P1 start.
    assert_eq!(data.nobles.len(), 34);
    assert_eq!(
        data.nobles.values().map(|noble| noble.people).sum::<u64>(),
        1200
    );
    assert_eq!(
        data.nobles
            .values()
            .map(|noble| u64::from(noble.demesne_levels))
            .sum::<u64>(),
        60
    );
    for (id, noble) in &data.nobles {
        assert!(
            data.places.contains_key(id),
            "{id} is a place with an economy entry"
        );
        assert_eq!(noble.religion, "christianity", "{id}");
        assert!(
            [20, 40, 80, 120].contains(&noble.people),
            "{id}: {}",
            noble.people
        );
        assert_eq!(
            u64::from(noble.demesne_levels),
            noble.people / 20,
            "{id}: one level per 20 nobles"
        );
    }
    // Dún Sobhairce stands in for Dál Riata: a dal_riatan house in an ulaid place.
    let dunseverick = &data.nobles["dunseverick"];
    assert_eq!(dunseverick.culture, "dal_riatan");
    assert_eq!(data.places["dunseverick"].culture.as_deref(), Some("ulaid"));
    let carraig = &data.nobles["carraig_aille"];
    assert_eq!(
        (
            carraig.culture.as_str(),
            carraig.people,
            carraig.demesne_levels
        ),
        ("mumu", 20, 1)
    );
    let armagh = &data.nobles["armagh"];
    assert_eq!(
        (
            armagh.culture.as_str(),
            armagh.people,
            armagh.demesne_levels
        ),
        ("airgialla", 20, 1)
    );
    let ailech = &data.nobles["ailech"];
    assert_eq!(
        (
            ailech.culture.as_str(),
            ailech.people,
            ailech.demesne_levels
        ),
        ("northern_ui_neill", 80, 4)
    );
}

#[test]
fn every_building_with_a_method_has_a_pay_share() {
    for building in rules()
        .buildings
        .iter()
        .filter(|kind| !kind.methods.is_empty())
    {
        assert!(
            (1..500).contains(&building.labour_share_pm),
            "{}",
            building.id
        );
    }
}
