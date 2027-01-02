//! Building standing snapshot, decision rule, structural upkeep, and downsize removal order.

use super::valuation::zero;
use super::{
    BTreeMap, BigInt, BuildingState, BuildingType, DataError, Fraction, PlaceState, R, Rules,
    Wanted, WantedBase, earnings, round_half_away,
};

/// Sign tests for the exact numbers used here.
pub(super) trait Signs {
    fn is_neg(&self) -> bool;
    fn is_pos(&self) -> bool;
    fn is_nil(&self) -> bool;
}

impl Signs for R {
    fn is_neg(&self) -> bool {
        *self < zero()
    }
    fn is_pos(&self) -> bool {
        *self > zero()
    }
    fn is_nil(&self) -> bool {
        *self == zero()
    }
}

impl Signs for BigInt {
    fn is_neg(&self) -> bool {
        *self < BigInt::from(0)
    }
    fn is_pos(&self) -> bool {
        *self > BigInt::from(0)
    }
    fn is_nil(&self) -> bool {
        *self == BigInt::from(0)
    }
}

/// What one working record earns in a normal year.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecordFigure {
    /// The record's stable number.
    pub number: u32,
    /// Capacity units its method takes.
    pub size: u32,
    /// `Y_r` in whole milli-price units.
    pub earnings: BigInt,
    /// What the record makes and uses in physical units by good index, after the class picks: the quantities its figure values.
    pub made: BTreeMap<usize, R>,
    pub used: BTreeMap<usize, R>,
}

/// A building's earnings over a normal year as its levels stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Earnings {
    /// The working records' figures, in record order.
    pub figures: Vec<RecordFigure>,
    /// A year of structural upkeep for all the building's units.
    pub upkeep: BigInt,
    /// `E`: the working records' figures less `upkeep`.
    pub total: BigInt,
}

/// What a figure is worked from: one frozen place, price snapshot and demand snapshot.
pub(crate) struct Frame<'a> {
    pub rules: &'a Rules,
    pub place: &'a PlaceState,
    pub prices: &'a [u64],
    /// The place's remaining yearly wants with the building's whole contribution removed once.
    pub want: &'a Wanted,
    /// The look's first forecast month, where the normal year starts.
    pub month: u8,
    pub quality: &'a crate::FarmlandQuality,
    /// The owners' shares (CK-450 §2.2), for the paid share of each job.
    pub owners: &'a [u64],
    /// The pounds of salted meat that the building may make in the year, in each of its states (CK-835).
    pub salting: Option<&'a R>,
}

/// The demand snapshot of one look (CK-541 §3.0): the place's remaining yearly wants with this building's whole contribution removed
/// from the place's supply once, so each state's own output is capped once against wants that leave the building out.
///
/// # Errors
/// Returns a data error for an inconsistent building or rules.
pub(super) fn demand_snapshot(
    rules: &Rules,
    place: &PlaceState,
    base: &WantedBase,
    building_index: usize,
    month: u8,
    quality: &crate::FarmlandQuality,
    _prices: &[u64],
) -> Result<Wanted, DataError> {
    let building = &place.buildings[building_index];
    let def = crate::staffed_production::definition(rules, building)?;
    let mut own = vec![Fraction::integer(0); rules.goods.len()];
    for record in building
        .level_records
        .iter()
        .filter(|record| !record.paused)
    {
        let made = crate::switching::output(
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
        )?;
        crate::switching::add_quantities(&mut own, &made);
    }
    crate::switching::add_quantities(
        &mut own,
        &crate::wage_offers::herd_output(rules, place, building, def, &building.herds, None)?,
    );
    if let Some(joint) = &base.joint_by_building[building_index] {
        crate::switching::add_quantities(&mut own, &joint.output);
        for (total, loss) in own.iter_mut().zip(&joint.lost_ramped) {
            *total = total.saturating_sub(loss);
        }
    }
    Ok(crate::switching::wanted_without(
        rules,
        base,
        building_index,
        &own,
    ))
}

/// A building as it stands on a look day: the demand snapshot, its owners and its yearly figure (CK-541 §3.2).
pub(crate) struct Standing {
    pub(super) want: Wanted,
    pub(super) owners: Vec<u64>,
    salting: Option<R>,
    month: u8,
    pub(in super::super) earned: Earnings,
}

