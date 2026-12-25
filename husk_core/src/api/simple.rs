#[flutter_rust_bridge::frb(sync)] // Synchronous mode for simplicity of the demo
pub fn greet(name: String) -> String {
    format!("Hello, {name}!")
}


/// Casts a ray from a screen-space point (in pixels, matching the active
/// renderer's own width/height) and returns the world-space point where
/// it hits the currently loaded mesh, if any.
#[flutter_rust_bridge::frb(sync)]
pub fn pick(x: f64, y: f64) -> Option<(f32, f32, f32)> {
    crate::platform::ffi::with_active_renderer(|renderer| renderer.pick(x as f32, y as f32))
        .flatten()
        .map(|point| (point.x, point.y, point.z))
}

#[flutter_rust_bridge::frb(sync)]
pub fn place_bone(x: f64, y: f64, parent: Option<usize>) -> Option<(usize, f32, f32, f32)> {
    // The hit is in the object's own space, where its skeleton lives. The
    // transform is taken before locking the scene for the bones.
    let space = crate::scene::active_transform().1;
    let hit = if crate::scene::active_is_rig() {
        // A rig has no mesh to click inside. The bone goes on the plane that
        // faces the view and passes through its parent bone (through the rig
        // itself for the first bone), the way Blender puts a new bone on the
        // plane through its 3D cursor. Orbit and click again to change depth.
        let anchor = match parent {
            Some(parent_index) => {
                let active = crate::scene::active_object();
                let world_matrices = active.skeleton.world_bind_matrices();
                let position = world_matrices
                    .get(parent_index)?
                    .transform_point3(glam::Vec3::ZERO);
                space.point_to_world(position)
            }
            None => space.translation,
        };
        let on_plane = crate::platform::ffi::with_active_renderer(|renderer| {
            renderer.screen_to_view_plane(x as f32, y as f32, anchor)
        })
        .flatten()?;
        space.point_to_local(on_plane)
    } else {
        crate::platform::ffi::with_active_renderer(|renderer| {
            renderer.pick_inside(x as f32, y as f32)
        })
        .flatten()?
    };
    crate::scene::push_undo(None);
    let mut active = crate::scene::active_object();
    let skeleton = &mut active.skeleton;
    let local_position = match parent {
    Some(parent_index) => {
            let world_matrices = skeleton.world_bind_matrices();
            let parent_world = world_matrices[parent_index].transform_point3(glam::Vec3::ZERO);
            hit - parent_world
        }
        None => hit,
    };

    let name = format!("bone_{}", skeleton.bones.len());
    let index = skeleton.add_bone(&name, parent, local_position);

    let world = space.point_to_world(hit);
    Some((index, world.x, world.y, world.z))
}

/// Adds the default human skeleton to the active object, which must have no
/// bones yet, as one undo step. `scale` is the size compared with the template
/// (1.0 is about 1.98 units tall, standing on the object's origin and facing
/// +Z). Skin weights are not computed: use compute_weights afterwards. False,
/// changing nothing, when the object has bones, is locked, or the size is not a
/// positive number.
#[flutter_rust_bridge::frb(sync)]
pub fn add_default_humanoid(scale: f32) -> bool {
    crate::scene::add_active_humanoid(scale)
}

/// The point inside the active object under screen pixel (x, y): halfway
/// between where the ray enters and leaves it, in the object's own space (the
/// same point the Place bones tool uses). None when the click misses it.
#[flutter_rust_bridge::frb(sync)]
pub fn point_inside_active(x: f64, y: f64) -> Option<(f32, f32, f32)> {
    crate::platform::ffi::with_active_renderer(|renderer| {
        renderer.pick_inside(x as f32, y as f32)
    })
    .flatten()
    .map(|point| (point.x, point.y, point.z))
}

/// Adds the default human skeleton to the active object, which must have no
/// bones yet, fitted to five clicks (each from `point_inside_active`): the chin,
/// the groin, and on one side the wrist, the elbow and the knee. The floor is
/// the lowest point of the object's mesh. One undo step. Skin weights are not
/// computed: use compute_weights afterwards. False, changing nothing, when the
/// object has bones, is locked, has no mesh, or the clicks make no sense (the
/// chin, groin, knee and floor must be in that order from top to bottom).
#[flutter_rust_bridge::frb(sync)]
pub fn add_fitted_humanoid(
    chin: (f32, f32, f32),
    groin: (f32, f32, f32),
    wrist: (f32, f32, f32),
    elbow: (f32, f32, f32),
    knee: (f32, f32, f32),
) -> bool {
    let Some(floor) = crate::platform::ffi::with_active_renderer(|renderer| {
        renderer
            .mesh_positions()
            .iter()
            .map(|position| position[1])
            .fold(f32::MAX, f32::min)
    }) else {
        return false;
    };
    let point = |value: (f32, f32, f32)| glam::Vec3::new(value.0, value.1, value.2);
    crate::scene::add_active_fitted_humanoid(crate::rig::humanoid::HumanLandmarks {
        chin: point(chin),
        groin: point(groin),
        wrist: point(wrist),
        elbow: point(elbow),
        knee: point(knee),
        floor,
    })
}

/// The size at which a body `body_height` tall fills `share` (0 to 1) of the
/// viewport's height where the camera is looking. 1.0 when there is no
/// viewport or the numbers make no sense.
#[flutter_rust_bridge::frb(sync)]
pub fn view_fill_scale(body_height: f32, share: f32) -> f32 {
    if !(body_height > 0.0) || !share.is_finite() || share <= 0.0 {
        return 1.0;
    }
    crate::platform::ffi::with_active_renderer(|renderer| {
        renderer.view_fill_scale(body_height, share)
    })
    .unwrap_or(1.0)
}

/// Adds Face Basic, the jaw and the two eyes, to the active object, which must
/// have the human body (Add > Human rig, or Fit human). The face is sized from
/// the body's neck and head and mirrored across the body's middle. One undo
/// step. Skin weights are not computed: use compute_weights afterwards. False,
/// changing nothing, for an object without that body, one that has the face
/// already, or a locked object.
#[flutter_rust_bridge::frb(sync)]
pub fn add_face_basic() -> bool {
    crate::scene::add_active_face()
}

/// The point of the active object's surface under screen pixel (x, y), in the
/// object's own space: the nearest thing the click touches. None when the click
/// misses it.
#[flutter_rust_bridge::frb(sync)]
pub fn point_on_surface_active(x: f64, y: f64) -> Option<(f32, f32, f32)> {
    // The scene is asked first, before the renderer is locked.
    let space = crate::scene::active_transform().1;
    let world = crate::platform::ffi::with_active_renderer(|renderer| {
        renderer.pick(x as f32, y as f32)
    })
    .flatten()?;
    let local = space.point_to_local(world);
    Some((local.x, local.y, local.z))
}

/// Adds a head with a face to the active object, which must have no bones yet,
/// fitted to three clicks: the chin (from `point_inside_active`), an eye (from
/// `point_on_surface_active`) and the jaw hinge (from `point_inside_active`). It
/// makes a `head` joint, the jaw and both eyes. One undo step. Skin weights are
/// not computed: use compute_weights afterwards. False, changing nothing, when
/// the object has bones, is locked, or the clicks make no sense (the eye and the
/// hinge must be above the chin).
#[flutter_rust_bridge::frb(sync)]
pub fn add_fitted_face(
    chin: (f32, f32, f32),
    eye: (f32, f32, f32),
    hinge: (f32, f32, f32),
) -> bool {
    let point = |value: (f32, f32, f32)| glam::Vec3::new(value.0, value.1, value.2);
    crate::scene::add_active_head_face(crate::rig::humanoid::HeadLandmarks {
        chin: point(chin),
        eye: point(eye),
        hinge: point(hinge),
    })
}


/// Adds Face Full, the lips, brows, lids, cheeks and nose, to the active object,
/// which must have the jaw and eyes of Face Basic (Add > Human rig, Fit human,
/// Add face or Fit face). Sized from the jaw and eyes and mirrored across the
/// face's middle. One undo step. Skin weights are not computed: use
/// compute_weights afterwards. False, changing nothing, for an object without
/// that jaw and eyes, one that has these joints already, or a locked object.
#[flutter_rust_bridge::frb(sync)]
pub fn add_face_details() -> bool {
    crate::scene::add_active_face_details()
}

/// Adds the twist joints of both forearms (two on each, a third and two thirds of
/// the way from the elbow to the wrist) to the active object, which must have the
/// human body. They carry the hand's twist along the forearm. One undo step. Skin
/// weights are not computed: use compute_weights afterwards, which spreads the
/// forearm's weight along them. False, changing nothing, for an object without
/// that body, one that has them already, or a locked object.
#[flutter_rust_bridge::frb(sync)]
pub fn add_forearm_twist() -> bool {
    crate::scene::add_active_forearm_twist()
}


/// How far bone `bone_index` is rolled in the current pose: its turn about its
/// own axis (the way it lies from its parent), in degrees from -180 to 180. 0 for
/// a root, a bone that does not exist, or a bone that is not rolled.
#[flutter_rust_bridge::frb(sync)]
pub fn bone_roll(bone_index: usize) -> f32 {
    let active = crate::scene::active_object();
    let Some(bone) = active.skeleton.bones.get(bone_index) else {
        return 0.0;
    };
    let axis = bone.local_position.normalize_or_zero();
    if axis == glam::Vec3::ZERO {
        return 0.0;
    }
    let rotation = active
        .pose
        .rotations
        .get(bone_index)
        .copied()
        .unwrap_or(glam::Quat::IDENTITY);
    crate::rig::twist::twist_angle(rotation, axis).to_degrees()
}

/// Where the roll dial of bone `bone_index` goes: the place of the joint and the
/// direction of its bone (the way it lies from its parent), both in the scene
/// and in the current pose. The dial is a ring around that place, at a right angle
/// to that direction (see `gizmo_ring` and `ring_drag_angle`). None for a root or
/// a bone that does not exist.
#[flutter_rust_bridge::frb(sync)]
pub fn bone_roll_dial(bone_index: usize) -> Option<((f32, f32, f32), (f32, f32, f32))> {
    // The object's placement is taken before the scene is locked for the pose.
    let model = crate::scene::active_transform().1.to_matrix();
    let (here, along) = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;
        let parent = skeleton.bones.get(bone_index)?.parent?;
        pose.ensure_covers(&skeleton);
        let positions = pose.posed_joint_positions(&skeleton);
        let here = *positions.get(bone_index)?;
        let along = here - *positions.get(parent)?;
        (here, along)
    };
    let axis = model.transform_vector3(along).normalize_or_zero();
    if axis == glam::Vec3::ZERO {
        return None;
    }
    let origin = model.transform_point3(here);
    Some(((origin.x, origin.y, origin.z), (axis.x, axis.y, axis.z)))
}

/// Rolls one bone: turns it about its own axis (the way it lies from its parent)
/// to an absolute angle in degrees (a swing it has is kept: only its twist is
/// set), and uploads the skinning.
/// A joint that follows it with a twist rule turns by its share. False when the
/// bone does not exist or is a root with no axis.
#[flutter_rust_bridge::frb(sync)]
pub fn roll_bone(bone_index: usize, angle_degrees: f32) -> bool {
    // A drag of the slider is one undo step, as with the other posing tools.
    crate::scene::push_undo(Some("pose"));
    let skin_matrices = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;
        if bone_index >= skeleton.bones.len() {
            return false;
        }
        let axis = skeleton.bones[bone_index].local_position.normalize_or_zero();
        if axis == glam::Vec3::ZERO {
            return false;
        }
        pose.ensure_covers(&skeleton);
         let rolled = crate::rig::twist::with_roll(
            pose.rotations
                .get(bone_index)
                .copied()
                .unwrap_or(glam::Quat::IDENTITY),
            axis,
            angle_degrees.to_radians(),
        );
        // A joint with a rotation limit stores the rotation inside it, so the
        // slider reads back what is drawn.
        let rolled = match &skeleton.bones[bone_index].limit {
            Some(limit) => limit.clamp(rolled),
            None => rolled,
        };
        if !pose.set_rotation(bone_index, rolled) {

        return false;
        }
        pose.skinning_matrices(&skeleton)
    };
    crate::platform::ffi::with_active_renderer(|renderer| renderer.set_bone_matrices(&skin_matrices));
    true
}


/// How far a joint may turn on each axis of its pose rotation, in degrees:
/// `Some((min, max))` for an axis that is limited, None for one that turns freely.
/// The axes are the joint's own, turned X first, then Y, then Z (see `rig::limits`).
pub struct BoneLimit {
    pub x: Option<(f32, f32)>,
    pub y: Option<(f32, f32)>,
    pub z: Option<(f32, f32)>,
}

/// The rotation limit of bone `bone_index` of the active object, in degrees. A
/// bone with no limit, or one that does not exist, has no limited axis.
#[flutter_rust_bridge::frb(sync)]
pub fn bone_limit(bone_index: usize) -> BoneLimit {
    let active = crate::scene::active_object();
    let limit = active
        .skeleton
        .bones
        .get(bone_index)
        .and_then(|bone| bone.limit)
        .unwrap_or_default();
    let degrees = |axis: Option<(f32, f32)>| {
        axis.map(|(low, high)| {
            (
                (low.to_degrees() * 100.0).round() / 100.0,
                (high.to_degrees() * 100.0).round() / 100.0,
            )
        })
    };
    BoneLimit {
        x: degrees(limit.x),
        y: degrees(limit.y),
        z: degrees(limit.z),
    }
}

/// Sets how far bone `bone_index` of the active object may turn, as one undo step
/// (typing or scrubbing in quick succession is one step). Each number is held
/// between -180 and 180 degrees and `max` is held at or above `min`. A limit with
/// no limited axis frees the bone. The pose keeps its rotations: the limit holds
/// them when the pose is drawn, so the skin follows at once. False, changing
/// nothing, for an unknown bone, a locked object or a number that is not a number.
#[flutter_rust_bridge::frb(sync)]
pub fn set_bone_limit(bone_index: usize, limit: BoneLimit) -> bool {
    let axes = [limit.x, limit.y, limit.z];
    if !axes
        .iter()
        .flatten()
        .all(|(low, high)| low.is_finite() && high.is_finite())
    {
        return false;
    }
    let held = |axis: Option<(f32, f32)>| {
        axis.map(|(low, high)| {
            let low = low.clamp(-180.0, 180.0);
            let high = high.clamp(-180.0, 180.0).max(low);
            (low.to_radians(), high.to_radians())
        })
    };
    let wanted = crate::rig::limits::RotationLimit {
        x: held(limit.x),
        y: held(limit.y),
        z: held(limit.z),
    };
    let wanted = if wanted.is_empty() { None } else { Some(wanted) };
    // The scene is changed first, and its lock is let go before the pose is read.
    if !crate::scene::set_active_bone_limit(bone_index, wanted) {
        return false;
    }
    let skin_matrices = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;
        pose.ensure_covers(&skeleton);
        pose.skinning_matrices(&skeleton)
    };
    crate::platform::ffi::with_active_renderer(|renderer| renderer.set_bone_matrices(&skin_matrices));
    true
}

