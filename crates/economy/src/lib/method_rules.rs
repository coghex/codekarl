//! Method rules.

use super::{BTreeMap, Deserialize, FOOD_NEED, SexShares, default_activity};

#[cfg(any(test, feature = "test-fixtures"))]
use super::BuildingType;

/// One ordered kind of position offered by a production method or building.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProductionJob {
    /// Optional maximum share for each sex.
    #[serde(default)]
    pub sex_max: Option<SexShares>,
    /// Optional target composition, summing to 1000 per-mille.
    #[serde(default)]
    pub sex_target: Option<SexShares>,
    /// Stable key shared by methods of a building.
    pub id: String,
    /// Average MET during the working day.
    #[serde(default = "default_activity")]
    pub activity: u16,
    /// Positions per level.
    pub places: u16,
    /// Eligible population types in preference order.
    pub pop_types: Vec<String>,
    /// Wage share in per-mille.
    pub wage_weight_pm: u16,
    /// Whether this position manages production.
    pub manager: bool,
}

/// How a job that several kinds of people may hold asks them (CK-818).
impl ProductionJob {
    /// Whether several kinds of people may hold it.
    #[inline]
    #[must_use]
    pub const fn is_mixed(&self) -> bool {
        self.pop_types.len() > 1
    }

    /// Whether it takes this kind before the month's ordinary hiring: of several kinds only the first.
    #[inline]
    #[must_use]
    pub fn takes_ahead(&self, kind: &str) -> bool {
        if self.is_mixed() {
            self.pop_types[0] == kind
        } else {
            self.pop_types.iter().any(|item| item == kind)
        }
    }

    /// The kinds asked after the first.
    #[inline]
    #[must_use]
    pub fn later_kinds(&self) -> &[String] {
        self.pop_types.get(1..).unwrap_or_default()
    }

    /// Whether the start asks its later kinds only once the peasants without work had their turn to become labourers (CK-707).
    #[inline]
    #[must_use]
    pub fn asks_peasants_second(&self) -> bool {
        self.is_mixed() && self.pop_types[0] == "labourer"
    }

    /// The kind that people from other work or other places become when they take it.
    #[inline]
    #[must_use]
    pub fn newcomers_become(&self) -> Option<&str> {
        let first = self.pop_types.first()?.as_str();
        matches!(first, "clergy" | "labourer").then_some(first)
    }
}

/// The input a recipe draws from a building's herd or goods.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum RecipeInput {
    /// A whole live head, removed when butchering starts.
    Butcher(String),
    /// A head-month of milk, without removing the head.
    Milk(String),
    /// The fleece of a species, without removing the head.
    Shear(String),
    /// An input from the building's stock and pantry.
    Good(String),
    /// A functional class drawn from its member goods.
    Class(String),
}

/// An additional exact good or class input for one recipe batch.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RecipeIngredient {
    /// Direct good or functional class consumed by this ingredient.
    pub input: RecipeInput,
    /// Quantity per batch in the input's authored units.
    pub quantity: ProductionRatio,
}

/// An output proportional to the physical amount of an input class consumed.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PhysicalByproduct {
    /// Class whose physical member quantities are counted.
    pub input_class: String,
    /// Specific good made by this byproduct.
    pub output_good: String,
    /// Output units per physical input unit.
    pub quantity: ProductionRatio,
}

/// One method recipe, in data order for ties in output value per work-day.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// Herd use or good consumed by the recipe.
    pub input: RecipeInput,
    /// Whole input units in the recipe's batch (one unless specified).
    #[serde(default = "one_recipe_input")]
    pub input_units: u64,
    /// Denominator of the primary input's exact quantity per batch.
    #[serde(default = "one_recipe_input")]
    pub input_denominator: u64,
    /// Additional goods or class inputs consumed per batch.
    #[serde(default)]
    pub extra_inputs: Vec<RecipeIngredient>,
    /// Outputs tied to the physical quantity of a class input.
    #[serde(default)]
    pub physical_byproducts: Vec<PhysicalByproduct>,
    /// Thousandths of a work-day per input batch.
    pub work_milli: u64,
    /// Thousandths of each output per input batch, before any season share.
    pub outputs_milli: BTreeMap<String, u64>,
    /// Optional output season or permitted shearing season.
    #[serde(default)]
    pub season: Option<String>,
}

fn one_recipe_input() -> u64 {
    1
}

/// A positive exact coefficient in authored production rules.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProductionRatio {
    /// Whole numerator.
    pub numerator: u64,
    /// Positive whole denominator.
    pub denominator: u64,
}

