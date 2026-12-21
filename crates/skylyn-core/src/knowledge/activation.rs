//! AP088: bounded evidence lifetime for delivered mobile stock. These
//! functions cannot create stock, a lease, a native task or a purchase.
use crate::Tick;

pub const READY_EVIDENCE:Tick=360;
pub fn retained(now:Tick,delivered:Tick,last_handoff:Option<Tick>,ready:Option<Tick>,grace:Tick)->bool{
    let latest=last_handoff.unwrap_or(delivered).max(delivered);
    now.saturating_sub(latest)<grace
        ||ready.is_some_and(|at|now.saturating_sub(at)<READY_EVIDENCE)
}
/// Stock-only capacity follows observed army size in coarse buckets so
/// each recruit does not churn all already deployed standby duties.
pub fn standby_capacity(line:u32,support:u32)->u32{
    let count=line.max(support);
    if count==0{0}else{count.min(256).div_ceil(16).saturating_mul(16).max(32)}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn long_door_exit_keeps_exact_identity_for_review(){
        assert!(!retained(200,0,None,None,90));
        assert!(retained(200,0,Some(199),None,90));
        assert!(!retained(289,0,Some(199),None,90));
    }
    #[test]fn ready_identity_expires_independently_of_queue(){
        assert!(retained(540,0,Some(199),Some(200),90));
        assert!(!retained(560,0,Some(199),Some(200),90));
    }
    #[test]fn standby_expands_without_per_actor_revision(){
        assert_eq!(standby_capacity(0,0),0);
        assert_eq!(standby_capacity(1,24),32);
        assert_eq!(standby_capacity(33,40),48);
        assert_eq!(standby_capacity(33,48),48);
        assert_eq!(standby_capacity(u32::MAX,32),256);
    }
}
