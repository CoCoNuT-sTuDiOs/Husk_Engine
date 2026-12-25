//! The Husk project file, version 2: the whole scene in one file.
//!
//! Layout: the four bytes `HUSK`, the format version (u32), the length of the
//! description (u64), the description (JSON), then the heavy data (meshes and
//! skin weights) as raw little-endian numbers. The description says where each
//! piece of heavy data starts, counted from the start of that last part.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::animation::channels::{Channels, Interpolation, Property, Value};
use crate::animation::keyframes::Timeline;
use crate::animation::pose::Pose;
use crate::geometry::mesh::MeshData;
use crate::rig::geodesic::STATIC_INFLUENCE_INDEX;
use crate::rig::skinning::VertexWeights;
use crate::rig::{Bone, Skeleton};
use crate::scene::{
    Object, ObjectKind, Parenting, Scene, camera, light, material, output, texture, transform, world,
};

const MAGIC: &[u8; 4] = b"HUSK";

/// Bump this when the file layout changes in a way older readers cannot
/// follow, so such files are refused with a clear message.
const FORMAT_VERSION: u32 = 2;

/// Where a mesh sits in the heavy data: its points (3 numbers each), then its
/// normals (3 each), then its triangle indices (1 each), then, when `has_uvs`
/// is set, its texture coordinates (2 each).
#[derive(Serialize, Deserialize, Clone, Copy)]
struct MeshRef {
    offset: u64,
    vertices: u64,
    indices: u64,
    /// Whether the texture coordinates follow the indices. Missing in a file
    /// saved before they existed, which then has none.
    #[serde(default)]
    has_uvs: bool,
}
/// Where a set of skin weights sits in the heavy data: per vertex, four joint
/// indices then four weights.
#[derive(Serialize, Deserialize, Clone, Copy)]
struct WeightsRef {
    offset: u64,
    vertices: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type")]
enum KindData {
    Mesh,
    Rig,
    Camera { fov_degrees: f32 },
    Light { sun: bool, color: [f32; 3], intensity: f32 },
}

#[derive(Serialize, Deserialize)]
struct MaterialData {
    base_color: [f32; 3],
    roughness: f32,
    metalness: f32,
    /// The picture on the base colour (an id in the project's list of pictures).
    /// Missing in a file saved before pictures existed: none.
    #[serde(default)]
    image: Option<u64>,
    #[serde(default = "default_tiling")]
    tiling: [f32; 2],
    #[serde(default)]
    offset: [f32; 2],
    /// The pictures on the extra maps, in the order of `MapKind::ALL`.
    #[serde(default)]
    maps: [Option<u64>; 5],
    #[serde(default = "default_normal_strength")]
    normal_strength: f32,
    #[serde(default)]
    emissive: [f32; 3],
}

#[derive(Serialize, Deserialize)]
struct ParentData {
    parent_id: u64,
    inverse: [f32; 16],
    bone: Option<usize>,
}

#[derive(Serialize, Deserialize)]
struct TwistData {
    source_role: String,
    share: f32,
}

#[derive(Serialize, Deserialize)]
struct LimitData {
    x: Option<[f32; 2]>,
    y: Option<[f32; 2]>,
    z: Option<[f32; 2]>,
}

#[derive(Serialize, Deserialize)]
struct BoneData {
    name: String,
    parent: Option<usize>,
    position: [f32; 3],
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    twist: Option<TwistData>,
    #[serde(default)]
    limit: Option<LimitData>,
    rotation: [f32; 4],
    scale: [f32; 3],
}

#[derive(Serialize, Deserialize)]
struct KeyData {
    time: f32,
    rotations: Vec<[f32; 4]>,
    offset: [f32; 3],
}

#[derive(Serialize, Deserialize)]
struct ChannelKeyData {
    time: f32,
    value: Vec<f32>,
    interpolation: String,
}

#[derive(Serialize, Deserialize)]
struct ChannelData {
    property: String,
    keys: Vec<ChannelKeyData>,
}

#[derive(Serialize, Deserialize)]
struct ObjectData {
    id: u64,
    name: String,
    kind: KindData,
    translation: [f32; 3],
    rotation: [f32; 4],
    scale: [f32; 3],
    material: MaterialData,
    #[serde(default)]
    locked: bool,
    #[serde(default)]
    parent: Option<ParentData>,
    #[serde(default)]
    preserve_volume: bool,
    /// The id of the rig the part's skin follows, if it is bound to one.
    #[serde(default)]
    skin: Option<u64>,
    #[serde(default)]
    bones: Vec<BoneData>,
    #[serde(default)]
    pose_rotations: Vec<[f32; 4]>,
    #[serde(default)]
    pose_offset: [f32; 3],
    #[serde(default)]
    keys: Vec<KeyData>,
    #[serde(default)]
    cycle_period: Option<f32>,
    #[serde(default)]
    travel_speed: f32,
    #[serde(default)]
    travel_velocity: [f32; 3],
    #[serde(default)]
    channels: Vec<ChannelData>,
    #[serde(default)]
    mesh: Option<MeshRef>,
    #[serde(default)]
    weights: Option<WeightsRef>,
    #[serde(default)]
    layers: Option<LayersData>,
}
/// A PNG in the heavy data.
#[derive(Serialize, Deserialize, Clone, Copy)]
struct PngRef {
    offset: u64,
    length: u64,
}

#[derive(Serialize, Deserialize)]
struct SheetData {
    name: String,
    visible: bool,
    png: PngRef,
}

#[derive(Serialize, Deserialize)]
struct LayersData {
    base: PngRef,
    sheets: Vec<SheetData>,
    shown: u64,
}

#[derive(Serialize, Deserialize)]
struct WorldData {
    background: [f32; 3],
    ambient: f32,
    reflections: f32,
    background_top: [f32; 3],
    gradient: bool,
    /// Missing in a file saved before shadows existed: they are on.
    #[serde(default = "default_shadows")]
    shadows: bool,
    #[serde(default = "default_shadow_darkness")]
    shadow_darkness: f32,
    #[serde(default = "default_shadow_softness")]
    shadow_softness: f32,
}

#[derive(Serialize, Deserialize)]
struct OutputData {
    width: u32,
    height: u32,
    fps: u32,
}

#[derive(Serialize, Deserialize)]
/// Where one of the project's pictures sits in the heavy data: the bytes of its PNG.
struct ImageRef {
    id: u64,
    name: String,
    width: u32,
    height: u32,
    offset: u64,
    length: u64,
}

#[derive(Serialize, Deserialize)]
struct SceneData {
    active_object: usize,
    next_id: u64,
    /// The pictures objects wear. Missing in a file saved before they existed.
    #[serde(default)]
    images: Vec<ImageRef>,
    #[serde(default)]
    next_image_id: u64,
    objects: Vec<ObjectData>,
    /// Missing in a file means the defaults, so settings can be added later.
    #[serde(default)]
    world: Option<WorldData>,
    #[serde(default)]
    output: Option<OutputData>,
}

/// A saved rotation limit. An axis whose numbers are not numbers is dropped (it
/// then turns freely), and a limit with no axis left is no limit.
fn limit_from_saved(saved: Option<&LimitData>) -> Option<crate::rig::limits::RotationLimit> {
    let saved = saved?;
    let axis = |range: Option<[f32; 2]>| {
        range
            .filter(|range| range[0].is_finite() && range[1].is_finite())
            .map(|range| (range[0], range[1]))
    };
    let limit = crate::rig::limits::RotationLimit {
        x: axis(saved.x),
        y: axis(saved.y),
        z: axis(saved.z),
    };
    if limit.is_empty() {
        None
    } else {
        Some(limit)
    }
}

fn property_name(property: Property) -> &'static str {
match property {
        Property::Position => "position",
        Property::Rotation => "rotation",
        Property::Scale => "scale",
        Property::Colour => "colour",
        Property::Roughness => "roughness",
        Property::Metalness => "metalness",
        Property::CameraFov => "camera_fov",
        Property::LightColour => "light_colour",
        Property::LightIntensity => "light_intensity",
    }
}

