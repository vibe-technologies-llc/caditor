use std::{
    borrow::Cow,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use caditor_geometry::{Plane, Point3, RigidTransform, Vector3};
use glam::DVec2;

use crate::{
    SurfaceSize,
    camera::{Projection, View, Viewpoint},
    gpu::{self, DeviceLoss, GrowableBuffer, Records},
    image::{self, Background, Image, ImageGpu, ImageRequest},
    mesh::{FaceStyle, MeshFace, MeshInstance, MeshPoint, ShadedMesh},
    pictures::{PictureTexture, ScenePicture},
    runs::{PolylineRun, PolylineSource, RunPolyline},
    scene::{
        Batch, Color, CutFace, Fill, Grid, Layer, Line, LitPick, LitPicks, Marker, PickId,
        PickResult, Reflection, Scene, SectionPlane, Stroke, StrokeKind, ViewportRect,
    },
    settings::{Msaa, Shading},
    silhouette::Silhouette,
    viewport::{SurfaceTarget, ViewportFrame, ViewportRenderer, Work},
};

const SIZE: u32 = 200;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const ROW_PITCH: u32 = 1024;
const LINE_COLOR: Color = Color::from_rgb8(250, 20, 20);

fn answered_pick(picking: &mut crate::picking::Picking, device: &wgpu::Device) -> crate::PickPoll {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let polled = picking.poll(device);

        if polled != crate::PickPoll::Pending || Instant::now() > deadline {
            return polled;
        }

        std::thread::sleep(Duration::from_millis(1));
    }
}

fn no_wake() -> crate::gpu::Wake {
    Arc::new(|| {})
}

const REQUIRE_GPU: &str = "CADITOR_REQUIRE_GPU";

static LINEAR_RESOLVE: OnceLock<bool> = OnceLock::new();

fn linear_resolve() -> bool {
    LINEAR_RESOLVE
        .get()
        .copied()
        .expect("a test opens its device through device or opened_device, which record its resolve")
}

fn remember_linear_resolve(adapter: &wgpu::Adapter) {
    LINEAR_RESOLVE.get_or_init(|| gpu::resolves_linearly(adapter));
}

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    gpu_with(wgpu::Limits::default())
}

fn gpu_with(limits: wgpu::Limits) -> Option<(wgpu::Device, wgpu::Queue)> {
    let found = device(limits);

    if found.is_none() {
        assert!(
            std::env::var_os(REQUIRE_GPU).is_none(),
            "no graphics adapter is available, and {REQUIRE_GPU} says the offscreen tests must run"
        );

        eprintln!("no graphics adapter available, skipping the offscreen test");
    }
    found
}

fn device(limits: wgpu::Limits) -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .ok()?;

    remember_linear_resolve(&adapter);
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: limits,
        ..wgpu::DeviceDescriptor::default()
    }))
    .ok()
}

#[test]
fn the_backend_asked_for_by_the_environment_is_the_one_the_tests_run_on() {
    let Some(requested) = std::env::var("WGPU_BACKEND").ok() else {
        return;
    };
    let expected = match requested.to_ascii_lowercase().as_str() {
        "gl" | "opengl" | "gles" => wgpu::Backend::Gl,
        "vulkan" | "vk" => wgpu::Backend::Vulkan,
        _ => return,
    };
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()));
    let Ok(adapter) = adapter else {
        assert!(
            std::env::var_os(REQUIRE_GPU).is_none(),
            "{requested} was asked for and {REQUIRE_GPU} says the offscreen tests must run"
        );

        return;
    };

    assert_eq!(adapter.get_info().backend, expected);
}

fn scene() -> Scene {
    Scene {
        meshes: Vec::new(),
        translucent_meshes: Vec::new(),
        overlay_meshes: Vec::new(),
        flat_meshes: Vec::new(),
        reflective_meshes: Vec::new(),
        silhouettes: Vec::new(),
        reflection: Reflection::default(),
        lighting: None,
        backdrop: None,
        section: Vec::new(),
        grid: None,
        pictures: Vec::new(),
        batch_bounds: Default::default(),
        lit: LitPicks::default(),
        batches: vec![Arc::new(Batch {
            lines: vec![Line {
                start: Point3::new(-20.0, 0.0, 0.0),
                end: Point3::new(20.0, 0.0, 0.0),
                color: LINE_COLOR,
                width: 3.0,
                layer: Layer::Model,
                pick: PickId::from_index(0),
                stroke: Stroke::Solid,
            }],
            fills: vec![Fill::convex(
                &[
                    Point3::new(-30.0, -30.0, 0.0),
                    Point3::new(30.0, -30.0, 0.0),
                    Point3::new(30.0, 30.0, 0.0),
                    Point3::new(-30.0, 30.0, 0.0),
                ],
                Color::from_rgba8(0, 0, 255, 40),
                Layer::Reference,
                PickId::from_index(1),
            )],
            markers: vec![Marker {
                position: Point3::new(10.0, 10.0, 0.0),
                color: Color::from_rgb8(255, 255, 255),
                diameter: 7.0,
                layer: Layer::Model,
                pick: PickId::from_index(2),
            }],
            runs: Vec::new(),
            lit_by_pick: false,
        })],
    }
}

struct Rendered {
    pick: PickResult,
    pixels: Vec<u8>,
}

fn full_frame<'a>(view: &'a View, scene: &'a Scene, pick_at: DVec2) -> ViewportFrame<'a> {
    ViewportFrame {
        rect: ViewportRect {
            x: 0.0,
            y: 0.0,
            width: SIZE as f32,
            height: SIZE as f32,
        },
        view,
        scene,
        pick_at: Some(pick_at),
        pixels_per_point: 1.0,
    }
}

fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    view: &View,
    scene: &Scene,
    pick_at: DVec2,
) -> Rendered {
    render_frame(device, queue, &full_frame(view, scene, pick_at))
}

fn viewport_renderer(device: &wgpu::Device, sample_count: u32) -> ViewportRenderer {
    let mut renderer = ViewportRenderer::new(device, FORMAT, sample_count);

    renderer.set_linear_resolve(linear_resolve());
    renderer
}

fn render_frame(device: &wgpu::Device, queue: &wgpu::Queue, frame: &ViewportFrame<'_>) -> Rendered {
    let mut renderer = viewport_renderer(device, 4);
    render_with(&mut renderer, device, queue, frame)
}

fn render_with(
    renderer: &mut ViewportRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &ViewportFrame<'_>,
) -> Rendered {
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen target"),
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: renderer.format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("offscreen readback"),
        size: u64::from(ROW_PITCH * SIZE),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

    renderer.draw(
        device,
        queue,
        &mut encoder,
        &SurfaceTarget {
            view: &target_view,
            width: SIZE,
            height: SIZE,
        },
        Some(frame),
    );
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ROW_PITCH),
                rows_per_image: Some(SIZE),
            },
        },
        target.size(),
    );

    queue.submit([encoder.finish()]);

    renderer.after_submit(device, &no_wake());
    readback.map_async(wgpu::MapMode::Read, .., |result| result.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();

    let crate::PickPoll::Ready(pick) = answered_pick(renderer.picking(), device) else {
        panic!("the pick should be read back");
    };
    let pixels = readback.get_mapped_range(..).unwrap().to_vec();
    Rendered { pick, pixels }
}

fn pixel(rendered: &Rendered, at: DVec2) -> [u8; 4] {
    let offset = at.y as usize * ROW_PITCH as usize + at.x as usize * 4;
    rendered.pixels[offset..offset + 4].try_into().unwrap()
}

fn channel_coverage(
    rendered: &Rendered,
    channel: usize,
    pixels: impl Iterator<Item = DVec2>,
) -> f64 {
    let background = (crate::viewport::BACKGROUND.g * 255.0).round();
    pixels
        .map(|at| {
            (f64::from(pixel(rendered, at)[channel]) - background).max(0.0) / (255.0 - background)
        })
        .sum()
}

fn column(x: f64, around: f64, reach: f64) -> impl Iterator<Item = DVec2> {
    let rows = (around - reach).floor() as i64..=(around + reach).ceil() as i64;
    rows.map(move |row| DVec2::new(x, row as f64))
}

fn row(y: f64, around: f64, reach: f64) -> impl Iterator<Item = DVec2> {
    let columns = (around - reach).floor() as i64..=(around + reach).ceil() as i64;
    columns.map(move |column| DVec2::new(column as f64, y))
}

fn batch_of(scene: &mut Scene) -> &mut Batch {
    Arc::make_mut(&mut scene.batches[0])
}

fn line_and_marker() -> Scene {
    Scene {
        batches: vec![Arc::new(Batch {
            lines: vec![Line {
                start: Point3::new(-20.0, 0.0, 0.0),
                end: Point3::new(20.0, 0.0, 0.0),
                color: LINE_COLOR,
                width: 3.0,
                layer: Layer::Model,
                pick: PickId::from_index(0),
                stroke: Stroke::Solid,
            }],
            markers: vec![Marker {
                position: Point3::new(10.0, 20.0, 0.0),
                color: Color::from_rgb8(255, 255, 255),
                diameter: 7.0,
                layer: Layer::Model,
                pick: PickId::from_index(1),
            }],
            ..Batch::default()
        })],
        ..Scene::default()
    }
}

#[test]
fn lines_and_markers_keep_their_size_in_points_at_every_scale() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 100.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let scene = line_and_marker();
    let across_line = view.project(Point3::new(-10.0, 0.0, 0.0)).unwrap();
    let marker = view.project(Point3::new(10.0, 20.0, 0.0)).unwrap();

    let measure = |pixels_per_point: f32| {
        let rendered = render_frame(
            &device,
            &queue,
            &ViewportFrame {
                pixels_per_point,
                ..full_frame(&view, &scene, across_line)
            },
        );
        let line_width = channel_coverage(
            &rendered,
            0,
            column(across_line.x.floor(), across_line.y, 12.0),
        );
        let marker_width = channel_coverage(&rendered, 1, row(marker.y.floor(), marker.x, 20.0));
        (line_width, marker_width)
    };

    let (line_at_one, marker_at_one) = measure(1.0);
    let (line_at_two, marker_at_two) = measure(2.0);

    assert!((line_at_one - 3.0).abs() < 0.6, "{line_at_one}");
    assert!((line_at_two - 6.0).abs() < 0.8, "{line_at_two}");
    assert!((marker_at_one - 7.0).abs() < 1.0, "{marker_at_one}");
    assert!((marker_at_two - 14.0).abs() < 1.5, "{marker_at_two}");
}

#[test]
fn a_dashed_line_leaves_gaps_that_still_pick_it() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 100.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let mut scene = line_and_marker();

    batch_of(&mut scene).markers.clear();

    let from = view.project(Point3::new(-15.0, 0.0, 0.0)).unwrap();
    let to = view.project(Point3::new(15.0, 0.0, 0.0)).unwrap();

    let lit_along = |scene: &Scene, pick_at: DVec2| {
        let rendered = render(&device, &queue, &view, scene, pick_at);
        let lit: Vec<bool> = row(from.y.floor(), (from.x + to.x) / 2.0, (to.x - from.x) / 2.0)
            .map(|at| pixel(&rendered, at)[0] > 128)
            .collect();
        (lit, rendered.pick)
    };

    let (solid, _) = lit_along(&scene, from);

    batch_of(&mut scene).lines[0].stroke = Stroke::Dashed { along: 0.0 };

    let (dashed, _) = lit_along(&scene, from);
    let drawn = dashed.iter().filter(|lit| **lit).count() as f64 / dashed.len() as f64;
    let dashes = dashed.windows(2).filter(|pair| pair[0] && !pair[1]).count();
    let gap = dashed.iter().position(|lit| !lit).unwrap();
    let in_gap = DVec2::new(from.x.floor() + gap as f64, from.y.floor());
    let (_, pick) = lit_along(&scene, in_gap);
    let hit = pick
        .hits
        .iter()
        .find(|hit| Some(hit.id) == PickId::from_index(0))
        .unwrap();

    assert!(solid.iter().all(|lit| *lit));
    assert!((0.5..0.7).contains(&drawn), "{drawn}");
    assert!(dashes >= 8, "{dashes}");
    assert!(hit.offset_points < 1.5, "{hit:?}");
}

#[test]
fn picks_reach_as_far_in_points_at_a_doubled_scale() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 100.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let scene = line_and_marker();
    let above_line = view.project(Point3::new(-10.0, 0.0, 0.0)).unwrap() - DVec2::new(0.0, 12.0);
    let line = PickId::from_index(0).unwrap();

    let pick = |pixels_per_point: f32| {
        render_frame(
            &device,
            &queue,
            &ViewportFrame {
                pixels_per_point,
                ..full_frame(&view, &scene, above_line)
            },
        )
        .pick
    };

    let at_one = pick(1.0);
    let at_two = pick(2.0);
    let hit = at_two.hits.iter().find(|hit| hit.id == line).unwrap();

    assert!(at_one.hits.iter().all(|hit| hit.id != line), "{at_one:?}");
    assert!(
        (3.5..=5.5).contains(&hit.offset_points),
        "{}",
        hit.offset_points
    );
    assert!(hit.position.distance(Point3::new(-10.0, 0.0, 0.0)) < 1.0);
}

#[test]
fn draws_and_picks_a_line_over_a_fill() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 100.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let on_line = view.project(Point3::new(5.0, 0.0, 0.0)).unwrap();
    let off_line = view.project(Point3::new(5.0, 20.0, 0.0)).unwrap();

    let rendered = render(&device, &queue, &view, &scene(), on_line);

    let nearest = rendered.pick.hits[0];

    assert_eq!(nearest.id, PickId::from_index(0).unwrap());
    assert_eq!(nearest.offset_points, 0.0);
    assert!(nearest.position.distance(Point3::new(5.0, 0.0, 0.0)) < 0.5);
    assert!(
        rendered
            .pick
            .hits
            .iter()
            .any(|hit| hit.id == PickId::from_index(1).unwrap())
    );
    assert!(
        rendered
            .pick
            .hits
            .iter()
            .all(|hit| hit.id != PickId::from_index(2).unwrap())
    );

    let [red, green, blue, _] = pixel(&rendered, on_line);

    assert!(
        red > 200 && green < 80 && blue < 80,
        "line pixel was {red} {green} {blue}"
    );

    let [red, _, blue, _] = pixel(&rendered, off_line);

    assert!(blue > red, "fill pixel was not tinted blue");

    let rendered = render(
        &device,
        &queue,
        &view,
        &scene(),
        view.project(Point3::new(10.0, 12.0, 0.0)).unwrap(),
    );
    let marker = rendered
        .pick
        .hits
        .iter()
        .find(|hit| hit.id == PickId::from_index(2).unwrap())
        .unwrap();

    assert!(marker.offset_points > 0.0 && marker.offset_points < 7.5);
}

fn box_mesh(half: f64) -> ShadedMesh {
    cuboid_mesh(Vector3::splat(half))
}

fn cuboid_mesh(half: Vector3) -> ShadedMesh {
    let face = |normal: Vector3| {
        let (u, v) = normal.any_orthonormal_pair();

        let corner = |a: f64, b: f64| MeshPoint {
            position: Point3::ZERO + (normal + u * a + v * b) * half,
            normal,
        };
        MeshFace {
            points: vec![
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        }
    };
    ShadedMesh::new(
        [
            Vector3::X,
            Vector3::NEG_X,
            Vector3::Y,
            Vector3::NEG_Y,
            Vector3::Z,
            Vector3::NEG_Z,
        ]
        .map(face),
    )
}

#[test]
fn draws_shaded_faces_that_hide_what_is_behind_them_and_picks_the_face_in_front() {
    let Some((device, queue)) = gpu() else {
        return;
    };

    draws_and_picks_a_box(&device, &queue);
}

#[test]
fn a_downlevel_device_without_vertex_storage_draws_and_picks_faces() {
    let Some((device, queue)) = gpu_with(wgpu::Limits::downlevel_webgl2_defaults()) else {
        return;
    };

    assert_eq!(device.limits().max_storage_buffers_per_shader_stage, 0);

    draws_and_picks_a_box(&device, &queue);
}

#[test]
fn a_lost_device_is_reported_and_a_new_one_draws() {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let Some(lost) = opened_device(&instance) else {
        return;
    };
    let woken = Arc::new(AtomicBool::new(false));
    let wake = Arc::clone(&woken);

    let loss = DeviceLoss::watch(
        &lost.device,
        Arc::new(move || wake.store(true, Ordering::SeqCst)),
    );

    assert!(!loss.is_lost());

    lost.device.destroy();

    let _ = lost.device.poll(wgpu::PollType::wait_indefinitely());

    assert!(loss.is_lost());
    assert!(woken.load(Ordering::SeqCst));

    let reopened = opened_device(&instance).unwrap();
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 100.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let on_line = view.project(Point3::new(5.0, 0.0, 0.0)).unwrap();

    let rendered = render(&reopened.device, &reopened.queue, &view, &scene(), on_line);

    assert_eq!(rendered.pick.hits[0].id, PickId::from_index(0).unwrap());

    let [red, green, _, _] = pixel(&rendered, on_line);

    assert!(red > 200 && green < 80, "line pixel was {red} {green}");
}

fn opened_device(instance: &wgpu::Instance) -> Option<gpu::OpenedDevice> {
    let opened = pollster::block_on(gpu::open_device(
        instance,
        None,
        crate::AdapterPreference::default(),
    ))
    .ok();

    if let Some(opened) = &opened {
        remember_linear_resolve(&opened.adapter);
    } else {
        assert!(
            std::env::var_os(REQUIRE_GPU).is_none(),
            "no graphics adapter is available, and {REQUIRE_GPU} says the offscreen tests must run"
        );
    }
    opened
}

fn draws_and_picks_a_box(device: &wgpu::Device, queue: &wgpu::Queue) {
    let mesh = Arc::new(box_mesh(20.0));
    let styles: Vec<FaceStyle> = (0..6)
        .map(|index| FaceStyle {
            color: Color::from_rgb8(40, 200, 40),
            pick: PickId::from_index(10 + index),
            finish: None,
        })
        .collect();

    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh,
            faces: styles.into(),
            placement: None,
        }],
        batches: vec![Arc::new(Batch {
            lines: vec![Line {
                start: Point3::new(-50.0, 0.0, 0.0),
                end: Point3::new(50.0, 0.0, 0.0),
                color: LINE_COLOR,
                width: 3.0,
                layer: Layer::Model,
                pick: PickId::from_index(0),
                stroke: Stroke::Solid,
            }],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let on_top = view.project(Point3::new(0.0, 10.0, 20.0)).unwrap();
    let hidden_line = view.project(Point3::new(5.0, 0.0, 20.0)).unwrap();
    let visible_line = view.project(Point3::new(40.0, 0.0, 0.0)).unwrap();

    let rendered = render(device, queue, &view, &scene, on_top);

    let nearest = rendered.pick.hits[0];

    assert_eq!(nearest.id, PickId::from_index(14).unwrap());
    assert_eq!(nearest.offset_points, 0.0);
    assert!(nearest.position.distance(Point3::new(0.0, 10.0, 20.0)) < 0.5);

    let [red, green, blue, _] = pixel(&rendered, on_top);

    assert!(
        green > 60 && green > red * 2 && green > blue * 2,
        "face pixel was {red} {green} {blue}"
    );

    let [red, green, _, _] = pixel(&rendered, hidden_line);

    assert!(
        green > red,
        "the line inside the box showed through its top"
    );

    let [red, green, _, _] = pixel(&rendered, visible_line);

    assert!(
        red > 200 && green < 80,
        "the line outside the box was hidden"
    );

    let rendered = render(device, queue, &view, &scene, hidden_line);

    assert!(
        rendered
            .pick
            .hits
            .iter()
            .all(|hit| hit.id != PickId::from_index(0).unwrap())
    );
}

fn sectioned_box(cut_face: CutFace, normal: Vector3) -> Scene {
    let styles: Vec<FaceStyle> = (0..6)
        .map(|index| FaceStyle {
            color: Color::from_rgb8(40, 200, 40),
            pick: PickId::from_index(10 + index),
            finish: None,
        })
        .collect();
    let line = |z: f64, index: usize| Line {
        start: Point3::new(-50.0, z, z),
        end: Point3::new(50.0, z, z),
        color: LINE_COLOR,
        width: 3.0,
        layer: Layer::Model,
        pick: PickId::from_index(index),
        stroke: Stroke::Solid,
    };
    Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(20.0)),
            faces: styles.into(),
            placement: None,
        }],
        section: vec![SectionPlane {
            plane: Plane::new(Point3::ZERO, normal).unwrap(),
            cut_face,
        }],
        batches: vec![Arc::new(Batch {
            lines: vec![line(10.0, 0), line(-10.0, 1)],
            ..Batch::default()
        })],
        ..Scene::default()
    }
}

fn brightness([red, green, blue, _]: [u8; 4]) -> u32 {
    u32::from(red) + u32::from(green) + u32::from(blue)
}

#[test]
fn a_section_cuts_bodies_and_lines_away_caps_the_cut_and_picks_neither() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(150.0, f64::from(SIZE), f64::from(SIZE));
    let on_cap = view.project(Point3::new(5.0, 10.0, 0.0)).unwrap();
    let cut_line = view.project(Point3::new(28.0, 10.0, 10.0)).unwrap();
    let across_cap: Vec<DVec2> = row(on_cap.y, on_cap.x, 20.0).collect();

    let filled = render(
        &device,
        &queue,
        &view,
        &sectioned_box(CutFace::Filled, Vector3::Z),
        on_cap,
    );
    let hatched = render(
        &device,
        &queue,
        &view,
        &sectioned_box(CutFace::Hatched, Vector3::Z),
        cut_line,
    );
    let kept = render(
        &device,
        &queue,
        &view,
        &sectioned_box(CutFace::Filled, Vector3::NEG_Z),
        on_cap,
    );
    let whole = Scene {
        section: Vec::new(),
        ..sectioned_box(CutFace::Filled, Vector3::Z)
    };
    let whole = render(&device, &queue, &view, &whole, cut_line);

    let [red, green, blue, _] = pixel(&filled, on_cap);

    assert!(
        green > 40 && green > red * 2 && green > blue * 2,
        "the cap pixel was {red} {green} {blue}"
    );
    assert!(filled.pick.hits.is_empty(), "{:?}", filled.pick.hits);

    let filled_row: Vec<u32> = across_cap
        .iter()
        .map(|at| brightness(pixel(&filled, *at)))
        .collect();
    let hatched_row: Vec<u32> = across_cap
        .iter()
        .map(|at| brightness(pixel(&hatched, *at)))
        .collect();
    let spread = |row: &[u32]| row.iter().max().unwrap() - row.iter().min().unwrap();

    assert!(spread(&filled_row) < 20, "{filled_row:?}");
    assert!(spread(&hatched_row) > 60, "{hatched_row:?}");
    assert!(is_background(pixel(&hatched, cut_line)));

    let [red, green, _, _] = pixel(&whole, cut_line);

    assert!(red > 200 && green < 80, "the line was {red} {green}");
    assert_eq!(whole.pick.hits[0].id, PickId::from_index(0).unwrap());
    assert!(hatched.pick.hits.is_empty(), "{:?}", hatched.pick.hits);
    assert_eq!(kept.pick.hits[0].id, PickId::from_index(14).unwrap());
}

#[test]
fn a_see_through_face_is_not_capped_in_the_pick_pass_so_a_click_reaches_what_is_shown_behind_it() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(150.0, f64::from(SIZE), f64::from(SIZE));
    let through_hole = view.project(Point3::new(5.0, 10.0, 0.0)).unwrap();
    let below = PickId::from_index(24).unwrap();
    let mut scene = sectioned_box(CutFace::Filled, Vector3::Z);

    Arc::make_mut(&mut scene.meshes[0].faces)[5].color =
        Color::from_rgb8(40, 200, 40).with_alpha(0.0);
    scene.meshes.push(MeshInstance {
        mesh: Arc::new(box_mesh(20.0)),
        faces: (0..6)
            .map(|index| FaceStyle {
                color: Color::from_rgb8(200, 40, 40),
                pick: PickId::from_index(20 + index),
                finish: None,
            })
            .collect(),
        placement: RigidTransform::translation(Vector3::new(0.0, 0.0, -50.0)),
    });

    let rendered = render(&device, &queue, &view, &scene, through_hole);

    let [red, green, blue, _] = pixel(&rendered, through_hole);

    assert!(
        red > 40 && red > green * 2 && red > blue * 2,
        "the box behind the see-through face was {red} {green} {blue}"
    );
    assert_eq!(
        rendered.pick.hits.first().map(|hit| hit.id),
        Some(below),
        "{:?}",
        rendered.pick.hits
    );
}

#[test]
fn a_mesh_that_is_not_closed_is_cut_without_a_cap_so_its_far_side_is_seen_and_picked() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(150.0, f64::from(SIZE), f64::from(SIZE));
    let on_cap = view.project(Point3::new(5.0, 10.0, 0.0)).unwrap();
    let open = |closed: bool| {
        let mut scene = sectioned_box(CutFace::Filled, Vector3::Z);

        scene.meshes[0].mesh = Arc::new(box_mesh(20.0).with_closed(closed));
        scene
    };

    let closed = render(&device, &queue, &view, &open(true), on_cap);
    let sheet = render(&device, &queue, &view, &open(false), on_cap);

    assert!(closed.pick.hits.is_empty(), "{:?}", closed.pick.hits);
    assert!(
        !sheet.pick.hits.is_empty(),
        "the far side of the sheet was capped"
    );

    let [red, green, blue, _] = pixel(&sheet, on_cap);

    assert!(
        green > 40 && green > red * 2 && green > blue * 2,
        "the far side was {red} {green} {blue}"
    );
}

#[test]
fn faces_a_section_keeps_draw_as_before_seen_from_an_angle() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let viewpoint =
        Viewpoint::looking_from(Vector3::new(1.0, -1.5, 1.2), Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let kept_top = view.project(Point3::new(-5.0, 12.0, 20.0)).unwrap();
    let kept_side = view.project(Point3::new(20.0, 12.0, -5.0)).unwrap();
    let on_cap = view.project(Point3::new(-5.0, 0.0, 5.0)).unwrap();
    let whole = Scene {
        section: Vec::new(),
        ..sectioned_box(CutFace::Hatched, Vector3::NEG_Y)
    };

    let cut = render(
        &device,
        &queue,
        &view,
        &sectioned_box(CutFace::Filled, Vector3::NEG_Y),
        kept_top,
    );
    let whole = render(&device, &queue, &view, &whole, kept_top);

    assert_eq!(pixel(&cut, kept_top), pixel(&whole, kept_top));
    assert_eq!(pixel(&cut, kept_side), pixel(&whole, kept_side));
    assert_ne!(pixel(&cut, on_cap), pixel(&whole, on_cap));
    assert_eq!(cut.pick.hits[0].id, PickId::from_index(14).unwrap());
}

#[test]
fn face_colours_and_the_eye_follow_every_frame_with_one_renderer() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let mut renderer = viewport_renderer(&device, 4);
    let mesh = Arc::new(box_mesh(20.0));
    let painted = |color: Color| Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::clone(&mesh),
            faces: vec![
                FaceStyle {
                    color,
                    pick: None,
                    finish: None,
                };
                6
            ]
            .into(),
            placement: None,
        }],
        ..Scene::default()
    };
    let green = painted(Color::from_rgb8(40, 200, 40));
    let red = painted(Color::from_rgb8(200, 40, 40));
    let centred = View::new(
        Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 150.0).unwrap(),
        f64::from(SIZE),
        f64::from(SIZE),
    );
    let aside = View::new(
        Viewpoint::looking_from(Vector3::Z, Point3::new(60.0, 0.0, 0.0), 150.0).unwrap(),
        f64::from(SIZE),
        f64::from(SIZE),
    );
    let middle = DVec2::splat(f64::from(SIZE) / 2.0);

    let mut shown = |view: &View, scene: &Scene| {
        let rendered = render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(view, scene, middle),
        );
        pixel(&rendered, middle)
    };
    let greenish = |[red, green, blue, _]: [u8; 4]| green > 2 * red && green > 2 * blue;
    let reddish = |[red, green, blue, _]: [u8; 4]| red > 2 * green && red > 2 * blue;

    let first = shown(&centred, &green);
    let repainted = shown(&centred, &red);
    let again = shown(&centred, &red);
    let moved_away = shown(&aside, &red);
    let back = shown(&centred, &green);

    assert!(greenish(first), "{first:?}");
    assert!(reddish(repainted), "{repainted:?}");
    assert!(reddish(again), "{again:?}");
    assert!(is_background(moved_away), "{moved_away:?}");
    assert!(greenish(back), "{back:?}");
}

