//! The face in the tone of the same person's body (face_tone.wesl) [design]. The game tints the
//! head and the body apart. Down at the neck the head's offset is the body's [observed, within 3
//! stored steps on eleven people], over the face it is not, and on dark people the face comes out
//! lighter and greyer than neck and hands. With `NVF_FACE_TONE=1`, only beside `NVF_FACE_TINT=1`, a
//! dark person's face takes the tone at its neck; one about as light as the picture keeps its own.
//! A body whose tint would leave it near black goes over to a very dark brown, the same as its
//! face, and faces and dark skins shine less.

use bevy::asset::{uuid_handle, Handle};
use bevy::log::info;
use bevy::shader::Shader;
use std::sync::OnceLock;

/// Embedded handle for `face_tone.wesl` (`nvf_assets::face_tone`).
pub const FACE_TONE_SHADER: Handle<Shader> = uuid_handle!("5b0c9e64-2f1d-4a7b-9d35-7e8a4c1f60d2");

/// The shader def beside `NVF_FACE_TINT`.
pub const FACE_TONE_DEF: &str = "NVF_FACE_TONE";

/// The environment variable that switches it on ([`enabled`]).
pub const FACE_TONE_ENV: &str = "NVF_FACE_TONE";

/// Whether this run has it (`NVF_FACE_TONE=1` beside [`crate::face_tint::enabled`], read once at
/// the start; off by default until its look is settled).
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::face_tint::enabled() && std::env::var(FACE_TONE_ENV).is_ok_and(|v| v.trim() == "1");
        if on {
            info!("face tone: a dark face takes the tone of its body's skin and shines less ({FACE_TONE_ENV}=1)");
        }
        on
    })
}

/// Bare skin at the neck in the head's picture (left, top, right, bottom, as shares of it): under
/// the chin, down to the open edge.
const NECK: [f32; 4] = [0.30, 0.93, 0.70, 0.99];

/// The offset over the neck, from the offset image's planes (`rows` × `columns`, the picture's
/// bottom row first): the alpha of the image's second row holds it. `None` for an image without one.
pub fn neck(planes: &[Vec<f32>; 3], rows: usize, columns: usize) -> Option<[f32; 3]> {
    if rows < 2 || columns < 3 || planes.iter().any(|p| p.len() < rows * columns) {
        return None;
    }
    let cell = |share: f32, n: usize| ((share * n as f32) as usize).min(n - 1);
    let [left, top, right, bottom] = NECK;
    Some(std::array::from_fn(|k| {
        let (mut sum, mut count) = (0.0f32, 0.0f32);
        for y in cell(top, rows)..=cell(bottom, rows) {
            for x in cell(left, columns)..=cell(right, columns) {
                sum += planes[k][(rows - 1 - y) * columns + x];
                count += 1.0;
            }
        }
        sum / count
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The picture's bottom row comes first in the image: upside down the neck would be the hair.
    #[test]
    fn the_neck_is_at_the_foot_of_the_picture() {
        let (rows, columns) = (64usize, 64usize);
        let plane = |neck: f32| -> Vec<f32> {
            (0..rows * columns).map(|i| if (rows - 1 - i / columns) as f32 / rows as f32 >= 0.9 { neck } else { 50.0 }).collect()
        };
        assert_eq!(neck(&[plane(-80.0), plane(-60.0), plane(-90.0)], rows, columns), Some([-80.0, -60.0, -90.0]));
        assert_eq!(neck(&[plane(0.0), plane(0.0), Vec::new()], rows, columns), None);
        assert_eq!(neck(&std::array::from_fn(|_| vec![0.0; 8]), 1, 8), None);
    }
}
