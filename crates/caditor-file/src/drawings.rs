use std::collections::{BTreeMap, BTreeSet};

use caditor_document::{
    AlignedSection, AnnotationId, ArmTurn, AuxiliaryView, AxisPlace, CentreMark, CentreTarget,
    CutHalf, DEFAULT_ARM_ANGLE, DEFAULT_DIMENSION_DECIMALS, DetailParent, DetailScale, DetailView,
    DimensionDirection, DimensionMeasure, DimensionSet, DimensionSetKind, DimensionTolerance,
    Document, Drawing, DrawingCallout, DrawingDimension, DrawingId, DrawingNote, DrawingRevision,
    DrawingScale, Drawings, DrawnView, EdgePoint, EdgeSpot, FIRST_UNSTORABLE_ID, FeatureId,
    HalfSection, IsoFit, MAX_ANNOTATIONS, MAX_AUXILIARY_VIEWS, MAX_DETAIL_EXTENT, MAX_DETAIL_VIEWS,
    MAX_DIMENSION_DECIMALS, MAX_DIMENSION_SET_MEMBERS, MAX_DRAWING_BODIES, MAX_DRAWING_NAME_CHARS,
    MAX_DRAWINGS, MAX_NOTE_CHARS, MAX_REVISIONS, MAX_SECTION_OFFSET, MAX_SECTION_STEPS,
    MAX_SECTION_VIEWS, MAX_TEXT_OFFSET, MAX_VIEW_PLACE, MIN_DETAIL_RADIUS, MIN_STEP_SPACING,
    NoteLeader, Projection, RevisionField, ScaleRatio, SectionExtent, SectionPlace, SectionPlane,
    SectionStep, SectionView, SetAxis, SheetOrientation, SheetSize, StandardView, SymmetryAxis,
    VIEW_LETTERS, ViewCrop, drawing_name, note_text, usable_arm_angle,
};
use caditor_expression::{EvalError, Expression, ParameterId};
use caditor_geometry::Point2;
use caditor_kernel::{EdgeName, FaceName};
use serde::{Deserialize, Serialize};

use crate::format::{
    AttachmentRecord, Lenient, attachment_record, hex, restore_attachment, restore_digest,
};

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub(crate) struct DrawingsRecord {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drawings: Vec<Lenient<DrawingRecord>>,
    #[serde(default)]
    pub next_id: u64,
}

