use std::collections::BTreeMap;

use caditor_geometry::Point2;
use caditor_kernel::{Profile, ProfileCurve, Selection};
use caditor_lettering::{Segment, Typeface};
use skrifa::{
    FontRef, GlyphId, MetadataProvider,
    instance::{Location, Size},
    metrics::GlyphMetrics,
    outline::{DrawSettings, OutlinePen},
    raw::TableProvider,
};

use crate::{
    import::{Drawing, DrawingCurve, ImportError, TextOutlines, parse_svg},
    tally,
};

const INTER: &[u8] = include_bytes!("../../../caditor/assets/fonts/InterVariable.ttf");
const INTER_ITALIC: &[u8] =
    include_bytes!("../../../caditor/assets/fonts/InterVariable-Italic.ttf");
const SVG_OPEN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 200 100">"#;
const JOINED: f64 = 1e-6;
const CLOSE: f64 = 1e-6;

fn svg(body: &str) -> Vec<u8> {
    format!("{SVG_OPEN}{body}</svg>").into_bytes()
}

fn read(body: &str) -> Drawing {
    parse_svg(
        &svg(body),
        TextOutlines::InFont {
            upright: INTER,
            italic: Some(INTER_ITALIC),
        },
    )
    .unwrap()
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    low: Point2,
    high: Point2,
}

impl Bounds {
    fn of(points: impl IntoIterator<Item = Point2>) -> Self {
        points.into_iter().fold(
            Self {
                low: Point2::splat(f64::INFINITY),
                high: Point2::splat(f64::NEG_INFINITY),
            },
            |bounds, point| Self {
                low: bounds.low.min(point),
                high: bounds.high.max(point),
            },
        )
    }

    fn holds(&self, other: &Self) -> bool {
        self.low.cmplt(other.low).all() && other.high.cmplt(self.high).all()
    }

    fn width(&self) -> f64 {
        self.high.x - self.low.x
    }

    fn height(&self) -> f64 {
        self.high.y - self.low.y
    }
}

fn points(curve: &DrawingCurve) -> Vec<Point2> {
    match curve {
        DrawingCurve::Line { start, end } => vec![*start, *end],
        DrawingCurve::Spline { control_points } => control_points.clone(),
        other => panic!("a letter drew {other:?}"),
    }
}

fn key(point: Point2) -> (i64, i64) {
    (
        (point.x / JOINED).round() as i64,
        (point.y / JOINED).round() as i64,
    )
}

fn loops(drawing: &Drawing) -> Vec<Bounds> {
    let mut parent: Vec<usize> = (0..drawing.curves.len()).collect();

    fn root(parent: &mut [usize], mut index: usize) -> usize {
        while parent[index] != index {
            parent[index] = parent[parent[index]];
            index = parent[index];
        }
        index
    }

    let mut ends: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();

    for (index, curve) in drawing.curves.iter().enumerate() {
        let (start, end) = curve.ends().unwrap();

        ends.entry(key(start)).or_default().push(index);
        ends.entry(key(end)).or_default().push(index);
    }

    for (at, touching) in &ends {
        assert_eq!(touching.len(), 2, "an open end at {at:?}");

        let (first, second) = (
            root(&mut parent, touching[0]),
            root(&mut parent, touching[1]),
        );

        parent[first] = second;
    }

    let mut grouped: BTreeMap<usize, Vec<Point2>> = BTreeMap::new();

    for (index, curve) in drawing.curves.iter().enumerate() {
        let group = root(&mut parent, index);

        grouped.entry(group).or_default().extend(points(curve));
    }

    let mut bounds: Vec<Bounds> = grouped.into_values().map(Bounds::of).collect();

    bounds.sort_by(|a, b| a.low.x.total_cmp(&b.low.x));
    bounds
}

fn whole(drawing: &Drawing) -> Bounds {
    Bounds::of(drawing.curves.iter().flat_map(points))
}

#[derive(Default)]
struct Extent {
    points: Vec<Point2>,
}