fn property_from_name(name: &str) -> Option<Property> {
    Some(match name {
        "position" => Property::Position,
        "rotation" => Property::Rotation,
        "scale" => Property::Scale,
        "colour" => Property::Colour,
        "roughness" => Property::Roughness,
        "metalness" => Property::Metalness,
        "camera_fov" => Property::CameraFov,
        "light_colour" => Property::LightColour,
        "light_intensity" => Property::LightIntensity,
        _ => return None,
    })
}

fn interpolation_name(interpolation: Interpolation) -> &'static str {
    match interpolation {
        Interpolation::Step => "step",
        Interpolation::Linear => "linear",
        Interpolation::Smooth => "smooth",
    }
}

fn interpolation_from_name(name: &str) -> Option<Interpolation> {
    Some(match name {
        "step" => Interpolation::Step,
        "linear" => Interpolation::Linear,
        "smooth" => Interpolation::Smooth,
        _ => return None,
    })
}

fn value_to_numbers(value: &Value) -> Vec<f32> {
    match value {
        Value::Scalar(v) => vec![*v],
        Value::Vector(v) => v.to_array().to_vec(),
        Value::Rotation(q) => q.to_array().to_vec(),
    }
}

/// The value a property takes, from saved numbers: four for a rotation, three
/// for a position, scale or colour, one for everything else.
fn numbers_to_value(property: Property, numbers: &[f32]) -> Option<Value> {
    if !numbers.iter().all(|n| n.is_finite()) {
        return None;
    }
    match (property, numbers.len()) {
        (Property::Rotation, 4) => Some(Value::Rotation(glam::Quat::from_slice(numbers))),
        (
            Property::Position | Property::Scale | Property::Colour | Property::LightColour,
            3,
        ) => Some(Value::Vector(glam::Vec3::from_slice(numbers))),
        (
            Property::Roughness
            | Property::Metalness
            | Property::CameraFov
            | Property::LightIntensity,
            1,
        ) => Some(Value::Scalar(numbers[0])),
        _ => None,
    }
}

fn finite3(values: [f32; 3]) -> bool {
    values.iter().all(|v| v.is_finite())
}

/// A normalized rotation, or None if the numbers are invalid.
fn unit_quat(values: [f32; 4]) -> Option<glam::Quat> {
    if !values.iter().all(|v| v.is_finite()) {
        return None;
    }
    let q = glam::Quat::from_array(values);
    if q.length_squared() < 1e-12 {
        None
    } else {
        Some(q.normalize())
    }
}