/// Adds the fingers of both hands (15 joints each: the thumb's three and the
/// three of each of the other four fingers) to the active object, which must have
/// the human body. They are sized by the forearm and follow its direction, and the
/// right hand mirrors the left across the body's middle. One undo step. Skin
/// weights are not computed: use compute_weights afterwards. False, changing
/// nothing, for an object without that body, one that has fingers already, or a
/// locked object.
#[flutter_rust_bridge::frb(sync)]
pub fn add_fingers() -> bool {
    crate::scene::add_active_fingers()
}

/// Returns the number of bones placed so far in the current skeleton.
#[flutter_rust_bridge::frb(sync)]
pub fn bone_count() -> usize {
    crate::scene::active_object().skeleton.bones.len()
}

/// Runs auto skin-weighting (Section 3c's naive distance-based scheme)
/// against the current skeleton and the active mesh, storing the result
/// for inspection/editing. Returns false if there's no active renderer or
/// no bones placed yet.
#[flutter_rust_bridge::frb(sync)]
pub fn compute_weights() -> bool {
    let computed = crate::platform::ffi::with_active_renderer(|renderer| {
        let active = crate::scene::active_object();
        let skeleton = &active.skeleton;
        if skeleton.bones.is_empty() {
        return None;
        }
        let world_matrices = skeleton.world_bind_matrices();
        let geodesic = crate::rig::geodesic::compute_geodesic_weights(
            &skeleton,
            &world_matrices,
            renderer.mesh_positions(),
            renderer.mesh_indices(),
        );
        Some(geodesic.unwrap_or_else(|| {
            crate::rig::skinning::compute_skin_weights(
                &skeleton,
                &world_matrices,
                renderer.mesh_positions(),
            )
        }))

    })
    .flatten();

    match computed {
        Some(weights) => {
            crate::platform::ffi::with_active_renderer(|renderer| renderer.update_vertex_weights(&weights));
            crate::scene::push_undo(None);
            crate::scene::active_object().weights = Some(weights);
            true
        }
        None => false,
    }
}

/// Returns the given vertex's currently dominant bone and its weight, if
/// weights have been computed yet.
#[flutter_rust_bridge::frb(sync)]
pub fn get_vertex_dominant_bone(vertex_index: usize) -> Option<(usize, f32)> {
    let active = crate::scene::active_object();
    let weights = active.weights.as_ref()?;
    let vertex_weights = weights.get(vertex_index)?;
    Some((
        vertex_weights.joint_indices[0] as usize,
        vertex_weights.weights[0],
    ))
}

/// Rotates one bone to an absolute angle (degrees, around Z) measured
/// from its original bind pose — not from wherever it currently is — so
/// repeated calls don't compound. Recomputes skinning matrices for the
/// whole skeleton and uploads them to the GPU. Returns false if the bone
/// index is out of range or there's no active renderer.

#[flutter_rust_bridge::frb(sync)]
pub fn rotate_bone(bone_index: usize, angle_degrees: f32) -> bool {
    let skin_matrices = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;
        if bone_index >= skeleton.bones.len() {
            return false;
        }
        pose.ensure_covers(&skeleton);
        if !pose.set_rotation(
            bone_index,
            glam::Quat::from_rotation_z(angle_degrees.to_radians()),
        ) {
            return false;
        }
        pose.skinning_matrices(&skeleton)
    };

    crate::platform::ffi::with_active_renderer(|renderer| renderer.set_bone_matrices(&skin_matrices));

    true
}


/// Drags a joint: rotates the joint's PARENT in 3D, around the parent's
/// own position, so the dragged joint swings onto the cursor at screen
/// pixel (x, y). The cursor is projected onto a plane through the joint
/// that faces the camera, so the joint can move in any direction the
/// camera sees (orbit the camera to bend front/back). Returns false for
/// root joints, bad indices, or when there's no active renderer.
#[flutter_rust_bridge::frb(sync)]
pub fn drag_bone(bone_index: usize, x: f64, y: f64) -> bool {
    crate::scene::push_undo(Some("pose"));
    // Joints live in the object's own space; the cursor and the camera's
    // drag plane are in the scene. Taken before any scene lock.
    let space = crate::scene::active_transform().1;
    let joint_position = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;
      pose.ensure_covers(&skeleton);
        match pose.posed_joint_positions(&skeleton).get(bone_index) {
            Some(position) => *position,
            None => return false,
        }
    };

    let Some(target) = crate::platform::ffi::with_active_renderer(|renderer| {
renderer.screen_to_view_plane(x as f32, y as f32, space.point_to_world(joint_position))
    })
    .flatten() else {
        return false;
    };

    let skin_matrices = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;
        if !pose.aim_joint_at(&skeleton, bone_index, space.point_to_local(target)) {
        return false;
        }
        pose.skinning_matrices(&skeleton)
    };

    crate::platform::ffi::with_active_renderer(|renderer| renderer.set_bone_matrices(&skin_matrices));
    true
}


/// IK drag: moves the joint onto the cursor at screen pixel (x, y) by
/// bending the two joints above it (drag an ankle and the hip and knee
/// follow). The cursor is projected onto a plane through the joint that
/// faces the camera. Returns false if the joint lacks a parent and
/// grandparent, or there's no active renderer.
#[flutter_rust_bridge::frb(sync)]
pub fn drag_limb(bone_index: usize, x: f64, y: f64) -> bool {
    crate::scene::push_undo(Some("pose"));
    // Joints live in the object's own space; the cursor and the camera's
    // drag plane are in the scene. Taken before any scene lock.
    let space = crate::scene::active_transform().1;
let joint_position = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;
pose.ensure_covers(&skeleton);
        match pose.posed_joint_positions(&skeleton).get(bone_index) {
            Some(position) => *position,
            None => return false,
        }
    };

    let Some((target, toward_viewer)) = crate::platform::ffi::with_active_renderer(|renderer| {
        renderer
            .screen_to_view_plane(x as f32, y as f32, space.point_to_world(joint_position))
        .map(|point| (point, -renderer.view_forward()))
    })
    .flatten() else {
        return false;
    };

    let skin_matrices = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;
        if !pose.solve_two_bone_ik(
            &skeleton,
            bone_index,
            space.point_to_local(target),
            space.direction_to_local(toward_viewer),
        ) {
        return false;
        }
        pose.skinning_matrices(&skeleton)
    };

    crate::platform::ffi::with_active_renderer(|renderer| renderer.set_bone_matrices(&skin_matrices));
    true
}

/// Puts every joint back to its rest pose, keeping the skeleton and
/// skin weights as they are.
#[flutter_rust_bridge::frb(sync)]
pub fn reset_pose() {
    let mut active = crate::scene::active_object();
    let crate::scene::Object { skeleton, pose, .. } = &mut *active;
    *pose = crate::animation::pose::Pose::rest_for(&skeleton);
    crate::platform::ffi::with_active_renderer(|renderer| renderer.set_bone_matrices(&[]));
}

/// Undo for bone placement: removes the most recently placed bone and
/// returns (true, its parent) so the caller can select that parent, or
/// (false, None) if there is nothing to remove. Skin weights computed
/// earlier still refer to the old bone list, so recompute them afterward.
#[flutter_rust_bridge::frb(sync)]
pub fn undo_last_bone() -> (bool, Option<usize>) {
    let (skin_matrices, parent) = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;
        let Some(removed) = skeleton.bones.pop() else {
        return (false, None);
        };
        pose.rotations.truncate(skeleton.bones.len());
        (pose.skinning_matrices(&skeleton), removed.parent)
    };
    crate::platform::ffi::with_active_renderer(|renderer| renderer.set_bone_matrices(&skin_matrices));
    (true, parent)
}

/// Records the current pose as a keyframe at `time` (seconds). A key
/// already at that time is replaced. Returns how many keys there are now.
#[flutter_rust_bridge::frb(sync)]
pub fn add_keyframe(time: f32) -> usize {
    // Everything that is not a bone (placement, look, lens, light) is keyed
    // at the same moment as the pose. The lock is released before the next
    // line takes it again.
crate::scene::push_undo(None);
    crate::scene::active_object().key_channels(time);
    let mut active = crate::scene::active_object();
    let crate::scene::Object { skeleton, pose, timeline, .. } = &mut *active;
    pose.ensure_covers(&skeleton);
    let rotations: Vec<glam::Quat> = pose
        .rotations
        .iter()
        .take(skeleton.bones.len())
        .copied()
        .collect();
    timeline.set_key_with_offset(time, rotations, pose.root_offset);
        timeline.keys.len()
}

/// The time (seconds) of every keyframe, earliest first.
#[flutter_rust_bridge::frb(sync)]
pub fn keyframe_times() -> Vec<f32> {
    crate::scene::active_object().key_times()
}

/// Deletes the keyframe nearest `time` if one is within 0.05 s of it.
/// Returns whether a key was removed.
#[flutter_rust_bridge::frb(sync)]
pub fn delete_keyframe_at(time: f32) -> bool {
let has_key = crate::scene::active_object()
        .key_times()
        .iter()
        .any(|key| (key - time).abs() <= 0.05);
    if has_key {
        crate::scene::push_undo(None);
    }
    crate::scene::active_object().remove_keys_near(time, 0.05)
}

/// Poses the character as the keyframes say it looks at `time` (seconds).
/// Returns false, leaving the pose alone, if there are no keyframes.
#[flutter_rust_bridge::frb(sync)]
pub fn seek_to_time(time: f32) -> bool {
    // Every object in the scene is set to how its animation says it is at
    // this moment, and then the renderer is told.
    let frames = crate::scene::evaluate_at(time);
    let animated = frames
        .iter()
        .any(|frame| frame.placed || frame.skinning.is_some());
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
        for frame in &frames {
            if let Some(skinning) = &frame.skinning {
                renderer.set_object_bone_matrices(frame.index, skinning);
            }
            // A child follows its parent even when it has no keys of its own.
            renderer.set_object_model(frame.index, frame.model);
            if frame.placed {
            // (the placement is set above, for every object)
                renderer.set_object_material(frame.index, &frame.material);
            }
        }
    });
    // The animation may have moved the scene camera or changed a light.
    push_scene_camera();
    push_scene_lights();
    animated
}

/// Makes the keys repeat: a cycle runs from the first key until
/// `end_time` (seconds), then starts over, over and over. `end_time` has
/// to be past the last key. Returns whether the repeat was set.
#[flutter_rust_bridge::frb(sync)]
pub fn set_repeat_end(end_time: f32) -> bool {
    crate::scene::active_object()
        .timeline
        .set_cycle_end(end_time)
}

/// Stops the keys from repeating.
#[flutter_rust_bridge::frb(sync)]
pub fn clear_repeat() {
    crate::scene::active_object().timeline.cycle_period = None;
}

/// How long one repeat of the keys lasts (seconds), or None if they don't repeat.
#[flutter_rust_bridge::frb(sync)]
pub fn repeat_period() -> Option<f32> {
    crate::scene::active_object()
        .timeline
        .effective_period()
}

/// Moves the whole character so its root joint follows the cursor at
/// screen pixel (x, y), on a plane through the root that faces the camera.
/// Returns false if there is no skeleton or no active renderer.
#[flutter_rust_bridge::frb(sync)]
pub fn move_character(x: f64, y: f64) -> bool {
    crate::scene::push_undo(Some("pose"));
    // The root offset lives in the object's own space; the cursor and the
    // camera's drag plane are in the scene. Taken before any scene lock.
    let space = crate::scene::active_transform().1;
    let (root_position, rest_position) = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;        
        pose.ensure_covers(&skeleton);
        let Some(root_index) = skeleton.bones.iter().position(|bone| bone.parent.is_none())
        else {
            return false;
        };
        let rest = skeleton.world_bind_matrices()[root_index].transform_point3(glam::Vec3::ZERO);
        (rest + pose.root_offset, rest)
    };

    let Some(target) = crate::platform::ffi::with_active_renderer(|renderer| {
renderer.screen_to_view_plane(x as f32, y as f32, space.point_to_world(root_position))
    })
    .flatten() else {
        return false;
    };

    let skin_matrices = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;
        pose.root_offset = space.point_to_local(target) - rest_position;
        pose.skinning_matrices(&skeleton)
    };
    crate::platform::ffi::with_active_renderer(|renderer| renderer.set_bone_matrices(&skin_matrices));
    true
}

/// Switches the viewport between Normal quality (`high` on: anti-aliasing) and
/// Low quality (off). Later this also switches shadows. Returns whether the
/// viewport is in the asked state now.
#[flutter_rust_bridge::frb(sync)]
pub fn set_render_quality(high: bool) -> bool {
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.set_high_quality(high))
        .unwrap_or(false)
}

/// Draws every object with the UV checker (a grid that follows the texture
/// coordinates, redder towards the right of the image and greener towards the
/// bottom) instead of its look, or with its normal look. Returns whether the
/// checker is on now.
#[flutter_rust_bridge::frb(sync)]
pub fn set_uv_checker(enabled: bool) -> bool {
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_uv_checker(enabled);
        renderer.uv_checker()
    })
    .unwrap_or(false)
}

/// Whether the viewport is drawing the UV checker.
#[flutter_rust_bridge::frb(sync)]
pub fn uv_checker() -> bool {
    crate::platform::ffi::with_active_renderer(|renderer| renderer.uv_checker())
        .unwrap_or(false)
}

/// Zooms the camera: a factor above 1 moves it away, below 1 closer.
#[flutter_rust_bridge::frb(sync)]
pub fn zoom_camera(factor: f64) {
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.zoom(factor as f32));
}

/// Makes the character travel at `speed` units per second along the
/// camera's right-hand direction as it looks right now (negative goes
/// left), starting at the first key. Combines with keyed movement and
/// repeats. Returns false if there is no active renderer.
#[flutter_rust_bridge::frb(sync)]
pub fn set_travel_speed(speed: f32) -> bool {
    let Some(right) = crate::platform::ffi::with_active_renderer(|renderer| renderer.view_right()) else {
        return false;
    };
    // Root motion is stored in the object's own space (as in Blender), so
    // the scene-space velocity is carried into it, before the scene lock.
    let velocity = crate::scene::active_transform()
        .1
        .to_matrix()
        .inverse()
        .transform_vector3(right * speed);
    let mut active = crate::scene::active_object();
    let timeline = &mut active.timeline;
    timeline.travel_velocity = velocity;
    timeline.travel_speed = speed;
    true
}

