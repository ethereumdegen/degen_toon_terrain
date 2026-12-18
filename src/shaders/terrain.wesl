import bevy_pbr::render::pbr_fragment::pbr_input_from_standard_material;
import super::stochastic_sampling::splat_coord;

@if(PREPASS_PIPELINE)
import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    deferred::functions::deferred_output,
};
@else
import bevy_pbr::render::forward_io::{VertexOutput, FragmentOutput};
@if(!PREPASS_PIPELINE)
import super::custom_pbr_functions::terrain_lighting;

struct ChunkMaterialUniforms {
    color_texture_expansion_factor: f32,
    chunk_uv: vec4<f32>, // start and end of this chunk in the full splat map
}

struct ToolPreviewUniforms {
    tool_coordinates: vec2<f32>,
    tool_radius: f32,
    tool_color: vec3<f32>,
}

// Bindings match TerrainMaterial in terrain_material.rs; the cel ramp is in toon_lighting.
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> chunk_uniforms: ChunkMaterialUniforms;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> tool_preview_uniforms: ToolPreviewUniforms;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var base_color_texture: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var base_color_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var normal_texture: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var normal_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var blend_height_texture: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(107) var blend_height_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(108) var secondary_planar_texture: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(109) var secondary_planar_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(110) var splat_index_map_texture: texture_2d<u32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(111) var splat_index_map_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(112) var height_map_texture: texture_2d<u32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(113) var height_map_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(114) var vertex_color_tint_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(115) var vertex_color_tint_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(116) var hsv_noise_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(117) var hsv_noise_sampler: sampler;

// Prefer the top projection on slopes, then the X face, then Z.
fn triplanar_color(normal: vec3<f32>, top: vec4<f32>, x_face: vec4<f32>, z_face: vec4<f32>) -> vec4<f32> {
    let n = abs(normal);
    let weights = n / (n.x + n.y + n.z);
    if weights.y > 0.33 { return top; }
    if weights.x > 0.33 { return x_face; }
    return z_face;
}

@fragment
fn fragment(mesh: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let tiled_uv = chunk_uniforms.color_texture_expansion_factor * mesh.uv;
    let bounds = chunk_uniforms.chunk_uv;
    let splat_uv = bounds.xy + mesh.uv * (bounds.zw - bounds.xy);
    let height_size = vec2<f32>(textureDimensions(height_map_texture));
    let height_coord = vec2<i32>(clamp(splat_uv * height_size, vec2(0.0), height_size - 1.0));
    let height = textureLoad(height_map_texture, height_coord, 0).r;

    // The first two splat channels select layers, the third is the overlay strength.
    let noise = textureSample(hsv_noise_texture, hsv_noise_sampler, splat_uv);
    let size = textureDimensions(splat_index_map_texture);
    let splat = textureLoad(splat_index_map_texture, splat_coord(splat_uv, size, noise.rg), 0);
    let jittered = textureLoad(splat_index_map_texture, splat_coord(splat_uv, size, noise.ba), 0);
    let layer = i32(splat.r);
    let base = textureSample(base_color_texture, base_color_sampler, tiled_uv, layer);
    let variant = textureSample(base_color_texture, base_color_sampler, tiled_uv, i32(jittered.r));
    let top = mix(variant, base, noise.b);
    let x_face = textureSample(secondary_planar_texture, secondary_planar_sampler, mesh.world_position.zy * 0.125, layer);
    let z_face = textureSample(secondary_planar_texture, secondary_planar_sampler, mesh.world_position.xy * 0.125, layer);
    let projected = mix(
        triplanar_color(mesh.world_normal, top, x_face, z_face),
        triplanar_color(mesh.world_normal + noise.rgb, top, x_face, z_face),
        0.25,
    );
    let overlay = textureSample(base_color_texture, base_color_sampler, tiled_uv, i32(splat.g));
    var input = pbr_input_from_standard_material(mesh, is_front);
    input.material.base_color = mix(projected, overlay, f32(splat.b) / 255.0);

    // Keep the original stylized normal mix; Bevy supplies the geometric shadow normal.
    let sampled_normal = textureSample(normal_texture, normal_sampler, tiled_uv, layer).rgb;
    let noisy_normal = normalize(mesh.world_normal + noise.rgb * 0.2);
    input.N = mix(noisy_normal, normalize(sampled_normal), 0.9);

    let tool = tool_preview_uniforms;
    let inside = distance(mesh.world_position.xz, tool.tool_coordinates) <= tool.tool_radius;
    let tint = select(vec3(1.0), tool.tool_color, inside);
    var out: FragmentOutput;
    @if(PREPASS_PIPELINE) {
        input.material.base_color = vec4(input.material.base_color.rgb * tint, 1.0);
        out = deferred_output(mesh, input);
    }
    @else {
        let lit = terrain_lighting(input);
        out.color = vec4(saturate(lit.rgb * tint), 1.0);
    }
    if height < 8u { discard; }
    return out;
}
