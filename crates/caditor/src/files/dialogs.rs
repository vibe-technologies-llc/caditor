use std::{
    path::Path,
    time::{Duration, Instant},
};

use caditor_file::{JournalWriter, Recovered};
use egui::{Sides, Ui};

use super::{
    DiscardPrompt, ExportWait, FileCommand, Files, GuardChoice, Intent, Origin,
    OutsideChangeChoice, Replacement, Report, on_disk::ReloadChoice,
};
use crate::{
    appearance::{self, SPACE_S},
    commands::Command,
    history,
    model::{Model, display_name},
    widgets::{self, DialogBody, DialogWidth, Tone},
};

const QUIT_ANYWAY_AFTER: Duration = Duration::from_secs(5);
const REPORT_HEIGHT: widgets::ListHeight = widgets::ListHeight::Medium;
const REPLACED_HEIGHT: widgets::ListHeight = widgets::ListHeight::Short;
const RESTORE_SUPPRESSED_HINT: &str = "Restore with every feature suppressed, for a model that \
                                       made caditor stop. Unsuppress features one at a time, or \
                                       Undo to bring them all back.";
const KEEP_AND_OPEN_HINT: &str = "Open the model as last saved and leave these changes untouched \
                                  where they are, so the computer or session that made them keeps \
                                  them. This window keeps its own recovery file elsewhere.";

pub(super) fn opening(ctx: &egui::Context, path: &Path, origin: Origin) -> Option<FileCommand> {
    let name = display_name(Some(path));
    let (title, doing, cancel) = match origin {
        Origin::File => (
            format!("Opening “{name}”…"),
            "Reading the model and checking it for unsaved work…",
            "Stop opening it and keep the current model",
        ),
        Origin::Reload => (
            format!("Reloading “{name}”…"),
            "Reading the model as it is on disk now…",
            "Stop reloading it and keep the model shown here",
        ),
        Origin::Template | Origin::DefaultTemplate => (
            format!("Starting from “{name}”…"),
            "Reading the template…",
            "Stop reading the template and keep the current model",
        ),
    };

    let response = widgets::dialog(ctx, "opening", &title, DialogWidth::Medium, |ui| {
        widgets::dialog_body(ui, |ui| {
            widgets::progress(doing).wrapping().show(ui);
        });
        widgets::footer(ui, |ui| {
            ui.add(widgets::button("Cancel"))
                .on_hover_text(cancel)
                .clicked()
        })
    });
    (response.inner || response.should_close()).then_some(FileCommand::CancelOpen)
}

pub(super) fn guard(ctx: &egui::Context, model: &Model, intent: &Intent) -> Option<GuardChoice> {
    let name = model.display_name();
    let (consequence, discard) = match intent {
        Intent::Quit => (
            "If you close without saving, your changes will be lost.",
            "Close without saving",
        ),
        Intent::New
        | Intent::Empty
        | Intent::Template(_)
        | Intent::Sample(_)
        | Intent::Open(_)
        | Intent::Reload(_)
        | Intent::Restore { .. }
        | Intent::Replace(_) => (
            "If you continue without saving, your changes will be lost.",
            "Continue without saving",
        ),
    };
    let save = if model.path().is_some() {
        Command::Save.title()
    } else {
        Command::SaveAs.title()
    };
    let title = format!("Save changes to “{name}”?");

    let response = widgets::dialog(ctx, "unsaved-changes", &title, DialogWidth::Medium, |ui| {
        widgets::dialog_body(ui, |ui| {
            ui.label(consequence);
        });
        widgets::footer_split(
            ui,
            |ui| {
                ui.add(widgets::danger_button(discard))
                    .clicked()
                    .then_some(GuardChoice::DontSave)
            },
            |ui| {
                if ui.add(widgets::primary_button(ui, save)).clicked() {
                    return Some(GuardChoice::Save);
                }
                ui.add(widgets::button("Cancel"))
                    .clicked()
                    .then_some(GuardChoice::Cancel)
            },
        )
    });
    let closed = response.should_close().then_some(GuardChoice::Cancel);
    response.inner.or(closed)
}

