//! The maths of shadows: which lights cast them, and where each shadow map
//! looks from and what it covers. Plain functions with no GPU in them, so
//! they can be tested with numbers.

use crate::scene::light::{Light, LightKind, MAX_LIGHTS};
use crate::scene::transform::Transform;
use glam::{Mat4, Vec3};

/// The most sun lights that cast shadows. More still light the scene but
/// cast none, which keeps the shadow maps small enough for a weak laptop.
pub const MAX_SUN_SHADOWS: usize = 2;

/// The most point lights that cast shadows (each one is six views).
pub const MAX_POINT_SHADOWS: usize = 2;

/// A point light's shadow is six views, one along each way of each axis.
pub const POINT_FACES: usize = 6;

/// The width and height, in pixels, of a sun's shadow map.
pub const SUN_SHADOW_SIZE: u32 = 1024;

/// The width and height, in pixels, of each of a point light's six views.
pub const POINT_SHADOW_SIZE: u32 = 512;

/// How close to a point light a shadow can start.
pub const POINT_NEAR: f32 = 0.05;

/// The lights that cast shadows, as positions in the scene's list of lights.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Casters {
    pub suns: Vec<usize>,
    pub points: Vec<usize>,
}

/// Which of the lights cast shadows: the first `MAX_SUN_SHADOWS` suns and the
/// first `MAX_POINT_SHADOWS` point lights, in list order. Only the lights that
/// shine are looked at (the first `MAX_LIGHTS`, the same ones the shader
/// uses), and a light with no brightness casts nothing.
pub fn pick_casters(lights: &[(Transform, Light)]) -> Casters {
    let mut casters = Casters::default();
    for (index, (_, light)) in lights.iter().take(MAX_LIGHTS).enumerate() {
        if light.intensity <= 0.0 {
            continue;
        }
        match light.kind {
            LightKind::Sun if casters.suns.len() < MAX_SUN_SHADOWS => casters.suns.push(index),
            LightKind::Point if casters.points.len() < MAX_POINT_SHADOWS => {
                casters.points.push(index)
            }
            _ => {}
        }
    }
    casters
}

/// The way light travels from the studio's main panel, the one that makes the
/// highlight at the top left (it sits where `(-0.55, 0.7, 0.45)` points, see
/// `studio_environment` in shader.wgsl). A scene with no lights of its own is
/// shadowed from there, so the shadow agrees with the highlight.
pub fn studio_key_direction() -> Vec3 {
    -Vec3::new(-0.55, 0.7, 0.45).normalize()
}

/// The box around every box in `boxes` (each as its lowest and highest
/// corner), made to reach the ground (y = 0) so a shadow that falls on the
/// ground is inside what the shadow maps cover. A box with a corner that is
/// not a number, or that is turned inside out, is left out. None when no box
/// is left.
pub fn shadow_bounds(boxes: &[(Vec3, Vec3)]) -> Option<(Vec3, Vec3)> {
    let mut low = Vec3::splat(f32::MAX);
    let mut high = Vec3::splat(f32::MIN);
    let mut any = false;
    for (box_low, box_high) in boxes {
        if !(box_low.is_finite() && box_high.is_finite()) || box_low.cmpgt(*box_high).any() {
            continue;
        }
        low = low.min(*box_low);
        high = high.max(*box_high);
        any = true;
    }
    if !any {
        return None;
    }
    low.y = low.y.min(0.0);
    high.y = high.y.max(0.0);
    Some((low, high))
}

/// The view-projection matrix of a sun's shadow map. It looks along
/// `direction` (the way the light travels) and covers a sphere around the box
/// from `low` to `high`, so the map keeps its size however the sun turns.
/// Depth runs from 0 at the near side of the sphere to 1 at the far side.
/// None for a direction with no length or a box that is not a box.
pub fn sun_shadow_matrix(direction: Vec3, low: Vec3, high: Vec3) -> Option<Mat4> {
    let direction = direction.normalize_or_zero();
    if direction == Vec3::ZERO
        || !(low.is_finite() && high.is_finite())
        || low.cmpgt(high).any()
    {
        return None;
    }
    let centre = (low + high) * 0.5;
    // A little more than the box, so what is at its edge is not at the edge of
    // the map.
    let radius = sun_shadow_radius(low, high);
    // A sun shining straight down or up has no sideways direction of its own.
    let up = if direction.y.abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let eye = centre - direction * radius;
    let view = Mat4::look_at_rh(eye, centre, up);
    let projection = Mat4::orthographic_rh(-radius, radius, -radius, radius, 0.0, 2.0 * radius);
    Some(projection * view)
}

