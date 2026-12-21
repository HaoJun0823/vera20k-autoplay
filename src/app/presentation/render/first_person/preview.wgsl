// SPDX-License-Identifier: GPL-3.0-only
// Independent perspective projection; no tactical Z-buffer arithmetic.
struct Camera {
    eye: vec4f,
    right: vec4f,
    up: vec4f,
    forward: vec4f,
    projection: vec4f, // x scale, y scale, near, far
};
@group(0) @binding(0) var<uniform> camera: Camera;

// Existing BatchTexture layout (only these two bindings are consumed).
@group(1) @binding(0) var colors: texture_2d<f32>;
@group(1) @binding(3) var indices: texture_2d<u32>;

struct Vertex {
    @location(0) world: vec3f,
    @location(1) uv: vec2f,
    @location(2) tint: vec3f,
    @location(3) mode: u32, // 0 solid, 1 encoded terrain, 2 SHP indexed, 3 sRGB texture, 4 shadow
    @location(4) palette: u32,
};
struct Varying {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) tint: vec3f,
    @location(2) @interpolate(flat) mode: u32,
    @location(3) @interpolate(flat) palette: u32,
    @location(4) view_depth: f32,
};
fn project(v: Vertex) -> Varying {
    let delta = v.world - camera.eye.xyz;
    let z = dot(delta, camera.forward.xyz);
    let near = camera.projection.z;
    let far = camera.projection.w;
    let q = far / (far - near);
    var out: Varying;
    out.clip = vec4f(dot(delta, camera.right.xyz) * camera.projection.x,
                     dot(delta, camera.up.xyz) * camera.projection.y,
                     q * (z - near), z);
    out.uv = v.uv;
    out.tint = v.tint;
    out.mode = v.mode;
    out.palette = v.palette;
    out.view_depth = z;
    return out;
}

@vertex
fn vs_main(v: Vertex) -> Varying { return project(v); }

@vertex
fn vs_model(v: Vertex, @location(5) origin: vec3f, @location(6) rotation: vec2f) -> Varying {
    var posed = v;
    let p = v.world;
    let sn = rotation.x;
    let cs = rotation.y;
    posed.world = origin + vec3f(p.x*cs-p.y*sn,p.x*sn+p.y*cs,p.z);
    return project(posed);
}

const HORIZON: vec3f = vec3f(0.40, 0.48, 0.54);
fn texel(uv: vec2f, size: vec2u) -> vec2i {
    let dims = vec2f(size);
    return vec2i(clamp(uv * dims, vec2f(0.0), dims - 1.0));
}

@fragment
fn fs_main(v: Varying) -> @location(0) vec4f {
    if v.mode == 5u {
        let ndc = v.uv * 2.0 - vec2f(1.0);
        let dir = normalize(camera.forward.xyz + camera.right.xyz * ndc.x / camera.projection.x
                            + camera.up.xyz * ndc.y / camera.projection.y);
        let zenith = smoothstep(0.0, 0.85, dir.z);
        let sky = mix(HORIZON, vec3f(0.12, 0.24, 0.43), zenith);
        return vec4f(sky, 1.0);
    }
    if v.mode == 4u {
        let edge = abs(v.uv * 2.0 - vec2f(1.0));
        let soft = 1.0 - smoothstep(0.65, 1.0, max(edge.x, edge.y));
        let fade = 1.0 - smoothstep(camera.projection.w * 0.5, camera.projection.w, v.view_depth);
        return vec4f(0.018, 0.024, 0.018, soft * fade * 0.48);
    }
    var color = vec4f(1.0);
    if v.mode == 1u || v.mode == 3u {
        color = textureLoad(colors, texel(v.uv, textureDimensions(colors)), 0);
    } else if v.mode == 2u {
        let i = textureLoad(indices, texel(v.uv, textureDimensions(indices)), 0).r;
        if i == 0u { discard; }
        color = textureLoad(colors, vec2i(i32(i), i32(v.palette - 1u)), 0);
    }
    if color.a < 0.5 { discard; }
    // Indexed palettes and encoded terrain pages need explicit decoding.
    // sRGB texture views already return linear RGB from textureLoad.
    var rgb = clamp(color.rgb * v.tint, vec3f(0.0), vec3f(1.0));
    if v.mode != 3u {
        rgb = select(rgb / 12.92, pow((rgb + 0.055) / 1.055, vec3f(2.4)),
                     rgb > vec3f(0.04045));
    }
    let fog = smoothstep(camera.projection.w * 0.42, camera.projection.w, v.view_depth);
    return vec4f(mix(rgb, HORIZON, fog), 1.0);
}
