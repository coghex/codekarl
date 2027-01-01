//! Storage opening.

use super::{
    BTreeMap, BuildingForm, BuildingState, DataError, Employment, PopState, ProductionJob,
    RecipeState, Rules, StorageIdentity, StorageStart, WAGE_HISTORY_MONTHS, building_condition,
    building_job_pools, missing_data, population,
};

pub(super) fn storehouse_kinds(
    rules: &Rules,
    production: &BTreeMap<String, u64>,
    levels: u32,
) -> Vec<u32> {
    let goods_by_kind: [&[&str]; 3] = [
        &["oats", "barley", "peas_beans"],
        &[
            "cow_milk",
            "beef",
            "pork",
            "mutton",
            "white_fish",
            "oily_fish",
            "salmon",
            "eels",
            "freshwater_fish",
            "shellfish",
            "seaweed",
            "bird_game",
            "seabird_eggs",
            "apples",
            "vegetables",
        ],
        &["ale", "mead", "wine"],
    ];
    let capacity_ml = 50_u128 * 720 * 1000;
    let mut assigned = [0_u32; 3];
    for _ in 0..levels {
        let values = goods_by_kind
            .iter()
            .enumerate()
            .map(|(index, goods)| {
                goods
                    .iter()
                    .map(|id| {
                        let quantity = u128::from(production.get(*id).copied().unwrap_or(0));
                        let volume = rules
                            .goods
                            .iter()
                            .find(|good| good.id == *id)
                            .map_or(0, |good| u128::from(good.volume_ml));
                        quantity.saturating_mul(volume)
                    })
                    .sum::<u128>()
                    .saturating_sub(u128::from(assigned[index]) * capacity_ml)
            })
            .collect::<Vec<_>>();
        let mut choice = 0;
        for index in 1..3 {
            if values[index] > values[choice] {
                choice = index;
            }
        }
        assigned[choice] += 1;
    }
    assigned.to_vec()
}

#[derive(Clone)]
pub(super) struct OpeningTurn {
    pub(super) building: usize,
    pub(super) job: ProductionJob,
    pub(super) places: u64,
    /// Where the job's turn in the two passes ends, short of its places: at a camp's fuel hands (CK-740).
    pub(super) fuel_hands: Option<u64>,
    pub(super) carry: population::HireCarry,
}

/// The three passes of the opening's hiring: the jobs that aim at a sex, then all jobs, then the places of a camp by need above its fuel
/// hands, from the people still without work (CK-740).
impl OpeningTurn {
    pub(super) const fn sits_out(&self, pass: usize) -> bool {
        match pass {
            0 => self.job.sex_target.is_none(),
            1 => false,
            _ => self.fuel_hands.is_none(),
        }
    }

    /// How many people may hold the job at the end of a pass.
    pub(super) fn most(&self, pass: usize) -> u64 {
        self.fuel_hands
            .filter(|_| pass < 2)
            .map_or(self.places, |hands| hands.min(self.places))
    }
}

pub(super) fn starting_vacancies(
    rules: &Rules,
    buildings: &[BuildingState],
) -> Result<Vec<String>, DataError> {
    let mut report = Vec::new();
    for (index, building) in buildings.iter().enumerate() {
        let def = rules
            .buildings
            .iter()
            .find(|d| d.id == building.kind)
            .ok_or_else(|| missing_data("employment".into(), "building missing"))?;
        for pool in building_job_pools(def, building)? {
            let filled = building
                .employment
                .iter()
                .try_fold(0_u64, |sum, entry| {
                    sum.checked_add(entry.jobs.get(&pool.job.id).copied().unwrap_or(0))
                })
                .ok_or_else(|| missing_data("employment".into(), "filled count overflow"))?;
            let missing = pool.places.saturating_sub(filled);
            if missing > 0 {
                report.push(format!(
                    "building {index} ({}) job {}: {missing} vacancies",
                    building.kind, pool.job.id
                ));
            }
        }
    }
    Ok(report)
}

/// A storehouse as the scenario writes it.
///
/// # Errors
/// Returns an error for a start that does not fit the rules.
pub fn opening_storage(
    rules: &Rules,
    pops: &[PopState],
    authored: &StorageStart,
    place: &str,
    index: usize,
) -> Result<BuildingState, DataError> {
    let entry = format!("places.{place}.storage.{index}");
    rules
        .buildings
        .iter()
        .find(|item| item.id == authored.kind)
        .ok_or_else(|| missing_data(entry.clone(), "storage building kind is missing"))?;
    let owner = match authored.owner_type.as_str() {
        "religious" => "clergy",
        "noble" => "noble",
        "peasant" => "peasant",
        _ => return Err(missing_data(entry, "unknown storage owner type")),
    };
    if authored.kind == "granary"
        && !pops
            .iter()
            .any(|pop| pop.kind == owner && (pop.workers > 0 || pop.dependents > 0))
    {
        return Err(missing_data(entry, "granary has no pop of its owner type"));
    }
    Ok(BuildingState {
        form: BuildingForm::from_storage_method(&authored.method)
            .ok_or_else(|| missing_data(entry.clone(), "unknown storage build method"))?,
        condition: building_condition::StructuralCondition::default(),
        monthly_make: BTreeMap::new(),
        workers_part: crate::WorkersPart::default(),
        digging: crate::Digging::default(),
        storage: Some(StorageIdentity {
            owner_type: authored.owner_type.clone(),
        }),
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
        kind: authored.kind.clone(),
        levels: authored.levels,
        units: 0,
        method_levels: vec![authored.levels],
        level_records: crate::LevelRecords::default(),
        herds: Vec::new(),
        employment: vec![Employment::default(); pops.len()],
        stock: vec![0; rules.goods.len()],
        storehouse_accounts: None,
        production_carries: Vec::new(),
        method_suitability: Vec::new(),
        herd_birth_carries: Vec::new(),
        herd_death_carries: Vec::new(),
        recipe_state: RecipeState::default(),
        herd_product_carries: Vec::new(),
        herd_grazing_sums: Vec::new(),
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
    })
}
