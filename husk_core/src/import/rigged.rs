use glam::{Mat3, Mat4, Vec3};
use crate::geometry::mesh::MeshData;
use crate::rig::geodesic::STATIC_INFLUENCE_INDEX;
use crate::rig::{Bone, Skeleton};
use crate::rig::skinning::VertexWeights;

/// A rigged character read from a glTF/GLB file: geometry, skeleton, and
/// the file's own per-vertex skin weights, all in Husk's formats.
#[derive(Debug)]
pub struct RiggedModel {
    pub mesh: MeshData,
    pub skeleton: Skeleton,
    /// One entry per vertex, aligned with `mesh.positions`. Joint indices
    /// are Husk bone indices (already remapped), weights sum to 1.
    pub vertex_weights: Vec<VertexWeights>,
    /// The file's inverse bind matrices, reordered to match `skeleton`'s
    /// bone order. Kept to validate the import; the renderer derives its
    /// own from the skeleton.
    pub inverse_bind_matrices: Vec<Mat4>,
    /// The mesh cut into parts, one for each material of the file. Each part is
    /// a run of `mesh` (its points, its normals, its texture coordinates and its
    /// triangles) and of `vertex_weights`: see `RiggedModel::part_geometry`.
    pub parts: Vec<RiggedPart>,
    /// The pictures the parts' materials use, by their number in the file. None
    /// for a picture no part uses, or one that could not be read (a note says why).
    pub images: Vec<Option<Arc<ImageData>>>,
    /// Things the user should be told: what the file has that Husk cannot show
    /// yet, and pictures that were left out.
    pub notes: Vec<String>,
}

use crate::scene::texture::{self, ImageData};
use std::sync::Arc;

/// One glTF material as Husk's material can hold it (Materials step 3): a
/// colour, a roughness, a metalness and one picture on the base colour.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedMaterial {
    pub name: String,
    pub base_color: [f32; 3],
    pub roughness: f32,
    pub metalness: f32,
    /// The picture on the base colour: its number in the file's list of pictures.
    pub image: Option<usize>,
    /// Which set of texture coordinates that picture uses.
    pub tex_coord: u32,
    /// What the file asks for that Husk cannot show yet.
    pub ignored: Vec<&'static str>,
    /// The pictures on the extra maps, in the order of `MapKind::ALL`.
    pub maps: [Option<usize>; 5],
    pub normal_strength: f32,
    pub emissive: [f32; 3],
    pub tiling: [f32; 2],
    pub offset: [f32; 2],
}

impl ImportedMaterial {
    /// The look of a primitive the file gives no material: white and rough, with
    /// no picture.
    pub fn plain(name: &str) -> ImportedMaterial {
        ImportedMaterial {
            name: name.to_string(),
            base_color: [1.0, 1.0, 1.0],
            roughness: 1.0,
            metalness: 0.0,
            image: None,
            tex_coord: 0,
            ignored: Vec::new(),
            maps: [None; 5],
            normal_strength: 1.0,
            emissive: [0.0; 3],
            tiling: [1.0, 1.0],
            offset: [0.0, 0.0],
        }
    }
}

/// One material's share of the merged mesh of a `RiggedModel`.
#[derive(Clone, Debug)]
pub struct RiggedPart {
    pub material: ImportedMaterial,
    /// Where its points start in `mesh.positions` (and the other per-point lists
    /// and `vertex_weights`), and how many there are.
    pub vertex_start: usize,
    pub vertex_count: usize,
    /// Where its triangle indices start in `mesh.indices`, and how many there are.
    pub index_start: usize,
    pub index_count: usize,
}

impl RiggedModel {
    /// The geometry and skin weights of one part as a mesh of its own: its
    /// triangles point at its own points, which start at 0.
    pub fn part_geometry(&self, part: &RiggedPart) -> (MeshData, Vec<VertexWeights>) {
        let points = part.vertex_start..part.vertex_start + part.vertex_count;
        let mut mesh = MeshData::default();
        mesh.positions = self.mesh.positions[points.clone()].to_vec();
        mesh.normals = self.mesh.normals[points.clone()].to_vec();
        mesh.uvs = self.mesh.uvs[points.clone()].to_vec();
        mesh.indices = self.mesh.indices[part.index_start..part.index_start + part.index_count]
            .iter()
            .map(|index| index - part.vertex_start as u32)
            .collect();
        let weights = self.vertex_weights[points].to_vec();
        (mesh, weights)
    }
}

