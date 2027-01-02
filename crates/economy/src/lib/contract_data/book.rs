//! The saved contracts of the world, with the credit of their parties.

use crate::contract_data::Resource;
use crate::contract_data::kinds::{ContractKind, LimitWindow, NewCounter, NewLimit};
use crate::contract_data::locks::EstateHold;
use crate::contract_data::schedules::{Period, Schedule, TermCarry};
use crate::contract_data::stage::PlaceAssetStage;
use crate::state_records::split_hold;
use ck_sim::{Canonical, CanonicalError, Date, GameTime, Reader};

/// A debt's unpaid principal, in thousandths of a value unit, and paid value
/// for CK-520's completion reward, in billionths of a value unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeeperDebt {
    /// Value still owed.
    pub principal_milli: u128,
    /// Value repaid on this debt at the prices paid.
    pub given_value: u128,
}

impl KeeperDebt {
    /// Add newly unpaid wages, refusing overflow without changing the debt.
    pub fn add(&mut self, amount_milli: u128) -> Option<()> {
        self.principal_milli = self.principal_milli.checked_add(amount_milli)?;
        Some(())
    }

    /// Record a whole-unit repayment valued at its payment-time price.
    /// Returns whether the debt is complete; overpayment and overflow fail atomically.
    pub fn repay(&mut self, amount_milli: u128) -> Option<bool> {
        let principal = self.principal_milli.checked_sub(amount_milli)?;
        let paid = amount_milli.checked_mul(1_000_000)?;
        let given = self.given_value.checked_add(paid)?;
        self.principal_milli = principal;
        self.given_value = given;
        Some(principal == 0)
    }

    /// Combine a newer debt into this debt without losing either paid-value history.
    pub fn merge(&mut self, other: &Self) -> Option<()> {
        let principal = self.principal_milli.checked_add(other.principal_milli)?;
        let given = self.given_value.checked_add(other.given_value)?;
        self.principal_milli = principal;
        self.given_value = given;
        Some(())
    }
}

impl Canonical for KeeperDebt {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.principal_milli.encode(out)?;
        self.given_value.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            principal_milli: u128::decode(input)?,
            given_value: u128::decode(input)?,
        })
    }
}

/// Cheapest food's month-opening price and calories, retained until the next price step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoodReference {
    /// Price in thousandths of a price unit per whole good.
    pub price_milli: u64,
    /// Kilocalories per whole good.
    pub kcal: u64,
}

impl Canonical for FoodReference {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.price_milli.encode(out)?;
        self.kcal.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let result = Self {
            price_milli: u64::decode(input)?,
            kcal: u64::decode(input)?,
        };
        if result.price_milli == 0 || result.kcal == 0 {
            return Err(CanonicalError::BadTag {
                ty: "month food reference",
                tag: 0,
            });
        }
        Ok(result)
    }
}

/// A pop's obligations and credit-loss events in the current calendar year.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CleanYear {
    /// At least one whole instalment, arrear, final payment or principal fell due.
    pub owed: bool,
    /// A shortfall, close-out loss, renewal or write-off occurred.
    pub short: bool,
}

impl Canonical for CleanYear {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.owed.encode(out)?;
        self.short.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            owed: bool::decode(input)?,
            short: bool::decode(input)?,
        })
    }
}

/// A contract side whose new position must be checked at the next contract stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RangeCheck {
    /// The contract.
    pub number: u64,
    /// The side that moved.
    pub side: u8,
    /// The place it moved to.
    pub destination: String,
    /// The place of the other side.
    pub counterparty: String,
}

impl Canonical for RangeCheck {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.number.encode(out)?;
        self.side.encode(out)?;
        self.destination.encode(out)?;
        self.counterparty.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let value = Self {
            number: u64::decode(input)?,
            side: u8::decode(input)?,
            destination: String::decode(input)?,
            counterparty: String::decode(input)?,
        };
        if value.number == 0
            || value.side > 1
            || value.destination.is_empty()
            || value.counterparty.is_empty()
        {
            return Err(CanonicalError::BadTag {
                ty: "contract range check",
                tag: 0,
            });
        }
        Ok(value)
    }
}

/// A pop's credit in whole per-mille, from zero to 1,000.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Credit(pub(crate) u16);

impl Credit {
    /// Construct credit, refusing values above 1,000.
    #[must_use]
    pub fn new(value: u16) -> Option<Self> {
        (value <= 1000).then_some(Self(value))
    }

    /// The current per-mille value.
    #[must_use]
    pub const fn value(self) -> u16 {
        self.0
    }

    /// Take a fixed loss, down to zero at the least.
    pub const fn lose(&mut self, loss_pm: u16) {
        self.0 = self.0.saturating_sub(loss_pm);
    }

