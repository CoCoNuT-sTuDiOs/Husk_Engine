//! The texture paint stroke in progress: from the mouse going down to it
//! coming up. The whole stroke is one undo step.

use std::sync::Arc;

use super::texture::ImageData;
use super::layers::{flatten, Layers};
use super::texture_paint::{Painter, Region};
use super::{material, mode, ObjectKind, RecoveringMutex, PROJECT};

/// The side of the picture made for an object that has none.
const NEW_SIDE: u32 = 1024;

struct Session {
    index: usize,
    image_id: u64,
    name: String,
    width: u32,
    height: u32,
    painter: Painter,
    /// None erases.
    colour: Option<[u8; 3]>,
    strength: f32,
    stack: Option<Layers>,
    target: usize,
    /// The flattened picture, kept up to date when there are layers.
    shown: Vec<u8>,
    /// Where the mouse was last, in screen pixels.
    last: Option<[f32; 2]>,
    painted: bool,
}

static SESSION: RecoveringMutex<Option<Session>> = RecoveringMutex::new(None);

/// What the renderer needs when a stroke begins.
pub struct Start {
    pub index: usize,
    pub image_id: u64,
    pub image: Arc<ImageData>,
    pub material: material::Material,
}

/// How a stroke ended.
pub enum End {
    Nothing,
    /// Nothing was painted, so the scene went back to how it was.
    Undone,
    Painted(usize, u64, Arc<ImageData>),
}
pub fn begin(colour: [u8; 3], strength: f32, erase: bool) -> Result<Start, String> {
    if mode::active_mode() != mode::ObjectMode::TexturePaint {
        return Err(String::from("Switch to Texture Paint mode first"));
    }
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return Err(String::from("There is no scene"));
    };
    let index = scene.active_object;
    let Some(object) = scene.objects.get(index) else {
        return Err(String::from("There is no active object"));
    };
    if object.locked {
        return Err(String::from("The object is locked"));
    }
    if object.kind != ObjectKind::Mesh {
        return Err(String::from("Only a mesh can be painted"));
    }
    let Some(mesh) = object.mesh.clone() else {
        return Err(String::from("The object has no shape to paint"));
    };
    let look = object.material;
    let (name, width, height, pixels, blank) = match look.image.and_then(|id| scene.image(id)) {
        Some(image) => (
            image.name.clone(),
            image.width,
            image.height,
            image.pixels.clone(),
            false,
        ),
        None => {
            // A new picture in the object's colour, so nothing changes shade.
            let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
            let tint = look.base_color;
            let pixel = [byte(tint[0]), byte(tint[1]), byte(tint[2]), 255];
            let pixels = pixel.repeat((NEW_SIDE * NEW_SIDE) as usize);
            (String::from("Paint"), NEW_SIDE, NEW_SIDE, pixels, true)
        }
    };
        let stack = scene.objects[index]
        .layers
        .clone()
        .filter(|s| Some(s.shown) == look.image);
    let target = stack.as_ref().map_or(0, |s| s.active.min(s.sheets.len()));
    if erase && target == 0 {
        return Err(String::from("Erasing works on a layer: press + Layer first"));
    }
    if let Some(s) = &stack {
        if target > 0 && !s.sheets[target - 1].visible {
            return Err(String::from("That layer is hidden: show it first"));
        }
    }
    let shown = pixels.clone();
    let pixels = match &stack {
        Some(s) => s.pixels_of(target).to_vec(),
        None => pixels,
    };
    let painter = Painter::new(&mesh, pixels, width, height, look.tiling, look.offset)?;
    let image = Arc::new(ImageData::from_rgba(&name, width, height, shown.clone())?);
    let image_id = scene.set_object_image(index, image.clone())?;
    if blank {
        scene.objects[index].material.base_color = [1.0, 1.0, 1.0];
    }
        if stack.is_some() {
        if let Some(kept) = scene.objects[index].layers.as_mut() {
            kept.shown = image_id;
        }
    }
    let material = scene.objects[index].material;
    drop(guard);
    *SESSION.lock().unwrap() = Some(Session {
        index,
        image_id,
        name,
        width,
        height,
        painter,
        colour: if erase { None } else { Some(colour) },
        strength,
        stack,
        target,
        shown,
        last: None,
        painted: false,
    });
    Ok(Start {
        index,
        image_id,
        image,
        material,
    })
}

