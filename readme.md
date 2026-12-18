# degen_toon_terrain

`cargo add degen_toon_terrain@0.20` for Bevy 0.20.1. Choose a borrowed heightfield for procedural worlds, or use the PNG tile loader and toon material for a painted landscape.

## Procedural terrain

```rust
use degen_toon_terrain::pre_mesh::{HeightField, chunk_lod};

let heights = vec![0.0; 129 * 97]; // signed metres, row-major
let field = HeightField::new(&heights, [129, 97], 0.5);
let lod = chunk_lod(80.0_f32.powi(2), &[64., 128., 256.], 8., None);
if let Some(lod) = lod {
    let mesh = field.chunk_with_holes([64, 0], [64, 48], lod, [129 * 12 + 75]).build();
    // Add to Assets<Mesh> and place at (64 * 0.5, 0, 0).
}
```

`HeightField::new` takes sample counts. Chunk origin and size are in **cells**, so a 64×48 chunk spans 65×49 samples. `chunk` needs no mask. `chunk_with_holes` accepts global sample indices for the top-left corners of missing cells, and retains full detail only in affected chunks. The field borrows the original slice. Normals read across internal borders and all detail levels keep the full perimeter, even on odd-sized tiles. For procedural sampling without a slice, `PreMesh::from_height_field` calls your function up to one sample outside the chunk.

`chunk_lod` takes squared distance to the chunk, ascending outer radii, exit hysteresis and the previous level. `None` means outside the last radius. Use the returned level to skip rebuilding unchanged chunks. No plugin is required for geometry. Add `TerrainShaderPlugin` separately to reuse the embedded WESL lighting and sampling modules with your own material.

Run `cargo run --example procedural` for a nine-chunk valley with three detail levels and no external assets.

## File-backed terrain

From the GitHub checkout, run `cargo run --example basic`. Drag with the left mouse button to look around and use WASD to fly. The example dataset is excluded from the published package.

Add `TerrainMeshPlugin::default()` after `DefaultPlugins`. Spawn `(TerrainConfig::load_from_file(path)?, TerrainData::new())` and add `TerrainViewer` to one camera. The plugin registers the terrain shaders, loads texture arrays and builds visible chunks on the async compute pool. For painting, use `TerrainEditMode::TerrainEditable` and the messages in `edit`. The optional `physics` feature enables Avian collider export.

See `assets/default_terrain/terrain_config.ron` for the layout. Height tiles are single-channel 16-bit PNGs named `0.png`, `1.png`, … in row-major order. `height_scale` converts samples to metres. Black regions cut holes. The adjacent row, column and diagonal are shared across tiles; outer edges clamp. Splat tiles are RGBA8: R and G select two array layers, B blends from R (0) to G (255). Stack the diffuse, cliff, normal and blend-height layers vertically using `texture_image_sections` equal rows. Enable `use_greedy_mesh` to merge flat runs of interior quads.

Sample textures by Lynoc (itch.io). MIT licensed.
