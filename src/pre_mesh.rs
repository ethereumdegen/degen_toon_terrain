//! Indexed, Y-up heightfields with independently selectable chunk detail.
use crate::heightmap::HeightMapU16;
use bevy::{
    asset::RenderAssetUsages, mesh::Indices, prelude::*, render::render_resource::PrimitiveTopology,
};

/// Borrowed row-major heights in world units. No per-chunk height copies.
#[derive(Clone, Copy, Debug)]
pub struct HeightField<'a> {
    samples: &'a [f32],
    width: usize,
    depth: usize,
    spacing: f32,
}

impl<'a> HeightField<'a> {
    /// Dimensions are sample counts, not cell counts. Each axis needs at least two samples.
    pub fn new(samples: &'a [f32], [width, depth]: [usize; 2], spacing: f32) -> Self {
        assert!(width >= 2 && depth >= 2 && width.checked_mul(depth) == Some(samples.len()));
        assert!(spacing.is_finite() && spacing > 0.0);
        Self {
            samples,
            width,
            depth,
            spacing,
        }
    }

    /// Return a mesh relative to `origin` (in cells). Samples outside the field
    /// clamp to its edge; inside it we read across chunk boundaries for normals.
    pub fn chunk(&self, origin: [usize; 2], cells: [usize; 2], lod: u8) -> PreMesh {
        let [x, z] = origin;
        assert!(x < self.width && cells[0] < self.width - x);
        assert!(z < self.depth && cells[1] < self.depth - z);
        PreMesh::from_height_field(cells, self.spacing, lod, |dx, dz| {
            let col = x.saturating_add_signed(dx).min(self.width - 1);
            let row = z.saturating_add_signed(dz).min(self.depth - 1);
            self.samples[row * self.width + col]
        })
    }

    /// Omit sparse cells at any distance, e.g. cave mouths. Each ID is the
    /// top-left sample index `z * field_width + x` in the entire field. Only
    /// chunks containing cuts retain full resolution. Duplicate IDs are safe.
    pub fn chunk_with_holes(
        &self,
        origin: [usize; 2],
        cells: [usize; 2],
        lod: u8,
        holes: impl IntoIterator<Item = usize>,
    ) -> PreMesh {
        let [width, depth] = cells;
        let mut local = holes
            .into_iter()
            .filter_map(|id| {
                let x = (id % self.width).checked_sub(origin[0])?;
                let z = (id / self.width).checked_sub(origin[1])?;
                (x < width && z < depth).then(|| (z * width + x) * 6)
            })
            .peekable();
        if local.peek().is_none() {
            return self.chunk(origin, cells, lod);
        }
        let mut mesh = self.chunk(origin, cells, 0);
        for i in local {
            mesh.indices[i..i + 6].fill(u32::MAX);
        }
        mesh.indices.retain(|&i| i != u32::MAX);
        mesh
    }
}

/// Select the first distance band covering the nearest point of the chunk.
/// The last band is the draw distance. A previously visible band extends by
/// `hysteresis` on exit, preventing rebuilds when the viewer oscillates.
pub fn chunk_lod(
    distance_squared: f32,
    ranges: &[f32],
    hysteresis: f32,
    previous: Option<u8>,
) -> Option<u8> {
    ranges.iter().zip(0u8..).find_map(|(&range, lod)| {
        let limit = if previous.is_some_and(|old| old <= lod) {
            range + hysteresis
        } else {
            range
        };
        (distance_squared <= limit * limit).then_some(lod)
    })
}

/// CPU-side geometry. Can be constructed on a worker thread.
pub struct PreMesh {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

impl PreMesh {
    pub fn build(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs)
        .with_inserted_indices(Indices::U32(self.indices))
    }

    /// Sample a signed heightfield directly, with one sample of overlap on every
    /// side for normals. Cell counts exclude the shared final row/column.
    /// All LODs retain the full perimeter, even on partial rectangular chunks.
    pub fn from_height_field(
        cells: [usize; 2],
        spacing: f32,
        lod: u8,
        height: impl Fn(isize, isize) -> f32,
    ) -> Self {
        Self::grid(cells, spacing, lod, height, false)
    }

    pub(crate) fn from_heightmap(map: &HeightMapU16, scale: f32, lod: u8, greedy: bool) -> Self {
        let width = map[0].len() - 1;
        let depth = map.len() - 1;
        let mut mesh = Self::grid(
            [width, depth],
            1.,
            lod,
            |x, z| {
                map[z.clamp(0, depth as isize) as usize][x.clamp(0, width as isize) as usize] as f32
                    * scale
            },
            greedy,
        );
        // Black regions must also be absent from the collision mesh.
        let mut write = 0;
        for i in (0..mesh.indices.len()).step_by(3) {
            if mesh.indices[i..i + 3]
                .iter()
                .any(|&v| mesh.positions[v as usize][1] >= 8. * scale)
            {
                mesh.indices.copy_within(i..i + 3, write);
                write += 3;
            }
        }
        mesh.indices.truncate(write);
        mesh
    }

