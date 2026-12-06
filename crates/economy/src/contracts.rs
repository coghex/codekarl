//! Contract timing and the whole-unit part of recurring payments.

use ck_sim::{Canonical, CanonicalError, Date, GameTime, Reader};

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

/// Find the least month-opening food price per calorie, breaking ties in good order.
#[must_use]
pub fn month_food_reference(rules: &crate::Rules, prices: &[u64]) -> Option<FoodReference> {
    if prices.len() != rules.goods.len() {
        return None;
    }
    let mut best: Option<FoodReference> = None;
    for (good, &price_milli) in rules.goods.iter().zip(prices) {
        if good.kcal == 0 {
            continue;
        }
        if price_milli == 0 {
            return None;
        }
        let candidate = FoodReference {
            price_milli,
            kcal: good.kcal,
        };
        if best.is_none_or(|old| {
            u128::from(candidate.price_milli) * u128::from(old.kcal)
                < u128::from(old.price_milli) * u128::from(candidate.kcal)
        }) {
            best = Some(candidate);
        }
    }
    best
}

/// Completion reward in whole per-mille, using exact integer arithmetic.
#[must_use]
pub fn completion_reward(given: u128, people: u64, reference: FoodReference) -> Option<u16> {
    if reference.price_milli == 0 || reference.kcal == 0 {
        return None;
    }
    if people == 0 {
        return Some(0);
    }
    let numerator = num_bigint::BigUint::from(given) * 20_u32 * reference.kcal;
    let denominator =
        num_bigint::BigUint::from(people) * 72_000_u32 * reference.price_milli * 1_000_000_u32;
    let quotient = numerator / denominator;
    if quotient >= num_bigint::BigUint::from(20_u8) {
        return Some(20);
    }
    u16::try_from(quotient.to_u32_digits().first().copied().unwrap_or(0)).ok()
}

/// When a contract kind considers new matches.
#[derive(Clone, Copy, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MatchTiming {
    /// Every contract stage.
    Daily,
    /// The first of each month.
    Monthly,
}

/// Calendar window for a limit on newly matched contracts.
#[derive(Clone, Copy, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LimitWindow {
    /// A calendar day.
    Day,
    /// A calendar month.
    Month,
    /// A calendar year.
    Year,
}

impl LimitWindow {
    fn number(self, date: Date) -> Option<u64> {
        let midnight = GameTime::from_date(Date { hour: 0, ..date }).ok()?;
        Some(match self {
            Self::Day => midnight.hours() / 24,
            Self::Month => u64::from(date.year) * 12 + u64::from(date.month - 1),
            Self::Year => u64::from(date.year),
        })
    }
}

impl Canonical for LimitWindow {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        match self {
            Self::Day => 0_u8,
            Self::Month => 1,
            Self::Year => 2,
        }
        .encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Day),
            1 => Ok(Self::Month),
            2 => Ok(Self::Year),
            tag => Err(CanonicalError::BadTag {
                ty: "contract limit window",
                tag,
            }),
        }
    }
}

/// A side's limit and its independent calendar window.
#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NewLimit {
    /// Shared identity across all kinds and limited sides in this group.
    pub group: String,
    /// Maximum matched records made in the window.
    pub count: u32,
    /// Calendar window that resets the count.
    pub window: LimitWindow,
}

/// One saved counter for a pop and limit group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewCounter {
    /// Shared limit group key.
    pub group: String,
    /// Window used by the group.
    pub window: LimitWindow,
    /// Calendar window number.
    pub number: u64,
    /// Matches made in that window.
    pub count: u32,
}

impl Canonical for NewCounter {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.group.encode(out)?;
        self.window.encode(out)?;
        self.number.encode(out)?;
        self.count.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let group = String::decode(input)?;
        if group.is_empty() {
            return Err(CanonicalError::BadTag {
                ty: "contract match counter",
                tag: 0,
            });
        }
        Ok(Self {
            group,
            window: LimitWindow::decode(input)?,
            number: u64::decode(input)?,
            count: u32::decode(input)?,
        })
    }
}

/// Consequence charged to a side when a contract ends by force.
#[derive(Clone, Copy, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ForcedEnd {
    /// What has changed hands stays where it is; remaining claims lapse.
    Forfeit,
    /// Settle the direction as if its term ended.
    CloseOut,
}

/// A data-defined contract kind; later slices supply the behavior named by its rule keys.
#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ContractKind {
    /// Stable data key.
    pub id: String,
    /// The two distinct side names, in saved party order.
    pub sides: [String; 2],
    /// Side that offers and sets terms, zero or one.
    pub offering_side: u8,
    /// When seekers check for an offer.
    pub timing: MatchTiming,
    /// Names of the seeking, term, offering acceptance and seeking acceptance rules.
    pub seeking_rule: String,
    /// Rule used by the offering side to set terms.
    pub term_rule: String,
    /// Rule used by the offering side to accept a seeker.
    pub offering_rule: String,
    /// Rule used by the seeking side to accept offered terms.
    pub seeker_rule: String,
    /// Maximum ground distance, or none for unlimited range.
    #[serde(default)]
    pub range_m: Option<u64>,
    /// Maximum active records by side name; absent limits are unrestricted.
    #[serde(default)]
    pub active_limits: std::collections::BTreeMap<String, u32>,
    /// Maximum new records by side name in the kind's period.
    #[serde(default)]
    pub new_limits: std::collections::BTreeMap<String, NewLimit>,
    /// Minimum credit of the seeking side in whole per-mille.
    pub minimum_credit_pm: i64,
    /// Whether each side can choose to break the contract.
    pub breakable_sides: [bool; 2],
    /// Forced-end consequence for each charged side.
    pub forced_end: [ForcedEnd; 2],
    /// Whether each side may be traded in a later slice.
    pub tradable_sides: [bool; 2],
    /// Period in days, or none for monthly periods.
    #[serde(default)]
    pub period_days: Option<i64>,
    /// Number of periods, or none for an open-ended contract.
    #[serde(default)]
    pub duration_periods: Option<i64>,
    /// Whether this kind permits an open-ended term.
    pub allow_open_ended: bool,
    /// Whole per-mille term rate.
    pub rate_pm: i64,
    /// Named future effects, whose rules are supplied by their own slices.
    #[serde(default)]
    pub effects: Vec<String>,
}

impl ContractKind {
    /// Return the invalid field and reason, if any.
    #[must_use]
    pub fn invalid(&self) -> Option<(&'static str, &'static str)> {
        if self.id.is_empty() {
            return Some(("id", "a contract kind needs an id"));
        }
        if self.sides.iter().any(String::is_empty) || self.sides[0] == self.sides[1] {
            return Some(("sides", "two distinct side names are required"));
        }
        if self.offering_side > 1 {
            return Some(("offering_side", "the offering side must be 0 or 1"));
        }
        if self
            .active_limits
            .keys()
            .any(|side| !self.sides.contains(side))
        {
            return Some(("active_limits", "limit names an unknown side"));
        }
        if self
            .new_limits
            .keys()
            .any(|side| !self.sides.contains(side))
        {
            return Some(("new_limits", "limit names an unknown side"));
        }
        if self.new_limits.values().any(|limit| limit.group.is_empty()) {
            return Some(("new_limits", "a limit group name is required"));
        }
        for (key, value) in [
            ("seeking_rule", &self.seeking_rule),
            ("term_rule", &self.term_rule),
            ("offering_rule", &self.offering_rule),
            ("seeker_rule", &self.seeker_rule),
        ] {
            if value.is_empty() {
                return Some((key, "a rule name is required"));
            }
        }
        if self.seeking_rule != "never" {
            return Some(("seeking_rule", "unknown contract seeking rule"));
        }
        if !(0..=1000).contains(&self.minimum_credit_pm) {
            return Some(("minimum_credit_pm", "credit must be within 0..=1000"));
        }
        if self
            .period_days
            .is_some_and(|days| days <= 0 || u16::try_from(days).is_err())
        {
            return Some((
                "period_days",
                "the period must be positive and representable",
            ));
        }
        if self
            .duration_periods
            .is_some_and(|duration| duration <= 0 || u32::try_from(duration).is_err())
        {
            return Some((
                "duration_periods",
                "the duration must be positive and representable",
            ));
        }
        if self.duration_periods.is_none() && !self.allow_open_ended {
            return Some(("duration_periods", "this kind requires a finite duration"));
        }
        if u16::try_from(self.rate_pm).is_err() {
            return Some(("rate_pm", "the rate must be nonnegative and representable"));
        }
        if self.effects.iter().any(String::is_empty) {
            return Some(("effects", "effect names must not be empty"));
        }
        None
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
        let payer = u8::decode(input)?;
        if payer > 1 {
            return Err(CanonicalError::BadTag {
                ty: "contract side",
                tag: payer,
            });
        }
        Ok(Self {
            given_value,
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

/// A dead pop's locked assets, kept at their original locations until settlement.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EstateHold {
    /// Dead pop's stable identity.
    pub pop: u64,
    /// Place at which the assets remain locked.
    pub place: String,
    /// The dead owner's last shares, retained for later deaths before this estate settles.
    pub owner_shares: std::collections::BTreeMap<u32, u16>,
    /// Personal stores by good index.
    pub personal: std::collections::BTreeMap<u32, u64>,
    /// Owned-building locks by building and resource, including live herds.
    pub buildings: std::collections::BTreeMap<u32, std::collections::BTreeMap<Resource, u64>>,
    /// Locked private storehouse account balances by building and good.
    pub accounts: std::collections::BTreeMap<u32, std::collections::BTreeMap<u32, u64>>,
}

/// Estate reservations at one place, used to exclude held assets without freeing their storage room.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceEstateLocks {
    personal: std::collections::BTreeMap<(usize, usize), u64>,
    accounts: std::collections::BTreeMap<(usize, usize, usize), u64>,
    buildings: std::collections::BTreeMap<(usize, Resource), u64>,
}

impl PlaceEstateLocks {
    pub(crate) fn set_herd_total(&mut self, building: usize, species: u32, held: u64) {
        let key = (building, Resource::Herd(species));
        if held == 0 {
            self.buildings.remove(&key);
        } else {
            self.buildings.insert(key, held);
        }
    }

    /// Whether no assets are reserved at this place.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.personal.is_empty() && self.accounts.is_empty() && self.buildings.is_empty()
    }

    /// Collect saved holds for this place. Returns `None` on invalid identities or overflowing totals.
    #[must_use]
    pub fn snapshot(place: &crate::PlaceState, book: &ContractBook) -> Option<Self> {
        let mut locks = Self::default();
        for hold in book.estates.values().filter(|hold| hold.place == place.id) {
            let pop = place.pops.iter().position(|pop| pop.id == hold.pop)?;
            for (&good, &units) in &hold.personal {
                let key = (pop, usize::try_from(good).ok()?);
                let total = locks.personal.entry(key).or_insert(0_u64);
                *total = total.checked_add(units)?;
            }
            for (&building, goods) in &hold.accounts {
                for (&good, &units) in goods {
                    let key = (
                        usize::try_from(building).ok()?,
                        pop,
                        usize::try_from(good).ok()?,
                    );
                    let total = locks.accounts.entry(key).or_insert(0_u64);
                    *total = total.checked_add(units)?;
                }
            }
            for (&building, resources) in &hold.buildings {
                for (&resource, &units) in resources {
                    let key = (usize::try_from(building).ok()?, resource);
                    let total = locks.buildings.entry(key).or_insert(0_u64);
                    *total = total.checked_add(units)?;
                }
            }
        }
        Some(locks)
    }

    /// The spendable portion of a personal stock; returns `None` if the hold exceeds stock.
    #[must_use]
    pub fn personal_available(&self, pop: usize, good: usize, physical: u64) -> Option<u64> {
        physical.checked_sub(*self.personal.get(&(pop, good)).unwrap_or(&0))
    }

    /// The spendable portion of one private account; it does not include communal locks.
    #[must_use]
    pub fn account_available(
        &self,
        building: usize,
        pop: usize,
        good: usize,
        physical: u64,
    ) -> Option<u64> {
        physical.checked_sub(*self.accounts.get(&(building, pop, good)).unwrap_or(&0))
    }

    /// The spendable portion of a building good or herd; for a storehouse pass the communal balance.
    #[must_use]
    pub fn building_available(
        &self,
        building: usize,
        resource: Resource,
        physical: u64,
    ) -> Option<u64> {
        physical.checked_sub(*self.buildings.get(&(building, resource)).unwrap_or(&0))
    }

    /// Make a read-only inventory view for supply calculations. Do not use it to calculate storage room or commit it as a place.
    /// Returns `None` if a saved hold exceeds its physical source.
    #[must_use]
    pub fn supply_view(&self, place: &crate::PlaceState) -> Option<crate::PlaceState> {
        let mut view = place.clone();
        for (&(pop, good), &units) in &self.personal {
            let stock = view.pops.get_mut(pop)?.stock.get_mut(good)?;
            *stock = stock.checked_sub(units)?;
        }
        for (&(building, pop, good), &units) in &self.accounts {
            crate::debit_storehouse(view.buildings.get_mut(building)?, Some(pop), good, units)
                .ok()?;
        }
        for (&(building, resource), &units) in &self.buildings {
            let building = view.buildings.get_mut(building)?;
            match resource {
                Resource::Good(good) => {
                    let good = usize::try_from(good).ok()?;
                    if building.storehouse_accounts.is_some() {
                        crate::debit_storehouse(building, None, good, units).ok()?;
                    } else {
                        let stock = building.stock.get_mut(good)?;
                        *stock = stock.checked_sub(units)?;
                    }
                }
                Resource::Herd(species) => {
                    let herd = building.herds.get_mut(usize::try_from(species).ok()?)?;
                    *herd = herd.checked_sub(units)?;
                }
            }
        }
        Some(view)
    }
}

impl EstateHold {
    /// Preserve earlier estates' saved shares while scaling living owners into the remaining share.
    /// Living weights are in pop order; an empty living vector leaves the remaining share unowned.
    #[must_use]
    pub fn living_shares(living: &[u64], held_shares: &[u16]) -> Option<Vec<u64>> {
        let held = held_shares
            .iter()
            .try_fold(0_u64, |sum, &share| sum.checked_add(u64::from(share)))?;
        let available = 1000_u64.checked_sub(held)?;
        if living.iter().all(|&weight| weight == 0) {
            return Some(vec![0; living.len()]);
        }
        crate::largest_remainder(available, living).ok()
    }

    /// Draw locked goods directly in estate order: personal stores, building locks, then private accounts.
    /// Storehouse ownership locks debit the communal account, never another pop's private account.
    /// The hold and place are unchanged on invalid dimensions, missing assets or arithmetic failure.
    pub fn draw_good(
        &mut self,
        place: &mut crate::PlaceState,
        good: u32,
        requested: u64,
    ) -> Option<u64> {
        if place.id != self.place {
            return None;
        }
        let mut hold = self.clone();
        let mut next = place.clone();
        let pop = next.pops.iter().position(|pop| pop.id == hold.pop)?;
        let index = usize::try_from(good).ok()?;
        let mut remaining = requested;
        if let Some(locked) = hold.personal.get_mut(&good) {
            let amount = remaining.min(*locked);
            let stock = next.pops.get_mut(pop)?.stock.get_mut(index)?;
            *stock = stock.checked_sub(amount)?;
            *locked -= amount;
            remaining -= amount;
        }
        for (&slot, resources) in &mut hold.buildings {
            if remaining == 0 {
                break;
            }
            let Some(locked) = resources.get_mut(&Resource::Good(good)) else {
                continue;
            };
            let amount = remaining.min(*locked);
            let building = next.buildings.get_mut(usize::try_from(slot).ok()?)?;
            if building.storehouse_accounts.is_some() {
                crate::debit_storehouse(building, None, index, amount).ok()?;
            } else {
                let stock = building.stock.get_mut(index)?;
                *stock = stock.checked_sub(amount)?;
            }
            *locked -= amount;
            remaining -= amount;
        }
        for (&slot, goods) in &mut hold.accounts {
            if remaining == 0 {
                break;
            }
            let Some(locked) = goods.get_mut(&good) else {
                continue;
            };
            let amount = remaining.min(*locked);
            let building = next.buildings.get_mut(usize::try_from(slot).ok()?)?;
            crate::debit_storehouse(building, Some(pop), index, amount).ok()?;
            *locked -= amount;
            remaining -= amount;
        }
        *self = hold;
        *place = next;
        Some(requested - remaining)
    }

    /// Draw locked live heads directly, carrying their proportional fleece with them.
    /// The hold and place are unchanged on missing assets or arithmetic failure.
    pub fn draw_herd(
        &mut self,
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        species: u32,
        requested: u64,
    ) -> Option<HerdTransfer> {
        if place.id != self.place {
            return None;
        }
        let mut hold = self.clone();
        let mut next = place.clone();
        let index = usize::try_from(species).ok()?;
        let name = &rules.herd_species.get(index)?.animal;
        let mut remaining = requested;
        let mut fleece = 0_u64;
        for (&slot, resources) in &mut hold.buildings {
            if remaining == 0 {
                break;
            }
            let Some(locked) = resources.get_mut(&Resource::Herd(species)) else {
                continue;
            };
            let amount = remaining.min(*locked);
            let building = next.buildings.get_mut(usize::try_from(slot).ok()?)?;
            let heads = building.herds.get_mut(index)?;
            if amount > *heads {
                return None;
            }
            if let Some(stored) = building.recipe_state.fleece.get_mut(name) {
                let carried = crate::herd::fleece_share(*stored, *heads, amount).ok()?;
                *stored -= carried;
                fleece = fleece.checked_add(carried)?;
            }
            *heads -= amount;
            *locked -= amount;
            remaining -= amount;
        }
        *self = hold;
        *place = next;
        Some(HerdTransfer {
            heads: requested - remaining,
            fleece,
        })
    }

    /// Lock a dying pop's assets using its last living ownership shares in whole per-mille.
    /// `already_locked` combines earlier estate building locks; each new lock is capped by the physical remainder.
    /// Returns `None` for invalid dimensions, shares, existing locks, or arithmetic.
    #[must_use]
    pub fn capture(
        place: &crate::PlaceState,
        pop: usize,
        shares: &[u64],
        already_locked: &std::collections::BTreeMap<(u32, Resource), u64>,
    ) -> Option<Self> {
        use std::collections::BTreeMap;
        if shares.len() != place.buildings.len() || shares.iter().any(|&share| share > 1000) {
            return None;
        }
        let owner = place.pops.get(pop)?;
        let mut hold = Self {
            pop: owner.id,
            place: place.id.clone(),
            owner_shares: BTreeMap::new(),
            personal: BTreeMap::new(),
            buildings: BTreeMap::new(),
            accounts: BTreeMap::new(),
        };
        for (good, &units) in owner
            .stock
            .iter()
            .enumerate()
            .filter(|(_, units)| **units > 0)
        {
            hold.personal.insert(u32::try_from(good).ok()?, units);
        }
        for (index, building) in place.buildings.iter().enumerate() {
            let slot = u32::try_from(index).ok()?;
            if shares[index] > 0 {
                hold.owner_shares
                    .insert(slot, u16::try_from(shares[index]).ok()?);
            }
            if let Some(accounts) = &building.storehouse_accounts {
                let mut saved = BTreeMap::new();
                for (good, &units) in accounts
                    .pops
                    .get(pop)?
                    .iter()
                    .enumerate()
                    .filter(|(_, units)| **units > 0)
                {
                    saved.insert(u32::try_from(good).ok()?, units);
                }
                if !saved.is_empty() {
                    hold.accounts.insert(slot, saved);
                }
                // A storehouse's physical stock also contains other pops' private accounts.
                // Ownership locks apply only to the communal account, separately from this pop's private account.
                let mut communal_locks = BTreeMap::new();
                for (good, &units) in accounts.communal.iter().enumerate() {
                    let resource = Resource::Good(u32::try_from(good).ok()?);
                    let unlocked =
                        units.checked_sub(*already_locked.get(&(slot, resource)).unwrap_or(&0))?;
                    let share =
                        u64::try_from(u128::from(units) * u128::from(shares[index]) / 1000).ok()?;
                    if share.min(unlocked) > 0 {
                        communal_locks.insert(resource, share.min(unlocked));
                    }
                }
                for (species, &units) in building.herds.iter().enumerate() {
                    let resource = Resource::Herd(u32::try_from(species).ok()?);
                    let unlocked =
                        units.checked_sub(*already_locked.get(&(slot, resource)).unwrap_or(&0))?;
                    let share =
                        u64::try_from(u128::from(units) * u128::from(shares[index]) / 1000).ok()?;
                    if share.min(unlocked) > 0 {
                        communal_locks.insert(resource, share.min(unlocked));
                    }
                }
                if !communal_locks.is_empty() {
                    hold.buildings.insert(slot, communal_locks);
                }
                continue;
            }
            let mut saved = BTreeMap::new();
            for (index, &units) in building.stock.iter().enumerate() {
                let resource = Resource::Good(u32::try_from(index).ok()?);
                let unlocked =
                    units.checked_sub(*already_locked.get(&(slot, resource)).unwrap_or(&0))?;
                let share = u64::try_from(
                    u128::from(units) * u128::from(shares[usize::try_from(slot).ok()?]) / 1000,
                )
                .ok()?;
                if share.min(unlocked) > 0 {
                    saved.insert(resource, share.min(unlocked));
                }
            }
            for (index, &units) in building.herds.iter().enumerate() {
                let resource = Resource::Herd(u32::try_from(index).ok()?);
                let unlocked =
                    units.checked_sub(*already_locked.get(&(slot, resource)).unwrap_or(&0))?;
                let share = u64::try_from(
                    u128::from(units) * u128::from(shares[usize::try_from(slot).ok()?]) / 1000,
                )
                .ok()?;
                if share.min(unlocked) > 0 {
                    saved.insert(resource, share.min(unlocked));
                }
            }
            if !saved.is_empty() {
                hold.buildings.insert(slot, saved);
            }
        }
        Some(hold)
    }
}

impl Canonical for EstateHold {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.pop.encode(out)?;
        self.place.encode(out)?;
        self.owner_shares.encode(out)?;
        self.personal.encode(out)?;
        self.buildings.encode(out)?;
        self.accounts.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let pop = u64::decode(input)?;
        let place = String::decode(input)?;
        if place.is_empty() {
            return Err(CanonicalError::BadTag {
                ty: "estate place",
                tag: 0,
            });
        }
        let owner_shares = std::collections::BTreeMap::<u32, u16>::decode(input)?;
        if owner_shares
            .values()
            .any(|share| *share == 0 || *share > 1000)
        {
            return Err(CanonicalError::BadTag {
                ty: "estate owner share",
                tag: 0,
            });
        }
        Ok(Self {
            pop,
            place,
            owner_shares,
            personal: std::collections::BTreeMap::decode(input)?,
            buildings: std::collections::BTreeMap::decode(input)?,
            accounts: std::collections::BTreeMap::decode(input)?,
        })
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
struct RangeCheck {
    number: u64,
    side: u8,
    destination: String,
    counterparty: String,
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

/// The shared world book, indexed by never-reused creation number and stable pop identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractBook {
    next_number: u64,
    year: Option<u16>,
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
    estate_order: Vec<u64>,
    range_checks: Vec<RangeCheck>,
    merged_pops: Vec<u64>,
}

/// Asset and price operations used by a contract stage; the book runs them on a clone and commits together.
pub trait SettlementHost: Clone {
    /// Move up to `requested` whole units from payer to receiver, returning the amount debited.
    ///
    /// # Errors
    /// Refuses malformed assets or failed receipt routing.
    fn transfer(
        &mut self,
        payer: u64,
        receiver: u64,
        resource: Resource,
        requested: u64,
    ) -> Result<u64, &'static str>;
    /// Current value of one whole unit at the payer's place, in billionths of a price unit.
    ///
    /// # Errors
    /// Refuses an invalid resource, place or price.
    fn unit_value(&self, payer: u64, resource: Resource) -> Result<u128, &'static str>;
}

/// Additional capacity check used before an initial payment is committed.
pub trait InitialPaymentHost: SettlementHost {
    /// Whether the receiver can hold the entire payment without the overflow route.
    ///
    /// # Errors
    /// Refuses malformed capacity or unknown identities.
    fn can_receive(
        &self,
        receiver: u64,
        resource: Resource,
        requested: u64,
    ) -> Result<bool, &'static str>;
}

/// Asset queries needed by close-out after the due-payment pass.
pub trait CloseoutHost: SettlementHost {
    /// All substitutable goods, including live-herd resources, in canonical good order.
    fn substitutable(&self) -> Vec<Resource>;
    /// Whole units the payer can still draw in this stage.
    ///
    /// # Errors
    /// Refuses malformed assets, ownership or locks.
    fn available(&self, payer: u64, resource: Resource) -> Result<u64, &'static str>;
    /// Population and saved month food reference used for completion credit.
    ///
    /// # Errors
    /// Refuses a missing payer, missing food reference or overflowing population.
    fn completion_context(
        &self,
        _payer: u64,
    ) -> Result<Option<(u64, FoodReference)>, &'static str> {
        Ok(None)
    }
}

/// Unpaid named quantities after the in-kind pass of a close-out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedRemainder {
    /// Unpaid arrears, in whole units.
    pub arrears: OrderedBundle<u64>,
    /// Unpaid final payment or principal, in millionths of a unit.
    pub principal: OrderedBundle<PrincipalPart>,
    /// Value of the original claim at the payer's current prices, in billionths.
    pub due_value: u128,
}

/// Pay named arrears first, then whole units of the final payment or principal.
/// Fractional principal remains for the substitute pass. On failure the host is unchanged.
///
/// # Errors
/// Refuses missing prices, overflowing values or failed asset operations.
pub fn pay_named_closeout<H: SettlementHost>(
    host: &mut H,
    payer: u64,
    receiver: u64,
    arrears: &OrderedBundle<u64>,
    principal: &OrderedBundle<PrincipalPart>,
) -> Result<NamedRemainder, &'static str> {
    let mut next = host.clone();
    let mut result = NamedRemainder {
        arrears: arrears.clone(),
        principal: principal.clone(),
        due_value: 0,
    };
    for entry in arrears.iter() {
        let (resource, amount) = (entry.resource, entry.value);
        let price = next.unit_value(payer, resource)?;
        if price == 0 {
            return Err("contract unit value is zero");
        }
        result.due_value = result
            .due_value
            .checked_add(
                u128::from(amount)
                    .checked_mul(price)
                    .ok_or("contract value overflow")?,
            )
            .ok_or("contract value overflow")?;
    }
    for entry in principal.iter() {
        let (resource, part) = (entry.resource, &entry.value);
        let price = next.unit_value(payer, resource)?;
        if price == 0 || price % 1_000_000 != 0 {
            return Err("invalid contract price");
        }
        let value = part
            .millionths
            .checked_mul(price / 1_000_000)
            .ok_or("contract value overflow")?;
        result.due_value = result
            .due_value
            .checked_add(value)
            .ok_or("contract value overflow")?;
    }
    for entry in arrears.iter() {
        let (resource, amount) = (entry.resource, entry.value);
        let paid = next.transfer(payer, receiver, resource, amount)?;
        let missing = amount
            .checked_sub(paid)
            .ok_or("contract transfer exceeds arrears")?;
        *result
            .arrears
            .get_mut(resource)
            .ok_or("contract arrears missing")? = missing;
    }
    for entry in principal.iter() {
        let (resource, part) = (entry.resource, &entry.value);
        let whole = u64::try_from(part.millionths / 1_000_000)
            .map_err(|_| "contract principal too large")?;
        let paid = next.transfer(payer, receiver, resource, whole)?;
        if paid > whole {
            return Err("contract transfer exceeds principal");
        }
        result
            .principal
            .get_mut(resource)
            .ok_or("contract principal missing")?
            .millionths -= u128::from(paid) * 1_000_000;
    }
    *host = next;
    Ok(result)
}

/// A candidate's offered terms and precomputed kind-specific acceptance decisions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// Offering pop's stable identity.
    pub offerer: u64,
    /// Ground distance from the seeker.
    pub distance_m: u64,
    /// Canonical place/pop order for equal-distance ties.
    pub order: (u32, u32),
    /// Whether the offering side's kind-specific rule accepts.
    pub offerer_accepts: bool,
    /// Whether the seeker's kind-specific rule accepts the offered terms.
    pub seeker_accepts: bool,
    /// Exact terms set by this offering side.
    pub contract: Contract,
}

/// Supplies a kind's seeking and offer rules from the current stage state.
/// Returning `None` means this pop does not seek; returned terms are checked and committed by the engine.
pub trait MatchPolicy {
    /// Evaluate this kind for one seeker after all earlier matches have committed.
    ///
    /// # Errors
    /// Refuses an unknown or invalid authored rule.
    fn offers(
        &mut self,
        kind: &ContractKind,
        seeker: u64,
        today: Date,
        world: &WorldAssets<'_>,
        book: &ContractBook,
    ) -> Result<Option<Vec<Offer>>, &'static str>;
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

impl ContractBook {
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
            crate::keeper_debt::KeeperDebt {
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
        for hold in self.estates.values().filter(|hold| hold.place == place.id) {
            for (&building, resources) in &hold.buildings {
                for (&resource, &amount) in resources {
                    let total = locks.entry((building, resource)).or_insert(0_u64);
                    *total = total.checked_add(amount).ok_or("estate lock overflow")?;
                }
            }
        }
        let hold =
            EstateHold::capture(place, pop, &shares, &locks).ok_or("estate capture invalid")?;
        self.estates.insert(id, hold);
        self.estate_order.push(id);
        Ok(())
    }

