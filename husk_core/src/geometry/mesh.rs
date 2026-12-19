/// A single mesh's raw geometry, in Husk's own format independent of
/// whatever file format it was loaded from.
#[derive(Debug, Default)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    /// Texture coordinates, one per point, the way glTF and the GPU read an
    /// image: (0, 0) is the top left of the image, u goes right and v goes
    /// down. A mesh may have none (or fewer than it has points): a missing one
    /// reads as (0, 0), see `uv_at`.
    pub uvs: Vec<[f32; 2]>,
}

impl MeshData {
    /// The texture coordinates of point `vertex`: (0, 0) for a mesh that has no
    /// texture coordinates, or none for that point.
    pub fn uv_at(&self, vertex: usize) -> [f32; 2] {
        self.uvs.get(vertex).copied().unwrap_or([0.0, 0.0])
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// A cube centred on the origin with sides of length 1 (flat shaded,
    /// four vertices per face). TEMPORARY test geometry for Section 5b;
    /// real shapes arrive in Section 5c.
    pub fn unit_cube() -> MeshData {
        // (normal, u axis, v axis), with u x v = normal.
        let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
            ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
            ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
            ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ];
        let mut mesh = MeshData::default();
        for (normal, u, v) in faces {
            let base = mesh.positions.len() as u32;
            for (su, sv) in [(-0.5f32, -0.5f32), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
                mesh.positions.push([
                    normal[0] * 0.5 + u[0] * su + v[0] * sv,
                    normal[1] * 0.5 + u[1] * su + v[1] * sv,
                    normal[2] * 0.5 + u[2] * su + v[2] * sv,
                ]);
                mesh.normals.push(normal);
                mesh.uvs.push([su + 0.5, 0.5 - sv]);
            }
            mesh.indices
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_face_of_the_cube_shows_its_image_upright() {
        let mesh = MeshData::unit_cube();
        assert_eq!(mesh.uvs.len(), 24);
        for ((point, normal), uv) in mesh.positions.iter().zip(&mesh.normals).zip(&mesh.uvs) {
            // Sides: the top of the image is up. The top face has it at the
            // back, the bottom face at the front.
            let expected = if normal[1] == 0.0 {
                point[1] > 0.0
            } else if normal[1] > 0.0 {
                point[2] < 0.0
            } else {
                point[2] > 0.0
            };
            assert_eq!(uv[1] < 0.5, expected, "face {normal:?}, point {point:?}");
        }
    }
}