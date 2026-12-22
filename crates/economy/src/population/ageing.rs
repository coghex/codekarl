//! Exact anonymous ageing and disability flows.

use super::{
    Allocation, BigInt, Canonical, CanonicalError, ExactRatio, PersonCell, Population, Reader, Sex,
    Stage, decode_signed, encode_signed,
};

/// Exact people owed by one anonymous daily ageing flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgeFlow {
    pub(super) carry: ExactRatio,
}

/// Fractional background disability from unmarked childhood exits, in millionths.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChildDisability {
    pub(super) fraction: u32,
}

impl ChildDisability {
    /// Count the unmarked exits who become disabled, retaining only the fraction.
    ///
    /// # Panics
    /// Panics if a remainder below one million cannot fit in `u32`.
    pub fn take(&mut self, unmarked: u64) -> u64 {
        let total = u128::from(self.fraction) + u128::from(unmarked) * 30_000;
        self.fraction = u32::try_from(total % 1_000_000).expect("fraction is below one million");
        u64::try_from(total / 1_000_000)
            .unwrap_or(u64::MAX)
            .min(unmarked)
    }
}

impl Canonical for ChildDisability {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.fraction.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let fraction = u32::decode(input)?;
        if fraction >= 1_000_000 {
            return Err(CanonicalError::BadTag {
                ty: "disability carry",
                tag: 0,
            });
        }
        Ok(Self { fraction })
    }
}

impl Default for AgeFlow {
    fn default() -> Self {
        Self {
            carry: ExactRatio::ZERO,
        }
    }
}

impl Canonical for AgeFlow {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        encode_signed(&self.carry, out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            carry: decode_signed(input)?,
        })
    }
}

impl AgeFlow {
    /// Accrue one day and return the number who can leave the free pool.
    /// Returns `None` for a zero-length stage.
    pub fn tick(&mut self, available: u64, years: u32) -> Option<u64> {
        if years == 0 {
            return None;
        }
        self.carry += ExactRatio::new(BigInt::from(available), BigInt::from(years) * 365);
        if self.carry <= ExactRatio::ZERO {
            return Some(0);
        }
        let whole = self.carry.to_integer();
        let taken = u64::try_from(whole).unwrap_or(u64::MAX).min(available);
        self.carry -= BigInt::from(taken);
        Some(taken)
    }
}

/// Saved daily anonymous ageing carries, independently for each sex and flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ageing {
    flows: [[AgeFlow; 4]; 2],
    marks: [[Allocation; 2]; 2],
    disability: [ChildDisability; 2],
}

impl Default for Ageing {
    fn default() -> Self {
        Self {
            flows: std::array::from_fn(|_| std::array::from_fn(|_| AgeFlow::default())),
            marks: std::array::from_fn(|_| std::array::from_fn(|_| Allocation::new(2))),
            disability: std::array::from_fn(|_| ChildDisability::default()),
        }
    }
}

impl Canonical for Ageing {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        for sex in 0..2 {
            for flow in &self.flows[sex] {
                flow.encode(out)?;
            }
            for mark in &self.marks[sex] {
                mark.encode(out)?;
            }
            self.disability[sex].encode(out)?;
        }
        Ok(())
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let mut result = Self::default();
        for sex in 0..2 {
            for flow in &mut result.flows[sex] {
                *flow = AgeFlow::decode(input)?;
            }
            for mark in &mut result.marks[sex] {
                *mark = Allocation::decode(input)?;
                if mark.carries.len() != 2 {
                    return Err(CanonicalError::BadTag {
                        ty: "ageing marks",
                        tag: 0,
                    });
                }
            }
            result.disability[sex] = ChildDisability::decode(input)?;
        }
        Ok(result)
    }
}

/// One anonymous person who crossed a life-stage boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgeingMove {
    /// Their former cell and childhood mark.
    pub from: PersonCell,
    /// Their new cell and childhood mark.
    pub to: PersonCell,
}

