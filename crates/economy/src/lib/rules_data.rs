//! Rules data.

use crate::core_errors::DataError;
use crate::method_rules::{Method, RecipeInput, spread};
use crate::state_records::supply::Input;
use crate::{
    BTreeMap, BuildingCost, BuildingType, Deserialize, EventRules, ExpeditionRules, Genetics, Good,
    GoodsClass, HerdSpecies, LifeCycle, Path, Peoples, Personality, PopType, VehicleKind, births,
    body, cold, contracts, deaths, default_clothing_near_pm, default_hire_pm, default_leave_pm,
    default_near_pm, default_security_points, default_status_points, disease_data, food_energy, fs,
    good_categories, status, weight,
};
use num_bigint::BigUint;

/// An authored economy rules file.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    /// Identity of this immutable rules instance for derived supply plans.
    #[serde(skip)]
    pub supply_rules_identity: RulesIdentity,
    /// Construction costs by building type and structural form.
    #[serde(default)]
    pub building_costs: BTreeMap<String, BTreeMap<String, BuildingCost>>,
    /// Building-only class supply overrides, in per-mille by class and good.
    #[serde(default)]
    pub building_class_values: BTreeMap<String, BTreeMap<String, u64>>,
    /// Classes of goods with a rule of their own, by class key.
    #[serde(default)]
    pub goods_class: BTreeMap<String, GoodsClass>,
    /// What every home makes from its meals, if anything (CK-875).
    #[serde(default)]
    pub meal_output: Option<crate::MealOutput>,
    /// Data-defined contracts between pops.
    #[serde(default)]
    pub contract_kinds: Vec<contracts::ContractKind>,
    /// Display-only category tree.
    #[serde(default)]
    pub categories: Vec<good_categories::Category>,
    /// Cultural knowledge and taste defaults by superculture or culture.
    #[serde(default)]
    pub culture_goods: BTreeMap<String, crate::state_records::culture::Defaults>,
    /// Whole status profiles inherited by culture, subgroup and superculture.
    #[serde(default)]
    pub status_profile: BTreeMap<String, status::Profile>,
    /// Per-pop wanted status overrides at each culture level.
    #[serde(default)]
    pub status_wanted: BTreeMap<String, BTreeMap<String, i64>>,
    /// Satisfaction points lost for a complete status gap.
    #[serde(default = "default_status_points")]
    pub status_pts: u16,
    /// Per-pop wanted security overrides at each culture level (CK-471).
    #[serde(default)]
    pub security_wanted: BTreeMap<String, BTreeMap<String, i64>>,
    /// Per-pop retinue security modifier overrides at each culture level (CK-471).
    #[serde(default)]
    pub security_retinue: BTreeMap<String, BTreeMap<String, i64>>,
    /// Satisfaction points lost for a complete security gap (CK-471).
    #[serde(default = "default_security_points")]
    pub security_pts: u16,
    /// Starting parameters for cultural demand and market retention.
    #[serde(default)]
    pub goods_foundation: crate::state_records::culture::Parameters,
    /// Whole carcass units one full-time butcher can process in a month.
    pub butcher_units_per_month: u64,
    /// Opening share of each herd maximum, numerator and denominator.
    pub herd_start_share: [u64; 2],
    /// A herd's standard level in per-mille of its maximum (CK-430, r163): owners offer the animals above it and want the animals
    /// below it. It is not the opening share.
    pub herd_standard_pm: u64,
    /// Parameters for the opening distribution.
    #[serde(default)]
    pub herd_opening: HerdOpening,
    /// Herd species in canonical order.
    #[serde(default)]
    pub herd_species: Vec<HerdSpecies>,
    /// Goods in canonical authoring order.
    pub goods: Vec<Good>,
    /// Population types.
    pub pop_types: Vec<PopType>,
    /// Starting necessities, niceties and luxuries by population type, in per-mille.
    #[serde(default)]
    pub starting_needs_pm: BTreeMap<String, [u16; 3]>,
    /// Validated culture and language data.
    #[serde(skip)]
    pub peoples: Peoples,
    /// Validated genetic data: haplogroup tables, start sets and trait rules (CK-361).
    #[serde(skip)]
    pub genetics: Genetics,
    /// Validated personality data: pairs, birth, humour drift, stress, standing and opinion (CK-362).
    #[serde(skip)]
    pub personality: Personality,
    /// Validated character event data: the catalog, events, deeds, precedence and skills (CK-363).
    #[serde(skip)]
    pub events: EventRules,
    /// Validated life-cycle data: death, majority, relations, conception and the name pools (CK-364).
    #[serde(skip)]
    pub lifecycle: LifeCycle,
    /// Shared population and character death causes in stable order.
    #[serde(skip)]
    pub causes: deaths::Causes,
    /// Authored infectious-disease parameters and seasonal profiles.
    #[serde(skip)]
    pub diseases: disease_data::Diseases,
    /// Religions present in the simulation.
    pub religions: Vec<String>,
    /// Land terrain names in the same order as the map terrain palette.
    pub terrain_order: Vec<String>,
    /// Footprint per building level, in square metres.
    pub footprint_m2: BTreeMap<String, i64>,
    /// Developed footprint per capacity unit of a producing building.
    pub footprint_m2_per_unit: BTreeMap<String, i64>,
    /// Housing capacity per building level.
    pub housing_per_level: BTreeMap<String, u32>,
    /// Thousandths of a housing place per capacity unit.
    pub housing_milli_per_unit: BTreeMap<String, u32>,
    /// Housing quality class per building type.
    pub housing_class: BTreeMap<String, String>,
    /// Housing classes ordered from lowest to highest quality.
    pub housing_classes: Vec<String>,
    /// Natural makeshift shelter in thousandths of a person per land cell.
    pub shelter_pm: BTreeMap<String, u16>,
    /// Annual dependent deaths at full fuel shortage, per mille.
    #[serde(skip)]
    pub fuel_deaths_pm_year: u16,
    /// Annual delivery and partner rules.
    #[serde(default)]
    pub birth_rules: births::BirthRules,
    /// Annual steady death-cause rates and modifiers.
    #[serde(default)]
    pub steady_deaths: deaths::SteadyRules,
    /// Authored food energy coefficients.
    #[serde(default)]
    pub food_energy: food_energy::FoodEnergyRules,
    /// Nutrition and starvation rates for the population weight model.
    #[serde(default)]
    pub weight: weight::WeightRules,
    /// Height, strength and the diet diseases of the body (CK-459).
    #[serde(default)]
    pub body: body::BodyRules,
    /// Hourly cold exposure and hearth capacity.
    #[serde(default)]
    pub cold: cold::ColdRules,
    /// Temperature below which heating is needed, in tenths of a degree Celsius.
    #[serde(default)]
    pub fuel_heat_base_tenths: i64,
    /// Comfort heating allowance as a share of survival heating, per mille.
    #[serde(default)]
    pub comfort_heat_pm: u16,
    /// Fraction of open positions filled each month, in per-mille.
    #[serde(default = "default_hire_pm")]
    pub hire_pm: u16,
    /// Minimum proportional improvement required for a wage-driven quit, in per-mille.
    #[serde(default)]
    pub quit_margin_pm: u64,
    /// Fraction of a source pop that may leave each month, in per-mille.
    #[serde(default = "default_leave_pm")]
    pub leave_pm: u16,
    /// Buildable allowance before terrain contributions, in square metres.
    pub buildable_base_m2: u64,
    /// Buildable allowance per land cell by terrain, in square metres.
    pub buildable_per_cell_m2: BTreeMap<String, u64>,
    /// Starting development in thousandths.
    pub starting_development_pm: u32,
    /// Fertility that preserves the existing output, in per-mille.
    pub fertility_reference_pm: u16,
    /// Building definitions.
    pub buildings: Vec<BuildingType>,
    /// Seasonal shares by product, each summing to 1000.
    pub seasons: BTreeMap<String, Vec<u16>>,
    /// Response curves by name, with strictly increasing x coordinates.
    pub curves: BTreeMap<String, Vec<[i32; 2]>>,
    /// Zero-hunger good consumption, in millionths of a unit per person per day.
    #[serde(default)]
    pub ticking_rates_million: BTreeMap<String, BTreeMap<String, u64>>,
    /// Diet shares by profile and good, in ‰.
    pub diet_profiles: BTreeMap<String, BTreeMap<String, u16>>,
    /// Niceties and luxuries buy-order shares by population type and tier, in ‰.
    #[serde(default)]
    pub comfort_profiles: BTreeMap<String, BTreeMap<String, BTreeMap<String, u16>>>,
    /// Land suitability by terrain and product key, in ‰.
    pub suitability: BTreeMap<String, BTreeMap<String, u16>>,
    /// Grazing suitability by terrain and animal key, in ‰.
    pub grazing: BTreeMap<String, BTreeMap<String, u16>>,
    /// What the goods that animals eat are to each species (CK-887).
    #[serde(default)]
    pub animal_feed: crate::stored_feed::AnimalFeed,
    /// What the season leaves of the ground's feed, January first, in ‰ (CK-886).
    #[serde(default = "all_year_grazing")]
    pub grazing_pm: Vec<u16>,
    /// Extra margin a method switch must earn, in per-mille of staying value.
    #[serde(default = "default_method_switch_margin_pm")]
    pub method_switch_margin_pm: u16,
    /// Share of a digging building's work that may go into digging by the day, in per-mille.
    #[serde(default)]
    pub digging_limit_pm: u16,
    /// How far beyond its land a place may cut forest and bog, and what the distance costs (CK-734).
    #[serde(default)]
    pub outside_ground: crate::ore_claims::free_ground::OutsideGround,
    /// The goods dug by the day, derived at load from the methods that name them, in the order of goods.
    #[serde(skip)]
    pub dug_goods: Vec<crate::DugGood>,
    /// Near-term share of the 240-day food target, in per-mille.
    #[serde(default = "default_near_pm")]
    pub food_near_pm: u16,
    /// Near-term share of the 240-day comfort target, in per-mille.
    #[serde(default = "default_near_pm")]
    pub comfort_near_pm: u16,
    /// Near-term share of the 240-day fuel target, in per-mille.
    #[serde(default = "default_near_pm")]
    pub fuel_near_pm: u16,
    /// Near-term share of the annual clothing target, in per-mille.
    #[serde(default = "default_clothing_near_pm")]
    pub clothing_near_pm: u16,
    /// How much food a place has of its first year's need before the start gives it clothing work, in thousandths: at least 1000 (CK-816).
    pub opening_food_before_clothing_pm: u16,
    /// Target-price response in per-mille.
    pub price_k_pm: u32,
    /// The most a swap's starter may lose to rounding, as a share of what it gives, in per-mille (CK-391).
    #[serde(default = "default_swap_loss_limit_pm")]
    pub swap_loss_limit_pm: u16,
    /// Hours after it was made that a job not started is given up (CK-431, r5 3.4: 30 days, a proposal).
    #[serde(default = "default_job_giveup_hours")]
    pub job_giveup_hours: u64,
    /// Hours after a job is given up that an animal nobody took is slaughtered (r5 3.2: 30 days, a proposal).
    #[serde(default = "default_held_animal_hours")]
    pub held_animal_hours: u64,
    /// The kinds of vehicle, in canonical order (CK-431).
    #[serde(default)]
    pub vehicles: Vec<VehicleKind>,
    /// The numbers of an expedition that are not a vehicle's (CK-432).
    #[serde(default)]
    pub expedition: ExpeditionRules,
    /// The tide of the travel rules beside this file (CK-493), which a party at a tidal stretch waits on; none when no travel rules lie
    /// beside it, and every stretch is then open.
    #[serde(skip)]
    pub tide: Option<ck_sim::tide::Tide>,
    /// What the same travel rules say of a crossing over water (CK-740); none when none lie beside this file.
    #[serde(skip)]
    pub crossings: Option<crate::ore_claims::across_water::CrossingRules>,
}

