//! Source evaluation, candidate keys and single-source choices.

use super::{
    BTreeMap, Big, BuildingState, BuildingType, DataError, ExactRatio, Fraction, HerdSwitch,
    JointProjection, LevelRecord, Method, Ordering, PlaceState, Rules, SignedFraction, Wanted,
    WantedBase, is_land, missing_data, output, own_output, projected_staffing_candidate,
    projected_staffing_nominal, switching_heads_for, value, wanted_without,
};

pub(super) fn add_quantities(total: &mut [Fraction], values: &[Fraction]) {
    for (total, value) in total.iter_mut().zip(values) {
        *total = total.add(value);
    }
}

pub(super) fn unpaid_value(
    rules: &Rules,
    record: &LevelRecord,
    prices: &[u64],
) -> Result<Fraction, DataError> {
    let mut total = Fraction::integer(0);
    for (good, account) in &record.unpaid_work {
        let index = rules
            .goods
            .iter()
            .position(|item| item.id == *good)
            .ok_or_else(|| missing_data(format!("goods.{good}"), "missing"))?;
        total = total.add(&Fraction::new(
            account.mul(&Big::new(u128::from(prices[index]))),
            Big::new(144_000),
        ));
    }
    Ok(total)
}

#[expect(
    clippy::too_many_arguments,
    reason = "The source valuation uses the frozen place and demand snapshot."
)]
pub(super) fn source_evaluation(
    rules: &Rules,
    place: &PlaceState,
    building_index: usize,
    building: &BuildingState,
    def: &BuildingType,
    sources: &[&LevelRecord],
    month: u8,
    quality: &crate::FarmlandQuality,
    prices: &[u64],
    base: &WantedBase,
    old_herd_made: &[Fraction],
    joint_before: Option<&JointProjection>,
) -> Result<(Wanted, Fraction, Fraction, Fraction, Option<SignedFraction>), DataError> {
    let mut own = old_herd_made.to_vec();
    if let Some(joint) = joint_before {
        add_quantities(&mut own, &joint.output);
    }
    let mut old = vec![Fraction::integer(0); rules.goods.len()];
    let mut unpaid = Fraction::integer(0);
    for source in sources {
        if source.paused {
            continue;
        }
        let method = &def.methods[source.method as usize];
        let mut source_output = output(
            rules,
            place,
            building,
            def,
            method,
            source.ground.as_deref(),
            source.paydays,
            month,
            quality,
            false,
            None,
            Some(source),
        )?;
        if let Some(joint) = joint_before {
            let index = building
                .level_records
                .iter()
                .position(|record| record.number == source.number)
                .ok_or_else(|| missing_data("look.upkeep".into(), "unknown source level"))?;
            for (amount, loss) in source_output
                .iter_mut()
                .zip(&joint.lost_ramped_by_level[index])
            {
                *amount = amount.saturating_sub(loss);
            }
        }
        add_quantities(&mut own, &source_output);
        add_quantities(
            &mut old,
            &output(
                rules,
                place,
                building,
                def,
                method,
                source.ground.as_deref(),
                source.paydays,
                month,
                quality,
                true,
                None,
                Some(source),
            )?,
        );
        unpaid = unpaid.add(&unpaid_value(rules, source, prices)?);
    }
    let others = base.burnt_elsewhere(building_index);
    let want = wanted_without(rules, base, &own).burning(&others);
    let old_value = value(rules, &old, &want, prices);
    let old_herd = value(rules, old_herd_made, &want, prices);
    let before_value = joint_before.map(|before| {
        // What a boiler burns, the place wants in heat besides (CK-809).
        let want = want.burning(&before.burnt_heat);
        let debit = before
            .debit
            .add(&value(rules, &before.lost_mature, &want, prices));
        SignedFraction::difference(&value(rules, &before.output, &want, prices), &debit)
            .add(&before.growth)
    });
    Ok((want, old_value, unpaid, old_herd, before_value))
}

// Both recipe work and upkeep follow record order; each retained level also
// carries its own maturity and scheduled annual upkeep.
type CandidateRecordKey = (
    u32,
    Option<String>,
    bool,
    u8,
    (u16, u16),
    Vec<(String, u64, u64, ExactRatio)>,
);

pub(super) type CandidateKey = (Vec<CandidateRecordKey>, usize, usize, Vec<Option<String>>);