/// The Travel slider's current value (units per second).
#[flutter_rust_bridge::frb(sync)]
pub fn travel_speed() -> f32 {
    crate::scene::active_object().timeline.travel_speed
}

/// Screen-space (pixel) position of every joint in its current posed
/// state, indexed the same as the skeleton's bones. An entry is None if
/// that joint is behind the camera.
#[flutter_rust_bridge::frb(sync)]
pub fn joint_screen_positions() -> Vec<Option<(f32, f32)>> {
    // Joints are in the object's own space; the screen needs scene space.
    let model = crate::scene::active_transform().1.to_matrix();
    let positions = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;
    pose.ensure_covers(&skeleton);
        pose.posed_joint_positions(&skeleton)
    };

    crate::platform::ffi::with_active_renderer(|renderer| {
        positions
            .iter()
            .map(|p| renderer.project_to_screen(model.transform_point3(*p)))
            .collect()
    })
    .unwrap_or_default()
}

#[flutter_rust_bridge::frb(sync)]
pub fn bone_parents() -> Vec<Option<usize>> {
    crate::scene::active_object()
        .skeleton
        .bones
        .iter()
        .map(|bone| bone.parent)
        .collect()
}



/// Deletes bone `bone` of the active object as one undo step. The weights, the
/// pose and every key are renumbered with it, and parts that followed the bone
/// follow its parent instead. False, changing nothing, for an unknown bone or a
/// locked object.
#[flutter_rust_bridge::frb(sync)]
pub fn delete_bone(bone: usize) -> bool {
    if !crate::scene::remove_active_bone(bone) {
        return false;
    }
    rebuild_renderer_from_scene();
    true
}

/// Drags joint `bone` onto the cursor at screen pixel (x, y), on a plane
/// through the joint that faces the camera, and leaves it there at rest.
/// With `save_undo` a drag is one undo step; without it (a grab, which saved its
/// own step) none is saved. With `mirror` on, the joint with the flipped name
/// (`arm.L` and `arm.R`) moves to the other side as well. False, changing
/// nothing, for an unknown bone, a
/// locked object, or when there is no active renderer.
#[flutter_rust_bridge::frb(sync)]
pub fn move_joint_to_cursor(bone: usize, x: f64, y: f64, save_undo: bool, mirror: bool) -> bool {
    // Joints live in the object's own space; the cursor and the camera's
    // drag plane are in the scene. Taken before any scene lock.
    let space = crate::scene::active_transform().1;
    let joint_world = {
        let active = crate::scene::active_object();
        let world_matrices = active.skeleton.world_bind_matrices();
        let Some(matrix) = world_matrices.get(bone) else {
            return false;
        };
        space.point_to_world(matrix.transform_point3(glam::Vec3::ZERO))
    };
    let Some(target) = crate::platform::ffi::with_active_renderer(|renderer| {
        renderer.screen_to_view_plane(x as f32, y as f32, joint_world)
    })
    .flatten() else {
        return false;
    };
    let target_local = space.point_to_local(target);
    let moved = if save_undo {
        crate::scene::move_active_joint(bone, target_local, mirror)
    } else {
        crate::scene::move_active_joint_quietly(bone, target_local, mirror)
    };
    if !moved {
        return false;
    }
    let skin_matrices = {
        let mut active = crate::scene::active_object();
        let crate::scene::Object { skeleton, pose, .. } = &mut *active;
        pose.ensure_covers(&skeleton);
        pose.skinning_matrices(&skeleton)
    };
    crate::platform::ffi::with_active_renderer(|renderer| renderer.set_bone_matrices(&skin_matrices));
    true
}

/// Starts a grab: everything it does until `grab_cancel` is one undo step.
/// False, changing nothing, when the active object cannot be edited.
#[flutter_rust_bridge::frb(sync)]
pub fn grab_begin() -> bool {
    crate::scene::begin_grab()
}

/// Adds a joint below joint `parent` of the active object, in the same place
/// as `parent`, ready to be dragged out (Blender's Extrude on a bone's tip).
/// Call `grab_begin` first. Returns its number, or None, changing nothing, for
/// an unknown joint or a locked object.
#[flutter_rust_bridge::frb(sync)]
pub fn extrude_joint(parent: usize) -> Option<usize> {
    crate::scene::extrude_active_joint(parent)
}

/// Takes back everything since `grab_begin`: a moved joint goes back, an
/// extruded joint is gone. False, changing nothing, when nothing was saved.
#[flutter_rust_bridge::frb(sync)]
pub fn grab_cancel() -> bool {
    if !crate::scene::cancel_grab() {
        return false;
    }
    rebuild_renderer_from_scene();
    true
}

/// Mirrors joint `bone` of the active object, and every joint below it, across
/// the centre (the plane x = 0 of the object's own space) as one undo step.
/// Returns the copy of `bone`, or None, changing nothing, for an unknown joint
/// or a locked object.
#[flutter_rust_bridge::frb(sync)]
pub fn symmetrize_bone(bone: usize) -> Option<usize> {
    crate::scene::symmetrize_active_bone(bone).and_then(|made| made.first().copied())
}

/// The name of bone `bone` of the active object, or None for an unknown bone.
#[flutter_rust_bridge::frb(sync)]
pub fn bone_name(bone: usize) -> Option<String> {
    crate::scene::active_object()
        .skeleton
        .bones
        .get(bone)
        .map(|bone| bone.name.clone())
}

/// Renames bone `bone` of the active object as one undo step. A name another
/// bone has gets a number, and an empty name becomes the default name, as in
/// Blender. Returns the name the bone has now, or None, changing nothing, for an
/// unknown bone or a locked object.
#[flutter_rust_bridge::frb(sync)]
pub fn rename_bone(bone: usize, name: String) -> Option<String> {
    crate::scene::rename_active_bone(bone, &name)
}

/// Clears the current skeleton and any computed weights, so you can
/// start placing bones over from a clean state.
#[flutter_rust_bridge::frb(sync)]
pub fn reset_skeleton() {
    crate::scene::push_undo(None);
    {
        let mut active = crate::scene::active_object();
        let name = std::mem::take(&mut active.name);
        let transform = active.transform;
        let material = active.material;
        let kind = active.kind;
        let channels = std::mem::take(&mut active.channels);
        let id = active.id;
        let parent = active.parent;
        let locked = active.locked;
        let mesh = active.mesh.clone();
        let layers = active.layers.take();
        *active = crate::scene::Object {
            layers,
            name,
            transform,
            material,
            kind,
            channels,
            id,
            parent,
            locked,
            mesh,
            ..crate::scene::Object::default()
        };

    }
    crate::platform::ffi::with_active_renderer(|renderer| renderer.set_bone_matrices(&[]));
}

/// Turns the viewport to one of the six standard views ("front", "back",
/// "right", "left", "top" or "bottom"), which are orthographic, as Blender's
/// numpad views are. False, changing nothing, for any other name.
#[flutter_rust_bridge::frb(sync)]
pub fn set_standard_view(name: String) -> bool {
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.set_standard_view(&name))
        .unwrap_or(false)
}

/// Switches the viewport between perspective and orthographic (Blender's
/// numpad 5). Returns whether it is orthographic now.
#[flutter_rust_bridge::frb(sync)]
pub fn toggle_orthographic() -> bool {
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
        let on = !renderer.orthographic();
        renderer.set_orthographic(on);
        on
    })
    .unwrap_or(false)
}

/// Slides the camera's view by a drag of (dx, dy) render pixels, as with the
/// middle mouse button and Shift in Blender: the scene follows the cursor.
#[flutter_rust_bridge::frb(sync)]
pub fn pan_camera(dx: f64, dy: f64) {
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.pan(dx as f32, dy as f32));
}


#[flutter_rust_bridge::frb(sync)]
pub fn frame_all() -> bool {
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.frame_all())
        .unwrap_or(false)
}

#[flutter_rust_bridge::frb(sync)]
pub fn frame_selected() -> bool {
    // The scene knows which object is active; it is asked before the
    // renderer is locked.
    let active = crate::scene::object_list().1;
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.frame_object(active))
        .flatten()
        .is_some()
}

/// Orbits the camera by the given angle deltas (radians) around its
/// current target. Positive delta_yaw orbits rightward, positive
/// delta_pitch orbits upward.
#[flutter_rust_bridge::frb(sync)]
pub fn orbit_camera(delta_yaw: f64, delta_pitch: f64) {
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.orbit(delta_yaw as f32, delta_pitch as f32)
    });
}

#[flutter_rust_bridge::frb(sync)]
pub fn set_vertex_weight(vertex_index: usize, bone_index: usize) -> bool {
    let mut active = crate::scene::active_object();
    let Some(weights) = active.weights.as_mut() else {
    return false;
    };
    let Some(vertex_weights) = weights.get_mut(vertex_index) else {
        return false;
    };

    vertex_weights.joint_indices = [bone_index as u32, 0, 0, 0];
    vertex_weights.weights = [1.0, 0.0, 0.0, 0.0];

    true
}



#[flutter_rust_bridge::frb(sync)]
pub fn add_shape(name: String, x: f64, y: f64, snap: bool) -> Option<usize> {
    let mesh = crate::geometry::shapes::by_name(&name)?;
    let (render_index, model, colour) = crate::platform::ffi::with_active_renderer_mut(|renderer| {
    renderer.add_shape_at_screen(mesh, x as f32, y as f32, snap)
    })
    .flatten()?;
    let mut letters = name.chars();
    let label = match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect::<String>(),
        None => String::new(),
    };
    let scene_index = crate::scene::add_object(
        &label,
        crate::scene::transform::Transform::from_matrix(model),
        crate::scene::material::Material {
            base_color: [colour[0], colour[1], colour[2]],
            ..crate::scene::material::Material::default()
        },
        crate::scene::ObjectKind::Mesh,
    );
    share_mesh_with_scene(render_index);
    if scene_index != render_index {
    eprintln!(
            "Husk: scene has object {scene_index} but the renderer has {render_index}; the two lists are out of step"
        );
    }
    Some(render_index)
}

/// Makes the object under screen pixel (x, y) the active one, so the
/// bone and animation tools act on it. Returns its index, or None when
/// the pixel shows no object (the active object stays as it was).
#[flutter_rust_bridge::frb(sync)]
pub fn select_object_at(x: f64, y: f64) -> Option<usize> {
    // Locked objects cannot be clicked: the click goes through to what is
    // behind them. The scene is the source of truth, so it is asked first.
    let locks = crate::scene::object_locks();
    let index = crate::platform::ffi::with_active_renderer(|renderer| {
        renderer.pick_object_except(x as f32, y as f32, &locks)
    })
    .flatten()?;
    // The scene checks the index first, so a mismatch changes neither list.
    if !crate::scene::set_active_object(index) {
        eprintln!("Husk: the renderer picked object {index} but the scene has no such object");
        return None;
    }
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.set_active_object(index));
    Some(index)
}

#[flutter_rust_bridge::frb(sync)]
pub fn remove_active_object() -> Option<usize> {
    let index = crate::scene::remove_active_object()?;
    let removed = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.remove_object(index)
    });
    if removed != Some(true) {
        eprintln!(
            "Husk: the scene removed object {index} but the renderer did not; the two lists are out of step"
        );
    }
    // The object may have been the scene camera or a light.
    push_scene_camera();
    push_scene_lights();
    Some(index)
}

/// The names of the scene's objects, in order, and the index of the
/// active one.
#[flutter_rust_bridge::frb(sync)]
pub fn scene_objects() -> (Vec<String>, usize) {
    crate::scene::object_list()
}

/// Makes the object at `index` the active one (a click in the outliner).
/// Returns false, changing nothing, if there is no such object.
#[flutter_rust_bridge::frb(sync)]
pub fn select_object(index: usize) -> bool {
    if !crate::scene::set_active_object(index) {
        return false;
    }
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.set_active_object(index));
    true
}

#[flutter_rust_bridge::frb(sync)]
pub fn set_object_locked(index: usize, locked: bool) -> bool {
    crate::scene::set_object_locked(index, locked)
}

/// Locks every object except the active one.
#[flutter_rust_bridge::frb(sync)]
pub fn lock_all_except_active() {
    crate::scene::lock_all_except_active();
}

/// Unlocks every object.
#[flutter_rust_bridge::frb(sync)]
pub fn unlock_all_objects() {
    crate::scene::unlock_all();
}

/// For each object, in list order, whether it is locked.
#[flutter_rust_bridge::frb(sync)]
pub fn object_locks() -> Vec<bool> {
    crate::scene::object_locks()
}

/// Whether the active object is locked.
#[flutter_rust_bridge::frb(sync)]
pub fn active_object_locked() -> bool {
    crate::scene::active_locked()
}

/// The mode the active object is in: "object", "pose" or "weight_paint".
#[flutter_rust_bridge::frb(sync)]
pub fn active_mode() -> String {
    crate::scene::mode::active_mode().name().to_string()
}

/// The modes the active object allows, in the order the mode menu lists them.
#[flutter_rust_bridge::frb(sync)]
pub fn available_modes() -> Vec<String> {
    crate::scene::mode::available_modes()
        .into_iter()
        .map(|mode| mode.name().to_string())
        .collect()
}

/// Puts the active object in the named mode ("object", "pose" or
/// "weight_paint"). False, changing nothing, for an unknown name or a mode the
/// active object does not allow.
#[flutter_rust_bridge::frb(sync)]
pub fn set_mode(name: String) -> bool {
    match crate::scene::mode::ObjectMode::from_name(&name) {
        Some(mode) => crate::scene::mode::set_mode(mode),
        None => false,
    }
}

/// Starts a weight paint stroke on the active object, which must be in Weight
/// Paint mode with weights computed. It paints `bone` with `weight` (0 to 1) at
/// `strength` (0 to 1) using the blend mode `mode` ("mix", "add" or "subtract", or
/// "smooth" to smooth the weights toward their neighbours instead of painting);
/// with `accumulate` on, staying in one place builds up. The whole stroke is one
/// undo step. Returns (true, "") or (false, why not).
#[flutter_rust_bridge::frb(sync)]
pub fn weight_paint_begin(
    bone: usize,
    mode: String,
    weight: f32,
    strength: f32,
    accumulate: bool,
) -> (bool, String) {
        // "smooth" is the Smooth brush, which blends toward the average of the
    // neighbours (always as Mix), so it has no blend mode of its own.
    let smooth = mode == "smooth";
    let mode = if smooth { String::from("mix") } else { mode };
    let Some(blend) = crate::rig::paint::BlendMode::from_name(&mode) else {
        return (false, String::from("Unknown blend mode"));
    };
        match crate::scene::weight_stroke::begin(bone, blend, weight, strength, accumulate, smooth) {
    Ok(()) => (true, String::new()),
        Err(reason) => (false, reason),
    }
}

