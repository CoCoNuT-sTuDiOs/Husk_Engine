//! Patterns made inside Husk and baked to pictures (Materials step 5): checker,
//! brick and noise so far. Every pattern repeats exactly at the edges of its
//! picture, so it can be tiled over a big surface without seams.
//!
//! Ported from Blender (SPDX-FileCopyrightText: 2019-2023 Blender Authors,
//! SPDX-License-Identifier: GPL-2.0-or-later):
//! - `hash_uint2` and `integer_noise`: from the Jenkins lookup3 hash and
//!   `integer_noise` of gpu_shader_common_hash.bsl.hh;
//! - `perlin2`, `grad2`, `fade`, `bi_mix`: from `noise_perlin`, `noise_grad`, `fade` and
//!   `bi_mix` of gpu_shader_material_noise.bsl.hh, with the lattice wrapped so the
//!   noise repeats (Blender's does not);
//! - `noise_fbm`: from `noise_fbm` of gpu_shader_material_fractal_noise.bsl.hh, with a
//!   lacunarity of 2 so every octave repeats;
//! - `calc_brick`: from `calc_brick_texture` and `node_tex_brick` of
//!   gpu_shader_material_tex_brick.bsl.hh, without the squash;
//! - the checker: from `node_tex_checker` of gpu_shader_material_tex_checker.bsl.hh.

use super::texture::{linear_to_srgb, srgb_to_linear, ImageData};
use glam::Vec3;
use std::f32::consts::{FRAC_PI_2, TAU};

/// The smallest and biggest picture a pattern is baked at.
pub const MIN_SIZE: u32 = 16;
pub const MAX_SIZE: u32 = 2048;

/// A pattern and its settings. Colours are screen (sRGB) colours, 0 to 1, as in the
/// colour boxes.
#[derive(Clone, Debug, PartialEq)]
pub enum Pattern {
    /// Squares of two colours, `checks` across (an even number).
    Checker {
        checks: u32,
        colour_a: [f32; 3],
        colour_b: [f32; 3],
    },
    /// Bricks, `bricks` across and twice as many rows down. `mortar` is the width of
    /// the joint as a share of a row's height, `smooth` how soft its edge is, and
    /// `bias` pushes the bricks' colour towards `brick_b` (+) or `brick_a` (-).
    Brick {
        bricks: u32,
        mortar: f32,
        smooth: f32,
        bias: f32,
        brick_a: [f32; 3],
        brick_b: [f32; 3],
        mortar_colour: [f32; 3],
    },
    /// Square tiles, `tiles` across and as many down, with grout between them (the
    /// settings are those of `Brick`).
    Tiles {
        tiles: u32,
        mortar: f32,
        smooth: f32,
        bias: f32,
        tile_a: [f32; 3],
        tile_b: [f32; 3],
        grout_colour: [f32; 3],
    },
    /// Stone with thin veins: diagonal bands of Blender's wave texture, `bands`
    /// across, bent by noise (`distortion`, in radians, and its `detail` and
    /// `roughness`). The veins are `colour_b`.
    Marble {
        bands: u32,
        distortion: f32,
        detail: f32,
        roughness: f32,
        seed: u32,
        colour_a: [f32; 3],
        colour_b: [f32; 3],
    },
    /// Wood: `rings` bands of the wave texture running down the picture, bent by
    /// noise, with fine fibres along them. `colour_a` is the light wood.
    Wood {
        rings: u32,
        distortion: f32,
        detail: f32,
        roughness: f32,
        seed: u32,
        colour_a: [f32; 3],
        colour_b: [f32; 3],
    },
    /// One of the patterns kept in `pattern_extra`: stripes, weave, rock, terrain, brushed
    /// metal, camouflage, cells, stone, mosaic, cracks, dots, magic, gradient, hex,
    /// herringbone and chevron.
    Extra {
        kind: super::pattern_extra::Extra,
        params: super::pattern_extra::ExtraParams,
    },
    /// Clouds: layered noise, `cells` across at its widest, with `detail` layers
    /// (each `roughness` as strong as the one before).
    Noise {
        cells: u32,
        detail: f32,
        roughness: f32,
        seed: u32,
        colour_a: [f32; 3],
        colour_b: [f32; 3],
    },
}

/// One point of a pattern: its colour in linear light, and its height from 0 (the
/// lowest, a joint) to 1 (the highest).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Texel {
    pub colour: [f32; 3],
    pub height: f32,
}

pub(super) fn linear(colour: [f32; 3]) -> [f32; 3] {
    colour.map(srgb_to_linear)
}
pub(super) fn mix3(a: [f32; 3], b: [f32; 3], amount: f32) -> [f32; 3] {
    [
        a[0] * (1.0 - amount) + b[0] * amount,
        a[1] * (1.0 - amount) + b[1] * amount,
        a[2] * (1.0 - amount) + b[2] * amount,
    ]
}

/// Bob Jenkins' lookup3 hash of two numbers (public domain), as Blender has it.
fn hash_uint2(kx: u32, ky: u32) -> u32 {
    let start = 0xdead_beef_u32.wrapping_add(2 << 2).wrapping_add(13);
    let (mut a, mut b, mut c) = (start, start, start);
    b = b.wrapping_add(ky);
    a = a.wrapping_add(kx);
    c ^= b;
    c = c.wrapping_sub(b.rotate_left(14));
    a ^= c;
    a = a.wrapping_sub(c.rotate_left(11));
    b ^= a;
    b = b.wrapping_sub(a.rotate_left(25));
    c ^= b;
    c = c.wrapping_sub(b.rotate_left(16));
    a ^= c;
    a = a.wrapping_sub(c.rotate_left(4));
    b ^= a;
    b = b.wrapping_sub(a.rotate_left(14));
    c ^= b;
    c = c.wrapping_sub(b.rotate_left(24));
    c
}

