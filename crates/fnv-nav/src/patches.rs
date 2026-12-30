//! Walkable ground in patches, so that "is there a way at all" ([`crate::ground`]) needs no
//! look at every triangle of a large worldspace [design].
//!
//! [`crate::ground::Ground`] labels all triangles of a space for one kind of actor. That is one
//! short pass over the original's Mojave, and seconds over a worldspace some dozen times its
//! size; every kind of actor pays it again, and again after any change of the ground.
//!
//! Here each navmesh is divided once, by itself, into patches: triangles alike in everything
//! that may close them to somebody (water, closed to large creatures, steep) and joined by
//! edges wide enough for every actor. What else joins two patches is a [`Link`] with its width.
//! A kind of actor's grounds are then joined over patches and links, many times fewer than
//! triangles, and a change is worked out for the navmeshes it touches
//! ([`Patches::redo`]). The answers are those of the pass over the triangles.

use crate::graph::{EdgeKind, NavGraph, NONE};
use crate::record::tri_flags;
use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

/// Edges at least this wide are wide enough for every actor asked about, game units: the most
/// the clearance of a path is set to [design].
pub(crate) const WIDEST: f32 = 40.0;
/// The patch of a triangle that is closed to everybody.
const CLOSED: u16 = u16::MAX;
/// The most patches a navmesh is divided into; what is beyond goes to the last one, which then
/// joins more than there is and so never denies a way.
const MOST: usize = 65_000;

const WATER: u8 = 1;
const LARGE: u8 = 2;
const STEEP: u8 = 4;

/// What closes ground to a kind of actor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Limits {
    pub large: bool,
    pub water: bool,
    pub ledges: bool,
    pub max_slope_deg: Option<f32>,
    pub radius: f32,
}

/// A way from a patch of one navmesh to a patch of the same or another one, both ways.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Link {
    from: u16,
    to: u16,
    mesh: u32,
    ledge: bool,
    /// The widest edge there; infinite where the clearance is not looked at.
    width: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct MeshPatches {
    /// What closes each patch to somebody.
    flags: Vec<u8>,
    links: Vec<Link>,
}

/// The patches of a graph.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Patches {
    /// The slope that parts steep patches from others, degrees; `None`: slopes not looked at.
    slope: Option<f32>,
    /// Each triangle's patch in its navmesh, or [`CLOSED`].
    of: Vec<u16>,
    meshes: Vec<MeshPatches>,
}

/// The ground of one kind of actor: a label for each patch, [`NONE`] for closed ones.
#[derive(Debug)]
pub(crate) struct Joined {
    /// The number of each navmesh's first patch.
    first: Vec<u32>,
    label: Vec<u32>,
}

fn root(of: &mut [u32], mut i: u32) -> u32 {
    while of[i as usize] != i {
        of[i as usize] = of[of[i as usize] as usize];
        i = of[i as usize];
    }
    i
}

fn join(of: &mut [u32], a: u32, b: u32) {
    let (a, b) = (root(of, a), root(of, b));
    of[a.max(b) as usize] = a.min(b);
}

impl Patches {
    /// Divide every navmesh of `g`, with steep ground set apart at `slope` degrees.
    pub(crate) fn new(g: &NavGraph, slope: Option<f32>) -> Patches {
        let mut of = vec![CLOSED; g.tris.len()];
        let mut parts: Vec<(u32, &mut [u16])> = Vec::with_capacity(g.meshes.len());
        let (mut rest, mut at) = (&mut of[..], 0u32);
        for (m, mesh) in g.meshes.iter().enumerate() {
            let (_, tail) = std::mem::take(&mut rest).split_at_mut((mesh.first_tri - at) as usize);
            let (own, tail) = tail.split_at_mut(mesh.tri_count as usize);
            parts.push((m as u32, own));
            (rest, at) = (tail, mesh.first_tri + mesh.tri_count);
        }
        let flags: Vec<Vec<u8>> = on_own_threads(parts, |(m, own)| divide(g, m, slope, own));
        let links: Vec<Vec<Link>> = on_own_threads((0..g.meshes.len() as u32).collect(), |m| links(g, &of, m));
        let meshes = flags.into_iter().zip(links).map(|(flags, links)| MeshPatches { flags, links }).collect();
        Patches { slope, of, meshes }
    }

