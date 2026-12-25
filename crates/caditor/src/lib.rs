#![recursion_limit = "256"]

mod about;
mod analysis;
mod analysis_panel;
mod annotation_layout;
mod annotations;
mod app;
mod assistant;
mod assistant_panel;
mod backdrop;
mod blend_curving;
mod blend_panel;
mod blend_tools;
mod bodies;
mod bodies_tree;
mod body_appearance;
mod body_groups;
mod body_picks;
mod body_reach;
mod body_selection;
mod body_snap;
mod box_selection;
mod canvas_guidance;
mod centre_aim;
mod cli;
mod clipboard;
mod cloud;
mod cloud_dialog;
mod cloud_parts;
mod coil_panel;
mod coil_tools;
mod colour_selector;
#[cfg(test)]
mod colour_vision;
mod comb;
mod comb_panel;
mod combine_panel;
mod combine_tools;
mod commands;
mod completion;
mod configuration_export;
mod configurations;
mod constraint_names;
mod constraint_palette;
mod constraint_remedies;
mod constraint_trial;
mod contained;
#[cfg(test)]
mod conventions_tests;
mod curve_track;
mod datum_panel;
mod datum_tools;
mod defender;
mod delete_face_panel;
mod delete_face_tools;
mod dimensioning;
mod display;
mod display_picker;
mod display_style;
mod draft_panel;
mod draft_tools;
mod drag_solver;
mod drawing;
mod drawing_auxiliaries;
mod drawing_export;
mod drawing_revisions;
mod drawing_section_arms;
mod drawing_section_faces;
mod drawing_section_steps;
mod drawing_sets;
mod drawings_panel;
mod drop_target;
mod editing;
mod emboss_panel;
mod emboss_tools;
mod export;
mod extrusion_detection;
mod faceting;
mod feature_clipboard;
mod feature_fields;
mod feature_groups;
mod feature_links;
mod feature_tree;
mod feature_values;
mod field;
mod file_drops;
mod files;
mod filleting;
mod first_pick;
mod flip_verdicts;
mod fusion_app;
#[cfg(feature = "fuzzing")]
pub mod fuzzing;
mod gear_panel;
mod gearing;
mod graphics;
mod guide;
mod guide_panel;
mod handle_snap;
mod headless;
mod helix_panel;
mod helix_tools;
mod history;
mod hole_handles;
mod hole_on_curve;
mod hole_panel;
mod hole_placement;
mod hole_tools;
mod home;
mod icons;
mod image_export;
mod image_handles;
mod image_panel;
mod image_textures;
mod image_tools;
mod import;
mod import_options;
mod import_panel;
mod import_unit;
mod inference;
mod interference;
mod interference_panel;
mod isocurve_panel;
mod isocurves;
mod last_values;
mod leaving_out;
mod lighting;
mod lighting_panel;
mod loft_panel;
mod loft_tools;
mod logging;
mod logo;
mod look_at;
mod manipulator;
mod mate_panel;
mod mate_tools;
mod mcp;
mod measure;
mod measure_panel;
mod measurement_panel;
mod measurement_tools;
mod menu_bar;
mod messages;
mod mirror_panel;
mod mirror_tools;
mod mirroring;
mod model;
mod model_dimensions;
mod model_properties;
mod modifying;
mod move_face_panel;
mod move_face_tools;
mod move_manipulator;
mod move_panel;
mod move_tools;
mod new_sketch_panel;
mod offers;
mod offset_face_panel;
mod offset_face_tools;
mod offset_preview;
mod offsetting;
mod onboarding;
mod outlining;
mod overlay;
mod paint_selection;
mod pair_reading;
mod palette;
mod panels;
mod parameter_table;
mod pasting;
mod pattern_panel;
mod pattern_tools;
mod patterning;
mod pick_list;
mod pipe_panel;
mod pipe_tools;
mod place_handles;
mod placement;
mod plane_selector;
mod preferences;
mod primitive_panel;
mod primitive_tools;
mod principal_tree;
mod projecting;
mod properties_panel;
mod queued;
mod reach;
mod reach_handles;
mod reference_picking;
mod reference_rows;
mod removal;
mod repeating;
mod replace_face_panel;
mod replace_face_tools;
mod reversing;
mod rib_panel;
mod rib_tools;
mod ribbon;
mod samples;
mod save_preview;
mod saved_views;
mod scale_model;
mod scale_panel;
mod scale_tools;
mod scene;
mod scene_cache;
mod scene_description;
mod section;
mod section_panel;
mod sectioned_screen;
mod selection;
mod selection_sets;
mod shape_modes;
mod shapes;
mod sheet_canvas;
mod sheet_crops;
mod sheet_export;
mod sheet_tools;
mod sheet_views;
mod shell_panel;
mod shell_tools;
mod shortcut_editor;
mod similar;
mod size_steps;
mod sketch_drag;
mod sketch_handles;
mod sketch_pattern_arrows;
mod sketch_pattern_panel;
mod sketch_pattern_tools;
mod sketch_placement;
mod sketch_status;
mod sketch_toolbar;
mod sketch_tools;
mod slicer;
mod snap;
mod snap_index;
mod snapshot;
mod solid_panel;
mod solid_tools;
mod split_face_panel;
mod split_face_tools;
mod split_panel;
mod split_tools;
mod start_card;
mod startup_check;
mod status_bar;
mod stepping;
mod sweep_tools;
mod symmetric_drawing;
mod tangent_circling;
mod text_panel;
mod texting;
mod themes;
mod thread_panel;
mod thread_tools;
mod tidy_panel;
mod tidying;
mod toggles;
mod toolbar;
mod tracking;
mod tree_row;
mod trimming;
mod turn_handles;
mod typed_point;
#[cfg(test)]
mod ui_tests;
mod undo_history;
mod units;
mod upload_badge;
mod value_gauges;
mod value_handles;
mod value_shapes;
mod variants;
mod version_preview;
mod view_aids;
mod view_cube;
mod view_history;
mod view_menu;
mod viewport;
mod visibility;
mod window_frame;

