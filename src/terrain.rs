use crate::chunk::{Chunk, ChunkCoordinates, ChunkCoords};
use crate::terrain_config::TerrainConfig;
use bevy::asset::AssetPath;
use bevy::image::{ImageArrayLayout, ImageLoaderSettings, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{AddressMode, FilterMode};

/// Attach to the camera used to select visible chunks and detail levels.
#[derive(Component, Default)]
pub struct TerrainViewer {}

#[derive(Default, PartialEq, Eq)]
pub enum TerrainImageDataLoadStatus {
    #[default]
    NotLoaded,
    Loaded,
    NeedsReload,
}

#[derive(Default, PartialEq, Eq)]
pub enum TerrainDataStatus {
    #[default]
    NotLoaded,
    Loaded,
}

#[derive(Component, Default)]
#[require(Transform, Visibility)]
pub struct TerrainData {
    pub terrain_data_status: TerrainDataStatus,
    diffuse_texture_image_handle: Option<Handle<Image>>,
    secondary_diffuse_texture_image_handle: Option<Handle<Image>>,
    normal_image_handle: Option<Handle<Image>>,
    blend_height_image_handle: Option<Handle<Image>>,
}

impl TerrainData {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn get_diffuse_texture_image(&self) -> &Option<Handle<Image>> {
        &self.diffuse_texture_image_handle
    }
    pub fn get_secondary_diffuse_texture_image(&self) -> &Option<Handle<Image>> {
        &self.secondary_diffuse_texture_image_handle
    }
    pub fn get_normal_texture_image(&self) -> &Option<Handle<Image>> {
        &self.normal_image_handle
    }
    pub fn get_blend_height_texture_image(&self) -> &Option<Handle<Image>> {
        &self.blend_height_image_handle
    }
}

pub fn initialize_terrain(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut terrains: Query<(Entity, &mut TerrainData, &TerrainConfig)>,
) {
    for (entity, mut data, config) in &mut terrains {
        if data.terrain_data_status != TerrainDataStatus::NotLoaded {
            continue;
        }
        // Create array views as part of loading, not after the renderer has
        // already seen a stacked 2D texture. Also applies on asset hot reload.
        let rows = config.texture_image_sections;
        let load_array = |path: &std::path::Path, srgb| {
            server
                .load_builder()
                .with_settings(move |settings: &mut ImageLoaderSettings| {
                    settings.array_layout = Some(ImageArrayLayout::RowCount { rows });
                    settings.is_srgb = srgb;
                    settings.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                        address_mode_u: AddressMode::Repeat.into(),
                        address_mode_v: AddressMode::Repeat.into(),
                        mag_filter: FilterMode::Linear.into(),
                        min_filter: FilterMode::Linear.into(),
                        ..default()
                    });
                })
                .load(AssetPath::from_path(path))
        };
        data.diffuse_texture_image_handle = Some(load_array(&config.diffuse_texture_path, true));
        data.secondary_diffuse_texture_image_handle =
            Some(load_array(&config.secondary_diffuse_texture_path, true));
        data.normal_image_handle = Some(load_array(&config.normal_texture_path, false));
        data.blend_height_image_handle = Some(load_array(&config.blend_height_texture_path, false));
        let size = config.get_chunk_dimensions();
        for id in 0..config.chunk_rows * config.chunk_rows {
            let coords = ChunkCoords::from_chunk_id(id, config.chunk_rows);
            commands.spawn((
                ChildOf(entity),
                Chunk::new(id),
                Name::new(format!("Chunk {id}")),
                Transform::from_translation(coords.get_location_offset(size)),
                Visibility::Hidden,
            ));
        }
        data.terrain_data_status = TerrainDataStatus::Loaded;
    }
}
