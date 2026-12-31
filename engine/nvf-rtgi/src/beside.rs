//! How much of a room's own ambient light stays beside the traced bounce under Physical lighting [design]: the twin of
//! nvforever rtgi_volume.wesl `nvf_rtgi_physical` past its read (docs/design/rtgi-volume.md "Under Physical lighting").
//!
//! The hook takes the ambient down to a floor wherever the volume counts and adds the bounce. Far from the lamps, and
//! where surfaces are dark, the bounce is less than what was taken, and the surface gets darker than without the
//! volume. "Never darker" keeps as much of the ambient as holds the surface's luminance there. It looks at each
//! surface alone, so what the lamps light keeps its contrast to the rest.

use crate::vec3::{luminance, V3};

/// The share of `stock`, the ambient light on a surface, that stays beside `added`, the bounce on it: `floor` where the
/// bounce gives back at least what that takes away, all of it where there is no bounce, and between the two what holds
/// the luminance of `stock` (rtgi_volume.wesl `nvf_rtgi_kept`).
pub fn kept(stock: V3, added: V3, floor: f32) -> f32 {
    let own = luminance(stock.0);
    if own > 0.0 {
        floor.max(1.0 - luminance(added.0) / own)
    } else {
        floor
    }
}

/// The share of both lights on a surface, `stock` and `added` as for [`kept`], where the room keeps its own colour
/// (rtgi_volume.wesl `nvf_rtgi_both`): the light is this much of their sum. It is as bright as [`kept`] makes it (the
/// brighter of `stock` and of the floor with the bounce) and has the colour of the two lights together, where the floor
/// leaves the bounce's alone. 1 where there is one of them only, never more, and never less than 1 / (2 - floor).
pub fn both(stock: V3, added: V3, floor: f32) -> f32 {
    let (own, more) = (luminance(stock.0), luminance(added.0));
    if own + more > 0.0 {
        own.max(floor * own + more) / (own + more)
    } else {
        1.0
    }
}

/// The light on a surface in a room that keeps its own colour ([`both`]); `here` as in [`beside`].
pub fn beside_in_colour(stock: V3, added: V3, floor: f32, here: f32) -> V3 {
    if here <= 0.0 || here.is_nan() {
        return stock;
    }
    let lit = (stock + added) * both(stock, added, floor);
    V3(std::array::from_fn(|k| stock[k] * (1.0 - here) + lit[k] * here))
}

/// The light on a surface: `stock` and `added` as for [`kept`], `here` how far the volume counts at the place (0..1),
/// and whether the surface may get darker than `stock`. All of `stock` where nothing counts.
pub fn beside(stock: V3, added: V3, floor: f32, here: f32, never_darker: bool) -> V3 {
    if here <= 0.0 || here.is_nan() {
        return stock;
    }
    let share = if never_darker { kept(stock, added, floor) } else { floor };
    let lit = stock * share + added;
    V3(std::array::from_fn(|k| stock[k] * (1.0 - here) + lit[k] * here))
}

