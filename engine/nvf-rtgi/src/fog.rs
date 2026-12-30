//! A room's fog lit by the light that is in the room [design]: the twin of nvforever rtgi_volume.wesl `nvf_rtgi_fog`
//! (docs/design/rtgi-volume.md "The room's fog").
//!
//! A cell stores its fog as one colour, which is blended in by the distance alone: it is as bright in an unlit corner
//! as beside a lamp. Here the colour stays the cell's, as a tint, and only its brightness changes, by the light around
//! along the line of sight as the volume has it (C0, which a read without a normal gives).

use crate::vec3::{luminance, V3};
use crate::volume::{Reader, THIN};

/// How many places of a line of sight are read, evenly apart (rtgi_volume.wesl `NVF_RTGI_FOG_PLACES`).
pub const FOG_PLACES: usize = 6;

/// What the uniform gives the fog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogLook {
    /// The gain on the volume's bounce, the surfaces' own.
    pub gain: f32,
    /// How many times the cell's brightness the fog may get, 1 or more.
    pub most: f32,
    /// The part of the cell's brightness it keeps where there is no light around, 0 to 1: what the surfaces keep of
    /// the room's own ambient light there.
    pub least: f32,
}

/// How many times as bright as the cell's fog of `colour` is where the luminance of the light around is `around`: as
/// bright as that light where it is less than the fog's own, never darker than the cell's where it is more, and
/// brighter once it is above the colour's largest channel, up to `most`. So between `least` and `most` the fog, which
/// sends on what is around it, is never brighter than that. Fog without a colour stays without.
pub fn fog_times(colour: V3, around: f32, look: FogLook) -> f32 {
    let own = luminance(colour.0);
    if own.is_nan() || own <= 0.0 {
        return 1.0;
    }
    let peak = colour[0].max(colour[1]).max(colour[2]);
    (around / peak).max((around / own).min(1.0)).clamp(look.least, look.most)
}

