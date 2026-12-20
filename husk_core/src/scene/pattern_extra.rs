//! More patterns for Materials step 5. Like the first ones, each repeats exactly at
//! the edges of its picture.
//!
//! Ported from Blender (SPDX-FileCopyrightText: 2011 Blender Authors,
//! SPDX-License-Identifier: GPL-2.0-or-later; the Voronoi code is by Inigo Quilez, MIT):
//! - `hash_pcg2d`, `hash_pcg3d` and `to_unit`: `hash_pcg2d_i`, `hash_pcg3d_i` and
//!   `int_to_float_01` of blenlib's noise.cc;
//! - `voronoi`: `voronoi_f1` and `voronoi_distance_to_edge` (2D, Euclidean) of the same
//!   file, with the cells wrapped so the pattern repeats;
//! - `ridged` and `hetero_terrain`: `perlin_ridged_multi_fractal` and
//!   `perlin_hetero_terrain` of the same file, with a lacunarity of 2 and wrapped noise;
//! - the Magic arm of `sample`: `MagicFunction::call` of node_shader_tex_magic.cc, with
//!   its scale chosen so the pattern repeats.
//!
//! Written for Husk (no Blender node does it): weave, hex, herringbone, chevron, dots
//! (a Voronoi with no randomness), cracks, brushed metal, camouflage, gradient, stripes.

use super::pattern::{integer_noise, linear, mix3, noise_fbm, smoothstep, snoise2, Recipe, Texel};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// The patterns kept in this file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    Stripes,
    Weave,
    Rock,
    Terrain,
    Brushed,
    Camouflage,
    Cells,
    Stone,
    Mosaic,
    Cracks,
    Dots,
    Magic,
    Gradient,
    Hex,
    Herringbone,
    Chevron,
}

impl Extra {
    pub const ALL: [Extra; 16] = [
        Extra::Stripes,
        Extra::Weave,
        Extra::Rock,
        Extra::Terrain,
        Extra::Brushed,
        Extra::Camouflage,
        Extra::Cells,
        Extra::Stone,
        Extra::Mosaic,
        Extra::Cracks,
        Extra::Dots,
        Extra::Magic,
        Extra::Gradient,
        Extra::Hex,
        Extra::Herringbone,
        Extra::Chevron,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Extra::Stripes => "stripes",
            Extra::Weave => "weave",
            Extra::Rock => "rock",
            Extra::Terrain => "terrain",
            Extra::Brushed => "brushed",
            Extra::Camouflage => "camouflage",
            Extra::Cells => "cells",
            Extra::Stone => "stone",
            Extra::Mosaic => "mosaic",
            Extra::Cracks => "cracks",
            Extra::Dots => "dots",
            Extra::Magic => "magic",
            Extra::Gradient => "gradient",
            Extra::Hex => "hex",
            Extra::Herringbone => "herringbone",
            Extra::Chevron => "chevron",
        }
    }

    pub fn from_name(name: &str) -> Option<Extra> {
        Extra::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The fewest and the most of whatever the pattern repeats across the picture.
    pub fn count_range(self) -> (u32, u32) {
        match self {
            Extra::Stripes => (1, 24),
            Extra::Weave => (2, 16),
            Extra::Rock | Extra::Terrain => (1, 12),
            Extra::Brushed => (1, 8),
            Extra::Camouflage => (1, 12),
            Extra::Cells => (2, 24),
            Extra::Stone => (2, 16),
            Extra::Mosaic => (2, 32),
            Extra::Cracks => (2, 16),
            Extra::Dots => (2, 32),
            Extra::Magic => (1, 4),
            Extra::Gradient => (1, 16),
            Extra::Hex => (2, 24),
            Extra::Herringbone => (1, 16),
            Extra::Chevron => (1, 12),
        }
    }
}

/// The settings of these patterns (each uses the ones that fit it). Colours are screen
/// colours, 0 to 1. For the Voronoi patterns `roughness` is how scattered the points
/// are (0 a regular grid, 1 fully random).
#[derive(Clone, Debug, PartialEq)]
pub struct ExtraParams {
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
}

