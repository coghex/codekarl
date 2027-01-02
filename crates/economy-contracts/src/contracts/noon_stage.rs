//! Match policy, world matching, and the noon contract stage.

use std::borrow::Cow;

use super::{
    Contract, ContractBook, ContractKind, Date, MatchTiming, PlaceAssetStage, WorldAssets,
    estate_settlement::release_settled_estates_in_transaction,
    world_settlement::settle_pending_owned,
};

/// A candidate's offered terms and precomputed kind-specific acceptance decisions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// Offering pop's stable identity.
    pub offerer: u64,
    /// Ground distance from the seeker.
    pub distance_m: u64,
    /// Canonical place/pop order for equal-distance ties.
    pub order: (u32, u32),
    /// Whether the offering side's kind-specific rule accepts.
    pub offerer_accepts: bool,
    /// Whether the seeker's kind-specific rule accepts the offered terms.
    pub seeker_accepts: bool,
    /// Exact terms set by this offering side.
    pub contract: Contract,
}

/// Supplies a kind's seeking and offer rules from the current stage state.
/// Returning `None` means this pop does not seek; returned terms are checked and committed by the engine.
pub trait MatchPolicy {
    /// Evaluate this kind for one seeker after all earlier matches have committed.
    ///
    /// # Errors
    /// Refuses an unknown or invalid authored rule.
    fn offers(
        &mut self,
        kind: &ContractKind,
        seeker: u64,
        today: Date,
        world: &WorldAssets<'_>,
        book: &ContractBook,
    ) -> Result<Option<Vec<Offer>>, &'static str>;
}

/// Run data-defined matching in pop order against the same stage snapshot used by settlement.
/// The policy supplies the kind-specific seeking, terms and acceptance rules; the engine enforces
/// cadence, sides, credit, active and calendar limits, range and atomic initial payments.
///
/// # Errors
/// Refuses invalid authored kinds, offers or payments without changing the world or book.
pub fn match_in_world<P: MatchPolicy>(
    world: &mut WorldAssets<'_>,
    book: &mut ContractBook,
    today: Date,
    kinds: &[ContractKind],
    policy: &mut P,
) -> Result<(), &'static str> {
    let mut staged = world.clone();
    let mut next = book.clone();
    match_in_private_world(&mut staged, &mut next, today, kinds, policy)?;
    *world = staged;
    *book = next;
    Ok(())
}

// The caller owns the stage and book, so a failed match discards both with the enclosing transaction.
fn match_in_private_world<P: MatchPolicy>(
    world: &mut WorldAssets<'_>,
    book: &mut ContractBook,
    today: Date,
    kinds: &[ContractKind],
    policy: &mut P,
) -> Result<(), &'static str> {
    let seekers: Vec<u64> = world
        .state
        .places
        .iter()
        .flat_map(|place| &place.pops)
        .filter(|pop| pop.workers > 0 || pop.dependents > 0)
        .map(|pop| pop.id)
        .collect();
    for seeker in seekers {
        if world.estates.contains(&seeker) {
            continue;
        }
        for kind in kinds {
            if kind.timing == MatchTiming::Monthly && today.day != 1 {
                continue;
            }
            let offering = usize::from(kind.offering_side);
            if offering > 1 {
                return Err("invalid offering side");
            }
            let seeking = 1 - offering;
            let Some(offers) = policy.offers(kind, seeker, today, world, book)? else {
                continue;
            };
            if offers.iter().any(|offer| {
                offer.contract.parties[offering] != offer.offerer
                    || offer.contract.parties[seeking] != seeker
            }) {
                return Err("offer sides differ from kind");
            }
            let active = |side: usize| {
                kind.active_limits
                    .get(&kind.sides[side])
                    .map(|n| *n as usize)
            };
            let minimum =
                u16::try_from(kind.minimum_credit_pm).map_err(|_| "invalid minimum credit")?;
            crate::contracts::match_offers(
                book,
                world,
                seeker,
                &kind.id,
                kind.range_m.unwrap_or(u64::MAX),
                active(seeking),
                active(offering),
                minimum,
                today,
                kind.new_limits.get(&kind.sides[seeking]),
                kind.new_limits.get(&kind.sides[offering]),
                &offers,
            )?;
        }
    }
    Ok(())
}

