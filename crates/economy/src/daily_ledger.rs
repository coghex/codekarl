//! Per-place daily stock boundaries and named reconciliation entries.

use std::collections::BTreeMap;

/// The specified order of daily economy stock phases.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    /// Spoilage, before other phases.
    Spoilage,
    /// First-of-month closing payday and herd step.
    Payday,
    /// Morning raw output and upkeep.
    Raw,
    /// Waiting-job collections and noon exchange.
    Market,
    /// Recipe processing, containers and routing.
    Processing,
    /// Contract payments and settlement.
    Contracts,
    /// Noon job starts, fuel, clothing and fulfilled needs.
    Consumption,
    /// First-of-month rent, movement and fees.
    Monthly,
    /// Daily demography and estate effects.
    Demography,
    /// Reconciled hourly transfers after noon and before the evening meal.
    Intervening,
    /// The independent evening meal transaction.
    Supper,
    /// The keeping recipes, worked on what the homes' shares of the meal left, and committed with it (CK-792).
    Keeping,
    /// The meal's second helpings, after the keeping recipes, and the lords' winter meals at their clients' (CK-793).
    Helpings,
}

/// Named stock changes bounded by one phase's opening and closing snapshots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// Position in the daily sequence.
    pub phase: Phase,
    /// Whole held goods before the phase, in rules order.
    pub opening: Vec<u64>,
    /// Whole units entering held stock, by reason and good.
    pub entered: BTreeMap<String, Vec<u64>>,
    /// Whole units leaving held stock, by reason and good.
    pub left: BTreeMap<String, Vec<u64>>,
    /// Whole held goods after the phase, in rules order.
    pub closing: Vec<u64>,
}

/// A waiting job's collection is a one-way transfer from held stock to job
/// inventory. No other operation is included in this boundary.
#[must_use]
pub fn waiting_collection(opening: Vec<u64>, closing: Vec<u64>) -> Option<Segment> {
    if opening.len() != closing.len() {
        return None;
    }
    let collected = opening
        .iter()
        .zip(&closing)
        .map(|(before, after)| before.checked_sub(*after))
        .collect::<Option<Vec<_>>>()?;
    let segment = Segment {
        phase: Phase::Market,
        opening,
        closing,
        entered: BTreeMap::new(),
        left: BTreeMap::from([("waiting-job collections".into(), collected)]),
    };
    segment.reconciles().then_some(segment)
}

/// A phase component known to leave the place's held-goods total unchanged.
#[must_use]
pub fn unchanged(phase: Phase, opening: Vec<u64>, closing: Vec<u64>) -> Option<Segment> {
    if opening != closing {
        return None;
    }
    Some(Segment {
        phase,
        opening,
        closing,
        entered: BTreeMap::new(),
        left: BTreeMap::new(),
    })
}

/// Reconcile the whole goods opened for repair and structural upkeep in payday.
/// Other changes, such as collapse output, are separate consecutive components.
#[must_use]
pub fn payday_maintenance(
    opening: Vec<u64>,
    closing: Vec<u64>,
    repair: Vec<u64>,
    upkeep: Vec<u64>,
) -> Option<Segment> {
    if upkeep.len() != opening.len() {
        return None;
    }
    let mut left = BTreeMap::from([("repair materials and tools".into(), repair)]);
    if upkeep.iter().any(|&amount| amount != 0) {
        left.insert("structural upkeep materials and tools".into(), upkeep);
    }
    let segment = Segment {
        phase: Phase::Payday,
        opening,
        closing,
        entered: BTreeMap::new(),
        left,
    };
    segment.reconciles().then_some(segment)
}

/// Monthly maintenance and collapse contributions after the closing payday.
/// Returns `None` when the named stock entries do not reconcile.
#[must_use]
pub fn payday_structural(
    opening: Vec<u64>,
    closing: Vec<u64>,
    repair: Vec<u64>,
    upkeep: Vec<u64>,
    produced: Vec<u64>,
    lost: Vec<u64>,
) -> Option<Segment> {
    let segment = Segment {
        phase: Phase::Payday,
        opening,
        closing,
        entered: BTreeMap::from([("collapse output".into(), produced)]),
        left: BTreeMap::from([
            ("repair materials and tools".into(), repair),
            ("structural upkeep materials and tools".into(), upkeep),
            ("collapse overflow".into(), lost),
        ]),
    };
    segment.reconciles().then_some(segment)
}

