//! L0: portable identity and proposal vocabulary.

pub type ActorId = u64;
pub type Tick = u64;

/// Purpose of an optional capital investment. Recovery steps remain
/// independently essential and may preempt all of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProjectKind {
    ContinuitySupport,
    BackupYard,
    CrossUnit,
    CrossFacility,
}

/// A quote is not a command. The key is deliberately generic (a portable
/// catalog key on another host); neither product price nor feasibility is
/// inferred by the kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quote<K> {
    pub kind: ProjectKind,
    pub key: K,
    pub price: i32,
    pub operating_floor: i32,
    pub priority: u16,
}
impl<K> Quote<K> {
    pub fn funding_target(&self) -> i32 {
        self.price.saturating_add(self.operating_floor.max(0))
    }
}