impl Standing {
    /// Work the building's figure from the look's price and demand snapshot.
    ///
    /// # Errors
    /// Returns a data error for an inconsistent building, rules or prices.
    pub(crate) fn new(
        rules: &Rules,
        place: &PlaceState,
        base: &WantedBase,
        building_index: usize,
        month: u8,
        quality: &crate::FarmlandQuality,
        prices: &[u64],
    ) -> Result<Self, DataError> {
        let rules = crate::to_order::judging(rules);
        // Ownership is resolved on a copy: planning changes no state.
        let mut scratch = place.clone();
        let owners = crate::resolve_owner_shares(&mut scratch, building_index)?;
        let want = demand_snapshot(rules, place, base, building_index, month, quality, prices)?;
        // Its boilers burn what the building can spare on the day of the look (CK-809).
        let year = place.supply_year.max(1);
        let asked = crate::fuel::after_homes::asked(rules, place, building_index, year, prices)?;
        let building = asked.as_ref().unwrap_or(&place.buildings[building_index]);
        let salting = base.salting_room(building_index);
        let earned = earnings(
            &Frame {
                rules,
                place,
                prices,
                want: &want,
                month,
                quality,
                owners: &owners,
                salting: salting.as_ref(),
            },
            building,
            &building.herds,
        )?;
        Ok(Self {
            want,
            owners,
            salting,
            month,
            earned,
        })
    }

    /// What the place still wants of `good` once the building's whole contribution is left out of its supply.
    #[cfg(test)]
    pub(crate) fn want_of(&self, good: usize) -> Fraction {
        self.want.goods[good].clone()
    }

    /// Whether the building earns below nothing as it stands (`E < 0`).
    pub(crate) fn loses(&self) -> bool {
        self.earned.total.is_neg()
    }

    /// `E*` over the candidates the look built: the highest earnings of any state they leave, none when it built none.
    ///
    /// # Errors
    /// Returns a data error for an inconsistent building, rules or prices.
    pub(crate) fn best_after(
        &self,
        rules: &Rules,
        place: &PlaceState,
        quality: &crate::FarmlandQuality,
        prices: &[u64],
        afters: &[crate::switching::AfterState],
    ) -> Result<Option<BigInt>, DataError> {
        let frame = Frame {
            rules: crate::to_order::judging(rules),
            place,
            prices,
            want: &self.want,
            month: self.month,
            quality,
            owners: &self.owners,
            salting: self.salting.as_ref(),
        };
        let mut best: Option<BigInt> = None;
        for after in afters {
            let value = earnings(&frame, &after.building, &after.heads)?.total;
            if best.as_ref().is_none_or(|old| value > *old) {
                best = Some(value);
            }
        }
        Ok(best)
    }

    /// The earnings (figures, upkeep and total) each candidate's own after-state leaves, in the order of the look's moves.
    ///
    /// # Errors
    /// Returns a data error for an inconsistent building, rules or prices.
    #[cfg(test)]
    pub(crate) fn after_values(
        &self,
        rules: &Rules,
        place: &PlaceState,
        quality: &crate::FarmlandQuality,
        prices: &[u64],
        afters: &[crate::switching::AfterState],
    ) -> Result<Vec<Earnings>, DataError> {
        let frame = Frame {
            rules: crate::to_order::judging(rules),
            place,
            prices,
            want: &self.want,
            month: self.month,
            quality,
            owners: &self.owners,
            salting: self.salting.as_ref(),
        };
        afters
            .iter()
            .map(|after| earnings(&frame, &after.building, &after.heads))
            .collect()
    }

    /// `E`, the building's earnings as it stands.
    #[cfg(test)]
    pub(crate) fn total(&self) -> BigInt {
        self.earned.total.clone()
    }

    /// The downsize this building plans (§3.4), if `E* < 0` too: `afters` is the state each candidate of its look leaves, and
    /// `E*` the best of their earnings, or `E` itself when the look built none (owner r299).
    ///
    /// # Errors
    /// Returns a data error for an inconsistent building, rules or prices.
    pub(crate) fn plan(
        &self,
        rules: &Rules,
        place: &PlaceState,
        building_index: usize,
        quality: &crate::FarmlandQuality,
        prices: &[u64],
        afters: &[crate::switching::AfterState],
    ) -> Result<Option<crate::PlannedMove>, DataError> {
        let best = self.best_after(rules, place, quality, prices, afters)?;
        if !plans_downsize(&self.earned.total, best.as_ref()) {
            return Ok(None);
        }
        let building = &place.buildings[building_index];
        let def = crate::staffed_production::definition(rules, building)?;
        Ok(Some(downsize_move(def, building, &self.earned.figures)))
    }
}

