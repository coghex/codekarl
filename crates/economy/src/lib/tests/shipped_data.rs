//! Checks on shipped economy rules and authored Ireland starting data.

use super::*;

#[test]
fn ck457_removed_fuel_death_rule_is_refused_on_load() {
    let source = include_str!("../../../../../assets/game/economy.toml");
    let without_old_key = source
        .lines()
        .filter(|line| !line.starts_with("fuel_deaths_pm_year="))
        .collect::<Vec<_>>()
        .join("\n");
    let old = format!("fuel_deaths_pm_year=100\n{without_old_key}");
    let error = toml::from_str::<Rules>(&old).expect_err("removed death rule is rejected");
    assert!(error.to_string().contains("fuel_deaths_pm_year"), "{error}");
}

#[test]
fn ck456_removed_population_rates_are_refused_on_load() {
    let source = include_str!("../../../../../assets/game/economy.toml");
    for key in [
        "births_pm_year",
        "worker_deaths_pm_year",
        "dependent_deaths_pm_year",
    ] {
        let old = source.replacen("[[pop_types]]", &format!("[[pop_types]]\n{key}=1"), 1);
        let error = toml::from_str::<Rules>(&old).expect_err("removed population rate is rejected");
        assert!(error.to_string().contains(key), "{error}");
    }
}

#[test]
fn ck457_removed_population_death_curve_is_refused() {
    let mut rules = fixtures::shipped();
    rules
        .curves
        .insert("deaths_hunger".into(), vec![[0, 1000], [1000, 1000]]);
    let error = rules
        .validate("fixture")
        .expect_err("removed death curve is refused");
    assert_eq!(error.entry, "curves.deaths_hunger");
}

#[test]
fn ck456_delivery_modifier_curves_are_required_on_load() {
    for name in [
        "births_food",
        "births_crowding",
        "births_satisfaction",
        "births_literacy",
    ] {
        let mut rules = fixtures::shipped();
        rules.curves.remove(name);
        let error = rules.validate("fixture").unwrap_err();
        assert_eq!(error.entry, format!("curves.{name}"));
    }
}

#[test]
fn saved_death_plan_is_refused_when_cause_profiles_change() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.causes =
        deaths::Causes::parse(include_str!("../../../../../assets/game/causes.toml")).unwrap();
    let mut expected = vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.causes.cause.len()];
    expected[0] = ck_sim::exact_ratio::ExactRatio::from(1_000_000);
    let plan =
        deaths::DayPlan::new(deaths::Ledger::new(expected.len()), expected, &rules.causes).unwrap();
    state.places[0].pops[0].death_plans.cells[0] = Some(plan);
    assert!(validate_death_plans(&rules, &state).is_ok());
    rules.causes.cause[0].hours[0] += 1;
    assert!(validate_death_plans(&rules, &state).is_err());
}

#[test]
fn shipped_cultures_resolve_in_registry() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Rules::load(root.join("game/economy.toml")).unwrap();
    let starts = ScenarioEconomy::load(root.join("scenarios/ireland-768/economy.toml")).unwrap();
    assert_eq!(
        starts.places["mayo"].clergy_culture.as_deref(),
        Some("northumbrian")
    );
    for place in starts.places.values() {
        for id in [place.culture.as_deref(), place.clergy_culture.as_deref()]
            .into_iter()
            .flatten()
        {
            assert!(rules.peoples.culture(id).is_some(), "unknown culture {id}");
        }
        for id in place
            .peasant_cultures_pm
            .iter()
            .flat_map(|shares| shares.keys())
        {
            assert!(rules.peoples.culture(id).is_some(), "unknown culture {id}");
        }
    }
}