    /// The slope steep ground is set apart at.
    pub(crate) fn slope(&self) -> Option<f32> {
        self.slope
    }

    /// Whether these patches tell the ground of `l` exactly.
    pub(crate) fn tell(&self, l: &Limits) -> bool {
        l.radius <= WIDEST && (l.max_slope_deg.is_none() || l.max_slope_deg == self.slope)
    }

    /// Whether they were made for as many navmeshes and triangles as `g` has now.
    pub(crate) fn fit(&self, g: &NavGraph) -> bool {
        self.of.len() == g.tris.len() && self.meshes.len() == g.meshes.len()
    }

    /// Divide the navmeshes `changed` anew (some of their triangles were closed or opened),
    /// and the links of those round them. How many navmeshes were looked at.
    pub(crate) fn redo(&mut self, g: &NavGraph, changed: &[u32]) -> usize {
        let mut round: BTreeSet<u32> = changed.iter().copied().collect();
        for &m in changed {
            let mesh = &g.meshes[m as usize];
            let tris = mesh.first_tri..mesh.first_tri + mesh.tri_count;
            self.meshes[m as usize].flags = divide(g, m, self.slope, &mut self.of[tris.start as usize..tris.end as usize]);
            for t in tris {
                let beyond = g.tris[t as usize].next.into_iter().filter(|&n| n != NONE);
                let into = g.links_into.get(&t).into_iter().flatten().map(|l| l.0);
                round.extend(beyond.chain(into).map(|n| g.tris[n as usize].mesh));
            }
        }
        for &m in &round {
            self.meshes[m as usize].links = links(g, &self.of, m);
        }
        round.len()
    }

    /// Join the patches as `l` allows.
    pub(crate) fn joined(&self, l: &Limits) -> Joined {
        let mut first = Vec::with_capacity(self.meshes.len() + 1);
        first.push(0u32);
        for m in &self.meshes {
            first.push(first[first.len() - 1] + m.flags.len() as u32);
        }
        let shut = if l.water { 0 } else { WATER } | if l.large { LARGE } else { 0 } | if l.max_slope_deg.is_some() { STEEP } else { 0 };
        let mut label: Vec<u32> = self.meshes.iter().flat_map(|m| &m.flags).zip(0u32..).map(|(f, i)| if f & shut == 0 { i } else { NONE }).collect();
        for (m, mesh) in self.meshes.iter().enumerate() {
            for k in &mesh.links {
                let (a, b) = (first[m] + u32::from(k.from), first[k.mesh as usize] + u32::from(k.to));
                if (l.ledges || !k.ledge) && k.width >= l.radius && label[a as usize] != NONE && label[b as usize] != NONE {
                    join(&mut label, a, b);
                }
            }
        }
        for i in 0..label.len() {
            if label[i] != NONE {
                label[i] = root(&mut label, i as u32);
            }
        }
        Joined { first, label }
    }

    /// The ground triangle `t` is part of, or [`NONE`] where it is closed.
    pub(crate) fn label(&self, g: &NavGraph, joined: &Joined, t: u32) -> u32 {
        match self.of[t as usize] {
            CLOSED => NONE,
            p => joined.label[(joined.first[g.tris[t as usize].mesh as usize] + u32::from(p)) as usize],
        }
    }

    /// How many patches and links there are, for the timings.
    #[cfg(test)]
    pub(crate) fn size(&self) -> (usize, usize) {
        self.meshes.iter().fold((0, 0), |n, m| (n.0 + m.flags.len(), n.1 + m.links.len()))
    }
}

/// How many jobs a thread of [`on_own_threads`] takes at once.
pub(crate) const AT_ONCE: usize = 256;

