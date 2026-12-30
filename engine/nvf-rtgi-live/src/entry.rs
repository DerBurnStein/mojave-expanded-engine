//! One room entry. The CPU drives the flood and packs and fits the light returned by the waves.

use crate::budget::{Budget, Reservation};
use crate::live::{Poll, Until};
use crate::{PackedLight, Points, Room};
use nvf_rtgi::{classified, directions, fed_gathered, fit, gathered, reach_by, Cancel, Failed, FitConfig, FitOutcome, GatherConfig, LightState, Moments, Place, PreparedScene, Reader, ReachedBy, Reason, Seeds, SolveConfig, SolvedVolume, V3};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod gpu;
pub use gpu::WgpuWaves;

const POINTS: usize = 65_536;
const ATLAS_BYTES: u64 = 32 << 20;
/// How many times wider than asked the grid is made, one after the other, where a room takes more points or a larger
/// atlas than there may be ([`EntryConfig::wider`]) [design]: 96, 128 and 192 units from 64, so up to 27 times the air.
pub const WIDER: [f32; 3] = [1.5, 2.0, 3.0];

#[derive(Clone, Debug, PartialEq)]
pub enum Cause {
    Solver(Failed),
    Deadline,
    Budget { what: &'static str, held: u64, bytes: u64, ceiling: u64 },
    Input(String),
    Device(String),
}

/// The operation that refused the visit and the original reason.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub stage: &'static str,
    pub reason: Cause,
}

impl Refusal {
    pub(crate) fn solver(stage: &'static str, why: Failed) -> Self {
        Self { stage, reason: Cause::Solver(why) }
    }

    pub(crate) fn device(stage: &'static str, why: String) -> Self {
        Self { stage, reason: Cause::Device(why) }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.stage)?;
        match &self.reason {
            Cause::Solver(why) => why.fmt(f),
            Cause::Deadline => f.write_str("the entry deadline expired"),
            Cause::Budget { what, held, bytes, ceiling } => write!(f, "{held} bytes held plus {bytes} for {what} exceeds {ceiling}"),
            Cause::Input(why) | Cause::Device(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Refusal {}

/// The deadline is absolute, so time spent collecting a room counts too.
#[derive(Clone, Copy, Debug)]
pub struct EntryConfig {
    /// Spacing, rays, emission, threads and the seed limit. Entry fixes the candidate limit at 65,536.
    pub gather: GatherConfig,
    pub offset: f32,
    pub deadline: Instant,
    /// A complete fit configuration. By default the fit uses the volume's emission, offset and gather thread count.
    pub fit: Option<FitConfig>,
    /// Bounces after the first ([design]), at the most: so many moments waves more, each fed the volume of the one
    /// before ([`Waves::again`]). 0 by default: the one bounce, by the waves and to the bits it always had.
    pub further: u32,
    /// Whether a room too large for its grid is tried again on a wider one ([`WIDER`], [design]) in place of being
    /// refused. False by default; a room whose own grid fits is the same to the bit either way.
    pub wider: bool,
}

impl EntryConfig {
    pub fn new(deadline: Instant) -> Self {
        let mut gather = GatherConfig::default();
        gather.limits.points = POINTS;
        Self { gather, offset: SolveConfig::default().offset, deadline, fit: None, further: 0, wider: false }
    }

    /// The live flood counts all distinct candidates, including rejected ones.
    pub fn solve(&self) -> SolveConfig {
        let mut gather = self.gather;
        gather.limits.points = POINTS;
        SolveConfig { gather, offset: self.offset, atlas_bytes: ATLAS_BYTES, census: false }
    }

    /// [`EntryConfig::solve`], and after it the wider grids there may be in its place. A read's offset off a surface
    /// goes with the spacing: past a wall as many of the points about it count as on the grid asked for.
    fn grids(&self) -> Vec<SolveConfig> {
        let own = self.solve();
        let wider = WIDER.iter().filter(|_| self.wider).map(|times| SolveConfig {
            gather: GatherConfig { spacing: own.gather.spacing * times, ..own.gather },
            offset: own.offset * times,
            ..own
        });
        std::iter::once(own).chain(wider).collect()
    }
}

/// Shared inputs for one invocation of the driver and all its waves.
pub struct EntryRoom<'a> {
    pub scene: &'a PreparedScene,
    pub light: &'a LightState,
    pub config: &'a SolveConfig,
    pub budget: Budget,
    /// True on cancellation or expiry. Can be passed straight to CPU solver routines.
    pub stop: Cancel<'a>,
    until: Until<'a>,
    refusal: Option<Refusal>,
    invalid_moment_points: usize,
    /// The grids refused before the one in `config`: their spacings and why.
    finer: Vec<(f32, Refusal)>,
}

impl EntryRoom<'_> {
    pub fn until(&self, poll: Poll) -> Until<'_> {
        Until { poll, ..self.until }
    }

