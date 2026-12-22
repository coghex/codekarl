//! Status profile inheritance, exact components and value tests.

use super::{BTreeMap, Component, F, Profile, ProfileComponent, Snapshot, value};

#[test]
fn required_full_amounts_are_checked_after_inheritance() {
    let mut profile = Profile {
        components: vec![ProfileComponent {
            kind: "cattle".into(),
            share: 1000,
        }],
        full: BTreeMap::from([
            ("noble".into(), BTreeMap::from([("cattle".into(), [8, 1])])),
            (
                "peasant".into(),
                BTreeMap::from([("cattle".into(), [0, 1])]),
            ),
        ]),
        sources: Vec::new(),
    };
    assert!(profile.validate("gaelic").is_ok());
    profile.full.get_mut("noble").unwrap().clear();
    assert!(
        profile
            .validate_full("gaelic")
            .unwrap_err()
            .contains("gaelic.noble.cattle")
    );
    profile
        .full
        .get_mut("noble")
        .unwrap()
        .insert("cattle".into(), [-1, 1]);
    assert!(
        profile
            .validate("gaelic")
            .unwrap_err()
            .contains("gaelic.noble.cattle")
    );
}

#[test]
fn invalid_profile_and_wanted_rules_name_the_offending_entry() {
    let rules = crate::fixtures::shipped();
    let mut invalid = rules.clone();
    invalid.status_profile.get_mut("gaelic").unwrap().components[0].share = 399;
    assert!(
        invalid
            .validate("economy.toml")
            .unwrap_err()
            .to_string()
            .contains("status_profile.gaelic")
    );
    let mut invalid = rules.clone();
    invalid.status_profile.get_mut("gaelic").unwrap().components[0].kind = "sheep".into();
    assert!(
        invalid
            .validate("economy.toml")
            .unwrap_err()
            .to_string()
            .contains("status_profile.gaelic.sheep")
    );
    let mut invalid = rules;
    invalid
        .status_wanted
        .insert("gaelic".into(), BTreeMap::from([("noble".into(), -1)]));
    assert!(
        invalid
            .validate("economy.toml")
            .unwrap_err()
            .to_string()
            .contains("status_wanted.gaelic.noble")
    );
}

#[test]
fn incomplete_profile_is_checked_only_for_cultures_that_inherit_it() {
    let mut rules = crate::fixtures::shipped();
    let mut incomplete = rules.status_profile["gaelic"].clone();
    incomplete.full.get_mut("noble").unwrap().remove("cattle");
    rules
        .status_profile
        .insert("isles".into(), incomplete.clone());
    rules.validate("economy.toml").unwrap();
    rules.status_profile.insert("gaelic".into(), incomplete);
    let error = rules.validate("economy.toml").unwrap_err().to_string();
    assert!(error.contains("noble.cattle"), "{error}");
}

#[test]
fn shipped_cultures_inherit_their_subgroup_profiles() {
    let rules = crate::fixtures::shipped();
    for (subgroup, cattle_share) in [
        ("gaelic", 400),
        ("english", 100),
        ("brittonic", 350),
        ("pictish", 400),
    ] {
        let culture = rules
            .peoples
            .cultures
            .iter()
            .find(|culture| culture.subgroup == subgroup)
            .unwrap();
        let (profile, wanted) = super::resolve(
            &rules.status_profile,
            &rules.status_wanted,
            &culture.superculture,
            &culture.subgroup,
            &culture.id,
            "noble",
        )
        .unwrap();
        assert_eq!(wanted, 900);
        assert_eq!(
            profile
                .components
                .iter()
                .find(|part| part.kind == "cattle")
                .unwrap()
                .share,
            cattle_share
        );
    }
}

#[test]
fn culture_profile_replaces_the_group_and_wanted_inherits_per_type() {
    let rules = crate::fixtures::shipped();
    let mut profiles = rules.status_profile.clone();
    profiles.insert("ulaid".into(), profiles["english"].clone());
    let wanted = BTreeMap::from([
        ("isles".into(), BTreeMap::from([("noble".into(), 750)])),
        ("gaelic".into(), BTreeMap::from([("peasant".into(), 80)])),
    ]);
    let (profile, noble) =
        super::resolve(&profiles, &wanted, "isles", "gaelic", "ulaid", "noble").unwrap();
    assert_eq!(profile.components[0].share, 100);
    assert_eq!(noble, 750);
    assert_eq!(
        super::resolve(&profiles, &wanted, "isles", "gaelic", "ulaid", "peasant")
            .unwrap()
            .1,
        80
    );
}

#[test]
fn noble_example_and_one_final_floor() {
    let component = |share, held, full| Component { share, held, full };
    let components = [
        component(400, F::integer(40), F::integer(160)),
        component(300, F::integer(0), F::integer(20)),
        component(200, F::integer(2), F::ratio(5, 2)),
        component(100, F::ratio(1, 2), F::integer(1)),
    ];
    assert_eq!(value(20, &components), Some(310));
    assert_eq!(value(0, &components), Some(0));
    let thirds = vec![component(2, F::integer(1), F::integer(3)); 2];
    assert_eq!(value(1, &thirds), Some(1));
}

#[test]
fn status_cost_truncates_and_never_gives_a_bonus() {
    let rules = crate::tests::tiny_rules();
    let kind = &rules.pop_types[0];
    let mut snapshot = Snapshot {
        status_pm: 310,
        wanted_pm: 900,
        culture: "fixture".into(),
        components: Vec::new(),
        targets: [None, None],
    };
    let needs = [
        1000,
        kind.niceties_expectation_pm,
        kind.luxuries_expectation_pm,
    ];
    let plain = crate::satisfaction_adjusted(kind, needs, None, 30, None, 30);
    assert_eq!(
        crate::satisfaction_adjusted(kind, needs, Some(&snapshot), 30, None, 30),
        plain - 17
    );
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].kind = kind.id.clone();
    place.pops[0].consumption.necessities_pm = needs[0];
    place.pops[0].consumption.niceties_pm = needs[1];
    place.pops[0].consumption.luxuries_pm = needs[2];
    place.pops[0].consumption.status = Some(snapshot.clone());
    let mut status_rules = rules.clone();
    status_rules.status_pts = 30;
    assert_eq!(
        crate::satisfaction_equilibrium(&status_rules, &place.pops[0]),
        Some(crate::satisfaction_adjusted(
            kind,
            needs,
            Some(&snapshot),
            30,
            None,
            30
        ))
    );
    snapshot.status_pm = 950;
    assert_eq!(
        crate::satisfaction_adjusted(kind, needs, Some(&snapshot), 30, None, 30),
        plain
    );
}