/// Parameters for the seeded opening herd distribution.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HerdOpening {
    /// Chance per mille of keeping pigs and sheep.
    pub keep_pm: u16,
    /// Court sizes separating the three chances.
    pub court_thresholds: [u64; 2],
    /// Horse keeping chances by court size.
    pub court_chances: [u16; 3],
    /// Divisor of the grazing bonus.
    pub grazing_divisor: i64,
    /// Inclusive per-mille spread bounds.
    pub spread: [u64; 2],
    /// Demesne rank multiplier per mille.
    pub demesne_rank_pm: u64,
    /// Minimum head per farming level.
    pub floor_per_level: u64,
}

impl Default for HerdOpening {
    fn default() -> Self {
        Self {
            keep_pm: 750,
            court_thresholds: [40, 80],
            court_chances: [250, 500, 750],
            grazing_divisor: 4,
            spread: [500, 1500],
            demesne_rank_pm: 1500,
            floor_per_level: 1,
        }
    }
}

const fn default_job_giveup_hours() -> u64 {
    720
}

const fn default_held_animal_hours() -> u64 {
    720
}

/// Without a calendar all ground feeds the whole year.
fn all_year_grazing() -> Vec<u16> {
    vec![1000; 12]
}

fn default_method_switch_margin_pm() -> u16 {
    200
}

