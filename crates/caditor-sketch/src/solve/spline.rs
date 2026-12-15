use std::{cell::OnceCell, cmp::Ordering, sync::Arc};

use caditor_geometry::{Point2, Vector2};

use crate::{
    constraint::Constraint,
    curve::{
        BSpline, CONIC_DEGREE, CONIC_KNOTS, MAX_SPLINE_DEGREE, clamped_knots, conic_weight,
        graded_knots, looped_knots, periodic_knots, piece_knots, span_knots,
    },
    entity::{Entity, FitSpacing, Role, SplineKind},
    handle::{HandledLayout, Row},
    id::{ConstraintId, EntityId},
    sketch::{Sketch, SketchError},
    solve::{
        equation::{
            CircleHandle, Context, Equation, Form, LengthOf, LineHandle, ParameterHandle,
            PointHandle, SplineEndHandle, SplineHandle, fallback_direction,
        },
        pair::{Course, closest_pair, curve_pair_gap, is_elliptic_pair},
        system::{Joints, System, scale_of},
    },
    spacing::{FitLayout, fit_controls},
};

const SAMPLES_PER_SPAN: usize = 16;
const POLYGON_DEGREE: usize = 1;
const REFINEMENTS: usize = 32;
pub(super) const TIE: f64 = 1e-9;
const SETTLED_AT_END: f64 = 1e-9;
const ROUNDING_STEP: f64 = 1e-12;
const MULTIPLICITY_SLACK: f64 = 0.25;
const HELD_CONTACT_SINE: f64 = 1e-4;
const HELD_TURN_GAP: f64 = 1e-4;
const LEVEL_END_SAMPLES: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
enum HeldContact {
    Coincidence(ConstraintId),
    FitPoint(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wanted {
    Closest,
    Touching,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HeldCorner {
    corner: PointHandle,
    other: EntityId,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HeldSide {
    ends: (PointHandle, PointHandle),
    line: EntityId,
}

impl System {
    pub(super) fn held_side(
        &self,
        sketch: &Sketch,
        joints: &OnceCell<Joints>,
        constraint: &Constraint,
    ) -> Result<Option<HeldSide>, SketchError> {
        let Constraint::Tangent(a, b) = *constraint else {
            return Ok(None);
        };

        let (spline, line) = match (sketch.role(a), sketch.role(b)) {
            (Some(Role::Spline), Some(Role::Line)) => (a, b),
            (Some(Role::Line), Some(Role::Spline)) => (b, a),
            _ => return Ok(None),
        };
        let Some(handle) = self
            .splines
            .get(&spline)
            .filter(|handle| handle.degree == POLYGON_DEGREE)
        else {
            return Ok(None);
        };

        let joints = joints.get_or_init(|| Joints::of(sketch));

        if joints.spline_end_on(sketch, spline, line).is_some()
            || self.held_contact(sketch, joints, spline, line)?.is_some()
        {
            return Ok(None);
        }

        let Some(corner) = corner_at(handle, self.touching_start(sketch, spline, line)?) else {
            return Ok(None);
        };
        let values = &self.values;
        let held = self.line(sketch, line)?;

        let Some(along) = (held.end.at(values) - held.start.at(values)).try_normalize() else {
            return Ok(None);
        };
        let sine = |(from, to): (PointHandle, PointHandle)| {
            (to.at(values) - from.at(values))
                .try_normalize()
                .map(|direction| along.perp_dot(direction).abs())
        };

        Ok(handle
            .points
            .windows(2)
            .filter_map(|pair| match *pair {
                [from, to] if from == corner || to == corner => Some((from, to)),
                _ => None,
            })
            .filter_map(|side| Some((side, sine(side)?)))
            .min_by(|(_, first), (_, second)| first.total_cmp(second))
            .map(|(ends, _)| HeldSide { ends, line }))
    }

    pub(super) fn side_on_line(
        &self,
        sketch: &Sketch,
        HeldSide {
            ends: (from, to),
            line,
        }: HeldSide,
    ) -> Result<Vec<Form>, SketchError> {
        let line = self.line(sketch, line)?;

        Ok([from, to]
            .into_iter()
            .map(|point| Form::OnLine { point, line })
            .collect())
    }

    pub(super) fn held_corner(
        &self,
        sketch: &Sketch,
        constraint: &Constraint,
        value: Option<f64>,
    ) -> Result<Option<HeldCorner>, SketchError> {
        let Constraint::Distance { from, to, .. } = *constraint else {
            return Ok(None);
        };

        let (spline, other) = match (sketch.role(from), sketch.role(to)) {
            (Some(Role::Spline), Some(Role::Point | Role::Line | Role::Circular)) => (from, to),
            (Some(Role::Point | Role::Line | Role::Circular), Some(Role::Spline)) => (to, from),
            _ => return Ok(None),
        };
        let Some(handle) = self
            .splines
            .get(&spline)
            .filter(|handle| handle.degree == POLYGON_DEGREE)
        else {
            return Ok(None);
        };

        let start = if sketch.role(other) == Some(Role::Point) {
            let point = self.point(other)?;
            let on_it = value.is_none_or(|value| {
                value.abs() <= self.span_context(point, point, value).degenerate_length
            });

            if on_it {
                return Ok(None);
            }
            self.closest_parameter(sketch, spline, point.at(&self.values))?
        } else {
            self.touching_start(sketch, spline, other)?
        };
        Ok(corner_at(handle, start).map(|corner| HeldCorner { corner, other }))
    }

    pub(super) fn corner_distance(
        &self,
        sketch: &Sketch,
        HeldCorner { corner, other }: HeldCorner,
        value: f64,
    ) -> Result<Vec<Form>, SketchError> {
        let values = &self.values;
        let at = corner.at(values);

        match sketch.role(other) {
            Some(Role::Line) => {
                let line = self.line(sketch, other)?;
                let anchor = line.start.at(values);

                let normal = fallback_direction(line.end.at(values) - anchor).perp();
                let (side, value) = self
                    .gap_contact(value)
                    .side_and_value(normal.dot(at - anchor));

                Ok(vec![Form::LineDistance {
                    point: corner,
                    line,
                    side,
                    value,
                }])
            }

            Some(Role::Circular) => {
                let circle = self.circle(sketch, other)?;
                let center = circle.center.at(values);

                let (side, value) = self
                    .gap_contact(value)
                    .side_and_value(at.distance(center) - circle.radius(values));

                Ok(vec![Form::CircleDistance {
                    point: corner,
                    circle,
                    fallback: fallback_direction(at - center),
                    side,
                    value,
                }])
            }

            _ => {
                let point = self.point(other)?;
                Ok(vec![Form::PointDistance {
                    from: point,
                    to: corner,
                    fallback: self.initial_direction(point, corner),
                    value,
                }])
            }
        }
    }

    fn gap_contact(&self, value: f64) -> Contact {
        let size = self.span_context(
            PointHandle::Fixed(Point2::ZERO),
            PointHandle::Fixed(Point2::ZERO),
            value,
        );
        if value.abs() <= size.degenerate_length {
            Contact::Touching
        } else {
            Contact::Apart(value)
        }
    }

    pub(super) fn parameter_start(
        &self,
        sketch: &Sketch,
        joints: &OnceCell<Joints>,
        constraint: &Constraint,
    ) -> Result<Vec<(EntityId, f64)>, SketchError> {
        let role = |entity: EntityId| sketch.role(entity);
        let along = |spline: EntityId, starts: Vec<f64>| -> Vec<(EntityId, f64)> {
            starts.into_iter().map(|start| (spline, start)).collect()
        };
        match *constraint {
            Constraint::Coincident(a, b) | Constraint::Distance { from: a, to: b, .. } => {
                match (role(a), role(b)) {
                    (Some(Role::Point), Some(Role::Spline)) => {
                        Ok(along(b, self.closest_start(sketch, a, b)?))
                    }

                    (Some(Role::Spline), Some(Role::Point)) => {
                        Ok(along(a, self.closest_start(sketch, b, a)?))
                    }

                    (Some(Role::Spline), Some(Role::Line | Role::Circular))
                        if matches!(constraint, Constraint::Distance { .. }) =>
                    {
                        Ok(vec![(a, self.touching_start(sketch, a, b)?)])
                    }

                    (Some(Role::Line | Role::Circular), Some(Role::Spline))
                        if matches!(constraint, Constraint::Distance { .. }) =>
                    {
                        Ok(vec![(b, self.touching_start(sketch, b, a)?)])
                    }

                    _ => Ok(Vec::new()),
                }
            }

            Constraint::Tangent(a, b) => {
                let joints = joints.get_or_init(|| Joints::of(sketch));
                match (role(a), role(b)) {
                    (Some(Role::Spline), Some(Role::Spline)) => {
                        if joints.spline_joint(sketch, a, b).is_some() {
                            return Ok(Vec::new());
                        }

                        let (first, second) = (self.curve(sketch, a)?, self.curve(sketch, b)?);

                        let (one, other) =
                            closest_pair(&Course::Spline(first), &Course::Spline(second));
                        Ok(vec![(a, one), (b, other)])
                    }

                    (Some(Role::Spline), Some(Role::Line | Role::Circular)) => {
                        Ok(along(a, self.tangent_start(sketch, joints, a, b)?))
                    }

                    (Some(Role::Line | Role::Circular), Some(Role::Spline)) => {
                        Ok(along(b, self.tangent_start(sketch, joints, b, a)?))
                    }

                    _ => Ok(Vec::new()),
                }
            }

            _ => Ok(Vec::new()),
        }
    }

    fn closest_start(
        &self,
        sketch: &Sketch,
        point: EntityId,
        spline: EntityId,
    ) -> Result<Vec<f64>, SketchError> {
        let target = self.point(point)?.at(&self.values);
        Ok(vec![self.closest_parameter(sketch, spline, target)?])
    }

    pub(super) fn closest_parameter(
        &self,
        sketch: &Sketch,
        spline: EntityId,
        target: Point2,
    ) -> Result<f64, SketchError> {
        Ok(start_on(
            &self.curve(sketch, spline)?,
            Wanted::Closest,
            |at| at.distance(target),
            |at, tangent, bend| {
                let offset = at - target;
                (offset.dot(tangent), tangent.dot(tangent) + offset.dot(bend))
            },
        ))
    }

    fn tangent_start(
        &self,
        sketch: &Sketch,
        joints: &Joints,
        spline: EntityId,
        other: EntityId,
    ) -> Result<Vec<f64>, SketchError> {
        if joints.spline_end_on(sketch, spline, other).is_some()
            || self.held_contact(sketch, joints, spline, other)?.is_some()
        {
            return Ok(Vec::new());
        }
        Ok(vec![self.touching_start(sketch, spline, other)?])
    }

    fn held_contact(
        &self,
        sketch: &Sketch,
        joints: &Joints,
        spline: EntityId,
        line: EntityId,
    ) -> Result<Option<HeldContact>, SketchError> {
        if sketch.role(line) != Some(Role::Line) {
            return Ok(None);
        }

        let on_line: Vec<EntityId> = joints
            .points_lying_on(sketch, line)
            .into_iter()
            .map(|point| joints.class(point))
            .collect();
        let handle = self.line(sketch, line)?;
        let Some(along) =
            (handle.end.at(&self.values) - handle.start.at(&self.values)).try_normalize()
        else {
            return Ok(None);
        };
        let curve = self.curve(sketch, spline)?;

        let runs_along = |parameter: f64| {
            let [tangent, _] = curve.derivatives(parameter);
            tangent
                .try_normalize()
                .is_some_and(|tangent| along.perp_dot(tangent).abs() <= HELD_CONTACT_SINE)
        };

        for (point, holder) in joints.holders_on(spline) {
            if !on_line.contains(&joints.class(point)) {
                continue;
            }

            let at = self.point(point)?.at(&self.values);

            if runs_along(self.closest_parameter(sketch, spline, at)?) {
                return Ok(Some(HeldContact::Coincidence(holder)));
            }
        }

        let fit_points = match sketch.entity(spline) {
            Some(Entity::Spline {
                points,
                kind: SplineKind::Fit { .. },
            }) => points.as_slice(),
            _ => &[],
        };
        let fit_parameters = self
            .fit_parameters
            .get(&spline)
            .map_or(&[][..], Vec::as_slice);

        let closest_turn_gap = HELD_TURN_GAP
            * scale_of(
                curve
                    .control_points()
                    .iter()
                    .flat_map(|point| [point.x, point.y]),
            );
        let meets_at_its_turn = |parameter: f64| {
            let [tangent, bend] = curve.derivatives(parameter);

            let (slope, curving) = (along.perp_dot(tangent), along.perp_dot(bend));
            slope * slope <= 2.0 * closest_turn_gap * curving.abs()
        };

        Ok(fit_points
            .iter()
            .zip(fit_parameters)
            .find(|(point, parameter)| {
                on_line.contains(&joints.class(**point))
                    && (runs_along(**parameter) || meets_at_its_turn(**parameter))
            })
            .map(|(_, parameter)| HeldContact::FitPoint(*parameter)))
    }

    fn touching_start(
        &self,
        sketch: &Sketch,
        spline: EntityId,
        other: EntityId,
    ) -> Result<f64, SketchError> {
        let curve = self.curve(sketch, spline)?;
        let values = &self.values;

        if sketch.role(other) == Some(Role::Line) {
            let line = self.line(sketch, other)?;
            let anchor = line.start.at(values);

            let normal = fallback_direction(line.end.at(values) - anchor).perp();

            return Ok(start_on(
                &curve,
                Wanted::Touching,
                |at| normal.dot(at - anchor),
                |_, tangent, bend| (normal.dot(tangent), normal.dot(bend)),
            ));
        }

        let circle = self.circle(sketch, other)?;
        let (center, radius) = (circle.center.at(values), circle.radius(values));
        Ok(start_on(
            &curve,
            Wanted::Touching,
            |at| at.distance(center) - radius,
            |at, tangent, bend| {
                let offset = at - center;
                (offset.dot(tangent), tangent.dot(tangent) + offset.dot(bend))
            },
        ))
    }

    pub(super) fn on_spline(
        &self,
        sketch: &Sketch,
        point: EntityId,
        spline: EntityId,
        parameter: usize,
    ) -> Result<Vec<Form>, SketchError> {
        let (point, spline) = (self.point(point)?, self.spline_handle(sketch, spline)?);
        Ok([Vector2::X, Vector2::Y]
            .into_iter()
            .map(|along| Form::OnSpline {
                point,
                spline: Arc::clone(&spline),
                parameter,
                along,
            })
            .collect())
    }

    pub(super) fn spline_distance(
        &self,
        sketch: &Sketch,
        (point, spline): (EntityId, EntityId),
        parameter: usize,
        value: f64,
    ) -> Result<Vec<Form>, SketchError> {
        let handle = self.point(point)?;

        if value.abs() <= self.span_context(handle, handle, value).degenerate_length {
            return self.on_spline(sketch, point, spline, parameter);
        }

        let curve = self.curve(sketch, spline)?;
        let start = self.values.get(parameter).copied().unwrap_or(0.0);

        let offset = handle.at(&self.values) - curve.point_at(start);
        let fallback = start_tangent(&curve, start, fallback_direction(offset.perp()));
        let normal = fallback.perp();

        let side = if normal.dot(offset) < 0.0 { -1.0 } else { 1.0 };
        let spline = self.spline_handle(sketch, spline)?;
        Ok(vec![
            Form::SplineFoot {
                point: handle,
                spline: Arc::clone(&spline),
                parameter,
                fallback,
            },
            Form::SplineDistance {
                point: handle,
                spline,
                parameter,
                fallback,
                side,
                value,
            },
        ])
    }

    pub(super) fn spline_tangent(
        &self,
        sketch: &Sketch,
        joints: &Joints,
        (spline, other): (EntityId, EntityId),
        parameter: Option<usize>,
    ) -> Result<Vec<Form>, SketchError> {
        let is_line = sketch.role(other) == Some(Role::Line);

        if let Some(found) = joints.spline_end_on(sketch, spline, other) {
            let legs = self.end_legs(sketch, spline, found)?;
            let (end, neighbour) = (legs.end, legs.next);

            let leg = LineHandle {
                start: end,
                end: neighbour,
                fallback: self.initial_direction(end, neighbour),
            };

            return Ok(vec![if is_line {
                Form::Parallel(self.line(sketch, other)?, leg)
            } else {
                let circle = self.circle(sketch, other)?;
                Form::Perpendicular(self.radius_line(end, circle.center), leg)
            }]);
        }

        if let Some(contact) = self.held_contact(sketch, joints, spline, other)? {
            let parameter = match contact {
                HeldContact::Coincidence(holder) => {
                    ParameterHandle::Variable(self.parameter_of(holder)?)
                }

                HeldContact::FitPoint(parameter) => ParameterHandle::Fixed(parameter),
            };
            let curve = self.curve(sketch, spline)?;
            let line = self.line(sketch, other)?;

            let start = parameter.at(&self.values);
            let along = self.initial_direction(line.start, line.end);

            return Ok(vec![Form::SplineAlongLine {
                spline: self.spline_handle(sketch, spline)?,
                parameter,
                line,
                fallback: start_tangent(&curve, start, along),
            }]);
        }

        let parameter = parameter.ok_or(SketchError::MissingEntity(spline))?;
        self.spline_contact(sketch, (spline, other), parameter, Contact::Touching)
    }

    pub(super) fn spline_gap(
        &self,
        sketch: &Sketch,
        (spline, other): (EntityId, EntityId),
        parameter: usize,
        value: f64,
    ) -> Result<Vec<Form>, SketchError> {
        self.spline_contact(sketch, (spline, other), parameter, self.gap_contact(value))
    }

    fn spline_contact(
        &self,
        sketch: &Sketch,
        (spline, other): (EntityId, EntityId),
        parameter: usize,
        contact: Contact,
    ) -> Result<Vec<Form>, SketchError> {
        let handle = self.spline_handle(sketch, spline)?;
        let curve = self.curve(sketch, spline)?;
        let values = &self.values;
        let start = values.get(parameter).copied().unwrap_or(0.0);

        let at = curve.point_at(start);

        if sketch.role(other) == Some(Role::Line) {
            let line = self.line(sketch, other)?;
            let along = fallback_direction(line.end.at(values) - line.start.at(values));
            let tangent_fallback = start_tangent(&curve, start, along);
            let normal = along.perp();

            let (side, value) = contact.side_and_value(normal.dot(at - line.start.at(values)));

            return Ok(vec![
                Form::SplineOnLine {
                    spline: Arc::clone(&handle),
                    parameter,
                    line,
                    side,
                    value,
                },
                Form::SplineAlongLine {
                    spline: handle,
                    parameter: ParameterHandle::Variable(parameter),
                    line,
                    fallback: tangent_fallback,
                },
            ]);
        }

        let circle: CircleHandle = self.circle(sketch, other)?;
        let center = circle.center.at(values);
        let radial_fallback = fallback_direction(at - center);
        let tangent_fallback = start_tangent(&curve, start, radial_fallback.perp());

        let (side, value) = contact.side_and_value(at.distance(center) - circle.radius(values));
        Ok(vec![
            Form::SplineOnCircle {
                spline: Arc::clone(&handle),
                parameter,
                circle,
                fallback: radial_fallback,
                side,
                value,
            },
            Form::SplineAcrossRadius {
                spline: handle,
                parameter,
                circle,
                fallbacks: (radial_fallback, tangent_fallback),
            },
        ])
    }

    pub(super) fn parameter_of(&self, constraint: ConstraintId) -> Result<usize, SketchError> {
        self.first_parameter(constraint)
            .ok_or(SketchError::MissingConstraint(constraint))
    }

    pub(super) fn first_parameter(&self, constraint: ConstraintId) -> Option<usize> {
        self.parameters.get(&constraint)?.first().copied()
    }

    pub(super) fn parameter_pair(
        &self,
        constraint: ConstraintId,
    ) -> Result<(usize, usize), SketchError> {
        match self.parameters.get(&constraint).map(Vec::as_slice) {
            Some(&[first, second]) => Ok((first, second)),
            _ => Err(SketchError::MissingConstraint(constraint)),
        }
    }

    pub(super) fn spline_handle(
        &self,
        _sketch: &Sketch,
        spline: EntityId,
    ) -> Result<Arc<SplineHandle>, SketchError> {
        self.splines
            .get(&spline)
            .cloned()
            .ok_or(SketchError::MissingEntity(spline))
    }

    pub(super) fn curve(&self, sketch: &Sketch, spline: EntityId) -> Result<BSpline, SketchError> {
        let handle = self.spline_handle(sketch, spline)?;
        let points = handle
            .points
            .iter()
            .map(|point| point.at(&self.values))
            .collect();
        Ok(BSpline::from_parts(
            points,
            handle.degree,
            handle.knots.clone(),
            handle.weights.clone(),
        ))
    }

    pub(super) fn add_splines(&mut self, sketch: &Sketch) -> Result<(), SketchError> {
        for (id, entity) in sketch.entities() {
            let Entity::Spline { points, kind } = entity else {
                continue;
            };

            if !kind.knots_stay_apart(points.len()) {
                return Err(SketchError::CollapsingKnotSpans);
            }

            let handles = points
                .iter()
                .map(|point| self.point(*point))
                .collect::<Result<Vec<_>, _>>()?;

            let handle = match kind {
                SplineKind::Control { closed: false } => clamped_handle(handles),

                SplineKind::Control { closed: true } => {
                    periodic_handle(&handles, MAX_SPLINE_DEGREE, periodic_knots(handles.len()).1)
                }

                SplineKind::Conic { rho } => {
                    let driven = self.rhos.get(&id).copied().unwrap_or(*rho);
                    let weight = conic_weight(driven).ok_or(SketchError::InvalidRho)?;
                    SplineHandle {
                        points: handles,
                        degree: CONIC_DEGREE,
                        knots: CONIC_KNOTS.to_vec(),
                        weights: Some(vec![1.0, weight, 1.0]),
                        periodic: false,
                    }
                }

                SplineKind::Fit { closed, spacing } if !sketch.spline_handles(id).is_empty() => {
                    self.handled_fit(sketch, id, &handles, (*closed, *spacing))
                        .unwrap_or_else(|| self.fit_handle(id, &handles, *closed, *spacing))
                }

                SplineKind::Fit { closed, spacing } => {
                    self.fit_handle(id, &handles, *closed, *spacing)
                }

                SplineKind::Piece { lead, trail } => piece_handle(handles, *lead, *trail),
                SplineKind::Knotted {
                    spans,
                    closed: false,
                } => knotted_handle(handles, spans),
                SplineKind::Graded {
                    degree,
                    spans,
                    closed: false,
                } => graded_handle(handles, *degree, spans),
                SplineKind::Knotted {
                    spans,
                    closed: true,
                } => looped_handle(&handles, MAX_SPLINE_DEGREE, spans),
                SplineKind::Graded {
                    degree,
                    spans,
                    closed: true,
                } => looped_handle(&handles, *degree, spans),
            };

            self.splines
                .insert(id, Arc::new(handle_without_sides_of_no_length(handle)));
        }
        Ok(())
    }

    fn fit_handle(
        &mut self,
        id: EntityId,
        fits: &[PointHandle],
        closed: bool,
        spacing: FitSpacing,
    ) -> SplineHandle {
        let positions: Vec<Point2> = fits.iter().map(|fit| fit.at(&self.values)).collect();
        let layout = if !closed && fits.len() <= 2 {
            None
        } else {
            FitLayout::of(&positions, closed, spacing)
                .map(|layout| (layout, spacing))
                .or_else(|| {
                    FitLayout::of(&positions, closed, FitSpacing::Even)
                        .map(|layout| (layout, FitSpacing::Even))
                })
        };
        let Some((layout, spacing)) = layout else {
            return clamped_handle(fits.to_vec());
        };

        let starts =
            fit_controls(&positions, closed, spacing, &layout).unwrap_or_else(|| positions.clone());
        let hidden_range = if closed {
            0..fits.len()
        } else {
            1..fits.len() - 1
        };
        let mut hidden = Vec::with_capacity(hidden_range.len());
        let mut controls = fits.to_vec();

        for index in hidden_range {
            let variable = self.values.len();
            let start = starts.get(index).copied().unwrap_or(Point2::ZERO);

            self.values.extend([start.x, start.y]);
            hidden.push(variable);

            if let Some(slot) = controls.get_mut(index) {
                *slot = PointHandle::Variable(variable);
            }
        }

        self.hidden.insert(id, hidden);
        self.fit_parameters.insert(id, layout.parameters.clone());

        let handle = if closed {
            periodic_handle(&controls, MAX_SPLINE_DEGREE, layout.knots)
        } else {
            SplineHandle {
                points: controls,
                degree: layout.degree,
                knots: layout.knots,
                weights: None,
                periodic: false,
            }
        };

        for (index, (fit, parameter)) in fits.iter().zip(&layout.parameters).enumerate() {
            if !closed && (index == 0 || index + 1 == fits.len()) {
                continue;
            }

            let [(first, weights), _, _] = handle.basis(*parameter);

            let terms: Arc<[(PointHandle, f64)]> = weights
                .iter()
                .zip(handle.points.iter().skip(first))
                .filter(|(weight, _)| **weight != 0.0)
                .map(|(weight, point)| (*point, *weight))
                .collect();

            for along in [Vector2::X, Vector2::Y] {
                let form = Form::Through {
                    point: *fit,
                    terms: Arc::clone(&terms),
                    along,
                };

                self.equations.push(Equation { owner: None, form });
            }
        }
        handle
    }
}

impl System {
    fn handled_fit(
        &mut self,
        sketch: &Sketch,
        id: EntityId,
        fits: &[PointHandle],
        (closed, spacing): (bool, FitSpacing),
    ) -> Option<SplineHandle> {
        let handles = sketch.spline_handles(id);
        let positions: Vec<Point2> = fits.iter().map(|fit| fit.at(&self.values)).collect();
        let anchored = handles
            .iter()
            .map(|handle| {
                let anchor = self.point(handle.anchor).ok()?;
                let end = self.point(handle.end).ok()?;
                Some((*handle, anchor, end))
            })
            .collect::<Option<Vec<_>>>()?;
        let reaches: Vec<(usize, Vector2)> = anchored
            .iter()
            .map(|(handle, anchor, end)| {
                (handle.index, end.at(&self.values) - anchor.at(&self.values))
            })
            .collect();
        let handled: Vec<usize> = handles.iter().map(|handle| handle.index).collect();

        let layout = HandledLayout::of(&positions, closed, spacing, &handled)?;
        let starts = layout.controls(&positions, &reaches)?;
        let last = starts.len().checked_sub(1)?;
        let mut hidden = Vec::with_capacity(starts.len());
        let mut controls = Vec::with_capacity(starts.len());

        for (index, start) in starts.iter().enumerate() {
            let fixed_end = match index {
                _ if closed => None,
                0 => fits.first(),
                _ if index == last => fits.last(),
                _ => None,
            };

            if let Some(end) = fixed_end {
                controls.push(*end);
                continue;
            }

            let variable = self.values.len();

            self.values.extend([start.x, start.y]);
            hidden.push(variable);
            controls.push(PointHandle::Variable(variable));
        }

        self.hidden.insert(id, hidden);
        self.fit_parameters.insert(id, layout.parameters.clone());

        let handle = SplineHandle {
            points: layout.wrapped(&controls)?,
            degree: layout.degree,
            knots: layout.knots.clone(),
            weights: None,
            periodic: closed,
        };
        let terms_of = |row: Row| -> Option<Vec<(PointHandle, f64)>> {
            let (first, weights) = layout.row_weights(row)?;
            Some(
                weights
                    .iter()
                    .zip(handle.points.iter().skip(first))
                    .filter(|(weight, _)| **weight != 0.0)
                    .map(|(weight, point)| (*point, *weight))
                    .collect(),
            )
        };

        for row in &layout.rows {
            match *row {
                Row::Point(index) if !closed && (index == 0 || index + 1 == fits.len()) => {}

                Row::Point(index) => {
                    let fit = *fits.get(index)?;
                    let terms: Arc<[(PointHandle, f64)]> = terms_of(*row)?.into();

                    for along in [Vector2::X, Vector2::Y] {
                        let form = Form::Through {
                            point: fit,
                            terms: Arc::clone(&terms),
                            along,
                        };

                        self.equations.push(Equation { owner: None, form });
                    }
                }

                Row::Slope(index) => {
                    let Some((handle, anchor, end)) =
                        anchored.iter().find(|(handle, ..)| handle.index == index)
                    else {
                        continue;
                    };
                    let mut terms = terms_of(*row)?;

                    terms.push((*anchor, 1.0));

                    let terms: Arc<[(PointHandle, f64)]> = terms.into();
                    let forms = [Vector2::X, Vector2::Y]
                        .map(|along| Form::Through {
                            point: *end,
                            terms: Arc::clone(&terms),
                            along,
                        })
                        .to_vec();

                    self.handle_forms.insert(handle.constraint, forms);
                }
            }
        }
        Some(handle)
    }
}

fn start_tangent(curve: &BSpline, start: f64, default: Vector2) -> Vector2 {
    let coordinates = curve
        .control_points()
        .iter()
        .flat_map(|point| [point.x, point.y]);
    let shortest = Context::at_scale(scale_of(coordinates)).degenerate_length;
    let [tangent, bend] = curve.derivatives(start);
    [tangent, bend]
        .into_iter()
        .find(|vector| vector.length() > shortest && vector.is_finite())
        .map_or(default, Vector2::normalize)
}

fn handle_without_sides_of_no_length(handle: SplineHandle) -> SplineHandle {
    if handle.degree != POLYGON_DEGREE || handle.periodic || handle.weights.is_some() {
        return handle;
    }

    match corners_apart(&handle.points, &handle.knots) {
        Some((points, knots)) => SplineHandle {
            points,
            knots,
            ..handle
        },
        None => handle,
    }
}

fn curve_without_sides_of_no_length(curve: BSpline) -> BSpline {
    if curve.degree() != POLYGON_DEGREE || curve.weights().is_some() {
        return curve;
    }

    match corners_apart(curve.control_points(), curve.knots()) {
        Some((points, knots)) => BSpline::from_parts(points, POLYGON_DEGREE, knots, None),
        None => curve,
    }
}

fn corners_apart<T: Copy + PartialEq>(points: &[T], knots: &[f64]) -> Option<(Vec<T>, Vec<f64>)> {
    let (&[first, second, ..], &[.., before_last, last]) = (knots, knots) else {
        return None;
    };

    if knots.len() != points.len() + 2 || first != second || before_last != last {
        return None;
    }

    let last_corner = points.len().saturating_sub(1);
    let mut corners: Vec<(T, f64)> = Vec::with_capacity(points.len());

    for (index, (point, knot)) in points.iter().zip(knots.iter().skip(1)).enumerate() {
        match corners.last_mut() {
            Some((previous, kept)) if previous == point => {
                if index == last_corner {
                    *kept = *knot;
                }
            }

            _ => corners.push((*point, *knot)),
        }
    }

    if corners.len() < 2 || corners.len() == points.len() {
        return None;
    }

    let knots = std::iter::once(first)
        .chain(corners.iter().map(|(_, knot)| *knot))
        .chain(std::iter::once(last))
        .collect();
    Some((corners.into_iter().map(|(point, _)| point).collect(), knots))
}

fn clamped_handle(points: Vec<PointHandle>) -> SplineHandle {
    let (degree, knots) = clamped_knots(points.len());
    SplineHandle {
        points,
        degree,
        knots,
        weights: None,
        periodic: false,
    }
}

fn piece_handle(points: Vec<PointHandle>, lead: f64, trail: f64) -> SplineHandle {
    let Some((degree, knots)) = piece_knots(points.len(), lead, trail) else {
        return clamped_handle(points);
    };
    SplineHandle {
        points,
        degree,
        knots,
        weights: None,
        periodic: false,
    }
}

fn knotted_handle(points: Vec<PointHandle>, spans: &[f64]) -> SplineHandle {
    let Some((degree, knots)) = span_knots(spans) else {
        return clamped_handle(points);
    };
    SplineHandle {
        points,
        degree,
        knots,
        weights: None,
        periodic: false,
    }
}

fn graded_handle(points: Vec<PointHandle>, degree: usize, spans: &[f64]) -> SplineHandle {
    let Some(knots) = graded_knots(degree, spans) else {
        return clamped_handle(points);
    };
    SplineHandle {
        points,
        degree,
        knots,
        weights: None,
        periodic: false,
    }
}

fn looped_handle(points: &[PointHandle], degree: usize, spans: &[f64]) -> SplineHandle {
    match looped_knots(degree, spans) {
        Some(knots) => periodic_handle(points, degree, knots),
        None => clamped_handle(points.to_vec()),
    }
}

fn periodic_handle(points: &[PointHandle], degree: usize, knots: Vec<f64>) -> SplineHandle {
    let count = points.len();
    SplineHandle {
        points: (0..count + degree)
            .filter_map(|index| points.get(index % count.max(1)).copied())
            .collect(),
        degree,
        knots,
        weights: None,
        periodic: true,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Contact {
    Touching,
    Apart(f64),
}

impl Contact {
    fn side_and_value(self, drawn: f64) -> (f64, f64) {
        match self {
            Self::Touching => (1.0, 0.0),
            Self::Apart(value) if drawn < 0.0 => (-1.0, value),
            Self::Apart(value) => (1.0, value),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SplineEnd {
    pub end: EntityId,
    pub from_start: bool,
}

struct EndLegs {
    end: PointHandle,
    next: PointHandle,
    after: Option<PointHandle>,
    factor: f64,
}

fn spline_ends(sketch: &Sketch, spline: EntityId) -> Vec<SplineEnd> {
    let Some((first, last)) = sketch.entity(spline).and_then(Entity::spline_ends) else {
        return Vec::new();
    };
    vec![
        SplineEnd {
            end: first,
            from_start: true,
        },
        SplineEnd {
            end: last,
            from_start: false,
        },
    ]
}

pub(super) fn end_factor(degree: usize, knots: &[f64], from_start: bool) -> f64 {
    if degree < 2 {
        return 0.0;
    }

    let last = knots.len().saturating_sub(1);
    let knot = |index: usize| {
        if from_start {
            knots.get(index).copied().unwrap_or(f64::NAN)
        } else {
            last.checked_sub(index)
                .and_then(|mirrored| knots.get(mirrored))
                .map_or(f64::NAN, |knot| 1.0 - knot)
        }
    };
    let order = degree as f64;

    let first = order / (knot(degree + 1) - knot(1));
    let second = order / (knot(degree + 2) - knot(2));
    let bend = (order - 1.0) / (knot(degree + 1) - knot(2));
    second * bend / (first * first)
}

pub(crate) fn joined_at_end(sketch: &Sketch, a: EntityId, b: EntityId) -> bool {
    let joints = Joints::of(sketch);
    match (sketch.role(a), sketch.role(b)) {
        (Some(Role::Spline), Some(Role::Spline)) => joints.spline_joint(sketch, a, b).is_some(),
        (Some(Role::Spline), Some(_)) => joints.spline_end_on(sketch, a, b).is_some(),
        (Some(_), Some(Role::Spline)) => joints.spline_end_on(sketch, b, a).is_some(),
        _ => false,
    }
}

pub(crate) fn joined_ends(
    sketch: &Sketch,
    spline: EntityId,
    other: EntityId,
) -> Option<(EntityId, Option<EntityId>)> {
    let joints = Joints::of(sketch);
    match sketch.role(other)? {
        Role::Spline => joints
            .spline_joint(sketch, spline, other)
            .map(|(own, theirs)| (own.end, Some(theirs.end))),
        Role::Line | Role::Circular => joints
            .spline_end_on(sketch, spline, other)
            .map(|end| (end.end, None)),
        Role::Point | Role::Elliptic => None,
    }
}

pub(crate) fn not_joined(
    sketch: &Sketch,
    constraint: &Constraint,
    a: EntityId,
    b: EntityId,
) -> SketchError {
    SketchError::NotJoined {
        constraint: constraint.kind_name(),
        first: sketch.entity_label(a),
        second: sketch.entity_label(b),
    }
}

pub(crate) fn straight_spline(sketch: &Sketch, spline: EntityId) -> SketchError {
    SketchError::WrongKind {
        entity: spline,
        found: sketch.entity_label(spline),
        needed: "a spline of three or more control points",
    }
}

impl Joints {
    pub(super) fn spline_end_on(
        &self,
        sketch: &Sketch,
        spline: EntityId,
        other: EntityId,
    ) -> Option<SplineEnd> {
        let on_other: Vec<EntityId> = self
            .points_on(sketch, other)
            .into_iter()
            .map(|point| self.class(point))
            .collect();
        spline_ends(sketch, spline)
            .into_iter()
            .find(|end| on_other.contains(&self.class(end.end)))
    }

    pub(super) fn spline_joint(
        &self,
        sketch: &Sketch,
        first: EntityId,
        second: EntityId,
    ) -> Option<(SplineEnd, SplineEnd)> {
        let seconds = spline_ends(sketch, second);
        spline_ends(sketch, first).into_iter().find_map(|end| {
            seconds
                .iter()
                .find(|other| self.class(other.end) == self.class(end.end))
                .map(|other| (end, *other))
        })
    }
}

impl System {
    fn end_legs(
        &self,
        sketch: &Sketch,
        spline: EntityId,
        end: SplineEnd,
    ) -> Result<EndLegs, SketchError> {
        let handle = self.spline_handle(sketch, spline)?;
        let count = handle.points.len();

        let at = |step: usize| {
            let index = if end.from_start {
                Some(step)
            } else {
                count.checked_sub(step + 1)
            };
            index.and_then(|index| Some((*handle.points.get(index)?, index)))
        };
        let missing = || SketchError::MissingEntity(spline);

        let (own, own_index) = at(0).ok_or_else(missing)?;
        let (next, next_index) = at(1).ok_or_else(missing)?;
        let after = at(2);
        let weight = |index: usize| {
            handle
                .weights
                .as_ref()
                .and_then(|weights| weights.get(index))
                .copied()
                .unwrap_or(1.0)
        };

        let factor = after.map_or(0.0, |(_, after_index)| {
            end_factor(handle.degree, &handle.knots, end.from_start)
                * weight(own_index)
                * weight(after_index)
                / weight(next_index).powi(2)
        });
        Ok(EndLegs {
            end: own,
            next,
            after: after.map(|(point, _)| point),
            factor,
        })
    }

    pub(super) fn leg(
        &self,
        sketch: &Sketch,
        spline: EntityId,
        end: SplineEnd,
    ) -> Result<LineHandle, SketchError> {
        let legs = self.end_legs(sketch, spline, end)?;
        Ok(LineHandle {
            start: legs.end,
            end: legs.next,
            fallback: self.initial_direction(legs.end, legs.next),
        })
    }

    fn end_handle(
        &self,
        sketch: &Sketch,
        spline: EntityId,
        end: SplineEnd,
    ) -> Result<SplineEndHandle, SketchError> {
        let legs = self.end_legs(sketch, spline, end)?;
        let after = legs.after.ok_or_else(|| straight_spline(sketch, spline))?;
        Ok(SplineEndHandle {
            end: legs.end,
            next: legs.next,
            after,
            factor: legs.factor,
        })
    }

    pub(super) fn spline_pair_tangent(
        &self,
        sketch: &Sketch,
        joints: &Joints,
        id: ConstraintId,
        (a, b): (EntityId, EntityId),
    ) -> Result<Vec<Form>, SketchError> {
        if let Some((first, second)) = joints.spline_joint(sketch, a, b) {
            return Ok(vec![Form::Parallel(
                self.leg(sketch, a, first)?,
                self.leg(sketch, b, second)?,
            )]);
        }
        self.curves_touch(sketch, (a, b), self.parameter_pair(id)?)
    }

    pub(super) fn spline_length(
        &self,
        sketch: &Sketch,
        entity: EntityId,
    ) -> Result<LengthOf, SketchError> {
        match sketch.role(entity) {
            Some(Role::Spline) => Ok(LengthOf::Spline(self.spline_handle(sketch, entity)?)),
            _ => Ok(LengthOf::Line(self.line(sketch, entity)?)),
        }
    }

    pub(super) fn spline_curvature(
        &self,
        sketch: &Sketch,
        joints: &Joints,
        constraint: &Constraint,
        (spline, other): (EntityId, EntityId),
    ) -> Result<Vec<Form>, SketchError> {
        let end = joints
            .spline_end_on(sketch, spline, other)
            .ok_or_else(|| not_joined(sketch, constraint, spline, other))?;
        let handle = self.end_handle(sketch, spline, end)?;

        if sketch.role(other) == Some(Role::Line) {
            return Ok(vec![Form::Parallel(
                LineHandle {
                    start: handle.end,
                    end: handle.next,
                    fallback: self.initial_direction(handle.end, handle.next),
                },
                LineHandle {
                    start: handle.next,
                    end: handle.after,
                    fallback: self.initial_direction(handle.next, handle.after),
                },
            )]);
        }

        let circle = self.circle(sketch, other)?;
        let at = handle.end.at(&self.values);
        let leg = handle.next.at(&self.values) - at;

        let side = if leg.perp_dot(circle.center.at(&self.values) - at) < 0.0 {
            -1.0
        } else {
            1.0
        };
        Ok(vec![Form::EndCurvature {
            end: handle,
            circle,
            side,
        }])
    }

    pub(super) fn spline_pair_curvature(
        &self,
        sketch: &Sketch,
        joints: &Joints,
        constraint: &Constraint,
        (a, b): (EntityId, EntityId),
    ) -> Result<Vec<Form>, SketchError> {
        let (first, second) = joints
            .spline_joint(sketch, a, b)
            .ok_or_else(|| not_joined(sketch, constraint, a, b))?;
        Ok(vec![Form::MatchedCurvature(
            self.end_handle(sketch, a, first)?,
            self.end_handle(sketch, b, second)?,
        )])
    }
}

fn start_on(
    curve: &BSpline,
    wanted: Wanted,
    signed: impl Fn(Point2) -> f64,
    slope: impl Fn(Point2, Vector2, Vector2) -> (f64, f64),
) -> f64 {
    let spans = curve
        .control_points()
        .len()
        .saturating_sub(curve.degree())
        .max(1);
    let count = spans * SAMPLES_PER_SPAN;
    let corners = corners_of(curve);

    let mut parameters: Vec<f64> = (0..=count)
        .map(|index| index as f64 / count as f64)
        .chain(corners.iter().copied())
        .collect();

    parameters.sort_by(f64::total_cmp);
    parameters.dedup();

    let samples: Vec<(f64, f64)> = parameters
        .into_iter()
        .map(|parameter| (parameter, signed(curve.point_at(parameter))))
        .collect();
    let size = polygon_size(curve);

    let candidates: Vec<Candidate> = samples
        .iter()
        .enumerate()
        .filter_map(|(index, (parameter, at))| {
            let before = index
                .checked_sub(1)
                .and_then(|previous| samples.get(previous));
            let after = samples.get(index + 1);
            let slack = if corners.contains(parameter) {
                TIE * size
            } else {
                0.0
            };

            let kind = extremum(
                before.map(|sample| sample.1),
                *at,
                after.map(|sample| sample.1),
                slack,
            )?;
            let bracket = Bracket {
                low: before.map_or(*parameter, |sample| sample.0),
                high: after.map_or(*parameter, |sample| sample.0),
                kind,
                turns_within: (false, false),
            };
            Some((*parameter, bracket, level_end(&samples, index, TIE * size)))
        })
        .flat_map(|(parameter, bracket, level)| {
            let refined = refine(curve, parameter, bracket, &slope);
            [(parameter, level)]
                .into_iter()
                .chain(refined.1.then_some(refined))
        })
        .map(|(parameter, stationary)| {
            let [tangent, _] = curve.derivatives(parameter);
            let corner = corners.contains(&parameter);
            let speed = tangent.length();

            Candidate {
                parameter,
                stationary: stationary || corner,
                distance: signed(curve.point_at(parameter)).abs(),
                speed,
                turning: speed > TIE * size,
                corner,
            }
        })
        .collect();
    let touching = wanted == Wanted::Touching && candidates.iter().any(|found| found.stationary);

    let eligible: Vec<Candidate> = candidates
        .into_iter()
        .filter(|found| !touching || found.stationary)
        .collect();
    let closest = eligible
        .iter()
        .map(|found| found.distance)
        .fold(f64::INFINITY, f64::min);
    eligible
        .into_iter()
        .filter(|found| found.distance <= closest + TIE * size)
        .min_by(|a, b| {
            b.turning
                .cmp(&a.turning)
                .then(b.corner.cmp(&a.corner))
                .then(if touching {
                    b.speed.total_cmp(&a.speed)
                } else {
                    Ordering::Equal
                })
                .then(a.distance.total_cmp(&b.distance))
        })
        .map_or(0.0, |found| found.parameter)
}

fn level_end(samples: &[(f64, f64)], index: usize, slack: f64) -> bool {
    let inward: Vec<f64> = if index == 0 {
        samples
            .iter()
            .skip(1)
            .take(LEVEL_END_SAMPLES)
            .map(|sample| sample.1)
            .collect()
    } else if index + 1 == samples.len() {
        samples
            .iter()
            .rev()
            .skip(1)
            .take(LEVEL_END_SAMPLES)
            .map(|sample| sample.1)
            .collect()
    } else {
        return false;
    };
    let Some((_, at)) = samples.get(index) else {
        return false;
    };
    inward.len() == LEVEL_END_SAMPLES && inward.iter().all(|there| (there - at).abs() <= slack)
}

struct Candidate {
    parameter: f64,
    stationary: bool,
    distance: f64,
    speed: f64,
    turning: bool,
    corner: bool,
}

fn corners_of(curve: &BSpline) -> Vec<f64> {
    if curve.degree() != POLYGON_DEGREE {
        return Vec::new();
    }

    let mut corners: Vec<f64> = curve
        .knots()
        .iter()
        .copied()
        .filter(|knot| (0.0..=1.0).contains(knot))
        .collect();

    corners.dedup();
    corners
}

fn corner_at(handle: &SplineHandle, parameter: f64) -> Option<PointHandle> {
    let index = handle
        .knots
        .iter()
        .skip(1)
        .position(|knot| *knot == parameter)?;
    handle.points.get(index).copied()
}

fn polygon_size(curve: &BSpline) -> f64 {
    let points = curve.control_points();
    let low = points.iter().copied().reduce(Point2::min);
    let high = points.iter().copied().reduce(Point2::max);
    low.zip(high).map_or(0.0, |(low, high)| low.distance(high))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Extremum {
    Lowest,
    Highest,
    Level,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bracket {
    low: f64,
    high: f64,
    kind: Extremum,
    turns_within: (bool, bool),
}

impl Bracket {
    fn towards(&self) -> Option<f64> {
        match self.kind {
            Extremum::Lowest => Some(1.0),
            Extremum::Highest => Some(-1.0),
            Extremum::Level => None,
        }
    }

    fn narrow(&mut self, parameter: f64, value: f64) {
        let Some(towards) = self.towards() else {
            return;
        };

        if towards * value < 0.0 && parameter >= self.low {
            self.low = parameter;
            self.turns_within.0 = true;
        } else if towards * value > 0.0 && parameter <= self.high {
            self.high = parameter;
            self.turns_within.1 = true;
        }
    }

    fn closed_on_a_turn(&self) -> bool {
        self.turns_within == (true, true) && self.high - self.low <= ROUNDING_STEP
    }

    fn admits(&self, parameter: f64, next: f64, derivative: f64) -> bool {
        let inside = (self.low..=self.high).contains(&next);
        let rounding = (next - parameter).abs() <= ROUNDING_STEP;

        self.towards()
            .is_none_or(|towards| towards * derivative > 0.0 && (inside || rounding))
    }

    fn middle(&self) -> f64 {
        0.5 * (self.low + self.high)
    }
}

fn extremum(before: Option<f64>, at: f64, after: Option<f64>, slack: f64) -> Option<Extremum> {
    let above = |value: f64| at >= value - slack;
    let below = |value: f64| at <= value + slack;

    let highest = before.is_none_or(above) && after.is_none_or(above);
    let lowest = before.is_none_or(below) && after.is_none_or(below);
    match (lowest, highest) {
        (true, true) => Some(Extremum::Level),
        (true, false) => Some(Extremum::Lowest),
        (false, true) => Some(Extremum::Highest),
        (false, false) => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Multiplicity {
    last_step: Option<f64>,
    order: Option<f64>,
}

impl Multiplicity {
    fn scaled(&mut self, step: f64) -> f64 {
        let last = self.last_step.replace(step);

        match (self.order, last) {
            (Some(_), Some(last)) if !(0.0..1.0).contains(&(step / last)) => {
                self.order = None;
                step
            }

            (Some(order), _) => order * step,

            (None, Some(last)) => {
                self.order = root_order(step / last);
                step * self.order.unwrap_or(1.0)
            }

            (None, None) => step,
        }
    }
}

fn root_order(ratio: f64) -> Option<f64> {
    if !(ratio > 0.0 && ratio < 1.0) {
        return None;
    }

    let estimate = 1.0 / (1.0 - ratio);
    let order = estimate.round();

    (order > 1.0 && (estimate - order).abs() <= MULTIPLICITY_SLACK).then_some(order)
}

fn refine(
    curve: &BSpline,
    start: f64,
    mut bracket: Bracket,
    slope: impl Fn(Point2, Vector2, Vector2) -> (f64, f64),
) -> (f64, bool) {
    let mut parameter = start;
    let mut last_move = f64::INFINITY;
    let mut multiplicity = Multiplicity::default();

    for _ in 0..REFINEMENTS {
        let [tangent, bend] = curve.derivatives(parameter);

        let (value, derivative) = slope(curve.point_at(parameter), tangent, bend);

        let step = value / derivative;

        if !step.is_finite() {
            break;
        }

        bracket.narrow(parameter, value);

        if bracket.closed_on_a_turn() {
            return (bracket.middle(), true);
        }

        let newton = (parameter - multiplicity.scaled(step)).clamp(0.0, 1.0);
        let admitted = bracket.admits(parameter, newton, derivative);

        if !admitted {
            multiplicity = Multiplicity::default();
        }

        let next = if admitted { newton } else { bracket.middle() };
        let moved = (next - parameter).abs();

        parameter = next;

        let cycling_in_rounding = moved <= ROUNDING_STEP && moved >= last_move;

        if admitted && (moved <= f64::EPSILON || cycling_in_rounding) {
            let inside = parameter > 0.0 && parameter < 1.0;

            return (parameter, inside || step.abs() <= SETTLED_AT_END);
        }

        last_move = moved;
    }
    (parameter, false)
}

pub(crate) fn spline_gap(
    sketch: &Sketch,
    spline: EntityId,
    other: EntityId,
) -> Option<(Point2, Point2)> {
    if is_elliptic_pair(sketch, spline, other) {
        return curve_pair_gap(sketch, spline, other);
    }

    let curve = curve_without_sides_of_no_length(sketch.spline(spline)?);
    let slope_from = |center: Point2| {
        move |at: Point2, tangent: Vector2, bend: Vector2| {
            let offset = at - center;
            (offset.dot(tangent), tangent.dot(tangent) + offset.dot(bend))
        }
    };

    if let Some(direction) = sketch.line_direction(other) {
        let normal = direction.try_normalize()?.perp();
        let anchor = sketch
            .line_endpoints(other)
            .map_or(Point2::ZERO, |(start, _)| start);

        let parameter = start_on(
            &curve,
            Wanted::Touching,
            |at| normal.dot(at - anchor),
            |_, tangent, bend| (normal.dot(tangent), normal.dot(bend)),
        );
        let at = curve.point_at(parameter);

        return Some((at, at - normal * normal.dot(at - anchor)));
    }

    let (center, radius) = sketch.circle(other)?;

    let parameter = start_on(
        &curve,
        Wanted::Touching,
        |at| at.distance(center) - radius,
        slope_from(center),
    );
    let at = curve.point_at(parameter);
    let outward = (at - center).try_normalize().unwrap_or(Vector2::X);
    Some((at, center + outward * radius))
}
