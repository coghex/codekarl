//! The body in pops (CK-459): the childhood record and the height offset it gives.
//!
//! A pop's children eat what the household eats. A running mean of the daily food part and the protein share, moved
//! only on days the pop feeds children, sets the height offset people carry into adulthood (§1). Everything is whole
//! numbers; the record is kept in millionths of a per-mille.

use ck_sim::{Canonical, CanonicalError, Reader};
use serde::Deserialize;

/// Authored body coefficients (CK-459 §6 "Data").
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct BodyRules {
    /// Years of childhood: the record moves `1 / (years × 365)` of the way to the day's values.
    pub childhood_years: u32,
    /// The food part, in per-mille, at which the offset is zero.
    pub food_reference_pm: i64,
    /// Thousandths of a centimetre of height per per-mille of food part above the reference.
    pub food_milli_cm_per_pm: i64,
    /// The protein share of kcal, in per-mille, at which the offset is zero.
    pub protein_reference_pm: i64,
    /// Thousandths of a centimetre of height per per-mille of protein share above the reference.
    pub protein_milli_cm_per_pm: i64,
    /// The lowest offset, in thousandths of a centimetre (not above 0).
    pub offset_low_milli_cm: i64,
    /// The highest offset, in thousandths of a centimetre (not below 0).
    pub offset_high_milli_cm: i64,
    /// The lowest job activity (average MET) of a heavy job; the next level down, `moderate_met`, is moderate.
    pub heavy_met: u16,
    /// The lowest job activity (average MET) of a moderate job.
    pub moderate_met: u16,
    /// A strength target above the baseline, in thousandths, for well-fed heavy workers.
    pub strength_up_milli: i64,
    /// A strength target below the baseline, in thousandths, for the thin and the idle.
    pub strength_down_milli: i64,
    /// The share of a cell's people in heavy jobs, in per-mille, that earns the upper target.
    pub heavy_share_pm: u64,
    /// The pop's protein share, in per-mille of kcal, the upper target must exceed.
    pub protein_pm: u16,
    /// The weight, in per-mille of baseline, the upper target needs at least.
    pub weight_up_pm: i64,
    /// The weight, in per-mille of baseline, below which the lower target applies.
    pub weight_down_pm: i64,
    /// The share of a cell's people employed, in per-mille, below which the lower target applies.
    pub employed_min_pm: u64,
    /// Strength points a year toward the target, in thousandths of a point.
    pub strength_drift_milli_year: i64,
    /// The top of the strength scale, in thousandths (a higher baseline stays at most at itself).
    pub strength_scale_milli: i64,
    /// A heavy job's output factor change per strength point above the effective baseline, in per-mille.
    pub factor_pm_per_point: i64,
    /// The lowest heavy-job output factor, in per-mille.
    pub factor_min_pm: i64,
    /// The highest heavy-job output factor, in per-mille.
    pub factor_max_pm: i64,
    /// The weight, in per-mille of baseline, from which a cell is obese.
    pub obese_pm: i64,
    /// A heavy job's output, in per-mille, for the share of its workers from obese cells.
    pub obese_output_pm: i64,
    /// A mother from an obese cell's death at a delivery, in per-mille of the ordinary rate.
    pub obese_delivery_pm: u16,
    /// Heart disease: the weight factor as `[weight per-mille, factor per-mille]` points, linear between and held outside.
    pub heart_weight_points: Vec<[i64; 2]>,
    /// Heart disease: the factor, in per-mille, when fewer than half a cell's people do heavy or moderate work.
    pub heart_idle_pm: u16,
    /// Heart disease: salt eaten, in grams a person a day, above which the salt factor applies.
    pub heart_salt_g: u16,
    /// Heart disease: the salt factor, in per-mille.
    pub heart_salt_pm: u16,
    /// Heart disease: the factor for men, in per-mille.
    pub heart_men_pm: u16,
    /// Gout: the weight factor points, as for heart disease.
    pub gout_weight_points: Vec<[i64; 2]>,
    /// Gout: the factor for women, in per-mille.
    pub gout_women_pm: u16,
    /// Gout: added to the factor, in per-mille, for the whole meal's kcal from meat and alcohol.
    pub gout_meat_alcohol_pm: u16,
    /// Bladder stones: the factor, in per-mille, when calcium and protein are both low.
    pub stones_pm: u16,
    /// Bladder stones: the calcium status, in per-mille, below which the factor can apply.
    pub stones_calcium_pm: u16,
    /// Bladder stones: the protein share of kcal, in per-mille, below which the factor can apply.
    pub stones_protein_pm: u16,
    /// The goods counted as meat for gout.
    pub meat_goods: Vec<String>,
    /// The goods counted as alcohol for gout.
    pub alcohol_goods: Vec<String>,
    /// The generation roles whose characters do labouring work (CK-459 §2.5); none today.
    pub labouring_roles: Vec<String>,
    /// Display (CK-459 §5): the share of adult men with gout, in per-mille, from which "gout among the men" is shown.
    pub gout_men_pm: u16,
    /// Display: how far above its genetic height, in thousandths of a centimetre, an adult cell is "tall".
    pub tall_milli_cm: i64,
    /// Display: how far above its baseline, in thousandths of a point, an adult cell is "strong".
    pub strong_milli: i64,
    /// Display: the childhood height offset, in thousandths of a centimetre, at or below which a pop is "stunted".
    pub stunted_milli_cm: i64,
}

