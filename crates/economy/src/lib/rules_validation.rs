//! Rules validation.

use super::{
    BTreeMap, BuildingCost, BuildingForm, BuildingType, DataError, EventRules, FOOD_NEED,
    FUEL_NEED, Genetics, Good, LifeCycle, Path, Peoples, Personality, RecipeInput, Rules, events,
    fs, good_categories, land_claims, lifecycle, load_demographic_rules, load_travel, missing_data,
    spoilage, status, unique_ids,
};

impl Rules {
    /// Look up one authored construction cost without inventing missing data.
    ///
    /// # Errors
    /// Returns a named error if the building/form row is absent or has no work.
    pub fn building_cost(
        &self,
        kind: &str,
        form: BuildingForm,
    ) -> Result<&BuildingCost, DataError> {
        let entry = format!("building_costs.{kind}.{}", form.key());
        let cost = self
            .building_costs
            .get(kind)
            .and_then(|forms| forms.get(form.key()))
            .ok_or_else(|| missing_data(entry.clone(), "construction cost is missing"))?;
        if cost.work_days == 0 {
            return Err(missing_data(entry, "construction work must be positive"));
        }
        Ok(cost)
    }

    /// Cheapest single good able to meet the whole need; ties follow goods order.
    /// Missing prices exclude a good; missing stock is zero when stock is supplied.
    #[must_use]
    pub fn choose_category<'a>(
        &'a self,
        category: &str,
        amount: u64,
        prices: &BTreeMap<String, u64>,
        stock: Option<&BTreeMap<String, u64>>,
    ) -> Option<(&'a Good, u128)> {
        self.goods
            .iter()
            .filter_map(|good| {
                let units = good.units_for_category(category, amount)?;
                let price = *prices.get(&good.id)?;
                if stock.is_some_and(|stock| u128::from(*stock.get(&good.id).unwrap_or(&0)) < units)
                {
                    return None;
                }
                let low =
                    |value: u128| u64::try_from(value & u128::from(u64::MAX)).unwrap_or_default();
                let low_product = u128::from(low(units)) * u128::from(price);
                let high_product = (units >> 64) * u128::from(price) + (low_product >> 64);
                Some((good, units, (high_product, low(low_product))))
            })
            .min_by_key(|(_, _, worth)| *worth)
            .map(|(good, units, _)| (good, units))
    }

    /// Parse and validate a strict TOML economy rules file.
    ///
    /// # Errors
    /// Returns a source-qualified error for unreadable, malformed or invalid data.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, DataError> {
        let path = path.as_ref();
        let file = path.display().to_string();
        let text = fs::read_to_string(path).map_err(|error| DataError {
            file: file.clone(),
            entry: "<file>".to_owned(),
            problem: error.to_string(),
        })?;
        let mut rules: Self = toml::from_str(&text).map_err(|error| DataError {
            file: file.clone(),
            entry: "<document>".to_owned(),
            problem: error.message().to_owned(),
        })?;
        load_demographic_rules(&mut rules, path)?;
        rules.peoples = Peoples::load(&path.with_file_name("peoples.toml"))?;
        for religion in &rules.religions {
            if rules.peoples.liturgical_language(religion).is_none() {
                return Err(DataError {
                    file: path.with_file_name("peoples.toml").display().to_string(),
                    entry: format!("religions.{religion}"),
                    problem: "missing religion".to_owned(),
                });
            }
        }
        for vehicle in &rules.vehicles {
            if let Some(culture) = vehicle
                .cultures
                .iter()
                .find(|culture| rules.peoples.culture(culture).is_none())
            {
                return Err(DataError {
                    file: file.clone(),
                    entry: format!("vehicles.{}.cultures", vehicle.id),
                    problem: format!("unknown culture `{culture}`"),
                });
            }
        }
        rules.genetics = Genetics::load(&path.with_file_name("genetics"), &rules.peoples)?;
        let cultures: Vec<&str> = rules
            .peoples
            .cultures
            .iter()
            .map(|c| c.id.as_str())
            .collect();
        rules.personality = Personality::load(&path.with_file_name("personality.toml"), &cultures)?;
        let pop_types: Vec<&str> = rules.pop_types.iter().map(|p| p.id.as_str()).collect();
        rules.events = EventRules::load(
            &path.with_file_name("events"),
            &events::Registry {
                peoples: &rules.peoples,
                genetics: &rules.genetics,
                pop_types: &pop_types,
            },
        )?;
        rules.lifecycle = LifeCycle::load(
            &path.with_file_name("lifecycle"),
            &lifecycle::Registry {
                events: &rules.events,
                genetics: &rules.genetics,
                peoples: &rules.peoples,
                pop_types: &pop_types,
                religions: &rules.religions,
            },
        )?;
        (rules.tide, rules.crossings) = load_travel(path)?;
        if rules.status_profile.is_empty() {
            return Err(DataError {
                file: file.clone(),
                entry: "status_profile".into(),
                problem: "no culture has a status profile".into(),
            });
        }
        rules.validate(&file)?;
        for building in &rules.buildings {
            for method in &building.methods {
                crate::method_rules::check_amounts(&rules, method).map_err(|problem| {
                    DataError {
                        file: file.clone(),
                        entry: format!("buildings.{}.methods.{}.recipes", building.id, method.id),
                        problem,
                    }
                })?;
            }
        }
        rules.dug_goods = crate::digging::dug_goods(&rules, &file)?;
        Ok(rules)
    }

    /// A good that two recipe inputs of a building can take, both of them of classes with the `alternatives` mark (CK-802).
    ///
    /// A building's order of a good is one row, and each input's split would leave the other's part of it to the other.
    fn good_of_two_marked_inputs(&self, building: &BuildingType) -> Option<&str> {
        let classes: Vec<&str> = building
            .methods
            .iter()
            .flat_map(|method| &method.recipes)
            .flat_map(|recipe| {
                std::iter::once(&recipe.input)
                    .chain(recipe.extra_inputs.iter().map(|extra| &extra.input))
            })
            .filter_map(|input| match input {
                RecipeInput::Class(id) => Some(id.as_str()),
                _ => None,
            })
            .filter(|id| {
                self.goods_class
                    .get(*id)
                    .is_some_and(|rule| rule.alternatives)
            })
            .collect();
        let shared = |good: &&Good| {
            let takes = |class: &&&str| good.category_supplied(class, 1) > 0;
            classes.iter().filter(takes).count() > 1
        };
        self.goods.iter().find(shared).map(|good| good.id.as_str())
    }

    /// Validate uniqueness, ranges, references, curves and normalized profiles.
    ///
    /// # Errors
    /// Returns the first source-qualified validation error, in authoring order.
    #[expect(
        clippy::too_many_lines,
        reason = "Validation order is intentional: authors get the first invalid entry in file order."
    )]
    pub fn validate(&self, file: &str) -> Result<(), DataError> {
        let refuse = |entry: String, problem: String| DataError {
            file: file.to_owned(),
            entry,
            problem,
        };
        if let Some(ground) = self.outside_ground.empty_entry() {
            return Err(refuse(
                format!("outside_ground.{ground}"),
                "limit and half must be positive".into(),
            ));
        }
        for (class, values) in &self.building_class_values {
            for (good, &value) in values {
                if class.is_empty() || value == 0 || !self.goods.iter().any(|item| item.id == *good)
                {
                    return Err(refuse(
                        format!("building_class_values.{class}.{good}"),
                        "building class override needs a known good and positive supply".into(),
                    ));
                }
            }
        }
        for (class, rule) in &self.goods_class {
            if !self
                .goods
                .iter()
                .any(|good| good.category_supplied(class, 1) > 0)
            {
                return Err(refuse(
                    format!("goods_class.{class}"),
                    "no good supplies the class".into(),
                ));
            }
            // Recipes that share a method's work are planned together, and their orders are not split.
            let shared = self
                .buildings
                .iter()
                .flat_map(|building| &building.methods)
                .filter(|method| method.recipes.len() > 1)
                .flat_map(|method| &method.recipes)
                .any(|recipe| {
                    std::iter::once(&recipe.input)
                        .chain(recipe.extra_inputs.iter().map(|extra| &extra.input))
                        .any(|input| matches!(input, RecipeInput::Class(id) if id == class))
                });
            if rule.alternatives && shared {
                return Err(refuse(
                    format!("goods_class.{class}.alternatives"),
                    "a method that works with the class must have one recipe".into(),
                ));
            }
        }
        for building in &self.buildings {
            if let Some(good) = self.good_of_two_marked_inputs(building) {
                return Err(refuse(
                    format!("buildings.{}", building.id),
                    format!("two inputs of classes marked `alternatives` can both take `{good}`"),
                ));
            }
        }
        let building_classes = [
            "wood",
            "stone",
            "timber",
            "straw",
            "clay",
            "cut_stone",
            "lime",
            "tools",
        ];
        for good in &self.goods {
            let classes = building_classes
                .iter()
                .filter(|class| {
                    good.tags.iter().any(|tag| tag == **class)
                        || self
                            .building_class_values
                            .get(**class)
                            .is_some_and(|values| values.contains_key(&good.id))
                })
                .copied()
                .collect::<Vec<_>>();
            if classes.len() > 1 {
                return Err(refuse(
                    format!("goods.{}", good.id),
                    format!("building classes overlap: {}", classes.join(", ")),
                ));
            }
        }
        for (key, profile) in &self.status_profile {
            if !self.peoples.supercultures.contains(key)
                && !self.peoples.subgroups.contains(key)
                && self.peoples.culture(key).is_none()
            {
                return Err(refuse(
                    format!("status_profile.{key}"),
                    "unknown culture or group".into(),
                ));
            }
            profile
                .validate(key)
                .map_err(|problem| refuse(format!("status_profile.{key}"), problem))?;
            for kind in profile.full.keys() {
                if !self.pop_types.iter().any(|item| item.id == *kind) {
                    return Err(refuse(
                        format!("status_profile.{key}.{kind}"),
                        "unknown pop type".into(),
                    ));
                }
            }
        }
        for (section, table) in [
            ("status_wanted", &self.status_wanted),
            ("security_wanted", &self.security_wanted),
            ("security_retinue", &self.security_retinue),
        ] {
            for (key, levels) in table {
                if !self.peoples.supercultures.contains(key)
                    && !self.peoples.subgroups.contains(key)
                    && self.peoples.culture(key).is_none()
                {
                    return Err(refuse(
                        format!("{section}.{key}"),
                        "unknown culture or group".into(),
                    ));
                }
                for (kind, &level) in levels {
                    if !(0..=1000).contains(&level)
                        || !self.pop_types.iter().any(|item| item.id == *kind)
                    {
                        return Err(refuse(
                            format!("{section}.{key}.{kind}"),
                            "unknown pop type or value above 1000".into(),
                        ));
                    }
                }
            }
        }
        if !self.status_profile.is_empty() {
            for culture in &self.peoples.cultures {
                let Some((profile, _)) = status::resolve(
                    &self.status_profile,
                    &self.status_wanted,
                    &culture.superculture,
                    &culture.subgroup,
                    &culture.id,
                    "noble",
                ) else {
                    return Err(refuse(
                        format!("status_profile.{}", culture.id),
                        "no inherited profile".into(),
                    ));
                };
                profile
                    .validate_full(&culture.id)
                    .map_err(|problem| refuse(format!("status_profile.{}", culture.id), problem))?;
            }
        }
        if !self.goods.iter().any(|good| good.kcal > 0) {
            return Err(refuse(
                "goods.food_reference".into(),
                "at least one kcal-positive good is required for the month food reference".into(),
            ));
        }
        unique_ids(
            file,
            "contract_kinds",
            self.contract_kinds.iter().map(|kind| kind.id.as_str()),
        )?;
        let mut limit_groups = BTreeMap::new();
        for kind in &self.contract_kinds {
            if let Some((field, problem)) = kind.invalid() {
                return Err(refuse(
                    format!("contract_kinds.{}.{}", kind.id, field),
                    problem.to_owned(),
                ));
            }
            for limit in kind.new_limits.values() {
                let definition = (limit.count, limit.window);
                if let Some(previous) = limit_groups.insert(limit.group.as_str(), definition)
                    && previous != definition
                {
                    return Err(refuse(
                        format!("contract_kinds.{}.new_limits", kind.id),
                        format!(
                            "limit group {} has inconsistent count or window",
                            limit.group
                        ),
                    ));
                }
            }
        }
        if !self.goods.iter().any(|good| good.kcal > 0) {
            return Err(refuse(
                "goods".to_owned(),
                "at least one food must carry kcal".to_owned(),
            ));
        }
        for name in [
            "births_food",
            "births_crowding",
            "births_satisfaction",
            "births_literacy",
        ] {
            if !self.curves.contains_key(name) {
                return Err(refuse(
                    format!("curves.{name}"),
                    "birth modifier curve is missing".to_owned(),
                ));
            }
        }
        if self.curves.contains_key("intake_food_days") {
            return Err(refuse(
                "curves.intake_food_days".into(),
                "removed food-day curve".into(),
            ));
        }
        for name in ["deaths_hunger", "deaths_comfort", "deaths_crowding"] {
            if self.curves.contains_key(name) {
                return Err(refuse(
                    format!("curves.{name}"),
                    "removed population demographic curve".to_owned(),
                ));
            }
        }
        if !self.birth_rules.valid() {
            return Err(refuse(
                "birth_rules".to_owned(),
                "invalid delivery or partner rules".to_owned(),
            ));
        }
        if !self.steady_deaths.valid() {
            return Err(refuse(
                "steady_deaths".to_owned(),
                "invalid steady death rates".to_owned(),
            ));
        }
        if !self.food_energy.valid() {
            return Err(refuse(
                "food_energy".to_owned(),
                "invalid food energy coefficients".to_owned(),
            ));
        }
        if !self.body.valid() {
            return Err(refuse(
                "body".to_owned(),
                "invalid body coefficients".to_owned(),
            ));
        }
        if !self.weight.valid() {
            return Err(refuse(
                "weight".to_owned(),
                "invalid nutrition or starvation rules".to_owned(),
            ));
        }
        if !self.cold.valid() {
            return Err(refuse(
                "cold".to_owned(),
                "invalid cold exposure curve".to_owned(),
            ));
        }
        if self.digging_limit_pm > 1000 {
            return Err(refuse(
                "digging_limit_pm".to_owned(),
                "must be at most 1000".to_owned(),
            ));
        }
        if self.method_switch_margin_pm > 1000 {
            return Err(refuse(
                "method_switch_margin_pm".to_owned(),
                "must be at most 1000".to_owned(),
            ));
        }
        if self.herd_start_share[0] == 0
            || self.herd_start_share[1] == 0
            || self.herd_start_share[0] > self.herd_start_share[1]
        {
            return Err(refuse(
                "herd_start_share".to_owned(),
                "invalid share".to_owned(),
            ));
        }
        if self.herd_standard_pm == 0 || self.herd_standard_pm > 1000 {
            return Err(refuse(
                "herd_standard_pm".to_owned(),
                "must be from 1 to 1000".to_owned(),
            ));
        }
        if self.grazing_pm.len() != 12 || self.grazing_pm.iter().any(|share| *share > 1000) {
            return Err(refuse(
                "grazing_pm".to_owned(),
                "must be twelve shares from 0 to 1000".to_owned(),
            ));
        }
        let opening = &self.herd_opening;
        for (entry, bad) in [
            ("keep_pm", opening.keep_pm > 1000),
            (
                "court_chances",
                opening.court_chances.iter().any(|v| *v > 1000),
            ),
            (
                "court_thresholds",
                opening.court_thresholds[0] == 0
                    || opening.court_thresholds[0] >= opening.court_thresholds[1],
            ),
            ("grazing_divisor", opening.grazing_divisor <= 0),
            (
                "spread",
                opening.spread[0] == 0
                    || opening.spread[0] > opening.spread[1]
                    || opening.spread[1] == u64::MAX,
            ),
            ("demesne_rank_pm", opening.demesne_rank_pm == 0),
            ("floor_per_level", opening.floor_per_level == 0),
        ] {
            if bad {
                return Err(refuse(
                    format!("herd_opening.{entry}"),
                    "invalid value".to_owned(),
                ));
            }
        }
        unique_ids(
            file,
            "goods",
            self.goods.iter().map(|item| item.id.as_str()),
        )?;
        good_categories::validate(
            &self.categories,
            self.goods
                .iter()
                .map(|good| (good.id.clone(), good.category.clone())),
        )
        .map_err(|problem| refuse("categories".to_owned(), problem))?;
        let parameters = &self.goods_foundation;
        if parameters.floor_pm == 0
            || parameters.floor_pm > 1000
            || parameters.ceiling_pm < 1000
            || parameters.trial_pm > 1000
            || parameters.drift_pm > 1000
            || parameters.expiry_days == 0
        {
            return Err(refuse(
                "goods_foundation".to_owned(),
                "invalid factor, trial, drift or expiry bounds".to_owned(),
            ));
        }
        for (culture, defaults) in &self.culture_goods {
            if !self.peoples.supercultures.contains(culture)
                && self.peoples.culture(culture).is_none()
            {
                return Err(refuse(
                    format!("culture_goods.{culture}"),
                    "unknown culture or superculture".to_owned(),
                ));
            }
            for good in defaults
                .known
                .iter()
                .chain(defaults.factor.keys())
                .chain(defaults.arrival.keys())
            {
                if !self.goods.iter().any(|item| &item.id == good) {
                    return Err(refuse(
                        format!("culture_goods.{culture}.{good}"),
                        "unknown good".to_owned(),
                    ));
                }
            }
            // An arrival year (CK-463) dates a good the level knows at the start, and is a whole year above 0.
            let parent = self
                .peoples
                .culture(culture)
                .and_then(|item| self.culture_goods.get(&item.superculture));
            for (good, year) in &defaults.arrival {
                if *year == 0 {
                    return Err(refuse(
                        format!("culture_goods.{culture}.arrival.{good}"),
                        "arrival year must be a whole number above 0".to_owned(),
                    ));
                }
                if !defaults.known.contains(good)
                    && !parent.is_some_and(|parent| parent.known.contains(good))
                {
                    return Err(refuse(
                        format!("culture_goods.{culture}.arrival.{good}"),
                        "arrival year is given for a good the culture does not know at the start"
                            .to_owned(),
                    ));
                }
            }
            for (good, factor) in &defaults.factor {
                if !(parameters.floor_pm..=parameters.ceiling_pm).contains(factor) {
                    return Err(refuse(
                        format!("culture_goods.{culture}.factor.{good}"),
                        "factor is outside the configured bounds".to_owned(),
                    ));
                }
            }
        }
        for good in &self.goods {
            if good.spoil_ppm > 1_000_000 {
                return Err(refuse(
                    format!("goods.{}.spoil_ppm", good.id),
                    "must be at most 1000000".to_owned(),
                ));
            }
            if good
                .stack_spoil_ppm
                .is_some_and(|rate| rate > 1_000_000 || rate < good.spoil_ppm)
            {
                return Err(refuse(
                    format!("goods.{}.stack_spoil_ppm", good.id),
                    "must be at least spoil_ppm and at most 1000000".to_owned(),
                ));
            }
            if good.learn_pm == 0 {
                return Err(refuse(
                    format!("goods.{}.learn_pm", good.id),
                    "must be positive".to_owned(),
                ));
            }
            let entry = format!("goods.{}.tags", good.id);
            if good.tags.iter().any(|tag| tag == "clothing") != (good.clothing_person_days > 0) {
                return Err(refuse(
                    format!("goods.{}.clothing_person_days", good.id),
                    "must be positive exactly for clothing goods".to_owned(),
                ));
            }
            let mut found = std::collections::BTreeSet::new();
            for tag in &good.tags {
                let bytes = tag.as_bytes();
                let valid_key = bytes.first().is_some_and(u8::is_ascii_lowercase)
                    && bytes[1..].iter().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_'
                    });
                if !valid_key || bytes.len() > 24 {
                    return Err(refuse(
                        entry,
                        format!("tag \"{tag}\" is not a lower-case key of at most 24 characters"),
                    ));
                }
                if !found.insert(tag) {
                    return Err(refuse(entry, format!("tag \"{tag}\" is listed twice")));
                }
            }
        }
        for good in &self.goods {
            // A supply of nothing is authored as such (CK-495: brushwood is of the raw-wood class and supplies none of the `wood`
            // category a vehicle's inputs read).
            for category in good.supplies.keys() {
                let entry = format!("goods.{}.supplies.{category}", good.id);
                if !good.tags.contains(category) {
                    return Err(refuse(
                        entry,
                        "category is not among the good's tags".to_owned(),
                    ));
                }
            }
        }
        unique_ids(
            file,
            "pop_types",
            self.pop_types.iter().map(|item| item.id.as_str()),
        )?;
        unique_ids(
            file,
            "buildings",
            self.buildings.iter().map(|item| item.id.as_str()),
        )?;
        unique_ids(file, "religions", self.religions.iter().map(String::as_str))?;
        unique_ids(
            file,
            "terrain_order",
            self.terrain_order.iter().map(String::as_str),
        )?;
        unique_ids(
            file,
            "housing_classes",
            self.housing_classes.iter().map(String::as_str),
        )?;
        if self.housing_classes.is_empty() {
            return Err(refuse(
                "housing_classes".to_owned(),
                "at least one class is required".to_owned(),
            ));
        }
        for building in &self.buildings {
            if building.recruit_range_m.is_none() {
                return Err(refuse(
                    format!("buildings.{}.recruit_range_m", building.id),
                    "entry is missing".to_owned(),
                ));
            }
            let (table, key) = if building.methods.is_empty() {
                (&self.housing_per_level, "housing_per_level")
            } else {
                (&self.housing_milli_per_unit, "housing_milli_per_unit")
            };
            let Some(capacity) = table.get(&building.id) else {
                return Err(refuse(
                    format!("{key}.{}", building.id),
                    "entry is missing".to_owned(),
                ));
            };
            if *capacity == 0
                && !matches!(
                    building.id.as_str(),
                    "wright"
                        | "masons_yard"
                        | "lime_kiln"
                        | "charcoal_pile"
                        | "bloomery"
                        | "smithy"
                        | "lumber_camp"
                        | "barn"
                        | "granary"
                )
            {
                return Err(refuse(
                    format!("{key}.{}", building.id),
                    "must be positive".to_owned(),
                ));
            }
            let Some(class) = self.housing_class.get(&building.id) else {
                return Err(refuse(
                    format!("housing_class.{}", building.id),
                    "entry is missing".to_owned(),
                ));
            };
            if !self.housing_classes.contains(class) {
                return Err(refuse(
                    format!("housing_class.{}", building.id),
                    "class is absent from housing_classes".to_owned(),
                ));
            }
        }
        for building in self
            .housing_per_level
            .keys()
            .chain(self.housing_milli_per_unit.keys())
            .chain(self.housing_class.keys())
        {
            if !self.buildings.iter().any(|item| item.id == *building) {
                return Err(refuse(
                    format!("housing_per_level.{building}"),
                    "unknown building".to_owned(),
                ));
            }
        }
        for terrain in &self.terrain_order {
            let Some(value) = self.shelter_pm.get(terrain) else {
                return Err(refuse(
                    format!("shelter_pm.{terrain}"),
                    "entry is missing".to_owned(),
                ));
            };
            if *value > 1000 {
                return Err(refuse(
                    format!("shelter_pm.{terrain}"),
                    "must be at most 1000".to_owned(),
                ));
            }
        }
        for terrain in self.shelter_pm.keys() {
            if !self.terrain_order.contains(terrain) {
                return Err(refuse(
                    format!("shelter_pm.{terrain}"),
                    "terrain is absent from terrain_order".to_owned(),
                ));
            }
        }
        for (name, value) in [
            ("food_near_pm", self.food_near_pm),
            ("comfort_near_pm", self.comfort_near_pm),
            ("fuel_near_pm", self.fuel_near_pm),
            ("clothing_near_pm", self.clothing_near_pm),
            ("comfort_heat_pm", self.comfort_heat_pm),
        ] {
            if value > 1000 {
                return Err(refuse(name.to_owned(), "must be at most 1000".to_owned()));
            }
        }
        if self.opening_food_before_clothing_pm < 1000 {
            return Err(refuse(
                "opening_food_before_clothing_pm".to_owned(),
                "must be at least 1000".to_owned(),
            ));
        }
        for kind in &self.pop_types {
            match kind.opening_credit_pm {
                Some([low, high]) if low <= high && high <= 1000 => {}
                _ => {
                    return Err(refuse(
                        format!("pop_types.{}.opening_credit_pm", kind.id),
                        "a range within 0..=1000 is required".to_owned(),
                    ));
                }
            }
            if kind.fuel_comfort_niceties_pm > 1000 {
                return Err(refuse(
                    format!("pop_types.{}.fuel_comfort_niceties_pm", kind.id),
                    "must be at most 1000".to_owned(),
                ));
            }
        }
        if self.hire_pm > 1000 {
            return Err(refuse(
                "hire_pm".to_owned(),
                "must be at most 1000".to_owned(),
            ));
        }
        if self.leave_pm > 1000 {
            return Err(refuse(
                "leave_pm".to_owned(),
                "must be at most 1000".to_owned(),
            ));
        }
        if self.buildable_base_m2 == 0 {
            return Err(refuse(
                "buildable_base_m2".to_owned(),
                "must be positive".to_owned(),
            ));
        }
        if self.starting_development_pm == 0 {
            return Err(refuse(
                "starting_development_pm".to_owned(),
                "must be positive".to_owned(),
            ));
        }
        if self.fertility_reference_pm == 0 {
            return Err(refuse(
                "fertility_reference_pm".to_owned(),
                "must be positive".to_owned(),
            ));
        }
        for building in &self.buildings {
            let (table, key) = if building.methods.is_empty() {
                (&self.footprint_m2, "footprint_m2")
            } else {
                (&self.footprint_m2_per_unit, "footprint_m2_per_unit")
            };
            let Some(value) = table.get(&building.id) else {
                return Err(refuse(
                    format!("{key}.{}", building.id),
                    "entry is missing".to_owned(),
                ));
            };
            // A lumber camp has no footprint beyond its land claim (CK-498).
            if *value < 0 || (*value == 0 && building.id != "lumber_camp") {
                return Err(refuse(
                    format!("{key}.{}", building.id),
                    "must be positive".to_owned(),
                ));
            }
        }
        for building in self
            .footprint_m2
            .keys()
            .chain(self.footprint_m2_per_unit.keys())
        {
            if !self.buildings.iter().any(|item| item.id == *building) {
                return Err(refuse(
                    format!("footprint_m2.{building}"),
                    "unknown building".to_owned(),
                ));
            }
        }
        for terrain in &self.terrain_order {
            if !self.buildable_per_cell_m2.contains_key(terrain) {
                return Err(refuse(
                    format!("buildable_per_cell_m2.{terrain}"),
                    "entry is missing".to_owned(),
                ));
            }
        }
        for terrain in self.buildable_per_cell_m2.keys() {
            if !self.terrain_order.contains(terrain) {
                return Err(refuse(
                    format!("buildable_per_cell_m2.{terrain}"),
                    "terrain is absent from terrain_order".to_owned(),
                ));
            }
        }
        if self.price_k_pm > 10_000 {
            return Err(refuse(
                "price_k_pm".to_owned(),
                "must be at most 10000".to_owned(),
            ));
        }
        if self.swap_loss_limit_pm > 1000 {
            return Err(refuse(
                "swap_loss_limit_pm".to_owned(),
                "must be at most 1000".to_owned(),
            ));
        }
        let goods: std::collections::BTreeSet<_> =
            self.goods.iter().map(|good| good.id.as_str()).collect();
        for (index, good) in self.goods.iter().enumerate() {
            if good.kcal > 0 && good.necessities_centi != 0 {
                return Err(refuse(
                    format!("goods[{index}].necessities_centi"),
                    "food necessities are calculated from realised kcal".into(),
                ));
            }
            if good.id.is_empty()
                || good.unit.is_empty()
                || good.base_price == 0
                || good.base_price > 1_000_000
            {
                return Err(refuse(
                    format!("goods[{index}]"),
                    "id and unit must be non-empty; base_price must be 1..=1000000".to_owned(),
                ));
            }
            if good.pop_limit_milli > 1_000_000_000 {
                return Err(refuse(
                    format!("goods[{index}].pop_limit_milli"),
                    "must be at most 1000000000".to_owned(),
                ));
            }
        }
        for (index, pop) in self.pop_types.iter().enumerate() {
            if pop.id.is_empty() || pop.dependent_pm > 1000 {
                return Err(refuse(
                    format!("pop_types[{index}]"),
                    "invalid id or dependent share".to_owned(),
                ));
            }
            if pop.security_retinue_pm > 1000 {
                return Err(refuse(
                    format!("pop_types[{}].security_retinue_pm", pop.id),
                    "must be at most 1000".to_owned(),
                ));
            }
            for (field, value) in [
                ("births_pm_year", pop.births_pm_year),
                ("worker_deaths_pm_year", pop.worker_deaths_pm_year),
                ("dependent_deaths_pm_year", pop.dependent_deaths_pm_year),
                ("necessities_expectation_pm", pop.necessities_expectation_pm),
                ("niceties_expectation_pm", pop.niceties_expectation_pm),
                ("luxuries_expectation_pm", pop.luxuries_expectation_pm),
            ] {
                if value > 10_000 {
                    return Err(refuse(
                        format!("pop_types[{}].{field}", pop.id),
                        "must be at most 10000".to_owned(),
                    ));
                }
            }
        }
        for (kind, needs) in &self.starting_needs_pm {
            if !self.pop_types.iter().any(|pop| pop.id == *kind) {
                return Err(refuse(
                    format!("starting_needs_pm.{kind}"),
                    "unknown population type".to_owned(),
                ));
            }
            if needs.iter().any(|value| *value > 1000) {
                return Err(refuse(
                    format!("starting_needs_pm.{kind}"),
                    "each starting tier must be in 0..=1000‰".to_owned(),
                ));
            }
        }
        for pop in &self.pop_types {
            if !self.starting_needs_pm.contains_key(&pop.id) {
                return Err(refuse(
                    format!("starting_needs_pm.{}", pop.id),
                    "starting needs are missing for this population type".to_owned(),
                ));
            }
        }
        for species in self
            .peoples
            .milked_species
            .values()
            .chain(self.peoples.eaten_species.values())
            .flatten()
            .chain(self.peoples.cultures.iter().flat_map(|culture| {
                culture
                    .milked_species
                    .iter()
                    .chain(culture.eaten_species.iter())
                    .flatten()
            }))
        {
            if !self.herd_species.iter().any(|herd| herd.animal == *species) {
                return Err(refuse(
                    "peoples.milked_species".into(),
                    format!("unknown species {species}"),
                ));
            }
        }
        for kind in &self.contract_kinds {
            if let Some(species) = &kind.fief_species
                && (!self
                    .herd_species
                    .iter()
                    .any(|entry| entry.animal == *species)
                    || !self.goods.iter().any(|good| good.id == *species))
            {
                return Err(refuse(
                    format!("contract_kinds.{}.fief_species", kind.id),
                    format!("unknown fief species `{species}`"),
                ));
            }
            for entry in &kind.render_shares {
                if !self.goods.iter().any(|good| good.id == entry.good) {
                    return Err(refuse(
                        format!("contract_kinds.{}.render_shares", kind.id),
                        format!("unknown render good `{}`", entry.good),
                    ));
                }
            }
            if let Some(filter) = &kind.culture
                && !self.peoples.cultures.is_empty()
                && !self
                    .peoples
                    .cultures
                    .iter()
                    .any(|c| c.id == *filter || c.subgroup == *filter || c.superculture == *filter)
            {
                return Err(refuse(
                    format!("contract_kinds.{}.culture", kind.id),
                    format!("unknown contract culture `{filter}`"),
                ));
            }
        }
        for (index, building) in self.buildings.iter().enumerate() {
            spoilage::validate_modifiers(&building.spoil_pm, &self.goods).map_err(|problem| {
                refuse(format!("buildings.{}.spoil_pm", building.id), problem)
            })?;
            let storage_building = matches!(building.id.as_str(), "barn" | "granary");
            if building.id.is_empty()
                || building.penalty_pm > 1000
                || building.labour_share_pm >= 500
                || (building.methods.is_empty() && building.id != "storehouse" && !storage_building)
                || (storage_building
                    && (building.build_methods.is_empty() || !building.methods.is_empty()))
            {
                return Err(refuse(
                    format!("buildings[{index}]"),
                    "id and production methods are required (except for storehouses)".to_owned(),
                ));
            }
            unique_ids(
                file,
                &format!("buildings[{}].methods", building.id),
                building.methods.iter().map(|item| item.id.as_str()),
            )?;
            unique_ids(
                file,
                &format!("buildings[{}].build_methods", building.id),
                building.build_methods.iter().map(|item| item.id.as_str()),
            )?;
            if building
                .build_methods
                .iter()
                .any(|method| method.id.is_empty() || method.name.is_empty())
            {
                return Err(refuse(
                    format!("buildings[{index}].build_methods"),
                    "build methods need an id and name".to_owned(),
                ));
            }
            for job in building
                .jobs
                .iter()
                .chain(building.methods.iter().flat_map(|method| &method.jobs))
            {
                if job.id.is_empty()
                    || job.places == 0
                    || job.activity < 1
                    || job.wage_weight_pm == 0
                    || job
                        .sex_max
                        .as_ref()
                        .is_some_and(|s| s.women > 1000 || s.men > 1000)
                    || job
                        .sex_target
                        .as_ref()
                        .is_some_and(|s| u32::from(s.women) + u32::from(s.men) != 1000)
                    || (job.pop_types.is_empty()
                        && building.id != "storehouse"
                        && !storage_building)
                    || job
                        .pop_types
                        .iter()
                        .any(|kind| !self.pop_types.iter().any(|pop| pop.id == *kind))
                    || job
                        .pop_types
                        .iter()
                        .enumerate()
                        .any(|(at, kind)| job.pop_types[..at].contains(kind))
                {
                    return Err(refuse(
                        format!("buildings[{index}].jobs.{}", job.id),
                        "job needs positive places and wage weight and known eligible types"
                            .to_owned(),
                    ));
                }
            }
            for method in &building.methods {
                let kinds = usize::from(!method.annual_output.is_empty())
                    + usize::from(!method.recipes.is_empty())
                    + usize::from(method.herding.is_some());
                if method.id.is_empty() || method.resource.is_empty() || kinds != 1 {
                    return Err(refuse(
                        format!("buildings[{index}].methods.{}", method.id),
                        "method needs a key, resource and exactly one output, recipe or herd kind"
                            .to_owned(),
                    ));
                }
                unique_ids(
                    file,
                    &format!("buildings[{index}].methods.{}.jobs", method.id),
                    method.jobs.iter().map(|job| job.id.as_str()),
                )?;
                if !method.recipes.is_empty() || method.herding.is_some() {
                    let valid_producer = method.producer.as_ref().is_some_and(|id| {
                        method.jobs.iter().any(|job| job.id == *id && !job.manager)
                    });
                    if !valid_producer {
                        return Err(refuse(
                            format!("buildings[{index}].methods.{}.producer", method.id),
                            "recipe and herding methods need a non-manager producer job".to_owned(),
                        ));
                    }
                }
                if let Some(species) = &method.herding {
                    if !building.herds.contains_key(species)
                        || method.herding_land_size.unwrap_or(0) == 0
                        || method.herding_terrain.is_empty()
                        || method
                            .herding_terrain
                            .iter()
                            .any(|terrain| !self.terrain_order.contains(terrain))
                    {
                        return Err(refuse(
                            format!("buildings[{index}].methods.{}.herding", method.id),
                            "herding needs a kept species and known terrain".to_owned(),
                        ));
                    }
                } else if !method.herding_terrain.is_empty() || method.herding_land_size.is_some() {
                    return Err(refuse(
                        format!("buildings[{index}].methods.{}.herding_terrain", method.id),
                        "terrain restrictions require a herding method".to_owned(),
                    ));
                }
                if method
                    .input_quality_pm
                    .iter()
                    .any(|(good, quality)| !goods.contains(good.as_str()) || *quality == 0)
                {
                    return Err(refuse(
                        format!("buildings[{index}].methods.{}.input_quality_pm", method.id),
                        "quality needs a known good and a positive value".to_owned(),
                    ));
                }
                if method.gear_annual_milli.iter().any(|(class, amount)| {
                    !matches!(class.as_str(), "tools" | "cordage") || *amount == 0
                }) {
                    return Err(refuse(
                        format!("buildings[{index}].methods.{}.gear_annual_milli", method.id),
                        "gear needs a known upkeep class and a positive amount".to_owned(),
                    ));
                }
                if method.containers_per_output.iter().any(|(good, ratio)| {
                    !goods.contains(good.as_str())
                        || (!method.annual_output.contains_key(good)
                            && !method
                                .recipes
                                .iter()
                                .any(|recipe| recipe.outputs_milli.contains_key(good)))
                        || ratio.numerator == 0
                        || ratio.denominator == 0
                }) {
                    return Err(refuse(
                        format!(
                            "buildings[{index}].methods.{}.containers_per_output",
                            method.id
                        ),
                        "containers need a known output and a positive ratio".to_owned(),
                    ));
                }
                if method.recipes.len() > 1
                    && method
                        .recipes
                        .iter()
                        .any(|recipe| matches!(recipe.input, RecipeInput::Shear(_)))
                {
                    return Err(refuse(
                        format!("buildings[{index}].methods.{}.recipes", method.id),
                        "a shearing method cannot contain another recipe".to_owned(),
                    ));
                }
                // A method on the homes' spare fuel has recipes from stock alone, each with fuel beside its main input, which is
                // no home fuel itself (CK-809, relaxed in CK-820 so tallow can feed soap).
                if method.fuel_after_homes {
                    let is_fuel_class = |input: &RecipeInput| matches!(input, RecipeInput::Class(id) if id == "fuel");
                    let is_home_fuel_input = |input: &RecipeInput| match input {
                        RecipeInput::Good(id) => self
                            .goods
                            .iter()
                            .any(|good| good.id == *id && crate::rules_data::is_home_fuel(good)),
                        RecipeInput::Class(id) => id == "fuel",
                        _ => true,
                    };
                    let whole = |recipe: &crate::Recipe| {
                        let is_any_fuel = |input: &RecipeInput| match input {
                            RecipeInput::Good(id) => self.goods.iter().any(|good| {
                                good.id == *id && good.category_supplied("fuel", 1) > 0
                            }),
                            RecipeInput::Class(id) => id == "fuel",
                            _ => true,
                        };
                        !is_home_fuel_input(&recipe.input)
                            && recipe
                                .extra_inputs
                                .iter()
                                .filter(|extra| is_fuel_class(&extra.input))
                                .count()
                                == 1
                            && recipe
                                .extra_inputs
                                .iter()
                                .filter(|extra| is_any_fuel(&extra.input))
                                .count()
                                == 1
                    };
                    if method.recipes.is_empty() || !method.recipes.iter().all(whole) {
                        return Err(refuse(
                            format!("buildings[{index}].methods.{}", method.id),
                            "a method with fuel_after_homes needs recipes that take fuel beside another good"
                                .to_owned(),
                        ));
                    }
                }
                crate::method_rules::check_method(self, building, method).map_err(|problem| {
                    refuse(
                        format!("buildings[{index}].methods.{}.made_to_order", method.id),
                        problem,
                    )
                })?;
                // CK-541 §3.0: one head recipe per operation and species in a method, and a head recipe has nothing to buy.
                let mut worked = std::collections::BTreeSet::new();
                for (recipe_index, recipe) in method.recipes.iter().enumerate() {
                    let head = match &recipe.input {
                        RecipeInput::Milk(id) => Some((0_u8, id.as_str())),
                        RecipeInput::Shear(id) => Some((1, id.as_str())),
                        RecipeInput::Butcher(id) => Some((2, id.as_str())),
                        RecipeInput::Good(_) | RecipeInput::Class(_) => None,
                    };
                    if let Some(key) = head {
                        if !worked.insert(key) {
                            return Err(refuse(
                                format!(
                                    "buildings[{index}].methods.{}.recipes[{recipe_index}]",
                                    method.id
                                ),
                                format!(
                                    "a second head recipe for species {} and the same operation",
                                    key.1
                                ),
                            ));
                        }
                        if !recipe.extra_inputs.is_empty() || !recipe.physical_byproducts.is_empty()
                        {
                            return Err(refuse(
                                format!(
                                    "buildings[{index}].methods.{}.recipes[{recipe_index}]",
                                    method.id
                                ),
                                "a head recipe has no extra inputs and no physical by-products"
                                    .to_owned(),
                            ));
                        }
                    }
                    if recipe.extra_inputs.len() >= 2 {
                        let inputs = std::iter::once(&recipe.input)
                            .chain(recipe.extra_inputs.iter().map(|item| &item.input));
                        for good in &self.goods {
                            let matches = inputs
                                .clone()
                                .filter(|input| match input {
                                    RecipeInput::Good(id) => id == &good.id,
                                    RecipeInput::Class(id) => good.category_supplied(id, 1) > 0,
                                    RecipeInput::Butcher(_)
                                    | RecipeInput::Milk(_)
                                    | RecipeInput::Shear(_) => false,
                                })
                                .count();
                            if matches > 1 {
                                return Err(refuse(
                                    format!(
                                        "buildings[{index}].methods.{}.recipes[{recipe_index}]",
                                        method.id
                                    ),
                                    format!("three or more recipe inputs share good {}", good.id),
                                ));
                            }
                        }
                    }
                    let input_exists = match &recipe.input {
                        RecipeInput::Good(id) => goods.contains(id.as_str()),
                        RecipeInput::Class(id) => self
                            .goods
                            .iter()
                            .any(|good| good.category_supplied(id, 1) > 0),
                        RecipeInput::Butcher(id)
                        | RecipeInput::Milk(id)
                        | RecipeInput::Shear(id) => building.herds.contains_key(id),
                    };
                    if !input_exists
                        || recipe.input_units == 0
                        || recipe.input_denominator == 0
                        || (recipe.input_units != 1
                            && !matches!(recipe.input, RecipeInput::Good(_) | RecipeInput::Class(_)))
                        || (recipe.input_denominator != 1
                            && !matches!(recipe.input, RecipeInput::Good(_) | RecipeInput::Class(_)))
                        || recipe.extra_inputs.iter().any(|ingredient| {
                            ingredient.quantity.numerator == 0 || ingredient.quantity.denominator == 0
                                || match &ingredient.input {
                                    RecipeInput::Good(id) => !goods.contains(id.as_str()),
                                    RecipeInput::Class(id) => !self.goods.iter().any(|good| good.category_supplied(id, 1) > 0),
                                    _ => true,
                                }
                        })
                        || recipe.physical_byproducts.iter().any(|product| {
                            product.quantity.numerator == 0 || product.quantity.denominator == 0
                                || !goods.contains(product.output_good.as_str())
                                || !(matches!(&recipe.input, RecipeInput::Class(id) if id == &product.input_class)
                                    || recipe.extra_inputs.iter().any(|ingredient| matches!(&ingredient.input, RecipeInput::Class(id) if id == &product.input_class)))
                        })
                        || recipe.work_milli == 0
                        || recipe.outputs_milli.is_empty()
                        || recipe
                            .outputs_milli
                            .iter()
                            .any(|(id, amount)| !goods.contains(id.as_str()) || *amount == 0)
                        || recipe
                            .season
                            .as_ref()
                            .is_some_and(|season| !self.seasons.contains_key(season))
                    {
                        return Err(refuse(
                            format!("buildings[{index}].methods.{}.recipes[{recipe_index}]", method.id),
                            "recipe needs a known input and outputs, positive work and a known season".to_owned(),
                        ));
                    }
                }
                for (good, job) in &method.made_by {
                    if !(method.annual_output.contains_key(good)
                        || method.byproducts.contains_key(good))
                        || !method.jobs.iter().any(|item| item.id == *job)
                    {
                        return Err(refuse(
                            format!("buildings[{index}].methods.{}.made_by.{good}", method.id),
                            "must name an output or by-product and a job of this method".to_owned(),
                        ));
                    }
                }
                for good in method.annual_output.keys() {
                    if !goods.contains(good.as_str()) {
                        return Err(refuse(
                            format!(
                                "buildings[{index}].methods.{}.annual_output.{good}",
                                method.id
                            ),
                            "unknown good".to_owned(),
                        ));
                    }
                }
                for (good, amount) in &method.byproducts {
                    if !goods.contains(good.as_str())
                        || *amount == 0
                        || method.annual_output.contains_key(good)
                    {
                        return Err(refuse(
                            format!("buildings[{index}].methods.{}.byproducts.{good}", method.id),
                            "must name a known good that is not an annual output, with a positive amount".to_owned(),
                        ));
                    }
                }
                for byproduct in &method.weight_byproducts {
                    if !goods.contains(byproduct.good.as_str())
                        || byproduct.ratio_pm == 0
                        || byproduct.from.is_empty()
                        || byproduct
                            .from
                            .iter()
                            .any(|from| !goods.contains(from.as_str()))
                        || method.annual_output.contains_key(&byproduct.good)
                        || method.byproducts.contains_key(&byproduct.good)
                    {
                        return Err(refuse(
                            format!(
                                "buildings[{index}].methods.{}.weight_byproducts.{}",
                                method.id, byproduct.good
                            ),
                            "must name a known good that is no other output, made of known goods, at a positive ratio".to_owned(),
                        ));
                    }
                }
                let fuel_outputs = method
                    .annual_output
                    .keys()
                    .filter(|id| {
                        self.goods
                            .iter()
                            .any(|good| &good.id == *id && good.category_supplied("fuel", 1) > 0)
                    })
                    .count();
                if fuel_outputs > 1 {
                    return Err(refuse(
                        format!("buildings[{index}].methods.{}", method.id),
                        "a method may make at most one fuel".to_owned(),
                    ));
                }
                if method.size_units == 0 {
                    return Err(refuse(
                        format!("buildings[{index}].methods.{}.size_units", method.id),
                        "must be positive".to_owned(),
                    ));
                }
                if !["usable_land", "sea", "forest", "bog", "none"]
                    .contains(&method.resource.as_str())
                    && !land_claims::MATERIALS.contains(&method.resource.as_str())
                {
                    return Err(refuse(
                        format!("buildings[{index}].methods.{}.resource", method.id),
                        "must name a supported terrain, water, material or none".to_owned(),
                    ));
                }
                let terrain_resource = ["forest", "bog"].contains(&method.resource.as_str())
                    || land_claims::MATERIALS.contains(&method.resource.as_str());
                if (terrain_resource
                    && method.herding.is_none()
                    && method.cells_per_level.unwrap_or(0) == 0)
                    || ((!terrain_resource || method.herding.is_some())
                        && method.cells_per_level.is_some())
                {
                    return Err(refuse(
                        format!("buildings[{index}].methods.{}.cells_per_level", method.id),
                        "extraction resources require positive cells per level; other resources must omit it".to_owned(),
                    ));
                }
                if ![FOOD_NEED, FUEL_NEED, "materials"].contains(&method.serves.as_str()) {
                    return Err(refuse(
                        format!("buildings[{index}].methods.{}.serves", method.id),
                        "must be `food`, `fuel` or `materials`".to_owned(),
                    ));
                }
                if !method.annual_output.is_empty()
                    && method
                        .score_share_pm
                        .values()
                        .copied()
                        .map(u32::from)
                        .sum::<u32>()
                        != 1000
                {
                    return Err(refuse(
                        format!("buildings[{index}].methods.{}.score_share_pm", method.id),
                        "shares must sum to 1000".to_owned(),
                    ));
                }
                for good in method.score_share_pm.keys() {
                    if !goods.contains(good.as_str()) {
                        return Err(refuse(
                            format!(
                                "buildings[{index}].methods.{}.score_share_pm.{good}",
                                method.id
                            ),
                            "unknown good".to_owned(),
                        ));
                    }
                }
            }
        }
        for (name, season) in &self.seasons {
            if season.len() != 12 || season.iter().copied().map(u32::from).sum::<u32>() != 1000 {
                return Err(refuse(
                    format!("seasons.{name}"),
                    "must have 12 monthly shares summing to 1000".to_owned(),
                ));
            }
            if name != "grain" && name != "herd_births" && !goods.contains(name.as_str()) {
                return Err(refuse(
                    format!("seasons.{name}"),
                    "unknown seasonal good".to_owned(),
                ));
            }
        }
        for (name, points) in &self.curves {
            if points.is_empty() || points.windows(2).any(|pair| pair[0][0] >= pair[1][0]) {
                return Err(refuse(
                    format!("curves.{name}"),
                    "x coordinates must be strictly increasing".to_owned(),
                ));
            }
            if points
                .iter()
                .any(|point| !(0..=100_000).contains(&point[1]))
            {
                return Err(refuse(
                    format!("curves.{name}"),
                    "y values must be in 0..=100000".to_owned(),
                ));
            }
        }
        // A row is a good's or a class's. No good may be burned by two rows (CK-728).
        let mut burned = BTreeMap::new();
        for (good, rates) in &self.ticking_rates_million {
            let entry = || format!("ticking_rates_million.{good}");
            let mut reached = self
                .goods
                .iter()
                .filter(|item| item.id == *good || item.category_supplied(good, 1) > 0)
                .map(|item| item.id.as_str())
                .peekable();
            if reached.peek().is_none() {
                return Err(refuse(entry(), "unknown good or class".to_owned()));
            }
            for id in reached {
                if goods.contains(good.as_str()) && id != good {
                    return Err(refuse(
                        entry(),
                        format!("names a good and a class with \"{id}\""),
                    ));
                }
                if let Some(other) = burned.insert(id, good) {
                    return Err(refuse(
                        entry(),
                        format!("\"{id}\" is burned by the row of \"{other}\" too"),
                    ));
                }
            }
            for pop_type in rates.keys() {
                if !self.pop_types.iter().any(|item| item.id == *pop_type) {
                    return Err(refuse(
                        format!("ticking_rates_million.{good}.{pop_type}"),
                        "unknown population type".to_owned(),
                    ));
                }
            }
        }
        for (profile, shares) in &self.diet_profiles {
            if shares.values().copied().map(u32::from).sum::<u32>() != 1000 {
                return Err(refuse(
                    format!("diet_profiles.{profile}"),
                    "shares must sum to 1000".to_owned(),
                ));
            }
            for good in shares.keys() {
                if !goods.contains(good.as_str())
                    && !self
                        .goods
                        .iter()
                        .any(|item| item.kcal > 0 && item.category_supplied(good, 1) > 0)
                {
                    return Err(refuse(
                        format!("diet_profiles.{profile}.{good}"),
                        "unknown good".to_owned(),
                    ));
                }
            }
        }
        crate::food_plan::check_marks(self).map_err(|error| refuse(error.entry, error.problem))?;
        for pop_type in &self.pop_types {
            let Some(tiers) = self.comfort_profiles.get(&pop_type.id) else {
                return Err(refuse(
                    format!("comfort_profiles.{}", pop_type.id),
                    "profile is missing".to_owned(),
                ));
            };
            for tier in ["niceties", "luxuries"] {
                if !tiers.contains_key(tier) {
                    return Err(refuse(
                        format!("comfort_profiles.{}.{}", pop_type.id, tier),
                        "tier profile is missing".to_owned(),
                    ));
                }
            }
        }
        for (profile, tiers) in &self.comfort_profiles {
            if !self.pop_types.iter().any(|pop| pop.id == *profile) {
                return Err(refuse(
                    format!("comfort_profiles.{profile}"),
                    "unknown population type".to_owned(),
                ));
            }
            for (tier, shares) in tiers {
                if tier != "niceties" && tier != "luxuries" {
                    return Err(refuse(
                        format!("comfort_profiles.{profile}.{tier}"),
                        "tier must be niceties or luxuries".to_owned(),
                    ));
                }
                if !shares.is_empty()
                    && shares.values().copied().map(u32::from).sum::<u32>() != 1000
                {
                    return Err(refuse(
                        format!("comfort_profiles.{profile}.{tier}"),
                        "shares must sum to 1000".to_owned(),
                    ));
                }
                for (good, share) in shares {
                    let Some(definition) = self.goods.iter().find(|item| item.id == *good) else {
                        self.check_comfort_class(tier, shares, good)
                            .map_err(|why| {
                                refuse(format!("comfort_profiles.{profile}.{tier}.{good}"), why)
                            })?;
                        continue;
                    };
                    let tier_value = if tier == "niceties" {
                        definition.niceties_centi
                    } else {
                        definition.luxuries_centi
                    };
                    if *share > 1000 || tier_value == 0 {
                        return Err(refuse(
                            format!("comfort_profiles.{profile}.{tier}.{good}"),
                            if tier_value == 0 {
                                "good has zero value in this tier".to_owned()
                            } else {
                                "share must be in 0..=1000".to_owned()
                            },
                        ));
                    }
                }
            }
        }
        for (terrain, values) in &self.suitability {
            if terrain != "sea" && !self.terrain_order.contains(terrain) {
                return Err(refuse(
                    format!("suitability.{terrain}"),
                    "terrain is absent from terrain_order".to_owned(),
                ));
            }
            for (product, value) in values {
                if *value > 1000 {
                    return Err(refuse(
                        format!("suitability.{terrain}.{product}"),
                        "per-mille value must be in 0..=1000".to_owned(),
                    ));
                }
                if product != "crops" && product != "sea" && !goods.contains(product.as_str()) {
                    return Err(refuse(
                        format!("suitability.{terrain}.{product}"),
                        "unknown good or category".to_owned(),
                    ));
                }
            }
        }
        unique_ids(
            file,
            "herd_species",
            self.herd_species.iter().map(|s| s.animal.as_str()),
        )?;
        crate::manure::validate(self).map_err(|(entry, problem)| refuse(entry, problem))?;
        crate::night_soil::validate(self).map_err(|(entry, problem)| refuse(entry, problem))?;
        if self.butcher_units_per_month == 0 {
            return Err(refuse(
                "butcher_units_per_month".to_owned(),
                "must be positive".to_owned(),
            ));
        }
        let mut priorities = std::collections::BTreeSet::new();
        for species in &self.herd_species {
            let entry = format!("herd_species.{}", species.animal);
            if !goods.contains(species.animal.as_str()) {
                return Err(refuse(entry, "unknown animal good".to_owned()));
            }
            if !priorities.insert(species.emergency_order) {
                return Err(refuse(
                    format!("{entry}.emergency_order"),
                    "duplicate emergency order".to_owned(),
                ));
            }
            if species.head_per_herder == 0 || species.carcass_units == 0 {
                return Err(refuse(
                    entry.clone(),
                    "herder and carcass capacities must be positive".to_owned(),
                ));
            }
            if species
                .shearing_months
                .iter()
                .any(|month| !(1..=12).contains(month))
                || species
                    .shearing_months
                    .windows(2)
                    .any(|pair| pair[0] >= pair[1])
            {
                return Err(refuse(
                    format!("{entry}.shearing_months"),
                    "months must be unique, ordered and in 1..=12".to_owned(),
                ));
            }
            for yield_item in &species.yields {
                if !goods.contains(yield_item.good.as_str()) {
                    return Err(refuse(
                        format!("{entry}.yields.{}", yield_item.good),
                        "unknown good".to_owned(),
                    ));
                }
            }
            for product in &species.products {
                let product_entry = format!("{entry}.products.{}", product.good);
                if !goods.contains(product.good.as_str()) {
                    return Err(refuse(product_entry, "unknown good".to_owned()));
                }
                if self
                    .goods
                    .iter()
                    .any(|good| good.id == product.good && good.category_supplied("fuel", 1) > 0)
                {
                    return Err(refuse(
                        product_entry,
                        "a recurring herd product cannot supply fuel".to_owned(),
                    ));
                }
                if product.amount_milli.is_none() {
                    return Err(refuse(
                        format!("{product_entry}.amount_milli"),
                        "amount is missing".to_owned(),
                    ));
                }
                match (&product.season, product.month) {
                    (Some(season), None) if self.seasons.contains_key(season) => {}
                    (Some(_), None) => {
                        return Err(refuse(product_entry, "unknown season table".to_owned()));
                    }
                    (None, Some(1..=12)) => {}
                    _ => {
                        return Err(refuse(
                            product_entry,
                            "specify one season table or month in 1..=12".to_owned(),
                        ));
                    }
                }
            }
        }
        for building in &self.buildings {
            for animal in building.herds.keys() {
                let entry = format!("buildings.{}.herds.{animal}", building.id);
                if !self.herd_species.iter().any(|s| s.animal == *animal) {
                    return Err(refuse(entry, "unknown herd species".to_owned()));
                }
            }
        }
        for terrain in &self.terrain_order {
            for species in &self.herd_species {
                if self
                    .grazing
                    .get(terrain)
                    .and_then(|g| g.get(&species.animal))
                    .is_none()
                {
                    return Err(refuse(
                        format!("grazing.{terrain}.{}", species.animal),
                        "value is missing".to_owned(),
                    ));
                }
            }
        }
        self.animal_feed.validate(self)?;
        for (terrain, values) in &self.grazing {
            if !self.terrain_order.contains(terrain) {
                return Err(refuse(
                    format!("grazing.{terrain}"),
                    "terrain is absent from terrain_order".to_owned(),
                ));
            }
            for (animal, value) in values {
                if *value > 1000 {
                    return Err(refuse(
                        format!("grazing.{terrain}.{animal}"),
                        "per-mille value must be in 0..=1000".to_owned(),
                    ));
                }
                if !self
                    .herd_species
                    .iter()
                    .any(|species| species.animal == *animal)
                {
                    return Err(refuse(
                        format!("grazing.{terrain}.{animal}"),
                        "unknown herd species".to_owned(),
                    ));
                }
            }
        }
        unique_ids(
            file,
            "vehicles",
            self.vehicles.iter().map(|item| item.id.as_str()),
        )?;
        for vehicle in &self.vehicles {
            vehicle.validate(self, file)?;
        }
        self.expedition.validate(file)?;
        if self.job_giveup_hours == 0 || self.held_animal_hours == 0 {
            return Err(refuse(
                "job_giveup_hours".to_owned(),
                "the give-up and slaughter times must be positive".to_owned(),
            ));
        }
        Ok(())
    }
}

impl Rules {
    /// A class may stand in a tier's list of comforts when every member is worth the same there for a unit of the class, and none is
    /// also listed by itself (CK-729).
    fn check_comfort_class(
        &self,
        tier: &str,
        shares: &BTreeMap<String, u16>,
        class: &str,
    ) -> Result<(), String> {
        let mut worth: Option<(u128, u128)> = None;
        for good in &self.goods {
            let supply = good.category_supplied(class, 1);
            if supply == 0 {
                continue;
            }
            if shares.contains_key(&good.id) {
                return Err(format!("its member \"{}\" is listed too", good.id));
            }
            let value = u128::from(if tier == "niceties" {
                good.niceties_centi
            } else {
                good.luxuries_centi
            });
            if value == 0 {
                return Err(format!("\"{}\" has zero value in this tier", good.id));
            }
            let (first, first_supply) = *worth.get_or_insert((value, supply));
            if value * first_supply != first * supply {
                return Err(format!(
                    "\"{}\" has another value for a unit of the class",
                    good.id
                ));
            }
        }
        if worth.is_none() {
            return Err("unknown good or class".to_owned());
        }
        Ok(())
    }
}