    /// Undo a staged final death and remove the hold it created.
    pub fn cancel_estate(&mut self, pop: u64) {
        self.estates.remove(&pop);
        self.estate_order.retain(|&id| id != pop);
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

    pub(crate) fn reconcile_herd_step(
        &mut self,
        place: &str,
        building: u32,
        species: u32,
        starting: u64,
        step: &crate::herd::ResultStep,
    ) -> Result<u64, &'static str> {
        let after_natural = starting
            .checked_sub(step.natural_deaths)
            .ok_or("natural death overflow")?;
        if after_natural
            .checked_add(step.births)
            .and_then(|heads| heads.checked_sub(step.cap_deaths))
            != Some(step.heads)
        {
            return Err("herd step inconsistent");
        }
        if self.estates.is_empty() && self.estate_order.is_empty() {
            return Ok(0);
        }
        let mut next = self.clone();
        next.reconcile_herd_locks(place, building, species, after_natural)?;
        let held = next.reconcile_herd_locks(place, building, species, step.heads)?;
        *self = next;
        Ok(held)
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
    /// The returned pair is the creation number and the side charged with the forced end.
    /// Returns `None` if a record refers to a missing kind.
    #[must_use]
    pub fn merge_limit_ends(&self, pop: u64, kinds: &[ContractKind]) -> Option<Vec<(u64, u8)>> {
        let mut counts = std::collections::BTreeMap::<(&str, usize), u32>::new();
        let mut ends = Vec::new();
        let mut records: Vec<_> = self.for_pop(pop).collect();
        records.sort_by_key(|record| (record.start, record.number));
        for record in records {
            let kind = kinds.iter().find(|kind| kind.id == record.kind)?;
            let side = record.parties.iter().position(|party| *party == pop)?;
            if let Some(&limit) = kind.active_limits.get(&kind.sides[side]) {
                let count = counts.entry((&kind.id, side)).or_default();
                *count = count.checked_add(1)?;
                if *count > limit {
                    ends.push((record.number, u8::try_from(side).ok()?));
                }
            }
        }
        Some(ends)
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

    /// Resolve saved movement and merge checks into the contract sides to end.
    /// `nearby` must cover every authored contract range; an absent other place is outside that range.
    ///
    /// # Errors
    /// Rejects a missing kind or neighbour row; this does not clear the saved checks.
    pub fn pending_forced_ends(
        &self,
        kinds: &[ContractKind],
        nearby: &std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    ) -> Result<Vec<(u64, u8)>, &'static str> {
        let mut ends = std::collections::BTreeMap::new();
        for check in &self.range_checks {
            let Some(record) = self.records.get(&check.number) else {
                continue;
            };
            if record
                .parties
                .iter()
                .any(|pop| self.estates.contains_key(pop))
            {
                continue;
            }
            let kind = kinds
                .iter()
                .find(|kind| kind.id == record.kind)
                .ok_or("contract kind missing")?;
            let Some(range) = kind.range_m else { continue };
            let in_range = if check.destination == check.counterparty {
                true
            } else {
                nearby
                    .get(&check.destination)
                    .ok_or("contract neighbour row missing")?
                    .iter()
                    .any(|place| {
                        place.id == check.counterparty && u64::from(place.distance_m) <= range
                    })
            };
            if !in_range {
                ends.entry(check.number).or_insert(check.side);
            }
        }
        let mut remaining = self.clone();
        remaining.records.retain(|_, record| {
            !record
                .parties
                .iter()
                .any(|pop| self.estates.contains_key(pop))
        });
        for number in ends.keys() {
            remaining.records.remove(number);
        }
        for &pop in &self.merged_pops {
            for (number, side) in remaining
                .merge_limit_ends(pop, kinds)
                .ok_or("contract kind missing")?
            {
                ends.entry(number).or_insert(side);
                remaining.records.remove(&number);
            }
        }
        Ok(ends.into_iter().collect())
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

    /// Commit all initial transfers and one record together, or leave the book and assets unchanged.
    /// `minimum_credit` is omitted for forced contracts; ordinary offers check the seeking party.
    ///
    /// # Errors
    /// Refuses invalid parties, missing credit or failed asset operations without committing a partial match.
    pub fn commit_initial<H: InitialPaymentHost>(
        &mut self,
        host: &mut H,
        contract: Contract,
        seeker: u64,
        minimum_credit: Option<u16>,
    ) -> Result<Option<u64>, &'static str> {
        if !contract.parties.contains(&seeker)
            || contract.parties[0] == contract.parties[1]
            || contract.kind.is_empty()
        {
            return Err("invalid contract parties");
        }
        if let Some(minimum) = minimum_credit {
            if minimum > 1000 {
                return Err("invalid contract minimum credit");
            }
            if self
                .credit
                .get(&seeker)
                .ok_or("seeker credit missing")?
                .value()
                < minimum
            {
                return Ok(None);
            }
        }
        let mut next_assets = host.clone();
        for direction in &contract.directions {
            let side = usize::from(direction.payer);
            if side > 1 {
                return Err("invalid contract side");
            }
            let payer = contract.parties[side];
            let receiver = contract.parties[1 - side];
            for item in direction.initial.iter() {
                if !next_assets.can_receive(receiver, item.resource, item.value)? {
                    return Ok(None);
                }
                if next_assets.transfer(payer, receiver, item.resource, item.value)? != item.value {
                    return Ok(None);
                }
            }
        }
        let mut next_book = self.clone();
        let number = next_book
            .insert(contract)
            .ok_or("contract creation failed")?;
        *self = next_book;
        *host = next_assets;
        Ok(Some(number))
    }

    /// Consider offers nearest first, committing the first fully payable and receivable match.
    /// Limits count active records of this kind; `None` means no active-record limit.
    ///
    /// # Errors
    /// Refuses inconsistent terms or asset operations without a partial initial payment.
    #[expect(
        clippy::too_many_arguments,
        reason = "Matching uses the kind's range, limits and acceptance threshold together."
    )]
    pub fn match_offers<H: InitialPaymentHost>(
        &mut self,
        host: &mut H,
        seeker: u64,
        kind: &str,
        max_distance_m: u64,
        seeker_limit: Option<usize>,
        offerer_limit: Option<usize>,
        minimum_credit: u16,
        today: Date,
        seeker_new_limit: Option<&NewLimit>,
        offerer_new_limit: Option<&NewLimit>,
        offers: &[Offer],
    ) -> Result<Option<u64>, &'static str> {
        let count = |book: &Self, pop, side: u8| {
            book.records
                .values()
                .filter(|record| record.kind == kind && record.parties[usize::from(side)] == pop)
                .count()
        };
        let mut ordered: Vec<_> = offers.iter().collect();
        ordered.sort_by_key(|offer| (offer.distance_m, offer.order));
        for offer in ordered {
            if offer.distance_m > max_distance_m
                || offer.offerer == seeker
                || !offer.offerer_accepts
                || !offer.seeker_accepts
            {
                continue;
            }
            if offer.contract.kind != kind
                || !offer.contract.parties.contains(&seeker)
                || !offer.contract.parties.contains(&offer.offerer)
            {
                return Err("offer parties or kind differ");
            }
            let seeker_side = u8::try_from(
                offer
                    .contract
                    .parties
                    .iter()
                    .position(|&pop| pop == seeker)
                    .ok_or("seeker missing")?,
            )
            .map_err(|_| "invalid side")?;
            let offerer_side = 1 - seeker_side;
            if seeker_limit.is_some_and(|limit| count(self, seeker, seeker_side) >= limit)
                || offerer_limit
                    .is_some_and(|limit| count(self, offer.offerer, offerer_side) >= limit)
            {
                continue;
            }
            if let Some(limit) = seeker_new_limit
                && self
                    .matched_count(seeker, &limit.group, limit.window, today)
                    .ok_or("invalid seeker match counter")?
                    >= limit.count
            {
                continue;
            }
            if let Some(limit) = offerer_new_limit
                && self
                    .matched_count(offer.offerer, &limit.group, limit.window, today)
                    .ok_or("invalid offerer match counter")?
                    >= limit.count
            {
                continue;
            }
            let mut book = self.clone();
            let mut assets = host.clone();
            if let Some(number) = book.commit_initial(
                &mut assets,
                offer.contract.clone(),
                seeker,
                Some(minimum_credit),
            )? {
                if let Some(limit) = seeker_new_limit {
                    book.note_match(seeker, limit, today)
                        .ok_or("invalid seeker match counter")?;
                }
                if let Some(limit) = offerer_new_limit {
                    book.note_match(offer.offerer, limit, today)
                        .ok_or("invalid offerer match counter")?;
                }
                *self = book;
                *host = assets;
                return Ok(Some(number));
            }
        }
        Ok(None)
    }

    /// Pay the day's due terms in creation order and return the records reaching their last period.
    /// Arrears are paid before new units in each direction. All changes commit together.
    ///
    /// # Errors
    /// Refuses an invalid schedule, missing credit or failed/overflowing asset operation without changing either input.
    #[expect(
        clippy::too_many_lines,
        reason = "The atomic due pass keeps ordered accrual, transfers and credit accounting together."
    )]
    pub fn pay_due<H: SettlementHost>(
        &mut self,
        host: &mut H,
        today: Date,
    ) -> Result<Vec<u64>, &'static str> {
        let mut book = self.clone();
        let mut assets = host.clone();
        let mut closing = Vec::new();
        for (number, record) in &mut book.records {
            if record.kind == "debt" {
                continue;
            }
            let Some(last) = record.schedule.take_due(today)? else {
                continue;
            };
            for direction in &mut record.directions {
                let side = usize::from(direction.payer);
                if side > 1 {
                    return Err("invalid contract side");
                }
                let payer = record.parties[side];
                let receiver = record.parties[1 - side];
                let mut due_value = 0_u128;
                let mut short_value = 0_u128;
                let mut due_items = Vec::new();
                for entry in direction.term.iter_mut() {
                    let resource = entry.resource;
                    let item = &mut entry.value;
                    let fresh = item
                        .carry
                        .accrue(item.base_millionths, direction.rate_pm, last)
                        .ok_or("term accrual overflow")?;
                    let due = item
                        .arrears
                        .checked_add(fresh)
                        .ok_or("contract arrears overflow")?;
                    if due == 0 {
                        continue;
                    }
                    direction.term_due_once = true;
                    let value = assets.unit_value(payer, resource)?;
                    if value == 0 {
                        return Err("contract unit value is zero");
                    }
                    due_value = due_value
                        .checked_add(
                            u128::from(due)
                                .checked_mul(value)
                                .ok_or("contract value overflow")?,
                        )
                        .ok_or("contract value overflow")?;
                    due_items.push((resource, fresh, value));
                }
                if !due_items.is_empty() {
                    book.years.entry(payer).or_default().owed = true;
                }
                // Every old arrear in this direction is settled before any new term unit.
                for (resource, _, value) in &due_items {
                    let item = direction
                        .term
                        .get_mut(*resource)
                        .ok_or("contract term missing")?;
                    if item.arrears == 0 {
                        continue;
                    }
                    let paid = assets.transfer(payer, receiver, *resource, item.arrears)?;
                    if paid > item.arrears {
                        return Err("contract transfer exceeds arrears");
                    }
                    direction.given_value = direction
                        .given_value
                        .checked_add(
                            u128::from(paid)
                                .checked_mul(*value)
                                .ok_or("contract value overflow")?,
                        )
                        .ok_or("contract value overflow")?;
                    item.arrears -= paid;
                }
                for (resource, fresh, value) in due_items {
                    let item = direction
                        .term
                        .get_mut(resource)
                        .ok_or("contract term missing")?;
                    let paid = if fresh == 0 {
                        0
                    } else {
                        assets.transfer(payer, receiver, resource, fresh)?
                    };
                    if paid > fresh {
                        return Err("contract transfer exceeds due");
                    }
                    direction.given_value = direction
                        .given_value
                        .checked_add(
                            u128::from(paid)
                                .checked_mul(value)
                                .ok_or("contract value overflow")?,
                        )
                        .ok_or("contract value overflow")?;
                    item.arrears = item
                        .arrears
                        .checked_add(fresh - paid)
                        .ok_or("contract arrears overflow")?;
                    short_value = short_value
                        .checked_add(
                            u128::from(item.arrears)
                                .checked_mul(value)
                                .ok_or("contract value overflow")?,
                        )
                        .ok_or("contract value overflow")?;
                }
                if short_value > 0 {
                    book.years.entry(payer).or_default().short = true;
                    book.credit
                        .get_mut(&payer)
                        .ok_or("contract payer credit missing")?
                        .proportional_loss(50, short_value, due_value)
                        .ok_or("contract credit loss invalid")?;
                }
            }
            if last {
                closing.push(*number);
            }
        }
        *self = book;
        *host = assets;
        Ok(closing)
    }

    /// Close records in creation order, booking forced loans without transferring their principal again.
    /// Each payer receives completion credit only for a settled direction with an obligation after creation.
    ///
    /// # Errors
    /// Refuses missing records or credit, invalid terms, failed transfers or arithmetic overflow without committing changes.
    #[expect(
        clippy::too_many_lines,
        reason = "Close-out orders transfers, credit and successor creation atomically."
    )]
    pub fn close_records<H: CloseoutHost>(
        &mut self,
        host: &mut H,
        today: Date,
        closing: &[u64],
        loan_rate_pm: u16,
        loan_duration: u32,
    ) -> Result<(), &'static str> {
        let mut book = self.clone();
        let mut assets = host.clone();
        let mut ordered = closing.to_vec();
        ordered.sort_unstable();
        if ordered.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err("duplicate close-out record");
        }
        for number in ordered {
            let record = book
                .records
                .remove(&number)
                .ok_or("close-out record missing")?;
            let after_creation = GameTime::from_date(today)
                .map_err(|_| "invalid contract close date")?
                .hours()
                / 24
                > record.start / 24;
            for direction in &record.directions {
                let side = usize::from(direction.payer);
                if side > 1 {
                    return Err("invalid contract side");
                }
                let payer = record.parties[side];
                let receiver = record.parties[1 - side];
                let has_obligation = direction.term_due_once
                    || direction.term.values().any(|item| item.arrears > 0)
                    || direction.final_payment.values().any(|&units| units > 0)
                    || direction.principal.values().any(|part| part.millionths > 0);
                if !has_obligation {
                    continue;
                }
                if direction.term.values().any(|item| item.arrears > 0)
                    || direction.final_payment.values().any(|&units| units > 0)
                    || direction.principal.values().any(|part| part.millionths > 0)
                {
                    book.years.entry(payer).or_default().owed = true;
                }
                let closed = close_direction(
                    &mut assets,
                    payer,
                    receiver,
                    direction,
                    record.kind == "loan",
                )?;
                match closed.outcome {
                    DebtResolution::Paid => {
                        let given = direction
                            .given_value
                            .checked_add(if after_creation { closed.paid_value } else { 0 })
                            .ok_or("contract value overflow")?;
                        let reward = assets
                            .completion_context(payer)?
                            .and_then(|(people, reference)| {
                                completion_reward(given, people, reference)
                            })
                            .unwrap_or(0);
                        book.credit
                            .get_mut(&payer)
                            .ok_or("contract payer credit missing")?
                            .award(reward);
                    }
                    DebtResolution::WrittenOff { loss_pm } => {
                        book.years.entry(payer).or_default().short = true;
                        let credit = book
                            .credit
                            .get_mut(&payer)
                            .ok_or("contract payer credit missing")?;
                        credit.0 = credit.0.saturating_sub(loss_pm);
                    }
                    outcome @ (DebtResolution::Successor { .. }
                    | DebtResolution::Renewal { .. }) => {
                        book.years.entry(payer).or_default().short = true;
                        let (principal, loss) = match outcome {
                            DebtResolution::Successor { principal, loss_pm } => {
                                (principal, loss_pm)
                            }
                            DebtResolution::Renewal { principal } => (principal, 50),
                            _ => unreachable!(),
                        };
                        let credit = book
                            .credit
                            .get_mut(&payer)
                            .ok_or("contract payer credit missing")?;
                        credit.0 = credit.0.saturating_sub(loss);
                        let parts = OrderedBundle::new(
                            closed
                                .resources
                                .into_iter()
                                .zip(principal)
                                .map(|(resource, value)| BundleItem { resource, value })
                                .collect(),
                        )
                        .ok_or("duplicate successor resource")?;
                        let rate = if record.kind == "loan" {
                            direction.rate_pm
                        } else {
                            loan_rate_pm
                        };
                        let duration = if record.kind == "loan" {
                            record.schedule.duration.ok_or("loan duration missing")?
                        } else {
                            loan_duration
                        };
                        let loan = successor_loan(receiver, payer, today, parts, rate, duration)
                            .ok_or("invalid successor loan")?;
                        book.insert(loan).ok_or("successor creation failed")?;
                    }
                }
            }
        }
        *self = book;
        *host = assets;
        Ok(())
    }

    /// Apply forced ends in contract creation order on a transactional copy.
    /// Each entry names the record and the side charged by the move or merge.
    ///
    /// # Errors
    /// Rejects duplicates, unknown records or kinds, invalid sides, or a failed close-out without mutation.
    pub fn end_forced<H: CloseoutHost>(
        &mut self,
        host: &mut H,
        today: Date,
        ends: &[(u64, u8)],
        kinds: &[ContractKind],
        loan_rate_pm: u16,
        loan_duration: u32,
    ) -> Result<(), &'static str> {
        let mut book = self.clone();
        let mut assets = host.clone();
        let mut ordered = ends.to_vec();
        ordered.sort_unstable_by_key(|entry| entry.0);
        if ordered.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err("duplicate forced end");
        }
        for (number, side) in ordered {
            let record = book.records.get(&number).ok_or("forced record missing")?;
            let kind = kinds
                .iter()
                .find(|kind| kind.id == record.kind)
                .ok_or("forced kind missing")?;
            let consequence = kind
                .forced_end
                .get(usize::from(side))
                .ok_or("invalid forced side")?;
            match consequence {
                ForcedEnd::Forfeit => {
                    book.records.remove(&number);
                }
                ForcedEnd::CloseOut => {
                    book.close_records(&mut assets, today, &[number], loan_rate_pm, loan_duration)?;
                }
            }
        }
        *self = book;
        *host = assets;
        Ok(())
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

/// Scale each missing named quantity by the exact unpaid-value fraction, flooring once.
/// Returns `None` for an invalid fraction or an unrepresentable result.
#[must_use]
pub fn book_principal(
    missing: &[u128],
    remainder: u128,
    value: u128,
) -> Option<Vec<PrincipalPart>> {
    use num_bigint::BigUint;
    if value == 0 || remainder > value {
        return None;
    }
    let denominator = BigUint::from(value);
    missing
        .iter()
        .map(|&units| {
            let numerator = BigUint::from(units) * BigUint::from(remainder);
            let rounded = &numerator % &denominator != BigUint::from(0_u8);
            Some(PrincipalPart {
                millionths: u128::try_from(numerator / &denominator).ok()?,
                rounded,
            })
        })
        .collect()
}

/// What happens to one direction after its in-kind and substitute passes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DebtResolution {
    /// Everything owed was paid, qualifying for completion credit.
    Paid,
    /// A forced successor and its close-out credit loss.
    Successor {
        /// Principal by named good.
        principal: Vec<PrincipalPart>,
        /// Close-out loss in per-mille.
        loss_pm: u16,
    },
    /// A renewed loan with the fixed 50-per-mille loss.
    Renewal {
        /// Renewed principal by named good.
        principal: Vec<PrincipalPart>,
    },
    /// A remainder too small to book or renew, with its proportional loss.
    WrittenOff {
        /// Write-off loss in per-mille.
        loss_pm: u16,
    },
}

/// Construct a forced successor or renewal without transferring its principal again.
/// The returned record receives a creation number when it is inserted in the book.
#[must_use]
pub fn successor_loan(
    lender: u64,
    borrower: u64,
    today: Date,
    principal: OrderedBundle<PrincipalPart>,
    rate_pm: u16,
    duration: u32,
) -> Option<Contract> {
    if lender == borrower || !principal.values().any(|part| part.millionths > 0) {
        return None;
    }
    let start = GameTime::from_date(Date { hour: 12, ..today })
        .ok()?
        .hours();
    let term = OrderedBundle::new(
        principal
            .iter()
            .map(|item| BundleItem {
                resource: item.resource,
                value: TermItem {
                    base_millionths: item.value.millionths,
                    arrears: 0,
                    carry: TermCarry::default(),
                },
            })
            .collect(),
    )?;
    Some(Contract {
        kind: "loan".to_owned(),
        parties: [lender, borrower],
        start,
        number: 0,
        schedule: Schedule::new(today, Period::Monthly, Some(duration))?,
        directions: vec![Direction {
            given_value: 0,
            payer: 1,
            initial: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            term,
            principal,
            rate_pm,
            term_due_once: false,
        }],
    })
}

/// Resolve a close-out or loan maturity after substitutes have been paid.
/// Missing quantities are millionths, prices are thousandths, and both values are billionths.
/// At maturity `cheapest_named_unit` includes named goods already paid in kind.
#[must_use]
pub fn resolve_debt(
    missing: &[u128],
    prices_milli: &[u64],
    remainder: u128,
    due_value: u128,
    cheapest_named_unit: Option<u128>,
) -> Option<DebtResolution> {
    use num_bigint::BigUint;
    if missing.len() != prices_milli.len() {
        return None;
    }
    if remainder == 0 {
        return Some(DebtResolution::Paid);
    }
    if due_value == 0 || remainder > due_value || prices_milli.contains(&0) {
        return None;
    }
    let missing_value = missing
        .iter()
        .zip(prices_milli)
        .try_fold(0_u128, |total, (quantity, price)| {
            total.checked_add(quantity.checked_mul(u128::from(*price))?)
        })?;
    if missing_value == 0 || remainder > missing_value {
        return None;
    }
    let principal = book_principal(missing, remainder, missing_value)?;
    let nonzero = principal.iter().any(|part| part.millionths > 0);
    let loss = || -> Option<u16> {
        u16::try_from(BigUint::from(100_u8) * BigUint::from(remainder) / BigUint::from(due_value))
            .ok()
    };
    match cheapest_named_unit {
        None if nonzero => Some(DebtResolution::Successor {
            principal,
            loss_pm: loss()?,
        }),
        Some(0) => None,
        Some(cheapest) if remainder >= cheapest && nonzero => {
            Some(DebtResolution::Renewal { principal })
        }
        _ => Some(DebtResolution::WrittenOff { loss_pm: loss()? }),
    }
}

/// Book a term base from value and price, rounding to the nearest millionth, halves up.
#[must_use]
pub fn base_from_value(value: u128, price: u128) -> Option<u128> {
    use num_bigint::BigUint;
    if price == 0 {
        return None;
    }
    let numerator = BigUint::from(value) * BigUint::from(1_000_000_u32);
    let divisor = BigUint::from(price);
    let quotient = &numerator / &divisor;
    let extra = (&numerator % &divisor) * BigUint::from(2_u8) >= divisor;
    u128::try_from(quotient + BigUint::from(u8::from(extra))).ok()
}

/// Read a good's price at the contract stage: the current sparse-market price or base if absent.
#[must_use]
pub fn contract_price_milli(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    good: usize,
) -> Option<u64> {
    let definition = rules.goods.get(good)?;
    let key = u32::try_from(good).ok()?;
    match place.market.price(key) {
        Some(price) if price > 0 => Some(price),
        Some(_) => None,
        None => definition.base_price.checked_mul(1000),
    }
}

/// Value a millionth-unit quantity at a milli-price in billionths of a price unit.
#[must_use]
pub fn quantity_value(quantity_millionths: u128, price_milli: u64) -> Option<u128> {
    quantity_millionths.checked_mul(u128::from(price_milli))
}

/// The maximum substitute overpayment allowed by the rounded-principal flags.
#[must_use]
pub fn rounding_tolerance(principal: &[PrincipalPart], prices_milli: &[u64]) -> Option<u128> {
    if principal.len() != prices_milli.len() || prices_milli.contains(&0) {
        return None;
    }
    principal
        .iter()
        .zip(prices_milli)
        .try_fold(0_u128, |sum, (part, price)| {
            sum.checked_add(if part.rounded { u128::from(*price) } else { 0 })
        })
}

/// Compute a whole-unit share of opening stock, flooring once.
#[must_use]
pub fn whole_share(stock: u64, weight: u64, total_weight: u64) -> Option<u64> {
    if total_weight == 0 || weight > total_weight {
        return None;
    }
    u64::try_from(u128::from(stock) * u128::from(weight) / u128::from(total_weight)).ok()
}

/// One day's remaining allowances keyed by pop, building and resource.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageAllowances(std::collections::BTreeMap<(u64, u32, Resource), u64>);

impl StageAllowances {
    /// Set the allowance from the stage-opening stock and saved ownership weights.
    /// Returns `None` for an invalid share or a repeated key.
    pub fn insert(
        &mut self,
        pop: u64,
        building: u32,
        resource: Resource,
        stock: u64,
        weight: u64,
        total_weight: u64,
    ) -> Option<()> {
        let share = whole_share(stock, weight, total_weight)?;
        if self.0.contains_key(&(pop, building, resource)) {
            return None;
        }
        self.0.insert((pop, building, resource), share);
        Some(())
    }

    /// Draw no more than the allowance and the currently available, unlocked stock.
    pub fn draw(
        &mut self,
        pop: u64,
        building: u32,
        resource: Resource,
        requested: u64,
        unlocked: u64,
    ) -> Option<u64> {
        let remaining = self.0.get_mut(&(pop, building, resource))?;
        let taken = requested.min(unlocked).min(*remaining);
        *remaining -= taken;
        Some(taken)
    }
}

/// The lock for a dying owner, capped by the physical amount not already locked.
#[must_use]
pub fn estate_lock(stock: u64, weight: u64, total_weight: u64, already_locked: u64) -> Option<u64> {
    if already_locked > stock {
        return None;
    }
    Some(whole_share(stock, weight, total_weight)?.min(stock - already_locked))
}

/// A place's ownership shares and per-resource draw limits fixed at the start of a contract stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceAssetStage {
    shares: Vec<Vec<u64>>,
    allowances: StageAllowances,
}

/// Result of receiving a contract payment at a local place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Receipt {
    /// Units stored for the receiving pop or its owned buildings and account.
    pub held: u64,
    /// Units routed to other local recipients by the existing overflow route.
    pub overflowed: u64,
    /// Units without any room, or unplaced units when overflow is not allowed.
    pub unplaced: u64,
}

/// Heads and their fleece travelling together during a live-animal payment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HerdTransfer {
    /// Whole animals.
    pub heads: u64,
    /// Their allocated saved fleece in the herd model's unit.
    pub fleece: u64,
}

/// Where a live-animal payment ended up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HerdReceipt {
    /// Animals and fleece placed in owned herds.
    pub held: HerdTransfer,
    /// Animals and fleece still requiring the accepted herd overflow route.
    pub unplaced: HerdTransfer,
}

impl PlaceAssetStage {
    /// Snapshot the accepted ownership vector and each owned building's opening goods and herds.
    /// Returns `None` for malformed ownership, stock or an overflowing index.
    #[must_use]
    pub fn snapshot(place: &crate::PlaceState) -> Option<Self> {
        Self::snapshot_with_estates(place, &std::collections::BTreeMap::new())
    }

    fn snapshot_with_estates(
        place: &crate::PlaceState,
        estates: &std::collections::BTreeMap<u64, EstateHold>,
    ) -> Option<Self> {
        let mut resolved = place.clone();
        let mut shares = Vec::with_capacity(place.buildings.len());
        let mut allowances = StageAllowances::default();
        for building_index in 0..place.buildings.len() {
            let mut weights = crate::resolve_owner_shares(&mut resolved, building_index).ok()?;
            if weights.len() != place.pops.len() {
                return None;
            }
            let building_slot = u32::try_from(building_index).ok()?;
            let held: Vec<_> = estates
                .values()
                .filter(|estate| estate.place == place.id)
                .filter_map(|estate| estate.owner_shares.get(&building_slot).copied())
                .collect();
            if !held.is_empty() {
                for (pop, weight) in place.pops.iter().zip(&mut weights) {
                    if estates.contains_key(&pop.id) {
                        *weight = 0;
                    }
                }
                weights = EstateHold::living_shares(&weights, &held)?;
            }
            let living_total = weights
                .iter()
                .try_fold(0_u64, |sum, weight| sum.checked_add(*weight))?;
            let total = held.iter().try_fold(living_total, |sum, &share| {
                sum.checked_add(u64::from(share))
            })?;
            let building = &place.buildings[building_index];
            if building.storehouse_accounts.is_none() && total > 0 {
                for (pop_index, weight) in weights
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(_, weight)| *weight > 0)
                {
                    let pop_slot = u64::try_from(pop_index).ok()?;
                    for (good, stock) in building.stock.iter().copied().enumerate() {
                        allowances.insert(
                            pop_slot,
                            building_slot,
                            Resource::Good(u32::try_from(good).ok()?),
                            stock,
                            weight,
                            total,
                        )?;
                    }
                    for (species, heads) in building.herds.iter().copied().enumerate() {
                        allowances.insert(
                            pop_slot,
                            building_slot,
                            Resource::Herd(u32::try_from(species).ok()?),
                            heads,
                            weight,
                            total,
                        )?;
                    }
                }
            }
            shares.push(weights);
        }
        Some(Self { shares, allowances })
    }

    /// Draw a good from personal stock, owned buildings by share, then the pop's storehouse accounts.
    /// Building locks are unavailable but continue occupying their physical stock. The place and
    /// stage are unchanged if any index, account or arithmetic is invalid.
    pub fn draw_good(
        &mut self,
        place: &mut crate::PlaceState,
        pop: usize,
        good: usize,
        requested: u64,
        locks: &std::collections::BTreeMap<(u32, Resource), u64>,
    ) -> Option<u64> {
        let mut next = place.clone();
        let mut stage = self.clone();
        if stage.shares.len() != next.buildings.len()
            || stage
                .shares
                .iter()
                .any(|shares| shares.len() != next.pops.len())
        {
            return None;
        }
        let resource = Resource::Good(u32::try_from(good).ok()?);
        let pop_slot = u64::try_from(pop).ok()?;
        let personal = next.pops.get_mut(pop)?.stock.get_mut(good)?;
        let from_personal = requested.min(*personal);
        *personal -= from_personal;
        let mut remaining = requested - from_personal;
        let mut ordered: Vec<_> = next
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(index, building)| {
                let share = stage.shares.get(index)?.get(pop).copied()?;
                (share > 0 && building.storehouse_accounts.is_none()).then_some((index, share))
            })
            .collect();
        ordered.sort_by_key(|&(index, share)| {
            let building = &next.buildings[index];
            let tier = match building.kind.as_str() {
                "barn" if building.storage.is_some() => 1,
                "granary" if building.storage.is_some() => 2,
                _ => 0,
            };
            (tier, std::cmp::Reverse(share), index)
        });
        for (index, _) in ordered {
            if remaining == 0 {
                break;
            }
            let slot = u32::try_from(index).ok()?;
            let stock = next.buildings[index].stock.get_mut(good)?;
            let unlocked = stock.checked_sub(*locks.get(&(slot, resource)).unwrap_or(&0))?;
            let amount = stage
                .allowances
                .draw(pop_slot, slot, resource, remaining, unlocked)?;
            *stock -= amount;
            remaining -= amount;
        }
        for building in &mut next.buildings {
            if remaining == 0 {
                break;
            }
            let Some(accounts) = &building.storehouse_accounts else {
                continue;
            };
            let available = *accounts.pops.get(pop)?.get(good)?;
            let amount = remaining.min(available);
            crate::debit_storehouse(building, Some(pop), good, amount).ok()?;
            remaining -= amount;
        }
        *place = next;
        *self = stage;
        Some(requested - remaining)
    }

    /// Draw live animals from owned buildings in descending share order, respecting locks and daily allowances.
    /// The place and stage are unchanged if any index or lock is invalid.
    pub fn draw_herd(
        &mut self,
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        pop: usize,
        species: usize,
        requested: u64,
        locks: &std::collections::BTreeMap<(u32, Resource), u64>,
    ) -> Option<HerdTransfer> {
        let mut next = place.clone();
        let mut stage = self.clone();
        if pop >= next.pops.len()
            || stage.shares.len() != next.buildings.len()
            || stage
                .shares
                .iter()
                .any(|shares| shares.len() != next.pops.len())
        {
            return None;
        }
        let resource = Resource::Herd(u32::try_from(species).ok()?);
        let name = &rules.herd_species.get(species)?.animal;
        let pop_slot = u64::try_from(pop).ok()?;
        let mut remaining = requested;
        let mut fleece = 0_u64;
        let mut ordered: Vec<_> = next
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(index, building)| {
                let share = stage.shares[index][pop];
                (share > 0
                    && building.storehouse_accounts.is_none()
                    && species < building.herds.len())
                .then_some((index, share))
            })
            .collect();
        ordered.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (index, _) in ordered {
            if remaining == 0 {
                break;
            }
            let slot = u32::try_from(index).ok()?;
            let building = &mut next.buildings[index];
            let heads = building.herds.get_mut(species)?;
            let unlocked = heads.checked_sub(*locks.get(&(slot, resource)).unwrap_or(&0))?;
            let amount = stage
                .allowances
                .draw(pop_slot, slot, resource, remaining, unlocked)?;
            if let Some(total) = building.recipe_state.fleece.get_mut(name) {
                let carried = crate::herd::fleece_share(*total, *heads, amount).ok()?;
                *total -= carried;
                fleece = fleece.checked_add(carried)?;
            }
            *heads -= amount;
            remaining -= amount;
        }
        *place = next;
        *self = stage;
        Some(HerdTransfer {
            heads: requested - remaining,
            fleece,
        })
    }

    /// Receive into personal stock, eligible owned buildings and owned storehouse accounts, then optionally overflow.
    /// Call on a cloned place with `overflow` false to check a potential initial payment can fit in full.
    #[expect(
        clippy::too_many_lines,
        reason = "The atomic receipt and its final landing attribution share one transaction."
    )]
    pub fn receive_good(
        &self,
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        pop: usize,
        good: usize,
        offered: u64,
        overflow: bool,
    ) -> Option<Receipt> {
        let mut next = place.clone();
        if self.shares.len() != next.buildings.len()
            || self
                .shares
                .iter()
                .any(|shares| shares.len() != next.pops.len())
        {
            return None;
        }
        let held_for_pop = |place: &crate::PlaceState, slot: usize| -> Option<u64> {
            let mut held = *place.pops.get(slot)?.stock.get(good)?;
            for building in &place.buildings {
                if let Some(accounts) = &building.storehouse_accounts {
                    held = held.checked_add(*accounts.pops.get(slot)?.get(good)?)?;
                }
            }
            Some(held)
        };
        let record_food = rules.goods.get(good)?.kcal > 0;
        let before = if record_food {
            (0..next.pops.len())
                .map(|slot| held_for_pop(&next, slot))
                .collect::<Option<Vec<_>>>()?
        } else {
            Vec::new()
        };
        let shared_before = if record_food {
            next.buildings
                .iter()
                .map(|building| {
                    building
                        .storehouse_accounts
                        .as_ref()
                        .map_or(building.stock[good], |accounts| accounts.communal[good])
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let mut remaining =
            crate::receive_pop(rules, next.pops.get_mut(pop)?, good, offered).ok()?;
        let mut owned = next
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(index, building)| {
                (self.shares[index][pop] > 0 && building.storehouse_accounts.is_none())
                    .then_some(index)
            })
            .collect::<Vec<_>>();
        owned.sort_by_key(|&index| {
            let building = &next.buildings[index];
            let tier = match building.kind.as_str() {
                "granary" if building.storage.is_some() => 1,
                "barn" if building.storage.is_some() => 2,
                _ => 0,
            };
            (
                tier,
                std::cmp::Reverse(if tier == 0 {
                    0
                } else {
                    self.shares[index][pop]
                }),
                index,
            )
        });
        for index in owned {
            if remaining == 0 {
                break;
            }
            remaining =
                crate::receive_building(rules, &mut next.buildings[index], good, remaining).ok()?;
        }
        for (index, building) in next.buildings.iter_mut().enumerate() {
            if remaining == 0 {
                break;
            }
            if self.shares[index][pop] > 0 && building.storehouse_accounts.is_some() {
                remaining =
                    crate::receive_storehouse(rules, building, Some(pop), good, remaining).ok()?;
            }
        }
        let held = offered - remaining;
        let before_overflow = remaining;
        if overflow && remaining > 0 {
            remaining = crate::route_pop_surplus(
                rules,
                &mut next.pops,
                &mut next.buildings,
                pop,
                good,
                remaining,
            )
            .ok()?;
        }
        if record_food {
            for (index, previous) in shared_before.into_iter().enumerate() {
                let building = &next.buildings[index];
                let now = building
                    .storehouse_accounts
                    .as_ref()
                    .map_or(building.stock[good], |accounts| accounts.communal[good]);
                let received = now.checked_sub(previous)?;
                crate::record_shared_food_receipt(
                    rules,
                    &mut next.pops,
                    &mut next.buildings,
                    index,
                    good,
                    received,
                )
                .ok()?;
            }
            for (slot, previous) in before.into_iter().enumerate() {
                let received = held_for_pop(&next, slot)?.checked_sub(previous)?;
                crate::record_food_receipt(rules, &mut next.pops[slot], good, received).ok()?;
            }
        }
        let receipt = Receipt {
            held,
            overflowed: before_overflow - remaining,
            unplaced: remaining,
        };
        *place = next;
        Some(receipt)
    }

    /// Receive live animals into owned buildings with herd room, returning any unplaced heads.
    /// Herd overflow is left to the caller's existing herd route.
    pub fn receive_herd(
        &self,
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        pop: usize,
        species: usize,
        offered: HerdTransfer,
    ) -> Option<HerdReceipt> {
        let mut next = place.clone();
        if pop >= next.pops.len()
            || self.shares.len() != next.buildings.len()
            || self
                .shares
                .iter()
                .any(|shares| shares.len() != next.pops.len())
        {
            return None;
        }
        let mut remaining = offered.heads;
        let mut fleece_left = offered.fleece;
        let name = &rules.herd_species.get(species)?.animal;
        for to_standard in [true, false] {
            for (index, building) in next.buildings.iter_mut().enumerate() {
                if remaining == 0 {
                    break;
                }
                if self.shares[index][pop] == 0 {
                    continue;
                }
                let maximum = crate::herd_maximums(rules, building)
                    .ok()?
                    .get(species)
                    .copied()
                    .flatten()
                    .unwrap_or(0);
                let limit = if to_standard {
                    crate::herd_standard_level(rules, maximum)
                } else {
                    maximum
                };
                if limit == 0 {
                    continue;
                }
                let heads = building.herds.get_mut(species)?;
                let amount = remaining.min(limit.saturating_sub(*heads));
                let fleece = crate::herd::fleece_share(fleece_left, remaining, amount).ok()?;
                if fleece > 0 {
                    let stored = building
                        .recipe_state
                        .fleece
                        .entry(name.clone())
                        .or_default();
                    *stored = stored.checked_add(fleece)?;
                    fleece_left -= fleece;
                }
                *heads = heads.checked_add(amount)?;
                remaining -= amount;
            }
        }
        *place = next;
        Some(HerdReceipt {
            held: HerdTransfer {
                heads: offered.heads - remaining,
                fleece: offered.fleece - fleece_left,
            },
            unplaced: HerdTransfer {
                heads: remaining,
                fleece: fleece_left,
            },
        })
    }
}

/// A contract-stage view of live economy assets, with the opening ownership snapshot.
#[derive(Clone)]
pub struct WorldAssets<'a> {
    rules: &'a crate::Rules,
    /// The economy copy on which stage transfers are applied.
    pub state: crate::EconomyState,
    stages: Vec<PlaceAssetStage>,
    locks: Vec<std::collections::BTreeMap<(u32, Resource), u64>>,
    estates: std::collections::BTreeSet<u64>,
    now: u64,
}

impl<'a> WorldAssets<'a> {
    /// Capture ownership and existing estate locks after the noon exchange.
    /// Returns `None` for inconsistent locks, duplicate pop identities or invalid ownership.
    #[must_use]
    pub fn new(
        rules: &'a crate::Rules,
        state: &crate::EconomyState,
        book: &ContractBook,
        now: u64,
    ) -> Option<Self> {
        let mut identities = std::collections::BTreeSet::new();
        if state
            .places
            .iter()
            .flat_map(|place| &place.pops)
            .any(|pop| !identities.insert(pop.id))
        {
            return None;
        }
        let stages = state
            .places
            .iter()
            .map(|place| PlaceAssetStage::snapshot_with_estates(place, &book.estates))
            .collect::<Option<Vec<_>>>()?;
        let mut locks = vec![std::collections::BTreeMap::new(); state.places.len()];
        for estate in book.estates.values() {
            let place = state
                .places
                .iter()
                .position(|place| place.id == estate.place)?;
            for (&building, resources) in &estate.buildings {
                for (&resource, &quantity) in resources {
                    let locked = locks[place].entry((building, resource)).or_insert(0_u64);
                    *locked = locked.checked_add(quantity)?;
                }
            }
        }
        Some(Self {
            rules,
            state: state.clone(),
            stages,
            locks,
            estates: book.estates.keys().copied().collect(),
            now,
        })
    }

    fn location(&self, id: u64) -> Option<(usize, usize)> {
        self.state
            .places
            .iter()
            .enumerate()
            .find_map(|(place, value)| {
                value
                    .pops
                    .iter()
                    .position(|pop| pop.id == id)
                    .map(|pop| (place, pop))
            })
    }

    /// Check the receiving side's own storage without mutating the world or using overflow.
    #[must_use]
    pub fn can_receive_good(&self, pop: u64, good: usize, units: u64) -> Option<bool> {
        let (place, slot) = self.location(pop)?;
        let mut copy = self.state.places[place].clone();
        let receipt =
            self.stages[place].receive_good(self.rules, &mut copy, slot, good, units, false)?;
        Some(receipt.unplaced == 0)
    }

    /// Check whether owned herds can receive the entire initial animal payment.
    #[must_use]
    pub fn can_receive_herd(&self, pop: u64, species: usize, heads: u64) -> Option<bool> {
        let (place, slot) = self.location(pop)?;
        let mut copy = self.state.places[place].clone();
        let receipt = self.stages[place].receive_herd(
            self.rules,
            &mut copy,
            slot,
            species,
            HerdTransfer { heads, fleece: 0 },
        )?;
        Some(receipt.unplaced.heads == 0)
    }

