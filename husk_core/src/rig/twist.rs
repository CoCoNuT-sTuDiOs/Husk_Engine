//! Twist joints: helper joints that carry a share of another joint's twist, so
//! that skin twisted at one end of a limb (at the wrist) turns gradually along
//! the limb instead of pinching into a "candy wrapper".
//!
//! This follows the usual Blender method: twist bones that hang from the
//! forearm, each with a Copy Rotation constraint on the hand and a growing
//! influence. Husk takes the twist as the swing-twist part of the hand's
//! rotation about the forearm's axis. Blender's Copy Rotation constraint was not
//! read for this, so how the two compare for a hand that is bent as well as
//! twisted is not checked; for a hand that only twists about the forearm they
//! cannot differ.
//!
//! A rule belongs to the twist joint and names the joint it follows by its role,
//! so it survives deleting and renumbering bones. The axis is the way the
//! followed joint lies from the joint they both hang from, which assumes the
//! joints are at rest with no turn of their own (as the templates are).

use glam::{Quat, Vec3};

use crate::rig::skinning::VertexWeights;
use crate::rig::Skeleton;

/// A rule that makes a joint turn by a share of the twist of another joint.
#[derive(Debug, Clone, PartialEq)]
pub struct Twist {
    /// The role of the joint whose twist is followed (the hand, for a twist
    /// joint on the forearm). It must hang from the same joint as this one.
    pub source_role: String,
    /// How much of that twist this joint takes: 0 to 1 along the limb, so a
    /// joint a third of the way along takes a third of it.
    pub share: f32,
}

/// The first joint of the skeleton that has this role.
fn joint_with_role(skeleton: &Skeleton, role: &str) -> Option<usize> {
    skeleton
        .bones
        .iter()
        .position(|bone| bone.role.as_deref() == Some(role))
}

/// How far `rotation` turns about `axis` (a unit vector), in radians from -pi to
/// pi, once whatever swing it also has is taken away: the swing-twist split.
pub fn twist_angle(rotation: Quat, axis: Vec3) -> f32 {
    // A rotation and its negative are the same turn; w >= 0 picks the short way.
    let rotation = if rotation.w < 0.0 { -rotation } else { rotation };
    let along = Vec3::new(rotation.x, rotation.y, rotation.z).dot(axis);
    2.0 * along.atan2(rotation.w)
}

/// The rotation joint `index` has in a pose whose joint rotations are
/// `rotations`: its own, unless it has a twist rule that can be followed. Then it
/// is a turn about the limb's axis by its share of the twist of the joint it
/// follows. A rule is not followed (the joint keeps its own rotation) when the
/// followed joint does not exist, does not hang from the same joint, or sits on
/// the joint they hang from.
pub fn effective_rotation(skeleton: &Skeleton, rotations: &[Quat], index: usize) -> Quat {
    let own = rotations.get(index).copied().unwrap_or(Quat::IDENTITY);
    let Some(rule) = skeleton
        .bones
        .get(index)
        .and_then(|bone| bone.twist.as_ref())
    else {
        return own;
    };
    let Some(source) = joint_with_role(skeleton, &rule.source_role) else {
        return own;
    };
    let parent = skeleton.bones[index].parent;
    if parent.is_none() || skeleton.bones[source].parent != parent || source == index {
        return own;
    }
    let axis = skeleton.bones[source].local_position.normalize_or_zero();
    if axis == Vec3::ZERO {
        return own;
    }
    let followed = rotations.get(source).copied().unwrap_or(Quat::IDENTITY);
    // The followed joint is drawn inside its own limit, so its twist is read from there.
    let followed = match &skeleton.bones[source].limit {
        Some(limit) => limit.clamp(followed),
        None => followed,
    };
    Quat::from_axis_angle(axis, rule.share * twist_angle(followed, axis))
}

