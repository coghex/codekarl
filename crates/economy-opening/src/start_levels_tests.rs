//! CK-404: a building's opening levels are filled by the place's needs, then its empty orders.
//!
//! One fixture serves the worked cases of the spec, in the units the start really uses. **Goods:**
//! oats, fish and beef, each with a hunger value of 365 hundredths a unit (a year's hunger of one
//! person is 36,500), base prices 2, 3 and 4; ale, a comfort with no hunger value, base price 5;
//! hardwood and peat, each supplying 365 thousandths of fuel a load. **A person** has a diet of 800
//! oats, 150 fish and 50 beef in the thousand and needs 4 thousandths of fuel a day. **A level a
//! year:** farming, the demesne's method and the plain monastery method make 900 oats and 100 beef;
//! fishing makes 800 fish; the wood focus makes 100 hardwood and 10 beef; turf cutting makes 100
//! peat and 10 beef. Fifty people unless a case says otherwise. Room is ample unless it says not.
//!
//! The cases reach the rule through the structural start: the order of a building's levels is read by
//! starting it with one more authored level at a time and seeing which method gained it.

use std::collections::BTreeMap;

use super::*;

use crate::fixtures::tiny_rules;

/// Ample room: levels of field room and sea cells.
const AMPLE: u32 = 400;

fn good(id: &str, hunger: u32, niceties: u32, base_price: u64, fuel: bool) -> Good {
    Good {
        unmilled_kcal: 0,
        spoil_ppm: 0,
        category: "grain".to_owned(),
        learn_pm: 50,
        kcal: u64::from(hunger) * 24,
        protein_g: 0,
        vitamin_c_mg: 0,
        vitamin_a_ug: 0,
        iron_mg: 0,
        iodine_ug: 0,
        vitamin_d_ug: 0,
        calcium_mg: 0,

        id: id.to_owned(),
        tags: if fuel {
            vec!["fuel".to_owned()]
        } else {
            Vec::new()
        },
        supplies: if fuel {
            BTreeMap::from([("fuel".to_owned(), 365)])
        } else {
            BTreeMap::new()
        },
        unit: "unit".to_owned(),
        weight_g: 1,
        volume_ml: 1,
        stacked_outside: false,
        stack_spoil_ppm: None,
        clothing_person_days: 0,
        necessities_centi: 0,
        niceties_centi: niceties,
        luxuries_centi: 0,
        base_price,
        // More of each than a person eats in years: these cases are not about what people can store (CK-660).
        pop_limit_milli: 1_000_000,
        ..tiny_rules().goods.remove(0)
    }
}

/// A method whose yearly output, as the start works it out, is `outputs`. The fixture's land has
/// quality 4/3 of the reference, so a land method authors three quarters of each output,
/// rounded up, and a sea method its output as it is.
fn method(id: &str, resource: &str, serves: &str, outputs: &[(&str, u64)]) -> Method {
    let land = resource == "usable_land";
    let annual_output = outputs
        .iter()
        .map(|(good, units)| {
            let authored = if land {
                let authored = (units * 3).div_ceil(4);
                assert_eq!(authored * 4 / 3, *units, "{id}: {good} cannot be authored");
                authored
            } else {
                *units
            };
            ((*good).to_owned(), authored)
        })
        .collect();
    Method {
        grows: false,
        jobs: Vec::new(),
        made_by: BTreeMap::new(),
        producer: None,
        herding: None,
        herding_terrain: Vec::new(),
        herding_land_size: None,
        recipes: Vec::new(),
        input_quality_pm: BTreeMap::new(),
        gear_annual_milli: BTreeMap::new(),
        dug_by_the_day: None,
        fuel_after_homes: false,
        worker_tools_milli: 100,
        made_to_order: None,
        containers_per_output: BTreeMap::new(),
        id: id.to_owned(),
        size_units: 5,
        resource: resource.to_owned(),
        cells_per_level: None,
        annual_output,
        suitability: if land { "crops" } else { "sea" }.to_owned(),
        score_share_pm: BTreeMap::from([(outputs[0].0.to_owned(), 1000)]),
        serves: serves.to_owned(),
        byproducts: BTreeMap::new(),
        weight_byproducts: Vec::new(),
        apart: None,
    }
}

fn farming(id: &str) -> Method {
    method(id, "usable_land", "food", &[("oats", 900), ("beef", 100)])
}

fn fishing() -> Method {
    method("fishing", "sea", "food", &[("white_fish", 800)])
}