fn push_f32(blob: &mut Vec<u8>, value: f32) {
    blob.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(blob: &mut Vec<u8>, value: u32) {
    blob.extend_from_slice(&value.to_le_bytes());
}

fn write_mesh(blob: &mut Vec<u8>, mesh: &MeshData) -> Result<MeshRef, String> {
    if mesh.normals.len() != mesh.positions.len() {
        return Err("A mesh has a different number of normals and points".to_string());
    }
    let offset = blob.len() as u64;
    for point in &mesh.positions {
        for value in point {
            push_f32(blob, *value);
        }
    }
    for normal in &mesh.normals {
        for value in normal {
            push_f32(blob, *value);
        }
    }
    for index in &mesh.indices {
        push_u32(blob, *index);
    }
    // Texture coordinates go after the indices, when the mesh has one for
    // every point.
    let has_uvs = !mesh.positions.is_empty() && mesh.uvs.len() == mesh.positions.len();
    if has_uvs {
        for uv in &mesh.uvs {
            for value in uv {
                push_f32(blob, *value);
            }
        }
    }
    Ok(MeshRef {
        has_uvs,
        offset,
        vertices: mesh.positions.len() as u64,
        indices: mesh.indices.len() as u64,
    })
}

fn write_weights(blob: &mut Vec<u8>, weights: &[VertexWeights]) -> WeightsRef {
    let offset = blob.len() as u64;
    for vertex in weights {
        for joint in vertex.joint_indices {
            push_u32(blob, joint);
        }
        for weight in vertex.weights {
            push_f32(blob, weight);
        }
    }
    WeightsRef {
        offset,
        vertices: weights.len() as u64,
    }
}

fn object_data(
    object: &Object,
    blob: &mut Vec<u8>,
    meshes: &mut HashMap<usize, MeshRef>,
) -> Result<ObjectData, String> {
    let kind = match object.kind {
        ObjectKind::Mesh => KindData::Mesh,
        ObjectKind::Rig => KindData::Rig,
        ObjectKind::Camera(lens) => KindData::Camera {
            fov_degrees: lens.fov_degrees,
        },
        ObjectKind::Light(lamp) => KindData::Light {
            sun: lamp.kind == light::LightKind::Sun,
            color: lamp.color,
            intensity: lamp.intensity,
        },
    };

    // Objects that share a mesh (a duplicate and its original) share one copy
    // of it in the file too.
    let mesh = match &object.mesh {
        Some(shared) => {
            let key = Arc::as_ptr(shared) as usize;
            let reference = match meshes.get(&key) {
                Some(reference) => *reference,
                None => {
                    let reference = write_mesh(blob, shared)?;
                    meshes.insert(key, reference);
                    reference
                }
            };
            Some(reference)
        }
        None => None,
    };

    // Weights are saved only when they match the mesh, so a stale set can
    // never make the file unreadable.
    let weights = match (&object.weights, &mesh) {
        (Some(list), Some(reference)) if list.len() as u64 == reference.vertices => {
            Some(write_weights(blob, list))
        }
        _ => None,
    };

        let layers = match &object.layers {
        Some(stack) if object.material.image == Some(stack.shown) => {
            let mut store = |image: &Arc<texture::ImageData>| -> Result<PngRef, String> {
                let png = image.png_bytes()?;
                let offset = blob.len() as u64;
                blob.extend_from_slice(&png);
                Ok(PngRef {
                    offset,
                    length: png.len() as u64,
                })
            };
            let base = store(&stack.base)?;
            let mut sheets = Vec::new();
            for sheet in &stack.sheets {
                sheets.push(SheetData {
                    name: sheet.name.clone(),
                    visible: sheet.visible,
                    png: store(&sheet.image)?,
                });
            }
            Some(LayersData {
                base,
                sheets,
                shown: stack.shown,
            })
        }
        _ => None,
    };

    Ok(ObjectData {
        layers,
        id: object.id,
        name: object.name.clone(),
        kind,
        translation: object.transform.translation.to_array(),
        rotation: object.transform.rotation.to_array(),
        scale: object.transform.scale.to_array(),
        material: MaterialData {
            base_color: object.material.base_color,
            roughness: object.material.roughness,
            metalness: object.material.metalness,
            image: object.material.image,
            tiling: object.material.tiling,
            offset: object.material.offset,
            maps: object.material.maps,
            normal_strength: object.material.normal_strength,
            emissive: object.material.emissive,
        },
         locked: object.locked,
         preserve_volume: object.preserve_volume,
        skin: object.skin,
        parent: object.parent.map(|link| ParentData {
            parent_id: link.parent_id,
            inverse: link.inverse.to_cols_array(),
            bone: link.bone,
        }),
        bones: object
            .skeleton
            .bones
            .iter()
            .map(|bone| BoneData {
                name: bone.name.clone(),
                parent: bone.parent,
                position: bone.local_position.to_array(),
                rotation: bone.local_rotation.to_array(),
                scale: bone.local_scale.to_array(),
                limit: bone.limit.map(|limit| LimitData {
                    x: limit.x.map(|(low, high)| [low, high]),
                    y: limit.y.map(|(low, high)| [low, high]),
                    z: limit.z.map(|(low, high)| [low, high]),
                }),
                twist: bone.twist.as_ref().map(|rule| TwistData {
                    source_role: rule.source_role.clone(),
                    share: rule.share,
                }),
                role: bone.role.clone(),
            })
            .collect(),
        pose_rotations: object.pose.rotations.iter().map(|q| q.to_array()).collect(),
        pose_offset: object.pose.root_offset.to_array(),
        keys: object
            .timeline
            .keys
            .iter()
            .map(|key| KeyData {
                time: key.time,
                rotations: key.rotations.iter().map(|q| q.to_array()).collect(),
                offset: key.offset.to_array(),
            })
            .collect(),
        cycle_period: object.timeline.cycle_period,
        travel_speed: object.timeline.travel_speed,
        travel_velocity: object.timeline.travel_velocity.to_array(),
        channels: object
            .channels
            .channels
            .iter()
            .map(|channel| ChannelData {
                property: property_name(channel.property).to_string(),
                keys: channel
                    .keys
                    .iter()
                    .map(|key| ChannelKeyData {
                        time: key.time,
                        value: value_to_numbers(&key.value),
                        interpolation: interpolation_name(key.interpolation).to_string(),
                    })
                    .collect(),
            })
            .collect(),
        mesh,
        weights,
    })
}

/// Writes the whole scene to `path`. Returns a short summary, or the reason it
/// could not be written.
pub fn write_scene(path: &str, scene: &Scene) -> Result<String, String> {
    let mut blob: Vec<u8> = Vec::new();
    let mut meshes: HashMap<usize, MeshRef> = HashMap::new();
    let mut objects = Vec::with_capacity(scene.objects.len());
    for object in &scene.objects {
        objects.push(object_data(object, &mut blob, &mut meshes)?);
    }
    // The pictures go last in the heavy data, so files without any keep their layout.
    let mut image_refs: Vec<ImageRef> = Vec::with_capacity(scene.images.len());
    for (id, image) in &scene.images {
        let png = image.png_bytes()?;
        let offset = blob.len() as u64;
        blob.extend_from_slice(&png);
        image_refs.push(ImageRef {
            id: *id,
            name: image.name.clone(),
            width: image.width,
            height: image.height,
            offset,
            length: png.len() as u64,
        });
    }
    let data = SceneData {
        active_object: scene.active_object,
        next_id: scene.next_id,
        images: image_refs,
        next_image_id: scene.next_image_id,
        objects,
        world: Some(WorldData {
            background: scene.world.background,
            ambient: scene.world.ambient,
            reflections: scene.world.reflections,
            background_top: scene.world.background_top,
            gradient: scene.world.gradient,
            shadows: scene.world.shadows,
            shadow_darkness: scene.world.shadow_darkness,
            shadow_softness: scene.world.shadow_softness,
        }),
        output: Some(OutputData {
            width: scene.output.width,
            height: scene.output.height,
            fps: scene.output.fps,
        }),
    };
    let json =
        serde_json::to_vec(&data).map_err(|e| format!("Could not encode the project: {e}"))?;

    let mut bytes = Vec::with_capacity(16 + json.len() + blob.len());
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    bytes.extend_from_slice(&(json.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&json);
    bytes.extend_from_slice(&blob);

    // Written beside the real file first and then moved into place, so a crash
    // while saving never destroys the previous save.
    let temporary = format!("{path}.saving");
    std::fs::write(&temporary, &bytes).map_err(|e| format!("Could not write {path}: {e}"))?;
    std::fs::rename(&temporary, path).map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        format!("Could not write {path}: {e}")
    })?;
    Ok(format!("Saved {} objects to {path}", scene.objects.len()))
}

fn default_normal_strength() -> f32 {
    1.0
}

fn default_tiling() -> [f32; 2] {
[1.0, 1.0]
}

fn default_shadows() -> bool {
 world::World::default().shadows
}

fn default_shadow_darkness() -> f32 {
    world::World::default().shadow_darkness
}

fn default_shadow_softness() -> f32 {
    world::World::default().shadow_softness
}

fn damaged() -> String {
    "The project file is damaged: some of its data runs past the end of the file".to_string()
}

fn to_usize(value: u64) -> Result<usize, String> {
    usize::try_from(value).map_err(|_| damaged())
}

/// `length` bytes of the heavy data starting at `offset`, or an error when they
/// would run past its end.
fn blob_range(blob: &[u8], offset: u64, length: u64) -> Result<&[u8], String> {
    let start = to_usize(offset)?;
    let length = to_usize(length)?;
    start
        .checked_add(length)
        .and_then(|end| blob.get(start..end))
        .ok_or_else(damaged)
}

/// The number at position `unit` (counted in 4-byte units) of `bytes`.
fn f32_at(bytes: &[u8], unit: usize) -> f32 {
    f32::from_le_bytes(bytes[unit * 4..unit * 4 + 4].try_into().unwrap())
}

fn u32_at(bytes: &[u8], unit: usize) -> u32 {
    u32::from_le_bytes(bytes[unit * 4..unit * 4 + 4].try_into().unwrap())
}

