//! Contract records, ordered payment bundles, and their saved encoding.

use super::{
    Canonical, CanonicalError, CleanYear, Credit, EstateHold, NewCounter, RangeCheck, Reader,
    Schedule, TermCarry,
};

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

/// A good or live herd species named in a contract, in the rules' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Resource {
    /// A whole unit of a good.
    Good(u32),
    /// One live animal of a species.
    Herd(u32),
}

impl Canonical for Resource {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        match self {
            Self::Good(index) => {
                0_u8.encode(out)?;
                index.encode(out)
            }
            Self::Herd(index) => {
                1_u8.encode(out)?;
                index.encode(out)
            }
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Good(u32::decode(input)?)),
            1 => Ok(Self::Herd(u32::decode(input)?)),
            tag => Err(CanonicalError::BadTag {
                ty: "contract resource",
                tag,
            }),
        }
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
    pub(super) next_number: u64,
    pub(super) year: Option<u16>,
    /// Active records; both parties refer to the same saved record.
    pub records: std::collections::BTreeMap<u64, Contract>,
    /// Saved value principal for keeper debts, keyed by contract creation number.
    pub keeper_debts: std::collections::BTreeMap<u64, crate::keeper_debt::KeeperDebt>,
    /// Each live or unsettled pop's saved credit.
    pub credit: std::collections::BTreeMap<u64, Credit>,
    /// The current calendar year's saved clean-year flags.
    pub years: std::collections::BTreeMap<u64, CleanYear>,
    /// Matched-contract counts by pop; forced loans never enter this ledger.
    pub new_counts: std::collections::BTreeMap<u64, Vec<NewCounter>>,
    /// Unsettled estates by dead pop identity.
    pub estates: std::collections::BTreeMap<u64, EstateHold>,
    pub(super) estate_order: Vec<u64>,
    pub(super) range_checks: Vec<RangeCheck>,
    pub(super) merged_pops: Vec<u64>,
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
        let keeper_debts =
            std::collections::BTreeMap::<u64, crate::keeper_debt::KeeperDebt>::decode(input)?;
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