/// One touch of the weight brush at screen pixel (x, y), with a radius of
/// `radius_pixels` on screen. Returns whether any vertex was painted (false over
/// empty space, or with no stroke in progress).
#[flutter_rust_bridge::frb(sync)]
pub fn weight_paint_step(x: f64, y: f64, radius_pixels: f32) -> bool {
    if !(radius_pixels > 0.0) || !radius_pixels.is_finite() {
        return false;
    }
    crate::platform::ffi::with_active_renderer(|renderer| {
        let world = renderer.pick(x as f32, y as f32)?;
        let pixels_per_unit = renderer.pixels_per_unit_at(world)?;
        // The brush is a sphere in the object's own space, so the hit point and
        // the radius are carried into it (an uneven scale makes it a little off).
        let space = crate::scene::active_transform().1;
        let local = space.point_to_local(world);
        let scale = (space.scale.x.abs() + space.scale.y.abs() + space.scale.z.abs()) / 3.0;
        let radius = radius_pixels / pixels_per_unit / scale.max(1e-6);
        crate::scene::weight_stroke::step([local.x, local.y, local.z], radius, |weights| {
            renderer.update_vertex_weights(weights)
        })
    })
    .flatten()
    .is_some_and(|painted| painted > 0)
}

/// Ends the weight paint stroke.
#[flutter_rust_bridge::frb(sync)]
pub fn weight_paint_end() {
    crate::scene::weight_stroke::end();
}

fn layer_result(result: Result<(), String>) -> (bool, String) {
    match result {
        Ok(()) => {
            rebuild_renderer_from_scene();
            (true, String::new())
        }
        Err(reason) => (false, reason),
    }
}

#[flutter_rust_bridge::frb(sync)]
pub fn layer_add() -> (bool, String) {
    layer_result(crate::scene::layers::add())
}

#[flutter_rust_bridge::frb(sync)]
pub fn layer_toggle(index: usize) -> (bool, String) {
    layer_result(crate::scene::layers::toggle(index))
}

#[flutter_rust_bridge::frb(sync)]
pub fn layer_delete(index: usize) -> (bool, String) {
    layer_result(crate::scene::layers::delete(index))
}

#[flutter_rust_bridge::frb(sync)]
pub fn layer_select(index: usize) {
    crate::scene::layers::select(index);
}

/// Names, which are visible, and which one is painted.
#[flutter_rust_bridge::frb(sync)]
pub fn layer_list() -> (Vec<String>, Vec<bool>, usize) {
    crate::scene::layers::list()
}

/// Starts a texture paint stroke in this colour. Returns (true, "") or
/// (false, why not).
#[flutter_rust_bridge::frb(sync)]
pub fn texture_paint_begin(
    red: u8,
    green: u8,
    blue: u8,
    strength: f32,
    erase: bool,
) -> (bool, String) {
    let start = match crate::scene::paint_session::begin([red, green, blue], strength, erase) {
    Ok(start) => start,
        Err(reason) => return (false, reason),
    };
    let shown = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        let shown = renderer.set_object_image(start.index, Some((start.image_id, start.image.clone())));
        renderer.set_object_material(start.index, &start.material);
        shown
    });
    match shown {
        Some(Ok(())) => (true, String::new()),
        Some(Err(reason)) => (false, reason),
        None => (false, String::from("There is no viewport to paint in")),
    }
}

/// The brush is at screen pixel (x, y) with this radius on screen.
pub fn texture_paint_step(x: f64, y: f64, radius_pixels: f32) -> bool {
    if !(radius_pixels > 0.0) || !radius_pixels.is_finite() {
        return false;
    }
    let points = crate::scene::paint_session::points([x as f32, y as f32], radius_pixels);
    let touches: Vec<([f32; 3], f32, [f32; 3])> =
        crate::platform::ffi::with_active_renderer(|renderer| {
            let space = crate::scene::active_transform().1;
            let scale = (space.scale.x.abs() + space.scale.y.abs() + space.scale.z.abs()) / 3.0;
            let toward = space.direction_to_local(-renderer.view_forward());
            points
                .iter()
                .filter_map(|point| {
                    let world = renderer.pick(point[0], point[1])?;
                    let pixels_per_unit = renderer.pixels_per_unit_at(world)?;
                    let local = space.point_to_local(world);
                    let radius = radius_pixels / pixels_per_unit / scale.max(1e-6);
                    Some((
                        [local.x, local.y, local.z],
                        radius,
                        [toward.x, toward.y, toward.z],
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let regions = crate::scene::paint_session::paint(&touches);
    crate::platform::ffi::with_active_renderer(|renderer| {
        crate::scene::paint_session::upload(&regions, |index, pixels, region| {
            renderer.paint_image(index, pixels, region)
        });
    });
    !regions.is_empty()
}
/// Ends the texture paint stroke.
#[flutter_rust_bridge::frb(sync)]
pub fn texture_paint_end() {
    use crate::scene::paint_session::End;
    match crate::scene::paint_session::end() {
        End::Painted(index, id, image) => {
            // Sends the finished picture again, with exact smaller copies.
            crate::platform::ffi::with_active_renderer_mut(|renderer| {
                let _ = renderer.set_object_image(index, Some((id, image)));
            });
        }
        End::Undone => rebuild_renderer_from_scene(),
        End::Nothing => {}
    }
}

/// Shows the weights of `bone` on the active object as colours (blue 0, up to red
/// 1), or the normal look with None.
#[flutter_rust_bridge::frb(sync)]
pub fn set_weight_view(bone: Option<usize>) {
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.set_weight_view(bone));
}

/// Whether the active object's skin is blended with dual quaternions (Preserve
/// volume): a bent limb keeps its thickness instead of pinching at the joint.
#[flutter_rust_bridge::frb(sync)]
pub fn preserve_volume() -> bool {
    crate::scene::active_preserve_volume()
}

/// Turns Preserve volume on or off for the active object, as one undo step.
/// Returns whether anything changed.
#[flutter_rust_bridge::frb(sync)]
pub fn set_preserve_volume(enabled: bool) -> bool {
    let Some(index) = crate::scene::set_active_preserve_volume(enabled) else {
        return false;
    };
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_object_preserve_volume(index, enabled)
    });
    true
}

/// Gives the active mesh new texture coordinates, as one undo step. `method` is
/// "smart", "box", "cylinder", "sphere" or "planar". Returns (true, summary) or
/// (false, reason).
#[flutter_rust_bridge::frb(sync)]
pub fn unwrap_active_object(method: String) -> (bool, String) {
    use crate::geometry::unwrap::Unwrap;
    let method = match method.as_str() {
        "smart" => Unwrap::Smart,
        "box" => Unwrap::Box,
        "cylinder" => Unwrap::Cylinder,
        "sphere" => Unwrap::Sphere,
        "planar" => Unwrap::Planar,
        _ => return (false, String::from("That is not a kind of unwrap")),
    };
    match crate::scene::unwrap_active_object(method) {
        Ok(count) => {
            rebuild_renderer_from_scene();
            (true, format!("Unwrapped: {count} vertices"))
        }
        Err(reason) => (false, reason),
    }
}

/// The names of the built-in shapes, in the order the tray shows them.
#[flutter_rust_bridge::frb(sync)]
pub fn shape_names() -> Vec<String> {
    crate::geometry::shapes::SHAPE_NAMES
        .iter()
        .map(|name| name.to_string())
        .collect()
}

pub fn shape_preview(name: String, size: u32) -> Option<Vec<u8>> {
    let mesh = crate::geometry::shapes::by_name(&name)?;
    Some(crate::render::renderer::Renderer::render_preview(
        mesh,
        size.clamp(16, 512),
    ))
}

/// An object's placement as the Properties panel shows it: position,
/// rotation in degrees about X, Y and Z (Blender's order) and scale.
pub struct ObjectTransform {
    pub position: (f32, f32, f32),
    pub rotation_degrees: (f32, f32, f32),
    pub scale: (f32, f32, f32),
}

/// The active object's transform.
#[flutter_rust_bridge::frb(sync)]
pub fn active_object_transform() -> ObjectTransform {
    let transform = crate::scene::active_transform().1;
    let euler = transform.euler_degrees();
    ObjectTransform {
        position: (
            transform.translation.x,
            transform.translation.y,
            transform.translation.z,
        ),
        rotation_degrees: (euler.x, euler.y, euler.z),
        scale: (transform.scale.x, transform.scale.y, transform.scale.z),
    }
}


/// Sets the active object's transform and redraws it there. Returns false,
/// changing nothing, for any value that is not a finite number. A scale
/// too close to zero is nudged away from it.
#[flutter_rust_bridge::frb(sync)]
pub fn set_active_object_transform(transform: ObjectTransform) -> bool {
    let position = glam::Vec3::new(transform.position.0, transform.position.1, transform.position.2);
    let rotation = glam::Vec3::new(
        transform.rotation_degrees.0,
        transform.rotation_degrees.1,
        transform.rotation_degrees.2,
    );
    let scale = glam::Vec3::new(transform.scale.0, transform.scale.1, transform.scale.2);
    if !(position.is_finite() && rotation.is_finite() && scale.is_finite()) {
        return false;
    }

    let mut placed = crate::scene::transform::Transform::default();
    placed.translation = position;
    placed.set_euler_degrees(rotation);
    placed.scale = crate::scene::transform::clamp_scale(scale);

    let Some(index) = crate::scene::set_active_transform(placed) else {
        return false;
    };
    let applied = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_object_model(index, placed.to_matrix())
    });
    if applied != Some(true) {
        eprintln!("Husk: the scene moved object {index} but the renderer did not; the two lists are out of step");
    }
// Children follow their parent, so every drawn placement is refreshed.
    push_scene_models();
    // The object may be the scene camera or a light.
    push_scene_camera();
    push_scene_lights();
    true
}
/// Where the cursor at screen pixel (x, y) falls along the axis line that
/// passes through `origin` in direction `axis` (both in the scene), as a
/// distance t along the axis from `origin`. A gizmo drag moves an object by
/// the difference between this value now and at the start of the drag.
/// None when the cursor ray runs parallel to the axis.
#[flutter_rust_bridge::frb(sync)]
pub fn axis_drag_param(
    origin: (f32, f32, f32),
    axis: (f32, f32, f32),
    x: f64,
    y: f64,
) -> Option<f32> {
    crate::platform::ffi::with_active_renderer(|renderer| {
        renderer.axis_drag_param(
            x as f32,
            y as f32,
            glam::Vec3::new(origin.0, origin.1, origin.2),
            glam::Vec3::new(axis.0, axis.1, axis.2),
        )
    })
    .flatten()
}

/// The screen pixels to draw one gizmo axis between: where `origin` is on
/// screen, and the tip of an arrow `pixels` long pointing the way `axis`
/// points on screen. None if the origin is behind the camera.
#[flutter_rust_bridge::frb(sync)]
pub fn gizmo_axis_ends(
    origin: (f32, f32, f32),
    axis: (f32, f32, f32),
    pixels: f32,
) -> Option<((f32, f32), (f32, f32))> {
    crate::platform::ffi::with_active_renderer(|renderer| {
        renderer.gizmo_axis_ends(
            glam::Vec3::new(origin.0, origin.1, origin.2),
            glam::Vec3::new(axis.0, axis.1, axis.2),
            pixels,
        )
    })
    .flatten()
}


/// The screen points of a gizmo ring: a circle about `pixels` in radius
/// around `origin`, in the plane perpendicular to `axis`, as `segments` + 1
/// points that close the loop. None if the origin is behind the camera.
#[flutter_rust_bridge::frb(sync)]
pub fn gizmo_ring(
    origin: (f32, f32, f32),
    axis: (f32, f32, f32),
    pixels: f32,
    segments: u32,
) -> Option<Vec<(f32, f32)>> {
    crate::platform::ffi::with_active_renderer(|renderer| {
        renderer.gizmo_ring(
            glam::Vec3::new(origin.0, origin.1, origin.2),
            glam::Vec3::new(axis.0, axis.1, axis.2),
            pixels,
            segments as usize,
        )
    })
    .flatten()
}

/// The angle (radians) of the cursor at screen pixel (x, y) around the
/// axis through `origin`, measured on the plane perpendicular to it. A
/// rotate drag turns the object by the change in this angle. None when
/// that plane is seen almost edge-on.
#[flutter_rust_bridge::frb(sync)]
pub fn ring_drag_angle(
    origin: (f32, f32, f32),
    axis: (f32, f32, f32),
    x: f64,
    y: f64,
) -> Option<f32> {
    crate::platform::ffi::with_active_renderer(|renderer| {
        renderer.ring_drag_angle(
            x as f32,
            y as f32,
            glam::Vec3::new(origin.0, origin.1, origin.2),
            glam::Vec3::new(axis.0, axis.1, axis.2),
        )
    })
    .flatten()
}

/// The smallest signed turn (radians, -pi to pi) that takes angle `from`
/// to angle `to`.
#[flutter_rust_bridge::frb(sync)]
pub fn angle_difference(from: f32, to: f32) -> f32 {
    crate::render::picking::angle_difference(from, to)
}

/// The Euler angles (degrees, Blender's XYZ order) of an object that has
/// rotation `start_degrees`, after turning it by `angle` radians about the
/// fixed scene axis `axis`.
#[flutter_rust_bridge::frb(sync)]
pub fn rotated_euler_degrees(
    start_degrees: (f32, f32, f32),
    axis: (f32, f32, f32),
    angle: f32,
) -> (f32, f32, f32) {
    let mut turned = crate::scene::transform::Transform::default();
    turned.set_euler_degrees(glam::Vec3::new(
        start_degrees.0,
        start_degrees.1,
        start_degrees.2,
    ));
    turned.rotate_about_world_axis(glam::Vec3::new(axis.0, axis.1, axis.2), angle);
    let euler = turned.euler_degrees();
    (euler.x, euler.y, euler.z)
}

/// The active object's own X, Y and Z axes as directions in the scene.
#[flutter_rust_bridge::frb(sync)]
pub fn active_object_axes() -> ((f32, f32, f32), (f32, f32, f32), (f32, f32, f32)) {
    let axes = crate::scene::active_transform().1.local_axes();
    (
        (axes[0].x, axes[0].y, axes[0].z),
        (axes[1].x, axes[1].y, axes[1].z),
        (axes[2].x, axes[2].y, axes[2].z),
    )
}

/// How an object's surface looks, as the Properties panel shows it:
/// colour (red, green, blue, each 0 to 1), roughness and metalness.
pub struct ObjectMaterial {
    pub base_color: (f32, f32, f32),
    pub roughness: f32,
    pub metalness: f32,
}

/// The active object's material.
#[flutter_rust_bridge::frb(sync)]
pub fn active_object_material() -> ObjectMaterial {
    let material = crate::scene::active_material().1;
    ObjectMaterial {
        base_color: (
            material.base_color[0],
            material.base_color[1],
            material.base_color[2],
        ),
        roughness: material.roughness,
        metalness: material.metalness,
    }
}

/// Sets the active object's material and redraws it. Values outside 0 to 1
/// are held inside it. Returns false, changing nothing, for any value that
/// is not a finite number.
#[flutter_rust_bridge::frb(sync)]
pub fn set_active_object_material(material: ObjectMaterial) -> bool {
    let values = [
        material.base_color.0,
        material.base_color.1,
        material.base_color.2,
        material.roughness,
        material.metalness,
    ];
    if !values.iter().all(|value| value.is_finite()) {
        return false;
    }
    let current = crate::scene::active_material().1;
    let placed = crate::scene::material::Material {
        base_color: [material.base_color.0, material.base_color.1, material.base_color.2],
        image: current.image,
        tiling: current.tiling,
        offset: current.offset,
        roughness: material.roughness,
        metalness: material.metalness,
        ..current

    }
    .clamped();

    let Some(index) = crate::scene::set_active_material(placed) else {
        return false;
    };
    let applied = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_object_material(index, &placed)
    });
    if applied != Some(true) {
        eprintln!("Husk: the scene restyled object {index} but the renderer did not; the two lists are out of step");
    }
    true
}

