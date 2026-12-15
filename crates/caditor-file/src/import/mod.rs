mod arrange;
mod dxf;
#[cfg(test)]
mod entity_tests;
mod mesh;
#[cfg(test)]
mod mesh_cylinder_tests;
#[cfg(test)]
pub(crate) mod mesh_tests;
mod mesh_unit;
mod model;
#[cfg(test)]
mod seed_tests;
mod sketch;
mod svg;
#[cfg(test)]
mod svg_tests;
#[cfg(test)]
mod svg_text_tests;
#[cfg(test)]
mod tests;
mod xml;
#[cfg(test)]
mod xml_tests;
mod zip_read;
#[cfg(test)]
mod zip_read_tests;

use std::{collections::BTreeSet, path::Path};

use caditor_document::CancelToken;
use caditor_geometry::{Point2, Vector2};
use caditor_kernel::interruptible;
use caditor_sketch::SplineKind;
use caditor_step::ReadError;

#[cfg(test)]
pub(crate) use crate::import::model::canonical;
pub use crate::import::{
    arrange::{DrawingOptions, DrawingUnit, MAX_SCALE, MIN_SCALE},
    dxf::parse_dxf,
    mesh::{
        MESH_IMPORT_EXTENSIONS, MeshFormat, parse_mesh, parse_mesh_in, read_mesh_file,
        read_mesh_file_in,
    },
    mesh_unit::{MeshUnit, UnitBasis, UnitReading},
    model::{
        ImportedBody, ImportedFace, ModelImport, ReadingProgress, ReadingStage,
        STEP_IMPORT_EXTENSIONS, bodies_transaction, parse_step, read_step_file,
        read_step_file_reporting,
    },
    sketch::{DrawingImport, SketchTarget, drawing_transaction},
    svg::{SVG_EXTENSIONS, TextOutlines, parse_svg},
};
use crate::{read::read_file, reason::ReadFailure};

pub const DXF_EXTENSION: &str = "dxf";
pub const DRAWING_IMPORT_EXTENSIONS: [&str; 3] = [DXF_EXTENSION, "svg", "svgz"];
pub const MAX_DRAWING_CURVES: usize = 20_000;
pub const MAX_READ_CURVES: usize = 5 * MAX_DRAWING_CURVES;
pub const MAX_EXPANDED_OBJECTS: usize = 1_000_000;
pub const MAX_DRAWING_POINTS: usize = 2_000_000;
pub const MAX_DRAWING_VALUES: usize = 16_000_000;
pub const MAX_FIT_WORK: usize = 1_000_000;
pub const MAX_DRAWING_ELEMENTS: usize = 4_000_000;
pub const MAX_UNPACKED_DRAWING: usize = 256 << 20;
pub const MAX_UNPACKED_PART: usize = 256 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum DrawingCurve {
    Point(Point2),
    Line {
        start: Point2,
        end: Point2,
    },
    Circle {
        center: Point2,
        radius: f64,
    },
    Arc {
        center: Point2,
        start: Point2,
        end: Point2,
    },
    Spline {
        control_points: Vec<Point2>,
    },
    FitSpline {
        fit_points: Vec<Point2>,
        closed: bool,
    },
    Ellipse {
        center: Point2,
        major: Vector2,
        minor_radius: f64,
        ends: Option<(Point2, Point2)>,
    },
}

impl DrawingCurve {
    pub fn ends(&self) -> Option<(Point2, Point2)> {
        match self {
            Self::Point(_) | Self::Circle { .. } => None,
            Self::Line { start, end } | Self::Arc { start, end, .. } => Some((*start, *end)),

            Self::Spline { control_points } => {
                Some((*control_points.first()?, *control_points.last()?))
            }

            Self::FitSpline {
                fit_points,
                closed: false,
            } => Some((*fit_points.first()?, *fit_points.last()?)),
            Self::FitSpline { closed: true, .. } => None,
            Self::Ellipse { ends, .. } => *ends,
        }
    }

