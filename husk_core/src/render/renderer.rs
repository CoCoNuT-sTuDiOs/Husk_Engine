use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;

use crate::render::shadow::{
    ShadowSettings, ShadowTarget, ShadowUniform, MAX_POINT_SHADOWS, MAX_SUN_SHADOWS, POINT_FACES,
    POINT_SHADOW_SIZE, SUN_SHADOW_SIZE,
};
use crate::scene::light::MAX_LIGHTS;

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    joint_indices: [u32; 4],
    weights: [f32; 4],
    uv: [f32; 2],
}

impl Vertex {
    fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Uint32x4,
                },
                wgpu::VertexAttribute {
                    offset: 40,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 56,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        }
    }
}

const MAX_BONES: usize = 128;

/// Base colours for the first few objects so they can be told apart:
/// Husk orange, tool blue, green and red from the palette.
pub(crate) const OBJECT_COLORS: [[f32; 4]; 4] = [
    [0.976, 0.451, 0.086, 1.0],
    [0.231, 0.510, 0.965, 1.0],
    [0.133, 0.773, 0.369, 1.0],
    [0.937, 0.267, 0.267, 1.0],
];

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct SceneUniform {
    view_proj: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    normal_matrix: [[f32; 4]; 4],
    light_dir: [f32; 4],
    light_color: [f32; 4],
    /// The emissive colour (red, green, blue) and how strong the normal map is (0 for
    /// none).
    emission_params: [f32; 4],
    /// How the base colour image is mapped: tiling along u and v, then offset.
    texture_params: [f32; 4],
    base_color: [f32; 4],
    material: [f32; 4],
    camera_pos: [f32; 4],
}

/// One light as the shader reads it. `position.w` is 0 for a sun and 1
/// for a point light. `direction` is the way the light's rays travel (a
/// sun's only direction). `color` is the light's colour times its
/// intensity.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuLight {
    position: [f32; 4],
    direction: [f32; 4],
    color: [f32; 4],
}

/// Every light the shader shines: how many are in use (in `count[0]`),
/// then the lights. With none in use the shader falls back to the light
/// that follows the camera.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct LightsUniform {
    count: [u32; 4],
    items: [GpuLight; MAX_LIGHTS],
}

/// Packs the scene's lights for the shader. Lights past `MAX_LIGHTS` are
/// left out.
fn lights_uniform(
    lights: &[(crate::scene::transform::Transform, crate::scene::light::Light)],
) -> LightsUniform {
    let mut uniform: LightsUniform = bytemuck::Zeroable::zeroed();
    for (transform, light) in lights.iter().take(MAX_LIGHTS) {
        let slot = uniform.count[0] as usize;
        let position = transform.translation;
        let direction = crate::scene::light::shine_direction(transform);
        let kind = match light.kind {
            crate::scene::light::LightKind::Sun => 0.0,
            crate::scene::light::LightKind::Point => 1.0,
        };
        uniform.items[slot] = GpuLight {
            position: [position.x, position.y, position.z, kind],
            direction: [direction.x, direction.y, direction.z, 0.0],
            color: [
                light.color[0] * light.intensity,
                light.color[1] * light.intensity,
                light.color[2] * light.intensity,
                0.0,
            ],
        };
        uniform.count[0] += 1;
    }
    uniform
}


/// A point inside the view of a camera at `eye` looking at `target`, with a
/// vertical field of view of `fov` radians, in a frame `aspect` (width over
/// height) wide. It is `depth_fraction` of the way from the eye to the
/// target, then moved right and up by `right_fraction` and `up_fraction` of
/// what the frame shows at that depth: 0 is the middle, 1 the edge of the
/// frame, and a negative number goes left or down.
fn spot_in_view(
    eye: glam::Vec3,
    target: glam::Vec3,
    fov: f32,
    aspect: f32,
    depth_fraction: f32,
    right_fraction: f32,
    up_fraction: f32,
) -> glam::Vec3 {
    let to_target = target - eye;
    let distance = to_target.length();
    let forward = if distance > 1e-6 {
        to_target / distance
    } else {
        -glam::Vec3::Z
    };
    // Looking straight up or down has no sideways direction of its own.
    let mut right = forward.cross(glam::Vec3::Y);
    if right.length_squared() < 1e-8 {
        right = glam::Vec3::X;
    }
    let right = right.normalize();
    let up = right.cross(forward);
    let depth = distance * depth_fraction;
    let half_height = depth * (fov * 0.5).tan();
    let half_width = half_height * aspect;
    eye + forward * depth + right * (half_width * right_fraction) + up * (half_height * up_fraction)
}

/// How far the point being orbited moves in the scene when the view is
/// dragged by (`dx`, `dy`) pixels, so the scene follows the cursor.
///
/// Ported from Blender's pan (GPL-2.0-or-later, Copyright Blender Authors):
/// `viewmove_apply` in view3d_navigate.cc turns the drag into scene units with
/// `ED_view3d_win_to_delta` (view3d_project.cc), using `zfac` from
/// `ED_view3d_calc_zfac`. For a perspective view `zfac` is the depth of the
/// orbited point along the view axis, which is `distance` here, so one pixel
/// is worth 2 * distance * tan(fov / 2) / height_pixels scene units. Blender's
/// mouse y grows upward and Flutter's grows downward, which is why a drag
/// down adds `up` and a drag right subtracts `right`.
fn pan_offset(
    distance: f32,
    fov: f32,
    height_pixels: f32,
    right: glam::Vec3,
    up: glam::Vec3,
    dx: f32,
    dy: f32,
) -> glam::Vec3 {
    let units_per_pixel = 2.0 * distance * (fov * 0.5).tan() / height_pixels;
    (up * dy - right * dx) * units_per_pixel
}


/// The viewport camera's (yaw, pitch) in radians for one of Blender's six
/// standard views. Husk's scene is Y-up and models face +Z (as in glTF), so
/// "front" looks from +Z, "right" from +X and "top" from +Y: the same sides
/// Blender shows for the same model after its glTF import.
fn standard_view_angles(name: &str) -> Option<(f32, f32)> {
    use std::f32::consts::{FRAC_PI_2, PI};
    match name {
        "front" => Some((0.0, 0.0)),
        "back" => Some((PI, 0.0)),
        "right" => Some((FRAC_PI_2, 0.0)),
        "left" => Some((-FRAC_PI_2, 0.0)),
        "top" => Some((0.0, FRAC_PI_2)),
        "bottom" => Some((0.0, -FRAC_PI_2)),
        _ => None,
    }
}

/// The address of a frame's pixels, or null when there is no frame yet. An
/// empty `Vec` still has an address (a placeholder that points at nothing),
/// and handing that to the window to read would crash it.
fn frame_address(frame: &[u8]) -> *const u8 {
    if frame.is_empty() {
        std::ptr::null()
    } else {
        frame.as_ptr()
    }
}

/// Whether the viewport is orthographic after the view has been rotated. A
/// standard view (front, top and so on) is orthographic, and turning it
/// goes back to perspective, but an orthographic view that was switched on by
/// hand (the 5 key) while looking from any other angle stays orthographic.
///
/// Ported from Blender (SPDX-FileCopyrightText: 2008 Blender Authors,
/// SPDX-License-Identifier: GPL-2.0-or-later): `ED_view3d_persp_ensure` in
/// view3d_utils.cc, the action Blender takes when the view is rotated. Husk
/// follows it as if Blender's "Auto Perspective" preference were on.
fn orthographic_after_rotating(orthographic: bool, axis_view: bool) -> bool {
    orthographic && !axis_view
}

/// The up direction of the viewport camera for a yaw and pitch. Unlike a
/// fixed world "up" it stays defined when the camera looks straight down or
/// up (the top and bottom views): from above it points towards the back of
/// the scene, from below towards the front.
fn camera_up(yaw: f32, pitch: f32) -> glam::Vec3 {
    let (sin_yaw, cos_yaw) = yaw.sin_cos();
    let (sin_pitch, cos_pitch) = pitch.sin_cos();
    let right = glam::Vec3::new(cos_yaw, 0.0, -sin_yaw);
    let forward = -glam::Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw);
    right.cross(forward)
}


const FRAME_MARGIN: f32 = 1.4;

/// How far back the viewport camera must stand to fit a sphere of `radius`
/// in the view so that it just touches the nearer edge of the frame (the
/// shorter of its height and its width). `fov` is the vertical field of view
/// in radians and `aspect` is the frame's width over its height. Orthographic
/// views use the same distance, because Husk's orthographic window shows what
/// the perspective view shows at the orbited point.
///
/// Ported from Blender (SPDX-FileCopyrightText: 2008 Blender Authors,
/// SPDX-License-Identifier: GPL-2.0-or-later): `ED_view3d_radius_to_dist` in
/// view3d_utils.cc, called with `use_aspect` on. Blender gets its angle from
/// the lens and sensor size and then multiplies the distance by the frame's
/// aspect (turned to at least 1); Husk's view is a fixed angle from top to
/// bottom, so the fit is worked out from that angle directly.
fn radius_to_dist(radius: f32, fov: f32, aspect: f32) -> f32 {
    radius / ((fov * 0.5).tan() * aspect.min(1.0))
}

/// Where the viewport camera should orbit, and how far back it should stand,
/// to see a whole box from `low` to `high`: the middle of the box, and far
/// enough back that a sphere as wide as the box's longest side, plus the
/// margin, fits the frame. The distance is None (only the target moves) when
/// the view is orthographic and the box is a single point.
///
/// Ported from Blender (SPDX-FileCopyrightText: 2023 Blender Authors,
/// SPDX-License-Identifier: GPL-2.0-or-later): `view3d_from_minmax` in
/// view3d_navigate_view_all.cc.
fn frame_bounds(
    low: glam::Vec3,
    high: glam::Vec3,
    fov: f32,
    aspect: f32,
    orthographic: bool,
) -> (glam::Vec3, Option<f32>) {
    let target = (low + high) * 0.5;
    let size = (high - low).max_element();
    if orthographic && size < 0.0001 {
        return (target, None);
    }
    let distance = radius_to_dist(size * 0.5 * FRAME_MARGIN, fov, aspect);
    (target, Some(distance))
}

/// The size, compared with a body `body_height` tall, at which that body fills
/// `share` (0 to 1) of the height of a view with a vertical field of view of
/// `fov` radians, seen from `distance` away. Orthographic views use the same
/// numbers, as in `frame_bounds`.
fn scale_to_fill_view(distance: f32, fov: f32, body_height: f32, share: f32) -> f32 {
    2.0 * distance * (fov * 0.5).tan() * share / body_height
}

/// What the ground grid's shader reads: the camera, the camera's distance
/// from what it looks at, and the colour of the plain grid lines.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct GridUniform {
    view_proj: [[f32; 4]; 4],
    inverse_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    params: [f32; 4],
    line_color: [f32; 4],
}

/// How bright the ground grid's lines are: light on a dark background and
/// dark on a light one, so they show on either.
fn grid_line_brightness(red: f64, green: f64, blue: f64) -> f32 {
    let brightness = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    if brightness > 0.5 {
        0.1
    } else {
        0.8
    }
}

/// What the background gradient's shader reads: the colour at the top, the
/// colour at the bottom, and where the gradient starts and how tall it is
/// (in pixel rows).
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct BackgroundUniform {
    top: [f32; 4],
    bottom: [f32; 4],
    span: [f32; 4],
}

/// Packs the background gradient for the shader. `frame_top` and
/// `frame_height` are the pixel rows the gradient runs over.
fn background_uniform(
    top: [f32; 3],
    bottom: [f32; 3],
    frame_top: f32,
    frame_height: f32,
) -> BackgroundUniform {
    BackgroundUniform {
        top: [top[0], top[1], top[2], 1.0],
        bottom: [bottom[0], bottom[1], bottom[2], 1.0],
        span: [frame_top, frame_height, 0.0, 0.0],
    }
}

/// What the shader reads in `material.z` for one object: 0 for the normal
/// look, or the number of the bone whose weights to show plus 1. Only the
/// active object is ever shown this way.
fn weight_view_flag(weight_view: Option<usize>, is_active: bool) -> f32 {
    match weight_view {
        Some(bone) if is_active && bone < MAX_BONES => bone as f32 + 1.0,
        _ => 0.0,
    }
}

/// What the shader reads for dual quaternion skinning: for every bone a real
/// quaternion and a dual quaternion (x, y, z, w each), made from the same
/// skinning matrices and padded with "no movement" up to `MAX_BONES`.
fn dual_quat_data(matrices: &[glam::Mat4]) -> Vec<[[f32; 4]; 2]> {
    let mut data: Vec<[[f32; 4]; 2]> = matrices
        .iter()
        .take(MAX_BONES)
        .map(|matrix| crate::rig::dual_quat::DualQuat::from_matrix(*matrix).to_gpu())
        .collect();
    data.resize(MAX_BONES, crate::rig::dual_quat::DualQuat::IDENTITY.to_gpu());
    data
}

/// One drawable thing in the scene: its own geometry, its own bone
/// matrices, and its own placement and colour.
struct RenderObject {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    num_indices: u32,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    bone_matrices_buffer: wgpu::Buffer,
    /// The same bones as dual quaternions, for Preserve volume.
    bone_dual_quats_buffer: wgpu::Buffer,
    /// Whether the skin is blended with dual quaternions instead of matrices.
    preserve_volume: bool,
    bone_bind_group: wgpu::BindGroup,
    /// The emissive colour and the strength of the normal map (see
    /// `SceneUniform::emission_params`).
    emission_params: [f32; 4],
    /// The ids of the pictures on the extra maps (see `MapKind`), in slot order.
    map_ids: [Option<u64>; 5],
    /// How the base colour image is mapped (see `SceneUniform::texture_params`).
    texture_params: [f32; 4],
    /// The id of the image the object wears, if any (see `Renderer::set_object_image`).
    image_id: Option<u64>,
    mesh_data: std::sync::Arc<crate::geometry::mesh::MeshData>,
    model: glam::Mat4,
    base_color: [f32; 4],
    /// Whether the object is drawn into the shadow maps (a mesh is, the
    /// markers of cameras, lights and rigs are not).
    #[allow(dead_code)]
    casts_shadow: bool,
    // Roughness, metalness and two unused values, as the shader reads them.
    material: [f32; 4],
}
/// A scene camera as the renderer needs it: where it sits and faces (no
/// scale), its vertical field of view, and the shape (width / height) of
/// the output frame it is framed for.
#[derive(Clone, Copy, Debug)]
pub struct CameraView {
    pub world: glam::Mat4,
    pub fov_degrees: f32,
    pub frame_aspect: f32,
}

/// The GPU side of shadows: the shadow maps (a layer for each sun, six for
/// each point light), what draws into them, and the ground that shows them.
struct ShadowGpu {
    /// The textures are kept here; the views below are what is used.
    #[allow(dead_code)]
    sun_texture: wgpu::Texture,
    #[allow(dead_code)]
    point_texture: wgpu::Texture,
    /// One view of each layer, to draw into.
    sun_layers: Vec<wgpu::TextureView>,
    point_layers: Vec<wgpu::TextureView>,
    /// What the shader reads about shadows (see `ShadowUniform`).
    buffer: wgpu::Buffer,
    /// The shadow pass's own group 3: only `buffer`, because a texture
    /// cannot be drawn into and read in the same pass.
    pass_bind_group: wgpu::BindGroup,
    /// Draws the objects' depth into a shadow map.
    pipeline: wgpu::RenderPipeline,
    /// Draws the ground that shows the shadows.
    ground_pipeline: wgpu::RenderPipeline,
    ground_pipeline_msaa: Option<wgpu::RenderPipeline>,
    ground_buffer: wgpu::Buffer,
    ground_bind_group: wgpu::BindGroup,
}