/// The image on the active object's base colour, and how it is mapped. `tiling`
/// is how many times it repeats across the texture coordinates (along u and v),
/// `offset` how far it is slid.
pub struct ObjectTexture {
    pub has_image: bool,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub tiling: (f32, f32),
    pub offset: (f32, f32),
}

/// The active object's image and its mapping.
#[flutter_rust_bridge::frb(sync)]
pub fn active_object_texture() -> ObjectTexture {
    let material = crate::scene::active_material().1;
    let info = material.image.and_then(|id| {
        crate::scene::with_scene(|scene| {
            scene
                .image(id)
                .map(|image| (image.name.clone(), image.width, image.height))
        })
        .flatten()
    });
    let (name, width, height) = info.clone().unwrap_or((String::new(), 0, 0));
    ObjectTexture {
        has_image: info.is_some(),
        name,
        width,
        height,
        tiling: (material.tiling[0], material.tiling[1]),
        offset: (material.offset[0], material.offset[1]),
    }
}

/// Puts the picture in the PNG or JPG file at `path` on the active object's base
/// colour, as one undo step. A picture over 2048 pixels on its longest side is
/// made smaller. Refused, changing nothing and saying why, for a file that is not
/// a picture, a picture that is far too big, an image that does not fit in the
/// memory Husk allows, a locked object, or an object that is not a mesh. Returns
/// (true, summary) or (false, reason).
#[flutter_rust_bridge::frb(sync)]
pub fn set_active_object_image(path: String) -> (bool, String) {
    let (image, note) = match crate::scene::texture::read_image_file(&path) {
        Ok(read) => read,
        Err(reason) => return (false, reason),
    };
    let summary = format!("{}: {} x {} pixels", image.name, image.width, image.height);
    let image = std::sync::Arc::new(image);
    let (index, id) = match crate::scene::set_active_object_image(image.clone()) {
        Ok(placed) => placed,
        Err(reason) => return (false, reason),
    };
    let shown = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_object_image(index, Some((id, image.clone())))
    });
    match shown {
        Some(Ok(())) => {}
        Some(Err(reason)) => {
            // The graphics card refused it: the scene goes back to how it was.
            crate::scene::cancel_grab();
            return (false, reason);
        }
        None => {
            crate::scene::cancel_grab();
            return (false, String::from("There is no viewport to show the image in"));
        }
    }
    match note {
        Some(note) => (true, format!("{summary}. {note}")),
        None => (true, summary),
    }
}

/// Takes the image off the active object as one undo step. Returns (true,
/// message) or (false, reason).
#[flutter_rust_bridge::frb(sync)]
pub fn clear_active_object_image() -> (bool, String) {
    let Some(index) = crate::scene::clear_active_object_image() else {
        return (false, String::from("The object has no image to remove"));
    };
    let _ = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_object_image(index, None)
    });
    (true, String::from("Image removed"))
}

/// Sets how often the active object's image repeats (`tiling`, along u and v) and
/// how far it is slid (`offset`), held between -100 and 100. Typing or scrubbing
/// in quick succession is one undo step. False, changing nothing, for a value that
/// is not a number, a locked object or an object that is not a mesh.
#[flutter_rust_bridge::frb(sync)]
pub fn set_active_object_texture_mapping(tiling: (f32, f32), offset: (f32, f32)) -> bool {
    let values = [tiling.0, tiling.1, offset.0, offset.1];
    if !values.iter().all(|value| value.is_finite()) {
        return false;
    }
    let Some(index) = crate::scene::set_active_object_mapping(
        [tiling.0, tiling.1],
        [offset.0, offset.1],
    ) else {
        return false;
    };
    let material = crate::scene::active_material().1;
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_object_material(index, &material)
    });
    true
}

/// One of the extra maps of a material: which kind it is ("normal", "roughness",
/// "metalness", "occlusion" or "emissive") and the picture on it, if any.
pub struct ObjectMapSlot {
    pub kind: String,
    pub has_image: bool,
    pub name: String,
    pub width: u32,
    pub height: u32,
}

/// The active object's extra maps, how strong its normal map is (0 to 4, 1 is as
/// drawn) and how much it glows (0 to 16).
pub struct ObjectMaps {
    pub slots: Vec<ObjectMapSlot>,
    pub normal_strength: f32,
    pub emission_strength: f32,
}

/// The active object's extra maps.
#[flutter_rust_bridge::frb(sync)]
pub fn active_object_maps() -> ObjectMaps {
    let material = crate::scene::active_material().1;
    let slots = crate::scene::material::MapKind::ALL
        .into_iter()
        .map(|kind| {
            let info = material.maps[kind.slot()].and_then(|id| {
                crate::scene::with_scene(|scene| {
                    scene
                        .image(id)
                        .map(|image| (image.name.clone(), image.width, image.height))
                })
                .flatten()
            });
            let (name, width, height) = info.clone().unwrap_or((String::new(), 0, 0));
            ObjectMapSlot {
                kind: kind.name().to_string(),
                has_image: info.is_some(),
                name,
                width,
                height,
            }
        })
        .collect();
    ObjectMaps {
        slots,
        normal_strength: material.normal_strength,
        emission_strength: material.emissive[0],
    }
}

/// Puts the picture in the PNG or JPG file at `path` on one of the active object's
/// extra maps (`kind`: "normal", "roughness", "metalness", "occlusion" or
/// "emissive"), as one undo step. Refused, changing nothing and saying why, for an
/// unknown kind, a file that is not a picture, a picture that is far too big, an
/// image that does not fit in the memory Husk allows, a locked object, or an object
/// that is not a mesh. Returns (true, summary) or (false, reason).
#[flutter_rust_bridge::frb(sync)]
pub fn set_active_object_map(kind: String, path: String) -> (bool, String) {
    let Some(kind) = crate::scene::material::MapKind::from_name(&kind) else {
        return (false, String::from("That is not a kind of map"));
    };
    let (image, note) = match crate::scene::texture::read_image_file(&path) {
        Ok(read) => read,
        Err(reason) => return (false, reason),
    };
    let summary = format!("{}: {} x {} pixels", image.name, image.width, image.height);
    let image = std::sync::Arc::new(image);
    let (index, id) = match crate::scene::set_active_object_map(kind, image.clone()) {
        Ok(placed) => placed,
        Err(reason) => return (false, reason),
    };
    let shown = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_object_map(index, kind, Some((id, image.clone())))
    });
    match shown {
        Some(Ok(())) => {}
        Some(Err(reason)) => {
            // The graphics card refused it: the scene goes back to how it was.
            crate::scene::cancel_grab();
            return (false, reason);
        }
        None => {
            crate::scene::cancel_grab();
            return (false, String::from("There is no viewport to show the image in"));
        }
    }
    // The shader needs to know whether there is a normal map now.
    let material = crate::scene::active_material().1;
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_object_material(index, &material)
    });
    match note {
        Some(note) => (true, format!("{summary}. {note}")),
        None => (true, summary),
    }
}

/// Takes the picture off one of the active object's extra maps as one undo step.
/// Returns (true, message) or (false, reason).
#[flutter_rust_bridge::frb(sync)]
pub fn clear_active_object_map(kind: String) -> (bool, String) {
    let Some(kind) = crate::scene::material::MapKind::from_name(&kind) else {
        return (false, String::from("That is not a kind of map"));
    };
    let Some(index) = crate::scene::clear_active_object_map(kind) else {
        return (false, String::from("That map has no image to remove"));
    };
    let _ = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_object_map(index, kind, None)
    });
    let material = crate::scene::active_material().1;
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_object_material(index, &material)
    });
    (true, String::from("Map removed"))
}

/// Sets how strong the active object's normal map is (0 to 4) and how much it glows
/// (0 to 16, white; an emission map tints it), held inside their ranges. Typing or
/// scrubbing in quick succession is one undo step. False, changing nothing, for a
/// value that is not a number, a locked object or an object that is not a mesh.
#[flutter_rust_bridge::frb(sync)]
pub fn set_active_object_map_values(normal_strength: f32, emission_strength: f32) -> bool {
    if !(normal_strength.is_finite() && emission_strength.is_finite()) {
        return false;
    }
    let glow = emission_strength.clamp(0.0, 16.0);
    let Some(index) =
        crate::scene::set_active_object_map_values(normal_strength, [glow, glow, glow])
    else {
        return false;
    };
    let material = crate::scene::active_material().1;
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_object_material(index, &material)
    });
    true
}

/// A pattern made inside Husk, as the Generate texture dialog sets it: which one
/// ("checker", "brick", "tiles", "noise", "marble" or "wood"), how big the picture
/// is (512, 1024 or 2048), and settings that each pattern uses as far as they fit
/// it. Colours are screen colours, 0 to 1. `bump` is how deep the grooves look and
/// `shine` how glossy the surface is, both 0 to 1.
pub struct TextureRecipe {
    pub pattern: String,
    pub size: u32,
    pub count: u32,
    pub mortar: f32,
    pub smooth: f32,
    pub bias: f32,
    pub distortion: f32,
    pub detail: f32,
    pub roughness: f32,
    pub seed: u32,
    pub colour_a: (f32, f32, f32),
    pub colour_b: (f32, f32, f32),
    pub colour_c: (f32, f32, f32),
    pub bump: f32,
    pub shine: f32,
}

fn recipe_from_api(recipe: &TextureRecipe) -> crate::scene::pattern::Recipe {
    crate::scene::pattern::Recipe {
        pattern: recipe.pattern.clone(),
        size: recipe.size,
        count: recipe.count,
        mortar: recipe.mortar,
        smooth: recipe.smooth,
        bias: recipe.bias,
        distortion: recipe.distortion,
        detail: recipe.detail,
        roughness: recipe.roughness,
        seed: recipe.seed,
        colour_a: [recipe.colour_a.0, recipe.colour_a.1, recipe.colour_a.2],
        colour_b: [recipe.colour_b.0, recipe.colour_b.1, recipe.colour_b.2],
        colour_c: [recipe.colour_c.0, recipe.colour_c.1, recipe.colour_c.2],
        bump: recipe.bump,
        shine: recipe.shine,
    }
}

fn recipe_to_api(recipe: crate::scene::pattern::Recipe) -> TextureRecipe {
    TextureRecipe {
        pattern: recipe.pattern,
        size: recipe.size,
        count: recipe.count,
        mortar: recipe.mortar,
        smooth: recipe.smooth,
        bias: recipe.bias,
        distortion: recipe.distortion,
        detail: recipe.detail,
        roughness: recipe.roughness,
        seed: recipe.seed,
        colour_a: (recipe.colour_a[0], recipe.colour_a[1], recipe.colour_a[2]),
        colour_b: (recipe.colour_b[0], recipe.colour_b[1], recipe.colour_b[2]),
        colour_c: (recipe.colour_c[0], recipe.colour_c[1], recipe.colour_c[2]),
        bump: recipe.bump,
        shine: recipe.shine,
    }
}

/// The patterns Husk can make, in the order the dialog lists them.
#[flutter_rust_bridge::frb(sync)]
pub fn texture_pattern_names() -> Vec<String> {
    crate::scene::pattern::PATTERN_NAMES
        .iter()
        .map(|name| name.to_string())
        .collect()
}

/// A good starting recipe for a pattern (a checker for a name Husk does not know).
#[flutter_rust_bridge::frb(sync)]
pub fn texture_default_recipe(pattern: String) -> TextureRecipe {
    let recipe = crate::scene::pattern::Recipe::default_for(&pattern)
        .or_else(|| crate::scene::pattern::Recipe::default_for("checker"))
        .expect("the checker always has a recipe");
    recipe_to_api(recipe)
}

/// A small picture (128 x 128 pixels, RGBA) of the recipe's colour, for the dialog's
/// preview. Empty for a recipe that cannot be made.
#[flutter_rust_bridge::frb(sync)]
pub fn texture_preview(recipe: TextureRecipe) -> Vec<u8> {
    let recipe = recipe_from_api(&recipe);
    let Ok(pattern) = recipe.pattern() else {
        return Vec::new();
    };
    match crate::scene::pattern::bake(&pattern, 128) {
        Ok(baked) => baked.colour,
        Err(_) => Vec::new(),
    }
}

