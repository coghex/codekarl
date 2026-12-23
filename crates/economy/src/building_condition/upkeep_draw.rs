//! Physical maintenance inputs, structural draws, and prepaid carries.

use super::{
    UpkeepValue, building_class_ranking, building_class_supply, draw_structural_tools,
    reserved_building_pantry, standing_units, structural_tool_reference_price,
};

/// The milli-units paid and whole units opened by one maintenance draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaintenanceDraw {
    /// Milli-units actually supplied.
    pub paid_milli: u64,
    /// Whole units opened into the pantry.
    pub opened_units: u64,
}

/// One building-stock ingredient for an atomic maintenance draw.
#[derive(Clone, Copy, Debug)]
pub struct BuildingMaintenanceIngredient<'a> {
    /// Good index and stable pantry key.
    pub good_index: usize,
    /// The stable good id.
    pub good_id: &'a str,
    /// Physical milli-units to debit after class conversion.
    pub needed_milli: u64,
    /// Pantry part available after other reservations.
    pub free_pantry_milli: u64,
    /// Estate, recipe and repair holds on whole stock.
    pub locks: crate::daily_production::HoldSplit,
}

/// Draw a building-stock ingredient, opening whole units only as needed.
///
/// # Errors
/// Rejects inconsistent pantry, stock, holds or overflowing balances.
pub fn draw_building_maintenance(
    building: &mut crate::BuildingState,
    item: BuildingMaintenanceIngredient<'_>,
) -> Result<MaintenanceDraw, &'static str> {
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or(&building.stock, |a| &a.communal)
        .get(item.good_index)
        .copied()
        .ok_or("building good missing")?;
    let pantry = building
        .recipe_state
        .pantry_milli
        .get(item.good_id)
        .copied()
        .unwrap_or(0);
    let held = item
        .locks
        .old
        .checked_add(item.locks.made)
        .ok_or("building hold overflow")?;
    let free = physical
        .checked_sub(held)
        .ok_or("building hold exceeds stock")?;
    if item.free_pantry_milli > pantry {
        return Err("building pantry exceeds balance");
    }
    let from_pantry = item.needed_milli.min(item.free_pantry_milli);
    let left = item.needed_milli - from_pantry;
    let opened = left.div_ceil(1000).min(free);
    let from_whole = u64::try_from((u128::from(opened) * 1000).min(u128::from(left)))
        .map_err(|_| "building draw overflow")?;
    let next_pantry = u64::try_from(
        u128::from(pantry - from_pantry) + u128::from(opened) * 1000 - u128::from(from_whole),
    )
    .map_err(|_| "building pantry overflow")?;
    let key = u32::try_from(item.good_index).map_err(|_| "building good index overflow")?;
    let (stock_age, pantry_age) = crate::spoilage::building_pantry_transition(
        building,
        key,
        physical,
        pantry,
        opened,
        next_pantry,
    )
    .ok_or("invalid building spoilage age")?;
    crate::daily_production::debit_building(
        building,
        item.good_index,
        opened,
        item.locks,
        crate::daily_production::DrawSource::Ordinary,
    )
    .ok_or("invalid building stock")?;
    crate::spoilage::commit_building_pantry_transition(building, stock_age, pantry_age);
    if next_pantry == 0 {
        building.recipe_state.pantry_milli.remove(item.good_id);
    } else {
        building
            .recipe_state
            .pantry_milli
            .insert(item.good_id.to_owned(), next_pantry);
    }
    Ok(MaintenanceDraw {
        paid_milli: from_pantry + from_whole,
        opened_units: opened,
    })
}

/// Result of a structural upkeep draw with an exact fulfilled amount.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralDraw {
    /// Exact physical milli-units supplied, including prior prepaid rounding.
    pub supplied_milli: ck_sim::exact_ratio::ExactRatio,
    /// Whole stock units opened by this draw.
    pub opened_units: u64,
}