/// The lights the shader shines (as `lights_uniform` packed them), in the form
/// the shadow plan wants: a placement and a light each. Only what the plan
/// reads is carried over: where a light is, which way it faces, its kind and
/// whether it shines at all. Planning from the packed lights means the shadows
/// always agree with the light the shader shines.
fn lights_for_shadows(
    packed: &LightsUniform,
) -> Vec<(crate::scene::transform::Transform, crate::scene::light::Light)> {
    packed
        .items
        .iter()
        .take((packed.count[0] as usize).min(MAX_LIGHTS))
        .map(|item| {
            let mut transform = crate::scene::transform::Transform::default();
            transform.translation =
                glam::Vec3::new(item.position[0], item.position[1], item.position[2]);
            let direction =
                glam::Vec3::new(item.direction[0], item.direction[1], item.direction[2]);
            if direction.length_squared() > 1e-12 {
                transform.rotation =
                    glam::Quat::from_rotation_arc(-glam::Vec3::Z, direction.normalize());
            }
            let kind = if item.position[3] > 0.5 {
                crate::scene::light::LightKind::Point
            } else {
                crate::scene::light::LightKind::Sun
            };
            let brightness = item.color[0].max(item.color[1]).max(item.color[2]);
            let light = crate::scene::light::Light {
                kind,
                color: [1.0, 1.0, 1.0],
                intensity: brightness,
            };
            (transform, light)
        })
        .collect()
}

/// How much GPU memory images that no object wears may keep before they are
/// let go.
const IMAGE_CACHE_KEEP_BYTES: usize = 128 * 1024 * 1024;

/// The GPU copy of one image: its texture with every smaller copy (mipmap).
struct ImageGpu {
    #[allow(dead_code)]
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// The pixels this is a copy of, to tell a different image that got the
    /// same id (a project was opened) from the same one.
    source: std::sync::Weak<crate::scene::texture::ImageData>,
    bytes: usize,
}

/// A 1 by 1 white texture, worn by every object that has no image: multiplying
/// by white changes nothing.
fn make_white_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("husk_white_texture"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &[255, 255, 255, 255],
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

/// The one sampler every image uses: smooth, with the image repeating past its
/// edges and blending between its smaller copies.
fn make_image_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("husk_image_sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    })
}

/// The bind group of one object: its uniform, and the image it wears.
fn object_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("husk_object_bind_group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

/// Puts an image on the GPU, with its smaller copies. A graphics card that runs
/// out of memory or refuses the texture gives an Err with a message instead of
/// stopping the program.
fn upload_image(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &std::sync::Arc<crate::scene::texture::ImageData>,
) -> Result<ImageGpu, String> {
    let limit = device.limits().max_texture_dimension_2d;
    if image.width > limit || image.height > limit {
        return Err(format!(
            "This graphics card cannot hold an image of {} x {} pixels",
            image.width, image.height
        ));
    }
    let levels = image.mip_levels();
    device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("husk_image_texture"),
        size: wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1 + levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let write = |level: u32, width: u32, height: u32, pixels: &[u8]| {
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    };
    write(0, image.width, image.height, &image.pixels);
    for (index, level) in levels.iter().enumerate() {
        write(index as u32 + 1, level.width, level.height, &level.pixels);
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let validation = pollster::block_on(device.pop_error_scope());
    let memory = pollster::block_on(device.pop_error_scope());
    if let Some(error) = validation.or(memory) {
        return Err(format!("The graphics card could not take the image: {error}"));
    }
    Ok(ImageGpu {
        texture,
        view,
        source: std::sync::Arc::downgrade(image),
        bytes: image.byte_len() / 3 * 4,
    })
}

/// One texture of an object's bind group (bindings 3 to 7 are its extra maps).
fn texture_layout_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// The bind group of one object from the pictures it wears: its base colour, then
/// its normal, roughness, metalness, occlusion and emissive maps.
fn object_bind_group_views(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    views: [&wgpu::TextureView; 6],
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let mut entries = vec![
        wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform_buffer.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::Sampler(sampler),
        },
    ];
    for (slot, view) in views.into_iter().enumerate() {
        entries.push(wgpu::BindGroupEntry {
            binding: if slot == 0 { 1 } else { slot as u32 + 2 },
            resource: wgpu::BindingResource::TextureView(view),
        });
    }
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("husk_object_bind_group"),
        layout,
        entries: &entries,
    })
}

/// Puts a picture that holds numbers (a normal, roughness, metalness or occlusion
/// map) on the GPU, read as it is and not as colours, with its smaller copies. A
/// graphics card that runs out of memory or refuses the texture gives an Err with a
/// message instead of stopping the program.
fn upload_linear_image(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &std::sync::Arc<crate::scene::texture::ImageData>,
) -> Result<ImageGpu, String> {
    let limit = device.limits().max_texture_dimension_2d;
    if image.width > limit || image.height > limit {
        return Err(format!(
            "This graphics card cannot hold an image of {} x {} pixels",
            image.width, image.height
        ));
    }
    let levels = image.mip_levels_linear();
    device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("husk_map_texture"),
        size: wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1 + levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let write = |level: u32, width: u32, height: u32, pixels: &[u8]| {
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    };
    write(0, image.width, image.height, &image.pixels);
    for (index, level) in levels.iter().enumerate() {
        write(index as u32 + 1, level.width, level.height, &level.pixels);
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let validation = pollster::block_on(device.pop_error_scope());
    let memory = pollster::block_on(device.pop_error_scope());
    if let Some(error) = validation.or(memory) {
        return Err(format!("The graphics card could not take the image: {error}"));
    }
    Ok(ImageGpu {
        texture,
        view,
        source: std::sync::Arc::downgrade(image),
        bytes: image.byte_len() / 3 * 4,
    })
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    texture: wgpu::Texture,
    output_buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    last_frame: Vec<u8>,
    retired_frames: Vec<Vec<u8>>,
    pipeline: wgpu::RenderPipeline,
    objects: Vec<RenderObject>,
    active_object: usize,
    bind_group_layout: wgpu::BindGroupLayout,
    bone_bind_group_layout: wgpu::BindGroupLayout,
    lights_buffer: wgpu::Buffer,
    lights_bind_group: wgpu::BindGroup,
    world_buffer: wgpu::Buffer,
    world_bind_group: wgpu::BindGroup,
    clear_color: wgpu::Color,
    frame_time_total: Duration,
    frame_time_count: u32,
    #[allow(dead_code)]
    depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,
    last_view_proj: glam::Mat4,
    orbit_yaw: f32,
    orbit_pitch: f32,
    orbit_distance: f32,
    /// Whether the viewport looks without perspective (see `orthographic`).
    orthographic: bool,
    /// Whether the viewport is looking exactly down one of the six standard
    /// views (front, back, right, left, top, bottom). Orbiting ends it.
    axis_view: bool,
    orbit_target: glam::Vec3,
    scene_camera: Option<CameraView>,
        camera_view_on: bool,
    grid_pipeline: wgpu::RenderPipeline,
    grid_buffer: wgpu::Buffer,
    grid_bind_group: wgpu::BindGroup,
    /// Whether the ground grid is drawn (it never is in the shape tray's
    /// previews, and not while looking through the scene camera).
    show_grid: bool,
    background_pipeline: wgpu::RenderPipeline,
    background_buffer: wgpu::Buffer,
    background_bind_group: wgpu::BindGroup,
    /// The colour at the top of the background gradient. The bottom colour
    /// is `clear_color`.
    background_top: [f32; 3],
    /// Whether the background is a gradient (never in the shape tray's
    /// previews, which need a plain background to cut out).
    gradient_on: bool,
    /// The bone whose weights the active object is drawn as colours of (blue
    /// for 0 up to red for 1), or None for the normal look.
    weight_view: Option<usize>,
    /// How many samples each pixel is drawn with: 1, or `SAMPLES_NORMAL` with
    /// anti-aliasing (see `set_high_quality`).
    samples: u32,
    /// The multisampled colour target the scene is drawn into, which is then
    /// resolved into `texture`. None with one sample.
    #[allow(dead_code)]
    msaa_texture: Option<wgpu::Texture>,
    msaa_view: Option<wgpu::TextureView>,
    /// The same three pipelines made for `samples` samples. None for a
    /// renderer started without anti-aliasing (the shape tray's previews).
    pipeline_msaa: Option<wgpu::RenderPipeline>,
    grid_pipeline_msaa: Option<wgpu::RenderPipeline>,
    background_pipeline_msaa: Option<wgpu::RenderPipeline>,
    /// The shadow maps and what draws and shows them (see `ShadowGpu`).
    shadow: ShadowGpu,
    /// Whether this renderer has shadow maps of full size (the viewport) or of
    /// 1 by 1 pixel (the shape tray's previews, which never have shadows).
    shadow_capable: bool,
    /// The World's Shadows switch, and how dark and how soft shadows are.
    world_shadows: bool,
    shadow_settings: ShadowSettings,
    /// Whether the viewport's quality allows shadows (Normal does, Low does not).
    quality_shadows: bool,
    /// The lights as the shader has them: the shadows are planned from them.
    shadow_lights: Mutex<LightsUniform>,
    /// Set when anything the shadows depend on changes: the maps are drawn
    /// again at the next frame, and not before.
    shadows_dirty: AtomicBool,
    /// Whether the maps hold shadows now (the ground shows them only then).
    shadows_drawn: bool,
    /// Whether every object is drawn with the UV checker (see `set_uv_checker`).
    uv_checker: bool,
    /// The 1 by 1 white texture objects without an image wear, and the sampler
    /// every image uses.
    #[allow(dead_code)]
    white_texture: wgpu::Texture,
    white_view: wgpu::TextureView,
    image_sampler: wgpu::Sampler,
    /// The GPU copy of every image an object wears, by the image's id.
    image_cache: std::collections::HashMap<u64, ImageGpu>,
    /// The GPU copy of every picture used as a normal, roughness, metalness or
    /// occlusion map (read as numbers, not colours), by the picture's id.
    linear_cache: std::collections::HashMap<u64, ImageGpu>,
}

const BYTES_PER_PIXEL: u32 = 4;

/// The number of samples per pixel of the viewport at Normal quality (MSAA).
const SAMPLES_NORMAL: u32 = 4;

impl Renderer {
    pub fn new(width: u32, height: u32, mesh: crate::geometry::mesh::MeshData) -> Self {
        pollster::block_on(Self::new_async(width, height, mesh, SAMPLES_NORMAL))
    }

    /// A renderer that draws one sample per pixel (no anti-aliasing): the
    /// shape tray's previews, whose transparent background needs edges that
    /// are not blended.
    pub fn new_plain(width: u32, height: u32, mesh: crate::geometry::mesh::MeshData) -> Self {
        pollster::block_on(Self::new_async(width, height, mesh, 1))
    }

async fn new_async(
        width: u32,
        height: u32,
        mesh: crate::geometry::mesh::MeshData,
        samples: u32,
    ) -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..Default::default()
        });

        // Prefer a real GPU. If none can be used, fall back to a software
        // adapter (slow, but the program runs instead of closing), and only
        // give up when there is neither.
        let adapter = match instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
        {
            Some(adapter) => adapter,
            None => {
                eprintln!("Husk: no usable GPU was found, trying the software renderer");
                instance
                    .request_adapter(&wgpu::RequestAdapterOptions {
                        power_preference: wgpu::PowerPreference::LowPower,
                        compatible_surface: None,
                        force_fallback_adapter: true,
                    })
                    .await
                    .expect("Failed to find a suitable GPU adapter, or a software one")
            }
        };


        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default(), None)
            .await
            .expect("Failed to create wgpu device");

        // Anti-aliasing needs the GPU to support the sample count for both the
        // colour and the depth format, and a software renderer is too slow for it.
        // Only the viewport asks for anti-aliasing, and only the viewport has
        // shadows: the shape tray's previews ask for one sample.
        let with_shadows = samples > 1;
        let samples = if samples > 1
           && adapter.get_info().device_type != wgpu::DeviceType::Cpu
            && adapter
                .get_texture_format_features(wgpu::TextureFormat::Rgba8Unorm)
                .flags
                .sample_count_supported(samples)
            && adapter
                .get_texture_format_features(wgpu::TextureFormat::Depth32Float)
                .flags
                .sample_count_supported(samples)
        {
            samples
        } else {
            1
        };

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("husk_offscreen_texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });

        // GPU texture-to-buffer copies require each row's byte stride to be
        // a multiple of COPY_BYTES_PER_ROW_ALIGNMENT (256) most
        // resolutions don't naturally land on that boundary, so the
        // readback buffer is sized to the *padded* row width, and the
        // padding gets stripped back out afterward (see render_frame).
        let unpadded_bytes_per_row = width * BYTES_PER_PIXEL;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = (unpadded_bytes_per_row + align - 1) / align * align;

        let output_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("husk_readback_buffer"),
            size: (padded_bytes_per_row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("husk_cube_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

                let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("husk_depth_texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,

            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (msaa_texture, msaa_view) = Self::make_msaa_target(&device, width, height, samples);

        let bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("husk_scene_bind_group_layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    texture_layout_entry(3),
                    texture_layout_entry(4),
                    texture_layout_entry(5),
                    texture_layout_entry(6),
                    wgpu::BindGroupLayoutEntry {
                        binding: 7,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let bone_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("husk_bone_bind_group_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

    let (white_texture, white_view) = make_white_texture(&device, &queue);
        let image_sampler = make_image_sampler(&device);
        let lights_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("husk_lights_bind_group_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        // No lights yet: the shader uses the light that follows the camera.
        let lights_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("husk_lights_buffer"),
            contents: bytemuck::bytes_of(&lights_uniform(&[])),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let lights_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("husk_lights_bind_group"),
            layout: &lights_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: lights_buffer.as_entire_binding(),
            }],
        });

// The shadow maps, made once: a layer for each sun and six for each point
        // light (one per way along each axis). The shape tray's previews never
        // have shadows, so theirs are 1 by 1 pixel.
        let (sun_shadow_size, point_shadow_size) = if with_shadows {
            (SUN_SHADOW_SIZE, POINT_SHADOW_SIZE)
        } else {
            (1, 1)
        };
        let sun_shadow_layer_count = MAX_SUN_SHADOWS as u32;
        let point_shadow_layer_count = (MAX_POINT_SHADOWS * POINT_FACES) as u32;
        let make_shadow_texture = |label: &str, size: u32, layers: u32| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: layers,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let sun_shadow_texture = make_shadow_texture(
            "husk_sun_shadow_maps",
            sun_shadow_size,
            sun_shadow_layer_count,
        );
        let point_shadow_texture = make_shadow_texture(
            "husk_point_shadow_maps",
            point_shadow_size,
            point_shadow_layer_count,
        );
        // One view of each layer to draw into, and one view of all the layers
        // to read.
        let shadow_layer_views = |texture: &wgpu::Texture, layers: u32| -> Vec<wgpu::TextureView> {
            (0..layers)
                .map(|layer| {
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        label: Some("husk_shadow_layer_view"),
                        dimension: Some(wgpu::TextureViewDimension::D2),
                        base_array_layer: layer,
                        array_layer_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect()
        };
        let sun_shadow_layers = shadow_layer_views(&sun_shadow_texture, sun_shadow_layer_count);
        let point_shadow_layers =
            shadow_layer_views(&point_shadow_texture, point_shadow_layer_count);
        let sun_shadow_array_view = sun_shadow_texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("husk_sun_shadow_array_view"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let point_shadow_array_view =
            point_shadow_texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("husk_point_shadow_array_view"),
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("husk_shadow_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        // No shadows until the first frame plans some.
        let no_shadows: ShadowUniform = bytemuck::Zeroable::zeroed();
        let shadow_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("husk_shadow_buffer"),
            contents: bytemuck::bytes_of(&no_shadows),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let world_bind_group_layout =
               device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("husk_world_bind_group_layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2Array,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2Array,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let world_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("husk_world_buffer"),
            contents: bytemuck::bytes_of(&crate::scene::world::World::default().shader_values()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let world_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("husk_world_bind_group"),
            layout: &world_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: shadow_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&sun_shadow_array_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&point_shadow_array_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
                wgpu::BindGroupEntry {
                binding: 0,
                resource: world_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("husk_pipeline_layout"),
            bind_group_layouts: &[
                &bind_group_layout,
                &bone_bind_group_layout,
                &lights_bind_group_layout,
                &world_bind_group_layout,
            ],
                push_constant_ranges: &[],
        });

        let make_pipeline = |count: u32| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("husk_cube_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Vertex::desc()],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

let pipeline = make_pipeline(1);
        let pipeline_msaa = if samples > 1 {
            Some(make_pipeline(samples))
        } else {
            None
        };

// The shadow pass draws the objects into the shadow maps as each light
        // sees them. It has the objects' own groups 0 and 1 (placement and
        // pose) and the lights' group 2, but its group 3 holds only the shadow
        // numbers: a texture cannot be drawn into and read in the same pass.
        let shadow_pass_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("husk_shadow_pass_bind_group_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        let shadow_pass_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("husk_shadow_pass_bind_group"),
            layout: &shadow_pass_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 1,
                resource: shadow_buffer.as_entire_binding(),
            }],
        });
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("husk_shadow_pipeline_layout"),
                bind_group_layouts: &[
                    &bind_group_layout,
                    &bone_bind_group_layout,
                    &lights_bind_group_layout,
                    &shadow_pass_layout,
                ],
                push_constant_ranges: &[],
            });
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("husk_shadow_pipeline"),
            layout: Some(&shadow_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_shadow",
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Vertex::desc()],
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState {
                count: 1,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        // The ground that shows the shadows: a big square at y = 0 with the
        // same groups as the objects, drawn after them and before the grid,
        // black and see-through where it is lit.
        let make_ground_pipeline = |count: u32| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("husk_ground_shadow_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_ground",
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_ground",
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });
        let ground_pipeline = make_ground_pipeline(1);
        let ground_pipeline_msaa = if samples > 1 {
            Some(make_ground_pipeline(samples))
        } else {
            None
        };
        let ground_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("husk_ground_buffer"),
            size: std::mem::size_of::<SceneUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ground_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("husk_ground_bind_group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ground_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&white_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&white_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&white_view),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&white_view),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(&white_view),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(&white_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&image_sampler),
            }],
        });
        let shadow_gpu = ShadowGpu {
            sun_texture: sun_shadow_texture,
            point_texture: point_shadow_texture,
            sun_layers: sun_shadow_layers,
            point_layers: point_shadow_layers,
            buffer: shadow_buffer,
            pass_bind_group: shadow_pass_bind_group,
            pipeline: shadow_pipeline,
            ground_pipeline,
            ground_pipeline_msaa,
            ground_buffer,
            ground_bind_group,
        };

        // The ground grid: drawn after the objects, tested against their
        // depth but not writing any, and blended over them.
        let grid_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("husk_grid_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("grid.wgsl").into()),
        });
        let grid_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("husk_grid_bind_group_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        let grid_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("husk_grid_buffer"),
            size: std::mem::size_of::<GridUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let grid_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("husk_grid_bind_group"),
            layout: &grid_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: grid_buffer.as_entire_binding(),
            }],
        });
        let grid_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("husk_grid_pipeline_layout"),
            bind_group_layouts: &[&grid_bind_group_layout],
            push_constant_ranges: &[],
        });
        let make_grid_pipeline = |count: u32| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("husk_grid_pipeline"),
            layout: Some(&grid_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &grid_shader,
                entry_point: "vs_main",
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &grid_shader,
                entry_point: "fs_main",
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
             multiview: None,
            cache: None,
        });

