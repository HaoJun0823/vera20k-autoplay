// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! A single stock map's native CellStruct/CoordStruct coordinate space.
//! Unlike topology::Grid (the old cropped local-map adapters), these cuts
//! NEVER translate an entity's location, destination, waypoint, or altitude.
//! Terrain playability and dynamic occupancy are separate authorities.

use vera20k_core::map::map_file::MapHeader;
use vera20k_core::sim::scenario_bootstrap::NativeStartBounds;
use vera20k_core::sim::world::native_namespace::WorldCoordinate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    pub x0: i32,
    pub y0: i32,
    /// Exclusive end coordinates.
    pub x1: i32,
    pub y1: i32,
}

impl CellRect {
    pub fn contains(self, x: i32, y: i32) -> bool {
        (self.x0..self.x1).contains(&x) && (self.y0..self.y1).contains(&y)
    }
    pub fn intersection(self, other: Self) -> Option<Self> {
        let result = Self { x0: self.x0.max(other.x0), y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1), y1: self.y1.min(other.y1) };
        (result.x0 < result.x1 && result.y0 < result.y1).then_some(result)
    }
}

/// Owner rectangles are immutable throughout a match. Scheduling multiple
/// rectangles on the same OS worker is independent of creation-lane identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldOwnership {
    bounds: CellRect,
    cols: u16,
    rows: u16,
}

impl WorldOwnership {
    pub fn from_map(header: &MapHeader, cols: u16, rows: u16) -> Result<Self, String> {
        let bounds = NativeStartBounds::from_map_header(header).ok_or("invalid native cell extent")?;
        Self::new(CellRect { x0: i32::from(bounds.min_rx), y0: i32::from(bounds.min_ry),
            x1: i32::from(bounds.max_rx()) + 1, y1: i32::from(bounds.max_ry()) + 1 }, cols, rows)
    }

    pub fn new(bounds: CellRect, cols: u16, rows: u16) -> Result<Self, String> {
        let w = i64::from(bounds.x1) - i64::from(bounds.x0);
        let h = i64::from(bounds.y1) - i64::from(bounds.y0);
        if cols == 0 || rows == 0 || u32::from(cols) * u32::from(rows) > 1024
            || w < i64::from(cols) || h < i64::from(rows)
            || bounds.x0 < 0 || bounds.y0 < 0 || bounds.x1 > i32::from(u16::MAX) + 1
            || bounds.y1 > i32::from(u16::MAX) + 1
        { return Err("invalid native world partition".into()); }
        Ok(Self { bounds, cols, rows })
    }

    pub fn bounds(self) -> CellRect { self.bounds }
    pub fn count(self) -> u16 { self.cols * self.rows }

    // floor cuts accommodate odd dimensions; inverse uses the same partition.
    fn cut(start: i32, end: i32, index: u16, count: u16) -> i32 {
        start + ((i64::from(end - start) * i64::from(index)) / i64::from(count)) as i32
    }
    pub fn tile(self, owner: u16) -> Option<CellRect> {
        if owner >= self.count() { return None; }
        let c = owner % self.cols;
        let r = owner / self.cols;
        Some(CellRect {
            x0: Self::cut(self.bounds.x0, self.bounds.x1, c, self.cols),
            x1: Self::cut(self.bounds.x0, self.bounds.x1, c + 1, self.cols),
            y0: Self::cut(self.bounds.y0, self.bounds.y1, r, self.rows),
            y1: Self::cut(self.bounds.y0, self.bounds.y1, r + 1, self.rows),
        })
    }

    pub fn cell_owner(self, x: i32, y: i32) -> Option<u16> {
        if !self.bounds.contains(x, y) { return None; }
        let inverse = |coord: i32, start: i32, end: i32, count: u16| {
            (((i64::from(coord - start) + 1) * i64::from(count) - 1)
                / i64::from(end - start)) as u16
        };
        let c = inverse(x, self.bounds.x0, self.bounds.x1, self.cols);
        let r = inverse(y, self.bounds.y0, self.bounds.y1, self.rows);
        Some(r * self.cols + c)
    }

    /// World leptons, not projected viewport pixels. Height remains unchanged;
    /// owners do not depend on bridge level, altitude or facing. Floor division
    /// rejects negative positions rather than truncating them into map cell 0.
    pub fn coord_owner(self, p: WorldCoordinate) -> Option<u16> {
        self.cell_owner(p.x.div_euclid(256), p.y.div_euclid(256))
    }

    /// Multi-owner footprint coverage; does not assert that a cell is
    /// buildable or that a footprint fits. Return deterministic owner order,
    /// reject any out-of-world cell instead of silently clipping it.
    pub fn footprint(self, rect: CellRect) -> Result<Vec<(u16, CellRect)>, String> {
        if rect.x0 >= rect.x1 || rect.y0 >= rect.y1
            || !self.bounds.contains(rect.x0, rect.y0)
            || !self.bounds.contains(rect.x1 - 1, rect.y1 - 1)
        { return Err("footprint outside native world bounds".into()); }
        let first = self.cell_owner(rect.x0, rect.y0).ok_or("missing footprint start")?;
        let last = self.cell_owner(rect.x1 - 1, rect.y1 - 1).ok_or("missing footprint end")?;
        let mut result = Vec::new();
        for row in first / self.cols..=last / self.cols {
            for col in first % self.cols..=last % self.cols {
                let owner = row * self.cols + col;
                let overlap = self.tile(owner).and_then(|tile| tile.intersection(rect))
                    .ok_or("inconsistent world cut")?;
                result.push((owner, overlap));
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn odd_native_bounds_partition_without_gaps_or_overlaps() {
        let layout = WorldOwnership::new(CellRect { x0: 1, y0: 1, x1: 18, y1: 12 }, 3, 2).unwrap();
        for y in 1..12 { for x in 1..18 {
            let actual = layout.cell_owner(x,y).unwrap();
            let expected: Vec<_> = (0..layout.count()).filter(|&i| layout.tile(i).unwrap().contains(x,y)).collect();
            assert_eq!(expected, [actual]);
        }}
        assert_eq!(layout.cell_owner(18, 3), None);
        assert_eq!(layout.coord_owner(WorldCoordinate { x: -1, y: 256, z: 0 }), None);
        let cut = layout.tile(0).unwrap().x1 * 256;
        assert_eq!(layout.coord_owner(WorldCoordinate { x:cut-1,y:256,z:123 }),Some(0));
        assert_eq!(layout.coord_owner(WorldCoordinate { x:cut,y:256,z:-999 }),Some(1));
    }
    #[test]
    fn corner_footprint_has_four_authorities_and_no_clipping() {
        let layout = WorldOwnership::new(CellRect { x0: 1,y0:1,x1:17,y1:17 },2,2).unwrap();
        let parts = layout.footprint(CellRect { x0:8,y0:8,x1:10,y1:10 }).unwrap();
        assert_eq!(parts.iter().map(|p|p.0).collect::<Vec<_>>(), vec![0,1,2,3]);
        assert_eq!(parts.iter().map(|p|(p.1.x1-p.1.x0)*(p.1.y1-p.1.y0)).sum::<i32>(),4);
        assert!(layout.footprint(CellRect{x0:0,y0:1,x1:2,y1:2}).is_err());
    }
}
