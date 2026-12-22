//! Repair plans, source eligibility, and reservations from live stock.

use super::{
    BTreeSet, RepairProgress, RepairReserveLot, StructuralCondition, building_class_ranking,
    building_class_supply, clip_repair_to_stock, repair_progress, repair_requirements,
    repair_reserve_milli, repair_work_take, standing_units,
};

/// An exact non-negative amount used by a saved repair plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairAmount(pub ck_sim::exact_ratio::ExactRatio);

impl ck_sim::Canonical for RepairAmount {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        if self.0 < ck_sim::exact_ratio::ExactRatio::ZERO {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "repair amount",
                tag: 0,
            });
        }
        crate::expedition::encode_ratio(&self.0, out)
    }

    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let value = crate::expedition::decode_ratio(input)?;
        if value < ck_sim::exact_ratio::ExactRatio::ZERO {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "repair amount",
                tag: 0,
            });
        }
        Ok(Self(value))
    }
}

/// Saved monthly repair plan; needs are exact physical units, by good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairPlan {
    /// Planned condition units to restore.
    pub progress: RepairAmount,
    /// Planned work-days and days actually attended so far.
    pub work_days: RepairAmount,
    /// Work already taken, which survives a reload.
    pub attended: RepairAmount,
    /// Combined material and tool needs before milli-unit reservation.
    pub needs: std::collections::BTreeMap<u32, RepairAmount>,
    /// Sources in the order they reserved their shares.
    pub source_order: Vec<RepairSource>,
}

/// The progress and physical debits determined at a monthly commitment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairCommitment {
    /// Exact condition units restored after attendance and backing limits.
    pub progress: ck_sim::exact_ratio::ExactRatio,
    /// Each good's debit, rounded up once in milli-units.
    pub debit_milli: std::collections::BTreeMap<u32, u64>,
}

impl RepairPlan {
    /// Compute commitment against the backing still held, without changing it.
    ///
    /// # Errors
    /// Rejects an invalid plan or a debit that cannot fit in the saved quantity.
    pub fn commitment(
        &self,
        held_milli: &std::collections::BTreeMap<u32, u64>,
    ) -> Result<RepairCommitment, &'static str> {
        use ck_sim::exact_ratio::ExactRatio as R;
        self.validate().map_err(|_| "invalid repair plan")?;
        let zero = R::ZERO;
        let mut share = &self.attended.0 / &self.work_days.0;
        for (&good, need) in &self.needs {
            if need.0 > zero {
                let held = R::new(
                    held_milli.get(&good).copied().unwrap_or(0).into(),
                    1000.into(),
                );
                share = share.min(held / &need.0);
            }
        }
        let mut debit_milli = std::collections::BTreeMap::new();
        for (&good, need) in &self.needs {
            let debit = repair_reserve_milli(&(&need.0 * &share))?;
            if debit > held_milli.get(&good).copied().unwrap_or(0) {
                return Err("repair debit exceeds backing");
            }
            if debit != 0 {
                debit_milli.insert(good, debit);
            }
        }
        Ok(RepairCommitment {
            progress: &self.progress.0 * share,
            debit_milli,
        })
    }

    /// Take the day's proportional share from the available producer pools.
    /// A shortage is not made up on a later day.
    ///
    /// # Errors
    /// Rejects an invalid plan, calendar length or negative pool.
    pub fn take_day(
        &mut self,
        days_in_month: u8,
        pools: &[ck_sim::exact_ratio::ExactRatio],
    ) -> Result<Vec<ck_sim::exact_ratio::ExactRatio>, &'static str> {
        self.validate().map_err(|_| "invalid repair plan")?;
        if !(28..=31).contains(&days_in_month) {
            return Err("invalid repair month");
        }
        let quota = (&self.work_days.0 / num_bigint::BigInt::from(days_in_month))
            .min(&self.work_days.0 - &self.attended.0);
        let taken = repair_work_take(&quota, pools)?;
        self.attended.0 += taken
            .iter()
            .cloned()
            .fold(ck_sim::exact_ratio::ExactRatio::ZERO, |sum, amount| {
                sum + amount
            });
        Ok(taken)
    }

    fn validate(&self) -> Result<(), ck_sim::CanonicalError> {
        let zero = ck_sim::exact_ratio::ExactRatio::ZERO;
        if self.progress.0 <= zero
            || self.work_days.0 <= zero
            || self.attended.0 < zero
            || self.attended.0 > self.work_days.0
            || self.needs.values().any(|x| x.0 < zero)
            || self.source_order.iter().collect::<BTreeSet<_>>().len() != self.source_order.len()
        {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "repair plan",
                tag: 0,
            });
        }
        Ok(())
    }
}

