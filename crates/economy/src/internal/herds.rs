//! What `ck-economy-herds-upkeep` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.
//!
//! A module here has the name of the module whose items it opens.

pub use crate::herd_rules::herd_standard_level;
pub use crate::ledger_ops::herds::active_herd_rooms;
pub use crate::ownership_shares::is_craft_workshop;
pub use crate::ownership_shares::owner_shares_readonly;
pub use crate::rules_data::missing_data;
pub use crate::rules_data::tools_goods;
pub use crate::staffed_production::attributed_job_days_exact;

/// Of `contract_data`.
pub mod contract_data {

    /// Of `contract_data::book`.
    pub mod book {
        pub use crate::contract_data::book::ContractBook;
    }

    /// Of `contract_data::locks`.
    pub mod locks {
        pub use crate::contract_data::locks::PlaceEstateLocks;
    }
}

/// Of `economy_state`.
pub mod economy_state {
    pub use crate::economy_state::PlaceState;
}

/// Of `ground_capacity`.
pub mod ground_capacity {
    pub use crate::ground_capacity::ground_use;
}

/// Of `herd`.
pub mod herd {
    pub use crate::herd::BIRTH;
    pub use crate::herd::DEATH;
}

/// Of `herd_rules`.
pub mod herd_rules {
    pub use crate::herd_rules::AnimalFeed;
    pub use crate::herd_rules::HerdSpecies;
    pub use crate::herd_rules::Table;
    pub use crate::herd_rules::Worth;
    pub use crate::herd_rules::good;
    pub use crate::herd_rules::herd_standard_level;
    pub use crate::herd_rules::validate;
}

/// Of `land_claims`.
pub mod land_claims {
    pub use crate::land_claims::TerrainClaims;
}

/// Of `ledger_ops`.
pub mod ledger_ops {
    pub use crate::ledger_ops::DrawSource;
    pub use crate::ledger_ops::add_boat_day;
    pub use crate::ledger_ops::cutters;
    pub use crate::ledger_ops::debit_building;
    pub use crate::ledger_ops::draw_unlocked;
    pub use crate::ledger_ops::fraction_value;
    pub use crate::ledger_ops::level_staffed_exact;
    pub use crate::ledger_ops::level_staffed_micro;
    pub use crate::ledger_ops::levels;
    pub use crate::ledger_ops::wears_tools;

    /// Of `ledger_ops::herds`.
    pub mod herds {
        pub use crate::ledger_ops::herds::Give;
        pub use crate::ledger_ops::herds::active_herd_rooms;
        pub use crate::ledger_ops::herds::carcass_pm;
        pub use crate::ledger_ops::herds::carcass_units;
        pub use crate::ledger_ops::herds::carcasses;
        pub use crate::ledger_ops::herds::herd_maximums;
        pub use crate::ledger_ops::herds::herd_of;
        pub use crate::ledger_ops::herds::herd_of_job;
        pub use crate::ledger_ops::herds::herd_rooms;
        pub use crate::ledger_ops::herds::put_heads;
        pub use crate::ledger_ops::herds::record_starved;
        pub use crate::ledger_ops::herds::share_of;
        pub use crate::ledger_ops::herds::share_pm;
    }

    /// Of `ledger_ops::open_feed`.
    pub mod open_feed {
        pub use crate::ledger_ops::open_feed::left_of;
        pub use crate::ledger_ops::open_feed::spoil_all;
        pub use crate::ledger_ops::open_feed::valid_in;
    }
}

/// Of `market_data`.
pub mod market_data {
    pub use crate::market_data::Destination;
    pub use crate::market_data::Want;
}

/// Of `method_rules`.
pub mod method_rules {
    pub use crate::method_rules::judging;
    pub use crate::method_rules::worker_tools_milli;
}

/// Of `ore_claims`.
pub mod ore_claims {
    pub use crate::state_records::land::OreReach;

    /// Of `ore_claims::free_ground`.
    pub mod free_ground {
        pub use crate::ore_claims::free_ground::free_land_at;
    }
}

