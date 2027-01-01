//! Validation of malformed rules, scenarios and production recipes.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The scenario refusal matrix ties each authored-data fault to its exact source entry."
)]
fn scenario_refusal_cases_name_the_invalid_entry() {
    #[derive(Clone, Copy)]
    enum Case {
        MissingCulture,
        MissingReligion,
        MissingMonkReligion,
        UnknownCulture,
        UnknownPeasantCulture,
        UnknownReligion,
        UnknownMonkCulture,
        UnknownMonkReligion,
        MissingKind,
        MissingSize,
        ZeroTemplateSize,
        NonnumericTemplateSize,
        EmptyPlaceId,
        PaganShareOverLimit,
        InvalidPeasantCultureShares,
    }
    let cases = [
        (Case::MissingCulture, "places.fort.culture"),
        (Case::MissingReligion, "places.fort.religion"),
        (Case::MissingMonkReligion, "places.fort.clergy_religion"),
        (Case::UnknownCulture, "places.fort.culture"),
        (
            Case::UnknownPeasantCulture,
            "places.fort.peasant_cultures_pm.missing",
        ),
        (Case::UnknownReligion, "places.fort.religion"),
        (Case::UnknownMonkCulture, "places.fort.clergy_culture"),
        (Case::UnknownMonkReligion, "places.fort.clergy_religion"),
        (Case::MissingKind, "defaults.monastery.1"),
        (Case::MissingSize, "defaults.ringfort.2"),
        (Case::ZeroTemplateSize, "defaults.ringfort.0"),
        (Case::NonnumericTemplateSize, "defaults.ringfort.large"),
        (Case::EmptyPlaceId, "places."),
        (Case::PaganShareOverLimit, "places.fort"),
        (
            Case::InvalidPeasantCultureShares,
            "places.fort.peasant_cultures_pm",
        ),
    ];
    for (case, expected_entry) in cases {
        let rules = tiny_rules();
        let mut data = tiny_start_data();
        let mut location = StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts::default(),
        };
        match case {
            Case::MissingCulture => {
                data.places.get_mut("fort").unwrap().culture = None;
            }
            Case::MissingReligion => {
                data.places.get_mut("fort").unwrap().religion = None;
            }
            Case::MissingMonkReligion => {
                data.places.get_mut("fort").unwrap().clergy_religion = None;
            }
            Case::UnknownCulture => {
                data.places.entry("fort".to_owned()).or_default().culture =
                    Some("missing".to_owned());
            }
            Case::UnknownPeasantCulture => {
                data.places.get_mut("fort").unwrap().peasant_cultures_pm =
                    Some(BTreeMap::from([("missing".to_owned(), 1000)]));
            }
            Case::UnknownReligion => {
                data.places.entry("fort".to_owned()).or_default().religion =
                    Some("missing".to_owned());
            }
            Case::UnknownMonkCulture => {
                data.places
                    .entry("fort".to_owned())
                    .or_default()
                    .clergy_culture = Some("missing".to_owned());
            }
            Case::UnknownMonkReligion => {
                data.places
                    .entry("fort".to_owned())
                    .or_default()
                    .clergy_religion = Some("missing".to_owned());
            }
            Case::MissingKind => location.kind = "monastery".to_owned(),
            Case::MissingSize => location.size = 2,
            Case::ZeroTemplateSize => {
                let template = data.defaults["ringfort"]["1"].clone();
                data.defaults
                    .get_mut("ringfort")
                    .unwrap()
                    .insert("0".to_owned(), template);
            }
            Case::NonnumericTemplateSize => {
                let template = data.defaults["ringfort"]["1"].clone();
                data.defaults
                    .get_mut("ringfort")
                    .unwrap()
                    .insert("large".to_owned(), template);
            }
            Case::EmptyPlaceId => {
                data.places.insert(String::new(), StartOverride::default());
            }
            Case::PaganShareOverLimit => {
                data.places
                    .entry("fort".to_owned())
                    .or_default()
                    .pagan_share_pm = Some(1001);
            }
            Case::InvalidPeasantCultureShares => {
                data.places.get_mut("fort").unwrap().peasant_cultures_pm =
                    Some(BTreeMap::from([("connachta".to_owned(), 600)]));
            }
        }
        let error = if matches!(
            case,
            Case::UnknownCulture | Case::UnknownMonkCulture | Case::UnknownPeasantCulture
        ) {
            data.validate_cultures(&rules.peoples, "fixture/scenario.toml")
                .unwrap_err()
        } else if matches!(
            case,
            Case::ZeroTemplateSize
                | Case::NonnumericTemplateSize
                | Case::EmptyPlaceId
                | Case::PaganShareOverLimit
                | Case::InvalidPeasantCultureShares
        ) {
            data.validate("fixture/scenario.toml").unwrap_err()
        } else {
            starting_state(&rules, &data, &[location], 10).unwrap_err()
        };
        assert_eq!(error.entry, expected_entry, "case {expected_entry}");
        if matches!(
            case,
            Case::UnknownCulture | Case::UnknownMonkCulture | Case::UnknownPeasantCulture
        ) {
            assert_eq!(error.file, "fixture/scenario.toml");
        }
    }
}
