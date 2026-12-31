//! The grain of cloth and leather that people wear: threads, small creases and wear, made by rule in
//! the shader (outfit_grain.wesl) in millimetres on the garment, in place of nif_material.wesl's
//! micro-grain, which has the wrong scale: its weave tilts the normal by some hundredths of a degree
//! and has threads of 5 to 13 mm (nvf-shader-tests `outfit_grain.rs`) [design]. Off unless
//! `NVF_OUTFIT_GRAIN=1`; part of the outfit shading, so under Physical lighting alone.

use crate::picture_size::{PictureSize, UNITS_PER_METRE};
use bevy::asset::{uuid_handle, Handle};
use bevy::log::info;
use bevy::shader::Shader;
use std::sync::OnceLock;

/// Embedded handle for `outfit_grain.wesl` (`nvf_assets::outfit_grain`).
pub const GRAIN_SHADER: Handle<Shader> = uuid_handle!("0c7f3a52-94be-4d1b-8a35-61d2e8b70f14");

/// The shader def of an outfit's main pass that has it.
pub const OUTFIT_GRAIN_DEF: &str = "NVF_OUTFIT_GRAIN";

/// The environment variable that switches it on ([`enabled`]).
pub const OUTFIT_GRAIN_ENV: &str = "NVF_OUTFIT_GRAIN";

/// Whether this run has it (`NVF_OUTFIT_GRAIN=1`, read once at the start; off by default until its
/// look is settled).
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var(OUTFIT_GRAIN_ENV).is_ok_and(|v| v.trim() == "1");
        if on {
            info!("clothes: threads, small creases and wear in millimetres ({OUTFIT_GRAIN_ENV}=1; seen with Physical lighting on)");
        }
        on
    })
}

/// One step of the packed size, mm, and how many steps each way has: 16.4 m at most.
const STEP_MM: f32 = 4.0;
const STEPS: f32 = 4096.0;

/// A garment's picture size in one number that an `f32` holds exactly: steps of 4 mm across, plus
/// 4096 times those down (`outfit_picture_size` in the WESL reads it back). Never 0, which means
/// that the size is not known.
pub fn lane(size: PictureSize) -> f32 {
    let steps = |units: f32| (units * (1000.0 / UNITS_PER_METRE) / STEP_MM).round().clamp(1.0, STEPS - 1.0);
    steps(size.across) + STEPS * steps(size.down)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the WESL's `outfit_picture_size`: mm across and down.
    fn read_back(lane: f32) -> [f32; 2] {
        let down = (lane / 4096.0).floor();
        [4.0 * (lane - 4096.0 * down), 4.0 * down]
    }

    #[test]
    fn a_size_comes_back_to_half_a_step() {
        for (across, down) in [(1920.0, 2028.0), (3663.0, 3525.0), (250.0, 9000.0), (16000.0, 131.0)] {
            let units = |mm: f32| mm * UNITS_PER_METRE / 1000.0;
            let [a, d] = read_back(lane(PictureSize { across: units(across), down: units(down) }));
            assert!((a - across).abs() <= 2.01 && (d - down).abs() <= 2.01, "{across} by {down} came back as {a} by {d}");
        }
    }

    #[test]
    fn strange_sizes_are_held_and_never_none() {
        assert_eq!(read_back(lane(PictureSize { across: 0.0, down: 1e9 })), [4.0, 16380.0]);
        assert_eq!(read_back(lane(PictureSize { across: 1e9, down: 0.0 })), [16380.0, 4.0]);
        assert_eq!(read_back(0.0), [0.0; 2], "not known");
    }
}
