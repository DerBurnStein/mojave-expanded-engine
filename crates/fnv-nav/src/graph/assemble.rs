//! Building the graph on every core. The result is that of one pass over the triangles after
//! the other ([`super::plain`], which the tests hold it against): a load order with a large map
//! has tens of millions of triangles, and one core takes ten seconds and more over them at
//! every start [design].

use super::*;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Triangles one task looks at.
const CHUNK: usize = 1 << 15;

/// A navmesh, its cell and its space.
pub(super) type Input<'a> = (&'a NavMeshRecord, Option<u32>, Option<Space>);

/// Cut `all` into pieces of these sizes, one behind the other.
fn pieces<T>(mut all: &mut [T], sizes: impl Iterator<Item = usize>) -> Vec<&mut [T]> {
    sizes
        .map(|n| {
            let (piece, rest) = std::mem::take(&mut all).split_at_mut(n);
            all = rest;
            piece
        })
        .collect()
}

/// What an edge of a triangle record leads to.
fn edge(g: &NavGraph, m: &NavMeshRecord, first: u32, t: &crate::record::Triangle, e: usize) -> (u32, EdgeKind, bool) {
    let v = t.edges[e];
    if t.edge_is_link(e) {
        let target = (v >= 0).then(|| m.edge_links.get(v as usize)).flatten().and_then(|l| {
            let om = *g.by_form.get(&l.navmesh?)?;
            let o = &g.meshes[om as usize];
            ((l.triangle as u32) < o.tri_count).then_some((o.first_tri + l.triangle as u32, l.kind))
        });
        match target {
            None => (NONE, EdgeKind::Boundary, true),
            Some((n, link_kind::LEDGE_UP)) => (n, EdgeKind::LedgeUp, false),
            Some((n, link_kind::LEDGE_DOWN)) => (n, EdgeKind::LedgeDown, false),
            Some((n, _)) => (n, EdgeKind::Portal, false),
        }
    } else if v >= 0 && (v as usize) < m.triangles.len() {
        (first + v as u32, EdgeKind::Internal, false)
    } else {
        (NONE, EdgeKind::Boundary, false)
    }
}

/// The counts one navmesh adds to the [`BuildStats`].
#[derive(Default)]
struct Counts {
    boundary: usize,
    internal: usize,
    portal: usize,
    ledge: usize,
    unresolved: usize,
    bad: usize,
}

impl Counts {
    fn and(self, o: Counts) -> Counts {
        Counts {
            boundary: self.boundary + o.boundary,
            internal: self.internal + o.internal,
            portal: self.portal + o.portal,
            ledge: self.ledge + o.ledge,
            unresolved: self.unresolved + o.unresolved,
            bad: self.bad + o.bad,
        }
    }
}

/// [`NavGraph::assemble`].
pub(super) fn assemble(input: &[Input]) -> NavGraph {
    let mut g = NavGraph::default();
    // Where each navmesh's vertices and triangles lie.
    let (mut first_vertex, mut first_tri) = (0u32, 0u32);
    g.meshes.reserve(input.len());
    g.by_form.reserve(input.len());
    for (mi, &(m, cell, space)) in input.iter().enumerate() {
        g.stats.navmeshes_without_space += space.is_none() as usize;
        g.by_form.insert(m.form_id, mi as u32);
        let enabled = !m.initially_disabled();
        let tri_count = m.triangles.len() as u32;
        g.meshes.push(NavMesh { form_id: m.form_id, cell, space, first_tri, tri_count, first_vertex, enabled, initially_enabled: enabled });
        first_vertex += m.vertices.len() as u32;
        first_tri += tri_count;
    }
    fill(&mut g, input, first_vertex as usize, first_tri as usize);
    join_one_way_portals(&mut g);
    list_one_way_links(&mut g);
    mark_outline(&mut g, input);
    // Buckets.
    let spans = spans_by_space(&g);
    let touched = |t: u32| {
        let t = &g.tris[t as usize];
        (!t.has(tri_flags::DELETED)).then(|| bounds(t.v.map(|v| g.vertices[v as usize])))
    };
    g.buckets = spans.into_par_iter().map(|(space, spans)| (space, Squares::build(&spans, touched))).collect();
    g.stats.navmeshes = g.meshes.len();
    g.stats.triangles = g.tris.len();
    g.stats.vertices = g.vertices.len();
    g.up = (0..g.tris.len() as u32).into_par_iter().map(|t| slope_cos(g.corners(t))).collect();
    g.compute_areas();
    g
}

