//! Opening disease allocation, ordered cells and seeding.

use super::{DiseaseCell, DiseaseStates, DiseaseTrack};

/// Allocate a place-wide opening share to its ordered cells by largest remainder.
///
/// `shares_ppm` are per-cell millionths; `caps` are the remaining eligible people
/// after earlier opening states. `draw_ppm` is a seeded draw in 0..1,000,000.
/// Returns none without mutation for invalid dimensions or arithmetic overflow.
#[must_use]
pub fn opening_allocation(
    people: &[u64],
    shares_ppm: &[u32],
    caps: &[u64],
    draw_ppm: u32,
) -> Option<Vec<u64>> {
    const MILLION: u128 = 1_000_000;
    if people.len() != shares_ppm.len()
        || people.len() != caps.len()
        || draw_ppm >= 1_000_000
        || shares_ppm.iter().any(|share| *share > 1_000_000)
        || people.iter().zip(caps).any(|(n, cap)| cap > n)
    {
        return None;
    }
    let quotas = people
        .iter()
        .zip(shares_ppm)
        .map(|(&n, &share)| u128::from(n) * u128::from(share))
        .collect::<Vec<_>>();
    let sum = quotas
        .iter()
        .try_fold(0_u128, |total, value| total.checked_add(*value))?;
    let target = sum / MILLION + u128::from(u128::from(draw_ppm) < sum % MILLION);
    let capacity = caps
        .iter()
        .try_fold(0_u128, |total, &cap| total.checked_add(u128::from(cap)))?;
    let target = target.min(capacity);
    let mut counts = quotas
        .iter()
        .zip(caps)
        .map(|(&quota, &cap)| u64::try_from((quota / MILLION).min(u128::from(cap))).ok())
        .collect::<Option<Vec<_>>>()?;
    let allocated = counts.iter().map(|&n| u128::from(n)).sum::<u128>();
    let mut left = target.checked_sub(allocated)?;
    let mut order = (0..people.len()).collect::<Vec<_>>();
    order.sort_by(|&a, &b| {
        (quotas[b] % MILLION)
            .cmp(&(quotas[a] % MILLION))
            .then_with(|| a.cmp(&b))
    });
    while left > 0 {
        let active = order
            .iter()
            .copied()
            .filter(|&index| counts[index] < caps[index])
            .collect::<Vec<_>>();
        if active.is_empty() {
            return None;
        }
        let rounds = left / u128::try_from(active.len()).ok()?;
        if rounds > 0 {
            let max_rounds = active
                .iter()
                .map(|&index| caps[index] - counts[index])
                .min()?;
            let step = u64::try_from(rounds.min(u128::from(max_rounds))).ok()?;
            for &index in &active {
                counts[index] += step;
            }
            left -= u128::from(step) * u128::try_from(active.len()).ok()?;
        } else {
            for &index in &active {
                if left == 0 {
                    break;
                }
                counts[index] += 1;
                left -= 1;
            }
        }
    }
    Some(counts)
}

/// One anonymous opening cell, in stage, sex, then pop order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpeningCell {
    /// Anonymous people in this cell, before anyone leaves.
    pub people: u64,
    /// Life stage of the cell.
    pub stage: crate::population::Stage,
}

/// Opening disease state for one row and all ordered cells of a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpeningDisease {
    /// Stable disease id.
    pub id: String,
    /// Local introduction after seeded noise and place-size or port bonus.
    pub introduction_pm: u16,
    /// Exclusive at-home counts, in the input cell order.
    pub cells: Vec<DiseaseCell>,
}