pub(super) fn closing(ctx: &egui::Context, since: Instant) -> Option<FileCommand> {
    let waited = since.elapsed();

    if waited < QUIT_ANYWAY_AFTER {
        ctx.request_repaint_after(QUIT_ANYWAY_AFTER.saturating_sub(waited));
    }

    let slow = waited >= QUIT_ANYWAY_AFTER;
    widgets::waiting_dialog(ctx, "closing", "Closing…", |ui| {
        widgets::dialog_body(ui, |ui| {
            widgets::progress("Finishing writing to disk…")
                .wrapping()
                .show(ui);

            if slow {
                ui.label("This is taking longer than usual, for example because the disk is slow.");
            }
        });

        if !slow {
            return None;
        }
        widgets::footer_split(
            ui,
            |ui| {
                ui.add(widgets::danger_button("Quit anyway"))
                    .on_hover_text(
                        "The changes you chose not to save may be offered for recovery the next \
                         time caditor starts.",
                    )
                    .clicked()
                    .then_some(FileCommand::QuitAnyway)
            },
            |_| None,
        )
    })
}

pub(super) fn finishing_exports(
    ctx: &egui::Context,
    running: &[String],
    cancellable: bool,
    waiting: &ExportWait,
) -> Option<FileCommand> {
    let waited = waiting.since.elapsed();
    let uncancellable = waiting.stopping || !cancellable;

    let slow = uncancellable && waited >= QUIT_ANYWAY_AFTER;

    if uncancellable && !slow {
        ctx.request_repaint_after(QUIT_ANYWAY_AFTER.saturating_sub(waited));
    }

    let response = widgets::dialog(
        ctx,
        "closing-exports",
        "Closing…",
        DialogWidth::Medium,
        |ui| {
            widgets::dialog_body(ui, |ui| {
                for description in running {
                    widgets::progress(description).wrapping().show(ui);
                }

                let explanation = match (cancellable, waiting.stopping) {
                    (false, _) => "caditor closes as soon as the file is written.",

                    (true, true) => {
                        "Stopping the export. caditor closes as soon as it has stopped."
                    }

                    (true, false) => {
                        "caditor closes when the export is done. Cancelling it writes no file."
                    }
                };

                ui.label(widgets::muted(explanation, ui));
            });
            widgets::footer_split(
                ui,
                |ui| {
                    if slow {
                        ui.add(widgets::danger_button("Quit anyway"))
                            .on_hover_text(
                                "What is still being written is left unfinished and may leave a \
                             temporary file beside the place it was writing to.",
                            )
                            .clicked()
                            .then_some(FileCommand::QuitAnyway)
                    } else if uncancellable {
                        None
                    } else {
                        ui.add(widgets::danger_button("Cancel export and quit"))
                            .on_hover_text(
                                "Stop the export without writing the file, then close caditor",
                            )
                            .clicked()
                            .then_some(FileCommand::StopExportsAndQuit)
                    }
                },
                |ui| {
                    ui.add(widgets::primary_button(ui, "Don't quit"))
                        .on_hover_text("Keep caditor open and let the writing carry on")
                        .clicked()
                        .then_some(FileCommand::KeepExporting)
                },
            )
        },
    );
    let closed = response
        .should_close()
        .then_some(FileCommand::KeepExporting);
    response.inner.or(closed)
}