/// Draw a building's exact physical upkeep requirement, settling its saved
/// rounding carry only against the amount actually supplied.
///
/// # Errors
/// Rejects invalid inventory, carry, need or backing without changing the building.
pub fn draw_building_structural_upkeep(
    building: &mut crate::BuildingState,
    item: BuildingMaintenanceIngredient<'_>,
    exact_milli: &ck_sim::exact_ratio::ExactRatio,
) -> Result<StructuralDraw, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let key = u32::try_from(item.good_index).map_err(|_| "upkeep good index overflow")?;
    let mut staged = building.clone();
    let mut carry = staged
        .condition
        .upkeep_prepaid
        .get(&key)
        .cloned()
        .unwrap_or_default();
    let old_credit = carry.0.clone();
    let mut preview = carry.clone();
    let due = preview.post(exact_milli)?;
    let draw = draw_building_maintenance(
        &mut staged,
        BuildingMaintenanceIngredient {
            needed_milli: due,
            ..item
        },
    )?;
    carry.settle(exact_milli, draw.paid_milli)?;
    let supplied = (old_credit + R::from(draw.paid_milli) - &carry.0).min(exact_milli.clone());
    if carry.0 == R::ZERO {
        staged.condition.upkeep_prepaid.remove(&key);
    } else {
        staged.condition.upkeep_prepaid.insert(key, carry);
    }
    *building = staged;
    Ok(StructuralDraw {
        supplied_milli: supplied,
        opened_units: draw.opened_units,
    })
}

/// Exact class units supplied and the whole units opened by a structural draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralClassDraw {
    /// Class units supplied, before any milli-unit rounding.
    pub supplied: ck_sim::exact_ratio::ExactRatio,
    /// Whole units opened in good order.
    pub opened: Vec<u64>,
    /// The part of `supplied` that a craft workshop's own products made up (CK-655).
    pub own: ck_sim::exact_ratio::ExactRatio,
}

/// Draw one structural material class from a building in opening-price order.
/// Existing reservations are excluded from pantry and whole-stock availability.
///
/// # Errors
/// Rejects invalid prices, classes, inventory, holds or negative requirements.
pub fn draw_building_structural_class(
    rules: &crate::Rules,
    prices: &[u64],
    building: &mut crate::BuildingState,
    class: &str,
    need: &ck_sim::exact_ratio::ExactRatio,
    pantry_holds: &[u64],
    locks: &[crate::daily_production::HoldSplit],
) -> Result<StructuralClassDraw, crate::DataError> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let fail = || crate::missing_data("building.upkeep".into(), "invalid material draw");
    if need < &R::ZERO
        || pantry_holds.len() != rules.goods.len()
        || locks.len() != rules.goods.len()
    {
        return Err(fail());
    }
    let ranking = building_class_ranking(rules, prices, class)?;
    if ranking.is_empty() {
        return Err(fail());
    }
    let mut staged = building.clone();
    let mut left = need.clone();
    let mut own = R::ZERO;
    let mut opened = vec![0; rules.goods.len()];
    for index in ranking {
        if left == R::ZERO {
            break;
        }
        let good = &rules.goods[index];
        let quality = building_class_supply(rules, good, class);
        if quality == 0 {
            return Err(fail());
        }
        let free_pantry = staged
            .recipe_state
            .pantry_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0)
            .checked_sub(pantry_holds[index])
            .ok_or_else(fail)?;
        let physical_milli = &left * R::from_unsigned(1_000_000, quality);
        let draw = draw_building_structural_upkeep(
            &mut staged,
            BuildingMaintenanceIngredient {
                good_index: index,
                good_id: &good.id,
                needed_milli: 0,
                free_pantry_milli: free_pantry,
                locks: locks[index],
            },
            &physical_milli,
        )
        .map_err(|_| fail())?;
        let supplied = draw.supplied_milli * R::from_unsigned(quality, 1_000_000);
        if supplied > left {
            return Err(fail());
        }
        if crate::workshop_earnings::is_product(rules, &building.kind, index) {
            own += &supplied;
        }
        left -= supplied;
        opened[index] = draw.opened_units;
    }
    *building = staged;
    Ok(StructuralClassDraw {
        supplied: need - left,
        opened,
        own,
    })
}