    /// Keep the device or budget reason across the flood's `Failed` callback.
    pub fn refuse(&mut self, why: Refusal) -> Failed {
        let failed = match why.reason {
            Cause::Solver(f) => f,
            Cause::Deadline => Failed::Cancelled,
            _ => Failed::Internal,
        };
        self.refusal = Some(why);
        failed
    }

    fn result<T>(&mut self, stage: &'static str, answer: Result<T, Failed>) -> Result<T, Refusal> {
        if let Some(why) = self.refusal.take() {
            return Err(why);
        }
        self.until.check(stage)?;
        answer.map_err(|e| Refusal::solver(stage, e))
    }
}

/// Answers are in request order. The same frozen room and stopping condition accompany every call.
pub trait Waves {
    fn prepare(&mut self, _room: &EntryRoom<'_>) -> Result<(), Refusal> { Ok(()) }
    fn reach(&mut self, room: &mut EntryRoom<'_>, places: &[Place], points: &[V3]) -> Result<Vec<[u32; 2]>, Failed>;
    fn moments(&mut self, room: &mut EntryRoom<'_>, points: &[V3]) -> Result<Vec<Moments>, Failed>;
    /// [`Waves::moments`] at the same points once more, where every lit surface also sends on what `last`, the volume
    /// of the wave before, says of the light around it: one more bounce. Refused, the entry keeps `last`.
    fn again(&mut self, _room: &mut EntryRoom<'_>, _points: &[V3], _last: &SolvedVolume) -> Result<Vec<Moments>, Failed> {
        Err(Failed::Unavailable(Reason::Input("further bounces")))
    }
    /// Release the room on refusal, and on success what [`Waves::keep`] does not hand on. Submitted work owns its
    /// reservations until retirement.
    fn release(&mut self) {}
    /// On success, in place of [`Waves::release`]: what the room leaves for live updates, laid out in the volume packed
    /// from `reached`; else why nothing is. All that is not handed on is released.
    fn keep(&mut self, _reached: &ReachedBy, _volume: &SolvedVolume) -> Result<Kept, String> {
        self.release();
        Err("these waves keep nothing".into())
    }
    /// Drop what was kept where these waves drop driver objects: of a visit refused after its entry, at the fit.
    fn forget(&mut self, kept: Kept) {
        drop(kept);
    }
}

/// What a successful entry leaves for live updates (#3009): the room on the device as entry packed and built it, of
/// each of the scene's triangles its primitive in the tables, the entry's light, and the moments wave's points with
/// the triangles near them, laid out in the entry's volume; with their reservations. It holds driver objects and is
/// owned whole: lent out by reference, and given up only through [`Kept::retire`] (or [`Waves::forget`]), which drops
/// them under the device's gate and keeps the reservations until the work submitted so far is done. Dropping it
/// otherwise is a mistake of the owner's.
#[must_use = "a kept room is given up through Kept::retire"]
pub struct Kept {
    room: Arc<Room>,
    /// Shared: a reader of it off the entry (the RT effects' parts) holds it without a copy.
    primitive: Arc<Vec<u32>>,
    light: PackedLight,
    points: Points,
    /// The moments wave's speed as its passes' timestamps measured it, where they could.
    rate: Option<Rate>,
    /// The structures and the tables; submitted work holds shares of them.
    held: Arc<[Reservation; 2]>,
    /// The points and their lists, on the CPU.
    points_held: Reservation,
}

impl Kept {
    pub fn room(&self) -> &Arc<Room> {
        &self.room
    }

    /// Of each of the scene's triangles, its primitive in the tables.
    pub fn primitive(&self) -> &[u32] {
        &self.primitive
    }

    /// [`Kept::primitive`], shared (no copy) for a reader that outlives a borrow of the room.
    pub fn primitive_shared(&self) -> Arc<Vec<u32>> {
        self.primitive.clone()
    }

    /// The light the entry was solved in.
    pub fn light(&self) -> &PackedLight {
        &self.light
    }

    pub fn points(&self) -> &Points {
        &self.points
    }

    /// How fast the device solved the entry's moments wave, where its timestamps said (none without
    /// them, or where they were not read back by the time the wave's answer was).
    pub fn rate(&self) -> Option<Rate> {
        self.rate
    }

    /// The driver objects dropped under `gate`, the reservations once the work submitted so far is done.
    pub fn retire<G>(self, queue: &wgpu::Queue, gate: impl Fn() -> G) {
        let Kept { room, held, points_held, .. } = self;
        let _guard = gate();
        queue.on_submitted_work_done(move || drop((held, points_held)));
        drop(room);
    }
}

impl fmt::Debug for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Kept {{ {} points, {} primitives, {} light bytes }}", self.points.positions().len(), self.primitive.len(), self.light.bytes())
    }
}

/// The moments wave's speed on the device (#3009, 8L's batch sizing): its primary rays (points times
/// rays, shadow rays not counted) and their GPU milliseconds summed, of the passes whose two
/// timestamps made an interval (`passes` of `of`, the last partial batch among them), in a light
/// whose hits reach `lamps` lamps at the most. Measured under the loading screen beside whatever
/// else the queue had then; the moments kernel, not the texture one live updates run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rate {
    pub rays: u64,
    pub ms: f64,
    pub passes: u32,
    pub of: u32,
    pub lamps: u32,
}

