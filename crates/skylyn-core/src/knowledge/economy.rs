//! L0 economic facts and conditional cash-flow calculation. Projected income
//! and counterfactual denial never enter the spendable wallet.
use std::collections::VecDeque;
use crate::{Tick, knowledge::time::{TickRange, hold_window}};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoneyRange {
    low: i64,
    high: i64,
}
impl MoneyRange {
    pub fn new(low: i64, high: i64) -> Option<Self> {
        (low <= high).then_some(Self { low, high })
    }
    pub const fn exact(amount: i64) -> Self { Self { low: amount, high: amount } }
    pub fn low(self) -> i64 { self.low }
    pub fn high(self) -> i64 { self.high }
    pub fn checked_add(self, other: Self) -> Option<Self> {
        Self::new(self.low.checked_add(other.low)?, self.high.checked_add(other.high)?)
    }
    pub fn checked_sub(self, other: Self) -> Option<Self> {
        Self::new(self.low.checked_sub(other.high)?, self.high.checked_sub(other.low)?)
    }
}

/// A periodically paying (or charging) asset. first is time AFTER acquiring
/// the asset, not an absolute clock. All payment amounts are signed. An
/// unknown initial phase can be a bounded range rather than invented zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Periodic {
    None,
    Known { amount: i64, period: Tick, first: TickRange },
    Unknown,
}

