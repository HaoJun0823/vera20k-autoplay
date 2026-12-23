//! Shared evidence vocabulary, not a global perception cache.
//! Adapted from the archived SkyLyn evidence contract. The host remains
//! responsible for authority, observation scope and session/epoch validity.
//! An observation of a value is not proof that an action caused it.
use crate::Tick;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    NotObserved,
    OutsideScope,
    Unavailable,
    NotApplicable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence<T> {
    /// Caller verified the value through authorized host observation or rule
    /// data in this observation epoch.
    Observed { at: Tick, value: T },
    /// Local inference, usable for planning but not terminal settlement.
    Estimated { at: Tick, value: T },
    Missing(Missing),
}

impl<T> Evidence<T> {
    /// Freshness is caller-selected, in simulation ticks. Future samples
    /// never qualify. Estimates are deliberately excluded. The caller must
    /// already have established a common session/epoch.
    pub fn observed_within(&self, now: Tick, max_age: Tick) -> Option<&T> {
        match self {
            Self::Observed { at, value } if now >= *at && now - *at <= max_age => Some(value),
            _ => None,
        }
    }

    /// Planning may use an observation or an estimate, subject to freshness.
    /// This does not promote an estimate into an observed native effect.
    pub fn estimate_or_observation(&self, now: Tick, max_age: Tick) -> Option<&T> {
        match self {
            Self::Observed { at, value } | Self::Estimated { at, value }
                if now >= *at && now - *at <= max_age => Some(value),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_is_not_a_terminal_observation() {
        let observed = Evidence::Observed { at: 10, value: 3 };
        let estimate = Evidence::Estimated { at: 10, value: 3 };
        assert_eq!(observed.observed_within(11, 1), Some(&3));
        assert_eq!(observed.observed_within(9, 10), None);
        assert_eq!(observed.observed_within(12, 1), None);
        assert_eq!(estimate.observed_within(11, 1), None);
        assert_eq!(estimate.estimate_or_observation(11, 1), Some(&3));
        assert_eq!(estimate.estimate_or_observation(9, 10), None);
        assert_eq!(estimate.estimate_or_observation(12, 1), None);
    }

    #[test]
    fn missing_never_becomes_an_observed_zero() {
        let zero = Evidence::Observed { at: 10, value: 0 };
        assert_eq!(zero.observed_within(10, 0), Some(&0));
        for reason in [
            Missing::NotObserved,
            Missing::OutsideScope,
            Missing::Unavailable,
            Missing::NotApplicable,
        ] {
            let missing = Evidence::<i32>::Missing(reason);
            assert_eq!(missing.observed_within(10, Tick::MAX), None);
            assert_eq!(missing.estimate_or_observation(10, Tick::MAX), None);
        }
    }

    #[test]
    fn tick_boundary_is_inclusive_without_wraparound() {
        let old = Evidence::Observed { at: 0, value: 7 };
        assert_eq!(old.observed_within(Tick::MAX, Tick::MAX), Some(&7));
        assert_eq!(old.observed_within(Tick::MAX, Tick::MAX - 1), None);
        let future = Evidence::Observed { at: Tick::MAX, value: 7 };
        assert_eq!(future.observed_within(0, Tick::MAX), None);
        assert_eq!(future.observed_within(Tick::MAX, 0), Some(&7));
    }
}
