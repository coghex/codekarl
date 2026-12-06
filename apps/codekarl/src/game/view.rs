//! The economy view (milestone 9, slice 3; design §6): an immutable, plain-data picture of every place's economy that the
//! simulation builds and the UI reads. The UI never reads the live state.
//!
//! A view is built from the state at three moments: at the start, after a load, and after each day's systems (the noon tick).
//! Each carries a revision that rises with every new view, including a load. Monthly births, deaths and overflow losses come
//! from the saved `last` counter buckets; the view does not advance the economy.
//!
//! Everything here is simulation-side code: it lives in `game/` so that the build id covers it (a change to the display rules
//! is a change to what a save means to the UI, and the numbers it derives are checked by tests).

#[cfg(test)]
use ck_economy::PopConsumption;
use ck_economy::{BuildingState, EconomyState, LandCounts, PlaceState, PopState, Rules};
use ck_sim::Date;
use std::collections::BTreeMap;

/// A pop's store, in millilitres per person (design §3.15: 720 L).
const POP_STORE_ML_PER_PERSON: u64 = 720_000;
/// A storehouse level's store, in millilitres: 50 people's worth of a pop store (design §3.18).
const STOREHOUSE_STORE_ML_PER_LEVEL: u64 = 50 * POP_STORE_ML_PER_PERSON;
/// One good's price at a place against its base price.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PriceView {
    /// The good's key.
    pub(crate) good: String,
    /// Display categories from root to this good's category.
    pub(crate) category_path: Vec<String>,
    /// Open-vocabulary data tags from the good definition, in authored order.
    pub(crate) tags: Vec<String>,
    /// The local price in thousandths of a value unit.
    pub(crate) price_milli: u64,
    /// The base price in whole value units.
    pub(crate) base: u64,
    /// Units bought in the latest daily price step, absent before the first step.
    pub(crate) bought: Option<u128>,
    /// Units offered in the latest daily price step, absent before the first step.
    pub(crate) offered: Option<u128>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StockView {
    pub(crate) good: String,
    pub(crate) amount: u64,
    pub(crate) charged_ml: u64,
    pub(crate) outside: bool,
}

/// Demographic state captured at the same revision as the rest of a pop view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DemographyView {
    pub(crate) cells: ck_economy::population::Population,
    pub(crate) weights: [i64; 10],
    pub(crate) employed: ck_economy::SexCounts,
    pub(crate) free: ck_economy::SexCounts,
    pub(crate) clothing_pm: u16,
    pub(crate) clothing_tenths: u64,
    pub(crate) clothing_days: Option<u64>,
    pub(crate) fuel_days: Option<u64>,
    pub(crate) diseases: Vec<DiseaseView>,
    pub(crate) open_month: Option<u64>,
    pub(crate) current: ck_economy::deaths::DemographyMonth,
    pub(crate) months: Vec<ck_economy::deaths::DemographyMonth>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DiseaseView {
    pub(crate) id: String,
    pub(crate) sick: u64,
    pub(crate) immune: u64,
    pub(crate) introduction_ppm: u32,
    pub(crate) work_penalty_pm: u16,
}

/// One pop, as the Pops tab shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PopView {
    pub(crate) demography: DemographyView,
    pub(crate) stock: Vec<StockView>,
    pub(crate) room_ml: u64,
    pub(crate) kind: String,
    pub(crate) culture: String,
    pub(crate) religion: String,
    pub(crate) workers: u64,
    pub(crate) dependents: u64,
    /// Workers holding a job in a building.
    pub(crate) employed: u64,
    pub(crate) jobs: Vec<(String, String, u64)>,
    /// Workers with no place.
    pub(crate) unemployed: u64,
    /// Food and nutrition measurements at the most recent noon.
    pub(crate) food_energy: FoodEnergyView,
    /// Foods held by this pop, apportioned by their share of daily hunger.
    pub(crate) food: Vec<FoodView>,
    /// The three needs, in ‰.
    pub(crate) necessities: u64,
    pub(crate) niceties: u64,
    pub(crate) luxuries: u64,
    /// Satisfaction, −100 to +100.
    pub(crate) satisfaction: i64,
    /// The satisfaction the pop drifts toward on its present needs met (the economy's baseline for it; CK-378), −100 to +100.
    pub(crate) equilibrium: i64,
    /// Births and deaths in the month completed by the last counter rollover.
    pub(crate) births: u64,
    pub(crate) deaths: u64,
    /// People assigned to basic building housing by the pure housing fill.
    pub(crate) basic_housing: u64,
    /// People assigned to makeshift natural shelter by the pure housing fill.
    pub(crate) makeshift_housing: u64,
    /// Crowding in per-mille, absent for an empty pop.
    pub(crate) crowding_pm: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FoodEnergyView {
    pub(crate) sustainability_pm: Option<u64>,
    pub(crate) eaten_kcal: u64,
    pub(crate) burn_kcal: u64,
    pub(crate) protein_pm: u16,
    pub(crate) nutrients_pm: [u16; 5],
    pub(crate) necessity_parts_pm: [u16; 4],
    pub(crate) necessity_weights_pm: [u16; 4],
    pub(crate) nicety_parts_pm: [u16; 2],
    pub(crate) status_thresholds_pm: [u16; 9],
    pub(crate) nutrient_thresholds_pm: [u16; 5],
    pub(crate) cold_pm: Option<u64>,
    pub(crate) adult_weight_pm: Option<u64>,
    pub(crate) year: Vec<(u16, u8, u64)>,
}

