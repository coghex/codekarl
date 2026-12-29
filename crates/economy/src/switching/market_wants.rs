//! Projected demand, own output and place-specific demand fixtures.

use super::{
    BTreeMap, Big, BuildingState, BuildingType, DataError, Fraction, JointProjection, LevelRecord,
    LookUpkeep, PlaceState, Rules, SignedFraction, add_quantities, amount,
    current_joint_projection, definition, herd_output, output,
};

pub(super) fn positive_difference(left: &SignedFraction, right: &SignedFraction) -> Fraction {
    let negated = SignedFraction::difference(&Fraction::integer(0), &right.magnitude);
    let negated = if right.negative {
        SignedFraction::difference(&right.magnitude, &Fraction::integer(0))
    } else {
        negated
    };
    let difference = left.add(&negated);
    if difference.negative {
        Fraction::integer(0)
    } else {
        difference.magnitude
    }
}

#[derive(Clone)]
pub(super) struct Wanted {
    pub(super) goods: Vec<Fraction>,
    pub(super) jobs: Vec<Fraction>,
    pub(super) heat: Fraction,
    /// The heat that others offer beyond what the place wants. None is wanted while there is any (CK-809).
    pub(super) heat_over: Fraction,
}

impl Wanted {
    /// The wants with the heat that work on spare fuel burns (CK-809).
    pub(super) fn burning(&self, heat: &Fraction) -> Self {
        let mut with = self.clone();
        // What others offer too much of comes first.
        let covered = heat.min(&self.heat_over);
        with.heat_over = self.heat_over.saturating_sub(&covered);
        with.heat = self.heat.add(&heat.saturating_sub(&covered));
        with
    }
}

/// What a place wants before anyone's output is counted, and the output of every level and herd it has.
pub(super) struct WantedBase {
    pub(super) goods: Vec<Fraction>,
    shortages: Vec<Fraction>,
    heat: Fraction,
    pub(super) produced: Vec<Fraction>,
    pub(super) joint_by_building: Vec<Option<JointProjection>>,
    pub(super) survival_reserves: Vec<Vec<u64>>,
}

impl WantedBase {
    /// The heat that work on spare fuel burns at the other buildings (CK-809).
    pub(super) fn burnt_elsewhere(&self, building_index: usize) -> Fraction {
        let others = self.joint_by_building.iter().enumerate();
        others
            .filter(|(index, _)| *index != building_index)
            .filter_map(|(_, joint)| joint.as_ref())
            .fold(Fraction::integer(0), |sum, joint| {
                sum.add(&joint.burnt_heat)
            })
    }
}

