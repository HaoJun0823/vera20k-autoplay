// SPDX-License-Identifier: GPL-3.0-only
//! Bounded surface extraction of the parsed VXL hull. Avoid the native
//! camera-space raster and emit only exposed faces. HVA transforms, remap
//! ramps and separate turret/barrel poses are not yet handled.

use super::Vertex;
use super::math::LEPTONS;
use crate::assets::{pal_file::Palette, vxl_file::VxlFile};
use std::collections::HashSet;

const MAX_LOCAL_VERTICES: usize = 120_000;
const MAX_LIMB_VOXELS: usize = 150_000;

#[derive(Clone, Copy)]
pub(super) struct LocalVertex {
    pos: [f32; 3],
    index: u8,
    shade: f32,
}

pub(super) fn surface(model: &VxlFile) -> Vec<LocalVertex> {
    let mut out = Vec::new();
    let units_per_cell = f64::from_bits(crate::util::lepton::MODEL_UNITS_PER_LEPTON_BITS) as f32 * LEPTONS;
    let min_z = model.limbs.iter().map(|l| l.bounds[2])
        .filter(|v| v.is_finite()).fold(f32::INFINITY, f32::min);
    for limb in &model.limbs {
        if limb.voxels.len() > MAX_LIMB_VOXELS { return Vec::new(); }
        let dims = [limb.size_x, limb.size_y, limb.size_z].map(f32::from);
        if dims.contains(&0.0) || !limb.bounds.iter().all(|v| v.is_finite() && v.abs() < 4096.0) {
            continue;
        }
        let step: [f32; 3] = std::array::from_fn(|i| (limb.bounds[i+3] - limb.bounds[i]) / dims[i]);
        if step.iter().any(|v| *v <= 0.0) { continue; }
        let solid: HashSet<[i16; 3]> = limb.voxels.iter().map(|v|
            [i16::from(v.x), i16::from(v.y), i16::from(v.z)]).collect();
        for voxel in &limb.voxels {
            let base = [i16::from(voxel.x), i16::from(voxel.y), i16::from(voxel.z)];
            for axis in 0..3 {
                for direction in [-1i16, 1] {
                    let mut next = base;
                    next[axis] += direction;
                    if solid.contains(&next) { continue; }
                    // Refuse oversize geometry rather than draw a truncated hull.
                    if out.len() + 6 > MAX_LOCAL_VERTICES { return Vec::new(); }
                    let mut corner = base.map(f32::from);
                    corner[axis] += if direction > 0 { 1.0 } else { 0.0 };
                    let a = (axis + 1) % 3;
                    let b = (axis + 2) % 3;
                    let mut corners = [corner; 4];
                    corners[1][a] += 1.0;
                    corners[2][a] += 1.0; corners[2][b] += 1.0;
                    corners[3][b] += 1.0;
                    let shade = if axis == 2 && direction > 0 { 1.0 }
                        else if axis == 2 { 0.5 } else if axis == 0 { 0.75 } else { 0.88 };
                    for i in [0, 1, 2, 0, 2, 3] {
                        let mut pos: [f32; 3] = std::array::from_fn(|j|
                            (limb.bounds[j] + corners[i][j] * step[j]) / units_per_cell);
                        pos[2] -= min_z / units_per_cell;
                        out.push(LocalVertex { pos, index: voxel.color_index, shade });
                    }
                }
            }
        }
    }
    out
}

pub(super) fn append_world(
    out: &mut Vec<Vertex>, model: &[LocalVertex], center: [f32; 3], yaw: f32, palette: Option<&Palette>,
) {
    let (sin, cos) = yaw.sin_cos();
    out.extend(model.iter().map(|v| {
        let [x, y, z] = v.pos;
        let color = palette.map_or([0.49, 0.54, 0.43], |p| {
            let c = p.color(v.index);
            [c.r, c.g, c.b].map(|v| f32::from(v) / 255.0)
        });
        Vertex {
            position: [center[0] + x * cos - y * sin, center[1] + x * sin + y * cos, center[2] + z],
            uv: [0.0; 2], color: color.map(|c| c * v.shade), mode: 0, palette: 0,
        }
    }));
}