/// Data describing one production method available to a building.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Method {
    /// Whether this method grows seasonal crops.
    #[serde(default)]
    pub grows: bool,
    /// Ordered positions offered by this method.
    #[serde(default)]
    pub jobs: Vec<ProductionJob>,
    /// Producing job by good; omitted goods use pooled ordinary jobs.
    #[serde(default)]
    pub made_by: BTreeMap<String, String>,
    /// The producer job whose attributed days provide recipe work or herd care.
    #[serde(default)]
    pub producer: Option<String>,
    /// The species cared for by a herding method.
    #[serde(default)]
    pub herding: Option<String>,
    /// Terrain on which this herding method may stand, in preference order.
    #[serde(default)]
    pub herding_terrain: Vec<String>,
    /// Fertility-equivalent land cells claimed by one herding level.
    #[serde(default)]
    pub herding_land_size: Option<u32>,
    /// Recipes this method can run, in tie-break order.
    #[serde(default)]
    pub recipes: Vec<Recipe>,
    /// Input-good quality for this method, in per-mille; omitted goods use 1000.
    #[serde(default)]
    pub input_quality_pm: BTreeMap<String, u64>,
    /// Extra annual gear per crew, in thousandths of a class unit.
    #[serde(default)]
    pub gear_annual_milli: BTreeMap<String, u64>,
    /// The method burns only fuel its building has to spare, and only while every owner's home has a month of heat (CK-809). No fuel
    /// is ordered or kept for it.
    #[serde(default)]
    pub fuel_after_homes: bool,
    /// Thousandths of a tool that one worker of the method wears out in a year of full work (CK-877). A method with none of it needs no iron
    /// and no worker's tools, and works at full speed without them.
    #[serde(default = "worker_tools_milli")]
    pub worker_tools_milli: u64,
    /// The class of goods that the method makes only for those who have ordered them (CK-877, [`crate::ToOrder`]). The game makes no new level
    /// of such a method by itself, and orders nothing for a year of its work.
    #[serde(default)]
    pub made_to_order: Option<String>,
    /// Container class units per nominal output unit, by output good.
    #[serde(default)]
    pub containers_per_output: BTreeMap<String, ProductionRatio>,
    /// Stable key.
    pub id: String,
    /// Capacity units consumed by one method level.
    pub size_units: u32,
    /// Maximum levels allowed by the resource this method consumes.
    pub resource: String,
    /// The good of its annual output that buildings dig by the day, only to order, with this method's figures (CK-680). The game makes
    /// no new level of such a method.
    #[serde(default)]
    pub dug_by_the_day: Option<String>,
    /// Terrain cells required for a forest or bog level.
    #[serde(default)]
    pub cells_per_level: Option<u32>,
    /// Annual output by good at suitability 1000.
    #[serde(default)]
    pub annual_output: BTreeMap<String, u64>,
    /// Per-good suitability category, normally terrain or sea.
    pub suitability: String,
    /// Output share in ‰ used to derive terrain land scores.
    #[serde(default)]
    pub score_share_pm: BTreeMap<String, u16>,
    /// The need the opening serves: `food` (the default), `fuel`, or `materials`. A level is
    /// placed on a method only for the need it serves.
    #[serde(default = "default_serves")]
    pub serves: String,
    /// Goods the method makes besides its annual output, a fixed amount a year per level on any ground and at any fertility (CK-495:
    /// the brushwood of land work). They are staffed, seasonal and carried like the annual output and are no part of what the land is
    /// scored on or of what the opening places a level for.
    #[serde(default)]
    pub byproducts: BTreeMap<String, u64>,
    /// Goods made of the weight of the grain this method harvests (CK-495: straw), from the exact yield of the same harvest.
    #[serde(default)]
    pub weight_byproducts: Vec<WeightByproduct>,
    /// In the rules for forecasts (`Rules::judging`) the method as it really is, where nothing else is left of it there (CK-877).
    #[serde(skip)]
    pub apart: Option<Box<Method>>,
}

/// A good made at a fixed ratio of the weight of the grain a method harvests, from the exact yield of the harvest before it is rounded
/// to whole units.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WeightByproduct {
    /// The good made.
    pub good: String,
    /// The goods of the method's annual output whose weight it is made of.
    pub from: Vec<String>,
    /// The weight made, in thousandths of the weight of grain.
    pub ratio_pm: u64,
}

impl Method {
    /// Whether the workers of the method wear out ordinary tools.
    pub(crate) fn has_worker_tools(&self) -> bool {
        self.worker_tools_milli > 0 && !self.jobs.is_empty()
    }
}

/// A tenth of a tool a year for each worker, where the data say nothing else.
pub(crate) const fn worker_tools_milli() -> u64 {
    100
}

/// The need a method serves when its data names none.
fn default_serves() -> String {
    FOOD_NEED.to_owned()
}

/// Per-good and per-class storage multipliers, in per-mille.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct SpoilageModifiers {
    /// Multiplier for goods not named directly or by class.
    pub default_pm: u16,
    /// Overrides keyed by good ID.
    pub goods: BTreeMap<String, u16>,
    /// Overrides keyed by good class.
    pub classes: BTreeMap<String, u16>,
}

impl Default for SpoilageModifiers {
    fn default() -> Self {
        Self {
            default_pm: 1_000,
            goods: BTreeMap::new(),
            classes: BTreeMap::new(),
        }
    }
}

/// Decision windows for production method switching.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LookCadence {
    /// Once in each calendar quarter.
    #[default]
    Quarterly,
    /// Once between November and January.
    Winter,
    /// No automatic method changes.
    None,
}

/// The places for workers, not managers, of a level of the first method.
#[cfg(any(test, feature = "test-fixtures"))]
#[must_use]
pub fn ordinary_places_per_level(definition: &BuildingType) -> u64 {
    definition.methods.first().map_or(0, |method| {
        method
            .jobs
            .iter()
            .filter(|job| !job.manager)
            .map(|job| u64::from(job.places))
            .sum()
    })
}

/// The good that living herds give under their yearly rates. It keeps out cold but gives no extra comfort.
pub const MANURE: &str = "manure";

/// Spread of each water method, or `None` for ordinary production.
#[must_use]
pub fn spread(method: &str) -> Option<u16> {
    match method {
        "sea_fishing" => Some(800),
        "river_fishing" => Some(400),
        "pond_fishing" => Some(200),
        "shore_gathering" => Some(300),
        "seabird_fowling" => Some(500),
        _ => None,
    }
}

/// Whether the levels of a method salt meat.
#[must_use]
pub fn salts(method: &Method) -> bool {
    method.id == "meat_salting"
}
