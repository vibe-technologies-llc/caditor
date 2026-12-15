#[cfg(test)]
mod cone_tests;
#[cfg(test)]
mod cylinder_tests;
mod meridian;
#[cfg(test)]
mod partial_tests;
mod round;
mod round_fit;
#[cfg(test)]
mod sphere_tests;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    f64::consts::{FRAC_PI_2, PI, TAU},
};

use caditor_geometry::{Aabb, Maths, Plane, Point2, Point3, Vector3, larger};
use thiserror::Error;

use self::{
    round::{
        Meeting, Round, Rounded, Seam, fit_tolerance, meeting_circle, plane_meeting, rounded,
        wrapped,
    },
    round_fit::Form,
};
use crate::{
    curve::Circle,
    interrupt::{self, Interrupted},
    interval::Interval,
    sense::Sense,
    surface::{PlaneSurface, Surface},
    tessellation::EdgePolyline,
    tolerance::{LINEAR_RESOLUTION, MAX_SIZE},
    topology::{BuildError, EdgeId, FaceId, ShellId, Solid, SolidBuilder, VertexId},
};

pub const MAX_FACETED_FACES: usize = 20_000;
pub const MAX_FILLED_HOLE_EDGES: usize = 64;
const WELD_FRACTION: f64 = 1e-9;
const NOISE_FRACTION: f64 = 4e-7;
const FLAT_ANGLE_COSINE: f64 = 0.999_999_995;
const SNAP_WEIGHT: f64 = 1e-6;
const SNAP_RESIDUAL: f64 = 0.1 * LINEAR_RESOLUTION;
const COLLINEAR_FRACTION: f64 = 1e-9;
const MERGE_ATTEMPTS: usize = 8;
const VOID_VOLUME_FRACTION: f64 = 1e-12;
const RECOGNITION_REACH: usize = 16;
const AXIS_ALIGNED: f64 = 1e-9;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriangleMesh {
    pub positions: Vec<Point3>,
    pub triangles: Vec<[usize; 3]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaceMesh {
    pub mesh: TriangleMesh,
    pub faces: Vec<FaceId>,
    pub edges: Vec<EdgePolyline>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshRepairs {
    pub welded: usize,
    pub degenerate: usize,
    pub duplicate: usize,
    pub flipped: usize,
    pub inverted_shells: usize,
    pub filled_holes: usize,
    pub open_shells: usize,
    pub tangled_shells: usize,
    pub sealed_voids: usize,
    pub kept_triangles: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FaceFitting {
    #[default]
    Flat,
    Rounds,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FacetedSolids {
    pub solids: Vec<Solid>,
    pub repairs: MeshRepairs,
    pub faces: usize,
    pub sources: Vec<Vec<Vec<usize>>>,
    pub cylinders: usize,
    pub cones: usize,
    pub spheres: usize,
    pub tori: usize,
    pub unbuilt_rounds: usize,
    pub fit_tolerance: f64,
}

#[derive(Clone, Debug, PartialEq, Error)]
pub enum FacetedError {
    #[error("it holds no triangles")]
    NoTriangles,
    #[error(
        "no part of it is a closed surface ({open_edges} of its edges border only one \
         triangle), so it does not enclose a solid"
    )]
    NotClosed { open_edges: usize },
    #[error(
        "it has {faces} faces even after its flat areas are joined, more than the \
         {MAX_FACETED_FACES} caditor takes from one mesh; reduce its triangles in a mesh editor"
    )]
    TooDetailed { faces: usize },
    #[error(
        "a corner of it lies more than {MAX_SIZE} mm from its origin, farther than caditor models"
    )]
    TooFar,
    #[error("a solid could not be built from it: {0}")]
    Build(BuildError),
    #[error(transparent)]
    Cancelled(#[from] Interrupted),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Welding {
    Near,
    AlongEdges,
}

pub fn faceted_solids(
    mesh: &TriangleMesh,
    fitting: FaceFitting,
) -> Result<FacetedSolids, FacetedError> {
    match faceted_welded(mesh, Welding::Near, fitting) {
        Err(FacetedError::NotClosed { .. }) => faceted_welded(mesh, Welding::AlongEdges, fitting),
        built => built,
    }
}

fn faceted_welded(
    mesh: &TriangleMesh,
    welding: Welding,
    fitting: FaceFitting,
) -> Result<FacetedSolids, FacetedError> {
    let mut repairs = MeshRepairs::default();

    let (welded, welded_sources) = weld(mesh, welding, &mut repairs)?;

    interrupt::check()?;

    let (mut triangles, cleaned) = clean(&welded.positions, &welded.triangles, &mut repairs);

    if triangles.is_empty() {
        return Err(FacetedError::NoTriangles);
    }

    interrupt::check()?;

    let mut sources: Vec<Option<usize>> = cleaned
        .into_iter()
        .map(|kept| welded_sources.get(kept).copied())
        .collect();

    repairs.filled_holes = fill_holes(&mut triangles);
    sources.resize(triangles.len(), None);
    interrupt::check()?;

    let positions = welded.positions;
    let shells = shells(&positions, &triangles, &sources, &mut repairs)?;

    if shells.is_empty() {
        let open_edges = open_edge_count(&triangles);

        return Err(FacetedError::NotClosed { open_edges });
    }

    let noise = noise_of(&positions);
    let round_tolerance = match fitting {
        FaceFitting::Flat => None,
        FaceFitting::Rounds => Some(fit_tolerance(&positions, &triangles, noise)),
    };
    let mut solids = Vec::with_capacity(shells.len());
    let mut face_sources = Vec::with_capacity(shells.len());
    let mut faces = 0usize;
    let mut cylinders = 0usize;
    let mut cones = 0usize;
    let mut spheres = 0usize;
    let mut tori = 0usize;
    let mut unbuilt_rounds = 0usize;

    for shell in &shells {
        interrupt::check()?;

        let room = MAX_FACETED_FACES.saturating_sub(faces);
        let built = shell_solid(&positions, shell, noise, room, round_tolerance)?;

        faces += built.faces;
        cylinders += built.cylinders;
        cones += built.cones;
        spheres += built.spheres;
        tori += built.tori;
        unbuilt_rounds += built.unbuilt_rounds;

        if built.kept_triangles {
            repairs.kept_triangles += 1;
        }

        solids.push(built.solid);
        face_sources.push(built.sources);
    }
    Ok(FacetedSolids {
        solids,
        repairs,
        faces,
        sources: face_sources,
        cylinders,
        cones,
        spheres,
        tori,
        unbuilt_rounds,
        fit_tolerance: round_tolerance.unwrap_or(0.0),
    })
}