impl Default for BodyRules {
    fn default() -> Self {
        Self {
            childhood_years: 9,
            food_reference_pm: 900,
            food_milli_cm_per_pm: 30,
            protein_reference_pm: 120,
            protein_milli_cm_per_pm: 20,
            offset_low_milli_cm: -8_000,
            offset_high_milli_cm: 2_000,
            heavy_met: 4,
            moderate_met: 3,
            strength_up_milli: 2_000,
            strength_down_milli: 3_000,
            heavy_share_pm: 500,
            protein_pm: 120,
            weight_up_pm: 900,
            weight_down_pm: 850,
            employed_min_pm: 200,
            strength_drift_milli_year: 1_000,
            strength_scale_milli: 20_000,
            factor_pm_per_point: 50,
            factor_min_pm: 850,
            factor_max_pm: 1_100,
            obese_pm: 1_250,
            obese_output_pm: 900,
            obese_delivery_pm: 1_300,
            heart_weight_points: vec![[1000, 1000], [1200, 1500], [1400, 2500]],
            heart_idle_pm: 1_300,
            heart_salt_g: 15,
            heart_salt_pm: 1_300,
            heart_men_pm: 1_500,
            gout_weight_points: vec![[1000, 1000], [1200, 1500]],
            gout_women_pm: 200,
            gout_meat_alcohol_pm: 3_000,
            stones_pm: 3_000,
            stones_calcium_pm: 400,
            stones_protein_pm: 80,
            meat_goods: ["beef", "pork", "mutton", "bird_game"]
                .map(String::from)
                .to_vec(),
            alcohol_goods: ["ale", "mead", "wine"].map(String::from).to_vec(),
            labouring_roles: Vec::new(),
            gout_men_pm: 50,
            tall_milli_cm: 1_000,
            strong_milli: 1_000,
            stunted_milli_cm: -3_000,
        }
    }
}

impl BodyRules {
    /// The ceiling of a job's filled places against its capacity, in per-mille: the highest heavy-job factor.
    #[must_use]
    pub fn ceiling_pm(&self) -> u64 {
        u64::try_from(self.factor_max_pm).unwrap_or(1000).max(1000)
    }