fn shown() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct DrawingRecord {
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: String,
    #[serde(default)]
    pub orientation: String,
    #[serde(default)]
    pub projection: String,
    #[serde(default = "fit")]
    pub scale: Lenient<ScaleRecord>,
    #[serde(default)]
    pub views: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<u64>,
    #[serde(default = "shown")]
    pub hidden_lines: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<Lenient<SectionRecord>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<Lenient<DetailRecord>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auxiliaries: Vec<Lenient<AuxiliaryRecord>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<Lenient<PositionRecord>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crops: Vec<Lenient<CropRecord>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dimensions: Vec<Lenient<DimensionRecord>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Lenient<NoteRecord>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub centres: Vec<Lenient<CentreRecord>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub callouts: Vec<Lenient<CalloutRecord>>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub next_annotation: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revisions: Vec<Lenient<RevisionRecord>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dimension_sets: Vec<Lenient<DimensionSetRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct DimensionSetRecord {
    pub id: u64,
    pub view: Lenient<ViewKeyRecord>,
    pub kind: String,
    #[serde(default)]
    pub axis: String,
    pub origin: EdgePointRecord,
    #[serde(default)]
    pub members: Vec<Lenient<EdgePointRecord>>,
    pub place: [f64; 2],
    #[serde(default = "default_decimals")]
    pub decimals: u8,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct RevisionRecord {
    pub mark: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub date: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub approved: String,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

fn is_nothing(value: &f64) -> bool {
    *value == 0.0
}

fn default_decimals() -> u8 {
    DEFAULT_DIMENSION_DECIMALS
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct DimensionRecord {
    pub id: u64,
    pub view: Lenient<ViewKeyRecord>,
    pub measure: Lenient<MeasureRecord>,
    pub place: [f64; 2],
    #[serde(default = "default_decimals")]
    pub decimals: u8,
    #[serde(default, skip_serializing_if = "is_nothing")]
    pub text_offset: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<Lenient<ToleranceRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ToleranceRecord {
    Symmetric(f64),
    Deviations {
        upper: f64,
        lower: f64,
    },
    Limits {
        upper: f64,
        lower: f64,
    },
    Fit {
        fit: String,
        #[serde(default)]
        deviations: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CentreRecord {
    pub id: u64,
    pub view: Lenient<ViewKeyRecord>,
    pub target: Lenient<CentreTargetRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CentreTargetRecord {
    Circle(String),
    Cylinder(String),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CalloutRecord {
    pub id: u64,
    pub view: Lenient<ViewKeyRecord>,
    pub feature: u64,
    pub edge: String,
    pub at: [f64; 2],
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct EdgePointRecord {
    pub edge: String,
    pub spot: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MeasureRecord {
    Linear {
        from: EdgePointRecord,
        to: EdgePointRecord,
        direction: String,
    },
    Parallel {
        first: String,
        second: String,
    },
    Radius(String),
    Diameter(String),
    Angle {
        first: String,
        second: String,
    },
    CylinderDiameter(String),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct NoteRecord {
    pub id: u64,
    pub text: String,
    pub at: [f64; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader: Option<Lenient<LeaderRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct LeaderRecord {
    pub view: Lenient<ViewKeyRecord>,
    pub edge: String,
}

fn edge_point_record(point: EdgePoint) -> EdgePointRecord {
    EdgePointRecord {
        edge: hex(point.edge.digest()),
        spot: point.spot.key().to_owned(),
    }
}

fn measure_record(measure: &DimensionMeasure) -> MeasureRecord {
    let name = |edge: EdgeName| hex(edge.digest());
    match *measure {
        DimensionMeasure::Linear {
            from,
            to,
            direction,
        } => MeasureRecord::Linear {
            from: edge_point_record(from),
            to: edge_point_record(to),
            direction: direction.key().to_owned(),
        },
        DimensionMeasure::Parallel { first, second } => MeasureRecord::Parallel {
            first: name(first),
            second: name(second),
        },
        DimensionMeasure::Radius(edge) => MeasureRecord::Radius(name(edge)),
        DimensionMeasure::Diameter(edge) => MeasureRecord::Diameter(name(edge)),
        DimensionMeasure::Angle { first, second } => MeasureRecord::Angle {
            first: name(first),
            second: name(second),
        },

        DimensionMeasure::CylinderDiameter(face) => {
            MeasureRecord::CylinderDiameter(hex(face.digest()))
        }
    }
}

fn tolerance_record(tolerance: DimensionTolerance) -> ToleranceRecord {
    match tolerance {
        DimensionTolerance::Symmetric(deviation) => ToleranceRecord::Symmetric(deviation),

        DimensionTolerance::Deviations { upper, lower } => {
            ToleranceRecord::Deviations { upper, lower }
        }

        DimensionTolerance::Limits { upper, lower } => ToleranceRecord::Limits { upper, lower },
        DimensionTolerance::Fit { fit, deviations } => ToleranceRecord::Fit {
            fit: fit.code(),
            deviations,
        },
    }
}

fn dimension_record(dimension: &DrawingDimension) -> DimensionRecord {
    DimensionRecord {
        id: dimension.id.raw(),
        view: Lenient::Read(view_key_record(dimension.view)),
        measure: Lenient::Read(measure_record(&dimension.measure)),
        place: [dimension.place.x, dimension.place.y],
        decimals: dimension.decimals,
        text_offset: dimension.text_offset,
        tolerance: dimension
            .tolerance
            .map(|tolerance| Lenient::Read(tolerance_record(tolerance))),
    }
}

fn dimension_set_record(set: &DimensionSet) -> DimensionSetRecord {
    DimensionSetRecord {
        id: set.id.raw(),
        view: Lenient::Read(view_key_record(set.view)),
        kind: set.kind.key().to_owned(),
        axis: set.axis.key().to_owned(),
        origin: edge_point_record(set.origin),
        members: set
            .members
            .iter()
            .map(|member| Lenient::Read(edge_point_record(*member)))
            .collect(),
        place: [set.place.x, set.place.y],
        decimals: set.decimals,
    }
}

fn centre_record(centre: &CentreMark) -> CentreRecord {
    CentreRecord {
        id: centre.id.raw(),
        view: Lenient::Read(view_key_record(centre.view)),
        target: Lenient::Read(match centre.target {
            CentreTarget::Circle(edge) => CentreTargetRecord::Circle(hex(edge.digest())),
            CentreTarget::Cylinder(face) => CentreTargetRecord::Cylinder(hex(face.digest())),
        }),
    }
}

fn callout_record(callout: &DrawingCallout) -> CalloutRecord {
    CalloutRecord {
        id: callout.id.raw(),
        view: Lenient::Read(view_key_record(callout.view)),
        feature: callout.feature.raw(),
        edge: hex(callout.edge.digest()),
        at: [callout.at.x, callout.at.y],
    }
}

fn note_record(note: &DrawingNote) -> NoteRecord {
    NoteRecord {
        id: note.id.raw(),
        text: note.text.clone(),
        at: [note.at.x, note.at.y],
        leader: note.leader.map(|leader| {
            Lenient::Read(LeaderRecord {
                view: Lenient::Read(view_key_record(leader.view)),
                edge: hex(leader.edge.digest()),
            })
        }),
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct PositionRecord {
    pub view: Lenient<ViewKeyRecord>,
    pub at: [f64; 2],
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct CropRecord {
    pub view: Lenient<ViewKeyRecord>,
    pub min: [f64; 2],
    pub max: [f64; 2],
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ViewKeyRecord {
    Standard(String),
    Section(String),
    Detail(String),
    Auxiliary(String),
}

fn view_key_record(view: DrawnView) -> ViewKeyRecord {
    match view {
        DrawnView::Standard(standard) => ViewKeyRecord::Standard(standard.key().to_owned()),
        DrawnView::Section(letter) => ViewKeyRecord::Section(letter.to_string()),
        DrawnView::Detail(letter) => ViewKeyRecord::Detail(letter.to_string()),
        DrawnView::Auxiliary(letter) => ViewKeyRecord::Auxiliary(letter.to_string()),
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct AuxiliaryRecord {
    pub letter: String,
    #[serde(default)]
    pub parent: String,
    pub face: Lenient<AttachmentRecord>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
}

fn auxiliary_record(auxiliary: &AuxiliaryView) -> AuxiliaryRecord {
    AuxiliaryRecord {
        letter: auxiliary.letter.to_string(),
        parent: auxiliary.parent.key().to_owned(),
        face: Lenient::Read(attachment_record(&auxiliary.face)),
        partial: auxiliary.partial,
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct DetailRecord {
    pub letter: String,
    pub parent: Lenient<ParentRecord>,
    #[serde(default)]
    pub centre: [f64; 2],
    #[serde(default)]
    pub radius: f64,
    #[serde(default = "enlarged")]
    pub scale: Lenient<DetailScaleRecord>,
}

fn enlarged() -> Lenient<DetailScaleRecord> {
    Lenient::Read(DetailScaleRecord::Enlarged)
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ParentRecord {
    Standard(String),
    Section(String),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DetailScaleRecord {
    Enlarged,
    Ratio { sheet: u32, model: u32 },
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct SectionRecord {
    pub letter: String,
    #[serde(default)]
    pub parent: String,
    #[serde(default)]
    pub plane: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datum: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<Lenient<AttachmentRecord>>,
    #[serde(default = "centre")]
    pub place: Lenient<PlaceRecord>,
    #[serde(default)]
    pub reversed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub half: Option<Lenient<HalfRecord>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Lenient<StepRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aligned: Option<Lenient<AlignedRecord>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct AlignedRecord {
    #[serde(default)]
    pub arm: String,
    #[serde(default)]
    pub turn: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<Lenient<AngleRecord>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AngleRecord {
    Degrees(f64),
    Expression(String),
}

fn aligned_record(aligned: &AlignedSection) -> AlignedRecord {
    let plain = aligned
        .angle
        .evaluate(&|_| Err(EvalError::ParameterMissing))
        .ok()
        .map(|quantity| quantity.value)
        .filter(|value| aligned.angle == Expression::number(*value));

    AlignedRecord {
        arm: aligned.arm.key().to_owned(),
        turn: aligned.turn.key().to_owned(),
        angle: Some(Lenient::Read(match plain {
            Some(degrees) => AngleRecord::Degrees(degrees),
            None => AngleRecord::Expression(aligned.angle.to_stored_text()),
        })),
        at: match aligned.through {
            AxisPlace::Centre => None,
            AxisPlace::At(at) => Some(at),
        },
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct StepRecord {
    pub at: f64,
    pub offset: Lenient<PlaceRecord>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct HalfRecord {
    #[serde(default)]
    pub axis: String,
    #[serde(default)]
    pub cut: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
}

fn half_record(half: HalfSection) -> HalfRecord {
    HalfRecord {
        axis: half.axis.key().to_owned(),
        cut: half.cut.key().to_owned(),
        at: match half.through {
            AxisPlace::Centre => None,
            AxisPlace::At(at) => Some(at),
        },
    }
}

fn centre() -> Lenient<PlaceRecord> {
    Lenient::Read(PlaceRecord::Centre)
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlaceRecord {
    Centre,
    Offset(f64),
    Expression(String),
}

fn place_record(offset: &Expression) -> PlaceRecord {
    let plain = offset
        .evaluate(&|_| Err(EvalError::ParameterMissing))
        .ok()
        .map(|quantity| quantity.value)
        .filter(|value| *offset == Expression::number(*value));
    match plain {
        Some(value) => PlaceRecord::Offset(value),
        None => PlaceRecord::Expression(offset.to_stored_text()),
    }
}

fn section_record(section: &SectionView) -> SectionRecord {
    SectionRecord {
        letter: section.letter.to_string(),
        parent: section.parent.key().to_owned(),
        plane: section.plane.key().to_owned(),
        datum: section.plane.datum().map(FeatureId::raw),
        face: section
            .plane
            .face()
            .map(|face| Lenient::Read(attachment_record(face))),
        place: Lenient::Read(match &section.place {
            SectionPlace::Centre => PlaceRecord::Centre,
            SectionPlace::Offset(offset) => place_record(offset),
        }),
        reversed: section.reversed,
        half: section
            .extent
            .half()
            .map(|half| Lenient::Read(half_record(half))),
        steps: section
            .extent
            .steps()
            .iter()
            .map(|step| {
                Lenient::Read(StepRecord {
                    at: step.at,
                    offset: Lenient::Read(place_record(&step.offset)),
                })
            })
            .collect(),
        aligned: section
            .extent
            .aligned()
            .map(|aligned| Lenient::Read(aligned_record(aligned))),
    }
}

fn detail_record(detail: &DetailView) -> DetailRecord {
    DetailRecord {
        letter: detail.letter.to_string(),
        parent: Lenient::Read(match detail.parent {
            DetailParent::Standard(view) => ParentRecord::Standard(view.key().to_owned()),
            DetailParent::Section(letter) => ParentRecord::Section(letter.to_string()),
        }),
        centre: [detail.centre.x, detail.centre.y],
        radius: detail.radius,
        scale: Lenient::Read(match detail.scale {
            DetailScale::Enlarged => DetailScaleRecord::Enlarged,
            DetailScale::Ratio(ratio) => DetailScaleRecord::Ratio {
                sheet: ratio.sheet,
                model: ratio.model,
            },
        }),
    }
}

fn fit() -> Lenient<ScaleRecord> {
    Lenient::Read(ScaleRecord::Fit)
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScaleRecord {
    Fit,
    Ratio { sheet: u32, model: u32 },
}

fn drawing_record(drawing: &Drawing) -> DrawingRecord {
    DrawingRecord {
        id: drawing.id.raw(),
        name: drawing.name.clone(),
        size: drawing.size.key().to_owned(),
        orientation: drawing.orientation.key().to_owned(),
        projection: drawing.projection.key().to_owned(),
        scale: Lenient::Read(match drawing.scale {
            DrawingScale::Fit => ScaleRecord::Fit,
            DrawingScale::Ratio(ratio) => ScaleRecord::Ratio {
                sheet: ratio.sheet,
                model: ratio.model,
            },
        }),
        views: drawing
            .views
            .iter()
            .map(|view| view.key().to_owned())
            .collect(),
        bodies: drawing.bodies.iter().map(|body| body.raw()).collect(),
        hidden_lines: drawing.hidden_lines,
        sections: drawing
            .sections
            .iter()
            .map(|section| Lenient::Read(section_record(section)))
            .collect(),
        details: drawing
            .details
            .iter()
            .map(|detail| Lenient::Read(detail_record(detail)))
            .collect(),
        auxiliaries: drawing
            .auxiliaries
            .iter()
            .map(|auxiliary| Lenient::Read(auxiliary_record(auxiliary)))
            .collect(),
        positions: drawing
            .positions
            .iter()
            .map(|(view, at)| {
                Lenient::Read(PositionRecord {
                    view: Lenient::Read(view_key_record(*view)),
                    at: [at.x, at.y],
                })
            })
            .collect(),
        crops: drawing
            .crops
            .iter()
            .map(|(view, crop)| {
                Lenient::Read(CropRecord {
                    view: Lenient::Read(view_key_record(*view)),
                    min: [crop.min.x, crop.min.y],
                    max: [crop.max.x, crop.max.y],
                })
            })
            .collect(),
        dimensions: drawing
            .dimensions
            .iter()
            .map(|dimension| Lenient::Read(dimension_record(dimension)))
            .collect(),
        notes: drawing
            .notes
            .iter()
            .map(|note| Lenient::Read(note_record(note)))
            .collect(),
        centres: drawing
            .centres
            .iter()
            .map(|centre| Lenient::Read(centre_record(centre)))
            .collect(),
        callouts: drawing
            .callouts
            .iter()
            .map(|callout| Lenient::Read(callout_record(callout)))
            .collect(),
        next_annotation: drawing.next_annotation,
        revisions: drawing
            .revisions
            .iter()
            .map(|revision| {
                Lenient::Read(RevisionRecord {
                    mark: revision.mark.clone(),
                    description: revision.description.clone(),
                    date: revision.date.clone(),
                    approved: revision.approved.clone(),
                })
            })
            .collect(),
        dimension_sets: drawing
            .dimension_sets
            .iter()
            .map(|set| Lenient::Read(dimension_set_record(set)))
            .collect(),
    }
}

pub(crate) fn drawings_record_of(drawings: &Drawings) -> DrawingsRecord {
    DrawingsRecord {
        drawings: drawings
            .drawings
            .iter()
            .map(|drawing| Lenient::Read(drawing_record(drawing)))
            .collect(),
        next_id: drawings.next_id,
    }
}

pub(crate) fn drawings_record(document: &Document) -> Option<DrawingsRecord> {
    let drawings = document.drawings();
    (!drawings.is_empty()).then(|| drawings_record_of(drawings))
}

fn fitting_name(name: &str, taken: &Drawings, issues: &mut Vec<String>) -> String {
    let mut name = drawing_name(name);

    if name.is_empty() {
        let numbered = taken.unused_name();

        issues.push(format!(
            "A drawing had no name, so it is called “{numbered}”."
        ));
        return numbered;
    }

    if name.chars().count() > MAX_DRAWING_NAME_CHARS {
        name = name
            .chars()
            .take(MAX_DRAWING_NAME_CHARS)
            .collect::<String>()
            .trim_end()
            .to_owned();
        issues.push(format!(
            "The name of the drawing “{name}” was longer than {MAX_DRAWING_NAME_CHARS} \
             characters, so its end was cut off."
        ));
    }

    if !taken.is_taken(&name, None) {
        return name;
    }

    let room = MAX_DRAWING_NAME_CHARS - 6;
    let base: String = name.chars().take(room).collect();
    let numbered = (2..)
        .map(|number| format!("{base} {number}"))
        .find(|candidate| !taken.is_taken(candidate, None))
        .unwrap_or_else(|| name.clone());

    issues.push(format!(
        "Two drawings were called “{name}”, so one is called “{numbered}”."
    ));
    numbered
}

fn understood<T: Copy + Default>(
    key: &str,
    read: impl Fn(&str) -> Option<T>,
    what: &str,
    name: &str,
    shown_as: impl Fn(T) -> &'static str,
    issues: &mut Vec<String>,
) -> T {
    read(key).unwrap_or_else(|| {
        let fallback = T::default();

        issues.push(format!(
            "The {what} of the drawing “{name}” was not understood, so it is {}.",
            shown_as(fallback)
        ));
        fallback
    })
}

fn restored_scale(
    record: &Lenient<ScaleRecord>,
    name: &str,
    issues: &mut Vec<String>,
) -> DrawingScale {
    let ratio = match record {
        Lenient::Read(ScaleRecord::Fit) => return DrawingScale::Fit,
        Lenient::Read(ScaleRecord::Ratio { sheet, model }) => ScaleRatio::new(*sheet, *model),

        Lenient::Unreadable(_) => {
            issues.push(format!(
                "The scale of the drawing “{name}” was not understood, so it fits the sheet."
            ));
            return DrawingScale::Fit;
        }
    };

    if ratio.is_usable() {
        return DrawingScale::Ratio(ratio);
    }

    issues.push(format!(
        "The scale {} of the drawing “{name}” cannot be used, so it fits the sheet.",
        ratio.label()
    ));
    DrawingScale::Fit
}

fn restored_views(keys: &[String], name: &str, issues: &mut Vec<String>) -> BTreeSet<StandardView> {
    let views: BTreeSet<StandardView> = keys
        .iter()
        .filter_map(|key| StandardView::from_key(key))
        .collect();
    let unknown = keys
        .iter()
        .filter(|key| StandardView::from_key(key).is_none())
        .count();

    if unknown > 0 {
        issues.push(format!(
            "{unknown} views of the drawing “{name}” were not understood, so they were left out."
        ));
    }
    views
}

fn restored_bodies(raws: &[u64], name: &str, issues: &mut Vec<String>) -> Vec<FeatureId> {
    let mut bodies: Vec<FeatureId> = raws
        .iter()
        .map(|raw| FeatureId::from_raw(*raw))
        .filter(|body| body.maker().raw() < FIRST_UNSTORABLE_ID)
        .collect();

    if bodies.len() < raws.len() {
        issues.push(format!(
            "Some bodies chosen for the drawing “{name}” could not be read, so they were left out."
        ));
    }

    if bodies.len() > MAX_DRAWING_BODIES {
        bodies.truncate(MAX_DRAWING_BODIES);
        issues.push(format!(
            "A drawing shows at most {MAX_DRAWING_BODIES} chosen bodies, so the rest of those \
             chosen for “{name}” were left out."
        ));
    }
    bodies
}

fn view_letter(record: &str, taken: impl Fn(char) -> bool) -> Option<char> {
    let mut characters = record.chars();

    let letter = characters
        .next()
        .filter(|_| characters.next().is_none())
        .filter(|letter| VIEW_LETTERS.contains(letter))
        .filter(|letter| !taken(*letter));
    letter.or_else(|| VIEW_LETTERS.into_iter().find(|letter| !taken(*letter)))
}

fn restored_place(
    record: &Lenient<PlaceRecord>,
    label: &str,
    exists: &dyn Fn(ParameterId) -> bool,
    issues: &mut Vec<String>,
) -> SectionPlace {
    match record {
        Lenient::Read(PlaceRecord::Centre) => SectionPlace::Centre,

        Lenient::Read(PlaceRecord::Offset(offset))
            if offset.is_finite() && offset.abs() <= MAX_SECTION_OFFSET =>
        {
            SectionPlace::offset(*offset)
        }

        Lenient::Read(PlaceRecord::Expression(text)) => {
            match Expression::parse_stored(text)
                .ok()
                .filter(|offset| offset.parameters().into_iter().all(exists))
            {
                Some(offset) => SectionPlace::Offset(offset),

                None => {
                    issues.push(format!(
                        "Where section {label} cuts could not be read or names a parameter the \
                         model no longer has, so it cuts through the middle of the bodies."
                    ));
                    SectionPlace::Centre
                }
            }
        }

        _ => {
            issues.push(format!(
                "Where section {label} cuts was not understood, so it cuts through the middle of \
                 the bodies."
            ));
            SectionPlace::Centre
        }
    }
}

fn restored_offset(
    record: &Lenient<PlaceRecord>,
    exists: &dyn Fn(ParameterId) -> bool,
) -> Option<Expression> {
    match record {
        Lenient::Read(PlaceRecord::Offset(offset))
            if offset.is_finite() && offset.abs() <= MAX_SECTION_OFFSET =>
        {
            Some(Expression::number(*offset))
        }

        Lenient::Read(PlaceRecord::Expression(text)) => Expression::parse_stored(text)
            .ok()
            .filter(|offset| offset.parameters().into_iter().all(exists)),
        _ => None,
    }
}

fn restored_step(
    record: &Lenient<StepRecord>,
    exists: &dyn Fn(ParameterId) -> bool,
) -> Option<SectionStep> {
    let Lenient::Read(record) = record else {
        return None;
    };
    let usable = record.at.is_finite() && record.at.abs() <= MAX_DETAIL_EXTENT;

    usable
        .then(|| restored_offset(&record.offset, exists))
        .flatten()
        .map(|offset| SectionStep {
            at: record.at,
            offset,
        })
}

fn restored_steps(
    records: &[Lenient<StepRecord>],
    label: &str,
    exists: &dyn Fn(ParameterId) -> bool,
    issues: &mut Vec<String>,
) -> SectionExtent {
    let mut steps: Vec<SectionStep> = Vec::new();
    let mut lost = 0_usize;

    for record in records {
        let follows = |step: &SectionStep| {
            steps.len() < MAX_SECTION_STEPS
                && steps
                    .last()
                    .is_none_or(|last| step.at - last.at >= MIN_STEP_SPACING)
        };

        match restored_step(record, exists).filter(follows) {
            Some(step) => steps.push(step),
            None => lost += 1,
        }
    }

    match lost {
        0 => {}
        1 => issues.push(format!(
            "A step of section {label} could not be read or did not lie past the one before, so \
             it was left out."
        )),
        _ => issues.push(format!(
            "{lost} steps of section {label} could not be read or did not lie past the one \
             before, so they were left out."
        )),
    }

    if steps.is_empty() {
        issues.push(format!(
            "Section {label} has no step left, so it is a full section."
        ));
        return SectionExtent::Full;
    }
    SectionExtent::Stepped(steps)
}

fn restored_angle(
    record: Option<&Lenient<AngleRecord>>,
    exists: &dyn Fn(ParameterId) -> bool,
) -> Option<Expression> {
    let angle = match record? {
        Lenient::Read(AngleRecord::Degrees(degrees)) => Expression::number(*degrees),
        Lenient::Read(AngleRecord::Expression(text)) => Expression::parse_stored(text)
            .ok()
            .filter(|angle| angle.parameters().into_iter().all(exists))?,
        Lenient::Unreadable(_) => return None,
    };
    let aligned = AlignedSection {
        angle,
        ..AlignedSection::default()
    };
    let usable = !aligned.angle.parameters().is_empty()
        || aligned.constant_angle().is_some_and(usable_arm_angle);

    usable.then_some(aligned.angle)
}

fn restored_aligned(
    record: &Lenient<AlignedRecord>,
    label: &str,
    exists: &dyn Fn(ParameterId) -> bool,
    issues: &mut Vec<String>,
) -> SectionExtent {
    let Lenient::Read(record) = record else {
        issues.push(format!(
            "The aligned section of section {label} could not be read, so it is a full section."
        ));
        return SectionExtent::Full;
    };
    let fallback = AlignedSection::default();

    let arm = CutHalf::from_key(&record.arm).unwrap_or_else(|| {
        issues.push(format!(
            "The side of the axis aligned section {label} turns its second plane on was not \
             understood, so it turns it on the {} side.",
            fallback.arm.name(SymmetryAxis::Vertical).to_lowercase()
        ));
        fallback.arm
    });
    let turn = ArmTurn::from_key(&record.turn).unwrap_or_else(|| {
        issues.push(format!(
            "The way the second plane of aligned section {label} turns was not understood, so \
             it turns away from the viewer."
        ));
        fallback.turn
    });
    let through = match record.at.map(AxisPlace::At) {
        None => AxisPlace::Centre,
        Some(at) if at.is_usable() => at,

        Some(_) => {
            issues.push(format!(
                "The axis of aligned section {label} lay too far out, so it runs through the \
                 middle of the bodies."
            ));
            AxisPlace::Centre
        }
    };
    let angle = restored_angle(record.angle.as_ref(), exists).unwrap_or_else(|| {
        issues.push(format!(
            "The angle of the second plane of aligned section {label} could not be read, lay \
             outside 0° to 180° or names a parameter the model no longer has, so it is {}°.",
            DEFAULT_ARM_ANGLE
        ));
        fallback.angle.clone()
    });
    SectionExtent::Aligned(AlignedSection {
        through,
        arm,
        turn,
        angle,
    })
}

fn restored_extent(
    record: &SectionRecord,
    label: &str,
    exists: &dyn Fn(ParameterId) -> bool,
    issues: &mut Vec<String>,
) -> SectionExtent {
    if let Some(aligned) = &record.aligned {
        if record.half.is_none() && record.steps.is_empty() {
            return restored_aligned(aligned, label, exists, issues);
        }

        issues.push(format!(
            "Section {label} was aligned and also a half or stepped section, which cannot be, so \
             it is no longer aligned."
        ));
    }

    if record.half.is_some() && !record.steps.is_empty() {
        issues.push(format!(
            "Section {label} was both a half section and stepped, which cannot be, so its steps \
             were left out."
        ));
    } else if !record.steps.is_empty() {
        return restored_steps(&record.steps, label, exists, issues);
    }

    let record = match record.half.as_ref() {
        None => return SectionExtent::Full,
        Some(Lenient::Read(record)) => record,

        Some(Lenient::Unreadable(_)) => {
            issues.push(format!(
                "The half section of section {label} could not be read, so it is a full section."
            ));
            return SectionExtent::Full;
        }
    };

    let axis = SymmetryAxis::from_key(&record.axis).unwrap_or_else(|| {
        issues.push(format!(
            "The symmetry line of half section {label} was not understood, so it is vertical."
        ));
        SymmetryAxis::Vertical
    });
    let cut = CutHalf::from_key(&record.cut).unwrap_or_else(|| {
        let fallback = CutHalf::default();

        issues.push(format!(
            "The half of section {label} that is cut was not understood, so it is the {} half.",
            fallback.name(axis).to_lowercase()
        ));
        fallback
    });
    let through = match record.at.map(AxisPlace::At) {
        None => AxisPlace::Centre,
        Some(at) if at.is_usable() => at,

        Some(_) => {
            issues.push(format!(
                "The symmetry line of half section {label} lay too far out, so it runs through \
                 the middle of the bodies."
            ));
            AxisPlace::Centre
        }
    };
    SectionExtent::Half(HalfSection { axis, through, cut })
}

fn restored_plane(record: &SectionRecord) -> Option<SectionPlane> {
    match record.plane.as_str() {
        SectionPlane::DATUM_KEY => record
            .datum
            .filter(|datum| *datum < FIRST_UNSTORABLE_ID)
            .map(|datum| SectionPlane::Datum(FeatureId::from_raw(datum))),
        SectionPlane::FACE_KEY => match &record.face {
            Some(Lenient::Read(face)) => restore_attachment(face)
                .filter(|face| face.body.maker().raw() < FIRST_UNSTORABLE_ID)
                .map(SectionPlane::Face),
            Some(Lenient::Unreadable(_)) | None => None,
        },
        key => SectionPlane::from_key(key),
    }
}

fn restored_section(
    record: &SectionRecord,
    taken: &[SectionView],
    name: &str,
    exists: &dyn Fn(ParameterId) -> bool,
    issues: &mut Vec<String>,
) -> Option<SectionView> {
    let letter = view_letter(&record.letter, |letter| {
        taken.iter().any(|section| section.letter == letter)
    })?;
    let label = format!("{letter}\u{2013}{letter}");

    if record.letter != letter.to_string() {
        issues.push(format!(
            "A section view of the drawing “{name}” had no letter of its own, so it is {label}."
        ));
    }

    let parent = StandardView::from_key(&record.parent)
        .filter(|view| StandardView::SECTIONED.contains(view))
        .unwrap_or_else(|| {
            issues.push(format!(
                "The view section {label} is cut on was not understood, so it is the front view."
            ));
            StandardView::Front
        });
    let plane = restored_plane(record)
        .filter(|plane| plane.may_be_edge_on_in(parent))
        .or_else(|| {
            let fallback = SectionPlane::edge_on_in(parent).next();

            if let Some(fallback) = &fallback {
                issues.push(format!(
                    "The plane of section {label} was not understood or cannot be cut on its \
                     view, so it is the {}.",
                    fallback.name()
                ));
            }
            fallback
        })?;
    Some(SectionView {
        letter,
        parent,
        plane,
        place: restored_place(&record.place, &label, exists, issues),
        reversed: record.reversed,
        extent: restored_extent(record, &label, exists, issues),
    })
}

fn restored_sections(
    records: &[Lenient<SectionRecord>],
    name: &str,
    exists: &dyn Fn(ParameterId) -> bool,
    issues: &mut Vec<String>,
) -> Vec<SectionView> {
    let mut sections = Vec::new();

    for record in records {
        let Lenient::Read(record) = record else {
            issues.push(format!(
                "A section view of the drawing “{name}” could not be read, so it was left out."
            ));
            continue;
        };

        if sections.len() >= MAX_SECTION_VIEWS {
            issues.push(format!(
                "A drawing holds at most {MAX_SECTION_VIEWS} section views, so the rest of \
                 those of “{name}” were left out."
            ));
            break;
        }

        if let Some(section) = restored_section(record, &sections, name, exists, issues) {
            sections.push(section);
        }
    }
    sections
}

fn restored_scale_of_detail(
    record: &Lenient<DetailScaleRecord>,
    label: char,
    issues: &mut Vec<String>,
) -> DetailScale {
    let ratio = match record {
        Lenient::Read(DetailScaleRecord::Enlarged) => return DetailScale::Enlarged,
        Lenient::Read(DetailScaleRecord::Ratio { sheet, model }) => ScaleRatio::new(*sheet, *model),

        Lenient::Unreadable(_) => {
            issues.push(format!(
                "The scale of detail view {label} was not understood, so it is twice the scale \
                 of the sheet."
            ));
            return DetailScale::Enlarged;
        }
    };

    if ratio.is_usable() {
        return DetailScale::Ratio(ratio);
    }

    issues.push(format!(
        "The scale {} of detail view {label} cannot be used, so it is twice the scale of the \
         sheet.",
        ratio.label()
    ));
    DetailScale::Enlarged
}

fn restored_parent(
    record: &Lenient<ParentRecord>,
    sections: &[SectionView],
) -> Option<DetailParent> {
    match record {
        Lenient::Read(ParentRecord::Standard(key)) => {
            StandardView::from_key(key).map(DetailParent::Standard)
        }

        Lenient::Read(ParentRecord::Section(letter)) => {
            let mut characters = letter.chars();

            let letter = characters
                .next()
                .filter(|_| characters.next().is_none())
                .filter(|letter| sections.iter().any(|section| section.letter == *letter))?;
            Some(DetailParent::Section(letter))
        }

        Lenient::Unreadable(_) => None,
    }
}

fn restored_detail(
    record: &DetailRecord,
    sections: &[SectionView],
    taken: &[DetailView],
    name: &str,
    issues: &mut Vec<String>,
) -> Option<DetailView> {
    let Some(letter) = view_letter(&record.letter, |letter| {
        sections.iter().any(|section| section.letter == letter)
            || taken.iter().any(|detail| detail.letter == letter)
    }) else {
        issues.push(format!(
            "Every letter of the drawing “{name}” is taken by a section or detail view, so a \
             detail view was left out."
        ));
        return None;
    };

    if record.letter != letter.to_string() {
        issues.push(format!(
            "A detail view of the drawing “{name}” had no letter of its own, so it is {letter}."
        ));
    }

    let Some(parent) = restored_parent(&record.parent, sections) else {
        issues.push(format!(
            "The view detail {letter} enlarges was not understood or is not in the drawing “{name}”, \
             so the detail view was left out."
        ));
        return None;
    };
    let [x, y] = record.centre;

    let centre = Point2::new(x, y);
    let usable = centre.is_finite()
        && x.abs() <= MAX_DETAIL_EXTENT
        && y.abs() <= MAX_DETAIL_EXTENT
        && record.radius.is_finite()
        && (MIN_DETAIL_RADIUS..=MAX_DETAIL_EXTENT).contains(&record.radius);

    if !usable {
        issues.push(format!(
            "The circle of detail view {letter} in the drawing “{name}” cannot be used, so the \
             detail view was left out."
        ));
        return None;
    }
    Some(DetailView {
        letter,
        parent,
        centre,
        radius: record.radius,
        scale: restored_scale_of_detail(&record.scale, letter, issues),
    })
}

fn restored_details(
    records: &[Lenient<DetailRecord>],
    sections: &[SectionView],
    name: &str,
    issues: &mut Vec<String>,
) -> Vec<DetailView> {
    let mut details = Vec::new();

    for record in records {
        let Lenient::Read(record) = record else {
            issues.push(format!(
                "A detail view of the drawing “{name}” could not be read, so it was left out."
            ));
            continue;
        };

        if details.len() >= MAX_DETAIL_VIEWS {
            issues.push(format!(
                "A drawing holds at most {MAX_DETAIL_VIEWS} detail views, so the rest of those of \
                 “{name}” were left out."
            ));
            break;
        }

        if let Some(detail) = restored_detail(record, sections, &details, name, issues) {
            details.push(detail);
        }
    }
    details
}

fn restored_auxiliary(
    record: &AuxiliaryRecord,
    taken: &dyn Fn(char) -> bool,
    name: &str,
    issues: &mut Vec<String>,
) -> Option<AuxiliaryView> {
    let Some(letter) = view_letter(&record.letter, taken) else {
        issues.push(format!(
            "Every letter of the drawing “{name}” is taken by a section, detail or auxiliary \
             view, so an auxiliary view was left out."
        ));
        return None;
    };

    if record.letter != letter.to_string() {
        issues.push(format!(
            "An auxiliary view of the drawing “{name}” had no letter of its own, so it is \
             {letter}."
        ));
    }

    let Some(parent) = StandardView::from_key(&record.parent)
        .filter(|parent| StandardView::SECTIONED.contains(parent))
    else {
        issues.push(format!(
            "The view auxiliary view {letter} of the drawing “{name}” is projected from was not \
             understood, so the auxiliary view was left out."
        ));
        return None;
    };
    let face = match &record.face {
        Lenient::Read(face) => {
            restore_attachment(face).filter(|face| face.body.maker().raw() < FIRST_UNSTORABLE_ID)
        }

        Lenient::Unreadable(_) => None,
    };
    let Some(face) = face else {
        issues.push(format!(
            "The face auxiliary view {letter} of the drawing “{name}” looks square to could not \
             be read, so the auxiliary view was left out."
        ));
        return None;
    };
    Some(AuxiliaryView {
        letter,
        parent,
        face,
        partial: record.partial,
    })
}

fn restored_auxiliaries(
    records: &[Lenient<AuxiliaryRecord>],
    sections: &[SectionView],
    details: &[DetailView],
    name: &str,
    issues: &mut Vec<String>,
) -> Vec<AuxiliaryView> {
    let mut auxiliaries: Vec<AuxiliaryView> = Vec::new();

    for record in records {
        let Lenient::Read(record) = record else {
            issues.push(format!(
                "An auxiliary view of the drawing “{name}” could not be read, so it was left out."
            ));
            continue;
        };

        if auxiliaries.len() >= MAX_AUXILIARY_VIEWS {
            issues.push(format!(
                "A drawing holds at most {MAX_AUXILIARY_VIEWS} auxiliary views, so the rest of \
                 those of “{name}” were left out."
            ));
            break;
        }

        let taken = |letter: char| {
            sections.iter().any(|section| section.letter == letter)
                || details.iter().any(|detail| detail.letter == letter)
                || auxiliaries
                    .iter()
                    .any(|auxiliary| auxiliary.letter == letter)
        };

        if let Some(auxiliary) = restored_auxiliary(record, &taken, name, issues) {
            auxiliaries.push(auxiliary);
        }
    }
    auxiliaries
}

fn single_letter(text: &str) -> Option<char> {
    let mut characters = text.chars();

    characters.next().filter(|_| characters.next().is_none())
}

fn restored_view_key(record: &Lenient<ViewKeyRecord>) -> Option<DrawnView> {
    match record {
        Lenient::Read(ViewKeyRecord::Standard(key)) => {
            StandardView::from_key(key).map(DrawnView::Standard)
        }

        Lenient::Read(ViewKeyRecord::Section(letter)) => {
            single_letter(letter).map(DrawnView::Section)
        }

        Lenient::Read(ViewKeyRecord::Detail(letter)) => {
            single_letter(letter).map(DrawnView::Detail)
        }

        Lenient::Read(ViewKeyRecord::Auxiliary(letter)) => {
            single_letter(letter).map(DrawnView::Auxiliary)
        }

        Lenient::Unreadable(_) => None,
    }
}

fn restored_positions(
    records: &[Lenient<PositionRecord>],
    drawing: &Drawing,
    issues: &mut Vec<String>,
) -> BTreeMap<DrawnView, Point2> {
    let mut positions = BTreeMap::new();
    let mut lost = 0_usize;

    for record in records {
        let Lenient::Read(record) = record else {
            lost += 1;
            continue;
        };
        let [x, y] = record.at;

        let at = Point2::new(x, y);
        let usable = at.is_finite() && x.abs() <= MAX_VIEW_PLACE && y.abs() <= MAX_VIEW_PLACE;

        match restored_view_key(&record.view) {
            Some(view) if usable && drawing.has_view(view) && !positions.contains_key(&view) => {
                positions.insert(view, at);
            }

            _ => lost += 1,
        }
    }

    let name = &drawing.name;

    match lost {
        0 => {}
        1 => issues.push(format!(
            "Where a view of the drawing “{name}” was placed could not be used, so it stands \
             where the drawing lays it out."
        )),
        _ => issues.push(format!(
            "Where {lost} views of the drawing “{name}” were placed could not be used, so they \
             stand where the drawing lays them out."
        )),
    }
    positions
}

fn restored_crops(
    records: &[Lenient<CropRecord>],
    drawing: &Drawing,
    issues: &mut Vec<String>,
) -> BTreeMap<DrawnView, ViewCrop> {
    let mut crops = BTreeMap::new();
    let mut lost = 0_usize;

    for record in records {
        let Lenient::Read(record) = record else {
            lost += 1;
            continue;
        };
        let crop = ViewCrop {
            min: Point2::from(record.min),
            max: Point2::from(record.max),
        };

        match restored_view_key(&record.view) {
            Some(view)
                if crop.is_usable()
                    && view.is_croppable()
                    && drawing.has_view(view)
                    && !crops.contains_key(&view) =>
            {
                crops.insert(view, crop);
            }

            _ => lost += 1,
        }
    }

    let name = &drawing.name;

    match lost {
        0 => {}
        1 => issues.push(format!(
            "How a view of the drawing “{name}” was cropped could not be used, so it is drawn \
             whole."
        )),
        _ => issues.push(format!(
            "How {lost} views of the drawing “{name}” were cropped could not be used, so they \
             are drawn whole."
        )),
    }
    crops
}

fn restored_edge(text: &str) -> Option<EdgeName> {
    restore_digest(text).map(EdgeName::from_digest)
}

fn restored_edge_point(record: &EdgePointRecord) -> Option<EdgePoint> {
    Some(EdgePoint {
        edge: restored_edge(&record.edge)?,
        spot: EdgeSpot::from_key(&record.spot)?,
    })
}

fn restored_direction(key: &str, name: &str, issues: &mut Vec<String>) -> DimensionDirection {
    DimensionDirection::from_key(key).unwrap_or_else(|| {
        issues.push(format!(
            "Which way a dimension of the drawing “{name}” measures was not understood, so it \
             measures straight between its points."
        ));
        DimensionDirection::Aligned
    })
}

fn restored_measure(
    record: &Lenient<MeasureRecord>,
    name: &str,
    issues: &mut Vec<String>,
) -> Option<DimensionMeasure> {
    let Lenient::Read(record) = record else {
        return None;
    };
    Some(match record {
        MeasureRecord::Linear {
            from,
            to,
            direction,
        } => DimensionMeasure::Linear {
            from: restored_edge_point(from)?,
            to: restored_edge_point(to)?,
            direction: restored_direction(direction, name, issues),
        },
        MeasureRecord::Parallel { first, second } => DimensionMeasure::Parallel {
            first: restored_edge(first)?,
            second: restored_edge(second)?,
        },
        MeasureRecord::Radius(edge) => DimensionMeasure::Radius(restored_edge(edge)?),
        MeasureRecord::Diameter(edge) => DimensionMeasure::Diameter(restored_edge(edge)?),
        MeasureRecord::Angle { first, second } => DimensionMeasure::Angle {
            first: restored_edge(first)?,
            second: restored_edge(second)?,
        },

        MeasureRecord::CylinderDiameter(face) => {
            DimensionMeasure::CylinderDiameter(FaceName::from_digest(restore_digest(face)?))
        }
    })
}

fn restored_dimension(
    record: &DimensionRecord,
    name: &str,
    issues: &mut Vec<String>,
) -> Option<DrawingDimension> {
    let [x, y] = record.place;

    let place = Point2::new(x, y);
    let usable = place.is_finite()
        && x.abs() <= MAX_DETAIL_EXTENT
        && y.abs() <= MAX_DETAIL_EXTENT
        && record.text_offset.is_finite()
        && record.text_offset.abs() <= MAX_TEXT_OFFSET;

    if !usable {
        return None;
    }

    let view = restored_view_key(&record.view)?;
    let measure = restored_measure(&record.measure, name, issues)?;
    let tolerance = record
        .tolerance
        .as_ref()
        .and_then(|tolerance| restored_tolerance(tolerance, &measure, name, issues));
    Some(DrawingDimension {
        id: AnnotationId::from_raw(record.id),
        view,
        measure,
        place,
        decimals: record.decimals.min(MAX_DIMENSION_DECIMALS),
        text_offset: record.text_offset,
        tolerance,
    })
}

fn restored_tolerance(
    record: &Lenient<ToleranceRecord>,
    measure: &DimensionMeasure,
    name: &str,
    issues: &mut Vec<String>,
) -> Option<DimensionTolerance> {
    let restored = match record {
        Lenient::Read(ToleranceRecord::Symmetric(deviation)) => {
            Some(DimensionTolerance::Symmetric(*deviation))
        }

        Lenient::Read(ToleranceRecord::Deviations { upper, lower }) => {
            Some(DimensionTolerance::Deviations {
                upper: *upper,
                lower: *lower,
            })
        }

        Lenient::Read(ToleranceRecord::Limits { upper, lower }) => {
            Some(DimensionTolerance::Limits {
                upper: *upper,
                lower: *lower,
            })
        }

        Lenient::Read(ToleranceRecord::Fit { fit, deviations }) => {
            IsoFit::from_code(fit).map(|fit| DimensionTolerance::Fit {
                fit,
                deviations: *deviations,
            })
        }

        Lenient::Unreadable(_) => None,
    }
    .filter(|tolerance| tolerance.is_usable_on(measure));

    if restored.is_none() {
        issues.push(format!(
            "The tolerance of a dimension of the drawing “{name}” could not be read, so the \
             dimension stands without it."
        ));
    }
    restored
}

fn restored_centre(record: &CentreRecord) -> Option<CentreMark> {
    let target = match &record.target {
        Lenient::Read(CentreTargetRecord::Circle(edge)) => {
            CentreTarget::Circle(restored_edge(edge)?)
        }

        Lenient::Read(CentreTargetRecord::Cylinder(face)) => {
            CentreTarget::Cylinder(FaceName::from_digest(restore_digest(face)?))
        }

        Lenient::Unreadable(_) => return None,
    };
    Some(CentreMark {
        id: AnnotationId::from_raw(record.id),
        view: restored_view_key(&record.view)?,
        target,
    })
}

fn restored_callout(record: &CalloutRecord) -> Option<DrawingCallout> {
    let [x, y] = record.at;

    let at = Point2::new(x, y);

    let usable = at.is_finite()
        && x.abs() <= MAX_VIEW_PLACE
        && y.abs() <= MAX_VIEW_PLACE
        && record.feature < FIRST_UNSTORABLE_ID;

    if !usable {
        return None;
    }
    Some(DrawingCallout {
        id: AnnotationId::from_raw(record.id),
        view: restored_view_key(&record.view)?,
        feature: FeatureId::from_raw(record.feature),
        edge: restored_edge(&record.edge)?,
        at,
    })
}

fn restored_dimension_set(
    record: &DimensionSetRecord,
    name: &str,
    issues: &mut Vec<String>,
) -> Option<DimensionSet> {
    let [x, y] = record.place;

    let place = Point2::new(x, y);
    let usable = place.is_finite() && x.abs() <= MAX_DETAIL_EXTENT && y.abs() <= MAX_DETAIL_EXTENT;

    if !usable {
        return None;
    }

    let view = restored_view_key(&record.view)?;
    let kind = DimensionSetKind::from_key(&record.kind)?;
    let origin = restored_edge_point(&record.origin)?;
    let axis = SetAxis::from_key(&record.axis).unwrap_or_else(|| {
        issues.push(format!(
            "Which way a set of dimensions of the drawing “{name}” measures was not \
             understood, so it measures across."
        ));
        SetAxis::Horizontal
    });
    let mut members: Vec<EdgePoint> = Vec::new();
    let mut unread = 0_usize;

    for member in &record.members {
        match member {
            Lenient::Read(member) => match restored_edge_point(member) {
                Some(point) if point != origin && !members.contains(&point) => {
                    members.push(point);
                }

                Some(_) | None => unread += 1,
            },
            Lenient::Unreadable(_) => unread += 1,
        }
    }

    match unread {
        0 => {}
        1 => issues.push(format!(
            "A point of a set of dimensions of the drawing “{name}” could not be read, so the \
             set measures the rest."
        )),
        _ => issues.push(format!(
            "{unread} points of a set of dimensions of the drawing “{name}” could not be read, \
             so the set measures the rest."
        )),
    }

    if members.len() > MAX_DIMENSION_SET_MEMBERS {
        members.truncate(MAX_DIMENSION_SET_MEMBERS);
        issues.push(format!(
            "A set of dimensions of the drawing “{name}” measured more than \
             {MAX_DIMENSION_SET_MEMBERS} points, so it measures the first \
             {MAX_DIMENSION_SET_MEMBERS}."
        ));
    }

    if members.is_empty() {
        return None;
    }

    if record.decimals > MAX_DIMENSION_DECIMALS {
        issues.push(format!(
            "A set of dimensions of the drawing “{name}” asked for more than \
             {MAX_DIMENSION_DECIMALS} decimals, so it shows {MAX_DIMENSION_DECIMALS}."
        ));
    }
    Some(DimensionSet {
        id: AnnotationId::from_raw(record.id),
        view,
        kind,
        axis,
        origin,
        members,
        place,
        decimals: record.decimals.min(MAX_DIMENSION_DECIMALS),
    })
}

fn restored_leader(record: &Lenient<LeaderRecord>) -> Option<NoteLeader> {
    let Lenient::Read(record) = record else {
        return None;
    };
    Some(NoteLeader {
        view: restored_view_key(&record.view)?,
        edge: restored_edge(&record.edge)?,
    })
}

fn restored_note(record: &NoteRecord, issues: &mut Vec<String>, name: &str) -> Option<DrawingNote> {
    let [x, y] = record.at;

    let at = Point2::new(x, y);
    let mut text = note_text(&record.text);

    if text.is_empty() || !at.is_finite() || x.abs() > MAX_VIEW_PLACE || y.abs() > MAX_VIEW_PLACE {
        return None;
    }

    if text.chars().count() > MAX_NOTE_CHARS {
        text = text.chars().take(MAX_NOTE_CHARS).collect();
        text = note_text(&text);
        issues.push(format!(
            "A note of the drawing “{name}” was longer than {MAX_NOTE_CHARS} characters, so its \
             end was cut off."
        ));
    }

    let leader = match &record.leader {
        None => None,

        Some(leader) => {
            let restored = restored_leader(leader);

            if restored.is_none() {
                issues.push(format!(
                    "The leader of a note of the drawing “{name}” could not be read, so the note \
                     stands without it."
                ));
            }
            restored
        }
    };
    Some(DrawingNote {
        id: AnnotationId::from_raw(record.id),
        text,
        at,
        leader,
    })
}

fn left_out(issues: &mut Vec<String>, lost: usize, what: (&str, &str), name: &str) {
    match lost {
        0 => {}
        1 => issues.push(format!(
            "A {} of the drawing “{name}” could not be read, so it was left out.",
            what.0
        )),
        _ => issues.push(format!(
            "{lost} {} of the drawing “{name}” could not be read, so they were left out.",
            what.1
        )),
    }
}

struct Taken {
    ids: BTreeSet<AnnotationId>,
    beyond: bool,
}

impl Taken {
    fn kept<T, R>(
        &mut self,
        records: &[Lenient<T>],
        mut restored: impl FnMut(&T) -> Option<(AnnotationId, R)>,
    ) -> (Vec<R>, usize) {
        let mut kept = Vec::new();
        let mut lost = 0_usize;

        for record in records {
            let Lenient::Read(record) = record else {
                lost += 1;
                continue;
            };

            if self.ids.len() >= MAX_ANNOTATIONS {
                self.beyond = true;
                break;
            }
            match restored(record) {
                Some((id, annotation)) if self.ids.insert(id) => kept.push(annotation),
                _ => lost += 1,
            }
        }
        (kept, lost)
    }
}

fn restored_annotations(record: &DrawingRecord, drawing: &mut Drawing, issues: &mut Vec<String>) {
    let name = drawing.name.clone();
    let mut taken = Taken {
        ids: BTreeSet::new(),
        beyond: false,
    };
    let mut reported = Vec::new();

    let (dimensions, lost) = taken.kept(&record.dimensions, |record| {
        let dimension = restored_dimension(record, &name, &mut reported)?;

        if record.decimals > MAX_DIMENSION_DECIMALS {
            reported.push(format!(
                "A dimension of the drawing “{name}” asked for more than \
                 {MAX_DIMENSION_DECIMALS} decimals, so it shows {MAX_DIMENSION_DECIMALS}."
            ));
        }
        Some((dimension.id, dimension))
    });

    drawing.dimensions = dimensions;
    left_out(&mut reported, lost, ("dimension", "dimensions"), &name);

    let (notes, lost) = taken.kept(&record.notes, |record| {
        let note = restored_note(record, &mut reported, &name)?;
        Some((note.id, note))
    });

    drawing.notes = notes;
    left_out(&mut reported, lost, ("note", "notes"), &name);

    let (centres, lost) = taken.kept(&record.centres, |record| {
        let centre = restored_centre(record)?;
        Some((centre.id, centre))
    });

    drawing.centres = centres;
    left_out(
        &mut reported,
        lost,
        ("centre mark or centreline", "centre marks and centrelines"),
        &name,
    );

    let (callouts, lost) = taken.kept(&record.callouts, |record| {
        let callout = restored_callout(record)?;
        Some((callout.id, callout))
    });

    drawing.callouts = callouts;
    left_out(&mut reported, lost, ("callout", "callouts"), &name);

    let (sets, lost) = taken.kept(&record.dimension_sets, |record| {
        let set = restored_dimension_set(record, &name, &mut reported)?;
        Some((set.id, set))
    });

    drawing.dimension_sets = sets;
    left_out(
        &mut reported,
        lost,
        ("set of dimensions", "sets of dimensions"),
        &name,
    );

    if taken.beyond {
        reported.push(format!(
            "A drawing holds at most {MAX_ANNOTATIONS} annotations, so the rest of those of \
             “{name}” were left out."
        ));
    }

    issues.append(&mut reported);
}

fn restored_revision(
    record: &RevisionRecord,
    name: &str,
    issues: &mut Vec<String>,
) -> Option<DrawingRevision> {
    let mut revision = DrawingRevision {
        mark: record.mark.clone(),
        description: record.description.clone(),
        date: record.date.clone(),
        approved: record.approved.clone(),
    }
    .normalized();

    if revision.mark.is_empty() {
        return None;
    }

    for field in RevisionField::ALL {
        let most = field.max_chars();
        let text = revision.get_mut(field);

        if text.chars().count() > most {
            *text = text
                .chars()
                .take(most)
                .collect::<String>()
                .trim_end()
                .to_owned();
            issues.push(format!(
                "The {} of revision {} of the drawing “{name}” was longer than {most} characters, \
                 so its end was cut off.",
                field.in_sentence(),
                revision.mark
            ));
        }
    }
    Some(revision)
}

fn restored_revisions(
    records: &[Lenient<RevisionRecord>],
    name: &str,
    issues: &mut Vec<String>,
) -> Vec<DrawingRevision> {
    let mut revisions = Vec::new();
    let mut lost = 0_usize;

    for record in records {
        if revisions.len() >= MAX_REVISIONS {
            issues.push(format!(
                "A drawing's revision table holds at most {MAX_REVISIONS} revisions, so the \
                 newest of those of “{name}” were left out."
            ));
            break;
        }

        let restored = match record {
            Lenient::Read(record) => restored_revision(record, name, issues),
            Lenient::Unreadable(_) => None,
        };

        match restored {
            Some(revision) => revisions.push(revision),
            None => lost += 1,
        }
    }

    left_out(issues, lost, ("revision", "revisions"), name);
    revisions
}

pub(crate) fn restore_drawings(
    record: DrawingsRecord,
    exists: &dyn Fn(ParameterId) -> bool,
    issues: &mut Vec<String>,
) -> Drawings {
    let mut drawings = Drawings {
        drawings: Vec::new(),
        next_id: record.next_id,
    };

    for drawing in record.drawings {
        let Lenient::Read(drawing) = drawing else {
            issues.push("A drawing could not be read, so it was left out.".to_owned());
            continue;
        };

        if drawings.drawings.len() >= MAX_DRAWINGS {
            issues.push(format!(
                "A model keeps at most {MAX_DRAWINGS} drawings, so the rest were left out."
            ));
            break;
        }

        let id = DrawingId::from_raw(drawing.id);

        if drawings.get(id).is_some() {
            issues.push(format!(
                "Two drawings had the same number, so “{}” was left out.",
                drawing.name
            ));
            continue;
        }

        let name = fitting_name(&drawing.name, &drawings, issues);
        let sections = restored_sections(&drawing.sections, &name, exists, issues);

        let details = restored_details(&drawing.details, &sections, &name, issues);
        let auxiliaries =
            restored_auxiliaries(&drawing.auxiliaries, &sections, &details, &name, issues);

        let mut restored = Drawing {
            id,
            size: understood(
                &drawing.size,
                SheetSize::from_key,
                "sheet size",
                &name,
                SheetSize::name,
                issues,
            ),
            orientation: understood(
                &drawing.orientation,
                SheetOrientation::from_key,
                "sheet orientation",
                &name,
                SheetOrientation::name,
                issues,
            ),
            projection: understood(
                &drawing.projection,
                Projection::from_key,
                "projection",
                &name,
                Projection::name,
                issues,
            ),
            scale: restored_scale(&drawing.scale, &name, issues),
            views: restored_views(&drawing.views, &name, issues),
            bodies: restored_bodies(&drawing.bodies, &name, issues),
            hidden_lines: drawing.hidden_lines,
            sections,
            details,
            auxiliaries,
            positions: BTreeMap::new(),
            crops: BTreeMap::new(),
            dimensions: Vec::new(),
            notes: Vec::new(),
            centres: Vec::new(),
            callouts: Vec::new(),
            dimension_sets: Vec::new(),
            next_annotation: 0,
            revisions: Vec::new(),
            name,
        };

        restored.positions = restored_positions(&drawing.positions, &restored, issues);
        restored.crops = restored_crops(&drawing.crops, &restored, issues);
        restored_annotations(&drawing, &mut restored, issues);
        restored.revisions = restored_revisions(&drawing.revisions, &restored.name, issues);
        restored.next_annotation = drawing
            .next_annotation
            .max(restored.first_free_annotation());
        drawings.drawings.push(restored);
    }

    drawings.next_id = drawings.first_free_id();
    drawings
}
