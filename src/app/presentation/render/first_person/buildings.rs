// SPDX-License-Identifier: GPL-3.0-only
//! A grounded, folded impostor for the original isometric building picture.
//! Nothing here changes the building's Foundation, height, collision or
//! gameplay. The source image is still always oriented toward the viewer.
//!
//! In the 60x30 projection, the ground silhouette's front edges slope down
//! by roughly half a pixel per horizontal pixel. Putting that V on one
//! vertical billboard leaves its side corners in midair. Undo the projected
//! height of those edges and give the two image wings shallow world depth.
//! A narrow band near the visible foot folds onto the ground. This is a
//! heuristic, not semantic extraction of all roof/foundation/wall pixels.

use super::{Vertex, math, quad};

const MAX_COLUMNS: usize = 16;
const MAX_PIXELS: usize = 2_000_000;
const PIXELS_PER_HEIGHT_CELL: f32 = 15.0 * 256.0 / 104.0;
const PIXELS_PER_DEPTH_CELL: f32 = 21.213_203;
const MAX_RECESS: f32 = 2.0;

#[derive(Clone, Copy, Debug)]
struct Column {
    u: f32,
    foot: f32,
}

#[derive(Debug)]
pub(super) struct Profile {
    pixels: [f32; 2],
    columns: Vec<Column>,
    peak: f32,
    fold: f32,
    bottom: f32,
}

impl Profile {
    /// Source pixels are the exact stored frame (not the SHP logical canvas).
    /// If indexed bytes are unavailable or an HD replacement has a different
    /// extent, the same bounded Foundation-based V is used without a mask.
    pub(super) fn new(pixels: [f32; 2], foundation: [f32; 2], indices: Option<&[u8]>) -> Self {
        let [width, height] = pixels;
        let (w, h) = (width as usize, height as usize);
        let indices = indices.filter(|data| {
            w.checked_mul(h).is_some_and(|n| n <= MAX_PIXELS && n == data.len())
                && w > 0 && h > 0
        });
        // In a rectangular isometric foundation the near corner is not
        // generally at the horizontal center of the stored picture.
        let [fw, fd] = foundation.map(|v| v.max(1.0));
        let mut peak = (fw / (fw + fd)) * width;
        let mut bottom = height;
        let mut envelope = Vec::new();
        if let Some(data) = indices {
            envelope = vec![None::<f32>; w];
            for (y, row) in data.chunks_exact(w).enumerate() {
                for (x, &index) in row.iter().enumerate() {
                    if index != 0 {
                        envelope[x] = Some((y + 1) as f32);
                    }
                }
            }
            if let Some(last) = envelope.iter().flatten().copied().reduce(f32::max) {
                bottom = last;
                // Average the small plateau around the near edge rather
                // than choosing a different corner on each ragged frame.
                let (sum, count) = envelope.iter().enumerate().fold((0.0, 0u32),
                    |(sum, count), (x, y)| {
                        if y.is_some_and(|y| y >= bottom - 2.0) {
                            (sum + x as f32 + 0.5, count + 1)
                        } else {
                            (sum, count)
                        }
                    });
                if count != 0 { peak = sum / count as f32; }
            }
        }
        // Limit correction on unusual tall overhangs and irregular mods.
        let relief = (15.0 * fw.max(fd)).min(height * 0.45).max(0.0);
        let tolerance = (relief * 0.18).clamp(3.0, 10.0);
        let foot_at = |x: f32| {
            let ideal = (bottom - ((x - peak).abs() * 0.5).min(relief)).max(1.0);
            let actual = if envelope.is_empty() {
                None
            } else {
                let col = (x as usize).min(w - 1);
                // Median of a few neighboring lower edges, suppressing
                // single-pixel protrusions and transparency holes.
                let mut values: Vec<f32> = envelope[col.saturating_sub(2)..=(col + 2).min(w - 1)]
                    .iter().flatten().copied().collect();
                values.sort_by(f32::total_cmp);
                values.get(values.len() / 2).copied()
            };
            // Only trust opaque feet close to the projected contact band.
            // An isolated high overhang must not be pulled to the dirt.
            actual.filter(|y| *y >= ideal - tolerance)
                .unwrap_or(ideal).clamp(1.0, height)
        };
        let column_count = ((width / 12.0).ceil() as usize).clamp(4, MAX_COLUMNS);
        let mut columns: Vec<_> = (0..=column_count)
            .map(|i| {
                let u = i as f32 / column_count as f32;
                Column { u, foot: foot_at(u * width) }
            }).collect();
        // A separate column at the apex keeps the fold continuous and sharp.
        let apex = (peak / width).clamp(0.0, 1.0);
        if columns.iter().all(|c| (c.u - apex).abs() > 0.001) {
            columns.push(Column { u: apex, foot: foot_at(peak) });
            columns.sort_by(|a, b| a.u.total_cmp(&b.u));
        }
        // Only a shallow band: a generic shape cannot distinguish every
        // pavement pixel from a wall, so don't flatten a whole lower storey.
        let projected_depth = 15.0 * (fw + fd);
        let broad_base = (2.0 - height / projected_depth).clamp(0.0, 1.0);
        let fold = (15.0 * fw.min(fd) * (0.13 + broad_base * 0.20))
            .min(height * 0.14).clamp(0.0, 18.0);
        Self { pixels, columns, peak, fold, bottom }
    }

    pub(super) fn max_vertices(&self) -> usize {
        self.columns.len().saturating_sub(1) * 18
    }