/// Material valuation and opened stock from one structural-upkeep pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralMaterials {
    /// Exact required and missing value at opening prices.
    pub value: UpkeepValue,
    /// Whole goods opened, in rules order.
    pub opened: Vec<u64>,
}

/// Draw structural materials in the order supplied by the monthly pass.
/// Each class is valued at its cheapest member's opening price per class unit.
///
/// # Errors
/// Rejects invalid prices, classes, requirements, holds or inventory.
pub fn draw_building_structural_materials(
    rules: &crate::Rules,
    prices: &[u64],
    building: &mut crate::BuildingState,
    needs: &[(String, ck_sim::exact_ratio::ExactRatio)],
    pantry_holds: &[u64],
    locks: &[crate::daily_production::HoldSplit],
) -> Result<StructuralMaterials, crate::DataError> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let fail = || crate::missing_data("building.upkeep".into(), "invalid material valuation");
    let mut staged = building.clone();
    let mut value = UpkeepValue::default();
    let mut opened = vec![0_u64; rules.goods.len()];
    for (class, need) in needs {
        let ranking = building_class_ranking(rules, prices, class)?;
        let index = *ranking.first().ok_or_else(fail)?;
        let quality = building_class_supply(rules, &rules.goods[index], class);
        if quality == 0 {
            return Err(fail());
        }
        let price = R::new(
            num_bigint::BigInt::from(prices[index]) * 1000,
            quality.into(),
        );
        let draw = draw_building_structural_class(
            rules,
            prices,
            &mut staged,
            class,
            need,
            pantry_holds,
            locks,
        )?;
        value
            .add(need, &draw.supplied, &price)
            .map_err(|_| fail())?;
        value.add_own(&(&draw.own * &price));
        for (total, amount) in opened.iter_mut().zip(draw.opened) {
            *total = total.checked_add(amount).ok_or_else(fail)?;
        }
    }
    *building = staged;
    Ok(StructuralMaterials { value, opened })
}

/// Material-only result for the place's monthly structural upkeep stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceStructuralMaterials {
    /// One exact value accumulator per building, ready for its tools outcome.
    pub values: Vec<UpkeepValue>,
    /// Whole units opened by the place, in rules good order.
    pub opened: Vec<u64>,
}

/// Draw each standing building's structural materials in building order.
/// Tools are a separate step; storehouses draw from their communal account.
///
/// # Errors
/// Rejects invalid ownership, costs, prices, holds or material inventory atomically.
pub fn draw_place_structural_materials(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    book: &crate::contracts::ContractBook,
    prices: &[u64],
) -> Result<PlaceStructuralMaterials, crate::DataError> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let fail = || crate::missing_data("building.upkeep".into(), "invalid place material upkeep");
    let mut staged = place.clone();
    let mut values = Vec::with_capacity(staged.buildings.len());
    let mut opened = vec![0_u64; rules.goods.len()];
    for index in 0..staged.buildings.len() {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == staged.buildings[index].kind)
            .ok_or_else(fail)?;
        let units = standing_units(definition, &staged.buildings[index]).map_err(|_| fail())?;
        if units == 0 {
            values.push(UpkeepValue::default());
            continue;
        }
        let cost =
            rules.building_cost(&staged.buildings[index].kind, staged.buildings[index].form)?;
        let needs = cost
            .monthly_upkeep(staged.buildings[index].form.key(), units)
            .map_err(|_| fail())?
            .into_iter()
            .filter(|(class, _)| *class != "tools")
            .map(|(class, amount)| (class.to_owned(), amount))
            .collect::<Vec<_>>();
        let owners = crate::resolve_owner_shares(&mut staged, index)?;
        let draw = if !staged.buildings[index].abandoned && owners.iter().any(|share| *share != 0) {
            let holds =
                crate::contracts::PlaceEstateLocks::snapshot(&staged, book).ok_or_else(fail)?;
            let mut locks = Vec::with_capacity(rules.goods.len());
            let mut pantry = Vec::with_capacity(rules.goods.len());
            for good in 0..rules.goods.len() {
                let key = u32::try_from(good).map_err(|_| fail())?;
                locks.push(holds.building_good_split(index, key).ok_or_else(fail)?);
                pantry.push(
                    reserved_building_pantry(&staged.buildings[index], good).ok_or_else(fail)?,
                );
            }
            draw_building_structural_materials(
                rules,
                prices,
                &mut staged.buildings[index],
                &needs,
                &pantry,
                &locks,
            )?
        } else {
            let mut value = UpkeepValue::default();
            let zero = R::ZERO;
            for (class, need) in &needs {
                let ranking = building_class_ranking(rules, prices, class)?;
                let good = *ranking.first().ok_or_else(fail)?;
                let quality = building_class_supply(rules, &rules.goods[good], class);
                let price = R::new(
                    num_bigint::BigInt::from(prices[good]) * 1000,
                    quality.into(),
                );
                value.add(need, &zero, &price).map_err(|_| fail())?;
            }
            StructuralMaterials {
                value,
                opened: vec![0; rules.goods.len()],
            }
        };
        values.push(draw.value);
        for (total, amount) in opened.iter_mut().zip(draw.opened) {
            *total = total.checked_add(amount).ok_or_else(fail)?;
        }
    }
    *place = staged;
    Ok(PlaceStructuralMaterials { values, opened })
}