/// The mouse moved to screen pixel `at`. Dabs are laid along the way. `place`
/// turns a screen point into the ball's centre, radius and the direction to
/// the viewer, all in the object's space. `show` is given each changed part.

/// The screen points to touch on the way to `at`.
pub fn points(at: [f32; 2], radius_pixels: f32) -> Vec<[f32; 2]> {
    let mut guard = SESSION.lock().unwrap();
    let Some(session) = guard.as_mut() else {
        return Vec::new();
    };
    if super::active_transform().0 != session.index {
        return Vec::new();
    }
    let from = session.last.unwrap_or(at);
    let length = ((at[0] - from[0]).powi(2) + (at[1] - from[1]).powi(2)).sqrt();
    let spacing = (radius_pixels * 0.2).max(1.0);
    let count = ((length / spacing).ceil() as usize).clamp(1, 200);
    session.last = Some(at);
    (1..=count)
        .map(|i| {
            let t = i as f32 / count as f32;
            [
                from[0] + (at[0] - from[0]) * t,
                from[1] + (at[1] - from[1]) * t,
            ]
        })
        .collect()
}

/// Paints the touches (the renderer is not held meanwhile) and returns the
/// squares that changed.
pub fn paint(touches: &[([f32; 3], f32, [f32; 3])]) -> Vec<Region> {
    let mut guard = SESSION.lock().unwrap();
    let Some(session) = guard.as_mut() else {
        return Vec::new();
    };
    let changed = session
        .painter
        .dab_many(touches, session.colour, session.strength);
    session.painted |= changed.is_some();
    let regions = session.painter.take_touched();
    if let Some(stack) = &session.stack {
        let mut parts: Vec<&[u8]> = Vec::new();
        parts.push(if session.target == 0 {
            &session.painter.pixels
        } else {
            &stack.base.pixels
        });
        for (i, sheet) in stack.sheets.iter().enumerate() {
            if sheet.visible {
                parts.push(if session.target == i + 1 {
                    &session.painter.pixels
                } else {
                    &sheet.image.pixels
                });
            }
        }
        for region in &regions {
            flatten(&mut session.shown, session.width, *region, &parts);
        }
    }
    regions
}

/// Hands the changed squares of the picture on screen to `show`.
pub fn upload(regions: &[Region], mut show: impl FnMut(usize, &[u8], Region)) {
    let guard = SESSION.lock().unwrap();
    let Some(session) = guard.as_ref() else {
        return;
    };
    let pixels = if session.stack.is_some() {
        &session.shown
    } else {
        &session.painter.pixels
    };
    for region in regions {
        show(session.index, pixels, *region);
    }
}

pub fn end() -> End {
    let Some(session) = SESSION.lock().unwrap().take() else {
        return End::Nothing;
    };
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return End::Nothing;
    };
    if scene.image(session.image_id).is_none() {
        return End::Nothing;
    }
    if !session.painted {
        scene.cancel_last_edit();
        return End::Undone;
    }
        let stack = scene
        .objects
        .get_mut(session.index)
        .and_then(|o| o.layers.as_mut())
        .filter(|_| session.stack.is_some());
    let picture = match stack {
        Some(stack) => {
            let Ok(part) = ImageData::from_rgba(
                &session.name,
                session.width,
                session.height,
                session.painter.pixels,
            ) else {
                return End::Nothing;
            };
            stack.set_pixels(session.target, Arc::new(part));
            session.shown
        }
        None => session.painter.pixels,
    };
    let Ok(image) = ImageData::from_rgba(&session.name, session.width, session.height, picture)
    else {
        return End::Nothing;
    };
    let image = Arc::new(image);
    if let Some(slot) = scene.images.iter_mut().find(|(id, _)| *id == session.image_id) {
        slot.1 = image.clone();
    }
    scene.revision += 1;
    End::Painted(session.index, session.image_id, image)
}