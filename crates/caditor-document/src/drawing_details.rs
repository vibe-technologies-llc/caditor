use std::panic::{self, AssertUnwindSafe};

use crate::{
    drawing_clip::{Clip, Disc, clipped_pieces},
    drawing_views::{DrawingViewError, ViewLines},
    drawings::{DetailView, DrawnView},
};

fn enlarged(detail: &DetailView, parent: &ViewLines) -> Result<ViewLines, DrawingViewError> {
    let parent = parent.measured();
    let disc = Disc {
        centre: detail.centre,
        radius: detail.radius,
    };
    let clip = Clip::Disc(disc);

    Ok(ViewLines {
        view: DrawnView::Detail(detail.letter),
        pieces: clipped_pieces(&parent.pieces, &clip)?,
        bounds: Some(disc.bounds()),
        undecided: parent.undecided,
        section: parent.section.clone(),
        clip: Some(clip),
        cylinder_radii: parent.cylinder_radii.clone(),
        uncropped: None,
        breaks: clipped_pieces(&parent.breaks, &clip)?,
    })
}

pub fn detail_view(detail: &DetailView, parent: &ViewLines) -> Result<ViewLines, DrawingViewError> {
    panic::catch_unwind(AssertUnwindSafe(|| enlarged(detail, parent)))
        .map_err(|_| DrawingViewError::Panicked)?
}