#[test]
fn shipped_economy_and_ireland_start_data_are_strictly_valid() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Rules::load(root.join("game/economy.toml")).unwrap();
    let starts = ScenarioEconomy::load(root.join("scenarios/ireland-768/economy.toml")).unwrap();
    assert_eq!(starts.places.len(), 123);
    assert!(starts.places.values().all(|place| {
        place.culture.is_some()
            && place.religion.as_deref() == Some("christianity")
            && place.clergy_religion.as_deref() == Some("christianity")
    }));
    // CK-518 r27 §4.2 adds cured fish and salted meat, CK-724 tallow, CK-739 manure, CK-802 bone and
    // sheepskins, CK-820 soap, CK-812 flax, woollen cloth and leather, CK-875 night soil, CK-877 oatmeal, barley flour and husks, and
    // CK-887 hay.
    assert_eq!(rules.goods.len(), 70);
    assert_eq!(rules.pop_types.len(), 4);
    assert_eq!(
        rules.curves.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "births_crowding",
            "births_food",
            "births_literacy",
            "births_satisfaction"
        ]
    );
    assert_eq!(
        rules.seasons["vegetables"],
        [45, 45, 40, 35, 0, 0, 170, 190, 190, 180, 55, 50]
    );
    assert_eq!(rules.seasons["vegetables"].iter().sum::<u16>(), 1000);
    assert_eq!(
        rules.seasons["herd_births"],
        [34, 34, 233, 234, 233, 34, 33, 33, 33, 33, 33, 33]
    );
    assert_eq!(rules.seasons["mead"], rules.seasons["ale"]);
    assert_eq!(rules.seasons["beeswax"], rules.seasons["honey"]);
    assert_eq!(
        starts.places["clonmacnoise"].culture.as_deref(),
        Some("mide_brega")
    );
    assert_eq!(
        starts.places["clonmacnoise"].peasant_cultures_pm,
        Some(BTreeMap::from([
            ("connachta".to_owned(), 500),
            ("mide_brega".to_owned(), 500),
        ]))
    );
    assert_eq!(starts.places["mayo"].culture.as_deref(), Some("connachta"));
    assert_eq!(
        starts.places["mayo"].clergy_culture.as_deref(),
        Some("northumbrian")
    );
    assert_eq!(starts.places["skellig_michael"].levels, Some([0, 2, 1]));
    assert_eq!(starts.places["skellig_michael"].peasants, Some(0));
    // CK-370: twelve monks (an abbot and the traditional twelve), so that its slot of eleven fits with a head spare.
    assert_eq!(starts.places["skellig_michael"].clergy, Some(12));
    assert_eq!(starts.places["skellig_michael"].labourers, Some(10));
    // CK-370: Clogher gains a small church beside the royal hillfort: ten monks and ten labourers, levels farm 30, monastery 1, storehouse 2.
    assert_eq!(starts.places["clogher"].clergy, Some(10));
    assert_eq!(starts.places["clogher"].labourers, Some(10));
    assert_eq!(starts.places["clogher"].levels, Some([30, 1, 2]));
    // CK-498: two levels of its farm's woodcutting moved to a lumber camp; the farm is written in units.
    assert_eq!(starts.places["clogher"].lumber_camps.len(), 1);
    assert_eq!(starts.places["inisfallen"].levels, Some([0, 2, 1]));
    assert_eq!(starts.places["inisfallen"].peasants, Some(0));
    assert_eq!(starts.places["inishmurray"].levels, Some([3, 2, 1]));
    assert_eq!(starts.places["inishmurray"].peasants, Some(50));
    assert_eq!(starts.places["inishmurray"].clergy, Some(10));
    assert_eq!(starts.places["inishmurray"].labourers, Some(10));
    for (id, share) in [("killala", 150), ("cong", 150), ("tory", 100)] {
        assert_eq!(starts.places[id].pagan_share_pm, Some(share));
    }
}

