//! Automatic UV unwraps, adapted from Blender's `uvedit_unwrap_ops.cc` and
//! the L-packer in `uv_pack.cc` (GPL-2.0-or-later). Y is up and v goes down.

use std::f32::consts::{PI, TAU};

use super::editmesh::EditMesh;
use super::mesh::MeshData;

/// Blender's default for the largest angle one projection covers.
const SMART_ANGLE: f32 = 66.0;
/// Space around each island, as a share of the packed layout.
const MARGIN: f32 = 0.005;

type V3 = [f32; 3];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Unwrap {
    Smart,
    Box,
    Cylinder,
    Sphere,
    Planar,
}

/// Gives `mesh` new texture coordinates. Vertices are split where needed; the
/// second value gives each new vertex's old one, to carry weights over.
pub fn unwrap(mesh: &MeshData, method: Unwrap) -> (MeshData, Vec<u32>) {
    let mut edit = EditMesh::from_mesh_data(mesh);
    match method {
        Unwrap::Smart => smart(&mut edit),
        Unwrap::Box => boxed(&mut edit),
        Unwrap::Planar => planar(&mut edit),
        Unwrap::Cylinder => round(&mut edit, false),
        Unwrap::Sphere => round(&mut edit, true),
    }
    edit.to_mesh_data()
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(a: V3) -> V3 {
    let length = dot(a, a).sqrt();
    if length > 0.0 {
        a.map(|c| c / length)
    } else {
        a
    }
}

/// The image's right and up directions when looking against `normal`.
fn basis(n: V3) -> (V3, V3) {
    // Straight up or down: the top of the image is at the back or the front.
    if n[0].abs() < 1.0e-4 && n[2].abs() < 1.0e-4 {
        return ([1.0, 0.0, 0.0], [0.0, 0.0, if n[1] < 0.0 { 1.0 } else { -1.0 }]);
    }
    let right = unit([n[2], 0.0, -n[0]]);
    let up = [
        n[1] * right[2] - n[2] * right[1],
        n[2] * right[0] - n[0] * right[2],
        n[0] * right[1] - n[1] * right[0],
    ];
    (right, up)
}

/// The middle of the mesh's box and the box's size.
fn bounds(mesh: &EditMesh) -> (V3, V3) {
    let mut low = [f32::MAX; 3];
    let mut high = [f32::MIN; 3];
    for p in &mesh.points {
        for i in 0..3 {
            low[i] = low[i].min(p[i]);
            high[i] = high[i].max(p[i]);
        }
    }
    if mesh.points.is_empty() {
        return ([0.0; 3], [0.0; 3]);
    }
    (
        std::array::from_fn(|i| (low[i] + high[i]) * 0.5),
        std::array::from_fn(|i| high[i] - low[i]),
    )
}

/// Flattens one face onto the plane facing `normal`, `size` units to an image.
fn project(mesh: &mut EditMesh, face: usize, normal: V3, centre: V3, size: f32) {
    let (right, up) = basis(normal);
    for c in &mut mesh.faces[face].corners {
        let p = mesh.points[c.point as usize];
        let p: V3 = std::array::from_fn(|i| p[i] - centre[i]);
        c.uv = [0.5 + dot(p, right) / size, 0.5 - dot(p, up) / size];
    }
}

/// Each face from the closest of the six sides. Opposite sides share the
/// image, and the longest side of the mesh spans it once.
fn boxed(mesh: &mut EditMesh) {
    let (centre, size) = bounds(mesh);
    let size = size[0].max(size[1]).max(size[2]).max(f32::MIN_POSITIVE);
    for f in 0..mesh.faces.len() {
        let n = mesh.face_normal(f);
        let mut axis = 0;
        for i in 1..3 {
            if n[i].abs() > n[axis].abs() {
                axis = i;
            }
        }
        let mut side = [0.0; 3];
        side[axis] = 1.0f32.copysign(n[axis]);
        project(mesh, f, side, centre, size);
    }
}

/// The whole mesh flattened along its thinnest direction.
fn planar(mesh: &mut EditMesh) {
    let (centre, size) = bounds(mesh);
    let (axis, normal) = if size[1] <= size[0] && size[1] <= size[2] {
        (1, [0.0, 1.0, 0.0])
    } else if size[2] <= size[0] {
        (2, [0.0, 0.0, 1.0])
    } else {
        (0, [1.0, 0.0, 0.0])
    };
    let span = (0..3)
        .filter(|&i| i != axis)
        .map(|i| size[i])
        .fold(f32::MIN_POSITIVE, f32::max);
    for f in 0..mesh.faces.len() {
        project(mesh, f, normal, centre, span);
    }
}

/// Wrapped around the up axis, the join at the back.
fn round(mesh: &mut EditMesh, sphere: bool) {
    let (centre, size) = bounds(mesh);
    let height = size[1].max(f32::MIN_POSITIVE);
    let thin = size[0].max(size[1]).max(size[2]) * 1.0e-4;
    // Whole images round the side, so squares stay square and the join matches.
    let around = TAU * (size[0].max(size[2]) * 0.5).max(f32::MIN_POSITIVE);
    let repeats = if sphere {
        2.0
    } else {
        (around / height).round().max(1.0)
    };
    for face in &mut mesh.faces {
        let mut on_axis = Vec::new();
        for (i, c) in face.corners.iter_mut().enumerate() {
            let p = mesh.points[c.point as usize];
            let [x, y, z]: V3 = std::array::from_fn(|k| p[k] - centre[k]);
            let out = (x * x + z * z).sqrt();
            c.uv = [
                x.atan2(z) / TAU + 0.5,
                if sphere {
                    1.0 - out.atan2(-y) / PI
                } else {
                     0.5 - y * repeats / around
                },
            ];
            if out <= thin {
                on_axis.push(i);
            }
        }
        // A face over the join: move its low side past 1 so it stays whole.
        let off_axis = |i: &usize| !on_axis.contains(i);
        let us: Vec<f32> = (0..face.corners.len())
            .filter(off_axis)
            .map(|i| face.corners[i].uv[0])
            .collect();
        let high = us.iter().copied().fold(f32::MIN, f32::max);
        let mut sum = 0.0;
        for i in (0..face.corners.len()).filter(off_axis) {
            if high - face.corners[i].uv[0] > 0.5 {
                face.corners[i].uv[0] += 1.0;
            }
            sum += face.corners[i].uv[0];
        }
        // A pole has no angle of its own: it takes the middle of the others.
        for &i in &on_axis {
            if !us.is_empty() {
             face.corners[i].uv[0] = sum / us.len() as f32;
            }
        }
        for c in &mut face.corners {
            c.uv[0] *= repeats;
        }
    }
}

/// The directions Smart UV Project flattens along.
fn smart_directions(normals: &[V3], by_area: &[usize]) -> Vec<V3> {
    let angle = SMART_ANGLE.to_radians();
    let (near, far) = ((angle * 0.5).cos(), angle.cos());
    let mut left: Vec<usize> = by_area.to_vec();
    let mut directions: Vec<V3> = Vec::new();
    let mut seed = match left.first() {
        Some(&f) => normals[f],
        None => return directions,
    };
    loop {
        let mut sum = [0.0; 3];
        left.retain(|&f| {
            let take = dot(normals[f], seed) > near;
            if take {
                sum = std::array::from_fn(|i| sum[i] + normals[f][i]);
            }
            !take
        });
        directions.push(unit(if sum == [0.0; 3] { seed } else { sum }));
        // Next, the face furthest from every direction so far.
        let mut worst = (far, None);
        for &f in &left {
            let best = directions
                .iter()
                .map(|&d| dot(normals[f], d))
                .fold(f32::MIN, f32::max);
            if best < worst.0 {
                worst = (best, Some(f));
            }
        }
        match worst.1 {
            Some(f) => seed = normals[f],
            None => return directions,
        }
    }
}

fn smart(mesh: &mut EditMesh) {
    let count = mesh.faces.len();
    let normals: Vec<V3> = (0..count).map(|f| mesh.face_normal(f)).collect();
    let areas: Vec<f32> = (0..count).map(|f| mesh.face_area(f)).collect();
    let mut by_area: Vec<usize> = (0..count).collect();
    by_area.sort_by(|&a, &b| areas[b].total_cmp(&areas[a]));
    let directions = smart_directions(&normals, &by_area);

    let (centre, size) = bounds(mesh);
    let size = size[0].max(size[1]).max(size[2]).max(f32::MIN_POSITIVE);
    for f in 0..count {
        let mut group = 0;
        for (i, &d) in directions.iter().enumerate() {
            if dot(normals[f], d) > dot(normals[f], directions[group]) {
                group = i;
            }
        }
        project(mesh, f, directions[group], centre, size);
        // Keeps different groups from reading as one island before packing.
        for c in &mut mesh.faces[f].corners {
            c.uv[0] += 4.0 * group as f32;
        }
    }
    pack(mesh);
}

/// Moves the islands into the image without turning them, all scaled alike.
fn pack(mesh: &mut EditMesh) {
    let mut boxes: Vec<([f32; 2], [f32; 2], Vec<u32>)> = mesh
        .uv_islands()
        .into_iter()
        .map(|faces| {
            let mut low = [f32::MAX; 2];
            let mut high = [f32::MIN; 2];
            for &f in &faces {
                for c in &mesh.faces[f as usize].corners {
                    for i in 0..2 {
                        low[i] = low[i].min(c.uv[i]);
                        high[i] = high[i].max(c.uv[i]);
                    }
                }
            }
            (low, [high[0] - low[0], high[1] - low[1]], faces)
        })
        .collect();
    let longest = |s: [f32; 2]| s[0].max(s[1]);
    boxes.sort_by(|a, b| longest(b.1).total_cmp(&longest(a.1)));
    let margin = MARGIN * boxes.iter().map(|b| b.1[0] * b.1[1]).sum::<f32>().sqrt();

    // Boxes fill an L around what is already placed: up one side, then along
    // the other, whichever keeps the whole closer to square.
    let (mut wide, mut tall) = (0.0f32, 0.0f32);
    let (mut u, mut v, mut upward) = (0.0f32, 0.0f32, false);
    let mut places = Vec::with_capacity(boxes.len());
    for (_, size, _) in &boxes {
        let (w, h) = (size[0] + 2.0 * margin, size[1] + 2.0 * margin);
        let full = if upward { tall < v + h } else { wide < u + w };
        if full {
            upward = wide < tall;
            (u, v) = if upward { (wide, 0.0) } else { (0.0, tall) };
        }
        places.push([u + margin, v + margin]);
        if upward {
            v += h;
            wide = wide.max(u + w);
            tall = tall.max(v);
        } else {
            u += w;
            tall = tall.max(v + h);
            wide = wide.max(u);
        }
    }
    let scale = 1.0 / wide.max(tall).max(f32::MIN_POSITIVE);
    for ((low, _, faces), place) in boxes.iter().zip(places) {
        for &f in faces {
            for c in &mut mesh.faces[f as usize].corners {
                c.uv = std::array::from_fn(|i| (c.uv[i] - low[i] + place[i]) * scale);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ball() -> MeshData {
        let (rings, around) = (8, 12);
        let mut mesh = MeshData::default();
        for r in 0..=rings {
            let polar = PI * r as f32 / rings as f32;
            for a in 0..=around {
                let turn = TAU * a as f32 / around as f32;
                let p = [polar.sin() * turn.sin(), polar.cos(), polar.sin() * turn.cos()];
                mesh.positions.push(p);
                mesh.normals.push(p);
            }
        }
        for r in 0..rings {
            for a in 0..around {
                let i = r * (around + 1) + a;
                let j = i + around + 1;
                mesh.indices.extend_from_slice(&[i, j, j + 1, i, j + 1, i + 1]);
            }
        }
        mesh
    }

    #[test]
    fn a_box_unwrap_of_the_cube_matches_its_own_uvs() {
        let cube = MeshData::unit_cube();
        let (after, origin) = unwrap(&cube, Unwrap::Box);
        assert_eq!(after.positions.len(), 24);
        for (uv, &o) in after.uvs.iter().zip(&origin) {
            let old = cube.uvs[o as usize];
            assert!((uv[0] - old[0]).abs() < 1.0e-5 && (uv[1] - old[1]).abs() < 1.0e-5);
        }
    }

    #[test]
    fn a_smart_unwrap_of_the_cube_packs_six_squares_apart() {
        let (after, _) = unwrap(&MeshData::unit_cube(), Unwrap::Smart);
        assert!(after.uvs.iter().flatten().all(|&c| (0.0..=1.0).contains(&c)));
        let edit = EditMesh::from_mesh_data(&after);
        let boxes: Vec<[f32; 4]> = edit
            .uv_islands()
            .iter()
            .map(|island| {
                let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                for &f in island {
                    for c in &edit.faces[f as usize].corners {
                        b = [
                            b[0].min(c.uv[0]),
                            b[1].min(c.uv[1]),
                            b[2].max(c.uv[0]),
                            b[3].max(c.uv[1]),
                        ];
                    }
                }
                b
            })
            .collect();
        assert_eq!(boxes.len(), 6);
        for (i, a) in boxes.iter().enumerate() {
            assert!((a[2] - a[0] - (a[3] - a[1])).abs() < 1.0e-5);
            for b in &boxes[i + 1..] {
                assert!(a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1]);
            }
        }
    }

    #[test]
    fn no_face_is_stretched_across_the_join() {
        for method in [Unwrap::Sphere, Unwrap::Cylinder] {
            let (after, _) = unwrap(&ball(), method);
            for t in after.indices.chunks_exact(3) {
                let us: Vec<f32> = t.iter().map(|&i| after.uvs[i as usize][0]).collect();
                let low = us.iter().copied().fold(f32::MAX, f32::min);
                let high = us.iter().copied().fold(f32::MIN, f32::max);
                 assert!(high - low < 0.3, "{method:?} {us:?}");
            }
        }
    }

    #[test]
    fn every_method_survives_an_empty_mesh() {
        use Unwrap::*;
        for method in [Smart, Box, Cylinder, Sphere, Planar] {
            assert!(unwrap(&MeshData::default(), method).0.positions.is_empty());
        }
    }
}