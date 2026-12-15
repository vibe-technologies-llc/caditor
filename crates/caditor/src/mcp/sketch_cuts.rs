use caditor_sketch::{DegreeError, Entity, EntityId, FitSpacing, SplineKind};
use serde::Deserialize;
use serde_json::json;

use crate::{
    mcp::{
        references::{EntityName, Named},
        sketch_edits::{Planned, SketchEditError, Target},
        tools::ToolError,
        writing,
    },
    sketch_tools::{
        BREAK_TITLE, ConstructionChange, DEGREE_TITLE, HANDLE_TITLE, INSERT_TITLE, RESPACE_TITLE,
        SPLIT_TITLE,
    },
};

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Constructing {
    pub sketch: Named,
    pub items: Vec<EntityName>,
    pub construction: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Splitting {
    pub sketch: Named,
    pub curve: EntityName,
    pub point: EntityName,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Breaking {
    pub sketch: Named,
    pub curves: Vec<EntityName>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InsertingPoints {
    pub sketch: Named,
    pub splines: Vec<EntityName>,
    pub point: Option<EntityName>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handling {
    pub sketch: Named,
    pub curve: EntityName,
    pub point: EntityName,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplineDegreeing {
    pub sketch: Named,
    pub splines: Vec<EntityName>,
    pub degree: usize,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Respacing {
    pub sketch: Named,
    pub splines: Vec<EntityName>,
}

pub(super) fn construction(
    target: &Target<'_>,
    asked: &Constructing,
) -> Result<Planned, ToolError> {
    let items = target.entities(&asked.items)?;
    let shown = target.shown;

    let change = match asked.construction {
        None => ConstructionChange::of(shown, &items),

        Some(construction) => {
            let curves: Vec<EntityId> = items
                .iter()
                .copied()
                .filter(|id| {
                    shown
                        .entity(*id)
                        .is_some_and(|entity| !matches!(entity, Entity::Point(_)))
                        && shown.is_construction(*id) != construction
                })
                .collect();
            (!curves.is_empty()).then_some(ConstructionChange {
                curves,
                construction,
            })
        }
    }
    .ok_or_else(|| SketchEditError::NothingToToggle {
        sketch: target.name.to_owned(),
    })?;
    let mut transaction = target.document.transaction(change.label(shown));

    writing::settled(&mut transaction, target.evaluation, target.feature);
    change.apply(&mut transaction, target.feature);

    let mut planned = Planned::of(transaction.finish());

    planned
        .details
        .insert("construction".to_owned(), json!(change.construction));
    planned
        .details
        .insert("changed".to_owned(), writing::ids(&change.curves));
    Ok(planned)
}

pub(super) fn split(target: &Target<'_>, asked: &Splitting) -> Result<Planned, ToolError> {
    let curve = target.entity(&asked.curve)?;
    let point = target.point_of(&asked.point)?;
    let working = target.working();

    working
        .check_split(curve, point)
        .map_err(|error| ToolError::from(SketchEditError::Split(error)))?;

    let transaction = target.reshaped(SPLIT_TITLE.to_owned(), |sketch| {
        sketch
            .split_at(curve, point)
            .map(|_| ())
            .map_err(|error| SketchEditError::Split(error).into())
    })?;
    Ok(Planned::of(transaction))
}

pub(super) fn break_curves(target: &Target<'_>, asked: &Breaking) -> Result<Planned, ToolError> {
    let curves = target.entities(&asked.curves)?;
    let transaction = target.reshaped(BREAK_TITLE.to_owned(), |sketch| {
        sketch
            .break_curves(&curves)
            .map(|_| ())
            .map_err(|error| SketchEditError::Break(error).into())
    })?;
    Ok(Planned::of(transaction))
}

pub(super) fn insert_control_points(
    target: &Target<'_>,
    asked: &InsertingPoints,
) -> Result<Planned, ToolError> {
    let splines = target.entities(&asked.splines)?;
    let near = asked
        .point
        .as_ref()
        .map(|name| target.point_of(name))
        .transpose()?;

    if splines.is_empty() || (near.is_some() && splines.len() != 1) {
        return Err(SketchEditError::InsertionTargets {
            sketch: target.name.to_owned(),
        }
        .into());
    }

    let working = target.working();

    for spline in &splines {
        working
            .check_point_insertion(*spline)
            .map_err(|error| ToolError::from(SketchEditError::Insert(error)))?;
    }

    let transaction = target.reshaped(INSERT_TITLE.to_owned(), |sketch| {
        let near = near.and_then(|point| sketch.point(point));

        for spline in &splines {
            sketch
                .insert_control_point(*spline, near)
                .map_err(|error| ToolError::from(SketchEditError::Insert(error)))?;
        }
        Ok(())
    })?;
    let mut planned = Planned::of(transaction);

    planned
        .details
        .insert("refined".to_owned(), writing::ids(&splines));
    Ok(planned)
}

pub(super) fn spline_degree(
    target: &Target<'_>,
    asked: &SplineDegreeing,
) -> Result<Planned, ToolError> {
    let splines = target.entities(&asked.splines)?;

    if splines.is_empty() {
        return Err(SketchEditError::DegreeTargets {
            sketch: target.name.to_owned(),
        }
        .into());
    }

    let unchanged = |result: Result<(), DegreeError>| match result {
        Err(DegreeError::Unchanged { .. }) => Ok(false),
        Err(error) => Err(ToolError::from(SketchEditError::Degree(error))),
        Ok(()) => Ok(true),
    };
    let working = target.working();
    let mut changing = Vec::new();

    for spline in &splines {
        if unchanged(working.check_spline_degree(*spline, asked.degree))? {
            changing.push(*spline);
        }
    }

    let transaction = target.reshaped(DEGREE_TITLE.to_owned(), |sketch| {
        for spline in &changing {
            sketch
                .set_spline_degree(*spline, asked.degree)
                .map_err(|error| ToolError::from(SketchEditError::Degree(error)))?;
        }
        Ok(())
    })?;
    let mut planned = Planned::of(transaction);

    planned
        .details
        .insert("regraded".to_owned(), writing::ids(&splines));
    Ok(planned)
}

pub(super) fn tangent_handle(target: &Target<'_>, asked: &Handling) -> Result<Planned, ToolError> {
    let spline = target.entity(&asked.curve)?;
    let point = target.point_of(&asked.point)?;
    let mut made = None;

    let transaction = target.reshaped(HANDLE_TITLE.to_owned(), |sketch| {
        made = Some(
            sketch
                .add_spline_handle(spline, point)
                .map_err(|error| ToolError::from(SketchEditError::Handle(error)))?,
        );
        Ok(())
    })?;
    let mut planned = Planned::of(transaction);

    if let Some((line, _)) = made {
        planned
            .details
            .insert("handle".to_owned(), json!(line.raw()));
    }
    Ok(planned)
}

pub(super) fn respace(target: &Target<'_>, asked: &Respacing) -> Result<Planned, ToolError> {
    let splines = target.entities(&asked.splines)?;
    let uneven: Vec<EntityId> = splines
        .into_iter()
        .filter(|id| {
            !id.is_reference()
                && !target.shown.is_projected(*id)
                && matches!(
                    target.shown.entity(*id).and_then(Entity::spline_kind),
                    Some(SplineKind::Fit {
                        spacing: FitSpacing::Even,
                        ..
                    })
                )
        })
        .collect();

    if uneven.is_empty() {
        return Err(SketchEditError::NothingToRespace {
            sketch: target.name.to_owned(),
        }
        .into());
    }

    let transaction = target.reshaped(RESPACE_TITLE.to_owned(), |sketch| {
        for spline in &uneven {
            sketch
                .respace_fit_spline(*spline)
                .map_err(|error| ToolError::from(SketchEditError::Respace(error)))?;
        }
        Ok(())
    })?;
    let mut planned = Planned::of(transaction);

    planned
        .details
        .insert("respaced".to_owned(), writing::ids(&uneven));
    Ok(planned)
}
