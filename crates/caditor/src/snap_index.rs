use std::ops::RangeInclusive;

use caditor_geometry::{Point2, Vector2};
use caditor_sketch::{Entity, EntityId, Sketch};

use crate::snap::{self, OutlineCentre, Screen, Snapped};

const BOUND_SLACK: f64 = 1e-9;
const SCREEN_SLACK: f64 = 1.0;
const MOST_CELLS: usize = 1 << 20;
const WIDEST_ITEM_CELLS: usize = 64;
const MOST_COVERED_SHARE: f64 = 0.5;

type Bounds = (Point2, Point2);

#[derive(Debug)]
pub struct SnapIndex {
    ids: Vec<EntityId>,
    next_id: u64,
    entities: Cells,
    centres: Vec<OutlineCentre>,
    centre_cells: Cells,
    line_ends: Vec<(EntityId, EntityId)>,
    arc_ends: Vec<(EntityId, EntityId)>,
}

impl SnapIndex {
    pub fn of(sketch: &Sketch) -> Self {
        let ids: Vec<EntityId> = sketch.entities().map(|(id, _)| id).collect();
        let bounds: Vec<Option<Bounds>> = sketch
            .entities()
            .map(|(id, entity)| entity_bounds(sketch, id, entity))
            .collect();
        let centres = snap::outline_centres(sketch);
        let centre_bounds: Vec<Option<Bounds>> = centres
            .iter()
            .map(|centre| Some((centre.snapped.position, centre.snapped.position)))
            .collect();
        let mut line_ends = Vec::new();
        let mut arc_ends = Vec::new();

        for (id, entity) in sketch.entities() {
            match *entity {
                Entity::Line { start, end } => line_ends.extend([(start, id), (end, id)]),
                Entity::Arc { start, end, .. } => arc_ends.extend([(start, id), (end, id)]),
                Entity::Point(_)
                | Entity::Circle { .. }
                | Entity::Spline { .. }
                | Entity::Ellipse { .. }
                | Entity::EllipticalArc { .. } => {}
            }
        }

        for ends in [&mut line_ends, &mut arc_ends] {
            ends.sort_unstable();
            ends.dedup();
        }
        Self {
            ids,
            next_id: sketch.next_id(),
            entities: Cells::of(&bounds),
            centre_cells: Cells::of(&centre_bounds),
            centres,
            line_ends,
            arc_ends,
        }
    }

    fn fits(&self, sketch: &Sketch) -> bool {
        sketch.entities().len() == self.ids.len() && sketch.next_id() == self.next_id
    }

    fn near(
        &self,
        screen: &impl Screen,
        discs: impl IntoIterator<Item = (Vector2, f64)>,
    ) -> Option<Near> {
        let mut entities = Vec::new();
        let mut centres = Vec::new();

        for (centre, radius) in discs {
            let (low, high) = screen.reach_on_sketch(centre, radius + SCREEN_SLACK)?;

            if !(low.is_finite() && high.is_finite()) {
                return None;
            }

            self.entities
                .gather((low, high), Coverage::MostRefused, &mut entities)?;
            self.centre_cells
                .gather((low, high), Coverage::Any, &mut centres)?;

            if entities.len() > self.ids.len() {
                return None;
            }
        }

        entities.sort_unstable();
        entities.dedup();
        centres.sort_unstable();
        centres.dedup();
        Some(Near {
            entities: entities
                .iter()
                .filter_map(|at| self.ids.get(*at).copied())
                .collect(),
            centres,
        })
    }

    fn ending_at(&self, kind: Ending, point: EntityId) -> &[(EntityId, EntityId)] {
        let ends = match kind {
            Ending::Line => &self.line_ends,
            Ending::Arc => &self.arc_ends,
        };
        let from = ends.partition_point(|(end, _)| *end < point);
        let to = ends.partition_point(|(end, _)| *end <= point);
        ends.get(from..to).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    Line,
    Arc,
}

impl Ending {
    fn ends_at(self, entity: &Entity, point: EntityId) -> bool {
        match (self, entity) {
            (Self::Line, Entity::Line { start, end })
            | (Self::Arc, Entity::Arc { start, end, .. }) => *start == point || *end == point,
            _ => false,
        }
    }
}

#[derive(Debug)]
pub struct EndingAt<'a> {
    kind: Ending,
    point: EntityId,
    listed: Option<&'a [(EntityId, EntityId)]>,
}

impl<'a> EndingAt<'a> {
    pub fn lines(index: Option<&'a SnapIndex>, sketch: &Sketch, point: EntityId) -> Self {
        Self::of(Ending::Line, index, sketch, point)
    }

    pub fn arcs(index: Option<&'a SnapIndex>, sketch: &Sketch, point: EntityId) -> Self {
        Self::of(Ending::Arc, index, sketch, point)
    }

