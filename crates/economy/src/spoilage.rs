//! Integer operations shared by daily spoilage and holding transfers.

pub(crate) const SCALE: u128 = 1_000_000;

/// Sparse per-good spoilage age for one holding, in millionths of its unit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ages(std::collections::BTreeMap<u32, u128>);

impl Ages {
    /// Whether no good has an age.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The goods that have an age.
    pub(crate) fn goods(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.keys().copied()
    }

    /// The age of a good, or 0 when it has none.
    #[must_use]
    #[inline]
    pub fn get(&self, good: u32) -> u128 {
        self.0.get(&good).copied().unwrap_or(0)
    }

    /// Sets the age of a good.
    pub fn set(&mut self, good: u32, value: u128) {
        if value == 0 {
            self.0.remove(&good);
        } else {
            self.0.insert(good, value);
        }
    }

    /// Move age proportionally, converting its units when a whole good is opened.
    /// The caller moves the stock only after this operation succeeds.
    pub fn transfer(
        &mut self,
        destination: &mut Self,
        good: u32,
        stock: u64,
        moved: u64,
        destination_stock: u64,
        units_per_good: u64,
    ) -> Option<()> {
        let (source_left, destination_after) = transfer_remainders(
            (stock, self.get(good)),
            (destination_stock, destination.get(good)),
            moved,
            units_per_good,
        )?;
        self.set(good, source_left);
        destination.set(good, destination_after);
        Some(())
    }

    /// Validate a sparse age against the holding's live stock and good dimension.
    #[must_use]
    pub fn valid_for(&self, stock: &[u64]) -> bool {
        self.0.iter().all(|(&good, &age)| {
            usize::try_from(good)
                .ok()
                .and_then(|index| stock.get(index))
                .is_some_and(|&amount| {
                    amount != 0 && age != 0 && age <= (u128::from(amount) + 1) * SCALE
                })
        })
    }
}

/// Move age with stock, converting the stock and its age to the destination units.
#[must_use]
pub fn transfer_remainders(
    (stock, source_age): (u64, u128),
    (destination_stock, destination_age): (u64, u128),
    moved: u64,
    units_per_good: u64,
) -> Option<(u128, u128)> {
    if units_per_good == 0
        || (destination_stock == 0 && destination_age != 0)
        || destination_age > (u128::from(destination_stock) + 1).checked_mul(SCALE)?
    {
        return None;
    }
    let moved_age = moved_remainder(stock, source_age, moved)?;
    let source_left = source_age.checked_sub(moved_age)?;
    let destination_after = destination_stock.checked_add(moved.checked_mul(units_per_good)?)?;
    let destination_after_age =
        destination_age.checked_add(moved_age.checked_mul(u128::from(units_per_good))?)?;
    if destination_after_age > (u128::from(destination_after) + 1).checked_mul(SCALE)? {
        return None;
    }
    Some((source_left, destination_after_age))
}

/// Preview age changes when whole building stock is opened and a pantry is debited.
pub(crate) fn building_pantry_transition(
    building: &crate::BuildingState,
    good: u32,
    physical: u64,
    pantry: u64,
    opened: u64,
    remaining: u64,
) -> Option<(Ages, Ages)> {
    let mut stock_age = if building.storehouse_accounts.is_some() {
        building.recipe_state.communal_spoilage.clone()
    } else {
        building.recipe_state.stock_spoilage.clone()
    };
    let mut pantry_age = building.recipe_state.pantry_spoilage.clone();
    stock_age.transfer(&mut pantry_age, good, physical, opened, pantry, 1000)?;
    let available = pantry.checked_add(opened.checked_mul(1000)?)?;
    let removed = available.checked_sub(remaining)?;
    let age = pantry_age.get(good);
    let taken = moved_remainder(available, age, removed)?;
    pantry_age.set(good, age.checked_sub(taken)?);
    Some((stock_age, pantry_age))
}

