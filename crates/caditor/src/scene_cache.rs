use std::{collections::BTreeSet, sync::Arc};

use caditor_document::FeatureId;
use caditor_geometry::{Plane, Point3};
use caditor_render::{Backdrop, Batch, Color, Lighting, SectionPlane, View};
use caditor_sketch::Faceting;

use crate::{
    bodies::Ghost,
    comb::CombDrawing,
    display_style::DisplayStyle,
    drawing::Preview,
    editing::Context,
    faceting::FacetLevel,
    image_tools::CalibrationGuide,
    interference_panel::Mark,
    isocurves::IsocurveDrawing,
    manipulator::Drawn,
    scene::{self, BuiltScene, Highlight, Parts, SketchShapes, Sources},
    scene_palette::{Canvas, Contrast},
    selection::Pickable,
    sketch_handles, sketch_pattern_arrows,
    view_aids::ViewAids,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Revisions {
    pub document: u64,
    pub evaluation: u64,
    pub sketches: u64,
    pub bodies: u64,
    pub masses: u64,
    pub style: DisplayStyle,
    pub aids: ViewAids,
    pub analysed: u64,
    pub contrast: Contrast,
    pub canvas: Canvas,
    pub draft: u64,
    pub pictures: u64,
    pub isolated: u64,
}

pub struct SceneInputs<'a> {
    pub sources: &'a Sources<'a>,
    pub revisions: Revisions,
    pub context: Context,
    pub highlight: Highlight<'a>,
    pub view: Option<&'a View>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    pub contrast: Contrast,
    pub canvas: Canvas,
    pub plane: Option<Plane>,
    pub previews: Vec<Preview>,
    pub measured: Option<[Point3; 2]>,
    pub midpoint: Option<Point3>,
    pub calibration: Option<CalibrationGuide>,
    pub problems: Vec<Point3>,
    pub kept: Vec<[Point3; 2]>,
    pub interference: Vec<Mark>,
    pub comb: Option<Arc<CombDrawing>>,
    pub isocurves: Option<Arc<IsocurveDrawing>>,
    pub manipulator: Option<Drawn>,
    pub sketch_handles: Option<sketch_handles::Drawn>,
    pub pattern_arrows: Option<sketch_pattern_arrows::Drawn>,
}

