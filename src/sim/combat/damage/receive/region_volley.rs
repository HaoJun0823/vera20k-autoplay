// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! A transient Phase 4a cache of pure numeric values, not entity predictions.

use super::{DamageMathInput, PreparedDamageMath, DivideKey, RecipeKey};
use crate::sim::entity_store::RegionVolleyStats;
use std::collections::BTreeMap;

type Region = (u16, u16);
#[derive(Debug, Default)]
pub(crate) struct DamageVolleyCache {
    divides: BTreeMap<DivideKey, i32>,
    kernels: BTreeMap<RecipeKey, i32>,
}

impl DamageVolleyCache {
    pub(crate) fn build(candidates: &[(Region, DamageMathInput)])
        -> Option<(Self, RegionVolleyStats)>
    {
        if candidates.len() < 64 { return None; }
        let mut recipes = BTreeMap::<RecipeKey, (Region, DamageMathInput)>::new();
        for &(region, input) in candidates {
            // First region in deterministic terminal order owns the numeric job.
            recipes.entry(input.recipe_key()).or_insert((region, input));
        }
        let count = recipes.len();
        let mut groups = BTreeMap::<Region, Vec<DamageMathInput>>::new();
        for (region, input) in recipes.into_values() {
            groups.entry(region).or_default().push(input);
        }
        let jobs: Vec<_> = groups.values().flat_map(|group| group.chunks(32)).collect();
        // Repeated volleys often deduplicate to only a handful of unique keys.
        // Do not pay a worker rendezvous in that case.
        let worker = count >= 64 && jobs.len() > 1;
        let work = |job: &&[DamageMathInput]| {
            job.iter().map(|input| (*input).prepare()).collect::<Vec<_>>()
        };
        let output: Vec<_> = if worker {
            crate::sim::parallel::map(&jobs, work)
        } else {
            jobs.iter().map(work).collect()
        };
        let mut cache = Self::default();
        for proposal in output.into_iter().flatten() {
            cache.divides.insert(proposal.input.divide_key(), proposal.defended);
            cache.kernels.insert(proposal.input.recipe_key(), proposal.delta.expect("complete numeric recipe"));
        }
        let stats = RegionVolleyStats {
            batches: 1,
            candidates: candidates.len() as u64,
            recipes: count as u64,
            divide_keys: cache.divides.len() as u64,
            jobs: if worker { jobs.len() as u64 } else { 0 },
            worker_batches: u64::from(worker),
            ..Default::default()
        };
        Some((cache, stats))
    }

    /// Live arithmetic operands are the only keys. Different warheads,
    /// distances and entities may share a divide even when the kernel misses.
    pub(crate) fn lookup(&self, input: DamageMathInput) -> Option<PreparedDamageMath> {
        if input.incoming <= 0 { return None; }
        let defended = *self.divides.get(&input.divide_key())?;
        let delta = self.kernels.get(&input.recipe_key()).copied();
        Some(PreparedDamageMath { input, defended, delta,
            attempted: false, divides_reused: false, kernel_reused: false })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::combat::damage::{DefenceDivisors, ImmunityInputs, TargetDamageView};
    use crate::sim::combat::damage::kernel::DamageWarhead;
    use crate::sim::combat::damage::receive::{receive_damage, receive_damage_with_math};
    use crate::util::native_x87::NativeF64Bits;

    fn input(damage: i32) -> DamageMathInput {
        DamageMathInput {
            incoming: damage,
            warhead: DamageWarhead { cell_spread: 2.0, percent_at_max: 0.5,
                armor_multiplier: NativeF64Bits::ONE },
            divisors: DefenceDivisors::default(), distance: 0,
            no_damage: false, max_damage: 10000,
        }
    }

    #[test]
    fn volley_cache_reuses_across_regions_and_falls_back_on_changed_operands() {
        let mut candidates = Vec::new();
        for i in 0..128 { candidates.push(((i % 4, 0), input(100))); }
        let (cache, stats) = DamageVolleyCache::build(&candidates).unwrap();
        assert_eq!((stats.candidates, stats.recipes, stats.divide_keys, stats.jobs), (128, 1, 1, 0));
        let mut exact = cache.lookup(input(100)).unwrap();
        assert!(exact.delta.is_some());
        let target = TargetDamageView { current_hp: 300, object_immune: false, relative_damage: None };
        let gates = ImmunityInputs { affects_allies: true, ..Default::default() };
        let same = input(100);
        assert_eq!(
            receive_damage(same.incoming, Some(same.warhead), &target, &same.divisors,
                &gates, same.distance, same.no_damage, same.max_damage),
            receive_damage_with_math(same.incoming, Some(same.warhead), &target, &same.divisors,
                &gates, same.distance, same.no_damage, same.max_damage, Some(&mut exact)),
        );
        assert!(exact.divides_reused && exact.kernel_reused);
        let mut moved = input(100); moved.distance = 77;
        let mut partial = cache.lookup(moved).unwrap();
        assert!(partial.delta.is_none());
        let serial = receive_damage(moved.incoming, Some(moved.warhead), &target, &moved.divisors,
            &gates, moved.distance, moved.no_damage, moved.max_damage);
        let answer = receive_damage_with_math(moved.incoming, Some(moved.warhead), &target,
            &moved.divisors, &gates, moved.distance, moved.no_damage, moved.max_damage, Some(&mut partial));
        assert_eq!(serial, answer);
        assert!(partial.divides_reused && !partial.kernel_reused);
        let mut changed_warhead = input(100);
        changed_warhead.warhead.percent_at_max = 0.25;
        assert!(cache.lookup(changed_warhead).unwrap().delta.is_none());
        moved.divisors.ae_armor = -0.0;
        assert!(cache.lookup(moved).is_none());
        assert!(cache.lookup(input(101)).is_none());
        let mut store = crate::sim::entity_store::EntityStore::default();
        store.enable_region_volley(true);
        store.install_region_volley(cache, stats);
        assert!(store.region_volley_active());
        store.clear_region_volley();
        assert!(!store.region_volley_active());
        assert!(store.region_volley_proposal(input(100)).is_none());
    }

    #[test]
    fn volley_cache_worker_jobs_match_serial_recipes() {
        let candidates: Vec<_> = (1..=128).map(|i| (((i % 4) as u16, 0), input(i))).collect();
        let (cache, stats) = DamageVolleyCache::build(&candidates).unwrap();
        assert_eq!(stats.worker_batches, 1);
        assert!(stats.jobs >= 2);
        for (_, input) in candidates {
            let expected = input.prepare();
            let actual = cache.lookup(input).unwrap();
            assert_eq!((actual.defended, actual.delta), (expected.defended, expected.delta));
        }
    }
}