impl ck_sim::Canonical for RepairPlan {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.validate()?;
        self.progress.encode(out)?;
        self.work_days.encode(out)?;
        self.attended.encode(out)?;
        self.needs.encode(out)?;
        self.source_order.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let plan = Self {
            progress: RepairAmount::decode(input)?,
            work_days: RepairAmount::decode(input)?,
            attended: RepairAmount::decode(input)?,
            needs: std::collections::BTreeMap::decode(input)?,
            source_order: Vec::<RepairSource>::decode(input)?,
        };
        plan.validate()?;
        Ok(plan)
    }
}

/// Exact remaining material classes for the current target and capacity.
///
/// # Errors
/// Rejects a target below the exact condition or invalid construction data.
pub fn remaining_repair_materials(
    rules: &crate::Rules,
    building: &crate::BuildingState,
    target: u32,
) -> Result<std::collections::BTreeMap<String, RepairAmount>, crate::DataError> {
    let fail = || crate::missing_data("building.repair_materials".into(), "invalid repair target");
    if target == 0 || target > 120_000 {
        return Err(fail());
    }
    let remaining = ck_sim::exact_ratio::ExactRatio::from(target)
        - ck_sim::exact_ratio::ExactRatio::from(building.condition.value)
        - &building.condition.recovery_carry;
    if remaining < ck_sim::exact_ratio::ExactRatio::ZERO {
        return Err(fail());
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(fail)?;
    let units = standing_units(definition, building).map_err(|_| fail())?;
    let cost = rules.building_cost(&building.kind, building.form)?;
    let needs = repair_requirements(cost, units, &remaining).map_err(|_| fail())?;
    Ok(needs
        .materials
        .into_iter()
        .map(|(class, amount)| (class, RepairAmount(amount)))
        .collect())
}

/// A building's remaining repair intent, with its optional current-month plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairIntent {
    /// Desired whole condition, at most 120,000.
    pub target: u32,
    /// Exact remaining material class units, recomputed after condition or capacity changes.
    pub remaining_materials: std::collections::BTreeMap<String, RepairAmount>,
    /// The current month's plan, if materials and tools permit work.
    pub plan: Option<RepairPlan>,
}

impl ck_sim::Canonical for RepairIntent {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        if self.target == 0 || self.target > 120_000 {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "repair target",
                tag: 0,
            });
        }
        self.target.encode(out)?;
        self.remaining_materials.encode(out)?;
        self.plan.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let target = u32::decode(input)?;
        if target == 0 || target > 120_000 {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "repair target",
                tag: 0,
            });
        }
        Ok(Self {
            target,
            remaining_materials: std::collections::BTreeMap::<String, RepairAmount>::decode(input)?,
            plan: Option::<RepairPlan>::decode(input)?,
        })
    }
}

/// The holder of goods reserved for a building's repair.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RepairSource {
    /// The building's own stock and pantry.
    Building,
}

impl ck_sim::Canonical for RepairSource {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        match self {
            Self::Building => 0_u8.encode(out),
        }
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Building),
            tag => Err(ck_sim::CanonicalError::BadTag {
                ty: "repair source",
                tag,
            }),
        }
    }
}

/// Free pantry milli-units and whole stock, by good, for one repair source.
pub type RepairInventory = std::collections::BTreeMap<u32, (u64, u64)>;

/// Eligible repair sources and their inventories in draw order.
pub type RepairSources = Vec<(RepairSource, RepairInventory)>;