/// Commit a successfully previewed building pantry transition.
pub(crate) fn commit_building_pantry_transition(
    building: &mut crate::BuildingState,
    stock_age: Ages,
    pantry_age: Ages,
) {
    if building.storehouse_accounts.is_some() {
        building.recipe_state.communal_spoilage = stock_age;
    } else {
        building.recipe_state.stock_spoilage = stock_age;
    }
    building.recipe_state.pantry_spoilage = pantry_age;
}

impl ck_sim::Canonical for Ages {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        use ck_sim::encode_length;
        encode_length(self.0.len(), out)?;
        for (&good, &age) in &self.0 {
            if age == 0 {
                return Err(ck_sim::CanonicalError::BadTag {
                    ty: "spoilage age",
                    tag: 0,
                });
            }
            good.encode(out)?;
            u64::try_from(age & u128::from(u64::MAX))
                .unwrap_or_default()
                .encode(out)?;
            u64::try_from(age >> 64).unwrap_or_default().encode(out)?;
        }
        Ok(())
    }

    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let mut values = std::collections::BTreeMap::new();
        let count = input.length()?;
        let mut last = None;
        for _ in 0..count {
            let good = u32::decode(input)?;
            let low = u64::decode(input)?;
            let high = u64::decode(input)?;
            let age = u128::from(low) | (u128::from(high) << 64);
            if age == 0 || last.is_some_and(|prior| good <= prior) {
                return Err(ck_sim::CanonicalError::BadTag {
                    ty: "spoilage age",
                    tag: 0,
                });
            }
            values.insert(good, age);
            last = Some(good);
        }
        Ok(Self(values))
    }
}

/// Resolve a good's multiplier, refusing disagreeing overlapping classes.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn multiplier(modifiers: &crate::SpoilageModifiers, good: &crate::Good) -> Result<u16, String> {
    if let Some(&direct) = modifiers.goods.get(&good.id) {
        return Ok(direct);
    }
    let mut selected: Option<(&str, u16)> = None;
    for (class, &value) in &modifiers.classes {
        if !good.tags.iter().any(|tag| tag == class) {
            continue;
        }
        if let Some((previous, previous_value)) = selected
            && previous_value != value
        {
            return Err(format!(
                "good {} has conflicting classes {} and {}",
                good.id, previous, class
            ));
        }
        selected = Some((class, value));
    }
    Ok(selected.map_or(modifiers.default_pm, |(_, value)| value))
}

/// Validate all authored multipliers and their class overlap.
pub(crate) fn validate_modifiers(
    modifiers: &crate::SpoilageModifiers,
    goods: &[crate::Good],
) -> Result<(), String> {
    if modifiers.default_pm > 10_000 {
        return Err("default_pm exceeds 10000".into());
    }
    for (id, value) in &modifiers.goods {
        if *value > 10_000 || !goods.iter().any(|good| good.id == *id) {
            return Err(format!("invalid good entry {id}"));
        }
    }
    for (id, value) in &modifiers.classes {
        if *value > 10_000
            || !goods
                .iter()
                .any(|good| good.tags.iter().any(|tag| tag == id))
        {
            return Err(format!("invalid class entry {id}"));
        }
    }
    for good in goods {
        multiplier(modifiers, good)?;
    }
    Ok(())
}

/// Apply one day's loss, including age carried into a zero-rate holding.
#[must_use]
pub fn daily_loss(stock: u64, remainder: u128, rate: u32) -> Option<(u64, u128)> {
    daily_loss_with_stack(stock, (0, 0), remainder, rate)
}

/// Apply one day's loss to a holding of which `open` units stand stacked outside and spoil at `open_rate` (CK-686).
pub(crate) fn daily_loss_with_stack(
    stock: u64,
    (open, open_rate): (u64, u32),
    remainder: u128,
    rate: u32,
) -> Option<(u64, u128)> {
    if rate.max(open_rate) > 1_000_000 || (stock == 0 && remainder != 0) {
        return None;
    }
    let bound = (u128::from(stock) + 1).checked_mul(SCALE)?;
    if remainder > bound {
        return None;
    }
    let total = u128::from(stock.checked_sub(open)?)
        .checked_mul(u128::from(rate))?
        .checked_add(u128::from(open).checked_mul(u128::from(open_rate))?)?
        .checked_add(remainder)?;
    let loss = u64::try_from((total / SCALE).min(u128::from(stock))).ok()?;
    Some((loss, if loss == stock { 0 } else { total % SCALE }))
}