/// A number from 0 up to (not including) 1 for an integer, as Blender's
/// `integer_noise`: the brick pattern's colour for each brick.
pub(super) fn integer_noise(n: i32) -> f32 {
    let mut nn = (n as u32).wrapping_add(1013) & 0x7fff_ffff;
    nn = (nn >> 13) ^ nn;
    nn = nn
        .wrapping_mul(
            nn.wrapping_mul(nn)
                .wrapping_mul(60493)
                .wrapping_add(19_990_303),
        )
        .wrapping_add(1_376_312_589)
        & 0x7fff_ffff;
    0.5 * (nn as f32 / 1_073_741_824.0)
}

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Blender's `noise_grad` for two numbers.
fn grad2(hash: u32, x: f32, y: f32) -> f32 {
    let h = hash & 7;
    let u = if h < 4 { x } else { y };
    let v = 2.0 * if h < 4 { y } else { x };
    let negate = |value: f32, bit: u32| if bit != 0 { -value } else { value };
    negate(u, h & 1) + negate(v, h & 2)
}

/// Blender's `bi_mix`: the four corners blended by x and y.
fn bi_mix(v0: f32, v1: f32, v2: f32, v3: f32, x: f32, y: f32) -> f32 {
    let x1 = 1.0 - x;
    (1.0 - y) * (v0 * x1 + v1 * x) + y * (v2 * x1 + v3 * x)
}

/// Perlin noise at (x, y) that repeats every `period` cells along both axes, so the
/// noise is the same at x and at x + period. `seed` gives another pattern.
fn perlin2(x: f32, y: f32, period_x: i32, period_y: i32, seed: u32) -> f32 {
    let floor_x = x.floor();
    let floor_y = y.floor();
    let (xi, yi) = (floor_x as i32, floor_y as i32);
    let (fx, fy) = (x - floor_x, y - floor_y);
    let (u, v) = (fade(fx), fade(fy));
    let corner = |cx: i32, cy: i32| {
        hash_uint2(
            (cx.rem_euclid(period_x) as u32) ^ seed,
            cy.rem_euclid(period_y) as u32,
        )
    };
    bi_mix(
        grad2(corner(xi, yi), fx, fy),
        grad2(corner(xi + 1, yi), fx - 1.0, fy),
        grad2(corner(xi, yi + 1), fx, fy - 1.0),
        grad2(corner(xi + 1, yi + 1), fx - 1.0, fy - 1.0),
        u,
        v,
    )
}

pub(super) fn snoise2(x: f32, y: f32, period_x: i32, period_y: i32, seed: u32) -> f32 {
0.6616 * perlin2(x, y, period_x, period_y, seed)
}

/// Blender's `noise_fbm`, normalised, with a lacunarity of 2: `detail` layers of
/// noise, each twice as fine as the one before and `roughness` times as strong. The
/// point is (x, y) with `period` cells across the picture at the coarsest layer.
pub(super) fn noise_fbm(
    x: f32,
    y: f32,
    period_x: i32,
    period_y: i32,
    detail: f32,
    roughness: f32,
    seed: u32,
) -> f32 {
    let mut scale = 1.0_f32;
    let mut layer_x = period_x;
    let mut layer_y = period_y;
    let mut amp = 1.0_f32;
    let mut max_amp = 0.0_f32;
    let mut sum = 0.0_f32;
    for _ in 0..=(detail as i32) {
        let t = snoise2(x * scale, y * scale, layer_x, layer_y, seed);
        sum += t * amp;
        max_amp += amp;
        amp *= roughness;
        scale *= 2.0;
        layer_x *= 2;
        layer_y *= 2;
    }
    let remainder = detail - detail.floor();
    if remainder != 0.0 {
        let t = snoise2(x * scale, y * scale, layer_x, layer_y, seed);
        let sum2 = sum + t * amp;
        let whole = 0.5 * sum / max_amp + 0.5;
        let more = 0.5 * sum2 / (max_amp + amp) + 0.5;
        return whole * (1.0 - remainder) + more * remainder;
    }
    0.5 * sum / max_amp + 0.5
}


pub(super) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Blender's `calc_brick_texture`, without the squash, for a picture that holds
/// `bricks` bricks across and `rows` rows down. Returns the brick's tint (0 to 1)
/// and how much mortar there is at the point (0 none, 1 all).
#[allow(clippy::too_many_arguments)]
fn calc_brick(
    px: f32,
    py: f32,
    bricks: i32,
    rows: i32,
    mortar_size: f32,
    mortar_smooth: f32,
    bias: f32,
    brick_width: f32,
    row_height: f32,
    offset_amount: f32,
) -> (f32, f32) {
    let row = (py / row_height).floor() as i32;
    // Every second row is slid sideways, as with Blender's default offset frequency.
    let offset = if row.rem_euclid(2) != 0 {
        0.0
    } else {
        brick_width * offset_amount
    };
    let brick = ((px + offset) / brick_width).floor() as i32;
    let x = (px + offset) - brick_width * brick as f32;
    let y = py - row_height * row as f32;
    // The tint follows the brick's place in the repeat, so the edges match.
    let tint = (integer_noise((row.rem_euclid(rows) << 16) + (brick.rem_euclid(bricks) & 0xFFFF))
        + bias)
        .clamp(0.0, 1.0);
    let min_dist = x.min(y).min((brick_width - x).min(row_height - y));
    if min_dist >= mortar_size {
        return (tint, 0.0);
    }
    if mortar_smooth == 0.0 {
        return (tint, 1.0);
    }
    let edge = 1.0 - min_dist / mortar_size;
    (tint, smoothstep(0.0, mortar_smooth, edge))
}