pub(super) fn confirm_replace(ctx: &egui::Context, replacement: &Replacement) -> Option<bool> {
    let kind = replacement.kind();
    let replaced = replacement.replaced();
    let folder = replaced
        .first()
        .and_then(|path| path.parent())
        .map(|folder| folder.display().to_string())
        .unwrap_or_default();
    let title = match replaced {
        [only] => format!("Replace “{}”?", display_name(Some(only))),
        _ => format!("Replace {} {kind}s?", replaced.len()),
    };

    let response = widgets::dialog(ctx, "replace-model", &title, DialogWidth::Medium, |ui| {
        if let [only] = replaced {
            let name = display_name(Some(only));

            widgets::dialog_body(ui, |ui| {
                ui.label(format!(
                    "A {kind} named “{name}” already exists in “{folder}”. Replacing it \
                     overwrites what it holds."
                ));
            });
        } else {
            ui.label(format!(
                "These {} {kind}s already exist in “{folder}”. Replacing them overwrites what \
                 they hold.",
                replaced.len()
            ));
            ui.add_space(SPACE_S);
            widgets::card(ui, |ui| {
                DialogBody::default()
                    .list(ui.ctx(), REPLACED_HEIGHT)
                    .show(ui, |ui| {
                        for path in replaced {
                            ui.add(egui::Label::new(display_name(Some(path))).wrap());
                        }
                    });
            });
        }
        widgets::footer(ui, |ui| {
            if ui.add(widgets::primary_button(ui, "Replace")).clicked() {
                return Some(true);
            }
            ui.add(widgets::button("Cancel")).clicked().then_some(false)
        })
    });
    let closed = response.should_close().then_some(false);
    response.inner.or(closed)
}

pub(super) fn changed_on_disk(ctx: &egui::Context, path: &Path) -> Option<OutsideChangeChoice> {
    let name = display_name(Some(path));
    let title = format!("“{name}” was changed by another program");
    let response = widgets::dialog(ctx, "changed-on-disk", &title, DialogWidth::Medium, |ui| {
        widgets::dialog_body(ui, |ui| {
            ui.label(format!(
                "Since you opened “{name}”, another program, such as a sync client or caditor on \
                 another computer, saved over it. Replacing it keeps that version in the file's \
                 Version History, where you can restore it. Saving a copy leaves the file as it \
                 is."
            ));
        });
        widgets::footer_split(
            ui,
            |ui| {
                ui.add(widgets::button("Replace"))
                    .on_hover_text("Save over the file; its current contents become a version")
                    .clicked()
                    .then_some(OutsideChangeChoice::Replace)
            },
            |ui| {
                if ui
                    .add(widgets::primary_button(ui, "Save a copy…"))
                    .clicked()
                {
                    return Some(OutsideChangeChoice::SaveCopy);
                }
                ui.add(widgets::button("Cancel"))
                    .clicked()
                    .then_some(OutsideChangeChoice::Cancel)
            },
        )
    });
    let closed = response
        .should_close()
        .then_some(OutsideChangeChoice::Cancel);
    response.inner.or(closed)
}

pub(super) fn reload_prompt(ctx: &egui::Context, path: &Path) -> Option<ReloadChoice> {
    let name = display_name(Some(path));
    let title = format!("Reload “{name}” and discard your changes?");
    let response = widgets::dialog(ctx, "reload-from-disk", &title, DialogWidth::Medium, |ui| {
        widgets::dialog_body(ui, |ui| {
            ui.label(format!(
                "Another program, such as a sync client or caditor on another computer, saved \
                 over “{name}”. Reloading opens that version here, and the changes you have not \
                 saved are lost: they are not kept as a version or for recovery. Saving a copy \
                 keeps them in a file of their own first."
            ));
        });
        widgets::footer_split(
            ui,
            |ui| {
                ui.add(widgets::danger_button("Reload and discard"))
                    .on_hover_text("Open the file as it is on disk; your unsaved changes are lost")
                    .clicked()
                    .then_some(ReloadChoice::Discard)
            },
            |ui| {
                if ui
                    .add(widgets::primary_button(ui, "Save a copy…"))
                    .on_hover_text("Save your changes under another name, then reload the file")
                    .clicked()
                {
                    return Some(ReloadChoice::SaveCopy);
                }
                ui.add(widgets::button("Cancel"))
                    .clicked()
                    .then_some(ReloadChoice::Cancel)
            },
        )
    });
    let closed = response.should_close().then_some(ReloadChoice::Cancel);
    response.inner.or(closed)
}

