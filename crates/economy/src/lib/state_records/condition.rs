//! The structural condition of a building as it is saved, with its repair and its ruins.

use num_bigint::BigInt;
use std::collections::BTreeSet;

/// The twelve most recently closed calendar months and the exact running
/// production value of the current month, in milli-value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProductionValueRing {
    /// Closed months, oldest first; fewer than twelve for a young building.
    pub months: Vec<u64>,
    /// Calendar month being accumulated, absent before the first economy day.
    pub current_month: Option<(u16, u8)>,
    /// Exact full-condition output value accrued this month, in milli-value.
    pub current_milli: ck_sim::exact_ratio::ExactRatio,
}

impl ProductionValueRing {
    /// Add one day's full-condition output value in milli-value.
    ///
    /// # Errors
    /// Rejects a negative contribution.
    pub fn accrue(&mut self, value: &ck_sim::exact_ratio::ExactRatio) -> Result<(), &'static str> {
        if value < &ck_sim::exact_ratio::ExactRatio::ZERO {
            return Err("negative production value");
        }
        self.current_milli += value;
        Ok(())
    }

    /// Close one month, flooring its milli-value to whole value once.
    ///
    /// # Errors
    /// Rejects a value that does not fit in a saved monthly entry.
    pub fn close_month(&mut self) -> Result<(), &'static str> {
        if self.current_milli < ck_sim::exact_ratio::ExactRatio::ZERO {
            return Err("negative production value");
        }
        let whole = &self.current_milli / ck_sim::exact_ratio::ExactRatio::from(1000);
        let entry = u64::try_from(whole.to_integer()).map_err(|_| "production value overflow")?;
        if self.months.len() > 12 {
            return Err("invalid production value ring");
        }
        if self.months.len() == 12 {
            self.months.remove(0);
        }
        self.months.push(entry);
        self.current_milli = ck_sim::exact_ratio::ExactRatio::ZERO;
        Ok(())
    }

    /// Enter a calendar month after any closing-month payday clip has accrued.
    /// The first day opens the ring without inventing a prior zero month; if a
    /// closing clip already accrued, that actual output closes as its month.
    ///
    /// # Errors
    /// Rejects an invalid date or a monthly value that cannot be saved.
    pub fn begin_day(&mut self, date: ck_sim::Date) -> Result<(), &'static str> {
        if !(1..=12).contains(&date.month) || date.day == 0 {
            return Err("invalid production value date");
        }
        let month = (date.year, date.month);
        let had_clip = self.current_milli > ck_sim::exact_ratio::ExactRatio::ZERO;
        if self.current_month.is_some_and(|previous| previous != month)
            || (self.current_month.is_none() && date.day == 1 && had_clip)
        {
            self.close_month()?;
        }
        self.current_month = Some(month);
        Ok(())
    }

    /// The annual value used by the repair decision; no entry means no decision.
    #[must_use]
    pub fn annual_value(&self) -> Option<ck_sim::exact_ratio::ExactRatio> {
        if self.months.is_empty() || self.months.len() > 12 {
            return None;
        }
        let sum = self.months.iter().fold(BigInt::from(0), |s, &v| s + v);
        Some(ck_sim::exact_ratio::ExactRatio::new(
            sum * 12,
            self.months.len().into(),
        ))
    }
}

impl ck_sim::Canonical for ProductionValueRing {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        if self.months.len() > 12
            || self
                .current_month
                .is_some_and(|(_, month)| !(1..=12).contains(&month))
            || self.current_milli < ck_sim::exact_ratio::ExactRatio::ZERO
        {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "production value ring",
                tag: 0,
            });
        }
        self.months.encode(out)?;
        self.current_month.is_some().encode(out)?;
        if let Some((year, month)) = self.current_month {
            year.encode(out)?;
            month.encode(out)?;
        }
        crate::trade_data::expedition::encode_ratio(&self.current_milli, out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let ring = Self {
            months: Vec::<u64>::decode(input)?,
            current_month: if bool::decode(input)? {
                Some((u16::decode(input)?, u8::decode(input)?))
            } else {
                None
            },
            current_milli: crate::trade_data::expedition::decode_ratio(input)?,
        };
        if ring.months.len() > 12
            || ring
                .current_month
                .is_some_and(|(_, month)| !(1..=12).contains(&month))
        {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "production value ring",
                tag: 0,
            });
        }
        Ok(ring)
    }
}

