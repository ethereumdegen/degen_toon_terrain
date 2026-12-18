use crate::TerrainEditMode;
use crate::splat::ChunkSplatDataRaw;
use crate::terrain_material::TerrainMaterialExtension;
use bevy::image::ImageSampler;
use bevy::time::common_conditions::on_timer;
use std::path::Path;
use std::time::Duration;

use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::tasks::{AsyncComputeTaskPool, Task};

use bevy::platform::collections::hash_map::HashMap;
use futures_lite::future;

use crate::heightmap::{HeightMap, HeightMapU16};
use crate::pre_mesh::PreMesh;
use crate::terrain::{TerrainData, TerrainImageDataLoadStatus, TerrainViewer};
use crate::terrain_config::TerrainConfig;
use crate::terrain_material::{ChunkMaterialUniforms, TerrainMaterial, ToolPreviewUniforms};
use crate::tool_preview::ToolPreviewResource;

use bevy::pbr::ExtendedMaterial;

use std::fs;

pub fn chunks_plugin(app: &mut App) {
    let task_update_rate = Duration::from_millis(250);

    app.init_resource::<ChunkHeightMapResource>()
        .init_resource::<ChunkMeshBuildTaskCounterResource>()
        .init_resource::<ChunkLodResource>()
        .register_type::<RenderChunkAtLod>()
        .add_observer(handle_trigger_terrain_image_data_needs_reload)
        .add_systems(
            Update,
            (update_splat_image_formats, update_tool_uniforms).chain(),
        )
        .add_systems(
            Update,
            (
                add_chunk_splat_data_raw,
                // reload_chunk_splat_image_handles
            )
                .chain()
                .run_if(in_state(TerrainEditMode::TerrainEditable)),
        )
        .add_systems(
            Update,
            (
                initialize_chunk_data,
                reset_chunk_height_data,
                add_render_chunk_at_lod_component,
                rebuild_chunk_from_lod,
                build_chunk_height_data,
                finish_chunk_build_tasks,
                build_chunk_meshes,
                update_chunk_visibility,
            )
                .chain()
                .run_if(on_timer(task_update_rate)),
        )
        .add_systems(PostUpdate, (despawn_chunks,));
}

const LOWEST_LOW_LEVEL: u8 = 2;
const MAX_CONCURRENT_CHUNK_BUILD_TASKS: usize = 8;

#[derive(Default, Eq, PartialEq)]
enum ChunkState {
    #[default]
    Init,

    Building,
    FullyBuilt,
}

#[derive(Component, Default)]
pub struct Chunk {
    pub chunk_id: u32, //same as chunk index
}

impl Chunk {
    pub fn new(chunk_id: u32) -> Self {
        Self { chunk_id }
    }
}

#[derive(Component, Default)]
pub struct DespawnMarker;

#[derive(Resource, Default)]
pub struct ChunkHeightMapResource {
    pub chunk_height_maps: HashMap<u32, HeightMapU16>, // Keyed by chunk id
}

#[derive(Resource, Default)]
pub struct ChunkMeshBuildTaskCounterResource {
    pub active_build_tasks: usize,
}

#[derive(Resource, Default)]
pub struct ChunkLodResource {
    //chunk id ->  chunk lod
    pub all_chunk_lods: HashMap<u32, u8>,
}

impl ChunkLodResource {
    pub fn get_adjacent_chunk_lods(
        &self,
        chunk_id: u32,
        chunk_rows: u32,
    ) -> HashMap<CardinalDirection, u8> {
        let mut adjacent_lods = HashMap::new();
        let chunk_coords = ChunkCoords::from_chunk_id(chunk_id, chunk_rows);

        let cardinal_directions = CardinalDirection::all_directions();

        for (dir, [dx, dy]) in cardinal_directions.iter().map(|d| (d, d.get_offset())) {
            let new_x = chunk_coords.x() as i32 + dx;
            let new_y = chunk_coords.y() as i32 + dy;

            if new_x >= 0 && new_y >= 0 && new_x < chunk_rows as i32 && new_y < chunk_rows as i32 {
                let neighbor_chunk_id =
                    ChunkCoords::new(new_x as u32, new_y as u32).get_chunk_index(chunk_rows);
                if let Some(&lod) = self.all_chunk_lods.get(&neighbor_chunk_id) {
                    adjacent_lods.insert(dir.clone(), lod);
                }
            }
        }

        adjacent_lods
    }
}

/*
#[derive(Component, Default)]
pub struct AdjacentChunkLodData {
    pub adjacent_chunk_lods: HashMap< CardinalDirection, u8  >
}
*/

#[derive(Hash, PartialEq, Eq, PartialOrd, Ord, Debug, Clone)]
pub enum CardinalDirection {
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}
impl CardinalDirection {
    pub fn all_directions() -> Vec<Self> {
        vec![
            CardinalDirection::North,
            CardinalDirection::NorthEast,
            CardinalDirection::East,
            CardinalDirection::SouthEast,
            CardinalDirection::South,
            CardinalDirection::SouthWest,
            CardinalDirection::West,
            CardinalDirection::NorthWest,
        ]
    }

    pub fn get_offset(&self) -> [i32; 2] {
        match self {
            CardinalDirection::North => [0, -1],
            CardinalDirection::NorthEast => [1, -1],
            CardinalDirection::East => [1, 0],
            CardinalDirection::SouthEast => [1, 1],
            CardinalDirection::South => [0, 1],
            CardinalDirection::SouthWest => [-1, 1],
            CardinalDirection::West => [-1, 0],
            CardinalDirection::NorthWest => [-1, -1],
        }
    }
}

#[derive(Component, Reflect)]
#[reflect(Component)]
pub struct RenderChunkAtLod(u8);

#[derive(Component)]
pub struct ChunkData {
    chunk_state: ChunkState,
    lod_level: u8,

