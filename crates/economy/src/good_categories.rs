//! Display-only categories for goods. Functional groups continue to use tags.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

/// One node in the authored display tree.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Category {
    /// Stable lower-case key.
    pub id: String,
    /// Parent category, absent for a root.
    #[serde(default)]
    pub parent: Option<String>,
}

/// Validate keys, links, and cycles without imposing a depth limit.
///
/// # Errors
/// Reports an invalid category, parent, cycle, or good membership.
pub fn validate(
    categories: &[Category],
    goods: impl IntoIterator<Item = (String, String)>,
) -> Result<(), String> {
    let mut nodes = BTreeMap::new();
    for category in categories {
        let key = category.id.as_bytes();
        if key.is_empty()
            || !key[0].is_ascii_lowercase()
            || key
                .iter()
                .any(|byte| !byte.is_ascii_lowercase() && !byte.is_ascii_digit() && *byte != b'_')
        {
            return Err(format!("invalid category {}", category.id));
        }
        if nodes
            .insert(category.id.as_str(), category.parent.as_deref())
            .is_some()
        {
            return Err(format!("duplicate category {}", category.id));
        }
    }
    for id in nodes.keys() {
        let mut seen = BTreeSet::new();
        let mut current = Some(*id);
        while let Some(node) = current {
            if !seen.insert(node) {
                return Err(format!("category cycle at {node}"));
            }
            current = *nodes
                .get(node)
                .ok_or_else(|| format!("unknown parent category {node}"))?;
        }
    }
    for (id, category) in goods {
        if !nodes.contains_key(category.as_str()) {
            return Err(format!(
                "good {id} has missing or unknown category {category}"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(id: &str, parent: Option<&str>) -> Category {
        Category {
            id: id.into(),
            parent: parent.map(str::to_owned),
        }
    }
    #[test]
    fn validates_tree_good_membership_and_unbounded_depth() {
        let tree = [
            c("food", None),
            c("fish", Some("food")),
            c("oily", Some("fish")),
        ];
        assert!(validate(&tree, [("herring".into(), "oily".into())]).is_ok());
        assert!(
            validate(&tree, [("herring".into(), String::new())])
                .unwrap_err()
                .contains("herring")
        );
        assert!(
            validate(&tree, [("herring".into(), "unknown".into())])
                .unwrap_err()
                .contains("herring")
        );
        assert!(validate(&[c("a", Some("missing"))], []).is_err());
        assert!(validate(&[c("a", Some("b")), c("b", Some("a"))], []).is_err());
        assert!(validate(&[c("a", None), c("a", None)], []).is_err());
    }
}

/// A good belonging to a place's market, for display aggregation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarketGood {
    /// Canonical good key.
    pub id: String,
    /// This good's display category.
    pub category: String,
    /// Current local price in thousandths.
    pub price_milli: u64,
    /// Authored base price.
    pub base: u64,
    /// Most recent resident buy units, when available.
    pub bought: Option<u128>,
    /// Most recent resident sell units, when available.
    pub offered: Option<u128>,
}

/// A branch's plain means over its market goods and its extremal goods.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchSummary {
    /// Number of goods in this branch, including descendants.
    pub count: u64,
    /// Mean price in thousandths.
    pub price_milli: u64,
    /// Mean authored base price.
    pub base: u64,
    /// Mean buy units, if every row has a reading.
    pub bought: Option<u128>,
    /// Mean sell units, if every row has a reading.
    pub offered: Option<u128>,
    /// Lowest-price good, ties in input order.
    pub lowest: String,
    /// Highest-price good, ties in input order.
    pub highest: String,
}

/// Aggregate only the supplied market goods into each ancestor branch.
#[must_use]
pub fn summarize(
    categories: &[Category],
    goods: &[MarketGood],
) -> Option<BTreeMap<String, BranchSummary>> {
    let nodes: BTreeMap<&str, Option<&str>> = categories
        .iter()
        .map(|node| (node.id.as_str(), node.parent.as_deref()))
        .collect();
    let mut rows = BTreeMap::<String, Vec<&MarketGood>>::new();
    for good in goods {
        let mut node = Some(good.category.as_str());
        let mut seen = BTreeSet::new();
        while let Some(id) = node {
            if !seen.insert(id) {
                return None;
            }
            rows.entry(id.to_owned()).or_default().push(good);
            node = *nodes.get(id)?;
        }
    }
    let mut result = BTreeMap::new();
    for (id, group) in rows {
        let count = u64::try_from(group.len()).ok()?;
        let price = group.iter().try_fold(0_u128, |sum, good| {
            sum.checked_add(u128::from(good.price_milli))
        })?;
        let base = group
            .iter()
            .try_fold(0_u128, |sum, good| sum.checked_add(u128::from(good.base)))?;
        let mean = |f: fn(&MarketGood) -> Option<u128>| {
            group
                .iter()
                .try_fold(0_u128, |sum, good| sum.checked_add(f(good)?))
                .map(|sum| sum / u128::from(count))
        };
        let lowest = group.iter().min_by_key(|good| good.price_milli)?.id.clone();
        let highest = group
            .iter()
            .copied()
            .reduce(|best, good| {
                if good.price_milli > best.price_milli {
                    good
                } else {
                    best
                }
            })?
            .id
            .clone();
        result.insert(
            id,
            BranchSummary {
                count,
                price_milli: u64::try_from(price / u128::from(count)).ok()?,
                base: u64::try_from(base / u128::from(count)).ok()?,
                bought: mean(|g| g.bought),
                offered: mean(|g| g.offered),
                lowest,
                highest,
            },
        );
    }
    Some(result)
}

#[cfg(test)]
mod summary_tests {
    use super::*;
    #[test]
    fn summarizes_only_market_goods_across_their_ancestors() {
        let nodes = [
            Category {
                id: "food".into(),
                parent: None,
            },
            Category {
                id: "fish".into(),
                parent: Some("food".into()),
            },
            Category {
                id: "grain".into(),
                parent: Some("food".into()),
            },
        ];
        let goods = [
            MarketGood {
                id: "a".into(),
                category: "fish".into(),
                price_milli: 100,
                base: 10,
                bought: Some(2),
                offered: Some(6),
            },
            MarketGood {
                id: "b".into(),
                category: "fish".into(),
                price_milli: 300,
                base: 30,
                bought: Some(4),
                offered: Some(2),
            },
        ];
        let out = summarize(&nodes, &goods).unwrap();
        assert_eq!(
            (out["food"].count, out["food"].price_milli, out["food"].base),
            (2, 200, 20)
        );
        assert_eq!(
            (out["fish"].bought, out["fish"].offered),
            (Some(3), Some(4))
        );
        assert_eq!((&*out["food"].lowest, &*out["food"].highest), ("a", "b"));
        assert!(!out.contains_key("grain"));
    }
}