pub(super) fn candidate_key(
    building: &BuildingState,
    _method_count: usize,
    sources: &[u32],
    target: usize,
    grounds: &[Option<String>],
) -> CandidateKey {
    let insertion = building
        .level_records
        .iter()
        .position(|record| sources.contains(&record.number))
        .unwrap_or(building.level_records.len());
    let records = building
        .level_records
        .iter()
        .filter(|record| !sources.contains(&record.number))
        .map(forecast_record_key)
        .collect();
    (records, target, insertion, grounds.to_vec())
}

fn forecast_record_key(record: &LevelRecord) -> CandidateRecordKey {
    (
        record.method,
        record.ground.clone(),
        record.paused,
        record.paydays,
        (record.ore_factor_pm, record.weight_pm),
        record
            .upkeep_year
            .iter()
            .map(|(class, year)| {
                (
                    class.clone(),
                    year.worker_days_micro,
                    year.scheduled_milli,
                    year.worker_days_fraction.clone(),
                )
            })
            .collect(),
    )
}

#[derive(Clone)]
pub(super) struct CandidateParts {
    pub(super) mature: Vec<Fraction>,
    pub(super) ramped: Vec<Fraction>,
    pub(super) herds: HerdSwitch,
    pub(super) pools: Vec<crate::JobPool>,
    pub(super) staffed: Vec<Fraction>,
    /// The same crew at the nominal days, which upkeep keeps (CK-459 §2.4).
    pub(super) nominal_staffed: Vec<Fraction>,
    pub(super) factor: Fraction,
}

#[expect(
    clippy::too_many_arguments,
    reason = "A candidate forecast uses the frozen place, target, and staffing snapshot."
)]
pub(super) fn candidate_parts(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    exact: &BuildingState,
    target: &Method,
    grounds: &[Option<String>],
    levels: &[u32],
    month: u8,
    quality: &crate::FarmlandQuality,
) -> Result<CandidateParts, DataError> {
    let mut mature = vec![Fraction::integer(0); rules.goods.len()];
    let mut ramped = mature.clone();
    for ground in grounds {
        add_quantities(
            &mut mature,
            &output(
                rules,
                place,
                building,
                def,
                target,
                ground.as_deref(),
                0,
                month,
                quality,
                true,
                Some(exact),
                None,
            )?,
        );
        add_quantities(
            &mut ramped,
            &output(
                rules,
                place,
                building,
                def,
                target,
                ground.as_deref(),
                if target.grows { 0 } else { 13 },
                month,
                quality,
                false,
                Some(exact),
                None,
            )?,
        );
    }
    let herds = switching_heads_for(
        rules,
        exact,
        def,
        levels,
        is_land(target),
        target
            .herding
            .as_deref()
            .map(|species| (species, grounds.len() as u64)),
    )?;
    let (pools, staffed, factor) =
        projected_staffing_candidate(rules, place, building, def, exact)?;
    let nominal_staffed = projected_staffing_nominal(rules, place, building, def, exact)?;
    Ok(CandidateParts {
        mature,
        ramped,
        herds,
        pools,
        staffed,
        nominal_staffed,
        factor,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "Source ranking needs the same frozen inputs as the look."
)]
pub(super) fn single_sources<'a>(
    rules: &Rules,
    place: &PlaceState,
    building_index: usize,
    building: &BuildingState,
    def: &BuildingType,
    eligible: &[&'a LevelRecord],
    month: u8,
    quality: &crate::FarmlandQuality,
    prices: &[u64],
    base: &WantedBase,
) -> Result<Vec<&'a LevelRecord>, DataError> {
    let mut groups = BTreeMap::<(u32, Option<String>, (u16, u16)), (&LevelRecord, Fraction)>::new();
    let others = base.burnt_elsewhere(building_index);
    for record in eligible {
        let own = own_output(rules, place, building, def, record, month, quality)?;
        let wanted = wanted_without(rules, base, &own).burning(&others);
        let old = if record.paused {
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
                true,
                None,
                Some(record),
            )?
        };
        let rank = value(rules, &old, &wanted, prices).add(&unpaid_value(rules, record, prices)?);
        let key = (
            record.method,
            record.ground.clone(),
            (record.ore_factor_pm, record.weight_pm),
        );
        match groups.entry(key) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert((record, rank));
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                let (old_record, old_rank) = entry.get();
                if rank
                    .cmp(old_rank)
                    .then_with(|| record.number.cmp(&old_record.number))
                    == Ordering::Less
                {
                    entry.insert((record, rank));
                }
            }
        }
    }
    let mut records = groups
        .into_values()
        .map(|(record, _)| record)
        .collect::<Vec<_>>();
    records.sort_by_key(|record| record.number);
    Ok(records)
}