/// An exact non-negative amount used by a saved repair plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairAmount(pub ck_sim::exact_ratio::ExactRatio);

impl ck_sim::Canonical for RepairAmount {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        if self.0 < ck_sim::exact_ratio::ExactRatio::ZERO {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "repair amount",
                tag: 0,
            });
        }
        crate::trade_data::expedition::encode_ratio(&self.0, out)
    }

    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let value = crate::trade_data::expedition::decode_ratio(input)?;
        if value < ck_sim::exact_ratio::ExactRatio::ZERO {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "repair amount",
                tag: 0,
            });
        }
        Ok(Self(value))
    }
}

/// Saved monthly repair plan; needs are exact physical units, by good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairPlan {
    /// Planned condition units to restore.
    pub progress: RepairAmount,
    /// Planned work-days and days actually attended so far.
    pub work_days: RepairAmount,
    /// Work already taken, which survives a reload.
    pub attended: RepairAmount,
    /// Combined material and tool needs before milli-unit reservation.
    pub needs: std::collections::BTreeMap<u32, RepairAmount>,
    /// Sources in the order they reserved their shares.
    pub source_order: Vec<RepairSource>,
}

impl RepairPlan {
    /// Whether the plan can have been made by the rules.
    ///
    /// # Errors
    /// Returns an error for a plan without progress or work, more work done than planned, a need below nothing, or a source named twice.
    pub fn validate(&self) -> Result<(), ck_sim::CanonicalError> {
        let zero = ck_sim::exact_ratio::ExactRatio::ZERO;
        if self.progress.0 <= zero
            || self.work_days.0 <= zero
            || self.attended.0 < zero
            || self.attended.0 > self.work_days.0
            || self.needs.values().any(|x| x.0 < zero)
            || self.source_order.iter().collect::<BTreeSet<_>>().len() != self.source_order.len()
        {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "repair plan",
                tag: 0,
            });
        }
        Ok(())
    }
}

impl ck_sim::Canonical for RepairPlan {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.validate()?;
        self.progress.encode(out)?;
        self.work_days.encode(out)?;
        self.attended.encode(out)?;
        self.needs.encode(out)?;
        self.source_order.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let plan = Self {
            progress: RepairAmount::decode(input)?,
            work_days: RepairAmount::decode(input)?,
            attended: RepairAmount::decode(input)?,
            needs: std::collections::BTreeMap::decode(input)?,
            source_order: Vec::<RepairSource>::decode(input)?,
        };
        plan.validate()?;
        Ok(plan)
    }
}

/// A building's remaining repair intent, with its optional current-month plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairIntent {
    /// Desired whole condition, at most 120,000.
    pub target: u32,
    /// Exact remaining material class units, recomputed after condition or capacity changes.
    pub remaining_materials: std::collections::BTreeMap<String, RepairAmount>,
    /// The current month's plan, if materials and tools permit work.
    pub plan: Option<RepairPlan>,
}

impl ck_sim::Canonical for RepairIntent {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        if self.target == 0 || self.target > 120_000 {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "repair target",
                tag: 0,
            });
        }
        self.target.encode(out)?;
        self.remaining_materials.encode(out)?;
        self.plan.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let target = u32::decode(input)?;
        if target == 0 || target > 120_000 {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "repair target",
                tag: 0,
            });
        }
        Ok(Self {
            target,
            remaining_materials: std::collections::BTreeMap::<String, RepairAmount>::decode(input)?,
            plan: Option::<RepairPlan>::decode(input)?,
        })
    }
}

/// The holder of goods reserved for a building's repair.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RepairSource {
    /// The building's own stock and pantry.
    Building,
}

impl ck_sim::Canonical for RepairSource {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        match self {
            Self::Building => 0_u8.encode(out),
        }
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Building),
            tag => Err(ck_sim::CanonicalError::BadTag {
                ty: "repair source",
                tag,
            }),
        }
    }
}

/// One source's backed reservation of one repair good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairReserveLot {
    /// Milli-units reserved from an already-open pantry.
    pub pantry_milli: u64,
    /// Whole stock units earmarked but not yet opened.
    pub earmarked_units: u64,
    /// Total milli-units still reserved, including the pantry part.
    pub reserved_milli: u64,
}