    fn record_loss(&mut self, place: usize, pop: usize, good: usize, units: u64) -> Option<()> {
        if units == 0 {
            return Some(());
        }
        let place = self.state.places.get_mut(place)?;
        place.counters.current.losses = place.counters.current.losses.checked_add(units)?;
        crate::add_counter_units(
            &mut place.counters.current.lost,
            self.rules.goods.len(),
            good,
            units,
            "contracts.lost",
        )
        .ok()?;
        let pop = place.pops.get_mut(pop)?;
        pop.counters.current.losses = pop.counters.current.losses.checked_add(units)?;
        Some(())
    }

    fn admit_good(&mut self, place: usize, good: usize) -> Result<(), &'static str> {
        let place = &mut self.state.places[place];
        let key = u32::try_from(good).map_err(|_| "invalid contract good")?;
        let base = self
            .rules
            .goods
            .get(good)
            .ok_or("invalid contract good")?
            .base_price
            .checked_mul(1000)
            .ok_or("contract base price overflow")?;
        let was_present = place.market.0.contains_key(&key);
        place.market.enter(key, base);
        place
            .market
            .0
            .get_mut(&key)
            .ok_or("contract market entry missing")?
            .absent_days = 0;
        if !was_present {
            *place
                .prices_milli
                .get_mut(good)
                .ok_or("contract price cache missing")? = base;
            *place
                .price_drift_carries
                .get_mut(good)
                .ok_or("contract carry cache missing")? = 0;
            if let Some(opening) = place.month_opening_prices_milli.get_mut(good) {
                *opening = base;
            }
        }
        Ok(())
    }

    fn receive_good_payment(
        &mut self,
        receiver: u64,
        good: usize,
        units: u64,
    ) -> Result<(), &'static str> {
        if self.estates.contains(&receiver) {
            return Err("estate requires estate settlement");
        }
        let (place, pop) = self.location(receiver).ok_or("contract receiver missing")?;
        let receipt = self.stages[place]
            .receive_good(
                self.rules,
                &mut self.state.places[place],
                pop,
                good,
                units,
                true,
            )
            .ok_or("contract good receipt failed")?;
        self.record_loss(place, pop, good, receipt.unplaced)
            .ok_or("contract loss overflow")?;
        if receipt.held > 0 || receipt.overflowed > 0 {
            self.admit_good(place, good)?;
        }
        Ok(())
    }

    fn receive_herd_payment(
        &mut self,
        receiver: u64,
        species: usize,
        taken: HerdTransfer,
    ) -> Result<(), &'static str> {
        if self.estates.contains(&receiver) {
            return Err("estate requires estate settlement");
        }
        let (place, pop) = self.location(receiver).ok_or("contract receiver missing")?;
        let animal = self
            .rules
            .herd_species
            .get(species)
            .ok_or("invalid contract herd")?;
        let good = self
            .rules
            .goods
            .iter()
            .position(|good| good.id == animal.animal)
            .ok_or("herd good missing")?;
        let receipt = self.stages[place]
            .receive_herd(
                self.rules,
                &mut self.state.places[place],
                pop,
                species,
                taken,
            )
            .ok_or("contract herd receipt failed")?;
        self.hold_unplaced_herd(place, pop, species, receipt.unplaced)
            .ok_or("contract held-herd overflow")?;
        if taken.heads > 0 {
            self.admit_good(place, good)?;
        }
        Ok(())
    }

    fn hold_unplaced_herd(
        &mut self,
        place: usize,
        pop: usize,
        species: usize,
        held: HerdTransfer,
    ) -> Option<()> {
        if held.heads == 0 {
            return (held.fleece == 0).then_some(());
        }
        let number = self.state.trade.jobs.checked_add(1)?;
        let mut animals = vec![0; self.rules.herd_species.len()];
        *animals.get_mut(species)? = held.heads;
        let mut fleece = std::collections::BTreeMap::new();
        if held.fleece > 0 {
            fleece.insert(
                self.rules.herd_species.get(species)?.animal.clone(),
                held.fleece,
            );
        }
        self.state
            .places
            .get_mut(place)?
            .trade
            .jobs
            .push(crate::Job {
                number,
                pop: u32::try_from(pop).ok()?,
                kind: crate::JobKind::Held {
                    origin: animals.clone(),
                },
                made: self.now,
                need_goods: vec![0; self.rules.goods.len()],
                need_animals: vec![0; self.rules.herd_species.len()],
                stock: vec![0; self.rules.goods.len()],
                animals,
                fleece,
                hands: None,
                given_up: Some(self.now),
            });
        self.state.trade.jobs = number;
        Some(())
    }
}

/// Pay the current month's keeper claims after the debt pass. Claims are in
/// building, owner, then keeper order and are valued in milli-price units.
/// The caller derives them from the committed offer and staffed days.
///
/// # Errors
/// Rejects invalid parties, stocks, prices, credits or arithmetic atomically.
pub fn pay_keeper_wages(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
    claims: &[(u64, u64, u64)],
    opening_prices: &[Vec<u64>],
) -> Result<(), &'static str> {
    let mut book = state.contracts.clone();
    let now = GameTime::from_date(today)
        .map_err(|_| "invalid keeper payday")?
        .hours();
    let mut world =
        WorldAssets::new(rules, state, &book, now).ok_or("invalid keeper wage world")?;
    if opening_prices.len() != world.state.places.len() {
        return Err("keeper wage prices missing");
    }
    let mut totals = std::collections::BTreeMap::<(u64, u64), (u128, u128)>::new();
    for &(debtor, creditor, due) in claims {
        if debtor == creditor {
            return Err("keeper cannot pay its own pop");
        }
        if due == 0 {
            continue;
        }
        let (place_index, pop_index) =
            world.location(debtor).ok_or("keeper wage debtor missing")?;
        if world.estates.contains(&debtor) || world.estates.contains(&creditor) {
            return Err("keeper wage party has an unsettled estate");
        }
        let place = &world.state.places[place_index];
        let locks = PlaceEstateLocks::snapshot(place, &book).ok_or("invalid keeper wage locks")?;
        let mut available = Vec::with_capacity(rules.goods.len());
        for (good, definition) in rules.goods.iter().enumerate() {
            let physical = *place.pops[pop_index]
                .stock
                .get(good)
                .ok_or("keeper wage stock missing")?;
            available.push(
                if rules
                    .herd_species
                    .iter()
                    .any(|species| species.animal == definition.id)
                {
                    0
                } else {
                    locks
                        .personal_available(pop_index, good, physical)
                        .ok_or("invalid keeper wage lock")?
                },
            );
        }
        let (units, unpaid) = crate::wages::personal_payment(
            opening_prices
                .get(place_index)
                .ok_or("keeper wage prices missing")?,
            &available,
            due,
        )
        .ok_or("invalid keeper wage prices")?;
        for (good, amount) in units.into_iter().enumerate() {
            if amount == 0 {
                continue;
            }
            let stock = &mut world.state.places[place_index].pops[pop_index].stock[good];
            *stock = stock
                .checked_sub(amount)
                .ok_or("keeper wage stock underflow")?;
            crate::record_food_payment(
                rules,
                &mut world.state.places[place_index].pops[pop_index],
                good,
                amount,
            )
            .map_err(|_| "keeper wage food history overflow")?;
            world.receive_good_payment(creditor, good, amount)?;
        }
        let pair = totals.entry((debtor, creditor)).or_default();
        pair.0 = pair
            .0
            .checked_add(u128::from(due))
            .ok_or("keeper wage total overflow")?;
        pair.1 = pair
            .1
            .checked_add(u128::from(unpaid))
            .ok_or("keeper wage total overflow")?;
        if unpaid > 0 {
            book.add_keeper_debt(creditor, debtor, today, u128::from(unpaid))
                .ok_or("keeper wage debt failed")?;
        }
    }
    for ((debtor, _), (due, unpaid)) in totals {
        if unpaid > 0 {
            book.credit
                .get_mut(&debtor)
                .ok_or("keeper wage debtor credit missing")?
                .proportional_loss(50, unpaid, due)
                .ok_or("keeper wage credit loss invalid")?;
        }
    }
    world.state.contracts = book;
    *state = world.state;
    Ok(())
}

/// Repay all live keeper debts in creation order, holding receipts until every
/// debtor has paid. Completion uses CK-520's saved food reference and the
/// debtor's current household size.
///
/// # Errors
/// Refuses invalid assets, credits, value arithmetic or completion context atomically.
#[expect(
    clippy::too_many_lines,
    reason = "The debt pass keeps its ordered debits, completion rewards and held deliveries together."
)]
pub fn pay_keeper_debts(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
    opening_prices: &[Vec<u64>],
) -> Result<(), &'static str> {
    let mut book = state.contracts.clone();
    let now = GameTime::from_date(today)
        .map_err(|_| "invalid keeper payday")?
        .hours();
    let mut world =
        WorldAssets::new(rules, state, &book, now).ok_or("invalid keeper debt world")?;
    if opening_prices.len() != world.state.places.len() {
        return Err("keeper debt prices missing");
    }
    let mut held = Vec::<(u64, usize, u64)>::new();
    let mut completed = Vec::<(u64, u64, u128)>::new();
    let debts = book.keeper_debts.keys().copied().collect::<Vec<_>>();
    for number in debts {
        let [creditor, debtor] = book
            .records
            .get(&number)
            .ok_or("keeper debt record missing")?
            .parties;
        if world.estates.contains(&creditor) || world.estates.contains(&debtor) {
            continue;
        }
        let (place_index, pop_index) =
            world.location(debtor).ok_or("keeper debt debtor missing")?;
        let locks = PlaceEstateLocks::snapshot(&world.state.places[place_index], &book)
            .ok_or("invalid keeper debt locks")?;
        book.years.entry(debtor).or_default().owed = true;
        for (good, definition) in rules.goods.iter().enumerate() {
            if rules
                .herd_species
                .iter()
                .any(|species| species.animal == definition.id)
            {
                continue;
            }
            let place = &mut world.state.places[place_index];
            let price = *opening_prices
                .get(place_index)
                .and_then(|prices| prices.get(good))
                .ok_or("keeper debt price missing")?;
            if price == 0 {
                continue;
            }
            let stock = place.pops[pop_index]
                .stock
                .get_mut(good)
                .ok_or("keeper debt stock missing")?;
            let available = locks
                .personal_available(pop_index, good, *stock)
                .ok_or("invalid keeper debt lock")?;
            let debt = book
                .keeper_debts
                .get_mut(&number)
                .ok_or("keeper debt principal missing")?;
            let amount = u64::try_from(
                (debt.principal_milli / u128::from(price)).min(u128::from(available)),
            )
            .map_err(|_| "keeper debt units overflow")?;
            if amount == 0 {
                continue;
            }
            let paid = u128::from(amount)
                .checked_mul(u128::from(price))
                .ok_or("keeper debt payment overflow")?;
            debt.repay(paid).ok_or("keeper debt repayment invalid")?;
            *stock = stock
                .checked_sub(amount)
                .ok_or("keeper debt stock underflow")?;
            crate::record_food_payment(rules, &mut place.pops[pop_index], good, amount)
                .map_err(|_| "keeper debt food history overflow")?;
            held.push((creditor, good, amount));
        }
        let debt = book
            .keeper_debts
            .get(&number)
            .ok_or("keeper debt principal missing")?;
        if debt.principal_milli == 0 {
            completed.push((number, debtor, debt.given_value));
        } else {
            book.years.entry(debtor).or_default().short = true;
        }
    }
    for (number, debtor, given) in completed {
        let (people, reference) = world
            .completion_context(debtor)?
            .ok_or("keeper debt completion context missing")?;
        let amount =
            completion_reward(given, people, reference).ok_or("keeper debt reward invalid")?;
        book.credit
            .get_mut(&debtor)
            .ok_or("keeper debt credit missing")?
            .award(amount);
        book.records
            .remove(&number)
            .ok_or("keeper debt record missing")?;
        book.keeper_debts
            .remove(&number)
            .ok_or("keeper debt principal missing")?;
    }
    for (creditor, good, amount) in held {
        world.receive_good_payment(creditor, good, amount)?;
    }
    world.state.contracts = book;
    *state = world.state;
    Ok(())
}

impl SettlementHost for WorldAssets<'_> {
    fn transfer(
        &mut self,
        payer: u64,
        receiver: u64,
        resource: Resource,
        requested: u64,
    ) -> Result<u64, &'static str> {
        if self.estates.contains(&payer) || self.estates.contains(&receiver) {
            return Err("estate requires estate settlement");
        }
        let (source, pop) = self.location(payer).ok_or("contract payer missing")?;
        match resource {
            Resource::Good(index) => {
                let good = usize::try_from(index).map_err(|_| "invalid contract good")?;
                let paid = self.stages[source]
                    .draw_good(
                        &mut self.state.places[source],
                        pop,
                        good,
                        requested,
                        &self.locks[source],
                    )
                    .ok_or("contract good draw failed")?;
                crate::record_food_payment(
                    self.rules,
                    &mut self.state.places[source].pops[pop],
                    good,
                    paid,
                )
                .map_err(|_| "contract food payment history overflow")?;
                self.receive_good_payment(receiver, good, paid)?;
                Ok(paid)
            }
            Resource::Herd(index) => {
                let species = usize::try_from(index).map_err(|_| "invalid contract herd")?;
                let taken = self.stages[source]
                    .draw_herd(
                        self.rules,
                        &mut self.state.places[source],
                        pop,
                        species,
                        requested,
                        &self.locks[source],
                    )
                    .ok_or("contract herd draw failed")?;
                self.receive_herd_payment(receiver, species, taken)?;
                Ok(taken.heads)
            }
        }
    }

    fn unit_value(&self, payer: u64, resource: Resource) -> Result<u128, &'static str> {
        let (place, _) = self.location(payer).ok_or("contract payer missing")?;
        let good = match resource {
            Resource::Good(index) => usize::try_from(index).map_err(|_| "invalid contract good")?,
            Resource::Herd(index) => {
                let species = self
                    .rules
                    .herd_species
                    .get(usize::try_from(index).map_err(|_| "invalid contract herd")?)
                    .ok_or("invalid contract herd")?;
                self.rules
                    .goods
                    .iter()
                    .position(|good| good.id == species.animal)
                    .ok_or("herd good missing")?
            }
        };
        u128::from(
            contract_price_milli(self.rules, &self.state.places[place], good)
                .ok_or("contract price missing")?,
        )
        .checked_mul(1_000_000)
        .ok_or("contract price overflow")
    }
}

impl InitialPaymentHost for WorldAssets<'_> {
    fn can_receive(
        &self,
        receiver: u64,
        resource: Resource,
        requested: u64,
    ) -> Result<bool, &'static str> {
        match resource {
            Resource::Good(index) => self.can_receive_good(
                receiver,
                usize::try_from(index).map_err(|_| "invalid contract good")?,
                requested,
            ),
            Resource::Herd(index) => self.can_receive_herd(
                receiver,
                usize::try_from(index).map_err(|_| "invalid contract herd")?,
                requested,
            ),
        }
        .ok_or("contract receipt check failed")
    }
}

impl CloseoutHost for WorldAssets<'_> {
    fn completion_context(&self, payer: u64) -> Result<Option<(u64, FoodReference)>, &'static str> {
        let (place, pop) = self.location(payer).ok_or("contract payer missing")?;
        let place = self
            .state
            .places
            .get(place)
            .ok_or("contract place missing")?;
        let pop = place.pops.get(pop).ok_or("contract payer missing")?;
        let people = pop
            .workers
            .checked_add(pop.dependents)
            .ok_or("contract population overflow")?;
        let reference = place
            .month_food_reference
            .ok_or("month food reference missing")?;
        Ok(Some((people, reference)))
    }

    fn substitutable(&self) -> Vec<Resource> {
        let mut resources = Vec::new();
        for (index, good) in self.rules.goods.iter().enumerate() {
            let Ok(index) = u32::try_from(index) else {
                break;
            };
            resources.push(Resource::Good(index));
            if let Some(species) = self
                .rules
                .herd_species
                .iter()
                .position(|species| species.animal == good.id)
                && let Ok(species) = u32::try_from(species)
            {
                resources.push(Resource::Herd(species));
            }
        }
        resources
    }

    fn available(&self, payer: u64, resource: Resource) -> Result<u64, &'static str> {
        if self.estates.contains(&payer) {
            return Err("estate requires estate settlement");
        }
        let (place, pop) = self.location(payer).ok_or("contract payer missing")?;
        let mut assets = self.state.places[place].clone();
        let mut stage = self.stages[place].clone();
        match resource {
            Resource::Good(index) => stage.draw_good(
                &mut assets,
                pop,
                usize::try_from(index).map_err(|_| "invalid contract good")?,
                u64::MAX,
                &self.locks[place],
            ),
            Resource::Herd(index) => stage
                .draw_herd(
                    self.rules,
                    &mut assets,
                    pop,
                    usize::try_from(index).map_err(|_| "invalid contract herd")?,
                    u64::MAX,
                    &self.locks[place],
                )
                .map(|taken| taken.heads),
        }
        .ok_or("contract availability check failed")
    }
}

/// A settlement view which draws one deceased payer's saved locks without reapplying an ownership share.
#[derive(Clone)]
pub struct EstateAssets<'a> {
    /// The mutable contract-stage world.
    pub world: WorldAssets<'a>,
    /// The estate whose locked assets are collected.
    pub hold: EstateHold,
}

impl EstateAssets<'_> {
    fn reconcile_spent_locks(&mut self, before: &EstateHold, place: usize) -> Option<()> {
        for (&building, resources) in &before.buildings {
            for (&resource, &old) in resources {
                let left = self
                    .hold
                    .buildings
                    .get(&building)
                    .and_then(|items| items.get(&resource))
                    .copied()
                    .unwrap_or(0);
                let spent = old.checked_sub(left)?;
                if spent == 0 {
                    continue;
                }
                let total = self
                    .world
                    .locks
                    .get_mut(place)?
                    .get_mut(&(building, resource))?;
                *total = total.checked_sub(spent)?;
            }
        }
        Some(())
    }
}

impl SettlementHost for EstateAssets<'_> {
    fn transfer(
        &mut self,
        payer: u64,
        receiver: u64,
        resource: Resource,
        requested: u64,
    ) -> Result<u64, &'static str> {
        if payer != self.hold.pop || self.world.estates.contains(&receiver) {
            return Err("invalid estate settlement parties");
        }
        let mut next = self.clone();
        let (place, _) = next.world.location(payer).ok_or("estate payer missing")?;
        let before = next.hold.clone();
        let paid = match resource {
            Resource::Good(index) => {
                let units = next
                    .hold
                    .draw_good(&mut next.world.state.places[place], index, requested)
                    .ok_or("estate good draw failed")?;
                next.reconcile_spent_locks(&before, place)
                    .ok_or("estate locks inconsistent")?;
                next.world.receive_good_payment(
                    receiver,
                    usize::try_from(index).map_err(|_| "invalid contract good")?,
                    units,
                )?;
                units
            }
            Resource::Herd(index) => {
                let taken = next
                    .hold
                    .draw_herd(
                        next.world.rules,
                        &mut next.world.state.places[place],
                        index,
                        requested,
                    )
                    .ok_or("estate herd draw failed")?;
                next.reconcile_spent_locks(&before, place)
                    .ok_or("estate locks inconsistent")?;
                next.world.receive_herd_payment(
                    receiver,
                    usize::try_from(index).map_err(|_| "invalid contract herd")?,
                    taken,
                )?;
                taken.heads
            }
        };
        *self = next;
        Ok(paid)
    }
    fn unit_value(&self, payer: u64, resource: Resource) -> Result<u128, &'static str> {
        if payer != self.hold.pop {
            return Err("invalid estate payer");
        }
        self.world.unit_value(payer, resource)
    }
}

impl CloseoutHost for EstateAssets<'_> {
    fn substitutable(&self) -> Vec<Resource> {
        self.world.substitutable()
    }
    fn available(&self, payer: u64, resource: Resource) -> Result<u64, &'static str> {
        if payer != self.hold.pop {
            return Err("invalid estate payer");
        }
        let (place, _) = self.world.location(payer).ok_or("estate payer missing")?;
        let mut next = self.world.state.places[place].clone();
        let mut hold = self.hold.clone();
        match resource {
            Resource::Good(good) => hold.draw_good(&mut next, good, u64::MAX),
            Resource::Herd(species) => hold
                .draw_herd(self.world.rules, &mut next, species, u64::MAX)
                .map(|taken| taken.heads),
        }
        .ok_or("estate availability check failed")
    }
}

// Keeper debts are valued claims, so exhaust each estate source before trying
// the next, ranking the goods in that source by unit value.
fn settle_keeper_debt_estate(
    assets: &mut EstateAssets<'_>,
    debtor: u64,
    creditor: u64,
    principal_milli: u128,
) -> Result<(), &'static str> {
    let mut left = principal_milli
        .checked_mul(1_000_000)
        .ok_or("debt value overflow")?;
    for source in 0..3 {
        let full = assets.hold.clone();
        if source != 0 {
            assets.hold.personal.clear();
        }
        if source != 1 {
            assets.hold.buildings.clear();
        }
        if source != 2 {
            assets.hold.accounts.clear();
        }
        let mut goods = assets
            .substitutable()
            .into_iter()
            .enumerate()
            .map(|(order, resource)| Ok((resource, assets.unit_value(debtor, resource)?, order)))
            .collect::<Result<Vec<_>, &'static str>>()?;
        goods.sort_by_key(|(_, value, order)| (std::cmp::Reverse(*value), *order));
        for (resource, value, _) in goods {
            if left == 0 {
                break;
            }
            if value == 0 {
                continue;
            }
            let available = assets.available(debtor, resource)?;
            let amount = u64::try_from((left / value).min(u128::from(available)))
                .map_err(|_| "debt unit overflow")?;
            if amount == 0 {
                continue;
            }
            let paid = assets.transfer(debtor, creditor, resource, amount)?;
            left = left
                .checked_sub(
                    u128::from(paid)
                        .checked_mul(value)
                        .ok_or("debt value overflow")?,
                )
                .ok_or("debt overpayment")?;
        }
        let filtered = std::mem::replace(&mut assets.hold, full);
        match source {
            0 => assets.hold.personal = filtered.personal,
            1 => assets.hold.buildings = filtered.buildings,
            _ => assets.hold.accounts = filtered.accounts,
        }
    }
    Ok(())
}

/// Settle and remove contracts with at least one dead party, leaving their remaining holds for release.
/// Both-dead contracts dissolve; amounts owed to a dead party lapse, without changing credit.
///
/// # Errors
/// Refuses inconsistent saved holds or failed transfers without changing the book or world.
pub fn settle_held_contracts(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    book: &mut ContractBook,
    now: u64,
) -> Result<(), &'static str> {
    let mut next = book.clone();
    let mut world = WorldAssets::new(rules, state, &next, now).ok_or("invalid estate world")?;
    settle_held_contracts_in_world(&mut world, &mut next)?;
    *state = world.state;
    *book = next;
    Ok(())
}

/// Settle estates against an existing stage snapshot, retaining its remaining allowances.
///
/// # Errors
/// Rejects inconsistent holds or transfers without changing the book or stage.
pub fn settle_held_contracts_in_world(
    world: &mut WorldAssets<'_>,
    book: &mut ContractBook,
) -> Result<(), &'static str> {
    let mut next = book.clone();
    let mut staged = world.clone();
    let ending: Vec<_> = next
        .records
        .iter()
        .filter(|(_, contract)| {
            contract
                .parties
                .iter()
                .any(|pop| next.estates.contains_key(pop))
        })
        .map(|(&number, _)| number)
        .collect();
    for number in ending {
        let record = next
            .records
            .remove(&number)
            .ok_or("estate contract missing")?;
        if record.kind == "debt" {
            let debt = next
                .keeper_debts
                .remove(&number)
                .ok_or("estate debt missing")?;
            let [creditor, debtor] = record.parties;
            if !next.estates.contains_key(&creditor)
                && let Some(hold) = next.estates.remove(&debtor)
            {
                let mut assets = EstateAssets {
                    world: staged,
                    hold,
                };
                settle_keeper_debt_estate(&mut assets, debtor, creditor, debt.principal_milli)?;
                next.estates.insert(debtor, assets.hold);
                staged = assets.world;
            }
            continue;
        }
        if record
            .parties
            .iter()
            .all(|pop| next.estates.contains_key(pop))
        {
            continue;
        }
        for direction in &record.directions {
            let side = usize::from(direction.payer);
            if side > 1 {
                return Err("invalid contract side");
            }
            let payer = record.parties[side];
            let Some(hold) = next.estates.remove(&payer) else {
                continue;
            };
            let mut assets = EstateAssets {
                world: staged,
                hold,
            };
            settle_estate_direction(&mut assets, payer, record.parties[1 - side], direction)?;
            next.estates.insert(payer, assets.hold);
            staged = assets.world;
        }
    }
    *world = staged;
    *book = next;
    Ok(())
}

fn estate_alms(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    good: usize,
    mut remaining: u64,
) -> Result<u64, &'static str> {
    let mut indexes = Vec::new();
    let mut weights = Vec::new();
    let mut caps = Vec::new();
    for (index, building) in place.buildings.iter().enumerate() {
        if !rules
            .buildings
            .iter()
            .any(|kind| kind.id == building.kind && kind.church)
        {
            continue;
        }
        let mut copy = building.clone();
        let left = if copy.storehouse_accounts.is_some() {
            crate::receive_storehouse(rules, &mut copy, None, good, remaining)
        } else {
            crate::receive_building(rules, &mut copy, good, remaining)
        }
        .map_err(|_| "estate church receipt failed")?;
        indexes.push(index);
        weights.push(u64::from(building.levels));
        caps.push(remaining - left);
    }
    let shares = crate::split_with_caps(remaining, &weights, &caps)?;
    for (index, share) in indexes.into_iter().zip(shares) {
        let building = &mut place.buildings[index];
        let left = if building.storehouse_accounts.is_some() {
            crate::receive_storehouse(rules, building, None, good, share)
        } else {
            crate::receive_building(rules, building, good, share)
        }
        .map_err(|_| "estate church receipt failed")?;
        remaining -= share - left;
    }
    let storehouse = place
        .buildings
        .iter()
        .position(|building| building.storehouse_accounts.is_some());
    let order = crate::alms_order(
        rules,
        &place.pops,
        storehouse.and_then(|index| place.buildings.get(index)),
    )
    .map_err(|_| "estate alms order invalid")?;
    for index in order {
        if remaining == 0 {
            break;
        }
        if !matches!(place.pops[index].kind.as_str(), "peasant" | "labourer")
            || (place.pops[index].workers == 0 && place.pops[index].dependents == 0)
        {
            continue;
        }
        remaining = crate::receive_pop(rules, &mut place.pops[index], good, remaining)
            .map_err(|_| "estate alms receipt failed")?;
        for building in &mut place.buildings {
            if remaining == 0 {
                break;
            }
            if building.storehouse_accounts.is_some() {
                remaining =
                    crate::receive_storehouse(rules, building, Some(index), good, remaining)
                        .map_err(|_| "estate alms account failed")?;
            }
        }
    }
    Ok(remaining)
}

/// Release settled holds: building assets remain in place; personal and account goods go to alms.
///
/// # Errors
/// Refuses unsettled contracts, inconsistent locks or invalid receipts without changing state or book.
pub fn release_settled_estates(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    book: &mut ContractBook,
) -> Result<(), &'static str> {
    if book.records.values().any(|record| {
        record
            .parties
            .iter()
            .any(|pop| book.estates.contains_key(pop))
    }) {
        return Err("estate contracts not settled");
    }
    let mut next = state.clone();
    let mut next_book = book.clone();
    let holds = std::mem::take(&mut next_book.estates);
    next_book.estate_order.clear();
    for hold in holds.into_values() {
        let place = next
            .places
            .iter_mut()
            .find(|place| place.id == hold.place)
            .ok_or("estate place missing")?;
        let pop = place
            .pops
            .iter()
            .position(|pop| pop.id == hold.pop)
            .ok_or("estate pop missing")?;
        let mut amounts = hold.personal;
        for (&good, &amount) in &amounts {
            let stock = place.pops[pop]
                .stock
                .get_mut(usize::try_from(good).map_err(|_| "estate good invalid")?)
                .ok_or("estate stock missing")?;
            *stock = stock.checked_sub(amount).ok_or("estate stock missing")?;
        }
        for (slot, goods) in hold.accounts {
            let building = place
                .buildings
                .get_mut(usize::try_from(slot).map_err(|_| "estate building invalid")?)
                .ok_or("estate building missing")?;
            for (good, amount) in goods {
                crate::debit_storehouse(
                    building,
                    Some(pop),
                    usize::try_from(good).map_err(|_| "estate good invalid")?,
                    amount,
                )
                .map_err(|_| "estate account missing")?;
                let total = amounts.entry(good).or_default();
                *total = total.checked_add(amount).ok_or("estate amount overflow")?;
            }
        }
        for (good, amount) in amounts {
            let good = usize::try_from(good).map_err(|_| "estate good invalid")?;
            let lost = estate_alms(rules, place, good, amount)?;
            if lost > 0 {
                place.counters.current.losses = place
                    .counters
                    .current
                    .losses
                    .checked_add(lost)
                    .ok_or("estate loss overflow")?;
                crate::add_counter_units(
                    &mut place.counters.current.lost,
                    rules.goods.len(),
                    good,
                    lost,
                    "contracts.lost",
                )
                .map_err(|_| "estate loss overflow")?;
                place.pops[pop].counters.current.losses = place.pops[pop]
                    .counters
                    .current
                    .losses
                    .checked_add(lost)
                    .ok_or("estate loss overflow")?;
            }
        }
    }
    *state = next;
    *book = next_book;
    Ok(())
}

/// Release estates inside an existing contract stage without resetting its ownership allowances.
///
/// # Errors
/// Refuses unsettled contracts, inconsistent locks or failed routing without changing the stage or book.
pub fn release_settled_estates_in_world(
    world: &mut WorldAssets<'_>,
    book: &mut ContractBook,
) -> Result<(), &'static str> {
    let mut staged = world.clone();
    let mut next = book.clone();
    for hold in next.estates.values() {
        let place = staged
            .state
            .places
            .iter()
            .position(|place| place.id == hold.place)
            .ok_or("estate place missing")?;
        for (&building, resources) in &hold.buildings {
            for (&resource, &quantity) in resources {
                let total = staged.locks[place]
                    .get_mut(&(building, resource))
                    .ok_or("estate lock missing")?;
                *total = total.checked_sub(quantity).ok_or("estate lock underflow")?;
            }
        }
        staged.estates.remove(&hold.pop);
    }
    release_settled_estates(staged.rules, &mut staged.state, &mut next)?;
    *world = staged;
    *book = next;
    Ok(())
}

/// Run the existing-contract portion of one noon stage against a single opening snapshot.
/// New matching follows this operation using the same `world` and `book`.
///
/// # Errors
/// Rejects invalid records, assets, dates or arithmetic without changing the stage or book.
pub fn settle_existing_in_world(
    world: &mut WorldAssets<'_>,
    book: &mut ContractBook,
    today: Date,
    forced: &[(u64, u8)],
    kinds: &[ContractKind],
    loan_rate_pm: u16,
    loan_duration: u32,
) -> Result<(), &'static str> {
    let mut staged = world.clone();
    let mut next = book.clone();
    next.begin_year(today.year)?;
    settle_held_contracts_in_world(&mut staged, &mut next)?;
    // A death takes precedence over a previously queued forced end.
    let remaining: Vec<_> = forced
        .iter()
        .copied()
        .filter(|(number, _)| next.records.contains_key(number))
        .collect();
    next.end_forced(
        &mut staged,
        today,
        &remaining,
        kinds,
        loan_rate_pm,
        loan_duration,
    )?;
    release_settled_estates_in_world(&mut staged, &mut next)?;
    let closing = next.pay_due(&mut staged, today)?;
    next.close_records(&mut staged, today, &closing, loan_rate_pm, loan_duration)?;
    *world = staged;
    *book = next;
    Ok(())
}

/// Resolve saved move checks and run existing contracts, clearing checks only on success.
///
/// # Errors
/// Rejects missing range data or any failed settlement without changing the stage or book.
pub fn settle_pending_in_world(
    world: &mut WorldAssets<'_>,
    book: &mut ContractBook,
    today: Date,
    kinds: &[ContractKind],
    nearby: &std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    loan_rate_pm: u16,
    loan_duration: u32,
) -> Result<(), &'static str> {
    let forced = book.pending_forced_ends(kinds, nearby)?;
    let mut staged = world.clone();
    let mut next = book.clone();
    settle_existing_in_world(
        &mut staged,
        &mut next,
        today,
        &forced,
        kinds,
        loan_rate_pm,
        loan_duration,
    )?;
    next.range_checks.clear();
    next.merged_pops.clear();
    *world = staged;
    *book = next;
    Ok(())
}

/// Run data-defined matching in pop order against the same stage snapshot used by settlement.
/// The policy supplies the kind-specific seeking, terms and acceptance rules; the engine enforces
/// cadence, sides, credit, active and calendar limits, range and atomic initial payments.
///
/// # Errors
/// Refuses invalid authored kinds, offers or payments without changing the world or book.
pub fn match_in_world<P: MatchPolicy>(
    world: &mut WorldAssets<'_>,
    book: &mut ContractBook,
    today: Date,
    kinds: &[ContractKind],
    policy: &mut P,
) -> Result<(), &'static str> {
    let mut staged = world.clone();
    let mut next = book.clone();
    let seekers: Vec<u64> = staged
        .state
        .places
        .iter()
        .flat_map(|place| &place.pops)
        .filter(|pop| pop.workers > 0 || pop.dependents > 0)
        .map(|pop| pop.id)
        .collect();
    for seeker in seekers {
        if staged.estates.contains(&seeker) {
            continue;
        }
        for kind in kinds {
            if kind.timing == MatchTiming::Monthly && today.day != 1 {
                continue;
            }
            let offering = usize::from(kind.offering_side);
            if offering > 1 {
                return Err("invalid offering side");
            }
            let seeking = 1 - offering;
            let Some(offers) = policy.offers(kind, seeker, today, &staged, &next)? else {
                continue;
            };
            if offers.iter().any(|offer| {
                offer.contract.parties[offering] != offer.offerer
                    || offer.contract.parties[seeking] != seeker
            }) {
                return Err("offer sides differ from kind");
            }
            let active = |side: usize| {
                kind.active_limits
                    .get(&kind.sides[side])
                    .map(|n| *n as usize)
            };
            let minimum =
                u16::try_from(kind.minimum_credit_pm).map_err(|_| "invalid minimum credit")?;
            next.match_offers(
                &mut staged,
                seeker,
                &kind.id,
                kind.range_m.unwrap_or(u64::MAX),
                active(seeking),
                active(offering),
                minimum,
                today,
                kind.new_limits.get(&kind.sides[seeking]),
                kind.new_limits.get(&kind.sides[offering]),
                &offers,
            )?;
        }
    }
    *world = staged;
    *book = next;
    Ok(())
}

struct ShippedMatchRules;

impl MatchPolicy for ShippedMatchRules {
    fn offers(
        &mut self,
        kind: &ContractKind,
        _: u64,
        _: Date,
        _: &WorldAssets<'_>,
        _: &ContractBook,
    ) -> Result<Option<Vec<Offer>>, &'static str> {
        if kind.seeking_rule == "never" {
            Ok(None)
        } else {
            Err("unknown contract seeking rule")
        }
    }
}