/// The triangles of each space, navmesh by navmesh.
fn spans_by_space(g: &NavGraph) -> HashMap<Space, Vec<Range<u32>>> {
    let mut spans: HashMap<Space, Vec<Range<u32>>> = HashMap::new();
    for m in &g.meshes {
        if let Some(space) = m.space {
            spans.entry(space).or_default().push(m.first_tri..m.first_tri + m.tri_count);
        }
    }
    spans
}

/// Vertices, and triangles with what is beyond their edges.
fn fill(g: &mut NavGraph, input: &[Input], vertices: usize, triangles: usize) {
    const EMPTY: NavTri = NavTri { mesh: 0, v: [0; 3], next: [NONE; 3], kind: [EdgeKind::Boundary; 3], flags: 0, cover: false };
    let mut verts = vec![[0.0f32; 3]; vertices];
    let mut tris: Vec<NavTri> = (0..triangles).into_par_iter().map(|_| EMPTY).collect();
    let vertex_pieces = pieces(&mut verts, input.iter().map(|i| i.0.vertices.len()));
    let tri_pieces = pieces(&mut tris, input.iter().map(|i| i.0.triangles.len()));
    let known = &*g;
    let counts = input
        .par_iter()
        .enumerate()
        .zip(vertex_pieces)
        .zip(tri_pieces)
        .map(|(((mi, &(m, _, _)), verts), tris)| {
            verts.copy_from_slice(&m.vertices);
            let NavMesh { first_tri, first_vertex, .. } = known.meshes[mi];
            let nv = m.vertices.len() as u32;
            let mut n = Counts::default();
            for (t, to) in m.triangles.iter().zip(tris.iter_mut()) {
                let ok = t.v.iter().all(|&v| (v as u32) < nv);
                // Corners not finite, far out or spread over many cells: broken data.
                let sane = ok && sane_corners(t.v.map(|v| m.vertices[v as usize]));
                n.bad += (ok && !sane) as usize;
                *to = NavTri {
                    mesh: mi as u32,
                    v: if sane { t.v.map(|v| first_vertex + v as u32) } else { [first_vertex; 3] },
                    // A triangle with a bad vertex index or broken corners is left out
                    // of paths (and of the point index).
                    flags: if sane { t.flags } else { t.flags | tri_flags::DELETED },
                    ..EMPTY
                };
                for e in 0..3 {
                    let (next, kind, unresolved) = edge(known, m, first_tri, t, e);
                    n.unresolved += unresolved as usize;
                    match kind {
                        EdgeKind::Boundary => n.boundary += 1,
                        EdgeKind::Internal => n.internal += 1,
                        EdgeKind::Portal => n.portal += 1,
                        EdgeKind::LedgeUp | EdgeKind::LedgeDown => n.ledge += 1,
                    }
                    (to.next[e], to.kind[e]) = (next, kind);
                }
            }
            for &c in &m.cover_triangles {
                if let Some(t) = tris.get_mut(c as usize) {
                    t.cover = true;
                }
            }
            n
        })
        .reduce(Counts::default, Counts::and);
    (g.vertices, g.tris) = (verts, tris);
    let s = &mut g.stats;
    (s.boundary_edges, s.internal_edges, s.portal_edges, s.ledge_edges) = (counts.boundary, counts.internal, counts.portal, counts.ledge);
    (s.unresolved_links, s.bad_triangles) = (counts.unresolved, counts.bad);
}