fn weld(
    mesh: &TriangleMesh,
    welding: Welding,
    repairs: &mut MeshRepairs,
) -> Result<(TriangleMesh, Vec<usize>), FacetedError> {
    let finite: Vec<Point3> = mesh
        .positions
        .iter()
        .copied()
        .filter(|point| point.is_finite())
        .collect();

    if finite
        .iter()
        .any(|point| point.abs().max_element() > MAX_SIZE)
    {
        return Err(FacetedError::TooFar);
    }

    let bounds = Aabb::from_points(finite).ok_or(FacetedError::NoTriangles)?;
    let reach = (bounds.diagonal() * WELD_FRACTION).max(LINEAR_RESOLUTION);
    let given = mesh.positions.len();
    let collapsed = match welding {
        Welding::Near => None,
        Welding::AlongEdges => collapsed_short_edges(mesh, reach)?,
    };
    let mesh = collapsed.as_ref().unwrap_or(mesh);
    let sealed = match welding {
        Welding::Near => Vec::new(),
        Welding::AlongEdges => sealed_vertices(mesh),
    };
    let mut cells: BTreeMap<[i64; 3], Vec<usize>> = BTreeMap::new();
    let mut positions: Vec<Point3> = Vec::new();
    let mut renumbered: Vec<Option<usize>> = Vec::with_capacity(mesh.positions.len());

    for (index, point) in mesh.positions.iter().enumerate() {
        if !point.is_finite() {
            renumbered.push(None);
            continue;
        }

        if sealed.get(index).copied().unwrap_or(false) {
            positions.push(*point);
            renumbered.push(Some(positions.len() - 1));
            continue;
        }

        let key = (*point / reach)
            .floor()
            .to_array()
            .map(|value| value as i64);
        let welded = neighbouring_cells(key)
            .filter_map(|cell| cells.get(&cell))
            .flatten()
            .copied()
            .filter(|kept| point.distance(self::point(&positions, *kept)) <= reach)
            .min_by(|a, b| {
                point
                    .distance(self::point(&positions, *a))
                    .total_cmp(&point.distance(self::point(&positions, *b)))
            });

        let index = welded.unwrap_or_else(|| {
            positions.push(*point);

            let index = positions.len() - 1;

            cells.entry(key).or_default().push(index);
            index
        });

        renumbered.push(Some(index));
    }

    repairs.welded = given.saturating_sub(positions.len());

    let mut triangles = Vec::with_capacity(mesh.triangles.len());
    let mut sources = Vec::with_capacity(mesh.triangles.len());

    for (source, corners) in mesh.triangles.iter().enumerate() {
        let mapped = corners.map(|corner| renumbered.get(corner).copied().flatten());
        match mapped {
            [Some(a), Some(b), Some(c)] => {
                triangles.push([a, b, c]);
                sources.push(source);
            }

            _ => repairs.degenerate += 1,
        }
    }
    Ok((
        TriangleMesh {
            positions,
            triangles,
        },
        sources,
    ))
}

fn collapsed_short_edges(
    mesh: &TriangleMesh,
    reach: f64,
) -> Result<Option<TriangleMesh>, FacetedError> {
    let short = |a: usize, b: usize| {
        let (Some(from), Some(to)) = (mesh.positions.get(a), mesh.positions.get(b)) else {
            return None;
        };

        let length = from.distance(*to);
        (a != b && length <= reach).then_some((length, a.min(b), a.max(b)))
    };
    let mut pending: Vec<(f64, usize, usize)> = mesh
        .triangles
        .iter()
        .flat_map(|triangle| half_edges(*triangle))
        .filter_map(|(a, b)| short(a, b))
        .collect();

    if pending.is_empty() {
        return Ok(None);
    }

    let mut corners = mesh.triangles.clone();
    let mut at: Vec<Vec<usize>> = vec![Vec::new(); mesh.positions.len()];
    let mut merged_into: Vec<usize> = (0..mesh.positions.len()).collect();
    let mut collapses = 0usize;

    for (index, triangle) in corners.iter().enumerate() {
        for corner in triangle {
            if let Some(list) = at.get_mut(*corner) {
                list.push(index);
            }
        }
    }

    while !pending.is_empty() {
        interrupt::check()?;

        pending.sort_by(|first, second| {
            first
                .0
                .total_cmp(&second.0)
                .then((first.1, first.2).cmp(&(second.1, second.2)))
        });
        pending.dedup_by(|first, second| (first.1, first.2) == (second.1, second.2));

        let mut next = Vec::new();

        for (_, kept, gone) in pending {
            let alive = |vertex: usize| merged_into.get(vertex) == Some(&vertex);

            if !alive(kept) || !alive(gone) || !collapsible(&corners, &at, kept, gone) {
                continue;
            }

            let moved: Vec<usize> = at
                .get_mut(gone)
                .map(std::mem::take)
                .unwrap_or_default()
                .into_iter()
                .filter(|triangle| corners.get(*triangle).is_some_and(|c| !c.contains(&kept)))
                .collect();

            for triangle in &moved {
                if let Some(slot) = corners.get_mut(*triangle) {
                    for corner in slot.iter_mut().filter(|corner| **corner == gone) {
                        *corner = kept;
                    }
                }
            }

            if let Some(list) = at.get_mut(kept) {
                list.extend(moved);
            }

            if let Some(slot) = merged_into.get_mut(gone) {
                *slot = kept;
            }

            collapses += 1;
            next.extend(
                neighbours(&corners, &at, kept)
                    .into_iter()
                    .filter_map(|neighbour| short(kept, neighbour)),
            );
        }

        pending = next;
    }

    if collapses == 0 {
        return Ok(None);
    }

    let root = |mut vertex: usize| {
        while let Some(&into) = merged_into.get(vertex) {
            if into == vertex {
                break;
            }

            vertex = into;
        }
        vertex
    };
    let mut renumbered = vec![usize::MAX; mesh.positions.len()];
    let mut positions = Vec::with_capacity(mesh.positions.len().saturating_sub(collapses));

    for (vertex, point) in mesh.positions.iter().enumerate() {
        if merged_into.get(vertex) == Some(&vertex)
            && let Some(slot) = renumbered.get_mut(vertex)
        {
            *slot = positions.len();
            positions.push(*point);
        }
    }

    let triangles = corners
        .iter()
        .map(|triangle| {
            triangle.map(|corner| renumbered.get(root(corner)).copied().unwrap_or(usize::MAX))
        })
        .collect();
    Ok(Some(TriangleMesh {
        positions,
        triangles,
    }))
}