#[test]
fn faces_that_cannot_be_picked_still_hide_what_is_behind_them_from_picking() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(20.0)),
            faces: vec![
                FaceStyle {
                    color: Color::from_rgb8(90, 90, 90),
                    pick: None,
                    finish: None,
                };
                6
            ]
            .into(),
            placement: None,
        }],
        batches: vec![Arc::new(Batch {
            lines: vec![Line {
                start: Point3::new(-50.0, 0.0, 0.0),
                end: Point3::new(50.0, 0.0, 0.0),
                color: LINE_COLOR,
                width: 3.0,
                layer: Layer::Model,
                pick: PickId::from_index(0),
                stroke: Stroke::Solid,
            }],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let hidden_line = view.project(Point3::new(5.0, 0.0, 20.0)).unwrap();
    let visible_line = view.project(Point3::new(40.0, 0.0, 0.0)).unwrap();

    let behind = render(&device, &queue, &view, &scene, hidden_line);
    let beside = render(&device, &queue, &view, &scene, visible_line);

    assert!(behind.pick.hits.is_empty(), "{:?}", behind.pick.hits);
    assert_eq!(beside.pick.hits[0].id, PickId::from_index(0).unwrap());
}

fn is_line_red([red, green, blue, _]: [u8; 4]) -> bool {
    red > 200 && green < 80 && blue < 80
}

fn red_along(rendered: &Rendered, from: DVec2, to: DVec2) -> (usize, usize) {
    let steps = from.distance(to).ceil() as usize;
    let red = (0..=steps)
        .filter(|step| {
            let at = from.lerp(to, *step as f64 / steps as f64).round();
            is_line_red(pixel(rendered, at))
        })
        .count();
    (red, steps + 1 - red)
}

#[test]
fn a_line_dashed_where_hidden_also_draws_dashed_where_a_face_covers_it_and_picks_only_where_seen() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let scene_with = |seen_dashed: bool| Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(20.0)),
            faces: vec![
                FaceStyle {
                    color: Color::from_rgb8(90, 90, 90),
                    pick: PickId::from_index(1),
                    finish: None,
                };
                6
            ]
            .into(),
            placement: None,
        }],
        batches: vec![Arc::new(Batch {
            lines: vec![Line {
                start: Point3::new(-50.0, 0.0, 0.0),
                end: Point3::new(50.0, 0.0, 0.0),
                color: LINE_COLOR,
                width: 3.0,
                layer: Layer::Model,
                pick: PickId::from_index(0),
                stroke: Stroke::DashedWhereHidden {
                    along: 0.0,
                    seen_dashed,
                },
            }],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let solid = scene_with(false);
    let dashed = scene_with(true);
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let under_face = view.project(Point3::new(5.0, 0.0, 20.0)).unwrap();
    let in_the_open = view.project(Point3::new(40.0, 0.0, 0.0)).unwrap();
    let covered_span = (
        view.project(Point3::new(-15.0, 0.0, 0.0)).unwrap(),
        view.project(Point3::new(15.0, 0.0, 0.0)).unwrap(),
    );
    let open_span = (
        view.project(Point3::new(25.0, 0.0, 0.0)).unwrap(),
        view.project(Point3::new(35.0, 0.0, 0.0)).unwrap(),
    );

    let covered = render(&device, &queue, &view, &solid, under_face);
    let open = render(&device, &queue, &view, &solid, in_the_open);
    let open_dashed = render(&device, &queue, &view, &dashed, in_the_open);

    let (covered_red, covered_gaps) = red_along(&covered, covered_span.0, covered_span.1);

    assert!(
        covered_red > 0 && covered_gaps > 0,
        "covered {covered_red} red and {covered_gaps} gaps"
    );
    assert_eq!(red_along(&open, open_span.0, open_span.1).1, 0);
    assert!(red_along(&open_dashed, open_span.0, open_span.1).1 > 0);
    assert!(
        covered
            .pick
            .hits
            .iter()
            .all(|hit| hit.id == PickId::from_index(1).unwrap())
    );
    assert_eq!(open.pick.hits[0].id, PickId::from_index(0).unwrap());
}

#[test]
fn batches_outside_the_view_are_culled_but_a_mark_reaching_into_the_pick_window_still_picks() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let cursor = DVec2::new(100.0, 100.0);
    let diameter = 40.0;

    let beside = view
        .unproject(
            cursor + DVec2::new(crate::picking::PICK_RADIUS_POINTS + diameter * 0.25, 0.0),
            150.0,
        )
        .unwrap();
    let far_off = view.unproject(DVec2::new(-400.0, 100.0), 150.0).unwrap();
    let marker = |position: Point3, pick: usize| Marker {
        position,
        color: LINE_COLOR,
        diameter: diameter as f32,
        layer: Layer::Model,
        pick: PickId::from_index(pick),
    };

    let scene = Scene {
        batches: vec![
            Arc::new(Batch {
                markers: vec![marker(far_off, 1)],
                ..Batch::default()
            }),
            Arc::new(Batch {
                markers: vec![marker(beside, 0)],
                ..Batch::default()
            }),
        ],
        ..Scene::default()
    };

    let rendered = render(&device, &queue, &view, &scene, cursor);

    assert_eq!(
        rendered
            .pick
            .hits
            .iter()
            .map(|hit| hit.id)
            .collect::<Vec<_>>(),
        vec![PickId::from_index(0).unwrap()]
    );
    assert!(is_line_red(pixel(&rendered, cursor)));
}

#[test]
fn the_front_layer_draws_and_picks_over_faces_in_front_of_it() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(20.0)),
            faces: vec![
                FaceStyle {
                    color: Color::from_rgb8(90, 90, 90),
                    pick: None,
                    finish: None,
                };
                6
            ]
            .into(),
            placement: None,
        }],
        translucent_meshes: Vec::new(),
        overlay_meshes: Vec::new(),
        flat_meshes: Vec::new(),
        reflective_meshes: Vec::new(),
        silhouettes: Vec::new(),
        reflection: Reflection::default(),
        lighting: None,
        backdrop: None,
        section: Vec::new(),
        grid: None,
        pictures: Vec::new(),
        batch_bounds: Default::default(),
        lit: LitPicks::default(),
        batches: vec![Arc::new(Batch {
            lines: vec![Line {
                start: Point3::new(-50.0, 0.0, 0.0),
                end: Point3::new(50.0, 0.0, 0.0),
                color: LINE_COLOR,
                width: 3.0,
                layer: Layer::Front,
                pick: PickId::from_index(0),
                stroke: Stroke::Solid,
            }],
            markers: vec![Marker {
                position: Point3::new(-15.0, 0.0, 0.0),
                color: Color::from_rgb8(255, 255, 255),
                diameter: 9.0,
                layer: Layer::Front,
                pick: PickId::from_index(1),
            }],
            fills: vec![square_fill(-5.0, 10.0, Layer::Front, 2)],
            runs: Vec::new(),
            lit_by_pick: false,
        })],
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let line_inside = view.project(Point3::new(5.0, 0.0, 0.0)).unwrap();
    let marker_inside = view.project(Point3::new(-15.0, 0.0, 0.0)).unwrap();
    let fill_inside = view.project(Point3::new(5.0, 6.0, -5.0)).unwrap();

    let on_line = render(&device, &queue, &view, &scene, line_inside);
    let on_marker = render(&device, &queue, &view, &scene, marker_inside);
    let on_fill = render(&device, &queue, &view, &scene, fill_inside);

    let [red, green, blue, _] = pixel(&on_line, line_inside);

    assert!(
        red > 230 && green < 40 && blue < 40,
        "the line inside the box was hidden or tinted: {red} {green} {blue}"
    );

    let [red, green, blue, _] = pixel(&on_line, marker_inside);

    assert!(
        red > 200 && green > 200 && blue > 200,
        "the marker inside the box was hidden: {red} {green} {blue}"
    );

    let [red, _, blue, _] = pixel(&on_line, fill_inside);

    assert!(blue > red + 10, "the fill inside the box was hidden");
    assert_eq!(on_line.pick.hits[0].id, PickId::from_index(0).unwrap());
    assert_eq!(on_line.pick.hits[0].offset_points, 0.0);
    assert!(
        on_line.pick.hits[0]
            .position
            .distance(Point3::new(5.0, 0.0, 0.0))
            < 0.5
    );
    assert!(
        on_marker
            .pick
            .hits
            .iter()
            .any(|hit| hit.id == PickId::from_index(1).unwrap() && hit.offset_points == 0.0)
    );
    assert_eq!(on_fill.pick.hits[0].id, PickId::from_index(2).unwrap());
    assert_eq!(on_fill.pick.hits[0].offset_points, 0.0);
}

fn square_fill(z: f64, half: f64, layer: Layer, index: usize) -> Fill {
    Fill::convex(
        &[
            Point3::new(-half, -half, z),
            Point3::new(half, -half, z),
            Point3::new(half, half, z),
            Point3::new(-half, half, z),
        ],
        Color::from_rgba8(0, 0, 255, 40),
        layer,
        PickId::from_index(index),
    )
}

#[test]
fn reference_fills_are_picked_only_where_nothing_else_is() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let top_face = PickId::from_index(14).unwrap();
    let styles: Vec<FaceStyle> = (0..6)
        .map(|index| FaceStyle {
            color: Color::from_rgb8(40, 200, 40),
            pick: PickId::from_index(10 + index),
            finish: None,
        })
        .collect();
    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(20.0)),
            faces: styles.into(),
            placement: None,
        }],
        batches: vec![Arc::new(Batch {
            fills: vec![
                square_fill(40.0, 60.0, Layer::Reference, 1),
                square_fill(30.0, 60.0, Layer::Reference, 2),
                square_fill(20.0, 5.0, Layer::Model, 3),
            ],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));

    let first_hit = |at: Point3| {
        render(&device, &queue, &view, &scene, view.project(at).unwrap())
            .pick
            .hits
            .first()
            .map(|hit| (hit.id, hit.position))
    };

    let (id, position) = first_hit(Point3::new(12.0, 12.0, 20.0)).unwrap();

    assert_eq!(id, top_face);
    assert!(position.distance(Point3::new(12.0, 12.0, 20.0)) < 0.5);

    let (id, _) = first_hit(Point3::new(0.0, 0.0, 20.0)).unwrap();

    assert_eq!(id, PickId::from_index(3).unwrap());

    let (id, position) = first_hit(Point3::new(45.0, 45.0, 40.0)).unwrap();

    assert_eq!(id, PickId::from_index(1).unwrap());
    assert!((position.z - 40.0).abs() < 0.5, "{position:?}");
}

#[test]
fn a_pick_whose_frame_was_never_submitted_fails_and_the_next_one_wakes_the_app_and_is_read() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 100.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let on_line = view.project(Point3::new(5.0, 0.0, 0.0)).unwrap();
    let mut renderer = viewport_renderer(&device, 4);
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen target"),
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let scene = scene();

    let draw = |renderer: &mut ViewportRenderer| {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

        renderer.draw(
            &device,
            &queue,
            &mut encoder,
            &SurfaceTarget {
                view: &target_view,
                width: SIZE,
                height: SIZE,
            },
            Some(&ViewportFrame {
                rect: ViewportRect {
                    x: 0.0,
                    y: 0.0,
                    width: SIZE as f32,
                    height: SIZE as f32,
                },
                view: &view,
                scene: &scene,
                pick_at: Some(on_line),
                pixels_per_point: 1.0,
            }),
        );
        encoder
    };

    let idle = renderer.picking().is_answered(&device);

    drop(draw(&mut renderer));

    let pending = renderer.picking().poll(&device);

    renderer.picking().abandon_unsubmitted();

    let abandoned_is_answered = renderer.picking().is_answered(&device);
    let abandoned = renderer.picking().poll(&device);
    let encoder = draw(&mut renderer);
    let wakes = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&wakes);
    let wake: crate::gpu::Wake = Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });

    queue.submit([encoder.finish()]);

    renderer.picking().after_submit(&device, &wake);

    let woken = (0..5_000).any(|_| {
        let woken = wakes.load(Ordering::SeqCst) > 0;

        if !woken {
            std::thread::sleep(Duration::from_millis(1));
        }
        woken
    });
    let answered = (0..5_000).any(|_| {
        let answered = renderer.picking().is_answered(&device);

        if !answered {
            std::thread::sleep(Duration::from_millis(1));
        }
        answered
    });
    let read = renderer.picking().poll(&device);

    assert!(!idle);
    assert_eq!(pending, crate::PickPoll::Pending);
    assert!(abandoned_is_answered);
    assert_eq!(abandoned, crate::PickPoll::Failed);
    assert!(woken);
    assert!(answered);
    assert!(matches!(read, crate::PickPoll::Ready(pick) if !pick.hits.is_empty()));
}

#[test]
fn a_viewport_of_no_size_keeps_its_meshes_until_the_scene_drops_them() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let mut renderer = viewport_renderer(&device, 4);
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen target"),
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));

    let mut draw = |scene: &Scene, size: f32| {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

        renderer.draw(
            &device,
            &queue,
            &mut encoder,
            &SurfaceTarget {
                view: &target_view,
                width: SIZE,
                height: SIZE,
            },
            Some(&ViewportFrame {
                rect: ViewportRect {
                    x: 0.0,
                    y: 0.0,
                    width: size,
                    height: size,
                },
                view: &view,
                scene,
                pick_at: None,
                pixels_per_point: 1.0,
            }),
        );
        queue.submit([encoder.finish()]);
    };
    let mesh = Arc::new(box_mesh(20.0));
    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::clone(&mesh),
            faces: vec![
                FaceStyle {
                    color: Color::from_rgb8(40, 200, 40),
                    pick: None,
                    finish: None,
                };
                6
            ]
            .into(),
            placement: None,
        }],
        ..Scene::default()
    };

    draw(&scene, SIZE as f32);
    drop(scene);

    assert_eq!(Arc::strong_count(&mesh), 3);

    draw(&Scene::default(), 0.0);

    assert_eq!(Arc::strong_count(&mesh), 3);

    draw(&Scene::default(), SIZE as f32);

    assert_eq!(Arc::strong_count(&mesh), 1);
}

#[test]
fn a_buffer_grows_with_headroom_and_shrinks_back_once_an_upload_fills_under_a_quarter() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let mut buffer = GrowableBuffer::new(&device, "test", wgpu::BufferUsages::VERTEX);
    let floats = |count: u64| Records {
        count,
        per_primitive: 1,
        records: std::iter::repeat_n(1.0f32.to_le_bytes(), count as usize),
    };

    let written = buffer.upload(&device, &queue, floats(100_000));
    let grown = buffer.size();

    buffer.upload(&device, &queue, floats(50_000));

    let after_half = buffer.size();

    buffer.upload(&device, &queue, floats(10));

    let after_small = buffer.size();

    assert_eq!(written, 100_000);
    assert_eq!(grown, 500_000);
    assert_eq!(after_half, grown);
    assert_eq!(after_small, GrowableBuffer::INITIAL_SIZE);
}

fn is_background([red, green, blue, _]: [u8; 4]) -> bool {
    let expected = [
        crate::viewport::BACKGROUND.r,
        crate::viewport::BACKGROUND.g,
        crate::viewport::BACKGROUND.b,
    ]
    .map(|channel| (channel * 255.0).round());
    [red, green, blue]
        .into_iter()
        .zip(expected)
        .all(|(actual, expected)| (f64::from(actual) - expected).abs() <= 1.0)
}

fn looking_down(distance: f64, width: f64, height: f64) -> View {
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, distance).unwrap();
    View::new(viewpoint, width, height)
}

#[test]
fn a_viewport_away_from_the_corner_draws_and_picks_inside_its_rect_only() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let rect = ViewportRect {
        x: 60.0,
        y: 40.0,
        width: 120.0,
        height: 100.0,
    };
    let corner = DVec2::new(f64::from(rect.x), f64::from(rect.y));
    let view = looking_down(100.0, f64::from(rect.width), f64::from(rect.height));
    let mut scene = line_and_marker();

    batch_of(&mut scene)
        .fills
        .push(square_fill(-1.0, 500.0, Layer::Reference, 5));

    let on_line = view.project(Point3::new(-10.0, 0.0, 0.0)).unwrap();
    let marker = view.project(Point3::new(10.0, 20.0, 0.0)).unwrap();

    let rendered = render_frame(
        &device,
        &queue,
        &ViewportFrame {
            rect,
            view: &view,
            scene: &scene,
            pick_at: Some(on_line),
            pixels_per_point: 1.0,
        },
    );
    let nearest = rendered.pick.hits[0];

    assert_eq!(nearest.id, PickId::from_index(0).unwrap());
    assert_eq!(nearest.offset_points, 0.0);
    assert!(nearest.position.distance(Point3::new(-10.0, 0.0, 0.0)) < 0.5);

    let [red, green, blue, _] = pixel(&rendered, corner + on_line);

    assert!(
        red > 200 && green < 80 && blue < 80,
        "line pixel was {red} {green} {blue}"
    );

    let [red, green, blue, _] = pixel(&rendered, corner + marker);

    assert!(
        red > 200 && green > 200 && blue > 200,
        "marker pixel was {red} {green} {blue}"
    );

    let [red, _, blue, _] = pixel(&rendered, corner + DVec2::new(5.0, 5.0));

    assert!(blue > red, "the fill did not reach the viewport's corner");

    for outside in [
        DVec2::new(10.0, 10.0),
        DVec2::new(59.0, 100.0),
        DVec2::new(181.0, 100.0),
        DVec2::new(100.0, 39.0),
        DVec2::new(100.0, 141.0),
    ] {
        assert!(
            is_background(pixel(&rendered, outside)),
            "{outside} outside the viewport was drawn on"
        );
    }
}

