//! G04: visible mineral evidence from the native overlay/type resolver.
//! No growth simulation, hidden scheduler reads, harvesting authority or
//! resource allocation. Authored rates are not actual regrowth receipts.
use super::{Answer,Coverage,Evidence,Query,ToolId};
use crate::rules::ruleset::RuleSet;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct MineralTypeFacts {
    pub type_index:u8,
    pub credits_per_bale:i32,
    pub growth_timer_input:i32,
    pub growth_percentage_bits:u64,
    pub spread_timer_input:i32,
    pub spread_percentage_bits:u64,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct MineralFact {
    pub overlay:u16,
    pub stage:u8,
    pub observed_at:u64,
    /// Unresolved mapping is not a zero-value resource.
    pub mineral:Option<MineralTypeFacts>,
}
impl MineralFact {
    /// Ordinary Reduce_Tiberium removes stage bales; the stage-zero overlay
    /// clears without a bale. Native Get_Tiberium_Value instead uses stage+1.
    pub fn bales(self)->u32 {u32::from(self.stage)}
    /// Nominal extractable value with no further growth, before actual
    /// harvesting, delivery, storage or purifier effects.
    pub fn gross_credits(self)->Option<i64>{
        Some(i64::from(self.mineral?.credits_per_bale)*i64::from(self.bales()))
    }
    /// The native cell-value expression, including its signed wrapping.
    /// Not a count of removable bales or a promised wallet increase.
    pub fn native_cell_value(self)->Option<i32>{
        Some(self.mineral?.credits_per_bale.wrapping_mul(i32::from(self.stage)+1))
    }
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum MineralCell { Empty, Resource(MineralFact) }

fn resolve(rules:&RuleSet,overlay:Option<u16>,stage:u8,now:u64)
    ->(Coverage,Option<MineralCell>){
    let Some(overlay)=overlay else{return (Coverage::Complete,Some(MineralCell::Empty));};
    let registry=rules.overlay_registry();
    let Some(flags)=registry.flags(overlay) else{return (Coverage::Unknown,None);};
    if !flags.tiberium{return (Coverage::Complete,Some(MineralCell::Empty));}
    let mineral=registry.tiberium_type_for_overlay(&rules.tiberium_types,overlay)
        .ok().flatten().and_then(|id|rules.tiberium_types.get(id)).map(|ty|
            MineralTypeFacts{type_index:ty.id.0,credits_per_bale:ty.value,
                growth_timer_input:ty.growth,growth_percentage_bits:ty.growth_percentage_bits,
                spread_timer_input:ty.spread,spread_percentage_bits:ty.spread_percentage_bits});
    let coverage=if mineral.is_some(){Coverage::Complete}else{Coverage::Partial};
    (coverage,Some(MineralCell::Resource(MineralFact{overlay,stage,observed_at:now,mineral})))
}

impl Query<'_, '_> {
    pub fn mineral_cell(&mut self,cell:(u16,u16))->Answer<MineralCell>{
        // Native mapping scans at most the processed resource class count.
        // Charge before lookup even if the current observation has no cell.
        let work=2usize.saturating_add(self.rules.tiberium_types.len());
        if !self.budget.take(work){
            return self.answer(ToolId::MineralCell,Evidence::CurrentObservation,
                Coverage::BudgetExhausted,None);
        }
        let Some((overlay,stage))=self.obs.l0_visible_overlay(cell) else{
            return self.answer(ToolId::MineralCell,Evidence::CurrentObservation,
                Coverage::Unknown,None);
        };
        let (coverage,value)=resolve(self.rules,overlay,stage,self.obs.tick());
        self.answer(ToolId::MineralCell,Evidence::CurrentObservation,coverage,value)
    }
}

#[cfg(all(test,tests_sim_c_g))]
mod tests{
    use super::*;
    use crate::sim::control::{knowledge_query::QueryBudget,observation::Observation};

    #[test]
    fn skylyn_economy_mineral_stock_distinguishes_stage_value_and_unknown(){
        let kind=MineralTypeFacts{type_index:3,credits_per_bale:40,growth_timer_input:2200,
            growth_percentage_bits:0.2f64.to_bits(),spread_timer_input:5000,
            spread_percentage_bits:0.1f64.to_bits()};
        let base=MineralFact{overlay:5,stage:0,observed_at:7,mineral:Some(kind)};
        assert_eq!(base.bales(),0);
        assert_eq!(base.gross_credits(),Some(0));
        assert_eq!(base.native_cell_value(),Some(40));
        assert_eq!(MineralFact{stage:11,..base}.gross_credits(),Some(440));
        assert_eq!(MineralFact{stage:11,..base}.native_cell_value(),Some(480));
        assert_eq!(MineralFact{mineral:None,..base}.gross_credits(),None);
        assert_eq!(MineralFact{mineral:Some(MineralTypeFacts{credits_per_bale:0,..kind}),..base}
            .gross_credits(),Some(0));
    }

    #[test]
    fn skylyn_economy_mineral_query_budget_visibility_and_registry(){
        // The native Image=1/2 bindings are physical overlay slots, not names.
        let mut ini=String::from("[Tiberiums]\n0=MODROCK\n1=MODGEM\n[MODROCK]\nImage=1\nValue=17\nGrowth=2200\nGrowthPercentage=.06\n[MODGEM]\nImage=2\nValue=63\nGrowth=10000\nGrowthPercentage=0\n[OverlayTypes]\n");
        for i in 0..148 {ini.push_str(&format!("{i}=OREMOD{i}\n"));}
        for i in [27,102] {ini.push_str(&format!("[OREMOD{i}]\nTiberium=yes\nLand=Tiberium\n"));}
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&ini))
            .expect("mineral fixture");
        let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,0xA440);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        for (x,overlay,stage) in [(10,102,0),(11,27,3),(12,102,3)]{
            let row=sim.overlay_cell_mut_for_test(x,10);
            row.overlay_id=Some(overlay);
            row.overlay_data=stage;
        }
        // True fog rather than an invalid coordinate alone.
        sim.fog=crate::sim::vision::FogState::new(32,32);
        for x in 10..=13 {if x!=12{sim.fog.mark_visible_for_owner(owner,x,10);}}
        let obs=Observation::new(&sim,owner);
        let before=sim.state_hash();
        let mut empty=Query::new(&obs,&rules,QueryBudget::new(0));
        assert_eq!(empty.mineral_cell((10,10)).coverage,Coverage::BudgetExhausted);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(4*(2+rules.tiberium_types.len())));
        let Some(MineralCell::Resource(rock))=q.mineral_cell((10,10)).value else{panic!("rock");};
        let Some(MineralCell::Resource(gem))=q.mineral_cell((11,10)).value else{panic!("gem");};
        assert_eq!(rock.mineral.unwrap().credits_per_bale,17);
        assert_eq!(rock.mineral.unwrap().growth_timer_input,2200);
        assert_eq!(rock.gross_credits(),Some(0));
        assert_eq!(gem.mineral.unwrap().credits_per_bale,63);
        assert_eq!(gem.gross_credits(),Some(189));
        let hidden=q.mineral_cell((12,10));
        assert_eq!(hidden.coverage,Coverage::Unknown);
        assert!(hidden.value.is_none());
        assert_eq!(q.mineral_cell((13,10)).value,Some(MineralCell::Empty));
        assert_eq!(q.remaining(),0);
        assert_eq!(sim.state_hash(),before);
        assert_eq!(ToolId::MineralCell.stable_id(),"l0.host.mineral_cell");
    }
}