impl Segment {
    /// Join consecutive contributions to one phase, preserving each named
    /// entry and refusing gaps, mismatched phases or arithmetic overflow.
    #[must_use]
    pub fn joined(&self, next: &Self) -> Option<Self> {
        if self.phase != next.phase
            || self.closing != next.opening
            || !self.reconciles()
            || !next.reconciles()
        {
            return None;
        }
        let mut result = self.clone();
        for (source, target) in [
            (&next.entered, &mut result.entered),
            (&next.left, &mut result.left),
        ] {
            for (name, values) in source {
                let slot = target
                    .entry(name.clone())
                    .or_insert_with(|| vec![0; values.len()]);
                if slot.len() != values.len() {
                    return None;
                }
                for (total, amount) in slot.iter_mut().zip(values) {
                    *total = total.checked_add(*amount)?;
                }
            }
        }
        result.closing.clone_from(&next.closing);
        result.reconciles().then_some(result)
    }

    /// Check dimensions and every per-good conservation equation.
    #[must_use]
    pub fn reconciles(&self) -> bool {
        let count = self.opening.len();
        if self.closing.len() != count
            || self
                .entered
                .iter()
                .chain(&self.left)
                .any(|(name, values)| name.is_empty() || values.len() != count)
        {
            return false;
        }
        (0..count).all(|good| {
            let incoming = self
                .entered
                .values()
                .try_fold(u128::from(self.opening[good]), |sum, row| {
                    sum.checked_add(u128::from(row[good]))
                });
            let outgoing = self
                .left
                .values()
                .try_fold(u128::from(self.closing[good]), |sum, row| {
                    sum.checked_add(u128::from(row[good]))
                });
            incoming.is_some() && incoming == outgoing
        })
    }
}

/// Turn a raw or processing production result into its named stock boundary.
/// Returns `None` if the supplied production entries do not reconcile.
#[must_use]
pub fn production_segment(phase: Phase, ledger: &crate::PlaceProductionLedger) -> Option<Segment> {
    if !matches!(phase, Phase::Raw | Phase::Processing | Phase::Keeping) {
        return None;
    }
    let mut segment = Segment {
        phase,
        opening: ledger.stock_before.clone(),
        entered: BTreeMap::from([("production".into(), ledger.produced.clone())]),
        left: BTreeMap::from([
            ("inputs opened".into(), ledger.recipe_inputs_opened.clone()),
            ("overflow lost".into(), ledger.lost.clone()),
        ]),
        closing: ledger.stock_after.clone(),
    };
    if ledger.feed_opened.iter().any(|&amount| amount != 0) {
        segment
            .left
            .insert("animal feed".into(), ledger.feed_opened.clone());
    }
    segment.reconciles().then_some(segment)
}

/// The closing payday's clip, wage allocations and losses at the place boundary.
#[must_use]
pub fn payday_segment(ledger: &crate::PlaceProductionLedger) -> Option<Segment> {
    if ledger
        .recipe_inputs_opened
        .iter()
        .any(|amount| *amount != 0)
    {
        return None;
    }
    let mut segment = Segment {
        phase: Phase::Payday,
        opening: ledger.stock_before.clone(),
        entered: BTreeMap::from([
            ("closing-month clip".into(), ledger.produced.clone()),
            ("wages routed".into(), ledger.payday_wages.clone()),
            (
                "keeper payments routed".into(),
                ledger.payday_keeper_routed.clone(),
            ),
        ]),
        left: BTreeMap::from([
            ("wages allocated".into(), ledger.payday_wages.clone()),
            (
                "keeper payments paid".into(),
                ledger.payday_keeper_paid.clone(),
            ),
            ("payday overflow and insolvency".into(), ledger.lost.clone()),
        ]),
        closing: ledger.stock_after.clone(),
    };
    if ledger.boat_wear.iter().any(|&amount| amount != 0) {
        segment
            .left
            .insert("boat wear".into(), ledger.boat_wear.clone());
    }
    segment.reconciles().then_some(segment)
}

/// All stock boundaries for one place and one day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Day {
    /// Opening held stock before the first phase.
    pub opening: Vec<u64>,
    /// Closing held stock after demography.
    pub closing: Vec<u64>,
    /// Reconciled phases in execution order.
    pub segments: Vec<Segment>,
    /// Per-holding losses in the spoilage phase, in each holding's units.
    pub spoilage: Vec<SpoilageEntry>,
}