/// Fully valued monthly upkeep and its whole-unit openings for one place.
pub struct PreparedStructuralUpkeep {
    /// Outcomes in building order; ruins with no capacity have no outcome.
    pub outcomes: Vec<Option<crate::switching::StructuralUpkeepOutcome>>,
    /// Whole goods opened for materials and tools in rules order.
    pub opened: Vec<u64>,
}

/// Draw a place's materials and structural tools, then compute condition inputs.
///
/// # Errors
/// Leaves the place unchanged if a required definition, inventory or hold is invalid.
pub fn prepare_place_structural_upkeep(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    book: &crate::contracts::ContractBook,
    prices: &[u64],
) -> Result<PreparedStructuralUpkeep, crate::DataError> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let fail = || crate::missing_data("building.upkeep".into(), "invalid monthly tool upkeep");
    let mut staged = place.clone();
    let mut materials = draw_place_structural_materials(rules, &mut staged, book, prices)?;
    let mut tool_price = None;
    let mut outcomes = Vec::with_capacity(staged.buildings.len());
    for (index, value) in materials.values.iter_mut().enumerate() {
        let building = &staged.buildings[index];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(fail)?;
        let units = standing_units(definition, building).map_err(|_| fail())?;
        if units == 0 {
            outcomes.push(None);
            continue;
        }
        if tool_price.is_none() {
            tool_price = Some(structural_tool_reference_price(rules, prices)?);
        }
        let need = R::from_signed(i128::from(units), 500);
        let owners = crate::resolve_owner_shares(&mut staged, index)?;
        let (iron, pairs) = if !staged.buildings[index].abandoned
            && owners.iter().any(|share| *share != 0)
        {
            let holds =
                crate::contracts::PlaceEstateLocks::snapshot(&staged, book).ok_or_else(fail)?;
            let mut locks = Vec::with_capacity(rules.goods.len());
            let mut pantry = Vec::with_capacity(rules.goods.len());
            for good in 0..rules.goods.len() {
                let key = u32::try_from(good).map_err(|_| fail())?;
                locks.push(holds.building_good_split(index, key).ok_or_else(fail)?);
                pantry.push(
                    reserved_building_pantry(&staged.buildings[index], good).ok_or_else(fail)?,
                );
            }
            let draw = draw_structural_tools(
                rules,
                prices,
                &mut staged.buildings[index],
                &need,
                &pantry,
                &locks,
            )?;
            for (total, opened) in materials.opened.iter_mut().zip(draw.opened) {
                *total = total.checked_add(opened).ok_or_else(fail)?;
            }
            value.add_own(&draw.own_value);
            (draw.iron, draw.pairs)
        } else {
            (R::default(), R::default())
        };
        let (iron, makeshift) = value
            .add_tools(&need, &iron, &pairs, tool_price.as_ref().ok_or_else(fail)?)
            .map_err(|_| fail())?
            .ok_or_else(fail)?;
        crate::workshop_earnings::upkeep(&mut staged.buildings[index], &value.bought())?;
        outcomes.push(Some(crate::switching::StructuralUpkeepOutcome {
            unmet: value.unmet(),
            iron,
            makeshift,
        }));
    }
    *place = staged;
    Ok(PreparedStructuralUpkeep {
        outcomes,
        opened: materials.opened,
    })
}