impl Rate {
    /// GPU nanoseconds a primary ray.
    pub fn ns_a_ray(&self) -> f64 {
        self.ms * 1e6 / self.rays.max(1) as f64
    }
}

/// The CPU oracle for the same sequence of calls.
#[derive(Default)]
pub struct CpuWaves {
    rays: Vec<V3>,
}

impl Waves for CpuWaves {
    fn prepare(&mut self, room: &EntryRoom<'_>) -> Result<(), Refusal> {
        self.rays = directions(room.config.gather.rays);
        Ok(())
    }

    fn reach(&mut self, room: &mut EntryRoom<'_>, _: &[Place], points: &[V3]) -> Result<Vec<[u32; 2]>, Failed> {
        classified(room.scene, points, &self.rays, room.config.gather.threads, room.stop)
    }

    fn moments(&mut self, room: &mut EntryRoom<'_>, points: &[V3]) -> Result<Vec<Moments>, Failed> {
        gathered(room.scene, room.light, points, &self.rays, &room.config.gather, room.stop)
    }

    fn again(&mut self, room: &mut EntryRoom<'_>, points: &[V3], last: &SolvedVolume) -> Result<Vec<Moments>, Failed> {
        let last = Reader::new(last).map_err(|_| Failed::Internal)?;
        let probes = fed_gathered(room.scene, room.light, &last, points, &self.rays, &room.config.gather, false, room.stop)?;
        Ok(probes.into_iter().map(|p| p.moments).collect())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Timings {
    /// Packing the room, uploading and submitting the build. The first wave waits for that build.
    pub prepare: Duration,
    /// CPU segment tests and classification, including the count readbacks.
    pub reach: Duration,
    pub moments: Duration,
    pub pack: Duration,
    /// The waves of the bounces after the first, with their packing ([`EntryConfig::further`]).
    pub further: Duration,
    pub fit: Duration,
}

/// The bounces after the first that an entry's volume has ([`EntryConfig::further`]), and why not all that were asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Further {
    pub bounces: u32,
    pub stopped: Option<String>,
}

#[derive(Debug)]
pub struct Entered {
    pub reached: ReachedBy,
    pub volume: SolvedVolume,
    pub timings: Timings,
    /// GPU moments rows whose counters classify an already reached place as invalid.
    pub invalid_moment_points: usize,
    pub further: Further,
    /// The grids refused as too large before the volume's own ([`EntryConfig::wider`]): their spacings and why.
    pub finer: Vec<(f32, Refusal)>,
    /// Estimated peak admitted during this visit, including work still retiring from an earlier visit.
    pub peak_bytes: u64,
    /// The atlas's allowance. Keep it with the volume when handing it to the uploader.
    pub atlas_reservation: Reservation,
    /// What the waves hand on for live updates ([`Waves::keep`]), or why nothing.
    pub kept: Result<Kept, String>,
}

/// Whether one more bounce is begun with `left` until the deadline, the wave before having taken `wave`: it takes about
/// as long, the fit comes after it, and a visit is not to be lost for a bounce more.
fn time_for(left: Duration, wave: Duration) -> bool {
    left >= wave.saturating_mul(4)
}

/// The bounces after the first, each from the volume of the one before. Only a cancelled or an expired visit is refused
/// here: whatever else stops them leaves the volume there is, whole.
fn bounce_on(room: &mut EntryRoom<'_>, waves: &mut impl Waves, points: &[V3], reached: &ReachedBy, volume: &mut SolvedVolume, most: u32, wave: Duration) -> Result<Further, Refusal> {
    let mut done = Further::default();
    if most > 0 {
        room.budget.set_stage("further");
    }
    while done.bounces < most {
        room.until.check("further")?;
        if !time_for(room.until.deadline.saturating_duration_since(Instant::now()), wave) {
            done.stopped = Some("too little time left".into());
            break;
        }
        let answer = waves.again(room, points, volume);
        let next = room.result("further", answer).and_then(|moments| {
            if moments.len() != points.len() {
                return Err(Refusal::solver("further", Failed::Internal));
            }
            let lit = reached.reached.iter().copied().zip(moments).collect();
            room.result("further", SolvedVolume::of_points(&lit, reached.coverage, room.config))
        });
        match next {
            Ok(next) => *volume = next,
            Err(why) if matches!(why.reason, Cause::Deadline | Cause::Solver(Failed::Cancelled)) => return Err(why),
            Err(why) => {
                done.stopped = Some(why.to_string());
                break;
            }
        }
        done.bounces += 1;
    }
    Ok(done)
}

/// What [`run`] leaves: the places, their light, the atlas's allowance and the bounces after the first.
type Solved = (ReachedBy, SolvedVolume, Reservation, Further);

/// The places the seeds reach on the room's grid, and the bytes their atlas takes.
fn flooded(room: &mut EntryRoom<'_>, seeds: &Seeds, waves: &mut impl Waves) -> Result<(ReachedBy, u64), Refusal> {
    let (scene, config, stop) = (room.scene, room.config, room.stop);
    room.budget.set_stage("reach");
    let by = reach_by(scene, &seeds.points, &config.gather, &mut |places, points| waves.reach(room, places, points), stop);
    let reached = room.result("reach", by)?;
    room.budget.set_stage("pack");
    let bytes = reached.atlas_bytes(config.atlas_bytes).map_err(|e| Refusal::solver("pack", e))?;
    Ok((reached, bytes))
}

/// Whether a wider grid may do where this one was refused: it had too many points, or too large an atlas.
fn too_fine(why: &Refusal) -> bool {
    matches!(why.reason, Cause::Solver(Failed::Unavailable(Reason::TooManyPoints { .. } | Reason::TooManyBytes { .. } | Reason::TooLarge { .. })))
}

/// `wider`: the grids to try, in this order, where the room's own is too fine for it.
fn run<'a>(room: &mut EntryRoom<'a>, seeds: &Seeds, waves: &mut impl Waves, wider: &'a [SolveConfig], further: u32, timings: &mut Timings) -> Result<Solved, Refusal> {
    let start = Instant::now();
    let mut wider = wider.iter();
    let (reached, bytes) = loop {
        match flooded(room, seeds, waves) {
            Ok(done) => break done,
            Err(why) => match wider.next().filter(|_| too_fine(&why)) {
                Some(next) => {
                    room.finer.push((room.config.gather.spacing, why));
                    room.config = next;
                }
                None => return Err(why),
            },
        }
    };
    let config = room.config;
    timings.reach = start.elapsed();