/// Forecast the same daily passes used by live travelling holdings.
#[must_use]
pub fn forecast_survivors(
    mut stock: u64,
    mut remainder: u128,
    rate: u32,
    days: u64,
) -> Option<(u64, u128)> {
    for _ in 0..days {
        let (lost, age) = daily_loss(stock, remainder, rate)?;
        stock -= lost;
        remainder = age;
        if stock == 0 {
            break;
        }
    }
    Some((stock, remainder))
}

/// Forecast receipts spread over market noons, then through the homeward passes.
pub(crate) fn forecast_market_receipts(
    receipts: u64,
    rate: u32,
    market_noons: u64,
    homeward_days: u64,
) -> Option<(u64, u128)> {
    if market_noons == 0 {
        return None;
    }
    let per_noon = receipts / market_noons;
    let extras = receipts % market_noons;
    let mut stock = 0_u64;
    let mut age = 0_u128;
    for noon in 0..market_noons {
        if noon > 0 {
            (stock, age) = forecast_survivors(stock, age, rate, 1)?;
        }
        stock = stock.checked_add(per_noon + u64::from(noon < extras))?;
    }
    forecast_survivors(stock, age, rate, homeward_days)
}

/// Forecast evenly spread payments from the outbound balance through the stay.
pub(crate) fn forecast_market_payment(
    mut stock: u64,
    mut age: u128,
    payment: u64,
    rate: u32,
    market_noons: u64,
) -> Option<(u64, u128)> {
    if market_noons == 0 {
        return None;
    }
    let per_noon = payment / market_noons;
    let extras = payment % market_noons;
    for noon in 0..market_noons {
        if noon > 0 {
            (stock, age) = forecast_survivors(stock, age, rate, 1)?;
        }
        let paid = per_noon + u64::from(noon < extras);
        let moved = moved_remainder(stock, age, paid)?;
        stock -= paid;
        age -= moved;
    }
    Some((stock, age))
}

/// Split a holding's saved age in proportion to a whole-unit outflow.
#[must_use]
pub fn moved_remainder(stock: u64, remainder: u128, moved: u64) -> Option<u128> {
    if moved > stock || (stock == 0 && remainder != 0) {
        return None;
    }
    if stock == 0 {
        return Some(0);
    }
    let units = u128::from(stock);
    if remainder > (units + 1).checked_mul(SCALE)? {
        return None;
    }
    // Splitting before multiplication avoids overflowing on large holdings.
    (remainder / units)
        .checked_mul(u128::from(moved))?
        .checked_add((remainder % units).checked_mul(u128::from(moved))? / units)
}

/// Apply a building multiplier, fading boosts with structural condition.
#[must_use]
pub fn effective_rate(rate: u32, multiplier: u16, condition: u32) -> Option<u32> {
    if rate > 1_000_000 || multiplier > 10_000 || condition > 120_000 {
        return None;
    }
    let multiplier = u32::from(multiplier);
    let effective = if multiplier < 1_000 {
        1_000 - (1_000 - multiplier) * condition / 120_000
    } else {
        multiplier
    };
    u32::try_from((u64::from(rate) * u64::from(effective) / 1_000).min(1_000_000)).ok()
}

