use std::collections::BTreeMap;

use caditor_geometry::Point3;

use super::{Around, Candidate, Corners, Search, Shape, Triangle, coincide};
use crate::{
    interrupt,
    shell::{Offsets, formula::Arrangement},
    topology::FaceId,
};

const MOST_CHORDS: usize = 10;

type Chord = (usize, usize);

fn crosses((a, b): Chord, (c, d): Chord) -> bool {
    (a < c && c < b && b < d) || (c < a && a < d && d < b)
}

fn chords(around: &Around, arrangement: &Arrangement) -> Option<Vec<Chord>> {
    let count = around.count();
    let mut chords = Vec::new();

    for a in 0..count {
        for b in a + 2..count {
            if a == 0 && b + 1 == count {
                continue;
            }

            let (first, second) = (around.face(a)?, around.face(b)?);
            if first != second && arrangement.class(first)? == arrangement.class(second)? {
                chords.push((a, b));
            }
        }
    }
    Some(chords)
}

fn rings(count: usize, chosen: &[Chord]) -> Option<Vec<Vec<usize>>> {
    let mut rings = vec![(0..count).collect::<Vec<usize>>()];

    for (a, b) in chosen {
        let index = rings
            .iter()
            .position(|ring| ring.contains(a) && ring.contains(b))?;
        let ring = rings.swap_remove(index);

        let from = ring.iter().position(|slot| slot == a)?;
        let to = ring.iter().position(|slot| slot == b)?;
        let piece = |start: usize, end: usize| -> Vec<usize> {
            let steps = (end + ring.len() - start) % ring.len();
            (0..=steps)
                .filter_map(|step| ring.get((start + step) % ring.len()).copied())
                .collect()
        };

        rings.push(piece(from, to));
        rings.push(piece(to, from));
    }
    Some(rings)
}

fn runs(ring: &[usize], count: usize) -> Option<Vec<Vec<usize>>> {
    let length = ring.len();
    let along_side = |at: usize| -> Option<bool> {
        let (from, to) = (ring.get(at % length)?, ring.get((at + 1) % length)?);
        Some((from + 1) % count == *to)
    };

    let start = (0..length).find(|at| along_side(at + length - 1) == Some(true))?;
    let mut runs: Vec<Vec<usize>> = Vec::new();

    for step in 0..length {
        let at = start + step;
        let slot = *ring.get(at % length)?;
        let glued = step > 0 && along_side(at - 1) == Some(false);

        match runs.last_mut() {
            Some(run) if glued => run.push(slot),
            _ => runs.push(vec![slot]),
        }
    }
    Some(runs)
}

fn expanded(runs: &[Vec<usize>], triangle: &Triangle) -> Option<Vec<usize>> {
    let mut polygon = Vec::new();

    for (index, at) in triangle.iter().enumerate() {
        let next = triangle.get((index + 1) % triangle.len())?;
        let run = runs.get(*at)?;

        if (at + 1) % runs.len() == *next {
            polygon.extend(run.iter().copied());
        } else {
            polygon.push(*run.first()?);
        }
    }
    Some(polygon)
}

fn fan(polygon: &[usize], point: Point3, cells: &mut Vec<(Triangle, Point3)>) -> Option<()> {
    let (first, rest) = polygon.split_first()?;

    if rest.len() < 2 {
        return None;
    }

    for pair in rest.windows(2) {
        let [second, third] = pair else {
            return None;
        };

        let mut triangle = [*first, *second, *third];

        triangle.sort_unstable();
        cells.push((triangle, point));
    }
    Some(())
}

struct Gluing<'a> {
    offsets: &'a Offsets<'a>,
    around: &'a Around,
    shape: &'a Shape,
    arrangement: &'a Arrangement,
    start: Point3,
}

impl Gluing<'_> {
    fn ring(&self, ring: &[usize]) -> Option<Vec<(Triangle, Point3)>> {
        let runs = runs(ring, self.around.count())?;
        let faces: Vec<FaceId> = runs
            .iter()
            .map(|run| self.around.face(*run.first()?))
            .collect::<Option<_>>()?;
        let mut cells = Vec::new();

        if let [first, second] = faces[..] {
            let point = self
                .arrangement
                .along(self.offsets, [first, second], self.start)?;

            fan(&runs.concat(), point, &mut cells)?;
            return Some(cells);
        }

        let glued = Around {
            spokes: vec![Vec::new(); faces.len()],
            faces,
            inner: None,
        };
        let mut corners = Corners {
            offsets: self.offsets,
            around: &glued,
            shape: self.shape,
            start: self.start,
            solved: BTreeMap::new(),
        };

        let mut search = Search {
            corners: &mut corners,
            fans: BTreeMap::new(),
            unders: BTreeMap::new(),
            joins: BTreeMap::new(),
        };

        let chosen = search.fewest_merges(glued.count())?;

        for (triangle, point) in chosen.triangles.iter().zip(&chosen.points) {
            fan(&expanded(&runs, triangle)?, *point, &mut cells)?;
        }
        Some(cells)
    }

    fn seams_inside_their_faces(&self, candidate: &Candidate, chosen: &[Chord]) -> bool {
        chosen.iter().all(|(a, b)| {
            let ends: Vec<Point3> = candidate
                .holding(*a, *b)
                .filter_map(|triangle| candidate.points.get(triangle).copied())
                .collect();
            let Some(face) = self.around.face(*a) else {
                return false;
            };
            match ends[..] {
                [from, to] if !coincide(from, to) => {
                    self.arrangement
                        .inside_one_face(self.offsets, face, from.lerp(to, 0.5))
                }
                _ => true,
            }
        })
    }

    fn split_along(&self, chosen: &[Chord]) -> Option<Candidate> {
        let mut cells = Vec::new();

        for ring in rings(self.around.count(), chosen)? {
            cells.extend(self.ring(&ring)?);
        }

        let (triangles, points) = cells.into_iter().unzip();
        Some(Candidate { triangles, points })
    }
}

pub(super) fn candidate(
    offsets: &Offsets<'_>,
    around: &Around,
    shape: &Shape,
    arrangement: &Arrangement,
    start: Point3,
) -> Option<Candidate> {
    let chords = chords(around, arrangement)?;

    if chords.len() > MOST_CHORDS {
        return None;
    }

    let gluing = Gluing {
        offsets,
        around,
        shape,
        arrangement,
        start,
    };
    let mut choices: Vec<usize> = (0..1_usize << chords.len()).collect();

    choices.sort_by_key(|choice| choice.count_ones());

    for choice in choices {
        interrupt::check().ok()?;

        let chosen: Vec<Chord> = chords
            .iter()
            .enumerate()
            .filter(|(bit, _)| choice & (1 << bit) != 0)
            .map(|(_, chord)| *chord)
            .collect();
        let crossing = chosen.iter().enumerate().any(|(index, first)| {
            chosen
                .iter()
                .skip(index + 1)
                .any(|second| crosses(*first, *second))
        });

        if crossing {
            continue;
        }
        if let Some(candidate) = gluing.split_along(&chosen)
            && gluing.seams_inside_their_faces(&candidate, &chosen)
        {
            return Some(candidate);
        }
    }
    None
}