    /// Apply a floored proportional loss, returning `None` for invalid values or overflow.
    pub fn proportional_loss(&mut self, rate_pm: u16, short: u128, due: u128) -> Option<()> {
        if due == 0 || short > due {
            return None;
        }
        let loss = num_bigint::BigUint::from(rate_pm) * num_bigint::BigUint::from(short)
            / num_bigint::BigUint::from(due);
        self.0 = self.0.saturating_sub(u16::try_from(loss).ok()?);
        Some(())
    }

    /// Award credit without exceeding the maximum.
    pub fn award(&mut self, amount: u16) {
        self.0 = self.0.saturating_add(amount).min(1000);
    }

    /// People-weighted credit after a merge, rounded down.
    #[must_use]
    pub fn merged(self, own_people: u64, other: Self, other_people: u64) -> Option<Self> {
        let count = u128::from(own_people).checked_add(u128::from(other_people))?;
        if count == 0 {
            return None;
        }
        let value = (u128::from(self.0) * u128::from(own_people))
            .checked_add(u128::from(other.0) * u128::from(other_people))?
            / count;
        Self::new(u16::try_from(value).ok()?)
    }
}

impl Canonical for Credit {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.0.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Self::new(u16::decode(input)?).ok_or(CanonicalError::BadTag {
            ty: "contract credit",
            tag: u8::MAX,
        })
    }
}

/// A principal's saved millionths and whether booking rounded it down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrincipalPart {
    /// Whole millionths of one good unit.
    pub millionths: u128,
    /// True only when the exact booking had a fractional millionth.
    pub rounded: bool,
}

impl Canonical for PrincipalPart {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.millionths.encode(out)?;
        self.rounded.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            millionths: u128::decode(input)?,
            rounded: bool::decode(input)?,
        })
    }
}

/// A named resource and its amount in one ordered contract bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleItem<T> {
    /// Good or live herd species.
    pub resource: Resource,
    /// Amount or term state for the resource.
    pub value: T,
}

impl<T: Canonical> Canonical for BundleItem<T> {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.resource.encode(out)?;
        self.value.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            resource: Resource::decode(input)?,
            value: T::decode(input)?,
        })
    }
}

/// A contract bundle in the order its author declared, with no duplicate resource.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderedBundle<T> {
    items: Vec<BundleItem<T>>,
}

impl<T> Default for OrderedBundle<T> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<T> From<std::collections::BTreeMap<Resource, T>> for OrderedBundle<T> {
    fn from(items: std::collections::BTreeMap<Resource, T>) -> Self {
        Self {
            items: items
                .into_iter()
                .map(|(resource, value)| BundleItem { resource, value })
                .collect(),
        }
    }
}

impl<T> std::ops::Index<&Resource> for OrderedBundle<T> {
    type Output = T;
    fn index(&self, resource: &Resource) -> &T {
        self.get(*resource).expect("resource is in contract bundle")
    }
}

impl<T> OrderedBundle<T> {
    /// Construct a bundle, refusing repeated resources rather than silently changing order.
    #[must_use]
    pub fn new(items: Vec<BundleItem<T>>) -> Option<Self> {
        let mut seen = std::collections::BTreeSet::new();
        items
            .iter()
            .all(|item| seen.insert(item.resource))
            .then_some(Self { items })
    }

    /// Items in the declared payment order.
    pub fn iter(&self) -> impl Iterator<Item = &BundleItem<T>> {
        self.items.iter()
    }

    /// Mutable items in the same declared order.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut BundleItem<T>> {
        self.items.iter_mut()
    }

    /// Values in declared order.
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.items.iter().map(|item| &item.value)
    }

    /// Find an amount without changing its place in the bundle.
    #[must_use]
    pub fn get(&self, resource: Resource) -> Option<&T> {
        self.items
            .iter()
            .find(|item| item.resource == resource)
            .map(|item| &item.value)
    }

    /// Find a mutable amount without changing its place in the bundle.
    pub fn get_mut(&mut self, resource: Resource) -> Option<&mut T> {
        self.items
            .iter_mut()
            .find(|item| item.resource == resource)
            .map(|item| &mut item.value)
    }

    /// Whether the bundle has no named resources.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl<T: Canonical> Canonical for OrderedBundle<T> {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.items.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Self::new(Vec::<BundleItem<T>>::decode(input)?).ok_or(CanonicalError::BadTag {
            ty: "contract bundle duplicate",
            tag: 0,
        })
    }
}

/// One recurring good's base, saved carry, and whole-unit arrears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermItem {
    /// Term base in millionths of a good unit.
    pub base_millionths: u128,
    /// Unpaid whole units from previous periods.
    pub arrears: u64,
    /// Bounded fractional accrual in billionths.
    pub carry: TermCarry,
}