fn default_swap_loss_limit_pm() -> u16 {
    100
}

/// The tide of the travel rules beside an economy rules file, if there are any (CK-493). The travel rules are read as the application reads
/// them, strictly (so the removed `tide_thousandths`, or any unknown key, is refused here by name, whether or not the game plans trips),
/// over the cosine table of the weather rules beside them, which the planning reads too. A file that is absent means no tide, and every
/// strand is then open; a file that cannot be read is an error and never an open strand. Travel rules with no weather rules beside them
/// (a game with no weather) are validated all the same and give no tide. The crossings are theirs with or without a weather.
pub(super) fn load_travel(
    path: &Path,
) -> Result<
    (
        Option<ck_sim::tide::Tide>,
        Option<crate::ore_claims::across_water::CrossingRules>,
    ),
    DataError,
> {
    use crate::ore_claims::across_water::CrossingRules;
    let travel_path = path.with_file_name("travel.toml");
    let text = match fs::read_to_string(&travel_path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok((None, None)),
        Err(error) => {
            return Err(DataError {
                file: travel_path.display().to_string(),
                entry: "<file>".to_owned(),
                problem: error.to_string(),
            });
        }
    };
    let refuse = |file: &Path, problem: String| DataError {
        file: file.display().to_string(),
        entry: "<document>".to_owned(),
        problem,
    };
    let weather_path = path.with_file_name("weather.toml");
    let weather = match fs::read_to_string(&weather_path) {
        Ok(weather) => weather,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            // A game with no weather rules has no cosine table to compute a tide over: the travel rules are validated as they are
            // read (the removed key is refused by name), and the game then has no tide. A scenario that has a tidal stretch is refused
            // by the application when it starts (`require_the_tide_for_tidal_stretches`).
            let rules = ck_sim::travel::TravelRules::parse(&text)
                .map_err(|problem| refuse(&travel_path, problem))?;
            return Ok((None, Some(CrossingRules::of(&rules))));
        }
        Err(error) => return Err(refuse(&weather_path, error.to_string())),
    };
    let weather = ck_sim::weather::WeatherRules::parse(&weather)
        .map_err(|problem| refuse(&weather_path, problem))?;
    ck_sim::travel::TravelRules::parse_with_cosine(&text, &weather.cosine)
        .map(|rules| (Some(rules.tide()), Some(CrossingRules::of(&rules))))
        .map_err(|problem| refuse(&travel_path, problem))
}

