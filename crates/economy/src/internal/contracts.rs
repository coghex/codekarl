//! What `ck-economy-contracts` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.
//!
//! A module here has the name of the module whose items it opens.

pub use crate::counter_records::add_counter_units;
pub use crate::food_draw::debit_storehouse;
pub use crate::herd_capacity::herd_standard_level;
pub use crate::overflow_routes::LiveSurplus;
pub use crate::overflow_routes::Reach;
pub use crate::overflow_routes::Route;
pub use crate::overflow_routes::place_surplus;
pub use crate::payday_credits::record_food_payment;
pub use crate::payday_credits::record_food_receipt;
pub use crate::payday_credits::record_shared_food_receipt;
pub use crate::rules_data::missing_data;
pub use crate::stock_ledger::GoodsMovements;
pub use crate::stock_ledger::total_stored_goods;
pub use crate::stock_receipts::receive_building;
pub use crate::stock_receipts::receive_pop;
pub use crate::stock_receipts::receive_storehouse;
pub use crate::storage_capacity::split_with_caps;

/// Animals as they stand, by where they come from.
pub mod animal_lots {
    pub use crate::animal_lots::{AnimalLot, Arrivals, Stand, first, heads};
}

/// The contracts as they are saved.
pub mod contract_data {
    pub use crate::contract_data::{Resource, month_food_reference, whole_share};

    /// The book of contracts.
    pub mod book {
        pub use crate::contract_data::book::{
            BundleItem, CleanYear, Contract, ContractBook, Credit, Direction, FoodReference,
            OrderedBundle, PrincipalPart, TermItem,
        };
    }

    /// The kinds of contracts.
    pub mod kinds {
        pub use crate::contract_data::kinds::{
            ContractKind, ForcedEnd, LimitWindow, MatchTiming, NewCounter, NewLimit, Protection,
            RenderShare,
        };
    }

    /// What estates hold back.
    pub mod locks {
        pub use crate::contract_data::locks::{EstateHold, PlaceEstateLocks};
    }

    /// The days on which payments are due.
    pub mod schedules {
        pub use crate::contract_data::schedules::{
            Period, Schedule, TermCarry, first_monthly_due, next_monthly_due,
        };
    }

    /// The security of pops as it is saved.
    pub mod security {
        pub use crate::contract_data::security::{
            BestProtection, DEFAULT_PM, HOME_STRENGTH_PEOPLE, HOME_STRENGTH_PM, MAX_PM,
            MAX_VIOLENCE_POINTS, Modifier, ModifierSource, PlaceRecord, Snapshot, ViolenceRecord,
            build_snapshot, place_headcount, resolve_retinue, resolve_wanted, sample_new_pop,
            violence_modifier_pm,
        };
    }

    /// The shares and allowances of a day's payments.
    pub mod stage {
        pub use crate::contract_data::stage::{PlaceAssetStage, StageAllowances};
    }
}

/// The movements of the day.
pub mod daily_ledger {
    pub use crate::daily_ledger::{Phase, Segment, unchanged};
}

/// What the day's work draws from the stores.
pub mod daily_production {
    pub use crate::daily_production::{DrawSource, HoldSplit, debit_building, debit_hold};
}

/// The food of a place by home.
pub mod food_lots {
    pub use crate::food_lots::{FoodLots, divide_lots};
}

/// What a home keeps to eat.
pub mod food_plan {
    pub use crate::food_plan::{GrainPlace, Kept, kept_with, milling_active, renew, tell};

    /// The days of alms.
    pub mod alms {
        pub use crate::food_plan::alms::alms_day_of;
    }
}

/// Fuel for homes.
pub mod fuel {
    pub use crate::fuel::debit_comfort_first;
}

/// The work that clients owe at harvest.
pub mod harvest_labour {
    pub use crate::harvest_labour::release_ended_contract_labour;
}

/// The condition of animals.
pub mod herd_condition {
    pub use crate::herd_condition::{
        Conditions, HerdTransfer, herd_of_job, put_heads, take_heads, worth_at,
    };
}

/// Draws on stores, and what is held back of them.
pub mod ledger_ops {
    pub use crate::ledger_ops::reconcile_herd_step;
}

/// Where goods go that have no room.
pub mod overflow_routes {
    pub use crate::overflow_routes::{alms_receivers, is_church, release_vehicles};
}

/// The start of a scenario.
pub mod scenario_rules {
    pub use crate::scenario_rules::parse_opening_date;
}

/// Spoilage.
pub mod spoilage {
    pub use crate::spoilage::Ages;
}

/// The standing of homes.
pub mod status {
    pub use crate::status::herd_plan;
}

/// The pay of workers.
pub mod wages {
    pub use crate::wages::personal_payment;
}

/// What workshops earn.
pub mod workshop_earnings {
    pub use crate::workshop_earnings::{contract_payment, holdings};
}
