//! Export: the whole scene as one binary glTF 2.0 file (.glb).
//!
//! glTF is defined by the Khronos specification
//! (https://github.com/KhronosGroup/glTF), so this follows the specification
//! and not any one program's exporter. Husk's world is Y-up and its models face
//! +Z, which is glTF's own convention, so no axes are swapped.
//!
//! What goes in:
//! - every object is a node (an empty starting object with nothing in it and
//!   nothing below it is left out);
//! - a mesh is one primitive with positions, normals and triangles, and the
//!   object's colour, roughness and metalness as a metallic-roughness material;
//! - a skeleton is a tree of joint nodes below the node of the object that owns
//!   it, in the pose the object is in now;
//! - a mesh with skin weights gets a skin. glTF has no "stays put" influence, so
//!   when a vertex is held by it the skin gets one extra joint that never moves
//!   (a node below the owner of the skeleton);
//! - an object that follows a bone hangs below that bone's node, so it moves with
//!   it;
//! - cameras and lights (KHR_lights_punctual);
//! - the animation of bones and of the placement of objects, baked: one key per
//!   frame at the scene's frame rate, as linear keys. Husk's easing is its own
//!   curve, which glTF cannot hold, and baked keys play the same everywhere.
//!
//! - the picture on a base colour, embedded as a PNG, with its tiling and offset
//!   in KHR_texture_transform (a picture several objects wear is written once).
//!
//! Not exported yet: the other maps, animation of colour, roughness,
//! metalness, lens and light, and the animation of the placement of a mesh that
//! is skinned to a rig (glTF ignores the node transform of a skinned mesh).

use std::collections::HashMap;

use glam::{Mat4, Quat, Vec3};
use serde_json::{json, Value as Json};

use super::light::LightKind;
use super::{ObjectKind, Scene};
use crate::animation::channels::{Channels, Property, Value};
use crate::animation::pose::Pose;
use crate::geometry::mesh::MeshData;
use crate::rig::skinning::VertexWeights;

const FLOAT: u32 = 5126;
const UNSIGNED_INT: u32 = 5125;
const UNSIGNED_SHORT: u32 = 5123;
const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;

/// The most frames one animation may have. At 30 frames a second that is more
/// than eleven minutes.
const MAX_FRAMES: usize = 20_000;

/// What an export made: the file's bytes and a one-line summary of what is in it.
pub struct GlbExport {
    pub bytes: Vec<u8>,
    pub summary: String,
}

/// The binary part of the file and the descriptions of its pieces.
#[derive(Default)]
struct Buffers {
    bin: Vec<u8>,
    views: Vec<Json>,
    accessors: Vec<Json>,
}

impl Buffers {
    /// Adds `bytes` as a buffer view, starting on a multiple of 4 bytes.
    /// Returns its number.
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        self.bin.extend_from_slice(bytes);
        let mut view = json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": bytes.len(),
        });
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        self.views.push(view);
        self.views.len() - 1
    }

    /// Describes `count` values of `kind` ("SCALAR", "VEC3", ...) in `view`.
    /// Returns its number.
    fn accessor(
        &mut self,
        view: usize,
        component_type: u32,
        count: usize,
        kind: &str,
        min: Option<Vec<f32>>,
        max: Option<Vec<f32>>,
    ) -> usize {
        let mut accessor = json!({
            "bufferView": view,
            "componentType": component_type,
            "count": count,
            "type": kind,
        });
        if let (Some(min), Some(max)) = (min, max) {
            accessor["min"] = json!(min);
            accessor["max"] = json!(max);
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }
}

/// One node of the file, before it is written.
struct Node {
    name: String,
    translation: Vec3,
    rotation: Quat,
    scale: Vec3,
    children: Vec<usize>,
    mesh: Option<usize>,
    skin: Option<usize>,
    camera: Option<usize>,
    light: Option<usize>,
}

impl Node {
    fn new(name: &str, translation: Vec3, rotation: Quat, scale: Vec3) -> Node {
        let (translation, rotation, scale) = finite_trs(translation, rotation, scale);
        Node {
            name: name.to_string(),
            translation,
            rotation,
            scale,
            children: Vec::new(),
            mesh: None,
            skin: None,
            camera: None,
            light: None,
        }
    }

    fn to_json(&self) -> Json {
        let mut node = json!({ "name": self.name });
        if self.translation != Vec3::ZERO {
            node["translation"] =
                json!([self.translation.x, self.translation.y, self.translation.z]);
        }
        if self.rotation != Quat::IDENTITY {
            node["rotation"] = json!([
                self.rotation.x,
                self.rotation.y,
                self.rotation.z,
                self.rotation.w
            ]);
        }
        if self.scale != Vec3::ONE {
            node["scale"] = json!([self.scale.x, self.scale.y, self.scale.z]);
        }
        if !self.children.is_empty() {
            node["children"] = json!(self.children);
        }
        if let Some(mesh) = self.mesh {
            node["mesh"] = json!(mesh);
        }
        if let Some(skin) = self.skin {
            node["skin"] = json!(skin);
        }
        if let Some(camera) = self.camera {
            node["camera"] = json!(camera);
        }
        if let Some(light) = self.light {
            node["extensions"] = json!({ "KHR_lights_punctual": { "light": light } });
        }
        node
    }
}

/// A position, rotation and scale with every number made fit to write: a number
/// that is not a number becomes the value that does nothing, and the rotation is
/// made unit length.
fn finite_trs(translation: Vec3, rotation: Quat, scale: Vec3) -> (Vec3, Quat, Vec3) {
    let rotation = if rotation.is_finite() && rotation.length_squared() > 1e-12 {
        rotation.normalize()
    } else {
        Quat::IDENTITY
    };
    (
        if translation.is_finite() {
            translation
        } else {
            Vec3::ZERO
        },
        rotation,
        if scale.is_finite() { scale } else { Vec3::ONE },
    )
}