fn wood() -> Method {
    method("wood", "sea", "fuel", &[("hardwood", 100), ("beef", 10)])
}

fn turf() -> Method {
    method(
        "turf",
        "usable_land",
        "fuel",
        &[("peat", 100), ("beef", 10)],
    )
}

fn building(id: &str, mut methods: Vec<Method>) -> BuildingType {
    let job = |id: &str, places, kinds: &[&str], manager| ProductionJob {
        activity: 2,
        sex_max: None,
        sex_target: None,
        id: id.into(),
        places,
        pop_types: kinds.iter().map(|kind| (*kind).to_owned()).collect(),
        wage_weight_pm: if manager { 1500 } else { 1000 },
        manager,
    };
    for method in &mut methods {
        method.jobs = match id {
            "demesne" => vec![
                job("steward", 1, &["noble", "labourer"], true),
                job("field_hands", 10, &["labourer"], false),
            ],
            // One person works a level, so that a place's people never run out before its needs do (CK-815).
            _ => vec![job("peasant_labour", 1, &["peasant"], false)],
        };
    }
    BuildingType {
        spoil_pm: SpoilageModifiers::default(),
        build_methods: Vec::new(),
        look: LookCadence::Quarterly,
        jobs: if id == "storehouse" {
            vec![job("keepers", 2, &[], false)]
        } else {
            Vec::new()
        },
        id: id.to_owned(),
        church: id == "monastery",

        land_per_level: 2,

        penalty_pm: 500,

        labour_share_pm: 400,
        recruit_range_m: Some(30_000),
        market_capacity_ml_per_unit: 0,
        market_capacity_g_per_unit: 0,
        digs: false,
        // These fixtures keep cattle but produce the listed goods directly.
        herds: if id == "storehouse" {
            BTreeMap::new()
        } else {
            BTreeMap::from([("cattle".to_owned(), HerdCapacity { maximum: 1 })])
        },
        methods,
    }
}

fn pop_type(id: &str, fuel_need_milli_day: u64) -> PopType {
    PopType {
        opening_credit_pm: Some([0, 1000]),
        id: id.to_owned(),
        dependent_pm: 0,
        min_wage_pm: 0,
        births_pm_year: 67,
        worker_deaths_pm_year: 20,
        dependent_deaths_pm_year: 60,
        necessities_expectation_pm: 1000,
        niceties_expectation_pm: 0,
        luxuries_expectation_pm: 0,
        fuel_need_milli_day,
        fuel_heat_micro_per_degree_day: 0,
        fuel_comfort_niceties_pm: 0,
        security_retinue_pm: 0,
    }
}

/// The fixture's rules, with the given buildings (each after `farm` in the order given).
#[expect(
    clippy::too_many_lines,
    reason = "The opening-level fixture assembles its complete rules and authored buildings together."
)]
fn rules_with(buildings: Vec<BuildingType>, fuel_need_milli_day: u64) -> Rules {
    let mut rules = tiny_rules();
    rules.seasons.remove("food");
    for key in ["white_fish", "beef", "hardwood", "peat", "ale"] {
        rules
            .seasons
            .insert(key.to_owned(), vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0]);
    }
    rules.goods = vec![
        good("oats", 365, 0, 2, false),
        good("white_fish", 365, 0, 3, false),
        good("beef", 365, 0, 4, false),
        good("ale", 0, 365, 5, false),
        good("hardwood", 0, 0, 1, true),
        good("peat", 0, 0, 1, true),
        good("cattle", 0, 0, 10, false),
    ];
    // CK-499 requires construction data and a tool reference even for these
    // deliberately material-free opening-allocation fixtures.
    let mut tools = good("iron_tools", 0, 0, 1, false);
    tools.tags.push("tools".to_owned());
    tools.supplies.insert("tools".to_owned(), 1000);
    rules.goods.push(tools);
    rules.herd_species = vec![HerdSpecies {
        head_per_herder: 40,
        carcass_units: 6,
        shearing_months: Vec::new(),
        animal: "cattle".to_owned(),
        manure_bundles_year: None,
        births_pm_year: 0,
        deaths_pm_year: 0,
        emergency_order: 1,
        yields: vec![HerdYield {
            good: "beef".to_owned(),
            units: 1,
        }],
        products: Vec::new(),
    }];
    rules.grazing = BTreeMap::from([
        (
            "pasture".to_owned(),
            BTreeMap::from([("cattle".to_owned(), 1000)]),
        ),
        (
            "bog".to_owned(),
            BTreeMap::from([("cattle".to_owned(), 1000)]),
        ),
    ]);
    rules.fertility_reference_pm = 750;
    let kinds = ["peasant", "noble", "labourer", "clergy"];
    rules.pop_types = kinds
        .iter()
        .map(|kind| pop_type(kind, fuel_need_milli_day))
        .collect();
    for kind in kinds {
        rules
            .starting_needs_pm
            .insert(kind.to_owned(), [1000, 0, 0]);
        rules.diet_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([
                ("oats".to_owned(), 800),
                ("white_fish".to_owned(), 150),
                ("beef".to_owned(), 50),
            ]),
        );
        rules.comfort_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([
                ("niceties".to_owned(), BTreeMap::new()),
                ("luxuries".to_owned(), BTreeMap::new()),
            ]),
        );
    }
    rules.suitability = BTreeMap::from([(
        "pasture".to_owned(),
        BTreeMap::from([("crops".to_owned(), 1000)]),
    )]);
    rules.footprint_m2_per_unit.clear();
    rules.housing_milli_per_unit.clear();
    rules.housing_class.retain(|id, _| id == "storehouse");
    for item in &buildings {
        rules.footprint_m2_per_unit.insert(item.id.clone(), 400);
        rules.housing_milli_per_unit.insert(item.id.clone(), 3400);
        rules
            .housing_class
            .insert(item.id.clone(), "basic".to_owned());
    }
    let storehouse = rules
        .buildings
        .iter()
        .find(|item| item.id == "storehouse")
        .unwrap()
        .clone();
    rules.buildings = buildings;
    rules.buildings.push(storehouse);
    for building in &rules.buildings {
        let forms = ["wattle_clay", "timber", "drystone", "masonry"]
            .into_iter()
            .map(|form| {
                (
                    form.to_owned(),
                    BuildingCost {
                        work_days: 1,
                        ..BuildingCost::default()
                    },
                )
            })
            .collect();
        rules.building_costs.insert(building.id.clone(), forms);
    }
    rules
}