#[test]
fn markers_are_round_and_picked_only_where_they_cover() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let scene = Scene {
        batches: vec![Arc::new(Batch {
            markers: vec![Marker {
                position: Point3::ZERO,
                color: Color::from_rgb8(255, 255, 255),
                diameter: 9.0,
                layer: Layer::Model,
                pick: PickId::from_index(0),
            }],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let center = view.project(Point3::ZERO).unwrap();
    let marker = PickId::from_index(0).unwrap();

    let at_center = render(&device, &queue, &view, &scene, center);
    let diagonal = render(
        &device,
        &queue,
        &view,
        &scene,
        center + DVec2::new(6.0, 6.0),
    );
    let beside = render(
        &device,
        &queue,
        &view,
        &scene,
        center + DVec2::new(4.0, 0.0),
    );

    let [red, green, blue, _] = pixel(&at_center, center);

    assert!(red > 240 && green > 240 && blue > 240);
    assert!(is_background(pixel(
        &at_center,
        center + DVec2::new(4.0, 4.0)
    )));
    assert!(is_background(pixel(
        &at_center,
        center + DVec2::new(6.0, 0.0)
    )));
    assert_eq!(at_center.pick.hits[0].id, marker);
    assert_eq!(at_center.pick.hits[0].offset_points, 0.0);
    assert!(at_center.pick.hits[0].position.distance(Point3::ZERO) < 0.5);

    let offset = |rendered: &Rendered| {
        rendered
            .pick
            .hits
            .iter()
            .find(|hit| hit.id == marker)
            .unwrap()
            .offset_points
    };

    assert!(
        (2.0..5.0).contains(&offset(&diagonal)),
        "{}",
        offset(&diagonal)
    );
    assert_eq!(offset(&beside), 0.0);
}

#[test]
fn a_marker_with_no_colour_draws_nothing_but_is_still_picked() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let unmarked = PickId::from_index(1).unwrap();
    let under = Scene {
        batches: vec![Arc::new(Batch {
            fills: vec![Fill::convex(
                &[
                    Point3::new(-10.0, -10.0, 0.0),
                    Point3::new(10.0, -10.0, 0.0),
                    Point3::new(10.0, 10.0, 0.0),
                    Point3::new(-10.0, 10.0, 0.0),
                ],
                Color::from_rgb8(0, 0, 255),
                Layer::Model,
                PickId::from_index(0),
            )],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let mut over = under.clone();

    batch_of(&mut over).markers.push(Marker {
        position: Point3::ZERO,
        color: Color::from_rgba8(0, 0, 0, 0),
        diameter: 9.0,
        layer: Layer::Model,
        pick: Some(unmarked),
    });

    let center = view.project(Point3::ZERO).unwrap();

    let without = render(&device, &queue, &view, &under, center);
    let with = render(&device, &queue, &view, &over, center);

    assert_eq!(pixel(&with, center), pixel(&without, center));
    assert!(pixel(&with, center)[2] > 200);
    assert_eq!(with.pick.hits[0].id, unmarked);
}

#[test]
fn a_translucent_mesh_blends_over_what_is_behind_it_and_is_never_picked() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(200.0, f64::from(SIZE), f64::from(SIZE));
    let solid_pick = PickId::from_index(0).unwrap();
    let solid = MeshInstance {
        mesh: Arc::new(box_mesh(20.0)),
        faces: vec![
            FaceStyle {
                color: Color::from_rgb8(255, 0, 0),
                pick: Some(solid_pick),
                finish: None,
            };
            6
        ]
        .into(),
        placement: None,
    };
    let glass = MeshInstance {
        mesh: Arc::new(box_mesh(40.0)),
        faces: vec![
            FaceStyle {
                color: Color::from_rgba8(0, 255, 0, 80),
                pick: None,
                finish: None,
            };
            6
        ]
        .into(),
        placement: None,
    };

    let both = Scene {
        meshes: vec![solid.clone()],
        translucent_meshes: vec![glass],
        ..Scene::default()
    };
    let alone = Scene {
        meshes: vec![solid],
        ..Scene::default()
    };
    let middle = view.project(Point3::ZERO).unwrap();
    let rim = view.project(Point3::new(30.0, 0.0, 0.0)).unwrap();

    let through = render(&device, &queue, &view, &both, middle);
    let bare = render(&device, &queue, &view, &alone, middle);
    let at_rim = render(&device, &queue, &view, &both, rim);

    let [_, green, ..] = pixel(&through, middle);
    let [_, bare_green, ..] = pixel(&bare, middle);
    let [rim_red, rim_green, ..] = pixel(&at_rim, rim);

    assert!(
        green > bare_green + 20,
        "the glass added {green} over {bare_green}"
    );
    assert!(
        rim_green > 15 && rim_red < 60,
        "the glass alone showed as {rim_red} {rim_green}"
    );
    assert_eq!(through.pick.hits[0].id, solid_pick);
    assert_eq!(at_rim.pick.hits.len(), 0);
}

#[test]
fn an_overlay_mesh_shows_through_whatever_covers_it_and_is_never_picked() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(200.0, f64::from(SIZE), f64::from(SIZE));
    let cover_pick = PickId::from_index(0).unwrap();
    let cover = MeshInstance {
        mesh: Arc::new(box_mesh(40.0)),
        faces: vec![
            FaceStyle {
                color: Color::from_rgb8(255, 0, 0),
                pick: Some(cover_pick),
                finish: None,
            };
            6
        ]
        .into(),
        placement: None,
    };
    let inside = MeshInstance {
        mesh: Arc::new(box_mesh(10.0)),
        faces: vec![
            FaceStyle {
                color: Color::from_rgba8(0, 255, 0, 120),
                pick: None,
                finish: None,
            };
            6
        ]
        .into(),
        placement: None,
    };

    let both = Scene {
        meshes: vec![cover.clone()],
        overlay_meshes: vec![inside],
        ..Scene::default()
    };
    let alone = Scene {
        meshes: vec![cover],
        ..Scene::default()
    };
    let middle = view.project(Point3::ZERO).unwrap();

    let through = render(&device, &queue, &view, &both, middle);
    let bare = render(&device, &queue, &view, &alone, middle);

    let [_, green, ..] = pixel(&through, middle);
    let [_, bare_green, ..] = pixel(&bare, middle);

    assert!(
        green > bare_green + 40,
        "the covered overlay added {green} over {bare_green}"
    );
    assert_eq!(through.pick.hits[0].id, cover_pick);
}

#[test]
fn a_flat_mesh_shows_its_colour_unlit_hides_what_is_behind_it_and_is_picked() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(200.0, f64::from(SIZE), f64::from(SIZE));
    let paper = Color::from_rgb8(236, 238, 242);
    let face_pick = PickId::from_index(0).unwrap();

    let flat = MeshInstance {
        mesh: Arc::new(box_mesh(40.0)),
        faces: vec![
            FaceStyle {
                color: paper,
                pick: Some(face_pick),
                finish: None,
            };
            6
        ]
        .into(),
        placement: None,
    };
    let scene = Scene {
        flat_meshes: vec![flat],
        batches: vec![Arc::new(Batch {
            lines: vec![Line {
                start: Point3::new(-60.0, 0.0, -30.0),
                end: Point3::new(60.0, 0.0, -30.0),
                color: Color::from_rgb8(255, 0, 0),
                width: 3.0,
                layer: Layer::Model,
                pick: PickId::from_index(1),
                stroke: Stroke::Solid,
            }],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let middle = view.project(Point3::new(0.0, 5.0, 0.0)).unwrap();
    let behind = view.project(Point3::new(5.0, 0.0, 0.0)).unwrap();

    let rendered = render(&device, &queue, &view, &scene, middle);

    assert_eq!(pixel(&rendered, middle)[..3], [236, 238, 242]);
    assert_eq!(pixel(&rendered, behind)[..3], [236, 238, 242]);
    assert_eq!(rendered.pick.hits[0].id, face_pick);
}

fn bumped_square(half: f64, steps: u32) -> ShadedMesh {
    let side = steps + 1;
    let points = (0..side)
        .flat_map(|row| (0..side).map(move |column| (column, row)))
        .map(|(column, row)| {
            let at = |index: u32| (f64::from(index) / f64::from(steps) * 2.0 - 1.0) * half;
            let (x, y) = (at(column), at(row));
            MeshPoint {
                position: Point3::new(x, y, 0.0),
                normal: Vector3::new(x / half * 1.7, y / half * 1.7, 1.0).normalize(),
            }
        })
        .collect();
    let triangles = (0..steps)
        .flat_map(|row| (0..steps).map(move |column| (column, row)))
        .flat_map(|(column, row)| {
            let corner = |column: u32, row: u32| row * side + column;
            let (a, b) = (corner(column, row), corner(column + 1, row));
            let (c, d) = (corner(column + 1, row + 1), corner(column, row + 1));
            [[a, b, c], [a, c, d]]
        })
        .collect();
    ShadedMesh::new([MeshFace { points, triangles }])
}

fn half_covered_column(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    linear: bool,
) -> ([u8; 4], [u8; 4], [u8; 4], [u8; 4]) {
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let half_pixel = view.units_per_pixel_at(100.0) * 0.5;
    let quad = |left: f64, right: f64, color: Color| {
        Fill::convex(
            &[
                Point3::new(left, -30.0, 0.0),
                Point3::new(right, -30.0, 0.0),
                Point3::new(right, 30.0, 0.0),
                Point3::new(left, 30.0, 0.0),
            ],
            color,
            Layer::Model,
            None,
        )
    };

    let scene = Scene::from(Batch {
        fills: vec![
            quad(half_pixel, 40.0, Color::from_rgb8(255, 255, 255)),
            quad(-40.0, -20.0, Color::from_rgb8(128, 128, 128)),
        ],
        ..Batch::default()
    });
    let centre = view.project(Point3::ZERO).unwrap();
    let mut renderer = viewport_renderer(device, 4);

    renderer.set_linear_resolve(linear);

    let rendered = render_with(
        &mut renderer,
        device,
        queue,
        &full_frame(&view, &scene, centre),
    );
    let image = export_image(
        &renderer,
        device,
        queue,
        &ImageRequest {
            size: SurfaceSize {
                width: SIZE,
                height: SIZE,
            },
            view: &view,
            scene: &scene,
            pixels_per_point: 1.0,
            background: Background::Viewport,
        },
        64,
    );
    let at = |point: Point3| pixel(&rendered, view.project(point).unwrap().floor());
    (
        pixel(&rendered, centre.floor()),
        at(Point3::new(-30.0, 0.0, 0.0)),
        at(Point3::new(-10.0, 25.0, 0.0)),
        image_pixel(&image, centre.floor()),
    )
}

#[test]
fn multisampled_edges_resolve_in_linear_light_and_opaque_colours_keep_their_bytes() {
    let Some((device, queue)) = gpu() else {
        return;
    };

    if !linear_resolve() {
        return;
    }

    let canvas = [
        crate::viewport::BACKGROUND.r,
        crate::viewport::BACKGROUND.g,
        crate::viewport::BACKGROUND.b,
    ]
    .map(|channel| (channel * 255.0).round() as u8);
    let decode = |encoded: f64| {
        if encoded <= 0.04045 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        }
    };
    let encode = |linear: f64| 1.055 * linear.powf(1.0 / 2.4) - 0.055;
    let canvas_red = f64::from(canvas[0]) / 255.0;

    let (linear_edge, linear_grey, linear_canvas, linear_image) =
        half_covered_column(&device, &queue, true);
    let (gamma_edge, gamma_grey, gamma_canvas, gamma_image) =
        half_covered_column(&device, &queue, false);
    let linear_half = encode((1.0 + decode(canvas_red)) / 2.0) * 255.0;
    let gamma_half = (255.0 + f64::from(canvas[0])) / 2.0;

    assert!(
        (f64::from(linear_edge[0]) - linear_half).abs() <= 3.0,
        "{linear_edge:?} against {linear_half}"
    );
    assert!(
        (f64::from(gamma_edge[0]) - gamma_half).abs() <= 3.0,
        "{gamma_edge:?} against {gamma_half}"
    );
    assert_eq!(linear_image, linear_edge);
    assert_eq!(gamma_image, gamma_edge);
    assert_eq!(linear_grey[..3], [128, 128, 128]);
    assert_eq!(gamma_grey[..3], [128, 128, 128]);
    assert_eq!(linear_canvas[..3], canvas);
    assert_eq!(gamma_canvas[..3], canvas);
}

fn cylinder(radius: f64, length: f64, segments: u32) -> ShadedMesh {
    let points = (0..=segments)
        .flat_map(|step| {
            let angle = std::f64::consts::TAU * f64::from(step) / f64::from(segments);
            let normal = Vector3::new(0.0, angle.cos(), angle.sin());
            [-0.5, 0.5].map(|end| MeshPoint {
                position: Point3::new(end * length, 0.0, 0.0) + normal * radius,
                normal,
            })
        })
        .collect();
    let triangles = (0..segments)
        .flat_map(|step| {
            let first = step * 2;
            [[first, first + 2, first + 3], [first, first + 3, first + 1]]
        })
        .collect();
    ShadedMesh::new([MeshFace { points, triangles }])
}

const SILHOUETTE_COLOR: Color = Color::from_rgb8(250, 20, 20);

fn silhouetted(mesh: &Arc<ShadedMesh>, with_faces: bool) -> Scene {
    Scene {
        meshes: match with_faces {
            true => vec![MeshInstance {
                mesh: Arc::clone(mesh),
                faces: vec![FaceStyle {
                    color: Color::from_rgb8(120, 120, 120),
                    pick: PickId::from_index(0),
                    finish: None,
                }]
                .into(),
                placement: None,
            }],
            false => Vec::new(),
        },
        silhouettes: vec![Silhouette {
            mesh: Arc::clone(mesh),
            color: SILHOUETTE_COLOR,
            width: 2.0,
            dashed: false,
            dashed_where_hidden: false,
            placement: None,
        }],
        ..Scene::default()
    }
}

fn red_runs(rendered: &Rendered, pixels: impl Iterator<Item = DVec2>) -> Vec<f64> {
    let mut runs: Vec<(f64, f64)> = Vec::new();
    let mut previous = false;

    for at in pixels {
        let [red, green, _, _] = pixel(rendered, at);

        let lit = i32::from(red) - i32::from(green) > 100;

        match (lit, previous, runs.last_mut()) {
            (true, true, Some((sum, count))) => {
                *sum += at.y;
                *count += 1.0;
            }

            (true, _, _) => runs.push((at.y, 1.0)),
            (false, _, _) => {}
        }

        previous = lit;
    }
    runs.into_iter().map(|(sum, count)| sum / count).collect()
}

#[test]
fn a_cylinder_seen_side_on_shows_its_silhouette_wherever_the_view_turns() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let mesh = Arc::new(cylinder(15.0, 60.0, 48));
    let top = looking_down(200.0, f64::from(SIZE), f64::from(SIZE));
    let tilted = View::new(
        Viewpoint::looking_from(Vector3::new(0.5, -1.0, 0.8), Point3::ZERO, 200.0).unwrap(),
        f64::from(SIZE),
        f64::from(SIZE),
    );
    let middle = top.project(Point3::ZERO).unwrap();
    let side = top.project(Point3::new(0.0, 15.0, 0.0)).unwrap();

    let across = |view: &View, scene: &Scene| {
        let centre = view.project(Point3::ZERO).unwrap();
        let rendered = render(&device, &queue, view, scene, centre);
        red_runs(&rendered, column(centre.x.floor(), centre.y, 40.0))
    };

    let shaded = render(&device, &queue, &top, &silhouetted(&mesh, true), middle);
    let plain = render(
        &device,
        &queue,
        &top,
        &Scene {
            silhouettes: Vec::new(),
            ..silhouetted(&mesh, true)
        },
        middle,
    );
    let from_above = across(&top, &silhouetted(&mesh, true));
    let turned = across(&tilted, &silhouetted(&mesh, true));
    let wireframe = across(&tilted, &silhouetted(&mesh, false));
    let silhouette_pixel = pixel(&shaded, side.floor());

    assert!(
        silhouette_pixel[0] > 200 && silhouette_pixel[1] < 60,
        "{silhouette_pixel:?}"
    );
    assert!(pixel(&plain, side.floor())[0] < 200);
    assert!(i32::from(pixel(&shaded, middle)[0]) - i32::from(pixel(&shaded, middle)[1]) < 20);
    assert_eq!(from_above.len(), 2, "{from_above:?}");
    assert!(
        from_above
            .iter()
            .all(|y| ((y - middle.y).abs() - (side.y - middle.y).abs()).abs() < 1.5),
        "{from_above:?} against {side:?}"
    );
    assert_eq!(turned.len(), 2, "{turned:?}");
    assert_eq!(wireframe.len(), 2, "{wireframe:?}");
    assert_eq!(shaded.pick.hits[0].id, PickId::from_index(0).unwrap());
}

const RINGS_ACROSS: usize = 15;
const RING_SPACING: f64 = 4.0;

fn ring_centre(index: usize) -> Point3 {
    let along = |place: usize| (place as f64 - (RINGS_ACROSS as f64 - 1.0) * 0.5) * RING_SPACING;
    Point3::new(
        along(index % RINGS_ACROSS),
        along(index / RINGS_ACROSS),
        0.0,
    )
}

fn dominant_channel([red, green, blue, _]: [u8; 4]) -> Option<usize> {
    let channels = [red, green, blue].map(i32::from);
    (0..3).find(|channel| {
        (0..3)
            .filter(|other| other != channel)
            .all(|other| channels[*channel] - channels[other] > 100)
    })
}

#[test]
fn silhouettes_past_one_window_of_styles_each_draw_in_their_own_colour_where_placed() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(120.0, f64::from(SIZE), f64::from(SIZE));
    let count = RINGS_ACROSS * RINGS_ACROSS;
    let colour_of = |index: usize| match index < 192 {
        true => (0, Color::from_rgb8(250, 20, 20)),
        false => (1, Color::from_rgb8(20, 250, 20)),
    };

    let scene = Scene {
        silhouettes: (0..count)
            .map(|index| Silhouette {
                mesh: Arc::new(cylinder(1.2, 3.0, 24)),
                color: colour_of(index).1,
                width: 2.0,
                dashed: false,
                dashed_where_hidden: false,
                placement: RigidTransform::translation(ring_centre(index) - Point3::ZERO),
            })
            .collect(),
        ..Scene::default()
    };
    let centre = view.project(Point3::ZERO).unwrap();

    let rendered = render(&device, &queue, &view, &scene, centre);

    for index in [0, 1, 191, 192, 193, count - 1] {
        let at = view.project(ring_centre(index)).unwrap();
        let channels: Vec<usize> = column(at.x.floor(), at.y, 6.0)
            .filter_map(|pixel_at| dominant_channel(pixel(&rendered, pixel_at)))
            .collect();

        assert!(channels.len() >= 2, "ring {index}: {channels:?}");
        assert!(
            channels
                .iter()
                .all(|channel| *channel == colour_of(index).0),
            "ring {index}: {channels:?}"
        );
    }
}

fn red_run_count(rendered: &Rendered, pixels: impl Iterator<Item = DVec2>) -> usize {
    let mut previous = false;
    let mut runs = 0;

    for at in pixels {
        let [red, green, _, _] = pixel(rendered, at);

        let lit = i32::from(red) - i32::from(green) > 100;

        if lit && !previous {
            runs += 1;
        }

        previous = lit;
    }
    runs
}

#[test]
fn a_silhouette_dashed_where_hidden_shows_dashes_only_where_a_face_covers_it_and_never_picks() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let cylinder = Arc::new(cylinder(15.0, 60.0, 48));
    let covering = MeshInstance {
        mesh: Arc::new(box_mesh(20.0)),
        faces: vec![
            FaceStyle {
                color: Color::from_rgb8(90, 90, 90),
                pick: PickId::from_index(1),
                finish: None,
            };
            6
        ]
        .into(),
        placement: None,
    };

    let scene = |dashed_where_hidden: bool| {
        let mut scene = silhouetted(&cylinder, true);

        scene.meshes.push(covering.clone());

        if let Some(silhouette) = scene.silhouettes.first_mut() {
            silhouette.dashed_where_hidden = dashed_where_hidden;
        }
        scene
    };
    let view = looking_down(120.0, f64::from(SIZE), f64::from(SIZE));
    let under_face = view.project(Point3::new(0.0, 15.0, 0.0)).unwrap().floor();
    let in_the_open = view.project(Point3::new(25.0, 15.0, 0.0)).unwrap().floor();
    let box_side = view.project(Point3::new(18.0, 15.0, 0.0)).unwrap().x;
    let open_end = view.project(Point3::new(29.0, 15.0, 0.0)).unwrap().x;
    let open_start = view.project(Point3::new(22.0, 15.0, 0.0)).unwrap().x;

    let covered_row = |rendered: &Rendered| {
        let half = box_side - under_face.x;
        red_run_count(rendered, row(under_face.y, under_face.x, half))
    };
    let open_row = |rendered: &Rendered| {
        let middle = (open_start + open_end) / 2.0;
        red_run_count(
            rendered,
            row(in_the_open.y, middle, (open_end - open_start) / 2.0),
        )
    };

    let dashed = render(&device, &queue, &view, &scene(true), under_face);
    let plain = render(&device, &queue, &view, &scene(false), under_face);

    assert!(covered_row(&dashed) >= 3, "{}", covered_row(&dashed));
    assert_eq!(covered_row(&plain), 0);
    assert_eq!(open_row(&dashed), 1);
    assert_eq!(open_row(&plain), 1);
    assert!(!dashed.pick.hits.is_empty());
    assert!(
        dashed
            .pick
            .hits
            .iter()
            .all(|hit| hit.id == PickId::from_index(1).unwrap())
    );
}

#[test]
fn flat_faces_upload_no_silhouette_and_curved_ones_upload_theirs() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(200.0, f64::from(SIZE), f64::from(SIZE));
    let flat = Arc::new(box_mesh(20.0));
    let curved = Arc::new(cylinder(15.0, 60.0, 48));
    let mut renderer = viewport_renderer(&device, 4);

    let mut silhouettes_of = |mesh: &Arc<ShadedMesh>| {
        let scene = silhouetted(mesh, true);

        render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&view, &scene, DVec2::ZERO),
        );
        renderer.silhouette_triangles()
    };

    assert_eq!(silhouettes_of(&flat), 0);
    assert_eq!(silhouettes_of(&curved), 96);
}

fn reflective_scene(reflection: Reflection, pick: PickId) -> Scene {
    Scene {
        reflective_meshes: vec![MeshInstance {
            mesh: Arc::new(bumped_square(40.0, 32)),
            faces: vec![FaceStyle {
                color: Color::from_rgb8(200, 200, 200),
                pick: Some(pick),
                finish: None,
            }]
            .into(),
            placement: None,
        }],
        reflection,
        ..Scene::default()
    }
}

#[test]
fn zebra_stripes_alternate_across_a_curved_face_and_chrome_reflects_sky_and_ground() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(200.0, f64::from(SIZE), f64::from(SIZE));
    let pick = PickId::from_index(0).unwrap();
    let middle = view.project(Point3::ZERO).unwrap();
    let edge = view.project(Point3::new(38.0, 0.0, 0.0)).unwrap();
    let brightness = |pixel: [u8; 4]| {
        pixel[..3]
            .iter()
            .map(|channel| u32::from(*channel))
            .sum::<u32>()
    };
    let zebra = Reflection::Zebra {
        along: Vector3::X,
        stripes: 12,
    };

    let striped = render(
        &device,
        &queue,
        &view,
        &reflective_scene(zebra, pick),
        middle,
    );
    let chrome = render(
        &device,
        &queue,
        &view,
        &reflective_scene(Reflection::Chrome, pick),
        middle,
    );
    let across: Vec<u32> = column(middle.x, middle.y, 50.0)
        .map(|at| brightness(pixel(&striped, at)))
        .collect();

    assert!(across.iter().any(|value| *value < 120));
    assert!(across.iter().any(|value| *value > 500));
    assert!(brightness(pixel(&chrome, middle)) > 600);
    assert!(brightness(pixel(&chrome, edge)) < 400);
    assert_eq!(striped.pick.hits[0].id, pick);
    assert_eq!(chrome.pick.hits[0].id, pick);
}

#[test]
fn a_line_without_alpha_draws_nothing_but_is_still_picked() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let hidden = PickId::from_index(0).unwrap();
    let scene = Scene::from(Batch {
        lines: vec![Line {
            start: Point3::new(-20.0, 0.0, 0.0),
            end: Point3::new(20.0, 0.0, 0.0),
            color: Color::from_rgba8(255, 255, 255, 0),
            width: 4.0,
            layer: Layer::Model,
            pick: Some(hidden),
            stroke: Stroke::Solid,
        }],
        ..Batch::default()
    });
    let middle = view.project(Point3::ZERO).unwrap();

    let rendered = render(&device, &queue, &view, &scene, middle);

    assert!(is_background(pixel(&rendered, middle)));
    assert_eq!(rendered.pick.hits[0].id, hidden);
}

#[test]
fn invisible_lines_and_markers_stay_out_of_the_colour_pass_but_are_still_picked() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let picks = [0, 1, 2, 3].map(|index| PickId::from_index(index).unwrap());
    let line = |y: f64, alpha: u8, pick: PickId| Line {
        start: Point3::new(-20.0, y, 0.0),
        end: Point3::new(20.0, y, 0.0),
        color: Color::from_rgba8(255, 255, 255, alpha),
        width: 4.0,
        layer: Layer::Model,
        pick: Some(pick),
        stroke: Stroke::Solid,
    };
    let marker = |x: f64, alpha: u8, pick: PickId| Marker {
        position: Point3::new(x, 0.0, 0.0),
        color: Color::from_rgba8(255, 255, 255, alpha),
        diameter: 9.0,
        layer: Layer::Model,
        pick: Some(pick),
    };

    let scene = Scene::from(Batch {
        lines: vec![line(10.0, 0, picks[0]), line(-10.0, 255, picks[1])],
        markers: vec![marker(10.0, 0, picks[2]), marker(-10.0, 255, picks[3])],
        ..Batch::default()
    });
    let at = |x: f64, y: f64| view.project(Point3::new(x, y, 0.0)).unwrap();
    let mut renderer = viewport_renderer(&device, 4);

    let on_hidden_line = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&view, &scene, at(0.0, 10.0)),
    );
    let on_hidden_marker = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&view, &scene, at(10.0, 0.0)),
    );

    assert_eq!(renderer.instances(), [(1, 2), (1, 2)]);
    assert_eq!(on_hidden_line.pick.hits[0].id, picks[0]);
    assert_eq!(on_hidden_marker.pick.hits[0].id, picks[2]);
    assert!(is_background(pixel(&on_hidden_line, at(0.0, 10.0))));
    assert!(is_background(pixel(&on_hidden_line, at(10.0, 0.0))));
    assert!(!is_background(pixel(&on_hidden_line, at(0.0, -10.0))));
    assert!(!is_background(pixel(&on_hidden_line, at(-10.0, 0.0))));
}

#[test]
fn the_grid_draws_its_major_lines_and_is_never_picked() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let scene = Scene {
        grid: Some(Grid {
            plane: Plane::XY,
            color: Color::from_rgb8(255, 255, 255),
        }),
        ..Scene::default()
    };
    let on_major = view.project(Point3::new(10.0, 5.0, 0.0)).unwrap();
    let mid_cell = view.project(Point3::new(5.0, 5.0, 0.0)).unwrap();

    let rendered = render(&device, &queue, &view, &scene, on_major);
    let brightest = (-1..=1)
        .map(|dx| pixel(&rendered, on_major + DVec2::new(f64::from(dx), 0.0))[1])
        .max()
        .unwrap();

    assert!(brightest > 100, "the major grid line was {brightest}");
    assert!(is_background(pixel(&rendered, mid_cell)));
    assert!(rendered.pick.hits.is_empty(), "{:?}", rendered.pick.hits);
}

fn quad_mesh(z: f64, half: f64) -> ShadedMesh {
    let corner = |x: f64, y: f64| MeshPoint {
        position: Point3::new(x * half, y * half, z),
        normal: Vector3::Z,
    };
    ShadedMesh::new([MeshFace {
        points: vec![
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    }])
}

#[test]
fn a_face_on_the_grid_plane_hides_the_grid_and_a_reference_fill_without_speckles() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let face = Color::from_rgb8(40, 200, 40);
    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(quad_mesh(0.0, 40.0)),
            faces: vec![FaceStyle {
                color: face,
                pick: PickId::from_index(5),
                finish: None,
            }]
            .into(),
            placement: None,
        }],
        batches: vec![Arc::new(Batch {
            fills: vec![Fill::convex(
                &[
                    Point3::new(-60.0, -60.0, 0.0),
                    Point3::new(60.0, -60.0, 0.0),
                    Point3::new(60.0, 60.0, 0.0),
                    Point3::new(-60.0, 60.0, 0.0),
                ],
                Color::from_rgba8(0, 0, 255, 200),
                Layer::Reference,
                PickId::from_index(6),
            )],
            ..Batch::default()
        })],
        grid: Some(Grid {
            plane: Plane::XY,
            color: Color::from_rgb8(255, 0, 255),
        }),
        ..Scene::default()
    };
    let viewpoint =
        Viewpoint::looking_from(Vector3::new(1.0, -1.3, 0.7), Point3::ZERO, 140.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let centre = view.project(Point3::ZERO).unwrap();

    let rendered = render(&device, &queue, &view, &scene, centre);

    let mut tainted = Vec::new();

    for step_x in -30..=30 {
        for step_y in -30..=30 {
            let at = Point3::new(f64::from(step_x), f64::from(step_y), 0.0);
            let Some(on_screen) = view.project(at) else {
                continue;
            };
            let [red, green, blue, _] = pixel(&rendered, on_screen.round());

            if blue > green || red > green {
                tainted.push((at, [red, green, blue]));
            }
        }
    }

    assert!(
        tainted.is_empty(),
        "{} tainted, first {:?}",
        tainted.len(),
        tainted.first()
    );
    assert_eq!(
        rendered.pick.hits.first().map(|hit| hit.id),
        PickId::from_index(5)
    );
}

#[test]
fn an_edge_beyond_a_face_seen_at_a_grazing_angle_is_not_eaten_by_it() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let styles: Vec<FaceStyle> = (0..6)
        .map(|index| FaceStyle {
            color: Color::from_rgb8(40, 200, 40),
            pick: PickId::from_index(10 + index),
            finish: None,
        })
        .collect();
    let far_edge = Line {
        start: Point3::new(-20.0, -20.0, 20.0),
        end: Point3::new(-20.0, 20.0, 20.0),
        color: LINE_COLOR,
        width: 1.5,
        layer: Layer::Model,
        pick: PickId::from_index(1),
        stroke: Stroke::Solid,
    };

    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(20.0)),
            faces: styles.into(),
            placement: None,
        }],
        batches: vec![Arc::new(Batch {
            lines: vec![far_edge],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let viewpoint = Viewpoint::looking_from(
        Vector3::new(1.0, 0.0, 0.015),
        Point3::new(0.0, 0.0, 20.0),
        150.0,
    )
    .unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));

    let rendered = render(&device, &queue, &view, &scene, DVec2::ZERO);

    let reddest = |at: DVec2| {
        (-2..=2)
            .map(|dy| pixel(&rendered, at + DVec2::new(0.0, f64::from(dy))))
            .filter(|[red, green, _, _]| *red > 150 && *green < 120)
            .count()
    };
    let missing: Vec<f64> = (-15..=15)
        .map(f64::from)
        .filter(|y| {
            let at = view.project(Point3::new(-20.0, *y, 20.0)).unwrap().round();
            reddest(at) == 0
        })
        .collect();

    assert!(
        missing.is_empty(),
        "the far edge is hidden at y {missing:?}"
    );
}