    fn points(&self) -> Vec<Point2> {
        match self {
            Self::Point(point) => vec![*point],
            Self::Line { start, end } => vec![*start, *end],
            Self::Circle { center, radius } => vec![
                *center - Point2::splat(*radius),
                *center + Point2::splat(*radius),
            ],

            Self::Arc { center, start, end } => {
                let radius = start.distance(*center);
                vec![
                    *center - Point2::splat(radius),
                    *center + Point2::splat(radius),
                    *end,
                ]
            }

            Self::Spline { control_points } => control_points.clone(),

            Self::FitSpline { fit_points, closed } => {
                SplineKind::fit(*closed).curve(fit_points).map_or_else(
                    || fit_points.clone(),
                    |curve| curve.control_points().to_vec(),
                )
            }

            Self::Ellipse {
                center,
                major,
                minor_radius,
                ..
            } => {
                let reach = Point2::splat(major.length().max(*minor_radius));
                vec![*center - reach, *center + reach]
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnitSource {
    Named,
    #[default]
    Assumed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub curves: Vec<DrawingCurve>,
    pub construction: BTreeSet<usize>,
    pub notes: Vec<String>,
    pub unit_scale: f64,
    pub unit_source: UnitSource,
    pub layers: Vec<String>,
    pub curve_layers: Vec<usize>,
}

impl Default for Drawing {
    fn default() -> Self {
        Self {
            curves: Vec::new(),
            construction: BTreeSet::new(),
            notes: Vec::new(),
            unit_scale: 1.0,
            unit_source: UnitSource::Assumed,
            layers: Vec::new(),
            curve_layers: Vec::new(),
        }
    }
}

impl Drawing {
    pub fn extent(&self) -> f64 {
        let mut points = self.curves.iter().flat_map(DrawingCurve::points);

        let Some(first) = points.next() else {
            return 0.0;
        };
        let (low, high) = points.fold((first, first), |(low, high), point| {
            (low.min(point), high.max(point))
        });
        low.distance(high)
    }

    pub fn curve_count(&self) -> usize {
        self.curves
            .iter()
            .filter(|curve| !matches!(curve, DrawingCurve::Point(_)))
            .count()
    }
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ImportError {
    #[error("{0}")]
    Reading(ReadFailure),
    #[error("caditor ran into an internal error while reading it")]
    Crashed,
    #[error("the import was stopped")]
    Cancelled,
    #[error("it is not a DXF drawing")]
    NotDxf,
    #[error("it is not an SVG drawing")]
    NotSvg,
    #[error("it is not a STEP file")]
    NotStep,
    #[error("{0}")]
    Step(ReadError),
    #[error("none of its bodies could be stored in the model")]
    NothingStorable,
    #[error("it is not an STL, OBJ or 3MF mesh")]
    NotMesh,
    #[error("it is not a readable {} mesh", .0.name())]
    DamagedMesh(MeshFormat),
    #[error(
        "its 3D model holds more than {} elements, more than caditor reads from one mesh file; reduce \
         its triangles in a mesh editor first",
        mesh::MAX_MODEL_ELEMENTS
    )]
    ModelTooManyElements,
    #[error(
        "its 3D model holds more than {} attributes in all, more than caditor reads from one mesh \
         file; reduce its triangles in a mesh editor first",
        xml::Budget::for_elements(mesh::MAX_MODEL_ELEMENTS).attributes
    )]
    ModelTooManyAttributes,
    #[error(
        "its components place more than {} objects, {} vertices or {} triangles in all, more \
         than caditor reads from one 3MF; reduce how often its parts are reused",
        mesh::MAX_PLACED_OBJECTS,
        mesh::MAX_PLACED_VERTICES,
        mesh::MAX_PLACED_TRIANGLES
    )]
    ModelPlacesTooMuch,
    #[error(
        "its elements nest more than {} levels deep, more than caditor reads from one file, so \
         the file may be damaged",
        xml::MAX_DEPTH
    )]
    NestedTooDeep,
    #[error(
        "one of its elements has more than {} attributes, more than caditor reads from one \
         file, so the file may be damaged",
        xml::MAX_ATTRIBUTES
    )]
    TooManyAttributes,
    #[error("the 3MF package holds no 3D model")]
    NoModelInPackage,
    #[error(
        "its 3D model takes objects from the part “{part}”, which the 3MF package does not hold"
    )]
    MissingModelPart { part: String },
    #[error(
        "its 3D model takes objects from “{part}”, which lies outside the 3MF package, so it \
         cannot be read"
    )]
    ModelPartOutsidePackage { part: String },
    #[error(
        "its object {object} in the part “{part}” is made of itself through its components, so \
         it has no shape to read"
    )]
    ComponentCycle { object: String, part: String },
    #[error(
        "no part of it is a closed surface ({open_edges} of its edges border only one triangle), \
         so it does not enclose a solid"
    )]
    MeshNotClosed { open_edges: usize },
    #[error(
        "it has {faces} faces even after its flat areas are joined, more than the {} caditor \
         takes from one mesh; reduce its triangles in a mesh editor first",
        caditor_kernel::MAX_FACETED_FACES
    )]
    MeshTooDetailed { faces: usize },
    #[error(
        "a corner of it lies more than {} m from its origin, farther than caditor models",
        caditor_kernel::MAX_SIZE / 1000.0
    )]
    MeshTooFar,
    #[error("its surface could not be made into a valid solid")]
    MeshNotSolid,
    #[error("the compressed file is damaged, so it cannot be unpacked")]
    DamagedArchive,
    #[error(
        "a part of the 3MF package unpacks to more than {} MiB, or its parts to more than {} GiB \
         in all, more than caditor reads",
        MAX_UNPACKED_PART >> 20,
        crate::read::MAX_FILE_SIZE >> 30
    )]
    PartUnpacksTooLarge,
    #[error(
        "the compressed file unpacks to more than {} GiB, more than caditor reads",
        crate::read::MAX_FILE_SIZE >> 30
    )]
    StepUnpacksTooLarge,
    #[error(
        "the compressed drawing unpacks to more than {} MiB, more than caditor reads from one \
         drawing; split it into smaller drawings",
        MAX_UNPACKED_DRAWING >> 20
    )]
    DrawingUnpacksTooLarge,
    #[error("the drawing is damaged near line {0}")]
    DamagedAt(usize),
    #[error("the drawing is damaged")]
    Damaged,
    #[error("the drawing has no lines, arcs, circles or splines to import")]
    Empty { left_out: Vec<String> },
    #[error(
        "its blocks repeat into more than {MAX_EXPANDED_OBJECTS} objects, more than caditor reads \
         from one drawing"
    )]
    TooManyObjects,
    #[error(
        "its curves hold more than {MAX_DRAWING_POINTS} points in all, more than caditor reads \
         from one drawing"
    )]
    TooDetailed,
    #[error(
        "its splines are more than caditor converts into sketch splines from one drawing; split \
         it into smaller drawings"
    )]
    TooManySplines,
    #[error(
        "its layers, blocks and entities hold more than {MAX_DRAWING_VALUES} values, more than caditor \
         reads from one drawing; split it into smaller drawings"
    )]
    TooManyValues,
    #[error(
        "it holds more than {MAX_DRAWING_ELEMENTS} elements, more than caditor reads from one \
         drawing; split it into smaller drawings"
    )]
    TooManyElements,
    #[error(
        "its elements hold more than {} attributes in all, more than caditor reads from one \
         drawing; split it into smaller drawings",
        xml::Budget::for_elements(MAX_DRAWING_ELEMENTS).attributes
    )]
    TooManyAttributesInAll,
    #[error(
        "its reused elements repeat into more than {MAX_EXPANDED_OBJECTS} objects, more than \
         caditor reads from one drawing"
    )]
    TooManyCopies,
}

