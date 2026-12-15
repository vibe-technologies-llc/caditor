use std::{borrow::Cow, ops::Range, sync::Arc};

use ahash::{AHashMap, AHashSet};
use caditor_geometry::{Aabb, Plane, Point2, Point3, Vector3};
use glam::{DVec2, Vec3};

use crate::{
    SurfaceSize,
    batch_lines::{LineBinding, LineGpu, LinePoints, LineSlabs, line_slabs, upload_lines},
    camera::{Projection, View},
    culling::ClipWindow,
    gpu::{self, Bytes, GrowableBuffer, Pack, QuadIndices, Records, Wake},
    image::{self, Background, ChannelOrder, ImageRequest, Tile},
    kept::{KeptView, Shown, ViewCopy},
    lighting::{
        EnvironmentBound, Ground, LightFrame, LightPass, LightPassReady, LightUniform, PEEL_LAYERS,
        SHADOW_MAP_SIDE, depth_pipeline, peel_pipeline, shadow_pipeline,
    },
    lines::{LINE_POINT_SLOTS, LINE_POINT_STRIDE, LineStrips, PickedRow, Rows, line_instances},
    mesh::{MESH_VERTEX_STRIDE, MeshCache, MeshPool, StyleLayout, UploadBudget, pack_color},
    occlusion::{
        MOST_PIXELS, Occlusion, OcclusionLayouts, OcclusionPasses, OcclusionReady,
        OcclusionUniform, PassArea, floor_surfaces_pipeline, margined_side, occluded_tile_side,
        screen_pipeline, surfaces_pipeline,
    },
    picking::{self, PickPrepared, PickTargets, PickWindow, Picking},
    pictures::PictureCache,
    scene::{
        Batch, Color, CutFace, Fill, Grid, Layer, Line, LitPick, LitPicks, MAX_SECTION_PLANES,
        Marker, PickId, Reflection, Scene, SectionPlane, ViewportRect, section_slack, widest,
    },
    settings::Shading,
    silhouette::{SILHOUETTE_STRIDE, SilhouetteCache},
    styles::{StyleTable, StyleTexel, style_texel_bytes},
};

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const BACKGROUND: wgpu::Color = wgpu::Color {
    r: 0.105,
    g: 0.11,
    b: 0.12,
    a: 1.0,
};
const FAR_DEPTH: f32 = 0.0;
const FACE_DEPTH_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: 0,
    slope_scale: -2.0,
    clamp: 0.0,
};
const BEHIND_FACES_DEPTH_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: 0,
    slope_scale: -4.0,
    clamp: 0.0,
};
const MARKER_BYTES: usize = 28;
const MARKER_STRIDE: u64 = MARKER_BYTES as u64;
const FILL_VERTEX_BYTES: usize = 16;
const FILL_VERTEX_STRIDE: u64 = FILL_VERTEX_BYTES as u64;
const VIEW_UNIFORM_SIZE: u64 = 1024;
const HATCH_SPACING_POINTS: f64 = 8.0;
const REANCHOR_DISTANCES: f64 = 4.0;
const ANCHOR_ERROR_PIXELS: f64 = 0.02;
const F32_ROUNDING: f64 = f32::EPSILON as f64 / 2.0;
const KEY_LIGHT_UP: f64 = 0.8;
const KEY_LIGHT_LEFT: f64 = 0.5;
const FILL_LIGHT_DOWN: f64 = 0.35;
const FILL_LIGHT_RIGHT: f64 = 0.8;
const GRID_UNIFORM_SIZE: u64 = 64;
const GRID_CELLS_ACROSS_SCALE: f64 = 100.0;
const GRID_EXTENT_PER_SCALE: f64 = 40.0;
const GRID_MIN_SCALE_PER_DISTANCE: f64 = 0.25;
const GRID_LEVEL_RATIO: f64 = 10.0;
const GRID_COARSEST_LEVEL: i32 = 2;
const GRID_FULL_CELL_POINTS: f64 = 16.0;
const WHOLE_VIEW: [f32; 4] = [1.0, 1.0, 0.0, 0.0];
const MESH_UPLOAD_BYTES_PER_FRAME: u64 = 8 << 20;
const SECTIONED_LABEL: &str = "sectioned";
const STROKE_FRINGE_POINTS: f64 = 2.0;
const TARGET_SIDE_STEP: u32 = 256;
const COARSER_LINE_SHARES: [f64; 4] = [1.0 / 512.0, 1.0 / 128.0, 1.0 / 32.0, 1.0 / 8.0];
const COARSER_LINES_ERROR_PIXELS: f64 = 0.3;
const COARSER_LINES_MOST_KEPT: f64 = 0.75;
const FEWEST_SEGMENTS_MADE_COARSER: usize = 64;

pub struct ViewportFrame<'a> {
    pub rect: ViewportRect,
    pub view: &'a View,
    pub scene: &'a Scene,
    pub pick_at: Option<DVec2>,
    pub pixels_per_point: f32,
}

pub struct SurfaceTarget<'a> {
    pub view: &'a wgpu::TextureView,
    pub width: u32,
    pub height: u32,
}

struct Multisampled {
    view: wgpu::TextureView,
    linear: Option<wgpu::TextureView>,
}

impl Multisampled {
    fn new(
        device: &wgpu::Device,
        label: &'static str,
        (format, sample_count): (wgpu::TextureFormat, u32),
        extent: wgpu::Extent3d,
        linear: bool,
    ) -> Self {
        let linear_format = linear.then(|| srgb_view_format(format)).flatten();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: extent,
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: linear_format.as_slice(),
        });
        Self {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            linear: linear_format.map(|format| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(format),
                    ..Default::default()
                })
            }),
        }
    }
}

struct ColorAttachment<'a> {
    view: &'a wgpu::TextureView,
    store: wgpu::StoreOp,
    linear_resolve: Option<(&'a wgpu::TextureView, &'a wgpu::TextureView)>,
}

impl<'a> ColorAttachment<'a> {
    fn of(
        multisampled: Option<&'a Multisampled>,
        target: &'a wgpu::TextureView,
        linear_target: Option<&'a wgpu::TextureView>,
    ) -> Self {
        match multisampled {
            Some(multisampled) => Self {
                view: &multisampled.view,
                store: wgpu::StoreOp::Store,
                linear_resolve: Some(
                    multisampled
                        .linear
                        .as_ref()
                        .zip(linear_target)
                        .unwrap_or((&multisampled.view, target)),
                ),
            },
            None => Self {
                view: target,
                store: wgpu::StoreOp::Store,
                linear_resolve: None,
            },
        }
    }

    fn resolve(&self, encoder: &mut wgpu::CommandEncoder) {
        let Some((samples, target)) = self.linear_resolve else {
            return;
        };

        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("linear resolve"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: samples,
                depth_slice: None,
                resolve_target: Some(target),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Discard,
                },
            })],
            ..Default::default()
        }));
    }
}

fn srgb_view_format(format: wgpu::TextureFormat) -> Option<wgpu::TextureFormat> {
    let srgb = format.add_srgb_suffix();
    (srgb != format).then_some(srgb)
}

struct Uniform {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    written: Vec<u8>,
}

impl Uniform {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        label: &'static str,
        size: u64,
    ) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Self {
            buffer,
            bind_group,
            written: Vec::new(),
        }
    }

    fn write(&mut self, queue: &wgpu::Queue, bytes: &Bytes) -> bool {
        let changed = self.written != bytes.as_slice();

        if changed {
            queue.write_buffer(&self.buffer, 0, bytes.as_slice());
            self.written.clear();
            self.written.extend_from_slice(bytes.as_slice());
        }
        changed
    }
}

#[derive(Clone)]
struct Pipelines {
    meshes: wgpu::RenderPipeline,
    sectioned_meshes: wgpu::RenderPipeline,
    sectioned_flat_meshes: wgpu::RenderPipeline,
    sectioned_reflective_meshes: wgpu::RenderPipeline,
    translucent_meshes: wgpu::RenderPipeline,
    overlay_meshes: wgpu::RenderPipeline,
    flat_meshes: wgpu::RenderPipeline,
    reflective_meshes: wgpu::RenderPipeline,
    silhouettes: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    hidden_lines: wgpu::RenderPipeline,
    hidden_silhouettes: wgpu::RenderPipeline,
    markers: wgpu::RenderPipeline,
    fills: wgpu::RenderPipeline,
    reference_fills: wgpu::RenderPipeline,
    grid: wgpu::RenderPipeline,
    pictures_behind: wgpu::RenderPipeline,
    pictures_in_front: wgpu::RenderPipeline,
    shadows: wgpu::RenderPipeline,
    peels: wgpu::RenderPipeline,
    depths: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    surfaces: wgpu::RenderPipeline,
    floor_surfaces: wgpu::RenderPipeline,
    occlusion: wgpu::RenderPipeline,
    occlusion_blur: wgpu::RenderPipeline,
    pick: PickPipelines,
}

#[derive(Clone)]
struct PickPipelines {
    lines: wgpu::RenderPipeline,
    markers: wgpu::RenderPipeline,
    fills: wgpu::RenderPipeline,
    reference_fills: wgpu::RenderPipeline,
    meshes: wgpu::RenderPipeline,
    sectioned_meshes: wgpu::RenderPipeline,
    translucent_meshes: wgpu::RenderPipeline,
    pictures: wgpu::RenderPipeline,
}

pub struct ImagePlan {
    size: SurfaceSize,
    order: ChannelOrder,
    view: View,
    anchor: Point3,
    pixels_per_point: f32,
    clear: wgpu::Color,
    grid: bool,
    reflection: Reflection,
    section: Vec<SectionPlane>,
    light: LightUniform,
    occluded: OcclusionUniform,
    sky: bool,
    targets: ImageTargets,
    tile_side: u32,
    occlusion_dropped: bool,
}

impl ImagePlan {
    pub fn order(&self) -> ChannelOrder {
        self.order
    }

    pub fn tile_side(&self) -> u32 {
        self.tile_side
    }

    pub fn occlusion_dropped(&self) -> bool {
        self.occlusion_dropped
    }
}

struct ImageTargets {
    multisampled: Option<Multisampled>,
    resolved: wgpu::Texture,
    resolved_view: wgpu::TextureView,
    resolved_linear: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
}