impl Canonical for TermItem {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.base_millionths.encode(out)?;
        self.arrears.encode(out)?;
        self.carry.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            base_millionths: u128::decode(input)?,
            arrears: u64::decode(input)?,
            carry: TermCarry::decode(input)?,
        })
    }
}

/// One payer-to-receiver direction of a contract's terms and outstanding obligations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Direction {
    /// Value actually paid after creation, in billionths of a price unit.
    pub given_value: u128,
    /// Value the payer has given in other food that no named unit has been counted for yet (CK-718), in the unit of `given_value`.
    pub value_ahead: u128,
    /// Payer's side, zero or one; the other side receives.
    pub payer: u8,
    /// Whole-unit initial payment in its declared order.
    pub initial: OrderedBundle<u64>,
    /// Whole-unit final payment in declared order.
    pub final_payment: OrderedBundle<u64>,
    /// Recurring items in declared order, with their individual carries and arrears.
    pub term: OrderedBundle<TermItem>,
    /// Fractional loan principal and rounding flags in declared order, where the direction is a loan.
    pub principal: OrderedBundle<PrincipalPart>,
    /// Whole per-mille rate per period.
    pub rate_pm: u16,
    /// Whether at least one whole term unit has fallen due since creation.
    pub term_due_once: bool,
}

impl Canonical for Direction {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.given_value.encode(out)?;
        self.value_ahead.encode(out)?;
        self.payer.encode(out)?;
        self.initial.encode(out)?;
        self.final_payment.encode(out)?;
        self.term.encode(out)?;
        self.principal.encode(out)?;
        self.rate_pm.encode(out)?;
        self.term_due_once.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let given_value = u128::decode(input)?;
        let value_ahead = u128::decode(input)?;
        let payer = u8::decode(input)?;
        if payer > 1 {
            return Err(CanonicalError::BadTag {
                ty: "contract side",
                tag: payer,
            });
        }
        Ok(Self {
            given_value,
            value_ahead,
            payer,
            initial: OrderedBundle::decode(input)?,
            final_payment: OrderedBundle::decode(input)?,
            term: OrderedBundle::decode(input)?,
            principal: OrderedBundle::decode(input)?,
            rate_pm: u16::decode(input)?,
            term_due_once: bool::decode(input)?,
        })
    }
}

/// One saved contract, shared by its two pop identifiers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contract {
    /// Contract kind key from the rules.
    pub kind: String,
    /// Stable identifiers of its two distinct whole-pop parties.
    pub parties: [u64; 2],
    /// Start time in game hours.
    pub start: u64,
    /// Never-reused creation number used for due-day ties.
    pub number: u64,
    /// Saved due-day schedule and number of periods paid.
    pub schedule: Schedule,
    /// Payment directions in their declared initial, term and final order.
    pub directions: Vec<Direction>,
}

impl Canonical for Contract {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.kind.encode(out)?;
        self.parties[0].encode(out)?;
        self.parties[1].encode(out)?;
        self.start.encode(out)?;
        self.number.encode(out)?;
        self.schedule.encode(out)?;
        self.directions.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let kind = String::decode(input)?;
        let parties = [u64::decode(input)?, u64::decode(input)?];
        if kind.is_empty() || parties[0] == parties[1] {
            return Err(CanonicalError::BadTag {
                ty: "contract parties or kind",
                tag: 0,
            });
        }
        Ok(Self {
            kind,
            parties,
            start: u64::decode(input)?,
            number: u64::decode(input)?,
            schedule: Schedule::decode(input)?,
            directions: Vec::decode(input)?,
        })
    }
}

/// The shared world book, indexed by never-reused creation number and stable pop identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractBook {
    pub(crate) next_number: u64,
    pub(crate) year: Option<u16>,
    /// Active records; both parties refer to the same saved record.
    pub records: std::collections::BTreeMap<u64, Contract>,
    /// Saved value principal for keeper debts, keyed by contract creation number.
    pub keeper_debts: std::collections::BTreeMap<u64, KeeperDebt>,
    /// Each live or unsettled pop's saved credit.
    pub credit: std::collections::BTreeMap<u64, Credit>,
    /// The current calendar year's saved clean-year flags.
    pub years: std::collections::BTreeMap<u64, CleanYear>,
    /// Matched-contract counts by pop; forced loans never enter this ledger.
    pub new_counts: std::collections::BTreeMap<u64, Vec<NewCounter>>,
    /// Unsettled estates by dead pop identity.
    pub estates: std::collections::BTreeMap<u64, EstateHold>,
    /// The unsettled estates in the order in which they were captured.
    pub estate_order: Vec<u64>,
    /// Contract sides that moved and must be checked for range at the next contract stage.
    pub range_checks: Vec<RangeCheck>,
    /// Pops that another joined, whose contract limits the next stage checks.
    pub merged_pops: Vec<u64>,
}