/// Makes the pattern and puts it on the active mesh as one undo step: the colour,
/// a normal map from the pattern's height, roughness and occlusion (the extra maps
/// the object had go). The tint becomes white and the finish comes from the maps.
/// Nothing changes, and the reason is given, for a size outside 16 to 2048, a pattern
/// Husk does not know, a locked object or one that is not a mesh, or pictures that do
/// not fit in memory. Returns (true, summary) or (false, reason).
#[flutter_rust_bridge::frb(sync)]
pub fn generate_texture_on_active_object(recipe: TextureRecipe) -> (bool, String) {
    let recipe = recipe_from_api(&recipe);
    let pattern = match recipe.pattern() {
        Ok(pattern) => pattern,
        Err(reason) => return (false, reason),
    };
    let name = recipe.pattern.clone();
    let set = match crate::scene::pattern::bake_set(&pattern, recipe.size, recipe.surface(), &name)
    {
        Ok(set) => set,
        Err(reason) => return (false, reason),
    };
    let pictures: Vec<std::sync::Arc<crate::scene::texture::ImageData>> = vec![
        std::sync::Arc::new(set.colour),
        std::sync::Arc::new(set.normal),
        std::sync::Arc::new(set.roughness),
        std::sync::Arc::new(set.occlusion),
    ];
    let maps = vec![
        (crate::scene::material::MapKind::Normal, 1),
        (crate::scene::material::MapKind::Roughness, 2),
        (crate::scene::material::MapKind::Occlusion, 3),
    ];
    match crate::scene::set_active_object_pictures(pictures, Some(0), maps) {
        Ok(_) => {
            crate::scene::set_active_object_finish([1.0, 1.0, 1.0], 1.0, 0.0);
            rebuild_renderer_from_scene();
            (
                true,
                format!(
                    "Made {name}, {} x {} pixels: colour, normal, roughness and occlusion",
                    recipe.size, recipe.size
                ),
            )
        }
        Err(reason) => (false, reason),
    }
}

/// One line of the measuring guide, in the scene. `kind` is "gap" (the free space
/// between two things), "equal" (a gap as wide as another gap in the scene) or
/// "align" (two things lined up).
pub struct GuideLine {
    pub from: (f32, f32, f32),
    pub to: (f32, f32, f32),
    pub kind: String,
}

/// What the measuring guide says about moving the active object along one axis:
/// how far to move it on top of where the cursor put it, and the lines to draw.
pub struct MoveGuides {
    pub shift: f32,
    pub lines: Vec<GuideLine>,
}

/// The boxes of a measuring-guide drag, worked out once when the drag begins (see
/// `begin_move_guides`): the active object's box, where it is, and the boxes round
/// the other meshes.
static GUIDE_CACHE: crate::scene::RecoveringMutex<
    Option<(
        crate::scene::guides::Aabb,
        glam::Vec3,
        Vec<crate::scene::guides::Aabb>,
    )>,
> = crate::scene::RecoveringMutex::new(None);

/// Call when a drag of the active object along an arrow begins: the boxes the
/// measuring guide needs are worked out now, and not again on every move.
#[flutter_rust_bridge::frb(sync)]
pub fn begin_move_guides() {
    let taken = crate::scene::with_scene(|scene| scene.guide_boxes()).flatten();
    *GUIDE_CACHE.lock().unwrap() = taken;
}

/// Call when the drag ends: the boxes are let go.
#[flutter_rust_bridge::frb(sync)]
pub fn end_move_guides() {
    *GUIDE_CACHE.lock().unwrap() = None;
}

/// The measuring guide for the active object being moved along `axis` (0 = X,
/// 1 = Y, 2 = Z) to the scene position `position`: the gaps to the nearest things on
/// either side and to the ground (in scene units), and a `shift` that puts it
/// exactly touching, as far from the nearest thing as another gap in the scene, or
/// lined up, when one of those is within `threshold_pixels` of the screen. With
/// `snap` off the shift is 0.
#[flutter_rust_bridge::frb(sync)]
pub fn move_guides(
    axis: u32,
    position: (f32, f32, f32),
    threshold_pixels: f32,
    snap: bool,
) -> MoveGuides {
    let none = MoveGuides {
        shift: 0.0,
        lines: Vec::new(),
    };
    let proposed = glam::Vec3::new(position.0, position.1, position.2);
    if axis > 2 || !proposed.is_finite() || !threshold_pixels.is_finite() {
        return none;
    }
    let Some((active, current, others)) =
    GUIDE_CACHE
            .lock()
            .unwrap()
            .clone()
            .or_else(|| crate::scene::with_scene(|scene| scene.guide_boxes()).flatten())
    else {
        return none;
    };
    let moved = active.translated(proposed - current);
    let pixels_per_unit = crate::platform::ffi::with_active_renderer(|renderer| {
        renderer.pixels_per_unit_at(moved.centre())
    })
    .flatten()
    .filter(|pixels| *pixels > 1e-6);
    let threshold = match (snap, pixels_per_unit) {
        (true, Some(pixels)) => threshold_pixels.max(0.0) / pixels,
        _ => 0.0,
    };
    let found = crate::scene::guides::move_guides(moved, &others, axis as usize, threshold);
    let lines = found
        .lines
        .iter()
        .map(|line| GuideLine {
            from: (line.from.x, line.from.y, line.from.z),
            to: (line.to.x, line.to.y, line.to.z),
            kind: String::from(match line.kind {
                crate::scene::guides::GuideKind::Gap => "gap",
                crate::scene::guides::GuideKind::Equal => "equal",
                crate::scene::guides::GuideKind::Align => "align",
            }),
        })
        .collect();
    MoveGuides {
        shift: found.shift,
        lines,
    }
}

/// Puts a whole set of material pictures from a folder on the active object, as
/// one undo step. The files are matched by name (`_color`, `_albedo`, `_normal`,
/// `_roughness`, `_metalness`, `_ao`, `_emissive`, packed `_orm`, and so on); the
/// object's extra maps are replaced by the set, and its colour picture stays when
/// the folder has none. Nothing changes, and the reason is given, when one picture
/// cannot be read or the set does not fit in memory. Returns (true, summary) or
/// (false, reason).
#[flutter_rust_bridge::frb(sync)]
pub fn set_active_object_pbr_folder(path: String) -> (bool, String) {
    let entries = match std::fs::read_dir(&path) {
        Ok(entries) => entries,
        Err(e) => return (false, format!("Could not read the folder {path}: {e}")),
    };
    let mut names: Vec<String> = Vec::new();
    for entry in entries.flatten().take(2000) {
        if entry.file_type().map_or(false, |kind| kind.is_file()) {
            if let Some(name) = entry.file_name().to_str() {
                names.push(name.to_string());
            }
        }
    }
    let choice = crate::scene::texture::choose_pbr_files(&names);
    if choice.targets.is_empty() {
        return (
            false,
            String::from(
                "No pictures with names Husk knows (colour, albedo, normal, roughness, metalness, ao, emissive) were found in that folder",
            ),
        );
    }
    let mut pictures: Vec<std::sync::Arc<crate::scene::texture::ImageData>> = Vec::new();
    let mut loaded: Vec<usize> = Vec::new();
    let mut notes = choice.notes.clone();
    let mut colour: Option<usize> = None;
    let mut maps: Vec<(crate::scene::material::MapKind, usize)> = Vec::new();
    let mut used: Vec<&str> = Vec::new();
    for (target, file) in &choice.targets {
        let at = match loaded.iter().position(|known| known == file) {
            Some(at) => at,
            None => {
                let full = std::path::Path::new(&path).join(&names[*file]);
                let (image, note) =
                    match crate::scene::texture::read_image_file(&full.to_string_lossy()) {
                        Ok(read) => read,
                        Err(reason) => return (false, format!("{}: {reason}", names[*file])),
                    };
                notes.extend(note);
                pictures.push(std::sync::Arc::new(image));
                loaded.push(*file);
                pictures.len() - 1
            }
        };
        match target.map_kind() {
            Some(kind) => maps.push((kind, at)),
            None => colour = Some(at),
        }
        used.push(target.label());
    }
    match crate::scene::set_active_object_pictures(pictures, colour, maps) {
        Ok(_) => {
            rebuild_renderer_from_scene();
            let mut message = format!("Loaded {}", used.join(", "));
            if !notes.is_empty() {
                message.push_str(&format!(" ({})", notes.join("; ")));
            }
            (true, message)
        }
        Err(reason) => (false, reason),
    }
}

/// Adds a scene camera where the viewport is looking from, pointing the
/// way the viewport looks. Returns its index. The active object does not
/// change.
#[flutter_rust_bridge::frb(sync)]
pub fn add_camera() -> Option<usize> {
    let (render_index, model, colour) = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.add_camera_at_view(crate::geometry::shapes::camera_proxy())
    })?;
    let scene_index = crate::scene::add_object(
        "Camera",
        crate::scene::transform::Transform::from_matrix(model),
        crate::scene::material::Material {
            base_color: [colour[0], colour[1], colour[2]],
            ..crate::scene::material::Material::default()
        },
        crate::scene::ObjectKind::Camera(crate::scene::camera::Camera::default()),
    );
    share_mesh_with_scene(render_index);
        if scene_index != render_index {
        eprintln!(
            "Husk: scene has object {scene_index} but the renderer has {render_index}; the two lists are out of step"
        );
    }
    push_scene_camera();
    Some(render_index)
}

/// Adds a rig (an object that owns a skeleton and has no mesh to click
/// inside) at the middle of what the viewport is looking at. Returns its
/// index. The active object does not change.
#[flutter_rust_bridge::frb(sync)]
pub fn add_rig() -> Option<usize> {
    let (render_index, model, colour) = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.add_rig_at_view(crate::geometry::shapes::rig_proxy())
    })?;
    let scene_index = crate::scene::add_object(
        "Rig",
        crate::scene::transform::Transform::from_matrix(model),
        crate::scene::material::Material {
            base_color: [colour[0], colour[1], colour[2]],
            ..crate::scene::material::Material::default()
        },
        crate::scene::ObjectKind::Rig,
    );
    share_mesh_with_scene(render_index);
        if scene_index != render_index {
        eprintln!(
            "Husk: scene has object {scene_index} but the renderer has {render_index}; the two lists are out of step"
        );
    }
    Some(render_index)
}

/// The active object's vertical field of view in degrees, if it is a
/// camera; None for anything else.
#[flutter_rust_bridge::frb(sync)]
pub fn active_camera_fov() -> Option<f32> {
    crate::scene::active_camera().map(|lens| lens.fov_degrees)
}

/// Sets the active camera's vertical field of view (held between 10 and
/// 120 degrees). False, changing nothing, if the active object is not a
/// camera or the value is not a finite number.
#[flutter_rust_bridge::frb(sync)]
pub fn set_active_camera_fov(degrees: f32) -> bool {
    if !degrees.is_finite() {
        return false;
    }
    if crate::scene::active_camera().is_some() {
        crate::scene::push_undo(Some("lens"));
    }
    let applied = crate::scene::set_active_camera(
        crate::scene::camera::Camera {
            fov_degrees: degrees,
        }
        .clamped(),
    );
    if applied {
        push_scene_camera();
    }
    applied
}
/// Adds a light of the given kind ("sun" or "point", any letter case),
/// above and beside what the viewport is looking at and facing it.
/// Returns its index, or None for an unknown kind. The active object does
/// not change.
#[flutter_rust_bridge::frb(sync)]
pub fn add_light(kind: String) -> Option<usize> {
    let (light, mesh, label) = match kind.to_lowercase().as_str() {
        "sun" => (
            crate::scene::light::Light::sun(),
            crate::geometry::shapes::sun_proxy(),
            "Sun",
        ),
        "point" => (
            crate::scene::light::Light::point(),
            crate::geometry::shapes::point_proxy(),
            "Point light",
        ),
        _ => return None,
    };
    let (render_index, model, colour) = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.add_light_at_view(mesh)
    })?;
    let scene_index = crate::scene::add_object(
        label,
        crate::scene::transform::Transform::from_matrix(model),
        crate::scene::material::Material {
            base_color: [colour[0], colour[1], colour[2]],
            ..crate::scene::material::Material::default()
        },
        crate::scene::ObjectKind::Light(light),
    );
    share_mesh_with_scene(render_index);
        if scene_index != render_index {
        eprintln!(
            "Husk: scene has object {scene_index} but the renderer has {render_index}; the two lists are out of step"
        );
    }
    push_scene_lights();
    Some(render_index)
}

/// A light as the Properties panel shows it: sun or point, colour (red,
/// green, blue, each 0 to 1), intensity, and the top of the intensity
/// range for this kind of light.
pub struct ObjectLight {
    pub is_sun: bool,
    pub color: (f32, f32, f32),
    pub intensity: f32,
    pub max_intensity: f32,
}

/// The active object's light, if it is a light; None for anything else.
#[flutter_rust_bridge::frb(sync)]
pub fn active_light() -> Option<ObjectLight> {
    crate::scene::active_light().map(|light| ObjectLight {
        is_sun: light.kind == crate::scene::light::LightKind::Sun,
        color: (light.color[0], light.color[1], light.color[2]),
        intensity: light.intensity,
        max_intensity: light.max_intensity(),
    })
}

/// Sets the active light's colour and intensity (held inside their
/// ranges). The kind (sun or point) stays as it is. False, changing
/// nothing, if the active object is not a light or a value is not a
/// finite number.
#[flutter_rust_bridge::frb(sync)]
pub fn set_active_light(color: (f32, f32, f32), intensity: f32) -> bool {
    let values = [color.0, color.1, color.2, intensity];
    if !values.iter().all(|value| value.is_finite()) {
        return false;
    }
    let Some(current) = crate::scene::active_light() else {
        return false;
    };
crate::scene::push_undo(Some("light"));
    let applied = crate::scene::set_active_light(
    crate::scene::light::Light {
            kind: current.kind,
            color: [color.0, color.1, color.2],
            intensity,
        }
        .clamped(),
    );
    if applied {
        push_scene_lights();
    }
    applied
}

/// Hangs the object at `child` below the object at `parent`, or frees it
/// (`parent` None). The object stays where it is. False, changing nothing,
/// for an unknown index or a loop (a parent below its own child).
#[flutter_rust_bridge::frb(sync)]
pub fn set_object_parent(child: usize, parent: Option<usize>) -> bool {
    let changed = crate::scene::set_parent(child, parent);
    if changed {
        push_scene_models();
        push_scene_camera();
        push_scene_lights();
    }
    changed
}

/// For each object, in list order, the index of its parent (None at the
/// top level).
#[flutter_rust_bridge::frb(sync)]
pub fn object_parents() -> Vec<Option<usize>> {
    crate::scene::object_parents()
}