impl ImageTargets {
    fn new(
        device: &wgpu::Device,
        (format, sample_count): (wgpu::TextureFormat, u32),
        extent: wgpu::Extent3d,
        linear: bool,
    ) -> Self {
        let linear_format = linear
            .then(|| srgb_view_format(format))
            .flatten()
            .filter(|_| sample_count > 1);
        let texture = |label, format, sample_count, usage, view_formats| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats,
            })
        };
        let view = |texture: &wgpu::Texture| texture.create_view(&Default::default());

        let resolved = texture(
            "image tile",
            format,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            linear_format.as_slice(),
        );
        Self {
            multisampled: (sample_count > 1).then(|| {
                Multisampled::new(
                    device,
                    "multisampled image tile",
                    (format, sample_count),
                    extent,
                    linear_format.is_some(),
                )
            }),
            resolved_view: view(&resolved),
            resolved_linear: linear_format.map(|format| {
                resolved.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(format),
                    ..Default::default()
                })
            }),
            resolved,
            depth: view(&texture(
                "image tile depth",
                DEPTH_FORMAT,
                sample_count,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
                &[],
            )),
        }
    }

    fn attachment(&self) -> ColorAttachment<'_> {
        ColorAttachment::of(
            self.multisampled.as_ref(),
            &self.resolved_view,
            self.resolved_linear.as_ref(),
        )
    }

    fn begin_pass<'a>(
        &self,
        encoder: &'a mut wgpu::CommandEncoder,
        clear: wgpu::Color,
    ) -> wgpu::RenderPass<'a> {
        let attachment = self.attachment();
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("image tile"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: attachment.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: attachment.store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(FAR_DEPTH),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TargetSize {
    width: u32,
    height: u32,
    linear: bool,
}

impl TargetSize {
    fn roomy(self, largest_side: u32) -> Self {
        Self {
            width: roomy_side(self.width, largest_side),
            height: roomy_side(self.height, largest_side),
            ..self
        }
    }

    fn holds(self, needed: Self, largest_side: u32) -> bool {
        let roomy = needed.roomy(largest_side);
        let side_holds = |allocated: u32, needed: u32, roomy: u32| {
            allocated >= needed && allocated <= roomy.saturating_add(TARGET_SIDE_STEP)
        };
        self.linear == needed.linear
            && side_holds(self.width, needed.width, roomy.width)
            && side_holds(self.height, needed.height, roomy.height)
    }
}

fn roomy_side(needed: u32, largest_side: u32) -> u32 {
    needed
        .div_ceil(TARGET_SIDE_STEP)
        .saturating_mul(TARGET_SIDE_STEP)
        .min(largest_side)
        .max(needed)
}

struct SceneTargets {
    size: TargetSize,
    multisampled_color: Option<Multisampled>,
    depth: wgpu::TextureView,
    kept: KeptView,
}

impl SceneTargets {
    fn new(
        device: &wgpu::Device,
        (format, sample_count): (wgpu::TextureFormat, u32),
        size: TargetSize,
        copy: &ViewCopy,
    ) -> Self {
        let extent = wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        };
        let linear_format = size
            .linear
            .then(|| srgb_view_format(format))
            .flatten()
            .filter(|_| sample_count > 1);
        Self {
            size,
            kept: KeptView::new(device, copy, format, extent, linear_format),
            multisampled_color: (sample_count > 1).then(|| {
                Multisampled::new(
                    device,
                    "multisampled viewport color",
                    (format, sample_count),
                    extent,
                    linear_format.is_some(),
                )
            }),
            depth: device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("viewport depth"),
                    size: extent,
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format: DEPTH_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Faults {
    pub targets: bool,
    pub meshes: u32,
    pub batches: u32,
    pub picking: bool,
    pub light: bool,
    pub occlusion: bool,
    pub environment: bool,
}

impl Faults {
    pub fn any(self) -> bool {
        self.targets
            || self.meshes > 0
            || self.batches > 0
            || self.picking
            || self.light
            || self.occlusion
            || self.environment
    }
}

#[derive(Clone, Debug, PartialEq)]
struct FillSpan {
    slot: usize,
    vertices: Range<u32>,
    centroid: Option<Point3>,
    in_front: bool,
    behind_faces: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Facing {
    eye: Point3,
    forward: Vector3,
}

impl Facing {
    fn of(view: &View) -> Self {
        Self {
            eye: view.eye(),
            forward: view.forward(),
        }
    }

    fn depth(self, point: Point3) -> f64 {
        (point - self.eye).dot(self.forward)
    }
}

#[derive(Default)]
struct FillOrder {
    sorted_for: Option<Facing>,
    spans: Vec<FillSpan>,
    draws: Vec<FillDraw>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FillDraw {
    slot: usize,
    vertices: Range<u32>,
    behind_faces: bool,
}

struct GpuBatch {
    shown: Option<Arc<Batch>>,
    anchor: Point3,
    lines: Option<LinePoints>,
    fill_styles: Option<StyleTable>,
    markers: Option<GrowableBuffer>,
    fills: Option<GrowableBuffer>,
    line_count: u32,
    #[cfg(test)]
    line_segments: (u64, u64),
    levels: Vec<LineLevel>,
    level: usize,
    bounds: Option<BatchBounds>,
    restyle: Option<Restyle>,
    marker_count: u32,
    shown_markers: u32,
    fill_vertices: u32,
    fill_spans: Vec<FillSpan>,
    reference_pick_vertices: u32,
    nearer_pick_vertices: u32,
}

impl GpuBatch {
    fn empty() -> Self {
        Self {
            shown: None,
            anchor: Point3::ZERO,
            lines: None,
            fill_styles: None,
            markers: None,
            fills: None,
            line_count: 0,
            #[cfg(test)]
            line_segments: (0, 0),
            levels: Vec::new(),
            level: 0,
            bounds: None,
            restyle: None,
            marker_count: 0,
            shown_markers: 0,
            fill_vertices: 0,
            fill_spans: Vec::new(),
            reference_pick_vertices: 0,
            nearer_pick_vertices: 0,
        }
    }

    fn refused(batch: &Arc<Batch>, anchor: Point3) -> Self {
        Self {
            shown: Some(Arc::clone(batch)),
            anchor,
            ..Self::empty()
        }
    }

    fn holds(&self, batch: &Arc<Batch>, anchor: Point3) -> bool {
        self.anchor == anchor
            && self
                .shown
                .as_ref()
                .is_some_and(|shown| Arc::ptr_eq(shown, batch))
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, uploaded: Uploaded<'_>) {
        let Uploaded {
            batch,
            anchor,
            slot,
            styles,
            slabs,
            staging,
        } = uploaded;
        let largest_side = device.limits().max_texture_dimension_2d;
        let lines = batch_lines(batch);

        let strips = LineStrips::of(&lines, largest_side, Rows::of(batch.lit_by_pick));

        self.bounds = BatchBounds::of(batch, &lines);

        let coarser = coarser_lines(&strips, self.bounds.map_or(0.0, |bounds| bounds.size));
        let coarser_strips: Vec<(f64, LineStrips<'_>)> = coarser
            .iter()
            .map(|(share, lines)| (*share, strips.coarser(lines)))
            .collect();
        let full_points = if lines.is_empty() {
            0
        } else {
            strips.point_count()
        };

        let style_texels: Vec<StyleTexel> = strips.texels().collect();
        let point_count = full_points
            + coarser_strips
                .iter()
                .map(|(_, coarse)| coarse.point_count())
                .sum::<u64>();

        let (lines, uploaded_points) = upload_lines(
            self.lines.take(),
            LineGpu {
                device,
                queue,
                slabs,
                styles_layout: styles,
                staging,
            },
            (point_count, &style_texels),
            |style_base| {
                strips.points(anchor, style_base).chain(
                    coarser_strips
                        .iter()
                        .flat_map(move |(_, coarse)| coarse.points(anchor, style_base)),
                )
            },
        );

        self.lines = lines;

        self.line_count = line_instances(uploaded_points.min(full_points));

        #[cfg(test)]
        {
            self.line_segments = strips.segments();
        }

        self.levels = vec![LineLevel::of(&strips, (0, self.line_count), 0.0)];

        let mut first = full_points;

        for (share, coarse) in &coarser_strips {
            let end = first + coarse.point_count();

            if end <= uploaded_points {
                let instances = line_instances(coarse.point_count());

                self.levels
                    .push(LineLevel::of(coarse, (count(first), instances), *share));
            }

            first = end;
        }

        self.level = 0;

        let (shown_markers, markers) = shown_first(&batch.markers, |marker| marker.color);

        self.marker_count = count(upload_into(
            &mut self.markers,
            (device, queue),
            "markers",
            Records {
                count: batch.markers.len() as u64,
                per_primitive: 1,
                records: markers.map(|marker| marker_record(marker, anchor)),
            },
        ));
        self.shown_markers = count(shown_markers).min(self.marker_count);

        let (groups, spans) = grouped_fill_spans(&batch.fills, slot);
        let ordered: Vec<&Fill> = FillGroup::ORDER
            .into_iter()
            .flat_map(|group| {
                batch
                    .fills
                    .iter()
                    .filter(move |fill| FillGroup::of(fill) == group)
            })
            .collect();

        self.fill_vertices = count(upload_into(
            &mut self.fills,
            (device, queue),
            "fills",
            Records {
                count: groups.total(),
                per_primitive: 3,
                records: ordered
                    .iter()
                    .enumerate()
                    .flat_map(|(index, fill)| fill_vertices(fill, anchor, index_word(index))),
            },
        ));

        let fill_layout = StyleLayout::new(ordered.len(), device.limits().max_texture_dimension_2d);
        let kept_fill_styles = self.fill_styles.take();

        self.fill_styles = (self.fill_vertices > 0).then(|| {
            StyleTable::written(
                kept_fill_styles,
                (device, queue),
                styles,
                "fill styles",
                fill_layout,
                &style_texel_bytes(ordered.iter().map(|fill| fill_texel(fill)), fill_layout),
            )
        });

        let uploaded = self.fill_vertices;

        self.fill_spans = spans
            .into_iter()
            .map(|span| FillSpan {
                vertices: span.vertices.start.min(uploaded)..span.vertices.end.min(uploaded),
                ..span
            })
            .filter(|span| !span.vertices.is_empty())
            .collect();
        self.restyle = batch
            .lit_by_pick
            .then(|| {
                Restyle::of(
                    Picked {
                        rows: strips.picked_rows(),
                        markers: picked_markers(&batch.markers, self.shown_markers),
                        fills: picked_fills(&ordered),
                    },
                    self.bounds.map_or(0.0, |bounds| bounds.reach_points),
                )
            })
            .flatten();
        self.reference_pick_vertices = groups.reference_picked.min(uploaded);
        self.nearer_pick_vertices = groups
            .nearer_picked
            .min(uploaded.saturating_sub(self.reference_pick_vertices));

        self.shown = Some(Arc::clone(batch));
        self.anchor = anchor;
    }

    fn restyle(&mut self, queue: &wgpu::Queue, staging: &mut Bytes, lit: &LitPicks) -> Restyled {
        let Some(restyle) = &mut self.restyle else {
            return Restyled::default();
        };
        let wanted = lit.within(restyle.first, restyle.last);

        if wanted == restyle.applied.as_slice() {
            return Restyled::default();
        }

        let mut rows: Vec<(u32, StyleTexel)> = Vec::new();
        let mut markers: Vec<(u32, (usize, Option<LitPick>))> = Vec::new();
        let mut fills: Vec<(u32, StyleTexel)> = Vec::new();

        for (pick, lit) in changed_picks(&restyle.applied, wanted) {
            rows.extend(
                restyle
                    .rows_of(pick)
                    .iter()
                    .map(|row| (row.row, restyled_texel(row.texel, lit))),
            );
            markers.extend(
                restyle
                    .markers_of(pick)
                    .iter()
                    .filter(|marker| marker.slot < self.marker_count)
                    .map(|marker| (marker.slot, (marker.index, lit))),
            );
            fills.extend(
                restyle
                    .fills_of(pick)
                    .iter()
                    .map(|fill| (fill.row, restyled_fill_texel(fill.texel, lit))),
            );
        }

        rows.sort_unstable_by_key(|(row, _)| *row);
        markers.sort_unstable_by_key(|(slot, _)| *slot);
        fills.sort_unstable_by_key(|(row, _)| *row);

        if let Some(points) = &self.lines {
            for run in rows.chunk_by(|before, after| after.0 == before.0 + 1) {
                let texels: Vec<StyleTexel> = run.iter().map(|(_, texel)| *texel).collect();

                if let Some((row, _)) = run.first() {
                    points.write_styles(queue, staging, u64::from(*row), &texels);
                }
            }
        }

        if let (Some(buffer), Some(batch)) = (&self.markers, &self.shown) {
            for run in markers.chunk_by(|before, after| after.0 == before.0 + 1) {
                let Some((slot, _)) = run.first() else {
                    continue;
                };
                let records = run.iter().filter_map(|(_, (index, lit))| {
                    let marker = batch.markers.get(*index)?.clone();
                    let marker = match lit {
                        Some(lit) => lit.marker(marker),
                        None => marker,
                    };
                    Some(marker_record(&marker, self.anchor))
                });

                gpu::write_records(
                    queue,
                    buffer.buffer(),
                    u64::from(*slot) * MARKER_STRIDE,
                    run.len(),
                    records,
                );
            }
        }

        if let Some(styles) = &self.fill_styles {
            for run in fills.chunk_by(|before, after| after.0 == before.0 + 1) {
                let texels: Vec<StyleTexel> = run.iter().map(|(_, texel)| *texel).collect();

                if let Some((row, _)) = run.first() {
                    styles.write_run(queue, staging, u64::from(*row), &texels);
                }
            }
        }

        restyle.applied = wanted.to_vec();

        if let Some(bounds) = &mut self.bounds {
            bounds.reach_points = restyle.reach_points + f64::from(widest(wanted)) * 0.5;
        }
        Restyled {
            rows: rows.len(),
            markers: markers.len(),
            fills: fills.len(),
        }
    }

    fn draw_all_lines<'a>(&'a self, pass: &mut wgpu::RenderPass<'_>, lines: &mut LineBinding<'a>) {
        if let Some(points) = &self.lines {
            lines.draw(pass, points, 0..self.line_count);
        }
    }

    fn drawn_level(&self) -> Option<&LineLevel> {
        self.levels.get(self.level).or_else(|| self.levels.first())
    }

    fn draw_shown_lines<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'_>,
        lines: &mut LineBinding<'a>,
    ) {
        let (Some(level), Some(points)) = (self.drawn_level(), &self.lines) else {
            return;
        };

        lines.draw(pass, points, level.first..level.first + level.shown);
    }

    fn draw_hidden_lines<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'_>,
        lines: &mut LineBinding<'a>,
    ) {
        let (Some(level), Some(points)) = (self.drawn_level(), &self.lines) else {
            return;
        };

        for run in &level.hidden_runs {
            lines.draw(pass, points, level.first + run.start..level.first + run.end);
        }
    }

    fn choose_level(&mut self, view: &View) {
        self.level = match (self.bounds, self.levels.len()) {
            (Some(bounds), 2..) => {
                let pixels = bounds.pixels_across(view);
                self.levels
                    .iter()
                    .rposition(|level| level.share * pixels <= COARSER_LINES_ERROR_PIXELS)
                    .unwrap_or(0)
            }

            (Some(_) | None, _) => 0,
        };
    }

    fn seen_in(&self, window: &ClipWindow) -> bool {
        self.bounds
            .is_some_and(|bounds| window.sees_reaching(&bounds.corners, bounds.reach_points))
    }

    fn draw_markers(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: &mut Once<'_>,
        instances: u32,
    ) {
        let Some(markers) = self.markers.as_ref().filter(|_| instances > 0) else {
            return;
        };

        pipeline.set(pass);
        pass.set_vertex_buffer(0, markers.slice(u64::from(instances) * MARKER_STRIDE));
        pass.draw_indexed(0..gpu::QUAD_INDEX_COUNT, 0, 0..instances);
    }

    fn bind_fills(&self, pass: &mut wgpu::RenderPass<'_>, vertices: u32) -> bool {
        let (Some(styles), Some(fills)) = (&self.fill_styles, &self.fills) else {
            return false;
        };

        pass.set_bind_group(1, &styles.bind_group, &[]);
        pass.set_vertex_buffer(0, fills.slice(u64::from(vertices) * FILL_VERTEX_STRIDE));
        true
    }

    fn draw_pick_fills(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: &mut Once<'_>,
        vertices: Range<u32>,
    ) {
        if vertices.is_empty() || self.fills.is_none() {
            return;
        }

        pipeline.set(pass);

        if self.bind_fills(pass, vertices.end) {
            pass.draw(vertices, 0..1);
        }
    }

    fn reference_pick_fills(&self) -> Range<u32> {
        0..self.reference_pick_vertices
    }

    fn nearer_pick_fills(&self) -> Range<u32> {
        self.reference_pick_vertices
            ..self
                .reference_pick_vertices
                .saturating_add(self.nearer_pick_vertices)
    }

    fn upload_bytes(batch: &Batch) -> u64 {
        let fill_vertices: u64 = batch
            .fills
            .iter()
            .map(|fill| u64::from(fill_vertex_count(fill)))
            .sum();
        (batch.line_count() as u64)
            .saturating_mul(LINE_POINT_STRIDE)
            .saturating_add((batch.markers.len() as u64).saturating_mul(MARKER_STRIDE))
            .saturating_add(fill_vertices.saturating_mul(FILL_VERTEX_STRIDE))
            .max(1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PickedMarker {
    pick: u32,
    slot: u32,
    index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PickedFill {
    pick: u32,
    row: u32,
    texel: StyleTexel,
}

struct Picked {
    rows: Vec<PickedRow>,
    markers: Vec<PickedMarker>,
    fills: Vec<PickedFill>,
}

struct Restyle {
    rows: Vec<PickedRow>,
    markers: Vec<PickedMarker>,
    fills: Vec<PickedFill>,
    first: PickId,
    last: PickId,
    reach_points: f64,
    applied: Vec<LitPick>,
}

impl Restyle {
    fn of(
        Picked {
            rows,
            markers,
            fills,
        }: Picked,
        reach_points: f64,
    ) -> Option<Self> {
        let picks = || {
            rows.iter()
                .map(|row| row.pick)
                .chain(markers.iter().map(|marker| marker.pick))
                .chain(fills.iter().map(|fill| fill.pick))
        };
        let first = PickId::from_raw(picks().min()?)?;
        let last = PickId::from_raw(picks().max()?)?;
        Some(Self {
            rows,
            markers,
            fills,
            first,
            last,
            reach_points,
            applied: Vec::new(),
        })
    }

    fn rows_of(&self, pick: u32) -> &[PickedRow] {
        let from = self.rows.partition_point(|row| row.pick < pick);
        let to = self.rows.partition_point(|row| row.pick <= pick);
        self.rows.get(from..to.max(from)).unwrap_or_default()
    }

    fn markers_of(&self, pick: u32) -> &[PickedMarker] {
        let from = self.markers.partition_point(|marker| marker.pick < pick);
        let to = self.markers.partition_point(|marker| marker.pick <= pick);
        self.markers.get(from..to.max(from)).unwrap_or_default()
    }

    fn fills_of(&self, pick: u32) -> &[PickedFill] {
        let from = self.fills.partition_point(|fill| fill.pick < pick);
        let to = self.fills.partition_point(|fill| fill.pick <= pick);
        self.fills.get(from..to.max(from)).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Restyled {
    rows: usize,
    markers: usize,
    fills: usize,
}

impl Restyled {
    fn any(self) -> bool {
        self.rows > 0 || self.markers > 0 || self.fills > 0
    }
}

fn picked_fills(ordered: &[&Fill]) -> Vec<PickedFill> {
    let mut picked: Vec<PickedFill> = ordered
        .iter()
        .enumerate()
        .filter_map(|(row, fill)| {
            Some(PickedFill {
                pick: PickId::raw(Some(fill.pick?)),
                row: u32::try_from(row).ok()?,
                texel: fill_texel(fill),
            })
        })
        .collect();

    picked.sort_unstable_by_key(|fill| (fill.pick, fill.row));
    picked
}

fn picked_markers(markers: &[Marker], shown: u32) -> Vec<PickedMarker> {
    let mut picked: Vec<PickedMarker> = markers
        .iter()
        .enumerate()
        .filter(|(_, marker)| marker.color.alpha > 0.0)
        .zip(0..shown)
        .filter_map(|((index, marker), slot)| {
            Some(PickedMarker {
                pick: PickId::raw(Some(marker.pick?)),
                slot,
                index,
            })
        })
        .collect();

    picked.sort_unstable_by_key(|marker| (marker.pick, marker.slot));
    picked
}

fn changed_picks<'a>(
    applied: &'a [LitPick],
    wanted: &'a [LitPick],
) -> impl Iterator<Item = (u32, Option<LitPick>)> + 'a {
    let raw = |lit: &LitPick| PickId::raw(Some(lit.pick));
    let dropped = applied
        .iter()
        .filter(|before| {
            wanted
                .binary_search_by_key(&before.pick, |lit| lit.pick)
                .is_err()
        })
        .map(move |before| (raw(before), None));
    let lit = wanted
        .iter()
        .filter(|after| {
            applied
                .binary_search_by_key(&after.pick, |lit| lit.pick)
                .ok()
                .and_then(|at| applied.get(at))
                != Some(*after)
        })
        .map(move |after| (raw(after), Some(*after)));
    dropped.chain(lit)
}

fn restyled_fill_texel(base: StyleTexel, lit: Option<LitPick>) -> StyleTexel {
    let [_, pick, flags, spare] = base;
    match lit {
        Some(lit) => [pack_color(lit.color), pick, flags, spare],
        None => base,
    }
}

fn restyled_texel(base: StyleTexel, lit: Option<LitPick>) -> StyleTexel {
    let [_, width, flags, spare] = base;
    match lit {
        Some(lit) => [
            pack_color(lit.color),
            (f32::from_bits(width) + lit.widening).to_bits(),
            flags,
            spare,
        ],
        None => base,
    }
}

pub(crate) fn batch_lines(batch: &Batch) -> Cow<'_, [Line]> {
    match batch.runs.is_empty() {
        true => Cow::Borrowed(&batch.lines),
        false => Cow::Owned(batch.all_lines().collect()),
    }
}

fn batch_key(batch: &Arc<Batch>) -> usize {
    Arc::as_ptr(batch).addr()
}

struct Once<'p> {
    pipeline: &'p wgpu::RenderPipeline,
    set: bool,
}

impl<'p> Once<'p> {
    fn of(pipeline: &'p wgpu::RenderPipeline) -> Self {
        Self {
            pipeline,
            set: false,
        }
    }

    fn set(&mut self, pass: &mut wgpu::RenderPass<'_>) {
        if !self.set {
            pass.set_pipeline(self.pipeline);
            self.set = true;
        }
    }
}

fn upload_into<const N: usize>(
    buffer: &mut Option<GrowableBuffer>,
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    label: &'static str,
    records: Records<impl Iterator<Item = [u8; N]>>,
) -> u64 {
    if records.count == 0 {
        *buffer = None;
        return 0;
    }
    buffer
        .get_or_insert_with(|| GrowableBuffer::new(device, label, wgpu::BufferUsages::VERTEX))
        .upload(device, queue, records)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FillGroup {
    ReferencePicked,
    NearerPicked,
    Unpicked,
}

impl FillGroup {
    const ORDER: [Self; 3] = [Self::ReferencePicked, Self::NearerPicked, Self::Unpicked];

    fn of(fill: &Fill) -> Self {
        match (fill.pick, fill.layer) {
            (None, _) => Self::Unpicked,
            (Some(_), Layer::Reference) => Self::ReferencePicked,
            (Some(_), _) => Self::NearerPicked,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FillGroups {
    reference_picked: u32,
    nearer_picked: u32,
    unpicked: u32,
}

impl FillGroups {
    fn of(fills: &[Fill]) -> Self {
        let mut groups = Self::default();

        for fill in fills {
            let vertices = groups.vertices_mut(FillGroup::of(fill));

            *vertices = vertices.saturating_add(fill_vertex_count(fill));
        }
        groups
    }

    fn vertices_mut(&mut self, group: FillGroup) -> &mut u32 {
        match group {
            FillGroup::ReferencePicked => &mut self.reference_picked,
            FillGroup::NearerPicked => &mut self.nearer_picked,
            FillGroup::Unpicked => &mut self.unpicked,
        }
    }

    fn starts(self) -> Self {
        let nearer_picked = self.reference_picked;
        Self {
            reference_picked: 0,
            nearer_picked,
            unpicked: nearer_picked.saturating_add(self.nearer_picked),
        }
    }

    fn take(&mut self, group: FillGroup, vertices: u32) -> u32 {
        let next = self.vertices_mut(group);
        let start = *next;

        *next = start.saturating_add(vertices);
        start
    }

    fn total(self) -> u64 {
        u64::from(self.reference_picked) + u64::from(self.nearer_picked) + u64::from(self.unpicked)
    }
}

fn grouped_fill_spans(fills: &[Fill], slot: usize) -> (FillGroups, Vec<FillSpan>) {
    let groups = FillGroups::of(fills);
    let mut next = groups.starts();

    let spans = fills
        .iter()
        .map(|fill| {
            let vertices = fill_vertex_count(fill);
            let start = next.take(FillGroup::of(fill), vertices);
            FillSpan {
                slot,
                vertices: start..start.saturating_add(vertices),
                centroid: fill.centroid(),
                in_front: fill.layer.draws_in_front(),
                behind_faces: fill.layer == Layer::Reference,
            }
        })
        .collect();
    (groups, spans)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BatchBounds {
    pub(crate) corners: [Point3; 8],
    size: f64,
    pub(crate) reach_points: f64,
}

impl BatchBounds {
    fn pixels_across(&self, view: &View) -> f64 {
        let nearest = self
            .corners
            .iter()
            .map(|corner| view.view_depth(*corner))
            .fold(f64::INFINITY, f64::min);
        let in_front = view.is_orthographic() || nearest > view.near_plane();
        let units_per_pixel = view.units_per_pixel_at(nearest);
        match in_front && units_per_pixel > 0.0 {
            true => self.size / units_per_pixel,
            false => f64::INFINITY,
        }
    }

    pub(crate) fn of(batch: &Batch, lines: &[Line]) -> Option<Self> {
        let points = lines
            .iter()
            .flat_map(|line| [line.start, line.end])
            .chain(batch.markers.iter().map(|marker| marker.position))
            .chain(
                batch
                    .fills
                    .iter()
                    .flat_map(|fill| fill.triangles.iter().flatten().copied()),
            );
        let bounds = Aabb::from_points(points)?;
        let widest_line = lines.iter().map(|line| line.width).fold(0.0_f32, f32::max);
        let widest_marker = batch
            .markers
            .iter()
            .map(|marker| marker.diameter)
            .fold(0.0_f32, f32::max);
        Some(Self {
            corners: bounds.corners(),
            size: bounds.max().distance(bounds.min()),
            reach_points: f64::from(widest_line.max(widest_marker)) * 0.5 + STROKE_FRINGE_POINTS,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
struct LineLevel {
    first: u32,
    shown: u32,
    hidden_runs: Vec<Range<u32>>,
    share: f64,
}

impl LineLevel {
    fn of(strips: &LineStrips<'_>, (first, instances): (u32, u32), share: f64) -> Self {
        Self {
            first,
            shown: count(strips.shown_instances()).min(instances),
            hidden_runs: strips
                .hidden_runs()
                .into_iter()
                .map(|run| run.start.min(instances)..run.end.min(instances))
                .filter(|run| !run.is_empty())
                .collect(),
            share,
        }
    }
}

fn coarser_lines(strips: &LineStrips<'_>, size: f64) -> Vec<(f64, Vec<Line>)> {
    let mut segments = strips.shown_segments();
    let mut coarser = Vec::new();

    if segments < FEWEST_SEGMENTS_MADE_COARSER || size.is_nan() || size <= 0.0 {
        return coarser;
    }

    for share in COARSER_LINE_SHARES {
        let lines = strips.simplified(size * share);

        if lines.len() as f64 > segments as f64 * COARSER_LINES_MOST_KEPT {
            continue;
        }

        segments = lines.len();
        coarser.push((share, lines));
    }
    coarser
}

fn shown_first<T>(
    items: &[T],
    color: impl Fn(&T) -> Color + Copy,
) -> (u64, impl Iterator<Item = &T>) {
    let shown = move |item: &&T| color(item).alpha > 0.0;
    let shown_count = items.iter().filter(shown).count() as u64;
    let ordered = items
        .iter()
        .filter(shown)
        .chain(items.iter().filter(move |item| !shown(item)));
    (shown_count, ordered)
}

struct Uploaded<'a> {
    batch: &'a Arc<Batch>,
    anchor: Point3,
    slot: usize,
    styles: &'a wgpu::BindGroupLayout,
    slabs: &'a mut LineSlabs,
    staging: &'a mut Bytes,
}

pub struct ViewportRenderer {
    format: wgpu::TextureFormat,
    sample_count: u32,
    shading: Shading,
    view_layout: wgpu::BindGroupLayout,
    grid_layout: wgpu::BindGroupLayout,
    styles_layout: wgpu::BindGroupLayout,
    pipelines: Pipelines,
    set_aside: Vec<(u32, Pipelines)>,
    view_uniform: Uniform,
    pick_view_uniform: Uniform,
    cross_view_uniform: Uniform,
    slope_view_uniform: Uniform,
    grid_uniform: Uniform,
    quad_indices: QuadIndices,
    batches: Vec<GpuBatch>,
    lit: LitPicks,
    batches_waiting: usize,
    batches_left_out: usize,
    upload_stopped: bool,
    anchor: Option<Point3>,
    fill_order: FillOrder,
    #[cfg(test)]
    work: Work,
    copy: ViewCopy,
    mesh_pool: MeshPool,
    line_slabs: LineSlabs,
    meshes: MeshCache,
    translucent: MeshCache,
    overlay: MeshCache,
    flat: MeshCache,
    mesh_upload_bytes: u64,
    reflective: MeshCache,
    silhouettes: SilhouetteCache,
    pictures: PictureCache,
    staging: Bytes,
    targets: Option<SceneTargets>,
    targets_refused: Option<TargetSize>,
    linear_resolve: bool,
    picking: Picking,
    pick_refused: bool,
    pick_window: Option<ClipWindow>,
    sectioned: bool,
    light_pass: LightPass,
    light: LightUniform,
    occlusion: Occlusion,
    occluded: OcclusionUniform,
    occlusion_view_uniform: Uniform,
    background: wgpu::Color,
}

impl ViewportRenderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, sample_count: u32) -> Self {
        let uniform_layout = |label| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            })
        };
        let view_layout = uniform_layout("view uniform");
        let grid_layout = uniform_layout("grid uniform");
        let styles_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("styles"),
            entries: &[StyleTable::layout_entry()],
        });
        let meshes = MeshCache::new(device);
        let silhouettes = SilhouetteCache::new(device);
        let pictures = PictureCache::new(device);
        let light_pass = LightPass::new(device);
        let occlusion = Occlusion::new(device);

        let layouts = Layouts {
            view: &view_layout,
            grid: &grid_layout,
            styles: &styles_layout,
            mesh: meshes.layout(),
            silhouette: silhouettes.layout(),
            picture: pictures.layout(),
            shadow: light_pass.layout(),
            peel: light_pass.peel_layout(),
            occlusion: occlusion.layouts(),
        };

        Self {
            format,
            sample_count,
            shading: Shading::default(),
            pipelines: Pipelines::new(device, format, sample_count, &layouts, None),
            set_aside: Vec::new(),
            view_uniform: Uniform::new(device, &view_layout, "view", VIEW_UNIFORM_SIZE),
            pick_view_uniform: Uniform::new(device, &view_layout, "pick view", VIEW_UNIFORM_SIZE),
            cross_view_uniform: Uniform::new(device, &view_layout, "cross view", VIEW_UNIFORM_SIZE),
            slope_view_uniform: Uniform::new(device, &view_layout, "slope view", VIEW_UNIFORM_SIZE),
            occlusion_view_uniform: Uniform::new(
                device,
                &view_layout,
                "occlusion view",
                VIEW_UNIFORM_SIZE,
            ),
            grid_uniform: Uniform::new(device, &grid_layout, "grid", GRID_UNIFORM_SIZE),
            quad_indices: QuadIndices::new(device),
            view_layout,
            grid_layout,
            styles_layout,
            batches: Vec::new(),
            lit: LitPicks::default(),
            batches_waiting: 0,
            batches_left_out: 0,
            upload_stopped: false,
            anchor: None,
            fill_order: FillOrder::default(),
            #[cfg(test)]
            work: Work::default(),
            copy: ViewCopy::new(device, format),
            mesh_pool: MeshPool::new(device),
            line_slabs: line_slabs(device),
            meshes,
            translucent: MeshCache::new(device),
            overlay: MeshCache::new(device),
            flat: MeshCache::new(device),
            mesh_upload_bytes: MESH_UPLOAD_BYTES_PER_FRAME,
            reflective: MeshCache::new(device),
            silhouettes,
            pictures,
            staging: Bytes::default(),
            targets: None,
            targets_refused: None,
            linear_resolve: false,
            picking: Picking::new(device, DEPTH_FORMAT),
            pick_refused: false,
            pick_window: None,
            sectioned: false,
            light_pass,
            light: LightUniform::NONE,
            occlusion,
            occluded: OcclusionUniform::NONE,
            background: BACKGROUND,
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    #[cfg(test)]
    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    pub fn set_sample_count(&mut self, device: &wgpu::Device, sample_count: u32) {
        if sample_count == self.sample_count {
            return;
        }

        let kept = self
            .set_aside
            .iter()
            .position(|(samples, _)| *samples == sample_count)
            .map(|index| self.set_aside.swap_remove(index).1);
        let pipelines = kept.unwrap_or_else(|| {
            #[cfg(test)]
            {
                self.work.pipeline_builds += 1;
            }

            let layouts = Layouts {
                view: &self.view_layout,
                grid: &self.grid_layout,
                styles: &self.styles_layout,
                mesh: self.meshes.layout(),
                silhouette: self.silhouettes.layout(),
                picture: self.pictures.layout(),
                shadow: self.light_pass.layout(),
                peel: self.light_pass.peel_layout(),
                occlusion: self.occlusion.layouts(),
            };
            Pipelines::new(
                device,
                self.format,
                sample_count,
                &layouts,
                Some(&self.pipelines.pick),
            )
        });
        let replaced = std::mem::replace(&mut self.pipelines, pipelines);

        self.set_aside.push((self.sample_count, replaced));
        self.sample_count = sample_count;
        self.targets = None;
        self.targets_refused = None;
    }

    pub fn set_shading(&mut self, shading: Shading) {
        self.shading = shading;
    }

    pub fn set_background(&mut self, background: wgpu::Color) {
        self.background = background;
    }

    pub fn background(&self) -> wgpu::Color {
        self.background
    }

    pub fn picking(&mut self) -> &mut Picking {
        &mut self.picking
    }

    pub fn is_pick_pending(&self) -> bool {
        self.picking.is_pending()
    }

    pub fn is_uploading(&self) -> bool {
        self.mesh_pool.is_uploading() || self.silhouettes.is_uploading() || self.batches_waiting > 0
    }

    pub fn stop_uploading(&mut self) {
        self.upload_stopped = true;
    }

    pub fn resume_uploading(&mut self) {
        self.upload_stopped = false;
    }

    pub fn is_upload_stopped(&self) -> bool {
        self.upload_stopped && self.left_out_of_upload() > 0
    }

    fn left_out_of_upload(&self) -> usize {
        self.mesh_pool.left_out() + self.silhouettes.left_out() + self.batches_left_out
    }

    #[cfg(test)]
    pub fn set_mesh_upload_bytes(&mut self, bytes: u64) {
        self.mesh_upload_bytes = bytes;
    }

    pub fn after_submit(&mut self, device: &wgpu::Device, wake: &Wake) {
        self.picking.after_submit(device, wake);

        if let Some(targets) = self.targets.as_mut() {
            targets.kept.holding.after_submit();
        }
    }

    pub fn abandon_unsubmitted(&mut self) {
        self.picking.abandon_unsubmitted();

        if let Some(targets) = self.targets.as_mut() {
            targets.kept.holding.abandon_unsubmitted();
        }
    }

    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        surface: &SurfaceTarget<'_>,
        viewport: Option<&ViewportFrame<'_>>,
    ) -> Faults {
        let size = TargetSize {
            width: surface.width,
            height: surface.height,
            linear: self.linear_resolve,
        };
        let refused_targets = self.ensure_targets(device, size);
        let viewport =
            viewport.filter(|viewport| viewport.rect.width >= 1.0 && viewport.rect.height >= 1.0);
        let occlusion_size = self
            .targets
            .as_ref()
            .map(|targets| (targets.size.width, targets.size.height));
        let prepared = match viewport {
            Some(viewport) => {
                let budget = match self.upload_stopped {
                    true => UploadBudget::STOPPED,
                    false => UploadBudget::of(self.mesh_upload_bytes),
                };
                let prepared = self.upload(device, queue, viewport, (budget, occlusion_size));

                self.upload_stopped &= self.left_out_of_upload() > 0;
                prepared
            }

            None => Prepared::default(),
        };

        let faults = Faults {
            targets: refused_targets,
            ..prepared.faults
        };

        let Some(targets) = self.targets.as_ref() else {
            clear_surface(encoder, surface, self.background);
            return faults;
        };
        let shown = Shown {
            background: self.background,
            rect: viewport.map(|viewport| viewport.rect),
            grid: viewport.is_some_and(|viewport| viewport.scene.grid.is_some()),
        };
        let drawn = viewport.filter(|viewport| {
            scissor_rect(viewport.rect, surface.width, surface.height).is_some()
        });

        let fresh = prepared.changed || !targets.kept.holding.holds(shown);

        if fresh {
            if let Some(viewport) = drawn {
                self.draw_light_pass(encoder);

                let area = scissor_rect(viewport.rect, surface.width, surface.height).map(
                    |(left, top, across, down)| PassArea {
                        viewport: [
                            viewport.rect.x,
                            viewport.rect.y,
                            viewport.rect.width,
                            viewport.rect.height,
                        ],
                        scissor: [left, top, across, down],
                    },
                );

                self.draw_occlusion(encoder, &self.view_uniform.bind_group, area);
            }

            self.draw_view(encoder, targets, drawn, surface);
        }

        self.copy.draw(encoder, &targets.kept, surface.view);

        if fresh {
            self.note_drawn(shown);
        }

        if let Some(viewport) = drawn
            && let Some(cursor) = viewport.pick_at
        {
            self.draw_pick(encoder, viewport.view, cursor);
        }
        faults
    }

    fn draw_view(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        targets: &SceneTargets,
        viewport: Option<&ViewportFrame<'_>>,
        surface: &SurfaceTarget<'_>,
    ) {
        let attachment = ColorAttachment::of(
            targets.multisampled_color.as_ref(),
            targets.kept.view(),
            targets.kept.linear(),
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("viewport"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: attachment.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(self.background),
                    store: attachment.store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(FAR_DEPTH),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });

        if let Some(viewport) = viewport
            && let Some(scissor) = scissor_rect(viewport.rect, surface.width, surface.height)
        {
            pass.set_viewport(
                viewport.rect.x,
                viewport.rect.y,
                viewport.rect.width,
                viewport.rect.height,
                0.0,
                1.0,
            );
            pass.set_scissor_rect(scissor.0, scissor.1, scissor.2, scissor.3);
            self.draw_scene(
                &mut pass,
                (viewport.scene.grid.is_some(), true),
                &ClipWindow::new(
                    viewport.view,
                    WHOLE_VIEW,
                    valid_scale(viewport.pixels_per_point),
                ),
            );
        }

        drop(pass);
        attachment.resolve(encoder);
    }

    fn note_drawn(&mut self, shown: Shown) {
        if let Some(targets) = self.targets.as_mut() {
            targets.kept.holding.drawn(shown);
        }
        #[cfg(test)]
        {
            self.work.view_passes += 1;
        }
    }

    pub fn set_linear_resolve(&mut self, allowed: bool) {
        if allowed != self.linear_resolve {
            self.linear_resolve = allowed;
            self.targets = None;
            self.targets_refused = None;
        }
    }

    pub fn image_sibling(&self, device: &wgpu::Device) -> Self {
        Self {
            format: self.format,
            sample_count: self.sample_count,
            shading: self.shading,
            view_layout: self.view_layout.clone(),
            grid_layout: self.grid_layout.clone(),
            styles_layout: self.styles_layout.clone(),
            pipelines: self.pipelines.clone(),
            set_aside: Vec::new(),
            view_uniform: Uniform::new(device, &self.view_layout, "view", VIEW_UNIFORM_SIZE),
            pick_view_uniform: Uniform::new(
                device,
                &self.view_layout,
                "pick view",
                VIEW_UNIFORM_SIZE,
            ),
            cross_view_uniform: Uniform::new(
                device,
                &self.view_layout,
                "cross view",
                VIEW_UNIFORM_SIZE,
            ),
            slope_view_uniform: Uniform::new(
                device,
                &self.view_layout,
                "slope view",
                VIEW_UNIFORM_SIZE,
            ),
            grid_uniform: Uniform::new(device, &self.grid_layout, "grid", GRID_UNIFORM_SIZE),
            quad_indices: self.quad_indices.clone(),
            batches: Vec::new(),
            lit: LitPicks::default(),
            batches_waiting: 0,
            batches_left_out: 0,
            upload_stopped: false,
            anchor: None,
            fill_order: FillOrder::default(),
            #[cfg(test)]
            work: Work::default(),
            copy: self.copy.clone(),
            mesh_pool: self.mesh_pool.sibling(),
            line_slabs: line_slabs(device),
            meshes: self.meshes.sibling(device),
            translucent: self.translucent.sibling(device),
            overlay: self.overlay.sibling(device),
            flat: self.flat.sibling(device),
            mesh_upload_bytes: self.mesh_upload_bytes,
            reflective: self.reflective.sibling(device),
            silhouettes: self.silhouettes.sibling(device),
            pictures: self.pictures.sibling(device),
            staging: Bytes::default(),
            targets: None,
            targets_refused: None,
            linear_resolve: self.linear_resolve,
            picking: Picking::new(device, DEPTH_FORMAT),
            pick_refused: false,
            pick_window: None,
            sectioned: false,
            light_pass: self.light_pass.sibling(device),
            light: LightUniform::NONE,
            occlusion: self.occlusion.sibling(device),
            occluded: OcclusionUniform::NONE,
            occlusion_view_uniform: Uniform::new(
                device,
                &self.view_layout,
                "occlusion view",
                VIEW_UNIFORM_SIZE,
            ),
            background: self.background,
        }
    }

    pub fn prepare_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        request: &ImageRequest<'_>,
        tile_side: u32,
    ) -> Option<ImagePlan> {
        let order = ChannelOrder::of(self.format)?;
        let size = request.size;
        let frame = ViewportFrame {
            rect: ViewportRect {
                x: 0.0,
                y: 0.0,
                width: size.width as f32,
                height: size.height as f32,
            },
            view: request.view,
            scene: request.scene,
            pick_at: None,
            pixels_per_point: request.pixels_per_point,
        };
        let occludes = request
            .scene
            .lighting
            .as_ref()
            .is_some_and(|lighting| lighting.occlusion > 0.0);
        let tile_side = match occludes {
            true => occluded_tile_side(tile_side, device.limits().max_texture_dimension_2d),
            false => tile_side,
        };
        let margined = |side: u32| margined_side(tile_side.min(side));

        let occlusion_size = (margined(size.width), margined(size.height));
        let faults = self
            .upload(
                device,
                queue,
                &frame,
                (UploadBudget::UNLIMITED, Some(occlusion_size)),
            )
            .faults;

        if (Faults {
            occlusion: false,
            ..faults
        })
        .any()
        {
            return None;
        }

        if faults.occlusion {
            log::warn!(
                "the graphics device refused the exported image's ambient occlusion, so the image is drawn without it"
            );
        }

        let targets = ImageTargets::new(
            device,
            (self.format, self.sample_count),
            wgpu::Extent3d {
                width: tile_side.min(size.width),
                height: tile_side.min(size.height),
                depth_or_array_layers: 1,
            },
            self.linear_resolve && request.background == Background::Viewport,
        );
        Some(ImagePlan {
            size,
            order,
            view: *request.view,
            anchor: self.anchor.unwrap_or_else(|| request.view.eye()),
            pixels_per_point: valid_scale(request.pixels_per_point),
            clear: match request.background {
                Background::Viewport => self.background,
                Background::Transparent => wgpu::Color::TRANSPARENT,
            },
            grid: request.scene.grid.is_some(),
            reflection: request.scene.reflection,
            section: request.scene.section.clone(),
            light: self.light,
            occluded: self.occluded.read_from(MOST_PIXELS),
            sky: request.background == Background::Viewport,
            targets,
            tile_side,
            occlusion_dropped: faults.occlusion,
        })
    }

    pub fn draw_tile(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        plan: &ImagePlan,
        tile: Tile,
        readback: &wgpu::Buffer,
    ) {
        let transform = image::tile_transform(tile, plan.size);
        let anchored = AnchoredView {
            view: &plan.view,
            anchor: plan.anchor,
        };
        let shading = (
            self.shading,
            plan.reflection,
            &plan.section[..],
            &plan.light,
            &plan.occluded,
        );

        view_uniform(
            &mut self.staging,
            &anchored,
            plan.pixels_per_point,
            shading,
            (transform, Strokes::Finished),
        );
        self.view_uniform.write(queue, &self.staging);

        if plan.light.bounces() {
            view_uniform(
                &mut self.staging,
                &anchored,
                plan.pixels_per_point,
                (
                    self.shading,
                    plan.reflection,
                    &plan.section[..],
                    &plan.light.crossing(),
                    &plan.occluded,
                ),
                (transform, Strokes::Finished),
            );
            self.cross_view_uniform.write(queue, &self.staging);
            view_uniform(
                &mut self.staging,
                &anchored,
                plan.pixels_per_point,
                (
                    self.shading,
                    plan.reflection,
                    &plan.section[..],
                    &plan.light.sloping(),
                    &plan.occluded,
                ),
                (transform, Strokes::Finished),
            );
            self.slope_view_uniform.write(queue, &self.staging);
        }

        if plan.occluded.occludes() {
            let margined = image::margined_tile_transform(tile, plan.size, MOST_PIXELS);

            view_uniform(
                &mut self.staging,
                &anchored,
                plan.pixels_per_point,
                shading,
                (margined, Strokes::Finished),
            );
            self.occlusion_view_uniform.write(queue, &self.staging);
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("image tile"),
        });

        self.draw_light_pass(&mut encoder);

        if plan.occluded.occludes() {
            let (across, down) = (margined_side(tile.width), margined_side(tile.height));

            let area = PassArea {
                viewport: [0.0, 0.0, across as f32, down as f32],
                scissor: [0, 0, across, down],
            };

            self.draw_occlusion(
                &mut encoder,
                &self.occlusion_view_uniform.bind_group,
                Some(area),
            );
        }

        let mut pass = plan.targets.begin_pass(&mut encoder, plan.clear);

        pass.set_viewport(0.0, 0.0, tile.width as f32, tile.height as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, tile.width, tile.height);
        self.draw_scene(
            &mut pass,
            (plan.grid, plan.sky),
            &ClipWindow::new(&plan.view, transform, plan.pixels_per_point),
        );
        drop(pass);
        plan.targets.attachment().resolve(&mut encoder);
        encoder.copy_texture_to_buffer(
            plan.targets.resolved.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(tile.row_pitch()),
                    rows_per_image: Some(tile.height),
                },
            },
            wgpu::Extent3d {
                width: tile.width,
                height: tile.height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
    }

    fn draw_light_pass(&self, encoder: &mut wgpu::CommandEncoder) {
        if !self.light.needs_light_pass() {
            return;
        }

        let Some(mut pass) = self.light_pass.begin_pass(encoder) else {
            return;
        };

        pass.set_bind_group(0, &self.view_uniform.bind_group, &[]);
        self.meshes.draw_all(&mut pass, &self.pipelines.shadows);
        drop(pass);

        if !self.light.bounces() {
            return;
        }

        for layer in 0..PEEL_LAYERS {
            let Some((mut pass, previous)) = self.light_pass.begin_peel_pass(encoder, layer) else {
                return;
            };

            pass.set_bind_group(0, &self.view_uniform.bind_group, &[]);
            pass.set_bind_group(2, previous, &[]);
            self.meshes.draw_all(&mut pass, &self.pipelines.peels);
        }

        let Some(mut pass) = self.light_pass.begin_cross_pass(encoder) else {
            return;
        };

        pass.set_bind_group(0, &self.cross_view_uniform.bind_group, &[]);
        self.meshes.draw_all(&mut pass, &self.pipelines.depths);
        drop(pass);

        let Some(mut pass) = self.light_pass.begin_slope_pass(encoder) else {
            return;
        };

        pass.set_bind_group(0, &self.slope_view_uniform.bind_group, &[]);
        self.meshes.draw_all(&mut pass, &self.pipelines.depths);
    }

    fn draw_occlusion(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::BindGroup,
        area: Option<PassArea>,
    ) {
        if !self.occluded.occludes() {
            return;
        }

        let passes = OcclusionPasses {
            view,
            occlusion: &self.pipelines.occlusion,
            blur: &self.pipelines.occlusion_blur,
            area,
        };

        self.occlusion.draw(encoder, &passes, |pass| {
            self.meshes.draw_all(pass, &self.pipelines.surfaces);

            if self.light.shows_floor() {
                pass.set_pipeline(&self.pipelines.floor_surfaces);
                pass.draw(0..3, 0..1);
            }
        });
    }

    fn draw_scene(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        (grid, sky): (bool, bool),
        window: &ClipWindow,
    ) {
        pass.set_bind_group(0, &self.view_uniform.bind_group, &[]);
        pass.set_bind_group(2, self.light_pass.bind_group(), &[]);
        pass.set_bind_group(3, self.occlusion.bind_group(), &[]);

        if sky && self.light.lit() {
            pass.set_pipeline(&self.pipelines.sky);
            pass.draw(0..3, 0..1);
        }

        let pipelines = &self.pipelines;
        let (meshes, flat, reflective) = if self.sectioned {
            (
                &pipelines.sectioned_meshes,
                &pipelines.sectioned_flat_meshes,
                &pipelines.sectioned_reflective_meshes,
            )
        } else {
            (
                &pipelines.meshes,
                &pipelines.flat_meshes,
                &pipelines.reflective_meshes,
            )
        };

        self.meshes.draw(pass, meshes, window);
        self.flat.draw(pass, flat, window);
        self.reflective.draw(pass, reflective, window);
        self.pictures
            .draw(pass, &self.pipelines.pictures_behind, false);
        self.translucent
            .draw(pass, &self.pipelines.translucent_meshes, window);
        self.overlay
            .draw(pass, &self.pipelines.overlay_meshes, window);
        self.pictures
            .draw(pass, &self.pipelines.pictures_in_front, true);
        self.quad_indices.bind(pass);
        self.silhouettes
            .draw(pass, &self.pipelines.silhouettes, window);

        let seen: Vec<&GpuBatch> = self
            .batches
            .iter()
            .filter(|batch| batch.seen_in(window))
            .collect();
        let mut lines = LineBinding::of(&self.pipelines.lines);

        for batch in &seen {
            batch.draw_shown_lines(pass, &mut lines);
        }

        let mut hidden_lines = LineBinding::of(&self.pipelines.hidden_lines);

        for batch in &seen {
            batch.draw_hidden_lines(pass, &mut hidden_lines);
        }

        self.silhouettes
            .draw_hidden(pass, &self.pipelines.hidden_silhouettes, window);

        let mut markers = Once::of(&self.pipelines.markers);

        for batch in &seen {
            batch.draw_markers(pass, &mut markers, batch.shown_markers);
        }

        if grid {
            pass.set_pipeline(&self.pipelines.grid);
            pass.set_bind_group(1, &self.grid_uniform.bind_group, &[]);
            pass.draw_indexed(0..gpu::QUAD_INDEX_COUNT, 0, 0..1);
        }

        self.draw_fills(pass, window);
    }

    fn draw_fills(&self, pass: &mut wgpu::RenderPass<'_>, window: &ClipWindow) {
        let mut bound = None;
        let mut behind = None;

        for draw in &self.fill_order.draws {
            let Some(batch) = self
                .batches
                .get(draw.slot)
                .filter(|batch| batch.seen_in(window))
            else {
                continue;
            };

            if behind != Some(draw.behind_faces) {
                pass.set_pipeline(if draw.behind_faces {
                    &self.pipelines.reference_fills
                } else {
                    &self.pipelines.fills
                });
                behind = Some(draw.behind_faces);
            }

            if bound != Some(draw.slot) {
                if !batch.bind_fills(pass, batch.fill_vertices) {
                    continue;
                }

                bound = Some(draw.slot);
            }

            pass.draw(draw.vertices.clone(), 0..1);
        }
    }

    fn draw_pick(&mut self, encoder: &mut wgpu::CommandEncoder, view: &View, cursor: DVec2) {
        let (Some(targets), Some(window)) = (self.picking.prepared(), self.pick_window) else {
            return;
        };
        let seen: Vec<&GpuBatch> = self
            .batches
            .iter()
            .filter(|batch| batch.seen_in(&window))
            .collect();
        let mut behind = begin_pick_pass(encoder, targets, "pick reference fills", true);

        behind.set_bind_group(0, &self.pick_view_uniform.bind_group, &[]);

        let mut reference_fills = Once::of(&self.pipelines.pick.reference_fills);

        for batch in &seen {
            batch.draw_pick_fills(
                &mut behind,
                &mut reference_fills,
                batch.reference_pick_fills(),
            );
        }

        self.pictures
            .draw_pick(&mut behind, &self.pipelines.pick.pictures);
        drop(behind);

        let mut pass = begin_pick_pass(encoder, targets, "pick", false);

        pass.set_bind_group(0, &self.pick_view_uniform.bind_group, &[]);

        let meshes = if self.sectioned {
            &self.pipelines.pick.sectioned_meshes
        } else {
            &self.pipelines.pick.meshes
        };

        self.meshes.draw(&mut pass, meshes, &window);
        self.flat.draw(&mut pass, meshes, &window);
        self.reflective.draw(&mut pass, meshes, &window);
        self.translucent
            .draw(&mut pass, &self.pipelines.pick.translucent_meshes, &window);

        let mut fills = Once::of(&self.pipelines.pick.fills);

        for batch in &seen {
            batch.draw_pick_fills(&mut pass, &mut fills, batch.nearer_pick_fills());
        }

        self.quad_indices.bind(&mut pass);

        let mut lines = LineBinding::of(&self.pipelines.pick.lines);

        for batch in &seen {
            batch.draw_all_lines(&mut pass, &mut lines);
        }

        let mut markers = Once::of(&self.pipelines.pick.markers);

        for batch in &seen {
            batch.draw_markers(&mut pass, &mut markers, batch.marker_count);
        }

        drop(pass);
        self.picking.encode_readback(encoder, *view, cursor);
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, needed: TargetSize) -> bool {
        let largest_side = device.limits().max_texture_dimension_2d;
        let size = needed.roomy(largest_side);
        let TargetSize { width, height, .. } = size;
        let current = self
            .targets
            .as_ref()
            .is_some_and(|targets| targets.size.holds(needed, largest_side));

        if current || self.targets_refused == Some(size) {
            return false;
        }

        let (targets, error) = gpu::scoped(device, || {
            SceneTargets::new(device, (self.format, self.sample_count), size, &self.copy)
        });
        match error {
            None => {
                self.targets = Some(targets);
                self.targets_refused = None;
                false
            }

            Some(error) => {
                log::warn!(
                    "the graphics device refused {width}x{height} viewport targets at {}x multisampling: {error}",
                    self.sample_count
                );
                self.targets = None;
                self.targets_refused = Some(size);
                true
            }
        }
    }

    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        viewport: &ViewportFrame<'_>,
        (mut budget, occlusion_size): (UploadBudget, Option<(u32, u32)>),
    ) -> Prepared {
        let mut faults = Faults::default();
        let view = viewport.view;
        let scene = viewport.scene;
        let anchored = AnchoredView {
            view,
            anchor: self.anchor_for(view),
        };

        let pixels_per_point = valid_scale(viewport.pixels_per_point);

        self.sectioned = !scene.section.is_empty();

        let mut changed = false;

        if let Some(grid) = &scene.grid {
            grid_uniform(&mut self.staging, grid, view);
            changed |= self.grid_uniform.write(queue, &self.staging);
        }

        let anchor = anchored.anchor;
        let batch_budget = budget;

        faults.meshes = [
            (&mut self.meshes, &scene.meshes),
            (&mut self.translucent, &scene.translucent_meshes),
            (&mut self.overlay, &scene.overlay_meshes),
            (&mut self.flat, &scene.flat_meshes),
            (&mut self.reflective, &scene.reflective_meshes),
        ]
        .into_iter()
        .fold(0, |refused: u32, (cache, instances)| {
            let upload = (&mut self.mesh_pool, &mut budget);
            refused.saturating_add(cache.prepare(device, queue, upload, instances, anchor))
        })
        .saturating_add(self.silhouettes.prepare(
            device,
            queue,
            &scene.silhouettes,
            anchor,
            &mut budget,
        ));
        self.mesh_pool.sweep(budget.is_stopped());

        let pictures = self
            .pictures
            .prepare(device, queue, &scene.pictures, anchor);

        faults.meshes = faults.meshes.saturating_add(pictures.refused);
        changed |= pictures.changed;
        changed |= [
            &self.meshes,
            &self.translucent,
            &self.overlay,
            &self.flat,
            &self.reflective,
        ]
        .into_iter()
        .any(MeshCache::changed)
            || self.silhouettes.changed();

        let environment = self.bind_environment((device, queue), scene);

        faults.environment = environment.newly_refused;
        changed |= environment.rebound;
        faults.light = self.light_scene(device, scene, view);
        faults.occlusion = self.occlude_scene(device, scene, view, occlusion_size);
        view_uniform(
            &mut self.staging,
            &anchored,
            pixels_per_point,
            (
                self.shading,
                scene.reflection,
                &scene.section,
                &self.light,
                &self.occluded,
            ),
            (WHOLE_VIEW, Strokes::Finished),
        );
        changed |= self.view_uniform.write(queue, &self.staging);

        if self.light.bounces() {
            view_uniform(
                &mut self.staging,
                &anchored,
                pixels_per_point,
                (
                    self.shading,
                    scene.reflection,
                    &scene.section,
                    &self.light.crossing(),
                    &self.occluded,
                ),
                (WHOLE_VIEW, Strokes::Finished),
            );
            self.cross_view_uniform.write(queue, &self.staging);
            view_uniform(
                &mut self.staging,
                &anchored,
                pixels_per_point,
                (
                    self.shading,
                    scene.reflection,
                    &scene.section,
                    &self.light.sloping(),
                    &self.occluded,
                ),
                (WHOLE_VIEW, Strokes::Finished),
            );
            self.slope_view_uniform.write(queue, &self.staging);
        }

        let prepared = viewport.pick_at.map(|cursor| {
            (
                cursor,
                self.picking
                    .prepare(device, PickWindow::for_scale(pixels_per_point)),
            )
        });
        let refused = matches!(prepared, Some((_, PickPrepared::Refused)));

        faults.picking = refused && !self.pick_refused;
        self.pick_refused = refused;
        self.pick_window = None;

        if let Some((cursor, PickPrepared::Ready(window))) = prepared {
            let transform = picking::pick_transform(cursor, view.size(), window);

            self.pick_window = Some(ClipWindow::new(view, transform, pixels_per_point));
            view_uniform(
                &mut self.staging,
                &anchored,
                pixels_per_point,
                (
                    self.shading,
                    scene.reflection,
                    &scene.section,
                    &self.light,
                    &self.occluded,
                ),
                (transform, Strokes::Bare),
            );
            self.pick_view_uniform.write(queue, &self.staging);
        }

        let (batches_changed, refused_batches) =
            self.upload_batches(device, queue, &scene.batches, (anchor, batch_budget));

        faults.batches = refused_batches;

        let restyled = self.restyle_batches(queue, &scene.lit, batches_changed);

        for batch in &mut self.batches {
            batch.choose_level(view);
        }

        let reordered = self.order_fills(Facing::of(view), batches_changed);
        Prepared {
            faults,
            changed: changed || batches_changed || restyled || reordered,
        }
    }

    fn bind_environment(
        &mut self,
        gpu: (&wgpu::Device, &wgpu::Queue),
        scene: &Scene,
    ) -> EnvironmentBound {
        let wanted = scene
            .backdrop
            .as_ref()
            .filter(|_| scene.lighting.is_some())
            .map(|backdrop| &backdrop.environment);
        self.light_pass.bind_environment(gpu, wanted)
    }

    fn light_scene(&mut self, device: &wgpu::Device, scene: &Scene, view: &View) -> bool {
        let Some(lighting) = &scene.lighting else {
            self.light = LightUniform::NONE;
            return false;
        };
        let toward_light = lighting.direction.toward_light(view);
        let ready = match lighting.needs_light_pass() {
            true => self.light_pass.ensure(device),
            false => LightPassReady::Refused,
        };
        let casters: Vec<[Point3; 8]> = self.meshes.placed_corners().collect();
        let ground = Ground::under(&casters);

        let (frame, cross, slope) = match ready {
            LightPassReady::Ready => {
                let shadows = ground
                    .map(|ground| ground.shadows_of(toward_light, &casters))
                    .unwrap_or_default();
                let frame = LightFrame::fitted(
                    toward_light,
                    view.eye(),
                    casters.iter().chain(&shadows).copied(),
                    SHADOW_MAP_SIDE,
                );
                let cross = LightFrame::crossing(toward_light, view.eye(), casters.iter().copied());
                let slope = LightFrame::sloping(toward_light, view.eye(), casters.iter().copied());
                (frame, cross, slope)
            }

            LightPassReady::Refused | LightPassReady::NewlyRefused => (None, None, None),
        };
        let environment = scene.backdrop.as_ref().map_or([0.0; 4], |backdrop| {
            self.light_pass
                .environment_uniform(backdrop.turn, backdrop.stops)
        });

        self.light = LightUniform::of(
            (lighting, view),
            toward_light,
            (frame, (cross, slope), ground),
        )
        .with_environment(environment);
        matches!(ready, LightPassReady::NewlyRefused)
    }

    fn occlude_scene(
        &mut self,
        device: &wgpu::Device,
        scene: &Scene,
        view: &View,
        size: Option<(u32, u32)>,
    ) -> bool {
        let Some(lighting) = &scene.lighting else {
            self.occluded = OcclusionUniform::NONE;
            return false;
        };
        let strength = lighting.occlusion;
        let ready = match size.filter(|_| strength > 0.0) {
            Some(size) => self.occlusion.ensure(device, size),
            None => OcclusionReady::Refused,
        };

        let applied = match ready {
            OcclusionReady::Ready => strength,
            OcclusionReady::Refused | OcclusionReady::NewlyRefused => 0.0,
        };

        self.occluded = OcclusionUniform::of(applied, view, self.meshes.placed_corners());
        matches!(ready, OcclusionReady::NewlyRefused)
    }

    fn anchor_for(&mut self, view: &View) -> Point3 {
        let eye = view.eye();
        let reach = reanchor_reach(view);

        let anchor = self
            .anchor
            .filter(|anchor| anchor.distance(eye) <= reach)
            .unwrap_or(eye);

        self.anchor = Some(anchor);
        anchor
    }

    fn upload_batches(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batches: &[Arc<Batch>],
        (anchor, mut budget): (Point3, UploadBudget),
    ) -> (bool, u32) {
        let unchanged = self.batches_waiting == 0
            && self.batches.len() == batches.len()
            && self
                .batches
                .iter()
                .zip(batches)
                .all(|(gpu, batch)| gpu.holds(batch, anchor));

        if unchanged {
            return (false, 0);
        }

        if self
            .batches
            .iter()
            .any(|gpu| gpu.shown.is_some() && gpu.anchor != anchor)
        {
            budget = UploadBudget::UNLIMITED;
        }

        let stopped = budget.is_stopped();
        let before = (stopped || self.batches_left_out > 0).then(|| self.shown_keys());
        let wanted: AHashSet<usize> = batches.iter().map(batch_key).collect();
        let mut kept: AHashMap<usize, GpuBatch> = AHashMap::new();
        let mut spare: Vec<GpuBatch> = Vec::new();

        for gpu in self.batches.drain(..) {
            let key = gpu.shown.as_ref().map(batch_key);
            match key {
                Some(key) if gpu.anchor == anchor && wanted.contains(&key) => {
                    if let Some(twin) = kept.insert(key, gpu) {
                        spare.push(twin);
                    }
                }

                Some(_) | None => spare.push(gpu),
            }
        }

        let mut refused = 0;
        let mut uploaded_any = false;

        self.batches_waiting = 0;
        self.batches_left_out = 0;

        for batch in batches {
            if let Some(gpu) = kept.remove(&batch_key(batch)) {
                self.batches.push(gpu);
                continue;
            }

            if stopped {
                self.batches_left_out += 1;
                continue;
            }

            let affordable = budget.grant(1, GpuBatch::upload_bytes(batch)) == 1;

            if !affordable && uploaded_any {
                self.batches_waiting += 1;
                continue;
            }

            if !affordable {
                budget = UploadBudget::of(0);
            }

            uploaded_any = true;

            let mut gpu = spare.pop().unwrap_or_else(GpuBatch::empty);
            let slot = self.batches.len();

            let ((), error) = gpu::scoped(device, || {
                gpu.upload(
                    device,
                    queue,
                    Uploaded {
                        batch,
                        anchor,
                        slot,
                        styles: &self.styles_layout,
                        slabs: &mut self.line_slabs,
                        staging: &mut self.staging,
                    },
                );
            });

            if let Some(error) = error {
                log::warn!(
                    "the graphics device refused a batch of {} lines, {} markers and {} fills, so it is not drawn: {error}",
                    batch.line_count(),
                    batch.markers.len(),
                    batch.fills.len()
                );
                gpu = GpuBatch::refused(batch, anchor);
                self.line_slabs.release_unused();
                refused += 1;
            }

            self.batches.push(gpu);
            #[cfg(test)]
            {
                self.work.uploads += 1;
            }
        }

        drop(spare);
        self.line_slabs.release_unused();

        let changed = match before {
            Some(before) => uploaded_any || before != self.shown_keys(),
            None => true,
        };
        (changed, refused)
    }

    fn restyle_batches(&mut self, queue: &wgpu::Queue, lit: &LitPicks, uploaded: bool) -> bool {
        if !uploaded && self.lit.is(lit) {
            return false;
        }

        self.lit = lit.clone();

        let mut restyled = false;

        for batch in &mut self.batches {
            let work = batch.restyle(queue, &mut self.staging, lit);

            restyled |= work.any();
            #[cfg(test)]
            {
                self.work.restyled_rows += work.rows;
                self.work.restyled_markers += work.markers;
                self.work.restyled_fills += work.fills;
            }
        }
        restyled
    }

    fn shown_keys(&self) -> Vec<Option<usize>> {
        self.batches
            .iter()
            .map(|gpu| gpu.shown.as_ref().map(batch_key))
            .collect()
    }

    fn order_fills(&mut self, facing: Facing, changed: bool) -> bool {
        let order = &mut self.fill_order;

        if !changed && order.sorted_for == Some(facing) {
            return false;
        }

        order.spans.clear();
        order
            .spans
            .extend(self.batches.iter().enumerate().flat_map(|(slot, batch)| {
                batch.fill_spans.iter().map(move |span| FillSpan {
                    slot,
                    ..span.clone()
                })
            }));
        sort_back_to_front(&mut order.spans, facing);
        coalesce(&order.spans, &mut order.draws);
        order.sorted_for = Some(facing);

        #[cfg(test)]
        {
            self.work.sorts += 1;
        }
        true
    }

    #[cfg(test)]
    pub fn work(&self) -> Work {
        self.work
    }

    #[cfg(test)]
    pub fn instances(&self) -> [(u64, u64); 2] {
        self.batches
            .iter()
            .fold([(0, 0); 2], |[lines, markers], batch| {
                [
                    (
                        lines.0 + batch.line_segments.0,
                        lines.1 + batch.line_segments.1,
                    ),
                    (
                        markers.0 + u64::from(batch.shown_markers),
                        markers.1 + u64::from(batch.marker_count),
                    ),
                ]
            })
    }

    #[cfg(test)]
    pub fn mesh_slabs(&self) -> usize {
        self.mesh_pool.slab_count()
    }

    #[cfg(test)]
    pub fn packed_batches(&self) -> usize {
        self.batches
            .iter()
            .filter(|batch| batch.lines.as_ref().is_some_and(LinePoints::is_packed))
            .count()
    }

    #[cfg(test)]
    pub fn silhouette_triangles(&self) -> usize {
        self.silhouettes.triangles()
    }

    #[cfg(test)]
    pub fn uploaded(&self) -> Vec<Option<Arc<Batch>>> {
        self.batches
            .iter()
            .map(|batch| batch.shown.clone())
            .collect()
    }

    #[cfg(test)]
    pub fn drawn_levels(&self) -> Vec<(usize, u32)> {
        self.batches
            .iter()
            .map(|batch| {
                (
                    batch.level,
                    batch.drawn_level().map_or(0, |level| level.shown),
                )
            })
            .collect()
    }

    #[cfg(test)]
    pub fn anchor(&self) -> Option<Point3> {
        self.anchor
    }

    #[cfg(test)]
    pub fn fill_draws(&self) -> Vec<(usize, Range<u32>)> {
        self.fill_order
            .draws
            .iter()
            .map(|draw| (draw.slot, draw.vertices.clone()))
            .collect()
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub uploads: usize,
    pub sorts: usize,
    pub pipeline_builds: usize,
    pub view_passes: usize,
    pub restyled_rows: usize,
    pub restyled_markers: usize,
    pub restyled_fills: usize,
}

#[derive(Debug, Default)]
struct Prepared {
    faults: Faults,
    changed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Strokes {
    Finished,
    Bare,
}

impl Strokes {
    fn uniform_flag(self) -> f32 {
        match self {
            Self::Finished => 1.0,
            Self::Bare => 0.0,
        }
    }
}

struct AnchoredView<'a> {
    view: &'a View,
    anchor: Point3,
}

fn clear_surface(
    encoder: &mut wgpu::CommandEncoder,
    surface: &SurfaceTarget<'_>,
    background: wgpu::Color,
) {
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("viewport background"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: surface.view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(background),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    }));
}

fn sort_back_to_front(spans: &mut [FillSpan], facing: Facing) {
    let depth = |span: &FillSpan| {
        span.centroid
            .map_or(f64::NEG_INFINITY, |centroid| facing.depth(centroid))
    };

    spans.sort_by(|a, b| {
        a.in_front
            .cmp(&b.in_front)
            .then(depth(b).total_cmp(&depth(a)))
    });
}

fn coalesce(spans: &[FillSpan], draws: &mut Vec<FillDraw>) {
    draws.clear();

    for span in spans {
        match draws.last_mut() {
            Some(draw)
                if draw.slot == span.slot
                    && draw.behind_faces == span.behind_faces
                    && draw.vertices.end == span.vertices.start =>
            {
                draw.vertices.end = span.vertices.end;
            }

            _ => draws.push(FillDraw {
                slot: span.slot,
                vertices: span.vertices.clone(),
                behind_faces: span.behind_faces,
            }),
        }
    }
}

struct Layouts<'a> {
    view: &'a wgpu::BindGroupLayout,
    grid: &'a wgpu::BindGroupLayout,
    styles: &'a wgpu::BindGroupLayout,
    mesh: &'a wgpu::BindGroupLayout,
    silhouette: &'a wgpu::BindGroupLayout,
    picture: &'a wgpu::BindGroupLayout,
    shadow: &'a wgpu::BindGroupLayout,
    peel: &'a wgpu::BindGroupLayout,
    occlusion: &'a OcclusionLayouts,
}

impl Pipelines {
    fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sample_count: u32,
        layouts: &Layouts<'_>,
        reused_picking: Option<&PickPipelines>,
    ) -> Self {
        let module = device.create_shader_module(wgpu::include_wgsl!("viewport.wgsl"));
        let pipeline_layout = |label, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let scene_layout = pipeline_layout("scene", &[Some(layouts.view)]);
        let line_pipeline_layout =
            pipeline_layout("lines", &[Some(layouts.view), Some(layouts.styles)]);
        let fill_pipeline_layout =
            pipeline_layout("fills", &[Some(layouts.view), Some(layouts.styles)]);
        let grid_pipeline_layout =
            pipeline_layout("grid", &[Some(layouts.view), Some(layouts.grid)]);
        let mesh_pipeline_layout =
            pipeline_layout("mesh", &[Some(layouts.view), Some(layouts.mesh)]);
        let lit_mesh_pipeline_layout = pipeline_layout(
            "lit mesh",
            &[
                Some(layouts.view),
                Some(layouts.mesh),
                Some(layouts.shadow),
                Some(&layouts.occlusion.shading),
            ],
        );
        let peel_pipeline_layout = pipeline_layout(
            "peeled depth",
            &[Some(layouts.view), Some(layouts.mesh), Some(layouts.peel)],
        );
        let sky_pipeline_layout = pipeline_layout(
            "sky",
            &[
                Some(layouts.view),
                None,
                Some(layouts.shadow),
                Some(&layouts.occlusion.shading),
            ],
        );
        let occlusion_pipeline_layout = pipeline_layout(
            "occlusion",
            &[Some(layouts.view), Some(&layouts.occlusion.surfaces)],
        );
        let occlusion_blur_pipeline_layout = pipeline_layout(
            "occlusion blur",
            &[Some(layouts.view), Some(&layouts.occlusion.raw)],
        );
        let silhouette_pipeline_layout = pipeline_layout(
            "silhouette",
            &[Some(layouts.view), Some(layouts.silhouette)],
        );
        let picture_pipeline_layout =
            pipeline_layout("picture", &[Some(layouts.view), Some(layouts.picture)]);

        let marker_attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4, 2 => Float32, 3 => Uint32, 4 => Uint32];
        let fill_attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32];
        let mesh_attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm16x2, 2 => Uint32];
        let silhouette_attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Snorm16x2, 4 => Snorm16x2, 5 => Snorm16x2];
        let line_points = LinePointAttributes::new();
        let lines = line_points.layouts();
        let markers = [Some(wgpu::VertexBufferLayout {
            array_stride: MARKER_STRIDE,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &marker_attributes,
        })];
        let fills = [Some(wgpu::VertexBufferLayout {
            array_stride: FILL_VERTEX_STRIDE,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &fill_attributes,
        })];

        let meshes = [Some(wgpu::VertexBufferLayout {
            array_stride: MESH_VERTEX_STRIDE,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &mesh_attributes,
        })];

        let silhouettes = [Some(wgpu::VertexBufferLayout {
            array_stride: SILHOUETTE_STRIDE,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &silhouette_attributes,
        })];

        let color_target = [Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let pick_targets = [
            Some(wgpu::ColorTargetState::from(picking::ID_FORMAT)),
            Some(wgpu::ColorTargetState::from(picking::DEPTH_VALUE_FORMAT)),
        ];
        let picture = |label, depth_compare| {
            build_pipeline(
                device,
                &PipelineSpec {
                    label,
                    layout: &picture_pipeline_layout,
                    module: &module,
                    vertex: "vs_picture",
                    buffers: &[],
                    fragment: "fs_picture",
                    targets: &color_target,
                    depth_write: false,
                    depth_compare,
                    bias: wgpu::DepthBiasState::default(),
                    sample_count,
                },
            )
        };
        let bias_of = |label: &str, vertex: &str| match (label, vertex) {
            (_, "vs_mesh") if label.starts_with(SECTIONED_LABEL) => wgpu::DepthBiasState::default(),
            (_, "vs_mesh") => FACE_DEPTH_BIAS,

            ("reference fills" | "pick reference fills", _) | (_, "vs_grid") => {
                BEHIND_FACES_DEPTH_BIAS
            }

            _ => wgpu::DepthBiasState::default(),
        };

        let color = |label, layout, vertex, buffers, fragment, depth_write| {
            build_pipeline(
                device,
                &PipelineSpec {
                    label,
                    layout,
                    module: &module,
                    vertex,
                    buffers,
                    fragment,
                    targets: &color_target,
                    depth_write,
                    depth_compare: wgpu::CompareFunction::GreaterEqual,
                    bias: bias_of(label, vertex),
                    sample_count,
                },
            )
        };
        let hidden = |label, layout, vertex, buffers| {
            build_pipeline(
                device,
                &PipelineSpec {
                    label,
                    layout,
                    module: &module,
                    vertex,
                    buffers,
                    fragment: "fs_line",
                    targets: &color_target,
                    depth_write: false,
                    depth_compare: wgpu::CompareFunction::Less,
                    bias: wgpu::DepthBiasState::default(),
                    sample_count,
                },
            )
        };
        let pick_pipeline = |label, layout, vertex, buffers, fragment, depth_write| {
            build_pipeline(
                device,
                &PipelineSpec {
                    label,
                    layout,
                    module: &module,
                    vertex,
                    buffers,
                    fragment,
                    targets: &pick_targets,
                    depth_write,
                    depth_compare: wgpu::CompareFunction::GreaterEqual,
                    bias: bias_of(label, vertex),
                    sample_count: 1,
                },
            )
        };

        Self {
            meshes: color(
                "meshes",
                &lit_mesh_pipeline_layout,
                "vs_mesh",
                &meshes,
                "fs_mesh_solid",
                true,
            ),
            sectioned_meshes: color(
                "sectioned meshes",
                &lit_mesh_pipeline_layout,
                "vs_mesh",
                &meshes,
                "fs_mesh_sectioned",
                true,
            ),
            sectioned_flat_meshes: color(
                "sectioned flat meshes",
                &lit_mesh_pipeline_layout,
                "vs_mesh",
                &meshes,
                "fs_color_sectioned",
                true,
            ),
            sectioned_reflective_meshes: color(
                "sectioned reflective meshes",
                &lit_mesh_pipeline_layout,
                "vs_mesh",
                &meshes,
                "fs_reflective_sectioned",
                true,
            ),
            translucent_meshes: color(
                "translucent meshes",
                &lit_mesh_pipeline_layout,
                "vs_mesh",
                &meshes,
                "fs_mesh",
                false,
            ),
            overlay_meshes: build_pipeline(
                device,
                &PipelineSpec {
                    label: "overlay meshes",
                    layout: &lit_mesh_pipeline_layout,
                    module: &module,
                    vertex: "vs_mesh",
                    buffers: &meshes,
                    fragment: "fs_mesh",
                    targets: &color_target,
                    depth_write: false,
                    depth_compare: wgpu::CompareFunction::Always,
                    bias: wgpu::DepthBiasState::default(),
                    sample_count,
                },
            ),
            flat_meshes: color(
                "flat meshes",
                &mesh_pipeline_layout,
                "vs_mesh",
                &meshes,
                "fs_color",
                true,
            ),
            reflective_meshes: color(
                "reflective meshes",
                &mesh_pipeline_layout,
                "vs_mesh",
                &meshes,
                "fs_reflective",
                true,
            ),
            silhouettes: color(
                "silhouettes",
                &silhouette_pipeline_layout,
                "vs_silhouette",
                &silhouettes,
                "fs_line",
                true,
            ),
            lines: color(
                "lines",
                &line_pipeline_layout,
                "vs_line",
                &lines,
                "fs_line",
                true,
            ),
            hidden_lines: hidden(
                "hidden lines",
                &line_pipeline_layout,
                "vs_hidden_line",
                &lines,
            ),
            hidden_silhouettes: hidden(
                "hidden silhouettes",
                &silhouette_pipeline_layout,
                "vs_hidden_silhouette",
                &silhouettes,
            ),
            markers: color(
                "markers",
                &scene_layout,
                "vs_marker",
                &markers,
                "fs_marker",
                true,
            ),
            fills: color(
                "fills",
                &fill_pipeline_layout,
                "vs_fill",
                &fills,
                "fs_fill",
                false,
            ),
            reference_fills: color(
                "reference fills",
                &fill_pipeline_layout,
                "vs_fill",
                &fills,
                "fs_fill",
                false,
            ),
            grid: color(
                "grid",
                &grid_pipeline_layout,
                "vs_grid",
                &[],
                "fs_grid",
                false,
            ),
            pictures_behind: picture("pictures behind", wgpu::CompareFunction::GreaterEqual),
            pictures_in_front: picture("pictures in front", wgpu::CompareFunction::Always),
            shadows: shadow_pipeline(device, &module, &mesh_pipeline_layout, &meshes),
            peels: peel_pipeline(device, &module, &peel_pipeline_layout, &meshes),
            depths: depth_pipeline(device, &module, &mesh_pipeline_layout, &meshes),
            sky: build_pipeline(
                device,
                &PipelineSpec {
                    label: "sky",
                    layout: &sky_pipeline_layout,
                    module: &module,
                    vertex: "vs_sky",
                    buffers: &[],
                    fragment: "fs_sky",
                    targets: &color_target,
                    depth_write: false,
                    depth_compare: wgpu::CompareFunction::Always,
                    bias: wgpu::DepthBiasState::default(),
                    sample_count,
                },
            ),
            surfaces: surfaces_pipeline(
                device,
                (&module, &mesh_pipeline_layout),
                &meshes,
                FACE_DEPTH_BIAS,
            ),
            floor_surfaces: floor_surfaces_pipeline(device, (&module, &scene_layout)),
            occlusion: screen_pipeline(
                device,
                (&module, &occlusion_pipeline_layout),
                "ambient occlusion",
                "fs_occlusion",
            ),
            occlusion_blur: screen_pipeline(
                device,
                (&module, &occlusion_blur_pipeline_layout),
                "ambient occlusion blur",
                "fs_occlusion_blur",
            ),
            pick: reused_picking.cloned().unwrap_or_else(|| PickPipelines {
                lines: pick_pipeline(
                    "pick lines",
                    &line_pipeline_layout,
                    "vs_line",
                    &lines,
                    "fs_pick",
                    true,
                ),
                markers: pick_pipeline(
                    "pick markers",
                    &scene_layout,
                    "vs_marker",
                    &markers,
                    "fs_marker_pick",
                    true,
                ),
                fills: pick_pipeline(
                    "pick fills",
                    &fill_pipeline_layout,
                    "vs_fill",
                    &fills,
                    "fs_pick",
                    false,
                ),
                reference_fills: pick_pipeline(
                    "pick reference fills",
                    &fill_pipeline_layout,
                    "vs_fill",
                    &fills,
                    "fs_pick",
                    true,
                ),
                meshes: pick_pipeline(
                    "pick meshes",
                    &mesh_pipeline_layout,
                    "vs_mesh",
                    &meshes,
                    "fs_mesh_pick",
                    true,
                ),
                sectioned_meshes: pick_pipeline(
                    "sectioned pick meshes",
                    &mesh_pipeline_layout,
                    "vs_mesh",
                    &meshes,
                    "fs_mesh_pick_sectioned",
                    true,
                ),
                translucent_meshes: pick_pipeline(
                    "pick translucent meshes",
                    &mesh_pipeline_layout,
                    "vs_mesh",
                    &meshes,
                    "fs_pick",
                    true,
                ),
                pictures: pick_pipeline(
                    "pick pictures",
                    &picture_pipeline_layout,
                    "vs_picture",
                    &[],
                    "fs_picture_pick",
                    true,
                ),
            }),
        }
    }
}