let grid_pipeline = make_grid_pipeline(1);
        let grid_pipeline_msaa = if samples > 1 {
            Some(make_grid_pipeline(samples))
        } else {
            None
        };

        // The background gradient: one full-screen pass drawn before the
        // objects, ignoring depth.
        let background_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("husk_background_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("background.wgsl").into()),
        });
        let background_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("husk_background_bind_group_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
        let background_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("husk_background_buffer"),
            size: std::mem::size_of::<BackgroundUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let background_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("husk_background_bind_group"),
            layout: &background_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: background_buffer.as_entire_binding(),
            }],
        });
        let background_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("husk_background_pipeline_layout"),
                bind_group_layouts: &[&background_bind_group_layout],
                push_constant_ranges: &[],
            });
            let make_background_pipeline = |count: u32| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("husk_background_pipeline"),
            layout: Some(&background_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &background_shader,
                entry_point: "vs_main",
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &background_shader,
                entry_point: "fs_main",
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
             multiview: None,
            cache: None,
        });
        let background_pipeline = make_background_pipeline(1);
        let background_pipeline_msaa = if samples > 1 {
            Some(make_background_pipeline(samples))
        } else {
            None
        };

        let mut orbit_target = glam::Vec3::ZERO;
        let mut orbit_distance = 3.354_102_f32;
        if !mesh.positions.is_empty() {
            let mut bounds_min = glam::Vec3::splat(f32::MAX);
            let mut bounds_max = glam::Vec3::splat(f32::MIN);
            for position in &mesh.positions {
                let p = glam::Vec3::from(*position);
                bounds_min = bounds_min.min(p);
                bounds_max = bounds_max.max(p);
            }
            orbit_target = (bounds_min + bounds_max) * 0.5;
            let extent = bounds_max - bounds_min;
            let longest_side = extent.x.max(extent.y).max(0.1);
            orbit_distance =
                (longest_side * 0.5 / (std::f32::consts::FRAC_PI_4 * 0.5).tan()) * 1.25;
        }

        let first_object = Self::create_object_with_textures(
            &white_view,
            &image_sampler,
            &device,
            &bind_group_layout,
            &bone_bind_group_layout,
            mesh,
            glam::Mat4::IDENTITY,
            OBJECT_COLORS[0],
        );

        Self {
            device,
            queue,
            texture,
            output_buffer,
            width,
            height,
            last_frame: Vec::new(),
            retired_frames: Vec::new(),
            pipeline,
            objects: vec![first_object],
            active_object: 0,
            bind_group_layout,
            bone_bind_group_layout,
            lights_buffer,
            lights_bind_group,
            world_buffer,
            world_bind_group,
            clear_color: wgpu::Color {
                r: 0.05,
                g: 0.05,
                b: 0.08,
                a: 1.0,
            },
            frame_time_total: Duration::ZERO,
            frame_time_count: 0,
            depth_texture,
            depth_view,
            last_view_proj: glam::Mat4::IDENTITY,
            orbit_yaw: 0.0,
            orbit_pitch: 0.463_65,
            orbit_distance: 3.354_102,
             orbit_target,
            orthographic: false,
            axis_view: false,
            scene_camera: None,
            camera_view_on: false,
            grid_pipeline,
            grid_buffer,
            grid_bind_group,
            show_grid: true,
            background_pipeline,
            background_buffer,
            background_bind_group,
            background_top: crate::scene::world::World::default().background_top,
            gradient_on: false,
            weight_view: None,
            samples,
            msaa_texture,
            msaa_view,
            pipeline_msaa,
            grid_pipeline_msaa,
            background_pipeline_msaa,
            shadow: shadow_gpu,
            shadow_capable: with_shadows,
            world_shadows: true,
            shadow_settings: ShadowSettings::default(),
            quality_shadows: true,
            shadow_lights: Mutex::new(bytemuck::Zeroable::zeroed()),
            shadows_dirty: AtomicBool::new(true),
            shadows_drawn: false,
            uv_checker: false,
            white_texture,
            white_view,
            image_sampler,
            image_cache: std::collections::HashMap::new(),
            linear_cache: std::collections::HashMap::new(),
        }
        }

    /// Builds the GPU resources for one drawable object: its own geometry,
    /// its own uniform (carrying its placement and colour) and its own
    /// bone matrices, starting at the plain no-skin defaults.