    /// Whether the divisors and bounds are usable.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.childhood_years > 0
            && self.food_reference_pm >= 0
            && self.protein_reference_pm >= 0
            && self.food_milli_cm_per_pm >= 0
            && self.protein_milli_cm_per_pm >= 0
            && self.offset_low_milli_cm <= 0
            && self.offset_high_milli_cm >= 0
            && self.moderate_met <= self.heavy_met
            && self.strength_up_milli >= 0
            && self.strength_down_milli >= 0
            && self.heavy_share_pm <= 1000
            && self.employed_min_pm <= 1000
            && self.strength_drift_milli_year >= 0
            && self.strength_scale_milli >= 1_000
            && self.factor_pm_per_point >= 0
            && 0 < self.factor_min_pm
            && self.factor_min_pm <= 1_000
            && self.factor_max_pm >= 1_000
            && self.factor_max_pm <= 4_000
            && self.obese_pm >= 1_000
            && (0..=1_000).contains(&self.obese_output_pm)
            && self.obese_delivery_pm >= 1_000
            && [&self.heart_weight_points, &self.gout_weight_points]
                .iter()
                .all(|points| {
                    !points.is_empty() && points.windows(2).all(|pair| pair[0][0] < pair[1][0])
                })
    }
}

/// The pop's genetic height for one sex, in thousandths of a centimetre, with the women's offset and the floor.
#[must_use]
pub fn genetic_height_milli_cm(
    rules: &crate::Rules,
    genetics: &crate::PopGenetics,
    woman: bool,
) -> i64 {
    let offset = if woman {
        rules.genetics.female_offset(0)
    } else {
        0
    };
    crate::genetics::clamp_attribute(0, genetics.mean[0].saturating_add(offset))
}

/// The pop's genetic height for one sex in whole millimetres, to the nearest.
#[must_use]
pub fn genetic_height_mm(rules: &crate::Rules, genetics: &crate::PopGenetics, woman: bool) -> i64 {
    let milli = i128::from(genetic_height_milli_cm(rules, genetics, woman));
    i64::try_from(crate::genetics::round_div(milli, 100)).unwrap_or(i64::MAX)
}

/// The pop's genetic body mass for one sex, in thousandths of a kilogram, with the women's offset and the floor.
#[must_use]
pub fn genetic_baseline_milli_kg(
    rules: &crate::Rules,
    genetics: &crate::PopGenetics,
    woman: bool,
) -> i64 {
    let offset = if woman {
        rules.genetics.female_offset(1)
    } else {
        0
    };
    crate::genetics::clamp_attribute(1, genetics.mean[1].saturating_add(offset))
}

/// The pop's genetic strength for one sex in thousandths on the 1 to 20 scale: the effective baseline `b`, at least 1
/// (CK-459 §2.6).
#[must_use]
pub fn genetic_strength_milli(
    rules: &crate::Rules,
    genetics: &crate::PopGenetics,
    woman: bool,
) -> i64 {
    let offset = if woman {
        rules.genetics.female_offset(2)
    } else {
        0
    };
    crate::genetics::clamp_attribute(2, genetics.mean[2].saturating_add(offset))
}

/// The height of a pop's people of one sex, in whole millimetres: the inherited height plus the childhood record's
/// offset of the day (held between the authored limits), to the nearest millimetre (CK-538 rule 7). Nobody's height is
/// saved: a pop that is well fed drifts taller as a whole, and one that is badly fed shorter.
#[must_use]
pub fn height_mm(
    rules: &crate::Rules,
    genetics: &crate::PopGenetics,
    record: &ChildhoodRecord,
    woman: bool,
) -> Option<i64> {
    let offset = record.height_offset_milli_cm(&rules.body)?;
    i64::try_from(crate::genetics::round_div(
        i128::from(genetic_height_milli_cm(rules, genetics, woman)) + i128::from(offset),
        100,
    ))
    .ok()
}

/// A group's normal weight in whole grams (CK-538 rule 5): an infant's and a child's the authored kilograms, and an
/// adult, disabled or elder person's the inherited mass of their sex times the square of their height over the
/// inherited height, rounded once. `cell` is the group's index, the stage times two plus one for a woman.
#[must_use]
pub fn normal_g(
    rules: &crate::Rules,
    genetics: &crate::PopGenetics,
    body: &crate::weight::CellWeights,
    cell: usize,
) -> Option<i64> {
    let kg = |value: u16| i64::from(value).checked_mul(1000);
    match cell / 2 {
        0 => kg(rules.food_energy.infant_baseline_kg),
        1 => kg(rules.food_energy.child_baseline_kg),
        _ => {
            let woman = cell % 2 == 1;
            let genetic = i128::from(genetic_height_mm(rules, genetics, woman));
            let measured = i128::from(height_mm(rules, genetics, &body.childhood, woman)?);
            let height = if measured > 0 { measured } else { genetic };
            let mass = i128::from(genetic_baseline_milli_kg(rules, genetics, woman));
            let numerator = mass.checked_mul(height)?.checked_mul(height)?;
            let denominator = genetic.checked_mul(genetic)?;
            if denominator == 0 {
                return None;
            }
            i64::try_from(crate::genetics::round_div(numerator, denominator)).ok()
        }
    }
}