impl Default for ContractBook {
    fn default() -> Self {
        Self {
            next_number: 1,
            year: None,
            records: std::collections::BTreeMap::new(),
            keeper_debts: std::collections::BTreeMap::new(),
            credit: std::collections::BTreeMap::new(),
            years: std::collections::BTreeMap::new(),
            new_counts: std::collections::BTreeMap::new(),
            estates: std::collections::BTreeMap::new(),
            estate_order: Vec::new(),
            range_checks: Vec::new(),
            merged_pops: Vec::new(),
        }
    }
}

impl Canonical for ContractBook {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.next_number.encode(out)?;
        self.year.encode(out)?;
        self.records.encode(out)?;
        self.keeper_debts.encode(out)?;
        self.credit.encode(out)?;
        self.years.encode(out)?;
        self.new_counts.encode(out)?;
        self.estates.encode(out)?;
        self.estate_order.encode(out)?;
        self.range_checks.encode(out)?;
        self.merged_pops.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let next_number = u64::decode(input)?;
        let year = Option::<u16>::decode(input)?;
        let records = std::collections::BTreeMap::<u64, Contract>::decode(input)?;
        let keeper_debts = std::collections::BTreeMap::<u64, KeeperDebt>::decode(input)?;
        let credit = std::collections::BTreeMap::<u64, Credit>::decode(input)?;
        let years = std::collections::BTreeMap::<u64, CleanYear>::decode(input)?;
        let new_counts = std::collections::BTreeMap::<u64, Vec<NewCounter>>::decode(input)?;
        let estates = std::collections::BTreeMap::<u64, EstateHold>::decode(input)?;
        let estate_order = Vec::<u64>::decode(input)?;
        let range_checks = Vec::<RangeCheck>::decode(input)?;
        let merged_pops = Vec::<u64>::decode(input)?;
        let order_set: std::collections::BTreeSet<_> = estate_order.iter().copied().collect();
        let mut debt_pairs = std::collections::BTreeSet::new();
        let invalid_debts = keeper_debts.iter().any(|(number, debt)| {
            let Some(record) = records.get(number) else {
                return true;
            };
            record.kind != "debt"
                || !record.directions.is_empty()
                || debt.principal_milli == 0
                || !debt_pairs.insert(record.parties)
        });
        if next_number == 0
            || records
                .iter()
                .any(|(key, record)| *key == 0 || *key >= next_number || *key != record.number)
            || invalid_debts
            || records
                .iter()
                .any(|(number, record)| record.kind == "debt" && !keeper_debts.contains_key(number))
            || estates.iter().any(|(key, estate)| *key != estate.pop)
            || order_set.len() != estate_order.len()
            || order_set.len() != estates.len()
            || order_set.iter().any(|id| !estates.contains_key(id))
            || new_counts.values().any(|entries| {
                entries
                    .windows(2)
                    .any(|pair| pair[0].group >= pair[1].group)
            })
        {
            return Err(CanonicalError::BadTag {
                ty: "contract creation number",
                tag: 0,
            });
        }
        Ok(Self {
            next_number,
            year,
            records,
            keeper_debts,
            credit,
            years,
            new_counts,
            estates,
            estate_order,
            range_checks,
            merged_pops,
        })
    }
}