/// Eligible repair inventories in the order they may back a plan.
/// Amounts are free pantry milli-units and unlocked whole units, by good.
/// Building recipe reservations must already be given in the two arrays.
/// Ownership is refreshed transactionally before collecting the locks.
///
/// # Errors
/// Rejects invalid dimensions, ownership, existing reserves or inventory backing.
pub fn eligible_repair_sources(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    book: &crate::contracts::ContractBook,
    building_index: usize,
    recipe_whole: &[u64],
    recipe_pantry_milli: &[u64],
) -> Result<RepairSources, crate::DataError> {
    let fail = || crate::missing_data("building.repair_sources".into(), "invalid repair inventory");
    if recipe_whole.len() != rules.goods.len() || recipe_pantry_milli.len() != rules.goods.len() {
        return Err(fail());
    }
    let mut staged = place.clone();
    for index in 0..staged.buildings.len() {
        crate::resolve_owner_shares(&mut staged, index)?;
    }
    let owners = crate::resolve_owner_shares(&mut staged, building_index)?;
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&staged, book).ok_or_else(fail)?;
    let building = staged.buildings.get(building_index).ok_or_else(fail)?;
    if !building.condition.repair_reserve.is_empty() {
        return Err(fail());
    }
    let mut sources = Vec::new();
    if !building.abandoned && owners.iter().any(|share| *share != 0) {
        let mut goods = std::collections::BTreeMap::new();
        let physical = building
            .storehouse_accounts
            .as_ref()
            .map_or(&building.stock, |accounts| &accounts.communal);
        for (index, good) in rules.goods.iter().enumerate() {
            let key = u32::try_from(index).map_err(|_| fail())?;
            let pantry = building
                .recipe_state
                .pantry_milli
                .get(&good.id)
                .copied()
                .unwrap_or(0)
                .checked_sub(recipe_pantry_milli[index])
                .ok_or_else(fail)?;
            let whole = locks
                .building_available(
                    building_index,
                    crate::contracts::Resource::Good(key),
                    *physical.get(index).ok_or_else(fail)?,
                )
                .and_then(|n| n.checked_sub(recipe_whole[index]))
                .ok_or_else(fail)?;
            if pantry != 0 || whole != 0 {
                goods.insert(key, (pantry, whole));
            }
        }
        sources.push((RepairSource::Building, goods));
    }
    *place = staged;
    Ok(sources)
}

/// Reserve one good from eligible sources in their supplied order.
/// Each tuple holds a source, its free pantry milli-units, and its free whole units.
/// The returned lots leave all stock unopened and retain the same source order.
///
/// # Errors
/// Rejects duplicate sources, negative or overflowing needs, and insufficient backing.
pub fn reserve_repair_good(
    need: &ck_sim::exact_ratio::ExactRatio,
    sources: &[(RepairSource, u64, u64)],
) -> Result<Vec<(RepairSource, RepairReserveLot)>, &'static str> {
    let mut left = repair_reserve_milli(need)?;
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for (source, pantry, whole) in sources {
        if !seen.insert(source) {
            return Err("duplicate repair source");
        }
        let capacity = whole
            .checked_mul(1000)
            .and_then(|n| n.checked_add(*pantry))
            .ok_or("repair reserve overflow")?;
        let take = left.min(capacity);
        if take != 0 {
            result.push((
                source.clone(),
                RepairReserveLot::new(take, *pantry, *whole)?,
            ));
            left -= take;
        }
    }
    if left != 0 {
        return Err("insufficient repair reserve backing");
    }
    Ok(result)
}

/// Form a complete repair reserve from clipped physical needs and eligible stocks.
/// Each source map gives free `(pantry milli-units, whole units)` by good.
/// The source vector establishes the order for every good and later commitment.
///
/// # Errors
/// Rejects duplicate sources or any good whose clipped need is not backed.
pub fn reserve_repair_needs(
    needs: &std::collections::BTreeMap<u32, RepairAmount>,
    sources: &[(RepairSource, RepairInventory)],
) -> Result<
    std::collections::BTreeMap<RepairSource, std::collections::BTreeMap<u32, RepairReserveLot>>,
    &'static str,