fn read_mesh(blob: &[u8], reference: MeshRef, label: &str) -> Result<MeshData, String> {
    let vertices = to_usize(reference.vertices)?;
    let indices = to_usize(reference.indices)?;
    let length = vertices
        .checked_mul(24)
        .and_then(|points| indices.checked_mul(4).and_then(|tri| points.checked_add(tri)))
        .and_then(|used| {
            if reference.has_uvs {
                vertices.checked_mul(8).and_then(|uvs| used.checked_add(uvs))
            } else {
                Some(used)
            }
        })
        .ok_or_else(damaged)?;
    let bytes = blob_range(blob, reference.offset, length as u64)?;

    let mut mesh = MeshData::default();
    mesh.positions.reserve(vertices);
    mesh.normals.reserve(vertices);
    mesh.indices.reserve(indices);
    for i in 0..vertices {
        mesh.positions.push([
            f32_at(bytes, i * 3),
            f32_at(bytes, i * 3 + 1),
            f32_at(bytes, i * 3 + 2),
        ]);
    }
    let normals_start = vertices * 3;
    for i in 0..vertices {
        mesh.normals.push([
            f32_at(bytes, normals_start + i * 3),
            f32_at(bytes, normals_start + i * 3 + 1),
            f32_at(bytes, normals_start + i * 3 + 2),
        ]);
    }
    let indices_start = vertices * 6;
    for i in 0..indices {
        mesh.indices.push(u32_at(bytes, indices_start + i));
    }

    if reference.has_uvs {
        let uvs_start = indices_start + indices;
        mesh.uvs.reserve(vertices);
        for i in 0..vertices {
            let u = f32_at(bytes, uvs_start + i * 2);
            let v = f32_at(bytes, uvs_start + i * 2 + 1);
            mesh.uvs.push([
                if u.is_finite() { u } else { 0.0 },
                if v.is_finite() { v } else { 0.0 },
            ]);
        }
    }

    if mesh.indices.len() % 3 != 0 {
        return Err(format!("{label} has a mesh that is not made of whole triangles"));
    }
    if mesh.indices.iter().any(|index| (*index as usize) >= vertices) {
        return Err(format!("{label} has a mesh with a triangle that points at a missing point"));
    }
    let finite = mesh
        .positions
        .iter()
        .chain(mesh.normals.iter())
        .all(|point| finite3(*point));
    if !finite {
        return Err(format!("{label} has a mesh with an invalid number"));
    }
    Ok(mesh)
}

fn read_weights(
    blob: &[u8],
    reference: WeightsRef,
    bone_count: usize,
    label: &str,
) -> Result<Vec<VertexWeights>, String> {
    let vertices = to_usize(reference.vertices)?;
    let length = vertices.checked_mul(32).ok_or_else(damaged)?;
    let bytes = blob_range(blob, reference.offset, length as u64)?;
    let mut weights = Vec::with_capacity(vertices);
    for vertex in 0..vertices {
        let base = vertex * 8;
        let mut joint_indices = [0u32; 4];
        let mut values = [0f32; 4];
        for slot in 0..4 {
            joint_indices[slot] = u32_at(bytes, base + slot);
            values[slot] = f32_at(bytes, base + 4 + slot);
        }
        for slot in 0..4 {
            if !values[slot].is_finite() || values[slot] < 0.0 {
                return Err(format!("{label}: vertex {vertex} has an invalid skin weight"));
            }
            if values[slot] > 0.0
                && (joint_indices[slot] as usize) >= bone_count
                && joint_indices[slot] != STATIC_INFLUENCE_INDEX
            {
                return Err(format!(
                    "{label}: vertex {vertex} is weighted to bone {}, but it only has {bone_count} bones",
                    joint_indices[slot]
                ));
            }
        }
        weights.push(VertexWeights {
            joint_indices,
            weights: values,
        });
    }
    Ok(weights)
}

