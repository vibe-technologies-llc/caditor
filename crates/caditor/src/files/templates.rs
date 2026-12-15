use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use caditor_document::{CancelToken, Document};
use caditor_file::{
    FILE_EXTENSION, LoadError, Loaded, SaveError, SaveOptions, Settings, save_with,
};
use egui::Ui;

use super::{
    Event, FileCommand, Files, Intent, Journals, Opened, Opening, Origin, Output, Purpose,
    SaveTarget, Since, TemplateTarget, WriteKind, await_handover, check_template_target,
    internal_load_error,
};
use crate::{
    commands::Command,
    icons,
    menu_bar::{self, MenuEntries},
    model::{Action, Model, Notice, display_name},
    widgets,
};

const FOLDER: &str = "templates";
const DEFAULT_TEMPLATE_KEY: &str = "files.default_template";
pub const NEW_FROM_TEMPLATE: &str = "New from template";
const NO_TEMPLATES: &str = "No templates yet";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Templates {
    folder: Option<PathBuf>,
    listed: Vec<PathBuf>,
}

impl Templates {
    pub fn in_config(config_dir: Option<&Path>) -> Self {
        Self {
            folder: config_dir.map(|dir| dir.join(FOLDER)),
            listed: Vec::new(),
        }
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub fn listed(&self) -> &[PathBuf] {
        &self.listed
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.listed
            .iter()
            .filter_map(|path| path.file_name().and_then(OsStr::to_str))
    }

    pub fn lists(&self, name: &str) -> bool {
        self.names().any(|listed| listed == name)
    }

    pub fn path_of(&self, name: &str) -> Result<PathBuf, UnusableTemplate> {
        let plain = Path::new(name).file_name() == Some(OsStr::new(name));

        if !plain {
            return Err(UnusableTemplate::NotAFileName);
        }
        self.folder
            .as_ref()
            .map(|folder| folder.join(name))
            .ok_or(UnusableTemplate::NoFolder)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnusableTemplate {
    NoFolder,
    NotAFileName,
}

pub fn default_template(settings: &Settings) -> Option<String> {
    settings
        .text(DEFAULT_TEMPLATE_KEY)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

pub fn write_default_template(name: Option<&str>, settings: &mut Settings) {
    match name {
        Some(name) => settings.set_text(DEFAULT_TEMPLATE_KEY, name),
        None => settings.remove(DEFAULT_TEMPLATE_KEY),
    }
}

pub fn title(name: &str) -> String {
    Path::new(name).file_stem().map_or_else(
        || name.to_owned(),
        |stem| stem.to_string_lossy().into_owned(),
    )
}

pub fn list(folder: &Path) -> Vec<PathBuf> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),

        Err(error) => {
            log::warn!(
                "could not list the templates in {}: {error}",
                folder.display()
            );
            return Vec::new();
        }
    };
    let mut listed: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_template(path))
        .collect();

    listed.sort_by_cached_key(|path| display_name(Some(path)).to_lowercase());
    listed
}

fn is_template(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(FILE_EXTENSION))
        && path.is_file()
}

pub fn save(document: &Document, path: &Path) -> Result<(), SaveError> {
    save_with(document, path, &SaveOptions::default()).map(|_| ())
}

impl Files {
    pub fn templates(&self) -> &Templates {
        &self.templates
    }

    pub(super) fn read_default_template(&mut self, settings: &Settings) {
        self.default_template = default_template(settings);
    }

    pub(super) fn list_templates(&mut self, then: Option<Purpose>, model: &Model) {
        let then = then.map(|purpose| (purpose, Since::now(model)));
        let Some(folder) = self.templates.folder.clone() else {
            if let Some((purpose, since)) = then {
                self.pick_since(purpose, since, model);
            }

            return;
        };

        self.spawn(
            move || {
                if then.is_some()
                    && let Err(error) = fs::create_dir_all(&folder)
                {
                    log::warn!(
                        "could not make the templates folder {}: {error}",
                        folder.display()
                    );
                }
                Event::TemplatesListed {
                    listed: list(&folder),
                    then,
                }
            },
            move || Event::TemplatesListed {
                listed: Vec::new(),
                then,
            },
        );
    }

