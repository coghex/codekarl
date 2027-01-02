//! Saved clothing balance and condition.

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader};

/// One available clothing good, in stable rules order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClothingGood {
    /// Stock units available to open.
    pub units: u64,
    /// The opening price per unit.
    pub price_milli: u64,
    /// Person-days provided by one unit.
    pub person_days: u64,
}

/// Saved clothing balance in tenths of person-days and its exact condition carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClothingState {
    /// Opened person-days, in tenths.
    pub balance_tenths: u64,
    /// Clothing condition in per-mille.
    pub condition_pm: u16,
    carry: ExactRatio,
}

impl Default for ClothingState {
    fn default() -> Self {
        Self {
            balance_tenths: 0,
            condition_pm: 1000,
            carry: ExactRatio::ZERO,
        }
    }
}

impl ClothingState {
    /// Consume a day's need, opening the cheapest whole units first.
    /// Returns the met share and units opened, or none without mutation on overflow or invalid data.
    pub fn day(&mut self, need_tenths: u64, goods: &mut [ClothingGood]) -> Option<(u16, Vec<u64>)> {
        if self.condition_pm > 1000 || goods.iter().any(|good| good.person_days == 0) {
            return None;
        }
        let mut next = self.clone();
        let mut stocks = goods.to_vec();
        let mut opened = vec![0_u64; stocks.len()];
        let mut order = (0..stocks.len()).collect::<Vec<_>>();
        order.sort_by(|&a, &b| {
            (u128::from(stocks[a].price_milli) * u128::from(stocks[b].person_days))
                .cmp(&(u128::from(stocks[b].price_milli) * u128::from(stocks[a].person_days)))
                .then_with(|| a.cmp(&b))
        });
        for index in order {
            if next.balance_tenths >= need_tenths {
                break;
            }
            let supply = stocks[index].person_days.checked_mul(10)?;
            let units = (need_tenths - next.balance_tenths)
                .div_ceil(supply)
                .min(stocks[index].units);
            stocks[index].units -= units;
            opened[index] = units;
            next.balance_tenths = next
                .balance_tenths
                .checked_add(units.checked_mul(supply)?)?;
        }
        let taken = next.balance_tenths.min(need_tenths);
        next.balance_tenths -= taken;
        let met = if need_tenths == 0 {
            1000
        } else {
            u16::try_from(u128::from(taken) * 1000 / u128::from(need_tenths)).ok()?
        };
        let delta = if met == 1000 {
            ExactRatio::from_signed(i128::from(1000 - next.condition_pm), 30)
        } else {
            -ExactRatio::from_signed(i128::from(1000 - met), 180)
        };
        next.carry += delta;
        let whole = next.carry.to_integer();
        let change = i64::try_from(whole.clone()).ok()?;
        let condition = i64::from(next.condition_pm)
            .checked_add(change)?
            .clamp(0, 1000);
        next.carry -= ExactRatio::from_integer(whole);
        let zero = ExactRatio::ZERO;
        if (condition == 0 && next.carry < zero) || (condition == 1000 && next.carry > zero) {
            next.carry = zero;
        }
        next.condition_pm = u16::try_from(condition).ok()?;
        *self = next;
        goods.clone_from_slice(&stocks);
        Some((met, opened))
    }
}

impl Canonical for ClothingState {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.balance_tenths.encode(out)?;
        self.condition_pm.encode(out)?;
        crate::population::encode_signed(&self.carry, out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let balance_tenths = u64::decode(input)?;
        let condition_pm = u16::decode(input)?;
        let carry = crate::population::decode_signed(input)?;
        if condition_pm > 1000 || carry <= ExactRatio::from(-1) || carry >= ExactRatio::ONE {
            return Err(CanonicalError::BadTag {
                ty: "clothing condition",
                tag: 0,
            });
        }
        Ok(Self {
            balance_tenths,
            condition_pm,
            carry,
        })
    }
}

/// Clothing need in tenths of a person-day, including both sexes.
#[must_use]
pub fn daily_need(population: &crate::population::Population) -> Option<u64> {
    let mut need = 0_u128;
    for sex in [crate::population::Sex::Man, crate::population::Sex::Woman] {
        for (stage, rate) in [
            (crate::population::Stage::Infant, 3_u128),
            (crate::population::Stage::Child, 6),
            (crate::population::Stage::Adult, 10),
            (crate::population::Stage::Disabled, 10),
            (crate::population::Stage::Elder, 10),
        ] {
            need = need.checked_add(u128::from(population.cell_count(sex, stage)) * rate)?;
        }
    }
    u64::try_from(need).ok()
}