#[test]
fn good_tags_are_optional_ordered_and_validated_as_open_lowercase_keys() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let source = fs::read_to_string(&path).unwrap();
    let tagged_source = source.replacen(
        "tags=[\"food\", \"animal_feed\"]\n",
        "tags=[\"food\", \"animal_feed\", \"grain\"]\n",
        1,
    );
    let mut rules: Rules = toml::from_str(&tagged_source).unwrap();
    rules.peoples = Rules::load(&path).unwrap().peoples;
    rules.validate("fixture/economy.toml").unwrap();
    assert_eq!(rules.goods[0].tags, ["food", "animal_feed", "grain"]);
    assert!(
        rules
            .goods
            .iter()
            .find(|good| good.id == "herbs")
            .unwrap()
            .tags
            .is_empty()
    );

    for (tags, tag, problem) in [
        (
            "[\"Food\"]",
            "Food",
            "tag \"Food\" is not a lower-case key of at most 24 characters",
        ),
        (
            "[\"9lives\"]",
            "9lives",
            "tag \"9lives\" is not a lower-case key of at most 24 characters",
        ),
        (
            "[\"\"]",
            "",
            "tag \"\" is not a lower-case key of at most 24 characters",
        ),
        (
            "[\"abcdefghijklmnopqrstuvwxy\"]",
            "abcdefghijklmnopqrstuvwxy",
            "tag \"abcdefghijklmnopqrstuvwxy\" is not a lower-case key of at most 24 characters",
        ),
        (
            "[\"food\", \"food\"]",
            "food",
            "tag \"food\" is listed twice",
        ),
    ] {
        let invalid_source = source.replacen("tags=[\"food\"]\n", &format!("tags={tags}\n"), 1);
        let mut invalid: Rules = toml::from_str(&invalid_source).unwrap();
        invalid.peoples = rules.peoples.clone();
        let error = invalid.validate("fixture/economy.toml").unwrap_err();
        assert_eq!(error.entry, "goods.barley.tags");
        assert_eq!(error.problem, problem, "invalid tag {tag:?}");
    }
}

#[test]
fn supplies_belong_to_a_tag_and_may_be_none() {
    let mut rules = tiny_rules();
    rules.goods[0].supplies.insert("fabric".to_owned(), 0);
    let error = rules.validate("fixture").unwrap_err();
    assert_eq!(error.entry, "goods.food.supplies.fabric");
    assert!(error.problem.contains("not among"));
    // A good of a class that supplies none of it (CK-495: brushwood of the raw-wood class) is valid.
    rules.goods[0].tags.push("fabric".to_owned());
    rules.validate("fixture").unwrap();
    assert_eq!(rules.goods[0].category_supplied("fabric", 7), 0);
}

/// Steps the production fixture from 1 January 768 with and without the fabric labels, through the last of these days, and
/// compares the two at the end.
fn compare_production_without_fabric_labels(days: impl Iterator<Item = Date>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let mut rules = Rules::load(path).unwrap();
    flatten_pasture(&mut rules);
    let mut unlabelled = rules.clone();
    // Vehicles are built from the fabric category.
    unlabelled.vehicles.clear();
    for good in &mut unlabelled.goods {
        good.tags.retain(|tag| tag != "fabric");
        good.supplies.remove("fabric");
    }
    let mut left = shipped_production_fixture(&rules);
    left.places[0].price_drift_carries = vec![0; rules.goods.len()];
    left.places[0].prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    for pop in &mut left.places[0].pops {
        pop.workers = 100;
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    prepare_test_people(&mut left.places[0]);
    let mut right = left.clone();
    let mut produced = [0_u64; 2];
    for date in days {
        for (total, rules, state) in [(0, &rules, &mut left), (1, &unlabelled, &mut right)] {
            let ledger = run_daily_economy(rules, state, date).unwrap();
            produced[total] += ledger.produced.iter().sum::<u64>();
        }
    }
    assert!(produced.iter().all(|units| *units > 0));
    assert_eq!(left, right);
}

fn days_of_768(months: std::ops::RangeInclusive<u8>) -> impl Iterator<Item = Date> {
    months.flat_map(|month| {
        (1..=days_in_month(768, month).unwrap()).map(move |day| Date {
            year: 768,
            month,
            day,
            hour: 12,
        })
    })
}

/// CK-676: January and the payday that closes it.
#[test]
fn category_labels_do_not_change_a_month_of_production() {
    compare_production_without_fabric_labels(days_of_768(1..=2).take(32));
}

#[test]
#[ignore = "year-scale: steps a fixture year twice; it runs only in the methods.year group, and only when the owner asks for it"]
fn category_labels_do_not_change_production() {
    compare_production_without_fabric_labels(days_of_768(1..=12));
}

#[test]
fn shipped_goods_can_supply_several_input_and_diet_classes() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let rules = Rules::load(path).unwrap();
    for (id, expected) in [
        ("hardwood", &["wood", "fuel", "container"][..]),
        ("cow_milk", &["milk", "dairy"][..]),
        ("sheep_milk", &["milk", "dairy"][..]),
        ("hemp", &["cordage"][..]),
        ("linen", &["cordage"][..]),
        ("white_fish", &["fish"][..]),
        ("oily_fish", &["fish"][..]),
        ("salmon", &["fish"][..]),
        ("eels", &["fish"][..]),
        ("freshwater_fish", &["fish"][..]),
        ("shellfish", &["fish"][..]),
    ] {
        let good = rules.goods.iter().find(|good| good.id == id).unwrap();
        for class in expected {
            assert_eq!(good.supplies.get(*class), Some(&1_000), "{id}: {class}");
        }
    }
    let peat = rules.goods.iter().find(|good| good.id == "peat").unwrap();
    assert_eq!(peat.supplies.get("fuel"), Some(&700));
    assert!(
        !rules
            .goods
            .iter()
            .find(|good| good.id == "hardwood")
            .unwrap()
            .supplies
            .contains_key("tools")
    );
}