impl ExtraParams {
    /// The same settings held inside their ranges.
    pub fn clamped(&self, kind: Extra) -> ExtraParams {
        let number = |value: f32, low: f32, high: f32, fallback: f32| {
            if value.is_finite() {
                value.clamp(low, high)
            } else {
                fallback
            }
        };
        let colour = |c: [f32; 3]| c.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 });
        let (low, high) = kind.count_range();
        ExtraParams {
            count: self.count.clamp(low, high),
            mortar: number(self.mortar, 0.0, 0.45, 0.06),
            smooth: number(self.smooth, 0.0, 1.0, 0.1),
            bias: number(self.bias, -1.0, 1.0, 0.0),
            distortion: number(self.distortion, 0.0, 20.0, 3.0),
            detail: number(self.detail, 0.0, 8.0, 3.0),
            roughness: number(self.roughness, 0.0, 1.0, 0.5),
            seed: self.seed,
            colour_a: colour(self.colour_a),
            colour_b: colour(self.colour_b),
            colour_c: colour(self.colour_c),
        }
    }
}

/// The starting recipe of a pattern kept here, built on `base` (the plain starting
/// recipe). None for a name that is not one of them.
pub fn default_recipe(name: &str, mut base: Recipe) -> Option<Recipe> {
    let kind = Extra::from_name(name)?;
    base.pattern = name.to_string();
    match kind {
        Extra::Stripes => {
            base.count = 6;
            base.distortion = 3.0;
            base.detail = 2.0;
            base.colour_a = [0.25; 3];
            base.colour_b = [0.8; 3];
            base.bump = 0.8;
            base.shine = 0.6;
        }
        Extra::Weave => {
            base.count = 6;
            base.colour_a = [0.08; 3];
            base.colour_b = [0.14; 3];
            base.bump = 0.8;
            base.shine = 0.5;
        }
        Extra::Rock => {
            base.count = 4;
            base.detail = 4.0;
            base.roughness = 0.55;
            base.colour_a = [0.3, 0.28, 0.25];
            base.colour_b = [0.65, 0.62, 0.58];
            base.bump = 0.9;
            base.shine = 0.1;
        }
        Extra::Terrain => {
            base.count = 3;
            base.detail = 5.0;
            base.roughness = 0.5;
            base.colour_a = [0.25, 0.2, 0.12];
            base.colour_b = [0.62, 0.55, 0.4];
            base.bump = 0.8;
            base.shine = 0.1;
        }
        Extra::Brushed => {
            base.count = 4;
            base.detail = 2.0;
            base.colour_a = [0.45; 3];
            base.colour_b = [0.7; 3];
            base.bump = 0.15;
            base.shine = 0.7;
        }
        Extra::Camouflage => {
            base.count = 3;
            base.detail = 3.0;
            base.roughness = 0.5;
            base.colour_a = [0.25, 0.3, 0.15];
            base.colour_b = [0.4, 0.38, 0.2];
            base.colour_c = [0.18, 0.16, 0.1];
            base.bump = 0.0;
            base.shine = 0.1;
        }
        Extra::Cells => {
            base.count = 6;
            base.roughness = 1.0;
            base.colour_a = [0.85, 0.35, 0.2];
            base.colour_b = [0.2, 0.35, 0.75];
            base.bump = 0.0;
            base.shine = 0.4;
        }
        Extra::Stone => {
            base.count = 5;
            base.roughness = 1.0;
            base.mortar = 0.08;
            base.smooth = 0.2;
            base.colour_a = [0.55, 0.52, 0.48];
            base.colour_b = [0.38, 0.36, 0.34];
            base.colour_c = [0.22, 0.21, 0.2];
            base.bump = 0.9;
            base.shine = 0.2;
        }
        Extra::Mosaic => {
            base.count = 8;
            base.roughness = 0.3;
            base.mortar = 0.07;
            base.smooth = 0.05;
            base.colour_a = [0.15, 0.4, 0.7];
            base.colour_b = [0.9, 0.8, 0.5];
            base.colour_c = [0.8, 0.8, 0.78];
            base.bump = 0.5;
            base.shine = 0.8;
        }
        Extra::Cracks => {
            base.count = 4;
            base.roughness = 1.0;
            base.mortar = 0.04;
            base.colour_a = [0.55, 0.45, 0.35];
            base.colour_b = [0.12, 0.09, 0.07];
            base.colour_c = [0.48, 0.38, 0.29];
            base.bump = 0.9;
            base.shine = 0.05;
        }
        Extra::Dots => {
            base.count = 8;
            base.roughness = 0.0;
            base.mortar = 0.3;
            base.smooth = 0.1;
            base.colour_a = [0.9; 3];
            base.colour_b = [0.1; 3];
            base.bump = 0.3;
            base.shine = 0.5;
        }
        Extra::Magic => {
            base.count = 1;
            base.detail = 2.0;
            base.distortion = 1.0;
            base.bump = 0.2;
            base.shine = 0.8;
        }
        Extra::Gradient => {
            base.count = 4;
            base.colour_a = [1.0, 0.9, 0.6];
            base.colour_b = [0.2, 0.1, 0.3];
            base.bump = 0.5;
            base.shine = 0.4;
        }
        Extra::Hex => {
            base.count = 6;
            base.mortar = 0.06;
            base.smooth = 0.1;
            base.colour_a = [0.8, 0.78, 0.72];
            base.colour_b = [0.62, 0.6, 0.56];
            base.colour_c = [0.25; 3];
            base.bump = 0.5;
            base.shine = 0.6;
        }
        Extra::Herringbone => {
            base.count = 3;
            base.mortar = 0.06;
            base.smooth = 0.1;
            base.colour_a = [0.62, 0.42, 0.25];
            base.colour_b = [0.45, 0.28, 0.15];
            base.colour_c = [0.2, 0.15, 0.1];
            base.bump = 0.6;
            base.shine = 0.3;
        }
        Extra::Chevron => {
            base.count = 4;
            base.mortar = 0.05;
            base.smooth = 0.1;
            base.colour_a = [0.6, 0.4, 0.22];
            base.colour_b = [0.42, 0.26, 0.13];
            base.colour_c = [0.18, 0.12, 0.08];
            base.bump = 0.5;
            base.shine = 0.3;
        }
    }
    Some(base)
}