/// Clothing held in tenths of a person-day, including opened balance.
///
/// # Errors
/// Rejects inconsistent stock dimensions or an arithmetic overflow.
pub fn holding(
    rules: &crate::Rules,
    stock: &[u64],
    balance: u64,
) -> Result<u128, crate::DataError> {
    if stock.len() != rules.goods.len() {
        return Err(crate::missing_data(
            "clothing.stock".into(),
            "stock dimensions do not match goods",
        ));
    }
    rules
        .goods
        .iter()
        .zip(stock)
        .try_fold(u128::from(balance), |total, (good, count)| {
            u128::from(*count)
                .checked_mul(u128::from(good.clothing_person_days))
                .and_then(|v| v.checked_mul(10))
                .and_then(|v| total.checked_add(v))
                .ok_or_else(|| crate::missing_data("clothing.holding".into(), "holding overflow"))
        })
}

/// Clothing held by a pop, including its storehouse accounts, in tenths of a person-day.
///
/// # Errors
/// Rejects missing pop accounts, inconsistent stock dimensions, or arithmetic overflow.
pub fn holding_with_accounts(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop_index: usize,
) -> Result<u128, crate::DataError> {
    let pop = place
        .pops
        .get(pop_index)
        .ok_or_else(|| crate::missing_data("clothing.pop".into(), "missing pop"))?;
    let mut total = holding(rules, &pop.stock, pop.clothing_state.balance_tenths)?;
    for accounts in place
        .buildings
        .iter()
        .filter_map(|building| building.storehouse_accounts.as_ref())
    {
        let stock = accounts
            .pops
            .get(pop_index)
            .ok_or_else(|| crate::missing_data("clothing.account".into(), "missing pop account"))?;
        total = total
            .checked_add(holding(rules, stock, 0)?)
            .ok_or_else(|| crate::missing_data("clothing.holding".into(), "holding overflow"))?;
    }
    Ok(total)
}

/// Whole clothing goods that can be sold while retaining the target, dearest first.
///
/// # Errors
/// Returns an error for prices or stock that do not fit the goods.
///
/// # Panics
/// It does not in practice: what is sold is bounded by the stock.
pub fn spare(
    rules: &crate::Rules,
    stock: &[u64],
    balance: u64,
    target: u128,
    prices: &[u64],
) -> Result<Vec<u64>, crate::DataError> {
    if prices.len() != rules.goods.len() {
        return Err(crate::missing_data(
            "clothing.prices".into(),
            "price dimensions do not match goods",
        ));
    }
    let mut held = holding(rules, stock, balance)?;
    let mut result = vec![0; rules.goods.len()];
    let mut order = rules
        .goods
        .iter()
        .enumerate()
        .filter_map(|(i, good)| (good.clothing_person_days > 0).then_some(i))
        .collect::<Vec<_>>();
    order.sort_by(|&a, &b| {
        (u128::from(prices[b]) * u128::from(rules.goods[a].clothing_person_days))
            .cmp(&(u128::from(prices[a]) * u128::from(rules.goods[b].clothing_person_days)))
            .then_with(|| a.cmp(&b))
    });
    for i in order {
        let supply = u128::from(rules.goods[i].clothing_person_days) * 10;
        let units = u128::from(stock[i]).min(held.saturating_sub(target) / supply);
        result[i] = u64::try_from(units).expect("bounded by stock");
        held -= units * supply;
    }
    Ok(result)
}