#[test]
fn lines_crossing_the_near_plane_are_cut_there_and_lines_behind_the_eye_vanish() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let crossing = PickId::from_index(0).unwrap();
    let line = |start: Point3, end: Point3, index: usize| Line {
        start,
        end,
        color: LINE_COLOR,
        width: 3.0,
        layer: Layer::Model,
        pick: PickId::from_index(index),
        stroke: Stroke::Solid,
    };
    let scene = Scene {
        batches: vec![Arc::new(Batch {
            lines: vec![
                line(
                    Point3::new(-10.0, 0.0, 0.0),
                    Point3::new(-10.0, 0.0, 150.0),
                    0,
                ),
                line(
                    Point3::new(10.0, 0.0, 120.0),
                    Point3::new(10.0, 5.0, 180.0),
                    1,
                ),
            ],
            markers: vec![Marker {
                position: Point3::new(0.0, 0.0, 150.0),
                color: Color::from_rgb8(255, 255, 255),
                diameter: 9.0,
                layer: Layer::Model,
                pick: PickId::from_index(2),
            }],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let near_the_eye = Point3::new(-10.0, 0.0, 50.0);

    let visible = view.project(near_the_eye).unwrap();
    let start = view.project(Point3::new(-10.0, 0.0, 0.0)).unwrap();

    let rendered = render(&device, &queue, &view, &scene, visible);
    let behind = render(
        &device,
        &queue,
        &view,
        &scene,
        DVec2::new(f64::from(SIZE) * 0.5, f64::from(SIZE) * 0.5),
    );

    let [red, green, _, _] = pixel(&rendered, visible);

    assert!(
        red > 200 && green < 80,
        "the line in front of the eye was hidden"
    );

    let [red, green, _, _] = pixel(&rendered, start - DVec2::new(2.0, 0.0));

    assert!(red > 200 && green < 80, "the line's visible end was hidden");

    for column in (start.x.ceil() as u32 + 3)..SIZE {
        assert!(
            is_background(pixel(&rendered, DVec2::new(f64::from(column), start.y))),
            "column {column} beyond the line's visible end was drawn on"
        );
    }

    let hit = rendered.pick.hits[0];

    assert_eq!(hit.id, crossing);
    assert!(hit.position.distance(near_the_eye) < 1.0, "{hit:?}");
    assert!(behind.pick.hits.is_empty(), "{:?}", behind.pick.hits);
}

#[test]
fn faces_that_cannot_be_picked_hide_faces_and_reference_fills_as_pickable_ones_do() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let unpickable = MeshInstance {
        mesh: Arc::new(box_mesh(20.0)),
        faces: vec![
            FaceStyle {
                color: Color::from_rgb8(90, 90, 90),
                pick: None,
                finish: None,
            };
            6
        ]
        .into(),
        placement: None,
    };
    let behind = MeshInstance {
        mesh: Arc::new(box_mesh(10.0)),
        faces: (0..6)
            .map(|index| FaceStyle {
                color: Color::from_rgb8(40, 200, 40),
                pick: PickId::from_index(10 + index),
                finish: None,
            })
            .collect(),
        placement: None,
    };

    let scene = Scene {
        meshes: vec![unpickable, behind],
        batches: vec![Arc::new(Batch {
            fills: vec![square_fill(60.0, 80.0, Layer::Reference, 1)],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let view = looking_down(200.0, f64::from(SIZE), f64::from(SIZE));

    let first_hit = |at: Point3| {
        render(&device, &queue, &view, &scene, view.project(at).unwrap())
            .pick
            .hits
            .first()
            .map(|hit| hit.id)
    };

    assert_eq!(first_hit(Point3::new(0.0, 0.0, 20.0)), None);
    assert_eq!(
        first_hit(Point3::new(30.0, 30.0, 60.0)),
        PickId::from_index(1)
    );
}

#[test]
fn a_failed_readback_replaces_the_pick_buffer_and_the_next_pick_is_read() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let on_line = view.project(Point3::new(5.0, 0.0, 0.0)).unwrap();
    let scene = scene();
    let mut renderer = viewport_renderer(&device, 4);
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen target"),
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());

    let frame = full_frame(&view, &scene, on_line);
    let pick = |renderer: &mut ViewportRenderer, lose_readback: bool| {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

        renderer.draw(
            &device,
            &queue,
            &mut encoder,
            &SurfaceTarget {
                view: &target_view,
                width: SIZE,
                height: SIZE,
            },
            Some(&frame),
        );

        queue.submit([encoder.finish()]);

        renderer.picking().after_submit(&device, &no_wake());

        if lose_readback {
            renderer.picking().destroy_readback();
        }

        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        answered_pick(renderer.picking(), &device)
    };

    let failed = pick(&mut renderer, true);
    let read = pick(&mut renderer, false);

    assert_eq!(failed, crate::PickPoll::Failed);
    assert!(
        matches!(&read, crate::PickPoll::Ready(pick) if pick.hits.first().map(|hit| hit.id) == PickId::from_index(0)),
        "{read:?}"
    );
}

fn strip_mesh(quads: u32, length: f64) -> ShadedMesh {
    let step = length / f64::from(quads);
    let faces = (0..quads).map(|quad| {
        let x = -length * 0.5 + f64::from(quad) * step;
        let corner = |dx: f64, y: f64| MeshPoint {
            position: Point3::new(x + dx, y, 0.0),
            normal: Vector3::Z,
        };
        MeshFace {
            points: vec![
                corner(0.0, -5.0),
                corner(step, -5.0),
                corner(step, 5.0),
                corner(0.0, 5.0),
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        }
    });
    ShadedMesh::new(faces)
}

#[test]
fn a_scene_larger_than_a_buffer_draws_what_fits_and_splits_its_meshes() {
    const BUFFER_LIMIT: u64 = 256 * 1024;

    let Some((device, queue)) = gpu_with(wgpu::Limits {
        max_buffer_size: BUFFER_LIMIT,
        max_texture_dimension_2d: 256,
        ..wgpu::Limits::default()
    }) else {
        return;
    };
    let quads = 3000;
    let mesh = Arc::new(strip_mesh(quads, 160.0));
    let styles = (0..quads as usize)
        .map(|index| FaceStyle {
            color: Color::from_rgb8(40, 200, 40),
            pick: PickId::from_index(100 + index),
            finish: None,
        })
        .collect();
    let many = 2 * BUFFER_LIMIT as usize / 52;
    let lines = (0..many)
        .map(|index| Line {
            start: Point3::new(-40.0, 20.0 + index as f64 * 1e-3, 1.0),
            end: Point3::new(40.0, 20.0 + index as f64 * 1e-3, 1.0),
            color: LINE_COLOR,
            width: 3.0,
            layer: Layer::Model,
            pick: PickId::from_index(index),
            stroke: Stroke::Solid,
        })
        .collect();
    let fills = (0..many / 6)
        .map(|index| {
            square_fill(
                2.0 + index as f64 * 1e-3,
                5.0,
                Layer::Model,
                1_000_000 + index,
            )
        })
        .collect();

    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::clone(&mesh),
            faces: styles,
            placement: None,
        }],
        batches: vec![Arc::new(Batch {
            lines,
            fills,
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let view = looking_down(400.0, f64::from(SIZE), f64::from(SIZE));
    let near_end = Point3::new(-75.0, 0.0, 0.0);
    let far_end = Point3::new(75.0, 0.0, 0.0);
    let on_lines = Point3::new(-30.0, 20.0, 1.0);

    let at_near_end = render(
        &device,
        &queue,
        &view,
        &scene,
        view.project(near_end).unwrap(),
    );
    let at_far_end = render(
        &device,
        &queue,
        &view,
        &scene,
        view.project(far_end).unwrap(),
    );
    let on_the_lines = render(
        &device,
        &queue,
        &view,
        &scene,
        view.project(on_lines).unwrap(),
    );

    for (rendered, at) in [(&at_near_end, near_end), (&at_far_end, far_end)] {
        let [red, green, blue, _] = pixel(rendered, view.project(at).unwrap());

        assert!(
            green > 60 && green > red * 2 && green > blue * 2,
            "the strip at {at} was {red} {green} {blue}"
        );
        assert!(
            rendered.pick.hits[0].id.index() >= 100,
            "{:?}",
            rendered.pick.hits
        );
    }

    let [red, green, _, _] = pixel(&on_the_lines, view.project(on_lines).unwrap());

    assert!(red > 200 && green < 80, "the lines were {red} {green}");
    assert!(on_the_lines.pick.hits[0].id.index() < many);
}

#[test]
fn an_orthographic_view_draws_and_picks_faces_behind_its_eye_with_edges_over_them() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let styles: Vec<FaceStyle> = (0..6)
        .map(|index| FaceStyle {
            color: Color::from_rgb8(40, 200, 40),
            pick: PickId::from_index(10 + index),
            finish: None,
        })
        .collect();
    let line = |start: Point3, end: Point3, index: usize| Line {
        start,
        end,
        color: LINE_COLOR,
        width: 3.0,
        layer: Layer::Model,
        pick: PickId::from_index(index),
        stroke: Stroke::Solid,
    };

    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(20.0)),
            faces: styles.into(),
            placement: None,
        }],
        batches: vec![Arc::new(Batch {
            lines: vec![
                line(
                    Point3::new(-50.0, 0.0, 20.0),
                    Point3::new(50.0, 0.0, 20.0),
                    0,
                ),
                line(
                    Point3::new(0.0, -50.0, -20.0),
                    Point3::new(0.0, 50.0, -20.0),
                    1,
                ),
            ],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let viewpoint =
        Viewpoint::looking_from(Vector3::Z, Point3::new(0.0, 0.0, -100.0), 112.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE))
        .with_projection(Projection::Orthographic);
    let top = Point3::new(0.0, 10.0, 20.0);

    let on_top = view.project(top).unwrap();
    let edge_on_top = view.project(Point3::new(10.0, 0.0, 20.0)).unwrap();
    let edge_beside = view.project(Point3::new(26.0, 0.0, 20.0)).unwrap();
    let under_the_box = view.project(Point3::new(0.0, 10.0, -20.0)).unwrap();
    let beside_the_box = view.project(Point3::new(0.0, 26.0, -20.0)).unwrap();
    let greenish =
        |[red, green, blue, _]: [u8; 4]| green > 60 && green > 2 * red && green > 2 * blue;
    let reddish = |[red, green, _, _]: [u8; 4]| red > 200 && green < 80;

    let rendered = render(&device, &queue, &view, &scene, on_top);

    let nearest = rendered.pick.hits[0];

    assert!(view.view_depth(top) < 0.0);
    assert_eq!(nearest.id, PickId::from_index(14).unwrap());
    assert!(
        nearest.position.distance(top) < 0.5,
        "{:?}",
        nearest.position
    );
    assert!(greenish(pixel(&rendered, on_top)));
    assert!(reddish(pixel(&rendered, edge_on_top)));
    assert!(reddish(pixel(&rendered, edge_beside)));
    assert!(greenish(pixel(&rendered, under_the_box)));
    assert!(reddish(pixel(&rendered, beside_the_box)));
    assert!(on_top.distance(under_the_box) < 1e-9);
}

fn polyline(points: &[Point3], alpha: u8, dashed: bool) -> Vec<Line> {
    let mut along = 0.0_f32;
    points
        .windows(2)
        .filter_map(|pair| {
            let (start, end) = (*pair.first()?, *pair.get(1)?);
            let stroke = if dashed {
                Stroke::Dashed { along }
            } else {
                Stroke::Solid
            };

            along += start.distance(end) as f32;
            Some(Line {
                start,
                end,
                color: Color::from_rgba8(250, 20, 20, alpha),
                width: 8.0,
                layer: Layer::Model,
                pick: None,
                stroke,
            })
        })
        .collect()
}

fn drawn_lines(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    view: &View,
    lines: Vec<Line>,
    sample_count: u32,
) -> Rendered {
    let scene = Scene::from(Batch {
        lines,
        ..Batch::default()
    });
    let mut renderer = viewport_renderer(device, sample_count);
    render_with(
        &mut renderer,
        device,
        queue,
        &full_frame(view, &scene, DVec2::ZERO),
    )
}

#[test]
fn polylines_join_round_where_their_segments_meet_and_translucent_ones_blend_once_there() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let pixel_size = view.units_per_pixel_at(100.0);
    let offset = |x: f64, y: f64| Vector3::new(x, y, 0.0) * pixel_size;
    let corner = Point3::ZERO;
    let far_end = Point3::new(0.0, 20.0, 0.0);

    let turn = [Point3::new(-20.0, 0.0, 0.0), corner, far_end];
    let hairpin = [
        Point3::new(-20.0, 0.0, 0.0),
        corner,
        Point3::new(-20.0, 3.0, 0.0),
    ];
    let triangle = [
        Point3::new(-15.0, -10.0, 0.0),
        Point3::new(15.0, -10.0, 0.0),
        Point3::new(0.0, 15.0, 0.0),
        Point3::new(-15.0, -10.0, 0.0),
    ];
    let red_at =
        |rendered: &Rendered, point: Point3| pixel(rendered, view.project(point).unwrap().floor());

    for sample_count in [1, 4] {
        let draw = |points: &[Point3], alpha: u8| {
            drawn_lines(
                &device,
                &queue,
                &view,
                polyline(points, alpha, false),
                sample_count,
            )
        };
        let opaque = draw(&turn, 255);
        let translucent = draw(&turn, 160);
        let folded = draw(&hairpin, 160);
        let closed = draw(&triangle, 160);
        let once = red_at(&translucent, Point3::new(-10.0, 0.0, 0.0));

        assert!(red_at(&opaque, corner + offset(2.5, -2.5))[0] > 200);
        assert!(red_at(&opaque, far_end + offset(0.0, 2.5))[0] > 200);
        assert!(once[0] > 120 && once[0] < 230, "{once:?}");

        for inside in [
            corner,
            corner + offset(-1.5, 1.5),
            corner + offset(1.5, -1.5),
            corner + offset(1.0, -2.0),
        ] {
            assert_eq!(red_at(&translucent, inside), once, "at {inside}");
        }

        assert!(red_at(&translucent, corner + offset(3.5, -3.5))[0] < once[0]);
        assert!(red_at(&translucent, far_end + offset(0.0, 2.5))[0] < 100);

        for inside in [
            corner,
            corner + offset(-3.0, 0.5),
            corner + offset(-30.0, 1.0),
        ] {
            assert_eq!(red_at(&folded, inside), once, "at {inside} of the fold");
        }

        for inside in triangle {
            assert_eq!(red_at(&closed, inside), once, "at {inside} of the triangle");
        }
    }
}

#[test]
fn a_translucent_dashed_line_cut_into_collinear_pieces_draws_as_the_whole_line() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let pieces: Vec<Point3> = (0..=8)
        .map(|index| Point3::new(-40.0 + 10.0 * f64::from(index), 5.0, 0.0))
        .collect();
    let ends = [pieces[0], pieces[8]];

    for sample_count in [1, 4] {
        let whole = drawn_lines(
            &device,
            &queue,
            &view,
            polyline(&ends, 160, true),
            sample_count,
        );
        let cut = drawn_lines(
            &device,
            &queue,
            &view,
            polyline(&pieces, 160, true),
            sample_count,
        );

        assert!(differing_pixels(&whole, &cut) <= 4);
        assert!(red_run_count(&whole, row(view.project(ends[0]).unwrap().y, 100.0, 90.0)) > 10);
    }
}

fn diagonal_line(layer: Layer) -> Line {
    Line {
        start: Point3::new(-50.0, -37.5, 0.0),
        end: Point3::new(50.0, 37.5, 0.0),
        color: LINE_COLOR,
        width: 3.0,
        layer,
        pick: PickId::from_index(0),
        stroke: Stroke::Solid,
    }
}

fn partly_covered_pixels(rendered: &Rendered) -> usize {
    (0..SIZE)
        .flat_map(|y| (0..SIZE).map(move |x| DVec2::new(f64::from(x), f64::from(y))))
        .filter(|at| (70..=200).contains(&pixel(rendered, *at)[0]))
        .count()
}

#[test]
fn every_offered_anti_aliasing_level_smooths_edges_and_keeps_front_geometry_and_picks_exact() {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let Some(opened) = opened_device(&instance) else {
        return;
    };
    let (device, queue) = (&opened.device, &opened.queue);

    let offered = gpu::offered_msaa(
        &opened.adapter,
        device,
        FORMAT,
        crate::viewport::DEPTH_FORMAT,
    );
    let mut renderer = viewport_renderer(device, 1);
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let bare = Scene {
        batches: vec![Arc::new(Batch {
            lines: vec![diagonal_line(Layer::Model)],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let through_a_box = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(20.0)),
            faces: vec![
                FaceStyle {
                    color: Color::from_rgb8(90, 90, 90),
                    pick: None,
                    finish: None,
                };
                6
            ]
            .into(),
            placement: None,
        }],
        batches: vec![Arc::new(Batch {
            lines: vec![diagonal_line(Layer::Front)],
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let inside = view.project(Point3::new(4.0, 3.0, 0.0)).unwrap();

    assert!(offered.contains(&Msaa::Off));
    assert!(offered.contains(&Msaa::X4), "{offered:?}");

    for &level in &offered {
        renderer.set_sample_count(device, level.samples());

        let edges = render_with(
            &mut renderer,
            device,
            queue,
            &full_frame(&view, &bare, inside),
        );
        let front = render_with(
            &mut renderer,
            device,
            queue,
            &full_frame(&view, &through_a_box, inside),
        );

        assert_eq!(renderer.sample_count(), level.samples());

        let softened = partly_covered_pixels(&edges);

        assert!(softened > 40, "{level:?} softened only {softened} pixels");

        let [red, green, blue, _] = pixel(&front, inside);

        assert!(
            red > 230 && green < 40 && blue < 40,
            "{level:?}: the front line inside the box was {red} {green} {blue}"
        );
        assert_eq!(front.pick.hits[0].id, PickId::from_index(0).unwrap());
        assert_eq!(front.pick.hits[0].offset_points, 0.0);
        assert!(
            front.pick.hits[0]
                .position
                .distance(Point3::new(4.0, 3.0, 0.0))
                < 0.5
        );
    }

    let built = renderer.work().pipeline_builds;

    for level in offered.iter().rev() {
        renderer.set_sample_count(device, level.samples());

        let again = render_with(
            &mut renderer,
            device,
            queue,
            &full_frame(&view, &through_a_box, inside),
        );

        assert_eq!(again.pick.hits[0].id, PickId::from_index(0).unwrap());
    }

    assert_eq!(built, offered.len() - 1);
    assert_eq!(renderer.work().pipeline_builds, built);
}

#[test]
fn enhanced_shading_sets_faces_apart_keeps_their_tint_and_keeps_dimmed_bodies_darker() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let mut renderer = viewport_renderer(&device, 4);
    let mesh = Arc::new(box_mesh(20.0));
    let painted = |color: Color| Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::clone(&mesh),
            faces: (0..6)
                .map(|index| FaceStyle {
                    color,
                    pick: PickId::from_index(10 + index),
                    finish: None,
                })
                .collect(),
            placement: None,
        }],
        ..Scene::default()
    };
    let green = painted(Color::from_rgb8(40, 200, 40));
    let body = painted(Color::from_rgb8(150, 162, 180));
    let dimmed = painted(Color::from_rgb8(92, 96, 104));
    let viewpoint =
        Viewpoint::looking_from(Vector3::new(0.8, -1.0, 0.9), Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let faces = [
        Point3::new(0.0, 0.0, 20.0),
        Point3::new(0.0, -20.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
    ]
    .map(|point| view.project(point).unwrap());

    let mut shade = |shading: Shading, scene: &Scene| {
        renderer.set_shading(shading);

        let rendered = render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&view, scene, faces[0]),
        );
        (faces.map(|at| pixel(&rendered, at)), rendered.pick)
    };
    let brightness =
        |[red, green, blue, _]: [u8; 4]| u32::from(red) + u32::from(green) + u32::from(blue);

    let (standard, _) = shade(Shading::Standard, &green);
    let (enhanced, pick) = shade(Shading::Enhanced, &green);
    let (lit_body, _) = shade(Shading::Enhanced, &body);
    let (lit_dimmed, _) = shade(Shading::Enhanced, &dimmed);

    for [red, green, blue, _] in enhanced {
        assert!(
            green > 60 && green > 2 * red && green > 2 * blue,
            "{red} {green} {blue}"
        );
    }

    assert!(
        standard
            .iter()
            .zip(&enhanced)
            .any(|(a, b)| a[1].abs_diff(b[1]) > 6),
        "{standard:?} {enhanced:?}"
    );

    let greens = enhanced.map(|[_, green, _, _]| green);

    assert!(greens[0].abs_diff(greens[1]) > 5, "{greens:?}");
    assert!(greens[1].abs_diff(greens[2]) > 5, "{greens:?}");
    assert!(greens[0].abs_diff(greens[2]) > 5, "{greens:?}");

    for (body, dimmed) in lit_body.into_iter().zip(lit_dimmed) {
        assert!(
            brightness(dimmed) + 60 < brightness(body),
            "{body:?} {dimmed:?}"
        );
    }

    assert_eq!(pick.hits[0].id, PickId::from_index(14).unwrap());
}

fn export_image(
    renderer: &ViewportRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    request: &ImageRequest<'_>,
    tile_side: u32,
) -> Image {
    image::drawn_inline(
        ImageGpu {
            device: device.clone(),
            queue: queue.clone(),
            loss: DeviceLoss::default(),
        },
        || renderer.image_sibling(device),
        request,
        tile_side,
    )
    .unwrap()
    .into_image()
    .unwrap()
}

fn image_pixel(image: &Image, at: DVec2) -> [u8; 4] {
    let offset = (at.y as usize * image.width as usize + at.x as usize) * 4;
    image.pixels[offset..offset + 4].try_into().unwrap()
}

#[test]
fn an_exported_image_is_drawn_in_tiles_at_its_own_size_with_the_chosen_background() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let size = SurfaceSize {
        width: 300,
        height: 180,
    };
    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(20.0)),
            faces: vec![
                FaceStyle {
                    color: Color::from_rgb8(40, 200, 40),
                    pick: None,
                    finish: None,
                };
                6
            ]
            .into(),
            placement: None,
        }],
        ..Scene::default()
    };
    let view = looking_down(150.0, f64::from(size.width), f64::from(size.height));
    let on_top = view.project(Point3::new(0.0, 0.0, 20.0)).unwrap();
    let corner = DVec2::new(2.0, 2.0);

    let request = |background| ImageRequest {
        size,
        view: &view,
        scene: &scene,
        pixels_per_point: 1.0,
        background,
    };
    let renderer = viewport_renderer(&device, 4);
    let bgra = ViewportRenderer::new(&device, wgpu::TextureFormat::Bgra8Unorm, 1);

    let whole = export_image(
        &renderer,
        &device,
        &queue,
        &request(Background::Viewport),
        512,
    );
    let tiled = export_image(
        &renderer,
        &device,
        &queue,
        &request(Background::Viewport),
        64,
    );
    let transparent = export_image(
        &renderer,
        &device,
        &queue,
        &request(Background::Transparent),
        64,
    );
    let swapped = export_image(&bgra, &device, &queue, &request(Background::Viewport), 128);

    let differing = whole
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(tiled.pixels.as_chunks::<4>().0)
        .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 2))
        .count();
    let top = image_pixel(&transparent, on_top);

    assert_eq!((whole.width, whole.height), (300, 180));
    assert_eq!(whole.pixels.len(), 300 * 180 * 4);

    let [red, green, blue, alpha] = image_pixel(&whole, on_top);

    assert!(
        green > 60 && green > red * 2 && green > blue * 2 && alpha == 255,
        "the top of the box was {red} {green} {blue} {alpha}"
    );
    assert!(is_background(image_pixel(&whole, corner)));
    assert_eq!(image_pixel(&whole, corner)[3], 255);
    assert!(differing < 300 * 180 / 100, "{differing} pixels differ");
    assert_eq!(image_pixel(&transparent, corner), [0, 0, 0, 0]);
    assert_eq!(top[3], 255);
    assert!(
        top.iter()
            .zip(image_pixel(&whole, on_top))
            .all(|(a, b)| a.abs_diff(b) <= 1)
    );

    let [red, green, blue, _] = image_pixel(&swapped, on_top);

    assert!(
        green > red * 2 && green > blue * 2,
        "a BGRA target gave {red} {green} {blue}"
    );
    assert!(is_background(image_pixel(&swapped, corner)));
}

fn green_box_scene() -> Scene {
    Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(20.0)),
            faces: vec![
                FaceStyle {
                    color: Color::from_rgb8(40, 200, 40),
                    pick: None,
                    finish: None,
                };
                6
            ]
            .into(),
            placement: None,
        }],
        ..Scene::default()
    }
}

fn image_gpu(device: &wgpu::Device, queue: &wgpu::Queue) -> ImageGpu {
    ImageGpu {
        device: device.clone(),
        queue: queue.clone(),
        loss: DeviceLoss::default(),
    }
}

#[test]
fn an_exported_image_streams_in_bands_through_a_few_reused_readback_buffers() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let size = SurfaceSize {
        width: 300,
        height: 180,
    };
    let scene = green_box_scene();
    let view = looking_down(150.0, f64::from(size.width), f64::from(size.height));

    let request = ImageRequest {
        size,
        view: &view,
        scene: &scene,
        pixels_per_point: 1.0,
        background: Background::Viewport,
    };
    let renderer = viewport_renderer(&device, 4);

    let mut bands = image::drawn_inline(
        image_gpu(&device, &queue),
        || renderer.image_sibling(&device),
        &request,
        64,
    )
    .unwrap();
    let mut streamed = Vec::new();
    let mut rows = Vec::new();

    while let Some(band) = bands.next_band() {
        let band = band.unwrap();

        rows.push(band.len() / (300 * 4));
        streamed.extend_from_slice(band);
    }

    let made = bands.buffers_made();
    let collected = export_image(&renderer, &device, &queue, &request, 64);

    assert_eq!(rows, [64, 64, 52]);
    assert_eq!(made, Some(image::READBACK_BUFFERS));
    assert_eq!(streamed, collected.pixels);
}

#[test]
fn image_tiles_wake_for_each_returned_buffer_and_stop_once_the_bands_are_dropped() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let size = SurfaceSize {
        width: 128,
        height: 180,
    };
    let scene = green_box_scene();
    let view = looking_down(150.0, f64::from(size.width), f64::from(size.height));

    let request = ImageRequest {
        size,
        view: &view,
        scene: &scene,
        pixels_per_point: 1.0,
        background: Background::Viewport,
    };
    let renderer = viewport_renderer(&device, 1);
    let wakes = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&wakes);

    let (mut tiles, mut bands) = image::start(
        image_gpu(&device, &queue),
        || renderer.image_sibling(&device),
        &request,
        64,
        Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
    )
    .unwrap();

    tiles.advance();

    let drawn_first = tiles.buffers_made();
    let first = bands.next_band().unwrap().unwrap().len();
    let woken_by_the_first_band = wakes.load(Ordering::SeqCst);

    tiles.advance();

    let made = tiles.buffers_made();

    drop(bands);
    tiles.advance();

    assert_eq!(drawn_first, image::READBACK_BUFFERS);
    assert_eq!(first, 128 * 64 * 4);
    assert_eq!(woken_by_the_first_band, 2);
    assert_eq!(made, image::READBACK_BUFFERS);
    assert!(tiles.is_finished());
    assert_eq!(wakes.load(Ordering::SeqCst), 3);
}

#[test]
fn every_adapter_preference_opens_a_device_when_any_adapter_exists() {
    let Some(_) = offscreen_renderer() else {
        return;
    };

    for adapter in crate::AdapterPreference::ALL {
        let opened = crate::OffscreenRenderer::new(crate::GraphicsSettings {
            adapter,
            ..crate::GraphicsSettings::default()
        });

        assert!(opened.is_ok(), "{adapter:?} opened no device");
    }
}

#[test]
fn a_window_less_renderer_draws_an_image_without_a_surface() {
    let Some(mut renderer) = offscreen_renderer() else {
        return;
    };
    let size = SurfaceSize {
        width: 300,
        height: 180,
    };
    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(20.0)),
            faces: vec![
                FaceStyle {
                    color: Color::from_rgb8(40, 200, 40),
                    pick: None,
                    finish: None,
                };
                6
            ]
            .into(),
            placement: None,
        }],
        ..Scene::default()
    };
    let view = looking_down(150.0, f64::from(size.width), f64::from(size.height));
    let on_top = view.project(Point3::new(0.0, 0.0, 20.0)).unwrap();
    let corner = DVec2::new(2.0, 2.0);

    let image = renderer
        .render(&ImageRequest {
            size,
            view: &view,
            scene: &scene,
            pixels_per_point: 1.0,
            background: Background::Viewport,
        })
        .unwrap()
        .into_image()
        .unwrap();
    let again = renderer
        .render(&ImageRequest {
            size,
            view: &view,
            scene: &scene,
            pixels_per_point: 1.0,
            background: Background::Transparent,
        })
        .unwrap()
        .into_image()
        .unwrap();

    assert_eq!((image.width, image.height), (300, 180));

    let [red, green, blue, alpha] = image_pixel(&image, on_top);

    assert!(
        green > 60 && green > red * 2 && green > blue * 2 && alpha == 255,
        "the top of the box was {red} {green} {blue} {alpha}"
    );
    assert!(is_background(image_pixel(&image, corner)));
    assert_eq!(image_pixel(&again, corner), [0, 0, 0, 0]);
}

fn offscreen_renderer() -> Option<crate::OffscreenRenderer> {
    let opened = crate::OffscreenRenderer::new(crate::GraphicsSettings::default());

    if opened.is_err() {
        assert!(
            std::env::var_os(REQUIRE_GPU).is_none(),
            "no graphics adapter is available, and {REQUIRE_GPU} says the offscreen tests must run"
        );

        eprintln!("no graphics adapter available, skipping the offscreen test");
    }
    opened.ok()
}

#[test]
fn a_window_less_renderer_draws_a_scene_s_pictures_behind_bodies_or_in_front_of_them() {
    let Some(mut renderer) = offscreen_renderer() else {
        return;
    };
    let size = SurfaceSize {
        width: 300,
        height: 180,
    };
    let scene_with = |picture: ScenePicture| Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(10.0)),
            faces: vec![
                FaceStyle {
                    color: Color::from_rgb8(40, 200, 40),
                    pick: None,
                    finish: None,
                };
                6
            ]
            .into(),
            placement: None,
        }],
        pictures: vec![picture],
        ..Scene::default()
    };
    let view = looking_down(150.0, f64::from(size.width), f64::from(size.height));
    let on_the_box = view.project(Point3::new(0.0, 0.0, 10.0)).unwrap();
    let beside_the_box = view.project(Point3::new(20.0, -20.0, 0.0)).unwrap();

    let mut drawn = |in_front: bool| {
        renderer
            .render(&ImageRequest {
                size,
                view: &view,
                scene: &scene_with(blue_picture(0.0, in_front, None)),
                pixels_per_point: 1.0,
                background: Background::Viewport,
            })
            .unwrap()
            .into_image()
            .unwrap()
    };

    let behind = drawn(false);
    let over = drawn(true);

    assert!(is_blue(image_pixel(&behind, beside_the_box)));
    assert!(!is_blue(image_pixel(&behind, on_the_box)));
    assert!(is_blue(image_pixel(&over, beside_the_box)));
    assert!(is_blue(image_pixel(&over, on_the_box)));
}

#[test]
fn lines_in_an_exported_image_widen_with_its_pixels_per_point() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let size = SurfaceSize {
        width: 400,
        height: 400,
    };
    let view = looking_down(100.0, f64::from(size.width), f64::from(size.height));
    let scene = line_and_marker();
    let across = view.project(Point3::new(-10.0, 0.0, 0.0)).unwrap();
    let renderer = viewport_renderer(&device, 1);

    let width = |pixels_per_point: f32| {
        let image = export_image(
            &renderer,
            &device,
            &queue,
            &ImageRequest {
                size,
                view: &view,
                scene: &scene,
                pixels_per_point,
                background: Background::Transparent,
            },
            100,
        );
        (0..size.height)
            .filter(|row| {
                image_pixel(&image, DVec2::new(across.x.floor(), f64::from(*row)))[3] > 128
            })
            .count()
    };

    let at_one = width(1.0);
    let at_two = width(2.0);

    assert!((2..=4).contains(&at_one), "{at_one}");
    assert!((5..=7).contains(&at_two), "{at_two}");
}