/// The pop's share: the man's weight over his normal weight, in whole millionths, rounded down (CK-538 rule 5).
#[must_use]
pub fn share_millionths(
    rules: &crate::Rules,
    genetics: &crate::PopGenetics,
    body: &crate::weight::CellWeights,
) -> Option<i64> {
    let normal = normal_g(rules, genetics, body, 4)?;
    if normal <= 0 {
        return None;
    }
    i64::try_from((i128::from(body.grams) * 1_000_000).div_euclid(i128::from(normal))).ok()
}

/// The pop's share in whole billionths, rounded to the nearest, for the disease factors that read a weight to that
/// precision.
#[must_use]
pub fn share_billionths(
    rules: &crate::Rules,
    genetics: &crate::PopGenetics,
    body: &crate::weight::CellWeights,
) -> Option<i64> {
    let normal = normal_g(rules, genetics, body, 4)?;
    if normal <= 0 {
        return None;
    }
    i64::try_from(crate::genetics::round_div(
        i128::from(body.grams) * 1_000_000_000,
        i128::from(normal),
    ))
    .ok()
}

/// A weight averaged by head count as shares and set on a normal weight (CK-538 rule 11): `count_a` people at `grams_a` of
/// their normal weight `normal_a`, and `count_b` at `grams_b` of `normal_b`, set on `new_normal`, rounded once. The two
/// normal weights are cancelled by their greatest common divisor before the products, which are checked, so an answer
/// that fits is not refused for an intermediate; none that does not fit is wrapped.
#[must_use]
pub fn joined_grams(
    new_normal: i64,
    (count_a, grams_a, normal_a): (u64, i64, i64),
    (count_b, grams_b, normal_b): (u64, i64, i64),
) -> Option<i64> {
    if new_normal <= 0 || normal_a <= 0 || normal_b <= 0 {
        return None;
    }
    let (mut x, mut y) = (normal_a, normal_b);
    while y != 0 {
        (x, y) = (y, x % y);
    }
    let a_reduced = i128::from(normal_a / x);
    let b_reduced = i128::from(normal_b / x);
    let weighted = i128::from(count_a)
        .checked_mul(i128::from(grams_a))?
        .checked_mul(b_reduced)?
        .checked_add(
            i128::from(count_b)
                .checked_mul(i128::from(grams_b))?
                .checked_mul(a_reduced)?,
        )?;
    let denominator = i128::from(count_a)
        .checked_add(i128::from(count_b))?
        .checked_mul(a_reduced)?
        .checked_mul(i128::from(normal_b))?;
    i64::try_from(crate::food_energy::nearest(
        weighted.checked_mul(i128::from(new_normal))?,
        denominator,
    )?)
    .ok()
}

/// What a person of a group weighs in whole grams: the group's normal weight times the pop's share, rounded once
/// (CK-538 rule 5).
#[must_use]
pub fn group_grams(
    rules: &crate::Rules,
    genetics: &crate::PopGenetics,
    body: &crate::weight::CellWeights,
    cell: usize,
) -> Option<i64> {
    if cell == 4 {
        return Some(body.grams);
    }
    let man = normal_g(rules, genetics, body, 4)?;
    if man <= 0 {
        return None;
    }
    let group = normal_g(rules, genetics, body, cell)?;
    i64::try_from(crate::genetics::round_div(
        i128::from(body.grams).checked_mul(i128::from(group))?,
        i128::from(man),
    ))
    .ok()
}