/// Whether two points are the same but for [`EDGE_MATCH`].
fn same(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= EDGE_MATCH)
}

/// A portal from one triangle onto an edge of another that does not lead back: the
/// edge it lands on, when it is the same edge (both ends within [`EDGE_MATCH`]) and
/// is open (no neighbour) or links to a triangle that has no such edge (a stale
/// link), is linked back [engine choice]. Lonesome Road's silo lift: the far door's
/// one-triangle navmesh 0x0100A556 links onto the lift floor (0x0100A555 triangles 12
/// and 15), whose edges there link to triangle 16 of 0x0100A554, far off; the door
/// was an island no path reached (observed 2026-11-15, `fnvtool nav near`).
fn join_one_way_portals(g: &mut NavGraph) {
    let known = &*g;
    let ends = |t: u32, e: usize| {
        let v = known.tris[t as usize].v;
        (known.vertices[v[e] as usize], known.vertices[v[(e + 1) % 3] as usize])
    };
    let meets = |(p, q): ([f32; 3], [f32; 3]), t: u32, e: usize| {
        let (a, b) = ends(t, e);
        (same(p, a) && same(q, b)) || (same(p, b) && same(q, a))
    };
    // What the portal over edge `e` of triangle `t` lands on, when that is to lead back.
    let fix = |t: u32, e: usize| {
        let tri = &known.tris[t as usize];
        let n = tri.next[e];
        if tri.kind[e] != EdgeKind::Portal || n == NONE {
            return None;
        }
        let nt = &known.tris[n as usize];
        if nt.next.contains(&t) || nt.has(tri_flags::DELETED) {
            return None;
        }
        let edge = ends(t, e);
        let ne = (0..3).find(|&ne| meets(edge, n, ne))?;
        let stale = match nt.kind[ne] {
            EdgeKind::Boundary => true,
            EdgeKind::Portal => nt.next[ne] == NONE || !(0..3).any(|me| meets(edge, nt.next[ne], me)),
            _ => false,
        };
        stale.then_some((n, ne, t))
    };
    let fixes: Vec<(u32, usize, u32)> = each_triangle(known, |t, tri, found| {
        if !tri.has(tri_flags::DELETED) {
            found.extend((0..3).filter_map(|e| fix(t, e)));
        }
    });
    g.stats.portals_joined_back = fixes.len();
    for (n, ne, t) in fixes {
        g.tris[n as usize].next[ne] = t;
        g.tris[n as usize].kind[ne] = EdgeKind::Portal;
    }
}

/// What `look` finds at the triangles, in their order.
fn each_triangle<T: Send>(g: &NavGraph, look: impl Fn(u32, &NavTri, &mut Vec<T>) + Sync) -> Vec<T> {
    let found: Vec<Vec<T>> = g
        .tris
        .par_chunks(CHUNK)
        .enumerate()
        .map(|(c, tris)| {
            let mut found = Vec::new();
            for (i, tri) in tris.iter().enumerate() {
                look((c * CHUNK + i) as u32, tri, &mut found);
            }
            found
        })
        .collect();
    found.into_iter().flatten().collect()
}

/// One-way edges, for the backwards search (#2870): a forward step whose landing
/// triangle does not link back at it would otherwise be invisible from the goal. And the
/// lists of the ledges.
fn list_one_way_links(g: &mut NavGraph) {
    g.ledge_down_edges = each_triangle(g, |t, tri, found| found.extend((0..3).filter(|&e| tri.next[e] != NONE && tri.kind[e] == EdgeKind::LedgeDown).map(|e| (t, e as u8))));
    g.ledge_up_edges = each_triangle(g, |t, tri, found| found.extend((0..3).filter(|&e| tri.next[e] != NONE && tri.kind[e] == EdgeKind::LedgeUp).map(|e| (t, e as u8))));
    let links: Vec<(u32, u32, u8)> = each_triangle(g, |t, tri, found| {
        for e in 0..3 {
            let n = tri.next[e];
            if n != NONE && tri.kind[e] != EdgeKind::Boundary && !g.tris[n as usize].next.contains(&t) {
                found.push((n, t, e as u8));
            }
        }
    });
    for (n, t, e) in links {
        g.links_into.entry(n).or_default().push((t, e));
    }
}

