//! Employment records.

use crate::economy_state::PlaceState;
use crate::population::Sex;
use crate::{BTreeMap, Canonical, CanonicalError, Reader, encode_length};

/// Numbers of women and men employed in a job.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SexCounts {
    /// Women in the job.
    pub women: u64,
    /// Men in the job.
    pub men: u64,
}

impl SexCounts {
    /// The people of one sex.
    #[inline]
    #[must_use]
    pub fn of(&self, sex: Sex) -> u64 {
        match sex {
            Sex::Woman => self.women,
            Sex::Man => self.men,
        }
    }
}

impl Canonical for SexCounts {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.women.encode(out)?;
        self.men.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            women: u64::decode(input)?,
            men: u64::decode(input)?,
        })
    }
}

/// Employment for one pop in one building; owners are separate from producers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Employment {
    /// Employment per job, split by sex.
    pub sex_jobs: BTreeMap<String, SexCounts>,
    /// Workers by job id; mirrored between the pop and building.
    pub jobs: BTreeMap<String, u64>,
    /// Paid, producing workers (including harvest-labour workers flagged in `labour`).
    pub workers: u64,
    /// Saved harvest-labour shifts by job id (CK-475 §4.3); always a subset of `sex_jobs`.
    pub labour: BTreeMap<String, Vec<crate::contract_data::LabourShift>>,
}

impl Employment {
    /// Whether sex counts account for every job and every worker exactly once, and labour shifts fit inside `sex_jobs`.
    #[must_use]
    pub fn sex_totals_valid(&self) -> bool {
        if self.jobs.len() != self.sex_jobs.len() {
            return false;
        }
        let mut total = 0_u64;
        for (id, &count) in &self.jobs {
            let Some(split) = self.sex_jobs.get(id) else {
                return false;
            };
            if split.women.checked_add(split.men) != Some(count) {
                return false;
            }
            let Some(next) = total.checked_add(count) else {
                return false;
            };
            total = next;
        }
        total == self.workers && employment_labour_valid(self)
    }

    /// Labour workers of each sex in one job.
    #[must_use]
    pub fn labour_counts(&self, id: &str) -> SexCounts {
        let mut counts = SexCounts::default();
        if let Some(shifts) = self.labour.get(id) {
            for shift in shifts {
                match shift.sex {
                    Sex::Man => counts.men = counts.men.saturating_add(shift.count),
                    Sex::Woman => {
                        counts.women = counts.women.saturating_add(shift.count);
                    }
                }
            }
        }
        counts
    }

    /// Total labour workers in one job across both sexes.
    #[inline]
    #[must_use]
    pub fn labour_total(&self, id: &str) -> u64 {
        let counts = self.labour_counts(id);
        counts.men.saturating_add(counts.women)
    }

    /// Labour workers of one sex in one job.
    #[inline]
    #[must_use]
    pub fn labour_count(&self, id: &str, sex: Sex) -> u64 {
        let counts = self.labour_counts(id);
        match sex {
            Sex::Man => counts.men,
            Sex::Woman => counts.women,
        }
    }

    /// Total labour workers across every job in this employment record.
    #[must_use]
    pub fn total_labour_counts(&self) -> SexCounts {
        let mut total = SexCounts::default();
        for shifts in self.labour.values() {
            for shift in shifts {
                match shift.sex {
                    Sex::Man => total.men = total.men.saturating_add(shift.count),
                    Sex::Woman => total.women = total.women.saturating_add(shift.count),
                }
            }
        }
        total
    }