/// The holding whose stock was lost in the daily spoilage phase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpoilageHolding {
    /// A whole-unit measured store or account.
    Store(crate::spoilage::StoreHolding),
    /// A population's opened-food pantry, measured in kcal.
    PopPantry(usize),
    /// A building's input pantry, measured in milli-units.
    BuildingPantry(usize),
    /// A storehouse's unpaid whole-unit fees.
    FeePending(usize),
    /// A waiting job's whole-unit stockpile.
    Job(u64),
    /// A travelling expedition's whole-unit cargo.
    Cargo(u64),
    /// A caravan's live purchased goods while it stays at market.
    PurchasedCargo(u64),
    /// A travelling expedition's whole-unit supplies.
    Supplies(u64),
    /// A travelling expedition's opened food, measured in kcal.
    ExpeditionPantry(u64),
}

/// One good's spoilage in one holding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpoilageEntry {
    /// The affected holding and its units.
    pub holding: SpoilageHolding,
    /// The good's index in the rules.
    pub good: u32,
    /// Whole units lost in that holding's units.
    pub amount: u64,
    /// A building pantry's final fractional milli-unit, when it also spoiled.
    pub fraction: Option<crate::RecipeFraction>,
}

impl Day {
    /// Validate each phase, the joined boundaries and the required day sequence.
    #[must_use]
    pub fn reconciles(&self, first_of_month: bool) -> bool {
        let mut measured_spoilage = vec![0_u64; self.opening.len()];
        for entry in &self.spoilage {
            let Ok(good) = usize::try_from(entry.good) else {
                return false;
            };
            if good >= measured_spoilage.len()
                || (entry.fraction.is_some()
                    && !matches!(&entry.holding, SpoilageHolding::BuildingPantry(_)))
                || (entry.amount == 0 && entry.fraction.is_none())
            {
                return false;
            }
            if matches!(&entry.holding, SpoilageHolding::Store(_)) {
                let Some(total) = measured_spoilage[good].checked_add(entry.amount) else {
                    return false;
                };
                measured_spoilage[good] = total;
            }
        }
        if let Some(first) = self
            .segments
            .first()
            .filter(|segment| segment.phase == Phase::Spoilage)
        {
            if first
                .left
                .get("spoiled")
                .is_some_and(|total| total != &measured_spoilage)
                || (!first.left.contains_key("spoiled")
                    && measured_spoilage.iter().any(|&value| value != 0))
            {
                return false;
            }
        } else if !self.spoilage.is_empty() {
            return false;
        }
        let phases = self
            .segments
            .iter()
            .map(|segment| segment.phase)
            .collect::<Vec<_>>();
        let mut expected = Vec::new();
        if phases.first() == Some(&Phase::Spoilage) {
            expected.push(Phase::Spoilage);
        }
        if first_of_month {
            expected.push(Phase::Payday);
        }
        expected.extend([
            Phase::Raw,
            Phase::Market,
            Phase::Processing,
            Phase::Contracts,
            Phase::Consumption,
        ]);
        if first_of_month {
            expected.push(Phase::Monthly);
        }
        expected.push(Phase::Demography);
        if phases != expected || self.segments.iter().any(|segment| !segment.reconciles()) {
            return false;
        }
        let mut prior = &self.opening;
        for segment in &self.segments {
            if &segment.opening != prior {
                return false;
            }
            prior = &segment.closing;
        }
        prior == &self.closing
    }
}

