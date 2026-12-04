use std::{fs, path::Path};

use caditor_document::Document;
use caditor_file::{Start, Storage, StorageConfig};
use tempfile::TempDir;

use super::{FILE_TIMEOUT, Harness, run_from_palette, sample_document};
use crate::{
    app::Workspace,
    files::FileCommand,
    model::Action,
    preferences::{PreferenceChange, PreferencesCommand},
    samples::Sample,
};

fn has_width(harness: &Harness) -> bool {
    harness.model.document().parameter_named("width").is_some()
}

fn notice_says(harness: &Harness, text: &str) -> bool {
    harness
        .model
        .notice()
        .is_some_and(|notice| notice.text.contains(text))
}

fn templates_folder(dir: &Path) -> std::path::PathBuf {
    dir.join("config").join("templates")
}

#[test]
fn a_model_saved_as_a_template_starts_untitled_copies() {
    let dir = TempDir::new().unwrap();
    let mut harness = Harness::with_directories(Some(dir.path()));
    let template = templates_folder(dir.path()).join("Bracket.caditor");

    harness.answer_dialog(Some(templates_folder(dir.path()).join("Bracket")));
    run_from_palette(&mut harness, "Save as template");
    harness.wait_until("the template is saved and listed", |harness| {
        notice_says(harness, "as a template") && !harness.files.templates().listed().is_empty()
    });

    assert!(template.is_file());
    assert_eq!(
        harness.files.templates().listed(),
        std::slice::from_ref(&template)
    );
    assert_eq!(harness.model.path(), None);

    harness.command(FileCommand::NewEmpty);

    assert!(!has_width(&harness));

    harness.answer_dialog(Some(template.clone()));
    run_from_palette(&mut harness, "New from template");
    harness.wait_until("the template is copied", has_width);

    let saved = fs::read(&template).unwrap();

    assert_eq!(harness.model.path(), None);
    assert!(!harness.model.is_dirty());

    harness.edit_width("55 mm");

    assert_eq!(fs::read(&template).unwrap(), saved);
}

#[test]
fn new_model_starts_from_the_default_template_until_it_is_gone() {
    let dir = TempDir::new().unwrap();
    let mut harness = Harness::with_directories(Some(dir.path()));
    let folder = templates_folder(dir.path());
    let template = folder.join("Base.caditor");

    fs::create_dir_all(&folder).unwrap();
    caditor_file::save(&sample_document().unwrap(), &template, false).unwrap();

    harness.command(FileCommand::NewEmpty);
    harness.perform(Action::Preferences(PreferencesCommand::Change(
        PreferenceChange::DefaultTemplate(Some("Base.caditor".to_owned())),
    )));
    harness.command(FileCommand::New);
    harness.wait_until("the default template is copied", has_width);

    assert_eq!(harness.model.path(), None);

    fs::remove_file(&template).unwrap();
    harness.command(FileCommand::New);
    harness.wait_until("the missing template is reported", |harness| {
        notice_says(harness, "Could not start from the template “Base.caditor”")
    });

    assert!(harness.model.is_empty_and_untitled());
    assert!(notice_says(&harness, "Preferences"));
}

#[test]
fn an_unreadable_template_leaves_an_empty_model_and_says_why() {
    let dir = TempDir::new().unwrap();
    let mut harness = Harness::with_directories(Some(dir.path()));
    let folder = templates_folder(dir.path());
    let template = folder.join("Broken.caditor");

    fs::create_dir_all(&folder).unwrap();
    fs::write(&template, b"not a model").unwrap();

    harness.command(FileCommand::NewFromTemplate(Some(template)));
    harness.wait_until("the unreadable template is reported", |harness| {
        notice_says(harness, "A new empty model was started instead")
    });

    assert!(harness.model.is_empty_and_untitled());
}

#[test]
fn preferences_choose_the_template_new_model_starts_from() {
    let dir = TempDir::new().unwrap();
    let mut harness = Harness::with_directories(Some(dir.path()));
    let folder = templates_folder(dir.path());

    fs::create_dir_all(&folder).unwrap();
    caditor_file::save(
        &sample_document().unwrap(),
        &folder.join("Base.caditor"),
        false,
    )
    .unwrap();

    harness.perform(Action::Preferences(PreferencesCommand::Show));
    harness.wait_until("the templates are listed", |harness| {
        !harness.files.templates().listed().is_empty()
    });
    harness.click("An empty model");
    harness.click("Base");

    assert_eq!(
        harness.workspace.preferences.default_template.as_deref(),
        Some("Base.caditor")
    );
    assert!(harness.shows("Base"));
}