#[test]
fn shipped_goods_have_the_owner_approved_tags() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let rules = Rules::load(path).unwrap();
    // CK-518 r27 §4.2 distinguishes fresh and preserved food classes.
    let expected: BTreeMap<&str, &[&str]> = BTreeMap::from([
        ("oats", &["food", "animal_feed"][..]),
        ("barley", &["food"][..]),
        ("oatmeal", &["food", "flour"][..]),
        ("barley_flour", &["food", "flour"][..]),
        ("husks", &["husks", "animal_feed"][..]),
        ("peas_beans", &["food"][..]),
        ("vegetables", &["food"][..]),
        ("apples", &["food"][..]),
        ("cow_milk", &["food", "milk", "dairy"][..]),
        ("sheep_milk", &["food", "milk", "dairy"][..]),
        ("beef", &["food", "fresh_meat", "meat"][..]),
        ("pork", &["food", "fresh_meat", "meat"][..]),
        ("mutton", &["food", "fresh_meat", "meat"][..]),
        ("white_fish", &["food", "fish", "fresh_fish"][..]),
        ("oily_fish", &["food", "fish", "fresh_fish"][..]),
        ("salmon", &["food", "fish", "fresh_fish"][..]),
        ("eels", &["food", "fish", "fresh_fish"][..]),
        ("freshwater_fish", &["food", "fish", "fresh_fish"][..]),
        ("cured_fish", &["food", "fish"][..]),
        ("salted_meat", &["food", "meat"][..]),
        ("shellfish", &["food", "fish"][..]),
        ("seaweed", &["food"][..]),
        ("bird_game", &["food", "meat"][..]),
        ("seabird_eggs", &["food"][..]),
        ("ale", &["food"][..]),
        ("mead", &["food"][..]),
        ("wine", &["food"][..]),
        ("honey", &["food"][..]),
        ("woollen_cloth", &["clothing"][..]),
        ("leather", &["clothing"][..]),
        ("hides", &["fabric"][..]),
        ("bone", &["handle"][..]),
        ("linen", &["clothing", "fabric", "cordage"][..]),
        ("hemp", &["fabric", "cordage"][..]),
        (
            "hardwood",
            &["wood", "fuel", "roundwood", "container", "handle"][..],
        ),
        ("peat", &["fuel"][..]),
        ("brushwood", &["wood", "fuel"][..]),
        ("straw", &["straw", "animal_feed"][..]),
        ("hay", &["animal_feed"][..]),
        ("hewn_timber_hard", &["timber"][..]),
        ("cattle", &["herd"][..]),
        ("pigs", &["herd"][..]),
        ("sheep", &["herd"][..]),
        ("horses", &["herd"][..]),
        ("butter", &["food", "dairy"][..]),
        ("buttermilk", &["food", "dairy"][..]),
        ("cow_cheese", &["food", "dairy"][..]),
        ("sheep_cheese", &["food", "dairy"][..]),
        ("sea_salt", &["salt"][..]),
        ("clay", &["clay"][..]),
        ("stone", &["stone"][..]),
        ("quarry_stone", &["stone", "freestone"][..]),
        ("limestone", &["stone", "freestone", "lime_source"][..]),
        ("bog_ore", &["iron_ore"][..]),
        ("shells", &["lime_source"][..]),
        ("iron_tools", &["tools"][..]),
        ("tallow", &["fuel", "light"][..]),
        ("soap", &["washing"][..]),
        ("beeswax", &["light"][..]),
        ("manure", &["fuel", "fertilizer"][..]),
        ("night_soil", &["fertilizer"][..]),
    ]);
    for good in &rules.goods {
        let expected_tags = expected.get(good.id.as_str()).copied().unwrap_or_default();
        assert_eq!(
            good.tags.iter().map(String::as_str).collect::<Vec<_>>(),
            expected_tags,
            "goods.{}.tags",
            good.id
        );
    }
}

