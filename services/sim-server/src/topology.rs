// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Federation-only logical isometric lattice. No native coordinate widening.
//! A region is a square Size=0,0,n,n map; logical extent is 2*n on each axis.
//! Region rectangles are half-open; native diamond padding is not playable.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    cols: u32,
    rows: u32,
    size: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldCell {
    pub u: u32,
    pub v: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalCell {
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub u: u32,
    pub v: u32,
    pub width: u32,
    pub height: u32,
}

impl Viewport {
    /// Half-open clipping. Checked endpoints also reject malformed input.
    pub fn intersection(self, other: Self) -> Option<Self> {
        let u = self.u.max(other.u);
        let v = self.v.max(other.v);
        let end_u = self.u.checked_add(self.width)?.min(other.u.checked_add(other.width)?);
        let end_v = self.v.checked_add(self.height)?.min(other.v.checked_add(other.height)?);
        if end_u <= u || end_v <= v { return None; }
        Some(Self { u, v, width: end_u-u, height: end_v-v })
    }


    pub fn contains(self, cell: WorldCell) -> bool {
        cell.u.checked_sub(self.u).is_some_and(|d| d < self.width)
            && cell.v.checked_sub(self.v).is_some_and(|d| d < self.height)
    }
}

impl Grid {
    pub fn new(cols: u32, rows: u32, size: u32) -> Result<Self, String> {
        if cols == 0 || rows == 0 || cols.checked_mul(rows).is_none_or(|n| n > 32)
            || !(16..=500).contains(&size)
        {
            return Err("grid requires 1..=32 regions and square native Size 16..=500".into());
        }
        Ok(Self { cols, rows, size })
    }

    pub fn size(self) -> u32 { self.size }
    pub fn pitch(self) -> u32 { 2 * self.size }
    pub fn count(self) -> usize { (self.cols * self.rows) as usize }
    pub fn world(self) -> Viewport {
        Viewport { u: 0, v: 0, width: self.cols * self.pitch(), height: self.rows * self.pitch() }
    }

    pub fn tile(self, region: usize) -> Option<Viewport> {
        if region >= self.count() { return None; }
        let n = region as u32;
        Some(Viewport {
            u: n % self.cols * self.pitch(), v: n / self.cols * self.pitch(),
            width: self.pitch(), height: self.pitch(),
        })
    }

    /// Half-open rectangular routing, even when a point is padding.
    pub fn region_at(self, cell: WorldCell) -> Option<usize> {
        if !self.world().contains(cell) { return None; }
        Some((cell.v / self.pitch() * self.cols + cell.u / self.pitch()) as usize)
    }

    /// Convert a native cell to its global projected lattice. The allocation
    /// diamond excludes |x-y| >= n and x+y <= n or > 3*n. This is NOT a
    /// traversal/terrain/LocalSize test.
    pub fn project(self, region: usize, cell: LocalCell) -> Option<WorldCell> {
        let tile = self.tile(region)?;
        let n = self.size as i32;
        let x = i32::from(cell.x);
        let y = i32::from(cell.y);
        if !(1..2*n).contains(&x) || !(1..2*n).contains(&y)
            || (x-y).abs() >= n || x+y <= n || x+y > 3*n
        {
            return None;
        }
        Some(WorldCell { u: tile.u + (x-y+n) as u32, v: tile.v + (x+y-n-1) as u32 })
    }

    /// Transform a signed native lepton coordinate between region origins.
    /// Preserve subcell offsets, height and distances exactly. This is only
    /// coordinate translation, not placement or an assertion that the
    /// impact is inside the destination's playable diamond.
    pub fn translate_leptons(self,from:usize,to:usize,[x,y,z]:[i32;3])->Option<[i32;3]>{
        let a=self.tile(from)?;let b=self.tile(to)?;
        let du=i64::from(a.u)-i64::from(b.u);
        let dv=i64::from(a.v)-i64::from(b.v);
        Some([i32::try_from(i64::from(x)+128*(du+dv)).ok()?,
            i32::try_from(i64::from(y)+128*(dv-du)).ok()?,z])
    }

    /// Reject lattice holes and native padding, never round into another cell.
    pub fn unproject(self, cell: WorldCell) -> Option<(usize, LocalCell)> {
        let region = self.region_at(cell)?;
        let tile = self.tile(region)?;
        let u = cell.u - tile.u;
        let v = cell.v - tile.v;
        if (u+v) % 2 != 1 { return None; }
        let local = LocalCell {
            x: ((u+v+1)/2) as u16,
            y: ((v as i32-u as i32+2*self.size as i32+1)/2) as u16,
        };
        (self.project(region, local) == Some(cell)).then_some((region, local))
    }
}

/// Diagnostic snapshot only. Stable IDs are local to an instance; the pair
/// (region, stable_id) identifies a row. This is not an authenticated view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntityCell {
    pub stable_id: u64,
    pub cell: LocalCell,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_every_allocated_cell_in_four_tiles() {
        let grid = Grid::new(2, 2, 32).unwrap();
        for region in 0..4 {
            for x in 1..64 {
                for y in 1..64 {
                    let local = LocalCell { x, y };
                    if let Some(world) = grid.project(region, local) {
                        assert_eq!(grid.unproject(world), Some((region, local)));
                        assert_eq!(grid.region_at(world), Some(region));
                    }
                }
            }
        }
    }

    #[test]
    fn lepton_translation_preserves_subcell_height_and_round_trips(){
        let grid=Grid::new(2,2,32).unwrap();
        let p=[32*256+17,32*256+201,37];
        assert_eq!(grid.translate_leptons(0,1,p),Some([p[0]-8192,p[1]+8192,p[2]]));
        for a in 0..4{for b in 0..4{
            let q=grid.translate_leptons(a,b,p).unwrap();
            assert_eq!(grid.translate_leptons(b,a,q),Some(p));
            let cell=LocalCell{x:(p[0]/256) as u16,y:(p[1]/256) as u16};
            // If the translated point happens to be in the destination
            // allocation, both must refer to the same world position.
            if let(Ok(x),Ok(y))=(u16::try_from(q[0].div_euclid(256)),u16::try_from(q[1].div_euclid(256))){
                if let Some(world)=grid.project(b,LocalCell{x,y}){
                    assert_eq!(grid.project(a,cell),Some(world));
                }
            }
        }}
        assert!(grid.translate_leptons(4,0,p).is_none());
        assert!(grid.translate_leptons(1,0,[i32::MAX,0,0]).is_none());
    }

    #[test]
    fn exact_seam_routes_right_but_padding_is_not_a_cell() {
        let grid = Grid::new(2, 2, 32).unwrap();
        assert_eq!(grid.region_at(WorldCell { u: 63, v: 1 }), Some(0));
        assert_eq!(grid.region_at(WorldCell { u: 64, v: 1 }), Some(1));
        assert_eq!(grid.unproject(WorldCell { u: 64, v: 1 }), None);
        assert_eq!(grid.region_at(WorldCell { u: 128, v: 0 }), None);
    }

    #[test]
    fn invalid_dimensions_and_viewport_overflow() {
        assert!(Grid::new(u32::MAX, 2, 32).is_err());
        assert!(Grid::new(2, 2, 512).is_err());
        assert!(!Viewport { u: u32::MAX, v: 0, width: 2, height: 2 }
            .contains(WorldCell { u: 0, v: 0 }));
    }
}