pub(super) fn wanted_base(
    rules: &Rules,
    place: &PlaceState,
    jobs: &BTreeMap<String, u64>,
    month: u8,
    quality: &crate::FarmlandQuality,
    year: u16,
    prices: &[u64],
) -> Result<WantedBase, DataError> {
    let zero = Fraction::integer(0);
    let mut goods = vec![zero.clone(); rules.goods.len()];
    let mut shortages = vec![zero.clone(); rules.goods.len()];
    let mut heat = zero.clone();
    for pop in &place.pops {
        heat = heat.add(&amount(
            &[crate::fuel::fuel_year_target(rules, place, pop)?],
            &[1000],
        ));
        let pop_orders = crate::projected_pop_orders(rules, pop)?;
        for (i, good) in rules.goods.iter().enumerate() {
            let order = Fraction::integer(pop_orders[i]);
            if good.category_supplied("fuel", 1) == 0 {
                goods[i] = goods[i].add(&order);
            } else {
                // A fuel ordered as a comfort is taken out of the place's output before the rest counts as heat (CK-729).
                shortages[i] = shortages[i].add(&order);
            }
        }
    }
    for (i, good) in rules.goods.iter().enumerate() {
        let job = Fraction::integer(u128::from(jobs.get(&good.id).copied().unwrap_or(0)));
        if good.category_supplied("fuel", 1) > 0 {
            shortages[i] = shortages[i].add(&job);
        } else {
            goods[i] = goods[i].add(&job);
        }
    }
    let mut produced = vec![zero; rules.goods.len()];
    let mut joint_by_building = Vec::with_capacity(place.buildings.len());
    let reserves = crate::no_building_fuel_reserves(rules, place, prices);
    for (building_index, building) in place.buildings.iter().enumerate() {
        // The look starts from this same projection, so it is asked for its spare fuel in the same way (CK-809).
        let asked = crate::fuel::after_homes::asked(rules, place, building_index, year, prices)?;
        let building = asked.as_ref().unwrap_or(building);
        let def = definition(rules, building)?;
        for record in building
            .level_records
            .iter()
            .filter(|record| !record.paused)
        {
            let method = &def.methods[record.method as usize];
            let made = output(
                rules,
                place,
                building,
                def,
                method,
                record.ground.as_deref(),
                record.paydays,
                month,
                quality,
                false,
                None,
                Some(record),
            )?;
            for (total, item) in produced.iter_mut().zip(made) {
                *total = total.add(&item);
            }
        }
        let herd = herd_output(rules, place, building, def, &building.herds, None)?;
        for (total, item) in produced.iter_mut().zip(herd) {
            *total = total.add(&item);
        }
        if building.level_records.iter().any(|record| !record.paused) {
            let upkeep = LookUpkeep {
                place,
                quality,
                reserved: &reserves[building_index],
            };
            let recipe =
                current_joint_projection(rules, building, def, year, month, prices, &upkeep)?;
            add_quantities(&mut produced, &recipe.output);
            for (total, loss) in produced.iter_mut().zip(&recipe.lost_ramped) {
                *total = total.saturating_sub(loss);
            }
            joint_by_building.push(Some(recipe));
        } else {
            joint_by_building.push(None);
        }
    }
    Ok(WantedBase {
        goods,
        shortages,
        heat,
        produced,
        joint_by_building,
        survival_reserves: reserves,
    })
}

/// What the place wants of each good, of each job's fuel and of heat once everyone's output but `own` (the output of the level
/// that is tried and of its building's herd) is counted.
pub(super) fn wanted_without(rules: &Rules, base: &WantedBase, own: &[Fraction]) -> Wanted {
    let mut goods = base.goods.clone();
    let mut shortages = base.shortages.clone();
    let mut offered = Fraction::integer(0);
    let produced: Vec<Fraction> = base
        .produced
        .iter()
        .zip(own)
        .map(|(total, mine)| total.saturating_sub(mine))
        .collect();
    for (i, good) in rules.goods.iter().enumerate() {
        let fuel = good.category_supplied("fuel", 1);
        if fuel > 0 {
            let used = produced[i].min(&shortages[i]);
            shortages[i] = shortages[i].saturating_sub(&used);
            let rest = produced[i].saturating_sub(&used);
            offered = offered.add(&rest.mul(&Fraction::ratio(fuel, 1000)));
        } else {
            goods[i] = goods[i].saturating_sub(&produced[i]);
        }
    }
    Wanted {
        goods,
        jobs: shortages,
        heat: base.heat.saturating_sub(&offered),
        heat_over: offered.saturating_sub(&base.heat),
    }
}

/// The output of one level and of its building's herd, which the want leaves out when that level is tried.
pub(super) fn own_output(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    record: &LevelRecord,
    month: u8,
    quality: &crate::FarmlandQuality,
) -> Result<Vec<Fraction>, DataError> {
    let mut own = if record.paused {
        vec![Fraction::integer(0); rules.goods.len()]
    } else {
        output(
            rules,
            place,
            building,
            def,
            &def.methods[record.method as usize],
            record.ground.as_deref(),
            record.paydays,
            month,
            quality,
            false,
            None,
            Some(record),
        )?
    };
    for (total, item) in own.iter_mut().zip(herd_output(
        rules,
        place,
        building,
        def,
        &building.herds,
        None,
    )?) {
        *total = total.add(&item);
    }
    Ok(own)
}