fn object_from_data(
    index: usize,
    entry: &ObjectData,
    blob: &[u8],
    shared: &mut HashMap<(u64, u64, u64), Arc<MeshData>>,
) -> Result<Object, String> {
    let label = format!("Object {index} ('{}')", entry.name);

    // Placement and look.
    let rotation =
        unit_quat(entry.rotation).ok_or_else(|| format!("{label} has an invalid rotation"))?;
    if !finite3(entry.translation) || !finite3(entry.scale) {
        return Err(format!("{label} has an invalid placement"));
    }
    let placed = transform::Transform {
        translation: glam::Vec3::from_array(entry.translation),
        rotation,
        scale: transform::clamp_scale(glam::Vec3::from_array(entry.scale)),
    };
    let look = &entry.material;
    if !finite3(look.base_color) || !look.roughness.is_finite() || !look.metalness.is_finite() {
        return Err(format!("{label} has an invalid colour or finish"));
    }
    let surface = material::Material {
        base_color: look.base_color,
        image: look.image,
        tiling: look.tiling,
        offset: look.offset,
        maps: look.maps,
        normal_strength: look.normal_strength,
        emissive: look.emissive,
        roughness: look.roughness,
        metalness: look.metalness,
        ..material::Material::default()

    }
    .clamped();

    let kind = match &entry.kind {
        KindData::Mesh => ObjectKind::Mesh,
        KindData::Rig => ObjectKind::Rig,
        KindData::Camera { fov_degrees } => {
            if !fov_degrees.is_finite() {
                return Err(format!("{label} has an invalid lens"));
            }
            ObjectKind::Camera(
                camera::Camera {
                    fov_degrees: *fov_degrees,
                }
                .clamped(),
            )
        }
        KindData::Light {
            sun,
            color,
            intensity,
        } => {
            if !finite3(*color) || !intensity.is_finite() {
                return Err(format!("{label} has an invalid light"));
            }
            ObjectKind::Light(
                light::Light {
                    kind: if *sun {
                        light::LightKind::Sun
                    } else {
                        light::LightKind::Point
                    },
                    color: *color,
                    intensity: *intensity,
                }
                .clamped(),
            )
        }
    };

    // Skeleton: parents must come before their children.
    let bone_count = entry.bones.len();
    let mut skeleton = Skeleton::default();
    for (i, bone) in entry.bones.iter().enumerate() {
        if let Some(parent) = bone.parent {
            if parent >= i {
                return Err(format!(
                    "{label}: bone {i} ('{}') is listed before its parent {parent}",
                    bone.name
                ));
            }
        }
        let Some(bone_rotation) = unit_quat(bone.rotation) else {
            return Err(format!("{label}: bone {i} ('{}') has an invalid rotation", bone.name));
        };
        if !finite3(bone.position) || !finite3(bone.scale) {
            return Err(format!("{label}: bone {i} ('{}') has an invalid number", bone.name));
        }
        skeleton.bones.push(Bone {
            name: bone.name.clone(),
            parent: bone.parent,
            local_position: glam::Vec3::from_array(bone.position),
            local_rotation: bone_rotation,
            local_scale: glam::Vec3::from_array(bone.scale),
            limit: limit_from_saved(bone.limit.as_ref()),
            twist: bone.twist.as_ref().map(|rule| crate::rig::twist::Twist {
                source_role: rule.source_role.clone(),
                share: if rule.share.is_finite() { rule.share } else { 0.0 },
            }),
            role: bone.role.clone(),
        });
    }

    // Mesh and skin weights.
    let mesh = match entry.mesh {
        Some(reference) => {
            let key = (reference.offset, reference.vertices, reference.indices);
            let found = match shared.get(&key) {
                Some(found) => found.clone(),
                None => {
                    let read = Arc::new(read_mesh(blob, reference, &label)?);
                    shared.insert(key, read.clone());
                    read
                }
            };
            Some(found)
        }
        None => None,
    };
    let weights = match entry.weights {
        Some(reference) => {
            let vertices = mesh.as_ref().map_or(0, |m| m.positions.len()) as u64;
            if reference.vertices != vertices {
                return Err(format!(
                    "{label} has skin weights for a different number of vertices than its mesh"
                ));
            }
            // A part bound to a rig is weighted to the rig's bones. Those are checked
            // once every object is read (see `scene_from_data`).
            let allowed = if entry.skin.is_some() {
                STATIC_INFLUENCE_INDEX as usize
            } else {
                bone_count
            };
            Some(read_weights(blob, reference, allowed, &label)?)
        }
        None => None,
    };

    // The pose it was left in.
    let mut pose = Pose::rest_for(&skeleton);
    if entry.pose_rotations.len() == bone_count {
        let mut rotations = Vec::with_capacity(bone_count);
        for values in &entry.pose_rotations {
            rotations.push(
                unit_quat(*values).ok_or_else(|| format!("{label} has an invalid pose"))?,
            );
        }
        pose.rotations = rotations;
    }
    if finite3(entry.pose_offset) {
        pose.root_offset = glam::Vec3::from_array(entry.pose_offset);
    }

    // The bone animation.
    if let Some(period) = entry.cycle_period {
        if !period.is_finite() || period <= 0.0 {
            return Err(format!("{label} has an invalid repeat length"));
        }
    }
    if !entry.travel_speed.is_finite() || !finite3(entry.travel_velocity) {
        return Err(format!("{label} has an invalid travel speed"));
    }
    let mut timeline = Timeline::default();
    for (i, key) in entry.keys.iter().enumerate() {
        if !key.time.is_finite() || !finite3(key.offset) {
            return Err(format!("{label}: key {i} has an invalid time or position"));
        }
        let mut rotations = Vec::with_capacity(key.rotations.len());
        for values in &key.rotations {
            rotations.push(
                unit_quat(*values).ok_or_else(|| format!("{label}: key {i} has an invalid rotation"))?,
            );
        }
        timeline.set_key_with_offset(key.time, rotations, glam::Vec3::from_array(key.offset));
    }
    timeline.cycle_period = entry.cycle_period;
    timeline.travel_speed = entry.travel_speed;
    timeline.travel_velocity = glam::Vec3::from_array(entry.travel_velocity);

    // The animation of everything else: placement, look, lens and light.
    let mut channels = Channels::default();
    for channel in &entry.channels {
        let property = property_from_name(&channel.property).ok_or_else(|| {
            format!(
                "{label} animates '{}', which this version of Husk does not know",
                channel.property
            )
        })?;
        for key in &channel.keys {
            let interpolation = interpolation_from_name(&key.interpolation)
                .ok_or_else(|| format!("{label} has an unknown kind of key"))?;
            let value = numbers_to_value(property, &key.value)
                .ok_or_else(|| format!("{label} has an invalid animation key"))?;
            if !channels.set_key(property, key.time, value, interpolation) {
                return Err(format!("{label} has an invalid animation key"));
            }
        }
    }

    let parent = match &entry.parent {
        Some(link) => {
            if link.inverse.iter().any(|v| !v.is_finite()) {
                return Err(format!("{label} has an invalid parent link"));
            }
            Some(Parenting {
                parent_id: link.parent_id,
                inverse: glam::Mat4::from_cols_array(&link.inverse),
                bone: link.bone,
            })
        }
        None => None,
    };

        let layers = match &entry.layers {
        Some(saved) => {
            let read = |at: PngRef| -> Result<Arc<texture::ImageData>, String> {
                let bytes = blob_range(blob, at.offset, at.length)?;
                let (image, _) = texture::decode_image(bytes, "Layer")?;
                Ok(Arc::new(image))
            };
            let base = read(saved.base)?;
            let mut sheets = Vec::new();
            for sheet in saved.sheets.iter().take(crate::scene::layers::MAX_SHEETS) {
                let image = read(sheet.png)?;
                if (image.width, image.height) != (base.width, base.height) {
                    return Err(format!("{label} has a layer of the wrong size"));
                }
                sheets.push(crate::scene::layers::Layer {
                    name: sheet.name.clone(),
                    visible: sheet.visible,
                    image,
                });
            }
            Some(crate::scene::layers::Layers {
                base,
                sheets,
                active: 0,
                shown: saved.shown,
            })
        }
        None => None,
    };

    Ok(Object {
        layers,
        name: entry.name.clone(),
        transform: placed,
        material: surface,
        kind,
        skeleton,
        weights,
        pose,
        timeline,
        channels,
        id: entry.id,
        parent,
        locked: entry.locked,
        preserve_volume: entry.preserve_volume,
        skin: entry.skin,
        mesh,
        ..Object::default()
    })
}

