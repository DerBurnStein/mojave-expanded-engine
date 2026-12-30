//! More than one bounce ([design]; Kernel::fed, nvf-rtgi's `fed_gathered`): rounds on made-up scenes, each point held
//! against the CPU's after the same rounds, both fed the CPU's last volume; then a furnace that is fed its own.
//! - The display fixtures' rooms in the display and the physical light, 3 rounds: C0 to Cz within [`APART`] of the CPU's.
//! - A volume without light: the bits of the kernel that is not fed.
//! - A furnace (a closed box that sends out 1 and reflects `a`) fed by the GPU's own rounds: within 3 % of 1 / (1 - a)
//!   after 24 of them, no point above it by more than 0.5 %.
//! - A room's entry of [`FURTHER`] bounces after the first against the CPU's own: the same places, and of the volumes'
//!   numbers 95 % within 1 % and all within 5 % of the mean light. One of none has the bits of waves without the kernel.

use crate::fixtures::{room, rooms, v, Fixture, Parts};
use crate::gpu::Gpu;
use crate::texture::{atlas, half, halves, TEXEL};
use nvf_rtgi::{directions, fed_gathered, gathered, prepare, Coverage, GatherConfig, LightState, Material, Moments, Place, PreparedScene, Reader, SceneLimits, Seeds, SolveConfig, SolvedVolume, Source, V3};
use nvf_rtgi_live::{enter, probes_of, read_back, Budget, Config, CpuWaves, Entered, EntryConfig, Kernel, Last, Live, PackedLight, Placed, Points, Poll, Room, Tables, Target, WgpuWaves};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, String>;

/// Of a moment of the GPU's from the CPU's: that of the fixtures' light, and as much again for the fed part.
const APART: f32 = 1e-3;
const SPACING: f32 = 64.0;
/// Of a room's entry.
const FURTHER: u32 = 3;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Points of a grid in a box, all of them in the air of [`room`]'s and [`rooms`]' boxes.
fn places() -> Vec<Place> {
    (0..27).map(|i| [i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1]).collect()
}

fn positions() -> Vec<V3> {
    places().into_iter().map(|p| V3(p.map(|c| c as f32 * SPACING))).collect()
}

fn volume(light: &[Moments], config: &GatherConfig) -> Result<SolvedVolume> {
    let points = places().into_iter().zip(light.iter().copied()).collect();
    SolvedVolume::of_points(&points, Coverage::default(), &SolveConfig { gather: *config, ..SolveConfig::default() }).map_err(text)
}

struct Scene<'a> {
    gpu: &'a Gpu,
    fed: Arc<Kernel>,
    scene: PreparedScene,
    room: Arc<Room>,
    points: Points,
    light: LightState,
    config: GatherConfig,
}

impl Scene<'_> {
    fn new<'a>(gpu: &'a Gpu, fed: &Arc<Kernel>, f: &Fixture, light: LightState, config: GatherConfig) -> Result<Scene<'a>> {
        let scene = prepare(f.scene(&f.parts), &SceneLimits::default(), 1, &|| false).map_err(text)?;
        let tables = Tables::new(&scene, &directions(config.rays))?;
        let points = Points::at(positions(), &scene, &tables)?;
        Ok(Scene { gpu, fed: fed.clone(), room: gpu.room(&tables)?, points, scene, light, config })
    }

    fn live_config(&self) -> Config {
        Config { emission: self.config.emission, emission_gain: self.config.emission_gain, ..Config::default() }
    }

    fn on_gpu(&self, last: Option<&SolvedVolume>) -> Result<Vec<Moments>> {
        let bytes = match last {
            None => self.gpu.run(Target::Moments, &self.room, &self.points, &self.light, &self.live_config())?,
            Some(last) => {
                let texture = atlas(self.gpu, last.atlas, &last.rgba16f_le)?;
                let placed = Placed { origin: V3(last.origin), spacing: last.spacing, dimensions: last.dimensions, offset: last.offset };
                let last = Last::new(&self.gpu.device, &texture.create_view(&Default::default()), &placed)?;
                let live = Live::fed(&self.gpu.device, self.fed.clone(), self.room.clone(), &self.points, &PackedLight::of(&self.light)?, &self.live_config(), None, &last)?;
                self.gpu.submit(&live)?;
                let bytes = read_back(&self.gpu.device, &self.gpu.queue, live.out())?;
                self.gpu.sound()?;
                bytes
            }
        };
        Ok(probes_of(&bytes).into_iter().map(|p| p.moments).collect())
    }

    fn on_cpu(&self, last: Option<&SolvedVolume>) -> Result<Vec<Moments>> {
        let (at, along) = (positions(), directions(self.config.rays));
        let Some(last) = last else { return gathered(&self.scene, &self.light, &at, &along, &self.config, &|| false).map_err(text) };
        let reader = Reader::new(last)?;
        Ok(fed_gathered(&self.scene, &self.light, &reader, &at, &along, &self.config, false, &|| false).map_err(text)?.into_iter().map(|p| p.moments).collect())
    }
}

