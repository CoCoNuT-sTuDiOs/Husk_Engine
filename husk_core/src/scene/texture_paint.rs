//! Painting on a mesh's picture with a ball-shaped brush. Each pixel knows
//! where it sits on the surface, so the brush crosses UV islands by itself.
//! Adapted from Blender's `paint_image.cc` and `paint_image_proj.cc`
//! (GPL-2.0-or-later). Pixels are blended as the bytes stored in the picture.

use crate::geometry::mesh::MeshData;

/// How far paint spills past an island's edge, in pixels, so seams don't show.
const BLEED: f32 = 2.0;
/// The share of pixels two triangles may both claim before the UVs count as
/// overlapping.
const OVERLAP_ALLOWED: f32 = 0.02;

type V2 = [f32; 2];
type V3 = [f32; 3];

/// A rectangle of changed pixels: left, top, width, height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

struct Triangle {
    pixel: [V2; 3],
    point: [V3; 3],
    normal: V3,
    low: V3,
    high: V3,
}

/// One stroke, from the mouse going down to it coming up.
pub struct Painter {
    width: u32,
    height: u32,
    pub pixels: Vec<u8>,
    original: Vec<u8>,
    /// How much of the brush colour each pixel has taken in this stroke.
    mask: Vec<f32>,
    /// Pixels inside some triangle: spilled paint never goes over these.
    covered: Vec<bool>,
    triangles: Vec<Triangle>,
    /// Which 64 x 64 squares of the picture changed since they were last taken.
    touched: Vec<bool>,
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The weights of the corners at `p`, or None for a triangle with no area.
fn weights(p: V2, t: &[V2; 3]) -> Option<V3> {
    let edge = |a: V2, b: V2, c: V2| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let area = edge(t[0], t[1], t[2]);
    if area.abs() < 1.0e-8 {
        return None;
    }
    let a = edge(p, t[1], t[2]) / area;
    let b = edge(t[0], p, t[2]) / area;
    Some([a, b, 1.0 - a - b])
}

/// `amount` of `colour` laid over a pixel, or taken off it when there is none.
pub fn mix(from: &[u8], colour: Option<[u8; 3]>, amount: f32) -> [u8; 4] {
    let had = from[3] as f32 / 255.0;
    let Some(colour) = colour else {
        let left = (had * (1.0 - amount) * 255.0).round() as u8;
        return [from[0], from[1], from[2], left];
    };
    let alpha = amount + had * (1.0 - amount);
    if alpha <= 0.0 {
        return [from[0], from[1], from[2], from[3]];
    }
    let channel = |k: usize| {
        ((colour[k] as f32 * amount + from[k] as f32 * had * (1.0 - amount)) / alpha).round() as u8
    };
    [channel(0), channel(1), channel(2), (alpha * 255.0).round() as u8]
}

/// The point of the triangle's outline nearest to `p`, and how far it is.
fn nearest_on_edges(p: V2, t: &[V2; 3]) -> (V2, f32) {
    let mut best = (t[0], f32::MAX);
    for i in 0..3 {
        let (a, b) = (t[i], t[(i + 1) % 3]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let length = d[0] * d[0] + d[1] * d[1];
        let along = if length > 0.0 {
            (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let q = [a[0] + d[0] * along, a[1] + d[1] * along];
        let far = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
        if far < best.1 {
            best = (q, far);
        }
    }
    best
}

/// The pixel columns and rows whose centres may be within `pad` of `t`.
fn span(t: &[V2; 3], pad: f32) -> ([i64; 2], [i64; 2]) {
    let range = |k: usize| {
        let low = t[0][k].min(t[1][k]).min(t[2][k]) - pad;
        let high = t[0][k].max(t[1][k]).max(t[2][k]) + pad;
        [(low - 0.5).floor() as i64, (high - 0.5).ceil() as i64]
    };
    (range(0), range(1))
}

impl Painter {
    /// Prepares a stroke on a `width` x `height` RGBA picture worn by `mesh`
    /// with this tiling and offset. Refused when the UVs overlap, because one
    /// touch would then paint several places at once.
    pub fn new(
        mesh: &MeshData,
        pixels: Vec<u8>,
        width: u32,
        height: u32,
        tiling: V2,
        offset: V2,
    ) -> Result<Painter, String> {
        let count = width as usize * height as usize;
        if count == 0 || pixels.len() != count * 4 {
            return Err(String::from("The picture's pixels do not fit its size"));
        }
        let mut triangles = Vec::with_capacity(mesh.indices.len() / 3);
        for corners in mesh.indices.chunks_exact(3) {
            let ids = [corners[0], corners[1], corners[2]].map(|i| i as usize);
            let point = ids.map(|i| mesh.positions[i]);
            let pixel = ids.map(|i| {
                let uv = mesh.uv_at(i);
                [
                    (uv[0] * tiling[0] + offset[0]) * width as f32,
                    (uv[1] * tiling[1] + offset[1]) * height as f32,
                ]
            });
            let (a, b) = (sub(point[1], point[0]), sub(point[2], point[0]));
            let n = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            let length = dot(n, n).sqrt();
            if length <= 0.0 {
                continue;
            }
            triangles.push(Triangle {
                pixel,
                point,
                normal: n.map(|c| c / length),
                low: std::array::from_fn(|k| point[0][k].min(point[1][k]).min(point[2][k])),
                high: std::array::from_fn(|k| point[0][k].max(point[1][k]).max(point[2][k])),
            });
        }

        let mut covered = vec![false; count];
        let mut claimed = vec![false; count];
        let (mut total, mut twice) = (0usize, 0usize);
        for t in &triangles {
            let (xs, ys) = span(&t.pixel, 0.0);
            // A triangle wider than the picture many times over repeats it.
            if xs[1] - xs[0] > 4 * width as i64 || ys[1] - ys[0] > 4 * height as i64 {
                return Err(String::from("The picture repeats too often to paint on"));
            }
            for y in ys[0]..=ys[1] {
                for x in xs[0]..=xs[1] {
                    let p = [x as f32 + 0.5, y as f32 + 0.5];
                    let Some(w) = weights(p, &t.pixel) else {
                        continue;
                    };
                    let low = w[0].min(w[1]).min(w[2]);
                    if low < -1.0e-4 {
                        continue;
                    }
                    let at = y.rem_euclid(height as i64) as usize * width as usize
                        + x.rem_euclid(width as i64) as usize;
                    covered[at] = true;
                    // Only clear insides count, so shared edges don't.
                    if low > 1.0e-3 {
                        if claimed[at] {
                            twice += 1;
                        } else {
                            claimed[at] = true;
                            total += 1;
                        }
                    }
                }
            }
        }
        if twice as f32 > total as f32 * OVERLAP_ALLOWED {
            return Err(String::from(
                "The UVs overlap, so paint would show in several places: unwrap with Smart first",
            ));
        }
        Ok(Painter {
            width,
            height,
            original: pixels.clone(),
            pixels,
                        mask: vec![0.0; count],
            touched: vec![false; (width.div_ceil(64) * height.div_ceil(64)) as usize],
            covered,
            triangles,
        })
    }

        /// The changed squares, which are then forgotten.
    pub fn take_touched(&mut self) -> Vec<Region> {
        let across = self.width.div_ceil(64);
        let mut regions = Vec::new();
        for (at, changed) in self.touched.iter_mut().enumerate() {
            if std::mem::take(changed) {
                let (x, y) = (at as u32 % across * 64, at as u32 / across * 64);
                regions.push(Region {
                    x,
                    y,
                    width: 64.min(self.width - x),
                    height: 64.min(self.height - y),
                });
            }
        }
        regions
    }

    /// One touch: a ball at `centre` in the mesh's own space. Faces turned away
    /// from `toward_viewer` are left alone. Returns what changed.
        pub fn dab(
        &mut self,
        centre: V3,
        radius: f32,
        toward_viewer: V3,
        colour: [u8; 3],
        strength: f32,
    ) -> Option<Region> {
        self.dab_many(&[(centre, radius, toward_viewer)], Some(colour), strength)
    }

    /// Several touches in one pass over the pixels: centre, radius and the
    /// direction to the viewer for each. No colour means erase.
    pub fn dab_many(
        &mut self,
        touches: &[(V3, f32, V3)],
        colour: Option<[u8; 3]>,
        strength: f32,
    ) -> Option<Region> {
        if touches.is_empty() || !(strength > 0.0) {
            return None;
        }
        let mut near: Vec<(V3, f32)> = Vec::new();
        let (width, height) = (self.width as i64, self.height as i64);
        let mut low = [u32::MAX; 2];
        let mut high = [0u32; 2];
        for t in &self.triangles {
                        near.clear();
            for (centre, radius, toward) in touches {
                let reaches = (0..3)
                    .all(|k| centre[k] + radius >= t.low[k] && centre[k] - radius <= t.high[k]);
                if *radius > 0.0 && reaches && dot(t.normal, *toward) > 0.0 {
                    near.push((*centre, *radius));
                }
            }
            if near.is_empty() {
                continue;
            }
            let (xs, ys) = span(&t.pixel, BLEED);
            for y in ys[0]..=ys[1] {
                for x in xs[0]..=xs[1] {
                    let p = [x as f32 + 0.5, y as f32 + 0.5];
                    let Some(mut w) = weights(p, &t.pixel) else {
                        continue;
                    };
                    let (col, row) = (x.rem_euclid(width) as usize, y.rem_euclid(height) as usize);
                    let at = row * width as usize + col;
                    if w[0].min(w[1]).min(w[2]) < -1.0e-4 {
                        let (edge, far) = nearest_on_edges(p, &t.pixel);
                        if far > BLEED || self.covered[at] {
                            continue;
                        }
                        let Some(on_edge) = weights(edge, &t.pixel) else {
                            continue;
                        };
                        w = on_edge;
                    }
                    let place: V3 = std::array::from_fn(|k| {
                        w[0] * t.point[0][k] + w[1] * t.point[1][k] + w[2] * t.point[2][k]
                    });
                                        let old = self.mask[at];
                    let mut new = old;
                    for (centre, radius) in &near {
                        let away = sub(place, *centre);
                        let far = dot(away, away);
                        if far >= radius * radius {
                            continue;
                        }
                        // Blender's smooth falloff.
                        let inside = 1.0 - far.sqrt() / radius;
                        let falloff = inside * inside * (3.0 - 2.0 * inside);
                        // Builds up toward the strength and never passes it.
                        new = new.max((new + (strength.min(1.0) * falloff - new * falloff)).min(1.0));
                    }
                    if new <= old {
                    continue;
                    }
                                        self.mask[at] = new;
                    self.touched[row / 64 * (self.width as usize).div_ceil(64) + col / 64] = true;
                    let i = at * 4;
                    let mixed = mix(&self.original[i..i + 4], colour, new);
                    self.pixels[i..i + 4].copy_from_slice(&mixed);
                    low = [low[0].min(col as u32), low[1].min(row as u32)];
                    high = [high[0].max(col as u32), high[1].max(row as u32)];
                }
            }
        }
        (low[0] != u32::MAX).then(|| Region {
            x: low[0],
            y: low[1],
            width: high[0] - low[0] + 1,
            height: high[1] - low[1] + 1,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::unwrap::{unwrap, Unwrap};

    const UP: V3 = [0.0, 1.0, 0.0];

    fn painter(mesh: &MeshData) -> Painter {
        Painter::new(mesh, vec![0; 64 * 64 * 4], 64, 64, [1.0, 1.0], [0.0, 0.0]).unwrap()
    }

    fn smart_cube() -> MeshData {
        unwrap(&MeshData::unit_cube(), Unwrap::Smart).0
    }

    fn red(p: &Painter) -> usize {
        p.pixels.chunks_exact(4).filter(|c| c[0] > 0).count()
    }

    #[test]
    fn a_touch_paints_the_facing_side_and_nothing_else() {
        let mut p = painter(&smart_cube());
        let region = p.dab([0.0, 0.5, 0.0], 0.3, UP, [255, 0, 0], 1.0);
        assert!(region.is_some());
        assert!(red(&p) > 20);
        let mut q = painter(&smart_cube());
        assert!(q.dab([0.0, 0.5, 0.0], 0.3, [0.0, -1.0, 0.0], [255, 0, 0], 1.0).is_none());
        assert_eq!(red(&q), 0);
    }

    #[test]
    fn staying_in_one_place_never_passes_the_strength() {
        let mut p = painter(&smart_cube());
        for _ in 0..50 {
            p.dab([0.0, 0.5, 0.0], 0.3, UP, [200, 0, 0], 0.5);
        }
        let strongest = p.pixels.chunks_exact(4).map(|c| c[3]).max().unwrap();
        assert!((124..=128).contains(&strongest), "{strongest}");
    }

    #[test]
    fn overlapping_uvs_are_refused() {
        let cube = MeshData::unit_cube();
        let result = Painter::new(&cube, vec![0; 64 * 64 * 4], 64, 64, [1.0, 1.0], [0.0, 0.0]);
        assert!(result.err().unwrap().contains("overlap"));
    }

    #[test]
    fn a_touch_out_of_reach_changes_nothing() {
        let mut p = painter(&smart_cube());
        assert!(p.dab([5.0, 5.0, 5.0], 0.3, UP, [255, 0, 0], 1.0).is_none());
    }
}