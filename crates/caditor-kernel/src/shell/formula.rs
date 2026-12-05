use std::collections::{BTreeMap, BTreeSet};

use caditor_geometry::{Point3, Vector3};

use super::{OFFSET_TOLERANCE, Offsets, inner::offset_vertex};
use crate::{surface::Surface, tolerance::LINEAR_RESOLUTION, topology::FaceId};

const MOST_UNDECIDED: usize = 6;
const SAME_NORMAL: f64 = 1e-9;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Formula {
    Plane(usize),
    All(Vec<Formula>),
    Any(Vec<Formula>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Join {
    pub planes: [usize; 2],
    pub convex: bool,
}

fn components(planes: &BTreeSet<usize>, joins: &[Join], convex: bool) -> Vec<BTreeSet<usize>> {
    let mut root: BTreeMap<usize, usize> = planes.iter().map(|plane| (*plane, *plane)).collect();
    let find = |root: &BTreeMap<usize, usize>, mut plane: usize| {
        while let Some(parent) = root.get(&plane).copied().filter(|parent| *parent != plane) {
            plane = parent;
        }
        plane
    };

    for join in joins.iter().filter(|join| join.convex == convex) {
        let [a, b] = join.planes;

        if !planes.contains(&a) || !planes.contains(&b) {
            continue;
        }

        let (a, b) = (find(&root, a), find(&root, b));

        root.insert(a.max(b), a.min(b));
    }

    let mut grouped: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();

    for plane in planes {
        grouped
            .entry(find(&root, *plane))
            .or_default()
            .insert(*plane);
    }
    grouped.into_values().collect()
}

impl Formula {
    pub fn of(planes: &BTreeSet<usize>, joins: &[Join]) -> Option<Self> {
        let consistent = joins.iter().all(|join| {
            let [a, b] = join.planes;
            a != b
                && joins.iter().all(|other| {
                    let same_pair = other.planes == [a, b] || other.planes == [b, a];
                    !same_pair || other.convex == join.convex
                })
        });

        if !consistent {
            return None;
        }
        Self::grouped(planes, joins)
    }

    fn grouped(planes: &BTreeSet<usize>, joins: &[Join]) -> Option<Self> {
        if let [only] = planes.iter().copied().collect::<Vec<_>>()[..] {
            return Some(Self::Plane(only));
        }

        let united = components(planes, joins, false);

        if united.len() > 1 {
            return united
                .iter()
                .map(|group| Self::grouped(group, joins))
                .collect::<Option<Vec<_>>>()
                .map(Self::All);
        }

        let met = components(planes, joins, true);

        if met.len() > 1 {
            return met
                .iter()
                .map(|group| Self::grouped(group, joins))
                .collect::<Option<Vec<_>>>()
                .map(Self::Any);
        }
        None
    }

    pub fn holds(&self, inside: &impl Fn(usize) -> bool) -> bool {
        match self {
            Self::Plane(plane) => inside(*plane),
            Self::All(parts) => parts.iter().all(|part| part.holds(inside)),
            Self::Any(parts) => parts.iter().any(|part| part.holds(inside)),
        }
    }

    pub fn bounded_by(&self, active: &[usize], others: &BTreeMap<usize, Side>) -> bool {
        let undecided: Vec<usize> = others
            .iter()
            .filter(|(_, side)| **side == Side::Undecided)
            .map(|(plane, _)| *plane)
            .collect();

        if undecided.len() > MOST_UNDECIDED {
            return false;
        }

        (0..1_usize << undecided.len()).any(|choice| {
            let decided = |plane: usize| match others.get(&plane) {
                Some(Side::Inside) => true,
                Some(Side::Outside) | None => false,
                Some(Side::Undecided) => undecided
                    .iter()
                    .position(|other| *other == plane)
                    .is_some_and(|bit| choice & (1 << bit) != 0),
            };
            self.depends_on_each(active, &decided)
        })
    }

    fn depends_on_each(&self, active: &[usize], decided: &impl Fn(usize) -> bool) -> bool {
        let value = |combination: usize| {
            self.holds(
                &|plane: usize| match active.iter().position(|one| *one == plane) {
                    Some(bit) => combination & (1 << bit) != 0,
                    None => decided(plane),
                },
            )
        };
        let combinations = 1_usize << active.len();

        (0..active.len()).all(|bit| {
            (0..combinations)
                .filter(|combination| combination & (1 << bit) == 0)
                .any(|combination| value(combination) != value(combination | (1 << bit)))
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Inside,
    Outside,
    Undecided,
}

impl Side {
    fn of(residual: f64) -> Self {
        if residual < -OFFSET_TOLERANCE {
            Self::Inside
        } else if residual > OFFSET_TOLERANCE {
            Self::Outside
        } else {
            Self::Undecided
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Arrangement {
    formula: Formula,
    classes: BTreeMap<FaceId, usize>,
    planes: Vec<FaceId>,
}

struct FlatPlane {
    normal: Vector3,
    origin: Point3,
}

impl FlatPlane {
    fn of(offsets: &Offsets<'_>, face: FaceId) -> Option<Self> {
        let sign = offsets.solid.face(face)?.sense().sign();
        let Surface::Plane(plane) = offsets.surface(face).ok()? else {
            return None;
        };
        let frame = plane.frame();
        Some(Self {
            normal: frame.normal() * sign,
            origin: frame.origin(),
        })
    }

    fn same(&self, other: &Self) -> bool {
        self.normal.dot(other.normal) >= 1.0 - SAME_NORMAL
            && (other.origin - self.origin).dot(self.normal).abs() <= LINEAR_RESOLUTION
    }
}

impl Arrangement {
    pub fn of(offsets: &Offsets<'_>, faces: &[FaceId], convex: &[bool]) -> Option<Self> {
        let mut classes = BTreeMap::new();
        let mut planes: Vec<FaceId> = Vec::new();
        let mut flat: Vec<Option<FlatPlane>> = Vec::new();

        for face in faces {
            if classes.contains_key(face) {
                continue;
            }

            let plane = FlatPlane::of(offsets, *face);
            let known = plane.as_ref().and_then(|plane| {
                flat.iter()
                    .position(|other| other.as_ref().is_some_and(|other| other.same(plane)))
            });

            let class = match known {
                Some(class) => class,
                None => {
                    planes.push(*face);
                    flat.push(plane);
                    planes.len() - 1
                }
            };

            classes.insert(*face, class);
        }

        let class = |index: usize| classes.get(faces.get(index % faces.len())?).copied();
        let joins = convex
            .iter()
            .enumerate()
            .map(|(index, convex)| {
                Some(Join {
                    planes: [class(index)?, class(index + 1)?],
                    convex: *convex,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let formula = Formula::of(&(0..planes.len()).collect(), &joins)?;
        Some(Self {
            formula,
            classes,
            planes,
        })
    }

    pub fn class(&self, face: FaceId) -> Option<usize> {
        self.classes.get(&face).copied()
    }

    pub fn repeats_a_plane(&self) -> bool {
        self.planes.len() < self.classes.len()
    }

    fn bounds(&self, offsets: &Offsets<'_>, point: Point3, active: &[usize]) -> Option<bool> {
        let mut others = BTreeMap::new();

        for (class, face) in self.planes.iter().enumerate() {
            if active.contains(&class) {
                continue;
            }

            let (residual, _) = offsets.residual(*face, point, None)?;

            others.insert(class, Side::of(residual));
        }
        Some(self.formula.bounded_by(active, &others))
    }

    fn distinct(&self, faces: &BTreeSet<FaceId>) -> Option<Vec<usize>> {
        let classes: BTreeSet<usize> = faces
            .iter()
            .map(|face| self.class(*face))
            .collect::<Option<_>>()?;
        (classes.len() == faces.len()).then(|| classes.into_iter().collect())
    }

    pub fn vertex(
        &self,
        offsets: &Offsets<'_>,
        faces: &BTreeSet<FaceId>,
        start: Point3,
    ) -> Option<Point3> {
        let active = self.distinct(faces)?;
        let point = offset_vertex(offsets, faces, &[], start)?;
        self.bounds(offsets, point, &active)?.then_some(point)
    }

    pub fn along(
        &self,
        offsets: &Offsets<'_>,
        faces: [FaceId; 2],
        start: Point3,
    ) -> Option<Point3> {
        let faces: BTreeSet<FaceId> = faces.into_iter().collect();
        let active = self.distinct(&faces)?;

        if active.len() != 2 {
            return None;
        }

        let point = offset_vertex(offsets, &faces, &[], start)?;
        self.bounds(offsets, point, &active)?.then_some(point)
    }
}
