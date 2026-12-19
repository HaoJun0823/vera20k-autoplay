//! Host-independent frame wallet arithmetic. Native observations remain authoritative.
/// What the wallet can actually spend this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// What the lines have been promised and have not paid out yet.
    pub committed: i32,
    /// The wallet minus the commitment.
    pub free: i32,
    /// Credits per minute, when the meter has a window.
    pub income: Option<i32>,
}

impl Budget {
    pub fn without_reserve(self, credits: i32) -> Self {
        Self { free: credits.saturating_sub(self.committed), ..self }
    }

    /// Reserve an *accepted* new queue request against this frame's shared
    /// wallet. A building, soldier, aircraft and vehicle all see the same
    /// available credits; production itself charges later, so without this
    /// ledger each idle line can independently spend the entire snapshot.
    pub fn try_commit(&mut self, cost: i32) -> bool {
        if cost < 0 || self.free < cost {
            return false;
        }
        self.free = self.free.saturating_sub(cost);
        self.committed = self.committed.saturating_add(cost);
        true
    }

    /// Account for already proposed same-frame purchases. This is debt,
    /// not an optional reserve which emergency code may release.
    pub fn after_commitment(self, cost: i32) -> Self {
        Self { committed: self.committed.saturating_add(cost.max(0)),
            free: self.free.saturating_sub(cost.max(0)), ..self }
    }

    /// The same budget with `credits` held back.
    ///
    /// The yard reserves what it is saving for (host policy), and a
    /// factory that spends it is a house that never finishes the structure it
    /// decided on. One owner for "how much may the lines spend", so a caller
    /// cannot reserve money one place and spend it in another.
    pub fn reserving(&self, credits: i32) -> Self {
        Self {
            committed: self.committed,
            free: self.free.saturating_sub(credits.max(0)),
            income: self.income,
        }
    }
}
