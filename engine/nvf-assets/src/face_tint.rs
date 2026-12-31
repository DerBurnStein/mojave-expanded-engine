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

/// Places of bare skin in the head's picture, each a box or two (left, top, right, bottom, as
/// shares of it): the cheeks, beside the cheeks, the temples, the jaw, the nose. Every head of the
/// game is laid out alike [observed].
const PLACES: [&[[f32; 4]]; 5] = [
    &[[0.328, 0.445, 0.400, 0.512], [0.596, 0.445, 0.668, 0.512]],
    &[[0.240, 0.440, 0.310, 0.540], [0.690, 0.440, 0.760, 0.540]],
    &[[0.240, 0.300, 0.300, 0.420], [0.700, 0.300, 0.760, 0.420]],
    &[[0.300, 0.580, 0.370, 0.680], [0.630, 0.580, 0.700, 0.680]],
    &[[0.470, 0.380, 0.530, 0.460]],
];

/// How far the cheeks may be from the middle one of the [`PLACES`], darker or lighter and in any
/// colour, and still count as the skin, in stored steps [design].
const MAKE_UP: f32 = 12.0;

/// What the shader needs to know of a person, from the offset image's planes (`rows` × `columns`,
/// the picture's bottom row first) and the hair's record colour: the offset over the skin, the
/// hair's stored colour, and 1 for "a face". `None` for an image too small to hold it.
///
/// The offset over the skin is its mean over the cheeks. Where that is more than [`MAKE_UP`] from
/// the middle one of the five [`PLACES`]' means in any colour, it is the middle ones, in all three
/// colours together: paint, make-up or a bruise is no skin tone, and one colour of it taken with
/// two of the skin's would be a hue that nobody has.
pub fn notes(planes: &[Vec<f32>; 3], rows: usize, columns: usize, hair: [u8; 3]) -> Option<[f32; NOTES]> {
    if columns < NOTES || rows == 0 || planes.iter().any(|p| p.len() < rows * columns) {
        return None;
    }
    let cell = |share: f32, n: usize| ((share * n as f32) as usize).min(n - 1);
    let mean = |plane: &[f32], place: &[[f32; 4]]| -> f32 {
        let (mut sum, mut count) = (0.0f32, 0.0f32);
        for &[left, top, right, bottom] in place {
            for y in cell(top, rows)..=cell(bottom, rows) {
                for x in cell(left, columns)..=cell(right, columns) {
                    sum += plane[(rows - 1 - y) * columns + x];
                    count += 1.0;
                }
            }
        }
        sum / count
    };
    let means: [[f32; 5]; 3] = std::array::from_fn(|k| PLACES.map(|place| mean(&planes[k], place)));
    let middle = means.map(|mut places| {
        places.sort_by(f32::total_cmp);
        places[2]
    });
    let cheeks = means.map(|places| places[0]);
    let painted = cheeks.iter().zip(middle).any(|(c, m)| (c - m).abs() > MAKE_UP);
    let [r, g, b] = if painted { middle } else { cheeks };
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
        // Only the rows of the cheeks (0.445 to 0.512 down the picture, whose last row comes first
        // in the image) may count: upside down they would lie at 0.488 to 0.555. Everything else is
        // a little darker: near enough for the cheeks to be the skin, and it would show in the mean.
        let plane = |cheek: f32| -> Vec<f32> {
            (0..rows * columns)
                .map(|i| {
                    let down = 1.0 - (i / columns) as f32 / (rows - 1) as f32;
                    if (0.42..0.53).contains(&down) { cheek } else { cheek - 10.0 }
                })
                .collect()
        };
        let got = notes(&[plane(-60.0), plane(-40.0), plane(5.0)], rows, columns, [100, 50, 0]).unwrap();
        for (g, w) in got.iter().zip([-60.0, -40.0, 5.0, 56.0, 28.0, 0.0, 1.0]) {
            assert!((g - w).abs() < 1e-3, "{got:?}");
        }
    }

    /// Cheeks much darker or lighter than the rest of the face, in one colour or in all, are paint,
    /// make-up or a bruise, and the rest of the face is the skin, in all three colours; cheeks a
    /// little darker or lighter than it are the skin themselves.
    #[test]
    fn paint_on_the_cheeks_is_no_skin_tone() {
        let (rows, columns) = (64usize, 64usize);
        let plane = |cheek: f32, rest: f32| -> Vec<f32> {
            (0..rows * columns)
                .map(|i| {
                    let (right, down) = ((i % columns) as f32 / columns as f32, (rows - 1 - i / columns) as f32 / rows as f32);
                    let on = (0.30..0.42).contains(&right) || (0.58..0.68).contains(&right);
                    if on && (0.38..0.53).contains(&down) { cheek } else { rest }
                })
                .collect()
        };
        let tone = |colours: [(f32, f32); 3]| notes(&colours.map(|(cheek, rest)| plane(cheek, rest)), rows, columns, [0; 3]).unwrap()[..3].to_vec();
        assert_eq!(tone([(-80.0, -20.0); 3]), [-20.0; 3], "dark make-up");
        assert_eq!(tone([(-20.0, -45.0); 3]), [-45.0; 3], "pale paint");
        assert_eq!(tone([(-30.0, -20.0); 3]), [-30.0; 3], "a little darker");
        assert_eq!(tone([(-10.0, -20.0); 3]), [-10.0; 3], "a little lighter");
        assert_eq!(tone([(10.0, -40.0), (-62.0, -58.0), (-70.0, -64.0)]), [-40.0, -58.0, -64.0], "red paint: no colour of it is kept");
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