/// The host supplies the actual startup eligibility: e.g. capture from a
/// passive owner in stock RA2. None means unknown, not a zero reward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CashTerms {
    pub startup: Option<i64>,
    pub periodic: Periodic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureScenario {
    pub horizon: Tick,
    pub arrival: TickRange,
    pub hold: TickRange,
    /// Cumulative estimated investment/opportunity cost, nonnegative.
    /// It is caller-owned and charged for the scenario even if capture fails.
    pub costs: MoneyRange,
    /// Signed independently estimated opponent receipts prevented. None
    /// means unknown/no counterfactual supplied, not spendable own income.
    pub denied: Option<MoneyRange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Projection {
    pub startup: Option<MoneyRange>,
    pub recurring: Option<MoneyRange>,
    pub own_receipts: Option<MoneyRange>,
    pub own_net: Option<MoneyRange>,
    pub relative_net: Option<MoneyRange>,
    pub held: TickRange,
}

fn pulses(held: Tick, first: Tick, period: Tick) -> Option<u64> {
    if period == 0 { return None; }
    if held < first { Some(0) } else { 1u64.checked_add((held - first) / period) }
}
fn signed_range(amount: i64, least: u64, most: u64) -> Option<MoneyRange> {
    let a = i128::from(amount) * i128::from(least);
    let b = i128::from(amount) * i128::from(most);
    MoneyRange::new(i64::try_from(a.min(b)).ok()?, i64::try_from(a.max(b)).ok()?)
}

/// The scenario is conditional on legal capture, the supplied time/hold
/// bounds and continuous operational service. Destruction, interrupted
/// production, power outages, and native timer loss are not predicted.
/// Startup is counted only for arrivals strictly before horizon. No
/// probability is invented: the returned endpoints are scenario bounds.
pub fn project_capture(terms: CashTerms, scenario: CaptureScenario) -> Projection {
    let possible = scenario.arrival.earliest() < scenario.horizon;
    let certain = scenario.arrival.latest() < scenario.horizon;
    let held = hold_window(scenario.horizon, scenario.arrival, scenario.hold);
    let startup = if !possible { Some(MoneyRange::exact(0)) }
        else { terms.startup.and_then(|v| signed_range(v, u64::from(certain), 1)) };
    let recurring = if !possible { Some(MoneyRange::exact(0)) } else {
        match terms.periodic {
            Periodic::None => Some(MoneyRange::exact(0)),
            Periodic::Unknown => None,
            Periodic::Known { amount: 0, .. } => Some(MoneyRange::exact(0)),
            Periodic::Known { amount, period, first } => {
                let least = if certain { pulses(held.earliest(), first.latest(), period) } else { Some(0) };
                least.zip(pulses(held.latest(), first.earliest(), period))
                    .and_then(|(lo, hi)| signed_range(amount, lo, hi))
            }
        }
    };
    let own_receipts = startup.zip(recurring).and_then(|(a,b)| a.checked_add(b));
    let own_net = if scenario.costs.low() < 0 { None }
        else { own_receipts.and_then(|cash| cash.checked_sub(scenario.costs)) };
    let relative_net = own_net.zip(scenario.denied).and_then(|(a,b)| a.checked_add(b));
    Projection { startup, recurring, own_receipts, own_net, relative_net, held }
}

/// Positive, measured flow as credits per caller-specified number of ticks.
/// No future receipt is added to current liquidity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IncomeRate {
    pub credits: i64,
    pub ticks: Tick,
}
impl IncomeRate {
    pub fn wait_for(self, gap: u64) -> Option<Tick> {
        if gap == 0 { return Some(0); }
        if self.credits <= 0 || self.ticks == 0 { return None; }
        u64::try_from((u128::from(gap)*u128::from(self.ticks)).div_ceil(self.credits as u128)).ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Liquidity {
    pub wallet: i64,
    pub unpaid: i64,
    pub protected: i64,
}
impl Liquidity {
    /// Debt and protected resources must be supplied exactly once by the
    /// caller; negative money is not permission to spend.
    pub fn free(self) -> Option<i64> {
        if self.unpaid < 0 || self.protected < 0 { return None; }
        self.wallet.checked_sub(self.unpaid)?.checked_sub(self.protected)
    }
    pub fn funding_gap(self, price: i64) -> Option<u64> {
        if price < 0 { return None; }
        let gap = i128::from(price) - i128::from(self.free()?);
        u64::try_from(gap.max(0)).ok()
    }
}

/// Local meter, not a persistent L0 daemon. Uses the host's wrapping
/// cumulative earned counter (wallet + actual expenditure), not wallet delta.
#[derive(Debug)]
pub struct IncomeMeter {
    samples: VecDeque<(Tick, i32)>,
    minimum_spacing: Tick,
    window: Tick,
    minimum_window: Tick,
}
impl IncomeMeter {
    pub fn new(minimum_spacing: Tick, window: Tick, minimum_window: Tick) -> Self {
        Self { samples: VecDeque::new(), minimum_spacing: minimum_spacing.max(1),
            window: window.max(1), minimum_window: minimum_window.max(1) }
    }
    pub fn sample(&mut self, now: Tick, earned: i32) {
        if self.samples.back().is_some_and(|(at,_)| now < *at) {
            self.samples.clear();
        }
        if self.samples.back().is_some_and(|(at,_)| now - *at < self.minimum_spacing) { return; }
        self.samples.push_back((now, earned));
        while self.samples.len() > 2 && now-self.samples.front().map_or(now, |(at,_)|*at)>self.window {
            self.samples.pop_front();
        }
    }
    pub fn rate(&self) -> Option<IncomeRate> {
        let (start,before)=*self.samples.front()?;
        let (end,after)=*self.samples.back()?;
        let elapsed=end.checked_sub(start)?;
        (elapsed>=self.minimum_window).then_some(IncomeRate {
            credits:i64::from(after.wrapping_sub(before)),ticks:elapsed })
    }
    pub fn per(&self, ticks: Tick) -> Option<i32> {
        let rate=self.rate()?;
        i32::try_from(i128::from(rate.credits)*i128::from(ticks)/i128::from(rate.ticks)).ok()
    }
}

/// AP026/AP028 legacy score. Re-exported by commitment.rs. Its synthetic
/// denial and bound are compatibility policy, not the new cash forecast.
pub(crate) fn legacy_prize(startup: i32, recurring: i32, interval: Tick,
                           passive: bool, competitive: bool, horizon: Tick, travel: Tick) -> i32 {
    if travel >= horizon { return 0; }
    let held = horizon-travel;
    let periodic = if interval>0 {
        i64::from(recurring.max(0)).saturating_mul(i64::try_from(held/interval).unwrap_or(i64::MAX))
    } else { 0 };
    let cash=i64::from(if passive {startup.max(0)}else{0});
    cash.saturating_add(if competitive {cash}else{0}).saturating_add(periodic).clamp(0,6000) as i32
}