impl Default for FoodEnergyView {
    fn default() -> Self {
        Self {
            sustainability_pm: None,
            eaten_kcal: 0,
            burn_kcal: 0,
            protein_pm: 0,
            nutrients_pm: [1000; 5],
            necessity_parts_pm: [0; 4],
            necessity_weights_pm: [500, 100, 150, 250],
            nicety_parts_pm: [0; 2],
            status_thresholds_pm: [900, 600, 1100, 20, 100, 500, 850, 500, 250],
            nutrient_thresholds_pm: [300, 400, 500, 500, 400],
            cold_pm: None,
            adult_weight_pm: None,
            year: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FoodView {
    pub(crate) good: String,
    pub(crate) units: u64,
    pub(crate) unit: String,
    pub(crate) share_pm: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WageView {
    pub(crate) month: u8,
    pub(crate) year: Option<u16>,
    pub(crate) wage_milli: u64,
    pub(crate) paid: Option<u64>,
}

/// One herd: a species' head count against its maximum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HerdView {
    pub(crate) species: String,
    pub(crate) head: u64,
    pub(crate) maximum: u64,
}

/// One building, as the Buildings tab shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BuildingView {
    pub(crate) stock: Vec<StockView>,
    pub(crate) made: Vec<(String, u64)>,
    pub(crate) kind: String,
    pub(crate) levels: u64,
    pub(crate) has_methods: bool,
    pub(crate) units: u64,
    pub(crate) free_units: u64,
    /// The levels of each method that has any, in method order.
    pub(crate) methods: Vec<(String, u64, u64)>,
    /// Paid positions held, and positions open.
    pub(crate) filled: u64,
    pub(crate) open: u64,
    pub(crate) jobs: Vec<(String, u64, u64)>,
    /// Committed monthly offers for held jobs, in thousandths of value.
    pub(crate) offers: Vec<(String, u64)>,
    pub(crate) abandoned: bool,
    pub(crate) paused: bool,
    pub(crate) herds: Vec<HerdView>,
    pub(crate) store_used_ml: u64,
    pub(crate) store_capacity_ml: u64,
    pub(crate) storage_method: Option<String>,
    pub(crate) storage_owner_type: Option<String>,
    pub(crate) storage_receipt_limit_ml: Option<u64>,
    pub(crate) storage_owners: Vec<(u64, u64)>,
    /// The mean of the building's last twelve monthly wages in thousandths.
    pub(crate) wage: u64,
    /// Twelve calendar-month payday records, newest first.
    pub(crate) wages: Vec<WageView>,
    /// Occupants assigned to this building by the pure housing fill.
    pub(crate) housing_occupants: u64,
}

/// One place's economy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PlaceView {
    pub(crate) id: String,
    pub(crate) temperature: Option<(i64, u8, i64)>,
    pub(crate) wind: Option<(i64, String)>,
    pub(crate) workers: u64,
    pub(crate) dependents: u64,
    /// Food for the year across household burns, in per-mille.
    pub(crate) sustainability_pm: Option<u64>,
    pub(crate) food_year: Vec<(u16, u8, u64)>,
    pub(crate) food_status_thresholds_pm: [u16; 9],
    pub(crate) storage_used_ml: u64,
    pub(crate) storage_capacity_ml: u64,
    pub(crate) prices: Vec<PriceView>,
    pub(crate) land: LandView,
    pub(crate) last_month: LastMonthView,
    /// Goods lost to overflow in the month completed by the last counter rollover.
    pub(crate) overflow_lost: u64,
    /// Projected annual crop, fish and milk food, in hundredths of a person-day,
    /// at full staffing and the building's current herd.
    pub(crate) projected_yield: u64,
    /// Whether the place has an economy at all: pops or buildings. A place of nobody has nothing for a map mode to show.
    pub(crate) has_economy: bool,
    pub(crate) footprint_m2: u64,
    pub(crate) prepared_m2: u64,
    pub(crate) max_buildable_m2: u64,
    pub(crate) development_pm: u32,
    pub(crate) farmland_quality_pm: u16,
    pub(crate) field_room: u64,
    /// Basic housing capacity and occupants, including overflow.
    pub(crate) basic_housing_capacity: u64,
    pub(crate) basic_housing_occupants: u64,
    /// Natural makeshift shelter capacity and occupants, including overflow.
    pub(crate) makeshift_housing_capacity: u64,
    pub(crate) makeshift_housing_occupants: u64,
    /// Whole-place crowding in per-mille.
    pub(crate) crowding_pm: u64,
    pub(crate) pops: Vec<PopView>,
    pub(crate) buildings: Vec<BuildingView>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LandView {
    pub(crate) usable: BTreeMap<String, u32>,
    pub(crate) land: BTreeMap<String, u32>,
    pub(crate) sea: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GoodCounterView {
    pub(crate) good: String,
    pub(crate) units: u64,
    pub(crate) value_milli: Option<u128>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LastMonthView {
    pub(crate) closed: bool,
    pub(crate) produced: Vec<GoodCounterView>,
    pub(crate) used_by_pops: Vec<GoodCounterView>,
    pub(crate) lost: Vec<GoodCounterView>,
}

/// Every place's view, in scenario-file order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EconomyView {
    pub(crate) places: Vec<PlaceView>,
    /// The live characters at this revision (CK-375): they are built with the places, so they share its revision.
    pub(crate) characters: super::character_view::CharacterView,
}

impl EconomyView {
    /// The view of the place called `id`.
    pub(crate) fn place(&self, id: &str) -> Option<&PlaceView> {
        self.places.iter().find(|place| place.id == id)
    }

    /// The stockpile map mode's value of each place, in scenario order: stored volume against capacity in thousandths, or
    /// [`ck_map::MODE_UNCOLOURED`] for a place with no capacity (design §3.22).
    pub(crate) fn stockpile_values(&self) -> Vec<u16> {
        self.places
            .iter()
            .map(|place| ck_map::stockpile_value(place.storage_used_ml, place.storage_capacity_ml))
            .collect()
    }

    /// The yield map mode's value of each place, in scenario order: the projected annual yield relative to the other places, red at
    /// the least and green at the most (design §3.22). A place with no economy is [`ck_map::MODE_UNCOLOURED`] and sets neither end.
    pub(crate) fn yield_values(&self) -> Vec<u16> {
        let yields: Vec<Option<u64>> = self
            .places
            .iter()
            .map(|place| place.has_economy.then_some(place.projected_yield))
            .collect();
        ck_map::yield_values(&yields)
    }
}

/// The view of `state` for the scenario's `place_ids`, in that order. A place the state has no row for (a scenario with no
/// economy data, or one the data leaves out) is a place of nobody, with nothing in it. `rules` is `None` for a scenario with
/// no economy data, which has no rows either.
#[cfg(test)]
pub(crate) fn build(
    rules: Option<&Rules>,
    state: &EconomyState,
    place_ids: &[String],
    date: Date,
) -> EconomyView {
    build_with_land(rules, state, place_ids, &BTreeMap::new(), date)
}

#[cfg(test)]
pub(crate) fn build_with_land(
    rules: Option<&Rules>,
    state: &EconomyState,
    place_ids: &[String],
    land_by_place: &BTreeMap<String, LandCounts>,
    date: Date,
) -> EconomyView {
    build_with_census(rules, state, place_ids, land_by_place, date, None)
}

pub(crate) fn build_with_census(
    rules: Option<&Rules>,
    state: &EconomyState,
    place_ids: &[String],
    land_by_place: &BTreeMap<String, LandCounts>,
    date: Date,
    census: Option<&BTreeMap<String, Vec<ck_economy::population::Population>>>,
) -> EconomyView {
    let places = place_ids
        .iter()
        .map(|id| {
            let row = state.places.iter().find(|place| &place.id == id);
            match (rules, row) {
                (Some(rules), Some(row)) => place_view(
                    rules,
                    row,
                    ck_economy::contracts::PlaceEstateLocks::snapshot(row, &state.contracts)
                        .filter(|locks| !locks.is_empty())
                        .and_then(|locks| locks.supply_view(row))
                        .as_ref()
                        .unwrap_or(row),
                    land_by_place.get(id),
                    date,
                    census.and_then(|all| all.get(id)).map(Vec::as_slice),
                ),
                _ => PlaceView {
                    id: id.clone(),
                    ..PlaceView::default()
                },
            }
        })
        .collect();
    EconomyView {
        places,
        characters: super::character_view::CharacterView::default(),
    }
}

fn size_of(pop: &PopState) -> u64 {
    pop.workers.saturating_add(pop.dependents)
}

fn volume_ml(rules: &Rules, stock: &[u64]) -> u64 {
    rules
        .goods
        .iter()
        .zip(stock)
        .fold(0_u64, |sum, (good, units)| {
            sum.saturating_add(units.saturating_mul(if good.stacked_outside {
                0
            } else {
                good.volume_ml
            }))
        })
}

fn stock_view(rules: &Rules, stock: &[u64]) -> Vec<StockView> {
    rules
        .goods
        .iter()
        .zip(stock)
        .filter(|(_, amount)| **amount > 0)
        .map(|(good, amount)| StockView {
            good: good.id.clone(),
            amount: *amount,
            charged_ml: if good.stacked_outside {
                0
            } else {
                amount.saturating_mul(good.volume_ml)
            },
            outside: good.stacked_outside,
        })
        .collect()
}

fn pop_view(
    rules: &Rules,
    place: &PlaceState,
    food_supply: &PlaceState,
    index: usize,
    housing: Option<&ck_economy::PopHousing>,
    named: Option<&ck_economy::population::Population>,
    date: Date,
) -> PopView {
    let pop = &place.pops[index];
    let employed = place
        .buildings
        .iter()
        .filter_map(|building| building.employment.get(index))
        .fold(0_u64, |sum, employment| {
            sum.saturating_add(employment.workers)
        });
    let mut jobs = Vec::new();
    for building in &place.buildings {
        let Some(definition) = rules.buildings.iter().find(|kind| kind.id == building.kind) else {
            continue;
        };
        let levels = if definition.methods.is_empty() {
            vec![building.levels]
        } else {
            ck_economy::working_method_levels(building).unwrap_or_default()
        };
        if let Ok(pools) = ck_economy::building_job_pools(definition, &levels) {
            for pool in pools {
                let count = building
                    .employment
                    .get(index)
                    .and_then(|entry| entry.jobs.get(&pool.job.id))
                    .copied()
                    .unwrap_or(0);
                if count > 0 {
                    jobs.push((building.kind.clone(), pool.job.id, count));
                }
            }
        }
    }
    let demography = demographic_view(rules, place, index, named);
    let (employed, unemployed) = if named.is_some() {
        (
            demography
                .employed
                .men
                .saturating_add(demography.employed.women),
            demography.free.men.saturating_add(demography.free.women),
        )
    } else {
        (employed, pop.workers.saturating_sub(employed))
    };
    PopView {
        demography,
        stock: stock_view(rules, &pop.stock),
        room_ml: size_of(pop).saturating_mul(POP_STORE_ML_PER_PERSON),
        kind: pop.kind.clone(),
        culture: pop.culture.clone(),
        religion: pop.religion.clone(),
        workers: pop.workers,
        dependents: pop.dependents,
        employed,
        jobs,
        unemployed,
        food_energy: food_energy_view(rules, food_supply, index, date),
        food: food_view(rules, pop),
        necessities: u64::from(pop.consumption.necessities_pm),
        niceties: u64::from(pop.consumption.niceties_pm),
        luxuries: u64::from(pop.consumption.luxuries_pm),
        satisfaction: i64::from(pop.consumption.satisfaction),
        equilibrium: ck_economy::satisfaction_equilibrium(rules, pop)
            .unwrap_or_else(|| i64::from(pop.consumption.satisfaction)),
        births: pop.counters.last.births,
        deaths: pop.counters.last.deaths,
        basic_housing: housing.map_or(0, |housing| housing.basic),
        makeshift_housing: housing.map_or(0, |housing| housing.makeshift),
        crowding_pm: housing.and_then(|housing| housing.crowding_pm),
    }
}

fn food_energy_view(rules: &Rules, place: &PlaceState, index: usize, date: Date) -> FoodEnergyView {
    use ck_economy::population::{Sex, Stage};
    use num_bigint::BigInt;
    let pop = &place.pops[index];
    let c = &pop.consumption;
    let whole =
        |value: &num_rational::BigRational| u64::try_from(value.to_integer()).unwrap_or(u64::MAX);
    let sustainability_pm = c
        .sustainability
        .as_ref()
        .map(|value| whole(&(value * BigInt::from(1000))));
    let mut nutrients_pm = [1000_u16; 5];
    for stage in [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ] {
        for sex in [Sex::Man, Sex::Woman] {
            if pop.cells.cell_count(sex, stage) == 0 {
                continue;
            }
            let index = ck_economy::deaths::DeathPlans::index(sex, stage);
            for (result, value) in nutrients_pm.iter_mut().zip(&c.nutrients[index].values) {
                *result = (*result).min(u16::try_from(value.to_integer()).unwrap_or(1000));
            }
        }
    }
    let cold_pm = pop.cold_state.icon_completed.as_ref().and_then(|pair| {
        if pair[1] == num_rational::BigRational::from_integer(0.into()) {
            None
        } else {
            Some(whole(&(&pair[0] * BigInt::from(1000) / &pair[1])))
        }
    });
    let adult_weight_pm = [Stage::Adult, Stage::Disabled]
        .into_iter()
        .flat_map(|stage| {
            [Sex::Man, Sex::Woman]
                .into_iter()
                .map(move |sex| (stage, sex))
        })
        .filter(|&(stage, sex)| pop.cells.cell_count(sex, stage) > 0)
        .map(|(stage, sex)| {
            u64::try_from(
                pop.cell_weights.cells[ck_economy::deaths::DeathPlans::index(sex, stage)].value()
                    / 1000,
            )
            .unwrap_or(0)
        })
        .min();
    FoodEnergyView {
        sustainability_pm,
        eaten_kcal: whole(&c.last_food_eaten),
        burn_kcal: whole(&c.last_food_burn),
        protein_pm: c.protein_pm,
        nutrients_pm,
        necessity_parts_pm: c.necessity_parts_pm,
        necessity_weights_pm: rules.food_energy.necessities_weights_pm,
        nicety_parts_pm: c.nicety_parts_pm,
        status_thresholds_pm: rules.food_energy.status_thresholds_pm,
        nutrient_thresholds_pm: [
            rules.food_energy.scurvy_status_pm[2],
            rules.food_energy.vulnerability_threshold_pm[0],
            rules.food_energy.anaemia_threshold_pm,
            rules.food_energy.iodine_threshold_pm,
            rules.food_energy.rickets_threshold_pm,
        ],
        cold_pm,
        adult_weight_pm,
        year: ck_economy::food_energy::year_projection(rules, place, index, date)
            .unwrap_or_default()
            .into_iter()
            .map(|(year, month, score)| (year, month, whole(&(score * BigInt::from(1000)))))
            .collect(),
    }
}

fn demographic_view(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    named: Option<&ck_economy::population::Population>,
) -> DemographyView {
    let pop = &place.pops[index];
    let (employed, free) = named
        .and_then(|named| ck_economy::place_ageing::home_workforce(rules, place, index, named))
        .unwrap_or_default();
    let diseases = disease_views(rules, place, index);
    let clothing_held = ck_economy::clothing::holding_with_accounts(rules, place, index).ok();
    let clothing_days = clothing_held
        .zip(pop.workers.checked_add(pop.dependents))
        .and_then(|(held, people)| {
            (people > 0)
                .then(|| u64::try_from((held / (u128::from(people) * 10)).min(365)).ok())
                .flatten()
        });
    DemographyView {
        cells: pop.cells.clone(),
        weights: std::array::from_fn(|i| pop.cell_weights.cells[i].value()),
        employed,
        free,
        clothing_pm: pop.clothing_state.condition_pm,
        clothing_tenths: clothing_held.map_or(0, |n| u64::try_from(n).unwrap_or(u64::MAX)),
        clothing_days,
        fuel_days: ck_economy::fuel::holding_days(rules, place, index),
        diseases,
        open_month: pop.demography.open_month,
        current: pop.demography.current.clone(),
        months: pop.demography.months.clone(),
    }
}

fn disease_views(rules: &Rules, place: &PlaceState, index: usize) -> Vec<DiseaseView> {
    let pop = &place.pops[index];
    let rows = place
        .trade
        .jobs
        .iter()
        .filter_map(|job| job.hands.as_ref())
        .filter(|hands| hands.pop as usize == index)
        .flat_map(|hands| &hands.rows)
        .chain(
            place
                .trade
                .expeditions
                .iter()
                .flat_map(|trip| &trip.groups)
                .filter(|group| group.pop as usize == index)
                .flat_map(|group| &group.rows),
        );
    let away = rows.collect::<Vec<_>>();
    rules
        .diseases
        .disease
        .iter()
        .map(|rule| {
            let plague = rule.id == "plague_bubonic" || rule.id == "plague_pneumonic";
            let (sick, immune, introduction_ppm) = if plague {
                let sick = pop
                    .disease_state
                    .plague
                    .iter()
                    .map(|cell| {
                        if rule.id == "plague_bubonic" {
                            cell.bubonic
                        } else {
                            cell.pneumonic
                        }
                    })
                    .sum::<u64>()
                    + away
                        .iter()
                        .map(|row| row.plague[if rule.id == "plague_bubonic" { 1 } else { 2 }])
                        .sum::<u64>();
                let immune = pop
                    .disease_state
                    .plague
                    .iter()
                    .map(|cell| cell.immune)
                    .sum::<u64>()
                    + away.iter().map(|row| row.plague[3]).sum::<u64>();
                (
                    sick,
                    immune,
                    pop.disease_state.plague_introduction_ppm
                        [usize::from(rule.id == "plague_pneumonic")],
                )
            } else if let Some(track) = pop.disease_state.diseases.get(&rule.id) {
                let sick = track.cells.iter().map(|cell| cell.infected).sum::<u64>()
                    + away
                        .iter()
                        .filter_map(|row| row.disease.get(&rule.id))
                        .map(|row| row[1])
                        .sum::<u64>();
                let immune = track.cells.iter().map(|cell| cell.immune).sum::<u64>()
                    + away
                        .iter()
                        .filter_map(|row| row.disease.get(&rule.id))
                        .map(|row| row[2])
                        .sum::<u64>();
                (sick, immune, track.introduction_ppm)
            } else {
                (0, 0, 0)
            };
            DiseaseView {
                id: rule.id.clone(),
                sick,
                immune,
                introduction_ppm,
                work_penalty_pm: rule.work_penalty_pm,
            }
        })
        .collect()
}

fn food_view(rules: &Rules, pop: &PopState) -> Vec<FoodView> {
    let eligible = rules
        .goods
        .iter()
        .zip(&pop.stock)
        .enumerate()
        .filter_map(|(index, (good, &units))| {
            let pantry = pop.consumption.pantry_kcal.get(index).copied().unwrap_or(0);
            let kcal = u128::from(good.kcal)
                .saturating_mul(u128::from(units))
                .saturating_add(u128::from(pantry));
            (kcal > 0).then_some((good, units, kcal))
        })
        .collect::<Vec<_>>();
    let total = eligible
        .iter()
        .fold(0_u128, |sum, (_, _, kcal)| sum.saturating_add(*kcal));
    if total == 0 {
        return Vec::new();
    }
    eligible
        .into_iter()
        .map(|(good, units, kcal)| FoodView {
            good: good.id.clone(),
            units,
            unit: good.unit.clone(),
            share_pm: u64::try_from(kcal * 1000 / total).unwrap_or(u64::MAX),
        })
        .collect()
}

fn building_capacity_ml(rules: &Rules, building: &BuildingState) -> u64 {
    if building.kind == "storehouse" {
        return u64::from(building.levels).saturating_mul(STOREHOUSE_STORE_ML_PER_LEVEL);
    }
    ck_economy::store_capacity_ml(rules, building)
        .map(|capacity| u64::try_from(capacity).unwrap_or(u64::MAX))
        .unwrap_or_default()
}

/// A building's projected annual crop, fish and milk food at full staffing,
/// in kcal.
fn projected_yield(
    rules: &Rules,
    building: &BuildingState,
    mean_fertility_pm: u16,
    date: Date,
) -> u64 {
    let Some(definition) = rules
        .buildings
        .iter()
        .find(|candidate| candidate.id == building.kind)
    else {
        return 0;
    };
    let mut total = 0_u128;
    for (index, method) in definition.methods.iter().enumerate() {
        if building
            .method_levels
            .get(index)
            .is_none_or(|levels| *levels == 0)
        {
            continue;
        }
        for (good_id, annual) in &method.annual_output {
            if ck_economy::herd_supplies(rules, definition, good_id) {
                continue;
            }
            let Some((good_index, good)) = rules
                .goods
                .iter()
                .enumerate()
                .find(|(_, good)| &good.id == good_id)
            else {
                continue;
            };
            let suitability = building
                .method_suitability
                .get(index)
                .and_then(|row| row.get(good_index))
                .copied()
                .unwrap_or(0);
            let (fertility, fertility_reference) = if method.resource == "usable_land" {
                (
                    u128::from(mean_fertility_pm),
                    u128::from(rules.fertility_reference_pm),
                )
            } else {
                (
                    u128::from(rules.fertility_reference_pm),
                    u128::from(rules.fertility_reference_pm),
                )
            };
            let units = u128::from(*annual) * u128::from(suitability) * fertility
                / (1000 * fertility_reference);
            total = total.saturating_add(units * u128::from(good.kcal));
        }
    }
    total = total.saturating_add(u128::from(
        ck_economy::recipe::projected_milk_food(rules, building, date.year, date.month)
            .unwrap_or(0),
    ));
    u64::try_from(total).unwrap_or(u64::MAX)
}

fn building_methods(
    definition: Option<&ck_economy::BuildingType>,
    building: &BuildingState,
) -> Vec<(String, u64, u64)> {
    definition
        .map(|definition| {
            definition
                .methods
                .iter()
                .zip(&building.method_levels)
                .enumerate()
                .filter(|(_, (_, levels))| **levels > 0)
                .map(|(index, (method, levels))| {
                    let paused = building
                        .level_records
                        .iter()
                        .filter(|record| record.paused && record.method as usize == index)
                        .count() as u64;
                    (method.id.clone(), u64::from(*levels), paused)
                })
                .collect()
        })
        .unwrap_or_default()
}

#[expect(
    clippy::too_many_lines,
    reason = "The building view collects the complete display snapshot."
)]
fn building_view(
    rules: &Rules,
    building: &BuildingState,
    housing_occupants: u64,
    date: Date,
) -> BuildingView {
    let definition = rules
        .buildings
        .iter()
        .find(|candidate| candidate.id == building.kind);
    let methods = building_methods(definition, building);
    let jobs = definition
        .and_then(|definition| {
            let levels = if definition.methods.is_empty() {
                vec![building.levels]
            } else {
                ck_economy::working_method_levels(building).ok()?
            };
            ck_economy::building_job_pools(definition, &levels).ok()
        })
        .unwrap_or_default()
        .into_iter()
        .map(|pool| {
            let filled = building.employment.iter().fold(0_u64, |sum, entry| {
                sum.saturating_add(entry.jobs.get(&pool.job.id).copied().unwrap_or(0))
            });
            (pool.job.id, filled, pool.places)
        })
        .collect::<Vec<_>>();
    let positions = jobs
        .iter()
        .fold(0_u64, |sum, (_, _, places)| sum.saturating_add(*places));
    let filled = jobs
        .iter()
        .fold(0_u64, |sum, (_, filled, _)| sum.saturating_add(*filled));
    let offers = held_offers(building, &jobs);
    let maxima = ck_economy::herd_maximums(rules, building).unwrap_or_default();
    let herds = rules
        .herd_species
        .iter()
        .zip(&building.herds)
        .zip(maxima)
        .filter_map(|((species, head), maximum)| {
            maximum.map(|maximum| HerdView {
                species: species.animal.clone(),
                head: *head,
                maximum,
            })
        })
        .collect();
    BuildingView {
        stock: stock_view(rules, &building.stock),
        made: rules
            .goods
            .iter()
            .zip(&building.last_made)
            .filter(|(_, n)| **n > 0)
            .map(|(good, n)| (good.id.clone(), *n))
            .collect(),
        kind: building.kind.clone(),
        levels: u64::from(building.levels),
        has_methods: definition.is_some_and(|item| !item.methods.is_empty()),
        units: u64::from(building.units),
        free_units: u64::from(building.units).saturating_sub(definition.map_or(0, |item| {
            item.methods
                .iter()
                .zip(&building.method_levels)
                .map(|(method, levels)| u64::from(method.size_units) * u64::from(*levels))
                .sum()
        })),
        methods,
        filled,
        open: positions.saturating_sub(filled),
        jobs,
        offers,
        abandoned: building.abandoned,
        paused: !building.abandoned
            && !building.level_records.is_empty()
            && building.level_records.iter().all(|record| record.paused),
        herds,
        store_used_ml: volume_ml(rules, &building.stock),
        store_capacity_ml: building_capacity_ml(rules, building),
        storage_method: building
            .storage
            .as_ref()
            .map(|storage| storage.method.clone()),
        storage_owner_type: building
            .storage
            .as_ref()
            .map(|storage| storage.owner_type.clone()),
        storage_receipt_limit_ml: building.storage.as_ref().map(|_| {
            ck_economy::receipt_capacity_ml(rules, building)
                .map(|limit| u64::try_from(limit).unwrap_or(u64::MAX))
                .unwrap_or_default()
        }),
        storage_owners: Vec::new(),
        wage: if building.storehouse_accounts.is_some() {
            building.posted_wage()
        } else {
            0
        },
        wages: if building.storehouse_accounts.is_some() {
            wage_views(building, date)
        } else {
            Vec::new()
        },
        housing_occupants,
    }
}

fn held_offers(building: &BuildingState, jobs: &[(String, u64, u64)]) -> Vec<(String, u64)> {
    jobs.iter()
        .filter(|(_, filled, _)| *filled > 0)
        .filter_map(|(id, _, _)| {
            building
                .wage_offers
                .get(id)
                .map(|offer| (id.clone(), *offer))
        })
        .collect()
}

fn wage_views(building: &BuildingState, date: Date) -> Vec<WageView> {
    let newest = if date.day > 1 || date.hour > super::core::ECONOMY_HOUR {
        date.month
    } else if date.month == 1 {
        12
    } else {
        date.month - 1
    };
    (0_u16..12)
        .map(|offset| {
            let month = u8::try_from((u16::from(newest) + 11 - offset) % 12 + 1)
                .expect("the month is in 1..=12");
            let index = usize::from(month - 1);
            let year = building
                .paid_years
                .get(index)
                .copied()
                .filter(|year| *year != 0);
            WageView {
                month,
                year,
                wage_milli: building.wage_history.get(index).copied().unwrap_or(0),
                paid: year.and_then(|_| building.paid_history.get(index).copied()),
            }
        })
        .collect()
}

#[expect(
    clippy::too_many_lines,
    reason = "A place view keeps its immutable economy totals, derived land values and per-building projections together."
)]
fn place_view(
    rules: &Rules,
    place: &PlaceState,
    food_supply: &PlaceState,
    land: Option<&LandCounts>,
    date: Date,
    named: Option<&[ck_economy::population::Population]>,
) -> PlaceView {
    let mean_fertility_pm = land
        .and_then(|land| ck_economy::mean_fertility(land).ok())
        .unwrap_or(rules.fertility_reference_pm);
    let shelter = land
        .and_then(|land| ck_economy::natural_shelter(rules, land).ok())
        .unwrap_or_default();
    let housing = ck_economy::housing_fill(rules, place, shelter).ok();
    let pops: Vec<PopView> = (0..place.pops.len())
        .map(|index| {
            pop_view(
                rules,
                place,
                food_supply,
                index,
                housing.as_ref().and_then(|fill| fill.pops.get(index)),
                named.and_then(|rows| rows.get(index)),
                date,
            )
        })
        .collect();
    let mut buildings: Vec<BuildingView> = place
        .buildings
        .iter()
        .enumerate()
        .map(|(index, building)| {
            building_view(
                rules,
                building,
                housing
                    .as_ref()
                    .and_then(|fill| fill.building_occupants.get(index))
                    .copied()
                    .unwrap_or_default(),
                date,
            )
        })
        .collect();
    if place
        .buildings
        .iter()
        .any(|building| building.storage.is_some())
    {
        let mut ownership = place.clone();
        for (index, building) in buildings.iter_mut().enumerate() {
            if building.storage_method.is_some()
                && let Ok(shares) = ck_economy::resolve_owner_shares(&mut ownership, index)
            {
                building.storage_owners = shares
                    .into_iter()
                    .enumerate()
                    .filter_map(|(pop, share)| {
                        (share > 0).then_some((
                            u64::try_from(pop).unwrap_or(u64::MAX).saturating_add(1),
                            share,
                        ))
                    })
                    .collect();
            }
        }
    }
    let workers = place
        .pops
        .iter()
        .fold(0_u64, |sum, pop| sum.saturating_add(pop.workers));
    let dependents = place
        .pops
        .iter()
        .fold(0_u64, |sum, pop| sum.saturating_add(pop.dependents));
    let pops_used = place.pops.iter().fold(0_u64, |sum, pop| {
        sum.saturating_add(volume_ml(rules, &pop.stock))
    });
    let buildings_used = buildings.iter().fold(0_u64, |sum, building| {
        sum.saturating_add(building.store_used_ml)
    });
    let capacity = buildings.iter().fold(
        workers
            .saturating_add(dependents)
            .saturating_mul(POP_STORE_ML_PER_PERSON),
        |sum, building| sum.saturating_add(building.store_capacity_ml),
    );
    let prices = rules
        .goods
        .iter()
        .enumerate()
        .filter_map(|(index, good)| {
            let entry = place.market.0.get(&u32::try_from(index).ok()?)?;
            Some(PriceView {
                good: good.id.clone(),
                category_path: {
                    let mut path = Vec::new();
                    let mut next = Some(good.category.as_str());
                    while let Some(id) = next {
                        path.push(id.to_owned());
                        next = rules
                            .categories
                            .iter()
                            .find(|category| category.id == id)
                            .and_then(|category| category.parent.as_deref());
                    }
                    path.reverse();
                    path
                },
                tags: good.tags.clone(),
                price_milli: entry.price_milli,
                base: good.base_price,
                bought: place
                    .last_market_orders
                    .as_ref()
                    .and_then(|orders| orders.buy_units.get(index).copied()),
                offered: place
                    .last_market_orders
                    .as_ref()
                    .and_then(|orders| orders.sell_units.get(index).copied()),
            })
        })
        .collect();
    let land_view = land.map_or_else(LandView::default, |counts| LandView {
        usable: counts.fertile_cells_by_terrain.clone(),
        land: counts.land_cells.clone(),
        sea: counts.sea,
    });
    let last_month = if place.counters.closed {
        let entries = |units: &[u64], values: Option<&[u128]>| {
            rules
                .goods
                .iter()
                .enumerate()
                .filter_map(|(index, good)| {
                    let units = units.get(index).copied().unwrap_or_default();
                    (units > 0).then(|| GoodCounterView {
                        good: good.id.clone(),
                        units,
                        value_milli: values.and_then(|values| values.get(index).copied()),
                    })
                })
                .collect()
        };
        LastMonthView {
            closed: true,
            produced: entries(
                &place.counters.last.produced,
                Some(&place.counters.last.produced_value_milli),
            ),
            used_by_pops: entries(
                &place.counters.last.used_by_pops,
                Some(&place.counters.last.used_by_pops_value_milli),
            ),
            lost: entries(&place.counters.last.lost, None),
        }
    } else {
        LastMonthView::default()
    };
    let (available, burn) = place
        .pops
        .iter()
        .filter_map(|pop| {
            pop.consumption.sustainability.as_ref().map(|s| {
                (
                    s * &pop.consumption.last_food_burn,
                    pop.consumption.last_food_burn.clone(),
                )
            })
        })
        .fold(
            (
                num_rational::BigRational::from_integer(0.into()),
                num_rational::BigRational::from_integer(0.into()),
            ),
            |(a, b), (x, y)| (a + x, b + y),
        );
    let sustainability_pm = if burn == num_rational::BigRational::from_integer(0.into()) {
        None
    } else {
        Some(
            u64::try_from((available * num_bigint::BigInt::from(1000) / burn).to_integer())
                .unwrap_or(u64::MAX),
        )
    };
    let mut food_year = Vec::new();
    for index in 0..12 {
        let mut weighted = 0_u128;
        let mut total = 0_u128;
        let mut date = None;
        for pop in &pops {
            if let Some(&(year, month, score)) = pop.food_energy.year.get(index) {
                let weight = u128::from(pop.food_energy.burn_kcal);
                weighted = weighted.saturating_add(u128::from(score).saturating_mul(weight));
                total = total.saturating_add(weight);
                date = Some((year, month));
            }
        }
        if let (Some((year, month)), true) = (date, total > 0) {
            food_year.push((
                year,
                month,
                u64::try_from(weighted / total).unwrap_or(u64::MAX),
            ));
        }
    }
    PlaceView {
        id: place.id.clone(),
        temperature: None,
        wind: None,
        workers,
        dependents,
        sustainability_pm,
        food_year,
        food_status_thresholds_pm: rules.food_energy.status_thresholds_pm,
        storage_used_ml: pops_used.saturating_add(buildings_used),
        storage_capacity_ml: capacity,
        prices,
        land: land_view,
        last_month,
        overflow_lost: place.counters.last.losses,
        projected_yield: place.buildings.iter().fold(0_u64, |sum, building| {
            sum.saturating_add(projected_yield(rules, building, mean_fertility_pm, date))
        }),
        has_economy: !place.pops.is_empty() || !place.buildings.is_empty(),
        footprint_m2: ck_economy::building_footprint(rules, &place.buildings).unwrap_or_default(),
        prepared_m2: place.prepared_m2,
        max_buildable_m2: land
            .and_then(|land| ck_economy::max_buildable_m2(rules, place.development_pm, land).ok())
            .unwrap_or_default(),
        development_pm: place.development_pm,
        farmland_quality_pm: land
            .and_then(|land| ck_economy::mean_fertility(land).ok())
            .unwrap_or_default(),
        field_room: land
            .map(|land| {
                let available = land
                    .fertility_pm
                    .values()
                    .copied()
                    .fold(0_u64, u64::saturating_add)
                    / 1000;
                let occupied = place.buildings.iter().fold(0_u64, |sum, building| {
                    let Some(definition) = rules
                        .buildings
                        .iter()
                        .find(|definition| definition.id == building.kind)
                    else {
                        return sum;
                    };
                    let land_levels = definition
                        .methods
                        .iter()
                        .zip(&building.method_levels)
                        .filter(|(method, _)| method.resource == "usable_land")
                        .fold(0_u64, |levels, (_, count)| {
                            levels.saturating_add(u64::from(*count))
                        });
                    sum.saturating_add(
                        u64::from(definition.land_per_level).saturating_mul(land_levels),
                    )
                });
                available.saturating_sub(occupied)
            })
            .unwrap_or_default(),
        basic_housing_capacity: housing.as_ref().map_or(0, |fill| fill.basic_capacity),
        basic_housing_occupants: housing.as_ref().map_or(0, |fill| fill.basic_occupants),
        makeshift_housing_capacity: housing.as_ref().map_or(0, |fill| fill.makeshift_capacity),
        makeshift_housing_occupants: housing.as_ref().map_or(0, |fill| fill.makeshift_occupants),
        crowding_pm: housing.as_ref().map_or(0, |fill| fill.crowding_pm),
        pops,
        buildings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ck_economy::{
        CounterBuckets, Employment, NearbyPlace, PlaceTrade, StorehouseAccounts, TradeCounters,
        run_daily_economy_with_context,
    };
    use ck_log::Level;
    use ck_sim::{Canonical, Date, GameTime, Save, Scheduler, Simulation};
    use std::collections::BTreeMap;
    use std::path::Path;

    const fn test_date() -> Date {
        Date {
            year: 768,
            month: 5,
            day: 2,
            hour: 0,
        }
    }

    fn shipped_rules() -> Rules {
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .expect("the shipped rules load")
    }

    fn index_of(rules: &Rules, good: &str) -> usize {
        rules
            .goods
            .iter()
            .position(|candidate| candidate.id == good)
            .expect("the good exists")
    }

    /// One place: a peasant pop of 80 workers and 40 dependents with 1,000 oats (1,800 hundredths of a person-day each) and
    /// 10 ale, a farm of 3 levels with 25 workers employed, and a storehouse level holding 5 oats for the pop's account.
    #[expect(
        clippy::too_many_lines,
        reason = "the fixture keeps its full state together"
    )]
    fn fixture(rules: &Rules) -> PlaceState {
        let goods = rules.goods.len();
        let methods = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap()
            .methods
            .len();
        let mut farm_levels = vec![0; methods];
        farm_levels[0] = 3;
        let mut stock = vec![0; goods];
        stock[index_of(rules, "oats")] = 1_000;
        stock[index_of(rules, "ale")] = 10;
        let mut farm_stock = vec![0; goods];
        farm_stock[index_of(rules, "barley")] = 20;
        let mut account = vec![0; goods];
        account[index_of(rules, "oats")] = 5;
        let accounts = StorehouseAccounts {
            pops: vec![account.clone()],
            communal: vec![0; goods],
        };
        let mut market = ck_economy::good_market::Market::default();
        for (index, good) in rules.goods.iter().enumerate() {
            market.enter(u32::try_from(index).unwrap(), good.base_price * 1000);
        }
        PlaceState {
            month_food_reference: None,
            market,
            month_opening_prices_milli: Vec::new(),
            supply_cache: ck_economy::supply::Cache::default(),
            supply_year: 768,
            id: "fixture".to_owned(),
            counters: CounterBuckets::default(),
            pops: vec![PopState {
                delivery_plan: ck_economy::births::DeliveryPlan::default(),
                leave_carry: 0,
                ageing: ck_economy::population::Ageing::default(),
                employment_allocations: Default::default(),
                condition_states: None,
                cell_weights: ck_economy::weight::CellWeights::default(),
                cold_state: ck_economy::cold::ColdState::default(),
                clothing_state: ck_economy::clothing::ClothingState::default(),
                disease_state: ck_economy::disease::DiseaseStates::default(),
                death_plans: ck_economy::deaths::DeathPlans::default(),
                demography: ck_economy::deaths::DemographyCounters::default(),
                cells: ck_economy::population::Population::default(),
                id: 0,
                kind: "peasant".to_owned(),
                culture: "ulaid".to_owned(),
                religion: "christianity".to_owned(),
                literacy_pm: 0,
                workers: 80,
                dependents: 40,
                employment: vec![
                    Employment {
                        sex_jobs: BTreeMap::new(),
                        jobs: std::collections::BTreeMap::from([("peasant_labour".into(), 25)]),
                        workers: 25,
                    },
                    Employment::default(),
                ],
                stock,
                consumption: PopConsumption {
                    pantry_kcal: vec![0; goods],
                    ticking_carries: vec![0; goods],
                    necessities_pm: 700,
                    niceties_pm: 350,
                    luxuries_pm: 100,
                    satisfaction: 5,
                    ..PopConsumption::default()
                },
                counters: CounterBuckets::default(),
                short_on_rent: false,
                housed_last: false,
                genetics: ck_economy::PopGenetics::default(),
                pending_births: 0,
                pending_deaths: 0,
            }],
            buildings: vec![
                BuildingState {
                    storage: None,
                    hire_carries: BTreeMap::new(),
                    records_version: 0,
                    planned_move: None,
                    paused_owners: std::collections::BTreeMap::new(),
                    heir: None,
                    opening_owner: None,
                    abandoned: false,
                    kind: "farm".to_owned(),
                    levels: 3,
                    units: 15,
                    method_levels: farm_levels,
                    level_records: Vec::new(),
                    herds: vec![27, 18, 15, 0],
                    employment: vec![Employment {
                        sex_jobs: BTreeMap::new(),
                        jobs: std::collections::BTreeMap::from([("peasant_labour".into(), 25)]),
                        workers: 25,
                    }],
                    stock: farm_stock,
                    storehouse_accounts: None,
                    production_carries: vec![vec![0; goods]; methods],
                    method_suitability: vec![vec![0; goods]; methods],
                    herd_birth_carries: vec![0; 4],
                    herd_death_carries: vec![0; 4],
                    recipe_state: ck_economy::RecipeState::default(),
                    herd_product_carries: vec![0; 2],
                    herd_grazing_sums: vec![0; 4],
                    wage_offers: std::collections::BTreeMap::from([(
                        "peasant_labour".into(),
                        1_234,
                    )]),
                    wage_arrears: std::collections::BTreeMap::new(),
                    wage_current: std::collections::BTreeMap::new(),

                    fee_pending: vec![0; goods],
                    last_made: Vec::new(),
                    fee_carries: Vec::new(),
                    wage_history: vec![1_234; 12],
                    paid_history: vec![0; 12],
                    paid_years: vec![0; 12],
                },
                BuildingState {
                    storage: None,
                    hire_carries: BTreeMap::new(),
                    records_version: 0,
                    planned_move: None,
                    paused_owners: std::collections::BTreeMap::new(),
                    heir: None,
                    opening_owner: None,
                    abandoned: false,
                    kind: "storehouse".to_owned(),
                    levels: 1,
                    units: 0,
                    method_levels: vec![1, 0, 0],
                    level_records: Vec::new(),
                    herds: Vec::new(),
                    employment: vec![Employment::default()],
                    stock: account,
                    storehouse_accounts: Some(accounts),
                    production_carries: Vec::new(),
                    method_suitability: Vec::new(),
                    herd_birth_carries: Vec::new(),
                    herd_death_carries: Vec::new(),
                    recipe_state: ck_economy::RecipeState::default(),
                    herd_product_carries: Vec::new(),
                    herd_grazing_sums: Vec::new(),
                    wage_offers: std::collections::BTreeMap::new(),
                    wage_arrears: std::collections::BTreeMap::new(),
                    wage_current: std::collections::BTreeMap::new(),

                    fee_pending: vec![0; goods],
                    last_made: Vec::new(),
                    fee_carries: vec![vec![0; goods]; 2],
                    wage_history: vec![0; 12],
                    paid_history: vec![0; 12],
                    paid_years: vec![0; 12],
                },
            ],
            prices_milli: rules
                .goods
                .iter()
                .map(|good| good.base_price * 1000)
                .collect(),
            prepared_m2: 24_200,
            development_pm: 1000,
            price_drift_carries: vec![0; rules.goods.len()],
            dh_months: vec![0; 12],
            dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
            dh_month_now: 0,
            dh_days_now: 0,
            waters: ck_economy::PlaceWaters::default(),
            last_market_orders: None,
            trade: PlaceTrade::default(),
        }
    }

    fn field_room_for(rules: &Rules, mut place: PlaceState) -> u64 {
        place.id = "fixture".to_owned();
        let state = EconomyState {
            contracts: ck_economy::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            waters: ck_economy::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            places: vec![place],
            trade: TradeCounters::default(),
        };
        let land = BTreeMap::from([(
            "fixture".to_owned(),
            LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 10)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 20_000)]),
                fertile_cells: 10,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 0,
                ..Default::default()
            },
        )]);
        build_with_land(
            Some(rules),
            &state,
            &["fixture".to_owned()],
            &land,
            test_date(),
        )
        .place("fixture")
        .expect("the fixture is in the view")
        .field_room
    }

    fn view_for_place(rules: &Rules, mut place: PlaceState) -> PlaceView {
        place.id = "fixture".to_owned();
        let view = build(
            Some(rules),
            &EconomyState {
                contracts: ck_economy::contracts::ContractBook::default(),
                culture_goods: BTreeMap::new(),
                waters: ck_economy::Waters::default(),
                next_pop_serial: 1,
                provisional_opening: false,
                places: vec![place],
                trade: TradeCounters::default(),
            },
            &["fixture".to_owned()],
            test_date(),
        );
        view.place("fixture")
            .expect("the fixture is in the view")
            .clone()
    }

    #[test]
    fn market_view_lists_only_current_members_in_good_order() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let oats = index_of(&rules, "oats");
        let fish = index_of(&rules, "white_fish");
        place
            .market
            .0
            .get_mut(&u32::try_from(oats).unwrap())
            .unwrap()
            .price_milli = 12_345;
        place.market.0.retain(|id, _| {
            usize::try_from(*id).unwrap() == oats || usize::try_from(*id).unwrap() == fish
        });
        let view = view_for_place(&rules, place);
        assert_eq!(
            view.prices
                .iter()
                .map(|price| price.good.as_str())
                .collect::<Vec<_>>(),
            ["oats", "white_fish"]
        );
        assert_eq!(view.prices[0].price_milli, 12_345);
    }

    #[test]
    fn building_view_reports_paused_levels_and_working_places() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let farm = &mut place.buildings[0];
        farm.level_records = (0..3)
            .map(|number| ck_economy::LevelRecord {
                number,
                method: 0,
                ground: Some("pasture".into()),
                paydays: 13,
                unpaid_work: std::collections::BTreeMap::new(),
                upkeep_year: BTreeMap::new(),
                last_switch: None,
                byproduct_carries: BTreeMap::new(),
                paydays_at_pause: None,
                paused_month: None,
                paused: number == 0,
            })
            .collect();
        farm.employment[0].workers = 10;
        farm.employment[0].jobs.insert("peasant_labour".into(), 10);
        let view = building_view(
            &rules,
            farm,
            0,
            Date {
                year: 768,
                month: 1,
                day: 1,
                hour: 12,
            },
        );
        assert!(!view.paused);
        assert_eq!(view.methods, [("mixed_farming".into(), 3, 1)]);
        let per_level = u64::from(rules.buildings[0].methods[0].jobs[0].places);
        assert_eq!((view.filled, view.open), (10, 2 * per_level - 10));
        for record in &mut farm.level_records {
            record.paused = true;
        }
        let view = building_view(
            &rules,
            farm,
            0,
            Date {
                year: 768,
                month: 1,
                day: 1,
                hour: 12,
            },
        );
        assert!(view.paused);
        assert_eq!(view.methods, [("mixed_farming".into(), 3, 3)]);
        farm.abandoned = true;
        assert!(
            !building_view(
                &rules,
                farm,
                0,
                Date {
                    year: 768,
                    month: 1,
                    day: 1,
                    hour: 12
                }
            )
            .paused
        );
    }

    #[test]
    fn storage_view_reports_method_and_keeper_limited_room() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let granary = &mut place.buildings[0];
        granary.kind = "granary".into();
        granary.levels = 5;
        granary.storage = Some(ck_economy::StorageIdentity {
            owner_type: "noble".into(),
            method: "raised_timber".into(),
        });
        granary.employment.fill(Employment::default());
        assert!(granary.employment[0].add_sex_job("keepers", ck_economy::population::Sex::Man, 1));
        let view = building_view(&rules, granary, 0, test_date());
        assert_eq!(view.storage_method.as_deref(), Some("raised_timber"));
        assert_eq!(view.storage_owner_type.as_deref(), Some("noble"));
        assert_eq!(view.store_capacity_ml, 250_000_000);
        assert_eq!(view.storage_receipt_limit_ml, Some(125_000_000));
        granary.storage.as_mut().unwrap().owner_type = "peasant".into();
        let place_view = view_for_place(&rules, place);
        assert_eq!(place_view.buildings[0].storage_owners, [(1, 1_000)]);
    }

    #[test]
    fn building_view_reports_capacity_and_free_units_even_when_empty() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let farm = &mut place.buildings[0];
        farm.units = 17;
        let view = building_view(&rules, farm, 0, test_date());
        assert!(view.has_methods);
        assert_eq!((view.units, view.free_units), (17, 2));
        farm.method_levels.fill(0);
        let empty = building_view(&rules, farm, 0, test_date());
        assert!(empty.has_methods);
        assert_eq!((empty.units, empty.free_units), (17, 17));
        assert!(!building_view(&rules, &place.buildings[1], 0, test_date()).has_methods);
    }

    #[test]
    fn stock_and_made_are_per_owner_in_goods_order_and_use_exact_volume() {
        let mut rules = shipped_rules();
        let honey = index_of(&rules, "honey");
        let peat = index_of(&rules, "peat");
        rules.goods[honey].volume_ml = 350;
        rules.goods[peat].stacked_outside = true;
        let mut place = fixture(&rules);
        place.pops[0].stock[index_of(&rules, "oats")] = 25;
        place.buildings[0].stock.fill(0);
        place.buildings[0].stock[honey] = 10;
        place.buildings[0].stock[peat] = 1;
        place.buildings[0].last_made = vec![0; rules.goods.len()];
        place.buildings[0].last_made[honey] = 17;
        let view = view_for_place(&rules, place);
        let farm = &view.buildings[0];
        let honey = farm.stock.iter().find(|good| good.good == "honey").unwrap();
        assert_eq!(
            (honey.amount, honey.charged_ml, honey.outside),
            (10, 3500, false)
        );
        let peat = farm.stock.iter().find(|good| good.good == "peat").unwrap();
        assert_eq!((peat.amount, peat.charged_ml, peat.outside), (1, 0, true));
        assert_eq!(farm.made, [("honey".to_owned(), 17)]);
        assert_eq!(farm.store_used_ml, 3500);
        assert_eq!(view.pops[0].room_ml, 120 * 720_000);
        assert_eq!(
            view.pops[0]
                .stock
                .iter()
                .find(|good| good.good == "oats")
                .unwrap()
                .amount,
            25
        );
        assert_eq!(
            view.buildings[1]
                .stock
                .iter()
                .find(|good| good.good == "oats")
                .unwrap()
                .amount,
            5
        );
    }

    #[test]
    fn pop_food_lists_only_kcal_goods_with_their_floor_share() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let oats = index_of(&rules, "oats");
        let barley = index_of(&rules, "barley");
        let wool = index_of(&rules, "wool");
        place.pops[0].stock.fill(0);
        place.pops[0].stock[oats] = 300;
        place.pops[0].stock[barley] = 100;
        place.pops[0].stock[wool] = 5;
        let view = view_for_place(&rules, place.clone());
        assert_eq!(
            view.pops[0].food,
            [
                FoodView {
                    good: "oats".to_owned(),
                    units: 300,
                    unit: "bushel".to_owned(),
                    share_pm: 643
                },
                FoodView {
                    good: "barley".to_owned(),
                    units: 100,
                    unit: "bushel".to_owned(),
                    share_pm: 356
                },
            ]
        );
        place.pops[0].stock.fill(0);
        place.pops[0].stock[wool] = 5;
        assert!(view_for_place(&rules, place).pops[0].food.is_empty());
    }

    #[test]
    fn payday_view_orders_calendar_slots_by_date_and_keeps_the_written_year() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let farm = &mut place.buildings[1];
        farm.wage_history = (1..=12).map(|month| 2_000 + month).collect();
        farm.paid_history = vec![15; 12];
        farm.paid_years = vec![768; 12];
        farm.paid_years[1] = 769;
        let make = |date| {
            let state = EconomyState {
                contracts: ck_economy::contracts::ContractBook::default(),
                culture_goods: BTreeMap::new(),
                waters: ck_economy::Waters::default(),
                next_pop_serial: 1,
                provisional_opening: false,
                places: vec![place.clone()],
                trade: TradeCounters::default(),
            };
            build(Some(&rules), &state, &["fixture".to_owned()], date)
                .place("fixture")
                .unwrap()
                .buildings[1]
                .wages
                .clone()
        };
        let before = make(Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 0,
        });
        assert_eq!(before[0].month, 4);
        let before_noon = make(Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 12,
        });
        assert_eq!(before_noon[0].month, 4);
        let after = make(Date {
            year: 768,
            month: 5,
            day: 1,
            hour: 13,
        });
        assert_eq!(after[0].month, 5);
        let next_day = make(Date {
            year: 768,
            month: 5,
            day: 2,
            hour: 0,
        });
        assert_eq!(next_day[0].month, 5);
        let january = make(Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        });
        assert_eq!(january[0].month, 12);
        let skipped = make(Date {
            year: 769,
            month: 2,
            day: 10,
            hour: 0,
        });
        assert_eq!(skipped.len(), 12);
        assert_eq!((skipped[0].month, skipped[0].year), (2, Some(769)));
        assert_eq!(
            (
                skipped[1].month,
                skipped[1].year,
                skipped[1].paid,
                skipped[1].wage_milli
            ),
            (1, Some(768), Some(15), 2_001)
        );
        assert_eq!(
            skipped.iter().map(|row| row.wage_milli).sum::<u64>() / 12,
            place.buildings[1].posted_wage()
        );
        let seeded = fixture(&rules);
        let seeded_view = view_for_place(&rules, seeded);
        assert!(
            seeded_view.buildings[1]
                .wages
                .iter()
                .all(|row| row.year.is_none() && row.paid.is_none())
        );
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The day-one fixture sets each dimension of its three places in one literal pass."
    )]
    fn day_one_economy_fixture() -> (Rules, EconomyState, Vec<Vec<u64>>, Date) {
        let mut rules = shipped_rules();
        rules.hire_pm = 1000;
        rules.leave_pm = 1000;
        let goods = rules.goods.len();
        let mut dying = fixture(&rules);
        dying.id = "dying-place".to_owned();
        dying.buildings.clear();
        dying.pops.truncate(1);
        dying.pops[0].workers = 1;
        dying.pops[0].dependents = 0;
        dying.pops[0].employment.clear();
        dying.pops[0].stock.fill(0);
        dying.pops[0].consumption.pantry_kcal.fill(0);
        dying.pops[0].consumption.ticking_carries.fill(0);
        dying.counters.last.losses = 99;
        dying.counters.current.losses = 6;
        dying.pops[0].counters.last.births = 98;
        dying.pops[0].counters.last.deaths = 97;
        dying.pops[0].counters.current.births = 4;
        dying.pops[0].counters.current.deaths = 2;
        dying.pops[0].demography.prepare_month(767, 12);

        let mut source = fixture(&rules);
        source.id = "source-place".to_owned();
        source.buildings.clear();
        source.pops.truncate(1);
        source.pops[0].kind = "labourer".to_owned();
        source.pops[0].workers = 20;
        source.pops[0].dependents = 0;
        source.pops[0].employment.clear();
        source.pops[0].stock.fill(0);
        source.pops[0].consumption.pantry_kcal.fill(0);
        source.pops[0].consumption.ticking_carries.fill(0);

        let mut destination = fixture(&rules);
        destination.id = "destination-place".to_owned();
        destination.pops.clear();
        destination.buildings.truncate(1);
        let monastery = destination
            .buildings
            .first_mut()
            .expect("the fixture has a building");
        monastery.kind = "monastery".to_owned();
        monastery.levels = 1;
        monastery.method_levels = vec![
            0;
            rules
                .buildings
                .iter()
                .find(|b| b.id == "monastery")
                .unwrap()
                .methods
                .len()
        ];
        monastery.method_levels[0] = 1;
        monastery.level_records = vec![ck_economy::LevelRecord {
            paused: false,
            number: 0,
            method: 0,
            ground: Some("pasture".to_owned()),
            paydays: ck_economy::MATURE_PAYDAYS,
            unpaid_work: std::collections::BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
        }];
        monastery.herds = vec![0; 4];
        monastery.employment.clear();
        monastery.stock = vec![0; goods];
        monastery.production_carries = vec![vec![0; goods]; monastery.method_levels.len()];
        let definition = rules
            .buildings
            .iter()
            .find(|b| b.id == "monastery")
            .unwrap();
        (monastery.method_suitability, monastery.herd_grazing_sums) =
            ck_economy::derive_level_sums(&rules, definition, &monastery.level_records).unwrap();
        monastery.herd_birth_carries = vec![0; 4];
        monastery.herd_death_carries = vec![0; 4];
        monastery.herd_product_carries = vec![
            0;
            rules
                .herd_species
                .iter()
                .map(|species| species.products.len())
                .sum()
        ];
        monastery.fee_pending = vec![0; goods];
        monastery.fee_carries.clear();
        monastery.wage_history = vec![100; 12];

        let mut state = EconomyState {
            contracts: ck_economy::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            waters: ck_economy::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            places: vec![dying, source, destination],
            trade: TradeCounters::default(),
        };
        for pop in state.places.iter_mut().flat_map(|place| &mut place.pops) {
            pop.genetics.carrier = rules
                .genetics
                .mendelian()
                .keys()
                .map(|id| (id.clone(), 0))
                .collect();
        }
        let nearby = BTreeMap::from([(
            "destination-place".to_owned(),
            vec![NearbyPlace {
                id: "source-place".to_owned(),
                distance_m: 1_000,
            }],
        )]);
        let date = Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        };
        let time = GameTime::from_date(date).unwrap();
        let characters = ck_characters::CharacterStore::default();
        super::super::setup::initialize_character_cells(
            &rules,
            &mut state,
            &characters,
            time,
            &mut |_, _| {},
        )
        .unwrap();
        super::super::setup::seed_disease_with_ports(
            &rules,
            &BTreeMap::new(),
            &mut state,
            &characters,
            42,
            time,
        )
        .unwrap();
        let ledger = run_daily_economy_with_context(
            &rules,
            &mut state,
            date,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &nearby,
        )
        .expect("the day-one economy tick completes");
        let dying = &mut state.places[0];
        let sex = if dying.pops[0].cells.men.adults > 0 {
            ck_economy::population::Sex::Man
        } else {
            ck_economy::population::Sex::Woman
        };
        ck_economy::place_deaths::remove(
            &rules,
            dying,
            0,
            &ck_economy::population::Population::default(),
            sex,
            ck_economy::population::Stage::Adult,
            None,
        )
        .unwrap();
        assert!(dying.pops[0].demography.death("age", sex));
        dying.pops[0].counters.current.deaths += 1;
        dying.counters.current.deaths += 1;
        (rules, state, ledger.movement_by_pop, date)
    }

    fn app_core_for_economy(
        rules: Rules,
        state: &EconomyState,
        ids: &[String],
        start: Date,
    ) -> (
        crate::game::core::Core<crate::game::GameState, crate::game::GameCommand>,
        crate::game::saves::Identity,
        crate::testing::Dir,
        std::path::PathBuf,
    ) {
        let view_ids = ids.to_vec();
        let load_rules = rules.clone();
        let views = Box::new(move |game: &crate::game::GameState, date| {
            build(Some(&rules), &game.economy, &view_ids, date)
        });
        let game_state = crate::game::GameState {
            characters: ck_characters::CharacterStore::default(),
            economy: state.clone(),
            stretches: std::collections::BTreeMap::new(),
            lows: crate::game::lows::Lows::default(),
        };
        let time = GameTime::from_date(start).expect("the save date is valid");
        let identity = crate::game::saves::Identity {
            build: "ck246-test".to_owned(),
            scenario: "fixture".to_owned(),
            scenario_hash: "0000000000000000000000000000000000000000000000000000000000000000"
                .to_owned(),
            map_hash: "0000000000000000000000000000000000000000000000000000000000000000".to_owned(),
            scripts_hash: "0000000000000000000000000000000000000000000000000000000000000000"
                .to_owned(),
            rules_hash: "0000000000000000000000000000000000000000000000000000000000000000"
                .to_owned(),
            start,
        };
        let save_dir = crate::testing::Dir::new();
        let save_path = save_dir.0.join("saves");
        let outputs = crate::game::core::Outputs {
            log: Box::new(|_: Level, _: String| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|_| {}),
        };
        let apply: fn(&mut crate::game::GameState, crate::game::GameCommand) = crate::game::apply;
        let simulation = Simulation::new(
            time,
            42,
            game_state,
            Scheduler::<crate::game::GameState>::new(),
            apply,
        );
        let core = crate::game::core::Core::new_with_views(
            simulation,
            identity.clone(),
            save_path.clone(),
            crate::game::core::Rebuild {
                scheduler: Box::new(Scheduler::<crate::game::GameState>::new),
                reset: Box::new(|_| {}),
                apply,
            },
            outputs,
            Some(views),
        )
        .with_state_validation(move |game, _| {
            ck_economy::rehydrate_market_prices(&load_rules, &mut game.economy)
                .map_err(|error| error.to_string())
        });
        (core, identity, save_dir, save_path)
    }

    #[test]
    fn day_one_death_and_cross_place_movement_survive_app_quicksave_and_quickload() {
        let (rules, state, movement_by_pop, date) = day_one_economy_fixture();
        assert_eq!(
            state.places[0].pops[0].workers, 0,
            "the one-worker pop dies"
        );
        assert_eq!(state.places[0].pops[0].counters.current.deaths, 1);
        assert!(
            movement_by_pop[2].iter().sum::<u64>() > 0,
            "the day-one tick recruits across places"
        );
        assert!(
            state.places[1].pops[0].workers < 20,
            "recruits leave the source pop"
        );
        assert!(
            state.places[2]
                .pops
                .iter()
                .any(|pop| pop.kind == "clergy" && pop.workers > 0)
        );

        let ids = state
            .places
            .iter()
            .map(|place| place.id.clone())
            .collect::<Vec<_>>();
        let start = Date { hour: 13, ..date };
        let (mut core, identity, _save_dir, save_path) =
            app_core_for_economy(rules.clone(), &state, &ids, start);
        let view_before_save = core
            .snapshot()
            .economy
            .expect("the starting app snapshot has a view");
        let dying_view = view_before_save
            .place("dying-place")
            .expect("the dying place is in the view");
        assert_eq!(
            (
                dying_view.pops[0].births,
                dying_view.pops[0].deaths,
                dying_view.overflow_lost
            ),
            (4, 2, 6),
            "the saved view contains nonzero completed-month counters"
        );
        core.dispatch(
            crate::game::core::Message::Control(crate::game::controls::Control::Quicksave),
            std::time::Duration::ZERO,
        );
        let save_bytes = std::fs::read(crate::game::saves::quicksave_path(&save_path))
            .expect("the app quicksave was written");
        let mut saved =
            Save::<crate::game::GameState>::from_bytes(&save_bytes, &identity.expected())
                .expect("the app quicksave decodes");
        ck_economy::rehydrate_market_prices(&rules, &mut saved.state.economy).unwrap();
        let mut saved_economy = state.clone();
        for place in &mut saved_economy.places {
            place.last_market_orders = None;
        }
        assert_eq!(
            saved.state.economy, saved_economy,
            "the quicksave retains canonical state and drops derived market orders"
        );

        core.dispatch(
            crate::game::core::Message::Control(crate::game::controls::Control::Quickload),
            std::time::Duration::ZERO,
        );
        let view_after_load = core
            .snapshot()
            .economy
            .expect("quickload rebuilds and publishes the app view");
        let mut expected_view = (*view_before_save).clone();
        for place in &mut expected_view.places {
            for price in &mut place.prices {
                price.bought = None;
                price.offered = None;
            }
        }
        assert_eq!(
            expected_view, *view_after_load,
            "load keeps canonical view fields and clears derived daily market orders"
        );
        let loaded_dying = view_after_load
            .place("dying-place")
            .expect("quickload keeps the dying place in the view");
        assert_eq!(
            (
                loaded_dying.pops[0].births,
                loaded_dying.pops[0].deaths,
                loaded_dying.overflow_lost
            ),
            (4, 2, 6),
            "quickload preserves the three nonzero panel counters"
        );
        assert_eq!(
            core.state().economy,
            saved.state.economy,
            "the loaded economy equals the saved economy"
        );
    }

    #[test]
    fn a_view_reads_last_month_counters_and_not_current_events() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        place.counters.last.losses = 7;
        place.counters.current.losses = 13;
        place.pops[0].counters.last.births = 3;
        place.pops[0].counters.last.deaths = 1;
        place.pops[0].counters.current.births = 17;
        place.pops[0].counters.current.deaths = 19;
        let view = build(
            Some(&rules),
            &EconomyState {
                contracts: ck_economy::contracts::ContractBook::default(),
                culture_goods: BTreeMap::new(),
                waters: ck_economy::Waters::default(),
                next_pop_serial: 1,
                provisional_opening: false,
                places: vec![place],
                trade: TradeCounters::default(),
            },
            &["fixture".to_owned()],
            test_date(),
        );
        let place_view = view.place("fixture").expect("the fixture is in the view");
        assert_eq!(
            (
                place_view.pops[0].births,
                place_view.pops[0].deaths,
                place_view.overflow_lost
            ),
            (3, 1, 7)
        );
    }

    #[test]
    fn a_first_of_month_tick_rolls_the_completed_counters_into_the_view() {
        let (rules, state, _, _) = day_one_economy_fixture();
        let dying = &state.places[0];
        assert_eq!(
            (
                dying.pops[0].counters.last.births,
                dying.pops[0].counters.last.deaths
            ),
            (4, 2),
            "the prior current bucket became last at the month boundary"
        );
        assert_eq!(
            dying.pops[0].counters.current.deaths, 1,
            "a new death occurred after rollover"
        );
        assert_eq!(
            (dying.counters.last.losses, dying.counters.current.losses),
            (6, 0)
        );
        let ids = state
            .places
            .iter()
            .map(|place| place.id.clone())
            .collect::<Vec<_>>();
        let view = build(Some(&rules), &state, &ids, test_date());
        let dying_view = view.place("dying-place").expect("the place is in the view");
        assert_eq!(
            (
                dying_view.pops[0].births,
                dying_view.pops[0].deaths,
                dying_view.overflow_lost
            ),
            (4, 2, 6),
            "the view shows the month just completed, not current-month events"
        );
    }

    #[test]
    fn place_view_shows_closed_month_good_rows_in_rules_order_and_hides_open_months() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        place.counters = CounterBuckets::default();
        place.counters.last.produced = vec![0; rules.goods.len()];
        place.counters.last.produced_value_milli = vec![0; rules.goods.len()];
        place.counters.last.used_by_pops = vec![0; rules.goods.len()];
        place.counters.last.used_by_pops_value_milli = vec![0; rules.goods.len()];
        place.counters.last.lost = vec![0; rules.goods.len()];
        let oats = index_of(&rules, "oats");
        let barley = index_of(&rules, "barley");
        let ale = index_of(&rules, "ale");
        place.counters.last.produced[oats] = 2;
        place.counters.last.produced_value_milli[oats] = 210_000;
        place.counters.last.used_by_pops[barley] = 3;
        place.counters.last.used_by_pops_value_milli[barley] = 315_000;
        place.counters.last.lost[ale] = 1;

        let build_place = |place: &PlaceState| {
            build(
                Some(&rules),
                &EconomyState {
                    contracts: ck_economy::contracts::ContractBook::default(),
                    culture_goods: BTreeMap::new(),
                    waters: ck_economy::Waters::default(),
                    next_pop_serial: 1,
                    provisional_opening: false,
                    places: vec![place.clone()],
                    trade: TradeCounters::default(),
                },
                &["fixture".to_owned()],
                test_date(),
            )
            .places
            .remove(0)
        };
        let open = build_place(&place);
        assert!(!open.last_month.closed);
        assert!(open.last_month.produced.is_empty());
        assert!(open.last_month.used_by_pops.is_empty());
        assert!(open.last_month.lost.is_empty());

        place.counters.closed = true;
        place.counters.last.produced.fill(0);
        place.counters.last.produced_value_milli.fill(0);
        place.counters.last.used_by_pops.fill(0);
        place.counters.last.used_by_pops_value_milli.fill(0);
        place.counters.last.lost.fill(0);
        let empty_closed = build_place(&place);
        assert!(empty_closed.last_month.closed);
        assert!(empty_closed.last_month.produced.is_empty());
        assert!(empty_closed.last_month.used_by_pops.is_empty());
        assert!(empty_closed.last_month.lost.is_empty());

        place.counters.last.produced[oats] = 2;
        place.counters.last.produced_value_milli[oats] = 210_000;
        place.counters.last.used_by_pops[barley] = 3;
        place.counters.last.used_by_pops_value_milli[barley] = 315_000;
        place.counters.last.lost[ale] = 1;
        let closed = build_place(&place);
        assert_eq!(
            closed.last_month.produced,
            [GoodCounterView {
                good: "oats".to_owned(),
                units: 2,
                value_milli: Some(210_000),
            }]
        );
        assert_eq!(
            closed.last_month.used_by_pops,
            [GoodCounterView {
                good: "barley".to_owned(),
                units: 3,
                value_milli: Some(315_000),
            }]
        );
        assert_eq!(
            closed.last_month.lost,
            [GoodCounterView {
                good: "ale".to_owned(),
                units: 1,
                value_milli: None,
            }]
        );
    }

    #[test]
    fn place_view_keeps_exact_u128_order_units_and_none_before_a_price_step() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let view = view_for_place(&rules, place.clone());
        assert_eq!(
            view.prices
                .iter()
                .find(|price| price.good == "oats")
                .unwrap()
                .tags,
            ["food"]
        );
        assert!(
            view.prices
                .iter()
                .find(|price| price.good == "herbs")
                .unwrap()
                .tags
                .is_empty()
        );
        assert!(
            view.prices
                .iter()
                .all(|price| price.bought.is_none() && price.offered.is_none())
        );

        let oats = index_of(&rules, "oats");
        let mut buy_units = vec![0; rules.goods.len()];
        let mut sell_units = vec![0; rules.goods.len()];
        buy_units[oats] = u128::from(u64::MAX) + 5;
        sell_units[oats] = 1240;
        place.last_market_orders = Some(ck_economy::DailyMarketOrders {
            buy_units,
            sell_units,
        });
        let view = view_for_place(&rules, place);
        let oats = view
            .prices
            .iter()
            .find(|price| price.good == "oats")
            .unwrap();
        assert_eq!(oats.bought, Some(u128::from(u64::MAX) + 5));
        assert_eq!(oats.offered, Some(1240));
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one fixture place and every number the panel derives from it, read in order"
    )]
    fn a_fixture_place_derives_every_number_the_panel_shows() {
        let rules = shipped_rules();
        let state = EconomyState {
            contracts: ck_economy::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            waters: ck_economy::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            places: vec![fixture(&rules)],
            trade: TradeCounters::default(),
        };
        let land = BTreeMap::from([(
            "fixture".to_owned(),
            LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 10)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 5_500)]),
                fertile_cells: 10,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 0,
                ..Default::default()
            },
        )]);
        let view = build_with_land(
            Some(&rules),
            &state,
            &["fixture".to_owned()],
            &land,
            test_date(),
        );
        let place = view.place("fixture").expect("the place is in the view");
        assert_eq!((place.workers, place.dependents), (80, 40));
        assert_eq!(place.sustainability_pm, None, "no noon has been recorded");
        // Storage: oats, ale and barley by volume; the pop's 720 L a head, a farm's 100 L per standing job place, one storehouse level.
        let volume = |good: &str, units: u64| rules.goods[index_of(&rules, good)].volume_ml * units;
        assert_eq!(
            place.storage_used_ml,
            volume("oats", 1_000) + volume("ale", 10) + volume("barley", 20) + volume("oats", 5)
        );
        assert_eq!(
            place.storage_capacity_ml,
            120 * 720_000 + 30 * 100_000 + 36_000_000
        );
        assert_eq!(place.overflow_lost, 0);
        assert_eq!(place.footprint_m2, 6_200);
        assert_eq!(place.prepared_m2, 24_200);
        assert_eq!(place.max_buildable_m2, 23_000);
        assert_eq!(place.development_pm, 1000);
        assert_eq!(place.farmland_quality_pm, 550);
        assert_eq!(place.field_room, 0);
        assert_eq!(place.prices.len(), rules.goods.len());
        assert_eq!(place.prices[0].good, "oats");
        assert_eq!(place.prices[0].category_path, ["grain"]);
        assert_eq!(
            (place.prices[0].price_milli, place.prices[0].base),
            (100_000, 100)
        );

        let pop = &place.pops[0];
        assert_eq!(
            (
                pop.kind.as_str(),
                pop.culture.as_str(),
                pop.religion.as_str()
            ),
            ("peasant", "ulaid", "christianity")
        );
        // Owning adds no employment; the farm has 25 workers in its job.
        assert_eq!((pop.employed, pop.unemployed), (25, 55));
        assert_eq!(pop.food_energy.sustainability_pm, None);
        assert_eq!(
            (
                pop.necessities,
                pop.niceties,
                pop.luxuries,
                pop.satisfaction
            ),
            (700, 350, 100, 5)
        );
        // The equilibrium is the baseline the economy's monthly drift aims at for those needs (CK-378): the one function, not a second formula.
        assert_eq!(
            Some(pop.equilibrium),
            ck_economy::satisfaction_equilibrium(&rules, &state.places[0].pops[0])
        );
        assert!((-100..=100).contains(&pop.equilibrium));
        assert_eq!((pop.births, pop.deaths), (0, 0));

        let farm = &place.buildings[0];
        assert_eq!(farm.kind, "farm");
        assert_eq!(farm.methods, [("mixed_farming".to_owned(), 3, 0)]);
        // 3 levels at the shipped farm's positions per level, 25 of them paid and filled.
        let per_level = u64::from(rules.buildings[0].methods[0].jobs[0].places);
        assert_eq!(rules.buildings[0].id, "farm");
        assert_eq!((farm.filled, farm.open), (25, 3 * per_level - 25));
        assert_eq!(
            farm.herds,
            [
                HerdView {
                    species: "cattle".to_owned(),
                    head: 27,
                    maximum: 0
                },
                HerdView {
                    species: "pigs".to_owned(),
                    head: 18,
                    maximum: 0
                },
                HerdView {
                    species: "sheep".to_owned(),
                    head: 15,
                    maximum: 0
                },
            ]
        );
        assert_eq!(farm.store_used_ml, volume("barley", 20));
        assert_eq!(farm.store_capacity_ml, 30 * 100_000);
        assert_eq!(farm.offers, [("peasant_labour".to_owned(), 1_234)]);
        assert!(farm.wages.is_empty());

        let storehouse = &place.buildings[1];
        assert_eq!(storehouse.levels, 1);
        assert!(storehouse.herds.is_empty());
        assert_eq!(storehouse.store_capacity_ml, 36_000_000);
    }

    #[test]
    fn displayed_building_and_place_capacity_uses_standing_places() {
        let rules = shipped_rules();
        let mut farm = fixture(&rules);
        farm.pops.clear();
        farm.buildings.truncate(1);
        farm.buildings[0].employment = vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: std::collections::BTreeMap::new(),

            workers: 10,
        }];
        farm.buildings[0].stock.fill(0);
        farm.buildings[0].stock[index_of(&rules, "oats")] = 10;
        let view = view_for_place(&rules, farm);
        assert_eq!(view.buildings[0].store_capacity_ml, 3_000_000);
        assert_eq!(view.storage_capacity_ml, 3_000_000);
        assert_eq!(view.storage_used_ml, 350_000);
        assert_eq!(
            ck_map::stockpile_value(view.storage_used_ml, view.storage_capacity_ml),
            116
        );

        let mut monastery = fixture(&rules);
        monastery.pops.clear();
        monastery.buildings.truncate(1);
        monastery.buildings[0].kind = "monastery".to_owned();
        monastery.buildings[0].method_levels = vec![
            0;
            rules
                .buildings
                .iter()
                .find(|b| b.id == "monastery")
                .unwrap()
                .methods
                .len()
        ];
        monastery.buildings[0].method_levels[0] = 3;
        monastery.buildings[0].employment = vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: std::collections::BTreeMap::new(),

            workers: 10,
        }];
        monastery.buildings[0].stock.fill(0);
        let view = view_for_place(&rules, monastery);
        assert_eq!(view.buildings[0].store_capacity_ml, 21_060_000);
        assert_eq!(view.storage_capacity_ml, 21_060_000);

        let mut owners_only = fixture(&rules);
        owners_only.pops.clear();
        owners_only.buildings.truncate(1);
        owners_only.buildings[0].employment = vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: std::collections::BTreeMap::new(),

            workers: 0,
        }];
        assert_eq!(
            view_for_place(&rules, owners_only).buildings[0].store_capacity_ml,
            3_000_000
        );

        let mut no_employees = fixture(&rules);
        no_employees.pops.clear();
        no_employees.buildings.truncate(1);
        no_employees.buildings[0].employment.clear();
        assert_eq!(
            view_for_place(&rules, no_employees).buildings[0].store_capacity_ml,
            3_000_000
        );

        let mut saturating = fixture(&rules);
        saturating.pops.clear();
        saturating.buildings.truncate(1);
        saturating.buildings[0].employment = vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: std::collections::BTreeMap::new(),

            workers: u64::MAX,
        }];
        assert_eq!(
            view_for_place(&rules, saturating).buildings[0].store_capacity_ml,
            3_000_000
        );

        let mut invalid_worker_total = fixture(&rules);
        invalid_worker_total.pops.clear();
        invalid_worker_total.buildings.truncate(1);
        invalid_worker_total.buildings[0].employment = vec![
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: std::collections::BTreeMap::new(),

                workers: u64::MAX,
            },
            Employment {
                sex_jobs: BTreeMap::new(),
                jobs: std::collections::BTreeMap::new(),

                workers: 1,
            },
        ];
        assert_eq!(
            view_for_place(&rules, invalid_worker_total).buildings[0].store_capacity_ml,
            3_000_000
        );
    }

    #[test]
    fn fuel_stacks_do_not_change_displayed_storage_or_field_room() {
        let rules = shipped_rules();
        let plain = fixture(&rules);
        let before = view_for_place(&rules, plain.clone());
        let mut with_fuel = plain.clone();
        let hardwood = index_of(&rules, "hardwood");
        let peat = index_of(&rules, "peat");
        assert_eq!(
            (rules.goods[hardwood].volume_ml, rules.goods[peat].volume_ml),
            (100_000, 150_000)
        );
        with_fuel.pops[0].stock[hardwood] = 20;
        with_fuel.buildings[0].stock[peat] = 30;
        let after = view_for_place(&rules, with_fuel);
        assert_eq!(before.storage_used_ml, after.storage_used_ml);
        assert_eq!(
            before.buildings[0].store_used_ml,
            after.buildings[0].store_used_ml
        );
        let mut field_only = plain.clone();
        field_only.buildings[0].method_levels = vec![1, 0, 0, 0];
        let mut with_fuel_levels = field_only.clone();
        with_fuel_levels.buildings[0].method_levels = vec![1, 0, 1, 1];
        assert_eq!(
            field_room_for(&rules, field_only),
            field_room_for(&rules, with_fuel_levels)
        );
    }

    #[test]
    fn field_room_charges_only_land_method_levels() {
        let rules = shipped_rules();
        let mut mixed = fixture(&rules);
        mixed.buildings[0].levels = 5;
        mixed.buildings[0].method_levels = vec![3, 2];
        assert_eq!(field_room_for(&rules, mixed), 14);

        let mut farming = fixture(&rules);
        farming.buildings[0].levels = 5;
        farming.buildings[0].method_levels = vec![5, 0];
        assert_eq!(field_room_for(&rules, farming), 10);
    }

    #[test]
    fn field_room_uses_each_building_definition_land_cost() {
        let mut rules = shipped_rules();
        let mut custom = rules
            .buildings
            .iter()
            .find(|definition| definition.id == "farm")
            .expect("the farm definition exists")
            .clone();
        custom.id = "custom_farm".to_owned();
        rules.buildings.push(custom);
        let mut custom_farm = fixture(&rules);
        custom_farm.buildings[0].kind = "custom_farm".to_owned();
        assert_eq!(field_room_for(&rules, custom_farm), 14);

        let mut no_land = rules
            .buildings
            .iter()
            .find(|definition| definition.id == "farm")
            .expect("the farm definition exists")
            .clone();
        no_land.id = "custom_no_land".to_owned();
        no_land.land_per_level = 0;
        rules.buildings.push(no_land);
        let mut custom_zero = fixture(&rules);
        custom_zero.buildings[0].kind = "custom_no_land".to_owned();
        assert_eq!(field_room_for(&rules, custom_zero), 20);
    }

    #[test]
    fn a_place_of_nobody_and_a_place_the_state_lacks_are_zeroes_not_errors() {
        let rules = shipped_rules();
        let mut empty = fixture(&rules);
        empty.pops.clear();
        empty.buildings.clear();
        let state = EconomyState {
            contracts: ck_economy::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            waters: ck_economy::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            places: vec![empty],
            trade: TradeCounters::default(),
        };
        let ids = ["fixture".to_owned(), "absent".to_owned()];
        let view = build(Some(&rules), &state, &ids, test_date());
        assert_eq!(view.places.len(), 2);
        let fixture = view.place("fixture").unwrap();
        assert_eq!(
            (
                fixture.workers,
                fixture.dependents,
                fixture.sustainability_pm
            ),
            (0, 0, None)
        );
        assert_eq!(fixture.storage_capacity_ml, 0);
        assert!(fixture.pops.is_empty() && fixture.buildings.is_empty());
        assert_eq!(fixture.prices.len(), rules.goods.len());
        assert_eq!(
            view.place("absent"),
            Some(&PlaceView {
                id: "absent".to_owned(),
                ..PlaceView::default()
            })
        );
        assert_eq!(view.place("nowhere"), None);
        // No economy data at all (a scenario that predates M9): every place is nobody's.
        let none = build(None, &EconomyState::default(), &ids, test_date());
        assert_eq!(none.places.len(), 2);
        assert!(
            none.places
                .iter()
                .all(|place| place.workers == 0 && place.pops.is_empty())
        );
    }

    /// A view of places named by `used / capacity` stores and a projected yield (a place with an economy).
    fn view_of(places: &[(u64, u64, u64)]) -> EconomyView {
        EconomyView {
            places: places
                .iter()
                .enumerate()
                .map(|(index, (used, capacity, yield_))| PlaceView {
                    id: format!("place-{index}"),
                    storage_used_ml: *used,
                    storage_capacity_ml: *capacity,
                    projected_yield: *yield_,
                    has_economy: true,
                    ..PlaceView::default()
                })
                .collect(),
            ..EconomyView::default()
        }
    }

    #[test]
    fn the_stockpile_values_are_stored_volume_over_capacity_in_thousandths() {
        let view = view_of(&[
            (0, 1_000, 0),
            (500, 1_000, 0),
            (1_000, 1_000, 0),
            (1, 3, 0),
            (9, 0, 0),
        ]);
        assert_eq!(
            view.stockpile_values(),
            [0, 500, 1000, 333, ck_map::MODE_UNCOLOURED]
        );
        // A place of nobody has no capacity and so no colour; red (empty) is a colour.
        let mut nobody = view_of(&[(0, 1_000, 0)]);
        nobody.places.push(PlaceView {
            id: "absent".to_owned(),
            ..PlaceView::default()
        });
        assert_eq!(nobody.stockpile_values(), [0, ck_map::MODE_UNCOLOURED]);
    }

    #[test]
    fn the_yield_values_are_relative_across_the_places_that_have_an_economy() {
        let mut view = view_of(&[(0, 1, 100), (0, 1, 300), (0, 1, 200), (0, 1, 100)]);
        assert_eq!(view.yield_values(), [0, 1000, 500, 0]);
        // A place of nobody sets neither the least nor the most, and has no colour.
        view.places.push(PlaceView {
            id: "absent".to_owned(),
            projected_yield: 0,
            ..PlaceView::default()
        });
        assert_eq!(
            view.yield_values(),
            [0, 1000, 500, 0, ck_map::MODE_UNCOLOURED]
        );
        // Equal yields everywhere are the middle of the ramp.
        let level = view_of(&[(0, 1, 7), (0, 1, 7)]);
        assert_eq!(level.yield_values(), [500, 500]);
        // A place with an economy and no yield at all is the least, not nobody.
        let barren = view_of(&[(0, 1, 0), (0, 1, 40)]);
        assert_eq!(barren.yield_values(), [0, 1000]);
    }

    /// The fixture place's projected yield with `change` applied to its farm.
    fn yield_with(rules: &Rules, change: impl Fn(&mut BuildingState)) -> u64 {
        let mut place = fixture(rules);
        change(&mut place.buildings[0]);
        let state = EconomyState {
            contracts: ck_economy::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            waters: ck_economy::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            places: vec![place],
            trade: TradeCounters::default(),
        };
        build(Some(rules), &state, &["fixture".to_owned()], test_date()).places[0].projected_yield
    }

    fn yield_with_fertility(rules: &Rules, place: PlaceState, fertility_pm: Option<u16>) -> u64 {
        let state = EconomyState {
            contracts: ck_economy::contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            waters: ck_economy::Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            places: vec![place],
            trade: TradeCounters::default(),
        };
        let land = fertility_pm.map(|fertility_pm| {
            BTreeMap::from([(
                "fixture".to_owned(),
                LandCounts {
                    land_cells: BTreeMap::from([("pasture".to_owned(), 1)]),
                    fertility_pm: BTreeMap::from([("pasture".to_owned(), u64::from(fertility_pm))]),
                    fertile_cells: u32::from(fertility_pm > 0),
                    fertile_cells_by_terrain: BTreeMap::new(),
                    sea: 0,
                    ..Default::default()
                },
            )])
        });
        let view = match land.as_ref() {
            Some(land) => build_with_land(
                Some(rules),
                &state,
                &["fixture".to_owned()],
                land,
                test_date(),
            ),
            None => build(Some(rules), &state, &["fixture".to_owned()], test_date()),
        };
        view.places[0].projected_yield
    }

    #[test]
    fn crop_yield_saturates_for_large_authored_amounts() {
        let mut rules = shipped_rules();
        let farm = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == "farm")
            .unwrap();
        farm.methods[0].annual_output = BTreeMap::from([("oats".into(), u64::MAX / 1000)]);
        let mut place = fixture(&rules);
        place.buildings[0].method_suitability[0][index_of(&rules, "oats")] = 1000;
        assert_eq!(
            projected_yield(&rules, &place.buildings[0], 550, test_date()),
            u64::MAX
        );
    }

    #[test]
    fn herd_rows_show_roomless_heads_and_method_capacity() {
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let farm = &mut place.buildings[0];
        let before = building_view(&rules, farm, 0, test_date());
        assert_eq!(
            before
                .herds
                .iter()
                .map(|row| (row.species.as_str(), row.head, row.maximum))
                .collect::<Vec<_>>(),
            [("cattle", 27, 0), ("pigs", 18, 0), ("sheep", 15, 0)]
        );
        let def = rules
            .buildings
            .iter()
            .find(|item| item.id == "farm")
            .unwrap();
        let method = def
            .methods
            .iter()
            .position(|item| item.herding.as_deref() == Some("cattle"))
            .unwrap();
        farm.method_levels.fill(0);
        farm.method_levels[method] = 1;
        farm.level_records = vec![ck_economy::LevelRecord {
            number: 0,
            method: u32::try_from(method).unwrap(),
            ground: Some("pasture".into()),
            paydays: 13,
            unpaid_work: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
            paused: false,
        }];
        (farm.method_suitability, farm.herd_grazing_sums) =
            ck_economy::derive_level_sums(&rules, def, &farm.level_records).unwrap();
        farm.employment[0].jobs.insert("peasant_labour".into(), 2);
        let after = building_view(&rules, farm, 0, test_date());
        assert!(after.herds[0].maximum > 0);
        assert_eq!(after.herds[1].maximum, 0);
    }

    #[test]
    fn a_places_projected_yield_is_its_crops_and_fish_a_year_at_the_lands_suitability() {
        let rules = shipped_rules();
        let hunger = |good: &str| rules.goods[index_of(&rules, good)].kcal;
        // Herds produce no milk without a milking method.
        let dairy_only = 0;
        assert_eq!(yield_with(&rules, |_| {}), dairy_only);
        // Two levels of oats at full suitability and one of barley at half.
        let crops = |farm: &mut BuildingState| {
            farm.method_suitability[0][index_of(&rules, "oats")] = 2_000;
            farm.method_suitability[0][index_of(&rules, "barley")] = 500;
        };
        let expected = 300 * 2_000 / 1_000 * hunger("oats") + 50 * 500 / 1_000 * hunger("barley");
        assert!(expected > 0);
        assert_eq!(yield_with(&rules, crops), dairy_only + expected);
        // A method with no levels adds nothing, whatever its suitability.
        assert_eq!(
            yield_with(&rules, |farm| {
                farm.method_suitability[1][index_of(&rules, "white_fish")] = 5_000;
            }),
            dairy_only
        );
    }

    #[test]
    fn projected_farming_yield_includes_fertility_with_one_floor_per_good_and_method() {
        let mut rules = shipped_rules();
        rules.fertility_reference_pm = 550;
        let oats_hunger = rules.goods[index_of(&rules, "oats")].kcal;
        let farm_rule = rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "farm")
            .expect("the farm rule exists");
        farm_rule.methods[0].annual_output = BTreeMap::from([("oats".to_owned(), 1_000)]);

        let mut place = fixture(&rules);
        place.buildings[0].levels = 1;
        place.buildings[0].method_levels = vec![1, 0];
        place.buildings[0].herds = vec![0, 0, 0];
        place.buildings[0].method_suitability[0][index_of(&rules, "oats")] = 1_000;
        assert_eq!(
            yield_with_fertility(&rules, place.clone(), Some(825)),
            1_500 * oats_hunger
        );
        assert_eq!(
            yield_with_fertility(&rules, place.clone(), Some(275)),
            500 * oats_hunger
        );
        assert_eq!(
            yield_with_fertility(&rules, place.clone(), Some(551)),
            1_001 * oats_hunger
        );
        assert_eq!(yield_with_fertility(&rules, place.clone(), Some(0)), 0);
        assert_eq!(
            yield_with_fertility(&rules, place.clone(), None),
            1_000 * oats_hunger,
            "missing land uses the reference fertility"
        );

        // The annual × suitability × quality expression is floored once, rather than before quality is applied.
        rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "farm")
            .expect("the farm rule exists")
            .methods[0]
            .annual_output = BTreeMap::from([("oats".to_owned(), 1)]);
        place.buildings[0].method_suitability[0][index_of(&rules, "oats")] = 999;
        assert_eq!(
            yield_with_fertility(&rules, place.clone(), Some(825)),
            oats_hunger,
            "floor once: 1 × 999 × 825 ÷ (1000 × 550) = 1"
        );

        // Sea output keeps its suitability-only rule; cow_milk stays tied to the herd at either quality.
        rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "farm")
            .expect("the farm rule exists")
            .methods[0]
            .annual_output = BTreeMap::from([("oats".to_owned(), 1_000)]);
        place.buildings[0].method_suitability[0][index_of(&rules, "oats")] = 1_000;
        let farm_rule = rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "farm")
            .expect("the farm rule exists");
        farm_rule.methods[1].resource = "sea".to_owned();
        farm_rule.methods[1].annual_output = BTreeMap::from([("oats".to_owned(), 1_000)]);
        place.buildings[0].method_levels = vec![1, 1];
        place.buildings[0].method_suitability[1][index_of(&rules, "oats")] = 1_000;
        place.buildings[0].herds[0] = 12;
        let unchanged = 1_000 * oats_hunger;
        assert_eq!(
            yield_with_fertility(&rules, place.clone(), Some(825)),
            1_500 * oats_hunger + unchanged
        );
        assert_eq!(
            yield_with_fertility(&rules, place, Some(275)),
            500 * oats_hunger + unchanged
        );
    }

    #[test]
    fn fertility_changes_the_relative_yield_map_colours() {
        let mut rules = shipped_rules();
        let farm_rule = rules
            .buildings
            .iter_mut()
            .find(|building| building.id == "farm")
            .expect("the farm rule exists");
        farm_rule.methods[0].annual_output = BTreeMap::from([("oats".to_owned(), 1_000)]);
        let mut rich = fixture(&rules);
        rich.id = "rich".to_owned();
        rich.buildings[0].levels = 1;
        rich.buildings[0].method_levels = vec![1, 0];
        rich.buildings[0].herds = vec![0, 0, 0];
        rich.buildings[0].method_suitability[0][index_of(&rules, "oats")] = 1_000;
        let mut poor = rich.clone();
        poor.id = "poor".to_owned();
        let land = BTreeMap::from([
            (
                "rich".to_owned(),
                LandCounts {
                    land_cells: BTreeMap::from([("pasture".to_owned(), 1)]),
                    fertility_pm: BTreeMap::from([("pasture".to_owned(), 825)]),
                    fertile_cells: 1,
                    fertile_cells_by_terrain: BTreeMap::new(),
                    sea: 0,
                    ..Default::default()
                },
            ),
            (
                "poor".to_owned(),
                LandCounts {
                    land_cells: BTreeMap::from([("pasture".to_owned(), 1)]),
                    fertility_pm: BTreeMap::from([("pasture".to_owned(), 275)]),
                    fertile_cells: 1,
                    fertile_cells_by_terrain: BTreeMap::new(),
                    sea: 0,
                    ..Default::default()
                },
            ),
        ]);
        let view = build_with_land(
            Some(&rules),
            &EconomyState {
                contracts: ck_economy::contracts::ContractBook::default(),
                culture_goods: BTreeMap::new(),
                waters: ck_economy::Waters::default(),
                next_pop_serial: 1,
                provisional_opening: false,
                places: vec![rich, poor],
                trade: TradeCounters::default(),
            },
            &["rich".to_owned(), "poor".to_owned()],
            &land,
            test_date(),
        );
        assert_eq!(view.yield_values(), [1000, 0]);
    }

    #[test]
    fn herds_without_milking_do_not_add_projected_food() {
        let rules = shipped_rules();
        for herds in [vec![1, 0, 0, 0], vec![10, 18, 15, 0], vec![0, 18, 15, 0]] {
            assert_eq!(yield_with(&rules, |farm| farm.herds.clone_from(&herds)), 0);
        }
    }

    #[test]
    fn meat_does_not_count_toward_the_yield() {
        let rules = shipped_rules();
        let base = yield_with(&rules, |_| {});
        for meat in ["beef", "pork", "mutton"] {
            assert!(
                rules.goods[index_of(&rules, meat)].kcal > 0,
                "{meat} is food"
            );
            // A method's output of the meat at any suitability adds nothing.
            assert_eq!(
                yield_with(&rules, |farm| {
                    farm.method_suitability[0][index_of(&rules, meat)] = 3_000;
                }),
                base,
                "{meat}"
            );
        }
        assert_eq!(
            yield_with(&rules, |farm| farm.herds = vec![27, 1_000, 1_000]),
            base,
            "pigs and sheep, the meat herds, add nothing"
        );
    }

    #[test]
    fn the_shipped_start_builds_a_view_for_every_ireland_place_without_overflow() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let directory = assets.join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).expect("the scenario loads");
        let (state, _) = super::super::economy::starting_economy(&assets, &directory, &scenario)
            .expect("the start builds");
        let rules = shipped_rules();
        let ids: Vec<String> = scenario
            .locations
            .iter()
            .map(|location| location.id.clone())
            .collect();
        let view = build(Some(&rules), &state, &ids, test_date());
        assert_eq!(view.places.len(), 125);
        assert!(view.places.iter().any(|place| place.workers > 0));
        // The map modes: a value for every place, the stockpile ones on the ramp, and a spread of yields across the map.
        let stockpile = view.stockpile_values();
        let yields = view.yield_values();
        assert_eq!((stockpile.len(), yields.len()), (125, 125));
        assert!(
            stockpile
                .iter()
                .all(|value| *value <= 1000 || *value == ck_map::MODE_UNCOLOURED)
        );
        assert!(
            yields
                .iter()
                .all(|value| *value <= 1000 || *value == ck_map::MODE_UNCOLOURED)
        );
        assert!(
            yields.contains(&0) && yields.contains(&1000),
            "the least and the most yield are the ends of the ramp"
        );
        for place in &view.places {
            assert!(
                place.storage_used_ml <= place.storage_capacity_ml,
                "{}: the start fits its stores ({} > {})",
                place.id,
                place.storage_used_ml,
                place.storage_capacity_ml
            );
            for pop in &place.pops {
                assert!(
                    pop.unemployed <= pop.workers,
                    "{}: unemployed never exceed workers",
                    place.id
                );
            }
        }
    }

    #[test]
    fn serialized_economy_rebuilds_the_same_field_for_field_housing_view() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let directory = assets.join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).expect("the scenario loads");
        let (state, _) = super::super::economy::starting_economy(&assets, &directory, &scenario)
            .expect("the start builds");
        let rules = shipped_rules();
        let ids: Vec<String> = scenario
            .locations
            .iter()
            .map(|location| location.id.clone())
            .collect();

        let view_at_save = build(Some(&rules), &state, &ids, test_date());
        let bytes = state.to_bytes().expect("the economy state serializes");
        let mut loaded = EconomyState::from_bytes(&bytes).expect("the economy state loads");
        ck_economy::rehydrate_market_prices(&rules, &mut loaded).unwrap();
        assert_eq!(loaded, state, "saved counters and carries are unchanged");
        assert_eq!(
            build(Some(&rules), &loaded, &ids, test_date()),
            view_at_save,
            "a loaded state's derived housing fields match the view at the save boundary"
        );
    }
    #[test]
    fn demographic_view_includes_away_disease_members_and_months() {
        use ck_economy::{
            Hands, Job, JobKind,
            away::AwayRow,
            disease::{DiseaseCell, DiseaseTrack},
            population::Sex,
        };
        let rules = shipped_rules();
        let mut place = fixture(&rules);
        let mut track = DiseaseTrack {
            introduction_ppm: 450_000,
            cells: std::array::from_fn(|_| DiseaseCell::default()),
        };
        track.cells[0] = DiseaseCell::new(0, 3, 4);
        place.pops[0]
            .disease_state
            .diseases
            .insert("measles".into(), track);
        place.pops[0].demography.prepare_month(768, 10);
        place.pops[0].demography.death("measles", Sex::Man);
        place.pops[0].demography.prepare_month(768, 11);
        place.trade.jobs.push(Job {
            number: 1,
            pop: 0,
            kind: JobKind::Held { origin: vec![] },
            made: 0,
            need_goods: vec![],
            need_animals: vec![],
            stock: vec![],
            animals: vec![],
            fleece: BTreeMap::new(),
            hands: Some(Hands {
                pop: 0,
                count: 3,
                by_building: vec![],
                rows: vec![AwayRow {
                    building: None,
                    job: None,
                    sex: Sex::Man,
                    count: 3,
                    flagged: 0,
                    disease: BTreeMap::from([("measles".into(), [0, 1, 2])]),
                    conditions: BTreeMap::new(),
                    plague: [3, 0, 0, 0],
                }],
                started: 0,
                done: 10,
                paid: vec![],
            }),
            given_up: None,
        });
        let view = demographic_view(&rules, &place, 0, None);
        let measles = view
            .diseases
            .iter()
            .find(|row| row.id == "measles")
            .unwrap();
        assert_eq!(
            (measles.sick, measles.immune, measles.introduction_ppm),
            (4, 6, 450_000)
        );
        assert_eq!(view.open_month, Some(768 * 12 + 11));
        assert_eq!(view.months[0].deaths["measles"].men, 1);
    }
}