// Day d's threshold is the smallest positive rate that halves the original
// 1e12 quantity by day d, with integer flooring after every daily step.
// Remaining quantity is nonincreasing in both rate and day, so these thresholds
// decrease. Counting the thresholds strictly above a rate gives the number of
// days before the half mark, capped at 365; the next day is the old answer.
// Generated offline by binary searching 1..=1_000_000 against the original
// 366-step u128 recurrence. Little-endian u32 SHA-256:
// 49ca3a60e7d9e649eb92a41834594620e502bd9391109413d80ddf78a38c1908.
static KEEP_DAY_THRESHOLDS: [u32; 365] = [
    500_000, 292_894, 206_300, 159_104, 129_450, 109_102, 94_277, 82_996, 74_126, 66_968, 61_070,
    56_126, 51_923, 48_305, 45_159, 42_397, 39_954, 37_777, 35_825, 34_064, 32_469, 31_016, 29_688,
    28_469, 27_346, 26_308, 25_346, 24_452, 23_619, 22_841, 22_112, 21_428, 20_786, 20_181, 19_610,
    19_070, 18_560, 18_076, 17_616, 17_180, 16_764, 16_369, 15_991, 15_630, 15_286, 14_956, 14_640,
    14_337, 14_047, 13_768, 13_500, 13_242, 12_994, 12_755, 12_524, 12_302, 12_087, 11_880, 11_680,
    11_486, 11_299, 11_118, 10_943, 10_772, 10_608, 10_448, 10_293, 10_142, 9_996, 9_854, 9_716,
    9_581, 9_451, 9_324, 9_200, 9_079, 8_962, 8_848, 8_736, 8_627, 8_521, 8_418, 8_317, 8_218,
    8_122, 8_028, 7_936, 7_846, 7_758, 7_673, 7_589, 7_506, 7_426, 7_347, 7_270, 7_195, 7_121,
    7_048, 6_978, 6_908, 6_840, 6_773, 6_707, 6_643, 6_580, 6_518, 6_458, 6_398, 6_339, 6_282,
    6_226, 6_170, 6_116, 6_062, 6_010, 5_958, 5_907, 5_857, 5_808, 5_760, 5_713, 5_666, 5_620,
    5_575, 5_530, 5_487, 5_443, 5_401, 5_359, 5_318, 5_278, 5_238, 5_199, 5_160, 5_122, 5_084,
    5_047, 5_011, 4_975, 4_939, 4_904, 4_870, 4_836, 4_802, 4_769, 4_737, 4_705, 4_673, 4_642,
    4_611, 4_580, 4_550, 4_521, 4_491, 4_462, 4_434, 4_406, 4_378, 4_350, 4_323, 4_297, 4_270,
    4_244, 4_218, 4_193, 4_167, 4_142, 4_118, 4_094, 4_070, 4_046, 4_022, 3_999, 3_976, 3_954,
    3_931, 3_909, 3_887, 3_865, 3_844, 3_823, 3_802, 3_781, 3_761, 3_740, 3_720, 3_700, 3_681,
    3_661, 3_642, 3_623, 3_604, 3_585, 3_567, 3_549, 3_531, 3_513, 3_495, 3_478, 3_460, 3_443,
    3_426, 3_409, 3_393, 3_376, 3_360, 3_343, 3_327, 3_312, 3_296, 3_280, 3_265, 3_249, 3_234,
    3_219, 3_204, 3_190, 3_175, 3_161, 3_146, 3_132, 3_118, 3_104, 3_090, 3_076, 3_063, 3_049,
    3_036, 3_023, 3_010, 2_997, 2_984, 2_971, 2_958, 2_946, 2_933, 2_921, 2_909, 2_896, 2_884,
    2_872, 2_861, 2_849, 2_837, 2_826, 2_814, 2_803, 2_792, 2_780, 2_769, 2_758, 2_747, 2_736,
    2_726, 2_715, 2_704, 2_694, 2_684, 2_673, 2_663, 2_653, 2_643, 2_633, 2_623, 2_613, 2_603,
    2_593, 2_584, 2_574, 2_564, 2_555, 2_546, 2_536, 2_527, 2_518, 2_509, 2_500, 2_491, 2_482,
    2_473, 2_464, 2_455, 2_447, 2_438, 2_430, 2_421, 2_413, 2_404, 2_396, 2_388, 2_380, 2_371,
    2_363, 2_355, 2_347, 2_339, 2_332, 2_324, 2_316, 2_308, 2_301, 2_293, 2_285, 2_278, 2_271,
    2_263, 2_256, 2_248, 2_241, 2_234, 2_227, 2_220, 2_213, 2_206, 2_199, 2_192, 2_185, 2_178,
    2_171, 2_164, 2_158, 2_151, 2_144, 2_138, 2_131, 2_124, 2_118, 2_112, 2_105, 2_099, 2_092,
    2_086, 2_080, 2_074, 2_067, 2_061, 2_055, 2_049, 2_043, 2_037, 2_031, 2_025, 2_019, 2_013,
    2_008, 2_002, 1_996, 1_990, 1_985, 1_979, 1_973, 1_968, 1_962, 1_957, 1_951, 1_946, 1_940,
    1_935, 1_929, 1_924, 1_919, 1_913, 1_908, 1_903, 1_898,
];