    let start = Instant::now();
    let atlas = room.budget.reserve("atlas", bytes)?;
    room.until.check("pack")?;
    timings.pack = start.elapsed();

    let start = Instant::now();
    room.budget.set_stage("moments");
    let points: Vec<_> = reached.reached.iter().map(|p| V3(p.map(|v| v as f32 * reached.spacing))).collect();
    room.until.check("moments")?;
    let answer = waves.moments(room, &points);
    let moments = room.result("moments", answer)?;
    if moments.len() != points.len() {
        return Err(Refusal::solver("moments", Failed::Internal));
    }
    timings.moments = start.elapsed();

    let start = Instant::now();
    room.budget.set_stage("pack");
    room.until.check("pack")?;
    let lit = reached.reached.iter().copied().zip(moments).collect();
    let mut volume = room.result("pack", SolvedVolume::of_points(&lit, reached.coverage, config))?;
    timings.pack += start.elapsed();

    let (start, wave) = (Instant::now(), timings.moments + start.elapsed());
    let further = bounce_on(room, waves, &points, &reached, &mut volume, further, wave)?;
    timings.further = start.elapsed();
    Ok((reached, volume, atlas, further))
}

/// Classify the flood, gather its reached places and pack their light in the solver's atlas order.
pub fn enter(scene: &PreparedScene, light: &LightState, seeds: &Seeds, cfg: &EntryConfig, waves: &mut impl Waves, budget: &Budget, cancel: Cancel) -> Result<Entered, Refusal> {
    let until = Until { deadline: cfg.deadline, cancel, poll: Poll::External };
    until.check("prepare")?;
    let grids = cfg.grids();
    let config = &grids[0];
    if !(1..=nvf_rtgi::MOST_RAYS).contains(&config.gather.rays) {
        return Err(Refusal::solver("prepare", Failed::Unavailable(Reason::Input("rays"))));
    }
    let mut budget = budget.visit();
    budget.set_stage("prepare");
    let stop = || cancel() || Instant::now() >= cfg.deadline;
    let mut room = EntryRoom { scene, light, config, budget, stop: &stop, until, refusal: None, invalid_moment_points: 0, finer: Vec::new() };
    let start = Instant::now();
    let mut timings = Timings::default();
    let answer = waves.prepare(&room).and_then(|()| {
        room.until.check("prepare")?;
        timings.prepare = start.elapsed();
        run(&mut room, seeds, waves, &grids[1..], cfg.further, &mut timings)
    }).and_then(|done| until.check("pack").map(|()| done));
    let kept = match &answer {
        Ok((reached, volume, ..)) => waves.keep(reached, volume),
        Err(_) => {
            waves.release();
            Err("the entry was refused".into())
        }
    };
    let (reached, volume, atlas_reservation, further) = answer?;
    // Keeping may wait for the device's gate.
    if let Err(why) = until.check("pack") {
        if let Ok(kept) = kept {
            waves.forget(kept);
        }
        return Err(why);
    }
    Ok(Entered { reached, volume, timings, invalid_moment_points: room.invalid_moment_points, further, finer: std::mem::take(&mut room.finer), peak_bytes: room.budget.peak(), atlas_reservation, kept })
}

