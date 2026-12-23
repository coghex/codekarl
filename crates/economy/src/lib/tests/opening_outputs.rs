//! CK-608's exact shipped output and herd table changes.

use super::*;

type OutputTable = (&'static str, &'static [(&'static str, u64)]);

const EXPECTED: &[OutputTable] = &[
    (
        "mixed_farming",
        &[
            ("oats", 900),
            ("barley", 150),
            ("peas_beans", 18),
            ("vegetables", 96),
            ("linen", 30),
            ("hemp", 30),
        ],
    ),
    (
        "monastic_farming",
        &[
            ("oats", 900),
            ("barley", 150),
            ("peas_beans", 18),
            ("apples", 90),
        ],
    ),
    (
        "nunnery_farming",
        &[
            ("oats", 777),
            ("barley", 129),
            ("peas_beans", 15),
            ("apples", 78),
            ("linen", 300),
        ],
    ),
    (
        "demesne_farming",
        &[
            ("oats", 900),
            ("barley", 240),
            ("peas_beans", 18),
            ("vegetables", 60),
            ("apples", 60),
        ],
    ),
    ("monastic_garden", &[("vegetables", 60), ("herbs", 30)]),
    (
        "sea_fishing",
        &[("white_fish", 37_458), ("oily_fish", 6_189)],
    ),
    (
        "river_fishing",
        &[
            ("salmon", 1_152),
            ("eels", 2_169),
            ("freshwater_fish", 2_721),
        ],
    ),
    ("pond_fishing", &[("freshwater_fish", 3_627)]),
    (
        "shore_gathering",
        &[("shellfish", 2_400), ("seaweed", 3_000), ("shells", 108)],
    ),
    (
        "seabird_fowling",
        &[
            ("bird_game", 900),
            ("seabird_eggs", 4_500),
            ("feathers", 60),
        ],
    ),
    ("beekeeping", &[("honey", 120), ("beeswax", 30)]),
    ("turf_cutting", &[("peat", 16_000)]),
    ("woodcutting", &[("hardwood", 12_000)]),
];
const OCCURRENCES: &[(&str, &[&str])] = &[
    (
        "farm",
        &[
            "mixed_farming",
            "sea_fishing",
            "turf_cutting",
            "beekeeping",
            "river_fishing",
            "pond_fishing",
            "shore_gathering",
            "seabird_fowling",
        ],
    ),
    (
        "monastery",
        &[
            "monastic_farming",
            "sea_fishing",
            "monastic_garden",
            "beekeeping",
            "river_fishing",
            "pond_fishing",
            "shore_gathering",
            "seabird_fowling",
        ],
    ),
    (
        "nunnery",
        &["nunnery_farming", "monastic_garden", "beekeeping"],
    ),
    (
        "demesne",
        &[
            "demesne_farming",
            "sea_fishing",
            "beekeeping",
            "river_fishing",
            "pond_fishing",
            "shore_gathering",
            "seabird_fowling",
        ],
    ),
    ("lumber_camp", &["woodcutting"]),
];
#[test]
fn raised_opening_output_tables_and_herd_limits_match_the_approved_numbers() {
    let rules = shipped_rules();
    for (building, methods) in OCCURRENCES {
        let definition = rules.buildings.iter().find(|b| b.id == *building).unwrap();
        for method in *methods {
            let actual = definition.methods.iter().find(|m| m.id == *method).unwrap();
            let (_, values) = EXPECTED.iter().find(|(id, _)| id == method).unwrap();
            assert_eq!(
                actual.annual_output,
                values
                    .iter()
                    .map(|(id, quantity)| ((*id).to_owned(), *quantity))
                    .collect::<BTreeMap<_, _>>(),
                "{building}.{method}"
            );
        }
    }
    for building in &rules.buildings {
        let expected_species = match building.id.as_str() {
            "farm" | "monastery" | "nunnery" => vec![("cattle", 25), ("pigs", 60), ("sheep", 150)],
            "demesne" => vec![("cattle", 25), ("pigs", 60), ("sheep", 150), ("horses", 20)],
            _ => Vec::new(),
        };
        assert_eq!(
            building.herds,
            expected_species
                .into_iter()
                .map(|(species, maximum)| (species.to_owned(), HerdCapacity { maximum }))
                .collect::<BTreeMap<_, _>>(),
            "{}",
            building.id
        );
    }
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    for (id, product, units) in [
        ("clay_digging", "clay", 36_500),
        ("stone_gathering", "stone", 36_500),
        ("quarrying", "quarry_stone", 18_250),
        ("limestone_quarrying", "limestone", 29_200),
        ("bog_ore_digging", "bog_ore", 10_950),
    ] {
        let actual = farm.methods.iter().find(|m| m.id == id).unwrap();
        assert_eq!(
            actual.annual_output,
            BTreeMap::from([(product.into(), units), ("brushwood".into(), 35)]),
            "{id}"
        );
    }
}