    fn of(kind: Ending, index: Option<&'a SnapIndex>, sketch: &Sketch, point: EntityId) -> Self {
        Self {
            kind,
            point,
            listed: index
                .filter(|index| index.fits(sketch))
                .map(|index| index.ending_at(kind, point)),
        }
    }

    pub fn ids<'s>(&'s self, sketch: &'s Sketch) -> impl Iterator<Item = EntityId> + 's {
        let whole = self
            .listed
            .is_none()
            .then(|| sketch.entities())
            .into_iter()
            .flatten();
        let listed = self
            .listed
            .unwrap_or_default()
            .iter()
            .filter_map(|(_, id)| Some((*id, sketch.entity(*id)?)));
        whole
            .chain(listed)
            .filter(|(_, entity)| self.kind.ends_at(entity, self.point))
            .map(|(id, _)| id)
    }

    #[cfg(test)]
    pub fn examined(&self, sketch: &Sketch) -> usize {
        self.listed
            .map_or(sketch.entities().len(), |listed| listed.len())
    }
}

#[derive(Debug)]
pub struct Scope<'a> {
    index: Option<&'a SnapIndex>,
    near: Option<Near>,
}

#[derive(Debug)]
struct Near {
    entities: Vec<EntityId>,
    centres: Vec<usize>,
}

impl<'a> Scope<'a> {
    pub fn whole() -> Self {
        Self {
            index: None,
            near: None,
        }
    }

    pub fn around(
        index: Option<&'a SnapIndex>,
        sketch: &Sketch,
        screen: &impl Screen,
        discs: impl IntoIterator<Item = (Vector2, f64)>,
    ) -> Self {
        let Some(index) = index.filter(|index| index.fits(sketch)) else {
            return Self::whole();
        };
        Self {
            index: Some(index),
            near: index.near(screen, discs),
        }
    }

    pub fn with_lines_ending_at(mut self, point: Option<EntityId>) -> Self {
        if let (Some(index), Some(near), Some(point)) = (self.index, &mut self.near, point) {
            near.entities.extend(
                index
                    .ending_at(Ending::Line, point)
                    .iter()
                    .map(|(_, line)| *line),
            );
            near.entities.sort_unstable();
            near.entities.dedup();
        }
        self
    }

    pub fn entities<'s>(
        &'s self,
        sketch: &'s Sketch,
    ) -> impl Iterator<Item = (EntityId, &'s Entity)> + 's {
        let listed = self.near.as_ref().map(|near| near.entities.as_slice());
        let whole = listed
            .is_none()
            .then(|| sketch.entities())
            .into_iter()
            .flatten();
        let near = listed
            .unwrap_or_default()
            .iter()
            .filter_map(|id| Some((*id, sketch.entity(*id)?)));
        whole.chain(near)
    }

    pub fn centres(&self, sketch: &Sketch, moving: &impl Fn(EntityId) -> bool) -> Vec<Snapped> {
        let Some(index) = self.index else {
            return snap::centres(sketch, moving);
        };
        let kept = |centre: &OutlineCentre| (!centre.moves(moving)).then_some(centre.snapped);
        match &self.near {
            Some(near) => near
                .centres
                .iter()
                .filter_map(|at| index.centres.get(*at))
                .filter_map(kept)
                .collect(),
            None => index.centres.iter().filter_map(kept).collect(),
        }
    }

    #[cfg(test)]
    pub fn visited(&self, sketch: &Sketch) -> usize {
        self.near
            .as_ref()
            .map_or(sketch.entities().len(), |near| near.entities.len())
    }
}

pub fn reach_through_corners(
    screen: &impl Screen,
    centre: Vector2,
    radius: f64,
) -> Option<(Point2, Point2)> {
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .into_iter()
        .map(|(x, y)| screen.to_sketch(centre + Vector2::new(x, y) * radius))
        .try_fold(None, |extent: Option<Bounds>, corner| {
            let corner = corner?;
            Some(Some(extent.map_or((corner, corner), |(low, high)| {
                (low.min(corner), high.max(corner))
            })))
        })?
}

