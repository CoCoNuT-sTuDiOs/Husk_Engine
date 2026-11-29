//! The default human skeleton: the 22 joints that VRM, Unity and Godot all
//! understand, placed from a table.
//!
//! The positions are taken from Blender's Rigify human metarig (`human.py` in
//! Rigify's `metarigs` folder; SPDX-FileCopyrightText: 2010-2022 Blender
//! Foundation, SPDX-License-Identifier: GPL-2.0-or-later). A Rigify bone has a
//! head and a tail and a Husk bone is one joint, so each joint here is the head
//! of the Rigify bone named in its comment, and the tails are dropped. Blender's
//! world is Z-up and its models face -Y; Husk's is Y-up and its models face +Z,
//! so a Blender point (x, y, z) is (x, z, -y) here. The left side is +X in both.
//!
//! The table is plain data. It lists the centre line and the left side only;
//! the right side is made by mirroring (`bone_edit::symmetrize`), so a later
//! template, or an add-on, can bring a table of its own.

use glam::Vec3;


use crate::rig::bone_edit::{flip_side_name, symmetrize};
use crate::rig::Skeleton;

/// One joint of a template.
pub struct TemplateJoint {
    /// What the joint is called in Husk.
    pub name: &'static str,
    /// What it is in a human body: a VRM humanoid bone name.
    pub role: &'static str,
    /// The joint it hangs below: a number earlier in the table, or None.
    pub parent: Option<usize>,
    /// Where it is when the human is 1.0 in size, in the skeleton's own space:
    /// Y up, facing +Z, left side +X, feet on the ground, centred on x = 0.
    pub position: [f32; 3],
}

/// The default human, centre line and left side. About 1.98 units tall.
pub const HUMANOID_BASE: [TemplateJoint; 14] = [
    // Rigify: spine
    TemplateJoint { name: "hips", role: "hips", parent: None, position: [0.0, 1.0099, -0.0552] },
    // Rigify: spine.001
    TemplateJoint { name: "spine", role: "spine", parent: Some(0), position: [0.0, 1.1573, -0.0172] },
    // Rigify: spine.002
    TemplateJoint { name: "chest", role: "chest", parent: Some(1), position: [0.0, 1.2929, -0.0004] },
    // Rigify: spine.003
    TemplateJoint { name: "upper_chest", role: "upperChest", parent: Some(2), position: [0.0, 1.4657, -0.0059] },
    // Rigify: spine.004
    TemplateJoint { name: "neck", role: "neck", parent: Some(3), position: [0.0, 1.6582, -0.0114] },
    // Rigify: spine.006
    TemplateJoint { name: "head", role: "head", parent: Some(4), position: [0.0, 1.7813, 0.0247] },
    // Rigify: shoulder.L
    TemplateJoint { name: "shoulder.L", role: "leftShoulder", parent: Some(3), position: [0.0183, 1.6051, 0.0684] },
    // Rigify: upper_arm.L
    TemplateJoint { name: "upper_arm.L", role: "leftUpperArm", parent: Some(6), position: [0.1953, 1.5846, -0.0267] },
    // Rigify: forearm.L
    TemplateJoint { name: "forearm.L", role: "leftLowerArm", parent: Some(7), position: [0.4424, 1.4491, -0.0885] },
    // Rigify: hand.L
    TemplateJoint { name: "hand.L", role: "leftHand", parent: Some(8), position: [0.6594, 1.3061, -0.0492] },
    // Rigify: thigh.L
    TemplateJoint { name: "thigh.L", role: "leftUpperLeg", parent: Some(0), position: [0.0980, 1.0720, -0.0124] },
    // Rigify: shin.L
    TemplateJoint { name: "shin.L", role: "leftLowerLeg", parent: Some(10), position: [0.0980, 0.5372, 0.0286] },
    // Rigify: foot.L
    TemplateJoint { name: "foot.L", role: "leftFoot", parent: Some(11), position: [0.0980, 0.0852, -0.0162] },
    // Rigify: toe.L
    TemplateJoint { name: "toe.L", role: "leftToes", parent: Some(12), position: [0.0980, 0.0167, 0.0934] },
];

/// Adds the default human to a skeleton that has no bones yet, `scale` times
/// the size of the table (1.0 is about 1.98 units tall), centred on x = 0 with
/// its feet at y = 0. False, changing nothing, when the skeleton already has
/// bones or `scale` is not a positive number.
pub fn add_default_humanoid(skeleton: &mut Skeleton, scale: f32) -> bool {
    if !skeleton.bones.is_empty() || !scale.is_finite() || scale <= 0.0 {
        return false;
    }
    add_template(skeleton, &HUMANOID_BASE, scale);
    true
}

/// Adds the joints of `table` to the end of `skeleton`, then mirrors every
/// left-side part (a joint whose role starts with "left" and whose parent's
/// does not) to make the right side.
fn add_template(skeleton: &mut Skeleton, table: &[TemplateJoint], scale: f32) {
    let positions: Vec<Vec3> = table
        .iter()
        .map(|joint| Vec3::from_array(joint.position) * scale)
        .collect();
    add_template_at(skeleton, table, &positions);
}

/// Like `add_template`, with every joint at the place `positions` gives it (one
/// for each joint of `table`, in the skeleton's space) instead of the table's own.
fn add_template_at(skeleton: &mut Skeleton, table: &[TemplateJoint], positions: &[Vec3]) {
let first = skeleton.bones.len();
    for (joint_index, joint) in table.iter().enumerate() {
        let here = positions[joint_index];
        let local = match joint.parent {
            Some(parent) => here - positions[parent],
            None => here,
        };
        let index = skeleton.add_bone(
            joint.name,
            joint.parent.map(|parent| first + parent),
            local,
        );
        skeleton.bones[index].role = Some(joint.role.to_string());
    }
    for (index, joint) in table.iter().enumerate() {
        let is_left = joint.role.starts_with("left");
        let hangs_below_left = joint
            .parent
            .is_some_and(|parent| table[parent].role.starts_with("left"));
        if is_left && !hangs_below_left {
            symmetrize(skeleton, first + index);
        }
    }
}