/// Fit once over the full sphere, using the emission and offset of the gathered volume.
pub fn enter_and_fit(scene: &PreparedScene, light: &LightState, seeds: &Seeds, cfg: &EntryConfig, waves: &mut impl Waves, budget: &Budget, cancel: Cancel) -> Result<(Entered, FitOutcome), Refusal> {
    let mut entered = enter(scene, light, seeds, cfg, waves, budget, cancel)?;
    let start = Instant::now();
    let until = Until { deadline: cfg.deadline, cancel, poll: Poll::External };
    let fitted = until.check("fit").and_then(|()| {
        let mut config = cfg.fit.unwrap_or_else(|| FitConfig { emission: entered.volume.emission, offset: entered.volume.offset, threads: cfg.gather.threads, ..FitConfig::default() });
        if !entered.finer.is_empty() {
            // On a wider grid the reads' offset is the volume's, not the one asked for with the finer.
            config.offset = entered.volume.offset;
        }
        let answer = fit(scene, light, &entered.volume, seeds, &config, &|| cancel() || Instant::now() >= cfg.deadline);
        until.check("fit")?;
        answer.map_err(|e| Refusal::solver("fit", e))
    });
    match fitted {
        Ok(fitted) => {
            entered.timings.fit = start.elapsed();
            Ok((entered, fitted))
        }
        Err(why) => {
            if let Ok(kept) = std::mem::replace(&mut entered.kept, Err(String::new())) {
                waves.forget(kept);
            }
            Err(why)
        }
    }
}

#[cfg(test)]
mod tests;