impl Pattern {
    /// The same pattern with every setting held inside its range (and a number that
    /// is not a number given a plain value).
    pub fn clamped(&self) -> Pattern {
        let colour = |c: [f32; 3]| {
            c.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 })
        };
        let number = |v: f32, low: f32, high: f32, fallback: f32| {
            if v.is_finite() {
                v.clamp(low, high)
            } else {
                fallback
            }
        };
        match self {
            Pattern::Checker {
                checks,
                colour_a,
                colour_b,
            } => Pattern::Checker {
                checks: ((checks.clamp(&2, &64) + 1) / 2 * 2).min(64),
                colour_a: colour(*colour_a),
                colour_b: colour(*colour_b),
            },
            Pattern::Brick {
                bricks,
                mortar,
                smooth,
                bias,
                brick_a,
                brick_b,
                mortar_colour,
            } => Pattern::Brick {
                bricks: *bricks.clamp(&2, &64),
                mortar: number(*mortar, 0.0, 0.45, 0.08),
                smooth: number(*smooth, 0.0, 1.0, 0.1),
                bias: number(*bias, -1.0, 1.0, 0.0),
                brick_a: colour(*brick_a),
                brick_b: colour(*brick_b),
                mortar_colour: colour(*mortar_colour),
            },
            Pattern::Noise {
                cells,
                detail,
                roughness,
                seed,
                colour_a,
                colour_b,
            } => Pattern::Noise {
                cells: *cells.clamp(&1, &64),
                detail: number(*detail, 0.0, 8.0, 2.0),
                roughness: number(*roughness, 0.0, 1.0, 0.5),
                seed: *seed,
                colour_a: colour(*colour_a),
                colour_b: colour(*colour_b),
            },
            Pattern::Tiles {
                tiles,
                mortar,
                smooth,
                bias,
                tile_a,
                tile_b,
                grout_colour,
            } => Pattern::Tiles {
                tiles: *tiles.clamp(&2, &64),
                mortar: number(*mortar, 0.0, 0.45, 0.06),
                smooth: number(*smooth, 0.0, 1.0, 0.1),
                bias: number(*bias, -1.0, 1.0, 0.0),
                tile_a: colour(*tile_a),
                tile_b: colour(*tile_b),
                grout_colour: colour(*grout_colour),
            },
            Pattern::Marble {
                bands,
                distortion,
                detail,
                roughness,
                seed,
                colour_a,
                colour_b,
            } => Pattern::Marble {
                bands: *bands.clamp(&1, &16),
                distortion: number(*distortion, 0.0, 20.0, 4.0),
                detail: number(*detail, 0.0, 8.0, 3.0),
                roughness: number(*roughness, 0.0, 1.0, 0.5),
                seed: *seed,
                colour_a: colour(*colour_a),
                colour_b: colour(*colour_b),
            },
            Pattern::Wood {
                rings,
                distortion,
                detail,
                roughness,
                seed,
                colour_a,
                colour_b,
            } => Pattern::Wood {
                rings: *rings.clamp(&1, &32),
                distortion: number(*distortion, 0.0, 20.0, 5.0),
                detail: number(*detail, 0.0, 8.0, 3.0),
                roughness: number(*roughness, 0.0, 1.0, 0.5),
                seed: *seed,
                colour_a: colour(*colour_a),
                colour_b: colour(*colour_b),
            },
            Pattern::Extra { kind, params } => Pattern::Extra {
                kind: *kind,
                params: params.clamped(*kind),
            },
            }
    }

    /// The pattern at (u, v), where (0, 0) is the top left of the picture and (1, 1)
    /// the bottom right. The pattern repeats: the point (u + 1, v) is the same as
    /// (u, v). Settings are used as they are (see `clamped`).
    pub fn sample(&self, u: f32, v: f32) -> Texel {
        match self {
            Pattern::Checker {
                checks,
                colour_a,
                colour_b,
            } => {
                let scale = *checks as f32;
                // Blender's checker, on the plane where its third coordinate is 0.
                let px = (u * scale + 0.000_001) * 0.999_999;
                let py = (v * scale + 0.000_001) * 0.999_999;
                let xi = px.floor().abs() as i32;
                let yi = py.floor().abs() as i32;
                let check = (xi % 2) != (yi % 2);
                Texel {
                    colour: linear(if check { *colour_a } else { *colour_b }),
                    height: 0.5,
                }
            }
            Pattern::Brick {
                bricks,
                mortar,
                smooth,
                bias,
                brick_a,
                brick_b,
                mortar_colour,
            } => {
                let across = *bricks as i32;
                let rows = across * 2;
                let brick_width = 1.0 / across as f32;
                let row_height = 1.0 / rows as f32;
                let (tint, mortar_amount) = calc_brick(
                    u,
                    v,
                    across,
                    rows,
                    mortar * row_height,
                    *smooth,
                    *bias,
                    brick_width,
                    row_height,
                    0.5,
                );
                let body = mix3(linear(*brick_a), linear(*brick_b), tint);
                Texel {
                    colour: mix3(body, linear(*mortar_colour), mortar_amount),
                    height: 1.0 - mortar_amount,
                }
            }
            Pattern::Noise {
                cells,
                detail,
                roughness,
                seed,
                colour_a,
                colour_b,
            } => {
                let period = *cells as i32;
                let value = noise_fbm(
                    u * *cells as f32,
                    v * *cells as f32,
                    period,
                    period,
                    *detail,
                    *roughness,
                    *seed,
                )
                .clamp(0.0, 1.0);
                Texel {
                    colour: mix3(linear(*colour_a), linear(*colour_b), value),
                    height: value,
                }
            }
            Pattern::Tiles {
                tiles,
                mortar,
                smooth,
                bias,
                tile_a,
                tile_b,
                grout_colour,
            } => {
                let across = *tiles as i32;
                let size = 1.0 / across as f32;
                let (tint, grout) = calc_brick(
                    u,
                    v,
                    across,
                    across,
                    mortar * size,
                    *smooth,
                    *bias,
                    size,
                    size,
                    0.0,
                );
                let body = mix3(linear(*tile_a), linear(*tile_b), tint);
                Texel {
                    colour: mix3(body, linear(*grout_colour), grout),
                    height: 1.0 - grout,
                }
            }
            Pattern::Marble {
                bands,
                distortion,
                detail,
                roughness,
                seed,
                colour_a,
                colour_b,
            } => {
                let flow = noise_fbm(u * 3.0, v * 3.0, 3, 3, *detail, *roughness, *seed) * 2.0 - 1.0;
                let n = (u + v) * *bands as f32 * TAU + *distortion * flow;
                // Blender's wave texture with the sine profile.
                let wave = 0.5 + 0.5 * (n - FRAC_PI_2).sin();
                let vein = (1.0 - wave).powi(6);
                Texel {
                    colour: mix3(linear(*colour_a), linear(*colour_b), vein),
                    height: 0.5,
                }
            }
            Pattern::Wood {
                rings,
                distortion,
                detail,
                roughness,
                seed,
                colour_a,
                colour_b,
            } => {
                let flow = noise_fbm(u * 3.0, v * 3.0, 3, 3, *detail, *roughness, *seed) * 2.0 - 1.0;
                let n = u * *rings as f32 * TAU + *distortion * flow;
                let wave = 0.5 + 0.5 * (n - FRAC_PI_2).sin();
                // Fibres: noise that changes fast across the grain and slowly along it.
                let fibre = noise_fbm(u * 16.0, v * 2.0, 16, 2, 2.0, 0.6, *seed ^ 0x9e37);
                let t = (wave * 0.8 + (fibre - 0.5) * 0.5 + 0.1).clamp(0.0, 1.0);
                Texel {
                    colour: mix3(linear(*colour_a), linear(*colour_b), smoothstep(0.0, 1.0, t)),
                    height: 0.25 + 0.5 * fibre,
                }
            }
            Pattern::Extra { kind, params } => {
                super::pattern_extra::sample(*kind, params, u, v)
            }
        }
    }
}