/// Where a person clicked on the character, in the skeleton's own space: the
/// chin, the groin (the crotch) and, on one side of the body, the wrist, the
/// elbow and the knee, plus the lowest point of the character (the floor under
/// the feet). It does not matter which side: the character's left (+X) and its
/// right fit alike.
#[derive(Clone, Copy, Debug)]
pub struct HumanLandmarks {
    pub chin: Vec3,
    pub groin: Vec3,
    pub wrist: Vec3,
    pub elbow: Vec3,
    pub knee: Vec3,
    pub floor: f32,
}

/// The height of the chin in the table: the head of the `chin` bone of Rigify's
/// full human metarig, in Husk's axes.
const TEMPLATE_CHIN_Y: f32 = 1.7392;

/// The height of the crotch in the table. Rigify's metarig has no point there,
/// so this is Husk's own estimate: about 47 percent of the table's height. It is
/// the one number of the fit that is not taken from Blender; tune it here.
const TEMPLATE_GROIN_Y: f32 = 0.93;

/// The middle line of the body: halfway between the chin and the groin.
fn midline(marks: &HumanLandmarks) -> f32 {
    (marks.chin.x + marks.groin.x) * 0.5
}

/// Where the 14 joints of `HUMANOID_BASE` go for these landmarks, with the
/// body's middle line at x = 0 (the caller moves it to the real middle). The
/// wrist, elbow and knee joints are exactly the clicks. None for numbers that
/// are not finite, or when the chin, groin, knee and floor are not in that
/// order from top to bottom.
fn fit_positions(marks: &HumanLandmarks) -> Option<[Vec3; 14]> {
    let points = [marks.chin, marks.groin, marks.wrist, marks.elbow, marks.knee];
    if !points.iter().all(|point| point.is_finite()) || !marks.floor.is_finite() {
        return None;
    }
    let ordered = marks.chin.y > marks.groin.y
        && marks.groin.y > marks.knee.y
        && marks.knee.y > marks.floor;
    if !ordered {
        return None;
    }

    let middle = midline(marks);
    // Only the distance from the middle counts, so a click on either side fits.
    let beside = |point: Vec3| Vec3::new((point.x - middle).abs(), point.y, point.z);
    let (wrist, elbow, knee) = (beside(marks.wrist), beside(marks.elbow), beside(marks.knee));

    let template = |index: usize| Vec3::from_array(HUMANOID_BASE[index].position);
    // The torso is scaled between the groin and the chin, the lower leg between
    // the floor and the knee.
    let torso = (marks.chin.y - marks.groin.y) / (TEMPLATE_CHIN_Y - TEMPLATE_GROIN_Y);
    let torso_y = |template_y: f32| marks.groin.y + (template_y - TEMPLATE_GROIN_Y) * torso;
    let shin = (marks.knee.y - marks.floor) / template(11).y;
    let lower_y = |template_y: f32| marks.floor + template_y * shin;
    // Depth follows a line from the groin click to the chin click.
    let depth_slope = (marks.chin.z - marks.groin.z) / (marks.chin.y - marks.groin.y);
    let body_z = |y: f32| marks.groin.z + (y - marks.groin.y) * depth_slope;

    let centre = |index: usize| {
        let y = torso_y(template(index).y);
        Vec3::new(0.0, y, body_z(y))
    };
    // The shoulder and upper arm sit between the middle and the elbow, in the
    // same proportion as in the table.
    let arm = |index: usize| {
        let y = torso_y(template(index).y);
        let along = template(index).x / template(8).x;
        let z = body_z(y) + along * (elbow.z - body_z(y));
        Vec3::new(along * elbow.x, y, z)
    };
    let hip = {
        let y = torso_y(template(10).y);
        Vec3::new(knee.x, y, body_z(y))
    };
    // The foot and toe keep the table's offset from the knee in depth, which
    // keeps the way the knee bends.
    let ground = |index: usize| {
        Vec3::new(
            knee.x,
            lower_y(template(index).y),
            knee.z + (template(index).z - template(11).z) * shin,
        )
    };

    Some([
        centre(0),
        centre(1),
        centre(2),
        centre(3),
        centre(4),
        centre(5),
        arm(6),
        arm(7),
        elbow,
        wrist,
        hip,
        knee,
        ground(12),
        ground(13),
    ])
}

/// Adds the default human skeleton to a skeleton that has no bones yet, fitted
/// to the landmarks (see `fit_positions`). The right side is the left side
/// mirrored across the body's middle line. False, changing nothing, when the
/// skeleton already has bones or the landmarks make no sense.
pub fn add_fitted_humanoid(skeleton: &mut Skeleton, marks: &HumanLandmarks) -> bool {
    if !skeleton.bones.is_empty() {
        return false;
    }
    let Some(positions) = fit_positions(marks) else {
        return false;
    };
    add_template_at(skeleton, &HUMANOID_BASE, &positions);
    // The joints were placed and mirrored about x = 0. The hips is the only
    // root, so moving it moves the whole body to the real middle line.
    skeleton.bones[0].local_position.x += midline(marks);
    true
}

/// One joint of an extra part (a tier) that is added to a skeleton that has its
/// body already. It hangs below a joint found by role, not by its place in a
/// table, so a tier can be added to any body that has the joints it names.
pub struct TierJoint {
    pub name: &'static str,
    pub role: &'static str,
    /// The role of the joint it hangs below: one already in the skeleton, or one
    /// earlier in the same tier.
    pub parent_role: &'static str,
    /// Where it is in the table's own space, as for `TemplateJoint`.
    pub position: [f32; 3],
}

/// Face Basic: the jaw and the eyes. The positions are from Rigify's full human
/// metarig (see the top of this file), in Husk's axes. The jaw is where the
/// temple and the jaw line meet (the tail of `temple.L`, the head of `jaw.L`),
/// which Rigify's guide gives as the jaw pivot, halfway between the two sides.
/// Rigify's own `jaw` bone is a control at the chin and is not used. Only the
/// left eye is listed: the right one is made by mirroring.
pub const FACE_BASIC: [TierJoint; 2] = [
    TierJoint { name: "jaw", role: "jaw", parent_role: "head", position: [0.0, 1.8738, 0.0625] },
    // Rigify: eye.L, which is placed at the eye pivot.
    TierJoint { name: "eye.L", role: "leftEye", parent_role: "head", position: [0.0516, 1.8941, 0.1209] },
];