fn live(corners: &[[usize; 3]], triangle: usize) -> Option<[usize; 3]> {
    corners
        .get(triangle)
        .copied()
        .filter(|[a, b, c]| a != b && b != c && a != c)
}

fn neighbours(corners: &[[usize; 3]], at: &[Vec<usize>], vertex: usize) -> BTreeSet<usize> {
    at.get(vertex)
        .into_iter()
        .flatten()
        .filter_map(|triangle| live(corners, *triangle))
        .flatten()
        .filter(|corner| *corner != vertex)
        .collect()
}

fn collapsible(corners: &[[usize; 3]], at: &[Vec<usize>], kept: usize, gone: usize) -> bool {
    let sharing: Vec<[usize; 3]> = at
        .get(kept)
        .into_iter()
        .flatten()
        .filter_map(|triangle| live(corners, *triangle))
        .filter(|triangle| triangle.contains(&gone))
        .collect();

    if sharing.len() != 2 {
        return false;
    }

    let opposite: BTreeSet<usize> = sharing
        .iter()
        .flatten()
        .copied()
        .filter(|corner| *corner != kept && *corner != gone)
        .collect();
    let common: BTreeSet<usize> = neighbours(corners, at, kept)
        .intersection(&neighbours(corners, at, gone))
        .copied()
        .collect();
    let spans_opposite = |vertex: usize| {
        at.get(vertex)
            .into_iter()
            .flatten()
            .filter_map(|triangle| live(corners, *triangle))
            .any(|triangle| opposite.iter().all(|corner| triangle.contains(corner)))
    };

    opposite.len() == 2 && common == opposite && !(spans_opposite(kept) && spans_opposite(gone))
}

fn sealed_vertices(mesh: &TriangleMesh) -> Vec<bool> {
    let mut users: BTreeMap<(usize, usize), usize> = BTreeMap::new();

    for triangle in mesh
        .triangles
        .iter()
        .filter(|[a, b, c]| a != b && b != c && a != c)
    {
        for edge in half_edges(*triangle) {
            *users.entry(undirected(edge)).or_default() += 1;
        }
    }

    let mut sealed = vec![false; mesh.positions.len()];
    let mut open = vec![false; mesh.positions.len()];

    for ((a, b), count) in users {
        for vertex in [a, b] {
            if let Some(slot) = sealed.get_mut(vertex) {
                *slot = true;
            }

            if count != 2
                && let Some(slot) = open.get_mut(vertex)
            {
                *slot = true;
            }
        }
    }
    sealed
        .into_iter()
        .zip(open)
        .map(|(touched, open)| touched && !open)
        .collect()
}

fn neighbouring_cells([x, y, z]: [i64; 3]) -> impl Iterator<Item = [i64; 3]> {
    (-1..=1).flat_map(move |dx| {
        (-1..=1).flat_map(move |dy| {
            (-1..=1).map(move |dz| {
                [
                    x.saturating_add(dx),
                    y.saturating_add(dy),
                    z.saturating_add(dz),
                ]
            })
        })
    })
}

fn point(positions: &[Point3], index: usize) -> Point3 {
    positions.get(index).copied().unwrap_or(Point3::ZERO)
}

fn area_vector(positions: &[Point3], triangle: [usize; 3]) -> Vector3 {
    let [a, b, c] = triangle.map(|index| point(positions, index));
    (b - a).cross(c - a)
}

fn clean(
    positions: &[Point3],
    triangles: &[[usize; 3]],
    repairs: &mut MeshRepairs,
) -> (Vec<[usize; 3]>, Vec<usize>) {
    let scale =
        Aabb::from_points(positions.iter().copied()).map_or(0.0, |bounds| bounds.diagonal());
    let tiny = (scale * WELD_FRACTION).powi(2);
    let mut seen = BTreeSet::new();
    let mut kept = Vec::with_capacity(triangles.len());
    let mut kept_indices = Vec::with_capacity(triangles.len());

    for (index, triangle) in triangles.iter().enumerate() {
        let [a, b, c] = *triangle;

        if a == b || b == c || a == c || area_vector(positions, *triangle).length() <= tiny {
            repairs.degenerate += 1;
            continue;
        }

        let mut key = *triangle;

        key.sort_unstable();

        if !seen.insert(key) {
            repairs.duplicate += 1;
            continue;
        }

        kept.push(*triangle);
        kept_indices.push(index);
    }
    (kept, kept_indices)
}

fn half_edges(triangle: [usize; 3]) -> [(usize, usize); 3] {
    let [a, b, c] = triangle;
    [(a, b), (b, c), (c, a)]
}

fn undirected(edge: (usize, usize)) -> (usize, usize) {
    (edge.0.min(edge.1), edge.0.max(edge.1))
}

fn edge_users(triangles: &[[usize; 3]]) -> BTreeMap<(usize, usize), Vec<usize>> {
    let mut users: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();

    for (index, triangle) in triangles.iter().enumerate() {
        for edge in half_edges(*triangle) {
            users.entry(undirected(edge)).or_default().push(index);
        }
    }
    users
}

fn open_edge_count(triangles: &[[usize; 3]]) -> usize {
    edge_users(triangles)
        .values()
        .filter(|users| users.len() == 1)
        .count()
}

fn fill_holes(triangles: &mut Vec<[usize; 3]>) -> usize {
    let mut directed: BTreeMap<(usize, usize), usize> = BTreeMap::new();

    for triangle in triangles.iter() {
        for edge in half_edges(*triangle) {
            *directed.entry(edge).or_default() += 1;
        }
    }

    let mut needed: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

    for ((from, to), count) in &directed {
        let reverse = directed.get(&(*to, *from)).copied().unwrap_or(0);

        if *count == 1 && reverse == 0 {
            needed.entry(*to).or_default().push(*from);
        }
    }

    let mut used: BTreeSet<usize> = BTreeSet::new();
    let mut filled = 0;
    let starts: Vec<usize> = needed.keys().copied().collect();

    for start in starts {
        if used.contains(&start) {
            continue;
        }

        let mut hole = vec![start];
        let mut at = start;

        let closed = loop {
            let Some([next]) = needed.get(&at).map(Vec::as_slice) else {
                break false;
            };

            if *next == start {
                break true;
            }

            if hole.contains(next) || hole.len() > MAX_FILLED_HOLE_EDGES {
                break false;
            }

            hole.push(*next);
            at = *next;
        };

        if !closed || hole.len() < 3 {
            continue;
        }

        used.extend(hole.iter().copied());

        let Some((first, rest)) = hole.split_first() else {
            continue;
        };

        for pair in rest.windows(2) {
            if let [b, c] = pair {
                triangles.push([*first, *b, *c]);
            }
        }

        filled += 1;
    }
    filled
}