impl OutlinePen for Extent {
    fn move_to(&mut self, x: f32, y: f32) {
        self.points.push(Point2::new(x.into(), y.into()));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.move_to(x1, y1);
        self.move_to(x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.move_to(x1, y1);
        self.move_to(x2, y2);
        self.move_to(x, y);
    }

    fn close(&mut self) {}
}

struct Face {
    font: FontRef<'static>,
    location: Location,
}

impl Face {
    fn units_per_em(&self) -> u16 {
        self.font.head().unwrap().units_per_em()
    }
}

fn regular() -> Face {
    let font = FontRef::from_index(INTER, 0).unwrap();
    let location = font.axes().location([("wght", 400.0)]);
    Face { font, location }
}

fn glyph(face: &Face, character: char) -> GlyphId {
    face.font.charmap().map(character).unwrap()
}

fn glyph_extent(face: &Face, character: char) -> Bounds {
    let mut extent = Extent::default();
    let outline = face
        .font
        .outline_glyphs()
        .get(glyph(face, character))
        .unwrap();
    let settings = DrawSettings::unhinted(Size::unscaled(), &face.location);

    outline.draw(settings, &mut extent).unwrap();
    Bounds::of(extent.points)
}

fn advance(face: &Face, character: char) -> f64 {
    let metrics = GlyphMetrics::new(&face.font, Size::unscaled(), &face.location);
    f64::from(metrics.advance_width(glyph(face, character)).unwrap())
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < CLOSE,
        "{actual} is not {expected}"
    );
}

