//! Choosing anonymous hands for an away assignment.

use crate::SexCounts;
use crate::population::Sex;

/// One job's anonymous at-home workers available to depart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvailableJob {
    /// Building order and stable identifier.
    pub building: u32,
    /// Job identifier.
    pub job: String,
    /// Job order within the building.
    pub order: u32,
    /// Committed offer used to choose a job within the building.
    pub offer: u64,
    /// Managers are chosen only after ordinary workers.
    pub manager: bool,
    /// At-home workers, excluding already held places.
    pub people: SexCounts,
}

/// A selected group of same-sex people who leave from the same job or unemployment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedHands {
    /// Building and job, absent for unemployed people.
    pub job: Option<(u32, String)>,
    /// Sex of the selected people.
    pub sex: Sex,
    /// Number selected.
    pub count: u64,
}

/// Choose free anonymous hands, unemployed first, then ordinary jobs and finally managers.
/// Returns none without mutation when the input is inconsistent or too small.
#[must_use]
pub fn select(free: &SexCounts, jobs: &[AvailableJob], count: u64) -> Option<Vec<SelectedHands>> {
    let mut employed = SexCounts::default();
    for job in jobs {
        employed.men = employed.men.checked_add(job.people.men)?;
        employed.women = employed.women.checked_add(job.people.women)?;
    }
    let unemployed = SexCounts {
        men: free.men.checked_sub(employed.men)?,
        women: free.women.checked_sub(employed.women)?,
    };
    if count > free.men.checked_add(free.women)? {
        return None;
    }
    let mut result = Vec::new();
    let without_job = count.min(unemployed.men.checked_add(unemployed.women)?);
    let shares = crate::largest_remainder(without_job, &[unemployed.men, unemployed.women]).ok()?;
    if shares[0] > 0 {
        result.push(SelectedHands {
            job: None,
            sex: Sex::Man,
            count: shares[0],
        });
    }
    if shares[1] > 0 {
        result.push(SelectedHands {
            job: None,
            sex: Sex::Woman,
            count: shares[1],
        });
    }
    let mut left = count - without_job;
    let mut remaining = jobs
        .iter()
        .map(|job| job.people.men.checked_add(job.people.women))
        .collect::<Option<Vec<_>>>()?;
    let mut selected = vec![0_u64; jobs.len()];
    let mut runs = Vec::<(usize, u64)>::new();
    while left > 0 {
        let managers = !jobs
            .iter()
            .enumerate()
            .any(|(i, job)| !job.manager && remaining[i] > 0);
        let mut buildings = std::collections::BTreeMap::<u32, u64>::new();
        for (i, job) in jobs
            .iter()
            .enumerate()
            .filter(|(i, job)| job.manager == managers && remaining[*i] > 0)
        {
            let entry = buildings.entry(job.building).or_default();
            *entry = entry.checked_add(remaining[i])?;
        }
        let building = buildings
            .into_iter()
            .max_by(|(a, left), (b, right)| left.cmp(right).then_with(|| b.cmp(a)))?
            .0;
        let job_index = jobs
            .iter()
            .enumerate()
            .filter(|(i, job)| {
                job.building == building && job.manager == managers && remaining[*i] > 0
            })
            .min_by_key(|(_, job)| (job.offer, job.order))
            .map(|(i, _)| i)?;
        remaining[job_index] -= 1;
        selected[job_index] += 1;
        if let Some((_, amount)) = runs.last_mut().filter(|(last, _)| *last == job_index) {
            *amount += 1;
        } else {
            runs.push((job_index, 1));
        }
        left -= 1;
    }
    let mut remaining_sexes = jobs
        .iter()
        .zip(selected)
        .map(|(job, amount)| {
            crate::largest_remainder(amount, &[job.people.men, job.people.women])
                .ok()
                .map(|shares| [shares[0], shares[1]])
        })
        .collect::<Option<Vec<_>>>()?;
    for (index, amount) in runs {
        let job = &jobs[index];
        let available = &mut remaining_sexes[index];
        let shares = crate::largest_remainder(amount, available).ok()?;
        available[0] -= shares[0];
        available[1] -= shares[1];
        for (sex, count) in [(Sex::Man, shares[0]), (Sex::Woman, shares[1])] {
            if count > 0 {
                result.push(SelectedHands {
                    job: Some((job.building, job.job.clone())),
                    sex,
                    count,
                });
            }
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleaved_building_selection_keeps_departure_order() {
        let jobs = (0..2)
            .map(|building| AvailableJob {
                building,
                job: "field".into(),
                order: 0,
                offer: 1,
                manager: false,
                people: SexCounts { men: 2, women: 0 },
            })
            .collect::<Vec<_>>();
        let rows = select(&SexCounts { men: 4, women: 0 }, &jobs, 3).unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| row.job.as_ref().unwrap().0)
                .collect::<Vec<_>>(),
            [0, 1, 0]
        );
    }

    #[test]
    fn unemployed_leave_first_then_low_offer_job_and_managers_last() {
        let jobs = vec![
            AvailableJob {
                building: 0,
                job: "field".into(),
                order: 0,
                offer: 20,
                manager: false,
                people: SexCounts { men: 3, women: 1 },
            },
            AvailableJob {
                building: 0,
                job: "brewer".into(),
                order: 1,
                offer: 5,
                manager: false,
                people: SexCounts { men: 1, women: 1 },
            },
            AvailableJob {
                building: 1,
                job: "manager".into(),
                order: 0,
                offer: 1,
                manager: true,
                people: SexCounts { men: 1, women: 0 },
            },
        ];
        let free = SexCounts { men: 6, women: 4 };
        let chosen = select(&free, &jobs, 5).unwrap();
        assert_eq!(
            chosen
                .iter()
                .filter(|r| r.job.is_none())
                .map(|r| r.count)
                .sum::<u64>(),
            3
        );
        assert_eq!(
            chosen
                .iter()
                .filter(|r| r.job.as_ref().is_some_and(|(_, id)| id == "brewer"))
                .map(|r| r.count)
                .sum::<u64>(),
            2
        );
        assert!(
            chosen
                .iter()
                .all(|r| r.job.as_ref().is_none_or(|(_, id)| id != "manager"))
        );
        assert!(select(&free, &jobs, 11).is_none());
    }
}
