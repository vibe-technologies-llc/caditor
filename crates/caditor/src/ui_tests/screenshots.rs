use std::{
    fs,
    io::BufWriter,
    path::{Path, PathBuf},
};

use caditor_document::{
    AxisReference, BlendKind, Datum, DatumAxis, Feature, FeatureId, FeatureKind, PrincipalAxis,
    SolidFeature,
};
use caditor_file::{JournalEntry, Start, Storage, StorageConfig};
use caditor_geometry::{Plane, Point2};
use caditor_render::{CutFace, SurfaceTarget, ViewportFrame, ViewportRenderer};
use caditor_sketch::{Constraint, Sketch};
use egui::{Event, Key, KeyboardShortcut, Modifiers, Pos2};
use tempfile::TempDir;

use super::{
    CAMERA_SETTLE, Harness, Painted, Wheel, add_block, add_peg, combine_nearly_touching_blocks,
    dimension_labels::crowded_round_the_radius_label, edit_free_sketch, entities_of_kind,
    entity_pickables, extruded_plate, run_from_palette, top_edge_along_x,
};
use crate::{
    app::Workspace,
    blend_tools,
    commands::{Command, StandardView},
    datum_tools,
    drawing_export::{DrawingCommand, DrawingSource, Layout},
    editing::{EditingCommand, Tool},
    export::{self, ExportCommand},
    files::FileCommand,
    gear_panel,
    history::HistoryCommand,
    hole_tools,
    image_export::ImageCommand,
    last_values::Starts,
    layout, mirror_tools,
    model::{Action, Notice},
    move_tools,
    panels::{Painting, Renaming},
    pattern_tools::{self, Shape},
    preferences::{
        PreferenceChange, Preferences, PreferencesCommand, PreferencesTab, SEARCH_FIELD, Theme,
        ViewChoice,
    },
    reference_picking::{Picking, Slot},
    samples::Sample,
    scale_tools,
    section::SectionTool,
    selection::{Pickable, Selection},
    shell_tools, shortcut_editor, sketch_toolbar, version_preview, view_cube,
};

const OUTPUT: &str = "CADITOR_SCREENSHOTS";
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const SAMPLES: u32 = 4;
const CLOSING_ESCAPES: usize = 4;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Gpu {
    fn open() -> Self {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("a graphics adapter is available");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("the adapter opens a device");
        Self { device, queue }
    }
}

#[derive(Clone, Copy)]
struct Look {
    name: &'static str,
    theme: &'static str,
    view: &'static str,
    high_contrast: bool,
    scale: f32,
}

const LOOKS: [Look; 14] = [
    Look {
        name: "dark",
        theme: "dark",
        view: "theme",
        high_contrast: false,
        scale: 1.0,
    },
    Look {
        name: "light",
        theme: "light",
        view: "theme",
        high_contrast: false,
        scale: 1.0,
    },
    Look {
        name: "dark-contrast",
        theme: "dark",
        view: "theme",
        high_contrast: true,
        scale: 1.0,
    },
    Look {
        name: "light-contrast",
        theme: "light",
        view: "theme",
        high_contrast: true,
        scale: 1.0,
    },
    Look {
        name: "dark-200",
        theme: "dark",
        view: "theme",
        high_contrast: false,
        scale: 2.0,
    },
    Look {
        name: "light-200",
        theme: "light",
        view: "theme",
        high_contrast: false,
        scale: 2.0,
    },
    Look {
        name: "dark-75",
        theme: "dark",
        view: "theme",
        high_contrast: false,
        scale: 0.75,
    },
    Look {
        name: "light-150",
        theme: "light",
        view: "theme",
        high_contrast: false,
        scale: 1.5,
    },
    Look {
        name: "paper",
        theme: "paper",
        view: "theme",
        high_contrast: false,
        scale: 1.0,
    },
    Look {
        name: "studio",
        theme: "studio",
        view: "theme",
        high_contrast: false,
        scale: 1.0,
    },
    Look {
        name: "slate",
        theme: "slate",
        view: "theme",
        high_contrast: false,
        scale: 1.0,
    },
    Look {
        name: "white-view",
        theme: "light",
        view: "white",
        high_contrast: false,
        scale: 1.0,
    },
    Look {
        name: "blue-grey-view",
        theme: "dark",
        view: "blue_grey",
        high_contrast: false,
        scale: 1.0,
    },
    Look {
        name: "studio-contrast",
        theme: "studio",
        view: "theme",
        high_contrast: true,
        scale: 1.0,
    },
];

impl Look {
    fn preferences(self, mut preferences: Preferences) -> Preferences {
        preferences.appearance.theme = Theme::from_key(self.theme).unwrap_or_default();
        preferences.appearance.view = ViewChoice::from_key(self.view).unwrap_or_default();
        preferences.appearance.high_contrast = self.high_contrast;
        preferences.appearance.scale = self.scale;
        preferences
    }
}

impl Harness {
    fn styled(look: Look, dir: &Path, first_run: bool) -> Self {
        let mut workspace = if first_run {
            Workspace::with_preferences(Preferences::from_settings(
                caditor_file::Settings::default(),
            ))
        } else {
            Workspace::new()
        };

        workspace.preferences = look.preferences(workspace.preferences.clone());

        let mut harness =
            Self::starting(Some(dir), caditor_document::Document::default(), workspace);

        harness.painted = Some(Painted {
            shapes: Vec::new(),
            pixels_per_point: 1.0,
        });
        harness.settle();
        harness
    }

    fn open_sample(&mut self, sample: Sample) {
        let session = self.model.session();

        self.command(FileCommand::OpenSample(sample));
        self.wait_until("the sample opens", |harness| {
            harness.model.session() != session
        });
        self.settle();
        self.workspace.viewport.advance(CAMERA_SETTLE);
        self.let_animations_finish();
    }

    fn still(&mut self) {
        self.workspace.viewport.advance(CAMERA_SETTLE);
        self.let_animations_finish();
        self.settle();
    }

    fn screenshot(&mut self, gpu: &Gpu, path: &Path) {
        self.still();

        let Some(painted) = self.painted.as_ref() else {
            return;
        };
        let device = &gpu.device;
        let queue = &gpu.queue;
        let pixels_per_point = painted.pixels_per_point;
        let width = super::SCREEN.width() as u32;
        let height = super::SCREEN.height() as u32;

        let primitives = self
            .context
            .tessellate(painted.shapes.clone(), pixels_per_point);

        let mut egui =
            egui_wgpu::Renderer::new(device, FORMAT, egui_wgpu::RendererOptions::PREDICTABLE);

        for (id, delta) in self.textures.whole() {
            egui.update_texture(device, queue, id, &delta);
        }

        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("screenshot"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

        let mut viewport = ViewportRenderer::new(device, FORMAT, SAMPLES);

        viewport.set_linear_resolve(true);
        viewport.set_background(self.workspace.viewport.canvas().background());

        let request = self.workspace.viewport.request(false);
        let frame =
            request
                .as_ref()
                .zip(self.workspace.viewport.scene())
                .map(|(request, scene)| ViewportFrame {
                    rect: request.rect,
                    view: &request.view,
                    scene,
                    pick_at: None,
                    pixels_per_point: request.pixels_per_point,
                });
        let _ = viewport.draw(
            device,
            queue,
            &mut encoder,
            &SurfaceTarget {
                view: &view,
                width,
                height,
            },
            frame.as_ref(),
        );

        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [width, height],
            pixels_per_point,
        };
        let prepared = egui.update_buffers(device, queue, &mut encoder, &primitives, &screen);

        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("egui"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();

            egui.render(&mut pass, &primitives, &screen);
        }

        let pitch = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screenshot readback"),
            size: u64::from(pitch * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(height),
                },
            },
            target.size(),
        );
        queue.submit(prepared.into_iter().chain([encoder.finish()]));
        buffer.map_async(wgpu::MapMode::Read, .., |result| {
            result.expect("the readback maps");
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the device finishes");

        let mapped = buffer.get_mapped_range(..).expect("the readback is mapped");
        let row = width as usize * 4;

        let pixels: Vec<u8> = mapped
            .chunks(pitch as usize)
            .flat_map(|line| line.iter().take(row))
            .copied()
            .collect();

        let file = fs::File::create(path).expect("the screenshot file is created");
        let mut png = png::Encoder::new(BufWriter::new(file), width, height);

        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.write_header()
            .and_then(|mut writer| writer.write_image_data(&pixels))
            .expect("the screenshot is written");
    }
}

