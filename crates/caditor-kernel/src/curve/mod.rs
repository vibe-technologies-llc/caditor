mod conic;
mod intersection;
mod line;
#[cfg(test)]
mod tests;

use std::f64::consts::TAU;

use caditor_geometry::{Aabb, Plane, Point3, RigidTransform, Similarity, Vector3};

pub(crate) use self::conic::conic_seeds;
pub use self::{
    conic::{Circle, Ellipse},
    intersection::{IntersectionCurve, IntersectionNode},
    line::Line,
};
use crate::{
    bspline::BSpline,
    error::GeometryError,
    interrupt::Interrupted,
    interval::{Domain, Interval},
    mapping::Affine,
    parametric::{self, Parametric},
    shared::SharedBuffer,
    tally,
    tolerance::SamplingTolerance,
};

const MAX_CIRCLE_SEGMENTS: usize = 1 << 16;
const MAX_TIGHT_SPANS: usize = 4;

pub type BSplineCurve = BSpline<Point3>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveDerivatives {
    pub point: Point3,
    pub first: Vector3,
    pub second: Vector3,
}

impl CurveDerivatives {
    pub fn curvature(&self) -> Option<Vector3> {
        let speed_squared = self.first.length_squared();

        if speed_squared <= 0.0 {
            return None;
        }

        let along = self.second.dot(self.first) / speed_squared;
        let curvature = (self.second - self.first * along) / speed_squared;
        curvature.is_finite().then_some(curvature)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveSample {
    pub parameter: f64,
    pub point: Point3,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Curve {
    Line(Line),
    Circle(Circle),
    Ellipse(Ellipse),
    BSpline(BSplineCurve),
    Intersection(IntersectionCurve),
}

impl Curve {
    pub fn shared_buffers(&self, found: &mut dyn FnMut(SharedBuffer)) {
        match self {
            Self::Line(_) | Self::Circle(_) | Self::Ellipse(_) => {}
            Self::BSpline(spline) => spline.shared_buffers(found),
            Self::Intersection(curve) => curve.shared_buffers(found),
        }
    }

    pub fn evaluate(&self, parameter: f64) -> CurveDerivatives {
        let [point, first, second] = Parametric::evaluate(self, parameter);
        CurveDerivatives {
            point,
            first,
            second,
        }
    }

    pub fn point(&self, parameter: f64) -> Point3 {
        self.evaluate(parameter).point
    }

    pub fn curvature(&self, parameter: f64) -> Option<Vector3> {
        self.evaluate(parameter).curvature()
    }

    pub fn period(&self) -> Option<f64> {
        match self {
            Self::Circle(_) | Self::Ellipse(_) => Some(TAU),
            Self::Line(_) | Self::BSpline(_) => None,
            Self::Intersection(curve) => curve.period(),
        }
    }

    pub fn domain(&self) -> Domain {
        match self {
            Self::Line(_) => Domain::UNBOUNDED,
            Self::Circle(_) | Self::Ellipse(_) => Domain::from(Interval::FULL_TURN),
            Self::BSpline(spline) => Domain::from(spline.domain()),
            Self::Intersection(curve) => Domain::from(curve.domain()),
        }
    }

    pub fn closest_parameter(&self, point: Point3, range: Interval) -> f64 {
        match self {
            Self::Line(line) => range.clamp(line.parameter_of(point)),
            Self::Circle(circle) => circle.closest_parameter(point, range),

            Self::Ellipse(_) | Self::BSpline(_) | Self::Intersection(_) => {
                parametric::closest_parameter(self, point, range)
            }
        }
    }

    pub fn bounding_box(&self, range: Interval) -> Aabb {
        tally::add_boxed_curve();
        match self {
            Self::Line(line) => {
                Aabb::from_point(line.point(range.start())).including(line.point(range.end()))
            }

            Self::Circle(circle) => circle.bounds(range),
            Self::Ellipse(ellipse) => ellipse.bounds(range),

            Self::BSpline(spline) => {
                Aabb::from_points(spline.control_points_over(range).iter().copied())
                    .unwrap_or_else(|| Aabb::from_point(spline.point(range.start())))
            }

            Self::Intersection(curve) => curve.bounds(range),
        }
    }

    pub(crate) fn piece_bounds(&self, range: Interval) -> Aabb {
        let coarse = self.bounding_box(range);
        let Self::BSpline(spline) = self else {
            return coarse;
        };
        let knots = spline.knots_within(range);

        if knots.len() >= MAX_TIGHT_SPANS {
            return coarse;
        }

        let mut ends = vec![range.start()];

        ends.extend(knots);
        ends.push(range.end());
        ends.windows(2)
            .filter_map(|pair| match pair {
                [start, end] => Interval::new(*start, *end),
                _ => None,
            })
            .map(|piece| {
                let hull = self.bounding_box(piece);
                let [low, high] = parametric::tight_bounds(self, piece, [hull.min(), hull.max()]);
                Aabb::from_point(low).including(high)
            })
            .reduce(Aabb::union)
            .unwrap_or(coarse)
    }

    pub fn sample(&self, range: Interval, tolerance: &SamplingTolerance) -> Vec<CurveSample> {
        let parameters = match self {
            Self::Line(_) => vec![range.start(), range.end()],
            Self::Circle(circle) => circle_parameters(circle.radius(), range, tolerance),

            Self::Ellipse(_) | Self::BSpline(_) | Self::Intersection(_) => {
                parametric::adaptive_parameters(self, range, tolerance)
            }
        };
        parameters
            .into_iter()
            .map(|parameter| CurveSample {
                parameter,
                point: self.point(parameter),
            })
            .collect()
    }

    pub(crate) fn sample_sparingly(
        &self,
        range: Interval,
        tolerance: &SamplingTolerance,
    ) -> Vec<CurveSample> {
        let fine = match self {
            Self::Line(_) | Self::Circle(_) => return self.sample(range, tolerance),

            Self::BSpline(spline) => {
                let seeds = spline.flat_seeds(range, tolerance.chord(), tolerance.angle());
                parametric::adaptive_parameters_from(self, &seeds, range, tolerance)
            }

            Self::Ellipse(_) | Self::Intersection(_) => {
                parametric::adaptive_parameters(self, range, tolerance)
            }
        };
        let parameters = parametric::merged_parameters(self, &fine, tolerance);
        parameters
            .into_iter()
            .map(|parameter| CurveSample {
                parameter,
                point: self.point(parameter),
            })
            .collect()
    }

    pub fn length(&self, range: Interval) -> f64 {
        match self {
            Self::Line(_) => range.length(),
            Self::Circle(circle) => circle.radius() * range.length(),
            Self::Intersection(curve) => curve.length(range),
            Self::Ellipse(_) | Self::BSpline(_) => parametric::length(self, range),
        }
    }

    pub fn length_up_to(&self, range: Interval, cap: f64) -> f64 {
        match self {
            Self::Line(_) | Self::Circle(_) | Self::Intersection(_) => self.length(range).min(cap),
            Self::Ellipse(_) | Self::BSpline(_) => parametric::length_up_to(self, range, cap),
        }
    }

    pub(crate) fn polyline_length_up_to(
        &self,
        range: Interval,
        cap: f64,
    ) -> Result<f64, Interrupted> {
        match self {
            Self::Line(_) | Self::Circle(_) | Self::Intersection(_) => {
                Ok(self.length_up_to(range, cap))
            }

            Self::Ellipse(_) | Self::BSpline(_) => {
                parametric::polyline_length_up_to(self, range, cap)
            }
        }
    }

    pub fn is_longer_than(&self, range: Interval, bound: f64) -> bool {
        match self {
            Self::Line(_) | Self::Circle(_) => self.length(range) > bound,
            Self::Intersection(curve) => curve.is_longer_than(range, bound),
            Self::Ellipse(_) | Self::BSpline(_) => parametric::longer_than(self, range, bound),
        }
    }

    pub fn reversal_pivot(&self) -> f64 {
        match self {
            Self::Line(_) | Self::Circle(_) | Self::Ellipse(_) => 0.0,
            Self::BSpline(spline) => spline.domain().start() + spline.domain().end(),
            Self::Intersection(curve) => curve.reversal_pivot(),
        }
    }

    pub fn reversed_parameter(&self, parameter: f64) -> f64 {
        self.reversal_pivot() - parameter
    }

    pub fn reversed_range(&self, range: Interval) -> Interval {
        range.mirrored(self.reversal_pivot())
    }

    #[must_use]
    pub fn reversed(&self) -> Self {
        match self {
            Self::Line(line) => Self::Line(line.reversed()),
            Self::Circle(circle) => Self::Circle(circle.reversed()),
            Self::Ellipse(ellipse) => Self::Ellipse(ellipse.reversed()),
            Self::BSpline(spline) => Self::BSpline(spline.reversed()),
            Self::Intersection(curve) => Self::Intersection(curve.reversed()),
        }
    }

    pub fn transformed(&self, transform: &RigidTransform) -> Result<Self, GeometryError> {
        self.mapped(&Similarity::from(*transform))
            .map(|(curve, _)| curve)
    }

    pub fn similar(&self, similarity: &Similarity) -> Result<Self, GeometryError> {
        self.mapped(similarity).map(|(curve, _)| curve)
    }

    pub(crate) fn mapped(&self, similarity: &Similarity) -> Result<(Self, Affine), GeometryError> {
        let scale = similarity.scale();
        let stretch = Affine::scaling(scale);
        Ok(match self {
            Self::Line(line) => (
                Self::Line(Line::new(
                    similarity.apply_point(line.origin()),
                    similarity.apply_direction(line.direction()),
                )?),
                stretch,
            ),
            Self::Circle(circle) => (
                Self::Circle(Circle::new(
                    conic_frame(circle.frame(), similarity),
                    circle.radius() * scale,
                )?),
                Affine::IDENTITY,
            ),
            Self::Ellipse(ellipse) => (
                Self::Ellipse(Ellipse::new(
                    conic_frame(ellipse.frame(), similarity),
                    ellipse.major_radius() * scale,
                    ellipse.minor_radius() * scale,
                )?),
                Affine::IDENTITY,
            ),
            Self::BSpline(spline) => (
                Self::BSpline(spline.map_points(|point| similarity.apply_point(point))?),
                Affine::IDENTITY,
            ),
            Self::Intersection(curve) => (Self::Intersection(curve.mapped(similarity)?), stretch),
        })
    }
}

fn conic_frame(frame: &Plane, similarity: &Similarity) -> Plane {
    let mapped = frame.mapped(similarity);
    if similarity.is_mirrored() {
        mapped.flipped()
    } else {
        mapped
    }
}

impl Parametric for Curve {
    type Point = Point3;

    fn evaluate(&self, parameter: f64) -> [Point3; 3] {
        match self {
            Self::Line(line) => [line.point(parameter), line.direction(), Vector3::ZERO],
            Self::Circle(circle) => circle.evaluate(parameter),
            Self::Ellipse(ellipse) => ellipse.evaluate(parameter),
            Self::BSpline(spline) => spline.derivatives(parameter),
            Self::Intersection(curve) => curve.evaluate(parameter),
        }
    }

    fn seeds(&self, range: Interval) -> Vec<f64> {
        match self {
            Self::Line(_) => vec![range.start(), range.end()],
            Self::Circle(_) | Self::Ellipse(_) => conic::conic_seeds(range),
            Self::BSpline(spline) => spline.seeds(range),
            Self::Intersection(curve) => curve.seeds(range),
        }
    }

    fn nearby_runs(&self, point: Point3, range: Interval) -> Vec<Interval> {
        match self {
            Self::BSpline(spline) => spline.nearby_runs(point, range),
            Self::Intersection(curve) => curve.nearby_runs(point, range),
            Self::Line(_) | Self::Circle(_) | Self::Ellipse(_) => vec![range],
        }
    }
}

impl From<Line> for Curve {
    fn from(line: Line) -> Self {
        Self::Line(line)
    }
}

impl From<Circle> for Curve {
    fn from(circle: Circle) -> Self {
        Self::Circle(circle)
    }
}

impl From<Ellipse> for Curve {
    fn from(ellipse: Ellipse) -> Self {
        Self::Ellipse(ellipse)
    }
}

impl From<IntersectionCurve> for Curve {
    fn from(curve: IntersectionCurve) -> Self {
        Self::Intersection(curve)
    }
}

impl From<BSplineCurve> for Curve {
    fn from(spline: BSplineCurve) -> Self {
        Self::BSpline(spline)
    }
}

pub(crate) fn circle_parameters(
    radius: f64,
    range: Interval,
    tolerance: &SamplingTolerance,
) -> Vec<f64> {
    let step = tolerance.step_on_radius(radius);
    let segments = (radius * range.length() / step).ceil();
    let segments = if segments.is_finite() && segments >= 1.0 {
        (segments as usize).min(MAX_CIRCLE_SEGMENTS)
    } else {
        1
    };
    range.split(segments).collect()
}