/// A pattern baked into numbers: the colour as RGBA bytes (screen colours) and the
/// height of every point, row by row from the top left.
pub struct Baked {
    pub size: u32,
    pub colour: Vec<u8>,
    pub height: Vec<f32>,
}

impl Baked {
    /// The colour as a picture.
    pub fn colour_image(&self, name: &str) -> Result<ImageData, String> {
        ImageData::from_rgba(name, self.size, self.size, self.colour.clone())
    }
}

/// Bakes `pattern` into a square picture `size` pixels on a side, using all the
/// processor's cores (up to 8). Refused, with a reason, for a size outside
/// `MIN_SIZE` to `MAX_SIZE`.
pub fn bake(pattern: &Pattern, size: u32) -> Result<Baked, String> {
    if !(MIN_SIZE..=MAX_SIZE).contains(&size) {
        return Err(format!(
            "A texture can be {MIN_SIZE} to {MAX_SIZE} pixels on a side"
        ));
    }
    let pattern = pattern.clamped();
    let n = size as usize;
    let mut colour = vec![0u8; n * n * 4];
    let mut height = vec![0f32; n * n];
    let threads = std::thread::available_parallelism()
        .map_or(1, |count| count.get())
        .clamp(1, 8)
        .min(n);
    let rows_per_thread = (n + threads - 1) / threads;
    std::thread::scope(|scope| {
        for (chunk, (colour_rows, height_rows)) in colour
            .chunks_mut(rows_per_thread * n * 4)
            .zip(height.chunks_mut(rows_per_thread * n))
            .enumerate()
        {
            let pattern = &pattern;
            scope.spawn(move || {
                for (row, (colour_row, height_row)) in colour_rows
                    .chunks_mut(n * 4)
                    .zip(height_rows.chunks_mut(n))
                    .enumerate()
                {
                    let y = chunk * rows_per_thread + row;
                    let v = (y as f32 + 0.5) / size as f32;
                    for x in 0..n {
                        let u = (x as f32 + 0.5) / size as f32;
                        let texel = pattern.sample(u, v);
                        for k in 0..3 {
                            colour_row[x * 4 + k] =
                                (linear_to_srgb(texel.colour[k]) * 255.0).round() as u8;
                        }
                        colour_row[x * 4 + 3] = 255;
                        height_row[x] = texel.height;
                    }
                }
            });
        }
    });
    Ok(Baked {
        size,
        colour,
        height,
    })
}

/// How the surface of a baked pattern behaves: how deep its grooves look (0 to 1) and
/// how rough it is (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub bump: f32,
    pub roughness: f32,
}

/// The pictures of a baked pattern: the colour and the maps that go with it.
pub struct BakedSet {
    pub colour: ImageData,
    pub normal: ImageData,
    pub roughness: ImageData,
    pub occlusion: ImageData,
}