    /// Add harvest-labour workers to a job atomically, flagging their contract and service days.
    pub fn add_labour_shift(
        &mut self,
        id: &str,
        contract: u64,
        sex: Sex,
        remaining_days: u8,
        count: u64,
    ) -> bool {
        if contract == 0 || count == 0 {
            return false;
        }
        let mut next = self.clone();
        if !next.add_sex_job(id, sex, count) {
            return false;
        }
        let shifts = next.labour.entry(id.to_owned()).or_default();
        if let Some(existing) = shifts
            .iter_mut()
            .find(|s| s.contract == contract && s.sex == sex && s.remaining_days == remaining_days)
        {
            let Some(sum) = existing.count.checked_add(count) else {
                return false;
            };
            existing.count = sum;
        } else {
            shifts.push(crate::contract_data::LabourShift {
                contract,
                sex,
                remaining_days,
                count,
            });
            shifts.sort_by_key(|s| (s.contract, s.remaining_days, u8::from(s.sex == Sex::Woman)));
        }
        *self = next;
        true
    }

    /// Add workers of one sex to a job atomically.
    pub fn add_sex_job(&mut self, id: &str, sex: Sex, count: u64) -> bool {
        if count == 0 {
            return true;
        }
        let Some(workers) = self.workers.checked_add(count) else {
            return false;
        };
        let Some(total) = self.jobs.get(id).copied().unwrap_or(0).checked_add(count) else {
            return false;
        };
        let mut counts = self.sex_jobs.get(id).cloned().unwrap_or_default();
        let current = match sex {
            Sex::Woman => &mut counts.women,
            Sex::Man => &mut counts.men,
        };
        let Some(value) = current.checked_add(count) else {
            return false;
        };
        *current = value;
        self.workers = workers;
        self.jobs.insert(id.to_owned(), total);
        self.sex_jobs.insert(id.to_owned(), counts);
        true
    }

    /// Remove workers of one sex from a job atomically, preserving `labour <= sex_jobs`.
    /// Returns the number of removed workers that were harvest-labour workers.
    pub fn remove_sex_job_returning_labour(
        &mut self,
        id: &str,
        sex: Sex,
        count: u64,
    ) -> Option<u64> {
        if count == 0 {
            return Some(0);
        }
        let mut counts = self.sex_jobs.get(id).cloned()?;
        let current = match sex {
            Sex::Woman => &mut counts.women,
            Sex::Man => &mut counts.men,
        };
        let remaining_sex = current.checked_sub(count)?;
        let workers = self.workers.checked_sub(count)?;
        let total = self.jobs.get(id).copied()?.checked_sub(count)?;
        let labour_sex = self.labour_count(id, sex);
        let remove_labour = labour_sex.saturating_sub(remaining_sex);
        let mut next_labour = self.labour.clone();
        if remove_labour > 0 {
            let shifts = next_labour.get_mut(id)?;
            let mut left = remove_labour;
            for shift in shifts.iter_mut() {
                if left == 0 {
                    break;
                }
                if shift.sex != sex {
                    continue;
                }
                let take = left.min(shift.count);
                shift.count -= take;
                left -= take;
            }
            if left > 0 {
                return None;
            }
            shifts.retain(|s| s.count > 0);
            if shifts.is_empty() {
                next_labour.remove(id);
            }
        }
        *current = remaining_sex;
        self.workers = workers;
        self.labour = next_labour;
        if total == 0 {
            self.jobs.remove(id);
            self.sex_jobs.remove(id);
            self.labour.remove(id);
        } else {
            self.jobs.insert(id.to_owned(), total);
            self.sex_jobs.insert(id.to_owned(), counts);
        }
        Some(remove_labour)
    }

    /// Remove workers of one sex from a job atomically.
    pub fn remove_sex_job(&mut self, id: &str, sex: Sex, count: u64) -> bool {
        self.remove_sex_job_returning_labour(id, sex, count)
            .is_some()
    }