/// What a glTF material gives Husk's material. The picture on the base colour
/// is kept as a number (see `imported_image`). A metallic-roughness map cannot be
/// shown yet, and the file's metallic factor assumes it is there, so metalness
/// is 0 for a material that has one.
pub fn imported_material(material: &gltf::Material) -> ImportedMaterial {
    let pbr = material.pbr_metallic_roughness();
    let finite = |value: f32, fallback: f32| if value.is_finite() { value } else { fallback };
    let factor = pbr.base_color_factor();
    let mut ignored: Vec<&'static str> = Vec::new();
    let mut metalness = finite(pbr.metallic_factor(), 0.0);
    // One set of texture coordinates: the base colour picture's, or set 0.
    let uv_set = pbr.base_color_texture().map_or(0, |info| info.tex_coord());
    let mut other_set = false;
    let mut pick = |found: Option<(u32, usize)>| match found {
        Some((set, picture)) if set == uv_set => Some(picture),
        Some(_) => {
            other_set = true;
            None
        }
        None => None,
    };
    let finish = pick(
        pbr.metallic_roughness_texture()
            .map(|i| (i.tex_coord(), i.texture().source().index())),
    );
    let normal = pick(
        material
            .normal_texture()
            .map(|i| (i.tex_coord(), i.texture().source().index())),
    );
    let occlusion = pick(
        material
            .occlusion_texture()
            .map(|i| (i.tex_coord(), i.texture().source().index())),
    );
    let glow = pick(
        material
            .emissive_texture()
            .map(|i| (i.tex_coord(), i.texture().source().index())),
    );
    if pbr.metallic_roughness_texture().is_some() && finish.is_none() {
        metalness = 0.0;
    }
    if other_set {
        ignored.push("maps on a second set of texture coordinates");
    }
    let maps = [normal, finish, finish, occlusion, glow];
    let normal_strength = material
        .normal_texture()
        .map_or(1.0, |i| finite(i.scale(), 1.0))
        .clamp(0.0, 4.0);
    let strength = finite(material.emissive_strength().unwrap_or(1.0), 1.0);
    let emissive = material
        .emissive_factor()
        .map(|c| (finite(c, 0.0) * strength).clamp(0.0, 16.0));
    let transform = pbr
        .base_color_texture()
        .or_else(|| pbr.metallic_roughness_texture())
        .or_else(|| material.emissive_texture())
        .and_then(|info| info.texture_transform());
    let tiling = transform.as_ref().map_or([1.0, 1.0], |t| t.scale());
    let offset = transform.as_ref().map_or([0.0, 0.0], |t| t.offset());
    if transform.as_ref().map_or(false, |t| t.rotation() != 0.0) {
        ignored.push("texture rotation");
    }
    if !matches!(material.alpha_mode(), gltf::material::AlphaMode::Opaque) {
        ignored.push("transparency");
    }
    let (image, tex_coord) = match pbr.base_color_texture() {
        Some(info) => (Some(info.texture().source().index()), info.tex_coord()),
        None => (None, 0),
    };
    ImportedMaterial {
        name: material.name().unwrap_or("Material").to_string(),
        base_color: [
            texture::linear_to_srgb(finite(factor[0], 1.0)),
            texture::linear_to_srgb(finite(factor[1], 1.0)),
            texture::linear_to_srgb(finite(factor[2], 1.0)),
            ],
        roughness: finite(pbr.roughness_factor(), 1.0).clamp(0.0, 1.0),
        metalness: metalness.clamp(0.0, 1.0),
        image,
        tex_coord,
        maps,
        normal_strength,
        emissive,
        tiling,
        offset,
        ignored,
    }
}

/// A picture the glTF crate has decoded, as an image Husk can keep: RGBA, made
/// smaller if it is over the size limit (the second value then says so). Only
/// 8-bit pictures are read for now.
pub fn imported_image(
    data: &gltf::image::Data,
    name: &str,
) -> Result<(Arc<ImageData>, Option<String>), String> {
    use gltf::image::Format;
    let channels = match data.format {
        Format::R8 => 1usize,
        Format::R8G8 => 2,
        Format::R8G8B8 => 3,
        Format::R8G8B8A8 => 4,
        _ => {
            return Err(String::from(
                "only 8-bit pictures are read for now (this one has 16-bit or floating point channels)",
            ));
        }
    };
    texture::check_source_size(data.width, data.height)?;
    let expected = (data.width as usize)
        .checked_mul(data.height as usize)
        .and_then(|count| count.checked_mul(channels));
    if expected != Some(data.pixels.len()) {
        return Err(String::from("the picture's pixels do not fit its size"));
    }
    let mut rgba: Vec<u8> = Vec::with_capacity(data.pixels.len() / channels * 4);
    match data.format {
        Format::R8 => {
            for &value in &data.pixels {
                rgba.extend_from_slice(&[value, value, value, 255]);
            }
        }
        Format::R8G8 => {
            for pair in data.pixels.chunks_exact(2) {
                rgba.extend_from_slice(&[pair[0], pair[0], pair[0], pair[1]]);
            }
        }
        Format::R8G8B8 => {
            for triple in data.pixels.chunks_exact(3) {
                rgba.extend_from_slice(&[triple[0], triple[1], triple[2], 255]);
            }
        }
        _ => rgba.extend_from_slice(&data.pixels),
    }
    let (width, height, pixels) =
        texture::shrink_rgba(data.width, data.height, rgba, texture::MAX_SIDE)?;
    let note = if (width, height) != (data.width, data.height) {
        Some(format!(
            "A picture was {} x {}; it was made smaller ({width} x {height}) so Husk can keep it in memory",
            data.width, data.height
        ))
    } else {
        None
    };
    Ok((Arc::new(ImageData::from_rgba(name, width, height, pixels)?), note))
}

/// Reads every picture the parts' materials use, once each, and gathers what the
/// user should be told (the maps Husk cannot show yet, and pictures left out).
pub(crate) fn collect_images(
    parts: &[RiggedPart],
    document: &gltf::Document,
    image_data: &[gltf::image::Data],
) -> (Vec<Option<Arc<ImageData>>>, Vec<String>) {
    let mut images: Vec<Option<Arc<ImageData>>> = vec![None; document.images().count()];
    let mut notes: Vec<String> = Vec::new();
    let mut ignored: Vec<&'static str> = Vec::new();
    let mut failed: Vec<usize> = Vec::new();
    for part in parts {
        for what in &part.material.ignored {
            if !ignored.contains(what) {
                ignored.push(what);
            }
        }
                for index in std::iter::once(part.material.image)
            .chain(part.material.maps)
            .flatten()
        {
        if index >= images.len() || images[index].is_some() || failed.contains(&index) {
            continue;
        }
        match image_data.get(index) {
            Some(data) => match imported_image(data, &part.material.name) {
                Ok((image, note)) => {
                    images[index] = Some(image);
                    notes.extend(note);
                }
                Err(reason) => {
                    failed.push(index);
                    notes.push(format!("Picture {index} was left out: {reason}"));
                }
            },
            None => {
                failed.push(index);
                notes.push(format!("Picture {index} could not be read from the file"));
            }
        }
        }
            }
    if !ignored.is_empty() {
        notes.push(format!("Not shown yet: {}", ignored.join(", ")));
    }
    (images, notes)
}