/// Of `ownership_shares`.
pub mod ownership_shares {
    pub use crate::ownership_shares::ReadonlyMemo;
    pub use crate::ownership_shares::owner_shares_readonly;
    pub use crate::ownership_shares::owner_shares_readonly_cached;
    pub use crate::ownership_shares::wide_shares;
}

/// Of `rules_data`.
pub mod rules_data {
    pub use crate::rules_data::Rules;
    pub use crate::rules_data::building_class_supply;
    pub use crate::rules_data::class_ranking;
    pub use crate::rules_data::tools_goods;
}

/// Of `spoilage`.
pub mod spoilage {
    pub use crate::spoilage::building_pantry_transition;
    pub use crate::spoilage::commit_building_pantry_transition;
    pub use crate::state_records::spoilage::Ages;
}

/// Of `state_records`.
pub mod state_records {
    pub use crate::state_records::HoldSplit;
    pub use crate::state_records::split_hold;

    /// Of `state_records::condition`.
    pub mod condition {
        pub use crate::state_records::condition::ProductionValueRing;
        pub use crate::state_records::condition::RepairAmount;
        pub use crate::state_records::condition::RepairDebit;
        pub use crate::state_records::condition::RepairIntent;
        pub use crate::state_records::condition::RepairPlan;
        pub use crate::state_records::condition::RepairReserveLot;
        pub use crate::state_records::condition::RepairSource;
        pub use crate::state_records::condition::Ruin;
        pub use crate::state_records::condition::StructuralCondition;
        pub use crate::state_records::condition::StructuralUpkeepOutcome;
        pub use crate::state_records::condition::UpkeepPrepaid;
    }

    /// Of `state_records::herds`.
    pub mod herds {
        pub use crate::state_records::herds::BUNDLE;
        pub use crate::state_records::herds::Condition;
        pub use crate::state_records::herds::Conditions;
        pub use crate::state_records::herds::Drying;
        pub use crate::state_records::herds::Eater;
        pub use crate::state_records::herds::FULL;
        pub use crate::state_records::herds::Fed;
        pub use crate::state_records::herds::Group;
        pub use crate::state_records::herds::HerdTransfer;
        pub use crate::state_records::herds::Holder;
        pub use crate::state_records::herds::Home;
        pub use crate::state_records::herds::Meal;
        pub use crate::state_records::herds::OpenFeed;
        pub use crate::state_records::herds::OpenHere;
        pub use crate::state_records::herds::TICKS_PER_KG;
        pub use crate::state_records::herds::portion;
        pub use crate::state_records::herds::price_pm;
        pub use crate::state_records::herds::worth_at;
    }

    /// Of `state_records::land`.
    pub mod land {
        pub use crate::state_records::land::Commons;
        pub use crate::state_records::land::LandCounts;
        pub use crate::state_records::land::Row;
        pub use crate::state_records::land::water_access;
    }

    /// Of `state_records::status`.
    pub mod status {
        pub use crate::state_records::status::SampleComponent;
        pub use crate::state_records::status::Snapshot;
    }

    /// Of `state_records::upkeep`.
    pub mod upkeep {
        pub use crate::state_records::upkeep::ShearMonth;
        pub use crate::state_records::upkeep::ShearTools;
        pub use crate::state_records::upkeep::YearToDate;
        pub use crate::state_records::upkeep::production_tool_factor;
    }
}

/// Of `status_rules`.
pub mod status_rules {
    pub use crate::status_rules::Profile;
    pub use crate::status_rules::ProfileComponent;
    pub use crate::status_rules::resolve;
}

/// Of `trade_data`.
pub mod trade_data {
    pub use crate::trade_data::PlaceTrade;
    pub use crate::trade_data::convert;
    pub use crate::trade_data::jobs::in_harness;

    /// Of `trade_data::expedition`.
    pub mod expedition {
        pub use crate::trade_data::expedition::cargo_and_pace::species_of;
    }
}

/// Of `workshop_earnings`.
pub mod workshop_earnings {
    pub use crate::workshop_earnings::is_product;
    pub use crate::workshop_earnings::upkeep;
}