struct ShippedMatchRules;

impl MatchPolicy for ShippedMatchRules {
    fn offers(
        &mut self,
        kind: &ContractKind,
        _: u64,
        _: Date,
        _: &WorldAssets<'_>,
        _: &ContractBook,
    ) -> Result<Option<Vec<Offer>>, &'static str> {
        if kind.seeking_rule == "never" {
            Ok(None)
        } else {
            Err("unknown contract seeking rule")
        }
    }
}

/// Settle saved contracts and estate holds at noon on an isolated economy copy.
///
/// # Errors
/// Refuses malformed contract data, ownership, range checks or payment operations atomically.
pub fn run_noon_stage(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
    nearby: &std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<(), crate::DataError> {
    run_noon_stage_traced(rules, state, today, nearby, now).map(|_| ())
}

/// Run the contract stage and return its named, place-local stock flows.
pub(crate) fn run_noon_stage_traced(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
    nearby: &std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<Vec<crate::daily_ledger::Segment>, crate::DataError> {
    run_noon_stage_traced_with_stages(rules, state, today, nearby, now)
        .map(|(segments, _)| segments)
}

/// Run the contract stage and return its stock-flow segments along with the remaining per-place
/// `PlaceAssetStage` allowances so later same-day contract draws (winter hospitality, CK-475 §4.2)
/// share the single CK-470 §4.2 daily ledger.
pub(crate) fn run_noon_stage_traced_with_stages(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
    nearby: &std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<
    (
        Vec<crate::daily_ledger::Segment>,
        Option<Vec<PlaceAssetStage>>,
    ),
    crate::DataError,
> {
    let (updated, segments, stages) = run_stage(rules, Cow::Borrowed(state), today, nearby, now)?;
    if let Cow::Owned(updated) = updated {
        *state = updated;
    }
    Ok((segments, stages))
}

/// Settle contracts on the private daily economy without making another whole-world copy.
///
/// # Errors
/// Returns an error for inconsistent contracts or stock.
pub fn run_noon_stage_owned(
    rules: &crate::Rules,
    state: crate::EconomyState,
    today: Date,
    nearby: &std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<StageResult<crate::EconomyState>, crate::DataError> {
    let (updated, segments, stages) = run_stage(rules, Cow::Owned(state), today, nearby, now)?;
    Ok((updated.into_owned(), segments, stages))
}

type StageResult<S> = (
    S,
    Vec<crate::daily_ledger::Segment>,
    Option<Vec<PlaceAssetStage>>,
);

#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn run_stage<'a>(
    rules: &crate::Rules,
    state: Cow<'a, crate::EconomyState>,
    today: Date,
    nearby: &std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<StageResult<Cow<'a, crate::EconomyState>>, crate::DataError> {
    let opening = state
        .places
        .iter()
        .map(|place| crate::total_stored_goods(rules, place))
        .collect::<Result<Vec<_>, _>>()?;
    let book = &state.contracts;
    let may_match_clientship = today.day == 1
        && !book.credit.is_empty()
        && rules
            .contract_kinds
            .iter()
            .any(|kind| kind.seeking_rule == "clientship")
        && state.places.iter().any(|place| {
            place.pops.iter().any(|pop| {
                pop.kind == "peasant"
                    && (pop.workers > 0 || pop.dependents > 0)
                    && pop
                        .consumption
                        .security
                        .as_ref()
                        .is_some_and(|sec| sec.security_pm < sec.wanted_pm)
            })
        })
        && state.places.iter().any(|place| {
            place.pops.iter().any(|pop| {
                matches!(pop.kind.as_str(), "noble" | "clergy")
                    && (pop.workers > 0 || pop.dependents > 0)
            })
        });
    if book.records.is_empty()
        && book.estates.is_empty()
        && book.years.is_empty()
        && book.range_checks.is_empty()
        && book.merged_pops.is_empty()
        && !may_match_clientship
        && rules
            .contract_kinds
            .iter()
            .all(|kind| kind.seeking_rule == "never" || kind.seeking_rule == "clientship")
    {
        let segments = opening
            .into_iter()
            .map(|stock| {
                crate::daily_ledger::unchanged(
                    crate::daily_ledger::Phase::Contracts,
                    stock.clone(),
                    stock,
                )
                .ok_or_else(|| {
                    crate::missing_data("ledger.contracts".into(), "invalid contract boundary")
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        return Ok((state, segments, None));
    }
    let fail = |problem: &str| crate::missing_data("contracts.stage".into(), problem);
    let mut next = book.clone();
    let mut ended = std::collections::BTreeSet::new();
    let mut world = WorldAssets::from_state(rules, state, &next, now)
        .ok_or_else(|| fail("invalid contract world"))?;
    if next.records.is_empty() {
        next.begin_year(today.year).map_err(fail)?;
        release_settled_estates_in_transaction(&mut world, &mut next).map_err(fail)?;
        next.range_checks.clear();
        next.merged_pops.clear();
    } else {
        let loan = rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == "loan")
            .ok_or_else(|| fail("loan kind missing"))?;
        if loan.period_days.is_some() {
            return Err(fail("loan must have a monthly period"));
        }
        let rate = u16::try_from(loan.rate_pm).map_err(|_| fail("loan rate invalid"))?;
        let duration = loan
            .duration_periods
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| fail("loan duration invalid"))?;
        (world, ended) = settle_pending_owned(
            world,
            &mut next,
            today,
            &rules.contract_kinds,
            nearby,
            rate,
            duration,
        )
        .map_err(fail)?;
    }
    crate::clientship::release_ended_contract_labour(&mut world.state, &next)
        .map_err(|_| fail("failed to release ended contract labour"))?;
    crate::clientship::match_in_world(
        &mut world,
        &mut next,
        today,
        nearby,
        &rules.contract_kinds,
        &ended,
    )
    .map_err(fail)?;
    let non_clientship: Vec<_> = rules
        .contract_kinds
        .iter()
        .filter(|kind| kind.seeking_rule != "clientship")
        .cloned()
        .collect();
    match_in_private_world(
        &mut world,
        &mut next,
        today,
        &non_clientship,
        &mut ShippedMatchRules,
    )
    .map_err(fail)?;
    world.state.contracts = next;
    let mut segments = Vec::with_capacity(world.state.places.len());
    for (index, place) in world.state.places.iter().enumerate() {
        let flow = &world.stock_flows[index];
        let overflow = flow
            .routed
            .iter()
            .zip(&flow.received)
            .map(|(routed, held)| routed.checked_sub(*held))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| fail("contract receipt accounting invalid"))?;
        let segment = crate::daily_ledger::Segment {
            phase: crate::daily_ledger::Phase::Contracts,
            opening: opening[index].clone(),
            entered: std::collections::BTreeMap::from([(
                "contract receipts".into(),
                flow.routed.clone(),
            )]),
            left: std::collections::BTreeMap::from([
                ("contract payments".into(), flow.paid.clone()),
                ("contract overflow lost".into(), overflow),
                ("estate alms loss".into(), flow.alms_lost.clone()),
            ]),
            closing: crate::total_stored_goods(rules, place)?,
        };
        if !segment.reconciles() {
            return Err(fail("contract stock movements do not reconcile"));
        }
        segments.push(segment);
    }
    Ok((Cow::Owned(world.state), segments, Some(world.stages)))
}