/// A normal map from heights (0 to 1), row by row from the top left, as RGBA bytes.
/// The heights wrap round at the edges, so the map repeats as the pattern does.
/// `depth` is how steep a height of 1 looks: a normal leans away from higher ground,
/// and the green channel points up the picture, as glTF wants.
fn normal_from_height(height: &[f32], size: usize, depth: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity(size * size * 4);
    // A difference across two pixels, turned into a slope per unit of the picture.
    let scale = depth * size as f32 * 0.5;
    for y in 0..size {
        let up = (y + size - 1) % size;
        let down = (y + 1) % size;
        for x in 0..size {
            let left = (x + size - 1) % size;
            let right = (x + 1) % size;
            let dx = (height[y * size + right] - height[y * size + left]) * scale;
            let dy = (height[down * size + x] - height[up * size + x]) * scale;
            let normal = Vec3::new(-dx, dy, 1.0).normalize();
            for part in [normal.x, normal.y, normal.z] {
                out.push(((part * 0.5 + 0.5) * 255.0).round() as u8);
            }
            out.push(255);
        }
    }
    out
}

/// Grey RGBA bytes from numbers between 0 and 1.
fn grey_pixels(values: impl Iterator<Item = f32>, count: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(count * 4);
    for value in values {
        let byte = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        out.extend_from_slice(&[byte, byte, byte, 255]);
    }
    out
}

/// Bakes `pattern` and the maps that go with it: a normal map from its height,
/// roughness (joints and hollows rougher by up to 0.15, bumps smoother by as much)
/// and occlusion (hollows darker). `name` names the pictures.
pub fn bake_set(
    pattern: &Pattern,
    size: u32,
    surface: Surface,
    name: &str,
) -> Result<BakedSet, String> {
    let baked = bake(pattern, size)?;
    let n = size as usize;
    let held = |value: f32, fallback: f32| {
        if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            fallback
        }
    };
    let bump = held(surface.bump, 0.5);
    let base = held(surface.roughness, 0.6);
    let normal = normal_from_height(&baked.height, n, bump * 0.04);
    let roughness = grey_pixels(baked.height.iter().map(|h| base + 0.3 * (0.5 - h)), n * n);
    let occlusion = grey_pixels(
        baked
            .height
            .iter()
            .map(|h| 1.0 - 0.6 * ((0.5 - h) * 2.0).max(0.0)),
        n * n,
    );
    Ok(BakedSet {
        colour: baked.colour_image(&format!("{name} colour"))?,
        normal: ImageData::from_rgba(&format!("{name} normal"), size, size, normal)?,
        roughness: ImageData::from_rgba(&format!("{name} roughness"), size, size, roughness)?,
        occlusion: ImageData::from_rgba(&format!("{name} occlusion"), size, size, occlusion)?,
    })
}

/// The patterns, in the order the panel lists them.
pub const PATTERN_NAMES: [&str; 22] = [
    "checker",
    "brick",
    "tiles",
    "noise",
    "marble",
    "wood",
    "stripes",
    "weave",
    "rock",
    "terrain",
    "brushed",
    "camouflage",
    "cells",
    "stone",
    "mosaic",
    "cracks",
    "dots",
    "magic",
    "gradient",
    "hex",
    "herringbone",
    "chevron",
];
/// Everything the panel sets for a pattern, as plain numbers: which pattern, how big
/// the picture is, and the settings (each pattern uses the ones that fit it). Colours
/// are screen colours, 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub pattern: String,
    pub size: u32,
    /// Squares, bricks, tiles, cells, bands or rings across, whichever the pattern has.
    pub count: u32,
    pub mortar: f32,
    pub smooth: f32,
    pub bias: f32,
    pub distortion: f32,
    pub detail: f32,
    pub roughness: f32,
    pub seed: u32,
    pub colour_a: [f32; 3],
    pub colour_b: [f32; 3],
    pub colour_c: [f32; 3],
    /// How deep the grooves look (0 to 1) and how shiny the surface is (0 to 1).
    pub bump: f32,
    pub shine: f32,
}

impl Recipe {
    /// A good starting recipe for the pattern called `name`, or None for another name.
    pub fn default_for(name: &str) -> Option<Recipe> {
        let mut recipe = Recipe {
            pattern: name.to_string(),
            size: 1024,
            count: 4,
            mortar: 0.1,
            smooth: 0.15,
            bias: 0.0,
            distortion: 0.0,
            detail: 2.0,
            roughness: 0.5,
            seed: 1,
            colour_a: [0.8; 3],
            colour_b: [0.2; 3],
            colour_c: [0.5; 3],
            bump: 0.5,
            shine: 0.4,
        };
        match name {
            "checker" => {
                recipe.count = 8;
                recipe.colour_a = [0.9; 3];
                recipe.colour_b = [0.12; 3];
                recipe.bump = 0.0;
                recipe.shine = 0.5;
            }
            "brick" => {
                recipe.count = 6;
                recipe.mortar = 0.12;
                recipe.colour_a = [0.65, 0.25, 0.18];
                recipe.colour_b = [0.42, 0.15, 0.11];
                recipe.colour_c = [0.72, 0.7, 0.64];
                recipe.bump = 0.7;
                recipe.shine = 0.15;
            }
            "tiles" => {
                recipe.count = 4;
                recipe.mortar = 0.06;
                recipe.smooth = 0.1;
                recipe.colour_a = [0.86, 0.85, 0.82];
                recipe.colour_b = [0.7, 0.69, 0.66];
                recipe.colour_c = [0.3, 0.3, 0.3];
                recipe.shine = 0.7;
            }
            "noise" => {
                recipe.count = 4;
                recipe.detail = 3.0;
                recipe.colour_a = [0.15; 3];
                recipe.colour_b = [0.85; 3];
                recipe.bump = 0.4;
                recipe.shine = 0.2;
            }
            "marble" => {
                recipe.count = 3;
                recipe.distortion = 5.0;
                recipe.detail = 4.0;
                recipe.roughness = 0.55;
                recipe.colour_a = [0.93, 0.93, 0.9];
                recipe.colour_b = [0.22, 0.22, 0.27];
                recipe.bump = 0.0;
                recipe.shine = 0.85;
            }
            "wood" => {
                recipe.count = 8;
                recipe.distortion = 6.0;
                recipe.detail = 3.0;
                recipe.colour_a = [0.74, 0.52, 0.31];
                recipe.colour_b = [0.4, 0.24, 0.12];
                recipe.bump = 0.35;
                recipe.shine = 0.3;
            }
            other => return super::pattern_extra::default_recipe(other, recipe),
        }
        Some(recipe)
    }