/// Seed a place's disease rows, rounding each state's total across its cells.
/// The caller orders cells by stage, sex, then pop and uses the same returned
/// stream for noise and fractional draws. Away people must leave afterwards.
///
/// # Errors
/// Refuses invalid rules or arithmetic that cannot be represented.
pub fn seed_opening(
    rows: &[crate::disease_data::Disease],
    cells: &[OpeningCell],
    stream: &mut ck_sim::Stream,
    large_or_port: bool,
) -> Result<Vec<OpeningDisease>, String> {
    let people: Vec<u64> = cells.iter().map(|cell| cell.people).collect();
    let stage_index = |stage| match stage {
        crate::population::Stage::Infant => 0,
        crate::population::Stage::Child => 1,
        crate::population::Stage::Adult | crate::population::Stage::Disabled => 2,
        crate::population::Stage::Elder => 3,
    };
    let mut result = Vec::with_capacity(rows.len());
    for row in rows {
        let noise = i64::try_from(stream.below(201).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?
            - 100;
        let introduction =
            (i64::from(row.ireland_introduction_pm) + noise + if large_or_port { 50 } else { 0 })
                .clamp(0, 1000);
        let infection_shares = cells
            .iter()
            .map(|cell| row.start_infected_ppm[stage_index(cell.stage)])
            .collect::<Vec<_>>();
        let infection_draw = u32::try_from(stream.below(1_000_000).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let infected = opening_allocation(&people, &infection_shares, &people, infection_draw)
            .ok_or("invalid opening infection allocation")?;
        let immune_shares = cells
            .iter()
            .map(|cell| u32::from(row.start_immune_pm[stage_index(cell.stage)]) * 1000)
            .collect::<Vec<_>>();
        let remaining = people
            .iter()
            .zip(&infected)
            .map(|(n, infected)| n - infected)
            .collect::<Vec<_>>();
        let immune_draw = u32::try_from(stream.below(1_000_000).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let immune = opening_allocation(&people, &immune_shares, &remaining, immune_draw)
            .ok_or("invalid opening immunity allocation")?;
        let seeded = people
            .iter()
            .zip(infected)
            .zip(immune)
            .map(|((&n, infected), immune)| {
                DiseaseCell::new(n - infected - immune, infected, immune)
            })
            .collect();
        result.push(OpeningDisease {
            id: row.id.clone(),
            introduction_pm: u16::try_from(introduction).map_err(|e| e.to_string())?,
            cells: seeded,
        });
    }
    Ok(result)
}

/// Seed every pop in one place from its anonymous cells, before away people leave.
///
/// # Errors
/// Refuses inconsistent plague starts or invalid seeding arithmetic.
pub fn seed_place(
    rows: &[crate::disease_data::Disease],
    anonymous: &[crate::population::Population],
    stream: &mut ck_sim::Stream,
    large_or_port: bool,
) -> Result<Vec<DiseaseStates>, String> {
    use crate::population::{Sex, Stage};
    let stages = [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ];
    let mut positions = Vec::new();
    let mut cells = Vec::new();
    for stage in stages {
        for sex in [Sex::Man, Sex::Woman] {
            for (pop, population) in anonymous.iter().enumerate() {
                positions.push((pop, crate::deaths::DeathPlans::index(sex, stage)));
                cells.push(OpeningCell {
                    people: population.cell_count(sex, stage),
                    stage,
                });
            }
        }
    }
    let seeded = seed_opening(rows, &cells, stream, large_or_port)?;
    let mut pop_results = vec![DiseaseStates::default(); anonymous.len()];
    for row in seeded {
        if row.id == "plague_bubonic" || row.id == "plague_pneumonic" {
            let form = usize::from(row.id == "plague_pneumonic");
            for (position, cell) in positions.iter().zip(row.cells) {
                if cell.infected != 0 || cell.immune != 0 {
                    return Err("opening plague must be absent".into());
                }
                let state = &mut pop_results[position.0];
                state.plague_introduction_ppm[form] = u32::from(row.introduction_pm) * 1000;
                state.plague[position.1].susceptible = cell.susceptible;
            }
        } else {
            for (position, cell) in positions.iter().zip(row.cells) {
                let track = pop_results[position.0]
                    .diseases
                    .entry(row.id.clone())
                    .or_insert_with(|| DiseaseTrack {
                        introduction_ppm: u32::from(row.introduction_pm) * 1000,
                        cells: std::array::from_fn(|_| DiseaseCell::default()),
                    });
                track.cells[position.1] = cell;
            }
        }
    }
    Ok(pop_results)
}
