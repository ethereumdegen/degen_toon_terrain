use super::*;

fn area(mesh: &PreMesh) -> f32 {
    mesh.indices
        .chunks_exact(3)
        .map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from(mesh.positions[i as usize]));
            let twice = (b - a).cross(c - a).y;
            assert!(twice > 0., "degenerate or reversed triangle {t:?}");
            twice * 0.5
        })
        .sum()
}

#[test]
fn odd_rectangles_keep_complete_rims_and_decimate_the_interior() {
    for [w, d] in [[31, 23], [16, 9], [2, 3], [1, 11], [9, 1], [64, 64]] {
        for lod in [0, 1, 2, 3, 255] {
            let mesh = PreMesh::from_height_field([w, d], 1., lod, |x, z| (x - z) as f32);
            assert_eq!(area(&mesh), (w * d) as f32);
            let boundary = mesh
                .positions
                .iter()
                .filter(|[x, _, z]| *x == 0. || *z == 0. || *x == w as f32 || *z == d as f32);
            assert_eq!(boundary.count(), 2 * (w + d));
            if lod >= 2 && w == 31 {
                assert!(mesh.indices.len() < 6 * w * d / 2);
            }
        }
    }
}

#[test]
fn adjacent_lods_share_heights_and_normals_across_a_ridge() {
    let samples: Vec<_> = (0..17 * 12)
        .map(|i| ((i % 17) as f32 - 9.).powi(2) - (i / 17) as f32)
        .collect();
    let field = HeightField::new(&samples, [17, 12], 0.5);
    let edge = |mesh: PreMesh, x: f32| {
        let mut points: Vec<_> = mesh
            .positions
            .into_iter()
            .zip(mesh.normals)
            .filter_map(|([px, y, z], n)| (px == x).then_some((z, y, n)))
            .collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        points
    };
    let left = edge(field.chunk([0, 0], [9, 11], 0), 4.5);
    assert_eq!(left.len(), 12);
    assert_eq!(left, edge(field.chunk([9, 0], [7, 11], 2), 0.));
}

#[test]
fn holes_stay_open_without_refining_unrelated_chunks() {
    let field = HeightField::new(&[0.; 33 * 17], [33, 17], 1.);
    let holes = [16, 16, 33 * 15 + 31];
    let cut = field.chunk_with_holes([16, 0], [16, 16], 3, holes);
    assert_eq!(area(&cut), 254.);
    let intact = field.chunk_with_holes([0, 0], [16, 16], 3, holes);
    assert_eq!(area(&intact), 256.);
    assert!(intact.indices.len() < 256 * 3);
}

#[test]
fn file_mesh_keeps_interior_peaks_and_merges_only_flat_runs() {
    let mut tile = vec![vec![100; 10]; 8];
    tile[3][5] = 500;
    let regular = PreMesh::from_heightmap(&tile, 0.1, 0, false);
    let greedy = PreMesh::from_heightmap(&tile, 0.1, 0, true);
    assert!(greedy.indices.len() < regular.indices.len());
    assert_eq!(area(&greedy), 63.);
    assert!(
        greedy
            .indices
            .iter()
            .any(|&i| greedy.positions[i as usize] == [5., 50., 3.])
    );
    let black = vec![vec![0; 10]; 8];
    assert!(
        PreMesh::from_heightmap(&black, 0.1, 1, false)
            .indices
            .is_empty()
    );
}

#[test]
fn hysteresis_only_extends_existing_detail_on_exit() {
    let lod = |distance: f32, old| chunk_lod(distance * distance, &[10., 30.], 2., old);
    assert_eq!(lod(11., None), Some(1));
    assert_eq!(lod(11., Some(0)), Some(0));
    assert_eq!(lod(11., Some(1)), Some(1));
    assert_eq!(lod(10., Some(1)), Some(0));
    assert_eq!(lod(32., Some(1)), Some(1));
    assert_eq!(lod(32.1, Some(1)), None);
}