/// Blender's `hash_pcg2d_i` (PCG hash, signed).
fn hash_pcg2d(x: i32, y: i32) -> (i32, i32) {
    let mut vx = x.wrapping_mul(1664525).wrapping_add(1013904223);
    let mut vy = y.wrapping_mul(1664525).wrapping_add(1013904223);
    vx = vx.wrapping_add(vy.wrapping_mul(1664525));
    vy = vy.wrapping_add(vx.wrapping_mul(1664525));
    vx ^= vx >> 16;
    vy ^= vy >> 16;
    vx = vx.wrapping_add(vy.wrapping_mul(1664525));
    vy = vy.wrapping_add(vx.wrapping_mul(1664525));
    (vx, vy)
}

/// Blender's `hash_pcg3d_i`.
fn hash_pcg3d(x: i32, y: i32, z: i32) -> (i32, i32, i32) {
    let mut vx = x.wrapping_mul(1664525).wrapping_add(1013904223);
    let mut vy = y.wrapping_mul(1664525).wrapping_add(1013904223);
    let mut vz = z.wrapping_mul(1664525).wrapping_add(1013904223);
    vx = vx.wrapping_add(vy.wrapping_mul(vz));
    vy = vy.wrapping_add(vz.wrapping_mul(vx));
    vz = vz.wrapping_add(vx.wrapping_mul(vy));
    vx ^= vx >> 16;
    vy ^= vy >> 16;
    vz ^= vz >> 16;
    vx = vx.wrapping_add(vy.wrapping_mul(vz));
    vy = vy.wrapping_add(vz.wrapping_mul(vx));
    vz = vz.wrapping_add(vx.wrapping_mul(vy));
    (vx, vy, vz)
}

/// Blender's `int_to_float_01`: a hash as a number from 0 to 1.
fn to_unit(k: i32) -> f32 {
    (k & 0x7fff_ffff) as f32 * (1.0 / (0x7fff_ffff_i32 as f32))
}

/// Where the point of a Voronoi cell is inside it: 0 to `randomness` along each axis.
/// The cell is wrapped at `period` so the pattern repeats.
fn cell_point(cx: i32, cy: i32, period: i32, randomness: f32, seed: u32) -> [f32; 2] {
    let (hx, hy) = hash_pcg2d(cx.rem_euclid(period) ^ seed as i32, cy.rem_euclid(period));
    [to_unit(hx) * randomness, to_unit(hy) * randomness]
}

/// What a point of the picture knows about the Voronoi cells around it.
struct Voronoi {
    /// Distance to the nearest cell point, in cells.
    f1: f32,
    /// Distance to the nearest border between two cells, in cells.
    edge: f32,
    /// Three random numbers (0 to 1) that belong to the nearest cell.
    tint: [f32; 3],
}

