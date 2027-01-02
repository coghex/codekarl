//! What the planner says of a farm with a mill, in the yearly look and in the month (CK-877).

use std::collections::BTreeMap;

use ck_economy_production::fixtures::mill_farms::{Farm, MONTH};

use crate::switching::{Look, look, monthly_pause::monthly_pause};

/// What the planner says of a farm.
pub trait Looked {
    fn look(&self) -> Look;

    /// Which levels stand idle after the month's decision.
    fn pauses(&self) -> Vec<bool>;
}

impl Looked for Farm {
    fn look(&self) -> Look {
        let (land, prices) = (Self::land(), &self.place.prices_milli);
        look(
            &self.rules,
            &self.place,
            &land,
            0,
            MONTH,
            prices,
            &BTreeMap::new(),
        )
        .unwrap()
    }

    fn pauses(&self) -> Vec<bool> {
        let mut place = self.place.clone();
        monthly_pause(&self.rules, &mut place, MONTH, &self.quality()).unwrap();
        let records = place.buildings[0].level_records.iter();
        records.map(|record| record.paused).collect()
    }
}