struct Shell {
    triangles: Vec<[usize; 3]>,
    sources: Vec<Option<usize>>,
}

fn signed_volume(positions: &[Point3], triangles: &[[usize; 3]]) -> f64 {
    triangles
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|index| point(positions, index));
            a.dot(b.cross(c)) / 6.0
        })
        .sum()
}

fn shells(
    positions: &[Point3],
    triangles: &[[usize; 3]],
    sources: &[Option<usize>],
    repairs: &mut MeshRepairs,
) -> Result<Vec<Shell>, FacetedError> {
    let users = edge_users(triangles);
    let mut component = vec![usize::MAX; triangles.len()];
    let mut oriented: Vec<[usize; 3]> = triangles.to_vec();
    let mut shells: Vec<(Vec<usize>, bool, bool)> = Vec::new();

    for seed in 0..triangles.len() {
        if component.get(seed) != Some(&usize::MAX) {
            continue;
        }

        interrupt::check()?;

        let id = shells.len();
        let mut members = vec![seed];
        let mut open = false;
        let mut tangled = false;

        if let Some(slot) = component.get_mut(seed) {
            *slot = id;
        }

        let mut queue = VecDeque::from([seed]);

        while let Some(current) = queue.pop_front() {
            let Some(triangle) = oriented.get(current).copied() else {
                continue;
            };

            for edge in half_edges(triangle) {
                let Some(sharing) = users.get(&undirected(edge)) else {
                    continue;
                };

                if sharing.len() != 2 {
                    open = true;
                }

                for &other in sharing.iter().filter(|other| **other != current) {
                    let Some(neighbour) = oriented.get(other).copied() else {
                        continue;
                    };
                    let agrees = half_edges(neighbour).contains(&(edge.1, edge.0));
                    let assigned = component.get(other).copied().unwrap_or(usize::MAX);
                    if assigned == usize::MAX {
                        if !agrees && let Some(slot) = oriented.get_mut(other) {
                            slot.swap(1, 2);
                            repairs.flipped += 1;
                        }

                        if let Some(slot) = component.get_mut(other) {
                            *slot = id;
                        }

                        members.push(other);
                        queue.push_back(other);
                    } else if !agrees && sharing.len() == 2 {
                        tangled = true;
                    }
                }
            }
        }

        shells.push((members, open, tangled));
    }

    let mut closed: Vec<(Shell, f64)> = Vec::new();

    for (members, open, tangled) in shells {
        if open {
            repairs.open_shells += 1;
            continue;
        }

        if tangled {
            repairs.tangled_shells += 1;
            continue;
        }

        let shell = Shell {
            triangles: members
                .iter()
                .filter_map(|index| oriented.get(*index).copied())
                .collect(),
            sources: members
                .iter()
                .map(|index| sources.get(*index).copied().flatten())
                .collect(),
        };
        let volume = signed_volume(positions, &shell.triangles);

        closed.push((shell, volume));
    }

    let largest = closed
        .iter()
        .map(|(_, volume)| volume.abs())
        .fold(0.0, larger);
    let boxes: Vec<Option<Aabb>> = closed
        .iter()
        .map(|(shell, _)| {
            Aabb::from_points(
                shell
                    .triangles
                    .iter()
                    .flatten()
                    .map(|index| point(positions, *index)),
            )
        })
        .collect();
    let mut kept = Vec::new();

    for (index, (shell, volume)) in closed.iter().enumerate() {
        if volume.abs() <= largest * VOID_VOLUME_FRACTION {
            repairs.tangled_shells += 1;
            continue;
        }

        let inside_another = boxes.get(index).copied().flatten().is_some_and(|inner| {
            boxes
                .iter()
                .zip(&closed)
                .enumerate()
                .any(|(other, (outer, (_, outer_volume)))| {
                    other != index
                        && outer_volume.abs() > volume.abs()
                        && outer.is_some_and(|outer| encloses(&outer, &inner))
                })
        });

        if *volume < 0.0 && inside_another {
            repairs.sealed_voids += 1;
            continue;
        }

        let triangles = if *volume < 0.0 {
            repairs.inverted_shells += 1;
            shell
                .triangles
                .iter()
                .map(|[a, b, c]| [*a, *c, *b])
                .collect()
        } else {
            shell.triangles.clone()
        };

        kept.push(Shell {
            triangles,
            sources: shell.sources.clone(),
        });
    }
    Ok(kept)
}

fn encloses(outer: &Aabb, inner: &Aabb) -> bool {
    outer.min().cmple(inner.min()).all() && inner.max().cmple(outer.max()).all()
}

fn noise_of(positions: &[Point3]) -> f64 {
    let magnitude = positions
        .iter()
        .map(|point| point.abs().max_element())
        .fold(0.0, larger);
    (magnitude * NOISE_FRACTION).max(LINEAR_RESOLUTION)
}

struct Built {
    solid: Solid,
    faces: usize,
    sources: Vec<Vec<usize>>,
    kept_triangles: bool,
    cylinders: usize,
    cones: usize,
    spheres: usize,
    tori: usize,
    unbuilt_rounds: usize,
}

#[derive(Clone)]
struct Region {
    triangles: Vec<usize>,
    fit: Fit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fit {
    Plane { normal: Vector3, offset: f64 },
    Round(Round),
}

impl Region {
    fn plane(&self) -> Option<(Vector3, f64)> {
        match self.fit {
            Fit::Plane { normal, offset } => Some((normal, offset)),
            Fit::Round(_) => None,
        }
    }

    fn round(&self) -> Option<&Round> {
        match &self.fit {
            Fit::Plane { .. } => None,
            Fit::Round(round) => Some(round),
        }
    }