/// Ale is the whole of a peasant's niceties, which it expects at `expectation_pm`: a yearly order
/// of 500 ale from fifty people at 100.
fn with_ale_order(rules: &mut Rules, expectation_pm: u16) {
    rules.pop_types[0].niceties_expectation_pm = expectation_pm;
    rules.comfort_profiles.get_mut("peasant").unwrap().insert(
        "niceties".to_owned(),
        BTreeMap::from([("ale".to_owned(), 1000)]),
    );
}

fn land(field_levels: u32, sea: u32) -> LandCounts {
    let cells = field_levels * 2;
    LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), cells)]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), u64::from(cells) * 1000)]),
        fertile_cells: cells,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".to_owned(), cells)]),
        sea,
        ..Default::default()
    }
}

/// One place `fort` and how it starts: its people, its land and its authored levels.
#[derive(Clone)]
struct Place {
    people: u64,
    land: LandCounts,
    monastery: u32,
    demesne: u32,
    farm: u32,
    /// A noble house of this many people, with the demesne levels above (none when it is 0).
    house: Option<u64>,
}

impl Place {
    fn new(people: u64) -> Self {
        Self {
            people,
            land: land(AMPLE, AMPLE),
            monastery: 0,
            demesne: 0,
            farm: 0,
            house: None,
        }
    }

    fn data(&self) -> ScenarioEconomy {
        ScenarioEconomy {
            building_forms: BTreeMap::new(),
            stone_built: Vec::new(),
            horses_always: Vec::new(),
            defaults: BTreeMap::from([(
                "ringfort".to_owned(),
                BTreeMap::from([(
                    "1".to_owned(),
                    StartDefaults {
                        peasants: self.people,
                        clergy: 0,
                        labourers: 0,
                        farm_levels: self.farm,
                        monastery_levels: self.monastery,
                        storehouse_levels: 0,
                        wright_levels: 0,
                    },
                )]),
            )]),
            places: BTreeMap::from([(
                "fort".to_owned(),
                StartOverride {
                    culture: Some("connachta".to_owned()),
                    religion: Some("christianity".to_owned()),
                    clergy_religion: Some("christianity".to_owned()),
                    ..StartOverride::default()
                },
            )]),
            nobles: if self.demesne == 0 && self.house.is_none() {
                BTreeMap::new()
            } else {
                BTreeMap::from([(
                    "fort".to_owned(),
                    NobleStart {
                        culture: "connachta".to_owned(),
                        religion: "christianity".to_owned(),
                        people: self.house.unwrap_or(12),
                        demesne_levels: self.demesne,
                    },
                )])
            },
            opening_contracts: Vec::new(),
        }
    }