/// The man's least weight at the authored minimum body mass index for his height, in grams, rounded up
/// (CK-538 rule 6).
#[must_use]
pub fn floor_g(
    rules: &crate::Rules,
    genetics: &crate::PopGenetics,
    body: &crate::weight::CellWeights,
) -> Option<i64> {
    crate::weight::minimum_g(
        rules.food_energy.minimum_bmi,
        height_mm(rules, genetics, &body.childhood, false)?,
    )
}

/// Keep the man's share of his normal weight when that weight has moved from `old_normal` (CK-538 rule 8): the grams
/// become `grams x new normal / old normal`, rounded once. Returns none without change for unusable inputs.
#[must_use]
pub fn rescale(
    rules: &crate::Rules,
    genetics: &crate::PopGenetics,
    body: &mut crate::weight::CellWeights,
    old_normal: i64,
) -> Option<()> {
    if old_normal <= 0 {
        return None;
    }
    let new = normal_g(rules, genetics, body, 4)?;
    body.grams = i64::try_from(crate::genetics::round_div(
        i128::from(body.grams).checked_mul(i128::from(new))?,
        i128::from(old_normal),
    ))
    .ok()?;
    Some(())
}

/// Move the childhood record one day and keep the man's share (CK-459 section 1.1, CK-538 rule 8). The caller calls
/// this only on a day the pop feeds children. Returns false without change for unusable rules.
#[must_use]
pub fn record_day(
    rules: &crate::Rules,
    genetics: &crate::PopGenetics,
    body: &mut crate::weight::CellWeights,
    food_pm: u16,
    protein_pm: u16,
) -> bool {
    let Some(old) = normal_g(rules, genetics, body, 4) else {
        return false;
    };
    let mut next = body.clone();
    if !next.childhood.day(&rules.body, food_pm, protein_pm)
        || rescale(rules, genetics, &mut next, old).is_none()
    {
        return false;
    }
    *body = next;
    true
}

/// The pop's strength gap: the man's strength less his inherited strength, in 365ths of a thousandth of a point
/// (CK-538 rules 10 and 11).
#[must_use]
pub fn strength_gap_units(
    rules: &crate::Rules,
    genetics: &crate::PopGenetics,
    body: &crate::weight::CellWeights,
) -> i64 {
    body.strength_units
        - genetic_strength_milli(rules, genetics, false) * crate::weight::STRENGTH_UNITS
}

/// Whether a pop's share, in whole millionths of its normal weight, is obese (CK-459 section 3.1).
#[must_use]
pub fn is_obese(rules: &BodyRules, share_millionths: i64) -> bool {
    share_millionths >= rules.obese_pm * 1000
}

/// A job's activity: the whole sum of its methods' METs over its whole count of places (CK-538 rule 12). The
/// places-weighted mean MET is `sum / places`; nothing is divided until the burn formula uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activity {
    /// The sum over the places of their methods' METs.
    pub sum: u64,
    /// The places, at least one.
    pub places: u64,
}

/// How heavy a job's pooled activity is: true at or above the heavy level.
#[must_use]
pub fn is_heavy(rules: &BodyRules, activity: Activity) -> bool {
    u128::from(activity.sum) >= u128::from(rules.heavy_met) * u128::from(activity.places)
}

/// A strength target in thousandths for the pop (CK-538 rule 9): the baseline plus two for a well-fed pop of heavy
/// workers, minus three for a thin or idle one, else the baseline, held between 1 and the top of the scale (or the
/// baseline if that is higher). `people` is the staff pool.
#[must_use]
pub fn strength_target_milli(
    rules: &BodyRules,
    baseline_milli: i64,
    people: u64,
    employed: u64,
    heavy: u64,
    protein_pm: u16,
    share_millionths: i64,
) -> i64 {
    let half = u128::from(heavy) * 1000 >= u128::from(people) * u128::from(rules.heavy_share_pm);
    let idle = u128::from(employed) * 1000 < u128::from(people) * u128::from(rules.employed_min_pm);
    let target =
        if half && protein_pm > rules.protein_pm && share_millionths >= rules.weight_up_pm * 1000 {
            baseline_milli + rules.strength_up_milli
        } else if share_millionths < rules.weight_down_pm * 1000 || idle {
            baseline_milli - rules.strength_down_milli
        } else {
            baseline_milli
        };
    target.clamp(1_000, rules.strength_scale_milli.max(baseline_milli))
}

