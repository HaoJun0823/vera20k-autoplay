//! AP032 L2 procurement transaction adapter. Routes native tokens through the
//! AP029 DemandBook; no engine types, native wallet, strategic authority,
//! clocks, path search or command issuer. The host owns all qualifications.
use std::collections::{BTreeMap,BTreeSet};
use crate::{ActorId,Tick,budget::Budget,contracts::{DemandRef,PurchaseId},
    demand::{Attempt,DemandBook,Error,Mandates,PurchaseOutcome,PurchaseState}};

/// Exact item on a particular native line and intended producer. The opaque
/// line key is the actual admission scope (one sidebar strip on Vera20K).
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Quote<P,L>{
    pub product:P,pub line:L,pub producer:ActorId,pub cost:i32,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Ticket<P,L>{
    pub id:PurchaseId,pub quote:Quote<P,L>,pub proposed_at:Tick,
    pub attempt:Option<Attempt>,pub product_actor:Option<ActorId>,
    pub executed_at:Option<Tick>,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Effect { Refused, Applied(Option<ActorId>) }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Delivery {
    /// Exact product still belongs to the native holder, not usable stock.
    Held,
    /// Host proves this exact actor physically left native production and is
    /// on the map with the correct type and owner. Qualification is separate.
    Present,
    /// Absence, type/owner change or no exact native identity: never success.
    Unknown,
}

/// Native line exclusivity is deliberately separate from organizational
/// capability keys: two goals can request the same real factory, but not
/// create two speculative approvals in the same idle strip.
#[derive(Debug)]
pub struct Broker<K,P,L>{
    book:DemandBook<K>,
    tickets:BTreeMap<PurchaseId,Ticket<P,L>>,
    by_line:BTreeMap<L,PurchaseId>,
    by_attempt:BTreeMap<u64,PurchaseId>,
    by_actor:BTreeMap<ActorId,PurchaseId>,
}
impl<K:Copy+Ord,P:Copy+Ord,L:Copy+Ord> Default for Broker<K,P,L>{
    fn default()->Self{Self::new(2048)}
}
impl<K:Copy+Ord,P:Copy+Ord,L:Copy+Ord> Broker<K,P,L>{
    pub fn new(history_capacity:usize)->Self{
        Self{book:DemandBook::new(history_capacity),tickets:BTreeMap::new(),
            by_line:BTreeMap::new(),by_attempt:BTreeMap::new(),by_actor:BTreeMap::new()}
    }
    pub fn book(&self)->&DemandBook<K>{&self.book}
    /// Inventory leases / mandate reconciliation are L2 operations. Native
    /// ticket transitions still go through Broker, not this stock adapter.
    pub fn reconcile_mandates(&mut self,now:Tick,mandates:&Mandates<K>){
        self.book.reconcile_mandates(now,mandates);
    }
    pub fn reserve_stock(&mut self,now:Tick,mandates:&Mandates<K>,d:DemandRef,
        actor:ActorId,key:K,usable:bool)->Result<crate::demand::StockLease,Error>{
        self.book.reserve_stock(now,mandates,d,actor,key,usable)
    }
    pub fn reassign_stock(&mut self,now:Tick,mandates:&Mandates<K>,expected:crate::demand::StockLease,
        to:DemandRef,key:K,qualified:bool)->Result<crate::demand::StockLease,Error>{
        self.book.reassign_stock(now,mandates,expected,to,key,qualified)
    }
    pub fn release_stock(&mut self,now:Tick,lease:crate::demand::StockLease,
        reason:crate::demand::StockRelease)->bool{
        self.book.release_stock(now,lease,reason)
    }
    pub fn tickets(&self)->impl Iterator<Item=Ticket<P,L>>+'_ {self.tickets.values().copied()}
    pub fn ticket(&self,id:PurchaseId)->Option<Ticket<P,L>>{self.tickets.get(&id).copied()}
    pub fn line_pending(&self,line:L)->bool{self.by_line.contains_key(&line)}
    pub fn product_pending(&self,actor:ActorId)->bool{self.by_actor.contains_key(&actor)}
    pub fn proposal(&self,now:Tick,product:P)->Option<PurchaseId>{
        // Exactly one emitted product on the exact proposal epoch. If an
        // adapter produces ambiguous requests, never guess the attribution.
        let mut rows=self.tickets.values().filter(|t|t.attempt.is_none()
            &&t.proposed_at==now&&t.quote.product==product);
        let first=rows.next()?.id;
        rows.next().is_none().then_some(first)
    }
    pub fn attempt_ticket(&self,a:Attempt)->Option<PurchaseId>{
        let id=*self.by_attempt.get(&a.id)?;
        (self.ticket(id)?.attempt==Some(a)).then_some(id)
    }
    /// Host has separately checked Council exact substitute, price ceiling,
    /// current scope, producer/region, native eligibility and line idleness.
    /// External native work is an independently allocated *prospective*
    /// contribution, not stock or a fabricated AP029 approval.
    pub fn propose(&mut self,now:Tick,mandates:&Mandates<K>,d:DemandRef,usable:&BTreeSet<ActorId>,
        key:K,quote:Quote<P,L>,scoped:bool,external_pending:u32,budget:&mut Budget)
        ->Result<PurchaseId,Error>{
        if self.line_pending(quote.line)
            ||self.tickets.values().any(|t|t.attempt.is_none()&&t.proposed_at==now&&t.quote.product==quote.product){
            return Err(Error::AlreadyReserved);
        }
        if self.book.progress(now,mandates,d,usable)?.procurement_gap()<=external_pending {
            return Err(Error::NotNeeded);
        }
        let id=self.book.propose_purchase(now,mandates,d,usable,key,quote.cost,scoped,budget)?;
        self.tickets.insert(id,Ticket{id,quote,proposed_at:now,attempt:None,
            product_actor:None,executed_at:None});
        self.by_line.insert(quote.line,id);
        Ok(id)
    }
    pub fn admit(&mut self,now:Tick,id:PurchaseId,attempt:Attempt)->Result<(),Error>{
        self.book.admit(now,id,attempt)?;
        self.tickets.get_mut(&id).expect("broker ticket").attempt=Some(attempt);
        self.by_attempt.insert(attempt.id,id);
        Ok(())
    }
    pub fn refuse_proposal(&mut self,now:Tick,id:PurchaseId)->Result<(),Error>{
        self.finish(now,id,None,PurchaseOutcome::ProposalRefused)
    }
    pub fn execute(&mut self,now:Tick,attempt:Attempt,effect:Effect)->Result<PurchaseId,Error>{
        let id=self.attempt_ticket(attempt).ok_or(Error::WrongReceipt)?;
        match effect{
            Effect::Refused=>self.finish(now,id,Some(attempt),PurchaseOutcome::NativeRefused)?,
            Effect::Applied(actor)=>{
                self.book.executed(now,id,attempt)?;
                let exact=actor.filter(|a|!self.by_actor.contains_key(a));
                if let Some(a)=exact{
                    let ticket=self.tickets.get_mut(&id).expect("broker ticket");
                    ticket.product_actor=Some(a);ticket.executed_at=Some(now);
                    self.by_actor.insert(a,id);
                }else{
                    // Native command may have worked but correspondence was
                    // not proven. Never attribute the next same-type object.
                    self.finish(now,id,Some(attempt),PurchaseOutcome::Unconfirmed)?;
                }
            }
        }
        Ok(id)
    }
    fn finish(&mut self,now:Tick,id:PurchaseId,attempt:Option<Attempt>,outcome:PurchaseOutcome)
        ->Result<(),Error>{
        let t=self.ticket(id).ok_or(Error::UnknownPurchase)?;
        self.book.finish(now,id,attempt,outcome)?;
        self.tickets.remove(&id);
        if self.by_line.get(&t.quote.line)==Some(&id){self.by_line.remove(&t.quote.line);}
        if let Some(a)=t.attempt{self.by_attempt.remove(&a.id);}
        if let Some(actor)=t.product_actor{self.by_actor.remove(&actor);}
        Ok(())
    }
    /// No timers can convert a queue into a successful product. Absent exact
    /// evidence may close the transaction as Unconfirmed, not as a refund.
    pub fn observe_delivery(&mut self,now:Tick,id:PurchaseId,actor:ActorId,delivery:Delivery)
        ->Result<bool,Error>{
        let t=self.ticket(id).ok_or(Error::UnknownPurchase)?;
        if t.product_actor!=Some(actor)||t.executed_at.is_none(){return Err(Error::WrongReceipt);}
        match delivery{
            Delivery::Held=>Ok(false),
            Delivery::Present=>{
                self.finish(now,id,t.attempt,PurchaseOutcome::Delivered(actor))?;Ok(true)
            }
            Delivery::Unknown=>{
                self.finish(now,id,t.attempt,PurchaseOutcome::Unconfirmed)?;Ok(true)
            }
        }
    }
    /// Missing callbacks (e.g. authority changed after admission) cannot
    /// reserve an imaginary line forever. A bound held product has no age
    /// expiry while the native holder still proves that it exists.
    pub fn expire_receipts(&mut self,now:Tick,proposal_window:Tick,admission_window:Tick){
        let ids:Vec<_>=self.tickets.values().filter_map(|t|{
            let age=now.saturating_sub(t.proposed_at);
            let p=self.book.purchase(t.id)?;
            match p.state{
                PurchaseState::Proposed if age>=proposal_window=>Some((t.id,None)),
                PurchaseState::Admitted(a) if age>=admission_window=>Some((t.id,Some(a))),
                _=>None,
            }
        }).collect();
        for (id,attempt) in ids{let _=self.finish(now,id,attempt,PurchaseOutcome::Unconfirmed);}
    }
    /// Receipt and original cost identity survive a decision revision. The
    /// caller must qualify the exact product for the successor region/key.
    pub fn transfer(&mut self,now:Tick,mandates:&Mandates<K>,id:PurchaseId,to:DemandRef,
        usable:&BTreeSet<ActorId>,scope:bool)->Result<(),Error>{
        self.book.transfer(now,mandates,id,to,usable,scope)
    }
}

#[cfg(test)]
mod tests;