/// The first bone of the skeleton that has this role.
fn bone_with_role(skeleton: &Skeleton, role: &str) -> Option<usize> {
    skeleton
        .bones
        .iter()
        .position(|bone| bone.role.as_deref() == Some(role))
}

/// Adds the joints of `tier` to a skeleton that has a human body: the roles
/// "hips", "neck" and "head". The tier is sized from the distance between the
/// neck and the head (1.0 when it is as in the table) and placed from the head
/// joint. A joint whose role starts with "left" also gets a right copy, mirrored
/// across the body's middle line (the x of the hips) and named and given a role
/// with the side flipped. False, changing nothing, when the skeleton has no such
/// body, a joint of the tier has no parent to hang below, or a role of the tier
/// is already in the skeleton.
pub fn add_tier(skeleton: &mut Skeleton, tier: &[TierJoint]) -> bool {
    if tier
        .iter()
        .any(|joint| bone_with_role(skeleton, joint.role).is_some())
    {
        return false;
    }
    let (Some(head), Some(neck), Some(hips)) = (
        bone_with_role(skeleton, "head"),
        bone_with_role(skeleton, "neck"),
        bone_with_role(skeleton, "hips"),
    ) else {
        return false;
    };
    // Every joint needs a parent to hang below, before anything is added.
    let mut known: Vec<String> = skeleton
        .bones
        .iter()
        .filter_map(|bone| bone.role.clone())
        .collect();
    for joint in tier {
        if !known.iter().any(|role| role == joint.parent_role) {
            return false;
        }
        known.push(joint.role.to_string());
    }

    let world = skeleton.world_bind_matrices();
    let at = |index: usize| world[index].transform_point3(Vec3::ZERO);
    let template_head = Vec3::from_array(HUMANOID_BASE[5].position);
    let template_gap = (template_head - Vec3::from_array(HUMANOID_BASE[4].position)).length();
    let gap = (at(head) - at(neck)).length();
    if !(gap > 1e-6) {
        return false;
    }
    let scale = gap / template_gap;
    let anchor = at(head);
    let middle = at(hips).x;
    add_tier_in_frame(skeleton, tier, anchor, template_head, scale, middle)
}

/// Adds the joints of `tier`, placed from `anchor` (where the table's
/// `template_anchor` is) at `scale` times the table's size, and mirrors every
/// left-side joint across x = `middle`. The roles of the tier must be new and
/// every parent must exist: the callers check. Always true.
fn add_tier_in_frame(
    skeleton: &mut Skeleton,
    tier: &[TierJoint],
    anchor: Vec3,
    template_anchor: Vec3,
    scale: f32,
    middle: f32,
) -> bool {
    for joint in tier {
        let here = anchor + (Vec3::from_array(joint.position) - template_anchor) * scale;
        let Some(parent) = bone_with_role(skeleton, joint.parent_role) else {
            continue;
        };
        let local = skeleton.world_bind_matrices()[parent]
            .inverse()
            .transform_point3(here);
        let index = skeleton.add_bone(joint.name, Some(parent), local);
        skeleton.bones[index].role = Some(joint.role.to_string());
        if !joint.role.starts_with("left") {
            continue;
        }

        // The right side: the same joint across the middle line, below the
        // mirrored parent when the parent is on the left too.
        let mirrored_parent_role = if joint.parent_role.starts_with("left") {
            flip_side_name(joint.parent_role)
        } else {
            joint.parent_role.to_string()
        };
        let Some(mirrored_parent) = bone_with_role(skeleton, &mirrored_parent_role) else {
            continue;
        };
        let mirrored_here = Vec3::new(2.0 * middle - here.x, here.y, here.z);
        let mirrored_local = skeleton.world_bind_matrices()[mirrored_parent]
            .inverse()
            .transform_point3(mirrored_here);
        let mirrored = skeleton.add_bone(
            &flip_side_name(joint.name),
            Some(mirrored_parent),
            mirrored_local,
        );
        skeleton.bones[mirrored].role = Some(flip_side_name(joint.role));
    }
    true
}

/// Adds Face Basic (the jaw and both eyes) to a skeleton that has a human body.
/// False, changing nothing, as for `add_tier`.
pub fn add_face_basic(skeleton: &mut Skeleton) -> bool {
    add_tier(skeleton, &FACE_BASIC)
}

/// Where a person clicked on a head that has no body: the chin and the jaw hinge
/// (each the point inside the head, halfway between where the click's ray
/// enters and leaves it) and an eye (the point of the face the click touches,
/// which is in front of the eye's pivot). It does not matter which eye or which
/// side of the jaw. The head must be upright and face +Z.
#[derive(Clone, Copy, Debug)]
pub struct HeadLandmarks {
    pub chin: Vec3,
    pub eye: Vec3,
    pub hinge: Vec3,
}

/// The radius of an eye in the table: the length of Rigify's `eye.L` bone (head
/// y -0.1209, tail y -0.1451 in Blender), which its guide says matches the eye's
/// radius.
const TEMPLATE_EYE_RADIUS: f32 = 0.0242;

/// How many radii the surface of the face is in front of the eye's pivot (the
/// eyeball and the lid). This is Husk's own estimate; tune it here.
const EYE_SURFACE_IN_RADII: f32 = 1.25;

