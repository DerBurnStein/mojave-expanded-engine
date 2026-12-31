//! The tint of a face by the tone of its skin (face_tint.wesl) [design]. The game keeps one
//! light-skinned picture for the faces of most people and adds each person's offset to its stored
//! values (docs/spec-notes/actors.md §4). On a dark skin the picture's steps and the offset's then
//! weigh several times what they weigh on a light one: lids and lips stand out pale, brows are held
//! at black, and the face looks like a mask. With `NVF_FACE_TINT=1` the steps shrink with the tone
//! instead. The neck keeps the plain sum, so that it meets the body as before, and so do bodies,
//! hands and ghouls, whose pictures are their own.

use bevy::asset::{uuid_handle, Handle};
use bevy::log::info;
use bevy::shader::Shader;
use std::sync::OnceLock;

/// Embedded handle for `face_tint.wesl` (`nvf_assets::face_tint`).
pub const FACE_TINT_SHADER: Handle<Shader> = uuid_handle!("c2a4d1f7-6b3e-4c58-8f0a-91d57e2b6a43");

/// The shader def beside `FACEGEN_TINT`.
pub const FACE_TINT_DEF: &str = "NVF_FACE_TINT";

/// The environment variable that switches it on ([`enabled`]).
pub const FACE_TINT_ENV: &str = "NVF_FACE_TINT";

/// Whether this run has it (`NVF_FACE_TINT=1`, read once at the start; off by default until its
/// look is settled).
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var(FACE_TINT_ENV).is_ok_and(|v| v.trim() == "1");
        if on {
            info!("face tint: the steps of a face's picture and tint go by the tone of its skin ({FACE_TINT_ENV}=1)");
        }
        on
    })
}

/// How many values [`notes`] holds: the offset image's alpha in its first texels.
pub const NOTES: usize = 7;

/// The stored colour of hair as a share of its record's colour: the colour is drawn doubled
/// (actors.md §3) over pictures that are a little over a quarter of white in the mean [observed].
const HAIR_SHARE: f32 = 0.56;

/// The cheeks in the head's picture: left, top, right, bottom, as shares of it. Every head of the
/// game is laid out alike [observed].
const CHEEKS: [[f32; 4]; 2] = [[0.328, 0.400, 0.400, 0.512], [0.596, 0.400, 0.668, 0.512]];

/// What the shader needs to know of a person, from the offset image's planes (`rows` × `columns`,
/// the picture's bottom row first) and the hair's record colour: the offset's mean over the
/// cheeks, the hair's stored colour, and 1 for "a face". `None` for an image too small to hold it.
pub fn notes(planes: &[Vec<f32>; 3], rows: usize, columns: usize, hair: [u8; 3]) -> Option<[f32; NOTES]> {
    if columns < NOTES || rows == 0 || planes.iter().any(|p| p.len() < rows * columns) {
        return None;
    }
    let cell = |share: f32, n: usize| ((share * n as f32) as usize).min(n - 1);
    let mut sum = [0.0f32; 3];
    let mut count = 0.0f32;
    for [left, top, right, bottom] in CHEEKS {
        for y in cell(top, rows)..=cell(bottom, rows) {
            for x in cell(left, columns)..=cell(right, columns) {
                let i = (rows - 1 - y) * columns + x;
                for (s, plane) in sum.iter_mut().zip(planes) {
                    *s += plane[i];
                }
                count += 1.0;
            }
        }
    }
    let [r, g, b] = sum.map(|s| s / count);
    let [hr, hg, hb] = hair.map(|c| f32::from(c) * HAIR_SHARE);
    Some([r, g, b, hr, hg, hb, 1.0])
}

/// Whether the head whose offset file is `egt` has a face drawn from the picture of a light skin.
/// A ghoul's picture is its own, and its contrast is wounds.
pub fn takes(egt: &str) -> bool {
    !egt.rsplit(['\\', '/']).next().unwrap_or(egt).to_ascii_lowercase().contains("ghoul")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notes_hold_the_cheeks_mean_the_hair_and_the_mark() {
        let (rows, columns) = (64usize, 32usize);
        // Only the rows of the cheeks (0.4 to 0.512 down the picture, whose last row comes first
        // in the image) may count: upside down they would lie at 0.488 to 0.6.
        let plane = |cheek: f32| -> Vec<f32> {
            (0..rows * columns)
                .map(|i| {
                    let down = 1.0 - (i / columns) as f32 / (rows - 1) as f32;
                    if (0.38..0.54).contains(&down) { cheek } else { 99.0 }
                })
                .collect()
        };
        let got = notes(&[plane(-60.0), plane(-40.0), plane(5.0)], rows, columns, [100, 50, 0]).unwrap();
        for (g, w) in got.iter().zip([-60.0, -40.0, 5.0, 56.0, 28.0, 0.0, 1.0]) {
            assert!((g - w).abs() < 1e-3, "{got:?}");
        }
    }

    #[test]
    fn an_image_too_small_for_the_notes_has_none() {
        let planes = std::array::from_fn(|_| vec![0.0f32; 64]);
        assert!(notes(&planes, 16, 4, [0; 3]).is_none());
        assert!(notes(&planes, 16, 8, [0; 3]).is_none(), "planes shorter than the image");
        assert!(notes(&planes, 8, 8, [0; 3]).is_some());
    }

    #[test]
    fn ghouls_keep_the_plain_sum() {
        assert!(takes(r"meshes\characters\head\headhuman.egt") && takes("headfemale.egt") && takes(r"meshes\ghoultown\headold.egt"));
        assert!(!takes(r"meshes\characters\head\headghoul.egt") && !takes("meshes/characters/head/HeadGhoulFemale.egt"));
    }
}
