//! Construct opening PKU and disability-mark memberships for each pop.

use crate::condition_opening::{OpeningCell, joint_pku_marks};
use crate::conditions::ConditionStates;
use crate::population::{Memberships, Population, Sex, Stage};

/// Seed environmental illness into existing anonymous memberships.
/// Draws are supplied in table order from the place's opening disease stream.
/// No condition is committed if the input is inconsistent.
pub fn seed_environmental(
    anonymous: &[Population],
    rows: &[crate::disease_data::Environmental],
    draws: &[u32],
    conditions: &mut [ConditionStates],
) -> Option<()> {
    if anonymous.len() != conditions.len() || rows.len() != draws.len() {
        return None;
    }
    let stages = [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ];
    let mut next = conditions.to_vec();
    for (row, &draw) in rows.iter().zip(draws) {
        let mut people = Vec::new();
        let mut shares = Vec::new();
        let mut positions = Vec::new();
        for stage in stages {
            let stage_index = match stage {
                Stage::Infant => 0,
                Stage::Child => 1,
                Stage::Adult | Stage::Disabled => 2,
                Stage::Elder => 3,
            };
            for sex in [Sex::Man, Sex::Woman] {
                let factors = match row.exposure.as_str() {
                    "hearth_cancer" => [1.2, 1.2, if sex == Sex::Woman { 1.2 } else { 1.0 }, 1.2],
                    "hearth_smoke" => [2.0, 2.0, if sex == Sex::Woman { 2.0 } else { 1.0 }, 2.0],
                    "heavy_work" => [1.0, 1.0, 1.0, if sex == Sex::Woman { 1.5 } else { 1.0 }],
                    // The diet diseases (CK-459 §4) start from their base rates, men's heart disease at 1.5 and
                    // women's gout at a fifth.
                    "heart_disease" => {
                        let men = if sex == Sex::Man { 1.5 } else { 1.0 };
                        [1.0, 1.0, men, men]
                    }
                    "gout" => {
                        let women = if sex == Sex::Woman { 0.2 } else { 1.0 };
                        [1.0, 1.0, women, women]
                    }
                    "bladder_stones" => [1.0; 4],
                    _ => return None,
                };
                let profile = crate::condition_start::OpeningProfile {
                    birth_share: 0.0,
                    onset: row
                        .onset_ppm_year
                        .map(|value| f64::from(value) / 1_000_000.0),
                    death: [f64::from(row.death_pm_year) / 1000.0; 4],
                    factors,
                };
                let share = crate::condition_start::stage_means(&profile)?[stage_index];
                for (pop_index, pop) in anonymous.iter().enumerate() {
                    people.push(pop.cell_count(sex, stage));
                    shares.push(share);
                    positions.push((pop_index, crate::deaths::DeathPlans::index(sex, stage)));
                }
            }
        }
        let affected = crate::disease::opening_allocation(&people, &shares, &people, draw)?;
        let mut per_pop = (0..anonymous.len())
            .map(|_| std::array::from_fn::<_, 10, _>(|_| Vec::new()))
            .collect::<Vec<_>>();
        for (((pop, cell), &count), sick) in positions.into_iter().zip(&people).zip(affected) {
            per_pop[pop][cell] = vec![count.checked_sub(sick)?, sick];
        }
        for (condition, counts) in next.iter_mut().zip(per_pop) {
            if !condition.insert_condition(row.id.clone(), counts) {
                return None;
            }
        }
    }
    conditions.clone_from_slice(&next);
    Some(())
}

/// Add initially well scurvy and unmarked pelvis rows to anonymous home cells.
/// These independent rows travel with the person through the condition machinery.
pub fn seed_food_conditions(
    anonymous: &[Population],
    conditions: &mut [ConditionStates],
) -> Option<()> {
    if anonymous.len() != conditions.len() {
        return None;
    }
    let mut next = conditions.to_vec();
    for (pop, state) in anonymous.iter().zip(&mut next) {
        let counts = std::array::from_fn(|index| {
            let stage = [
                Stage::Infant,
                Stage::Child,
                Stage::Adult,
                Stage::Disabled,
                Stage::Elder,
            ][index / 2];
            let sex = if index % 2 == 0 { Sex::Man } else { Sex::Woman };
            vec![pop.cell_count(sex, stage), 0]
        });
        if !state.insert_condition("scurvy".into(), counts.clone())
            || !state.insert_condition("rickets".into(), counts.clone())
            || !state.insert_condition("pelvis_mark".into(), counts)
        {
            return None;
        }
    }
    conditions.clone_from_slice(&next);
    Some(())
}