/// `rotation` with its twist about `axis` (a unit vector) replaced by `angle`
/// radians, keeping whatever swing it also has: a bent wrist stays bent when it
/// is rolled.
pub fn with_roll(rotation: Quat, axis: Vec3, angle: f32) -> Quat {
    // A rotation is a swing followed by a twist about the axis.
    let twist = Quat::from_axis_angle(axis, twist_angle(rotation, axis));
    let swing = rotation * twist.inverse();
    (swing * Quat::from_axis_angle(axis, angle)).normalize()
}

/// Adds `amount` of weight on joint `bone` to a vertex: onto the slot it has, or
/// a free slot, or in place of the weakest slot when that is weaker.
fn add_weight(vertex: &mut VertexWeights, bone: u32, amount: f32) {
    if !(amount > 0.0) {
        return;
    }
    for slot in 0..4 {
        if vertex.weights[slot] > 0.0 && vertex.joint_indices[slot] == bone {
            vertex.weights[slot] += amount;
            return;
        }
    }
    if let Some(slot) = (0..4).find(|&slot| vertex.weights[slot] <= 0.0) {
        vertex.joint_indices[slot] = bone;
        vertex.weights[slot] = amount;
        return;
    }
    let weakest = (0..4)
        .min_by(|&a, &b| {
            vertex.weights[a]
                .partial_cmp(&vertex.weights[b])
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(0);
    if vertex.weights[weakest] < amount {
        vertex.joint_indices[weakest] = bone;
        vertex.weights[weakest] = amount;
    }
}

/// Spreads the skin weight of every joint that has twist joints along the limb:
/// the weight a vertex has on the joint (the forearm) goes to the joint itself,
/// its twist joints and the joint they follow (the hand), by how far along the
/// line from the joint to the followed one the vertex is. At a stop all of it
/// goes to that stop's joint, and between two stops it is shared in proportion to
/// the distance to each. What a vertex has on other joints is left alone, and the
/// weights of a vertex are made to add up to 1 again. A group whose twist joints
/// do not all sit strictly between 0 and 1 is skipped.
pub fn distribute_twist_weights(
    weights: &mut [VertexWeights],
    skeleton: &Skeleton,
    world: &[glam::Mat4],
    positions: &[[f32; 3]],
) {
    for parent in 0..skeleton.bones.len() {
        let helpers: Vec<usize> = (0..skeleton.bones.len())
            .filter(|&index| {
                skeleton.bones[index].parent == Some(parent)
                    && skeleton.bones[index].twist.is_some()
            })
            .collect();
        let Some(rule) = helpers
            .first()
            .and_then(|&first| skeleton.bones[first].twist.as_ref())
        else {
            continue;
        };
        let Some(source) = joint_with_role(skeleton, &rule.source_role) else {
            continue;
        };
        if skeleton.bones[source].parent != Some(parent) || world.len() <= source.max(parent) {
            continue;
        }

        // The stops along the limb: the joint at 0, each twist joint at its
        // share, the followed joint at 1.
        let mut stops: Vec<(f32, usize)> = vec![(0.0, parent), (1.0, source)];
        let mut usable = true;
        for &helper in &helpers {
            let share = skeleton.bones[helper]
                .twist
                .as_ref()
                .map_or(0.0, |rule| rule.share);
            if !(share > 0.0 && share < 1.0) {
                usable = false;
            }
            stops.push((share, helper));
        }
        if !usable {
            continue;
        }
        stops.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

        let head = world[parent].transform_point3(Vec3::ZERO);
        let along = world[source].transform_point3(Vec3::ZERO) - head;
        let length_squared = along.length_squared();
        if length_squared < 1e-12 {
            continue;
        }

        for (vertex, position) in weights.iter_mut().zip(positions.iter()) {
            let mut on_parent = 0.0f32;
            for slot in 0..4 {
                if vertex.weights[slot] > 0.0 && vertex.joint_indices[slot] == parent as u32 {
                    on_parent += vertex.weights[slot];
                    vertex.weights[slot] = 0.0;
                }
            }
            if on_parent <= 0.0 {
                continue;
            }
            let s = ((Vec3::from(*position) - head).dot(along) / length_squared).clamp(0.0, 1.0);
            let at = stops
                .windows(2)
                .position(|pair| s <= pair[1].0)
                .unwrap_or(stops.len() - 2);
            let (before, bone_before) = stops[at];
            let (after, bone_after) = stops[at + 1];
            let fraction = if after > before {
                ((s - before) / (after - before)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            add_weight(vertex, bone_before as u32, on_parent * (1.0 - fraction));
            add_weight(vertex, bone_after as u32, on_parent * fraction);

            let total: f32 = vertex.weights.iter().sum();
            if total > 1e-6 {
                for weight in vertex.weights.iter_mut() {
                    *weight /= total;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::pose::Pose;
    use crate::rig::geodesic::compute_geodesic_weights;

    fn x(degrees: f32) -> Quat {
        Quat::from_rotation_x(degrees.to_radians())
    }

    fn z(degrees: f32) -> Quat {
        Quat::from_rotation_z(degrees.to_radians())
    }

    /// Bones: 0 the forearm joint at the origin, 1 the hand a unit along +X
    /// (role "hand"), 2 and 3 two twist joints a third and two thirds of the way,
    /// both hanging from the forearm.
    fn forearm() -> Skeleton {
        let mut skeleton = Skeleton::default();
        let forearm = skeleton.add_bone("forearm", None, Vec3::ZERO);
        let hand = skeleton.add_bone("hand", Some(forearm), Vec3::new(1.0, 0.0, 0.0));
        skeleton.bones[hand].role = Some(String::from("hand"));
        for (name, share) in [("twist1", 1.0 / 3.0), ("twist2", 2.0 / 3.0)] {
            let index = skeleton.add_bone(name, Some(forearm), Vec3::new(share, 0.0, 0.0));
            skeleton.bones[index].twist = Some(Twist {
                source_role: String::from("hand"),
                share,
            });
        }
        skeleton
    }

    #[test]
    fn the_twist_of_a_rotation_is_its_turn_about_the_axis_whatever_else_it_does() {
        let axis = Vec3::X;
        assert!((twist_angle(x(90.0), axis) - 90f32.to_radians()).abs() < 1e-5);
        assert!((twist_angle(x(-40.0), axis) + 40f32.to_radians()).abs() < 1e-5);
        // A swing about another axis has no twist.
        assert!(twist_angle(z(70.0), axis).abs() < 1e-5);
        // A swing and a twist together: the twist is found exactly.
        assert!((twist_angle(z(40.0) * x(60.0), axis) - 60f32.to_radians()).abs() < 1e-5);
        // The same rotation written with the opposite sign of the quaternion.
        assert!((twist_angle(-(z(40.0) * x(60.0)), axis) - 60f32.to_radians()).abs() < 1e-5);
        assert_eq!(twist_angle(Quat::IDENTITY, axis), 0.0);
    }

    #[test]
    fn rolling_replaces_the_twist_and_keeps_the_swing() {
        let bent_and_twisted = z(40.0) * x(60.0);
        let rolled = with_roll(bent_and_twisted, Vec3::X, 10f32.to_radians());
        assert!((twist_angle(rolled, Vec3::X) - 10f32.to_radians()).abs() < 1e-5);
        // Take the new twist away again: the same swing is left.
        let swing = rolled * x(10.0).inverse();
        assert!(swing.dot(z(40.0)).abs() > 0.99999);
        // Rolling a joint that only had a twist, from rest and back.
        assert!(with_roll(Quat::IDENTITY, Vec3::X, 0.0).dot(Quat::IDENTITY).abs() > 0.99999);
        assert!(with_roll(x(90.0), Vec3::X, 0.0).dot(Quat::IDENTITY).abs() > 0.99999);
        assert!((twist_angle(with_roll(Quat::IDENTITY, Vec3::X, 1.0), Vec3::X) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_twist_joint_takes_its_share_of_the_followed_joints_twist_about_the_limbs_axis() {
        let skeleton = forearm();
        let turned = |rotations: &[Quat], index: usize| {
            twist_angle(effective_rotation(&skeleton, rotations, index), Vec3::X).to_degrees()
        };
        let mut rotations = vec![Quat::IDENTITY; 4];
        // The hand twists a quarter turn: a third and two thirds of it show.
        rotations[1] = x(90.0);
        assert!((turned(&rotations, 2) - 30.0).abs() < 1e-3);
        assert!((turned(&rotations, 3) - 60.0).abs() < 1e-3);
        // The followed joint and the joint it hangs from keep their own rotation.
        assert!(effective_rotation(&skeleton, &rotations, 1).dot(x(90.0)).abs() > 0.99999);
        assert!(effective_rotation(&skeleton, &rotations, 0)
            .dot(Quat::IDENTITY)
            .abs()
            > 0.99999);

        // A bend of the hand gives no twist ...
        rotations[1] = z(50.0);
        assert!(turned(&rotations, 2).abs() < 1e-3);
        // ... and a bend with a twist gives the twist alone.
        rotations[1] = z(40.0) * x(60.0);
        assert!((turned(&rotations, 2) - 20.0).abs() < 1e-3);
        assert!((turned(&rotations, 3) - 40.0).abs() < 1e-3);
    }

    #[test]
    fn a_twist_joint_follows_the_twist_of_the_followed_joint_inside_its_limit() {
        let mut skeleton = forearm();
        skeleton.bones[1].limit = Some(crate::rig::limits::RotationLimit {
            x: Some((-0.5, 0.5)),
            ..crate::rig::limits::RotationLimit::default()
        });
        let mut rotations = vec![Quat::IDENTITY; 4];
        // The hand is turned a quarter turn, but may only twist 0.5 radians, so the
        // joint a third of the way along takes a third of that.
        rotations[1] = x(90.0);
        let twist = twist_angle(effective_rotation(&skeleton, &rotations, 2), Vec3::X);
        assert!((twist - 0.5 / 3.0).abs() < 1e-4, "{twist}");
    }

    #[test]
    fn a_rule_that_names_no_joint_or_a_joint_on_another_branch_does_nothing() {
        let mut skeleton = forearm();
        let mut rotations = vec![Quat::IDENTITY; 4];
        rotations[1] = x(90.0);

        // Nothing has the role.
        skeleton.bones[2].twist = Some(Twist {
            source_role: String::from("nobody"),
            share: 0.5,
        });
        assert!(effective_rotation(&skeleton, &rotations, 2)
            .dot(Quat::IDENTITY)
            .abs()
            > 0.99999);

        // The followed joint hangs from another joint than this one.
        let other = skeleton.add_bone("other", Some(0), Vec3::new(0.0, 1.0, 0.0));
        let deeper = skeleton.add_bone("deeper", Some(other), Vec3::new(1.0, 0.0, 0.0));
        skeleton.bones[deeper].role = Some(String::from("far_hand"));
        skeleton.bones[3].twist = Some(Twist {
            source_role: String::from("far_hand"),
            share: 0.5,
        });
        rotations.resize(skeleton.bones.len(), Quat::IDENTITY);
        rotations[deeper] = x(90.0);
        assert!(effective_rotation(&skeleton, &rotations, 3)
            .dot(Quat::IDENTITY)
            .abs()
            > 0.99999);

        // A joint with no rule keeps its own rotation, and a joint past the end
        // has none.
        rotations[0] = z(10.0);
        assert!(effective_rotation(&skeleton, &rotations, 0).dot(z(10.0)).abs() > 0.99999);
        assert!(effective_rotation(&skeleton, &rotations, 99)
            .dot(Quat::IDENTITY)
            .abs()
            > 0.99999);
    }

    #[test]
    fn the_pose_carries_the_twist_to_the_twist_joints_and_they_stay_on_the_limb() {
        let skeleton = forearm();
        let mut pose = Pose::rest_for(&skeleton);
        assert!(pose.set_rotation(1, x(90.0)));
        let world = pose.posed_world_matrices(&skeleton);
        let around = |index: usize, degrees: f32| {
            (world[index].transform_vector3(Vec3::Y) - x(degrees) * Vec3::Y).length() < 1e-4
        };
        assert!(around(2, 30.0));
        assert!(around(3, 60.0));
        assert!(around(1, 90.0));
        assert!(around(0, 0.0));
        // A twist turns a joint on the spot: it stays on the line of the limb.
        assert!(
            (world[2].transform_point3(Vec3::ZERO) - Vec3::new(1.0 / 3.0, 0.0, 0.0)).length()
                < 1e-5
        );
    }

    fn on(vertex: &VertexWeights, bone: u32) -> f32 {
        (0..4)
            .filter(|&slot| vertex.joint_indices[slot] == bone)
            .map(|slot| vertex.weights[slot])
            .sum()
    }

    #[test]
    fn the_forearms_weight_is_spread_along_the_limb_between_its_joints() {
        let skeleton = forearm();
        let world = skeleton.world_bind_matrices();
        let on_forearm = || VertexWeights {
            joint_indices: [0, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        };
        // How far along the limb each vertex is (0 the forearm joint, 1 the
        // hand), and what each should end up with: [forearm, hand, twist1, twist2].
        let cases: [(f32, [f32; 4]); 8] = [
            (0.0, [1.0, 0.0, 0.0, 0.0]),
            (1.0 / 3.0, [0.0, 0.0, 1.0, 0.0]),
            (0.5, [0.0, 0.0, 0.5, 0.5]),
            (2.0 / 3.0, [0.0, 0.0, 0.0, 1.0]),
            (5.0 / 6.0, [0.0, 0.5, 0.0, 0.5]),
            (1.0, [0.0, 1.0, 0.0, 0.0]),
            (1.4, [0.0, 1.0, 0.0, 0.0]),
            (-0.2, [1.0, 0.0, 0.0, 0.0]),
        ];
        let positions: Vec<[f32; 3]> = cases.iter().map(|(s, _)| [*s, 0.05, 0.0]).collect();
        let mut weights: Vec<VertexWeights> = cases.iter().map(|_| on_forearm()).collect();
        distribute_twist_weights(&mut weights, &skeleton, &world, &positions);
        for ((s, want), vertex) in cases.iter().zip(weights.iter()) {
            for bone in 0..4u32 {
                assert!(
                    (on(vertex, bone) - want[bone as usize]).abs() < 1e-4,
                    "at {s}: bone {bone} has {}",
                    on(vertex, bone)
                );
            }
            assert!((vertex.weights.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        }

        // What a vertex has on the hand already stays, and only the forearm's
        // share is spread.
        let mut shared = vec![VertexWeights {
            joint_indices: [0, 1, 0, 0],
            weights: [0.6, 0.4, 0.0, 0.0],
        }];
        distribute_twist_weights(&mut shared, &skeleton, &world, &[[0.5, 0.05, 0.0]]);
        assert!((on(&shared[0], 1) - 0.4).abs() < 1e-4);
        assert!((on(&shared[0], 2) - 0.3).abs() < 1e-4);
        assert!((on(&shared[0], 3) - 0.3).abs() < 1e-4);
    }

    #[test]
    fn a_vertex_with_all_four_slots_in_use_keeps_four_and_adds_up_to_one() {
        let skeleton = forearm();
        let world = skeleton.world_bind_matrices();
        let mut weights = vec![VertexWeights {
            joint_indices: [0, 4, 5, 6],
            weights: [0.4, 0.3, 0.2, 0.1],
        }];
        distribute_twist_weights(&mut weights, &skeleton, &world, &[[0.5, 0.05, 0.0]]);
        let vertex = &weights[0];
        assert!((vertex.weights.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        // The forearm's share went to the two twist joints. The weakest of the
        // others made room for the second one.
        assert!(on(vertex, 2) > 0.0);
        assert!(on(vertex, 3) > 0.0);
        assert_eq!(on(vertex, 6), 0.0);
    }

    /// A closed axis-aligned box as 8 vertices and 12 triangles.
    fn box_mesh(min: Vec3, max: Vec3) -> (Vec<[f32; 3]>, Vec<u32>) {
        let positions = vec![
            [min.x, min.y, min.z],
            [max.x, min.y, min.z],
            [max.x, max.y, min.z],
            [min.x, max.y, min.z],
            [min.x, min.y, max.z],
            [max.x, min.y, max.z],
            [max.x, max.y, max.z],
            [min.x, max.y, max.z],
        ];
        let indices = vec![
            0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 3, 2, 6, 3, 6, 7, 0, 3, 7, 0,
            7, 4, 1, 2, 6, 1, 6, 5,
        ];
        (positions, indices)
    }

    /// A bar along X made of boxes that end at `edges`, 0.1 thick.
    fn bar(edges: &[f32]) -> (Vec<[f32; 3]>, Vec<u32>) {
        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        for pair in edges.windows(2) {
            let (part_positions, part_indices) = box_mesh(
                Vec3::new(pair[0], -0.05, -0.05),
                Vec3::new(pair[1], 0.05, 0.05),
            );
            let offset = positions.len() as u32;
            positions.extend(part_positions);
            indices.extend(part_indices.iter().map(|index| index + offset));
        }
        (positions, indices)
    }

    #[test]
    fn a_twisted_hand_twists_the_skin_gradually_along_the_forearm() {
        let skeleton = forearm();
        let third = 1.0f32 / 3.0;
        let (positions, indices) = bar(&[-0.05, third, 2.0 * third, 1.0, 1.5]);
        let world = skeleton.world_bind_matrices();
        let weights = compute_geodesic_weights(&skeleton, &world, &positions, &indices)
            .expect("the bar can be voxelized");
        for (i, vertex) in weights.iter().enumerate() {
            assert!((vertex.weights.iter().sum::<f32>() - 1.0).abs() < 1e-4, "vertex {i}");
        }
        // The twist joints got weight from the forearm's share.
        let at_third = positions
            .iter()
            .position(|p| (p[0] - third).abs() < 1e-6)
            .unwrap();
        assert!(on(&weights[at_third], 2) > 0.9);

        // The hand turns a quarter turn about the limb.
        let mut pose = Pose::rest_for(&skeleton);
        assert!(pose.set_rotation(1, x(90.0)));
        let matrices = pose.skinning_matrices(&skeleton);
        let skin = |vertex: Vec3, w: &VertexWeights| -> Vec3 {
            let mut result = Vec3::ZERO;
            for slot in 0..4 {
                let joint = w.joint_indices[slot] as usize;
                let moved = match matrices.get(joint) {
                    Some(matrix) => matrix.transform_point3(vertex),
                    None => vertex,
                };
                result += moved * w.weights[slot];
            }
            result
        };

        // (x of a ring of corners, x of the joint it turns about, degrees)
        let cases = [
            (-0.05, 0.0, 0.0),
            (third, third, 30.0),
            (2.0 * third, 2.0 * third, 60.0),
            (1.0, 1.0, 90.0),
            (1.5, 1.0, 90.0),
        ];
        for (ring, joint_x, degrees) in cases {
            let mut checked = 0;
            for (i, p) in positions.iter().enumerate() {
                if (p[0] - ring).abs() > 1e-5 {
                    continue;
                }
                checked += 1;
                let rest = Vec3::from(*p);
                let joint = Vec3::new(joint_x, 0.0, 0.0);
                let want = joint + x(degrees) * (rest - joint);
                let got = skin(rest, &weights[i]);
                assert!(
                    (got - want).length() < 0.02,
                    "vertex {i} at x {ring}: got {got:?}, want {want:?}"
                );
            }
            assert!(checked >= 4, "no vertices at x {ring}");
        }
    }
}