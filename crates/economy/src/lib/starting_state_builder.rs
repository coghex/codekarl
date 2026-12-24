//! Assembly of the starting economy and its authored placements.

use super::{
    BTreeMap, BuildingAssignment, BuildingForm, BuildingState, CounterBuckets, DataError,
    EconomyState, Employment, Ground, KeptLevels, Opening, PlaceState, PlaceTrade, PlaceWaters,
    Placing, RecipeState, Rules, ScenarioEconomy, StartDemand, StartFuelClimate, StartLocation,
    WAGE_HISTORY_MONTHS, allocate_pop_id, assign_opening_owners, building_condition,
    building_footprint, camp_building, contracts, craft_workshop, culture_goods, derive_level_sums,
    empty_storehouse_accounts, fill_starting_employment, food_energy, good_market, herd_draw,
    horse_keep_chance, keeps_sheep, kept_levels, labourer_household_heads, land_claims,
    largest_remainder, make_pop, max_buildable_m2, mean_fertility, merge_into_cohort, missing_data,
    opening_fleece_for_payday, opening_herds, opening_output_for_records, opening_recipe_culture,
    opening_storage, owned_horse_grazing, place_camp, place_opening_shearing,
    report_unstaffed_shearers, resolve_owner_shares_for, security, seed_unpaid_work,
    starting_vacancies, storehouse_kinds, storehouse_physical_stock, supply,
    trade_food_for_opening_shearing, wright_workshop,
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
    start_month: u8,
    first_payday: u8,
    start_year: u16,
    seed: u64,
    climate: &BTreeMap<String, StartFuelClimate>,
) -> Result<(EconomyState, Vec<String>), DataError> {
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
        let quality_pm = mean_fertility(&location.land)?;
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
                mean_fertility(&location.land)?,
                shares_budget.then_some(&mut land_budget),
                calendar,
            )?;
            for (good, quantity) in &assignment.output {
                let current = production.entry(good.clone()).or_default();
                *current = (*current).checked_add(*quantity).ok_or_else(|| DataError {
                    file: "projection".to_owned(),
                    entry: good.clone(),
                    problem: "annual supply overflow".to_owned(),
                })?;
            }
            camp_buildings.push((assignment, authored.owner_type.clone()));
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
            let settled_month = (first_payday + 10) % 12 + 1;
            let settled_year = if settled_month == 12 && start_month != 12 {
                start_year.saturating_sub(1).max(1)
            } else {
                start_year
            };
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
            kept_levels(rules, &openings, &ground, &demand, quality_pm, herds_of)?
        } else {
            vec![KeptLevels::default(); openings.len()]
        };
        let mut placings = Vec::with_capacity(openings.len());
        for (opening, kept) in openings.iter().zip(kept) {
            let site = opening.site(rules, quality_pm);
            let mut placing =
                Placing::new(&site, opening.units, &mut ground, opening.reserved_horse)?;
            placing.place_kept(&site, kept, &mut ground, &mut demand)?;
            placings.push(placing);
        }
        let mut units_left = openings
            .iter()
            .zip(&placings)
            .map(|(opening, placing)| placing.free_units(opening))
            .sum::<u64>();
        let mut pending_openings = Vec::with_capacity(openings.len());
        for ((slot, opening), mut placing) in slots.into_iter().zip(openings).zip(placings) {
            let site = opening.site(rules, quality_pm);
            let free = placing.free_units(&opening);
            demand.begin_building(rules, free, units_left);
            units_left -= free;
            let herding = opening
                .building
                .methods
                .iter()
                .filter_map(|method| method.herding.clone())
                .collect();
            placing.fill(
                &site,
                opening.units,
                &mut ground,
                &mut demand,
                Some(&herding),
            )?;
            let assignment = placing.finish(&site)?;
            let herds = herds_of(&opening, &assignment)?;
            pending_openings.push((
                opening.kind,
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
        for (
            kind,
            wanted_units,
            slot,
            mut assignment,
            herds,
            recipe_culture,
            settled_year,
            settled_month,
        ) in pending_openings
        {
            let building = rules
                .buildings
                .iter()
                .find(|item| item.id == kind)
                .expect("opening building definition");
            let sheep = keeps_sheep(rules, &herds);
            if ["monastery", "nunnery"].contains(&kind) && assignment.used_units == wanted_units {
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
                        report.push(format!(
                            "{} {kind}: {companion} companion not placed: no unit left",
                            location.id
                        ));
                    }
                }
            }
            if sheep && assignment.used_units == wanted_units {
                trade_food_for_opening_shearing(
                    rules,
                    building,
                    &mut assignment,
                    &mut land,
                    shares_budget.then_some(&mut land_budget),
                    mean_fertility(&location.land)?,
                )?;
            }
            place_opening_shearing(rules, building, &mut assignment, wanted_units, sheep)?;
            let has_shearer = building
                .methods
                .iter()
                .position(|method| method.id == "shearing")
                .is_some_and(|index| assignment.method_levels[index] > 0);
            if sheep && !has_shearer {
                report.push(format!(
                    "{} {kind}: sheep without shearers: no unit left",
                    location.id
                ));
            }
            let actual = assignment.method_levels.iter().sum();
            if assignment.used_units < wanted_units {
                let reason = if assignment.cut_for_room == Some(false) {
                    "a method has room, but none serves food or an unmet need"
                } else {
                    "no method has enough land or sea"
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
            (assignment.method_suitability, assignment.herd_grazing_sums) =
                derive_level_sums(rules, building, &assignment.level_records)?;
            assignment.output = opening_output_for_records(
                rules,
                building,
                &assignment.level_records,
                recipe_culture.as_deref(),
                (settled_year, settled_month),
                mean_fertility(&location.land)?,
            )?;
            let forecast = assignment.output.clone();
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
                digging: crate::Digging::default(),
                storage: None,
                hire_carries: BTreeMap::new(),
                records_version: 0,
                planned_move: None,
                paused_owners: BTreeMap::new(),
                heir: None,
                opening_owner: None,
                owner_type: None,
                abandoned: false,
                kind: kind.to_owned(),
                levels: actual,
                units: assignment.used_units,
                method_levels: assignment.method_levels,
                level_records: assignment.level_records,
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
            let demesne = buildings.iter().find(|building| building.kind == "demesne");
            if let Some(demesne) = demesne {
                let definition = rules
                    .buildings
                    .iter()
                    .find(|item| item.id == "demesne")
                    .ok_or_else(|| {
                        missing_data("buildings.demesne".into(), "definition missing")
                    })?;
                let workers = definition
                    .methods
                    .iter()
                    .zip(&demesne.method_levels)
                    .try_fold(0_u64, |sum, (method, count)| {
                        let places: u64 = method
                            .jobs
                            .iter()
                            .filter(|job| !job.manager)
                            .map(|job| u64::from(job.places))
                            .sum();
                        sum.checked_add(places.checked_mul(u64::from(*count))?)
                    })
                    .ok_or_else(|| {
                        missing_data("nobles.labourers".into(), "job places overflow")
                    })?;
                let household = labourer_household_heads(rules, workers)?;
                if household > 0 {
                    let household = make_pop(rules, "labourer", culture, religion, household)?;
                    merge_into_cohort(&mut pops, household)?;
                }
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
                digging: crate::Digging::default(),
                storage: None,
                hire_carries: BTreeMap::new(),
                records_version: 0,
                planned_move: None,
                paused_owners: BTreeMap::new(),
                heir: None,
                opening_owner: None,
                owner_type: None,
                abandoned: false,
                kind: "storehouse".to_owned(),
                levels: store_levels,
                units: 0,
                method_levels: kinds,
                level_records: Vec::new(),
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
        fill_starting_employment(rules, &mut pops, &mut buildings);
        assign_opening_owners(&pops, &mut buildings);
        let mut annual_food = vec![0_u64; pops.len()];
        for (building_index, output) in food_forecasts {
            let shares = resolve_owner_shares_for(&pops, &mut buildings, building_index)?;
            if !shares.iter().any(|&share| share > 0) {
                continue;
            }
            for (id, units) in output {
                let kcal = rules
                    .goods
                    .iter()
                    .find(|good| good.id == id)
                    .ok_or_else(|| missing_data("food.forecast".into(), "unknown output"))?
                    .kcal;
                if kcal == 0 {
                    continue;
                }
                let portions = largest_remainder(units, &shares)
                    .map_err(|error| missing_data("food.forecast".into(), error))?;
                for (total, portion) in annual_food.iter_mut().zip(portions) {
                    *total = total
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
        for vacancy in starting_vacancies(rules, &buildings)? {
            report.push(format!("{}: {vacancy}", location.id));
        }
        report_unstaffed_shearers(rules, &location.id, &buildings, &mut report);
        seed_unpaid_work(
            rules,
            &pops,
            &mut buildings,
            mean_fertility(&location.land)?,
            first_payday,
        )?;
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
            let credit_range = rules
                .pop_types
                .iter()
                .find(|kind| kind.id == pop.kind)
                .and_then(|kind| kind.opening_credit_pm)
                .ok_or_else(|| {
                    missing_data(
                        format!("pop_types.{}.opening_credit_pm", pop.kind),
                        "opening credit range is missing",
                    )
                })?;
            let credit = contracts::opening_credit(seed, &location.id, pop.id, credit_range)
                .ok_or_else(|| {
                    missing_data(
                        format!("pop_types.{}.opening_credit_pm", pop.kind),
                        "opening credit range is invalid",
                    )
                })?;
            state.contracts.credit.insert(pop.id, credit);
        }
        state.places.push(PlaceState {
            month_food_reference: contracts::month_food_reference(rules, &prices_milli),
            market: good_market::Market::default(),
            month_opening_prices_milli: prices_milli.clone(),
            supply_cache: supply::Cache::default(),
            supply_year: start_year,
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
        });
    }
    Ok((state, report))
}