> {
    let unique = sources
        .iter()
        .map(|(source, _)| source)
        .collect::<BTreeSet<_>>();
    if unique.len() != sources.len() {
        return Err("duplicate repair source");
    }
    let mut result: std::collections::BTreeMap<
        RepairSource,
        std::collections::BTreeMap<u32, RepairReserveLot>,
    > = std::collections::BTreeMap::new();
    for (&good, need) in needs {
        let stock = sources
            .iter()
            .map(|(source, goods)| {
                let (pantry, whole) = goods.get(&good).copied().unwrap_or_default();
                (source.clone(), pantry, whole)
            })
            .collect::<Vec<_>>();
        for (source, lot) in reserve_repair_good(&need.0, &stock)? {
            result.entry(source).or_default().insert(good, lot);
        }
    }
    Ok(result)
}

/// Install a clipped monthly plan and its unopened backing as one operation.
/// Needs must already combine every material and tool use of each physical good.
/// Source stocks are free pantry milli-units and unlocked whole units, in draw order.
///
/// # Errors
/// Rejects invalid targets, duplicate sources, insufficient or overflowing stock,
/// inconsistent work, or an existing plan and reserve.
pub fn install_repair_plan(
    condition: &mut StructuralCondition,
    mut progress: RepairProgress,
    mut needs: std::collections::BTreeMap<u32, ck_sim::exact_ratio::ExactRatio>,
    sources: &[(RepairSource, RepairInventory)],
) -> Result<bool, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let zero = R::ZERO;
    let intent = condition
        .repair_intent
        .as_ref()
        .ok_or("missing repair intent")?;
    if intent.plan.is_some() || !condition.repair_reserve.is_empty() {
        return Err("repair plan already reserved");
    }
    let remaining = R::from(intent.target) - R::from(condition.value) - &condition.recovery_carry;
    if remaining < zero || &progress.iron + &progress.pairs > remaining {
        return Err("repair exceeds target");
    }
    let mut available = std::collections::BTreeMap::<u32, R>::new();
    for (_, goods) in sources {
        for (&good, &(pantry, whole)) in goods {
            let amount = R::new(num_bigint::BigInt::from(whole) * 1000 + pantry, 1000.into());
            *available.entry(good).or_insert_with(|| zero.clone()) += amount;
        }
    }
    clip_repair_to_stock(&mut progress, &mut needs, &available)?;
    if &progress.iron + &progress.pairs == zero && progress.work_days == zero {
        return Ok(false);
    }
    let plan = RepairPlan {
        progress: RepairAmount(&progress.iron + &progress.pairs),
        work_days: RepairAmount(progress.work_days),
        attended: RepairAmount(zero),
        needs: needs
            .into_iter()
            .map(|(good, need)| (good, RepairAmount(need)))
            .collect(),
        source_order: sources.iter().map(|(source, _)| source.clone()).collect(),
    };
    plan.validate().map_err(|_| "invalid repair plan")?;
    let reserve = reserve_repair_needs(&plan.needs, sources)?;
    condition.repair_reserve = reserve;
    condition
        .repair_intent
        .as_mut()
        .ok_or("missing repair intent")?
        .plan = Some(plan);
    Ok(true)
}

/// Clip and reserve a selected repair against a place's live eligible inventories.
/// The class chooser supplies combined physical needs and an iron-first progress.
///
/// # Errors
/// Rejects inconsistent inventories, a saved plan or invalid repair amounts.
#[expect(
    clippy::too_many_arguments,
    reason = "The staged plan takes the live inventory and recipe reservations."
)]
pub fn plan_repair_from_selected_goods(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    book: &crate::contracts::ContractBook,
    building_index: usize,
    progress: RepairProgress,
    needs: std::collections::BTreeMap<u32, ck_sim::exact_ratio::ExactRatio>,
    recipe_whole: &[u64],
    recipe_pantry_milli: &[u64],
) -> Result<bool, crate::DataError> {
    let mut staged = place.clone();
    let sources = eligible_repair_sources(
        rules,
        &mut staged,
        book,
        building_index,
        recipe_whole,
        recipe_pantry_milli,
    )?;
    let condition = &mut staged
        .buildings
        .get_mut(building_index)
        .ok_or_else(|| crate::missing_data("building.repair".into(), "building missing"))?
        .condition;
    let planned = install_repair_plan(condition, progress, needs, &sources)
        .map_err(|problem| crate::missing_data("building.repair".into(), problem))?;
    *place = staged;
    Ok(planned)
}