/// A matrix as a position, rotation and scale (any shear is dropped).
fn trs(matrix: Mat4) -> (Vec3, Quat, Vec3) {
    if !matrix.is_finite() {
        return (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    }
    let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
    finite_trs(translation, rotation, scale)
}

/// Turns the rotations round so that each is on the same side as the one before
/// it (a rotation and its negative are the same turn), so that blending between
/// frames always takes the short way.
fn continuous(values: &mut [Quat]) {
    for index in 1..values.len() {
        if values[index - 1].dot(values[index]) < 0.0 {
            values[index] = -values[index];
        }
    }
}

fn vec3_bytes(values: &[Vec3]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(values.len() * 12);
    for value in values {
        for part in [value.x, value.y, value.z] {
            bytes.extend_from_slice(&part.to_le_bytes());
        }
    }
    bytes
}

fn quat_bytes(values: &[Quat]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(values.len() * 16);
    for value in values {
        for part in [value.x, value.y, value.z, value.w] {
            bytes.extend_from_slice(&part.to_le_bytes());
        }
    }
    bytes
}

/// Where the geometry of one mesh is in the file.
#[derive(Clone, Copy)]
struct Geometry {
    positions: usize,
    normals: Option<usize>,
    uvs: Option<usize>,
    indices: usize,
}

/// Writes a mesh's points, normals and triangles. Normals are left out when
/// they do not match the points.
fn add_geometry(buffers: &mut Buffers, mesh: &MeshData) -> Result<Geometry, String> {
    let vertex_count = mesh.positions.len();
    if mesh
        .indices
        .iter()
        .any(|index| (*index as usize) >= vertex_count)
    {
        return Err(String::from(
            "A mesh has a triangle that points at a missing point",
        ));
    }

    let mut bytes = Vec::with_capacity(vertex_count * 12);
    let mut low = [f32::MAX; 3];
    let mut high = [f32::MIN; 3];
    for point in &mesh.positions {
        for axis in 0..3 {
            if !point[axis].is_finite() {
                return Err(String::from("A mesh has a point that is not a number"));
            }
            low[axis] = low[axis].min(point[axis]);
            high[axis] = high[axis].max(point[axis]);
            bytes.extend_from_slice(&point[axis].to_le_bytes());
        }
    }
    let view = buffers.view(&bytes, Some(ARRAY_BUFFER));
    let positions = buffers.accessor(
        view,
        FLOAT,
        vertex_count,
        "VEC3",
        Some(low.to_vec()),
        Some(high.to_vec()),
    );

    let normals_fit = mesh.normals.len() == vertex_count
        && mesh
            .normals
            .iter()
            .all(|normal| normal.iter().all(|part| part.is_finite()));
    let normals = if normals_fit {
        let mut bytes = Vec::with_capacity(vertex_count * 12);
        for normal in &mesh.normals {
            for part in normal {
                bytes.extend_from_slice(&part.to_le_bytes());
            }
        }
        let view = buffers.view(&bytes, Some(ARRAY_BUFFER));
        Some(buffers.accessor(view, FLOAT, vertex_count, "VEC3", None, None))
    } else {
        None
    };

    // Texture coordinates are left out when they do not match the points.
    let uvs_fit = mesh.uvs.len() == vertex_count
        && mesh
            .uvs
            .iter()
            .all(|uv| uv[0].is_finite() && uv[1].is_finite());
    let uvs = if uvs_fit {
        let mut bytes = Vec::with_capacity(vertex_count * 8);
        for uv in &mesh.uvs {
            for part in uv {
                bytes.extend_from_slice(&part.to_le_bytes());
            }
        }
        let view = buffers.view(&bytes, Some(ARRAY_BUFFER));
        Some(buffers.accessor(view, FLOAT, vertex_count, "VEC2", None, None))
    } else {
        None
    };

    let mut bytes = Vec::with_capacity(mesh.indices.len() * 4);
    for index in &mesh.indices {
        bytes.extend_from_slice(&index.to_le_bytes());
    }
    let view = buffers.view(&bytes, Some(ELEMENT_ARRAY_BUFFER));
    let indices = buffers.accessor(view, UNSIGNED_INT, mesh.indices.len(), "SCALAR", None, None);

    Ok(Geometry {
        uvs,
        positions,
        normals,
        indices,
    })
}

/// A mesh's skin weights made fit for glTF.
struct CleanWeights {
    /// Four joint numbers (u16) per vertex.
    joints: Vec<u8>,
    /// Four weights (f32) per vertex.
    weights: Vec<u8>,
    /// Whether some vertex is held by the "stays put" influence (or by nothing),
    /// so the skin needs a joint that never moves.
    needs_static: bool,
}

/// Brings Husk's weights into glTF's rules: every influence that is not one of
/// the `bone_count` bones (the "stays put" influence, or a stale number) becomes
/// joint number `bone_count`, the extra joint that never moves; the same joint
/// is not listed twice for one vertex; and the weights of a vertex add up to 1.
/// A vertex with no weight at all is held by the extra joint.
fn clean_weights(weights: &[VertexWeights], bone_count: usize) -> CleanWeights {
    let mut joint_bytes = Vec::with_capacity(weights.len() * 8);
    let mut weight_bytes = Vec::with_capacity(weights.len() * 16);
    let mut needs_static = false;
    for vertex in weights {
        let mut joints = [0u16; 4];
        let mut values = [0.0f32; 4];
        let mut used = 0usize;
        let mut total = 0.0f32;
        for slot in 0..4 {
            let weight = vertex.weights[slot];
            if !(weight > 0.0) || !weight.is_finite() {
                continue;
            }
            let joint = vertex.joint_indices[slot] as usize;
            let target = if joint < bone_count {
                joint
            } else {
                needs_static = true;
                bone_count
            };
            total += weight;
            match (0..used).find(|&other| joints[other] == target as u16) {
                Some(existing) => values[existing] += weight,
                None => {
                    joints[used] = target as u16;
                    values[used] = weight;
                    used += 1;
                }
            }
        }
        if total > 1e-6 {
            for value in values.iter_mut() {
                *value /= total;
            }
        } else {
            needs_static = true;
            joints[0] = bone_count as u16;
            values[0] = 1.0;
        }
        for joint in joints {
            joint_bytes.extend_from_slice(&joint.to_le_bytes());
        }
        for value in values {
            weight_bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    CleanWeights {
        joints: joint_bytes,
        weights: weight_bytes,
        needs_static,
    }
}

/// The object that owns the skeleton a mesh is skinned to: the rig it is bound
/// to, or the mesh itself when it has bones of its own. None for a mesh with
/// neither.
fn skin_owner(scene: &Scene, index: usize) -> Option<usize> {
    let object = &scene.objects[index];
    if let Some(rig_id) = object.skin {
        let rig = scene.index_of_id(rig_id)?;
        let rig_object = &scene.objects[rig];
        return if rig_object.kind == ObjectKind::Rig && !rig_object.skeleton.bones.is_empty() {
            Some(rig)
        } else {
            None
        };
    }
    if object.skeleton.bones.is_empty() {
        None
    } else {
        Some(index)
    }
}

/// The animation being built: one shared list of frame times and the channels
/// that follow it.
struct Anim {
    time_accessor: usize,
    samplers: Vec<Json>,
    channels: Vec<Json>,
}

impl Anim {
    fn push(
        &mut self,
        buffers: &mut Buffers,
        node: usize,
        path: &str,
        kind: &str,
        bytes: &[u8],
        count: usize,
    ) {
        let view = buffers.view(bytes, None);
        let output = buffers.accessor(view, FLOAT, count, kind, None, None);
        self.samplers.push(json!({
            "input": self.time_accessor,
            "output": output,
            "interpolation": "LINEAR",
        }));
        self.channels.push(json!({
            "sampler": self.samplers.len() - 1,
            "target": { "node": node, "path": path },
        }));
    }
}

fn vector_at(channels: &Channels, property: Property, time: f32) -> Option<Vec3> {
    match channels.sample(property, time) {
        Some(Value::Vector(vector)) => Some(vector),
        _ => None,
    }
}

fn rotation_at(channels: &Channels, time: f32) -> Option<Quat> {
    match channels.sample(Property::Rotation, time) {
        Some(Value::Rotation(rotation)) => Some(rotation),
        _ => None,
    }
}

/// The first and last moment (seconds) of everything in the scene that is
/// animated, or None when nothing moves over time. A repeat counts as one cycle.
fn animation_range(scene: &Scene, object_node: &[Option<usize>]) -> Option<(f32, f32)> {
    let mut start = f32::MAX;
    let mut end = f32::MIN;
    for (index, object) in scene.objects.iter().enumerate() {
        if object_node[index].is_none() {
            continue;
        }
        let period = object.timeline.effective_period();
        if let (Some(first), Some(last)) =
            (object.timeline.keys.first(), object.timeline.keys.last())
        {
            start = start.min(first.time);
            end = end.max(match period {
                Some(period) => first.time + period,
                None => last.time,
            });
        }
        let times = object.channels.key_times();
        if let (Some(first), Some(last)) = (times.first(), times.last()) {
            start = start.min(*first);
            end = end.max(match period {
                Some(period) => *first + period,
                None => *last,
            });
        }
    }
    if start <= end && end - start > 1e-4 {
        Some((start, end))
    } else {
        None
    }
}

/// Embeds `picture` once (by `key`) and returns how a material points at it.
fn map_info(
    key: [u64; 2],
    picture: &super::texture::ImageData,
    look: &super::material::Material,
    buffers: &mut Buffers,
    images_json: &mut Vec<Json>,
    textures_json: &mut Vec<Json>,
    written: &mut HashMap<[u64; 2], usize>,
) -> Result<Json, String> {
    let index = match written.get(&key) {
        Some(found) => *found,
        None => {
            let png = picture.png_bytes()?;
            let view = buffers.view(&png, None);
            images_json.push(json!({
                "name": picture.name,
                "mimeType": "image/png",
                "bufferView": view,
            }));
            textures_json.push(json!({ "sampler": 0, "source": images_json.len() - 1 }));
            written.insert(key, textures_json.len() - 1);
            textures_json.len() - 1
        }
    };
    let mut info = json!({ "index": index, "texCoord": 0 });
    if look.tiling != [1.0, 1.0] || look.offset != [0.0, 0.0] {
        info["extensions"] = json!({
            "KHR_texture_transform": { "offset": look.offset, "scale": look.tiling }
        });
    }
    Ok(info)
}

/// One picture with roughness in green and metalness in blue, as glTF wants
/// them. A missing one is white, so the factor alone counts.
fn packed_picture(
    rough: Option<&super::texture::ImageData>,
    metal: Option<&super::texture::ImageData>,
) -> Result<super::texture::ImageData, String> {
    let sources = [rough, metal];
    let width = sources.iter().flatten().map(|p| p.width).max().unwrap_or(1);
    let height = sources.iter().flatten().map(|p| p.height).max().unwrap_or(1);
    let read = |picture: Option<&super::texture::ImageData>, x: u32, y: u32, channel: usize| {
        picture.map_or(255, |p| {
            let px = (x as u64 * p.width as u64 / width as u64) as usize;
            let py = (y as u64 * p.height as u64 / height as u64) as usize;
            p.pixels[(py * p.width as usize + px) * 4 + channel]
        })
    };
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(&[255, read(rough, x, y, 1), read(metal, x, y, 2), 255]);
        }
    }
    super::texture::ImageData::from_rgba("roughness_metalness", width, height, pixels)
}

/// Writes the glow and the extra maps of one material. Returns whether a
/// texture transform was used.
fn add_material_maps(
    scene: &Scene,
    look: &super::material::Material,
    has_uvs: bool,
    entry: &mut Json,
    buffers: &mut Buffers,
    images_json: &mut Vec<Json>,
    textures_json: &mut Vec<Json>,
    written: &mut HashMap<[u64; 2], usize>,
) -> Result<bool, String> {
    let peak = look.emissive.iter().copied().fold(0.0_f32, f32::max);
    if peak > 0.0 {
        let scale = peak.max(1.0);
        entry["emissiveFactor"] = json!(look.emissive.map(|c| c / scale));
        if peak > 1.0 {
            entry["extensions"]["KHR_materials_emissive_strength"] =
                json!({ "emissiveStrength": peak });
        }
    }
    if !has_uvs {
        return Ok(false);
    }
    let get = |slot: usize| {
        look.maps[slot].and_then(|id| scene.image(id).map(|picture| (id, picture.clone())))
    };
    let mut any = false;
    for (slot, name) in [(0, "normalTexture"), (3, "occlusionTexture"), (4, "emissiveTexture")] {
        if let Some((id, picture)) = get(slot) {
            let mut info = map_info(
                [id, id], &picture, look, buffers, images_json, textures_json, written,
            )?;
            if slot == 0 {
                info["scale"] = json!(look.normal_strength);
            }
            entry[name] = info;
            any = true;
        }
    }
    let (rough, metal) = (get(1), get(2));
    let finish = match (&rough, &metal) {
        (None, None) => None,
        (Some((a, picture)), Some((b, _))) if a == b => Some(map_info(
            [*a, *a], picture, look, buffers, images_json, textures_json, written,
        )?),
        _ => {
            let packed = packed_picture(
                rough.as_ref().map(|(_, p)| &**p),
                metal.as_ref().map(|(_, p)| &**p),
            )?;
            let key = [
                rough.as_ref().map_or(0, |(id, _)| *id),
                metal.as_ref().map_or(0, |(id, _)| *id),
            ];
            Some(map_info(
                key, &packed, look, buffers, images_json, textures_json, written,
            )?)
        }
    };
    if let Some(info) = finish {
        entry["pbrMetallicRoughness"]["metallicRoughnessTexture"] = info;
        any = true;
    }
    Ok(any && (look.tiling != [1.0, 1.0] || look.offset != [0.0, 0.0]))
}

/// Makes the whole scene into the bytes of a .glb file.
pub fn scene_to_glb(scene: &Scene) -> Result<GlbExport, String> {
    let count = scene.objects.len();

    // The scene with every pose put back to rest. The inverse bind matrices and
    // the places objects hang from a bone are worked out at rest, while the
    // nodes themselves are written in the pose the objects are in now.
    let mut rest = Scene {
        objects: scene.objects.clone(),
        ..Scene::default()
    };
    for object in rest.objects.iter_mut() {
        object.pose = Pose::rest_for(&object.skeleton);
    }
    let rest_world: Vec<Mat4> = (0..count).map(|index| rest.world_matrix(index)).collect();
    let rest_bone_world: Vec<Vec<Mat4>> = scene
        .objects
        .iter()
        .map(|object| object.skeleton.world_bind_matrices())
        .collect();

    // Which objects are written: all but an empty starting object that nothing
    // hangs below.
    let has_children: Vec<bool> = (0..count)
        .map(|index| {
            let id = scene.objects[index].id;
            id != 0
                && scene
                    .objects
                    .iter()
                    .any(|other| other.parent.map(|link| link.parent_id) == Some(id))
        })
        .collect();
    let included: Vec<bool> = (0..count)
        .map(|index| {
            let object = &scene.objects[index];
            let empty = object.kind == ObjectKind::Mesh
                && object.mesh.is_none()
                && object.skeleton.bones.is_empty();
            !empty || has_children[index]
        })
        .collect();

    // One node for every object. A camera or a light keeps no scale: glTF does
    // not allow one there, and Husk's is only the size of its viewport shape.
    let mut nodes: Vec<Node> = Vec::new();
    let mut object_node: Vec<Option<usize>> = vec![None; count];
    for (index, object) in scene.objects.iter().enumerate() {
        if !included[index] {
            continue;
        }
        let scale = match object.kind {
            ObjectKind::Camera(_) | ObjectKind::Light(_) => Vec3::ONE,
            _ => object.transform.scale,
        };
        nodes.push(Node::new(
            &object.name,
            object.transform.translation,
            object.transform.rotation,
            scale,
        ));
        object_node[index] = Some(nodes.len() - 1);
    }
    if nodes.is_empty() {
        return Err(String::from(
            "There is nothing to export: the scene has no mesh, rig, camera or light",
        ));
    }

    // The bones of every object, as joint nodes below its node, in the pose it
    // is in now.
    let mut bone_nodes: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (index, object) in scene.objects.iter().enumerate() {
        let Some(owner_node) = object_node[index] else {
            continue;
        };
        if object.skeleton.bones.is_empty() {
            continue;
        }
        let mut pose = object.pose.clone();
        pose.ensure_covers(&object.skeleton);
        let world = pose.posed_world_matrices(&object.skeleton);
        for (joint, bone) in object.skeleton.bones.iter().enumerate() {
            let local = match bone.parent {
                Some(parent) => world[parent].inverse() * world[joint],
                None => world[joint],
            };
            let (translation, rotation, scale) = trs(local);
            nodes.push(Node::new(&bone.name, translation, rotation, scale));
            let id = nodes.len() - 1;
            match bone.parent {
                Some(parent) => {
                    let parent_node = bone_nodes[index][parent];
                    nodes[parent_node].children.push(id);
                }
                None => nodes[owner_node].children.push(id),
            }
            bone_nodes[index].push(id);
        }
    }

    // How objects hang below each other. An object below another keeps the
    // parent link's correction (the parent inverse) in a node of its own, so the
    // object's own node holds only what the object animates. An object that
    // follows a bone hangs below that bone's node, with the bone's rest pose
    // taken out of the correction.
    let mut roots: Vec<usize> = Vec::new();
    for index in 0..count {
        let Some(node) = object_node[index] else {
            continue;
        };
        let object = &scene.objects[index];
        let attach = object.parent.and_then(|link| {
            let parent_index = scene.index_of_id(link.parent_id)?;
            let parent_node = object_node[parent_index]?;
            Some((parent_index, parent_node, link))
        });
        let Some((parent_index, parent_node, link)) = attach else {
            roots.push(node);
            continue;
        };
        let bone = link.bone.and_then(|bone| {
            bone_nodes[parent_index]
                .get(bone)
                .copied()
                .map(|bone_node| (bone, bone_node))
        });
        let (holder, correction) = match bone {
            Some((bone, bone_node)) => (
                bone_node,
                rest_bone_world[parent_index][bone].inverse() * link.inverse,
            ),
            None => (parent_node, link.inverse),
        };
        if correction.abs_diff_eq(Mat4::IDENTITY, 1e-5) {
            nodes[holder].children.push(node);
        } else {
            let (translation, rotation, scale) = trs(correction);
            nodes.push(Node::new(
                &format!("{} (parent link)", object.name),
                translation,
                rotation,
                scale,
            ));
            let wrapper = nodes.len() - 1;
            nodes[holder].children.push(wrapper);
            nodes[wrapper].children.push(node);
        }
    }

    // Meshes, materials, skins, cameras and lights.
    let mut buffers = Buffers::default();
    let mut meshes: Vec<Json> = Vec::new();
    let mut skins: Vec<Json> = Vec::new();
    let mut materials: Vec<Json> = Vec::new();
    let mut images_json: Vec<Json> = Vec::new();
    let mut textures_json: Vec<Json> = Vec::new();
    let mut texture_of_image: HashMap<u64, usize> = HashMap::new();
    let mut uses_texture_transform = false;
    let mut maps_written: HashMap<[u64; 2], usize> = HashMap::new();
    let mut cameras: Vec<Json> = Vec::new();
    let mut lights: Vec<Json> = Vec::new();
    let mut geometry: HashMap<usize, Geometry> = HashMap::new();
    let aspect = scene.output.aspect();

    for (index, object) in scene.objects.iter().enumerate() {
        let Some(node) = object_node[index] else {
            continue;
        };
        match object.kind {
            ObjectKind::Camera(lens) => {
                cameras.push(json!({
                    "name": object.name,
                    "type": "perspective",
                    "perspective": {
                        "yfov": lens.fov_degrees.to_radians(),
                        "aspectRatio": aspect,
                        "znear": 0.1,
                        "zfar": 100.0,
                    },
                }));
                nodes[node].camera = Some(cameras.len() - 1);
            }
            ObjectKind::Light(light) => {
                lights.push(json!({
                    "name": object.name,
                    "type": match light.kind {
                        LightKind::Sun => "directional",
                        LightKind::Point => "point",
                    },
                    "color": light.color,
                    "intensity": light.intensity,
                }));
                nodes[node].light = Some(lights.len() - 1);
            }
            ObjectKind::Rig => {}
            ObjectKind::Mesh => {
                let Some(mesh) = object.mesh.as_ref() else {
                    continue;
                };
                if mesh.positions.is_empty() || mesh.indices.len() < 3 {
                    continue;
                }
                let key = std::sync::Arc::as_ptr(mesh) as usize;
                let geo = match geometry.get(&key) {
                    Some(found) => *found,
                    None => {
                        let made = add_geometry(&mut buffers, mesh)
                            .map_err(|reason| format!("'{}': {reason}", object.name))?;
                        geometry.insert(key, made);
                        made
                    }
                };
                let mut attributes = json!({ "POSITION": geo.positions });
                if let Some(normals) = geo.normals {
                    attributes["NORMAL"] = json!(normals);
                }
                if let Some(uvs) = geo.uvs {
                    attributes["TEXCOORD_0"] = json!(uvs);
                }

                // The skin. glTF skins in world space and ignores the transform
                // of a skinned mesh's own node, so each joint's inverse bind
                // matrix is the inverse of the joint's place at rest times the
                // mesh's own place at rest.
                let mut skin_index: Option<usize> = None;
                if let (Some(owner), Some(weights)) = (skin_owner(scene, index), object.weights.as_ref())
                {
                    if weights.len() == mesh.positions.len() {
                        let owner_node = object_node[owner]
                            .ok_or_else(|| String::from("A skin's rig is not in the file"))?;
                        let bone_count = scene.objects[owner].skeleton.bones.len();
                        let cleaned = clean_weights(weights, bone_count);

                        let mut joint_nodes = bone_nodes[owner].clone();
                        let mut matrices: Vec<Mat4> = Vec::with_capacity(bone_count + 1);
                        for joint in 0..bone_count {
                            let joint_world = rest_world[owner] * rest_bone_world[owner][joint];
                            matrices.push(joint_world.inverse() * rest_world[index]);
                        }
                        if cleaned.needs_static {
                            let local = rest_world[owner].inverse() * rest_world[index];
                            let (translation, rotation, scale) = trs(local);
                            nodes.push(Node::new(
                                &format!("{} (stays put)", object.name),
                                translation,
                                rotation,
                                scale,
                            ));
                            let id = nodes.len() - 1;
                            nodes[owner_node].children.push(id);
                            joint_nodes.push(id);
                            matrices.push(Mat4::IDENTITY);
                        }

                        let mut matrix_bytes = Vec::with_capacity(matrices.len() * 64);
                        for matrix in &matrices {
                            for part in matrix.to_cols_array() {
                                if !part.is_finite() {
                                    return Err(format!(
                                        "'{}': the skin cannot be exported because of a number that is not a number",
                                        object.name
                                    ));
                                }
                                matrix_bytes.extend_from_slice(&part.to_le_bytes());
                            }
                        }
                        let view = buffers.view(&matrix_bytes, None);
                        let matrix_accessor =
                            buffers.accessor(view, FLOAT, matrices.len(), "MAT4", None, None);

                        let view = buffers.view(&cleaned.joints, Some(ARRAY_BUFFER));
                        let joints_accessor = buffers.accessor(
                            view,
                            UNSIGNED_SHORT,
                            weights.len(),
                            "VEC4",
                            None,
                            None,
                        );
                        let view = buffers.view(&cleaned.weights, Some(ARRAY_BUFFER));
                        let weights_accessor =
                            buffers.accessor(view, FLOAT, weights.len(), "VEC4", None, None);
                        attributes["JOINTS_0"] = json!(joints_accessor);
                        attributes["WEIGHTS_0"] = json!(weights_accessor);

                        skins.push(json!({
                            "name": object.name,
                            "joints": joint_nodes,
                            "inverseBindMatrices": matrix_accessor,
                        }));
                        skin_index = Some(skins.len() - 1);
                    }
                }

                let material = object.material.clamped();
                materials.push(json!({
                    "name": object.name,
                    "pbrMetallicRoughness": {
                        "baseColorFactor": [
                            super::texture::srgb_to_linear(material.base_color[0]),
                            super::texture::srgb_to_linear(material.base_color[1]),
                            super::texture::srgb_to_linear(material.base_color[2]),
                            1.0
                        ],
                        "metallicFactor": material.metalness,
                        "roughnessFactor": material.roughness,
                    },
                    "doubleSided": true,
                }));
                // The picture on the base colour, when the mesh has texture coordinates to
                // show it with and the scene holds the picture. A picture that several
                // objects wear is written once.
                if let (Some(image_id), true) = (material.image, geo.uvs.is_some()) {
                    if let Some(image) = scene.image(image_id) {
                        let texture_index = match texture_of_image.get(&image_id) {
                            Some(found) => *found,
                            None => {
                                let png = image
                                    .png_bytes()
                                    .map_err(|reason| format!("'{}': {reason}", object.name))?;
                                let view = buffers.view(&png, None);
                                images_json.push(json!({
                                    "name": image.name,
                                    "mimeType": "image/png",
                                    "bufferView": view,
                                }));
                                textures_json.push(json!({
                                    "sampler": 0,
                                    "source": images_json.len() - 1,
                                }));
                                texture_of_image.insert(image_id, textures_json.len() - 1);
                                textures_json.len() - 1
                            }
                        };
                        let mut info = json!({ "index": texture_index, "texCoord": 0 });
                        if material.tiling != [1.0, 1.0] || material.offset != [0.0, 0.0] {
                            info["extensions"] = json!({
                                "KHR_texture_transform": {
                                    "offset": material.offset,
                                    "scale": material.tiling,
                                }
                            });
                            uses_texture_transform = true;
                        }
                        let last = materials.len() - 1;
                        materials[last]["pbrMetallicRoughness"]["baseColorTexture"] = info;
                    }
                }
                let last = materials.len() - 1;
                if add_material_maps(
                    scene,
                    &material,
                    geo.uvs.is_some(),
                    &mut materials[last],
                    &mut buffers,
                    &mut images_json,
                    &mut textures_json,
                    &mut maps_written,
                )? {
                    uses_texture_transform = true;
                }
                meshes.push(json!({
                    "name": object.name,
                    "primitives": [{
                        "attributes": attributes,
                        "indices": geo.indices,
                        "material": materials.len() - 1,
                        "mode": 4,
                    }],
                }));
                nodes[node].mesh = Some(meshes.len() - 1);
                nodes[node].skin = skin_index;
            }
        }
    }

    // The animation, baked at the scene's frame rate.
    let mut animation: Option<Json> = None;
    let mut frames_written = 0usize;
    if let Some((start, end)) = animation_range(scene, &object_node) {
        let fps = scene.output.fps.clamp(1, 120) as f32;
        let duration = end - start;
        let frames = (duration * fps).ceil() as usize + 1;
        if frames > MAX_FRAMES {
            return Err(format!(
                "The animation is {frames} frames long, over the limit of {MAX_FRAMES}: lower the frame rate in Output, or make the animation shorter"
            ));
        }
        let times: Vec<f32> = (0..frames)
            .map(|frame| (frame as f32 / fps).min(duration))
            .collect();
        let time_bytes: Vec<u8> = times.iter().flat_map(|time| time.to_le_bytes()).collect();
        let view = buffers.view(&time_bytes, None);
        let time_accessor = buffers.accessor(
            view,
            FLOAT,
            frames,
            "SCALAR",
            Some(vec![0.0]),
            Some(vec![duration]),
        );
        let mut anim = Anim {
            time_accessor,
            samplers: Vec::new(),
            channels: Vec::new(),
        };

        for (index, object) in scene.objects.iter().enumerate() {
            let Some(node) = object_node[index] else {
                continue;
            };

            // The bones: the pose at every frame, with the offset of the
            // character on the root joints.
            if !object.timeline.keys.is_empty() && !object.skeleton.bones.is_empty() {
                let bone_count = object.skeleton.bones.len();
                let mut rotations: Vec<Vec<Quat>> = vec![Vec::new(); bone_count];
                let mut translations: Vec<Vec<Vec3>> = vec![Vec::new(); bone_count];
                for frame in 0..frames {
                    let time = start + times[frame];
                    let mut pose = Pose::rest_for(&object.skeleton);
                    if let Some(sampled) = object.timeline.sample(time, bone_count) {
                        pose.rotations = sampled;
                    }
                    pose.root_offset = object
                        .timeline
                        .sample_offset(time)
                        .unwrap_or(Vec3::ZERO);
                    let world = pose.posed_world_matrices(&object.skeleton);
                    for (joint, bone) in object.skeleton.bones.iter().enumerate() {
                        let local = match bone.parent {
                            Some(parent) => world[parent].inverse() * world[joint],
                            None => world[joint],
                        };
                        let (translation, rotation, _) = trs(local);
                        rotations[joint].push(rotation);
                        if bone.parent.is_none() {
                            translations[joint].push(translation);
                        }
                    }
                }
                for joint in 0..bone_count {
                    continuous(&mut rotations[joint]);
                    anim.push(
                        &mut buffers,
                        bone_nodes[index][joint],
                        "rotation",
                        "VEC4",
                        &quat_bytes(&rotations[joint]),
                        frames,
                    );
                    if !translations[joint].is_empty() {
                        anim.push(
                            &mut buffers,
                            bone_nodes[index][joint],
                            "translation",
                            "VEC3",
                            &vec3_bytes(&translations[joint]),
                            frames,
                        );
                    }
                }
            }

            // The placement of the object itself.
            let mut channels = object.channels.clone();
            channels.loop_period = object.timeline.effective_period();
            if channels.is_empty() {
                continue;
            }
            let keeps_scale = !matches!(object.kind, ObjectKind::Camera(_) | ObjectKind::Light(_));
            let animated = |property: Property| {
                channels
                    .channels
                    .iter()
                    .any(|channel| channel.property == property)
            };
            if animated(Property::Position) {
                let values: Vec<Vec3> = (0..frames)
                    .map(|frame| {
                        vector_at(&channels, Property::Position, start + times[frame])
                            .unwrap_or(object.transform.translation)
                    })
                    .collect();
                anim.push(
                    &mut buffers,
                    node,
                    "translation",
                    "VEC3",
                    &vec3_bytes(&values),
                    frames,
                );
            }
            if animated(Property::Rotation) {
                let mut values: Vec<Quat> = (0..frames)
                    .map(|frame| {
                        rotation_at(&channels, start + times[frame])
                            .unwrap_or(object.transform.rotation)
                    })
                    .collect();
                continuous(&mut values);
                anim.push(
                    &mut buffers,
                    node,
                    "rotation",
                    "VEC4",
                    &quat_bytes(&values),
                    frames,
                );
            }
            if keeps_scale && animated(Property::Scale) {
                let values: Vec<Vec3> = (0..frames)
                    .map(|frame| {
                        vector_at(&channels, Property::Scale, start + times[frame])
                            .unwrap_or(object.transform.scale)
                    })
                    .collect();
                anim.push(
                    &mut buffers,
                    node,
                    "scale",
                    "VEC3",
                    &vec3_bytes(&values),
                    frames,
                );
            }
        }

        if !anim.channels.is_empty() {
            frames_written = frames;
            animation = Some(json!({
                "name": "Husk animation",
                "samplers": anim.samplers,
                "channels": anim.channels,
            }));
        }
    }

    // The file's description.
    let node_json: Vec<Json> = nodes.iter().map(Node::to_json).collect();
    let mut root = json!({
        "asset": { "version": "2.0", "generator": "Husk" },
        "scene": 0,
        "scenes": [{ "nodes": roots }],
        "nodes": node_json,
    });
    if !meshes.is_empty() {
        root["meshes"] = json!(meshes);
    }
    if !materials.is_empty() {
        root["materials"] = json!(materials);
    }
    if !skins.is_empty() {
        root["skins"] = json!(skins);
    }
    if !cameras.is_empty() {
        root["cameras"] = json!(cameras);
    }
    if let Some(animation) = animation {
        root["animations"] = json!([animation]);
    }
    if !lights.is_empty() {
        root["extensionsUsed"] = json!(["KHR_lights_punctual"]);
        root["extensions"] = json!({ "KHR_lights_punctual": { "lights": lights } });
    }
    if !images_json.is_empty() {
        root["images"] = json!(images_json);
        root["textures"] = json!(textures_json);
        // Repeat past the edges and blend between the smaller copies, as Husk draws.
        root["samplers"] = json!([{
            "magFilter": 9729,
            "minFilter": 9987,
            "wrapS": 10497,
            "wrapT": 10497,
        }]);
    }
    if uses_texture_transform {
        match root.get_mut("extensionsUsed").and_then(|list| list.as_array_mut()) {
            Some(list) => list.push(json!("KHR_texture_transform")),
            None => root["extensionsUsed"] = json!(["KHR_texture_transform"]),
        }
    }
    if materials
        .iter()
        .any(|entry| entry["extensions"].get("KHR_materials_emissive_strength").is_some())
    {
        match root.get_mut("extensionsUsed").and_then(|list| list.as_array_mut()) {
            Some(list) => list.push(json!("KHR_materials_emissive_strength")),
            None => root["extensionsUsed"] = json!(["KHR_materials_emissive_strength"]),
        }
    }
    if !buffers.bin.is_empty() {
        while buffers.bin.len() % 4 != 0 {
            buffers.bin.push(0);
        }
        root["buffers"] = json!([{ "byteLength": buffers.bin.len() }]);
        root["bufferViews"] = json!(buffers.views);
        root["accessors"] = json!(buffers.accessors);
    }

    let summary = format!(
        "{} nodes, {} meshes, {} skins, {} animation frames",
        nodes.len(),
        meshes.len(),
        skins.len(),
        frames_written
    );
    Ok(GlbExport {
        bytes: glb(&root, &buffers.bin)?,
        summary,
    })
}

/// Packs the description and the binary data into the GLB container: a header,
/// a JSON chunk (padded with spaces) and a binary chunk (padded with zeros).
fn glb(description: &Json, bin: &[u8]) -> Result<Vec<u8>, String> {
    let mut json_bytes = serde_json::to_vec(description)
        .map_err(|e| format!("Could not encode the glTF description: {e}"))?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let mut bin_bytes = bin.to_vec();
    while bin_bytes.len() % 4 != 0 {
        bin_bytes.push(0);
    }
    let bin_part = if bin_bytes.is_empty() {
        0
    } else {
        8 + bin_bytes.len()
    };
    let total = 12 + 8 + json_bytes.len() + bin_part;
    let total = u32::try_from(total)
        .map_err(|_| String::from("The scene is too big for one .glb file (4 GB)"))?;

    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    if !bin_bytes.is_empty() {
        out.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin_bytes);
    }
    Ok(out)
}

