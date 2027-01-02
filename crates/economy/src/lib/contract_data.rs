//! The contracts between pops as they are saved, with what they hold back of the goods and animals of a place.

#[path = "contract_data/schedules.rs"]
pub(crate) mod schedules;

#[path = "contract_data/book.rs"]
pub(crate) mod book;
#[path = "contract_data/draws.rs"]
pub(crate) mod draws;
#[path = "contract_data/kinds.rs"]
pub(crate) mod kinds;
#[path = "contract_data/locks.rs"]
pub(crate) mod locks;
#[path = "contract_data/security.rs"]
pub(crate) mod security;
#[path = "contract_data/stage.rs"]
pub(crate) mod stage;
use crate::contract_data::book::FoodReference;
use crate::population::Sex;
use ck_sim::{Canonical, CanonicalError, Reader};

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

/// Compute a whole-unit share of opening stock, flooring once.
#[must_use]
pub fn whole_share(stock: u64, weight: u64, total_weight: u64) -> Option<u64> {
    if total_weight == 0 || weight > total_weight {
        return None;
    }
    u64::try_from(u128::from(stock) * u128::from(weight) / u128::from(total_weight)).ok()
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

/// One saved harvest-labour shift held by a base client pop inside a lord's crop job (CK-475 §4.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabourShift {
    /// Contract creation number binding this labour shift.
    pub contract: u64,
    /// Sex of the labour workers in this shift.
    pub sex: Sex,
    /// Remaining daily production mornings to serve; released straight to free pool at zero.
    pub remaining_days: u8,
    /// Number of workers sharing `(contract, sex, remaining_days)`.
    pub count: u64,
}

impl Canonical for LabourShift {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.contract.encode(out)?;
        match self.sex {
            Sex::Man => 0_u8,
            Sex::Woman => 1_u8,
        }
        .encode(out)?;
        self.remaining_days.encode(out)?;
        self.count.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let contract = u64::decode(input)?;
        let sex = match u8::decode(input)? {
            0 => Sex::Man,
            1 => Sex::Woman,
            tag => {
                return Err(CanonicalError::BadTag {
                    ty: "labour shift sex",
                    tag,
                });
            }
        };
        let remaining_days = u8::decode(input)?;
        let count = u64::decode(input)?;
        if contract == 0 || count == 0 {
            return Err(CanonicalError::BadTag {
                ty: "labour shift",
                tag: 0,
            });
        }
        Ok(Self {
            contract,
            sex,
            remaining_days,
            count,
        })
    }
}