/// The six view-projection matrices of a point light's shadow, in the order
/// +X, -X, +Y, -Y, +Z, -Z (see `face_for_direction`). Each looks along its
/// axis with a 90 degree view, so together they see all round. `far` is how
/// far the shadow reaches. None for a position or reach that is not a number,
/// or a reach no longer than `POINT_NEAR`.
pub fn point_shadow_matrices(position: Vec3, far: f32) -> Option<[Mat4; POINT_FACES]> {
    if !position.is_finite() || !far.is_finite() || far <= POINT_NEAR {
        return None;
    }
    let projection = Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1.0, POINT_NEAR, far);
    let face = |direction: Vec3, up: Vec3| {
        projection * Mat4::look_at_rh(position, position + direction, up)
    };
    Some([
        face(Vec3::X, Vec3::Y),
        face(-Vec3::X, Vec3::Y),
        face(Vec3::Y, Vec3::Z),
        face(-Vec3::Y, Vec3::Z),
        face(Vec3::Z, Vec3::Y),
        face(-Vec3::Z, Vec3::Y),
    ])
}

/// Which of a point light's six views sees `direction` (taken from the
/// light): the axis the direction goes along most, as +X 0, -X 1, +Y 2, -Y 3,
/// +Z 4, -Z 5. A tie goes to X, then Y, then Z. The shader makes the same
/// choice.
pub fn face_for_direction(direction: Vec3) -> usize {
    let a = direction.abs();
    if a.x >= a.y && a.x >= a.z {
        if direction.x >= 0.0 {
            0
        } else {
            1
        }
    } else if a.y >= a.z {
        if direction.y >= 0.0 {
            2
        } else {
            3
        }
    } else if direction.z >= 0.0 {
        4
    } else {
        5
    }
}

/// How far a point light's shadow must reach to cover the box from `low` to
/// `high`: the distance to the farthest corner, and a little more. Never less
/// than 1.
pub fn point_shadow_far(position: Vec3, low: Vec3, high: Vec3) -> f32 {
    let mut farthest = 0.0_f32;
    for x in [low.x, high.x] {
        for y in [low.y, high.y] {
            for z in [low.z, high.z] {
                farthest = farthest.max((Vec3::new(x, y, z) - position).length());
            }
        }
    }
    (farthest * 1.05).max(1.0)
}

/// How far a sun's shadow map reaches from the middle of the box from `low`
/// to `high`: the radius of the sphere it covers (see `sun_shadow_matrix`).
pub fn sun_shadow_radius(low: Vec3, high: Vec3) -> f32 {
    ((high - low).length() * 0.5 * 1.05).max(0.5)
}

/// The box from `low` to `high` made bigger on every side by `fraction` of its
/// own size. A posed character reaches further than its rest shape, and the
/// shadow maps are fitted to the rest shapes, so they get room to spare.
pub fn grown_box(low: Vec3, high: Vec3, fraction: f32) -> (Vec3, Vec3) {
    let grow = (high - low) * fraction;
    (low - grow, high + grow)
}

/// The longest a shadow on the ground can be, as a multiple of the size of
/// what casts it. Light that grazes the ground would throw shadows without
/// end, so they are cut at this length, which is long enough to look endless.
pub const MAX_SHADOW_LENGTH: f32 = 5.0;

/// The eight corners of the box from `low` to `high`.
pub fn box_corners(low: Vec3, high: Vec3) -> [Vec3; 8] {
    [
        Vec3::new(low.x, low.y, low.z),
        Vec3::new(high.x, low.y, low.z),
        Vec3::new(low.x, high.y, low.z),
        Vec3::new(high.x, high.y, low.z),
        Vec3::new(low.x, low.y, high.z),
        Vec3::new(high.x, low.y, high.z),
        Vec3::new(low.x, high.y, high.z),
        Vec3::new(high.x, high.y, high.z),
    ]
}

/// Where the shadow of `corner` falls on the ground (y = 0) from a sun that
/// shines along `direction`: the ray from the corner goes on down to the
/// ground, or `max_length` along it if that comes first. None for a corner
/// that is not above the ground and a sun that does not shine down.
pub fn sun_ground_point(corner: Vec3, direction: Vec3, max_length: f32) -> Option<Vec3> {
    let direction = direction.normalize_or_zero();
    if !corner.is_finite() || corner.y <= 0.0 || direction.y >= -1e-4 {
        return None;
    }
    let length = (corner.y / -direction.y).min(max_length);
    Some(corner + direction * length)
}