/// Half-life in whole days; slow goods retain the ordinary target.
///
/// # Panics
/// Never for a rate of the rules: the table has 366 days. The outer option rejects an invalid rate; the inner one means no spoilage.
#[must_use]
pub fn keep_days(rate: u32) -> Option<Option<u16>> {
    if rate > 1_000_000 {
        return None;
    }
    if rate == 0 {
        return Some(None);
    }
    let days = 1 + KEEP_DAY_THRESHOLDS.partition_point(|&threshold| threshold > rate);
    Some(Some(u16::try_from(days).expect("at most 366 days")))
}

/// Whole units a ranked class member may fill in the remaining purpose room.
/// `perishable_used` includes earlier perishable lots in effective units.
#[must_use]
pub fn member_allowance(
    room: &ck_sim::exact_ratio::ExactRatio,
    daily_use: &ck_sim::exact_ratio::ExactRatio,
    perishable_used: &ck_sim::exact_ratio::ExactRatio,
    contribution: &ck_sim::exact_ratio::ExactRatio,
    rate: u32,
) -> Option<u64> {
    let zero = ck_sim::exact_ratio::ExactRatio::ZERO;
    if room < &zero || daily_use < &zero || perishable_used < &zero || contribution <= &zero {
        return None;
    }
    let available = match keep_days(rate)? {
        Some(days) if days < 366 => {
            let remaining = daily_use * num_bigint::BigInt::from(days) - perishable_used;
            room.clone().min(remaining.max(zero))
        }
        _ => room.clone(),
    };
    u64::try_from((available / contribution).ceil().to_integer()).ok()
}

/// [`member_allowance`] on whole kcal (CK-538 rule 19): whole units a ranked class member may fill in the remaining
/// purpose room, the room held to what a perishable's keep days leave of the daily use after the lots already counted.
pub(crate) fn member_allowance_whole(
    room: u128,
    daily_use: u128,
    perishable_used: u128,
    contribution: u128,
    rate: u32,
) -> Option<u64> {
    if contribution == 0 {
        return None;
    }
    let available = match keep_days(rate)? {
        Some(days) if days < 366 => {
            let remaining = daily_use
                .checked_mul(u128::from(days))?
                .saturating_sub(perishable_used);
            room.min(remaining)
        }
        _ => room,
    };
    u64::try_from(available.div_ceil(contribution)).ok()
}

/// Whole-stock balances after unlocked and earmarked losses, before holds are shared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StockLoss {
    pub(crate) remaining_make: u64,
    pub(crate) earmarked: crate::daily_production::HoldSplit,
    pub(crate) locked_survivors: u64,
}

/// Apply the specified old/make and repair-earmark loss order.
pub(crate) fn stock_loss_order(
    stock: u64,
    made: u64,
    locked: crate::daily_production::HoldSplit,
    mut earmarked: crate::daily_production::HoldSplit,
    loss: u64,
) -> Option<StockLoss> {
    let old = stock.checked_sub(made)?;
    let free_old = old.checked_sub(locked.old)?.checked_sub(earmarked.old)?;
    let free_make = made.checked_sub(locked.made)?.checked_sub(earmarked.made)?;
    if loss > stock {
        return None;
    }
    let mut remaining = loss;
    let take_old = remaining.min(free_old);
    remaining -= take_old;
    let take_make = remaining.min(free_make);
    remaining -= take_make;
    let take_earmarked_old = remaining.min(earmarked.old);
    remaining -= take_earmarked_old;
    earmarked.old -= take_earmarked_old;
    let take_earmarked_make = remaining.min(earmarked.made);
    remaining -= take_earmarked_make;
    earmarked.made -= take_earmarked_make;
    let locked_total = locked.old.checked_add(locked.made)?;
    Some(StockLoss {
        remaining_make: made
            .checked_sub(take_make)?
            .checked_sub(take_earmarked_make)?,
        earmarked,
        locked_survivors: locked_total.checked_sub(remaining)?,
    })
}