struct PipelineSpec<'a> {
    label: &'a str,
    layout: &'a wgpu::PipelineLayout,
    module: &'a wgpu::ShaderModule,
    vertex: &'a str,
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    fragment: &'a str,
    targets: &'a [Option<wgpu::ColorTargetState>],
    depth_write: bool,
    depth_compare: wgpu::CompareFunction,
    bias: wgpu::DepthBiasState,
    sample_count: u32,
}

fn build_pipeline(device: &wgpu::Device, spec: &PipelineSpec<'_>) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(spec.label),
        layout: Some(spec.layout),
        vertex: wgpu::VertexState {
            module: spec.module,
            entry_point: Some(spec.vertex),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: spec.buffers,
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(spec.depth_write),
            depth_compare: Some(spec.depth_compare),
            stencil: wgpu::StencilState::default(),
            bias: spec.bias,
        }),
        multisample: wgpu::MultisampleState {
            count: spec.sample_count,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: spec.module,
            entry_point: Some(spec.fragment),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: spec.targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

struct LinePointAttributes {
    previous: [wgpu::VertexAttribute; 2],
    start: [wgpu::VertexAttribute; 4],
    end: [wgpu::VertexAttribute; 2],
    next: [wgpu::VertexAttribute; 1],
}

impl LinePointAttributes {
    const ALONG: u64 = 12;
    const PICK: u64 = 16;
    const WORD: u64 = 20;

    fn new() -> Self {
        let attribute = |shader_location, format, offset| wgpu::VertexAttribute {
            format,
            offset,
            shader_location,
        };
        let position = |location| attribute(location, wgpu::VertexFormat::Float32x3, 0);
        let word = |location| attribute(location, wgpu::VertexFormat::Uint32, Self::WORD);
        Self {
            previous: [position(0), word(1)],
            start: [
                position(2),
                attribute(3, wgpu::VertexFormat::Float32, Self::ALONG),
                attribute(4, wgpu::VertexFormat::Uint32, Self::PICK),
                word(5),
            ],
            end: [position(6), word(7)],
            next: [position(8)],
        }
    }

    fn layouts(&self) -> [Option<wgpu::VertexBufferLayout<'_>>; LINE_POINT_SLOTS as usize] {
        let layout = |attributes| {
            Some(wgpu::VertexBufferLayout {
                array_stride: LINE_POINT_STRIDE,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes,
            })
        };
        [
            layout(&self.previous),
            layout(&self.start),
            layout(&self.end),
            layout(&self.next),
        ]
    }
}

fn marker_record(marker: &Marker, anchor: Point3) -> [u8; MARKER_BYTES] {
    gpu::record(|record| {
        record
            .vec3(relative_to_eye(marker.position, anchor))
            .unorm8x4(marker.color.to_array())
            .f32(marker.diameter)
            .u32(PickId::raw(marker.pick))
            .u32(marker.layer.flags());
    })
}

fn fill_vertex_count(fill: &Fill) -> u32 {
    u32::try_from(fill.triangles.len().saturating_mul(3)).unwrap_or(u32::MAX)
}

fn fill_texel(fill: &Fill) -> StyleTexel {
    [
        pack_color(fill.color),
        PickId::raw(fill.pick),
        fill.layer.flags(),
        0,
    ]
}

fn index_word(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

fn fill_vertices(
    fill: &Fill,
    anchor: Point3,
    style: u32,
) -> impl Iterator<Item = [u8; FILL_VERTEX_BYTES]> + '_ {
    fill.triangles.iter().flatten().map(move |corner| {
        gpu::record(|record| {
            record.vec3(relative_to_eye(*corner, anchor)).u32(style);
        })
    })
}

fn reanchor_reach(view: &View) -> f64 {
    let distance = view.viewpoint().distance;
    let pixel = view.units_per_pixel_at(distance);
    let within_error = ANCHOR_ERROR_PIXELS * pixel / F32_ROUNDING;
    (REANCHOR_DISTANCES * distance).max(within_error)
}

pub fn relative_to_eye(point: Point3, eye: Point3) -> Vec3 {
    (point - eye).as_vec3()
}

fn count(uploaded: u64) -> u32 {
    u32::try_from(uploaded).unwrap_or(u32::MAX)
}

fn valid_scale(pixels_per_point: f32) -> f32 {
    if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    }
}

