//! What the work that a move gives up earns its building: the margin that new work must beat rests on it (CK-784).

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, ExactRatio, Fraction, JointProjection,
    PlaceState, Rules, SignedFraction, Wanted, as_rational, missing_data, positive_difference,
    projected_staffing_candidate, projected_staffing_nominal, value, value_with_cuts,
};

/// The worth of a forecast year under `want`, with what the building's own use of its goods `served`.
pub(super) fn joint_value(
    rules: &Rules,
    joint: &JointProjection,
    want: &Wanted,
    served: &Fraction,
    prices: &[u64],
) -> SignedFraction {
    let debit = joint
        .debit
        .add(&value(rules, &joint.lost_mature, want, prices));
    let made = value_with_cuts(rules, &joint.output, &joint.cut, want, prices);
    SignedFraction::difference(&made, &debit)
        .add(&joint.growth)
        .add(&SignedFraction::difference(served, &Fraction::integer(0)))
}

/// The distinct sets of levels that the moves of one look give up. Each is priced once, whatever takes its place.
#[derive(Default)]
pub(super) struct GivenUp {
    slots: BTreeMap<Vec<u32>, usize>,
    pub(super) sets: Vec<Vec<u32>>,
}

impl GivenUp {
    /// The place of a set of record numbers among those to price, or `None` for a move that gives nothing up. A `reset`
    /// affects later lookups only.
    pub(super) fn plan(&mut self, sources: &[u32], reset: bool) -> Option<usize> {
        if sources.is_empty() {
            return None;
        }
        if reset {
            self.slots.clear();
        }
        let mut set = sources.to_vec();
        set.sort_unstable();
        let Self { slots, sets } = self;
        Some(*slots.entry(set).or_insert_with_key(|set| {
            sets.push(set.clone());
            sets.len() - 1
        }))
    }
}

/// What a building's twelve-month projection reads: the building, its crew and its manager.
pub(super) struct ReplayInput {
    pub(super) building: BuildingState,
    pub(super) pools: Vec<crate::JobPool>,
    pub(super) staff: Vec<ExactRatio>,
    pub(super) nominal_staff: Vec<ExactRatio>,
    pub(super) manager: u64,
}

impl ReplayInput {
    pub(super) fn new(
        building: BuildingState,
        pools: &[crate::JobPool],
        staffed: &[Fraction],
        nominal_staffed: &[Fraction],
        factor: &Fraction,
    ) -> Result<Self, DataError> {
        let manager = factor
            .whole()
            .and_then(|factor| u64::try_from(factor).ok())
            .ok_or_else(|| missing_data("look.manager".into(), "factor overflow"))?;
        Ok(Self {
            building,
            pools: pools.to_vec(),
            staff: staffed.iter().map(as_rational).collect(),
            nominal_staff: nominal_staffed.iter().map(as_rational).collect(),
            manager,
        })
    }
}

/// Take the heads above `heads` out of a building's herds, each with its share of the fleece.
pub(super) fn keep_heads(
    rules: &Rules,
    building: &mut BuildingState,
    heads: &[u64],
) -> Result<(), DataError> {
    for (index, species) in rules.herd_species.iter().enumerate() {
        let old = building.herds.get(index).copied().unwrap_or(0);
        let new = heads.get(index).copied().unwrap_or(0);
        if old > new
            && let Some(total) = building.recipe_state.fleece.get_mut(&species.animal)
        {
            *total -= crate::herd::fleece_share(*total, old, old - new)?;
        }
    }
    building.herds = heads.to_vec();
    Ok(())
}

/// The year of the standing `building` once some of its levels are gone and nothing has taken their place, as `vacant` leaves
/// it. A herd that loses room starts at the standard level of the smaller one: the heads beyond it are neither sold nor
/// charged.
pub(super) fn vacant_year(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    mut vacant: BuildingState,
) -> Result<ReplayInput, DataError> {
    let (pools, staffed, factor) =
        projected_staffing_candidate(rules, place, building, def, &vacant)?;
    let nominal_staffed = projected_staffing_nominal(rules, place, building, def, &vacant)?;
    let staff = staffed.iter().map(as_rational).collect::<Vec<_>>();
    let before = crate::herd_rooms(rules, building)?;
    let after = crate::herd_rooms(rules, &vacant)?;
    let limits = crate::herding_soft_maximums_exact(rules, def, &vacant, &pools, &staff)?;
    let heads = vacant
        .herds
        .iter()
        .enumerate()
        .map(|(index, &heads)| {
            if after[index].unwrap_or(0) < before[index].unwrap_or(0) {
                heads.min(crate::herd_standard_level(
                    rules,
                    limits[index].unwrap_or(0),
                ))
            } else {
                heads
            }
        })
        .collect::<Vec<_>>();
    keep_heads(rules, &mut vacant, &heads)?;
    ReplayInput::new(vacant, &pools, &staffed, &nominal_staffed, &factor)
}

/// What the levels given up earn in a year: the worth of their own output, and what the building's year loses without them.
pub(super) fn earned(
    old_value: &Fraction,
    before: &SignedFraction,
    vacant: &SignedFraction,
) -> Fraction {
    let own = SignedFraction::difference(old_value, &Fraction::integer(0));
    positive_difference(&before.add(&own), vacant)
}

/// The part of what the work given up earns that new work must bring beyond it.
pub(super) fn margin(rules: &Rules, earned: &Fraction) -> Fraction {
    earned.mul(&Fraction::ratio(
        u128::from(rules.method_switch_margin_pm),
        1000,
    ))
}

/// What a move gains once its one-time `losses` and the margin are off it.
pub(super) fn gain(
    switching: &Fraction,
    staying: &Fraction,
    losses: [&Fraction; 3],
    margin: &Fraction,
) -> SignedFraction {
    let threshold = losses
        .iter()
        .fold(staying.add(margin), |sum, loss| sum.add(loss));
    SignedFraction::difference(switching, &threshold)
}