impl RepairReserveLot {
    /// Debit a committed part of this lot; unopened earmarks remain whole.
    /// The returned balances belong to the same source as the reserve.
    ///
    /// # Errors
    /// Rejects inconsistent backing or a debit larger than the reservation.
    pub fn committed_balances(
        &self,
        debit_milli: u64,
        pantry_milli: u64,
        whole_units: u64,
    ) -> Result<RepairDebit, &'static str> {
        self.validate().map_err(|_| "invalid repair lot")?;
        if debit_milli > self.reserved_milli
            || self.pantry_milli > pantry_milli
            || self.earmarked_units > whole_units
        {
            return Err("repair lot is not backed");
        }
        let from_pantry = debit_milli.min(self.pantry_milli);
        let left = debit_milli - from_pantry;
        let opened = left.div_ceil(1000);
        if opened > self.earmarked_units {
            return Err("repair exceeds earmarked units");
        }
        let remainder =
            u128::from(pantry_milli - from_pantry) + u128::from(opened) * 1000 - u128::from(left);
        Ok(RepairDebit {
            pantry_milli: u64::try_from(remainder).map_err(|_| "repair pantry overflow")?,
            whole_units: whole_units - opened,
            opened_units: opened,
        })
    }

    /// Reserve an exact milli-unit need from an eligible pantry and whole stock.
    ///
    /// # Errors
    /// Rejects a need larger than the available backing or overflowing units.
    pub fn new(need: u64, pantry: u64, whole: u64) -> Result<Self, &'static str> {
        let pantry_milli = pantry.min(need);
        let earmarked_units = (need - pantry_milli).div_ceil(1000);
        if earmarked_units > whole {
            return Err("insufficient repair reserve backing");
        }
        Ok(Self {
            pantry_milli,
            earmarked_units,
            reserved_milli: need,
        })
    }

    /// Apply a new estate lock against currently eligible whole stock.
    /// Unreserved units lock first; earmarks displaced by the rest no longer
    /// back the reserve. Already-open pantry balance is never locked.
    ///
    /// # Errors
    /// Rejects inconsistent stock, lock or reserve backing.
    pub fn lock(&mut self, whole_stock: u64, lock_units: u64) -> Result<(), &'static str> {
        if self.earmarked_units > whole_stock || lock_units > whole_stock {
            return Err("invalid repair reserve lock");
        }
        let backing = self
            .earmarked_units
            .checked_mul(1000)
            .and_then(|n| n.checked_add(self.pantry_milli))
            .ok_or("repair reserve overflow")?;
        if self.reserved_milli < self.pantry_milli || self.reserved_milli > backing {
            return Err("invalid repair reserve backing");
        }
        let unreserved = whole_stock - self.earmarked_units;
        let displaced = lock_units.saturating_sub(unreserved);
        self.earmarked_units -= displaced;
        let remaining = self
            .earmarked_units
            .checked_mul(1000)
            .and_then(|n| n.checked_add(self.pantry_milli))
            .ok_or("repair reserve overflow")?;
        self.reserved_milli = self.reserved_milli.min(remaining);
        Ok(())
    }
}

/// Source balances after a repair debit, including opened-unit accounting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepairDebit {
    /// Opened pantry balance left at the source.
    pub pantry_milli: u64,
    /// Whole stock left at the source.
    pub whole_units: u64,
    /// Whole units opened by this debit.
    pub opened_units: u64,
}

impl ck_sim::Canonical for RepairReserveLot {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.validate()?;
        self.pantry_milli.encode(out)?;
        self.earmarked_units.encode(out)?;
        self.reserved_milli.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let lot = Self {
            pantry_milli: u64::decode(input)?,
            earmarked_units: u64::decode(input)?,
            reserved_milli: u64::decode(input)?,
        };
        lot.validate()?;
        Ok(lot)
    }
}

impl RepairReserveLot {
    pub(crate) fn validate(&self) -> Result<(), ck_sim::CanonicalError> {
        let backing = u128::from(self.earmarked_units) * 1000 + u128::from(self.pantry_milli);
        if self.reserved_milli < self.pantry_milli || u128::from(self.reserved_milli) > backing {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "repair reserve backing",
                tag: 0,
            });
        }
        Ok(())
    }
}

/// One collapsed piece of a building, retained with its original form and date.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ruin {
    /// Structural form at the time of collapse.
    pub form: crate::BuildingForm,
    /// Capacity units lost, from one to five.
    pub units: u8,
    /// Calendar year and month of collapse.
    pub year: u16,
    /// Calendar month of collapse.
    pub month: u8,
}

