//! The graph built one triangle after the other, as it was before [`super::assemble`]: what the
//! tests, and `examples/graph_check.rs` with a real load order, hold the parallel one against.

use super::*;

impl NavGraph {
    /// [`NavGraph::build`], one triangle after the other.
    pub fn build_plainly(lo: &LoadOrder, schema: &Schema, ix: &WorldIndex, records: &NavRecords) -> NavGraph {
        Self::build_on(lo, schema, ix, records, NavGraph::assemble_plainly)
    }

    /// [`NavGraph::assemble`], one triangle after the other.
    pub fn assemble_plainly(input: &[(&NavMeshRecord, Option<u32>, Option<Space>)]) -> NavGraph {
        let mut g = NavGraph::default();
        let recs: Vec<&NavMeshRecord> = input.iter().map(|i| i.0).collect();
        // Meshes, vertices and triangles (edges resolved below).
        for &(m, cell, space) in input {
            g.stats.navmeshes_without_space += space.is_none() as usize;
            let mi = g.meshes.len() as u32;
            g.by_form.insert(m.form_id, mi);
            let first_vertex = g.vertices.len() as u32;
            let nv = m.vertices.len() as u32;
            g.vertices.extend_from_slice(&m.vertices);
            let first_tri = g.tris.len() as u32;
            for t in &m.triangles {
                let ok = t.v.iter().all(|&v| (v as u32) < nv);
                // Corners not finite, far out or spread over many cells: broken data.
                let sane = ok && sane_corners(t.v.map(|v| m.vertices[v as usize]));
                g.stats.bad_triangles += (ok && !sane) as usize;
                let ok = ok && sane;
                g.tris.push(NavTri {
                    mesh: mi,
                    v: if ok { t.v.map(|v| first_vertex + v as u32) } else { [first_vertex; 3] },
                    next: [NONE; 3],
                    kind: [EdgeKind::Boundary; 3],
                    // A triangle with a bad vertex index or broken corners is left out
                    // of paths (and of the point index).
                    flags: if ok { t.flags } else { t.flags | tri_flags::DELETED },
                    cover: false,
                });
            }
            for &c in &m.cover_triangles {
                if let Some(t) = g.tris.get_mut((first_tri + c as u32) as usize).filter(|_| (c as usize) < m.triangles.len()) {
                    t.cover = true;
                }
            }
            g.meshes.push(NavMesh {
                form_id: m.form_id,
                cell,
                space,
                first_tri,
                tri_count: m.triangles.len() as u32,
                first_vertex,
                enabled: !m.initially_disabled(),
                initially_enabled: !m.initially_disabled(),
            });
        }
        // Edges.
        for (mi, m) in recs.iter().enumerate() {
            let first = g.meshes[mi].first_tri;
            for (ti, t) in m.triangles.iter().enumerate() {
                let gi = (first + ti as u32) as usize;
                for e in 0..3 {
                    let v = t.edges[e];
                    let (next, kind) = if t.edge_is_link(e) {
                        let target = (v >= 0)
                            .then(|| m.edge_links.get(v as usize))
                            .flatten()
                            .and_then(|l| {
                                let om = *g.by_form.get(&l.navmesh?)?;
                                let o = &g.meshes[om as usize];
                                ((l.triangle as u32) < o.tri_count).then_some((o.first_tri + l.triangle as u32, l.kind))
                            });
                        match target {
                            None => {
                                g.stats.unresolved_links += 1;
                                (NONE, EdgeKind::Boundary)
                            }
                            Some((n, link_kind::LEDGE_UP)) => (n, EdgeKind::LedgeUp),
                            Some((n, link_kind::LEDGE_DOWN)) => (n, EdgeKind::LedgeDown),
                            Some((n, _)) => (n, EdgeKind::Portal),
                        }
                    } else if v >= 0 && (v as usize) < m.triangles.len() {
                        (first + v as u32, EdgeKind::Internal)
                    } else {
                        (NONE, EdgeKind::Boundary)
                    };
                    match kind {
                        EdgeKind::Boundary => g.stats.boundary_edges += 1,
                        EdgeKind::Internal => g.stats.internal_edges += 1,
                        EdgeKind::Portal => g.stats.portal_edges += 1,
                        EdgeKind::LedgeUp | EdgeKind::LedgeDown => g.stats.ledge_edges += 1,
                    }
                    g.tris[gi].next[e] = next;
                    g.tris[gi].kind[e] = kind;
                }
            }
        }
        g.join_one_way_portals_plainly();
        // One-way edges, for the backwards search (#2870): a forward step whose landing
        // triangle does not link back at it would otherwise be invisible from the goal.
        for t in 0..g.tris.len() as u32 {
            for e in 0..3 {
                let (n, kind) = (g.tris[t as usize].next[e], g.tris[t as usize].kind[e]);
                if n == NONE || matches!(kind, EdgeKind::Boundary) {
                    continue;
                }
                if kind == EdgeKind::LedgeDown {
                    g.ledge_down_edges.push((t, e as u8));
                }
                if kind == EdgeKind::LedgeUp {
                    g.ledge_up_edges.push((t, e as u8));
                }
                if !g.tris[n as usize].next.contains(&t) {
                    g.links_into.entry(n).or_default().push((t, e as u8));
                }
            }
        }
        // Outline vertices.
        g.boundary_vertex = vec![false; g.vertices.len()];
        for t in &g.tris {
            // A triangle with a bad vertex index (deleted above) has no vertices of its own:
            // in a navmesh with triangles but no vertices its index is past the end.
            if t.has(tri_flags::DELETED) {
                continue;
            }
            for e in 0..3 {
                if !matches!(t.kind[e], EdgeKind::Internal | EdgeKind::Portal) {
                    g.boundary_vertex[t.v[e] as usize] = true;
                    g.boundary_vertex[t.v[(e + 1) % 3] as usize] = true;
                }
            }
        }
        // Buckets.
        let mut spans: HashMap<Space, Vec<Range<u32>>> = HashMap::new();
        for m in &g.meshes {
            if let Some(space) = m.space {
                spans.entry(space).or_default().push(m.first_tri..m.first_tri + m.tri_count);
            }
        }
        let touched = |t: u32| {
            let t = &g.tris[t as usize];
            (!t.has(tri_flags::DELETED)).then(|| bounds(t.v.map(|v| g.vertices[v as usize])))
        };
        g.buckets = spans.into_par_iter().map(|(space, spans)| (space, Squares::build(&spans, touched))).collect();
        g.stats.navmeshes = g.meshes.len();
        g.stats.triangles = g.tris.len();
        g.stats.vertices = g.vertices.len();
        g.up = (0..g.tris.len() as u32).map(|t| slope_cos(g.corners(t))).collect();
        g.compute_areas_plainly();
        g
    }