fn view_uniform(
    bytes: &mut Bytes,
    anchored: &AnchoredView<'_>,
    pixels_per_point: f32,
    (shading, reflection, section, light, occluded): (
        Shading,
        Reflection,
        &[SectionPlane],
        &LightUniform,
        &OcclusionUniform,
    ),
    (transform, strokes): ([f32; 4], Strokes),
) {
    let [across, along] = reflection.uniform();
    let view = anchored.view;
    let size = view.size();

    bytes.clear();
    bytes
        .mat4(view.rotation_projection().as_mat4())
        .vec4(view.forward().as_vec3(), view.near_plane() as f32)
        .floats(&[
            size.x as f32,
            size.y as f32,
            pixels_per_point,
            if view.is_orthographic() { 1.0 } else { 0.0 },
        ])
        .floats(&transform)
        .vec4(key_light(view).as_vec3(), shading.uniform_flag())
        .vec4(fill_light(view).as_vec3(), strokes.uniform_flag())
        .vec4(relative_to_eye(anchored.anchor, view.eye()), 0.0)
        .floats(&across)
        .floats(&along);
    section_uniform(bytes, view, pixels_per_point, section);
    light.write(bytes);
    occluded.write(bytes);
}

fn section_uniform(
    bytes: &mut Bytes,
    view: &View,
    pixels_per_point: f32,
    section: &[SectionPlane],
) {
    let eye = view.eye();
    let distance = view.viewpoint().distance;
    let planes = section.get(..MAX_SECTION_PLANES).unwrap_or(section);
    let spacing = hatch_spacing(
        view.units_per_pixel_at(distance) * f64::from(pixels_per_point) * HATCH_SPACING_POINTS,
    );

    bytes.floats(&[
        planes.len() as f32,
        section_slack(distance) as f32,
        0.0,
        0.0,
    ]);

    for index in 0..MAX_SECTION_PLANES {
        match planes.get(index) {
            Some(section) => {
                let normal = section.plane.normal();

                bytes.vec4(
                    normal.as_vec3(),
                    normal.dot(section.plane.origin() - eye) as f32,
                );
            }

            None => {
                bytes.floats(&[0.0; 4]);
            }
        }
    }

    for index in 0..MAX_SECTION_PLANES {
        match planes
            .get(index)
            .filter(|section| section.cut_face == CutFace::Hatched)
        {
            Some(section) => {
                let plane = section.plane;
                let across =
                    (plane.x_axis() + plane.y_axis()).normalize_or(plane.x_axis()) / spacing;

                let phase = across.dot(eye - plane.origin()).rem_euclid(1.0);

                bytes.vec4(across.as_vec3(), phase as f32);
            }

            None => {
                bytes.floats(&[0.0; 4]);
            }
        }
    }
}

