use caditor_document::{
    AxisSide, FeatureId, FeatureKind, RegionChoice, Revolve, RevolveAxis, RevolveExtent,
    SolidFeature, Transaction, displayed_axis,
};
use caditor_expression::{Dimension, Expression};
use caditor_geometry::{Aabb2, Plane, Point2, Point3, Ray, Vector2, Vector3};
use caditor_render::{Batch, View};
use caditor_sketch::Reference;

use crate::{
    feature_fields::Rule,
    handle_snap::{self, Snap},
    manipulator::{self, Held},
    model::Model,
    move_manipulator::{
        ARROW_POINTS, Arrow, END_ON, GAP_POINTS, HIT_POINTS, Handle, HandleSegment,
        segment_distance,
    },
    reach_handles::start_offset,
    reversing::Flip,
    scene,
    scene_palette::ScenePalette,
    selection, solid_panel,
    units::Units,
};

const ARROW_SHARE: f64 = 0.6;
pub const STEP_DEGREES: f64 = 5.0;
const FULL_TURN_DEGREES: f64 = 360.0;
const SMALLEST_RADIUS: f64 = 1e-6;
const EDGE_ON_FACING: f64 = 0.2;
const NEAREST_SAMPLES: usize = 360;
const NEAREST_REFINEMENTS: usize = 24;
const EQUALLY_NEAR: f64 = 1e-6;
const ARC_STEP_DEGREES: f64 = 5.0;
const MAX_ARC_STEPS: f64 = 72.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnEnd {
    Only,
    Symmetric,
    Forward,
    Backward,
}