/// Outline vertices: a triangle has its own navmesh's.
fn mark_outline(g: &mut NavGraph, input: &[Input]) {
    let mut outline = vec![false; g.vertices.len()];
    pieces(&mut outline, input.iter().map(|i| i.0.vertices.len())).into_par_iter().zip(&g.meshes).for_each(|(outline, m)| {
        for t in &g.tris[m.first_tri as usize..(m.first_tri + m.tri_count) as usize] {
            // A triangle with a bad vertex index (deleted above) has no vertices of its own:
            // in a navmesh with triangles but no vertices its index is past the end.
            if t.has(tri_flags::DELETED) {
                continue;
            }
            for e in 0..3 {
                if !matches!(t.kind[e], EdgeKind::Internal | EdgeKind::Portal) {
                    outline[(t.v[e] - m.first_vertex) as usize] = true;
                    outline[(t.v[(e + 1) % 3] - m.first_vertex) as usize] = true;
                }
            }
        }
    });
    g.boundary_vertex = outline;
}

/// The first triangle of the group `t` is in. Each triangle names one of its group before it,
/// or itself; the way there is made shorter on the way. Every value a thread can read names an
/// earlier triangle of the same group, so an older one does no harm.
fn first_of(group: &[AtomicU32], mut t: u32) -> u32 {
    loop {
        let up = group[t as usize].load(Relaxed);
        if up == t {
            return t;
        }
        let further = group[up as usize].load(Relaxed);
        if further == up {
            return up;
        }
        group[t as usize].store(further, Relaxed);
        t = further;
    }
}

/// Make one group of those of `a` and `b`: the later first triangle names the earlier one.
fn join_groups(group: &[AtomicU32], a: u32, b: u32) {
    loop {
        let (a, b) = (first_of(group, a), first_of(group, b));
        if a == b || group[a.max(b) as usize].compare_exchange(a.max(b), a.min(b), Relaxed, Relaxed).is_ok() {
            return;
        }
    }
}

