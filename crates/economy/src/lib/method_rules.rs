//! Method rules.

use super::{BTreeMap, BuildingType, Deserialize, FOOD_NEED, SexShares, default_activity};

use crate::household_rules::Good;
use crate::rules_data::{Rules, RulesIdentity};
use crate::spoilage;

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
    #[must_use]
    #[inline]
    pub fn has_worker_tools(&self) -> bool {
        self.worker_tools_milli > 0 && !self.jobs.is_empty()
    }
}

/// A tenth of a tool a year for each worker, where the data say nothing else.
#[inline]
#[must_use]
pub const fn worker_tools_milli() -> u64 {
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
#[inline]
pub fn salts(method: &Method) -> bool {
    method.id == "meat_salting"
}

/// A food that keeps fewer days than this is fresh.
pub const KEEPS_DAYS: u16 = 30;

/// Whether a recipe's main input from stock is fresh food and it makes food that is not. A by-product does not decide it.
pub fn is_keeping(rules: &Rules, recipe: &Recipe) -> bool {
    let makes_kept_food = recipe.outputs_milli.keys().any(|id| {
        let made = rules.goods.iter().find(|good| good.id == *id);
        made.is_some_and(|good| good.kcal > 0 && !is_fresh(good))
    });
    if !makes_kept_food {
        return false;
    }
    let mut members = rules
        .goods
        .iter()
        .filter(|good| match &recipe.input {
            RecipeInput::Good(id) => good.id == *id,
            RecipeInput::Class(id) => good.category_supplied(id, 1) > 0,
            _ => false,
        })
        .peekable();
    members.peek().is_some() && members.all(is_fresh)
}

/// Whether a recipe of this method turns fresh food into food that keeps.
#[must_use]
pub fn has_keeping(rules: &Rules, method: &Method) -> bool {
    method
        .recipes
        .iter()
        .any(|recipe| is_keeping(rules, recipe))
}

/// Food that keeps for fewer than thirty days.
#[must_use]
#[inline]
pub fn is_fresh(good: &Good) -> bool {
    good.kcal > 0
        && matches!(spoilage::keep_days(good.spoil_ppm), Some(Some(days)) if days < KEEPS_DAYS)
}

/// Whether an input of the method, by name or by class, can be this good.
#[must_use]
pub fn method_uses_input(method: &Method, good: &Good) -> bool {
    let uses = |input: &RecipeInput| match input {
        RecipeInput::Good(id) => id == &good.id,
        RecipeInput::Class(class) => good.category_supplied(class, 1) > 0,
        _ => false,
    };
    method.recipes.iter().any(|recipe| {
        uses(&recipe.input) || recipe.extra_inputs.iter().any(|input| uses(&input.input))
    }) || (method.has_worker_tools() && good.category_supplied("tools", 1) > 0)
        || (!method.containers_per_output.is_empty() && good.category_supplied("container", 1) > 0)
        || method
            .gear_annual_milli
            .keys()
            .any(|class| good.category_supplied(class, 1) > 0)
}

/// Whether `good` supplies anything of `class`.
#[must_use]
#[inline]
pub fn serves(rules: &Rules, good: u32, class: &str) -> bool {
    rules
        .goods
        .get(good as usize)
        .is_some_and(|good| good.category_supplied(class, 1) > 0)
}

/// The rules with their work to order set apart, or none where they have no such work or have set it apart already.
pub(crate) fn for_judging(rules: &Rules) -> Option<Box<Rules>> {
    let open = |method: &Method| !judged(method) && method.apart.is_none();
    let mut kinds = rules.buildings.iter();
    if !kinds.any(|kind| kind.methods.iter().any(open)) {
        return None;
    }
    let mut rules = rules.clone();
    let methods = rules
        .buildings
        .iter_mut()
        .flat_map(|kind| &mut kind.methods);
    for method in methods.filter(|method| open(method)) {
        *method = set_apart(method);
    }
    Some(Box::new(rules))
}

/// All that a forecast finds of a method that works to order. Each field is named, so that a new one has to be thought of here.
pub(crate) fn set_apart(method: &Method) -> Method {
    Method {
        id: method.id.clone(),
        size_units: method.size_units,
        resource: method.resource.clone(),
        suitability: method.suitability.clone(),
        serves: method.serves.clone(),
        made_to_order: method.made_to_order.clone(),
        apart: Some(Box::new(method.clone())),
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
        fuel_after_homes: false,
        worker_tools_milli: 0,
        containers_per_output: BTreeMap::new(),
        dug_by_the_day: None,
        cells_per_level: None,
        annual_output: BTreeMap::new(),
        score_share_pm: BTreeMap::new(),
        byproducts: BTreeMap::new(),
        weight_byproducts: Vec::new(),
    }
}

/// Whether a method is none that works to order. What does is never founded, given up, paused or ranked by a judgement (CK-877).
#[must_use]
#[inline]
pub fn judged(method: &Method) -> bool {
    method.made_to_order.is_none()
}

/// Checks a method that is worked to order. Each recipe makes one good of the class, and no other recipe of the building makes it to order.
///
/// # Errors
/// Says what is wrong.
pub(crate) fn check_method(
    rules: &Rules,
    building: &BuildingType,
    method: &Method,
) -> Result<(), String> {
    let Some(class) = &method.made_to_order else {
        return Ok(());
    };
    if method.recipes.is_empty() || method.fuel_after_homes {
        return Err("work to order needs recipes that do not wait for the homes' fuel".into());
    }
    let mut others = building.methods.iter().filter(|other| {
        other.id != method.id && other.made_to_order.as_ref().is_some_and(|it| it == class)
    });
    if others.next().is_some() {
        return Err(format!("a second method makes {class} to order"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for recipe in &method.recipes {
        if !matches!(recipe.input, RecipeInput::Good(_)) {
            return Err("work to order needs a good as its main input".into());
        }
        // A quern wears away as it grinds. Without this a mill would work with no stone in it.
        let wears = recipe.extra_inputs.iter().any(|item| {
            item.input == RecipeInput::Class("stone".into()) && item.quantity.numerator > 0
        });
        if class == "flour" && !wears {
            return Err("grinding has to wear stone".into());
        }
        if recipe.season.is_some() || !recipe.physical_byproducts.is_empty() {
            return Err("work to order has no season and no by-products by weight".into());
        }
        let mut ordered = 0;
        for id in recipe.outputs_milli.keys() {
            if good_of(rules, id)?.category_supplied(class, 1) > 0 {
                ordered += 1;
                if !seen.insert(id) {
                    return Err(format!("two recipes make {id} to order"));
                }
            }
        }
        if ordered != 1 {
            return Err(format!(
                "each recipe must make one good of the class {class}"
            ));
        }
    }
    Ok(())
}

/// Checks that the goods of each recipe of a method worked to order have together the weight and the food of its main input, so that nothing
/// is lost and nothing comes of nothing, and that each of them takes room in a store. This is a matter of the data, looked at once as they are
/// loaded.
///
/// # Errors
/// Says what does not add up.
pub(crate) fn check_amounts(rules: &Rules, method: &Method) -> Result<(), String> {
    for recipe in method
        .recipes
        .iter()
        .filter(|_| method.made_to_order.is_some())
    {
        let RecipeInput::Good(input) = &recipe.input else {
            return Err("work to order needs a good as its main input".into());
        };
        let input = good_of(rules, input)?;
        let mut weight = 0_u128;
        let mut food = [0_u128; 8];
        for (id, &milli) in &recipe.outputs_milli {
            let good = good_of(rules, id)?;
            if good.weight_g == 0 || good.volume_ml == 0 {
                return Err(format!(
                    "{id} is made to order and needs a weight and a volume"
                ));
            }
            weight += u128::from(milli) * u128::from(good.weight_g);
            for (sum, amount) in food.iter_mut().zip(nutrients(good)) {
                *sum += u128::from(milli) * amount;
            }
        }
        let units = u128::from(recipe.input_units) * 1000;
        let per = u128::from(recipe.input_denominator);
        if weight * per != units * u128::from(input.weight_g) {
            return Err("the goods made to order must weigh what their main input weighs".into());
        }
        let mut food = food.iter().zip(nutrients(input));
        if food.any(|(made, held)| made * per != units * held) {
            return Err("the goods made to order must hold the food of their main input".into());
        }
    }
    Ok(())
}

/// A good of the rules that are being checked. They have no index yet, because a reader may still change them.
pub(crate) fn good_of<'a>(rules: &'a Rules, id: &str) -> Result<&'a Good, String> {
    let good = rules.goods.iter().find(|good| good.id == id);
    good.ok_or_else(|| format!("unknown good {id}"))
}

pub(crate) fn nutrients(good: &Good) -> [u128; 8] {
    [
        good.kcal.into(),
        good.protein_g.into(),
        good.vitamin_a_ug.into(),
        good.vitamin_c_mg.into(),
        good.vitamin_d_ug.into(),
        good.iron_mg.into(),
        good.iodine_ug.into(),
        good.calcium_mg.into(),
    ]
}

pub(crate) fn judging_rules<'a>(identity: &'a RulesIdentity, rules: &'a Rules) -> &'a Rules {
    let judging = (identity.0.judging).get_or_init(|| for_judging(rules));
    judging.as_deref().unwrap_or(rules)
}

/// The rules for everything that forecasts or judges (CK-877). No forecast knows yet who will order what. So a method that works to
/// order is an empty room there: it keeps its number, its id and its size, and nobody works in it, nothing goes in and nothing comes
/// out. Whoever moves people, pays them, buys or works does it by the real rules, and so does a look that tries a move on a copy of
/// the place.
///
/// They are made once, and like the other derived tables they rest on rules that do not change any more.
#[must_use]
pub fn judging(rules: &Rules) -> &Rules {
    judging_rules(&rules.supply_rules_identity, rules)
}

/// The name of the season in which a method makes a good: that of its resource, or of all grain for a kind of grain, else that of the good.
#[must_use]
pub fn production_season<'a>(method: &Method, good: &'a str) -> &'a str {
    match method.resource.as_str() {
        "clay" => "clay",
        "fieldstone" => "stone",
        "quality_stone" => "quarry_stone",
        "limestone" => "limestone",
        "iron_ore" => "bog_ore",
        _ if ["oats", "barley", "peas_beans"].contains(&good) => "grain",
        _ => good,
    }
}