impl TurnEnd {
    fn caption(self) -> &'static str {
        match self {
            Self::Only => solid_panel::ANGLE,
            Self::Symmetric => solid_panel::TOTAL_ANGLE,
            Self::Forward => solid_panel::FORWARD_ANGLE,
            Self::Backward => solid_panel::BACKWARD_ANGLE,
        }
    }

    pub fn field_caption(self) -> &'static str {
        self.caption()
    }

    pub fn words(self) -> String {
        format!(
            "Drag to change the revolve's {}",
            self.caption().to_lowercase()
        )
    }

    fn slot(self, extent: &mut RevolveExtent) -> Option<&mut Expression> {
        match (self, extent) {
            (Self::Only, RevolveExtent::OneSide { angle, .. })
            | (Self::Symmetric, RevolveExtent::Symmetric { angle })
            | (Self::Forward, RevolveExtent::TwoSides { forward: angle, .. })
            | (
                Self::Backward,
                RevolveExtent::TwoSides {
                    backward: angle, ..
                },
            ) => Some(angle),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swing {
    pub foot: Point3,
    pub radial: Vector3,
    pub normal: Vector3,
    pub radius: f64,
}

impl Swing {
    pub fn at(&self, degrees: f64) -> Point3 {
        let (sin, cos) = degrees.to_radians().sin_cos();
        self.foot + (self.radial * cos + self.normal * sin) * self.radius
    }

    pub fn tangent(&self, degrees: f64) -> Vector3 {
        let (sin, cos) = degrees.to_radians().sin_cos();
        self.normal * cos - self.radial * sin
    }

    pub fn degrees_of(&self, ray: Ray) -> Option<f64> {
        self.degrees_near(ray, None)
    }

    pub fn degrees_near(&self, ray: Ray, near: Option<f64>) -> Option<f64> {
        let axis = self.radial.cross(self.normal);

        if ray.direction().dot(axis).abs() < EDGE_ON_FACING {
            return self.nearest_to_ray(ray, near);
        }

        let plane = caditor_geometry::Plane::new(self.foot, axis)?;
        self.degrees_at(ray.at(ray.intersect_plane(&plane)?))
    }

    fn gap_to_ray(&self, ray: Ray, degrees: f64) -> (f64, f64) {
        let from_origin = self.at(degrees) - ray.origin();
        let along = from_origin.dot(ray.direction());
        (
            (from_origin - ray.direction() * along).length_squared(),
            along,
        )
    }

    fn nearest_to_ray(&self, ray: Ray, near: Option<f64>) -> Option<f64> {
        if self.radius <= SMALLEST_RADIUS {
            return None;
        }

        let step = FULL_TURN_DEGREES / NEAREST_SAMPLES as f64;
        let gaps: Vec<f64> = (0..NEAREST_SAMPLES)
            .map(|index| self.gap_to_ray(ray, index as f64 * step).0)
            .collect();
        let refined = |index: usize| {
            let centre = index as f64 * step;
            let (mut low, mut high) = (centre - step, centre + step);

            for _ in 0..NEAREST_REFINEMENTS {
                let third = (high - low) / 3.0;
                let (left, right) = (low + third, high - third);
                if self.gap_to_ray(ray, left).0 < self.gap_to_ray(ray, right).0 {
                    high = right;
                } else {
                    low = left;
                }
            }
            (low + high) / 2.0
        };
        let before = gaps.iter().cycle().skip(NEAREST_SAMPLES - 1);
        let after = gaps.iter().cycle().skip(1);

        let minima: Vec<f64> = gaps
            .iter()
            .zip(before.zip(after))
            .enumerate()
            .filter(|(_, (gap, (before, after)))| gap <= before && gap < after)
            .map(|(index, _)| refined(index))
            .collect();
        let nearest = minima
            .iter()
            .map(|degrees| self.gap_to_ray(ray, *degrees).0)
            .fold(f64::INFINITY, f64::min);
        let scale = self.radius * self.radius;

        let contenders = minima
            .into_iter()
            .filter(|degrees| self.gap_to_ray(ray, *degrees).0 <= nearest + EQUALLY_NEAR * scale);
        match near {
            Some(near) => contenders.min_by(|a, b| {
                let apart = |degrees: &f64| {
                    ((degrees - near + 180.0).rem_euclid(FULL_TURN_DEGREES) - 180.0).abs()
                };
                apart(a).total_cmp(&apart(b))
            }),
            None => contenders.min_by(|a, b| {
                self.gap_to_ray(ray, *a)
                    .1
                    .total_cmp(&self.gap_to_ray(ray, *b).1)
            }),
        }
    }

    pub fn degrees_at(&self, point: Point3) -> Option<f64> {
        let offset = point - self.foot;
        let (across, up) = (offset.dot(self.radial), offset.dot(self.normal));
        (across.hypot(up) > SMALLEST_RADIUS).then(|| up.atan2(across).to_degrees())
    }

    pub fn snapped_near(&self, snap: Snap, near: f64) -> Option<f64> {
        let degrees = self.degrees_at(snap.pinned_point()?)?;
        Some(degrees + ((near - degrees) / FULL_TURN_DEGREES).round() * FULL_TURN_DEGREES)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Grip {
    end: TurnEnd,
    degrees: f64,
    sign: f64,
    per_point: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurnHandles {
    pub feature: FeatureId,
    swing: Swing,
    grips: [Option<Grip>; 2],
    forward: Vector3,
}

fn shown_revolve(model: &Model, feature: FeatureId) -> Option<&Revolve> {
    let kind = model
        .draft_kind(feature)
        .or_else(|| Some(&model.document().feature(feature)?.kind))?;
    match kind {
        FeatureKind::Solid(SolidFeature::Revolve(revolve)) => Some(revolve),
        _ => None,
    }
}

fn committed_revolve(model: &Model, feature: FeatureId) -> Option<&Revolve> {
    match &model.document().feature(feature)?.kind {
        FeatureKind::Solid(SolidFeature::Revolve(revolve)) => Some(revolve),
        _ => None,
    }
}

fn degrees(model: &Model, feature: FeatureId, expression: &Expression) -> Option<f64> {
    let parameters = model.shown_parameters(feature);
    expression
        .evaluate_as(Dimension::ANGLE, &|id| parameters.value(id))
        .ok()
}

fn axis_line(model: &Model, feature: FeatureId, revolve: &Revolve) -> Option<(Point3, Vector3)> {
    let document = model.document();
    let plane = scene::sketch_plane(document, model.evaluation(), revolve.sketch)?;
    match &revolve.axis {
        RevolveAxis::Sketch(line) => {
            if let Some(reference) = line.reference() {
                let along = match reference {
                    Reference::HorizontalAxis => plane.x_axis(),
                    Reference::VerticalAxis => plane.y_axis(),
                    Reference::Origin => return None,
                };

                return Some((plane.origin(), along));
            }

            let sketch = document.feature(revolve.sketch)?;
            let displayed = model.displayed_sketch(sketch)?;
            let (start, end) = displayed.line_endpoints(*line)?;

            let (start, end) = (plane.to_world(start), plane.to_world(end));
            Some((start, (end - start).try_normalize()?))
        }

        RevolveAxis::Model(axis) => {
            let ray = displayed_axis(model.evaluation(), feature, axis)?;
            Some((ray.origin(), ray.direction()))
        }
    }
}

fn on_axis_side(side: AxisSide, signed_distance: f64) -> bool {
    match side {
        AxisSide::Left => signed_distance > SMALLEST_RADIUS,
        AxisSide::Right => signed_distance < -SMALLEST_RADIUS,
    }
}

fn revolved_bounds(
    model: &Model,
    revolve: &Revolve,
    plane: &Plane,
    local_axis: Option<(Point2, Vector2)>,
) -> Option<Aabb2> {
    let document = model.document();
    let chosen = match (&revolve.regions, revolve.wall.as_deref()) {
        (RegionChoice::Chosen(_), None) => selection::offered(model.evaluation(), revolve.sketch),

        (_, None) if revolve.side.is_some() => {
            selection::offered(model.evaluation(), revolve.sketch)
        }

        _ => None,
    }
    .and_then(|offered| {
        let keys = offered.chosen(&revolve.regions);
        let bounds: Vec<Aabb2> = offered
            .regions
            .iter()
            .filter(|region| keys.contains(&region.region.key()))
            .filter_map(|region| region.region.bounds())
            .collect();
        let on_side = match (revolve.side, local_axis) {
            (Some(side), Some((axis_origin, axis_dir))) => bounds
                .iter()
                .copied()
                .filter(|box2| on_axis_side(side, axis_dir.perp_dot(box2.center() - axis_origin)))
                .reduce(Aabb2::union),
            _ => None,
        };
        on_side.or_else(|| bounds.into_iter().reduce(Aabb2::union))
    });
    chosen.or_else(|| {
        let bounds = model.sketch_bounds(document.feature(revolve.sketch)?)?;
        let centre = plane.to_local(bounds.center());

        let half = plane.to_local(bounds.max()) - centre;
        let half = Vector2::new(half.x.abs(), half.y.abs());
        Aabb2::from_points([centre - half, centre + half])
    })
}

fn swing(model: &Model, feature: FeatureId, revolve: &Revolve) -> Option<Swing> {
    let document = model.document();
    let plane = scene::sketch_plane(document, model.evaluation(), revolve.sketch)?;
    let (origin, along) = axis_line(model, feature, revolve)?;

    let local_origin = plane.to_local(origin);
    let local_axis = (plane.to_local(origin + along) - local_origin)
        .try_normalize()
        .map(|direction| (local_origin, direction));
    let bounds = revolved_bounds(model, revolve, &plane, local_axis)?;

    let offset_of = |local: Point2| {
        let point = plane.to_world(local);
        let foot = origin + along * (point - origin).dot(along);
        (foot, point - foot)
    };
    let center = bounds.center();
    let center_fits_side = match (revolve.side, local_axis) {
        (Some(side), Some((axis_origin, axis_dir))) => {
            on_axis_side(side, axis_dir.perp_dot(center - axis_origin))
        }

        _ => true,
    };

    let (foot, offset) = offset_of(center);

    let (foot, offset) = if center_fits_side && offset.length() > SMALLEST_RADIUS {
        (foot, offset)
    } else {
        let corners = [
            bounds.min(),
            Point2::new(bounds.max().x, bounds.min().y),
            bounds.max(),
            Point2::new(bounds.min().x, bounds.max().y),
        ];
        let farthest = |only_side: bool| {
            corners
                .into_iter()
                .filter(|corner| {
                    if !only_side {
                        return true;
                    }
                    match (revolve.side, local_axis) {
                        (Some(side), Some((axis_origin, axis_dir))) => {
                            on_axis_side(side, axis_dir.perp_dot(*corner - axis_origin))
                        }

                        _ => true,
                    }
                })
                .map(offset_of)
                .max_by(|a, b| a.1.length().total_cmp(&b.1.length()))
        };
        farthest(true).or_else(|| farthest(false))?
    };

    let radius = offset.length();
    let started = plane.normal() * start_offset(model, feature, &plane, revolve.start.as_ref())?;
    (radius > SMALLEST_RADIUS).then_some(Swing {
        foot: foot + started,
        radial: offset / radius,
        normal: plane.normal(),
        radius,
    })
}

fn grips(model: &Model, feature: FeatureId, extent: &RevolveExtent) -> [Option<Grip>; 2] {
    let grip = |end, expression: &Expression, sign: f64, share: f64| {
        degrees(model, feature, expression).map(|value| Grip {
            end,
            degrees: sign * value * share,
            sign,
            per_point: 1.0,
        })
    };
    match extent {
        RevolveExtent::OneSide { angle, reversed } => [
            grip(
                TurnEnd::Only,
                angle,
                if *reversed { -1.0 } else { 1.0 },
                1.0,
            ),
            None,
        ],
        RevolveExtent::Symmetric { angle } => [grip(TurnEnd::Symmetric, angle, 1.0, 0.5), None],
        RevolveExtent::TwoSides { forward, backward } => [
            grip(TurnEnd::Forward, forward, 1.0, 1.0),
            grip(TurnEnd::Backward, backward, -1.0, 1.0),
        ],
        RevolveExtent::Full
        | RevolveExtent::UpTo { .. }
        | RevolveExtent::UpToNext { .. }
        | RevolveExtent::UpToSurface { .. }
        | RevolveExtent::UpToBody { .. } => [None, None],
    }
}

pub fn primary(model: &Model, feature: FeatureId) -> Option<TurnEnd> {
    let revolve = committed_revolve(model, feature)?;
    let end = grips(model, feature, &revolve.extent)
        .into_iter()
        .flatten()
        .next()?
        .end;
    let mut extent = revolve.extent.clone();

    let slot = end.slot(&mut extent)?;
    let free = Held::of(model.document(), feature, end.caption(), slot)
        .driven()
        .is_none();
    free.then_some(end)
}

pub fn turn_arcs(model: &Model, feature: FeatureId) -> Vec<(TurnEnd, Vec<Point3>)> {
    let Some(revolve) = committed_revolve(model, feature) else {
        return Vec::new();
    };
    let Some(swing) = swing(model, feature, revolve) else {
        return Vec::new();
    };
    grips(model, feature, &revolve.extent)
        .into_iter()
        .flatten()
        .map(|grip| {
            let from = match grip.end {
                TurnEnd::Symmetric => -grip.degrees,
                TurnEnd::Only | TurnEnd::Forward | TurnEnd::Backward => 0.0,
            };
            let span = grip.degrees - from;
            let steps = (span.abs() / ARC_STEP_DEGREES)
                .ceil()
                .clamp(1.0, MAX_ARC_STEPS);

            let points = (0..=steps as usize)
                .map(|step| swing.at(from + span * step as f64 / steps))
                .collect();
            (grip.end, points)
        })
        .collect()
}

impl TurnHandles {
    pub fn of(
        model: &Model,
        feature: FeatureId,
        view: &View,
        pixels_per_point: f64,
    ) -> Option<Self> {
        let revolve = shown_revolve(model, feature)?;
        let swing = swing(model, feature, revolve)?;

        let grips = grips(model, feature, &revolve.extent).map(|found| {
            let grip = found?;
            let at = swing.at(grip.degrees);
            let direction = swing.tangent(grip.degrees) * grip.sign;
            let depth = view.view_depth(at);
            let per_point = pixels_per_point * view.units_per_pixel_at(depth);

            let shown = view.is_drawn_at(depth)
                && per_point.is_finite()
                && per_point > 0.0
                && direction.dot(view.sight_at(at)).abs() < END_ON;
            shown.then_some(Grip { per_point, ..grip })
        });

        grips.iter().any(Option::is_some).then_some(Self {
            feature,
            swing,
            grips,
            forward: view.forward(),
        })
    }

    fn grip(&self, end: TurnEnd) -> Option<Grip> {
        self.grips
            .iter()
            .flatten()
            .find(|grip| grip.end == end)
            .copied()
    }

    fn segment(&self, grip: Grip) -> (Point3, Point3, Vector3) {
        let at = self.swing.at(grip.degrees);
        let direction = self.swing.tangent(grip.degrees) * grip.sign;
        (
            at + direction * GAP_POINTS * grip.per_point,
            at + direction * ARROW_POINTS * ARROW_SHARE * grip.per_point,
            direction,
        )
    }

    #[cfg(test)]
    pub fn step(&self) -> f64 {
        STEP_DEGREES
    }

    pub fn driven(&self, model: &Model, handle: Handle) -> Option<String> {
        let Handle::Revolve(end) = handle else {
            return None;
        };
        let revolve = committed_revolve(model, self.feature)?;
        let mut extent = revolve.extent.clone();

        let slot = end.slot(&mut extent)?;
        Held::of(model.document(), self.feature, end.caption(), slot).driven()
    }

    pub fn segments(&self) -> Vec<HandleSegment> {
        self.grips
            .iter()
            .flatten()
            .map(|grip| {
                let (from, tip, _) = self.segment(*grip);
                (from, tip)
            })
            .collect()
    }

    pub fn hit(&self, view: &View, cursor: Vector2, pixels_per_point: f64) -> Option<Handle> {
        let reach = HIT_POINTS * pixels_per_point;
        self.grips
            .iter()
            .flatten()
            .filter_map(|grip| {
                let (from, to, _) = self.segment(*grip);

                let distance = segment_distance(view.project(from)?, view.project(to)?, cursor);
                Some((distance, Handle::Revolve(grip.end)))
            })
            .filter(|(distance, _)| *distance <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, handle)| handle)
    }

    #[cfg(test)]
    pub fn grip_at(&self, handle: Handle, turned: f64) -> Option<Point3> {
        let Handle::Revolve(end) = handle else {
            return None;
        };
        let grip = self.grip(end)?;
        let (from, tip, _) = self.segment(grip);

        let offset = from.lerp(tip, 0.6) - self.swing.foot;
        let axis = self.swing.radial.cross(self.swing.normal);

        let (x, y, z) = (
            offset.dot(self.swing.radial),
            offset.dot(self.swing.normal),
            offset.dot(axis),
        );
        let (sin, cos) = (grip.sign * turned).to_radians().sin_cos();
        Some(
            self.swing.foot
                + self.swing.radial * (x * cos - y * sin)
                + self.swing.normal * (x * sin + y * cos)
                + axis * z,
        )
    }

    #[cfg(test)]
    pub fn foot(&self, handle: Handle) -> Option<Point3> {
        let Handle::Revolve(end) = handle else {
            return None;
        };
        Some(self.swing.at(self.grip(end)?.degrees))
    }

    pub fn add_to(&self, batch: &mut Batch, palette: &ScenePalette, highlighted: Option<Handle>) {
        for grip in self.grips.iter().flatten() {
            let (from, tip, direction) = self.segment(*grip);
            let colour = if highlighted == Some(Handle::Revolve(grip.end)) {
                palette.handle_highlighted
            } else {
                palette.handle
            };

            Arrow {
                from,
                tip,
                direction,
                per_point: grip.per_point,
                forward: self.forward,
            }
            .add_to(batch, colour);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TurnDrag {
    start: Revolve,
    end: TurnEnd,
    swing: Swing,
    sign: f64,
    share: f64,
    limit: f64,
    last: f64,
    swept: f64,
    from: f64,
    value: f64,
    snapped: Option<Snap>,
}

impl TurnDrag {
    pub fn begin(model: &Model, handles: &TurnHandles, end: TurnEnd, ray: Ray) -> Option<Self> {
        let start = committed_revolve(model, handles.feature)?.clone();
        let grip = handles.grip(end)?;
        let mut extent = start.extent.clone();

        let from = degrees(model, handles.feature, end.slot(&mut extent)?)?;
        let other = match (&start.extent, end) {
            (RevolveExtent::TwoSides { backward, .. }, TurnEnd::Forward) => {
                degrees(model, handles.feature, backward)?
            }

            (RevolveExtent::TwoSides { forward, .. }, TurnEnd::Backward) => {
                degrees(model, handles.feature, forward)?
            }

            _ => 0.0,
        };
        let last = handles.swing.degrees_of(ray)?;
        Some(Self {
            start,
            end,
            swing: handles.swing,
            sign: grip.sign,
            share: if end == TurnEnd::Symmetric { 2.0 } else { 1.0 },
            limit: FULL_TURN_DEGREES - other,
            last,
            swept: 0.0,
            from,
            value: from,
            snapped: None,
        })
    }

    pub fn follow(&mut self, ray: Ray, free: bool, snap: Option<Snap>) -> bool {
        let Some(now) = self.swing.degrees_near(ray, Some(self.last)) else {
            return false;
        };
        let turned = (now - self.last + 180.0).rem_euclid(360.0) - 180.0;

        self.last = now;
        self.swept += turned;

        let wanted = self.from + self.sign * self.share * self.swept;
        let snapped = snap
            .filter(|_| !free)
            .and_then(|snap| {
                let shown = self.sign * wanted / self.share;
                let degrees = self.swing.snapped_near(snap, shown)?;
                Some((self.sign * self.share * degrees, snap))
            })
            .filter(|(value, _)| self.limited(*value) == *value);

        let (value, snapped) = match snapped {
            Some((value, snap)) => (value, Some(snap)),
            None if free => (self.limited(wanted), None),
            None => (
                self.limited(handle_snap::stepped_from(self.from, wanted, STEP_DEGREES)),
                None,
            ),
        };

        let changed = value != self.value || snapped != self.snapped;

        self.value = value;
        self.snapped = snapped;
        changed
    }

    fn limited(&self, value: f64) -> f64 {
        let least = STEP_DEGREES.min(self.limit);

        if self.end != TurnEnd::Only {
            return value.clamp(least, self.limit);
        }

        let size = value.abs().clamp(least, self.limit);
        if value < 0.0 { -size } else { size }
    }

    fn flips(&self) -> bool {
        self.value < 0.0
    }

    pub fn has_moved(&self) -> bool {
        self.value != self.from
    }

    pub fn transaction(&self, model: &Model, feature: FeatureId) -> Option<Transaction> {
        let document = model.document();
        let mut probe = self.start.extent.clone();

        let held = Held::of(
            document,
            feature,
            self.end.caption(),
            self.end.slot(&mut probe)?,
        );
        let mut revolve = self.start.clone();
        let mut named = Vec::new();

        held.set(
            self.end.slot(&mut revolve.extent)?,
            model.units().angle.measured(self.value.abs()),
            &mut named,
        );

        if self.flips()
            && let RevolveExtent::OneSide { reversed, .. } = &mut revolve.extent
        {
            *reversed = !*reversed;
        }
        manipulator::keeping_names(
            document,
            feature,
            FeatureKind::Solid(SolidFeature::Revolve(revolve)),
            named,
        )
    }

    pub fn readout(&self, units: Units) -> String {
        let shown = format!(
            "{} {}",
            self.end.caption(),
            units.angle_readout(self.value.abs())
        );
        let shown = match self.snapped {
            Some(snap) => format!("{shown} {}", snap.kind.words()),
            None => shown,
        };
        if self.flips() {
            format!("{shown}, {}", Flip::Reversed.words())
        } else {
            shown
        }
    }
}

pub fn field_rule(model: &Model, feature: FeatureId, end: TurnEnd) -> Rule {
    let other = committed_revolve(model, feature).and_then(|revolve| match &revolve.extent {
        RevolveExtent::TwoSides { forward, backward } => match end {
            TurnEnd::Forward => Some(backward),
            TurnEnd::Backward => Some(forward),
            TurnEnd::Only | TurnEnd::Symmetric => None,
        },
        RevolveExtent::Full
        | RevolveExtent::OneSide { .. }
        | RevolveExtent::Symmetric { .. }
        | RevolveExtent::UpTo { .. }
        | RevolveExtent::UpToNext { .. }
        | RevolveExtent::UpToSurface { .. }
        | RevolveExtent::UpToBody { .. } => None,
    });
    match other {
        Some(other) => Rule::TurnBeside(degrees(model, feature, other).unwrap_or(0.0)),
        None => Rule::Turn,
    }
}

pub fn typed(
    model: &Model,
    feature: FeatureId,
    end: TurnEnd,
    value: Expression,
) -> Option<Transaction> {
    let document = model.document();
    let start = committed_revolve(model, feature)?;
    let mut probe = start.extent.clone();

    let held = Held::of(document, feature, end.caption(), end.slot(&mut probe)?);
    let mut revolve = start.clone();
    let mut named = Vec::new();

    held.set(end.slot(&mut revolve.extent)?, value, &mut named);
    manipulator::keeping_names(
        document,
        feature,
        FeatureKind::Solid(SolidFeature::Revolve(revolve)),
        named,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring() -> Swing {
        Swing {
            foot: Point3::ZERO,
            radial: Vector3::X,
            normal: Vector3::Y,
            radius: 10.0,
        }
    }

    fn grazing_through(swing: &Swing, degrees: f64, height: f64) -> Ray {
        let target = swing.at(degrees);
        let origin = target + Vector3::new(0.0, -100.0, height);
        Ray::new(origin, target - origin).unwrap()
    }

    #[test]
    fn a_ray_nearly_edge_on_to_the_ring_still_reads_the_angle_it_passes_through() {
        let swing = ring();
        let ray = grazing_through(&swing, 30.0, 3.0);

        let read = swing.degrees_of(ray).unwrap();

        assert!(ray.direction().dot(Vector3::Z).abs() < EDGE_ON_FACING);
        assert!((read - 30.0).abs() < 0.5, "{read}");
    }

    #[test]
    fn a_ray_exactly_in_the_plane_of_the_ring_reads_an_angle_instead_of_nothing() {
        let swing = ring();
        let target = swing.at(120.0);
        let ray = Ray::new(target - Vector3::Y * 100.0, Vector3::Y).unwrap();

        assert!(swing.degrees_of(ray).is_some());
        assert!(swing.degrees_near(ray, Some(120.0)).is_some());
    }

    #[test]
    fn edge_on_the_pointer_keeps_the_branch_it_was_on_and_sweeps_the_way_it_moves() {
        let swing = ring();
        let mut last = 20.0;
        let mut swept = 0.0;

        for degrees in [25.0, 30.0, 35.0, 40.0] {
            let ray = grazing_through(&swing, degrees, 2.0);
            let now = swing.degrees_near(ray, Some(last)).unwrap();

            swept += (now - last + 180.0).rem_euclid(360.0) - 180.0;
            last = now;
        }

        assert!((swept - 20.0).abs() < 2.0, "{swept}");
    }

    #[test]
    fn facing_the_ring_reads_where_the_ray_crosses_its_plane() {
        let swing = ring();
        let target = swing.at(75.0);
        let ray = Ray::new(target + Vector3::Z * 50.0, -Vector3::Z).unwrap();

        let read = swing.degrees_near(ray, Some(0.0)).unwrap();

        assert!((read - 75.0).abs() < 1e-9, "{read}");
    }
}
