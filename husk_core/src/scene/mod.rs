pub mod transform;
pub mod camera;
pub mod material;
pub mod output;
pub mod world;
pub mod light;
pub mod mode;
pub mod weight_stroke;
pub mod export;
pub mod texture;
pub mod guides;
pub mod pattern;
pub mod pattern_extra;
pub mod texture_paint;
pub mod paint_session;
pub mod layers;
use crate::animation::channels::{Channels, Interpolation, Property, Value};
use crate::rig::Skeleton;
use crate::rig::skinning::VertexWeights;
use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, MutexGuard, TryLockError};

/// What kind of thing an object is. A mesh is drawn as geometry; a camera
/// is drawn as a small camera shape and carries a lens.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ObjectKind {
    #[default]
    Mesh,
    Camera(camera::Camera),
    Light(light::Light),
    /// A rig: an object that owns a skeleton and has no surface of its own.
    /// It is drawn as a small marker so it can be clicked and seen, and its
    /// bones are placed on a plane facing the view instead of inside a mesh.
    Rig,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parenting {
    pub parent_id: u64,
pub inverse: glam::Mat4,
    /// The bone of the parent's skeleton that the child follows through the
    /// pose, if it follows one.
    pub bone: Option<usize>,
}

/// Everything that belongs to one animated thing in a scene.
#[derive(Clone, Default)]
pub struct Object {
/// What the outliner calls it.
        pub name: String,
    /// Where the object sits in the scene. The scene owns this; the
    /// renderer's matrix is only the GPU-side copy of it.
    pub transform: transform::Transform,
    /// How the object's surface looks. The scene owns this too.
    pub material: material::Material,
    /// Whether this is a mesh or a camera.
    pub kind: ObjectKind,
    pub skeleton: Skeleton,
    pub weights: Option<Vec<VertexWeights>>,
    pub pose: crate::animation::pose::Pose,
    pub timeline: crate::animation::keyframes::Timeline,
    /// The object's animation of everything except its bones: placement,
    /// look, lens and light.
    pub channels: Channels,
    /// A number that names this object for good (0 means it has none yet).
    /// Parent links use it, because list positions shift when an object is
    /// removed.
    pub id: u64,
    /// The object this one hangs below, if any. `transform` is then
    /// relative to the parent.
    pub parent: Option<Parenting>,
    /// A locked object stays exactly as it is: it cannot be picked in the
    /// viewport, moved, rotated, scaled or deleted. It still draws and
    /// still plays its animation.
        pub locked: bool,
        /// Whether the skin of this object is blended with dual quaternions
    /// instead of matrices (Blender's Preserve Volume): a bent limb keeps its
    /// thickness instead of pinching at the joint. Off by default, as in Blender.
    pub preserve_volume: bool,
    /// The id of the rig this part's skin follows (see `Scene::bind_to_rig`), or
    /// None for a part that is not bound to one. The part's `weights` then point
    /// at that rig's bones, and the rig's pose moves its skin.
    pub skin: Option<u64>,
    /// The object's geometry, shared with the renderer, which keeps its own
    /// handle to draw from. The scene's handle keeps the mesh alive after the
    /// renderer lets go of it, which is what undoing a delete needs. None for
    /// an object with no geometry, and until a mesh is shared.
    pub mesh: Option<std::sync::Arc<crate::geometry::mesh::MeshData>>,
    /// The paint layers of this object's picture, if it has any.
    pub layers: Option<layers::Layers>,
}

impl Object {
     /// Deletes the bone `bone` of this object's skeleton and brings everything
    /// that counts bones by number into step: the skin weights (the deleted
    /// bone's weight goes to its parent), the pose and every key. Returns what
    /// changed in the numbering, or None, changing nothing, for an unknown bone.
    pub fn remove_bone(&mut self, bone: usize) -> Option<crate::rig::bone_edit::Removal> {
        let removal = crate::rig::bone_edit::remove_bone(&mut self.skeleton, bone)?;
        if let Some(weights) = self.weights.as_mut() {
            crate::rig::bone_edit::remap_weights(weights, &removal);
        }
        crate::rig::bone_edit::remap_rotations(&mut self.pose.rotations, &removal);
        for key in self.timeline.keys.iter_mut() {
            crate::rig::bone_edit::remap_rotations(&mut key.rotations, &removal);
        }
        Some(removal)
    }

    /// Every moment (seconds) that has a key on this object, bones or
    /// anything else, earliest first, with keys at nearly the same moment
    /// counted once.
    pub fn key_times(&self) -> Vec<f32> {
        let mut all: Vec<f32> = self.timeline.keys.iter().map(|key| key.time).collect();
        all.extend(self.channels.key_times());
        all.sort_by(|a, b| a.partial_cmp(b).unwrap());
        all.dedup_by(|a, b| (*a - *b).abs() < 0.005);
        all
    }

    /// Deletes the keys closest to `time` (within `tolerance` seconds) in
    /// the pose and in every channel. Returns whether any key was removed.
    pub fn remove_keys_near(&mut self, time: f32, tolerance: f32) -> bool {
        let pose_removed = self.timeline.remove_near(time, tolerance);
        let channels_removed = self.channels.remove_near(time, tolerance);
        pose_removed || channels_removed
    }

    /// Records what this object looks like and where it is as keys at
    /// `time` (seconds): position and rotation for everything, then scale,
    /// colour, roughness and metalness for a mesh, the field of view for a
    /// camera, or colour and intensity for a light. (A camera's or light's
    /// scale is only the size of its viewport shape, so it is not keyed.)
    pub fn key_channels(&mut self, time: f32) {
        let transform = self.transform;
        let material = self.material;
        let smooth = Interpolation::Smooth;
        let channels = &mut self.channels;
        channels.set_key(
            Property::Position,
            time,
            Value::Vector(transform.translation),
            smooth,
        );
        channels.set_key(
            Property::Rotation,
            time,
            Value::Rotation(transform.rotation),
            smooth,
        );
        match self.kind {
            // A rig keys only its position and rotation, set above.
            ObjectKind::Rig => {}
            ObjectKind::Mesh => {
                channels.set_key(Property::Scale, time, Value::Vector(transform.scale), smooth);
            channels.set_key(
                    Property::Colour,
                    time,
                    Value::Vector(glam::Vec3::from(material.base_color)),
                    smooth,
                );
                channels.set_key(Property::Roughness, time, Value::Scalar(material.roughness), smooth);
                channels.set_key(Property::Metalness, time, Value::Scalar(material.metalness), smooth);
            }
            ObjectKind::Camera(lens) => {
                channels.set_key(Property::CameraFov, time, Value::Scalar(lens.fov_degrees), smooth);
            }
            ObjectKind::Light(light) => {
                channels.set_key(
                    Property::LightColour,
                    time,
                    Value::Vector(glam::Vec3::from(light.color)),
                    smooth,
                );
                channels.set_key(
                    Property::LightIntensity,
                    time,
                    Value::Scalar(light.intensity),
                    smooth,
                );
            }
        }
    }

    /// Sets what this object looks like and where it is to what its
    /// channels say at `time` (seconds). Properties without a channel are
    /// left as they are, and values are held inside their ranges. Returns
    /// whether any channel supplied a value.
    pub fn apply_channels(&mut self, time: f32) -> bool {
        // The object's repeat (set on its pose timeline) loops its
        // channels too. Keys are always made together, so the pose keys and
        // the channel keys start and end at the same moments.
        self.channels.loop_period = self.timeline.effective_period();
        let mut applied = false;
        let mut transform = self.transform;
        if let Some(Value::Vector(position)) = self.channels.sample(Property::Position, time) {
            transform.translation = position;
            applied = true;
        }
        if let Some(Value::Rotation(rotation)) = self.channels.sample(Property::Rotation, time) {
            transform.rotation = rotation;
            applied = true;
        }
        if let Some(Value::Vector(scale)) = self.channels.sample(Property::Scale, time) {
            transform.scale = transform::clamp_scale(scale);
            applied = true;
        }
        self.transform = transform;

        let mut material = self.material;
        if let Some(Value::Vector(colour)) = self.channels.sample(Property::Colour, time) {
            material.base_color = colour.to_array();
            applied = true;
        }
        if let Some(Value::Scalar(roughness)) = self.channels.sample(Property::Roughness, time) {
            material.roughness = roughness;
            applied = true;
        }
        if let Some(Value::Scalar(metalness)) = self.channels.sample(Property::Metalness, time) {
            material.metalness = metalness;
            applied = true;
        }
        self.material = material.clamped();

        match &mut self.kind {
            ObjectKind::Camera(lens) => {
                if let Some(Value::Scalar(fov)) = self.channels.sample(Property::CameraFov, time) {
                    *lens = camera::Camera { fov_degrees: fov }.clamped();
                    applied = true;
                }
            }
            ObjectKind::Light(light) => {
                let mut next = *light;
                if let Some(Value::Vector(colour)) =
                    self.channels.sample(Property::LightColour, time)
                {
                    next.color = colour.to_array();
                    applied = true;
                }
                if let Some(Value::Scalar(intensity)) =
                    self.channels.sample(Property::LightIntensity, time)
                {
                    next.intensity = intensity;
                    applied = true;
                }
                *light = next.clamped();
            }
            ObjectKind::Mesh | ObjectKind::Rig => {}
        }
        applied
    }
}

/// One object as the renderer should draw it after the animation was
/// evaluated at some moment.
pub struct ObjectFrame {
    pub index: usize,
    pub model: glam::Mat4,
    pub material: material::Material,
    /// The skinning matrices, if the object has pose keys.
    pub skinning: Option<Vec<glam::Mat4>>,
    /// Whether the channels set the object's placement or look.
    pub placed: bool,
}

/// A saved copy of the objects and which one is active, for undo and redo.
/// Meshes are shared handles, so a copy costs the skeletons, weights and
/// keys, not the geometry.
#[derive(Clone)]
pub struct Snapshot {
    images: Vec<(u64, std::sync::Arc<texture::ImageData>)>,
    objects: Vec<Object>,
    active_object: usize,
}

/// What the renderer needs to draw one object again from scratch.
pub struct DrawState {
    /// Whether the object is drawn into the shadow maps: a mesh is, but the
    /// markers of a camera, a light and a rig are not.
    pub casts_shadow: bool,
    /// The pixels of the image the object wears (`material.image`), if any.
    pub image: Option<std::sync::Arc<texture::ImageData>>,
    /// The pixels of the pictures on the extra maps, in the order of `MapKind::ALL`.
    pub maps: [Option<std::sync::Arc<texture::ImageData>>; 5],
    /// Whether the object's skin is blended with dual quaternions.
    pub preserve_volume: bool,
   pub mesh: Option<std::sync::Arc<crate::geometry::mesh::MeshData>>,
    pub model: glam::Mat4,
    pub material: material::Material,
    pub weights: Option<Vec<VertexWeights>>,
    pub skinning: Option<Vec<glam::Mat4>>,
}

/// One part of an imported character: a mesh with its skin weights (they point at
/// the bones of the rig it is bound to) and its look.
pub struct ImportedPart {
    pub name: String,
    pub mesh: crate::geometry::mesh::MeshData,
    pub weights: Vec<VertexWeights>,
    pub material: material::Material,
    /// The picture on the base colour: its number in the list of pictures given to
    /// `Scene::import_rigged_character`.
    pub image: Option<usize>,
    /// The pictures on the extra maps, as numbers in that same list.
    pub maps: [Option<usize>; 5],
}

/// One shot: a list of objects, and which one the tools act on.
#[derive(Default)]
pub struct Scene {
    pub objects: Vec<Object>,
    pub active_object: usize,
    /// What the finished video looks like.
    pub output: output::Output,
    /// The space around the objects: background and studio light.
    pub world: world::World,
    /// The id the next object that needs one gets.
    pub next_id: u64,
    /// The images objects wear (see `Material::image`), each with its own id.
    /// Shared handles: undo snapshots and the renderer hold the same pixels.
    pub images: Vec<(u64, std::sync::Arc<texture::ImageData>)>,
    /// The id the next image gets. Ids are never used twice.
    pub next_image_id: u64,
    /// Saved states to go back to, oldest first (see `Scene::push_undo`).
    pub undo_stack: Vec<Snapshot>,
    /// States that were undone, which redo brings back.
    pub redo_stack: Vec<Snapshot>,
    /// What the last saved state was for, which object was active, and when,
    /// so a drag or a slider scrub that changes the same thing many times in
    /// a row is one step.
    pub last_edit: Option<(&'static str, usize, std::time::Instant)>,
    /// Goes up with every change to the scene.
    pub revision: u64,
    /// The `revision` the last recovery copy (or save) was made at.
    pub autosaved_revision: u64,
    /// The `revision` the project was last saved at. Differing from `revision`
    /// means there are changes that are not in a project file.
    pub saved_revision: u64,
}

impl Scene {
        /// Adds `object` to the end of the list and gives it an id that is never
    /// used again, not even after the object is removed. Returns its index.
    pub fn push_object(&mut self, mut object: Object) -> usize {
        self.next_id += 1;
        object.id = self.next_id;
        self.objects.push(object);
        self.objects.len() - 1
    }

/// The most saved states kept for undo. Older ones are dropped.
    const MAX_UNDO: usize = 30;

    /// Changes of the same kind closer together than this are one step.
    const MERGE_WINDOW: std::time::Duration = std::time::Duration::from_millis(500);

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            objects: self.objects.clone(),
            images: self.images.clone(),
            active_object: self.active_object,
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.objects = snapshot.objects;
        self.images = snapshot.images;
        self.active_object = snapshot
            .active_object
            .min(self.objects.len().saturating_sub(1));
    }

    /// Saves the objects as they are now, so undo can come back to them.
    /// Call it before a change. `kind` names what is about to change: a
    /// change of the same kind on the same active object within half a second
    /// of the last one is part of the same step (a drag changes the same
    /// thing dozens of times), so nothing new is saved. `None` always saves.
    pub fn push_undo(&mut self, kind: Option<&'static str>) {
        self.revision += 1;      
        let now = std::time::Instant::now();
        if let (Some(kind), Some((last_kind, last_active, at))) = (kind, self.last_edit) {
            if kind == last_kind
                && self.active_object == last_active
                && now.duration_since(at) < Self::MERGE_WINDOW
            {
                self.last_edit = Some((kind, last_active, now));
                return;
            }
        }
        self.last_edit = kind.map(|kind| (kind, self.active_object, now));
        let saved = self.snapshot();
        self.undo_stack.push(saved);
        if self.undo_stack.len() > Self::MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// Runs `change` after saving the objects for undo. If `change` reports
    /// that nothing changed (false), the saved state is dropped again, so
    /// undo never has an empty step.
    pub fn change_with_undo(&mut self, change: impl FnOnce(&mut Scene) -> bool) -> bool {
        let redo = std::mem::take(&mut self.redo_stack);
        self.push_undo(None);
        let changed = change(self);
        if !changed {
            self.undo_stack.pop();
            self.redo_stack = redo;
        }
        changed
    }

    /// Goes back to the last saved state. False, changing nothing, when
    /// there is none.
    pub fn undo(&mut self) -> bool {
        self.revision += 1;
       let Some(previous) = self.undo_stack.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.redo_stack.push(current);
        self.restore(previous);
        self.last_edit = None;
        true
    }

    /// Goes forward again after an undo. False, changing nothing, when
    /// there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        self.revision += 1;
      let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.undo_stack.push(current);
        self.restore(next);
        self.last_edit = None;
        true
    }

    /// What the renderer needs to draw every object again from scratch, in
    /// list order.
    pub fn draw_states(&mut self) -> Vec<DrawState> {
        let bound: Vec<Option<Vec<glam::Mat4>>> = (0..self.objects.len())
            .map(|index| self.skin_matrices_for(index))
            .collect();
        let models: Vec<glam::Mat4> = (0..self.objects.len())
            .map(|index| self.world_matrix(index))
            .collect();
        self.objects
            .iter_mut()
            .zip(models)
            .zip(bound)
            .map(|((object, model), bound)| {
                let skinning = if bound.is_some() {
                    bound
                } else if object.skeleton.bones.is_empty() {
                None
                } else {
                    object.pose.ensure_covers(&object.skeleton);
                    Some(object.pose.skinning_matrices(&object.skeleton))
                };
                DrawState {
                    mesh: object.mesh.clone(),
                    casts_shadow: matches!(object.kind, ObjectKind::Mesh),
                    maps: object.material.maps.map(|slot| {
                        slot.and_then(|id| {
                            self.images
                                .iter()
                                .find(|(known, _)| *known == id)
                                .map(|(_, data)| data.clone())
                        })
                    }),
                    image: object.material.image.and_then(|id| {
                    self.images
                            .iter()
                            .find(|(known, _)| *known == id)
                            .map(|(_, data)| data.clone())
                    }),
                    model,
                    material: object.material,
                    weights: object.weights.clone(),
                    preserve_volume: object.preserve_volume,
                    skinning,
                }
            })
            .collect()
    }

    /// The name a copy of `name` gets: the name without any number at its
    /// end, then the copy's own index, as `add_object` names new objects.
    fn copy_name(name: &str, index: usize) -> String {
        let base = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
        let base = if base.is_empty() { "Object" } else { base };
        format!("{base} {index}")
    }

    /// Adds a copy of `source`, which was at `world` in the scene, as a new
    /// object just beside it, and makes the copy the active object. It keeps
    /// the source's parent when that parent is in this scene, so a copy of an
    /// eye stays on the same head; otherwise it is free and keeps `world`. A
    /// copy is never locked. Returns its index, or None, changing nothing,
    /// when the source has no mesh to copy.
    pub fn add_copy(&mut self, source: &Object, world: transform::Transform) -> Option<usize> {
        let mesh = source.mesh.clone()?;
        self.push_undo(None);
        let mut copy = source.clone();
        copy.locked = false;
        let keeps_parent = copy
            .parent
            .is_some_and(|link| self.index_of_id(link.parent_id).is_some());
        if !keeps_parent {
            copy.parent = None;
            copy.transform = world;
        }
        let index = self.push_object(copy);
        self.objects[index].name = Self::copy_name(&source.name, index);
        // Beside the original, so it is not hidden inside it: 60 percent of
        // the size of its mesh, to the scene's right.
        let size = mesh_size(&mesh) * world.scale.abs().max_element();
        let mut placed = self.world_transform(index);
        placed.translation += glam::Vec3::X * size * 0.6;
        self.set_world_transform(index, placed);
        self.active_object = index;
        Some(index)
    }

    /// Duplicates the object at `index` (see `add_copy`).
    pub fn duplicate_object(&mut self, index: usize) -> Option<usize> {
        let source = self.objects.get(index)?.clone();
        let world = self.world_transform(index);
        self.add_copy(&source, world)
    }

    /// Gives the object at `index` its mesh. False, changing nothing, for an
    /// unknown index.
    pub fn set_mesh(
        &mut self,
        index: usize,
        mesh: std::sync::Arc<crate::geometry::mesh::MeshData>,
    ) -> bool {
        match self.objects.get_mut(index) {
            Some(object) => {
                object.mesh = Some(mesh);
                true
            }
            None => false,
        }
    }