/// Makes the object at `child` follow bone `bone` of the object at `parent`
/// through the pose, staying where it is. False, changing nothing, for an
/// unknown object, a bone the parent does not have, or a loop.
#[flutter_rust_bridge::frb(sync)]
pub fn set_object_bone_parent(child: usize, parent: usize, bone: usize) -> bool {
    let changed = crate::scene::set_parent_to_bone(child, parent, bone);
    if changed {
        push_scene_models();
        push_scene_camera();
        push_scene_lights();
    }
    changed
}

/// For each object, in list order, the bone of its parent that it follows
/// (None for an object that does not follow a bone).
#[flutter_rust_bridge::frb(sync)]
pub fn object_bone_parents() -> Vec<Option<usize>> {
    crate::scene::object_bone_parents()
}

/// Binds the mesh at `child` to the rig at `rig`, as Blender's Ctrl+P > Armature
/// Deform > With Automatic Weights does: the mesh is parented to the rig and stays
/// where it is, and its skin weights are computed from the rig's bones. From then
/// on the rig's pose moves the mesh. One undo step. Returns (true, summary) or
/// (false, why not).
#[flutter_rust_bridge::frb(sync)]
pub fn bind_object_to_rig(child: usize, rig: usize) -> (bool, String) {
    match crate::scene::bind_object_to_rig(child, rig) {
        Ok(()) => {
            rebuild_renderer_from_scene();
            (
                true,
                String::from("Bound to the rig: its weights are computed from the rig's bones"),
            )
        }
        Err(reason) => (false, reason),
    }
}

/// Unbinds the mesh at `child` from its rig: its skin weights go, and it is no
/// longer moved by the rig's pose. It stays parented to the rig until freed. One
/// undo step. False, changing nothing, for a mesh that is not bound or is locked.
#[flutter_rust_bridge::frb(sync)]
pub fn unbind_object_skin(child: usize) -> bool {
    if !crate::scene::unbind_object_skin(child) {
        return false;
    }
    rebuild_renderer_from_scene();
    true
}

/// For each object, in list order, the index of the rig it is bound to (None for
/// an object that is not bound).
#[flutter_rust_bridge::frb(sync)]
pub fn object_skins() -> Vec<Option<usize>> {
    crate::scene::object_skins()
}

/// For each object, in list order, what it is: "mesh", "rig", "camera" or "light".
#[flutter_rust_bridge::frb(sync)]
pub fn object_kinds() -> Vec<String> {
    crate::scene::object_kinds()
        .into_iter()
        .map(|kind| kind.to_string())
        .collect()
}
/// Brings every drawn placement up to date with the scene. Call after
/// anything that changes a pose, so parts that follow bones follow it.
#[flutter_rust_bridge::frb(sync)]
pub fn refresh_models() {
    push_scene_models();
    push_scene_camera();
    push_scene_lights();
}

/// Imports a glTF or GLB file as a new object and makes it the active one.
/// A file with a rig comes with its skeleton and skin weights; any other file
/// comes in as a plain mesh. The viewport then looks at the new object.
/// Returns (true, summary) or (false, reason).
#[flutter_rust_bridge::frb(sync)]
pub fn import_glb(path: String) -> (bool, String) {
    // TEMPORARY: the same desktop cap the startup loader used.
    const MAX_TRIANGLES: usize = 500_000;
    const IMPORT_COLOR: [f32; 4] = [0.80, 0.80, 0.82, 1.0];

let rigged = crate::import::rigged::load_gltf_rig(&path, MAX_TRIANGLES);
    // The look of the file's one material, when it comes in as a single object.
    let mut file_material: Option<crate::import::rigged::ImportedMaterial> = None;
    // A rigged file that has pictures, or more than one material, comes in as a rig
    // and one part for each material (see `import_rigged_character`). Any other
    // rigged file is one object with bones of its own, as before.
if let Ok(model) = &rigged {
        file_material = model.parts.first().map(|part| part.material.clone());
    if model.parts.len() > 1 || model.images.iter().any(|image| image.is_some()) {
            return import_rigged_character(&path, model);
        }
    }
    // A file with no rig that has pictures, or more than one material, comes in
    // as a group of parts, one for each material (see `import_static_model`).
    if rigged.is_err() {
        if let Ok(model) = crate::import::mesh::load_gltf_parts(&path, MAX_TRIANGLES) {
            file_material = model.parts.first().map(|part| part.material.clone());
            if model.parts.len() > 1 || model.images.iter().any(|image| image.is_some()) {
                let why = rigged.as_ref().err().cloned().unwrap_or_default();
                return import_static_model(&path, &model, &why);
            }
        }
    }
    let (mesh, rig, note) = match rigged {
    Ok(model) => (
            model.mesh,
            Some((model.skeleton, model.vertex_weights)),
            String::new(),
        ),
        Err(rig_error) => match crate::import::mesh::load_gltf(&path, MAX_TRIANGLES) {
            Ok(mesh) => {
                let note = if rig_error.starts_with("This glTF file has no rig") {
                    String::from(" (no rig in the file)")
                } else {
                    format!(" (the rig was not imported: {rig_error})")
                };
                (mesh, None, note)
            }
            Err(reason) => return (false, reason),
        },
    };

    let name = std::path::Path::new(&path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Model")
        .to_string();
    let vertex_count = mesh.positions.len();
    let bone_count = rig.as_ref().map_or(0, |(skeleton, _)| skeleton.bones.len());

    let Some(render_index) = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.add_object(mesh, glam::Mat4::IDENTITY, IMPORT_COLOR)
    }) else {
        return (false, String::from("There is no renderer to import into"));
    };
    let scene_index = crate::scene::add_object(
        &name,
        crate::scene::transform::Transform::default(),
        crate::scene::material::Material {
            base_color: file_material.as_ref().map_or(
            [IMPORT_COLOR[0], IMPORT_COLOR[1], IMPORT_COLOR[2]],
            |look| look.base_color,
        ),
        roughness: file_material.as_ref().map_or(0.4, |look| look.roughness),
        metalness: file_material.as_ref().map_or(0.2, |look| look.metalness),
        emissive: file_material.as_ref().map_or([0.0; 3], |look| look.emissive),
            ..crate::scene::material::Material::default()
        },
        crate::scene::ObjectKind::Mesh,
    );
    if scene_index != render_index {
        eprintln!(
            "Husk: scene has object {scene_index} but the renderer has {render_index}; the two lists are out of step"
        );
    }

    share_mesh_with_scene(render_index);

    // The new object becomes the active one, so the weights below and every
    // tool act on it.
    crate::scene::set_active_object(render_index);
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_active_object(render_index)
    });
    crate::scene::active_object().name = name.clone();
    // The drawing gets the same look as the scene's object.
    let look = crate::scene::active_material().1;
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.set_object_material(render_index, &look)
    });

    if let Some((skeleton, vertex_weights)) = rig {
        crate::platform::ffi::with_active_renderer(|renderer| {
            renderer.update_vertex_weights(&vertex_weights)
        });
        let mut active = crate::scene::active_object();
        active.pose = crate::animation::pose::Pose::rest_for(&skeleton);
        active.skeleton = skeleton;
        active.weights = Some(vertex_weights);
    }

    let size = crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.frame_object(render_index)
    })
    .flatten();
    let size_text = match size {
        Some(size) => format!(", {size:.2} units across"),
        None => String::new(),
    };
    let rig_text = if bone_count > 0 {
        format!(", {bone_count} bones")
    } else {
        String::new()
    };
    (
        true,
        format!("Imported {name}: {vertex_count} vertices{rig_text}{size_text}{note}"),
    )
}

/// Imports a model with no skeleton as a group (an empty rig) and one mesh part for
/// each material, each wearing its picture (see `Scene::import_rigged_character`,
/// which also does this when the parts have no weights). Returns (true, summary) or
/// (false, reason).
fn import_static_model(
    path: &str,
    model: &crate::import::mesh::StaticModel,
    rig_error: &str,
) -> (bool, String) {
    let name = std::path::Path::new(path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Model")
        .to_string();
    let parts: Vec<crate::scene::ImportedPart> = model
        .parts
        .iter()
        .map(|part| crate::scene::ImportedPart {
            name: part.material.name.clone(),
            mesh: model.part_geometry(part),
            weights: Vec::new(),
            maps: part.material.maps,
            material: crate::scene::material::Material {
                base_color: part.material.base_color,
                normal_strength: part.material.normal_strength,
                emissive: part.material.emissive,
                tiling: part.material.tiling,
                offset: part.material.offset,
                roughness: part.material.roughness,
                metalness: part.material.metalness,
                ..crate::scene::material::Material::default()
            },
            image: part.material.image,
        })
        .collect();
    let part_count = parts.len();
    let vertex_count = model.mesh.positions.len();

    let (_group, mut notes) = match crate::scene::import_rigged_character(
        &name,
        crate::rig::Skeleton::default(),
        parts,
        &model.images,
    ) {
        Ok(done) => done,
        Err(reason) => return (false, reason),
    };
    notes.extend(model.notes.iter().cloned());
    if !rig_error.is_empty() && !rig_error.starts_with("This glTF file has no rig") {
        notes.push(format!("the rig was not imported: {rig_error}"));
    }

    rebuild_renderer_from_scene();
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.frame_all());

    let mut message = format!("Imported {name}: {part_count} parts, {vertex_count} vertices");
    if !notes.is_empty() {
        message.push_str(&format!(" ({})", notes.join("; ")));
    }
    (true, message)
}

/// Imports a rigged model as a rig object and one part for each material, each
/// part bound to the rig with the file's own skin weights and wearing its picture
/// (see `Scene::import_rigged_character`). The viewport then looks at all of it.
/// Returns (true, summary) or (false, reason).
fn import_rigged_character(
    path: &str,
    model: &crate::import::rigged::RiggedModel,
) -> (bool, String) {
    let name = std::path::Path::new(path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Model")
        .to_string();
    let parts: Vec<crate::scene::ImportedPart> = model
        .parts
        .iter()
        .map(|part| {
            let (mesh, weights) = model.part_geometry(part);
            crate::scene::ImportedPart {
                name: part.material.name.clone(),
                mesh,
                weights,
                maps: part.material.maps,
                material: crate::scene::material::Material {
                    base_color: part.material.base_color,
                    normal_strength: part.material.normal_strength,
                    emissive: part.material.emissive,
                    tiling: part.material.tiling,
                    offset: part.material.offset,
                    roughness: part.material.roughness,
                    metalness: part.material.metalness,
                    ..crate::scene::material::Material::default()
                },
                image: part.material.image,
            }
        })
        .collect();
    let part_count = parts.len();
    let vertex_count = model.mesh.positions.len();
    let bone_count = model.skeleton.bones.len();

    let (_rig_index, mut notes) = match crate::scene::import_rigged_character(
        &name,
        model.skeleton.clone(),
        parts,
        &model.images,
    ) {
        Ok(done) => done,
        Err(reason) => return (false, reason),
    };
    notes.extend(model.notes.iter().cloned());

    // Every drawn object is made again from the scene, which now holds the rig, the
    // parts and their pictures; then the viewport looks at the character.
    rebuild_renderer_from_scene();
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.frame_all());

    let mut message = format!(
        "Imported {name}: {part_count} parts, {vertex_count} vertices, {bone_count} bones"
    );
    if !notes.is_empty() {
        message.push_str(&format!(" ({})", notes.join("; ")));
    }
    (true, message)
}

/// Gives the scene object at `index` the same mesh the renderer draws that
/// object from. Both hold a handle to the same data, so nothing is copied.
fn share_mesh_with_scene(index: usize) {
    let mesh = crate::platform::ffi::with_active_renderer(|renderer| renderer.object_mesh(index))
        .flatten();
    if let Some(mesh) = mesh {
        crate::scene::set_object_mesh(index, mesh);
    }
}

/// A surface under the cursor, as the viewport reads it: which object it
/// belongs to, the point and which way the surface faces there (both in the
/// scene).
pub struct SurfaceSpot {
    pub object: usize,
    pub position: (f32, f32, f32),
    pub normal: (f32, f32, f32),
}

/// The nearest surface under screen pixel (x, y), or None over empty space.
/// With `skip_active` the active object and everything parented below it are
/// left out, so an object being dragged does not land on itself.
#[flutter_rust_bridge::frb(sync)]
pub fn surface_under_cursor(x: f64, y: f64, skip_active: bool) -> Option<SurfaceSpot> {
    let (_, active) = crate::scene::object_list();
    let parents = crate::scene::object_parents();
    let mut skip = vec![false; parents.len()];
    if skip_active {
        for index in 0..parents.len() {
            let mut current = Some(index);
            for _ in 0..=parents.len() {
                match current {
                    Some(i) if i == active => {
                        skip[index] = true;
                        break;
                    }
                    Some(i) => current = parents[i],
                    None => break,
                }
            }
        }
    }
    let hit = crate::platform::ffi::with_active_renderer(|renderer| {
        renderer.surface_at(x as f32, y as f32, &skip)
    })
    .flatten()?;
    Some(SurfaceSpot {
        object: hit.object,
        position: (hit.point.x, hit.point.y, hit.point.z),
        normal: (hit.normal.x, hit.normal.y, hit.normal.z),
    })
}

/// Puts the active object on the surface under screen pixel (x, y): its
/// origin goes to the point the cursor meets, and its +Y axis turns to the
/// way the surface faces, keeping as much of its spin as possible. The active
/// object and its children are ignored, so it cannot land on itself. False,
/// changing nothing, over empty space or when the active object is locked.
#[flutter_rust_bridge::frb(sync)]
pub fn snap_active_to_surface(x: f64, y: f64) -> bool {
    let Some(spot) = surface_under_cursor(x, y, true) else {
        return false;
    };
    let mut world = crate::scene::active_transform().1;
    world.translation = glam::Vec3::new(spot.position.0, spot.position.1, spot.position.2);
    world.rotation = crate::scene::transform::align_up_to(
        world.rotation,
        glam::Vec3::new(spot.normal.0, spot.normal.1, spot.normal.2),
    );
    let euler = world.euler_degrees();
    set_active_object_transform(ObjectTransform {
        position: (world.translation.x, world.translation.y, world.translation.z),
        rotation_degrees: (euler.x, euler.y, euler.z),
        scale: (world.scale.x, world.scale.y, world.scale.z),
    })
}


/// One project in Husk's own folder, as the Home screen shows it: its name,
/// where it is, how long ago it changed, its size and a small picture of how
/// it looked when it was saved (raw RGBA pixels, empty when there is none).
pub struct ProjectCard {
    pub name: String,
    pub path: String,
    pub seconds_ago: u64,
    pub bytes: u64,
    pub thumb_width: u32,
    pub thumb_height: u32,
    pub thumb_rgba: Vec<u8>,
}