fn downsize_move(
    def: &BuildingType,
    building: &BuildingState,
    figures: &[RecordFigure],
) -> crate::PlannedMove {
    crate::PlannedMove {
        ore_claims: Vec::new(),
        records_version: building.records_version,
        sources: Vec::new(),
        target: 0,
        grounds: Vec::new(),
        feeders: Vec::new(),
        downsize: Some(removal_order(def, building, figures)),
    }
}

/// The downsize of a craft workshop whose counted year lost (CK-655). Its working levels share one method and are not valued
/// apart, so the highest-numbered goes first.
pub(crate) fn workshop_plan(def: &BuildingType, building: &BuildingState) -> crate::PlannedMove {
    let figures = building
        .level_records
        .iter()
        .filter(|record| !record.paused)
        .map(|record| RecordFigure {
            number: record.number,
            size: def.methods[record.method as usize].size_units,
            earnings: BigInt::from(0),
            made: BTreeMap::new(),
            used: BTreeMap::new(),
        })
        .collect::<Vec<_>>();
    downsize_move(def, building, &figures)
}

/// `U`: a year of CK-499 §2.2's monthly upkeep for all the building's units, each material class at its cheapest member per class
/// unit, as the accepted maintenance forecast prices it. A saved repair reserve is not upkeep.
///
/// # Errors
/// Returns a data error when the prices or building costs are missing.
pub(crate) fn structural_upkeep(
    rules: &Rules,
    def: &BuildingType,
    building: &BuildingState,
    prices: &[u64],
) -> Result<BigInt, DataError> {
    let mut bare = building.clone();
    bare.condition.repair_intent = None;
    let year =
        crate::building_condition::forecast_annual_maintenance_cost(rules, def, &bare, prices)?;
    Ok(round_half_away(&year))
}

/// CK-541 §3.4: a building plans a downsize only when it earns below nothing as it stands and could not do better after
/// any change its own look considers.
pub(crate) fn plans_downsize(standing: &BigInt, best_after: Option<&BigInt>) -> bool {
    if !standing.is_neg() {
        return false;
    }
    best_after.is_none_or(Signs::is_neg)
}

/// CK-541 §3.5: the units and records a downsize removes first, as record numbers. Unused units count first, then paused records,
/// highest-numbered first, then working records by lowest earnings per unit, ties highest-numbered. Levels that work to order have no
/// earnings to compare and go last (CK-877). The list stops once the unused units and the records listed reach the five units lost,
/// or all the units.
pub(crate) fn removal_order(
    def: &BuildingType,
    building: &BuildingState,
    figures: &[RecordFigure],
) -> Vec<u32> {
    let sizes = building
        .level_records
        .iter()
        .map(|record| def.methods[record.method as usize].size_units)
        .collect::<Vec<_>>();
    let used = sizes.iter().sum::<u32>();
    let unused = building.units.saturating_sub(used);
    let lost = building.units.min(5);
    let mut needed = lost.saturating_sub(unused);
    let mut paused = building
        .level_records
        .iter()
        .zip(&sizes)
        .filter(|(record, _)| record.paused && crate::to_order::judges(def, record))
        .map(|(record, size)| (record.number, *size))
        .collect::<Vec<_>>();
    paused.sort_by(|a, b| b.0.cmp(&a.0));
    let to_order = crate::to_order::levels(def, building);
    let mills = building.level_records.iter().zip(&sizes);
    let mut mills = mills
        .filter(|(record, _)| to_order.contains(&record.number))
        .map(|(record, size)| (record.number, *size))
        .collect::<Vec<_>>();
    mills.sort_by(|a, b| b.0.cmp(&a.0));
    let mut working = figures.to_vec();
    working.retain(|figure| !to_order.contains(&figure.number));
    working.sort_by(|a, b| {
        let left = &a.earnings * BigInt::from(b.size);
        let right = &b.earnings * BigInt::from(a.size);
        left.cmp(&right).then_with(|| b.number.cmp(&a.number))
    });
    let mut order = Vec::new();
    let working = working
        .into_iter()
        .map(|figure| (figure.number, figure.size));
    let ranked = paused.into_iter().chain(working).chain(mills);
    for (number, size) in ranked {
        if needed == 0 {
            break;
        }
        order.push(number);
        needed = needed.saturating_sub(size);
    }
    order
}