#[test]
fn shipped_ticking_rate_matrix_matches_owner_signoff() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Rules::load(root.join("game/economy.toml")).unwrap();
    assert_eq!(
        rules.ticking_rates_million["herbs"],
        BTreeMap::from([
            ("clergy".to_owned(), 6_000),
            ("labourer".to_owned(), 2_000),
            ("noble".to_owned(), 2_000),
            ("peasant".to_owned(), 1_000),
        ])
    );
    assert_eq!(
        rules.ticking_rates_million["light"],
        BTreeMap::from([
            ("clergy".to_owned(), 8_000),
            ("labourer".to_owned(), 0),
            ("noble".to_owned(), 8_000),
            ("peasant".to_owned(), 0),
        ])
    );
    assert_eq!(
        rules.ticking_rates_million["washing"],
        BTreeMap::from([
            ("clergy".to_owned(), 5_500),
            ("labourer".to_owned(), 0),
            ("noble".to_owned(), 5_500),
            ("peasant".to_owned(), 0),
        ])
    );
    assert_eq!(rules.ticking_rates_million.len(), 3);
    let beeswax = rules
        .goods
        .iter()
        .find(|good| good.id == "beeswax")
        .unwrap();
    assert_eq!(beeswax.niceties_centi, 500);
    assert_eq!(beeswax.category_supplied("light", 1), 5000);
}

#[test]
fn shipped_starting_needs_match_owner_ruling() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Rules::load(root.join("game/economy.toml")).unwrap();
    for kind in ["peasant", "labourer", "clergy"] {
        assert_eq!(rules.starting_needs_pm[kind], [1000, 0, 0], "{kind}");
    }
    assert_eq!(rules.starting_needs_pm["noble"], [1000, 700, 300]);
}

