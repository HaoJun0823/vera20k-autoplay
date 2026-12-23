//! DS-C5 projection of actual TMP draw inputs; does not mutate the grid.
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::util::watch_terrain::{GroundBase, GroundPatch, GroundRow,
    MAX_GROUND_CELLS, MAX_GROUND_CHANGES, base_signature, valid_dimensions};
use std::collections::BTreeSet;

pub fn draw_row(grid:&ResolvedTerrainGrid,rx:u16,ry:u16)->Option<GroundRow> {
    let (tile,level)=grid.tactical_draw_tile(rx,ry)?;
    Some(GroundRow(rx,ry,tile.tile_id,tile.sub_tile,tile.variant,level))
}

/// Source-derived *template*, not a rendered PNG or frozen live simulation.
/// Both GUI map helper and server use the same extractor.
pub fn capture_ground_base(grid:&ResolvedTerrainGrid)->Option<GroundBase> {
    let (width,height)=(grid.width(),grid.height());
    if !valid_dimensions(width,height) { return None; }
    let mut rows=Vec::new();
    for ((rx,ry),_) in grid.surface_cells() {
        if rows.len()>=MAX_GROUND_CELLS { return None; }
        rows.push(draw_row(grid,rx,ry)?);
    }
    rows.sort_unstable_by_key(|row| row.order());
    let base=GroundBase {version:1,width,height,signature:base_signature(width,height,&rows),rows};
    base.valid().then_some(base)
}

/// Never needs to scan all cells every tick. The authoritative saved terrain
/// replacement set covers runtime geometry writers; first publication and a
/// bounded periodic full comparison also pick up bootstrap/other differences.
pub struct GroundTracker {
    base:GroundBase,
    candidates:BTreeSet<(u16,u16)>, // (ry,rx), row-major
    last_writes:Option<u64>,
    last_audit:Option<u64>,
    cached:Option<GroundPatch>,
}
impl GroundTracker {
    pub fn new(base:GroundBase)->Self {
        Self {base,candidates:BTreeSet::new(),last_writes:None,last_audit:None,cached:None}
    }
    pub fn project(&mut self,live:&ResolvedTerrainGrid,tick:u64,
        recorded:impl Iterator<Item=(u16,u16)>)->Option<GroundPatch> {
        if (live.width(),live.height())!=(self.base.width,self.base.height) { return None; }
        let audit=self.last_audit.is_none_or(|last| tick.saturating_sub(last)>=450);
        let writes=live.cells_writes();
        if !audit && self.last_writes==Some(writes) { return self.cached.clone(); }
        if audit {
            self.candidates.clear();
            for &old in &self.base.rows {
                if draw_row(live,old.0,old.1)?!=old { self.candidates.insert(old.order()); }
            }
            self.last_audit=Some(tick);
        }
        self.candidates.extend(recorded.map(|(x,y)|(y,x)));
        let mut rows=Vec::new();
        let mut omitted=0u32;
        let mut keep=BTreeSet::new();
        for &(ry,rx) in &self.candidates {
            let index=self.base.rows.binary_search_by_key(&(ry,rx),|row|row.order()).ok()?;
            let row=draw_row(live,rx,ry)?;
            if row==self.base.rows[index] { continue; }
            keep.insert((ry,rx));
            if rows.len()<MAX_GROUND_CHANGES { rows.push(row); } else { omitted+=1; }
        }
        self.candidates=keep;
        self.last_writes=Some(writes);
        let patch=GroundPatch {version:1,base_signature:self.base.signature.clone(),rows,omitted};
        self.cached=Some(patch.clone());
        Some(patch)
    }
}

#[cfg(all(test,tests_map))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::test_clear_cell;
    #[test]
    fn native_levels_project_complete_changes_restore_and_audit() {
        let base_grid=ResolvedTerrainGrid::from_cells(2,1,vec![test_clear_cell(0,0),test_clear_cell(1,0)]);
        let base=capture_ground_base(&base_grid).unwrap();
        let mut live=base_grid.clone();
        let mut tracker=GroundTracker::new(base.clone());
        assert!(tracker.project(&live,0,std::iter::empty()).unwrap().rows.is_empty());
        live.cell_mut_for_test(1,0).unwrap().level=2;
        let changed=tracker.project(&live,1,[(1,0)].into_iter()).unwrap();
        assert_eq!(changed.rows.len(),1);
        assert_eq!(changed.rows[0].5,2);
        assert_eq!(base.apply(&changed).unwrap()[1].5,2);
        live.cell_mut_for_test(1,0).unwrap().level=base.rows[1].5;
        assert!(tracker.project(&live,2,[(1,0)].into_iter()).unwrap().rows.is_empty());
        // Even an unrecorded mutation is caught by the periodic full audit.
        live.cell_mut_for_test(0,0).unwrap().level=3;
        let audited=tracker.project(&live,450,std::iter::empty()).unwrap();
        assert_eq!(audited.rows.len(),1);
        assert_eq!(audited.rows[0].5,3);
    }
}