    /// See `assemble::join_one_way_portals`.
    fn join_one_way_portals_plainly(&mut self) {
        let ends = |g: &NavGraph, t: u32, e: usize| {
            let v = g.tris[t as usize].v;
            (g.vertices[v[e] as usize], g.vertices[v[(e + 1) % 3] as usize])
        };
        let same = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).abs() <= EDGE_MATCH && (a[1] - b[1]).abs() <= EDGE_MATCH && (a[2] - b[2]).abs() <= EDGE_MATCH;
        let meets = |g: &NavGraph, (p, q): ([f32; 3], [f32; 3]), t: u32, e: usize| {
            let (a, b) = ends(g, t, e);
            (same(p, a) && same(q, b)) || (same(p, b) && same(q, a))
        };
        let mut fixes: Vec<(u32, usize, u32)> = Vec::new();
        for t in 0..self.tris.len() as u32 {
            let tri = self.tris[t as usize];
            if tri.has(tri_flags::DELETED) {
                continue;
            }
            for e in 0..3 {
                let n = tri.next[e];
                if tri.kind[e] != EdgeKind::Portal || n == NONE || self.tris[n as usize].next.contains(&t) || self.tris[n as usize].has(tri_flags::DELETED) {
                    continue;
                }
                let edge = ends(self, t, e);
                let Some(ne) = (0..3).find(|&ne| meets(self, edge, n, ne)) else { continue };
                let nt = self.tris[n as usize];
                let stale = match nt.kind[ne] {
                    EdgeKind::Boundary => true,
                    EdgeKind::Portal => nt.next[ne] == NONE || !(0..3).any(|me| meets(self, edge, nt.next[ne], me)),
                    _ => false,
                };
                if stale {
                    fixes.push((n, ne, t));
                }
            }
        }
        for (n, ne, t) in fixes {
            self.tris[n as usize].next[ne] = t;
            self.tris[n as usize].kind[ne] = EdgeKind::Portal;
            self.stats.portals_joined_back += 1;
        }
    }

    /// [`NavGraph::compute_areas`], one triangle after the other.
    pub fn compute_areas_plainly(&mut self) {
        self.drop_door_links_cache.take();
        self.ways_changed();
        self.area = vec![NONE; self.tris.len()];
        self.area_space.clear();
        self.free_areas.clear();
        self.area_triangles.clear();
        self.cross_space_edges.clear();
        for (i, tri) in self.tris.iter().enumerate() {
            let space = self.meshes[tri.mesh as usize].space;
            if let Some(space) = space {
                self.area_triangles.entry(space).or_default().push(i as u32);
            }
            for (&n, kind) in tri.next.iter().zip(tri.kind) {
                if n != NONE && kind != EdgeKind::Boundary {
                    let target = self.space_of_tri(n);
                    if target != space {
                        self.cross_space_edges.extend([space, target]);
                    }
                }
            }
        }
        let mut stack = Vec::new();
        for s in 0..self.tris.len() as u32 {
            if self.area[s as usize] != NONE || !self.usable(s) {
                continue;
            }
            let Some(space) = self.space_of_tri(s) else { continue };
            let id = self.area_space.len() as u32;
            self.area_space.push(space);
            self.flood_area(s, id, &mut stack);
        }
        self.area_doors.clear();
        self.incoming_doors_by_area.clear();
        for (&from, list) in &self.doors {
            let a = self.area[from as usize];
            if a != NONE {
                self.area_doors.entry(a).or_default().extend((0..list.len()).map(|i| (from, i)));
            }
            for (i, door) in list.iter().enumerate() {
                let to = self.area[door.to as usize];
                if to != NONE {
                    self.incoming_doors_by_area.entry(to).or_default().push((from, i));
                }
            }
        }
        for v in self.area_doors.values_mut() {
            v.sort_unstable();
        }
    }

    /// What is not the same in two graphs, if anything: every array and table, numbers bit
    /// for bit. Doors leaving and arriving are compared as sets, because their order comes
    /// from a hash map's.
    pub fn difference(&self, other: &NavGraph) -> Option<String> {
        fn lists<K: Ord + Copy + std::hash::Hash, V: Ord + Clone>(m: &HashMap<K, Vec<V>>) -> std::collections::BTreeMap<K, Vec<V>> {
            let sorted = |v: &Vec<V>| {
                let mut v = v.clone();
                v.sort_unstable();
                v
            };
            m.iter().map(|(&k, v)| (k, sorted(v))).collect()
        }
        let mesh = |m: &NavMesh| (m.form_id, m.cell, m.space, m.first_tri, m.tri_count, m.first_vertex, m.enabled, m.initially_enabled);
        let tri = |t: &NavTri| (t.mesh, t.v, t.next, t.kind, t.flags, t.cover);
        let first = |n: usize, same: &(dyn Fn(usize) -> bool + Sync)| (0..n).into_par_iter().find_first(|&i| !same(i));
        let (a, b) = (self, other);
        let sizes = |g: &NavGraph| [g.meshes.len(), g.tris.len(), g.vertices.len(), g.boundary_vertex.len(), g.up.len(), g.area.len(), g.area_space.len(), g.cut.len()];
        if sizes(a) != sizes(b) {
            return Some(format!("sizes {:?} and {:?}", sizes(a), sizes(b)));
        }
        type Array<'a> = (&'static str, usize, &'a (dyn Fn(usize) -> bool + Sync));
        let arrays: [Array<'_>; 8] = [
            ("mesh", a.meshes.len(), &|i| mesh(&a.meshes[i]) == mesh(&b.meshes[i])),
            ("triangle", a.tris.len(), &|i| tri(&a.tris[i]) == tri(&b.tris[i])),
            ("vertex", a.vertices.len(), &|i| a.vertices[i].map(f32::to_bits) == b.vertices[i].map(f32::to_bits)),
            ("outline vertex", a.boundary_vertex.len(), &|i| a.boundary_vertex[i] == b.boundary_vertex[i]),
            ("slope", a.up.len(), &|i| a.up[i].to_bits() == b.up[i].to_bits() || (a.up[i].is_nan() && b.up[i].is_nan())),
            ("area", a.area.len(), &|i| a.area[i] == b.area[i]),
            ("space of area", a.area_space.len(), &|i| a.area_space[i] == b.area_space[i]),
            ("cut", a.cut.len(), &|i| a.cut[i] == b.cut[i]),
        ];
        for (name, n, same) in arrays {
            if let Some(i) = first(n, same) {
                return Some(format!("{name} {i}"));
            }
        }
        let door = |e: &DoorEdge| (e.door, e.to_door, e.arrival.map(f32::to_bits), e.arrival_heading.to_bits(), e.to, e.door_at.map(|p| p.map(f32::to_bits)));
        let tables = [
            ("by_form", a.by_form == b.by_form),
            ("doors", a.doors.len() == b.doors.len() && a.doors.iter().all(|(t, l)| b.doors.get(t).is_some_and(|m| l.iter().map(door).eq(m.iter().map(door))))),
            ("doors_into", lists(&a.doors_into) == lists(&b.doors_into)),
            ("links_into", a.links_into == b.links_into),
            ("ledges down", a.ledge_down_edges == b.ledge_down_edges),
            ("ledges up", a.ledge_up_edges == b.ledge_up_edges),
            ("door locks", a.door_locks == b.door_locks),
            ("disabled doors", a.disabled_doors == b.disabled_doors),
            ("minimal use", a.minimal_use_authored == b.minimal_use_authored && a.minimal_use_doors == b.minimal_use_doors),
            ("area_doors", lists(&a.area_doors) == lists(&b.area_doors)),
            ("incoming doors", lists(&a.incoming_doors_by_area) == lists(&b.incoming_doors_by_area)),
            ("doors in place", a.in_place == b.in_place && lists(&a.door_tris) == lists(&b.door_tris)),
            ("obstacles", a.obstacles == b.obstacles && a.obstacles_placed == b.obstacles_placed && a.cut_overhead == b.cut_overhead),
            ("triangles of spaces", a.area_triangles == b.area_triangles),
            ("free areas", a.free_areas == b.free_areas),
            ("crossing edges", a.cross_space_edges == b.cross_space_edges),
            ("buckets", a.buckets == b.buckets),
            ("runtime portals", a.runtime_portals == b.runtime_portals),
            ("counts", format!("{:?}", a.stats) == format!("{:?}", b.stats)),
        ];
        tables.iter().find(|t| !t.1).map(|t| t.0.to_string())
    }
}