    pub(super) fn templates_listed(
        &mut self,
        listed: Vec<PathBuf>,
        then: Option<(Purpose, Since)>,
        model: &Model,
    ) {
        self.templates.listed = listed;

        if let Some((purpose, since)) = then {
            self.pick_since(purpose, since, model);
        }
    }

    pub(super) fn new_model(&mut self, model: &mut Model) {
        let Some(name) = self.default_template.clone() else {
            model.replace(Document::default(), None, None, false);
            return;
        };
        match self.templates.path_of(&name) {
            Ok(path) => {
                self.load_template(path, Origin::DefaultTemplate, Since::now(model));
            }

            Err(unusable) => {
                let notice = match unusable {
                    UnusableTemplate::NoFolder => format!(
                        "Could not start from the template “{}”: caditor has no templates \
                         folder. A new empty model was started instead.",
                        title(&name)
                    ),
                    UnusableTemplate::NotAFileName => format!(
                        "Could not start from the default template “{name}”: the setting must \
                         be the name of a file in the templates folder, not a path. A new empty \
                         model was started instead. Choose another default template under New \
                         models in Preferences."
                    ),
                };

                model.replace(Document::default(), None, None, false);
                model.perform(Action::Inform(Notice::failure(notice)));
            }
        }
    }

    pub(super) fn load_template(&mut self, path: PathBuf, origin: Origin, since: Since) {
        self.abandon_open();

        let opening = Opening::new(path.clone(), origin);
        let cancel = opening.token();

        self.opening = Some(opening);
        self.open_attempt += 1;

        let attempt = self.open_attempt;
        let loader = Arc::clone(&self.model_loader);
        let failed = path.clone();

        self.spawn_own(
            "open",
            move || {
                let result = loader(&path, &cancel);
                Event::TemplateLoaded {
                    path,
                    origin,
                    since,
                    attempt,
                    result,
                }
            },
            move || Event::TemplateLoaded {
                path: failed,
                origin,
                since,
                attempt,
                result: Err(internal_load_error()),
            },
        );
    }

    pub(super) fn template_loaded(
        &mut self,
        path: PathBuf,
        origin: Origin,
        since: Since,
        result: Result<Loaded, LoadError>,
        model: &mut Model,
    ) {
        let changed_meanwhile = since.has_new_unsaved_changes(model);
        match result {
            Ok(loaded) => {
                let opened = Opened {
                    path,
                    loaded,
                    notes: Vec::new(),
                    origin,
                    stamp: None,
                };
                if changed_meanwhile {
                    self.guard = Some(Intent::Replace(Box::new(opened)));
                } else {
                    self.finish_open(opened, model);
                }
            }

            Err(LoadError::Cancelled) => {}

            Err(error) => {
                let name = display_name(Some(&path));
                let next = if origin == Origin::DefaultTemplate {
                    " Choose another default template in Preferences, or save one again with \
                     Save as template…."
                } else {
                    ""
                };

                if changed_meanwhile {
                    model.set_notice(Notice::failure(format!(
                        "Could not start from the template “{name}”: {error}. Your model was not \
                         changed.{next}"
                    )));
                    return;
                }

                model.replace(Document::default(), None, None, false);
                model.set_notice(Notice::failure(format!(
                    "Could not start from the template “{name}”: {error}. A new empty model was \
                     started instead.{next}"
                )));
            }
        }
    }

    pub(super) fn template_target(&mut self, path: PathBuf, session: u64, model: &Model) {
        let current = model.path().map(Path::to_path_buf);
        let handover = model.storage_handover();
        let recovery_dir = self.config.recovery_dir.clone();
        let kept = self.kept_journals.clone();
        let scanning = Arc::clone(&self.scanning);
        let failed = path.clone();

        self.spawn(
            move || {
                await_handover(handover.as_ref());

                let journals = Journals {
                    recovery_dir: recovery_dir.as_deref(),
                    kept: &kept,
                    scanning: &scanning,
                    cancel: &CancelToken::never(),
                };
                Event::TemplateTargetChecked {
                    target: check_template_target(&path, current.as_deref(), &journals),
                    session,
                }
            },
            move || Event::TemplateTargetChecked {
                target: TemplateTarget::Refused(SaveTarget::Failed(failed)),
                session,
            },
        );
    }