fn large_scene() -> Scene {
    let lines = (0..330_000)
        .map(|index| {
            let at = Point3::new(f64::from(index % 600), f64::from(index / 600), 0.0);
            Line {
                start: at,
                end: at + Vector3::new(0.8, 0.3, 0.0),
                color: LINE_COLOR,
                width: 2.0,
                layer: Layer::Front,
                pick: PickId::from_index(index as usize / 30),
                stroke: Stroke::Solid,
            }
        })
        .collect();
    let markers = (0..49_000)
        .map(|index| Marker {
            position: Point3::new(f64::from(index % 300) * 2.0, f64::from(index / 300), 0.0),
            color: Color::from_rgb8(255, 255, 255),
            diameter: 7.0,
            layer: Layer::Front,
            pick: PickId::from_index(20_000 + index as usize),
        })
        .collect();
    let fills = (0..30)
        .map(|index| {
            let z = f64::from(index);
            Fill::convex(
                &[
                    Point3::new(0.0, 0.0, z),
                    Point3::new(100.0, 0.0, z),
                    Point3::new(100.0, 100.0, z),
                    Point3::new(0.0, 100.0, z),
                ],
                Color::from_rgba8(100, 100, 200, 30),
                Layer::Reference,
                PickId::from_index(90_000 + index as usize),
            )
        })
        .collect();
    Scene {
        batches: vec![Arc::new(Batch {
            lines,
            markers,
            fills,
            runs: Vec::new(),
            lit_by_pick: false,
        })],
        ..Scene::default()
    }
}

const LARGE_MESHES: u32 = 4;
const LARGE_MESH_SIDE: u32 = 350;
const LARGE_MESH_WIDTH: f64 = 140.0;
const LARGE_MESH_WAVE: f64 = 0.2;

fn large_mesh(left: f64) -> ShadedMesh {
    let step = LARGE_MESH_WIDTH / f64::from(LARGE_MESH_SIDE);
    let at = |column: u32, row: u32| MeshPoint {
        position: Point3::new(left + f64::from(column) * step, f64::from(row) * step, -1.0),
        normal: Vector3::new((f64::from(column) * LARGE_MESH_WAVE).sin(), 0.0, 1.0),
    };
    ShadedMesh::new((0..LARGE_MESH_SIDE).map(|row| {
        MeshFace {
            points: (0..=LARGE_MESH_SIDE)
                .flat_map(|column| [at(column, row), at(column, row + 1)])
                .collect(),
            triangles: (0..LARGE_MESH_SIDE)
                .flat_map(|quad| {
                    let first = quad * 2;
                    [[first, first + 2, first + 3], [first, first + 3, first + 1]]
                })
                .collect(),
        }
    }))
}

fn large_meshes() -> Vec<MeshInstance> {
    (0..LARGE_MESHES)
        .map(|index| MeshInstance {
            mesh: Arc::new(large_mesh(f64::from(index) * (LARGE_MESH_WIDTH + 10.0))),
            faces: (0..LARGE_MESH_SIDE)
                .map(|face| FaceStyle {
                    color: Color::from_rgb8(160, 164, 172),
                    pick: PickId::from_index((100_000 + index * LARGE_MESH_SIDE + face) as usize),
                    finish: None,
                })
                .collect(),
            placement: None,
        })
        .collect()
}

fn silhouettes_of(meshes: &[MeshInstance]) -> Vec<Silhouette> {
    meshes
        .iter()
        .map(|instance| Silhouette {
            mesh: Arc::clone(&instance.mesh),
            color: SILHOUETTE_COLOR,
            width: 1.5,
            dashed: false,
            dashed_where_hidden: false,
            placement: None,
        })
        .collect()
}

fn hovered(scene: &Scene, frame: u32) -> Scene {
    let mut hovered = scene.clone();

    let count = hovered.meshes.len() as u32;

    if let Some(instance) = hovered.meshes.get_mut((frame % count.max(1)) as usize)
        && let Some(face) =
            Arc::make_mut(&mut instance.faces).get_mut((frame % LARGE_MESH_SIDE) as usize)
    {
        face.color = Color::from_rgb8(255, 200, 40);
    }
    hovered
}

const MESHES_SHOWN_EVERY: u32 = 20;
const BENCH_FRAMES: u32 = 100;
const BENCH_WARM_UP: u32 = 30;
const BENCH_SIZE: SurfaceSize = SurfaceSize {
    width: 1600,
    height: 1000,
};
const SMALL_MESHES_ACROSS: u32 = 50;
const SMALL_MESHES: u32 = SMALL_MESHES_ACROSS * 40;

struct BenchFrame<'a> {
    scene: Cow<'a, Scene>,
    viewpoint: Viewpoint,
    pick_at: Option<DVec2>,
}

struct Bench<'a> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    target: wgpu::TextureView,
}

impl<'a> Bench<'a> {
    fn new(device: &'a wgpu::Device, queue: &'a wgpu::Queue) -> Self {
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("timing target"),
            size: wgpu::Extent3d {
                width: BENCH_SIZE.width,
                height: BENCH_SIZE.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Self {
            device,
            queue,
            target: target.create_view(&wgpu::TextureViewDescriptor::default()),
        }
    }

    fn time<'s>(
        &self,
        name: &str,
        upload_bytes: Option<u64>,
        frames: impl Fn(u32) -> BenchFrame<'s>,
    ) {
        if std::env::var("CADITOR_BENCH_CASE").is_ok_and(|only| !name.contains(&only)) {
            return;
        }

        let (device, queue) = (self.device, self.queue);
        let mut renderer = viewport_renderer(device, 4);

        if let Some(bytes) = upload_bytes {
            renderer.set_mesh_upload_bytes(bytes);
        }

        let mut elapsed = Duration::ZERO;
        let mut worst = Duration::ZERO;
        let mut waited = Duration::ZERO;
        let mut uploading_frames = 0;

        for frame in 0..BENCH_FRAMES + BENCH_WARM_UP {
            let shown = frames(frame);
            let view = View::new(
                shown.viewpoint,
                f64::from(BENCH_SIZE.width),
                f64::from(BENCH_SIZE.height),
            );

            let started = Instant::now();
            let mut encoder =
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

            renderer.draw(
                device,
                queue,
                &mut encoder,
                &SurfaceTarget {
                    view: &self.target,
                    width: BENCH_SIZE.width,
                    height: BENCH_SIZE.height,
                },
                Some(&ViewportFrame {
                    rect: ViewportRect {
                        x: 0.0,
                        y: 0.0,
                        width: BENCH_SIZE.width as f32,
                        height: BENCH_SIZE.height as f32,
                    },
                    view: &view,
                    scene: &shown.scene,
                    pick_at: shown.pick_at,
                    pixels_per_point: 1.0,
                }),
            );

            queue.submit([encoder.finish()]);

            renderer.after_submit(device, &no_wake());

            let submitted = Instant::now();

            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();

            let polled = Instant::now();

            if shown.pick_at.is_some() {
                assert!(matches!(
                    answered_pick(renderer.picking(), device),
                    crate::PickPoll::Ready(_)
                ));
            }

            let spent = (submitted - started) + polled.elapsed();

            if frame >= BENCH_WARM_UP {
                elapsed += spent;
                worst = worst.max(spent);
                waited += polled - submitted;
                uploading_frames += u32::from(renderer.is_uploading());
            }
        }

        eprintln!(
            "{name}: {:?} per frame on the UI thread, {worst:?} at worst, {:?} waiting for the GPU, {uploading_frames} frames still uploading",
            elapsed / BENCH_FRAMES,
            waited / BENCH_FRAMES
        );
    }
}

fn turned(viewpoint: Viewpoint, frame: u32) -> Viewpoint {
    Viewpoint::looking_from(
        Vector3::new(f64::from(frame) * 0.001, 0.0, 1.0),
        viewpoint.target,
        viewpoint.distance,
    )
    .unwrap()
}

fn small_meshes() -> Scene {
    let meshes: Vec<MeshInstance> = (0..SMALL_MESHES)
        .map(|index| {
            let at = Vector3::new(
                f64::from(index % SMALL_MESHES_ACROSS) * 12.0,
                f64::from(index / SMALL_MESHES_ACROSS) * 12.0,
                0.0,
            );
            MeshInstance {
                mesh: Arc::new(cylinder(4.0, 10.0, 16)),
                faces: vec![FaceStyle {
                    color: Color::from_rgb8(160, 164, 172),
                    pick: PickId::from_index(index as usize),
                    finish: None,
                }]
                .into(),
                placement: RigidTransform::translation(at),
            }
        })
        .collect();
    let silhouettes = silhouettes_of(&meshes)
        .into_iter()
        .zip(&meshes)
        .map(|(silhouette, instance)| Silhouette {
            placement: instance.placement,
            ..silhouette
        })
        .collect();
    Scene {
        silhouettes,
        meshes,
        ..Scene::default()
    }
}

fn alternating<'a>(first: &'a Scene, second: &'a Scene, frame: u32) -> &'a Scene {
    if (frame / MESHES_SHOWN_EVERY) % 2 == 1 {
        second
    } else {
        first
    }
}

#[test]
#[ignore = "a timing benchmark: cargo test --release -p caditor-render frame_costs -- --ignored --nocapture"]
fn frame_costs_of_drawing_a_large_scene() {
    let Some((device, queue)) = gpu() else {
        return;
    };

    let bench = Bench::new(&device, &queue);

    let meshes = large_meshes();
    let scene = Scene {
        silhouettes: silhouettes_of(&meshes),
        meshes,
        ..large_scene()
    };
    let replaced = Scene {
        batches: scene
            .batches
            .iter()
            .map(|batch| Arc::new(Batch::clone(batch)))
            .collect(),
        ..scene.clone()
    };
    let reshown_meshes: Vec<MeshInstance> = scene
        .meshes
        .iter()
        .map(|instance| MeshInstance {
            mesh: Arc::new(ShadedMesh::clone(&instance.mesh)),
            ..instance.clone()
        })
        .collect();

    let reshown = Scene {
        silhouettes: silhouettes_of(&reshown_meshes),
        meshes: reshown_meshes,
        ..scene.clone()
    };
    let zebra = Scene {
        meshes: Vec::new(),
        reflective_meshes: scene.meshes.clone(),
        reflection: Reflection::Zebra {
            along: Vector3::Z,
            stripes: 12,
        },
        ..scene.clone()
    };
    let see_through_meshes = scene
        .meshes
        .iter()
        .map(|instance| MeshInstance {
            faces: instance
                .faces
                .iter()
                .map(|style| FaceStyle {
                    color: style.color.with_alpha(0.4),
                    ..*style
                })
                .collect(),
            ..instance.clone()
        })
        .collect();
    let see_through = Scene {
        translucent_meshes: see_through_meshes,
        ..scene.clone()
    };
    let viewpoint =
        Viewpoint::looking_from(Vector3::Z, Point3::new(300.0, 300.0, 0.0), 800.0).unwrap();
    let still = |scene| BenchFrame {
        scene: Cow::Borrowed(scene),
        viewpoint,
        pick_at: None,
    };

    bench.time("large scene, idle", None, |_| still(&scene));
    bench.time("large scene, camera moving", None, |frame| BenchFrame {
        viewpoint: turned(viewpoint, frame),
        ..still(&scene)
    });
    bench.time("large scene, hovering and picking", None, |frame| {
        BenchFrame {
            scene: Cow::Owned(hovered(&scene, frame)),
            viewpoint,
            pick_at: Some(DVec2::new(
                200.0 + f64::from(frame * 7 % 1200),
                300.0 + f64::from(frame * 3 % 400),
            )),
        }
    });
    bench.time("large scene, batch replaced every frame", None, |frame| {
        still(if frame % 2 == 1 { &replaced } else { &scene })
    });
    bench.time(
        "large scene, new meshes shown every 20 frames, uploaded whole",
        Some(u64::MAX),
        |frame| still(alternating(&scene, &reshown, frame)),
    );
    bench.time(
        "large scene, new meshes shown every 20 frames",
        None,
        |frame| still(alternating(&scene, &reshown, frame)),
    );
    bench.time(
        "large scene, meshes switched to zebra every 20 frames",
        None,
        |frame| still(alternating(&scene, &zebra, frame)),
    );
    bench.time(
        "large scene, meshes also drawn see-through every 20 frames",
        None,
        |frame| still(alternating(&scene, &see_through, frame)),
    );

    let small = small_meshes();
    let small_view =
        Viewpoint::looking_from(Vector3::Z, Point3::new(300.0, 240.0, 0.0), 900.0).unwrap();
    let small_frame = |viewpoint| BenchFrame {
        scene: Cow::Borrowed(&small),
        viewpoint,
        pick_at: None,
    };

    bench.time("2,000 small meshes, idle", None, |_| {
        small_frame(small_view)
    });
    bench.time("2,000 small meshes, camera moving", None, |frame| {
        small_frame(turned(small_view, frame))
    });
}

#[test]
#[ignore = "a timing benchmark: cargo test --release -p caditor-render frame_costs -- --ignored --nocapture"]
fn frame_costs_of_the_rendered_view() {
    let Some((device, queue)) = gpu() else {
        return;
    };

    let bench = Bench::new(&device, &queue);

    let mut scene = small_meshes();

    for instance in &mut scene.meshes {
        instance.faces = instance
            .faces
            .iter()
            .map(|style| FaceStyle {
                finish: Some(MATTE),
                ..*style
            })
            .collect();
    }

    scene.silhouettes.clear();

    let viewpoint = Viewpoint::looking_from(
        Vector3::new(0.6, -0.8, 0.7),
        Point3::new(300.0, 240.0, 0.0),
        900.0,
    )
    .unwrap();
    let lit = |shadows: bool, bounce: f32, occlusion: f32, floor: bool| {
        let mut shown = scene.clone();

        shown.lighting = Some(crate::Lighting {
            shadows,
            bounce,
            occlusion,
            environment: 0.3,
            surroundings: crate::Surroundings {
                backdrop: None,
                floor,
            },
            ..lit_by(0.4, 0.9)
        });
        shown
    };
    let moving = |shown: Scene| {
        move |frame: u32| BenchFrame {
            scene: Cow::Owned(shown.clone()),
            viewpoint: turned(viewpoint, frame),
            pick_at: None,
        }
    };

    bench.time(
        "rendered view, shadows only",
        None,
        moving(lit(true, 0.0, 0.0, false)),
    );
    bench.time(
        "rendered view, with bounce",
        None,
        moving(lit(true, 1.0, 0.0, false)),
    );
    bench.time(
        "rendered view, with bounce and occlusion",
        None,
        moving(lit(true, 1.0, 1.0, false)),
    );
    bench.time(
        "rendered view, with bounce, occlusion and the floor",
        None,
        moving(lit(true, 1.0, 1.0, true)),
    );
}

fn styled_box(color: Color, first_pick: usize) -> MeshInstance {
    MeshInstance {
        mesh: Arc::new(box_mesh(20.0)),
        faces: (0..6)
            .map(|index| FaceStyle {
                color,
                pick: PickId::from_index(first_pick + index),
                finish: None,
            })
            .collect(),
        placement: None,
    }
}

#[test]
fn a_mesh_over_the_frame_budget_uploads_across_frames_while_the_one_it_replaces_stays_drawn_unpicked()
 {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let green = Color::from_rgb8(40, 200, 40);
    let red = Color::from_rgb8(200, 40, 40);
    let shown = Scene {
        meshes: vec![styled_box(green, 10)],
        ..Scene::default()
    };
    let replacing = Scene {
        meshes: vec![styled_box(red, 20)],
        ..Scene::default()
    };
    let view = looking_down(150.0, f64::from(SIZE), f64::from(SIZE));
    let on_top = view.project(Point3::new(0.0, 10.0, 20.0)).unwrap();
    let mut renderer = viewport_renderer(&device, 4);

    let first = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&view, &shown, on_top),
    );

    renderer.set_mesh_upload_bytes(200);

    let mut while_uploading = Vec::new();

    let finished = loop {
        let rendered = render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&view, &replacing, on_top),
        );

        if !renderer.is_uploading() {
            break rendered;
        }

        while_uploading.push(rendered);

        assert!(while_uploading.len() < 10);
    };

    render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&view, &shown, on_top),
    );

    let shown_again_uploading = renderer.is_uploading();
    let exported = export_image(
        &renderer,
        &device,
        &queue,
        &ImageRequest {
            size: SurfaceSize {
                width: SIZE,
                height: SIZE,
            },
            view: &view,
            scene: &shown,
            pixels_per_point: 1.0,
            background: Background::Viewport,
        },
        SIZE,
    );
    let greenest = |[red, green, blue, _]: [u8; 4]| green > red * 2 && green > blue * 2;
    let reddest = |[red, green, blue, _]: [u8; 4]| red > green * 2 && red > blue * 2;

    assert!(greenest(pixel(&first, on_top)));
    assert_eq!(first.pick.hits[0].id, PickId::from_index(14).unwrap());
    assert!(while_uploading.len() >= 3, "{}", while_uploading.len());

    for rendered in &while_uploading {
        assert!(greenest(pixel(rendered, on_top)));
        assert!(rendered.pick.hits.is_empty(), "{:?}", rendered.pick.hits);
    }

    assert!(reddest(pixel(&finished, on_top)));
    assert_eq!(finished.pick.hits[0].id, PickId::from_index(24).unwrap());
    assert!(shown_again_uploading);
    assert!(greenest(image_pixel(&exported, on_top)));
}

fn differing_pixels(a: &Rendered, b: &Rendered) -> usize {
    a.pixels
        .chunks(4)
        .zip(b.pixels.chunks(4))
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(a, b)| a.abs_diff(*b) > 2))
        .count()
}

fn marker_at(scene: &Scene) -> Point3 {
    scene.markers().next().unwrap().position
}

#[test]
fn an_unchanged_scene_is_uploaded_and_drawn_once_and_the_camera_moves_without_uploading_it() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let scene = scene();
    let first_view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let turned_view = View::new(
        Viewpoint::looking_from(
            Vector3::new(0.3, -0.2, 1.0),
            Point3::new(5.0, 2.0, 0.0),
            90.0,
        )
        .unwrap(),
        f64::from(SIZE),
        f64::from(SIZE),
    );

    let first_at = first_view.project(marker_at(&scene)).unwrap();
    let turned_at = turned_view.project(marker_at(&scene)).unwrap();
    let mut renderer = viewport_renderer(&device, 4);

    let first = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&first_view, &scene, first_at),
    );
    let idle = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&first_view, &scene, first_at),
    );
    let after_idle = renderer.work();
    let turned = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&turned_view, &scene, turned_at),
    );
    let after_turning = renderer.work();
    let fresh = render(&device, &queue, &turned_view, &scene, turned_at);

    assert_eq!(
        after_idle,
        Work {
            uploads: 1,
            sorts: 1,
            pipeline_builds: 0,
            view_passes: 1,
            restyled_rows: 0,
            restyled_markers: 0,
            restyled_fills: 0,
        }
    );
    assert_eq!(
        after_turning,
        Work {
            uploads: 1,
            sorts: 2,
            pipeline_builds: 0,
            view_passes: 2,
            restyled_rows: 0,
            restyled_markers: 0,
            restyled_fills: 0,
        }
    );
    assert_eq!(idle.pixels, first.pixels);
    assert_eq!(idle.pick, first.pick);
    assert!(differing_pixels(&turned, &fresh) <= 2);
    assert_eq!(
        turned.pick.hits.first().map(|hit| hit.id),
        fresh.pick.hits.first().map(|hit| hit.id)
    );
    assert_eq!(turned.pick.hits[0].id, PickId::from_index(2).unwrap());
}

#[test]
fn only_a_changed_batch_is_uploaded_again_and_a_dropped_one_stops_drawing() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let base = Arc::new(Batch {
        lines: line_and_marker().lines().collect(),
        ..Batch::default()
    });
    let marker = |x: f64| {
        Arc::new(Batch {
            markers: vec![Marker {
                position: Point3::new(x, 20.0, 0.0),
                color: Color::from_rgb8(255, 255, 255),
                diameter: 9.0,
                layer: Layer::Model,
                pick: PickId::from_index(1),
            }],
            ..Batch::default()
        })
    };
    let with = |overlay: Option<Arc<Batch>>| Scene {
        batches: std::iter::once(Arc::clone(&base)).chain(overlay).collect(),
        ..Scene::default()
    };
    let left = view.project(Point3::new(-10.0, 20.0, 0.0)).unwrap();
    let right = view.project(Point3::new(10.0, 20.0, 0.0)).unwrap();
    let mut renderer = viewport_renderer(&device, 4);

    let mut draw = |scene: &Scene| {
        render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&view, scene, left),
        )
    };

    let first = draw(&with(Some(marker(-10.0))));
    let moved = draw(&with(Some(marker(10.0))));
    let dropped = draw(&with(None));
    let uploaded = renderer.uploaded();

    assert!(pixel(&first, left)[0] > 200);
    assert!(pixel(&moved, left)[0] < 60 && pixel(&moved, right)[0] > 200);
    assert!(pixel(&dropped, right)[0] < 60);
    assert_eq!(renderer.work().uploads, 3);
    assert_eq!(uploaded.len(), 1);
    assert!(Arc::ptr_eq(uploaded[0].as_ref().unwrap(), &base));
}

fn marker_batch(x: f64) -> Arc<Batch> {
    Arc::new(Batch {
        markers: vec![Marker {
            position: Point3::new(x, 20.0, 0.0),
            color: Color::from_rgb8(255, 255, 255),
            diameter: 9.0,
            layer: Layer::Model,
            pick: PickId::from_index(1),
        }],
        ..Batch::default()
    })
}

#[test]
fn batches_are_kept_by_identity_so_one_coming_or_going_uploads_only_itself() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let [first, second, third, fourth] = [-20.0, -10.0, 0.0, 10.0].map(marker_batch);
    let of = |batches: &[&Arc<Batch>]| Scene {
        batches: batches.iter().map(|batch| Arc::clone(batch)).collect(),
        ..Scene::default()
    };
    let fourth_at = view.project(Point3::new(10.0, 20.0, 0.0)).unwrap();
    let mut renderer = viewport_renderer(&device, 4);

    let mut draw = |scene: &Scene| {
        let drawn = render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&view, scene, fourth_at),
        );
        (drawn, renderer.work().uploads)
    };

    let (_, all) = draw(&of(&[&first, &second, &third]));
    let (_, one_gone) = draw(&of(&[&first, &third]));
    let (shown, one_come) = draw(&of(&[&first, &fourth, &third]));
    let (_, reordered) = draw(&of(&[&fourth, &first, &third]));
    let uploaded = renderer.uploaded();

    assert_eq!([all, one_gone, one_come, reordered], [3, 3, 4, 4]);
    assert!(pixel(&shown, fourth_at)[0] > 200);
    assert_eq!(
        shown.pick.hits.first().map(|hit| hit.id),
        PickId::from_index(1)
    );
    assert!(
        uploaded
            .iter()
            .zip([&fourth, &first, &third])
            .all(|(uploaded, batch)| Arc::ptr_eq(uploaded.as_ref().unwrap(), batch))
    );
}

const REST_COLOR: Color = Color::from_rgb8(200, 200, 200);
const HOVERED_COLOR: Color = Color::from_rgb8(255, 160, 0);
const SELECTED_COLOR: Color = Color::from_rgb8(40, 140, 255);
const REGION_COLOR: Color = Color::from_rgba8(90, 170, 255, 60);
const HOVERED_REGION_COLOR: Color = Color::from_rgba8(255, 160, 0, 100);

fn picked(index: usize) -> Option<PickId> {
    PickId::from_index(index)
}

fn path(points: &[[f64; 2]], pick: Option<PickId>, stroke: StrokeKind) -> Vec<Line> {
    let mut along = 0.0;
    points
        .windows(2)
        .map(|pair| {
            let [start, end] = [pair[0], pair[1]].map(|[x, y]| Point3::new(x, y, 0.0));

            let line = Line {
                start,
                end,
                color: REST_COLOR,
                width: 2.0,
                layer: Layer::Model,
                pick,
                stroke: stroke.at(along as f32),
            };

            along += start.distance(end);
            line
        })
        .collect()
}

fn point_mark(at: [f64; 2], pick: Option<PickId>, color: Color, diameter: f32) -> Marker {
    Marker {
        position: Point3::new(at[0], at[1], 0.0),
        color,
        diameter,
        layer: Layer::Model,
        pick,
    }
}

fn sketch_like_batch() -> Batch {
    let square = [
        [-30.0, -30.0],
        [-10.0, -30.0],
        [-10.0, -10.0],
        [-30.0, -10.0],
    ];
    let sides = (0..4).flat_map(|side| {
        path(
            &[square[side], square[(side + 1) % 4]],
            picked(side),
            StrokeKind::Solid,
        )
    });
    let first_curve = path(
        &[[-10.0, -10.0], [10.0, -10.0], [20.0, 0.0]],
        picked(4),
        StrokeKind::Solid,
    );
    let second_curve = path(
        &[[20.0, 0.0], [20.0, 20.0], [0.0, 25.0]],
        picked(5),
        StrokeKind::Solid,
    );
    let construction = path(
        &[[-30.0, 20.0], [-5.0, 30.0], [10.0, 30.0]],
        picked(6),
        StrokeKind::Dashed,
    );
    let polygon = path(&[[-30.0, 0.0], [-20.0, 12.0]], None, StrokeKind::Dashed);
    Batch {
        lines: sides
            .chain(first_curve)
            .chain(second_curve)
            .chain(construction)
            .chain(polygon)
            .collect(),
        markers: vec![
            point_mark([25.0, -25.0], picked(7), REST_COLOR, 7.0),
            point_mark([30.0, 25.0], picked(8), REST_COLOR, 7.0),
            point_mark([30.0, 25.0], None, Color::from_rgb8(20, 20, 20), 3.0),
        ],
        fills: vec![
            region([-28.0, -28.0], picked(9)),
            region([0.0, 5.0], picked(10)),
            region([-28.0, 2.0], None),
        ],
        lit_by_pick: true,
        ..Batch::default()
    }
}

fn region([x, y]: [f64; 2], pick: Option<PickId>) -> Fill {
    Fill::convex(
        &[
            Point3::new(x, y, 0.0),
            Point3::new(x + 15.0, y, 0.0),
            Point3::new(x + 15.0, y + 15.0, 0.0),
            Point3::new(x, y + 15.0, 0.0),
        ],
        REGION_COLOR,
        Layer::Model,
        pick,
    )
}

fn styled_as_lit(batch: &Batch, lit: &LitPicks) -> Scene {
    Scene {
        batches: vec![Arc::new(Batch {
            lines: batch.lit_lines(lit).collect(),
            markers: batch.lit_markers(lit).collect(),
            fills: batch.lit_fills(lit).map(Cow::into_owned).collect(),
            lit_by_pick: false,
            ..Batch::default()
        })],
        ..Scene::default()
    }
}

fn lit(picks: &[(usize, Color, f32)]) -> LitPicks {
    LitPicks::new(
        picks
            .iter()
            .filter_map(|(index, color, widening)| {
                Some(LitPick {
                    pick: picked(*index)?,
                    color: *color,
                    widening: *widening,
                })
            })
            .collect(),
    )
}

