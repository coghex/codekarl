//! Assembly of the starting economy and its authored placements.

use super::{
    BTreeMap, BuildingAssignment, BuildingForm, BuildingState, CampsByNeed, CounterBuckets,
    DataError, Date, EconomyState, Employment, EstateHousehold, FreeGround, Ground, KeptLevels,
    Opening, PlaceNeed, PlaceState, PlaceTrade, PlaceWaters, PopState, RecipeState, Rules,
    ScenarioEconomy, Short, StartDemand, StartFuelClimate, StartLocation, WAGE_HISTORY_MONTHS,
    allocate_pop_id, assign_opening_owners, building_condition, building_footprint, camp_building,
    camp_owner, contracts, craft_workshop, culture_goods, derive_level_sums,
    empty_storehouse_accounts, fill_starting_employment, food_energy, good_market, herd_draw,
    horse_keep_chance, keeps_sheep, kept_levels, land_claims, largest_remainder, make_pop,
    max_buildable_m2, missing_data, opening_fleece_for_payday, opening_herds,
    opening_output_for_records, opening_recipe_culture, opening_storage, owned_horse_grazing,
    place_camp, place_opening_shearing, place_staffing_report, resolve_owner_shares_for, security,
    seed_unpaid_work, storehouse_kinds, storehouse_physical_stock, supply,
    trade_food_for_opening_shearing, with_dairy_herds, wright_workshop,
};
use crate::{
    opening_hands::{FreeHands, Levels},
    opening_output_of_herds,
};