fn shoot(harness: &mut Harness, gpu: &Gpu, out: &Path, scene: &str, look: Look) {
    harness.screenshot(gpu, &out.join(format!("{scene}-{}.png", look.name)));
}

fn narrow_gear_scene(harness: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    harness
        .workspace
        .panels
        .set_right_width(Some(layout::MIN_RIGHT_WIDTH));

    let feature = edit_free_sketch(harness, Sketch::new(Plane::XY));

    run_from_palette(harness, "draw a spur gear");
    harness.click(&gear_panel::draw_label(None, None));
    harness.settle();

    let gear = harness.sketch(feature).gears().map(|(id, _)| id).next();

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    if let Some(entity) = gear {
        harness.select([Pickable::SketchEntity { feature, entity }]);
        run_from_palette(harness, "draw a spur gear");
        shoot(harness, gpu, out, "gear-narrow", look);
    }
}

fn drawings_scene(harness: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    harness.open_sample(Sample::Bracket);

    for _ in 0..3 {
        harness.workspace.queue_command(Command::WiderPanel);
        harness.frame();
    }

    harness.workspace.queue_command(Command::NewDrawing);
    harness.frame();
    harness.wait_until("the drawing's views are worked out", |harness| {
        harness.workspace.drawings.is_ready()
    });
    harness.still();
    shoot(harness, gpu, out, "drawings", look);
}