    fn merged(&self) -> bool {
        self.triangles.len() > 1 && self.plane().is_some()
    }
}

struct Layout {
    region_of: Vec<usize>,
    regions: Vec<Region>,
    placed: BTreeMap<usize, Point3>,
    seams: BTreeSet<usize>,
}

impl Layout {
    fn region_at(&self, triangle: usize) -> usize {
        self.region_of.get(triangle).copied().unwrap_or(usize::MAX)
    }

    fn rounds(&self, form: Form) -> usize {
        self.regions
            .iter()
            .filter(|region| region.round().is_some_and(|round| round.form == form))
            .count()
    }

    fn rounds_near(&self, triangles: &[[usize; 3]], blamed: &[usize]) -> BTreeSet<usize> {
        let is_round = |region: usize| {
            self.regions
                .get(region)
                .is_some_and(|region| region.round().is_some())
        };
        let blamed: BTreeSet<usize> = blamed.iter().copied().collect();

        let mut near: BTreeSet<usize> = blamed.iter().copied().filter(|r| is_round(*r)).collect();

        for sharing in edge_users(triangles).values() {
            if let [first, second] = sharing.as_slice() {
                let (a, b) = (self.region_at(*first), self.region_at(*second));

                for (one, other) in [(a, b), (b, a)] {
                    if blamed.contains(&one) && is_round(other) {
                        near.insert(other);
                    }
                }
            }
        }
        near
    }
}

fn shell_solid(
    positions: &[Point3],
    shell: &Shell,
    noise: f64,
    room: usize,
    round_tolerance: Option<f64>,
) -> Result<Built, FacetedError> {
    let triangles = &shell.triangles;
    let mut split: BTreeSet<usize> = BTreeSet::new();
    let mut rejected: BTreeSet<usize> = BTreeSet::new();
    let mut refused_rounds = 0usize;
    let everything: BTreeSet<usize> = (0..triangles.len()).collect();
    let mut attempt = 0;
    loop {
        interrupt::check()?;

        let keeping_triangles = attempt >= MERGE_ATTEMPTS;

        if keeping_triangles {
            split.clone_from(&everything);
        }

        let planar = layout(positions, triangles, &split, noise);
        let Rounded { layout, unbuilt } = match round_tolerance {
            Some(tolerance)
                if !keeping_triangles
                    && planar.regions.len() <= room.saturating_mul(RECOGNITION_REACH) =>
            {
                rounded(positions, triangles, planar, &rejected, tolerance)?
            }

            _ => Rounded {
                layout: planar,
                unbuilt: 0,
            },
        };

        if layout.regions.len() > room {
            return Err(FacetedError::TooDetailed {
                faces: layout.regions.len() + MAX_FACETED_FACES - room,
            });
        }

        let mut snapped = match snap(positions, triangles, &layout) {
            Ok(snapped) => snapped,

            Err(unsnapped) => {
                split.extend(unsnapped);
                attempt += 1;
                continue;
            }
        };

        for (vertex, placed) in &layout.placed {
            if let Some(slot) = snapped.get_mut(*vertex) {
                *slot = *placed;
            }
        }

        let failure = match assemble(&snapped, triangles, &layout) {
            Ok(solid) => {
                let sources = layout
                    .regions
                    .iter()
                    .map(|region| {
                        region
                            .triangles
                            .iter()
                            .filter_map(|triangle| shell.sources.get(*triangle).copied().flatten())
                            .collect()
                    })
                    .collect();

                return Ok(Built {
                    solid,
                    faces: layout.regions.len(),
                    sources,
                    kept_triangles: keeping_triangles,
                    cylinders: layout.rounds(Form::Cylinder),
                    cones: layout.rounds(Form::Cone),
                    spheres: layout.rounds(Form::Sphere),
                    tori: layout.rounds(Form::Torus),
                    unbuilt_rounds: unbuilt + refused_rounds,
                });
            }

            Err(failure) => failure,
        };

        if let Assembly::Build { error, .. } = &failure
            && let Some(interrupted) = error.interrupted()
        {
            return Err(FacetedError::Cancelled(interrupted));
        }

        let blamed = match &failure {
            Assembly::Region(region) => vec![*region],
            Assembly::Build { regions, .. } => regions.clone(),
        };
        let mut near = layout.rounds_near(triangles, &blamed);

        if near.is_empty() && matches!(failure, Assembly::Build { .. }) {
            near = (0..layout.regions.len())
                .filter(|region| {
                    layout
                        .regions
                        .get(*region)
                        .is_some_and(|region| region.round().is_some())
                })
                .collect();
        }

        if !near.is_empty() {
            for region in near {
                if let Some(region) = layout.regions.get(region) {
                    rejected.extend(region.triangles.iter().copied());
                    refused_rounds += 1;
                }
            }

            continue;
        }

        match failure {
            Assembly::Region(region) if !keeping_triangles => {
                if let Some(region) = layout.regions.get(region) {
                    split.extend(region.triangles.iter().copied());
                }

                attempt += 1;
            }

            Assembly::Build { .. } if !keeping_triangles => attempt = MERGE_ATTEMPTS,

            Assembly::Region(_) => {
                return Err(FacetedError::Build(BuildError::EmptyLoop));
            }

            Assembly::Build { error, .. } => return Err(FacetedError::Build(error)),
        }
    }
}

fn layout(
    positions: &[Point3],
    triangles: &[[usize; 3]],
    split: &BTreeSet<usize>,
    noise: f64,
) -> Layout {
    let users = edge_users(triangles);
    let normals: Vec<Vector3> = triangles
        .iter()
        .map(|triangle| area_vector(positions, *triangle).normalize_or_zero())
        .collect();
    let mut region_of = vec![usize::MAX; triangles.len()];
    let mut regions = Vec::new();

    for seed in 0..triangles.len() {
        if region_of.get(seed) != Some(&usize::MAX) {
            continue;
        }

        let id = regions.len();
        let normal = normals.get(seed).copied().unwrap_or(Vector3::Z);
        let anchor = triangles
            .get(seed)
            .map_or(Point3::ZERO, |triangle| point(positions, triangle[0]));
        let mut members = vec![seed];

        if let Some(slot) = region_of.get_mut(seed) {
            *slot = id;
        }

        if !split.contains(&seed) {
            let mut queue = VecDeque::from([seed]);

            while let Some(current) = queue.pop_front() {
                let Some(triangle) = triangles.get(current).copied() else {
                    continue;
                };

                for edge in half_edges(triangle) {
                    let Some(sharing) = users.get(&undirected(edge)) else {
                        continue;
                    };

                    for &other in sharing {
                        if region_of.get(other) != Some(&usize::MAX) || split.contains(&other) {
                            continue;
                        }

                        let flat = normals
                            .get(other)
                            .is_some_and(|other| other.dot(normal) >= FLAT_ANGLE_COSINE);
                        let on_plane = triangles.get(other).is_some_and(|corners| {
                            corners.iter().all(|corner| {
                                (point(positions, *corner) - anchor).dot(normal).abs() <= noise
                            })
                        });

                        if flat && on_plane {
                            if let Some(slot) = region_of.get_mut(other) {
                                *slot = id;
                            }

                            members.push(other);
                            queue.push_back(other);
                        }
                    }
                }
            }
        }

        regions.push(Region {
            fit: planar_fit(positions, triangles, &members),
            triangles: members,
        });
    }
    Layout {
        region_of,
        regions,
        placed: BTreeMap::new(),
        seams: BTreeSet::new(),
    }
}

fn planar_fit(positions: &[Point3], triangles: &[[usize; 3]], members: &[usize]) -> Fit {
    let summed: Vector3 = members
        .iter()
        .filter_map(|index| triangles.get(*index))
        .map(|triangle| area_vector(positions, *triangle))
        .sum();
    let normal = summed.normalize_or_zero();
    let corners: BTreeSet<usize> = members
        .iter()
        .filter_map(|index| triangles.get(*index))
        .flatten()
        .copied()
        .collect();

    let offset = corners
        .iter()
        .map(|corner| normal.dot(point(positions, *corner)))
        .sum::<f64>()
        / corners.len().max(1) as f64;

    Fit::Plane { normal, offset }
}

fn snap(
    positions: &[Point3],
    triangles: &[[usize; 3]],
    layout: &Layout,
) -> Result<Vec<Point3>, BTreeSet<usize>> {
    let mut planes_at: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();

    for (index, triangle) in triangles.iter().enumerate() {
        let region = layout.region_at(index);

        if layout.regions.get(region).is_some_and(Region::merged) {
            for corner in triangle {
                planes_at.entry(*corner).or_default().insert(region);
            }
        }
    }

    let mut snapped = positions.to_vec();
    let mut failed = BTreeSet::new();

    for (corner, regions) in &planes_at {
        let original = point(positions, *corner);
        let planes: Vec<(Vector3, f64)> = regions
            .iter()
            .filter_map(|region| layout.regions.get(*region))
            .filter_map(Region::plane)
            .collect();

        let moved = closest_on_planes(original, &planes);
        let fits = planes
            .iter()
            .all(|(normal, offset)| (normal.dot(moved) - offset).abs() <= SNAP_RESIDUAL);
        if fits && let Some(slot) = snapped.get_mut(*corner) {
            *slot = moved;
        } else {
            for region in regions {
                if let Some(region) = layout.regions.get(*region) {
                    failed.extend(region.triangles.iter().copied());
                }
            }
        }
    }
    if failed.is_empty() {
        Ok(snapped)
    } else {
        Err(failed)
    }
}

fn closest_on_planes(original: Point3, planes: &[(Vector3, f64)]) -> Point3 {
    let mut rows = [
        Vector3::X * SNAP_WEIGHT,
        Vector3::Y * SNAP_WEIGHT,
        Vector3::Z * SNAP_WEIGHT,
    ];
    let mut right = Vector3::ZERO;

    for (normal, offset) in planes {
        rows[0] += *normal * normal.x;
        rows[1] += *normal * normal.y;
        rows[2] += *normal * normal.z;
        right += *normal * (*offset - normal.dot(original));
    }

    let [r0, r1, r2] = rows;

    let determinant = r0.dot(r1.cross(r2));

    if determinant.abs() <= f64::MIN_POSITIVE {
        return original;
    }

    let moved =
        (r1.cross(r2) * right.x + r2.cross(r0) * right.y + r0.cross(r1) * right.z) / determinant;
    if moved.is_finite() {
        original + moved
    } else {
        original
    }
}

enum Assembly {
    Region(usize),
    Build {
        error: BuildError,
        regions: Vec<usize>,
    },
}

impl Assembly {
    fn build(error: BuildError) -> Self {
        Self::Build {
            error,
            regions: Vec::new(),
        }
    }
}

struct Chain {
    vertices: Vec<usize>,
}

struct Assembler<'a> {
    positions: &'a [Point3],
    layout: &'a Layout,
    owner: BTreeMap<(usize, usize), usize>,
    builder: SolidBuilder,
    vertices: BTreeMap<usize, VertexId>,
    edges: BTreeMap<Vec<usize>, EdgeId>,
}