        /// Gives the mesh at `index` new texture coordinates as one undo step.
    /// Vertices split where the unwrap needs it, and their skin weights go with
    /// them. Returns the new number of vertices. Refused, changing nothing, for
    /// an unknown or locked object, or one that is not a mesh with a shape.
    pub fn unwrap_object(
        &mut self,
        index: usize,
        method: crate::geometry::unwrap::Unwrap,
    ) -> Result<usize, String> {
        let Some(object) = self.objects.get(index) else {
            return Err(String::from("There is no such object"));
        };
        if object.locked {
            return Err(String::from("The object is locked"));
        }
        if object.kind != ObjectKind::Mesh {
            return Err(String::from("Only a mesh can be unwrapped"));
        }
        let Some(mesh) = object.mesh.as_ref() else {
            return Err(String::from("The object has no shape to unwrap"));
        };
        let (unwrapped, origin) = crate::geometry::unwrap::unwrap(mesh, method);
        if unwrapped.positions.is_empty() {
            return Err(String::from("The object has no surface to unwrap"));
        }
        let weights = match object.weights.as_ref() {
            Some(old) => Some(
                origin
                    .iter()
                    .map(|&from| old.get(from as usize).cloned())
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| String::from("The skin weights do not fit the shape"))?,
            ),
            None => None,
        };
        let count = unwrapped.positions.len();
        self.push_undo(None);
        let object = &mut self.objects[index];
        object.mesh = Some(std::sync::Arc::new(unwrapped));
        object.weights = weights;
        Ok(count)
    }

    /// Removes the object at `index`. Object 0, the loaded model, cannot
    /// be removed, and neither can an index that does not exist: both
    /// return false and change nothing. The active object stays the same
    /// object, or becomes object 0 when the active one was removed.
    pub fn remove_object(&mut self, index: usize) -> bool {
        if index == 0 || index >= self.objects.len() {
            return false;
        }
     // A locked object cannot be deleted.
        if self.objects[index].locked {
            return false;
        }
        // Parts skinned to this object lose their rig: their weights pointed at its bones.
        let skinned_to = self.objects[index].id;
        if skinned_to != 0 {
            for other in self.objects.iter_mut() {
                if other.skin == Some(skinned_to) {
                    other.skin = None;
                    other.weights = None;
                }
            }
        }
        // The object's children stay where they are and move up to its parent.
        let removed_id = self.objects[index].id;
        if removed_id != 0 {
            let grandparent = self.parent_of(index);
            let children: Vec<usize> = (0..self.objects.len())
                .filter(|&i| {
                    self.objects[i].parent.map(|link| link.parent_id) == Some(removed_id)
                })
                .collect();
            for child in children {
                self.set_parent(child, grandparent);
            }
        }
        self.objects.remove(index);
        self.prune_unused_images();
        self.active_object = active_after_removal(self.active_object, index);
        true
    }

    /// Sets the transform of the object at `index`. False, changing
    /// nothing, for an unknown index.
    pub fn set_transform(&mut self, index: usize, transform: transform::Transform) -> bool {
        match self.objects.get_mut(index) {
    Some(object) => {
                object.transform = transform;
                true
            }
            None => false,
        }
    }

    /// Sets the material of the object at `index`. False, changing
    /// nothing, for an unknown index.
    pub fn set_material(&mut self, index: usize, material: material::Material) -> bool {
        match self.objects.get_mut(index) {
            Some(object) => {
                object.material = material;
                true
            }
            None => false,
        }
    }

    /// The image with `id`, if the scene has it.
    pub fn image(&self, id: u64) -> Option<&std::sync::Arc<texture::ImageData>> {
        self.images
            .iter()
            .find(|(known, _)| *known == id)
            .map(|(_, image)| image)
    }

    /// The bytes of pixels that the scene's images pin in memory: every
    /// distinct image in the scene, in the undo history and in the redo
    /// history, each counted once.
    fn pinned_image_bytes(&self) -> usize {
        let mut seen = std::collections::HashSet::new();
        let mut total = 0usize;
        let lists = std::iter::once(&self.images)
            .chain(self.undo_stack.iter().map(|snapshot| &snapshot.images))
            .chain(self.redo_stack.iter().map(|snapshot| &snapshot.images));
        for list in lists {
            for (_, image) in list {
                if seen.insert(std::sync::Arc::as_ptr(image) as usize) {
                    total = total.saturating_add(image.byte_len());
                }
            }
        }
        total
    }

    /// Makes room for an image of `bytes` bytes inside `budget`. The oldest undo
    /// steps (then redo steps) are dropped while the history keeps images that
    /// leave no room. Refused, changing nothing, when the images the scene
    /// uses now leave no room either.
    pub fn make_room_for_image(&mut self, bytes: usize, budget: usize) -> Result<(), String> {
        let live: usize = self.images.iter().map(|(_, image)| image.byte_len()).sum();
        if live.saturating_add(bytes) > budget {
            return Err(format!(
                "Not enough memory for this image ({} MB): the scene's images already use {} MB of the {} MB Husk allows. Remove an image first",
                bytes / 1_048_576,
                live / 1_048_576,
                budget / 1_048_576
            ));
        }
        while self.pinned_image_bytes().saturating_add(bytes) > budget {
            if !self.undo_stack.is_empty() {
                self.undo_stack.remove(0);
            } else if !self.redo_stack.is_empty() {
                self.redo_stack.remove(0);
            } else {
                break;
            }
        }
        Ok(())
    }

    /// Forgets the images no object wears any more. (Undo steps still hold
    /// their own handles, so undoing brings them back.)
    fn prune_unused_images(&mut self) {
        let used: std::collections::HashSet<u64> = self
            .objects
            .iter()
            .flat_map(|object| {
                std::iter::once(object.material.image)
                    .chain(object.material.maps.iter().copied())
                    .flatten()
            })
            .collect();
        self.images.retain(|(id, _)| used.contains(id));
    }

    /// Puts `image` on the base colour of the mesh at `index` as one undo
    /// step, and returns its id. The tiling and the offset stay as they are.
    /// Refused, changing nothing, for an unknown object, a locked object, an
    /// object that is not a mesh, or an image that does not fit in `budget`
    /// bytes (see `make_room_for_image`).
    pub fn set_object_image_with_budget(
        &mut self,
        index: usize,
        image: std::sync::Arc<texture::ImageData>,
        budget: usize,
    ) -> Result<u64, String> {
        match self.objects.get(index) {
            None => return Err(String::from("There is no such object")),
            Some(object) if object.locked => return Err(String::from("The object is locked")),
            Some(object) if object.kind != ObjectKind::Mesh => {
                return Err(String::from("Only a mesh can wear an image"));
            }
            Some(_) => {}
        }
        self.make_room_for_image(image.byte_len(), budget)?;
        self.next_image_id += 1;
        let id = self.next_image_id;
        self.change_with_undo(|scene| {
            scene.images.push((id, image));
            scene.objects[index].material.image = Some(id);
            scene.prune_unused_images();
            true
        });
        Ok(id)
    }

    /// `set_object_image_with_budget` with Husk's own budget
    /// (`texture::MAX_TOTAL_BYTES`).
    pub fn set_object_image(
        &mut self,
        index: usize,
        image: std::sync::Arc<texture::ImageData>,
    ) -> Result<u64, String> {
        self.set_object_image_with_budget(index, image, texture::MAX_TOTAL_BYTES)
    }

    /// Takes the image off the mesh at `index` as one undo step. False, changing
    /// nothing, for an unknown object, a locked object, or one with no image.
    pub fn clear_object_image(&mut self, index: usize) -> bool {
        let Some(object) = self.objects.get(index) else {
            return false;
        };
        if object.locked || object.material.image.is_none() {
            return false;
        }
        self.change_with_undo(|scene| {
            scene.objects[index].material.image = None;
            scene.prune_unused_images();
            true
        })
    }

/// Adds a rigged character as one undo step: a rig object that owns `skeleton`,
/// and for each part a mesh object bound to that rig (skinned to it with the
/// part's own weights, parented in place), wearing its picture. A picture that
/// several parts wear is held once. `images` is the list of the file's pictures
/// that `ImportedPart::image` points into (None for one that could not be read).
/// The rig becomes the active object. Returns its index and what the user should
/// be told. Refused, changing nothing, for a rig with no bones or with too many
/// (127 at most), no parts, a part with no shape, or weights that do not fit a
/// part's points. Pictures that do not fit in `budget` bytes are left out, with a
/// note, and the parts still come in.
pub fn import_rigged_character(
    &mut self,
    name: &str,
    skeleton: Skeleton,
    parts: Vec<ImportedPart>,
    images: &[Option<std::sync::Arc<texture::ImageData>>],
    budget: usize,
) -> Result<(usize, Vec<String>), String> {
    let bone_count = skeleton.bones.len();
    if bone_count == 0 {
        // A model with no skeleton at all (a static one) is a group of parts
            // that have no weights.
            if parts.iter().any(|part| !part.weights.is_empty()) {
                return Err(String::from("The file's rig has no bones"));
            }
    }
    if bone_count >= 127 {
        return Err(String::from(
            "The rig has too many bones for the viewport (127 at most)",
        ));
    }
    if parts.is_empty() {
        return Err(String::from("There is no mesh to import"));
    }
    for part in &parts {
        if part.mesh.positions.is_empty() || part.mesh.indices.len() < 3 {
            return Err(format!("'{}' has no shape", part.name));
        }
        if !part.weights.is_empty() && part.weights.len() != part.mesh.positions.len() {
            return Err(format!(
                "'{}' has skin weights for a different number of points than its shape",
                part.name
            ));
        }
    }

    let mut notes: Vec<String> = Vec::new();
    // The pictures the parts wear, each once, and whether they fit.
    let mut wanted: Vec<usize> = Vec::new();
    for part in &parts {
        for index in std::iter::once(part.image).chain(part.maps).flatten() {
            if images.get(index).map_or(false, |slot| slot.is_some()) && !wanted.contains(&index)
            {
                wanted.push(index);
            }
        }
    }
    let bytes: usize = wanted
        .iter()
        .filter_map(|&index| images[index].as_ref())
        .map(|image| image.byte_len())
        .sum();
    let mut use_images = true;
    if !wanted.is_empty() {
        if let Err(reason) = self.make_room_for_image(bytes, budget) {
            notes.push(format!("The pictures were left out: {reason}"));
            use_images = false;
        }
    }

    // A small marker for the rig, so it can be clicked and seen: 4 percent of the
    // size of the character.
    let extent = parts
        .iter()
        .map(|part| mesh_size(&part.mesh))
        .fold(0.0f32, f32::max);
    let marker_size = (extent * 0.04).max(0.01);
    let mut marker = crate::geometry::shapes::rig_proxy();
    for point in marker.positions.iter_mut() {
        *point = [
            point[0] * marker_size,
            point[1] * marker_size,
            point[2] * marker_size,
        ];
    }

    let mut rig_index: Option<usize> = None;
    self.change_with_undo(|scene| {
        let pose = crate::animation::pose::Pose::rest_for(&skeleton);
        let index = scene.push_object(Object {
            name: name.to_string(),
            kind: ObjectKind::Rig,
            skeleton,
            pose,
            mesh: Some(std::sync::Arc::new(marker)),
            ..Object::default()
        });
        let rig_id = scene.objects[index].id;

        let mut ids: Vec<Option<u64>> = vec![None; images.len()];
        if use_images {
            for &picture in &wanted {
                if let Some(data) = images[picture].as_ref() {
                    scene.next_image_id += 1;
                    let id = scene.next_image_id;
                    scene.images.push((id, data.clone()));
                    ids[picture] = Some(id);
                }
            }
        }

        for part in parts {
            let mut look = part.material;
            let skinned = !part.weights.is_empty();
            look.image = part.image.and_then(|picture| ids.get(picture).copied().flatten());
            look.maps = part
                .maps
                .map(|map| map.and_then(|picture| ids.get(picture).copied().flatten()));
            let child = scene.push_object(Object {
                name: part.name,
                kind: ObjectKind::Mesh,
                mesh: Some(std::sync::Arc::new(part.mesh)),
                weights: if skinned { Some(part.weights) } else { None },
                material: look.clamped(),
                skin: if skinned { Some(rig_id) } else { None },
                ..Object::default()
            });
            scene.set_parent(child, Some(index));
        }
        scene.active_object = index;
        rig_index = Some(index);
        true
    });
    match rig_index {
        Some(index) => Ok((index, notes)),
        None => Err(String::from("The character could not be added")),
    }
}

/// Puts `image` on one of the extra maps (see `material::MapKind`) of the mesh at
    /// `index` as one undo step, and returns its id. Refused, changing nothing, for an
    /// unknown object, a locked object, an object that is not a mesh, or an image that
    /// does not fit in `budget` bytes (see `make_room_for_image`).
    pub fn set_object_map_with_budget(
        &mut self,
        index: usize,
        kind: material::MapKind,
        image: std::sync::Arc<texture::ImageData>,
        budget: usize,
    ) -> Result<u64, String> {
        match self.objects.get(index) {
            None => return Err(String::from("There is no such object")),
            Some(object) if object.locked => return Err(String::from("The object is locked")),
            Some(object) if object.kind != ObjectKind::Mesh => {
                return Err(String::from("Only a mesh can wear an image"));
            }
            Some(_) => {}
        }
        self.make_room_for_image(image.byte_len(), budget)?;
        self.next_image_id += 1;
        let id = self.next_image_id;
        self.change_with_undo(|scene| {
            scene.images.push((id, image));
            scene.objects[index].material.maps[kind.slot()] = Some(id);
            scene.prune_unused_images();
            true
        });
        Ok(id)
    }

    /// `set_object_map_with_budget` with Husk's own budget.
    pub fn set_object_map(
        &mut self,
        index: usize,
        kind: material::MapKind,
        image: std::sync::Arc<texture::ImageData>,
    ) -> Result<u64, String> {
        self.set_object_map_with_budget(index, kind, image, texture::MAX_TOTAL_BYTES)
    }

    /// Puts a whole set of pictures on the mesh at `index` as ONE undo step: `colour`
    /// (a number in `pictures`) on the base colour, and each of `maps` on its map.
    /// The extra maps the object had before go; its colour picture stays when
    /// `colour` is None. A picture used for several maps is held once. Refused,
    /// changing nothing, for an unknown, locked or non-mesh object, a set with no
    /// picture or with a number that points nowhere, or pictures that do not fit
    /// in `budget` bytes (see `make_room_for_image`).
    pub fn set_object_pictures_with_budget(
        &mut self,
        index: usize,
        pictures: Vec<std::sync::Arc<texture::ImageData>>,
        colour: Option<usize>,
        maps: Vec<(material::MapKind, usize)>,
        budget: usize,
    ) -> Result<(), String> {
        match self.objects.get(index) {
            None => return Err(String::from("There is no such object")),
            Some(object) if object.locked => return Err(String::from("The object is locked")),
            Some(object) if object.kind != ObjectKind::Mesh => {
                return Err(String::from("Only a mesh can wear an image"));
            }
            Some(_) => {}
        }
        let points_nowhere = colour
            .iter()
            .chain(maps.iter().map(|(_, picture)| picture))
            .any(|picture| *picture >= pictures.len());
        if pictures.is_empty() || points_nowhere {
            return Err(String::from("The set has no usable picture"));
        }
        let bytes: usize = pictures.iter().map(|picture| picture.byte_len()).sum();
        self.make_room_for_image(bytes, budget)?;
        self.change_with_undo(|scene| {
            let mut ids: Vec<u64> = Vec::with_capacity(pictures.len());
            for picture in pictures {
                scene.next_image_id += 1;
                ids.push(scene.next_image_id);
                scene.images.push((scene.next_image_id, picture));
            }
            let look = &mut scene.objects[index].material;
            look.maps = [None; 5];
            if let Some(picture) = colour {
                look.image = Some(ids[picture]);
            }
            for (kind, picture) in maps {
                look.maps[kind.slot()] = Some(ids[picture]);
            }
            scene.prune_unused_images();
            true
        });
        Ok(())
    }

    /// Takes the picture off one of the extra maps of the mesh at `index` as one undo
    /// step. False, changing nothing, for an unknown object, a locked object, or a
    /// map with no picture.
    pub fn clear_object_map(&mut self, index: usize, kind: material::MapKind) -> bool {
        let Some(object) = self.objects.get(index) else {
            return false;
        };
        if object.locked || object.material.maps[kind.slot()].is_none() {
            return false;
        }
        self.change_with_undo(|scene| {
            scene.objects[index].material.maps[kind.slot()] = None;
            scene.prune_unused_images();
            true
        })
    }

    /// Sets the lens of the camera at `index`. False, changing nothing, if
/// there is no such object or it is not a camera.
    pub fn set_camera(&mut self, index: usize, lens: camera::Camera) -> bool {
        match self.objects.get_mut(index) {
            Some(Object {
                kind: ObjectKind::Camera(current),
                ..
            }) => {
                *current = lens;
                true
            }
            _ => false,
        }
    }

    /// Sets the light of the object at `index`. False, changing nothing, if
    /// there is no such object or it is not a light.
    pub fn set_light(&mut self, index: usize, light: light::Light) -> bool {
        match self.objects.get_mut(index) {
            Some(Object {
                kind: ObjectKind::Light(current),
                ..
            }) => {
                *current = light;
                true
            }
            _ => false,
        }
    }

    /// The scene's lights, in list order, each with its transform: the
    /// ones the renderer shines, at most `light::MAX_LIGHTS`.
    pub fn lights(&self) -> Vec<(transform::Transform, light::Light)> {
        self.objects
            .iter()
            .enumerate()
            .filter_map(|(index, object)| match object.kind {
            ObjectKind::Light(light) => Some((self.world_transform(index), light)),
                _ => None,
            })
            .take(light::MAX_LIGHTS)
            .collect()
    }

    /// Sets every object of the scene to how its animation says it is at
    /// `time` (seconds): the pose from the pose keys, and placement, look,
    /// lens and light from the channels. Objects without keys are left as
    /// they are. Returns what the renderer needs for each object, in list
    /// order.
pub fn evaluate_at(&mut self, time: f32) -> Vec<ObjectFrame> {
    let mut frames = self.evaluate_objects_at(time);
        // A part skinned to a rig that has keys at this moment follows the rig's pose.
        for index in 0..frames.len() {
            let rig_is_keyed = self.objects[index]
                .skin
                .and_then(|id| self.index_of_id(id))
                .and_then(|rig| frames.get(rig))
                .is_some_and(|frame| frame.skinning.is_some());
            if rig_is_keyed {
                frames[index].skinning = self.skin_matrices_for(index);
            }
        }
    // Each object's own placement is relative to its parent, so the
        // drawn placement comes from the whole chain.
        for frame in frames.iter_mut() {
            frame.model = self.world_matrix(frame.index);
        }
        frames
    }

    /// Evaluates every object on its own. The model matrix in each frame is
    /// the object's own placement, before its parents are applied.
    fn evaluate_objects_at(&mut self, time: f32) -> Vec<ObjectFrame> {
    self.objects
            .iter_mut()
            .enumerate()
            .map(|(index, object)| {
                let skinning = match object
                    .timeline
                    .sample(time, object.skeleton.bones.len())
                {
                    Some(rotations) => {
                        object.pose.rotations = rotations;
                        object.pose.root_offset = object
                            .timeline
                            .sample_offset(time)
                            .unwrap_or(glam::Vec3::ZERO);
                        Some(object.pose.skinning_matrices(&object.skeleton))
                    }
                    None => None,
                };
                let placed = object.apply_channels(time);
                ObjectFrame {
                    index,
                    model: object.transform.to_matrix(),
                    material: object.material,
                    skinning,
                    placed,
                }
            })
            .collect()
    }

    /// How far a bone of the object at `object` has moved from its rest
    /// position in the current pose, in that object's own space. The
    /// identity for an unknown object or bone.
    pub fn bone_matrix(&self, object: usize, bone: usize) -> glam::Mat4 {
        let Some(object) = self.objects.get(object) else {
            return glam::Mat4::IDENTITY;
        };
        if bone >= object.skeleton.bones.len() {
            return glam::Mat4::IDENTITY;
        }
        let posed = object.pose.posed_world_matrices(&object.skeleton);
        let rest = object.skeleton.world_bind_matrices();
        posed[bone] * rest[bone].inverse()
    }

    /// The id of the object at `index`, giving it one if it has none yet.
    fn id_of(&mut self, index: usize) -> u64 {
        if self.objects[index].id == 0 {
            self.next_id += 1;
            self.objects[index].id = self.next_id;
        }
        self.objects[index].id
    }

    /// The index of the object with `id` (an id of 0 means none).
    pub fn index_of_id(&self, id: u64) -> Option<usize> {
        if id == 0 {
            return None;
        }
        self.objects.iter().position(|object| object.id == id)
    }

    /// The index of the parent of the object at `index`, if it has one.
    pub fn parent_of(&self, index: usize) -> Option<usize> {
        let link = self.objects.get(index)?.parent?;
        self.index_of_id(link.parent_id)
    }

    /// Where the object at `index` is in the scene, parents included: its
    /// own placement, then each parent's, up the chain.
    pub fn world_matrix(&self, index: usize) -> glam::Mat4 {
        let Some(object) = self.objects.get(index) else {
            return glam::Mat4::IDENTITY;
        };
        let mut matrix = object.transform.to_matrix();
        let mut current = index;
        for _ in 0..self.objects.len() {
            let (Some(parent_index), Some(link)) =
                (self.parent_of(current), self.objects[current].parent)
            else {
                break;
            };
let bone = match link.bone {
                Some(bone) => self.bone_matrix(parent_index, bone),
                None => glam::Mat4::IDENTITY,
            };
            matrix = self.objects[parent_index].transform.to_matrix() * bone * link.inverse * matrix;
            current = parent_index;
        }
        matrix
    }

    /// The object's world placement as a position, rotation and scale. An
    /// object with no parent gives its own transform exactly; with
    /// parents, any shear is dropped.
    pub fn world_transform(&self, index: usize) -> transform::Transform {
        match self.objects.get(index) {
            Some(object) if self.parent_of(index).is_none() => object.transform,
            Some(_) => transform::Transform::from_matrix(self.world_matrix(index)),
            None => transform::Transform::default(),
        }
    }

    /// Places the object at `index` at `world` in the scene, working out
    /// the local placement that gives it. False for an unknown index.
    pub fn set_world_transform(&mut self, index: usize, world: transform::Transform) -> bool {
        if index >= self.objects.len() {
            return false;
        }
        // A locked object cannot be moved.
        if self.objects[index].locked {
            return false;
        }

        let (Some(parent_index), Some(link)) = (self.parent_of(index), self.objects[index].parent)
        else {
            return self.set_transform(index, world);
        };
        let parent_world = self.world_matrix(parent_index);
let bone = match link.bone {
            Some(bone) => self.bone_matrix(parent_index, bone),
            None => glam::Mat4::IDENTITY,
        };
        let local = (parent_world * bone * link.inverse).inverse() * world.to_matrix();
        self.objects[index].transform = transform::Transform::from_matrix(local);
        true
    }

    /// Hangs the object at `child` below the object at `parent`, or frees
    /// it (`parent` None). Either way the object stays where it is in the
    /// scene. False, changing nothing, for an unknown index, an object
    /// below itself, or a parent that is itself below `child`.