#[test]
fn a_batch_lit_by_pick_draws_and_picks_exactly_as_one_drawn_in_its_lit_styles() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let batch = Arc::new(sketch_like_batch());
    let lit = lit(&[
        (0, SELECTED_COLOR, 3.0),
        (4, HOVERED_COLOR, 1.5),
        (6, HOVERED_COLOR, 1.5),
        (8, SELECTED_COLOR, 6.0),
        (9, HOVERED_REGION_COLOR, 0.0),
    ]);
    let at_rest = Scene {
        batches: vec![Arc::clone(&batch)],
        ..Scene::default()
    };

    let restyled = Scene {
        lit: lit.clone(),
        ..at_rest.clone()
    };
    let expected = styled_as_lit(&batch, &lit);
    let views = [
        looking_down(110.0, f64::from(SIZE), f64::from(SIZE)),
        View::new(
            Viewpoint::looking_from(Vector3::new(0.8, -1.0, 0.9), Point3::ZERO, 110.0).unwrap(),
            f64::from(SIZE),
            f64::from(SIZE),
        ),
    ];

    for view in &views {
        let beside_curve = view.project(Point3::new(0.0, -8.6, 0.0)).unwrap();
        let mut renderer = viewport_renderer(&device, 4);

        let mut draw = |scene: &Scene| {
            render_with(
                &mut renderer,
                &device,
                &queue,
                &full_frame(view, scene, beside_curve),
            )
        };

        let rest = draw(&at_rest);
        let lit_in_place = draw(&restyled);
        let back_at_rest = draw(&at_rest);
        let drawn_lit = render(&device, &queue, view, &expected, beside_curve);
        let drawn_at_rest = render(&device, &queue, view, &at_rest, beside_curve);
        let lit_at_once = render(&device, &queue, view, &restyled, beside_curve);

        assert_eq!(unequal_pixels(&lit_in_place, &drawn_lit), 0);
        assert_eq!(unequal_pixels(&lit_at_once, &drawn_lit), 0);
        assert_eq!(lit_in_place.pick, drawn_lit.pick);
        assert_eq!(unequal_pixels(&rest, &drawn_at_rest), 0);
        assert_eq!(unequal_pixels(&back_at_rest, &rest), 0);
        assert_eq!(back_at_rest.pick, rest.pick);
        assert!(unequal_pixels(&lit_in_place, &rest) > 0);
        assert_eq!(renderer.work().uploads, 1);
    }

    assert_eq!(
        restyled
            .lines()
            .filter(|line| line.color == HOVERED_COLOR)
            .count(),
        4
    );
    assert!(
        restyled
            .markers()
            .any(|marker| marker.diameter == 13.0 && marker.color == SELECTED_COLOR)
    );
    assert_eq!(
        restyled.fills().map(|fill| fill.color).collect::<Vec<_>>(),
        vec![HOVERED_REGION_COLOR, REGION_COLOR, REGION_COLOR]
    );
}

fn unequal_pixels(a: &Rendered, b: &Rendered) -> usize {
    a.pixels
        .chunks(4)
        .zip(b.pixels.chunks(4))
        .filter(|(a, b)| a != b)
        .count()
}

fn many_entities(count: usize) -> Arc<Batch> {
    let columns = 50;
    Arc::new(Batch {
        lines: (0..count)
            .flat_map(|index| {
                let x = (index % columns) as f64 * 2.0 - 50.0;
                let y = (index / columns) as f64 * 2.0 - 40.0;
                path(
                    &[[x, y], [x + 0.6, y + 0.4], [x + 1.2, y]],
                    picked(index),
                    StrokeKind::Solid,
                )
            })
            .collect(),
        markers: (0..count)
            .step_by(4)
            .map(|index| {
                let x = (index % columns) as f64 * 2.0 - 50.0;
                let y = (index / columns) as f64 * 2.0 - 40.0;
                point_mark([x, y], picked(count + index), REST_COLOR, 5.0)
            })
            .collect(),
        fills: (0..count / 10)
            .map(|index| {
                let x = (index % columns) as f64 * 2.0 - 50.0;
                let y = 45.0 + (index / columns) as f64 * 2.0;
                Fill::convex(
                    &[
                        Point3::new(x, y, 0.0),
                        Point3::new(x + 1.5, y, 0.0),
                        Point3::new(x + 1.5, y + 1.5, 0.0),
                    ],
                    REGION_COLOR,
                    Layer::Model,
                    picked(2 * count + index),
                )
            })
            .collect(),
        lit_by_pick: true,
        ..Batch::default()
    })
}

#[test]
fn a_hover_or_selection_restyles_only_the_rows_and_marks_whose_light_changed() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let count = 2_000;
    let batch = many_entities(count);
    let view = looking_down(120.0, f64::from(SIZE), f64::from(SIZE));
    let middle = DVec2::splat(f64::from(SIZE) / 2.0);
    let with = |lit: LitPicks| Scene {
        batches: vec![Arc::clone(&batch)],
        lit,
        ..Scene::default()
    };
    let hovered = |index: usize| (index, HOVERED_COLOR, 1.5);
    let selection: Vec<(usize, Color, f32)> = (0..40)
        .map(|step| (step * 47 + 3, SELECTED_COLOR, 3.0))
        .collect();

    let selected_and_hovered: Vec<(usize, Color, f32)> =
        selection.iter().copied().chain([hovered(11)]).collect();
    let mut renderer = viewport_renderer(&device, 4);

    let mut draw = |scene: &Scene| {
        let drawn = render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&view, scene, middle),
        );
        let work = renderer.work();
        (
            drawn,
            (
                work.restyled_rows,
                work.restyled_markers,
                work.restyled_fills,
            ),
        )
    };

    let (rest, at_rest) = draw(&with(LitPicks::default()));
    let (_, one_hovered) = draw(&with(lit(&[hovered(10)])));
    let next = with(lit(&[hovered(11)]));
    let (_, hover_moved) = draw(&next);
    let (_, unchanged) = draw(&next);
    let selected = with(lit(&selected_and_hovered));
    let (drawn_selected, selection_made) = draw(&selected);
    let (_, mark_lit) = draw(&with(lit(&[hovered(count + 8)])));
    let (_, region_lit) = draw(&with(lit(&[(2 * count + 7, HOVERED_REGION_COLOR, 0.0)])));
    let (cleared, all_cleared) = draw(&with(LitPicks::default()));
    let fresh_selected = render(
        &device,
        &queue,
        &view,
        &styled_as_lit(&batch, &lit(&selected_and_hovered)),
        middle,
    );

    assert_eq!(at_rest, (0, 0, 0));
    assert_eq!(one_hovered, (1, 0, 0));
    assert_eq!(hover_moved, (3, 0, 0));
    assert_eq!(unchanged, hover_moved);
    assert_eq!(selection_made, (3 + 40, 0, 0));
    assert_eq!(mark_lit, (3 + 40 + 41, 1, 0));
    assert_eq!(region_lit, (3 + 40 + 41, 2, 1));
    assert_eq!(all_cleared, (3 + 40 + 41, 2, 2));
    assert_eq!(renderer.work().uploads, 1);
    assert_eq!(unequal_pixels(&drawn_selected, &fresh_selected), 0);
    assert_eq!(unequal_pixels(&cleared, &rest), 0);
}

fn line_batch(y: f64, color: Color, pick: usize, segments: usize) -> Arc<Batch> {
    let step = 40.0 / segments as f64;
    Arc::new(Batch {
        lines: (0..segments)
            .map(|segment| Line {
                start: Point3::new(-20.0 + step * segment as f64, y, 0.0),
                end: Point3::new(-20.0 + step * (segment + 1) as f64, y, 0.0),
                color,
                width: 3.0,
                layer: Layer::Model,
                pick: PickId::from_index(pick),
                stroke: Stroke::Solid,
            })
            .collect(),
        ..Batch::default()
    })
}

#[test]
fn small_batches_share_one_buffer_of_lines_and_a_large_one_keeps_its_own_drawn_between_them() {
    let Some((device, queue)) = gpu_with(wgpu::Limits {
        max_buffer_size: 256 * 1024,
        ..wgpu::Limits::default()
    }) else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let rows = [
        (-15.0, Color::from_rgb8(250, 20, 20), 1),
        (0.0, Color::from_rgb8(20, 250, 20), 4000),
        (15.0, Color::from_rgb8(20, 20, 250), 1),
    ];
    let scene = Scene {
        batches: rows
            .iter()
            .enumerate()
            .map(|(pick, (y, color, segments))| line_batch(*y, *color, pick, *segments))
            .collect(),
        ..Scene::default()
    };
    let mut renderer = viewport_renderer(&device, 4);

    for (pick, (y, _, _)) in rows.iter().enumerate() {
        let at = view.project(Point3::new(5.0, *y, 0.0)).unwrap();

        let rendered = render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&view, &scene, at),
        );

        assert_eq!(dominant_channel(pixel(&rendered, at)), Some(pick), "{pick}");
        assert_eq!(
            rendered.pick.hits.first().map(|hit| hit.id),
            PickId::from_index(pick)
        );
    }

    assert_eq!(renderer.packed_batches(), 2);
}

#[test]
fn new_batches_past_the_upload_budget_wait_for_the_next_frames() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let scene = Scene {
        batches: [-20.0, -10.0, 0.0].map(marker_batch).into(),
        ..Scene::default()
    };
    let point = view.project(Point3::new(0.0, 20.0, 0.0)).unwrap();
    let mut renderer = viewport_renderer(&device, 1);

    renderer.set_mesh_upload_bytes(1);

    let frame = |renderer: &mut ViewportRenderer| {
        render_with(renderer, &device, &queue, &full_frame(&view, &scene, point));
        (renderer.uploaded().len(), renderer.is_uploading())
    };

    let frames = [
        frame(&mut renderer),
        frame(&mut renderer),
        frame(&mut renderer),
        frame(&mut renderer),
    ];

    assert_eq!(frames, [(1, true), (2, true), (3, false), (3, false)]);
}

#[test]
fn edges_small_on_screen_draw_fewer_segments_and_close_ones_every_segment() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let segments = 1024;
    let corner = |index: usize| {
        let angle = std::f64::consts::TAU * index as f64 / segments as f64;
        Point3::new(10.0 * angle.cos(), 10.0 * angle.sin(), 0.0)
    };
    let scene = Scene {
        batches: vec![Arc::new(Batch {
            lines: (0..segments)
                .map(|index| Line {
                    start: corner(index),
                    end: corner(index + 1),
                    color: LINE_COLOR,
                    width: 1.0,
                    layer: Layer::Model,
                    pick: PickId::from_index(0),
                    stroke: Stroke::Solid,
                })
                .collect(),
            ..Batch::default()
        })],
        ..Scene::default()
    };
    let mut renderer = viewport_renderer(&device, 4);

    let mut levels_at = |distance: f64| {
        let view = looking_down(distance, f64::from(SIZE), f64::from(SIZE));
        let centre = DVec2::splat(f64::from(SIZE) / 2.0);

        render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&view, &scene, centre),
        );
        renderer.drawn_levels()
    };

    let close = levels_at(30.0);
    let far = levels_at(3000.0);
    let farther = levels_at(30000.0);

    assert_eq!(close, vec![(0, segments as u32)]);
    assert!(far[0].0 > 0 && far[0].1 < segments as u32 / 4, "{far:?}");
    assert!(
        farther[0].0 >= far[0].0 && farther[0].1 <= far[0].1,
        "{farther:?}"
    );
    assert_eq!(renderer.work().uploads, 1);
}

#[test]
fn zooming_in_a_hundredfold_keeps_the_uploaded_scene_since_its_rounding_stays_far_below_a_pixel() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let scene = scene();
    let view_at = |distance: f64| {
        View::new(
            Viewpoint::looking_from(Vector3::Z, Point3::ZERO, distance).unwrap(),
            f64::from(SIZE),
            f64::from(SIZE),
        )
    };
    let wide = view_at(100.0);
    let close = view_at(1.0);
    let mut renderer = viewport_renderer(&device, 1);
    let point = DVec2::new(100.0, 100.0);

    render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&wide, &scene, point),
    );

    let anchor = renderer.anchor();

    render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&close, &scene, point),
    );

    assert_eq!(renderer.anchor(), anchor);
    assert_eq!(renderer.work().uploads, 1);
}

#[test]
fn moving_far_from_where_the_scene_was_uploaded_uploads_it_again_as_exactly_as_ever() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let far = Point3::new(4.0e6, -3.0e6, 2.0e5);
    let lines: Vec<Line> = line_and_marker()
        .lines()
        .map(|line| Line {
            start: line.start + (far - Point3::ZERO),
            end: line.end + (far - Point3::ZERO),
            ..line.clone()
        })
        .collect();
    let scene = Scene::from(Batch {
        lines,
        ..Batch::default()
    });
    let view_at = |target: Point3| {
        View::new(
            Viewpoint::looking_from(Vector3::Z, target, 100.0).unwrap(),
            f64::from(SIZE),
            f64::from(SIZE),
        )
    };
    let start = view_at(Point3::ZERO);
    let nearby = view_at(Point3::new(150.0, 0.0, 0.0));

    let arrived = view_at(far);
    let on_line = arrived
        .project(far + Vector3::new(-10.0, 0.0, 0.0))
        .unwrap();
    let mut renderer = viewport_renderer(&device, 4);
    let draw = |renderer: &mut ViewportRenderer, view: &View| {
        render_with(
            renderer,
            &device,
            &queue,
            &full_frame(view, &scene, on_line),
        );
        renderer.anchor()
    };

    let first_anchor = draw(&mut renderer, &start);
    let nearby_anchor = draw(&mut renderer, &nearby);
    let cached = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&arrived, &scene, on_line),
    );
    let fresh = render(&device, &queue, &arrived, &scene, on_line);

    assert_eq!(nearby_anchor, first_anchor);
    assert_eq!(renderer.anchor(), Some(arrived.eye()));
    assert_eq!(renderer.work().uploads, 2);
    assert_eq!(cached.pixels, fresh.pixels);
    assert!(pixel(&cached, on_line)[0] > 200);
    assert_eq!(cached.pick, fresh.pick);
}

#[test]
fn translucent_fills_are_ordered_again_when_the_view_turns_over() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let red = Fill {
        color: Color::from_rgba8(255, 0, 0, 128),
        ..square_fill(5.0, 20.0, Layer::Model, 0)
    };
    let green = Fill {
        color: Color::from_rgba8(0, 255, 0, 128),
        ..square_fill(-5.0, 20.0, Layer::Model, 1)
    };

    let scene = Scene::from(Batch {
        fills: vec![red, green],
        ..Batch::default()
    });
    let from = |direction: Vector3| {
        View::new(
            Viewpoint::looking_from(direction, Point3::ZERO, 100.0).unwrap(),
            f64::from(SIZE),
            f64::from(SIZE),
        )
    };
    let above = from(Vector3::new(0.0, -0.1, 1.0));
    let below = from(Vector3::new(0.0, -0.1, -1.0));
    let middle = DVec2::splat(f64::from(SIZE) / 2.0);
    let mut renderer = viewport_renderer(&device, 4);

    let from_above = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&above, &scene, middle),
    );
    let above_draws = renderer.fill_draws();
    let from_below = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&below, &scene, middle),
    );
    let fresh_below = render(&device, &queue, &below, &scene, middle);

    assert!(pixel(&from_above, middle)[0] > pixel(&from_above, middle)[1]);
    assert!(pixel(&from_below, middle)[1] > pixel(&from_below, middle)[0]);
    assert_eq!(from_below.pixels, fresh_below.pixels);
    assert_eq!(
        renderer.work(),
        Work {
            uploads: 1,
            sorts: 2,
            pipeline_builds: 0,
            view_passes: 2,
            restyled_rows: 0,
            restyled_markers: 0,
            restyled_fills: 0,
        }
    );
    assert_eq!(above_draws, vec![(0, 6..12), (0, 0..6)]);
    assert_eq!(renderer.fill_draws(), vec![(0, 0..12)]);
}

#[test]
fn an_allocation_the_device_refuses_comes_back_as_an_error_instead_of_a_lost_encoder() {
    let Some((device, queue)) = gpu() else {
        return;
    };

    let (buffer, refused) = gpu::scoped(&device, || {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("too large"),
            size: device.limits().max_buffer_size.saturating_add(1),
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    });
    let (_, fitting) = gpu::scoped(&device, || {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("small"),
            size: 64,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    });

    drop(buffer);
    queue.submit([]);

    assert!(refused.is_some());
    assert!(fitting.is_none());
}

#[test]
fn viewport_targets_the_device_refuses_are_reported_once_and_the_frame_is_still_cleared() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let mut renderer = viewport_renderer(&device, 4);
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen target"),
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());

    let mut draw = |side: u32| {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

        let faults = renderer.draw(
            &device,
            &queue,
            &mut encoder,
            &SurfaceTarget {
                view: &target_view,
                width: side,
                height: side,
            },
            None,
        );

        queue.submit([encoder.finish()]);
        faults
    };
    let too_large = device.limits().max_texture_dimension_2d + 1;

    let refused = draw(too_large);
    let repeated = draw(too_large);
    let fitting = draw(SIZE);

    assert!(refused.targets);
    assert!(!repeated.any());
    assert!(!fitting.any());
}

#[test]
fn a_placed_mesh_draws_and_picks_where_its_placement_puts_it() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 100.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let mesh = Arc::new(strip_mesh(1, 10.0));
    let turned = RigidTransform::rotation_about(Point3::ZERO, Vector3::Z, 0.5).unwrap();
    let placement =
        turned.then(&RigidTransform::translation(Vector3::new(20.0, 0.0, 0.0)).unwrap());

    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh,
            faces: vec![FaceStyle {
                color: Color::from_rgb8(255, 40, 40),
                pick: PickId::from_index(0),
                finish: None,
            }]
            .into(),
            placement: Some(placement),
        }],
        ..Scene::default()
    };
    let moved_to = view.project(Point3::new(20.0, 0.0, 0.0)).unwrap();
    let left_behind = view.project(Point3::new(-4.0, -4.5, 0.0)).unwrap();

    let rendered = render(&device, &queue, &view, &scene, moved_to);

    assert!(pixel(&rendered, moved_to)[0] > 128);
    assert!(pixel(&rendered, left_behind)[0] < 128);
    assert!(
        rendered
            .pick
            .hits
            .iter()
            .any(|hit| Some(hit.id) == PickId::from_index(0) && hit.offset_points < 1.0)
    );
}

const TILES_ACROSS: usize = 20;
const TILE_COUNT: usize = TILES_ACROSS * TILES_ACROSS;
const TILE_SPACING: f64 = 5.0;
const TILE_SIDE: f64 = 3.5;

fn tile_centre(index: usize) -> Point3 {
    let along = |place: usize| (place as f64 - (TILES_ACROSS as f64 - 1.0) * 0.5) * TILE_SPACING;
    Point3::new(
        along(index % TILES_ACROSS),
        along(index / TILES_ACROSS),
        0.0,
    )
}

fn tile_colour(index: usize, face: usize) -> Color {
    Color::from_rgb8(
        30 + (index % 200) as u8,
        50 + (index / 200) as u8 * 100 + face as u8 * 20,
        77,
    )
}

fn tile_face_middle(index: usize, faces: usize, face: usize) -> Point3 {
    let width = TILE_SIDE / faces as f64;
    tile_centre(index) + Vector3::new(-TILE_SIDE * 0.5 + width * (face as f64 + 0.5), 0.0, 0.0)
}

fn tiles(faces: usize) -> Vec<MeshInstance> {
    let width = TILE_SIDE / faces as f64;
    (0..TILE_COUNT)
        .map(|index| {
            let mesh = ShadedMesh::new((0..faces).map(|face| {
                let x = -TILE_SIDE * 0.5 + width * face as f64;
                let corner = |dx: f64, y: f64| MeshPoint {
                    position: Point3::new(x + dx, y, 0.0),
                    normal: Vector3::Z,
                };
                MeshFace {
                    points: vec![
                        corner(0.0, -TILE_SIDE * 0.5),
                        corner(width, -TILE_SIDE * 0.5),
                        corner(width, TILE_SIDE * 0.5),
                        corner(0.0, TILE_SIDE * 0.5),
                    ],
                    triangles: vec![[0, 1, 2], [0, 2, 3]],
                }
            }));
            MeshInstance {
                mesh: Arc::new(mesh),
                faces: (0..faces)
                    .map(|face| FaceStyle {
                        color: tile_colour(index, face),
                        pick: PickId::from_index(index * faces + face),
                        finish: None,
                    })
                    .collect(),
                placement: RigidTransform::translation(tile_centre(index) - Point3::ZERO),
            }
        })
        .collect()
}

#[test]
fn many_small_meshes_share_buffers_and_each_draws_and_picks_with_its_own_placement_and_styles() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(200.0, f64::from(SIZE), f64::from(SIZE));
    let mut renderer = viewport_renderer(&device, 4);
    let checked = [0, 1, 191, 192, 193, 383, 384, TILE_COUNT - 1];

    for faces in [1, 2] {
        let scene = Scene {
            flat_meshes: tiles(faces),
            ..Scene::default()
        };

        for index in checked {
            for face in 0..faces {
                let at = view.project(tile_face_middle(index, faces, face)).unwrap();

                let rendered = render_with(
                    &mut renderer,
                    &device,
                    &queue,
                    &full_frame(&view, &scene, at),
                );
                let colour = tile_colour(index, face)
                    .to_array()
                    .map(|channel| (channel * 255.0).round() as u8);

                assert_eq!(
                    pixel(&rendered, at)[..3],
                    colour[..3],
                    "tile {index} face {face}"
                );
                assert_eq!(
                    rendered.pick.hits.first().map(|hit| hit.id),
                    PickId::from_index(index * faces + face),
                    "tile {index} face {face}"
                );
            }
        }

        assert_eq!(renderer.mesh_slabs(), 1);
    }
}

#[test]
fn a_far_placed_mesh_and_silhouette_draw_as_fresh_ones_once_the_eye_moves_within_reach() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let far = Point3::new(4.0e6, -3.0e6, 2.0e5);
    let mesh = Arc::new(cylinder(10.0, 40.0, 24));
    let placement = RigidTransform::translation(far - Point3::ZERO);

    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::clone(&mesh),
            faces: vec![FaceStyle {
                color: Color::from_rgb8(120, 120, 120),
                pick: PickId::from_index(0),
                finish: None,
            }]
            .into(),
            placement,
        }],
        silhouettes: vec![Silhouette {
            placement,
            ..silhouetted(&mesh, false).silhouettes[0].clone()
        }],
        ..Scene::default()
    };
    let view_at = |target: Point3| {
        View::new(
            Viewpoint::looking_from(Vector3::new(0.0, -0.3, 1.0), target, 120.0).unwrap(),
            f64::from(SIZE),
            f64::from(SIZE),
        )
    };
    let start = view_at(far);
    let moved = view_at(far + Vector3::new(7.25, 3.5, 0.0));
    let on_mesh = moved.project(far).unwrap();
    let mut renderer = viewport_renderer(&device, 4);

    render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&start, &scene, on_mesh),
    );

    let anchor = renderer.anchor();
    let cached = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&moved, &scene, on_mesh),
    );
    let fresh = render(&device, &queue, &moved, &scene, on_mesh);

    assert_eq!(renderer.anchor(), anchor);
    assert_ne!(anchor, Some(moved.eye()));
    assert!(differing_pixels(&cached, &fresh) <= 2);
    assert_eq!(cached.pick, fresh.pick);
    assert_eq!(cached.pick.hits[0].id, PickId::from_index(0).unwrap());
}

#[test]
fn a_mesh_moved_to_another_style_or_also_drawn_see_through_draws_at_once_without_uploading_again() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let green = Color::from_rgb8(40, 200, 40);
    let shaded = styled_box(green, 10);
    let opaque = Scene {
        meshes: vec![shaded.clone()],
        ..Scene::default()
    };
    let flat = Scene {
        flat_meshes: vec![shaded.clone()],
        ..Scene::default()
    };

    let see_through = Scene {
        translucent_meshes: vec![MeshInstance {
            faces: shaded
                .faces
                .iter()
                .map(|style| FaceStyle {
                    color: style.color.with_alpha(0.5),
                    ..*style
                })
                .collect(),
            ..shaded.clone()
        }],
        ..flat.clone()
    };
    let view = looking_down(150.0, f64::from(SIZE), f64::from(SIZE));
    let on_top = view.project(Point3::new(0.0, 10.0, 20.0)).unwrap();
    let mut renderer = viewport_renderer(&device, 4);

    renderer.set_mesh_upload_bytes(200);

    let mut draw = |scene: &Scene| {
        let rendered = render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&view, scene, on_top),
        );
        (rendered, renderer.is_uploading())
    };

    let mut frames = 1;

    while draw(&opaque).1 {
        frames += 1;

        assert!(frames < 20);
    }

    let (moved, moved_uploading) = draw(&flat);
    let (both, both_uploading) = draw(&see_through);

    assert!(frames >= 3, "{frames}");
    assert!(!moved_uploading);
    assert_eq!(pixel(&moved, on_top)[..3], [40, 200, 40]);
    assert_eq!(moved.pick.hits[0].id, PickId::from_index(14).unwrap());
    assert!(!both_uploading);
    assert_eq!(both.pick.hits[0].id, PickId::from_index(14).unwrap());
}

fn drawn_again_once(
    renderer: &mut ViewportRenderer,
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    frame: &ViewportFrame<'_>,
    before: &Rendered,
    fresh: &Rendered,
) -> Rendered {
    let passes = renderer.work().view_passes;

    let drawn = render_with(renderer, device, queue, frame);
    let drawn_passes = renderer.work().view_passes;
    let copied = render_with(renderer, device, queue, frame);

    assert_eq!(drawn_passes, passes + 1);
    assert_eq!(renderer.work().view_passes, drawn_passes);
    assert!(differing_pixels(&drawn, before) > 0);
    assert_eq!(differing_pixels(&drawn, fresh), 0);
    assert_eq!(copied.pixels, drawn.pixels);
    assert_eq!(copied.pick, drawn.pick);
    drawn
}

#[test]
fn an_unchanged_frame_copies_the_kept_view_and_every_change_draws_it_again() {
    let Some((device, queue)) = gpu() else {
        return;
    };

    let gpu = (&device, &queue);
    let viewpoint =
        Viewpoint::looking_from(Vector3::new(0.4, -0.7, 1.0), Point3::ZERO, 160.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let middle = DVec2::splat(f64::from(SIZE) / 2.0);
    let shown = Scene {
        meshes: vec![styled_box(Color::from_rgb8(40, 200, 40), 10)],
        ..scene()
    };
    let mut restyled = shown.clone();

    Arc::make_mut(&mut restyled.meshes[0].faces)[4].color = Color::from_rgb8(230, 160, 30);

    let mut overlaid = restyled.clone();

    overlaid.batches.push(Arc::new(Batch {
        lines: vec![Line {
            start: Point3::new(-30.0, -30.0, 25.0),
            end: Point3::new(30.0, 30.0, 25.0),
            color: Color::from_rgb8(30, 120, 250),
            width: 4.0,
            layer: Layer::Front,
            pick: None,
            stroke: Stroke::Solid,
        }],
        ..Batch::default()
    }));

    let mut sectioned = overlaid.clone();

    sectioned.section = vec![SectionPlane {
        plane: Plane::new(Point3::new(10.0, 0.0, 0.0), Vector3::X).unwrap(),
        cut_face: CutFace::Hatched,
    }];

    let mut gridded = sectioned.clone();

    gridded.grid = Some(Grid {
        plane: Plane::XY,
        color: Color::from_rgb8(255, 255, 255),
    });

    let rect = ViewportRect {
        x: 30.0,
        y: 20.0,
        width: 150.0,
        height: 170.0,
    };
    let inset_view = View::new(viewpoint, f64::from(rect.width), f64::from(rect.height));

    let inset = |scene| ViewportFrame {
        rect,
        pick_at: Some(DVec2::new(75.0, 85.0)),
        ..full_frame(&inset_view, scene, middle)
    };
    let doubled = |scene| ViewportFrame {
        pixels_per_point: 2.0,
        ..inset(scene)
    };
    let fresh = |samples, shading, frame: &ViewportFrame<'_>| {
        let mut fresh = viewport_renderer(&device, samples);

        fresh.set_shading(shading);
        render_with(&mut fresh, &device, &queue, frame)
    };
    let mut renderer = viewport_renderer(&device, 4);

    renderer.set_shading(Shading::Standard);

    let first = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&view, &shown, middle),
    );
    let copied = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&view, &shown, middle),
    );

    assert_eq!(renderer.work().view_passes, 1);
    assert_eq!(copied.pixels, first.pixels);
    assert_eq!(copied.pick, first.pick);
    assert_eq!(
        copied.pick.hits.first().map(|hit| hit.id),
        PickId::from_index(14)
    );

    let mut last = copied;

    for scene in [&restyled, &overlaid, &sectioned, &gridded] {
        let frame = full_frame(&view, scene, middle);
        let expected = fresh(4, Shading::Standard, &frame);

        last = drawn_again_once(&mut renderer, gpu, &frame, &last, &expected);
    }

    for frame in [inset(&gridded), doubled(&gridded)] {
        let expected = fresh(4, Shading::Standard, &frame);

        last = drawn_again_once(&mut renderer, gpu, &frame, &last, &expected);
    }

    renderer.set_shading(Shading::Enhanced);

    let expected = fresh(4, Shading::Enhanced, &doubled(&gridded));

    last = drawn_again_once(&mut renderer, gpu, &doubled(&gridded), &last, &expected);
    renderer.set_sample_count(&device, 1);

    let expected = fresh(1, Shading::Enhanced, &doubled(&gridded));

    last = drawn_again_once(&mut renderer, gpu, &doubled(&gridded), &last, &expected);

    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("never submitted"),
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let mut unsubmitted = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

    renderer.draw(
        &device,
        &queue,
        &mut unsubmitted,
        &SurfaceTarget {
            view: &target.create_view(&wgpu::TextureViewDescriptor::default()),
            width: SIZE,
            height: SIZE,
        },
        Some(&ViewportFrame {
            pick_at: None,
            ..doubled(&shown)
        }),
    );
    drop(unsubmitted);
    renderer.abandon_unsubmitted();

    let expected = fresh(1, Shading::Enhanced, &doubled(&shown));

    drawn_again_once(&mut renderer, gpu, &doubled(&shown), &last, &expected);
}