/// Settle saved contracts and estate holds at noon on an isolated economy copy.
///
/// # Errors
/// Refuses malformed contract data, ownership, range checks or payment operations atomically.
pub fn run_noon_stage(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
    nearby: &std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    now: u64,
) -> Result<(), crate::DataError> {
    let book = &state.contracts;
    if book.records.is_empty()
        && book.estates.is_empty()
        && book.years.is_empty()
        && book.range_checks.is_empty()
        && book.merged_pops.is_empty()
        && rules
            .contract_kinds
            .iter()
            .all(|kind| kind.seeking_rule == "never")
    {
        return Ok(());
    }
    let fail = |problem: &str| crate::missing_data("contracts.stage".into(), problem);
    let mut next = book.clone();
    let mut world =
        WorldAssets::new(rules, state, &next, now).ok_or_else(|| fail("invalid contract world"))?;
    if next.records.is_empty() {
        next.begin_year(today.year).map_err(fail)?;
        release_settled_estates_in_world(&mut world, &mut next).map_err(fail)?;
        next.range_checks.clear();
        next.merged_pops.clear();
    } else {
        let loan = rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == "loan")
            .ok_or_else(|| fail("loan kind missing"))?;
        if loan.period_days.is_some() {
            return Err(fail("loan must have a monthly period"));
        }
        let rate = u16::try_from(loan.rate_pm).map_err(|_| fail("loan rate invalid"))?;
        let duration = loan
            .duration_periods
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| fail("loan duration invalid"))?;
        settle_pending_in_world(
            &mut world,
            &mut next,
            today,
            &rules.contract_kinds,
            nearby,
            rate,
            duration,
        )
        .map_err(fail)?;
    }
    match_in_world(
        &mut world,
        &mut next,
        today,
        &rules.contract_kinds,
        &mut ShippedMatchRules,
    )
    .map_err(fail)?;
    world.state.contracts = next;
    *state = world.state;
    Ok(())
}

/// Execute only the due-payment part of the daily stage on an economy state.
/// The caller must process forced ends before it and close out the returned records afterward.
///
/// # Errors
/// Refuses an invalid date, ownership snapshot, asset operation or saved contract without changing the economy.
pub fn run_due_stage(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
) -> Result<Vec<u64>, crate::DataError> {
    let fail = |problem: &str| crate::missing_data("contracts.stage".into(), problem);
    let now = GameTime::from_date(Date { hour: 12, ..today })
        .map_err(|_| fail("invalid stage date"))?
        .hours();
    let mut book = state.contracts.clone();
    book.begin_year(today.year).map_err(fail)?;
    let mut assets = WorldAssets::new(rules, state, &book, now)
        .ok_or_else(|| fail("invalid ownership or estate snapshot"))?;
    let closing = book.pay_due(&mut assets, today).map_err(fail)?;
    assets.state.contracts = book;
    *state = assets.state;
    Ok(closing)
}

/// Run due payments and term-end close-outs together on a cloned world.
/// Forced ends must be settled before this operation and new matches afterward.
///
/// # Errors
/// Refuses invalid dates, snapshots, contract data or asset operations without changing the world.
pub fn run_due_and_close_stage(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    today: Date,
) -> Result<(), crate::DataError> {
    let fail = |problem: &str| crate::missing_data("contracts.stage".into(), problem);
    let loan = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "loan")
        .ok_or_else(|| fail("loan kind missing"))?;
    if loan.period_days.is_some() {
        return Err(fail("loan must have a monthly period"));
    }
    let loan_rate_pm = u16::try_from(loan.rate_pm).map_err(|_| fail("loan rate invalid"))?;
    let loan_duration = loan
        .duration_periods
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or_else(|| fail("loan duration invalid"))?;
    let now = GameTime::from_date(Date { hour: 12, ..today })
        .map_err(|_| fail("invalid stage date"))?
        .hours();
    let mut book = state.contracts.clone();
    book.begin_year(today.year).map_err(fail)?;
    let mut assets = WorldAssets::new(rules, state, &book, now)
        .ok_or_else(|| fail("invalid ownership or estate snapshot"))?;
    let closing = book.pay_due(&mut assets, today).map_err(fail)?;
    book.close_records(&mut assets, today, &closing, loan_rate_pm, loan_duration)
        .map_err(fail)?;
    assets.state.contracts = book;
    *state = assets.state;
    Ok(())
}

/// One available substitute good and its value in billionths of a price unit per whole unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Substitute {
    /// Index in the rules' good order, used to break equal-price ties.
    pub good: usize,
    /// Available whole units.
    pub units: u64,
    /// Value of a whole unit; must be positive.
    pub unit_value: u128,
}

/// Result of allocating substitute goods to arrears first, then principal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstitutePayment {
    /// Taken units in descending value and good-order tie order.
    pub taken: Vec<(usize, u64)>,
    /// Arrears value still owed.
    pub arrears_left: u128,
    /// Principal or final-payment value still owed.
    pub principal_left: u128,
    /// Value transferred in excess of the booked claim, at most the tolerance.
    pub overpaid: u128,
}

/// Allocate whole-unit substitutes without overpaying arrears; tolerance applies only after arrears are covered.
#[must_use]
pub fn allocate_substitutes(
    arrears: u128,
    principal: u128,
    tolerance: u128,
    available: &[Substitute],
) -> Option<SubstitutePayment> {
    if available.iter().any(|good| good.unit_value == 0) {
        return None;
    }
    let mut goods = available.to_vec();
    goods.sort_by(|a, b| b.unit_value.cmp(&a.unit_value).then(a.good.cmp(&b.good)));
    let mut seen = std::collections::BTreeSet::new();
    if goods.iter().any(|good| !seen.insert(good.good)) {
        return None;
    }
    let mut result = SubstitutePayment {
        taken: Vec::new(),
        arrears_left: arrears,
        principal_left: principal,
        overpaid: 0,
    };
    for item in goods {
        let owed = result.arrears_left.checked_add(result.principal_left)?;
        if owed == 0 {
            break;
        }
        let strict = u128::from(item.units).min(owed / item.unit_value);
        let strict_value = strict.checked_mul(item.unit_value)?;
        let arrears_paid = result.arrears_left.min(strict_value);
        result.arrears_left -= arrears_paid;
        result.principal_left -= strict_value - arrears_paid;
        let mut count = u64::try_from(strict).ok()?;
        if count < item.units
            && result.arrears_left == 0
            && result.principal_left > 0
            && item.unit_value <= result.principal_left.saturating_add(tolerance)
        {
            result.overpaid = item.unit_value.saturating_sub(result.principal_left);
            result.principal_left = result.principal_left.saturating_sub(item.unit_value);
            count += 1;
        }
        if count != 0 {
            result.taken.push((item.good, count));
        }
    }
    Some(result)
}

/// Pay available substitutes against the result of the in-kind pass.
/// Values and the tolerance are computed at the payer's current prices. The host is unchanged on error.
///
/// # Errors
/// Refuses missing prices, overflow, inconsistent asset availability or a failed transfer.
pub fn pay_substitutes<H: CloseoutHost>(
    host: &mut H,
    payer: u64,
    receiver: u64,
    missing: &NamedRemainder,
) -> Result<SubstitutePayment, &'static str> {
    let mut next = host.clone();
    let mut arrears_value = 0_u128;
    for entry in missing.arrears.iter() {
        let (resource, units) = (entry.resource, entry.value);
        arrears_value = arrears_value
            .checked_add(
                u128::from(units)
                    .checked_mul(next.unit_value(payer, resource)?)
                    .ok_or("contract value overflow")?,
            )
            .ok_or("contract value overflow")?;
    }
    let mut principal_value = 0_u128;
    let mut tolerance = 0_u128;
    for entry in missing.principal.iter() {
        let (resource, part) = (entry.resource, &entry.value);
        let value = next.unit_value(payer, resource)?;
        if value == 0 || value % 1_000_000 != 0 {
            return Err("invalid contract price");
        }
        let price = value / 1_000_000;
        principal_value = principal_value
            .checked_add(
                part.millionths
                    .checked_mul(price)
                    .ok_or("contract value overflow")?,
            )
            .ok_or("contract value overflow")?;
        if part.rounded {
            tolerance = tolerance
                .checked_add(price)
                .ok_or("contract tolerance overflow")?;
        }
    }
    let resources = next.substitutable();
    let mut candidates = Vec::new();
    for (index, &resource) in resources.iter().enumerate() {
        let units = next.available(payer, resource)?;
        if units > 0 {
            candidates.push(Substitute {
                good: index,
                units,
                unit_value: next.unit_value(payer, resource)?,
            });
        }
    }
    let payment = allocate_substitutes(arrears_value, principal_value, tolerance, &candidates)
        .ok_or("invalid substitute allocation")?;
    for &(index, units) in &payment.taken {
        let resource = *resources.get(index).ok_or("contract substitute missing")?;
        if next.transfer(payer, receiver, resource, units)? != units {
            return Err("contract substitute availability changed");
        }
    }
    *host = next;
    Ok(payment)
}

/// Result of one close-out direction, with the resource order of a booked principal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosedDirection {
    /// Value transferred while closing, including tolerated overpayment.
    pub paid_value: u128,
    /// Resources corresponding to the principal in a successor or renewal.
    pub resources: Vec<Resource>,
    /// The outcome after in-kind and substitute payments.
    pub outcome: DebtResolution,
}

fn direction_claim(
    direction: &Direction,
) -> Result<(OrderedBundle<u64>, OrderedBundle<PrincipalPart>), &'static str> {
    if !direction.principal.is_empty() && !direction.final_payment.is_empty() {
        return Err("ambiguous final principal");
    }
    let arrears = OrderedBundle::new(
        direction
            .term
            .iter()
            .filter_map(|item| {
                (item.value.arrears > 0).then_some(BundleItem {
                    resource: item.resource,
                    value: item.value.arrears,
                })
            })
            .collect(),
    )
    .ok_or("duplicate arrears resource")?;
    let principal = if direction.principal.is_empty() {
        OrderedBundle::new(
            direction
                .final_payment
                .iter()
                .map(|item| BundleItem {
                    resource: item.resource,
                    value: PrincipalPart {
                        millionths: u128::from(item.value) * 1_000_000,
                        rounded: false,
                    },
                })
                .collect(),
        )
        .ok_or("duplicate final resource")?
    } else {
        direction.principal.clone()
    };
    Ok((arrears, principal))
}

/// Collect one deceased payer's direction from its locks and write off the remainder without making a loan.
/// Returns the unpaid value; the caller releases remaining locks after all estate contracts are handled.
///
/// # Errors
/// Refuses inconsistent claims or failed asset operations without changing the estate host.
pub fn settle_estate_direction<H: CloseoutHost>(
    host: &mut H,
    payer: u64,
    receiver: u64,
    direction: &Direction,
) -> Result<u128, &'static str> {
    let (arrears, principal) = direction_claim(direction)?;
    let mut next = host.clone();
    let named = pay_named_closeout(&mut next, payer, receiver, &arrears, &principal)?;
    let paid = pay_substitutes(&mut next, payer, receiver, &named)?;
    let unpaid = paid
        .arrears_left
        .checked_add(paid.principal_left)
        .ok_or("contract value overflow")?;
    *host = next;
    Ok(unpaid)
}

/// Settle one direction atomically. Loan maturity uses the cheapest originally named unit as its renewal threshold.
///
/// # Errors
/// Refuses inconsistent direction data, failed transfers, or arithmetic overflow, without changing the host.
pub fn close_direction<H: CloseoutHost>(
    host: &mut H,
    payer: u64,
    receiver: u64,
    direction: &Direction,
    loan_maturity: bool,
) -> Result<ClosedDirection, &'static str> {
    use std::collections::BTreeSet;
    let (arrears, principal) = direction_claim(direction)?;
    let mut next = host.clone();
    let named = pay_named_closeout(&mut next, payer, receiver, &arrears, &principal)?;
    let paid = pay_substitutes(&mut next, payer, receiver, &named)?;
    let remainder = paid
        .arrears_left
        .checked_add(paid.principal_left)
        .ok_or("contract value overflow")?;
    let mut seen = BTreeSet::new();
    let resources: Vec<_> = named
        .arrears
        .iter()
        .map(|item| item.resource)
        .chain(named.principal.iter().map(|item| item.resource))
        .filter(|resource| seen.insert(*resource))
        .collect();
    let mut missing = Vec::new();
    let mut prices = Vec::new();
    let mut cheapest = None::<u128>;
    for &resource in &resources {
        let value = next.unit_value(payer, resource)?;
        if value == 0 || value % 1_000_000 != 0 {
            return Err("invalid contract price");
        }
        let price = u64::try_from(value / 1_000_000).map_err(|_| "contract price overflow")?;
        let arrear = u128::from(*named.arrears.get(resource).unwrap_or(&0)) * 1_000_000;
        let quantity = arrear
            .checked_add(
                named
                    .principal
                    .get(resource)
                    .map_or(0, |part| part.millionths),
            )
            .ok_or("contract quantity overflow")?;
        missing.push(quantity);
        prices.push(price);
        cheapest = Some(cheapest.map_or(value, |old| old.min(value)));
    }
    let outcome = resolve_debt(
        &missing,
        &prices,
        remainder,
        named.due_value,
        if loan_maturity { cheapest } else { None },
    )
    .ok_or("invalid close-out outcome")?;
    let paid_value = named
        .due_value
        .checked_sub(remainder)
        .and_then(|value| value.checked_add(paid.overpaid))
        .ok_or("contract value overflow")?;
    *host = next;
    Ok(ClosedDirection {
        paid_value,
        resources,
        outcome,
    })
}

/// First monthly payment: the first 1st at least a month after the start.
/// Returns `None` for an invalid date or a date beyond the calendar.
#[must_use]
pub fn first_monthly_due(start: Date) -> Option<Date> {
    GameTime::from_date(start).ok()?;
    let months = u32::from(start.year).checked_mul(12)?
        + u32::from(start.month - 1)
        + if start.day == 1 { 1 } else { 2 };
    let year = u16::try_from(months / 12).ok()?;
    let month = u8::try_from(months % 12 + 1).ok()?;
    let due = Date {
        year,
        month,
        day: 1,
        hour: 12,
    };
    GameTime::from_date(due).ok()?;
    Some(due)
}

/// The next monthly payment after a valid due date on the first.
#[must_use]
pub fn next_monthly_due(due: Date) -> Option<Date> {
    if due.day != 1 {
        return None;
    }
    first_monthly_due(due)
}

/// The recurrence of a term payment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    /// Each first of the month, with the first date at least a month after signing.
    Monthly,
    /// A positive number of days between payments.
    Days(u16),
}

impl Canonical for Period {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        match self {
            Self::Monthly => 0_u8.encode(out),
            Self::Days(days) => {
                1_u8.encode(out)?;
                days.encode(out)
            }
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Monthly),
            1 => {
                let days = u16::decode(input)?;
                if days == 0 {
                    return Err(CanonicalError::BadTag {
                        ty: "contract period days",
                        tag: 0,
                    });
                }
                Ok(Self::Days(days))
            }
            tag => Err(CanonicalError::BadTag {
                ty: "contract period",
                tag,
            }),
        }
    }
}

/// A contract's persisted next due day and number of periods already paid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schedule {
    period: Period,
    next: Option<u64>,
    paid: u32,
    duration: Option<u32>,
}

fn next_period(period: Period, date: Date, first: bool) -> Option<Date> {
    match period {
        Period::Monthly if first => first_monthly_due(date),
        Period::Monthly => next_monthly_due(date),
        Period::Days(0) => None,
        Period::Days(days) => {
            let start = GameTime::from_date(Date { hour: 12, ..date }).ok()?.hours();
            GameTime::from_hours(start.checked_add(u64::from(days) * 24)?)
                .date()
                .ok()
        }
    }
}

impl Schedule {
    /// Start a schedule with a finite positive duration or no duration limit.
    #[must_use]
    pub fn new(start: Date, period: Period, duration: Option<u32>) -> Option<Self> {
        if duration == Some(0) {
            return None;
        }
        let next = GameTime::from_date(next_period(period, start, true)?)
            .ok()?
            .hours();
        Some(Self {
            period,
            next: Some(next),
            paid: 0,
            duration,
        })
    }

    /// Number of periods paid, including the last one if the schedule has ended.
    #[must_use]
    pub const fn periods_paid(&self) -> u32 {
        self.paid
    }

    /// Return whether this due payment is the last, advancing only on its due day.
    ///
    /// # Errors
    /// Refuses overflow or a next due date beyond the calendar without changing the schedule.
    pub fn take_due(&mut self, today: Date) -> Result<Option<bool>, &'static str> {
        let now = GameTime::from_date(Date { hour: 12, ..today })
            .map_err(|_| "invalid contract day")?
            .hours();
        if self.next != Some(now) {
            return Ok(None);
        }
        let paid = self.paid.checked_add(1).ok_or("contract period overflow")?;
        let last = self.duration == Some(paid);
        let next = if last {
            None
        } else {
            let date = next_period(self.period, today, false)
                .ok_or("contract due date outside calendar")?;
            Some(
                GameTime::from_date(date)
                    .map_err(|_| "contract due date outside calendar")?
                    .hours(),
            )
        };
        self.paid = paid;
        self.next = next;
        Ok(Some(last))
    }
}

impl Canonical for Schedule {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.period.encode(out)?;
        self.next.encode(out)?;
        self.paid.encode(out)?;
        self.duration.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let period = Period::decode(input)?;
        let next = Option::<u64>::decode(input)?;
        let paid = u32::decode(input)?;
        let duration = Option::<u32>::decode(input)?;
        let valid_due = next.is_none_or(|hour| {
            GameTime::from_hours(hour)
                .date()
                .is_ok_and(|day| day.hour == 12 && (period != Period::Monthly || day.day == 1))
        });
        let valid_term = match duration {
            Some(total) => total > 0 && paid <= total && (next.is_none() == (paid == total)),
            None => next.is_some(),
        };
        if !valid_due || !valid_term {
            return Err(CanonicalError::BadTag {
                ty: "contract schedule",
                tag: u8::MAX,
            });
        }
        Ok(Self {
            period,
            next,
            paid,
            duration,
        })
    }
}

/// A pop's credit in whole per-mille, from zero to 1,000.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Credit(u16);

/// Draw opening credit uniformly from the authored range, keyed by seed, place and pop identity.
#[must_use]
pub fn opening_credit(seed: u64, place: &str, pop: u64, range: [u16; 2]) -> Option<Credit> {
    let [low, high] = range;
    if low > high || high > 1000 {
        return None;
    }
    let stream_name = format!("contract.credit.{}:{place}.{pop}", place.len());
    let mut stream = ck_sim::Stream::new(seed, stream_name, GameTime::from_hours(0));
    Credit::new(u16::try_from(stream.range(u64::from(low), u64::from(high)).ok()?).ok()?)
}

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

/// Saved recurring-payment remainder in billionths of a good unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TermCarry {
    remainder_billionths: u32,
}

impl TermCarry {
    /// Accrue a base in millionths at a per-mille rate; return whole units, rounding the last period once, half up.
    /// Returns `None` on arithmetic overflow.
    pub fn accrue(&mut self, base_millionths: u128, rate_pm: u16, last: bool) -> Option<u64> {
        let small = base_millionths
            .checked_mul(u128::from(rate_pm))
            .and_then(|value| value.checked_add(u128::from(self.remainder_billionths)));
        let (whole, remainder) = if let Some(total) = small {
            (
                total / 1_000_000_000,
                u32::try_from(total % 1_000_000_000).ok()?,
            )
        } else {
            let total = num_bigint::BigUint::from(base_millionths)
                * num_bigint::BigUint::from(rate_pm)
                + num_bigint::BigUint::from(self.remainder_billionths);
            (
                u128::try_from(&total / 1_000_000_000_u32).ok()?,
                u32::try_from(total % 1_000_000_000_u32).ok()?,
            )
        };
        let payment =
            u64::try_from(whole.checked_add(u128::from(last && remainder >= 500_000_000))?).ok()?;
        self.remainder_billionths = if last { 0 } else { remainder };
        Some(payment)
    }
}

