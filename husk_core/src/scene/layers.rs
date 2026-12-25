//! Paint layers: see-through sheets over an object's picture. The object wears
//! the flattened result, so drawing and export need nothing new.

use std::sync::Arc;

use super::texture::ImageData;
use super::texture_paint::{mix, Region};
use super::{ObjectKind, PROJECT};

pub const MAX_SHEETS: usize = 4;

#[derive(Clone)]
pub struct Layer {
    pub name: String,
    pub visible: bool,
    pub image: Arc<ImageData>,
}

#[derive(Clone)]
pub struct Layers {
    pub base: Arc<ImageData>,
    pub sheets: Vec<Layer>,
    /// What is painted: 0 is the picture itself, 1 the first sheet.
    pub active: usize,
    /// The id of the flattened picture. When the object wears another picture,
    /// these layers no longer apply.
    pub shown: u64,
}

impl Layers {
    pub fn pixels_of(&self, target: usize) -> &[u8] {
        match target.checked_sub(1).and_then(|i| self.sheets.get(i)) {
            Some(sheet) => &sheet.image.pixels,
            None => &self.base.pixels,
        }
    }

    pub fn set_pixels(&mut self, target: usize, image: Arc<ImageData>) {
        match target.checked_sub(1).and_then(|i| self.sheets.get_mut(i)) {
            Some(sheet) => sheet.image = image,
            None => self.base = image,
        }
    }
}

/// Writes `region` of `out`: the first of `parts` with the others over it.
pub fn flatten(out: &mut [u8], width: u32, region: Region, parts: &[&[u8]]) {
    for y in region.y..region.y + region.height {
        for x in region.x..region.x + region.width {
            let at = (y as usize * width as usize + x as usize) * 4;
            let mut pixel = [0u8; 4];
            pixel.copy_from_slice(&parts[0][at..at + 4]);
            for sheet in &parts[1..] {
                let alpha = sheet[at + 3];
                if alpha > 0 {
                    let colour = [sheet[at], sheet[at + 1], sheet[at + 2]];
                    pixel = mix(&pixel, Some(colour), alpha as f32 / 255.0);
                }
            }
            out[at..at + 4].copy_from_slice(&pixel);
        }
    }
}

/// Changes the active object's layers as one undo step.
pub fn edit(change: impl FnOnce(&mut Layers) -> Result<(), String>) -> Result<(), String> {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return Err(String::from("There is no scene"));
    };
    let index = scene.active_object;
    let Some(object) = scene.objects.get(index) else {
        return Err(String::from("There is no active object"));
    };
    if object.locked || object.kind != ObjectKind::Mesh {
        return Err(String::from("Layers need an unlocked mesh"));
    }
    let worn = object.material.image;
    let kept = object.layers.clone();
    let Some((id, image)) = worn.and_then(|id| scene.image(id).map(|i| (id, i.clone()))) else {
        return Err(String::from("Paint on the object once first"));
    };
    let mut stack = kept.filter(|s| s.shown == id).unwrap_or(Layers {
        base: image.clone(),
        sheets: Vec::new(),
        active: 0,
        shown: id,
    });
    change(&mut stack)?;
    let (width, height) = (stack.base.width, stack.base.height);
    let mut out = vec![0u8; stack.base.pixels.len()];
    let mut parts: Vec<&[u8]> = vec![&stack.base.pixels];
    parts.extend(
        stack
            .sheets
            .iter()
            .filter(|s| s.visible)
            .map(|s| s.image.pixels.as_slice()),
    );
    let all = Region {
        x: 0,
        y: 0,
        width,
        height,
    };
    flatten(&mut out, width, all, &parts);
    let flat = Arc::new(ImageData::from_rgba(&image.name, width, height, out)?);
    stack.shown = scene.set_object_image(index, flat)?;
    scene.objects[index].layers = Some(stack);
    Ok(())
}

pub fn add() -> Result<(), String> {
    edit(|stack| {
        if stack.sheets.len() >= MAX_SHEETS {
            return Err(format!("Husk allows {MAX_SHEETS} layers"));
        }
        let (width, height) = (stack.base.width, stack.base.height);
        let name = format!("Layer {}", stack.sheets.len() + 1);
        let clear = vec![0u8; stack.base.pixels.len()];
        let image = Arc::new(ImageData::from_rgba(&name, width, height, clear)?);
        stack.sheets.push(Layer {
            name,
            visible: true,
            image,
        });
        stack.active = stack.sheets.len();
        Ok(())
    })
}

pub fn toggle(target: usize) -> Result<(), String> {
    edit(|stack| {
        let sheet = target.checked_sub(1).and_then(|i| stack.sheets.get_mut(i));
        let Some(sheet) = sheet else {
            return Err(String::from("Choose a layer first"));
        };
        sheet.visible = !sheet.visible;
        Ok(())
    })
}

pub fn delete(target: usize) -> Result<(), String> {
    edit(|stack| {
        if target == 0 || target > stack.sheets.len() {
            return Err(String::from("Choose a layer first"));
        }
        stack.sheets.remove(target - 1);
        stack.active = target - 1;
        Ok(())
    })
}

pub fn select(target: usize) {
    let mut guard = PROJECT.lock().unwrap();
    let scene_index = guard.active_scene;
    let Some(scene) = guard.scenes.get_mut(scene_index) else {
        return;
    };
    let index = scene.active_object;
    if let Some(stack) = scene.objects.get_mut(index).and_then(|o| o.layers.as_mut()) {
        stack.active = target.min(stack.sheets.len());
    }
}

/// Names, which are visible, and which one is painted.
pub fn list() -> (Vec<String>, Vec<bool>, usize) {
    let mut names = vec![String::from("Picture")];
    let mut visible = vec![true];
    let guard = PROJECT.lock().unwrap();
    let stack = guard
        .scenes
        .get(guard.active_scene)
        .and_then(|scene| scene.objects.get(scene.active_object))
        .and_then(|o| o.layers.as_ref().filter(|s| o.material.image == Some(s.shown)));
    let mut active = 0;
    if let Some(stack) = stack {
        for sheet in &stack.sheets {
            names.push(sheet.name.clone());
            visible.push(sheet.visible);
        }
        active = stack.active;
    }
    (names, visible, active)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clear_sheet_shows_the_picture_and_a_solid_one_covers_it() {
        let base = [10, 20, 30, 255, 10, 20, 30, 255];
        let sheet = [0, 0, 0, 0, 200, 0, 0, 255];
        let mut out = [0u8; 8];
        let all = Region {
            x: 0,
            y: 0,
            width: 2,
            height: 1,
        };
        flatten(&mut out, 2, all, &[&base, &sheet]);
        assert_eq!(out, [10, 20, 30, 255, 200, 0, 0, 255]);
    }
}