fn hatch_spacing(wanted: f64) -> f64 {
    if wanted.is_finite() && wanted > 0.0 {
        2f64.powf(wanted.log2().ceil())
    } else {
        1.0
    }
}

fn key_light(view: &View) -> Vector3 {
    let viewpoint = view.viewpoint();
    (-viewpoint.forward() + viewpoint.up() * KEY_LIGHT_UP - viewpoint.right() * KEY_LIGHT_LEFT)
        .normalize_or(-viewpoint.forward())
}

fn fill_light(view: &View) -> Vector3 {
    let viewpoint = view.viewpoint();
    (-viewpoint.forward() - viewpoint.up() * FILL_LIGHT_DOWN + viewpoint.right() * FILL_LIGHT_RIGHT)
        .normalize_or(-viewpoint.forward())
}

pub fn grid_spacing(scale: f64) -> f64 {
    10f64.powf((scale / GRID_CELLS_ACROSS_SCALE).log10().floor())
}

fn grid_scale(plane: &Plane, view: &View) -> f64 {
    let distance = view.viewpoint().distance;
    let height = match view.projection() {
        Projection::Perspective => plane.signed_distance(view.eye()).abs(),
        Projection::Orthographic => distance,
    };
    height
        .max(distance * GRID_MIN_SCALE_PER_DISTANCE)
        .max(f64::MIN_POSITIVE)
}