pub fn set_parent(&mut self, child: usize, parent: Option<usize>) -> bool {
        self.link(child, parent, None)
    }

    /// Makes the object at `child` follow one bone of the object at
    /// `parent` through its pose, staying where it is. False, changing
    /// nothing, for an unknown object, a parent with no such bone, or a loop.
    pub fn set_parent_to_bone(&mut self, child: usize, parent: usize, bone: usize) -> bool {
        match self.objects.get(parent) {
            Some(object) if bone < object.skeleton.bones.len() => {
                self.link(child, Some(parent), Some(bone))
            }
            _ => false,
        }
    }

    fn link(&mut self, child: usize, parent: Option<usize>, bone: Option<usize>) -> bool {
    if child >= self.objects.len() {
            return false;
        }
        let world = self.world_matrix(child);
        match parent {
            None => {
                if self.objects[child].parent.is_some() {
                    self.objects[child].parent = None;
                    self.objects[child].transform = transform::Transform::from_matrix(world);
                }
                true
            }
            Some(parent) => {
                if parent >= self.objects.len() || parent == child {
                    return false;
                }
                // Walking up from the new parent must never meet the child.
                let mut above = Some(parent);
                for _ in 0..=self.objects.len() {
                    match above {
                        Some(i) if i == child => return false,
                        Some(i) => above = self.parent_of(i),
                        None => break,
                    }
                }
                let parent_id = self.id_of(parent);
                let local = self.objects[child].transform.to_matrix();
                let bone_matrix = match bone {
                    Some(bone) => self.bone_matrix(parent, bone),
                    None => glam::Mat4::IDENTITY,
                };
                let inverse =
                    (self.world_matrix(parent) * bone_matrix).inverse() * world * local.inverse();
                    self.objects[child].parent = Some(Parenting {
                    parent_id,
                    bone,
                    inverse,
                });
                    true
            }
        }
    }

    /// Whether the object at `object` hangs below the object at `ancestor`, at any depth.
    fn is_below(&self, object: usize, ancestor: usize) -> bool {
        let mut current = self.parent_of(object);
        for _ in 0..=self.objects.len() {
            match current {
                Some(i) if i == ancestor => return true,
                Some(i) => current = self.parent_of(i),
                None => return false,
            }
        }
        false
    }

    /// The skinning matrices that move the part at `index` with the pose of the
    /// rig it is bound to, in the part's own space. None for a part that is not
    /// bound, or whose rig is gone or has no bones.
    ///
    /// Ported from Blender's armature deform (armature_deform.cc,
    /// `get_armature_deform_params` and `armature_vert_task_with_mixer`): a vertex
    /// goes from the part's space into the rig's space (`target_to_armature`), is
    /// moved by the rig's bone matrices, and comes back (`armature_to_target`,
    /// which is the part's world-to-object matrix times the rig's object-to-world
    /// matrix). Doing the same to every bone matrix gives matrices that work on
    /// the part's own vertices.
    pub fn skin_matrices_for(&self, index: usize) -> Option<Vec<glam::Mat4>> {
        let rig_id = self.objects.get(index)?.skin?;
        let rig_index = self.index_of_id(rig_id)?;
        let rig = self.objects.get(rig_index)?;
        if rig.kind != ObjectKind::Rig || rig.skeleton.bones.is_empty() {
            return None;
        }
        let skinning = rig.pose.skinning_matrices(&rig.skeleton);
        let armature_to_target = self.world_matrix(index).inverse() * self.world_matrix(rig_index);
        let target_to_armature = armature_to_target.inverse();
        let moved: Vec<glam::Mat4> = skinning
            .iter()
            .map(|matrix| armature_to_target * *matrix * target_to_armature)
            .collect();
        if moved.iter().all(|matrix| matrix.is_finite()) {
            Some(moved)
        } else {
            Some(skinning)
        }
    }

    /// Binds the mesh at `child` to the rig at `rig`, as Blender's Ctrl+P >
    /// Armature Deform > With Automatic Weights does (`parent_set_with_depsgraph`
    /// in object_relations.cc): the part is parented to the rig, staying where it
    /// is, its skin is linked to the rig, and its weights are computed from the
    /// rig's bones with the vertices and the bones in the same space
    /// (`add_verts_to_dgroups` in armature_skinning.cc, which uses world space).
    /// Husk weights with its geodesic method where Blender uses heat.
    ///
    /// Refused, changing nothing, for an unknown object, a locked part, a part
    /// that is not a mesh with a shape, a part with bones of its own, a target
    /// that is not a rig with bones (127 at most), or a rig that hangs below the
    /// part. Binding a part that is bound already weights it again.
    pub fn bind_to_rig(&mut self, child: usize, rig: usize) -> Result<(), String> {
        if child == rig {
            return Err(String::from("A part cannot be bound to itself"));
        }
        let (Some(part), Some(armature)) = (self.objects.get(child), self.objects.get(rig)) else {
            return Err(String::from("There is no such object"));
        };
        if part.locked {
            return Err(String::from("The object is locked"));
        }
        if part.kind != ObjectKind::Mesh {
            return Err(String::from("Only a mesh can be bound to a rig"));
        }
        let Some(mesh) = part.mesh.clone() else {
            return Err(String::from("The object has no shape to bind"));
        };
        if mesh.positions.is_empty() {
            return Err(String::from("The object has no shape to bind"));
        }
        if !part.skeleton.bones.is_empty() {
            return Err(String::from(
                "The object has bones of its own: use Edit > Reset skeleton first",
            ));
        }
        if armature.kind != ObjectKind::Rig {
            return Err(String::from("The target is not a rig: add one with Add > Rig"));
        }
        let bone_count = armature.skeleton.bones.len();
        if bone_count == 0 {
            return Err(String::from("The rig has no bones yet"));
        }
        if bone_count >= 127 {
            return Err(String::from(
                "The rig has too many bones for the viewport (127 at most)",
            ));
        }
        if self.is_below(rig, child) {
            return Err(String::from(
                "The rig hangs below this object, so it cannot be its parent",
            ));
        }

        // The vertices go into the rig's space, where its bones are.
        let to_rig = self.world_matrix(rig).inverse() * self.world_matrix(child);
        if !to_rig.is_finite() {
            return Err(String::from("The object's size makes binding impossible"));
        }
        let rest_world = armature.skeleton.world_bind_matrices();
        let positions: Vec<[f32; 3]> = mesh
            .positions
            .iter()
            .map(|point| to_rig.transform_point3(glam::Vec3::from(*point)).to_array())
            .collect();
        let weights = crate::rig::geodesic::compute_geodesic_weights(
            &armature.skeleton,
            &rest_world,
            &positions,
            &mesh.indices,
        )
        .unwrap_or_else(|| {
            crate::rig::skinning::compute_skin_weights(
                &armature.skeleton,
                &rest_world,
                &positions,
            )
        });

        if !self.set_parent(child, Some(rig)) {
            return Err(String::from("The part cannot be parented to the rig"));
        }
        let rig_id = self.objects[rig].id;
        let part = &mut self.objects[child];
        part.weights = Some(weights);
        part.skin = Some(rig_id);
        Ok(())
    }

    /// Unbinds the part at `child` from its rig: its skin link and its weights go
    /// (they point at the rig's bones). Its parent stays, as clearing a parent
    /// is a separate step. False, changing nothing, for an unknown or locked
    /// object or one that is not bound.
    pub fn unbind_skin(&mut self, child: usize) -> bool {
        match self.objects.get_mut(child) {
            Some(object) if !object.locked && object.skin.is_some() => {
                object.skin = None;
                object.weights = None;
                true
            }
            _ => false,
        }
    }

    /// Deletes bone `bone` of the object at `index` (see `Object::remove_bone`).
    /// Objects that follow one of its bones follow the deleted bone's parent
    /// instead, or the object itself when the bone had none. False, changing
    /// nothing, for an unknown object or bone, or a locked object.
    pub fn remove_bone(&mut self, index: usize, bone: usize) -> bool {
        let Some(object) = self.objects.get_mut(index) else {
            return false;
        };
        if object.locked {
            return false;
        }
        let owner_id = object.id;
        let Some(removal) = object.remove_bone(bone) else {
            return false;
        };
        if owner_id != 0 {
            // The weights of parts skinned to this rig are renumbered with its bones.
            for other in self.objects.iter_mut() {
                if other.skin == Some(owner_id) {
                    if let Some(weights) = other.weights.as_mut() {
                        crate::rig::bone_edit::remap_weights(weights, &removal);
                    }
                }
            }
            for other in self.objects.iter_mut() {
                if let Some(link) = other.parent.as_mut() {
                    if link.parent_id == owner_id {
                        if let Some(followed) = link.bone {
                            link.bone = removal.follow(followed);
                        }
                    }
                }
            }
        }
        true
    }

/// Sets how far bone `bone` of the object at `index` may turn (see `rig::limits`),
    /// or lets it turn freely with None. The pose keeps the rotations it has: the
    /// limit holds them when the pose is drawn. False, changing nothing, for an
    /// unknown object or bone, or a locked object. It saves no undo step.
    pub fn set_bone_limit(
        &mut self,
        index: usize,
        bone: usize,
        limit: Option<crate::rig::limits::RotationLimit>,
    ) -> bool {
        match self.objects.get_mut(index) {
            Some(object) if !object.locked => match object.skeleton.bones.get_mut(bone) {
                Some(joint) => {
                    joint.limit = limit;
                    true
                }
                None => false,
            },
            _ => false,
        }
    }

    /// Moves joint `bone` of the object at `index` to `position`, in that
    /// object's own space, at rest (see `bone_edit::move_joint`). False, changing
    /// nothing, for an unknown object or joint, a locked object, or a position
    /// that is not a number.
    pub fn move_joint(&mut self, index: usize, bone: usize, position: glam::Vec3) -> bool {
        match self.objects.get_mut(index) {
            Some(object) if !object.locked => {
                crate::rig::bone_edit::move_joint(&mut object.skeleton, bone, position)
            }
            _ => false,
        }
    }

    /// Locks or unlocks the object at `index`. False, changing nothing, for
    /// an unknown index.
    pub fn set_locked(&mut self, index: usize, locked: bool) -> bool {
        match self.objects.get_mut(index) {
            Some(object) => {
                object.locked = locked;
                true
            }
            None => false,
        }
    }


        /// Adds a joint below joint `parent` of the object at `index`, in the same
    /// place as `parent`, so it can be dragged out from there (Blender's Extrude
    /// on a bone's tip). It becomes the last joint. None, changing nothing, for an
    /// unknown object or joint, or a locked object. It saves no undo step: a grab
    /// saves its own (see `begin_grab`).
    pub fn extrude_joint(&mut self, index: usize, parent: usize) -> Option<usize> {
        let object = self.objects.get_mut(index)?;
        if object.locked || parent >= object.skeleton.bones.len() {
            return None;
        }
        let name = format!("bone_{}", object.skeleton.bones.len());
        Some(object.skeleton.add_bone(&name, Some(parent), glam::Vec3::ZERO))
    }

    /// Goes back to the state saved by the last `push_undo` and forgets that
    /// step, so it cannot be redone either: the way out of a grab that was
    /// cancelled. False, changing nothing, when nothing was saved.
    pub fn cancel_last_edit(&mut self) -> bool {
        let Some(previous) = self.undo_stack.pop() else {
            return false;
        };
        self.restore(previous);
        self.last_edit = None;
        self.revision += 1;
        true
    }

    /// Mirrors joint `bone` of the object at `index`, and everything below it,
    /// across the centre of the object (see `bone_edit::symmetrize`). Returns the
    /// new joints, the copy of `bone` first. None, changing nothing, for an
    /// unknown object or joint, or a locked object. It saves no undo step.
    pub fn symmetrize_joint(&mut self, index: usize, bone: usize) -> Option<Vec<usize>> {
        let object = self.objects.get_mut(index)?;
        if object.locked {
            return None;
        }
        crate::rig::bone_edit::symmetrize(&mut object.skeleton, bone)
    }

    /// Renames bone `bone` of the object at `index` (see `bone_edit::rename_bone`).
    /// Returns the name it has now and whether that changed anything, or None,
    /// changing nothing, for an unknown object or bone, or a locked object. It
    /// saves no undo step.
    pub fn rename_bone(
        &mut self,
        index: usize,
        bone: usize,
        wanted: &str,
    ) -> Option<(String, bool)> {
        let object = self.objects.get_mut(index)?;
        if object.locked {
            return None;
        }
        crate::rig::bone_edit::rename_bone(&mut object.skeleton, bone, wanted)
    }

    /// Moves joint `bone` of the object at `index` like `move_joint` and, with
    /// `mirror` on, the joint that mirrors it too (see
    /// `bone_edit::move_joint_mirrored`). False, changing nothing, for an unknown
    /// object or joint, a locked object, or a position that is not a number.
    pub fn move_joint_mirrored(
        &mut self,
        index: usize,
        bone: usize,
        position: glam::Vec3,
        mirror: bool,
    ) -> bool {
        match self.objects.get_mut(index) {
            Some(object) if !object.locked => crate::rig::bone_edit::move_joint_mirrored(
                &mut object.skeleton,
                bone,
                position,
                mirror,
            ),
            _ => false,
        }
    }

    /// Adds the default human skeleton (see `rig::humanoid`) to the object at
    /// `index`, which must have no bones yet, `scale` times the size of the
    /// table. False, changing nothing, for an unknown object, a locked object,
    /// an object that already has bones, or a size that is not a positive
    /// number. It saves no undo step: `add_active_humanoid` does.
    pub fn add_humanoid(&mut self, index: usize, scale: f32) -> bool {
        match self.objects.get_mut(index) {
            Some(object) if !object.locked => {
                let added =
                    crate::rig::humanoid::add_default_humanoid(&mut object.skeleton, scale);
                if added {
                    object.pose.ensure_covers(&object.skeleton);
                }
                added
            }
            _ => false,
        }
    }

/// Adds the default human skeleton to the object at `index`, which must have no
/// bones yet, fitted to the landmarks `marks` (see
    /// `rig::humanoid::add_fitted_humanoid`). False, changing nothing, for an
    /// unknown object, a locked object, an object that already has bones, or
    /// landmarks that make no sense. It saves no undo step.
    pub fn add_fitted_humanoid(
        &mut self,
        index: usize,
        marks: &crate::rig::humanoid::HumanLandmarks,
    ) -> bool {
        match self.objects.get_mut(index) {
            Some(object) if !object.locked => {
                let added =
                    crate::rig::humanoid::add_fitted_humanoid(&mut object.skeleton, marks);
                if added {
                    object.pose.ensure_covers(&object.skeleton);
                }
                added
            }
            _ => false,
        }
    }

/// Adds Face Basic (the jaw and both eyes, see `rig::humanoid::add_face_basic`)
/// to the object at `index`, which must have a human body. False, changing
    /// nothing, for an unknown object, a locked object, a body with no head, neck
    /// or hips, or one that already has the face. It saves no undo step.
    pub fn add_face(&mut self, index: usize) -> bool {
        match self.objects.get_mut(index) {
            Some(object) if !object.locked => {
                let added = crate::rig::humanoid::add_face_basic(&mut object.skeleton);
                if added {
                    object.pose.ensure_covers(&object.skeleton);
                }
                added
            }
            _ => false,
        }
    }

/// Adds a head with a face (see `rig::humanoid::add_head_face`) to the object at
/// `index`, which must have no bones yet, fitted to the three clicks `marks`.
    /// False, changing nothing, for an unknown object, a locked object, an object
    /// that already has bones, or clicks that make no sense. It saves no undo step.
    pub fn add_head_face(
        &mut self,
        index: usize,
        marks: &crate::rig::humanoid::HeadLandmarks,
    ) -> bool {
        match self.objects.get_mut(index) {
            Some(object) if !object.locked => {
                let added = crate::rig::humanoid::add_head_face(&mut object.skeleton, marks);
                if added {
                    object.pose.ensure_covers(&object.skeleton);
                }
                added
            }
            _ => false,
        }
    }

/// Adds Face Full (the lips, brows, lids, cheeks and nose, see
/// `rig::humanoid::add_face_full`) to the object at `index`, which must have the
    /// jaw and eyes of Face Basic. False, changing nothing, for an unknown object,
    /// a locked object, a skeleton with no jaw and eyes, or one that already has
    /// Face Full. It saves no undo step.
    pub fn add_face_details(&mut self, index: usize) -> bool {
        match self.objects.get_mut(index) {
            Some(object) if !object.locked => {
                let added = crate::rig::humanoid::add_face_full(&mut object.skeleton);
                if added {
                    object.pose.ensure_covers(&object.skeleton);
                }
                added
            }
            _ => false,
        }
    }


/// Adds the twist joints of both forearms (see `rig::humanoid::add_forearm_twist`)
/// to the object at `index`, which must have a human body. False, changing
    /// nothing, for an unknown object, a locked object, a body without lower arms
    /// and hands, or one that already has them. It saves no undo step.
    pub fn add_forearm_twist(&mut self, index: usize) -> bool {
        match self.objects.get_mut(index) {
            Some(object) if !object.locked => {
                let added = crate::rig::humanoid::add_forearm_twist(&mut object.skeleton);
                if added {
                    object.pose.ensure_covers(&object.skeleton);
                }
                added
            }
            _ => false,
        }
    }


/// Adds the fingers of both hands (see `rig::humanoid::add_fingers`) to the
/// object at `index`, which must have a human body. False, changing nothing, for
    /// an unknown object, a locked object, a body without arms and hands, or one
    /// that already has fingers. It saves no undo step.
    pub fn add_fingers(&mut self, index: usize) -> bool {
        match self.objects.get_mut(index) {
            Some(object) if !object.locked => {
                let added = crate::rig::humanoid::add_fingers(&mut object.skeleton);
                if added {
                    object.pose.ensure_covers(&object.skeleton);
                }
                added
            }
            _ => false,
        }
    }

    /// Locks every object except the active one, which is unlocked: the
    /// "work on this one only" switch.
    pub fn lock_all_except_active(&mut self) {
        // This cannot fail, so it saves the state for undo itself.
        self.push_undo(None);
        let keep = self.active_object;
        for (index, object) in self.objects.iter_mut().enumerate() {
            object.locked = index != keep;
        }
    }

    /// Unlocks every object.
    pub fn unlock_all(&mut self) {
        // This cannot fail, so it saves the state for undo itself.
        self.push_undo(None);
      for object in self.objects.iter_mut() {
            object.locked = false;
        }
    }

    /// For each object, in list order, whether it is locked.
    pub fn locks(&self) -> Vec<bool> {
        self.objects.iter().map(|object| object.locked).collect()
    }

    /// What the measuring guides need to know to move the active object: the box
    /// round it where it is, where it is, and the boxes round the other meshes
    /// (not the ones that hang below it). None for a locked object or one with no
    /// shape.
    pub fn guide_boxes(&self) -> Option<(guides::Aabb, glam::Vec3, Vec<guides::Aabb>)> {
        let active = self.active_object;
        if self.objects.get(active)?.locked {
            return None;
        }
        let box_of = |index: usize| -> Option<guides::Aabb> {
            let object = self.objects.get(index)?;
            if object.kind != ObjectKind::Mesh {
                return None;
            }
            let mesh = object.mesh.as_ref()?;
            let world = self.world_matrix(index);
            guides::Aabb::from_points(
                mesh.positions
                    .iter()
                    .map(|point| world.transform_point3(glam::Vec3::from(*point))),
            )
        };
        let own = box_of(active)?;
        let here = self.world_transform(active).translation;
        let others: Vec<guides::Aabb> = (0..self.objects.len())
            .filter(|&index| index != active && !self.is_below(index, active))
            .filter_map(box_of)
            .take(64)
            .collect();
        Some((own, here, others))
    }

    /// The index of the scene camera: the first camera in the list, which
    /// is the one the viewport looks through in camera view.
    pub fn first_camera(&self) -> Option<usize> {
        self.objects
            .iter()
            .position(|object| matches!(object.kind, ObjectKind::Camera(_)))
    }
}

/// The longest side of the box around a mesh, or 1 for a mesh with no points.
fn mesh_size(mesh: &crate::geometry::mesh::MeshData) -> f32 {
    let mut low = glam::Vec3::splat(f32::MAX);
    let mut high = glam::Vec3::splat(f32::MIN);
    for position in &mesh.positions {
        let point = glam::Vec3::from(*position);
        low = low.min(point);
        high = high.max(point);
    }
    if low.x > high.x {
        1.0
    } else {
        (high - low).max_element()
    }
}

pub fn active_after_removal(active: usize, removed: usize) -> usize {
    if active == removed {
        0
    } else if active > removed {
        active - 1
    } else {
        active
    }
}

/// The whole project: a list of scenes, and which one is open.
pub struct Project {
    pub scenes: Vec<Scene>,
        pub active_scene: usize,
    /// The mode the active object is being worked in. It belongs to the object
    /// whose id is `mode_object`, and is read through `mode::active_mode`, which
    /// checks both. Working state: not saved in a project file, not part of undo.
    pub mode: mode::ObjectMode,
    /// The id of the object `mode` was set on.
    pub mode_object: u64,
}

/// A lock that keeps working after a panic. A std `Mutex` is "poisoned" when
/// a thread panics while holding it, and from then on every `lock()` fails,
/// so one failed call would make every later call fail too and the whole
/// program would look dead. This one hands the data back anyway, so a single
/// failed call stays a single failed call. (The data may be half-changed by
/// the call that panicked, which is the lesser problem.)
///
/// `lock` returns a `Result` that can never be an error, so `.lock().unwrap()`
/// calls keep working and can no longer panic.
pub struct RecoveringMutex<T> {
    inner: Mutex<T>,
}

impl<T> RecoveringMutex<T> {
    pub const fn new(value: T) -> Self {
        Self {
            inner: Mutex::new(value),
        }
    }

    /// Waits for the lock.
    pub fn lock(&self) -> Result<MutexGuard<'_, T>, std::convert::Infallible> {
        Ok(self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()))
    }

    /// Takes the lock if it is free right now, or None if someone holds it.
    pub fn try_lock(&self) -> Option<MutexGuard<'_, T>> {
        match self.inner.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }
}

static PROJECT: RecoveringMutex<Project> = RecoveringMutex::new(Project {
    scenes: Vec::new(),
    active_scene: 0,
    mode: mode::ObjectMode::Object,
    mode_object: 0,
});

/// Holds the project lock and gives access to the active object.
/// Never call another function that calls `active_object()` while you
/// hold one of these: the lock is not reentrant and it would deadlock.
pub struct ActiveObject {
    guard: MutexGuard<'static, Project>,
}

impl Deref for ActiveObject {
    type Target = Object;

    fn deref(&self) -> &Object {
        let scene = &self.guard.scenes[self.guard.active_scene];
        &scene.objects[scene.active_object]
    }
}

impl DerefMut for ActiveObject {
    fn deref_mut(&mut self) -> &mut Object {
        let scene_index = self.guard.active_scene;
        let scene = &mut self.guard.scenes[scene_index];
        let object_index = scene.active_object;
        &mut scene.objects[object_index]
    }
}

/// Locks the project and returns its active object. The first call
/// creates the one scene with one object that exists today.
pub fn active_object() -> ActiveObject {
    let mut guard = PROJECT.lock().unwrap();
    if guard.scenes.is_empty() {
        guard.scenes.push(Scene::default());
        guard.active_scene = 0;
    }
    let scene_index = guard.active_scene;
    let scene = &mut guard.scenes[scene_index];
    if scene.objects.is_empty() {
     scene.push_object(Object::default());
        scene.active_object = 0;
    }
    ActiveObject { guard }

    }
pub fn add_object(
    base: &str,
    transform: transform::Transform,
    material: material::Material,
    kind: ObjectKind,
) -> usize {
    let mut guard = PROJECT.lock().unwrap();
    if guard.scenes.is_empty() {
        guard.scenes.push(Scene::default());
        guard.active_scene = 0;
    }
    let scene_index = guard.active_scene;
    let scene = &mut guard.scenes[scene_index];
    if scene.objects.is_empty() {
        scene.push_object(Object::default());
        scene.active_object = 0;
    }
    scene.push_undo(None);
    let index = scene.objects.len();
    scene.push_object(Object {
    name: format!("{base} {index}"),
        transform,
        material,
        kind,
        ..Object::default()
    });
    index
}

/// Makes `index` the active object of the active scene, the one the tools
/// act on. Returns false, changing nothing, if there is no such object.
pub fn set_active_object(index: usize) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return false;
    };
    if index >= scene.objects.len() {
        return false;
    }
        let changed = scene.active_object != index;
    scene.active_object = index;
    // Picking another object leaves the mode.
    if changed {
        guard.mode = mode::ObjectMode::Object;
    }
    true
}

