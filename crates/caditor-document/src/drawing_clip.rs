use std::{
    f64::consts::PI,
    panic::{self, AssertUnwindSafe},
    sync::Arc,
};

use caditor_geometry::{Aabb2, Point2, Vector2};
use caditor_kernel::{
    Curve2, Interval, LINEAR_RESOLUTION, Line2, SamplingTolerance, ViewPiece, check_interrupt,
};

use crate::{
    drawing_clearance::clip_span,
    drawing_sheet::PlacedView,
    drawing_views::{DrawingViewError, ViewLines},
    drawings::ViewCrop,
};

const CHORD_PER_SIZE: f64 = 1e-3;
const SAMPLE_ANGLE: f64 = 2.0 * PI / 180.0;
const BISECTIONS: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Disc {
    pub centre: Point2,
    pub radius: f64,
}

impl Disc {
    pub fn bounds(&self) -> Aabb2 {
        let reach = Vector2::splat(self.radius);
        Aabb2::from_point(self.centre - reach).including(self.centre + reach)
    }

    pub fn contains(&self, point: Point2) -> bool {
        (point - self.centre).length_squared() <= self.radius * self.radius
    }

    pub fn clip_segment(&self, from: Point2, to: Point2) -> Option<(Point2, Point2)> {
        let along = to - from;
        let offset = from - self.centre;
        let a = along.dot(along);

        let b = 2.0 * along.dot(offset);
        let c = offset.dot(offset) - self.radius * self.radius;

        let discriminant = b * b - 4.0 * a * c;

        if a <= 0.0 || discriminant <= 0.0 {
            return None;
        }

        let root = discriminant.sqrt();
        let entering = ((-b - root) / (2.0 * a)).max(0.0);
        let leaving = ((-b + root) / (2.0 * a)).min(1.0);
        (entering < leaving).then(|| (from + along * entering, from + along * leaving))
    }

