use std::collections::{BTreeMap, BTreeSet};

use caditor_geometry::{Plane, Point2, Point3, Vector3};
use caditor_kernel::{EdgeId, EdgePolyline, LINEAR_RESOLUTION, TriangleMesh, triangulate_rings};

use crate::read::fault::Fault;

const WELD_FRACTION: f64 = 1e-9;
const LEAST_FLAT_SHARE: f64 = 1e-6;
const FACING_APART_SHARE: f64 = 0.5;

pub(crate) struct ClosedOver {
    pub mesh: TriangleMesh,
    pub holes_kept: usize,
}

pub(crate) fn closed_over(
    mut mesh: TriangleMesh,
    edges: &[EdgePolyline],
    lost: &[BTreeSet<EdgeId>],
) -> Result<ClosedOver, Fault> {
    let same = welded(&mesh.positions);
    let corner = |index: usize| same.get(index).copied().unwrap_or(index);
    let Some(openings) = openings(&mesh, corner) else {
        return Ok(ClosedOver {
            mesh,
            holes_kept: 0,
        });
    };
    let mut side_edges: BTreeMap<(usize, usize), EdgeId> = BTreeMap::new();

    for polyline in edges {
        for pair in polyline.positions.windows(2) {
            if let [from, to] = pair {
                let (from, to) = (corner(*from as usize), corner(*to as usize));

                side_edges.insert((from, to), polyline.edge);
                side_edges.insert((to, from), polyline.edge);
            }
        }
    }

    let region_of = |opening: &[usize]| {
        sides(opening).find_map(|side| {
            let edge = side_edges.get(&side)?;
            lost.iter().position(|region| region.contains(edge))
        })
    };
    let mut grouped: BTreeMap<usize, Vec<Vec<usize>>> = BTreeMap::new();
    let mut fanned = Vec::new();

    for opening in openings {
        match region_of(&opening) {
            Some(region) => grouped.entry(region).or_default().push(opening),
            None => fanned.push(opening),
        }
    }

    let mut holes_kept = 0;

    for group in grouped.into_values() {
        let Some(rings) = rings_of(&mesh.positions, &group).filter(|_| group.len() > 1) else {
            fanned.extend(group);
            continue;
        };

        match patch(&rings, &group) {
            Some(triangles) => {
                mesh.triangles.extend(triangles);
                holes_kept += group.len() - 1;
            }

            None if facing_apart(&rings) => fanned.extend(group),
            None => return Err(Fault::HolesNotClosedOver),
        }
    }

    for opening in fanned {
        fan(&mut mesh, &opening);
    }
    Ok(ClosedOver { mesh, holes_kept })
}

fn welded(positions: &[Point3]) -> Vec<usize> {
    let Some(first) = positions.first().copied() else {
        return Vec::new();
    };
    let (low, high) = positions.iter().fold((first, first), |(low, high), point| {
        (low.min(*point), high.max(*point))
    });

    let cell = (high - low).length().max(LINEAR_RESOLUTION) * WELD_FRACTION;
    let mut welded: BTreeMap<[i64; 3], usize> = BTreeMap::new();

    positions
        .iter()
        .enumerate()
        .map(|(index, point)| {
            let key = ((*point - low) / cell)
                .round()
                .to_array()
                .map(|value| value as i64);
            *welded.entry(key).or_insert(index)
        })
        .collect()
}

fn openings(mesh: &TriangleMesh, corner: impl Fn(usize) -> usize) -> Option<Vec<Vec<usize>>> {
    let mut all_sides: BTreeSet<(usize, usize)> = BTreeSet::new();

    for triangle in &mesh.triangles {
        let [a, b, c] = triangle.map(&corner);

        all_sides.extend([(a, b), (b, c), (c, a)]);
    }

    let mut open: BTreeMap<usize, usize> = BTreeMap::new();

    for (from, to) in &all_sides {
        if !all_sides.contains(&(*to, *from)) && open.insert(*from, *to).is_some() {
            return None;
        }
    }

    let mut openings = Vec::new();

    while let Some((&start, _)) = open.first_key_value() {
        let mut opening = vec![start];
        let mut at = start;

        loop {
            let next = open.remove(&at)?;

            if next == start {
                break;
            }

            opening.push(next);
            at = next;
        }

        openings.push(opening);
    }
    Some(openings)
}

