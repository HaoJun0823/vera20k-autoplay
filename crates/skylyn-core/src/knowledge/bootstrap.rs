//! One-step prerequisite witness for a known ordinary OR branch.
//! The host proves the entire branch is explained, and supplies only its
//! missing clauses. This function never treats unknown as satisfied.
use std::collections::BTreeSet;

/// All missing clauses in a single known alternative must be supplied by
/// the SAME first step. An empty branch requires no purchase; an empty
/// provider list is unresolved, not a route.
pub fn common_provider<K: Copy + Ord>(missing: &[Vec<K>]) -> BTreeSet<K> {
    let Some(first) = missing.first() else { return BTreeSet::new(); };
    let mut candidates: BTreeSet<_> = first.iter().copied().collect();
    for clause in &missing[1..] {
        candidates.retain(|k| clause.contains(k));
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_single_provider_must_supply_every_clause() {
        assert_eq!(common_provider(&[vec![1, 2], vec![2, 3]]), BTreeSet::from([2]));
        assert!(common_provider(&[vec![1], vec![2]]).is_empty());
    }
    #[test]
    fn no_needed_or_unexplained_clause_is_not_a_purchase() {
        assert!(common_provider::<u64>(&[]).is_empty());
        assert!(common_provider(&[vec![1], vec![]]).is_empty());
    }
}