impl Ruin {
    /// Whether the ruin has a possible size and date.
    #[inline]
    #[must_use]
    pub fn valid(&self) -> bool {
        (1..=5).contains(&self.units) && self.year != 0 && (1..=12).contains(&self.month)
    }
}

impl ck_sim::Canonical for Ruin {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        if !self.valid() {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "building ruin",
                tag: 0,
            });
        }
        self.form.encode(out)?;
        self.units.encode(out)?;
        self.year.encode(out)?;
        self.month.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let ruin = Self {
            form: crate::BuildingForm::decode(input)?,
            units: u8::decode(input)?,
            year: u16::decode(input)?,
            month: u8::decode(input)?,
        };
        if !ruin.valid() {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "building ruin",
                tag: 0,
            });
        }
        Ok(ruin)
    }
}

/// Exact, already-valued upkeep outcome for one standing building.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralUpkeepOutcome {
    /// Fraction of upkeep value that was not supplied.
    pub unmet: ck_sim::exact_ratio::ExactRatio,
    /// Fraction of the tools requirement supplied with iron tools.
    pub iron: ck_sim::exact_ratio::ExactRatio,
    /// Fraction of the tools requirement that a stone and a stick from the ground stood in for.
    pub makeshift: ck_sim::exact_ratio::ExactRatio,
}

/// Fractional milli-unit already covered by rounding up prior structural upkeep.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpkeepPrepaid(pub ck_sim::exact_ratio::ExactRatio);

impl UpkeepPrepaid {
    /// Post the next exact requirement, rounding the cumulative need up once.
    ///
    /// # Errors
    /// Rejects a negative requirement, an invalid carry, or a posted amount that exceeds u64.
    pub fn post(
        &mut self,
        need_milli: &ck_sim::exact_ratio::ExactRatio,
    ) -> Result<u64, &'static str> {
        use ck_sim::exact_ratio::ExactRatio as R;
        let zero = R::ZERO;
        let one = R::ONE;
        if need_milli < &zero || self.0 < zero || self.0 >= one {
            return Err("invalid structural upkeep carry");
        }
        let due = need_milli - &self.0;
        if due <= zero {
            self.0 = -due;
            return Ok(0);
        }
        let posted =
            u64::try_from(due.ceil().to_integer()).map_err(|_| "structural upkeep overflow")?;
        self.0 = R::from(posted) - due;
        Ok(posted)
    }

    /// Settle what was actually paid against an exact need. An unmet amount
    /// never creates prepaid credit or carries forward as a debt.
    ///
    /// # Errors
    /// Rejects invalid need or a payment greater than the posted requirement.
    pub fn settle(
        &mut self,
        need_milli: &ck_sim::exact_ratio::ExactRatio,
        paid: u64,
    ) -> Result<(), &'static str> {
        let mut staged = self.clone();
        let due = staged.post(need_milli)?;
        if paid > due {
            return Err("upkeep payment exceeds requirement");
        }
        if paid < due {
            staged.0 = ck_sim::exact_ratio::ExactRatio::ZERO;
        }
        *self = staged;
        Ok(())
    }
}

impl ck_sim::Canonical for UpkeepPrepaid {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        let zero = ck_sim::exact_ratio::ExactRatio::ZERO;
        let one = ck_sim::exact_ratio::ExactRatio::ONE;
        if self.0 < zero || self.0 >= one {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "upkeep prepaid",
                tag: 0,
            });
        }
        crate::trade_data::expedition::encode_ratio(&self.0, out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let value = crate::trade_data::expedition::decode_ratio(input)?;
        if value >= ck_sim::exact_ratio::ExactRatio::ONE {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "upkeep prepaid",
                tag: 0,
            });
        }
        Ok(Self(value))
    }
}

/// Saved whole condition and the two exact sub-unit carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralCondition {
    /// Whole condition units, with 120,000 representing full condition.
    pub value: u32,
    /// Fractional loss below one condition unit.
    pub fall_carry: ck_sim::exact_ratio::ExactRatio,
    /// Fractional recovery below one condition unit.
    pub recovery_carry: ck_sim::exact_ratio::ExactRatio,
    /// Saved production-value history and the current month's running sum.
    pub production_value: ProductionValueRing,
    /// Prepaid structural-upkeep fractions, indexed by good.
    pub upkeep_prepaid: std::collections::BTreeMap<u32, UpkeepPrepaid>,
    /// Backing for the current repair, by source and good.
    pub repair_reserve:
        std::collections::BTreeMap<RepairSource, std::collections::BTreeMap<u32, RepairReserveLot>>,
    /// The current repair intent and this month's planned and attended work.
    pub repair_intent: Option<RepairIntent>,
    /// Collapsed units retained for later restoration or decay.
    pub ruins: Vec<Ruin>,
    /// Whether the last standing unit has collapsed.
    pub ruins_only: bool,
    /// The owners snapshotted before the last workers were released, by pop slot.
    pub ruin_owners: std::collections::BTreeMap<u32, u64>,
}