#[test]
fn shipped_religious_houses_are_marked_as_church_buildings() {
    let rules = shipped_rules();
    let church = rules
        .buildings
        .iter()
        .filter(|building| building.church)
        .map(|building| building.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(church, ["monastery", "nunnery"]);
}

#[test]
fn validation_names_the_file_entry_and_each_invalid_value() {
    let mut rules = tiny_rules();
    rules
        .diet_profiles
        .get_mut("peasant")
        .unwrap()
        .insert("food".to_owned(), 999);
    let error = rules.validate("fixture/economy.toml").unwrap_err();
    assert_eq!(error.file, "fixture/economy.toml");
    assert_eq!(error.entry, "diet_profiles.peasant");
    assert!(error.problem.contains("sum to 1000"));

    let mut rules = tiny_rules();
    rules
        .suitability
        .get_mut("pasture")
        .unwrap()
        .insert("food".to_owned(), 1001);
    let error = rules.validate("fixture/economy.toml").unwrap_err();
    assert_eq!(error.entry, "suitability.pasture.food");
    assert!(error.problem.contains("0..=1000"));

    let mut rules = tiny_rules();
    rules.buildings[0].methods[0]
        .annual_output
        .insert("missing".to_owned(), 1);
    let error = rules.validate("fixture/economy.toml").unwrap_err();
    assert_eq!(
        error.entry,
        "buildings[0].methods.mixed.annual_output.missing"
    );
    assert_eq!(error.problem, "unknown good");

    let mut rules = tiny_rules();
    rules.buildings[0].recruit_range_m = None;
    let error = rules.validate("fixture/economy.toml").unwrap_err();
    assert_eq!(error.entry, "buildings.farm.recruit_range_m");
    assert!(error.problem.contains("missing"));
}

#[test]
fn starting_needs_are_required_and_validated_by_population_type() {
    let mut rules = tiny_rules();
    rules.starting_needs_pm.remove("peasant");
    let error = rules.validate("fixture/economy.toml").unwrap_err();
    assert_eq!(error.entry, "starting_needs_pm.peasant");
    assert!(error.problem.contains("missing"));

    let mut rules = tiny_rules();
    rules
        .starting_needs_pm
        .insert("peasant".to_owned(), [1001, 0, 0]);
    let error = rules.validate("fixture/economy.toml").unwrap_err();
    assert_eq!(error.entry, "starting_needs_pm.peasant");
    assert!(error.problem.contains("0..=1000"));
}

#[test]
fn ck877_querns_come_last_in_four_kinds_of_building_and_take_no_iron() {
    let rules = shipped_rules();
    for (kind, pops, sexes) in [
        ("farm", &["peasant", "labourer"][..], None),
        ("monastery", &["clergy", "labourer"][..], Some((0, 1000))),
        ("nunnery", &["clergy", "labourer"][..], Some((1000, 0))),
        ("demesne", &["labourer"][..], None),
    ] {
        let mut kinds = rules.buildings.iter();
        let building = kinds.find(|item| item.id == kind).unwrap();
        let method = building.methods.last().unwrap();
        assert_eq!((method.id.as_str(), method.size_units), ("hand_milling", 1));
        assert_eq!(method.worker_tools_milli, 0);
        let [job] = &method.jobs[..] else {
            panic!("{kind} has other jobs than the miller");
        };
        assert_eq!(
            (job.places, job.wage_weight_pm, job.manager),
            (1, 1300, false)
        );
        assert_eq!(job.pop_types, pops, "{kind}");
        let held = job.sex_max.as_ref().map(|share| (share.women, share.men));
        assert_eq!(held, sexes, "{kind}");
        // Every other method wears what it did.
        let mut others = building.methods.iter().rev().skip(1);
        assert!(others.all(|item| item.worker_tools_milli == 100));
    }
}

#[test]
fn shipped_job_tables_and_made_by_references_load() {
    let mut rules = shipped_rules();
    let demesne = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let method = &demesne.methods[0];
    assert_eq!(
        method
            .jobs
            .iter()
            .map(|j| j.id.as_str())
            .collect::<Vec<_>>(),
        ["steward", "field_hands"]
    );
    let milking = demesne
        .methods
        .iter()
        .find(|method| method.id == "milking")
        .unwrap();
    assert_eq!(milking.producer.as_deref(), Some("milkers"));
    assert!(
        milking
            .recipes
            .iter()
            .any(|recipe| recipe.outputs_milli.contains_key("cow_milk"))
    );
    assert_eq!(
        rules
            .buildings
            .iter()
            .find(|b| b.id == "storehouse")
            .unwrap()
            .jobs[0]
            .id,
        "keepers"
    );
    let method = &mut rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "demesne")
        .unwrap()
        .methods[0];
    method.made_by.insert("oats".into(), "missing".into());
    assert!(rules.validate("test").is_err());
}