/// Seed PKU and childhood marks across a place's anonymous cells.
/// Alleles are per pop in parts per billion. The caller draws both values from
/// the opening disease stream and applies the resulting marks to the census.
#[must_use]
pub fn seed_pku(
    anonymous: &[Population],
    alleles_ppb: &[u32],
    pku_draw: u32,
    mark_draw: u32,
) -> Option<Vec<ConditionStates>> {
    if anonymous.len() != alleles_ppb.len() || alleles_ppb.iter().any(|&q| q > 1_000_000_000) {
        return None;
    }
    let stages = [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ];
    let mut cells = Vec::new();
    let mut positions = Vec::new();
    for stage in stages {
        for sex in [Sex::Man, Sex::Woman] {
            for (pop_index, (pop, &q)) in anonymous.iter().zip(alleles_ppb).enumerate() {
                let q = u128::from(q);
                let ppm = u32::try_from((q * q + 500_000_000_000) / 1_000_000_000_000).ok()?;
                cells.push(OpeningCell {
                    people: pop.cell_count(sex, stage),
                    stage,
                    able_adults: if stage == Stage::Disabled {
                        pop.cell_count(sex, Stage::Adult)
                    } else {
                        0
                    },
                    pku_ppm: ppm,
                });
                positions.push((pop_index, crate::deaths::DeathPlans::index(sex, stage)));
            }
        }
    }
    let seeded = joint_pku_marks(&cells, pku_draw, mark_draw)?;
    let mut per_pop = (0..anonymous.len())
        .map(|_| std::array::from_fn::<_, 10, _>(|_| Vec::new()))
        .collect::<Vec<_>>();
    for ((pop, cell), states) in positions.into_iter().zip(seeded) {
        per_pop[pop][cell] = states.to_vec();
    }
    per_pop
        .into_iter()
        .zip(anonymous)
        .map(|(counts, pop)| {
            let mut memberships = Vec::with_capacity(10);
            for (index, counts) in counts.into_iter().enumerate() {
                let stage = stages[index / 2];
                let sex = if index % 2 == 0 { Sex::Man } else { Sex::Woman };
                memberships.push(Memberships::new(pop.cell_count(sex, stage), vec![counts])?);
            }
            ConditionStates::new(vec!["pku_mark".into()], memberships.try_into().ok()?)
        })
        .collect()
}

/// Seed inherited conditions into anonymous home cells. The allele maps are
/// parts per billion and the draws are in stable condition order.
pub fn seed_genetic(
    anonymous: &[Population],
    alleles: &[std::collections::BTreeMap<String, u32>],
    draws: &[u32],
    conditions: &mut [ConditionStates],
) -> Option<()> {
    const IDS: [&str; 5] = [
        "bleeder",
        "cystic_fibrosis",
        "g6pd_deficiency",
        "sickle_cell",
        "thalassaemia",
    ];
    if anonymous.len() != conditions.len()
        || anonymous.len() != alleles.len()
        || draws.len() != IDS.len()
    {
        return None;
    }
    let stages = [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ];
    let mut next = conditions.to_vec();
    for (id, &draw) in IDS.into_iter().zip(draws) {
        let mut people = Vec::new();
        let mut shares = Vec::new();
        let mut positions = Vec::new();
        for stage in stages {
            let stage_index = match stage {
                Stage::Infant => 0,
                Stage::Child => 1,
                Stage::Adult | Stage::Disabled => 2,
                Stage::Elder => 3,
            };
            for sex in [Sex::Man, Sex::Woman] {
                for (pop_index, (pop, alleles)) in anonymous.iter().zip(alleles).enumerate() {
                    let q = *alleles.get(id)?;
                    if q > 1_000_000_000 {
                        return None;
                    }
                    let q = f64::from(q) / 1_000_000_000.0;
                    let x_linked = matches!(id, "bleeder" | "g6pd_deficiency");
                    let birth_share = if x_linked && sex == Sex::Man {
                        q
                    } else {
                        q * q
                    };
                    let death = match id {
                        "bleeder" => [0.05, 0.06, 0.04, 0.04],
                        "cystic_fibrosis" => [0.6, 0.3, 0.3, 0.3],
                        _ => [0.0; 4],
                    };
                    let profile = crate::condition_start::OpeningProfile {
                        birth_share,
                        onset: [0.0; 4],
                        death,
                        factors: [1.0; 4],
                    };
                    people.push(pop.cell_count(sex, stage));
                    shares.push(crate::condition_start::stage_means(&profile)?[stage_index]);
                    positions.push((pop_index, crate::deaths::DeathPlans::index(sex, stage)));
                }
            }
        }
        let affected = crate::disease::opening_allocation(&people, &shares, &people, draw)?;
        let mut per_pop = (0..anonymous.len())
            .map(|_| std::array::from_fn::<_, 10, _>(|_| Vec::new()))
            .collect::<Vec<_>>();
        for (((pop, cell), &count), sick) in positions.into_iter().zip(&people).zip(affected) {
            per_pop[pop][cell] = vec![count.checked_sub(sick)?, sick];
        }
        for (condition, counts) in next.iter_mut().zip(per_pop) {
            if !condition.insert_condition(id.to_owned(), counts) {
                return None;
            }
        }
    }
    conditions.clone_from_slice(&next);
    Some(())
}