/// The light on a surface outdoors under Physical lighting, in the exterior window (rtgi_volume.wesl
/// `nvf_rtgi_sky_physical`). `stock` is the sky cube's light on it: the sky above and, for the share (1 - n_up) / 2 of
/// what the surface faces, one average ground below. Each has one source: the sky's part stays as far as the sky is
/// seen (`visible`, 0..1), and the average ground gives way by the weight with which `bounced`, the window's own
/// bounce, comes in: 1 - visible, raised to all of it by `open`. Never darker than `stock` ([`kept`]); `here` as in
/// [`beside`].
pub fn under_sky(stock: V3, bounced: V3, visible: f32, n_up: f32, open: f32, here: f32) -> V3 {
    let ground = (0.5 - 0.5 * n_up).clamp(0.0, 1.0);
    let weight = (1.0 - visible) * (1.0 - open) + open;
    beside(stock, bounced * weight, visible * (1.0 - ground) + (1.0 - weight) * ground, here, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gather::tests::{built, lamp, sides};
    use crate::scene::Material;
    use crate::{directions, gathered, GatherConfig, LightState, Reader, SolveConfig, SolvedVolume, Source};

    const FLOOR: f32 = 0.1;

    fn lum(v: V3) -> f32 {
        luminance(v.0)
    }

    /// Lights of many sizes and colours, from none to far above the ambient.
    fn lights() -> Vec<V3> {
        let mut out = vec![V3::ZERO];
        for size in [1e-4, 1e-3, 0.01, 0.05, 0.1, 0.3, 1.0, 8.0] {
            for colour in [[1.0, 1.0, 1.0], [1.0, 0.6, 0.2], [0.2, 0.4, 1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]] {
                out.push(V3(colour) * size);
            }
        }
        out
    }

    /// Outdoors nothing is darker than without the window, and nothing brighter than the brighter of the two accounts:
    /// the cube's light, or what is left of it with the bounce in.
    #[test]
    fn under_the_sky_nothing_gets_darker() {
        let stock = V3::new(0.3, 0.35, 0.5);
        for bounced in lights() {
            for (visible, open) in [0.0, 0.25, 0.5, 0.75, 1.0].into_iter().flat_map(|v| [0.0, 0.5, 1.0].map(|o| (v, o))) {
                for n_up in [-1.0, -0.5, 0.0, 0.5, 1.0] {
                    let light = under_sky(stock, bounced, visible, n_up, open, 1.0);
                    assert!(lum(light) >= lum(stock) * (1.0 - 1e-5), "{bounced:?}, {visible}, {n_up}, {open}");
                    let (ground, weight) = ((1.0 - n_up) / 2.0, (1.0 - visible) * (1.0 - open) + open);
                    let own = stock * (visible * (1.0 - ground) + (1.0 - weight) * ground) + bounced * weight;
                    assert!(lum(light) <= lum(stock).max(lum(own)) * (1.0 + 1e-5), "{bounced:?}, {visible}, {n_up}, {open}");
                }
            }
            assert_eq!(under_sky(stock, bounced, 0.3, 0.0, 1.0, 0.0), stock, "past the window's faces");
            for n_up in [-0.5, 0.0, 1.0] {
                assert_eq!(under_sky(stock, bounced, 1.0, n_up, 0.0, 1.0), stock, "in the open at openness 0: as it was");
            }
        }
    }

    /// A wall in an open field, where the traced ground is as bright as the cube's: the ground is in its light once.
    #[test]
    fn under_the_sky_the_ground_counts_once() {
        let half = V3::new(0.4, 0.4, 0.4);
        for open in [0.0, 0.5, 1.0] {
            let light = under_sky(half + half, half, 1.0, 0.0, open, 1.0);
            assert!((lum(light) - 0.8).abs() < 1e-6, "openness {open}: {light:?}");
        }
    }

    /// No surface is darker than without the volume, none brighter than the brighter of the two lights, and where the
    /// bounce gives back what the floor takes the light is that of the floor and the bounce, to the bit.
    #[test]
    fn never_darker_and_never_more_than_the_brighter() {
        let (mut bright, mut dim) = (0, 0);
        for stock in lights() {
            for added in lights() {
                for here in [0.2, 0.7, 1.0] {
                    let (plain, held) = (beside(stock, added, FLOOR, here, false), beside(stock, added, FLOOR, here, true));
                    let (own, most) = (lum(stock), lum(stock).max(lum(plain)));
                    assert!(lum(held) >= own * (1.0 - 1e-5), "{stock:?} {added:?} {here}: {held:?}");
                    assert!(lum(held) <= most * (1.0 + 1e-5), "{stock:?} {added:?} {here}: {held:?}, {plain:?}");
                    if lum(added) >= own {
                        assert_eq!(held, plain, "a lit surface is as it was");
                        bright += 1;
                    } else {
                        dim += 1;
                    }
                }
            }
        }
        assert!(bright > 100 && dim > 100);
    }

    /// Without a bounce, as in a cave without a lamp, and where no point counts, the light is the ambient's: as dark as
    /// without the volume, not brighter.
    #[test]
    fn no_bounce_is_the_ambient() {
        for stock in lights() {
            for here in [0.3, 1.0] {
                let held = beside(stock, V3::ZERO, FLOOR, here, true);
                assert!((held - stock).max_abs() <= 1e-6 * stock.max_abs(), "{stock:?}: {held:?}");
            }
            assert_eq!(beside(stock, V3([1.0; 3]), FLOOR, 0.0, true), stock);
            assert_eq!(beside(stock, V3([1.0; 3]), FLOOR, 0.0, false), stock);
        }
        assert_eq!(beside(V3::ZERO, V3([0.5; 3]), FLOOR, 1.0, true), V3([0.5; 3]), "no ambient: the bounce alone");
    }

    /// A colour's share of each channel in the whole of it.
    fn hue(v: V3) -> V3 {
        v * (1.0 / (v[0] + v[1] + v[2]))
    }

    /// In a room that keeps its own colour every surface is as bright as "never darker" makes it, so never darker than
    /// without the volume or than the floor with the bounce; one light alone is that light to the bit.
    #[test]
    fn in_colour_as_bright_as_never_darker() {
        for stock in lights() {
            for added in lights() {
                let share = both(stock, added, FLOOR);
                assert!((1.0 / (2.0 - FLOOR) - 1e-6..=1.0).contains(&share), "{stock:?} {added:?}: {share}");
                for here in [0.2, 0.7, 1.0] {
                    let (plain, held) = (beside(stock, added, FLOOR, here, false), beside(stock, added, FLOOR, here, true));
                    let light = beside_in_colour(stock, added, FLOOR, here);
                    assert!((lum(light) - lum(held)).abs() <= 1e-5 * lum(held), "{stock:?} {added:?} {here}: {light:?}, {held:?}");
                    assert!(lum(light) >= lum(plain).max(lum(stock)) * (1.0 - 1e-5), "{stock:?} {added:?} {here}: {light:?}, {plain:?}");
                }
            }
            assert_eq!(beside_in_colour(stock, V3::ZERO, FLOOR, 1.0), stock, "no bounce");
            assert_eq!(beside_in_colour(V3::ZERO, stock, FLOOR, 1.0), stock, "no light of the room's own");
            assert_eq!(beside_in_colour(stock, V3([1.0; 3]), FLOOR, 0.0), stock, "no point counts");
        }
    }

    /// A room of violet light with warm lamps: where the bounce is as strong as the room's own light the floor leaves a
    /// brown one, less blue than red. In colour it stays between the two, nearer to the violet than the floor's at
    /// every strength of the bounce, and it turns without a step.
    #[test]
    fn a_violet_room_stays_violet_beside_a_warm_lamp() {
        let (violet, warm) = (V3::new(0.030, 0.020, 0.050), V3::new(0.030, 0.018, 0.006));
        let off = |v: V3| (hue(v) - hue(violet)).max_abs();
        let (plain, light) = (beside(violet, warm, FLOOR, 1.0, false), beside_in_colour(violet, warm, FLOOR, 1.0));
        assert!(plain[2] < 0.5 * plain[0], "the fault: {plain:?}");
        assert!(light[2] > 0.9 * light[0], "{light:?}");
        let mut before = 0.0;
        for i in 1..400 {
            let added = warm * (i as f32 * 0.01);
            let (plain, light) = (beside(violet, added, FLOOR, 1.0, false), beside_in_colour(violet, added, FLOOR, 1.0));
            assert!(off(light) < off(plain), "{i}: {light:?}, {plain:?}");
            assert!((0.0..0.005).contains(&(off(light) - before)), "{i}: {} after {before}", off(light));
            before = off(light);
        }
        assert!(before < off(warm));
    }

    /// Where fewer points count, at the edges of walls, the light goes over to the room's own: in colour that way is
    /// less than two thirds as far as from the floor's light, in every channel's share.
    #[test]
    fn the_edges_of_walls_differ_less_in_colour() {
        let (violet, warm) = (V3::new(0.030, 0.020, 0.050), V3::new(0.030, 0.018, 0.006));
        for size in [0.5, 1.0, 2.0] {
            let (plain, light) = (beside(violet, warm * size, FLOOR, 1.0, false), beside_in_colour(violet, warm * size, FLOOR, 1.0));
            let (was, is) = (hue(plain) - hue(violet), hue(light) - hue(violet));
            assert!((0..3).all(|k| is[k].abs() <= was[k].abs() * 2.0 / 3.0 + 1e-6), "{size}: {is:?}, {was:?}");
        }
    }

    /// The light falls without a step as the bounce fades.
    #[test]
    fn it_has_no_step() {
        let stock = V3::new(0.04, 0.05, 0.07);
        let of = |i: i32| lum(beside(stock, V3::new(1.0, 0.7, 0.4) * (i as f32 * 1e-4), FLOOR, 1.0, true));
        let steps: Vec<f32> = (0..2000).map(|i| of(i + 1) - of(i)).collect();
        assert!(steps.iter().all(|s| (-1e-6..1.2e-4).contains(s)), "{steps:?}");
    }

    /// The floor of a long closed room with one lamp near its end and walls that reflect `albedo`, from the lamp's end
    /// to the other, per unit of the floor's albedo: the bounce, the light with the floor alone, and never darker.
    fn long_room(albedo: f32, ambient: V3) -> Vec<[f32; 3]> {
        let walls = Material { base: [albedo, albedo, albedo, 1.0], ..Material::default() };
        let world = built(sides(V3::ZERO, V3::new(800.0, 128.0, 128.0), walls, |_, _| true));
        let light = LightState { lamps: vec![lamp(V3::new(-650.0, 60.0, 0.0))], source: Source::Physical, ..LightState::default() };
        let config = GatherConfig { rays: 256, threads: 2, ..GatherConfig::default() };
        let places: Vec<[i32; 3]> = (-11..=11).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| [x, y, z]))).collect();
        let at: Vec<V3> = places.iter().map(|p| V3(p.map(|c| c as f32 * 64.0))).collect();
        let points = places.iter().copied().zip(gathered(&world, &light, &at, &directions(256), &config, &|| false).unwrap()).collect();
        let volume = SolvedVolume::of_points(&points, crate::Coverage::default(), &SolveConfig { gather: config, ..SolveConfig::default() }).unwrap();
        let (reader, up) = (Reader::new(&volume).unwrap(), V3::new(0.0, 1.0, 0.0));
        (-11..=11)
            .map(|x| {
                let added = reader.read(V3::new(x as f32 * 64.0, -128.0, 0.0), up, up).e();
                [added, beside(ambient, added, FLOOR, 1.0, false), beside(ambient, added, FLOOR, 1.0, true)].map(lum)
            })
            .collect()
    }

    /// In a room of dark walls and in one of light walls the end without a lamp has the ambient's light, which the floor
    /// alone leaves nearly black; the lamp's end of the light room is as it was, and far brighter than the other.
    #[test]
    fn a_long_room_with_a_lamp_at_its_end() {
        let ambient = V3::new(0.02, 0.022, 0.03);
        let own = lum(ambient);
        for albedo in [0.1, 0.4] {
            let floor = long_room(albedo, ambient);
            println!("reflecting {albedo}, ambient {own}: {floor:?}");
            assert!(floor.iter().all(|[_, plain, held]| *held >= own * 0.9999 && *held <= plain.max(own) * 1.0001), "{floor:?}");
            assert!(floor[22][1] < 0.2 * own && (floor[22][2] - own).abs() < 1e-3 * own, "{floor:?}");
        }
        let light = long_room(0.4, ambient);
        assert!(light[0][0] > 2.0 * own && light[0][2] == light[0][1] && light[0][2] > 3.0 * light[22][2], "{light:?}");
    }
}