fn grid_minor_spacing(grid: &Grid, view: &View) -> f64 {
    grid_spacing(grid_scale(&grid.plane, view))
}

fn grid_cell_points(
    plane: &Plane,
    view: &View,
    spacing: f64,
    pixels_per_point: f64,
) -> Option<f64> {
    let foot = plane.to_local(view.viewpoint().target);
    let origin = view.project(plane.to_world(foot))?;

    let across = |step: Point2| {
        view.project(plane.to_world(foot + step))
            .map(|pixel| pixel.distance(origin))
    };
    let along_x = across(Point2::new(spacing, 0.0))?;
    let along_y = across(Point2::new(0.0, spacing))?;
    Some(along_x.min(along_y) / pixels_per_point)
}

pub fn grid_snap_spacing(grid: &Grid, view: &View, pixels_per_point: f64) -> f64 {
    let minor = grid_minor_spacing(grid, view);
    let cell_points = grid_cell_points(&grid.plane, view, minor, pixels_per_point);
    let level = (0..GRID_COARSEST_LEVEL)
        .find(|level| {
            cell_points.is_some_and(|points| {
                points * GRID_LEVEL_RATIO.powi(*level) >= GRID_FULL_CELL_POINTS
            })
        })
        .unwrap_or(GRID_COARSEST_LEVEL);
    minor * GRID_LEVEL_RATIO.powi(level)
}