/// The exact output factor of each of a building's job pools for the morning (CK-459 section 2.4, CK-538 rule 10): 1
/// for a light or moderate job, and for a heavy job `1 + 0.05 x gap`, held between 0.85 and 1.10, where `gap` is the
/// mean of the man's strength less his baseline, in points, over the pops its workers come from, weighted by each
/// pop's men and women in the job; then multiplied by 0.9 for the share of those workers from obese pops (section 3.2).
/// Strength is as saved by the previous noon. The workers are those present in the morning's snapshot (`crews`; a job
/// with no entry is read at its held crew). `None` for an inconsistent building.
#[must_use]
pub(crate) fn production_factors(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    building_index: usize,
    pools: &[crate::JobPool],
    crews: &crate::daily_production::PresentCrews,
) -> Option<Vec<ck_sim::exact_ratio::ExactRatio>> {
    production_factors_for(
        rules,
        &place.pops,
        place.buildings.get(building_index)?,
        pools,
        Some((u32::try_from(building_index).ok()?, crews)),
    )
}

/// [`production_factors`] for a given building crew, such as a candidate a forecast values: its existing or transferred workers
/// by their own pops' strength as saved (a worker not yet hired is not in `building`'s employment, so counts as one).
/// `present` gives the building's index and the morning's present crews; a forecast passes `None` and values the held crew.
#[must_use]
pub(crate) fn production_factors_for(
    rules: &crate::Rules,
    pops: &[crate::PopState],
    building: &crate::BuildingState,
    pools: &[crate::JobPool],
    present: Option<(u32, &crate::daily_production::PresentCrews)>,
) -> Option<Vec<ck_sim::exact_ratio::ExactRatio>> {
    use ck_sim::exact_ratio::ExactRatio;
    let body = &rules.body;
    let one = ExactRatio::ONE;
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == building.kind)?;
    let levels = crate::working_method_levels(building).ok()?;
    let mut result = Vec::with_capacity(pools.len());
    for pool in pools {
        // A job is heavy at the places-weighted activity of the methods that staff it.
        let heavy = crate::food_energy::pooled_activity(definition, &levels, &pool.job.id)
            .is_some_and(|activity| is_heavy(body, activity));
        if !heavy {
            result.push(one.clone());
            continue;
        }
        let mut weight = 0_u128;
        let mut obese = 0_u128;
        let mut gap_units = 0_i128;
        for (pop_index, employment) in building.employment.iter().enumerate() {
            let Some(counts) = employment.sex_jobs.get(&pool.job.id) else {
                continue;
            };
            let pop = pops.get(pop_index)?;
            let crew = present
                .and_then(|(index, crews)| {
                    crews.get(&(index, u32::try_from(pop_index).ok()?, pool.job.id.clone()))
                })
                .map_or([counts.men, counts.women], |crew| *crew);
            let count = crew[0].checked_add(crew[1])?;
            if count == 0 {
                continue;
            }
            gap_units = gap_units.checked_add(i128::from(count).checked_mul(i128::from(
                strength_gap_units(rules, &pop.genetics, &pop.cell_weights),
            ))?)?;
            weight = weight.checked_add(u128::from(count))?;
            if is_obese(
                body,
                share_millionths(rules, &pop.genetics, &pop.cell_weights)?,
            ) {
                obese = obese.checked_add(u128::from(count))?;
            }
        }
        if weight == 0 {
            result.push(one.clone());
            continue;
        }
        // The gap in points: units are 365ths of a thousandth of a point.
        let gap = ExactRatio::new(
            gap_units.into(),
            (i128::try_from(weight).ok()? * i128::from(crate::weight::STRENGTH_UNITS) * 1000)
                .into(),
        );
        let raw = &one + gap * ExactRatio::from_signed(i128::from(body.factor_pm_per_point), 1000);
        let low = ExactRatio::from_signed(i128::from(body.factor_min_pm), 1000);
        let high = ExactRatio::from_signed(i128::from(body.factor_max_pm), 1000);
        let clamped = raw.max(low).min(high);
        let share = ExactRatio::from_unsigned(obese, weight);
        let penalty = ExactRatio::from_signed(i128::from(1000 - body.obese_output_pm), 1000);
        result.push(clamped * (&one - penalty * share));
    }
    Some(result)
}