fn sphere_mesh(radius: f64, around: u32) -> ShadedMesh {
    let up = around / 2;
    let mut points = Vec::new();
    let mut triangles = Vec::new();

    for ring in 0..=up {
        let polar = std::f64::consts::PI * f64::from(ring) / f64::from(up);

        for step in 0..=around {
            let azimuth = std::f64::consts::TAU * f64::from(step) / f64::from(around);
            let normal = Vector3::new(
                polar.sin() * azimuth.cos(),
                polar.sin() * azimuth.sin(),
                polar.cos(),
            );

            points.push(MeshPoint {
                position: Point3::ZERO + normal * radius,
                normal,
            });
        }
    }

    let row = around + 1;

    for ring in 0..up {
        for step in 0..around {
            let corner = ring * row + step;

            triangles.push([corner, corner + row, corner + 1]);
            triangles.push([corner + 1, corner + row, corner + row + 1]);
        }
    }
    ShadedMesh::new([MeshFace { points, triangles }])
}

const SHADED_BEFORE_FINISHES: [[[u8; 4]; 3]; 2] = [
    [
        [142, 153, 170, 255],
        [114, 123, 137, 255],
        [67, 73, 81, 255],
    ],
    [
        [148, 159, 176, 255],
        [115, 124, 138, 255],
        [98, 106, 118, 255],
    ],
];
const POLISHED_METAL: crate::SurfaceFinish = crate::SurfaceFinish {
    metalness: 1.0,
    roughness: 0.12,
};

#[test]
fn a_metal_finish_shades_its_faces_as_metal_while_faces_without_one_shade_as_before() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let mut renderer = viewport_renderer(&device, 4);
    let cube = Arc::new(box_mesh(20.0));
    let ball = Arc::new(sphere_mesh(10.0, 32));
    let body = Color::from_rgb8(150, 162, 180);
    let brass = Color::from_rgb8(201, 164, 64);
    let cube_in = |color: Color, finish: Option<crate::SurfaceFinish>| MeshInstance {
        mesh: Arc::clone(&cube),
        faces: (0..6)
            .map(|index| FaceStyle {
                color,
                pick: PickId::from_index(10 + index),
                finish,
            })
            .collect(),
        placement: None,
    };
    let painted = |color: Color, finish: Option<crate::SurfaceFinish>| Scene {
        meshes: vec![cube_in(color, finish)],
        ..Scene::default()
    };

    let beside_metal = Scene {
        meshes: vec![
            cube_in(body, None),
            MeshInstance {
                mesh: Arc::clone(&ball),
                faces: vec![FaceStyle {
                    color: brass,
                    pick: None,
                    finish: Some(POLISHED_METAL),
                }]
                .into(),
                placement: RigidTransform::translation(Vector3::new(-30.0, 30.0, 0.0)),
            },
        ],
        ..Scene::default()
    };
    let viewpoint =
        Viewpoint::looking_from(Vector3::new(0.8, -1.0, 0.9), Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let faces = [
        Point3::new(0.0, 0.0, 20.0),
        Point3::new(0.0, -20.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
    ]
    .map(|point| view.project(point).unwrap());

    let mut shade = |shading: Shading, scene: &Scene| {
        renderer.set_shading(shading);

        let rendered = render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&view, scene, faces[0]),
        );
        (faces.map(|at| pixel(&rendered, at)), rendered.pick)
    };

    for (shading, before) in Shading::ALL.into_iter().zip(SHADED_BEFORE_FINISHES) {
        let (plain, plain_pick) = shade(shading, &painted(body, None));
        let (metal, metal_pick) = shade(shading, &painted(body, Some(POLISHED_METAL)));
        let (beside, _) = shade(shading, &beside_metal);
        let (golden, _) = shade(shading, &painted(brass, Some(POLISHED_METAL)));

        for (now, before) in plain.iter().zip(before) {
            for (now, before) in now.iter().zip(before) {
                assert!(now.abs_diff(before) <= 2, "{shading:?}: {plain:?}");
            }
        }

        assert_eq!(beside, plain, "{shading:?}");
        assert!(
            plain
                .iter()
                .zip(&metal)
                .any(|(plain, metal)| brightness(*plain).abs_diff(brightness(*metal)) > 40),
            "{shading:?}: {plain:?} {metal:?}"
        );

        for [red, _, blue, _] in golden {
            assert!(
                u16::from(red) > 2 * u16::from(blue),
                "{shading:?}: {golden:?}"
            );
        }

        assert_eq!(plain_pick.hits[0].id, metal_pick.hits[0].id);
        assert_eq!(metal_pick.hits[0].id, PickId::from_index(14).unwrap());
    }
}

fn blue_picture(z: f64, in_front: bool, pick: Option<PickId>) -> ScenePicture {
    let texture = PictureTexture::new(2, 2, [[20, 40, 230, 255]; 4].concat()).unwrap();
    ScenePicture {
        texture: Arc::new(texture),
        corners: [
            Point3::new(-30.0, -30.0, z),
            Point3::new(30.0, -30.0, z),
            Point3::new(30.0, 30.0, z),
            Point3::new(-30.0, 30.0, z),
        ],
        alpha: 1.0,
        in_front,
        pick,
    }
}

fn is_blue([red, green, blue, _]: [u8; 4]) -> bool {
    blue > 150 && red < 100 && green < 100
}

#[test]
fn a_picture_draws_behind_bodies_or_over_them_and_picks_only_where_nothing_covers_it() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let box_scene = |picture: ScenePicture| Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::new(box_mesh(10.0)),
            faces: vec![
                FaceStyle {
                    color: Color::from_rgb8(40, 200, 40),
                    pick: PickId::from_index(7),
                    finish: None,
                };
                6
            ]
            .into(),
            placement: None,
        }],
        batches: vec![Arc::new(Batch {
            lines: vec![Line {
                start: Point3::new(-25.0, 20.0, 0.0),
                end: Point3::new(25.0, 20.0, 0.0),
                color: LINE_COLOR,
                width: 3.0,
                layer: Layer::Model,
                pick: PickId::from_index(1),
                stroke: Stroke::Solid,
            }],
            ..Batch::default()
        })],
        pictures: vec![picture],
        ..Scene::default()
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let on_the_box = view.project(Point3::new(0.0, 0.0, 10.0)).unwrap();
    let beside_the_box = view.project(Point3::new(20.0, -20.0, 0.0)).unwrap();
    let on_the_line = view.project(Point3::new(-20.0, 20.0, 0.0)).unwrap();
    let picture_id = PickId::from_index(3);

    let behind = box_scene(blue_picture(0.0, false, picture_id));
    let rendered = render(&device, &queue, &view, &behind, beside_the_box);

    assert!(is_blue(pixel(&rendered, beside_the_box)));
    assert!(!is_blue(pixel(&rendered, on_the_box)));
    assert!(is_line_red(pixel(&rendered, on_the_line)));
    assert_eq!(rendered.pick.hits[0].id, picture_id.unwrap());

    let rendered = render(&device, &queue, &view, &behind, on_the_box);

    assert_eq!(rendered.pick.hits[0].id, PickId::from_index(7).unwrap());

    let over = box_scene(blue_picture(0.0, true, None));
    let rendered = render(&device, &queue, &view, &over, on_the_box);

    assert!(is_blue(pixel(&rendered, on_the_box)));
    assert!(is_line_red(pixel(&rendered, on_the_line)));

    let rendered = render(&device, &queue, &view, &over, beside_the_box);

    assert!(
        rendered
            .pick
            .hits
            .iter()
            .all(|hit| hit.id != PickId::from_index(3).unwrap())
    );
}

struct Outline(Vec<Point3>);

impl PolylineSource for Outline {
    fn polyline(&self, index: usize) -> &[u32] {
        const POLYLINES: [&[u32]; 2] = [&[0, 1, 2], &[2, 3, 0]];
        POLYLINES.get(index).copied().unwrap_or_default()
    }

    fn point(&self, index: u32) -> Option<Point3> {
        self.0.get(index as usize).copied()
    }
}

#[test]
fn a_run_over_shared_polylines_draws_and_picks_as_the_lines_it_stands_for() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 100.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let run = PolylineRun {
        source: Arc::new(Outline(vec![
            Point3::new(-25.0, -20.0, 0.0),
            Point3::new(15.0, -20.0, 0.0),
            Point3::new(15.0, 20.0, 0.0),
            Point3::new(-25.0, 20.0, 0.0),
        ])),
        placement: RigidTransform::translation(Vector3::new(5.0, 0.0, 0.0)),
        layer: Layer::Model,
        polylines: vec![
            RunPolyline {
                polyline: 0,
                color: LINE_COLOR,
                width: 3.0,
                pick: PickId::from_index(0),
                stroke: StrokeKind::Solid,
            },
            RunPolyline {
                polyline: 1,
                color: Color::from_rgb8(20, 250, 20),
                width: 5.0,
                pick: PickId::from_index(1),
                stroke: StrokeKind::Dashed,
            },
        ],
    };
    let lines: Vec<Line> = run.lines().collect();
    let of = |batch: Batch| Scene {
        batches: vec![Arc::new(batch)],
        ..Scene::default()
    };

    let from_run = of(Batch {
        runs: vec![run],
        ..Batch::default()
    });
    let from_lines = of(Batch {
        lines,
        ..Batch::default()
    });
    let corner = view.project(Point3::new(20.0, 20.0, 0.0)).unwrap();

    let drawn_run = render(&device, &queue, &view, &from_run, corner);
    let drawn_lines = render(&device, &queue, &view, &from_lines, corner);

    assert_eq!(from_run.lines().count(), 4);
    assert!(drawn_run.pixels == drawn_lines.pixels);
    assert_eq!(drawn_run.pick, drawn_lines.pick);
    assert!(!drawn_run.pick.hits.is_empty());
    assert!(pixel(&drawn_run, corner)[1] > 128);
}

const MATTE: crate::SurfaceFinish = crate::SurfaceFinish {
    metalness: 0.0,
    roughness: 0.8,
};

fn lit_by(azimuth: f64, elevation: f64) -> crate::Lighting {
    crate::Lighting {
        direction: crate::LightDirection::Model { azimuth, elevation },
        colour: [1.0; 3],
        strength: 3.0,
        environment: 0.0,
        exposure: 0.0,
        shadows: false,
        bounce: 0.0,
        occlusion: 0.0,
        surroundings: crate::Surroundings::default(),
    }
}

fn finished_mesh(
    mesh: &Arc<ShadedMesh>,
    color: Color,
    finish: crate::SurfaceFinish,
    placement: Option<RigidTransform>,
) -> MeshInstance {
    MeshInstance {
        mesh: Arc::clone(mesh),
        faces: (0..mesh.face_count())
            .map(|_| FaceStyle {
                color,
                pick: None,
                finish: Some(finish),
            })
            .collect(),
        placement,
    }
}

fn rendered_pixels(scene: &Scene, view: &View, at: &[Point3]) -> Option<Vec<[u8; 4]>> {
    let (device, queue) = gpu()?;
    let mut renderer = viewport_renderer(&device, 4);
    let spots: Vec<DVec2> = at
        .iter()
        .map(|point| view.project(*point).unwrap())
        .collect();

    let rendered = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(view, scene, spots[0]),
    );
    Some(spots.iter().map(|spot| pixel(&rendered, *spot)).collect())
}

fn oblique_view(distance: f64) -> View {
    let viewpoint =
        Viewpoint::looking_from(Vector3::new(0.8, -1.0, 0.9), Point3::ZERO, distance).unwrap();
    View::new(viewpoint, f64::from(SIZE), f64::from(SIZE))
}

