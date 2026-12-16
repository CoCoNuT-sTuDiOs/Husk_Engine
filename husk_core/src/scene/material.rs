
/* How an object's surface looks: its colour and how rough or metallic it
is. The scene owns it; the renderer only keeps a GPU-side copy.
  */

/// How an object's surface looks: its colour and how rough or metallic it
/// is. The scene owns it; the renderer only keeps a GPU-side copy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Red, green and blue, each from 0 to 1.
    pub base_color: [f32; 3],
    /// 0 is mirror-smooth, 1 is fully rough.
    pub roughness: f32,
    /// 0 is a non-metal, 1 is a metal.
    pub metalness: f32,
    /// The image on the base colour: the id of one of the scene's images
    /// (`Scene::images`), or None for no image. The base colour then tints
    /// it (white shows the image as it is).
    pub image: Option<u64>,
    /// How many times the image repeats across the 0 to 1 square of the
    /// texture coordinates, along u and along v.
    pub tiling: [f32; 2],
    /// How far the image is slid, in units of the texture coordinates.
    pub offset: [f32; 2],
    /// The picture on each extra map (an id in the scene's list of images), in the
    /// order of `MapKind::ALL`. All the maps share the mapping above.
    pub maps: [Option<u64>; 5],
    /// How strong the normal map is: 0 flattens it, 1 is as drawn, up to 4.
    pub normal_strength: f32,
    /// The colour the surface gives off by itself (linear red, green, blue), up to
    /// 16. An emissive map multiplies it.
    pub emissive: [f32; 3],
}

impl Default for Material {
    /// Husk orange with the renderer's usual finish: the look the loaded
    /// model has always had.
    fn default() -> Self {
        Material {
            base_color: [0.976, 0.451, 0.086],
            roughness: 0.4,
            metalness: 0.2,
            image: None,
            tiling: [1.0, 1.0],
            offset: [0.0, 0.0],
            maps: [None; 5],
            normal_strength: 1.0,
            emissive:[0.0; 3],
        }
    }
}

/// The extra pictures a material can have besides the one on its base colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapKind {
    /// Bumps, as a direction for each point (tangent space, green up the picture).
    Normal,
    /// How rough each point is, read from the green channel (a grey picture works).
    Roughness,
    /// How metallic each point is, read from the blue channel (a grey picture works).
    Metalness,
    /// How much ambient light reaches each point, read from the red channel.
    Occlusion,
    /// The colour each point gives off by itself.
    Emissive,
}

impl MapKind {
    /// Every kind, in the order of `Material::maps`.
    pub const ALL: [MapKind; 5] = [
        MapKind::Normal,
        MapKind::Roughness,
        MapKind::Metalness,
        MapKind::Occlusion,
        MapKind::Emissive,
    ];

    /// The place of this kind in `Material::maps`.
    pub fn slot(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            MapKind::Normal => "normal",
            MapKind::Roughness => "roughness",
            MapKind::Metalness => "metalness",
            MapKind::Occlusion => "occlusion",
            MapKind::Emissive => "emissive",
        }
    }

    pub fn from_name(name: &str) -> Option<MapKind> {
        MapKind::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// Whether the picture holds colours (sRGB) rather than numbers. Only the
    /// emissive map does.
    pub fn is_colour(self) -> bool {
        matches!(self, MapKind::Emissive)
    }
}

/// The most a texture may be repeated or slid: far more than anyone needs,
/// and it keeps the numbers sane.
pub const MAPPING_LIMIT: f32 = 100.0;

/// Both numbers held between -`MAPPING_LIMIT` and `MAPPING_LIMIT`; one that is
/// not a number becomes `fallback`.
fn held_pair(value: [f32; 2], fallback: f32) -> [f32; 2] {
    value.map(|v| {
        if v.is_finite() {
            v.clamp(-MAPPING_LIMIT, MAPPING_LIMIT)
        } else {
            fallback
        }
    })
}

impl Material {
/// The same material with every value held inside its range.
    pub fn clamped(self) -> Material {
        Material {
            base_color: self.base_color.map(|c| c.clamp(0.0, 1.0)),
            roughness: self.roughness.clamp(0.0, 1.0),
            metalness: self.metalness.clamp(0.0, 1.0),
            image: self.image,
            tiling: held_pair(self.tiling, 1.0),
            offset: held_pair(self.offset, 0.0),
            maps: self.maps,
            normal_strength: if self.normal_strength.is_finite() {
                self.normal_strength.clamp(0.0, 4.0)
            } else {
                1.0
            },
            emissive: self
                .emissive
                .map(|c| if c.is_finite() { c.clamp(0.0, 16.0) } else { 0.0 }),
        }
    }