/// Loads the first skin (rig) in a glTF/GLB file along with every mesh
/// attached to it. Supports one rig per file and four influences per
/// vertex (glTF's JOINTS_0 / WEIGHTS_0).
pub fn load_gltf_rig(path: &str, max_triangles: usize) -> Result<RiggedModel, String> {
    let (document, buffers, image_data) =
    gltf::import(path).map_err(|e| format!("Failed to parse glTF: {e}"))?;
    rigged_model_from_gltf(&image_data, &document, &buffers, max_triangles)
}

/// The parsing half of `load_gltf_rig`, split out so tests can feed it a glTF
/// built in memory.
pub fn rigged_model_from_gltf(
    image_data: &[gltf::image::Data],
    document: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    max_triangles: usize,
) -> Result<RiggedModel, String> {
    let skin = document
        .skins()
        .next()
        .ok_or_else(|| "This glTF file has no rig (no skin). Try a rigged model.".to_string())?;

    // Local and global transforms for every node in the file.
    let node_count = document.nodes().len();
    let mut local_matrices = vec![Mat4::IDENTITY; node_count];
    let mut parents: Vec<Option<usize>> = vec![None; node_count];
    let mut node_names: Vec<Option<String>> = vec![None; node_count];
    for node in document.nodes() {
        local_matrices[node.index()] = Mat4::from_cols_array_2d(&node.transform().matrix());
        node_names[node.index()] = node.name().map(|name| name.to_string());
        for child in node.children() {
            parents[child.index()] = Some(node.index());
        }
    }
    let global = |node_index: usize| -> Mat4 {
        let mut matrix = local_matrices[node_index];
        let mut current = node_index;
        while let Some(parent) = parents[current] {
            matrix = local_matrices[parent] * matrix;
            current = parent;
        }
        matrix
    };

    // The skin's joints, in the file's order. Vertex JOINTS_0 values are
    // positions in this list ("slots").
    let joint_nodes: Vec<usize> = skin.joints().map(|joint| joint.index()).collect();
    let joint_count = joint_nodes.len();
    if joint_count == 0 {
        return Err("The rig in this file has no joints".to_string());
    }
    if joint_count > STATIC_INFLUENCE_INDEX as usize {
        return Err(format!(
            "This rig has {joint_count} joints; Husk supports up to {} for now",
            STATIC_INFLUENCE_INDEX
        ));
    }

    let mut slot_of_node: Vec<Option<usize>> = vec![None; node_count];
    for (slot, &node_index) in joint_nodes.iter().enumerate() {
        slot_of_node[node_index] = Some(slot);
    }

    // Each joint's nearest ancestor that is also a joint.
    let parent_slot: Vec<Option<usize>> = joint_nodes
        .iter()
        .map(|&node_index| {
            let mut current = node_index;
            while let Some(parent) = parents[current] {
                if let Some(slot) = slot_of_node[parent] {
                    return Some(slot);
                }
                current = parent;
            }
            None
        })
        .collect();

    // Husk needs parents before children; glTF doesn't promise that.
    let order = order_parents_first(&parent_slot)?;
    let mut bone_of_slot = vec![0usize; joint_count];
    for (bone_index, &slot) in order.iter().enumerate() {
        bone_of_slot[slot] = bone_index;
    }

    // The file's inverse bind matrices, by slot (identity if absent).
    let skin_reader = skin.reader(|buffer| Some(&buffers[buffer.index()]));
    let file_inverse_binds: Vec<Mat4> = match skin_reader.read_inverse_bind_matrices() {
        Some(matrices) => matrices.map(|m| Mat4::from_cols_array_2d(&m)).collect(),
        None => vec![Mat4::IDENTITY; joint_count],
    };
    if file_inverse_binds.len() != joint_count {
        return Err(format!(
            "The rig has {joint_count} joints but {} inverse bind matrices",
            file_inverse_binds.len()
        ));
    }

    // Build the skeleton in parents-first order. A bone's local transform
    // is relative to its nearest joint ancestor; a root bone's is its full
    // world transform, so any non-joint nodes above it are included.
    let mut skeleton = Skeleton::default();
    let mut inverse_bind_matrices = Vec::with_capacity(joint_count);
    for &slot in &order {
        let node_index = joint_nodes[slot];
        let node_global = global(node_index);
        let local = match parent_slot[slot] {
            Some(parent) => global(joint_nodes[parent]).inverse() * node_global,
            None => node_global,
        };
        let (scale, rotation, translation) = local.to_scale_rotation_translation();
        let name = node_names[node_index]
            .clone()
            .unwrap_or_else(|| format!("joint_{slot}"));

        skeleton.bones.push(Bone {
            name,
            parent: parent_slot[slot].map(|parent| bone_of_slot[parent]),
            local_position: translation,
            local_rotation: rotation,
            local_scale: scale,
            role: None,
            twist: None,
            limit: None,
        });
        inverse_bind_matrices.push(file_inverse_binds[slot]);
    }

    let rest_world = skeleton.world_bind_matrices();
    // Only joints that some vertex is weighted to take part in the check: the ends
    // of fingers and toes, and a synthetic root, often carry matrices that do not
    // match and move nothing.
    let used_slots = used_joint_slots(document, buffers, skin.index(), joint_count);
    let used_bones: Vec<bool> = (0..joint_count)
        .map(|bone| used_slots[order[bone]])
        .collect();
    let reference = (0..joint_count).find(|&bone| used_bones[bone]).unwrap_or(0);
    let base = rest_world[reference] * inverse_bind_matrices[reference];
    // The tolerance grows with the size of the numbers (a file in centimetres
    // has big ones), and is never smaller than it was.
    let base_size = base
        .to_cols_array()
        .iter()
        .fold(1.0f32, |largest, value| largest.max(value.abs()));
    for (i, (world, inverse_bind)) in rest_world
        .iter()
        .zip(inverse_bind_matrices.iter())
        .enumerate()
    {
        if !used_bones[i] {
            continue;
        }
        let candidate = *world * *inverse_bind;
        let differs = candidate
            .to_cols_array()
            .iter()
            .zip(base.to_cols_array().iter())
            .any(|(a, b)| (a - b).abs() > 1e-3 * base_size);
            if differs {
            return Err(format!(
                "The rig's bind pose is inconsistent at joint {i} ('{}')",
                skeleton.bones[i].name
            ));
        }
    }
    let normal_matrix = Mat3::from_mat4(base).inverse().transpose();

    // Geometry and weights, from every mesh attached to this skin.
    let mut mesh = MeshData::default();
    let mut vertex_weights: Vec<VertexWeights> = Vec::new();
    let mut found_skinned_mesh = false;

    // The skin's meshes are read one material at a time, so each material's
    // triangles sit together in `mesh` and can be cut out as a part.
    let mut groups: Vec<Option<usize>> = Vec::new();
    for node in document.nodes() {
        let (Some(gltf_mesh), Some(node_skin)) = (node.mesh(), node.skin()) else {
            continue;
        };
        if node_skin.index() != skin.index() {
            continue;
        }
        for primitive in gltf_mesh.primitives() {
            let material = primitive.material().index();
            if !groups.contains(&material) {
                groups.push(material);
            }
        }
    }
    let mut parts: Vec<RiggedPart> = Vec::new();
    for group in groups {
        let vertex_start = mesh.positions.len();
        let index_start = mesh.indices.len();
        let mut group_material: Option<ImportedMaterial> = None;

    for node in document.nodes() {
        let (Some(gltf_mesh), Some(node_skin)) = (node.mesh(), node.skin()) else {
            continue;
        };
        if node_skin.index() != skin.index() {
            return Err(
                "This file uses more than one rig; Husk supports one rig per model for now"
                    .to_string(),
            );
        }
        found_skinned_mesh = true;
        let mesh_name = gltf_mesh.name().unwrap_or("(unnamed)");

        for primitive in gltf_mesh.primitives() {
            let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));

              if primitive.material().index() != group {
                continue;
            }
            if group_material.is_none() {
                group_material = Some(imported_material(&primitive.material()));
            }
            let positions: Vec<[f32; 3]> = reader
                .read_positions()
                .ok_or_else(|| format!("Mesh '{mesh_name}' is missing position data"))?
                .collect();
            let normals: Vec<[f32; 3]> = reader
                .read_normals()
                .ok_or_else(|| format!("Mesh '{mesh_name}' is missing normal data"))?
                .collect();
            let indices: Vec<u32> = reader
                .read_indices()
                .ok_or_else(|| format!("Mesh '{mesh_name}' is missing index data"))?
                .into_u32()
                .collect();
            // The texture coordinates the material's picture uses (set 0 when it has none),
            // padded with (0, 0) when the file has none or the wrong number.
            let uv_set = primitive
                .material()
                .pbr_metallic_roughness()
                .base_color_texture()
                .map_or(0, |info| info.tex_coord());
            let mut uvs: Vec<[f32; 2]> = match reader.read_tex_coords(uv_set) {
                Some(coordinates) => coordinates.into_f32().collect(),
                None => Vec::new(),
            };
            if uvs.len() != positions.len() {
                uvs = vec![[0.0, 0.0]; positions.len()];
            }
            let joints: Vec<[u16; 4]> = reader
                .read_joints(0)
                .ok_or_else(|| format!("Mesh '{mesh_name}' has no joint indices (JOINTS_0)"))?
                .into_u16()
                .collect();
            let weights: Vec<[f32; 4]> = reader
                .read_weights(0)
                .ok_or_else(|| format!("Mesh '{mesh_name}' has no skin weights (WEIGHTS_0)"))?
                .into_f32()
                .collect();

            if normals.len() != positions.len()
                || joints.len() != positions.len()
                || weights.len() != positions.len()
            {
                return Err(format!(
                    "Mesh '{mesh_name}' has mismatched vertex data lengths"
                ));
            }

            for (joint_set, weight_set) in joints.iter().zip(weights.iter()) {
                let mut joint_indices = [0u32; 4];
                let mut weights_out = [0.0f32; 4];
                let total: f32 = weight_set.iter().sum();

                if total > 1e-6 {
                    for i in 0..4 {
                        if weight_set[i] > 0.0 {
                            let slot = joint_set[i] as usize;
                            if slot >= joint_count {
                                return Err(format!(
                                    "Mesh '{mesh_name}' uses joint {slot}, but the rig only has {joint_count}"
                                ));
                            }
                            joint_indices[i] = bone_of_slot[slot] as u32;
                            weights_out[i] = weight_set[i] / total;
                        }
                    }
                } else {
                    // Unweighted vertex: keep it still.
                    joint_indices[0] = STATIC_INFLUENCE_INDEX;
                    weights_out[0] = 1.0;
                }

                vertex_weights.push(VertexWeights {
                    joint_indices,
                    weights: weights_out,
                });
            }

            let index_offset = mesh.positions.len() as u32;
            mesh.positions.extend(
                positions
                    .iter()
                    .map(|p| base.transform_point3(Vec3::from(*p)).to_array()),
            );
            mesh.normals.extend(normals.iter().map(|n| {
                (normal_matrix * Vec3::from(*n)).normalize_or_zero().to_array()
            }));
            mesh.indices
            .extend(indices.into_iter().map(|i| i + index_offset));
            mesh.uvs.extend(uvs);
        }
    }

    parts.push(RiggedPart {
            material: group_material.unwrap_or_else(|| ImportedMaterial::plain("Material")),
            vertex_start,
            vertex_count: mesh.positions.len() - vertex_start,
            index_start,
            index_count: mesh.indices.len() - index_start,
        });
    }

    if !found_skinned_mesh || mesh.positions.is_empty() {
    return Err("No mesh in this file is attached to the rig".to_string());
    }
    if mesh.triangle_count() > max_triangles {
        return Err(format!(
            "This mesh has {} triangles, over the {max_triangles} limit for this platform",
            mesh.triangle_count()
        ));
    }