use std::{path::PathBuf, process::ExitCode};

use anyhow::Result;
use caditor_desktop::{browser, portal, reveal, system_settings, window_export};
use caditor_document::Document;
use caditor_file::StorageConfig;
use caditor_ui::{
    appearance, canvas, dialog_parts, font_fallbacks, fonts, island, layout, scene_palette, widgets,
};
use winit::event_loop::EventLoop;

use crate::{
    app::{App, AppEvent},
    cli::Invocation,
    files::{Files, FilesConfig, NativeDialogs},
    logging::Logging,
    model::{Model, Notice, PanicFlush, Services},
    preferences::Preferences,
};

pub fn run() -> Result<ExitCode> {
    #[cfg(windows)]
    caditor_windows::attach_parent_console();

    let open = match Invocation::parse(std::env::args_os().skip(1)) {
        Invocation::Run { open } => open,
        Invocation::Convert(conversion) => return headless::run(&conversion),
        Invocation::Serve(serving) => return mcp::run(&serving),
        Invocation::ConnectMcp { port } => return mcp::bridge::connect_stdio(port),

        Invocation::Version => {
            println!("{}", about::version_line());
            return Ok(ExitCode::SUCCESS);
        }

        Invocation::Help => {
            print!("{}", cli::usage());
            return Ok(ExitCode::SUCCESS);
        }

        Invocation::Refused(reason) => return Ok(refused(&reason)),
    };
    let state_dir = caditor_file::state_dir();
    let logging = Logging::start(state_dir.as_deref());

    let result = run_session(open, state_dir, &logging);

    if let Err(error) = &result {
        log::error!("{error:#}");
        logging::show_failure(&logging::failure_text(error, logging.path()));
    }

    logging.end();
    result.map(|()| ExitCode::SUCCESS)
}

fn refused(reason: &str) -> ExitCode {
    let logging = Logging::start(caditor_file::state_dir().as_deref());

    log::error!("{reason}");
    logging::show_failure(&logging::refusal_text(reason));
    logging.end();
    ExitCode::FAILURE
}

fn run_session(open: Option<PathBuf>, state_dir: Option<PathBuf>, logging: &Logging) -> Result<()> {
    let panic_flush = PanicFlush::default();

    caditor_file::crash::protect(&panic_flush, logging.ending());

    match &state_dir {
        Some(dir) => caditor_file::remember_checked_imports(dir),

        None => {
            log::warn!("no state directory, so unsaved work cannot be protected against a crash");
        }
    }

    let recovery_dir = state_dir.as_deref().map(caditor_file::recovery_dir);
    let stopped_before = state_dir
        .as_deref()
        .and_then(|dir| logging.earlier_unexpected_end(dir));

    let event_loop = EventLoop::<AppEvent>::with_user_event().build()?;
    let mut model = Model::new(
        Document::default(),
        Services {
            make_waker: app::waker_factory(event_loop.create_proxy()),
            storage: StorageConfig {
                recovery_dir: recovery_dir.clone(),
                ..StorageConfig::default()
            },
            panic_flush,
        },
    );

    model.draw_previews_on_save();

    if let Some(log) = &stopped_before {
        model.set_notice(Notice::warning(logging::unexpected_end_notice(log)));
    }

    let config_dir = caditor_file::config_dir();
    let files = Files::new(
        FilesConfig {
            state_dir,
            recovery_dir,
            config_dir: config_dir.clone(),
        },
        Box::new(NativeDialogs),
        app::waker_factory(event_loop.create_proxy()),
    );
    let (settings, problem) = config_dir
        .as_deref()
        .map(caditor_file::Settings::load_reporting)
        .unwrap_or_default();

    if let Some(problem) = &problem {
        model.set_notice(preferences::unreadable_notice(problem));
    }

    let preferences = Preferences::from_settings(settings);
    let mut app = App::new(model, files, preferences, open, event_loop.create_proxy());

    event_loop.run_app(&mut app)?;
    app.finish()
}
