use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
};

use caditor_document::{
    CancelToken, DrawingViewError, DrawnView, PlacedView, SheetPlan, ViewLines,
};
use caditor_file::{ExportError, SheetExported, SheetFormat, SheetView};

use crate::{
    feature_tree::count,
    model::{Notice, display_name, file_name_stem},
};

pub const KIND: &str = "PDF, SVG or DXF drawing sheet";
const UNNAMED: &str = "Drawing";

#[derive(Clone, Debug, PartialEq)]
pub struct SheetJob {
    pub name: String,
    pub plan: SheetPlan,
    pub views: Vec<(PlacedView, Arc<Result<ViewLines, DrawingViewError>>)>,
    pub left_out: Vec<DrawnView>,
    pub hidden_lines: bool,
}

impl SheetJob {
    pub fn file_name(&self, format: SheetFormat) -> String {
        let stem = file_name_stem(&self.name);
        format!("{stem}.{}", format.extension())
    }

    pub fn left_out_names(&self) -> Vec<String> {
        self.left_out.iter().map(|view| view.describe()).collect()
    }

    pub fn write(&self, path: &Path, cancel: &CancelToken) -> Result<SheetExported, ExportError> {
        let format = SheetFormat::of(path).unwrap_or_default();
        let views: Vec<SheetView<'_>> = self
            .views
            .iter()
            .filter_map(|(placed, outcome)| {
                outcome.as_ref().as_ref().ok().map(|lines| SheetView {
                    placed: *placed,
                    lines,
                })
            })
            .collect();
        caditor_file::export_sheet(path, &self.plan, &views, self.hidden_lines, format, cancel)
    }
}

pub fn unnamed_file_name(format: SheetFormat) -> String {
    format!("{UNNAMED}.{}", format.extension())
}

pub fn with_format_extension(path: PathBuf, format: SheetFormat) -> PathBuf {
    if SheetFormat::of(&path).is_some() {
        return path;
    }

    let mut named = OsString::from(path.as_os_str());

    named.push(".");
    named.push(format.extension());
    PathBuf::from(named)
}

pub fn finished(
    path: &Path,
    drawing: &str,
    failed_views: &[String],
    result: Result<SheetExported, ExportError>,
) -> Notice {
    let name = display_name(Some(path));
    match result {
        Ok(exported) => {
            let approximated = match exported.approximated {
                0 => String::new(),
                some => format!(
                    " {} drawn as short straight pieces.",
                    count(some, "curve was", "curves were")
                ),
            };
            let held: Vec<String> = [
                (exported.dimensions, "dimension", "dimensions"),
                (exported.notes, "note", "notes"),
                (
                    exported.centres,
                    "centre mark or centreline",
                    "centre marks and centrelines",
                ),
                (exported.callouts, "callout", "callouts"),
            ]
            .into_iter()
            .filter(|(some, ..)| *some > 0)
            .map(|(some, one, many)| count(some, one, many))
            .collect();
            let annotated = match held.split_last() {
                None => String::new(),
                Some((only, [])) => format!(" It holds {only}."),
                Some((last, rest)) => format!(" It holds {} and {last}.", rest.join(", ")),
            };
            let left_out = match exported.left_out {
                0 => String::new(),
                some => format!(
                    " Left out because what they refer to is gone: {} (a note keeps its text \
                     without the leader); re-attach or delete them in the Drawings panel.",
                    count(some, "annotation or leader", "annotations or leaders")
                ),
            };
            let text = format!(
                "Exported the drawing “{drawing}” with {} to “{name}”.{approximated}{annotated}\
                 {left_out}",
                count(exported.views, "view", "views")
            );
            match failed_views.split_last() {
                None => Notice::success(text),

                Some((last, rest)) => {
                    let (named, pronoun) = match rest {
                        [] => (last.clone(), "it"),
                        _ => (format!("{} and {last}", rest.join(", ")), "them"),
                    };
                    Notice::warning(format!(
                        "{text} The {named} could not be drawn, so the sheet is written without \
                         {pronoun}. Correct {pronoun} in the Drawings panel and export again."
                    ))
                }
            }
        }

        Err(ExportError::Cancelled) => Notice::info("The export was cancelled."),
        Err(error) => Notice::failure(format!("Could not export “{name}”: {error}.")),
    }
}