/// Blender's `voronoi_f1` and `voronoi_distance_to_edge` in 2D with the Euclidean
/// distance, at (px, py) in cells, repeating every `period` cells.
fn voronoi(px: f32, py: f32, period: i32, randomness: f32, seed: u32) -> Voronoi {
    let (floor_x, floor_y) = (px.floor(), py.floor());
    let (cx, cy) = (floor_x as i32, floor_y as i32);
    let (lx, ly) = (px - floor_x, py - floor_y);

    let mut best = f32::MAX;
    let mut best_offset = (0, 0);
    let mut best_position = [0.0f32; 2];
    for j in -1..=1 {
        for i in -1..=1 {
            let point = cell_point(cx + i, cy + j, period, randomness, seed);
            let position = [i as f32 + point[0], j as f32 + point[1]];
            let d = (position[0] - lx) * (position[0] - lx) + (position[1] - ly) * (position[1] - ly);
            if d < best {
                best = d;
                best_offset = (i, j);
                best_position = position;
            }
        }
    }

    let to_closest = [best_position[0] - lx, best_position[1] - ly];
    let mut edge = f32::MAX;
    for j in -1..=1 {
        for i in -1..=1 {
            let point = cell_point(cx + i, cy + j, period, randomness, seed);
            let to_point = [i as f32 + point[0] - lx, j as f32 + point[1] - ly];
            let across = [to_point[0] - to_closest[0], to_point[1] - to_closest[1]];
            let across_squared = across[0] * across[0] + across[1] * across[1];
            if across_squared > 0.0001 {
                let middle = [
                    (to_closest[0] + to_point[0]) / 2.0,
                    (to_closest[1] + to_point[1]) / 2.0,
                ];
                let distance =
                    (middle[0] * across[0] + middle[1] * across[1]) / across_squared.sqrt();
                edge = edge.min(distance);
            }
        }
    }

    let (h0, h1, h2) = hash_pcg3d(
        (cx + best_offset.0).rem_euclid(period) ^ seed as i32,
        (cy + best_offset.1).rem_euclid(period),
        0,
    );
    Voronoi {
        f1: best.sqrt(),
        edge,
        tint: [to_unit(h0), to_unit(h1), to_unit(h2)],
    }
}

/// How much grout there is at a point `min_dist` from the nearest edge, when the grout
/// reaches `mortar_size` in from each edge (0 none, 1 all), as the brick pattern does.
fn edge_grout(min_dist: f32, mortar_size: f32, smooth: f32) -> f32 {
    if mortar_size <= 0.0 || min_dist >= mortar_size {
        return 0.0;
    }
    if smooth == 0.0 {
        return 1.0;
    }
    smoothstep(0.0, smooth, 1.0 - min_dist / mortar_size)
}

/// Blender's `perlin_ridged_multi_fractal` (offset 1, gain 2) in 2D with a lacunarity
/// of 2, held between 0 and 1.
fn ridged(x: f32, y: f32, period_x: i32, period_y: i32, detail: f32, roughness: f32, seed: u32) -> f32 {
    let offset = 1.0;
    let gain = 2.0;
    let mut scale = 1.0_f32;
    let (mut layer_x, mut layer_y) = (period_x, period_y);
    let mut pwr = roughness;
    let mut signal = offset - snoise2(x, y, layer_x, layer_y, seed).abs();
    signal *= signal;
    let mut value = signal;
    let mut most = 1.0_f32;
    for _ in 1..=(detail as i32) {
        scale *= 2.0;
        layer_x *= 2;
        layer_y *= 2;
        let weight = (signal * gain).clamp(0.0, 1.0);
        signal = offset - snoise2(x * scale, y * scale, layer_x, layer_y, seed).abs();
        signal *= signal;
        signal *= weight;
        value += signal * pwr;
        most += pwr;
        pwr *= roughness;
    }
    (value / most).clamp(0.0, 1.0)
}

/// Blender's `perlin_hetero_terrain` (offset 1) in 2D with a lacunarity of 2, held
/// between 0 and 1 (the range is a fixed estimate, not measured).
fn hetero_terrain(x: f32, y: f32, period_x: i32, period_y: i32, detail: f32, roughness: f32, seed: u32) -> f32 {
    let offset = 1.0;
    let mut scale = 1.0_f32;
    let (mut layer_x, mut layer_y) = (period_x, period_y);
    let mut pwr = roughness;
    let mut value = offset + snoise2(x, y, layer_x, layer_y, seed);
    for _ in 1..=(detail as i32) {
        scale *= 2.0;
        layer_x *= 2;
        layer_y *= 2;
        let increment = (snoise2(x * scale, y * scale, layer_x, layer_y, seed) + offset) * pwr * value;
        value += increment;
        pwr *= roughness;
    }
    let remainder = detail - detail.floor();
    if remainder != 0.0 {
        scale *= 2.0;
        layer_x *= 2;
        layer_y *= 2;
        let increment = (snoise2(x * scale, y * scale, layer_x, layer_y, seed) + offset) * pwr * value;
        value += remainder * increment;
    }
    ((value - 0.8) / 3.2).clamp(0.0, 1.0)
}