#[test]
fn rendered_lighting_lights_faces_toward_the_light_and_the_environment_fills_those_turned_away() {
    let cube = Arc::new(box_mesh(20.0));
    let grey = Color::from_rgb8(180, 180, 180);
    let view = oblique_view(150.0);
    let faces = [
        Point3::new(0.0, 0.0, 20.0),
        Point3::new(0.0, -20.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
    ];

    let scene_lit = |lighting: crate::Lighting| Scene {
        meshes: vec![finished_mesh(&cube, grey, MATTE, None)],
        lighting: Some(lighting),
        ..Scene::default()
    };

    let Some(overhead) = rendered_pixels(
        &scene_lit(lit_by(0.0, std::f64::consts::FRAC_PI_2)),
        &view,
        &faces,
    ) else {
        return;
    };
    let surrounded = rendered_pixels(
        &scene_lit(crate::Lighting {
            environment: 1.0,
            ..lit_by(0.0, std::f64::consts::FRAC_PI_2)
        }),
        &view,
        &faces,
    )
    .unwrap();

    assert!(brightness(overhead[0]) > 400, "{overhead:?}");
    assert!(brightness(overhead[1]) < 20, "{overhead:?}");
    assert!(brightness(overhead[2]) < 20, "{overhead:?}");
    assert!(
        brightness(surrounded[1]) > brightness(overhead[1]) + 60,
        "{surrounded:?}"
    );
    assert!(
        brightness(surrounded[0]) >= brightness(overhead[0]),
        "{surrounded:?}"
    );
}

#[test]
fn a_body_in_the_lights_path_shadows_the_floor_behind_it_only_while_shadows_are_on() {
    let floor = Arc::new(quad_mesh(0.0, 60.0));
    let cube = Arc::new(box_mesh(10.0));
    let white = Color::from_rgb8(220, 220, 220);
    let raised = RigidTransform::translation(Vector3::new(0.0, 0.0, 20.0));
    let view = oblique_view(220.0);
    let spots = [Point3::new(-20.0, 0.0, 0.0), Point3::new(30.0, 0.0, 0.0)];

    let scene_with = |shadows: bool| Scene {
        meshes: vec![
            finished_mesh(&floor, white, MATTE, None),
            finished_mesh(&cube, white, MATTE, raised),
        ],
        lighting: Some(crate::Lighting {
            shadows,
            environment: 0.2,
            ..lit_by(0.0, std::f64::consts::FRAC_PI_4)
        }),
        ..Scene::default()
    };

    let Some(shadowed) = rendered_pixels(&scene_with(true), &view, &spots) else {
        return;
    };
    let unshadowed = rendered_pixels(&scene_with(false), &view, &spots).unwrap();

    assert!(
        brightness(shadowed[0]) + 150 < brightness(shadowed[1]),
        "{shadowed:?}"
    );
    assert!(
        brightness(unshadowed[0]).abs_diff(brightness(unshadowed[1])) < 30,
        "{unshadowed:?}"
    );
    assert!(
        brightness(shadowed[1]).abs_diff(brightness(unshadowed[1])) < 10,
        "{shadowed:?} {unshadowed:?}"
    );
}

#[test]
fn light_bounced_off_a_red_wall_tints_the_white_floor_beside_it() {
    let floor = Arc::new(quad_mesh(0.0, 60.0));
    let cube = Arc::new(box_mesh(10.0));
    let white = Color::from_rgb8(220, 220, 220);
    let red = Color::from_rgb8(220, 30, 30);
    let wall = RigidTransform::translation(Vector3::new(-20.0, 0.0, 10.0));
    let view = oblique_view(220.0);
    let spots = [Point3::new(-6.0, -2.0, 0.0)];

    let scene_with = |bounce: f32| Scene {
        meshes: vec![
            finished_mesh(&floor, white, MATTE, None),
            finished_mesh(&cube, red, MATTE, wall),
        ],
        lighting: Some(crate::Lighting {
            shadows: true,
            bounce,
            environment: 0.2,
            ..lit_by(0.0, std::f64::consts::FRAC_PI_4)
        }),
        ..Scene::default()
    };
    let warmth = |[red, _, blue, _]: [u8; 4]| i32::from(red) - i32::from(blue);

    let Some(plain) = rendered_pixels(&scene_with(0.0), &view, &spots) else {
        return;
    };
    let bounced = rendered_pixels(&scene_with(2.0), &view, &spots).unwrap();

    assert!(warmth(plain[0]).abs() < 15, "{plain:?}");
    assert!(
        warmth(bounced[0]) > warmth(plain[0]) + 10,
        "{plain:?} {bounced:?}"
    );
    assert!(
        brightness(bounced[0]) > brightness(plain[0]),
        "{plain:?} {bounced:?}"
    );
}

#[test]
fn a_thin_wall_between_a_red_wall_and_the_floor_stops_the_light_it_would_bounce_there() {
    let floor = Arc::new(quad_mesh(0.0, 60.0));
    let cube = Arc::new(box_mesh(10.0));
    let panel = Arc::new(cuboid_mesh(Vector3::new(0.25, 30.0, 3.0)));
    let white = Color::from_rgb8(220, 220, 220);
    let red = Color::from_rgb8(220, 30, 30);
    let dark = Color::from_rgb8(20, 20, 20);
    let wall = RigidTransform::translation(Vector3::new(-20.0, 0.0, 10.0));
    let between = RigidTransform::translation(Vector3::new(-8.0, 0.0, 3.0));
    let view = oblique_view(220.0);
    let spots = [Point3::new(-6.0, -2.0, 0.0)];

    let scene_with = |bounce: f32, thin_wall: bool| Scene {
        meshes: [
            Some(finished_mesh(&floor, white, MATTE, None)),
            Some(finished_mesh(&cube, red, MATTE, wall)),
            thin_wall.then(|| finished_mesh(&panel, dark, MATTE, between)),
        ]
        .into_iter()
        .flatten()
        .collect(),
        lighting: Some(crate::Lighting {
            shadows: true,
            bounce,
            environment: 0.2,
            ..lit_by(0.0, std::f64::consts::FRAC_PI_3)
        }),
        ..Scene::default()
    };
    let warmth = |[red, _, blue, _]: [u8; 4]| i32::from(red) - i32::from(blue);

    let tint = |thin_wall: bool| {
        let plain = rendered_pixels(&scene_with(0.0, thin_wall), &view, &spots)?;
        let bounced = rendered_pixels(&scene_with(4.0, thin_wall), &view, &spots)?;
        Some((warmth(bounced[0]) - warmth(plain[0]), plain, bounced))
    };

    let Some((open, open_plain, open_bounced)) = tint(false) else {
        return;
    };
    let (walled, walled_plain, walled_bounced) = tint(true).unwrap();

    assert!(open > 10, "{open_plain:?} {open_bounced:?}");
    assert!(
        walled * 2 < open,
        "{open_plain:?} {open_bounced:?} {walled_plain:?} {walled_bounced:?}"
    );
}

#[test]
fn a_wall_the_sun_does_not_light_still_stops_the_light_it_would_bounce_there() {
    let floor = Arc::new(quad_mesh(0.0, 60.0));
    let cube = Arc::new(box_mesh(10.0));
    let panel = Arc::new(cuboid_mesh(Vector3::new(0.25, 30.0, 5.5)));
    let canopy = Arc::new(cuboid_mesh(Vector3::new(8.0, 20.0, 0.3)));
    let white = Color::from_rgb8(220, 220, 220);
    let red = Color::from_rgb8(220, 30, 30);
    let dark = Color::from_rgb8(20, 20, 20);
    let wall = RigidTransform::translation(Vector3::new(-20.0, 0.0, 10.0));
    let between = RigidTransform::translation(Vector3::new(-8.0, 0.0, 5.5));
    let above = RigidTransform::translation(Vector3::new(17.23, 0.0, 42.6));
    let view = oblique_view(220.0);
    let spots = [Point3::new(-6.0, -2.0, 0.0)];

    let scene_with = |bounce: f32, shaded_wall: bool| Scene {
        meshes: [
            Some(finished_mesh(&floor, white, MATTE, None)),
            Some(finished_mesh(&cube, red, MATTE, wall)),
            Some(finished_mesh(&canopy, white, MATTE, above)),
            shaded_wall.then(|| finished_mesh(&panel, dark, MATTE, between)),
        ]
        .into_iter()
        .flatten()
        .collect(),
        lighting: Some(crate::Lighting {
            shadows: true,
            bounce,
            environment: 0.2,
            ..lit_by(0.0, std::f64::consts::FRAC_PI_3)
        }),
        ..Scene::default()
    };
    let warmth = |[red, _, blue, _]: [u8; 4]| i32::from(red) - i32::from(blue);

    let tint = |shaded_wall: bool| {
        let plain = rendered_pixels(&scene_with(0.0, shaded_wall), &view, &spots)?;
        let bounced = rendered_pixels(&scene_with(4.0, shaded_wall), &view, &spots)?;
        Some((warmth(bounced[0]) - warmth(plain[0]), plain, bounced))
    };

    let Some((open, open_plain, open_bounced)) = tint(false) else {
        return;
    };
    let (walled, walled_plain, walled_bounced) = tint(true).unwrap();

    assert!(open > 10, "{open_plain:?} {open_bounced:?}");
    assert!(
        walled * 2 < open,
        "{open_plain:?} {open_bounced:?} {walled_plain:?} {walled_bounced:?}"
    );
}

fn upright_quad_mesh(y: f64, half_width: f64, height: f64) -> ShadedMesh {
    let corner = |x: f64, z: f64| MeshPoint {
        position: Point3::new(x * half_width, y, z * height),
        normal: Vector3::Y,
    };
    ShadedMesh::new([MeshFace {
        points: vec![
            corner(-1.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    }])
}

#[test]
fn a_wall_edge_on_to_the_sun_still_stops_the_light_it_would_bounce_there() {
    let floor = Arc::new(quad_mesh(0.0, 60.0));
    let source = Arc::new(cuboid_mesh(Vector3::new(10.0, 4.0, 10.0)));
    let screen = Arc::new(upright_quad_mesh(-0.5, 30.0, 18.0));
    let white = Color::from_rgb8(220, 220, 220);
    let red = Color::from_rgb8(220, 30, 30);
    let dark = Color::from_rgb8(20, 20, 20);
    let wall = RigidTransform::translation(Vector3::new(-20.0, 4.0, 10.0));
    let view = oblique_view(220.0);
    let spots = [Point3::new(-6.0, -2.0, 0.0)];

    let scene_with = |bounce: f32, screened: bool| Scene {
        meshes: [
            Some(finished_mesh(&floor, white, MATTE, None)),
            Some(finished_mesh(&source, red, MATTE, wall)),
            screened.then(|| finished_mesh(&screen, dark, MATTE, None)),
        ]
        .into_iter()
        .flatten()
        .collect(),
        lighting: Some(crate::Lighting {
            shadows: true,
            bounce,
            environment: 0.2,
            ..lit_by(0.0, std::f64::consts::FRAC_PI_3)
        }),
        ..Scene::default()
    };
    let warmth = |[red, _, blue, _]: [u8; 4]| i32::from(red) - i32::from(blue);

    let tint = |screened: bool| {
        let plain = rendered_pixels(&scene_with(0.0, screened), &view, &spots)?;
        let bounced = rendered_pixels(&scene_with(4.0, screened), &view, &spots)?;
        Some((warmth(bounced[0]) - warmth(plain[0]), plain, bounced))
    };

    let Some((open, open_plain, open_bounced)) = tint(false) else {
        return;
    };
    let (screened, screened_plain, screened_bounced) = tint(true).unwrap();

    assert!(open > 10, "{open_plain:?} {open_bounced:?}");
    assert!(
        screened * 2 < open,
        "{open_plain:?} {open_bounced:?} {screened_plain:?} {screened_bounced:?}"
    );
}

fn leaning_sheet_mesh(along: Vector3, half_width: f64, length: f64) -> ShadedMesh {
    let normal = along.cross(Vector3::Y).normalize_or(Vector3::X);
    let corner = |across: f64, reach: f64| MeshPoint {
        position: Point3::ZERO + Vector3::Y * (across * half_width) + along * (reach * length),
        normal,
    };
    ShadedMesh::new([MeshFace {
        points: vec![
            corner(-1.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    }])
}

#[test]
fn a_wall_edge_on_to_the_sun_and_the_cross_light_still_stops_the_light_it_would_bounce_there() {
    let sun = Vector3::new(0.5, 0.0, 0.75_f64.sqrt());
    let floor = Arc::new(quad_mesh(0.0, 60.0));
    let source = Arc::new(cuboid_mesh(Vector3::new(10.0, 4.0, 10.0)));
    let sheet = Arc::new(leaning_sheet_mesh(sun, 30.0, 18.0));
    let white = Color::from_rgb8(220, 220, 220);
    let red = Color::from_rgb8(220, 30, 30);
    let dark = Color::from_rgb8(20, 20, 20);
    let wall = RigidTransform::translation(Vector3::new(-20.0, 4.0, 10.0));
    let leaning = RigidTransform::translation(Vector3::new(-9.44, 0.0, 0.0));
    let view = oblique_view(220.0);
    let spots = [Point3::new(-6.0, -2.0, 0.0)];

    let scene_with = |bounce: f32, screened: bool| Scene {
        meshes: [
            Some(finished_mesh(&floor, white, MATTE, None)),
            Some(finished_mesh(&source, red, MATTE, wall)),
            screened.then(|| finished_mesh(&sheet, dark, MATTE, leaning)),
        ]
        .into_iter()
        .flatten()
        .collect(),
        lighting: Some(crate::Lighting {
            shadows: true,
            bounce,
            environment: 0.2,
            ..lit_by(0.0, std::f64::consts::FRAC_PI_3)
        }),
        ..Scene::default()
    };
    let warmth = |[red, _, blue, _]: [u8; 4]| i32::from(red) - i32::from(blue);

    let tint = |screened: bool| {
        let plain = rendered_pixels(&scene_with(0.0, screened), &view, &spots)?;
        let bounced = rendered_pixels(&scene_with(4.0, screened), &view, &spots)?;
        Some((warmth(bounced[0]) - warmth(plain[0]), plain, bounced))
    };

    let Some((open, open_plain, open_bounced)) = tint(false) else {
        return;
    };
    let (screened, screened_plain, screened_bounced) = tint(true).unwrap();

    assert!(open > 10, "{open_plain:?} {open_bounced:?}");
    assert!(
        screened * 2 < open,
        "{open_plain:?} {open_bounced:?} {screened_plain:?} {screened_bounced:?}"
    );
}

#[test]
fn the_visible_floor_bounces_light_onto_the_foot_of_a_body_and_not_while_it_is_hidden() {
    let cube = Arc::new(box_mesh(10.0));
    let white = Color::from_rgb8(220, 220, 220);
    let raised = RigidTransform::translation(Vector3::new(0.0, 0.0, 10.0));
    let view = oblique_view(220.0);
    let spots = [Point3::new(0.0, -10.0, 2.0)];

    let scene_with = |bounce: f32, floor: bool| Scene {
        meshes: vec![finished_mesh(&cube, white, MATTE, raised)],
        lighting: Some(crate::Lighting {
            shadows: true,
            bounce,
            environment: 0.2,
            surroundings: crate::Surroundings {
                backdrop: None,
                floor,
            },
            ..lit_by(0.0, std::f64::consts::FRAC_PI_3)
        }),
        ..Scene::default()
    };

    let Some(hidden) = rendered_pixels(&scene_with(4.0, false), &view, &spots) else {
        return;
    };
    let shown = rendered_pixels(&scene_with(4.0, true), &view, &spots).unwrap();
    let shown_without_bounce = rendered_pixels(&scene_with(0.0, true), &view, &spots).unwrap();

    assert!(
        brightness(shown[0]) > brightness(hidden[0]) + 20,
        "{hidden:?} {shown:?}"
    );
    assert!(
        brightness(shown[0]) > brightness(shown_without_bounce[0]) + 20,
        "{shown_without_bounce:?} {shown:?}"
    );
}

#[test]
fn the_visible_floor_occludes_the_sky_for_the_foot_of_a_body_and_not_while_it_is_hidden() {
    let cube = Arc::new(box_mesh(10.0));
    let white = Color::from_rgb8(220, 220, 220);
    let raised = RigidTransform::translation(Vector3::new(0.0, 0.0, 10.0));
    let view = oblique_view(220.0);
    let spots = [Point3::new(0.0, -10.0, 0.5), Point3::new(0.0, -10.0, 18.0)];

    let scene_with = |floor: bool| Scene {
        meshes: vec![finished_mesh(&cube, white, MATTE, raised)],
        lighting: Some(crate::Lighting {
            strength: 0.0,
            occlusion: 1.0,
            environment: 1.0,
            surroundings: crate::Surroundings {
                backdrop: None,
                floor,
            },
            ..lit_by(0.0, std::f64::consts::FRAC_PI_3)
        }),
        ..Scene::default()
    };

    let Some(hidden) = rendered_pixels(&scene_with(false), &view, &spots) else {
        return;
    };
    let shown = rendered_pixels(&scene_with(true), &view, &spots).unwrap();

    assert!(
        brightness(shown[0]) + 20 < brightness(hidden[0]),
        "{hidden:?} {shown:?}"
    );
    assert!(
        brightness(shown[1]).abs_diff(brightness(hidden[1])) < 15,
        "{hidden:?} {shown:?}"
    );
}

#[test]
fn the_visible_floor_is_darker_beside_a_body_standing_on_it_only_under_occlusion() {
    let cube = Arc::new(box_mesh(20.0));
    let white = Color::from_rgb8(220, 220, 220);
    let raised = RigidTransform::translation(Vector3::new(0.0, 0.0, 20.0));
    let view = oblique_view(300.0);
    let spots = [Point3::new(0.0, -20.6, 0.0), Point3::new(0.0, -70.0, 0.0)];

    let scene_with = |occlusion: f32| Scene {
        meshes: vec![finished_mesh(&cube, white, MATTE, raised)],
        lighting: Some(crate::Lighting {
            occlusion,
            environment: 1.0,
            surroundings: crate::Surroundings {
                backdrop: None,
                floor: true,
            },
            ..lit_by(0.0, std::f64::consts::FRAC_PI_3)
        }),
        ..Scene::default()
    };

    let Some(open) = rendered_pixels(&scene_with(0.0), &view, &spots) else {
        return;
    };
    let occluded = rendered_pixels(&scene_with(1.0), &view, &spots).unwrap();

    assert!(
        brightness(occluded[0]) + 8 < brightness(open[0]),
        "{open:?} {occluded:?}"
    );
    assert!(
        brightness(occluded[1]) + 4 > brightness(open[1]),
        "{open:?} {occluded:?}"
    );
    assert!(
        brightness(occluded[0]) + 8 < brightness(occluded[1]),
        "{occluded:?}"
    );
}

#[test]
fn a_metal_renders_apart_from_a_dielectric_of_its_colour_and_exposure_brightens_both() {
    let cube = Arc::new(box_mesh(20.0));
    let steel = Color::from_rgb8(150, 155, 160);
    let view = oblique_view(150.0);
    let faces = [
        Point3::new(0.0, 0.0, 20.0),
        Point3::new(0.0, -20.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
    ];
    let metal = crate::SurfaceFinish {
        metalness: 1.0,
        roughness: 0.3,
    };

    let scene_of = |finish: crate::SurfaceFinish, exposure: f32| Scene {
        meshes: vec![finished_mesh(&cube, steel, finish, None)],
        lighting: Some(crate::Lighting {
            environment: 1.0,
            exposure,
            ..lit_by(-0.6, 0.8)
        }),
        ..Scene::default()
    };

    let Some(dielectric) = rendered_pixels(&scene_of(MATTE, 0.0), &view, &faces) else {
        return;
    };
    let metallic = rendered_pixels(&scene_of(metal, 0.0), &view, &faces).unwrap();
    let brighter = rendered_pixels(&scene_of(MATTE, 1.0), &view, &faces).unwrap();

    assert!(
        dielectric
            .iter()
            .zip(&metallic)
            .any(|(plain, metal)| brightness(*plain).abs_diff(brightness(*metal)) > 40),
        "{dielectric:?} {metallic:?}"
    );

    for (before, after) in dielectric.iter().zip(&brighter) {
        assert!(
            brightness(*after) > brightness(*before),
            "{dielectric:?} {brighter:?}"
        );
    }
}

#[test]
fn ambient_occlusion_darkens_the_floor_in_an_inside_corner_and_leaves_open_floor_alone() {
    let view = oblique_view(200.0);
    let spots = [INSIDE_CORNER, Point3::new(40.0, -40.0, 0.0)];

    let Some(open) = rendered_pixels(&occluded_corner_scene(0.0), &view, &spots) else {
        return;
    };
    let occluded = rendered_pixels(&occluded_corner_scene(1.0), &view, &spots).unwrap();

    assert!(
        brightness(occluded[0]) + 30 < brightness(open[0]),
        "{open:?} {occluded:?}"
    );
    assert!(
        brightness(occluded[1]).abs_diff(brightness(open[1])) < 12,
        "{open:?} {occluded:?}"
    );
}

const INSIDE_CORNER: Point3 = Point3::new(1.5, 1.0, 0.0);

fn occluded_corner_scene(occlusion: f32) -> Scene {
    let floor = Arc::new(quad_mesh(0.0, 60.0));
    let cube = Arc::new(box_mesh(15.0));
    let white = Color::from_rgb8(220, 220, 220);
    let standing = RigidTransform::translation(Vector3::new(-15.0, 15.0, 15.0));
    Scene {
        meshes: vec![
            finished_mesh(&floor, white, MATTE, None),
            finished_mesh(&cube, white, MATTE, standing),
        ],
        lighting: Some(crate::Lighting {
            strength: 0.0,
            environment: 1.0,
            occlusion,
            ..lit_by(0.0, std::f64::consts::FRAC_PI_2)
        }),
        ..Scene::default()
    }
}

fn occluded_corner_image(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    size: SurfaceSize,
    occlusion: f32,
) -> (Image, bool, DVec2) {
    let viewpoint =
        Viewpoint::looking_from(Vector3::new(0.8, -1.0, 0.9), Point3::ZERO, 200.0).unwrap();
    let view = View::new(viewpoint, f64::from(size.width), f64::from(size.height));
    let corner = view.project(INSIDE_CORNER).unwrap();
    let scene = occluded_corner_scene(occlusion);

    let request = ImageRequest {
        size,
        view: &view,
        scene: &scene,
        pixels_per_point: 1.0,
        background: Background::Viewport,
    };
    let renderer = viewport_renderer(device, 4);
    let largest = device.limits().max_texture_dimension_2d;

    let bands = image::drawn_inline(
        image_gpu(device, queue),
        || renderer.image_sibling(device),
        &request,
        image::TILE_SIDE.min(largest),
    )
    .unwrap();
    let dropped = bands.occlusion_dropped();

    (bands.into_image().unwrap(), dropped, corner)
}

#[test]
fn an_image_wider_than_the_device_s_largest_texture_is_exported_with_ambient_occlusion() {
    let Some((device, queue)) = gpu_with(wgpu::Limits {
        max_texture_dimension_2d: 2048,
        ..wgpu::Limits::default()
    }) else {
        return;
    };
    let size = SurfaceSize {
        width: 2100,
        height: 200,
    };

    let (open, _, corner) = occluded_corner_image(&device, &queue, size, 0.0);
    let (occluded, dropped, _) = occluded_corner_image(&device, &queue, size, 1.0);

    assert!(!dropped);
    assert_eq!((occluded.width, occluded.height), (2100, 200));
    assert!(
        brightness(image_pixel(&occluded, corner)) + 30 < brightness(image_pixel(&open, corner)),
        "{:?} {:?}",
        image_pixel(&open, corner),
        image_pixel(&occluded, corner)
    );
}

#[test]
fn an_image_whose_ambient_occlusion_the_device_refuses_is_drawn_without_it() {
    let Some((device, queue)) = gpu_with(wgpu::Limits {
        max_texture_dimension_2d: 128,
        ..wgpu::Limits::default()
    }) else {
        return;
    };
    let size = SurfaceSize {
        width: 100,
        height: 100,
    };

    let (open, open_dropped, _) = occluded_corner_image(&device, &queue, size, 0.0);
    let (refused, dropped, _) = occluded_corner_image(&device, &queue, size, 1.0);

    assert!(!open_dropped);
    assert!(dropped);
    assert_eq!(refused, open);
}

#[test]
fn the_rendered_view_draws_a_blue_sky_and_the_ground_catches_a_body_s_shadow() {
    let cube = Arc::new(box_mesh(10.0));
    let grey = Color::from_rgb8(180, 180, 180);
    let resting = RigidTransform::translation(Vector3::new(0.0, 0.0, 10.0));
    let view = oblique_view(160.0);
    let shadow = view.project(Point3::new(-20.0, 0.0, 0.0)).unwrap();

    let scene_with = |shadows: bool| Scene {
        meshes: vec![finished_mesh(&cube, grey, MATTE, resting)],
        lighting: Some(crate::Lighting {
            shadows,
            environment: 1.0,
            ..lit_by(0.0, std::f64::consts::FRAC_PI_4)
        }),
        ..Scene::default()
    };
    let Some((device, queue)) = gpu() else {
        return;
    };

    let shot = |scene: &Scene| {
        let mut renderer = viewport_renderer(&device, 4);
        render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&view, scene, shadow),
        )
    };

    let lit = shot(&scene_with(true));
    let unshadowed = shot(&scene_with(false));
    let top = pixel(&lit, DVec2::new(5.0, 2.0));
    let bottom = pixel(&lit, DVec2::new(5.0, f64::from(SIZE) - 3.0));

    assert!(top[2] > top[0] + 60, "{top:?}");
    assert!(
        brightness(bottom) > brightness(top) + 150,
        "{top:?} {bottom:?}"
    );
    assert!(
        brightness(pixel(&lit, shadow)) + 60 < brightness(pixel(&unshadowed, shadow)),
        "{:?} {:?}",
        pixel(&lit, shadow),
        pixel(&unshadowed, shadow)
    );
}

#[test]
fn a_plain_backdrop_replaces_the_sky_with_its_colour_and_a_visible_floor_takes_the_shadow() {
    let cube = Arc::new(box_mesh(10.0));
    let grey = Color::from_rgb8(180, 180, 180);
    let resting = RigidTransform::translation(Vector3::new(0.0, 0.0, 10.0));
    let view = oblique_view(160.0);
    let shadow = view.project(Point3::new(14.0, -14.0, 0.0)).unwrap();
    let sunlit = view.project(Point3::new(26.0, -26.0, 0.0)).unwrap();
    let plain = Color::from_rgb8(200, 40, 40);

    let scene_with = |surroundings: crate::Surroundings| Scene {
        meshes: vec![finished_mesh(&cube, grey, MATTE, resting)],
        lighting: Some(crate::Lighting {
            shadows: true,
            environment: 1.0,
            surroundings,
            ..lit_by(
                3.0 * std::f64::consts::FRAC_PI_4,
                std::f64::consts::FRAC_PI_4,
            )
        }),
        ..Scene::default()
    };
    let Some((device, queue)) = gpu() else {
        return;
    };

    let shot = |scene: &Scene| {
        let mut renderer = viewport_renderer(&device, 4);
        render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&view, scene, shadow),
        )
    };
    let corner = DVec2::new(5.0, 2.0);
    let bottom = DVec2::new(5.0, f64::from(SIZE) - 3.0);

    let sky = shot(&scene_with(crate::Surroundings::default()));
    let coloured = shot(&scene_with(crate::Surroundings {
        backdrop: Some(plain),
        floor: false,
    }));
    let floored = shot(&scene_with(crate::Surroundings {
        backdrop: None,
        floor: true,
    }));
    let floored_plain = shot(&scene_with(crate::Surroundings {
        backdrop: Some(plain),
        floor: true,
    }));

    for at in [corner, bottom] {
        let seen = pixel(&coloured, at);

        assert!(
            seen[0].abs_diff(200) <= 2 && seen[1].abs_diff(40) <= 2 && seen[2].abs_diff(40) <= 2,
            "{seen:?}"
        );
    }

    assert_eq!(pixel(&coloured, shadow), pixel(&coloured, corner));

    let sky_floor = pixel(&sky, sunlit);
    let lit_floor = pixel(&floored, sunlit);
    let shaded_floor = pixel(&floored, shadow);
    let plain_floor = pixel(&floored_plain, sunlit);

    assert!(sky_floor[2] > sky_floor[0] + 20, "{sky_floor:?}");
    assert!(lit_floor[0].abs_diff(lit_floor[2]) < 25, "{lit_floor:?}");
    assert!(
        brightness(lit_floor) > brightness(shaded_floor) + 40,
        "{lit_floor:?} {shaded_floor:?}"
    );
    assert!(
        plain_floor[0].abs_diff(plain_floor[2]) < 25,
        "{plain_floor:?}"
    );
}

#[test]
fn a_visible_floor_in_an_orthographic_view_holds_the_shadow_where_the_body_projects_it() {
    let cube = Arc::new(box_mesh(10.0));
    let grey = Color::from_rgb8(180, 180, 180);
    let resting = RigidTransform::translation(Vector3::new(0.0, 0.0, 10.0));
    let view = oblique_view(160.0).with_projection(crate::Projection::Orthographic);
    let shadow = view.project(Point3::new(14.0, -14.0, 0.0)).unwrap();
    let sunlit = view.project(Point3::new(26.0, -26.0, 0.0)).unwrap();

    let scene = Scene {
        meshes: vec![finished_mesh(&cube, grey, MATTE, resting)],
        lighting: Some(crate::Lighting {
            shadows: true,
            surroundings: crate::Surroundings {
                backdrop: None,
                floor: true,
            },
            ..lit_by(
                3.0 * std::f64::consts::FRAC_PI_4,
                std::f64::consts::FRAC_PI_4,
            )
        }),
        ..Scene::default()
    };
    let Some((device, queue)) = gpu() else {
        return;
    };
    let mut renderer = viewport_renderer(&device, 4);

    let rendered = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&view, &scene, shadow),
    );

    assert!(
        brightness(pixel(&rendered, sunlit)) > brightness(pixel(&rendered, shadow)) + 40,
        "{:?} {:?}",
        pixel(&rendered, sunlit),
        pixel(&rendered, shadow)
    );
}

fn painted_environment(
    width: u32,
    paint: impl Fn(f32, f32) -> [f32; 3],
) -> Arc<crate::Environment> {
    let height = width / 2;
    let rgb = (0..height)
        .flat_map(|y| {
            let paint = &paint;
            (0..width).flat_map(move |x| {
                paint(
                    (x as f32 + 0.5) / width as f32,
                    (y as f32 + 0.5) / height as f32,
                )
            })
        })
        .collect();
    Arc::new(crate::Environment::new(width, height, rgb).unwrap())
}

fn backdrop_of(environment: &Arc<crate::Environment>, turn: f32, stops: f32) -> crate::Backdrop {
    crate::Backdrop {
        environment: Arc::clone(environment),
        turn,
        stops,
    }
}

#[test]
fn an_environment_picture_is_the_backdrop_turned_by_the_angle_given() {
    let picture = painted_environment(128, |u, v| {
        let green = if v < 0.5 { 1.0 } else { 0.05 };
        if u < 0.5 {
            [2.0, green, 0.05]
        } else {
            [0.05, green, 2.0]
        }
    });
    let looking_along_x = View::new(
        Viewpoint::looking_from(Vector3::new(-1.0, 0.0, 0.0), Point3::ZERO, 100.0).unwrap(),
        f64::from(SIZE),
        f64::from(SIZE),
    );
    let Some((device, queue)) = gpu() else {
        return;
    };

    let shot = |turn: f32| {
        let scene = Scene {
            lighting: Some(lit_by(0.0, std::f64::consts::FRAC_PI_4)),
            backdrop: Some(backdrop_of(&picture, turn, 0.0)),
            ..Scene::default()
        };
        let mut renderer = viewport_renderer(&device, 4);
        render_with(
            &mut renderer,
            &device,
            &queue,
            &full_frame(&looking_along_x, &scene, DVec2::new(100.0, 100.0)),
        )
    };
    let side = f64::from(SIZE) - 6.0;
    let high = 6.0;
    let low = side;

    let straight = shot(0.0);
    let left = pixel(&straight, DVec2::new(high, 100.0));
    let right = pixel(&straight, DVec2::new(side, 100.0));
    let above = pixel(&straight, DVec2::new(100.0, high));
    let below = pixel(&straight, DVec2::new(100.0, low));
    let quarter = shot(std::f32::consts::FRAC_PI_2);
    let turned_right = pixel(&quarter, DVec2::new(high, 100.0));
    let turned_left = pixel(&shot(-std::f32::consts::FRAC_PI_2), DVec2::new(side, 100.0));

    assert!(left[0] > left[2] + 80, "{left:?}");
    assert!(right[2] > right[0] + 80, "{right:?}");
    assert!(above[1] > below[1] + 60, "{above:?} {below:?}");
    assert!(turned_right[2] > turned_right[0] + 80, "{turned_right:?}");
    assert!(turned_left[0] > turned_left[2] + 80, "{turned_left:?}");
}

#[test]
fn an_environment_picture_lights_bodies_with_its_own_colour_and_brightness() {
    let cube = Arc::new(box_mesh(20.0));
    let grey = Color::from_rgb8(180, 180, 180);
    let view = oblique_view(150.0);
    let faces = [
        Point3::new(0.0, 0.0, 20.0),
        Point3::new(0.0, -20.0, 0.0),
        Point3::new(20.0, 0.0, 0.0),
    ];
    let red_sky = painted_environment(64, |_, _| [0.6, 0.05, 0.05]);

    let scene_with = |backdrop: Option<crate::Backdrop>| Scene {
        meshes: vec![finished_mesh(&cube, grey, MATTE, None)],
        lighting: Some(crate::Lighting {
            strength: 0.0,
            environment: 1.0,
            ..lit_by(0.0, std::f64::consts::FRAC_PI_4)
        }),
        backdrop,
        ..Scene::default()
    };

    let Some(plain) = rendered_pixels(&scene_with(None), &view, &faces) else {
        return;
    };
    let lit = rendered_pixels(
        &scene_with(Some(backdrop_of(&red_sky, 0.0, 0.0))),
        &view,
        &faces,
    )
    .unwrap();
    let brighter = rendered_pixels(
        &scene_with(Some(backdrop_of(&red_sky, 0.0, 1.0))),
        &view,
        &faces,
    )
    .unwrap();

    for (face, colour) in lit.iter().enumerate() {
        assert!(colour[0] > colour[2] + 40, "{face}: {colour:?}");
        assert!(
            brightness(brighter[face]) > brightness(*colour) + 20,
            "{face}: {:?} {colour:?}",
            brighter[face]
        );
    }

    assert!(plain[0][2] + 10 >= plain[0][0], "{:?}", plain[0]);
}

fn upright_disc(radius: f64, height: f64, segments: u32) -> ShadedMesh {
    let ring = |z: f64, step: u32, normal: Vector3, round: bool| {
        let angle = std::f64::consts::TAU * f64::from(step) / f64::from(segments);
        let outward = Vector3::new(angle.cos(), angle.sin(), 0.0);
        MeshPoint {
            position: Point3::new(outward.x * radius, outward.y * radius, z),
            normal: if round { outward } else { normal },
        }
    };
    let wall = MeshFace {
        points: (0..=segments)
            .flat_map(|step| [0.0, height].map(|z| ring(z, step, Vector3::ZERO, true)))
            .collect(),
        triangles: (0..segments)
            .flat_map(|step| {
                let first = step * 2;
                [[first, first + 2, first + 3], [first, first + 3, first + 1]]
            })
            .collect(),
    };
    let cap = |z: f64, normal: Vector3| MeshFace {
        points: std::iter::once(MeshPoint {
            position: Point3::new(0.0, 0.0, z),
            normal,
        })
        .chain((0..=segments).map(|step| ring(z, step, normal, false)))
        .collect(),
        triangles: (0..segments).map(|step| [0, step + 1, step + 2]).collect(),
    };
    ShadedMesh::new([wall, cap(height, Vector3::Z), cap(0.0, -Vector3::Z)]).with_closed(true)
}

#[test]
fn the_hidden_inside_of_a_closed_body_never_shows_along_its_far_silhouette() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let disc = Arc::new(upright_disc(40.0, 8.0, 96));
    let wall_style = FaceStyle {
        color: Color::from_rgb8(255, 0, 0),
        pick: None,
        finish: Some(MATTE),
    };
    let cap_style = FaceStyle {
        color: Color::from_rgb8(160, 170, 200),
        ..wall_style
    };

    let scene = Scene {
        meshes: vec![MeshInstance {
            mesh: Arc::clone(&disc),
            faces: vec![wall_style, cap_style, cap_style].into(),
            placement: None,
        }],
        lighting: Some(crate::Lighting {
            environment: 1.0,
            shadows: true,
            ..lit_by(-1.4, std::f64::consts::FRAC_PI_4)
        }),
        ..Scene::default()
    };
    let viewpoint =
        Viewpoint::looking_from(Vector3::new(0.8, -1.0, 0.6), Point3::ZERO, 150.0).unwrap();
    let view = View::new(viewpoint, f64::from(SIZE), f64::from(SIZE));
    let middle = view.project(Point3::new(0.0, 0.0, 8.0)).unwrap();
    let mut renderer = viewport_renderer(&device, 4);

    let rendered = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&view, &scene, middle),
    );
    let far_side = (0..SIZE)
        .flat_map(|x| (0..middle.y as u32).map(move |y| DVec2::new(f64::from(x), f64::from(y))));

    let showing_through = far_side
        .filter(|at| {
            let [red, _, blue, _] = pixel(&rendered, *at);
            red > blue
        })
        .count();

    assert_eq!(showing_through, 0);
}

#[test]
fn stopping_the_upload_leaves_batches_not_yet_uploaded_out_until_it_resumes() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let view = looking_down(100.0, f64::from(SIZE), f64::from(SIZE));
    let scene = Scene {
        batches: [-20.0, -10.0, 0.0].map(marker_batch).into(),
        ..Scene::default()
    };
    let point = view.project(Point3::new(0.0, 20.0, 0.0)).unwrap();
    let mut renderer = viewport_renderer(&device, 1);

    renderer.set_mesh_upload_bytes(1);

    let frame = |renderer: &mut ViewportRenderer| {
        render_with(renderer, &device, &queue, &full_frame(&view, &scene, point));
        (
            renderer.uploaded().len(),
            renderer.is_uploading(),
            renderer.is_upload_stopped(),
        )
    };

    let started = frame(&mut renderer);

    renderer.stop_uploading();

    let stopped = [
        frame(&mut renderer),
        frame(&mut renderer),
        frame(&mut renderer),
    ];
    let passes = renderer.work().view_passes;

    frame(&mut renderer);
    frame(&mut renderer);

    let passes_after_still_frames = renderer.work().view_passes;

    renderer.resume_uploading();

    let resumed = [frame(&mut renderer), frame(&mut renderer)];
    let finished = frame(&mut renderer);

    assert_eq!(started, (1, true, false));
    assert_eq!(stopped, [(1, false, true); 3]);
    assert_eq!(passes_after_still_frames, passes);
    assert_eq!(resumed, [(2, true, false), (3, false, false)]);
    assert_eq!(finished, (3, false, false));
}

#[test]
fn stopping_the_upload_after_the_last_mesh_has_gone_up_leaves_nothing_out() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let green = Color::from_rgb8(40, 200, 40);
    let scene = Scene {
        meshes: vec![styled_box(green, 10)],
        ..Scene::default()
    };
    let view = looking_down(150.0, f64::from(SIZE), f64::from(SIZE));
    let on_top = view.project(Point3::new(0.0, 10.0, 20.0)).unwrap();
    let mut renderer = viewport_renderer(&device, 4);

    render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&view, &scene, on_top),
    );

    renderer.stop_uploading();

    let rendered = render_with(
        &mut renderer,
        &device,
        &queue,
        &full_frame(&view, &scene, on_top),
    );

    assert!(!renderer.is_uploading());
    assert!(!renderer.is_upload_stopped());
    assert!(greenest(pixel(&rendered, on_top)));
}

#[test]
fn stopping_the_upload_leaves_meshes_and_silhouettes_not_yet_uploaded_out_until_it_resumes() {
    let Some((device, queue)) = gpu() else {
        return;
    };
    let green = Color::from_rgb8(40, 200, 40);
    let apart = |x: f64, pick: usize| MeshInstance {
        mesh: Arc::new(cylinder(10.0, 20.0, 24)),
        faces: vec![FaceStyle {
            color: green,
            pick: PickId::from_index(pick),
            finish: None,
        }]
        .into(),
        placement: RigidTransform::translation(Vector3::new(x, 0.0, 0.0)),
    };
    let meshes = vec![apart(-40.0, 10), apart(40.0, 20)];
    let scene = Scene {
        silhouettes: silhouettes_of(&meshes),
        meshes,
        ..Scene::default()
    };
    let view = looking_down(400.0, f64::from(SIZE), f64::from(SIZE));
    let centres = [-40.0, 40.0].map(|x| view.project(Point3::new(x, 0.0, 10.0)).unwrap());
    let mut renderer = viewport_renderer(&device, 4);

    renderer.set_mesh_upload_bytes(200);

    let frame = |renderer: &mut ViewportRenderer| {
        let rendered = render_with(
            renderer,
            &device,
            &queue,
            &full_frame(&view, &scene, centres[0]),
        );
        let drawn = centres.map(|at| greenest(pixel(&rendered, at)));
        (drawn, renderer.silhouette_triangles())
    };

    let mut frames = 1;
    let mut state = frame(&mut renderer);

    while state.0 != [true, false] {
        frames += 1;

        assert!(frames < 60, "{state:?}");

        state = frame(&mut renderer);
    }

    renderer.stop_uploading();

    let stopped = [
        frame(&mut renderer),
        frame(&mut renderer),
        frame(&mut renderer),
    ];
    let left_out = (renderer.is_uploading(), renderer.is_upload_stopped());

    renderer.resume_uploading();

    let mut resumed = frame(&mut renderer);

    while renderer.is_uploading() {
        frames += 1;

        assert!(frames < 120);

        resumed = frame(&mut renderer);
    }

    assert!(stopped.iter().all(|(drawn, _)| *drawn == [true, false]));
    assert!(
        stopped
            .iter()
            .all(|(_, triangles)| *triangles == stopped[0].1)
    );
    assert_eq!(left_out, (false, true));
    assert_eq!(resumed.0, [true, true]);
    assert_eq!(resumed.1, 96);
    assert!(resumed.1 > stopped[0].1);
    assert!(!renderer.is_upload_stopped());
}

fn greenest([red, green, blue, _]: [u8; 4]) -> bool {
    green > red * 2 && green > blue * 2
}