#[test]
fn a_letter_imports_as_closed_outlines_with_its_hole_inside() {
    let drawing = read(r#"<text x="10" y="50" font-size="20">o</text>"#);

    let face = regular();
    let scale = 20.0 / f64::from(face.units_per_em());
    let extent = glyph_extent(&face, 'o');
    let outlines = loops(&drawing);

    assert_eq!(outlines.len(), 2, "{outlines:?}");
    assert!(outlines[0].holds(&outlines[1]), "{outlines:?}");

    let bounds = whole(&drawing);

    assert_close(bounds.low.x, 10.0 + extent.low.x * scale);
    assert_close(bounds.high.x, 10.0 + extent.high.x * scale);
    assert_close(bounds.low.y, -50.0 + extent.low.y * scale);
    assert_close(bounds.high.y, -50.0 + extent.high.y * scale);

    assert!(drawing.notes.is_empty(), "{:?}", drawing.notes);
}

#[test]
fn every_letter_of_a_word_closes_and_holes_fall_inside_their_letters() {
    let drawing = read(r#"<text x="0" y="50" font-size="30">aeo B</text>"#);

    let outlines = loops(&drawing);

    assert_eq!(outlines.len(), 9, "{outlines:?}");

    for (outer, hole) in [(0, 1), (2, 3), (4, 5)] {
        assert!(outlines[outer].holds(&outlines[hole]), "{outlines:?}");
    }

    assert!(outlines[6].holds(&outlines[7]) && outlines[6].holds(&outlines[8]));
}

#[test]
fn the_anchor_shifts_each_chunk_by_its_advance() {
    let at = |anchor: &str| {
        whole(&read(&format!(
            r#"<text x="100" y="50" font-size="20" text-anchor="{anchor}">II</text>"#
        )))
    };

    let (start, middle, end) = (at("start"), at("middle"), at("end"));

    let face = regular();
    let scale = 20.0 / f64::from(face.units_per_em());

    let width = advance(&face, 'I') * 2.0 * scale;

    assert_close(start.low.x - end.low.x, width);
    assert_close(start.low.x - middle.low.x, width / 2.0);
    assert_close(start.low.y, end.low.y);
}

#[test]
fn per_letter_positions_place_each_letter() {
    let drawing = read(r#"<text x="10 40 70" y="50" dy="0 5" font-size="20">III</text>"#);

    let outlines = loops(&drawing);

    assert_eq!(outlines.len(), 3);

    assert_close(outlines[1].low.x - outlines[0].low.x, 30.0);
    assert_close(outlines[2].low.x - outlines[1].low.x, 30.0);
    assert_close(outlines[0].low.y - outlines[1].low.y, 5.0);
    assert_close(outlines[2].low.y, outlines[1].low.y);
}

#[test]
fn spans_take_their_own_positions_size_and_anchor_through_the_cascade() {
    let drawing = read(
        r#"<style>.big { font-size: 40px }</style>
           <g style="font-size:20px">
             <text x="10" y="50">I<tspan class="big" x="100" y="80" text-anchor="end">I</tspan></text>
           </g>"#,
    );

    let face = regular();
    let small = 20.0 / f64::from(face.units_per_em());
    let extent = glyph_extent(&face, 'I');
    let outlines = loops(&drawing);

    assert_eq!(outlines.len(), 2);

    assert_close(outlines[0].height(), extent.height() * small);
    assert_close(outlines[1].height(), extent.height() * small * 2.0);
    assert_close(
        outlines[1].low.x,
        100.0 - advance(&face, 'I') * small * 2.0 + extent.low.x * small * 2.0,
    );
    assert_close(outlines[1].low.y, -80.0 + extent.low.y * small * 2.0);
}

#[test]
fn kerning_and_collapsed_spaces_set_letters_as_the_font_does() {
    let kerned = loops(&read(r#"<text x="0" y="50" font-size="100">AV</text>"#));
    let spaced = loops(&read(
        "<text x=\"0\" y=\"50\" font-size=\"20\">I \n\t  I</text>",
    ));
    let single = loops(&read(r#"<text x="0" y="50" font-size="20">I I</text>"#));

    let face = regular();
    let scale = 100.0 / f64::from(face.units_per_em());

    let unkerned = advance(&face, 'A') * scale + glyph_extent(&face, 'V').low.x * scale;

    assert!(kerned[1].low.x < unkerned - 0.5, "{kerned:?}");
    assert_eq!(spaced.len(), 2);

    assert_close(spaced[1].low.x, single[1].low.x);
}

#[test]
fn transforms_and_weights_reach_the_letters() {
    let regular_letter = whole(&read(r#"<text y="50" font-size="20">I</text>"#));
    let bold = whole(&read(
        r#"<text y="50" font-size="20" font-weight="bold">I</text>"#,
    ));
    let moved = whole(&read(
        r#"<g transform="translate(30 0)"><text y="50" font-size="20">I</text></g>"#,
    ));

    assert!(bold.width() > regular_letter.width() * 1.3, "{bold:?}");

    assert_close(moved.low.x - regular_letter.low.x, 30.0);
}

#[test]
fn substituted_families_and_italics_are_noted_once() {
    let drawing = read(
        r#"<text y="20" font-family="'Helvetica Neue', Arial, sans-serif">I</text>
           <text y="40" style="font: italic 12px Helvetica Neue">I</text>
           <text y="60" font-family="Inter">I</text>
           <text y="80" font-family="sans-serif">I</text>"#,
    );

    let family_notes: Vec<&String> = drawing
        .notes
        .iter()
        .filter(|note| note.contains("drawn in Inter"))
        .collect();

    assert_eq!(family_notes.len(), 1, "{:?}", drawing.notes);
    assert!(
        family_notes[0].contains("Helvetica Neue"),
        "{family_notes:?}"
    );
    assert!(!family_notes[0].contains("Arial"), "{family_notes:?}");
    assert!(
        drawing.notes.iter().all(|note| !note.contains("italic")),
        "{:?}",
        drawing.notes
    );
}

#[test]
fn italic_text_without_an_italic_face_is_drawn_upright_with_a_note() {
    let text = svg(r#"<text y="40" font-size="20" font-style="italic">I</text>"#);

    let drawing = parse_svg(
        &text,
        TextOutlines::InFont {
            upright: INTER,
            italic: None,
        },
    )
    .unwrap();
    let upright = read(r#"<text y="40" font-size="20">I</text>"#);

    assert!(
        drawing
            .notes
            .iter()
            .any(|note| note.starts_with("1 text in italic was drawn upright")),
        "{:?}",
        drawing.notes
    );

    assert_close(whole(&drawing).width(), whole(&upright).width());
}

#[test]
fn italic_and_oblique_text_is_set_in_the_italic_face() {
    let upright = whole(&read(r#"<text y="40" font-size="20">I</text>"#));
    let italic = read(r#"<text y="40" font-size="20" font-style="italic">I</text>"#);
    let oblique = read(r#"<text y="40" font-size="20" style="font: oblique 20px Inter">I</text>"#);

    assert_eq!(loops(&italic).len(), 1);
    assert!(italic.notes.is_empty(), "{:?}", italic.notes);
    assert!(whole(&italic).width() > upright.width() + 0.5);

    assert_close(whole(&italic).height(), upright.height());
    assert_close(whole(&oblique).width(), whole(&italic).width());
}

#[test]
fn italic_text_follows_the_weight_and_kerning_of_its_own_face() {
    let regular = read(r#"<text y="40" font-size="20" font-style="italic">HH</text>"#);
    let bold =
        read(r#"<text y="40" font-size="20" font-style="italic" font-weight="700">HH</text>"#);
    let mixed = read(r#"<text y="40" font-size="20">H<tspan font-style="italic">H</tspan></text>"#);

    assert_eq!(loops(&regular).len(), 2);
    assert_eq!(loops(&mixed).len(), 2);
    assert!(whole(&bold).width() > whole(&regular).width());
}

#[test]
fn letters_the_font_lacks_and_letters_past_the_end_of_their_path_are_left_out_with_notes() {
    let drawing = read(
        r##"<defs><path id="p" d="M 0 80 L 6 80"/></defs>
            <text y="50" font-size="20">I&#x4E2D;<textPath href="#p">II</textPath></text>"##,
    );

    assert_eq!(loops(&drawing).len(), 2);
    assert!(
        drawing
            .notes
            .iter()
            .any(|note| note.starts_with("1 character Inter has no letter for was left out")),
        "{:?}",
        drawing.notes
    );
    assert!(
        drawing
            .notes
            .iter()
            .any(|note| note.starts_with("1 letter running past the end of its path was left out")),
        "{:?}",
        drawing.notes
    );
}

fn assert_same_bounds(actual: &[Bounds], expected: &[Bounds]) {
    assert_eq!(actual.len(), expected.len(), "{actual:?} {expected:?}");

    for (actual, expected) in actual.iter().zip(expected) {
        assert!(
            (actual.low - expected.low).length() < 1e-6
                && (actual.high - expected.high).length() < 1e-6,
            "{actual:?} is not {expected:?}"
        );
    }
}

#[test]
fn text_on_a_straight_path_sits_on_it_as_text_on_that_baseline_does() {
    let straight = read(r#"<text x="10" y="50" font-size="20">HIH</text>"#);
    let on_path = read(
        r##"<defs><path id="p" d="M 10 50 L 190 50"/></defs>
            <text font-size="20"><textPath href="#p">HIH</textPath></text>"##,
    );
    let transformed = read(
        r##"<defs><path id="p" d="M 0 0 L 180 0" transform="translate(10 50)"/></defs>
            <text font-size="20"><textPath xlink:href="#p" xmlns:xlink="http://www.w3.org/1999/xlink">HIH</textPath></text>"##,
    );

    assert_same_bounds(&loops(&on_path), &loops(&straight));
    assert_same_bounds(&loops(&transformed), &loops(&straight));

    assert!(on_path.notes.is_empty(), "{:?}", on_path.notes);
}

#[test]
fn letters_on_a_path_turn_with_its_tangent() {
    let upright = loops(&read(r#"<text x="50" y="50" font-size="20">I</text>"#));
    let turned = loops(&read(
        r#"<text font-size="20"><textPath path="M 50 10 L 50 90">I</textPath></text>"#,
    ));
    let around = loops(&read(
        r#"<text font-size="20"><textPath path="M 100 50 A 40 40 0 1 1 20 50">IIIII</textPath></text>"#,
    ));

    assert_eq!(turned.len(), 1);

    assert_close(turned[0].width(), upright[0].height());
    assert_close(turned[0].height(), upright[0].width());

    assert!(turned[0].low.x >= 50.0 - 1e-9, "{turned:?}");
    assert_eq!(around.len(), 5);

    let centre = Point2::new(60.0, -50.0);

    assert!(
        around
            .iter()
            .all(|letter| ((letter.low + letter.high) / 2.0 - centre).length() > 40.0),
        "{around:?}"
    );
}

#[test]
fn the_start_offset_and_anchor_place_text_along_its_path() {
    let at = |offset: &str, anchor: &str| {
        whole(&read(&format!(
            r##"<defs><path id="p" d="M 0 50 L 200 50"/></defs>
                <text font-size="20" text-anchor="{anchor}"><textPath href="#p" startOffset="{offset}">II</textPath></text>"##
        )))
    };

    let start = at("0", "start");
    let middle = at("50%", "middle");
    let end = at("100", "end");

    let face = regular();
    let scale = 20.0 / f64::from(face.units_per_em());

    let width = advance(&face, 'I') * 2.0 * scale;

    assert_close(middle.low.x - start.low.x, 100.0 - width / 2.0);
    assert_close(end.low.x - start.low.x, 100.0 - width);
}

#[test]
fn text_after_a_path_carries_on_from_where_the_path_text_ends() {
    let drawing =
        read(r#"<text font-size="20"><textPath path="M 10 80 L 10 10">I</textPath>I</text>"#);

    let outlines = loops(&drawing);

    assert_eq!(outlines.len(), 2);
    assert!(outlines[1].low.y > -80.0 + 1.0, "{outlines:?}");
    assert!(outlines[1].width() < outlines[1].height(), "{outlines:?}");
}

#[test]
fn a_text_length_spreads_the_letters_or_stretches_them() {
    let spaced = |length: &str| {
        loops(&read(&format!(
            r#"<text x="10" y="50" font-size="20" textLength="{length}">III</text>"#
        )))
    };
    let stretched = |length: &str| {
        loops(&read(&format!(
            r#"<text x="10" y="50" font-size="20" textLength="{length}" lengthAdjust="spacingAndGlyphs">I</text>"#
        )))
    };
    let followed = loops(&read(
        r#"<text x="10" y="50" font-size="20"><tspan textLength="100">II</tspan>I</text>"#,
    ));
    let natural = loops(&read(r#"<text x="10" y="50" font-size="20">III</text>"#));

    let (narrow, wide) = (spaced("100"), spaced("160"));

    assert_eq!(wide.len(), 3);

    assert_close(wide[1].low.x - narrow[1].low.x, 30.0);
    assert_close(wide[2].low.x - narrow[2].low.x, 60.0);
    assert_close(wide[0].low.x, narrow[0].low.x);

    let (single, double) = (stretched("20"), stretched("40"));

    assert_close(double[0].width(), single[0].width() * 2.0);
    assert_close(double[0].height(), single[0].height());

    let delta = followed[1].low.x - natural[1].low.x;

    assert_close(followed[2].low.x - natural[2].low.x, delta);
}

#[test]
fn a_baseline_shift_raises_or_lowers_its_letters() {
    let drawing = read(
        r#"<text x="10" y="50" font-size="20">I<tspan baseline-shift="super">I</tspan><tspan baseline-shift="sub">I</tspan><tspan baseline-shift="-3">I<tspan baseline-shift="50%" font-size="10">I</tspan></tspan>I</text>"#,
    );

    let outlines = loops(&drawing);

    let face = regular();
    let units = f64::from(face.units_per_em());
    let os2 = face.font.os2().unwrap();

    let raise = f64::from(os2.y_superscript_y_offset()).abs() / units * 20.0;
    let lower = f64::from(os2.y_subscript_y_offset()).abs() / units * 20.0;
    let metrics = face.font.metrics(Size::unscaled(), &face.location);
    let line = f64::from(metrics.ascent) - f64::from(metrics.descent) + f64::from(metrics.leading);

    assert!(raise > 0.0 && lower > 0.0 && line > units);
    assert_eq!(outlines.len(), 6);

    let base = outlines[0].low.y;

    assert_close(outlines[1].low.y - base, raise);
    assert_close(outlines[2].low.y - base, -lower);
    assert_close(outlines[3].low.y - base, -3.0);
    assert_close(outlines[4].low.y - base, -3.0 + 0.5 * line / units * 20.0);
    assert_close(outlines[5].low.y, base);
}

#[test]
fn nested_sub_and_super_shifts_add_up_by_the_size_each_was_set_at() {
    let drawing = read(
        r#"<text x="10" y="50" font-size="20">I<tspan baseline-shift="super" font-size="10">I<tspan baseline-shift="sub">I</tspan></tspan></text>"#,
    );

    let outlines = loops(&drawing);

    let face = regular();
    let units = f64::from(face.units_per_em());
    let os2 = face.font.os2().unwrap();

    let raise = f64::from(os2.y_superscript_y_offset()).abs() / units;
    let lower = f64::from(os2.y_subscript_y_offset()).abs() / units;
    let base = outlines[0].low.y;

    assert_eq!(outlines.len(), 3);

    assert_close(outlines[1].low.y - base, raise * 20.0);
    assert_close(outlines[2].low.y - base, raise * 20.0 - lower * 10.0);
}

#[test]
fn without_font_data_text_is_left_out_with_a_note() {
    let text = svg(r#"<line x1="0" y1="0" x2="10" y2="0"/><text y="50">Label</text>"#);

    let drawing = parse_svg(&text, TextOutlines::LeftOut).unwrap();
    let unusable = parse_svg(
        &text,
        TextOutlines::InFont {
            upright: b"not a font",
            italic: Some(INTER_ITALIC),
        },
    )
    .unwrap();
    let only_text = parse_svg(&svg(r#"<text y="50">Label</text>"#), TextOutlines::LeftOut);

    for drawing in [&drawing, &unusable] {
        assert_eq!(drawing.curves.len(), 1);
        assert!(
            drawing
                .notes
                .iter()
                .any(|note| note.starts_with("1 text was left out")),
            "{:?}",
            drawing.notes
        );
    }

    assert!(matches!(only_text, Err(ImportError::Empty { .. })));
}

#[test]
fn hidden_and_unpainted_spans_draw_nothing_but_keep_their_room() {
    let drawing = read(
        r#"<text x="0" y="50" font-size="20">I<tspan visibility="hidden">I</tspan><tspan fill="none" stroke="none">I</tspan>I<tspan display="none">IIII</tspan></text>"#,
    );
    let plain = loops(&read(r#"<text x="0" y="50" font-size="20">IIII</text>"#));

    let outlines = loops(&drawing);

    assert_eq!(outlines.len(), 2);

    assert_close(outlines[1].low.x, plain[3].low.x);
}

fn profile_curve(entity: u64, curve: &DrawingCurve) -> ProfileCurve {
    match curve {
        DrawingCurve::Line { start, end } => ProfileCurve::line(entity, *start, *end),

        DrawingCurve::Spline { control_points } => {
            let count = control_points.len();
            let knots = [vec![0.0; count], vec![1.0; count]].concat();
            ProfileCurve::spline(entity, count - 1, knots, control_points.clone())
        }

        other => panic!("a letter drew {other:?}"),
    }
}

#[test]
fn overlapping_strokes_merge_so_the_default_regions_fill_the_whole_letter() {
    let drawing = read(r#"<text x="0" y="0" font-size="2048">e</text>"#);

    let curves: Vec<ProfileCurve> = (0..)
        .zip(&drawing.curves)
        .map(|(entity, curve)| profile_curve(entity, curve))
        .collect();
    let profile = Profile::new(&curves).unwrap();
    let chosen = profile.select(&Selection::EvenDepth).unwrap();
    let inside = |x: f64, y: f64| {
        chosen
            .iter()
            .any(|region| region.contains(Point2::new(x, y)))
    };

    assert_eq!(profile.regions().len(), 2);
    assert_eq!(chosen.len(), 1);
    assert_eq!(chosen[0].holes().len(), 1);
    assert!(inside(256.0, 574.0), "where the bar overlaps the bowl");
    assert!(inside(600.0, 574.0), "the bar");
    assert!(!inside(600.0, 800.0), "the eye");
    assert!(!inside(600.0, 300.0), "the mouth");
}

const ROUND_PATH: &str = "M 100 50 A 40 40 0 1 1 20 50 A 40 40 0 1 1 100 50";

fn radii_round_the_circle(drawing: &Drawing) -> Vec<f64> {
    let centre = Point2::new(60.0, -50.0);
    drawing
        .curves
        .iter()
        .flat_map(points)
        .map(|point| (point - centre).length())
        .collect()
}

#[test]
fn stretched_text_on_a_straight_path_is_the_text_on_that_baseline() {
    let straight = read(r#"<text x="10" y="50" font-size="20">HIH</text>"#);
    let stretched = read(
        r##"<text font-size="20"><textPath path="M 10 50 L 190 50" method="stretch">HIH</textPath></text>"##,
    );

    assert_same_bounds(&loops(&stretched), &loops(&straight));

    assert_eq!(stretched.curves.len(), straight.curves.len());
    assert!(stretched.notes.is_empty(), "{:?}", stretched.notes);
}

#[test]
fn stretched_letters_bend_with_a_curved_path_while_aligned_ones_stay_rigid() {
    let dash = |method: &str| {
        read(&format!(
            r#"<text font-size="20"><textPath path="{ROUND_PATH}" method="{method}" startOffset="30">—</textPath></text>"#
        ))
    };

    let stretched = dash("stretch");
    let aligned = dash("align");

    let face = regular();
    let extent = glyph_extent(&face, '—');
    let scale = 20.0 / f64::from(face.units_per_em());

    let (bottom, top) = (40.0 + extent.low.y * scale, 40.0 + extent.high.y * scale);

    let on_the_two_edges = |drawing: &Drawing| {
        radii_round_the_circle(drawing)
            .iter()
            .all(|radius| (radius - bottom).abs() < 0.03 || (radius - top).abs() < 0.03)
    };

    assert!(
        on_the_two_edges(&stretched),
        "{:?}",
        radii_round_the_circle(&stretched)
    );
    assert!(
        !on_the_two_edges(&aligned),
        "{:?}",
        radii_round_the_circle(&aligned)
    );
    assert!(stretched.curves.len() > aligned.curves.len());

    loops(&stretched);
}

#[test]
fn stretched_letters_past_the_end_of_the_path_are_left_out_as_aligned_ones_are() {
    let stretched = read(
        r#"<text font-size="20"><textPath path="M 10 50 L 40 50" method="stretch">HHHHH</textPath></text>"#,
    );
    let aligned =
        read(r#"<text font-size="20"><textPath path="M 10 50 L 40 50">HHHHH</textPath></text>"#);

    assert_eq!(loops(&stretched).len(), loops(&aligned).len());
    assert!(
        stretched
            .notes
            .iter()
            .any(|note| note.contains("running past the end")),
        "{:?}",
        stretched.notes
    );
}

#[test]
fn auto_spacing_matches_exact_on_a_straight_path_and_spreads_letters_round_a_curve() {
    let on = |path: &str, spacing: &str| {
        read(&format!(
            r#"<text font-size="40"><textPath path="{path}" spacing="{spacing}">IIIII</textPath></text>"#
        ))
    };
    let angle = |drawing: &Drawing| {
        let centre = Point2::new(60.0, -50.0);
        let letters = loops(drawing);
        let turned = |bounds: &Bounds| {
            let middle = (bounds.low + bounds.high) / 2.0 - centre;
            (-middle.y.atan2(middle.x)).rem_euclid(std::f64::consts::TAU)
        };

        let mut angles: Vec<f64> = letters.iter().map(turned).collect();

        angles.sort_by(f64::total_cmp);
        angles
    };

    assert_same_bounds(
        &loops(&on("M 10 50 L 190 50", "auto")),
        &loops(&on("M 10 50 L 190 50", "exact")),
    );

    let tight = "M 75 50 A 15 15 0 1 1 45 50 A 15 15 0 1 1 75 50";
    let (auto, exact) = (on(tight, "auto"), on(tight, "exact"));

    let (auto, exact) = (angle(&auto), angle(&exact));

    assert_eq!(auto.len(), 5);
    assert!(
        auto[4] - auto[0] > exact[4] - exact[0],
        "{auto:?} against {exact:?}"
    );
}

const ON_THE_LONG_PATH: &str =
    r##"<text font-size="2"><textPath href="#long">I</textPath></text>"##;

fn long_path(segments: usize) -> String {
    let mut data = String::from("M 10 50");

    for segment in 1..=segments {
        let x = 10.0 + segment as f64 * 0.01;
        let y = if segment % 2 == 0 { 50 } else { 51 };

        data.push_str(&format!(" L {x} {y}"));
    }
    format!(r#"<defs><path id="long" d="{data}"/></defs>"#)
}

fn measured(body: &str) -> (Result<Drawing, ImportError>, usize) {
    let in_inter = TextOutlines::InFont {
        upright: INTER,
        italic: Some(INTER_ITALIC),
    };
    tally::measure(|| parse_svg(&svg(body), in_inter))
}

#[test]
fn text_paths_naming_one_long_path_trace_it_once() {
    let segments = 4_000;
    let texts = 100;
    let traced_once = segments * 3;

    let (one, _) = measured(&format!("{}{ON_THE_LONG_PATH}", long_path(segments)));
    let (many, steps) = measured(&format!(
        "{}{}",
        long_path(segments),
        ON_THE_LONG_PATH.repeat(texts)
    ));

    assert_eq!(
        many.unwrap().curves.len(),
        one.unwrap().curves.len() * texts
    );
    assert!(steps < 2 * traced_once, "{steps}");
}

#[test]
fn text_paths_and_uses_repeating_a_long_path_past_the_copy_limit_are_refused_quickly() {
    let segments = 4_000;
    let repeats = 300;
    let traced_once = segments * 3;

    let (named, named_steps) = measured(&format!(
        "{}{}",
        long_path(segments),
        ON_THE_LONG_PATH.repeat(repeats)
    ));
    let (used, used_steps) = measured(&format!(
        r##"{}<defs><g id="label">{ON_THE_LONG_PATH}</g></defs>{}"##,
        long_path(segments),
        r##"<use href="#label"/>"##.repeat(repeats)
    ));

    assert_eq!(named.unwrap_err(), ImportError::TooManyCopies);
    assert_eq!(used.unwrap_err(), ImportError::TooManyCopies);
    assert!(named_steps < 2 * traced_once, "{named_steps}");
    assert!(used_steps < 2 * traced_once, "{used_steps}");
}

const SIGNS: [char; 4] = ['\u{2300}', '\u{21a7}', '\u{2334}', '\u{2335}'];

fn sign_bounds(character: char, weight: f64, italic: bool, size: f64, at: Point2) -> (Bounds, f64) {
    let mut typeface = Typeface::parse(INTER, Some(INTER_ITALIC)).unwrap();

    let instance = typeface.instance(weight, italic);
    let drawn = typeface.sign(instance, character).unwrap().unwrap();
    let scale = size / typeface.units_per_em();

    let points = drawn
        .outline
        .iter()
        .flat_map(|segment| match segment {
            Segment::Line(from, to) => vec![*from, *to],
            Segment::Bezier(points) => points.clone(),
        })
        .map(|point| Point2::new(at.x + point.x * scale, -at.y + point.y * scale));

    (Bounds::of(points), drawn.advance * scale)
}

fn assert_bounds_close(actual: &Bounds, expected: &Bounds) {
    assert_close(actual.low.x, expected.low.x);
    assert_close(actual.low.y, expected.low.y);
    assert_close(actual.high.x, expected.high.x);
    assert_close(actual.high.y, expected.high.y);
}

#[test]
fn the_diameter_depth_counterbore_and_countersink_signs_are_drawn_without_a_note() {
    for character in SIGNS {
        let drawing = read(&format!(
            r#"<text x="10" y="50" font-size="20">{character}</text>"#
        ));
        let (expected, _) = sign_bounds(character, 400.0, false, 20.0, Point2::new(10.0, 50.0));

        assert!(!drawing.curves.is_empty(), "{character}");
        assert!(!loops(&drawing).is_empty(), "{character}");

        assert_bounds_close(&whole(&drawing), &expected);

        assert!(drawing.notes.is_empty(), "{character}: {:?}", drawing.notes);
    }
}

#[test]
fn a_sign_advances_the_pen_by_its_own_width_and_takes_no_kerning() {
    let face = regular();
    let scale = 20.0 / f64::from(face.units_per_em());
    let extent = glyph_extent(&face, 'I');

    for character in SIGNS {
        let drawing = read(&format!(
            r#"<text x="10" y="50" font-size="20">{character}I</text>"#
        ));
        let (_, advance) = sign_bounds(character, 400.0, false, 20.0, Point2::new(10.0, 50.0));
        let letter = loops(&drawing).pop().unwrap();

        assert_close(letter.low.x, 10.0 + advance + extent.low.x * scale);

        assert!(drawing.notes.is_empty(), "{character}: {:?}", drawing.notes);
    }
}

#[test]
fn signs_follow_the_weight_and_lean_of_their_span() {
    for character in SIGNS {
        let drawing = read(&format!(
            r#"<text x="10" y="50" font-size="20">I<tspan font-weight="700" font-style="italic">{character}</tspan></text>"#
        ));
        let regular_advance = advance(&regular(), 'I') * 20.0 / f64::from(regular().units_per_em());
        let (expected, _) = sign_bounds(
            character,
            700.0,
            true,
            20.0,
            Point2::new(10.0 + regular_advance, 50.0),
        );
        let (upright, _) = sign_bounds(
            character,
            400.0,
            false,
            20.0,
            Point2::new(10.0 + regular_advance, 50.0),
        );

        let drawn = Bounds::of(
            drawing
                .curves
                .iter()
                .flat_map(points)
                .filter(|point| point.x > 10.0 + regular_advance),
        );

        assert_bounds_close(&drawn, &expected);

        assert!(expected.width() != upright.width(), "{character}");
        assert!(drawing.notes.is_empty(), "{character}: {:?}", drawing.notes);
    }
}

#[test]
fn signs_on_a_path_sit_on_it_as_signs_on_that_baseline_do() {
    for character in SIGNS {
        let straight = read(&format!(
            r#"<text x="10" y="50" font-size="20">I{character}I</text>"#
        ));
        let on_path = read(&format!(
            r##"<defs><path id="p" d="M 10 50 L 190 50"/></defs>
                <text font-size="20"><textPath href="#p">I{character}I</textPath></text>"##
        ));

        assert_same_bounds(&loops(&on_path), &loops(&straight));

        assert!(on_path.notes.is_empty(), "{character}: {:?}", on_path.notes);
    }
}

#[test]
fn signs_bend_with_a_curved_path_and_stretched_signs_follow_it() {
    for character in SIGNS {
        let curved = read(&format!(
            r##"<defs><path id="p" d="M 20 80 A 60 60 0 0 1 180 80"/></defs>
                <text font-size="20"><textPath href="#p">I{character}I</textPath></text>"##
        ));
        let stretched = read(&format!(
            r##"<defs><path id="p" d="M 20 80 A 60 60 0 0 1 180 80"/></defs>
                <text font-size="20"><textPath href="#p" method="stretch">I{character}I</textPath></text>"##
        ));
        let flat = read(&format!(
            r#"<text x="20" y="80" font-size="20">I{character}I</text>"#
        ));

        for drawing in [&curved, &stretched] {
            assert!(drawing.notes.is_empty(), "{character}: {:?}", drawing.notes);
            assert!(loops(drawing).len() >= 3, "{character}");
            assert!(
                whole(drawing).height() > whole(&flat).height(),
                "{character}"
            );
        }
    }
}