/// The walkable area of every triangle and the space of each area, numbered as a flood from
/// each triangle in turn numbers them: over internal and portal edges, between usable
/// triangles, from every triangle that has a space and no area yet.
///
/// Triangles whose edges lead both ways always share an area, so all threads join those into
/// groups first. What is left are the few edges that lead one way, over which a flood takes a
/// group only if no earlier flood had it: that is done in order, group by group.
pub(super) fn label_areas(g: &NavGraph) -> (Vec<u32>, Vec<Space>) {
    let leads = |kind: EdgeKind| matches!(kind, EdgeKind::Internal | EdgeKind::Portal);
    let back = |n: u32, t: u32| {
        let tri = &g.tris[n as usize];
        (0..3).any(|e| tri.next[e] == t && leads(tri.kind[e]))
    };
    let len = g.tris.len() as u32;
    let group: Vec<AtomicU32> = (0..len).into_par_iter().map(|t| AtomicU32::new(if g.usable(t) { t } else { NONE })).collect();
    let usable = |t: u32| group[t as usize].load(Relaxed) != NONE;
    let one_way: Vec<(u32, u32)> = each_triangle(g, |t, tri, found| {
        if !usable(t) {
            return;
        }
        for e in 0..3 {
            let n = tri.next[e];
            if n == NONE || n == t || !leads(tri.kind[e]) || !usable(n) {
                continue;
            }
            if !back(n, t) {
                found.push((t, n));
            } else if n < t {
                join_groups(&group, t, n);
            }
        }
    });
    let mut ways: Vec<(u32, u32)> = one_way.into_iter().map(|(t, n)| (first_of(&group, t), first_of(&group, n))).filter(|(a, b)| a != b).collect();
    ways.sort_unstable();
    ways.dedup();
    // Where a flood starts: the first triangle of each group that has a space.
    let mut starts: Vec<u32> = each_triangle(g, |t, _, found| {
        if group[t as usize].load(Relaxed) == t {
            found.push(t);
        }
    });
    let (with_space, without): (Vec<u32>, Vec<u32>) = starts.iter().partition(|&&t| g.space_of_tri(t).is_some());
    if !without.is_empty() {
        starts = with_space;
        let without: HashSet<u32> = without.into_iter().collect();
        let mut seen = HashSet::new();
        let later = each_triangle(g, |t, _, found| {
            if usable(t) && g.space_of_tri(t).is_some() {
                let first = first_of(&group, t);
                if without.contains(&first) {
                    found.push((t, first));
                }
            }
        });
        starts.extend(later.into_iter().filter(|&(_, first)| seen.insert(first)).map(|(t, _)| t));
        starts.sort_unstable();
    }
    let mut label = vec![NONE; len as usize];
    let mut spaces = Vec::new();
    let mut stack = Vec::new();
    for s in starts {
        let first = first_of(&group, s);
        if label[first as usize] != NONE {
            continue;
        }
        let Some(space) = g.space_of_tri(s) else { continue };
        let id = spaces.len() as u32;
        spaces.push(space);
        label[first as usize] = id;
        stack.push(first);
        while let Some(at) = stack.pop() {
            for &(_, to) in ways[ways.partition_point(|w| w.0 < at)..].iter().take_while(|w| w.0 == at) {
                if label[to as usize] == NONE {
                    label[to as usize] = id;
                    stack.push(to);
                }
            }
        }
    }
    let area = (0..len).into_par_iter().map(|t| if usable(t) { label[first_of(&group, t) as usize] } else { NONE }).collect();
    (area, spaces)
}

