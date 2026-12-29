//! Projected demand, own output and place-specific demand fixtures.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, Eaters, Fraction, FreshWants,
    JointProjection, LevelRecord, LookUpkeep, PlaceState, Rules, SignedFraction, WorkWants,
    add_quantities, amount, current_joint_projection, definition, goods_at_hand, herd_output,
    household_wants, output, work_wants,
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
    /// What work wants of each class but fuel, in class units.
    pub(super) classes: BTreeMap<String, Fraction>,
    /// What the households can still eat of fresh food in each month. Such food has no order in `goods`.
    pub(super) fresh: FreshWants,
}

/// How much of a quantity of one good counts against the wants.
#[derive(Clone, Default)]
pub(super) struct Counted {
    pub(super) units: Fraction,
    /// The part of it that fills the good's own want.
    pub(super) own: Fraction,
    /// The kcal of it that the households eat fresh in each month.
    pub(super) eaten: [Fraction; 12],
}

/// The wants that several goods fill, while the goods are counted one after another.
struct SharedWants {
    heat: Fraction,
    classes: BTreeMap<String, Fraction>,
    fresh: FreshWants,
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

    fn shared(&self) -> SharedWants {
        SharedWants {
            heat: self.heat.clone(),
            classes: self.classes.clone(),
            fresh: self.fresh.clone(),
        }
    }

    /// How much of `quantity` of a good counts: first what is eaten fresh, then the good's own want (a fuel's is a comfort or a job), then heat for a fuel, then the classes the good supplies, in id order.
    fn count(
        &self,
        rules: &Rules,
        good: usize,
        quantity: &Fraction,
        shared: &mut SharedWants,
    ) -> Counted {
        let item = &rules.goods[good];
        let fuel = item.category_supplied("fuel", 1);
        let (fresh, eaten) = shared.fresh.eat(good, quantity);
        let mut rest = quantity.saturating_sub(&fresh);
        let own = rest.min(if fuel > 0 {
            &self.jobs[good]
        } else {
            &self.goods[good]
        });
        rest = rest.saturating_sub(&own);
        let mut counted = fresh.add(&own);
        let mut fill = |want: &mut Fraction, supplied: u128| {
            if supplied == 0 || !rest.positive() || !want.positive() {
                return;
            }
            let supply = Fraction::ratio(supplied, 1000);
            let taken = rest.min(&want.div(&supply));
            *want = want.saturating_sub(&taken.mul(&supply));
            rest = rest.saturating_sub(&taken);
            counted = counted.add(&taken);
        };
        fill(&mut shared.heat, fuel);
        for (class, want) in &mut shared.classes {
            fill(want, item.category_supplied(class, 1));
        }
        Counted {
            units: counted,
            own,
            eaten,
        }
    }

    /// What is left of each good that is made once it has filled these wants.
    pub(super) fn unwanted(&self, rules: &Rules, made: &[Fraction]) -> Vec<Fraction> {
        made.iter()
            .zip(self.counted(rules, made))
            .map(|(quantity, counted)| quantity.saturating_sub(&counted.units))
            .collect()
    }

    /// How much counts of each good that is made, one after another in data order.
    pub(super) fn counted(&self, rules: &Rules, made: &[Fraction]) -> Vec<Counted> {
        let mut shared = self.shared();
        made.iter()
            .enumerate()
            .map(|(good, quantity)| {
                if quantity.positive() {
                    self.count(rules, good, quantity, &mut shared)
                } else {
                    Counted::default()
                }
            })
            .collect()
    }

    /// Take what `made` fills off the wants.
    pub(super) fn less(mut self, rules: &Rules, made: &[Fraction]) -> Self {
        let mut shared = self.shared();
        for (good, quantity) in made.iter().enumerate() {
            if !quantity.positive() {
                continue;
            }
            let Counted { units, own, .. } = self.count(rules, good, quantity, &mut shared);
            let fuel = rules.goods[good].category_supplied("fuel", 1);
            let over = quantity.saturating_sub(&units);
            if fuel > 0 && over.positive() {
                let heat = over.mul(&Fraction::ratio(fuel, 1000));
                self.heat_over = self.heat_over.add(&heat);
            }
            let want = if fuel > 0 {
                &mut self.jobs[good]
            } else {
                &mut self.goods[good]
            };
            *want = want.saturating_sub(&own);
        }
        self.heat = shared.heat;
        self.classes = shared.classes;
        self.fresh = shared.fresh;
        self
    }