/// The projects in Husk's own folder, newest first.
#[flutter_rust_bridge::frb(sync)]
pub fn home_projects() -> Vec<ProjectCard> {
    crate::project::library::list()
        .into_iter()
        .map(|entry| {
            let (thumb_width, thumb_height, thumb_rgba) =
                crate::project::library::read_thumbnail(std::path::Path::new(&entry.path))
                    .unwrap_or((0, 0, Vec::new()));
            ProjectCard {
                name: entry.name,
                path: entry.path,
                seconds_ago: entry.seconds_ago,
                bytes: entry.bytes,
                thumb_width,
                thumb_height,
                thumb_rgba,
            }
        })
        .collect()
}

/// How many projects Husk keeps in its own folder at once.
#[flutter_rust_bridge::frb(sync)]
pub fn home_project_limit() -> usize {
    crate::project::library::MAX_PROJECTS
}

/// A path in Husk's own folder for a new project, or None when the folder is
/// already full.
#[flutter_rust_bridge::frb(sync)]
pub fn home_new_project_path() -> Option<String> {
    crate::project::library::new_path().map(|path| path.to_string_lossy().to_string())
}

/// Deletes a project (and its picture) from Husk's own folder. Returns
/// (true, message) or (false, reason).
#[flutter_rust_bridge::frb(sync)]
pub fn home_delete_project(path: String) -> (bool, String) {
    match crate::project::library::delete(&path) {
        Ok(()) => (true, String::from("Project deleted")),
        Err(reason) => (false, reason),
    }
}

/// The projects opened or saved lately from outside Husk's own folder (those in
/// it have slots of their own), newest first, for the Recent files list on the
/// Home screen. They come without pictures.
#[flutter_rust_bridge::frb(sync)]
pub fn home_recent_projects() -> Vec<ProjectCard> {
    crate::project::library::recent()
        .into_iter()
        .map(|entry| ProjectCard {
            name: entry.name,
            path: entry.path,
            seconds_ago: entry.seconds_ago,
            bytes: entry.bytes,
            thumb_width: 0,
            thumb_height: 0,
            thumb_rgba: Vec::new(),
        })
        .collect()
}

/// Takes a project off the Recent files list. The project's file is not touched.
#[flutter_rust_bridge::frb(sync)]
pub fn home_forget_project(path: String) {
    crate::project::library::forget(&path);
}

/// Notes a project that was just opened or saved, for the Recent files list.
#[flutter_rust_bridge::frb(sync)]
pub fn home_remember_project(path: String) {
    crate::project::library::remember(&path);
}

/// Whether the scene has changes that are not in a saved project file.
#[flutter_rust_bridge::frb(sync)]
pub fn has_unsaved_changes() -> bool {
    crate::scene::has_unsaved_changes()
}

/// Marks the scene as having unsaved changes (for recovered work).
#[flutter_rust_bridge::frb(sync)]
pub fn mark_scene_unsaved() {
    crate::scene::mark_unsaved();
}

/// Starts a fresh, empty scene, as at start-up.
#[flutter_rust_bridge::frb(sync)]
pub fn new_scene() {
    crate::scene::reset_scene();
    let world = crate::scene::world();
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.set_world(&world));
    rebuild_renderer_from_scene();
}

/// Saves a picture of the viewport beside a project in Husk's own folder, for
/// the Home screen's card. Projects saved anywhere else get none.
fn save_thumbnail_if_managed(path: &str) {
    if !crate::project::library::is_managed(path) {
        return;
    }
    let thumbnail = crate::platform::ffi::with_active_renderer(|renderer| {
        renderer.last_frame_rgba().and_then(|(width, height, pixels)| {
            crate::project::library::shrink(pixels, width as usize, height as usize, 320)
        })
    })
    .flatten();
    if let Some((width, height, rgba)) = thumbnail {
        crate::project::library::write_thumbnail(std::path::Path::new(path), width, height, &rgba);
    }
}

/// Writes a recovery copy of the scene if it changed since the last one. It is
/// called every couple of minutes. Returns whether it wrote one.
#[flutter_rust_bridge::frb(sync)]
pub fn autosave_if_changed() -> bool {
    match crate::scene::autosave_if_changed() {
        Ok(wrote) => wrote,
        Err(reason) => {
            eprintln!("Husk: the recovery copy could not be written: {reason}");
            false
        }
    }
}

/// A recovery copy left by an earlier session: where it is and how many
/// seconds old it is.
pub struct RecoveryInfo {
    pub path: String,
    pub seconds_ago: u64,
}

/// The recovery copy an earlier session left, if there is one.
#[flutter_rust_bridge::frb(sync)]
pub fn recovery_info() -> Option<RecoveryInfo> {
    crate::project::recovery::recovery_info()
        .map(|(path, seconds_ago)| RecoveryInfo { path, seconds_ago })
}

/// Deletes the recovery copy.
#[flutter_rust_bridge::frb(sync)]
pub fn discard_recovery() {
    crate::project::recovery::clear_recovery();
}

/// Saves the whole scene (every object, the world and the output settings) to
/// `path` as a Husk project file. Returns (true, summary) or (false, reason).
#[flutter_rust_bridge::frb(sync)]
pub fn save_scene(path: String) -> (bool, String) {
    match crate::scene::with_scene(|scene| {
        crate::project::scene_file::write_scene(&path, scene)
    }) {
        Some(Ok(summary)) => {
            crate::project::recovery::clear_recovery();
            crate::scene::mark_saved();
            save_thumbnail_if_managed(&path);
            (true, summary)
        }
        Some(Err(reason)) => (false, reason),
        None => (false, String::from("There is no scene to save")),
    }
}

/// Exports the whole scene to `path` as one binary glTF file (.glb): meshes with
/// their colour, roughness and metalness, rigs and skins, cameras, lights, and the
/// animation of bones and of placement baked at the scene's frame rate. Returns
/// (true, summary) or (false, reason).
#[flutter_rust_bridge::frb(sync)]
pub fn export_glb(path: String) -> (bool, String) {
    match crate::scene::with_scene(|scene| crate::scene::export::write_glb(&path, scene)) {
        Some(Ok(summary)) => (true, summary),
        Some(Err(reason)) => (false, reason),
        None => (false, String::from("There is no scene to export")),
    }
}

/// Opens a Husk project file, replacing the whole scene, and looks at it.
/// Returns (true, summary) or (false, reason); on false nothing changed.
#[flutter_rust_bridge::frb(sync)]
pub fn load_scene(path: String) -> (bool, String) {
    let scene = match crate::project::scene_file::read_scene(&path) {
        Ok(scene) => scene,
        Err(reason) => return (false, reason),
    };
    let summary = format!("Opened {} objects from {path}", scene.objects.len());
    let world = scene.world;
    crate::scene::replace_scene(scene);
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.set_world(&world));
    rebuild_renderer_from_scene();
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.frame_all());
    (true, summary)
}

/// Duplicates the active object beside itself and makes the copy the active
/// one. A copy keeps its original's parent, so a copy of an eye stays on the
/// same head. Returns the copy's index, or None when the active object has
/// nothing to copy.
#[flutter_rust_bridge::frb(sync)]
pub fn duplicate_active_object() -> Option<usize> {
    let index = crate::scene::duplicate_active()?;
    rebuild_renderer_from_scene();
    Some(index)
}

/// Copies the active object to the clipboard (Ctrl+C). False, changing
/// nothing, when it has nothing to copy.
#[flutter_rust_bridge::frb(sync)]
pub fn copy_active_object() -> bool {
    crate::scene::copy_active()
}

/// Pastes the clipboard as a new object (Ctrl+V) and makes it the active
/// one. Returns its index, or None when nothing was copied.
#[flutter_rust_bridge::frb(sync)]
pub fn paste_object() -> Option<usize> {
    let index = crate::scene::paste()?;
    rebuild_renderer_from_scene();
    Some(index)
}

/// Brings the renderer in step with the scene from scratch: every object is
/// drawn again from what the scene holds. Undo and redo use it, because they
/// can add, remove and change any object at once.
fn rebuild_renderer_from_scene() {
    let (states, active) = crate::scene::draw_states();
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
        renderer.rebuild_objects(states, active)
    });
    push_scene_camera();
    push_scene_lights();
}

/// Goes back to the state before the last change to the scene. False,
/// changing nothing, when there is nothing to undo.
#[flutter_rust_bridge::frb(sync)]
pub fn undo_edit() -> bool {
    if !crate::scene::undo() {
        return false;
    }
    rebuild_renderer_from_scene();
    true
}

/// Goes forward again after an undo. False, changing nothing, when there is
/// nothing to redo.
#[flutter_rust_bridge::frb(sync)]
pub fn redo_edit() -> bool {
    if !crate::scene::redo() {
        return false;
    }
    rebuild_renderer_from_scene();
    true
}

/// Tells the renderer where every object is drawn: its world placement,
/// parents included. The scene is the source of truth, so this is called
/// after anything that moves an object that may have children.
fn push_scene_models() {
    let models = crate::scene::world_matrices();
    let bound = crate::scene::bound_skinning();
    crate::platform::ffi::with_active_renderer_mut(|renderer| {
// Parts bound to a rig take that rig's pose (see `Scene::skin_matrices_for`).
        for (index, matrices) in &bound {
            renderer.set_object_bone_matrices(*index, matrices);
        }
        for (index, model) in models.iter().enumerate() {
        renderer.set_object_model(index, *model);
        }
    });
}

/// Tells the renderer which lights the scene has and where they are. The
/// scene is the source of truth, so this is called after anything that
/// changes them.
fn push_scene_lights() {
    let lights = crate::scene::scene_lights();
    crate::platform::ffi::with_active_renderer(|renderer| renderer.set_lights(&lights));
}

/// The scene's world as the Properties panel shows it: the background
/// colour (red, green, blue, each 0 to 1), how strong the soft studio light
/// on surfaces is, and how strong the studio reflections are (each 0 to 2;
/// 1 is the usual look).
pub struct WorldSettings {
    pub background: (f32, f32, f32),
    pub ambient: f32,
    pub reflections: f32,
    /// The colour at the top of the background when the gradient is on; the
    /// background colour is then the one at the bottom.
    pub background_top: (f32, f32, f32),
    pub gradient: bool,
    /// Whether objects cast shadows (sun and point lights).
    pub shadows: bool,
    /// How much of the light a shadow hides, 0 to 1.
    pub shadow_darkness: f32,
    /// How soft the edge of a shadow is, 0.5 (sharp) to 4 (soft).
    pub shadow_softness: f32,
}

/// The scene's world.
#[flutter_rust_bridge::frb(sync)]
pub fn world_settings() -> WorldSettings {
    let world = crate::scene::world();
    WorldSettings {
        background: (world.background[0], world.background[1], world.background[2]),
        ambient: world.ambient,
        reflections: world.reflections,
        background_top: (
            world.background_top[0],
            world.background_top[1],
            world.background_top[2],
        ),
        gradient: world.gradient,
        shadows: world.shadows,
        shadow_darkness: world.shadow_darkness,
        shadow_softness: world.shadow_softness,
    }
}

/// Sets the scene's world and redraws it. Values outside their ranges are
/// held inside them. Returns false, changing nothing, for any value that is
/// not a finite number.
#[flutter_rust_bridge::frb(sync)]
pub fn set_world_settings(settings: WorldSettings) -> bool {
    let values = [
        settings.background.0,
        settings.background.1,
        settings.background.2,
        settings.ambient,
        settings.reflections,
    ];
    if !values.iter().all(|value| value.is_finite()) {
        return false;
    }
    if !(settings.shadow_darkness.is_finite() && settings.shadow_softness.is_finite()) {
        return false;
    }
    let top = settings.background_top;
    if !(top.0.is_finite() && top.1.is_finite() && top.2.is_finite()) {
        return false;
    }
    let world = crate::scene::world::World {
    background: [settings.background.0, settings.background.1, settings.background.2],
        ambient: settings.ambient,
        reflections: settings.reflections,
        background_top: [top.0, top.1, top.2],
        gradient: settings.gradient,
        shadows: settings.shadows,
        shadow_darkness: settings.shadow_darkness,
        shadow_softness: settings.shadow_softness,
    }
    .clamped();
    crate::scene::set_world(world);
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.set_world(&world));
    true
}

/// Tells the renderer which scene camera to look through, where it is, its
/// lens and the output frame's shape. The scene is the source of truth, so
/// this is called after anything that changes them.
fn push_scene_camera() {
    let aspect = crate::scene::output().aspect();
    let camera = crate::scene::scene_camera().map(|(transform, lens)| {
        crate::render::renderer::CameraView {
            world: transform.placement_matrix(),
            fov_degrees: lens.fov_degrees,
            frame_aspect: aspect,
        }
    });
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.set_scene_camera(camera));
}

/// Starts or stops looking through the scene camera (the first camera in
/// the scene). Returns whether the viewport is looking through it now:
/// false when asked to start but the scene has no camera.
#[flutter_rust_bridge::frb(sync)]
pub fn set_camera_view(on: bool) -> bool {
    push_scene_camera();
    crate::platform::ffi::with_active_renderer_mut(|renderer| renderer.set_camera_view(on))
        .unwrap_or(false)
}

/// Whether the viewport is looking through the scene camera.
#[flutter_rust_bridge::frb(sync)]
pub fn camera_view_active() -> bool {
    crate::platform::ffi::with_active_renderer(|renderer| renderer.camera_view_active())
        .unwrap_or(false)
}

/// While looking through the scene camera: where the output frame sits in
/// the viewport, as (x, y, width, height) in render pixels. None otherwise.
#[flutter_rust_bridge::frb(sync)]
pub fn camera_frame_rect() -> Option<(f32, f32, f32, f32)> {
    crate::platform::ffi::with_active_renderer(|renderer| renderer.camera_frame_rect()).flatten()
}

/// The finished video's width, height (pixels) and frame rate.
#[flutter_rust_bridge::frb(sync)]
pub fn output_settings() -> (u32, u32, u32) {
    let output = crate::scene::output();
    (output.width, output.height, output.fps)
}

/// Sets the finished video's width, height and frame rate. Sizes are held
/// between 16 and 7680 and made even, and the rate between 1 and 120.
/// Returns the values that were kept.
#[flutter_rust_bridge::frb(sync)]
pub fn set_output_settings(width: u32, height: u32, fps: u32) -> (u32, u32, u32) {
    let kept = crate::scene::output::Output { width, height, fps }.clamped();
    crate::scene::set_output(kept);
    push_scene_camera();
    (kept.width, kept.height, kept.fps)
}

#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
flutter_rust_bridge::setup_default_user_utils();
}