pub(super) fn load_demographic_rules(rules: &mut Rules, path: &Path) -> Result<(), DataError> {
    let cause_path = path.with_file_name("causes.toml");
    let cause_text = fs::read_to_string(&cause_path).map_err(|error| DataError {
        file: cause_path.display().to_string(),
        entry: "<file>".to_owned(),
        problem: error.to_string(),
    })?;
    rules.causes = deaths::Causes::parse(&cause_text).map_err(|problem| DataError {
        file: cause_path.display().to_string(),
        entry: "<document>".to_owned(),
        problem,
    })?;
    let disease_path = path.with_file_name("diseases.toml");
    let disease_text = fs::read_to_string(&disease_path).map_err(|error| DataError {
        file: disease_path.display().to_string(),
        entry: "<file>".to_owned(),
        problem: error.to_string(),
    })?;
    rules.diseases = disease_data::Diseases::parse(&disease_text).map_err(|problem| DataError {
        file: disease_path.display().to_string(),
        entry: "<document>".to_owned(),
        problem,
    })?;
    for disease in &rules.diseases.disease {
        if !rules
            .causes
            .cause
            .iter()
            .any(|cause| cause.id == disease.id && cause.category == "infectious")
        {
            return Err(DataError {
                file: disease_path.display().to_string(),
                entry: disease.id.clone(),
                problem: "missing infectious cause".to_owned(),
            });
        }
    }
    Ok(())
}