/// Commit both building-stock ingredients of a pair or leave the building untouched.
///
/// # Errors
/// Rejects inconsistent inventories or duplicate-good availability.
pub fn draw_building_pair(
    building: &mut crate::BuildingState,
    first: BuildingMaintenanceIngredient<'_>,
    second: BuildingMaintenanceIngredient<'_>,
) -> Result<Option<[MaintenanceDraw; 2]>, &'static str> {
    let mut staged = building.clone();
    let a = draw_building_maintenance(&mut staged, first)?;
    if a.paid_milli != first.needed_milli {
        return Ok(None);
    }
    let same = first.good_index == second.good_index;
    if same
        && (first.good_id != second.good_id
            || first.free_pantry_milli != second.free_pantry_milli
            || first.locks != second.locks)
    {
        return Err("inconsistent pair availability");
    }
    let second_free = if same {
        let used = first.needed_milli.min(first.free_pantry_milli);
        u64::try_from(
            u128::from(first.free_pantry_milli - used) + u128::from(a.opened_units) * 1000
                - u128::from(first.needed_milli - used),
        )
        .map_err(|_| "building pantry overflow")?
    } else {
        second.free_pantry_milli
    };
    let b = draw_building_maintenance(
        &mut staged,
        BuildingMaintenanceIngredient {
            free_pantry_milli: second_free,
            ..second
        },
    )?;
    if b.paid_milli != second.needed_milli {
        return Ok(None);
    }
    *building = staged;
    Ok(Some([a, b]))
}

/// Commit both exact structural pair ingredients or leave the building unchanged.
/// Each ingredient has its own physical milli-unit requirement and saved carry.
///
/// # Errors
/// Rejects inconsistent inventory, holds or invalid requirements.
pub fn draw_building_structural_pair(
    building: &mut crate::BuildingState,
    first: BuildingMaintenanceIngredient<'_>,
    first_milli: &ck_sim::exact_ratio::ExactRatio,
    second: BuildingMaintenanceIngredient<'_>,
    second_milli: &ck_sim::exact_ratio::ExactRatio,
) -> Result<Option<[StructuralDraw; 2]>, &'static str> {
    let mut staged = building.clone();
    let same = first.good_index == second.good_index;
    if same
        && (first.good_id != second.good_id
            || first.free_pantry_milli != second.free_pantry_milli
            || first.locks != second.locks)
    {
        return Err("inconsistent pair availability");
    }
    let protected_pantry = if same {
        staged
            .recipe_state
            .pantry_milli
            .get(first.good_id)
            .copied()
            .unwrap_or(0)
            .checked_sub(first.free_pantry_milli)
            .ok_or("building pantry exceeds balance")?
    } else {
        0
    };
    let a = draw_building_structural_upkeep(&mut staged, first, first_milli)?;
    if a.supplied_milli != *first_milli {
        return Ok(None);
    }
    let free_pantry = if same {
        staged
            .recipe_state
            .pantry_milli
            .get(second.good_id)
            .copied()
            .unwrap_or(0)
            .checked_sub(protected_pantry)
            .ok_or("building pantry exceeds balance")?
    } else {
        second.free_pantry_milli
    };
    let b = draw_building_structural_upkeep(
        &mut staged,
        BuildingMaintenanceIngredient {
            free_pantry_milli: free_pantry,
            ..second
        },
        second_milli,
    )?;
    if b.supplied_milli != *second_milli {
        return Ok(None);
    }
    *building = staged;
    Ok(Some([a, b]))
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
        crate::expedition::encode_ratio(&self.0, out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let value = crate::expedition::decode_ratio(input)?;
        if value >= ck_sim::exact_ratio::ExactRatio::ONE {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "upkeep prepaid",
                tag: 0,
            });
        }
        Ok(Self(value))
    }
}
