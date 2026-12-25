//! An editable view of a mesh: points that share a position are welded, and
//! every face corner keeps its own normal and texture coordinates.
//! `MeshData` stays the form the renderer, project file and skinning read.

use std::collections::HashMap;

use super::mesh::MeshData;

/// Points closer than this share of the mesh's size are one point.
const WELD_TOLERANCE: f32 = 1.0e-5;

/// One corner of a face.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corner {
    /// Index into `EditMesh::points`.
    pub point: u32,
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// The `MeshData` vertex this corner came from, to carry weights over.
    pub source: u32,
}

/// A face, corners in winding order. Triangles when built from `MeshData`.
#[derive(Debug, Clone, Default)]
pub struct Face {
    pub corners: Vec<Corner>,
}

/// An edge between two points, with the faces that use it.
#[derive(Debug, Clone)]
pub struct Edge {
    pub points: [u32; 2],
    pub faces: Vec<u32>,
}

#[derive(Debug, Default)]
pub struct EditMesh {
    pub points: Vec<[f32; 3]>,
    pub faces: Vec<Face>,
}

impl EditMesh {
    /// Welds `mesh` into points and faces. A triangle that welds down to a
    /// line or a point covers no area and is left out.
    pub fn from_mesh_data(mesh: &MeshData) -> EditMesh {
        let tolerance = (extent_of(&mesh.positions) * WELD_TOLERANCE).max(f32::MIN_POSITIVE);
        let cell = |p: [f32; 3]| p.map(|c| (c / tolerance).floor() as i64);
        let mut grid: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
        let mut points: Vec<[f32; 3]> = Vec::new();
        let mut point_of = Vec::with_capacity(mesh.positions.len());

        for &position in &mesh.positions {
            let home = cell(position);
            let mut found = None;
            'search: for x in -1..=1 {
                for y in -1..=1 {
                    for z in -1..=1 {
                        let key = [
                            home[0].saturating_add(x),
                            home[1].saturating_add(y),
                            home[2].saturating_add(z),
                        ];
                        for &id in grid.get(&key).into_iter().flatten() {
                            if distance(points[id as usize], position) <= tolerance {
                                found = Some(id);
                                break 'search;
                            }
                        }
                    }
                }
            }
            let id = found.unwrap_or_else(|| {
                let id = points.len() as u32;
                points.push(position);
                grid.entry(home).or_default().push(id);
                id
            });
            point_of.push(id);
        }

        let mut faces = Vec::with_capacity(mesh.triangle_count());
        for triangle in mesh.indices.chunks_exact(3) {
            let corners: Vec<Corner> = triangle
                .iter()
                .map(|&v| Corner {
                    point: point_of[v as usize],
                    normal: mesh.normals.get(v as usize).copied().unwrap_or([0.0; 3]),
                    uv: mesh.uv_at(v as usize),
                    source: v,
                })
                .collect();
            let (a, b, c) = (corners[0].point, corners[1].point, corners[2].point);
            if a != b && b != c && c != a {
                faces.push(Face { corners });
            }
        }
        EditMesh { points, faces }
    }

    /// Back to `MeshData`. Corners share a vertex only when point, normal and
    /// texture coordinates all match. The second value gives, for each new
    /// vertex, the old vertex it came from.
    pub fn to_mesh_data(&self) -> (MeshData, Vec<u32>) {
        // Adding 0.0 turns -0.0 into 0.0, so the two compare as equal.
        let bits = |x: f32| (x + 0.0).to_bits();
        let mut mesh = MeshData::default();
        let mut origin = Vec::new();
        let mut seen: HashMap<(u32, [u32; 3], [u32; 2]), u32> = HashMap::new();

        for face in &self.faces {
            let ids: Vec<u32> = face
                .corners
                .iter()
                .map(|c| {
                    *seen
                        .entry((c.point, c.normal.map(bits), c.uv.map(bits)))
                        .or_insert_with(|| {
                            let id = mesh.positions.len() as u32;
                            mesh.positions.push(self.points[c.point as usize]);
                            mesh.normals.push(c.normal);
                            mesh.uvs.push(c.uv);
                            origin.push(c.source);
                            id
                        })
                })
                .collect();
            // A fan, correct for triangles and convex faces.
            for i in 1..ids.len().saturating_sub(1) {
                mesh.indices.extend_from_slice(&[ids[0], ids[i], ids[i + 1]]);
            }
        }
        (mesh, origin)
    }

    /// Every edge once, in the order the faces first use them.
    pub fn edges(&self) -> Vec<Edge> {
        let mut edges: Vec<Edge> = Vec::new();
        let mut index: HashMap<[u32; 2], usize> = HashMap::new();
        for (f, face) in self.faces.iter().enumerate() {
            let n = face.corners.len();
            for i in 0..n {
                let a = face.corners[i].point;
                let b = face.corners[(i + 1) % n].point;
                let points = [a.min(b), a.max(b)];
                let at = *index.entry(points).or_insert_with(|| {
                    edges.push(Edge { points, faces: Vec::new() });
                    edges.len() - 1
                });
                edges[at].faces.push(f as u32);
            }
        }
        edges
    }

    /// The direction a face points (Newell's method), or zero with no area.
    pub fn face_normal(&self, face: usize) -> [f32; 3] {
        let n = self.newell(face);
        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if length > 0.0 {
            n.map(|c| c / length)
        } else {
            [0.0; 3]
        }
    }

    pub fn face_area(&self, face: usize) -> f32 {
        let n = self.newell(face);
        0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
    }

    fn newell(&self, face: usize) -> [f32; 3] {
        let corners = &self.faces[face].corners;
        let mut n = [0.0f32; 3];
        for i in 0..corners.len() {
            let p = self.points[corners[i].point as usize];
            let q = self.points[corners[(i + 1) % corners.len()].point as usize];
            n[0] += (p[1] - q[1]) * (p[2] + q[2]);
            n[1] += (p[2] - q[2]) * (p[0] + q[0]);
            n[2] += (p[0] - q[0]) * (p[1] + q[1]);
        }
        n
    }

    /// Groups of faces joined across edges whose texture coordinates match at
    /// both ends (Blender's rule for UV islands).
    pub fn uv_islands(&self) -> Vec<Vec<u32>> {
        let uv_of = |f: u32, point: u32| {
            self.faces[f as usize]
                .corners
                .iter()
                .find(|c| c.point == point)
                .map(|c| c.uv)
        };
        let mut parent: Vec<u32> = (0..self.faces.len() as u32).collect();
        fn root(parent: &mut [u32], mut f: u32) -> u32 {
            while parent[f as usize] != f {
                parent[f as usize] = parent[parent[f as usize] as usize];
                f = parent[f as usize];
            }
            f
        }
        for edge in self.edges() {
            for (i, &a) in edge.faces.iter().enumerate() {
                for &b in &edge.faces[i + 1..] {
                    if edge.points.iter().all(|&p| uv_of(a, p) == uv_of(b, p)) {
                        let (x, y) = (root(&mut parent, a), root(&mut parent, b));
                        parent[x as usize] = y;
                    }
                }
            }
        }
        let mut islands: Vec<Vec<u32>> = Vec::new();
        let mut slot: HashMap<u32, usize> = HashMap::new();
        for f in 0..self.faces.len() as u32 {
            let r = root(&mut parent, f);
            let at = *slot.entry(r).or_insert_with(|| {
                islands.push(Vec::new());
                islands.len() - 1
            });
            islands[at].push(f);
        }
        islands
    }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The diagonal of the box around the points.
