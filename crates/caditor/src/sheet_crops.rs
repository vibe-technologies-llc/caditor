use std::sync::Arc;

use caditor_document::{
    DrawingViewError, DrawnView, MAX_DETAIL_EXTENT, MIN_CROP_SIZE, ViewCrop, cropped_view,
};
use caditor_geometry::{Point2, Vector2};
use egui::CursorIcon;

use crate::sheet_views::{SheetViews, ViewOutcome, ViewState};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum CropHandle {
    Left,
    Right,
    Bottom,
    Top,
    BottomLeft,
    BottomRight,
    TopLeft,
    TopRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Low,
    High,
}

impl CropHandle {
    pub const ALL: [Self; 8] = [
        Self::Left,
        Self::Right,
        Self::Bottom,
        Self::Top,
        Self::BottomLeft,
        Self::BottomRight,
        Self::TopLeft,
        Self::TopRight,
    ];

    fn across(self) -> Option<End> {
        match self {
            Self::Left | Self::BottomLeft | Self::TopLeft => Some(End::Low),
            Self::Right | Self::BottomRight | Self::TopRight => Some(End::High),
            Self::Bottom | Self::Top => None,
        }
    }

    fn up(self) -> Option<End> {
        match self {
            Self::Bottom | Self::BottomLeft | Self::BottomRight => Some(End::Low),
            Self::Top | Self::TopLeft | Self::TopRight => Some(End::High),
            Self::Left | Self::Right => None,
        }
    }

    pub fn fits(self, size: Vector2, least: f64) -> bool {
        match (self.across(), self.up()) {
            (None, _) => size.x >= least,
            (_, None) => size.y >= least,
            _ => true,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "Left side",
            Self::Right => "Right side",
            Self::Bottom => "Bottom side",
            Self::Top => "Top side",
            Self::BottomLeft => "Bottom left corner",
            Self::BottomRight => "Bottom right corner",
            Self::TopLeft => "Top left corner",
            Self::TopRight => "Top right corner",
        }
    }

    pub fn spoken(self, view: DrawnView) -> String {
        format!(
            "{} of the crop of the {}: drag it to move it",
            self.name(),
            view.describe()
        )
    }

    pub fn cursor(self) -> CursorIcon {
        match self {
            Self::Left | Self::Right => CursorIcon::ResizeHorizontal,
            Self::Bottom | Self::Top => CursorIcon::ResizeVertical,
            Self::BottomLeft | Self::TopRight => CursorIcon::ResizeNeSw,
            Self::TopLeft | Self::BottomRight => CursorIcon::ResizeNwSe,
        }
    }