pub fn read_dxf(path: &Path, cancel: &CancelToken) -> Result<Drawing, ImportError> {
    let bytes = read_file(path).map_err(|error| ImportError::Reading(ReadFailure::of(&error)))?;

    ensure_going(cancel)?;

    let drawing = interruptible(cancel.interrupt(), || parse_dxf(&bytes))?;

    ensure_going(cancel)?;
    Ok(drawing)
}

pub fn read_drawing(
    path: &Path,
    text_outlines: TextOutlines<'_>,
    cancel: &CancelToken,
) -> Result<Drawing, ImportError> {
    let bytes = read_file(path).map_err(|error| ImportError::Reading(ReadFailure::of(&error)))?;

    ensure_going(cancel)?;

    let named = |extensions: &[&str]| {
        path.extension().is_some_and(|extension| {
            extensions
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
    };
    let is_svg =
        named(&SVG_EXTENSIONS) || (!named(&[DXF_EXTENSION]) && svg::looks_like_svg(&bytes));
    let drawing = if is_svg {
        interruptible(cancel.interrupt(), || parse_svg(&bytes, text_outlines))
    } else {
        interruptible(cancel.interrupt(), || parse_dxf(&bytes))
    }?;

    ensure_going(cancel)?;
    Ok(drawing)
}

pub(crate) fn ensure_going(cancel: &CancelToken) -> Result<(), ImportError> {
    if cancel.is_cancelled() {
        Err(ImportError::Cancelled)
    } else {
        Ok(())
    }
}
