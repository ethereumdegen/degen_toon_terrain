import bevy_pbr::render::{
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    pbr_types::PbrInput,
};
import super::toon_lighting::cel_shade;

fn terrain_lighting(input: PbrInput) -> vec4<f32> {
    // Evaluate Bevy lighting on white so the cel ramp depends on light, not albedo.
    var white = input;
    white.material.base_color = vec4(1.0);
    let light = apply_pbr_lighting(white);
    let color = cel_shade(light.rgb) * input.material.base_color;
    return main_pass_post_lighting_processing(input, color);
}
