//! Production history, upkeep valuation, and opening maintenance prices.

use num_bigint::BigInt;

use super::standing_units;
pub use crate::rules_data::building_class_supply;
pub use crate::state_records::condition::ProductionValueRing;

/// Compare two `(good_index, supply)` candidates by `price / supply` without heap allocation
/// unless the 128-bit cross-product overflows.
#[inline]
#[must_use]
pub fn compare_class_rate(
    prices: &[u64],
    a: (usize, u128),
    b: (usize, u128),
) -> std::cmp::Ordering {
    match (
        u128::from(prices[a.0]).checked_mul(b.1),
        u128::from(prices[b.0]).checked_mul(a.1),
    ) {
        (Some(left), Some(right)) => left.cmp(&right),
        _ => (num_bigint::BigUint::from(prices[a.0]) * num_bigint::BigUint::from(b.1))
            .cmp(&(num_bigint::BigUint::from(prices[b.0]) * num_bigint::BigUint::from(a.1))),
    }
}

/// Rank maintenance goods with their effective supplies by opening price per effective unit.
///
/// # Errors
/// Returns an error when `prices` does not match the goods.
pub fn building_class_ranking_with_supply(
    rules: &crate::Rules,
    prices: &[u64],
    class: &str,
) -> Result<Vec<(usize, u128)>, crate::DataError> {
    if prices.len() != rules.goods.len() {
        return Err(crate::missing_data(
            "building.class".into(),
            "price dimensions",
        ));
    }
    let mut members = Vec::new();
    let _ = rules.for_each_building_class_member::<()>(class, |index, supply| {
        members.push((index, supply));
        Ok(())
    });
    members.sort_by(|&a, &b| compare_class_rate(prices, a, b));
    Ok(members)
}

/// Rank maintenance goods by opening price per effective unit.
///
/// # Errors
/// Rejects a price vector that does not match the goods.
pub fn building_class_ranking(
    rules: &crate::Rules,
    prices: &[u64],
    class: &str,
) -> Result<Vec<usize>, crate::DataError> {
    Ok(building_class_ranking_with_supply(rules, prices, class)?
        .into_iter()
        .map(|(index, _)| index)
        .collect())
}

/// Cheapest maintenance good in `class`, matching `building_class_ranking(...).first()` without allocating.
///
/// # Errors
/// Returns an error when `prices` does not match the goods.
pub fn cheapest_building_class_member(
    rules: &crate::Rules,
    prices: &[u64],
    class: &str,
) -> Result<Option<(usize, u128)>, crate::DataError> {
    if prices.len() != rules.goods.len() {
        return Err(crate::missing_data(
            "building.class".into(),
            "price dimensions",
        ));
    }
    let mut best: Option<(usize, u128)> = None;
    let _ = rules.for_each_building_class_member::<()>(class, |index, supply| {
        let candidate = (index, supply);
        if best.is_none_or(|cur| compare_class_rate(prices, candidate, cur).is_lt()) {
            best = Some(candidate);
        }
        Ok(())
    });
    Ok(best)
}

/// Price one structural tool at the cheaper whole-alternative reference.
///
/// # Errors
/// Rejects missing class members or invalid opening prices.
pub fn structural_tool_reference_price(
    rules: &crate::Rules,
    prices: &[u64],
) -> Result<ck_sim::exact_ratio::ExactRatio, crate::DataError> {
    let class_price = |class: &str| class_reference_price(rules, prices, class);
    let iron = class_price("tools")?;
    let pair = class_price("stone")? + class_price("wood")?;
    Ok(iron.min(pair))
}

/// Price one class unit of a building material at its cheapest member.
pub(crate) fn class_reference_price(
    rules: &crate::Rules,
    prices: &[u64],
    class: &str,
) -> Result<ck_sim::exact_ratio::ExactRatio, crate::DataError> {
    let (index, supply) = cheapest_building_class_member(rules, prices, class)?
        .ok_or_else(|| crate::missing_data("building.upkeep".into(), "missing tool class"))?;
    Ok(ck_sim::exact_ratio::ExactRatio::from_unsigned(
        u128::from(prices[index]) * 1000,
        supply,
    ))
}

/// The class units of iron tools in a building's own store and pantry.
fn held_iron(
    rules: &crate::Rules,
    building: &crate::BuildingState,
) -> ck_sim::exact_ratio::ExactRatio {
    use ck_sim::exact_ratio::ExactRatio as R;
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or(&building.stock, |accounts| &accounts.communal);
    rules
        .goods
        .iter()
        .zip(physical)
        .map(|(good, &whole)| {
            let pantry = building.recipe_state.pantry_milli.get(&good.id).copied();
            let milli = BigInt::from(whole) * 1000 + pantry.unwrap_or(0);
            R::new(
                milli * building_class_supply(rules, good, "tools"),
                1_000_000.into(),
            )
        })
        .sum()
}