    /// The pattern this recipe describes, with its settings held in range. An error
    /// for a pattern Husk does not know.
    pub fn pattern(&self) -> Result<Pattern, String> {
        let pattern = match self.pattern.as_str() {
            "checker" => Pattern::Checker {
                checks: self.count,
                colour_a: self.colour_a,
                colour_b: self.colour_b,
            },
            "brick" => Pattern::Brick {
                bricks: self.count,
                mortar: self.mortar,
                smooth: self.smooth,
                bias: self.bias,
                brick_a: self.colour_a,
                brick_b: self.colour_b,
                mortar_colour: self.colour_c,
            },
            "tiles" => Pattern::Tiles {
                tiles: self.count,
                mortar: self.mortar,
                smooth: self.smooth,
                bias: self.bias,
                tile_a: self.colour_a,
                tile_b: self.colour_b,
                grout_colour: self.colour_c,
            },
            "noise" => Pattern::Noise {
                cells: self.count,
                detail: self.detail,
                roughness: self.roughness,
                seed: self.seed,
                colour_a: self.colour_a,
                colour_b: self.colour_b,
            },
            "marble" => Pattern::Marble {
                bands: self.count,
                distortion: self.distortion,
                detail: self.detail,
                roughness: self.roughness,
                seed: self.seed,
                colour_a: self.colour_a,
                colour_b: self.colour_b,
            },
            "wood" => Pattern::Wood {
                rings: self.count,
                distortion: self.distortion,
                detail: self.detail,
                roughness: self.roughness,
                seed: self.seed,
                colour_a: self.colour_a,
                colour_b: self.colour_b,
            },
            other => match super::pattern_extra::Extra::from_name(other) {
                Some(kind) => Pattern::Extra {
                    kind,
                    params: super::pattern_extra::ExtraParams {
                        count: self.count,
                        mortar: self.mortar,
                        smooth: self.smooth,
                        bias: self.bias,
                        distortion: self.distortion,
                        detail: self.detail,
                        roughness: self.roughness,
                        seed: self.seed,
                        colour_a: self.colour_a,
                        colour_b: self.colour_b,
                        colour_c: self.colour_c,
                    },
                },
                None => return Err(format!("'{other}' is not a pattern Husk knows")),
            },
        };
        Ok(pattern.clamped())
    }

