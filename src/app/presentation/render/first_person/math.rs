// SPDX-License-Identifier: GPL-3.0-only
//! Perspective preview geometry. World units are map cells on all axes.

pub(super) const LEPTONS: f32 = crate::util::lepton::LEPTONS_PER_CELL_I32 as f32;
pub(super) const NEAR: f32 = 0.12;
pub(super) const FAR: f32 = 32.0;
pub(super) const PIXELS_PER_CELL: f32 = 42.426_407; // 30 * sqrt(2), tactical horizontal axis

pub(super) fn billboard_size(pixels: [f32; 2], logical_height: f32) -> [f32; 2] {
    let height = (pixels[1] / PIXELS_PER_CELL).max(logical_height).max(0.05);
    [height * pixels[0] / pixels[1].max(1.0), height]
}

/// Horizontal right and toward-viewer axes, shared by flat and folded cards.
pub(super) fn billboard_axes(
    center: [f32; 3], eye: [f32; 3], yaw: f32,
) -> [[f32; 2]; 2] {
    let dx = eye[0] - center[0];
    let dy = eye[1] - center[1];
    let len = dx.hypot(dy);
    if len > 1e-5 {
        [[dy / len, -dx / len], [dx / len, dy / len]]
    } else {
        [[-yaw.sin(), yaw.cos()], [-yaw.cos(), -yaw.sin()]]
    }
}

/// Cylindrical billboard: yaw only, anchored at the world-space bottom.
/// Unlike a screen-parallel sprite this faces the camera position, even at
/// the edges of a wide field of view.
pub(super) fn billboard(
    center: [f32; 3],
    eye: [f32; 3],
    yaw: f32,
    size: [f32; 2],
) -> [[f32; 3]; 4] {
    let [right, _toward] = billboard_axes(center, eye, yaw);
    let half = size[0] * 0.5;
    let [x, y, z] = center;
    let [rx, ry] = [right[0] * half, right[1] * half];
    [
        [x - rx, y - ry, z + size[1]],
        [x + rx, y + ry, z + size[1]],
        [x + rx, y + ry, z],
        [x - rx, y - ry, z],
    ]
}

/// (right, up, forward) basis; pitch never rolls the sprite's vertical axis.
pub(super) fn camera_basis(yaw: f32, pitch: f32) -> [[f32; 3]; 3] {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    [[-sy, cy, 0.0], [-cy * sp, -sy * sp, cp], [cy * cp, sy * cp, sp]]
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;

    #[test]
    fn billboard_faces_all_quadrants_without_changing_anchor_or_height() {
        let center = [10.0, 3.0, 2.0];
        for eye in [[15.0, 3.0, 0.0], [10.0, -3.0, 8.0], [5.0, 3.0, 2.0], [10.0, 9.0, 4.0]] {
            let points = billboard(center, eye, 0.0, [4.0, 7.0]);
            for axis in 0..3 {
                assert!(((points[2][axis] + points[3][axis]) * 0.5 - center[axis]).abs() < 1e-5);
            }
            let edge = [points[1][0] - points[0][0], points[1][1] - points[0][1]];
            let dot = edge[0] * (eye[0] - center[0]) + edge[1] * (eye[1] - center[1]);
            assert!(dot.abs() < 1e-5);
            assert!((edge[0].hypot(edge[1]) - 4.0).abs() < 1e-5);
            assert_eq!(points[0][2], 9.0);
            assert_eq!(points[3][2], 2.0);
        }
    }

    #[test]
    fn coincident_camera_has_a_finite_card() {
        assert!(billboard([2.0; 3], [2.0; 3], 0.3, [1.0, 1.0])
            .iter().flatten().all(|x| x.is_finite()));
    }

    #[test]
    fn logical_height_preserves_sprite_aspect() {
        assert_eq!(billboard_size([40.0, 80.0], 3.0), [1.5, 3.0]);
    }

    #[test]
    fn perspective_basis_is_orthonormal() {
        for (yaw, pitch) in [(0.0, 0.0), (2.1, 0.9), (5.0, -1.3)] {
            let basis = camera_basis(yaw, pitch);
            for i in 0..3 {
                for j in 0..3 {
                    let dot = (0..3).map(|k| basis[i][k] * basis[j][k]).sum::<f32>();
                    assert!((dot - if i == j { 1.0 } else { 0.0 }).abs() < 1e-5);
                }
            }
        }
    }
}
