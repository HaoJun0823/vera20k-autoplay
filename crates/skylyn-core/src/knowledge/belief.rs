//! L0 short-horizon mobile threat hypotheses. A hypothesis is geometry,
//! not a contact, a kill confirmation, a native route or attack permission.
pub type Cell = (u16, u16);
pub const MAX_AGE: u64 = 120;
pub const SAMPLE_FRAMES: u64 = 15;
const MAX_DRIFT: i64 = 8;
const MAX_REACH: i64 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sighting {
    pub cell: Cell,
    pub tick: u64,
    pub speed_leptons: u64,
    pub reach_cells: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hypothesis {
    pub last: Cell,
    pub predicted: Cell,
    pub radius: i32,
    pub age: u64,
}

fn component(old: u16, last: u16, dt: u64, age: u64, drift: i64) -> u16 {
    let delta = (i64::from(last) - i64::from(old)) * age as i64 / dt.max(1) as i64;
    (i64::from(last) + delta.clamp(-drift, drift)).clamp(0, i64::from(u16::MAX)) as u16
}

/// Only a lost observation may produce a hypothesis. Constant-velocity
/// extrapolation is bounded by native authored speed and a short horizon.
/// The uncertainty disk around the last position remains even if a trend exists.
pub fn infer(last: Sighting, previous: Option<Sighting>, now: u64,
    currently_seen: bool) -> Option<Hypothesis> {
    let age = now.checked_sub(last.tick)?;
    if currently_seen || age == 0 || age >= MAX_AGE || last.reach_cells <= 0 { return None; }
    let drift = (last.speed_leptons.saturating_mul(age).saturating_add(255) / 256)
        .min(MAX_DRIFT as u64) as i64;
    let predicted = previous.filter(|p| p.tick < last.tick
        && last.tick - p.tick <= SAMPLE_FRAMES * 2).map_or(last.cell, |p| {
        let dt = last.tick - p.tick;
        let horizon = age.min(30);
        (component(p.cell.0, last.cell.0, dt, horizon, drift),
         component(p.cell.1, last.cell.1, dt, horizon, drift))
    });
    let radius = (i64::from(last.reach_cells).min(MAX_REACH) + 1 + drift) as i32;
    Some(Hypothesis { last: last.cell, predicted, radius, age })
}

fn squared(a: Cell, b: Cell) -> i128 {
    let x = i128::from(a.0) - i128::from(b.0);
    let y = i128::from(a.1) - i128::from(b.1);
    x*x+y*y
}

fn permits_disk(from: Cell, to: Cell, center: Cell, radius: i32) -> bool {
    // Cheap bounding rejection before wide geometry on distant contacts.
    let r = radius.max(0);
    let x = i32::from(center.0);
    let y = i32::from(center.1);
    if x+r < i32::from(from.0.min(to.0)) || x-r > i32::from(from.0.max(to.0))
        || y+r < i32::from(from.1.min(to.1)) || y-r > i32::from(from.1.max(to.1)) {
        return true;
    }
    let dx = i128::from(to.0) - i128::from(from.0);
    let dy = i128::from(to.1) - i128::from(from.1);
    let ax = i128::from(center.0) - i128::from(from.0);
    let ay = i128::from(center.1) - i128::from(from.1);
    let len = dx*dx+dy*dy;
    let dot = ax*dx+ay*dy;
    let r2 = i128::from(radius)*i128::from(radius);
    let start = squared(from, center);
    // Allow an exposed scout to move monotonically outward, not to freeze.
    if start <= r2 { return len > 0 && dot <= 0 && squared(to, center) > start; }
    if len == 0 || dot <= 0 { return true; }
    if dot >= len { return squared(to, center) > r2; }
    let cross = ax*dy-ay*dx;
    cross*cross > r2*len
}

impl Hypothesis {
    /// A straight-leg caution proxy, not proof that the native routed path is safe.
    pub fn permits_leg(self, from: Cell, to: Cell) -> bool {
        permits_disk(from, to, self.last, self.radius)
            && permits_disk(from, to, self.predicted, self.radius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(cell: Cell, tick: u64) -> Sighting {
        Sighting {cell, tick, speed_leptons: 64, reach_cells: 3}
    }
    #[test]
    fn only_lost_fresh_contacts_predict() {
        let s=sample((20,20),100);
        assert!(infer(s,None,100,false).is_none());
        assert!(infer(s,None,110,true).is_none());
        assert!(infer(s,None,220,false).is_none());
        assert!(infer(s,None,99,false).is_none());
        assert!(infer(s,None,110,false).is_some());
    }
    #[test]
    fn trend_and_uncertainty_are_bounded() {
        let h=infer(sample((20,20),100),Some(sample((17,20),85)),115,false).unwrap();
        assert_eq!(h.predicted,(23,20));
        assert_eq!(h.radius,8);
        let old=infer(sample((20,20),100),Some(sample((17,20),10)),115,false).unwrap();
        assert_eq!(old.predicted,old.last);
        assert_eq!(infer(sample((20,20),100),None,219,false).unwrap().radius,12);
    }
    #[test]
    fn crossing_is_rejected_but_escape_is_allowed() {
        let h=infer(sample((20,20),100),None,101,false).unwrap();
        assert!(!h.permits_leg((10,20),(30,20)));
        assert!(!h.permits_leg((20,20),(20,20)));
        assert!(h.permits_leg((21,20),(28,20)));
        assert!(!h.permits_leg((21,20),(10,20)));
        assert!(h.permits_leg((10,10),(30,10)));
    }
}