/// Adds a head with a face to a skeleton that has no bones, fitted to three
/// clicks: a `head` joint (the only root), the `jaw` on the hinge and both eyes.
/// The size comes from the height of the eye above the chin, compared with the
/// table's. The middle line is the chin's x. False, changing nothing, when the
/// skeleton already has bones, a number is not finite, or the eye and the hinge
/// are not above the chin.
pub fn add_head_face(skeleton: &mut Skeleton, marks: &HeadLandmarks) -> bool {
    if !skeleton.bones.is_empty() {
        return false;
    }
    if ![marks.chin, marks.eye, marks.hinge]
        .iter()
        .all(|point| point.is_finite())
    {
        return false;
    }
    let eye_above_chin = FACE_BASIC[1].position[1] - TEMPLATE_CHIN_Y;
    let height = marks.eye.y - marks.chin.y;
    if !(height > 1e-6) || !(marks.hinge.y > marks.chin.y) {
        return false;
    }
    let scale = height / eye_above_chin;
    let middle = marks.chin.x;

    // The jaw hinge is halfway between the two sides, on the middle line. The
    // head joint is below and behind it, as in the table.
    let head_template = Vec3::from_array(HUMANOID_BASE[5].position);
    let jaw_template = Vec3::from_array(FACE_BASIC[0].position);
    let jaw = Vec3::new(middle, marks.hinge.y, marks.hinge.z);
    let head = jaw - (jaw_template - head_template) * Vec3::new(0.0, scale, scale);

    // The eye's pivot is behind the surface the click touched.
    let side = (marks.eye.x - middle).abs();
    let sink = TEMPLATE_EYE_RADIUS * EYE_SURFACE_IN_RADII * scale;
    let eye_left = Vec3::new(middle + side, marks.eye.y, marks.eye.z - sink);
    let eye_right = Vec3::new(middle - side, marks.eye.y, marks.eye.z - sink);

    let head_index = skeleton.add_bone("head", None, head);
    skeleton.bones[head_index].role = Some(String::from("head"));
    for (name, role, position) in [
        ("jaw", "jaw", jaw),
        ("eye.L", "leftEye", eye_left),
        ("eye.R", "rightEye", eye_right),
    ] {
        let index = skeleton.add_bone(name, Some(head_index), position - head);
        skeleton.bones[index].role = Some(role.to_string());
    }
    true
}

/// Face Full: the lips, brows, lids, cheeks and nose, a curated part of Rigify's
/// face (about 90 bones there). Each joint is at the head of the Rigify bone
/// named in its comment, in Husk's axes. The lower face hangs from the jaw, the
/// rest from the head. Roles VRM does not define are Husk's own names. The left
/// side is listed and the right is made by mirroring. The tongue is not here: its
/// chain in Rigify runs from the front of the mouth to the back, and where it
/// roots needs checking first.
pub const FACE_FULL: [TierJoint; 17] = [
    // nose.002
    TierJoint { name: "nose_tip", role: "noseTip", parent_role: "head", position: [0.0, 1.8450, 0.1965] },
    // lip.T.L
    TierJoint { name: "lip_upper", role: "upperLipCenter", parent_role: "head", position: [0.0, 1.8140, 0.1710] },
    // lip.B.L
    TierJoint { name: "lip_lower", role: "lowerLipCenter", parent_role: "jaw", position: [0.0, 1.7978, 0.1667] },
    // chin
    TierJoint { name: "chin", role: "chin", parent_role: "jaw", position: [0.0, 1.7392, 0.1519] },
    // teeth.T
    TierJoint { name: "teeth_upper", role: "upperTeeth", parent_role: "head", position: [0.0, 1.8214, 0.1568] },
    // teeth.B
    TierJoint { name: "teeth_lower", role: "lowerTeeth", parent_role: "jaw", position: [0.0, 1.7892, 0.1500] },
    // cheek.B.L, the corner of the mouth
    TierJoint { name: "lip_corner.L", role: "leftLipCorner", parent_role: "jaw", position: [0.0352, 1.8074, 0.1494] },
    // lip.T.L.001
    TierJoint { name: "lip_upper.L", role: "leftUpperLip", parent_role: "head", position: [0.0195, 1.8146, 0.1656] },
    // lip.B.L.001
    TierJoint { name: "lip_lower.L", role: "leftLowerLip", parent_role: "jaw", position: [0.0185, 1.8028, 0.1585] },
    // brow.B.L, the outer end
    TierJoint { name: "brow_outer.L", role: "leftBrowOuter", parent_role: "head", position: [0.0791, 1.9020, 0.1237] },
    // brow.B.L.002
    TierJoint { name: "brow_mid.L", role: "leftBrowMid", parent_role: "head", position: [0.0577, 1.9093, 0.1427] },
    // brow.B.L.003, toward the nose
    TierJoint { name: "brow_inner.L", role: "leftBrowInner", parent_role: "head", position: [0.0388, 1.9069, 0.1418] },
    // lid.T.L.002
    TierJoint { name: "lid_upper.L", role: "leftUpperLid", parent_role: "head", position: [0.0550, 1.9022, 0.1436] },
    // lid.B.L.002
    TierJoint { name: "lid_lower.L", role: "leftLowerLid", parent_role: "head", position: [0.0553, 1.8833, 0.1418] },
    // cheek.T.L.001
    TierJoint { name: "cheek.L", role: "leftCheek", parent_role: "head", position: [0.0565, 1.8517, 0.1430] },
    // cheek.B.L.001
    TierJoint { name: "cheek_lower.L", role: "leftLowerCheek", parent_role: "jaw", position: [0.0736, 1.8243, 0.1216] },
    // nose.L.001
    TierJoint { name: "nostril.L", role: "leftNostril", parent_role: "head", position: [0.0176, 1.8429, 0.1627] },
];

/// Adds a tier that belongs to the face to a skeleton that has the jaw and the
/// eyes of Face Basic: the roles "jaw" and "leftEye". It is sized from the
/// distance between them and placed from the jaw, so it works on a head that has
/// no body too, and the middle line is the jaw's x. False, changing nothing, when
/// the skeleton has no such jaw and eye, a joint has no parent to hang below, or
/// a role of the tier is already in the skeleton.
pub fn add_face_tier(skeleton: &mut Skeleton, tier: &[TierJoint]) -> bool {
    if tier
        .iter()
        .any(|joint| bone_with_role(skeleton, joint.role).is_some())
    {
        return false;
    }
    let (Some(jaw), Some(eye)) = (
        bone_with_role(skeleton, "jaw"),
        bone_with_role(skeleton, "leftEye"),
    ) else {
        return false;
    };
    let mut known: Vec<String> = skeleton
        .bones
        .iter()
        .filter_map(|bone| bone.role.clone())
        .collect();
    for joint in tier {
        if !known.iter().any(|role| role == joint.parent_role) {
            return false;
        }
        known.push(joint.role.to_string());
    }
    let jaw_template = Vec3::from_array(FACE_BASIC[0].position);
    let template_gap = (Vec3::from_array(FACE_BASIC[1].position) - jaw_template).length();
    let world = skeleton.world_bind_matrices();
    let jaw_at = world[jaw].transform_point3(Vec3::ZERO);
    let gap = (world[eye].transform_point3(Vec3::ZERO) - jaw_at).length();
    if !(gap > 1e-6) {
        return false;
    }
    add_tier_in_frame(skeleton, tier, jaw_at, jaw_template, gap / template_gap, jaw_at.x)
}

