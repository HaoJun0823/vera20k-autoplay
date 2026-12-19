//! Explicit time units: simulation ticks, not presentation FPS or seconds.
//! A range is a conditional planning bound, not a guarantee of completion.
use crate::Tick;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickRange {
    earliest: Tick,
    latest: Tick,
}
impl TickRange {
    pub fn new(earliest: Tick, latest: Tick) -> Option<Self> {
        (earliest <= latest).then_some(Self { earliest, latest })
    }
    pub const fn exact(ticks: Tick) -> Self { Self { earliest: ticks, latest: ticks } }
    pub fn earliest(self) -> Tick { self.earliest }
    pub fn latest(self) -> Tick { self.latest }
    pub fn checked_add(self, other: Self) -> Option<Self> {
        Self::new(self.earliest.checked_add(other.earliest)?, self.latest.checked_add(other.latest)?)
    }
    /// Work that can genuinely be performed in parallel, e.g. independent
    /// lines. The caller must first establish that no resource/line conflict
    /// exists; a max of durations does not imply independence.
    pub fn parallel(self, other: Self) -> Self {
        Self { earliest: self.earliest.max(other.earliest), latest: self.latest.max(other.latest) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeadlineFit {
    Within,
    Possible,
    TooLate,
    Unknown,
}

/// Equality is allowed for completion by an inclusive deadline. This differs
/// from the expiration of an action authorization (which is exclusive).
pub fn deadline_fit(now: Tick, duration: Option<TickRange>, deadline: Tick) -> DeadlineFit {
    if now > deadline { return DeadlineFit::TooLate; }
    let Some(d) = duration else { return DeadlineFit::Unknown; };
    let remaining = deadline - now;
    if d.latest <= remaining { DeadlineFit::Within }
    else if d.earliest <= remaining { DeadlineFit::Possible }
    else { DeadlineFit::TooLate }
}

/// Distance/speed expressed in matching units. No route, obstacles, loading,
/// acceleration or formation delay is inferred by this lower bound.
pub fn travel_lower_bound(distance: u64, units_per_tick: u64) -> Option<Tick> {
    (units_per_tick > 0).then(|| distance.div_ceil(units_per_tick))
}

/// Scenario hold length within a horizon whose endpoints are relative to the
/// assessment tick. Capture must happen strictly before the horizon.
pub fn hold_window(horizon: Tick, arrival: TickRange, hold: TickRange) -> TickRange {
    TickRange {
        earliest: horizon.saturating_sub(arrival.latest).min(hold.earliest),
        latest: horizon.saturating_sub(arrival.earliest).min(hold.latest),
    }
}