impl Default for StructuralCondition {
    fn default() -> Self {
        Self {
            value: 120_000,
            fall_carry: ck_sim::exact_ratio::ExactRatio::ZERO,
            recovery_carry: ck_sim::exact_ratio::ExactRatio::ZERO,
            production_value: ProductionValueRing::default(),
            upkeep_prepaid: std::collections::BTreeMap::new(),
            repair_reserve: std::collections::BTreeMap::new(),
            repair_intent: None,
            ruins: Vec::new(),
            ruins_only: false,
            ruin_owners: std::collections::BTreeMap::new(),
        }
    }
}

impl ck_sim::Canonical for StructuralCondition {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.validate()?;
        self.value.encode(out)?;
        crate::trade_data::expedition::encode_ratio(&self.fall_carry, out)?;
        crate::trade_data::expedition::encode_ratio(&self.recovery_carry, out)?;
        self.production_value.encode(out)?;
        self.upkeep_prepaid.encode(out)?;
        self.repair_reserve.encode(out)?;
        self.repair_intent.encode(out)?;
        self.ruins.encode(out)?;
        self.ruins_only.encode(out)?;
        self.ruin_owners.encode(out)
    }

    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let state = Self {
            value: u32::decode(input)?,
            fall_carry: crate::trade_data::expedition::decode_ratio(input)?,
            recovery_carry: crate::trade_data::expedition::decode_ratio(input)?,
            production_value: ProductionValueRing::decode(input)?,
            upkeep_prepaid: std::collections::BTreeMap::decode(input)?,
            repair_reserve: std::collections::BTreeMap::decode(input)?,
            repair_intent: Option::<RepairIntent>::decode(input)?,
            ruins: Vec::<Ruin>::decode(input)?,
            ruins_only: bool::decode(input)?,
            ruin_owners: std::collections::BTreeMap::decode(input)?,
        };
        state.validate()?;
        Ok(state)
    }
}

impl StructuralCondition {
    /// Save the last standing owners before releasing the building's workers.
    ///
    /// # Errors
    /// Rejects nonzero shares that do not add to 1,000 or an oversized slot.
    pub fn snapshot_ruin_owners(&mut self, shares: &[u64]) -> Result<(), &'static str> {
        let sum = shares
            .iter()
            .try_fold(0_u64, |sum, &share| sum.checked_add(share))
            .ok_or("ruin owner overflow")?;
        if sum != 0 && sum != 1000 {
            return Err("invalid ruin owner shares");
        }
        let owners = shares
            .iter()
            .enumerate()
            .filter(|(_, share)| **share != 0)
            .map(|(slot, &share)| {
                Ok((
                    u32::try_from(slot).map_err(|_| "ruin owner slot overflow")?,
                    share,
                ))
            })
            .collect::<Result<_, &'static str>>()?;
        self.ruin_owners = owners;
        self.ruins_only = true;
        Ok(())
    }

    /// Whether the condition can have been left by the rules.
    ///
    /// # Errors
    /// Returns an error for a value, a remainder or the share of an owner that cannot be.
    pub fn validate(&self) -> Result<(), ck_sim::CanonicalError> {
        let zero = ck_sim::exact_ratio::ExactRatio::ZERO;
        let one = ck_sim::exact_ratio::ExactRatio::ONE;
        let owners = self
            .ruin_owners
            .values()
            .try_fold(0_u64, |sum, &share| sum.checked_add(share));
        if self.value > 120_000
            || (!self.ruins_only && !self.ruin_owners.is_empty())
            || self.ruin_owners.values().any(|&share| share == 0)
            || !matches!(owners, Some(0 | 1000))
            || [&self.fall_carry, &self.recovery_carry]
                .iter()
                .any(|carry| *carry < &zero || *carry >= &one)
            || (self.value == 0 && self.fall_carry != zero)
            || (self.value == 120_000 && self.recovery_carry != zero)
        {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "building condition",
                tag: 0,
            });
        }
        Ok(())
    }
}