    /// Remove every labour shift matching `predicate` and its backing workers atomically.
    pub fn remove_labour_where(
        &mut self,
        predicate: impl Fn(&crate::contract_data::LabourShift) -> bool,
    ) -> Option<u64> {
        let mut next = self.clone();
        let mut total_removed = 0_u64;
        let job_ids: Vec<String> = next.labour.keys().cloned().collect();
        for id in job_ids {
            let Some(shifts) = next.labour.get_mut(&id) else {
                continue;
            };
            let mut removed_men = 0_u64;
            let mut removed_women = 0_u64;
            shifts.retain(|shift| {
                if predicate(shift) {
                    match shift.sex {
                        Sex::Man => {
                            removed_men = removed_men.saturating_add(shift.count);
                        }
                        Sex::Woman => {
                            removed_women = removed_women.saturating_add(shift.count);
                        }
                    }
                    false
                } else {
                    true
                }
            });
            if shifts.is_empty() {
                next.labour.remove(&id);
            }
            for (sex, count) in [(Sex::Man, removed_men), (Sex::Woman, removed_women)] {
                if count == 0 {
                    continue;
                }
                let mut counts = next.sex_jobs.get(&id).cloned()?;
                let current = match sex {
                    Sex::Woman => &mut counts.women,
                    Sex::Man => &mut counts.men,
                };
                *current = current.checked_sub(count)?;
                next.workers = next.workers.checked_sub(count)?;
                let remaining = next.jobs.get(&id).copied()?.checked_sub(count)?;
                if remaining == 0 {
                    next.jobs.remove(&id);
                    next.sex_jobs.remove(&id);
                } else {
                    next.jobs.insert(id.clone(), remaining);
                    next.sex_jobs.insert(id.clone(), counts);
                }
                total_removed = total_removed.checked_add(count)?;
            }
        }
        *self = next;
        Some(total_removed)
    }
}

pub(super) fn encode_employment(
    items: &[Employment],
    out: &mut Vec<u8>,
) -> Result<(), CanonicalError> {
    encode_length(items.len(), out)?;
    for item in items {
        item.jobs.encode(out)?;
        item.workers.encode(out)?;
        item.sex_jobs.encode(out)?;
        item.labour.encode(out)?;
    }
    Ok(())
}

pub(super) fn decode_employment(input: &mut Reader<'_>) -> Result<Vec<Employment>, CanonicalError> {
    let count = input.length()?;
    let mut result = Vec::with_capacity(count);
    for _ in 0..count {
        let entry = Employment {
            jobs: BTreeMap::decode(input)?,
            workers: u64::decode(input)?,
            sex_jobs: BTreeMap::decode(input)?,
            labour: BTreeMap::decode(input)?,
        };
        if !entry.labour.is_empty() && !employment_labour_valid(&entry) {
            return Err(CanonicalError::BadTag {
                ty: "employment labour",
                tag: 0,
            });
        }
        result.push(entry);
    }
    Ok(result)
}

/// Sum labour workers of `pop` across every building and job at `place` (excluding away hands).
#[must_use]
pub(crate) fn pop_labour_counts(place: &PlaceState, pop: usize) -> SexCounts {
    let mut total = SexCounts::default();
    for building in &place.buildings {
        if let Some(entry) = building.employment.get(pop) {
            let counts = entry.total_labour_counts();
            total.men = total.men.saturating_add(counts.men);
            total.women = total.women.saturating_add(counts.women);
        }
    }
    total
}

/// Total labour workers of `pop` across every building at `place`.
#[must_use]
pub(crate) fn pop_labour_total(place: &PlaceState, pop: usize) -> u64 {
    let counts = pop_labour_counts(place, pop);
    counts.men.saturating_add(counts.women)
}

/// Validate a single `Employment` record's labour invariants.
#[must_use]
pub(crate) fn employment_labour_valid(entry: &Employment) -> bool {
    for (job, shifts) in &entry.labour {
        if shifts.is_empty() {
            return false;
        }
        let Some(split) = entry.sex_jobs.get(job) else {
            return false;
        };
        let mut men = 0_u64;
        let mut women = 0_u64;
        for shift in shifts {
            if shift.contract == 0 || shift.count == 0 {
                return false;
            }
            let target = match shift.sex {
                Sex::Man => &mut men,
                Sex::Woman => &mut women,
            };
            let Some(next) = target.checked_add(shift.count) else {
                return false;
            };
            *target = next;
        }
        if men > split.men || women > split.women {
            return false;
        }
    }
    true
}