/// The error for the data at `entry`, with what is wrong with it.
#[must_use]
pub fn missing_data(entry: String, problem: &str) -> DataError {
    DataError {
        file: "economy rules".to_owned(),
        entry,
        problem: problem.to_owned(),
    }
}

/// Runtime identity for one immutable set of rules; never serialized.
#[derive(Debug, Default)]
pub struct RulesIdentity(pub(crate) std::sync::Arc<RulesIdentityInner>);

#[derive(Debug, Default)]
pub(crate) struct RulesIdentityInner {
    class_index: std::sync::OnceLock<crate::rules_class_index::RulesClassIndex>,
    /// The rules for forecasts, where they differ from these (CK-877).
    pub(crate) judging: std::sync::OnceLock<Option<Box<Rules>>>,
}

impl RulesIdentity {
    #[inline]
    pub(crate) fn class_index(&self, rules: &Rules) -> &crate::rules_class_index::RulesClassIndex {
        self.0
            .class_index
            .get_or_init(|| crate::rules_class_index::RulesClassIndex::build(rules))
    }
}

impl Clone for RulesIdentity {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for RulesIdentity {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for RulesIdentity {}

/// What the work makes.
pub const GOOD: &str = "salted_meat";

/// The place of salted meat among the goods, if the rules have it.
#[must_use]
pub fn good(rules: &Rules) -> Option<usize> {
    rules.goods.iter().position(|good| good.id == GOOD)
}

/// Whether the homes burn a good for its heat and it is kept for nothing else: wood, turf and dried manure, but not tallow.
#[inline]
#[must_use]
pub fn is_home_fuel(good: &Good) -> bool {
    good.category == "fuel" && good.category_supplied("fuel", 1) > 0
}

pub(crate) fn is_comfort_good(rules: &Rules, good: &Good) -> bool {
    rules
        .comfort_profiles
        .values()
        .flat_map(|tiers| tiers.values())
        .flat_map(|classes| classes.iter())
        .any(|(class, &share)| share > 0 && good.category_supplied(class, 1) > 0)
}

/// Whether `input` takes zero annual procurement or storage capacity: fuel or comfort goods on a `fuel_after_homes` method, and anything on
/// a method that works to order, as nobody knows a year ahead what will be ordered (CK-877).
#[must_use]
pub fn is_zero_procurement_input(rules: &Rules, method: &Method, input: &Input) -> bool {
    if method.made_to_order.is_some() {
        return true;
    }
    if !method.fuel_after_homes {
        return false;
    }
    match input {
        Input::Class { id, .. } => id == "fuel",
        Input::Good(index) => rules
            .goods
            .get(*index)
            .is_some_and(|good| is_comfort_good(rules, good)),
        Input::BuildingClass(_) => false,
    }
}

/// Recipe-AST sibling of [`is_zero_procurement_input`].
#[must_use]
pub(crate) fn is_zero_procurement_recipe_input(
    rules: &Rules,
    method: &Method,
    input: &RecipeInput,
) -> bool {
    if method.made_to_order.is_some() {
        return true;
    }
    if !method.fuel_after_homes {
        return false;
    }
    match input {
        RecipeInput::Class(id) => id == "fuel",
        RecipeInput::Good(id) => rules
            .goods
            .iter()
            .find(|good| &good.id == id)
            .is_some_and(|good| is_comfort_good(rules, good)),
        _ => false,
    }
}

/// Compares two goods by price for what each supplies, the cheaper first. Each is given by its index and its supply.
#[inline]
#[must_use]
pub fn compare_effective_rate(
    prices: &[u64],
    a: (usize, u128),
    b: (usize, u128),
) -> std::cmp::Ordering {
    let left = u128::from(prices[a.0]).checked_mul(b.1);
    let right = u128::from(prices[b.0]).checked_mul(a.1);
    match (left, right) {
        (Some(left), Some(right)) => left.cmp(&right),
        _ => (BigUint::from(prices[a.0]) * BigUint::from(b.1))
            .cmp(&(BigUint::from(prices[b.0]) * BigUint::from(a.1))),
    }
}

/// Rank class members with their effective `supply * quality_pm` by price per effective class unit,
/// preserving good order on ties.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub(crate) fn class_ranking_with_effective(
    rules: &Rules,
    prices: &[u64],
    class: &str,
    quality: &BTreeMap<String, u64>,
    dearest_first: bool,
) -> Result<Vec<(usize, u128)>, DataError> {
    if prices.len() != rules.goods.len() {
        return Err(missing_data(
            "class.prices".to_owned(),
            "price dimensions do not match goods",
        ));
    }
    let mut members = Vec::new();
    rules.for_each_category_member(class, |index, supplied| {
        let quality_pm = if quality.is_empty() {
            1000
        } else {
            quality.get(&rules.goods[index].id).copied().unwrap_or(1000)
        };
        if quality_pm == 0 {
            return Err(missing_data(
                "class.quality".to_owned(),
                "quality must be positive",
            ));
        }
        members.push((index, supplied * u128::from(quality_pm)));
        Ok(())
    })?;
    members.sort_by(|&a, &b| {
        let order = compare_effective_rate(prices, a, b);
        if dearest_first {
            order.reverse()
        } else {
            order
        }
    });
    Ok(members)
}

/// Cheapest class member `(good_index, supplied * quality_pm)`, matching
/// `class_ranking(..., false).first()` without allocating or sorting.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub(crate) fn cheapest_class_member(
    rules: &Rules,
    prices: &[u64],
    class: &str,
    quality: &BTreeMap<String, u64>,
) -> Result<Option<(usize, u128)>, DataError> {
    if prices.len() != rules.goods.len() {
        return Err(missing_data(
            "class.prices".to_owned(),
            "price dimensions do not match goods",
        ));
    }
    let mut best: Option<(usize, u128)> = None;
    rules.for_each_category_member(class, |index, supplied| {
        let quality_pm = if quality.is_empty() {
            1000
        } else {
            quality.get(&rules.goods[index].id).copied().unwrap_or(1000)
        };
        if quality_pm == 0 {
            return Err(missing_data(
                "class.quality".to_owned(),
                "quality must be positive",
            ));
        }
        let candidate = (index, supplied * u128::from(quality_pm));
        if best.is_none_or(|cur| compare_effective_rate(prices, candidate, cur).is_lt()) {
            best = Some(candidate);
        }
        Ok(())
    })?;
    Ok(best)
}