/// Value a year's structural upkeep and the currently saved repair reserve.
/// Where the place's own ground has simple tools, only the iron that the building holds is charged (CK-778).
///
/// Structural requirements recur monthly; a reserved repair is charged once.
/// This is a reported building-wide cost, outside method and pause decisions.
///
/// # Errors
/// Rejects missing prices, building costs, class members or invalid good indices.
pub fn forecast_annual_maintenance_cost(
    rules: &crate::Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    prices: &[u64],
) -> Result<ck_sim::exact_ratio::ExactRatio, crate::DataError> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let fail = || {
        crate::missing_data(
            "building.forecast_upkeep".into(),
            "invalid maintenance valuation",
        )
    };
    if prices.len() != rules.goods.len() {
        return Err(fail());
    }
    let units = standing_units(definition, building).map_err(|_| fail())?;
    let mut total = R::ZERO;
    if units != 0 {
        let needs = rules
            .building_cost(&building.kind, building.form)?
            .monthly_upkeep(building.form.key(), units)
            .map_err(|_| fail())?;
        for (class, amount) in needs {
            let mut amount = amount;
            let price = if class == "tools" {
                if building.local_tools.both() {
                    // The ground gives the rest for nothing (CK-778).
                    amount = (amount * BigInt::from(12)).min(held_iron(rules, building))
                        / BigInt::from(12);
                }
                structural_tool_reference_price(rules, prices)?
            } else {
                let (good, quality) =
                    cheapest_building_class_member(rules, prices, class)?.ok_or_else(fail)?;
                R::from_unsigned(u128::from(prices[good]) * 1000, quality)
            };
            total += amount * price * R::from(12_u64);
        }
    }
    if building.condition.repair_intent.is_some() {
        for lots in building.condition.repair_reserve.values() {
            for (&good, lot) in lots {
                let index = usize::try_from(good).map_err(|_| fail())?;
                let price = *prices.get(index).ok_or_else(fail)?;
                total += R::from_unsigned(u128::from(lot.reserved_milli) * u128::from(price), 1000);
            }
        }
    }
    Ok(total)
}

/// Accumulates a month's upkeep values without rounding the condition input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpkeepValue {
    required: ck_sim::exact_ratio::ExactRatio,
    missing: ck_sim::exact_ratio::ExactRatio,
    /// The part a craft workshop supplied from its own products (CK-655).
    own: ck_sim::exact_ratio::ExactRatio,
    /// The part that a stone and a stick from the ground stood in for, for nothing (CK-778).
    free: ck_sim::exact_ratio::ExactRatio,
}

impl UpkeepValue {
    /// Note value the building supplied from its own products, already included in the supplied share.
    pub(super) fn add_own(&mut self, value: &ck_sim::exact_ratio::ExactRatio) {
        self.own += value;
    }

    /// The month's full cost, met or not, less what the building's own products and the ground supplied.
    pub(super) fn bought(&self) -> ck_sim::exact_ratio::ExactRatio {
        &self.required - &self.own - &self.free
    }

    /// Add a class requirement and its supplied share at the opening class price.
    ///
    /// # Errors
    /// Rejects negative values or a supply greater than the requirement.
    pub fn add(
        &mut self,
        required: &ck_sim::exact_ratio::ExactRatio,
        supplied: &ck_sim::exact_ratio::ExactRatio,
        price: &ck_sim::exact_ratio::ExactRatio,
    ) -> Result<(), &'static str> {
        let zero = ck_sim::exact_ratio::ExactRatio::ZERO;
        if required < &zero || supplied < &zero || supplied > required || price < &zero {
            return Err("invalid upkeep valuation");
        }
        self.required += required * price;
        self.missing += (required - supplied) * price;
        Ok(())
    }

    /// Add a structural tool need and return its exact iron and pair shares. The pairs cost nothing.
    /// No shares exist for an empty need. The caller supplies the opening price.
    ///
    /// # Errors
    /// Rejects negative quantities or a supplied total greater than the need.
    pub fn add_tools(
        &mut self,
        required: &ck_sim::exact_ratio::ExactRatio,
        iron: &ck_sim::exact_ratio::ExactRatio,
        pairs: &ck_sim::exact_ratio::ExactRatio,
        price: &ck_sim::exact_ratio::ExactRatio,
    ) -> Result<
        Option<(
            ck_sim::exact_ratio::ExactRatio,
            ck_sim::exact_ratio::ExactRatio,
        )>,
        &'static str,
    > {
        let zero = ck_sim::exact_ratio::ExactRatio::ZERO;
        if iron < &zero || pairs < &zero {
            return Err("invalid upkeep tool shares");
        }
        let supplied = iron + pairs;
        self.add(required, &supplied, price)?;
        self.free += pairs * price;
        if required == &zero {
            return Ok(None);
        }
        Ok(Some((iron / required, pairs / required)))
    }

    /// Return the share of upkeep value not supplied; an empty need has no shortfall.
    #[must_use]
    pub fn unmet(&self) -> ck_sim::exact_ratio::ExactRatio {
        let zero = ck_sim::exact_ratio::ExactRatio::ZERO;
        if self.required == zero {
            zero
        } else {
            &self.missing / &self.required
        }
    }
}
