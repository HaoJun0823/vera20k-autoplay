//! L0 conditional prerequisites. A native "CanBuild::No" does not prove a
//! missing facility: tech exclusions, producer scope, caps and power are
//! distinct. The host projects only rule-supported prerequisite alternatives.
use std::collections::BTreeSet;
use crate::knowledge::{Coverage, QueryBudget};
use crate::Tick;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition { Met, Missing, Unknown }

/// One OR group. `providers` lists examples that the rules say could satisfy
/// this clause, never evidence they are buildable or available now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clause<K> {
    pub observed: Condition,
    pub providers: Vec<K>,
    /// False if not every provider could be projected (e.g. unsupported rule
    /// member or missing type registry entry).
    pub providers_complete: bool,
}

/// One AND list. A product can have several alternative lists (OR).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch<K> {
    pub clauses: Vec<Clause<K>>,
}
impl<K> Branch<K> {
    pub fn condition(&self) -> Condition {
        if self.clauses.iter().any(|c|c.observed==Condition::Missing) { Condition::Missing }
        else if self.clauses.iter().any(|c|c.observed==Condition::Unknown) { Condition::Unknown }
        else { Condition::Met }
    }
}

/// A projection of the ordinary prerequisite lists, independent of override,
/// stolen/reverse-engineered tech, limits and native producer admission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report<K> {
    pub branches: Vec<Branch<K>>,
}
impl<K> Report<K> {
    pub fn condition(&self) -> Condition {
        if self.branches.iter().any(|b|b.condition()==Condition::Met) { Condition::Met }
        else if self.branches.is_empty() || self.branches.iter().any(|b|b.condition()==Condition::Unknown) {
            Condition::Unknown
        } else { Condition::Missing }
    }
    pub fn providers_complete(&self) -> bool {
        !self.branches.is_empty() && self.branches.iter().all(|b|b.clauses.iter().all(|c|c.providers_complete))
    }
}

impl<K: Copy+Ord> Report<K> {
    /// Return only individually explained, currently unmet OR branches.
    /// An unknown *other* branch, or an unenumerated provider in a known
    /// missing clause, is not evidence against a concrete known provider.
    /// A satisfied branch needs no acquisition and a branch containing an
    /// unknown current condition must not authorize a prerequisite.
    pub fn witnessed_missing_branches(&self)->Vec<Vec<Vec<K>>>{
        if self.branches.iter().any(|b|b.condition()==Condition::Met){
            return Vec::new();
        }
        let mut valid=Vec::new();
        for branch in &self.branches{
            let mut missing=Vec::new();
            let mut explained=true;
            for clause in &branch.clauses{
                match clause.observed{
                    Condition::Met=>{},
                    Condition::Missing if !clause.providers.is_empty()=>{
                        let mut providers=clause.providers.clone();
                        providers.sort_unstable();providers.dedup();
                        missing.push(providers);
                    },
                    _=>{explained=false;break;}
                }
            }
            if explained&&!missing.is_empty(){
                missing.sort();missing.dedup();
                valid.push(missing);
            }
        }
        valid.sort();valid.dedup();
        valid
    }
}

/// Legacy direct-conjunction helper, moved from the native technology gate.
/// No interpretation of OR groups and no new acquisition authority.
pub fn single_missing<K: Copy + Eq>(
    entries: impl IntoIterator<Item=Option<K>>, mut owned: impl FnMut(K)->Option<bool>,
) -> Option<K> {
    let mut missing=None;
    for entry in entries {
        let key=entry?;
        if !owned(key)? {
            if missing.is_some_and(|old|old!=key) { return None; }
            missing=Some(key);
        }
    }
    missing
}

/// Legacy fully projected conjunction: each clause has at least one supplied
/// alternative, and all clauses must be met. Used without changing old policy.
pub fn all_clauses<K, C: IntoIterator<Item=K>>(
    clauses: impl IntoIterator<Item=C>, mut supplied: impl FnMut(K)->bool,
) -> bool {
    clauses.into_iter().all(|clause|clause.into_iter().any(&mut supplied))
}

/// A single acquisition quote. One branch is AND of clauses (OR candidates);
/// a list of branches is OR. Empty branch means no unmet prerequisites;
/// zero branches means that no modeled acquisition is available.
/// No automatic producer, power or build-limit inference: the adapter must
/// include additional conditions or return Unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe<K> {
    pub alternatives: Vec<Vec<Vec<K>>>,
    pub price: u64,
    pub serial_ticks: Tick,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Acquisition<K> {
    Present,
    Modeled(Recipe<K>),
    Impossible,
    Unknown,
}

/// A serial, deduplicated set of steps in dependency order. Costs/time are
/// from quotes supplied by L0 caller; not placement, admission or ETA proof.
/// Quantities >1 and line parallelization are intentionally outside this
/// existence/prerequisite model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route<K> {
    pub steps: Vec<K>,
    pub quoted_cost: u64,
    pub serial_ticks: Tick,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search<K> {
    pub routes: Vec<Route<K>>,
    pub coverage: Coverage,
    pub cycles: usize,
    pub unknown: usize,
    pub impossible: usize,
}

impl<K: Copy+Ord> Search<K>{
    /// Coverage describes enumeration of ALL possible routes, not the
    /// validity of an individual finished route. Keep complete witnessed
    /// paths even when a different branch is unknown or the search stops.
    /// A caller must still revalidate the first actual native purchase.
    pub fn affordable_witnesses(&self,goal:K,funds:u64,window:Option<Tick>)
        ->impl Iterator<Item=&Route<K>>{
        self.routes.iter().filter(move |route|route.steps.len()>1
            &&route.steps.last()==Some(&goal)&&route.quoted_cost<=funds
            &&window.is_none_or(|w|route.serial_ticks<w))
    }
}