    //shouldnt be overly large or else lag
    pub height_map_image_handle: Option<Handle<Image>>,
    pub height_map_image_data_load_status: TerrainImageDataLoadStatus, //this is so we can rebuild chunk+premesh based on height changing

    //need to initialize this on boot using the textures
    //  pub chunk_splat_data_raw: Option<ChunkSplatDataRaw>, //move to its own component ? more ECS-adjacent if so ..

    //pub splat_map_handles_need_reload: bool,

    // pub height_map_data: Option<HeightMapU16>,
    pub splat_texture_handle: Option<Handle<Image>>, //rgba8uint
    //    pub splat_strength_texture_handle:Option<Handle<Image>>, //rgba f32
    splat_texture_is_loaded: bool,
    //  splat_texture_is_loaded: bool,

    // alpha_mask_image_handle: Option<Handle<Image>>, //built from the height map
    pub material_handle: Option<Handle<TerrainMaterialExtension>>,

    pub hsv_noise_texture: Option<Handle<Image>>,

    pub cel_mask_texture: Option<Handle<Image>>,

    //add to me later..
    pub vertex_color_tint_texture: Option<Handle<Image>>,
}

impl ChunkData {
    pub fn get_height_map_texture_image(&self) -> &Option<Handle<Image>> {
        &self.height_map_image_handle
    }

    pub fn get_splat_texture_image(&self) -> &Option<Handle<Image>> {
        &self.splat_texture_handle
    }

    pub fn get_lod_level(&self) -> u8 {
        self.lod_level.clone()
    }

    //  pub fn get_alpha_mask_texture_image(&self) -> &Option<Handle<Image>> {
    //      &self.alpha_mask_image_handle
    //  }
}

//pub type TerrainPbrBundle = MaterialMeshBundle<TerrainMaterialExtension>;

#[derive(Component)]
pub struct MeshBuilderTask(Task<BuiltChunkMeshData>);

pub struct BuiltChunkMeshData {
    chunk_entity_id: Entity,

    mesh: Mesh,
    chunk_uv: Vec4,

    lod_level: u8,
}

#[derive(Component)]
pub struct TerrainChunkMesh {}

//#[derive(Component)]
//pub struct CachedHeightmapData {
//pub heightmap_data: Vec<Vec<u16>>,
//}

pub trait ChunkCoordinates {
    fn new(x: u32, y: u32) -> Self;

    fn x(&self) -> u32;
    fn y(&self) -> u32;

    fn get_chunk_index(&self, chunk_rows: u32) -> u32;

    fn from_location(
        location: Vec3,
        terrain_origin: Vec3,
        terrain_dimensions: Vec2,
        chunk_rows: u32,
    ) -> Option<UVec2>;
    fn to_location(
        &self,
        terrain_origin: Vec3,
        terrain_dimensions: Vec2,
        chunk_rows: u32,
    ) -> Option<Vec3>;

    fn from_chunk_id(chunk_id: u32, chunk_rows: u32) -> Self;
    fn get_location_offset(&self, chunk_dimensions: Vec2) -> Vec3;

    fn get_heightmap_subsection_bounds_pct(&self, chunk_rows: u32) -> [[f32; 2]; 2];
}

pub type ChunkCoords = [u32; 2];

impl ChunkCoordinates for ChunkCoords {
    fn new(x: u32, y: u32) -> Self {
        [x, y]
    }

    fn x(&self) -> u32 {
        self[0]
    }
    fn y(&self) -> u32 {
        self[1]
    }

    //chunk index is   chunk_col * 64  + chunk_row   IF chunk_rows is 64
    fn get_chunk_index(&self, chunk_rows: u32) -> u32 {
        return self.y() * chunk_rows + self.x() as u32;
    }

    fn from_chunk_id(chunk_id: u32, chunk_rows: u32) -> Self {
        let coords_y = chunk_id / chunk_rows;
        let coords_x = chunk_id % chunk_rows;

        [coords_x, coords_y]
    }

    fn get_location_offset(&self, chunk_dimensions: Vec2) -> Vec3 {
        Vec3::new(
            chunk_dimensions.x * self.x() as f32,
            0.0,
            chunk_dimensions.y * self.y() as f32,
        )
    }

    fn from_location(
        from_location: Vec3,
        terrain_origin: Vec3,
        terrain_dimensions: Vec2,
        chunk_rows: u32,
    ) -> Option<UVec2> {
        let location_delta = from_location - terrain_origin;

        //let terrain_min = terrain_origin;
        //let terrain_max = terrain_origin + Vec3::new(terrain_dimensions.x, 0.0, terrain_dimensions.y);

        // Check if from_location is within the terrain bounds
        if location_delta.x >= 0.0
            && location_delta.x <= terrain_dimensions.x
            && location_delta.z >= 0.0
            && location_delta.z <= terrain_dimensions.y
        {
            // Calculate the chunk's x and z coordinates
            let chunk_x = (location_delta.x / terrain_dimensions.x * chunk_rows as f32) as u32;
            let chunk_z = (location_delta.z / terrain_dimensions.y * chunk_rows as f32) as u32;

            return Some(UVec2::new(chunk_x, chunk_z));
        }

        None
    }

    //returns the middle of the chunk
    fn to_location(
        &self,
        terrain_origin: Vec3,
        terrain_dimensions: Vec2,
        chunk_rows: u32,
    ) -> Option<Vec3> {
        // Ensure chunk coordinates are within bounds
        if self.x() < chunk_rows && self.y() < chunk_rows {
            // Calculate the dimensions of a single chunk
            let chunk_dim_x = terrain_dimensions.x / chunk_rows as f32;
            let chunk_dim_z = terrain_dimensions.y / chunk_rows as f32;

            // Calculate world location for the bottom-left corner of the chunk
            let world_x = terrain_origin.x + self.x() as f32 * chunk_dim_x + chunk_dim_x / 2.0;
            let world_z = terrain_origin.z + self.y() as f32 * chunk_dim_z + chunk_dim_z / 2.0;

            return Some(Vec3::new(world_x, terrain_origin.y, world_z));
        }

        None
    }

