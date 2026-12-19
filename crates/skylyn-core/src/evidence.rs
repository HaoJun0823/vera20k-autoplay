//! Shared evidence vocabulary, not a global perception cache. Rule data can
//! be evaluated locally; an estimate or hidden state is never a receipt.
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
    /// Caller verified the value using authorized host observation or rule
    /// data in this observation epoch.
    Observed { at: Tick, value: T },
    /// Local inference, usable for planning but not terminal settlement.
    Estimated { at: Tick, value: T },
    Missing(Missing),
}

impl<T> Evidence<T> {
    /// Freshness is caller-selected, in simulation ticks. Future samples
    /// never qualify. This method deliberately excludes estimates.
    pub fn observed_within(&self, now: Tick, max_age: Tick) -> Option<&T> {
        match self {
            Self::Observed { at, value } if now>=*at && now-*at<=max_age => Some(value),
            _ => None,
        }
    }

    pub fn estimate_or_observation(&self, now: Tick, max_age: Tick) -> Option<&T> {
        match self {
            Self::Observed { at, value } | Self::Estimated { at, value }
                if now>=*at && now-*at<=max_age => Some(value),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ap029_estimate_is_not_a_terminal_observation() {
        let observed=Evidence::Observed{at:10,value:3};
        let estimate=Evidence::Estimated{at:10,value:3};
        assert_eq!(observed.observed_within(11,1),Some(&3));
        assert_eq!(observed.observed_within(9,10),None);
        assert_eq!(observed.observed_within(12,1),None);
        assert_eq!(estimate.observed_within(11,1),None);
        assert_eq!(estimate.estimate_or_observation(11,1),Some(&3));
        assert_eq!(Evidence::<u32>::Missing(Missing::OutsideScope).estimate_or_observation(11,1),None);
    }
}