    /// Reuse the same image and palette, but decouple vertical scale from
    /// sprite width. Art Height is a bounded hint, not a physical model.
    pub(super) fn append(
        &self,
        out: &mut Vec<Vertex>,
        center: [f32; 3],
        eye: [f32; 3],
        yaw: f32,
        foundation: [f32; 2],
        logical_height: f32,
        uv: [[f32; 2]; 2],
        mode: u32,
        palette: u32,
        ground: impl Fn([f32; 2]) -> f32,
    ) {
        let [width, height] = self.pixels;
        let [right, toward] = math::billboard_axes(center, eye, yaw);
        let visual_height = ((self.bottom - self.fold) / PIXELS_PER_HEIGHT_CELL).max(0.2);
        let vertical_scale = (logical_height / visual_height).clamp(1.0, 1.25)
            / PIXELS_PER_HEIGHT_CELL;
        // A modest 3D fold gives both painted sides contact with the ground
        // but does not inflate a wide building using its ART Height.
        let near = (foundation[0].min(foundation[1]) * 0.27).clamp(0.0, MAX_RECESS);
        let point = |c: Column, y: f32| {
            let x = c.u * width;
            let lateral = (x - width * 0.5) / math::PIXELS_PER_CELL;
            let fold_y = (c.foot - self.fold).max(0.0);
            let recess = ((x - self.peak).abs() / math::PIXELS_PER_CELL * 0.65)
                .min(MAX_RECESS);
            let ground_run = ((y - fold_y).max(0.0) / PIXELS_PER_DEPTH_CELL)
                .min(1.15);
            let depth = near - recess + ground_run;
            let xy = [
                center[0] + right[0] * lateral + toward[0] * depth,
                center[1] + right[1] * lateral + toward[1] * depth,
            ];
            // Both the wall foot and the shallow ground strip use the
            // terrain at their own endpoints rather than one global Z.
            let base = ground(xy);
            let z = base + 0.018 + (fold_y - y).max(0.0) * vertical_scale;
            [xy[0], xy[1], z]
        };
        let tex = |c: Column, y: f32| [
            uv[0][0] + c.u * (uv[1][0] - uv[0][0]),
            uv[0][1] + (y / height) * (uv[1][1] - uv[0][1]),
        ];
        for pair in self.columns.windows(2) {
            let [left, right] = [pair[0], pair[1]];
            let rows = |c: Column| [0.0, (c.foot - self.fold).max(0.0), c.foot, height];
            let ly = rows(left);
            let ry = rows(right);
            for k in 0..3 {
                if ly[k + 1] <= ly[k] && ry[k + 1] <= ry[k] { continue; }
                quad(out,
                    [point(left, ly[k]), point(right, ry[k]),
                     point(right, ry[k + 1]), point(left, ly[k + 1])],
                    [tex(left, ly[k]), tex(right, ry[k]),
                     tex(right, ry[k + 1]), tex(left, ly[k + 1])],
                    [1.0; 3], mode, palette);
            }
        }
    }
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;

    #[test]
    fn silhouette_recovers_v_contact_and_an_asymmetric_apex() {
        let mut pixels = vec![0; 80 * 70];
        for x in 0..80usize {
            let bottom = 69 - x.abs_diff(52) / 2;
            for y in 5..=bottom { pixels[y * 80 + x] = 1; }
        }
        let profile = Profile::new([80.0, 70.0], [3.0, 2.0], Some(&pixels));
        assert!((profile.peak - 52.5).abs() < 3.0);
        assert_eq!(profile.bottom, 70.0);
        assert!(profile.columns[0].foot < profile.bottom - 20.0);
        assert!(profile.columns.last().unwrap().foot < profile.bottom - 10.0);
    }

    #[test]
    fn folded_feet_stay_on_ground_for_every_camera_quadrant() {
        let profile = Profile::new([100.0, 120.0], [2.0, 3.0], None);
        for eye in [[9.0, 5.0, 2.0], [1.0, 5.0, 2.0],
                    [5.0, 9.0, 2.0], [5.0, 1.0, 2.0], [5.0; 3]] {
            let mut mesh = Vec::new();
            profile.append(&mut mesh, [5.0, 5.0, 1.0], eye, 0.0,
                [2.0, 3.0], 4.0, [[0.0; 2], [1.0; 2]], 2, 1, |_| 1.0);
            assert!(mesh.len() <= profile.max_vertices());
            assert!(mesh.iter().all(|v| v.position.iter().all(|v| v.is_finite())));
            assert!(mesh.iter().all(|v| v.position[2] >= 1.0));
            assert!(mesh.iter().filter(|v| (v.position[2] - 1.018).abs() < 0.0001).count() > 30);
            assert!(mesh.iter().any(|v| v.position[2] > 2.0));
        }
    }

    #[test]
    fn logical_height_does_not_inflate_building_width() {
        let profile = Profile::new([120.0, 180.0], [3.0, 3.0], None);
        let render = |logical_height| {
            let mut mesh = Vec::new();
            profile.append(&mut mesh, [0.0; 3], [-8.0, 0.0, 1.0], 0.0,
                [3.0, 3.0], logical_height, [[0.0; 2], [1.0; 2]], 2, 1, |_| 0.0);
            mesh
        };
        let small = render(1.0);
        let tall = render(99.0);
        assert_eq!(small.len(), tall.len());
        for (a, b) in small.iter().zip(&tall) {
            assert_eq!(a.position[..2], b.position[..2]);
            assert!(b.position[2] >= a.position[2]);
        }
        assert!(small.iter().zip(&tall).any(|(a, b)| b.position[2] > a.position[2]));
    }

    #[test]
    fn missing_or_mismatched_mask_falls_back_to_foundation() {
        let profile = Profile::new([60.0, 100.0], [1.0, 2.0], Some(&[1, 2, 3]));
        assert_eq!(profile.bottom, 100.0);
        assert!((profile.peak - 20.0).abs() < 0.001);
    }
}
