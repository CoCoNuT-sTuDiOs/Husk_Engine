use super::mesh::MeshData;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// A flat square lying in the XZ plane, centred on the origin, facing up
/// (+Y), with sides of length `size`.
pub fn plane(size: f32) -> MeshData {
    let h = size * 0.5;
    MeshData {
        positions: vec![[-h, 0.0, -h], [-h, 0.0, h], [h, 0.0, -h], [h, 0.0, h]],
        normals: vec![[0.0, 1.0, 0.0]; 4],
        indices: vec![0, 1, 2, 1, 3, 2],
        uvs: vec![[0.0, 0.0], [0.0, 1.0], [1.0, 0.0], [1.0, 1.0]],
    }
}

pub fn capsule(radius: f32, cylinder_height: f32, segments: u32, rings: u32) -> MeshData {
    let segments = segments.max(3);
    let rings = rings.max(2);
    let half = cylinder_height * 0.5;
    let row_len = segments + 1;
    let mut mesh = MeshData::default();

    for hemisphere in 0..2 {
        for step in 0..=rings {
            let t = step as f32 / rings as f32 * FRAC_PI_2;
            let (theta, centre_y) = if hemisphere == 0 {
                (t, half)
            } else {
                (FRAC_PI_2 + t, -half)
            };
            for s in 0..=segments {
                let phi = s as f32 / segments as f32 * TAU;
                let n = [
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                ];
                mesh.positions
                .push([radius * n[0], centre_y + radius * n[1], radius * n[2]]);
                // Down the image by how far along the capsule's outline the row is.
                let along = if hemisphere == 0 {
                    radius * t
                } else {
                    FRAC_PI_2 * radius + cylinder_height + radius * t
                };
                mesh.uvs.push([
                    1.0 - s as f32 / segments as f32,
                    along / (PI * radius + cylinder_height).max(1e-6),
                ]);
                mesh.normals.push(n);
            }
        }
    }

    let rows = 2 * (rings + 1);
    for row in 0..rows - 1 {
        for s in 0..segments {
            let a = row * row_len + s;
            let b = a + 1;
            let c = a + row_len;
            let d = c + 1;
            mesh.indices.extend_from_slice(&[a, b, d, a, d, c]);
        }
    }
    mesh
}