/// A character's strength target in thousandths (CK-459 section 2.5): a character has no economy job, so employment
/// is never read. `b - 3` below the thin weight; `b + 2` only for a labouring role with protein and weight above their
/// marks; otherwise `b`; held between 1 and the top of the scale (or `b` if higher).
#[must_use]
pub fn character_strength_target_milli(
    rules: &BodyRules,
    baseline_milli: i64,
    labouring: bool,
    protein_pm: u16,
    weight_millionths: i64,
) -> i64 {
    let target = if weight_millionths < rules.weight_down_pm * 1000 {
        baseline_milli - rules.strength_down_milli
    } else if labouring
        && protein_pm > rules.protein_pm
        && weight_millionths >= rules.weight_up_pm * 1000
    {
        baseline_milli + rules.strength_up_milli
    } else {
        baseline_milli
    };
    target.clamp(1_000, rules.strength_scale_milli.max(baseline_milli))
}

/// One day's move of a strength held in 365ths of a thousandth toward a target in thousandths: a point a year, whole units.
#[must_use]
pub fn strength_step_units(rules: &BodyRules, current_units: i64, target_milli: i64) -> i64 {
    let target = target_milli.saturating_mul(crate::weight::STRENGTH_UNITS);
    let step = rules.strength_drift_milli_year;
    if target > current_units {
        current_units.saturating_add(step).min(target)
    } else {
        current_units.saturating_sub(step).max(target)
    }
}

/// One noon's strength drift for the pop (CK-538 rule 9): the man's strength moves a point a year toward one target
/// for the pop, in whole units with no carry, read from its staff pool (the men and women of the feeding cohort,
/// `counts`, with `jobs` its staffed activities; see `food_energy::household_staffing`). With nobody in the pool
/// there is no target and the strength does not step.
///
/// Returns false without change for unusable rules or arithmetic.
#[must_use]
pub fn strength_day(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
    counts: &[u64; 10],
    jobs: &[crate::food_energy::StaffedActivity],
) -> bool {
    use crate::weight::STRENGTH_UNITS;
    if !rules.body.valid() {
        return false;
    }
    let pool = counts[4] + counts[5];
    if pool == 0 {
        return true;
    }
    let mut employed = 0_u64;
    let mut heavy = 0_u64;
    for job in jobs {
        let people = job.people[0] + job.people[1];
        employed = match employed.checked_add(people) {
            Some(value) => value,
            None => return false,
        };
        if is_heavy(&rules.body, job.activity) {
            heavy = match heavy.checked_add(people) {
                Some(value) => value,
                None => return false,
            };
        }
    }
    let Some(share) = share_millionths(rules, &pop.genetics, &pop.cell_weights) else {
        return false;
    };
    let baseline = genetic_strength_milli(rules, &pop.genetics, false);
    let target = strength_target_milli(
        &rules.body,
        baseline,
        pool,
        employed,
        heavy,
        pop.consumption.protein_pm,
        share,
    ) * STRENGTH_UNITS;
    // A point a year in thousandths is `drift / 365` a day: exactly `drift` units of a 365th of a thousandth.
    let step = rules.body.strength_drift_milli_year;
    let current = pop.cell_weights.strength_units;
    pop.cell_weights.strength_units = if target > current {
        (current + step).min(target)
    } else {
        (current - step).max(target)
    };
    true
}

/// Millionths of a per-mille in one per-mille.
const UNIT: i128 = 1_000_000;

/// `numerator / denominator` to the nearest integer, ties toward zero. The denominator is positive.
fn round_half_toward_zero(numerator: i128, denominator: i128) -> i128 {
    let negative = numerator < 0;
    let n = numerator.unsigned_abs();
    let d = denominator.unsigned_abs();
    let quotient = n / d;
    let remainder = n % d;
    let rounded = if remainder > d - remainder {
        quotient + 1
    } else {
        quotient
    };
    let signed = i128::try_from(rounded).unwrap_or(i128::MAX);
    if negative { -signed } else { signed }
}