    /// The wants once the judged building's own `kept` output is taken off, when its forecast `year` takes goods from its store
    /// and burns spare fuel (CK-809). What it uses is a want of that good, or of heat for a fuel, and its own output serves it
    /// before the place's other wants. The second figure is the worth of the kept output that only the building's own use counts.
    pub(super) fn after_own_use(
        &self,
        rules: &Rules,
        kept: &[Fraction],
        year: Option<&JointProjection>,
        prices: &[u64],
    ) -> (Self, Fraction) {
        let uses = |year: &&JointProjection| {
            year.burnt_heat.positive() || year.used.iter().any(|&n| n > 0)
        };
        let Some(year) = year.filter(uses) else {
            return (self.clone().less(rules, kept), Fraction::integer(0));
        };
        let mut with_use = self.burning(&year.burnt_heat);
        for ((index, good), units) in rules.goods.iter().enumerate().zip(&year.used) {
            if *units == 0 {
                continue;
            }
            let units = u128::from(*units);
            let fuel = good.category_supplied("fuel", units);
            if fuel > 0 {
                with_use.heat = with_use.heat.add(&Fraction::ratio(fuel, 1000));
            } else {
                with_use.goods[index] = with_use.goods[index].add(&Fraction::integer(units));
            }
        }
        let served =
            value(rules, kept, &with_use, prices).saturating_sub(&value(rules, kept, self, prices));
        (with_use.less(rules, kept), served)
    }
}

/// What a place wants before anyone's output is counted, and the output of every level and herd it has.
pub(super) struct WantedBase {
    /// The households' orders and the jobs' wants. What work uses is held for each building in `work_by_building`.
    pub(super) goods: Vec<Fraction>,
    shortages: Vec<Fraction>,
    heat: Fraction,
    fresh: FreshWants,
    pub(super) produced: Vec<Fraction>,
    /// The yearly output of each building's levels by themselves, as they stand.
    pub(super) levels_by_building: Vec<Vec<Fraction>>,
    pub(super) joint_by_building: Vec<Option<JointProjection>>,
    pub(super) work_by_building: Vec<WorkWants>,
    pub(super) survival_reserves: Vec<Vec<u64>>,
    pub(super) eaters: Eaters,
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

#[expect(
    clippy::too_many_arguments,
    reason = "The wants rest on the place, its ground, its day and its sky."
)]
pub(super) fn wanted_base(
    rules: &Rules,
    place: &PlaceState,
    jobs: &BTreeMap<String, u64>,
    month: u8,
    quality: &crate::FarmlandQuality,
    year: u16,
    prices: &[u64],
    latitude_e4: Option<i32>,
) -> Result<WantedBase, DataError> {
    let zero = Fraction::integer(0);
    let mut goods = vec![zero.clone(); rules.goods.len()];
    let mut shortages = vec![zero.clone(); rules.goods.len()];
    let mut heat = zero.clone();
    for pop in &place.pops {
        let target = crate::fuel::fuel_year_target(rules, place, pop)?;
        heat = heat.add(&amount(&[target], &[1000]));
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
    let mut levels_by_building = Vec::with_capacity(place.buildings.len());
    let mut joint_by_building = Vec::with_capacity(place.buildings.len());
    let mut work_by_building = Vec::with_capacity(place.buildings.len());
    let reserves = crate::no_building_fuel_reserves(rules, place, prices);
    for (building_index, building) in place.buildings.iter().enumerate() {
        // The look starts from this same projection, so it is asked for its spare fuel in the same way (CK-809).
        let asked = crate::fuel::after_homes::asked(rules, place, building_index, year, prices)?;
        let building = asked.as_ref().unwrap_or(building);
        let def = definition(rules, building)?;
        let mut by_levels = vec![Fraction::integer(0); rules.goods.len()];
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
            add_quantities(&mut by_levels, &made);
        }
        let herd = herd_output(rules, place, building, def, &building.herds, None)?;
        add_quantities(&mut produced, &herd);
        let standing = if building.level_records.iter().any(|record| !record.paused) {
            let upkeep = LookUpkeep {
                place,
                quality,
                reserved: &reserves[building_index],
                spare: &[],
            };
            let recipe =
                current_joint_projection(rules, building, def, year, month, prices, &upkeep)?;
            add_quantities(&mut produced, &recipe.output);
            for (total, loss) in by_levels.iter_mut().zip(&recipe.lost_ramped) {
                *total = total.saturating_sub(loss);
            }
            Some(recipe)
        } else {
            None
        };
        add_quantities(&mut produced, &by_levels);
        let at_hand = goods_at_hand(
            rules,
            building,
            &reserves[building_index],
            &by_levels,
            standing.as_ref(),
        )?;
        work_by_building.push(work_wants(rules, building, def, year, &at_hand)?);
        levels_by_building.push(by_levels);
        joint_by_building.push(standing);
    }
    let (orders, fresh) = household_wants(rules, place, &produced, latitude_e4)?;
    for ((index, good), order) in rules.goods.iter().enumerate().zip(orders) {
        // A fuel ordered as a comfort is taken out of the place's output before the rest counts as heat (CK-729).
        let into = if good.category_supplied("fuel", 1) == 0 {
            &mut goods[index]
        } else {
            &mut shortages[index]
        };
        *into = into.add(&Fraction::integer(order));
    }
    Ok(WantedBase {
        goods,
        shortages,
        heat,
        fresh,
        produced,
        levels_by_building,
        joint_by_building,
        work_by_building,
        survival_reserves: reserves,
        eaters: Eaters::new(rules, place)?,
    })
}