/// Adds Face Full (the lips, brows, lids, cheeks and nose) to a skeleton that
/// has Face Basic. False, changing nothing, as for `add_face_tier`.
pub fn add_face_full(skeleton: &mut Skeleton) -> bool {
    add_face_tier(skeleton, &FACE_FULL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::bone_edit::flip_side_name;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-4
    }

    fn human() -> Skeleton {
        let mut skeleton = Skeleton::default();
        assert!(add_default_humanoid(&mut skeleton, 1.0));
        skeleton
    }

    fn index_of(skeleton: &Skeleton, name: &str) -> usize {
        skeleton
            .bones
            .iter()
            .position(|bone| bone.name == name)
            .expect(name)
    }

    /// Where the joint with this name is in space, at rest.
    fn at(skeleton: &Skeleton, name: &str) -> Vec3 {
        skeleton.world_bind_matrices()[index_of(skeleton, name)].transform_point3(Vec3::ZERO)
    }

    #[test]
    fn the_default_human_has_22_joints_each_with_its_own_name_and_role() {
        let skeleton = human();
        assert_eq!(skeleton.bones.len(), 22);

        let mut names: Vec<&str> = skeleton.bones.iter().map(|bone| bone.name.as_str()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 22);

        let mut roles: Vec<&str> = skeleton
            .bones
            .iter()
            .map(|bone| bone.role.as_deref().expect("every joint has a role"))
            .collect();
        roles.sort();
        roles.dedup();
        assert_eq!(roles.len(), 22);

        // Parents come before children, and the hips is the only root.
        for (index, bone) in skeleton.bones.iter().enumerate() {
            match bone.parent {
                Some(parent) => assert!(parent < index, "{}", bone.name),
                None => assert_eq!(bone.role.as_deref(), Some("hips")),
            }
        }
    }

    #[test]
    fn every_right_joint_is_its_left_joint_mirrored_with_the_side_flipped_in_name_and_role() {
        let skeleton = human();
        let mut pairs = 0;
        for left in skeleton.bones.iter().filter(|bone| bone.name.ends_with(".L")) {
            let right_name = flip_side_name(&left.name);
            let right = &skeleton.bones[index_of(&skeleton, &right_name)];

            let left_role = left.role.as_deref().expect("a role");
            assert!(left_role.starts_with("left"), "{left_role}");
            assert_eq!(
                right.role.as_deref(),
                Some(flip_side_name(left_role).as_str())
            );
            assert!(right.role.as_deref().unwrap().starts_with("right"));

            let l = at(&skeleton, &left.name);
            let r = at(&skeleton, &right_name);
            assert!(close(r, Vec3::new(-l.x, l.y, l.z)), "{}", left.name);
            pairs += 1;
        }
        assert_eq!(pairs, 8);
    }

    #[test]
    fn the_body_matches_blenders_human_metarig_in_husks_axes() {
        let skeleton = human();
        // Blender's hand.L head is (0.6594, 0.0492, 1.3061), which is
        // (0.6594, 1.3061, -0.0492) in Husk's axes, and its head joint
        // (spine.006) is (0, -0.0247, 1.7813), which is (0, 1.7813, 0.0247).
        assert!(close(at(&skeleton, "hand.L"), Vec3::new(0.6594, 1.3061, -0.0492)));
        assert!(close(at(&skeleton, "head"), Vec3::new(0.0, 1.7813, 0.0247)));
        // Left is +X, the toes point to +Z, the feet are on the ground and the
        // head is above the neck.
        assert!(at(&skeleton, "hand.L").x > 0.0);
        assert!(at(&skeleton, "hand.R").x < 0.0);
        assert!(at(&skeleton, "toe.L").z > at(&skeleton, "foot.L").z);
        assert!(at(&skeleton, "toe.L").y < 0.05);
        assert!(at(&skeleton, "head").y > at(&skeleton, "neck").y);
    }

    #[test]
    fn the_size_scales_the_whole_body() {
        let mut skeleton = Skeleton::default();
        assert!(add_default_humanoid(&mut skeleton, 2.0));
        assert!(close(
            at(&skeleton, "hips"),
            Vec3::new(0.0, 2.0 * 1.0099, 2.0 * -0.0552)
        ));
        assert!(close(
            at(&skeleton, "hand.L"),
            Vec3::new(2.0 * 0.6594, 2.0 * 1.3061, 2.0 * -0.0492)
        ));
        assert!(close(
            at(&skeleton, "hand.R"),
            Vec3::new(-2.0 * 0.6594, 2.0 * 1.3061, 2.0 * -0.0492)
        ));
    }

    #[test]
    fn a_skeleton_that_already_has_bones_or_a_bad_size_is_left_alone() {
        let mut skeleton = Skeleton::default();
        skeleton.add_bone("root", None, Vec3::ZERO);
        assert!(!add_default_humanoid(&mut skeleton, 1.0));
        assert_eq!(skeleton.bones.len(), 1);

        let mut empty = Skeleton::default();
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(!add_default_humanoid(&mut empty, bad));
        }
        assert!(empty.bones.is_empty());
    }

    #[test]
    fn the_fitted_human_lands_exactly_on_the_clicked_wrist_elbow_and_knee_on_both_sides() {
        let marks = block_man();
        let skeleton = fitted(&marks);
        assert_eq!(skeleton.bones.len(), 22);
        let flip = |p: Vec3| Vec3::new(-p.x, p.y, p.z);
        assert!(close(at(&skeleton, "hand.L"), marks.wrist));
        assert!(close(at(&skeleton, "forearm.L"), marks.elbow));
        assert!(close(at(&skeleton, "shin.L"), marks.knee));
        assert!(close(at(&skeleton, "hand.R"), flip(marks.wrist)));
        assert!(close(at(&skeleton, "forearm.R"), flip(marks.elbow)));
        assert!(close(at(&skeleton, "shin.R"), flip(marks.knee)));
    }

    #[test]
    fn the_fitted_body_is_in_order_stands_on_the_floor_and_has_its_middle_on_the_middle_line() {
        let marks = block_man();
        let skeleton = fitted(&marks);
        let y = |name: &str| at(&skeleton, name).y;
        // From the hips up to the head, and from the thigh down to the toe.
        assert!(y("hips") > marks.groin.y && y("hips") < marks.chin.y);
        assert!(y("head") > marks.chin.y);
        assert!(y("head") > y("neck"));
        assert!(y("neck") > y("upper_chest"));
        assert!(y("upper_chest") > y("chest"));
        assert!(y("chest") > y("spine"));
        assert!(y("spine") > y("hips"));
        assert!(y("thigh.L") > y("shin.L"));
        assert!(y("shin.L") > y("foot.L"));
        assert!(y("foot.L") > y("toe.L"));
        assert!(y("toe.L") > marks.floor);
        // The toes point forward, as in the table.
        assert!(at(&skeleton, "toe.L").z > at(&skeleton, "foot.L").z);
        for name in ["hips", "spine", "chest", "upper_chest", "neck", "head"] {
            assert!(at(&skeleton, name).x.abs() < 1e-5, "{name}");
        }
    }

    #[test]
    fn a_character_that_is_off_centre_gets_a_skeleton_on_its_own_middle() {
        let mut marks = block_man();
        for point in [
            &mut marks.chin,
            &mut marks.groin,
            &mut marks.wrist,
            &mut marks.elbow,
            &mut marks.knee,
        ] {
            point.x += 5.0;
        }
        let skeleton = fitted(&marks);
        assert!(close(at(&skeleton, "hips"), Vec3::new(5.0, at(&skeleton, "hips").y, at(&skeleton, "hips").z)));
        assert!(close(at(&skeleton, "head"), Vec3::new(5.0, at(&skeleton, "head").y, at(&skeleton, "head").z)));
        assert!(close(at(&skeleton, "hand.L"), marks.wrist));
        // The right hand is the left one mirrored across x = 5.
        let right = at(&skeleton, "hand.R");
        assert!(close(right, Vec3::new(10.0 - marks.wrist.x, marks.wrist.y, marks.wrist.z)));
    }

    #[test]
    fn clicks_on_the_right_side_fit_the_same_as_clicks_on_the_left() {
        let left = block_man();
        let mut right = block_man();
        for point in [&mut right.wrist, &mut right.elbow, &mut right.knee] {
            point.x = -point.x;
        }
        let a = fitted(&left);
        let b = fitted(&right);
        assert_eq!(a.bones.len(), b.bones.len());
        for bone in &a.bones {
            assert!(close(at(&a, &bone.name), at(&b, &bone.name)), "{}", bone.name);
        }
    }

    #[test]
    fn landmarks_that_make_no_sense_leave_the_skeleton_alone() {
        let mut skeleton = Skeleton::default();
        let mut upside_down = block_man();
        upside_down.chin.y = 0.5;
        let mut sunk = block_man();
        sunk.floor = 0.6;
        let mut not_a_number = block_man();
        not_a_number.wrist.x = f32::NAN;
        for bad in [upside_down, sunk, not_a_number] {
            assert!(!add_fitted_humanoid(&mut skeleton, &bad));
        }
        assert!(skeleton.bones.is_empty());

        // A skeleton that already has bones gets nothing more.
        let mut busy = human();
        assert!(!add_fitted_humanoid(&mut busy, &block_man()));
        assert_eq!(busy.bones.len(), 22);
    }

    /// A character 1.6 tall: the clicks a person would make on a standing body
    /// with its arms out and down.
    fn block_man() -> HumanLandmarks {
        HumanLandmarks {
            chin: Vec3::new(0.0, 1.5, 0.02),
            groin: Vec3::new(0.0, 0.85, 0.0),
            wrist: Vec3::new(0.8, 1.2, 0.0),
            elbow: Vec3::new(0.5, 1.3, -0.04),
            knee: Vec3::new(0.12, 0.45, 0.03),
            floor: 0.0,
        }
    }

    fn fitted(marks: &HumanLandmarks) -> Skeleton {
        let mut skeleton = Skeleton::default();
        assert!(add_fitted_humanoid(&mut skeleton, marks));
        skeleton
    }

    #[test]
    fn face_basic_puts_the_jaw_and_both_eyes_under_the_head_as_in_the_table() {
        let mut skeleton = human();
        assert!(add_face_basic(&mut skeleton));
        assert_eq!(skeleton.bones.len(), 25);
        let head = index_of(&skeleton, "head");
        for name in ["jaw", "eye.L", "eye.R"] {
            assert_eq!(
                skeleton.bones[index_of(&skeleton, name)].parent,
                Some(head),
                "{name}"
            );
        }
        let role = |name: &str| skeleton.bones[index_of(&skeleton, name)].role.clone();
        assert_eq!(role("jaw").as_deref(), Some("jaw"));
        assert_eq!(role("eye.L").as_deref(), Some("leftEye"));
        assert_eq!(role("eye.R").as_deref(), Some("rightEye"));
        // The default human is as in the table, so the face is too.
        assert!(close(at(&skeleton, "jaw"), Vec3::new(0.0, 1.8738, 0.0625)));
        assert!(close(at(&skeleton, "eye.L"), Vec3::new(0.0516, 1.8941, 0.1209)));
        assert!(close(at(&skeleton, "eye.R"), Vec3::new(-0.0516, 1.8941, 0.1209)));
    }

    #[test]
    fn the_face_follows_the_size_and_the_middle_of_a_fitted_body() {
        let mut marks = block_man();
        for point in [
            &mut marks.chin,
            &mut marks.groin,
            &mut marks.wrist,
            &mut marks.elbow,
            &mut marks.knee,
        ] {
            point.x += 5.0;
        }
        let mut skeleton = fitted(&marks);
        assert!(add_face_basic(&mut skeleton));
        let head = at(&skeleton, "head");
        let neck = at(&skeleton, "neck");
        let left = at(&skeleton, "eye.L");
        let right = at(&skeleton, "eye.R");
        // The eyes are mirrored across the body's middle line, x = 5.
        assert!((left.x + right.x - 10.0).abs() < 1e-4);
        assert!(left.x > 5.0);
        assert!((left.y - right.y).abs() < 1e-5 && (left.z - right.z).abs() < 1e-5);
        assert!((at(&skeleton, "jaw").x - 5.0).abs() < 1e-4);
        // The face is as much bigger than the table's as the neck-to-head gap is.
        let template_gap = (Vec3::from_array(HUMANOID_BASE[5].position)
            - Vec3::from_array(HUMANOID_BASE[4].position))
        .length();
        let scale = (head - neck).length() / template_gap;
        assert!(((left.y - head.y) - 0.1128 * scale).abs() < 1e-4);
        assert!(at(&skeleton, "jaw").y > head.y);
    }

    #[test]
    fn face_basic_needs_a_body_with_a_head_and_is_added_only_once() {
        let mut empty = Skeleton::default();
        assert!(!add_face_basic(&mut empty));

        let mut skeleton = human();
        assert!(add_face_basic(&mut skeleton));
        assert!(!add_face_basic(&mut skeleton));
        assert_eq!(skeleton.bones.len(), 25);

        // A body whose head was deleted has nowhere to hang the face.
        let mut headless = human();
        let head = index_of(&headless, "head");
        crate::rig::bone_edit::remove_bone(&mut headless, head);
        assert!(!add_face_basic(&mut headless));
        assert_eq!(headless.bones.len(), 21);
    }

    #[test]
    fn a_head_gets_a_head_joint_a_jaw_and_both_eyes_with_the_eyes_behind_the_clicked_surface() {
        let marks = bust();
        let skeleton = faced(&marks);
        assert_eq!(skeleton.bones.len(), 4);
        let head = index_of(&skeleton, "head");
        assert_eq!(skeleton.bones[head].parent, None);
        assert_eq!(skeleton.bones[head].role.as_deref(), Some("head"));
        for name in ["jaw", "eye.L", "eye.R"] {
            assert_eq!(
                skeleton.bones[index_of(&skeleton, name)].parent,
                Some(head),
                "{name}"
            );
        }
        let role = |name: &str| skeleton.bones[index_of(&skeleton, name)].role.clone();
        assert_eq!(role("jaw").as_deref(), Some("jaw"));
        assert_eq!(role("eye.L").as_deref(), Some("leftEye"));
        assert_eq!(role("eye.R").as_deref(), Some("rightEye"));

        // The jaw is on the middle line at the hinge's height and depth.
        assert!(close(
            at(&skeleton, "jaw"),
            Vec3::new(0.0, marks.hinge.y, marks.hinge.z)
        ));
        // The eyes are at the clicked height and side, pushed in from the surface.
        let scale = (marks.eye.y - marks.chin.y) / (FACE_BASIC[1].position[1] - TEMPLATE_CHIN_Y);
        let sink = TEMPLATE_EYE_RADIUS * EYE_SURFACE_IN_RADII * scale;
        assert!(close(
            at(&skeleton, "eye.L"),
            Vec3::new(marks.eye.x, marks.eye.y, marks.eye.z - sink)
        ));
        assert!(close(
            at(&skeleton, "eye.R"),
            Vec3::new(-marks.eye.x, marks.eye.y, marks.eye.z - sink)
        ));
        // The head joint is below and behind the jaw, as in the table.
        let head_at = at(&skeleton, "head");
        assert!(head_at.y < at(&skeleton, "jaw").y);
        assert!(head_at.z < at(&skeleton, "jaw").z);
    }

    #[test]
    fn clicks_on_the_right_side_of_a_head_fit_the_same_as_clicks_on_the_left() {
        let left = bust();
        let mut right = bust();
        right.eye.x = -right.eye.x;
        right.hinge.x = -right.hinge.x;
        let a = faced(&left);
        let b = faced(&right);
        for bone in &a.bones {
            assert!(close(at(&a, &bone.name), at(&b, &bone.name)), "{}", bone.name);
        }
    }

    #[test]
    fn a_head_that_is_off_centre_gets_its_face_on_its_own_middle_line() {
        let mut marks = bust();
        marks.chin.x += 5.0;
        marks.eye.x += 5.0;
        marks.hinge.x += 5.0;
        let skeleton = faced(&marks);
        assert!((at(&skeleton, "head").x - 5.0).abs() < 1e-4);
        assert!((at(&skeleton, "jaw").x - 5.0).abs() < 1e-4);
        assert!((at(&skeleton, "eye.L").x - marks.eye.x).abs() < 1e-4);
        // The right eye is the left one mirrored across x = 5.
        assert!((at(&skeleton, "eye.R").x - (10.0 - marks.eye.x)).abs() < 1e-4);
    }

    #[test]
    fn clicks_that_make_no_sense_leave_the_skeleton_alone() {
        let mut skeleton = Skeleton::default();
        let mut eye_below_the_chin = bust();
        eye_below_the_chin.eye.y = 1.4;
        let mut hinge_below_the_chin = bust();
        hinge_below_the_chin.hinge.y = 1.4;
        let mut not_a_number = bust();
        not_a_number.eye.z = f32::NAN;
        for bad in [eye_below_the_chin, hinge_below_the_chin, not_a_number] {
            assert!(!add_head_face(&mut skeleton, &bad));
        }
        assert!(skeleton.bones.is_empty());

        // A skeleton that already has bones gets nothing more.
        let mut busy = human();
        assert!(!add_head_face(&mut busy, &bust()));
        assert_eq!(busy.bones.len(), 22);
    }

    /// The three clicks on a head 0.25 tall: the chin, an eye and the jaw hinge.
    fn bust() -> HeadLandmarks {
        HeadLandmarks {
            chin: Vec3::new(0.0, 1.55, 0.05),
            eye: Vec3::new(0.035, 1.66, 0.11),
            hinge: Vec3::new(0.08, 1.645, 0.02),
        }
    }

    fn faced(marks: &HeadLandmarks) -> Skeleton {
        let mut skeleton = Skeleton::default();
        assert!(add_head_face(&mut skeleton, marks));
        skeleton
    }

    #[test]
