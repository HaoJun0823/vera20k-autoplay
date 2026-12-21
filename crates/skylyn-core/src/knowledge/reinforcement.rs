//! AP085: bounded local cooperation recommendations, not task or fire authority.
use super::formation::{Cell,distance};

/// Partition current physical ready actors by deterministic spatial locality.
/// Each actor appears at most once; a batch is no promise of mutual support.
pub fn local_batches(rows:&[(u64,Cell)])->Vec<Vec<u64>>{
    let mut pending=rows.to_vec();
    pending.sort_unstable_by_key(|&(id,_)|id);
    pending.dedup_by_key(|r|r.0);
    pending.truncate(96);
    let mut result=Vec::new();
    while let Some(&(_,seed))=pending.first(){
        let mut batch=Vec::new();
        pending.retain(|&(id,at)|{
            if batch.len()<24&&distance(at,seed)<=10{batch.push(id);false}else{true}
        });
        result.push(batch);
    }
    result
}

/// Bounded rear/side waypoint toward a witnessed friendly fighting position.
/// Do not send a reinforcing actor into the leader or ahead of the leader
/// toward the contact. A long transit may require several new observations.
pub fn stage_rank(from:Cell,post:Cell,anchor:Cell,target:Cell)->Option<(u16,u16,u16,Cell)>{
    stage_rank_with_activation(from,post,anchor,target,false)
}
/// Recently released ordinary stock may look farther for an actual peer,
/// but must still travel only one short safe rear/side leg.
pub fn stage_rank_with_activation(from:Cell,post:Cell,anchor:Cell,target:Cell,recent:bool)
    ->Option<(u16,u16,u16,Cell)>{
    let before=distance(from,anchor);let after=distance(post,anchor);
    let travel=distance(from,post);
    if !(8..=activation_radius(recent)).contains(&before)||!(3..=14).contains(&travel)
        ||after<4||before.saturating_sub(after)<3
        ||distance(post,target)<distance(anchor,target){return None;}
    Some((after.saturating_sub(6),after.abs_diff(6),travel,post))
}

pub fn activation_radius(recent:bool)->u16{if recent{60}else{36}}

/// Physical ready bodies and incoming movement legs are distinct witnesses.
/// No strength or damage is attributed to the latter.
pub fn needs_peer(ready:usize,incoming:usize)->bool{
    ready>0&&ready<3&&incoming<1
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn separate_fronts_get_independent_batches(){
        let rows=[(5,(45,6)),(1,(4,4)),(6,(46,7)),(2,(5,6)),(2,(5,6))];
        assert_eq!(local_batches(&rows),vec![vec![1,2],vec![5,6]]);
    }
    #[test]fn rear_stage_closes_without_entering_source_or_exceeding_leg(){
        assert!(stage_rank((5,5),(17,5),(24,5),(29,5)).is_some());
        assert!(stage_rank((5,5),(24,5),(24,5),(29,5)).is_none());
        assert!(stage_rank((22,18),(26,17),(24,5),(29,5)).is_none());
        assert!(stage_rank((5,5),(7,5),(24,5),(29,5)).is_none());
    }
    #[test]fn fresh_actor_can_join_more_distant_peer_but_not_take_long_leg(){
        assert!(stage_rank((5,5),(17,5),(48,5),(54,5)).is_none());
        assert!(stage_rank_with_activation((5,5),(17,5),(48,5),(54,5),true).is_some());
        assert!(stage_rank_with_activation((5,5),(25,5),(48,5),(54,5),true).is_none());
        assert!(stage_rank_with_activation((5,5),(17,5),(70,5),(75,5),true).is_none());
    }
    #[test]fn no_incoming_credit_for_ready_fire(){
        assert!(needs_peer(1,0));
        assert!(!needs_peer(0,0));
        assert!(!needs_peer(1,1));
        assert!(!needs_peer(3,0));
    }
}