pub(super) fn show_report(ctx: &egui::Context, report: &Report) -> Option<FileCommand> {
    let response = widgets::dialog(
        ctx,
        "file-report",
        &report.heading,
        DialogWidth::Medium,
        |ui| {
            if let Some(intro) = report.intro {
                ui.label(intro);
            }

            widgets::card(ui, |ui| {
                DialogBody::default()
                    .list(ui.ctx(), REPORT_HEIGHT)
                    .show(ui, |ui| {
                        let tokens = appearance::tokens(ui);

                        for (index, issue) in report.issues.iter().enumerate() {
                            if index > 0 {
                                ui.add_space(SPACE_S);
                            }

                            ui.horizontal_top(|ui| {
                                widgets::icon_label(
                                    ui,
                                    Tone::Info.icon(),
                                    Tone::Info.color(&tokens),
                                );
                                ui.add(egui::Label::new(issue.as_str()).wrap());
                            });
                        }
                    });
            });
            widgets::footer(ui, |ui| ui.add(widgets::primary_button(ui, "OK")).clicked())
        },
    );
    (response.inner || response.should_close()).then_some(FileCommand::DismissReport)
}

pub(super) fn recovery(ctx: &egui::Context, files: &Files) -> Option<FileCommand> {
    let response = widgets::dialog(
        ctx,
        "recovery",
        "Recover unsaved work",
        DialogWidth::Medium,
        |ui| {
            let from_elsewhere = files
                .recoverable
                .iter()
                .any(|candidate| !candidate.recovered.writer.is_ended_here());

            ui.label(if from_elsewhere {
                "These changes were never saved. Some were made on another computer or in \
                 another caditor session; restore those here only once you are done with them \
                 there."
            } else {
                "caditor closed before these changes were saved."
            });

            let mut command = None;

            widgets::dialog_body(ui, |ui| {
                for candidate in &files.recoverable {
                    widgets::card(ui, |ui| {
                        if let Some(chosen) = recovery_row(ui, files, &candidate.recovered) {
                            command = Some(chosen);
                        }
                    });
                }
            });

            let count = files
                .recoverable
                .iter()
                .filter(|candidate| candidate.recovered.writer.is_ended_here())
                .count();
            let (from_here, only_these) = if count < files.recoverable.len() {
                (
                    " from this computer",
                    " Changes from another computer or session stay offered.",
                )
            } else {
                ("", "")
            };

            if files.confirm_discard == Some(DiscardPrompt::All) {
                let prompt = match count {
                    1 => format!(
                        "Discard these recovered changes{from_here} permanently? This cannot be \
                         undone.{only_these}"
                    ),
                    count => format!(
                        "Discard all {count} recovered models{from_here} permanently? This \
                         cannot be undone.{only_these}"
                    ),
                };

                widgets::callout(ui, Tone::Warning, |ui| {
                    ui.label(prompt);
                });
                command = command.or(widgets::footer_split(
                    ui,
                    |ui| {
                        ui.add(widgets::danger_button("Discard all"))
                            .on_hover_text("Permanently delete every recovered model listed above.")
                            .clicked()
                            .then_some(FileCommand::DiscardAll)
                    },
                    |ui| {
                        ui.add(widgets::primary_button(ui, "Keep"))
                            .clicked()
                            .then_some(FileCommand::KeepRecovered)
                    },
                ));
            } else {
                command = command.or(widgets::footer_split(
                    ui,
                    |ui| {
                        if count == 0 {
                            return None;
                        }
                        ui.add(widgets::danger_button("Discard all…"))
                            .on_hover_text(
                                "Permanently delete every recovered model from this computer \
                                 listed here so they are not offered again.",
                            )
                            .clicked()
                            .then_some(FileCommand::AskDiscardAll)
                    },
                    |ui| {
                        ui.add(widgets::button("Decide later"))
                            .on_hover_text(
                                "These changes will be offered again the next time caditor starts.",
                            )
                            .clicked()
                            .then_some(FileCommand::HideRecovery)
                    },
                ));
            }
            command
        },
    );
    let closed = response.should_close().then_some(FileCommand::HideRecovery);
    response.inner.or(closed)
}