let (images, notes) = collect_images(&parts, document, image_data);
    Ok(RiggedModel {
        parts,
        images,
        notes,
        mesh,
        skeleton,
        vertex_weights,
        inverse_bind_matrices,
    })
}

/// Which joints (by their place in the skin's list) some vertex of a mesh on
/// this skin is weighted to. A joint no vertex uses, such as a fingertip or the
/// end of a toe, moves no skin, so what its matrices say does not matter.
fn used_joint_slots(
    document: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    skin_index: usize,
    joint_count: usize,
) -> Vec<bool> {
    let mut used = vec![false; joint_count];
    for node in document.nodes() {
        let (Some(gltf_mesh), Some(node_skin)) = (node.mesh(), node.skin()) else {
            continue;
        };
        if node_skin.index() != skin_index {
            continue;
        }
        for primitive in gltf_mesh.primitives() {
            let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));
            let (Some(joints), Some(weights)) = (reader.read_joints(0), reader.read_weights(0))
            else {
                continue;
            };
            for (joint_set, weight_set) in joints.into_u16().zip(weights.into_f32()) {
                for i in 0..4 {
                    if weight_set[i] > 0.0 {
                        if let Some(flag) = used.get_mut(joint_set[i] as usize) {
                            *flag = true;
                        }
                    }
                }
            }
        }
    }
    used
}