fn scene_from_data(data: SceneData, blob: &[u8]) -> Result<Scene, String> {
    if data.objects.is_empty() {
        return Err("The project has no objects".to_string());
    }
    if data.active_object >= data.objects.len() {
        return Err("The project's active object does not exist".to_string());
    }

    let mut shared: HashMap<(u64, u64, u64), Arc<MeshData>> = HashMap::new();
    let mut objects = Vec::with_capacity(data.objects.len());
    for (index, entry) in data.objects.iter().enumerate() {
        objects.push(object_from_data(index, entry, blob, &mut shared)?);
    }

    // Every id is its own, and parent links point at real objects.
    let mut seen = HashSet::new();
    let mut highest = 0u64;
    for object in &objects {
        if object.id != 0 && !seen.insert(object.id) {
            return Err("Two objects in the project share one id".to_string());
        }
        highest = highest.max(object.id);
    }
    let parent_of = |objects: &[Object], link_id: u64| {
        objects
            .iter()
            .position(|other| other.id != 0 && other.id == link_id)
    };
    for (index, object) in objects.iter().enumerate() {
        let Some(link) = object.parent else {
            continue;
        };
        let Some(parent) = parent_of(&objects, link.parent_id) else {
            return Err(format!(
                "Object {index} ('{}') hangs below an object that is not in the project",
                object.name
            ));
        };
        if parent == index {
            return Err(format!("Object {index} ('{}') hangs below itself", object.name));
        }
        if let Some(bone) = link.bone {
            if bone >= objects[parent].skeleton.bones.len() {
                return Err(format!(
                    "Object {index} ('{}') follows a bone its parent does not have",
                    object.name
                ));
            }
        }
        // Walking up from the parent must never meet this object.
        let mut current = Some(parent);
        for _ in 0..=objects.len() {
            match current {
                Some(i) if i == index => {
                    return Err("The project's parent links form a loop".to_string());
                }
                Some(i) => {
                    current = objects[i]
                        .parent
                        .and_then(|up| parent_of(&objects, up.parent_id));
                }
                None => break,
            }
        }
    }

// A part bound to a rig names a rig of this project, has no bones of its own,
    // and is weighted only to that rig's bones.
    for (index, object) in objects.iter().enumerate() {
        let Some(rig_id) = object.skin else {
            continue;
        };
        let Some(rig) = parent_of(&objects, rig_id) else {
            return Err(format!(
                "Object {index} ('{}') is bound to a rig that is not in the project",
                object.name
            ));
        };
        if objects[rig].kind != ObjectKind::Rig {
            return Err(format!(
                "Object {index} ('{}') is bound to something that is not a rig",
                object.name
            ));
        }
        if !object.skeleton.bones.is_empty() {
            return Err(format!(
                "Object {index} ('{}') is bound to a rig and has bones of its own",
                object.name
            ));
        }
        let rig_bones = objects[rig].skeleton.bones.len();
        if let Some(weights) = &object.weights {
            for (vertex, entry) in weights.iter().enumerate() {
                for slot in 0..4 {
                    let joint = entry.joint_indices[slot];
                    if entry.weights[slot] > 0.0
                        && joint != STATIC_INFLUENCE_INDEX
                        && (joint as usize) >= rig_bones
                    {
                        return Err(format!(
                            "Object {index} ('{}'): vertex {vertex} is weighted to bone {joint}, but its rig only has {rig_bones} bones",
                            object.name
                        ));
                    }
                }
            }
        }
    }

    // The pictures: each size is checked before it is decoded, the total against
    // the memory budget, and every picture an object wears must be there.
    let mut images: Vec<(u64, Arc<texture::ImageData>)> = Vec::with_capacity(data.images.len());
    let mut picture_bytes = 0usize;
    for reference in &data.images {
        if images.iter().any(|(id, _)| *id == reference.id) {
            return Err("Two pictures in the project share one id".to_string());
        }
        texture::check_source_size(reference.width, reference.height)?;
        if reference.width > texture::MAX_SIDE || reference.height > texture::MAX_SIDE {
            return Err(format!(
                "The picture '{}' in the project is bigger than Husk keeps",
                reference.name
            ));
        }
        picture_bytes = picture_bytes
            .saturating_add(reference.width as usize * reference.height as usize * 4);
        if picture_bytes > texture::MAX_TOTAL_BYTES {
            return Err(format!(
                "The pictures in this project need more memory than Husk allows ({} MB)",
                texture::MAX_TOTAL_BYTES / 1_048_576
            ));
        }
        let bytes = blob_range(blob, reference.offset, reference.length)?;
        let (image, _) = texture::decode_image(bytes, &reference.name).map_err(|reason| {
            format!(
                "The picture '{}' in the project cannot be read: {reason}",
                reference.name
            )
        })?;
        if (image.width, image.height) != (reference.width, reference.height) {
            return Err(format!(
                "The picture '{}' in the project is not the size the project says",
                reference.name
            ));
        }
        images.push((reference.id, Arc::new(image)));
    }
    for (index, object) in objects.iter().enumerate() {
        for id in std::iter::once(object.material.image)
            .chain(object.material.maps)
            .flatten()
        {
            if !images.iter().any(|(known, _)| *known == id) {
                return Err(format!(
                    "Object {index} ('{}') wears a picture that is not in the project",
                    object.name
                ));
            }
        }
    }
    let highest_image = images.iter().map(|(id, _)| *id).max().unwrap_or(0);

    let output = match &data.output {
    Some(saved) => output::Output {
            width: saved.width,
            height: saved.height,
            fps: saved.fps,
        }
        .clamped(),
        None => output::Output::default(),
    };
    let world = match &data.world {
        Some(saved) => {
            if !finite3(saved.background)
                || !finite3(saved.background_top)
                || !saved.ambient.is_finite()
                || !saved.reflections.is_finite()
                || !saved.shadow_darkness.is_finite()
                || !saved.shadow_softness.is_finite()
            {
                return Err("The project's world settings are invalid".to_string());
            }
            world::World {
                background: saved.background,
                ambient: saved.ambient,
                reflections: saved.reflections,
                background_top: saved.background_top,
                gradient: saved.gradient,
                shadows: saved.shadows,
                shadow_darkness: saved.shadow_darkness,
                shadow_softness: saved.shadow_softness,
            }
            .clamped()
        }
        None => world::World::default(),
    };

    Ok(Scene {
        objects,
        active_object: data.active_object,
        output,
        world,
        next_id: data.next_id.max(highest),
        images,
        next_image_id: data.next_image_id.max(highest_image),
        ..Scene::default()
    })
}