fn recovery_row(ui: &mut Ui, files: &Files, recovered: &Recovered) -> Option<FileCommand> {
    let name = match &recovered.file {
        Some(file) => display_name(Some(file)),
        None => "Untitled model".to_owned(),
    };

    ui.label(widgets::strong(name));

    let changes = match recovered.changes() {
        0 => "No unsaved changes".to_owned(),
        1 => "1 unsaved change".to_owned(),
        count => format!("{count} unsaved changes"),
    };
    let when = recovered
        .modified
        .map(|modified| format!(", last one {}", history::ago(modified)))
        .unwrap_or_default();

    ui.label(widgets::muted(format!("{changes}{when}"), ui));

    if let Some(file) = &recovered.file {
        ui.label(widgets::muted(file.display().to_string(), ui));
    }

    if let Some(note) = written_elsewhere(recovered.writer) {
        widgets::callout(ui, Tone::Warning, |ui| {
            ui.label(note);
        });
    }

    for issue in &recovered.issues {
        widgets::callout(ui, Tone::Warning, |ui| {
            ui.label(issue);
        });
    }

    let journal = recovered.journal.clone();
    let here = recovered.writer.is_ended_here();

    ui.add_space(SPACE_S);

    if files.confirm_discard.as_ref() == Some(&DiscardPrompt::One(journal.clone())) {
        ui.label(if here {
            "Discard these changes permanently?"
        } else {
            "Discard these changes permanently? The computer or session that made them loses \
             them too."
        });

        let discarding = journal.clone();
        let (discard, keep) = Sides::new().show(
            ui,
            |ui| {
                ui.add(widgets::danger_button("Discard"))
                    .clicked()
                    .then_some(FileCommand::Discard(discarding))
            },
            |ui| {
                ui.add(widgets::primary_button(ui, "Keep"))
                    .clicked()
                    .then_some(FileCommand::KeepRecovered)
            },
        );

        return discard.or(keep);
    }
    ui.horizontal_wrapped(|ui| {
        let restore = if here { "Restore" } else { "Restore here" };

        if ui.add(widgets::primary_button(ui, restore)).clicked() {
            return Some(FileCommand::Restore(journal));
        }

        if ui
            .add(widgets::button("Restore suppressed"))
            .on_hover_text(RESTORE_SUPPRESSED_HINT)
            .clicked()
        {
            return Some(FileCommand::RestoreSuppressed(journal));
        }

        if !here
            && recovered.file.is_some()
            && ui
                .add(widgets::button("Keep them and open"))
                .on_hover_text(KEEP_AND_OPEN_HINT)
                .clicked()
        {
            return Some(FileCommand::KeepAndOpen(journal));
        }
        ui.add(widgets::button("Discard…"))
            .clicked()
            .then_some(FileCommand::AskDiscard(journal))
    })
    .inner
}

fn written_elsewhere(writer: JournalWriter) -> Option<&'static str> {
    match writer {
        JournalWriter::EndedHere => None,
        JournalWriter::AnotherComputer => Some(
            "Made on another computer: this folder is shared with it, perhaps by a sync service. \
             That computer may still be working on these changes. Restore them here only if you \
             are done there; otherwise keep them, and caditor leaves them untouched.",
        ),
        JournalWriter::RunningHere => Some(
            "Another caditor still running on this computer may be working on these changes. \
             Restore them here only if it is not; otherwise keep them, and caditor leaves them \
             untouched.",
        ),
        JournalWriter::Unknown => Some(
            "caditor cannot tell which computer made these changes: an earlier version of \
             caditor wrote them, or a computer that could not be identified. If another computer \
             shares this folder, it may still be working on them; otherwise restore them here.",
        ),
    }
}
