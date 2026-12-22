// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Coordinator-owned admission at a common committed frontier. No allocation
//! RPC, atomic or wait on the constructor hot path. An unspent suffix of a
//! replaced grant is burned forever. No arbitrary retry after turn failure.
use vera20k_core::sim::world::{
    Simulation,
    native_numeric::{NativeNumericBootstrap, NativeNumericGrant, NativeNumericReceipt},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantRow {
    pub lane: u16,
    pub demand: u32,
    pub before: NativeNumericReceipt,
    pub replacement: Option<NativeNumericGrant>,
    pub after: NativeNumericReceipt,
}

#[derive(Debug, Clone)]
pub struct NumericAuthority {
    boot: NativeNumericBootstrap,
    frontier: Option<u64>,
    high_water: u32,
    admitted: Vec<NativeNumericReceipt>,
    // Closed grant prefixes actually consumed. Replaced unspent suffixes
    // are never treated as evidence of a live identity at a handoff.
    closed_spent: Vec<(u32,u32)>,
}

impl NumericAuthority {
    pub fn new(boot: NativeNumericBootstrap) -> Result<Self, String> {
        boot.validate()?;
        Ok(Self {
            boot, frontier: None, high_water: boot.reserved_through, closed_spent:Vec::new(),
            admitted: (0..boot.lanes).map(|lane| NativeNumericReceipt {
                grant: boot.fence(lane), consumed_through: boot.reserved_through,
            }).collect(),
        })
    }

    /// Receipt and demand arrays are canonical lane order, not arrival order.
    /// Demand is a caller-provided conservative upper bound for the next
    /// indivisible turn. Computing that bound for all stock constructors is
    /// a future activation condition, not supplied by this experiment.
    fn prepare(&self, frontier: u64, receipts: &[NativeNumericReceipt], demands: &[u32])
        -> Result<(Self, Vec<GrantRow>), String>
    {
        if receipts.len() != self.admitted.len() || demands.len() != self.admitted.len()
            || match self.frontier {
                None => frontier != 0,
                Some(old) => old.checked_add(1) != Some(frontier),
            }
        { return Err("numeric grant requires complete cohort at next committed frontier".into()); }
        let mut next = self.clone();
        next.frontier = Some(frontier);
        let mut rows = Vec::with_capacity(receipts.len());
        for (index, ((&receipt, &demand), &previous)) in receipts.iter()
            .zip(demands).zip(&self.admitted).enumerate()
        {
            if receipt.grant != previous.grant || receipt.grant.lane as usize != index
                || receipt.consumed_through < previous.consumed_through
                || receipt.consumed_through > receipt.grant.end
            { return Err(format!("invalid or stale numeric receipt for lane {index}")); }
            let remaining = receipt.grant.end - receipt.consumed_through;
            let (replacement, after) = if remaining < demand {
                // Round up to amortize admissions, but fall back to exactly
                // the required demand near exhaustion. The positive signed
                // limit is never crossed even on malicious inputs.
                let available = i32::MAX as u32 - next.high_water;
                if demand > available { return Err("native numeric namespace exhausted".into()); }
                let capacity = demand.max(256).min(available);
                let grant = NativeNumericGrant {
                    session: self.boot.session, lane: index as u16,
                    sequence: receipt.grant.sequence.checked_add(1).ok_or("numeric grant sequence exhausted")?,
                    start: next.high_water, end: next.high_water + capacity,
                };
                if receipt.consumed_through>receipt.grant.start {
                    next.closed_spent.push((receipt.grant.start,receipt.consumed_through));
                }
                next.high_water = grant.end;
                (Some(grant), NativeNumericReceipt { grant, consumed_through: grant.start })
            } else { (None, receipt) };
            next.admitted[index] = after;
            rows.push(GrantRow { lane: index as u16, demand, before: receipt, replacement, after });
        }
        Ok((next, rows))
    }

    /// Current in-process correctness boundary. All receipts and all next
    /// local grants are checked before one Simulation changes. Owner threads
    /// must eventually implement an equivalent prepare/commit/ack barrier.
    pub fn admit(&mut self, frontier: u64, owners: &mut [&mut Simulation], demands: &[u32])
        -> Result<Vec<GrantRow>, String>
    {
        let receipts = owners.iter().map(|sim| {
            if sim.session().tick() != frontier { return Err("owner numeric frontier differs".into()); }
            sim.federation_numeric_receipt()
        }).collect::<Result<Vec<_>, String>>()?;
        let (next, rows) = self.prepare(frontier, &receipts, demands)?;
        for (sim, row) in owners.iter().zip(&rows) {
            if let Some(grant) = row.replacement {
                sim.federation_validate_numeric_grant(row.before, grant)?;
            }
        }
        for (sim, row) in owners.iter_mut().zip(&rows) {
            if let Some(grant) = row.replacement {
                // All owners remain exclusively borrowed after full preflight.
                sim.federation_apply_numeric_grant(row.before, grant)
                    .expect("preflighted numeric cohort cannot change");
            }
        }
        *self = next;
        Ok(rows)
    }

    /// Reconcile a committed movement frontier without bootstrapping another
    /// ID namespace. A contiguous previously admitted turn can acknowledge
    /// consumption in its actual grant. Skipped idle frontiers are allowed
    /// only if every receipt is unchanged (no intervening allocation).
    pub(crate) fn at_handoff(&self,frontier:u64,receipts:&[NativeNumericReceipt])->Result<Self,String>{
        let target=frontier.checked_sub(1);
        if self.frontier>target || receipts.len()!=self.admitted.len(){
            return Err("numeric authority is ahead of handoff or lane census differs".into());
        }
        for (index,(&observed,&prior)) in receipts.iter().zip(&self.admitted).enumerate(){
            if observed.grant!=prior.grant||usize::from(observed.grant.lane)!=index
                || observed.consumed_through<prior.consumed_through||observed.consumed_through>observed.grant.end
                || (self.frontier!=target && observed!=prior){
                return Err("unproven native numeric history at lifecycle handoff".into());
            }
        }
        let mut next=self.clone();
        next.frontier=target;
        next.admitted=receipts.to_vec();
        Ok(next)
    }

    /// Only startup-fenced IDs and actually spent native grant prefixes are
    /// known; high-water alone includes never-issued burned gaps.
    pub(crate) fn visible_id_proven(&self,id:i32)->bool {
        if id<=0{return false;}
        let id=id as u32;
        id<=self.boot.reserved_through||self.closed_spent.iter().any(|&(lo,hi)|lo<id&&id<=hi)
            || self.admitted.iter().any(|r|r.grant.start<id&&id<=r.consumed_through)
    }

    /// A parked lane has no constructor and receives no new grant or clock
    /// update. Still include its exact receipt in the original global ledger
    /// every frame so leader grants can never overlap a parked interval.
    pub(crate) fn admit_exclusive(&mut self,frontier:u64,leader:&mut Simulation,
        parked:&[NativeNumericReceipt],demand:u32)->Result<GrantRow,String>
    {
        if leader.session().tick()!=frontier||parked!=&self.admitted[1..]{
            return Err("exclusive numeric turn has stale leader or parked receipts".into());
        }
        let mut receipts=vec![leader.federation_numeric_receipt()?];
        receipts.extend_from_slice(parked);
        let mut demands=vec![0;receipts.len()];demands[0]=demand;
        let (next,rows)=self.prepare(frontier,&receipts,&demands)?;
        if rows.iter().skip(1).any(|r|r.replacement.is_some()||r.after!=r.before){
            return Err("exclusive numeric turn attempted a parked-lane grant".into());
        }
        let row=rows.into_iter().next().ok_or("missing exclusive numeric leader")?;
        if let Some(grant)=row.replacement {
            leader.federation_validate_numeric_grant(row.before,grant)?;
            leader.federation_apply_numeric_grant(row.before,grant)
                .expect("preflighted exclusive numeric grant cannot change");
        }
        *self=next;
        Ok(row)
    }

    pub fn high_water(&self) -> u32 { self.high_water }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn boot(end:u32)->NativeNumericBootstrap {
        NativeNumericBootstrap { session: 7, lanes: 2, saved_prefix: 0, reserved_through: end }
    }
    #[test]
    fn deterministic_retain_and_refill_without_reuse() {
        let a=NumericAuthority::new(boot(1000)).unwrap();
        let (a,rows)=a.prepare(0,&a.admitted,&[10,300]).unwrap();
        assert_eq!(rows[0].after.grant.end,1256);
        assert_eq!(rows[1].after.grant.start,1256);
        let mut receipts=a.admitted.clone();
        receipts[0].consumed_through=1250;
        receipts[1].consumed_through+=2;
        let (b,rows)=a.prepare(1,&receipts,&[7,20]).unwrap();
        assert_eq!(rows[0].after.grant.start,1556);
        assert_eq!(rows[0].after.grant.sequence,2);
        assert_eq!(rows[1].replacement,None);
        assert_eq!(b.high_water(),1812);
        assert!(b.prepare(2,&receipts,&[1,1]).is_err());
        assert!(b.prepare(1,&b.admitted,&[1,1]).is_err());
    }
    #[test]
    fn handoff_preserves_spent_prefix_but_not_burned_suffix(){
        let a=NumericAuthority::new(boot(1000)).unwrap();
        let (a,_)=a.prepare(0,&a.admitted,&[20,20]).unwrap();
        let mut receipts=a.admitted.clone();
        receipts[0].consumed_through+=5;
        receipts[1].consumed_through+=3;
        let at=a.at_handoff(1,&receipts).unwrap();
        assert!(at.visible_id_proven(1005));
        assert!(!at.visible_id_proven(1006));
        assert!(at.visible_id_proven(1259));
        let (next,_)=at.prepare(1,&receipts,&[256,0]).unwrap();
        assert!(next.visible_id_proven(1005));
        assert!(!next.visible_id_proven(1006));
        assert!(!next.visible_id_proven(1256));
        assert_eq!(next.admitted[1],receipts[1]);
        let frozen=next.at_handoff(6,&next.admitted).unwrap();
        assert_eq!(frozen.high_water(),next.high_water());
        assert_eq!(frozen.closed_spent,next.closed_spent);
        assert!(frozen.prepare(6,&frozen.admitted,&[1,0]).is_ok());
        let mut forged=next.admitted.clone();forged[1].consumed_through+=1;
        assert!(next.at_handoff(6,&forged).is_err());
        assert!(next.at_handoff(1,&next.admitted).is_err());
    }

    #[test]
    fn invalid_cohort_or_exhaustion_does_not_consume_range() {
        let a=NumericAuthority::new(boot(i32::MAX as u32-8)).unwrap();
        assert!(a.prepare(0,&a.admitted,&[5,4]).is_err());
        let mut receipts=a.admitted.clone();
        receipts.swap(0,1);
        assert!(a.prepare(0,&receipts,&[1,1]).is_err());
        assert!(a.prepare(1,&a.admitted,&[1,1]).is_err());
        let (b,rows)=a.prepare(0,&a.admitted,&[8,0]).unwrap();
        assert_eq!(b.high_water(),i32::MAX as u32);
        assert_eq!(rows[1].replacement,None);
        assert_eq!(a.high_water(),i32::MAX as u32-8);
    }
}