    fn get_heightmap_subsection_bounds_pct(&self, chunk_rows: u32) -> [[f32; 2]; 2] {
        let chunk_x = self.x();
        let chunk_y = self.y();

        let pct_per_row = 1.0 / chunk_rows as f32;

        return [
            [chunk_x as f32 * pct_per_row, chunk_y as f32 * pct_per_row], //start corner x and y
            [
                (chunk_x + 1) as f32 * pct_per_row,
                (chunk_y + 1) as f32 * pct_per_row,
            ], //end corner x and y
        ];
    }
}

pub fn initialize_chunk_data(
    mut commands: Commands,

    asset_server: Res<AssetServer>,

    mut chunk_query: Query<(Entity, &Chunk, &ChildOf), Without<ChunkData>>,

    terrain_query: Query<(&TerrainConfig, &TerrainData)>,
) {
    for (chunk_entity, chunk, terrain_entity) in chunk_query.iter_mut() {
        let terrain_entity_id = terrain_entity.parent();
        if terrain_query.get(terrain_entity_id).is_ok() == false {
            continue;
        }
        let (terrain_config, _terrain_data) = terrain_query.get(terrain_entity_id).unwrap();

        let chunk_id = chunk.chunk_id;
        let file_name = format!("{}.png", chunk_id);

        //default_terrain/diffuse
        let height_texture_path = terrain_config.height_folder_path.join(&file_name);

        let height_map_image_handle: Handle<Image> = asset_server.load(height_texture_path);

        // let temp_file_name :String = "0.png" .into();   //JUST FOR NOW

        //default_terrain/splat
        let splat_texture_path = terrain_config.splat_folder_path.join(&file_name);

        let splat_texture_handle: Handle<Image> = asset_server.load(splat_texture_path);

        /* let splat_strength_texture_path = terrain_config.splat_folder_path.join("strength_maps").join(&file_name);
                println!("loading from {}", splat_strength_texture_path.display());

                let splat_strength_texture_handle: Handle<Image> = asset_server.load(splat_strength_texture_path);
        */
        let cel_mask_texture =
            asset_server.load("embedded://degen_toon_terrain/shaders/cel_mask.png");

        let hsv_noise_texture =
            asset_server.load("embedded://degen_toon_terrain/shaders/hsv_noise.png");

        //to start off, render at low LOD
        let chunk_base_lod = LOWEST_LOW_LEVEL; // hmm might cause issues .. base this off distance properly ? 
        let lod_level_offset = terrain_config.lod_level_offset;

        let chunk_data_component = ChunkData {
            chunk_state: ChunkState::Init,
            lod_level: chunk_base_lod.saturating_add(lod_level_offset),

            height_map_image_handle: Some(height_map_image_handle),
            //     height_map_data: None, //make this its own component ?
            height_map_image_data_load_status: TerrainImageDataLoadStatus::NotLoaded,

            //splat_map_handles_need_reload: false,
            splat_texture_handle: Some(splat_texture_handle),
            //  splat_strength_texture_handle:  Some(splat_strength_texture_handle),
            // alpha_mask_image_handle: None, //gets set later
            material_handle: None, //gets set later

            vertex_color_tint_texture: None,

            hsv_noise_texture: Some(hsv_noise_texture),

            cel_mask_texture: Some(cel_mask_texture),

            splat_texture_is_loaded: false,
            //  splat_strength_texture_is_loaded: false,
        };

        commands
            .get_entity(chunk_entity)
            .unwrap()
            .insert(chunk_data_component);
    }
}

pub fn add_chunk_splat_data_raw(
    mut commands: Commands,
    images: ResMut<Assets<Image>>,

    chunk_query: Query<(Entity, &Chunk, &ChunkData), Without<ChunkSplatDataRaw>>,
) {
    for (entity, _chunk, chunk_data) in chunk_query.iter() {
        if chunk_data.chunk_state != ChunkState::FullyBuilt {
            continue;
        };

        //not rly necessary?
        if chunk_data.splat_texture_is_loaded {
            if let Ok(mut cmd) = commands.get_entity(entity) {
                let Some(splat_index_texture_handle) = &chunk_data.splat_texture_handle else {
                    continue;
                };
                //  let Some(splat_strength_texture_handle) = &chunk_data.splat_strength_texture_handle else {continue};

                let Some(splat_index_texture_image) = images.get(splat_index_texture_handle) else {
                    continue;
                };
                // let Some(splat_strength_texture_image) = images.get(  splat_strength_texture_handle ) else {continue};

                cmd.try_insert(ChunkSplatDataRaw::build_from_images(
                    splat_index_texture_image,
                    //splat_strength_texture_image
                ));
            }
        }
    }
}

/*
pub fn reload_chunk_splat_image_handles(
     mut commands: Commands,
     asset_server: Res<AssetServer>,
     mut chunk_query: Query<(Entity, &Chunk, &mut ChunkData, &Parent), With<SplatMapHandlesNeedReload>>,
      terrain_query: Query<(&TerrainConfig, &TerrainData)>,


      mut terrain_materials: ResMut<Assets<TerrainMaterialExtension>>,

    ){


      for (entity, chunk, mut chunk_data, terrain_entity) in chunk_query.iter_mut() {

        let terrain_entity_id = terrain_entity.get();

        if terrain_query.get(terrain_entity_id).is_ok() == false {
            continue;
        }

        let (terrain_config, _terrain_data) = terrain_query.get(terrain_entity_id).unwrap();

        info!("handle reload_chunk_splat_image_handles");
        if let Some(mut cmd) = commands.get_entity(entity){

            cmd.remove::<SplatMapHandlesNeedReload>();

        }


        let chunk_id = chunk.chunk_id;
        let file_name = format!("{}.png", chunk_id);


        //default_terrain/splat
        let splat_index_texture_path = terrain_config.splat_folder_path.join("index_maps").join(&file_name);

        asset_server.reload(splat_index_texture_path.clone());

        let splat_strength_texture_path = terrain_config.splat_folder_path.join("strength_maps").join(&file_name);

        asset_server.reload(splat_strength_texture_path.clone());


    }
}
*/