/// The triangles of each space in their order, and the spaces with an edge into another one.
#[allow(clippy::type_complexity)]
pub(super) fn list_spaces(g: &NavGraph) -> (HashMap<Space, Vec<u32>>, HashSet<Option<Space>>) {
    let lists = spans_by_space(g)
        .into_par_iter()
        .filter_map(|(space, spans)| {
            let mut list = Vec::with_capacity(spans.iter().map(|s| s.len()).sum());
            list.extend(spans.into_iter().flatten());
            (!list.is_empty()).then_some((space, list))
        })
        .collect();
    let crossing = each_triangle(g, |_, tri, found| {
        let space = g.meshes[tri.mesh as usize].space;
        for (&n, kind) in tri.next.iter().zip(tri.kind) {
            // Another triangle of the same navmesh is in the same space.
            if n != NONE && !matches!(kind, EdgeKind::Boundary | EdgeKind::Internal) {
                let target = g.space_of_tri(n);
                if target != space {
                    found.extend([space, target]);
                }
            }
        }
    });
    (lists, crossing.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{EdgeLink, Triangle};
    use proptest::prelude::*;

    /// Any triangle, right or wrong: corners and edges past the end, links up, down, one way
    /// and to nothing, deleted.
    fn a_triangle() -> impl Strategy<Value = Triangle> {
        (prop::array::uniform3(0u16..9), prop::array::uniform3(-1i16..9), prop::sample::select(vec![0u16, 0, 0, 1, 2, 4, 7, 8, 512])).prop_map(|(v, edges, flags)| Triangle { v, edges, flags, cover: 0 })
    }

    fn a_vertex() -> impl Strategy<Value = [f32; 3]> {
        let whole = (0i32..4, 0i32..4, 0i32..3).prop_map(|(x, y, z)| [x as f32 * 300.0, y as f32 * 300.0, z as f32 * 60.0]);
        prop_oneof![40 => whole, 1 => Just([f32::NAN, 0.0, 0.0]), 1 => Just([2.0e7, 0.0, 0.0])]
    }

    /// A few navmeshes in two worldspaces, an interior and nowhere.
    fn some_meshes() -> impl Strategy<Value = Vec<(NavMeshRecord, Option<Space>)>> {
        let link = (0u32..4, prop::option::weighted(0.95, 1u32..13), 0u16..9).prop_map(|(kind, navmesh, triangle)| EdgeLink { kind, navmesh, triangle });
        let space = prop::sample::select(vec![Some(Space::World(1)), Some(Space::World(1)), Some(Space::World(2)), Some(Space::Interior(7)), None]);
        let one = (
            prop::collection::vec(a_vertex(), 0..9),
            prop::collection::vec(a_triangle(), 0..9),
            prop::collection::vec(link, 0..7),
            prop::collection::vec(0u16..9, 0..3),
            space,
            prop::bool::weighted(0.1),
        );
        prop::collection::vec(one, 0..12).prop_map(|all| {
            let record = |(i, (mut vertices, triangles, edge_links, cover_triangles, space, off)): (usize, (Vec<_>, Vec<Triangle>, _, _, _, bool))| {
                // The plain way read the corners of a triangle without vertices of its own from
                // the next navmesh, or past the end of all: nothing to compare.
                if vertices.is_empty() && !triangles.is_empty() {
                    vertices.push([0.0; 3]);
                }
                let flags = if off { 0x800 } else { 0 };
                (NavMeshRecord { form_id: i as u32 + 1, flags, vertices, triangles, edge_links, cover_triangles, ..Default::default() }, space)
            };
            all.into_iter().enumerate().map(record).collect()
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2000))]
        #[test]
        fn the_graph_is_the_one_built_plainly(meshes in some_meshes()) {
            let input: Vec<Input> = meshes.iter().map(|(m, space)| (m, None, *space)).collect();
            let (mut fast, mut plain) = (NavGraph::assemble(&input), NavGraph::assemble_plainly(&input));
            prop_assert_eq!(fast.difference(&plain), None);
            // And again with some switched off and on.
            for m in [1, 3, 4] {
                fast.set_enabled(m, m % 2 == 0);
                plain.set_enabled(m, m % 2 == 0);
            }
            fast.compute_areas();
            plain.compute_areas_plainly();
            prop_assert_eq!(fast.difference(&plain), None);
        }
    }

    #[test]
    fn a_disabled_navmesh_and_a_deleted_triangle_are_among_the_cases() {
        // The flags the cases above use mean what they are used for.
        assert!(NavMeshRecord { flags: 0x800, ..Default::default() }.initially_disabled());
        assert_eq!((tri_flags::DELETED, tri_flags::WATER), (8, 512));
    }

    #[test]
    fn a_long_strip_over_many_tasks_is_one_area() {
        // One navmesh cannot hold more than 32,767 triangles: many, each linked to the next.
        let n = 3 * CHUNK as u32 + 5;
        let one = |i: u32| {
            let link = |to: u32| EdgeLink { kind: 0, navmesh: Some(to + 1), triangle: 0 };
            let (x, up) = (i as f32 * 10.0, (i % 2) as f32 * 10.0);
            let t = Triangle { v: [0, 1, 2], edges: [if i + 1 < n { 0 } else { 5 }, if i > 0 { 1 } else { 5 }, -1], flags: 3, cover: 0 };
            NavMeshRecord { form_id: i + 1, vertices: vec![[x, up, 0.0], [x + 10.0, up, 0.0], [x, up + 10.0, 0.0]], triangles: vec![t], edge_links: vec![link(i + 1), link(i.max(1) - 1)], ..Default::default() }
        };
        let meshes: Vec<NavMeshRecord> = (0..n).map(one).collect();
        let input: Vec<Input> = meshes.iter().map(|m| (m, None, Some(Space::World(1)))).collect();
        let g = NavGraph::assemble(&input);
        assert_eq!(g.area_space.len(), 1);
        assert!(g.area.iter().all(|&a| a == 0));
        assert_eq!(g.difference(&NavGraph::assemble_plainly(&input)), None);
    }
}