fn create_object_with_textures(
        white_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
       device: &wgpu::Device,
        bind_group_layout: &wgpu::BindGroupLayout,
        bone_bind_group_layout: &wgpu::BindGroupLayout,
        mesh: impl Into<std::sync::Arc<crate::geometry::mesh::MeshData>>,
        model: glam::Mat4,
        base_color: [f32; 4],
    ) -> RenderObject {
    let mesh: std::sync::Arc<crate::geometry::mesh::MeshData> = mesh.into();
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("husk_scene_uniform_buffer"),
            size: std::mem::size_of::<SceneUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("husk_object_bind_group"),
            layout: bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(white_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(white_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(white_view),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(white_view),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(white_view),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(white_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            }],
        });

        let identity_bone_matrices: Vec<[[f32; 4]; 4]> =
            vec![glam::Mat4::IDENTITY.to_cols_array_2d(); MAX_BONES];

        let bone_matrices_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("husk_bone_matrices_buffer"),
            contents: bytemuck::cast_slice(&identity_bone_matrices),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let identity_dual_quats: Vec<[[f32; 4]; 2]> =
            vec![crate::rig::dual_quat::DualQuat::IDENTITY.to_gpu(); MAX_BONES];

        let bone_dual_quats_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("husk_bone_dual_quats_buffer"),
            contents: bytemuck::cast_slice(&identity_dual_quats),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let bone_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("husk_bone_bind_group"),
            layout: bone_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: bone_matrices_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: bone_dual_quats_buffer.as_entire_binding(),
            }],
        });

        // Fully weighted to bone 0, which holds an identity matrix: a
        // mathematical no-op until real skin weights arrive.
        let vertices: Vec<Vertex> = mesh
            .positions
            .iter()
            .zip(mesh.normals.iter())
            .enumerate()
            .map(|(index, (position, normal))| Vertex {
            position: *position,
                normal: *normal,
                joint_indices: [0, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
                uv: mesh.uv_at(index),
            })
            .collect();

        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("husk_mesh_vertex_buffer"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("husk_mesh_index_buffer"),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        let num_indices = mesh.indices.len() as u32;

        RenderObject {
            vertex_buffer,
            index_buffer,
            num_indices,
            uniform_buffer,
            bind_group,
            bone_matrices_buffer,
             bone_bind_group,
            bone_dual_quats_buffer,
            preserve_volume: false,
            mesh_data: mesh,
            model,
            base_color,
            material: [0.4, 0.2, 0.0, 0.0],
            casts_shadow: true,
            texture_params: [1.0, 1.0, 0.0, 0.0],
            image_id: None,
            emission_params: [0.0; 4],
            map_ids: [None; 5],
        }
        }

    pub fn render_preview(mesh: crate::geometry::mesh::MeshData, size: u32) -> Vec<u8> {
        // A light neutral grey-blue, so the shape reads on the dark panel.
        const PREVIEW_COLOR: [f32; 4] = [0.70, 0.72, 0.76, 1.0];
        let mut renderer = Renderer::new_plain(size, size, mesh);
        renderer.show_grid = false;
        renderer.objects[0].base_color = PREVIEW_COLOR;
        // Fit the whole shape (its bounding sphere) in the frame, so every
        // preview fills about the same share of its tile.
        let centre = renderer.orbit_target;
        let radius = renderer.objects[0]
            .mesh_data
            .positions
            .iter()
            .map(|p| (glam::Vec3::from(*p) - centre).length())
            .fold(0.0_f32, f32::max)
            .max(0.01);
        renderer.orbit_distance = radius / (std::f32::consts::FRAC_PI_4 * 0.5).sin() * 1.1;
        // A three-quarter view from slightly above.
        renderer.orbit(0.6, 0.15);
        renderer.render_frame();
        let mut pixels = renderer.last_frame.clone();
        // The corner pixel is always background (the camera frames the
        // shape with a margin), and the renderer does not blend edges, so
        // every pixel of exactly that colour is background: make it
        // transparent.
        if pixels.len() >= 4 {
            let background = [pixels[0], pixels[1], pixels[2], pixels[3]];
            for pixel in pixels.chunks_exact_mut(4) {
                if pixel[..] == background[..] {
                    pixel.copy_from_slice(&[0, 0, 0, 0]);
                }
            }
        }
        pixels
    }
    /// The scene camera the viewport is looking through right now, if it is.
    fn camera_through(&self) -> Option<CameraView> {
        if self.camera_view_on {
            self.scene_camera
        } else {
            None
        }
    }

    /// Tells the renderer which camera the scene has (None if it has none),
    /// where it is and what it sees. With no camera, camera view switches
    /// itself off.
    pub fn set_scene_camera(&mut self, camera: Option<CameraView>) {
        self.scene_camera = camera;
        if camera.is_none() {
            self.camera_view_on = false;
        }
    }

    /// Starts or stops looking through the scene camera. Returns whether
    /// the viewport is looking through it now: false when asked to start
    /// but the scene has no camera.
    pub fn set_camera_view(&mut self, on: bool) -> bool {
        self.camera_view_on = on && self.scene_camera.is_some();
        self.camera_view_on
    }

    /// Whether the viewport is looking through the scene camera.
    pub fn camera_view_active(&self) -> bool {
        self.camera_view_on
    }

    /// While looking through the scene camera: where the output frame sits
    /// in the viewport, as (x, y, width, height) in pixels. None otherwise.
    pub fn camera_frame_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let camera = self.camera_through()?;
        Some(crate::scene::camera::frame_rect(
            self.width as f32,
            self.height as f32,
            camera.frame_aspect,
        ))
    }

    /// Where the viewport camera is in the scene.
    fn eye(&self) -> glam::Vec3 {
        self.orbit_target
            + self.orbit_distance
                * glam::Vec3::new(
                    self.orbit_pitch.cos() * self.orbit_yaw.sin(),
                    self.orbit_pitch.sin(),
                    self.orbit_pitch.cos() * self.orbit_yaw.cos(),
                )
    }

    pub fn add_camera_at_view(
        &mut self,
        mesh: crate::geometry::mesh::MeshData,
    ) -> (usize, glam::Mat4, [f32; 4]) {
        const CAMERA_COLOR: [f32; 4] = [0.75, 0.75, 0.78, 1.0];
        // Off to the side and above, inside the view, aimed at what the
        // viewport is looking at: seen from outside, like a cameraman.
        let position = spot_in_view(
            self.eye(),
            self.orbit_target,
            std::f32::consts::FRAC_PI_4,
            self.width as f32 / self.height as f32,
            0.55,
            0.55,
            0.35,
        );
        let placed =
            glam::Mat4::look_at_rh(position, self.orbit_target, glam::Vec3::Y).inverse();
        let model = placed * glam::Mat4::from_scale(glam::Vec3::splat(self.orbit_distance * 0.06));
        let index = self.add_object(mesh, model, CAMERA_COLOR);
            self.objects[index].casts_shadow = false;
        (index, model, CAMERA_COLOR)
    }

    pub fn add_light_at_view(
        &mut self,
        mesh: crate::geometry::mesh::MeshData,
    ) -> (usize, glam::Mat4, [f32; 4]) {
        const LIGHT_COLOR: [f32; 4] = [0.98, 0.84, 0.35, 1.0];
        // Upper left, inside the view, so a new light is always on screen.
        let position = spot_in_view(
            self.eye(),
            self.orbit_target,
            std::f32::consts::FRAC_PI_4,
            self.width as f32 / self.height as f32,
            0.7,
            -0.6,
            0.6,
        );
        let placed =
            glam::Mat4::look_at_rh(position, self.orbit_target, glam::Vec3::Y).inverse();
        let model = placed * glam::Mat4::from_scale(glam::Vec3::splat(self.orbit_distance * 0.06));
        let index = self.add_object(mesh, model, LIGHT_COLOR);
        self.objects[index].casts_shadow = false;
        (index, model, LIGHT_COLOR)
    }

    /// Adds a rig: a small marker (`mesh`, sized to the viewing distance so
    /// it stays visible) at the middle of what the viewport is looking at.
    /// The marker is scaled in its own shape and the placement is a plain
    /// move, so the rig's scale stays 1 and the bones placed in its space
    /// are in scene units. Returns its index, its placement matrix and its
    /// colour. The active object does not change.
    pub fn add_rig_at_view(
        &mut self,
        mut mesh: crate::geometry::mesh::MeshData,
    ) -> (usize, glam::Mat4, [f32; 4]) {
        const RIG_COLOR: [f32; 4] = [0.45, 0.85, 0.55, 1.0];
        let size = self.orbit_distance * 0.06;
        for position in mesh.positions.iter_mut() {
            *position = [position[0] * size, position[1] * size, position[2] * size];
        }
        let model = glam::Mat4::from_translation(self.orbit_target);
        let index = self.add_object(mesh, model, RIG_COLOR);
        self.objects[index].casts_shadow = false;
        (index, model, RIG_COLOR)
    }

    /// Adds another object to the scene and returns its index. Section 5c
    /// will use this for the add-model action.
    pub fn add_object(
        &mut self,
        mesh: crate::geometry::mesh::MeshData,
        model: glam::Mat4,
        base_color: [f32; 4],
    ) -> usize {
        self.shadows_dirty.store(true, Ordering::Relaxed);
        let object = Self::create_object_with_textures(
            &self.white_view,
            &self.image_sampler,
            &self.device,
            &self.bind_group_layout,
            &self.bone_bind_group_layout,
            mesh,
            model,
            base_color,
        );
        self.objects.push(object);
        self.objects.len() - 1
    }

    /// Adds a built-in shape to the scene and returns its index in the
    /// object list (the scene's own list must grow in step, see
    /// `scene::add_object`). The shape is sized to a quarter of the first
    /// object's longest side and centred where the ray through the screen
    /// pixel crosses the camera-facing plane through the orbit target.
    /// The active object does not change. Returns the index together with
    /// the placement matrix the shape was given, which the caller stores
    /// as the scene object's transform. None if that ray cannot reach the
    /// plane.
    pub fn add_shape_at_screen(
        &mut self,
        mesh: crate::geometry::mesh::MeshData,
        screen_x: f32,
        screen_y: f32,
        snap: bool,
            ) -> Option<(usize, glam::Mat4, [f32; 4])> {
     // With Snap on and the drop over a surface, the shape sits on that
        // surface. Otherwise it goes on the plane through the orbit target
        // that faces the camera.
        let surface = if snap {
            self.surface_at(screen_x, screen_y, &[])
        } else {
            None
        };
        let mut rotation = glam::Quat::IDENTITY;
        let centre = match surface {
            Some(hit) => {
                rotation = crate::scene::transform::align_up_to(
                    glam::Quat::IDENTITY,
                    hit.normal,
                );
                hit.point
            }
            None => self.screen_to_view_plane(screen_x, screen_y, self.orbit_target)?,
        };
                let positions = &self.objects[0].mesh_data.positions;
        let mut size = 1.0_f32;
        if !positions.is_empty() {
            let mut bounds_min = glam::Vec3::splat(f32::MAX);
            let mut bounds_max = glam::Vec3::splat(f32::MIN);
            for position in positions {
                let p = glam::Vec3::from(*position);
                bounds_min = bounds_min.min(p);
                bounds_max = bounds_max.max(p);
            }
            size = (bounds_max - bounds_min).max_element() * 0.25;
        }
        let model = glam::Mat4::from_translation(centre)
            * glam::Mat4::from_quat(rotation)
            * glam::Mat4::from_scale(glam::Vec3::splat(size));
        let colour = OBJECT_COLORS[self.objects.len() % OBJECT_COLORS.len()];
        let index = self.add_object(mesh, model, colour);
        Some((index, model, colour))
    }


    /// Slides the viewport camera's view by a drag of (`dx`, `dy`) pixels:
    /// the scene follows the cursor (right and down are positive).
    pub fn pan(&mut self, dx: f32, dy: f32) {
        // The camera's own directions, written out from how `eye` places it
        // so they are always current (not taken from the last frame).
        let (sin_yaw, cos_yaw) = self.orbit_yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.orbit_pitch.sin_cos();
        let right = glam::Vec3::new(cos_yaw, 0.0, -sin_yaw);
        let forward = -glam::Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw);
        let up = right.cross(forward);
        self.orbit_target += pan_offset(
            self.orbit_distance,
            std::f32::consts::FRAC_PI_4,
            self.height as f32,
            right,
            up,
            dx,
            dy,
        );
    }

            /// Whether the viewport looks without perspective (orthographic): things
    /// far away are as big as near ones, which is what the front, side and
    /// top views are for.
    pub fn orthographic(&self) -> bool {
        self.orthographic
    }

    pub fn set_orthographic(&mut self, on: bool) {
        self.orthographic = on;
    }

    /// Turns the viewport camera to one of the six standard views ("front",
    /// "back", "right", "left", "top", "bottom") and makes it orthographic, as
    /// Blender's numpad views do. False, changing nothing, for another name.
    pub fn set_standard_view(&mut self, name: &str) -> bool {
        let Some((yaw, pitch)) = standard_view_angles(name) else {
            return false;
        };
        self.orbit_yaw = yaw;
        self.orbit_pitch = pitch;
        self.orthographic = true;
        self.axis_view = true;
        true
    }

    /// The viewport camera's up direction (see `camera_up`).
    fn view_up(&self) -> glam::Vec3 {
        camera_up(self.orbit_yaw, self.orbit_pitch)
    }

    pub fn orbit(&mut self, delta_yaw: f32, delta_pitch: f32) {
        // Turning the view takes it out of a standard view, and back to
        // perspective if that view was orthographic (see
        // `orthographic_after_rotating`).
        if delta_yaw != 0.0 || delta_pitch != 0.0 {
            self.orthographic =
                orthographic_after_rotating(self.orthographic, self.axis_view);
            self.axis_view = false;
        }
        self.orbit_yaw += delta_yaw;
        self.orbit_pitch = (self.orbit_pitch + delta_pitch)
            .clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
    }

    /// Moves the viewport camera to look at the whole of the object at
    /// `index`: it orbits the middle of that object and stands far enough
    /// back to see all of it. Returns the object's longest side in scene
    /// units, or None if there is no such object or it has no geometry.
        pub fn frame_object(&mut self, index: usize) -> Option<f32> {
        let (low, high) = self.object_bounds(index)?;
        self.frame_box(low, high);
        Some((high - low).max_element())
    }

    /// The box (its lowest and highest corner, in scene units) that holds the
    /// object at `index` where it is drawn now, in its rest shape. None if
    /// there is no such object or it has no geometry.
    fn object_bounds(&self, index: usize) -> Option<(glam::Vec3, glam::Vec3)> {
        let object = self.objects.get(index)?;
        let mut low = glam::Vec3::splat(f32::MAX);
        let mut high = glam::Vec3::splat(f32::MIN);
        for position in &object.mesh_data.positions {
            let world = object.model.transform_point3(glam::Vec3::from(*position));
            low = low.min(world);
            high = high.max(world);
        }
        if low.x > high.x {
            return None;
        }
        Some((low, high))
    }

    /// Points the viewport camera at a box (see `frame_bounds`). The distance
    /// is held between 0.3 and 500, the same limits `zoom` uses, so the next
    /// zoom does not make the view jump.
    fn frame_box(&mut self, low: glam::Vec3, high: glam::Vec3) {
        let aspect = self.width as f32 / self.height as f32;
        let (target, distance) = frame_bounds(
            low,
            high,
            std::f32::consts::FRAC_PI_4,
            aspect,
            self.orthographic,
        );
        self.orbit_target = target;
        if let Some(distance) = distance {
            self.orbit_distance = distance.clamp(0.3, 500.0);
        }
    }

    /// Moves the viewport camera to look at every object that has geometry
    /// (Blender's Frame All, the Home key). False, changing nothing, if no
    /// object has any.
    pub fn frame_all(&mut self) -> bool {
        let mut low = glam::Vec3::splat(f32::MAX);
        let mut high = glam::Vec3::splat(f32::MIN);
        let mut any = false;
        for index in 0..self.objects.len() {
            if let Some((object_low, object_high)) = self.object_bounds(index) {
                low = low.min(object_low);
                high = high.max(object_high);
                any = true;
            }
        }
        if any {
            self.frame_box(low, high);
        }
        any
    }

