//! Read-only DS-C5 terrain presentation values. No rules, assets or world.
use serde::{Deserialize, Serialize};

pub const MAX_GROUND_CELLS: usize = 1_048_576;
pub const MAX_GROUND_CHANGES: usize = 4096;
pub const MAX_GROUND_SIDE: u16 = 2048;

/// Compact stable wire/local row [rx, ry, tile, sub, variant, signed level byte].
/// The level byte is interpreted as i8 by the existing tactical projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundRow(pub u16, pub u16, pub u16, pub u8, pub u8, pub u8);

impl GroundRow {
    pub fn order(self) -> (u16, u16) { (self.1, self.0) }
}

/// The immutable, source-derived, local terrain template is never transmitted
/// with actor pictures. Its semantic identity deliberately excludes cosmetic
/// process-local TMP variant selection; changed rows carry exact live variant.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroundBase {
    pub version: u32,
    pub width: u16,
    pub height: u16,
    pub signature: String,
    pub rows: Vec<GroundRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundPatch {
    pub version: u32,
    pub base_signature: String,
    pub rows: Vec<GroundRow>,
    pub omitted: u32,
}

pub fn valid_signature(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn valid_dimensions(width: u16, height: u16) -> bool {
    (1..=MAX_GROUND_SIDE).contains(&width) && (1..=MAX_GROUND_SIDE).contains(&height)
}

fn valid_rows(rows: &[GroundRow], width: u16, height: u16, cap: usize) -> bool {
    rows.len() <= cap && rows.iter().all(|r| r.0 < width && r.1 < height)
        && rows.windows(2).all(|w| w[0].order() < w[1].order())
}

pub fn base_signature(width: u16, height: u16, rows: &[GroundRow]) -> String {
    // Domain separates this identity from all gameplay/checkpoint hashes.
    let mut bytes = Vec::with_capacity(16 + rows.len() * 8);
    bytes.extend_from_slice(b"VDGround1");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    for &GroundRow(x,y,tile,sub,_,level) in rows {
        bytes.extend_from_slice(&x.to_be_bytes());
        bytes.extend_from_slice(&y.to_be_bytes());
        bytes.extend_from_slice(&tile.to_be_bytes());
        bytes.extend_from_slice(&[sub,level]);
    }
    crate::util::sha256::sha256_hex(&bytes)
}

impl GroundBase {
    pub fn valid(&self) -> bool {
        self.version == 1 && valid_dimensions(self.width,self.height)
            && !self.rows.is_empty()
            && valid_rows(&self.rows,self.width,self.height,MAX_GROUND_CELLS)
            && self.signature == base_signature(self.width,self.height,&self.rows)
    }

    /// Entire replacement set, relative to base (never relative to prior
    /// packet). Empty replaces the previous patch and restores base tiles.
    pub fn apply(&self, patch: &GroundPatch) -> Option<Vec<GroundRow>> {
        if patch.omitted != 0 || patch.base_signature != self.signature
            || !patch.valid_for(self.width,self.height) { return None; }
        let mut merged = self.rows.clone();
        for &row in &patch.rows {
            let idx = merged.binary_search_by_key(&row.order(),|old| old.order()).ok()?;
            merged[idx] = row;
        }
        Some(merged)
    }
}

impl GroundPatch {
    pub fn valid_for(&self,width:u16,height:u16) -> bool {
        self.version == 1 && valid_dimensions(width,height) && valid_signature(&self.base_signature)
            && valid_rows(&self.rows,width,height,MAX_GROUND_CHANGES)
            && self.rows.len() as u64 + u64::from(self.omitted) <= u64::from(width)*u64::from(height)
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    #[test]
    fn complete_ground_replacements_restore_base_and_refuse_unknown_cells() {
        let rows=vec![GroundRow(0,0,1,0,0,0),GroundRow(1,0,2,0,0,0)];
        let base=GroundBase {version:1,width:2,height:2,signature:base_signature(2,2,&rows),rows:rows.clone()};
        assert!(base.valid());
        let mut p=GroundPatch {version:1,base_signature:base.signature.clone(),
            rows:vec![GroundRow(1,0,8,1,2,1)],omitted:0};
        assert_eq!(base.apply(&p).unwrap()[1],p.rows[0]);
        p.rows.clear();
        assert_eq!(base.apply(&p).unwrap(),rows);
        p.rows.push(GroundRow(1,1,3,0,0,0));
        assert!(base.apply(&p).is_none());
        p.rows.clear(); p.omitted=1;
        assert!(base.apply(&p).is_none());
    }
}
