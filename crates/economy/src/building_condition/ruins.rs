//! Saved ruins, expiry and away-hand references.

/// Whether a ruin has decayed after the given number of calendar months.
#[must_use]
pub const fn ruin_expired(form: crate::BuildingForm, age_months: u32) -> bool {
    matches!(
        form,
        crate::BuildingForm::WattleClay | crate::BuildingForm::Timber
    ) && age_months >= 60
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
    fn valid(&self) -> bool {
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

/// Remove timber and wattle ruins after sixty calendar months.
///
/// # Errors
/// Rejects an invalid or earlier date, without changing the list.
pub fn decay_ruins(ruins: &mut Vec<Ruin>, year: u16, month: u8) -> Result<(), &'static str> {
    if year == 0 || !(1..=12).contains(&month) {
        return Err("invalid ruin date");
    }
    let now = u32::from(year) * 12 + u32::from(month - 1);
    if ruins
        .iter()
        .any(|ruin| !ruin.valid() || u32::from(ruin.year) * 12 + u32::from(ruin.month - 1) > now)
    {
        return Err("invalid future ruin");
    }
    ruins.retain(|ruin| {
        let then = u32::from(ruin.year) * 12 + u32::from(ruin.month - 1);
        !ruin_expired(ruin.form, now - then)
    });
    Ok(())
}

/// Whether a job or expedition still holds a hand from this building.
/// A ruins-only row cannot be removed while any such reference remains.
#[must_use]
pub fn ruin_has_away_reference(trade: &crate::trade_data::PlaceTrade, building: u32) -> bool {
    let held = |by_building: &[(u32, u64)], rows: &[crate::away::AwayRow]| {
        by_building
            .iter()
            .any(|&(index, count)| index == building && count != 0)
            || rows
                .iter()
                .any(|row| row.building == Some(building) && row.count != 0)
    };
    trade
        .jobs
        .iter()
        .filter_map(|job| job.hands.as_ref())
        .any(|hands| held(&hands.by_building, &hands.rows))
        || trade
            .expeditions
            .iter()
            .flat_map(|expedition| &expedition.groups)
            .any(|group| held(&group.by_building, &group.rows))
}