    fn grid(
        [width, depth]: [usize; 2],
        spacing: f32,
        lod: u8,
        height: impl Fn(isize, isize) -> f32,
        greedy: bool,
    ) -> Self {
        assert!(width > 0 && depth > 0 && spacing.is_finite() && spacing > 0.);
        // Spread any remainder across the grid. Every fan needs an integer
        // interior sample, so never leave a final one-cell strip.
        let coarse = lod > 0 && width > 1 && depth > 1;
        let divisions = |n: usize| {
            if coarse {
                n.checked_shr(lod.into()).unwrap_or(0).max(1)
            } else {
                n
            }
        };
        let (nx, nz) = (divisions(width), divisions(depth));
        let fans = if coarse {
            nx * nz - nx.saturating_sub(2) * nz.saturating_sub(2)
        } else {
            0
        };
        let rim = 2 * (width - nx + depth - nz);
        let vertices = (nx + 1) * (nz + 1) + fans + rim;
        assert!(vertices <= u32::MAX as usize);
        let mut mesh = Self {
            positions: Vec::with_capacity(vertices),
            normals: Vec::with_capacity(vertices),
            uvs: Vec::with_capacity(vertices),
            indices: Vec::with_capacity(6 * (nx * nz + fans) + 3 * rim),
        };
        let mut vertex = |x: usize, z: usize| {
            let id = mesh.positions.len() as u32;
            mesh.uvs
                .push([x as f32 / width as f32, z as f32 / depth as f32]);
            let (x, z) = (x as isize, z as isize);
            mesh.positions
                .push([x as f32 * spacing, height(x, z), z as f32 * spacing]);
            let normal = Vec3::new(
                height(x - 1, z) - height(x + 1, z),
                2.0 * spacing,
                height(x, z - 1) - height(x, z + 1),
            );
            mesh.normals.push(normal.normalize().to_array());
            id
        };
        let col = |i| i * width / nx;
        let row = |i| i * depth / nz;
        for z in 0..=nz {
            for x in 0..=nx {
                vertex(col(x), row(z));
            }
        }
        for z in 0..nz {
            for x in 0..nx {
                let a = (z * (nx + 1) + x) as u32;
                let b = a + nx as u32 + 1;
                let (c, d) = (b + 1, a + 1);
                if !coarse || (x > 0 && z > 0 && x + 1 < nx && z + 1 < nz) {
                    mesh.indices.extend([a, b, d, b, c, d]);
                    continue;
                }
                let (x0, x1) = (col(x), col(x + 1));
                let (z0, z1) = (row(z), row(z + 1));
                let center = vertex((x0 + x1) / 2, (z0 + z1) / 2);
                let mut prev = a;
                let mut edge = |next| {
                    mesh.indices.extend([prev, next, center]);
                    prev = next;
                };
                if x == 0 {
                    for i in z0 + 1..z1 {
                        edge(vertex(x0, i));
                    }
                }
                edge(b);
                if z + 1 == nz {
                    for i in x0 + 1..x1 {
                        edge(vertex(i, z1));
                    }
                }
                edge(c);
                if x + 1 == nx {
                    for i in (z0 + 1..z1).rev() {
                        edge(vertex(x1, i));
                    }
                }
                edge(d);
                if z == 0 {
                    for i in (x0 + 1..x1).rev() {
                        edge(vertex(i, z0));
                    }
                }
                edge(a);
            }
        }
        if greedy {
            mesh.merge_flat_runs(nx + 1);
        }
        mesh
    }

    // Merge adjacent horizontal quads only inside the chunk. Never erase a
    // shared boundary vertex or a fan; their neighbours may use another LOD.
    fn merge_flat_runs(&mut self, columns: usize) {
        let mut write = 0;
        let mut run_end = None;
        let mut i = 0;
        while i < self.indices.len() {
            let a = self.indices[i];
            let b = a + columns as u32;
            let quad = [a, b, a + 1, b, b + 1, a + 1];
            if self.indices[i..].starts_with(&quad)
                && a as usize >= columns
                && self.uvs[b as usize][1] < 1.
                && [b, a + 1, b + 1]
                    .iter()
                    .all(|&v| self.positions[v as usize][1] == self.positions[a as usize][1])
            {
                if run_end == Some(a) {
                    self.indices[write - 4] = a + 1;
                    self.indices[write - 2] = b + 1;
                    self.indices[write - 1] = a + 1;
                } else {
                    self.indices.copy_within(i..i + 6, write);
                    write += 6;
                }
                run_end = Some(a + 1);
                i += 6;
            } else {
                run_end = None;
                self.indices.copy_within(i..i + 3, write);
                write += 3;
                i += 3;
            }
        }
        self.indices.truncate(write);
    }
}

#[cfg(test)]
mod tests;
