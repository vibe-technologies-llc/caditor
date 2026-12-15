mod annotation;
mod drawing_sheet;
#[cfg(test)]
mod drawing_tests;
mod dxf;
mod figure;
mod gltf;
mod image;
mod nest;
mod obj;
mod outline;
mod pdf;
mod sheet;
mod stl;
mod svg;
#[cfg(test)]
mod tests;
mod three_mf;
pub(crate) mod zip;

use std::{
    fs::{self, File},
    io::{self, BufWriter, Write},
    panic::{self, AssertUnwindSafe},
    path::Path,
    time::SystemTime,
};

use caditor_document::{CancelToken, ModelProperties, ModelProperty, Rgb, ThreadSide};
use caditor_geometry::{Aabb, Point3, Vector3, larger};
use caditor_kernel::{FaceId, Mesh, SamplingTolerance, Solid, TessellationError, interruptible};
use caditor_sketch::Sketch;
use caditor_step::{
    FaceLook, StepBody, StepDetails, StepThread, StepWritten, WriteError, write_step_detailed,
};

pub use self::{
    drawing_sheet::{SheetExported, SheetFormat, SheetView, export_sheet},
    image::{
        ImageExportError, PNG_EXTENSION, PixelRows, PngExportError, RgbaImage, export_png,
        png_bytes,
    },
    sheet::{Annotations, DrawingSheet, Nesting, SheetLayout},
    stl::StlEncoding,
};
use self::{
    figure::{Figure, Layer, Shape},
    sheet::Part,
};
use crate::{
    reason::WriteFailure,
    save::{replace_atomically, write_atomically},
};

const APPLICATION: &str = concat!("caditor ", env!("CARGO_PKG_VERSION"));
const SMALLEST_EXTENT: f64 = 1.0;
const STREAM_BUFFER: usize = 1 << 16;

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum ExportFormat {
    #[default]
    Stl,
    ThreeMf,
    Obj,
    Gltf,
    Step,
}

impl ExportFormat {
    pub const ALL: [Self; 5] = [Self::Stl, Self::ThreeMf, Self::Obj, Self::Gltf, Self::Step];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Stl => "stl",
            Self::ThreeMf => "3mf",
            Self::Obj => "obj",
            Self::Gltf => "glb",
            Self::Step => STEP_EXTENSION,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Stl => "STL",
            Self::ThreeMf => "3MF",
            Self::Obj => "OBJ",
            Self::Gltf => "glTF",
            Self::Step => "STEP",
        }
    }

    pub fn is_mesh(self) -> bool {
        match self {
            Self::Stl | Self::ThreeMf | Self::Obj | Self::Gltf => true,
            Self::Step => false,
        }
    }

    pub fn matches(self, path: &Path) -> bool {
        let accepted: &[&str] = match self {
            Self::Step => &STEP_EXTENSIONS,
            Self::Stl | Self::ThreeMf | Self::Obj | Self::Gltf => &[self.extension()],
        };
        path.extension().is_some_and(|extension| {
            accepted
                .iter()
                .any(|accepted| extension.eq_ignore_ascii_case(accepted))
        })
    }
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum SketchFormat {
    #[default]
    Dxf,
    Svg,
}

impl SketchFormat {
    pub const ALL: [Self; 2] = [Self::Dxf, Self::Svg];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Dxf => "dxf",
            Self::Svg => "svg",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Dxf => "DXF",
            Self::Svg => "SVG",
        }
    }

    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?;
        Self::ALL
            .into_iter()
            .find(|format| extension.eq_ignore_ascii_case(format.extension()))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SketchExported {
    pub sketches: usize,
    pub curves: usize,
    pub points: usize,
    pub construction: usize,
    pub construction_left_out: usize,
    pub dimensions: usize,
    pub too_wide: usize,
}

impl SketchExported {
    fn add(&mut self, other: Self) {
        self.sketches += other.sketches;
        self.curves += other.curves;
        self.points += other.points;
        self.construction += other.construction;
        self.construction_left_out += other.construction_left_out;
        self.dimensions += other.dimensions;
    }