fn apart(a: &[Moments], b: &[Moments]) -> f32 {
    a.iter().zip(b).flat_map(|(a, b)| a.c.iter().zip(b.c).map(|(a, b)| (*a - b).max_abs())).fold(0.0, f32::max)
}

/// The 95th in a hundred and the largest difference of two volumes' numbers, of the mean light of `a`'s points.
fn volumes_apart(a: &SolvedVolume, b: &SolvedVolume) -> Result<(f32, f32)> {
    let numbers = |v: &SolvedVolume| (0..v.rgba16f_le.len() / TEXEL).flat_map(|i| halves(&v.rgba16f_le, i).map(half)).collect::<Vec<_>>();
    if (a.low, a.atlas) != (b.low, b.atlas) {
        return Err("two boxes".into());
    }
    let (a, b, reached) = (numbers(a), numbers(b), a.counts.reached);
    let mean = a.as_chunks::<4>().0.iter().take(a.len() / 16).map(|t| t[1]).sum::<f32>() / reached.max(1) as f32;
    // Of the texels with a light in either.
    let mut off: Vec<_> = a.iter().zip(&b).filter(|(a, b)| **a != 0.0 || **b != 0.0).map(|(a, b)| (a - b).abs() / mean).collect();
    off.sort_unstable_by(f32::total_cmp);
    let last = off.len().checked_sub(1).ok_or("no light")?;
    Ok((off[last - off.len() / 20], off[last]))
}

/// The room's entry on the CPU, and on the GPU with and without the fed kernel.
fn entries(gpu: &Gpu, fed: &Arc<Kernel>, f: &Fixture, say: &mut impl FnMut(bool, String)) -> Result<()> {
    let scene = prepare(f.scene(&f.parts), &SceneLimits::default(), 1, &|| false).map_err(text)?;
    let (seeds, budget) = (Seeds::at(f.from.clone()), Budget::default());
    let config = |further| {
        let mut c = EntryConfig::new(Instant::now() + Duration::from_secs(120));
        (c.further, c.gather.threads) = (further, 4);
        c
    };
    let waves = || WgpuWaves::new(gpu.device.clone(), gpu.queue.clone(), gpu.kernel(Target::Reach).map_err(text)?, gpu.kernel(Target::Moments).map_err(text)?, Poll::Wait).map_err(text);
    let on_gpu = |further, with: bool| -> Result<Entered> {
        let mut waves = if with { waves()?.with_further(fed.clone()).map_err(text)? } else { waves()? };
        let entry = enter(&scene, &f.light, &seeds, &config(further), &mut waves, &budget, &|| false).map_err(text)?;
        gpu.sound()?;
        Ok(entry)
    };
    let (plain, none, all) = (on_gpu(0, false)?, on_gpu(0, true)?, on_gpu(FURTHER, true)?);
    say(plain.volume.rgba16f_le == none.volume.rgba16f_le, format!("{}: an entry of one bounce has the bits it had", f.name));
    let cpu = enter(&scene, &f.light, &seeds, &config(FURTHER), &mut CpuWaves::default(), &Budget::default(), &|| false).map_err(text)?;
    let (p95, most) = volumes_apart(&cpu.volume, &all.volume)?;
    let (_, adds) = volumes_apart(&all.volume, &plain.volume)?;
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let ok = all.further == cpu.further && all.further.bounces == FURTHER && p95 <= 0.01 && most <= 0.05;
    say(ok, format!("{}: an entry of {FURTHER} bounces after the first ({:?}): p95 {:.3} %, most {:.3} % from the CPU's; they add up to {:.1} %; {} points, the first wave {:.1} ms, the others {:.1} ms", f.name, all.further, 100.0 * p95, 100.0 * most, 100.0 * adds, all.volume.counts.reached, ms(all.timings.moments), ms(all.timings.further)));
    drop((plain, none, all));
    gpu.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(Duration::from_secs(30)) }).map_err(text)?;
    say(budget.usage().held == 0, format!("{}: nothing is held after the entries", f.name));
    Ok(())
}

