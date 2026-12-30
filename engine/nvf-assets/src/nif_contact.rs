//! [design] The torn contact edge between rigid models and the landscape: the mesh-terrain
//! blend's contact shape `edge` (nif_surface_blend.rs `ContactShape::Edge`; nif_contact.wesl;
//! docs/design/graphics-enhanced.md §3.14 "Torn edge"). Off by default: only blend materials
//! with that shape define [`CONTACT_EDGE_DEF`], and every other pipeline's shader is the text
//! it was before.
//!
//! The functions of the shader module are stated again below, on the CPU, for the tests.

use bevy::asset::uuid_handle;
use bevy::prelude::*;
use bevy::shader::Shader;

/// Embedded handle for `nif_contact.wesl` (`nvf_assets::nif_contact`).
pub const CONTACT_SHADER: Handle<Shader> = uuid_handle!("5b0d3f0e-6f0b-4d53-8a5e-9c3f27d1e4a6");
/// The shader definition of blend pipelines with the contact shape `edge`.
pub const CONTACT_EDGE_DEF: &str = "NVF_CONTACT_EDGE";
/// The module's source, for tests that compose or validate it.
pub const CONTACT_SOURCE: &str = include_str!("nif_contact.wesl");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nif_surface_blend::smoothstep;

    const REACH: f32 = 40.0;
    const RIM: f32 = 1.5;
    /// Lowest; highest against a steep face, elsewhere.
    const PILE: (f32, f32, f32) = (1.0, 17.0, 21.0);
    const RELIEF_MODEL: f32 = 6.0;
    const RELIEF_GROUND: f32 = 4.0;
    const SOFT: f32 = 0.7;
    const SOFT_LIMIT: f32 = 4.0;
    const DRIFT: (f32, f32) = (0.6, 1.1);
    const DRIFT_HEIGHTS: (f32, f32) = (6.0, 32.0);
    const DRIFT_STEP: f32 = 16.0;
    const DRIFT_MOST: f32 = 3.0;
    const SWEPT: f32 = 6.0;
    const DIRT: (f32, f32) = (10.0, 40.0);
    const DIRT_SHARE: f32 = 0.8;
    const LEAST: f32 = 0.01;
    const DEFAULT: Vec4 = Vec4::new(8.0, 1.0, 1.0, 0.0);

    /// terrain_macro.wesl `tm_noise2d_deriv`, the value alone.
    fn noise(p: Vec2) -> f32 {
        let hash = |x: u32| { let mut h = x ^ (x >> 16); h = h.wrapping_mul(0x85eb_ca6b); h ^= h >> 13; h = h.wrapping_mul(0xc2b2_ae35); h ^ (h >> 16) };
        let cell = |x: i32, y: i32| (hash((x as u32).wrapping_mul(73_856_093) ^ (y as u32).wrapping_mul(19_349_663) ^ 0x9e37_79b9) & 0x00ff_ffff) as f32 / 16_777_216.0;
        let (i, f) = (p.floor(), p - p.floor());
        let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        let (x, y) = (i.x as i32, i.y as i32);
        let (a, b, c, d) = (cell(x, y), cell(x + 1, y), cell(x, y + 1), cell(x + 1, y + 1));
        a + (b - a) * u.x + (c - a) * u.y + (a - b - c + d) * u.x * u.y
    }
    fn mix(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }
    fn spread(v: f32) -> f32 { smoothstep(0.22, 0.78, v) }

    #[derive(Clone, Copy, Debug)]
    struct Levels { pile: f32, drift: f32, dirt: f32, level: f32, height: f32 }

    fn levels(place: Vec2, above: f32, up: f32, controls: Vec4) -> Levels {
        let scale = controls.x * 0.125;
        if above >= REACH * scale { return Levels { pile: -1000.0, drift: -1000.0, dirt: 0.0, level: 0.0, height: 0.0 }; }
        let fine = noise(place * (1.0 / 12.0) + Vec2::new(3.7, 8.1));
        let bank = spread(0.5 * noise(place * (1.0 / 150.0)) + 0.32 * noise(place * (1.0 / 41.0) + Vec2::new(-5.3, 11.9)) + 0.18 * fine);
        let level = smoothstep(0.80, 0.94, up);
        let height = scale * mix(PILE.0, mix(PILE.1, PILE.2, smoothstep(0.35, 0.80, up)), bank * bank);
        let swept = scale * SWEPT * controls.w * level;
        let mut drift = -1000.0;
        if controls.y > 0.0 && level > 0.0 {
            let sand = spread(0.5 * noise(place * (1.0 / 260.0) + Vec2::new(21.3, -4.9)) + 0.32 * noise(place * (1.0 / 62.0) + Vec2::new(-13.1, 6.7)) + 0.18 * fine);
            let least = mix(DRIFT.0, DRIFT.1, smoothstep(DRIFT_HEIGHTS.0, DRIFT_HEIGHTS.1, above / scale));
            drift = (DRIFT_STEP * (0.5 * (sand + bank) - least - (1.0 - controls.y.min(1.0)) - (1.0 - level))).min(DRIFT_MOST) - swept;
        }
        let thin = 1.0 - (above / (scale * mix(DIRT.0, DIRT.1, bank))).clamp(0.0, 1.0);
        let dirt = DIRT_SHARE * controls.z.clamp(0.0, 1.0) * (1.0 - smoothstep(0.35, 0.75, up)) * thin * thin;
        Levels { pile: height - swept - above, drift, dirt, level, height }
    }
    fn soft(rise: f32, pixel: f32) -> f32 { (SOFT + rise + 0.25 * pixel).min(SOFT_LIMIT) }
    fn reach(l: Levels, above: f32, soft: f32) -> bool {
        let most = (l.pile.max(l.drift) + 0.5 * (RELIEF_MODEL + RELIEF_GROUND)).max(RIM - above);
        most > -soft || l.dirt > LEAST
    }
    fn share(l: Levels, above: f32, model: f32, ground: f32, soft: f32) -> f32 {
        let relief = RELIEF_MODEL * (0.5 - model) + RELIEF_GROUND * (ground - 0.5);
        let fill = (l.pile.max(l.drift) + relief).max(RIM - above);
        let dirt = l.dirt * (1.3 - model).clamp(0.0, 1.0);
        smoothstep(-soft, soft, fill).max(if l.dirt > LEAST { dirt } else { 0.0 })
    }
    fn normal_share(l: Levels, above: f32) -> f32 {
        mix(1.0 - smoothstep(0.25, 1.0, above / l.height.max(1.0)), 1.0, l.level)
    }
    fn contact_place(place: Vec2, normal: Vec3, above: f32) -> Vec2 {
        place - normal.truncate() * (above.clamp(0.0, 4.0 * REACH) / (1.0 + normal.z.max(0.0)))
    }
    fn contact_step(moved: Vec2, normal: Vec3, rise: f32) -> Vec2 {
        moved - normal.truncate() * (rise / (1.0 + normal.z.max(0.0)))
    }

    /// Places 7 units apart along a line far from the origin, as the Mojave's are.
    fn line(count: usize) -> impl Iterator<Item = Vec2> {
        (0..count).map(|i| Vec2::new(-70_000.0 + 7.0 * i as f32, 2_300.0 + 0.9 * i as f32))
    }
    /// The height at which the landscape's share falls below a half.
    fn border(place: Vec2, up: f32, controls: Vec4, model: f32, ground: f32) -> f32 {
        (0..400).map(|i| i as f32 * 0.1).find(|&d| share(levels(place, d, up, controls), d, model, ground, SOFT) < 0.5).unwrap_or(40.0)
    }
    const NO_DRIFT: Vec4 = Vec4::new(8.0, 0.0, 1.0, 0.0);
    const CLEAN: Vec4 = Vec4::new(8.0, 1.0, 1.0, 1.0);

    #[test]
    fn the_foot_is_covered_whatever_the_surfaces_heights_are() {
        for p in line(400) { for up in [0.0, 0.5, 1.0] { for model in [0.0, 0.5, 1.0] { for ground in [0.0, 1.0] {
            assert_eq!(share(levels(p, 0.0, up, DEFAULT), 0.0, model, ground, SOFT), 1.0, "at the ground {p:?}");
            assert!(share(levels(p, 1.0, up, DEFAULT), 1.0, model, ground, SOFT) > 0.5, "a hand's width of nothing would be the old hard line");
        }}}}
    }

    #[test]
    fn the_border_is_uneven_along_the_foot_and_narrow_across_it() {
        for (up, most) in [(0.0, PILE.1), (1.0, PILE.2)] {
            let heights: Vec<f32> = line(600).map(|p| border(p, up, NO_DRIFT, 0.5, 0.5)).collect();
            let (low, high) = heights.iter().fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
            assert!(low < 2.5 && high > 12.0, "from {low} to {high} units");
            assert!(high < most + 0.3, "no pile is higher than its limit: {high}");
            let mean = heights.iter().sum::<f32>() / heights.len() as f32;
            assert!((4.0..12.0).contains(&mean), "about as much as the even band: {mean}");
        }
        // Across: whole to none within the border's width on a flat face (an even 8-unit band
        // takes 8), at every place.
        for p in line(200) {
            let b = border(p, 1.0, NO_DRIFT, 0.5, 0.5);
            assert!(share(levels(p, b + 1.6, 1.0, NO_DRIFT), b + 1.6, 0.5, 0.5, SOFT) < 0.01);
        }
    }

    #[test]
    fn a_roads_lip_draws_no_line() {
        // From the shoulder's slope over the lip to the top, the pile goes on as it is.
        for p in line(200) {
            let pile = [0.8, 0.85, 0.9, 0.95, 1.0].map(|up| levels(p, 16.0, up, DEFAULT).height);
            assert!(pile.iter().all(|h| (h - pile[0]).abs() < 1e-4), "{pile:?}");
        }
    }

    #[test]
    fn cracks_fill_first_and_stones_stay_out() {
        let mut higher = 0;
        for p in line(300) {
            let (crack, stone) = (border(p, 1.0, NO_DRIFT, 0.0, 0.5), border(p, 1.0, NO_DRIFT, 1.0, 0.5));
            assert!(crack >= stone, "{crack} {stone}");
            if crack > stone + 3.0 { higher += 1; }
        }
        assert!(higher > 230, "the model's relief moves the border: {higher} of 300");
        let (gravel, sand) = line(300).map(|p| (border(p, 1.0, NO_DRIFT, 0.5, 1.0), border(p, 1.0, NO_DRIFT, 0.5, 0.0))).fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
        assert!(gravel > sand + 300.0 * 2.0, "and the ground's: {gravel} {sand}");
    }

    #[test]
    fn drifts_lie_in_patches_on_flat_tops_near_the_ground_only() {
        let covered = |above: f32, up: f32, controls: Vec4| {
            let places = (0..120).flat_map(|x| (0..120).map(move |y| Vec2::new(-69_000.0 + 23.0 * x as f32, 1_000.0 + 23.0 * y as f32)));
            places.filter(|&p| share(levels(p, above, up, controls), above, 0.5, 0.5, SOFT) > 0.5).count() as f32 / 14_400.0
        };
        let (low, top, high) = (covered(12.0, 1.0, DEFAULT), covered(18.0, 1.0, DEFAULT), covered(30.0, 1.0, DEFAULT));
        assert!((0.15..0.5).contains(&low), "beside the shoulder: {low}");
        assert!((0.04..0.35).contains(&top), "a road's top: {top}");
        assert!(high < top && high < 0.12, "fewer the higher: {high}");
        assert_eq!(covered(18.0, 0.7, DEFAULT), covered(18.0, 0.7, NO_DRIFT), "none on a slope, where the pile alone lies");
        assert!(covered(18.0, 1.0, NO_DRIFT) < top, "none with the drifts off");
        assert_eq!(covered(41.0, 1.0, DEFAULT), 0.0);
    }

    #[test]
    fn floors_and_pavements_hold_about_a_third() {
        let covered = |above: f32, controls: Vec4| {
            let places = (0..120).flat_map(|x| (0..120).map(move |y| Vec2::new(-69_000.0 + 23.0 * x as f32, 1_000.0 + 23.0 * y as f32)));
            places.filter(|&p| share(levels(p, above, 1.0, controls), above, 0.5, 0.5, SOFT) > 0.5).count() as f32 / 14_400.0
        };
        for above in [8.0, 12.0] {
            let part = covered(above, CLEAN) / covered(above, DEFAULT);
            assert!((0.2..0.45).contains(&part), "{above}: {part}");
        }
        assert!(covered(16.0, CLEAN) < 0.03, "none on a high floor");
        for p in line(200) {
            // Its walls and slopes, and the rim at the ground, are as on any other model.
            for (above, up) in [(6.0, 0.0), (12.0, 0.4), (3.0, 0.8)] {
                assert_eq!(levels(p, above, up, CLEAN).pile, levels(p, above, up, DEFAULT).pile);
                assert_eq!(levels(p, above, up, CLEAN).dirt, levels(p, above, up, DEFAULT).dirt);
            }
            assert_eq!(share(levels(p, 0.5, 1.0, CLEAN), 0.5, 1.0, 0.0, SOFT), 1.0);
        }
    }

    #[test]
    fn dirt_thins_out_up_steep_faces() {
        let mean = |above: f32, up: f32, controls: Vec4| line(500).map(|p| share(levels(p, above, up, controls), above, 0.5, 0.5, SOFT)).sum::<f32>() / 500.0;
        let wall = [8.0, 12.0, 16.0, 20.0, 26.0, 32.0].map(|d| mean(d, 0.0, DEFAULT));
        assert!(wall.windows(2).all(|w| w[1] < w[0]), "{wall:?}");
        assert!(wall[0] > 0.3 && wall[3] > 0.02 && wall[5] < 0.02, "{wall:?}");
        assert_eq!(mean(26.0, 1.0, NO_DRIFT), 0.0, "none on flat faces");
        assert_eq!(mean(20.0, 0.0, Vec4::new(8.0, 1.0, 0.0, 0.0)), 0.0, "none with the dirt off");
        // The model's low spots hold more of it.
        let l = levels(Vec2::new(-70_000.0, 2_300.0), 12.0, 0.0, DEFAULT);
        assert!(share(l, 12.0, 0.1, 0.5, SOFT) >= share(l, 12.0, 0.9, 0.5, SOFT));
    }

    #[test]
    fn the_early_answer_never_hides_a_share() {
        let mut stopped = 0;
        for p in line(150) { for i in -10..90 { for up in [0.0, 0.4, 0.7, 0.9, 1.0] { for pixel in [0.02, 1.0, 9.0] {
            let (above, s) = (i as f32 * 0.5, soft(0.5 * pixel, pixel));
            let l = levels(p, above, up, DEFAULT);
            if reach(l, above, s) { continue; }
            stopped += 1;
            for model in [0.0, 1.0] { for ground in [0.0, 1.0] { assert_eq!(share(l, above, model, ground, s), 0.0, "{p:?} {above} {up}"); } }
        }}}}
        assert!(stopped > 30_000, "most of the band needs no texture: {stopped}");
    }

    #[test]
    fn the_band_scales_every_height() {
        for p in line(100) {
            let (one, two) = (levels(p, 5.0, 0.0, DEFAULT), levels(p, 10.0, 0.0, Vec4::new(16.0, 1.0, 1.0, 0.0)));
            assert!((two.height - 2.0 * one.height).abs() < 1e-4 && (two.dirt - one.dirt).abs() < 1e-5);
        }
        assert_eq!(levels(Vec2::ZERO, 40.0, 0.0, DEFAULT).height, 0.0);
        assert!(levels(Vec2::ZERO, 40.0, 0.0, Vec4::new(16.0, 1.0, 1.0, 0.0)).height > 0.0);
    }

    #[test]
    fn the_ground_goes_on_up_a_face_at_its_own_size() {
        let p = Vec2::new(100.0, 50.0);
        assert_eq!(contact_place(p, Vec3::Z, 9.0), p, "a flat top reads straight down");
        // Up a wall that looks east, 9 units of height read 9 units of ground behind its foot.
        assert_eq!(contact_place(p, Vec3::X, 9.0), p - Vec2::new(9.0, 0.0));
        // On a slope of any steepness, a step along the face is as long on the ground.
        for degrees in [10.0f32, 35.0, 60.0, 85.0] {
            let (s, c) = degrees.to_radians().sin_cos();
            let normal = Vec3::new(s, 0.0, c);
            let moved = Vec2::new(-c, 0.0);
            let step = contact_step(moved, normal, s);
            assert!((step.length() - 1.0).abs() < 1e-5, "{degrees}: {}", step.length());
            assert!((contact_place(p + moved, normal, 2.0 + s) - contact_place(p, normal, 2.0) - step).length() < 1e-4);
        }
        assert_eq!(contact_place(p, Vec3::X, -3.0), p, "under the ground nothing moves");
        assert!(contact_place(p, Vec3::NEG_Z, 3.0).is_finite());
    }

    #[test]
    fn the_foots_normal_turns_from_the_grounds_to_the_models() {
        for p in line(50) {
            let (wall, top) = (levels(p, 0.0, 0.0, DEFAULT), levels(p, 0.0, 1.0, DEFAULT));
            assert_eq!(normal_share(wall, 0.0), 1.0);
            assert_eq!(normal_share(levels(p, 18.0, 0.0, DEFAULT), 18.0), 0.0);
            assert_eq!((normal_share(top, 0.0), normal_share(levels(p, 15.0, 1.0, DEFAULT), 15.0)), (1.0, 1.0), "drifts keep the ground's");
        }
    }

    /// The shader's constants are the ones above, and its text states the same formulas.
    #[test]
    fn the_shader_states_the_same_numbers_and_validates() {
        let source = CONTACT_SOURCE.replace("\r\n", "\n");
        for (name, value) in [("REACH", REACH), ("RIM", RIM), ("PILE_LOW", PILE.0), ("PILE_STEEP", PILE.1), ("PILE_HIGH", PILE.2), ("RELIEF_MODEL", RELIEF_MODEL), ("RELIEF_GROUND", RELIEF_GROUND), ("SOFT", SOFT), ("SOFT_LIMIT", SOFT_LIMIT), ("DRIFT_LOW", DRIFT.0), ("DRIFT_HIGH", DRIFT.1), ("DRIFT_FROM", DRIFT_HEIGHTS.0), ("DRIFT_TO", DRIFT_HEIGHTS.1), ("DRIFT_STEP", DRIFT_STEP), ("DRIFT_MOST", DRIFT_MOST), ("SWEPT", SWEPT), ("DIRT_LOW", DIRT.0), ("DIRT_HIGH", DIRT.1), ("DIRT_SHARE", DIRT_SHARE), ("LEAST", LEAST)] {
            let text = source.split(&format!("const CONTACT_{name}: f32 = ")).nth(1).unwrap_or_else(|| panic!("{name}")).split(';').next().unwrap();
            assert_eq!(text.parse::<f32>().unwrap(), value, "{name}");
        }
        assert_eq!(source.matches("\nconst ").count(), 20, "every constant is compared");
        for line in [
            "let bank = contact_spread(0.5 * tm_noise2d_deriv(place * (1.0 / 150.0)).x\n        + 0.32 * tm_noise2d_deriv(place * (1.0 / 41.0) + vec2<f32>(-5.3, 11.9)).x + 0.18 * fine);",
            "let sand = contact_spread(0.5 * tm_noise2d_deriv(place * (1.0 / 260.0) + vec2<f32>(21.3, -4.9)).x\n            + 0.32 * tm_noise2d_deriv(place * (1.0 / 62.0) + vec2<f32>(-13.1, 6.7)).x + 0.18 * fine);",
            "drift = min(CONTACT_DRIFT_STEP * (0.5 * (sand + bank) - least - (1.0 - min(controls.y, 1.0)) - (1.0 - level)), CONTACT_DRIFT_MOST) - swept;",
            "return ContactLevels(height - swept - above, drift, dirt, level, height);",
            "let highest = mix(CONTACT_PILE_STEEP, CONTACT_PILE_HIGH, smoothstep(0.35, 0.80, up));",
            "let height = scale * mix(CONTACT_PILE_LOW, highest, bank * bank);",
            "return min(CONTACT_SOFT + rise + 0.25 * pixel, CONTACT_SOFT_LIMIT);",
            "let fill = max(max(l.pile, l.drift) + relief, CONTACT_RIM - above);",
            "return max(smoothstep(-soft, soft, fill), select(0.0, dirt, l.dirt > CONTACT_LEAST));",
            "return place - normal.xy * (clamp(above, 0.0, 4.0 * CONTACT_REACH) / (1.0 + max(normal.z, 0.0)));",
        ] { assert!(source.contains(line), "{line}"); }
        // The one import is the macro module's noise; both are plain WGSL.
        let import = "import nvf_assets::terrain_macro::tm_noise2d_deriv;\n";
        assert_eq!(source.matches("import ").count(), 1);
        let whole = format!("{}\n{}", crate::terrain_macro::MACRO_SOURCE, source.replace(import, ""));
        let module = naga::front::wgsl::parse_str(&whole).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&whole)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&module).expect("validates");
    }
}
