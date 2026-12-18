use bevy::asset::embedded_asset;
use bevy::prelude::*;
use bevy::time::common_conditions::on_timer;
use terrain::initialize_terrain;

use std::time::Duration;

//use chunk::{activate_terrain_chunks, destroy_terrain_chunks, despawn_terrain_chunks, build_active_terrain_chunks, finish_chunk_build_tasks, ChunkEvent};
//use collision::spawn_chunk_collision_data;

use crate::terrain_material::{
    CUSTOM_PBR_FUNCTIONS_SHADER_HANDLE, STOCHASTIC_SAMPLING_SHADER_HANDLE, TERRAIN_SHADER_HANDLE,
    TOON_LIGHTING_SHADER_HANDLE, TerrainMaterialExtension,
};

use edit::{
    EditTerrainEvent, TerrainBrushEvent, TerrainCommandEvent, apply_command_events,
    apply_tool_edits,
};

pub mod chunk;
//pub mod collision;
pub mod edit;
pub mod heightmap;
pub mod pre_mesh;
pub mod terrain;
pub mod terrain_config;
pub mod terrain_loading_state;
pub mod terrain_material;
pub mod tool_preview;

pub mod splat;

#[derive(Default, Hash, Eq, PartialEq, States, Debug, Clone)]
pub enum TerrainEditMode {
    #[default]
    TerrainReadOnly,
    TerrainEditable,
}

#[derive(Default)]
pub struct TerrainMeshPlugin {
    pub terrain_edit_mode: TerrainEditMode,
}

/// The shared lighting, sampling and shader assets without the file-based
/// chunk loader and editor. Also useful for runtime-generated heightfields.
pub struct TerrainShaderPlugin;

impl Plugin for TerrainShaderPlugin {
    fn build(&self, app: &mut App) {
        // Give WESL a stable package path independent of the vendor directory.
        let mut shaders = app.world_mut().resource_mut::<Assets<Shader>>();
        macro_rules! terrain_shader {
            ($handle:ident, $file:literal) => {
                shaders
                    .insert(
                        $handle.id(),
                        Shader::from_wesl(
                            include_str!(concat!("shaders/", $file)),
                            concat!("embedded://degen_toon_terrain/shaders/", $file),
                        ),
                    )
                    .unwrap();
            };
        }
        terrain_shader!(TOON_LIGHTING_SHADER_HANDLE, "toon_lighting.wesl");
        terrain_shader!(
            STOCHASTIC_SAMPLING_SHADER_HANDLE,
            "stochastic_sampling.wesl"
        );
        terrain_shader!(
            CUSTOM_PBR_FUNCTIONS_SHADER_HANDLE,
            "custom_pbr_functions.wesl"
        );
        terrain_shader!(TERRAIN_SHADER_HANDLE, "terrain.wesl");

        embedded_asset!(app, "src/", "shaders/hsv_noise.png");
        embedded_asset!(app, "src/", "shaders/cel_mask.png");
    }
}

impl Plugin for TerrainMeshPlugin {
    fn build(&self, app: &mut App) {
        let task_update_rate = Duration::from_millis(250);
        if !app.is_plugin_added::<TerrainShaderPlugin>() {
            app.add_plugins(TerrainShaderPlugin);
        }
        app.insert_state(self.terrain_edit_mode.clone());

        app.add_plugins(MaterialPlugin::<TerrainMaterialExtension>::default());
        app.add_plugins(chunk::chunks_plugin);

        app.add_plugins(splat::splat_plugin);

        app.init_state::<terrain_loading_state::TerrainLoadingState>();

        app.init_resource::<tool_preview::ToolPreviewResource>();

        //app.add_event::<ChunkEvent>();
        app.add_message::<EditTerrainEvent>();
        app.add_message::<TerrainCommandEvent>();
        app.add_message::<TerrainBrushEvent>();

        app.add_systems(
            Update,
            initialize_terrain.run_if(on_timer(task_update_rate)),
        );

        app.add_systems(Update, apply_tool_edits);
        app.add_systems(Update, apply_command_events);
    }
}