/// Draw toward a year of clothing when holdings fall below sixty days.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn draw(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop_index: usize,
    prices: &[u64],
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
) -> Result<(), crate::DataError> {
    draw_with_locks(
        rules,
        place,
        pop_index,
        prices,
        owners,
        allowances,
        &crate::contracts::PlaceEstateLocks::default(),
        &mut crate::OwnerTurn::outside(),
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "The owner draw coordinates supply assignments and estate locks in priority order."
)]
#[expect(
    clippy::too_many_arguments,
    reason = "The draw needs the stock, its locks and the household's turn."
)]
pub(super) fn draw_with_locks(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    pop_index: usize,
    prices: &[u64],
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    locks: &crate::contracts::PlaceEstateLocks,
    turn: &mut crate::OwnerTurn<'_>,
) -> Result<(), crate::DataError> {
    let fail = || {
        crate::missing_data(
            "clothing.draw".into(),
            "invalid stock or arithmetic overflow",
        )
    };
    if prices.len() != rules.goods.len() || place.pops[pop_index].stock.len() != rules.goods.len() {
        return Err(fail());
    }
    let need = u128::from(daily_need(&place.pops[pop_index].cells).ok_or_else(fail)?);
    if need == 0 {
        return Ok(());
    }
    let mut ranking = rules
        .goods
        .iter()
        .enumerate()
        .filter_map(|(i, g)| (g.clothing_person_days > 0).then_some(i))
        .collect::<Vec<_>>();
    ranking.sort_by(|&a, &b| {
        (u128::from(prices[a]) * u128::from(rules.goods[b].clothing_person_days))
            .cmp(&(u128::from(prices[b]) * u128::from(rules.goods[a].clothing_person_days)))
            .then_with(|| a.cmp(&b))
    });
    let stock = &place.pops[pop_index].stock;
    let available = if locks.is_empty() {
        None
    } else {
        Some(
            stock
                .iter()
                .enumerate()
                .map(|(good, &amount)| {
                    locks
                        .personal_available(pop_index, good, amount)
                        .ok_or_else(fail)
                })
                .collect::<Result<Vec<_>, _>>()?,
        )
    };
    let mut holding = holding(
        rules,
        available.as_deref().unwrap_or(stock),
        place.pops[pop_index].clothing_state.balance_tenths,
    )?;
    if holding >= need.checked_mul(60).ok_or_else(fail)? {
        return Ok(());
    }
    let buildings = crate::unlocked_buildings(rules, place, locks).ok_or_else(fail)?;
    let protected = crate::unlocked_supply_protection(rules, place, &buildings, prices)?;
    let target = need.checked_mul(365).ok_or_else(fail)?;
    for building_index in crate::needs_draw_order(&place.buildings) {
        if holding >= target {
            break;
        }
        let owner_shares = owners.get(building_index).ok_or_else(fail)?;
        if owner_shares[pop_index] == 0 {
            continue;
        }
        for &i in &ranking {
            if holding >= target {
                break;
            }
            let supply = u128::from(rules.goods[i].clothing_person_days) * 10;
            let storehouse = place.buildings[building_index]
                .storehouse_accounts
                .is_some();
            let physical =
                if let Some(accounts) = &place.buildings[building_index].storehouse_accounts {
                    accounts.communal[i]
                } else {
                    place.buildings[building_index].stock[i]
                };
            let mut available = locks
                .building_available(
                    building_index,
                    crate::contracts::Resource::Good(u32::try_from(i).map_err(|_| fail())?),
                    physical,
                )
                .ok_or_else(fail)?
                .saturating_sub(protected[building_index][i]);
            let pool = crate::TurnPool::Free(i);
            if storehouse {
                available = available.min(allowances[pop_index][i]);
            } else {
                available = turn.most(owner_shares, building_index, pool, available);
            }
            let wanted = (target - holding)
                .div_ceil(supply)
                .min(u128::from(available));
            let offered = u64::try_from(wanted).map_err(|_| fail())?;
            let moved =
                offered - crate::receive_pop(rules, &mut place.pops[pop_index], i, offered)?;
            turn.took(building_index, pool, moved);
            let good = u32::try_from(i).map_err(|_| fail())?;
            let before = place.pops[pop_index].stock[i]
                .checked_sub(moved)
                .ok_or_else(fail)?;
            let building = &mut place.buildings[building_index];
            let ages = if storehouse {
                &mut building.recipe_state.communal_spoilage
            } else {
                &mut building.recipe_state.stock_spoilage
            };
            ages.transfer(
                &mut place.pops[pop_index].consumption.stock_spoilage,
                good,
                physical,
                moved,
                before,
                1,
            )
            .ok_or_else(fail)?;
            let locked = locks
                .building_good_split(building_index, good)
                .ok_or_else(fail)?;
            crate::daily_production::debit_building(
                &mut place.buildings[building_index],
                i,
                moved,
                locked,
                crate::daily_production::DrawSource::Ordinary,
            )
            .ok_or_else(fail)?;
            crate::workshop_earnings::taken_home(
                rules,
                &mut place.buildings[building_index],
                i,
                moved,
                prices[i],
            )?;
            if storehouse {
                allowances[pop_index][i] -= moved;
            }
            holding = holding
                .checked_add(u128::from(moved).checked_mul(supply).ok_or_else(fail)?)
                .ok_or_else(fail)?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn consume(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
    prices: &[u64],
    ledger: &mut crate::DailyConsumptionLedger,
) -> Result<(), crate::DataError> {
    consume_with_locks(
        rules,
        pop,
        0,
        prices,
        ledger,
        &crate::contracts::PlaceEstateLocks::default(),
    )
}

pub(super) fn consume_with_locks(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
    pop_index: usize,
    prices: &[u64],
    ledger: &mut crate::DailyConsumptionLedger,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(), crate::DataError> {
    let fail = || {
        crate::missing_data(
            "clothing".to_owned(),
            "invalid clothing stock or arithmetic overflow",
        )
    };
    if pop.stock.len() != rules.goods.len()
        || prices.len() != rules.goods.len()
        || ledger.opened.len() != rules.goods.len()
    {
        return Err(fail());
    }
    let indices = rules
        .goods
        .iter()
        .enumerate()
        .filter_map(|(i, good)| (good.clothing_person_days > 0).then_some(i))
        .collect::<Vec<_>>();
    let mut goods = indices
        .iter()
        .map(|&i| {
            Ok(ClothingGood {
                units: locks
                    .personal_available(pop_index, i, pop.stock[i])
                    .ok_or_else(fail)?,
                price_milli: prices[i],
                person_days: rules.goods[i].clothing_person_days,
            })
        })
        .collect::<Result<Vec<_>, crate::DataError>>()?;
    let need = daily_need(&pop.cells).ok_or_else(fail)?;
    let (_, opened) = pop.clothing_state.day(need, &mut goods).ok_or_else(fail)?;
    for ((&index, good), opened) in indices.iter().zip(goods).zip(opened) {
        let reserved = pop.stock[index]
            .checked_sub(
                locks
                    .personal_available(pop_index, index, pop.stock[index])
                    .ok_or_else(fail)?,
            )
            .ok_or_else(fail)?;
        let mut consumed_age = crate::spoilage::Ages::default();
        pop.consumption
            .stock_spoilage
            .transfer(
                &mut consumed_age,
                u32::try_from(index).map_err(|_| fail())?,
                pop.stock[index],
                opened,
                0,
                1,
            )
            .ok_or_else(fail)?;
        pop.stock[index] = good.units.checked_add(reserved).ok_or_else(fail)?;
        ledger.opened[index] = ledger.opened[index].checked_add(opened).ok_or_else(fail)?;
        ledger.record_culture_opening(&pop.culture, index, opened)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_cheapest_per_person_day_and_keeps_whole_unit_remainder() {
        let mut population = crate::population::Population::default();
        population.men.infants = 1;
        population.women.children = 1;
        population.women.adults = 1;
        assert_eq!(daily_need(&population), Some(19));
        let mut goods = [
            ClothingGood {
                units: 1,
                price_milli: 900,
                person_days: 150,
            },
            ClothingGood {
                units: 1,
                price_milli: 400,
                person_days: 120,
            },
        ];
        let mut clothing = ClothingState::default();
        assert_eq!(clothing.day(19, &mut goods), Some((1000, vec![0, 1])));
        assert_eq!(clothing.balance_tenths, 1181);
        assert_eq!(goods[1].units, 0);
    }

    #[test]
    fn condition_carry_survives_save_and_does_not_accumulate_beyond_zero() {
        let mut clothing = ClothingState::default();
        for _ in 0..17 {
            clothing.day(10, &mut []).unwrap();
        }
        let mut bytes = Vec::new();
        clothing.encode(&mut bytes).unwrap();
        let mut restored = ClothingState::decode(&mut Reader::new(&bytes)).unwrap();
        clothing.day(10, &mut []).unwrap();
        restored.day(10, &mut []).unwrap();
        assert_eq!(clothing, restored);
        assert_eq!(clothing.condition_pm, 900);
        for _ in 0..180 {
            clothing.day(10, &mut []).unwrap();
        }
        assert_eq!(clothing.condition_pm, 0);
        let mut supplied = [ClothingGood {
            units: 1,
            price_milli: 1,
            person_days: 150,
        }];
        clothing.day(10, &mut supplied).unwrap();
        assert_eq!(clothing.condition_pm, 33);
    }

    #[test]
    fn pooled_holdings_include_open_balance_and_keep_a_year_before_selling() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
        let rules = crate::Rules::load(path).unwrap();
        let woollen = rules
            .goods
            .iter()
            .position(|g| g.id == "woollen_cloth")
            .unwrap();
        let linen = rules.goods.iter().position(|g| g.id == "linen").unwrap();
        let mut stock = vec![0; rules.goods.len()];
        stock[woollen] = 2;
        stock[linen] = 2;
        let prices = rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect::<Vec<_>>();
        assert_eq!(holding(&rules, &stock, 100).unwrap(), 7600);
        let available = spare(&rules, &stock, 100, 2000, &prices).unwrap();
        assert_eq!((available[woollen], available[linen]), (1, 2));
        assert!(holding(&rules, &stock[..1], 0).is_err());
    }

    #[test]
    fn shipped_clothing_goods_author_person_days() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
        let mut rules = crate::Rules::load(path).unwrap();
        for (id, expected) in [("linen", 150), ("woollen_cloth", 225), ("leather", 80)] {
            assert_eq!(
                rules
                    .goods
                    .iter()
                    .find(|good| good.id == id)
                    .unwrap()
                    .clothing_person_days,
                expected
            );
        }
        rules
            .goods
            .iter_mut()
            .find(|good| good.id == "woollen_cloth")
            .unwrap()
            .clothing_person_days = 0;
        assert!(rules.validate("test").is_err());
    }
}
