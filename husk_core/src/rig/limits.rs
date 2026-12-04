//! How far a joint may turn: a limit on each axis of its pose rotation.
//!
//! Ported from Blender's Limit Rotation constraint: `rotlimit_evaluate`,
//! `clamp_angle` and `wrap_rad_angle` in source/blender/blenkernel/intern/constraint.cc,
//! and its settings in `bRotLimitConstraint` (DNA_constraint_types.h)
//! (SPDX-FileCopyrightText: 2001-2002 NaN Holding BV. All rights reserved.,
//! SPDX-License-Identifier: GPL-2.0-or-later).
//!
//! Blender turns the rotation into Euler angles, clamps every axis that has a
//! limit and builds the rotation again. Husk's pose rotation of a joint is its turn
//! from its rest orientation, which is what Blender's Local Space gives a bone, so
//! the limit is applied to it directly. Husk poses rotation only, so location and
//! scale are not touched.
//!
//! Husk differs from Blender in three ways: the Euler order is always XYZ (Blender's
//! default for a bone), Blender's legacy flag (for old files) is not taken, and the
//! rotation is turned into Euler angles by glam, which always gives the angles with
//! the middle one between -90 and 90 degrees.

use std::f32::consts::PI;

use glam::{EulerRot, Quat, Vec3};

/// A limit on each axis of a joint's pose rotation: `Some((min, max))` in radians
/// for an axis that is limited, None for one that turns freely. A locked axis is
/// a limit with a min and max of 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RotationLimit {
    pub x: Option<(f32, f32)>,
    pub y: Option<(f32, f32)>,
    pub z: Option<(f32, f32)>,
}

/// The Euler angles (radians) of a rotation in Blender's XYZ order: X is turned
/// first, then Y, then Z, about the fixed axes.
pub fn euler_xyz(rotation: Quat) -> Vec3 {
    let (z, y, x) = rotation.normalize().to_euler(EulerRot::ZYX);
    Vec3::new(x, y, z)
}

/// The rotation that has these Euler angles (radians) in Blender's XYZ order.
pub fn from_euler_xyz(euler: Vec3) -> Quat {
    Quat::from_euler(EulerRot::ZYX, euler.z, euler.y, euler.x)
}

/// Wraps an angle to between -PI and +PI.
fn wrap_rad_angle(angle: f32) -> f32 {
    let b = angle * (0.5 / PI) + 0.5;
    ((b - b.floor()) - 0.5) * (2.0 * PI)
}

/// Clamps an angle between `min` and `max` (radians), treating angles as going
/// round a circle: `min` and `max` are a range on the circle, and the angle goes to
/// the nearest end of it when it is outside. A range of a whole turn or more
/// clamps nothing, and a range with `max` at or below `min` gives `min`.
fn clamp_angle(angle: f32, min: f32, max: f32) -> f32 {
    if !(angle.is_finite() && min.is_finite() && max.is_finite()) {
        return angle;
    }
    // A range of 360 degrees or more allows every angle.
    if (max - min) >= 2.0 * PI {
        return angle;
    }
    // A range that is the wrong way round: just the minimum.
    if max <= min {
        return min;
    }
    // Look at the range from where the angle is, so the angle is 0 and both ends
    // are between -PI and +PI.
    let min_wrapped = wrap_rad_angle(min - angle);
    let max_wrapped = wrap_rad_angle(max - angle);

    // The range does not cross the far side of the circle: a plain clamp.
    if min_wrapped < max_wrapped {
        return angle + 0.0f32.clamp(min_wrapped, max_wrapped);
    }
    // The range crosses the far side, and the angle is inside it.
    if max_wrapped >= 0.0 || min_wrapped <= 0.0 {
        return angle;
    }
    // The angle is outside: the nearer end.
    if max_wrapped.abs() < min_wrapped.abs() {
        return angle + max_wrapped;
    }
    angle + min_wrapped
}

impl RotationLimit {
    /// Whether no axis has a limit.
    pub fn is_empty(&self) -> bool {
        self.x.is_none() && self.y.is_none() && self.z.is_none()
    }

    /// Whether every number in the limit is a number.
    pub fn is_finite(&self) -> bool {
        [self.x, self.y, self.z]
            .iter()
            .flatten()
            .all(|(low, high)| low.is_finite() && high.is_finite())
    }