fn sides(opening: &[usize]) -> impl Iterator<Item = (usize, usize)> + '_ {
    opening.iter().enumerate().filter_map(|(index, from)| {
        opening
            .get((index + 1) % opening.len())
            .map(|to| (*from, *to))
    })
}

fn fan(mesh: &mut TriangleMesh, opening: &[usize]) {
    let points: Vec<Point3> = opening
        .iter()
        .filter_map(|index| mesh.positions.get(*index).copied())
        .collect();
    let centre =
        points.iter().fold(Point3::ZERO, |sum, point| sum + *point) / points.len().max(1) as f64;
    let middle = mesh.positions.len();

    mesh.positions.push(centre);

    for (from, to) in sides(opening) {
        mesh.triangles.push([to, from, middle]);
    }
}

fn rings_of(positions: &[Point3], group: &[Vec<usize>]) -> Option<Vec<Vec<Point3>>> {
    group
        .iter()
        .map(|opening| {
            opening
                .iter()
                .map(|index| positions.get(*index).copied())
                .collect()
        })
        .collect()
}

fn facing_apart(rings: &[Vec<Point3>]) -> bool {
    let vectors: Vec<Vector3> = rings
        .iter()
        .map(|ring| area_vector(ring, ring.first().copied().unwrap_or(Point3::ZERO)))
        .collect();
    let summed: Vector3 = vectors.iter().sum();
    let lengths: f64 = vectors.iter().map(|vector| vector.length()).sum();

    summed.length() <= FACING_APART_SHARE * lengths
}

fn patch(rings: &[Vec<Point3>], group: &[Vec<usize>]) -> Option<Vec<[usize; 3]>> {
    let first = *rings.first()?.first()?;
    let (low, high, sum, count) = rings.iter().flatten().fold(
        (first, first, Vector3::ZERO, 0.0),
        |(low, high, sum, count), point| {
            (low.min(*point), high.max(*point), sum + *point, count + 1.0)
        },
    );

    let centre = sum / count;
    let normal: Vector3 = rings.iter().map(|ring| area_vector(ring, centre)).sum();
    let diagonal = (high - low).length();

    if normal.length() <= LEAST_FLAT_SHARE * diagonal * diagonal {
        return None;
    }

    let plane = Plane::new(centre, normal)?;
    let flat: Vec<Vec<Point2>> = rings
        .iter()
        .map(|ring| ring.iter().map(|point| plane.to_local(*point)).collect())
        .collect();
    let corners = group.concat();

    let triangles: Vec<[usize; 3]> = triangulate_rings(&flat)?
        .into_iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|index| corners.get(index).copied());
            Some([a?, b?, c?])
        })
        .collect::<Option<_>>()?;

    let open: BTreeSet<(usize, usize)> = group.iter().flat_map(|opening| sides(opening)).collect();
    let directed: BTreeSet<(usize, usize)> = triangles
        .iter()
        .flat_map(|[a, b, c]| [(*a, *b), (*b, *c), (*c, *a)])
        .collect();
    let rim: BTreeSet<(usize, usize)> = directed
        .iter()
        .copied()
        .filter(|(from, to)| !directed.contains(&(*to, *from)))
        .collect();
    let reversed_rim: BTreeSet<(usize, usize)> =
        rim.iter().map(|(from, to)| (*to, *from)).collect();

    if reversed_rim == open {
        Some(triangles)
    } else if rim == open {
        Some(triangles.into_iter().map(|[a, b, c]| [a, c, b]).collect())
    } else {
        None
    }
}

fn area_vector(ring: &[Point3], centre: Point3) -> Vector3 {
    ring.iter()
        .enumerate()
        .filter_map(|(index, point)| {
            let next = ring.get((index + 1) % ring.len())?;
            Some((*point - centre).cross(*next - centre))
        })
        .sum()
}