fn extent_of(points: &[[f32; 3]]) -> f32 {
    let mut low = [f32::MAX; 3];
    let mut high = [f32::MIN; 3];
    for p in points {
        for i in 0..3 {
            low[i] = low[i].min(p[i]);
            high[i] = high[i].max(p[i]);
        }
    }
    if points.is_empty() {
        0.0
    } else {
        distance(low, high)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> EditMesh {
        EditMesh::from_mesh_data(&MeshData::unit_cube())
    }

    #[test]
    fn the_cube_welds_to_one_closed_surface() {
        let mesh = cube();
        let edges = mesh.edges();
        assert_eq!(mesh.points.len(), 8);
        assert_eq!(mesh.faces.len(), 12);
        assert_eq!(edges.len(), 18);
        assert!(edges.iter().all(|e| e.faces.len() == 2));
    }

    #[test]
    fn a_round_trip_keeps_every_corner() {
        let before = MeshData::unit_cube();
        let (after, origin) = cube().to_mesh_data();
        assert_eq!(after.positions.len(), 24);
        assert_eq!(origin.len(), 24);
        assert_eq!(after.indices.len(), before.indices.len());
        for (&a, &b) in after.indices.iter().zip(&before.indices) {
            let (a, b) = (a as usize, b as usize);
            assert_eq!(after.positions[a], before.positions[b]);
            assert_eq!(after.normals[a], before.normals[b]);
            assert_eq!(after.uvs[a], before.uvs[b]);
            assert_eq!(origin[a] as usize, b);
        }
    }

    #[test]
    fn a_new_uv_on_one_corner_splits_that_vertex() {
        let mut mesh = cube();
        mesh.faces[0].corners[0].uv = [0.25, 0.25];
        let (after, origin) = mesh.to_mesh_data();
        assert_eq!(after.positions.len(), 25);
        assert_eq!(origin.iter().filter(|&&o| o == 0).count(), 2);
    }

    #[test]
    fn each_cube_side_is_its_own_island() {
        let islands = cube().uv_islands();
        assert_eq!(islands.len(), 6);
        assert!(islands.iter().all(|i| i.len() == 2));
    }

    #[test]
    fn faces_point_outwards_with_half_a_unit_of_area() {
        let mesh = cube();
        for f in 0..mesh.faces.len() {
            let normal = mesh.faces[f].corners[0].normal;
            assert_eq!(mesh.face_normal(f), normal);
            assert!((mesh.face_area(f) - 0.5).abs() < 1.0e-6);
        }
    }

    #[test]
    fn a_triangle_with_no_area_is_left_out() {
        let mut data = MeshData::unit_cube();
        data.indices.extend_from_slice(&[0, 0, 1]);
        assert_eq!(EditMesh::from_mesh_data(&data).faces.len(), 12);
    }
}