    /// The emissive colour and the strength of the normal map as the shader reads
    /// them: red, green, blue, then the strength, which is 0 for a material that has
    /// no normal map.
    pub fn emission_values(&self) -> [f32; 4] {
        let strength = if self.maps[MapKind::Normal.slot()].is_some() {
            self.normal_strength
        } else {
            0.0
        };
        [self.emissive[0], self.emissive[1], self.emissive[2], strength]
    }

    /// The mapping of the image as the shader reads it: the tiling along u and
    /// v, then the offset along u and v.
    pub fn texture_values(&self) -> [f32; 4] {
        [self.tiling[0], self.tiling[1], self.offset[0], self.offset[1]]
    }

    /// The four values the shader reads: roughness, metalness and two
    /// that are not used yet.
    pub fn shader_values(&self) -> [f32; 4] {
        [self.roughness, self.metalness, 0.0, 0.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::renderer::OBJECT_COLORS;

    #[test]
    fn the_extra_maps_start_empty_and_are_held_inside_their_range() {
        let plain = Material::default();
        assert_eq!(plain.maps, [None; 5]);
        assert_eq!(plain.normal_strength, 1.0);
        assert_eq!(plain.emissive, [0.0; 3]);
        // No normal map: the shader gets strength 0 whatever the number says.
        assert_eq!(plain.emission_values(), [0.0, 0.0, 0.0, 0.0]);
        let mut mapped = Material {
            normal_strength: 2.0,
            emissive: [1.0, 0.5, 0.25],
            ..plain
        };
        mapped.maps[MapKind::Normal.slot()] = Some(3);
        assert_eq!(mapped.emission_values(), [1.0, 0.5, 0.25, 2.0]);
        let wild = Material {
            normal_strength: 99.0,
            emissive: [-1.0, f32::NAN, 100.0],
            ..Material::default()
        }
        .clamped();
        assert_eq!(wild.normal_strength, 4.0);
        assert_eq!(wild.emissive, [0.0, 0.0, 16.0]);
        let broken = Material {
            normal_strength: f32::NAN,
            ..Material::default()
        }
        .clamped();
        assert_eq!(broken.normal_strength, 1.0);
        // The ids of the maps come through the clamp unchanged.
        assert_eq!(mapped.clamped().maps, mapped.maps);
        for kind in MapKind::ALL {
            assert_eq!(MapKind::from_name(kind.name()), Some(kind));
            assert_eq!(MapKind::ALL[kind.slot()], kind);
        }
        assert_eq!(MapKind::from_name("bump"), None);
        assert!(MapKind::Emissive.is_colour() && !MapKind::Normal.is_colour());
    }

    #[test]
    fn the_default_is_the_look_the_loaded_model_always_had() {
        let m = Material::default();
        // The renderer's first palette colour, and its fixed finish.
        assert_eq!(m.base_color, [OBJECT_COLORS[0][0], OBJECT_COLORS[0][1], OBJECT_COLORS[0][2]]);
        assert_eq!(m.shader_values(), [0.4, 0.2, 0.0, 0.0]);
    }

    #[test]
    fn a_texture_mapping_is_held_inside_its_range_and_bad_numbers_fall_back() {
        let wild = Material {
            tiling: [500.0, f32::NAN],
            offset: [f32::INFINITY, -500.0],
            ..Material::default()
        };
        let held = wild.clamped();
        assert_eq!(held.tiling, [100.0, 1.0]);
        assert_eq!(held.offset, [0.0, -100.0]);
        assert_eq!(held.image, None);

        assert_eq!(Material::default().texture_values(), [1.0, 1.0, 0.0, 0.0]);
        let mapped = Material {
            tiling: [2.0, 3.0],
            offset: [0.25, -0.5],
            image: Some(4),
            ..Material::default()
        };
        assert_eq!(mapped.texture_values(), [2.0, 3.0, 0.25, -0.5]);
        // Good numbers and the image id come through the clamp unchanged.
        assert_eq!(mapped.clamped(), mapped);
    }

    #[test]
    fn clamped_holds_every_value_in_range_and_leaves_good_ones_alone() {
        let wild = Material {
            base_color: [-0.5, 0.5, 2.0],
            roughness: 3.0,
            metalness: -1.0,
            ..Material::default()
        };
        let held = wild.clamped();
        assert_eq!(held.base_color, [0.0, 0.5, 1.0]);
        assert_eq!(held.roughness, 1.0);
        assert_eq!(held.metalness, 0.0);

        let fine = Material::default();
        assert_eq!(fine.clamped(), fine);
    }
}