/// How far apart the rows of a regular hexagon grid are, in hexagon widths.
const HEX_ROW: f32 = 0.866_025_4;

/// The hexagon that (x, y) is in, in hexagon widths: its column and row (not wrapped)
/// and the distance to its nearest border.
fn hex_cell(x: f32, y: f32) -> (i32, i32, f32) {
    let row_here = (y / HEX_ROW).round() as i32;
    let mut near = [(0.0f32, 0.0f32, 0i32, 0i32); 9];
    let mut count = 0;
    for j in (row_here - 1)..=(row_here + 1) {
        let offset = if j.rem_euclid(2) == 1 { 0.5 } else { 0.0 };
        let column_here = (x - offset).round() as i32;
        for i in (column_here - 1)..=(column_here + 1) {
            near[count] = (i as f32 + offset, j as f32 * HEX_ROW, i, j);
            count += 1;
        }
    }
    let mut best = 0;
    let mut best_squared = f32::MAX;
    for (k, centre) in near.iter().enumerate() {
        let d = (centre.0 - x) * (centre.0 - x) + (centre.1 - y) * (centre.1 - y);
        if d < best_squared {
            best_squared = d;
            best = k;
        }
    }
    let nearest = near[best];
    let mut edge = f32::MAX;
    for (k, centre) in near.iter().enumerate() {
        if k == best {
            continue;
        }
        let (dx, dy) = (centre.0 - nearest.0, centre.1 - nearest.1);
        let length = (dx * dx + dy * dy).sqrt();
        let d = (centre.0 - x) * (centre.0 - x) + (centre.1 - y) * (centre.1 - y);
        edge = edge.min((d - best_squared) / (2.0 * length));
    }
    (nearest.2, nearest.3, edge)
}

/// The brick that the herringbone cell (x, y) belongs to: its first cell, and whether it
/// lies along x (true) or along y. Every cell is told by (x + y) mod 4: the bricks go
/// 2 cells long and 1 wide, and every cell is in exactly one of them.
fn herringbone_brick(x: i32, y: i32) -> (i32, i32, bool) {
    match (x + y).rem_euclid(4) {
        0 => (x, y, true),
        1 => (x - 1, y, true),
        2 => (x, y, false),
        _ => (x, y - 1, false),
    }
}