#[derive(Debug, Clone)]
enum Work<K> {
    Acquire(K),
    Choose(Vec<K>),
    Finish(K, u64, Tick),
}
#[derive(Debug, Clone)]
struct State<K> {
    todo: Vec<Work<K>>,
    visiting: BTreeSet<K>,
    completed: BTreeSet<K>,
    route: Route<K>,
}

/// Bounded local expansion of known acquisition alternatives. Search states
/// are explicit, rather than recursively walking host rules or allocating
/// threads. Results are conditional, sorted for reproducibility, not L1's
/// strategy ranking. If any branch is truncated, coverage cannot be Complete.
/// Budgets limit attempted expansion and branch cloning; the callback must
/// itself be an independently bounded read/quote. Repeated lookups concern
/// only the caller's one observation epoch.
pub fn routes<K: Copy + Ord>(
    goals: &[K], budget: &mut QueryBudget, max_routes: usize,
    mut quote: impl FnMut(K)->Acquisition<K>,
) -> Search<K> {
    const MAX_FRONTIER:usize=64;
    const MAX_WORK:usize=128;
    const MAX_RESULTS:usize=32;
    let mut result=Search {routes:Vec::new(),coverage:Coverage::Complete,cycles:0,unknown:0,impossible:0};
    let limit=max_routes.min(MAX_RESULTS);
    if limit==0 || goals.len()>MAX_WORK || !budget.take(goals.len()) {
        result.coverage=Coverage::BudgetExhausted;
        return result;
    }
    let start=State {
        todo:goals.iter().rev().copied().map(Work::Acquire).collect(),
        visiting:BTreeSet::new(),completed:BTreeSet::new(),
        route:Route{steps:Vec::new(),quoted_cost:0,serial_ticks:0},
    };
    let mut frontier=vec![start];
    let mut limited=false;
    while let Some(mut state)=frontier.pop() {
        if !budget.take(1) { limited=true;break; }
        if state.todo.len()>MAX_WORK || state.visiting.len()>MAX_WORK || state.completed.len()>MAX_WORK {
            limited=true;continue;
        }
        let Some(work)=state.todo.pop() else {
            if !result.routes.contains(&state.route) { result.routes.push(state.route); }
            if result.routes.len()>=limit && !frontier.is_empty() { limited=true;break; }
            continue;
        };
        match work {
            Work::Acquire(key) => {
                if state.completed.contains(&key) { frontier.push(state);continue; }
                if state.visiting.contains(&key) {
                    result.cycles=result.cycles.saturating_add(1);continue;
                }
                match quote(key) {
                    Acquisition::Present => { state.completed.insert(key);frontier.push(state); }
                    Acquisition::Unknown => { result.unknown=result.unknown.saturating_add(1); }
                    Acquisition::Impossible => { result.impossible=result.impossible.saturating_add(1); }
                    Acquisition::Modeled(recipe) => {
                        if recipe.alternatives.is_empty() {
                            result.impossible=result.impossible.saturating_add(1);continue;
                        }
                        state.visiting.insert(key);
                        // Only admit branches when bounded. Charge every
                        // visited clause and provider before cloning it.
                        for branch in recipe.alternatives {
                            if frontier.len()>=MAX_FRONTIER || !budget.take(1) {limited=true;break;}
                            let work=branch.iter().fold(branch.len().saturating_add(1),|n,c|n.saturating_add(c.len()));
                            if work>MAX_WORK || state.todo.len().saturating_add(branch.len().saturating_add(1))>MAX_WORK || !budget.take(work) {
                                limited=true;continue;
                            }
                            let mut next=state.clone();
                            next.todo.push(Work::Finish(key,recipe.price,recipe.serial_ticks));
                            for mut clause in branch.into_iter().rev() {
                                clause.sort_unstable();
                                clause.dedup();
                                next.todo.push(Work::Choose(clause));
                            }
                            frontier.push(next);
                        }
                    }
                }
            }
            Work::Choose(keys) => {
                if keys.is_empty() { result.impossible=result.impossible.saturating_add(1); }
                for key in keys.into_iter().rev() {
                    if frontier.len()>=MAX_FRONTIER || !budget.take(1) {limited=true;break;}
                    let mut next=state.clone();
                    next.todo.push(Work::Acquire(key));
                    frontier.push(next);
                }
            }
            Work::Finish(key,price,time) => {
                let Some(cost)=state.route.quoted_cost.checked_add(price) else {
                    result.unknown=result.unknown.saturating_add(1);continue;
                };
                let Some(ticks)=state.route.serial_ticks.checked_add(time) else {
                    result.unknown=result.unknown.saturating_add(1);continue;
                };
                state.visiting.remove(&key);
                state.completed.insert(key);
                state.route.steps.push(key);
                state.route.quoted_cost=cost;
                state.route.serial_ticks=ticks;
                frontier.push(state);
            }
        }
    }
    result.routes.sort_by(|a,b|(a.quoted_cost,a.serial_ticks,&a.steps).cmp(&(b.quoted_cost,b.serial_ticks,&b.steps)));
    result.coverage=if limited { Coverage::BudgetExhausted }
        else if result.unknown>0 { if result.routes.is_empty(){Coverage::Unknown}else{Coverage::Partial} }
        else { Coverage::Complete };
    result
}