impl Overlay {
    fn batch(&self) -> Option<Arc<Batch>> {
        let mut batch = Batch::default();
        let palette = self.contrast.palette(self.canvas);

        if let Some(plane) = self.plane {
            for preview in &self.previews {
                scene::add_preview(&mut batch, palette, plane, preview);
            }
        }

        if let Some([from, to]) = self.measured {
            scene::add_measurement(&mut batch, palette, from, to);
        }

        if let Some(midpoint) = self.midpoint {
            scene::add_midpoint(&mut batch, palette, midpoint);
        }

        if let Some(guide) = &self.calibration {
            scene::add_calibration(&mut batch, palette, guide.from, guide.to);
        }

        for [from, to] in &self.kept {
            scene::add_measurement(&mut batch, palette, *from, *to);
        }

        for problem in &self.problems {
            scene::add_problem(&mut batch, palette, *problem);
        }

        for mark in &self.interference {
            scene::add_interference(&mut batch, palette, mark);
        }

        if let Some(comb) = &self.comb {
            comb.add_to(&mut batch, palette);
        }

        if let Some(isocurves) = &self.isocurves {
            isocurves.add_to(&mut batch, palette);
        }

        if let Some(manipulator) = &self.manipulator {
            manipulator.add_to(&mut batch, palette);
        }

        if let Some(sketch_handles) = &self.sketch_handles {
            sketch_handles.add_to(&mut batch, palette);
        }

        if let Some(pattern_arrows) = &self.pattern_arrows {
            pattern_arrows.add_to(&mut batch, palette);
        }
        (!batch.is_empty()).then(|| Arc::new(batch))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Content {
    revisions: Revisions,
    context: Context,
    level: FacetLevel,
}

#[derive(Clone, Debug, PartialEq)]
struct Highlighted {
    selection: u64,
    hovered: Vec<Pickable>,
    chosen_rows: Vec<FeatureId>,
    ghosts: Vec<Ghost>,
}

impl Highlighted {
    fn is(&self, highlight: &Highlight<'_>) -> bool {
        self.selection == highlight.selection.generation()
            && self.hovered == highlight.hovered
            && self.chosen_rows == highlight.chosen_rows
            && self.ghosts == highlight.ghosts
    }
}

pub struct SceneCache {
    level: Option<FacetLevel>,
    content: Option<Content>,
    shapes: SketchShapes,
    parts: Parts,
    highlighted: Option<Highlighted>,
    built: Option<BuiltScene>,
    base_batches: usize,
    overlay: Overlay,
    overlay_batch: Option<Arc<Batch>>,
    highlightable: Option<Highlightable>,
    section: Vec<SectionPlane>,
    lighting: Option<Lighting>,
    backdrop: Option<Backdrop>,
    grid: Option<Color>,
    palette_grid: Option<Color>,
    generation: u64,
}

impl Default for SceneCache {
    fn default() -> Self {
        Self {
            level: None,
            content: None,
            shapes: SketchShapes::new(FacetLevel::WITHOUT_A_VIEW.faceting()),
            parts: Parts::default(),
            highlighted: None,
            built: None,
            base_batches: 0,
            overlay: Overlay::default(),
            overlay_batch: None,
            highlightable: None,
            section: Vec::new(),
            lighting: None,
            backdrop: None,
            grid: None,
            palette_grid: None,
            generation: 0,
        }
    }
}

impl SceneCache {
    pub fn update(&mut self, inputs: &SceneInputs<'_>) {
        let level = match inputs.view {
            Some(view) => FacetLevel::following(self.level, FacetLevel::wanted_chord(view)),
            None => self.level.unwrap_or(FacetLevel::WITHOUT_A_VIEW),
        };

        self.level = Some(level);

        let content = Content {
            revisions: inputs.revisions,
            context: inputs.context,
            level,
        };
        let new_content = self.content.as_ref() != Some(&content);

        if new_content {
            let faceting =
                self.shapes
                    .drawn_faceting(inputs.sources, inputs.context, level.faceting());

            self.shapes.facet_at(faceting);
            self.content = Some(content);
        }

        let highlighted = self
            .highlighted
            .as_ref()
            .is_some_and(|highlighted| highlighted.is(&inputs.highlight));

        if !new_content && highlighted && self.built.is_some() {
            return;
        }

        let mut built = scene::build_keeping(
            inputs.sources,
            &inputs.highlight,
            inputs.context,
            (&mut self.shapes, &mut self.parts),
        );

        self.generation = self.generation.wrapping_add(1);
        built.generation = self.generation;
        self.base_batches = built.scene.batches.len();
        built.scene.batches.extend(self.overlay_batch.clone());
        built.scene.section.clone_from(&self.section);
        built.scene.lighting = self.lighting.filter(|_| built.rendered);
        built.scene.backdrop = self.backdrop.clone().filter(|_| built.rendered);
        self.palette_grid = built.scene.grid.as_ref().map(|grid| grid.color);
        self.built = Some(built);
        self.colour_grid();
        self.highlightable = None;
        self.highlighted = Some(Highlighted {
            selection: inputs.highlight.selection.generation(),
            hovered: inputs.highlight.hovered.to_vec(),
            chosen_rows: inputs.highlight.chosen_rows.to_vec(),
            ghosts: inputs.highlight.ghosts.to_vec(),
        });
    }

    pub fn show(&mut self, overlay: Overlay) {
        if overlay == self.overlay {
            return;
        }

        self.overlay_batch = overlay.batch();
        self.overlay = overlay;

        if let Some(built) = &mut self.built {
            built.scene.batches.truncate(self.base_batches);
            built.scene.batches.extend(self.overlay_batch.clone());
        }
    }

    pub fn set_section(&mut self, section: Vec<SectionPlane>) {
        if section == self.section {
            return;
        }

        self.section = section;
        self.generation = self.generation.wrapping_add(1);

        if let Some(built) = &mut self.built {
            built.scene.section.clone_from(&self.section);
            built.generation = self.generation;
        }
    }

    pub fn set_lighting(&mut self, lighting: Option<Lighting>) {
        if lighting == self.lighting {
            return;
        }

        self.lighting = lighting;

        if let Some(built) = &mut self.built {
            built.scene.lighting = self.lighting.filter(|_| built.rendered);
        }
    }

    pub fn lighting(&self) -> Option<Lighting> {
        self.lighting
    }

    pub fn set_backdrop(&mut self, backdrop: Option<Backdrop>) {
        if backdrop == self.backdrop {
            return;
        }

        self.backdrop = backdrop;

        if let Some(built) = &mut self.built {
            built.scene.backdrop = self.backdrop.clone().filter(|_| built.rendered);
        }
    }

    pub fn backdrop(&self) -> Option<Backdrop> {
        self.backdrop.clone()
    }

    pub fn set_grid(&mut self, grid: Option<Color>) {
        if grid != self.grid {
            self.grid = grid;
            self.colour_grid();
        }
    }

    fn colour_grid(&mut self) {
        let colour = self.grid.or(self.palette_grid);

        if let Some(grid) = self
            .built
            .as_mut()
            .and_then(|built| built.scene.grid.as_mut())
            && let Some(colour) = colour
        {
            grid.color = colour;
        }
    }

    pub fn section(&self) -> &[SectionPlane] {
        &self.section
    }

    pub fn parts(&self) -> &Parts {
        &self.parts
    }

    pub fn sketch_shapes(&self) -> &SketchShapes {
        &self.shapes
    }

    #[cfg(test)]
    pub fn overlay_batch(&self) -> Option<&Arc<Batch>> {
        self.overlay_batch.as_ref()
    }

    pub fn built(&self) -> Option<&BuiltScene> {
        self.built.as_ref()
    }

    pub fn edited_plane(&self) -> Option<Plane> {
        self.built.as_ref()?.edited.map(|sketch| sketch.plane)
    }

    pub fn faceting(&self) -> Faceting {
        self.shapes.faceting()
    }

    pub fn level(&self) -> Option<FacetLevel> {
        self.level
    }

    pub fn has_pickables(&self) -> bool {
        self.built
            .as_ref()
            .is_some_and(|built| built.picks.pickables().next().is_some())
    }

    #[cfg(test)]
    pub fn lit(&self) -> &[Pickable] {
        self.highlighted
            .as_ref()
            .map_or(&[], |highlighted| highlighted.hovered.as_slice())
    }

    pub fn highlightable(&mut self) -> &[Pickable] {
        &self.highlightable_set().ordered
    }

    pub fn can_highlight(&mut self, pickable: Pickable) -> bool {
        self.highlightable_set().members.contains(&pickable)
    }

    fn highlightable_set(&mut self) -> &Highlightable {
        let built = &self.built;
        self.highlightable.get_or_insert_with(|| {
            built
                .as_ref()
                .map(|built| Highlightable::of(built.picks.pickables()))
                .unwrap_or_default()
        })
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

#[derive(Default)]
struct Highlightable {
    ordered: Vec<Pickable>,
    members: BTreeSet<Pickable>,
}

impl Highlightable {
    fn of(pickables: impl Iterator<Item = Pickable>) -> Self {
        let mut members = BTreeSet::new();

        let ordered = pickables
            .filter(|pickable| members.insert(*pickable))
            .collect();
        Self { ordered, members }
    }
}