#[cfg(test)]
pub(super) fn wanted(
    rules: &Rules,
    place: &PlaceState,
    jobs: &BTreeMap<String, u64>,
    excluded: usize,
    level: u32,
    month: u8,
    quality: &crate::FarmlandQuality,
) -> Result<Wanted, DataError> {
    let base = wanted_base(rules, place, jobs, month, quality, 1, &place.prices_milli)?;
    let mut own = vec![Fraction::integer(0); rules.goods.len()];
    if let Some(building) = place.buildings.get(excluded) {
        let def = definition(rules, building)?;
        if let Some(record) = building.level_records.iter().find(|r| r.number == level) {
            own = own_output(rules, place, building, def, record, month, quality)?;
        } else {
            // A level that is not there takes only its building's herd with it.
            for (total, item) in own.iter_mut().zip(herd_output(
                rules,
                place,
                building,
                def,
                &building.herds,
                None,
            )?) {
                *total = total.add(&item);
            }
        }
        if let Some(joint) = &base.joint_by_building[excluded] {
            add_quantities(&mut own, &joint.output);
            if let Some(index) = building
                .level_records
                .iter()
                .position(|record| record.number == level)
            {
                for (amount, loss) in own.iter_mut().zip(&joint.lost_ramped_by_level[index]) {
                    *amount = amount.saturating_sub(loss);
                }
            }
        }
    }
    Ok(wanted_without(rules, &base, &own))
}

pub(super) fn value(
    rules: &Rules,
    quantities: &[Fraction],
    want: &Wanted,
    prices: &[u64],
) -> Fraction {
    let mut total = Fraction::integer(0);
    let mut heat = want.heat.clone();
    for (i, good) in rules.goods.iter().enumerate() {
        if quantities[i].numerator == Big::default() {
            continue;
        }
        let mut count;
        let fuel = good.category_supplied("fuel", 1);
        if fuel > 0 {
            let job = quantities[i].min(&want.jobs[i]);
            let rest = quantities[i].saturating_sub(&job);
            let supply = Fraction::ratio(fuel, 1000);
            let for_heat = rest.min(&heat.div(&supply));
            heat = heat.saturating_sub(&for_heat.mul(&supply));
            count = job.add(&for_heat);
        } else {
            count = quantities[i].min(&want.goods[i]);
        }
        count = count.mul(&Fraction::integer(u128::from(prices[i])));
        total = total.add(&count);
    }
    total
}

/// Place wants a test fixes, by place id and then good id, in whole units a year, for that place's scheduled look. Only a test
/// build or the `test-fixtures` feature (a dev-dependency route) has it. It is keyed by the place's own id, so a look reads it
/// only for the one place its test named, on whichever thread it runs (the daily step plans on the rayon pool), and a parallel
/// look of any other place sees nothing.
#[cfg(any(test, feature = "test-fixtures"))]
static FIXED_WANTS: std::sync::Mutex<BTreeMap<String, BTreeMap<String, u64>>> =
    std::sync::Mutex::new(BTreeMap::new());

/// The wants a test has fixed for one place, until it drops this guard (CK-541 §5): that place's scheduled look adds them to
/// the place's own.
#[cfg(any(test, feature = "test-fixtures"))]
pub struct FixedPlaceWants {
    place: String,
}

/// Fixes the wants the scheduled look of the place with this id sees, until the guard is dropped. The id must be the test's own:
/// fixing a place that is already fixed panics, so two tests cannot share one.
///
/// # Panics
/// If wants are already fixed for this place id.
#[cfg(any(test, feature = "test-fixtures"))]
#[must_use]
pub fn fix_place_wants(place_id: &str, wants: BTreeMap<String, u64>) -> FixedPlaceWants {
    let previous = FIXED_WANTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(place_id.to_owned(), wants);
    assert!(
        previous.is_none(),
        "wants are already fixed for place {place_id}"
    );
    FixedPlaceWants {
        place: place_id.to_owned(),
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
impl Drop for FixedPlaceWants {
    fn drop(&mut self) {
        FIXED_WANTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.place);
    }
}

/// The wants the scheduled look of this place adds to its own: none in the game; a test may fix some for its own place (CK-541
/// §5, fixed place wants).
pub(super) fn fixed_place_wants(place_id: &str) -> BTreeMap<String, u64> {
    #[cfg(any(test, feature = "test-fixtures"))]
    {
        FIXED_WANTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(place_id)
            .cloned()
            .unwrap_or_default()
    }
    #[cfg(not(any(test, feature = "test-fixtures")))]
    {
        let _ = place_id;
        BTreeMap::new()
    }
}