#[test]
#[ignore = "writes screenshots of the interface to the directory named by CADITOR_SCREENSHOTS"]
fn screenshots() {
    let Some(out) = std::env::var_os(OUTPUT).map(PathBuf::from) else {
        panic!("set {OUTPUT} to the directory the screenshots go to");
    };

    fs::create_dir_all(&out).expect("the screenshot directory is created");

    let gpu = Gpu::open();
    let only = std::env::var("CADITOR_SCREENSHOT_LOOKS").ok();

    for look in LOOKS {
        if only
            .as_deref()
            .is_some_and(|only| !only.split(',').any(|name| name == look.name))
        {
            continue;
        }

        let dir = TempDir::new().expect("a temporary directory");

        let mut welcome = Harness::styled(look, dir.path(), true);

        shoot(&mut welcome, &gpu, &out, "welcome", look);
        drop(welcome);

        let dir = TempDir::new().expect("a temporary directory");
        let mut narrow = Harness::styled(look, dir.path(), false);

        narrow_gear_scene(&mut narrow, &gpu, &out, look);
        drop(narrow);

        let dir = TempDir::new().expect("a temporary directory");
        let mut empty = Harness::styled(look, dir.path(), false);

        shoot(&mut empty, &gpu, &out, "empty", look);
        empty.workspace.viewport.set_uploading(true);
        empty.frame();
        shoot(&mut empty, &gpu, &out, "uploading", look);
        empty.workspace.viewport.set_uploading(false);
        empty.frame();
        combine_nearly_touching_blocks(&mut empty);
        empty.key(Key::F8, Modifiers::NONE);
        empty.frame();
        empty.let_animations_finish();
        empty.click("Show where");
        empty.frame();
        empty.workspace.viewport.advance(CAMERA_SETTLE);
        empty.frame();
        shoot(&mut empty, &gpu, &out, "boolean-failure", look);
        drop(empty);

        let dir = TempDir::new().expect("a temporary directory");
        let mut bodies = Harness::styled(look, dir.path(), false);

        interference(&mut bodies, &gpu, &out, look);
        drop(bodies);

        let dir = TempDir::new().expect("a temporary directory");
        let mut filleted = Harness::styled(look, dir.path(), false);

        ghost_scene(&mut filleted, &gpu, &out, look);
        drop(filleted);

        let dir = TempDir::new().expect("a temporary directory");
        let mut sketching = Harness::styled(look, dir.path(), false);

        inference_scenes(&mut sketching, &gpu, &out, look);
        drop(sketching);

        let dir = TempDir::new().expect("a temporary directory");
        let mut beyond = Harness::styled(look, dir.path(), false);

        beyond_scene(&mut beyond, &gpu, &out, look);
        drop(beyond);

        let dir = TempDir::new().expect("a temporary directory");
        let mut crowded = Harness::styled(look, dir.path(), false);

        crowded_label_scenes(&mut crowded, &gpu, &out, look);
        drop(crowded);

        cloud_scenes(&gpu, &out, look);
        cloud_send_scenes(&gpu, &out, look);

        let dir = TempDir::new().expect("a temporary directory");
        let mut principal = Harness::styled(look, dir.path(), false);

        principal_scenes(&mut principal, &gpu, &out, look);
        drop(principal);

        let dir = TempDir::new().expect("a temporary directory");
        let mut moving = Harness::styled(look, dir.path(), false);

        move_scene(&mut moving, &gpu, &out, look);
        drop(moving);

        let dir = TempDir::new().expect("a temporary directory");
        let mut tracing = Harness::styled(look, dir.path(), false);

        reference_image_scene(&mut tracing, dir.path(), &gpu, &out, look);
        drop(tracing);

        let dir = TempDir::new().expect("a temporary directory");
        let mut grouped = Harness::styled(look, dir.path(), false);

        body_groups_scene(&mut grouped, &gpu, &out, look);
        drop(grouped);

        let dir = TempDir::new().expect("a temporary directory");
        let mut drawn = Harness::styled(look, dir.path(), false);

        drawings_scene(&mut drawn, &gpu, &out, look);
        drop(drawn);

        let dir = TempDir::new().expect("a temporary directory");
        let mut configured = Harness::styled(look, dir.path(), false);

        configured.open_sample(Sample::Bracket);
        configurations_scene(&mut configured, &gpu, &out, look);
        drop(configured);

        let dir = TempDir::new().expect("a temporary directory");
        let mut model = Harness::styled(look, dir.path(), false);

        model.open_sample(Sample::Bracket);
        shoot(&mut model, &gpu, &out, "model", look);

        let linked = model
            .document()
            .features()
            .find(|feature| feature.kind.solid().is_some())
            .map(caditor_document::Feature::id);

        if let Some(linked) = linked {
            model.workspace.panels.choose_only(linked);
            model.still();
            shoot(&mut model, &gpu, &out, "feature-links", look);
            model.workspace.panels.selected = None;
        }

        model.select([]);
        model.click_tool("New sketch");
        model.still();
        shoot(&mut model, &gpu, &out, "choosing-plane", look);
        model.key(egui::Key::Escape, egui::Modifiers::NONE);
        model.still();
        model
            .workspace
            .viewport
            .set_style(crate::display_style::DisplayStyle::HiddenLine);
        shoot(&mut model, &gpu, &out, "hidden-lines", look);
        model
            .workspace
            .viewport
            .set_style(crate::display_style::DisplayStyle::ShadedWithHiddenEdges);
        shoot(&mut model, &gpu, &out, "hidden-edges", look);
        rendered_scene(&mut model, &gpu, &out, look);
        model
            .workspace
            .viewport
            .set_style(crate::display_style::DisplayStyle::default());

        let extrusion = model
            .document()
            .features()
            .find(|feature| feature.kind.solid().is_some())
            .map(|feature| feature.id());

        if let Some(extrusion) = extrusion {
            model.perform(Action::Editing(EditingCommand::OpenSolid(extrusion)));
            model.settle();
            shoot(&mut model, &gpu, &out, "feature", look);
            model.perform(Action::Editing(EditingCommand::CloseSolid));
            model.settle();
        }

        model.key(Key::I, Modifiers::NONE);
        model.frame();
        shoot(&mut model, &gpu, &out, "measure", look);
        model.key(Key::I, Modifiers::NONE);
        model.frame();

        model
            .workspace
            .analysis
            .toggle(crate::analysis::Kind::Draft);
        model
            .workspace
            .viewport
            .toggle_centres_of_mass_for_screenshots();
        model.frame();
        model.frame();
        model.frame();
        shoot(&mut model, &gpu, &out, "analysis", look);
        model
            .workspace
            .analysis
            .toggle(crate::analysis::Kind::Draft);
        model
            .workspace
            .viewport
            .toggle_centres_of_mass_for_screenshots();
        model.frame();

        let faces: Vec<Pickable> = model
            .built()
            .picks
            .pickables()
            .filter(|pickable| matches!(pickable, Pickable::Face { .. }))
            .collect();

        model.workspace.isocurves.toggle();
        model.select(faces);
        model.frame();

        while model.workspace.isocurves.is_working() {
            std::thread::yield_now();
            model.frame();
        }

        model.frame();
        shoot(&mut model, &gpu, &out, "isocurves", look);
        model.workspace.isocurves.toggle();
        model.select([]);
        model.frame();

        for (kind, scene) in [
            (crate::analysis::Kind::Reach, "analysis-reach"),
            (crate::analysis::Kind::Curvature, "analysis-curvature"),
            (crate::analysis::Kind::Zebra, "analysis-zebra"),
            (crate::analysis::Kind::Chrome, "analysis-chrome"),
        ] {
            model.workspace.analysis.toggle(kind);
            model.frame();
            model.frame();
            model.frame();
            shoot(&mut model, &gpu, &out, scene, look);
            model.workspace.analysis.toggle(kind);
            model.frame();
        }

        run_from_palette(&mut model, "show or hide the section view");
        model.frame();
        model.frame();
        shoot(&mut model, &gpu, &out, "section", look);
        run_from_palette(&mut model, "add a section plane");

        for cut in &mut model.workspace.section.cuts {
            cut.cut_face = CutFace::Filled;
        }

        model.frame();
        model.frame();
        shoot(&mut model, &gpu, &out, "section-filled", look);
        model.workspace.section = SectionTool::default();
        model.frame();

        let sketch = model
            .document()
            .features()
            .find(|feature| feature.kind.sketch().is_some())
            .map(|feature| feature.id());

        if let Some(sketch) = sketch {
            model.edit(sketch);
            shoot(&mut model, &gpu, &out, "sketch", look);

            let lines = entities_of_kind(model.sketch(sketch), "Line");
            let dimension = model
                .sketch(sketch)
                .constraints()
                .find(|(_, constraint)| constraint.dimension().is_some())
                .map(|(constraint, _)| Pickable::SketchConstraint {
                    feature: sketch,
                    constraint,
                });

            for (picked, scene) in [
                (
                    entity_pickables(sketch, lines.get(..1).unwrap_or_default()),
                    "sketch-one-line",
                ),
                (
                    entity_pickables(sketch, lines.get(..2).unwrap_or_default()),
                    "sketch-two-lines",
                ),
                (dimension.into_iter().collect(), "sketch-one-dimension"),
            ] {
                model.select(picked);
                model.frame();
                model.frame();
                shoot(&mut model, &gpu, &out, scene, look);
            }

            model.select([]);
            model.workspace.panels.every_constraint_shown = true;
            model.frame();
            model.frame();
            shoot(&mut model, &gpu, &out, "sketch-every-constraint", look);
            model.workspace.panels.every_constraint_shown = false;
            model.frame();

            for group in ["Draw", "Modify", "Dimension"] {
                model.click_button(&sketch_toolbar::group_menu_name(group));
                model.frame();

                let scene = format!("sketch-menu-{}", group.to_lowercase());

                shoot(&mut model, &gpu, &out, &scene, look);
                model.key(Key::Escape, Modifiers::NONE);
                model.frame();
            }

            let entities: Vec<_> = model.sketch(sketch).entities().map(|(id, _)| id).collect();

            model.select(entity_pickables(sketch, &entities));

            for (query, scene) in [
                (
                    "repeat sketch geometry in a grid",
                    "sketch-pattern-rectangular",
                ),
                (
                    "repeat sketch geometry about a point",
                    "sketch-pattern-circular",
                ),
            ] {
                run_from_palette(&mut model, query);
                model.frame();
                model.frame();
                shoot(&mut model, &gpu, &out, scene, look);
            }

            run_from_palette(&mut model, "repeat sketch geometry in a grid");
            model.frame();

            let over_the_panel = model.position_of(crate::sketch_pattern_panel::RECTANGULAR_ABOUT);

            for choice in ["Both sides", "Extent"] {
                scroll_until_shown(&mut model, over_the_panel, choice);
                model.click(choice);
                model.frame();
            }

            scroll_until_shown(&mut model, over_the_panel, crate::patterning::ADD_DIRECTION);
            model.click(crate::patterning::ADD_DIRECTION);
            model.frame();

            let choose_first = crate::patterning::Direction::FIRST.choose_label();

            scroll_until_shown(&mut model, over_the_panel, &choose_first);
            model.click(&choose_first);
            model.frame();
            model.frame();
            shoot(&mut model, &gpu, &out, "sketch-pattern-choosing", look);
            model.key(Key::Escape, Modifiers::NONE);
            model.frame();
            model.key(Key::Escape, Modifiers::NONE);
            model.frame();
            model.select([]);
            run_from_palette(&mut model, "slice the bodies at the sketch plane");
            model.frame();
            model.frame();
            shoot(&mut model, &gpu, &out, "sketch-slice", look);
            model.key(Key::Num0, Modifiers::ALT);
            model.workspace.viewport.advance(CAMERA_SETTLE);
            model.frame();
            model.frame();
            shoot(&mut model, &gpu, &out, "sketch-slice-turned", look);
            run_from_palette(&mut model, "slice the bodies at the sketch plane");
            model.frame();
            model.key(Key::Escape, Modifiers::NONE);
            model.key(Key::Escape, Modifiers::NONE);
            model.frame();
            model.perform(Action::Editing(EditingCommand::Finish));
            model.settle();
        }

        model.key(Key::P, Modifiers::COMMAND | Modifiers::SHIFT);
        model.show_new_windows();
        model.type_text("ex");
        shoot(&mut model, &gpu, &out, "palette", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();

        model.key(Key::P, Modifiers::COMMAND | Modifiers::SHIFT);
        model.show_new_windows();
        model.type_text("snap");
        shoot(&mut model, &gpu, &out, "palette-toggles", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();

        model.perform(Action::Inform(Notice::warning(
            "Fillet: select one or more edges of a body first.",
        )));
        shoot(&mut model, &gpu, &out, "notice-warning", look);
        model.perform(Action::Inform(Notice::success(
            "Exported 1 body to “plate.stl”.",
        )));
        shoot(&mut model, &gpu, &out, "notice-success", look);
        model.perform(Action::DismissNotice);

        model.click("Model");
        shoot(&mut model, &gpu, &out, "menu-model", look);
        model.click("Bodies");
        shoot(&mut model, &gpu, &out, "menu-model-bodies", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();

        model.click("View");
        shoot(&mut model, &gpu, &out, "menu-view", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();

        model.click_button("Solid commands");
        shoot(&mut model, &gpu, &out, "ribbon-menu-solid", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();

        model.click_button("Analyse commands");
        shoot(&mut model, &gpu, &out, "ribbon-menu-analyse", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();

        model.perform(Action::Preferences(PreferencesCommand::Show));
        shoot(&mut model, &gpu, &out, "preferences", look);
        model.type_into_field(egui::Id::unique(SEARCH_FIELD), "cloud");
        shoot(&mut model, &gpu, &out, "preferences-cloud", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();

        model.command(FileCommand::Export(ExportCommand::Show));
        shoot(&mut model, &gpu, &out, "export", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();

        guide_scenes(&mut model, &gpu, &out, look);
        canvas_scenes(&mut model, &gpu, &out, look);
        view_menu_scenes(&mut model, &gpu, &out, look);
        tree_scenes(&mut model, &gpu, &out, look);
        feature_panel_scenes(&mut model, &gpu, &out, look);
        cube_scenes(&mut model, &gpu, &out, look);
        dialog_scenes(&gpu, &out, look);
        file_scenes(&gpu, &out, look);
    }
}

fn ghost_scene(harness: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    let (plate, _) = extruded_plate(harness);
    let rounded = top_edge_along_x(harness, plate, 0.0);

    harness.select([Pickable::Edge {
        body: plate,
        edge: rounded,
    }]);
    harness.key(Key::F, Modifiers::ALT);
    harness.frame();
    harness.settle();

    let Some(fillet) = harness.workspace.editing.solid() else {
        return;
    };

    harness.type_into_field(egui::Id::unique(("blend-size", fillet)), "6 mm");
    harness.settle();
    harness.key(Key::Escape, Modifiers::NONE);
    harness.settle();
    harness.select([]);
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();
    shoot(harness, gpu, out, "ghost-off", look);
    harness.workspace.panels.choose_only(fillet);
    harness.settle();
    harness.frame();
    harness.frame();
    shoot(harness, gpu, out, "ghost", look);
}

fn recent_menu_scene(gpu: &Gpu, out: &Path, look: Look) {
    let dir = TempDir::new().expect("a temporary directory");

    super::home::seed_recent(dir.path());

    let mut harness = Harness::styled(look, dir.path(), false);

    harness.wait_until("the recent files are read", |harness| {
        !harness.files.recent().is_empty()
    });
    super::home::open_home(&mut harness);
    harness.click_button("More for kept.caditor");
    harness.frame();
    shoot(&mut harness, gpu, out, "home-recent-menu", look);
}

fn cloud_scenes(gpu: &Gpu, out: &Path, look: Look) {
    recent_menu_scene(gpu, out, look);

    let dir = TempDir::new().expect("a temporary directory");
    let provider = super::home::fusion_provider_with_pictures();
    let mut harness = Harness::styled(look, dir.path(), false);

    super::home::attach(&mut harness, dir.path(), &provider);
    super::home::open_home(&mut harness);
    shoot(&mut harness, gpu, out, "home-advert", look);
    super::home::sign_in(&mut harness);
    harness.wait_until("the designs are listed", |harness| {
        harness.shows("Frame") && harness.shows("Arm")
    });
    harness.wait_until("the pictures arrive", |harness| {
        harness
            .workspace
            .cloud
            .linked(caditor_cloud::Service::Fusion)
            .is_some_and(|linked| {
                linked
                    .picture(&caditor_cloud::DesignId::new("d3"))
                    .is_some()
            })
    });
    shoot(&mut harness, gpu, out, "home-signed-in", look);
    harness.workspace.home.close();
    harness.perform(Action::Preferences(PreferencesCommand::ShowCloud(None)));
    harness.frame();
    harness.frame();
    harness.click("Bikes");
    harness.wait_until("the designs are listed", |harness| harness.shows("Wheels"));
    shoot(&mut harness, gpu, out, "cloud-manager", look);
}

fn cloud_send_scenes(gpu: &Gpu, out: &Path, look: Look) {
    let dir = TempDir::new().expect("a temporary directory");
    let provider = super::home::sendable_provider(Some(super::home::top_folder()), Vec::new());
    let mut harness = Harness::styled(look, dir.path(), false);

    super::home::attach(&mut harness, dir.path(), &provider);
    super::home::open_home(&mut harness);
    super::home::sign_in(&mut harness);
    harness.workspace.home.close();
    super::extruded_plate(&mut harness);
    harness.command(FileCommand::Export(ExportCommand::Show));
    shoot(&mut harness, gpu, out, "export-open-in-fusion", look);
    harness.click(export::FUSION_LABEL);
    harness.wait_until("the projects are listed", |harness| harness.shows("Parts"));
    harness.click("Parts");
    harness.tab_until_shown("Send and open in Fusion 360");
    harness.click("Send and open in Fusion 360");
    harness.wait_until("the name is asked", |harness| {
        harness.shows("Send and open")
    });
    shoot(&mut harness, gpu, out, "cloud-send-name", look);
}

fn file_scenes(gpu: &Gpu, out: &Path, look: Look) {
    let dir = TempDir::new().expect("a temporary directory");
    let mut model = Harness::styled(look, dir.path(), false);

    for name in ["bracket.caditor", "lid.caditor"] {
        let path = dir.path().join(name);

        caditor_file::save(&caditor_document::Document::default(), &path, false)
            .expect("a model is saved");
        model.command(FileCommand::OpenPath(path.clone()));
        model.wait_until("the model opens", |harness| {
            harness.model.path() == Some(path.as_path())
        });
    }

    fs::remove_file(dir.path().join("bracket.caditor")).expect("the model is removed");
    model.open_sample(Sample::Plate);
    model.click("File");
    model.wait_until("the recent models are checked", |harness| {
        harness
            .files
            .is_missing(&harness.files.recent().last().cloned().unwrap_or_default())
    });
    model.click("Open recent");
    shoot(&mut model, gpu, out, "menu-file-recent", look);
    model.key(Key::Escape, Modifiers::NONE);
    model.frame();
    model.key(Key::Escape, Modifiers::NONE);
    model.frame();

    for name in ["first", "second"] {
        let length = model.model.length_unit().default_length(10.0);
        let mut transaction = model.document().transaction(format!("Add {name}"));

        transaction.add_parameter(name.to_owned(), length);
        model.perform(Action::Apply(transaction.finish()));
        model.settle();
    }

    model.click("Edit");
    shoot(&mut model, gpu, out, "menu-edit", look);
    model.key(Key::Escape, Modifiers::NONE);
    model.frame();
    run_from_palette(&mut model, "undo history");
    shoot(&mut model, gpu, out, "undo-history", look);
}

fn guide_scenes(model: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    model.workspace.guide.open_at(crate::guide::Page::Extrude);
    model.frame();
    shoot(model, gpu, out, "guide", look);
    model.workspace.guide.toggle_at(None);
    model.workspace.guide.toggle_at(None);
    model.click_button(crate::guide_panel::CONTENTS);
    shoot(model, gpu, out, "guide-contents", look);
    model.workspace.guide.open = false;
    model.perform(Action::Preferences(
        PreferencesCommand::ShowDefenderReminder,
    ));
    shoot(model, gpu, out, "defender-reminder", look);
    model.click(crate::defender::GOT_IT);
    model.frame();
}

fn cube_scenes(model: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    let Some(viewport) = model.workspace.viewport.rect() else {
        return;
    };
    let cube = view_cube::area(viewport);

    model
        .workspace
        .queue_command(Command::View(StandardView::Front));
    model.frame();
    model.workspace.viewport.advance(CAMERA_SETTLE);
    model.let_animations_finish();
    model.events.push(Event::PointerMoved(viewport.center()));
    model.frame();
    shoot(model, gpu, out, "cube-front", look);
    model.events.push(Event::PointerMoved(
        cube.center_top() + egui::vec2(0.0, 4.0),
    ));

    for _ in 0..3 {
        model.frame();
    }

    shoot(model, gpu, out, "cube-front-hover", look);
    model.events.push(Event::PointerMoved(viewport.center()));
    model.frame();
}

fn canvas_scenes(model: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    let Some(viewport) = model.workspace.viewport.rect() else {
        return;
    };
    let cube = view_cube::area(viewport);

    model.events.push(Event::PointerMoved(
        cube.center_top() + egui::vec2(0.0, 40.0),
    ));
    model.frame();
    shoot(model, gpu, out, "cube-hover", look);
    model.events.push(Event::PointerMoved(viewport.center()));
    model.frame();
    model.events.push(Event::PointerButton {
        pos: viewport.center(),
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    model.frame();

    for step in 1..=4 {
        model.events.push(Event::PointerMoved(
            viewport.center() + egui::vec2(12.0 * step as f32, 4.0 * step as f32),
        ));
        model.frame();
    }

    shoot(model, gpu, out, "orbit", look);
    model.events.push(Event::PointerButton {
        pos: viewport.center() + egui::vec2(48.0, 16.0),
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    model.frame();
    model.events.push(Event::PointerMoved(viewport.center()));
    model.frame();

    let sketch = model
        .document()
        .features()
        .find(|feature| feature.kind.sketch().is_some())
        .map(|feature| feature.id());

    if let Some(sketch) = sketch {
        model.edit(sketch);
        model.use_tool(Key::R);
        shoot(model, gpu, out, "drawing", look);
        model.type_text("10");
        shoot(model, gpu, out, "typed-point", look);
        model.click_screen(viewport.center() + egui::vec2(-160.0, 120.0));
        model.frame();
        shoot(model, gpu, out, "typed-point-waiting", look);
        model.type_text("0, 20");
        shoot(model, gpu, out, "typed-point-preview", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();

        if model.editing().is_none() {
            model.edit(sketch);
        }

        model.use_tool(Key::G);
        model.workspace.viewport.show_more_keys(true);
        model.frame();
        shoot(model, gpu, out, "more-keys", look);
        model.workspace.viewport.show_more_keys(false);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();
        model.perform(Action::Editing(EditingCommand::SetTool(Tool::Gear)));
        model.events.push(Event::PointerMoved(viewport.center()));
        model.frame();
        model.frame();
        shoot(model, gpu, out, "gear", look);
        model.perform(Action::Editing(EditingCommand::Finish));
        model.settle();
    }
}

fn view_menu_scenes(model: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    let face = model
        .built()
        .picks
        .pickables()
        .find(|pickable| matches!(pickable, Pickable::Face { .. }));

    if let Some(face) = face {
        model.select([face]);
        open_view_menu(model);
        shoot(model, gpu, out, "view-menu-model", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();
        model.select([]);
    }

    let sketch = model
        .document()
        .features()
        .find(|feature| feature.kind.sketch().is_some())
        .map(|feature| feature.id());
    let Some(sketch) = sketch else {
        return;
    };

    model.edit(sketch);

    let curve = model
        .document()
        .feature(sketch)
        .and_then(|feature| feature.kind.sketch())
        .and_then(|shape| {
            shape
                .entities()
                .find(|(_, entity)| entity.kind_name() == "Line")
                .map(|(id, _)| id)
        });

    if let Some(entity) = curve {
        model.select([Pickable::SketchEntity {
            feature: sketch,
            entity,
        }]);
        open_view_menu(model);
        shoot(model, gpu, out, "view-menu-sketch", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();
    }

    model.perform(Action::Editing(EditingCommand::Finish));
    model.settle();
}

fn open_view_menu(harness: &mut Harness) {
    harness.key(Key::F10, Modifiers::SHIFT);

    for _ in 0..4 {
        harness.frame();
    }
}

fn tree_scenes(model: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    let rows: Vec<FeatureId> = model.document().features().map(Feature::id).collect();

    if let [first, second, ..] = rows.as_slice() {
        model.workspace.panels.choose_only(*first);
        model.workspace.panels.toggle_chosen(*second);
        model.frame();
        shoot(model, gpu, out, "tree-selection", look);

        model.workspace.panels.deleting = Some(vec![*first]);
        model.show_new_windows();
        shoot(model, gpu, out, "delete", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();

        let suppression = model.document().suppression(&[*first], true, "Suppress");

        model.perform(Action::Apply(suppression));
        model.settle();
        shoot(model, gpu, out, "failed", look);

        let suppressed = model.document().feature(*first).map(|row| row.name.clone());

        if let Some(name) = suppressed {
            let tree = model.panel_rect("model").center();

            model.wheel_until_shown(tree, &name, Wheel::Up);
            model.click_button(&format!("Show details of {name}"));
            model.frame();
            shoot(model, gpu, out, "suppressed-card", look);
            model.click_button(&format!("Hide details of {name}"));
            model.frame();
        }

        model.perform(Action::Undo);
        model.settle();

        let menu_row = model
            .document()
            .feature(*second)
            .map(|row| row.name.clone());

        if let Some(name) = menu_row {
            model.click_beside(crate::icons::MORE, &name);
            model.hover("Uses");
            shoot(model, gpu, out, "row-menu-uses", look);
            model.key(Key::Escape, Modifiers::NONE);
            model.frame();
        }

        model.workspace.panels.renaming = Some(Renaming {
            feature: *second,
            focus_pending: true,
        });
        model.frame();
        shoot(model, gpu, out, "rename", look);
        model.key(Key::Escape, Modifiers::NONE);
        model.frame();

        if let Ok(grouping) = model.document().grouping(&rows[..2], "Profiles", "Group") {
            model.perform(Action::Apply(grouping));
            model.settle();
            shoot(model, gpu, out, "tree-group", look);
            model.perform(Action::Undo);
            model.settle();
        }
    }

    let body = model
        .document()
        .features()
        .find(|feature| feature.kind.solid().is_some())
        .map(Feature::id);
    let Some(body) = body else {
        return;
    };

    model.workspace.panels.painting = Some(Painting {
        body,
        naming: false,
        focus_pending: true,
    });
    model.frame();
    model.frame();
    shoot(model, gpu, out, "body-appearance", look);
    model.perform(Action::Preferences(PreferencesCommand::Change(
        PreferenceChange::RecentColour(caditor_document::Rgb::new(51, 102, 153)),
    )));
    model.frame();
    model.click_button(crate::body_appearance::CUSTOM_COLOUR_NAME);
    model.frame();
    model.frame();
    shoot(model, gpu, out, "body-appearance-custom", look);
    model.click_button(crate::body_appearance::CUSTOM_COLOUR_NAME);
    model.frame();

    let steel = crate::body_appearance::MATERIALS
        .iter()
        .find(|material| material.name == "Steel");
    let finished = model.document().feature(body).and_then(|feature| {
        crate::body_appearance::change(
            model.document(),
            body,
            crate::body_appearance::with_material(&feature.appearance, steel),
            "material",
        )
        .ok()
    });

    if let Some(finished) = finished {
        model.perform(Action::Apply(finished));
        model.workspace.panels.choose_nothing();
        model.settle();
        shoot(model, gpu, out, "body-finish", look);
        model.perform(Action::Undo);
        model.settle();
    }

    model.workspace.panels.painting = None;
    model.frame();

    let keys: Vec<_> = model
        .workspace
        .viewport
        .bodies()
        .get(body)
        .map(|mesh| mesh.vertices.iter().map(|vertex| vertex.key).collect())
        .unwrap_or_default();

    if let (Some(first), Some(last)) = (keys.first(), keys.last()) {
        model.key(Key::I, Modifiers::NONE);
        model.frame();
        model.select([first, last].map(|vertex| Pickable::Vertex {
            body,
            vertex: *vertex,
        }));
        model.wait_until("the vertices are measured", |harness| {
            harness
                .workspace
                .measure
                .measurements
                .readout()
                .is_some_and(|readout| readout.line.is_some())
        });

        let panel = model.panel_rect("measure").center();

        model.wheel_until_shown(panel, "Between them", Wheel::Down);
        shoot(model, gpu, out, "measure-two", look);
        model.key(Key::I, Modifiers::NONE);
        model.frame();
    }
}

fn inference_scenes(harness: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    harness.draw_on_new_sketch();
    harness.use_tool(Key::P);
    harness.click_at(Point2::new(40.0, 30.0));
    harness.use_tool(Key::R);
    harness.point_at(Point2::new(40.0, 30.0));
    harness.click_at(Point2::new(10.0, 5.0));
    harness.point_at(Point2::new(25.0, 30.02));
    shoot(harness, gpu, out, "tracking", look);
}

fn beyond_scene(harness: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    let mut sketch = Sketch::new(Plane::XY);

    let line = sketch.add_line(Point2::ZERO, Point2::new(30.0, 0.0));
    let past = sketch.add_point(Point2::new(45.0, 0.0));

    sketch
        .add_constraint(Constraint::Coincident(past, line))
        .expect("a point goes on a line");

    let feature = harness.add_sketch(sketch);

    harness.edit(feature);
    harness.frame();
    shoot(harness, gpu, out, "point-beyond", look);
    harness.click_button(sketch_toolbar::COPYING_TOOLS.name);
    shoot(harness, gpu, out, "sketch-partner-menu", look);
    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();
}

fn crowded_label_scenes(harness: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    let (sketch, middle) = crowded_round_the_radius_label();

    edit_free_sketch(harness, sketch);
    shoot(harness, gpu, out, "label-over-marks", look);
    harness.use_tool(Key::L);
    harness.point_at(middle);
    shoot(harness, gpu, out, "label-aimed-through", look);
}

fn scroll_until_shown(harness: &mut Harness, over: Pos2, label: &str) {
    harness.events.push(Event::PointerMoved(over));
    harness.frame();

    for wheel in [Wheel::Down, Wheel::Up] {
        for _ in 0..super::WHEEL_TRIES {
            if harness.fully_shown(label) {
                return;
            }

            harness.events.push(Event::MouseWheel {
                source: egui::MouseWheelSource::Unknown,
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, wheel.delta()),
                phase: egui::TouchPhase::Move,
                modifiers: harness.held,
            });
            harness.let_animations_finish();
        }
    }

    panic!("'{label}' never came into view");
}

fn principal_scenes(harness: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    harness.still();
    shoot(harness, gpu, out, "principal-empty", look);
    harness.click_button(crate::start_card::CLOSE);
    harness
        .workspace
        .viewport
        .look_toward(caditor_geometry::Vector3::Z);
    harness.still();
    shoot(harness, gpu, out, "principal-empty-top", look);
    harness
        .workspace
        .viewport
        .look_toward(caditor_geometry::Vector3::new(1.0, -1.0, 1.0));
    harness.still();
    extruded_plate(harness);
    harness.select([]);
    harness.still();
    shoot(harness, gpu, out, "principal-body", look);
    run_from_palette(harness, "Circular pattern");
    harness.still();
    shoot(harness, gpu, out, "principal-choosing-axis", look);

    for _ in 0..2 {
        harness.key(Key::Escape, Modifiers::NONE);
        harness.still();
    }

    harness.select([]);
    harness.still();

    let over_the_tree = harness.position_of("Circular pattern 1");

    harness.wheel_until_shown(over_the_tree, crate::principal_tree::GROUP_TITLE, Wheel::Up);
    harness.click_beside(crate::icons::HIDE, crate::principal_tree::GROUP_TITLE);
    harness.still();
    shoot(harness, gpu, out, "principal-kept", look);
}

fn move_scene(harness: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    let (_, top) = extruded_plate(harness);

    harness.select([top]);
    harness.click_tool("Move body");
    harness.settle();
    harness
        .events
        .push(Event::PointerMoved(egui::pos2(900.0, 500.0)));
    harness.key(Key::F, Modifiers::NONE);
    harness.frame();
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();

    if let Some(movement) = harness.workspace.editing.solid() {
        harness.draft_into_field(
            egui::Id::unique(("move-field", "offset", 0usize, movement)),
            "25 mm",
        );
    }

    shoot(harness, gpu, out, "move-arrows", look);
}

fn interference(harness: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    extruded_plate(harness);
    add_peg(harness);
    add_block(
        harness,
        "Block",
        [
            caditor_geometry::Point2::new(-20.0, 0.0),
            caditor_geometry::Point2::new(0.0, 10.0),
        ],
        "5 mm",
    );
    harness.select([]);
    harness.workspace.interference.toggle();
    harness.wait_until("every pair is checked", |harness| {
        harness.shows("1 pair overlaps and 1 pair touches.")
    });
    shoot(harness, gpu, out, "interference", look);

    let panel = harness.panel_rect("interference").center();

    harness.wheel_until_shown(panel, crate::interference_panel::SHOW_PLACE, Wheel::Down);
    harness.click(crate::interference_panel::SHOW_PLACE);
    harness.frame();
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();
    shoot(harness, gpu, out, "interference-overlap", look);
}

fn reference_image_scene(harness: &mut Harness, dir: &Path, gpu: &Gpu, out: &Path, look: Look) {
    let photo = dir.join("bracket.png");

    super::reference_images::write_drawing_photo(&photo);
    harness.select([]);
    harness.answer_dialog(Some(photo));
    harness.command(crate::files::FileCommand::InsertImage(
        crate::image_tools::ImageTarget::Plane {
            plane: caditor_document::PlaneReference::Principal(
                caditor_document::PrincipalPlane::Xy,
            ),
            at: caditor_geometry::Point2::ZERO,
        },
    ));
    harness.wait_until("the picture is inserted", |harness| {
        harness
            .document()
            .features()
            .any(|feature| matches!(feature.kind, FeatureKind::ReferenceImage(_)))
    });
    harness.settle();
    harness.key(Key::F, Modifiers::NONE);
    harness.frame();
    harness.workspace.viewport.advance(CAMERA_SETTLE);
    harness.frame();
    shoot(harness, gpu, out, "reference-image", look);
    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    let sketch = harness.draw_on_new_sketch();

    harness.use_tool(Key::L);

    for corner in [(-30.0, -10.0), (20.0, -10.0), (20.0, 15.0), (-30.0, -10.0)] {
        harness.click_at(caditor_geometry::Point2::new(corner.0, corner.1));
    }

    harness.key(Key::Escape, Modifiers::NONE);
    harness.frame();

    let _ = sketch;

    shoot(harness, gpu, out, "reference-image-traced", look);
}

fn rendered_scene(model: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    model
        .workspace
        .viewport
        .set_style(crate::display_style::DisplayStyle::Rendered);
    model.still();
    shoot(model, gpu, out, "rendered", look);

    for (name, direction) in [
        (
            "rendered-from-above",
            caditor_geometry::Vector3::new(0.25, -0.35, 1.0),
        ),
        (
            "rendered-turned",
            caditor_geometry::Vector3::new(-0.7, -0.4, 0.45),
        ),
    ] {
        model.workspace.viewport.look_toward(direction);
        model.still();
        shoot(model, gpu, out, name, look);
    }

    model
        .workspace
        .viewport
        .look_toward(caditor_geometry::Vector3::new(1.0, -1.0, 1.0));
    model.still();

    let bodies: Vec<FeatureId> = model
        .document()
        .features()
        .filter(|feature| feature.makes_body())
        .map(|feature| feature.id())
        .collect();

    for (body, material) in bodies.iter().zip(["Brass", "PLA"]) {
        model.perform(Action::Apply(caditor_document::Transaction::single(
            "Choose a material",
            caditor_document::Edit::SetBodyAppearance {
                id: *body,
                appearance: caditor_document::BodyAppearance {
                    material: Some(material.to_owned()),
                    colour: crate::body_appearance::material_named(material)
                        .and_then(|preset| preset.colour),
                    ..Default::default()
                },
            },
        )));
    }

    model.settle();
    model.workspace.lighting.open = true;
    model.still();
    shoot(model, gpu, out, "rendered-brass", look);

    for _ in bodies.iter().take(2) {
        model.perform(Action::Undo);
    }

    model.settle();

    let low = crate::lighting::Lighting {
        frame: crate::lighting::LightFrame::Model,
        azimuth: 30.0,
        elevation: 20.0,
        temperature: 3200.0,
        ..crate::lighting::Lighting::default()
    };

    model.perform(Action::Preferences(
        crate::preferences::PreferencesCommand::Change(
            crate::preferences::PreferenceChange::Lighting(low),
        ),
    ));
    model.still();
    shoot(model, gpu, out, "rendered-low-sun", look);
    model.workspace.lighting.open = false;
    model.perform(Action::Preferences(
        crate::preferences::PreferencesCommand::Change(
            crate::preferences::PreferenceChange::Lighting(crate::lighting::Lighting::default()),
        ),
    ));
}

fn shoot_open(harness: &mut Harness, gpu: &Gpu, out: &Path, scene: &str, look: Look) {
    harness.settle();
    shoot(harness, gpu, out, scene, look);
    harness.perform(Action::Editing(EditingCommand::CloseSolid));
    harness.settle();
}

fn open_kind(harness: &mut Harness, kind: impl Fn(&FeatureKind) -> bool) {
    let feature = harness
        .document()
        .features()
        .find(|feature| kind(&feature.kind))
        .map(|feature| feature.id());

    if let Some(feature) = feature {
        harness.perform(Action::Editing(EditingCommand::OpenSolid(feature)));
    }
}

fn perform_all(harness: &mut Harness, actions: Vec<Action>) {
    for action in actions {
        harness.perform(action);
    }
}

fn only(pickable: Pickable) -> Selection {
    let mut selection = Selection::default();

    selection.replace_with(pickable);
    selection
}

fn feature_panel_scenes(model: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    open_kind(model, |kind| {
        matches!(kind.solid(), Some(SolidFeature::Extrude(_)))
    });
    shoot_open(model, gpu, out, "panel-extrude", look);

    let pickables: Vec<Pickable> = model.built().picks.pickables().collect();
    let edge = pickables
        .iter()
        .filter(|pickable| matches!(pickable, Pickable::Edge { .. }))
        .find_map(|pickable| {
            let selection = only(*pickable);
            blend_tools::selected_edges(&model.model, model.drawn(), &selection, &[]).ok()
        });

    if let Some(source) = edge {
        let actions = blend_tools::create_actions(
            model.document(),
            model.model.evaluation(),
            BlendKind::Fillet,
            &source,
            &Starts::of(&model.model),
        );

        perform_all(model, actions);

        if let Some(fillet) = model.workspace.editing.solid() {
            model.settle();
            shoot(model, gpu, out, "panel-choosing-list", look);
            model.type_into_field(egui::Id::unique(("blend-size", fillet)), "4 mm");
        }

        shoot_open(model, gpu, out, "panel-fillet", look);
    }

    let faces = pickables.iter().find_map(|pickable| {
        let selection = only(*pickable);
        let source =
            shell_tools::selected_faces(&model.model, model.drawn(), &selection, &[]).ok()?;
        shell_tools::create(
            model.document(),
            model.model.evaluation(),
            &source,
            &Starts::of(&model.model),
        )
        .ok()
        .map(|_| source)
    });

    if let Some(source) = faces {
        let actions = shell_tools::create_actions(
            model.document(),
            model.model.evaluation(),
            &source,
            &Starts::of(&model.model),
        );

        perform_all(model, actions);
        shoot_open(model, gpu, out, "panel-shell", look);
    }

    let mirrored = pickables.iter().find_map(|pickable| {
        match mirror_tools::source(&model.model, model.drawn(), &only(*pickable), (&[], &[])) {
            Ok(mirror_tools::MirrorStart::Source(source)) => Some(source),
            _ => None,
        }
    });

    if let Some(source) = mirrored {
        let actions = mirror_tools::create_actions(&model.model, &source);

        perform_all(model, actions);
        shoot_open(model, gpu, out, "panel-mirror", look);

        let actions = scale_tools::create_actions(&model.model, source.body);

        perform_all(model, actions);
        shoot_open(model, gpu, out, "panel-scale", look);

        let actions = move_tools::create_actions(
            &model.model,
            &move_tools::MoveSource::single(source.body),
            false,
        );

        perform_all(model, actions);

        if let Some(movement) = model.workspace.editing.solid() {
            model.settle();
            model.type_into_field(
                egui::Id::unique(("move-field", "offset", 0usize, movement)),
                "30 mm",
            );
        }

        shoot_open(model, gpu, out, "panel-move", look);
    }

    for (shape, scene) in [
        (Shape::Linear, "panel-linear-pattern"),
        (Shape::Circular, "panel-circular-pattern"),
    ] {
        if let Ok(source) =
            pattern_tools::source(&model.model, model.drawn(), &Selection::default(), &[], &[])
        {
            let actions = pattern_tools::create_actions(&model.model, shape, &source);

            perform_all(model, actions);
            shoot_open(model, gpu, out, scene, look);

            if shape == Shape::Circular {
                shoot(model, gpu, out, "waiting-circular-pattern", look);
            }
        }
    }

    let end = model.document().features().len();

    if let Ok(plane) = datum_tools::plane_from_selection(&model.model, &Selection::default(), end) {
        let actions = datum_tools::create_actions(model.document(), plane);

        perform_all(model, actions);
        shoot_open(model, gpu, out, "panel-datum-plane", look);
    }

    let axis = Datum::Axis(DatumAxis::Along(AxisReference::Principal(PrincipalAxis::Z)));
    let actions = datum_tools::create_actions(model.document(), axis);

    perform_all(model, actions);

    if let Some(datum) = model.workspace.editing.solid() {
        model.settle();
        shoot(model, gpu, out, "panel-datum-axis", look);
        model.perform(Action::Editing(EditingCommand::Pick(Picking::new(
            datum,
            Slot::DatumBase,
        ))));
        shoot_open(model, gpu, out, "panel-picking", look);
    }

    let point = Datum::Point(caditor_document::DatumPoint {
        base: caditor_document::PointReference::Origin,
        offset: [10.0, 20.0, 30.0].map(|value| model.model.length_unit().default_length(value)),
    });
    let actions = datum_tools::create_actions(model.document(), point);

    perform_all(model, actions);
    model.settle();
    shoot(model, gpu, out, "panel-datum-point", look);

    let dir = TempDir::new().expect("a temporary directory");
    let mut spool = Harness::styled(look, dir.path(), false);

    spool.open_sample(Sample::Spool);
    open_kind(&mut spool, |kind| {
        matches!(kind.solid(), Some(SolidFeature::Revolve(_)))
    });
    shoot_open(&mut spool, gpu, out, "panel-revolve", look);

    let hole_dir = TempDir::new().expect("a temporary directory");
    let mut drilled = Harness::styled(look, hole_dir.path(), false);

    extruded_plate(&mut drilled);

    let top = Plane::from_frame(
        caditor_geometry::Point3::new(0.0, 0.0, 10.0),
        caditor_geometry::Vector3::Z,
        caditor_geometry::Vector3::X,
    )
    .expect("a plane on the plate");
    let mut points = Sketch::new(top);

    points.add_point(Point2::new(20.0, 20.0));
    drilled.add_sketch(points);
    drilled.select([]);
    drilled.click_tool("Hole");
    drilled.settle();

    let hole = drilled.workspace.editing.solid().and_then(|feature| {
        Some((
            feature,
            drilled.document().feature(feature)?.kind.hole()?.clone(),
        ))
    });

    if let Some((feature, hole)) = hole {
        let style = hole_tools::Kind::Stepped.default_style(drilled.model.length_unit());
        let stepped = caditor_document::Hole { style, ..hole };

        if let Some(transaction) = hole_tools::edit(drilled.document(), feature, stepped) {
            drilled.perform(Action::Apply(transaction));
            drilled.settle();
            shoot(&mut drilled, gpu, out, "panel-hole-stepped", look);
        }
    }

    let joined_dir = TempDir::new().expect("a temporary directory");
    let mut joined = Harness::styled(look, joined_dir.path(), false);

    let (_, top) = extruded_plate(&mut joined);

    add_peg(&mut joined);

    let peg_top = super::pickable_described(&mut joined, "Peg › Peg end face");

    joined.select([top, peg_top]);
    joined.click_tool("Combine");
    shoot_open(&mut joined, gpu, out, "panel-combine", look);

    let threaded_dir = TempDir::new().expect("a temporary directory");
    let mut threaded = Harness::styled(look, threaded_dir.path(), false);

    threaded.perform(Action::ShowThreadsAsCosmetic(true));
    threaded.select([]);
    run_from_palette(&mut threaded, "Cylinder");
    threaded.settle();
    threaded.perform(Action::Editing(EditingCommand::CloseSolid));
    threaded.settle();

    let wall = super::pickable_described(&mut threaded, "Cylinder 1 › Cylinder 1 wall");

    threaded.select([wall]);
    threaded.key(Key::O, Modifiers::ALT | Modifiers::SHIFT);
    shoot_open(&mut threaded, gpu, out, "panel-thread", look);

    let piped_dir = TempDir::new().expect("a temporary directory");
    let mut piped = Harness::styled(look, piped_dir.path(), false);
    let mut elbow = Sketch::new(Plane::XY);

    elbow.add_line(Point2::ZERO, Point2::new(40.0, 0.0));
    elbow.add_line(Point2::new(40.0, 0.0), Point2::new(40.0, 30.0));
    piped.add_sketch(elbow);
    piped.select([]);
    run_from_palette(&mut piped, "Pipe");
    piped.settle();
    piped.key(Key::Escape, Modifiers::NONE);
    piped.settle();
    shoot_open(&mut piped, gpu, out, "panel-pipe", look);
}

fn close_dialog(harness: &mut Harness) {
    for _ in 0..CLOSING_ESCAPES {
        harness.key(Key::Escape, Modifiers::NONE);
        harness.frame();

        if harness.focused().is_none() {
            break;
        }
    }

    harness.settle();
}

fn dialog_scenes(gpu: &Gpu, out: &Path, look: Look) {
    let dir = TempDir::new().expect("a temporary directory");
    let mut model = Harness::styled(look, dir.path(), false);

    model.open_sample(Sample::Plate);

    for tab in PreferencesTab::ALL {
        model.perform(Action::Preferences(PreferencesCommand::Tab(tab)));
        model.perform(Action::Preferences(PreferencesCommand::Show));

        let scene = format!("preferences-{}", tab.label().to_lowercase());

        shoot(&mut model, gpu, out, &scene, look);
        close_dialog(&mut model);
    }

    model.perform(Action::Preferences(PreferencesCommand::ShowShortcuts));
    shoot(&mut model, gpu, out, "shortcuts", look);
    close_dialog(&mut model);

    model.perform(Action::Preferences(PreferencesCommand::Change(
        PreferenceChange::Bind(
            Command::Undo,
            KeyboardShortcut::new(Modifiers::NONE, Key::F),
        ),
    )));
    model.perform(Action::Preferences(PreferencesCommand::ShowShortcuts));
    model.click(shortcut_editor::CHANGED_ONLY);
    model.click_button("Reset Fit view to the shortcut caditor starts with");
    shoot(&mut model, gpu, out, "shortcuts-changed", look);
    close_dialog(&mut model);
    model.perform(Action::Preferences(PreferencesCommand::Change(
        PreferenceChange::ResetShortcuts,
    )));

    model.perform(Action::Preferences(PreferencesCommand::ShowAbout));
    shoot(&mut model, gpu, out, "about", look);
    close_dialog(&mut model);

    model.perform(Action::Preferences(PreferencesCommand::ShowModelProperties));
    shoot(&mut model, gpu, out, "model-properties", look);
    close_dialog(&mut model);

    model.command(FileCommand::ExportImage(ImageCommand::Show));
    shoot(&mut model, gpu, out, "image-export", look);
    close_dialog(&mut model);

    let sketches: Vec<FeatureId> = model
        .document()
        .features()
        .filter(|feature| feature.kind.sketch().is_some())
        .map(|feature| feature.id())
        .collect();

    model.command(FileCommand::ExportDrawing(DrawingSource::Sketches(
        sketches,
    )));
    model.command(FileCommand::DrawingExport(DrawingCommand::Layout(
        Layout::Nested,
    )));
    model.command(FileCommand::DrawingExport(DrawingCommand::Annotations(
        true,
    )));
    shoot(&mut model, gpu, out, "drawing-export", look);
    close_dialog(&mut model);

    let outline = dir.path().join("outline.dxf");

    super::square_drawing(&outline);
    model.answer_dialog(Some(outline));
    model.command(FileCommand::Import { into: None });
    model.wait_until("the import options are shown", |harness| {
        harness.shows("Import “outline.dxf”")
    });
    shoot(&mut model, gpu, out, "import-options", look);
    close_dialog(&mut model);

    let table = dir.path().join("dimensions.csv");

    std::fs::write(
        &table,
        "name,expression,note\nwidth,60 mm,\ndepth,width / 4,\nwall,2 mm,\n2nd,1 mm,\n",
    )
    .expect("the parameter table is written");
    model.answer_dialog(Some(table));
    model.command(FileCommand::ImportParameters);
    model.wait_until("the parameter preview is shown", |harness| {
        harness.shows("Import parameters from “dimensions.csv”")
    });
    shoot(&mut model, gpu, out, "parameter-import", look);
    close_dialog(&mut model);

    let path = dir.path().join("plate.caditor");

    model.answer_dialog(Some(path.clone()));
    model.command(FileCommand::SaveAs);
    model.wait_until("the model is saved", |harness| {
        harness.model.path().is_some() && !harness.model.is_saving()
    });

    for width in ["45 mm", "50 mm"] {
        model.edit_width(width);
        model.command(FileCommand::Save);
        model.wait_until("the change is saved", |harness| !harness.model.is_dirty());
    }

    model.command(FileCommand::History(HistoryCommand::Show));
    model.wait_until("the versions are listed", |harness| {
        harness.shows("Restore")
    });
    shoot(&mut model, gpu, out, "history", look);
    model.click(version_preview::SHOW);
    model.wait_until("the preview is ready", |harness| {
        harness.shows("Restore this version")
    });
    shoot(&mut model, gpu, out, "history-preview", look);
    close_dialog(&mut model);

    model.edit_width("55 mm");
    model.command(FileCommand::New);
    shoot(&mut model, gpu, out, "unsaved", look);
    close_dialog(&mut model);
    model.command(FileCommand::Save);
    model.wait_until("the change is saved", |harness| !harness.model.is_dirty());

    let damaged = dir.path().join("damaged.caditor");
    let bytes = caditor_file::encode(&super::sample_document().expect("the sample builds"))
        .expect("the sample encodes");

    std::fs::write(&damaged, super::damage_chunk(&bytes, 4)).expect("the damaged file is written");
    model.command(FileCommand::OpenPath(damaged.clone()));
    model.wait_until("the damaged file opens", |harness| {
        harness.model.path() == Some(damaged.as_path())
    });
    model.settle();
    shoot(&mut model, gpu, out, "report", look);
    close_dialog(&mut model);
    drop(model);

    let mut tip = Harness::styled(look, dir.path(), false);

    tip.workspace.preferences.onboarding.hints = true;
    tip.settle();
    shoot(&mut tip, gpu, out, "tip", look);
    drop(tip);

    let mut welcome = Harness::styled(look, dir.path(), true);

    welcome.wait_until("the recent files are read", |harness| {
        !harness.files.recent().is_empty()
    });
    shoot(&mut welcome, gpu, out, "welcome-recent", look);
    drop(welcome);

    let crash = TempDir::new().expect("a temporary directory");

    crashed_session(crash.path());

    let mut recovery = Harness::styled(look, crash.path(), false);

    recovery.wait_until("recovery is offered", |harness| {
        harness.files.has_recoverable()
    });
    recovery.perform(Action::File(FileCommand::ShowRecovery));
    shoot(&mut recovery, gpu, out, "recovery", look);
}

fn crashed_session(dir: &Path) {
    let base = super::sample_document().expect("the sample builds");
    let width = base.parameter_named("width").expect("a width").id();

    let change = caditor_document::Transaction::single(
        "Edit width",
        caditor_document::Edit::SetParameterExpression {
            id: width,
            expression: base.parse("55 mm").expect("a length"),
        },
    );
    let crashed = Storage::spawn(
        StorageConfig {
            recovery_dir: Some(dir.join("recovery")),
            ..StorageConfig::default()
        },
        Start {
            file: None,
            on_disk: None,
            loaded_with_problems: false,
            base,
            folded: 0,
            entries: vec![JournalEntry::Apply(change)],
            replaces: None,
            after: None,
        },
        || {},
    )
    .expect("the storage starts");

    assert!(crashed.flusher().flush(super::FILE_TIMEOUT));
    assert!(crashed.close(false).wait(super::FILE_TIMEOUT));
}

fn body_groups_scene(harness: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    let (plate, _) = extruded_plate(harness);
    let peg = add_peg(harness);

    add_block(
        harness,
        "Cover",
        [Point2::new(60.0, 0.0), Point2::new(80.0, 20.0)],
        "3 mm",
    );
    harness.settle();

    let fixtures = harness.document().bodies_moving(
        &[plate, peg],
        &["Fixtures".to_owned(), "Pins".to_owned()],
        "Group",
    );

    harness.perform(Action::Apply(fixtures.expect("the bodies group")));

    let frame = harness
        .document()
        .bodies_moving(&[plate], &["Fixtures".to_owned()], "Group");

    harness.perform(Action::Apply(frame.expect("the plate moves up")));
    harness.settle();
    harness.click(&format!("{} ({})", crate::bodies_tree::GROUP_TITLE, 3));
    harness.settle();
    harness.click("Pins");
    harness.frame();
    shoot(harness, gpu, out, "body-groups", look);
}

fn configurations_scene(harness: &mut Harness, gpu: &Gpu, out: &Path, look: Look) {
    use caditor_document::{ConfiguredValue, Setting};

    let (first, _) = harness.document().adding_configuration(Some("M4"));

    harness.perform(Action::Apply(first));

    let parameters: Vec<_> = harness
        .document()
        .parameters()
        .iter()
        .take(2)
        .map(|parameter| ConfiguredValue::Parameter(parameter.id()))
        .collect();
    let body = harness
        .document()
        .features()
        .find(|feature| feature.makes_body())
        .map(|feature| feature.id());
    let last = harness
        .document()
        .features()
        .last()
        .map(|feature| feature.id());

    let values: Vec<ConfiguredValue> = parameters
        .into_iter()
        .chain(last.map(ConfiguredValue::Suppressed))
        .chain(body.map(ConfiguredValue::Colour))
        .collect();

    for value in &values {
        let configure = harness.document().configuring(*value).unwrap();

        harness.perform(Action::Apply(configure));
    }

    for name in ["M6", "M8"] {
        let (added, id) = harness.document().adding_configuration(Some(name));

        harness.perform(Action::Apply(added));

        if let Some(value) = values.iter().find(|value| value.feature().is_some()) {
            let change = harness
                .document()
                .setting_configuration(id, *value, Setting::Suppressed(true))
                .unwrap();

            harness.perform(Action::Apply(change));
        }
    }

    harness.settle();
    harness.perform(Action::Preferences(PreferencesCommand::ShowConfigurations));
    shoot(harness, gpu, out, "configurations", look);
    harness.perform(Action::Preferences(PreferencesCommand::CloseConfigurations));
    harness.frame();
    harness.command(FileCommand::Export(ExportCommand::Show));
    harness.command(FileCommand::Export(ExportCommand::SetEveryConfiguration(
        true,
    )));
    shoot(harness, gpu, out, "export-configurations", look);
}
