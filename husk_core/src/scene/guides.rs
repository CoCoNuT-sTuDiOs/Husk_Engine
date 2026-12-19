//! The measuring guides: while an object is moved along one axis, the gaps to the
//! things beside it, and the places it snaps to. Plain boxes and numbers, no GPU.
//!
//! What it snaps to, nearest first: touching the nearest thing on either side,
//! being as far from it as some other gap in the scene (the same 20 cm from the
//! wall as the cube next to it), and lining up a face or the middle with another
//! object. The ground (y = 0) counts as a wall for moves up and down.

use glam::Vec3;

/// A gap smaller than this is touching.
const MIN_GAP: f32 = 1e-4;

/// Only this many other objects are looked at.
const MAX_OTHERS: usize = 64;

/// A box with its sides along the scene's axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    /// The box round some points. None when there is no point to hold.
    pub fn from_points(points: impl Iterator<Item = Vec3>) -> Option<Aabb> {
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        let mut any = false;
        for point in points {
            if !point.is_finite() {
                continue;
            }
            min = min.min(point);
            max = max.max(point);
            any = true;
        }
        any.then_some(Aabb { min, max })
    }

    pub fn translated(self, by: Vec3) -> Aabb {
        Aabb {
            min: self.min + by,
            max: self.max + by,
        }
    }

    pub fn centre(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Whether the two boxes overlap on the two axes other than `axis`, so that a
    /// line along `axis` could run from one to the other.
    fn overlaps_across(self, other: Aabb, axis: usize) -> bool {
        (0..3)
            .filter(|k| *k != axis)
            .all(|k| self.min[k] < other.max[k] && other.min[k] < self.max[k])
    }
}

/// What a guide line says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideKind {
    /// The free space between two things.
    Gap,
    /// A gap as wide as another gap in the scene.
    Equal,
    /// Two things lined up.
    Align,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuideLine {
    pub from: Vec3,
    pub to: Vec3,
    pub kind: GuideKind,
}

#[derive(Clone, Debug, Default)]
pub struct MoveGuides {
    /// How far to move along the axis, on top of where the cursor put the object,
    /// to land on a mark. 0 when nothing is near enough.
    pub shift: f32,
    pub lines: Vec<GuideLine>,
}

/// The box that stands for the ground.
fn ground_box() -> Aabb {
    Aabb {
        min: Vec3::splat(-1.0e6),
        max: Vec3::new(1.0e6, 0.0, 1.0e6),
    }
}

/// The free space between `a` and `b` along `axis`, and whether `b` is on the high
/// side. None when they overlap along the axis.
fn gap_along(a: Aabb, b: Aabb, axis: usize) -> Option<(f32, bool)> {
    if b.min[axis] >= a.max[axis] {
        Some((b.min[axis] - a.max[axis], true))
    } else if a.min[axis] >= b.max[axis] {
        Some((a.min[axis] - b.max[axis], false))
    } else {
        None
    }
}

/// Every gap there is between two of `boxes` along `axis`.
fn existing_gaps(boxes: &[Aabb], axis: usize) -> Vec<f32> {
    let mut gaps = Vec::new();
    for i in 0..boxes.len() {
        for j in (i + 1)..boxes.len() {
            if !boxes[i].overlaps_across(boxes[j], axis) {
                continue;
            }
            if let Some((gap, _)) = gap_along(boxes[i], boxes[j], axis) {
                if gap > MIN_GAP {
                    gaps.push(gap);
                }
            }
        }
    }
    gaps
}

/// The nearest box on the low side (slot 0) and on the high side (slot 1) of `a`
/// along `axis`, with its number and the gap to it.
fn nearest(a: Aabb, boxes: &[Aabb], axis: usize) -> [Option<(usize, f32)>; 2] {
    let mut found: [Option<(usize, f32)>; 2] = [None, None];
    for (index, b) in boxes.iter().enumerate() {
        if !a.overlaps_across(*b, axis) {
            continue;
        }
        let Some((gap, above)) = gap_along(a, *b, axis) else {
            continue;
        };
        let slot = if above { 1 } else { 0 };
        if found[slot].map_or(true, |(_, best)| gap < best) {
            found[slot] = Some((index, gap));
        }
    }
    found
}

