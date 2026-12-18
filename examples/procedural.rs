//! Neighbouring chunks have different detail levels but share their entire rim.
use bevy::prelude::*;
use degen_toon_terrain::pre_mesh::HeightField;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .insert_resource(ClearColor(Color::srgb(0.48, 0.73, 0.94)))
        .add_systems(Startup, setup)
        .run();
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    const SIDE: usize = 127;
    let samples: Vec<_> = (0..SIDE * SIDE)
        .map(|i| {
            let x = (i % SIDE) as f32 - 63.;
            let z = (i / SIDE) as f32 - 63.;
            let ridge = x + 8. * (z * 0.08).sin();
            (ridge.abs() * 0.52 + 3. * (z * 0.17).sin() + 1.6 * (x * 0.25 + z * 0.12).cos()).max(0.)
        })
        .collect();
    let field = HeightField::new(&samples, [SIDE, SIDE], 1.);
    let mat = materials.add(StandardMaterial {
        perceptual_roughness: 1.,
        ..default()
    });
    for z in 0..3 {
        for x in 0..3 {
            let origin = [x * 42, z * 42];
            let mut mesh = field.chunk(origin, [42, 42], (2 - z) as u8).build();
            let positions = mesh
                .attribute(Mesh::ATTRIBUTE_POSITION)
                .unwrap()
                .as_float3()
                .unwrap();
            let colors: Vec<_> = positions
                .iter()
                .map(|p| match p[1] {
                    h if h > 25. => [0.85, 0.93, 1., 1.],
                    h if h > 15. => [0.26, 0.23, 0.30, 1.],
                    h if h > 3. => [0.27, 0.48, 0.21, 1.],
                    _ => [0.73, 0.60, 0.29, 1.],
                })
                .collect();
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
            commands.spawn((
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(mat.clone()),
                Transform::from_xyz(origin[0] as f32, 0., origin[1] as f32),
            ));
        }
    }
    commands.spawn((
        DirectionalLight {
            illuminance: 22000.,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-4., 6., 3.).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(78., 28., 119.).looking_at(Vec3::new(61., 9., 52.), Vec3::Y),
    ));
}