    fn start(&self, rules: &Rules) -> (EconomyState, Vec<String>) {
        starting_state(
            rules,
            &self.data(),
            &[StartLocation {
                id: "fort".to_owned(),
                kind: "ringfort".to_owned(),
                size: 1,
                latitude_e4: 530_000,
                land: self.land.clone(),
            }],
            9,
        )
        .unwrap()
    }

    /// The levels of each method of each producing building, by building.
    fn levels(&self, rules: &Rules) -> BTreeMap<String, Vec<u32>> {
        // Operation 0 is sufficient for the structural method-level witnesses.
        let (state, _) = build_structural_state(
            rules,
            &self.data(),
            &[StartLocation {
                id: "fort".to_owned(),
                kind: "ringfort".to_owned(),
                size: 1,
                latitude_e4: 530_000,
                land: self.land.clone(),
            }],
            Date {
                year: 1,
                month: 9,
                day: 1,
                hour: 0,
            },
            0,
            &BTreeMap::new(),
        )
        .unwrap();
        state.places[0]
            .buildings
            .iter()
            .map(|item| (item.kind.clone(), item.method_levels.clone()))
            .collect()
    }

    /// The method of each of `kind`'s authored levels in order, as the first letter of its id and
    /// `x` for a level cut: each level is read by starting the place with one more authored level.
    fn sequence(&self, rules: &Rules, kind: &str, authored: u32) -> String {
        let methods = &rules
            .buildings
            .iter()
            .find(|item| item.id == kind)
            .unwrap()
            .methods;
        let mut sequence = String::new();
        let mut before = vec![0_u32; methods.len()];
        for level in 1..=authored {
            let mut place = self.clone();
            match kind {
                "monastery" => place.monastery = level,
                "demesne" => place.demesne = level,
                _ => place.farm = level,
            }
            let counts = place.levels(rules).get(kind).cloned().unwrap_or_default();
            let counts = if counts.is_empty() {
                vec![0; methods.len()]
            } else {
                counts
            };
            let gained = counts
                .iter()
                .zip(&before)
                .position(|(now, then)| now > then);
            sequence.push(match gained {
                Some(index) => letter(&methods[index].id),
                None => 'x',
            });
            before = counts;
        }
        sequence
    }
}

/// The spec's letter for a method.
fn letter(id: &str) -> char {
    match id {
        "farming" => 'F',
        "fishing" => 'S',
        "wood" => 'W',
        "turf" => 'T',
        "monastic" => 'M',
        "demesne_farming" => 'D',
        "pre" => 'P',
        other => panic!("no letter for {other}"),
    }
}

/// Place the levels of the given buildings directly, one after another, with one count of what
/// has been provided; return the method counts and the demand afterwards.
fn place_levels(
    rules: &Rules,
    pops: &[PopState],
    mut land_counts: LandCounts,
    chain: &[(&str, u32)],
) -> (Vec<Vec<u32>>, StartDemand) {
    let mut demand = StartDemand::new(rules, pops).unwrap();
    let mut remaining_sea = land_counts.sea;
    let quality = mean_fertility(&land_counts).unwrap();
    let mut counts = Vec::new();
    for (kind, wanted) in chain {
        let item = rules
            .buildings
            .iter()
            .find(|item| item.id == *kind)
            .unwrap();
        counts.push(
            assign_building_levels(
                rules,
                item,
                *wanted,
                &mut land_counts,
                &mut remaining_sea,
                &mut demand,
                &FarmlandQuality::uniform(quality),
            )
            .unwrap()
            .method_levels,
        );
    }
    (counts, demand)
}

fn peasants(rules: &Rules, people: u64) -> Vec<PopState> {
    vec![make_pop(rules, "peasant", "connachta", "christianity", people).unwrap()]
}

/// What the levels placed provide of each good, oats, fish, beef, ale, hardwood and peat in that order.
fn supply(rules: &Rules, demand: &StartDemand) -> [u128; 6] {
    ["oats", "white_fish", "beef", "ale", "hardwood", "peat"]
        .map(|id| demand.provided_goods()[units(rules, id)])
}

fn farm_of(methods: Vec<Method>, fuel: u64) -> Rules {
    rules_with(vec![building("farm", methods)], fuel)
}

fn units(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|item| item.id == id).unwrap()
}

fn monastery_of(methods: Vec<Method>) -> BuildingType {
    building("monastery", methods)
}

mod allocation;
mod authored_rules;
mod demand;