    /// `rotation` held inside the limit. A rotation that is inside it comes back
    /// exactly as it was, so holding a rotation twice changes nothing more than
    /// holding it once. A limit with a number that is not a number, or a rotation
    /// that is not one, changes nothing.
    pub fn clamp(&self, rotation: Quat) -> Quat {
        if self.is_empty() || !self.is_finite() {
            return rotation;
        }
        if !rotation.is_finite() || rotation.length_squared() < 1e-12 {
            return rotation;
        }
        let euler = euler_xyz(rotation);
        let limited = Vec3::new(
            match self.x {
                Some((low, high)) => clamp_angle(euler.x, low, high),
                None => euler.x,
            },
            match self.y {
                Some((low, high)) => clamp_angle(euler.y, low, high),
                None => euler.y,
            },
            match self.z {
                Some((low, high)) => clamp_angle(euler.z, low, high),
                None => euler.z,
            },
        );
        if limited == euler {
            return rotation;
        }
        from_euler_xyz(limited).normalize()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::pose::Pose;
    use crate::rig::Skeleton;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    /// Whether two angles are the same angle, a whole number of turns apart or not.
    fn same_angle(a: f32, b: f32) -> bool {
        wrap_rad_angle(a - b).abs() < 1e-4
    }

    fn same_rotation(a: Quat, b: Quat) -> bool {
        a.dot(b).abs() > 0.99999
    }

    fn only_z(low: f32, high: f32) -> RotationLimit {
        RotationLimit {
            z: Some((low, high)),
            ..RotationLimit::default()
        }
    }

    #[test]
    fn the_euler_order_is_blenders_xyz_x_first_then_y_then_z_about_the_fixed_axes() {
        // X by 90 degrees takes Y to Z, and Z by 90 degrees leaves Z where it is.
        // The other order would take Y to -X and then leave it there.
        let turned = from_euler_xyz(Vec3::new(
            90f32.to_radians(),
            0.0,
            90f32.to_radians(),
        )) * Vec3::Y;
        assert!((turned - Vec3::Z).length() < 1e-5, "{turned:?}");

        // And the angles come back out as they went in.
        let euler = Vec3::new(0.3, 0.2, -0.4);
        let back = euler_xyz(from_euler_xyz(euler));
        assert!((back - euler).length() < 1e-5, "{back:?}");
    }

    #[test]
    fn an_angle_inside_a_range_stays_and_one_outside_goes_to_the_nearer_end() {
        assert!(near(clamp_angle(0.5, 0.0, 1.0), 0.5));
        assert!(near(clamp_angle(-0.2, 0.0, 1.0), 0.0));
        assert!(near(clamp_angle(1.4, 0.0, 1.0), 1.0));
    }

    #[test]
    fn a_range_of_a_whole_turn_clamps_nothing_and_a_range_the_wrong_way_round_gives_the_minimum() {
        assert!(near(clamp_angle(3.0, -4.0, 4.0), 3.0));
        assert!(near(clamp_angle(0.5, 1.0, 0.0), 1.0));
        // Numbers that are not numbers change nothing.
        assert!(clamp_angle(f32::NAN, 0.0, 1.0).is_nan());
        assert!(near(clamp_angle(0.5, f32::NAN, 1.0), 0.5));
    }

    #[test]
    fn a_range_that_crosses_180_degrees_clamps_to_the_nearer_end_the_short_way_round() {
        let low = 170f32.to_radians();
        let high = 190f32.to_radians();
        // Inside the range, on either side of 180 degrees: unchanged.
        assert!(same_angle(clamp_angle(175f32.to_radians(), low, high), 175f32.to_radians()));
        assert!(same_angle(clamp_angle(-175f32.to_radians(), low, high), -175f32.to_radians()));
        // Outside: the nearer end.
        assert!(same_angle(clamp_angle(100f32.to_radians(), low, high), low));
        assert!(same_angle(clamp_angle(-80f32.to_radians(), low, high), high));
        // Opposite the range, a little nearer its lower end.
        assert!(same_angle(clamp_angle(0.1, low, high), low));
    }

    #[test]
    fn a_limit_with_no_axis_gives_the_rotation_back_exactly() {
        let rotation = Quat::from_rotation_z(2.0) * Quat::from_rotation_x(1.0);
        assert_eq!(RotationLimit::default().clamp(rotation), rotation);
    }

    #[test]
    fn an_elbow_limited_to_0_to_150_degrees_stops_at_both_ends() {
        let elbow = only_z(0.0, 150f32.to_radians());
        // Bent backwards: back to straight.
        assert!(same_rotation(
            elbow.clamp(Quat::from_rotation_z(-20f32.to_radians())),
            Quat::IDENTITY
        ));
        // Bent too far (200 degrees is nearer 150 than 0 the short way round).
        assert!(same_rotation(
            elbow.clamp(Quat::from_rotation_z(200f32.to_radians())),
            Quat::from_rotation_z(150f32.to_radians())
        ));
        // Inside the range: exactly as it was.
        let inside = Quat::from_rotation_z(100f32.to_radians());
        assert_eq!(elbow.clamp(inside), inside);
    }

    #[test]
    fn the_axes_without_a_limit_keep_their_turn() {
        let locked = only_z(0.0, 0.0);
        let turned = from_euler_xyz(Vec3::new(0.7, 0.0, -0.3));
        assert!(same_rotation(locked.clamp(turned), Quat::from_rotation_x(0.7)));
    }

    #[test]
    fn two_limited_axes_are_each_held_and_the_third_is_left_alone() {
        let limit = RotationLimit {
            x: Some((-0.1, 0.1)),
            y: Some((-0.2, 0.2)),
            z: None,
        };
        let held = limit.clamp(from_euler_xyz(Vec3::new(0.5, -0.9, 0.3)));
        assert!(same_rotation(held, from_euler_xyz(Vec3::new(0.1, -0.2, 0.3))));
    }

    #[test]
    fn holding_a_rotation_twice_changes_nothing_more() {
        let limit = only_z(-0.4, 0.9);
        let once = limit.clamp(from_euler_xyz(Vec3::new(0.2, 0.1, 2.0)));
        let twice = limit.clamp(once);
        assert!(same_rotation(once, twice));
        assert!(near(euler_xyz(once).z, 0.9));
    }

    #[test]
    fn numbers_that_are_not_numbers_change_nothing() {
        let rotation = Quat::from_rotation_z(1.0);
        assert_eq!(only_z(f32::NAN, 1.0).clamp(rotation), rotation);
        let limit = only_z(0.0, 0.5);
        assert!(limit.clamp(Quat::from_xyzw(f32::NAN, 0.0, 0.0, 1.0)).is_nan());
        assert_eq!(limit.clamp(Quat::from_xyzw(0.0, 0.0, 0.0, 0.0)), Quat::from_xyzw(0.0, 0.0, 0.0, 0.0));
    }

    /// A leg hanging down: 0 hip (root), 1 knee, 2 ankle, one unit apart.
    fn leg() -> Skeleton {
        let mut skeleton = Skeleton::default();
        let hip = skeleton.add_bone("hip", None, Vec3::ZERO);
        let knee = skeleton.add_bone("knee", Some(hip), Vec3::new(0.0, -1.0, 0.0));
        skeleton.add_bone("ankle", Some(knee), Vec3::new(0.0, -1.0, 0.0));
        skeleton
    }

    #[test]
    fn a_limited_joint_is_drawn_inside_its_limit_even_when_its_pose_is_past_it() {
        let mut skeleton = leg();
        skeleton.bones[1].limit = Some(RotationLimit {
            x: Some((0.0, 2.6)),
            ..RotationLimit::default()
        });
        let mut pose = Pose::rest_for(&skeleton);

        // Bent backwards: the knee stays straight, so the ankle is two units down.
        assert!(pose.set_rotation(1, Quat::from_rotation_x(-0.5)));
        let ankle = pose.posed_joint_positions(&skeleton)[2];
        assert!((ankle - Vec3::new(0.0, -2.0, 0.0)).length() < 1e-4, "{ankle:?}");

        // Bent inside the limit: the shin swings back by one radian.
        assert!(pose.set_rotation(1, Quat::from_rotation_x(1.0)));
        let ankle = pose.posed_joint_positions(&skeleton)[2];
        let wanted = Vec3::new(0.0, -1.0 - 1.0f32.cos(), -(1.0f32.sin()));
        assert!((ankle - wanted).length() < 1e-4, "{ankle:?}");
    }

    /// 0 root, 1 "a" one unit along +X, 2 "c" one more unit along +X from "a".
    fn arm() -> Skeleton {
        let mut skeleton = Skeleton::default();
        let root = skeleton.add_bone("root", None, Vec3::ZERO);
        let a = skeleton.add_bone("a", Some(root), Vec3::new(1.0, 0.0, 0.0));
        skeleton.add_bone("c", Some(a), Vec3::new(1.0, 0.0, 0.0));
        skeleton
    }

    #[test]
    fn dragging_a_joint_past_the_limit_of_its_parent_stops_at_the_limit_and_stays_there() {
        let mut skeleton = arm();
        skeleton.bones[1].limit = Some(only_z(-0.5, 0.5));
        let mut pose = Pose::rest_for(&skeleton);
        let target = Vec3::new(1.0, 5.0, 0.0);

        // Aiming "c" straight up needs 90 degrees about Z, but "a" may only go to 0.5.
        assert!(pose.aim_joint_at(&skeleton, 2, target));
        assert!(same_rotation(pose.rotations[1], Quat::from_rotation_z(0.5)));
        let first = pose.posed_joint_positions(&skeleton);

        // Aiming again does not push the stored rotation further past the limit.
        assert!(pose.aim_joint_at(&skeleton, 2, target));
        assert!(same_rotation(pose.rotations[1], Quat::from_rotation_z(0.5)));
        let second = pose.posed_joint_positions(&skeleton);
        for (a, b) in first.iter().zip(second.iter()) {
            assert!((*a - *b).length() < 1e-4);
        }
    }

    #[test]
    fn ik_leaves_a_limited_knee_inside_its_limit() {
        let mut skeleton = leg();
        skeleton.bones[1].limit = Some(RotationLimit {
            x: Some((0.0, 0.2)),
            ..RotationLimit::default()
        });
        let mut pose = Pose::rest_for(&skeleton);
        assert!(pose.solve_two_bone_ik(&skeleton, 2, Vec3::new(0.5, -1.2, 0.4), Vec3::Z));
        let knee = euler_xyz(pose.rotations[1]);
        assert!(knee.x > -1e-3 && knee.x < 0.2 + 1e-3, "{knee:?}");
    }
}