fn face_full_hangs_the_lower_face_from_the_jaw_and_the_rest_from_the_head_as_in_the_table() {
        let mut skeleton = human();
        assert!(add_face_basic(&mut skeleton));
        assert!(add_face_full(&mut skeleton));
        assert_eq!(skeleton.bones.len(), 25 + 28);

        let parent_name = |name: &str| {
            skeleton.bones[index_of(&skeleton, name)]
                .parent
                .map(|parent| skeleton.bones[parent].name.clone())
        };
        assert_eq!(parent_name("lip_lower").as_deref(), Some("jaw"));
        assert_eq!(parent_name("lip_corner.R").as_deref(), Some("jaw"));
        assert_eq!(parent_name("cheek_lower.R").as_deref(), Some("jaw"));
        assert_eq!(parent_name("brow_mid.L").as_deref(), Some("head"));
        assert_eq!(parent_name("lid_upper.R").as_deref(), Some("head"));
        assert_eq!(parent_name("nose_tip").as_deref(), Some("head"));

        // The default human is as in the table, so the face is too.
        assert!(close(at(&skeleton, "lip_corner.L"), Vec3::new(0.0352, 1.8074, 0.1494)));
        assert!(close(at(&skeleton, "lip_corner.R"), Vec3::new(-0.0352, 1.8074, 0.1494)));
        assert!(close(at(&skeleton, "nose_tip"), Vec3::new(0.0, 1.8450, 0.1965)));

        let role = |name: &str| skeleton.bones[index_of(&skeleton, name)].role.clone();
        assert_eq!(role("brow_outer.L").as_deref(), Some("leftBrowOuter"));
        assert_eq!(role("brow_outer.R").as_deref(), Some("rightBrowOuter"));
        // Every left joint has its right one.
        let count = |prefix: &str| {
            skeleton
                .bones
                .iter()
                .filter(|bone| bone.role.as_deref().is_some_and(|r| r.starts_with(prefix)))
                .count()
        };
        assert_eq!(count("left"), 8 + 1 + 11);
        assert_eq!(count("left"), count("right"));
    }

    #[test]
    fn face_full_works_on_a_head_with_no_body_and_keeps_its_middle_line() {
        let mut marks = bust();
        marks.chin.x += 5.0;
        marks.eye.x += 5.0;
        marks.hinge.x += 5.0;
        let mut skeleton = faced(&marks);
        assert!(add_face_full(&mut skeleton));
        assert_eq!(skeleton.bones.len(), 4 + 28);

        let eye = at(&skeleton, "eye.L");
        // The mouth is below the eyes and the brows above them.
        assert!(at(&skeleton, "lip_corner.L").y < eye.y);
        assert!(at(&skeleton, "brow_outer.L").y > eye.y);
        assert!(at(&skeleton, "lid_upper.L").y > at(&skeleton, "lid_lower.L").y);
        // The right side is the left mirrored across x = 5.
        for (left, right) in [
            ("lip_corner.L", "lip_corner.R"),
            ("brow_mid.L", "brow_mid.R"),
            ("nostril.L", "nostril.R"),
        ] {
            assert!((at(&skeleton, left).x + at(&skeleton, right).x - 10.0).abs() < 1e-4);
            assert!((at(&skeleton, left).y - at(&skeleton, right).y).abs() < 1e-5);
        }
        assert!((at(&skeleton, "nose_tip").x - 5.0).abs() < 1e-4);
    }

    #[test]
    fn face_full_needs_the_jaw_and_the_eyes_and_is_added_only_once() {
        // A body with no face yet has no jaw or eyes to place it from.
        let mut body = human();
        assert!(!add_face_full(&mut body));
        assert_eq!(body.bones.len(), 22);
        assert!(add_face_basic(&mut body));
        assert!(add_face_full(&mut body));
        assert!(!add_face_full(&mut body));
        assert_eq!(body.bones.len(), 53);

        // A head whose jaw was deleted has nothing to hang the lower face from.
        let mut skeleton = faced(&bust());
        let jaw = index_of(&skeleton, "jaw");
        crate::rig::bone_edit::remove_bone(&mut skeleton, jaw);
        assert!(!add_face_full(&mut skeleton));
        assert_eq!(skeleton.bones.len(), 3);
    }

    #[test]
    fn face_full_follows_the_size_and_the_middle_of_a_fitted_body() {
        let mut marks = block_man();
        for point in [
            &mut marks.chin,
            &mut marks.groin,
            &mut marks.wrist,
            &mut marks.elbow,
            &mut marks.knee,
        ] {
            point.x += 5.0;
        }
        let mut skeleton = fitted(&marks);
        assert!(add_face_basic(&mut skeleton));
        assert!(add_face_full(&mut skeleton));
        let jaw = at(&skeleton, "jaw");
        let template_gap = (Vec3::from_array(FACE_BASIC[1].position)
            - Vec3::from_array(FACE_BASIC[0].position))
        .length();
        let scale = (at(&skeleton, "eye.L") - jaw).length() / template_gap;
        let corner = at(&skeleton, "lip_corner.L");
        assert!(((corner.y - jaw.y) - (1.8074 - 1.8738) * scale).abs() < 1e-4);
        assert!(corner.x > 5.0);
        assert!((corner.x + at(&skeleton, "lip_corner.R").x - 10.0).abs() < 1e-4);
    }

    #[test]
    fn the_table_lists_parents_before_children() {
    for (index, joint) in HUMANOID_BASE.iter().enumerate() {
            if let Some(parent) = joint.parent {
                assert!(parent < index, "{}", joint.name);
            }
        }
    }
}