/*

Have to do this hack since bevy is not correctly detecting the format

*/

pub fn update_splat_image_formats(
    mut ev_asset: MessageReader<AssetEvent<Image>>,
    mut images: ResMut<Assets<Image>>,

    mut chunk_query: Query<(Entity, &Chunk, &mut ChunkData)>,

    mut terrain_materials: ResMut<Assets<TerrainMaterialExtension>>,
) {
    for ev in ev_asset.read() {
        match ev {
            AssetEvent::LoadedWithDependencies { id } => {
                /*


                     if let Some( terrain_material_handle ) = &  chunk_data.material_handle {
                            if let Some(terrain_material) = terrain_materials.get_mut( terrain_material_handle ){


                             terrain_material.extension.splat_index_map_texture = Some(chunk_splat_index_texture.clone() );
                             terrain_material.extension.splat_strength_map_texture = Some(chunk_splat_strength_texture.clone());

                            }


                        }
                */

                for (_entity, _chunk, mut chunk_data) in chunk_query.iter_mut() {
                    // let mut image_is_splat_index_texture = false;
                    // let mut image_is_splat_strength_texture = false;

                    let Some(splat_texture_handle) = &chunk_data.splat_texture_handle else {
                        continue;
                    };

                    if splat_texture_handle.id() == *id {
                        let mut img = images.get_mut(*id).unwrap();
                        // println!("splat index map image format is {:?}", img.texture_descriptor.format);
                        img.texture_descriptor.format = TextureFormat::Rgba8Uint;
                        img.sampler = ImageSampler::nearest(); //need for bevy 0.15 

                        chunk_data.splat_texture_is_loaded = true;

                        if let Some(terrain_material_handle) = &chunk_data.material_handle {
                            if let Some(mut terrain_material) =
                                terrain_materials.get_mut(terrain_material_handle)
                            {
                                terrain_material.extension.splat_map_texture =
                                    chunk_data.splat_texture_handle.clone();
                                // terrain_material.extension.splat_strength_map_texture = Some(chunk_splat_strength_texture.clone());
                            }
                        }

                        continue;
                    }
                    /*  if chunk_data.splat_strength_texture_handle == Some(handle.clone()) {
                    //image_is_splat_strength_texture = true

                    let img = images.get_mut(&mut handle).unwrap();

                      // println!("splat strength map image format is {:?}", img.texture_descriptor.format);

                    img.texture_descriptor.format = TextureFormat::Rgba8Unorm;
                    //  img.sampler = ImageSampler::nearest();
                    img.sampler = ImageSampler::linear();   //we actually do filter the splat strength ..

                    chunk_data.splat_strength_texture_is_loaded = true;

                    if let Some( terrain_material_handle ) = &  chunk_data.material_handle {
                        if let Some(terrain_material) = terrain_materials.get_mut( terrain_material_handle ){


                        //  terrain_material.extension.splat_index_map_texture = Some(chunk_splat_index_texture.clone() );
                          terrain_material.extension.splat_strength_map_texture =  chunk_data.splat_strength_texture_handle.clone() ;

                        }


                    }

                        continue;

                    }*/

                    /*if image_is_splat_index_texture {
                        let img = images.get_mut(&mut handle).unwrap();
                        println!("splat index map image format is {:?}", img.texture_descriptor.format);
                        img.texture_descriptor.format = TextureFormat::Rgba8Uint;

                        chunk_data.splat_index_texture_is_loaded = true;
                    }


                      if image_is_splat_strength_texture {
                         let img = images.get_mut(&mut handle).unwrap();

                           println!("splat strength map image format is {:?}", img.texture_descriptor.format);

                         img.texture_descriptor.format = TextureFormat::Rgba16Float;

                        chunk_data.splat_strength_texture_is_loaded = true;
                    }*/
                }
            }

            AssetEvent::Modified { id: _ } => {}

            _ => {}
        }
    }
}

pub fn add_render_chunk_at_lod_component(
    mut commands: Commands,
    chunk_query: Query<(Entity, &Chunk), With<Chunk>>,
    terrain_viewer: Query<Entity, With<TerrainViewer>>,

    parent_query: Query<&ChildOf>,

    terrain_query: Query<(&TerrainData, &TerrainConfig)>,

    global_transform_query: Query<&GlobalTransform>,

    mut chunk_lod_resource: ResMut<ChunkLodResource>,
) {
    let terrain_viewer_entity = terrain_viewer.single().ok();

    for (chunk_entity, chunk) in chunk_query.iter() {
        let chunk_id = chunk.chunk_id;

        let Some(chunk_parent) = parent_query.get(chunk_entity).ok() else {
            continue;
        };

        let Some((_terrain_data, terrain_config)) = terrain_query.get(chunk_parent.parent()).ok()
        else {
            continue;
        };

        let Some(chunk_xform) = global_transform_query.get(chunk_entity).ok() else {
            continue;
        };

        let chunk_dimensions = terrain_config.get_chunk_dimensions();

        let chunk_center = chunk_xform.translation()
            + Vec3::new(chunk_dimensions.x / 2.0, 0.0, chunk_dimensions.y / 2.0); // add offset ? 

        let Some(viewer_translation) = terrain_viewer_entity
            .map(|ent| global_transform_query.get(ent).ok())
            .flatten()
            .map(|xform| xform.translation())
        else {
            continue;
        };

        let chunk_distance = viewer_translation.distance(chunk_center);

        let lod_distance = terrain_config.lod_distance;

        let lod_level = ((chunk_distance / lod_distance) as u8)
            .min(2)
            .saturating_add(terrain_config.lod_level_offset);

        commands
            .entity(chunk_entity)
            .try_insert(RenderChunkAtLod(lod_level));

        chunk_lod_resource
            .all_chunk_lods
            .insert(chunk_id, lod_level);

        // put a command on all adjacent chunks that they need to be re-rendered bc their neighbors LOD changed ?  but THEIR adjacent chunks do not need to be - be sure not to cascade infinite  .
    }
}