fn entity_bounds(sketch: &Sketch, id: EntityId, entity: &Entity) -> Option<Bounds> {
    let (low, high) = match entity {
        Entity::Point(at) => (*at, *at),

        Entity::Line { .. } => {
            let (start, end) = sketch.line_endpoints(id)?;
            (start.min(end), start.max(end))
        }

        Entity::Circle { .. } | Entity::Arc { .. } => {
            let (centre, radius) = sketch.circle(id)?;
            let reach = Vector2::splat(radius.abs());
            (centre - reach, centre + reach)
        }

        Entity::Ellipse { .. } | Entity::EllipticalArc { .. } => {
            let ellipse = sketch.ellipse(id)?;
            let (along, across) = (ellipse.major, ellipse.axis().perp() * ellipse.minor_radius);

            let reach = Vector2::new(along.x.hypot(across.x), along.y.hypot(across.y));
            (ellipse.center - reach, ellipse.center + reach)
        }

        Entity::Spline { .. } => {
            let spline = sketch.spline(id)?;

            let weighted_inside = spline.weights().is_none_or(|weights| {
                weights
                    .iter()
                    .all(|weight| weight.is_finite() && *weight > 0.0)
            });

            if !weighted_inside {
                return None;
            }
            spline.control_points().iter().fold(None, |extent, point| {
                Some(extent.map_or((*point, *point), |(low, high): Bounds| {
                    (low.min(*point), high.max(*point))
                }))
            })?
        }
    };

    let slack =
        BOUND_SLACK * (1.0 + low.abs().max(high.abs()).max_element() + (high - low).max_element());
    let padded = (low - Vector2::splat(slack), high + Vector2::splat(slack));
    (padded.0.is_finite() && padded.1.is_finite()).then_some(padded)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coverage {
    Any,
    MostRefused,
}

#[derive(Debug, Default)]
struct Cells {
    low: Point2,
    size: f64,
    columns: usize,
    rows: usize,
    starts: Vec<usize>,
    members: Vec<usize>,
    wide: Vec<usize>,
}

impl Cells {
    fn of(bounds: &[Option<Bounds>]) -> Self {
        let all_wide = || Self {
            wide: (0..bounds.len()).collect(),
            ..Self::default()
        };
        let extent = bounds.iter().flatten().fold(None, |extent, (low, high)| {
            Some(extent.map_or((*low, *high), |(least, most): Bounds| {
                (least.min(*low), most.max(*high))
            }))
        });
        let Some((low, high)) = extent else {
            return all_wide();
        };

        let span = high - low;

        if !span.is_finite() {
            return all_wide();
        }

        let wanted = bounds.len().clamp(1, MOST_CELLS) as f64;
        let size = (span.x * span.y / wanted)
            .sqrt()
            .max(span.max_element() / wanted);

        let mut cells = Self {
            low,
            size: if size > 0.0 { size } else { 1.0 },
            ..Self::default()
        };

        cells.columns = (span.x / cells.size) as usize + 1;
        cells.rows = (span.y / cells.size) as usize + 1;

        let placed: Vec<Option<(RangeInclusive<usize>, RangeInclusive<usize>)>> = bounds
            .iter()
            .map(|bounds| {
                let (columns, rows) = cells.covering((*bounds)?)?;
                (columns.clone().count() * rows.clone().count() <= WIDEST_ITEM_CELLS)
                    .then_some((columns, rows))
            })
            .collect();
        let mut counts = vec![0; cells.columns * cells.rows + 1];

        for (item, place) in placed.iter().enumerate() {
            let Some((columns, rows)) = place else {
                cells.wide.push(item);
                continue;
            };

            for cell in cells.cells_in(columns, rows) {
                if let Some(count) = counts.get_mut(cell + 1) {
                    *count += 1;
                }
            }
        }

        let mut total = 0;

        for count in &mut counts {
            total += *count;
            *count = total;
        }

        let mut filled = counts.clone();
        let mut members = vec![0; total];

        for (item, place) in placed.iter().enumerate() {
            let Some((columns, rows)) = place else {
                continue;
            };

            for cell in cells.cells_in(columns, rows) {
                if let Some(next) = filled.get_mut(cell)
                    && let Some(slot) = members.get_mut(*next)
                {
                    *slot = item;
                    *next += 1;
                }
            }
        }

        cells.starts = counts;
        cells.members = members;
        cells
    }

    fn covering(
        &self,
        (low, high): Bounds,
    ) -> Option<(RangeInclusive<usize>, RangeInclusive<usize>)> {
        let along = |from: f64, to: f64, origin: f64, count: usize| {
            let last = count.checked_sub(1)? as f64;
            let (first, final_) = (
                ((from - origin) / self.size).floor(),
                ((to - origin) / self.size).floor(),
            );

            if !(first <= last && final_ >= 0.0 && first <= final_) {
                return None;
            }
            Some(first.max(0.0) as usize..=final_.min(last) as usize)
        };
        Some((
            along(low.x, high.x, self.low.x, self.columns)?,
            along(low.y, high.y, self.low.y, self.rows)?,
        ))
    }

    fn cells_in(
        &self,
        columns: &RangeInclusive<usize>,
        rows: &RangeInclusive<usize>,
    ) -> impl Iterator<Item = usize> {
        let (columns, width) = (columns.clone(), self.columns);
        rows.clone()
            .flat_map(move |row| columns.clone().map(move |column| row * width + column))
    }

    fn gather(&self, bounds: Bounds, coverage: Coverage, into: &mut Vec<usize>) -> Option<()> {
        into.extend_from_slice(&self.wide);

        let Some((columns, rows)) = self.covering(bounds) else {
            return Some(());
        };

        let covered = columns.clone().count() * rows.clone().count();

        if coverage == Coverage::MostRefused
            && covered as f64 > MOST_COVERED_SHARE * (self.columns * self.rows) as f64
        {
            return None;
        }

        for cell in self.cells_in(&columns, &rows) {
            let members = self
                .starts
                .get(cell)
                .zip(self.starts.get(cell + 1))
                .and_then(|(from, to)| self.members.get(*from..*to));

            into.extend_from_slice(members.unwrap_or_default());
        }
        Some(())
    }
}

#[cfg(test)]
pub mod tests {
    use std::{cell::Cell, collections::BTreeSet};

    use caditor_geometry::{Plane, Point3, Vector3};
    use caditor_render::{Projection, View, Viewpoint};
    use caditor_sketch::SplineKind;

    use super::*;
    use crate::{
        inference::Inferences,
        snap::{
            Accept, Lookup, POINT_TOLERANCE, Pointer, SCOPE_REACH, Target, circle_tangents_from,
            held, nearest_moved, point_within, resolve_inferring, tangents_from,
        },
        tracking::Acquired,
        viewport::SketchScreen,
    };

    pub struct Random(pub u64);

    impl Random {
        pub fn next(&mut self, low: f64, high: f64) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            low + (high - low) * ((self.0 >> 11) as f64 / (1u64 << 53) as f64)
        }

        pub fn point(&mut self, low: f64, high: f64) -> Point2 {
            Point2::new(self.next(low, high), self.next(low, high))
        }
    }

    pub struct Counted<'s, S> {
        pub screen: &'s S,
        pub projections: Cell<usize>,
    }

    impl<'s, S: Screen> Counted<'s, S> {
        pub fn new(screen: &'s S) -> Self {
            Self {
                screen,
                projections: Cell::new(0),
            }
        }

        pub fn taken(&self) -> usize {
            self.projections.replace(0)
        }
    }

    impl<S: Screen> Screen for Counted<'_, S> {
        fn to_screen(&self, point: Point2) -> Option<Vector2> {
            self.projections.set(self.projections.get() + 1);
            self.screen.to_screen(point)
        }

        fn to_sketch(&self, point: Vector2) -> Option<Point2> {
            self.screen.to_sketch(point)
        }

        fn reach_on_sketch(&self, centre: Vector2, radius: f64) -> Option<(Point2, Point2)> {
            self.screen.reach_on_sketch(centre, radius)
        }
    }

    pub fn assorted(seed: u64) -> Sketch {
        let mut sketch = Sketch::new(Plane::XY);
        let mut random = Random(seed);

        for _ in 0..120 {
            let from = random.point(0.0, 100.0);

            sketch.add_line(from, from + random.point(-12.0, 12.0));
        }

        for _ in 0..25 {
            let centre = random.point(0.0, 100.0);

            sketch.add_circle(centre, random.next(0.5, 9.0));
        }

        for _ in 0..25 {
            let centre = random.point(0.0, 100.0);
            let radius = random.next(1.0, 9.0);
            let (start, end) = (random.next(0.0, 6.3), random.next(0.0, 6.3));

            sketch.add_arc(
                centre,
                centre + Vector2::from_angle(start) * radius,
                centre + Vector2::from_angle(end) * radius,
            );
        }

        for index in 0..8 {
            let from = random.point(0.0, 90.0);
            let points: Vec<Point2> = (0..5)
                .map(|step| {
                    from + Vector2::new(3.0 * f64::from(step), 0.0) + random.point(-4.0, 4.0)
                })
                .collect();
            let kind = match index % 4 {
                0 => SplineKind::OPEN,
                1 => SplineKind::fit(false),
                2 => SplineKind::fit(true),
                _ => SplineKind::Control { closed: true },
            };

            sketch.add_spline_of(&points, kind);
        }

        for index in 0..16 {
            let centre = random.point(0.0, 100.0);
            let major =
                centre + Vector2::from_angle(random.next(0.0, 6.3)) * random.next(2.0, 10.0);
            let minor = random.next(0.5, 2.0);

            if index % 2 == 0 {
                sketch.add_ellipse(centre, major, minor);
            } else {
                let (start, end) = (random.point(-5.0, 5.0), random.point(-5.0, 5.0));

                sketch.add_elliptical_arc(centre, major, minor, centre + start, centre + end);
            }
        }

        for _ in 0..40 {
            sketch.add_point(random.point(-5.0, 105.0));
        }

        for _ in 0..8 {
            let corner = random.point(0.0, 90.0);
            let (width, height) = (random.next(2.0, 30.0), random.next(2.0, 30.0));

            let corners = [
                corner,
                corner + Vector2::new(width, 0.0),
                corner + Vector2::new(width, height),
                corner + Vector2::new(0.0, height),
            ];

            for (from, to) in corners.iter().zip(corners.iter().cycle().skip(1)) {
                sketch.add_line(*from, *to);
            }
        }

        for _ in 0..4 {
            let corners = [
                random.point(0.0, 100.0),
                random.point(0.0, 100.0),
                random.point(0.0, 100.0),
            ];

            for (from, to) in corners.iter().zip(corners.iter().cycle().skip(1)) {
                sketch.add_line(*from, *to);
            }
        }

        sketch.add_line(Point2::new(-40.0, -30.0), Point2::new(140.0, 130.0));
        sketch.add_circle(Point2::new(50.0, 50.0), 70.0);
        sketch
    }

    pub fn screens(target: Point3, distance: f64) -> Vec<SketchScreen> {
        let views = [
            (Vector3::Z, Projection::Perspective),
            (Vector3::new(0.0, -1.0, 1.0), Projection::Perspective),
            (Vector3::new(1.0, -2.0, 1.5), Projection::Perspective),
            (Vector3::new(0.3, -1.0, 0.12), Projection::Perspective),
            (Vector3::new(0.0, -1.0, 0.03), Projection::Perspective),
            (Vector3::new(-1.0, 0.5, 0.8), Projection::Orthographic),
            (Vector3::new(0.2, 0.3, -1.0), Projection::Perspective),
        ];
        views
            .into_iter()
            .map(|(from, projection)| {
                let viewpoint = Viewpoint::looking_from(from, target, distance).unwrap();
                let view = View::new(viewpoint, 1200.0, 800.0).with_projection(projection);
                SketchScreen::new(view, Plane::XY, 1.0)
            })
            .collect()
    }

    fn points_in(sketch: &Sketch) -> usize {
        sketch
            .entities()
            .filter(|(_, entity)| matches!(entity, Entity::Point(_)))
            .count()
    }

    pub fn pointers(screen: &SketchScreen, sketch: &Sketch, random: &mut Random) -> Vec<Pointer> {
        let on_grid = (0..20).flat_map(|column| {
            (0..13).map(move |row| {
                Vector2::new(
                    30.0 + 60.0 * f64::from(column),
                    30.0 + 60.0 * f64::from(row),
                )
            })
        });
        let beside_points: Vec<Vector2> = sketch
            .entities()
            .filter_map(|(_, entity)| match entity {
                Entity::Point(at) => screen.to_screen(*at),
                _ => None,
            })
            .step_by(5)
            .map(|at| at + random.point(-7.0, 7.0))
            .collect();
        on_grid
            .chain(beside_points)
            .filter_map(|at| {
                Some(Pointer {
                    screen: at,
                    sketch: screen.to_sketch(at)?,
                })
            })
            .collect()
    }

    fn lookup<'a>(index: Option<&'a SnapIndex>, accept: Accept) -> Lookup<'a> {
        Lookup {
            pending: &[],
            accept,
            extended: &[],
            ignored: &[],
            bodies: None,
            index,
            inferred: Inferences::default(),
        }
    }

    pub fn same_snaps_either_way(
        (sketch, index): (&Sketch, &SnapIndex),
        screen: &SketchScreen,
        pointer: Pointer,
    ) -> bool {
        let indexed = Some(index);
        let rim = Accept::OnCircle {
            center: Point2::new(50.0, 50.0),
            radius: 30.0,
        };
        let from = Point2::new(48.0, 52.0);
        let moved: Vec<(EntityId, Pointer)> = [
            Vector2::ZERO,
            Vector2::new(45.0, 5.0),
            Vector2::new(-10.0, -70.0),
        ]
        .into_iter()
        .enumerate()
        .filter_map(|(at, offset)| {
            let screen_at = pointer.screen + offset;
            Some((
                EntityId::from_raw(1_000_000 + at as u64),
                Pointer {
                    screen: screen_at,
                    sketch: screen.to_sketch(screen_at)?,
                },
            ))
        })
        .collect();
        let moving = BTreeSet::new();

        let mut snapped_anything = false;

        for accept in [Accept::Anything, Accept::Points, rim] {
            let indexed_snap = resolve_inferring(sketch, screen, pointer, lookup(indexed, accept));
            let whole_snap = resolve_inferring(sketch, screen, pointer, lookup(None, accept));

            assert_eq!(indexed_snap, whole_snap);

            if matches!(accept, Accept::Anything) {
                snapped_anything = whole_snap.is_some();
            }

            for grid in [None, Some(5.0)] {
                assert_eq!(
                    held(sketch, screen, pointer, lookup(indexed, accept), grid),
                    held(sketch, screen, pointer, lookup(None, accept), grid),
                );
            }
        }

        assert_eq!(
            tangents_from((sketch, indexed), screen, pointer, from),
            tangents_from((sketch, None), screen, pointer, from),
        );
        assert_eq!(
            circle_tangents_from((sketch, indexed), screen, pointer, from, 18.0),
            circle_tangents_from((sketch, None), screen, pointer, from, 18.0),
        );
        assert_eq!(
            point_within(
                (sketch, indexed),
                screen,
                pointer,
                &[],
                Inferences::default(),
                24.0,
                &|_| true
            ),
            point_within(
                (sketch, None),
                screen,
                pointer,
                &[],
                Inferences::default(),
                24.0,
                &|_| true
            ),
        );
        assert_eq!(
            nearest_moved(
                (sketch, indexed),
                screen,
                &moved,
                &moving,
                POINT_TOLERANCE,
                None,
                Inferences::default()
            ),
            nearest_moved(
                (sketch, None),
                screen,
                &moved,
                &moving,
                POINT_TOLERANCE,
                None,
                Inferences::default()
            ),
        );

        snapped_anything
    }

    #[test]
    fn the_scope_reaches_every_pull_a_snap_takes() {
        for pull in [
            snap::POINT_TOLERANCE,
            snap::CURVE_TOLERANCE,
            snap::HELD_POINT_PULL,
            snap::HELD_CURVE_PULL,
            snap::POINT_PULL_ALONG_CURVE,
        ] {
            assert!(pull <= SCOPE_REACH);
        }
    }

    fn assert_indexed_snaps_match_views(
        views: &[SketchScreen],
        seed: u64,
    ) -> (usize, usize, usize) {
        let sketch = assorted(7);
        let index = SnapIndex::of(&sketch);
        let mut random = Random(seed);
        let (mut snapped, mut scoped, mut whole) = (0, 0, 0);

        for screen in views {
            for pointer in pointers(screen, &sketch, &mut random) {
                snapped += usize::from(same_snaps_either_way((&sketch, &index), screen, pointer));

                let scope = Scope::around(
                    Some(&index),
                    &sketch,
                    screen,
                    [(pointer.screen, SCOPE_REACH)],
                );
                if scope.visited(&sketch) < sketch.entities().len() {
                    scoped += 1;
                } else {
                    whole += 1;
                }
            }
        }
        (snapped, scoped, whole)
    }

    #[test]
    fn indexed_snaps_are_those_of_the_whole_walk_from_steep_views() {
        let all = screens(Point3::new(50.0, 50.0, 0.0), 160.0);
        let (snapped, scoped, whole) = assert_indexed_snaps_match_views(&all[..3], 11);

        assert!(snapped > 120, "{snapped} pointers snapped");
        assert!(scoped > 10 * whole, "{scoped} scoped against {whole} whole");
    }

    #[test]
    fn indexed_snaps_are_those_of_the_whole_walk_from_grazing_views() {
        let all = screens(Point3::new(50.0, 50.0, 0.0), 160.0);
        let (snapped, scoped, whole) = assert_indexed_snaps_match_views(&all[3..5], 17);

        assert!(snapped > 60, "{snapped} pointers snapped");
        assert!(scoped > whole, "{scoped} scoped against {whole} whole");
        assert!(whole > 0);
    }

    #[test]
    fn indexed_snaps_are_those_of_the_whole_walk_from_orthographic_and_underside_views() {
        let all = screens(Point3::new(50.0, 50.0, 0.0), 160.0);
        let (snapped, scoped, whole) = assert_indexed_snaps_match_views(&all[5..], 23);

        assert!(snapped > 80, "{snapped} pointers snapped");
        assert!(scoped > 10 * whole, "{scoped} scoped against {whole} whole");
    }

    #[test]
    fn sketches_with_nothing_to_spread_over_cells_snap_as_the_whole_walk_does() {
        let mut lone = Sketch::new(Plane::XY);
        let mut upright = Sketch::new(Plane::XY);
        let mut far = Sketch::new(Plane::XY);

        lone.add_point(Point2::new(3.0, 4.0));

        for step in 0..30 {
            let y = f64::from(step) * 2.5;

            upright.add_point(Point2::new(10.0, y));
            upright.add_line(Point2::new(10.0, y), Point2::new(10.0, y + 1.0));
        }

        far.add_line(Point2::new(0.0, 0.0), Point2::new(5.0, 5.0));
        far.add_point(Point2::new(4.0e5, -3.0e5));
        far.add_circle(Point2::new(20.0, 20.0), 1.0e5);

        let mut random = Random(3);

        for sketch in [Sketch::new(Plane::XY), lone, upright, far] {
            let index = SnapIndex::of(&sketch);

            for screen in screens(Point3::new(10.0, 10.0, 0.0), 120.0) {
                for pointer in pointers(&screen, &sketch, &mut random) {
                    same_snaps_either_way((&sketch, &index), &screen, pointer);
                }
            }
        }
    }

    #[test]
    fn an_index_of_another_sketch_is_not_used() {
        let sketch = assorted(5);
        let mut grown = sketch.clone();

        let index = SnapIndex::of(&sketch);
        let line = grown.add_line(Point2::new(200.0, 200.0), Point2::new(210.0, 200.0));
        let screen = &screens(Point3::new(200.0, 200.0, 0.0), 120.0)[0];
        let at = Point2::new(205.0, 200.2);

        let pointer = Pointer {
            screen: screen.to_screen(at).unwrap(),
            sketch: at,
        };

        let scope = Scope::around(
            Some(&index),
            &grown,
            screen,
            [(pointer.screen, SCOPE_REACH)],
        );
        let snapped = resolve_inferring(
            &grown,
            screen,
            pointer,
            lookup(Some(&index), Accept::Anything),
        );

        let Some(Entity::Line { start, .. }) = grown.entity(line).cloned() else {
            panic!("the added line is a line");
        };
        let ending = EndingAt::lines(Some(&index), &grown, start);

        assert_eq!(scope.visited(&grown), grown.entities().len());
        assert!(snapped.is_some_and(|snapped| snapped.target.entity() == Some(line)));
        assert_eq!(ending.ids(&grown).collect::<Vec<_>>(), [line]);
        assert_eq!(ending.examined(&grown), grown.entities().len());
    }

    fn ending_at_each_point(sketch: &Sketch, every: usize) -> usize {
        let index = SnapIndex::of(sketch);
        let mut most_examined = 0;
        let mut found = (0, 0);

        let points: Vec<EntityId> = sketch
            .entities()
            .filter_map(|(id, entity)| matches!(entity, Entity::Point(_)).then_some(id))
            .step_by(every)
            .collect();

        for point in points {
            let ways = [
                (
                    EndingAt::lines(Some(&index), sketch, point),
                    EndingAt::lines(None, sketch, point),
                ),
                (
                    EndingAt::arcs(Some(&index), sketch, point),
                    EndingAt::arcs(None, sketch, point),
                ),
            ];

            for (indexed, walked) in &ways {
                let ids: Vec<EntityId> = indexed.ids(sketch).collect();

                assert_eq!(ids, walked.ids(sketch).collect::<Vec<_>>());
                assert_eq!(walked.examined(sketch), sketch.entities().len());

                most_examined = most_examined.max(indexed.examined(sketch));
            }

            let mut indexed = Acquired::default();
            let mut walked = Acquired::default();

            indexed.note((sketch, Some(&index)), Target::Point(point), Point2::ZERO);
            walked.note((sketch, None), Target::Point(point), Point2::ZERO);

            assert_eq!(indexed, walked);

            found.0 += ways[0].0.ids(sketch).count();
            found.1 += ways[1].0.ids(sketch).count();
        }

        assert!(found.0 > 0 && found.1 > 0, "{found:?} lines and arcs found");
        most_examined
    }

    #[test]
    fn the_lines_and_arcs_ending_at_a_point_are_looked_up_among_those_there_however_large_the_sketch()
     {
        let small = assorted(7);
        let large = crate::viewport::timing::large_sketch();

        let in_small = ending_at_each_point(&small, 1);
        let in_large = ending_at_each_point(&large, 499);

        assert!(large.entities().len() > 50 * small.entities().len());
        assert!(
            (1..=2).contains(&in_small) && (1..=2).contains(&in_large),
            "{in_small} and {in_large} examined"
        );
    }

    fn large_sketch_screen(from: Vector3, distance: f64) -> SketchScreen {
        let viewpoint =
            Viewpoint::looking_from(from, Point3::new(300.0, 200.0, 0.0), distance).unwrap();
        SketchScreen::new(View::new(viewpoint, 1600.0, 1000.0), Plane::XY, 1.0)
    }

    #[test]
    fn a_hover_on_a_large_sketch_visits_only_nearby_entities() {
        let sketch = crate::viewport::timing::large_sketch();
        let index = SnapIndex::of(&sketch);
        let screen = large_sketch_screen(Vector3::new(0.0, -0.4, 1.0), 300.0);
        let counted = Counted::new(&screen);
        let points = points_in(&sketch);

        for at in [
            Point2::new(300.4, 200.3),
            Point2::new(152.0, 251.2),
            Point2::new(301.5, 200.5),
        ] {
            let pointer = Pointer {
                screen: screen.to_screen(at).unwrap(),
                sketch: at,
            };

            let scope = Scope::around(
                Some(&index),
                &sketch,
                &screen,
                [(pointer.screen, SCOPE_REACH)],
            );
            let indexed = resolve_inferring(
                &sketch,
                &counted,
                pointer,
                lookup(Some(&index), Accept::Anything),
            );
            let indexed_projections = counted.taken();
            let walked =
                resolve_inferring(&sketch, &counted, pointer, lookup(None, Accept::Anything));
            let walked_projections = counted.taken();

            assert_eq!(indexed, walked);
            assert!(indexed.is_some());
            assert!(
                scope.visited(&sketch) <= 120,
                "{} visited",
                scope.visited(&sketch)
            );
            assert!(
                indexed_projections <= 400,
                "{indexed_projections} projections"
            );
            assert!(walked_projections >= points);
        }
    }

    #[test]
    fn a_hover_whose_reach_crosses_the_horizon_walks_the_whole_sketch() {
        let sketch = crate::viewport::timing::large_sketch();
        let index = SnapIndex::of(&sketch);
        let screen = large_sketch_screen(Vector3::new(0.0, -1.0, 0.04), 300.0);

        let horizon = (0..1000)
            .map(|row| Vector2::new(800.0, f64::from(row)))
            .find(|at| screen.to_sketch(*at).is_some())
            .unwrap();
        let below = horizon + Vector2::new(0.0, 4.0);
        let pointer = Pointer {
            screen: below,
            sketch: screen.to_sketch(below).unwrap(),
        };
        let near = Vector2::new(800.0, 900.0);
        let close = Pointer {
            screen: near,
            sketch: screen.to_sketch(near).unwrap(),
        };

        let reaching = Scope::around(
            Some(&index),
            &sketch,
            &screen,
            [(pointer.screen, SCOPE_REACH)],
        );
        let nearby = Scope::around(
            Some(&index),
            &sketch,
            &screen,
            [(close.screen, SCOPE_REACH)],
        );

        assert_eq!(screen.reach_on_sketch(pointer.screen, SCOPE_REACH), None);
        assert_eq!(reaching.visited(&sketch), sketch.entities().len());
        assert!(nearby.visited(&sketch) < sketch.entities().len() / 10);
        assert_eq!(
            resolve_inferring(
                &sketch,
                &screen,
                pointer,
                lookup(Some(&index), Accept::Anything)
            ),
            resolve_inferring(&sketch, &screen, pointer, lookup(None, Accept::Anything)),
        );
    }

    #[test]
    fn a_drag_of_several_points_on_a_large_sketch_visits_only_what_lies_near_them() {
        let sketch = crate::viewport::timing::large_sketch();
        let index = SnapIndex::of(&sketch);
        let screen = large_sketch_screen(Vector3::Z, 400.0);
        let counted = Counted::new(&screen);
        let moving = BTreeSet::new();

        let moved: Vec<(EntityId, Pointer)> = sketch
            .entities()
            .filter_map(|(id, entity)| match entity {
                Entity::Point(at) if at.distance(Point2::new(300.0, 200.0)) < 60.0 => {
                    Some((id, *at))
                }

                _ => None,
            })
            .step_by(7)
            .take(40)
            .map(|(id, at)| {
                let sketch = at + Vector2::new(0.2, 0.1);
                (
                    id,
                    Pointer {
                        screen: screen.to_screen(sketch).unwrap(),
                        sketch,
                    },
                )
            })
            .collect();

        let indexed = nearest_moved(
            (&sketch, Some(&index)),
            &counted,
            &moved,
            &moving,
            POINT_TOLERANCE,
            None,
            Inferences::default(),
        );
        let indexed_projections = counted.taken();
        let walked = nearest_moved(
            (&sketch, None),
            &counted,
            &moved,
            &moving,
            POINT_TOLERANCE,
            None,
            Inferences::default(),
        );
        let walked_projections = counted.taken();

        let scope = Scope::around(
            Some(&index),
            &sketch,
            &screen,
            moved
                .iter()
                .map(|(_, pointer)| (pointer.screen, POINT_TOLERANCE)),
        );

        assert_eq!(moved.len(), 40);
        assert_eq!(indexed, walked);
        assert!(indexed.is_some());
        assert!(
            scope.visited(&sketch) <= 40 * 16,
            "{} visited",
            scope.visited(&sketch)
        );
        assert!(
            indexed_projections <= 40 * 32,
            "{indexed_projections} projections"
        );
        assert!(walked_projections >= points_in(&sketch));
    }
}