/// Select and reserve one month's iron-first repair against the full class inventory.
/// The caller has already established that a producer place is filled at the 1st's snapshot.
///
/// # Errors
/// Rejects invalid costs, prices, inventory, holds or an existing monthly plan.
pub fn plan_repair_from_classes(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    book: &crate::contracts::ContractBook,
    building_index: usize,
    prices: &[u64],
    recipe_whole: &[u64],
    recipe_pantry_milli: &[u64],
) -> Result<bool, crate::DataError> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let fail = || crate::missing_data("building.repair".into(), "invalid class repair plan");
    let mut staged = place.clone();
    let sources = eligible_repair_sources(
        rules,
        &mut staged,
        book,
        building_index,
        recipe_whole,
        recipe_pantry_milli,
    )?;
    let building = staged.buildings.get(building_index).ok_or_else(fail)?;
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(fail)?;
    let units = standing_units(definition, building).map_err(|_| fail())?;
    let intent = building.condition.repair_intent.as_ref().ok_or_else(fail)?;
    let remaining = R::from(intent.target)
        - R::from(building.condition.value)
        - &building.condition.recovery_carry;
    let cost = rules.building_cost(&building.kind, building.form)?;
    let work_per_unit = R::new(
        num_bigint::BigInt::from(cost.work_days) * units,
        600_000.into(),
    );
    let mut available = std::collections::BTreeMap::<u32, R>::new();
    for (_, goods) in &sources {
        for (&good, &(pantry, whole)) in goods {
            *available.entry(good).or_default() +=
                R::new(num_bigint::BigInt::from(whole) * 1000 + pantry, 1000.into());
        }
    }
    let capacity = |class: &str| -> Result<R, crate::DataError> {
        let mut total = R::default();
        for index in building_class_ranking(rules, prices, class)? {
            let good = u32::try_from(index).map_err(|_| fail())?;
            let supply = building_class_supply(rules, &rules.goods[index], class);
            total +=
                available.get(&good).cloned().unwrap_or_default() * R::from_unsigned(supply, 1000);
        }
        Ok(total)
    };
    let iron = capacity("tools")?;
    let pairs = capacity("stone")?.min(capacity("wood")?);
    let mut progress =
        repair_progress(&work_per_unit, &iron, &pairs, &remaining).map_err(|_| fail())?;
    let total_progress = &progress.iron + &progress.pairs;
    let requirements = repair_requirements(cost, units, &total_progress).map_err(|_| fail())?;
    let mut class_needs = requirements.materials;
    let iron_need = &progress.iron * &work_per_unit / num_bigint::BigInt::from(100);
    let pair_need = &progress.pairs * &work_per_unit / num_bigint::BigInt::from(100);
    *class_needs.entry("tools".into()).or_default() += iron_need;
    *class_needs.entry("stone".into()).or_default() += &pair_need;
    *class_needs.entry("wood".into()).or_default() += pair_need;
    let mut scale = R::ONE;
    for (class, need) in &class_needs {
        if need > &R::default() {
            scale = scale.min(capacity(class)? / need);
        }
    }
    progress.iron *= &scale;
    progress.pairs *= &scale;
    progress.work_days *= &scale;
    let mut selected = std::collections::BTreeMap::<u32, R>::new();
    for (class, need) in class_needs {
        let mut left = need * &scale;
        for index in building_class_ranking(rules, prices, &class)? {
            if left == R::default() {
                break;
            }
            let good = u32::try_from(index).map_err(|_| fail())?;
            let quality = R::new(
                building_class_supply(rules, &rules.goods[index], &class).into(),
                1000.into(),
            );
            let held = available.get(&good).cloned().unwrap_or_default();
            let take = held.min(&left / &quality);
            left -= &take * quality;
            if take > R::default() {
                selected.insert(good, take);
            }
        }
        if left != R::default() {
            return Err(fail());
        }
    }
    let planned = install_repair_plan(
        &mut staged.buildings[building_index].condition,
        progress,
        selected,
        &sources,
    )
    .map_err(|problem| crate::missing_data("building.repair".into(), problem))?;
    *place = staged;
    Ok(planned)
}