impl Canonical for TermCarry {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.remainder_billionths.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let remainder_billionths = u32::decode(input)?;
        if remainder_billionths >= 1_000_000_000 {
            return Err(CanonicalError::BadTag {
                ty: "contract term carry",
                tag: u8::MAX,
            });
        }
        Ok(Self {
            remainder_billionths,
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn completion_reward_scales_with_value_people_and_month_food_cost() {
        let reference = FoodReference {
            price_milli: 6_000,
            kcal: 72_000,
        };
        for (given, people, expected) in [
            (10, 30, 1),
            (90, 30, 10),
            (400, 30, 20),
            (10, 56, 0),
            (1, 30, 0),
        ] {
            assert_eq!(
                completion_reward(given * 1_000_000_000, people, reference),
                Some(expected)
            );
        }
        assert_eq!(completion_reward(u128::MAX, 1, reference), Some(20));
        assert_eq!(completion_reward(0, 30, reference), Some(0));
        assert_eq!(completion_reward(100, 0, reference), Some(0));
        assert_eq!(
            (0..100)
                .map(|_| completion_reward(1_000_000_000, 30, reference).unwrap())
                .sum::<u16>(),
            0
        );
    }

    #[test]
    fn rules_without_caloric_food_refuse_the_missing_reference() {
        let mut rules = crate::fixtures::rules();
        for good in &mut rules.goods {
            good.kcal = 0;
        }
        let error = rules.validate("fixture").unwrap_err();
        assert_eq!(error.entry, "goods.food_reference");
        assert!(error.problem.contains("kcal-positive"));
    }

    #[test]
    fn due_payment_value_survives_reload_and_uses_month_reference_at_completion() {
        #[derive(Clone)]
        struct Wallet(u64);
        impl SettlementHost for Wallet {
            fn transfer(
                &mut self,
                _: u64,
                _: u64,
                _: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                let paid = requested.min(self.0);
                self.0 -= paid;
                Ok(paid)
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Ok(10_000_000_000)
            }
        }
        impl CloseoutHost for Wallet {
            fn substitutable(&self) -> Vec<Resource> {
                vec![Resource::Good(0)]
            }
            fn available(&self, _: u64, _: Resource) -> Result<u64, &'static str> {
                Ok(self.0)
            }
            fn completion_context(
                &self,
                _: u64,
            ) -> Result<Option<(u64, FoodReference)>, &'static str> {
                Ok(Some((
                    30,
                    FoodReference {
                        price_milli: 6_000,
                        kcal: 72_000,
                    },
                )))
            }
        }
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        book.insert(Contract {
            kind: "fixture".into(),
            parties: [1, 2],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(1)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                principal: OrderedBundle::default(),
                term: std::collections::BTreeMap::from([(
                    Resource::Good(0),
                    TermItem {
                        base_millionths: 9_000_000,
                        arrears: 0,
                        carry: TermCarry::default(),
                    },
                )])
                .into(),
                rate_pm: 1000,
                term_due_once: false,
            }],
        })
        .unwrap();
        let mut wallet = Wallet(9);
        let closing = book.pay_due(&mut wallet, date(768, 11, 1)).unwrap();
        assert_eq!(book.records[&1].directions[0].given_value, 90_000_000_000);
        let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
        book.close_records(&mut wallet, date(768, 11, 1), &closing, 10, 12)
            .unwrap();
        assert_eq!(book.credit[&1].value(), 510);
    }

    #[test]
    fn saved_month_food_reference_survives_market_exit_reload_and_reentry() {
        let mut rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        for good in &mut rules.goods {
            good.kcal = 0;
        }
        rules.goods[oats].kcal = 72_000;
        rules.goods[oats].base_price = 12;
        let mut payer = crate::fixtures::place(&rules, 1);
        payer.id = "payer".into();
        payer.pops[0].id = 11;
        payer.pops[0].workers = 30;
        payer.pops[0].dependents = 0;
        payer.pops[0].stock[oats] = 9;
        payer.month_food_reference = Some(FoodReference {
            price_milli: 6_000,
            kcal: 72_000,
        });
        let mut receiver = crate::fixtures::place(&rules, 1);
        receiver.id = "receiver".into();
        receiver.pops[0].id = 22;
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        let mut state = crate::fixtures::world(vec![payer, receiver]);
        state.contracts.credit.insert(11, Credit::new(500).unwrap());
        state
            .contracts
            .insert(Contract {
                kind: "fixture".into(),
                parties: [11, 22],
                start: 0,
                number: 0,
                schedule: Schedule::new(date(768, 11, 19), Period::Days(1), Some(1)).unwrap(),
                directions: vec![Direction {
                    given_value: 0,
                    payer: 0,
                    initial: OrderedBundle::default(),
                    final_payment: OrderedBundle::default(),
                    principal: OrderedBundle::default(),
                    term: std::collections::BTreeMap::from([(
                        resource,
                        TermItem {
                            base_millionths: 9_000_000,
                            arrears: 0,
                            carry: TermCarry::default(),
                        },
                    )])
                    .into(),
                    rate_pm: 1000,
                    term_due_once: false,
                }],
            })
            .unwrap();
        let key = u32::try_from(oats).unwrap();
        state.places[0].market.enter(key, 6_000);
        state.places[0].market.0.remove(&key);
        let mut state = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
        assert_eq!(
            state.places[0].month_food_reference.unwrap().price_milli,
            6_000
        );
        state.places[0].market.enter(key, 10_000);
        crate::rehydrate_market_prices(&rules, &mut state).unwrap();
        let mut book = state.contracts.clone();
        let now = GameTime::from_date(date(768, 11, 20)).unwrap().hours();
        let mut assets = WorldAssets::new(&rules, &state, &book, now).unwrap();
        let closing = book.pay_due(&mut assets, date(768, 11, 20)).unwrap();
        assert_eq!(book.records[&1].directions[0].given_value, 90_000_000_000);
        book.close_records(&mut assets, date(768, 11, 20), &closing, 10, 12)
            .unwrap();
        assert_eq!(book.credit[&11].value(), 510);
        let mut opening = vec![u64::MAX; rules.goods.len()];
        opening[oats] = 12_000;
        assert_eq!(
            month_food_reference(&rules, &opening).unwrap().price_milli,
            12_000
        );
        assert_eq!(
            completion_reward(
                90_000_000_000,
                30,
                month_food_reference(&rules, &opening).unwrap()
            ),
            Some(5)
        );
    }

    use super::*;

    fn date(year: u16, month: u8, day: u8) -> Date {
        Date {
            year,
            month,
            day,
            hour: 12,
        }
    }

    #[test]
    fn monthly_first_due_respects_one_month_and_year_end() {
        assert_eq!(first_monthly_due(date(768, 11, 1)), Some(date(768, 12, 1)));
        assert_eq!(first_monthly_due(date(768, 11, 9)), Some(date(769, 1, 1)));
        assert_eq!(next_monthly_due(date(768, 12, 1)), Some(date(769, 1, 1)));
        assert_eq!(first_monthly_due(date(9999, 12, 1)), None);
        assert_eq!(first_monthly_due(date(768, 2, 30)), None);
    }

    #[test]
    fn interest_carry_survives_reload_and_rounds_only_at_the_end() {
        let mut carry = TermCarry::default();
        let mut paid = 0;
        for _ in 0..6 {
            paid += carry.accrue(10_000_000, 10, false).unwrap();
        }
        carry = TermCarry::from_bytes(&carry.to_bytes().unwrap()).unwrap();
        for period in 6..12 {
            paid += carry.accrue(10_000_000, 10, period == 11).unwrap();
        }
        assert_eq!(paid, 1);
        assert_eq!(carry, TermCarry::default());
        let mut half = TermCarry::default();
        assert_eq!(half.accrue(1_000_000, 500, true), Some(1));
        assert!(TermCarry::from_bytes(&1_000_000_000_u32.to_le_bytes()).is_err());
    }

    #[test]
    fn opening_loan_replay_preserves_the_next_due_and_carry() {
        let mut schedule = Schedule::new(date(768, 4, 1), Period::Monthly, Some(12)).unwrap();
        let mut carry = TermCarry::default();
        let mut deemed_paid = 0;
        for month in 5..=10 {
            assert_eq!(schedule.take_due(date(768, month, 1)), Ok(Some(false)));
            deemed_paid += carry.accrue(40_000_000, 10, false).unwrap();
        }
        assert_eq!(deemed_paid, 2);
        assert_eq!(carry.remainder_billionths, 400_000_000);
        schedule = Schedule::from_bytes(&schedule.to_bytes().unwrap()).unwrap();
        carry = TermCarry::from_bytes(&carry.to_bytes().unwrap()).unwrap();
        assert_eq!(schedule.take_due(date(768, 11, 1)), Ok(Some(false)));
        assert_eq!(carry.accrue(40_000_000, 10, false), Some(0));
        assert_eq!(carry.remainder_billionths, 800_000_000);
        assert_eq!(schedule.take_due(date(768, 12, 1)), Ok(Some(false)));
        assert_eq!(carry.accrue(40_000_000, 10, false), Some(1));
        assert_eq!(carry.remainder_billionths, 200_000_000);
    }

    #[test]
    fn fully_paid_loan_credits_only_the_borrower_and_low_credit_can_renew() {
        #[derive(Clone)]
        struct Wallet([u64; 2]);
        impl SettlementHost for Wallet {
            fn transfer(
                &mut self,
                payer: u64,
                receiver: u64,
                _: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                let from = usize::try_from(payer - 1).map_err(|_| "bad payer")?;
                let to = usize::try_from(receiver - 1).map_err(|_| "bad receiver")?;
                let paid = self.0[from].min(requested);
                self.0[from] -= paid;
                self.0[to] += paid;
                Ok(paid)
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Ok(1_000_000_000)
            }
        }
        impl CloseoutHost for Wallet {
            fn completion_context(
                &self,
                _: u64,
            ) -> Result<Option<(u64, FoodReference)>, &'static str> {
                Ok(Some((
                    1,
                    FoodReference {
                        price_milli: 6_000,
                        kcal: 72_000,
                    },
                )))
            }
            fn substitutable(&self) -> Vec<Resource> {
                vec![Resource::Good(0)]
            }
            fn available(&self, payer: u64, _: Resource) -> Result<u64, &'static str> {
                Ok(self.0[usize::try_from(payer - 1).map_err(|_| "bad payer")?])
            }
        }
        let principal = OrderedBundle::new(vec![BundleItem {
            resource: Resource::Good(0),
            value: PrincipalPart {
                millionths: 10_000_000,
                rounded: false,
            },
        }])
        .unwrap();
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        book.credit.insert(2, Credit::new(500).unwrap());
        book.insert(successor_loan(1, 2, date(767, 12, 1), principal.clone(), 10, 12).unwrap())
            .unwrap();
        let mut wallet = Wallet([0, 11]);
        for month in 1..=12 {
            let today = date(768, month, 1);
            let closing = book.pay_due(&mut wallet, today).unwrap();
            if month == 10 {
                assert_eq!(book.records[&1].directions[0].given_value, 1_000_000_000);
                book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
                assert_eq!(book.records[&1].directions[0].given_value, 1_000_000_000);
            }
            book.close_records(&mut wallet, today, &closing, 10, 12)
                .unwrap();
        }
        assert_eq!(wallet.0, [11, 0]);
        assert_eq!(book.credit[&1].value(), 500);
        assert_eq!(book.credit[&2].value(), 520);
        assert!(book.records.is_empty());

        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        book.credit.insert(2, Credit::new(100).unwrap());
        book.insert(successor_loan(1, 2, date(768, 1, 1), principal, 0, 1).unwrap())
            .unwrap();
        let mut empty = Wallet([0, 0]);
        let closing = book.pay_due(&mut empty, date(768, 2, 1)).unwrap();
        book.close_records(&mut empty, date(768, 2, 1), &closing, 10, 12)
            .unwrap();
        assert_eq!(book.credit[&2].value(), 50);
        assert_eq!(book.records.len(), 1);
        assert_eq!(book.records.values().next().unwrap().parties, [1, 2]);
    }

    #[test]
    fn fractional_base_carries_in_billionths_without_early_payment() {
        let mut carry = TermCarry::default();
        for _ in 0..150 {
            assert_eq!(carry.accrue(333_333, 20, false), Some(0));
        }
        assert_eq!(carry.remainder_billionths, 999_999_000);
        assert_eq!(carry.accrue(333_333, 20, false), Some(1));
        let mut delayed = TermCarry::default();
        for _ in 0..3 {
            assert_eq!(delayed.accrue(33_333_333, 10, false), Some(0));
        }
        assert_eq!(delayed.accrue(33_333_333, 10, false), Some(1));
    }

    #[test]
    fn booked_principal_does_not_bring_an_instalment_or_last_half_unit_forward() {
        let nearly_hundred =
            book_principal(&[101_000_000], 199_999_999_000_000, 202_000_000_000_000).unwrap();
        assert_eq!(
            nearly_hundred[0],
            PrincipalPart {
                millionths: 99_999_999,
                rounded: true
            }
        );
        let mut monthly = TermCarry::default();
        assert_eq!(
            monthly.accrue(nearly_hundred[0].millionths, 10, false),
            Some(0)
        );
        assert_eq!(monthly.remainder_billionths, 999_999_990);
        assert_eq!(
            monthly.accrue(nearly_hundred[0].millionths, 10, false),
            Some(1)
        );
        assert_eq!(monthly.remainder_billionths, 999_999_980);

        let half = book_principal(&[5_000_000], 25_000_001_000_000, 30_000_000_000_000).unwrap();
        assert_eq!(
            half[0],
            PrincipalPart {
                millionths: 4_166_666,
                rounded: true
            }
        );
        let mut carry = TermCarry::default();
        for _ in 0..11 {
            assert_eq!(carry.accrue(half[0].millionths, 10, false), Some(0));
        }
        assert_eq!(carry.accrue(half[0].millionths, 10, true), Some(0));
    }

    #[test]
    fn delayed_fractional_instalment_falls_short_on_the_actual_due_day() {
        #[derive(Clone)]
        struct Wallet(u64);
        impl SettlementHost for Wallet {
            fn transfer(
                &mut self,
                _: u64,
                _: u64,
                _: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                let paid = self.0.min(requested);
                self.0 -= paid;
                Ok(paid)
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Ok(3_000_000_000)
            }
        }
        let resource = Resource::Good(0);
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        book.insert(Contract {
            kind: "loan".into(),
            parties: [2, 1],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 3, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 1,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                principal: OrderedBundle::default(),
                rate_pm: 10,
                term: std::collections::BTreeMap::from([(
                    resource,
                    TermItem {
                        base_millionths: 33_333_333,
                        arrears: 0,
                        carry: TermCarry::default(),
                    },
                )])
                .into(),
                term_due_once: false,
            }],
        })
        .unwrap();
        let mut wallet = Wallet(1);
        for month in 4..=6 {
            book.pay_due(&mut wallet, date(768, month, 1)).unwrap();
        }
        assert_eq!(wallet.0, 1);
        assert_eq!(
            book.records[&1].directions[0].term[&resource]
                .carry
                .remainder_billionths,
            999_999_990
        );
        book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
        wallet.0 = 0;
        book.pay_due(&mut wallet, date(768, 7, 1)).unwrap();
        assert_eq!(book.records[&1].directions[0].term[&resource].arrears, 1);
        assert_eq!(book.credit[&1].value(), 450);
    }

    #[test]
    fn successor_books_each_named_good_down_once_and_marks_rounding() {
        assert_eq!(base_from_value(1, 3), Some(333_333));
        assert_eq!(base_from_value(1, 128), Some(7_813));
        let parts = book_principal(&[1_000_000, 1_000_000], 1, 13).unwrap();
        assert_eq!(rounding_tolerance(&parts, &[7000, 6000]), Some(13_000));
        assert_eq!(
            parts,
            vec![
                PrincipalPart {
                    millionths: 76_923,
                    rounded: true
                };
                2
            ]
        );
        assert_eq!(
            book_principal(&[1_000_000], 1, 1_000_000),
            Some(vec![PrincipalPart {
                millionths: 1,
                rounded: false
            }])
        );
        assert_eq!(
            book_principal(&[1_000_000, 1_000_000], 1, 1_000_001)
                .unwrap()
                .iter()
                .map(|part| part.millionths)
                .sum::<u128>(),
            0
        );
    }

    #[test]
    fn stage_prices_use_the_current_member_or_the_absent_goods_base() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        let oats = crate::fixtures::good(&rules, "oats");
        let barley = crate::fixtures::good(&rules, "barley");
        assert_eq!(
            contract_price_milli(&rules, &place, oats),
            Some(rules.goods[oats].base_price * 1000)
        );
        place.market.0.insert(
            u32::try_from(oats).unwrap(),
            crate::good_market::Entry {
                price_milli: 105_000,
                month_opening_milli: 100_000,
                drift_carry: 0,
                absent_days: 0,
                present_today: true,
            },
        );
        assert_eq!(contract_price_milli(&rules, &place, oats), Some(105_000));
        assert_eq!(
            contract_price_milli(&rules, &place, barley),
            Some(rules.goods[barley].base_price * 1000)
        );
        assert_eq!(quantity_value(1_000_000, 105_000), Some(105_000_000_000));
    }

    #[test]
    fn closeout_and_maturity_use_the_booked_principal_and_zero_check() {
        let missing = [1_000_000, 1_000_000];
        let prices = [7000, 6000];
        let close = resolve_debt(&missing, &prices, 1_000_000_000, 13_000_000_000, None).unwrap();
        let DebtResolution::Successor { principal, loss_pm } = close else {
            panic!("expected successor");
        };
        assert_eq!(loss_pm, 7);
        assert_eq!(
            principal,
            vec![
                PrincipalPart {
                    millionths: 76_923,
                    rounded: true
                };
                2
            ]
        );
        assert_eq!(
            resolve_debt(
                &[76_923, 76_923],
                &prices,
                999_999_000,
                999_999_000,
                Some(6_000_000_000)
            ),
            Some(DebtResolution::WrittenOff { loss_pm: 100 })
        );
        assert_eq!(
            resolve_debt(
                &missing,
                &[1_000_000_000, 1000],
                1_000_000_000,
                1_000_001_000_000_000,
                Some(1_000_000_000)
            ),
            Some(DebtResolution::WrittenOff { loss_pm: 0 })
        );
        assert_eq!(
            resolve_debt(&missing, &prices, 0, 13_000_000_000, Some(6_000_000_000)),
            Some(DebtResolution::Paid)
        );
    }

    #[test]
    fn tiny_unrounded_and_renewed_remainders_book_exactly() {
        assert_eq!(
            resolve_debt(
                &[1_000_000],
                &[1_000_000],
                1_000_000,
                1_000_000_000_000,
                None
            ),
            Some(DebtResolution::Successor {
                principal: vec![PrincipalPart {
                    millionths: 1,
                    rounded: false
                }],
                loss_pm: 0
            })
        );
        assert_eq!(
            resolve_debt(
                &[1_000_000],
                &[3_000_000],
                1_000_000,
                3_000_000_000_000,
                None
            ),
            Some(DebtResolution::WrittenOff { loss_pm: 0 })
        );
        assert_eq!(
            resolve_debt(
                &[1_000_000],
                &[3_000_000],
                1_000_000_000,
                3_000_000_000_000,
                None
            ),
            Some(DebtResolution::Successor {
                principal: vec![PrincipalPart {
                    millionths: 333,
                    rounded: true
                }],
                loss_pm: 0
            })
        );
        assert_eq!(
            resolve_debt(
                &[1_000_000, 1_000_000],
                &[7000, 6000],
                7_000_000_000,
                13_000_000_000,
                Some(6_000_000_000)
            ),
            Some(DebtResolution::Renewal {
                principal: vec![
                    PrincipalPart {
                        millionths: 538_461,
                        rounded: true
                    };
                    2
                ]
            })
        );
    }

    #[test]
    fn substitute_tolerance_never_applies_before_arrears_are_covered() {
        let barley = Substitute {
            good: 0,
            units: 2,
            unit_value: 6_000_000_000,
        };
        let payment = allocate_substitutes(0, 13_000_000_000, 0, &[barley]).unwrap();
        assert_eq!(
            (payment.taken, payment.principal_left),
            (vec![(0, 2)], 1_000_000_000)
        );
        let single = Substitute {
            good: 1,
            units: 1,
            unit_value: 1_000_000_000,
        };
        let paid = allocate_substitutes(0, 999_999_000, 13_000, &[single]).unwrap();
        assert_eq!(
            (paid.taken, paid.principal_left, paid.overpaid),
            (vec![(1, 1)], 0, 1000)
        );
        let blocked = allocate_substitutes(999_999_000, 0, 13_000, &[single]).unwrap();
        assert!(blocked.taken.is_empty());
        assert_eq!(blocked.arrears_left, 999_999_000);
        let mixed = allocate_substitutes(500_000_000, 499_999_000, 13_000, &[single]).unwrap();
        assert!(
            mixed.taken.is_empty(),
            "tolerance cannot cover interest arrears"
        );
    }

    #[test]
    fn daily_allowance_and_successive_estates_never_double_spend_stock() {
        let oats = Resource::Good(0);
        let mut daily = StageAllowances::default();
        daily.insert(7, 0, oats, 12, 1, 2).unwrap();
        assert_eq!(daily.draw(7, 0, oats, 5, 12), Some(5));
        assert_eq!(daily.draw(7, 0, oats, 5, 7), Some(1));
        assert_eq!(daily.draw(7, 0, oats, 1, 6), Some(0));
        let first = estate_lock(12, 1, 2, 0).unwrap();
        let second = estate_lock(12, 1, 2, first).unwrap();
        assert_eq!((first, second), (6, 6));
        assert_eq!(estate_lock(12, 3, 4, 9), Some(3));
        assert_eq!(estate_lock(12, 1, 2, 13), None);
    }

    #[test]
    fn ck517_contract_payment_from_a_coowned_building_debits_only_the_payer() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 3);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
            pop.stock.fill(0);
            pop.consumption.food_history = crate::food_energy::FoodHistory::default();
            pop.consumption.food_out_history = crate::food_energy::FoodHistory::default();
        }
        place.pops[1].kind = "peasant".into();
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.buildings[farm].stock[oats] = 12;
        let shares = vec![vec![500, 500, 0]];
        let held = |place: &crate::PlaceState, pop| {
            crate::food_energy::held_kcal(&rules, place, pop, &shares).unwrap()
        };
        assert_eq!(
            held(&place, 0),
            num_rational::BigRational::from_integer(243_600.into())
        );
        assert_eq!(
            held(&place, 1),
            num_rational::BigRational::from_integer(243_600.into())
        );
        let state = crate::fixtures::world(vec![place]);
        let book = ContractBook::default();
        let mut assets = WorldAssets::new(&rules, &state, &book, 0).unwrap();
        assert_eq!(
            assets.transfer(1, 3, Resource::Good(u32::try_from(oats).unwrap()), 5),
            Ok(5)
        );
        let place = &assets.state.places[0];
        assert_eq!(place.buildings[farm].stock[oats], 7);
        assert_eq!(
            held(place, 0),
            num_rational::BigRational::from_integer(142_100.into())
        );
        assert_eq!(
            held(place, 1),
            num_rational::BigRational::from_integer(142_100.into())
        );
        assert_eq!(
            place.pops[0].consumption.food_out_history.expected_kcal(),
            203_000
        );
        assert_eq!(place.pops[1].consumption.food_history.expected_kcal(), 0);
        assert_eq!(
            place.pops[1].consumption.food_out_history.expected_kcal(),
            0
        );
        assert_eq!(
            place.pops[2].consumption.food_history.expected_kcal(),
            203_000
        );
    }

    #[test]
    fn two_due_contracts_share_one_coowned_building_allowance() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 3);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
        }
        place.pops[1].kind = "peasant".into();
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.buildings[farm].stock[oats] = 12;
        place.pops[0].stock[oats] = 0;
        let state = crate::fixtures::world(vec![place]);
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        for _ in 0..2 {
            book.insert(Contract {
                kind: "fixture".into(),
                parties: [1, 3],
                start: 0,
                number: 0,
                schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(2)).unwrap(),
                directions: vec![Direction {
                    given_value: 0,
                    payer: 0,
                    initial: OrderedBundle::default(),
                    final_payment: OrderedBundle::default(),
                    principal: OrderedBundle::default(),
                    rate_pm: 1000,
                    term: std::collections::BTreeMap::from([(
                        resource,
                        TermItem {
                            base_millionths: 5_000_000,
                            arrears: 0,
                            carry: TermCarry::default(),
                        },
                    )])
                    .into(),
                    term_due_once: false,
                }],
            })
            .unwrap();
        }
        let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
        book.pay_due(&mut world, date(768, 2, 1)).unwrap();
        assert_eq!(world.state.places[0].buildings[farm].stock[oats], 6);
        assert_eq!(book.records[&1].directions[0].term[&resource].arrears, 0);
        assert_eq!(book.records[&2].directions[0].term[&resource].arrears, 4);
    }

    #[test]
    fn place_draws_personal_then_owned_share_then_private_account() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[1].kind = "peasant".into();
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.pops[0].stock[oats] = 0;
        place.buildings[farm].stock[oats] = 12;
        let mut stage = PlaceAssetStage::snapshot(&place).unwrap();
        assert_eq!(
            stage.draw_good(
                &mut place,
                0,
                oats,
                5,
                &std::collections::BTreeMap::default()
            ),
            Some(5)
        );
        assert_eq!(
            stage.draw_good(
                &mut place,
                0,
                oats,
                5,
                &std::collections::BTreeMap::default()
            ),
            Some(1)
        );
        assert_eq!(place.buildings[farm].stock[oats], 6);

        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[1].kind = "peasant".into();
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.pops[0].stock[oats] = 2;
        place.buildings[farm].stock[oats] = 12;
        let house = crate::swap_tests::storehouse(&rules, &mut place);
        crate::swap_tests::account(&mut place, house, 0, oats, 4);
        crate::swap_tests::account(&mut place, house, 1, oats, 9);
        let mut stage = PlaceAssetStage::snapshot(&place).unwrap();
        assert_eq!(
            stage.draw_good(
                &mut place,
                0,
                oats,
                11,
                &std::collections::BTreeMap::default()
            ),
            Some(11)
        );
        assert_eq!(place.pops[0].stock[oats], 0);
        assert_eq!(place.buildings[farm].stock[oats], 6);
        let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
        assert_eq!(
            (
                accounts.pops[0][oats],
                accounts.pops[1][oats],
                place.buildings[house].stock[oats]
            ),
            (1, 9, 10)
        );
    }

    #[test]
    fn ck517_shared_barn_deposit_and_contract_receipt_follow_held_shares() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.kind = "peasant".into();
            pop.workers = if index == 0 { 75 } else { 25 };
            pop.dependents = 0;
            pop.stock.fill(0);
            pop.consumption.pantry_kcal.fill(0);
            pop.consumption.food_history = crate::food_energy::FoodHistory::default();
            pop.consumption.food_out_history = crate::food_energy::FoodHistory::default();
        }
        place.pops[0].stock[oats] = 4;
        let start = crate::StorageStart {
            kind: "barn".into(),
            levels: 1,
            owner_type: "peasant".into(),
            method: "timber_wattle".into(),
        };
        let mut barn = crate::opening_storage(&rules, &place.pops, &start, "test", 0).unwrap();
        assert!(barn.employment[0].add_sex_job("keepers", crate::population::Sex::Man, 1));
        barn.stock[oats] = 4;
        place.buildings.push(barn);
        for pop in &mut place.pops {
            pop.employment.push(crate::Employment::default());
        }
        let shares = vec![vec![750, 250]];
        let held = |place: &crate::PlaceState, pop| {
            crate::food_energy::held_kcal(&rules, place, pop, &shares).unwrap()
        };
        assert_eq!(
            held(&place, 0),
            num_rational::BigRational::from_integer(284_200.into())
        );
        assert_eq!(
            held(&place, 1),
            num_rational::BigRational::from_integer(40_600.into())
        );
        place.pops[0].stock[oats] -= 4;
        assert_eq!(
            crate::route_pop_surplus(&rules, &mut place.pops, &mut place.buildings, 0, oats, 4)
                .unwrap(),
            0
        );
        assert_eq!(
            held(&place, 0),
            num_rational::BigRational::from_integer(243_600.into())
        );
        assert_eq!(
            held(&place, 1),
            num_rational::BigRational::from_integer(81_200.into())
        );
        assert!(
            place
                .pops
                .iter()
                .all(|pop| pop.consumption.food_history.expected_kcal() == 0
                    && pop.consumption.food_out_history.expected_kcal() == 0)
        );
        place.pops[0].stock[oats] =
            crate::pop_store_accepts(&rules, 75, &place.pops[0].stock, oats, u64::MAX).unwrap();
        let stage = PlaceAssetStage::snapshot(&place).unwrap();
        let receipt = stage
            .receive_good(&rules, &mut place, 0, oats, 2, false)
            .unwrap();
        assert_eq!((receipt.held, receipt.unplaced), (2, 0));
        assert_eq!(place.buildings[0].stock[oats], 10);
        assert_eq!(
            place.pops[0].consumption.food_history.expected_kcal(),
            60_900
        );
        assert_eq!(
            place.pops[1].consumption.food_history.expected_kcal(),
            20_300
        );
    }

    #[test]
    fn ck517_contract_receipt_in_shared_building_splits_kcal_not_units() {
        let rules = crate::fixtures::rules();
        let barley = crate::fixtures::good(&rules, "barley");
        let mut place = crate::fixtures::place(&rules, 2);
        for pop in &mut place.pops {
            pop.kind = "peasant".into();
            pop.workers = 1;
            pop.dependents = 0;
            pop.stock.fill(0);
            pop.consumption.food_history = crate::food_energy::FoodHistory::default();
        }
        let (_, capacity) = crate::pop_store_limits(&rules, 1, barley).unwrap();
        place.pops[0].stock[barley] =
            u64::try_from(capacity / u128::from(rules.goods[barley].volume_ml)).unwrap();
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 100);
        place.buildings[farm].method_levels[0] = 100;
        crate::swap_tests::own(&mut place, farm, 0, 2);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        let stage = PlaceAssetStage::snapshot(&place).unwrap();
        let receipt = stage
            .receive_good(&rules, &mut place, 0, barley, 3, false)
            .unwrap();
        assert_eq!((receipt.held, receipt.unplaced), (3, 0));
        assert_eq!(place.buildings[farm].stock[barley], 3);
        assert_eq!(
            place.pops[0].consumption.food_history.expected_kcal(),
            135_268
        );
        assert_eq!(
            place.pops[1].consumption.food_history.expected_kcal(),
            67_532
        );
    }

    #[test]
    fn contract_storehouse_debit_and_receipt_keep_accounts_equal_to_stock() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[1].workers = 1;
        place.pops[1].dependents = 0;
        let (_, capacity) = crate::pop_store_limits(&rules, 1, oats).unwrap();
        place.pops[1].stock[oats] =
            u64::try_from(capacity / u128::from(rules.goods[oats].volume_ml)).unwrap();
        let house = crate::swap_tests::storehouse(&rules, &mut place);
        crate::swap_tests::own(&mut place, house, 1, 1);
        crate::swap_tests::account(&mut place, house, 0, oats, 10);
        crate::swap_tests::account(&mut place, house, 1, oats, 3);
        let mut stage = PlaceAssetStage::snapshot(&place).unwrap();
        assert_eq!(
            stage.draw_good(&mut place, 0, oats, 6, &std::collections::BTreeMap::new()),
            Some(6)
        );
        let received = stage
            .receive_good(&rules, &mut place, 1, oats, 6, false)
            .unwrap();
        assert_eq!((received.held, received.unplaced), (6, 0));
        let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
        assert_eq!(
            (
                accounts.pops[0][oats],
                accounts.pops[1][oats],
                accounts.communal[oats]
            ),
            (4, 9, 0)
        );
        assert_eq!(place.buildings[house].stock[oats], 13);
    }

    #[test]
    fn contract_animals_move_between_owned_building_herds() {
        let rules = crate::fixtures::herd_rules();
        let mut source = crate::fixtures::place(&rules, 1);
        source.id = "source".into();
        source.pops[0].id = 11;
        let from = crate::swap_tests::cattle_farm(&rules, &mut source, 10, &[(0, 1)]);
        let mut destination = crate::fixtures::place(&rules, 1);
        destination.id = "destination".into();
        destination.pops[0].id = 22;
        let to = crate::swap_tests::cattle_farm(&rules, &mut destination, 0, &[(0, 1)]);
        let state = crate::fixtures::world(vec![source, destination]);
        let book = ContractBook::default();
        let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
        assert_eq!(world.transfer(11, 22, Resource::Herd(0), 3), Ok(3));
        assert_eq!(world.state.places[0].buildings[from].herds[0], 7);
        assert_eq!(world.state.places[1].buildings[to].herds[0], 3);
    }

    #[test]
    fn contract_cannot_draw_food_held_by_a_trade_job() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut source = crate::fixtures::place(&rules, 1);
        source.id = "source".into();
        source.pops[0].id = 11;
        let mut held = vec![0; rules.goods.len()];
        held[oats] = 10;
        source.trade.jobs.push(crate::Job {
            number: 1,
            pop: 0,
            kind: crate::JobKind::Held {
                origin: vec![0; rules.herd_species.len()],
            },
            made: 0,
            need_goods: vec![0; rules.goods.len()],
            need_animals: vec![0; rules.herd_species.len()],
            stock: held,
            animals: vec![0; rules.herd_species.len()],
            fleece: std::collections::BTreeMap::new(),
            hands: None,
            given_up: Some(0),
        });
        let mut receiver = crate::fixtures::place(&rules, 1);
        receiver.id = "receiver".into();
        receiver.pops[0].id = 22;
        let state = crate::fixtures::world(vec![source, receiver]);
        let mut world = WorldAssets::new(&rules, &state, &ContractBook::default(), 0).unwrap();
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        assert_eq!(world.available(11, resource), Ok(0));
        assert_eq!(world.transfer(11, 22, resource, 10), Ok(0));
        assert_eq!(world.state.places[0].trade.jobs[0].stock[oats], 10);
    }

    #[test]
    fn contract_cannot_draw_an_expeditions_cargo() {
        let mut rules = crate::fixtures::herd_rules();
        let barley = crate::fixtures::good(&rules, "barley");
        let mut state = crate::expedition_tests::two_places(&mut rules);
        for (place_index, place) in state.places.iter_mut().enumerate() {
            for (pop_index, pop) in place.pops.iter_mut().enumerate() {
                pop.id = u64::try_from(place_index * 10 + pop_index + 1).unwrap();
            }
        }
        let now = GameTime::from_date(date(768, 3, 10)).unwrap().hours();
        state
            .order_trade(
                &rules,
                0,
                0,
                crate::expedition_tests::the_plan(&rules, 6, 5),
                now,
            )
            .unwrap();
        crate::trade::start_ready(&rules, &mut state.places[0], &mut state.trade, now, true)
            .unwrap();
        assert_eq!(state.places[0].trade.expeditions[0].cargo[barley], 10);
        state.places[0].pops[0].stock[barley] = 0;
        let mut world = WorldAssets::new(&rules, &state, &ContractBook::default(), now).unwrap();
        let resource = Resource::Good(u32::try_from(barley).unwrap());
        assert_eq!(world.available(1, resource), Ok(0));
        assert_eq!(world.transfer(1, 11, resource, 10), Ok(0));
        assert_eq!(world.state.places[0].trade.expeditions[0].cargo[barley], 10);
    }

    #[test]
    fn estate_capture_preserves_private_balances_and_caps_locks_by_physical_remainder() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[0].stock[oats] = 2;
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        place.buildings[farm].stock[oats] = 12;
        let house = crate::swap_tests::storehouse(&rules, &mut place);
        crate::swap_tests::account(&mut place, house, 0, oats, 4);
        crate::swap_tests::account(&mut place, house, 1, oats, 9);
        let good = u32::try_from(oats).unwrap();
        let farm_slot = u32::try_from(farm).unwrap();
        let existing = BTreeMap::from([((farm_slot, Resource::Good(good)), 8)]);
        let mut shares = vec![0; place.buildings.len()];
        shares[farm] = 500;
        let hold = EstateHold::capture(&place, 0, &shares, &existing).unwrap();
        assert_eq!(hold.pop, 42);
        assert_eq!(hold.owner_shares[&farm_slot], 500);
        assert_eq!(hold.personal[&good], 2);
        assert_eq!(hold.buildings[&farm_slot][&Resource::Good(good)], 4);
        assert_eq!(hold.accounts[&u32::try_from(house).unwrap()][&good], 4);
        assert_eq!(place.buildings[farm].stock[oats], 12);
        assert_eq!(
            EstateHold::from_bytes(&hold.to_bytes().unwrap()).unwrap(),
            hold
        );
        assert_eq!(
            EstateHold::living_shares(&[600, 400], &[300]),
            Some(vec![420, 280])
        );
        assert_eq!(EstateHold::living_shares(&[1000], &[500]), Some(vec![500]));
        assert_eq!(EstateHold::living_shares(&[1000], &[700, 400]), None);
    }

    #[test]
    fn storehouse_estate_ownership_locks_only_the_communal_account() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        let house = crate::swap_tests::storehouse(&rules, &mut place);
        crate::swap_tests::account(&mut place, house, 1, oats, 15);
        place.buildings[house]
            .storehouse_accounts
            .as_mut()
            .unwrap()
            .communal[oats] = 5;
        place.buildings[house].stock[oats] += 5;
        let mut shares = vec![0; place.buildings.len()];
        shares[house] = 1000;
        let house_slot = u32::try_from(house).unwrap();
        let good = u32::try_from(oats).unwrap();
        let mut hold = EstateHold::capture(&place, 0, &shares, &BTreeMap::new()).unwrap();
        assert_eq!(hold.buildings[&house_slot][&Resource::Good(good)], 5);
        assert!(!hold.accounts.contains_key(&house_slot));
        let mut book = ContractBook::default();
        book.estates.insert(42, hold.clone());
        let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
        assert_eq!(
            locks.building_available(house, Resource::Good(good), 5),
            Some(0)
        );
        assert_eq!(locks.account_available(house, 1, oats, 15), Some(15));
        assert_eq!(
            locks.building_available(house, Resource::Good(good), 4),
            None
        );
        let available = locks.supply_view(&place).unwrap();
        assert_eq!(available.buildings[house].stock[oats], 15);
        assert_eq!(
            available.buildings[house]
                .storehouse_accounts
                .as_ref()
                .unwrap()
                .pops[1][oats],
            15
        );
        assert_eq!(place.buildings[house].stock[oats], 20);
        assert_eq!(
            place.buildings[house]
                .storehouse_accounts
                .as_ref()
                .unwrap()
                .pops[1][oats],
            15
        );
        assert_eq!(place.buildings[house].stock[oats], 20);
        let earlier = BTreeMap::from([((house_slot, Resource::Good(good)), 3)]);
        let capped = EstateHold::capture(&place, 0, &shares, &earlier).unwrap();
        assert_eq!(capped.buildings[&house_slot][&Resource::Good(good)], 2);
        let mut with_private = place.clone();
        crate::swap_tests::account(&mut with_private, house, 0, oats, 4);
        let mut both = EstateHold::capture(&with_private, 0, &shares, &BTreeMap::new()).unwrap();
        assert_eq!(both.draw_good(&mut with_private, good, 6), Some(6));
        let both_accounts = with_private.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap();
        assert_eq!(
            (
                both_accounts.communal[oats],
                both_accounts.pops[0][oats],
                both_accounts.pops[1][oats]
            ),
            (0, 3, 15)
        );
        assert_eq!(with_private.buildings[house].stock[oats], 18);
        assert_eq!(hold.draw_good(&mut place, good, 10), Some(5));
        let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
        assert_eq!(accounts.communal[oats], 0);
        assert_eq!(accounts.pops[1][oats], 15);
        assert_eq!(place.buildings[house].stock[oats], 15);
        assert_eq!(hold.draw_good(&mut place, good, 1), Some(0));
    }

    #[test]
    fn storehouse_fee_cannot_debit_held_accounts_or_communal_stock() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[1].id = 99;
        let house = crate::swap_tests::storehouse(&rules, &mut place);
        crate::swap_tests::account(&mut place, house, 0, oats, 50);
        crate::swap_tests::account(&mut place, house, 1, oats, 100);
        place.buildings[house]
            .storehouse_accounts
            .as_mut()
            .unwrap()
            .communal[oats] = 100;
        place.buildings[house].stock[oats] += 100;
        place.buildings[house].fee_carries = vec![vec![0; rules.goods.len()]; 3];
        place.buildings[house].fee_carries[0][oats] = 600;
        let hold = EstateHold::capture(&place, 0, &[1000], &BTreeMap::new()).unwrap();
        let mut book = ContractBook::default();
        book.estates.insert(42, hold);
        place.buildings[house]
            .storehouse_accounts
            .as_mut()
            .unwrap()
            .communal[oats] += 200;
        place.buildings[house].stock[oats] += 200;
        let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let mut ledger = crate::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        crate::pay_storehouse_fee_with_locks(
            &rules,
            &place.id,
            &place.prices_milli,
            0,
            768,
            &mut place.pops,
            &mut place.buildings,
            house,
            &mut place.counters,
            &mut ledger,
            &locks,
        )
        .unwrap();
        let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
        assert_eq!(
            (
                accounts.pops[0][oats],
                accounts.pops[1][oats],
                accounts.communal[oats]
            ),
            (50, 99, 298)
        );
        assert_eq!(place.buildings[house].stock[oats], 447);
        assert_eq!(place.buildings[house].fee_carries[0][oats], 600);
        assert_eq!(place.buildings[house].fee_carries[2][oats], 0);
        assert_eq!(PlaceEstateLocks::snapshot(&place, &book).unwrap(), locks);
    }

    #[test]
    fn payday_uses_only_unlocked_communal_stock_and_keeps_private_accounts() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[1].id = 99;
        let house = crate::swap_tests::storehouse(&rules, &mut place);
        crate::swap_tests::account(&mut place, house, 1, oats, 15);
        place.buildings[house]
            .storehouse_accounts
            .as_mut()
            .unwrap()
            .communal[oats] = 5;
        place.buildings[house].stock[oats] += 5;
        let hold = EstateHold::capture(&place, 0, &[1000], &BTreeMap::new()).unwrap();
        let mut book = ContractBook::default();
        book.estates.insert(42, hold);
        place.buildings[house]
            .storehouse_accounts
            .as_mut()
            .unwrap()
            .communal[oats] += 7;
        place.buildings[house].stock[oats] += 7;
        let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let prices = place.prices_milli.clone();
        let mut claims = vec![0, prices[oats] * 100];
        let mut output = vec![0; rules.goods.len()];
        let mut overflow = Vec::new();
        let mut output_lots = crate::food_credit::output_lots(&rules, None, &output, None).unwrap();
        crate::settle_claim_class_with_locks(
            &rules,
            &prices,
            &mut place.pops,
            &mut place.buildings[house],
            &mut output,
            &mut claims,
            true,
            house,
            &mut overflow,
            &locks,
            &[0, 1000],
            &mut output_lots,
        )
        .unwrap();
        let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
        assert_eq!((accounts.communal[oats], accounts.pops[1][oats]), (5, 15));
        assert_eq!(place.buildings[house].stock[oats], 20);
        assert_eq!(place.pops[1].stock[oats], 7);
    }

    #[test]
    fn ck517_storehouse_estate_settlement_keeps_living_private_account() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 3);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
            pop.stock.fill(0);
            pop.consumption.pantry_kcal.fill(0);
            pop.consumption.food_history = crate::food_energy::FoodHistory::default();
        }
        let house = crate::swap_tests::storehouse(&rules, &mut place);
        crate::swap_tests::own(&mut place, house, 0, 1);
        crate::swap_tests::account(&mut place, house, 2, oats, 15);
        place.buildings[house]
            .storehouse_accounts
            .as_mut()
            .unwrap()
            .communal[oats] = 5;
        place.buildings[house].stock[oats] += 5;
        let mut book = ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        book.insert(Contract {
            kind: "loan".into(),
            parties: [1, 3],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                term: OrderedBundle::default(),
                final_payment: std::collections::BTreeMap::from([(resource, 3)]).into(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        })
        .unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        crate::swap_tests::own(&mut place, house, 0, 0);
        crate::swap_tests::own(&mut place, house, 1, 1);
        let mut world = crate::fixtures::world(vec![place]);
        world.contracts = book;
        world = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
        crate::rehydrate_market_prices(&rules, &mut world).unwrap();
        let locks = PlaceEstateLocks::snapshot(&world.places[0], &world.contracts).unwrap();
        let supply = locks.supply_view(&world.places[0]).unwrap();
        let shares = vec![vec![0, 1000, 0]];
        assert_eq!(
            crate::food_energy::held_kcal(&rules, &supply, 1, &shares).unwrap(),
            num_rational::BigRational::from_integer(0.into())
        );
        assert_eq!(
            crate::food_energy::held_kcal(&rules, &supply, 2, &shares).unwrap(),
            num_rational::BigRational::from_integer(609_000.into())
        );
        run_noon_stage(
            &rules,
            &mut world,
            date(768, 2, 1),
            &std::collections::BTreeMap::new(),
            0,
        )
        .unwrap();
        let place = &world.places[0];
        let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
        assert_eq!(
            (
                accounts.communal[oats],
                accounts.pops[2][oats],
                place.buildings[house].stock[oats]
            ),
            (2, 15, 17)
        );
        assert_eq!(
            crate::food_energy::held_kcal(&rules, place, 1, &shares).unwrap(),
            num_rational::BigRational::from_integer(81_200.into())
        );
        assert_eq!(
            place.pops[2].consumption.food_history.expected_kcal(),
            121_800
        );
        assert_eq!(place.pops[1].consumption.food_history.expected_kcal(), 0);
    }

    #[test]
    fn estate_closeout_collects_communal_lock_without_taking_another_account() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[1].id = 99;
        place.pops[0].stock[oats] = 0;
        place.pops[1].stock[oats] = 0;
        let house = crate::swap_tests::storehouse(&rules, &mut place);
        crate::swap_tests::account(&mut place, house, 1, oats, 15);
        place.buildings[house]
            .storehouse_accounts
            .as_mut()
            .unwrap()
            .communal[oats] = 5;
        place.buildings[house].stock[oats] += 5;
        let mut shares = vec![0; place.buildings.len()];
        shares[house] = 1000;
        let hold = EstateHold::capture(&place, 0, &shares, &BTreeMap::new()).unwrap();
        let mut book = ContractBook::default();
        book.estates.insert(42, hold.clone());
        let state = crate::fixtures::world(vec![place]);
        let world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
        let mut assets = EstateAssets { world, hold };
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        let direction = Direction {
            given_value: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            final_payment: BTreeMap::from([(resource, 10)]).into(),
            term: OrderedBundle::default(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        };
        let price = assets.unit_value(42, resource).unwrap();
        assert_eq!(
            settle_estate_direction(&mut assets, 42, 99, &direction),
            Ok(5 * price)
        );
        let place = &assets.world.state.places[0];
        let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
        assert_eq!(accounts.communal[oats], 0);
        assert!(accounts.pops[1][oats] >= 15);
        assert_eq!(place.pops[1].stock[oats] + accounts.pops[1][oats], 20);
    }

    #[test]
    fn held_borrower_contract_collects_only_its_estate_and_ends_without_credit_change() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut borrower = crate::fixtures::place(&rules, 1);
        borrower.id = "borrower".into();
        borrower.pops[0].id = 42;
        borrower.pops[0].stock[oats] = 4;
        let hold = EstateHold::capture(&borrower, 0, &[], &BTreeMap::new()).unwrap();
        let mut lender = crate::fixtures::place(&rules, 1);
        lender.id = "lender".into();
        lender.pops[0].id = 99;
        let mut state = crate::fixtures::world(vec![borrower, lender]);
        let mut book = ContractBook::default();
        book.estates.insert(42, hold);
        book.credit.insert(99, Credit::new(500).unwrap());
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        book.insert(Contract {
            kind: "loan".into(),
            parties: [42, 99],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                final_payment: BTreeMap::from([(resource, 10)]).into(),
                term: OrderedBundle::default(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        })
        .unwrap();
        let mut assets = WorldAssets::new(&rules, &state, &book, 0).unwrap();
        let mut stage_book = book.clone();
        settle_held_contracts_in_world(&mut assets, &mut stage_book).unwrap();
        let mut full_stage = WorldAssets::new(&rules, &state, &book, 0).unwrap();
        let mut full_book = book.clone();
        settle_existing_in_world(
            &mut full_stage,
            &mut full_book,
            date(768, 2, 1),
            &[],
            &[],
            10,
            12,
        )
        .unwrap();
        assert!(full_book.estates.is_empty());
        assert!(full_book.records.is_empty());
        assert_eq!(full_stage.state.places[1].pops[0].stock[oats], 4);
        settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
        assert_eq!(assets.state, state);
        assert_eq!(stage_book, book);
        assert!(book.records.is_empty());
        assert_eq!(book.credit[&99].value(), 500);
        assert_eq!(state.places[0].pops[0].stock[oats], 0);
        assert_eq!(state.places[1].pops[0].stock[oats], 4);
        assert_eq!(book.estates[&42].personal[&u32::try_from(oats).unwrap()], 0);
    }

    #[test]
    fn keeper_debt_payday_holds_receipts_until_all_debtors_have_paid() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 3);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
        }
        place.pops[0].stock[oats] = 10;
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        place.month_food_reference = Some(FoodReference {
            price_milli: 20_000,
            kcal: 72_000,
        });
        place.prices_milli[oats] = 1_000;
        let mut state = crate::fixtures::world(vec![place]);
        for pop in [1, 2, 3] {
            state
                .contracts
                .credit
                .insert(pop, Credit::new(500).unwrap());
        }
        state
            .contracts
            .add_keeper_debt(2, 1, date(768, 1, 1), 10_000)
            .unwrap();
        let second = state
            .contracts
            .add_keeper_debt(3, 2, date(768, 1, 1), 10_000)
            .unwrap();
        state.contracts.years.clear();
        let prices = state
            .places
            .iter()
            .map(|place| place.prices_milli.clone())
            .collect::<Vec<_>>();
        let before_out = state.places[0].pops[0]
            .consumption
            .food_out_history
            .expected_kcal();
        let before_in = state.places[0].pops[1]
            .consumption
            .food_history
            .expected_kcal();
        pay_keeper_debts(&rules, &mut state, date(768, 2, 1), &prices).unwrap();
        assert_eq!(
            state.places[0].pops[0]
                .consumption
                .food_out_history
                .expected_kcal()
                - before_out,
            406_000
        );
        assert_eq!(
            state.places[0].pops[1]
                .consumption
                .food_history
                .expected_kcal()
                - before_in,
            406_000
        );
        assert_eq!(state.places[0].pops[0].stock[oats], 0);
        assert_eq!(state.places[0].pops[1].stock[oats], 10);
        assert_eq!(state.places[0].pops[2].stock[oats], 0);
        assert_eq!(
            state.contracts.keeper_debts[&second].principal_milli,
            10_000
        );
        assert_eq!(state.contracts.credit[&1].value(), 510);
        assert!(state.contracts.years[&1].owed && !state.contracts.years[&1].short);
        assert!(state.contracts.years[&2].owed && state.contracts.years[&2].short);
    }

    #[test]
    fn keeper_debt_payday_holds_cross_place_receipts_before_other_debts() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut first = crate::fixtures::place(&rules, 1);
        first.id = "first".into();
        first.pops[0].id = 1;
        first.pops[0].stock[oats] = 10;
        first.month_food_reference = Some(FoodReference {
            price_milli: 20_000,
            kcal: 72_000,
        });
        first.prices_milli[oats] = 1_000;
        let mut second = crate::fixtures::place(&rules, 2);
        second.id = "second".into();
        second.pops[0].id = 2;
        second.pops[1].id = 3;
        second.prices_milli[oats] = 1_000;
        let mut state = crate::fixtures::world(vec![first, second]);
        for pop in [1, 2, 3] {
            state
                .contracts
                .credit
                .insert(pop, Credit::new(500).unwrap());
        }
        state
            .contracts
            .add_keeper_debt(2, 1, date(768, 1, 1), 10_000)
            .unwrap();
        let second_debt = state
            .contracts
            .add_keeper_debt(3, 2, date(768, 1, 1), 10_000)
            .unwrap();
        let prices = state
            .places
            .iter()
            .map(|place| place.prices_milli.clone())
            .collect::<Vec<_>>();
        let mut reversed = state.clone();
        reversed.places.reverse();
        let mut reversed_prices = prices.clone();
        reversed_prices.reverse();
        pay_keeper_debts(&rules, &mut state, date(768, 2, 1), &prices).unwrap();
        pay_keeper_debts(&rules, &mut reversed, date(768, 2, 1), &reversed_prices).unwrap();
        assert_eq!(state.places[1].pops[0].stock[oats], 10);
        assert_eq!(state.places[1].pops[1].stock[oats], 0);
        assert_eq!(
            state.contracts.keeper_debts[&second_debt].principal_milli,
            10_000
        );
        reversed.places.reverse();
        assert_eq!(
            state, reversed,
            "place order cannot change held debt receipts"
        );
    }

    #[test]
    fn keeper_wages_use_personal_stock_and_charge_one_pair_once() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 1;
        place.pops[1].id = 2;
        place.pops[0].stock[oats] = 10;
        place.prices_milli[oats] = 1_000;
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        place.buildings[farm].stock[oats] = 10;
        let mut state = crate::fixtures::world(vec![place]);
        state.contracts.credit.insert(1, Credit::new(500).unwrap());
        state.contracts.credit.insert(2, Credit::new(500).unwrap());
        let prices = state
            .places
            .iter()
            .map(|place| place.prices_milli.clone())
            .collect::<Vec<_>>();
        state.places[0].prices_milli[oats] = 2_000;
        let before_out = state.places[0].pops[0]
            .consumption
            .food_out_history
            .expected_kcal();
        let before_in = state.places[0].pops[1]
            .consumption
            .food_history
            .expected_kcal();
        pay_keeper_wages(
            &rules,
            &mut state,
            date(768, 1, 1),
            &[(1, 2, 10_000), (1, 2, 10_000)],
            &prices,
        )
        .unwrap();
        assert_eq!(
            state.places[0].pops[0]
                .consumption
                .food_out_history
                .expected_kcal()
                - before_out,
            406_000
        );
        assert_eq!(
            state.places[0].pops[1]
                .consumption
                .food_history
                .expected_kcal()
                - before_in,
            406_000
        );
        assert_eq!(state.places[0].pops[0].stock[oats], 0);
        assert_eq!(state.places[0].pops[1].stock[oats], 10);
        assert_eq!(state.places[0].buildings[farm].stock[oats], 10);
        assert_eq!(state.contracts.credit[&1].value(), 475);
        assert_eq!(
            state
                .contracts
                .keeper_debts
                .values()
                .next()
                .unwrap()
                .principal_milli,
            10_000
        );
    }

    #[test]
    fn held_keeper_debt_deliveries_use_creation_order_and_receiver_overflow() {
        let mut rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let barley = crate::fixtures::good(&rules, "barley");
        for good in [oats, barley] {
            rules.goods[good].volume_ml = 720_000;
            rules.goods[good].pop_limit_milli = 1_000;
            rules.goods[good].stacked_outside = false;
        }
        let mut places = (0..3)
            .map(|index| {
                let mut place = crate::fixtures::place(&rules, 1);
                place.id = format!("place-{index}");
                place.pops[0].id = u64::try_from(index + 1).unwrap();
                place.pops[0].workers = 1;
                place.pops[0].dependents = 0;
                place.pops[0].stock.fill(0);
                place.prices_milli[oats] = 1_000;
                place.prices_milli[barley] = 1_000;
                place.month_food_reference = Some(FoodReference {
                    price_milli: 20_000,
                    kcal: 72_000,
                });
                place
            })
            .collect::<Vec<_>>();
        places[0].pops[0].stock[oats] = 1;
        places[1].pops[0].stock[barley] = 1;
        let mut state = crate::fixtures::world(places);
        for id in [1, 2, 3] {
            state.contracts.credit.insert(id, Credit::new(500).unwrap());
        }
        state
            .contracts
            .add_keeper_debt(3, 1, date(768, 1, 1), 1_000)
            .unwrap();
        state
            .contracts
            .add_keeper_debt(3, 2, date(768, 1, 1), 1_000)
            .unwrap();
        let prices = state
            .places
            .iter()
            .map(|place| place.prices_milli.clone())
            .collect::<Vec<_>>();
        let debtor_out = state.places[1].pops[0]
            .consumption
            .food_out_history
            .expected_kcal();
        let recipient_in = state.places[2].pops[0]
            .consumption
            .food_history
            .expected_kcal();
        let mut reversed = state.clone();
        reversed.places.reverse();
        let mut reversed_prices = prices.clone();
        reversed_prices.reverse();
        pay_keeper_debts(&rules, &mut state, date(768, 2, 1), &prices).unwrap();
        pay_keeper_debts(&rules, &mut reversed, date(768, 2, 1), &reversed_prices).unwrap();
        assert_eq!(state.places[2].pops[0].stock[oats], 1);
        assert_eq!(state.places[2].pops[0].stock[barley], 0);
        assert_eq!(state.places[2].counters.current.lost[barley], 1);
        assert_eq!(
            state.places[1].pops[0]
                .consumption
                .food_out_history
                .expected_kcal()
                - debtor_out,
            67_600
        );
        assert_eq!(
            state.places[2].pops[0]
                .consumption
                .food_history
                .expected_kcal()
                - recipient_in,
            40_600
        );
        assert!(state.contracts.keeper_debts.is_empty());
        reversed.places.reverse();
        assert_eq!(state, reversed);
    }

    #[test]
    fn keeper_debt_size_rewards_and_january_flags_use_the_correct_year() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 3);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
            pop.workers = if index == 2 { 100 } else { 30 };
            pop.dependents = 0;
            pop.stock.fill(0);
        }
        place.pops[0].stock[oats] = 11;
        place.pops[1].stock[oats] = 91;
        place.prices_milli[oats] = 1_000;
        place.month_food_reference = Some(FoodReference {
            price_milli: 6_000,
            kcal: 72_000,
        });
        let mut state = crate::fixtures::world(vec![place]);
        for id in [1, 2, 3] {
            state.contracts.credit.insert(id, Credit::new(500).unwrap());
        }
        state.contracts.begin_year(768).unwrap();
        state
            .contracts
            .add_keeper_debt(3, 1, date(769, 1, 1), 10_000)
            .unwrap();
        state
            .contracts
            .add_keeper_debt(3, 2, date(769, 1, 1), 90_000)
            .unwrap();
        state.contracts.begin_year(769).unwrap();
        assert_eq!(state.contracts.credit[&1].value(), 500);
        assert_eq!(state.contracts.credit[&2].value(), 500);
        let prices = vec![state.places[0].prices_milli.clone()];
        pay_keeper_debts(&rules, &mut state, date(769, 2, 1), &prices).unwrap();
        assert_eq!(state.contracts.credit[&1].value(), 501);
        assert_eq!(state.contracts.credit[&2].value(), 510);
        assert!(state.contracts.years[&1].owed && !state.contracts.years[&1].short);
        assert!(state.contracts.years[&2].owed && !state.contracts.years[&2].short);
        pay_keeper_wages(
            &rules,
            &mut state,
            date(770, 1, 1),
            &[(1, 3, 1_000), (2, 3, 1_000)],
            &prices,
        )
        .unwrap();
        state.contracts.begin_year(770).unwrap();
        assert_eq!(state.contracts.credit[&1].value(), 506);
        assert_eq!(state.contracts.credit[&2].value(), 515);
    }

    #[test]
    fn merged_keeper_debt_reward_includes_both_saved_payment_histories() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 2;
        place.pops[0].workers = 1;
        place.pops[0].dependents = 0;
        place.pops[0].stock.fill(0);
        place.pops[0].stock[oats] = 7;
        place.pops[1].id = 3;
        place.prices_milli[oats] = 1_000;
        place.month_food_reference = Some(FoodReference {
            price_milli: 20_000,
            kcal: 72_000,
        });
        let mut state = crate::fixtures::world(vec![place]);
        for id in [1, 2, 3] {
            state.contracts.credit.insert(id, Credit::new(500).unwrap());
        }
        let old = state
            .contracts
            .add_keeper_debt(3, 1, date(768, 1, 1), 6_000)
            .unwrap();
        let other = state
            .contracts
            .add_keeper_debt(3, 2, date(768, 1, 1), 4_000)
            .unwrap();
        state
            .contracts
            .keeper_debts
            .get_mut(&old)
            .unwrap()
            .repay(2_000)
            .unwrap();
        state
            .contracts
            .keeper_debts
            .get_mut(&other)
            .unwrap()
            .repay(1_000)
            .unwrap();
        state.contracts.merge_full(1, 2, 1, 1).unwrap();
        assert_eq!(state.contracts.keeper_debts[&old].principal_milli, 7_000);
        assert_eq!(
            state.contracts.keeper_debts[&old].given_value,
            3_000_000_000
        );
        let mut bytes = Vec::new();
        state.contracts.encode(&mut bytes).unwrap();
        state.contracts = ContractBook::decode(&mut Reader::new(&bytes)).unwrap();
        let prices = vec![state.places[0].prices_milli.clone()];
        pay_keeper_debts(&rules, &mut state, date(768, 2, 1), &prices).unwrap();
        assert!(state.contracts.keeper_debts.is_empty());
        assert_eq!(state.contracts.credit[&2].value(), 510);
    }

    #[test]
    fn old_keeper_debt_is_visited_once_before_new_wage_shortfalls() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 3);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
            pop.stock.fill(0);
        }
        place.pops[0].stock[oats] = 10;
        place.prices_milli[oats] = 1_000;
        let mut state = crate::fixtures::world(vec![place]);
        for id in [1, 2, 3] {
            state.contracts.credit.insert(id, Credit::new(500).unwrap());
        }
        let old = state
            .contracts
            .add_keeper_debt(2, 1, date(768, 1, 1), 20_000)
            .unwrap();
        state.contracts.years.clear();
        let prices = vec![state.places[0].prices_milli.clone()];
        pay_keeper_debts(&rules, &mut state, date(768, 2, 1), &prices).unwrap();
        assert_eq!(state.contracts.keeper_debts[&old].principal_milli, 10_000);
        pay_keeper_wages(
            &rules,
            &mut state,
            date(768, 2, 1),
            &[(1, 2, 10_000), (1, 3, 10_000)],
            &prices,
        )
        .unwrap();
        assert_eq!(state.contracts.keeper_debts[&old].principal_milli, 20_000);
        assert_eq!(state.contracts.keeper_debts.len(), 2);
        assert_eq!(
            state
                .contracts
                .keeper_debts
                .values()
                .map(|debt| debt.principal_milli)
                .sum::<u128>(),
            30_000
        );
        assert_eq!(state.contracts.credit[&1].value(), 400);
        assert!(state.contracts.years[&1].owed && state.contracts.years[&1].short);
    }

    #[test]
    fn keeper_wages_follow_building_order_and_book_the_later_shortfall() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 3);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
            pop.stock.fill(0);
        }
        place.pops[0].stock[oats] = 1;
        place.prices_milli[oats] = 1_000;
        let mut state = crate::fixtures::world(vec![place]);
        for id in [1, 2, 3] {
            state.contracts.credit.insert(id, Credit::new(500).unwrap());
        }
        let prices = vec![state.places[0].prices_milli.clone()];
        pay_keeper_wages(
            &rules,
            &mut state,
            date(768, 4, 1),
            &[(1, 2, 1_000), (1, 3, 1_000)],
            &prices,
        )
        .unwrap();
        assert_eq!(state.places[0].pops[0].stock[oats], 0);
        assert_eq!(state.places[0].pops[1].stock[oats], 1);
        assert_eq!(state.places[0].pops[2].stock[oats], 0);
        assert_eq!(state.contracts.credit[&1].value(), 450);
        let (&number, debt) = state.contracts.keeper_debts.iter().next().unwrap();
        assert_eq!(state.contracts.keeper_debts.len(), 1);
        assert_eq!(state.contracts.records[&number].parties, [3, 1]);
        assert_eq!(debt.principal_milli, 1_000);
    }

    #[test]
    fn keeper_debt_is_cancelled_when_its_creditor_dies() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 1;
        place.pops[1].id = 2;
        place.pops[1].stock[oats] = 10;
        let mut book = ContractBook::default();
        book.add_keeper_debt(1, 2, date(768, 1, 1), 10_000).unwrap();
        book.capture_estate(&place, 0).unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        let mut state = crate::fixtures::world(vec![place]);
        settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
        assert!(book.records.is_empty() && book.keeper_debts.is_empty());
        assert_eq!(state.places[0].pops[1].stock[oats], 10);
    }

    #[test]
    fn keeper_debt_dissolves_when_both_estates_are_held() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 1;
        place.pops[1].id = 2;
        place.pops[1].stock[oats] = 10;
        let mut book = ContractBook::default();
        book.add_keeper_debt(1, 2, date(768, 1, 1), 10_000).unwrap();
        book.capture_estate(&place, 0).unwrap();
        book.capture_estate(&place, 1).unwrap();
        for pop in &mut place.pops {
            pop.workers = 0;
            pop.dependents = 0;
        }
        let mut state = crate::fixtures::world(vec![place]);
        settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
        assert!(book.records.is_empty() && book.keeper_debts.is_empty());
        assert_eq!(state.places[0].pops[1].stock[oats], 10);
    }

    #[test]
    fn keeper_debt_estate_does_not_overpay_with_a_cow() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let cattle = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "cattle")
            .unwrap();
        let cattle_good = crate::fixtures::good(&rules, "cattle");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 1;
        place.pops[1].id = 2;
        for pop in &mut place.pops {
            pop.stock.fill(0);
        }
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        place.buildings[farm].stock.fill(0);
        place.buildings[farm].stock[oats] = 2;
        place.buildings[farm].herds = vec![0; rules.herd_species.len()];
        place.buildings[farm].herds[cattle] = 1;
        place.market.enter(u32::try_from(oats).unwrap(), 3_000);
        place
            .market
            .enter(u32::try_from(cattle_good).unwrap(), 12_000);
        let mut book = ContractBook::default();
        book.add_keeper_debt(2, 1, date(768, 1, 1), 7_000).unwrap();
        book.capture_estate(&place, 0).unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        let mut state = crate::fixtures::world(vec![place]);
        settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
        assert_eq!(state.places[0].buildings[farm].herds[cattle], 1);
        assert_eq!(state.places[0].buildings[farm].stock[oats], 0);
        assert_eq!(state.places[0].pops[1].stock[oats], 2);
        assert!(book.keeper_debts.is_empty());
    }

    #[test]
    fn keeper_debt_estate_exhausts_personal_goods_before_more_valuable_building_goods() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let barley = crate::fixtures::good(&rules, "barley");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 1;
        place.pops[1].id = 2;
        place.pops[0].stock[oats] = 1;
        place.market.enter(u32::try_from(oats).unwrap(), 1_000);
        place.market.enter(u32::try_from(barley).unwrap(), 10_000);
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        place.buildings[farm].stock[oats] = 9;
        place.buildings[farm].stock[barley] = 1;
        let mut book = ContractBook::default();
        book.add_keeper_debt(2, 1, date(768, 1, 1), 10_000).unwrap();
        book.capture_estate(&place, 0).unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        let mut state = crate::fixtures::world(vec![place]);
        state.contracts = book.clone();
        let prices = vec![state.places[0].prices_milli.clone()];
        pay_keeper_debts(&rules, &mut state, date(768, 2, 1), &prices).unwrap();
        assert_eq!(
            state.places[0].pops[0].stock[oats], 1,
            "payday must not draw the held estate"
        );
        assert_eq!(state.places[0].buildings[farm].stock[oats], 9);
        assert_eq!(state.contracts.keeper_debts.len(), 1);
        book = state.contracts.clone();
        settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
        assert!(book.records.is_empty() && book.keeper_debts.is_empty());
        assert_eq!(state.places[0].pops[0].stock[oats], 0);
        assert_eq!(state.places[0].buildings[farm].stock[oats], 0);
        assert_eq!(state.places[0].buildings[farm].stock[barley], 1);
        assert_eq!(state.places[0].pops[1].stock[oats], 10);
    }

    #[test]
    fn ck517_sole_owner_estate_collection_and_release_after_reload() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 3);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
            pop.stock.fill(0);
            pop.consumption.pantry_kcal.fill(0);
            pop.consumption.food_history = crate::food_energy::FoodHistory::default();
        }
        place.pops[1].kind = "peasant".into();
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        place.buildings[farm].stock[oats] = 12;
        let mut book = ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        book.insert(Contract {
            kind: "loan".into(),
            parties: [1, 3],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                term: OrderedBundle::default(),
                final_payment: std::collections::BTreeMap::from([(resource, 6)]).into(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        })
        .unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        crate::swap_tests::own(&mut place, farm, 0, 0);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        let mut world = crate::fixtures::world(vec![place]);
        world.contracts = book;
        let held = |world: &crate::EconomyState| {
            let locks = PlaceEstateLocks::snapshot(&world.places[0], &world.contracts).unwrap();
            let mut supply = locks.supply_view(&world.places[0]).unwrap();
            let shares = crate::resolve_owner_shares(&mut supply, farm).unwrap();
            crate::food_energy::held_kcal(&rules, &supply, 1, &[shares]).unwrap()
        };
        assert_eq!(
            held(&world),
            num_rational::BigRational::from_integer(0.into())
        );
        world = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
        crate::rehydrate_market_prices(&rules, &mut world).unwrap();
        assert_eq!(
            held(&world),
            num_rational::BigRational::from_integer(0.into())
        );
        run_noon_stage(
            &rules,
            &mut world,
            date(768, 2, 1),
            &std::collections::BTreeMap::new(),
            0,
        )
        .unwrap();
        assert_eq!(world.places[0].buildings[farm].stock[oats], 6);
        assert_eq!(
            held(&world),
            num_rational::BigRational::from_integer(243_600.into())
        );
        assert_eq!(
            world.places[0].pops[2]
                .consumption
                .food_history
                .expected_kcal(),
            243_600
        );
        assert_eq!(
            world.places[0].pops[1]
                .consumption
                .food_history
                .expected_kcal(),
            0
        );
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "Both estate settlement branches share one saved fixture."
    )]
    fn saved_estate_settles_its_locked_building_stock_at_noon() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 3);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
            pop.stock.fill(0);
            pop.consumption.pantry_kcal.fill(0);
            pop.consumption.food_history = crate::food_energy::FoodHistory::default();
            pop.consumption.food_out_history = crate::food_energy::FoodHistory::default();
        }
        place.pops[1].kind = "peasant".into();
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.buildings[farm].stock[oats] = 12;
        let mut book = ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        assert_eq!(
            book.estates[&1].buildings[&u32::try_from(farm).unwrap()][&resource],
            6
        );
        book.credit.insert(3, Credit::new(500).unwrap());
        book.insert(Contract {
            kind: "loan".into(),
            parties: [1, 3],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                term: OrderedBundle::default(),
                final_payment: std::collections::BTreeMap::from([(resource, 6)]).into(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        })
        .unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        let mut world = crate::fixtures::world(vec![place]);
        world.contracts = book;
        world = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
        crate::rehydrate_market_prices(&rules, &mut world).unwrap();
        let held = |world: &crate::EconomyState| {
            let place = &world.places[0];
            let locks = PlaceEstateLocks::snapshot(place, &world.contracts).unwrap();
            let mut supply = locks.supply_view(place).unwrap();
            let shares = crate::resolve_owner_shares(&mut supply, farm).unwrap();
            crate::food_energy::held_kcal(&rules, &supply, 1, &[shares]).unwrap()
        };
        assert_eq!(
            held(&world),
            num_rational::BigRational::from_integer(243_600.into())
        );
        let mut released = world.clone();
        released.contracts.records.clear();
        run_noon_stage(
            &rules,
            &mut released,
            date(768, 2, 1),
            &std::collections::BTreeMap::new(),
            0,
        )
        .unwrap();
        assert_eq!(
            held(&released),
            num_rational::BigRational::from_integer(487_200.into())
        );
        assert_eq!(
            released.places[0].pops[1]
                .consumption
                .food_history
                .expected_kcal(),
            0
        );
        run_noon_stage(
            &rules,
            &mut world,
            date(768, 2, 1),
            &std::collections::BTreeMap::new(),
            0,
        )
        .unwrap();
        assert_eq!(world.places[0].buildings[farm].stock[oats], 6);
        assert_eq!(world.places[0].pops[2].stock[oats], 6);
        assert_eq!(
            held(&world),
            num_rational::BigRational::from_integer(243_600.into())
        );
        assert_eq!(
            world.places[0].pops[2]
                .consumption
                .food_history
                .expected_kcal(),
            243_600
        );
        assert_eq!(
            world.places[0].pops[1]
                .consumption
                .food_history
                .expected_kcal(),
            0
        );
        assert!(world.contracts.estates.is_empty());
        assert!(world.contracts.records.is_empty());
    }

    #[test]
    fn lender_death_does_not_collect_from_the_borrower_or_change_credit() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut lender = crate::fixtures::place(&rules, 1);
        lender.id = "lender".into();
        lender.pops[0].id = 11;
        let mut borrower = crate::fixtures::place(&rules, 1);
        borrower.id = "borrower".into();
        borrower.pops[0].id = 22;
        borrower.pops[0].stock[oats] = 10;
        let mut book = ContractBook::default();
        book.capture_estate(&lender, 0).unwrap();
        book.credit.insert(22, Credit::new(600).unwrap());
        book.years.insert(
            22,
            CleanYear {
                owed: true,
                short: false,
            },
        );
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        book.insert(Contract {
            kind: "loan".into(),
            parties: [11, 22],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 1,
                initial: OrderedBundle::default(),
                term: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                rate_pm: 10,
                principal: std::collections::BTreeMap::from([(
                    resource,
                    PrincipalPart {
                        millionths: 10_000_000,
                        rounded: false,
                    },
                )])
                .into(),
                term_due_once: false,
            }],
        })
        .unwrap();
        lender.pops[0].workers = 0;
        lender.pops[0].dependents = 0;
        let mut state = crate::fixtures::world(vec![lender, borrower]);
        settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
        assert_eq!(state.places[1].pops[0].stock[oats], 10);
        assert_eq!(book.credit[&22].value(), 600);
        assert_eq!(
            book.years[&22],
            CleanYear {
                owed: true,
                short: false
            }
        );
        assert!(book.records.is_empty());
    }

    #[test]
    fn two_deceased_coowners_settle_distinct_shares_after_reload() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 3);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
        }
        place.pops[1].kind = "peasant".into();
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.buildings[farm].stock[oats] = 12;
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        let mut book = ContractBook::default();
        book.credit.insert(3, Credit::new(500).unwrap());
        for payer in [1, 2] {
            book.insert(Contract {
                kind: "loan".into(),
                parties: [payer, 3],
                start: 0,
                number: 0,
                schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
                directions: vec![Direction {
                    given_value: 0,
                    payer: 0,
                    initial: OrderedBundle::default(),
                    term: OrderedBundle::default(),
                    final_payment: std::collections::BTreeMap::from([(resource, 6)]).into(),
                    principal: OrderedBundle::default(),
                    rate_pm: 0,
                    term_due_once: false,
                }],
            })
            .unwrap();
        }
        book.capture_estate(&place, 0).unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        book.capture_estate(&place, 1).unwrap();
        place.pops[1].workers = 0;
        place.pops[1].dependents = 0;
        let slot = u32::try_from(farm).unwrap();
        assert_eq!(book.estates[&1].buildings[&slot][&resource], 6);
        assert_eq!(book.estates[&2].buildings[&slot][&resource], 6);
        let mut world = crate::fixtures::world(vec![place]);
        world.contracts = book;
        world = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
        crate::rehydrate_market_prices(&rules, &mut world).unwrap();
        run_noon_stage(
            &rules,
            &mut world,
            date(768, 2, 1),
            &std::collections::BTreeMap::new(),
            0,
        )
        .unwrap();
        assert_eq!(world.places[0].buildings[farm].stock[oats], 0);
        assert_eq!(world.places[0].pops[2].stock[oats], 12);
        assert!(world.contracts.estates.is_empty());
        assert!(world.contracts.records.is_empty());
    }

    #[test]
    fn estate_release_sends_personal_and_account_goods_to_church_first() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[1].id = 99;
        place.pops[0].stock[oats] = 4;
        let church = crate::swap_tests::add_building(&rules, &mut place, "monastery", 1);
        place.buildings[church].method_levels[0] = 1;
        let house = crate::swap_tests::storehouse(&rules, &mut place);
        crate::swap_tests::account(&mut place, house, 0, oats, 3);
        let hold = EstateHold::capture(&place, 0, &[0, 0], &BTreeMap::new()).unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        let mut state = crate::fixtures::world(vec![place]);
        let mut book = ContractBook::default();
        book.estates.insert(42, hold);
        let mut assets = WorldAssets::new(&rules, &state, &book, 0).unwrap();
        let mut stage_book = book.clone();
        release_settled_estates_in_world(&mut assets, &mut stage_book).unwrap();
        release_settled_estates(&rules, &mut state, &mut book).unwrap();
        assert_eq!(assets.state, state);
        assert_eq!(stage_book, book);
        assert!(assets.estates.is_empty());
        let place = &state.places[0];
        assert!(book.estates.is_empty());
        assert_eq!(place.pops[0].stock[oats], 0);
        assert_eq!(place.buildings[house].stock[oats], 0);
        assert_eq!(place.buildings[church].stock[oats], 7);
        assert_eq!(place.pops[1].stock[oats], 0);
    }

    #[test]
    fn estate_release_passes_to_commoners_then_records_unplaced_loss() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[1].id = 99;
        place.pops[1].kind = "labourer".into();
        place.pops[0].stock[oats] = 4;
        let hold = EstateHold::capture(&place, 0, &[], &BTreeMap::new()).unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        let mut book = ContractBook::default();
        book.estates.insert(42, hold);
        let mut state = crate::fixtures::world(vec![place]);
        let mut nobody = state.clone();
        nobody.places[0].pops[1].workers = 0;
        nobody.places[0].pops[1].dependents = 0;
        let mut nobody_book = book.clone();
        release_settled_estates(&rules, &mut state, &mut book).unwrap();
        assert_eq!(state.places[0].pops[1].stock[oats], 4);
        release_settled_estates(&rules, &mut nobody, &mut nobody_book).unwrap();
        assert_eq!(nobody.places[0].counters.current.losses, 4);
        assert_eq!(nobody.places[0].pops[0].stock[oats], 0);
    }

    #[test]
    fn held_personal_stock_is_not_shed_when_the_pop_dies() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].id = 42;
        place.pops[0].stock[oats] = 4;
        let mut book = ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        place.pops[0].workers = 0;
        place.pops[0].dependents = 0;
        let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let mut ledger = crate::DailyConsumptionLedger::default();
        crate::shed_pop_surplus(&rules, &mut place, 0, &mut ledger, &locks).unwrap();
        assert_eq!(place.pops[0].stock[oats], 4);
    }

    #[test]
    fn fuel_and_clothing_open_only_unreserved_personal_units() {
        let rules = crate::fixtures::rules();
        let peat = crate::fixtures::good(&rules, "peat");
        let wool = crate::fixtures::good(&rules, "wool");
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].id = 42;
        place.pops[0].stock[peat] = 10;
        place.pops[0].stock[wool] = 4;
        place.pops[0].consumption.hearth_milli = 0;
        place.pops[0].clothing_state.balance_tenths = 0;
        let mut book = ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        place.pops[0].stock[peat] += 2;
        place.pops[0].stock[wool] += 2;
        let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let prices = place.prices_milli.clone();
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            ..Default::default()
        };
        crate::fuel::draw_and_burn_with_locks(
            &rules,
            &mut place,
            0,
            &prices,
            &mut ledger,
            &[],
            &mut [vec![0; rules.goods.len()]],
            2400,
            &locks,
        )
        .unwrap();
        crate::clothing::consume_with_locks(
            &rules,
            &mut place.pops[0],
            0,
            &prices,
            &mut ledger,
            &locks,
        )
        .unwrap();
        assert_eq!(place.pops[0].stock[peat], 10);
        assert_eq!(place.pops[0].stock[wool], 4);
        assert_eq!((ledger.opened[peat], ledger.opened[wool]), (2, 2));
    }

    #[test]
    fn fuel_and_clothing_draw_only_unreserved_building_stock() {
        let rules = crate::fixtures::rules();
        let peat = crate::fixtures::good(&rules, "peat");
        let wool = crate::fixtures::good(&rules, "wool");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[1].id = 99;
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.buildings[farm].stock[peat] = 100;
        place.buildings[farm].stock[wool] = 100;
        place.dh_months = vec![2400; 12];
        place.dh_month_days = vec![30; 12];
        place.pops[1].clothing_state.balance_tenths = 0;
        let mut book = ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let prices = place.prices_milli.clone();
        let owners = vec![vec![500, 500]];
        let mut allowances = vec![vec![0; rules.goods.len()]; 2];
        let mut ledger = crate::DailyConsumptionLedger {
            opened: vec![0; rules.goods.len()],
            ..Default::default()
        };
        crate::fuel::draw_and_burn_with_locks(
            &rules,
            &mut place,
            1,
            &prices,
            &mut ledger,
            &owners,
            &mut allowances,
            2400,
            &locks,
        )
        .unwrap();
        crate::clothing::draw_with_locks(
            &rules,
            &mut place,
            1,
            &prices,
            &owners,
            &mut allowances,
            &locks,
        )
        .unwrap();
        assert_eq!(place.buildings[farm].stock[peat], 50);
        assert_eq!(place.buildings[farm].stock[wool], 50);
    }

    #[test]
    fn estate_herd_draw_uses_its_lock_and_preserves_proportional_fleece() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let sheep = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "sheep")
            .unwrap();
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].id = 42;
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        place.buildings[farm].herds = vec![0; rules.herd_species.len()];
        place.buildings[farm].herds[sheep] = 10;
        place.buildings[farm]
            .recipe_state
            .fleece
            .insert("sheep".into(), 100);
        let mut shares = vec![0; place.buildings.len()];
        shares[farm] = 500;
        let mut hold = EstateHold::capture(&place, 0, &shares, &BTreeMap::new()).unwrap();
        assert_eq!(
            hold.draw_herd(&rules, &mut place, u32::try_from(sheep).unwrap(), 8),
            Some(HerdTransfer {
                heads: 5,
                fleece: 50
            })
        );
        assert_eq!(place.buildings[farm].herds[sheep], 5);
        assert_eq!(place.buildings[farm].recipe_state.fleece["sheep"], 50);
        assert_eq!(
            hold.draw_herd(&rules, &mut place, u32::try_from(sheep).unwrap(), 1),
            Some(HerdTransfer {
                heads: 0,
                fleece: 0
            })
        );
    }

    #[test]
    fn live_ownership_snapshot_preserves_unsettled_estate_share() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[1].id = 99;
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.buildings[farm].stock[oats] = 12;
        let hold = EstateHold::capture(&place, 0, &[500], &BTreeMap::new()).unwrap();
        let estates = BTreeMap::from([(42, hold)]);
        let mut stage = PlaceAssetStage::snapshot_with_estates(&place, &estates).unwrap();
        assert_eq!(stage.shares[farm], vec![0, 500]);
        let locks = BTreeMap::from([(
            (
                u32::try_from(farm).unwrap(),
                Resource::Good(u32::try_from(oats).unwrap()),
            ),
            6,
        )]);
        assert_eq!(stage.draw_good(&mut place, 1, oats, 12, &locks), Some(6));
        assert_eq!(place.buildings[farm].stock[oats], 6);
    }

    #[test]
    fn successive_estate_captures_keep_each_deceased_owners_share() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[1].id = 99;
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.buildings[farm].stock[oats] = 12;
        let mut without_contract = ContractBook::default();
        assert_eq!(without_contract.capture_estate(&place, 0), Ok(()));
        assert!(without_contract.estates.contains_key(&42));
        let mut book = ContractBook::default();
        book.insert(Contract {
            kind: "loan".into(),
            parties: [42, 99],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
            directions: Vec::new(),
        })
        .unwrap();
        assert_eq!(book.capture_estate(&place, 0), Ok(()));
        assert_eq!(book.capture_estate(&place, 1), Ok(()));
        let farm = u32::try_from(farm).unwrap();
        let good = Resource::Good(u32::try_from(oats).unwrap());
        assert_eq!(book.estates[&42].owner_shares[&farm], 500);
        assert_eq!(book.estates[&99].owner_shares[&farm], 500);
        assert_eq!(book.estates[&42].buildings[&farm][&good], 6);
        assert_eq!(book.estates[&99].buildings[&farm][&good], 6);
    }

    #[test]
    fn herd_mortality_shares_shortfall_by_saved_hold_creation_order() {
        let rules = crate::fixtures::rules();
        let sheep = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "sheep")
            .unwrap();
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 99;
        place.pops[1].id = 42;
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.buildings[farm].herds = vec![0; rules.herd_species.len()];
        place.buildings[farm].herds[sheep] = 10;
        let mut book = ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        book.capture_estate(&place, 1).unwrap();
        let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
        let farm = u32::try_from(farm).unwrap();
        let species = u32::try_from(sheep).unwrap();
        assert_eq!(
            book.reconcile_herd_locks(&place.id, farm, species, 11),
            Ok(10)
        );
        assert_eq!(
            book.reconcile_herd_locks(&place.id, farm, species, 9),
            Ok(9)
        );
        let herd = Resource::Herd(species);
        assert_eq!(book.estates[&99].buildings[&farm][&herd], 5);
        assert_eq!(book.estates[&42].buildings[&farm][&herd], 4);
    }

    #[test]
    fn herd_step_charges_natural_deaths_before_unlocked_births_and_cap_losses() {
        let rules = crate::fixtures::rules();
        let cattle = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "cattle")
            .unwrap();
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].id = 42;
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        place.buildings[farm].herds = vec![0; rules.herd_species.len()];
        place.buildings[farm].herds[cattle] = 10;
        let mut book = ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        let mut capped = book.clone();
        let farm = u32::try_from(farm).unwrap();
        let species = u32::try_from(cattle).unwrap();
        let natural = crate::herd::ResultStep {
            heads: 10,
            births: 1,
            deaths: 1,
            natural_deaths: 1,
            cap_deaths: 0,
            birth_carry: 0,
            death_carry: 0,
        };
        assert_eq!(
            book.reconcile_herd_step(&place.id, farm, species, 10, &natural),
            Ok(9)
        );
        assert_eq!(
            book.estates[&42].buildings[&farm][&Resource::Herd(species)],
            9
        );
        let cap = crate::herd::ResultStep {
            heads: 20,
            births: 12,
            deaths: 2,
            natural_deaths: 0,
            cap_deaths: 2,
            birth_carry: 0,
            death_carry: 0,
        };
        assert_eq!(
            capped.reconcile_herd_step(&place.id, farm, species, 10, &cap),
            Ok(10)
        );
        assert_eq!(
            capped.reconcile_herd_locks(&place.id, farm, species, 8),
            Ok(8)
        );
    }

    #[test]
    fn credit_losses_are_floored_and_merged_by_people() {
        let mut credit = Credit::new(450).unwrap();
        credit.proportional_loss(100, 1, 13).unwrap();
        assert_eq!(credit.value(), 443);
        credit.proportional_loss(50, 4, 10).unwrap();
        assert_eq!(credit.value(), 423);
        let loaded = Credit::from_bytes(&credit.to_bytes().unwrap()).unwrap();
        assert_eq!(
            loaded
                .merged(3, Credit::new(700).unwrap(), 1)
                .unwrap()
                .value(),
            492
        );
        credit.award(1000);
        assert_eq!(credit.value(), 1000);
        assert_eq!(credit.proportional_loss(50, 1, 0), None);
        assert!(Credit::from_bytes(&1001_u16.to_le_bytes()).is_err());
    }

    #[test]
    fn clean_year_award_uses_saved_flags_even_if_a_contract_has_ended() {
        let mut book = ContractBook::default();
        for id in 1..=4 {
            book.credit.insert(id, Credit::new(500).unwrap());
        }
        book.years.insert(
            1,
            CleanYear {
                owed: true,
                short: false,
            },
        );
        book.years.insert(
            2,
            CleanYear {
                owed: true,
                short: true,
            },
        );
        book.years.insert(
            3,
            CleanYear {
                owed: false,
                short: false,
            },
        );
        book.years.insert(
            4,
            CleanYear {
                owed: true,
                short: false,
            },
        );
        let mut loaded = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
        loaded.merge_full(4, 2, 1, 1).unwrap();
        assert_eq!(
            loaded.years[&2],
            CleanYear {
                owed: true,
                short: true
            }
        );
        loaded.finish_year().unwrap();
        assert_eq!(loaded.credit[&1].value(), 505);
        assert_eq!(loaded.credit[&2].value(), 500);
        assert_eq!(loaded.credit[&3].value(), 500);
        assert!(loaded.years.is_empty());
        loaded.finish_year().unwrap();
        assert_eq!(loaded.credit[&1].value(), 505);
    }

    #[test]
    fn new_match_limits_use_calendar_windows_and_merge_counts() {
        let month = NewLimit {
            group: "fief".into(),
            count: 3,
            window: LimitWindow::Month,
        };
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        book.credit.insert(2, Credit::new(500).unwrap());
        book.note_match(1, &month, date(768, 11, 2)).unwrap();
        book.note_match(2, &month, date(768, 11, 8)).unwrap();
        let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
        book.merge_full(1, 2, 1, 1).unwrap();
        assert_eq!(
            book.matched_count(2, "fief", LimitWindow::Month, date(768, 11, 9)),
            Some(2)
        );
        book.note_match(2, &month, date(768, 11, 9)).unwrap();
        assert_eq!(book.note_match(2, &month, date(768, 11, 10)), None);
        assert_eq!(
            book.matched_count(2, "fief", LimitWindow::Month, date(768, 12, 1)),
            Some(0)
        );
        book.note_match(2, &month, date(768, 12, 1)).unwrap();
        assert_eq!(
            book.matched_count(2, "fief", LimitWindow::Month, date(768, 12, 31)),
            Some(1)
        );
        let forced = successor_loan(
            3,
            2,
            date(768, 12, 1),
            std::collections::BTreeMap::from([(
                Resource::Good(0),
                PrincipalPart {
                    millionths: 1_000_000,
                    rounded: false,
                },
            )])
            .into(),
            10,
            12,
        )
        .unwrap();
        book.insert(forced).unwrap();
        assert_eq!(
            book.matched_count(2, "fief", LimitWindow::Month, date(768, 12, 31)),
            Some(1)
        );
        assert_eq!(
            book.matched_count(2, "loan", LimitWindow::Month, date(768, 12, 31)),
            Some(0)
        );
        assert_eq!(
            book.matched_count(2, "fief", LimitWindow::Month, date(769, 1, 1)),
            Some(0)
        );
    }

    #[test]
    fn merge_does_not_carry_an_old_window_into_the_current_one() {
        let limit = NewLimit {
            group: "fief".into(),
            count: 2,
            window: LimitWindow::Month,
        };
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        book.credit.insert(2, Credit::new(500).unwrap());
        book.note_match(1, &limit, date(768, 11, 30)).unwrap();
        book.note_match(2, &limit, date(768, 12, 1)).unwrap();
        book.merge_full(1, 2, 1, 1).unwrap();
        assert_eq!(
            book.matched_count(2, "fief", LimitWindow::Month, date(768, 12, 1)),
            Some(1)
        );
        assert_eq!(
            book.matched_count(2, "fief", LimitWindow::Month, date(769, 1, 1)),
            Some(0)
        );
    }

    #[test]
    fn shared_limit_group_blocks_other_kind_until_next_calendar_window() {
        #[derive(Clone)]
        struct Empty;
        impl SettlementHost for Empty {
            fn transfer(
                &mut self,
                _: u64,
                _: u64,
                _: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                Ok(requested)
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Ok(1_000_000_000)
            }
        }
        impl InitialPaymentHost for Empty {
            fn can_receive(&self, _: u64, _: Resource, _: u64) -> Result<bool, &'static str> {
                Ok(true)
            }
        }
        let limit = NewLimit {
            group: "fief".into(),
            count: 1,
            window: LimitWindow::Month,
        };
        let offer = |kind: &str, seeker| Offer {
            offerer: 1,
            distance_m: 0,
            order: (0, 0),
            offerer_accepts: true,
            seeker_accepts: true,
            contract: Contract {
                kind: kind.into(),
                parties: [1, seeker],
                start: 0,
                number: 0,
                schedule: Schedule::new(date(768, 3, 1), Period::Monthly, Some(12)).unwrap(),
                directions: Vec::new(),
            },
        };
        let mut book = ContractBook::default();
        book.credit.insert(2, Credit::new(500).unwrap());
        book.credit.insert(3, Credit::new(500).unwrap());
        let mut host = Empty;
        assert_eq!(
            book.match_offers(
                &mut host,
                2,
                "free_clientship",
                0,
                None,
                None,
                0,
                date(768, 3, 15),
                Some(&limit),
                Some(&limit),
                &[offer("free_clientship", 2)]
            ),
            Ok(Some(1))
        );
        assert_eq!(
            book.match_offers(
                &mut host,
                3,
                "base_clientship",
                0,
                None,
                None,
                0,
                date(768, 3, 15),
                Some(&limit),
                Some(&limit),
                &[offer("base_clientship", 3)]
            ),
            Ok(None)
        );
        assert_eq!(
            book.match_offers(
                &mut host,
                3,
                "base_clientship",
                0,
                None,
                None,
                0,
                date(768, 4, 1),
                Some(&limit),
                Some(&limit),
                &[offer("base_clientship", 3)]
            ),
            Ok(Some(2))
        );
    }

    #[test]
    fn zero_per_mille_shortfall_still_prevents_clean_year_credit_after_arrears_clear() {
        use std::collections::BTreeMap;
        #[derive(Clone)]
        struct Wallet(u64);
        impl SettlementHost for Wallet {
            fn transfer(
                &mut self,
                _: u64,
                _: u64,
                _: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                let paid = self.0.min(requested);
                self.0 -= paid;
                Ok(paid)
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Ok(1_000_000_000)
            }
        }
        let oats = Resource::Good(0);
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        book.begin_year(768).unwrap();
        let record = Contract {
            kind: "fixture".into(),
            parties: [1, 2],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(2)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                term: BTreeMap::from([(
                    oats,
                    TermItem {
                        base_millionths: 100_000_000,
                        arrears: 0,
                        carry: TermCarry::default(),
                    },
                )])
                .into(),
                principal: OrderedBundle::default(),
                rate_pm: 1000,
                term_due_once: false,
            }],
        };
        let id = book.insert(record).unwrap();
        let mut wallet = Wallet(99);
        book.pay_due(&mut wallet, date(768, 11, 1)).unwrap();
        assert_eq!(book.credit[&1].value(), 500);
        assert_eq!(
            book.years[&1],
            CleanYear {
                owed: true,
                short: true
            }
        );
        wallet.0 = 101;
        book.pay_due(&mut wallet, date(768, 12, 1)).unwrap();
        assert_eq!(book.records[&id].directions[0].term[&oats].arrears, 0);
        let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
        book.begin_year(769).unwrap();
        assert_eq!(book.credit[&1].value(), 500);
        assert!(book.years.is_empty());
    }

    #[test]
    fn zero_per_mille_write_off_still_marks_the_year_short() {
        use std::collections::BTreeMap;
        #[derive(Clone)]
        struct Wallet(u64);
        impl SettlementHost for Wallet {
            fn transfer(
                &mut self,
                _: u64,
                _: u64,
                resource: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                if resource == Resource::Good(0) {
                    return Ok(0);
                }
                let paid = self.0.min(requested);
                self.0 -= paid;
                Ok(paid)
            }
            fn unit_value(&self, _: u64, resource: Resource) -> Result<u128, &'static str> {
                Ok(if resource == Resource::Good(0) {
                    1_000_000_000_000_000
                } else {
                    999_999_999_000_000
                })
            }
        }
        impl CloseoutHost for Wallet {
            fn substitutable(&self) -> Vec<Resource> {
                vec![Resource::Good(0), Resource::Good(1)]
            }
            fn available(&self, _: u64, resource: Resource) -> Result<u64, &'static str> {
                Ok(if resource == Resource::Good(1) {
                    self.0
                } else {
                    0
                })
            }
        }
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        book.begin_year(768).unwrap();
        let loan = successor_loan(
            2,
            1,
            date(768, 1, 1),
            BTreeMap::from([(
                Resource::Good(0),
                PrincipalPart {
                    millionths: 1_000_000,
                    rounded: false,
                },
            )])
            .into(),
            10,
            12,
        )
        .unwrap();
        let id = book.insert(loan).unwrap();
        let mut wallet = Wallet(1);
        book.close_records(&mut wallet, date(768, 12, 1), &[id], 10, 12)
            .unwrap();
        assert_eq!(wallet.0, 0);
        assert_eq!(book.credit[&1].value(), 500);
        assert_eq!(
            book.years[&1],
            CleanYear {
                owed: true,
                short: true
            }
        );
        assert!(book.records.is_empty());
        book.begin_year(769).unwrap();
        assert_eq!(book.credit[&1].value(), 500);
    }

    #[test]
    fn opening_credit_is_seeded_stable_and_within_each_type_range() {
        for (low, high) in [(600, 800), (550, 750), (250, 650), (150, 450)] {
            let values: Vec<_> = (0..40)
                .map(|seed| {
                    opening_credit(seed, "ailech", 4, [low, high])
                        .unwrap()
                        .value()
                })
                .collect();
            assert!(values.iter().all(|value| (low..=high).contains(value)));
            assert!(values.iter().any(|value| *value != values[0]));
            assert_eq!(
                opening_credit(7, "ailech", 4, [low, high]),
                opening_credit(7, "ailech", 4, [low, high])
            );
        }
    }

    #[test]
    fn every_pop_type_must_author_a_valid_opening_credit_range() {
        let mut rules = crate::fixtures::rules();
        let name = rules.pop_types[0].id.clone();
        rules.pop_types[0].opening_credit_pm = None;
        let error = rules.validate("test").unwrap_err();
        assert_eq!(error.entry, format!("pop_types.{name}.opening_credit_pm"));
        rules.pop_types[0].opening_credit_pm = Some([700, 600]);
        assert_eq!(
            rules.validate("test").unwrap_err().entry,
            format!("pop_types.{name}.opening_credit_pm")
        );
        rules.pop_types[0].opening_credit_pm = Some([0, 1001]);
        assert_eq!(
            rules.validate("test").unwrap_err().entry,
            format!("pop_types.{name}.opening_credit_pm")
        );
    }

    #[test]
    fn kind_data_names_sides_and_reports_invalid_credit_and_periods() {
        let text = r#"
id = "example"
sides = ["giver", "receiver"]
offering_side = 0
timing = "daily"
seeking_rule = "never"
term_rule = "principal"
offering_rule = "eligible"
seeker_rule = "eligible"
minimum_credit_pm = 200
breakable_sides = [false, false]
forced_end = ["close_out", "close_out"]
tradable_sides = [true, true]
duration_periods = 12
allow_open_ended = false
rate_pm = 10
[new_limits.receiver]
group = "example"
count = 1
window = "month"
"#;
        let kind: ContractKind = toml::from_str(text).unwrap();
        assert_eq!(
            kind.new_limits["receiver"],
            NewLimit {
                group: "example".into(),
                count: 1,
                window: LimitWindow::Month
            }
        );
        let mut rules = crate::fixtures::rules();
        let index = rules.contract_kinds.len();
        rules.contract_kinds.push(kind);
        rules.validate("fixture").unwrap();
        rules.contract_kinds[index].seeking_rule = "unknown".into();
        let error = rules.validate("fixture").unwrap_err();
        assert_eq!(error.entry, "contract_kinds.example.seeking_rule");
        assert!(error.problem.contains("unknown contract seeking rule"));
        rules.contract_kinds[index].seeking_rule = "never".into();
        let mut other = rules.contract_kinds[index].clone();
        other.id = "other".into();
        other.new_limits.get_mut("receiver").unwrap().count = 2;
        rules.contract_kinds.push(other);
        assert_eq!(
            rules.validate("fixture").unwrap_err().entry,
            "contract_kinds.other.new_limits"
        );
        rules.contract_kinds.pop();
        rules.contract_kinds[index].minimum_credit_pm = 1001;
        assert_eq!(
            rules.validate("fixture").unwrap_err().entry,
            "contract_kinds.example.minimum_credit_pm"
        );
        rules.contract_kinds[index].minimum_credit_pm = 200;
        rules.contract_kinds[index].duration_periods = Some(-1);
        assert_eq!(
            rules.validate("fixture").unwrap_err().entry,
            "contract_kinds.example.duration_periods"
        );
        rules.contract_kinds[index].duration_periods = None;
        assert_eq!(
            rules.validate("fixture").unwrap_err().entry,
            "contract_kinds.example.duration_periods"
        );
        rules.contract_kinds[index].duration_periods = Some(0);
        assert_eq!(
            rules.validate("fixture").unwrap_err().entry,
            "contract_kinds.example.duration_periods"
        );
        rules.contract_kinds[index].duration_periods = Some(12);
        rules.contract_kinds[index].period_days = Some(0);
        assert_eq!(
            rules.validate("fixture").unwrap_err().entry,
            "contract_kinds.example.period_days"
        );
        rules.contract_kinds[index].period_days = None;
        rules.contract_kinds[index].new_limits.insert(
            "stranger".into(),
            NewLimit {
                group: "example".into(),
                count: 1,
                window: LimitWindow::Day,
            },
        );
        assert_eq!(
            rules.validate("fixture").unwrap_err().entry,
            "contract_kinds.example.new_limits"
        );
        rules.contract_kinds[index].new_limits.remove("stranger");
        rules.contract_kinds[index].sides[1] = "giver".into();
        assert_eq!(
            rules.validate("fixture").unwrap_err().entry,
            "contract_kinds.example.sides"
        );
    }

    #[test]
    fn shipped_loan_kind_has_no_range_or_voluntary_break_and_closes_out_when_forced() {
        let rules = crate::fixtures::shipped();
        let kind = rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == "loan")
            .unwrap();
        assert_eq!(kind.sides, ["lender", "borrower"]);
        assert_eq!(kind.offering_side, 0);
        assert_eq!(kind.timing, MatchTiming::Daily);
        assert_eq!(
            kind.seeking_rule, "never",
            "ordinary loan seeking is deferred"
        );
        assert_eq!(kind.range_m, None);
        assert!(kind.active_limits.is_empty() && kind.new_limits.is_empty());
        assert_eq!(kind.minimum_credit_pm, 200);
        assert_eq!(kind.breakable_sides, [false, false]);
        assert_eq!(kind.forced_end, [ForcedEnd::CloseOut, ForcedEnd::CloseOut]);
        assert_eq!(kind.tradable_sides, [true, true]);
        assert_eq!(
            (kind.period_days, kind.duration_periods, kind.rate_pm),
            (None, Some(12), 10)
        );
    }

    #[test]
    fn economy_save_preserves_the_shared_contract_book_and_credit() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        place.pops[0].id = 42;
        let mut state = crate::fixtures::world(vec![place]);
        state.contracts.credit.insert(42, Credit::new(614).unwrap());
        let restored = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
        assert_eq!(restored.contracts.credit[&42].value(), 614);
        assert_eq!(restored.contracts, state.contracts);
    }

    #[test]
    fn due_payment_is_once_across_reload_and_the_final_period_ends() {
        let mut schedule = Schedule::new(date(768, 11, 9), Period::Monthly, Some(2)).unwrap();
        assert_eq!(schedule.take_due(date(768, 12, 1)).unwrap(), None);
        schedule = Schedule::from_bytes(&schedule.to_bytes().unwrap()).unwrap();
        assert_eq!(schedule.take_due(date(769, 1, 1)).unwrap(), Some(false));
        schedule = Schedule::from_bytes(&schedule.to_bytes().unwrap()).unwrap();
        assert_eq!(schedule.take_due(date(769, 1, 1)).unwrap(), None);
        assert_eq!(schedule.take_due(date(769, 2, 1)).unwrap(), Some(true));
        assert_eq!(schedule.periods_paid(), 2);
        assert_eq!(
            Schedule::from_bytes(&schedule.to_bytes().unwrap()).unwrap(),
            schedule
        );
        assert_eq!(
            Schedule::new(date(768, 11, 9), Period::Days(0), Some(1)),
            None
        );
        let mut daily = Schedule::new(date(768, 12, 31), Period::Days(2), Some(1)).unwrap();
        assert_eq!(daily.take_due(date(769, 1, 2)).unwrap(), Some(true));
    }

    #[test]
    fn one_record_preserves_both_parties_terms_and_arrears() {
        use std::collections::BTreeMap;
        let oats = Resource::Good(4);
        let mut carry = TermCarry::default();
        assert_eq!(carry.accrue(10_000_000, 10, false), Some(0));
        let direction = Direction {
            given_value: 0,
            payer: 1,
            initial: OrderedBundle::default(),
            final_payment: BTreeMap::from([(oats, 10)]).into(),
            term: BTreeMap::from([(
                oats,
                TermItem {
                    base_millionths: 10_000_000,
                    arrears: 2,
                    carry,
                },
            )])
            .into(),
            principal: OrderedBundle::default(),
            rate_pm: 10,
            term_due_once: true,
        };
        let contract = Contract {
            kind: "loan".into(),
            parties: [7, 9],
            start: 100,
            number: 41,
            schedule: Schedule::new(date(768, 11, 9), Period::Monthly, Some(12)).unwrap(),
            directions: vec![direction],
        };
        let loaded = Contract::from_bytes(&contract.to_bytes().unwrap()).unwrap();
        for party in [7, 9] {
            assert!(loaded.parties.contains(&party));
            assert_eq!(loaded.directions[0].term[&oats].arrears, 2);
            assert_eq!(loaded.directions[0].final_payment[&oats], 10);
            assert!(loaded.directions[0].term_due_once);
        }
        assert_eq!(loaded, contract);
        let mut book = ContractBook::default();
        assert_eq!(book.insert(contract.clone()), Some(1));
        let mut restored = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
        assert_eq!(restored.for_pop(7).next(), restored.for_pop(9).next());
        restored.records.remove(&1);
        assert_eq!(
            restored.insert(contract),
            Some(2),
            "creation numbers are never reused"
        );
    }

    #[test]
    fn bundle_preserves_declared_resource_order_across_reload() {
        let oats = Resource::Good(5);
        let barley = Resource::Good(1);
        let bundle = OrderedBundle::new(vec![
            BundleItem {
                resource: oats,
                value: 2_u64,
            },
            BundleItem {
                resource: barley,
                value: 1,
            },
        ])
        .unwrap();
        let restored = OrderedBundle::<u64>::from_bytes(&bundle.to_bytes().unwrap()).unwrap();
        assert_eq!(
            restored
                .iter()
                .map(|item| item.resource)
                .collect::<Vec<_>>(),
            vec![oats, barley]
        );
        assert!(
            OrderedBundle::new(vec![
                BundleItem {
                    resource: oats,
                    value: 1_u64
                },
                BundleItem {
                    resource: oats,
                    value: 2
                }
            ])
            .is_none()
        );
        let invalid = vec![
            BundleItem {
                resource: oats,
                value: 1_u64,
            },
            BundleItem {
                resource: oats,
                value: 2,
            },
        ]
        .to_bytes()
        .unwrap();
        assert!(OrderedBundle::<u64>::from_bytes(&invalid).is_err());
    }

    #[test]
    fn initial_transfer_uses_the_declared_bundle_order() {
        #[derive(Clone)]
        struct Trace(Vec<Resource>);
        impl SettlementHost for Trace {
            fn transfer(
                &mut self,
                _: u64,
                _: u64,
                resource: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                self.0.push(resource);
                Ok(requested)
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Ok(1_000_000_000)
            }
        }
        impl InitialPaymentHost for Trace {
            fn can_receive(&self, _: u64, _: Resource, _: u64) -> Result<bool, &'static str> {
                Ok(true)
            }
        }
        let order = [Resource::Good(5), Resource::Good(1)];
        let record = Contract {
            kind: "fixture".into(),
            parties: [1, 2],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 3, 1), Period::Monthly, Some(1)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::new(
                    order
                        .into_iter()
                        .map(|resource| BundleItem { resource, value: 1 })
                        .collect(),
                )
                .unwrap(),
                final_payment: OrderedBundle::default(),
                term: OrderedBundle::default(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        };
        let record = Contract::from_bytes(&record.to_bytes().unwrap()).unwrap();
        let mut host = Trace(Vec::new());
        let mut book = ContractBook::default();
        assert_eq!(book.commit_initial(&mut host, record, 2, None), Ok(Some(1)));
        assert_eq!(host.0, order);
    }

    #[test]
    fn term_payments_follow_declared_order_after_reload() {
        #[derive(Clone)]
        struct Trace(Vec<Resource>);
        impl SettlementHost for Trace {
            fn transfer(
                &mut self,
                _: u64,
                _: u64,
                resource: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                self.0.push(resource);
                Ok(requested)
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Ok(1_000_000_000)
            }
        }
        let order = [Resource::Good(5), Resource::Good(1)];
        let term = OrderedBundle::new(
            order
                .into_iter()
                .map(|resource| BundleItem {
                    resource,
                    value: TermItem {
                        base_millionths: 1_000_000,
                        arrears: 0,
                        carry: TermCarry::default(),
                    },
                })
                .collect(),
        )
        .unwrap();
        let contract = Contract {
            kind: "fixture".into(),
            parties: [1, 2],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 3, 1), Period::Monthly, Some(1)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                term,
                principal: OrderedBundle::default(),
                rate_pm: 1000,
                term_due_once: false,
            }],
        };
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        book.insert(contract).unwrap();
        let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
        let mut host = Trace(Vec::new());
        assert_eq!(book.pay_due(&mut host, date(768, 4, 1)).unwrap(), vec![1]);
        assert_eq!(host.0, order);
    }

    #[test]
    fn closeout_and_successor_keep_the_declared_named_order() {
        #[derive(Clone)]
        struct Trace(Vec<Resource>);
        impl SettlementHost for Trace {
            fn transfer(
                &mut self,
                _: u64,
                _: u64,
                resource: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                self.0.push(resource);
                Ok(requested)
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Ok(1_000_000_000)
            }
        }
        impl CloseoutHost for Trace {
            fn substitutable(&self) -> Vec<Resource> {
                Vec::new()
            }
            fn available(&self, _: u64, _: Resource) -> Result<u64, &'static str> {
                Ok(0)
            }
        }
        let order = [Resource::Good(5), Resource::Good(1)];
        let direction = Direction {
            given_value: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            final_payment: OrderedBundle::new(
                order
                    .into_iter()
                    .map(|resource| BundleItem { resource, value: 1 })
                    .collect(),
            )
            .unwrap(),
            term: OrderedBundle::default(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        };
        let mut trace = Trace(Vec::new());
        let closed = close_direction(&mut trace, 1, 2, &direction, false).unwrap();
        assert_eq!(trace.0, order);
        assert_eq!(closed.resources, order);
        assert_eq!(closed.outcome, DebtResolution::Paid);
        let principal = OrderedBundle::new(
            order
                .into_iter()
                .map(|resource| BundleItem {
                    resource,
                    value: PrincipalPart {
                        millionths: 1_000_000,
                        rounded: false,
                    },
                })
                .collect(),
        )
        .unwrap();
        let loan = successor_loan(2, 1, date(768, 4, 1), principal, 10, 12).unwrap();
        assert_eq!(
            loan.directions[0]
                .term
                .iter()
                .map(|item| item.resource)
                .collect::<Vec<_>>(),
            order
        );
        assert_eq!(
            loan.directions[0]
                .principal
                .iter()
                .map(|item| item.resource)
                .collect::<Vec<_>>(),
            order
        );
    }

    #[test]
    fn partial_movement_preserves_credit_and_full_merge_rebinds_or_dissolves() {
        let record = |a, b| Contract {
            kind: "fixture".into(),
            parties: [a, b],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(2)).unwrap(),
            directions: Vec::new(),
        };
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(400).unwrap());
        book.credit.insert(2, Credit::new(700).unwrap());
        assert_eq!(book.note_partial_arrival(1, 2, false), Some(()));
        assert_eq!(book.credit[&2].value(), 700);
        assert_eq!(book.note_partial_arrival(1, 4, true), Some(()));
        assert_eq!(book.credit[&4].value(), 400);
        book.credit.insert(5, Credit::new(900).unwrap());
        book.years.insert(
            5,
            CleanYear {
                owed: true,
                short: true,
            },
        );
        assert_eq!(book.form_arrival(1, 5), Some(()));
        assert_eq!(book.credit[&5].value(), 400);
        assert!(!book.years.contains_key(&5));
        book.insert(record(1, 2)).unwrap();
        book.insert(record(1, 3)).unwrap();
        assert_eq!(book.merge_full(1, 2, 2, 3), Some(()));
        assert_eq!(book.credit[&2].value(), 580);
        assert!(!book.credit.contains_key(&1));
        assert!(!book.records.contains_key(&1));
        assert_eq!(book.records[&2].parties, [2, 3]);
    }

    #[test]
    fn merged_pop_exceeds_active_limit_on_its_own_side_newest_first() {
        let rules = crate::fixtures::shipped();
        let mut kind = rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == "loan")
            .unwrap()
            .clone();
        kind.active_limits.insert("borrower".into(), 1);
        let mut book = ContractBook::default();
        let record = |lender, start| Contract {
            kind: "loan".into(),
            parties: [lender, 30],
            start,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(2)).unwrap(),
            directions: Vec::new(),
        };
        book.insert(record(10, 20)).unwrap();
        book.insert(record(20, 10)).unwrap();
        assert_eq!(
            book.merge_limit_ends(30, &[kind.clone()]),
            Some(vec![(1, 1)])
        );
        assert_eq!(book.merge_limit_ends(10, &[kind]), Some(Vec::new()));
        assert_eq!(book.merge_limit_ends(30, &[]), None);
    }

    #[test]
    fn saved_movement_checks_charge_the_moved_side_after_rebinding() {
        let rules = crate::fixtures::shipped();
        let mut kind = rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == "loan")
            .unwrap()
            .clone();
        kind.range_m = Some(100);
        let mut book = ContractBook::default();
        book.credit.insert(20, Credit::new(400).unwrap());
        book.credit.insert(30, Credit::new(700).unwrap());
        book.insert(Contract {
            kind: "loan".into(),
            parties: [10, 20],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(2)).unwrap(),
            directions: Vec::new(),
        })
        .unwrap();
        let places = std::collections::BTreeMap::from([(10, "old-lender".into())]);
        book.note_movement(20, 30, "new-home", &places).unwrap();
        book.merge_full(20, 30, 1, 1).unwrap();
        let loaded = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
        let nearby = |distance_m| {
            std::collections::BTreeMap::from([(
                "new-home".into(),
                vec![crate::NearbyPlace {
                    id: "old-lender".into(),
                    distance_m,
                }],
            )])
        };
        assert_eq!(
            loaded
                .pending_forced_ends(&[kind.clone()], &nearby(100))
                .unwrap(),
            Vec::new()
        );
        assert_eq!(
            loaded.pending_forced_ends(&[kind], &nearby(101)).unwrap(),
            vec![(1, 1)]
        );
        let unlimited = rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == "loan")
            .unwrap()
            .clone();
        assert!(
            loaded
                .pending_forced_ends(&[unlimited], &std::collections::BTreeMap::new())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn forced_forfeit_and_close_out_are_atomic() {
        #[derive(Clone, Debug, PartialEq, Eq)]
        struct Empty;
        impl SettlementHost for Empty {
            fn transfer(
                &mut self,
                _: u64,
                _: u64,
                _: Resource,
                _: u64,
            ) -> Result<u64, &'static str> {
                Err("unexpected transfer")
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Err("unexpected value")
            }
        }
        impl CloseoutHost for Empty {
            fn substitutable(&self) -> Vec<Resource> {
                Vec::new()
            }
            fn available(&self, _: u64, _: Resource) -> Result<u64, &'static str> {
                Ok(0)
            }
        }
        let rules = crate::fixtures::shipped();
        let mut kind = rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == "loan")
            .unwrap()
            .clone();
        kind.forced_end = [ForcedEnd::Forfeit, ForcedEnd::CloseOut];
        let mut book = ContractBook::default();
        let record = || Contract {
            kind: "loan".into(),
            parties: [1, 2],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(2)).unwrap(),
            directions: Vec::new(),
        };
        book.insert(record()).unwrap();
        book.insert(record()).unwrap();
        let before = book.clone();
        let mut host = Empty;
        assert!(
            book.end_forced(
                &mut host,
                date(768, 2, 1),
                &[(1, 0), (2, 2)],
                &[kind.clone()],
                10,
                12
            )
            .is_err()
        );
        assert_eq!(book, before);
        book.end_forced(
            &mut host,
            date(768, 2, 1),
            &[(2, 1), (1, 0)],
            &[kind],
            10,
            12,
        )
        .unwrap();
        assert!(book.records.is_empty());
    }

    #[test]
    fn forced_end_uses_the_charged_sides_consequence() {
        #[derive(Clone)]
        struct Herds([u64; 2]);
        impl SettlementHost for Herds {
            fn transfer(
                &mut self,
                payer: u64,
                receiver: u64,
                _: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                let from = usize::try_from(payer - 1).map_err(|_| "invalid payer")?;
                let to = usize::try_from(receiver - 1).map_err(|_| "invalid receiver")?;
                let paid = self.0[from].min(requested);
                self.0[from] -= paid;
                self.0[to] += paid;
                Ok(paid)
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Ok(1_000_000_000)
            }
        }
        impl CloseoutHost for Herds {
            fn substitutable(&self) -> Vec<Resource> {
                vec![Resource::Herd(0)]
            }
            fn available(&self, payer: u64, _: Resource) -> Result<u64, &'static str> {
                Ok(self.0[usize::try_from(payer - 1).map_err(|_| "invalid payer")?])
            }
        }
        let rules = crate::fixtures::shipped();
        let mut kind = rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == "loan")
            .unwrap()
            .clone();
        kind.id = "fief".into();
        kind.forced_end = [ForcedEnd::Forfeit, ForcedEnd::CloseOut];
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        book.credit.insert(2, Credit::new(500).unwrap());
        book.insert(Contract {
            kind: "fief".into(),
            parties: [1, 2],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 1,
                initial: OrderedBundle::default(),
                term: OrderedBundle::default(),
                final_payment: std::collections::BTreeMap::from([(Resource::Herd(0), 10)]).into(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        })
        .unwrap();
        let mut forfeit_book = book.clone();
        let mut kept = Herds([0, 10]);
        forfeit_book
            .end_forced(
                &mut kept,
                date(768, 2, 1),
                &[(1, 0)],
                &[kind.clone()],
                10,
                12,
            )
            .unwrap();
        assert_eq!(kept.0, [0, 10]);
        let mut returned = Herds([0, 10]);
        book.end_forced(&mut returned, date(768, 2, 1), &[(1, 1)], &[kind], 10, 12)
            .unwrap();
        assert_eq!(returned.0, [10, 0]);
    }

    #[test]
    fn two_unsettled_estates_dissolve_their_contract_without_credit_change() {
        let record = |a, b| Contract {
            kind: "fief".into(),
            parties: [a, b],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
            directions: Vec::new(),
        };
        let mut book = ContractBook::default();
        for pop in [1, 2, 3] {
            book.credit.insert(pop, Credit::new(500).unwrap());
        }
        book.estates.insert(
            1,
            EstateHold {
                pop: 1,
                place: "a".into(),
                ..EstateHold::default()
            },
        );
        book.estates.insert(
            2,
            EstateHold {
                pop: 2,
                place: "b".into(),
                ..EstateHold::default()
            },
        );
        book.estate_order = vec![1, 2];
        assert_eq!(book.insert(record(1, 2)), Some(1));
        assert_eq!(book.insert(record(1, 3)), Some(2));
        let mut restored = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
        let credit = restored.credit.clone();
        let estates = restored.estates.clone();
        assert_eq!(restored.dissolve_joint_estates(), vec![1]);
        assert_eq!(restored.credit, credit);
        assert_eq!(restored.estates, estates);
        assert!(restored.records.contains_key(&2));
        assert!(restored.dissolve_joint_estates().is_empty());
    }

    #[test]
    fn estate_stage_dissolves_two_dead_sides_without_moving_either_hold() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut a = crate::fixtures::place(&rules, 1);
        a.id = "a".into();
        a.pops[0].id = 1;
        a.pops[0].stock[oats] = 4;
        let mut b = crate::fixtures::place(&rules, 1);
        b.id = "b".into();
        b.pops[0].id = 2;
        b.pops[0].stock[oats] = 7;
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(400).unwrap());
        book.credit.insert(2, Credit::new(600).unwrap());
        book.capture_estate(&a, 0).unwrap();
        book.capture_estate(&b, 0).unwrap();
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        let direction = |payer| Direction {
            given_value: 0,
            payer,
            initial: OrderedBundle::default(),
            final_payment: BTreeMap::from([(resource, 10)]).into(),
            term: OrderedBundle::default(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        };
        book.insert(Contract {
            kind: "fixture".into(),
            parties: [1, 2],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![direction(0), direction(1)],
        })
        .unwrap();
        let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
        let holds = book.estates.clone();
        let credit = book.credit.clone();
        let mut state = crate::fixtures::world(vec![a, b]);
        settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
        assert!(book.records.is_empty());
        assert_eq!(book.estates, holds);
        assert_eq!(book.credit, credit);
        assert_eq!(
            (
                state.places[0].pops[0].stock[oats],
                state.places[1].pops[0].stock[oats]
            ),
            (4, 7)
        );
    }

    #[test]
    fn closeout_named_pass_pays_arrears_before_fractional_principal() {
        use std::collections::BTreeMap;
        #[derive(Clone)]
        struct Wallet(u64);
        impl SettlementHost for Wallet {
            fn transfer(
                &mut self,
                _: u64,
                _: u64,
                _: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                let paid = self.0.min(requested);
                self.0 -= paid;
                Ok(paid)
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Ok(1_000_000_000)
            }
        }
        let oats = Resource::Good(0);
        let mut wallet = Wallet(6);
        let result = pay_named_closeout(
            &mut wallet,
            1,
            2,
            &BTreeMap::from([(oats, 3)]).into(),
            &BTreeMap::from([(
                oats,
                PrincipalPart {
                    millionths: 4_500_000,
                    rounded: true,
                },
            )])
            .into(),
        )
        .unwrap();
        assert_eq!(wallet.0, 0);
        assert_eq!(result.due_value, 7_500_000_000);
        assert_eq!(result.arrears[&oats], 0);
        assert_eq!(
            result.principal[&oats],
            PrincipalPart {
                millionths: 1_500_000,
                rounded: true
            }
        );
    }

    #[test]
    fn closeout_substitutes_transfer_highest_value_first_without_erasing_debt() {
        use std::collections::BTreeMap;
        #[derive(Clone)]
        struct Wallet(BTreeMap<Resource, u64>);
        impl SettlementHost for Wallet {
            fn transfer(
                &mut self,
                _: u64,
                _: u64,
                resource: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                let amount = self.0.entry(resource).or_default();
                let paid = (*amount).min(requested);
                *amount -= paid;
                Ok(paid)
            }
            fn unit_value(&self, _: u64, resource: Resource) -> Result<u128, &'static str> {
                Ok(match resource {
                    Resource::Good(0) => 7_000_000_000,
                    _ => 6_000_000_000,
                })
            }
        }
        impl CloseoutHost for Wallet {
            fn substitutable(&self) -> Vec<Resource> {
                vec![Resource::Good(0), Resource::Good(1)]
            }
            fn available(&self, _: u64, resource: Resource) -> Result<u64, &'static str> {
                Ok(*self.0.get(&resource).unwrap_or(&0))
            }
        }
        let mut wallet = Wallet(BTreeMap::from([(Resource::Good(1), 3)]));
        let claim = NamedRemainder {
            arrears: OrderedBundle::default(),
            principal: BTreeMap::from([
                (
                    Resource::Good(0),
                    PrincipalPart {
                        millionths: 1_000_000,
                        rounded: false,
                    },
                ),
                (
                    Resource::Good(1),
                    PrincipalPart {
                        millionths: 1_000_000,
                        rounded: false,
                    },
                ),
            ])
            .into(),
            due_value: 13_000_000_000,
        };
        let paid = pay_substitutes(&mut wallet, 1, 2, &claim).unwrap();
        assert_eq!(paid.taken, vec![(1, 2)]);
        assert_eq!(paid.principal_left, 1_000_000_000);
        assert_eq!(wallet.0[&Resource::Good(1)], 1);
    }

    #[test]
    fn forced_successor_books_fractional_principal_without_an_initial_payment() {
        use std::collections::BTreeMap;
        let oats = Resource::Good(0);
        let principal = BTreeMap::from([(
            oats,
            PrincipalPart {
                millionths: 76_923,
                rounded: true,
            },
        )]);
        let loan =
            successor_loan(2, 1, date(768, 11, 1), principal.clone().into(), 10, 12).unwrap();
        assert_eq!(loan.parties, [2, 1]);
        assert_eq!(loan.directions[0].payer, 1);
        assert!(loan.directions[0].initial.is_empty());
        assert_eq!(loan.directions[0].principal, principal.into());
        assert_eq!(loan.directions[0].term[&oats].base_millionths, 76_923);
        assert_eq!(loan.directions[0].rate_pm, 10);
        assert!(successor_loan(2, 1, date(768, 11, 1), OrderedBundle::default(), 10, 12).is_none());
    }

    #[test]
    fn close_direction_transfers_substitutes_then_books_the_exact_remainder() {
        use std::collections::BTreeMap;
        #[derive(Clone)]
        struct Wallet(BTreeMap<Resource, u64>);
        impl SettlementHost for Wallet {
            fn transfer(
                &mut self,
                _: u64,
                _: u64,
                resource: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                let stock = self.0.entry(resource).or_default();
                let paid = (*stock).min(requested);
                *stock -= paid;
                Ok(paid)
            }
            fn unit_value(&self, _: u64, resource: Resource) -> Result<u128, &'static str> {
                Ok(if resource == Resource::Good(0) {
                    7_000_000_000
                } else {
                    6_000_000_000
                })
            }
        }
        impl CloseoutHost for Wallet {
            fn substitutable(&self) -> Vec<Resource> {
                vec![Resource::Good(0), Resource::Good(1), Resource::Good(2)]
            }
            fn available(&self, _: u64, resource: Resource) -> Result<u64, &'static str> {
                Ok(*self.0.get(&resource).unwrap_or(&0))
            }
        }
        let mut wallet = Wallet(BTreeMap::from([(Resource::Good(2), 3)]));
        let direction = Direction {
            given_value: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: BTreeMap::from([(Resource::Good(0), 1), (Resource::Good(1), 1)]).into(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        };
        let closed = close_direction(&mut wallet, 1, 2, &direction, false).unwrap();
        assert_eq!(wallet.0[&Resource::Good(2)], 1);
        assert_eq!(closed.paid_value, 12_000_000_000);
        assert_eq!(closed.resources, vec![Resource::Good(0), Resource::Good(1)]);
        assert_eq!(
            closed.outcome,
            DebtResolution::Successor {
                principal: vec![
                    PrincipalPart {
                        millionths: 76_923,
                        rounded: true
                    };
                    2
                ],
                loss_pm: 7
            }
        );
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The witness checks two opposite obligations and an initial-only direction together."
    )]
    fn closing_credits_each_direction_and_excludes_initial_only_payment() {
        use std::collections::BTreeMap;
        #[derive(Clone)]
        struct Wallet(BTreeMap<(u64, Resource), u64>);
        impl SettlementHost for Wallet {
            fn transfer(
                &mut self,
                payer: u64,
                receiver: u64,
                resource: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                let stock = self.0.entry((payer, resource)).or_default();
                let paid = (*stock).min(requested);
                *stock -= paid;
                *self.0.entry((receiver, resource)).or_default() += paid;
                Ok(paid)
            }
            fn unit_value(&self, _: u64, resource: Resource) -> Result<u128, &'static str> {
                Ok(if resource == Resource::Good(0) {
                    7_000_000_000
                } else {
                    6_000_000_000
                })
            }
        }
        impl CloseoutHost for Wallet {
            fn completion_context(
                &self,
                _: u64,
            ) -> Result<Option<(u64, FoodReference)>, &'static str> {
                Ok(Some((
                    1,
                    FoodReference {
                        price_milli: 6_000,
                        kcal: 72_000,
                    },
                )))
            }
            fn substitutable(&self) -> Vec<Resource> {
                vec![Resource::Good(0), Resource::Good(1), Resource::Good(2)]
            }
            fn available(&self, payer: u64, resource: Resource) -> Result<u64, &'static str> {
                Ok(*self.0.get(&(payer, resource)).unwrap_or(&0))
            }
        }
        let mut assets = Wallet(BTreeMap::from([
            ((1, Resource::Good(2)), 3),
            ((2, Resource::Good(0)), 1),
        ]));
        let direction = |payer, final_payment| Direction {
            given_value: 0,
            payer,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment,
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        };
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        book.credit.insert(2, Credit::new(500).unwrap());
        let initial_only = Direction {
            initial: OrderedBundle::new(vec![BundleItem {
                resource: Resource::Good(0),
                value: 1,
            }])
            .unwrap(),
            ..direction(1, OrderedBundle::default())
        };
        let no_whole_term = Direction {
            term: BTreeMap::from([(
                Resource::Good(1),
                TermItem {
                    base_millionths: 1,
                    arrears: 0,
                    carry: TermCarry::default(),
                },
            )])
            .into(),
            ..direction(1, OrderedBundle::default())
        };
        let record = Contract {
            kind: "fixture".into(),
            parties: [1, 2],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(1)).unwrap(),
            directions: vec![
                direction(
                    0,
                    BTreeMap::from([(Resource::Good(0), 1), (Resource::Good(1), 1)]).into(),
                ),
                direction(1, BTreeMap::from([(Resource::Good(0), 1)]).into()),
                initial_only,
                no_whole_term,
            ],
        };
        let id = book.insert(record).unwrap();
        book.close_records(&mut assets, date(768, 11, 1), &[id], 10, 12)
            .unwrap();
        assert_eq!(book.credit[&1].value(), 493);
        assert_eq!(book.credit[&2].value(), 520);
        assert_eq!(
            book.years[&1],
            CleanYear {
                owed: true,
                short: true
            }
        );
        assert_eq!(
            book.years[&2],
            CleanYear {
                owed: true,
                short: false
            }
        );
        assert_eq!(book.records.len(), 1);
        let loan = book.records.values().next().unwrap();
        assert_eq!(loan.parties, [2, 1]);
        assert!(loan.directions[0].initial.is_empty());

        // The last term is due before either direction closes.  The cow paid
        // in the second direction cannot fund the first direction's close-out.
        let mut assets = Wallet(BTreeMap::from([
            ((1, Resource::Good(2)), 1),
            ((2, Resource::Good(0)), 1),
        ]));
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        book.credit.insert(2, Credit::new(500).unwrap());
        let mut oat_term = direction(0, OrderedBundle::default());
        oat_term.term = BTreeMap::from([(
            Resource::Good(1),
            TermItem {
                base_millionths: 2_000_000,
                arrears: 0,
                carry: TermCarry::default(),
            },
        )])
        .into();
        oat_term.rate_pm = 1000;
        let id = book
            .insert(Contract {
                kind: "fixture".into(),
                parties: [1, 2],
                start: 0,
                number: 0,
                schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(1)).unwrap(),
                directions: vec![
                    oat_term,
                    direction(1, BTreeMap::from([(Resource::Good(0), 1)]).into()),
                ],
            })
            .unwrap();
        let closing = book.pay_due(&mut assets, date(768, 11, 1)).unwrap();
        assert_eq!(closing, vec![id]);
        assert_eq!(
            book.records[&id].directions[0].term[&Resource::Good(1)].arrears,
            2
        );
        book.close_records(&mut assets, date(768, 11, 1), &closing, 10, 12)
            .unwrap();
        assert_eq!(assets.0[&(1, Resource::Good(0))], 1);
        assert_eq!(assets.0[&(2, Resource::Good(2))], 1);
        assert_eq!(book.records.len(), 1);
        assert_eq!(book.records.values().next().unwrap().parties, [2, 1]);
        assert_eq!(book.credit[&1].value(), 400);
        assert_eq!(book.credit[&2].value(), 520);
    }

    #[test]
    fn older_due_contract_takes_stock_first_and_the_newer_records_arrears() {
        use std::collections::BTreeMap;
        #[derive(Clone)]
        struct Wallets(BTreeMap<u64, u64>);
        impl SettlementHost for Wallets {
            fn transfer(
                &mut self,
                payer: u64,
                receiver: u64,
                _: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                let balance = self.0.get_mut(&payer).ok_or("payer missing")?;
                let paid = (*balance).min(requested);
                *balance -= paid;
                *self.0.entry(receiver).or_default() += paid;
                Ok(paid)
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Ok(1_000_000_000)
            }
        }
        let oats = Resource::Good(0);
        let contract = |receiver| Contract {
            kind: "fixture".into(),
            parties: [1, receiver],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(2)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                term: BTreeMap::from([(
                    oats,
                    TermItem {
                        base_millionths: 10_000_000,
                        arrears: 0,
                        carry: TermCarry::default(),
                    },
                )])
                .into(),
                principal: OrderedBundle::default(),
                rate_pm: 1000,
                term_due_once: false,
            }],
        };
        let mut book = ContractBook::default();
        book.credit.insert(1, Credit::new(500).unwrap());
        assert_eq!(book.insert(contract(2)), Some(1));
        assert_eq!(book.insert(contract(3)), Some(2));
        let mut wallets = Wallets(BTreeMap::from([(1, 12)]));
        assert!(
            book.pay_due(&mut wallets, date(768, 11, 1))
                .unwrap()
                .is_empty()
        );
        assert_eq!((wallets.0[&1], wallets.0[&2], wallets.0[&3]), (0, 10, 2));
        assert_eq!(book.records[&2].directions[0].term[&oats].arrears, 8);
        assert_eq!(book.credit[&1].value(), 460);
        assert_eq!(
            book.years[&1],
            CleanYear {
                owed: true,
                short: true
            }
        );
        assert!(
            book.pay_due(&mut wallets, date(768, 11, 1))
                .unwrap()
                .is_empty()
        );
        assert_eq!((wallets.0[&2], wallets.0[&3]), (10, 2));
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The witness compares stage transfers, prices and food history together."
    )]
    fn live_world_due_transfer_admits_a_good_without_changing_culture_ledgers() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut payer = crate::fixtures::place(&rules, 1);
        payer.id = "payer".into();
        payer.pops[0].id = 11;
        payer.pops[0].stock[oats] = 10;
        let mut receiver = crate::fixtures::place(&rules, 1);
        receiver.id = "receiver".into();
        receiver.pops[0].id = 22;
        receiver.pops[0].stock[oats] = 0;
        let culture = payer.pops[0].culture.clone();
        let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
        let mut state = crate::fixtures::world(vec![payer, receiver]);
        state.culture_goods.insert(
            culture,
            crate::culture_goods::opening(
                &ids,
                &rules.culture_goods["isles"],
                &crate::culture_goods::Defaults::default(),
            ),
        );
        let ledgers = state.culture_goods.clone();
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        let mut book = ContractBook::default();
        book.credit.insert(11, Credit::new(500).unwrap());
        book.insert(Contract {
            kind: "fixture".into(),
            parties: [11, 22],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(2)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                term: BTreeMap::from([(
                    resource,
                    TermItem {
                        base_millionths: 10_000_000,
                        arrears: 0,
                        carry: TermCarry::default(),
                    },
                )])
                .into(),
                principal: OrderedBundle::default(),
                rate_pm: 1000,
                term_due_once: false,
            }],
        })
        .unwrap();
        let now = GameTime::from_date(date(768, 11, 1)).unwrap().hours();
        let mut noon = state.clone();
        noon.contracts = book.clone();
        run_noon_stage(&rules, &mut noon, date(768, 11, 1), &BTreeMap::new(), now).unwrap();
        assert_eq!(
            (
                noon.places[0].pops[0].stock[oats],
                noon.places[1].pops[0].stock[oats]
            ),
            (0, 10)
        );
        assert_eq!(noon.culture_goods, ledgers);
        let mut assets = WorldAssets::new(&rules, &state, &book, now).unwrap();
        assert_eq!(assets.can_receive_good(22, oats, 10), Some(true));
        assert!(assets.substitutable().contains(&resource));
        assert_eq!(assets.available(11, resource), Ok(10));
        assert_eq!(assets.available(11, resource), Ok(10));
        assert_eq!(assets.state.places[0].pops[0].stock[oats], 10);
        let payer_history = assets.state.places[0].pops[0]
            .consumption
            .food_history
            .expected_kcal();
        let receiver_history = assets.state.places[1].pops[0]
            .consumption
            .food_history
            .expected_kcal();
        assert!(
            book.pay_due(&mut assets, date(768, 11, 1))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            (
                assets.state.places[0].pops[0].stock[oats],
                assets.state.places[1].pops[0].stock[oats]
            ),
            (0, 10)
        );
        assert_eq!(assets.state.culture_goods, ledgers);
        assert_eq!(
            assets.state.places[0].pops[0]
                .consumption
                .food_history
                .expected_kcal(),
            payer_history
        );
        assert_eq!(
            assets.state.places[1].pops[0]
                .consumption
                .food_history
                .expected_kcal(),
            receiver_history + 10 * u128::from(rules.goods[oats].kcal)
        );
        assert_eq!(
            assets.state.places[1]
                .market
                .price(u32::try_from(oats).unwrap()),
            Some(rules.goods[oats].base_price * 1000)
        );
    }

    #[test]
    fn noon_day_loop_runs_due_contracts_once() {
        let mut rules = crate::fixtures::rules();
        let wood = crate::fixtures::good(&rules, "hemp");
        rules.goods[wood].pop_limit_milli = 100_000;
        let mut payer = crate::fixtures::place(&rules, 1);
        payer.id = "payer".into();
        payer.pops[0].id = 11;
        payer.pops[0].stock[wood] = 10;
        let mut receiver = crate::fixtures::place(&rules, 1);
        receiver.id = "receiver".into();
        receiver.pops[0].id = 22;
        receiver.pops[0].stock[wood] = 0;
        let mut state = crate::fixtures::world(vec![payer, receiver]);
        state.contracts.credit.insert(11, Credit::new(500).unwrap());
        state.contracts.credit.insert(22, Credit::new(500).unwrap());
        let resource = Resource::Good(u32::try_from(wood).unwrap());
        state
            .contracts
            .insert(Contract {
                kind: "loan".into(),
                parties: [11, 22],
                start: 0,
                number: 0,
                schedule: Schedule::new(date(768, 1, 2), Period::Days(31), Some(2)).unwrap(),
                directions: vec![Direction {
                    given_value: 0,
                    payer: 0,
                    initial: OrderedBundle::default(),
                    final_payment: OrderedBundle::default(),
                    term: std::collections::BTreeMap::from([(
                        resource,
                        TermItem {
                            base_millionths: 10_000_000,
                            arrears: 0,
                            carry: TermCarry::default(),
                        },
                    )])
                    .into(),
                    principal: OrderedBundle::default(),
                    rate_pm: 1000,
                    term_due_once: false,
                }],
            })
            .unwrap();
        crate::run_daily_economy(&rules, &mut state, date(768, 2, 2)).unwrap();
        assert_eq!(
            (
                state.places[0].pops[0].stock[wood],
                state.places[1].pops[0].stock[wood]
            ),
            (0, 10)
        );
        assert_eq!(state.contracts.records[&1].schedule.paid, 1);
    }

    #[test]
    fn matching_uses_live_stage_assets_and_kind_sides() {
        struct OneOffer(Offer);
        impl MatchPolicy for OneOffer {
            fn offers(
                &mut self,
                _: &ContractKind,
                seeker: u64,
                _: Date,
                _: &WorldAssets<'_>,
                _: &ContractBook,
            ) -> Result<Option<Vec<Offer>>, &'static str> {
                Ok((seeker == 22).then(|| vec![self.0.clone()]))
            }
        }
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut lender = crate::fixtures::place(&rules, 1);
        lender.id = "lender".into();
        lender.pops[0].id = 11;
        lender.pops[0].stock[oats] = 10;
        let mut borrower = crate::fixtures::place(&rules, 1);
        borrower.id = "borrower".into();
        borrower.pops[0].id = 22;
        let state = crate::fixtures::world(vec![lender, borrower]);
        let mut book = ContractBook::default();
        book.credit.insert(11, Credit::new(500).unwrap());
        book.credit.insert(22, Credit::new(500).unwrap());
        let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        let contract = Contract {
            kind: "loan".into(),
            parties: [11, 22],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(2)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: std::collections::BTreeMap::from([(resource, 10)]).into(),
                term: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        };
        let kind = rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == "loan")
            .unwrap()
            .clone();
        let mut policy = OneOffer(Offer {
            offerer: 11,
            distance_m: 0,
            order: (0, 0),
            offerer_accepts: true,
            seeker_accepts: true,
            contract,
        });
        match_in_world(&mut world, &mut book, date(768, 1, 1), &[kind], &mut policy).unwrap();
        assert_eq!(book.records.len(), 1);
        assert_eq!(
            (
                world.state.places[0].pops[0].stock[oats],
                world.state.places[1].pops[0].stock[oats]
            ),
            (0, 10)
        );
    }

    #[test]
    fn live_matching_shares_new_limit_across_grades_and_resets_next_month() {
        struct Fiefs {
            first_month: bool,
        }
        impl MatchPolicy for Fiefs {
            fn offers(
                &mut self,
                kind: &ContractKind,
                seeker: u64,
                today: Date,
                _: &WorldAssets<'_>,
                _: &ContractBook,
            ) -> Result<Option<Vec<Offer>>, &'static str> {
                let offerers: &[u64] = match (kind.id.as_str(), seeker, self.first_month) {
                    ("free_fief", 2, true) => &[1],
                    ("base_fief", 3, _) => &[1, 4],
                    _ => return Ok(None),
                };
                Ok(Some(
                    offerers
                        .iter()
                        .map(|&offerer| Offer {
                            offerer,
                            distance_m: offerer - 1,
                            order: (0, u32::try_from(offerer - 1).unwrap()),
                            offerer_accepts: true,
                            seeker_accepts: true,
                            contract: Contract {
                                kind: kind.id.clone(),
                                parties: [offerer, seeker],
                                start: 0,
                                number: 0,
                                schedule: Schedule::new(today, Period::Monthly, Some(12)).unwrap(),
                                directions: Vec::new(),
                            },
                        })
                        .collect(),
                ))
            }
        }
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 3);
        place.pops.push(place.pops[0].clone());
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
        }
        let state = crate::fixtures::world(vec![place]);
        let mut book = ContractBook::default();
        for pop in 1..=4 {
            book.credit.insert(pop, Credit::new(500).unwrap());
        }
        let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();
        let mut free = rules
            .contract_kinds
            .iter()
            .find(|kind| kind.id == "loan")
            .unwrap()
            .clone();
        free.id = "free_fief".into();
        let limit = NewLimit {
            group: "fief".into(),
            count: 1,
            window: LimitWindow::Month,
        };
        free.new_limits.insert(free.sides[0].clone(), limit.clone());
        free.new_limits.insert(free.sides[1].clone(), limit);
        let mut base = free.clone();
        base.id = "base_fief".into();
        let kinds = [free, base];
        let mut policy = Fiefs { first_month: true };
        let march = date(768, 3, 1);
        match_in_world(&mut world, &mut book, march, &kinds, &mut policy).unwrap();
        assert_eq!(book.records[&1].parties, [1, 2]);
        assert_eq!(book.records[&2].parties, [4, 3]);
        assert_eq!(
            book.matched_count(1, "fief", LimitWindow::Month, march),
            Some(1)
        );
        let april = date(768, 4, 1);
        assert_eq!(
            book.matched_count(1, "fief", LimitWindow::Month, april),
            Some(0)
        );
        policy.first_month = false;
        match_in_world(&mut world, &mut book, april, &kinds, &mut policy).unwrap();
        assert_eq!(book.records[&3].parties, [1, 3]);
    }

    #[test]
    fn january_stage_awards_the_previous_year_before_new_due_payments() {
        use std::collections::BTreeMap;
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut payer = crate::fixtures::place(&rules, 1);
        payer.id = "payer".into();
        payer.pops[0].id = 11;
        payer.pops[0].stock[oats] = 2;
        let mut receiver = crate::fixtures::place(&rules, 1);
        receiver.id = "receiver".into();
        receiver.pops[0].id = 22;
        let mut state = crate::fixtures::world(vec![payer, receiver]);
        state.contracts.credit.insert(11, Credit::new(500).unwrap());
        state.contracts.year = Some(768);
        state.contracts.years.insert(
            11,
            CleanYear {
                owed: true,
                short: false,
            },
        );
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        state
            .contracts
            .insert(Contract {
                kind: "fixture".into(),
                parties: [11, 22],
                start: 0,
                number: 0,
                schedule: Schedule::new(date(768, 12, 1), Period::Monthly, Some(2)).unwrap(),
                directions: vec![Direction {
                    given_value: 0,
                    payer: 0,
                    initial: OrderedBundle::default(),
                    final_payment: OrderedBundle::default(),
                    term: BTreeMap::from([(
                        resource,
                        TermItem {
                            base_millionths: 1_000_000,
                            arrears: 0,
                            carry: TermCarry::default(),
                        },
                    )])
                    .into(),
                    principal: OrderedBundle::default(),
                    rate_pm: 1000,
                    term_due_once: false,
                }],
            })
            .unwrap();
        run_due_and_close_stage(&rules, &mut state, date(769, 1, 1)).unwrap();
        assert_eq!(state.contracts.credit[&11].value(), 505);
        assert_eq!(
            state.contracts.years[&11],
            CleanYear {
                owed: true,
                short: false
            }
        );
        assert_eq!(state.places[1].pops[0].stock[oats], 1);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The witness exercises atomic rejection and nearest acceptable offer together."
    )]
    fn initial_payment_is_all_or_nothing_and_obeys_minimum_credit() {
        use std::collections::BTreeMap;
        #[derive(Clone, Debug, PartialEq, Eq)]
        struct Wallets {
            goods: BTreeMap<u64, u64>,
            capacity: u64,
        }
        impl SettlementHost for Wallets {
            fn transfer(
                &mut self,
                payer: u64,
                receiver: u64,
                _: Resource,
                requested: u64,
            ) -> Result<u64, &'static str> {
                let source = self.goods.get_mut(&payer).ok_or("payer missing")?;
                let paid = (*source).min(requested);
                *source -= paid;
                *self.goods.entry(receiver).or_default() += paid;
                Ok(paid)
            }
            fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
                Ok(1_000_000_000)
            }
        }
        impl InitialPaymentHost for Wallets {
            fn can_receive(
                &self,
                receiver: u64,
                _: Resource,
                requested: u64,
            ) -> Result<bool, &'static str> {
                Ok(self
                    .goods
                    .get(&receiver)
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(requested)
                    <= self.capacity)
            }
        }
        let offer = Contract {
            kind: "loan".into(),
            parties: [1, 2],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::new(vec![BundleItem {
                    resource: Resource::Good(0),
                    value: 10,
                }])
                .unwrap(),
                final_payment: OrderedBundle::default(),
                term: OrderedBundle::default(),
                principal: OrderedBundle::default(),
                rate_pm: 10,
                term_due_once: false,
            }],
        };
        let mut book = ContractBook::default();
        book.credit.insert(2, Credit::new(250).unwrap());
        let mut wallet = Wallets {
            goods: BTreeMap::from([(1, 9), (2, 0)]),
            capacity: 10,
        };
        let original = wallet.clone();
        assert_eq!(
            book.commit_initial(&mut wallet, offer.clone(), 2, Some(200)),
            Ok(None)
        );
        assert_eq!(wallet, original);
        assert!(book.records.is_empty());
        wallet.goods.insert(1, 10);
        wallet.capacity = 9;
        let original = wallet.clone();
        assert_eq!(
            book.commit_initial(&mut wallet, offer.clone(), 2, Some(200)),
            Ok(None)
        );
        assert_eq!(wallet, original);
        wallet.capacity = 10;
        assert_eq!(
            book.commit_initial(&mut wallet, offer.clone(), 2, Some(300)),
            Ok(None)
        );
        assert_eq!(
            book.commit_initial(&mut wallet, offer, 2, Some(200)),
            Ok(Some(1))
        );
        assert_eq!((wallet.goods[&1], wallet.goods[&2]), (0, 10));

        let terms = |lender| Contract {
            kind: "loan".into(),
            parties: [lender, 2],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::new(vec![BundleItem {
                    resource: Resource::Good(0),
                    value: 10,
                }])
                .unwrap(),
                final_payment: OrderedBundle::default(),
                term: OrderedBundle::default(),
                principal: OrderedBundle::default(),
                rate_pm: 10,
                term_due_once: false,
            }],
        };
        let mut book = ContractBook::default();
        book.credit.insert(2, Credit::new(250).unwrap());
        let mut wallet = Wallets {
            goods: BTreeMap::from([(1, 9), (2, 0), (3, 10)]),
            capacity: 10,
        };
        let offers = [
            Offer {
                offerer: 3,
                distance_m: 20,
                order: (0, 3),
                offerer_accepts: true,
                seeker_accepts: true,
                contract: terms(3),
            },
            Offer {
                offerer: 1,
                distance_m: 10,
                order: (0, 1),
                offerer_accepts: true,
                seeker_accepts: true,
                contract: terms(1),
            },
        ];
        let limit = NewLimit {
            group: "loan".into(),
            count: 1,
            window: LimitWindow::Month,
        };
        assert_eq!(
            book.match_offers(
                &mut wallet,
                2,
                "loan",
                100,
                Some(1),
                None,
                200,
                date(768, 10, 1),
                Some(&limit),
                None,
                &offers
            ),
            Ok(Some(1))
        );
        assert_eq!(
            (wallet.goods[&1], wallet.goods[&2], wallet.goods[&3]),
            (9, 10, 0)
        );
        assert_eq!(book.records[&1].parties, [3, 2]);
        assert_eq!(
            book.matched_count(1, "loan", LimitWindow::Month, date(768, 10, 1)),
            Some(0)
        );
        assert_eq!(
            book.matched_count(3, "loan", LimitWindow::Month, date(768, 10, 1)),
            Some(0)
        );
        assert_eq!(
            book.matched_count(2, "loan", LimitWindow::Month, date(768, 10, 1)),
            Some(1)
        );
        let mut capacity_book = ContractBook::default();
        capacity_book.credit.insert(2, Credit::new(250).unwrap());
        let mut capacity_wallet = Wallets {
            goods: BTreeMap::from([(1, 10), (2, 0), (3, 10)]),
            capacity: 5,
        };
        let mut smaller = terms(3);
        smaller.directions[0].initial = BTreeMap::from([(Resource::Good(0), 5)]).into();
        let candidates = [
            Offer {
                offerer: 1,
                distance_m: 1,
                order: (0, 1),
                offerer_accepts: true,
                seeker_accepts: true,
                contract: terms(1),
            },
            Offer {
                offerer: 3,
                distance_m: 2,
                order: (0, 3),
                offerer_accepts: true,
                seeker_accepts: true,
                contract: smaller,
            },
        ];
        assert_eq!(
            capacity_book.match_offers(
                &mut capacity_wallet,
                2,
                "loan",
                100,
                None,
                None,
                200,
                date(768, 10, 1),
                None,
                None,
                &candidates
            ),
            Ok(Some(1))
        );
        assert_eq!(capacity_book.records[&1].parties, [3, 2]);
        assert_eq!(
            (
                capacity_wallet.goods[&1],
                capacity_wallet.goods[&2],
                capacity_wallet.goods[&3]
            ),
            (10, 5, 5)
        );
        book.credit.insert(1, Credit::new(250).unwrap());
        wallet.goods.insert(1, 0);
        let mut reverse = terms(2);
        reverse.parties = [2, 1];
        let next_offer = [Offer {
            offerer: 2,
            distance_m: 1,
            order: (0, 2),
            offerer_accepts: true,
            seeker_accepts: true,
            contract: reverse,
        }];
        assert_eq!(
            book.match_offers(
                &mut wallet,
                1,
                "loan",
                100,
                Some(1),
                Some(1),
                200,
                date(768, 10, 1),
                Some(&limit),
                None,
                &next_offer
            ),
            Ok(Some(2))
        );
        assert_eq!(
            book.matched_count(2, "loan", LimitWindow::Month, date(768, 10, 1)),
            Some(1)
        );
    }

    #[test]
    fn ck517_initial_food_transfer_records_both_legs_and_refusal_records_neither() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(index + 1).unwrap();
            pop.workers = 100;
            pop.dependents = 0;
            pop.stock.fill(0);
            pop.consumption.food_history = crate::food_energy::FoodHistory::default();
            pop.consumption.food_out_history = crate::food_energy::FoodHistory::default();
        }
        place.pops[0].stock[oats] = 2;
        let state = crate::fixtures::world(vec![place]);
        let offer = Contract {
            kind: "loan".into(),
            parties: [1, 2],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(2)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::new(vec![BundleItem {
                    resource: Resource::Good(u32::try_from(oats).unwrap()),
                    value: 2,
                }])
                .unwrap(),
                final_payment: OrderedBundle::default(),
                term: OrderedBundle::default(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        };
        let mut book = ContractBook::default();
        let mut assets = WorldAssets::new(&rules, &state, &book, 0).unwrap();
        assert_eq!(
            book.commit_initial(&mut assets, offer.clone(), 2, None),
            Ok(Some(1))
        );
        assert_eq!(
            assets.state.places[0].pops[0]
                .consumption
                .food_out_history
                .expected_kcal(),
            81_200
        );
        assert_eq!(
            assets.state.places[0].pops[1]
                .consumption
                .food_history
                .expected_kcal(),
            81_200
        );

        let mut blocked_state = state;
        let pop = &mut blocked_state.places[0].pops[1];
        pop.stock[oats] =
            crate::pop_store_accepts(&rules, pop.workers, &pop.stock, oats, u64::MAX).unwrap();
        let mut blocked_book = ContractBook::default();
        let mut blocked = WorldAssets::new(&rules, &blocked_state, &blocked_book, 0).unwrap();
        assert_eq!(
            blocked_book.commit_initial(&mut blocked, offer, 2, None),
            Ok(None)
        );
        assert_eq!(blocked.state, blocked_state);
        assert!(blocked_book.records.is_empty());
    }

    #[test]
    fn due_receipt_overflow_never_becomes_arrears() {
        use std::collections::BTreeMap;
        let mut rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        rules.goods[oats].pop_limit_milli = 1000;
        let mut payer = crate::fixtures::place(&rules, 1);
        payer.id = "payer".into();
        payer.pops[0].id = 11;
        payer.pops[0].stock[oats] = 10;
        let mut receiver = crate::fixtures::place(&rules, 2);
        receiver.id = "receiver".into();
        receiver.pops[0].id = 22;
        receiver.pops[1].id = 33;
        let people = receiver.pops[0].workers + receiver.pops[0].dependents;
        receiver.pops[0].stock[oats] = people - 3;
        receiver.pops[1].stock[oats] = 0;
        let state = crate::fixtures::world(vec![payer, receiver]);
        let resource = Resource::Good(u32::try_from(oats).unwrap());
        let mut book = ContractBook::default();
        for id in [11, 22, 33] {
            book.credit.insert(id, Credit::new(500).unwrap());
        }
        book.insert(Contract {
            kind: "fixture".into(),
            parties: [11, 22],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(2)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                term: BTreeMap::from([(
                    resource,
                    TermItem {
                        base_millionths: 10_000_000,
                        arrears: 0,
                        carry: TermCarry::default(),
                    },
                )])
                .into(),
                principal: OrderedBundle::default(),
                rate_pm: 1000,
                term_due_once: false,
            }],
        })
        .unwrap();
        let now = GameTime::from_date(date(768, 11, 1)).unwrap().hours();
        let assets = WorldAssets::new(&rules, &state, &book, now).unwrap();
        assert_eq!(assets.can_receive_good(22, oats, 10), Some(false));
        let payer_out = state.places[0].pops[0]
            .consumption
            .food_out_history
            .expected_kcal();
        let receiver_in = state.places[1].pops[0]
            .consumption
            .food_history
            .expected_kcal();
        let alms_in = state.places[1].pops[1]
            .consumption
            .food_history
            .expected_kcal();
        let mut noon = state.clone();
        noon.contracts = book.clone();
        run_noon_stage(&rules, &mut noon, date(768, 11, 1), &BTreeMap::new(), now).unwrap();
        let item = noon.contracts.records[&1].directions[0]
            .term
            .get(resource)
            .unwrap()
            .clone();
        let r = &noon.places[1];
        assert_eq!(item.arrears, 0);
        assert_eq!(noon.contracts.credit[&11].value(), 500);
        assert_eq!(noon.places[0].pops[0].stock[oats], 0);
        assert_eq!(r.pops[0].stock[oats], people);
        assert_eq!(r.pops[1].stock[oats], 7);
        assert_eq!(r.counters.current.losses, 0);
        assert_eq!(
            noon.places[0].pops[0]
                .consumption
                .food_out_history
                .expected_kcal()
                - payer_out,
            406_000
        );
        assert_eq!(
            r.pops[0].consumption.food_history.expected_kcal() - receiver_in,
            121_800
        );
        assert_eq!(
            r.pops[1].consumption.food_history.expected_kcal() - alms_in,
            284_200
        );
    }

    #[test]
    fn offering_side_only_limit_applies_when_roles_reverse() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 3);
        for (i, pop) in place.pops.iter_mut().enumerate() {
            pop.id = [1, 2, 3][i];
        }
        let mut other = crate::fixtures::place(&rules, 1);
        other.id = "other".into();
        other.pops[0].id = 4;
        let state = crate::fixtures::world(vec![place, other]);
        let mut book = ContractBook::default();
        for id in 1..=4 {
            book.credit.insert(id, Credit::new(500).unwrap());
        }
        let now = GameTime::from_date(date(768, 3, 3)).unwrap().hours();
        let mut world = WorldAssets::new(&rules, &state, &book, now).unwrap();
        let limit = NewLimit {
            group: "g".into(),
            count: 1,
            window: LimitWindow::Month,
        };
        let offer = |offerer: u64, seeker: u64, d: u64| Offer {
            offerer,
            distance_m: d,
            order: (0, u32::try_from(offerer).unwrap()),
            offerer_accepts: true,
            seeker_accepts: true,
            contract: Contract {
                kind: "k".into(),
                parties: [offerer, seeker],
                start: 0,
                number: 0,
                schedule: Schedule::new(date(768, 3, 3), Period::Monthly, Some(1)).unwrap(),
                directions: Vec::new(),
            },
        };
        // 3 March: A=1 offers to S=2.
        let n = book
            .match_offers(
                &mut world,
                2,
                "k",
                u64::MAX,
                None,
                None,
                0,
                date(768, 3, 3),
                None,
                Some(&limit),
                &[offer(1, 2, 0)],
            )
            .unwrap();
        assert!(n.is_some());
        assert_eq!(
            book.matched_count(1, "g", LimitWindow::Month, date(768, 3, 3)),
            Some(1)
        );
        assert_eq!(
            book.matched_count(2, "g", LimitWindow::Month, date(768, 3, 3)),
            Some(0)
        );
        // 10 March: A seeks, B=3 offers.
        let n = book
            .match_offers(
                &mut world,
                1,
                "k",
                u64::MAX,
                None,
                None,
                0,
                date(768, 3, 10),
                None,
                Some(&limit),
                &[offer(3, 1, 0)],
            )
            .unwrap();
        assert!(n.is_some());
        assert_eq!(
            book.matched_count(1, "g", LimitWindow::Month, date(768, 3, 10)),
            Some(1)
        );
        assert_eq!(
            book.matched_count(3, "g", LimitWindow::Month, date(768, 3, 10)),
            Some(1)
        );
        // A later seeker (4) is refused A's offer and takes C (also at count? use 2 as offerer with count 0).
        let n = book
            .match_offers(
                &mut world,
                4,
                "k",
                u64::MAX,
                None,
                None,
                0,
                date(768, 3, 12),
                None,
                Some(&limit),
                &[offer(1, 4, 0), offer(2, 4, 5)],
            )
            .unwrap()
            .unwrap();
        assert_eq!(book.records[&n].parties, [2, 4]);
    }
}
