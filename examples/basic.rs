//! Run from the repository root to load the sample PNG tiles and texture arrays.
use bevy::{input::mouse::AccumulatedMouseMotion, prelude::*};
use degen_toon_terrain::{
    TerrainMeshPlugin,
    terrain::{TerrainData, TerrainViewer},
    terrain_config::TerrainConfig,
};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, TerrainMeshPlugin::default()))
        .insert_resource(ClearColor(Color::srgb(0.42, 0.69, 0.91)))
        .add_systems(Startup, setup)
        .add_systems(Update, fly)
        .run();
}

fn setup(mut commands: Commands) {
    let config =
        TerrainConfig::load_from_file("assets/default_terrain/terrain_config.ron").unwrap();
    commands.spawn((config, TerrainData::new()));
    commands.spawn((
        DirectionalLight {
            illuminance: 14000.,
            ..default()
        },
        Transform::from_xyz(4., 6., 4.).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        TerrainViewer::default(),
        Transform::from_xyz(240., 108., 260.).looking_at(Vec3::new(480., 18., 520.), Vec3::Y),
    ));
}

fn fly(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    mut camera: Single<&mut Transform, With<TerrainViewer>>,
) {
    if mouse.pressed(MouseButton::Left) {
        let (yaw, pitch, _) = camera.rotation.to_euler(EulerRot::YXZ);
        camera.rotation = Quat::from_euler(
            EulerRot::YXZ,
            yaw - motion.delta.x * 0.004,
            (pitch - motion.delta.y * 0.004).clamp(-1.55, 1.55),
            0.,
        );
    }
    let axis = |a, b| (keys.pressed(a) as i8 - keys.pressed(b) as i8) as f32;
    let movement = camera.forward() * axis(KeyCode::KeyW, KeyCode::KeyS)
        + camera.right() * axis(KeyCode::KeyD, KeyCode::KeyA);
    camera.translation += movement * time.delta_secs() * 65.;
}