/// The pattern `kind` at (u, v) of the picture. Settings are used as they are (see
/// `ExtraParams::clamped`).
pub fn sample(kind: Extra, p: &ExtraParams, u: f32, v: f32) -> Texel {
    let ca = p.colour_a;
    let cb = p.colour_b;
    let cc = p.colour_c;
    match kind {
        Extra::Stripes => {
            let flow = noise_fbm(u * 3.0, v * 3.0, 3, 3, p.detail, p.roughness, p.seed) * 2.0 - 1.0;
            let n = u * p.count as f32 * TAU + p.distortion * flow;
            // Blender's wave texture with the sine profile.
            let wave = 0.5 + 0.5 * (n - FRAC_PI_2).sin();
            Texel {
                colour: mix3(linear(ca), linear(cb), wave),
                height: wave,
            }
        }
        Extra::Weave => {
            let n = (p.count * 2) as i32;
            let (x, y) = (u * n as f32, v * n as f32);
            let (i, j) = (x.floor() as i32, y.floor() as i32);
            let (fx, fy) = (x - x.floor(), y - y.floor());
            // Threads cross over and under, one cell at a time.
            let (across, thread) = if (i + j).rem_euclid(2) == 0 {
                (fy, ca)
            } else {
                (fx, cb)
            };
            let ridge = (PI * across).sin().max(0.0);
            let shade = 0.3 + 0.7 * ridge.sqrt();
            Texel {
                colour: linear(thread).map(|channel| channel * shade),
                height: 0.25 + 0.75 * ridge,
            }
        }
        Extra::Rock => {
            let scale = p.count as f32;
            let period = p.count as i32;
            let value = ridged(u * scale, v * scale, period, period, p.detail, p.roughness, p.seed);
            Texel {
                colour: mix3(linear(ca), linear(cb), value),
                height: value,
            }
        }
        Extra::Terrain => {
            let scale = p.count as f32;
            let period = p.count as i32;
            let value =
                hetero_terrain(u * scale, v * scale, period, period, p.detail, p.roughness, p.seed);
            Texel {
                colour: mix3(linear(ca), linear(cb), value),
                height: value,
            }
        }
        Extra::Brushed => {
            // Noise that changes fast across the picture and slowly down it: streaks.
            let across = (p.count * 8) as i32;
            let down = 2;
            let value = noise_fbm(
                u * across as f32,
                v * down as f32,
                across,
                down,
                p.detail,
                p.roughness,
                p.seed,
            );
            Texel {
                colour: mix3(linear(ca), linear(cb), value * 0.6 + 0.2),
                height: 0.5 + 0.3 * (value - 0.5),
            }
        }
        Extra::Camouflage => {
            let scale = p.count as f32;
            let period = p.count as i32;
            let value = noise_fbm(u * scale, v * scale, period, period, p.detail, p.roughness, p.seed);
            let colour = if value < 0.42 {
                ca
            } else if value < 0.56 {
                cb
            } else {
                cc
            };
            Texel {
                colour: linear(colour),
                height: 0.5,
            }
        }
        Extra::Cells => {
            let scale = p.count as f32;
            let cell = voronoi(u * scale, v * scale, p.count as i32, p.roughness, p.seed);
            Texel {
                colour: mix3(linear(ca), linear(cb), cell.tint[0]),
                height: 0.5,
            }
        }
        Extra::Stone | Extra::Mosaic => {
            let scale = p.count as f32;
            let cell = voronoi(u * scale, v * scale, p.count as i32, p.roughness, p.seed);
            let grout = edge_grout(cell.edge, p.mortar, p.smooth);
            let body = mix3(linear(ca), linear(cb), cell.tint[0]);
            // Cobbles are rounded, mosaic tiles are flat.
            let height = if kind == Extra::Stone {
                smoothstep(0.0, p.mortar + 0.25, cell.edge)
            } else {
                1.0 - grout
            };
            Texel {
                colour: mix3(body, linear(cc), grout),
                height,
            }
        }
        Extra::Cracks => {
            let scale = p.count as f32;
            let cell = voronoi(u * scale, v * scale, p.count as i32, p.roughness, p.seed);
            let width = p.mortar.max(0.005);
            let crack = 1.0 - smoothstep(0.0, width, cell.edge);
            let ground = mix3(linear(ca), linear(cc), cell.tint[0]);
            Texel {
                colour: mix3(ground, linear(cb), crack),
                height: smoothstep(0.0, width * 2.0, cell.edge),
            }
        }
        Extra::Dots => {
            let scale = p.count as f32;
            let cell = voronoi(u * scale, v * scale, p.count as i32, p.roughness, p.seed);
            let radius = p.mortar.max(0.02);
            let inner = (radius * (1.0 - p.smooth)).min(radius - 1e-4);
            let dot = 1.0 - smoothstep(inner, radius, cell.f1);
            Texel {
                colour: mix3(linear(cb), linear(ca), dot),
                height: 0.3 + 0.7 * dot,
            }
        }
        Extra::Magic => {
            // Blender's Magic texture on a flat picture. Its scale is 2 pi times a whole
            // number over 5, so every term of it repeats across the picture.
            let s = TAU * p.count as f32 / 5.0;
            let (cx, cy) = (u * s, v * s);
            let d = p.distortion;
            let depth = p.detail as i32;
            let mut x = ((cx + cy) * 5.0).sin();
            let mut y = ((-cx + cy) * 5.0).cos();
            let mut z = -((-cx - cy) * 5.0).cos();
            if depth > 0 {
                x *= d;
                y *= d;
                z *= d;
                y = -(x - y + z).cos();
                y *= d;
            }
            if depth > 1 {
                x = (x - y - z).cos();
                x *= d;
            }
            if depth > 2 {
                z = (-x - y - z).sin();
                z *= d;
            }
            if depth > 3 {
                x = -(-x + y - z).cos();
                x *= d;
            }
            if depth > 4 {
                y = -(-x + y + z).sin();
                y *= d;
            }
            if depth > 5 {
                y = -(-x + y + z).cos();
                y *= d;
            }
            if depth > 6 {
                x = (x + y + z).cos();
                x *= d;
            }
            if depth > 7 {
                z = (x + y - z).sin();
                z *= d;
            }
            if d != 0.0 {
                let twice = d * 2.0;
                x /= twice;
                y /= twice;
                z /= twice;
            }
            let colour = [
                (0.5 - x).clamp(0.0, 1.0),
                (0.5 - y).clamp(0.0, 1.0),
                (0.5 - z).clamp(0.0, 1.0),
            ];
            Texel {
                colour,
                height: (colour[0] + colour[1] + colour[2]) / 3.0,
            }
        }
        Extra::Gradient => {
            let n = p.count as f32;
            let (fx, fy) = ((u * n).fract(), (v * n).fract());
            let distance = (((fx - 0.5) * (fx - 0.5) + (fy - 0.5) * (fy - 0.5)).sqrt() * 2.0).min(1.0);
            let value = 1.0 - smoothstep(0.0, 1.0, distance);
            Texel {
                colour: mix3(linear(cb), linear(ca), value),
                height: value,
            }
        }
        Extra::Hex => {
            let columns = p.count as i32;
            // An even number of rows, so the sideways slide of every second row repeats.
            let rows = 2 * ((columns as f32 * 0.577_350_3).round() as i32).max(1);
            let x = u * columns as f32;
            let y = v * rows as f32 * HEX_ROW;
            let (i, j, edge) = hex_cell(x, y);
            let tint = (integer_noise((j.rem_euclid(rows) << 16) + i.rem_euclid(columns)) + p.bias)
                .clamp(0.0, 1.0);
            let grout = edge_grout(edge, p.mortar, p.smooth);
            let body = mix3(linear(ca), linear(cb), tint);
            Texel {
                colour: mix3(body, linear(cc), grout),
                height: 1.0 - grout,
            }
        }
        Extra::Herringbone => {
            let n = (p.count * 4) as i32;
            let (x, y) = (u * n as f32, v * n as f32);
            let (xi, yi) = (x.floor() as i32, y.floor() as i32);
            let (ox, oy, horizontal) = herringbone_brick(xi, yi);
            let (lx, ly) = (x - ox as f32, y - oy as f32);
            let (w, h) = if horizontal { (2.0, 1.0) } else { (1.0, 2.0) };
            let min_dist = lx.min(w - lx).min(ly).min(h - ly);
            let key = ((oy.rem_euclid(n) << 16) + ox.rem_euclid(n)) ^ if horizontal { 0 } else { 0x5a5a };
            let tint = (integer_noise(key) + p.bias).clamp(0.0, 1.0);
            let grout = edge_grout(min_dist, p.mortar, p.smooth);
            let body = mix3(linear(ca), linear(cb), tint);
            Texel {
                colour: mix3(body, linear(cc), grout),
                height: 1.0 - grout,
            }
        }
        Extra::Chevron => {
            let across = p.count as i32;
            let rows = 2 * across;
            let x = u * (2 * across) as f32;
            let y = v * rows as f32;
            // A zigzag, 45 degrees up and down, with bands running along it.
            let phase = x.rem_euclid(2.0);
            let fold = if phase < 1.0 { phase } else { 2.0 - phase };
            let z = y - fold;
            let band = z.floor() as i32;
            let ly = z - band as f32;
            // Every second band is slid by half a brick.
            let shifted = x + if band.rem_euclid(2) == 0 { 0.0 } else { 1.0 };
            let brick = (shifted / 2.0).floor() as i32;
            let lx = shifted - 2.0 * brick as f32;
            let min_dist = (ly.min(1.0 - ly) * 0.7071).min(lx.min(2.0 - lx));
            let key = (band.rem_euclid(rows) << 16) + brick.rem_euclid(across);
            let tint = (integer_noise(key) + p.bias).clamp(0.0, 1.0);
            let grout = edge_grout(min_dist, p.mortar, p.smooth);
            let body = mix3(linear(ca), linear(cb), tint);
            Texel {
                colour: mix3(body, linear(cc), grout),
                height: 1.0 - grout,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [f32; 3] = [1.0, 0.0, 0.0];
    const BLUE: [f32; 3] = [0.0, 0.0, 1.0];
    const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
    const BLACK: [f32; 3] = [0.0, 0.0, 0.0];

    fn params(count: u32) -> ExtraParams {
        ExtraParams {
            count,
            mortar: 0.06,
            smooth: 0.1,
            bias: 0.0,
            distortion: 0.0,
            detail: 2.0,
            roughness: 1.0,
            seed: 1,
            colour_a: RED,
            colour_b: BLUE,
            colour_c: WHITE,
        }
    }

    #[test]
    fn every_extra_has_a_name_that_finds_it_and_a_starting_recipe_inside_its_range() {
        for kind in Extra::ALL {
            assert_eq!(Extra::from_name(kind.name()), Some(kind));
            let recipe = Recipe::default_for(kind.name()).expect(kind.name());
            assert_eq!(recipe.pattern, kind.name());
            let (low, high) = kind.count_range();
            assert!((low..=high).contains(&recipe.count), "{}", kind.name());
        }
        assert_eq!(Extra::from_name("teapot"), None);
    }

    #[test]
    fn the_herringbone_fills_every_cell_with_whole_bricks_and_never_overlaps() {
        let n = 8;
        let mut counts = std::collections::HashMap::new();
        for y in 0..n {
            for x in 0..n {
                let (ox, oy, horizontal) = herringbone_brick(x, y);
                let cells = if horizontal {
                    [(ox, oy), (ox + 1, oy)]
                } else {
                    [(ox, oy), (ox, oy + 1)]
                };
                assert!(cells.contains(&(x, y)), "({x}, {y})");
                for (cx, cy) in cells {
                    assert_eq!(herringbone_brick(cx, cy), (ox, oy, horizontal));
                }
                *counts
                    .entry((ox.rem_euclid(n), oy.rem_euclid(n), horizontal))
                    .or_insert(0) += 1;
            }
        }
        assert!(counts.values().all(|count| *count == 2));
        assert_eq!(counts.len(), (n * n / 2) as usize);
    }

    #[test]
    fn a_hexagon_has_no_grout_at_its_middle_and_all_grout_halfway_to_the_next_one() {
        let hex = |u: f32, v: f32| sample(Extra::Hex, &params(6), u, v);
        // Six columns make six rows. The middle of the hexagon at the corner.
        let middle = hex(0.0, 0.0);
        assert!((middle.height - 1.0).abs() < 1e-6);
        // Halfway to its neighbour on the right: on the border.
        let border = hex(0.5 / 6.0, 0.0);
        assert!(border.height.abs() < 1e-6);
        assert!(border.colour.iter().all(|channel| (channel - 1.0).abs() < 1e-4));
        // The middle of a hexagon in the next row, slid half a hexagon.
        let next_row = hex(0.5 / 6.0, 1.0 / 6.0);
        assert!((next_row.height - 1.0).abs() < 1e-6);
    }

    #[test]
    fn stripes_run_from_valley_to_ridge_and_a_weave_crosses_over_and_under() {
        let stripes = ExtraParams {
            colour_a: BLACK,
            colour_b: WHITE,
            ..params(4)
        };
        assert!(sample(Extra::Stripes, &stripes, 0.0, 0.3).height.abs() < 1e-4);
        assert!((sample(Extra::Stripes, &stripes, 0.5 / 4.0, 0.3).height - 1.0).abs() < 1e-4);

        // Eight cells across: the middle of the first is a red thread on top, the
        // middle of the next a blue one.
        let weave = params(4);
        let first = sample(Extra::Weave, &weave, 0.5 / 8.0, 0.5 / 8.0);
        let second = sample(Extra::Weave, &weave, 1.5 / 8.0, 0.5 / 8.0);
        assert!((first.height - 1.0).abs() < 1e-4);
        assert!(first.colour[0] > 0.9 && first.colour[2] < 0.01);
        assert!(second.colour[2] > 0.9 && second.colour[0] < 0.01);
    }

    #[test]
    fn dots_sit_on_a_grid_when_not_random_and_cracks_are_a_thin_share_of_the_picture() {
        let dots = ExtraParams {
            roughness: 0.0,
            mortar: 0.3,
            ..params(4)
        };
        assert!((sample(Extra::Dots, &dots, 0.0, 0.0).height - 1.0).abs() < 1e-5);
        assert!((sample(Extra::Dots, &dots, 0.125, 0.125).height - 0.3).abs() < 1e-5);

        let cracks = ExtraParams {
            mortar: 0.05,
            roughness: 1.0,
            colour_a: WHITE,
            colour_b: BLACK,
            colour_c: WHITE,
            ..params(4)
        };
        let mut dark = 0;
        for y in 0..64 {
            for x in 0..64 {
                let texel = sample(
                    Extra::Cracks,
                    &cracks,
                    (x as f32 + 0.5) / 64.0,
                    (y as f32 + 0.5) / 64.0,
                );
                if texel.colour[0] < 0.5 {
                    dark += 1;
                }
            }
        }
        let share = dark as f32 / (64.0 * 64.0);
        assert!(share > 0.02 && share < 0.3, "{share}");
    }
}