/// Seed haemochromatosis genotype and clinical onset jointly, across a place.
pub fn seed_haemochromatosis(
    anonymous: &[Population],
    alleles: &[std::collections::BTreeMap<String, u32>],
    onset_ppm_year: [u32; 2],
    genotype_draw: u32,
    onset_draw: u32,
    conditions: &mut [ConditionStates],
) -> Option<()> {
    if anonymous.len() != alleles.len()
        || anonymous.len() != conditions.len()
        || onset_ppm_year.iter().any(|&rate| rate > 1_000_000)
    {
        return None;
    }
    let stages = [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ];
    let mut people = Vec::new();
    let mut genotype_shares = Vec::new();
    let mut onset_shares = Vec::new();
    let mut positions = Vec::new();
    for stage in stages {
        let stage_index = match stage {
            Stage::Infant => 0,
            Stage::Child => 1,
            Stage::Adult | Stage::Disabled => 2,
            Stage::Elder => 3,
        };
        for sex in [Sex::Man, Sex::Woman] {
            let rate = f64::from(onset_ppm_year[usize::from(sex == Sex::Woman)]) / 1_000_000.0;
            let profile = crate::condition_start::OpeningProfile {
                birth_share: 0.0,
                onset: [0.0, 0.0, rate, rate],
                death: [0.0, 0.0, 0.1, 0.1],
                factors: [1.0; 4],
            };
            let conditional = crate::condition_start::stage_means(&profile)?[stage_index];
            for (pop_index, (pop, allele)) in anonymous.iter().zip(alleles).enumerate() {
                let q = u128::from(*allele.get("haemochromatosis")?);
                if q > 1_000_000_000 {
                    return None;
                }
                let genotype_ppm =
                    u32::try_from((q * q + 500_000_000_000) / 1_000_000_000_000).ok()?;
                let clinical_ppm = u32::try_from(
                    (u64::from(genotype_ppm) * u64::from(conditional) + 500_000) / 1_000_000,
                )
                .ok()?;
                people.push(pop.cell_count(sex, stage));
                genotype_shares.push(genotype_ppm);
                onset_shares.push(clinical_ppm);
                positions.push((pop_index, crate::deaths::DeathPlans::index(sex, stage)));
            }
        }
    }
    let genotype =
        crate::disease::opening_allocation(&people, &genotype_shares, &people, genotype_draw)?;
    let onset = crate::disease::opening_allocation(&people, &onset_shares, &genotype, onset_draw)?;
    let mut per_pop = (0..anonymous.len())
        .map(|_| std::array::from_fn::<_, 10, _>(|_| Vec::new()))
        .collect::<Vec<_>>();
    for ((((pop, cell), &count), copies), clinical) in
        positions.into_iter().zip(&people).zip(genotype).zip(onset)
    {
        per_pop[pop][cell] = vec![
            count.checked_sub(copies)?,
            copies.checked_sub(clinical)?,
            clinical,
        ];
    }
    let mut next = conditions.to_vec();
    for (condition, counts) in next.iter_mut().zip(per_pop) {
        if !condition.insert_condition("haemochromatosis".into(), counts) {
            return None;
        }
    }
    conditions.clone_from_slice(&next);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_pops_receive_only_their_own_seeded_members() {
        let mut first = Population::default();
        first.men.children = 1000;
        first.women.adults = 1000;
        first.women.disabled = 10;
        let mut second = Population::default();
        second.women.children = 1000;
        let seeded = seed_pku(&[first, second], &[1_000_000_000, 0], 500_000, 500_000).unwrap();
        assert_eq!(
            seeded[0].cell(2).unwrap().states().next().unwrap(),
            [0, 0, 1000, 0]
        );
        assert_eq!(
            seeded[0].cell(7).unwrap().states().next().unwrap(),
            [0, 0, 0, 10]
        );
        assert_eq!(
            seeded[1].cell(3).unwrap().states().next().unwrap(),
            [996, 4, 0, 0]
        );
        assert_eq!(seeded[1].cell(2).unwrap().people(), 0);
    }

    #[test]
    fn environmental_seed_uses_stage_sex_and_place_wide_rounding() {
        let mut pop = Population::default();
        pop.women.adults = 1_000_000;
        pop.women.disabled = 100_000;
        let anonymous = [pop];
        let mut conditions = seed_pku(&anonymous, &[0], 500_000, 500_000).unwrap();
        let data = crate::disease_data::Diseases::parse(include_str!(
            "../../../assets/game/diseases.toml"
        ))
        .unwrap();
        seed_environmental(
            &anonymous,
            &data.environmental,
            &[500_000; 6],
            &mut conditions,
        )
        .unwrap();
        assert_eq!(
            conditions[0].ids(),
            [
                "bladder_stones",
                "cancer",
                "gout",
                "heart_disease",
                "pku_mark",
                "smoke_lung",
                "worn_joints"
            ]
        );
        let adult = conditions[0]
            .cell(5)
            .unwrap()
            .states()
            .map(<[u64]>::to_vec)
            .collect::<Vec<_>>();
        let disabled = conditions[0]
            .cell(7)
            .unwrap()
            .states()
            .map(<[u64]>::to_vec)
            .collect::<Vec<_>>();
        assert!((1600..=1800).contains(&adult[1][1]));
        assert!((7400..=7500).contains(&adult[5][1]));
        assert!((730..=760).contains(&disabled[5][1]));
        // The diet diseases start from their base rates: stones begun in childhood persist into adult women, and both
        // gout and heart disease have begun among them.
        assert!(adult[0][1] > 0 && adult[2][1] > 0 && adult[3][1] > 0);
        let before = conditions.clone();
        assert!(
            seed_environmental(
                &anonymous,
                &data.environmental,
                &[500_000; 6],
                &mut conditions
            )
            .is_none()
        );
        assert_eq!(conditions, before);
    }

    #[test]
    fn inherited_opening_keeps_copies_and_clinical_onset_distinct() {
        let mut pop = Population::default();
        pop.men.infants = 1_000_000;
        pop.men.adults = 1_000_000;
        pop.men.elders = 1_000_000;
        pop.women.adults = 1_000_000;
        pop.women.elders = 1_000_000;
        let anonymous = [pop];
        let allele = std::collections::BTreeMap::from([
            ("bleeder".into(), 200_000),
            ("cystic_fibrosis".into(), 20_000_000),
            ("g6pd_deficiency".into(), 0),
            ("sickle_cell".into(), 0),
            ("thalassaemia".into(), 0),
            ("haemochromatosis".into(), 110_000_000),
        ]);
        let mut conditions = seed_pku(&anonymous, &[0], 500_000, 500_000).unwrap();
        seed_genetic(
            &anonymous,
            std::slice::from_ref(&allele),
            &[500_000; 5],
            &mut conditions,
        )
        .unwrap();
        seed_haemochromatosis(
            &anonymous,
            &[allele],
            [6000, 600],
            500_000,
            500_000,
            &mut conditions,
        )
        .unwrap();
        let state = &conditions[0];
        let row = |cell, name: &str| {
            let index = state.ids().iter().position(|id| id == name).unwrap();
            state
                .cell(cell)
                .unwrap()
                .states()
                .nth(index)
                .unwrap()
                .to_vec()
        };
        assert!((70..=75).contains(&row(0, "cystic_fibrosis")[1]));
        assert!((35..=45).contains(&row(4, "bleeder")[1]));
        assert!((8..=12).contains(&row(8, "bleeder")[1]));
        let adult = row(4, "haemochromatosis");
        assert_eq!(adult[1] + adult[2], 12_100);
        assert!((500..=550).contains(&adult[2]));
        let elder = row(8, "haemochromatosis");
        assert!((630..=670).contains(&elder[2]));
        assert!((50..=60).contains(&row(5, "haemochromatosis")[2]));
        assert!((64..=72).contains(&row(9, "haemochromatosis")[2]));
        assert_eq!(row(4, "g6pd_deficiency")[1], 0);
    }
}