impl Assembler<'_> {
    fn vertex(&mut self, vertex: usize) -> Result<VertexId, BuildError> {
        if let Some(existing) = self.vertices.get(&vertex) {
            return Ok(*existing);
        }

        let id = self.builder.vertex(point(self.positions, vertex))?;

        self.vertices.insert(vertex, id);
        Ok(id)
    }

    fn chain_edge(&mut self, chain: &Chain, region: usize) -> Result<(EdgeId, Sense), Assembly> {
        let reversed: Vec<usize> = chain.vertices.iter().rev().copied().collect();
        let forward = chain.vertices.as_slice() <= reversed.as_slice();
        let sense = if forward {
            Sense::Same
        } else {
            Sense::Reversed
        };

        let key = if forward {
            chain.vertices.clone()
        } else {
            reversed
        };

        if let Some(found) = self.edges.get(&key) {
            return Ok((*found, sense));
        }

        let (Some(start), Some(end)) = (key.first().copied(), key.last().copied()) else {
            return Err(Assembly::Region(region));
        };
        let other = match chain.vertices.as_slice() {
            [first, second, ..] => self
                .owner
                .get(&(*second, *first))
                .map_or(usize::MAX, |twin| self.layout.region_at(*twin)),
            _ => usize::MAX,
        };
        let round = [region, other].into_iter().find_map(|candidate| {
            self.layout
                .regions
                .get(candidate)
                .and_then(Region::round)
                .map(|round| (candidate, *round))
        });

        let edge = match round {
            None => {
                let from = self.vertex(start).map_err(Assembly::build)?;
                let to = self.vertex(end).map_err(Assembly::build)?;
                self.builder
                    .line_edge(from, to)
                    .map_err(|error| Assembly::Build {
                        error,
                        regions: vec![region],
                    })?
            }

            Some((round_region, round)) => {
                let rim_region = if round_region == region {
                    other
                } else {
                    region
                };
                self.round_edge(&key, &round, rim_region)
                    .ok_or(Assembly::Region(round_region))?
            }
        };

        self.edges.insert(key, edge);
        Ok((edge, sense))
    }

    fn round_edge(&mut self, key: &[usize], round: &Round, rim_region: usize) -> Option<EdgeId> {
        let (start, end) = (*key.first()?, *key.last()?);
        let from = self.vertex(start).ok()?;
        let to = self.vertex(end).ok()?;
        let axis = round.frame.normal();
        let near = point(self.positions, start);

        let meeting = match &self.layout.regions.get(rim_region)?.fit {
            Fit::Plane { normal, offset } => plane_meeting(round, (*normal, *offset), near)?,

            Fit::Round(other) => {
                let (center, normal, radius) =
                    meeting_circle((&round.fit(), round.form), (&other.fit(), other.form), near)?;

                Meeting::Circle {
                    center,
                    normal,
                    radius,
                }
            }
        };
        let Meeting::Circle {
            center,
            normal,
            radius,
        } = meeting
        else {
            return self.builder.line_edge(from, to).ok();
        };

        let reference = if normal.cross(axis).length() <= AXIS_ALIGNED {
            round.frame.x_axis()
        } else {
            near - center
        };
        let base = Plane::with_x_axis(center, normal, reference)?;
        let angle = |frame: &Plane, vertex: usize| {
            let local = frame.to_local(point(self.positions, vertex));
            local.y.atan2_libm(local.x)
        };

        let swept: f64 = key
            .windows(2)
            .filter_map(|pair| match pair {
                [a, b] => Some(wrapped(angle(&base, *b) - angle(&base, *a))),
                _ => None,
            })
            .sum();
        let turning = if swept >= 0.0 {
            base.normal()
        } else {
            -base.normal()
        };

        let frame = Plane::from_frame(center, turning, base.x_axis())?;
        let interval = if start == end {
            (swept.abs() > PI).then_some(Interval::FULL_TURN)?
        } else {
            let first = angle(&frame, start);
            let length = (angle(&frame, end) - first).rem_euclid(TAU);

            if (length - swept.abs()).abs() > FRAC_PI_2 {
                return None;
            }
            Interval::new(first, first + length)?
        };
        let circle = Circle::new(frame, radius).ok()?;

        self.builder.edge(circle.into(), interval, from, to).ok()
    }
}