/// Removes the active object of the active scene (see `Scene::remove_object`
/// for what cannot be removed). Returns the index that was removed.
pub fn remove_active_object() -> Option<usize> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let index = scene.active_object;
    if scene.change_with_undo(|scene| scene.remove_object(index)) {
    Some(index)
    } else {
        None
    }
}

/// Gives the object at `index` its mesh (see `Scene::set_mesh`). False,
/// changing nothing, for an unknown index.
pub fn set_object_mesh(
    index: usize,
    mesh: std::sync::Arc<crate::geometry::mesh::MeshData>,
) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    match guard.scenes.get_mut(scene_index) {
        Some(scene) => scene.set_mesh(index, mesh),
        None => false,
    }
}

/// Saves the active scene's objects for undo (see `Scene::push_undo`).
pub fn push_undo(kind: Option<&'static str>) {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    if let Some(scene) = guard.scenes.get_mut(scene_index) {
        scene.push_undo(kind);
    }
}

/// Goes back to the last saved state of the active scene.
pub fn undo() -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    guard.scenes.get_mut(scene_index).map_or(false, |scene| scene.undo())
}

/// Goes forward again after an undo.
pub fn redo() -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    guard.scenes.get_mut(scene_index).map_or(false, |scene| scene.redo())
}

/// What the renderer needs to draw every object of the active scene again
/// from scratch, and the index of the active one.
pub fn draw_states() -> (Vec<DrawState>, usize) {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    match guard.scenes.get_mut(scene_index) {
        Some(scene) => (scene.draw_states(), scene.active_object),
        None => (Vec::new(), 0),
    }
}

/// What Ctrl+C keeps: a copy of the object and where it was in the scene.
static CLIPBOARD: RecoveringMutex<Option<(Object, transform::Transform)>> =
    RecoveringMutex::new(None);

/// Duplicates the active object of the active scene beside itself and makes
/// the copy the active one. Returns the copy's index.
pub fn duplicate_active() -> Option<usize> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let active = scene.active_object;
    scene.duplicate_object(active)
}

/// Copies the active object to the clipboard. False, changing nothing, when
/// it has no mesh to copy.
pub fn copy_active() -> bool {
    let copied = {
        let guard = PROJECT.lock().unwrap();
        let Some(scene) = guard.scenes.get(guard.active_scene) else {
            return false;
        };
        let active = scene.active_object;
        scene
            .objects
            .get(active)
            .filter(|object| object.mesh.is_some())
            .map(|object| (object.clone(), scene.world_transform(active)))
    };
    match copied {
        Some(entry) => {
            *CLIPBOARD.lock().unwrap() = Some(entry);
            true
        }
        None => false,
    }
}

/// Pastes the clipboard into the active scene as a new object and makes it
/// the active one. Returns its index, or None when the clipboard is empty.
pub fn paste() -> Option<usize> {
    let (source, world) = CLIPBOARD.lock().unwrap().clone()?;
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    scene.add_copy(&source, world)
}


/// Writes the recovery copy if the scene changed since the last one. Returns
/// whether it wrote one.
pub fn autosave_if_changed() -> Result<bool, String> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return Ok(false);
    };
    if scene.revision == scene.autosaved_revision {
        return Ok(false);
    }
    crate::project::recovery::write_recovery(scene)?;
    scene.autosaved_revision = scene.revision;
    Ok(true)
}

/// Starts a fresh, empty scene, as at start-up: one empty object called Model.
pub fn reset_scene() {
    let mut scene = Scene::default();
    scene.push_object(Object {
        name: String::from("Model"),
        ..Object::default()
    });
    replace_scene(scene);
}

/// Whether the scene has changes that are not in a saved project file.
pub fn has_unsaved_changes() -> bool {
    let guard = PROJECT.lock().unwrap();
    guard
        .scenes
        .get(guard.active_scene)
        .is_some_and(|scene| scene.revision != scene.saved_revision)
}

/// Marks the scene as having unsaved changes, as for work recovered from a
/// recovery copy that is not in any project file yet.
pub fn mark_unsaved() {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    if let Some(scene) = guard.scenes.get_mut(scene_index) {
        scene.revision += 1;
    }
}

/// Notes that the scene was just saved, so no recovery copy is needed until it
/// changes again.
pub fn mark_saved() {
    {
        let mut guard = PROJECT.lock().unwrap();
        let scene_index = guard.active_scene;
        if let Some(scene) = guard.scenes.get_mut(scene_index) {
            scene.saved_revision = scene.revision;
        }
    }
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    if let Some(scene) = guard.scenes.get_mut(scene_index) {
        scene.autosaved_revision = scene.revision;
    }
}

/// Runs `read` on the active scene while holding the project lock. None when
/// there is no scene.
pub fn with_scene<R>(read: impl FnOnce(&Scene) -> R) -> Option<R> {
    let guard = PROJECT.lock().unwrap();
    guard.scenes.get(guard.active_scene).map(read)
}

/// Replaces the active scene with `scene`, as opening a project does. The
/// undo history goes with the old scene.
pub fn replace_scene(scene: Scene) {
    let mut guard = PROJECT.lock().unwrap();
    if guard.scenes.is_empty() {
        guard.scenes.push(scene);
        guard.active_scene = 0;
    } else {
        let index = guard.active_scene;
        guard.scenes[index] = scene;
        // A new scene's objects have new ids, so the old mode is over.
        guard.mode = mode::ObjectMode::Object;
    }
}

/// Locks or unlocks the object at `index` (see `Scene::set_locked`).
pub fn set_object_locked(index: usize, locked: bool) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    match guard.scenes.get_mut(scene_index) {
    Some(scene) => scene.change_with_undo(|scene| scene.set_locked(index, locked)),
        None => false,
    }
}

/// Locks every object of the active scene except the active one.
pub fn lock_all_except_active() {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    if let Some(scene) = guard.scenes.get_mut(scene_index) {
        scene.lock_all_except_active();
    }
}

/// Unlocks every object of the active scene.
pub fn unlock_all() {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    if let Some(scene) = guard.scenes.get_mut(scene_index) {
        scene.unlock_all();
    }
}

/// For each object of the active scene, in list order, whether it is locked.
pub fn object_locks() -> Vec<bool> {
    let guard = PROJECT.lock().unwrap();
    guard
        .scenes
        .get(guard.active_scene)
        .map_or_else(Vec::new, |scene| scene.locks())
}

/// Whether the active object is locked.
pub fn active_locked() -> bool {
    let guard = PROJECT.lock().unwrap();
    guard.scenes.get(guard.active_scene).map_or(false, |scene| {
        scene
            .objects
            .get(scene.active_object)
            .map_or(false, |object| object.locked)
    })
}



/// Whether the active object's skin is blended with dual quaternions.
pub fn active_preserve_volume() -> bool {
    let guard = PROJECT.lock().unwrap();
    guard.scenes.get(guard.active_scene).map_or(false, |scene| {
        scene
            .objects
            .get(scene.active_object)
            .map_or(false, |object| object.preserve_volume)
    })
}

/// Switches dual quaternion skinning on or off for the active object, as one
/// undo step. Returns the index of the object that changed, or None, changing
/// nothing, when there is no such object or it already has this setting.
pub fn set_active_preserve_volume(enabled: bool) -> Option<usize> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let index = scene.active_object;
    if scene.objects.get(index)?.preserve_volume == enabled {
        return None;
    }
    scene.push_undo(None);
    scene.objects[index].preserve_volume = enabled;
    Some(index)
}

/// The skinning matrices of every part bound to a rig, as (index, matrices), for
/// the renderer (see `Scene::skin_matrices_for`).
pub fn bound_skinning() -> Vec<(usize, Vec<glam::Mat4>)> {
    let guard = PROJECT.lock().unwrap();
    match guard.scenes.get(guard.active_scene) {
        Some(scene) => (0..scene.objects.len())
            .filter_map(|index| scene.skin_matrices_for(index).map(|matrices| (index, matrices)))
            .collect(),
        None => Vec::new(),
    }
}

/// Binds the mesh at `child` to the rig at `rig` as one undo step (see
/// `Scene::bind_to_rig` for what is refused and why).
pub fn bind_object_to_rig(child: usize, rig: usize) -> Result<(), String> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return Err(String::from("There is no scene"));
    };
    let mut failure: Option<String> = None;
    scene.change_with_undo(|scene| match scene.bind_to_rig(child, rig) {
        Ok(()) => true,
        Err(reason) => {
            failure = Some(reason);
            false
        }
    });
    match failure {
        Some(reason) => Err(reason),
        None => Ok(()),
    }
}

/// Unbinds the part at `child` from its rig as one undo step (see
/// `Scene::unbind_skin`). False, changing nothing, when it cannot be unbound.
pub fn unbind_object_skin(child: usize) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    match guard.scenes.get_mut(scene_index) {
        Some(scene) => scene.change_with_undo(|scene| scene.unbind_skin(child)),
        None => false,
    }
}

/// For each object, in list order, what it is: "mesh", "rig", "camera" or "light".
pub fn object_kinds() -> Vec<&'static str> {
    let guard = PROJECT.lock().unwrap();
    match guard.scenes.get(guard.active_scene) {
        Some(scene) => scene
            .objects
            .iter()
            .map(|object| match object.kind {
                ObjectKind::Mesh => "mesh",
                ObjectKind::Rig => "rig",
                ObjectKind::Camera(_) => "camera",
                ObjectKind::Light(_) => "light",
            })
            .collect(),
        None => Vec::new(),
    }
}

/// For each object, in list order, the index of the rig it is bound to, if any.
pub fn object_skins() -> Vec<Option<usize>> {
    let guard = PROJECT.lock().unwrap();
    match guard.scenes.get(guard.active_scene) {
        Some(scene) => scene
            .objects
            .iter()
            .map(|object| object.skin.and_then(|id| scene.index_of_id(id)))
            .collect(),
        None => Vec::new(),
    }
}

/// Deletes a bone of the active object as one undo step (see
/// `Scene::remove_bone`). False, changing nothing, when it cannot be deleted.
pub fn remove_active_bone(bone: usize) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    match guard.scenes.get_mut(scene_index) {
        Some(scene) => {
            let index = scene.active_object;
            scene.change_with_undo(|scene| scene.remove_bone(index, bone))
        }
        None => false,
    }
}

/// Sets how far a bone of the active object may turn (see `Scene::set_bone_limit`),
/// or frees it with None. Typing or scrubbing numbers in quick succession is one
/// undo step, and a limit the bone already has saves none. False, changing nothing,
/// for an unknown bone or a locked object.
pub fn set_active_bone_limit(
    bone: usize,
    limit: Option<crate::rig::limits::RotationLimit>,
) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return false;
    };
    let index = scene.active_object;
    let Some(current) = scene
        .objects
        .get(index)
        .filter(|object| !object.locked)
        .and_then(|object| object.skeleton.bones.get(bone))
        .map(|joint| joint.limit)
    else {
        return false;
    };
    if current == limit {
        return true;
    }
    scene.push_undo(Some("limit"));
    scene.set_bone_limit(index, bone, limit)
}

/// Moves a joint of the active object (see `Scene::move_joint`). A drag that
/// moves the same joint many times in a row is one undo step.
pub fn move_active_joint(bone: usize, position: glam::Vec3, mirror: bool) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return false;
    };
    let index = scene.active_object;
    let editable = scene
        .objects
        .get(index)
        .is_some_and(|object| !object.locked && bone < object.skeleton.bones.len())
        && position.is_finite();
    if editable {
        scene.push_undo(Some("joint"));
    }
    scene.move_joint_mirrored(index, bone, position, mirror)
    }

/// Starts a grab (Blender's G, or E after an extrude): saves ONE undo step for
/// everything the grab does, so cancelling it (see `cancel_grab`) takes the
/// whole grab back. False, changing nothing, when the active object cannot be
/// edited.
pub fn begin_grab() -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return false;
    };
    let editable = scene
        .objects
        .get(scene.active_object)
        .is_some_and(|object| !object.locked);
    if editable {
        scene.push_undo(None);
    }
    editable
}

/// Adds a joint below `parent` of the active object (see
/// `Scene::extrude_joint`). Call `begin_grab` first: this saves no undo step
/// of its own.
pub fn extrude_active_joint(parent: usize) -> Option<usize> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let index = scene.active_object;
    scene.extrude_joint(index, parent)
}

/// Moves a joint of the active object like `move_active_joint`, but saves no
/// undo step: a grab saved its one step when it began.
pub fn move_active_joint_quietly(bone: usize, position: glam::Vec3, mirror: bool) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return false;
    };
    let index = scene.active_object;
    scene.move_joint_mirrored(index, bone, position, mirror)
}

/// Takes back everything since `begin_grab`. False, changing nothing, when
/// nothing was saved.
pub fn cancel_grab() -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    guard
        .scenes
        .get_mut(scene_index)
        .map_or(false, |scene| scene.cancel_last_edit())
}

/// Mirrors a joint of the active object and everything below it as one undo
/// step (see `Scene::symmetrize_joint`). Returns the new joints, the copy of
/// `bone` first, or None, changing nothing, when it cannot be done.
pub fn symmetrize_active_bone(bone: usize) -> Option<Vec<usize>> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let index = scene.active_object;
    let mut made: Option<Vec<usize>> = None;
    scene.change_with_undo(|scene| {
        made = scene.symmetrize_joint(index, bone);
        made.is_some()
    });
    made
}

/// Renames a bone of the active object as one undo step (see
/// `Scene::rename_bone`); a name that changes nothing saves no step. Returns the
/// name the bone has now, or None, changing nothing, when it cannot be done.
pub fn rename_active_bone(bone: usize, wanted: &str) -> Option<String> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let index = scene.active_object;
    let mut given: Option<String> = None;
    scene.change_with_undo(|scene| match scene.rename_bone(index, bone, wanted) {
        Some((name, changed)) => {
            given = Some(name);
            changed
        }
        None => false,
    });
    given
}

/// Adds the default human skeleton to the active object as one undo step (see
/// `Scene::add_humanoid` for what is refused). False, changing nothing, when it
/// cannot be added.
pub fn add_active_humanoid(scale: f32) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return false;
    };
    let index = scene.active_object;
    scene.change_with_undo(|scene| scene.add_humanoid(index, scale))
}

/// Adds the default human skeleton, fitted to `marks`, to the active object as
/// one undo step (see `Scene::add_fitted_humanoid` for what is refused). False,
/// changing nothing, when it cannot be added.
pub fn add_active_fitted_humanoid(marks: crate::rig::humanoid::HumanLandmarks) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return false;
    };
    let index = scene.active_object;
    scene.change_with_undo(|scene| scene.add_fitted_humanoid(index, &marks))
}

/// Adds Face Basic to the active object as one undo step (see `Scene::add_face`
/// for what is refused). False, changing nothing, when it cannot be added.
pub fn add_active_face() -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return false;
    };
    let index = scene.active_object;
    scene.change_with_undo(|scene| scene.add_face(index))
}


/// Adds a head with a face, fitted to `marks`, to the active object as one undo
/// step (see `Scene::add_head_face` for what is refused). False, changing
/// nothing, when it cannot be added.
pub fn add_active_head_face(marks: crate::rig::humanoid::HeadLandmarks) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return false;
    };
    let index = scene.active_object;
    scene.change_with_undo(|scene| scene.add_head_face(index, &marks))
}


/// Adds Face Full to the active object as one undo step (see
/// `Scene::add_face_details` for what is refused). False, changing nothing, when
/// it cannot be added.
pub fn add_active_face_details() -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return false;
    };
    let index = scene.active_object;
    scene.change_with_undo(|scene| scene.add_face_details(index))
}


/// Adds the forearm twist joints to the active object as one undo step (see
/// `Scene::add_forearm_twist` for what is refused). False, changing nothing, when
/// they cannot be added.
pub fn add_active_forearm_twist() -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return false;
    };
    let index = scene.active_object;
    scene.change_with_undo(|scene| scene.add_forearm_twist(index))
}


/// Adds the fingers to the active object as one undo step (see
/// `Scene::add_fingers` for what is refused). False, changing nothing, when they
/// cannot be added.
pub fn add_active_fingers() -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return false;
    };
    let index = scene.active_object;
    scene.change_with_undo(|scene| scene.add_fingers(index))
}

/// Whether the active object is a rig.
pub fn active_is_rig() -> bool {
    let guard = PROJECT.lock().unwrap();
    guard.scenes.get(guard.active_scene).map_or(false, |scene| {
        scene
            .objects
            .get(scene.active_object)
            .map_or(false, |object| object.kind == ObjectKind::Rig)
    })
}

/// The active object's index and transform.
pub fn active_transform() -> (usize, transform::Transform) {
    let guard = PROJECT.lock().unwrap();
    match guard.scenes.get(guard.active_scene) {
        Some(scene) => {
            let transform = scene
                .objects
                .get(scene.active_object)
                .map_or_else(transform::Transform::default, |_| {
                    scene.world_transform(scene.active_object)
                });
                (scene.active_object, transform)
        }
        None => (0, transform::Transform::default()),
    }
}

/// Sets the active object's transform (see `Scene::set_transform` for
/// what is refused). Returns the index of the object that was changed.
pub fn set_active_transform(transform: transform::Transform) -> Option<usize> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let index = scene.active_object;
    let editable = scene.objects.get(index).is_some_and(|object| !object.locked);
    if editable {
        scene.push_undo(Some("transform"));
    }
    if scene.set_world_transform(index, transform) {
    Some(index)
    } else {
        None
    }
}

/// Unwraps the active object (see `Scene::unwrap_object`).
pub fn unwrap_active_object(method: crate::geometry::unwrap::Unwrap) -> Result<usize, String> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard
        .scenes
        .get_mut(scene_index)
        .ok_or_else(|| String::from("There is no scene"))?;
    let index = scene.active_object;
    scene.unwrap_object(index, method)
}

/// The active object's index and material.
pub fn active_material() -> (usize, material::Material) {
    let guard = PROJECT.lock().unwrap();
    match guard.scenes.get(guard.active_scene) {
        Some(scene) => {
            let material = scene
                .objects
                .get(scene.active_object)
                .map_or_else(material::Material::default, |object| object.material);
            (scene.active_object, material)
        }
        None => (0, material::Material::default()),
    }
}

/// Sets the active object's material. Returns the index of the object
/// that was changed.
pub fn set_active_material(material: material::Material) -> Option<usize> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let index = scene.active_object;
    scene.push_undo(Some("material"));
    if scene.set_material(index, material) {
    Some(index)
    } else {
        None
    }
}

/// Puts `image` on the active object as one undo step (see
/// `Scene::set_object_image`). Returns the object's index and the image's id.
pub fn set_active_object_image(
    image: std::sync::Arc<texture::ImageData>,
) -> Result<(usize, u64), String> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard
        .scenes
        .get_mut(scene_index)
        .ok_or_else(|| String::from("There is no scene"))?;
    let index = scene.active_object;
    let id = scene.set_object_image(index, image)?;
    Ok((index, id))
}

/// Takes the image off the active object as one undo step. Returns the object's
/// index, or None, changing nothing, when there was no image to take off.
pub fn clear_active_object_image() -> Option<usize> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let index = scene.active_object;
    if scene.clear_object_image(index) {
        Some(index)
    } else {
        None
    }
}

/// Sets how the active mesh's image is repeated (`tiling`) and slid (`offset`),
/// both held inside their range. Typing or scrubbing in quick succession is one
/// undo step. Returns the object's index, or None, changing nothing, for a locked
/// object or one that is not a mesh.
pub fn set_active_object_mapping(tiling: [f32; 2], offset: [f32; 2]) -> Option<usize> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let index = scene.active_object;
    let editable = scene
        .objects
        .get(index)
        .is_some_and(|object| !object.locked && object.kind == ObjectKind::Mesh);
    if !editable {
        return None;
    }
    scene.push_undo(Some("mapping"));
    let mut material = scene.objects[index].material;
    material.tiling = tiling;
    material.offset = offset;
    scene.set_material(index, material.clamped());
    Some(index)
}

/// Puts `image` on one of the active object's extra maps as one undo step (see
/// `Scene::set_object_map`). Returns the object's index and the image's id.
pub fn set_active_object_map(
    kind: material::MapKind,
    image: std::sync::Arc<texture::ImageData>,
) -> Result<(usize, u64), String> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard
        .scenes
        .get_mut(scene_index)
        .ok_or_else(|| String::from("There is no scene"))?;
    let index = scene.active_object;
    let id = scene.set_object_map(index, kind, image)?;
    Ok((index, id))
}

/// Takes the picture off one of the active object's extra maps as one undo step.
/// Returns the object's index, or None, changing nothing, when there was none.
pub fn clear_active_object_map(kind: material::MapKind) -> Option<usize> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let index = scene.active_object;
    if scene.clear_object_map(index, kind) {
        Some(index)
    } else {
        None
    }
}

/// Sets how strong the active mesh's normal map is and the colour it glows with
/// (held inside their ranges). Typing or scrubbing in quick succession is one undo
/// step. Returns the object's index, or None, changing nothing, for a locked object
/// or one that is not a mesh.
pub fn set_active_object_map_values(normal_strength: f32, emissive: [f32; 3]) -> Option<usize> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let index = scene.active_object;
    let editable = scene
        .objects
        .get(index)
        .is_some_and(|object| !object.locked && object.kind == ObjectKind::Mesh);
    if !editable {
        return None;
    }
    scene.push_undo(Some("map_values"));
    let mut look = scene.objects[index].material;
    look.normal_strength = normal_strength;
    look.emissive = emissive;
    scene.set_material(index, look.clamped());
    Some(index)
}

/// Puts a whole set of pictures on the active object as one undo step (see
/// `Scene::set_object_pictures_with_budget`), with Husk's own picture memory
/// budget. Returns the object's index.
pub fn set_active_object_pictures(
    pictures: Vec<std::sync::Arc<texture::ImageData>>,
    colour: Option<usize>,
    maps: Vec<(material::MapKind, usize)>,
) -> Result<usize, String> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard
        .scenes
        .get_mut(scene_index)
        .ok_or_else(|| String::from("There is no scene"))?;
    let index = scene.active_object;
    scene.set_object_pictures_with_budget(index, pictures, colour, maps, texture::MAX_TOTAL_BYTES)?;
    Ok(index)
}


