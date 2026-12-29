//! Cutting up carcasses with the tools that a level has (CK-783). A want of tools slows the cutting. It takes nothing from what an
//! animal gives. Salting meat is slowed in the same way (CK-835).

use super::{
    BTreeMap, BigInt, BuildingState, BuildingType, DataError, ExactRatio, JobPool,
    OutputAttribution, RecipeInput, RecipeState, Rules, WorkInHand, fraction_value,
    spend_carcass_exact, zero,
};

/// How the levels cut and salt in a month that is settled, and what they make by it.
pub(crate) struct Cutting<'a> {
    /// The part of its work that each level gets through, in record order. `None` if none is slowed.
    pub(crate) speeds: Option<&'a [ExactRatio]>,
    /// What each level makes by cutting and salting, in units. The nominal output of the level holds it too.
    pub(crate) made: &'a mut [BTreeMap<String, ExactRatio>],
    /// The room that the forecast has for salted meat. `None` where salting goes by no orders.
    pub(crate) salting: Option<&'a mut crate::salting::Forecast>,
}

/// The working levels that cut carcasses or salt meat and wear tools, in record order. Empty if the building has none.
///
/// # Errors
/// Rejects staffing that does not fit the building.
pub(crate) fn cutters(
    definition: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[ExactRatio],
) -> Result<Vec<bool>, DataError> {
    let mut cutters = Vec::new();
    for (index, record) in building.level_records.iter().enumerate() {
        let Some(method) = definition.methods.get(record.method as usize) else {
            continue;
        };
        let Some(producer) = method.producer.as_deref().filter(|_| !record.paused) else {
            continue;
        };
        let slowed = cuts_carcasses(method) || crate::salting::salts(method);
        if !slowed || !crate::upkeep::wears_tools(method, record) {
            continue;
        }
        let days =
            crate::attributed_job_days_exact(definition, building, pools, staffed, producer)?;
        if days[index] > zero() {
            cutters.resize(building.level_records.len(), false);
            cutters[index] = true;
        }
    }
    Ok(cutters)
}

/// Whether a method cuts up carcasses.
pub(crate) fn cuts_carcasses(method: &crate::Method) -> bool {
    method
        .recipes
        .iter()
        .any(|recipe| matches!(recipe.input, RecipeInput::Butcher(_)))
}

/// Cut a carcass as far as the time of its method goes, each level at its own speed. It takes the time spent off `capacity` and
/// gives the cutting that was done, in days of an unslowed worker.
pub(super) fn cut_carcass(
    work: &mut WorkInHand,
    method: usize,
    capacity: &mut ExactRatio,
    made: &mut BTreeMap<String, ExactRatio>,
    attribution: Option<&mut OutputAttribution>,
) -> Result<ExactRatio, DataError> {
    let Some(attribution) = attribution else {
        return spend_carcass_exact(work, capacity, made);
    };
    let before = made.clone();
    let mut able = attribution
        .cutting_capacity(method)
        .unwrap_or_else(|| capacity.clone());
    let cut = spend_carcass_exact(work, &mut able, made)?;
    *capacity -= attribution.assign_cut(method, &cut, &before, made)?;
    Ok(cut)
}

/// What a forecast year makes of each good by cutting carcasses, after its own work has used some of it up. All in thousandths.
pub(crate) struct CutYear {
    /// The part of the whole units made so far.
    made: Vec<ExactRatio>,
    /// The part of the unfinished unit that each good carries over from month to month.
    carried: Vec<ExactRatio>,
}

impl CutYear {
    pub(crate) fn new(rules: &Rules) -> Self {
        Self {
            made: vec![zero(); rules.goods.len()],
            carried: vec![zero(); rules.goods.len()],
        }
    }

    /// Add a month's cutting. What the building's own work `consumed` of a good as it was made comes off the cutting first.
    /// `after` holds the unfinished units that the month leaves.
    pub(crate) fn add_month(
        &mut self,
        rules: &Rules,
        cut: &BTreeMap<String, ExactRatio>,
        consumed: &[ExactRatio],
        after: &RecipeState,
    ) -> Result<(), DataError> {
        for (good, item) in rules.goods.iter().enumerate() {
            let mut all = self.carried[good].clone();
            if let Some(cut) = cut.get(&item.id) {
                all += cut;
            }
            if all == zero() {
                continue;
            }
            let net = (all - &consumed[good]).max(zero());
            let unfinished =
                ExactRatio::from(after.output_milli.get(&item.id).copied().unwrap_or(0))
                    + fraction_value(after.output_fractions.get(&item.id))?;
            self.carried[good] = net.clone().min(unfinished);
            self.made[good] += net - &self.carried[good];
        }
        Ok(())
    }

    /// The units of each good that the year made by cutting, with the part of the last unfinished unit.
    pub(crate) fn units(self) -> Vec<ExactRatio> {
        self.made
            .into_iter()
            .zip(self.carried)
            .map(|(made, carried)| (made + carried) / BigInt::from(1000))
            .collect()
    }
}