fn assemble(
    positions: &[Point3],
    triangles: &[[usize; 3]],
    layout: &Layout,
) -> Result<Solid, Assembly> {
    let mut owner: BTreeMap<(usize, usize), usize> = BTreeMap::new();

    for (index, triangle) in triangles.iter().enumerate() {
        for edge in half_edges(*triangle) {
            owner.insert(edge, index);
        }
    }

    let mut boundary: Vec<BTreeMap<usize, Vec<usize>>> =
        vec![BTreeMap::new(); layout.regions.len()];
    let mut touching: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut degree: BTreeMap<usize, usize> = BTreeMap::new();

    for (index, triangle) in triangles.iter().enumerate() {
        let region = layout.region_at(index);

        for (from, to) in half_edges(*triangle) {
            let twin = owner
                .get(&(to, from))
                .copied()
                .map(|twin| layout.region_at(twin));

            if twin == Some(region) {
                continue;
            }

            if let Some(map) = boundary.get_mut(region) {
                map.entry(from).or_default().push(to);
            }

            touching.entry(from).or_default().insert(region);
            *degree.entry(from).or_default() += 1;
        }
    }

    let scale =
        Aabb::from_points(positions.iter().copied()).map_or(1.0, |bounds| bounds.diagonal());
    let mut incoming: Vec<BTreeMap<usize, Vec<usize>>> = vec![BTreeMap::new(); boundary.len()];

    for (region, map) in boundary.iter().enumerate() {
        for (from, targets) in map {
            for to in targets {
                if let Some(slot) = incoming.get_mut(region) {
                    slot.entry(*to).or_default().push(*from);
                }
            }
        }
    }

    let removable = |vertex: usize| -> bool {
        let Some(regions) = touching.get(&vertex) else {
            return false;
        };

        if regions.len() != 2 || degree.get(&vertex) != Some(&2) {
            return false;
        }

        if regions.iter().any(|region| {
            layout
                .regions
                .get(*region)
                .is_some_and(|region| region.round().is_some())
        }) {
            return !layout.seams.contains(&vertex);
        }

        if !regions
            .iter()
            .all(|region| layout.regions.get(*region).is_some_and(Region::merged))
        {
            return false;
        }

        let Some(first) = regions.first() else {
            return false;
        };
        let next = boundary.get(*first).and_then(|map| map.get(&vertex));
        let previous = incoming.get(*first).and_then(|map| map.get(&vertex));

        let (Some([next]), Some([previous])) =
            (next.map(Vec::as_slice), previous.map(Vec::as_slice))
        else {
            return false;
        };

        let (a, v, b) = (
            point(positions, *previous),
            point(positions, vertex),
            point(positions, *next),
        );

        let along = (b - a).normalize_or_zero();
        let offset = v - a;
        offset.cross(along).length() <= COLLINEAR_FRACTION * scale
            && offset.dot(along) > 0.0
            && (b - v).dot(along) > 0.0
    };
    let removed: BTreeSet<usize> = touching
        .keys()
        .copied()
        .filter(|vertex| removable(*vertex))
        .collect();
    let mut assembler = Assembler {
        positions,
        layout,
        owner,
        builder: SolidBuilder::new(),
        vertices: BTreeMap::new(),
        edges: BTreeMap::new(),
    };

    let shell = assembler.builder.shell().map_err(Assembly::build)?;

    for (index, region) in layout.regions.iter().enumerate() {
        let Some(map) = boundary.get(index) else {
            continue;
        };

        if map.values().any(|targets| targets.len() != 1) {
            return Err(Assembly::Region(index));
        }

        let loops = region_loops(map, &removed).ok_or(Assembly::Region(index))?;

        if let Some(round) = region.round() {
            round_face(&mut assembler, shell, index, round, &loops)?;
            continue;
        }

        let plane = region_plane(positions, triangles, region).ok_or(Assembly::Region(index))?;
        let area = |chains: &[Chain]| -> f64 {
            let points: Vec<Point2> = chains
                .iter()
                .flat_map(|chain| {
                    chain
                        .vertices
                        .iter()
                        .take(chain.vertices.len().saturating_sub(1))
                })
                .map(|vertex| plane.to_local(point(positions, *vertex)))
                .collect();
            crate::topology::signed_area(&points)
        };

        let mut ordered: Vec<(f64, Vec<Chain>)> = loops
            .into_iter()
            .map(|chains| (area(&chains), chains))
            .collect();

        ordered.sort_by(|a, b| b.0.total_cmp(&a.0));

        let outer = ordered.iter().filter(|(area, _)| *area > 0.0).count();

        if outer != 1 {
            return Err(Assembly::Region(index));
        }

        let surface = PlaneSurface::new(plane)
            .map(Surface::from)
            .map_err(|error| Assembly::build(BuildError::Geometry(error)))?;
        let face = assembler
            .builder
            .face(shell, surface, Sense::Same)
            .map_err(Assembly::build)?;

        for (_, chains) in ordered {
            let coedges = chains
                .iter()
                .map(|chain| assembler.chain_edge(chain, index))
                .collect::<Result<Vec<_>, _>>()?;

            assembler
                .builder
                .add_loop(face, &coedges)
                .map_err(|error| Assembly::Build {
                    error,
                    regions: vec![index],
                })?;
        }
    }
    assembler
        .builder
        .build_blamed()
        .map_err(|blamed| Assembly::Build {
            error: blamed.error,
            regions: blamed.faces.iter().map(|face| face.index()).collect(),
        })
}