pub fn torus(
    major_radius: f32,
    minor_radius: f32,
    major_segments: u32,
    minor_segments: u32,
) -> MeshData {
    let major_segments = major_segments.max(3);
    let minor_segments = minor_segments.max(3);
    let row_len = minor_segments + 1;
    let mut mesh = MeshData::default();

    for i in 0..=major_segments {
        let u = i as f32 / major_segments as f32 * TAU;
        for j in 0..=minor_segments {
            let v = j as f32 / minor_segments as f32 * TAU;
            let n = [v.cos() * u.cos(), v.sin(), v.cos() * u.sin()];
            let ring = major_radius + minor_radius * v.cos();
            mesh.positions
            .push([ring * u.cos(), minor_radius * v.sin(), ring * u.sin()]);
            mesh.uvs.push([
                i as f32 / major_segments as f32,
                j as f32 / minor_segments as f32,
            ]);
            mesh.normals.push(n);
        }
    }

    for i in 0..major_segments {
        for j in 0..minor_segments {
            let a = i * row_len + j;
            let b = a + 1;
            let c = a + row_len;
            let d = c + 1;
            mesh.indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    mesh
}


/// A sphere centred on the origin. `segments` slices go around the Y
/// axis and `rings` bands run from pole to pole.
pub fn sphere(radius: f32, segments: u32, rings: u32) -> MeshData {
    let segments = segments.max(3);
    let rings = rings.max(2);
    let row_len = segments + 1;
    let mut mesh = MeshData::default();

    for step in 0..=rings {
        let theta = step as f32 / rings as f32 * PI;
        for s in 0..=segments {
            let phi = s as f32 / segments as f32 * TAU;
            let n = [
                theta.sin() * phi.cos(),
                theta.cos(),
                theta.sin() * phi.sin(),
            ];
            mesh.positions
            .push([radius * n[0], radius * n[1], radius * n[2]]);
            mesh.uvs.push([1.0 - s as f32 / segments as f32, step as f32 / rings as f32]);
            mesh.normals.push(n);
        }
    }

    for row in 0..rings {
        for s in 0..segments {
            let a = row * row_len + s;
            let b = a + 1;
            let c = a + row_len;
            let d = c + 1;
            mesh.indices.extend_from_slice(&[a, b, d, a, d, c]);
        }
    }
    mesh
}

/// Adds one flat-shaded triangle whose front faces away from `inside` (a
/// point inside the solid it belongs to), turning it round if needed.
fn push_flat_triangle(
    mesh: &mut MeshData,
    a: glam::Vec3,
    b: glam::Vec3,
    c: glam::Vec3,
    inside: glam::Vec3,
) {
    let mut normal = (b - a).cross(c - a).normalize_or_zero();
    let (b, c) = if normal.dot(a - inside) < 0.0 {
        normal = -normal;
        (c, b)
    } else {
        (b, c)
    };
    let base = mesh.positions.len() as u32;
    for point in [a, b, c] {
        mesh.positions.push(point.to_array());
        mesh.normals.push(normal.to_array());
        mesh.uvs.push([0.0, 0.0]);
    }
    mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
}

/// Two flat-shaded triangles for the quad a, b, c, d (in order around it).
fn push_flat_quad(
    mesh: &mut MeshData,
    a: glam::Vec3,
    b: glam::Vec3,
    c: glam::Vec3,
    d: glam::Vec3,
    inside: glam::Vec3,
) {
    push_flat_triangle(mesh, a, b, c, inside);
    push_flat_triangle(mesh, a, c, d, inside);
}

/// Adds a flat disc of `radius` at height `y`, facing up (+Y) or down (-Y).
fn push_disc(mesh: &mut MeshData, radius: f32, y: f32, segments: u32, up: bool) {
    let normal = if up { [0.0, 1.0, 0.0] } else { [0.0, -1.0, 0.0] };
    let centre = mesh.positions.len() as u32;
    mesh.positions.push([0.0, y, 0.0]);
    mesh.uvs.push([0.5, 0.5]);
    mesh.normals.push(normal);
    for s in 0..=segments {
        let phi = s as f32 / segments as f32 * TAU;
        mesh.positions.push([radius * phi.cos(), y, radius * phi.sin()]);
        mesh.uvs.push([
            0.5 + 0.5 * phi.cos(),
            if up {
                0.5 + 0.5 * phi.sin()
            } else {
                0.5 - 0.5 * phi.sin()
            },
        ]);
        mesh.normals.push(normal);
    }
    for s in 0..segments {
        let p0 = centre + 1 + s;
        let p1 = p0 + 1;
        if up {
            mesh.indices.extend_from_slice(&[centre, p1, p0]);
        } else {
            mesh.indices.extend_from_slice(&[centre, p0, p1]);
        }
    }
}

/// A flat circle lying in the XZ plane, centred on the origin, facing up
/// (+Y). `segments` is how many slices it is cut into.
pub fn circle(radius: f32, segments: u32) -> MeshData {
    let mut mesh = MeshData::default();
    push_disc(&mut mesh, radius, 0.0, segments.max(3), true);
    mesh
}

/// A cylinder standing along the Y axis, centred on the origin, with flat
/// caps and a smooth wall. `segments` is how many slices go around the axis.
pub fn cylinder(radius: f32, height: f32, segments: u32) -> MeshData {
    let segments = segments.max(3);
    let half = height * 0.5;
    let mut mesh = MeshData::default();
    for s in 0..=segments {
        let phi = s as f32 / segments as f32 * TAU;
        let (c, sn) = (phi.cos(), phi.sin());
        let normal = [c, 0.0, sn];
        mesh.positions.push([radius * c, -half, radius * sn]);
        mesh.normals.push(normal);
        mesh.uvs.push([1.0 - s as f32 / segments as f32, 1.0]);
        mesh.uvs.push([1.0 - s as f32 / segments as f32, 0.0]);
        mesh.positions.push([radius * c, half, radius * sn]);
        mesh.normals.push(normal);
    }
    for s in 0..segments {
        let bottom = 2 * s;
        let top = bottom + 1;
        let next_bottom = bottom + 2;
        let next_top = bottom + 3;
        mesh.indices
            .extend_from_slice(&[bottom, top, next_bottom, next_bottom, top, next_top]);
    }
    push_disc(&mut mesh, radius, half, segments, true);
    push_disc(&mut mesh, radius, -half, segments, false);
    mesh
}

/// A cone standing along the Y axis, centred on the origin, with its tip
/// up and a flat base. `segments` is how many slices go around the axis.
pub fn cone(radius: f32, height: f32, segments: u32) -> MeshData {
    let segments = segments.max(3);
    let half = height * 0.5;
    let mut mesh = MeshData::default();
    for s in 0..=segments {
        let phi = s as f32 / segments as f32 * TAU;
        let (c, sn) = (phi.cos(), phi.sin());
        // The wall slopes, so its normal tilts upwards by radius / height.
        let normal = glam::Vec3::new(height * c, radius, height * sn)
            .normalize()
            .to_array();
        mesh.positions.push([radius * c, -half, radius * sn]);
        mesh.normals.push(normal);
        mesh.uvs.push([1.0 - s as f32 / segments as f32, 1.0]);
        // The tip is in the middle of its slice, so the image is not skewed.
        mesh.uvs.push([(1.0 - (s as f32 + 0.5) / segments as f32).max(0.0), 0.0]);
        mesh.positions.push([0.0, half, 0.0]);
        mesh.normals.push(normal);
    }
    for s in 0..segments {
        let base = 2 * s;
        let tip = base + 1;
        let next_base = base + 2;
        mesh.indices.extend_from_slice(&[base, tip, next_base]);
    }
    push_disc(&mut mesh, radius, -half, segments, false);
    mesh
}

/// What a scene camera looks like in the viewport: a boxy body behind and
/// a pyramid in front, opening away from it. The camera looks along its
/// own negative Z axis (the pyramid's open end is at z = -0.7) with +Y up,
/// as Blender's cameras do. About one unit across.
pub fn camera_proxy() -> MeshData {
    use glam::Vec3;
    let mut mesh = MeshData::default();

    // The body: a box from z = 0 to z = 0.5.
    let (half_x, half_y) = (0.35, 0.25);
    let (back, front) = (0.5, 0.0);
    let body_centre = Vec3::new(0.0, 0.0, (back + front) * 0.5);
    let corner = |x: f32, y: f32, z: f32| Vec3::new(x * half_x, y * half_y, z);
    let (a, b, c, d) = (
        corner(-1.0, -1.0, front),
        corner(1.0, -1.0, front),
        corner(1.0, 1.0, front),
        corner(-1.0, 1.0, front),
    );
    let (e, f, g, h) = (
        corner(-1.0, -1.0, back),
        corner(1.0, -1.0, back),
        corner(1.0, 1.0, back),
        corner(-1.0, 1.0, back),
    );
    for quad in [
        [a, b, c, d],
        [e, f, g, h],
        [a, b, f, e],
        [d, c, g, h],
        [a, d, h, e],
        [b, c, g, f],
    ] {
        push_flat_quad(&mut mesh, quad[0], quad[1], quad[2], quad[3], body_centre);
    }

    // The lens: a pyramid with its tip at the body's front, opening forwards.
    let tip = Vec3::ZERO;
    let (open_x, open_y, open_z) = (0.5, 0.28, -0.7);
    let open = [
        Vec3::new(-open_x, -open_y, open_z),
        Vec3::new(open_x, -open_y, open_z),
        Vec3::new(open_x, open_y, open_z),
        Vec3::new(-open_x, open_y, open_z),
    ];
    let lens_centre = Vec3::new(0.0, 0.0, open_z * 0.5);
    for i in 0..4 {
        push_flat_triangle(&mut mesh, tip, open[i], open[(i + 1) % 4], lens_centre);
    }
    push_flat_quad(&mut mesh, open[0], open[1], open[2], open[3], lens_centre);
    mesh
}

/// What a point light looks like in the viewport: a small sphere, about
/// one unit across.
pub fn point_proxy() -> MeshData {
    sphere(0.5, 16, 8)
}

 /// What a rig looks like in the viewport: a small diamond (an octahedron),
/// about one unit tall. A rig has no surface of its own; this marker only
/// gives it something to click on and to see.
pub fn rig_proxy() -> MeshData {
    use glam::Vec3;
    let mut mesh = MeshData::default();
    let (half_width, half_height) = (0.3, 0.5);
    for sign_x in [-1.0_f32, 1.0] {
        for sign_y in [-1.0_f32, 1.0] {
            for sign_z in [-1.0_f32, 1.0] {
                push_flat_triangle(
                    &mut mesh,
                    Vec3::new(sign_x * half_width, 0.0, 0.0),
                    Vec3::new(0.0, sign_y * half_height, 0.0),
                    Vec3::new(0.0, 0.0, sign_z * half_width),
                    Vec3::ZERO,
                );
            }
        }
    }
    mesh
}

/// What a sun looks like in the viewport: an arrow along its own negative/// Z axis, the way it shines. A thin shaft from z = 0 to z = -1 and a
/// pyramid head whose tip is at z = -1.5.
pub fn sun_proxy() -> MeshData {
    use glam::Vec3;
    let mut mesh = MeshData::default();

    // The shaft: a thin box.
    let half = 0.07;
    let (back, front) = (0.0, -1.0);
    let shaft_centre = Vec3::new(0.0, 0.0, (back + front) * 0.5);
    let corner = |x: f32, y: f32, z: f32| Vec3::new(x * half, y * half, z);
    let (a, b, c, d) = (
        corner(-1.0, -1.0, front),
        corner(1.0, -1.0, front),
        corner(1.0, 1.0, front),
        corner(-1.0, 1.0, front),
    );
    let (e, f, g, h) = (
        corner(-1.0, -1.0, back),
        corner(1.0, -1.0, back),
        corner(1.0, 1.0, back),
        corner(-1.0, 1.0, back),
    );
    for quad in [
        [a, b, c, d],
        [e, f, g, h],
        [a, b, f, e],
        [d, c, g, h],
        [a, d, h, e],
        [b, c, g, f],
    ] {
        push_flat_quad(&mut mesh, quad[0], quad[1], quad[2], quad[3], shaft_centre);
    }

    // The head: a pyramid opening backwards from the tip.
    let tip = Vec3::new(0.0, 0.0, -1.5);
    let head_half = 0.25;
    let base = [
        Vec3::new(-head_half, -head_half, front),
        Vec3::new(head_half, -head_half, front),
        Vec3::new(head_half, head_half, front),
        Vec3::new(-head_half, head_half, front),
    ];
    let head_centre = Vec3::new(0.0, 0.0, -1.15);
    for i in 0..4 {
        push_flat_triangle(&mut mesh, tip, base[i], base[(i + 1) % 4], head_centre);
    }
    push_flat_quad(&mut mesh, base[0], base[1], base[2], base[3], head_centre);
    mesh
}

pub const SHAPE_NAMES: [&str; 8] = [
    "cube", "sphere", "capsule", "torus", "plane", "cylinder", "cone", "circle",
];

/// Looks up a built-in shape by name (see `SHAPE_NAMES`, any letter
/// case). Each is about one unit across, except the plane, which is
/// four. None for an unknown name.
pub fn by_name(name: &str) -> Option<MeshData> {
    match name.to_lowercase().as_str() {
        "cube" => Some(MeshData::unit_cube()),
        "sphere" => Some(sphere(0.5, 32, 16)),
        "capsule" => Some(capsule(0.25, 0.5, 24, 8)),
        "torus" => Some(torus(0.4, 0.1, 32, 16)),
        "plane" => Some(plane(4.0)),
        "cylinder" => Some(cylinder(0.5, 1.0, 32)),
        "cone" => Some(cone(0.5, 1.0, 32)),
        "circle" => Some(circle(2.0, 48)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    fn extent(mesh: &MeshData, axis: usize) -> f32 {
        let min = mesh.positions.iter().map(|p| p[axis]).fold(f32::MAX, f32::min);
        let max = mesh.positions.iter().map(|p| p[axis]).fold(f32::MIN, f32::max);
        max - min
    }

    fn assert_well_formed(mesh: &MeshData) {
        assert_eq!(mesh.positions.len(), mesh.normals.len());
        assert_eq!(mesh.positions.len(), mesh.uvs.len());
        for uv in &mesh.uvs {
            assert!(
                (-1e-4..=1.0001).contains(&uv[0]) && (-1e-4..=1.0001).contains(&uv[1]),
                "texture coordinate {uv:?} is outside the image"
            );
        }
        assert_eq!(mesh.indices.len() % 3, 0);
        for &index in &mesh.indices {
            assert!((index as usize) < mesh.positions.len(), "index out of range");
        }
        for n in &mesh.normals {
            let length = Vec3::from(*n).length();
            assert!((length - 1.0).abs() < 1e-4, "normal length {length}");
        }
    }

/// Every real triangle shows its image the right way round: seen from
    /// outside, with u going right and v going down the image, the picture
    /// reads normally and is not mirrored.
    fn assert_unmirrored_uvs(mesh: &MeshData) {
        for tri in mesh.indices.chunks(3) {
            let p: Vec<Vec3> = tri
                .iter()
                .map(|&i| Vec3::from(mesh.positions[i as usize]))
                .collect();
            let t: Vec<glam::Vec2> = tri
                .iter()
                .map(|&i| glam::Vec2::from(mesh.uvs[i as usize]))
                .collect();
            let n: Vec3 = tri
                .iter()
                .map(|&i| Vec3::from(mesh.normals[i as usize]))
                .sum();
            let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
            let (d1, d2) = (t[1] - t[0], t[2] - t[0]);
            let det = d1.x * d2.y - d2.x * d1.y;
            if e1.cross(e2).length() < 1e-6 || det.abs() < 1e-9 {
                continue; // a sliver at a pole, or no area in the image
            }
            // How the surface moves for a step along the image's u and v.
            let along_u = (e1 * d2.y - e2 * d1.y) / det;
            let along_v = (e2 * d1.x - e1 * d2.x) / det;
            // v runs down the image, so the image's up is the other way.
            let up = -along_v;
            assert!(
                along_u.cross(up).dot(n) > 0.0,
                "triangle {tri:?} shows its image mirrored"
            );
        }
    }

    #[test]
    fn every_shape_shows_an_image_the_right_way_round() {
        for name in SHAPE_NAMES {
            let mesh = by_name(name).unwrap_or_else(|| panic!("{name} not found"));
            assert_unmirrored_uvs(&mesh);
        }
    }

    /// Every real triangle's face normal (from its winding) must point the
    /// same way as its vertex normals, so the shape is not inside out.
    fn assert_outward_winding(mesh: &MeshData) {
        for tri in mesh.indices.chunks(3) {
            let p: Vec<Vec3> = tri
                .iter()
                .map(|&i| Vec3::from(mesh.positions[i as usize]))
                .collect();
            let face = (p[1] - p[0]).cross(p[2] - p[0]);
            if face.length() < 1e-6 {
                continue; // degenerate sliver at a pole
            }
            let n: Vec3 = tri
                .iter()
                .map(|&i| Vec3::from(mesh.normals[i as usize]))
                .sum();
            assert!(face.dot(n) > 0.0, "triangle {tri:?} faces inward");
        }
    }

    #[test]
    fn by_name_finds_the_four_shapes_and_rejects_others() {
        for name in SHAPE_NAMES.iter().copied().chain(["Torus", "CUBE"]) {
            let mesh = by_name(name).unwrap_or_else(|| panic!("{name} not found"));
            assert_well_formed(&mesh);
            assert!(mesh.triangle_count() > 0);
        }
        assert!(by_name("teapot").is_none());
        assert!(by_name("").is_none());
    }
    #[test]
    fn camera_proxy_is_well_formed_and_opens_towards_negative_z() {
        let mesh = camera_proxy();
        assert_well_formed(&mesh);
        assert_outward_winding(&mesh);
        // 6 box faces and the lens base are two triangles each; 4 lens sides.
        assert_eq!(mesh.triangle_count(), 6 * 2 + 4 + 2);

        let min_z = mesh.positions.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
        let max_z = mesh.positions.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        assert!((min_z + 0.7).abs() < 1e-5, "open end at {min_z}");
        assert!((max_z - 0.5).abs() < 1e-5, "back at {max_z}");

        // The open end is wider than the body.
        let widest_open_end = mesh
            .positions
            .iter()
            .filter(|p| (p[2] + 0.7).abs() < 1e-5)
            .map(|p| p[0].abs())
            .fold(0.0_f32, f32::max);
        assert!((widest_open_end - 0.5).abs() < 1e-5);
    }

    #[test]
    fn the_rig_marker_is_a_well_formed_diamond() {
        let marker = rig_proxy();
        assert_well_formed(&marker);
        assert_outward_winding(&marker);
        assert_eq!(marker.triangle_count(), 8);
        assert!((extent(&marker, 0) - 0.6).abs() < 1e-5);
        assert!((extent(&marker, 1) - 1.0).abs() < 1e-5);
        assert!((extent(&marker, 2) - 0.6).abs() < 1e-5);
    }

    #[test]
    fn the_light_proxies_are_well_formed_and_the_sun_points_down_negative_z() {
    let point = point_proxy();
        assert_well_formed(&point);
        assert_outward_winding(&point);
        for axis in 0..3 {
            assert!((extent(&point, axis) - 1.0).abs() < 1e-4);
        }

        let sun = sun_proxy();
        assert_well_formed(&sun);
        assert_outward_winding(&sun);
        // 6 shaft faces and the head base are two triangles each; 4 head sides.
        assert_eq!(sun.triangle_count(), 6 * 2 + 4 + 2);
        let min_z = sun.positions.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
        let max_z = sun.positions.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        assert!((min_z + 1.5).abs() < 1e-5, "tip at {min_z}");
        assert!(max_z.abs() < 1e-5, "back at {max_z}");
        // The head is wider than the shaft.
        let widest_head = sun
            .positions
            .iter()
            .filter(|p| (p[2] + 1.0).abs() < 1e-5)
            .map(|p| p[0].abs())
            .fold(0.0_f32, f32::max);
        assert!((widest_head - 0.25).abs() < 1e-5);
    }

    #[test]
    fn cylinder_cone_and_circle_are_well_formed_and_the_right_size() {
        let tube = cylinder(0.5, 1.0, 24);
        assert_well_formed(&tube);
        assert_outward_winding(&tube);
        // The wall has two rings of 25 vertices; each cap a centre and a ring of 25.
        assert_eq!(tube.positions.len(), 2 * 25 + 2 * 26);
        assert_eq!(tube.indices.len(), 4 * 24 * 3);
        for axis in 0..3 {
            assert!((extent(&tube, axis) - 1.0).abs() < 1e-4);
        }

        let spike = cone(0.5, 1.0, 24);
        assert_well_formed(&spike);
        assert_outward_winding(&spike);
        assert_eq!(spike.indices.len(), 2 * 24 * 3);
        assert!((extent(&spike, 0) - 1.0).abs() < 1e-4);
        assert!((extent(&spike, 1) - 1.0).abs() < 1e-4);
        for p in spike.positions.iter().filter(|p| p[1] > 0.49) {
            assert!(p[0].abs() < 1e-5 && p[2].abs() < 1e-5, "the tip is one point");
        }

        let disc = circle(2.0, 32);
        assert_well_formed(&disc);
        assert_outward_winding(&disc);
        assert_eq!(disc.indices.len(), 32 * 3);
        assert!((extent(&disc, 0) - 4.0).abs() < 1e-4);
        assert!((extent(&disc, 2) - 4.0).abs() < 1e-4);
        assert!(extent(&disc, 1).abs() < 1e-6);
        assert!(disc.normals.iter().all(|n| *n == [0.0, 1.0, 0.0]));
    }

    #[test]
    fn sphere_has_the_right_size_and_counts() {
    let (radius, segments, rings) = (0.5, 24u32, 12u32);
        let mesh = sphere(radius, segments, rings);
        assert_well_formed(&mesh);
        assert_outward_winding(&mesh);
        assert_eq!(mesh.positions.len() as u32, (rings + 1) * (segments + 1));
        assert_eq!(mesh.indices.len() as u32, rings * segments * 2 * 3);
        for axis in 0..3 {
            assert!((extent(&mesh, axis) - 2.0 * radius).abs() < 1e-4);
        }
        for p in &mesh.positions {
            assert!((Vec3::from(*p).length() - radius).abs() < 1e-5);
        }
    }

    #[test]
    fn plane_is_flat_and_faces_up() {
    let mesh = plane(2.0);
        assert_well_formed(&mesh);
        assert_outward_winding(&mesh);
        assert_eq!(mesh.indices.len(), 6);
        assert!((extent(&mesh, 0) - 2.0).abs() < 1e-5);
        assert!((extent(&mesh, 2) - 2.0).abs() < 1e-5);
        assert!(extent(&mesh, 1).abs() < 1e-6);
    }

    #[test]
    fn capsule_has_the_right_size_and_counts() {
        let (radius, height, segments, rings) = (0.5, 1.0, 16u32, 8u32);
        let mesh = capsule(radius, height, segments, rings);
        assert_well_formed(&mesh);
        assert_outward_winding(&mesh);
        assert_eq!(
            mesh.positions.len() as u32,
            2 * (rings + 1) * (segments + 1)
        );
        assert_eq!(
            mesh.indices.len() as u32,
            (2 * (rings + 1) - 1) * segments * 2 * 3
        );
        assert!((extent(&mesh, 1) - (height + 2.0 * radius)).abs() < 1e-4);
        assert!((extent(&mesh, 0) - 2.0 * radius).abs() < 1e-4);
        assert!((extent(&mesh, 2) - 2.0 * radius).abs() < 1e-4);
    }

    #[test]
    fn torus_has_the_right_size_and_counts() {
        let (major, minor, ms, ns) = (1.0, 0.25, 24u32, 12u32);
        let mesh = torus(major, minor, ms, ns);
        assert_well_formed(&mesh);
        assert_outward_winding(&mesh);
        assert_eq!(mesh.positions.len() as u32, (ms + 1) * (ns + 1));
        assert_eq!(mesh.indices.len() as u32, ms * ns * 2 * 3);
        assert!((extent(&mesh, 0) - 2.0 * (major + minor)).abs() < 1e-4);
        assert!((extent(&mesh, 2) - 2.0 * (major + minor)).abs() < 1e-4);
        assert!((extent(&mesh, 1) - 2.0 * minor).abs() < 1e-4);
    }
}