/// Losses from a pop's measured store and its opened food pantry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PopLoss {
    pub(crate) good: u32,
    pub(crate) stock_units: u64,
    pub(crate) pantry_kcal: u64,
}

/// Spoil a pop's store and pantry, keeping their ages separate.
pub(crate) fn spoil_pop(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
) -> Result<Vec<PopLoss>, crate::DataError> {
    let fail = || crate::missing_data("spoilage.pop".into(), "invalid stock, pantry or age");
    if pop.stock.len() != rules.goods.len()
        || (!pop.consumption.pantry_kcal.is_empty()
            && pop.consumption.pantry_kcal.len() != rules.goods.len())
    {
        return Err(fail());
    }
    for (holding, ages, amounts) in [
        ("stock", &pop.consumption.stock_spoilage, &pop.stock),
        (
            "pantry",
            &pop.consumption.pantry_spoilage,
            &pop.consumption.pantry_kcal,
        ),
    ] {
        if !ages.valid_for(amounts) {
            let bad = ages.0.iter().find(|&(&good, &age)| {
                usize::try_from(good)
                    .ok()
                    .and_then(|index| amounts.get(index))
                    .is_none_or(|&amount| {
                        amount == 0 || age == 0 || age > (u128::from(amount) + 1) * SCALE
                    })
            });
            return Err(crate::missing_data(
                format!("spoilage.pop.{}.{}", pop.id, holding),
                &format!("invalid spoilage age: {bad:?}"),
            ));
        }
    }
    let mut losses = Vec::new();
    for (index, good) in rules.goods.iter().enumerate() {
        let key = u32::try_from(index).map_err(|_| fail())?;
        let stock = pop.stock[index];
        let (lost, age) = daily_loss(
            stock,
            pop.consumption.stock_spoilage.get(key),
            good.spoil_ppm,
        )
        .ok_or_else(fail)?;
        pop.stock[index] = stock - lost;
        pop.consumption.stock_spoilage.set(key, age);
        let pantry = pop.consumption.pantry_kcal.get(index).copied().unwrap_or(0);
        let (pantry_lost, pantry_age) = daily_loss(
            pantry,
            pop.consumption.pantry_spoilage.get(key),
            good.spoil_ppm,
        )
        .ok_or_else(fail)?;
        if let Some(balance) = pop.consumption.pantry_kcal.get_mut(index) {
            *balance = pantry - pantry_lost;
        }
        pop.consumption.pantry_spoilage.set(key, pantry_age);
        if lost != 0 || pantry_lost != 0 {
            losses.push(PopLoss {
                good: key,
                stock_units: lost,
                pantry_kcal: pantry_lost,
            });
        }
    }
    let rate = |good: usize| Ok(rules.goods.get(good).ok_or_else(fail)?.spoil_ppm);
    pop.consumption.open_feed.spoil(rate)?;
    Ok(losses)
}

/// A pantry loss in milli-units and its possible final fractional part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PantryLoss {
    /// The good.
    pub good: u32,
    /// The loss in thousandths of a unit.
    pub milli: u64,
    /// The part of a thousandth lost beside them, if any.
    pub fraction: Option<crate::RecipeFraction>,
}