    pub fn scaled_onto(&self, placed: &PlacedView) -> Self {
        Self {
            centre: placed.on_sheet(self.centre),
            radius: self.radius * placed.scale,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clip {
    Disc(Disc),
    Rectangle(Aabb2),
}

impl Clip {
    pub fn bounds(&self) -> Aabb2 {
        match self {
            Self::Disc(disc) => disc.bounds(),
            Self::Rectangle(rectangle) => *rectangle,
        }
    }

    pub fn contains(&self, point: Point2) -> bool {
        self.outside_by(point) <= 0.0
    }

    fn outside_by(&self, point: Point2) -> f64 {
        match self {
            Self::Disc(disc) => (point - disc.centre).length_squared() - disc.radius * disc.radius,
            Self::Rectangle(rectangle) => (rectangle.min() - point)
                .max(point - rectangle.max())
                .max_element(),
        }
    }

    fn size(&self) -> f64 {
        match self {
            Self::Disc(disc) => disc.radius,
            Self::Rectangle(rectangle) => rectangle.size().min_element() / 2.0,
        }
    }

    pub fn clip_segment(&self, from: Point2, to: Point2) -> Option<(Point2, Point2)> {
        match self {
            Self::Disc(disc) => disc.clip_segment(from, to),

            Self::Rectangle(rectangle) => {
                let along = to - from;

                clip_span((from, to), (rectangle.min(), rectangle.max()))
                    .filter(|(enter, leave)| enter < leave)
                    .map(|(enter, leave)| (from + along * enter, from + along * leave))
            }
        }
    }

    pub fn scaled_onto(&self, placed: &PlacedView) -> Self {
        match self {
            Self::Disc(disc) => Self::Disc(disc.scaled_onto(placed)),
            Self::Rectangle(rectangle) => Self::Rectangle(
                Aabb2::from_point(placed.on_sheet(rectangle.min()))
                    .including(placed.on_sheet(rectangle.max())),
            ),
        }
    }
}

fn overlap(left: Aabb2, right: Aabb2) -> bool {
    left.min().x <= right.max().x
        && right.min().x <= left.max().x
        && left.min().y <= right.max().y
        && right.min().y <= left.max().y
}

fn line_ranges(line: &Line2, range: Interval, clip: &Clip) -> Vec<Interval> {
    clip.clip_segment(line.point(range.start()), line.point(range.end()))
        .and_then(|(from, to)| {
            let start = line.parameter_of(from).max(range.start());
            let end = line.parameter_of(to).min(range.end());
            Interval::new(start, end)
        })
        .into_iter()
        .collect()
}

fn root_between(curve: &Curve2, clip: &Clip, mut inside: f64, mut outside: f64) -> f64 {
    for _ in 0..BISECTIONS {
        let middle = 0.5 * (inside + outside);
        if clip.contains(curve.point(middle)) {
            inside = middle;
        } else {
            outside = middle;
        }
    }
    0.5 * (inside + outside)
}

fn crossings(curve: &Curve2, range: Interval, clip: &Clip) -> Vec<f64> {
    let size = clip.size();
    let tolerance = SamplingTolerance::new(size * CHORD_PER_SIZE, SAMPLE_ANGLE)
        .unwrap_or_else(|| SamplingTolerance::for_extent(size));
    let samples = curve.sample(range, &tolerance);
    let mut found = Vec::new();

    for (before, after) in samples.iter().zip(samples.iter().skip(1)) {
        let middle = 0.5 * (before.parameter + after.parameter);
        let heights = [
            (before.parameter, clip.contains(before.point)),
            (middle, clip.contains(curve.point(middle))),
            (after.parameter, clip.contains(after.point)),
        ];

        for (from, to) in heights.iter().zip(heights.iter().skip(1)) {
            if from.1 != to.1 {
                let (inside, outside) = if from.1 {
                    (from.0, to.0)
                } else {
                    (to.0, from.0)
                };

                found.push(root_between(curve, clip, inside, outside));
            }
        }
    }

    found.sort_by(f64::total_cmp);
    found
}

fn curve_ranges(curve: &Curve2, range: Interval, clip: &Clip) -> Vec<Interval> {
    let mut stops = vec![range.start()];

    stops.extend(crossings(curve, range, clip));
    stops.push(range.end());

    let mut kept: Vec<Interval> = Vec::new();

    for (from, to) in stops.iter().zip(stops.iter().skip(1)) {
        let Some(span) = Interval::new(*from, *to) else {
            continue;
        };
        let inside = clip.contains(curve.point(span.middle()));

        if !inside || curve.length(span) < LINEAR_RESOLUTION {
            continue;
        }
        match kept.last_mut() {
            Some(last) if last.end() >= span.start() => {
                if let Some(joined) = Interval::new(last.start(), span.end()) {
                    *last = joined;
                }
            }

            _ => kept.push(span),
        }
    }
    kept
}

fn clipped(piece: &ViewPiece, clip: &Clip) -> Vec<ViewPiece> {
    if !overlap(piece.curve.bounding_box(piece.range), clip.bounds()) {
        return Vec::new();
    }

    let ranges = match &piece.curve {
        Curve2::Line(line) => line_ranges(line, piece.range, clip),
        curve => curve_ranges(curve, piece.range, clip),
    };
    ranges
        .into_iter()
        .map(|range| ViewPiece {
            range,
            ..piece.clone()
        })
        .collect()
}

pub(crate) fn clipped_pieces(
    pieces: &[ViewPiece],
    clip: &Clip,
) -> Result<Vec<ViewPiece>, DrawingViewError> {
    let mut kept = Vec::new();

    for piece in pieces {
        check_interrupt().map_err(|_| DrawingViewError::Cancelled)?;
        kept.extend(clipped(piece, clip));
    }
    Ok(kept)
}

fn cropped(lines: &ViewLines, crop: ViewCrop) -> Result<ViewLines, DrawingViewError> {
    let whole = lines.measured();
    let clip = Clip::Rectangle(crop.bounds());

    let pieces = clipped_pieces(&whole.pieces, &clip)?;
    let breaks = clipped_pieces(&whole.breaks, &clip)?;

    let bounds = pieces
        .iter()
        .chain(&breaks)
        .map(|piece| piece.curve.bounding_box(piece.range))
        .reduce(Aabb2::union)
        .ok_or(DrawingViewError::CropHoldsNothing)?;
    Ok(ViewLines {
        view: whole.view,
        pieces,
        bounds: Some(bounds),
        undecided: whole.undecided,
        section: whole.section.clone(),
        clip: Some(clip),
        cylinder_radii: whole.cylinder_radii.clone(),
        uncropped: Some(Arc::new(whole.clone())),
        breaks,
    })
}

pub fn cropped_view(lines: &ViewLines, crop: ViewCrop) -> Result<ViewLines, DrawingViewError> {
    panic::catch_unwind(AssertUnwindSafe(|| cropped(lines, crop)))
        .map_err(|_| DrawingViewError::Panicked)?
}