fn grid_uniform(bytes: &mut Bytes, grid: &Grid, view: &View) {
    let plane = grid.plane;
    let eye = view.eye();
    let scale = grid_scale(&plane, view);
    let spacing = grid_spacing(scale);
    let snap = spacing * 100.0;

    let foot = plane.to_local(eye);
    let snapped = Point2::new(
        (foot.x / snap).round() * snap,
        (foot.y / snap).round() * snap,
    );
    let extent = scale * GRID_EXTENT_PER_SCALE;

    bytes.clear();
    bytes
        .vec4(relative_to_eye(plane.to_world(snapped), eye), extent as f32)
        .vec4(plane.x_axis().as_vec3(), spacing as f32)
        .vec4(plane.y_axis().as_vec3(), extent as f32)
        .floats(&grid.color.to_array());
}

fn begin_pick_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    targets: &PickTargets,
    label: &'static str,
    first: bool,
) -> wgpu::RenderPass<'a> {
    let load = if first {
        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
    } else {
        wgpu::LoadOp::Load
    };
    let attachment = |view| {
        Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })
    };
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[attachment(&targets.ids), attachment(&targets.depths)],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &targets.depth_buffer,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(FAR_DEPTH),
                store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

fn scissor_rect(rect: ViewportRect, width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    let clamp = |value: f32, limit: u32| value.clamp(0.0, limit as f32) as u32;
    let left = clamp(rect.x.floor(), width);
    let top = clamp(rect.y.floor(), height);
    let right = clamp((rect.x + rect.width).ceil(), width);
    let bottom = clamp((rect.y + rect.height).ceil(), height);
    (right > left && bottom > top).then(|| (left, top, right - left, bottom - top))
}