/// The same for a point light at `position`: the ray from the light through
/// the corner goes on down to the ground, but no further than `max_length`
/// beyond the corner. None for a corner that is not above the ground and a
/// light that is not above both the corner and the ground.
pub fn lamp_ground_point(corner: Vec3, position: Vec3, max_length: f32) -> Option<Vec3> {
    let rise = position.y - corner.y;
    if !(corner.is_finite() && position.is_finite())
        || corner.y <= 0.0
        || position.y <= 0.0
        || rise <= 1e-4
    {
        return None;
    }
    let to_corner = corner - position;
    let distance = to_corner.length();
    let reach = (position.y * distance / rise).min(distance + max_length);
    Some(position + to_corner / distance * reach)
}

/// The box from `low` to `high` made to also hold where the shadows of the box
/// with these `corners` fall on the ground from suns that shine along each of
/// `directions`, so the maps cover the ground the shadows fall on.
pub fn sun_bounds(low: Vec3, high: Vec3, corners: &[Vec3], directions: &[Vec3]) -> (Vec3, Vec3) {
    let max_length = (high - low).length() * MAX_SHADOW_LENGTH;
    let (mut low, mut high) = (low, high);
    for direction in directions {
        for corner in corners {
            if let Some(point) = sun_ground_point(*corner, *direction, max_length) {
                low = low.min(point);
                high = high.max(point);
            }
        }
    }
    (low, high)
}

/// The same for a point light at `position`.
pub fn lamp_bounds(low: Vec3, high: Vec3, corners: &[Vec3], position: Vec3) -> (Vec3, Vec3) {
    let max_length = (high - low).length() * MAX_SHADOW_LENGTH;
    let (mut low, mut high) = (low, high);
    for corner in corners {
        if let Some(point) = lamp_ground_point(*corner, position, max_length) {
            low = low.min(point);
            high = high.max(point);
        }
    }
    (low, high)
}

/// How the shadows look, as the World settings will give them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowSettings {
    /// How much of the light a shadow hides: 0 none of it, 1 all of it.
    pub darkness: f32,
    /// How wide the soft edge of a shadow is, in pixels of the shadow map.
    pub softness: f32,
}

impl Default for ShadowSettings {
    fn default() -> Self {
        ShadowSettings {
            darkness: 0.7,
            softness: 1.5,
        }
    }
}

/// What the shader reads about shadows. The matrices are the ones of each
/// shadow map; `light_slots` says, for each light in the lights list, which
/// map is its own.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ShadowUniform {
    /// The view-projection matrix of each sun's shadow map.
    pub sun_view_proj: [[[f32; 4]; 4]; MAX_SUN_SHADOWS],
    /// The view-projection matrix of each of the six views of each point
    /// light's shadow.
    pub point_view_proj: [[[f32; 4]; 4]; MAX_POINT_SHADOWS * POINT_FACES],
    /// For each light in the lights list: x is its sun slot plus 1 and y its
    /// point light slot plus 1, or 0 when it casts no shadow.
    pub light_slots: [[f32; 4]; MAX_LIGHTS],
    /// x: darkness, y: softness, z: the size of one pixel of a sun's map in
    /// scene units, w: 1 when there are shadows.
    pub params: [f32; 4],
    /// x: 1 when the studio key casts the shadow, because the scene has no
    /// lights of its own.
    pub studio: [f32; 4],
}

/// Which texture a shadow view is drawn into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowTarget {
    Sun,
    Point,
}

/// One shadow view to draw: into which texture, which layer of it, and from
/// where it looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowLayer {
    pub target: ShadowTarget,
    pub layer: u32,
    pub view_proj: Mat4,
}

/// Everything the renderer needs for the shadows of one moment: what the
/// shader reads, and the views to draw.
#[derive(Clone, Debug)]
pub struct ShadowPlan {
    pub uniform: ShadowUniform,
    pub layers: Vec<ShadowLayer>,
}