#[expect(
    clippy::too_many_lines,
    reason = "The startup sequence preserves its placement and employment ordering."
)]
#[expect(
    clippy::too_many_arguments,
    reason = "Opening needs the scenario, date, seed and per-place climate"
)]
#[expect(
    clippy::collapsible_if,
    reason = "The horse reservation keeps the method lookup with its opening rule"
)]
pub(super) fn starting_state_with_payday(
    rules: &Rules,
    data: &ScenarioEconomy,
    locations: &[StartLocation],
    start: Date,
    first_payday: u8,
    seed: u64,
    climate: &BTreeMap<String, StartFuelClimate>,
    asked: &BTreeMap<String, u128>,
) -> Result<(EconomyState, Vec<String>), DataError> {
    let (start_year, start_month) = (start.year, start.month);
    if !(1..=12).contains(&start_month) {
        return Err(DataError {
            file: "scenario start".to_owned(),
            entry: "start_month".to_owned(),
            problem: "must be in 1..=12".to_owned(),
        });
    }
    rules.validate("economy rules")?;
    data.validate("scenario economy data")?;
    for id in &data.stone_built {
        if !locations.iter().any(|location| &location.id == id) {
            return Err(missing_data(
                format!("stone_built.{id}"),
                "place does not open with an economy",
            ));
        }
    }
    for id in &data.horses_always {
        if !locations.iter().any(|location| &location.id == id) {
            return Err(missing_data(
                format!("horses_always.{id}"),
                "seat is absent",
            ));
        }
    }
    let good_ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let empty = culture_goods::Defaults::default();
    let mut state = EconomyState {
        culture_goods: rules
            .peoples
            .cultures
            .iter()
            .map(|culture| {
                let parent = rules
                    .culture_goods
                    .get(&culture.superculture)
                    .unwrap_or(&empty);
                let local = rules.culture_goods.get(&culture.id).unwrap_or(&empty);
                (
                    culture.id.clone(),
                    culture_goods::opening(&good_ids, parent, local),
                )
            })
            .collect(),
        ..EconomyState::default()
    };
    state.waters.seed = seed;
    let mut report = Vec::new();
    // The free cells of the places before, in the scenario's order (CK-735).
    let mut held = std::collections::BTreeSet::new();
    for location in locations {
        let (defaults, override_) = data.resolve(&location.kind, location.size, &location.id)?;
        if override_.pagan_share_pm.unwrap_or(0) > 1000 {
            return Err(DataError {
                file: "scenario economy data".to_owned(),
                entry: format!("places.{}.pagan_share_pm", location.id),
                problem: "must be at most 1000".to_owned(),
            });
        }
        let peasants = override_.peasants.unwrap_or(defaults.peasants);
        let clergy = override_.clergy.unwrap_or(defaults.clergy);
        let labourers = override_.labourers.unwrap_or(defaults.labourers);
        let culture = override_.culture.as_deref().ok_or_else(|| DataError {
            file: "scenario economy data".to_owned(),
            entry: format!("places.{}.culture", location.id),
            problem: "must be authored for each place".to_owned(),
        })?;
        let religion = override_.religion.as_deref().ok_or_else(|| DataError {
            file: "scenario economy data".to_owned(),
            entry: format!("places.{}.religion", location.id),
            problem: "must be authored for each place".to_owned(),
        })?;
        let clergy_culture = override_.clergy_culture.as_deref().unwrap_or(culture);
        let clergy_religion = override_
            .clergy_religion
            .as_deref()
            .ok_or_else(|| DataError {
                file: "scenario economy data".to_owned(),
                entry: format!("places.{}.clergy_religion", location.id),
                problem: "must be authored for each place".to_owned(),
            })?;
        for (field, value, known) in [
            ("culture", culture, rules.peoples.culture(culture).is_some()),
            (
                "religion",
                religion,
                rules.religions.iter().any(|key| key == religion),
            ),
            (
                "clergy_culture",
                clergy_culture,
                rules.peoples.culture(clergy_culture).is_some(),
            ),
            (
                "clergy_religion",
                clergy_religion,
                rules.religions.iter().any(|key| key == clergy_religion),
            ),
        ] {
            if !known {
                return Err(DataError {
                    file: "scenario economy data".to_owned(),
                    entry: format!("places.{}.{}", location.id, field),
                    problem: format!("unknown key `{value}`"),
                });
            }
        }
        if override_.pagan_share_pm.unwrap_or(0) > 0
            && !rules.religions.iter().any(|key| key == "irish_paganism")
        {
            return Err(DataError {
                file: "economy rules".to_owned(),
                entry: "religions".to_owned(),
                problem: "irish_paganism is required by the scenario's pagan start".to_owned(),
            });
        }
        let mut pops = Vec::new();
        let pagan = u64::from(override_.pagan_share_pm.unwrap_or(0));
        let culture_shares = override_
            .peasant_cultures_pm
            .clone()
            .unwrap_or_else(|| BTreeMap::from([(culture.to_owned(), 1000)]));
        let culture_weights = culture_shares
            .values()
            .map(|share| u64::from(*share))
            .collect::<Vec<_>>();
        for (peasant_culture, peasant_count) in
            culture_shares
                .keys()
                .zip(
                    largest_remainder(peasants, &culture_weights).map_err(|problem| DataError {
                        file: "scenario economy data".to_owned(),
                        entry: format!("places.{}.peasant_cultures_pm", location.id),
                        problem: problem.to_owned(),
                    })?,
                )
        {
            if rules.peoples.culture(peasant_culture).is_none() {
                return Err(DataError {
                    file: "scenario economy data".to_owned(),
                    entry: format!(
                        "places.{}.peasant_cultures_pm.{peasant_culture}",
                        location.id
                    ),
                    problem: "unknown culture".to_owned(),
                });
            }
            let religion_parts =
                largest_remainder(peasant_count, &[1000 - pagan, pagan]).map_err(|problem| {
                    DataError {
                        file: "scenario economy data".to_owned(),
                        entry: format!("places.{}.pagan_share_pm", location.id),
                        problem: problem.to_owned(),
                    }
                })?;
            if religion_parts[0] > 0 {
                pops.push(make_pop(
                    rules,
                    "peasant",
                    peasant_culture,
                    religion,
                    religion_parts[0],
                )?);
            }
            if religion_parts[1] > 0 {
                pops.push(make_pop(
                    rules,
                    "peasant",
                    peasant_culture,
                    "irish_paganism",
                    religion_parts[1],
                )?);
            }
        }
        if clergy > 0 {
            pops.push(make_pop(
                rules,
                "clergy",
                clergy_culture,
                clergy_religion,
                clergy,
            )?);
        }
        if labourers > 0 {
            pops.push(make_pop(rules, "labourer", culture, religion, labourers)?);
        }

        let authored = override_.levels.unwrap_or([
            defaults.farm_levels,
            defaults.monastery_levels,
            defaults.storehouse_levels,
        ]);
        let noble = data.nobles.get(&location.id);
        if let Some(noble) = noble {
            let entry = format!("nobles.{}", location.id);
            for (field, value, known) in [
                (
                    "culture",
                    noble.culture.as_str(),
                    rules.peoples.culture(&noble.culture).is_some(),
                ),
                (
                    "religion",
                    noble.religion.as_str(),
                    rules.religions.contains(&noble.religion),
                ),
            ] {
                if !known {
                    return Err(DataError {
                        file: "scenario economy data".to_owned(),
                        entry: format!("{entry}.{field}"),
                        problem: format!("unknown key `{value}`"),
                    });
                }
            }
        }
        if data.horses_always.contains(&location.id) && noble.is_none_or(|n| n.demesne_levels == 0)
        {
            return Err(missing_data(
                format!("horses_always.{}", location.id),
                "seat has no demesne",
            ));
        }
        let mut land = location.land.clone();
        let mut land_budget = land_claims::LandBudget::new(&land);
        let uses_herding_methods = rules
            .buildings
            .iter()
            .flat_map(|building| &building.methods)
            .any(|method| method.herding.is_some() || !method.recipes.is_empty());
        // The shared land budget serves every claim of the place: the herding and recipe methods' (the accepted opening) and every
        // authored lumber camp's four forest cells a level (CK-498), whether or not any method herds.
        let shares_budget = uses_herding_methods || !override_.lumber_camps.is_empty();
        let mut buildings = Vec::new();
        let mut remaining_sea = land.sea;
        let quality_pm = crate::FarmlandQuality::of(&location.land)?;
        let mut production = BTreeMap::<String, u64>::new();
        // The needs and orders are those of the pops counted now: a noble seat's nobles and its
        // labourer household are added only after every level is placed.
        let normal = climate.get(&location.id);
        let annual_dh = if let Some(normal) = normal {
            normal
                .months
                .iter()
                .try_fold(0_u64, |sum, value| sum.checked_add(*value))
                .ok_or_else(|| {
                    missing_data(
                        format!("places.{}.fuel.dh_months", location.id),
                        "year total overflow",
                    )
                })?
        } else {
            0
        };
        let mut demand = if let Some(normal) = normal {
            StartDemand::with_fuel_climate(
                rules,
                &pops,
                normal.year_days,
                annual_dh,
                location.latitude_e4,
            )?
        } else {
            StartDemand::with_fuel_climate(rules, &pops, 365, 0, location.latitude_e4)?
        };
        if let Some(asked) = asked.get(&location.id) {
            demand.ask_for_salt(rules, *asked)?;
        }
        // What nobody holds yet when the place's turn comes. An island's listed camps may take of it (CK-740).
        let mut free = FreeGround::of(rules, &location.land, &held);
        // Authored lumber camps are placed first (CK-498): they claim their forest and are credited to the fuel need before any pick.
        let mut camp_buildings = Vec::new();
        for (index, authored) in override_.lumber_camps.iter().enumerate() {
            let calendar = (start_year, start_month);
            let assignment = place_camp(
                rules,
                &location.id,
                index,
                authored,
                &mut land,
                &mut remaining_sea,
                &mut demand,
                &quality_pm,
                shares_budget.then_some(&mut land_budget),
                &mut free,
                calendar,
            )?;
            camp_buildings.push((assignment, authored.owner_type.clone()));
        }
        // What wood the place could still fetch, reckoned before its buildings are filled (CK-735). It holds nothing.
        let by_need = CampsByNeed {
            rules,
            quality_pm: &quality_pm,
            calendar: (start_year, start_month),
            people: Some(FreeHands::of(&pops)),
        };
        let camp_owner = camp_owner(rules, &pops, noble.map_or(0, |noble| noble.people));
        if shares_budget && camp_owner.is_some() {
            free.wood_in_reach =
                by_need.wood_in_reach(&free, &land_budget, demand.fuel_lacking())?;
        }
        // Preserve accepted estate priority while deferring final placement until all picks finish.
        let (mut demesne, mut monastery, mut farm) = (None, None, None);
        let (mut openings, mut slots) = (Vec::new(), Vec::new());
        for (kind, wanted, slot) in [
            (
                "demesne",
                noble.map_or(0, |noble| noble.demesne_levels),
                &mut demesne,
            ),
            ("monastery", authored[1], &mut monastery),
            ("farm", authored[0], &mut farm),
        ] {
            // The farm's room is its authored units when the place gives them (CK-498), else its levels times five.
            // The levels-to-units conversion stays checked: an overflow is refused where the accepted assignment refused it.
            let wanted_units = match (kind, override_.farm_units) {
                ("farm", Some(units)) => Some(units),
                _ => wanted.checked_mul(5),
            };
            if wanted_units == Some(0) {
                continue;
            }
            let building = rules
                .buildings
                .iter()
                .find(|item| item.id == kind)
                .ok_or_else(|| {
                    missing_data(format!("buildings.{kind}"), "definition is missing")
                })?;
            let recipe_culture = if kind == "demesne" {
                noble.map(|house| house.culture.clone())
            } else {
                opening_recipe_culture(&pops, kind)
            };
            let (settled_year, settled_month) =
                settled_month(first_payday, start_year, start_month);
            let mut reserved_horse = None;
            if kind == "demesne" && uses_herding_methods {
                if let Some(index) = building
                    .methods
                    .iter()
                    .position(|method| method.herding.as_deref() == Some("horses"))
                {
                    let method = &building.methods[index];
                    let required = data.horses_always.contains(&location.id);
                    let keeps = required
                        || owned_horse_grazing(rules, &location.land).is_some_and(|grazing| {
                            herd_draw(seed, &[&location.id, kind, "horses", "keep"]) % 1000
                                < horse_keep_chance(
                                    &rules.herd_opening,
                                    noble.map_or(0, |n| n.people),
                                    grazing,
                                )
                        });
                    if keeps {
                        let cost = u64::from(method.herding_land_size.unwrap_or(0)) * 1000;
                        let room = method
                            .herding_terrain
                            .iter()
                            .any(|terrain| terrain == "pasture")
                            && cost > 0
                            && land_budget
                                .terrains
                                .get("pasture")
                                .is_some_and(|claim| claim.can_herd(cost));
                        if room {
                            reserved_horse = Some(index);
                        } else if required {
                            return Err(missing_data(
                                format!("horses_always.{}", location.id),
                                "no pasture room for horses",
                            ));
                        }
                    }
                }
            }
            let excluded_species = ["pigs", "sheep"]
                .into_iter()
                .filter(|species| {
                    herd_draw(seed, &[&location.id, kind, species, "keep"]) % 1000
                        >= u64::from(rules.herd_opening.keep_pm)
                })
                .map(str::to_owned)
                .collect();
            let wanted_units = wanted_units
                .ok_or_else(|| missing_data("projection".into(), "capacity overflow"))?;
            openings.push(Opening {
                kind,
                units: wanted_units,
                building,
                culture: recipe_culture,
                calendar: (settled_year, settled_month),
                reserved_horse,
                excluded_species,
            });
            slots.push(slot);
        }
        let mut ground = Ground {
            land: &mut land,
            sea: remaining_sea,
            budget: shares_budget.then_some(&mut land_budget),
            free: shares_budget.then_some(free),
            hands: by_need.beside(&camp_buildings)?.0,
        };
        let herds_of = |opening: &Opening, assignment: &BuildingAssignment| {
            opening_herds(
                rules,
                &assignment.method_levels,
                opening.building,
                &assignment.herd_grazing_sums,
                seed,
                &location.id,
                noble.map_or(0, |n| n.people),
                if uses_herding_methods && opening.kind == "demesne" {
                    opening.reserved_horse.is_some()
                } else {
                    data.horses_always.contains(&location.id)
                },
            )
        };
        let kept = if uses_herding_methods {
            let kept = kept_levels(rules, &openings, &ground, &demand, &quality_pm, herds_of)?;
            let need = PlaceNeed::of(rules, &pops, noble.map_or(0, |noble| noble.people));
            with_dairy_herds(
                rules,
                &openings,
                &ground,
                &demand,
                &quality_pm,
                &need,
                &herds_of,
                kept,
            )?
        } else {
            vec![KeptLevels::default(); openings.len()]
        };
        demand.count_herds_by_month();
        demand.allow_keeping(rules, &pops, start)?;
        let camp_owner = camp_owner.filter(|_| shares_budget);
        let camps = (camp_buildings, camp_owner);
        let land_of = &location.land;
        let (placings, mut camp_buildings, camps_stand) =
            by_need.divide(&openings, kept, camps, land_of, &mut ground, &mut demand)?;
        let mut free = ground.free.take().unwrap_or_default();
        let mut hands = ground.hands.take();
        let mut pending_openings = Vec::with_capacity(openings.len());
        for ((slot, opening), placing) in slots.into_iter().zip(openings).zip(placings) {
            let site = opening.site(rules, &quality_pm);
            let assignment = placing.finish(&site)?;
            let herds = herds_of(&opening, &assignment)?;
            let counted = opening.counts_hands();
            pending_openings.push((
                (opening.kind, counted),
                opening.units,
                slot,
                assignment,
                herds,
                opening.culture,
                opening.calendar.0,
                opening.calendar.1,
            ));
        }
        // A trade must not affect the choices of any later building at this place.
        let mut settled_openings = Vec::with_capacity(pending_openings.len());
        for (
            index,
            (
                (kind, counted),
                wanted_units,
                slot,
                mut assignment,
                herds,
                recipe_culture,
                settled_year,
                settled_month,
            ),
        ) in pending_openings.into_iter().enumerate()
        {
            let building = rules
                .buildings
                .iter()
                .find(|item| item.id == kind)
                .expect("opening building definition");
            let sheep = keeps_sheep(rules, &herds);
            let left_out = |assignment: &BuildingAssignment, id: &str| {
                let mut without = assignment.without.iter();
                without.any(|method| building.methods[*method].id == id)
            };
            let mut hands = hands.as_mut().filter(|_| counted);
            if ["monastery", "nunnery"].contains(&kind) {
                for (source, companion) in [
                    (
                        if kind == "monastery" {
                            "monastic_farming"
                        } else {
                            "nunnery_farming"
                        },
                        "brewing",
                    ),
                    ("beekeeping", "mead_making"),
                ] {
                    let placed = |id: &str| {
                        building
                            .methods
                            .iter()
                            .position(|method| method.id == id)
                            .is_some_and(|index| assignment.method_levels[index] > 0)
                    };
                    if placed(source) && !placed(companion) {
                        let reason = if left_out(&assignment, companion) {
                            "no eligible hands"
                        } else if assignment.used_units == wanted_units {
                            "no unit left"
                        } else {
                            continue;
                        };
                        report.push(format!(
                            "{} {kind}: {companion} companion not placed: {reason}",
                            location.id
                        ));
                    }
                }
            }
            // A year's make of the levels as they stand, for the keeping levels of the place (CK-775).
            let make = |assignment: &BuildingAssignment| {
                opening_output_of_herds(
                    rules,
                    building,
                    (&assignment.level_records, Some(&assignment.hands)),
                    None,
                    recipe_culture.as_deref(),
                    (settled_year, settled_month),
                    &quality_pm,
                )
            };
            let keeps = demand.keeps();
            let counted_make = keeps.then(|| make(&assignment)).transpose()?;
            if sheep && assignment.used_units == wanted_units {
                trade_food_for_opening_shearing(
                    rules,
                    building,
                    &mut assignment,
                    &mut land,
                    shares_budget.then_some(&mut land_budget),
                    &quality_pm,
                    hands.as_deref_mut(),
                )?;
            }
            place_opening_shearing(rules, building, &mut assignment, wanted_units, sheep, hands)?;
            if let Some(before) = counted_make {
                let now = make(&assignment)?;
                let levels = Levels {
                    records: assignment.level_records.clone(),
                    hands: assignment.hands.clone(),
                };
                demand.turn_to(index);
                demand.end_building(rules, building, &levels, (&before, &now));
            }
            let has_shearer = building
                .methods
                .iter()
                .position(|method| method.id == "shearing")
                .is_some_and(|index| assignment.method_levels[index] > 0);
            if sheep && !has_shearer {
                let reason = if left_out(&assignment, "shearing") {
                    "no eligible hands"
                } else {
                    "no unit left"
                };
                report.push(format!(
                    "{} {kind}: sheep without shearers: {reason}",
                    location.id
                ));
            }
            let actual: u32 = assignment.method_levels.iter().sum();
            if assignment.used_units < wanted_units {
                if assignment.no_herders {
                    report.push(format!(
                        "{} {kind}: another herd not kept: no eligible hands",
                        location.id
                    ));
                }
                let reason = match assignment.short {
                    Some(Short::Need) => "a method has room, but none serves food or an unmet need",
                    Some(Short::Hands) => "no eligible hands for another level",
                    Some(Short::Room) | None => "no method has enough land or sea",
                };
                if uses_herding_methods {
                    report.push(format!(
                        "{} {kind}: cut units {} -> {} ({reason})",
                        location.id, wanted_units, assignment.used_units
                    ));
                } else {
                    report.push(format!(
                        "{} {kind}: cut levels {} -> {actual} ({reason})",
                        location.id,
                        wanted_units / 5
                    ));
                }
            }
            settled_openings.push((
                kind,
                slot,
                assignment,
                herds,
                recipe_culture,
                (settled_year, settled_month),
            ));
        }
        // Every level of the place stands: what its keeping levels make of the fresh food goes into the yearly output (CK-775).
        for (index, (kind, slot, mut assignment, herds, recipe_culture, settled)) in
            settled_openings.into_iter().enumerate()
        {
            let building = rules
                .buildings
                .iter()
                .find(|item| item.id == kind)
                .expect("opening building definition");
            let actual: u32 = assignment.method_levels.iter().sum();
            (assignment.method_suitability, assignment.herd_grazing_sums) =
                derive_level_sums(rules, building, &assignment.level_records)?;
            assignment.output = opening_output_for_records(
                rules,
                building,
                &assignment.level_records,
                recipe_culture.as_deref(),
                settled,
                &quality_pm,
            )?;
            for method in demand.keep_in_output(rules, index, &mut assignment.output) {
                report.push(format!(
                    "{} {kind}: {} has no work in the year before the start",
                    location.id, building.methods[method].id
                ));
            }
            // Its owners look forward to what the people counted for it make, as the place's count has it.
            let mut forecast = opening_output_of_herds(
                rules,
                building,
                (&assignment.level_records, Some(&assignment.hands)),
                None,
                recipe_culture.as_deref(),
                settled,
                &quality_pm,
            )?;
            demand.keep_in_output(rules, index, &mut forecast);
            for (good, quantity) in assignment.output {
                let current = production.entry(good.clone()).or_default();
                *current = (*current).checked_add(quantity).ok_or_else(|| DataError {
                    file: "projection".to_owned(),
                    entry: good,
                    problem: "annual supply overflow".to_owned(),
                })?;
            }
            if kind == "demesne"
                && data.horses_always.contains(&location.id)
                && rules
                    .herd_species
                    .iter()
                    .position(|s| s.animal == "horses")
                    .is_none_or(|i| herds[i] == 0)
            {
                return Err(missing_data(
                    format!("horses_always.{}", location.id),
                    "no pasture room for horses",
                ));
            }
            let herd_carry = vec![0; herds.len()];
            let mut opening_fleece = BTreeMap::new();
            for (species, heads) in rules.herd_species.iter().zip(&herds) {
                if !species.shearing_months.is_empty() {
                    opening_fleece.insert(
                        species.animal.clone(),
                        opening_fleece_for_payday(*heads, first_payday, &species.shearing_months)?,
                    );
                }
            }
            let opened = BuildingState {
                form: BuildingForm::WattleClay,
                condition: building_condition::StructuralCondition::default(),
                monthly_make: BTreeMap::new(),
                workers_part: crate::WorkersPart::default(),
                digging: crate::Digging::default(),
                storage: None,
                hire_carries: BTreeMap::new(),
                fuel_hands: assignment.fuel_hands,
                records_version: 0,
                planned_move: None,
                paused_owners: BTreeMap::new(),
                resumed: false,
                local_tools: crate::LocalTools::default(),
                heir: None,
                opening_owner: None,
                owner_type: None,
                abandoned: false,
                kind: kind.to_owned(),
                levels: actual,
                units: assignment.used_units,
                method_levels: assignment.method_levels,
                level_records: assignment.level_records.into(),
                herds,
                employment: vec![Employment::default(); pops.len()],
                stock: vec![0; rules.goods.len()],
                storehouse_accounts: None,
                production_carries: vec![vec![0; rules.goods.len()]; building.methods.len()],
                method_suitability: assignment.method_suitability,
                herd_grazing_sums: assignment.herd_grazing_sums,
                herd_birth_carries: herd_carry.clone(),
                herd_death_carries: herd_carry,
                recipe_state: RecipeState {
                    culture: recipe_culture,
                    fleece: opening_fleece,
                    ..RecipeState::default()
                },
                herd_product_carries: vec![
                    0;
                    rules.herd_species.iter().map(|s| s.products.len()).sum()
                ],
                wage_offers: BTreeMap::new(),
                wage_arrears: BTreeMap::new(),
                wage_current: BTreeMap::new(),

                fee_pending: vec![0; rules.goods.len()],
                last_made: Vec::new(),
                current_made: Vec::new(),
                fee_carries: Vec::new(),
                wage_history: vec![0; 12],
                paid_history: vec![0; WAGE_HISTORY_MONTHS],
                paid_years: vec![0; WAGE_HISTORY_MONTHS],
                labour_days: BTreeMap::new(),
                earnings: crate::workshop_earnings::WorkshopEarnings::default(),
            };
            *slot = Some((opened, forecast));
            let _ = (assignment.used_land, assignment.used_sea);
        }
        // The place's buildings have their levels: the year's fuel still unmet is cut in camps by need (CK-735).
        if let Some(owner) = camp_owner.filter(|_| !camps_stand) {
            camp_buildings = by_need.place_for(
                owner,
                camp_buildings,
                &mut free,
                &mut land_budget,
                &mut demand,
            )?;
        }
        if demand.fuel_lacking() > 0 && !free.left().is_empty() {
            report.push(format!(
                "{} fuel: {} thousandths of a unit short of the year's need, with free {} in reach",
                location.id,
                demand.fuel_lacking(),
                free.left().join(" and ")
            ));
        }
        for (good, quantity) in camp_buildings.iter().flat_map(|(camp, _)| &camp.output) {
            let current = production.entry(good.clone()).or_default();
            *current = (*current).checked_add(*quantity).ok_or_else(|| DataError {
                file: "projection".to_owned(),
                entry: good.clone(),
                problem: "annual supply overflow".to_owned(),
            })?;
        }
        // Estates are chosen in one order and stored in another, so each forecast keeps its building's index.
        let mut food_forecasts = Vec::<(usize, BTreeMap<String, u64>)>::new();
        for (building, forecast) in [monastery, demesne, farm].into_iter().flatten() {
            food_forecasts.push((buildings.len(), forecast));
            buildings.push(building);
        }
        // An authored wright's workshop (CK-495): levels of the one method, staffed and owned like a farm's.
        let wright_levels = override_.wright_levels.unwrap_or(defaults.wright_levels);
        if wright_levels > 0 {
            buildings.push(wright_workshop(
                rules,
                pops.len(),
                wright_levels,
                opening_recipe_culture(&pops, "wright"),
            )?);
        }
        for (kind, levels) in &override_.craft_workshops {
            buildings.push(craft_workshop(
                rules,
                pops.len(),
                kind,
                *levels,
                opening_recipe_culture(&pops, kind),
            )?);
        }
        for (assignment, owner_type) in camp_buildings {
            buildings.push(camp_building(rules, pops.len(), assignment, &owner_type)?);
        }
        held.extend(
            buildings
                .iter()
                .flat_map(|building| &building.level_records)
                .filter_map(|record| record.ore_claim.as_ref())
                .flat_map(|claim| claim.cells.iter().copied()),
        );
        let mut estate = None;
        if let Some(noble) = noble {
            // The new pops are added after every level is assigned, so the estimates that chose
            // the farm's and monastery’s methods are the ones they always saw.
            pops.push(make_pop(
                rules,
                "noble",
                &noble.culture,
                &noble.religion,
                noble.people,
            )?);
            if let Some(demesne) = buildings.iter().find(|building| building.kind == "demesne") {
                estate =
                    EstateHousehold::new(rules, &location.id, (culture, religion), &pops, demesne)?;
            }
            // It gets its size once every building stands and hires.
            if let Some(estate) = &estate {
                pops = estate.at_least()?;
            }
        }
        for building in &mut buildings {
            building
                .employment
                .resize(pops.len(), Employment::default());
        }
        // Every location has a local storehouse. Its levels go to the largest
        // unserved annual goods volume, with grain/cellar/drink tie order.
        let store_levels = authored[2];
        if store_levels > 0 {
            let kinds = storehouse_kinds(rules, &production, store_levels);
            let accounts = empty_storehouse_accounts(rules, pops.len());
            buildings.push(BuildingState {
                form: BuildingForm::WattleClay,
                condition: building_condition::StructuralCondition::default(),
                monthly_make: BTreeMap::new(),
                workers_part: crate::WorkersPart::default(),
                digging: crate::Digging::default(),
                storage: None,
                hire_carries: BTreeMap::new(),
                fuel_hands: BTreeMap::new(),
                records_version: 0,
                planned_move: None,
                paused_owners: BTreeMap::new(),
                resumed: false,
                local_tools: crate::LocalTools::default(),
                heir: None,
                opening_owner: None,
                owner_type: None,
                abandoned: false,
                kind: "storehouse".to_owned(),
                levels: store_levels,
                units: 0,
                method_levels: kinds,
                level_records: crate::LevelRecords::default(),
                herds: Vec::new(),
                employment: vec![Employment::default(); pops.len()],
                stock: storehouse_physical_stock(rules, &accounts),
                storehouse_accounts: Some(accounts),
                production_carries: Vec::new(),
                method_suitability: Vec::new(),
                herd_birth_carries: Vec::new(),
                herd_death_carries: Vec::new(),
                recipe_state: RecipeState::default(),
                herd_product_carries: Vec::new(),
                wage_offers: BTreeMap::new(),
                wage_arrears: BTreeMap::new(),
                wage_current: BTreeMap::new(),

                fee_pending: vec![0; rules.goods.len()],
                last_made: Vec::new(),
                current_made: Vec::new(),
                fee_carries: vec![vec![0; rules.goods.len()]; pops.len() + 1],
                wage_history: vec![0; 12],
                paid_history: vec![0; WAGE_HISTORY_MONTHS],
                paid_years: vec![0; WAGE_HISTORY_MONTHS],
                herd_grazing_sums: Vec::new(),
                labour_days: BTreeMap::new(),
                earnings: crate::workshop_earnings::WorkshopEarnings::default(),
            });
        }
        for (index, authored) in override_.storage.iter().enumerate() {
            buildings.push(opening_storage(
                rules,
                &pops,
                authored,
                &location.id,
                index,
            )?);
        }
        for building in &mut buildings {
            if building.storage.is_none() {
                let stone_built = data.stone_built.contains(&location.id);
                building.form = override_
                    .building_forms
                    .get(&building.kind)
                    .copied()
                    .or_else(|| {
                        data.building_forms.get(&building.kind).map(|forms| {
                            if stone_built {
                                forms.stone_built
                            } else {
                                forms.default
                            }
                        })
                    })
                    .or_else(|| BuildingForm::for_start(&building.kind))
                    .ok_or_else(|| {
                        missing_data(
                            format!("places.{}.buildings.{}", location.id, building.kind),
                            "missing starting building form",
                        )
                    })?;
            }
        }
        if let Some(estate) = estate {
            pops = estate.fitted(&buildings)?;
        }
        let held = fill_starting_employment(rules, &mut pops, &mut buildings);
        assign_opening_owners(&pops, &mut buildings);
        seed_owners_food(rules, &mut pops, &mut buildings, &food_forecasts)?;
        report.extend(place_staffing_report(rules, &location.id, &buildings)?);
        seed_unpaid_work(rules, &pops, &mut buildings, &quality_pm, first_payday)?;
        let prices_milli = rules
            .goods
            .iter()
            .map(|good| {
                good.base_price.checked_mul(1000).ok_or_else(|| DataError {
                    file: "economy rules".to_owned(),
                    entry: format!("goods.{}.base_price", good.id),
                    problem: "base price in thousandths overflows u64".to_owned(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let footprint = building_footprint(rules, &buildings)?;
        let prepared_m2 = footprint
            .checked_add(rules.buildable_base_m2)
            .ok_or_else(|| {
                missing_data(
                    format!("places.{}.prepared_m2", location.id),
                    "prepared area overflow",
                )
            })?;
        let max_buildable = max_buildable_m2(rules, rules.starting_development_pm, &location.land)?;
        if footprint > prepared_m2.min(max_buildable) {
            report.push(format!(
                "{} starts over building cap: footprint {footprint} m², prepared {prepared_m2} m², max_buildable {max_buildable} m²",
                location.id
            ));
        }
        for pop in &mut pops {
            pop.id = allocate_pop_id(&mut state.next_pop_serial)?;
            grant_opening_credit(rules, &mut state.contracts, seed, &location.id, pop)?;
        }
        let local_tools = crate::LocalTools::of(rules, &location.land);
        for building in &mut buildings {
            building.local_tools = local_tools;
        }
        state.opening_peasant_reservations.0.push(held);
        state.places.push(PlaceState {
            month_food_reference: contracts::month_food_reference(rules, &prices_milli),
            market: good_market::Market::default(),
            month_opening_prices_milli: prices_milli.clone(),
            supply_cache: supply::Cache::default(),
            supply_year: start_year,
            now: ck_sim::GameTime::from_date(Date {
                year: start_year,
                month: start_month,
                day: 1,
                hour: 0,
            })
            .map_err(|_| missing_data("scenario start".to_owned(), "invalid start date"))?,
            id: location.id.clone(),
            pops,
            buildings,
            prices_milli,
            prepared_m2,
            development_pm: rules.starting_development_pm,
            price_drift_carries: vec![0; rules.goods.len()],
            dh_months: normal.map_or_else(|| vec![0; 12], |c| c.months.to_vec()),
            dh_month_days: normal.map_or_else(
                || vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
                |c| c.month_days.to_vec(),
            ),
            dh_month_now: normal.map_or(0, |c| c.month_now),
            dh_days_now: normal.map_or(0, |c| c.days_now),
            waters: PlaceWaters::default(),
            last_market_orders: None,
            counters: CounterBuckets::for_place(rules.goods.len()),
            trade: PlaceTrade::default(),
            security: security::PlaceRecord::for_month(start_year, start_month),
            dug_ground: Vec::new(),
            opening_food: food_forecasts,
        });
    }
    Ok((state, report))
}

/// The year and month whose payday was settled last before the start.
pub(super) fn settled_month(first_payday: u8, start_year: u16, start_month: u8) -> (u16, u8) {
    let month = (first_payday + 10) % 12 + 1;
    if month == 12 && start_month != 12 {
        (start_year.saturating_sub(1).max(1), month)
    } else {
        (start_year, month)
    }
}

/// Set the food each household is forecast from what it owns: its shares of what its buildings are projected to make in a year.
pub(super) fn seed_owners_food(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    forecasts: &[(usize, BTreeMap<String, u64>)],
) -> Result<(), DataError> {
    let mut annual_food = vec![0_u64; pops.len()];
    for (building_index, output) in forecasts {
        let shares = resolve_owner_shares_for(pops, buildings, *building_index)?;
        if !shares.iter().any(|&share| share > 0) {
            continue;
        }
        for (id, units) in output {
            let kcal = rules
                .goods
                .iter()
                .find(|good| good.id == *id)
                .ok_or_else(|| missing_data("food.forecast".into(), "unknown output"))?
                .kcal;
            if kcal == 0 {
                continue;
            }
            let portions = largest_remainder(*units, &shares)
                .map_err(|error| missing_data("food.forecast".into(), error))?;
            for (total, portion) in annual_food.iter_mut().zip(portions) {
                *total =
                    total
                        .checked_add(portion.checked_mul(kcal).ok_or_else(|| {
                            missing_data("food.forecast".into(), "output overflow")
                        })?)
                        .ok_or_else(|| missing_data("food.forecast".into(), "total overflow"))?;
            }
        }
    }
    for (pop, annual) in pops.iter_mut().zip(annual_food) {
        pop.consumption.food_history = food_energy::FoodHistory::seeded(annual);
    }
    Ok(())
}

/// Give a household of the start its credit, drawn from the scenario's seed.
pub(super) fn grant_opening_credit(
    rules: &Rules,
    book: &mut contracts::ContractBook,
    seed: u64,
    place: &str,
    pop: &PopState,
) -> Result<(), DataError> {
    let entry = || format!("pop_types.{}.opening_credit_pm", pop.kind);
    let range = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == pop.kind)
        .and_then(|kind| kind.opening_credit_pm)
        .ok_or_else(|| missing_data(entry(), "opening credit range is missing"))?;
    let credit = contracts::opening_credit(seed, place, pop.id, range)
        .ok_or_else(|| missing_data(entry(), "opening credit range is invalid"))?;
    book.credit.insert(pop.id, credit);
    Ok(())
}