/// Exports the scene to `path` as a .glb file. Returns a short summary, or the
/// reason it could not be written.
pub fn write_glb(path: &str, scene: &Scene) -> Result<String, String> {
    let exported = scene_to_glb(scene)?;
    // Written beside the real file first and then moved into place, so a crash
    // while exporting never destroys a file that was there.
    let temporary = format!("{path}.saving");
    std::fs::write(&temporary, &exported.bytes)
        .map_err(|e| format!("Could not write {path}: {e}"))?;
    std::fs::rename(&temporary, path).map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        format!("Could not write {path}: {e}")
    })?;
    Ok(format!("Exported {} to {path}", exported.summary))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::geodesic::STATIC_INFLUENCE_INDEX;
    use crate::scene::{camera, light, Object};

    fn box_mesh(low: Vec3, high: Vec3) -> std::sync::Arc<MeshData> {
        let mut mesh = MeshData::default();
        mesh.positions = vec![
            [low.x, low.y, low.z],
            [high.x, low.y, low.z],
            [high.x, high.y, low.z],
            [low.x, high.y, low.z],
            [low.x, low.y, high.z],
            [high.x, low.y, high.z],
            [high.x, high.y, high.z],
            [low.x, high.y, high.z],
        ];
        mesh.normals = vec![[0.0, 0.0, 1.0]; 8];
        mesh.indices = vec![
            0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 3, 2, 6, 3, 6, 7, 0, 3, 7, 0,
            7, 4, 1, 2, 6, 1, 6, 5,
        ];
        std::sync::Arc::new(mesh)
    }

    /// Object 0 is the empty starting object, object 1 a rig with a two-bone arm
    /// (a root at the origin and "arm" a unit along +X), and object 2 a thin bar
    /// along X from 0 to 2.
    fn rig_and_bar() -> Scene {
        let mut scene = Scene::default();
        scene.push_object(Object::default());
        let mut rig = Object {
            kind: ObjectKind::Rig,
            name: String::from("Rig"),
            ..Object::default()
        };
        let root = rig.skeleton.add_bone("root", None, Vec3::ZERO);
        rig.skeleton
            .add_bone("arm", Some(root), Vec3::new(1.0, 0.0, 0.0));
        rig.pose = Pose::rest_for(&rig.skeleton);
        scene.push_object(rig);
        scene.push_object(Object {
            name: String::from("Bar"),
            mesh: Some(box_mesh(
                Vec3::new(0.0, -0.05, -0.05),
                Vec3::new(2.0, 0.05, 0.05),
            )),
            ..Object::default()
        });
        scene.active_object = 2;
        scene
    }

    fn parse(bytes: &[u8]) -> (Json, Vec<u8>) {
        assert_eq!(&bytes[0..4], b"glTF");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 2);
        assert_eq!(
            u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize,
            bytes.len()
        );
        let json_length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        assert_eq!(&bytes[16..20], b"JSON");
        let json: Json = serde_json::from_slice(&bytes[20..20 + json_length]).unwrap();
        let rest = &bytes[20 + json_length..];
        let bin = if rest.is_empty() {
            Vec::new()
        } else {
            let length = u32::from_le_bytes(rest[0..4].try_into().unwrap()) as usize;
            assert_eq!(&rest[4..8], b"BIN\0");
            rest[8..8 + length].to_vec()
        };
        (json, bin)
    }

    fn components(kind: &str) -> usize {
        match kind {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            other => panic!("unknown accessor type {other}"),
        }
    }

    fn view_offset(json: &Json, accessor: usize) -> usize {
        let view = json["accessors"][accessor]["bufferView"].as_u64().unwrap() as usize;
        json["bufferViews"][view]["byteOffset"].as_u64().unwrap() as usize
    }

    fn read_f32(json: &Json, bin: &[u8], accessor: usize) -> Vec<f32> {
        let description = &json["accessors"][accessor];
        assert_eq!(description["componentType"], 5126);
        let per = components(description["type"].as_str().unwrap());
        let count = description["count"].as_u64().unwrap() as usize;
        let offset = view_offset(json, accessor);
        (0..count * per)
            .map(|i| f32::from_le_bytes(bin[offset + i * 4..offset + i * 4 + 4].try_into().unwrap()))
            .collect()
    }

    fn read_u16(json: &Json, bin: &[u8], accessor: usize) -> Vec<u16> {
        let description = &json["accessors"][accessor];
        assert_eq!(description["componentType"], 5123);
        let per = components(description["type"].as_str().unwrap());
        let count = description["count"].as_u64().unwrap() as usize;
        let offset = view_offset(json, accessor);
        (0..count * per)
            .map(|i| u16::from_le_bytes(bin[offset + i * 2..offset + i * 2 + 2].try_into().unwrap()))
            .collect()
    }

    fn number(value: &Json, index: usize) -> f32 {
        value[index].as_f64().unwrap() as f32
    }

    fn node_local(json: &Json, index: usize) -> Mat4 {
        let node = &json["nodes"][index];
        let translation = node
            .get("translation")
            .map(|v| Vec3::new(number(v, 0), number(v, 1), number(v, 2)))
            .unwrap_or(Vec3::ZERO);
        let rotation = node
            .get("rotation")
            .map(|v| Quat::from_xyzw(number(v, 0), number(v, 1), number(v, 2), number(v, 3)))
            .unwrap_or(Quat::IDENTITY);
        let scale = node
            .get("scale")
            .map(|v| Vec3::new(number(v, 0), number(v, 1), number(v, 2)))
            .unwrap_or(Vec3::ONE);
        Mat4::from_scale_rotation_translation(scale, rotation, translation)
    }

    fn parent_of(json: &Json, index: usize) -> Option<usize> {
        json["nodes"].as_array().unwrap().iter().position(|node| {
            node.get("children").map_or(false, |children| {
                children
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|child| child.as_u64() == Some(index as u64))
            })
        })
    }

    fn node_world(json: &Json, index: usize) -> Mat4 {
        match parent_of(json, index) {
            Some(parent) => node_world(json, parent) * node_local(json, index),
            None => node_local(json, index),
        }
    }

    fn node_named(json: &Json, name: &str) -> usize {
        json["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .position(|node| node["name"] == name)
            .unwrap_or_else(|| panic!("no node called {name}"))
    }

    fn mesh_node(json: &Json) -> usize {
        json["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .position(|node| node.get("mesh").is_some())
            .expect("a node with a mesh")
    }

    /// Where a glTF viewer puts vertex `vertex` of a mesh node: the skin formula
    /// of the glTF specification, or the node's own place for a mesh with no skin.
    fn gltf_vertex(json: &Json, bin: &[u8], node: usize, vertex: usize) -> Vec3 {
        let description = &json["nodes"][node];
        let mesh = &json["meshes"][description["mesh"].as_u64().unwrap() as usize];
        let attributes = &mesh["primitives"][0]["attributes"];
        let positions = read_f32(json, bin, attributes["POSITION"].as_u64().unwrap() as usize);
        let point = Vec3::new(
            positions[vertex * 3],
            positions[vertex * 3 + 1],
            positions[vertex * 3 + 2],
        );
        let Some(skin) = description.get("skin") else {
            return node_world(json, node).transform_point3(point);
        };
        let skin = &json["skins"][skin.as_u64().unwrap() as usize];
        let joints = read_u16(json, bin, attributes["JOINTS_0"].as_u64().unwrap() as usize);
        let weights = read_f32(json, bin, attributes["WEIGHTS_0"].as_u64().unwrap() as usize);
        let matrices = read_f32(
            json,
            bin,
            skin["inverseBindMatrices"].as_u64().unwrap() as usize,
        );
        let joint_nodes: Vec<usize> = skin["joints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|joint| joint.as_u64().unwrap() as usize)
            .collect();
        let mut result = Vec3::ZERO;
        for slot in 0..4 {
            let weight = weights[vertex * 4 + slot];
            if weight <= 0.0 {
                continue;
            }
            let joint = joints[vertex * 4 + slot] as usize;
            let inverse_bind = Mat4::from_cols_slice(&matrices[joint * 16..joint * 16 + 16]);
            let moved = node_world(json, joint_nodes[joint]) * inverse_bind;
            result += moved.transform_point3(point) * weight;
        }
        result
    }

    /// Where Husk draws vertex `vertex` of the mesh at `index`: its skinning
    /// matrices (the rig's pose for a bound part), then its place in the scene.
    fn husk_vertex(scene: &Scene, index: usize, vertex: usize) -> Vec3 {
        let object = &scene.objects[index];
        let matrices = scene
            .skin_matrices_for(index)
            .unwrap_or_else(|| object.pose.skinning_matrices(&object.skeleton));
        let rest = Vec3::from(object.mesh.as_ref().unwrap().positions[vertex]);
        let weights = &object.weights.as_ref().unwrap()[vertex];
        let mut result = Vec3::ZERO;
        for slot in 0..4 {
            let joint = weights.joint_indices[slot] as usize;
            let moved = match matrices.get(joint) {
                Some(matrix) => matrix.transform_point3(rest),
                None => rest,
            };
            result += moved * weights.weights[slot];
        }
        scene.world_matrix(index).transform_point3(result)
    }

    #[test]
    fn a_part_bound_to_a_moved_and_posed_rig_lands_where_husk_draws_it() {
        let mut scene = rig_and_bar();
        scene.objects[1].transform.translation = Vec3::new(5.0, 2.0, 0.0);
        scene.objects[1].transform.rotation = Quat::from_rotation_z(0.7);
        scene.objects[2].transform.translation = Vec3::new(5.0, 2.0, 0.0);
        scene.bind_to_rig(2, 1).expect("the bar can be bound");

        for bend in [0.0f32, 90.0] {
            assert!(scene.objects[1]
                .pose
                .set_rotation(1, Quat::from_rotation_z(bend.to_radians())));
            let exported = scene_to_glb(&scene).expect("the scene exports");
            let (json, bin) = parse(&exported.bytes);
            let node = mesh_node(&json);
            for vertex in 0..8 {
                let got = gltf_vertex(&json, &bin, node, vertex);
                let want = husk_vertex(&scene, 2, vertex);
                assert!(
                    (got - want).length() < 1e-3,
                    "bend {bend}, vertex {vertex}: glTF puts it at {got:?}, Husk at {want:?}"
                );
            }
        }
    }

    #[test]
    fn a_mesh_with_bones_of_its_own_including_a_vertex_that_stays_put_lands_where_husk_draws_it() {
        let mut scene = Scene::default();
        let mut object = Object {
            name: String::from("Arm"),
            mesh: Some(box_mesh(
                Vec3::new(0.0, -0.05, -0.05),
                Vec3::new(2.0, 0.05, 0.05),
            )),
            ..Object::default()
        };
        let root = object.skeleton.add_bone("root", None, Vec3::ZERO);
        object
            .skeleton
            .add_bone("arm", Some(root), Vec3::new(1.0, 0.0, 0.0));
        object.pose = Pose::rest_for(&object.skeleton);
        object.transform.translation = Vec3::new(1.0, 2.0, 0.0);
        object.transform.rotation = Quat::from_rotation_y(0.4);
        let on = |joint: u32| VertexWeights {
            joint_indices: [joint, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        };
        object.weights = Some(vec![
            on(STATIC_INFLUENCE_INDEX),
            on(1),
            on(1),
            on(0),
            on(0),
            on(1),
            on(1),
            on(0),
        ]);
        scene.push_object(object);

        assert!(scene.objects[0]
            .pose
            .set_rotation(1, Quat::from_rotation_z(1.1)));
        let exported = scene_to_glb(&scene).expect("the scene exports");
        let (json, bin) = parse(&exported.bytes);
        // The joints are the two bones and the one that stays put.
        assert_eq!(json["skins"][0]["joints"].as_array().unwrap().len(), 3);
        let node = mesh_node(&json);
        for vertex in 0..8 {
            let got = gltf_vertex(&json, &bin, node, vertex);
            let want = husk_vertex(&scene, 0, vertex);
            assert!(
                (got - want).length() < 1e-3,
                "vertex {vertex}: glTF puts it at {got:?}, Husk at {want:?}"
            );
        }
    }

    #[test]
    fn the_keys_of_a_rig_are_baked_one_per_frame_at_the_scene_frame_rate() {
        let mut scene = rig_and_bar();
        scene.bind_to_rig(2, 1).unwrap();
        let quarter = Quat::from_rotation_z(90f32.to_radians());
        scene.objects[1]
            .timeline
            .set_key(0.0, vec![Quat::IDENTITY, Quat::IDENTITY]);
        scene.objects[1]
            .timeline
            .set_key(1.0, vec![Quat::IDENTITY, quarter]);

        let exported = scene_to_glb(&scene).expect("the scene exports");
        let (json, bin) = parse(&exported.bytes);
        let animation = &json["animations"][0];
        let channels = animation["channels"].as_array().unwrap();
        // A rotation for each of the two bones, and a move for the root.
        assert_eq!(channels.len(), 3);

        let arm = node_named(&json, "arm");
        let channel = channels
            .iter()
            .find(|channel| {
                channel["target"]["node"].as_u64() == Some(arm as u64)
                    && channel["target"]["path"] == "rotation"
            })
            .expect("a rotation channel for the arm");
        let sampler = &animation["samplers"][channel["sampler"].as_u64().unwrap() as usize];
        assert_eq!(sampler["interpolation"], "LINEAR");

        // One second at 30 frames a second: 31 keys, from 0 to 1 second.
        let times = read_f32(&json, &bin, sampler["input"].as_u64().unwrap() as usize);
        assert_eq!(times.len(), 31);
        assert!(times[0].abs() < 1e-6 && (times[30] - 1.0).abs() < 1e-6);
        assert!(times.windows(2).all(|pair| pair[1] > pair[0]));

        let values = read_f32(&json, &bin, sampler["output"].as_u64().unwrap() as usize);
        let at = |frame: usize| {
            Quat::from_xyzw(
                values[frame * 4],
                values[frame * 4 + 1],
                values[frame * 4 + 2],
                values[frame * 4 + 3],
            )
        };
        assert!(at(0).dot(Quat::IDENTITY).abs() > 0.9999);
        assert!(at(30).dot(quarter).abs() > 0.9999);
    }

    #[test]
    fn a_camera_and_a_light_are_written_without_a_scale() {
        let mut scene = Scene::default();
        let mut cam = Object {
            name: String::from("Cam"),
            kind: ObjectKind::Camera(camera::Camera { fov_degrees: 50.0 }),
            ..Object::default()
        };
        cam.transform.scale = Vec3::splat(0.3);
        cam.transform.translation = Vec3::new(0.0, 1.0, 5.0);
        scene.push_object(cam);
        scene.push_object(Object {
            name: String::from("Sun"),
            kind: ObjectKind::Light(light::Light::sun()),
            ..Object::default()
        });

        let exported = scene_to_glb(&scene).expect("the scene exports");
        let (json, _) = parse(&exported.bytes);
        let yfov = json["cameras"][0]["perspective"]["yfov"].as_f64().unwrap() as f32;
        assert!((yfov - 50f32.to_radians()).abs() < 1e-5);
        assert!(json["cameras"][0]["perspective"]["aspectRatio"].as_f64().unwrap() > 0.0);

        let cam_node = node_named(&json, "Cam");
        assert_eq!(json["nodes"][cam_node]["camera"], 0);
        assert!(json["nodes"][cam_node]["scale"].is_null());

        assert_eq!(json["extensionsUsed"][0], "KHR_lights_punctual");
        let lamp = &json["extensions"]["KHR_lights_punctual"]["lights"][0];
        assert_eq!(lamp["type"], "directional");
        let sun_node = node_named(&json, "Sun");
        assert_eq!(
            json["nodes"][sun_node]["extensions"]["KHR_lights_punctual"]["light"],
            0
        );
    }

    #[test]
    
        fn a_standard_gltf_reader_accepts_the_file() {
        let mut scene = rig_and_bar();
        scene.bind_to_rig(2, 1).unwrap();
        scene.objects[1]
            .timeline
            .set_key(0.0, vec![Quat::IDENTITY, Quat::IDENTITY]);
        scene.objects[1].timeline.set_key(
            0.5,
            vec![Quat::IDENTITY, Quat::from_rotation_z(1.0)],
        );
        let exported = scene_to_glb(&scene).expect("the scene exports");
        let (document, buffers, _) =
            gltf::import_slice(&exported.bytes).expect("the glTF crate reads the file");
        assert_eq!(document.skins().count(), 1);
        assert_eq!(document.animations().count(), 1);
        assert_eq!(document.meshes().count(), 1);
        assert!(!buffers.is_empty());
    }

    #[test]
    fn a_picture_on_the_base_colour_is_embedded_once_with_its_tiling_and_reads_back() {
        let scene = textured_scene();
        let exported = scene_to_glb(&scene).expect("the scene exports");
        let (json, bin) = parse(&exported.bytes);
        // Two objects wear one picture: it is written once.
        assert_eq!(json["images"].as_array().unwrap().len(), 1);
        assert_eq!(json["textures"].as_array().unwrap().len(), 1);
        assert_eq!(json["samplers"][0]["wrapS"], 10497);
        assert_eq!(json["materials"].as_array().unwrap().len(), 2);
        for material in json["materials"].as_array().unwrap() {
            let info = &material["pbrMetallicRoughness"]["baseColorTexture"];
            assert_eq!(info["index"], 0);
            assert_eq!(info["texCoord"], 0);
            let transform = &info["extensions"]["KHR_texture_transform"];
            assert_eq!(transform["scale"], json!([2.0, 3.0]));
            assert_eq!(transform["offset"], json!([0.25, 0.5]));
        }
        assert!(json["extensionsUsed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| *name == "KHR_texture_transform"));

        // The bytes of the picture are a PNG that reads back to the same pixels.
        let view = &json["bufferViews"][json["images"][0]["bufferView"].as_u64().unwrap() as usize];
        let start = view["byteOffset"].as_u64().unwrap() as usize;
        let length = view["byteLength"].as_u64().unwrap() as usize;
        let (back, _) =
            crate::scene::texture::decode_image(&bin[start..start + length], "x").unwrap();
        assert_eq!(back.pixels, scene.images[0].1.pixels);

        // A standard glTF reader accepts the file and finds the texture.
        let (document, _, images) =
            gltf::import_slice(&exported.bytes).expect("the glTF crate reads the file");
        assert_eq!(images.len(), 1);
        assert_eq!((images[0].width, images[0].height), (2, 2));
        let info = document
            .materials()
            .next()
            .unwrap()
            .pbr_metallic_roughness()
            .base_color_texture()
            .expect("a base colour texture");
        assert_eq!(info.tex_coord(), 0);
        assert_eq!(info.texture().source().index(), 0);
    }

    #[test]
    fn a_picture_that_cannot_be_shown_is_left_out_without_an_error() {
        let mut scene = textured_scene();
        // The first mesh has no texture coordinates, and the second object wears a
        // picture the scene does not hold.
        let mut bare = MeshData::default();
        bare.positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        bare.normals = vec![[0.0, 0.0, 1.0]; 3];
        bare.indices = vec![0, 1, 2];
        scene.objects[0].mesh = Some(std::sync::Arc::new(bare));
        scene.objects[1].material.image = Some(99);
        let exported = scene_to_glb(&scene).expect("the scene still exports");
        let (json, _) = parse(&exported.bytes);
        assert!(json.get("images").is_none());
        assert!(json.get("textures").is_none());
        assert!(json.get("extensionsUsed").is_none());
        for material in json["materials"].as_array().unwrap() {
            assert!(material["pbrMetallicRoughness"]["baseColorTexture"].is_null());
        }
    }

    #[test]
    fn a_picture_with_no_tiling_or_offset_asks_for_no_extension() {
        let mut scene = textured_scene();
        for object in scene.objects.iter_mut() {
            object.material.tiling = [1.0, 1.0];
            object.material.offset = [0.0, 0.0];
        }
        let exported = scene_to_glb(&scene).expect("the scene exports");
        let (json, _) = parse(&exported.bytes);
        assert_eq!(json["images"].as_array().unwrap().len(), 1);
        for material in json["materials"].as_array().unwrap() {
            let info = &material["pbrMetallicRoughness"]["baseColorTexture"];
            assert_eq!(info["index"], 0);
            assert!(info["extensions"].is_null());
        }
        assert!(json.get("extensionsUsed").is_none());
    }

    /// Two objects that share one triangle with texture coordinates and one
    /// 2 x 2 picture (scene picture 5), tiled 2 by 3 and slid by 0.25 and 0.5.
    fn textured_scene() -> Scene {
        let mut mesh = MeshData::default();
        mesh.positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        mesh.normals = vec![[0.0, 0.0, 1.0]; 3];
        mesh.uvs = vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        mesh.indices = vec![0, 1, 2];
        let mesh = std::sync::Arc::new(mesh);
        let image = std::sync::Arc::new(
            crate::scene::texture::ImageData::from_rgba(
                "tex",
                2,
                2,
                vec![
                    255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
                ],
            )
            .unwrap(),
        );
        let mut scene = Scene::default();
        scene.images.push((5, image));
        scene.next_image_id = 5;
        for name in ["A", "B"] {
            scene.push_object(Object {
                name: name.to_string(),
                mesh: Some(mesh.clone()),
                material: crate::scene::material::Material {
                    image: Some(5),
                    tiling: [2.0, 3.0],
                    offset: [0.25, 0.5],
                    ..crate::scene::material::Material::default()
                },
                ..Object::default()
            });
        }
        scene
    }

    #[test]
    fn the_extra_maps_go_out_and_come_back() {
        let mut scene = textured_scene();
        for (id, colour) in [
            (6, [128, 128, 255, 255]),
            (7, [0, 100, 0, 255]),
            (8, [0, 0, 50, 255]),
            (9, [200, 0, 0, 255]),
            (10, [9, 9, 9, 255]),
        ] {
            let picture =
                crate::scene::texture::ImageData::from_rgba("map", 1, 1, colour.to_vec()).unwrap();
            scene.images.push((id, std::sync::Arc::new(picture)));
        }
        for object in scene.objects.iter_mut() {
            object.material.maps = [Some(6), Some(7), Some(8), Some(9), Some(10)];
            object.material.normal_strength = 1.5;
            object.material.emissive = [4.0; 3];
        }
        let exported = scene_to_glb(&scene).expect("the scene exports");
        let (document, buffers, images) =
            gltf::import_slice(&exported.bytes).expect("the glTF crate reads the file");
        let model =
            crate::import::mesh::static_model_from_gltf(&images, &document, &buffers, 1000)
                .unwrap();
        let look = &model.parts[0].material;
        assert!(look.maps.iter().all(|map| map.is_some()));
        assert_eq!(look.maps[1], look.maps[2]);
        assert_eq!(look.normal_strength, 1.5);
        assert_eq!(look.emissive, [4.0; 3]);
        assert_eq!((look.tiling, look.offset), ([2.0, 3.0], [0.25, 0.5]));
        let packed = model.images[look.maps[1].unwrap()].as_ref().unwrap();
        assert_eq!(&packed.pixels[1..3], &[100, 50]);
    }

    #[test]
    fn the_base_colour_goes_out_as_linear_light_and_comes_back_as_it_was() {
        let mut scene = textured_scene();
        for object in scene.objects.iter_mut() {
            object.material.base_color = [0.5, 0.25, 1.0];
        }
        let exported = scene_to_glb(&scene).expect("the scene exports");
        let (json, _) = parse(&exported.bytes);
        let factor = &json["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"];
        assert!((number(factor, 0) - 0.214041).abs() < 1e-4);
        assert!((number(factor, 1) - 0.050876).abs() < 1e-4);
        assert!((number(factor, 2) - 1.0).abs() < 1e-6);
        let (document, buffers, images) =
            gltf::import_slice(&exported.bytes).expect("the glTF crate reads the file");
        let model =
            crate::import::mesh::static_model_from_gltf(&images, &document, &buffers, 1000)
                .unwrap();
        for (got, want) in model.parts[0].material.base_color.iter().zip([0.5, 0.25, 1.0]) {
            assert!((got - want).abs() < 1e-4, "{got} vs {want}");
        }
    }

    #[test]
    fn texture_coordinates_are_written_and_read_back() {
        let mut mesh = MeshData::default();
        mesh.positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        mesh.normals = vec![[0.0, 0.0, 1.0]; 3];
        mesh.uvs = vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        mesh.indices = vec![0, 1, 2];
        let mut scene = Scene::default();
        scene.push_object(Object {
            name: String::from("Tri"),
            mesh: Some(std::sync::Arc::new(mesh)),
            ..Object::default()
        });
        let exported = scene_to_glb(&scene).expect("the scene exports");
        let (document, buffers, _) =
            gltf::import_slice(&exported.bytes).expect("the glTF crate reads the file");
        let primitive = document
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap();
        let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));
        let uvs: Vec<[f32; 2]> = reader
            .read_tex_coords(0)
            .expect("the file has texture coordinates")
            .into_f32()
            .collect();
        assert_eq!(uvs, vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
    }

    #[test]
    fn a_scene_with_nothing_in_it_is_refused() {
        assert!(scene_to_glb(&Scene::default()).is_err());
        // An empty starting object alone is nothing either.
        let mut scene = Scene::default();
        scene.push_object(Object::default());
        assert!(scene_to_glb(&scene).is_err());
    }

    #[test]
    fn the_file_is_written_and_read_back() {
        let path = std::env::temp_dir()
            .join(format!("husk_export_test_{}.glb", std::process::id()))
            .to_string_lossy()
            .to_string();
        let summary = write_glb(&path, &rig_and_bar()).expect("the file is written");
        assert!(summary.starts_with("Exported "));
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).ok();
        let (json, _) = parse(&bytes);
        assert_eq!(json["asset"]["version"], "2.0");
        assert_eq!(json["meshes"].as_array().unwrap().len(), 1);
    }
}