/// Reads a project file, checking it carefully so a damaged or mismatched file
/// is refused with a reason instead of corrupting the scene.
pub fn read_scene(path: &str) -> Result<Scene, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read {path}: {e}"))?;
    if bytes.first() == Some(&b'{') {
        return Err(
            "This project was saved by an older version of Husk (the first project format) and cannot be opened"
                .to_string(),
        );
    }
    if bytes.len() < 16 || &bytes[0..4] != MAGIC {
        return Err("This is not a Husk project file".to_string());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != FORMAT_VERSION {
        return Err(format!(
            "This project uses file format version {version}, but this build reads version {FORMAT_VERSION}"
        ));
    }
    let json_length = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    let json_end = usize::try_from(json_length)
        .ok()
        .and_then(|length| length.checked_add(16))
        .filter(|end| *end <= bytes.len())
        .ok_or_else(|| {
            "The project file is damaged: its description runs past the end of the file".to_string()
        })?;
    let data: SceneData = serde_json::from_slice(&bytes[16..json_end])
        .map_err(|e| format!("This is not a Husk project file: {e}"))?;
    scene_from_data(data, &bytes[json_end..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, Vec3};

    fn temp_path(name: &str) -> String {
        std::env::temp_dir()
            .join(format!("husk_scene_test_{}_{}.husk", std::process::id(), name))
            .to_string_lossy()
            .to_string()
    }

    fn triangle() -> MeshData {
        let mut mesh = MeshData::default();
        mesh.positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        mesh.normals = vec![[0.0, 0.0, 1.0]; 3];
        mesh.indices = vec![0, 1, 2];
        mesh
    }

    /// Object 0 is the empty starting object; 1 is a rigged body; 2 is a copy
    /// of the body's mesh parented to it; 3 is a camera.
    fn sample_scene() -> Scene {
        let mut scene = Scene::default();
        scene.push_object(Object::default());

        let mesh = Arc::new(triangle());
        let mut body = Object::default();
        body.name = String::from("Body");
        body.mesh = Some(mesh.clone());
        body.transform.translation = Vec3::new(1.0, 2.0, 3.0);
        body.material.roughness = 0.9;
        body.preserve_volume = true;
        body.skeleton.add_bone("root", None, Vec3::ZERO);
        body.skeleton.add_bone("arm", Some(0), Vec3::new(0.0, 1.0, 0.0));
        body.weights = Some(vec![
            VertexWeights {
                joint_indices: [0, 1, STATIC_INFLUENCE_INDEX, STATIC_INFLUENCE_INDEX],
                weights: [0.5, 0.5, 0.0, 0.0],
            };
            3
        ]);
        body.timeline
            .set_key_with_offset(0.0, vec![Quat::IDENTITY; 2], Vec3::ZERO);
        body.timeline.set_key_with_offset(
            1.0,
            vec![Quat::from_rotation_z(0.5), Quat::IDENTITY],
            Vec3::new(1.0, 0.0, 0.0),
        );
        body.key_channels(0.5);
        scene.push_object(body);

        let mut eye = Object::default();
        eye.name = String::from("Eye");
        eye.mesh = Some(mesh);
        scene.push_object(eye);
        assert!(scene.set_parent(2, Some(1)));

        let mut lens = Object::default();
        lens.kind = ObjectKind::Camera(camera::Camera { fov_degrees: 50.0 });
        scene.push_object(lens);

        scene.active_object = 1;
        scene.output = output::Output {
            width: 1280,
            height: 720,
            fps: 24,
        };
        scene
    }

    #[test]
    fn a_saved_scene_opens_the_same() {
        let path = temp_path("round_trip");
        let scene = sample_scene();
        write_scene(&path, &scene).unwrap();
        let loaded = read_scene(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(loaded.objects.len(), 4);
        assert_eq!(loaded.active_object, 1);
        assert_eq!(
            (loaded.output.width, loaded.output.height, loaded.output.fps),
            (1280, 720, 24)
        );

        let body = &loaded.objects[1];
        assert_eq!(body.name, "Body");
        assert_eq!(body.transform, scene.objects[1].transform);
        assert_eq!(body.material, scene.objects[1].material);
        assert_eq!(body.skeleton.bones.len(), 2);
        // Preserve volume comes back on for the body and stays off for the others.
        assert!(body.preserve_volume);
        assert!(!loaded.objects[2].preserve_volume);
        assert_eq!(body.skeleton.bones[1].parent, Some(0));
        let mesh = body.mesh.as_ref().expect("the body keeps its mesh");
        assert_eq!(mesh.positions, triangle().positions);
        assert_eq!(mesh.indices, vec![0, 1, 2]);
        assert_eq!(body.weights.as_ref().unwrap().len(), 3);
        assert_eq!(body.timeline.keys.len(), 2);
        assert!(!body.channels.is_empty());

        // The copy shares one mesh with the body and is still parented to it.
        let eye = &loaded.objects[2];
        assert!(Arc::ptr_eq(eye.mesh.as_ref().unwrap(), mesh));
        assert_eq!(loaded.parent_of(2), Some(1));

        assert_eq!(
            loaded.objects[3].kind,
            ObjectKind::Camera(camera::Camera { fov_degrees: 50.0 })
        );
        assert!(loaded.objects[0].mesh.is_none());
        // New objects never take an id that is already in use.
        let highest = loaded.objects.iter().map(|object| object.id).max().unwrap();
        assert!(loaded.next_id >= highest);
    }

    #[test]
    fn a_role_and_a_twist_rule_are_saved_and_open_the_same() {
        let path = temp_path("twist");
        let mut scene = sample_scene();
        let body = &mut scene.objects[1];
        body.skeleton.bones[0].role = Some(String::from("leftLowerArm"));
        body.skeleton.bones[1].role = Some(String::from("leftHand"));
        let helper = body
            .skeleton
            .add_bone("twist", Some(0), Vec3::new(0.0, 0.5, 0.0));
        body.skeleton.bones[helper].twist = Some(crate::rig::twist::Twist {
            source_role: String::from("leftHand"),
            share: 0.25,
        });
        write_scene(&path, &scene).unwrap();
        let loaded = read_scene(&path).unwrap();
        std::fs::remove_file(&path).ok();

        let bones = &loaded.objects[1].skeleton.bones;
        assert_eq!(bones.len(), 3);
        assert_eq!(bones[0].role.as_deref(), Some("leftLowerArm"));
        assert!(bones[1].twist.is_none());
        assert_eq!(
            bones[2].twist,
            Some(crate::rig::twist::Twist {
                source_role: String::from("leftHand"),
                share: 0.25,
            })
        );
    }

    #[test]
    fn a_rotation_limit_is_saved_and_opens_the_same() {
        let path = temp_path("limit");
        let mut scene = sample_scene();
        scene.objects[1].skeleton.bones[1].limit = Some(crate::rig::limits::RotationLimit {
            x: Some((0.0, 2.6)),
            y: None,
            z: Some((-0.5, 0.5)),
        });
        write_scene(&path, &scene).unwrap();
        let loaded = read_scene(&path).unwrap();
        std::fs::remove_file(&path).ok();

        let bones = &loaded.objects[1].skeleton.bones;
        assert_eq!(bones[0].limit, None);
        assert_eq!(
            bones[1].limit,
            Some(crate::rig::limits::RotationLimit {
                x: Some((0.0, 2.6)),
                y: None,
                z: Some((-0.5, 0.5)),
            })
        );
    }

     /// Object 0 is a rig with two bones; object 1 is a part bound to it, weighted
    /// to the rig's bones.
    fn bound_scene() -> Scene {
        let mut scene = Scene::default();
        let mut rig = Object::default();
        rig.kind = ObjectKind::Rig;
        rig.name = String::from("Rig");
        rig.skeleton.add_bone("root", None, Vec3::ZERO);
        rig.skeleton.add_bone("arm", Some(0), Vec3::new(1.0, 0.0, 0.0));
        let rig_index = scene.push_object(rig);
        let mut part = Object::default();
        part.name = String::from("Part");
        part.mesh = Some(Arc::new(triangle()));
        part.weights = Some(vec![
            VertexWeights {
                joint_indices: [1, 0, STATIC_INFLUENCE_INDEX, STATIC_INFLUENCE_INDEX],
                weights: [0.75, 0.25, 0.0, 0.0],
            };
            3
        ]);
        part.skin = Some(scene.objects[rig_index].id);
        scene.push_object(part);
        scene
    }

    #[test]
    fn a_part_bound_to_a_rig_is_saved_and_opens_the_same() {
        let path = temp_path("bound");
        write_scene(&path, &bound_scene()).unwrap();
        let loaded = read_scene(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(loaded.objects[1].skin, Some(loaded.objects[0].id));
        assert_eq!(loaded.objects[0].skin, None);
        let weights = loaded.objects[1]
            .weights
            .as_ref()
            .expect("the weights come back");
        assert_eq!(weights[0].joint_indices[0], 1);
        assert!((weights[0].weights[0] - 0.75).abs() < 1e-6);
    }

    #[test]
    fn a_binding_that_does_not_make_sense_is_refused_when_a_project_is_opened() {
        let path = temp_path("bound_bad");

        // Weighted to a bone the rig does not have.
        let mut scene = bound_scene();
        scene.objects[1].weights.as_mut().unwrap()[0].joint_indices[0] = 5;
        write_scene(&path, &scene).unwrap();
        assert!(read_scene(&path).is_err());

        // Bound to something that is not in the project.
        let mut scene = bound_scene();
        scene.objects[1].skin = Some(999);
        write_scene(&path, &scene).unwrap();
        assert!(read_scene(&path).is_err());

        // Bound to something that is not a rig.
        let mut scene = bound_scene();
        scene.objects[0].kind = ObjectKind::Mesh;
        write_scene(&path, &scene).unwrap();
        assert!(read_scene(&path).is_err());

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn a_picture_its_mapping_and_who_wears_it_are_saved_and_open_the_same() {
        let path = temp_path("pictures");
        let mut scene = sample_scene();
        scene.images.push((7, picture("suit")));
        scene.next_image_id = 7;
        // Two objects wear the one picture.
        for index in [1usize, 2] {
            scene.objects[index].material.image = Some(7);
            scene.objects[index].material.tiling = [2.0, 3.0];
            scene.objects[index].material.offset = [0.25, -0.5];
        }
        write_scene(&path, &scene).unwrap();
        let loaded = read_scene(&path).unwrap();
        std::fs::remove_file(&path).ok();

        // The picture is held once, with the same pixels, name and id.
        assert_eq!(loaded.images.len(), 1);
        let (id, image) = &loaded.images[0];
        assert_eq!(*id, 7);
        assert_eq!(image.name, "suit");
        assert_eq!((image.width, image.height), (8, 8));
        assert_eq!(image.pixels, scene.images[0].1.pixels);
        for index in [1usize, 2] {
            let look = &loaded.objects[index].material;
            assert_eq!(look.image, Some(7));
            assert_eq!(look.tiling, [2.0, 3.0]);
            assert_eq!(look.offset, [0.25, -0.5]);
        }
        assert_eq!(loaded.objects[3].material.image, None);
        assert_eq!(loaded.objects[3].material.tiling, [1.0, 1.0]);
        // New pictures never take an id that is in use.
        assert!(loaded.next_image_id >= 7);
    }

    #[test]
    fn the_extra_maps_and_their_strengths_are_saved_and_open_the_same() {
        let path = temp_path("maps");
        let mut scene = sample_scene();
        scene.images.push((7, picture("bumps")));
        scene.images.push((8, picture("glow")));
        scene.next_image_id = 8;
        let look = &mut scene.objects[1].material;
        look.maps[material::MapKind::Normal.slot()] = Some(7);
        look.maps[material::MapKind::Emissive.slot()] = Some(8);
        look.normal_strength = 1.5;
        look.emissive = [2.0; 3];
        write_scene(&path, &scene).unwrap();
        let loaded = read_scene(&path).unwrap();
        assert_eq!(loaded.objects[1].material, scene.objects[1].material);
        assert_eq!(loaded.images.len(), 2);

        // A map that names a picture the project does not hold is refused.
        scene.objects[1].material.maps[material::MapKind::Occlusion.slot()] = Some(99);
        write_scene(&path, &scene).unwrap();
        assert!(read_scene(&path).is_err());
        std::fs::remove_file(&path).ok();
    }

    fn picture(name: &str) -> Arc<texture::ImageData> {
        let mut pixels = Vec::new();
        for y in 0..8u8 {
            for x in 0..8u8 {
                pixels.extend_from_slice(&[x * 30, y * 30, (x ^ y) * 20, 255 - x * 5]);
            }
        }
        Arc::new(texture::ImageData::from_rgba(name, 8, 8, pixels).unwrap())
    }

    #[test]
    fn a_project_saved_before_pictures_existed_opens_without_any() {
        let old: MaterialData = serde_json::from_str(
            r#"{"base_color":[1.0,0.5,0.25],"roughness":0.4,"metalness":0.2}"#,
        )
        .unwrap();
        assert_eq!(old.image, None);
        assert_eq!(old.tiling, [1.0, 1.0]);
        assert_eq!(old.offset, [0.0, 0.0]);
        let scene: SceneData =
            serde_json::from_str(r#"{"active_object":0,"next_id":1,"objects":[]}"#).unwrap();
        assert!(scene.images.is_empty());
        assert_eq!(scene.next_image_id, 0);

        let path = temp_path("no_pictures");
        write_scene(&path, &sample_scene()).unwrap();
        let loaded = read_scene(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(loaded.images.is_empty());
    }

    #[test]
    fn damaged_pictures_are_refused_with_a_message_and_never_crash() {
        let path = temp_path("bad_pictures");
        let mut scene = sample_scene();
        scene.images.push((7, picture("suit")));
        scene.objects[1].material.image = Some(7);
        write_scene(&path, &scene).unwrap();
        let good = std::fs::read(&path).unwrap();

        // A file cut short.
        std::fs::write(&path, &good[..good.len() - 30]).unwrap();
        assert!(read_scene(&path).is_err());

        // A picture whose end is damaged: the message names the picture.
        let mut broken = good.clone();
        let length = broken.len();
        for byte in &mut broken[length - 40..] {
            *byte = 0xFF;
        }
        std::fs::write(&path, &broken).unwrap();
        let reason = read_scene(&path).err().expect("a damaged picture is refused");
        assert!(reason.contains("suit"), "{reason}");

        // An object wearing a picture the project does not hold.
        let mut orphan = sample_scene();
        orphan.objects[1].material.image = Some(99);
        write_scene(&path, &orphan).unwrap();
        assert!(read_scene(&path).is_err());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn texture_coordinates_are_saved_and_open_the_same() {
        let path = temp_path("uvs");
        let mut scene = sample_scene();
        let mut mesh = triangle();
        mesh.uvs = vec![[0.0, 0.0], [1.0, 0.0], [0.25, 0.75]];
        scene.objects[1].mesh = Some(Arc::new(mesh));
        write_scene(&path, &scene).unwrap();
        let loaded = read_scene(&path).unwrap();
        std::fs::remove_file(&path).ok();

        let body = loaded.objects[1].mesh.as_ref().unwrap();
        assert_eq!(body.uvs, vec![[0.0, 0.0], [1.0, 0.0], [0.25, 0.75]]);
        assert_eq!(body.positions, triangle().positions);
        assert_eq!(body.indices, vec![0, 1, 2]);
        // A mesh that had none opens with none.
        assert!(loaded.objects[2].mesh.as_ref().unwrap().uvs.is_empty());
        // A project saved before texture coordinates existed has no flag.
        let old: MeshRef =
            serde_json::from_str(r#"{"offset":0,"vertices":3,"indices":3}"#).unwrap();
        assert!(!old.has_uvs);
    }

    #[test]
    fn the_shadow_settings_are_saved_and_open_the_same() {
        let path = temp_path("shadows");
        let mut scene = sample_scene();
        scene.world.shadows = false;
        scene.world.shadow_darkness = 0.4;
        scene.world.shadow_softness = 3.0;
        write_scene(&path, &scene).unwrap();
        let loaded = read_scene(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(!loaded.world.shadows);
        assert_eq!(loaded.world.shadow_darkness, 0.4);
        assert_eq!(loaded.world.shadow_softness, 3.0);
    }

    #[test]
    fn a_project_saved_before_shadows_existed_opens_with_them_on() {
        let old: WorldData = serde_json::from_str(
            r#"{"background":[0.0,0.0,0.0],"ambient":1.0,"reflections":1.0,"background_top":[0.0,0.0,0.0],"gradient":false}"#,
        )
        .unwrap();
        assert!(old.shadows);
        assert_eq!(old.shadow_darkness, 0.7);
        assert_eq!(old.shadow_softness, 1.5);
    }

    #[test]
    fn files_that_are_not_scenes_or_are_damaged_are_refused() {
    assert!(read_scene("no/such/file.husk").is_err());

        let path = temp_path("refused");
        std::fs::write(&path, "not a project").unwrap();
        assert!(read_scene(&path).is_err());

        // A version 1 project was a JSON file.
        std::fs::write(&path, "{\"version\":1}").unwrap();
        let reason = read_scene(&path)
            .err()
            .expect("an old project must be refused");
        assert!(reason.contains("older"), "{reason}");

        // A file cut short is refused instead of being read past its end.
        write_scene(&path, &sample_scene()).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() - 10]).unwrap();
        assert!(read_scene(&path).is_err());
        std::fs::remove_file(&path).ok();
    }
}