/// Assemble a day only once every required phase is present.
pub(crate) fn finish_day(
    ledger: &mut crate::ProductionLedger,
    segments: Vec<Vec<Segment>>,
    spoilage: Vec<Vec<SpoilageEntry>>,
    first_of_month: bool,
) -> Result<(), crate::DataError> {
    let fail = || {
        crate::missing_data(
            "ledger.day".into(),
            "daily phase boundaries do not reconcile",
        )
    };
    if ledger.places.len() != segments.len() || ledger.places.len() != spoilage.len() {
        return Err(fail());
    }
    for ((place, rows), spoilage) in ledger.places.iter_mut().zip(segments).zip(spoilage) {
        let opening = rows.first().ok_or_else(fail)?.opening.clone();
        let closing = rows.last().ok_or_else(fail)?.closing.clone();
        let day = Day {
            opening,
            closing,
            segments: rows,
            spoilage,
        };
        if !day.reconciles(first_of_month) {
            return Err(fail());
        }
        place.daily = Some(day);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ck499_payday_maintenance_names_each_debit_and_reconciles() {
        let segment = payday_maintenance(vec![10, 3], vec![7, 1], vec![2, 0], vec![1, 2]).unwrap();
        assert_eq!(segment.left["repair materials and tools"], [2, 0]);
        assert_eq!(
            segment.left["structural upkeep materials and tools"],
            [1, 2]
        );
        assert!(segment.reconciles());
        assert!(payday_maintenance(vec![10, 3], vec![8, 1], vec![2, 0], vec![1, 2]).is_none());
        assert!(payday_maintenance(vec![10], vec![10], vec![0], vec![]).is_none());
    }

    #[test]
    fn ck519_waiting_collection_records_only_the_actual_outflow() {
        let segment = waiting_collection(vec![10, 5], vec![7, 5]).unwrap();
        assert_eq!(segment.left["waiting-job collections"], vec![3, 0]);
        assert!(segment.reconciles());
        assert!(waiting_collection(vec![1], vec![2]).is_none());
    }

    #[test]
    fn ck519_unchanged_component_rejects_a_stock_movement() {
        assert!(
            unchanged(Phase::Consumption, vec![1, 2], vec![1, 2])
                .unwrap()
                .reconciles()
        );
        assert!(unchanged(Phase::Consumption, vec![1], vec![2]).is_none());
    }

    #[test]
    fn ck519_daily_phase_joins_buildings_without_losing_named_entries() {
        let first = Segment {
            phase: Phase::Processing,
            opening: vec![10],
            entered: BTreeMap::from([("production".into(), vec![4])]),
            left: BTreeMap::new(),
            closing: vec![14],
        };
        let second = Segment {
            phase: Phase::Processing,
            opening: vec![14],
            entered: BTreeMap::from([("production".into(), vec![3])]),
            left: BTreeMap::from([("inputs opened".into(), vec![2])]),
            closing: vec![15],
        };
        let joined = first.joined(&second).unwrap();
        assert_eq!(joined.opening, vec![10]);
        assert_eq!(joined.closing, vec![15]);
        assert_eq!(joined.entered["production"], vec![7]);
        assert_eq!(joined.left["inputs opened"], vec![2]);
        let mut gap = second;
        gap.opening[0] = 13;
        assert!(first.joined(&gap).is_none());
    }

    #[test]
    fn ck519_first_day_includes_payday_and_monthly_phases() {
        let phases = [
            Phase::Spoilage,
            Phase::Payday,
            Phase::Raw,
            Phase::Market,
            Phase::Processing,
            Phase::Contracts,
            Phase::Consumption,
            Phase::Monthly,
            Phase::Demography,
        ];
        let mut day = Day {
            opening: vec![5],
            closing: vec![5],
            spoilage: Vec::new(),
            segments: phases
                .into_iter()
                .map(|phase| Segment {
                    phase,
                    opening: vec![5],
                    entered: BTreeMap::new(),
                    left: BTreeMap::new(),
                    closing: vec![5],
                })
                .collect(),
        };
        assert!(day.reconciles(true));
        assert!(!day.reconciles(false));
        day.segments.swap(2, 3);
        assert!(!day.reconciles(true));
    }

    #[test]
    fn ck519_daily_ledger_requires_named_balances_and_joined_boundaries() {
        let phases = [
            Phase::Raw,
            Phase::Market,
            Phase::Processing,
            Phase::Contracts,
            Phase::Consumption,
            Phase::Demography,
        ];
        let mut day = Day {
            opening: vec![10],
            closing: vec![12],
            segments: Vec::new(),
            spoilage: Vec::new(),
        };
        for (index, phase) in phases.into_iter().enumerate() {
            day.segments.push(Segment {
                phase,
                opening: vec![if index == 0 { 10 } else { 12 }],
                entered: if index == 0 {
                    BTreeMap::from([("harvest".into(), vec![3])])
                } else {
                    BTreeMap::new()
                },
                left: if index == 0 {
                    BTreeMap::from([("spilled".into(), vec![1])])
                } else {
                    BTreeMap::new()
                },
                closing: vec![12],
            });
        }
        assert!(day.reconciles(false));
        assert!(!day.reconciles(true));
        day.segments[1].opening[0] = 11;
        assert!(!day.reconciles(false));
        day.segments[1].opening[0] = 12;
        day.segments[0].left.get_mut("spilled").unwrap()[0] = 2;
        assert!(!day.reconciles(false));
    }
}