    pub(super) fn template_target_checked(
        &mut self,
        target: TemplateTarget,
        session: u64,
        model: &mut Model,
    ) {
        let refusal = match target {
            TemplateTarget::Ready(path) => {
                self.check_output(Output::Template { path }, session);
                return;
            }

            TemplateTarget::OwnFile(path) => Notice::warning(format!(
                "“{}” is the open model's own file, so it is already saved as that template \
                 whenever you save.",
                display_name(Some(&path))
            )),
            TemplateTarget::Refused(refused) => Notice::failure(match &refused {
                SaveTarget::InUse(path) => format!(
                    "“{}” is open in another caditor window. Close it there first, or save the \
                     template under another name.",
                    display_name(Some(path))
                ),
                SaveTarget::HasRecovery(path) => format!(
                    "“{}” has unsaved changes from an earlier session. Open it to recover or \
                     discard them first, or save the template under another name.",
                    display_name(Some(path))
                ),

                SaveTarget::Ready(path) | SaveTarget::Confirm(path) | SaveTarget::Failed(path) => {
                    format!(
                        "Could not save the template “{}”: caditor ran into an internal error while \
                     checking the location. Try again, or choose another name.",
                        display_name(Some(path))
                    )
                }
            }),
        };

        model.set_notice(refusal);
    }

    pub(super) fn save_template(&mut self, path: PathBuf, model: &Model) {
        let document = model.document().clone();
        let failed = path.clone();

        self.spawn_write(
            WriteKind::Template,
            path.clone(),
            move || Event::TemplateSaved {
                result: save(&document, &path),
                path,
            },
            move || Event::TemplateSaved {
                path: failed,
                result: Err(SaveError::Unconvertible),
            },
        );
    }

    pub(super) fn template_saved(
        &mut self,
        path: &Path,
        result: Result<(), SaveError>,
        model: &mut Model,
    ) {
        let name = display_name(Some(path));
        match result {
            Ok(()) => {
                model.set_notice(Notice::success(format!(
                    "Saved “{name}” as a template. New from template starts a model from it, and \
                     Preferences can make New model start from it."
                )));
                self.list_templates(None, model);
            }

            Err(error) => model.set_notice(Notice::failure(format!(
                "Could not save the template “{name}”: {error}."
            ))),
        }
    }
}

pub fn menu(ui: &mut Ui, files: &Files, entries: &mut MenuEntries<'_>, actions: &mut Vec<Action>) {
    menu_bar::submenu(ui, icons::TEMPLATE, NEW_FROM_TEMPLATE, |ui| {
        for path in files.templates.listed() {
            let name = title(&display_name(Some(path)));
            let item = widgets::menu_item(ui, icons::TEMPLATE, &name, None).on_hover_text(format!(
                "Start a new untitled model as a copy of {}",
                path.display()
            ));

            if item.clicked() {
                actions.push(Action::File(FileCommand::NewFromTemplate(Some(
                    path.clone(),
                ))));
            }
        }

        if files.templates.listed().is_empty() {
            ui.label(widgets::muted(NO_TEMPLATES, ui));
        }

        ui.separator();
        entries.items(ui, [Command::NewFromTemplate, Command::SaveAsTemplate]);
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use caditor_file::Settings;

    use super::{Templates, UnusableTemplate, default_template, title, write_default_template};

    #[test]
    fn a_default_template_names_a_file_inside_the_templates_folder() {
        let templates = Templates::in_config(Some(Path::new("config")));

        assert_eq!(
            templates.path_of("Base.caditor"),
            Ok(Path::new("config").join("templates").join("Base.caditor"))
        );
        assert_eq!(
            templates.path_of("../Base.caditor"),
            Err(UnusableTemplate::NotAFileName)
        );
        assert_eq!(templates.path_of(""), Err(UnusableTemplate::NotAFileName));
        assert_eq!(
            Templates::in_config(None).path_of("Base.caditor"),
            Err(UnusableTemplate::NoFolder)
        );
        assert_eq!(title("Base.caditor"), "Base");
    }

    #[test]
    fn the_default_template_round_trips_through_the_settings() {
        let mut settings = Settings::default();

        write_default_template(Some("Base.caditor"), &mut settings);

        assert_eq!(default_template(&settings).as_deref(), Some("Base.caditor"));

        write_default_template(None, &mut settings);

        assert_eq!(default_template(&settings), None);
    }
}