/// Whether all that has to agree does.
pub fn run(gpu: &Gpu) -> Result<bool> {
    let fed = Arc::new(Kernel::fed(&gpu.device, Target::Moments, None)?);
    let config = GatherConfig { rays: 256, threads: 4, ..GatherConfig::default() };
    let mut passed = true;
    let mut say = |ok: bool, what: String| {
        println!("{} fed: {what}", if ok { "PASS" } else { "FAIL" });
        passed &= ok;
    };
    let mut all = Vec::new();
    rooms(&mut all);
    for f in &all {
        for source in [Source::Display, Source::Physical] {
            let s = Scene::new(gpu, &fed, f, LightState { source, ..f.light.clone() }, config)?;
            let first = s.on_gpu(None)?;
            let dark = volume(&vec![Moments::default(); first.len()], &config)?;
            say(s.on_gpu(Some(&dark))? == first, format!("{} ({source:?}): a volume without light changes no bit", f.name));
            let mut cpu = s.on_cpu(None)?;
            for round in 1..=3 {
                let last = volume(&cpu, &config)?;
                let before = cpu;
                cpu = s.on_cpu(Some(&last))?;
                let (off, adds) = (apart(&s.on_gpu(Some(&last))?, &cpu), apart(&before, &cpu));
                say(off <= APART, format!("{} ({source:?}), round {round}: {off:.2e} from the CPU, the round adds {adds:.2e}", f.name));
            }
        }
    }
    for f in &all {
        entries(gpu, &fed, f, &mut say)?;
    }
    let config = GatherConfig { emission_gain: 1.0, ..config };
    for a in [0.2f32, 0.5, 0.8] {
        let glows = Material { base: [a, a, a, 1.0], emission: [1.0; 3], ..Material::default() };
        let parts: Parts = room(V3::ZERO, v(100.0, 100.0, 100.0)).into_iter().map(|(mesh, _)| (mesh, glows)).collect();
        let f = Fixture::new("a furnace", parts, LightState::default(), Vec::new(), Vec::new(), |_| true);
        let s = Scene::new(gpu, &fed, &f, LightState { source: Source::Physical, ..LightState::default() }, config)?;
        let mut light = s.on_gpu(None)?;
        for _ in 1..24 {
            light = s.on_gpu(Some(&volume(&light, &config)?))?;
        }
        let want = 1.0 / (1.0 - a);
        let (low, high) = light.iter().map(|m| m.c[0][1]).fold((f32::MAX, 0.0f32), |(l, h), x| (l.min(x), h.max(x)));
        say(low > 0.97 * want && high < 1.005 * want, format!("a furnace of {a}: {low:.4} to {high:.4}, 1 / (1 - a) is {want:.4}"));
    }
    Ok(passed)
}