pub fn rebuild_chunk_from_lod(mut chunk_query: Query<(&Chunk, &mut ChunkData, &RenderChunkAtLod)>) {
    for (_chunk, mut chunk_data, render_at_lod) in chunk_query.iter_mut() {
        let render_lod = render_at_lod.0;

        if chunk_data.lod_level != render_lod {
            info!(
                "redrawing chunk with new LOD {} {}",
                chunk_data.lod_level, render_lod
            );
            chunk_data.lod_level = render_lod;
            chunk_data.chunk_state = ChunkState::Init; //flag the chunk as needing rebuild
        }
    }
}

pub fn reset_chunk_height_data(
    _commands: Commands,
    _asset_server: Res<AssetServer>,
    _images: ResMut<Assets<Image>>,

    _chunk_height_maps: Res<ChunkHeightMapResource>,

    mut chunk_query: Query<(Entity, &Chunk, &mut ChunkData, &ChildOf, &Children)>,
) {
    for (_chunk_entity, _chunk, mut chunk_data, _terrain_entity, _children) in
        chunk_query.iter_mut()
    {
        if chunk_data.height_map_image_data_load_status == TerrainImageDataLoadStatus::NeedsReload {
            chunk_data.chunk_state = ChunkState::Init; // change me ?
            //chunk_data.height_map_image_data_load_status = TerrainImageDataLoadStatus::NotLoaded;

            chunk_data.height_map_image_data_load_status = TerrainImageDataLoadStatus::Loaded;
        }
    }
}

pub fn build_chunk_height_data(
    //mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,

    mut chunk_height_maps: ResMut<ChunkHeightMapResource>,

    mut chunk_query: Query<(Entity, &Chunk, &mut ChunkData, &ChildOf)>,
) {
    for (_chunk_entity, chunk, mut chunk_data, _terrain_entity) in chunk_query.iter_mut() {
        if chunk_data.height_map_image_data_load_status == TerrainImageDataLoadStatus::NotLoaded {
            let mut height_map_image = match &chunk_data.height_map_image_handle {
                Some(height_map_handle) => {
                    let height_map_loaded = asset_server.get_load_state(height_map_handle);

                    if height_map_loaded.is_some_and(|st| st.is_loaded()) {
                        images.get_mut(height_map_handle).unwrap()
                    } else {
                        continue;
                    }
                }
                None => continue,
            };

            // Bevy expands grayscale PNG16 into RGBA16. The terrain shader uses
            // texture_2d<u32>, so changing just the sampler or stride is insufficient.
            if height_map_image.texture_descriptor.format == TextureFormat::Rgba16Unorm {
                let data = height_map_image
                    .data
                    .as_mut()
                    .expect("heightmap pixel data");
                let pixels = data.len() / 8;
                for i in 0..pixels {
                    data.copy_within(i * 8..i * 8 + 2, i * 2);
                }
                data.truncate(pixels * 2);
                height_map_image.texture_descriptor.format = TextureFormat::R16Uint;
            }
            height_map_image.sampler = ImageSampler::nearest();
            let heights = HeightMapU16::load_from_image(&height_map_image)
                .unwrap_or_else(|_| panic!("invalid heightmap for chunk {}", chunk.chunk_id));
            chunk_height_maps
                .chunk_height_maps
                .insert(chunk.chunk_id, *heights);
            chunk_data.height_map_image_data_load_status = TerrainImageDataLoadStatus::Loaded;
        }
    }
}

#[derive(EntityEvent)]
pub struct TerrainImageDataNeedsReload {
    #[event_target]
    pub entity: Entity,
}

fn handle_trigger_terrain_image_data_needs_reload(
    trigger: On<TerrainImageDataNeedsReload>,

    mut chunk_data_query: Query<&mut ChunkData>,
) {
    let chunk_entity = trigger.entity;

    let Some(mut chunk_data) = chunk_data_query.get_mut(chunk_entity).ok() else {
        return;
    };

    chunk_data.height_map_image_data_load_status = TerrainImageDataLoadStatus::NeedsReload;
}