fn round_face(
    assembler: &mut Assembler,
    shell: ShellId,
    index: usize,
    round: &Round,
    loops: &[Vec<Chain>],
) -> Result<(), Assembly> {
    let failed = || Assembly::Region(index);
    let surface = round.surface().map_err(|_| failed())?;
    let face = assembler
        .builder
        .face(shell, surface, round.sense)
        .map_err(Assembly::build)?;
    let chained = |assembler: &mut Assembler, chains: &[&Chain]| {
        chains
            .iter()
            .map(|chain| assembler.chain_edge(chain, index))
            .collect::<Result<Vec<_>, _>>()
    };

    let coedges = match (round.seam, loops) {
        (Some(Seam::Rims([low, high])), [one, other]) => {
            let (first, second) = match (from_vertex(one, low), from_vertex(other, high)) {
                (Some(first), Some(second)) => (first, second),
                _ => match (from_vertex(other, low), from_vertex(one, high)) {
                    (Some(first), Some(second)) => (first, second),
                    _ => return Err(failed()),
                },
            };

            let rim_low = chained(assembler, &first)?;
            let rim_high = chained(assembler, &second)?;
            let from = assembler.vertex(low).map_err(|_| failed())?;
            let to = assembler.vertex(high).map_err(|_| failed())?;

            let seam = seam_edge(assembler, round, from, to).ok_or_else(failed)?;

            rim_low
                .into_iter()
                .chain([(seam, Sense::Same)])
                .chain(rim_high)
                .chain([(seam, Sense::Reversed)])
                .collect()
        }

        (Some(Seam::Pole { rim, pole }), [single]) => {
            let chains = from_vertex(single, rim).ok_or_else(failed)?;

            let around = chained(assembler, &chains)?;
            let from = assembler.vertex(rim).map_err(|_| failed())?;
            let to = assembler.builder.vertex(pole).map_err(Assembly::build)?;

            let seam = seam_edge(assembler, round, from, to).ok_or_else(failed)?;

            around
                .into_iter()
                .chain([(seam, Sense::Same), (seam, Sense::Reversed)])
                .collect()
        }

        (Some(Seam::Poles([south, north])), []) => {
            let from = assembler.builder.vertex(south).map_err(Assembly::build)?;
            let to = assembler.builder.vertex(north).map_err(Assembly::build)?;

            let seam = seam_edge(assembler, round, from, to).ok_or_else(failed)?;

            vec![(seam, Sense::Same), (seam, Sense::Reversed)]
        }

        (None, [single]) => single
            .iter()
            .map(|chain| assembler.chain_edge(chain, index))
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err(failed()),
    };

    assembler
        .builder
        .add_loop(face, &coedges)
        .map_err(|_| failed())?;
    Ok(())
}

fn seam_edge(
    assembler: &mut Assembler,
    round: &Round,
    from: VertexId,
    to: VertexId,
) -> Option<EdgeId> {
    if !round.form.is_arc() {
        return assembler.builder.line_edge(from, to).ok();
    }

    let start = assembler.builder.vertex_point(from)?;
    let (circle, interval) = round.meridian_arc(start)?;

    assembler
        .builder
        .edge(circle.into(), interval, from, to)
        .ok()
}

fn from_vertex(chains: &[Chain], vertex: usize) -> Option<Vec<&Chain>> {
    let at = chains
        .iter()
        .position(|chain| chain.vertices.first() == Some(&vertex))?;

    Some(chains.iter().cycle().skip(at).take(chains.len()).collect())
}

fn region_plane(positions: &[Point3], triangles: &[[usize; 3]], region: &Region) -> Option<Plane> {
    if region.merged() {
        let (normal, offset) = region.plane()?;

        return Plane::new(normal * offset, normal);
    }

    let triangle = *triangles.get(*region.triangles.first()?)?;
    let normal = area_vector(positions, triangle).try_normalize()?;
    Plane::new(point(positions, triangle[0]), normal)
}

fn region_loops(
    map: &BTreeMap<usize, Vec<usize>>,
    removed: &BTreeSet<usize>,
) -> Option<Vec<Vec<Chain>>> {
    let next = |vertex: usize| {
        map.get(&vertex)
            .and_then(|targets| targets.first().copied())
    };
    let mut unused: BTreeSet<usize> = map.keys().copied().collect();
    let mut loops = Vec::new();

    while let Some(&start) = unused.iter().find(|vertex| !removed.contains(vertex)) {
        let mut chains = Vec::new();
        let mut chain = vec![start];
        let mut at = start;

        loop {
            unused.remove(&at);

            let to = next(at)?;

            chain.push(to);

            if !removed.contains(&to) {
                chains.push(Chain {
                    vertices: std::mem::replace(&mut chain, vec![to]),
                });
            }

            if to == start {
                break;
            }

            if !unused.contains(&to) {
                return None;
            }

            at = to;
        }

        loops.push(chains);
    }
    if unused.is_empty() { Some(loops) } else { None }
}