/// The size at which a body `body_height` tall fills `share` (0 to 1) of the
    /// viewport's height at the point being looked at.
    pub fn view_fill_scale(&self, body_height: f32, share: f32) -> f32 {
        scale_to_fill_view(
            self.orbit_distance,
            std::f32::consts::FRAC_PI_4,
            body_height,
            share,
        )
    }

    /// Moves the camera closer (a factor below 1) or farther away (above 1),
    /// within sensible limits.
    pub fn zoom(&mut self, factor: f32) {
        self.orbit_distance = (self.orbit_distance * factor).clamp(0.3, 500.0);
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let width = width.clamp(16, 4096);
        let height = height.clamp(16, 4096);
        if width == self.width && height == self.height {
            return;
        }

        self.texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("husk_offscreen_texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
                self.depth_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("husk_depth_texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: self.samples,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
                self.depth_view = self
            .depth_texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let (msaa_texture, msaa_view) =
            Self::make_msaa_target(&self.device, width, height, self.samples);
        self.msaa_texture = msaa_texture;
        self.msaa_view = msaa_view;

        let unpadded_bytes_per_row = width * BYTES_PER_PIXEL;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = (unpadded_bytes_per_row + align - 1) / align * align;
        self.output_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("husk_readback_buffer"),
            size: (padded_bytes_per_row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        self.width = width;
        self.height = height;

        let fresh = vec![0u8; (width * height * BYTES_PER_PIXEL) as usize];
        let old = std::mem::replace(&mut self.last_frame, fresh);
        self.retired_frames.push(old);
        if self.retired_frames.len() > 3 {
            self.retired_frames.remove(0);
        }
    }

    pub fn render_frame(&mut self) {
    let frame_start = Instant::now();

        let view = self
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let aspect = self.width as f32 / self.height as f32;
        let mut projection =
            if self.orthographic {
                // The window shows what a perspective view shows at the orbited
                // point (the same size there), as in Blender, whose orthographic
                // size is the view distance times sensor over lens. The clip range
                // reaches equally far in front of and behind the camera plane.
                let half_height = self.orbit_distance * (std::f32::consts::FRAC_PI_4 * 0.5).tan();
                let half_width = half_height * aspect;
                let range = (self.orbit_distance * 10.0).max(50.0);
                glam::Mat4::orthographic_rh(
                    -half_width,
                    half_width,
                    -half_height,
                    half_height,
                    -range,
                    range,
                )
            } else {
                glam::Mat4::perspective_rh(std::f32::consts::FRAC_PI_4, aspect, 0.1, 100.0)
            };

        let mut target = self.orbit_target;
        let mut eye = self.eye();
        let mut view_matrix = glam::Mat4::look_at_rh(eye, target, self.view_up());

        // Looking through the scene camera instead of the viewport's own.
        if let Some(camera) = self.camera_through() {
            eye = camera.world.transform_point3(glam::Vec3::ZERO);
            target = eye + camera.world.transform_vector3(-glam::Vec3::Z);
            view_matrix = camera.world.inverse();
            // The output frame sits inside the viewport. Widen the view so
            // that the frame sees exactly the camera's field of view.
            let (_, _, _, frame_height) = crate::scene::camera::frame_rect(
                self.width as f32,
                self.height as f32,
                camera.frame_aspect,
            );
            let fov = crate::scene::camera::viewport_fov_degrees(
                camera.fov_degrees,
                self.height as f32,
                frame_height,
            );
            projection = glam::Mat4::perspective_rh(fov.to_radians(), aspect, 0.1, 100.0);
        }
            // Each object's own placement is applied in the shader (scene.model),
        // so this is just the camera.
        let view_proj = projection * view_matrix;
        self.last_view_proj = view_proj;

        // A light that travels with the camera: it shines from the
        // viewer's side, a little from above and from the left, so
        // whatever faces the camera is lit however you orbit.
        let shine = ((target - eye).normalize() + glam::Vec3::new(0.3, -0.5, 0.0)).normalize();
        let light_dir = [shine.x, shine.y, shine.z, 0.0];
        for (index, object) in self.objects.iter().enumerate() {
            let scene_uniform = SceneUniform {
                view_proj: view_proj.to_cols_array_2d(),
                 model: object.model.to_cols_array_2d(),
                // The inverse transpose keeps normals correct under
                // non-uniform scale.
                normal_matrix: object.model.inverse().transpose().to_cols_array_2d(),
                light_dir,
                light_color: [1.0, 1.0, 1.0, 1.0],
                base_color: object.base_color,
                texture_params: object.texture_params,
                emission_params: object.emission_params,
                    material: [
                    object.material[0],
                    object.material[1],
                    if self.uv_checker {
                        -1.0
                    } else {
                        weight_view_flag(self.weight_view, index == self.active_object)
                    },
                    if object.preserve_volume { 1.0 } else { 0.0 },
                    ],
                camera_pos: [eye.x, eye.y, eye.z, 1.0],
            };
                self.queue.write_buffer(
                &object.uniform_buffer,
                0,
                bytemuck::cast_slice(&[scene_uniform]),
            );
        }

        // The ground that shows shadows reads the camera from a uniform of its own.
        let ground_uniform = SceneUniform {
            view_proj: view_proj.to_cols_array_2d(),
            model: glam::Mat4::IDENTITY.to_cols_array_2d(),
            normal_matrix: glam::Mat4::IDENTITY.to_cols_array_2d(),
            light_dir,
            light_color: [1.0, 1.0, 1.0, 1.0],
            base_color: [0.0, 0.0, 0.0, 1.0],
            emission_params: [0.0; 4],
            texture_params: [1.0, 1.0, 0.0, 0.0],
            material: [0.0, 0.0, 0.0, 0.0],
            camera_pos: [eye.x, eye.y, eye.z, 1.0],
        };
        self.queue.write_buffer(
            &self.shadow.ground_buffer,
            0,
            bytemuck::bytes_of(&ground_uniform),
        );

        // The ground grid reads the camera from its own uniform.
        let grid_line = grid_line_brightness(
            self.clear_color.r,
            self.clear_color.g,
            self.clear_color.b,
        );
        // With a gradient, the lines are light or dark for the middle of it.
        let grid_line = if self.gradient_on {
            grid_line_brightness(
                (self.clear_color.r + self.background_top[0] as f64) * 0.5,
                (self.clear_color.g + self.background_top[1] as f64) * 0.5,
                (self.clear_color.b + self.background_top[2] as f64) * 0.5,
            )
        } else {
            grid_line
        };
        let grid_uniform = GridUniform {
        view_proj: view_proj.to_cols_array_2d(),
            inverse_view_proj: view_proj.inverse().to_cols_array_2d(),
            camera_pos: [eye.x, eye.y, eye.z, 1.0],
            params: [self.orbit_distance, 0.0, 0.0, 0.0],
            line_color: [grid_line, grid_line, grid_line, 1.0],
        };
        self.queue
            .write_buffer(&self.grid_buffer, 0, bytemuck::bytes_of(&grid_uniform));

        // The background gradient runs over the output frame when looking
        // through the scene camera, and over the whole viewport otherwise.
        let (frame_top, frame_height) = match self.camera_frame_rect() {
            Some((_, y, _, height)) => (y, height),
            None => (0.0, self.height as f32),
        };
        let background = background_uniform(
            self.background_top,
            [
                self.clear_color.r as f32,
                self.clear_color.g as f32,
                self.clear_color.b as f32,
            ],
            frame_top,
            frame_height,
        );
        self.queue
            .write_buffer(&self.background_buffer, 0, bytemuck::bytes_of(&background));
        let mut encoder = self
        .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        self.draw_shadow_maps(&mut encoder);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("husk_cube_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                 view: match (&self.msaa_view, self.samples > 1) {
                        (Some(msaa), true) => msaa,
                        _ => &view,
                    },
                    resolve_target: if self.samples > 1 && self.msaa_view.is_some() {
                        Some(&view)
                    } else {
                        None
                    },
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: self.clear_color.r,
                            g: self.clear_color.g,
                            b: self.clear_color.b,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // The background gradient goes first, behind everything.
            if self.gradient_on {
                pass.set_pipeline(self.current_background_pipeline());
                pass.set_bind_group(0, &self.background_bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            pass.set_pipeline(self.current_pipeline());
            pass.set_bind_group(2, &self.lights_bind_group, &[]);
            pass.set_bind_group(3, &self.world_bind_group, &[]);
            for object in &self.objects {
                // An object with no triangles (the empty starting scene) has
                // nothing to draw.
                if object.num_indices == 0 {
                    continue;
                }
                pass.set_bind_group(0, &object.bind_group, &[]);
                pass.set_bind_group(1, &object.bone_bind_group, &[]);
                pass.set_vertex_buffer(0, object.vertex_buffer.slice(..));
                pass.set_index_buffer(object.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                                pass.draw_indexed(0..object.num_indices, 0, 0..1);
            }

            // The ground that shows the shadows: black, as see-through as the ground
            // is lit, over the background and under the grid. It stays on while
            // looking through the scene camera, since the video shows shadows.
            if self.shadows_drawn {
                if let Some(first) = self.objects.first() {
                    pass.set_pipeline(self.current_ground_pipeline());
                    pass.set_bind_group(0, &self.shadow.ground_bind_group, &[]);
                    pass.set_bind_group(1, &first.bone_bind_group, &[]);
                    pass.draw(0..6, 0..1);
                }
            }

            // The ground grid goes last, so objects hide it where they are
            // in front and it shows through where they cross the ground.
            // Looking through the scene camera, it stays off: that view is
            // what the video will show.
            if self.show_grid && self.camera_through().is_none() {
                pass.set_pipeline(self.current_grid_pipeline());
                pass.set_bind_group(0, &self.grid_bind_group, &[]);
                pass.draw(0..3, 0..1);
            }

            }

        let unpadded_bytes_per_row = self.width * BYTES_PER_PIXEL;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = (unpadded_bytes_per_row + align - 1) / align * align;

        encoder.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyBuffer {
                buffer: &self.output_buffer,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );

        self.queue.submit(Some(encoder.finish()));

        let buffer_slice = self.output_buffer.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer_slice.map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).ok();
        });
        self.device.poll(wgpu::Maintain::Wait);
        receiver.recv().unwrap().expect("Failed to map buffer");

        {
            let mapped = buffer_slice.get_mapped_range();
            self.last_frame.clear();

            if unpadded_bytes_per_row == padded_bytes_per_row {
                // No padding needed — common case at aligned resolutions.
                self.last_frame.extend_from_slice(&mapped);
            } else {
                for row in 0..self.height as usize {
                    let start = row * padded_bytes_per_row as usize;
                    let end = start + unpadded_bytes_per_row as usize;
                    self.last_frame.extend_from_slice(&mapped[start..end]);
                }
            }
        }
        self.output_buffer.unmap();

        // Average frame time over every 120 frames, including the GPU
        // readback, so the number reflects what a real frame costs.
        self.frame_time_total += frame_start.elapsed();
        self.frame_time_count += 1;
        if self.frame_time_count == 120 {
            eprintln!(
                "Husk: {} object(s), average frame time {:.1} ms over {} frames",
                self.objects.len(),
                self.frame_time_total.as_secs_f64() * 1000.0 / self.frame_time_count as f64,
                self.frame_time_count
            );
            self.frame_time_total = Duration::ZERO;
            self.frame_time_count = 0;
        }
    }
    /// The depth texture and its view for a frame `width` by `height` pixels
    /// drawn with `samples` samples per pixel.
    fn make_depth_target(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        samples: u32,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("husk_depth_texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        (texture, view)
    }

    /// The multisampled colour target that the scene is drawn into and then
    /// resolved into the offscreen texture. None, and nothing made, for one
    /// sample.
    fn make_msaa_target(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        samples: u32,
    ) -> (Option<wgpu::Texture>, Option<wgpu::TextureView>) {
        if samples <= 1 {
            return (None, None);
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("husk_msaa_texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        (Some(texture), Some(view))
    }

    /// Normal quality (`on`) draws with anti-aliasing; Low quality draws one
    /// sample per pixel. Returns whether the renderer is in the asked state
    /// now: false when anti-aliasing was asked for but this renderer cannot
    /// do it (the GPU does not support it, or it was started without).
    pub fn set_high_quality(&mut self, on: bool) -> bool {
        // Low quality turns shadows off, whatever the GPU can do about
        // anti-aliasing.
        self.quality_shadows = on;
        self.shadows_dirty.store(true, Ordering::Relaxed);
        let wanted = if on { SAMPLES_NORMAL } else { 1 };
        if wanted == self.samples {
            return true;
        }
        if wanted > 1 && self.pipeline_msaa.is_none() {
            return false;
        }
        self.samples = wanted;
        let (depth_texture, depth_view) =
            Self::make_depth_target(&self.device, self.width, self.height, wanted);
        self.depth_texture = depth_texture;
        self.depth_view = depth_view;
        let (msaa_texture, msaa_view) =
            Self::make_msaa_target(&self.device, self.width, self.height, wanted);
        self.msaa_texture = msaa_texture;
        self.msaa_view = msaa_view;
        true
    }

    /// The pipelines for the number of samples in use.
    fn current_pipeline(&self) -> &wgpu::RenderPipeline {
        match (self.samples > 1, self.pipeline_msaa.as_ref()) {
            (true, Some(pipeline)) => pipeline,
            _ => &self.pipeline,
        }
    }

    fn current_grid_pipeline(&self) -> &wgpu::RenderPipeline {
        match (self.samples > 1, self.grid_pipeline_msaa.as_ref()) {
            (true, Some(pipeline)) => pipeline,
            _ => &self.grid_pipeline,
        }
    }

    /// Makes sure the GPU has the image with `id`. An image already there is
    /// not sent again; a different image that got the same id (a project was
    /// opened) replaces it.
    fn ensure_image(
        &mut self,
        id: u64,
        image: &std::sync::Arc<crate::scene::texture::ImageData>,
    ) -> Result<(), String> {
        if let Some(gpu) = self.image_cache.get(&id) {
            if std::sync::Weak::ptr_eq(&gpu.source, &std::sync::Arc::downgrade(image)) {
                return Ok(());
            }
        }
        let gpu = upload_image(&self.device, &self.queue, image)?;
        self.image_cache.insert(id, gpu);
        Ok(())
    }

    /// Lets go of the images on the GPU that no object wears: always with
    /// `always`, and otherwise only when they hold a lot of memory (undo and
    /// redo then need not send an image again).
    fn prune_images(&mut self, always: bool) {
        let used: std::collections::HashSet<u64> = self
            .objects
            .iter()
            .flat_map(|object| {
                std::iter::once(object.image_id)
                    .chain(std::iter::once(object.map_ids[4]))
                    .flatten()
            })
            .collect();
        let total: usize = self.image_cache.values().map(|gpu| gpu.bytes).sum();
        if always || total > IMAGE_CACHE_KEEP_BYTES {
        self.image_cache.retain(|id, _| used.contains(id));
            let used_linear: std::collections::HashSet<u64> = self
                .objects
                .iter()
                .flat_map(|object| object.map_ids[..4].iter().copied().flatten())
                .collect();
            self.linear_cache.retain(|id, _| used_linear.contains(id));    
        }
    }

    /// Puts an image (its id and pixels) on the object at `index`, or takes the
    /// image off with None. An image the graphics card cannot take gives an Err
    /// with a message and changes nothing.
    pub fn set_object_image(
        &mut self,
        index: usize,
        image: Option<(u64, std::sync::Arc<crate::scene::texture::ImageData>)>,
    ) -> Result<(), String> {
        if index >= self.objects.len() {
            return Err(String::from("There is no such object"));
        }
        let id = match &image {
            Some((id, data)) => {
                self.ensure_image(*id, data)?;
                Some(*id)
            }
            None => None,
        };
        let group = {
            let view = match id.and_then(|id| self.image_cache.get(&id)) {
                Some(gpu) => &gpu.view,
                None => &self.white_view,
            };
            object_bind_group(
                &self.device,
                &self.bind_group_layout,
                &self.objects[index].uniform_buffer,
                view,
                &self.image_sampler,
            )
        };
        self.objects[index].bind_group = group;
        self.objects[index].image_id = id;
        self.refresh_object_bind_group(index);
        self.prune_images(true);
        Ok(())
    }

    /// Makes the object's bind group from the pictures it wears now: its base colour
    /// and its extra maps. A map with no picture on the GPU shows the 1 by 1 white one.
    fn refresh_object_bind_group(&mut self, index: usize) {
        let group = {
            let Some(object) = self.objects.get(index) else {
                return;
            };
            let base = object
                .image_id
                .and_then(|id| self.image_cache.get(&id))
                .map_or(&self.white_view, |gpu| &gpu.view);
            let mut views: [&wgpu::TextureView; 6] = [
                base,
                &self.white_view,
                &self.white_view,
                &self.white_view,
                &self.white_view,
                &self.white_view,
            ];
            for kind in crate::scene::material::MapKind::ALL {
                let slot = kind.slot();
                let found = object.map_ids[slot].and_then(|id| {
                    if kind.is_colour() {
                        self.image_cache.get(&id)
                    } else {
                        self.linear_cache.get(&id)
                    }
                });
                if let Some(gpu) = found {
                    views[slot + 1] = &gpu.view;
                }
            }
            object_bind_group_views(
                &self.device,
                &self.bind_group_layout,
                &object.uniform_buffer,
                views,
                &self.image_sampler,
            )
        };
        self.objects[index].bind_group = group;
    }

    /// Makes sure the GPU has the picture of an extra map: a colour map (emissive)
    /// like a base colour picture, the others read as numbers.
    fn ensure_map_image(
        &mut self,
        kind: crate::scene::material::MapKind,
        id: u64,
        image: &std::sync::Arc<crate::scene::texture::ImageData>,
    ) -> Result<(), String> {
        if kind.is_colour() {
            return self.ensure_image(id, image);
        }
        if let Some(gpu) = self.linear_cache.get(&id) {
            if std::sync::Weak::ptr_eq(&gpu.source, &std::sync::Arc::downgrade(image)) {
                return Ok(());
            }
        }
        let gpu = upload_linear_image(&self.device, &self.queue, image)?;
        self.linear_cache.insert(id, gpu);
        Ok(())
    }

    /// Puts a picture (its id and pixels) on one of the extra maps of the object at
    /// `index`, or takes it off with None. A picture the graphics card cannot take
    /// gives an Err with a message and changes nothing. (Call `set_object_material`
    /// after, so the shader learns whether there is a normal map.)
    pub fn set_object_map(
        &mut self,
        index: usize,
        kind: crate::scene::material::MapKind,
        image: Option<(u64, std::sync::Arc<crate::scene::texture::ImageData>)>,
    ) -> Result<(), String> {
        if index >= self.objects.len() {
            return Err(String::from("There is no such object"));
        }
        let id = match &image {
            Some((id, data)) => {
                self.ensure_map_image(kind, *id, data)?;
                Some(*id)
            }
            None => None,
        };
        self.objects[index].map_ids[kind.slot()] = id;
        self.refresh_object_bind_group(index);
        self.prune_images(true);
        Ok(())
    }

    /// Writes the changed part of a picture being painted into the texture the
    /// object at `index` wears, and into its smaller copies.
    pub fn paint_image(
        &self,
        index: usize,
        pixels: &[u8],
        region: crate::scene::texture_paint::Region,
    ) {
        let Some(gpu) = self
            .objects
            .get(index)
            .and_then(|object| object.image_id)
            .and_then(|id| self.image_cache.get(&id))
        else {
            return;
        };
        let Some(source) = gpu.source.upgrade() else {
            return;
        };
        let (width, height) = (source.width, source.height);
        if pixels.len() != width as usize * height as usize * 4 {
            return;
        }
        for level in 0..gpu.texture.mip_level_count() {
            let level_width = (width >> level).max(1);
            let level_height = (height >> level).max(1);
            let x0 = (region.x >> level).min(level_width - 1);
            let x1 = ((region.x + region.width - 1) >> level).min(level_width - 1);
            let y0 = (region.y >> level).min(level_height - 1);
            let y1 = ((region.y + region.height - 1) >> level).min(level_height - 1);
            let block = 1u32 << level;
            // At most 8 x 8 samples a block; the exact copy is made at the end.
            let step = (block / 8).max(1) as usize;
            let mut data = Vec::with_capacity(((x1 - x0 + 1) * (y1 - y0 + 1) * 4) as usize);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let mut sum = [0u32; 4];
                    let mut count = 0u32;
                    for sy in (y * block..((y + 1) * block).min(height)).step_by(step) {
                        for sx in (x * block..((x + 1) * block).min(width)).step_by(step) {
                            let at = (sy as usize * width as usize + sx as usize) * 4;
                            for k in 0..4 {
                                sum[k] += pixels[at + k] as u32;
                            }
                            count += 1;
                        }
                    }
                    for k in 0..4 {
                        data.push((sum[k] / count.max(1)) as u8);
                    }
                }
            }
            self.queue.write_texture(
                wgpu::ImageCopyTexture {
                    texture: &gpu.texture,
                    mip_level: level,
                    origin: wgpu::Origin3d { x: x0, y: y0, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                &data,
                wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some((x1 - x0 + 1) * 4),
                    rows_per_image: Some(y1 - y0 + 1),
                },
                wgpu::Extent3d {
                    width: x1 - x0 + 1,
                    height: y1 - y0 + 1,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    /// Draws every object with the UV checker instead of its look: a grid that
    /// follows the texture coordinates, redder towards the right of the image
    /// and greener towards the bottom, to see an unwrap at a glance.
    pub fn set_uv_checker(&mut self, on: bool) {
        self.uv_checker = on;
    }

    /// Whether the UV checker is on.
    pub fn uv_checker(&self) -> bool {
        self.uv_checker
    }

    fn current_ground_pipeline(&self) -> &wgpu::RenderPipeline {
    match (self.samples > 1, self.shadow.ground_pipeline_msaa.as_ref()) {
            (true, Some(pipeline)) => pipeline,
            _ => &self.shadow.ground_pipeline,
        }
    }

    /// Notes the lights for the shadows (which are planned from them) and
    /// returns them packed for the shader.
    fn remember_lights(
        &self,
        lights: &[(crate::scene::transform::Transform, crate::scene::light::Light)],
    ) -> LightsUniform {
        let packed = lights_uniform(lights);
        if let Ok(mut stored) = self.shadow_lights.lock() {
            *stored = packed;
        }
        self.shadows_dirty.store(true, Ordering::Relaxed);
        packed
    }

    /// Draws the shadow maps again, into `encoder`, if anything they depend on
    /// has changed since they were drawn. Orbiting the view changes nothing
    /// they depend on, so it costs no shadow drawing. With shadows off (the
    /// World's switch, Low quality, or a renderer without full-size maps) it
    /// only makes sure the shader sees none.
    fn draw_shadow_maps(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if !self.shadows_dirty.swap(false, Ordering::Relaxed) {
            return;
        }
        self.shadows_drawn = false;

        let mut plan: Option<crate::render::shadow::ShadowPlan> = None;
        if self.shadow_capable && self.world_shadows && self.quality_shadows {
            let packed = match self.shadow_lights.lock() {
                Ok(stored) => *stored,
                Err(_) => bytemuck::Zeroable::zeroed(),
            };
            let lights = lights_for_shadows(&packed);
            let boxes: Vec<(glam::Vec3, glam::Vec3)> = (0..self.objects.len())
                .filter(|&index| {
                    self.objects[index].casts_shadow && self.objects[index].num_indices > 0
                })
                .filter_map(|index| self.object_bounds(index))
                .collect();
            plan = crate::render::shadow::plan_shadows(&lights, &boxes, self.shadow_settings);
        }

        let Some(plan) = plan else {
            let none: ShadowUniform = bytemuck::Zeroable::zeroed();
            self.queue
                .write_buffer(&self.shadow.buffer, 0, bytemuck::bytes_of(&none));
            return;
        };
        self.queue
            .write_buffer(&self.shadow.buffer, 0, bytemuck::bytes_of(&plan.uniform));

        for layer in &plan.layers {
            // The shader finds a view by the instance number: the suns' views
            // first, then the point lights' (see `vs_shadow`).
            let (view, first_instance) = match layer.target {
                ShadowTarget::Sun => (self.shadow.sun_layers.get(layer.layer as usize), layer.layer),
                ShadowTarget::Point => (
                    self.shadow.point_layers.get(layer.layer as usize),
                    MAX_SUN_SHADOWS as u32 + layer.layer,
                ),
            };
            let Some(view) = view else {
                continue;
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("husk_shadow_pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.shadow.pipeline);
            pass.set_bind_group(2, &self.lights_bind_group, &[]);
            pass.set_bind_group(3, &self.shadow.pass_bind_group, &[]);
            for object in &self.objects {
                if !object.casts_shadow || object.num_indices == 0 {
                    continue;
                }
                pass.set_bind_group(0, &object.bind_group, &[]);
                pass.set_bind_group(1, &object.bone_bind_group, &[]);
                pass.set_vertex_buffer(0, object.vertex_buffer.slice(..));
                pass.set_index_buffer(object.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..object.num_indices, 0, first_instance..first_instance + 1);
            }
        }
        self.shadows_drawn = true;
    }

    fn current_background_pipeline(&self) -> &wgpu::RenderPipeline {
        match (self.samples > 1, self.background_pipeline_msaa.as_ref()) {
            (true, Some(pipeline)) => pipeline,
            _ => &self.background_pipeline,
        }
    }

    pub fn frame_ptr(&self) -> *const u8 {

        frame_address(&self.last_frame)
    }

     /// The last frame drawn, as (width, height, RGBA pixels). None before the
    /// first frame.
    pub fn last_frame_rgba(&self) -> Option<(u32, u32, &[u8])> {
        if self.last_frame.is_empty() {
            None
        } else {
            Some((self.width, self.height, &self.last_frame))
        }
    }

    pub fn frame_len(&self) -> usize {
    self.last_frame.len()
    }

    /// The mesh the object at `index` is drawn from, as a shared handle: the
    /// scene keeps one, so the mesh outlives this object's GPU buffers. None
    /// if there is no such object.
    pub fn object_mesh(
        &self,
        index: usize,
    ) -> Option<std::sync::Arc<crate::geometry::mesh::MeshData>> {
        self.objects.get(index).map(|object| object.mesh_data.clone())
    }

    pub fn mesh_positions(&self) -> &[[f32; 3]] {
    &self.objects[self.active_object].mesh_data.positions
    }

    /// The active mesh's triangle indices (three per triangle), needed to
    /// voxelize the mesh for geodesic skin weighting.
    pub fn mesh_indices(&self) -> &[u32] {
        &self.objects[self.active_object].mesh_data.indices
    }

pub fn update_vertex_weights(&self, weights: &[crate::rig::skinning::VertexWeights]) {
        self.update_object_vertex_weights(self.active_object, weights);
    }

    /// Writes skin weights into the vertex buffer of the object at `index`.
    /// Does nothing for an unknown object.
    pub fn update_object_vertex_weights(
        &self,
        index: usize,
        weights: &[crate::rig::skinning::VertexWeights],
    ) {
        let Some(object) = self.objects.get(index) else {
            return;
        };
        self.shadows_dirty.store(true, Ordering::Relaxed);
        let updated: Vec<Vertex> = object
            .mesh_data
            .positions
            .iter()
            .zip(object.mesh_data.normals.iter())
            .zip(weights.iter())
             .enumerate()
            .map(|(index, ((position, normal), w))| Vertex {
            position: *position,
                normal: *normal,
                joint_indices: w.joint_indices,
                weights: w.weights,
                uv: object.mesh_data.uv_at(index),
            })
            .collect();

        self.queue
            .write_buffer(&object.vertex_buffer, 0, bytemuck::cast_slice(&updated));
    }

        /// Throws away every drawn object and makes them again from `states`, in
/// order: how undo and redo bring the drawing back in step with the scene.
    /// Object `active` becomes the one the tools act on.
    pub fn rebuild_objects(&mut self, states: Vec<crate::scene::DrawState>, active: usize) {
        self.objects.clear();
        self.shadows_dirty.store(true, Ordering::Relaxed);
        for state in states {
            let mesh = state.mesh.unwrap_or_default();
            let colour = state.material.base_color;
            let mut object = Self::create_object_with_textures(
                &self.white_view,
                &self.image_sampler,
                &self.device,
                &self.bind_group_layout,
                &self.bone_bind_group_layout,
                mesh,
                state.model,
                [colour[0], colour[1], colour[2], 1.0],
            );
            object.material = state.material.shader_values();
            object.preserve_volume = state.preserve_volume;
            object.texture_params = state.material.texture_values();
            object.emission_params = state.material.emission_values();
            for kind in crate::scene::material::MapKind::ALL {
                let slot = kind.slot();
                if let (Some(id), Some(data)) =
                    (state.material.maps[slot], state.maps[slot].as_ref())
                {
                    if self.ensure_map_image(kind, id, data).is_ok() {
                        object.map_ids[slot] = Some(id);
                    }
                }
            }
            if let (Some(id), Some(data)) = (state.material.image, state.image.as_ref()) {
                if self.ensure_image(id, data).is_ok() {
                    if let Some(gpu) = self.image_cache.get(&id) {
                        object.bind_group = object_bind_group(
                            &self.device,
                            &self.bind_group_layout,
                            &object.uniform_buffer,
                            &gpu.view,
                            &self.image_sampler,
                        );
                        object.image_id = Some(id);
                    }
                }
            }
            object.casts_shadow = state.casts_shadow;
            self.objects.push(object);
            let index = self.objects.len() - 1;
            self.refresh_object_bind_group(index);
            if let Some(weights) = &state.weights {
                self.update_object_vertex_weights(index, weights);
            }
            if let Some(skinning) = &state.skinning {
                self.set_object_bone_matrices(index, skinning);
            }
        }
        self.active_object = active.min(self.objects.len().saturating_sub(1));
        self.prune_images(false);
    }

pub fn set_object_bone_matrices(&self, index: usize, matrices: &[glam::Mat4]) {
        self.shadows_dirty.store(true, Ordering::Relaxed);
    let Some(object) = self.objects.get(index) else {
            return;
        };
        let mut data: Vec<[[f32; 4]; 4]> = matrices.iter().map(|m| m.to_cols_array_2d()).collect();
        data.resize(MAX_BONES, glam::Mat4::IDENTITY.to_cols_array_2d());
        self.queue
        .write_buffer(&object.bone_matrices_buffer, 0, bytemuck::cast_slice(&data));
        self.queue.write_buffer(
            &object.bone_dual_quats_buffer,
            0,
            bytemuck::cast_slice(&dual_quat_data(matrices)),
        );
    }

    pub fn set_object_preserve_volume(&mut self, index: usize, enabled: bool) -> bool {
        match self.objects.get_mut(index) {
            Some(object) => {
                object.preserve_volume = enabled;
                self.shadows_dirty.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    /// Shows the weights of `bone` on the active object as colours (blue 0, up
    /// to red 1), or the normal look with None.
    pub fn set_weight_view(&mut self, bone: Option<usize>) {
        self.weight_view = bone;
    }

    pub fn set_bone_matrices(&self, matrices: &[glam::Mat4]) {
        self.shadows_dirty.store(true, Ordering::Relaxed);
       self.queue.write_buffer(
            &self.objects[self.active_object].bone_dual_quats_buffer,
            0,
            bytemuck::cast_slice(&dual_quat_data(matrices)),
        );
    let mut data: Vec<[[f32; 4]; 4]> = matrices.iter().map(|m| m.to_cols_array_2d()).collect();
        data.resize(MAX_BONES, glam::Mat4::IDENTITY.to_cols_array_2d());
        self.queue.write_buffer(
            &self.objects[self.active_object].bone_matrices_buffer,
            0,
            bytemuck::cast_slice(&data),
        );
    }

    pub fn set_world(&mut self, world: &crate::scene::world::World) {
        self.background_top = world.background_top;
        self.gradient_on = world.gradient;
        self.world_shadows = world.shadows;
        self.shadow_settings = ShadowSettings {
            darkness: world.shadow_darkness,
            softness: world.shadow_softness,
        };
        self.shadows_dirty.store(true, Ordering::Relaxed);
        self.clear_color = wgpu::Color {
        r: world.background[0] as f64,
            g: world.background[1] as f64,
            b: world.background[2] as f64,
            a: 1.0,
        };
        self.queue.write_buffer(
            &self.world_buffer,
            0,
            bytemuck::bytes_of(&world.shader_values()),
        );
    }

    /// Tells the renderer which lights the scene has (at most
    /// `MAX_LIGHTS` are used). The scene is the source of truth, so this
    /// is called after anything that changes them. With no lights the
    /// shader uses the light that follows the camera.
    pub fn set_lights(
        &self,
        lights: &[(crate::scene::transform::Transform, crate::scene::light::Light)],
    ) {
        self.queue.write_buffer(
            &self.lights_buffer,
            0,
            bytemuck::bytes_of(&self.remember_lights(lights)),
        );
    }


        /// How many screen pixels one scene unit spans at `world_point`, as of the
    /// last rendered frame. None if the point is behind the camera.
    pub fn pixels_per_unit_at(&self, world_point: glam::Vec3) -> Option<f32> {
        crate::render::picking::pixels_per_unit(
            self.last_view_proj,
            self.width as f32,
            self.height as f32,
            world_point,
        )
    }

    pub fn project_to_screen(&self, world_point: glam::Vec3) -> Option<(f32, f32)> {
    crate::render::picking::project_to_screen(
            self.last_view_proj,
            self.width as f32,
            self.height as f32,
            world_point,
        )

    }

    /// The camera's right-hand direction on screen, as of the last rendered frame.
    pub fn view_right(&self) -> glam::Vec3 {
        let inverse = self.last_view_proj.inverse();
        let middle = inverse.project_point3(glam::Vec3::new(0.0, 0.0, 0.5));
        let right = inverse.project_point3(glam::Vec3::new(1.0, 0.0, 0.5));
        (right - middle).normalize()
    }

    /// The direction the camera is looking, as of the last rendered frame.
    pub fn view_forward(&self) -> glam::Vec3 {
        let inverse = self.last_view_proj.inverse();
        let near = inverse.project_point3(glam::Vec3::new(0.0, 0.0, 0.0));
        let far = inverse.project_point3(glam::Vec3::new(0.0, 0.0, 1.0));
        (far - near).normalize()
    }

    /// Where the ray through screen pixel (x, y) crosses the plane that
    /// passes through `plane_point` and faces the camera. Dragging on it
    /// moves a point in any direction the camera can see, at constant depth.
    pub fn screen_to_view_plane(
        &self,
        screen_x: f32,
        screen_y: f32,
        plane_point: glam::Vec3,
    ) -> Option<glam::Vec3> {
        let ndc_x = screen_x / self.width as f32 * 2.0 - 1.0;
        let ndc_y = 1.0 - screen_y / self.height as f32 * 2.0;
        let inverse = self.last_view_proj.inverse();
        let near = inverse.project_point3(glam::Vec3::new(ndc_x, ndc_y, 0.0));
        let far = inverse.project_point3(glam::Vec3::new(ndc_x, ndc_y, 1.0));
        let ray_direction = far - near;

        // The camera looks along the ray through the middle of the screen.
        let middle_near = inverse.project_point3(glam::Vec3::new(0.0, 0.0, 0.0));
        let middle_far = inverse.project_point3(glam::Vec3::new(0.0, 0.0, 1.0));
        let normal = (middle_far - middle_near).normalize();

        let denominator = normal.dot(ray_direction);
        if denominator.abs() < 1e-6 {
            return None;
        }
        let t = normal.dot(plane_point - near) / denominator;
        Some(near + ray_direction * t)
    }

    /// Unprojects a screen pixel into a world-space ray using the last
    /// frame's camera, and returns where that ray crosses the plane
    /// z = `plane_z`. None if the ray runs parallel to the plane.
    pub fn screen_to_plane_z(&self, screen_x: f32, screen_y: f32, plane_z: f32) -> Option<glam::Vec3> {
        let ndc_x = screen_x / self.width as f32 * 2.0 - 1.0;
        let ndc_y = 1.0 - screen_y / self.height as f32 * 2.0;
        let inverse = self.last_view_proj.inverse();
        let near = inverse.project_point3(glam::Vec3::new(ndc_x, ndc_y, 0.0));
        let far = inverse.project_point3(glam::Vec3::new(ndc_x, ndc_y, 1.0));
        let direction = far - near;
        if direction.z.abs() < 1e-6 {
            return None;
        }
        let t = (plane_z - near.z) / direction.z;
        Some(near + direction * t)
    }

    /// Where the cursor at screen pixel (x, y) falls along an axis line
    /// through `axis_origin` (see `picking::closest_param_on_axis`), using
    /// the camera from the last rendered frame.
    pub fn axis_drag_param(
        &self,
        screen_x: f32,
        screen_y: f32,
        axis_origin: glam::Vec3,
        axis_dir: glam::Vec3,
    ) -> Option<f32> {
        let ray = crate::render::picking::Ray::from_screen(
            screen_x,
            screen_y,
            self.width as f32,
            self.height as f32,
            self.last_view_proj,
        );
        crate::render::picking::closest_param_on_axis(&ray, axis_origin, axis_dir)
    }

    /// The screen points of a gizmo ring (see `picking::ring_screen_points`),
    /// using the camera from the last rendered frame.
    pub fn gizmo_ring(
        &self,
        ring_origin: glam::Vec3,
        ring_axis: glam::Vec3,
        pixels: f32,
        segments: usize,
    ) -> Option<Vec<(f32, f32)>> {
        crate::render::picking::ring_screen_points(
            self.last_view_proj,
            self.width as f32,
            self.height as f32,
            ring_origin,
            ring_axis,
            pixels,
            segments,
        )
    }

    /// The angle of the cursor at screen pixel (x, y) around the axis
    /// through `ring_origin` (see `picking::angle_around_axis`), using the
    /// camera from the last rendered frame.
    pub fn ring_drag_angle(
        &self,
        screen_x: f32,
        screen_y: f32,
        ring_origin: glam::Vec3,
        ring_axis: glam::Vec3,
    ) -> Option<f32> {
        let ray = crate::render::picking::Ray::from_screen(
            screen_x,
            screen_y,
            self.width as f32,
            self.height as f32,
            self.last_view_proj,
        );
        crate::render::picking::angle_around_axis(&ray, ring_origin, ring_axis)
    }

    /// The screen pixels to draw one gizmo axis between (see
    /// `picking::axis_screen_ends`), using the camera from the last
    /// rendered frame.
    pub fn gizmo_axis_ends(
        &self,
        axis_origin: glam::Vec3,
        axis_dir: glam::Vec3,
        pixels: f32,
    ) -> Option<((f32, f32), (f32, f32))> {
        crate::render::picking::axis_screen_ends(
            self.last_view_proj,
            self.width as f32,
            self.height as f32,
            axis_origin,
            axis_dir,
            pixels,
        )
    }

    /// The index of the object under screen pixel (x, y), using the camera

    /// from the last rendered frame and each object's own placement. The
    /// nearest object along the ray wins; None if the pixel shows empty
    /// space. Tests the objects' rest shapes, not their posed ones.
    pub fn pick_object(&self, screen_x: f32, screen_y: f32) -> Option<usize> {
        self.pick_object_except(screen_x, screen_y, &[])
    }

    /// Like `pick_object`, but an object whose entry in `locked` is true
    /// cannot be hit: the ray goes through it to whatever is behind.
    pub fn pick_object_except(
        &self,
        screen_x: f32,
        screen_y: f32,
        locked: &[bool],
    ) -> Option<usize> {
    let ray = crate::render::picking::Ray::from_screen(
            screen_x,
            screen_y,
            self.width as f32,
            self.height as f32,
            self.last_view_proj,
        );
                // A locked object is given an empty mesh, which no ray can hit, so
        // every object keeps its place in the list and its index.
        let no_positions: &[[f32; 3]] = &[];
        let no_indices: &[u32] = &[];
        let placed: Vec<(glam::Mat4, &[[f32; 3]], &[u32])> = self
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| {
                if locked.get(index).copied().unwrap_or(false) {
                    (object.model, no_positions, no_indices)
                } else {
                    (
                        object.model,
                        object.mesh_data.positions.as_slice(),
                        object.mesh_data.indices.as_slice(),
                    )
                }
            })
            .collect();
        crate::render::picking::pick_nearest(&ray, &placed)
    }

    /// The nearest surface under screen pixel (x, y): which object it is, and
    /// where the ray meets it and which way the surface faces there, in the
    /// scene. An object whose entry in `skip` is true is left out, so the ray
    /// goes through it (the object being dragged, say). Uses the camera from
    /// the last rendered frame and tests the objects' rest shapes.
    pub fn surface_at(
        &self,
        screen_x: f32,
        screen_y: f32,
        skip: &[bool],
    ) -> Option<crate::render::picking::SurfaceHit> {
        let ray = crate::render::picking::Ray::from_screen(
            screen_x,
            screen_y,
            self.width as f32,
            self.height as f32,
            self.last_view_proj,
        );
        let nothing: &[[f32; 3]] = &[];
        let no_indices: &[u32] = &[];
        let placed: Vec<(glam::Mat4, &[[f32; 3]], &[[f32; 3]], &[u32])> = self
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| {
                if skip.get(index).copied().unwrap_or(false) {
                    (object.model, nothing, nothing, no_indices)
                } else {
                    (
                        object.model,
                        object.mesh_data.positions.as_slice(),
                        object.mesh_data.normals.as_slice(),
                        object.mesh_data.indices.as_slice(),
                    )
                }
            })
            .collect();
        crate::render::picking::nearest_surface(&ray, &placed)
    }

    /// Makes `index` the object the tools act on. False, changing
    /// nothing, if there is no such object.
    pub fn set_active_object(&mut self, index: usize) -> bool {
        if index >= self.objects.len() {
            return false;
        }
        self.active_object = index;
        true
    }

    /// Removes the object at `index` and frees its GPU buffers. Follows
    /// the same rules as `Scene::remove_object`: object 0 and unknown
    /// indices are refused (false, nothing changes).
    pub fn remove_object(&mut self, index: usize) -> bool {
        if index == 0 || index >= self.objects.len() {
            return false;
        }
        self.objects.remove(index);
        self.shadows_dirty.store(true, Ordering::Relaxed);
        self.active_object = crate::scene::active_after_removal(self.active_object, index);
        true
    }

    /// Sets where the object at `index` is drawn. The scene holds the
    /// real transform; this is its GPU-side copy. False, changing
    /// nothing, if there is no such object.
    pub fn set_object_model(&mut self, index: usize, model: glam::Mat4) -> bool {
        match self.objects.get_mut(index) {
            Some(object) => {
                object.model = model;
                self.shadows_dirty.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    /// Sets how the object at `index` looks. The scene holds the real
    /// material; this is its GPU-side copy. False, changing nothing, if
    /// there is no such object.
    pub fn set_object_material(
        &mut self,
        index: usize,
        material: &crate::scene::material::Material,
    ) -> bool {
        match self.objects.get_mut(index) {
            Some(object) => {
                let c = material.base_color;
                object.base_color = [c[0], c[1], c[2], 1.0];
                object.material = material.shader_values();
                object.texture_params = material.texture_values();
                object.emission_params = material.emission_values();
                true
            }
            None => false,
        }
    }
        pub fn pick_inside(&self, screen_x: f32, screen_y: f32) -> Option<glam::Vec3> {
        let ray = crate::render::picking::Ray::from_screen(
            screen_x,
            screen_y,
            self.width as f32,
            self.height as f32,
            self.last_view_proj,
        );
        let object = &self.objects[self.active_object];
        let mesh = &object.mesh_data;
        let local = ray.to_local(object.model);
        crate::render::picking::ray_mesh_midpoint(&local, &mesh.positions, &mesh.indices)
    }

    /// Casts a ray from a screen-space point (in pixels, matching this
    /// renderer's own width/height) using the camera matrix from the most
    /// recently rendered frame, and returns the world-space point where it
    /// hits the active object's mesh, if any, wherever that object is
    /// placed.
    pub fn pick(&self, screen_x: f32, screen_y: f32) -> Option<glam::Vec3> {
        let ray = crate::render::picking::Ray::from_screen(
            screen_x,
            screen_y,
            self.width as f32,
            self.height as f32,
            self.last_view_proj,
        );
        let object = &self.objects[self.active_object];
        let mesh = &object.mesh_data;
        // Test in the object's own space. A distance t along the local ray
        // is the same t along the world ray, so the scene point comes
        // straight from the world ray.
        let local = ray.to_local(object.model);
        crate::render::picking::ray_mesh_intersection(&local, &mesh.positions, &mesh.indices)
            .map(|hit| ray.origin + ray.direction * hit.distance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::light::{Light, LightKind};
    use crate::scene::transform::Transform;

        #[test]
    fn a_pan_moves_the_scene_by_the_size_of_a_pixel_at_the_orbited_point() {
        let fov = std::f32::consts::FRAC_PI_4;
        // Distance 5, a 45 degree view, 800 pixels tall: one pixel is
        // 2 * 5 * tan(22.5 degrees) / 800 scene units.
        let one_pixel = 2.0 * 5.0 * (fov * 0.5).tan() / 800.0;
        let moved = pan_offset(5.0, fov, 800.0, glam::Vec3::X, glam::Vec3::Y, 100.0, 0.0);
        // The scene follows a drag to the right, so the orbited point goes left.
        assert!((moved - glam::Vec3::new(-100.0 * one_pixel, 0.0, 0.0)).length() < 1e-6);
        // Twice as far away, a pixel is worth twice as much.
        let farther = pan_offset(10.0, fov, 800.0, glam::Vec3::X, glam::Vec3::Y, 100.0, 0.0);
        assert!((farther.x / moved.x - 2.0).abs() < 1e-5);
    }

    #[test]
    fn the_standard_views_look_from_the_six_sides() {
        let eye_direction = |name: &str| {
            let (yaw, pitch) = standard_view_angles(name).unwrap();
            glam::Vec3::new(pitch.cos() * yaw.sin(), pitch.sin(), pitch.cos() * yaw.cos())
        };
        let expected = [
            ("front", glam::Vec3::Z),
            ("back", -glam::Vec3::Z),
            ("right", glam::Vec3::X),
            ("left", -glam::Vec3::X),
            ("top", glam::Vec3::Y),
            ("bottom", -glam::Vec3::Y),
        ];
        for (name, want) in expected {
            assert!((eye_direction(name) - want).length() < 1e-5, "{name}");
        }
        assert!(standard_view_angles("diagonal").is_none());
    }

    #[test]
    fn turning_a_standard_view_returns_to_perspective_but_a_hand_made_orthographic_view_stays() {
        // A standard view is orthographic, and turning it leaves orthographic.
        assert!(!orthographic_after_rotating(true, true));
        // Orthographic switched on by hand from another angle stays as it is.
        assert!(orthographic_after_rotating(true, false));
        // Perspective stays perspective either way.
        assert!(!orthographic_after_rotating(false, true));
        assert!(!orthographic_after_rotating(false, false));
    }

    #[test]
    fn the_standard_views_match_blenders_own_view_rotations() {
        // Blender's `view3d_quat_axis` (view3d_utils.cc): the entry with no
        // roll for each view, as (w, x, y, z).
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let blender = [
            ("front", [s, -s, 0.0, 0.0]),
            ("back", [0.0, 0.0, -s, -s]),
            ("left", [0.5, -0.5, 0.5, 0.5]),
            ("right", [0.5, -0.5, -0.5, -0.5]),
            ("top", [1.0, 0.0, 0.0, 0.0]),
            ("bottom", [0.0, -1.0, 0.0, 0.0]),
        ];
        // Blender's world is Z-up and its models face -Y. Husk's is Y-up and
        // its models face +Z, as in glTF, whose importer sends a point
        // (x, y, z) to Blender's (x, -z, y). The way back is (x, z, -y).
        let to_husk = |v: glam::Vec3| glam::Vec3::new(v.x, v.z, -v.y);
        for (name, [w, x, y, z]) in blender {
            // The rotation takes the world into view space, where the camera
            // looks along -Z with +Y up. Its inverse gives the camera's back
            // and up directions in the world.
            let view = glam::Quat::from_xyzw(x, y, z, w);
            let eye_direction = to_husk(view.inverse() * glam::Vec3::Z);
            let up = to_husk(view.inverse() * glam::Vec3::Y);
            let (yaw, pitch) = standard_view_angles(name).unwrap();
            let husk_eye = glam::Vec3::new(
                pitch.cos() * yaw.sin(),
                pitch.sin(),
                pitch.cos() * yaw.cos(),
            );
            assert!((eye_direction - husk_eye).length() < 1e-5, "{name}: eye");
            assert!((up - camera_up(yaw, pitch)).length() < 1e-5, "{name}: up");
        }
    }

    #[test]
    #[ignore]
    fn an_image_lands_upright_and_unmirrored_on_a_plane_seen_from_above() {
        // Top left red, top right green, bottom left blue, bottom right yellow.
        let pixels = vec![
            255, 0, 0, 255, 0, 255, 0, 255, //
            0, 0, 255, 255, 255, 255, 0, 255,
        ];
        let image = std::sync::Arc::new(
            crate::scene::texture::ImageData::from_rgba("quarters", 2, 2, pixels).unwrap(),
        );
        let mut renderer = Renderer::new_plain(64, 64, crate::geometry::shapes::plane(4.0));
        renderer.show_grid = false;
        assert!(renderer.set_standard_view("top"));
        renderer.set_object_material(
            0,
            &crate::scene::material::Material {
                base_color: [1.0, 1.0, 1.0],
                roughness: 1.0,
                metalness: 0.0,
                ..crate::scene::material::Material::default()
            },
        );
        renderer
            .set_object_image(0, Some((1, image)))
            .expect("the image goes to the graphics card");
        renderer.render_frame();
        let (width, _, frame) = renderer.last_frame_rgba().expect("a frame was drawn");
        let at = |x: usize, y: usize| {
            let i = (y * width as usize + x) * 4;
            [frame[i] as i32, frame[i + 1] as i32, frame[i + 2] as i32]
        };
        let (top_left, top_right) = (at(19, 19), at(45, 19));
        let (bottom_left, bottom_right) = (at(19, 45), at(45, 45));
        assert!(top_left[0] > top_left[1] + 40 && top_left[0] > top_left[2] + 40, "{top_left:?}");
        assert!(top_right[1] > top_right[0] + 40 && top_right[1] > top_right[2] + 40, "{top_right:?}");
        assert!(bottom_left[2] > bottom_left[0] + 40 && bottom_left[2] > bottom_left[1] + 40, "{bottom_left:?}");
        assert!(bottom_right[0] > bottom_right[2] + 40 && bottom_right[1] > bottom_right[2] + 40, "{bottom_right:?}");
    }

    #[test]
    #[ignore]
    fn a_normal_map_tilts_the_light_the_way_its_colours_say() {
        use crate::scene::material::{MapKind, Material};
        // A picture of one flat tilt: the colour (r, g, 205) is a normal leaning by
        // (r, g) towards the right of the picture and towards its top.
        let brightness = |tilt: [u8; 2], sun_turn_degrees: f32| -> i32 {
            let pixels = [tilt[0], tilt[1], 205, 255].repeat(4);
            let image = std::sync::Arc::new(
                crate::scene::texture::ImageData::from_rgba("tilt", 2, 2, pixels).unwrap(),
            );
            let mut renderer = Renderer::new_plain(64, 64, crate::geometry::shapes::plane(4.0));
            renderer.show_grid = false;
            assert!(renderer.set_standard_view("top"));
            let mut material = Material {
                base_color: [1.0, 1.0, 1.0],
                roughness: 1.0,
                metalness: 0.0,
                ..Material::default()
            };
            material.maps[MapKind::Normal.slot()] = Some(1);
            renderer.set_object_material(0, &material);
            renderer
                .set_object_map(0, MapKind::Normal, Some((1, image)))
                .expect("the map goes to the graphics card");
            let mut turned = Transform::default();
            turned.rotation = glam::Quat::from_rotation_y(sun_turn_degrees.to_radians());
            let sun = Light {
                kind: LightKind::Sun,
                color: [1.0, 1.0, 1.0],
                intensity: 3.0,
            };
            renderer.set_lights(&[(turned, sun)]);
            renderer.render_frame();
            let (width, _, frame) = renderer.last_frame_rgba().expect("a frame was drawn");
            let at = (32 * width as usize + 32) * 4;
            frame[at] as i32 + frame[at + 1] as i32 + frame[at + 2] as i32
        };
        // The sun shines from the right of the picture (+x): leaning right is lit.
        let lit = brightness([255, 128], 90.0);
        let dark = brightness([0, 128], 90.0);
        assert!(lit > dark + 60, "leaning right {lit}, leaning left {dark}");
        // The sun shines from the top of the picture (-z): leaning up is lit.
        let lit = brightness([128, 255], 180.0);
        let dark = brightness([128, 0], 180.0);
        assert!(lit > dark + 60, "leaning up {lit}, leaning down {dark}");
    }

    #[test]
    fn an_empty_frame_has_no_address_to_read() {
        assert!(frame_address(&[]).is_null());
        let pixels = [1u8, 2, 3, 4];
        assert_eq!(frame_address(&pixels), pixels.as_ptr());
    }

    #[test]
    fn the_cameras_up_is_defined_even_looking_straight_down() {
    // Level views keep the world's up on screen.
        assert!((camera_up(0.7, 0.0) - glam::Vec3::Y).length() < 1e-5);
        // From above, the front of a model (+Z) is at the bottom of the screen.
        assert!((camera_up(0.0, std::f32::consts::FRAC_PI_2) + glam::Vec3::Z).length() < 1e-5);
        // From below, it is at the top.
        assert!((camera_up(0.0, -std::f32::consts::FRAC_PI_2) - glam::Vec3::Z).length() < 1e-5);
        // Always a unit vector at a right angle to the way the camera looks.
        for (yaw, pitch) in [(0.3, 0.4), (2.0, -1.2), (-1.0, 1.57)] {
            let up = camera_up(yaw, pitch);
            let look = -glam::Vec3::new(
                pitch.cos() * yaw.sin(),
                pitch.sin(),
                pitch.cos() * yaw.cos(),
            );
            assert!((up.length() - 1.0).abs() < 1e-4);
            assert!(up.dot(look).abs() < 1e-4);
        }
    }

    #[test]
    fn a_pan_down_moves_the_orbited_point_up() {
    let fov = std::f32::consts::FRAC_PI_4;
        let moved = pan_offset(5.0, fov, 800.0, glam::Vec3::X, glam::Vec3::Y, 0.0, 50.0);
        assert!(moved.x.abs() < 1e-9 && moved.z.abs() < 1e-9);
        assert!(moved.y > 0.0);
    }

    #[test]
    fn framing_fits_the_box_in_the_shorter_side_of_the_frame_with_blenders_margin() {
        let fov = std::f32::consts::FRAC_PI_4;
        let low = glam::Vec3::splat(-1.0);
        let high = glam::Vec3::splat(1.0);
        // A box 2 across: Blender fits a sphere of radius 1 * 1.4 = 1.4, which
        // must just touch the nearer edge of the frame, wide, square or tall.
        for aspect in [16.0 / 9.0, 1.0, 0.5] {
            let (target, distance) = frame_bounds(low, high, fov, aspect, false);
            assert!(target.length() < 1e-6);
            let half_height = distance.unwrap() * (fov * 0.5).tan();
            let half_width = half_height * aspect;
            assert!((half_height.min(half_width) - 1.4).abs() < 1e-4);
        }
        // Perspective and orthographic views stand at the same distance.
        let perspective = frame_bounds(low, high, fov, 1.5, false).1.unwrap();
        let orthographic = frame_bounds(low, high, fov, 1.5, true).1.unwrap();
        assert!((perspective - orthographic).abs() < 1e-6);
    }

    #[test]
    fn framing_goes_by_the_longest_side_of_the_box_not_its_diagonal() {
        let fov = std::f32::consts::FRAC_PI_4;
        let (target, distance) = frame_bounds(
            glam::Vec3::ZERO,
            glam::Vec3::new(4.0, 1.0, 1.0),
            fov,
            1.0,
            false,
        );
        assert!((target - glam::Vec3::new(2.0, 0.5, 0.5)).length() < 1e-6);
        // Longest side 4, so a sphere of radius 2 * 1.4 = 2.8.
        let expected = 2.8 / (fov * 0.5).tan();
        assert!((distance.unwrap() - expected).abs() < 1e-4);
    }

    #[test]
    fn an_orthographic_view_of_a_single_point_moves_but_does_not_zoom() {
        let fov = std::f32::consts::FRAC_PI_4;
        let point = glam::Vec3::new(1.0, 2.0, 3.0);
        let (target, distance) = frame_bounds(point, point, fov, 1.5, true);
        assert_eq!(target, point);
        assert!(distance.is_none());
        // A perspective view still gets a distance.
        assert!(frame_bounds(point, point, fov, 1.5, false).1.is_some());
    }

    #[test]
    fn a_body_scaled_to_fill_the_view_spans_the_asked_share_of_its_height() {
        let fov = std::f32::consts::FRAC_PI_4;
        let distance = 5.0;
        let scale = scale_to_fill_view(distance, fov, 2.0, 0.75);
        // At that distance the view shows this much height.
        let visible = 2.0 * distance * (fov * 0.5).tan();
        assert!((2.0 * scale - 0.75 * visible).abs() < 1e-5);
        // Farther away, the same share needs a bigger body.
        assert!(scale_to_fill_view(10.0, fov, 2.0, 0.75) > scale);
    }

    #[test]
    fn the_lights_uniform_matches_the_layout_the_shader_expects() {
    // 16 bytes of count, then eight lights of three vec4s each.
        assert_eq!(std::mem::size_of::<GpuLight>(), 48);
        assert_eq!(std::mem::size_of::<LightsUniform>(), 16 + 8 * 48);
    }

    #[test]
    fn a_spot_in_view_lands_exactly_where_the_fractions_say_on_screen() {
        let eye = glam::Vec3::new(0.0, 2.0, 5.0);
        let target = glam::Vec3::new(0.0, 1.0, 0.0);
        let fov = std::f32::consts::FRAC_PI_4;
        let aspect = 16.0 / 9.0;
        let view_proj = glam::Mat4::perspective_rh(fov, aspect, 0.1, 100.0)
            * glam::Mat4::look_at_rh(eye, target, glam::Vec3::Y);
        for (depth, right, up) in [(0.55, 0.55, 0.35), (0.7, -0.6, 0.6), (0.7, 0.6, -0.6)] {
            let spot = spot_in_view(eye, target, fov, aspect, depth, right, up);
            let clip = view_proj * spot.extend(1.0);
            assert!(clip.w > 0.0, "the spot was behind the camera");
            // The fractions are exactly where it lands, in screen units
            // that run from -1 (left, bottom) to 1 (right, top).
            assert!((clip.x / clip.w - right).abs() < 1e-3);
            assert!((clip.y / clip.w - up).abs() < 1e-3);
        }
    }

    #[test]
    fn a_spot_in_view_works_when_looking_straight_down_or_at_the_eye() {
        let fov = std::f32::consts::FRAC_PI_4;
        let down = spot_in_view(
            glam::Vec3::new(0.0, 5.0, 0.0),
            glam::Vec3::ZERO,
            fov,
            1.5,
            0.7,
            -0.6,
            0.6,
        );
        assert!(down.is_finite());
        let at_eye = spot_in_view(glam::Vec3::ONE, glam::Vec3::ONE, fov, 1.5, 0.7, 0.5, 0.5);
        assert!(at_eye.is_finite());
    }

    #[test]
    fn the_scene_uniform_matches_the_layout_the_shader_expects() {
        // Three matrices, then seven vec4s; the emission values are the third and the
        // texture mapping the fourth.
        assert_eq!(
            std::mem::offset_of!(SceneUniform, emission_params),
            3 * 64 + 2 * 16
        );
        assert_eq!(std::mem::size_of::<SceneUniform>(), 3 * 64 + 7 * 16);
        assert_eq!(
            std::mem::offset_of!(SceneUniform, texture_params),
            3 * 64 + 3 * 16
        );
    }

    #[test]
    fn the_grid_uniform_matches_the_layout_the_shader_expects() {
    // Two matrices and three vec4s, all 16-byte aligned.
        assert_eq!(std::mem::size_of::<GridUniform>(), 2 * 64 + 3 * 16);
    }

    #[test]
    fn grid_lines_are_light_on_a_dark_background_and_dark_on_a_light_one() {
        assert_eq!(grid_line_brightness(0.05, 0.05, 0.08), 0.8);
        assert_eq!(grid_line_brightness(1.0, 1.0, 1.0), 0.1);
        assert_eq!(grid_line_brightness(0.53, 0.71, 0.91), 0.1);
    }
    #[test]
    fn the_weight_view_flag_names_the_bone_only_for_the_active_object() {
        assert_eq!(weight_view_flag(None, true), 0.0);
        assert_eq!(weight_view_flag(Some(0), true), 1.0);
        assert_eq!(weight_view_flag(Some(5), true), 6.0);
        assert_eq!(weight_view_flag(Some(5), false), 0.0);
        assert_eq!(weight_view_flag(Some(MAX_BONES), true), 0.0);
    }

    #[test]
    fn the_background_uniform_matches_the_layout_the_shader_expects() {
        // Three vec4s: top colour, bottom colour, and the span.
        assert_eq!(std::mem::size_of::<BackgroundUniform>(), 3 * 16);
    }

    #[test]
    fn the_background_packs_its_colours_and_the_rows_it_runs_over() {
        let packed = background_uniform([0.1, 0.2, 0.3], [0.4, 0.5, 0.6], 10.0, 200.0);
        assert_eq!(packed.top, [0.1, 0.2, 0.3, 1.0]);
        assert_eq!(packed.bottom, [0.4, 0.5, 0.6, 1.0]);
        assert_eq!(packed.span, [10.0, 200.0, 0.0, 0.0]);
    }

    #[test]
    fn the_shadow_plan_gets_the_same_lights_the_shader_shines() {
        let mut sun_transform = Transform::default();
        sun_transform.rotation = glam::Quat::from_rotation_y(90f32.to_radians());
        let mut lamp_transform = Transform::default();
        lamp_transform.translation = glam::Vec3::new(1.0, 2.0, 3.0);
        let sun = Light {
            kind: LightKind::Sun,
            color: [1.0, 0.5, 0.25],
            intensity: 2.0,
        };
        let lamp = Light {
            kind: LightKind::Point,
            color: [1.0, 1.0, 1.0],
            intensity: 0.0,
        };
        let lights = vec![(sun_transform, sun), (lamp_transform, lamp)];
        let rebuilt = lights_for_shadows(&lights_uniform(&lights));
        assert_eq!(rebuilt.len(), 2);
        // The sun shines the same way.
        let want = crate::scene::light::shine_direction(&lights[0].0);
        let got = crate::scene::light::shine_direction(&rebuilt[0].0);
        assert!((want - got).length() < 1e-5);
        assert!(matches!(rebuilt[0].1.kind, LightKind::Sun));
        // The lamp is where it was, and one that gives no light still gives none.
        assert!(matches!(rebuilt[1].1.kind, LightKind::Point));
        assert_eq!(rebuilt[1].0.translation, glam::Vec3::new(1.0, 2.0, 3.0));
        assert!(rebuilt[0].1.intensity > 0.0 && rebuilt[1].1.intensity <= 0.0);
        // So only the sun casts a shadow.
        let casters = crate::render::shadow::pick_casters(&rebuilt);
        assert_eq!(casters.suns, vec![0]);
        assert!(casters.points.is_empty());
    }

    #[test]
    fn no_lights_packs_to_a_count_of_zero() {
    let uniform = lights_uniform(&[]);
        assert_eq!(uniform.count, [0, 0, 0, 0]);
    }

    #[test]
    fn a_sun_packs_its_direction_and_scaled_colour() {
        let mut transform = Transform::default();
        transform.rotation = glam::Quat::from_rotation_y(90f32.to_radians());
        let sun = Light {
            kind: LightKind::Sun,
            color: [1.0, 0.5, 0.25],
            intensity: 2.0,
        };
        let uniform = lights_uniform(&[(transform, sun)]);
        assert_eq!(uniform.count[0], 1);
        let packed = uniform.items[0];
        assert_eq!(packed.position[3], 0.0);
        // Rays travel along the object's -Z, which a quarter turn about Y
        // sends to -X.
        assert!((packed.direction[0] + 1.0).abs() < 1e-5);
        assert!(packed.direction[1].abs() < 1e-5 && packed.direction[2].abs() < 1e-5);
        assert_eq!(packed.color, [2.0, 1.0, 0.5, 0.0]);
    }

    #[test]
    fn a_point_light_packs_its_position_and_kind() {
        let mut transform = Transform::default();
        transform.translation = glam::Vec3::new(1.0, 2.0, 3.0);
        let lamp = Light {
            kind: LightKind::Point,
            color: [1.0, 1.0, 1.0],
            intensity: 40.0,
        };
        let uniform = lights_uniform(&[(transform, lamp)]);
        assert_eq!(uniform.count[0], 1);
        assert_eq!(uniform.items[0].position, [1.0, 2.0, 3.0, 1.0]);
        assert_eq!(uniform.items[0].color, [40.0, 40.0, 40.0, 0.0]);
    }

    #[test]
    fn lights_past_the_cap_are_left_out() {
        let many: Vec<_> = (0..12)
            .map(|_| (Transform::default(), Light::point()))
            .collect();
        let uniform = lights_uniform(&many);
        assert_eq!(uniform.count[0] as usize, MAX_LIGHTS);
    }
}