    fn drawn(&self) -> usize {
        self.curves + self.points + self.construction
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Construction {
    #[default]
    LeftOut,
    OnLayer,
}

#[derive(Clone, Copy, Debug)]
pub struct NamedSketch<'a> {
    pub name: &'a str,
    pub sketch: &'a Sketch,
}

pub fn export_sketch(
    path: &Path,
    sketch: &Sketch,
    format: SketchFormat,
    construction: Construction,
    cancel: &CancelToken,
) -> Result<SketchExported, ExportError> {
    let sheet = DrawingSheet {
        construction,
        ..DrawingSheet::default()
    };
    export_sketches(
        path,
        &[NamedSketch { name: "", sketch }],
        format,
        &sheet,
        cancel,
    )
}

pub fn export_sketches(
    path: &Path,
    sketches: &[NamedSketch<'_>],
    format: SketchFormat,
    sheet: &DrawingSheet,
    cancel: &CancelToken,
) -> Result<SketchExported, ExportError> {
    let exported = export_drawing(path, sketches, &[], format, sheet, cancel)?;
    Ok(SketchExported {
        too_wide: exported.too_wide,
        ..exported.sketches
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FaceExported {
    pub faces: usize,
    pub loops: usize,
    pub curves: usize,
    pub approximated: usize,
    pub too_wide: usize,
}

impl FaceExported {
    fn add(&mut self, other: Self) {
        self.faces += other.faces;
        self.loops += other.loops;
        self.curves += other.curves;
        self.approximated += other.approximated;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NamedFace<'a> {
    pub name: &'a str,
    pub solid: &'a Solid,
    pub face: FaceId,
}

pub fn export_face(
    path: &Path,
    solid: &Solid,
    face: FaceId,
    format: SketchFormat,
    cancel: &CancelToken,
) -> Result<FaceExported, ExportError> {
    export_faces(
        path,
        &[NamedFace {
            name: "",
            solid,
            face,
        }],
        format,
        &DrawingSheet::default(),
        cancel,
    )
}

pub fn export_faces(
    path: &Path,
    faces: &[NamedFace<'_>],
    format: SketchFormat,
    sheet: &DrawingSheet,
    cancel: &CancelToken,
) -> Result<FaceExported, ExportError> {
    let exported = export_drawing(path, &[], faces, format, sheet, cancel)?;
    Ok(FaceExported {
        too_wide: exported.too_wide,
        ..exported.faces
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawingExported {
    pub sketches: SketchExported,
    pub faces: FaceExported,
    pub too_wide: usize,
}

pub fn export_drawing(
    path: &Path,
    sketches: &[NamedSketch<'_>],
    faces: &[NamedFace<'_>],
    format: SketchFormat,
    sheet: &DrawingSheet,
    cancel: &CancelToken,
) -> Result<DrawingExported, ExportError> {
    let mut exported = DrawingExported::default();
    let mut drawn = Vec::with_capacity(sketches.len());

    for named in sketches {
        if cancel.is_cancelled() {
            return Err(ExportError::Cancelled);
        }

        let (figure, counted) = Figure::of_sketch(named.sketch, sheet.construction);

        exported.sketches.add(counted);
        drawn.push((named, figure));
    }

    let mut outlines = Vec::with_capacity(faces.len());

    for named in faces {
        if cancel.is_cancelled() {
            return Err(ExportError::Cancelled);
        }

        let outlined = panic::catch_unwind(AssertUnwindSafe(|| {
            outline::face_figure(named.solid, named.face)
        }));
        let (figure, counted) = outlined.unwrap_or_else(|_| {
            log::error!("outlining a face for export panicked");
            Err(ExportError::Encoding)
        })?;

        exported.faces.add(counted);
        outlines.push(Part {
            figure,
            label: named.name.to_owned(),
        });
    }

    if exported.sketches.drawn() == 0 && outlines.is_empty() {
        return Err(ExportError::NoCurves);
    }

    let text_height = sheet::text_height(
        drawn
            .iter()
            .map(|(_, figure)| figure)
            .chain(outlines.iter().map(|part| &part.figure)),
    );
    let mut parts = Vec::with_capacity(drawn.len() + outlines.len());

    for (named, mut figure) in drawn {
        if sheet.annotations == Annotations::Included
            && let Some(bounds) = figure.bounds()
        {
            let dimensions =
                annotation::dimensions(named.sketch, sheet.construction, text_height, bounds);

            exported.sketches.dimensions += dimensions.len();

            for dimension in dimensions {
                figure.push(Layer::Dimensions, Shape::Dimension(Box::new(dimension)));
            }
        }

        parts.push(Part {
            figure,
            label: named.name.to_owned(),
        });
    }

    parts.append(&mut outlines);

    let arranged = sheet::arranged(parts, sheet, text_height, cancel)?;

    exported.too_wide = arranged.too_wide;
    write_figure(path, &arranged.figure, format, cancel)?;
    Ok(exported)
}

fn write_figure(
    path: &Path,
    figure: &Figure,
    format: SketchFormat,
    cancel: &CancelToken,
) -> Result<(), ExportError> {
    let text = match format {
        SketchFormat::Dxf => dxf::encode(figure),
        SketchFormat::Svg => svg::encode(figure)?,
    };

    if cancel.is_cancelled() {
        return Err(ExportError::Cancelled);
    }
    write_atomically(path, text.as_bytes())
        .map_err(|error| ExportError::Writing(WriteFailure::of(&error)))
}

pub const STEP_EXTENSION: &str = "step";
pub const STEP_EXTENSIONS: [&str; 2] = ["step", "stp"];

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum MeshResolution {
    Coarse,
    #[default]
    Standard,
    Fine,
}

impl MeshResolution {
    pub const ALL: [Self; 3] = [Self::Coarse, Self::Standard, Self::Fine];

    pub fn name(self) -> &'static str {
        match self {
            Self::Coarse => "Coarse",
            Self::Standard => "Standard",
            Self::Fine => "Fine",
        }
    }

    fn chord_fraction(self) -> f64 {
        match self {
            Self::Coarse => 5e-4,
            Self::Standard => 1e-4,
            Self::Fine => 2e-5,
        }
    }

    fn angle_degrees(self) -> f64 {
        match self {
            Self::Coarse => 10.0,
            Self::Standard => 3.0,
            Self::Fine => 1.0,
        }
    }

    pub fn tolerance<'a>(self, solids: impl IntoIterator<Item = &'a Solid>) -> SamplingTolerance {
        self.tolerance_within(solids.into_iter().filter_map(Solid::bounding_box))
    }

    pub fn tolerance_within(self, bounds: impl IntoIterator<Item = Aabb>) -> SamplingTolerance {
        let extent = extent(bounds);
        SamplingTolerance::new(
            extent * self.chord_fraction(),
            self.angle_degrees().to_radians(),
        )
        .unwrap_or_else(|| SamplingTolerance::for_extent(extent))
    }
}

fn extent(bounds: impl IntoIterator<Item = Aabb>) -> f64 {
    bounds
        .into_iter()
        .map(|bounds| bounds.diagonal())
        .filter(|diagonal| diagonal.is_finite())
        .fold(SMALLEST_EXTENT, larger)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshOptions<'a> {
    pub resolution: MeshResolution,
    pub stl: StlEncoding,
    pub thumbnail: Option<RgbaImage<'a>>,
}

#[derive(Clone, Copy, Debug)]
pub struct ExportBody<'a> {
    pub name: &'a str,
    pub solid: &'a Solid,
    pub look: Option<Look<'a>>,
    pub group: Option<&'a str>,
    pub threads: &'a [ExportThread],
    pub faces: &'a [ExportFace],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportFace {
    pub face: usize,
    pub colour: Rgb,
    pub opacity: Option<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportThread {
    pub designation: String,
    pub side: ThreadSide,
    pub pitch: f64,
    pub start: Point3,
    pub direction: Vector3,
    pub length: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look<'a> {
    pub colour: Rgb,
    pub opacity: Option<u8>,
    pub material: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Exported {
    pub bodies: usize,
    pub triangles: Option<usize>,
    pub left_out: Vec<ExportError>,
    pub moved: Option<Vector3>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExportError {
    #[error("there are no bodies to export")]
    Empty,
    #[error("the export was cancelled")]
    Cancelled,
    #[error("the sketch has no curves or points to export")]
    NoCurves,
    #[error("the face is curved; only flat faces export as drawings")]
    FaceNotFlat,
    #[error("the face is no longer part of the body")]
    FaceMissing,
    #[error(
        "the body of “{0}” could not be turned into triangles at this resolution; try another \
         resolution"
    )]
    Meshing(String),
    #[error(
        "the body of “{0}” would need more points than caditor meshes at this resolution; try a \
         coarser resolution"
    )]
    TooFine(String),
    #[error("the model has more triangles than the file format can hold; try a coarser resolution")]
    TooLarge,
    #[error("the model could not be converted to the file format")]
    Encoding,
    #[error("{0}")]
    Step(WriteError),
    #[error("{0}")]
    Writing(WriteFailure),
    #[error("the background worker could not start")]
    WorkerUnavailable,
    #[error("caditor ran into an internal error while exporting; try again")]
    Crashed,
}

pub const EXPORTED_PROPERTIES: [ModelProperty; 6] = [
    ModelProperty::Title,
    ModelProperty::PartNumber,
    ModelProperty::Revision,
    ModelProperty::Author,
    ModelProperty::Organisation,
    ModelProperty::Description,
];

fn exported_properties(
    properties: &ModelProperties,
) -> impl Iterator<Item = (ModelProperty, &str)> {
    EXPORTED_PROPERTIES
        .into_iter()
        .map(|property| (property, properties.get(property)))
        .filter(|(_, value)| !value.is_empty())
}

pub fn export_bodies(
    path: &Path,
    format: ExportFormat,
    options: &MeshOptions<'_>,
    bodies: &[ExportBody<'_>],
    properties: &ModelProperties,
    cancel: &CancelToken,
) -> Result<Exported, ExportError> {
    if bodies.is_empty() {
        return Err(ExportError::Empty);
    }

    if !format.is_mesh() {
        return export_step(path, bodies, properties, cancel);
    }

    let tolerance = options
        .resolution
        .tolerance(bodies.iter().map(|body| body.solid));
    let (meshes, left_out) = tessellate_all(bodies, cancel, |body| {
        MeshBody::tessellate(body, &tolerance, cancel)
    })?;

    if cancel.is_cancelled() {
        return Err(ExportError::Cancelled);
    }

    let exported = |moved| Exported {
        bodies: meshes.len(),
        triangles: Some(meshes.iter().map(|mesh| mesh.triangles.len()).sum()),
        left_out: left_out.clone(),
        moved,
    };

    if format == ExportFormat::Stl {
        let moved = match options.stl {
            StlEncoding::Binary => stl::offset(&meshes),
            StlEncoding::Text => None,
        };

        write_streamed(path, |out| match options.stl {
            StlEncoding::Binary => stl::write_binary(out, &meshes, moved, cancel),
            StlEncoding::Text => stl::write_text(out, &meshes, cancel),
        })?;
        return Ok(exported(moved));
    }

    if format == ExportFormat::ThreeMf {
        let thumbnail = options
            .thumbnail
            .and_then(|image| match image::encode_png(image) {
                Ok(png) => Some(png),

                Err(error) => {
                    log::warn!("the 3MF thumbnail was left out: {error}");
                    None
                }
            });

        write_streamed(path, |out| {
            three_mf::write(out, &meshes, properties, thumbnail.as_deref(), cancel)
        })?;
        return Ok(exported(None));
    }

    let library = (format == ExportFormat::Obj)
        .then(|| obj::Library::beside(path, &meshes))
        .flatten();
    let contents = encode(format, &meshes, library.as_ref(), properties)?;
    let materials = match library {
        Some(library) => Some((library.path, obj::encode_library(&meshes)?)),
        None => None,
    };

    if cancel.is_cancelled() {
        return Err(ExportError::Cancelled);
    }

    let Some((library, materials)) = materials else {
        write_atomically(path, &contents).map_err(writing)?;
        return Ok(exported(None));
    };
    let previous = previous_contents(&library).map_err(writing)?;

    write_atomically(&library, &materials).map_err(writing)?;

    if let Err(error) = write_atomically(path, &contents) {
        restore_contents(&library, previous);
        return Err(writing(error));
    }
    Ok(exported(None))
}

fn previous_contents(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn restore_contents(path: &Path, previous: Option<Vec<u8>>) {
    let restored = match previous {
        Some(bytes) => write_atomically(path, &bytes),
        None => fs::remove_file(path),
    };

    if let Err(error) = restored {
        log::warn!(
            "the previous material library {} could not be put back: {error}",
            path.display()
        );
    }
}

fn writing(error: io::Error) -> ExportError {
    ExportError::Writing(WriteFailure::of(&error))
}

fn write_streamed(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<&mut File>) -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    let mut failure = None;

    let written = replace_atomically(path, |file| {
        let mut out = BufWriter::with_capacity(STREAM_BUFFER, file);
        match write(&mut out) {
            Ok(()) => out.flush(),

            Err(error) => {
                failure = Some(error);
                Err(io::Error::from(io::ErrorKind::Interrupted))
            }
        }
    });
    match (failure, written) {
        (Some(error), _) => Err(error),
        (None, Err(error)) => Err(writing(error)),
        (None, Ok(())) => Ok(()),
    }
}

fn tessellate_all<'a>(
    bodies: &[ExportBody<'a>],
    cancel: &CancelToken,
    tessellate: impl Fn(&ExportBody<'a>) -> Result<MeshBody<'a>, ExportError>,
) -> Result<(Vec<MeshBody<'a>>, Vec<ExportError>), ExportError> {
    let mut meshes = Vec::with_capacity(bodies.len());
    let mut left_out = Vec::new();

    for body in bodies {
        if cancel.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        match tessellate(body) {
            Ok(mesh) => meshes.push(mesh),
            Err(ExportError::Cancelled) => return Err(ExportError::Cancelled),
            Err(error) => left_out.push(error),
        }
    }
    match left_out.first() {
        Some(error) if meshes.is_empty() => Err(error.clone()),
        _ => Ok((meshes, left_out)),
    }
}

fn export_step(
    path: &Path,
    bodies: &[ExportBody<'_>],
    properties: &ModelProperties,
    cancel: &CancelToken,
) -> Result<Exported, ExportError> {
    let step_threads: Vec<Vec<StepThread<'_>>> = bodies
        .iter()
        .map(|body| {
            body.threads
                .iter()
                .map(|thread| StepThread {
                    designation: &thread.designation,
                    start: thread.start,
                    direction: thread.direction,
                    length: thread.length,
                })
                .collect()
        })
        .collect();
    let step_faces: Vec<Vec<FaceLook>> = bodies
        .iter()
        .map(|body| {
            body.faces
                .iter()
                .map(|face| FaceLook {
                    face: face.face,
                    colour: Some([face.colour.red, face.colour.green, face.colour.blue]),
                    opacity: face.opacity,
                    finish: None,
                })
                .collect()
        })
        .collect();

    let step_bodies: Vec<StepBody<'_>> = bodies
        .iter()
        .zip(&step_threads)
        .zip(&step_faces)
        .map(|((body, threads), faces)| StepBody {
            name: body.name,
            solid: body.solid,
            colour: body
                .look
                .map(|look| [look.colour.red, look.colour.green, look.colour.blue]),
            opacity: body.look.and_then(|look| look.opacity),
            layer: body.group,
            threads,
            faces,
        })
        .collect();
    let model_name = path
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    let details = StepDetails {
        title: &properties.title,
        part_number: &properties.part_number,
        revision: &properties.revision,
        description: &properties.description,
        author: &properties.author,
        organisation: &properties.organisation,
    };

    let written = panic::catch_unwind(AssertUnwindSafe(|| {
        interruptible(cancel.interrupt(), || {
            write_step_detailed(&step_bodies, &model_name, &details, SystemTime::now())
        })
    }));
    let StepWritten { text, left_out } = match written {
        Ok(Err(_)) if cancel.is_cancelled() => return Err(ExportError::Cancelled),
        Ok(Ok(written)) => written,
        Ok(Err(WriteError::Empty)) => return Err(ExportError::Empty),
        Ok(Err(error)) => return Err(ExportError::Step(error)),

        Err(_) => {
            log::error!("writing STEP panicked");
            return Err(ExportError::Encoding);
        }
    };

    if cancel.is_cancelled() {
        return Err(ExportError::Cancelled);
    }

    write_atomically(path, text.as_bytes())
        .map_err(|error| ExportError::Writing(WriteFailure::of(&error)))?;
    Ok(Exported {
        bodies: bodies.len() - left_out.len(),
        triangles: None,
        left_out: left_out
            .into_iter()
            .map(|(_, error)| ExportError::Step(error))
            .collect(),
        moved: None,
    })
}

fn encode(
    format: ExportFormat,
    bodies: &[MeshBody<'_>],
    library: Option<&obj::Library>,
    properties: &ModelProperties,
) -> Result<Vec<u8>, ExportError> {
    match format {
        ExportFormat::Stl | ExportFormat::ThreeMf | ExportFormat::Step => {
            Err(ExportError::Encoding)
        }

        ExportFormat::Obj => obj::encode(bodies, library, properties),
        ExportFormat::Gltf => gltf::encode(bodies, properties),
    }
}

#[derive(Clone, Debug, PartialEq)]
struct MeshBody<'a> {
    name: &'a str,
    look: Option<Look<'a>>,
    threads: &'a [ExportThread],
    positions: Vec<Point3>,
    triangles: Vec<[u32; 3]>,
}

impl<'a> MeshBody<'a> {
    fn tessellate(
        body: &ExportBody<'a>,
        tolerance: &SamplingTolerance,
        cancel: &CancelToken,
    ) -> Result<Self, ExportError> {
        let meshing = ExportError::Meshing(body.name.to_owned());
        let tessellated = panic::catch_unwind(AssertUnwindSafe(|| {
            interruptible(cancel.interrupt(), || body.solid.tessellate(tolerance))
        }));
        match tessellated {
            Ok(Ok(mesh)) => Self::compact(body.name, &mesh)
                .map(|compacted| Self {
                    look: body.look,
                    threads: body.threads,
                    ..compacted
                })
                .ok_or(meshing),
            Ok(Err(TessellationError::Cancelled(_))) => Err(ExportError::Cancelled),
            Ok(Err(TessellationError::TooLarge)) => Err(ExportError::TooFine(body.name.to_owned())),

            Ok(Err(error)) => {
                log::warn!("exporting {} failed: {error}", body.name);
                Err(meshing)
            }

            Err(_) => {
                log::error!("meshing {} for export panicked", body.name);
                Err(meshing)
            }
        }
    }

    fn compact(name: &'a str, mesh: &Mesh) -> Option<Self> {
        let mut remap = vec![None; mesh.positions().len()];
        let mut positions = Vec::new();
        let mut triangles = Vec::new();

        for triangle in mesh.position_triangles() {
            let [a, b, c] = triangle;

            if a == b || b == c || c == a {
                continue;
            }

            let mut compacted = [0; 3];

            for (slot, index) in compacted.iter_mut().zip(triangle) {
                let entry = remap.get_mut(index as usize)?;

                *slot = match *entry {
                    Some(existing) => existing,

                    None => {
                        let next = u32::try_from(positions.len()).ok()?;

                        positions.push(mesh.position(index)?);
                        *entry = Some(next);
                        next
                    }
                };
            }

            triangles.push(compacted);
        }
        Some(Self {
            name,
            look: None,
            threads: &[],
            positions,
            triangles,
        })
    }

    fn corners(&self) -> impl Iterator<Item = [Point3; 3]> + '_ {
        self.triangles.iter().filter_map(|triangle| {
            let [a, b, c] = triangle.map(|index| self.positions.get(index as usize).copied());
            Some([a?, b?, c?])
        })
    }
}