/// Returns slot indices ordered so every slot comes after its parent.
/// `parent_slot[i]` is slot i's parent slot (None for a root). Errors if
/// the hierarchy contains a cycle.
fn order_parents_first(parent_slot: &[Option<usize>]) -> Result<Vec<usize>, String> {
    let count = parent_slot.len();
    let mut order: Vec<usize> = Vec::with_capacity(count);
    let mut placed = vec![false; count];

    while order.len() < count {
        let before = order.len();
        for slot in 0..count {
            if placed[slot] {
                continue;
            }
            let parent_ready = match parent_slot[slot] {
                Some(parent) => placed[parent],
                None => true,
            };
            if parent_ready {
                placed[slot] = true;
                order.push(slot);
            }
        }
        if order.len() == before {
            return Err("The rig's joint hierarchy contains a cycle".to_string());
        }
    }
    Ok(order)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASSET_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets");

    #[test]
    fn an_unused_joint_with_an_odd_bind_matrix_does_not_stop_the_rig_importing() {
        // The tip joint's inverse bind matrix is wrong, but no vertex uses it,
        // as with a fingertip: the rig imports.
        let (file, buffers) = skinned_triangle(false);
        let model = rigged_model_from_gltf(&[], &file.document, &buffers, 1000)
        .expect("an unused joint must not matter");
        assert_eq!(model.skeleton.bones.len(), 3);
        assert_eq!(model.skeleton.bones[2].name, "tip");
        assert_eq!(model.mesh.positions.len(), 3);
        assert_eq!(model.vertex_weights.len(), 3);
    }

    /// A triangle on a skin of three joints, a root, a middle joint a unit
    /// above it and a tip a unit above that, with their inverse bind matrices.
    /// The tip's is wrong (it is the identity). With `tip_weighted` a vertex is
    /// weighted to the tip, otherwise nothing uses it.
    fn skinned_triangle(tip_weighted: bool) -> (gltf::Gltf, Vec<gltf::buffer::Data>) {
        let json = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,3]}],"nodes":[{"name":"root","children":[1]},{"name":"mid","translation":[0.0,1.0,0.0],"children":[2]},{"name":"tip","translation":[0.0,1.0,0.0]},{"mesh":0,"skin":0}],"skins":[{"joints":[0,1,2],"inverseBindMatrices":5}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"JOINTS_0":3,"WEIGHTS_0":4},"indices":2}]}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0.0,0.0,0.0],"max":[1.0,1.0,0.0]},{"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"},{"bufferView":2,"componentType":5123,"count":3,"type":"SCALAR"},{"bufferView":3,"componentType":5123,"count":3,"type":"VEC4"},{"bufferView":4,"componentType":5126,"count":3,"type":"VEC4"},{"bufferView":5,"componentType":5126,"count":3,"type":"MAT4"}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":36},{"buffer":0,"byteOffset":72,"byteLength":6},{"buffer":0,"byteOffset":80,"byteLength":24},{"buffer":0,"byteOffset":104,"byteLength":48},{"buffer":0,"byteOffset":152,"byteLength":192}],"buffers":[{"uri":"skinned.bin","byteLength":344}]}"#;
        let file = gltf::Gltf::from_slice(json.as_bytes()).expect("the test glTF should parse");
        let mut bytes: Vec<u8> = Vec::new();
        for value in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for _ in 0..3 {
            for value in [0.0f32, 0.0, 1.0] {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        for index in [0u16, 1, 2] {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
        bytes.extend_from_slice(&[0, 0]);
        let last = if tip_weighted { 2u16 } else { 1u16 };
        for joints in [[0u16, 0, 0, 0], [1, 0, 0, 0], [last, 0, 0, 0]] {
            for joint in joints {
                bytes.extend_from_slice(&joint.to_le_bytes());
            }
        }
        for _ in 0..3 {
            for weight in [1.0f32, 0.0, 0.0, 0.0] {
                bytes.extend_from_slice(&weight.to_le_bytes());
            }
        }
        let identity = [
            1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        let down = [
            1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 1.0,
        ];
        for matrix in [identity, down, identity] {
            for value in matrix {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        (file, vec![gltf::buffer::Data(bytes)])
    }

    #[test]
    fn a_used_joint_with_a_wrong_bind_matrix_is_still_refused() {
        let (file, buffers) = skinned_triangle(true);
        let reason = rigged_model_from_gltf(&[], &file.document, &buffers, 1000)
        .expect_err("a joint that moves skin must match the bind pose");
        assert!(reason.contains("bind pose"), "{reason}");
        assert!(reason.contains("tip"), "{reason}");
    }

    #[test]
    fn shuffled_hierarchy_is_reordered_parents_first() {
        // Slot 1 is the root, slot 2 hangs off it, slot 0 hangs off slot 2.
        let order = order_parents_first(&[Some(2), None, Some(1)]).unwrap();
        assert_eq!(order, vec![1, 2, 0]);
    }

    #[test]
    fn a_materials_colour_finish_picture_and_what_is_left_out_are_read() {
        let json = r#"{"asset":{"version":"2.0"},"materials":[{"name":"Suit","pbrMetallicRoughness":{"baseColorFactor":[0.5,0.25,1.0,1.0],"metallicFactor":0.3,"roughnessFactor":0.6,"baseColorTexture":{"index":0,"texCoord":1},"metallicRoughnessTexture":{"index":0}},"normalTexture":{"index":0},"alphaMode":"BLEND"},{"name":"Plain"}],"textures":[{"source":0}],"images":[{"uri":"a.png"}]}"#;
        let file = gltf::Gltf::from_slice(json.as_bytes()).expect("the test glTF should parse");
        let materials: Vec<ImportedMaterial> = file
            .document
            .materials()
            .map(|material| imported_material(&material))
            .collect();
        let suit = &materials[0];
        assert_eq!(suit.name, "Suit");
        // The file holds linear light; Husk's colour is the screen colour.
        for (got, want) in suit.base_color.iter().zip([0.735357, 0.537099, 1.0]) {
            assert!((got - want).abs() < 1e-4, "{got} vs {want}");
        }
        assert!((suit.roughness - 0.6).abs() < 1e-6);
        // It has a metallic-roughness map, which Husk cannot show yet.
        assert_eq!(suit.metalness, 0.0);
        assert_eq!(suit.image, Some(0));
        assert_eq!(suit.tex_coord, 1);
        assert_eq!(
            suit.ignored,
            vec!["maps on a second set of texture coordinates", "transparency"]
        );
        // A material that says nothing has the specification's defaults.
        let plain = &materials[1];
        assert_eq!(plain.base_color, [1.0, 1.0, 1.0]);
        assert_eq!((plain.roughness, plain.metalness), (1.0, 1.0));
        assert_eq!(plain.image, None);
        assert!(plain.ignored.is_empty());
    }

    #[test]
    fn pictures_become_rgba_whatever_their_channels_and_odd_ones_are_refused() {
        use gltf::image::{Data, Format};
        let make = |pixels: Vec<u8>, format: Format, width: u32, height: u32| Data {
            pixels,
            format,
            width,
            height,
        };
        let (gray, _) = imported_image(&make(vec![10, 20, 30, 40], Format::R8, 2, 2), "g").unwrap();
        assert_eq!(
            gray.pixels,
            vec![10, 10, 10, 255, 20, 20, 20, 255, 30, 30, 30, 255, 40, 40, 40, 255]
        );
        let (gray_alpha, _) = imported_image(&make(vec![50, 200], Format::R8G8, 1, 1), "ga").unwrap();
        assert_eq!(gray_alpha.pixels, vec![50, 50, 50, 200]);
        let (colour, _) =
            imported_image(&make(vec![1, 2, 3, 4, 5, 6], Format::R8G8B8, 1, 2), "c").unwrap();
        assert_eq!((colour.width, colour.height), (1, 2));
        assert_eq!(colour.pixels, vec![1, 2, 3, 255, 4, 5, 6, 255]);
        let (same, note) = imported_image(&make(vec![9; 16], Format::R8G8B8A8, 2, 2), "s").unwrap();
        assert_eq!(same.pixels, vec![9; 16]);
        assert!(note.is_none());
        // 16-bit pictures, pixels that do not fit the size, and no pixels at all.
        assert!(imported_image(&make(vec![0; 8], Format::R16, 2, 2), "x").is_err());
        assert!(imported_image(&make(vec![0; 15], Format::R8G8B8A8, 2, 2), "x").is_err());
        assert!(imported_image(&make(vec![], Format::R8G8B8A8, 0, 5), "x").is_err());
    }

    #[test]
    fn a_skinned_file_with_two_materials_is_cut_into_two_parts_that_keep_their_weights_and_coordinates() {
        let (file, buffers) = two_material_skin();
        let picture = gltf::image::Data {
            pixels: vec![255; 16],
            format: gltf::image::Format::R8G8B8A8,
            width: 2,
            height: 2,
        };
        let model = rigged_model_from_gltf(&[picture], &file.document, &buffers, 1000).unwrap();
        assert_eq!(model.skeleton.bones.len(), 2);
        assert_eq!(model.parts.len(), 2);
        assert_eq!(model.mesh.indices, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(model.mesh.uvs.len(), 6);

        let cloth = &model.parts[0];
        assert_eq!(cloth.material.name, "Cloth");
        assert_eq!(cloth.material.image, Some(0));
        assert_eq!(cloth.material.metalness, 0.0);
        assert_eq!((cloth.vertex_start, cloth.vertex_count), (0, 3));
        assert_eq!((cloth.index_start, cloth.index_count), (0, 3));
        let red = &model.parts[1];
        assert_eq!(red.material.base_color, [1.0, 0.0, 0.0]);
        assert_eq!(red.material.roughness, 0.5);
        assert_eq!(red.material.image, None);
        assert_eq!((red.vertex_start, red.vertex_count), (3, 3));
        assert_eq!((red.index_start, red.index_count), (3, 3));

        // The second part comes out as a mesh of its own: its triangle points at
        // its own points, and its coordinates and weights are its own.
        let (mesh, weights) = model.part_geometry(red);
        assert_eq!(mesh.indices, vec![0, 1, 2]);
        assert_eq!(mesh.positions[0], [2.0, 0.0, 0.0]);
        assert_eq!(mesh.uvs, vec![[0.5, 0.5], [1.0, 0.5], [0.5, 1.0]]);
        assert_eq!(weights.len(), 3);
        assert_eq!(weights[1].joint_indices[0], 1);

        // The picture was read, once, and there is nothing to report.
        assert_eq!(model.images.len(), 1);
        let image = model.images[0].as_ref().expect("the picture was read");
        assert_eq!((image.width, image.height), (2, 2));
        assert!(model.notes.is_empty(), "{:?}", model.notes);
    }

    #[test]
    fn a_picture_the_file_does_not_hold_is_left_out_with_a_note() {
        let (file, buffers) = two_material_skin();
        let model = rigged_model_from_gltf(&[], &file.document, &buffers, 1000).unwrap();
        assert_eq!(model.parts[0].material.image, Some(0));
        assert!(model.images[0].is_none());
        assert!(
            model.notes.iter().any(|note| note.contains("Picture 0")),
            "{:?}",
            model.notes
        );
    }

    /// A skin of two joints (a root and one a unit above it, both used and with
    /// matching bind matrices) on a mesh of two primitives, each one triangle with
    /// its own material and texture coordinates: "Cloth", with a picture, and "Red",
    /// with none.
    fn two_material_skin() -> (gltf::Gltf, Vec<gltf::buffer::Data>) {
        let json = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,2]}],"nodes":[{"name":"root","children":[1]},{"name":"mid","translation":[0.0,1.0,0.0]},{"mesh":0,"skin":0}],"skins":[{"joints":[0,1],"inverseBindMatrices":8}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":2,"TEXCOORD_0":6,"JOINTS_0":4,"WEIGHTS_0":5},"indices":3,"material":0},{"attributes":{"POSITION":1,"NORMAL":2,"TEXCOORD_0":7,"JOINTS_0":4,"WEIGHTS_0":5},"indices":3,"material":1}]}],"materials":[{"name":"Cloth","pbrMetallicRoughness":{"baseColorTexture":{"index":0},"metallicFactor":0.0}},{"name":"Red","pbrMetallicRoughness":{"baseColorFactor":[1.0,0.0,0.0,1.0],"metallicFactor":0.0,"roughnessFactor":0.5}}],"textures":[{"source":0}],"images":[{"uri":"cloth.png"}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0.0,0.0,0.0],"max":[1.0,1.0,0.0]},{"bufferView":1,"componentType":5126,"count":3,"type":"VEC3","min":[2.0,0.0,0.0],"max":[3.0,1.0,0.0]},{"bufferView":2,"componentType":5126,"count":3,"type":"VEC3"},{"bufferView":3,"componentType":5123,"count":3,"type":"SCALAR"},{"bufferView":4,"componentType":5123,"count":3,"type":"VEC4"},{"bufferView":5,"componentType":5126,"count":3,"type":"VEC4"},{"bufferView":6,"componentType":5126,"count":3,"type":"VEC2"},{"bufferView":7,"componentType":5126,"count":3,"type":"VEC2"},{"bufferView":8,"componentType":5126,"count":2,"type":"MAT4"}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":36},{"buffer":0,"byteOffset":72,"byteLength":36},{"buffer":0,"byteOffset":108,"byteLength":6},{"buffer":0,"byteOffset":116,"byteLength":24},{"buffer":0,"byteOffset":140,"byteLength":48},{"buffer":0,"byteOffset":188,"byteLength":24},{"buffer":0,"byteOffset":212,"byteLength":24},{"buffer":0,"byteOffset":236,"byteLength":128}],"buffers":[{"uri":"skin.bin","byteLength":364}]}"#;
        let file = gltf::Gltf::from_slice(json.as_bytes()).expect("the test glTF should parse");
        let mut bytes: Vec<u8> = Vec::new();
        let mut floats = |values: &[f32], bytes: &mut Vec<u8>| {
            for value in values {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        };
        floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0], &mut bytes);
        floats(&[2.0, 0.0, 0.0, 3.0, 0.0, 0.0, 2.0, 1.0, 0.0], &mut bytes);
        floats(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0], &mut bytes);
        for index in [0u16, 1, 2, 0] {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
        for joints in [[0u16, 0, 0, 0], [1, 0, 0, 0], [1, 0, 0, 0]] {
            for joint in joints {
                bytes.extend_from_slice(&joint.to_le_bytes());
            }
        }
        for _ in 0..3 {
            floats(&[1.0, 0.0, 0.0, 0.0], &mut bytes);
        }
        floats(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0], &mut bytes);
        floats(&[0.5, 0.5, 1.0, 0.5, 0.5, 1.0], &mut bytes);
        floats(
            &[
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
            &mut bytes,
        );
        floats(
            &[
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 1.0,
            ],
            &mut bytes,
        );
        (file, vec![gltf::buffer::Data(bytes)])
    }

    #[test]
    fn cyclic_hierarchy_is_rejected() {
        assert!(order_parents_first(&[Some(1), Some(0)]).is_err());
    }

    fn check_rig(file_name: &str, expected_bones: usize, expected_vertices: usize) {
    let path = format!("{ASSET_DIR}/{file_name}");
        let model = load_gltf_rig(&path, usize::MAX)
            .unwrap_or_else(|e| panic!("could not load {path}: {e}"));

        println!(
            "{file_name}: {} bones, {} vertices, {} triangles",
            model.skeleton.bones.len(),
            model.mesh.positions.len(),
            model.mesh.triangle_count()
        );

        // Enough bones, and every array lines up.
        assert_eq!(model.skeleton.bones.len(), expected_bones);
        assert_eq!(model.mesh.positions.len(), expected_vertices);
        assert_eq!(model.mesh.positions.len(), model.mesh.normals.len());
        assert_eq!(model.mesh.positions.len(), model.vertex_weights.len());
        assert_eq!(model.skeleton.bones.len(), model.inverse_bind_matrices.len());

        // Parents come before children, and there is at least one root.
        let mut roots = 0;
        for (i, bone) in model.skeleton.bones.iter().enumerate() {
            match bone.parent {
                Some(parent) => assert!(parent < i, "{file_name}: bone {i} comes before its parent"),
                None => roots += 1,
            }
        }
        assert!(roots >= 1, "{file_name}: no root bone");

        // Every vertex's weights sum to 1 and point at real bones.
        let bone_count = model.skeleton.bones.len() as u32;
        for (i, vertex) in model.vertex_weights.iter().enumerate() {
            let total: f32 = vertex.weights.iter().sum();
            assert!(
                (total - 1.0).abs() < 1e-3,
                "{file_name}: vertex {i} weights sum to {total}"
            );
            for slot in 0..4 {
                if vertex.weights[slot] > 0.0 {
                    let joint = vertex.joint_indices[slot];
                    assert!(
                        joint < bone_count || joint == STATIC_INFLUENCE_INDEX,
                        "{file_name}: vertex {i} points at bone {joint}"
                    );
                }
            }
        }

        // After the import bakes the file's mesh-to-scene transform into the
        // vertices, every bone must sit inside the mesh's bounding box (with
        // 5% slack), and the model must be taller than it is wide (Y-up).
        let mut low = [f32::MAX; 3];
        let mut high = [f32::MIN; 3];
        for p in &model.mesh.positions {
            for axis in 0..3 {
                low[axis] = low[axis].min(p[axis]);
                high[axis] = high[axis].max(p[axis]);
            }
        }
        let world = model.skeleton.world_bind_matrices();
        for (i, rest) in world.iter().enumerate() {
            let position = rest.transform_point3(glam::Vec3::ZERO).to_array();
            for axis in 0..3 {
                let slack = 0.05 * (high[axis] - low[axis]);
                assert!(
                    position[axis] >= low[axis] - slack && position[axis] <= high[axis] + slack,
                    "{file_name}: bone {i} ('{}') sits outside the mesh on axis {axis}: {} not in [{}, {}]",
                    model.skeleton.bones[i].name,
                    position[axis],
                    low[axis],
                    high[axis]
                );
            }
        }
        let extent = [high[0] - low[0], high[1] - low[1], high[2] - low[2]];
        assert!(
            extent[1] >= extent[0] && extent[1] >= extent[2],
            "{file_name}: model is not upright, extents (x, y, z) = {extent:?}"
        );

    }

    #[test]
    fn rigged_simple_imports_cleanly() {
        check_rig("RiggedSimple.glb", 2, 160);
    }

    #[test]
    fn cesium_man_imports_cleanly() {
        check_rig("CesiumMan.glb", 19, 3273);
    }
}