/// Plans the shadows: which of `lights` cast them and where each map looks
/// from, so that the maps cover `boxes` (the lowest and highest corner of
/// every object that casts) and the ground under them. A scene with no lights
/// of its own is shadowed from the studio key. None when there is nothing to
/// shadow or nothing that casts.
pub fn plan_shadows(
    lights: &[(Transform, Light)],
    boxes: &[(Vec3, Vec3)],
    settings: ShadowSettings,
) -> Option<ShadowPlan> {
    let grown: Vec<(Vec3, Vec3)> = boxes
        .iter()
        .map(|(low, high)| grown_box(*low, *high, 0.2))
        .collect();
    let (low, high) = shadow_bounds(&grown)?;

    let defaults = ShadowSettings::default();
    let darkness = if settings.darkness.is_finite() {
        settings.darkness.clamp(0.0, 1.0)
    } else {
        defaults.darkness
    };
    let softness = if settings.softness.is_finite() {
        settings.softness.clamp(0.5, 4.0)
    } else {
        defaults.softness
    };

    let mut uniform: ShadowUniform = bytemuck::Zeroable::zeroed();
    let mut layers: Vec<ShadowLayer> = Vec::new();
    let casters = pick_casters(lights);

    // A shadow that falls on the ground can reach far from what casts it, so
    // the maps must cover the ground it falls on too (see `sun_ground_point`).
    let corners: Vec<Vec3> = grown
        .iter()
        .flat_map(|(corner_low, corner_high)| box_corners(*corner_low, *corner_high))
        .collect();
    let mut sun_directions: Vec<Vec3> = casters
        .suns
        .iter()
        .map(|&index| crate::scene::light::shine_direction(&lights[index].0))
        .collect();
    if lights.is_empty() {
        sun_directions.push(studio_key_direction());
    }
    let (sun_low, sun_high) = sun_bounds(low, high, &corners, &sun_directions);
    let mut suns = 0usize;
    for &index in &casters.suns {
        let direction = crate::scene::light::shine_direction(&lights[index].0);
        let Some(matrix) = sun_shadow_matrix(direction, sun_low, sun_high) else {
        continue;
        };
        uniform.sun_view_proj[suns] = matrix.to_cols_array_2d();
        uniform.light_slots[index][0] = (suns + 1) as f32;
        layers.push(ShadowLayer {
            target: ShadowTarget::Sun,
            layer: suns as u32,
            view_proj: matrix,
        });
        suns += 1;
    }

    let mut points = 0usize;
    for &index in &casters.points {
        let position = lights[index].0.translation;
        let (lamp_low, lamp_high) = lamp_bounds(low, high, &corners, position);
        let far = point_shadow_far(position, lamp_low, lamp_high);
        let Some(matrices) = point_shadow_matrices(position, far) else {
            continue;
        };
        for (face, matrix) in matrices.iter().enumerate() {
            let layer = points * POINT_FACES + face;
            uniform.point_view_proj[layer] = matrix.to_cols_array_2d();
            layers.push(ShadowLayer {
                target: ShadowTarget::Point,
                layer: layer as u32,
                view_proj: *matrix,
            });
        }
        uniform.light_slots[index][1] = (points + 1) as f32;
        points += 1;
    }

    // With no lights of its own, the scene is shadowed from the studio key.
    if lights.is_empty() {
        if let Some(matrix) = sun_shadow_matrix(studio_key_direction(), sun_low, sun_high) {
            uniform.sun_view_proj[0] = matrix.to_cols_array_2d();
            uniform.studio = [1.0, 0.0, 0.0, 0.0];
            layers.push(ShadowLayer {
                target: ShadowTarget::Sun,
                layer: 0,
                view_proj: matrix,
            });
        }
    }

    if layers.is_empty() {
        return None;
    }
    let texel = 2.0 * sun_shadow_radius(sun_low, sun_high) / SUN_SHADOW_SIZE as f32;
    uniform.params = [darkness, softness, texel, 1.0];
    Some(ShadowPlan { uniform, layers })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lights_of(kinds: &[LightKind]) -> Vec<(Transform, Light)> {
        kinds
            .iter()
            .map(|kind| {
                let light = match kind {
                    LightKind::Sun => Light::sun(),
                    LightKind::Point => Light::point(),
                };
                (Transform::default(), light)
            })
            .collect()
    }

    #[test]
    fn up_to_two_suns_and_two_point_lights_cast_in_list_order() {
        use LightKind::{Point, Sun};
        let casters = pick_casters(&lights_of(&[Sun, Point, Sun, Sun, Point, Point]));
        assert_eq!(casters.suns, vec![0, 2]);
        assert_eq!(casters.points, vec![1, 4]);
        assert_eq!(pick_casters(&[]), Casters::default());
    }

    #[test]
    fn a_light_with_no_brightness_casts_nothing_and_a_light_that_does_not_shine_is_ignored() {
        use LightKind::{Point, Sun};
        let mut lights = lights_of(&[Sun, Sun, Sun]);
        lights[0].1.intensity = 0.0;
        assert_eq!(pick_casters(&lights).suns, vec![1, 2]);

        // Only the first eight lights shine, so only they can cast.
        let mut kinds = vec![Point; MAX_LIGHTS];
        kinds.push(Sun);
        kinds.push(Sun);
        let casters = pick_casters(&lights_of(&kinds));
        assert!(casters.suns.is_empty());
        assert_eq!(casters.points, vec![0, 1]);
    }

    #[test]
    fn the_studio_key_light_shines_down_from_the_front_left() {
        let direction = studio_key_direction();
        assert!((direction.length() - 1.0).abs() < 1e-5);
        // It comes from above, from the left and from the viewer's side, so it
        // travels down, to the right and away from the viewer.
        assert!(direction.y < 0.0 && direction.x > 0.0 && direction.z < 0.0);
    }

    #[test]
    fn the_bounds_join_the_good_boxes_and_reach_the_ground() {
        let boxes = [
            (Vec3::new(1.0, 2.0, 3.0), Vec3::new(2.0, 4.0, 5.0)),
            (Vec3::new(-1.0, 1.0, 0.0), Vec3::new(0.0, 3.0, 1.0)),
            // A box with a corner that is not a number, and one turned inside out.
            (Vec3::new(f32::NAN, 0.0, 0.0), Vec3::ONE),
            (Vec3::new(5.0, 5.0, 5.0), Vec3::ZERO),
        ];
        let (low, high) = shadow_bounds(&boxes).expect("two boxes are good");
        assert_eq!(low, Vec3::new(-1.0, 0.0, 0.0));
        assert_eq!(high, Vec3::new(2.0, 4.0, 5.0));
        assert!(shadow_bounds(&[]).is_none());
        assert!(shadow_bounds(&boxes[2..]).is_none());
    }

    #[test]
    fn a_suns_map_covers_the_whole_box_for_any_direction_and_puts_its_middle_in_the_middle() {
        let low = Vec3::new(-2.0, 0.0, -1.0);
        let high = Vec3::new(3.0, 2.0, 4.0);
        let directions = [
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, -1.0, 0.5),
            Vec3::new(-0.3, -0.2, 1.0),
            studio_key_direction(),
        ];
        for direction in directions {
            let matrix = sun_shadow_matrix(direction, low, high).expect("a good sun");
            for x in [low.x, high.x] {
                for y in [low.y, high.y] {
                    for z in [low.z, high.z] {
                        let seen = matrix.project_point3(Vec3::new(x, y, z));
                        assert!(seen.x.abs() <= 1.0001 && seen.y.abs() <= 1.0001, "{direction:?}");
                        assert!(seen.z >= -0.0001 && seen.z <= 1.0001, "{direction:?}");
                    }
                }
            }
            let middle = matrix.project_point3((low + high) * 0.5);
            assert!(middle.x.abs() < 1e-4 && middle.y.abs() < 1e-4, "{direction:?}");
            assert!((middle.z - 0.5).abs() < 1e-4, "{direction:?}");
        }
    }

    #[test]
    fn a_point_nearer_the_sun_is_nearer_in_depth() {
        let direction = Vec3::new(0.2, -1.0, 0.3).normalize();
        let matrix = sun_shadow_matrix(direction, Vec3::splat(-1.0), Vec3::splat(1.0)).unwrap();
        let far_side = matrix.project_point3(Vec3::ZERO);
        let sun_side = matrix.project_point3(Vec3::ZERO - direction * 0.5);
        assert!(sun_side.z < far_side.z);
    }

    #[test]
    fn a_suns_map_refuses_a_direction_with_no_length_and_a_box_that_is_not_a_box() {
        let low = Vec3::splat(-1.0);
        let high = Vec3::splat(1.0);
        assert!(sun_shadow_matrix(Vec3::ZERO, low, high).is_none());
        assert!(sun_shadow_matrix(Vec3::NEG_Y, high, low).is_none());
        assert!(sun_shadow_matrix(Vec3::NEG_Y, Vec3::new(f32::NAN, 0.0, 0.0), high).is_none());
        assert!(sun_shadow_matrix(Vec3::new(f32::NAN, 0.0, 0.0), low, high).is_none());
    }

    #[test]
    fn a_point_lights_six_views_each_see_along_their_axis_with_a_quarter_turn() {
        let position = Vec3::new(1.0, 2.0, 3.0);
        let matrices = point_shadow_matrices(position, 10.0).expect("a good light");
        let axes = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
        for (face, axis) in axes.iter().enumerate() {
            // Straight ahead is the middle of the view, at a depth inside the map.
            let ahead = matrices[face].project_point3(position + *axis * 5.0);
            assert!(ahead.x.abs() < 1e-4 && ahead.y.abs() < 1e-4, "face {face}");
            assert!(ahead.z > 0.0 && ahead.z < 1.0, "face {face}");
            // Five units out and five to the side is 45 degrees: the edge of the view.
            let side = if axis.y.abs() < 0.5 { Vec3::Y } else { Vec3::X };
            let edge = matrices[face].project_point3(position + *axis * 5.0 + side * 5.0);
            assert!(
                (edge.x.abs().max(edge.y.abs()) - 1.0).abs() < 1e-4,
                "face {face}"
            );
        }
    }

    #[test]
    fn the_face_chosen_for_a_direction_sees_that_direction() {
        assert_eq!(face_for_direction(Vec3::X), 0);
        assert_eq!(face_for_direction(-Vec3::X), 1);
        assert_eq!(face_for_direction(Vec3::Y), 2);
        assert_eq!(face_for_direction(-Vec3::Y), 3);
        assert_eq!(face_for_direction(Vec3::Z), 4);
        assert_eq!(face_for_direction(-Vec3::Z), 5);

        let position = Vec3::new(-2.0, 0.5, 4.0);
        let matrices = point_shadow_matrices(position, 50.0).unwrap();
        let directions = [
            Vec3::new(3.0, 1.0, -2.0),
            Vec3::new(-1.0, -4.0, 2.0),
            Vec3::new(0.1, 0.2, 5.0),
            Vec3::new(-3.0, 3.0, 1.0),
            Vec3::new(2.0, -0.5, -7.0),
            Vec3::new(0.0, 6.0, 0.0),
        ];
        for direction in directions {
            let face = face_for_direction(direction);
            let seen = matrices[face].project_point3(position + direction);
            assert!(
                seen.x.abs() <= 1.0001 && seen.y.abs() <= 1.0001,
                "{direction:?} face {face}"
            );
            assert!(seen.z > 0.0 && seen.z < 1.0, "{direction:?} face {face}");
        }
    }

    #[test]
    fn a_point_lights_reach_goes_to_the_farthest_corner_and_never_below_one() {
        let far = point_shadow_far(Vec3::ZERO, Vec3::ONE, Vec3::splat(2.0));
        assert!((far - 12.0_f32.sqrt() * 1.05).abs() < 1e-4);
        assert_eq!(point_shadow_far(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO), 1.0);
    }

    fn a_box() -> Vec<(Vec3, Vec3)> {
        vec![(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0))]
    }

    fn count(plan: &ShadowPlan, target: ShadowTarget) -> usize {
        plan.layers
            .iter()
            .filter(|layer| layer.target == target)
            .count()
    }

    #[test]
    fn a_sun_gets_one_map_and_the_light_list_says_which_slot_is_its_own() {
        let plan = plan_shadows(&lights_of(&[LightKind::Sun]), &a_box(), ShadowSettings::default())
            .expect("a sun casts");
        assert_eq!(plan.layers.len(), 1);
        assert_eq!(plan.layers[0].target, ShadowTarget::Sun);
        assert_eq!(plan.layers[0].layer, 0);
        assert_eq!(plan.uniform.light_slots[0], [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(
            plan.uniform.sun_view_proj[0],
            plan.layers[0].view_proj.to_cols_array_2d()
        );
        assert_eq!(plan.uniform.params[3], 1.0);
        assert_eq!(plan.uniform.studio, [0.0; 4]);
    }

    #[test]
    fn a_point_light_gets_six_views_and_the_light_list_says_which_slot_is_its_own() {
        let mut lights = lights_of(&[LightKind::Point]);
        lights[0].0.translation = Vec3::new(2.0, 3.0, 1.0);
        let plan = plan_shadows(&lights, &a_box(), ShadowSettings::default())
            .expect("a point light casts");
        assert_eq!(plan.layers.len(), 6);
        assert_eq!(count(&plan, ShadowTarget::Point), 6);
        for (face, layer) in plan.layers.iter().enumerate() {
            assert_eq!(layer.layer, face as u32);
            assert_eq!(
                plan.uniform.point_view_proj[face],
                layer.view_proj.to_cols_array_2d()
            );
        }
        assert_eq!(plan.uniform.light_slots[0], [0.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn two_suns_and_two_point_lights_fill_their_slots_in_list_order_and_the_rest_cast_nothing() {
        use LightKind::{Point, Sun};
        let lights = lights_of(&[Sun, Point, Sun, Point, Sun, Point]);
        let plan = plan_shadows(&lights, &a_box(), ShadowSettings::default()).unwrap();
        assert_eq!(count(&plan, ShadowTarget::Sun), 2);
        assert_eq!(count(&plan, ShadowTarget::Point), 12);
        let slots = &plan.uniform.light_slots;
        assert_eq!(slots[0], [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(slots[1], [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(slots[2], [2.0, 0.0, 0.0, 0.0]);
        assert_eq!(slots[3], [0.0, 2.0, 0.0, 0.0]);
        assert_eq!(slots[4], [0.0; 4]);
        assert_eq!(slots[5], [0.0; 4]);
    }

    #[test]
    fn a_scene_with_no_lights_is_shadowed_from_the_studio_key() {
        let plan = plan_shadows(&[], &a_box(), ShadowSettings::default())
            .expect("the studio key casts");
        assert_eq!(plan.layers.len(), 1);
        assert_eq!(plan.layers[0].target, ShadowTarget::Sun);
        assert_eq!(plan.uniform.studio[0], 1.0);
        assert!(plan.uniform.light_slots.iter().all(|slot| *slot == [0.0; 4]));
        let boxed = a_box()[0];
        let (low, high) = shadow_bounds(&[grown_box(boxed.0, boxed.1, 0.2)]).unwrap();
        let (grown_low, grown_high) = grown_box(boxed.0, boxed.1, 0.2);
        let (low, high) = sun_bounds(
            low,
            high,
            &box_corners(grown_low, grown_high),
            &[studio_key_direction()],
        );
        let expected = sun_shadow_matrix(studio_key_direction(), low, high).unwrap();
        assert_eq!(plan.uniform.sun_view_proj[0], expected.to_cols_array_2d());
    }

    #[test]
    fn nothing_is_planned_when_there_is_nothing_to_shadow_or_nothing_casts() {
        let settings = ShadowSettings::default();
        // No objects.
        assert!(plan_shadows(&lights_of(&[LightKind::Sun]), &[], settings).is_none());
        // Lights that give no light cast nothing, and then the studio key does
        // not step in, because the scene has lights of its own.
        let mut dark = lights_of(&[LightKind::Sun, LightKind::Point]);
        for light in dark.iter_mut() {
            light.1.intensity = 0.0;
        }
        assert!(plan_shadows(&dark, &a_box(), settings).is_none());
        // An object whose box is not a box.
        let bad = [(Vec3::new(f32::NAN, 0.0, 0.0), Vec3::ONE)];
        assert!(plan_shadows(&[], &bad, settings).is_none());
    }

    #[test]
    fn a_shadow_on_the_ground_starts_where_the_ray_through_the_corner_lands() {
        // A sun shining down and to the right: a corner 2 up lands 2 to the right.
        let down_right = Vec3::new(1.0, -1.0, 0.0);
        let landed = sun_ground_point(Vec3::new(0.0, 2.0, 0.0), down_right, 100.0).unwrap();
        assert!((landed - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4);
        // Cut at the longest shadow, it stops short of the ground.
        let cut = sun_ground_point(Vec3::new(0.0, 2.0, 0.0), down_right, 1.0).unwrap();
        assert!((cut.y - (2.0 - 1.0 / 2.0_f32.sqrt())).abs() < 1e-4);
        // A sun that does not shine down, or a corner on the ground, has none.
        assert!(sun_ground_point(Vec3::new(0.0, 2.0, 0.0), Vec3::X, 100.0).is_none());
        assert!(sun_ground_point(Vec3::new(0.0, 2.0, 0.0), Vec3::Y, 100.0).is_none());
        assert!(sun_ground_point(Vec3::ZERO, down_right, 100.0).is_none());

        // A lamp at (-2, 3, 0) seeing a corner at (0, 1, 0): the line goes on down
        // to (1, 0, 0).
        let lamp = Vec3::new(-2.0, 3.0, 0.0);
        let corner = Vec3::new(0.0, 1.0, 0.0);
        let landed = lamp_ground_point(corner, lamp, 100.0).unwrap();
        assert!((landed - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-4);
        // Cut: no further than the longest shadow beyond the corner.
        let cut = lamp_ground_point(corner, lamp, 0.5).unwrap();
        assert!(((cut - lamp).length() - ((corner - lamp).length() + 0.5)).abs() < 1e-4);
        // A lamp level with the corner, or below the ground, has none.
        assert!(lamp_ground_point(corner, Vec3::new(0.0, 1.0, 5.0), 100.0).is_none());
        assert!(lamp_ground_point(corner, Vec3::new(0.0, -1.0, 0.0), 100.0).is_none());
    }

    #[test]
    fn the_maps_reach_the_ground_where_the_shadows_fall_even_from_a_distant_light() {
        let boxed = a_box()[0];
        let (grown_low, grown_high) = grown_box(boxed.0, boxed.1, 0.2);
        let (low, high) = shadow_bounds(&[(grown_low, grown_high)]).unwrap();
        let max_length = (high - low).length() * MAX_SHADOW_LENGTH;
        let corners = box_corners(grown_low, grown_high);

        // A sun low in the sky throws a long shadow.
        let direction = Vec3::new(1.0, -0.3, 0.2).normalize();
        let mut sun = lights_of(&[LightKind::Sun]);
        sun[0].0.rotation = glam::Quat::from_rotation_arc(-Vec3::Z, direction);
        let plan = plan_shadows(&sun, &a_box(), ShadowSettings::default()).unwrap();
        for corner in corners {
            let Some(ground) = sun_ground_point(corner, direction, max_length) else {
                continue;
            };
            let seen = plan.layers[0].view_proj.project_point3(ground);
            assert!(seen.x.abs() <= 1.0001 && seen.y.abs() <= 1.0001, "{ground:?}");
            assert!(seen.z >= -0.0001 && seen.z <= 1.0001, "{ground:?}");
        }

        // A point light very far away throws a very long shadow.
        let position = Vec3::new(30.0, 40.0, 5.0);
        let mut lamp = lights_of(&[LightKind::Point]);
        lamp[0].0.translation = position;
        let plan = plan_shadows(&lamp, &a_box(), ShadowSettings::default()).unwrap();
        for corner in corners {
            let Some(ground) = lamp_ground_point(corner, position, max_length) else {
                continue;
            };
            let face = face_for_direction(ground - position);
            let seen = plan.layers[face].view_proj.project_point3(ground);
            assert!(seen.x.abs() <= 1.0001 && seen.y.abs() <= 1.0001, "{ground:?}");
            assert!(seen.z > 0.0 && seen.z < 1.0, "{ground:?}");
        }
    }

    #[test]
    fn the_shadow_uniform_matches_the_layout_the_shader_expects() {
        // Two sun matrices, twelve point matrices, eight light slots and two vec4s.
        assert_eq!(
            std::mem::size_of::<ShadowUniform>(),
            2 * 64 + 12 * 64 + 8 * 16 + 2 * 16
        );
    }

    #[test]
    fn the_settings_are_held_in_range_and_a_bad_number_falls_back_to_the_default() {
        let params = |settings: ShadowSettings| {
            plan_shadows(&lights_of(&[LightKind::Sun]), &a_box(), settings)
                .unwrap()
                .uniform
                .params
        };
        let loud = params(ShadowSettings {
            darkness: 5.0,
            softness: 99.0,
        });
        assert_eq!((loud[0], loud[1]), (1.0, 4.0));
        let quiet = params(ShadowSettings {
            darkness: -1.0,
            softness: 0.0,
        });
        assert_eq!((quiet[0], quiet[1]), (0.0, 0.5));
        let broken = params(ShadowSettings {
            darkness: f32::NAN,
            softness: f32::INFINITY,
        });
        let default = ShadowSettings::default();
        assert_eq!((broken[0], broken[1]), (default.darkness, default.softness));
    }

    #[test]
    fn the_sun_map_covers_the_objects_and_the_ground_under_them_with_room_to_spare() {
        let plan = plan_shadows(&lights_of(&[LightKind::Sun]), &a_box(), ShadowSettings::default())
            .unwrap();
        let matrix = plan.layers[0].view_proj;
        let (low, high) = (Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0));
        for x in [low.x, high.x] {
            for y in [low.y, high.y] {
                for z in [low.z, high.z] {
                    let seen = matrix.project_point3(Vec3::new(x, y, z));
                    assert!(seen.x.abs() < 0.9 && seen.y.abs() < 0.9, "{seen:?}");
                    assert!(seen.z > 0.1 && seen.z < 0.9, "{seen:?}");
                }
            }
        }
    }

    #[test]
    fn a_box_grows_by_a_share_of_its_own_size_on_every_side() {
        let (low, high) = grown_box(Vec3::ZERO, Vec3::new(2.0, 4.0, 6.0), 0.5);
        assert_eq!(low, Vec3::new(-1.0, -2.0, -3.0));
        assert_eq!(high, Vec3::new(3.0, 6.0, 9.0));
    }

    #[test]
    fn the_size_of_a_pixel_of_a_suns_map_is_in_the_parameters() {
        let plan = plan_shadows(&lights_of(&[LightKind::Sun]), &a_box(), ShadowSettings::default())
            .unwrap();
        let boxed = a_box()[0];
        let (low, high) = shadow_bounds(&[grown_box(boxed.0, boxed.1, 0.2)]).unwrap();
        let expected = 2.0 * sun_shadow_radius(low, high) / SUN_SHADOW_SIZE as f32;
        assert!((plan.uniform.params[2] - expected).abs() < 1e-6);
    }

    #[test]
    fn a_point_lights_views_refuse_a_position_or_reach_that_makes_no_sense() {
        assert!(point_shadow_matrices(Vec3::ZERO, POINT_NEAR).is_none());
        assert!(point_shadow_matrices(Vec3::ZERO, f32::NAN).is_none());
        assert!(point_shadow_matrices(Vec3::new(f32::NAN, 0.0, 0.0), 10.0).is_none());
        assert!(point_shadow_matrices(Vec3::ZERO, 10.0).is_some());
    }
}