#[test]
fn a_model_edited_while_the_templates_were_listed_is_not_replaced_without_asking() {
    let dir = TempDir::new().unwrap();
    let mut harness = Harness::with_directories(Some(dir.path()));
    let folder = templates_folder(dir.path());
    let template = folder.join("Empty.caditor");

    fs::create_dir_all(&folder).unwrap();
    caditor_file::save(&Document::default(), &template, false).unwrap();

    let release = harness.files.hold_jobs();

    harness.answer_dialog(Some(template));
    harness.command(FileCommand::NewFromTemplate(None));

    let clean_when_asked = !harness.model.is_dirty();

    harness.edit_width("55 mm");
    release.send(()).unwrap();
    harness.wait_until("the unsaved changes are asked about", |harness| {
        harness.shows("Save changes to “Untitled”?")
    });

    assert!(clean_when_asked);
    assert!(has_width(&harness));

    harness.click("Cancel");

    assert!(has_width(&harness));
    assert_eq!(harness.expression_text("width"), "55 mm");
}

#[cfg(unix)]
#[test]
fn save_as_template_through_a_link_to_the_open_model_refuses_and_keeps_its_versions() {
    let dir = TempDir::new().unwrap();
    let plate = Sample::Plate.document().unwrap();

    let mut harness = Harness::starting(Some(dir.path()), plate, Workspace::new());
    let path = dir.path().join("plate.caditor");
    let link = dir.path().join("template-link.caditor");

    harness.answer_dialog(Some(path.clone()));
    harness.command(FileCommand::SaveAs);
    harness.wait_until("the model is saved", |harness| {
        harness.model.path().is_some() && !harness.model.is_saving()
    });
    harness.edit_width("45 mm");
    harness.command(FileCommand::Save);
    harness.wait_until("the change is saved", |harness| !harness.model.is_dirty());
    harness.edit_width("47 mm");
    harness.command(FileCommand::Save);
    harness.wait_until("the second change is saved", |harness| {
        !harness.model.is_dirty()
    });

    let versions = caditor_file::history(&path).unwrap().versions.len();
    let saved = fs::read(&path).unwrap();

    std::os::unix::fs::symlink(&path, &link).unwrap();
    harness.answer_dialog(Some(link));
    run_from_palette(&mut harness, "Save as template");
    harness.wait_until("the template is refused", |harness| {
        notice_says(harness, "is the open model's own file")
    });

    assert!(versions >= 2);
    assert_eq!(fs::read(&path).unwrap(), saved);
    assert_eq!(
        caditor_file::history(&path).unwrap().versions.len(),
        versions
    );
    assert_eq!(harness.model.path(), Some(path.as_path()));
}

#[test]
fn save_as_template_refuses_a_model_open_in_another_window() {
    let dir = TempDir::new().unwrap();
    let other_path = templates_folder(dir.path()).join("Held.caditor");

    fs::create_dir_all(templates_folder(dir.path())).unwrap();
    caditor_file::save(&Document::default(), &other_path, false).unwrap();

    let other = Storage::spawn(
        StorageConfig {
            recovery_dir: Some(dir.path().join("recovery")),
            ..StorageConfig::default()
        },
        Start {
            file: Some(other_path.clone()),
            on_disk: None,
            loaded_with_problems: false,
            base: Document::default(),
            folded: 0,
            entries: Vec::new(),
            replaces: None,
            after: None,
        },
        || {},
    )
    .unwrap();

    assert!(other.flusher().flush(FILE_TIMEOUT));

    let mut harness = Harness::with_directories(Some(dir.path()));
    let before = fs::read(&other_path).unwrap();

    harness.answer_dialog(Some(other_path.clone()));
    run_from_palette(&mut harness, "Save as template");
    harness.wait_until("the template is refused", |harness| {
        notice_says(harness, "open in another caditor window")
    });

    assert_eq!(fs::read(&other_path).unwrap(), before);
    assert!(other.close(true).wait(FILE_TIMEOUT));
}

#[test]
fn a_default_template_with_a_path_separator_names_the_setting() {
    let dir = TempDir::new().unwrap();
    let mut harness = Harness::with_directories(Some(dir.path()));

    harness.command(FileCommand::NewEmpty);
    harness.perform(Action::Preferences(PreferencesCommand::Change(
        PreferenceChange::DefaultTemplate(Some("../a.caditor".to_owned())),
    )));
    harness.command(FileCommand::New);
    harness.wait_until("the bad name is reported", |harness| {
        notice_says(
            harness,
            "Could not start from the default template “../a.caditor”",
        )
    });

    assert!(notice_says(&harness, "not a path"));
    assert!(notice_says(&harness, "Preferences"));
    assert!(!notice_says(&harness, "no templates folder"));
    assert!(harness.model.is_empty_and_untitled());
}