/// What the households, the jobs and the work of every building but the judged one want, before anyone's output is counted. The
/// fuel that the others burn because the homes can spare it is wanted as heat (CK-809).
pub(super) fn wants_of_others(rules: &Rules, base: &WantedBase, building_index: usize) -> Wanted {
    let mut want = Wanted {
        goods: base.goods.clone(),
        jobs: base.shortages.clone(),
        heat: base.heat.add(&base.burnt_elsewhere(building_index)),
        heat_over: Fraction::integer(0),
        classes: BTreeMap::new(),
        fresh: base.fresh.clone(),
    };
    for (index, work) in base.work_by_building.iter().enumerate() {
        if index == building_index {
            continue;
        }
        for (good, amount) in &work.goods {
            let into = if rules.goods[*good].category_supplied("fuel", 1) > 0 {
                &mut want.jobs[*good]
            } else {
                &mut want.goods[*good]
            };
            *into = into.add(amount);
        }
        want.heat = want.heat.add(&work.heat);
        for (class, amount) in &work.classes {
            let into = want.classes.entry(class.clone()).or_default();
            *into = into.add(amount);
        }
    }
    want
}

/// What the place wants of each good, of each job's fuel, of heat and of the classes its work uses, once everyone's output but
/// `own` (the output of the level that is tried and of its building's herd) is counted. The work of the building at
/// `building_index`, the one that is judged, is left out: what it uses is for its own forecast to say.
pub(super) fn wanted_without(
    rules: &Rules,
    base: &WantedBase,
    building_index: usize,
    own: &[Fraction],
) -> Wanted {
    let produced: Vec<Fraction> = base
        .produced
        .iter()
        .zip(own)
        .map(|(total, mine)| total.saturating_sub(mine))
        .collect();
    wants_of_others(rules, base, building_index).less(rules, &produced)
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
    let base = wanted_base(
        rules,
        place,
        jobs,
        month,
        quality,
        1,
        &place.prices_milli,
        None,
    )?;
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
    Ok(wanted_without(rules, &base, excluded, &own))
}

/// The units of each good of `quantities` that are paid for: what counts against the wants, or if that is more, the part of it
/// that comes from cutting carcasses. The units that are cut meet the orders first, so no unit counts twice (CK-783).
pub(super) fn paid_units(
    rules: &Rules,
    quantities: &[Fraction],
    cut: &[Fraction],
    want: &Wanted,
) -> Vec<Fraction> {
    want.counted(rules, quantities)
        .into_iter()
        .zip(quantities)
        .zip(cut)
        .map(|((counted, made), cut)| more_of(counted.units, cut.min(made)))
        .collect()
}

/// The greater of two quantities.
pub(super) fn more_of(a: Fraction, b: Fraction) -> Fraction {
    if b.cmp(&a) == std::cmp::Ordering::Greater {
        b
    } else {
        a
    }
}

/// The worth of `quantities` against the wants, of which the part that is `cut` from carcasses is worth its price in any case.
pub(super) fn value_with_cuts(
    rules: &Rules,
    quantities: &[Fraction],
    cut: &[Fraction],
    want: &Wanted,
    prices: &[u64],
) -> Fraction {
    paid_units(rules, quantities, cut, want)
        .iter()
        .zip(prices)
        .fold(Fraction::integer(0), |total, (units, price)| {
            total.add(&units.mul(&Fraction::integer(u128::from(*price))))
        })
}

/// What each good of `quantities` is worth against the wants, good by good in data order.
pub(super) fn value_by_good(
    rules: &Rules,
    quantities: &[Fraction],
    want: &Wanted,
    prices: &[u64],
) -> Vec<Fraction> {
    want.counted(rules, quantities)
        .iter()
        .zip(prices)
        .map(|(counted, price)| counted.units.mul(&Fraction::integer(u128::from(*price))))
        .collect()
}

pub(super) fn value(
    rules: &Rules,
    quantities: &[Fraction],
    want: &Wanted,
    prices: &[u64],
) -> Fraction {
    value_by_good(rules, quantities, want, prices)
        .iter()
        .fold(Fraction::integer(0), |total, worth| total.add(worth))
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