impl Ageing {
    /// Age the supplied at-home anonymous population by one day. The caller
    /// settles employment for returned adult exits. All inputs commit together.
    /// Returns none if the census or a disease membership is inconsistent.
    pub fn advance(
        &mut self,
        population: &mut Population,
        free: &mut Population,
        disease: &mut crate::disease::DiseaseStates,
        memberships: &mut Option<crate::conditions::ConditionStates>,
    ) -> Option<Vec<AgeingMove>> {
        population.without(free)?;
        let mut next = self.clone();
        let mut people = population.clone();
        let mut home = free.clone();
        let mut conditions = disease.clone();
        let mut next_memberships = memberships.clone();
        let mut moves = Vec::new();
        for (sex_index, sex) in [Sex::Man, Sex::Woman].into_iter().enumerate() {
            let stages = [Stage::Infant, Stage::Child, Stage::Adult, Stage::Disabled];
            let years = [6, 9, 45, 45];
            let amounts = std::array::from_fn::<_, 4, _>(|i| {
                next.flows[sex_index][i].tick(home.cell_count(sex, stages[i]), years[i])
            });
            for (i, stage) in stages.into_iter().enumerate() {
                for _ in 0..amounts[i]? {
                    let s = match sex {
                        Sex::Man => &home.men,
                        Sex::Woman => &home.women,
                    };
                    let marked = match stage {
                        Stage::Infant => s.marked_infants,
                        Stage::Child => s.marked_children,
                        _ => 0,
                    };
                    let count = home.cell_count(sex, stage);
                    let has_mark = if i < 2 {
                        let mut counts = [count.checked_sub(marked)?, marked];
                        next.marks[sex_index][i].take(&mut counts)? == 1
                    } else {
                        false
                    };
                    let destination = match stage {
                        Stage::Infant => Stage::Child,
                        Stage::Child if has_mark => Stage::Disabled,
                        Stage::Child if next.disability[sex_index].take(1) == 1 => Stage::Disabled,
                        Stage::Child => Stage::Adult,
                        Stage::Adult | Stage::Disabled => Stage::Elder,
                        Stage::Elder => return None,
                    };
                    let from = PersonCell {
                        sex,
                        stage,
                        childhood_mark: has_mark,
                    };
                    let to = PersonCell {
                        sex,
                        stage: destination,
                        childhood_mark: has_mark && stage == Stage::Infant,
                    };
                    if let Some(memberships) = &mut next_memberships {
                        move_ageing_memberships(memberships, from, to)?;
                    }
                    if !people.move_person(from, to)
                        || !home.move_person(from, to)
                        || !conditions.move_person(
                            crate::deaths::DeathPlans::index(sex, stage),
                            crate::deaths::DeathPlans::index(sex, destination),
                        )
                    {
                        return None;
                    }
                    moves.push(AgeingMove { from, to });
                }
            }
        }
        *self = next;
        *population = people;
        *free = home;
        *disease = conditions;
        *memberships = next_memberships;
        Some(moves)
    }
}

fn move_ageing_memberships(
    memberships: &mut crate::conditions::ConditionStates,
    from: PersonCell,
    to: PersonCell,
) -> Option<()> {
    let source = crate::deaths::DeathPlans::index(from.sex, from.stage);
    let target = crate::deaths::DeathPlans::index(to.sex, to.stage);
    let pku = memberships
        .ids()
        .binary_search_by(|id| id.as_str().cmp("pku_mark"))
        .ok()?;
    let mut selected = if matches!(from.stage, Stage::Infant | Stage::Child) {
        memberships.take_restricted(
            source,
            "pku_mark",
            if from.childhood_mark { &[1, 2] } else { &[0] },
        )?
    } else {
        memberships.take(source, &vec![None; memberships.ids().len()])?
    };
    if from.stage == Stage::Child && from.childhood_mark {
        selected[pku] = match selected[pku] {
            1 => 0,
            2 => 3,
            _ => return None,
        };
    }
    memberships.put(target, &selected).then_some(())
}