    pub fn at(self, crop: ViewCrop) -> Point2 {
        let along = |end: Option<End>, low: f64, high: f64| match end {
            Some(End::Low) => low,
            Some(End::High) => high,
            None => (low + high) / 2.0,
        };

        Point2::new(
            along(self.across(), crop.min.x, crop.max.x),
            along(self.up(), crop.min.y, crop.max.y),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropLimit {
    Smallest,
    Farthest,
}

impl CropLimit {
    pub fn words(self) -> String {
        match self {
            Self::Smallest => {
                format!("The crop's sides stay at least {MIN_CROP_SIZE} mm apart in the view")
            }

            Self::Farthest => format!(
                "The crop reaches no farther than {MAX_DETAIL_EXTENT} mm from the view's origin"
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeldCrop {
    pub crop: ViewCrop,
    pub limit: Option<CropLimit>,
}

pub fn holds_nothing(view: DrawnView) -> String {
    format!(
        "The crop holds none of the {}'s lines; widen it to show them",
        view.describe()
    )
}

fn apart_below(high: f64) -> f64 {
    let mut low = high - MIN_CROP_SIZE;

    while high - low < MIN_CROP_SIZE {
        low = low.next_down();
    }
    low
}

fn apart_above(low: f64) -> f64 {
    let mut high = low + MIN_CROP_SIZE;

    while high - low < MIN_CROP_SIZE {
        high = high.next_up();
    }
    high
}

fn held_side(wanted: f64, nearest: f64, farthest: f64) -> (f64, Option<CropLimit>) {
    let towards_nearest = (nearest - farthest).signum();

    if (wanted - nearest) * towards_nearest > 0.0 {
        (nearest, Some(CropLimit::Smallest))
    } else if (farthest - wanted) * towards_nearest > 0.0 {
        (farthest, Some(CropLimit::Farthest))
    } else {
        (wanted, None)
    }
}

fn moved_span(low: f64, high: f64, end: Option<End>, by: f64) -> (f64, f64, Option<CropLimit>) {
    match end {
        None => (low, high, None),

        Some(End::Low) => {
            let (low, limit) = held_side(low + by, apart_below(high), -MAX_DETAIL_EXTENT);
            (low, high, limit)
        }

        Some(End::High) => {
            let (high, limit) = held_side(high + by, apart_above(low), MAX_DETAIL_EXTENT);
            (low, high, limit)
        }
    }
}

pub fn dragged_crop(crop: ViewCrop, handle: CropHandle, by: Vector2) -> HeldCrop {
    let (left, right, across) = moved_span(crop.min.x, crop.max.x, handle.across(), by.x);
    let (bottom, top, up) = moved_span(crop.min.y, crop.max.y, handle.up(), by.y);

    let moved = ViewCrop {
        min: Point2::new(left, bottom),
        max: Point2::new(right, top),
    };

    if moved.is_usable() {
        HeldCrop {
            crop: moved,
            limit: across.or(up),
        }
    } else {
        HeldCrop {
            crop,
            limit: Some(CropLimit::Farthest),
        }
    }
}

#[derive(Clone, Debug)]
pub struct CropPreview {
    view: DrawnView,
    crop: ViewCrop,
    outcome: ViewOutcome,
}

impl CropPreview {
    #[cfg(test)]
    pub fn crop(&self) -> ViewCrop {
        self.crop
    }

    pub fn warning(&self) -> Option<String> {
        matches!(
            self.outcome.as_ref(),
            Err(DrawingViewError::CropHoldsNothing)
        )
        .then(|| holds_nothing(self.view))
    }
}

pub fn previewed(
    kept: &mut Option<CropPreview>,
    views: &SheetViews,
    view: DrawnView,
    crop: ViewCrop,
) -> Option<SheetViews> {
    let fresh = kept
        .as_ref()
        .is_none_or(|preview| preview.view != view || preview.crop != crop);

    if fresh {
        let whole = views.outcome(view)?;
        let lines = whole.as_ref().as_ref().ok()?;

        *kept = Some(CropPreview {
            view,
            crop,
            outcome: Arc::new(cropped_view(lines.measured(), crop)),
        });
    }

    let preview = kept.as_ref()?;
    let mut shown = views.clone();

    shown
        .views
        .insert(view, ViewState::Done(Arc::clone(&preview.outcome)));
    Some(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crop() -> ViewCrop {
        ViewCrop::spanning(Point2::new(0.0, 0.0), Point2::new(40.0, 20.0))
    }

    #[test]
    fn a_side_moves_alone_and_a_corner_moves_both_its_sides() {
        let side = dragged_crop(crop(), CropHandle::Right, Vector2::new(-10.0, 5.0));
        let corner = dragged_crop(crop(), CropHandle::BottomLeft, Vector2::new(3.0, 4.0));

        assert_eq!(side.crop.min, Point2::new(0.0, 0.0));
        assert_eq!(side.crop.max, Point2::new(30.0, 20.0));
        assert_eq!(side.limit, None);
        assert_eq!(corner.crop.min, Point2::new(3.0, 4.0));
        assert_eq!(corner.crop.max, Point2::new(40.0, 20.0));
        assert_eq!(corner.limit, None);
    }

    #[test]
    fn a_side_dragged_past_the_other_is_held_at_the_smallest_crop() {
        let crossed = dragged_crop(crop(), CropHandle::Right, Vector2::new(-60.0, 0.0));
        let lowered = dragged_crop(crop(), CropHandle::Bottom, Vector2::new(0.0, 25.0));
        let near_far = ViewCrop::spanning(
            Point2::new(MAX_DETAIL_EXTENT - 1.0, -0.3),
            Point2::new(MAX_DETAIL_EXTENT, 0.1),
        );
        let far_crossed = dragged_crop(near_far, CropHandle::TopLeft, Vector2::new(5.0, -7.0));

        assert_eq!(crossed.limit, Some(CropLimit::Smallest));
        assert!(crossed.crop.is_usable());
        assert!((crossed.crop.max.x - MIN_CROP_SIZE).abs() < 1e-12);
        assert_eq!(lowered.limit, Some(CropLimit::Smallest));
        assert!(lowered.crop.is_usable());
        assert!((lowered.crop.min.y - (20.0 - MIN_CROP_SIZE)).abs() < 1e-12);
        assert_eq!(far_crossed.limit, Some(CropLimit::Smallest));
        assert!(far_crossed.crop.is_usable());
    }

    #[test]
    fn a_side_dragged_past_the_largest_extent_is_held_there() {
        let far = dragged_crop(
            crop(),
            CropHandle::TopRight,
            Vector2::new(2.0 * MAX_DETAIL_EXTENT, 1.0),
        );

        assert_eq!(far.limit, Some(CropLimit::Farthest));
        assert_eq!(far.crop.max, Point2::new(MAX_DETAIL_EXTENT, 21.0));
        assert!(far.crop.is_usable());
    }

    #[test]
    fn a_drag_that_is_not_finite_keeps_the_crop() {
        let kept = dragged_crop(crop(), CropHandle::Left, Vector2::new(f64::NAN, 0.0));

        assert_eq!(kept.crop, crop());
    }

    #[test]
    fn each_handle_stands_on_its_side_or_corner() {
        assert_eq!(CropHandle::Left.at(crop()), Point2::new(0.0, 10.0));
        assert_eq!(CropHandle::Top.at(crop()), Point2::new(20.0, 20.0));
        assert_eq!(CropHandle::BottomRight.at(crop()), Point2::new(40.0, 0.0));
        assert!(CropHandle::Top.fits(Vector2::new(48.0, 1.0), 48.0));
        assert!(!CropHandle::Left.fits(Vector2::new(48.0, 1.0), 48.0));
        assert!(CropHandle::TopLeft.fits(Vector2::new(1.0, 1.0), 48.0));
    }
}
