use std::time::SystemTime;

use crate::{
    fixtures,
    read::{Held, ReadError, StepSolid, read_step, read_step_copies},
    write::{StepBody, write_step},
};

fn round_trip(name: &str, solid: &caditor_kernel::Solid) -> caditor_kernel::Solid {
    let text = write_step(
        &[StepBody {
            name,
            solid,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        name,
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();
    let mut model = read_step(&text).unwrap_or_else(|error| panic!("{name}: {error}"));

    assert!(model.notes.is_empty(), "{name}: {:?}", model.notes);
    assert_eq!(model.solids.len(), 1, "{name}");

    let read = model.solids.remove(0);

    assert_eq!(read.name, name);
    read.solid
}

fn assert_same_shape(name: &str, original: &caditor_kernel::Solid, read: &caditor_kernel::Solid) {
    let coarse = caditor_kernel::SamplingTolerance::new(0.05, 0.3).unwrap();
    let mesh = read.tessellate(&coarse).unwrap();
    let before = fixtures::mesh_volume(&original.tessellate(&coarse).unwrap());
    let after = fixtures::mesh_volume(&mesh);
    let surfaces: Vec<&caditor_kernel::Surface> =
        original.faces().map(|(_, face)| face.surface()).collect();

    assert_eq!(read.faces().count(), original.faces().count(), "{name}");
    assert_eq!(read.edges().count(), original.edges().count(), "{name}");
    assert_eq!(
        read.vertices().count(),
        original.vertices().count(),
        "{name}"
    );
    assert_eq!(read.shells().count(), original.shells().count(), "{name}");
    assert!(
        (before - after).abs() < 1e-5 * before,
        "{name}: {before} vs {after}"
    );

    for (index, face) in mesh.faces().iter().enumerate() {
        let surface = surfaces[index];
        let corners: std::collections::BTreeSet<u32> = mesh.triangles()[face.triangles.clone()]
            .iter()
            .flat_map(|triangle| mesh.triangle_positions(*triangle).unwrap())
            .collect();
        let mut hint = None;

        for corner in corners {
            let point = mesh.position(corner).unwrap();
            let gap_from = |foot| surface.point_at(foot).distance(point);
            let hinted = hint.map(|hint| surface.project(point, Some(hint)));

            let foot = match hinted {
                Some(foot) if gap_from(foot) <= caditor_kernel::LINEAR_RESOLUTION => foot,
                _ => surface.project(point, None),
            };

            hint = Some(foot);

            let gap = gap_from(foot);

            assert!(
                gap <= caditor_kernel::LINEAR_RESOLUTION,
                "{name}: face {index} is {gap} mm off the original at {point}"
            );
        }
    }
}

#[test]
fn every_fixture_survives_a_round_trip() {
    for (name, solid) in fixtures::all() {
        let read = round_trip(name, &solid);

        assert_same_shape(name, &solid, &read);
    }
}

#[test]
fn files_without_solids_are_refused_in_words() {
    assert_eq!(read_step("solid cube"), Err(ReadError::NotStep));

    let empty = "ISO-10303-21;HEADER;ENDSEC;DATA;#1=CARTESIAN_POINT('',(0.,0.,0.));ENDSEC;END-ISO-10303-21;";

    assert_eq!(read_step(empty), Err(ReadError::NoSolids(Held::default())));
    assert_eq!(
        read_step("ISO-10303-21;\nDATA;\n#1=X(;"),
        Err(ReadError::NoSolids(Held::default()))
    );
}

#[test]
fn a_file_cut_short_inside_its_data_reads_the_solids_before_the_cut() {
    let solid = fixtures::plate_with_hole();
    let written = write_step(
        &[StepBody {
            name: "plate",
            solid: &solid,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "plate",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();
    let (data, _) = written.split_once("ENDSEC;\nEND-ISO-10303-21;").unwrap();
    let interrupted = format!("{data}#999999=CARTESIAN_POINT('',(1.,2.");

    let model = read_step(&interrupted).unwrap();

    assert_eq!(model.solids.len(), 1);
    assert!(
        model.notes.iter().any(|note| note.contains("cut short")),
        "{:?}",
        model.notes
    );

    let halved = written.get(..written.len() / 2).unwrap();

    assert!(matches!(
        read_step(halved),
        Err(ReadError::NoSolids(_) | ReadError::NotRebuilt { .. })
    ));
}

#[test]
fn a_file_with_a_damaged_header_and_no_closing_line_still_reads_its_solids() {
    let solid = fixtures::plate_with_hole();
    let written = write_step(
        &[StepBody {
            name: "plate",
            solid: &solid,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "plate",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();
    let (header, data) = written.split_once("DATA;").unwrap();

    let damaged = format!(
        "{}\nFILE_NAME('broken'\nENDSEC;\nDATA;{}",
        header.split_once("HEADER;").unwrap().0.to_owned() + "HEADER;",
        data.trim_end().trim_end_matches("END-ISO-10303-21;")
    );

    let model = read_step(&damaged).unwrap();

    assert_eq!(model.solids.len(), 1);
    assert_eq!(model.notes.len(), 2, "{:?}", model.notes);
    assert!(model.notes.iter().any(|note| note.contains("header")));
    assert!(model.notes.iter().any(|note| note.contains("closing line")));
}

fn sample(text: &str) -> crate::read::StepModel {
    read_step(text).unwrap_or_else(|error| panic!("{error}"))
}

fn assert_volume(solid: &caditor_kernel::Solid, expected: f64) {
    let volume = fixtures::volume(solid);

    assert!(
        (volume - expected).abs() < 1e-3 * expected,
        "{volume} vs {expected}"
    );
}

#[test]
fn files_from_opencascade_import_with_their_volumes() {
    let tee = sample(include_str!("samples/tee.step"));

    assert_eq!(tee.solids.len(), 1);

    assert_volume(&tee.solids[0].solid, 9992.2416);

    let loft = sample(include_str!("samples/loft.step"));

    assert_volume(&loft.solids[0].solid, 4494.9012);

    let sphere = sample(include_str!("samples/sphere_nurbs.step"));

    assert_volume(
        &sphere.solids[0].solid,
        4.0 / 3.0 * std::f64::consts::PI * 125.0,
    );

    let cavity = sample(include_str!("samples/void.step"));

    assert_eq!(cavity.solids[0].solid.shells().count(), 2);

    assert_volume(
        &cavity.solids[0].solid,
        8000.0 - 4.0 / 3.0 * std::f64::consts::PI * 125.0,
    );

    let torus = sample(include_str!("samples/torus_part.step"));

    assert_volume(&torus.solids[0].solid, 1332.3966);

    let pair = sample(include_str!("samples/two_solids.step"));

    assert_eq!(pair.solids.len(), 2);

    assert_volume(&pair.solids[0].solid, 1000.0);
    assert_volume(&pair.solids[1].solid, std::f64::consts::PI * 9.0 * 10.0);

    for model in [&tee, &loft, &sphere, &cavity, &torus, &pair] {
        assert!(model.notes.is_empty(), "{:?}", model.notes);
    }
}

#[test]
fn a_void_written_facing_outward_is_turned_to_face_its_cavity() {
    let original = include_str!("samples/void.step");
    let outward = original.replace(
        "ORIENTED_CLOSED_SHELL('',*,#166,.F.)",
        "ORIENTED_CLOSED_SHELL('',*,#166,.T.)",
    );

    let cavity = sample(&outward);

    assert_ne!(outward, original);
    assert!(cavity.notes.is_empty(), "{:?}", cavity.notes);
    assert_eq!(cavity.solids[0].solid.shells().count(), 2);

    assert_volume(
        &cavity.solids[0].solid,
        8000.0 - 4.0 / 3.0 * std::f64::consts::PI * 125.0,
    );
}

#[test]
fn assembly_parts_are_placed_and_named_after_their_products() {
    let model = sample(include_str!("samples/assembly.step"));
    let names: Vec<&str> = model
        .solids
        .iter()
        .map(|solid| solid.name.as_str())
        .collect();

    assert_eq!(names, ["Block", "Pin"]);

    let bounds = |index: usize| model.solids[index].solid.bounding_box().unwrap();
    let near = |a: caditor_geometry::Point3, b: [f64; 3]| {
        a.distance(caditor_geometry::Point3::from_array(b)) < 1e-9
    };

    assert!(near(bounds(0).min(), [80.0, 0.0, 0.0]) && near(bounds(0).max(), [100.0, 10.0, 5.0]));
    assert!(near(bounds(1).min(), [-2.0, 20.0, -2.0]) && near(bounds(1).max(), [2.0, 50.0, 2.0]));
}

fn screws_and_a_bed(screws: usize) -> String {
    let plate = fixtures::plate_with_hole();
    let body = |name| StepBody {
        name,
        solid: &plate,
        colour: None,
        opacity: None,
        layer: None,
        threads: &[],
        faces: &[],
    };
    let text = write_step(
        &[body("Screw"), body("Bed")],
        "Printer",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let first = lines
        .iter()
        .position(|line| line.contains("NEXT_ASSEMBLY_USAGE_OCCURRENCE('1','Screw'"))
        .unwrap();

    let placing = &lines[first..first + 5];
    let own: Vec<&str> = placing
        .iter()
        .map(|line| line.split('=').next().unwrap())
        .collect();
    let renumbered = |line: &str, copy: usize| {
        let mut out = String::new();
        let mut rest = line;

        while let Some(at) = rest.find('#') {
            out.push_str(&rest[..at]);

            let digits = rest[at + 1..]
                .find(|character: char| !character.is_ascii_digit())
                .map_or(rest.len(), |end| at + 1 + end);
            let reference = &rest[at..digits];

            match own.iter().position(|id| *id == reference) {
                Some(index) => out.push_str(&format!("#{}", 1_000_000 + copy * 5 + index)),
                None => out.push_str(reference),
            }

            rest = &rest[digits..];
        }

        out.push_str(rest);
        out
    };

    let copies: String = (1..screws)
        .flat_map(|copy| placing.iter().map(move |line| (copy, *line)))
        .map(|(copy, line)| renumbered(line, copy) + "\n")
        .collect();
    text.replacen(
        "ENDSEC;\nEND-ISO-10303-21;",
        &format!("{copies}ENDSEC;\nEND-ISO-10303-21;"),
        1,
    )
}

#[test]
fn a_part_after_more_than_a_thousand_copies_of_another_is_imported_with_them() {
    let text = screws_and_a_bed(1500);

    let copies = read_step_copies(&text).unwrap();
    let separate = read_step(&text).unwrap();

    assert_eq!(copies.copies.len(), 1501);
    assert!(copies.copies.iter().any(|copy| copy.name == "Bed"));
    assert!(copies.notes.is_empty(), "{:?}", copies.notes);
    assert_eq!(separate.solids.len(), 1000);
    assert_eq!(
        separate.notes,
        [
            "The file places parts more than 1000 times in all; only the first 1000 copies were \
          imported."
        ]
    );
}

#[test]
fn a_file_placing_parts_more_than_ten_thousand_times_keeps_the_first_and_says_so() {
    let text = screws_and_a_bed(10_001);

    let copies = read_step_copies(&text).unwrap();

    assert_eq!(copies.copies.len(), 10_000);
    assert!(
        copies
            .copies
            .iter()
            .all(|copy| copy.name.starts_with("Screw"))
    );
    assert_eq!(
        copies.notes,
        [
            "The file places parts more than 10000 times in all; only the first 10000 copies were \
          imported."
        ]
    );
}

#[test]
fn assembly_parts_placed_by_scaling_or_mirroring_operators_are_scaled_or_mirrored() {
    let original = sample(include_str!("samples/assembly.step"));
    let placed_by = |operator: &str| {
        let text = include_str!("samples/assembly.step")
            .replace(
                "#48 = ITEM_DEFINED_TRANSFORMATION('','',#11,#15);",
                operator,
            )
            .replace(
                "ENDSEC;\nEND-ISO-10303-21;",
                "#9100=DIRECTION('',(1.,0.,0.));\nENDSEC;\nEND-ISO-10303-21;",
            );

        assert!(text.contains("#9100="));
        sample(&text)
    };
    let near = |a: caditor_geometry::Point3, b: [f64; 3]| {
        a.distance(caditor_geometry::Point3::from_array(b)) < 1e-9
    };
    let block_volume = fixtures::volume(&original.solids[0].solid);

    let doubled = placed_by("#48 = CARTESIAN_TRANSFORMATION_OPERATOR_3D('','',#18,$,#16,2.,#17);");
    let mirrored =
        placed_by("#48 = CARTESIAN_TRANSFORMATION_OPERATOR_3D('','',#18,#9100,#16,1.,#17);");

    for model in [&doubled, &mirrored] {
        assert!(model.notes.is_empty(), "{:?}", model.notes);
        assert_eq!(model.solids.len(), 2);

        for solid in &model.solids {
            assert_eq!(solid.solid.validate(), Ok(()), "{}", solid.name);
        }
    }

    let block = |model: &crate::read::StepModel| model.solids[0].solid.bounding_box().unwrap();

    assert!(
        near(block(&doubled).min(), [60.0, 0.0, 0.0]),
        "{:?}",
        block(&doubled)
    );
    assert!(
        near(block(&doubled).max(), [100.0, 20.0, 10.0]),
        "{:?}",
        block(&doubled)
    );

    assert_volume(&doubled.solids[0].solid, 8.0 * block_volume);

    assert!(
        near(block(&mirrored).min(), [100.0, 0.0, 0.0]),
        "{:?}",
        block(&mirrored)
    );
    assert!(
        near(block(&mirrored).max(), [120.0, 10.0, 5.0]),
        "{:?}",
        block(&mirrored)
    );

    assert_volume(&mirrored.solids[0].solid, block_volume);
}

#[test]
fn lengths_follow_the_unit_of_the_file() {
    let solid = fixtures::plate_with_hole();
    let text = write_step(
        &[StepBody {
            name: "Plate",
            solid: &solid,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "Plate",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap()
    .replace("SI_UNIT(.MILLI.,.METRE.)", "SI_UNIT(.CENTI.,.METRE.)");
    let model = sample(&text);
    let expected = fixtures::volume(&solid) * 1000.0;

    assert_volume(&model.solids[0].solid, expected);

    assert_eq!(
        model.notes,
        ["The file measures lengths in centimetres, so they were converted to millimetres."]
    );

    let inches = write_step(
        &[StepBody {
            name: "Plate",
            solid: &solid,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "Plate",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap()
    .replace(
        "(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.))",
        "(CONVERSION_BASED_UNIT('INCH',#9001) LENGTH_UNIT() NAMED_UNIT(#9002))",
    )
    .replace(
        "ENDSEC;\nEND-ISO-10303-21;",
        "#9001=(LENGTH_MEASURE_WITH_UNIT() MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#9003));\n\
         #9002=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);\n\
         #9003=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
         ENDSEC;\nEND-ISO-10303-21;",
    );

    assert!(inches.contains("#9001="));

    let model = sample(&inches);

    assert_volume(
        &model.solids[0].solid,
        fixtures::volume(&solid) * 25.4_f64.powi(3),
    );

    assert_eq!(
        model.notes,
        ["The file measures lengths in inches, so they were converted to millimetres."]
    );

    let unnamed = write_step(
        &[StepBody {
            name: "Plate",
            solid: &solid,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "Plate",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap()
    .replace(
        "GLOBAL_UNIT_ASSIGNED_CONTEXT(",
        "GLOBAL_UNIT_ASSIGNED_CONTEX(",
    );
    let model = sample(&unnamed);

    assert_eq!(
        model.notes,
        ["The file does not say which unit it uses, so its numbers were read as millimetres."]
    );
}

#[test]
fn bezier_and_uniform_curves_and_surfaces_are_read_with_the_standard_knots() {
    use caditor_geometry::Point3;
    use caditor_kernel::{Curve, Surface};

    use crate::{
        part21::parse,
        read::{
            geometry::{Geometry, MAX_WORK, Work},
            graph::Graph,
            units::Units,
        },
    };

    let points: Vec<(f64, f64, f64)> = (0..7)
        .map(|index| {
            let x = index as f64;
            (x, if index % 3 == 0 { 0.0 } else { 2.0 }, 0.0)
        })
        .collect();
    let mut data: Vec<String> = points
        .iter()
        .enumerate()
        .map(|(index, (x, y, z))| {
            format!("#{}=CARTESIAN_POINT('',({x:?},{y:?},{z:?}));", index + 1)
        })
        .collect();
    let list = (1..=7)
        .map(|index| format!("#{index}"))
        .collect::<Vec<_>>()
        .join(",");

    data.push(format!(
        "#20=BEZIER_CURVE('',3,({list}),.UNSPECIFIED.,.F.,.F.);"
    ));
    data.push(format!(
        "#21=QUASI_UNIFORM_CURVE('',3,({list}),.UNSPECIFIED.,.F.,.F.);"
    ));
    data.push(format!(
        "#22=UNIFORM_CURVE('',3,({list}),.UNSPECIFIED.,.F.,.F.);"
    ));
    data.push(format!(
        "#23=(BEZIER_CURVE() BOUNDED_CURVE() B_SPLINE_CURVE(3,({list}),.UNSPECIFIED.,.F.,.F.) \
         CURVE() GEOMETRIC_REPRESENTATION_ITEM() REPRESENTATION_ITEM(''));"
    ));

    let grid = "((#1,#2,#3,#4),(#2,#3,#4,#5),(#3,#4,#5,#6),(#4,#5,#6,#7))";

    data.push(format!(
        "#30=BEZIER_SURFACE('',3,3,{grid},.UNSPECIFIED.,.F.,.F.,.F.);"
    ));

    let text = format!(
        "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n{}\nENDSEC;\nEND-ISO-10303-21;\n",
        data.join("\n")
    );
    let exchange = parse(&text).unwrap();
    let geometry = Geometry::new(Graph::new(&exchange), Units::default(), Work::new(MAX_WORK));
    let point = |index: usize| {
        let (x, y, z) = points[index];
        Point3::new(x, y, z)
    };

    for id in [20, 23] {
        let Curve::BSpline(bezier) = geometry.curve(id).unwrap() else {
            panic!("a Bézier curve is a B-spline");
        };
        let domain = bezier.domain();

        let joint = bezier.point(domain.start() + domain.length() / 2.0);

        assert!(joint.distance(point(3)) < 1e-12, "#{id}: {joint}");
    }

    for id in [21, 22] {
        assert!(matches!(geometry.curve(id), Ok(Curve::BSpline(_))), "#{id}");
    }

    assert!(matches!(geometry.surface(30), Ok(Surface::BSpline(_))));
}

#[test]
fn a_single_body_takes_its_product_name_and_several_keep_their_own() {
    let solid = fixtures::plate_with_hole();
    let single = write_step(
        &[StepBody {
            name: "Body1",
            solid: &solid,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "Bracket",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();

    assert_eq!(sample(&single).solids[0].name, "Body1");

    let from_elsewhere = single.replace(
        "MANIFOLD_SOLID_BREP('Body1'",
        "MANIFOLD_SOLID_BREP('Solid 7'",
    );

    assert_eq!(sample(&from_elsewhere).solids[0].name, "Body1");

    let product_named = single.replace("PRODUCT('Body1','Body1'", "PRODUCT('Bracket','Bracket'");

    assert!(product_named.contains("PRODUCT('Bracket'"));
    assert_eq!(sample(&product_named).solids[0].name, "Bracket");

    let pair = write_step(
        &[
            StepBody {
                name: "Left",
                solid: &solid,
                colour: None,
                opacity: None,
                layer: None,
                threads: &[],
                faces: &[],
            },
            StepBody {
                name: "Right",
                solid: &solid,
                colour: None,
                opacity: None,
                layer: None,
                threads: &[],
                faces: &[],
            },
        ],
        "Bracket",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();
    let names: Vec<String> = sample(&pair)
        .solids
        .into_iter()
        .map(|solid| solid.name)
        .collect();

    assert_eq!(names, ["Left", "Right"]);
}

#[test]
fn coloured_bodies_read_back_as_the_same_solids() {
    let solid = fixtures::plate_with_hole();
    let step = write_step(
        &[
            StepBody {
                name: "Red",
                solid: &solid,
                colour: Some([200, 30, 30]),
                opacity: None,
                layer: None,
                threads: &[],
                faces: &[],
            },
            StepBody {
                name: "Plain",
                solid: &solid,
                colour: None,
                opacity: None,
                layer: None,
                threads: &[],
                faces: &[],
            },
        ],
        "Bracket",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();

    let names: Vec<String> = sample(&step)
        .solids
        .into_iter()
        .map(|solid| solid.name)
        .collect();

    assert_eq!(names, ["Red", "Plain"]);
}

pub(super) fn faceted_cube(top: &str, missing_face: bool) -> String {
    const FACES: [[usize; 4]; 6] = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];

    let mut data = String::new();

    for index in 0..8 {
        let pick = |bit: usize| if index & bit == 0 { 0.0 } else { 10.0 };

        data.push_str(&format!(
            "#{}=CARTESIAN_POINT('',({:?},{:?},{:?}));\n",
            index + 1,
            pick(1),
            pick(2),
            pick(4)
        ));
    }

    let mut faces = Vec::new();

    for (face, corners) in FACES.iter().enumerate() {
        if missing_face && face == 5 {
            continue;
        }

        let mut points: Vec<String> = corners
            .iter()
            .map(|corner| format!("#{}", corner + 1))
            .collect();

        let orientation = if face == 3 {
            points.reverse();
            ".F."
        } else {
            ".T."
        };

        data.push_str(&format!(
            "#{}=POLY_LOOP('',({}));\n#{}=FACE_OUTER_BOUND('',#{},{orientation});\n#{}=FACE('',(#{}));\n",
            10 + face,
            points.join(","),
            20 + face,
            10 + face,
            30 + face,
            20 + face
        ));
        faces.push(format!("#{}", 30 + face));
    }

    let shell = if missing_face {
        "OPEN_SHELL"
    } else {
        "CLOSED_SHELL"
    };

    data.push_str(&format!(
        "#40={shell}('',({}));\n#41={top};\n",
        faces.join(",")
    ));
    format!("ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n{data}ENDSEC;\nEND-ISO-10303-21;\n")
}

#[test]
fn a_solid_is_imported_past_an_entry_that_cannot_be_read_with_a_note() {
    let text = faceted_cube("FACETED_BREP('cube',#40)", false).replacen(
        "DATA;\n",
        "DATA;\n#900=@@;\n#901=THING(1,2 3);\n",
        1,
    );

    let model = sample(&text);

    assert_eq!(model.solids.len(), 1);

    assert_volume(&model.solids[0].solid, 1000.0);

    assert!(
        model
            .notes
            .iter()
            .any(|note| note.starts_with("2 entries of the file") && note.contains("line 5")),
        "{:?}",
        model.notes
    );
}

#[test]
fn faceted_solids_and_closed_surface_models_are_imported() {
    for top in [
        "FACETED_BREP('cube',#40)",
        "SHELL_BASED_SURFACE_MODEL('cube',(#40))",
    ] {
        let model = sample(&faceted_cube(top, false));

        assert_eq!(model.solids.len(), 1, "{top}");
        assert_eq!(model.solids[0].solid.faces().count(), 6, "{top}");

        assert_volume(&model.solids[0].solid, 1000.0);
    }

    let open = read_step(&faceted_cube(
        "SHELL_BASED_SURFACE_MODEL('open',(#40))",
        true,
    ));

    assert_eq!(
        open.map(|model| model.solids.len()),
        Err(ReadError::NoSolids(Held {
            surface_bodies: 1,
            ..Held::default()
        }))
    );
}

#[test]
fn a_composite_curve_follows_its_trimmed_segments() {
    use caditor_geometry::Point3;

    use crate::{
        part21::parse,
        read::{
            geometry::{Geometry, MAX_WORK, Work},
            graph::Graph,
            units::Units,
        },
    };

    let text = "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n\
        #1=CARTESIAN_POINT('',(0.,0.,0.));#2=CARTESIAN_POINT('',(10.,0.,0.));\n\
        #3=CARTESIAN_POINT('',(10.,5.,0.));#4=DIRECTION('',(1.,0.,0.));\n\
        #5=DIRECTION('',(0.,1.,0.));#6=VECTOR('',#4,2.);#7=VECTOR('',#5,1.);\n\
        #8=LINE('',#1,#6);#9=LINE('',#2,#7);\n\
        #10=TRIMMED_CURVE('',#8,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(5.)),.T.,.PARAMETER.);\n\
        #11=TRIMMED_CURVE('',#9,(#3),(#2),.F.,.CARTESIAN.);\n\
        #12=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#10);\n\
        #13=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.F.,#11);\n\
        #14=COMPOSITE_CURVE('',(#12,#13),.F.);\nENDSEC;\nEND-ISO-10303-21;\n";
    let exchange = parse(text).unwrap();
    let geometry = Geometry::new(Graph::new(&exchange), Units::default(), Work::new(MAX_WORK));
    let curve = geometry.curve(14).unwrap();
    let range = curve.domain().bounded().unwrap();

    let ends = [curve.point(range.start()), curve.point(range.end())];

    assert!(ends[0].distance(Point3::ZERO) < 1e-9, "{}", ends[0]);
    assert!(
        ends[1].distance(Point3::new(10.0, 5.0, 0.0)) < 1e-9,
        "{}",
        ends[1]
    );

    let corner = curve.point(range.start() + 10.0);

    assert!(
        corner.distance(Point3::new(10.0, 0.0, 0.0)) < 1e-9,
        "{corner}"
    );
}

#[test]
fn composite_curves_nested_many_times_are_built_once_each_within_the_budget() {
    use crate::{
        part21::parse,
        read::{
            geometry::{Geometry, MAX_WORK, Work},
            graph::Graph,
            units::Units,
        },
    };

    const LEVELS: u64 = 6;
    const SEGMENTS: usize = 20;

    let mut data = vec![
        "#1=CARTESIAN_POINT('',(0.,0.,0.));#2=DIRECTION('',(1.,0.,0.));".to_owned(),
        "#3=VECTOR('',#2,1.);#4=LINE('',#1,#3);".to_owned(),
        "#5=TRIMMED_CURVE('',#4,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(5.)),.T.,.PARAMETER.);"
            .to_owned(),
    ];

    for level in 1..=LEVELS {
        let next = if level == LEVELS { 5 } else { 100 + level + 1 };
        let segments = vec![format!("#{}", 200 + level); SEGMENTS].join(",");

        data.push(format!(
            "#{}=COMPOSITE_CURVE_SEGMENT(.CONTINUOUS.,.T.,#{next});",
            200 + level
        ));
        data.push(format!(
            "#{}=COMPOSITE_CURVE('',({segments}),.F.);",
            100 + level
        ));
    }

    let text = format!(
        "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n{}\nENDSEC;\nEND-ISO-10303-21;\n",
        data.join("\n")
    );
    let exchange = parse(&text).unwrap();
    let geometry =
        |budget: usize| Geometry::new(Graph::new(&exchange), Units::default(), Work::new(budget));

    let curve = geometry(MAX_WORK).curve(101).unwrap();
    let starved = geometry(10).curve(101).unwrap_err();

    assert!(curve.domain().bounded().is_some());
    assert!(
        starved.fault.to_string().contains("too intricate"),
        "{starved}"
    );
}

#[test]
fn a_hyperbola_with_a_vanishing_semi_axis_leaves_its_curve_unread_instead_of_crashing() {
    use crate::{
        part21::parse,
        read::{
            geometry::{Geometry, MAX_WORK, Work},
            graph::Graph,
            units::Units,
        },
    };

    let text = "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n\
        #1=CARTESIAN_POINT('',(0.,0.,0.));#2=DIRECTION('',(0.,0.,1.));\n\
        #3=DIRECTION('',(1.,0.,0.));#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);\n\
        #5=HYPERBOLA('',#4,1.E-306,2.);#6=HYPERBOLA('',#4,2.,1.E-306);\n\
        #7=HYPERBOLA('',#4,2.,3.);\nENDSEC;\nEND-ISO-10303-21;\n";
    let exchange = parse(text).unwrap();
    let geometry = Geometry::new(Graph::new(&exchange), Units::default(), Work::new(MAX_WORK));

    let real = geometry.curve(5).unwrap_err();
    let imaginary = geometry.curve(6).unwrap_err();

    assert!(real.to_string().contains("resolution"), "{real}");
    assert!(imaginary.to_string().contains("resolution"), "{imaginary}");
    assert!(geometry.curve(7).is_ok());
}

fn spindle(major: f64, minor: f64, outer: bool) -> String {
    let pole = -(minor * minor - major * major).sqrt();
    let select = if outer { ".T." } else { ".F." };
    format!(
        "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n\
        #1=CARTESIAN_POINT('',(0.,0.,0.));#2=DIRECTION('',(0.,0.,1.));\n\
        #3=DIRECTION('',(1.,0.,0.));#4=AXIS2_PLACEMENT_3D('',#1,#2,#3);\n\
        #5=DEGENERATE_TOROIDAL_SURFACE('',#4,{major:?},{minor:?},{select});\n\
        #6=CARTESIAN_POINT('',(0.,0.,{pole:?}));#7=VERTEX_POINT('',#6);\n\
        #8=VERTEX_LOOP('',#7);#9=FACE_BOUND('',#8,.T.);\n\
        #10=ADVANCED_FACE('',(#9),#5,.T.);#11=CLOSED_SHELL('',(#10));\n\
        #12=MANIFOLD_SOLID_BREP('spindle',#11);\nENDSEC;\nEND-ISO-10303-21;\n"
    )
}

#[test]
fn spindle_tori_are_read_as_the_apple_or_the_lemon() {
    use std::f64::consts::PI;

    let (major, minor) = (2.0_f64, 5.0_f64);

    let beyond = minor * minor - major * major;
    let segment = minor * minor * (major / minor).acos() - major * beyond.sqrt();

    let reach = 2.0 * beyond.powf(1.5) / (3.0 * segment);
    let apple = sample(&spindle(major, minor, true));

    assert_eq!(apple.solids.len(), 1);

    assert_volume(
        &apple.solids[0].solid,
        2.0 * PI * (PI * minor * minor * major - segment * (major - reach)),
    );

    let lemon = sample(&spindle(major, minor, false));

    assert_volume(&lemon.solids[0].solid, 2.0 * PI * segment * (reach - major));

    for (name, model) in [("apple", &apple), ("lemon", &lemon)] {
        let solid = &model.solids[0].solid;
        let read = round_trip(name, solid);

        assert_eq!(read.faces().count(), solid.faces().count(), "{name}");
        assert_eq!(read.edges().count(), solid.edges().count(), "{name}");
    }
}

#[test]
fn a_torus_whose_tube_passes_its_axis_is_written_as_the_apple_and_read_back() {
    let rimmed = fixtures::spindle_rimmed();
    let text = write_step(
        &[StepBody {
            name: "Rimmed",
            solid: &rimmed,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "Rimmed",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();

    let read = round_trip("rimmed", &rimmed);

    let degenerate = text.matches("DEGENERATE_TOROIDAL_SURFACE(").count();

    assert!(degenerate >= 1, "{text}");
    assert_eq!(text.matches("TOROIDAL_SURFACE(").count(), degenerate);
    assert_eq!(text.matches(",2.0,3.0,.T.)").count(), degenerate, "{text}");

    assert_same_shape("rimmed", &rimmed, &read);
}

#[test]
fn horn_tori_are_read_as_the_whole_tube_turned_about_the_point_it_touches() {
    use std::f64::consts::PI;

    let radius = 3.0;

    let horn = sample(&spindle(radius, radius, true));
    let solid = &horn.solids[0].solid;
    let read = round_trip("horn", solid);
    let inside = read_step(&spindle(radius, radius, false));

    assert_volume(solid, 2.0 * PI * PI * radius.powi(3));

    assert_eq!(solid.faces().count(), 1);
    assert_eq!(solid.vertices().count(), 1);

    assert_same_shape("horn", solid, &read);

    assert!(
        matches!(&inside, Err(error) if error.to_string().contains("holds no volume")),
        "{inside:?}"
    );
}

fn offset_of(
    solid: &caditor_kernel::Solid,
    surface: &str,
    distance: f64,
    radii: (&str, &str),
) -> String {
    let text = write_step(
        &[StepBody {
            name: "Offset",
            solid,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "Offset",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap()
    .replacen(
        &format!("{surface}('',"),
        &format!("OFFSET_SURFACE('',#9100,{distance:?},.F.);\n#9100={surface}('',"),
        1,
    );
    text.lines()
        .map(|line| match line.strip_prefix("#9100=") {
            Some(basis) => {
                assert!(basis.ends_with(&format!(",{});", radii.0)), "{basis}");
                line.replace(&format!(",{});", radii.0), &format!(",{});", radii.1))
            }

            None => line.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn faces_on_offsets_of_elementary_surfaces_are_imported_in_place() {
    let turned = fixtures::turned();
    let plate = fixtures::plate_with_hole();

    let torus = sample(&offset_of(
        &turned,
        "TOROIDAL_SURFACE",
        2.0,
        ("12.0,5.0", "12.0,3.0"),
    ));
    let cylinder = sample(&offset_of(
        &plate,
        "CYLINDRICAL_SURFACE",
        -2.0,
        ("5.0", "7.0"),
    ));

    assert_same_shape("torus", &turned, &torus.solids[0].solid);
    assert_same_shape("cylinder", &plate, &cylinder.solids[0].solid);
}

fn entity_using(text: &str, kind: &str, reference: &str) -> String {
    text.lines()
        .find(|line| line.contains(&format!("={kind}(")) && line.contains(&format!("{reference},")))
        .and_then(|line| line.split_once('='))
        .map(|(id, _)| id.to_owned())
        .unwrap()
}

fn offset_entity(text: &str) -> String {
    text.lines()
        .find_map(|line| line.split_once("=OFFSET_SURFACE"))
        .map(|(id, _)| id.to_owned())
        .unwrap()
}

#[test]
fn a_face_on_an_offset_that_leaves_no_surface_is_lost_and_its_hole_closed_with_a_note() {
    let plate = fixtures::plate_with_hole();
    let collapsed = offset_of(&plate, "CYLINDRICAL_SURFACE", -6.0, ("5.0", "5.0"));
    let offset = offset_entity(&collapsed);

    let face = entity_using(&collapsed, "ADVANCED_FACE", &offset);

    let model = sample(&collapsed);

    assert_eq!(model.solids.len(), 1);
    assert_eq!(
        model.notes,
        vec![format!(
            "“Offset” was imported without its face {face}, because its entity {offset} is \
             offset by more than the radius of its cylinder, which leaves no surface; the hole \
             it left was closed with flat facets, so its curved faces are approximated by flat \
             ones."
        )]
    );

    assert_volume(&model.solids[0].solid, 40.0 * 30.0 * 10.0);
}

#[test]
fn a_hollow_with_a_face_that_cannot_be_read_is_left_out_and_the_rest_kept_exact() {
    let ring = fixtures::hollow_ring();
    let collapsed = offset_of(&ring, "TOROIDAL_SURFACE", -6.0, ("20.0,4.0", "20.0,4.0"));
    let offset = offset_entity(&collapsed);

    let face = entity_using(&collapsed, "ADVANCED_FACE", &offset);

    let model = sample(&collapsed);

    assert_eq!(model.solids.len(), 1);
    assert_eq!(
        model.notes,
        vec![format!(
            "“Offset” was imported without 1 hollow of it, holding its face {face} that could \
             not be read, because its entity {offset} is offset by more than the radius of its \
             torus's tube, which leaves no surface."
        )]
    );
    assert_eq!(model.solids[0].solid.shells().count(), 1);

    assert_volume(
        &model.solids[0].solid,
        std::f64::consts::PI * (30.0f64.powi(2) - 10.0f64.powi(2)) * 20.0,
    );
}

fn defined_as(text: &str, kind: &str, nth: usize) -> String {
    text.lines()
        .filter_map(|line| line.split_once(&format!("={kind}(")))
        .nth(nth)
        .map(|(id, _)| id.to_owned())
        .unwrap()
}

fn unreadable_curve(text: &str, curve: &str) -> String {
    retyped(text, curve, "CLOTHOID")
}

fn unreadable_surface(text: &str, surface: &str) -> String {
    retyped(text, surface, "DUPIN_CYCLIDE_SURFACE")
}

fn retyped(text: &str, entity: &str, kind: &str) -> String {
    let line = text
        .lines()
        .find(|line| line.starts_with(&format!("{entity}=")))
        .unwrap();
    let written = &line[entity.len() + 1..line.find('(').unwrap()];

    text.replacen(line, &line.replacen(written, kind, 1), 1)
}

#[test]
fn an_edge_whose_curve_cannot_be_read_is_rebuilt_where_its_faces_meet_and_imports_exact() {
    let plate = fixtures::plate_with_hole();
    let text = written("Plate", &plate);
    let circle = defined_as(&text, "CIRCLE", 1);

    let edge = entity_using(&text, "EDGE_CURVE", &circle);

    let model = sample(&unreadable_curve(&text, &circle));

    assert_eq!(
        model.notes,
        vec![format!(
            "In “Plate”, the curve of edge {edge} could not be read, because its entity {circle} \
             is a clothoid edge, which caditor cannot import yet; it was rebuilt where the edge's \
             two faces meet."
        )]
    );

    assert_same_shape("Plate", &plate, &model.solids[0].solid);
}

#[test]
fn half_circles_whose_curves_cannot_be_read_are_rebuilt_the_way_round_their_faces_run() {
    let prism = half_round_prism();
    let text = written("Half round", &prism);
    let (bottom, top) = (
        defined_as(&text, "CIRCLE", 0),
        defined_as(&text, "CIRCLE", 1),
    );

    let edges = [&bottom, &top].map(|circle| entity_using(&text, "EDGE_CURVE", circle));

    let model = sample(&unreadable_curve(&unreadable_curve(&text, &bottom), &top));

    assert_eq!(
        model.notes,
        vec![format!(
            "In “Half round”, the curves of 2 edges, {} and {}, could not be read, the first \
             because its entity {bottom} is a clothoid edge, which caditor cannot import yet; \
             they were rebuilt where each edge's two faces meet.",
            edges[0], edges[1]
        )]
    );

    assert_same_shape("Half round", &prism, &model.solids[0].solid);
}

#[test]
fn arcs_past_a_half_turn_whose_curves_cannot_be_read_are_rebuilt_the_long_way_round() {
    use caditor_geometry::{Plane, Point2};
    use caditor_kernel::ProfileCurve;

    let corner = 5.0 * std::f64::consts::FRAC_1_SQRT_2;
    let (start, end) = (Point2::new(corner, -corner), Point2::new(-corner, -corner));

    let prism = fixtures::swept(
        Plane::XY,
        &[
            ProfileCurve::arc(1, Point2::ZERO, start, end),
            ProfileCurve::line(2, end, start),
        ],
        10.0,
    );
    let text = written("Keyhole", &prism);
    let (bottom, top) = (
        defined_as(&text, "CIRCLE", 0),
        defined_as(&text, "CIRCLE", 1),
    );

    let model = sample(&unreadable_curve(&unreadable_curve(&text, &bottom), &top));

    assert_eq!(model.notes.len(), 1, "{:?}", model.notes);
    assert!(
        model.notes[0].ends_with("they were rebuilt where each edge's two faces meet."),
        "{:?}",
        model.notes
    );

    assert_same_shape("Keyhole", &prism, &model.solids[0].solid);
    assert_volume(
        &model.solids[0].solid,
        (0.75 * std::f64::consts::PI * 25.0 + 12.5) * 10.0,
    );
}

#[test]
fn faces_along_an_edge_whose_curve_cannot_be_read_nor_rebuilt_are_lost_and_the_hole_closed() {
    let plate = fixtures::plate_with_hole();
    let text = written("Plate", &plate);
    let circle = defined_as(&text, "CIRCLE", 0);

    let circle_edge = entity_using(&text, "EDGE_CURVE", &circle);
    let corner = arguments(&text, &circle_edge)[1];
    let seam = text
        .lines()
        .find(|line| {
            line.contains(&format!("=EDGE_CURVE('',{corner},"))
                && !line.contains(&format!("{corner},{corner},"))
        })
        .and_then(|line| line.split_once('='))
        .map(|(id, _)| id.to_owned())
        .unwrap();
    let line = arguments(&text, &seam)[3];
    let cylinder = defined_as(&text, "CYLINDRICAL_SURFACE", 0);

    let face = entity_using(&text, "ADVANCED_FACE", &cylinder);

    let model = sample(&unreadable_curve(&text, line));

    assert_eq!(model.solids.len(), 1);
    assert_eq!(
        model.notes,
        vec![format!(
            "“Plate” was imported without its face {face}, because the curve of its edge {seam} \
             could not be read (its entity {line} is a clothoid edge, which caditor cannot \
             import yet) nor rebuilt where the edge's faces meet; the hole it left was closed \
             with flat facets, so its curved faces are approximated by flat ones."
        )]
    );

    assert_volume(&model.solids[0].solid, 40.0 * 30.0 * 10.0);
}

#[test]
fn a_face_with_a_hole_whose_surface_cannot_be_read_is_closed_over_flat_around_its_hole() {
    let plate = fixtures::plate_with_hole();
    let text = written("Plate", &plate);
    let (plane, face) = (0..)
        .map(|nth| defined_as(&text, "PLANE", nth))
        .map(|plane| {
            let face = entity_using(&text, "ADVANCED_FACE", &plane);
            (plane, face)
        })
        .find(|(_, face)| arguments(&text, face).len() == 5)
        .unwrap();

    let model = sample(&unreadable_surface(&text, &plane));

    assert_eq!(model.solids.len(), 1);
    assert_eq!(
        model.notes,
        vec![format!(
            "“Plate” was imported without its face {face}, because its entity {plane} is a \
             dupin cyclide surface, which caditor cannot import yet; the hole it left was closed \
             with flat facets around the face's own hole, so its curved faces are approximated \
             by flat ones."
        )]
    );

    let solid = &model.solids[0].solid;
    let volume = fixtures::volume(solid);
    let drilled = 40.0 * 30.0 * 10.0 - std::f64::consts::PI * 25.0 * 10.0;

    assert!(
        (volume - drilled).abs() < 0.01 * drilled,
        "{volume} vs {drilled}"
    );
    assert_eq!(
        solid.find_crossing().unwrap(),
        caditor_kernel::CrossingCheck::Clear
    );
}

fn drilled_wall(degrees: f64) -> caditor_kernel::Solid {
    use caditor_geometry::{Plane, Point2, Point3, Vector2, Vector3};
    use caditor_kernel::{
        AngularExtent, Axis2, BooleanOperation, Profile, ProfileCurve, Selection, boolean, revolve,
    };

    let wall = Profile::new(&[
        ProfileCurve::line(1, Point2::new(10.0, 0.0), Point2::new(12.0, 0.0)),
        ProfileCurve::line(2, Point2::new(12.0, 0.0), Point2::new(12.0, 10.0)),
        ProfileCurve::line(3, Point2::new(12.0, 10.0), Point2::new(10.0, 10.0)),
        ProfileCurve::line(4, Point2::new(10.0, 10.0), Point2::new(10.0, 0.0)),
    ])
    .unwrap();
    let ring = revolve(
        &Plane::XZ,
        &wall.select(&Selection::EvenDepth).unwrap(),
        Axis2::new(Point2::ZERO, Vector2::Y).unwrap(),
        AngularExtent::symmetric(degrees.to_radians()).unwrap(),
        1,
    )
    .unwrap();
    let drill = fixtures::swept(
        Plane::from_frame(Point3::new(5.0, 0.0, 5.0), Vector3::X, Vector3::Y).unwrap(),
        &[ProfileCurve::circle(1, Point2::ZERO, 2.0)],
        15.0,
    );
    boolean(&ring, &drill, BooleanOperation::Difference).unwrap()
}

fn without_outside(text: &str) -> String {
    let outside = (0..)
        .map(|nth| defined_as(text, "CYLINDRICAL_SURFACE", nth))
        .find(|cylinder| {
            let radius: f64 = arguments(text, cylinder).last().unwrap().parse().unwrap();
            (radius - 12.0).abs() < 1e-9
        })
        .unwrap();

    unreadable_surface(text, &outside)
}

#[test]
fn a_curved_face_with_a_hole_whose_surface_cannot_be_read_is_closed_over_along_its_loops() {
    let drilled = drilled_wall(90.0);

    let model = sample(&without_outside(&written("Wall", &drilled)));

    assert_eq!(model.solids.len(), 1);
    assert!(
        model.notes[0].contains("closed with flat facets around the face's own hole"),
        "{:?}",
        model.notes
    );

    let volume = fixtures::volume(&model.solids[0].solid);
    let exact = fixtures::volume(&drilled);

    assert!((volume - exact).abs() < 0.1 * exact, "{volume} vs {exact}");
}

#[test]
fn a_face_with_a_hole_that_overlaps_itself_seen_flat_keeps_the_refusal() {
    let drilled = drilled_wall(300.0);

    assert!(matches!(
        read_step(&without_outside(&written("Ring", &drilled))),
        Err(ReadError::NotRebuilt { .. })
    ));
}

fn half_round_prism() -> caditor_kernel::Solid {
    use caditor_geometry::{Plane, Point2};
    use caditor_kernel::ProfileCurve;

    fixtures::swept(
        Plane::XY,
        &[
            ProfileCurve::line(1, Point2::new(-5.0, 0.0), Point2::new(5.0, 0.0)),
            ProfileCurve::arc(
                2,
                Point2::ZERO,
                Point2::new(5.0, 0.0),
                Point2::new(-5.0, 0.0),
            ),
        ],
        10.0,
    )
}

#[test]
fn a_face_on_an_offset_of_an_extruded_spline_arc_is_fitted_within_the_resolution() {
    let prism = half_round_prism();
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let arc = format!(
        "#9101=CARTESIAN_POINT('',(3.,0.,0.));\n#9102=CARTESIAN_POINT('',(3.,3.,0.));\n\
         #9103=CARTESIAN_POINT('',(0.,3.,0.));\n#9104=CARTESIAN_POINT('',(-3.,3.,0.));\n\
         #9105=CARTESIAN_POINT('',(-3.,0.,0.));\n\
         #9110=(BOUNDED_CURVE() B_SPLINE_CURVE(2,(#9101,#9102,#9103,#9104,#9105),\
         .CIRCULAR_ARC.,.F.,.F.) B_SPLINE_CURVE_WITH_KNOTS((3,2,3),(0.,0.5,1.),.UNSPECIFIED.) \
         CURVE() GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE((1.,{half:?},1.,\
         {half:?},1.)) REPRESENTATION_ITEM(''));\n\
         #9111=DIRECTION('',(0.,0.,1.));\n#9112=VECTOR('',#9111,1.);\n\
         #9100=SURFACE_OF_LINEAR_EXTRUSION('',#9110,#9112);\nENDSEC;\nEND-ISO-10303-21;"
    );
    let text = written("Half round", &prism);
    let cylinder = text
        .lines()
        .find(|line| line.contains("=CYLINDRICAL_SURFACE("))
        .unwrap();
    let id = cylinder.split_once('=').unwrap().0;

    let offset = text
        .replace(cylinder, &format!("{id}=OFFSET_SURFACE('',#9100,2.,.F.);"))
        .replace("ENDSEC;\nEND-ISO-10303-21;", &arc);

    let model = sample(&offset);

    assert!(model.notes.is_empty(), "{:?}", model.notes);
    assert!(matches!(
        model.solids[0]
            .solid
            .faces()
            .find_map(|(_, face)| match face.surface() {
                caditor_kernel::Surface::Extrusion(extrusion) => Some(extrusion.profile().clone()),
                _ => None,
            }),
        Some(caditor_kernel::Curve::BSpline(_))
    ));

    let read = &model.solids[0].solid;
    let surfaces: Vec<&caditor_kernel::Surface> =
        prism.faces().map(|(_, face)| face.surface()).collect();
    let mesh = read
        .tessellate(&caditor_kernel::SamplingTolerance::new(0.05, 0.3).unwrap())
        .unwrap();

    for point in mesh.positions() {
        let gap = surfaces
            .iter()
            .map(|surface| surface.distance(*point))
            .fold(f64::INFINITY, f64::min);

        assert!(
            gap <= caditor_kernel::LINEAR_RESOLUTION,
            "{point} is {gap} mm off"
        );
    }

    assert_eq!(read.faces().count(), prism.faces().count());
    assert_eq!(read.edges().count(), prism.edges().count());

    assert_volume(read, std::f64::consts::PI * 25.0 / 2.0 * 10.0);
}

fn on_curled_offset(
    prism: &caditor_kernel::Solid,
    profile: &[(f64, f64, f64)],
    knots: &str,
) -> String {
    let text = written("Half round", prism);
    let cylinder = text
        .lines()
        .find(|line| line.contains("=CYLINDRICAL_SURFACE("))
        .unwrap();
    let id = cylinder.split_once('=').unwrap().0;
    let mut basis = String::new();

    for (index, (x, y, _)) in profile.iter().enumerate() {
        basis.push_str(&format!(
            "#{}=CARTESIAN_POINT('',({x:?},{y:?},0.));\n",
            9101 + index
        ));
    }

    let points: Vec<String> = (0..profile.len())
        .map(|index| format!("#{}", 9101 + index))
        .collect();
    let weights: Vec<String> = profile
        .iter()
        .map(|(_, _, weight)| format!("{weight:?}"))
        .collect();

    basis.push_str(&format!(
        "#9150=(BOUNDED_CURVE() B_SPLINE_CURVE(2,({}),.UNSPECIFIED.,.F.,.F.) \
         B_SPLINE_CURVE_WITH_KNOTS({knots},.UNSPECIFIED.) CURVE() GEOMETRIC_REPRESENTATION_ITEM() \
         RATIONAL_B_SPLINE_CURVE(({})) REPRESENTATION_ITEM(''));\n\
         #9151=DIRECTION('',(0.,0.,1.));\n#9152=VECTOR('',#9151,1.);\n\
         #9100=SURFACE_OF_LINEAR_EXTRUSION('',#9150,#9152);\nENDSEC;\nEND-ISO-10303-21;",
        points.join(","),
        weights.join(",")
    ));
    text.replace(cylinder, &format!("{id}=OFFSET_SURFACE('',#9100,2.,.F.);"))
        .replace("ENDSEC;\nEND-ISO-10303-21;", &basis)
}

fn arc_of_three() -> Vec<(f64, f64, f64)> {
    let half = std::f64::consts::FRAC_1_SQRT_2;

    vec![
        (3.0, 0.0, 1.0),
        (3.0, 3.0, half),
        (0.0, 3.0, 1.0),
        (-3.0, 3.0, half),
        (-3.0, 0.0, 1.0),
    ]
}

fn curl_of_one(top: f64) -> [(f64, f64, f64); 4] {
    let half = std::f64::consts::FRAC_1_SQRT_2;

    [
        (-3.0, top - 1.0, half),
        (-4.0, top - 1.0, 1.0),
        (-5.0, top - 1.0, half),
        (-5.0, top, 1.0),
    ]
}

#[test]
fn a_face_on_an_offset_folding_only_outside_its_region_is_fitted_over_that_region() {
    let prism = half_round_prism();
    let mut profile = arc_of_three();

    profile.extend([(-3.0, -1.5, 1.0), (-3.0, -3.0, 1.0)]);
    profile.extend(curl_of_one(-3.0));

    let text = on_curled_offset(&prism, &profile, "(3,2,2,2,2,3),(0.,0.2,0.4,0.6,0.8,1.)");
    let model = sample(&text);

    assert!(model.notes.is_empty(), "{:?}", model.notes);
    assert_eq!(model.solids.len(), 1);

    let read = &model.solids[0].solid;
    let profile_domain = read.faces().find_map(|(_, face)| match face.surface() {
        caditor_kernel::Surface::Extrusion(extrusion) => extrusion.profile().domain().bounded(),
        _ => None,
    });
    let surfaces: Vec<&caditor_kernel::Surface> =
        prism.faces().map(|(_, face)| face.surface()).collect();
    let mesh = read
        .tessellate(&caditor_kernel::SamplingTolerance::new(0.05, 0.3).unwrap())
        .unwrap();

    assert!(
        profile_domain.is_some_and(|domain| domain.start() == 0.0 && domain.end() < 0.6),
        "{profile_domain:?}"
    );
    assert_eq!(read.faces().count(), prism.faces().count());
    assert_eq!(read.edges().count(), prism.edges().count());

    for point in mesh.positions() {
        let gap = surfaces
            .iter()
            .map(|surface| surface.distance(*point))
            .fold(f64::INFINITY, f64::min);

        assert!(
            gap <= caditor_kernel::LINEAR_RESOLUTION,
            "{point} is {gap} mm off"
        );
    }

    assert_volume(read, std::f64::consts::PI * 25.0 / 2.0 * 10.0);
}

#[test]
fn a_face_on_an_offset_folding_where_its_region_reaches_is_still_refused() {
    let prism = half_round_prism();
    let mut profile = arc_of_three();

    profile.extend(curl_of_one(0.0));

    let text = on_curled_offset(&prism, &profile, "(3,2,2,2,3),(0.,0.25,0.5,0.75,1.)");
    let offset = offset_entity(&text);

    let face = entity_using(&text, "ADVANCED_FACE", &offset);

    let model = sample(&text);

    assert_eq!(
        model.notes,
        vec![format!(
            "“Half round” was imported without its face {face}, because its entity {offset} is \
             offset farther than its surface of extrusion curves, so the offset folds over \
             itself; the hole it left was closed with flat facets, so its curved faces are \
             approximated by flat ones."
        )]
    );
}

fn replica_operator(id: u64, origin: [f64; 3], mirrored: bool) -> String {
    let second = if mirrored {
        format!("#{}", id + 2)
    } else {
        "$".to_owned()
    };
    format!(
        "#{}=CARTESIAN_POINT('',({:?},{:?},{:?}));\n#{}=DIRECTION('',(0.,-1.,0.));\n\
         #{id}=CARTESIAN_TRANSFORMATION_OPERATOR_3D('','',$,{second},#{},1.,$);\n",
        id + 1,
        origin[0],
        origin[1],
        origin[2],
        id + 2,
        id + 1,
    )
}

fn line_of<'t>(text: &'t str, kind: &str) -> (&'t str, &'t str) {
    let line = text
        .lines()
        .find(|line| line.contains(&format!("={kind}(")))
        .unwrap();
    (line, line.split_once('=').unwrap().0)
}

fn coordinates(text: &str, id: &str) -> Vec<f64> {
    arguments(text, id)[1..]
        .iter()
        .map(|value| value.parse().unwrap())
        .collect()
}

fn top_of(text: &str) -> (String, String) {
    let top = text
        .lines()
        .filter_map(|line| line.split_once("=PLANE('',"))
        .find(|(_, placement)| {
            let at = arguments(text, placement.trim_end_matches(");"));
            coordinates(text, at[1])[2] == 10.0 && coordinates(text, at[2])[2].abs() == 1.0
        })
        .map(|(id, _)| id.to_owned())
        .unwrap();
    let face = entity_using(text, "ADVANCED_FACE", &top);
    (top, face)
}

#[test]
fn replicas_of_points_curves_and_surfaces_are_their_parents_transformed() {
    let plate = fixtures::plate_with_hole();
    let text = written("Plate", &plate);
    let (cylinder, cylinder_id) = line_of(&text, "CYLINDRICAL_SURFACE");
    let (line, line_id) = line_of(&text, "LINE");
    let (vertex, vertex_id) = line_of(&text, "VERTEX_POINT");

    let corner = coordinates(&text, arguments(&text, vertex_id)[1]);
    let axis = arguments(&text, cylinder_id)[1];
    let [_, centre, along, reference] = arguments(&text, axis)[..] else {
        panic!("{axis}");
    };
    let centre = coordinates(&text, centre);
    let (top, top_face) = top_of(&text);
    let face_line = text
        .lines()
        .find(|line| line.starts_with(&format!("{top_face}=")))
        .unwrap();
    let flipped_face = match face_line.strip_suffix(&format!(",{top},.T.);")) {
        Some(start) => format!("{start},#9500,.F.);"),
        None => face_line.replace(&format!(",{top},.F.);"), ",#9500,.T.);"),
    };
    let mut extra = format!(
        "#9200=CYLINDRICAL_SURFACE('',#9202,5.0);\n\
         #9201=CARTESIAN_POINT('',({:?},{:?},{:?}));\n\
         #9202=AXIS2_PLACEMENT_3D('',#9201,{along},{reference});\n\
         {}\n",
        centre[0] - 3.0,
        centre[1],
        centre[2],
        line.replacen(line_id, "#9300", 1),
    );

    extra.push_str(&replica_operator(9210, [3.0, 0.0, 0.0], false));
    extra.push_str(&replica_operator(9310, [0.0, 0.0, 0.0], false));
    extra.push_str(&replica_operator(9410, [1.0, -2.0, 0.5], false));
    extra.push_str(&replica_operator(9510, [0.0, 0.0, 0.0], true));
    extra.push_str(&format!(
        "#9400=CARTESIAN_POINT('',({:?},{:?},{:?}));\n\
         #9401=POINT_REPLICA('',#9400,#9410);\n\
         #9500=SURFACE_REPLICA('',{top},#9510);\n\
         ENDSEC;\nEND-ISO-10303-21;",
        corner[0] - 1.0,
        corner[1] + 2.0,
        corner[2] - 0.5,
    ));

    let replicated = text
        .replace(
            cylinder,
            &format!("{cylinder_id}=SURFACE_REPLICA('',#9200,#9210);"),
        )
        .replace(line, &format!("{line_id}=CURVE_REPLICA('',#9300,#9310);"))
        .replace(vertex, &format!("{vertex_id}=VERTEX_POINT('',#9401);"))
        .replace(face_line, &flipped_face)
        .replace("ENDSEC;\nEND-ISO-10303-21;", &extra);

    let model = sample(&replicated);

    assert!(replicated.contains(",#9500,."), "{flipped_face}");
    assert!(model.notes.is_empty(), "{:?}", model.notes);

    assert_same_shape("replicas", &plate, &model.solids[0].solid);
}

pub(super) fn with_precision(
    text: &str,
    representation: &str,
    brep: u64,
    precision: &str,
) -> String {
    text.replace(
        "ENDSEC;\nEND-ISO-10303-21;",
        &format!(
            "#9020={representation}('',(#{brep}),#9021);\n\
             #9021=(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#9022)) \
             GLOBAL_UNIT_ASSIGNED_CONTEXT((#9023)) REPRESENTATION_CONTEXT('',''));\n\
             #9022=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({precision}),#9023,\
             'distance_accuracy_value','');\n\
             #9023=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
             ENDSEC;\nEND-ISO-10303-21;"
        ),
    )
}

#[test]
fn a_tube_that_touches_its_axis_within_the_precision_of_the_file_makes_a_horn_torus() {
    let nearly = spindle(3.0, 3.0 + 1e-7, true);
    let coarse = with_precision(&nearly, "ADVANCED_BREP_SHAPE_REPRESENTATION", 12, "1.E-3");

    let spindle = sample(&nearly);
    let horn = sample(&coarse);

    assert_eq!(spindle.solids[0].solid.vertices().count(), 2);
    assert_eq!(horn.solids[0].solid.vertices().count(), 1);
}

#[test]
fn only_repairs_beyond_the_precision_of_the_file_are_reported() {
    let solid = fixtures::plate_with_hole();
    let text = write_step(
        &[StepBody {
            name: "Plate",
            solid: &solid,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "Plate",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();
    let corner = text
        .lines()
        .find_map(|line| line.strip_suffix("=CARTESIAN_POINT('',(0.0,0.0,0.0));"))
        .unwrap();
    let vertex = format!("VERTEX_POINT('',{corner})");

    let lifted = text
        .replacen(&vertex, "VERTEX_POINT('',#90000)", 1)
        .replacen(
            "ENDSEC;\nEND-ISO",
            "#90000=CARTESIAN_POINT('',(0.0,0.0,0.0003));\nENDSEC;\nEND-ISO",
            1,
        );
    let coarse = lifted.replacen("LENGTH_MEASURE(1.E-6)", "LENGTH_MEASURE(1.E-3)", 1);

    let fine = sample(&lifted);
    let coarse = sample(&coarse);

    assert!(text.contains(&vertex));
    assert_eq!(
        fine.notes,
        ["1 edge or corner that did not quite meet its faces was moved onto its faces."]
    );
    assert!(coarse.notes.is_empty(), "{:?}", coarse.notes);

    assert_volume(&coarse.solids[0].solid, fixtures::volume(&solid));
}

#[test]
fn faces_that_meet_only_as_closely_as_the_file_declares_import_as_facets() {
    let bent = faceted_cube("FACETED_BREP('cube',#40)", false)
        .replace("(10.0,10.0,10.0)", "(10.0,10.0,10.0005)");
    let declared = with_precision(&bent, "FACETED_BREP_SHAPE_REPRESENTATION", 41, "1.E-3");

    let plain = read_step(&bent).unwrap_err().to_string();
    let model = read_step(&declared).unwrap();
    let tolerance = caditor_kernel::SamplingTolerance::new(0.01, 0.3).unwrap();

    let volume = fixtures::mesh_volume(&model.solids[0].solid.tessellate(&tolerance).unwrap());

    assert!(bent.contains("(10.0,10.0,10.0005)"));
    assert!(plain.contains("meet only within"), "{plain}");
    assert!(!plain.contains("precision"), "{plain}");
    assert_eq!(model.solids.len(), 1);
    assert!(
        model
            .notes
            .iter()
            .any(|note| note.contains("“cube” was imported as flat facets")),
        "{:?}",
        model.notes
    );
    assert!((volume - 1000.0).abs() < 0.01, "{volume}");
}

fn renumbered(text: &str, by: u64) -> String {
    let mut out = String::new();
    let mut rest = text;

    while let Some(at) = rest.find('#') {
        let (before, after) = rest.split_at(at + 1);

        out.push_str(before);

        let digits = after.chars().take_while(char::is_ascii_digit).count();
        let (number, tail) = after.split_at(digits);

        out.push_str(&(number.parse::<u64>().unwrap() + by).to_string());
        rest = tail;
    }

    out.push_str(rest);
    out
}

#[test]
fn a_shell_of_separate_pieces_imports_as_facets_in_one_body_of_several_lumps() {
    let cube = faceted_cube("FACETED_BREP('pair',#40)", false);
    let data = |text: &str, shell: &str| {
        let body = text.split_once("DATA;\n").unwrap().1;
        body.split_once(shell).unwrap().0.to_owned()
    };

    let moved = data(&renumbered(&cube, 100), "#140=")
        .replace("('',(0.0,", "('',(20.0,")
        .replace("('',(10.0,", "('',(30.0,");
    let faces = |first: u64| {
        (first..first + 6)
            .map(|face| format!("#{face}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    let pair = format!(
        "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n{}{moved}#40=CLOSED_SHELL('',({},{}));\n\
         #41=FACETED_BREP('pair',#40);\nENDSEC;\nEND-ISO-10303-21;\n",
        data(&cube, "#40="),
        faces(30),
        faces(130)
    );
    let declared = with_precision(&pair, "FACETED_BREP_SHAPE_REPRESENTATION", 41, "1.E-3");

    let model = read_step(&declared).unwrap();
    let solid = &model.solids[0].solid;

    assert!(
        moved.contains("#101=CARTESIAN_POINT('',(20.0,0.0,0.0));"),
        "{moved}"
    );
    assert_eq!(model.solids.len(), 1);
    assert_eq!(solid.shells().count(), 2);

    assert_volume(solid, 2000.0);

    assert!(
        model
            .notes
            .iter()
            .any(|note| note.contains("“pair” was imported as flat facets")),
        "{:?}",
        model.notes
    );
}

#[test]
fn a_curved_face_off_its_neighbour_is_continued_to_meet_it_with_a_note_beyond_the_precision() {
    let original = include_str!("samples/loft.step");
    let loose = original
        .replace(
            "#54 = CARTESIAN_POINT('',(10.,1.121997376282,0.));",
            "#54 = CARTESIAN_POINT('',(10.,1.121997376282,3.E-03));",
        )
        .replace("LENGTH_MEASURE(1.E-07)", "LENGTH_MEASURE(1.E-02)");
    let strict = loose.replace("LENGTH_MEASURE(1.E-02)", "LENGTH_MEASURE(1.E-07)");

    let within = sample(&loose);
    let beyond = sample(&strict);

    assert_ne!(loose, original);
    assert!(within.notes.is_empty(), "{:?}", within.notes);
    assert!(
        beyond
            .notes
            .iter()
            .any(|note| note.contains("was moved onto its faces")),
        "{:?}",
        beyond.notes
    );

    for model in [&within, &beyond] {
        assert_eq!(model.solids.len(), 1);

        assert_volume(&model.solids[0].solid, 4494.9012);
    }
}

fn bulged_vase() -> caditor_kernel::Solid {
    use caditor_geometry::{Plane, Point2, Vector2};
    use caditor_kernel::{AngularExtent, Axis2, Profile, ProfileCurve, Selection, revolve};

    let curves = vec![
        ProfileCurve::spline(
            1,
            3,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            vec![
                Point2::new(2.0, 0.0),
                Point2::new(6.0, 4.0),
                Point2::new(6.0, 8.0),
                Point2::new(2.0, 12.0),
            ],
        ),
        ProfileCurve::line(2, Point2::new(2.0, 12.0), Point2::new(0.0, 12.0)),
        ProfileCurve::line(3, Point2::new(0.0, 12.0), Point2::new(0.0, 0.0)),
        ProfileCurve::line(4, Point2::new(0.0, 0.0), Point2::new(2.0, 0.0)),
    ];
    let regions = Profile::new(&curves)
        .unwrap()
        .select(&Selection::EvenDepth)
        .unwrap();
    let axis = Axis2::new(Point2::ZERO, Vector2::Y).unwrap();
    revolve(&Plane::XZ, &regions, axis, AngularExtent::full(), 1).unwrap()
}

#[test]
fn a_surface_of_revolution_whose_profile_is_not_in_a_meridian_plane_is_refused() {
    let vase = bulged_vase();
    let text = write_step(
        &[StepBody {
            name: "Vase",
            solid: &vase,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "Vase",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();

    assert!(text.contains("SURFACE_OF_REVOLUTION"));

    assert_same_shape("vase", &vase, &round_trip("Vase", &vase));

    let placement = text
        .lines()
        .find(|line| line.contains("AXIS1_PLACEMENT"))
        .unwrap();
    let direction_id = placement
        .trim_end_matches(");")
        .rsplit('#')
        .next()
        .unwrap()
        .to_owned();
    let direction_line = text
        .lines()
        .find(|line| line.starts_with(&format!("#{direction_id}=DIRECTION")))
        .unwrap();
    let skewed = text.replace(
        direction_line,
        &format!("#{direction_id}=DIRECTION('',(0.0,0.6,0.8));"),
    );

    let refusal = read_step(&skewed).unwrap_err().to_string();

    assert!(refusal.contains("plane through its axis"), "{refusal}");
}

#[test]
fn a_file_without_solids_says_its_schema_and_what_it_holds() {
    let building = "ISO-10303-21;HEADER;FILE_SCHEMA(('IFC4'));ENDSEC;DATA;\
        #1=TESSELLATED_SHELL('a',(),.F.);#2=TESSELLATED_SHELL('b',(),.F.);\
        #3=GEOMETRIC_CURVE_SET('c',());ENDSEC;END-ISO-10303-21;";

    let refused = read_step(building).unwrap_err();

    assert_eq!(
        refused,
        ReadError::NoSolids(Held {
            schema: Some("IFC4".to_owned()),
            surface_bodies: 0,
            tessellated_shapes: 2,
            wireframes: 1,
        })
    );
    assert_eq!(
        refused.to_string(),
        "it holds no solid bodies (its schema is IFC4 and it holds 2 tessellated shapes, 1 \
         wireframe); caditor imports closed solids only"
    );
}

#[test]
fn a_file_whose_only_solid_cannot_be_rebuilt_names_it_the_entity_and_the_reason() {
    let bent = faceted_cube("FACETED_BREP('cube',#40)", false)
        .replace("(10.0,10.0,10.0)", "(10.0,10.0,10.0005)");

    let error = read_step(&bent).unwrap_err();

    let ReadError::NotRebuilt {
        name,
        entity,
        fault,
    } = &error
    else {
        panic!("{error:?}");
    };

    assert_eq!(name, "cube");
    assert!(*entity > 0);
    assert!(fault.to_string().contains("meet only within"), "{fault}");
    assert_eq!(
        error.to_string(),
        format!("“cube” could not be rebuilt, because its entity #{entity} {fault}")
    );
}

#[test]
fn every_misplacement_says_what_was_left_out() {
    use crate::read::Misplacement;

    let notes: Vec<String> = [
        Misplacement::InsideItself,
        Misplacement::Unreadable,
        Misplacement::TooDeep,
        Misplacement::SomeCopiesUnreadable,
        Misplacement::CopyUnplaceable,
    ]
    .into_iter()
    .map(|misplacement| misplacement.note("Arm"))
    .collect();

    assert!(
        notes
            .iter()
            .all(|note| note.contains("“Arm”") && note.ends_with('.'))
    );
    assert_eq!(
        notes
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        5
    );

    let error = ReadError::NotPlaced {
        name: "Arm".to_owned(),
        misplacement: Misplacement::InsideItself,
    };

    assert_eq!(
        error.to_string(),
        "“Arm” was left out, because the assembly places it inside itself"
    );
}

#[test]
fn a_colour_written_on_a_body_reads_back_and_uncoloured_bodies_have_none() {
    let plate = fixtures::plate_with_hole();
    let text = write_step(
        &[
            StepBody {
                name: "Red",
                solid: &plate,
                colour: Some([255, 0, 51]),
                opacity: None,
                layer: None,
                threads: &[],
                faces: &[],
            },
            StepBody {
                name: "Plain",
                solid: &plate,
                colour: None,
                opacity: None,
                layer: None,
                threads: &[],
                faces: &[],
            },
        ],
        "model",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();

    let model = read_step(&text).unwrap();

    let colour = |name: &str| {
        model
            .solids
            .iter()
            .find(|solid| solid.name == name)
            .unwrap()
            .colour
    };

    assert_eq!(colour("Red"), Some([255, 0, 51]));
    assert_eq!(colour("Plain"), None);
}

#[test]
fn a_body_whose_faces_all_share_one_colour_takes_it_and_mixed_faces_the_most_shared() {
    let plate = fixtures::plate_with_hole();
    let text = write_step(
        &[StepBody {
            name: "Plate",
            solid: &plate,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "Plate",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();
    let faces: Vec<&str> = text
        .lines()
        .filter_map(|line| line.split_once("=ADVANCED_FACE("))
        .map(|(id, _)| id)
        .collect();

    let styled = |colours: &[&str]| {
        let mut extra = String::from("#900001=DRAUGHTING_PRE_DEFINED_COLOUR('blue');\n");

        extra.push_str("#900002=FILL_AREA_STYLE_COLOUR('',#900001);\n");
        extra.push_str("#900003=FILL_AREA_STYLE('',(#900002));\n");
        extra.push_str("#900004=SURFACE_STYLE_FILL_AREA(#900003);\n");
        extra.push_str("#900005=SURFACE_SIDE_STYLE('',(#900004));\n");
        extra.push_str("#900006=SURFACE_STYLE_USAGE(.BOTH.,#900005);\n");
        extra.push_str("#900007=PRESENTATION_STYLE_ASSIGNMENT((#900006));\n");
        extra.push_str("#900011=COLOUR_RGB('',0.,1.,0.);\n");
        extra.push_str("#900012=FILL_AREA_STYLE_COLOUR('',#900011);\n");
        extra.push_str("#900013=FILL_AREA_STYLE('',(#900012));\n");
        extra.push_str("#900014=SURFACE_STYLE_FILL_AREA(#900013);\n");
        extra.push_str("#900015=SURFACE_SIDE_STYLE('',(#900014));\n");
        extra.push_str("#900016=SURFACE_STYLE_USAGE(.BOTH.,#900015);\n");
        extra.push_str("#900017=PRESENTATION_STYLE_ASSIGNMENT((#900016));\n");

        for (index, face) in faces.iter().enumerate() {
            let assignment = colours
                .get(index % colours.len())
                .copied()
                .unwrap_or("#900007");

            extra.push_str(&format!(
                "#{}=STYLED_ITEM('',({assignment}),{face});\n",
                910_000 + index
            ));
        }

        let mut styled = text.clone();

        let end = styled.rfind("ENDSEC;").unwrap();

        styled.insert_str(end, &extra);
        read_step(&styled).unwrap().solids.remove(0)
    };

    let one = styled(&["#900007"]);
    let mixed = styled(&["#900007", "#900007", "#900017"]);
    let mostly_green = styled(&["#900017", "#900017", "#900007"]);

    assert_eq!((one.colour, one.faces.len()), (Some([0, 0, 255]), 0));
    assert_eq!(mixed.colour, Some([0, 0, 255]));

    let green: Vec<usize> = (0..faces.len()).filter(|face| face % 3 == 2).collect();
    let found: Vec<usize> = mixed.faces.iter().map(|look| look.face).collect();

    assert_eq!(found, green);
    assert!(
        mixed
            .faces
            .iter()
            .all(|look| (look.colour, look.opacity) == (Some([0, 255, 0]), None))
    );
    assert_eq!(mostly_green.colour, Some([0, 255, 0]));
}

fn styled_faces(
    text: &str,
    solid_style: Option<&str>,
    top_style: &str,
    rest: Option<&str>,
) -> StepSolid {
    let (_, top) = top_of(text);
    let faces: Vec<&str> = text
        .lines()
        .filter_map(|line| line.split_once("=ADVANCED_FACE("))
        .map(|(id, _)| id)
        .collect();
    let mut extra = String::from(
        "#900001=DRAUGHTING_PRE_DEFINED_COLOUR('blue');\n\
         #900002=FILL_AREA_STYLE_COLOUR('',#900001);\n\
         #900003=FILL_AREA_STYLE('',(#900002));\n\
         #900004=SURFACE_STYLE_FILL_AREA(#900003);\n\
         #900005=SURFACE_SIDE_STYLE('',(#900004));\n\
         #900006=SURFACE_STYLE_USAGE(.BOTH.,#900005);\n\
         #900007=PRESENTATION_STYLE_ASSIGNMENT((#900006));\n\
         #900011=COLOUR_RGB('',1.,0.,0.);\n\
         #900012=SURFACE_STYLE_TRANSPARENT(0.5);\n\
         #900013=SURFACE_STYLE_RENDERING_WITH_PROPERTIES(.NORMAL_SHADING.,#900011,(#900012));\n\
         #900015=SURFACE_SIDE_STYLE('',(#900013));\n\
         #900016=SURFACE_STYLE_USAGE(.BOTH.,#900015);\n\
         #900017=PRESENTATION_STYLE_ASSIGNMENT((#900016));\n\
         #900021=COLOUR_RGB('',0.,1.,0.);\n\
         #900022=FILL_AREA_STYLE_COLOUR('',#900021);\n\
         #900023=FILL_AREA_STYLE('',(#900022));\n\
         #900024=SURFACE_STYLE_FILL_AREA(#900023);\n\
         #900025=SURFACE_SIDE_STYLE('',(#900024));\n\
         #900026=SURFACE_STYLE_USAGE(.BOTH.,#900025);\n\
         #900027=PRESENTATION_STYLE_ASSIGNMENT((#900026));\n",
    );

    if let Some(style) = solid_style {
        let solid = text
            .lines()
            .find_map(|line| line.split_once("=MANIFOLD_SOLID_BREP("))
            .map(|(id, _)| id)
            .unwrap();

        extra.push_str(&format!("#900030=STYLED_ITEM('',({style}),{solid});\n"));
    }

    for (index, face) in faces.iter().enumerate() {
        let style = if *face == top { Some(top_style) } else { rest };

        if let Some(style) = style {
            extra.push_str(&format!(
                "#{}=STYLED_ITEM('',({style}),{face});\n",
                910_000 + index
            ));
        }
    }

    let mut styled = text.to_owned();

    let end = styled.rfind("ENDSEC;").unwrap();

    styled.insert_str(end, &extra);
    read_step(&styled).unwrap().solids.remove(0)
}

fn is_top(solid: &caditor_kernel::Solid, face: usize) -> bool {
    let (_, face) = solid.faces().nth(face).unwrap();
    matches!(face.surface(), caditor_kernel::Surface::Plane(plane)
        if (plane.frame().origin().z - 10.0).abs() < 1e-9)
}

#[test]
fn faces_of_their_own_colour_or_see_through_carry_their_look_onto_the_imported_faces() {
    let plate = fixtures::plate_with_hole();
    let text = written("Plate", &plate);
    let faces = plate.faces().count();

    let two_colours = styled_faces(&text, None, "#900017", Some("#900007"));
    let overridden = styled_faces(&text, Some("#900007"), "#900027", None);
    let shared = styled_faces(&text, None, "#900007", Some("#900007"));

    assert!(faces > 2);
    assert_eq!(
        (two_colours.colour, two_colours.opacity),
        (Some([0, 0, 255]), None)
    );

    let [top] = two_colours.faces.as_slice() else {
        panic!(
            "expected only the top face to differ: {:?}",
            two_colours.faces
        );
    };

    assert!(is_top(&two_colours.solid, top.face));
    assert_eq!((top.colour, top.opacity), (Some([255, 0, 0]), Some(50)));
    assert_eq!(overridden.colour, Some([0, 0, 255]));
    assert_eq!(overridden.faces.len(), 1);
    assert!(is_top(&overridden.solid, overridden.faces[0].face));
    assert_eq!(overridden.faces[0].colour, Some([0, 255, 0]));
    assert_eq!(shared.colour, Some([0, 0, 255]));
    assert!(shared.faces.is_empty());
}

#[test]
fn an_opacity_written_on_a_body_reads_back_and_opaque_bodies_have_none() {
    let plate = fixtures::plate_with_hole();
    let body = |name, opacity| StepBody {
        name,
        solid: &plate,
        colour: Some([20, 40, 60]),
        opacity,
        layer: None,
        threads: &[],
        faces: &[],
    };
    let text = write_step(
        &[
            body("Clear", Some(25)),
            body("Smoked", Some(70)),
            body("Solid", None),
            body("Full", Some(100)),
        ],
        "model",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();

    let model = read_step(&text).unwrap();

    let look = |name: &str| {
        let solid = model
            .solids
            .iter()
            .find(|solid| solid.name == name)
            .unwrap();
        (solid.colour, solid.opacity)
    };

    assert_eq!(look("Clear"), (Some([20, 40, 60]), Some(25)));
    assert_eq!(look("Smoked"), (Some([20, 40, 60]), Some(70)));
    assert_eq!(look("Solid"), (Some([20, 40, 60]), None));
    assert_eq!(look("Full"), (Some([20, 40, 60]), None));
    assert_eq!(text.matches("SURFACE_STYLE_TRANSPARENT(0.75)").count(), 1);
}

fn plate_styled_by(side_style_elements: &str, entities: &str) -> StepSolid {
    plate_styled_model(side_style_elements, entities)
        .solids
        .remove(0)
}

fn plate_styled_model(side_style_elements: &str, entities: &str) -> crate::read::StepModel {
    let plate = fixtures::plate_with_hole();
    let text = write_step(
        &[StepBody {
            name: "Panel",
            solid: &plate,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "Panel",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();
    let solid = text
        .lines()
        .find_map(|line| line.split_once("=MANIFOLD_SOLID_BREP("))
        .map(|(id, _)| id.to_owned())
        .unwrap();
    let extra = format!(
        "{entities}#900010=SURFACE_SIDE_STYLE('',({side_style_elements}));\n\
         #900011=SURFACE_STYLE_USAGE(.BOTH.,#900010);\n\
         #900012=PRESENTATION_STYLE_ASSIGNMENT((#900011));\n\
         #900013=STYLED_ITEM('',(#900012),{solid});\n"
    );
    let mut styled = text.clone();

    let end = styled.rfind("ENDSEC;").unwrap();

    styled.insert_str(end, &extra);
    read_step(&styled).unwrap()
}

const FILL: &str = "#900001=COLOUR_RGB('',1.,0.,0.);\n\
    #900002=FILL_AREA_STYLE_COLOUR('',#900001);\n\
    #900003=FILL_AREA_STYLE('',(#900002));\n\
    #900004=SURFACE_STYLE_FILL_AREA(#900003);\n";

#[test]
fn a_transparent_surface_style_gives_the_body_its_opacity_beside_its_colour() {
    let entities = format!("{FILL}#900005=SURFACE_STYLE_TRANSPARENT(0.6);\n");

    let solid = plate_styled_by("#900004,#900005", &entities);

    assert_eq!(solid.colour, Some([255, 0, 0]));
    assert_eq!(solid.opacity, Some(40));
}

#[test]
fn the_transparency_of_a_rendering_with_properties_gives_the_body_its_opacity() {
    let entities = format!(
        "{FILL}#900005=SURFACE_STYLE_TRANSPARENT(0.75);\n\
         #900006=SURFACE_STYLE_RENDERING_WITH_PROPERTIES(.NORMAL_SHADING.,#900001,(#900005));\n"
    );

    let solid = plate_styled_by("#900006", &entities);

    assert_eq!(solid.colour, Some([255, 0, 0]));
    assert_eq!(solid.opacity, Some(25));
}

#[test]
fn a_transparency_outside_zero_to_one_is_named_as_not_understood_and_none_means_opaque() {
    let transparent = |transparency: &str| {
        let entities = format!("{FILL}#900005=SURFACE_STYLE_TRANSPARENT({transparency});\n");
        let mut model = plate_styled_model("#900004,#900005", &entities);
        (model.solids.remove(0).opacity, model.notes)
    };

    assert_eq!(transparent("0."), (None, Vec::new()));
    assert_eq!(transparent("1."), (Some(0), Vec::new()));

    for outside in ["-3.", "7."] {
        let (opacity, notes) = transparent(outside);

        assert_eq!(opacity, None);
        assert_eq!(
            notes,
            [
                "Some styling in the file could not be understood, so what it styles keeps the \
              look it has without it: #900005, a transparency that is not between 0 and 1."
            ]
        );
    }

    assert_eq!(plate_styled_by("#900004", FILL).opacity, None);
}

#[test]
fn a_layer_written_on_bodies_reads_back_on_each_and_unlayered_bodies_have_none() {
    let plate = fixtures::plate_with_hole();
    let body = |name, layer| StepBody {
        name,
        solid: &plate,
        colour: Some([10, 20, 30]),
        opacity: None,
        layer,
        threads: &[],
        faces: &[],
    };
    let text = write_step(
        &[
            body("Left", Some("Brackets")),
            body("Right", Some("Brackets")),
            body("Loose", None),
        ],
        "model",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();

    let model = read_step(&text).unwrap();

    let layer = |name: &str| {
        model
            .solids
            .iter()
            .find(|solid| solid.name == name)
            .unwrap()
            .layer
            .clone()
    };

    assert_eq!(text.matches("PRESENTATION_LAYER_ASSIGNMENT").count(), 1);
    assert_eq!(layer("Left").as_deref(), Some("Brackets"));
    assert_eq!(layer("Right").as_deref(), Some("Brackets"));
    assert_eq!(layer("Loose"), None);
}

#[test]
fn a_layer_holding_a_styled_item_puts_the_styled_body_on_it() {
    let plate = fixtures::plate_with_hole();
    let text = write_step(
        &[StepBody {
            name: "Plate",
            solid: &plate,
            colour: Some([1, 2, 3]),
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        "Plate",
        SystemTime::UNIX_EPOCH,
    )
    .unwrap();
    let styled = text
        .lines()
        .find_map(|line| line.split_once("=STYLED_ITEM("))
        .map(|(id, _)| id.to_owned())
        .unwrap();
    let mut layered = text.clone();

    let end = layered.rfind("ENDSEC;").unwrap();

    layered.insert_str(
        end,
        &format!("#900001=PRESENTATION_LAYER_ASSIGNMENT('Parts','',({styled}));\n"),
    );

    let solid = read_step(&layered).unwrap().solids.remove(0);

    assert_eq!(solid.layer.as_deref(), Some("Parts"));
    assert_eq!(solid.colour, Some([1, 2, 3]));
}

fn written(name: &str, solid: &caditor_kernel::Solid) -> String {
    write_step(
        &[StepBody {
            name,
            solid,
            colour: None,
            opacity: None,
            layer: None,
            threads: &[],
            faces: &[],
        }],
        name,
        SystemTime::UNIX_EPOCH,
    )
    .unwrap()
}

fn arguments<'t>(text: &'t str, id: &str) -> Vec<&'t str> {
    let line = text
        .lines()
        .find(|line| line.starts_with(&format!("{id}=")))
        .unwrap();
    let inside = &line[line.find('(').unwrap() + 1..line.rfind(')').unwrap()];
    inside
        .split([',', '(', ')'])
        .filter(|argument| !argument.is_empty())
        .collect()
}

#[test]
fn an_edge_a_loop_runs_out_along_and_straight_back_is_left_out() {
    let solid = fixtures::plate_with_hole();
    let text = written("plate", &solid);

    let edge_loop = text
        .lines()
        .find(|line| line.contains("=EDGE_LOOP('',("))
        .unwrap();
    let loop_id = &edge_loop[..edge_loop.find('=').unwrap()];
    let first_use = arguments(&text, loop_id)[1];
    let used = arguments(&text, first_use);
    let edge = arguments(&text, used[3]);

    let start = if used[4] == ".T." { edge[1] } else { edge[2] };
    let start_point = arguments(&text, arguments(&text, start)[1]);
    let corner: Vec<f64> = start_point[1..]
        .iter()
        .map(|value| value.parse().unwrap())
        .collect();
    let fin = format!(
        "#9001=CARTESIAN_POINT('',({:?},{:?},{:?}));\n\
         #9002=VERTEX_POINT('',#9001);\n\
         #9003=CARTESIAN_POINT('',({:?},{:?},{:?}));\n\
         #9004=DIRECTION('',(0.,0.6,0.8));#9005=VECTOR('',#9004,1.);\n\
         #9006=LINE('',#9003,#9005);\n\
         #9007=EDGE_CURVE('',{start},#9002,#9006,.T.);\n\
         #9008=ORIENTED_EDGE('',*,*,#9007,.T.);#9009=ORIENTED_EDGE('',*,*,#9007,.F.);\n\
         ENDSEC;\nEND-ISO-10303-21;",
        corner[0] + 0.002,
        corner[1] + 3.0,
        corner[2] + 4.0,
        corner[0] - 0.002,
        corner[1],
        corner[2],
    );
    let with_fin = text
        .replace(
            &format!("{loop_id}=EDGE_LOOP('',({first_use},"),
            &format!("{loop_id}=EDGE_LOOP('',(#9008,#9009,{first_use},"),
        )
        .replace("ENDSEC;\nEND-ISO-10303-21;", &fin);
    let model = sample(&with_fin);

    assert_ne!(with_fin, text);
    assert!(model.notes.is_empty(), "{:?}", model.notes);
    assert_eq!(model.solids.len(), 1);
    assert_eq!(model.solids[0].solid.edges().count(), solid.edges().count());

    assert_volume(&model.solids[0].solid, fixtures::volume(&solid));
}

#[test]
fn thousands_of_fins_folded_around_a_loop_are_all_left_out() {
    let solid = fixtures::plate_with_hole();
    let text = written("plate", &solid);
    let folds = 20_000;

    let edge_loop = text
        .lines()
        .find(|line| line.contains("=EDGE_LOOP('',("))
        .unwrap();
    let loop_id = &edge_loop[..edge_loop.find('=').unwrap()];
    let first_use = arguments(&text, loop_id)[1];
    let used = arguments(&text, first_use);
    let edge = arguments(&text, used[3]);

    let start = if used[4] == ".T." { edge[1] } else { edge[2] };
    let start_point = arguments(&text, arguments(&text, start)[1]);
    let corner: Vec<f64> = start_point[1..]
        .iter()
        .map(|value| value.parse().unwrap())
        .collect();

    let mut fin = format!(
        "#9001=CARTESIAN_POINT('',({:?},{:?},{:?}));\n\
         #9002=VERTEX_POINT('',#9001);\n\
         #9003=CARTESIAN_POINT('',({:?},{:?},{:?}));\n\
         #9004=DIRECTION('',(0.,0.6,0.8));#9005=VECTOR('',#9004,1.);\n\
         #9006=LINE('',#9003,#9005);\n",
        corner[0] + 0.002,
        corner[1] + 3.0,
        corner[2] + 4.0,
        corner[0] - 0.002,
        corner[1],
        corner[2],
    );
    let mut outward = Vec::with_capacity(folds);
    let mut back = Vec::with_capacity(folds);

    for fold in 0..folds {
        let edge = 10_000 + fold * 3;

        fin.push_str(&format!(
            "#{edge}=EDGE_CURVE('',{start},#9002,#9006,.T.);\n\
             #{}=ORIENTED_EDGE('',*,*,#{edge},.T.);#{}=ORIENTED_EDGE('',*,*,#{edge},.F.);\n",
            edge + 1,
            edge + 2,
        ));
        outward.push(format!("#{}", edge + 1));
        back.push(format!("#{}", edge + 2));
    }

    back.reverse();
    fin.push_str("ENDSEC;\nEND-ISO-10303-21;");

    let opening = format!("{loop_id}=EDGE_LOOP('',(");
    let uses_end = edge_loop.rfind("))").unwrap();
    let wrapped = format!(
        "{opening}{},{},{}));",
        outward.join(","),
        &edge_loop[opening.len()..uses_end],
        back.join(",")
    );
    let with_fins = text
        .replace(edge_loop, &wrapped)
        .replace("ENDSEC;\nEND-ISO-10303-21;", &fin);
    let model = sample(&with_fins);

    assert_ne!(with_fins, text);
    assert!(model.notes.is_empty(), "{:?}", model.notes);
    assert_eq!(model.solids.len(), 1);
    assert_eq!(model.solids[0].solid.edges().count(), solid.edges().count());
}

#[test]
fn a_loop_that_is_only_a_slit_inside_its_face_is_left_out() {
    let solid = fixtures::plate_with_hole();
    let text = written("plate", &solid);

    let (_, face) = top_of(&text);
    let slit = "#9001=CARTESIAN_POINT('',(30.,10.,10.));#9002=VERTEX_POINT('',#9001);\n\
         #9003=CARTESIAN_POINT('',(30.,20.,10.));#9004=VERTEX_POINT('',#9003);\n\
         #9005=DIRECTION('',(0.,1.,0.));#9006=VECTOR('',#9005,1.);\n\
         #9007=LINE('',#9001,#9006);\n\
         #9008=EDGE_CURVE('',#9002,#9004,#9007,.T.);\n\
         #9009=ORIENTED_EDGE('',*,*,#9008,.T.);#9010=ORIENTED_EDGE('',*,*,#9008,.F.);\n\
         #9011=EDGE_LOOP('',(#9009,#9010));#9012=FACE_BOUND('',#9011,.T.);\n\
         ENDSEC;\nEND-ISO-10303-21;";
    let with_slit = text
        .replace(
            &format!("{face}=ADVANCED_FACE('',("),
            &format!("{face}=ADVANCED_FACE('',(#9012,"),
        )
        .replace("ENDSEC;\nEND-ISO-10303-21;", slit);
    let model = sample(&with_slit);

    assert_ne!(with_slit, text);
    assert!(model.notes.is_empty(), "{:?}", model.notes);
    assert_eq!(model.solids.len(), 1);
    assert_eq!(model.solids[0].solid.edges().count(), solid.edges().count());

    assert_volume(&model.solids[0].solid, fixtures::volume(&solid));
}

#[test]
fn a_closed_spline_edge_whose_vertex_is_not_where_the_spline_closes_starts_at_the_vertex() {
    let solid = fixtures::plate_with_hole();
    let text = written("plate", &solid);

    let (circle_line, circle) = line_of(&text, "CIRCLE");
    let placement = arguments(&text, circle)[1];
    let axes = arguments(&text, placement);
    let centre = coordinates(&text, axes[1]);
    let normal = coordinates(&text, axes[2]);
    let edge = entity_using(&text, "EDGE_CURVE", circle);
    let vertex = coordinates(&text, arguments(&text, arguments(&text, &edge)[1])[1]);

    let start = (vertex[1] - centre[1]).atan2(vertex[0] - centre[0]) + std::f64::consts::PI;
    let turning = normal[2].signum();
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let mut entities = String::new();
    let mut points = Vec::new();

    for index in 0..9 {
        let angle = start + turning * index as f64 * std::f64::consts::FRAC_PI_4;
        let reach = if index % 2 == 0 { 5.0 } else { 5.0 / half };
        let id = 9001 + index;

        entities.push_str(&format!(
            "#{id}=CARTESIAN_POINT('',({:?},{:?},{:?}));\n",
            centre[0] + reach * angle.cos(),
            centre[1] + reach * angle.sin(),
            centre[2],
        ));
        points.push(format!("#{id}"));
    }

    let weights: Vec<String> = (0..9)
        .map(|index| format!("{:?}", if index % 2 == 0 { 1.0 } else { half }))
        .collect();
    let spline = format!(
        "{circle}=(BOUNDED_CURVE() B_SPLINE_CURVE(2,({}),.CIRCULAR_ARC.,.T.,.F.) \
         B_SPLINE_CURVE_WITH_KNOTS((3,2,2,2,3),(0.,0.25,0.5,0.75,1.),.UNSPECIFIED.) CURVE() \
         GEOMETRIC_REPRESENTATION_ITEM() RATIONAL_B_SPLINE_CURVE(({})) REPRESENTATION_ITEM(''));",
        points.join(","),
        weights.join(","),
    );

    entities.push_str("ENDSEC;\nEND-ISO-10303-21;");

    let restarted = text
        .replace(circle_line, &spline)
        .replace("ENDSEC;\nEND-ISO-10303-21;", &entities);
    let model = sample(&restarted);

    assert_ne!(restarted, text);
    assert!(model.notes.is_empty(), "{:?}", model.notes);
    assert_eq!(model.solids.len(), 1);

    assert_volume(&model.solids[0].solid, fixtures::volume(&solid));
}

#[derive(Default)]
struct Entities {
    lines: Vec<String>,
}

impl Entities {
    fn add(&mut self, entity: String) -> usize {
        self.lines.push(entity);
        self.lines.len()
    }

    fn point(&mut self, point: caditor_geometry::Point3) -> usize {
        self.add(format!(
            "CARTESIAN_POINT('',({:?},{:?},{:?}))",
            point.x, point.y, point.z
        ))
    }

    fn direction(&mut self, direction: caditor_geometry::Vector3) -> usize {
        self.add(format!(
            "DIRECTION('',({:?},{:?},{:?}))",
            direction.x, direction.y, direction.z
        ))
    }

    fn text(&self) -> String {
        let data: Vec<String> = self
            .lines
            .iter()
            .enumerate()
            .map(|(index, entity)| format!("#{}={entity};", index + 1))
            .collect();
        format!(
            "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n{}\nENDSEC;\nEND-ISO-10303-21;\n",
            data.join("\n")
        )
    }
}

fn box_with_top(top: impl Fn(&mut Entities) -> usize) -> String {
    const LOOPS: [[usize; 4]; 6] = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];

    let corner = |index: usize| {
        let pick = |bit: usize| if index & bit == 0 { 0.0 } else { 10.0 };
        caditor_geometry::Point3::new(pick(1), pick(2), pick(4))
    };
    let mut entities = Entities::default();

    let vertices: Vec<usize> = (0..8)
        .map(|index| {
            let at = entities.point(corner(index));
            entities.add(format!("VERTEX_POINT('',#{at})"))
        })
        .collect();
    let mut edges = std::collections::BTreeMap::new();
    let mut faces = Vec::new();

    for (face, corners) in LOOPS.iter().enumerate() {
        let mut uses = Vec::new();

        for (index, from) in corners.iter().enumerate() {
            let to = corners[(index + 1) % 4];
            let key = (*from.min(&to), *from.max(&to));
            let edge = *edges.entry(key).or_insert_with(|| {
                let (start, end) = (corner(key.0), corner(key.1));
                let origin = entities.point(start);

                let along = entities.direction((end - start).normalize());
                let vector = entities.add(format!("VECTOR('',#{along},1.)"));
                let line = entities.add(format!("LINE('',#{origin},#{vector})"));
                entities.add(format!(
                    "EDGE_CURVE('',#{},#{},#{line},.T.)",
                    vertices[key.0], vertices[key.1]
                ))
            });
            let forward = if *from < to { ".T." } else { ".F." };

            uses.push(format!(
                "#{}",
                entities.add(format!("ORIENTED_EDGE('',*,*,#{edge},{forward})"))
            ));
        }

        let edge_loop = entities.add(format!("EDGE_LOOP('',({}))", uses.join(",")));
        let bound = entities.add(format!("FACE_OUTER_BOUND('',#{edge_loop},.T.)"));
        let points: Vec<_> = corners.iter().map(|index| corner(*index)).collect();
        let surface = if face == 1 {
            top(&mut entities)
        } else {
            let origin = entities.point(points[0]);
            let axis = entities.direction(
                (points[1] - points[0])
                    .cross(points[2] - points[1])
                    .normalize(),
            );
            let reference = entities.direction((points[1] - points[0]).normalize());
            let placement = entities.add(format!(
                "AXIS2_PLACEMENT_3D('',#{origin},#{axis},#{reference})"
            ));
            entities.add(format!("PLANE('',#{placement})"))
        };

        faces.push(format!(
            "#{}",
            entities.add(format!("ADVANCED_FACE('',(#{bound}),#{surface},.T.)"))
        ));
    }

    let shell = entities.add(format!("CLOSED_SHELL('',({}))", faces.join(",")));

    entities.add(format!("MANIFOLD_SOLID_BREP('box',#{shell})"));
    entities.text()
}

fn box_with_a_split_top(step: f64, tilt: f64) -> (String, u64) {
    use caditor_geometry::{Point3, Vector3};

    const CORNERS: [[f64; 3]; 10] = [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
        [0.0, 0.0, 10.0],
        [5.0, 0.0, 10.0],
        [10.0, 0.0, 10.0],
        [10.0, 10.0, 10.0],
        [5.0, 10.0, 10.0],
        [0.0, 10.0, 10.0],
    ];
    const LOOPS: [&[usize]; 7] = [
        &[0, 3, 2, 1],
        &[0, 1, 6, 5, 4],
        &[1, 2, 7, 6],
        &[2, 3, 9, 8, 7],
        &[3, 0, 4, 9],
        &[4, 5, 8, 9],
        &[5, 6, 7, 8],
    ];

    let raised_half = LOOPS.len() - 1;
    let corner = |index: usize| {
        let [x, y, z] = CORNERS[index];
        Point3::new(x, y, z)
    };

    let mut entities = Entities::default();

    let vertices: Vec<usize> = (0..CORNERS.len())
        .map(|index| {
            let at = entities.point(corner(index));
            entities.add(format!("VERTEX_POINT('',#{at})"))
        })
        .collect();
    let mut edges = std::collections::BTreeMap::new();
    let mut faces = Vec::new();

    for (face, corners) in LOOPS.iter().enumerate() {
        let mut uses = Vec::new();

        for (index, from) in corners.iter().enumerate() {
            let to = corners[(index + 1) % corners.len()];
            let key = (*from.min(&to), *from.max(&to));
            let edge = *edges.entry(key).or_insert_with(|| {
                let (start, end) = (corner(key.0), corner(key.1));
                let origin = entities.point(start);

                let along = entities.direction((end - start).normalize());
                let vector = entities.add(format!("VECTOR('',#{along},1.)"));
                let line = entities.add(format!("LINE('',#{origin},#{vector})"));
                entities.add(format!(
                    "EDGE_CURVE('',#{},#{},#{line},.T.)",
                    vertices[key.0], vertices[key.1]
                ))
            });
            let forward = if *from < to { ".T." } else { ".F." };

            uses.push(format!(
                "#{}",
                entities.add(format!("ORIENTED_EDGE('',*,*,#{edge},{forward})"))
            ));
        }

        let edge_loop = entities.add(format!("EDGE_LOOP('',({}))", uses.join(",")));
        let bound = entities.add(format!("FACE_OUTER_BOUND('',#{edge_loop},.T.)"));
        let points: Vec<Point3> = corners.iter().map(|index| corner(*index)).collect();
        let (origin, axis) = if face == raised_half {
            (
                points[0] + Vector3::new(0.0, 0.0, step),
                Vector3::new(-tilt, 0.0, 1.0).normalize(),
            )
        } else {
            (
                points[0],
                (points[1] - points[0])
                    .cross(points[2] - points[1])
                    .normalize(),
            )
        };
        let origin = entities.point(origin);
        let axis = entities.direction(axis);
        let reference = entities.direction(if face == raised_half {
            Vector3::Y
        } else {
            (points[1] - points[0]).normalize()
        });
        let placement = entities.add(format!(
            "AXIS2_PLACEMENT_3D('',#{origin},#{axis},#{reference})"
        ));
        let surface = entities.add(format!("PLANE('',#{placement})"));

        faces.push(format!(
            "#{}",
            entities.add(format!("ADVANCED_FACE('',(#{bound}),#{surface},.T.)"))
        ));
    }

    let shell = entities.add(format!("CLOSED_SHELL('',({}))", faces.join(",")));
    let brep = entities.add(format!("MANIFOLD_SOLID_BREP('box',#{shell})")) as u64;
    let text = with_precision(
        &entities.text(),
        "ADVANCED_BREP_SHAPE_REPRESENTATION",
        brep,
        "1.E-2",
    );
    (text, brep)
}

#[test]
fn a_corner_of_nearly_parallel_faces_stays_put_when_the_body_imports_as_facets() {
    let (text, brep) = box_with_a_split_top(5e-4, 1e-4);

    let faceted = built_with(&text, brep, super::topology::Healing::Faceted).unwrap();

    assert_eq!(
        faceted.faceted,
        Some(super::topology::Faceting::WithinPrecision)
    );
    assert!(
        (fixtures::volume(&faceted.solid) - 1000.0).abs() < 0.05,
        "{}",
        fixtures::volume(&faceted.solid)
    );
}

#[test]
fn faces_apart_beyond_the_precision_but_within_a_few_times_it_import_as_facets_saying_how_far() {
    let (near, near_brep) = box_with_a_split_top(0.03, 0.0);
    let (far, far_brep) = box_with_a_split_top(0.08, 0.0);

    let faceted = built_with(&near, near_brep, super::topology::Healing::Faceted).unwrap();
    let refused = built_with(&far, far_brep, super::topology::Healing::Faceted);
    let model = read_step(&near).unwrap();

    assert!(matches!(
        faceted.faceted,
        Some(super::topology::Faceting::Apart { loosest }) if loosest > 0.01 && loosest <= 0.03
    ));
    assert!(refused.is_err());
    assert!(
        model.notes.iter().any(|note| note.contains(
            "mm apart, beyond the file's precision of 0.01 mm; its curved faces are approximated"
        )),
        "{:?}",
        model.notes
    );
}

fn spline_cube_with_an_edge_ending_short(short: f64) -> (String, u64) {
    use caditor_geometry::{Point3, Vector3};

    const LOOPS: [[usize; 4]; 6] = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];

    let corner = |index: usize| {
        Point3::new(
            if index & 1 == 0 { 0.0 } else { 10.0 },
            if index & 2 == 0 { 0.0 } else { 10.0 },
            if index & 4 == 0 { 0.0 } else { 10.0 },
        )
    };
    let (short_edge, short_end) = ((3, 7), corner(7) - Vector3::new(short, 0.0, 0.0));

    let mut entities = Entities::default();

    let vertices: Vec<usize> = (0..8)
        .map(|index| {
            let at = entities.point(corner(index));
            entities.add(format!("VERTEX_POINT('',#{at})"))
        })
        .collect();
    let mut edges = std::collections::BTreeMap::new();
    let mut faces = Vec::new();

    for corners in LOOPS {
        let mut uses = Vec::new();

        for (index, from) in corners.iter().enumerate() {
            let to = corners[(index + 1) % corners.len()];
            let key = (*from.min(&to), *from.max(&to));
            let edge = *edges.entry(key).or_insert_with(|| {
                let start = entities.point(corner(key.0));
                let end = entities.point(if key == short_edge {
                    short_end
                } else {
                    corner(key.1)
                });
                let spline = entities.add(format!(
                    "B_SPLINE_CURVE_WITH_KNOTS('',1,(#{start},#{end}),.UNSPECIFIED.,.F.,.F.,\
                     (2,2),(0.,1.),.UNSPECIFIED.)"
                ));
                entities.add(format!(
                    "EDGE_CURVE('',#{},#{},#{spline},.T.)",
                    vertices[key.0], vertices[key.1]
                ))
            });
            let forward = if *from < to { ".T." } else { ".F." };

            uses.push(format!(
                "#{}",
                entities.add(format!("ORIENTED_EDGE('',*,*,#{edge},{forward})"))
            ));
        }

        let edge_loop = entities.add(format!("EDGE_LOOP('',({}))", uses.join(",")));
        let bound = entities.add(format!("FACE_OUTER_BOUND('',#{edge_loop},.T.)"));
        let [first, second, third, fourth] = corners.map(|index| entities.point(corner(index)));
        let surface = entities.add(format!(
            "B_SPLINE_SURFACE_WITH_KNOTS('',1,1,((#{first},#{fourth}),(#{second},#{third})),\
             .UNSPECIFIED.,.F.,.F.,.F.,(2,2),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)"
        ));

        faces.push(format!(
            "#{}",
            entities.add(format!("ADVANCED_FACE('',(#{bound}),#{surface},.T.)"))
        ));
    }

    let shell = entities.add(format!("CLOSED_SHELL('',({}))", faces.join(",")));
    let brep = entities.add(format!("MANIFOLD_SOLID_BREP('cube',#{shell})")) as u64;
    let text = with_precision(
        &entities.text(),
        "ADVANCED_BREP_SHAPE_REPRESENTATION",
        brep,
        "1.E-2",
    );
    (text, brep)
}

#[test]
fn a_corner_whose_spline_edges_end_apart_moves_among_their_ends_when_the_body_imports_as_facets() {
    let (text, brep) = spline_cube_with_an_edge_ending_short(0.016);
    let (beyond, beyond_brep) = spline_cube_with_an_edge_ending_short(0.05);

    let faceted = built_with(&text, brep, super::topology::Healing::Faceted).unwrap();
    let refused = built_with(&beyond, beyond_brep, super::topology::Healing::Faceted);

    assert_eq!(
        faceted.faceted,
        Some(super::topology::Faceting::WithinPrecision)
    );
    assert!(
        (fixtures::volume(&faceted.solid) - 1000.0).abs() < 0.5,
        "{}",
        fixtures::volume(&faceted.solid)
    );
    assert!(refused.is_err());
}

#[test]
fn a_spline_edge_ending_short_of_its_vertex_within_a_few_precisions_meets_it_when_faceted() {
    let (text, brep) = spline_cube_with_an_edge_ending_short(0.03);

    let faceted = built_with(&text, brep, super::topology::Healing::Faceted).unwrap();

    assert!(
        (fixtures::volume(&faceted.solid) - 1000.0).abs() < 0.5,
        "{}",
        fixtures::volume(&faceted.solid)
    );
}

#[test]
fn halves_of_a_split_face_apart_within_the_precision_are_moved_onto_one_plane_and_import_exact() {
    let step = 1e-4;
    let tilt = 2e-6;

    let (text, _) = box_with_a_split_top(step, tilt);

    let model = sample(&text);
    let solid = &model.solids[0].solid;

    assert_eq!(model.solids.len(), 1);
    assert_eq!(
        model.notes,
        [
            "In “box”, 1 flat face was moved by up to 0.00011 mm to meet its neighbours exactly, \
          within the file's precision of 0.01 mm."
        ]
    );
    assert_eq!(solid.faces().count(), 7);

    assert_volume(solid, 1000.0);
}

fn rounded_block() -> caditor_kernel::Solid {
    use caditor_geometry::{Plane, Point2};
    use caditor_kernel::ProfileCurve;

    let curves = [
        ProfileCurve::line(1, Point2::new(0.0, 0.0), Point2::new(10.0, 0.0)),
        ProfileCurve::line(2, Point2::new(10.0, 0.0), Point2::new(10.0, 8.0)),
        ProfileCurve::arc(
            3,
            Point2::new(8.0, 8.0),
            Point2::new(10.0, 8.0),
            Point2::new(8.0, 10.0),
        ),
        ProfileCurve::line(4, Point2::new(8.0, 10.0), Point2::new(0.0, 10.0)),
        ProfileCurve::line(5, Point2::new(0.0, 10.0), Point2::new(0.0, 0.0)),
    ];
    fixtures::swept(Plane::XY, &curves, 10.0)
}

#[test]
fn a_flat_face_just_off_the_cylinder_it_is_tangent_to_is_moved_onto_it_and_imports_exact() {
    let gap = 3.4e-6;
    let solid = rounded_block();
    let text = written("Pulley", &solid);
    let (placement, origin, rest) = text
        .lines()
        .filter_map(|line| {
            let (id, placement) = line.split_once("=AXIS2_PLACEMENT_3D('',")?;
            let at = arguments(&text, id);
            let on_side =
                coordinates(&text, at[1])[0] == 10.0 && coordinates(&text, at[2])[0].abs() == 1.0;
            on_side.then(|| {
                let (origin, rest) = placement.split_once(',').unwrap();
                (id.to_owned(), origin.to_owned(), rest.to_owned())
            })
        })
        .next()
        .unwrap();
    let side = format!("{placement}=AXIS2_PLACEMENT_3D('',{origin},{rest}");
    let moved = format!("{placement}=AXIS2_PLACEMENT_3D('',#90000,{rest}");

    let mut point = coordinates(&text, &origin);

    point[0] += gap;

    let off = text.replacen(&side, &moved, 1).replacen(
        "ENDSEC;\nEND-ISO",
        &format!(
            "#90000=CARTESIAN_POINT('',({:?},{:?},{:?}));\nENDSEC;\nEND-ISO",
            point[0], point[1], point[2]
        ),
        1,
    );
    let declared = off.replacen("LENGTH_MEASURE(1.E-6)", "LENGTH_MEASURE(1.E-2)", 1);

    let plain = read_step(&off).unwrap_err().to_string();
    let model = sample(&declared);
    let read = &model.solids[0].solid;

    assert!(text.contains(&side), "{side}");
    assert!(declared.contains(&moved));
    assert!(declared.contains("LENGTH_MEASURE(1.E-2)"));
    assert!(plain.contains("0.0000034 mm"), "{plain}");
    assert_eq!(model.solids.len(), 1);
    assert_eq!(
        model.notes,
        [
            "In “Pulley”, 1 flat face was moved by up to 0.0000034 mm to meet its neighbours \
          exactly, within the file's precision of 0.01 mm."
        ]
    );
    assert_eq!(read.faces().count(), solid.faces().count());

    assert_volume(read, fixtures::volume(&solid));
}

#[test]
fn a_line_along_a_tangency_whose_corner_settles_across_it_stays_straight_and_imports_exact() {
    let across = 1e-5;
    let solid = rounded_block();
    let text = written("Block", &solid);
    let corner = text
        .lines()
        .find(|line| line.ends_with("=CARTESIAN_POINT('',(10.0,8.0,10.0));"))
        .map(|line| line.split_once('=').unwrap().0.to_owned())
        .unwrap();

    let off = with_point_moved(&text, &corner, [0.0, across, 0.0]);
    let declared = off.replacen("LENGTH_MEASURE(1.E-6)", "LENGTH_MEASURE(1.E-2)", 1);

    let plain = sample(&off);
    let model = sample(&declared);

    assert!(
        off.contains("CARTESIAN_POINT('',(10.0,8.00001,10.0))"),
        "{off}"
    );
    assert_eq!(
        plain.notes,
        ["1 edge or corner that did not quite meet its faces was moved onto its faces."]
    );
    assert!(model.notes.is_empty(), "{:?}", model.notes);

    for read in [&plain.solids[0].solid, &model.solids[0].solid] {
        assert_eq!(read.faces().count(), solid.faces().count());

        assert_volume(read, fixtures::volume(&solid));
    }
}

fn twice_rounded_block() -> caditor_kernel::Solid {
    use caditor_geometry::{Plane, Point2};
    use caditor_kernel::ProfileCurve;

    let curves = [
        ProfileCurve::line(1, Point2::new(0.0, 0.0), Point2::new(8.0, 0.0)),
        ProfileCurve::arc(
            2,
            Point2::new(8.0, 2.0),
            Point2::new(8.0, 0.0),
            Point2::new(10.0, 2.0),
        ),
        ProfileCurve::line(3, Point2::new(10.0, 2.0), Point2::new(10.0, 8.0)),
        ProfileCurve::arc(
            4,
            Point2::new(8.0, 8.0),
            Point2::new(10.0, 8.0),
            Point2::new(8.0, 10.0),
        ),
        ProfileCurve::line(5, Point2::new(8.0, 10.0), Point2::new(0.0, 10.0)),
        ProfileCurve::line(6, Point2::new(0.0, 10.0), Point2::new(0.0, 0.0)),
    ];
    fixtures::swept(Plane::XY, &curves, 10.0)
}

#[test]
fn a_flat_face_meeting_one_round_exactly_is_held_and_a_round_just_off_it_is_bent_onto_it() {
    let gap = 3.4e-6;
    let solid = twice_rounded_block();
    let text = written("Slab", &solid);
    let upper = text
        .lines()
        .filter(|line| line.contains("=CYLINDRICAL_SURFACE('',"))
        .map(|line| line.split_once('=').unwrap().0.to_owned())
        .find(|id| {
            let placement = arguments(&text, id)[1];
            coordinates(&text, arguments(&text, placement)[1]) == [8.0, 8.0, 0.0]
        })
        .unwrap();

    let off = with_surface_placed(
        &text,
        [&format!("{upper}="), "CYLINDRICAL_SURFACE"],
        [-gap, 0.0, 0.0],
    );
    let declared = off.replacen("LENGTH_MEASURE(1.E-6)", "LENGTH_MEASURE(1.E-2)", 1);

    let model = sample(&declared);
    let read = &model.solids[0].solid;

    assert!(declared.contains("LENGTH_MEASURE(1.E-2)"));
    assert_eq!(
        model.notes,
        [
            "In “Slab”, 1 curved face was bent by up to 0.0000034 mm so that they meet their \
          neighbours exactly, within the file's precision of 0.01 mm."
        ]
    );
    assert_eq!(read.faces().count(), solid.faces().count());

    assert_volume(read, fixtures::volume(&solid));
}

#[test]
fn a_spline_face_ending_just_short_of_its_neighbours_is_continued_to_meet_them() {
    let short_by = 1e-4;
    let text = box_with_top(|entities| {
        let net: Vec<String> = [0.0, 10.0 - short_by]
            .into_iter()
            .map(|x| {
                let row: Vec<String> = [0.0, 10.0]
                    .into_iter()
                    .map(|y| {
                        format!(
                            "#{}",
                            entities.point(caditor_geometry::Point3::new(x, y, 10.0))
                        )
                    })
                    .collect();
                format!("({})", row.join(","))
            })
            .collect();
        entities.add(format!(
            "B_SPLINE_SURFACE_WITH_KNOTS('',1,1,({}),.UNSPECIFIED.,.F.,.F.,.F.,(2,2),(2,2),\
             (0.,1.),(0.,1.),.UNSPECIFIED.)",
            net.join(",")
        ))
    });

    let model = sample(&text);

    assert_eq!(model.solids.len(), 1);

    assert_volume(&model.solids[0].solid, 1000.0);
}

fn built_with(
    text: &str,
    solid: u64,
    healing: super::topology::Healing,
) -> Result<super::topology::Built, String> {
    use super::{
        geometry::{Geometry, MAX_WORK, Work},
        graph::Graph,
        structure::Structure,
        topology::{SolidShells, Topology},
    };

    let exchange = crate::part21::parse(text).unwrap();
    let graph = Graph::new(&exchange);
    let mut structure = Structure::read(&graph, &Work::new(MAX_WORK));

    let representation = structure.representation_of(solid).unwrap();
    let units = structure.units_of(&graph, representation);
    let geometry = Geometry::new(graph, units, Work::new(MAX_WORK));
    let shells = SolidShells::of(&graph, solid).unwrap();

    Topology::new(&geometry, healing)
        .solid(solid, &shells)
        .map_err(|problem| problem.to_string())
}

#[test]
fn a_spline_side_bowing_short_of_the_plane_it_meets_across_is_bent_onto_it() {
    let bow = 0.003;
    let text = box_with_top(|entities| {
        let net: Vec<String> = [[0.0; 3], [10.0, 10.0 - 2.0 * bow, 10.0]]
            .into_iter()
            .map(|xs| {
                let row: Vec<String> = xs
                    .into_iter()
                    .zip([0.0, 5.0, 10.0])
                    .map(|(x, y)| {
                        format!(
                            "#{}",
                            entities.point(caditor_geometry::Point3::new(x, y, 10.0))
                        )
                    })
                    .collect();
                format!("({})", row.join(","))
            })
            .collect();
        entities.add(format!(
            "B_SPLINE_SURFACE_WITH_KNOTS('',1,2,({}),.UNSPECIFIED.,.F.,.F.,.F.,(2,2),(3,3),\
             (0.,1.),(0.,1.),.UNSPECIFIED.)",
            net.join(",")
        ))
    });
    let brep = text.matches('\n').count() as u64 - 6;

    let declared = with_precision(&text, "ADVANCED_BREP_SHAPE_REPRESENTATION", brep, "1.E-2");

    let bent = built_with(&declared, brep, super::topology::Healing::Bent).unwrap();

    assert!(
        text.contains(&format!("#{brep}=MANIFOLD_SOLID_BREP")),
        "{text}"
    );
    assert_eq!(bent.bent.map(|bending| bending.faces), Some(1));

    assert_volume(&bent.solid, 1000.0);
}

#[test]
fn a_spline_bowing_short_of_the_plane_it_meets_across_along_an_inner_line_is_bent_onto_it() {
    let bow = 1e-4;
    let text = box_with_top(|entities| {
        let net: Vec<String> = [[0.0; 3], [10.0, 10.0 - 2.0 * bow, 10.0], [20.0; 3]]
            .into_iter()
            .map(|xs| {
                let row: Vec<String> = xs
                    .into_iter()
                    .zip([0.0, 5.0, 10.0])
                    .map(|(x, y)| {
                        format!(
                            "#{}",
                            entities.point(caditor_geometry::Point3::new(x, y, 10.0))
                        )
                    })
                    .collect();
                format!("({})", row.join(","))
            })
            .collect();
        entities.add(format!(
            "B_SPLINE_SURFACE_WITH_KNOTS('',1,2,({}),.UNSPECIFIED.,.F.,.F.,.F.,(2,1,2),(3,3),\
             (0.,1.,2.),(0.,1.),.UNSPECIFIED.)",
            net.join(",")
        ))
    });
    let brep = text.matches('\n').count() as u64 - 6;

    let declared = with_precision(&text, "ADVANCED_BREP_SHAPE_REPRESENTATION", brep, "1.E-2");

    let bent = built_with(&declared, brep, super::topology::Healing::Bent).unwrap();

    assert!(
        text.contains(&format!("#{brep}=MANIFOLD_SOLID_BREP")),
        "{text}"
    );
    assert!(text.contains("(2,1,2),(3,3),(0.,1.,2.),(0.,1.)"), "{text}");
    assert_eq!(bent.bent.map(|bending| bending.faces), Some(1));

    assert_volume(&bent.solid, 1000.0);
}

fn polyhedron(
    corners: &[[f64; 3]],
    loops: &[&[usize]],
    curved: impl Fn(usize, &mut Entities) -> Option<usize>,
    curve_of: impl Fn((usize, usize), &mut Entities) -> Option<usize>,
) -> (String, u64) {
    use caditor_geometry::Point3;

    let corner = |index: usize| {
        let [x, y, z] = corners[index];
        Point3::new(x, y, z)
    };

    let mut entities = Entities::default();

    let vertices: Vec<usize> = (0..corners.len())
        .map(|index| {
            let at = entities.point(corner(index));
            entities.add(format!("VERTEX_POINT('',#{at})"))
        })
        .collect();
    let mut edges = std::collections::BTreeMap::new();
    let mut faces = Vec::new();

    for (face, loop_corners) in loops.iter().enumerate() {
        let mut uses = Vec::new();

        for (index, from) in loop_corners.iter().enumerate() {
            let to = loop_corners[(index + 1) % loop_corners.len()];
            let key = (*from.min(&to), *from.max(&to));
            let edge = match edges.get(&key) {
                Some(edge) => *edge,

                None => {
                    let curve = curve_of(key, &mut entities).unwrap_or_else(|| {
                        let (start, end) = (corner(key.0), corner(key.1));
                        let origin = entities.point(start);

                        let along = entities.direction((end - start).normalize());
                        let vector = entities.add(format!("VECTOR('',#{along},1.)"));
                        entities.add(format!("LINE('',#{origin},#{vector})"))
                    });
                    let edge = entities.add(format!(
                        "EDGE_CURVE('',#{},#{},#{curve},.T.)",
                        vertices[key.0], vertices[key.1]
                    ));

                    edges.insert(key, edge);
                    edge
                }
            };
            let forward = if *from < to { ".T." } else { ".F." };

            uses.push(format!(
                "#{}",
                entities.add(format!("ORIENTED_EDGE('',*,*,#{edge},{forward})"))
            ));
        }

        let edge_loop = entities.add(format!("EDGE_LOOP('',({}))", uses.join(",")));
        let bound = entities.add(format!("FACE_OUTER_BOUND('',#{edge_loop},.T.)"));
        let surface = curved(face, &mut entities).unwrap_or_else(|| {
            let points: Vec<Point3> = loop_corners.iter().map(|index| corner(*index)).collect();
            let origin = entities.point(points[0]);
            let axis = entities.direction(
                (points[1] - points[0])
                    .cross(points[2] - points[1])
                    .normalize(),
            );
            let reference = entities.direction((points[1] - points[0]).normalize());
            let placement = entities.add(format!(
                "AXIS2_PLACEMENT_3D('',#{origin},#{axis},#{reference})"
            ));
            entities.add(format!("PLANE('',#{placement})"))
        });

        faces.push(format!(
            "#{}",
            entities.add(format!("ADVANCED_FACE('',(#{bound}),#{surface},.T.)"))
        ));
    }

    let shell = entities.add(format!("CLOSED_SHELL('',({}))", faces.join(",")));
    let brep = entities.add(format!("MANIFOLD_SOLID_BREP('solid',#{shell})")) as u64;
    let text = with_precision(
        &entities.text(),
        "ADVANCED_BREP_SHAPE_REPRESENTATION",
        brep,
        "1.E-2",
    );
    (text, brep)
}

fn bezier_patch(entities: &mut Entities, net: &[Vec<[f64; 3]>]) -> usize {
    let rows: Vec<String> = net
        .iter()
        .map(|row| {
            let points: Vec<String> = row
                .iter()
                .map(|[x, y, z]| {
                    format!(
                        "#{}",
                        entities.point(caditor_geometry::Point3::new(*x, *y, *z))
                    )
                })
                .collect();
            format!("({})", points.join(","))
        })
        .collect();
    let (u_order, v_order) = (net.len(), net[0].len());
    entities.add(format!(
        "B_SPLINE_SURFACE_WITH_KNOTS('',{},{},({}),.UNSPECIFIED.,.F.,.F.,.F.,({u_order},{u_order}),\
         ({v_order},{v_order}),(0.,1.),(0.,1.),.UNSPECIFIED.)",
        u_order - 1,
        v_order - 1,
        rows.join(",")
    ))
}

const SPLIT_TOP_LOOPS: [&[usize]; 7] = [
    &[0, 3, 2, 1],
    &[0, 1, 6, 5, 4],
    &[1, 2, 7, 6],
    &[2, 3, 9, 8, 7],
    &[3, 0, 4, 9],
    &[4, 5, 8, 9],
    &[5, 6, 7, 8],
];

fn split_top_corners(lean: f64) -> [[f64; 3]; 10] {
    [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
        [0.0, 0.0, 10.0],
        [5.0 + lean, 0.0, 10.0],
        [10.0, 0.0, 10.0],
        [10.0, 10.0, 10.0],
        [5.0 - lean, 10.0, 10.0],
        [0.0, 10.0, 10.0],
    ]
}

fn has_spline_faces(solid: &caditor_kernel::Solid) -> bool {
    solid
        .faces()
        .any(|(_, face)| matches!(face.surface(), caditor_kernel::Surface::BSpline(_)))
}

#[test]
fn a_spline_tangent_to_its_neighbour_micrometres_off_is_bent_onto_it() {
    let gap = 4e-6;
    let (text, brep) = polyhedron(
        &split_top_corners(0.0),
        &SPLIT_TOP_LOOPS,
        |face, entities| match face {
            5 => Some(bezier_patch(
                entities,
                &[
                    vec![[0.0, 0.0, 10.0], [0.0, 5.0, 10.0], [0.0, 10.0, 10.0]],
                    vec![[5.0, 0.0, 10.0], [5.0, 5.0, 10.0], [5.0, 10.0, 10.0]],
                ],
            )),
            6 => Some(bezier_patch(
                entities,
                &[
                    vec![
                        [5.0, 0.0, 10.0],
                        [5.0, 5.0, 10.0 + 2.0 * gap],
                        [5.0, 10.0, 10.0],
                    ],
                    vec![[10.0, 0.0, 10.0], [10.0, 5.0, 10.0], [10.0, 10.0, 10.0]],
                ],
            )),
            _ => None,
        },
        |_, _| None,
    );

    let exact = built_with(&text, brep, super::topology::Healing::Exact);
    let bent = built_with(&text, brep, super::topology::Healing::Bent).unwrap();
    let model = read_step(&text).unwrap();

    assert!(exact.is_err());

    let bending = bent.bent.unwrap();

    assert!(bending.faces >= 1);
    assert!(
        bending.farthest >= 0.9 * gap && bending.farthest <= 1.1 * gap,
        "{bending:?}"
    );

    assert_volume(&bent.solid, 1000.0);

    assert!(
        has_spline_faces(&model.solids[0].solid),
        "{:?}",
        model.notes
    );

    assert_volume(&model.solids[0].solid, 1000.0);
}

#[test]
fn an_edge_along_a_spline_line_with_its_neighbours_feet_just_past_it_within_the_precision_bounds_it()
 {
    let gap = 4e-6;
    let lean = 1e-4;

    let (text, brep) = polyhedron(
        &split_top_corners(lean),
        &SPLIT_TOP_LOOPS,
        |face, entities| match face {
            5 => Some(bezier_patch(
                entities,
                &[
                    vec![[0.0, 0.0, 10.0], [0.0, 5.0, 10.0], [0.0, 10.0, 10.0]],
                    vec![[6.0, 0.0, 10.0], [6.0, 5.0, 10.0], [6.0, 10.0, 10.0]],
                ],
            )),
            6 => Some(bezier_patch(
                entities,
                &[
                    vec![
                        [4.0, 0.0, 10.0],
                        [4.0, 5.0, 10.0 + 2.0 * gap],
                        [4.0, 10.0, 10.0],
                    ],
                    vec![[10.0, 0.0, 10.0], [10.0, 5.0, 10.0], [10.0, 10.0, 10.0]],
                ],
            )),
            _ => None,
        },
        |_, _| None,
    );

    let bent = built_with(&text, brep, super::topology::Healing::Bent).unwrap();

    assert!(bent.bent.unwrap().faces >= 1);

    assert_volume(&bent.solid, 1000.0);
}

#[test]
fn a_spline_notched_into_an_l_shaped_face_is_bent_onto_it_and_the_l_keeps_its_shape() {
    const CORNERS: [[f64; 3]; 11] = [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
        [0.0, 0.0, 10.0],
        [10.0, 0.0, 10.0],
        [10.0, 5.0, 10.0],
        [10.0, 10.0, 10.0],
        [5.0, 10.0, 10.0],
        [0.0, 10.0, 10.0],
        [5.0, 5.0, 10.0],
    ];
    const LOOPS: [&[usize]; 7] = [
        &[0, 3, 2, 1],
        &[0, 1, 5, 4],
        &[1, 2, 7, 6, 5],
        &[2, 3, 9, 8, 7],
        &[3, 0, 4, 9],
        &[4, 5, 6, 10, 8, 9],
        &[10, 6, 7, 8],
    ];

    let lift = 8e-6;
    let (text, brep) = polyhedron(
        &CORNERS,
        &LOOPS,
        |face, entities| match face {
            5 => Some(bezier_patch(
                entities,
                &[
                    vec![[0.0, 0.0, 10.0], [0.0, 10.0, 10.0]],
                    vec![[10.0, 0.0, 10.0], [10.0, 10.0, 10.0]],
                ],
            )),
            6 => Some(bezier_patch(
                entities,
                &[
                    vec![[5.0, 5.0, 10.0], [5.0, 7.5, 10.0 + lift], [5.0, 10.0, 10.0]],
                    vec![[7.5, 5.0, 10.0 + lift], [7.5, 7.5, 10.0], [7.5, 10.0, 10.0]],
                    vec![[10.0, 5.0, 10.0], [10.0, 7.5, 10.0], [10.0, 10.0, 10.0]],
                ],
            )),
            _ => None,
        },
        |_, _| None,
    );

    let bent = built_with(&text, brep, super::topology::Healing::Bent).unwrap();

    assert!(bent.bent.unwrap().faces >= 1);

    assert_volume(&bent.solid, 1000.0);
}

#[test]
fn a_side_of_a_spline_closed_around_is_bent_onto_the_plane_it_meets() {
    use caditor_geometry::Point3;

    let radius = 5.0;
    let bow = 0.003;
    let height = 10.0;
    let lean = radius * std::f64::consts::FRAC_1_SQRT_2;

    let corners = [
        [0.0, 0.0, 0.0],
        [lean, lean, 0.0],
        [-lean, lean, 0.0],
        [0.0, 0.0, height],
        [lean, lean, height],
        [-lean, lean, height],
    ];
    let loops: [&[usize]; 5] = [
        &[0, 2, 1],
        &[3, 4, 5],
        &[0, 1, 4, 3],
        &[0, 3, 5, 2],
        &[1, 2, 5, 4],
    ];

    let (text, brep) = polyhedron(
        &corners,
        &loops,
        |face, entities| {
            (face == 4).then(|| {
                let ring: [(f64, f64, f64); 9] = [
                    (1.0, 0.0, 1.0),
                    (1.0, 1.0, std::f64::consts::FRAC_1_SQRT_2),
                    (0.0, 1.0, 1.0),
                    (-1.0, 1.0, std::f64::consts::FRAC_1_SQRT_2),
                    (-1.0, 0.0, 1.0),
                    (-1.0, -1.0, std::f64::consts::FRAC_1_SQRT_2),
                    (0.0, -1.0, 1.0),
                    (1.0, -1.0, std::f64::consts::FRAC_1_SQRT_2),
                    (1.0, 0.0, 1.0),
                ];
                let columns: Vec<String> = ring
                    .iter()
                    .enumerate()
                    .map(|(index, (x, y, _))| {
                        let top = if index == 2 {
                            height - 2.0 * bow
                        } else {
                            height
                        };
                        let low = entities.point(Point3::new(x * radius, y * radius, 0.0));
                        let high = entities.point(Point3::new(x * radius, y * radius, top));
                        format!("(#{low},#{high})")
                    })
                    .collect();
                let weights: Vec<String> = ring
                    .iter()
                    .map(|(_, _, weight)| format!("({weight:?},{weight:?})"))
                    .collect();
                entities.add(format!(
                    "(BOUNDED_SURFACE() B_SPLINE_SURFACE(2,1,({}),.UNSPECIFIED.,.F.,.F.,.F.) \
                     B_SPLINE_SURFACE_WITH_KNOTS((3,2,2,2,3),(2,2),(0.,0.25,0.5,0.75,1.),(0.,1.),\
                     .UNSPECIFIED.) GEOMETRIC_REPRESENTATION_ITEM() \
                     RATIONAL_B_SPLINE_SURFACE(({})) REPRESENTATION_ITEM('') SURFACE())",
                    columns.join(","),
                    weights.join(",")
                ))
            })
        },
        |key, entities| {
            let z = match key {
                (1, 2) => 0.0,
                (4, 5) => height,
                _ => return None,
            };
            let centre = entities.point(Point3::new(0.0, 0.0, z));
            let axis = entities.direction(caditor_geometry::Vector3::Z);
            let reference = entities.direction(caditor_geometry::Vector3::X);
            let placement = entities.add(format!(
                "AXIS2_PLACEMENT_3D('',#{centre},#{axis},#{reference})"
            ));
            Some(entities.add(format!("CIRCLE('',#{placement},{radius:?})")))
        },
    );

    let bent = built_with(&text, brep, super::topology::Healing::Bent).unwrap();

    assert_eq!(bent.bent.map(|bending| bending.faces), Some(1));
    assert!(has_spline_faces(&bent.solid));

    assert_volume(
        &bent.solid,
        std::f64::consts::FRAC_PI_4 * radius * radius * height,
    );
}

#[test]
fn vertices_sliding_past_each_other_along_a_near_tangency_keep_their_order_and_import_exact() {
    use caditor_geometry::{Point3, Vector3};

    let height = 10.0;
    let written_at = 0.0015;
    let root = 0.003;
    let normal_at = written_at + 0.001;
    let inset = 1.0 - root * root / 2.0;

    let on_plane = |side: f64, y: f64| {
        let (sin, cos) = (side * normal_at).sin_cos();

        let (x0, y0) = (inset * cos, inset * sin);
        [x0 + (y0 - y) * sin / cos, y]
    };
    let [far_x, far_y] = on_plane(-1.0, -5.0);
    let (arc_sin, arc_cos) = written_at.sin_cos();

    let outline = [
        [far_x, far_y],
        [arc_cos, -arc_sin],
        [arc_cos, arc_sin],
        [far_x, -far_y],
        [-5.0, 5.0],
        [-5.0, -5.0],
    ];
    let corners: Vec<[f64; 3]> = [0.0, height]
        .into_iter()
        .flat_map(|z| outline.iter().map(move |[x, y]| [*x, *y, z]))
        .collect();
    let walls: Vec<Vec<usize>> = (0..6)
        .map(|index| {
            let next = (index + 1) % 6;
            vec![index, next, next + 6, index + 6]
        })
        .collect();
    let mut loops: Vec<&[usize]> = vec![&[5, 4, 3, 2, 1, 0], &[10, 11, 6, 7, 8, 9]];

    loops.extend(walls.iter().map(Vec::as_slice));

    let area = outline
        .iter()
        .zip(outline.iter().cycle().skip(1))
        .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
        .sum::<f64>()
        / 2.0;
    let frame = |entities: &mut Entities, origin: Point3, axis: Vector3, reference: Vector3| {
        let origin = entities.point(origin);
        let axis = entities.direction(axis);
        let reference = entities.direction(reference);
        entities.add(format!(
            "AXIS2_PLACEMENT_3D('',#{origin},#{axis},#{reference})"
        ))
    };
    let (text, brep) = polyhedron(
        &corners,
        &loops,
        |face, entities| {
            let flat = |entities: &mut Entities, side: f64| {
                let (sin, cos) = (side * normal_at).sin_cos();

                let normal = Vector3::new(cos, sin, 0.0);
                let placement = frame(
                    entities,
                    Point3::new(inset * cos, inset * sin, 0.0),
                    normal,
                    Vector3::Z,
                );
                entities.add(format!("PLANE('',#{placement})"))
            };
            match face {
                2 => Some(flat(entities, -1.0)),

                3 => {
                    let placement = frame(entities, Point3::ZERO, Vector3::Z, Vector3::X);
                    Some(entities.add(format!("CYLINDRICAL_SURFACE('',#{placement},1.0)")))
                }

                4 => Some(flat(entities, 1.0)),
                _ => None,
            }
        },
        |key, entities| {
            let z = match key {
                (1, 2) => 0.0,
                (7, 8) => height,
                _ => return None,
            };
            let placement = frame(entities, Point3::new(0.0, 0.0, z), Vector3::Z, Vector3::X);
            Some(entities.add(format!("CIRCLE('',#{placement},1.0)")))
        },
    );

    let exact = built_with(&text, brep, super::topology::Healing::Exact).unwrap();

    assert!(
        exact
            .solid
            .faces()
            .any(|(_, face)| matches!(face.surface(), caditor_kernel::Surface::Cylinder(_)))
    );

    assert_volume(&exact.solid, area * height);
}

#[test]
fn a_corner_written_off_its_faces_onto_the_next_corner_is_merged_with_it_and_imports_exact() {
    use caditor_geometry::{Point3, Vector3};

    let corners = [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 5.0, 0.0],
        [20.0, 5.0, 0.0],
        [20.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
        [0.0, 0.0, 10.0],
        [10.0, 0.0, 10.0],
        [10.0, 5.0, 10.0],
        [10.0, 5.005, 10.0],
        [10.0, 10.0, 10.0],
        [0.0, 10.0, 10.0],
    ];
    let loops: [&[usize]; 8] = [
        &[0, 5, 4, 3, 2, 1],
        &[6, 7, 8, 9, 10, 11],
        &[0, 1, 7, 6],
        &[0, 6, 11, 5],
        &[5, 11, 10, 4],
        &[1, 2, 8, 7],
        &[3, 4, 10, 9],
        &[2, 3, 9, 8],
    ];
    let step = loops.len() - 1;

    let (text, brep) = polyhedron(
        &corners,
        &loops,
        |face, entities| {
            (face == step).then(|| {
                let origin = entities.point(Point3::new(10.0, 5.0, 0.0));
                let axis = entities.direction(-Vector3::Y);
                let reference = entities.direction(Vector3::X);
                let placement = entities.add(format!(
                    "AXIS2_PLACEMENT_3D('',#{origin},#{axis},#{reference})"
                ));
                entities.add(format!("PLANE('',#{placement})"))
            })
        },
        |_, _| None,
    );

    let exact = built_with(&text, brep, super::topology::Healing::Exact).unwrap();
    let model = read_step(&text).unwrap();

    assert_eq!(exact.solid.faces().count(), 8);
    assert_eq!(exact.solid.vertices().count(), 11);
    assert!(model.notes.iter().all(|note| !note.contains("facets")));

    assert_volume(&exact.solid, 1250.0);
    assert_volume(&model.solids[0].solid, 1250.0);
}

fn without_declared_precision(text: &str) -> String {
    let declaration = text.find("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT(").unwrap();
    let end = declaration + text[declaration..].find("))").unwrap() + 2;
    format!("{}{}", &text[..declaration], text[end..].trim_start())
}

#[test]
fn a_cylinder_seam_with_a_vertex_micrometres_off_imports_exact_when_no_precision_is_declared() {
    let solid = fixtures::plate_with_hole();
    let text = without_declared_precision(&written("Plate", &solid));
    let circle_edge = text
        .lines()
        .filter(|line| line.contains("=EDGE_CURVE("))
        .find(|line| {
            let id = line.split_once('=').unwrap().0;
            let curve = arguments(&text, id)[3];
            text.lines()
                .any(|line| line.starts_with(&format!("{curve}=CIRCLE(")))
        })
        .unwrap();

    let vertex = arguments(&text, circle_edge.split_once('=').unwrap().0)[1].to_owned();
    let point = arguments(&text, &vertex)[1].to_owned();

    let brep: u64 = text
        .lines()
        .find(|line| line.contains("=MANIFOLD_SOLID_BREP("))
        .and_then(|line| line.split_once('='))
        .and_then(|(id, _)| id.trim_start_matches('#').parse().ok())
        .unwrap();

    let off = with_point_moved(&text, &point, [3e-6, 3e-6, 0.0]);
    let model = read_step(&off).unwrap();
    let healed = built_with(&off, brep, super::topology::Healing::Exact).unwrap();

    assert_eq!(model.solids.len(), 1);
    assert!(healed.healed >= 1);

    assert_volume(&model.solids[0].solid, fixtures::volume(&solid));

    assert!(
        model.solids[0]
            .solid
            .faces()
            .any(|(_, face)| matches!(face.surface(), caditor_kernel::Surface::Cylinder(_))),
        "{:?}",
        model.notes
    );
}

#[test]
fn every_file_of_a_corpus_is_read_and_reported() {
    let Some(directory) = std::env::var_os("STEP_CORPUS") else {
        return;
    };
    let mut paths: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();

    paths.sort();

    let only = std::env::var("STEP_CORPUS_ONLY").unwrap_or_default();

    for path in paths {
        if !path.to_string_lossy().contains(&only) {
            continue;
        }

        let bytes = std::fs::read(&path).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        let start = std::time::Instant::now();
        let result = read_step_copies(&text);
        let elapsed = start.elapsed().as_secs_f64();
        match result {
            Ok(model) => {
                let mut volumes: Vec<f64> = model
                    .copies
                    .iter()
                    .map(|copy| fixtures::volume(&copy.solid) * copy.placement.scale().powi(3))
                    .collect();

                volumes.sort_by(|a, b| b.total_cmp(a));
                println!(
                    "OK {} copies={} {:.2}s total={:.4} {:?}",
                    path.display(),
                    model.copies.len(),
                    elapsed,
                    volumes.iter().sum::<f64>(),
                    volumes
                        .iter()
                        .take(12)
                        .map(|volume| (volume * 1e4).round() / 1e4)
                        .collect::<Vec<_>>()
                );

                for note in &model.notes {
                    println!("    note: {note}");
                }

                if std::env::var_os("STEP_CORPUS_BODIES").is_some() {
                    let mut seen = std::collections::BTreeSet::new();

                    for copy in &model.copies {
                        if seen.insert(std::sync::Arc::as_ptr(&copy.solid) as usize) {
                            println!(
                                "    body: {} faces={} volume={:.6}",
                                copy.name,
                                copy.solid.faces().count(),
                                fixtures::volume(&copy.solid)
                            );
                        }
                    }
                }
            }

            Err(error) => println!("ERR {} {:.2}s: {error}", path.display(), elapsed),
        }
    }
}

fn s_curved_block() -> caditor_kernel::Solid {
    use caditor_geometry::{Plane, Point2};
    use caditor_kernel::ProfileCurve;

    let curves = [
        ProfileCurve::line(1, Point2::new(0.0, 0.0), Point2::new(10.0, 0.0)),
        ProfileCurve::line(2, Point2::new(10.0, 0.0), Point2::new(10.0, 6.0)),
        ProfileCurve::arc(
            3,
            Point2::new(6.0, 6.0),
            Point2::new(10.0, 6.0),
            Point2::new(6.0, 10.0),
        ),
        ProfileCurve::arc(
            4,
            Point2::new(6.0, 12.0),
            Point2::new(4.0, 12.0),
            Point2::new(6.0, 10.0),
        ),
        ProfileCurve::line(5, Point2::new(4.0, 12.0), Point2::new(0.0, 12.0)),
        ProfileCurve::line(6, Point2::new(0.0, 12.0), Point2::new(0.0, 0.0)),
    ];
    fixtures::swept(Plane::XY, &curves, 10.0)
}

fn filleted_shaft() -> caditor_kernel::Solid {
    use caditor_geometry::{Plane, Point2, Vector2};
    use caditor_kernel::{AngularExtent, Axis2, Profile, ProfileCurve, Selection, revolve};

    let curves = [
        ProfileCurve::line(1, Point2::new(0.0, 0.0), Point2::new(20.0, 0.0)),
        ProfileCurve::line(2, Point2::new(20.0, 0.0), Point2::new(20.0, 4.0)),
        ProfileCurve::line(3, Point2::new(20.0, 4.0), Point2::new(9.0, 4.0)),
        ProfileCurve::arc(
            4,
            Point2::new(9.0, 6.0),
            Point2::new(7.0, 6.0),
            Point2::new(9.0, 4.0),
        ),
        ProfileCurve::line(5, Point2::new(7.0, 6.0), Point2::new(7.0, 20.0)),
        ProfileCurve::line(6, Point2::new(7.0, 20.0), Point2::new(0.0, 20.0)),
        ProfileCurve::line(7, Point2::new(0.0, 20.0), Point2::new(0.0, 0.0)),
    ];
    let profile = Profile::new(&curves).unwrap();
    let regions = profile.select(&Selection::EvenDepth).unwrap();
    let axis = Axis2::new(Point2::ZERO, Vector2::Y).unwrap();
    revolve(&Plane::XZ, &regions, axis, AngularExtent::full(), 1).unwrap()
}

fn with_surface_placed(text: &str, surface: [&str; 2], shift: [f64; 3]) -> String {
    let line = text
        .lines()
        .find(|line| surface.iter().all(|part| line.contains(part)))
        .unwrap_or_else(|| panic!("{surface:?}"));
    let placement = arguments(text, line.split_once('=').unwrap().0)[1];
    let at = arguments(text, placement);
    let mut origin = coordinates(text, at[1]);

    for (coordinate, by) in origin.iter_mut().zip(shift) {
        *coordinate += by;
    }

    let moved = line.replacen(&format!("{placement},"), "#90001,", 1);
    text.replacen(line, &moved, 1).replacen(
        "ENDSEC;\nEND-ISO",
        &format!(
            "#90000=CARTESIAN_POINT('',({:?},{:?},{:?}));\n\
             #90001=AXIS2_PLACEMENT_3D('',#90000,{},{});\nENDSEC;\nEND-ISO",
            origin[0], origin[1], origin[2], at[2], at[3]
        ),
        1,
    )
}

#[test]
fn a_cylinder_just_off_the_cylinder_it_is_tangent_to_is_moved_onto_it_and_imports_exact() {
    let gap = 3e-6;
    let solid = s_curved_block();
    let text = written("Cam", &solid);

    let off = with_surface_placed(
        &text,
        ["=CYLINDRICAL_SURFACE('',", ",2.0);"],
        [0.0, gap, 0.0],
    );
    let declared = off.replacen("LENGTH_MEASURE(1.E-6)", "LENGTH_MEASURE(1.E-2)", 1);

    let plain = read_step(&off).unwrap_err().to_string();
    let model = sample(&declared);
    let read = &model.solids[0].solid;
    let small = read
        .faces()
        .find_map(|(_, face)| match face.surface() {
            caditor_kernel::Surface::Cylinder(cylinder) if cylinder.radius() < 3.0 => {
                Some(*cylinder)
            }

            _ => None,
        })
        .unwrap();

    assert!(declared.contains("=CYLINDRICAL_SURFACE('',#90001,2.0);"));
    assert!(plain.contains("could not be rebuilt"), "{plain}");
    assert_eq!(model.solids.len(), 1);
    assert_eq!(
        model.notes,
        [
            "In “Cam”, 1 curved face was moved by up to 0.000003 mm to meet its neighbours \
          exactly, within the file's precision of 0.01 mm."
        ]
    );
    assert!((small.radius() - 2.0).abs() < 1e-9, "{small:?}");
    assert!(
        small
            .frame()
            .origin()
            .truncate()
            .distance(caditor_geometry::Point2::new(6.0, 12.0))
            < 1e-9,
        "{small:?}"
    );
    assert_eq!(read.faces().count(), solid.faces().count());

    assert_volume(read, fixtures::volume(&solid));
}

#[test]
fn a_fillet_whose_axis_is_a_hair_off_the_shaft_s_is_moved_onto_it_and_imports_exact() {
    let gap = 2e-6;
    let solid = filleted_shaft();
    let text = written("Shaft", &solid);

    let off = with_surface_placed(&text, ["=TOROIDAL_SURFACE('',", ""], [gap, 0.0, 0.0]);
    let declared = off.replacen("LENGTH_MEASURE(1.E-6)", "LENGTH_MEASURE(1.E-2)", 1);

    let plain = read_step(&off).unwrap_err().to_string();
    let model = sample(&declared);
    let read = &model.solids[0].solid;

    assert!(declared.contains("=TOROIDAL_SURFACE('',#90001,"));
    assert_eq!(round_axes(read), [0.0; 3]);
    assert!(plain.contains("could not be rebuilt"), "{plain}");
    assert_eq!(model.solids.len(), 1);
    assert_eq!(
        model.notes,
        [
            "In “Shaft”, 1 curved face was moved by up to 0.000002 mm to meet its neighbours \
          exactly, within the file's precision of 0.01 mm."
        ]
    );
    assert_eq!(read.faces().count(), solid.faces().count());

    assert_volume(read, fixtures::volume(&solid));
}

fn round_axes(solid: &caditor_kernel::Solid) -> Vec<f64> {
    solid
        .faces()
        .filter_map(|(_, face)| match face.surface() {
            caditor_kernel::Surface::Cylinder(cylinder) => Some(*cylinder.frame()),
            caditor_kernel::Surface::Torus(torus) => Some(*torus.frame()),
            _ => None,
        })
        .map(|frame| {
            let off_axis = frame.origin().truncate().length();
            if off_axis < 1e-9 { 0.0 } else { off_axis }
        })
        .collect()
}

fn with_point_moved(text: &str, point: &str, shift: [f64; 3]) -> String {
    let line = text
        .lines()
        .find(|line| line.starts_with(&format!("{point}=CARTESIAN_POINT(")))
        .unwrap();
    let mut at = coordinates(text, point);

    for (coordinate, by) in at.iter_mut().zip(shift) {
        *coordinate += by;
    }
    text.replacen(
        line,
        &format!(
            "{point}=CARTESIAN_POINT('',({:?},{:?},{:?}));",
            at[0], at[1], at[2]
        ),
        1,
    )
}

#[test]
fn a_shaft_written_a_hair_off_its_fillet_is_moved_onto_it_and_its_seam_follows() {
    let gap = 2e-6;
    let solid = filleted_shaft();
    let text = written("Shaft", &solid);
    let id_of = |line: &str| line.split_once('=').unwrap().0.to_owned();
    let shaft = text
        .lines()
        .find(|line| line.contains("=CYLINDRICAL_SURFACE('',") && line.ends_with(",7.0);"))
        .unwrap();

    let placement = arguments(&text, &id_of(shaft))[1].to_owned();
    let shaft_origin = arguments(&text, &placement)[1].to_owned();
    let seam = text
        .lines()
        .find(|line| {
            line.contains("=LINE('',") && {
                let start = coordinates(&text, arguments(&text, &id_of(line))[1]);
                start[0] == 7.0 && start[2] == 6.0
            }
        })
        .unwrap();
    let seam_start = arguments(&text, &id_of(seam))[1].to_owned();
    let top_corner = text
        .lines()
        .find(|line| line.contains("=CARTESIAN_POINT('',(7.0,") && line.ends_with(",20.0));"))
        .map(id_of)
        .unwrap();
    let shift = [gap, 0.0, 0.0];
    let moved_seam = seam.replacen(&format!("{seam_start},"), "#90000,", 1);

    let off = with_point_moved(
        &with_point_moved(&text, &shaft_origin, shift),
        &top_corner,
        shift,
    )
    .replacen(seam, &moved_seam, 1)
    .replacen(
        "ENDSEC;
END-ISO",
        &format!(
            "#90000=CARTESIAN_POINT('',({:?},0.0,6.0));
ENDSEC;
END-ISO",
            7.0 + gap
        ),
        1,
    );
    let declared = off.replacen("LENGTH_MEASURE(1.E-6)", "LENGTH_MEASURE(1.E-2)", 1);

    let plain = read_step(&off).unwrap_err().to_string();
    let model = sample(&declared);
    let read = &model.solids[0].solid;

    assert!(declared.contains(&moved_seam));
    assert!(plain.contains("could not be rebuilt"), "{plain}");
    assert_eq!(model.solids.len(), 1);
    assert_eq!(
        model.notes,
        [
            "In “Shaft”, 1 curved face was moved by up to 0.000002 mm to meet its neighbours \
          exactly, within the file's precision of 0.01 mm."
        ]
    );
    assert_eq!(round_axes(read), [0.0; 3]);
    assert_eq!(read.faces().count(), solid.faces().count());

    assert_volume(read, fixtures::volume(&solid));
}

fn split_round_end() -> caditor_kernel::Solid {
    use caditor_geometry::{Plane, Point2};
    use caditor_kernel::ProfileCurve;

    let curves = [
        ProfileCurve::arc(
            1,
            Point2::new(10.0, 2.0),
            Point2::new(8.0, 2.0),
            Point2::new(10.0, 0.0),
        ),
        ProfileCurve::arc(
            2,
            Point2::new(10.0, 10.0),
            Point2::new(10.0, 0.0),
            Point2::new(20.0, 10.0),
        ),
        ProfileCurve::arc(
            3,
            Point2::new(10.0, 10.0),
            Point2::new(20.0, 10.0),
            Point2::new(10.0, 20.0),
        ),
        ProfileCurve::arc(
            4,
            Point2::new(10.0, 18.0),
            Point2::new(10.0, 20.0),
            Point2::new(8.0, 18.0),
        ),
        ProfileCurve::line(5, Point2::new(8.0, 18.0), Point2::new(8.0, 2.0)),
    ];
    fixtures::swept(Plane::XY, &curves, 5.0)
}

#[test]
fn halves_of_a_split_cylinder_apart_each_held_by_its_own_fillet_are_bent_to_meet() {
    let gap = 9.6e-6;
    let solid = split_round_end();
    let text = written("Pulley", &solid);

    let off = with_surface_placed(
        &text,
        ["=CYLINDRICAL_SURFACE('',", ",10.0);"],
        [gap, 0.0, 0.0],
    );
    let declared = off.replacen("LENGTH_MEASURE(1.E-6)", "LENGTH_MEASURE(1.E-2)", 1);

    let model = sample(&declared);
    let read = &model.solids[0].solid;

    assert!(declared.contains("=CYLINDRICAL_SURFACE('',#90001,10.0);"));
    assert_eq!(
        model.notes,
        [
            "In “Pulley”, 1 curved face was bent by up to 0.0000096 mm so that they meet their \
             neighbours exactly, within the file's precision of 0.01 mm."
        ]
    );
    assert_eq!(read.faces().count(), solid.faces().count());
    assert!(has_spline_faces(read));

    assert_volume(read, fixtures::volume(&solid));
}

#[test]
fn splines_crossing_along_their_sides_micrometres_apart_are_bent_to_meet() {
    let gap = 5e-6;
    let ridge = |y: f64| 10.0 + 0.025 * y;
    let mut corners = split_top_corners(0.0);

    corners[5][2] = ridge(0.0);
    corners[8][2] = ridge(10.0);

    let (text, brep) = polyhedron(
        &corners,
        &SPLIT_TOP_LOOPS,
        |face, entities| match face {
            5 => Some(bezier_patch(
                entities,
                &[
                    vec![[0.0, 0.0, 10.0], [0.0, 10.0, 10.0]],
                    vec![[5.0, 0.0, ridge(0.0)], [5.0, 10.0, ridge(10.0)]],
                ],
            )),
            6 => Some(bezier_patch(
                entities,
                &[
                    vec![
                        [5.0, 0.0, ridge(0.0)],
                        [5.0, 5.0, ridge(5.0) + 2.0 * gap],
                        [5.0, 10.0, ridge(10.0)],
                    ],
                    vec![[10.0, 0.0, 10.0], [10.0, 5.0, 10.0], [10.0, 10.0, 10.0]],
                ],
            )),
            _ => None,
        },
        |_, _| None,
    );

    let bent = built_with(&text, brep, super::topology::Healing::Bent).unwrap();
    let model = sample(&text);

    let bending = bent.bent.unwrap();

    assert!(bending.faces >= 1, "{bending:?}");
    assert!(bending.farthest <= 1.1 * gap, "{bending:?}");
    assert!(
        has_spline_faces(&model.solids[0].solid),
        "{:?}",
        model.notes
    );

    assert_volume(&bent.solid, 1006.25);
    assert_volume(&model.solids[0].solid, 1006.25);
}