#[cfg(test)]
mod tests {
    use caditor_geometry::Vector3;

    use super::*;
    use crate::{
        camera::Viewpoint,
        scene::{Line, Stroke},
    };

    #[test]
    fn relative_to_eye_keeps_micrometres_far_from_the_origin() {
        let eye = Point3::new(1.0e8, -2.5e7, 3.0e6);
        let a = eye + Vector3::new(40.0, 10.0, -5.0);
        let b = a + Vector3::new(1e-3, 0.0, 0.0);

        let separation = relative_to_eye(b, eye) - relative_to_eye(a, eye);

        assert!((separation.x - 1e-3).abs() < 1e-6);
        assert_eq!(a.as_vec3(), b.as_vec3());
    }

    fn line(x: f64, alpha: u8, stroke: Stroke) -> Line {
        Line {
            start: Point3::new(x, 0.0, 0.0),
            end: Point3::new(x, 1.0, 0.0),
            color: Color::from_rgba8(200, 10, 10, alpha),
            width: 2.0,
            layer: Layer::Model,
            pick: None,
            stroke,
        }
    }

    #[test]
    fn a_batch_is_culled_only_when_its_bounds_and_their_reach_lie_beyond_a_side() {
        let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 100.0).unwrap();
        let view = View::new(viewpoint, 200.0, 200.0);
        let window = ClipWindow::new(&view, WHOLE_VIEW, 1.0);
        let at_pixel = |x: f64| view.unproject(DVec2::new(x, 100.0), 100.0).unwrap();
        let marked = |x: f64, diameter: f32| Batch {
            markers: vec![Marker {
                position: at_pixel(x),
                color: Color::from_rgb8(1, 2, 3),
                diameter,
                layer: Layer::Model,
                pick: None,
            }],
            ..Batch::default()
        };
        let seen = |batch: &Batch| {
            BatchBounds::of(batch, &batch_lines(batch))
                .is_some_and(|bounds| window.sees_reaching(&bounds.corners, bounds.reach_points))
        };

        assert!(seen(&marked(100.0, 4.0)));
        assert!(seen(&marked(215.0, 30.0)));
        assert!(!seen(&marked(215.0, 4.0)));
        assert!(!seen(&marked(-300.0, 30.0)));
        assert!(seen(&Batch {
            lines: vec![
                line(-1000.0, 255, Stroke::Solid),
                line(1000.0, 255, Stroke::Solid)
            ],
            ..Batch::default()
        }));
        assert_eq!(BatchBounds::of(&Batch::default(), &[]), None);
    }

    #[test]
    fn fills_are_laid_out_reference_picks_then_nearer_picks_then_the_rest_in_batch_order() {
        let fill = |triangles: usize, layer: Layer, pick: Option<usize>| Fill {
            triangles: vec![[Point3::ZERO, Point3::X, Point3::Y]; triangles],
            color: Color::from_rgb8(1, 2, 3),
            layer,
            pick: pick.and_then(PickId::from_index),
        };
        let fills = [
            fill(1, Layer::Model, None),
            fill(2, Layer::Reference, Some(0)),
            fill(1, Layer::Front, Some(1)),
            fill(1, Layer::Reference, Some(2)),
            fill(2, Layer::Reference, None),
        ];

        let (groups, spans) = grouped_fill_spans(&fills, 4);

        assert_eq!(
            groups,
            FillGroups {
                reference_picked: 9,
                nearer_picked: 3,
                unpicked: 9,
            }
        );
        assert_eq!(
            spans
                .iter()
                .map(|span| span.vertices.clone())
                .collect::<Vec<_>>(),
            vec![12..15, 0..6, 9..12, 6..9, 15..21]
        );
        assert!(spans.iter().all(|span| span.slot == 4));
    }

    #[test]
    fn shader_parses_and_validates() {
        let module = naga::front::wgsl::parse_str(include_str!("viewport.wgsl")).unwrap();

        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .unwrap();
    }

    #[test]
    fn every_entry_point_translates_to_the_glsl_the_opengl_backend_runs() {
        let module = naga::front::wgsl::parse_str(include_str!("viewport.wgsl")).unwrap();
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .unwrap();
        let options = naga::back::glsl::Options {
            version: naga::back::glsl::Version::Embedded {
                version: 300,
                is_webgl: false,
            },
            ..naga::back::glsl::Options::default()
        };

        let failures: Vec<String> = module
            .entry_points
            .iter()
            .filter_map(|entry| {
                let pipeline = naga::back::glsl::PipelineOptions {
                    shader_stage: entry.stage,
                    entry_point: entry.name.clone(),
                    multiview: None,
                };
                let mut glsl = String::new();
                naga::back::glsl::Writer::new(
                    &mut glsl,
                    &module,
                    &info,
                    &options,
                    &pipeline,
                    naga::proc::BoundsCheckPolicies::default(),
                )
                .and_then(|mut writer| writer.write())
                .err()
                .map(|error| format!("{}: {error}", entry.name))
            })
            .collect();

        assert!(!module.entry_points.is_empty());
        assert_eq!(failures, Vec::<String>::new());
    }

    #[test]
    fn scene_targets_grow_in_steps_and_shrink_only_once_well_past_what_is_needed() {
        let size = |width: u32, height: u32| TargetSize {
            width,
            height,
            linear: false,
        };
        let allocated = size(900, 700).roomy(4096);

        assert_eq!(allocated, size(1024, 768));
        assert!(allocated.holds(size(1024, 700), 4096));
        assert!(allocated.holds(size(800, 600), 4096));
        assert!(!allocated.holds(size(1025, 700), 4096));
        assert!(!allocated.holds(size(500, 700), 4096));
        assert!(!allocated.holds(
            TargetSize {
                linear: true,
                ..size(900, 700)
            },
            4096
        ));
        assert_eq!(size(1000, 300).roomy(1000), size(1000, 512));
        assert_eq!(size(1200, 300).roomy(1000), size(1200, 512));
    }

    #[test]
    fn grid_spacing_is_a_power_of_ten_that_grows_with_scale() {
        assert_eq!(grid_spacing(100.0), 1.0);
        assert_eq!(grid_spacing(999.0), 1.0);
        assert_eq!(grid_spacing(1000.0), 10.0);
        assert_eq!(grid_spacing(5.0), 0.01);
    }

    fn facing_grid(distance: f64) -> (Grid, View) {
        let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, distance).unwrap();
        let view = View::new(viewpoint, 1000.0, 800.0).with_projection(Projection::Orthographic);
        let grid = Grid {
            plane: Plane::XY,
            color: crate::scene::Color::from_rgb8(0, 0, 0),
        };
        (grid, view)
    }

    #[test]
    fn grid_snapping_takes_the_finest_level_drawn_in_full_and_never_a_finer_one() {
        for distance in [3.0, 30.0, 300.0, 3000.0, 30000.0] {
            let (grid, view) = facing_grid(distance);

            let minor = grid_minor_spacing(&grid, &view);
            let cell = grid_cell_points(&grid.plane, &view, minor, 1.0).unwrap();

            let snap = grid_snap_spacing(&grid, &view, 1.0);
            let level = (snap / minor).round();
            let points = cell * level;

            assert!([1.0, 10.0, 100.0].contains(&level), "{distance}: {level}");
            assert!(
                level == 100.0 || points >= GRID_FULL_CELL_POINTS,
                "{distance}"
            );
            assert!(
                level == 1.0 || points / 10.0 < GRID_FULL_CELL_POINTS,
                "{distance}"
            );
        }
    }

    #[test]
    fn a_denser_screen_shows_the_same_levels_in_fewer_points() {
        let (grid, view) = facing_grid(100.0);

        let at_one = grid_snap_spacing(&grid, &view, 1.0);
        let at_two = grid_snap_spacing(&grid, &view, 2.0);

        assert!(at_two >= at_one);
    }

    fn looking_down() -> Facing {
        let viewpoint = Viewpoint::looking_from(Vector3::Z, Point3::ZERO, 100.0).unwrap();
        Facing::of(&View::new(viewpoint, 100.0, 100.0))
    }

    fn span(slot: usize, first: u32, z: f64, layer: Layer) -> FillSpan {
        let fill = Fill::convex(
            &[
                Point3::new(0.0, 0.0, z),
                Point3::new(1.0, 0.0, z),
                Point3::new(0.0, 1.0, z),
            ],
            crate::scene::Color::from_rgb8(0, 0, 0),
            layer,
            None,
        );
        FillSpan {
            slot,
            vertices: first..first + 3,
            centroid: fill.centroid(),
            in_front: layer.draws_in_front(),
            behind_faces: layer == Layer::Reference,
        }
    }

    fn heights(spans: &[FillSpan]) -> Vec<f64> {
        spans
            .iter()
            .filter_map(|span| span.centroid.map(|centroid| centroid.z))
            .collect()
    }

    #[test]
    fn sorts_fills_from_the_farthest_to_the_nearest() {
        let mut spans = [
            span(0, 0, 10.0, Layer::Reference),
            span(0, 3, -10.0, Layer::Reference),
            span(0, 6, 0.0, Layer::Reference),
        ];

        sort_back_to_front(&mut spans, looking_down());

        assert_eq!(heights(&spans), vec![-10.0, 0.0, 10.0]);
    }

    #[test]
    fn front_fills_draw_after_every_other_fill_whatever_their_depth() {
        let mut spans = [
            span(0, 0, -20.0, Layer::Front),
            span(0, 3, 10.0, Layer::Model),
            span(1, 0, -30.0, Layer::Front),
            span(1, 3, 0.0, Layer::Reference),
        ];

        sort_back_to_front(&mut spans, looking_down());

        assert_eq!(heights(&spans), vec![0.0, 10.0, -30.0, -20.0]);
        assert_eq!(
            spans.iter().map(|span| span.in_front).collect::<Vec<_>>(),
            vec![false, false, true, true]
        );
    }

    #[test]
    fn a_fill_vertex_holds_a_position_and_the_index_of_its_fill_style() {
        let fill = Fill::convex(
            &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
            ],
            Color::from_rgba8(10, 20, 30, 40),
            Layer::Front,
            None,
        );

        let vertices: Vec<_> = fill_vertices(&fill, Point3::ZERO, 7).collect();
        let texel = fill_texel(&fill);

        assert_eq!(FILL_VERTEX_BYTES, 16);
        assert_eq!(vertices.len(), 3);
        assert!(
            vertices
                .iter()
                .all(|vertex| vertex[12..] == 7_u32.to_le_bytes())
        );
        assert_eq!(texel, [pack_color(fill.color), 0, Layer::Front.flags(), 0]);
    }

    #[test]
    fn fills_in_order_in_one_buffer_share_a_draw() {
        let in_order = vec![
            span(0, 0, -10.0, Layer::Model),
            span(0, 3, 0.0, Layer::Model),
            span(1, 0, 5.0, Layer::Model),
            span(1, 3, 6.0, Layer::Model),
        ];
        let interleaved = vec![
            span(0, 0, -10.0, Layer::Model),
            span(1, 0, 5.0, Layer::Model),
            span(0, 3, 0.0, Layer::Model),
        ];
        let reversed = vec![
            span(0, 3, 0.0, Layer::Model),
            span(0, 0, -10.0, Layer::Model),
        ];

        let coalesced = |spans: Vec<FillSpan>| {
            let mut draws = Vec::new();

            coalesce(&spans, &mut draws);
            draws
        };
        let draws = |spans| {
            coalesced(spans)
                .into_iter()
                .map(|draw| (draw.slot, draw.vertices))
                .collect::<Vec<_>>()
        };

        assert_eq!(draws(in_order), vec![(0, 0..6), (1, 0..6)]);
        assert_eq!(draws(interleaved), vec![(0, 0..3), (1, 0..3), (0, 3..6)]);
        assert_eq!(draws(reversed), vec![(0, 3..6), (0, 0..3)]);

        let mixed = vec![
            span(0, 0, 0.0, Layer::Reference),
            span(0, 3, 1.0, Layer::Model),
        ];

        assert_eq!(
            coalesced(mixed)
                .into_iter()
                .map(|draw| draw.behind_faces)
                .collect::<Vec<_>>(),
            vec![true, false]
        );
    }

    #[test]
    fn scissor_stays_inside_the_surface() {
        let rect = ViewportRect {
            x: -5.0,
            y: 10.5,
            width: 300.0,
            height: 50.0,
        };

        assert_eq!(scissor_rect(rect, 200, 100), Some((0, 10, 200, 51)));

        let outside = ViewportRect { x: 250.0, ..rect };

        assert_eq!(scissor_rect(outside, 200, 100), None);
    }
}