/// What `f` makes of each of `jobs`, in their order, worked out on threads of its own. Not on
/// rayon's: patches are made under the lock of [`crate::ground::ByPatches`], and a rayon thread
/// that waits for others takes up any other work. If that is a search, it waits for the lock
/// its own thread holds, for good.
fn on_own_threads<J: Send, R: Send>(jobs: Vec<J>, f: impl Fn(J) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(jobs.len().div_ceil(AT_ONCE));
    if threads < 2 {
        return jobs.into_iter().map(f).collect();
    }
    let jobs = Mutex::new(jobs.into_iter().enumerate());
    let work = || {
        let mut done: Vec<(usize, Vec<R>)> = Vec::new();
        loop {
            let some: Vec<(usize, J)> = jobs.lock().unwrap_or_else(PoisonError::into_inner).by_ref().take(AT_ONCE).collect();
            let Some(&(first, _)) = some.first() else { return done };
            done.push((first, some.into_iter().map(|(_, job)| f(job)).collect()));
        }
    };
    let mut done: Vec<(usize, Vec<R>)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        workers.into_iter().flat_map(|w| w.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    done.sort_unstable_by_key(|d| d.0);
    done.into_iter().flat_map(|d| d.1).collect()
}

/// Divide navmesh `m`: each triangle's patch into `own`; what closes each patch.
fn divide(g: &NavGraph, m: u32, slope: Option<f32>, own: &mut [u16]) -> Vec<u8> {
    let first = g.meshes[m as usize].first_tri;
    let steep = slope.map(|d| d.to_radians().cos() - 1e-4);
    let sort: Vec<Option<u8>> = (first..first + own.len() as u32)
        .map(|t| {
            g.usable(t).then(|| {
                let water = if g.tris[t as usize].has(tri_flags::WATER) { WATER } else { 0 };
                let large = if g.closed_to_large(t) { LARGE } else { 0 };
                water | large | if steep.is_some_and(|s| g.up[t as usize] < s) { STEEP } else { 0 }
            })
        })
        .collect();
    let mut of: Vec<u32> = (0..own.len() as u32).collect();
    for i in 0..own.len() as u32 {
        let tri = &g.tris[(first + i) as usize];
        for e in 0..3 {
            let j = tri.next[e].wrapping_sub(first);
            if tri.kind[e] == EdgeKind::Internal
                && (j as usize) < own.len()
                && sort[i as usize].is_some()
                && sort[i as usize] == sort[j as usize]
                && !g.too_narrow(first + i, e, WIDEST)
            {
                join(&mut of, i, j);
            }
        }
    }
    // A root is the lowest triangle of its patch, so it has its number before the others ask.
    let mut flags: Vec<u8> = Vec::new();
    for i in 0..own.len() {
        let Some(f) = sort[i] else {
            own[i] = CLOSED;
            continue;
        };
        let r = root(&mut of, i as u32) as usize;
        if r != i {
            own[i] = own[r];
        } else if flags.len() < MOST {
            own[i] = flags.len() as u16;
            flags.push(f);
        } else {
            own[i] = MOST as u16 - 1;
            flags[MOST - 1] &= f;
        }
    }
    flags
}

/// What leads from the patches of navmesh `m` to others, the widest of each sort.
fn links(g: &NavGraph, of: &[u16], m: u32) -> Vec<Link> {
    let mesh = &g.meshes[m as usize];
    let mut out: Vec<Link> = Vec::new();
    for t in mesh.first_tri..mesh.first_tri + mesh.tri_count {
        let from = of[t as usize];
        if from == CLOSED {
            continue;
        }
        let tri = &g.tris[t as usize];
        for e in 0..3 {
            let n = tri.next[e];
            if n == NONE || tri.kind[e] == EdgeKind::Boundary || of[n as usize] == CLOSED {
                continue;
            }
            let (to, there) = (of[n as usize], g.tris[n as usize].mesh);
            if (there, to) == (m, from) || g.meshes[there as usize].space != mesh.space {
                continue;
            }
            let ledge = matches!(tri.kind[e], EdgeKind::LedgeUp | EdgeKind::LedgeDown);
            out.push(Link { from, to, mesh: there, ledge, width: g.clear_width(t, e) });
        }
    }
    let sort = |k: &Link| (k.from, k.mesh, k.to, k.ledge);
    out.sort_unstable_by(|a, b| sort(a).cmp(&sort(b)).then(b.width.total_cmp(&a.width)));
    out.dedup_by(|b, a| sort(a) == sort(b));
    // Most were edges side by side between the same two patches.
    out.shrink_to_fit();
    out
}
