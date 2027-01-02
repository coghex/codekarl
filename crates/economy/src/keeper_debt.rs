//! Saved value and repayment arithmetic for a keeper-wage debt.

pub use crate::contract_data::book::KeeperDebt;
#[cfg(test)]
use ck_sim::{Canonical, Reader};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_repayment_and_new_wages_survive_reload_and_never_overpay() {
        let mut debt = KeeperDebt {
            principal_milli: 20_000,
            given_value: 0,
        };
        assert_eq!(debt.repay(7_000), Some(false));
        debt.add(5_000).unwrap();
        let mut bytes = Vec::new();
        debt.encode(&mut bytes).unwrap();
        let mut restored = KeeperDebt::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(restored, debt);
        assert_eq!(restored.repay(18_001), None);
        assert_eq!(restored, debt);
        assert_eq!(restored.repay(18_000), Some(true));
        assert_eq!(restored.given_value, 25_000_000_000);
    }

    #[test]
    fn repeated_shortfalls_share_one_saved_contract_and_mark_the_debtor() {
        let mut book = crate::contracts::ContractBook::default();
        let date = ck_sim::Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        };
        book.credit
            .insert(22, crate::contracts::Credit::new(0).unwrap());
        let number = book.add_keeper_debt(11, 22, date, 20_000).unwrap();
        assert_eq!(book.add_keeper_debt(11, 22, date, 5_000), Some(number));
        assert!(
            book.new_counts.is_empty(),
            "forced debts consume no limit group"
        );
        assert_eq!(book.credit[&22].value(), 0);
        assert_eq!(book.records.len(), 1);
        assert_eq!(book.keeper_debts[&number].principal_milli, 25_000);
        assert!(book.years[&22].owed && book.years[&22].short);
        let mut bytes = Vec::new();
        book.encode(&mut bytes).unwrap();
        let restored = crate::contracts::ContractBook::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(restored, book);
    }

    #[test]
    fn save_rejects_zero_or_duplicate_keeper_debts() {
        let mut book = crate::contracts::ContractBook::default();
        let date = ck_sim::Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        };
        let number = book.add_keeper_debt(11, 22, date, 1_000).unwrap();
        let mut empty = book.clone();
        empty.keeper_debts.get_mut(&number).unwrap().principal_milli = 0;
        let mut bytes = Vec::new();
        empty.encode(&mut bytes).unwrap();
        assert!(crate::contracts::ContractBook::decode(&mut Reader::new(&bytes)).is_err());
        let duplicate = book.records[&number].clone();
        let newer = book.insert(duplicate).unwrap();
        let debt = book.keeper_debts[&number].clone();
        book.keeper_debts.insert(newer, debt);
        bytes.clear();
        book.encode(&mut bytes).unwrap();
        assert!(crate::contracts::ContractBook::decode(&mut Reader::new(&bytes)).is_err());
    }

    #[test]
    fn merged_debtors_keep_the_older_debt_and_both_payment_histories() {
        let mut book = crate::contracts::ContractBook::default();
        let date = ck_sim::Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        };
        for pop in [11, 22, 33] {
            book.credit
                .insert(pop, crate::contracts::Credit::new(500).unwrap());
        }
        let older = book.add_keeper_debt(11, 22, date, 20_000).unwrap();
        let newer = book.add_keeper_debt(11, 33, date, 10_000).unwrap();
        assert_eq!(
            book.keeper_debts.get_mut(&older).unwrap().repay(5_000),
            Some(false)
        );
        assert_eq!(
            book.keeper_debts.get_mut(&newer).unwrap().repay(2_000),
            Some(false)
        );
        book.merge_full(22, 33, 10, 10).unwrap();
        assert_eq!(book.records.len(), 1);
        assert_eq!(book.records[&older].parties, [11, 33]);
        assert_eq!(book.keeper_debts[&older].principal_milli, 23_000);
        assert_eq!(book.keeper_debts[&older].given_value, 7_000_000_000);
        assert!(!book.keeper_debts.contains_key(&newer));
    }

    #[test]
    fn merging_counterparties_dissolves_self_debt_and_merges_duplicate_creditors() {
        let mut book = crate::contracts::ContractBook::default();
        let date = ck_sim::Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        };
        for pop in [11, 22, 33] {
            book.credit
                .insert(pop, crate::contracts::Credit::new(500).unwrap());
        }
        let older = book.add_keeper_debt(11, 22, date, 8_000).unwrap();
        let newer = book.add_keeper_debt(33, 22, date, 4_000).unwrap();
        book.merge_full(33, 11, 1, 1).unwrap();
        assert_eq!(book.keeper_debts[&older].principal_milli, 12_000);
        assert!(!book.records.contains_key(&newer));
        book.merge_full(22, 11, 1, 2).unwrap();
        assert!(book.records.is_empty());
        assert!(book.keeper_debts.is_empty());
    }
}