    /// How the baked surface behaves.
    pub fn surface(&self) -> Surface {
        Surface {
            bump: self.bump,
            roughness: 1.0 - self.shine,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
    const BLACK: [f32; 3] = [0.0, 0.0, 0.0];
    const RED: [f32; 3] = [1.0, 0.0, 0.0];
    const BLUE: [f32; 3] = [0.0, 0.0, 1.0];

    fn checker() -> Pattern {
        Pattern::Checker {
            checks: 8,
            colour_a: WHITE,
            colour_b: BLACK,
        }
    }

    fn brick() -> Pattern {
        Pattern::Brick {
            bricks: 4,
            mortar: 0.2,
            smooth: 0.0,
            bias: 0.0,
            brick_a: RED,
            brick_b: RED,
            mortar_colour: BLUE,
        }
    }

    fn tiles() -> Pattern {
        Pattern::Tiles {
            tiles: 4,
            mortar: 0.1,
            smooth: 0.1,
            bias: 0.0,
            tile_a: RED,
            tile_b: BLUE,
            grout_colour: WHITE,
        }
    }

    fn marble() -> Pattern {
        Pattern::Marble {
            bands: 3,
            distortion: 5.0,
            detail: 3.0,
            roughness: 0.5,
            seed: 2,
            colour_a: WHITE,
            colour_b: BLACK,
        }
    }

    fn wood() -> Pattern {
        Pattern::Wood {
            rings: 6,
            distortion: 6.0,
            detail: 3.0,
            roughness: 0.5,
            seed: 5,
            colour_a: WHITE,
            colour_b: BLACK,
        }
    }

    fn every_pattern() -> Vec<Pattern> {
        let mut all = vec![checker(), brick(), tiles(), noise(), marble(), wood()];
        for name in PATTERN_NAMES {
            all.push(Recipe::default_for(name).expect(name).pattern().expect(name));
        }
        all
    }

    fn noise() -> Pattern {
        Pattern::Noise {
            cells: 4,
            detail: 2.5,
            roughness: 0.5,
            seed: 7,
            colour_a: BLACK,
            colour_b: WHITE,
        }
    }

    #[test]
    fn a_flat_height_gives_a_flat_normal_map_and_a_slope_leans_away_from_the_high_ground() {
        let size = 64usize;
        let flat = normal_from_height(&vec![0.5; size * size], size, 0.04);
        for pixel in flat.chunks(4) {
            assert_eq!(pixel, &[128, 128, 255, 255]);
        }
        let wave = |i: usize| 0.5 + 0.5 * (TAU * i as f32 / size as f32).sin();
        let along_x: Vec<f32> = (0..size * size).map(|i| wave(i % size)).collect();
        let along_y: Vec<f32> = (0..size * size).map(|i| wave(i / size)).collect();
        let by_x = normal_from_height(&along_x, size, 0.04);
        let by_y = normal_from_height(&along_y, size, 0.04);
        let at = |map: &Vec<u8>, x: usize, y: usize| {
            let i = (y * size + x) * 4;
            [map[i], map[i + 1], map[i + 2]]
        };
        // Height rising to the right: the normal leans left (red below the middle);
        // falling: right; at the top of the hill: level. The map wraps, so the
        // first column reads the last one.
        assert!(at(&by_x, 0, 5)[0] < 125);
        assert!((127..=129).contains(&at(&by_x, 0, 5)[1]));
        assert!(at(&by_x, 32, 5)[0] > 131);
        assert!((127..=129).contains(&at(&by_x, 16, 5)[0]));
        assert!(at(&by_x, 0, 5)[2] > 250);
        // Height rising downwards: the normal leans up the picture (green above).
        assert!(at(&by_y, 5, 0)[1] > 131);
        assert!((127..=129).contains(&at(&by_y, 5, 0)[0]));
    }

    #[test]
    fn joints_are_rougher_and_darker_than_the_bricks_and_a_flat_pattern_is_even() {
        let surface = Surface {
            bump: 0.5,
            roughness: 0.5,
        };
        let set = bake_set(&brick(), 64, surface, "brick").unwrap();
        let at = |image: &ImageData, x: usize, y: usize| image.pixels[(y * 64 + x) * 4];
        // Pixel (16, 4) is in the middle of a brick and (16, 0) in the joint above.
        assert_eq!(at(&set.occlusion, 16, 4), 255);
        assert!(at(&set.occlusion, 16, 0) < 150);
        assert!(at(&set.roughness, 16, 0) > at(&set.roughness, 16, 4) + 50);
        assert_eq!((set.normal.width, set.normal.height), (64, 64));
        assert_eq!(set.colour.name, "brick colour");
        // The joint's edge makes a steep normal where the brick is level.
        let flat_red = set.normal.pixels[(4 * 64 + 16) * 4];
        assert_eq!(flat_red, 128);

        let flat = bake_set(&checker(), 64, surface, "checker").unwrap();
        for image in [&flat.roughness, &flat.occlusion] {
            let first = image.pixels[0];
            assert!(image.pixels.chunks(4).all(|pixel| pixel[0] == first));
        }
        assert_eq!(flat.occlusion.pixels[0], 255);
    }

    #[test]
    fn every_named_pattern_has_a_recipe_that_bakes_and_an_unknown_name_is_refused() {
        for name in PATTERN_NAMES {
            let recipe = Recipe::default_for(name).expect(name);
            assert_eq!(recipe.pattern, name);
            let pattern = recipe.pattern().expect(name);
            let baked = bake(&pattern, 32).unwrap();
            assert_eq!(baked.colour.len(), 32 * 32 * 4);
        }
        assert!(Recipe::default_for("teapot").is_none());
        let mut bad = Recipe::default_for("brick").unwrap();
        bad.pattern = String::from("teapot");
        assert!(bad.pattern().is_err());
        assert!((bad.surface().roughness - 0.85).abs() < 1e-6);
    }

    #[test]
    fn marble_has_thin_veins_wood_runs_down_the_picture_and_tiles_have_straight_grout() {
        let baked = bake(&marble(), 64).unwrap();
        let total = 64.0 * 64.0;
        let light = baked.colour.chunks(4).filter(|p| p[0] > 200).count() as f32 / total;
        let dark = baked.colour.chunks(4).filter(|p| p[0] < 100).count() as f32 / total;
        assert!(light > 0.4, "{light}");
        assert!(dark > 0.005, "{dark}");

        // Without distortion the wood is stripes down the picture: it changes far
        // more from one pixel to the next across the grain than along it.
        let straight = Pattern::Wood {
            rings: 6,
            distortion: 0.0,
            detail: 2.0,
            roughness: 0.5,
            seed: 3,
            colour_a: WHITE,
            colour_b: BLACK,
        };
        let wood = bake(&straight, 64).unwrap();
        let (mut across, mut along) = (0.0f32, 0.0f32);
        for y in 0..63 {
            for x in 0..63 {
                let red = |dx: usize, dy: usize| wood.colour[((y + dy) * 64 + x + dx) * 4] as f32;
                across += (red(1, 0) - red(0, 0)).abs();
                along += (red(0, 1) - red(0, 0)).abs();
            }
        }
        assert!(across > along * 2.0, "{across} against {along}");

        // Tiles: grout at the same x in every row (bricks slide, tiles do not).
        let grid = Pattern::Tiles {
            tiles: 4,
            mortar: 0.2,
            smooth: 0.0,
            bias: 0.0,
            tile_a: RED,
            tile_b: RED,
            grout_colour: BLUE,
        };
        let centre = grid.sample(0.125, 0.125);
        assert!((centre.height - 1.0).abs() < 1e-6 && centre.colour[2] < 1e-4);
        for row_y in [0.125, 0.375, 0.625, 0.875] {
            let joint = grid.sample(0.255, row_y);
            assert!(joint.height.abs() < 1e-6 && (joint.colour[2] - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn the_hash_and_the_brick_numbers_are_steady_and_in_range() {
        assert_eq!(hash_uint2(3, 9), hash_uint2(3, 9));
        assert_ne!(hash_uint2(3, 9), hash_uint2(9, 3));
        assert_ne!(hash_uint2(3, 9), hash_uint2(3, 10));
        for n in -50..200 {
            let value = integer_noise(n);
            assert!((0.0..1.0).contains(&value), "{n}: {value}");
        }
        assert_ne!(integer_noise(1), integer_noise(2));
    }

    #[test]
    fn every_pattern_repeats_exactly_at_its_edges() {
        // None of these is on the edge of a square or a joint, where rounding could
        // tip it either way.
        let points = [(0.137, 0.411), (0.62, 0.83), (0.31, 0.07), (0.87, 0.55)];
        for pattern in every_pattern() {
        for (u, v) in points {
                let here = pattern.sample(u, v);
                for (other, label) in [
                    (pattern.sample(u + 1.0, v), "right"),
                    (pattern.sample(u, v + 1.0), "below"),
                ] {
                    for k in 0..3 {
                        assert!(
                            (here.colour[k] - other.colour[k]).abs() < 1e-3,
                            "{pattern:?} at ({u}, {v}) {label}"
                        );
                    }
                    assert!((here.height - other.height).abs() < 1e-3);
                }
            }
        }
    }

    #[test]
    fn the_checker_alternates_square_by_square() {
        let at = |cx: f32, cy: f32| checker().sample((cx + 0.5) / 8.0, (cy + 0.5) / 8.0);
        // As Blender's checker on the plane where z is 0: the first square is the
        // second colour, its neighbours the first.
        assert!(at(0.0, 0.0).colour[0] < 1e-4);
        assert!(at(1.0, 0.0).colour[0] > 0.9999);
        assert!(at(0.0, 1.0).colour[0] > 0.9999);
        assert!(at(1.0, 1.0).colour[0] < 1e-4);
        assert!(at(7.0, 6.0).colour[0] > 0.9999);
    }

    #[test]
    fn bricks_sit_in_offset_rows_with_mortar_between_them() {
        let pattern = brick();
        let red = |t: Texel| (t.colour[0] - 1.0).abs() < 1e-4 && t.colour[2] < 1e-4;
        let blue = |t: Texel| (t.colour[2] - 1.0).abs() < 1e-4 && t.colour[0] < 1e-4;
        // Bricks are 0.25 wide and 0.125 tall, the joint 0.025 wide.
        // The middle of a brick in the second row (which is not slid).
        let centre = pattern.sample(0.125, 0.1875);
        assert!(red(centre));
        assert!((centre.height - 1.0).abs() < 1e-6);
        // The joint between two bricks in the second row is at x = 0.25...
        assert!(blue(pattern.sample(0.251, 0.1875)));
        // ...but in the first row, which is slid by half a brick, it is at 0.125.
        assert!(blue(pattern.sample(0.126, 0.0625)));
        assert!(red(pattern.sample(0.251, 0.0625)));
        // The joint between two rows, and its height.
        let joint = pattern.sample(0.4, 0.126);
        assert!(blue(joint));
        assert!(joint.height.abs() < 1e-6);
    }

    #[test]
    fn noise_wanders_between_its_two_colours_and_the_seed_changes_it() {
        let baked = bake(&noise(), 64).unwrap();
        let low = baked.height.iter().copied().fold(f32::MAX, f32::min);
        let high = baked.height.iter().copied().fold(f32::MIN, f32::max);
        assert!(low >= 0.0 && high <= 1.0);
        assert!(low < 0.4 && high > 0.6, "{low} to {high}");
        let other = Pattern::Noise {
            cells: 4,
            detail: 2.5,
            roughness: 0.5,
            seed: 8,
            colour_a: BLACK,
            colour_b: WHITE,
        };
        assert_ne!(baked.height, bake(&other, 64).unwrap().height);
    }

    #[test]
    fn baking_gives_a_picture_of_the_asked_size_and_refuses_other_sizes() {
        let baked = bake(&checker(), 64).unwrap();
        assert_eq!(baked.colour.len(), 64 * 64 * 4);
        assert_eq!(baked.height.len(), 64 * 64);
        // Squares are 8 pixels wide: the first is black, the next one white.
        assert_eq!(&baked.colour[0..4], &[0, 0, 0, 255]);
        assert_eq!(&baked.colour[8 * 4..8 * 4 + 4], &[255, 255, 255, 255]);
        let image = baked.colour_image("checker").unwrap();
        assert_eq!((image.width, image.height), (64, 64));
        assert!(bake(&checker(), MIN_SIZE - 1).is_err());
        assert!(bake(&checker(), MAX_SIZE + 1).is_err());
        assert!(bake(&checker(), MIN_SIZE).is_ok());
    }

    #[test]
    fn settings_are_held_inside_their_range_and_a_checker_has_an_even_number_of_squares() {
        let wild = Pattern::Brick {
            bricks: 500,
            mortar: f32::NAN,
            smooth: 9.0,
            bias: -9.0,
            brick_a: [2.0, -1.0, f32::NAN],
            brick_b: RED,
            mortar_colour: BLUE,
        }
        .clamped();
        match wild {
            Pattern::Brick {
                bricks,
                mortar,
                smooth,
                bias,
                brick_a,
                ..
            } => {
                assert_eq!(bricks, 64);
                assert_eq!(mortar, 0.08);
                assert_eq!((smooth, bias), (1.0, -1.0));
                assert_eq!(brick_a, [1.0, 0.0, 0.0]);
            }
            other => panic!("{other:?}"),
        }
        for (asked, kept) in [(0u32, 2u32), (3, 4), (7, 8), (64, 64), (99, 64)] {
            let pattern = Pattern::Checker {
                checks: asked,
                colour_a: WHITE,
                colour_b: BLACK,
            }
            .clamped();
            assert_eq!(
                pattern,
                Pattern::Checker {
                    checks: kept,
                    colour_a: WHITE,
                    colour_b: BLACK,
                }
            );
        }
    }
}