/// Sets the colour tint, the roughness and the metalness of the active mesh
/// WITHOUT saving an undo step of its own: call it right after a picture set went
/// on (see `set_active_object_pictures`), so that one undo takes both back. A
/// generated texture needs a white tint (the picture has the colour), a roughness
/// of 1 (the roughness map has the finish) and no metal. Returns the object's
/// index, or None for a locked object or one that is not a mesh.
pub fn set_active_object_finish(
    base_color: [f32; 3],
    roughness: f32,
    metalness: f32,
) -> Option<usize> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let scene = guard.scenes.get_mut(scene_index)?;
    let index = scene.active_object;
    let object = scene.objects.get_mut(index)?;
    if object.locked || object.kind != ObjectKind::Mesh {
        return None;
    }
    let mut look = object.material;
    look.base_color = base_color;
    look.roughness = roughness;
    look.metalness = metalness;
    object.material = look.clamped();
    Some(index)
}

/// Adds a rigged character to the active scene (see
/// `Scene::import_rigged_character`), with Husk's own picture memory budget.
/// Returns the rig's index and what the user should be told.
pub fn import_rigged_character(
    name: &str,
    skeleton: Skeleton,
    parts: Vec<ImportedPart>,
    images: &[Option<std::sync::Arc<texture::ImageData>>],
) -> Result<(usize, Vec<String>), String> {
    let mut guard = PROJECT.lock().unwrap();
    if guard.scenes.is_empty() {
        guard.scenes.push(Scene::default());
        guard.active_scene = 0;
    }
    let scene_index = guard.active_scene;
    let result = {
        let scene = &mut guard.scenes[scene_index];
        scene.import_rigged_character(name, skeleton, parts, images, texture::MAX_TOTAL_BYTES)
    };
    if result.is_ok() {
        // A new active object leaves the mode, as picking another object does.
        guard.mode = mode::ObjectMode::Object;
    }
    result
}

/// The active object's lens, if the active object is a camera.
pub fn active_camera() -> Option<camera::Camera> {
    let guard = PROJECT.lock().unwrap();
    let scene = guard.scenes.get(guard.active_scene)?;
    match scene.objects.get(scene.active_object)?.kind {
        ObjectKind::Camera(lens) => Some(lens),
        ObjectKind::Mesh | ObjectKind::Light(_) | ObjectKind::Rig => None,

    }
}

/// Sets the active object's lens. False, changing nothing, if the active
/// object is not a camera.
pub fn set_active_camera(lens: camera::Camera) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    match guard.scenes.get_mut(scene_index) {
        Some(scene) => {
            let index = scene.active_object;
            scene.set_camera(index, lens)
        }
        None => false,
    }
}

/// The scene camera's placement and lens, if the scene has a camera.
pub fn scene_camera() -> Option<(transform::Transform, camera::Camera)> {
    let guard = PROJECT.lock().unwrap();
    let scene = guard.scenes.get(guard.active_scene)?;
    let object = scene.objects.get(scene.first_camera()?)?;
    match object.kind {
    ObjectKind::Camera(lens) => {
            Some((scene.world_transform(scene.first_camera()?), lens))
        }
        ObjectKind::Mesh | ObjectKind::Light(_) | ObjectKind::Rig => None,
    }
}

/// The active object's light, if the active object is a light.
pub fn active_light() -> Option<light::Light> {
    let guard = PROJECT.lock().unwrap();
    let scene = guard.scenes.get(guard.active_scene)?;
    match scene.objects.get(scene.active_object)?.kind {
        ObjectKind::Light(light) => Some(light),
        ObjectKind::Mesh | ObjectKind::Camera(_) | ObjectKind::Rig => None,

    }
}

/// Sets the active object's light. False, changing nothing, if the active
/// object is not a light.
pub fn set_active_light(light: light::Light) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    match guard.scenes.get_mut(scene_index) {
        Some(scene) => {
            let index = scene.active_object;
            scene.set_light(index, light)
        }
        None => false,
    }
}

/// The active scene's lights and where they are (see `Scene::lights`).
pub fn scene_lights() -> Vec<(transform::Transform, light::Light)> {
    let guard = PROJECT.lock().unwrap();
    guard
        .scenes
        .get(guard.active_scene)
        .map_or_else(Vec::new, |scene| scene.lights())
}

/// Every object's world placement, in list order (parents included).
pub fn world_matrices() -> Vec<glam::Mat4> {
    let guard = PROJECT.lock().unwrap();
    match guard.scenes.get(guard.active_scene) {
        Some(scene) => (0..scene.objects.len())
            .map(|index| scene.world_matrix(index))
            .collect(),
        None => Vec::new(),
    }
}

/// Hangs one object below another, or frees it (see `Scene::set_parent`).
pub fn set_parent(child: usize, parent: Option<usize>) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    match guard.scenes.get_mut(scene_index) {
    Some(scene) => scene.change_with_undo(|scene| scene.set_parent(child, parent)),
        None => false,
    }
}

/// Makes one object follow a bone of another (see `Scene::set_parent_to_bone`).
pub fn set_parent_to_bone(child: usize, parent: usize, bone: usize) -> bool {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    match guard.scenes.get_mut(scene_index) {
    Some(scene) => scene.change_with_undo(|scene| scene.set_parent_to_bone(child, parent, bone)),
        None => false,
    }
}

/// For each object, in list order, the bone of its parent that it follows,
/// if any.
pub fn object_bone_parents() -> Vec<Option<usize>> {
    let guard = PROJECT.lock().unwrap();
    match guard.scenes.get(guard.active_scene) {
        Some(scene) => scene
            .objects
            .iter()
            .map(|object| object.parent.and_then(|link| link.bone))
            .collect(),
        None => Vec::new(),
    }
}

/// For each object, in list order, the index of its parent.
pub fn object_parents() -> Vec<Option<usize>> {
    let guard = PROJECT.lock().unwrap();
    match guard.scenes.get(guard.active_scene) {
        Some(scene) => (0..scene.objects.len())
            .map(|index| scene.parent_of(index))
            .collect(),
        None => Vec::new(),
    }
}

/// Evaluates the active scene's animation at `time` (see
/// `Scene::evaluate_at`).
pub fn evaluate_at(time: f32) -> Vec<ObjectFrame> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    match guard.scenes.get_mut(scene_index) {
        Some(scene) => scene.evaluate_at(time),
        None => Vec::new(),
    }
}

/// What the finished video looks like: its size and frame rate.
pub fn output() -> output::Output {
let guard = PROJECT.lock().unwrap();
    guard
        .scenes
        .get(guard.active_scene)
        .map_or_else(output::Output::default, |scene| scene.output)
}

/// Sets what the finished video looks like. The settings are kept as given;
/// hold them inside their ranges first (`Output::clamped`).
pub fn set_output(settings: output::Output) {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    if let Some(scene) = guard.scenes.get_mut(scene_index) {
        scene.output = settings;
        scene.revision += 1;
    }
}

/// The active scene's world: its background and studio light.
pub fn world() -> world::World {
    let guard = PROJECT.lock().unwrap();
    guard
        .scenes
        .get(guard.active_scene)
        .map_or_else(world::World::default, |scene| scene.world)
}

/// Sets the active scene's world. The settings are kept as given; hold
/// them inside their ranges first (`World::clamped`).
pub fn set_world(settings: world::World) {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    if let Some(scene) = guard.scenes.get_mut(scene_index) {
        scene.world = settings;
        scene.revision += 1;
    }
}

