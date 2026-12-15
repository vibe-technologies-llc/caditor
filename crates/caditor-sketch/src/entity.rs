use caditor_geometry::Point2;

use crate::{
    curve::{CONIC_DEGREE, MIN_CLOSED_POINTS, graded_knots, looped_knots, piece_knots, span_knots},
    id::EntityId,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Entity {
    Point(Point2),
    Line {
        start: EntityId,
        end: EntityId,
    },
    Circle {
        center: EntityId,
        radius: f64,
    },
    Arc {
        center: EntityId,
        start: EntityId,
        end: EntityId,
    },
    Spline {
        points: Vec<EntityId>,
        kind: SplineKind,
    },
    Ellipse {
        center: EntityId,
        major: EntityId,
        minor_radius: f64,
    },
    EllipticalArc {
        center: EntityId,
        major: EntityId,
        minor_radius: f64,
        start: EntityId,
        end: EntityId,
    },
}

impl Entity {
    pub fn heap_size(&self) -> usize {
        match self {
            Self::Spline { points, .. } => size_of_val(points.as_slice()),
            Self::Point(_)
            | Self::Line { .. }
            | Self::Circle { .. }
            | Self::Arc { .. }
            | Self::Ellipse { .. }
            | Self::EllipticalArc { .. } => 0,
        }
    }

    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Point(_) => "Point",
            Self::Line { .. } => "Line",
            Self::Circle { .. } => "Circle",
            Self::Arc { .. } => "Arc",
            Self::Spline { kind, .. } => kind.name(),
            Self::Ellipse { .. } => "Ellipse",
            Self::EllipticalArc { .. } => "Elliptical arc",
        }
    }

    pub(crate) fn references(&self, id: EntityId) -> bool {
        self.points().contains(&id)
    }

    pub fn same_structure(&self, other: &Entity) -> bool {
        self.kind_name() == other.kind_name()
            && self.points() == other.points()
            && match (self.spline_kind(), other.spline_kind()) {
                (Some(kind), Some(other)) => kind.same_form(&other),
                (kind, other) => kind.is_none() && other.is_none(),
            }
    }

    pub fn points(&self) -> Vec<EntityId> {
        match self {
            Self::Point(_) => Vec::new(),
            Self::Line { start, end } => vec![*start, *end],
            Self::Circle { center, .. } => vec![*center],
            Self::Arc { center, start, end } => vec![*center, *start, *end],
            Self::Spline { points, .. } => points.clone(),
            Self::Ellipse { center, major, .. } => vec![*center, *major],
            Self::EllipticalArc {
                center,
                major,
                start,
                end,
                ..
            } => vec![*center, *major, *start, *end],
        }
    }

    pub(crate) fn with_points_mapped(&self, map: impl Fn(EntityId) -> EntityId) -> Self {
        match self {
            Self::Point(position) => Self::Point(*position),
            Self::Line { start, end } => Self::Line {
                start: map(*start),
                end: map(*end),
            },
            Self::Circle { center, radius } => Self::Circle {
                center: map(*center),
                radius: *radius,
            },
            Self::Arc { center, start, end } => Self::Arc {
                center: map(*center),
                start: map(*start),
                end: map(*end),
            },
            Self::Spline { points, kind } => Self::Spline {
                points: points.iter().map(|point| map(*point)).collect(),
                kind: kind.clone(),
            },
            Self::Ellipse {
                center,
                major,
                minor_radius,
            } => Self::Ellipse {
                center: map(*center),
                major: map(*major),
                minor_radius: *minor_radius,
            },
            Self::EllipticalArc {
                center,
                major,
                minor_radius,
                start,
                end,
            } => Self::EllipticalArc {
                center: map(*center),
                major: map(*major),
                minor_radius: *minor_radius,
                start: map(*start),
                end: map(*end),
            },
        }
    }

    pub fn spline_kind(&self) -> Option<SplineKind> {
        match self {
            Self::Spline { kind, .. } => Some(kind.clone()),
            Self::Point(_)
            | Self::Line { .. }
            | Self::Circle { .. }
            | Self::Arc { .. }
            | Self::Ellipse { .. }
            | Self::EllipticalArc { .. } => None,
        }
    }

    pub fn spline_ends(&self) -> Option<(EntityId, EntityId)> {
        match self {
            Self::Spline { points, kind } if !kind.is_closed() => {
                Some((*points.first()?, *points.last()?))
            }

            Self::Point(_)
            | Self::Line { .. }
            | Self::Circle { .. }
            | Self::Arc { .. }
            | Self::Spline { .. }
            | Self::Ellipse { .. }
            | Self::EllipticalArc { .. } => None,
        }
    }

    pub fn ends(&self) -> Vec<EntityId> {
        match self {
            Self::Line { start, end }
            | Self::Arc { start, end, .. }
            | Self::EllipticalArc { start, end, .. } => vec![*start, *end],
            Self::Spline { .. } => self
                .spline_ends()
                .map_or_else(Vec::new, |(first, last)| vec![first, last]),
            Self::Point(_) | Self::Circle { .. } | Self::Ellipse { .. } => Vec::new(),
        }
    }

    pub fn spline(points: Vec<EntityId>) -> Self {
        Self::Spline {
            points,
            kind: SplineKind::OPEN,
        }
    }

    pub(crate) fn role(&self) -> Role {
        match self {
            Self::Point(_) => Role::Point,
            Self::Line { .. } => Role::Line,
            Self::Circle { .. } | Self::Arc { .. } => Role::Circular,
            Self::Spline { .. } => Role::Spline,
            Self::Ellipse { .. } | Self::EllipticalArc { .. } => Role::Elliptic,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Point,
    Line,
    Circular,
    Spline,
    Elliptic,
}

pub const MIN_RHO: f64 = 0.01;
pub const MAX_RHO: f64 = 0.99;
pub const MIN_PIECE_POINTS: usize = 5;
pub const MIN_DEGREE: usize = 1;
pub const MAX_DEGREE: usize = 25;
pub const CUBIC_DEGREE: usize = 3;
const SHORTEST_RESPACED_SPAN: f64 = 1e-12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitSpacing {
    Even,
    Centripetal,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SplineKind {
    Control {
        closed: bool,
    },
    Fit {
        closed: bool,
        spacing: FitSpacing,
    },
    Conic {
        rho: f64,
    },
    Piece {
        lead: f64,
        trail: f64,
    },
    Knotted {
        spans: Vec<f64>,
        closed: bool,
    },
    Graded {
        degree: usize,
        spans: Vec<f64>,
        closed: bool,
    },
}

impl SplineKind {
    pub const OPEN: Self = Self::Control { closed: false };

    pub fn fit(closed: bool) -> Self {
        Self::Fit {
            closed,
            spacing: FitSpacing::Centripetal,
        }
    }

    pub fn is_closed(&self) -> bool {
        match self {
            Self::Control { closed }
            | Self::Fit { closed, .. }
            | Self::Knotted { closed, .. }
            | Self::Graded { closed, .. } => *closed,
            Self::Conic { .. } | Self::Piece { .. } => false,
        }
    }

    pub fn opened(&self) -> Self {
        match self {
            Self::Control { .. } => Self::Control { closed: false },
            Self::Fit { spacing, .. } => Self::Fit {
                closed: false,
                spacing: *spacing,
            },
            Self::Graded {
                degree,
                spans,
                closed: true,
            } => Self::graded(*degree, spans.len()).unwrap_or(Self::OPEN),
            Self::Conic { .. }
            | Self::Piece { .. }
            | Self::Knotted { .. }
            | Self::Graded { closed: false, .. } => self.clone(),
        }
    }

    pub fn is_centripetal(&self) -> bool {
        matches!(
            self,
            Self::Fit {
                spacing: FitSpacing::Centripetal,
                ..
            }
        )
    }

    pub fn same_form(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Conic { .. }, Self::Conic { .. }) => true,
            (kind, other) => kind == other,
        }
    }

    pub fn passes_its_points(&self) -> bool {
        matches!(self, Self::Fit { .. })
    }

    pub fn fewest_points(&self) -> usize {
        match self {
            Self::Control { closed: false } | Self::Fit { closed: false, .. } => 2,
            Self::Control { closed: true }
            | Self::Fit { closed: true, .. }
            | Self::Knotted { closed: true, .. }
            | Self::Conic { .. } => 3,
            Self::Piece { .. } | Self::Knotted { closed: false, .. } => MIN_PIECE_POINTS,
            Self::Graded {
                degree,
                closed: false,
                ..
            } => degree + 1,
            Self::Graded {
                degree,
                closed: true,
                ..
            } => Self::fewest_looped_points(*degree),
        }
    }

    pub fn fewest_looped_points(degree: usize) -> usize {
        if degree <= CUBIC_DEGREE {
            MIN_CLOSED_POINTS
        } else {
            degree + 1
        }
    }

    pub fn most_looped_degree(points: usize) -> usize {
        points.saturating_sub(1).clamp(CUBIC_DEGREE, MAX_DEGREE)
    }

    pub fn degree_of(&self, points: usize) -> Option<usize> {
        match self {
            Self::Control { closed: false } | Self::Fit { closed: false, .. } => {
                Some(points.saturating_sub(1).min(CUBIC_DEGREE))
            }

            Self::Piece { .. } | Self::Knotted { .. } | Self::Control { closed: true } => {
                Some(CUBIC_DEGREE)
            }

            Self::Conic { .. } => Some(CONIC_DEGREE),
            Self::Graded { degree, .. } => Some(*degree),
            Self::Fit { closed: true, .. } => None,
        }
    }

    pub fn graded(degree: usize, points: usize) -> Option<Self> {
        let spans = points.checked_sub(degree).filter(|spans| *spans >= 1)?;

        if !Self::degree_is_valid(degree) {
            return None;
        }

        if degree == points.saturating_sub(1).min(CUBIC_DEGREE) {
            return Some(Self::OPEN);
        }
        Some(Self::Graded {
            degree,
            spans: vec![1.0 / spans as f64; spans],
            closed: false,
        })
    }

    pub fn graded_loop(degree: usize, points: usize) -> Option<Self> {
        if !Self::degree_is_valid(degree) || points < Self::fewest_looped_points(degree) {
            return None;
        }

        if degree == CUBIC_DEGREE {
            return Some(Self::Control { closed: true });
        }
        Some(Self::Graded {
            degree,
            spans: vec![1.0 / points as f64; points],
            closed: true,
        })
    }

    pub fn looped(degree: usize, spans: Vec<f64>) -> Option<Self> {
        if !Self::degree_is_valid(degree)
            || spans.len() < Self::fewest_looped_points(degree)
            || !Self::spans_are_valid(&spans)
        {
            return None;
        }

        let count = spans.len();
        let kind = if degree == CUBIC_DEGREE {
            Self::Knotted {
                spans,
                closed: true,
            }
        } else {
            Self::Graded {
                degree,
                spans,
                closed: true,
            }
        };
        kind.knots_stay_apart(count).then_some(kind)
    }

    pub fn drawn(degree: usize, points: usize) -> Self {
        let reachable = points.saturating_sub(1).max(MIN_DEGREE);
        let degree = degree.clamp(MIN_DEGREE, MAX_DEGREE).min(reachable);
        Self::graded(degree, points).unwrap_or(Self::OPEN)
    }

    pub fn drawn_loop(degree: usize, points: usize) -> Self {
        let degree = degree
            .clamp(MIN_DEGREE, MAX_DEGREE)
            .min(Self::most_looped_degree(points));
        Self::graded_loop(degree, points).unwrap_or(Self::Control { closed: true })
    }

    pub fn degree_is_valid(degree: usize) -> bool {
        (MIN_DEGREE..=MAX_DEGREE).contains(&degree)
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Control { closed: false }
            | Self::Piece { .. }
            | Self::Graded { closed: false, .. }
            | Self::Knotted { closed: false, .. } => "Spline",
            Self::Control { closed: true }
            | Self::Knotted { closed: true, .. }
            | Self::Graded { closed: true, .. } => "Closed spline",
            Self::Fit { closed: false, .. } => "Fit-point spline",
            Self::Fit { closed: true, .. } => "Closed fit-point spline",
            Self::Conic { .. } => "Conic",
        }
    }

    pub fn rho_is_valid(rho: f64) -> bool {
        (MIN_RHO..=MAX_RHO).contains(&rho)
    }

    pub fn end_span_is_valid(span: f64) -> bool {
        span.is_finite() && span > 0.0
    }

    pub fn spans_are_valid(spans: &[f64]) -> bool {
        spans.len() >= 2 && spans.iter().all(|span| Self::end_span_is_valid(*span))
    }

    pub fn knots_stay_apart(&self, points: usize) -> bool {
        match self {
            Self::Knotted {
                spans,
                closed: false,
            } => span_knots(spans).is_some(),
            Self::Knotted {
                spans,
                closed: true,
            } => looped_knots(CUBIC_DEGREE, spans).is_some(),
            Self::Graded {
                degree,
                spans,
                closed: false,
            } => graded_knots(*degree, spans).is_some(),
            Self::Graded {
                degree,
                spans,
                closed: true,
            } => looped_knots(*degree, spans).is_some(),

            Self::Piece { lead, trail } => {
                points < MIN_PIECE_POINTS || piece_knots(points, *lead, *trail).is_some()
            }

            Self::Control { .. } | Self::Fit { .. } | Self::Conic { .. } => true,
        }
    }

    pub fn with_spans_apart(&self, points: usize) -> Self {
        let (Self::Knotted { spans, .. } | Self::Graded { spans, .. }) = self else {
            return self.with_end_spans_apart(points);
        };

        if self.knots_stay_apart(points) || !spans.iter().all(|span| Self::end_span_is_valid(*span))
        {
            return self.clone();
        }

        let raised = self.respaced(raised_spans(spans));

        if raised.knots_stay_apart(points) {
            raised
        } else {
            self.respaced(vec![1.0 / spans.len() as f64; spans.len()])
        }
    }

    fn with_end_spans_apart(&self, points: usize) -> Self {
        let Self::Piece { lead, trail } = self else {
            return self.clone();
        };

        if self.knots_stay_apart(points)
            || !(Self::end_span_is_valid(*lead) && Self::end_span_is_valid(*trail))
        {
            return self.clone();
        }

        let raised = Self::Piece {
            lead: lead.clamp(SHORTEST_RESPACED_SPAN, 1.0 / SHORTEST_RESPACED_SPAN),
            trail: trail.clamp(SHORTEST_RESPACED_SPAN, 1.0 / SHORTEST_RESPACED_SPAN),
        };

        if raised.knots_stay_apart(points) {
            raised
        } else {
            Self::Piece {
                lead: 1.0,
                trail: 1.0,
            }
        }
    }

    fn respaced(&self, spans: Vec<f64>) -> Self {
        match self {
            Self::Knotted { closed, .. } => Self::Knotted {
                spans,
                closed: *closed,
            },
            Self::Graded { degree, closed, .. } => Self::Graded {
                degree: *degree,
                spans,
                closed: *closed,
            },

            Self::Control { .. } | Self::Fit { .. } | Self::Piece { .. } | Self::Conic { .. } => {
                self.clone()
            }
        }
    }
}

fn raised_spans(spans: &[f64]) -> Vec<f64> {
    let longest = spans.iter().copied().fold(0.0, f64::max);
    let raised: Vec<f64> = spans
        .iter()
        .map(|span| (span / longest).max(SHORTEST_RESPACED_SPAN))
        .collect();
    let total: f64 = raised.iter().sum();

    raised.iter().map(|span| span / total).collect()
}