/// Spoil a building's input pantries, displacing repair backing only after free stock.
pub(crate) fn spoil_pantry(
    rules: &crate::Rules,
    definition: &crate::BuildingType,
    building: &mut crate::BuildingState,
) -> Result<Vec<PantryLoss>, crate::DataError> {
    let fail = || {
        crate::missing_data(
            "spoilage.pantry".into(),
            "invalid pantry age, rate or reserve",
        )
    };
    let mut losses = Vec::new();
    let entries = building.recipe_state.pantry_milli.clone();
    for (id, stock) in entries {
        let index = rules
            .goods
            .iter()
            .position(|good| good.id == id)
            .ok_or_else(fail)?;
        let good = &rules.goods[index];
        let key = u32::try_from(index).map_err(|_| fail())?;
        let factor = multiplier(&definition.spoil_pm, good).map_err(|_| fail())?;
        let rate =
            effective_rate(good.spoil_ppm, factor, building.condition.value).ok_or_else(fail)?;
        let (lost, age) = daily_loss(stock, building.recipe_state.pantry_spoilage.get(key), rate)
            .ok_or_else(fail)?;
        building.recipe_state.pantry_spoilage.set(key, age);
        if lost == 0 {
            continue;
        }
        if let Some(lot) = building
            .condition
            .repair_reserve
            .get_mut(&crate::building_condition::RepairSource::Building)
            .and_then(|goods| goods.get_mut(&key))
        {
            let free = stock.checked_sub(lot.pantry_milli).ok_or_else(fail)?;
            let taken = lost.saturating_sub(free);
            lot.pantry_milli = lot.pantry_milli.checked_sub(taken).ok_or_else(fail)?;
            let backing = lot
                .earmarked_units
                .checked_mul(1000)
                .and_then(|n| n.checked_add(lot.pantry_milli))
                .ok_or_else(fail)?;
            lot.reserved_milli = lot.reserved_milli.min(backing);
        }
        let remaining = stock - lost;
        building
            .recipe_state
            .pantry_milli
            .insert(id.clone(), remaining);
        let fraction = if remaining == 0 {
            building.recipe_state.pantry_fractions.remove(&id)
        } else {
            None
        };
        let exact = crate::recipe::fraction_value(fraction.as_ref())?
            + crate::recipe::fraction_value(building.recipe_state.spoiled_fractions.get(&id))?;
        let (extra, accumulated) = crate::recipe::split_fraction(&exact)?;
        if let Some(accumulated) = accumulated {
            building
                .recipe_state
                .spoiled_fractions
                .insert(id.clone(), accumulated);
        } else {
            building.recipe_state.spoiled_fractions.remove(&id);
        }
        let total = building.recipe_state.spoiled_milli.entry(id).or_default();
        *total = total
            .checked_add(lost)
            .and_then(|n| n.checked_add(extra))
            .ok_or_else(fail)?;
        losses.push(PantryLoss {
            good: key,
            milli: lost,
            fraction,
        });
    }
    Ok(losses)
}

/// Losses from a place, separated by measured stock and opened pantry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceLoss {
    /// The units lost of each good.
    pub measured: Vec<u64>,
    /// The kcal that the opened food of homes lost, by pop and good.
    pub pop_pantries: Vec<(usize, u32, u64)>,
    /// What the opened goods of buildings lost, by building.
    pub building_pantries: Vec<(usize, PantryLoss)>,
    /// The units lost by store and good.
    pub stores: Vec<(StoreHolding, u32, u64)>,
    /// What travellers lost.
    pub travelling: Vec<crate::daily_ledger::SpoilageEntry>,
}

/// The measured store or account from which a spoilage loss came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreHolding {
    /// A population's own store, by population slot.
    Pop(usize),
    /// A building's ordinary stock, by building slot.
    Building(usize),
    /// A storehouse's communal account, by building slot.
    Communal(usize),
    /// One population's private storehouse account.
    Account {
        /// The storehouse's building slot.
        building: usize,
        /// The owner's population slot.
        pop: usize,
    },
}

pub(crate) mod eaten_early;
pub(crate) mod losses;
pub(crate) use eaten_early::coming_loss;
pub use losses::spoil_expedition;
#[cfg(test)]
pub(crate) use losses::spoil_place;

#[cfg(test)]
mod tests;