/*
const MAX_CONCURRENT_HEIGHTMAP_LOADS: usize = 1; // Limit to only one heightmap load at a time

pub fn build_chunk_height_data(
    asset_server: Res<AssetServer>,
    images: Res<Assets<Image>>,
    mut chunk_height_maps: ResMut<ChunkHeightMapResource>,
    mut chunk_query: Query<(Entity, &Chunk, &mut ChunkData, &Parent)>,
    mut num_active_loads: Local<usize>,  // Local variable to keep track of active loads
) {
    if *num_active_loads >= MAX_CONCURRENT_HEIGHTMAP_LOADS {
        // Limit exceeded, do not load any more heightmaps
        return;
    }

    for (chunk_entity, chunk, mut chunk_data, _terrain_entity) in chunk_query.iter_mut() {
        if chunk_data.height_map_image_data_load_status == TerrainImageDataLoadStatus::NotLoaded {
            let height_map_image: &Image = match &chunk_data.height_map_image_handle {
                Some(height_map_handle) => {
                    let height_map_loaded = asset_server.get_load_state(height_map_handle);
                    if height_map_loaded != Some(LoadState::Loaded) {
                        // Heightmap not loaded yet, skip this chunk
                        continue;
                    }
                    images.get(height_map_handle).unwrap()
                }
                None => continue,
            };

            let chunk_id = chunk.chunk_id;

            // Offload the heightmap loading into an async thread to avoid blocking
            let thread_pool = AsyncComputeTaskPool::get();
            let task = thread_pool.spawn(async move {
                info!("Loading height map for chunk {} from disk...", chunk_id);

                // Load heightmap in a separate thread
                let loaded_heightmap_data_result = HeightMapU16::load_from_image(height_map_image);

                match loaded_heightmap_data_result {
                    Ok(loaded_heightmap_data) => {
                        Some(loaded_heightmap_data)
                    }
                    Err(e) => {
                        println!("Error loading heightmap: {}", e);
                        None
                    }
                }
            });

            // Block on the async task completion
            if let Some(loaded_heightmap_data) = future::block_on(task) {
                chunk_height_maps
                    .chunk_height_maps
                    .insert(chunk.chunk_id, *loaded_heightmap_data);
                chunk_data.height_map_image_data_load_status = TerrainImageDataLoadStatus::Loaded;

                // Track that we've processed this load
                *num_active_loads += 1;
                if *num_active_loads >= MAX_CONCURRENT_HEIGHTMAP_LOADS {
                    // Stop further loading if we hit the max concurrent limit
                    break;
                }
            }
        }
    }

    // Reset load counter if all loads are finished
    if *num_active_loads > 0 {
        *num_active_loads = 0;
    }
}*/

/*
On initialization of terrain entity, the chunk entities should be spawned and they should just remain there forever !!!
 */

//this may lag..
pub fn build_chunk_meshes(
    mut commands: Commands,
    terrain_query: Query<(&TerrainConfig, &TerrainData)>,

    mut chunk_query: Query<(Entity, &Chunk, &mut ChunkData, &ChildOf, &Visibility)>,
    chunk_height_maps: Res<ChunkHeightMapResource>,
    mut chunk_mesh_build_task_counter_resource: ResMut<ChunkMeshBuildTaskCounterResource>,
) {
    for (chunk_entity, chunk, mut chunk_data, terrain_entity, visibility) in &mut chunk_query {
        if chunk_mesh_build_task_counter_resource.active_build_tasks
            >= MAX_CONCURRENT_CHUNK_BUILD_TASKS
        {
            break;
        }
        if chunk_data.chunk_state == ChunkState::Init {
            let Ok((terrain_config, _)) = terrain_query.get(terrain_entity.parent()) else {
                continue;
            };
            if !chunk_data.splat_texture_is_loaded {
                continue;
            }
            if visibility == Visibility::Hidden {
                //do not do the intensive calculations to build a chunk mesh until it is 'visible' -- this speeds up initial map loading
                continue;
            }

            let Some(sub_heightmap) =
                stitched_heightmap(chunk.chunk_id, terrain_config, &chunk_height_maps)
            else {
                continue;
            };
            let height_scale = terrain_config.height_scale;
            let lod_level = chunk_data.lod_level;
            let chunk_uv = Vec4::new(0., 0., 1., 1.);
            chunk_data.chunk_state = ChunkState::Building;
            let greedy = terrain_config.use_greedy_mesh;
            let task = AsyncComputeTaskPool::get().spawn(async move {
                let mesh = PreMesh::from_heightmap(&sub_heightmap, height_scale, lod_level, greedy)
                    .build();

                BuiltChunkMeshData {
                    chunk_entity_id: chunk_entity.clone(),

                    mesh,
                    chunk_uv,
                    lod_level,
                }
            });

            // Spawn new entity and add our new task as a component
            commands.spawn(MeshBuilderTask(task));

            chunk_mesh_build_task_counter_resource.active_build_tasks += 1;
        }
    }
}