/// A place the object could snap to: how far to move, how it ranks (0 touching,
/// 1 an equal gap, 2 lined up), and for lining up, the box and the plane.
#[derive(Clone, Copy)]
struct Candidate {
    shift: f32,
    rank: u8,
    align: Option<(usize, f32)>,
}

/// The guides for `active` (the box the object would have where the cursor puts it)
/// moved along `axis` among `others`. An object snaps when a mark is within
/// `threshold` (scene units); a threshold of 0 shows the guides and snaps to
/// nothing.
pub fn move_guides(active: Aabb, others: &[Aabb], axis: usize, threshold: f32) -> MoveGuides {
    if axis > 2 || !threshold.is_finite() || threshold < 0.0 {
        return MoveGuides::default();
    }
    let mut boxes: Vec<Aabb> = others.iter().copied().take(MAX_OTHERS).collect();
    let solid = boxes.len();
    if axis == 1 {
        boxes.push(ground_box());
    }
    let gaps = existing_gaps(&boxes, axis);
    let near = nearest(active, &boxes, axis);

    let mut candidates: Vec<Candidate> = Vec::new();
    let mut add = |shift: f32, rank: u8, align: Option<(usize, f32)>| {
        candidates.push(Candidate { shift, rank, align });
    };
    if let Some((_, gap)) = near[1] {
        add(gap, 0, None);
    }
    if let Some((_, gap)) = near[0] {
        add(-gap, 0, None);
    }
    for known in &gaps {
        if let Some((_, gap)) = near[1] {
            add(gap - known, 1, None);
        }
        if let Some((_, gap)) = near[0] {
            add(known - gap, 1, None);
        }
    }
    for (index, b) in boxes.iter().take(solid).enumerate() {
        let planes = [
            (b.min[axis] - active.min[axis], b.min[axis]),
            (b.max[axis] - active.max[axis], b.max[axis]),
            (
                b.centre()[axis] - active.centre()[axis],
                b.centre()[axis],
            ),
        ];
        for (shift, plane) in planes {
            add(shift, 2, Some((index, plane)));
        }
    }

    let mut best: Option<Candidate> = None;
    for candidate in candidates {
        if !candidate.shift.is_finite() || candidate.shift.abs() > threshold {
            continue;
        }
        best = match best {
            None => Some(candidate),
            Some(old) => {
                let closer = candidate.shift.abs() + 1e-4 < old.shift.abs();
                let tied = (candidate.shift.abs() - old.shift.abs()).abs() <= 1e-4;
                if closer || (tied && candidate.rank < old.rank) {
                    Some(candidate)
                } else {
                    Some(old)
                }
            }
        };
    }

    let shift = best.map_or(0.0, |candidate| candidate.shift);
    let mut by = Vec3::ZERO;
    by[axis] = shift;
    let moved = active.translated(by);

    let mut lines: Vec<GuideLine> = Vec::new();
    for (slot, entry) in nearest(moved, &boxes, axis).iter().enumerate() {
        let Some((index, gap)) = entry else {
            continue;
        };
        if *gap <= MIN_GAP {
            continue;
        }
        let b = boxes[*index];
        let mut from = Vec3::ZERO;
        let mut to = Vec3::ZERO;
        for k in 0..3 {
            if k == axis {
                continue;
            }
            let low = moved.min[k].max(b.min[k]);
            let high = moved.max[k].min(b.max[k]);
            from[k] = (low + high) * 0.5;
            to[k] = from[k];
        }
        if slot == 1 {
            from[axis] = moved.max[axis];
            to[axis] = b.min[axis];
        } else {
            from[axis] = moved.min[axis];
            to[axis] = b.max[axis];
        }
        let kind = if gaps.iter().any(|known| (known - gap).abs() < 5e-4) {
            GuideKind::Equal
        } else {
            GuideKind::Gap
        };
        lines.push(GuideLine { from, to, kind });
    }
    if let Some(Candidate {
        align: Some((index, plane)),
        ..
    }) = best
    {
        let b = boxes[index];
        let mut from = moved.centre();
        from[axis] = plane;
        let mut to = b.centre();
        to[axis] = plane;
        lines.push(GuideLine {
            from,
            to,
            kind: GuideKind::Align,
        });
    }
    MoveGuides { shift, lines }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(x: f32, y: f32, z: f32, half: f32) -> Aabb {
        Aabb {
            min: Vec3::new(x - half, y - half, z - half),
            max: Vec3::new(x + half, y + half, z + half),
        }
    }

    fn wall() -> Aabb {
        Aabb {
            min: Vec3::new(5.0, -1.0, -1.0),
            max: Vec3::new(5.1, 1.0, 3.0),
        }
    }

    #[test]
    fn the_gap_to_a_wall_is_drawn_and_a_mark_beyond_reach_moves_nothing() {
        let guides = move_guides(cube(4.45, 0.0, 0.0, 0.1), &[wall()], 0, 0.05);
        assert_eq!(guides.shift, 0.0);
        assert_eq!(guides.lines.len(), 1);
        let line = guides.lines[0];
        assert_eq!(line.kind, GuideKind::Gap);
        assert!(((line.to - line.from).length() - 0.45).abs() < 1e-5);
        assert!((line.from.x - 4.55).abs() < 1e-5 && (line.to.x - 5.0).abs() < 1e-5);
        // The line runs through the middle of what the two share.
        assert!(line.from.y.abs() < 1e-5 && line.from.z.abs() < 1e-5);
    }

    #[test]
    fn a_cube_snaps_to_the_same_gap_from_the_wall_as_the_cube_beside_it() {
        // The first cube is 0.2 from the wall (and off to the side).
        let first = cube(4.7, 0.0, 2.1, 0.1);
        // The second is 0.15 from it: 0.05 too close.
        let guides = move_guides(cube(4.75, 0.0, 0.0, 0.1), &[wall(), first], 0, 0.1);
        assert!((guides.shift + 0.05).abs() < 1e-5, "{}", guides.shift);
        assert_eq!(guides.lines.len(), 1);
        let line = guides.lines[0];
        assert_eq!(line.kind, GuideKind::Equal);
        assert!(((line.to - line.from).length() - 0.2).abs() < 1e-5);
    }

    #[test]
    fn an_object_nearly_touching_snaps_flush_and_then_draws_no_gap() {
        let guides = move_guides(cube(4.89, 0.0, 0.0, 0.1), &[wall()], 0, 0.05);
        assert!((guides.shift - 0.01).abs() < 1e-5);
        assert!(guides.lines.is_empty());
    }

    #[test]
    fn the_ground_counts_as_a_wall_for_moves_up_and_down() {
        let guides = move_guides(cube(0.0, 0.13, 0.0, 0.1), &[], 1, 0.05);
        assert!((guides.shift + 0.03).abs() < 1e-5, "{}", guides.shift);
        // It shows the gap to the ground when it is a little higher.
        let higher = move_guides(cube(0.0, 0.5, 0.0, 0.1), &[], 1, 0.05);
        assert_eq!(higher.shift, 0.0);
        assert_eq!(higher.lines.len(), 1);
        assert!(((higher.lines[0].to - higher.lines[0].from).length() - 0.4).abs() < 1e-5);
    }

    #[test]
    fn lining_up_with_another_object_snaps_and_draws_a_line_between_the_two() {
        let guides = move_guides(cube(0.0, 0.0, 0.0, 0.1), &[cube(0.03, 5.0, 5.0, 0.1)], 0, 0.05);
        assert!((guides.shift - 0.03).abs() < 1e-5);
        let line = guides.lines.last().copied().expect("a line");
        assert_eq!(line.kind, GuideKind::Align);
        // Both ends sit on the plane they are lined up on: a face or the middle.
        assert!((line.from.x - line.to.x).abs() < 1e-6);
        assert!([-0.07, 0.03, 0.13]
            .iter()
            .any(|plane| (line.from.x - plane).abs() < 1e-5));
        assert!((line.to.y - 5.0).abs() < 1e-5);
        // Nonsense in, nothing out.
        assert!(move_guides(cube(0.0, 0.0, 0.0, 0.1), &[], 3, 0.05).lines.is_empty());
        assert_eq!(move_guides(cube(0.0, 0.0, 0.0, 0.1), &[], 0, f32::NAN).shift, 0.0);
    }
}