/// The names of the active scene's objects, in order, and the index of
/// the active one.
pub fn object_list() -> (Vec<String>, usize) {
    let guard = PROJECT.lock().unwrap();
    match guard.scenes.get(guard.active_scene) {
        Some(scene) => (
            scene.objects.iter().map(|object| object.name.clone()).collect(),
            scene.active_object,
        ),
        None => (Vec::new(), 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene_with(count: usize, active: usize) -> Scene {
let mut scene = Scene::default();
        for _ in 0..count {
            scene.objects.push(Object::default());
        }
        scene.active_object = active;
        scene
    }

    #[test]
    fn removing_before_the_active_object_keeps_it_active() {
        let mut scene = scene_with(4, 3);
        assert!(scene.remove_object(1));
        assert_eq!(scene.objects.len(), 3);
        assert_eq!(scene.active_object, 2);
    }

    #[test]
    fn removing_after_the_active_object_changes_nothing_for_it() {
        let mut scene = scene_with(4, 1);
        assert!(scene.remove_object(3));
        assert_eq!(scene.objects.len(), 3);
        assert_eq!(scene.active_object, 1);
    }

    #[test]
    fn removing_the_active_object_hands_over_to_object_zero() {
        let mut scene = scene_with(4, 2);
        assert!(scene.remove_object(2));
        assert_eq!(scene.objects.len(), 3);
        assert_eq!(scene.active_object, 0);
    }
    #[test]
    fn set_transform_moves_any_object_and_rejects_unknown_ones() {
        let mut scene = scene_with(3, 1);
        let mut moved = transform::Transform::default();
        moved.translation = glam::Vec3::new(1.0, 2.0, 3.0);
        assert!(scene.set_transform(2, moved));
        assert_eq!(scene.objects[2].transform, moved);
        // The loaded model moves like any other object.
        assert!(scene.set_transform(0, moved));
        assert_eq!(scene.objects[0].transform, moved);
        // The others stay where they were.
        assert_eq!(scene.objects[1].transform, transform::Transform::default());
        assert!(!scene.set_transform(9, moved));
    }
    
    #[test]
    fn set_material_changes_only_the_object_asked_for() {
        let mut scene = scene_with(3, 1);
        let red = material::Material {
            base_color: [1.0, 0.0, 0.0],
            roughness: 0.9,
            metalness: 0.1,
            ..material::Material::default()
        };
        assert!(scene.set_material(2, red));
        assert_eq!(scene.objects[2].material, red);
        assert_eq!(scene.objects[0].material, material::Material::default());
        assert_eq!(scene.objects[1].material, material::Material::default());
        assert!(!scene.set_material(9, red));
    }

    #[test]
    fn a_map_goes_on_its_own_slot_and_a_picture_used_only_as_a_map_is_kept() {
        let mut scene = scene_with(2, 0);
        let normal = tiny_image("n", 2, 2);
        let id = scene
            .set_object_map_with_budget(1, material::MapKind::Normal, normal.clone(), 1_000_000)
            .unwrap();
        assert_eq!(scene.objects[1].material.maps[0], Some(id));
        assert_eq!(scene.objects[1].material.image, None);
        assert_eq!(scene.objects[1].material.maps[1], None);
        assert!(std::sync::Arc::ptr_eq(scene.image(id).unwrap(), &normal));

        // A picture on the base colour does not push the map's picture out.
        let colour = scene
            .set_object_image_with_budget(1, tiny_image("c", 2, 2), 1_000_000)
            .unwrap();
        assert_ne!(colour, id);
        assert_eq!(scene.images.len(), 2);
        let states = scene.draw_states();
        assert!(states[1].maps[0].is_some());
        assert!(states[1].maps[1].is_none());
        assert!(states[1].image.is_some());

        // Undo takes the base colour picture off, then the map's.
        assert!(scene.undo());
        assert_eq!(scene.images.len(), 1);
        assert!(scene.undo());
        assert!(scene.images.is_empty());
        assert!(scene.redo());
        assert_eq!(scene.objects[1].material.maps[0], Some(id));
    }

    #[test]
    fn a_map_is_refused_for_a_locked_object_and_clearing_it_frees_the_picture() {
        let mut scene = scene_with(3, 0);
        scene.objects[1].locked = true;
        scene.objects[2].kind = ObjectKind::Camera(camera::Camera::default());
        for index in [1usize, 2, 9] {
            let result = scene.set_object_map_with_budget(
                index,
                material::MapKind::Emissive,
                tiny_image("e", 2, 2),
                1_000_000,
            );
            assert!(result.is_err(), "object {index}");
        }
        assert!(scene.images.is_empty());
        assert!(scene.undo_stack.is_empty());

        let kind = material::MapKind::Occlusion;
        scene
            .set_object_map_with_budget(0, kind, tiny_image("o", 2, 2), 1_000_000)
            .unwrap();
        assert!(scene.clear_object_map(0, kind));
        assert!(scene.images.is_empty());
        // Nothing left to clear: no change, and no undo step.
        let steps = scene.undo_stack.len();
        assert!(!scene.clear_object_map(0, kind));
        assert_eq!(scene.undo_stack.len(), steps);
        assert!(scene.undo());
        assert!(scene.objects[0].material.maps[kind.slot()].is_some());
    }

    #[test]
    fn a_set_of_pictures_goes_on_in_one_undo_step_and_replaces_the_maps() {
        let mut scene = scene_with(2, 0);
        // An old normal map that the new set does not have.
        scene
            .set_object_map_with_budget(
                1,
                material::MapKind::Normal,
                tiny_image("old", 2, 2),
                1_000_000,
            )
            .unwrap();
        let steps = scene.undo_stack.len();
        scene
            .set_object_pictures_with_budget(
                1,
                vec![tiny_image("colour", 2, 2), tiny_image("orm", 2, 2)],
                Some(0),
                vec![
                    (material::MapKind::Occlusion, 1),
                    (material::MapKind::Roughness, 1),
                    (material::MapKind::Metalness, 1),
                ],
                1_000_000,
            )
            .unwrap();
        assert_eq!(scene.undo_stack.len(), steps + 1);
        let look = scene.objects[1].material;
        assert!(look.image.is_some());
        assert_eq!(look.maps[material::MapKind::Normal.slot()], None);
        let occlusion = look.maps[material::MapKind::Occlusion.slot()];
        assert!(occlusion.is_some());
        assert_eq!(occlusion, look.maps[material::MapKind::Roughness.slot()]);
        assert_eq!(occlusion, look.maps[material::MapKind::Metalness.slot()]);
        // The picture used three times is held once; the old normal map is gone.
        assert_eq!(scene.images.len(), 2);

        // One undo brings the old state back.
        assert!(scene.undo());
        assert!(scene.objects[1].material.maps[material::MapKind::Normal.slot()].is_some());
        assert_eq!(scene.objects[1].material.image, None);

        // Refused: over the budget, empty, pointing nowhere, locked.
        let one = || vec![tiny_image("a", 4, 4)];
        assert!(scene
            .set_object_pictures_with_budget(1, one(), Some(0), vec![], 10)
            .is_err());
        assert!(scene
            .set_object_pictures_with_budget(1, vec![], None, vec![], 1_000_000)
            .is_err());
        assert!(scene
            .set_object_pictures_with_budget(1, one(), Some(3), vec![], 1_000_000)
            .is_err());
        scene.objects[1].locked = true;
        assert!(scene
            .set_object_pictures_with_budget(1, one(), Some(0), vec![], 1_000_000)
            .is_err());
    }

    #[test]
    fn an_image_goes_on_one_object_and_undo_takes_it_off_and_redo_brings_it_back() {
        let mut scene = scene_with(2, 0);
        let image = tiny_image("a", 2, 2);
        let id = scene
            .set_object_image_with_budget(1, image.clone(), 1_000_000)
            .unwrap();
        assert_eq!(scene.objects[1].material.image, Some(id));
        assert_eq!(scene.objects[0].material.image, None);
        assert!(std::sync::Arc::ptr_eq(scene.image(id).unwrap(), &image));

        assert!(scene.undo());
        assert_eq!(scene.objects[1].material.image, None);
        assert!(scene.image(id).is_none());
        assert!(scene.images.is_empty());

        assert!(scene.redo());
        assert_eq!(scene.objects[1].material.image, Some(id));
        // Redo brings back the very same pixels, not a copy.
        assert!(std::sync::Arc::ptr_eq(scene.image(id).unwrap(), &image));
    }

    fn tiny_image(name: &str, width: u32, height: u32) -> std::sync::Arc<texture::ImageData> {
        std::sync::Arc::new(
            texture::ImageData::from_rgba(name, width, height, vec![200; (width * height * 4) as usize])
                .unwrap(),
        )
    }

    #[test]
    fn an_image_is_refused_for_a_locked_object_a_camera_and_an_unknown_object() {
        let mut scene = scene_with(3, 0);
        scene.objects[1].locked = true;
        scene.objects[2].kind = ObjectKind::Camera(camera::Camera::default());
        for index in [1usize, 2, 9] {
            let result =
                scene.set_object_image_with_budget(index, tiny_image("a", 2, 2), 1_000_000);
            assert!(result.is_err(), "object {index}");
        }
        assert!(scene.images.is_empty());
        assert!(scene.undo_stack.is_empty());
        assert!(scene
            .objects
            .iter()
            .all(|object| object.material.image.is_none()));
    }

    #[test]
    fn an_image_over_the_memory_budget_is_refused_and_nothing_changes() {
        let mut scene = scene_with(2, 0);
        // 4 x 4 pixels at 4 bytes each is 64 bytes; the budget holds one of them.
        assert!(scene
            .set_object_image_with_budget(1, tiny_image("a", 4, 4), 100)
            .is_ok());
        let steps = scene.undo_stack.len();
        let refused = scene.set_object_image_with_budget(0, tiny_image("b", 4, 4), 100);
        assert!(refused.is_err());
        assert!(refused.unwrap_err().contains("memory"));
        assert_eq!(scene.images.len(), 1);
        assert_eq!(scene.undo_stack.len(), steps);
        assert_eq!(scene.objects[0].material.image, None);
    }

    #[test]
    fn old_undo_steps_are_dropped_when_their_images_would_use_up_the_budget() {
        let mut scene = scene_with(2, 0);
        // 5 x 5 pixels at 4 bytes each is 100 bytes; the budget holds two.
        let first = scene
            .set_object_image_with_budget(1, tiny_image("a", 5, 5), 200)
            .unwrap();
        let second = scene
            .set_object_image_with_budget(1, tiny_image("b", 5, 5), 200)
            .unwrap();
        assert_eq!(scene.undo_stack.len(), 2);
        // The first image is only in the history now. A third would make three
        // 100 byte images pinned, so the oldest steps go.
        let third = scene
            .set_object_image_with_budget(1, tiny_image("c", 5, 5), 200)
            .unwrap();
        assert_eq!(scene.objects[1].material.image, Some(third));
        assert_eq!(scene.undo_stack.len(), 1);
        assert!(scene.undo());
        assert_eq!(scene.objects[1].material.image, Some(second));
        assert!(scene.image(first).is_none());
        // The first image's step is gone for good.
        assert!(!scene.undo());
    }

    #[test]
    fn a_duplicate_shares_its_originals_image_and_deleting_both_drops_it() {
        let mut scene = scene_with(3, 0);
        let mut mesh = crate::geometry::mesh::MeshData::default();
        mesh.positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        mesh.normals = vec![[0.0, 0.0, 1.0]; 3];
        mesh.indices = vec![0, 1, 2];
        assert!(scene.set_mesh(2, std::sync::Arc::new(mesh)));
        let id = scene
            .set_object_image_with_budget(2, tiny_image("a", 2, 2), 1_000_000)
            .unwrap();
        let copy = scene.duplicate_object(2).expect("it has a mesh");
        assert_eq!(scene.objects[copy].material.image, Some(id));
        assert_eq!(scene.images.len(), 1);

        // One of the two goes: the image stays for the other.
        assert!(scene.remove_object(copy));
        assert_eq!(scene.images.len(), 1);
        // The last one goes: nothing keeps the image alive.
        assert!(scene.remove_object(2));
        assert!(scene.images.is_empty());
    }

    #[test]
    fn undoing_a_delete_brings_the_image_back() {
        let mut scene = scene_with(3, 0);
        let image = tiny_image("a", 2, 2);
        let id = scene
            .set_object_image_with_budget(2, image.clone(), 1_000_000)
            .unwrap();
        assert!(scene.change_with_undo(|scene| scene.remove_object(2)));
        assert!(scene.images.is_empty());
        assert!(scene.undo());
        assert_eq!(scene.objects[2].material.image, Some(id));
        assert!(std::sync::Arc::ptr_eq(scene.image(id).unwrap(), &image));
    }

    #[test]
    fn clearing_an_image_frees_it_and_undo_brings_it_back() {
        let mut scene = scene_with(2, 0);
        let id = scene
            .set_object_image_with_budget(1, tiny_image("a", 2, 2), 1_000_000)
            .unwrap();
        assert!(scene.clear_object_image(1));
        assert_eq!(scene.objects[1].material.image, None);
        assert!(scene.images.is_empty());
        // Nothing left to clear: no change, and no undo step.
        let steps = scene.undo_stack.len();
        assert!(!scene.clear_object_image(1));
        assert_eq!(scene.undo_stack.len(), steps);
        assert!(scene.undo());
        assert_eq!(scene.objects[1].material.image, Some(id));
    }

    #[test]
    fn animating_the_colour_keeps_the_image_and_its_mapping() {
        let mut scene = scene_with(1, 0);
        let object = &mut scene.objects[0];
        object.material.image = Some(7);
        object.material.tiling = [2.0, 3.0];
        object.material.offset = [0.25, 0.5];
        object.key_channels(0.0);
        object.material.base_color = [0.1, 0.2, 0.3];
        object.key_channels(2.0);
        object.material.base_color = [0.9, 0.9, 0.9];
        assert!(object.apply_channels(1.0));
        assert_eq!(object.material.image, Some(7));
        assert_eq!(object.material.tiling, [2.0, 3.0]);
        assert_eq!(object.material.offset, [0.25, 0.5]);
    }

    #[test]
    fn set_camera_changes_a_camera_and_nothing_else() {
        let mut scene = scene_with(3, 1);
        scene.objects[1].kind = ObjectKind::Camera(camera::Camera::default());
        let wide = camera::Camera { fov_degrees: 80.0 };
        assert!(scene.set_camera(1, wide));
        assert_eq!(scene.objects[1].kind, ObjectKind::Camera(wide));
        // A mesh is not a camera, and 9 is not an object.
        assert!(!scene.set_camera(2, wide));
        assert_eq!(scene.objects[2].kind, ObjectKind::Mesh);
        assert!(!scene.set_camera(9, wide));
    }

    #[test]
    fn set_light_changes_a_light_and_nothing_else() {
        let mut scene = scene_with(3, 1);
        scene.objects[1].kind = ObjectKind::Light(light::Light::sun());
        let lamp = light::Light::point();
        assert!(scene.set_light(1, lamp));
        assert_eq!(scene.objects[1].kind, ObjectKind::Light(lamp));
        // A mesh is not a light, and 9 is not an object.
        assert!(!scene.set_light(2, lamp));
        assert_eq!(scene.objects[2].kind, ObjectKind::Mesh);
        assert!(!scene.set_light(9, lamp));
    }

    #[test]
    fn the_scene_lights_are_the_light_objects_in_order_and_stop_at_the_cap() {
        let mut scene = scene_with(12, 0);
        assert!(scene.lights().is_empty());
        scene.objects[3].kind = ObjectKind::Light(light::Light::point());
        scene.objects[3].transform.translation = glam::Vec3::new(1.0, 2.0, 3.0);
        scene.objects[1].kind = ObjectKind::Light(light::Light::sun());
        // A camera is not a light.
        scene.objects[2].kind = ObjectKind::Camera(camera::Camera::default());
        let lights = scene.lights();
        assert_eq!(lights.len(), 2);
        assert_eq!(lights[0].1, light::Light::sun());
        assert_eq!(lights[1].1, light::Light::point());
        assert_eq!(lights[1].0.translation, glam::Vec3::new(1.0, 2.0, 3.0));

        // Eleven lights in the list: only the first eight shine.
        for object in scene.objects.iter_mut().skip(1) {
            object.kind = ObjectKind::Light(light::Light::point());
        }
        assert_eq!(scene.lights().len(), light::MAX_LIGHTS);
    }

    #[test]
    fn keying_a_mesh_and_applying_brings_back_its_placement_and_look() {
        let mut scene = scene_with(1, 0);
        let object = &mut scene.objects[0];
        object.transform.translation = glam::Vec3::new(1.0, 2.0, 3.0);
        object.transform.scale = glam::Vec3::new(2.0, 2.0, 2.0);
        object.material.roughness = 0.9;
        object.material.base_color = [0.1, 0.2, 0.3];
        let keyed = (object.transform, object.material);
        object.key_channels(1.0);

        // Change everything, then ask for the keyed moment.
        object.transform = transform::Transform::default();
        object.material = material::Material::default();
        assert!(object.apply_channels(1.0));
        assert_eq!(object.transform, keyed.0);
        assert_eq!(object.material, keyed.1);
    }

    #[test]
    fn the_channels_blend_between_two_keyed_moments() {
        let mut scene = scene_with(1, 0);
        let object = &mut scene.objects[0];
        object.material.roughness = 0.2;
        object.key_channels(0.0);
        object.transform.translation = glam::Vec3::new(4.0, 0.0, 0.0);
        object.transform.rotation = glam::Quat::from_rotation_z(90f32.to_radians());
        object.material.roughness = 0.6;
        object.key_channels(2.0);

        assert!(object.apply_channels(1.0));
        assert!((object.transform.translation - glam::Vec3::new(2.0, 0.0, 0.0)).length() < 1e-5);
        assert!((object.material.roughness - 0.4).abs() < 1e-5);
        let halfway = glam::Quat::from_rotation_z(45f32.to_radians());
        assert!(object.transform.rotation.dot(halfway).abs() > 0.99999);
    }

    #[test]
    fn cameras_and_lights_key_only_what_they_animate() {
        let mut scene = scene_with(2, 0);
        scene.objects[0].kind = ObjectKind::Camera(camera::Camera { fov_degrees: 50.0 });
        scene.objects[1].kind = ObjectKind::Light(light::Light::sun());
        for object in scene.objects.iter_mut() {
            object.key_channels(0.0);
        }

        let camera_object = &scene.objects[0];
        assert!(camera_object.channels.sample(Property::Position, 0.0).is_some());
        assert!(camera_object.channels.sample(Property::CameraFov, 0.0).is_some());
        assert!(camera_object.channels.sample(Property::Scale, 0.0).is_none());
        assert!(camera_object.channels.sample(Property::Colour, 0.0).is_none());

        let light_object = &scene.objects[1];
        assert!(light_object.channels.sample(Property::LightColour, 0.0).is_some());
        assert!(light_object.channels.sample(Property::LightIntensity, 0.0).is_some());
        assert!(light_object.channels.sample(Property::CameraFov, 0.0).is_none());
        assert!(light_object.channels.sample(Property::Scale, 0.0).is_none());

        // Change both, then apply: the lens and the light come back, and a
        // sun stays a sun.
        scene.objects[0].kind = ObjectKind::Camera(camera::Camera { fov_degrees: 90.0 });
        let mut changed = light::Light::sun();
        changed.intensity = 9.0;
        scene.objects[1].kind = ObjectKind::Light(changed);
        assert!(scene.objects[0].apply_channels(0.0));
        assert!(scene.objects[1].apply_channels(0.0));
        assert_eq!(
            scene.objects[0].kind,
            ObjectKind::Camera(camera::Camera { fov_degrees: 50.0 })
        );
        assert_eq!(scene.objects[1].kind, ObjectKind::Light(light::Light::sun()));
    }

    #[test]
    fn an_object_without_channels_is_left_alone() {
        let mut scene = scene_with(1, 0);
        let object = &mut scene.objects[0];
        object.transform.translation = glam::Vec3::new(5.0, 0.0, 0.0);
        let before = object.transform;
        assert!(!object.apply_channels(1.0));
        assert_eq!(object.transform, before);
    }

    #[test]
    fn applied_values_are_held_inside_their_ranges() {
        let mut scene = scene_with(1, 0);
        let object = &mut scene.objects[0];
        object.kind = ObjectKind::Camera(camera::Camera::default());
        assert!(object.channels.set_key(
            Property::CameraFov,
            0.0,
            Value::Scalar(500.0),
            Interpolation::Linear
        ));
        assert!(object.apply_channels(0.0));
        assert_eq!(
            object.kind,
            ObjectKind::Camera(camera::Camera {
                fov_degrees: camera::Camera::MAX_FOV
            })
        );
    }

    #[test]
    fn evaluating_a_moment_animates_every_object_not_just_the_active_one() {
        let mut scene = scene_with(3, 2);
        // Object 0: a one-bone character whose bone turns 90 degrees over
        // two seconds.
        scene.objects[0]
            .skeleton
            .add_bone("bone", None, glam::Vec3::ZERO);
        let turn = |degrees: f32| glam::Quat::from_rotation_z(degrees.to_radians());
        scene.objects[0].timeline.set_key(0.0, vec![turn(0.0)]);
        scene.objects[0].timeline.set_key(2.0, vec![turn(90.0)]);
        // Object 1: slides along X over two seconds.
        scene.objects[1].key_channels(0.0);
        scene.objects[1].transform.translation = glam::Vec3::new(4.0, 0.0, 0.0);
        scene.objects[1].key_channels(2.0);
        // Object 2, the active one, has no animation at all.

        let frames = scene.evaluate_at(1.0);
        assert_eq!(frames.len(), 3);

        let skinning = frames[0].skinning.as_ref().expect("object 0 has pose keys");
        let turned = skinning[0].transform_point3(glam::Vec3::X);
        let half = 0.5f32.sqrt();
        assert!((turned - glam::Vec3::new(half, half, 0.0)).length() < 1e-4);
        assert!(!frames[0].placed);

        assert!(frames[1].placed);
        assert!(frames[1].skinning.is_none());
        let at = frames[1].model.transform_point3(glam::Vec3::ZERO);
        assert!((at - glam::Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4);

        assert!(!frames[2].placed);
        assert!(frames[2].skinning.is_none());
    }

    #[test]
    fn key_times_and_deleting_keys_cover_the_pose_and_the_channels() {
        let mut scene = scene_with(1, 0);
        let object = &mut scene.objects[0];
        object.timeline.set_key(1.0, vec![]);
        object.key_channels(1.0);
        object.key_channels(2.0);
        assert_eq!(object.key_times().len(), 2);

        assert!(object.remove_keys_near(1.01, 0.05));
        assert!(object.timeline.keys.is_empty());
        let times = object.key_times();
        assert_eq!(times.len(), 1);
        assert!((times[0] - 2.0).abs() < 1e-6);
        assert!(!object.remove_keys_near(1.5, 0.05));
    }

    #[test]
    fn a_repeat_covers_the_channels_too() {
        let mut scene = scene_with(1, 0);
        let object = &mut scene.objects[0];
        object.timeline.set_key(0.0, vec![]);
        object.timeline.set_key(1.0, vec![]);
        object.key_channels(0.0);
        object.transform.translation = glam::Vec3::new(4.0, 0.0, 0.0);
        object.key_channels(1.0);
        assert!(object.timeline.set_cycle_end(2.0));

        let x_at = |object: &mut Object, time: f32| {
            object.apply_channels(time);
            object.transform.translation.x
        };
        assert!((x_at(object, 1.0) - 4.0).abs() < 1e-4);
        // Halfway back to the first key.
        assert!((x_at(object, 1.5) - 2.0).abs() < 1e-4);
        // The second cycle starts over.
        assert!(x_at(object, 2.0).abs() < 1e-4);
        assert!((x_at(object, 2.5) - 2.0).abs() < 1e-4);
        assert!((x_at(object, 3.0) - 4.0).abs() < 1e-4);
    }

    #[test]
    fn parenting_keeps_the_child_where_it_is_and_then_it_follows() {
        let mut scene = scene_with(2, 0);
        scene.objects[0].transform.translation = glam::Vec3::new(2.0, 0.0, 0.0);
        scene.objects[0].transform.rotation = glam::Quat::from_rotation_z(90f32.to_radians());
        scene.objects[1].transform.translation = glam::Vec3::new(1.0, 5.0, 0.0);
        let before = scene.world_matrix(1).transform_point3(glam::Vec3::ZERO);

        assert!(scene.set_parent(1, Some(0)));
        assert_eq!(scene.parent_of(1), Some(0));
        let after = scene.world_matrix(1).transform_point3(glam::Vec3::ZERO);
        assert!((after - before).length() < 1e-4);

        // Move the parent: the child goes with it.
        scene.objects[0].transform.translation = glam::Vec3::new(2.0, 3.0, 0.0);
        let moved = scene.world_matrix(1).transform_point3(glam::Vec3::ZERO);
        assert!((moved - (before + glam::Vec3::new(0.0, 3.0, 0.0))).length() < 1e-4);
    }

    #[test]
    fn turning_the_parent_swings_the_child_around_it() {
        let mut scene = scene_with(2, 0);
        scene.objects[1].transform.translation = glam::Vec3::new(1.0, 0.0, 0.0);
        assert!(scene.set_parent(1, Some(0)));
        scene.objects[0].transform.rotation = glam::Quat::from_rotation_z(90f32.to_radians());
        let at = scene.world_matrix(1).transform_point3(glam::Vec3::ZERO);
        assert!((at - glam::Vec3::new(0.0, 1.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn clearing_the_parent_keeps_the_world_placement() {
        let mut scene = scene_with(2, 0);
        scene.objects[1].transform.translation = glam::Vec3::new(1.0, 0.0, 0.0);
        assert!(scene.set_parent(1, Some(0)));
        scene.objects[0].transform.translation = glam::Vec3::new(0.0, 3.0, 0.0);
        let before = scene.world_matrix(1).transform_point3(glam::Vec3::ZERO);

        assert!(scene.set_parent(1, None));
        assert_eq!(scene.parent_of(1), None);
        let after = scene.world_matrix(1).transform_point3(glam::Vec3::ZERO);
        assert!((after - before).length() < 1e-4);
        assert!((scene.objects[1].transform.translation - before).length() < 1e-4);
    }

    #[test]
    fn a_parent_cannot_hang_below_its_own_child_and_bad_indices_are_refused() {
        let mut scene = scene_with(3, 0);
        assert!(scene.set_parent(1, Some(0)));
        assert!(scene.set_parent(2, Some(1)));
        // 0 <- 1 <- 2: putting 0 below 2 or below 1 would close a loop.
        assert!(!scene.set_parent(0, Some(2)));
        assert!(!scene.set_parent(0, Some(1)));
        assert!(!scene.set_parent(1, Some(1)));
        assert!(!scene.set_parent(9, Some(0)));
        assert!(!scene.set_parent(1, Some(9)));
        assert_eq!(scene.parent_of(0), None);
    }

    #[test]
    fn removing_a_parent_hands_its_children_to_its_own_parent_in_place() {
        // 0 grandparent, 1 parent, 2 child, 3 bystander.
        let mut scene = scene_with(4, 0);
        scene.objects[1].transform.translation = glam::Vec3::new(1.0, 0.0, 0.0);
        scene.objects[2].transform.translation = glam::Vec3::new(0.0, 2.0, 0.0);
        assert!(scene.set_parent(1, Some(0)));
        assert!(scene.set_parent(2, Some(1)));
        let before = scene.world_matrix(2).transform_point3(glam::Vec3::ZERO);

        assert!(scene.remove_object(1));
        // The child is now index 1 and hangs below the grandparent, in place.
        assert_eq!(scene.objects.len(), 3);
        assert_eq!(scene.parent_of(1), Some(0));
        let after = scene.world_matrix(1).transform_point3(glam::Vec3::ZERO);
        assert!((after - before).length() < 1e-4);
    }

    #[test]
    fn parent_links_survive_other_objects_being_removed() {
        // 0 the model, 1 a bystander, 2 the parent, 3 the child.
        let mut scene = scene_with(4, 0);
        scene.objects[2].transform.translation = glam::Vec3::new(5.0, 0.0, 0.0);
        assert!(scene.set_parent(3, Some(2)));
        assert!(scene.remove_object(1));
        // The parent is now index 1 and the child index 2, still linked.
        assert_eq!(scene.parent_of(2), Some(1));
        // The child stayed at the origin when parented; moving the parent
        // two units further moves it two units.
        scene.objects[1].transform.translation = glam::Vec3::new(7.0, 0.0, 0.0);
        let at = scene.world_matrix(2).transform_point3(glam::Vec3::ZERO);
        assert!((at - glam::Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn setting_a_childs_world_placement_works_out_its_local_one() {
        let mut scene = scene_with(2, 0);
        scene.objects[0].transform.translation = glam::Vec3::new(1.0, 0.0, 0.0);
        scene.objects[0].transform.rotation = glam::Quat::from_rotation_y(30f32.to_radians());
        assert!(scene.set_parent(1, Some(0)));

        let mut wanted = transform::Transform::default();
        wanted.translation = glam::Vec3::new(3.0, 2.0, -1.0);
        wanted.set_euler_degrees(glam::Vec3::new(10.0, 20.0, 30.0));
        assert!(scene.set_world_transform(1, wanted));
        let got = scene.world_transform(1);
        assert!((got.translation - wanted.translation).length() < 1e-3);
        let probe = glam::Vec3::new(0.3, 0.8, -0.5);
        assert!((got.rotation * probe - wanted.rotation * probe).length() < 1e-3);

        // An object with no parent takes the placement exactly as given.
        assert!(scene.set_world_transform(0, wanted));
        assert_eq!(scene.objects[0].transform, wanted);
    }

    #[test]
    fn a_child_follows_its_parent_through_the_animation() {
        let mut scene = scene_with(2, 0);
        assert!(scene.set_parent(1, Some(0)));
        scene.objects[0].key_channels(0.0);
        scene.objects[0].transform.translation = glam::Vec3::new(4.0, 0.0, 0.0);
        scene.objects[0].key_channels(2.0);

        let frames = scene.evaluate_at(1.0);
        // The parent is halfway along; the child has no keys but goes with it.
        let child_at = frames[1].model.transform_point3(glam::Vec3::ZERO);
        assert!((child_at - glam::Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4);
        assert!(!frames[1].placed);
    }

    #[test]
    fn a_part_parented_to_a_bone_swings_with_that_bone() {
        let mut scene = scene_with_an_arm();
        scene.objects[1].transform.translation = glam::Vec3::new(2.0, 0.0, 0.0);
        assert!(scene.set_parent_to_bone(1, 0, 1));
        // At rest nothing moves.
        let rest = scene.world_matrix(1).transform_point3(glam::Vec3::ZERO);
        assert!((rest - glam::Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4);

        // Turn the arm a quarter turn about its own joint, at (1, 0, 0): the
        // part, one unit further out, swings up to (1, 1, 0).
        scene.objects[0].pose.rotations = vec![
            glam::Quat::IDENTITY,
            glam::Quat::from_rotation_z(90f32.to_radians()),
        ];
        let swung = scene.world_matrix(1).transform_point3(glam::Vec3::ZERO);
        assert!((swung - glam::Vec3::new(1.0, 1.0, 0.0)).length() < 1e-4);
    }

    /// Object 0 has a two-bone arm (a root at the origin and an "arm" joint
    /// one unit along +X); object 1 is a bare part.
    fn scene_with_an_arm() -> Scene {
        let mut scene = scene_with(2, 0);
        let root = scene.objects[0]
            .skeleton
            .add_bone("root", None, glam::Vec3::ZERO);
        scene.objects[0]
            .skeleton
            .add_bone("arm", Some(root), glam::Vec3::new(1.0, 0.0, 0.0));
        scene
    }

    #[test]
    fn parenting_to_a_bone_while_posed_keeps_the_part_in_place() {
        let mut scene = scene_with_an_arm();
        let quarter = glam::Quat::from_rotation_z(90f32.to_radians());
        scene.objects[0].pose.rotations = vec![glam::Quat::IDENTITY, quarter];
        scene.objects[1].transform.translation = glam::Vec3::new(1.0, 1.0, 0.0);
        let before = scene.world_matrix(1).transform_point3(glam::Vec3::ZERO);

        assert!(scene.set_parent_to_bone(1, 0, 1));
        let after = scene.world_matrix(1).transform_point3(glam::Vec3::ZERO);
        assert!((after - before).length() < 1e-4);

        // Back to rest: the part goes back with the arm, to where it hung
        // when the arm was straight.
        scene.objects[0].pose.rotations = vec![glam::Quat::IDENTITY, glam::Quat::IDENTITY];
        let rest = scene.world_matrix(1).transform_point3(glam::Vec3::ZERO);
        assert!((rest - glam::Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn a_bone_parent_must_be_a_real_bone_of_a_real_object() {
        let mut scene = scene_with_an_arm();
        assert!(!scene.set_parent_to_bone(1, 0, 2)); // no such bone
        assert!(!scene.set_parent_to_bone(0, 1, 0)); // object 1 has no skeleton
        assert!(!scene.set_parent_to_bone(1, 5, 0)); // no such parent
        assert!(!scene.set_parent_to_bone(5, 0, 0)); // no such child
        assert_eq!(scene.parent_of(1), None);
    }

    #[test]
    fn the_scene_camera_is_the_first_camera_in_the_list() {
    let mut scene = scene_with(4, 0);
        assert_eq!(scene.first_camera(), None);
        scene.objects[3].kind = ObjectKind::Camera(camera::Camera::default());
        assert_eq!(scene.first_camera(), Some(3));
        scene.objects[2].kind = ObjectKind::Camera(camera::Camera::default());
        assert_eq!(scene.first_camera(), Some(2));
        // Removing the first camera hands over to the next one, which moves
        // down into its place.
        assert!(scene.remove_object(2));
        assert_eq!(scene.first_camera(), Some(2));
    }

    #[test]
    fn the_fingers_go_on_a_body_once_and_undo_takes_them_off() {
        let mut scene = scene_with(2, 0);
        // There is no body yet.
        assert!(!scene.add_fingers(0));
        assert!(scene.change_with_undo(|scene| scene.add_humanoid(0, 1.0)));
        assert!(scene.change_with_undo(|scene| scene.add_fingers(0)));
        assert_eq!(scene.objects[0].skeleton.bones.len(), 52);
        assert_eq!(scene.objects[0].pose.rotations.len(), 52);
        // They are added only once, and a second try leaves no undo step.
        assert!(!scene.change_with_undo(|scene| scene.add_fingers(0)));
        // A locked object and an unknown object get nothing.
        assert!(scene.set_locked(1, true));
        assert!(!scene.add_fingers(1));
        assert!(!scene.add_fingers(9));
        assert!(scene.undo());
        assert_eq!(scene.objects[0].skeleton.bones.len(), 22);
    }

    #[test]
    fn the_forearm_twist_goes_on_a_body_once_and_undo_takes_it_off() {
        let mut scene = scene_with(2, 0);
        // There is no body yet.
        assert!(!scene.add_forearm_twist(0));
        assert!(scene.change_with_undo(|scene| scene.add_humanoid(0, 1.0)));
        assert!(scene.change_with_undo(|scene| scene.add_forearm_twist(0)));
        assert_eq!(scene.objects[0].skeleton.bones.len(), 26);
        assert_eq!(scene.objects[0].pose.rotations.len(), 26);
        // It is added only once, and a second try leaves no undo step.
        assert!(!scene.change_with_undo(|scene| scene.add_forearm_twist(0)));
        // A locked object and an unknown object get nothing.
        assert!(scene.set_locked(1, true));
        assert!(!scene.add_forearm_twist(1));
        assert!(!scene.add_forearm_twist(9));
        assert!(scene.undo());
        assert_eq!(scene.objects[0].skeleton.bones.len(), 22);
    }

    #[test]
    fn the_face_details_go_on_a_face_once_and_undo_takes_them_off() {
        let mut scene = scene_with(2, 0);
        assert!(scene.change_with_undo(|scene| scene.add_humanoid(0, 1.0)));
        // The body has no jaw and eyes yet.
        assert!(!scene.add_face_details(0));
        assert!(scene.change_with_undo(|scene| scene.add_face(0)));
        assert!(scene.change_with_undo(|scene| scene.add_face_details(0)));
        assert_eq!(scene.objects[0].skeleton.bones.len(), 53);
        assert_eq!(scene.objects[0].pose.rotations.len(), 53);
        // They are added only once, and a second try leaves no undo step.
        assert!(!scene.change_with_undo(|scene| scene.add_face_details(0)));
        // A locked object and an unknown object get nothing.
        assert!(scene.set_locked(1, true));
        assert!(!scene.add_face_details(1));
        assert!(!scene.add_face_details(9));
        assert!(scene.undo());
        assert_eq!(scene.objects[0].skeleton.bones.len(), 25);
    }

    #[test]
    fn a_head_face_goes_on_an_object_with_no_bones_and_undo_takes_it_back() {
        let marks = crate::rig::humanoid::HeadLandmarks {
            chin: glam::Vec3::new(0.0, 1.55, 0.05),
            eye: glam::Vec3::new(0.035, 1.66, 0.11),
            hinge: glam::Vec3::new(0.08, 1.645, 0.02),
        };
        let mut scene = scene_with(2, 0);
        assert!(scene.change_with_undo(|scene| scene.add_head_face(0, &marks)));
        assert_eq!(scene.objects[0].skeleton.bones.len(), 4);
        assert_eq!(scene.objects[0].pose.rotations.len(), 4);
        // An object that has bones gets nothing more, and leaves no undo step.
        assert!(!scene.change_with_undo(|scene| scene.add_head_face(0, &marks)));
        // A locked object and an unknown object get nothing.
        assert!(scene.set_locked(1, true));
        assert!(!scene.add_head_face(1, &marks));
        assert!(!scene.add_head_face(9, &marks));
        assert!(scene.undo());
        assert!(scene.objects[0].skeleton.bones.is_empty());
    }

    #[test]
    fn the_face_goes_on_a_body_once_and_undo_takes_it_back() {
        let mut scene = scene_with(2, 0);
        // There is no body yet.
        assert!(!scene.add_face(0));
        assert!(scene.change_with_undo(|scene| scene.add_humanoid(0, 1.0)));
        assert!(scene.change_with_undo(|scene| scene.add_face(0)));
        assert_eq!(scene.objects[0].skeleton.bones.len(), 25);
        assert_eq!(scene.objects[0].pose.rotations.len(), 25);
        // It is added only once, and a second try leaves no undo step.
        assert!(!scene.change_with_undo(|scene| scene.add_face(0)));
        // A locked object and an unknown object get nothing.
        assert!(scene.set_locked(1, true));
        assert!(!scene.add_face(1));
        assert!(!scene.add_face(9));
        assert!(scene.undo());
        assert_eq!(scene.objects[0].skeleton.bones.len(), 22);
    }

    #[test]
    fn a_fitted_human_goes_on_an_object_with_no_bones_and_undo_takes_it_back() {
        let marks = crate::rig::humanoid::HumanLandmarks {
            chin: glam::Vec3::new(0.0, 1.5, 0.0),
            groin: glam::Vec3::new(0.0, 0.85, 0.0),
            wrist: glam::Vec3::new(0.8, 1.2, 0.0),
            elbow: glam::Vec3::new(0.5, 1.3, 0.0),
            knee: glam::Vec3::new(0.12, 0.45, 0.0),
            floor: 0.0,
        };
        let mut scene = scene_with(2, 0);
        assert!(scene.change_with_undo(|scene| scene.add_fitted_humanoid(0, &marks)));
        assert_eq!(scene.objects[0].skeleton.bones.len(), 22);
        assert_eq!(scene.objects[0].pose.rotations.len(), 22);
        // An object that has bones gets nothing more, and leaves no undo step.
        assert!(!scene.change_with_undo(|scene| scene.add_fitted_humanoid(0, &marks)));
        // A locked object and an unknown object get nothing.
        assert!(scene.set_locked(1, true));
        assert!(!scene.add_fitted_humanoid(1, &marks));
        assert!(!scene.add_fitted_humanoid(9, &marks));
        assert!(scene.undo());
        assert!(scene.objects[0].skeleton.bones.is_empty());
    }

    #[test]
    fn the_default_human_goes_on_an_object_with_no_bones_and_undo_takes_it_back() {
        let mut scene = scene_with(2, 0);
        assert!(scene.change_with_undo(|scene| scene.add_humanoid(0, 1.0)));
        assert_eq!(scene.objects[0].skeleton.bones.len(), 22);
        assert_eq!(scene.objects[0].pose.rotations.len(), 22);
        // The other object is untouched.
        assert!(scene.objects[1].skeleton.bones.is_empty());
        // An object that has bones gets nothing more, and leaves no undo step.
        assert!(!scene.change_with_undo(|scene| scene.add_humanoid(0, 1.0)));
        assert_eq!(scene.objects[0].skeleton.bones.len(), 22);
        // A locked object and an unknown object get nothing.
        assert!(scene.set_locked(1, true));
        assert!(!scene.add_humanoid(1, 1.0));
        assert!(!scene.add_humanoid(9, 1.0));
        // Undo takes the whole human back in one step.
        assert!(scene.undo());
        assert!(scene.objects[0].skeleton.bones.is_empty());
    }

    #[test]
    fn a_locked_object_cannot_be_deleted_until_it_is_unlocked() {
        let mut scene = scene_with(3, 0);
        assert!(scene.set_locked(2, true));
        assert!(!scene.remove_object(2));
        assert_eq!(scene.objects.len(), 3);
        assert!(scene.set_locked(2, false));
        assert!(scene.remove_object(2));
        assert_eq!(scene.objects.len(), 2);
        assert!(!scene.set_locked(9, true));
    }

    #[test]
    fn lock_all_except_active_locks_the_others_and_unlock_all_frees_them() {
        let mut scene = scene_with(4, 2);
        scene.lock_all_except_active();
        assert_eq!(scene.locks(), vec![true, true, false, true]);
        scene.unlock_all();
        assert_eq!(scene.locks(), vec![false, false, false, false]);
    }

    #[test]
    fn a_locked_object_cannot_be_moved_but_others_can() {
        let mut scene = scene_with(2, 0);
        let mut wanted = transform::Transform::default();
        wanted.translation = glam::Vec3::new(1.0, 2.0, 3.0);
        assert!(scene.set_locked(0, true));
        assert!(!scene.set_world_transform(0, wanted));
        assert_eq!(scene.objects[0].transform, transform::Transform::default());
        assert!(scene.set_world_transform(1, wanted));
        assert!(scene.set_locked(0, false));
        assert!(scene.set_world_transform(0, wanted));
        assert_eq!(scene.objects[0].transform, wanted);
    }

    #[test]
    fn a_locked_object_still_plays_its_animation() {
        let mut scene = scene_with(1, 0);
        scene.objects[0].key_channels(0.0);
        scene.objects[0].transform.translation = glam::Vec3::new(4.0, 0.0, 0.0);
        scene.objects[0].key_channels(2.0);
        assert!(scene.set_locked(0, true));
        let frames = scene.evaluate_at(1.0);
        let at = frames[0].model.transform_point3(glam::Vec3::ZERO);
        assert!((at - glam::Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn a_rig_keys_only_its_position_and_rotation() {
        let mut scene = scene_with(1, 0);
        scene.objects[0].kind = ObjectKind::Rig;
        scene.objects[0].key_channels(0.0);
        let channels = &scene.objects[0].channels;
        assert!(channels.sample(Property::Position, 0.0).is_some());
        assert!(channels.sample(Property::Rotation, 0.0).is_some());
        assert!(channels.sample(Property::Scale, 0.0).is_none());
        assert!(channels.sample(Property::Colour, 0.0).is_none());
        assert!(channels.sample(Property::CameraFov, 0.0).is_none());
        // A rig is neither a camera nor a light.
        assert!(!scene.set_camera(0, camera::Camera::default()));
        assert!(!scene.set_light(0, light::Light::point()));
    }

    #[test]
fn undo_brings_back_a_removed_object_and_redo_removes_it_again() {
        let mut scene = scene_with(3, 2);
        scene.objects[1].name = String::from("keep");
        scene.objects[2].name = String::from("gone");
        assert!(scene.change_with_undo(|scene| scene.remove_object(2)));
        assert_eq!(scene.objects.len(), 2);

        assert!(scene.undo());
        assert_eq!(scene.objects.len(), 3);
        assert_eq!(scene.objects[2].name, "gone");
        assert_eq!(scene.active_object, 2);

        assert!(scene.redo());
        assert_eq!(scene.objects.len(), 2);
        assert!(!scene.redo());
        assert!(scene.undo());
        assert!(!scene.undo());
    }

    #[test]
    fn a_change_that_does_nothing_leaves_no_undo_step() {
        let mut scene = scene_with(2, 0);
        // Object 0 cannot be removed, so nothing changes.
        assert!(!scene.change_with_undo(|scene| scene.remove_object(0)));
        assert!(scene.undo_stack.is_empty());
        assert!(!scene.undo());
    }

    #[test]
    fn changes_of_the_same_kind_in_quick_succession_are_one_undo_step() {
        let mut scene = scene_with(1, 0);
        scene.push_undo(Some("transform"));
        scene.objects[0].transform.translation.x = 1.0;
        // Same kind, straight away: merged into the step above.
        scene.push_undo(Some("transform"));
        scene.objects[0].transform.translation.x = 2.0;
        // A different kind is a new step.
        scene.push_undo(Some("material"));
        scene.objects[0].material.roughness = 0.9;
        assert_eq!(scene.undo_stack.len(), 2);

        assert!(scene.undo());
        assert_eq!(scene.objects[0].transform.translation.x, 2.0);
        assert_eq!(scene.objects[0].material, material::Material::default());
        assert!(scene.undo());
        assert_eq!(scene.objects[0].transform.translation.x, 0.0);
        assert!(!scene.undo());
    }

    #[test]
    fn the_undo_history_keeps_only_the_most_recent_states() {
        let mut scene = scene_with(1, 0);
        for _ in 0..40 {
            scene.push_undo(None);
        }
        assert_eq!(scene.undo_stack.len(), 30);
    }

    #[test]
fn a_duplicate_is_a_new_object_beside_the_original_and_keeps_its_parent() {
        let mut scene = scene_with(3, 0);
        let mut mesh = crate::geometry::mesh::MeshData::default();
        mesh.positions = vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        mesh.normals = vec![[0.0, 0.0, 1.0]; 3];
        mesh.indices = vec![0, 1, 2];
        assert!(scene.set_mesh(2, std::sync::Arc::new(mesh)));
        scene.objects[2].name = String::from("Eye 7");
        scene.objects[2].locked = true;
        assert!(scene.set_parent(2, Some(1)));

        let copy = scene.duplicate_object(2).expect("it has a mesh");
        assert_eq!(copy, 3);
        assert_eq!(scene.objects[copy].name, "Eye 3");
        assert!(!scene.objects[copy].locked);
        assert!(scene.objects[copy].id != scene.objects[2].id);
        assert_eq!(scene.parent_of(copy), Some(1));
        assert_eq!(scene.active_object, copy);
        // 60 percent of the mesh's longest side (2), to the right.
        let moved = scene.world_transform(copy).translation
            - scene.world_transform(2).translation;
        assert!((moved - glam::Vec3::new(1.2, 0.0, 0.0)).length() < 1e-4);

        // The empty starting object has no mesh, so there is nothing to copy.
        assert!(scene.duplicate_object(0).is_none());
        assert_eq!(scene.objects.len(), 4);
    }

    #[test]
    fn set_mesh_keeps_the_shared_mesh_and_refuses_unknown_objects() {
        let mut scene = scene_with(2, 0);
        let mesh = std::sync::Arc::new(crate::geometry::mesh::MeshData::default());
        assert!(scene.objects[1].mesh.is_none());
        assert!(scene.set_mesh(1, mesh.clone()));
        let kept = scene.objects[1].mesh.as_ref().expect("the mesh was kept");
        assert!(std::sync::Arc::ptr_eq(kept, &mesh));
        assert!(!scene.set_mesh(9, mesh));
    }

    #[test]
    fn push_object_gives_every_object_its_own_id_and_never_reuses_one() {
        let mut scene = Scene::default();
        assert_eq!(scene.push_object(Object::default()), 0);
        assert_eq!(scene.push_object(Object::default()), 1);
        let first = scene.objects[0].id;
        let second = scene.objects[1].id;
        assert!(first != 0 && second != 0 && first != second);
        assert_eq!(scene.index_of_id(second), Some(1));

        // Removing an object does not free its id for the next one.
        scene.push_object(Object::default());
        assert!(scene.remove_object(2));
        let next = scene.push_object(Object::default());
        assert!(scene.objects[next].id > second);
        assert_eq!(scene.index_of_id(second), Some(1));
    }

    #[test]
        fn preserve_volume_starts_off_and_undo_brings_back_what_it_was() {
        let mut scene = scene_with(1, 0);
        assert!(!scene.objects[0].preserve_volume);
        scene.push_undo(None);
        scene.objects[0].preserve_volume = true;
        assert!(scene.undo());
        assert!(!scene.objects[0].preserve_volume);
        assert!(scene.redo());
        assert!(scene.objects[0].preserve_volume);
    }

    #[test]
        fn deleting_a_bone_renumbers_the_weights_the_pose_and_the_keys_and_followers_follow() {
        let mut scene = scene_with(2, 0);
        // Object 0: root, a (above root), b (above a). Object 1 follows b.
        let root = scene.objects[0].skeleton.add_bone("root", None, glam::Vec3::ZERO);
        let a = scene.objects[0]
            .skeleton
            .add_bone("a", Some(root), glam::Vec3::new(0.0, 1.0, 0.0));
        scene.objects[0]
            .skeleton
            .add_bone("b", Some(a), glam::Vec3::new(0.0, 1.0, 0.0));
        scene.objects[0].weights = Some(vec![VertexWeights {
            joint_indices: [1, 2, 0, 0],
            weights: [0.5, 0.5, 0.0, 0.0],
        }]);
        scene.objects[0].pose = crate::animation::pose::Pose::rest_for(&scene.objects[0].skeleton);
        scene.objects[0]
            .timeline
            .set_key(0.0, vec![glam::Quat::IDENTITY; 3]);
        assert!(scene.set_parent_to_bone(1, 0, 2));

        assert!(scene.remove_bone(0, 1));

        let object = &scene.objects[0];
        let names: Vec<&str> = object.skeleton.bones.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, vec!["root", "b"]);
        // The share of "a" went to the root, and "b" is now bone 1.
        let weights = &object.weights.as_ref().unwrap()[0];
        assert_eq!(weights.joint_indices[0], 0);
        assert_eq!(weights.joint_indices[1], 1);
        assert!((weights.weights[0] - 0.5).abs() < 1e-6);
        assert!((weights.weights[1] - 0.5).abs() < 1e-6);
        assert_eq!(object.pose.rotations.len(), 2);
        assert_eq!(object.timeline.keys[0].rotations.len(), 2);
        // The part that followed "b" follows it under its new number.
        assert_eq!(scene.objects[1].parent.unwrap().bone, Some(1));
    }

    #[test]
    fn a_part_that_followed_a_deleted_bone_follows_its_parent_or_the_object() {
        let mut scene = scene_with_an_arm();
        assert!(scene.set_parent_to_bone(1, 0, 1));
        // Deleting the arm: the part follows the root.
        assert!(scene.remove_bone(0, 1));
        assert_eq!(scene.objects[1].parent.unwrap().bone, Some(0));
        assert_eq!(scene.objects[0].skeleton.bones.len(), 1);
        // Deleting the root: the part follows the object itself.
        assert!(scene.remove_bone(0, 0));
        assert_eq!(scene.objects[1].parent.unwrap().bone, None);
        assert_eq!(scene.parent_of(1), Some(0));
        assert!(scene.objects[0].skeleton.bones.is_empty());
    }

    #[test]
    fn the_bones_of_a_locked_object_cannot_be_deleted_or_moved() {
        let mut scene = scene_with_an_arm();
        let wanted = glam::Vec3::new(2.0, 0.0, 0.0);
        assert!(scene.set_locked(0, true));
        assert!(!scene.remove_bone(0, 1));
        assert!(!scene.move_joint(0, 1, wanted));
        assert_eq!(scene.objects[0].skeleton.bones.len(), 2);

        assert!(scene.set_locked(0, false));
        assert!(scene.move_joint(0, 1, wanted));
        let moved = scene.objects[0].skeleton.world_bind_matrices()[1]
            .transform_point3(glam::Vec3::ZERO);
        assert!((moved - wanted).length() < 1e-5);
        // Unknown objects and bones are refused.
        assert!(!scene.remove_bone(9, 0));
        assert!(!scene.remove_bone(0, 9));
        assert!(!scene.move_joint(9, 0, wanted));
    }

    #[test]
    fn extruding_a_joint_adds_a_child_in_the_same_place_and_cancelling_takes_it_all_back() {
        let mut scene = scene_with_an_arm();
        // The arm joint is at (1, 0, 0). A grab saves its one step first.
        scene.push_undo(None);
        let new = scene.extrude_joint(0, 1).expect("the arm joint exists");
        assert_eq!(new, 2);
        assert_eq!(scene.objects[0].skeleton.bones[2].parent, Some(1));
        let at = scene.objects[0].skeleton.world_bind_matrices()[2]
            .transform_point3(glam::Vec3::ZERO);
        assert!((at - glam::Vec3::new(1.0, 0.0, 0.0)).length() < 1e-5);

        // Dragged out: moving saves no undo step of its own.
        let steps = scene.undo_stack.len();
        assert!(scene.move_joint(0, 2, glam::Vec3::new(1.0, 2.0, 0.0)));
        assert_eq!(scene.undo_stack.len(), steps);

        // Cancelled: the new joint is gone and there is nothing to redo.
        assert!(scene.cancel_last_edit());
        assert_eq!(scene.objects[0].skeleton.bones.len(), 2);
        assert!(scene.redo_stack.is_empty());
        assert!(!scene.undo());
    }

    #[test]
    fn a_joint_cannot_be_extruded_from_an_unknown_joint_or_a_locked_object() {
        let mut scene = scene_with_an_arm();
        assert!(scene.extrude_joint(0, 5).is_none());
        assert!(scene.extrude_joint(9, 0).is_none());
        assert!(scene.set_locked(0, true));
        assert!(scene.extrude_joint(0, 1).is_none());
        assert_eq!(scene.objects[0].skeleton.bones.len(), 2);
        // Nothing was saved, so there is nothing to cancel.
        assert!(!scene.cancel_last_edit());
    }

    #[test]
    fn a_locked_object_cannot_be_mirrored_and_a_mirror_adds_the_copies() {
        let mut scene = scene_with_an_arm();
        // The arm joint (bone 1) is at (1, 0, 0) below the root.
        assert!(scene.set_locked(0, true));
        assert!(scene.symmetrize_joint(0, 1).is_none());
        assert_eq!(scene.objects[0].skeleton.bones.len(), 2);
        assert!(scene.set_locked(0, false));
        let made = scene.symmetrize_joint(0, 1).expect("the arm joint exists");
        assert_eq!(made, vec![2]);
        assert_eq!(scene.objects[0].skeleton.bones.len(), 3);
        assert!(scene.symmetrize_joint(9, 0).is_none());
    }

    #[test]
    fn a_rotation_limit_is_set_cleared_and_refused_for_a_locked_object_or_an_unknown_bone() {
        let mut scene = scene_with_an_arm();
        let limit = crate::rig::limits::RotationLimit {
            z: Some((0.0, 1.0)),
            ..crate::rig::limits::RotationLimit::default()
        };
        assert!(scene.set_bone_limit(0, 1, Some(limit)));
        assert_eq!(scene.objects[0].skeleton.bones[1].limit, Some(limit));
        assert_eq!(scene.objects[0].skeleton.bones[0].limit, None);
        assert!(scene.set_bone_limit(0, 1, None));
        assert_eq!(scene.objects[0].skeleton.bones[1].limit, None);
        assert!(!scene.set_bone_limit(0, 9, Some(limit)));
        assert!(!scene.set_bone_limit(9, 0, Some(limit)));
        assert!(scene.set_locked(0, true));
        assert!(!scene.set_bone_limit(0, 1, Some(limit)));
        assert_eq!(scene.objects[0].skeleton.bones[1].limit, None);
    }

    #[test]
    fn undo_takes_a_rotation_limit_back_off_and_redo_puts_it_on_again() {
        let mut scene = scene_with_an_arm();
        let limit = crate::rig::limits::RotationLimit {
            x: Some((-0.5, 0.5)),
            ..crate::rig::limits::RotationLimit::default()
        };
        scene.push_undo(Some("limit"));
        assert!(scene.set_bone_limit(0, 1, Some(limit)));
        assert!(scene.undo());
        assert_eq!(scene.objects[0].skeleton.bones[1].limit, None);
        assert!(scene.redo());
        assert_eq!(scene.objects[0].skeleton.bones[1].limit, Some(limit));
    }

    #[test]
    fn unwrapping_carries_the_weights_along_and_undo_brings_the_old_mesh_back() {
        use crate::geometry::unwrap::Unwrap;
        let mut scene = scene_with(2, 1);
        let before = box_mesh(glam::Vec3::ZERO, glam::Vec3::ONE);
        scene.objects[1].mesh = Some(before.clone());
        scene.objects[1].weights = Some(
            (0..8)
                .map(|joint| VertexWeights {
                    joint_indices: [joint, 0, 0, 0],
                    weights: [1.0, 0.0, 0.0, 0.0],
                })
                .collect(),
        );
        let count = scene.unwrap_object(1, Unwrap::Smart).unwrap();
        assert!(count > 8);
        let mesh = scene.objects[1].mesh.as_ref().unwrap();
        let weights = scene.objects[1].weights.as_ref().unwrap();
        assert_eq!(mesh.positions.len(), count);
        assert_eq!(weights.len(), count);
        for (point, weight) in mesh.positions.iter().zip(weights) {
            assert_eq!(*point, before.positions[weight.joint_indices[0] as usize]);
        }
        assert!(scene.undo());
        assert!(std::sync::Arc::ptr_eq(scene.objects[1].mesh.as_ref().unwrap(), &before));
        scene.objects[1].locked = true;
        assert!(scene.unwrap_object(1, Unwrap::Box).is_err());
    }

fn box_mesh(
        low: glam::Vec3,
        high: glam::Vec3,
    ) -> std::sync::Arc<crate::geometry::mesh::MeshData> {
        let mut mesh = crate::geometry::mesh::MeshData::default();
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
    /// along X from 0 to 2. Vertices 1, 2, 5 and 6 of the bar are at x = 2, and
    /// 0, 3, 4 and 7 at x = 0.
    fn rig_and_bar() -> Scene {
        let mut scene = Scene::default();
        scene.push_object(Object::default());
        let mut rig = Object {
            kind: ObjectKind::Rig,
            name: String::from("Rig"),
            ..Object::default()
        };
        let root = rig.skeleton.add_bone("root", None, glam::Vec3::ZERO);
        rig.skeleton
            .add_bone("arm", Some(root), glam::Vec3::new(1.0, 0.0, 0.0));
        rig.pose = crate::animation::pose::Pose::rest_for(&rig.skeleton);
        scene.push_object(rig);
        scene.push_object(Object {
            name: String::from("Bar"),
            mesh: Some(box_mesh(
                glam::Vec3::new(0.0, -0.05, -0.05),
                glam::Vec3::new(2.0, 0.05, 0.05),
            )),
            ..Object::default()
        });
        scene.active_object = 2;
        scene
    }

    /// Where a vertex of the part at `index` ends up, skinned on the CPU the way
    /// the GPU does it.
    fn skinned(scene: &Scene, index: usize, vertex: usize) -> glam::Vec3 {
        let object = &scene.objects[index];
        let matrices = scene.skin_matrices_for(index).expect("the part is bound");
        let rest = glam::Vec3::from(object.mesh.as_ref().unwrap().positions[vertex]);
        let weights = &object.weights.as_ref().unwrap()[vertex];
        let mut result = glam::Vec3::ZERO;
        for slot in 0..4 {
            let joint = weights.joint_indices[slot] as usize;
            let moved = match matrices.get(joint) {
                Some(matrix) => matrix.transform_point3(rest),
                None => rest,
            };
            result += moved * weights.weights[slot];
        }
        result
    }

    fn share_on(weights: &VertexWeights, bone: u32) -> f32 {
        (0..4)
            .filter(|&slot| weights.joint_indices[slot] == bone)
            .map(|slot| weights.weights[slot])
            .sum()
    }

    #[test]
    fn binding_a_part_parents_it_in_place_links_the_skin_and_weights_it_to_the_rigs_bones() {
        let mut scene = rig_and_bar();
        let end = glam::Vec3::new(2.0, 0.0, 0.0);
        let before = scene.world_matrix(2).transform_point3(end);
        scene.bind_to_rig(2, 1).expect("the bar can be bound");
        assert_eq!(scene.parent_of(2), Some(1));
        assert_eq!(scene.objects[2].skin, Some(scene.objects[1].id));
        let after = scene.world_matrix(2).transform_point3(end);
        assert!((after - before).length() < 1e-5);

        let weights = scene.objects[2].weights.as_ref().expect("weights were computed");
        assert_eq!(weights.len(), 8);
        // The far end follows the arm joint (bone 1), the near end the root (bone 0).
        for vertex in [1usize, 2, 5, 6] {
            assert!(share_on(&weights[vertex], 1) > 0.9, "vertex {vertex}");
        }
        for vertex in [0usize, 3, 4, 7] {
            assert!(share_on(&weights[vertex], 0) > 0.9, "vertex {vertex}");
        }
    }

    #[test]
    fn posing_the_rig_moves_the_bound_part_with_it() {
        let mut scene = rig_and_bar();
        scene.bind_to_rig(2, 1).unwrap();
        // At rest the part is where it was made.
        let far = glam::Vec3::new(2.0, -0.05, -0.05);
        assert!((skinned(&scene, 2, 1) - far).length() < 1e-4);

        assert!(scene.objects[1]
            .pose
            .set_rotation(1, glam::Quat::from_rotation_z(90f32.to_radians())));
        // The far end swings up around the arm joint at (1, 0, 0).
        let bent = skinned(&scene, 2, 1);
        assert!(
            (bent - glam::Vec3::new(1.05, 1.0, -0.05)).length() < 0.02,
            "{bent:?}"
        );
        // The near end stays with the root.
        let near = skinned(&scene, 2, 0);
        assert!((near - glam::Vec3::new(0.0, -0.05, -0.05)).length() < 0.02);
    }

    #[test]
    fn a_rig_and_a_part_moved_together_bend_the_same_way() {
        let mut scene = rig_and_bar();
        let place = glam::Vec3::new(5.0, 2.0, 0.0);
        scene.objects[1].transform.translation = place;
        scene.objects[2].transform.translation = place;
        scene.bind_to_rig(2, 1).unwrap();
        // Turning the whole rig afterwards takes the part along, and the bend is
        // the same in the part's own space.
        scene.objects[1].transform.rotation = glam::Quat::from_rotation_z(0.7);
        assert!(scene.objects[1]
            .pose
            .set_rotation(1, glam::Quat::from_rotation_z(90f32.to_radians())));
        let bent = skinned(&scene, 2, 1);
        assert!(
            (bent - glam::Vec3::new(1.05, 1.0, -0.05)).length() < 0.02,
            "{bent:?}"
        );
    }

    #[test]
    fn a_part_that_cannot_be_bound_is_refused_and_nothing_changes() {
        let unchanged = |scene: &Scene| {
            assert_eq!(scene.objects[2].skin, None);
            assert!(scene.objects[2].weights.is_none());
            assert_eq!(scene.parent_of(2), None);
        };

        // The target is not a rig.
        let mut scene = rig_and_bar();
        scene.objects[1].kind = ObjectKind::Mesh;
        assert!(scene.bind_to_rig(2, 1).is_err());
        unchanged(&scene);

        // A rig with no bones yet.
        let mut scene = rig_and_bar();
        scene.objects[1].skeleton = Default::default();
        assert!(scene.bind_to_rig(2, 1).is_err());
        unchanged(&scene);

        // A part with bones of its own.
        let mut scene = rig_and_bar();
        scene.objects[2]
            .skeleton
            .add_bone("own", None, glam::Vec3::ZERO);
        assert!(scene.bind_to_rig(2, 1).is_err());
        unchanged(&scene);

        // A locked part.
        let mut scene = rig_and_bar();
        scene.objects[2].locked = true;
        assert!(scene.bind_to_rig(2, 1).is_err());
        unchanged(&scene);

        // A part with no shape, and one that is not a mesh at all.
        let mut scene = rig_and_bar();
        scene.objects[2].mesh = None;
        assert!(scene.bind_to_rig(2, 1).is_err());
        unchanged(&scene);
        let mut scene = rig_and_bar();
        scene.objects[2].kind = ObjectKind::Camera(camera::Camera::default());
        assert!(scene.bind_to_rig(2, 1).is_err());
        unchanged(&scene);

        // Itself, and objects that do not exist.
        let mut scene = rig_and_bar();
        assert!(scene.bind_to_rig(2, 2).is_err());
        assert!(scene.bind_to_rig(9, 1).is_err());
        assert!(scene.bind_to_rig(2, 9).is_err());
        unchanged(&scene);

        // A rig that hangs below the part would make a loop.
        assert!(scene.set_parent(1, Some(2)));
        assert!(scene.bind_to_rig(2, 1).is_err());
        unchanged(&scene);
    }

    #[test]
    fn unbinding_drops_the_skin_and_the_weights_and_keeps_the_parent() {
        let mut scene = rig_and_bar();
        scene.bind_to_rig(2, 1).unwrap();
        assert!(scene.unbind_skin(2));
        assert_eq!(scene.objects[2].skin, None);
        assert!(scene.objects[2].weights.is_none());
        assert_eq!(scene.parent_of(2), Some(1));
        // Nothing left to unbind.
        assert!(!scene.unbind_skin(2));

        // A locked part keeps its skin.
        scene.bind_to_rig(2, 1).unwrap();
        scene.objects[2].locked = true;
        assert!(!scene.unbind_skin(2));
        assert!(scene.objects[2].skin.is_some());
    }

    #[test]
    fn deleting_a_bone_of_the_rig_renumbers_the_parts_weights_and_deleting_the_rig_frees_the_part() {
        let mut scene = rig_and_bar();
        scene.bind_to_rig(2, 1).unwrap();

        // The root goes: the arm becomes bone 0, and what the root held stays put.
        assert!(scene.remove_bone(1, 0));
        let weights = scene.objects[2].weights.as_ref().unwrap();
        assert!(share_on(&weights[1], 0) > 0.9);
        assert!(share_on(&weights[0], crate::rig::geodesic::STATIC_INFLUENCE_INDEX) > 0.9);
        assert_eq!(scene.objects[2].skin, Some(scene.objects[1].id));

        // Deleting the rig leaves the part unbound, in place. It is object 1 now.
        assert!(scene.remove_object(1));
        assert_eq!(scene.objects[1].skin, None);
        assert!(scene.objects[1].weights.is_none());
        assert_eq!(scene.parent_of(1), None);
    }

    #[test]
    fn a_bound_part_is_drawn_and_animated_with_its_rigs_pose() {
        let mut scene = rig_and_bar();
        scene.bind_to_rig(2, 1).unwrap();
        let states = scene.draw_states();
        assert!(states[2].weights.is_some());
        assert!(states[2].skinning.is_some());

        // The rig has no keys yet, so there is no animation for the part to play.
        assert!(scene.evaluate_at(0.5)[2].skinning.is_none());

        let quarter = glam::Quat::from_rotation_z(90f32.to_radians());
        scene.objects[1]
            .timeline
            .set_key(0.0, vec![glam::Quat::IDENTITY, glam::Quat::IDENTITY]);
        scene.objects[1]
            .timeline
            .set_key(1.0, vec![glam::Quat::IDENTITY, quarter]);
        let frames = scene.evaluate_at(1.0);
        let skinning = frames[2]
            .skinning
            .as_ref()
            .expect("the part follows the rig's keys");
        // The arm joint's matrix swings the far end of the bar up around (1, 0, 0).
        let swung = skinning[1].transform_point3(glam::Vec3::new(2.0, 0.0, 0.0));
        assert!(
            (swung - glam::Vec3::new(1.0, 1.0, 0.0)).length() < 1e-3,
            "{swung:?}"
        );
    }

    #[test]
    fn undo_takes_a_binding_back_off_and_redo_puts_it_on_again() {
        let mut scene = rig_and_bar();
        assert!(scene.change_with_undo(|scene| scene.bind_to_rig(2, 1).is_ok()));
        assert!(scene.objects[2].skin.is_some());
        assert!(scene.undo());
        assert_eq!(scene.objects[2].skin, None);
        assert!(scene.objects[2].weights.is_none());
        assert_eq!(scene.parent_of(2), None);
        assert!(scene.redo());
        assert!(scene.objects[2].skin.is_some());
        assert!(scene.objects[2].weights.is_some());
    }

    #[test]
    fn a_rename_is_one_undo_step_and_the_same_name_or_a_locked_object_changes_nothing() {
        let mut scene = scene_with_an_arm();
        assert!(scene.change_with_undo(|scene| {
            scene
                .rename_bone(0, 1, "wrist")
                .is_some_and(|(_, changed)| changed)
        }));
        assert_eq!(scene.objects[0].skeleton.bones[1].name, "wrist");
        assert!(scene.undo());
        assert_eq!(scene.objects[0].skeleton.bones[1].name, "arm");

        // The same name saves no undo step.
        assert!(!scene.change_with_undo(|scene| {
            scene
                .rename_bone(0, 1, "arm")
                .is_some_and(|(_, changed)| changed)
        }));
        assert!(scene.undo_stack.is_empty());

        // A locked object keeps its names, and unknown bones and objects are refused.
        assert!(scene.set_locked(0, true));
        assert!(scene.rename_bone(0, 1, "x").is_none());
        assert_eq!(scene.objects[0].skeleton.bones[1].name, "arm");
        assert!(scene.set_locked(0, false));
        assert!(scene.rename_bone(0, 9, "x").is_none());
        assert!(scene.rename_bone(9, 0, "x").is_none());
    }

    #[test]
    fn a_mirrored_move_moves_the_twin_and_a_locked_object_moves_nothing() {
        let mut scene = scene_with(1, 0);
        let root = scene.objects[0].skeleton.add_bone("root", None, glam::Vec3::ZERO);
        let left = scene.objects[0]
            .skeleton
            .add_bone("arm.L", Some(root), glam::Vec3::new(1.0, 1.0, 0.0));
        let right = scene.objects[0]
            .skeleton
            .add_bone("arm.R", Some(root), glam::Vec3::new(-1.0, 1.0, 0.0));
        assert!(scene.set_locked(0, true));
        assert!(!scene.move_joint_mirrored(0, left, glam::Vec3::new(2.0, 2.0, 0.0), true));
        assert!(scene.set_locked(0, false));
        assert!(scene.move_joint_mirrored(0, left, glam::Vec3::new(2.0, 2.0, 0.0), true));
        let world = scene.objects[0].skeleton.world_bind_matrices();
        let twin = world[right].transform_point3(glam::Vec3::ZERO);
        assert!((twin - glam::Vec3::new(-2.0, 2.0, 0.0)).length() < 1e-5);
    }

    #[test]
    fn only_meshes_cast_shadows_and_the_markers_of_cameras_lights_and_rigs_do_not() {
        let mut scene = scene_with(4, 0);
        scene.objects[1].kind = ObjectKind::Camera(camera::Camera::default());
        scene.objects[2].kind = ObjectKind::Light(light::Light::sun());
        scene.objects[3].kind = ObjectKind::Rig;
        let flags: Vec<bool> = scene
            .draw_states()
            .iter()
            .map(|state| state.casts_shadow)
            .collect();
        assert_eq!(flags, vec![true, false, false, false]);
    }

    #[test]
    fn an_imported_character_is_a_rig_with_one_bound_part_for_each_material_that_share_their_picture() {
        let mut scene = scene_with(1, 0);
        let image = tiny_image("atlas", 4, 4);
        let (skeleton, parts) = character_parts();
        let (rig, notes) = scene
            .import_rigged_character("Hero", skeleton, parts, &[Some(image.clone())], 1_000_000)
            .unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(rig, 1);
        assert_eq!(scene.objects.len(), 4);
        assert_eq!(scene.active_object, 1);

        let rig_object = &scene.objects[1];
        assert_eq!(rig_object.kind, ObjectKind::Rig);
        assert_eq!(rig_object.name, "Hero");
        assert_eq!(rig_object.skeleton.bones.len(), 2);
        assert_eq!(rig_object.pose.rotations.len(), 2);
        // A marker, so the rig can be clicked.
        assert!(rig_object.mesh.is_some());

        for part in [2usize, 3] {
            let object = &scene.objects[part];
            assert_eq!(object.kind, ObjectKind::Mesh);
            assert_eq!(object.skin, Some(rig_object.id));
            assert_eq!(scene.parent_of(part), Some(1));
            assert_eq!(object.weights.as_ref().unwrap().len(), 3);
            assert!(scene.skin_matrices_for(part).is_some());
        }
        assert_eq!(scene.objects[2].name, "Cloth");
        assert_eq!(scene.objects[2].material.base_color, [1.0, 0.5, 0.5]);
        assert_eq!(scene.objects[3].material.base_color, [0.25, 0.5, 0.5]);

        // Both parts wear the same picture, which is held once.
        assert_eq!(scene.images.len(), 1);
        let id = scene.objects[2].material.image.expect("the first part wears it");
        assert_eq!(scene.objects[3].material.image, Some(id));
        assert!(std::sync::Arc::ptr_eq(scene.image(id).unwrap(), &image));

        // The whole character is one undo step, and redo brings it back.
        assert!(scene.undo());
        assert_eq!(scene.objects.len(), 1);
        assert!(scene.images.is_empty());
        assert!(scene.redo());
        assert_eq!(scene.objects.len(), 4);
        assert_eq!(scene.images.len(), 1);
        assert!(std::sync::Arc::ptr_eq(scene.image(id).unwrap(), &image));
    }

    #[test]
    fn an_imported_static_model_is_a_group_of_unskinned_parts_that_share_their_picture() {
        let mut scene = scene_with(1, 0);
        let (_, mut parts) = character_parts();
        for part in parts.iter_mut() {
            part.weights.clear();
        }
        let (group, notes) = scene
            .import_rigged_character(
                "Prop",
                Skeleton::default(),
                parts,
                &[Some(tiny_image("atlas", 4, 4))],
                1_000_000,
            )
            .unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(scene.objects.len(), 4);
        // The group is an empty rig: no bones, a marker to click.
        assert_eq!(scene.objects[group].kind, ObjectKind::Rig);
        assert!(scene.objects[group].skeleton.bones.is_empty());
        for part in [2usize, 3] {
            let object = &scene.objects[part];
            assert_eq!(object.kind, ObjectKind::Mesh);
            assert_eq!(object.skin, None);
            assert!(object.weights.is_none());
            assert_eq!(scene.parent_of(part), Some(group));
            assert!(scene.skin_matrices_for(part).is_none());
        }
        // Moving the group moves the parts, and the picture is held once.
        scene.objects[group].transform.translation = glam::Vec3::new(3.0, 0.0, 0.0);
        let at = scene.world_matrix(2).transform_point3(glam::Vec3::ZERO);
        assert!((at - glam::Vec3::new(3.0, 0.0, 0.0)).length() < 1e-5);
        assert_eq!(scene.images.len(), 1);
        assert!(scene.undo());
        assert_eq!(scene.objects.len(), 1);
    }

    #[test]
    fn a_picture_that_does_not_fit_the_memory_budget_is_left_out_and_the_parts_still_come_in() {
        let mut scene = scene_with(1, 0);
        let (skeleton, parts) = character_parts();
        // The picture is 64 bytes and the budget 10.
        let (_, notes) = scene
            .import_rigged_character("Hero", skeleton, parts, &[Some(tiny_image("a", 4, 4))], 10)
            .unwrap();
        assert!(notes.iter().any(|note| note.contains("left out")), "{notes:?}");
        assert_eq!(scene.objects.len(), 4);
        assert!(scene.images.is_empty());
        assert_eq!(scene.objects[2].material.image, None);
        assert_eq!(scene.objects[3].material.image, None);
        // A picture that could not be read is not an error either.
        let mut other = scene_with(1, 0);
        let (skeleton, parts) = character_parts();
        assert!(other
            .import_rigged_character("Hero", skeleton, parts, &[None], 1_000_000)
            .is_ok());
        assert!(other.images.is_empty());
    }

    #[test]
    fn a_character_that_makes_no_sense_is_refused_and_nothing_changes() {
        let unchanged = |scene: &Scene| {
            assert_eq!(scene.objects.len(), 1);
            assert!(scene.undo_stack.is_empty());
            assert!(scene.images.is_empty());
        };
        let image = [Some(tiny_image("a", 4, 4))];

        // A rig with no bones.
        let mut scene = scene_with(1, 0);
        let (_, parts) = character_parts();
        assert!(scene
            .import_rigged_character("Hero", Skeleton::default(), parts, &image, 1_000_000)
            .is_err());
        unchanged(&scene);

        // No parts.
        let (skeleton, _) = character_parts();
        assert!(scene
            .import_rigged_character("Hero", skeleton, Vec::new(), &image, 1_000_000)
            .is_err());
        unchanged(&scene);

        // Weights for the wrong number of points.
        let (skeleton, mut parts) = character_parts();
        parts[1].weights.pop();
        assert!(scene
            .import_rigged_character("Hero", skeleton, parts, &image, 1_000_000)
            .is_err());
        unchanged(&scene);

        // A part with no shape.
        let (skeleton, mut parts) = character_parts();
        parts[0].mesh = crate::geometry::mesh::MeshData::default();
        parts[0].weights.clear();
        assert!(scene
            .import_rigged_character("Hero", skeleton, parts, &image, 1_000_000)
            .is_err());
        unchanged(&scene);
    }

    /// A rig of two bones and two parts, "Cloth" and "Skin", each one triangle
    /// weighted to both bones, and each wearing picture 0.
    fn character_parts() -> (Skeleton, Vec<ImportedPart>) {
        let mut skeleton = Skeleton::default();
        let root = skeleton.add_bone("root", None, glam::Vec3::ZERO);
        skeleton.add_bone("arm", Some(root), glam::Vec3::new(0.0, 1.0, 0.0));
        let triangle = || {
            let mut mesh = crate::geometry::mesh::MeshData::default();
            mesh.positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
            mesh.normals = vec![[0.0, 0.0, 1.0]; 3];
            mesh.uvs = vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
            mesh.indices = vec![0, 1, 2];
            mesh
        };
        let weights = || {
            vec![
                VertexWeights {
                    joint_indices: [0, 1, 0, 0],
                    weights: [0.5, 0.5, 0.0, 0.0],
                };
                3
            ]
        };
        let part = |name: &str, red: f32| ImportedPart {
            name: name.to_string(),
            mesh: triangle(),
            weights: weights(),
            material: material::Material {
                base_color: [red, 0.5, 0.5],
                ..material::Material::default()
            },
            image: Some(0),
            maps:[None; 5],
        };
        (skeleton, vec![part("Cloth", 1.0), part("Skin", 0.25)])
    }

    #[test]
    fn the_loaded_model_and_bad_indices_cannot_be_removed() {
    let mut scene = scene_with(3, 1);
        assert!(!scene.remove_object(0));
        assert!(!scene.remove_object(3));
        assert!(!scene.remove_object(99));
        assert_eq!(scene.objects.len(), 3);
        assert_eq!(scene.active_object, 1);
    }
}


#[cfg(test)]
mod smooth_key_tests {
    use super::*;

    #[test]
    fn keys_made_from_an_object_ease_between_moments() {
        let mut scene = Scene::default();
        scene.objects.push(Object::default());
        let object = &mut scene.objects[0];
        object.key_channels(0.0);
        object.transform.translation = glam::Vec3::new(4.0, 0.0, 0.0);
        object.key_channels(2.0);

        // A straight line would be at x = 1 a quarter of the way through.
        // Easing out of the first key means it has moved less than that.
        assert!(object.apply_channels(0.5));
        assert!(object.transform.translation.x > 0.0);
        assert!(object.transform.translation.x < 1.0);
        // The middle is still the middle (Leeme o na only me understand wetin i mean by that o).
        assert!(object.apply_channels(1.0));
        assert!((object.transform.translation.x - 2.0).abs() < 1e-4);
    }
}

#[cfg(test)]
mod recovering_mutex_tests {
    use super::*;

    #[test]
    fn a_recovering_mutex_keeps_working_after_a_panic_while_it_was_held() {
        let mutex = std::sync::Arc::new(RecoveringMutex::new(5));
        let held = mutex.clone();
        let result = std::thread::spawn(move || {
            let _guard = held.lock().unwrap();
            panic!("a panic while the lock is held");
        })
        .join();
        assert!(result.is_err());
        // A plain std Mutex would now refuse every lock; this one hands the
        // value back.
        assert_eq!(*mutex.lock().unwrap(), 5);
        assert!(mutex.try_lock().is_some());
    }

    #[test]
    fn try_lock_gives_up_while_the_lock_is_held() {
        let mutex = RecoveringMutex::new(1);
        {
            let _held = mutex.lock().unwrap();
            assert!(mutex.try_lock().is_none());
        }
        assert!(mutex.try_lock().is_some());
    }
}