/// The fog's colour for what is seen at `p` from `eye`, the fog of `colour` between `near` and `far` along the way: the
/// share of a room's fog grows evenly with the distance between the two, so every piece of the way there counts alike,
/// and `places` places are read in the middle of as many even pieces. Places where no point counts have no say; where
/// none has, or less than one in all, the colour goes over to the cell's.
pub fn lit_fog(volume: &Reader, colour: V3, [near, far]: [f32; 2], eye: V3, p: V3, look: FogLook, places: usize) -> V3 {
    let way = p - eye;
    let length = way.length();
    let (from, to) = (near.max(0.0), length.min(far));
    if to.is_nan() || to <= from {
        return colour;
    }
    let (mut light, mut counted) = (0.0, 0.0);
    for i in 0..places {
        let at = from + (to - from) * (i as f32 + 0.5) / places as f32;
        let read = volume.read_at(eye + way * (at / length), V3::ZERO);
        light += luminance(read.e().0);
        counted += (read.support / THIN).min(1.0);
    }
    if counted <= 0.0 {
        return colour;
    }
    let times = fog_times(colour, look.gain * light / counted, look);
    colour * (1.0 + (times - 1.0) * counted.min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gather::tests::{built, sides};
    use crate::scene::Material;
    use crate::volume::tests::{even, field, volume};
    use crate::{directions, gathered, GatherConfig, LightState, SolveConfig, SolvedVolume, Source};

    /// A made-up fog, brownish.
    const COLOUR: V3 = V3([0.030, 0.024, 0.015]);
    const LOOK: FogLook = FogLook { gain: 1.0, most: 4.0, least: 0.045 };
    /// From the eye on, and no end to the fog's growth within these rooms.
    const ALL: [f32; 2] = [0.0, 1e6];

    fn lum(v: V3) -> f32 {
        luminance(v.0)
    }

    /// Without light the least is left, in much light the most; never darker than the cell's where the light around is
    /// as bright as its fog; never brighter than that light but for the least; no step, and it only grows with the light.
    #[test]
    fn the_brightness_follows_the_light_around() {
        for colour in [COLOUR, V3([0.02; 3]), V3::new(0.0, 0.0, 0.3), V3::new(0.9, 0.1, 0.0)] {
            let own = lum(colour);
            assert_eq!(fog_times(colour, 0.0, LOOK), LOOK.least);
            assert_eq!(fog_times(colour, 1e3, LOOK), LOOK.most);
            assert!((fog_times(colour, own * 1.0001, LOOK) - 1.0).abs() < 1e-3);
            let of = |i: u32| fog_times(colour, own * i as f32 * 0.01, LOOK);
            for i in 0..6000 {
                let (now, next, around) = (of(i), of(i + 1), own * i as f32 * 0.01);
                assert!(now <= next && next - now <= 0.0101, "{colour:?}, {i}: {now}, {next}");
                assert!(now == LOOK.least || now * own <= around * 1.0001, "{colour:?}, {i}: brighter than the light around");
                assert!(i < 101 || now >= 1.0, "{colour:?}, {i}: darker than the cell's in more light than its own");
            }
        }
        assert_eq!(fog_times(V3::ZERO, 5.0, LOOK), 1.0, "black fog stays black");
        let only_darker = FogLook { most: 1.0, ..LOOK };
        assert!((0..500).all(|i| fog_times(COLOUR, i as f32 * 0.01, only_darker) <= 1.0));
    }

    /// The same light everywhere is the light of every line, however long; the colour keeps its hue; outside the volume
    /// and before the fog begins it is the cell's to the bit, and a place that does not count takes nothing away.
    #[test]
    fn an_even_light_and_none() {
        let around = V3([0.05; 3]);
        let room = volume(&field([0, 0, 0], [16, 3, 3], |_| Some(even(around.0))));
        let reader = Reader::new(&room).unwrap();
        let (eye, along) = (V3::new(10.0, 64.0, 64.0), |x: f32| V3::new(10.0 + x, 64.0, 64.0));
        let want = COLOUR * fog_times(COLOUR, 0.05, LOOK);
        for x in [1.0, 40.0, 333.0, 940.0] {
            let fog = lit_fog(&reader, COLOUR, ALL, eye, along(x), LOOK, FOG_PLACES);
            assert!((fog - want).max_abs() < 1e-3 * want.max_abs(), "{x}: {fog:?}, not {want:?}");
            assert!((fog[0] / fog[2] - COLOUR[0] / COLOUR[2]).abs() < 1e-3);
        }
        assert_eq!(lit_fog(&reader, COLOUR, [50.0, 900.0], eye, along(50.0), LOOK, FOG_PLACES), COLOUR, "before the fog begins");
        let away = V3::new(0.0, 5000.0, 0.0);
        assert_eq!(lit_fog(&reader, COLOUR, ALL, away, away + V3::new(300.0, 0.0, 0.0), LOOK, FOG_PLACES), COLOUR, "outside the volume");

        // The upper half of the room is rock: no point counts there, and it does not darken the line that crosses it.
        let half = volume(&field([0, 0, 0], [16, 3, 3], |p| (p[0] < 8).then(|| even(around.0))));
        let reader = Reader::new(&half).unwrap();
        let fog = lit_fog(&reader, COLOUR, ALL, eye, along(940.0), LOOK, FOG_PLACES);
        assert!((fog - want).max_abs() < 0.02 * want.max_abs(), "{fog:?}, not {want:?}");
    }

    /// The volume of a long closed room, 1,600 by 256 by 256, without a lamp.
    fn dark_room() -> SolvedVolume {
        let walls = Material { base: [0.4, 0.4, 0.4, 1.0], ..Material::default() };
        let world = built(sides(V3::ZERO, V3::new(800.0, 128.0, 128.0), walls, |_, _| true));
        let light = LightState { source: Source::Physical, ..LightState::default() };
        let config = GatherConfig { rays: 64, threads: 2, ..GatherConfig::default() };
        let places: Vec<[i32; 3]> = (-12..=12).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| [x, y, z]))).collect();
        let at: Vec<V3> = places.iter().map(|p| V3(p.map(|c| c as f32 * 64.0))).collect();
        let points = places.iter().copied().zip(gathered(&world, &light, &at, &directions(64), &config, &|| false).unwrap()).collect();
        SolvedVolume::of_points(&points, crate::Coverage::default(), &SolveConfig { gather: config, ..SolveConfig::default() }).unwrap()
    }

    /// A dark room's fog does not glow: only the least is left of it, at every distance.
    #[test]
    fn a_dark_room_stays_dark() {
        let room = dark_room();
        let reader = Reader::new(&room).unwrap();
        for x in 1..150 {
            let fog = lit_fog(&reader, COLOUR, ALL, V3::new(-700.0, 0.0, 0.0), V3::new(-700.0 + 10.0 * x as f32, 0.0, 0.0), LOOK, FOG_PLACES);
            assert!((fog - COLOUR * LOOK.least).max_abs() < 1e-7, "{x}: {fog:?}");
        }
    }

    /// In a long room with one lamp near its end, a made-up light that falls to a half `width` away from it: the few
    /// places are close to very many, wherever the eye and what it sees are, also with the lamp between the two; and
    /// what is between them has no step, neither as the eye moves nor as what it sees does, by which fog would flicker
    /// or show bands. The fog at the lamp is far brighter than the fog at the other end.
    #[test]
    fn few_places_are_enough_and_nothing_jumps() {
        // No limits, and a colour that every light here is more than: the light itself is compared.
        let look = FogLook { gain: 1.0, most: 1e9, least: 0.0 };
        let thin = V3([1e-6; 3]);
        for (width, off) in [(100.0f32, 0.3), (150.0, 0.12), (250.0, 0.04)] {
            let room = volume(&field([-3, 0, 0], [28, 3, 3], |p| Some(even([0.5 / (1.0 + (p[0] as f32 * 64.0 / width).powi(2)); 3]))));
            let reader = Reader::new(&room).unwrap();
            let of = |eye: i32, to: i32, places: usize| {
                let [eye, to] = [eye, to].map(|x| V3::new(x as f32, 64.0, 64.0));
                lum(lit_fog(&reader, thin, ALL, eye, to, look, places))
            };
            let ratio = |eye: i32, to: i32| of(eye, to, FOG_PLACES) / of(eye, to, 256);
            let (mut worst, mut step) = (0.0f32, 0.0f32);
            for still in (-120i32..=1400).step_by(152) {
                for swapped in [false, true] {
                    let mut last = None::<f32>;
                    for moving in (-120i32..=1400).step_by(4) {
                        if (moving - still).abs() < 8 {
                            last = None;
                            continue;
                        }
                        let now = if swapped { ratio(moving, still) } else { ratio(still, moving) };
                        worst = worst.max((now - 1.0).abs());
                        step = step.max(last.map_or(0.0, |l| (now - l).abs()));
                        last = Some(now);
                    }
                }
            }
            println!("a light {width} wide: at most {worst:.3} off, {step:.4} from one place to the next, 4 units on");
            assert!(worst < off, "a light {width} wide: {worst} off");
            assert!(step < 0.03, "a light {width} wide: a step of {step}");
            let (lit, dark) = (of(-100, 200, FOG_PLACES), of(1400, 1100, FOG_PLACES));
            assert!(lit > 5.0 * dark, "{lit}, {dark}");
        }
    }
}