/// A pop's childhood record: the running means of the daily food part and of the protein share, in millionths of a
/// per-mille.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChildhoodRecord {
    food_upm: i64,
    protein_upm: i64,
}

impl Default for ChildhoodRecord {
    fn default() -> Self {
        Self::seeded(1000, 120)
    }
}

impl ChildhoodRecord {
    /// A record at one food part and one protein share, both in per-mille.
    #[must_use]
    pub fn seeded(food_pm: u16, protein_pm: u16) -> Self {
        Self {
            food_upm: i64::from(food_pm) * 1_000_000,
            protein_upm: i64::from(protein_pm) * 1_000_000,
        }
    }

    /// The food part, in per-mille and millionths (a rational for display and tests).
    #[must_use]
    pub const fn food_upm(&self) -> i64 {
        self.food_upm
    }

    /// The protein share, in per-mille and millionths.
    #[must_use]
    pub const fn protein_upm(&self) -> i64 {
        self.protein_upm
    }

    /// Move the record one day toward the day's values. The caller calls this only on a day the pop feeds children;
    /// a day with no food eaten passes zero for both. Returns false without change for unusable rules.
    pub fn day(&mut self, rules: &BodyRules, food_pm: u16, protein_pm: u16) -> bool {
        if !rules.valid() {
            return false;
        }
        let days = i128::from(rules.childhood_years) * 365;
        let step = |old: i64, value: u16| -> Option<i64> {
            let target = i128::from(value) * UNIT;
            let next = i128::from(old) + round_half_toward_zero(target - i128::from(old), days);
            i64::try_from(next).ok()
        };
        let (Some(food), Some(protein)) = (
            step(self.food_upm, food_pm),
            step(self.protein_upm, protein_pm),
        ) else {
            return false;
        };
        self.food_upm = food;
        self.protein_upm = protein;
        true
    }

    /// The head-count-weighted record of two groups forming one pop, each value rounded to the unit (CK-538 rule 11).
    #[must_use]
    pub fn blend(&self, mine: u64, other: &Self, theirs: u64) -> Option<Self> {
        let total = i128::from(mine).checked_add(i128::from(theirs))?;
        if total == 0 {
            return Some(*self);
        }
        let mix = |a: i64, b: i64| -> Option<i64> {
            let sum = i128::from(a)
                .checked_mul(i128::from(mine))?
                .checked_add(i128::from(b).checked_mul(i128::from(theirs))?)?;
            i64::try_from(crate::genetics::round_div(sum, total)).ok()
        };
        Some(Self {
            food_upm: mix(self.food_upm, other.food_upm)?,
            protein_upm: mix(self.protein_upm, other.protein_upm)?,
        })
    }

    /// The height offset of someone leaving childhood now, in thousandths of a centimetre: the record's distance from
    /// the references, held between the bounds, rounded once to the nearest thousandth (ties toward zero).
    #[must_use]
    pub fn height_offset_milli_cm(&self, rules: &BodyRules) -> Option<i64> {
        if !rules.valid() {
            return None;
        }
        let food = (i128::from(self.food_upm) - i128::from(rules.food_reference_pm) * UNIT)
            * i128::from(rules.food_milli_cm_per_pm);
        let protein = (i128::from(self.protein_upm)
            - i128::from(rules.protein_reference_pm) * UNIT)
            * i128::from(rules.protein_milli_cm_per_pm);
        let exact = round_half_toward_zero(food + protein, UNIT);
        i64::try_from(exact.clamp(
            i128::from(rules.offset_low_milli_cm),
            i128::from(rules.offset_high_milli_cm),
        ))
        .ok()
    }
}

impl Canonical for ChildhoodRecord {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.food_upm.encode(out)?;
        self.protein_upm.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            food_upm: i64::decode(input)?,
            protein_upm: i64::decode(input)?,
        })
    }
}

#[cfg(test)]
mod tests;