/// Rank class members by price per effective class unit, preserving good order on ties.
///
/// # Errors
/// Returns an error if the class has no member with a price, or a total overflows.
pub fn class_ranking(
    rules: &Rules,
    prices: &[u64],
    class: &str,
    quality: &BTreeMap<String, u64>,
    dearest_first: bool,
) -> Result<Vec<usize>, DataError> {
    Ok(
        class_ranking_with_effective(rules, prices, class, quality, dearest_first)?
            .into_iter()
            .map(|(index, _)| index)
            .collect(),
    )
}

/// Effective class supply for building maintenance, in per-mille per good.
/// Other economy consumers continue to use the good's ordinary supply.
#[must_use]
pub fn building_class_supply(rules: &Rules, good: &Good, class: &str) -> u128 {
    rules
        .building_class_values
        .get(class)
        .and_then(|values| values.get(&good.id))
        .map_or_else(
            || good.category_supplied(class, 1),
            |&value| u128::from(value),
        )
}

/// The goods a method's annual output makes that supply the `tools` class (CK-454, CK-498), in the rules' good order: its levels meet
/// their tools need from that nominal output first, counted once in forecasts, drawing the goods one after another in this order.
/// By-products do not count, and neither does a water method's catch, which is not debited from a nominal output.
#[must_use]
pub fn tools_goods(rules: &Rules, method: &Method) -> Vec<usize> {
    rules
        .goods
        .iter()
        .enumerate()
        .filter(|(_, good)| {
            method.annual_output.contains_key(&good.id)
                && good.category_supplied("tools", 1) > 0
                && spread(&method.id).is_none()
        })
        .map(|(index, _)| index)
        .collect()
}
