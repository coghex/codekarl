//! Levels that keep fresh food, alone or placed together with what they need (CK-775).

use std::collections::BTreeSet;

use super::{
    Candidate, Crew, DataError, FreeHands, LandCounts, Site, StartDemand, salt_pans, water_access,
};
use crate::{opening_hands::working_crew, start_levels::Keeps};

/// The candidates with a keeping level among those that a building has room and people for, of the levels `found` for it so far. A keeping
/// level is placed where a level that gives its fresh food stands, a herd with its milkers or butcher too (CK-780), or together with one. Its other inputs come from what the place's
/// levels leave to spare, or from a level placed with it, where the place has the wood for that one.
pub(super) fn candidates(
    site: &Site,
    demand: &StartDemand,
    land: &LandCounts,
    units_left: u32,
    free: Option<&FreeHands>,
    found: &[Candidate],
) -> Result<Vec<Candidate>, DataError> {
    let (rules, building) = (site.rules, site.building);
    let gives = |candidate: &Candidate, goods: &BTreeSet<usize>| {
        let mut output = candidate.output.iter();
        output.any(|(good, units)| *units > 0 && goods.contains(good))
    };
    let mut candidates = Vec::new();
    for (keeper, takes) in demand.keepers(rules, building) {
        let method = &building.methods[keeper];
        if !water_access(land, &method.id) {
            continue;
        }
        let stands = demand.has_here(&takes.fresh);
        let sources = found
            .iter()
            .filter(|candidate| candidate.burnt.is_none() && gives(candidate, &takes.fresh));
        for source in stands.then_some(None).into_iter().chain(sources.map(Some)) {
            let mut left = free.cloned();
            if let (Some(left), Some(source)) = (&mut left, source) {
                source.crew.hands.iter().for_each(|hands| left.spend(hands));
            }
            let Some(theirs) = working_crew(&mut left, method, None) else {
                continue;
            };
            let candidate = if let Some(source) = source {
                let mut with = source.clone();
                with.accompanies.push(keeper);
                with.crew.hands.push(theirs);
                with.keeps = Some(Keeps { supplier: None });
                with
            } else {
                Candidate {
                    index: keeper,
                    terrain: None,
                    output: Vec::new(),
                    removed: Vec::new(),
                    accompanies: Vec::new(),
                    cut: None,
                    burnt: None,
                    keeps: Some(Keeps { supplier: None }),
                    crew: Crew {
                        hands: vec![theirs],
                        without: Vec::new(),
                    },
                }
            };
            let units = std::iter::once(&candidate.index)
                .chain(&candidate.accompanies)
                .map(|method| building.methods[*method].size_units)
                .sum::<u32>();
            if units > units_left {
                continue;
            }
            for pan in
                salt_pans::candidates(rules, building, land, left.as_ref(), units_left - units)?
            {
                let supplies = |goods: &BTreeSet<usize>| {
                    pan.output.iter().any(|(good, _)| goods.contains(good))
                };
                let Some(burnt) = pan.burnt.filter(|burnt| demand.has_wood_for(rules, burnt))
                else {
                    continue;
                };
                if takes.made.iter().any(supplies)
                    && takes
                        .made
                        .iter()
                        .all(|goods| supplies(goods) || demand.has_to_spare(goods))
                {
                    let mut with = candidate.clone();
                    with.accompanies.push(pan.index);
                    with.crew.hands.extend(pan.crew.hands);
                    with.keeps = Some(Keeps {
                        supplier: Some((pan.index, pan.output, burnt)),
                    });
                    candidates.push(with);
                }
            }
            if takes.made.iter().all(|goods| demand.has_to_spare(goods)) {
                candidates.push(candidate);
            }
        }
    }
    Ok(candidates)
}