impl ContractBook {
    /// Merge only one place's estate changes from a parallel collapse transition.
    /// The original snapshot must match the target estates still in this book;
    /// changes to another place or to any other part of the book are refused.
    ///
    /// # Errors
    /// Rejects a stale snapshot, changed estate identity or out-of-place mutation.
    pub fn merge_place_estate_changes(
        &mut self,
        original: &Self,
        changed: &Self,
        place: &str,
    ) -> Result<(), &'static str> {
        let mut normalized = changed.clone();
        normalized.estates.clone_from(&original.estates);
        let mut current = self.clone();
        current.estates.clone_from(&original.estates);
        if normalized != *original
            || current != *original
            || changed.estates.len() != original.estates.len()
            || self.estates.len() != original.estates.len()
            || original
                .estates
                .keys()
                .any(|id| !self.estates.contains_key(id))
        {
            return Err("collapse changed the contract book outside estates");
        }
        let mut updates = Vec::new();
        for (&id, before) in &original.estates {
            let after = changed
                .estates
                .get(&id)
                .ok_or("collapse changed estate identities")?;
            if after.pop != before.pop || after.place != before.place {
                return Err("collapse changed estate identities");
            }
            if before.place == place {
                if self.estates.get(&id) != Some(before) {
                    return Err("collapse estate snapshot is stale");
                }
                updates.push((id, after.clone()));
            } else if after != before {
                return Err("collapse changed another place's estate");
            }
        }
        for (id, estate) in updates {
            self.estates.insert(id, estate);
        }
        Ok(())
    }

    /// Open a keeper debt or add wages to the existing debtor-creditor pair.
    /// This does not deliver wages or charge credit; payday performs those steps.
    pub fn add_keeper_debt(
        &mut self,
        creditor: u64,
        debtor: u64,
        today: Date,
        amount_milli: u128,
    ) -> Option<u64> {
        if creditor == debtor || amount_milli == 0 {
            return None;
        }
        if let Some(number) = self.records.iter().find_map(|(&number, contract)| {
            (contract.kind == "debt" && contract.parties == [creditor, debtor]).then_some(number)
        }) {
            self.keeper_debts.get_mut(&number)?.add(amount_milli)?;
            let year = self.years.entry(debtor).or_default();
            year.owed = true;
            year.short = true;
            return Some(number);
        }
        let start = GameTime::from_date(today).ok()?.hours();
        let schedule = Schedule::new(today, Period::Monthly, None)?;
        let number = self.insert(Contract {
            kind: "debt".into(),
            parties: [creditor, debtor],
            start,
            number: 0,
            schedule,
            directions: Vec::new(),
        })?;
        self.keeper_debts.insert(
            number,
            KeeperDebt {
                principal_milli: amount_milli,
                given_value: 0,
            },
        );
        let year = self.years.entry(debtor).or_default();
        year.owed = true;
        year.short = true;
        Some(number)
    }

    /// Capture the last living ownership state before removing a pop's final person.
    ///
    /// # Errors
    /// Rejects duplicate holds, inconsistent ownership, or overflowing locks without changing the book.
    pub fn capture_estate(
        &mut self,
        place: &crate::PlaceState,
        pop: usize,
    ) -> Result<(), &'static str> {
        let id = place.pops.get(pop).ok_or("estate pop missing")?.id;
        if self.estates.contains_key(&id) {
            return Err("estate already held");
        }
        let stage = PlaceAssetStage::snapshot_with_estates(place, &self.estates)
            .ok_or("estate ownership invalid")?;
        let shares = stage
            .shares
            .iter()
            .map(|items| items.get(pop).copied().ok_or("estate share invalid"))
            .collect::<Result<Vec<_>, _>>()?;
        let mut locks = std::collections::BTreeMap::new();
        let mut made_locks = std::collections::BTreeMap::<(u32, u32), u64>::new();
        for hold in self.estates.values().filter(|hold| hold.place == place.id) {
            for (&building, resources) in &hold.buildings {
                for (&resource, &amount) in resources {
                    let total = locks.entry((building, resource)).or_insert(0_u64);
                    *total = total.checked_add(amount).ok_or("estate lock overflow")?;
                }
            }
            for (&building, goods) in &hold.building_made {
                for (&good, &amount) in goods {
                    let total = made_locks.entry((building, good)).or_default();
                    *total = total
                        .checked_add(amount)
                        .ok_or("estate make lock overflow")?;
                }
            }
        }
        let mut hold =
            EstateHold::capture(place, pop, &shares, &locks).ok_or("estate capture invalid")?;
        for (&building, resources) in &hold.buildings {
            let building_state = place
                .buildings
                .get(building as usize)
                .ok_or("estate building missing")?;
            for (&resource, &amount) in resources {
                let Resource::Good(good) = resource else {
                    continue;
                };
                let stock = building_state
                    .storehouse_accounts
                    .as_ref()
                    .map_or_else(
                        || building_state.stock.get(good as usize),
                        |accounts| accounts.communal.get(good as usize),
                    )
                    .copied()
                    .ok_or("estate good missing")?;
                let made = building_state.monthly_make.get(&good).copied().unwrap_or(0);
                let locked_make = made_locks.get(&(building, good)).copied().unwrap_or(0);
                let locked_total = locks.get(&(building, resource)).copied().unwrap_or(0);
                let locked_old = locked_total
                    .checked_sub(locked_make)
                    .ok_or("estate make lock invalid")?;
                let split = split_hold(stock, made, locked_old, locked_make, amount)
                    .ok_or("estate stock split invalid")?;
                if split.made > 0 {
                    hold.building_made
                        .entry(building)
                        .or_default()
                        .insert(good, split.made);
                }
            }
        }
        self.estates.insert(id, hold);
        self.estate_order.push(id);
        Ok(())
    }

    /// Undo a staged final death and remove the hold it created.
    pub fn cancel_estate(&mut self, pop: u64) {
        self.estates.remove(&pop);
        self.estate_order.retain(|&id| id != pop);
    }

    /// Reduce one pop's personal estate claim to the stock surviving spoilage.
    pub(crate) fn reconcile_personal_spoilage(
        &mut self,
        place: &str,
        pop: u64,
        good: u32,
        remaining: u64,
    ) {
        if let Some(hold) = self.estates.get_mut(&pop)
            && hold.place == place
            && let Some(locked) = hold.personal.get_mut(&good)
        {
            *locked = (*locked).min(remaining);
        }
    }

    /// Reduce the dead pop's private storehouse claim to its surviving account.
    pub(crate) fn reconcile_account_spoilage(
        &mut self,
        place: &str,
        pop: u64,
        building: u32,
        good: u32,
        remaining: u64,
    ) {
        if let Some(hold) = self.estates.get_mut(&pop)
            && hold.place == place
            && let Some(locked) = hold
                .accounts
                .get_mut(&building)
                .and_then(|goods| goods.get_mut(&good))
        {
            *locked = (*locked).min(remaining);
        }
    }

    /// Keep herd locks within the surviving heads, sharing a shortfall in saved hold order.
    /// Returns the total still held; an error leaves the book unchanged.
    ///
    /// # Errors
    /// Refuses an invalid saved order or arithmetic overflow.
    pub fn reconcile_herd_locks(
        &mut self,
        place: &str,
        building: u32,
        species: u32,
        heads: u64,
    ) -> Result<u64, &'static str> {
        let unique: std::collections::BTreeSet<_> = self.estate_order.iter().copied().collect();
        if unique.len() != self.estate_order.len() || unique.len() != self.estates.len() {
            return Err("estate order invalid");
        }
        let resource = Resource::Herd(species);
        let mut ids = Vec::new();
        let mut weights = Vec::new();
        for &id in &self.estate_order {
            let hold = self.estates.get(&id).ok_or("estate order invalid")?;
            if hold.place == place {
                let amount = hold
                    .buildings
                    .get(&building)
                    .and_then(|items| items.get(&resource))
                    .copied()
                    .unwrap_or(0);
                if amount > 0 {
                    ids.push(id);
                    weights.push(amount);
                }
            }
        }
        let total = weights
            .iter()
            .try_fold(0_u64, |sum, &amount| sum.checked_add(amount))
            .ok_or("estate herd lock overflow")?;
        if total <= heads {
            return Ok(total);
        }
        let reduced = crate::largest_remainder(heads, &weights)
            .map_err(|_| "estate herd allocation invalid")?;
        for (id, amount) in ids.into_iter().zip(reduced) {
            let items = self
                .estates
                .get_mut(&id)
                .and_then(|hold| hold.buildings.get_mut(&building))
                .ok_or("estate herd lock missing")?;
            *items.get_mut(&resource).ok_or("estate herd lock missing")? = amount;
        }
        Ok(heads)
    }

    /// Dissolve contracts whose two parties both have unsettled estates; neither estate owes the other.
    /// Returns the removed creation numbers in order and leaves credit and locks unchanged.
    pub fn dissolve_joint_estates(&mut self) -> Vec<u64> {
        let mut removed = Vec::new();
        let estates = &self.estates;
        self.records.retain(|number, contract| {
            let both_dead = contract.parties.iter().all(|pop| estates.contains_key(pop));
            if both_dead {
                removed.push(*number);
            }
            !both_dead
        });
        for number in &removed {
            self.keeper_debts.remove(number);
        }
        removed
    }

    /// Insert a validated record and assign the next never-reused number.
    /// Returns `None` without changing the book for self-contracts, missing kinds or exhaustion.
    pub fn insert(&mut self, mut contract: Contract) -> Option<u64> {
        if contract.kind.is_empty()
            || contract.parties[0] == contract.parties[1]
            || contract
                .directions
                .iter()
                .any(|direction| direction.payer > 1)
        {
            return None;
        }
        let number = self.next_number;
        let next = number.checked_add(1)?;
        if self.records.contains_key(&number) {
            return None;
        }
        contract.number = number;
        self.records.insert(number, contract);
        self.next_number = next;
        Some(number)
    }

    /// Read the same records from either party's side, in creation order.
    pub fn for_pop(&self, pop: u64) -> impl Iterator<Item = &Contract> {
        self.records
            .values()
            .filter(move |record| record.parties.contains(&pop))
    }

    /// Identify the newer records that a merged pop cannot keep under its side's active limits.
    /// Shared active-limit groups count across all kinds declaring the same group for that side.
    /// The returned pair is the creation number and the side charged with the forced end.
    /// Returns `None` if a record refers to a missing kind.
    #[must_use]
    pub fn merge_limit_ends(&self, pop: u64, kinds: &[ContractKind]) -> Option<Vec<(u64, u8)>> {
        let mut counts = std::collections::BTreeMap::<(&str, &str), u32>::new();
        let mut ends = Vec::new();
        let mut records: Vec<_> = self.for_pop(pop).collect();
        records.sort_by_key(|record| (record.start, record.number));
        for record in records {
            let kind = kinds.iter().find(|kind| kind.id == record.kind)?;
            let side = record.parties.iter().position(|party| *party == pop)?;
            let side_name = kind.sides[side].as_str();
            if let Some(&limit) = kind.active_limits.get(side_name) {
                let group = kind.active_limit_group(side_name);
                let count = counts.entry((group, side_name)).or_default();
                *count = count.checked_add(1)?;
                if *count > limit {
                    ends.push((record.number, u8::try_from(side).ok()?));
                }
            }
        }
        Some(ends)
    }

    /// Count active records for `pop` on `side_name` across every kind sharing `group`.
    #[must_use]
    pub fn active_group_count(
        &self,
        pop: u64,
        group: &str,
        side_name: &str,
        kinds: &[ContractKind],
    ) -> usize {
        self.records
            .values()
            .filter(|record| {
                let Some(kind) = kinds.iter().find(|item| item.id == record.kind) else {
                    return false;
                };
                record.parties.iter().enumerate().any(|(side, &party)| {
                    party == pop
                        && kind.sides[side] == side_name
                        && kind.active_limit_group(side_name) == group
                })
            })
            .count()
    }

    /// Apply CK-470's shortfall credit rule (max 50 pm proportional to `short / due`) and mark clean-year flags.
    ///
    /// # Errors
    /// Refuses missing credit or invalid shortfall ratio without changing credit.
    pub fn record_shortfall(
        &mut self,
        payer: u64,
        short: u128,
        due: u128,
    ) -> Result<(), &'static str> {
        if due == 0 {
            return Ok(());
        }
        self.years.entry(payer).or_default().owed = true;
        if short > 0 {
            self.years.entry(payer).or_default().short = true;
            self.credit
                .get_mut(&payer)
                .ok_or("contract payer credit missing")?
                .proportional_loss(50, short, due)
                .ok_or("contract credit loss invalid")?;
        }
        Ok(())
    }

    /// Save the moved side and both places as they stood at this movement, before rebinding.
    /// Contracts between the merging sides dissolve and need no range check.
    pub fn note_movement(
        &mut self,
        source: u64,
        destination: u64,
        destination_place: &str,
        locations: &std::collections::BTreeMap<u64, String>,
    ) -> Option<()> {
        if source == destination || destination_place.is_empty() {
            return None;
        }
        let checks: Option<Vec<_>> = self
            .for_pop(source)
            .filter_map(|record| {
                let side = record.parties.iter().position(|id| *id == source)?;
                let other = record.parties[1 - side];
                (other != destination).then(|| {
                    Some(RangeCheck {
                        number: record.number,
                        side: u8::try_from(side).ok()?,
                        destination: destination_place.to_owned(),
                        counterparty: locations.get(&other)?.clone(),
                    })
                })
            })
            .collect();
        self.range_checks.extend(checks?);
        Some(())
    }

    /// A newly created destination of a partial movement inherits its source's credit.
    /// Existing destinations keep their credit. No contracts move for a partial movement.
    pub fn note_partial_arrival(
        &mut self,
        source: u64,
        destination: u64,
        destination_is_new: bool,
    ) -> Option<()> {
        if source == destination {
            return None;
        }
        let credit = *self.credit.get(&source)?;
        if destination_is_new {
            if self.credit.contains_key(&destination) {
                return None;
            }
            self.credit.insert(destination, credit);
        } else if !self.credit.contains_key(&destination) {
            return None;
        }
        Some(())
    }

    /// A new pop, including a reused empty slot, inherits its founders' credit.
    /// A held estate or a surviving contract must never be taken over by arrivals.
    pub fn form_arrival(&mut self, source: u64, destination: u64) -> Option<()> {
        if source == destination
            || self.estates.contains_key(&destination)
            || self.for_pop(destination).next().is_some()
        {
            return None;
        }
        let credit = *self.credit.get(&source)?;
        self.credit.insert(destination, credit);
        self.years.remove(&destination);
        self.new_counts.remove(&destination);
        Some(())
    }

    /// Complete a full merge after the people and their assets move to the selected destination.
    /// Counterparty contracts dissolve without transfers; third-party contracts retain their creation order.
    /// The caller handles kind limits and any range break after this rebinding.
    pub fn merge_full(
        &mut self,
        source: u64,
        destination: u64,
        source_people: u64,
        destination_people: u64,
    ) -> Option<()> {
        if source == destination || source_people == 0 {
            return None;
        }
        let source_credit = *self.credit.get(&source)?;
        let merged = if destination_people == 0 {
            source_credit
        } else {
            self.credit.get(&destination)?.merged(
                destination_people,
                source_credit,
                source_people,
            )?
        };
        let mut next = self.clone();
        next.credit.remove(&source);
        next.credit.insert(destination, merged);
        if let Some(source_year) = next.years.remove(&source) {
            let dest_year = next.years.entry(destination).or_default();
            dest_year.owed |= source_year.owed;
            dest_year.short |= source_year.short;
        }
        if let Some(source_counts) = next.new_counts.remove(&source) {
            let dest_counts = next.new_counts.entry(destination).or_default();
            for source_count in source_counts {
                if let Some(dest_count) = dest_counts
                    .iter_mut()
                    .find(|item| item.group == source_count.group)
                {
                    if dest_count.window != source_count.window {
                        return None;
                    }
                    if source_count.number > dest_count.number {
                        *dest_count = source_count;
                    } else if source_count.number == dest_count.number {
                        dest_count.count = dest_count.count.checked_add(source_count.count)?;
                    }
                } else {
                    dest_counts.push(source_count);
                }
            }
            dest_counts.sort_by(|a, b| a.group.cmp(&b.group));
        }
        next.records.retain(|_, record| {
            for party in &mut record.parties {
                if *party == source {
                    *party = destination;
                }
            }
            record.parties[0] != record.parties[1]
        });
        next.keeper_debts
            .retain(|number, _| next.records.contains_key(number));
        let mut older = std::collections::BTreeMap::new();
        let mut duplicate = Vec::new();
        for (&number, record) in &next.records {
            if record.kind != "debt" {
                continue;
            }
            if let Some(&first) = older.get(&record.parties) {
                duplicate.push((first, number));
            } else {
                older.insert(record.parties, number);
            }
        }
        for (first, later) in duplicate {
            let additional = next.keeper_debts.remove(&later)?;
            next.keeper_debts.get_mut(&first)?.merge(&additional)?;
            next.records.remove(&later)?;
        }
        for pop in &mut next.merged_pops {
            if *pop == source {
                *pop = destination;
            }
        }
        if !next.merged_pops.contains(&destination) {
            next.merged_pops.push(destination);
        }
        *self = next;
        Some(())
    }

    /// Award a clean calendar year and clear its flags, before January's forced ends and payments.
    ///
    /// # Errors
    /// Refuses flags for a pop without saved credit, leaving the book unchanged.
    pub fn finish_year(&mut self) -> Result<(), &'static str> {
        if self.years.keys().any(|pop| !self.credit.contains_key(pop)) {
            return Err("clean-year credit missing");
        }
        for (pop, flags) in std::mem::take(&mut self.years) {
            if flags.owed && !flags.short {
                self.credit
                    .get_mut(&pop)
                    .ok_or("clean-year credit missing")?
                    .award(5);
            }
        }
        Ok(())
    }

    /// Enter the first contract stage of a calendar year, settling the prior year's flags once.
    ///
    /// # Errors
    /// Refuses a backwards clock or missing credit without changing the book.
    pub fn begin_year(&mut self, year: u16) -> Result<(), &'static str> {
        if self.year.is_some_and(|previous| year < previous) {
            return Err("contract year moved backwards");
        }
        if self.year.is_some_and(|previous| year > previous) {
            self.finish_year()?;
        }
        self.year = Some(year);
        Ok(())
    }

    /// Count matching contracts in the given calendar window, treating an older window as zero.
    #[must_use]
    pub fn matched_count(
        &self,
        pop: u64,
        group: &str,
        window: LimitWindow,
        today: Date,
    ) -> Option<u32> {
        if group.is_empty() {
            return None;
        }
        let current = window.number(today)?;
        let Some(counter) = self
            .new_counts
            .get(&pop)
            .and_then(|entries| entries.iter().find(|entry| entry.group == group))
        else {
            return Some(0);
        };
        if counter.window != window || counter.number > current {
            return None;
        }
        Some(if counter.number == current {
            counter.count
        } else {
            0
        })
    }

    /// Record one successful ordinary match; forced successors and renewals do not call this.
    /// Returns `None` for an invalid date or window, exhausted limit, or overflow, without mutation.
    pub fn note_match(&mut self, pop: u64, limit: &NewLimit, today: Date) -> Option<()> {
        let count = self.matched_count(pop, &limit.group, limit.window, today)?;
        if count >= limit.count {
            return None;
        }
        let number = limit.window.number(today)?;
        let next_count = count.checked_add(1)?;
        let entries = self.new_counts.entry(pop).or_default();
        if let Some(entry) = entries.iter_mut().find(|entry| entry.group == limit.group) {
            entry.number = number;
            entry.count = next_count;
        } else {
            entries.push(NewCounter {
                group: limit.group.clone(),
                window: limit.window,
                number,
                count: next_count,
            });
            entries.sort_by(|a, b| a.group.cmp(&b.group));
        }
        Some(())
    }
}