pub fn finish_chunk_build_tasks(
    mut commands: Commands,
    mut chunk_build_tasks: Query<(Entity, &mut MeshBuilderTask)>,

    mut chunk_query: Query<(Entity, &Chunk, &mut ChunkData, &ChildOf)>, //&Chunk, &mut ChunkData, &Parent,

    chunk_with_children_query: Query<&Children, With<ChunkData>>,

    chunk_mesh_query: Query<Entity, With<TerrainChunkMesh>>,

    mut meshes: ResMut<Assets<Mesh>>,

    terrain_query: Query<(&TerrainData, &TerrainConfig)>,
    mut terrain_materials: ResMut<Assets<TerrainMaterialExtension>>,

    mut chunk_mesh_build_task_counter_resource: ResMut<ChunkMeshBuildTaskCounterResource>,
) {
    //chunk, mut chunk_data,  terrain_entity,

    for (entity, mut task) in &mut chunk_build_tasks {
        if let Some(built_chunk_mesh_data) = future::block_on(future::poll_once(&mut task.0)) {
            commands.entity(entity).despawn();
            chunk_mesh_build_task_counter_resource.active_build_tasks -= 1;
            let chunk_entity_id = built_chunk_mesh_data.chunk_entity_id;
            let Ok((_, _, mut chunk_data, terrain_entity)) = chunk_query.get_mut(chunk_entity_id)
            else {
                continue;
            };
            // An older worker can complete after a camera move. Never replace
            // the new mesh (or its pending request) with the old detail level.
            if chunk_data.lod_level != built_chunk_mesh_data.lod_level {
                continue;
            }
            let Ok((terrain_data, terrain_config)) = terrain_query.get(terrain_entity.parent())
            else {
                continue;
            };
            let chunk_uv = built_chunk_mesh_data.chunk_uv;
            let mesh = built_chunk_mesh_data.mesh;

            //despawn any old mesh children on this chunk
            if let Ok(chunk_children) = chunk_with_children_query.get(chunk_entity_id) {
                for child in chunk_children.iter() {
                    if chunk_mesh_query.get(child).ok().is_some() {
                        // commands.entity(child).despawn_recursive();
                        commands.entity(child).insert(DespawnMarker);
                    }
                }
            }

            let color_texture_expansion_factor = terrain_config.texture_uv_expansion_factor;

            let diffuse_texture = terrain_data.get_diffuse_texture_image().clone();
            let secondary_diffuse_texture =
                terrain_data.get_secondary_diffuse_texture_image().clone();
            let normal_texture = terrain_data.get_normal_texture_image().clone();
            let blend_height_texture = terrain_data.get_blend_height_texture_image().clone();

            let splat_map_texture = chunk_data.get_splat_texture_image().clone();
            //   let splat_strength_map_texture = chunk_data.get_splat_strength_texture_image().clone();

            let height_map_texture = chunk_data.get_height_map_texture_image().clone();

            let hsv_noise_texture = chunk_data.hsv_noise_texture.clone();
            let cel_mask_texture = chunk_data.cel_mask_texture.clone();

            let chunk_terrain_material: Handle<TerrainMaterialExtension> =
                terrain_materials.add(ExtendedMaterial {
                    base: StandardMaterial {
                        // can be used in forward or deferred mode.
                        // opaque_render_method: OpaqueRendererMethod::Auto,
                        // alpha_mode: AlphaMode::Mask(0.1),
                        reflectance: 0.05,
                        perceptual_roughness: 0.9,
                        //    specular_transmission: 0.1, //kills the depth buffer

                        // in deferred mode, only the PbrInput can be modified (uvs, color and other material properties),
                        // in forward mode, the output can also be modified after lighting is applied.
                        // see the fragment shader `extended_material.wgsl` for more info.
                        // Note: to run in deferred mode, you must also add a `DeferredPrepass` component to the camera and either
                        // change the above to `OpaqueRendererMethod::Deferred` or add the `DefaultOpaqueRendererMethod` resource.
                        ..Default::default()
                    },
                    extension: TerrainMaterial {
                        chunk_uniforms: ChunkMaterialUniforms {
                            color_texture_expansion_factor, //why wont this apply to shader properly ?
                            chunk_uv,
                        },
                        tool_preview_uniforms: ToolPreviewUniforms::default(),
                        diffuse_texture: diffuse_texture,
                        secondary_diffuse_texture: secondary_diffuse_texture,
                        normal_texture: normal_texture,
                        blend_height_texture: blend_height_texture,

                        splat_map_texture: splat_map_texture,

                        //    splat_strength_map_texture: splat_strength_map_texture,
                        hsv_noise_texture,
                        cel_mask_texture,

                        //  splat_texture: splat_texture.clone(),
                        height_map_texture: height_map_texture.clone(),
                        ..default()
                    },
                });

            let terrain_mesh_handle = meshes.add(mesh);

            //now using required_components instead of bundles
            let mesh_bundle = commands
                .spawn_empty()
                .insert((
                    Transform::from_xyz(0.0, 0.0, 0.0),
                    Mesh3d(terrain_mesh_handle),
                    MeshMaterial3d(chunk_terrain_material.clone()),
                    TerrainChunkMesh {},
                ))
                .id();

            chunk_data.material_handle = Some(chunk_terrain_material);

            let mut chunk_entity_commands = commands.get_entity(chunk_entity_id).unwrap();
            chunk_entity_commands.add_child(mesh_bundle);

            chunk_data.chunk_state = ChunkState::FullyBuilt;
        }
    }
}

pub fn update_tool_uniforms(
    terrain_chunk_mesh_query: Query<
        &MeshMaterial3d<TerrainMaterialExtension>,
        With<TerrainChunkMesh>,
    >,

    mut terrain_materials: ResMut<Assets<TerrainMaterialExtension>>,

    tool_preview_resource: Res<ToolPreviewResource>,
) {
    for mat_handle in terrain_chunk_mesh_query.iter() {
        let Some(mat) = terrain_materials.get(mat_handle) else {
            continue;
        };
        let u = &mat.extension.tool_preview_uniforms;
        if u.tool_coordinates == tool_preview_resource.tool_coordinates
            && u.tool_radius == tool_preview_resource.tool_radius
            && u.tool_color == tool_preview_resource.tool_color
        {
            continue;
        }
        if let Some(mut mat) = terrain_materials.get_mut(mat_handle) {
            mat.extension.tool_preview_uniforms.tool_coordinates =
                tool_preview_resource.tool_coordinates;
            mat.extension.tool_preview_uniforms.tool_color = tool_preview_resource.tool_color;
            mat.extension.tool_preview_uniforms.tool_radius = tool_preview_resource.tool_radius;
        }
    }
}

pub fn update_chunk_visibility(
    terrains: Query<&TerrainConfig>,
    mut chunks: Query<(&ChildOf, &GlobalTransform, &mut Visibility), With<Chunk>>,
    viewer: Query<&GlobalTransform, With<TerrainViewer>>,
) {
    let eye = viewer
        .single()
        .map_or(Vec3::ZERO, GlobalTransform::translation);
    for (parent, transform, mut visibility) in &mut chunks {
        let Ok(config) = terrains.get(parent.parent()) else {
            continue;
        };
        let min = transform.translation().xz();
        let nearest = eye.xz().clamp(min, min + config.get_chunk_dimensions());
        visibility.set_if_neq(
            if eye.xz().distance_squared(nearest) <= config.render_distance.powi(2) {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            },
        );
    }
}

fn despawn_chunks(mut commands: Commands, chunks_query: Query<Entity, With<DespawnMarker>>) {
    for ent in chunks_query.iter() {
        if let Ok(mut cmd) = commands.get_entity(ent) {
            cmd.despawn();
        }
    }
}

// outputs as R16 grayscale
/*pub fn save_chunk_height_map_to_disk<P>(
    chunk_height_data: &SubHeightMapU16, // Adjusted for direct Vec<Vec<u16>> input
    save_file_path: P,
) where
    P: AsRef<Path>,
{
    let chunk_height_data = chunk_height_data.0.clone();

    // Assuming chunk_height_data is a Vec<Vec<u16>>
    let height = chunk_height_data.len();
    let width = chunk_height_data.first().map_or(0, |row| row.len());

    // Prepare the file and writer
    let file = File::create(save_file_path).expect("Failed to create file");
    let ref mut w = BufWriter::new(file);

    // Set up the encoder. Since PNG is the format that supports 16-bit grayscale natively, we use it here.
    let mut encoder = png::Encoder::new(w, width as u32, height as u32); // Width and height of image
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Sixteen);
    let mut writer = encoder.write_header().expect("Failed to write PNG header");

    // Flatten the Vec<Vec<u16>> to a Vec<u8> for the PNG encoder
    let mut buffer: Vec<u8> = Vec::with_capacity(width * height * 2);
    for row in chunk_height_data {
        for value in row {
            buffer.extend_from_slice(&value.to_be_bytes()); // Ensure big-endian byte order
        }
    }

    // Write the image data
    writer
        .write_image_data(&buffer)
        .expect("Failed to write PNG data");
}*/
/*
pub fn save_chunk_splat_map_to_disk<P>(splat_image: &Image, save_file_path: P)
where
    P: AsRef<Path> + Clone,
{
    // Attempt to find the image in the Assets<Image> collection

    // Assuming the image format is Rgba8, which is common for splat maps
    let image_data = &splat_image.data;
    // Create an image buffer from the raw image data
    let format = splat_image.texture_descriptor.format;
    let width = splat_image.texture_descriptor.size.width;
    let height = splat_image.texture_descriptor.size.height;

    // Ensure the format is Rgba8 or adapt this code block for other formats
    if format == TextureFormat::Rgba8Unorm || format == TextureFormat::Rgba8UnormSrgb
    //   || format == TextureFormat::Rgba16Unorm
    {
        // The data in Bevy's Image type is stored in a Vec<u8>, so we can use it directly
        let img: RgbaImage = ImageBuffer::from_raw(width, height, image_data.clone())
            .expect("Failed to create image buffer");

        // Save the image to the specified file path
        img.save(&save_file_path).expect("Failed to save splat map");
        println!("saved splat image {}", save_file_path.as_ref().display());
    } else {
        eprintln!("Unsupported image format for saving: {:?}", format);
    }
}
*/

pub fn save_chunk_collision_data_to_disk<P>(serialized_collision_data: Vec<u8>, save_file_path: P)
where
    P: AsRef<Path>,
{
    match fs::write(save_file_path, serialized_collision_data) {
        Ok(_) => println!("Successfully saved collision data to file."),
        Err(e) => println!("Failed to save to file: {}", e),
    }
}

/// Build a worker-owned tile with the first column, row and corner of the
/// neighbours. Clamp at world borders; never wrap the right edge to the next row.
pub(crate) fn stitched_heightmap(
    id: u32,
    config: &TerrainConfig,
    maps: &ChunkHeightMapResource,
) -> Option<HeightMapU16> {
    let n = config.chunk_rows;
    let east = id % n + 1 < n;
    let south = id / n + 1 < n;
    let tiles = &maps.chunk_height_maps;
    let tile = tiles.get(&id)?;
    let right = if east { tiles.get(&(id + 1))? } else { tile };
    let bottom = if south { tiles.get(&(id + n))? } else { tile };
    let corner = if east && south {
        tiles.get(&(id + n + 1))?
    } else if east {
        right
    } else {
        bottom
    };
    let width = tile.first()?.len();
    let depth = tile.len();
    let x = if east { 0 } else { width.checked_sub(1)? };
    let z = if south { 0 } else { depth - 1 };
    let mut result = Vec::with_capacity(depth + 1);
    for row in 0..=depth {
        let (values, edge) = if row == depth {
            (bottom.get(z)?, corner.get(z)?)
        } else {
            (&tile[row], right.get(row)?)
        };
        if values.len() != width {
            return None;
        }
        let mut stitched = Vec::with_capacity(width + 1);
        stitched.extend_from_slice(values);
        stitched.push(*edge.get(x)?);
        result.push(stitched);
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangular_tiles_wait_for_the_diagonal_and_clamp_world_edges() {
        let config = TerrainConfig {
            chunk_rows: 2,
            ..default()
        };
        let mut maps = ChunkHeightMapResource::default();
        for id in 0..3 {
            let h = id as u16 * 10;
            maps.chunk_height_maps
                .insert(id, vec![vec![h, h + 1, h + 2], vec![h + 3, h + 4, h + 5]]);
        }
        assert!(stitched_heightmap(0, &config, &maps).is_none());
        maps.chunk_height_maps
            .insert(3, vec![vec![30, 31, 32], vec![33, 34, 35]]);
        assert_eq!(
            stitched_heightmap(0, &config, &maps).unwrap(),
            [[0, 1, 2, 10], [3, 4, 5, 13], [20, 21, 22, 30]]
        );
        assert_eq!(
            stitched_heightmap(1, &config, &maps).unwrap(),
            [[10, 11, 12, 12], [13, 14, 15, 15], [30, 31, 32, 32]]
        );
        assert_eq!(
            stitched_heightmap(3, &config, &maps).unwrap()[2],
            [33, 34, 35, 35]
        );
    }
}
