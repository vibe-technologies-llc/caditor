use std::{
    collections::BTreeMap,
    f64::consts::PI,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use caditor_document::{CancelToken, ModelProperties, ThreadSide};
use caditor_geometry::{Aabb2, Plane, Point2, Point3, Vector2, Vector3};
use caditor_kernel::{FaceId, LinearExtent, Profile, ProfileCurve, Selection, Solid, extrude};
use caditor_sketch::{Sketch, TextAlign};
use tempfile::TempDir;

use super::{
    stl::{FACET_LENGTH, HEADER_LENGTH},
    three_mf::{CONTENT_TYPES_PATH, Coordinate, MODEL_PATH, RELATIONSHIPS_PATH, THUMBNAIL_PATH},
    zip::{CENTRAL_HEADER_SIGNATURE, DEFLATED, END_SIGNATURE, LOCAL_HEADER_SIGNATURE, STORED},
    *,
};

fn extruded(curves: &[ProfileCurve], height: f64) -> Solid {
    let regions = Profile::new(curves)
        .unwrap()
        .select(&Selection::EvenDepth)
        .unwrap();
    extrude(
        &Plane::XY,
        &regions,
        LinearExtent::one_side(height).unwrap(),
        1,
    )
    .unwrap()
}

fn block() -> Solid {
    let corners = [
        Point2::new(0.0, 0.0),
        Point2::new(40.0, 0.0),
        Point2::new(40.0, 20.0),
        Point2::new(0.0, 20.0),
    ];
    let lines: Vec<ProfileCurve> = (0..4)
        .map(|index| {
            ProfileCurve::line(
                index,
                corners[index as usize],
                corners[(index as usize + 1) % 4],
            )
        })
        .collect();
    extruded(&lines, 10.0)
}

fn pin() -> Solid {
    extruded(
        &[ProfileCurve::circle(1, Point2::new(100.0, 0.0), 5.0)],
        20.0,
    )
}

fn pin_volume() -> f64 {
    PI * 5.0 * 5.0 * 20.0
}

fn mesh_of(solid: &Solid, resolution: MeshResolution) -> MeshBody<'_> {
    MeshBody::tessellate(
        &ExportBody {
            name: "body",
            solid,
            look: None,
            group: None,
            threads: &[],
            faces: &[],
        },
        &resolution.tolerance([solid]),
        &CancelToken::never(),
    )
    .unwrap()
}

fn read_u16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn read_f32s(bytes: &[u8], at: usize) -> [f64; 3] {
    [0, 1, 2].map(|index| {
        f64::from(f32::from_le_bytes(
            bytes[at + 4 * index..at + 4 * index + 4]
                .try_into()
                .unwrap(),
        ))
    })
}

fn stl_facets(bytes: &[u8]) -> Vec<[Point3; 3]> {
    let count = read_u32(bytes, HEADER_LENGTH) as usize;

    assert_eq!(bytes.len(), HEADER_LENGTH + 4 + count * FACET_LENGTH);
    (0..count)
        .map(|index| {
            let start = HEADER_LENGTH + 4 + index * FACET_LENGTH;
            [1, 2, 3].map(|corner| Point3::from_array(read_f32s(bytes, start + 12 * corner)))
        })
        .collect()
}

fn signed_volume(facets: &[[Point3; 3]]) -> f64 {
    facets
        .iter()
        .map(|[a, b, c]| a.dot(b.cross(*c)) / 6.0)
        .sum()
}

fn assert_closed(triangles: impl IntoIterator<Item = [u32; 3]>) {
    let mut directed = BTreeMap::new();

    for [a, b, c] in triangles {
        for edge in [(a, b), (b, c), (c, a)] {
            *directed.entry(edge).or_insert(0) += 1;
        }
    }

    for ((from, to), uses) in &directed {
        assert_eq!(*uses, 1, "edge {from}–{to} is used {uses} times one way");
        assert_eq!(
            directed.get(&(*to, *from)),
            Some(&1),
            "edge {from}–{to} has no partner"
        );
    }
}

fn welded(facets: &[[Point3; 3]]) -> Vec<[u32; 3]> {
    let mut indices = BTreeMap::new();
    facets
        .iter()
        .map(|facet| {
            facet.map(|corner| {
                let key = corner.to_array().map(f64::to_bits);
                let next = indices.len() as u32;
                *indices.entry(key).or_insert(next)
            })
        })
        .collect()
}

fn unzip(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let end = bytes.len() - 22;

    assert_eq!(read_u32(bytes, end), END_SIGNATURE);

    let count = read_u16(bytes, end + 10) as usize;

    assert_eq!(read_u16(bytes, end + 8) as usize, count);

    let mut central = read_u32(bytes, end + 16) as usize;

    assert_eq!(central + read_u32(bytes, end + 12) as usize, end);

    let mut entries = BTreeMap::new();

    for _ in 0..count {
        assert_eq!(read_u32(bytes, central), CENTRAL_HEADER_SIGNATURE);

        let method = read_u16(bytes, central + 10);
        let crc = read_u32(bytes, central + 16);
        let compressed = read_u32(bytes, central + 20) as usize;
        let size = read_u32(bytes, central + 24) as usize;
        let name_length = read_u16(bytes, central + 28) as usize;
        let local = read_u32(bytes, central + 42) as usize;
        let name =
            String::from_utf8(bytes[central + 46..central + 46 + name_length].to_vec()).unwrap();

        assert_eq!(read_u32(bytes, local), LOCAL_HEADER_SIGNATURE);
        assert_eq!(read_u16(bytes, local + 8), method);
        assert_eq!(read_u32(bytes, local + 14), crc);
        assert_eq!(read_u32(bytes, local + 18) as usize, compressed);
        assert_eq!(read_u32(bytes, local + 22) as usize, size);

        let data_start = local + 30 + name_length + read_u16(bytes, local + 28) as usize;
        let data = &bytes[data_start..data_start + compressed];
        let contents = match method {
            DEFLATED => miniz_oxide::inflate::decompress_to_vec(data).unwrap(),
            STORED => data.to_vec(),
            other => panic!("unexpected compression method {other}"),
        };

        assert_eq!(contents.len(), size);
        assert_eq!(crc32fast::hash(&contents), crc);

        entries.insert(name, contents);
        central += 46 + name_length;
    }
    entries
}

fn attribute(element: &str, name: &str) -> String {
    let start = element.find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
    let length = element[start..].find('"').unwrap();
    element[start..start + length].to_owned()
}

fn elements<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    xml.split(&format!("<{tag} "))
        .skip(1)
        .map(|rest| &rest[..rest.find('>').unwrap()])
        .map(|element| element.trim_end_matches('/'))
        .collect()
}

struct ModelObject {
    name: String,
    positions: Vec<Point3>,
    triangles: Vec<[u32; 3]>,
}

fn objects(xml: &str) -> Vec<ModelObject> {
    xml.split("<object ")
        .skip(1)
        .map(|object| {
            let header = format!(" {}", &object[..object.find('>').unwrap()]);
            let positions = elements(object, "vertex")
                .into_iter()
                .map(|vertex| {
                    let vertex = format!(" {vertex}");
                    Point3::new(
                        attribute(&vertex, "x").parse().unwrap(),
                        attribute(&vertex, "y").parse().unwrap(),
                        attribute(&vertex, "z").parse().unwrap(),
                    )
                })
                .collect();
            let triangles = elements(object, "triangle")
                .into_iter()
                .map(|triangle| {
                    let triangle = format!(" {triangle}");
                    ["v1", "v2", "v3"].map(|corner| attribute(&triangle, corner).parse().unwrap())
                })
                .collect();
            ModelObject {
                name: attribute(&header, "name"),
                positions,
                triangles,
            }
        })
        .collect()
}

#[test]
fn an_stl_holds_every_body_as_a_closed_outward_surface_in_millimetres() {
    let block = block();
    let pin = pin();

    let meshes = [
        mesh_of(&block, MeshResolution::Standard),
        mesh_of(&pin, MeshResolution::Standard),
    ];
    let mut bytes = Vec::new();

    stl::write_binary(&mut bytes, &meshes, None, &CancelToken::never()).unwrap();

    assert!(!bytes.starts_with(b"solid"));
    assert!(String::from_utf8_lossy(&bytes[..HEADER_LENGTH]).contains("millimetres"));

    let facets = stl_facets(&bytes);

    assert_eq!(
        facets.len(),
        meshes[0].triangles.len() + meshes[1].triangles.len()
    );

    assert_closed(welded(&facets));

    let volume = signed_volume(&facets);
    let expected = 40.0 * 20.0 * 10.0 + pin_volume();

    assert!(
        (volume - expected).abs() < 0.01 * expected,
        "volume {volume}"
    );

    let first = HEADER_LENGTH + 4;
    let normal = Point3::from_array(read_f32s(&bytes, first));
    let [a, b, c] = facets[0];

    assert!((normal - (b - a).cross(c - a).normalize()).length() < 1e-6);
}

fn far_block() -> Solid {
    let corners = [
        Point2::new(1_000_000.0, 2_000_000.0),
        Point2::new(1_000_040.0, 2_000_000.0),
        Point2::new(1_000_040.0, 2_000_020.0),
        Point2::new(1_000_000.0, 2_000_020.0),
    ];
    let lines: Vec<ProfileCurve> = (0..4)
        .map(|index| {
            ProfileCurve::line(
                index,
                corners[index as usize],
                corners[(index as usize + 1) % 4],
            )
        })
        .collect();
    extruded(&lines, 10.0)
}

fn text_stl_solids(text: &str) -> Vec<(String, Vec<[Point3; 3]>)> {
    let mut solids: Vec<(String, Vec<[Point3; 3]>)> = Vec::new();
    let mut corners = Vec::new();

    for line in text.lines() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("solid") => solids.push((words.collect::<Vec<_>>().join(" "), Vec::new())),

            Some("vertex") => {
                let values: Vec<f64> = words.map(|word| word.parse().unwrap()).collect();

                corners.push(Point3::new(values[0], values[1], values[2]));
            }

            Some("endloop") => {
                let facet: [Point3; 3] = std::mem::take(&mut corners).try_into().unwrap();

                solids.last_mut().unwrap().1.push(facet);
            }

            Some("endsolid") => {
                assert_eq!(
                    words.collect::<Vec<_>>().join(" "),
                    solids.last().unwrap().0
                );
            }

            _ => {}
        }
    }
    solids
}

#[test]
fn a_text_stl_keeps_each_body_as_a_named_solid_with_exact_coordinates() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("parts.stl");
    let far = far_block();
    let pin = pin();

    let bodies = [
        ExportBody {
            name: "Far block",
            solid: &far,
            look: None,
            group: None,
            threads: &[],
            faces: &[],
        },
        ExportBody {
            name: "Kühler\tpin",
            solid: &pin,
            look: None,
            group: None,
            threads: &[],
            faces: &[],
        },
    ];
    let options = MeshOptions {
        resolution: MeshResolution::Coarse,
        stl: StlEncoding::Text,
        ..MeshOptions::default()
    };

    let exported = export_bodies(
        &path,
        ExportFormat::Stl,
        &options,
        &bodies,
        &ModelProperties::default(),
        &CancelToken::never(),
    )
    .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let solids = text_stl_solids(&text);

    assert_eq!(exported.bodies, 2);
    assert_eq!(exported.moved, None);
    assert!(text.is_ascii());
    assert_eq!(
        solids
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["Far_block", "K_hler_pin"]
    );

    for (_, facets) in &solids {
        assert_closed(welded(facets));
    }

    assert_eq!(
        solids.iter().map(|(_, facets)| facets.len()).sum::<usize>(),
        exported.triangles.unwrap()
    );
    assert!(
        solids[0]
            .1
            .iter()
            .flatten()
            .any(|corner| *corner == Point3::new(1_000_040.0, 2_000_020.0, 10.0))
    );
    assert!((signed_volume(&solids[0].1) - 40.0 * 20.0 * 10.0).abs() < 1e-6);
}

#[test]
fn a_binary_stl_far_from_the_origin_is_moved_near_it_and_says_by_how_much() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("far.stl");
    let far = far_block();
    let near = block();
    let bodies = |solid| {
        [ExportBody {
            name: "Block",
            solid,
            look: None,
            group: None,
            threads: &[],
            faces: &[],
        }]
    };
    let export = |path: &Path, solid| {
        export_bodies(
            path,
            ExportFormat::Stl,
            &MeshOptions::default(),
            &bodies(solid),
            &ModelProperties::default(),
            &CancelToken::never(),
        )
        .unwrap()
    };

    let exported = export(&path, &far);
    let bytes = std::fs::read(&path).unwrap();
    let facets = stl_facets(&bytes);
    let header = String::from_utf8_lossy(&bytes[..HEADER_LENGTH]).into_owned();
    let unmoved = export(&dir.path().join("near.stl"), &near);

    assert_eq!(
        exported.moved,
        Some(Vector3::new(-1_000_020.0, -2_000_010.0, -5.0))
    );
    assert!(header.contains("moved by -1000020 -2000010 -5"), "{header}");
    assert!(
        facets
            .iter()
            .flatten()
            .any(|corner| *corner == Point3::new(20.0, 10.0, 5.0))
    );
    assert!(
        facets
            .iter()
            .flatten()
            .all(|corner| corner.abs().max_element() <= 20.0)
    );
    assert!((signed_volume(&facets) - 40.0 * 20.0 * 10.0).abs() < 1e-6);
    assert_eq!(unmoved.moved, None);
}

#[test]
fn a_3mf_thumbnail_is_a_png_the_package_relationships_point_to() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("part.3mf");
    let block = block();
    let bodies = [ExportBody {
        name: "Block",
        solid: &block,
        look: None,
        group: None,
        threads: &[],
        faces: &[],
    }];
    let pixels: Vec<u8> = (0..4 * 3)
        .flat_map(|index| [index * 20, 40, 200, 255])
        .collect();
    let options = MeshOptions {
        thumbnail: Some(RgbaImage {
            width: 4,
            height: 3,
            pixels: &pixels,
        }),
        ..MeshOptions::default()
    };

    export_bodies(
        &path,
        ExportFormat::ThreeMf,
        &options,
        &bodies,
        &ModelProperties::default(),
        &CancelToken::never(),
    )
    .unwrap();

    let entries = unzip(&std::fs::read(&path).unwrap());
    let plain = unzip(
        &three_mf::encode(
            &[mesh_of(&block, MeshResolution::Coarse)],
            &ModelProperties::default(),
        )
        .unwrap(),
    );
    let relationships = String::from_utf8(entries[RELATIONSHIPS_PATH].clone()).unwrap();
    let types = String::from_utf8(entries[CONTENT_TYPES_PATH].clone()).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(entries[THUMBNAIL_PATH].clone()))
        .read_info()
        .unwrap();

    let mut decoded = vec![0; reader.output_buffer_size().unwrap()];

    let frame = reader.next_frame(&mut decoded).unwrap();

    assert_eq!(
        entries.keys().collect::<Vec<_>>(),
        [
            MODEL_PATH,
            THUMBNAIL_PATH,
            CONTENT_TYPES_PATH,
            RELATIONSHIPS_PATH
        ]
    );
    assert!(relationships.contains(
        r#"<Relationship Target="/Metadata/thumbnail.png" Id="rel1" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail"/>"#
    ));
    assert!(types.contains(r#"<Default Extension="png" ContentType="image/png"/>"#));
    assert_eq!((frame.width, frame.height), (4, 3));
    assert_eq!(&decoded[..frame.buffer_size()], pixels.as_slice());
    assert!(!plain.contains_key(THUMBNAIL_PATH));
    assert!(
        !String::from_utf8(plain[RELATIONSHIPS_PATH].clone())
            .unwrap()
            .contains("thumbnail")
    );
    assert!(
        !String::from_utf8(plain[CONTENT_TYPES_PATH].clone())
            .unwrap()
            .contains("png")
    );
}

#[test]
fn a_3mf_coordinate_keeps_a_nanometre_and_drops_the_noise_beyond_it() {
    let printed = |value: f64| Coordinate(value).to_string();

    assert_eq!(printed(10.0), "10");
    assert_eq!(printed(-2.5), "-2.5");
    assert_eq!(printed(1.0 / 3.0), "0.333333");
    assert_eq!(printed(7.071067811865475), "7.071068");
    assert_eq!(printed(-1e-9), "0");
    assert_eq!(printed(0.0), "0");
    assert_eq!(printed(123456.1234567), "123456.123457");
}

#[test]
fn a_3mf_gives_coloured_bodies_a_base_material_and_leaves_the_rest_plain() {
    let block = block();
    let pin = pin();

    let mut meshes = [
        mesh_of(&block, MeshResolution::Coarse),
        mesh_of(&pin, MeshResolution::Coarse),
        mesh_of(&pin, MeshResolution::Coarse),
    ];

    meshes[0].look = Some(Look {
        colour: Rgb::new(200, 64, 52),
        opacity: None,
        material: Some("Steel & co"),
    });
    meshes[2].name = "Tinted";
    meshes[2].look = Some(Look {
        colour: Rgb::new(76, 160, 90),
        opacity: None,
        material: None,
    });

    let entries = unzip(&three_mf::encode(&meshes, &ModelProperties::default()).unwrap());

    let model = String::from_utf8(entries[MODEL_PATH].clone()).unwrap();

    assert!(model.contains(
        r##"<basematerials id="4"><base name="Steel &amp; co" displaycolor="#C84034"/><base name="Tinted" displaycolor="#4CA05A"/></basematerials>"##
    ));

    let headers: Vec<&str> = model
        .split("<object ")
        .skip(1)
        .map(|object| &object[..object.find('>').unwrap()])
        .collect();

    assert!(headers[0].contains(r#"pid="4" pindex="0""#));
    assert!(!headers[1].contains("pid="));
    assert!(headers[2].contains(r#"pid="4" pindex="1""#));
}

#[test]
fn a_3mf_is_a_valid_package_with_one_named_object_per_body() {
    let block = block();
    let pin = pin();

    let mut meshes = [
        mesh_of(&block, MeshResolution::Coarse),
        mesh_of(&pin, MeshResolution::Coarse),
    ];

    meshes[0].name = "Plate & <\"Pin\">";
    meshes[1].name = "Pin 'rod'\u{FFFE}\u{FFFF}\u{7}é";

    let entries = unzip(&three_mf::encode(&meshes, &ModelProperties::default()).unwrap());

    assert_eq!(
        entries.keys().map(String::as_str).collect::<Vec<_>>(),
        [MODEL_PATH, CONTENT_TYPES_PATH, RELATIONSHIPS_PATH]
    );

    let content_types = String::from_utf8(entries[CONTENT_TYPES_PATH].clone()).unwrap();

    assert!(content_types.contains("application/vnd.ms-package.3dmanufacturing-3dmodel+xml"));

    let relationships = String::from_utf8(entries[RELATIONSHIPS_PATH].clone()).unwrap();

    assert!(relationships.contains("Target=\"/3D/3dmodel.model\""));

    let model = String::from_utf8(entries[MODEL_PATH].clone()).unwrap();

    assert!(model.contains("unit=\"millimeter\""));
    assert!(model.contains("<item objectid=\"1\"/><item objectid=\"2\"/>"));

    let objects = objects(&model);

    assert_eq!(objects.len(), 2);
    assert_eq!(objects[0].name, "Plate &amp; &lt;&quot;Pin&quot;&gt;");
    assert_eq!(objects[1].name, "Pin &apos;rod&apos;   é");

    for (object, mesh) in objects.iter().zip(&meshes) {
        assert_eq!(object.positions.len(), mesh.positions.len());

        for (read, written) in object.positions.iter().zip(&mesh.positions) {
            assert!(read.distance(*written) < 1e-5, "{read} {written}");
        }

        assert_eq!(object.triangles, mesh.triangles);

        assert_closed(object.triangles.iter().copied());

        let used: std::collections::BTreeSet<u32> =
            object.triangles.iter().flatten().copied().collect();

        assert_eq!(used.len(), object.positions.len());
    }

    let pin_facets: Vec<[Point3; 3]> = meshes[1].corners().collect();
    let volume = signed_volume(&pin_facets);

    assert!((volume - pin_volume()).abs() < 0.05 * pin_volume());
}

fn obj_objects(text: &str) -> Vec<(String, Vec<Point3>, Vec<[u32; 3]>)> {
    let mut objects: Vec<(String, Vec<Point3>, Vec<[u32; 3]>)> = Vec::new();
    let mut before = 0_u32;

    for line in text.lines().filter(|line| !line.starts_with('#')) {
        let (keyword, rest) = line.split_once(' ').unwrap();
        match keyword {
            "o" => {
                before = objects.iter().map(|object| object.1.len() as u32).sum();
                objects.push((rest.to_owned(), Vec::new(), Vec::new()));
            }

            "v" => {
                let [x, y, z] = rest
                    .split(' ')
                    .map(|number| number.parse().unwrap())
                    .collect::<Vec<f64>>()[..]
                else {
                    panic!("a vertex needs three numbers");
                };

                objects.last_mut().unwrap().1.push(Point3::new(x, y, z));
            }

            "f" => {
                let [a, b, c] = rest
                    .split(' ')
                    .map(|index| index.parse::<u32>().unwrap() - 1 - before)
                    .collect::<Vec<u32>>()[..]
                else {
                    panic!("a face needs three corners");
                };

                objects.last_mut().unwrap().2.push([a, b, c]);
            }

            other => panic!("unexpected keyword {other}"),
        }
    }
    objects
}

#[test]
fn an_obj_holds_each_body_as_a_named_closed_object_in_millimetres() {
    let block = block();
    let pin = pin();

    let meshes = [
        mesh_of(&block, MeshResolution::Standard),
        mesh_of(&pin, MeshResolution::Standard),
    ];

    let bytes = obj::encode(&meshes, None, &ModelProperties::default()).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    let objects = obj_objects(&text);

    assert!(text.starts_with("# caditor "));
    assert!(text.lines().next().unwrap().contains("millimetres, Z up"));
    assert_eq!(objects.len(), 2);
    assert_eq!(objects[0].0, "body");

    let mut volume = 0.0;

    for ((_, positions, triangles), mesh) in objects.iter().zip(&meshes) {
        assert_eq!(positions.len(), mesh.positions.len());
        assert_eq!(triangles, &mesh.triangles);

        assert_closed(triangles.iter().copied());
        volume += signed_volume(
            &triangles
                .iter()
                .map(|triangle| triangle.map(|index| positions[index as usize]))
                .collect::<Vec<_>>(),
        );
    }

    let expected = 40.0 * 20.0 * 10.0 + pin_volume();

    assert!(
        (volume - expected).abs() < 0.01 * expected,
        "volume {volume}"
    );
}

#[test]
fn an_obj_names_a_body_without_line_breaks_or_emptiness() {
    let block = block();
    let mut first = mesh_of(&block, MeshResolution::Coarse);

    first.name = "Top\nplate\t";

    let mut second = mesh_of(&block, MeshResolution::Coarse);

    second.name = "  ";

    let text = String::from_utf8(
        obj::encode(&[first, second], None, &ModelProperties::default()).unwrap(),
    )
    .unwrap();
    let names: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("o "))
        .collect();

    assert_eq!(names, ["Top plate", "body"]);
}

fn export_obj(path: &std::path::Path, bodies: &[ExportBody<'_>]) {
    export_bodies(
        path,
        ExportFormat::Obj,
        &MeshOptions {
            resolution: MeshResolution::Coarse,
            ..MeshOptions::default()
        },
        bodies,
        &ModelProperties::default(),
        &CancelToken::never(),
    )
    .unwrap();
}

#[test]
fn an_obj_of_coloured_bodies_points_into_a_material_library_beside_it() {
    let dir = TempDir::new().unwrap();
    let block = block();
    let pin = pin();
    let path = dir.path().join("part.obj");

    let bodies = [
        ExportBody {
            name: "Base plate",
            solid: &block,
            look: Some(Look {
                colour: Rgb::new(255, 0, 51),
                opacity: None,
                material: None,
            }),
            group: None,
            threads: &[],
            faces: &[],
        },
        ExportBody {
            name: "Pin",
            solid: &pin,
            look: None,
            group: None,
            threads: &[],
            faces: &[],
        },
        ExportBody {
            name: "Cap",
            solid: &block,
            look: Some(Look {
                colour: Rgb::new(0, 0, 255),
                opacity: None,
                material: Some("Cast iron"),
            }),
            group: None,
            threads: &[],
            faces: &[],
        },
    ];

    export_obj(&path, &bodies);

    let obj = std::fs::read_to_string(&path).unwrap();
    let library = std::fs::read_to_string(dir.path().join("part.mtl")).unwrap();
    let used: Vec<&str> = obj
        .lines()
        .filter(|line| line.starts_with("o ") || line.starts_with("usemtl "))
        .collect();

    assert!(obj.lines().nth(1) == Some("mtllib part.mtl"));
    assert_eq!(
        used,
        [
            "o Base plate",
            "usemtl 1_Base_plate",
            "o Pin",
            "o Cap",
            "usemtl 3_Cast_iron"
        ]
    );
    assert!(library.starts_with("# caditor "));
    assert!(library.contains("newmtl 1_Base_plate\nKd 1.0000 0.0000 0.2000\n"));
    assert!(library.contains("newmtl 3_Cast_iron\nKd 0.0000 0.0000 1.0000\n"));
}

#[test]
fn an_obj_never_replaces_a_material_library_it_did_not_write() {
    let dir = TempDir::new().unwrap();
    let block = block();
    let path = dir.path().join("part.obj");
    let foreign = dir.path().join("part.mtl");

    std::fs::write(&foreign, "newmtl hand_made\nKd 1 1 1\n").unwrap();

    let coloured = [ExportBody {
        name: "Block",
        solid: &block,
        look: Some(Look {
            colour: Rgb::new(10, 20, 30),
            opacity: None,
            material: None,
        }),
        group: None,
        threads: &[],
        faces: &[],
    }];

    export_obj(&path, &coloured);

    let obj = std::fs::read_to_string(&path).unwrap();

    assert_eq!(
        std::fs::read_to_string(&foreign).unwrap(),
        "newmtl hand_made\nKd 1 1 1\n"
    );
    assert!(!obj.contains("mtllib") && !obj.contains("usemtl"));

    std::fs::remove_file(&foreign).unwrap();
    export_obj(&path, &coloured);
    export_obj(&path, &coloured);

    assert!(
        std::fs::read_to_string(&foreign)
            .unwrap()
            .contains("newmtl 1_Block")
    );
}

#[cfg(unix)]
#[test]
fn an_obj_goes_without_colours_when_its_material_library_is_a_link() {
    let dir = TempDir::new().unwrap();
    let elsewhere = TempDir::new().unwrap();
    let block = block();
    let path = dir.path().join("part.obj");
    let target = elsewhere.path().join("planted.mtl");

    std::os::unix::fs::symlink(&target, dir.path().join("part.mtl")).unwrap();

    let coloured = [ExportBody {
        name: "Block",
        solid: &block,
        look: Some(Look {
            colour: Rgb::new(10, 20, 30),
            opacity: None,
            material: None,
        }),
        group: None,
        threads: &[],
        faces: &[],
    }];

    export_obj(&path, &coloured);

    let obj = std::fs::read_to_string(&path).unwrap();

    assert!(!target.exists());
    assert!(!obj.contains("mtllib") && !obj.contains("usemtl"));
}

fn coloured_block(solid: &Solid, colour: Rgb) -> [ExportBody<'_>; 1] {
    [ExportBody {
        name: "Block",
        solid,
        look: Some(Look {
            colour,
            opacity: None,
            material: None,
        }),
        group: None,
        threads: &[],
        faces: &[],
    }]
}

fn try_export_obj(
    path: &std::path::Path,
    bodies: &[ExportBody<'_>],
) -> Result<Exported, ExportError> {
    export_bodies(
        path,
        ExportFormat::Obj,
        &MeshOptions {
            resolution: MeshResolution::Coarse,
            ..MeshOptions::default()
        },
        bodies,
        &ModelProperties::default(),
        &CancelToken::never(),
    )
}

#[test]
fn an_obj_that_fails_writing_the_mesh_puts_the_previous_material_library_back() {
    let dir = TempDir::new().unwrap();
    let block = block();
    let path = dir.path().join("part.obj");
    let library = dir.path().join("part.mtl");

    export_obj(&path, &coloured_block(&block, Rgb::new(10, 20, 30)));

    let before = std::fs::read(&library).unwrap();

    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();

    let failed = try_export_obj(&path, &coloured_block(&block, Rgb::new(200, 100, 50)));

    assert!(matches!(failed, Err(ExportError::Writing(_))));
    assert_eq!(std::fs::read(&library).unwrap(), before);
}

#[test]
fn an_obj_that_fails_writing_the_mesh_leaves_no_new_material_library() {
    let dir = TempDir::new().unwrap();
    let block = block();
    let path = dir.path().join("part.obj");

    std::fs::create_dir(&path).unwrap();

    let failed = try_export_obj(&path, &coloured_block(&block, Rgb::new(200, 100, 50)));

    assert!(matches!(failed, Err(ExportError::Writing(_))));
    assert!(!dir.path().join("part.mtl").exists());
}

#[test]
fn an_obj_of_plain_bodies_writes_no_material_library() {
    let dir = TempDir::new().unwrap();
    let block = block();
    let path = dir.path().join("part.obj");

    export_obj(
        &path,
        &[ExportBody {
            name: "Block",
            solid: &block,
            look: None,
            group: None,
            threads: &[],
            faces: &[],
        }],
    );

    assert!(!dir.path().join("part.mtl").exists());
    assert!(!std::fs::read_to_string(&path).unwrap().contains("mtllib"));
}

struct Glb {
    json: serde_json::Value,
    binary: Vec<u8>,
}

fn glb(bytes: &[u8]) -> Glb {
    assert_eq!(read_u32(bytes, 0), 0x4654_6c67);
    assert_eq!(read_u32(bytes, 4), 2);
    assert_eq!(read_u32(bytes, 8) as usize, bytes.len());

    let json_length = read_u32(bytes, 12) as usize;

    assert_eq!(read_u32(bytes, 16), 0x4e4f_534a);
    assert_eq!(json_length % 4, 0);

    let json = serde_json::from_slice(&bytes[20..20 + json_length]).unwrap();
    let binary_start = 20 + json_length;
    let binary_length = read_u32(bytes, binary_start) as usize;

    assert_eq!(read_u32(bytes, binary_start + 4), 0x004e_4942);
    assert_eq!(binary_length % 4, 0);
    assert_eq!(binary_start + 8 + binary_length, bytes.len());
    Glb {
        json,
        binary: bytes[binary_start + 8..].to_vec(),
    }
}

fn glb_positions(glb: &Glb, accessor: usize) -> Vec<Point3> {
    let accessor = &glb.json["accessors"][accessor];

    assert_eq!(accessor["componentType"], 5126);
    assert_eq!(accessor["type"], "VEC3");

    let view = &glb.json["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
    let start = view["byteOffset"].as_u64().unwrap() as usize;
    let count = accessor["count"].as_u64().unwrap() as usize;

    assert_eq!(view["byteLength"].as_u64().unwrap() as usize, count * 12);
    (0..count)
        .map(|index| {
            let [x, y, z] = read_f32s(&glb.binary, start + 12 * index);
            Point3::new(x * 1000.0, -z * 1000.0, y * 1000.0)
        })
        .collect()
}

fn glb_triangles(glb: &Glb, accessor: usize) -> Vec<[u32; 3]> {
    let accessor = &glb.json["accessors"][accessor];

    assert_eq!(accessor["componentType"], 5125);
    assert_eq!(accessor["type"], "SCALAR");

    let view = &glb.json["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
    let start = view["byteOffset"].as_u64().unwrap() as usize;
    let count = accessor["count"].as_u64().unwrap() as usize;
    (0..count / 3)
        .map(|triangle| {
            [0, 1, 2].map(|corner| read_u32(&glb.binary, start + 4 * (3 * triangle + corner)))
        })
        .collect()
}

#[test]
fn a_glb_gives_a_coloured_body_a_material_in_linear_colour() {
    let block = block();
    let pin = pin();

    let mut meshes = [
        mesh_of(&block, MeshResolution::Coarse),
        mesh_of(&pin, MeshResolution::Coarse),
    ];

    meshes[1].look = Some(Look {
        colour: Rgb::new(255, 0, 128),
        opacity: None,
        material: Some("Brass"),
    });

    let glb = glb(&gltf::encode(&meshes, &ModelProperties::default()).unwrap());

    assert!(
        glb.json["meshes"][0]["primitives"][0]
            .get("material")
            .is_none()
    );
    assert_eq!(glb.json["meshes"][1]["primitives"][0]["material"], 0);

    let material = &glb.json["materials"][0];

    assert_eq!(material["name"], "Brass");

    let factor = &material["pbrMetallicRoughness"]["baseColorFactor"];

    assert_eq!(factor[0], 1.0);
    assert_eq!(factor[1], 0.0);
    assert!((factor[2].as_f64().unwrap() - 0.2158605).abs() < 1e-6);
    assert_eq!(factor[3], 1.0);
}

#[test]
fn a_glb_node_and_an_obj_object_name_the_threads_of_their_body() {
    let block = block();
    let threads = [ExportThread {
        designation: "M6-6H".to_owned(),
        side: ThreadSide::Internal,
        pitch: 1.0,
        start: Point3::new(5.0, 5.0, 10.0),
        direction: -Vector3::Z,
        length: 8.0,
    }];
    let mut meshes = [
        mesh_of(&block, MeshResolution::Coarse),
        mesh_of(&block, MeshResolution::Coarse),
    ];

    meshes[0].threads = &threads;

    let glb = glb(&gltf::encode(&meshes, &ModelProperties::default()).unwrap());
    let obj = String::from_utf8(obj::encode(&meshes, None, &ModelProperties::default()).unwrap())
        .unwrap();

    assert_eq!(
        glb.json["nodes"][0]["extras"],
        serde_json::json!({ "threads": ["M6-6H"] })
    );
    assert!(glb.json["nodes"][1].get("extras").is_none());
    assert_eq!(obj.matches("# Thread: M6-6H").count(), 1);

    let thread_line = obj.lines().position(|line| line == "# Thread: M6-6H");

    assert_eq!(
        thread_line,
        obj.lines()
            .position(|line| line.starts_with("o "))
            .map(|line| line + 1)
    );
}

#[test]
fn a_glb_of_plain_bodies_has_no_materials() {
    let block = block();
    let meshes = [mesh_of(&block, MeshResolution::Coarse)];

    let glb = glb(&gltf::encode(&meshes, &ModelProperties::default()).unwrap());

    assert!(glb.json.get("materials").is_none());
}

#[test]
fn a_glb_is_a_valid_binary_gltf_with_one_named_node_per_body_in_metres_with_y_up() {
    let block = block();
    let pin = pin();

    let meshes = [
        mesh_of(&block, MeshResolution::Standard),
        mesh_of(&pin, MeshResolution::Standard),
    ];

    let glb = glb(&gltf::encode(&meshes, &ModelProperties::default()).unwrap());

    assert_eq!(glb.json["asset"]["version"], "2.0");
    assert_eq!(glb.json["scenes"][0]["nodes"], serde_json::json!([0, 1]));
    assert_eq!(
        glb.json["buffers"][0]["byteLength"].as_u64().unwrap() as usize,
        glb.binary.len()
    );
    assert_eq!(glb.json["nodes"][0]["name"], "body");

    let mut volume = 0.0;

    for (index, mesh) in meshes.iter().enumerate() {
        let primitive = &glb.json["meshes"][index]["primitives"][0];

        assert_eq!(primitive["mode"], 4);

        let positions = glb_positions(
            &glb,
            primitive["attributes"]["POSITION"].as_u64().unwrap() as usize,
        );
        let triangles = glb_triangles(&glb, primitive["indices"].as_u64().unwrap() as usize);

        assert_eq!(triangles, mesh.triangles);

        for (found, expected) in positions.iter().zip(&mesh.positions) {
            assert!(
                (*found - *expected).length() < 1e-3,
                "{found} vs {expected}"
            );
        }

        assert_closed(triangles.iter().copied());
        volume += signed_volume(
            &triangles
                .iter()
                .map(|triangle| triangle.map(|corner| positions[corner as usize]))
                .collect::<Vec<_>>(),
        );
    }

    let expected = 40.0 * 20.0 * 10.0 + pin_volume();

    assert!(
        (volume - expected).abs() < 0.01 * expected,
        "volume {volume}"
    );
}

#[test]
fn a_glb_gives_each_position_accessor_the_bounds_gltf_requires() {
    let block = block();
    let meshes = [mesh_of(&block, MeshResolution::Coarse)];

    let glb = glb(&gltf::encode(&meshes, &ModelProperties::default()).unwrap());
    let accessor = &glb.json["accessors"][0];

    let bound = |name: &str| -> Vec<f64> {
        accessor[name]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_f64().unwrap())
            .collect()
    };
    let near = |found: &[f64], expected: [f64; 3]| {
        found
            .iter()
            .zip(expected)
            .all(|(found, expected)| (found - expected).abs() < 1e-6)
    };

    assert!(near(&bound("min"), [0.0, 0.0, -0.02]));
    assert!(near(&bound("max"), [0.04, 0.01, 0.0]));
}

fn bored_plate(half_width: f64, bore_radius: f64) -> Solid {
    let corners = [
        Point2::new(-half_width, -half_width),
        Point2::new(half_width, -half_width),
        Point2::new(half_width, half_width),
        Point2::new(-half_width, half_width),
    ];
    let mut curves: Vec<ProfileCurve> = (0..4)
        .map(|index| {
            ProfileCurve::line(
                index,
                corners[index as usize],
                corners[(index as usize + 1) % 4],
            )
        })
        .collect();

    curves.push(ProfileCurve::circle(4, Point2::ZERO, bore_radius));
    extruded(&curves, 3.0)
}

fn widest_turn_round(mesh: &MeshBody<'_>, radius: f64) -> f64 {
    let mut turns: Vec<f64> = mesh
        .corners()
        .flatten()
        .filter(|corner| corner.z.abs() < 1e-9)
        .filter(|corner| (corner.x.hypot(corner.y) - radius).abs() < 1e-6)
        .map(|corner| corner.y.atan2(corner.x))
        .collect();

    turns.sort_by(f64::total_cmp);
    turns.dedup_by(|later, earlier| (*later - *earlier).abs() < 1e-9);

    let closing = turns
        .first()
        .zip(turns.last())
        .map(|(first, last)| first + 2.0 * PI - last);

    turns
        .windows(2)
        .filter_map(|pair| Some(pair.get(1)? - pair.first()?))
        .chain(closing)
        .fold(0.0, f64::max)
}

#[test]
fn a_bore_small_against_its_plate_comes_out_round_enough_to_print() {
    let bore_radius = 17.0;
    let plate = bored_plate(116.0, bore_radius);

    let widest: Vec<f64> = MeshResolution::ALL
        .iter()
        .map(|resolution| widest_turn_round(&mesh_of(&plate, *resolution), bore_radius))
        .collect();
    let allowed: Vec<f64> = MeshResolution::ALL
        .iter()
        .map(|resolution| resolution.tolerance([&plate]).angle())
        .collect();
    let standard_flat = 2.0 * bore_radius * (widest[1] / 2.0).sin();

    for (widest, allowed) in widest.iter().zip(&allowed) {
        assert!(
            *widest > 0.0 && *widest <= allowed + 1e-9,
            "{widest} {allowed}"
        );
    }

    assert!(allowed[1] <= 3f64.to_radians() + 1e-12, "{allowed:?}");
    assert!(standard_flat < 1.0, "{standard_flat}");
}

#[test]
fn a_finer_resolution_follows_curved_faces_more_closely() {
    let pin = pin();
    let errors: Vec<f64> = MeshResolution::ALL
        .iter()
        .map(|resolution| {
            let facets: Vec<[Point3; 3]> = mesh_of(&pin, *resolution).corners().collect();
            (signed_volume(&facets) - pin_volume()).abs()
        })
        .collect();

    assert!(errors[0] > errors[1] && errors[1] > errors[2], "{errors:?}");
    assert!(errors[2] < 1e-3 * pin_volume());
}

#[test]
fn exporting_writes_the_file_and_reports_what_it_holds() {
    let dir = TempDir::new().unwrap();
    let block = block();
    let bodies = [ExportBody {
        name: "Extrude 1",
        solid: &block,
        look: None,
        group: None,
        threads: &[],
        faces: &[],
    }];

    for format in ExportFormat::ALL {
        let path = dir.path().join(format!("part.{}", format.extension()));

        assert!(format.matches(&path));

        let exported = export_bodies(
            &path,
            format,
            &MeshOptions {
                resolution: MeshResolution::Standard,
                ..MeshOptions::default()
            },
            &bodies,
            &ModelProperties::default(),
            &CancelToken::never(),
        )
        .unwrap();

        assert_eq!(exported.bodies, 1);

        let expected = format.is_mesh().then_some(12);

        assert_eq!(exported.triangles, expected);
        assert!(std::fs::metadata(&path).unwrap().len() > 0);
    }

    let mut names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();

    names.sort();

    assert_eq!(
        names,
        ["part.3mf", "part.glb", "part.obj", "part.step", "part.stl"]
    );

    let step = std::fs::read_to_string(dir.path().join("part.step")).unwrap();

    assert!(step.contains("=MANIFOLD_SOLID_BREP('Extrude 1',"));
    assert!(step.contains("FILE_NAME('part',"));
}

#[test]
fn a_step_export_styles_a_coloured_body_with_its_colour() {
    let dir = TempDir::new().unwrap();
    let block = block();
    let path = dir.path().join("part.step");
    let bodies = [ExportBody {
        name: "Extrude 1",
        solid: &block,
        look: Some(Look {
            colour: Rgb::new(255, 0, 0),
            opacity: None,
            material: Some("Steel"),
        }),
        group: None,
        threads: &[],
        faces: &[],
    }];

    export_bodies(
        &path,
        ExportFormat::Step,
        &MeshOptions {
            resolution: MeshResolution::Standard,
            ..MeshOptions::default()
        },
        &bodies,
        &ModelProperties::default(),
        &CancelToken::never(),
    )
    .unwrap();

    let step = std::fs::read_to_string(&path).unwrap();

    assert!(step.contains("=COLOUR_RGB('',1.0,0.0,0.0);"));
    assert_eq!(step.matches("=STYLED_ITEM('color',").count(), 1);
}

#[test]
fn a_step_export_writes_the_transparency_of_a_see_through_body_and_reads_it_back() {
    let dir = TempDir::new().unwrap();
    let block = block();
    let path = dir.path().join("panel.step");
    let body = |name, opacity| ExportBody {
        name,
        solid: &block,
        look: Some(Look {
            colour: Rgb::new(200, 220, 255),
            opacity,
            material: None,
        }),
        group: None,
        threads: &[],
        faces: &[],
    };
    let bodies = [body("Acrylic", Some(25)), body("Frame", None)];

    export_bodies(
        &path,
        ExportFormat::Step,
        &MeshOptions {
            resolution: MeshResolution::Standard,
            ..MeshOptions::default()
        },
        &bodies,
        &ModelProperties::default(),
        &CancelToken::never(),
    )
    .unwrap();

    let step = std::fs::read_to_string(&path).unwrap();
    let read = caditor_step::read_step(&step).unwrap();
    let opacity = |name: &str| {
        read.solids
            .iter()
            .find(|solid| solid.name == name)
            .unwrap()
            .opacity
    };

    assert_eq!(step.matches("=SURFACE_STYLE_TRANSPARENT(0.75);").count(), 1);
    assert_eq!(opacity("Acrylic"), Some(25));
    assert_eq!(opacity("Frame"), None);
}

#[test]
fn a_step_export_writes_the_colours_and_opacities_of_faces_and_reads_them_back() {
    let dir = TempDir::new().unwrap();
    let block = block();
    let path = dir.path().join("faces.step");
    let faces = [
        super::ExportFace {
            face: 0,
            colour: Rgb::new(0, 255, 0),
            opacity: None,
        },
        super::ExportFace {
            face: 2,
            colour: Rgb::new(200, 220, 255),
            opacity: Some(50),
        },
    ];

    let bodies = [ExportBody {
        name: "Block",
        solid: &block,
        look: Some(Look {
            colour: Rgb::new(200, 220, 255),
            opacity: None,
            material: None,
        }),
        group: None,
        threads: &[],
        faces: &faces,
    }];

    export_bodies(
        &path,
        ExportFormat::Step,
        &MeshOptions::default(),
        &bodies,
        &ModelProperties::default(),
        &CancelToken::never(),
    )
    .unwrap();

    let read = caditor_step::read_step(&std::fs::read_to_string(&path).unwrap()).unwrap();

    let [solid] = read.solids.as_slice() else {
        panic!("expected one solid");
    };

    assert_eq!((solid.colour, solid.opacity), (Some([200, 220, 255]), None));
    assert_eq!(
        solid.faces,
        [
            caditor_step::FaceLook {
                face: 0,
                colour: Some([0, 255, 0]),
                opacity: None,
                finish: None,
            },
            caditor_step::FaceLook {
                face: 2,
                colour: None,
                opacity: Some(50),
                finish: None,
            },
        ]
    );
}

#[test]
fn a_step_export_puts_bodies_in_a_folder_on_a_layer_named_after_it() {
    let dir = TempDir::new().unwrap();
    let block = block();
    let path = dir.path().join("parts.step");
    let body = |name, group| ExportBody {
        name,
        solid: &block,
        look: None,
        group,
        threads: &[],
        faces: &[],
    };
    let bodies = [
        body("Bolt", Some("Hardware")),
        body("Plate", None),
        body("Nut", Some("Hardware")),
    ];

    export_bodies(
        &path,
        ExportFormat::Step,
        &MeshOptions::default(),
        &bodies,
        &ModelProperties::default(),
        &CancelToken::never(),
    )
    .unwrap();

    let step = std::fs::read_to_string(&path).unwrap();

    assert_eq!(step.matches("=PRESENTATION_LAYER_ASSIGNMENT(").count(), 1);
    assert!(step.contains("=PRESENTATION_LAYER_ASSIGNMENT('Hardware','',(#"));
}

#[test]
fn a_body_that_cannot_be_meshed_is_left_out_and_named_while_the_others_are_kept() {
    let block = block();
    let bodies = [
        ExportBody {
            name: "Good",
            solid: &block,
            look: None,
            group: None,
            threads: &[],
            faces: &[],
        },
        ExportBody {
            name: "Bad",
            solid: &block,
            look: None,
            group: None,
            threads: &[],
            faces: &[],
        },
    ];
    let mesher = |body: &ExportBody<'_>| match body.name {
        "Bad" => Err(ExportError::Meshing("Bad".to_owned())),
        _ => Ok(MeshBody {
            name: "Good",
            look: None,
            threads: &[],
            positions: Vec::new(),
            triangles: Vec::new(),
        }),
    };

    let (meshes, left_out) = tessellate_all(&bodies, &CancelToken::never(), mesher).unwrap();

    assert_eq!(meshes.len(), 1);
    assert_eq!(left_out, [ExportError::Meshing("Bad".to_owned())]);

    let only_bad = tessellate_all(&bodies[1..], &CancelToken::never(), mesher);

    assert_eq!(only_bad, Err(ExportError::Meshing("Bad".to_owned())));

    let cancelled = tessellate_all(&bodies, &CancelToken::never(), |_| {
        Err(ExportError::Cancelled)
    });

    assert_eq!(cancelled, Err(ExportError::Cancelled));
}

#[test]
fn a_cancelled_or_empty_export_writes_nothing() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("part.stl");
    let block = block();
    let bodies = [ExportBody {
        name: "Extrude 1",
        solid: &block,
        look: None,
        group: None,
        threads: &[],
        faces: &[],
    }];
    let cancelled = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&cancelled);
    let cancel = CancelToken::new(move || flag.load(Ordering::SeqCst));

    assert_eq!(
        export_bodies(
            &path,
            ExportFormat::Stl,
            &MeshOptions {
                resolution: MeshResolution::Fine,
                ..MeshOptions::default()
            },
            &bodies,
            &ModelProperties::default(),
            &cancel
        ),
        Err(ExportError::Cancelled)
    );
    assert_eq!(
        export_bodies(
            &path,
            ExportFormat::Stl,
            &MeshOptions {
                resolution: MeshResolution::Fine,
                ..MeshOptions::default()
            },
            &[],
            &ModelProperties::default(),
            &CancelToken::never()
        ),
        Err(ExportError::Empty)
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

    let missing = dir.path().join("gone").join("part.stl");
    let error = export_bodies(
        &missing,
        ExportFormat::Stl,
        &MeshOptions {
            resolution: MeshResolution::Coarse,
            ..MeshOptions::default()
        },
        &bodies,
        &ModelProperties::default(),
        &CancelToken::never(),
    )
    .unwrap_err();

    assert_eq!(error.to_string(), "its folder no longer exists");
}

#[test]
fn cancelling_stops_the_meshing_of_a_body_already_started() {
    let dir = TempDir::new().unwrap();
    let block = block();
    let bodies = [ExportBody {
        name: "Extrude 1",
        solid: &block,
        look: None,
        group: None,
        threads: &[],
        faces: &[],
    }];

    for (format, name, allowed) in [
        (ExportFormat::Stl, "part.stl", 2),
        (ExportFormat::Step, "part.step", 0),
    ] {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let cancel = CancelToken::new(move || counted.fetch_add(1, Ordering::SeqCst) >= allowed);
        let path = dir.path().join(name);

        assert_eq!(
            export_bodies(
                &path,
                format,
                &MeshOptions {
                    resolution: MeshResolution::Fine,
                    ..MeshOptions::default()
                },
                &bodies,
                &ModelProperties::default(),
                &cancel
            ),
            Err(ExportError::Cancelled),
            "{format:?}"
        );
        assert!(!path.exists());
    }
}

fn drawn_sketch() -> Sketch {
    let mut sketch = Sketch::new(Plane::XY);

    sketch.add_line(Point2::new(0.0, 0.0), Point2::new(40.0, 0.0));
    sketch.add_circle(Point2::new(20.0, 10.0), 4.0);
    sketch.add_arc(
        Point2::new(0.0, 0.0),
        Point2::new(10.0, 0.0),
        Point2::new(0.0, 10.0),
    );
    sketch.add_spline(&[
        Point2::new(0.0, 20.0),
        Point2::new(10.0, 30.0),
        Point2::new(20.0, 20.0),
        Point2::new(30.0, 30.0),
    ]);
    sketch.add_point(Point2::new(-5.0, -5.0));

    let guide = sketch.add_line(Point2::new(0.0, -10.0), Point2::new(40.0, -10.0));

    sketch.set_construction(guide, true).unwrap();
    sketch
}

#[test]
fn a_sketch_exports_to_a_dxf_that_reads_back_as_the_same_curves() {
    let sketch = drawn_sketch();

    let (figure, exported) = Figure::of_sketch(&sketch, Construction::LeftOut);
    let text = dxf::encode(&figure);
    let drawing = crate::parse_dxf(text.as_bytes()).unwrap();

    assert_eq!(
        exported,
        SketchExported {
            curves: 4,
            points: 1,
            construction: 0,
            construction_left_out: 1,
            sketches: 1,
            ..SketchExported::default()
        }
    );
    assert!(drawing.notes.is_empty(), "{:?}", drawing.notes);
    assert_eq!(drawing.curves.len(), 5);

    let near = |a: Point2, b: Point2| a.distance(b) < 1e-9;

    assert!(drawing.curves.iter().any(|curve| matches!(
        curve,
        crate::DrawingCurve::Line { start, end }
            if near(*start, Point2::new(0.0, 0.0)) && near(*end, Point2::new(40.0, 0.0))
    )));
    assert!(drawing.curves.iter().any(|curve| matches!(
        curve,
        crate::DrawingCurve::Circle { center, radius }
            if near(*center, Point2::new(20.0, 10.0)) && (radius - 4.0).abs() < 1e-9
    )));
    assert!(drawing.curves.iter().any(|curve| matches!(
        curve,
        crate::DrawingCurve::Arc { center, start, end }
            if near(*center, Point2::ZERO)
                && near(*start, Point2::new(10.0, 0.0))
                && near(*end, Point2::new(0.0, 10.0))
    )));
    assert!(drawing.curves.iter().any(|curve| matches!(
        curve,
        crate::DrawingCurve::Spline { control_points }
            if control_points.len() == 4 && near(control_points[1], Point2::new(10.0, 30.0))
    )));
    assert!(drawing
        .curves
        .iter()
        .any(|curve| matches!(curve, crate::DrawingCurve::Point(point) if near(*point, Point2::new(-5.0, -5.0)))));
}

#[test]
fn a_sketch_ellipse_exports_to_a_dxf_ellipse_that_reads_back_exactly() {
    let mut sketch = Sketch::new(Plane::XY);

    sketch.add_ellipse(Point2::new(5.0, 5.0), Point2::new(5.0, 15.0), 4.0);

    let start = Point2::new(30.0 + 2.0 * 0.6, 3.0 * 0.8);
    let end = Point2::new(30.0, -3.0);

    sketch.add_elliptical_arc(
        Point2::new(30.0, 0.0),
        Point2::new(32.0, 0.0),
        3.0,
        start,
        end,
    );

    let (figure, exported) = Figure::of_sketch(&sketch, Construction::LeftOut);
    let drawing = crate::parse_dxf(dxf::encode(&figure).as_bytes()).unwrap();

    assert_eq!(exported.curves, 2);
    assert!(drawing.notes.is_empty(), "{:?}", drawing.notes);

    let near = |a: Point2, b: Point2| a.distance(b) < 1e-9;

    assert!(drawing.curves.iter().any(|curve| matches!(
        curve,
        crate::DrawingCurve::Ellipse { center, major, minor_radius, ends: None }
            if near(*center, Point2::new(5.0, 5.0))
                && (major.length() - 10.0).abs() < 1e-9
                && major.x.abs() < 1e-9
                && (minor_radius - 4.0).abs() < 1e-9
    )));
    assert!(drawing.curves.iter().any(|curve| matches!(
        curve,
        crate::DrawingCurve::Ellipse { center, minor_radius, ends: Some((from, to)), .. }
            if near(*center, Point2::new(30.0, 0.0))
                && (minor_radius - 2.0).abs() < 1e-9
                && near(*from, start)
                && near(*to, end)
    )));
}

#[test]
fn sketch_text_exports_as_its_letter_outlines_without_its_point() {
    let mut sketch = Sketch::new(Plane::XY);

    let anchor = sketch.add_point(Point2::new(2.0, 1.0));

    sketch
        .add_text(caditor_sketch::Text {
            anchor,
            content: "HI".to_owned(),
            height: caditor_expression::Expression::Measure(
                10.0,
                caditor_expression::Unit::Millimetre,
            ),
            angle: caditor_expression::Expression::Measure(0.0, caditor_expression::Unit::Degree),
            bold: false,
            italic: false,
            align: TextAlign::Left,
        })
        .unwrap();

    let (figure, exported) = Figure::of_sketch(&sketch, Construction::LeftOut);
    let drawing = crate::parse_dxf(dxf::encode(&figure).as_bytes()).unwrap();
    let bounds = figure.bounds().unwrap();

    assert_eq!(exported.points, 0);
    assert!(exported.curves > 8, "{exported:?}");
    assert_eq!(drawing.curves.len(), exported.curves);
    assert!((bounds.min().y - 1.0).abs() < 0.2, "{bounds:?}");
    assert!((bounds.max().y - 11.0).abs() < 0.3, "{bounds:?}");
}

#[test]
fn multi_line_aligned_sketch_text_exports_below_and_about_its_point() {
    let sketch_with = |align| {
        let mut sketch = Sketch::new(Plane::XY);

        let anchor = sketch.add_point(Point2::new(50.0, 0.0));

        sketch
            .add_text(caditor_sketch::Text {
                anchor,
                content: "HH\nHH".to_owned(),
                height: caditor_expression::Expression::Measure(
                    10.0,
                    caditor_expression::Unit::Millimetre,
                ),
                angle: caditor_expression::Expression::Measure(
                    0.0,
                    caditor_expression::Unit::Degree,
                ),
                bold: false,
                italic: false,
                align,
            })
            .unwrap();
        Figure::of_sketch(&sketch, Construction::LeftOut)
            .0
            .bounds()
            .unwrap()
    };

    let left = sketch_with(TextAlign::Left);
    let centred = sketch_with(TextAlign::Centre);
    let right = sketch_with(TextAlign::Right);

    assert!(left.min().y < -10.0, "{left:?}");
    assert!(left.min().x > 49.0 && left.max().x > 60.0, "{left:?}");
    assert!(
        (centred.min().x + centred.max().x - 100.0).abs() < 4.0,
        "{centred:?}"
    );
    assert!(right.max().x < 51.0 && right.min().x < 40.0, "{right:?}");
}

#[test]
fn a_stored_gear_exports_as_its_outline_bore_and_construction_circles_without_its_point() {
    let mut sketch = Sketch::new(Plane::XY);

    let centre = sketch.add_point(Point2::new(5.0, 4.0));

    sketch
        .add_parametric_gear(caditor_sketch::Gear {
            centre,
            module: caditor_expression::Expression::Measure(
                2.0,
                caditor_expression::Unit::Millimetre,
            ),
            teeth: caditor_expression::Expression::Number(20.0),
            pressure_angle: caditor_expression::Expression::Measure(
                20.0,
                caditor_expression::Unit::Degree,
            ),
            profile_shift: caditor_expression::Expression::Number(0.0),
            root_fillet: caditor_expression::Expression::Measure(
                0.5,
                caditor_expression::Unit::Millimetre,
            ),
            bore: caditor_expression::Expression::Measure(
                8.0,
                caditor_expression::Unit::Millimetre,
            ),
            backlash: caditor_expression::Expression::Measure(
                0.0,
                caditor_expression::Unit::Millimetre,
            ),
            turn: caditor_expression::Expression::Measure(0.0, caditor_expression::Unit::Degree),
            meshing: None,
            chain: None,
        })
        .unwrap();

    let solved = sketch
        .solve(
            &|_| Err(caditor_expression::EvalError::ParameterMissing),
            &|| false,
        )
        .unwrap()
        .geometry;

    let (figure, exported) = Figure::of_sketch(&solved, Construction::OnLayer);
    let drawing = crate::parse_dxf(dxf::encode(&figure).as_bytes()).unwrap();
    let bounds = figure.bounds().unwrap();

    assert_eq!(exported.points, 0);
    assert_eq!(exported.construction, 4);
    assert_eq!(exported.curves, 20 * 8 + 1);
    assert_eq!(
        drawing.curves.len(),
        exported.curves + exported.construction
    );
    assert!((bounds.max().x - 5.0 - 22.0).abs() < 0.05, "{bounds:?}");
}

#[test]
fn a_stored_sprocket_exports_as_its_gaps_bore_and_construction_circles_without_its_point() {
    let mut sketch = Sketch::new(Plane::XY);

    let centre = sketch.add_point(Point2::new(5.0, 4.0));
    let held = caditor_sketch::Gear::sprocket(
        centre,
        caditor_sketch::ChainSize::DEFAULT,
        caditor_expression::Expression::Number(19.0),
        caditor_expression::Expression::Measure(10.0, caditor_expression::Unit::Millimetre),
        caditor_expression::Expression::Measure(0.0, caditor_expression::Unit::Degree),
    );
    let sprocket = sketch.add_parametric_gear(held).unwrap();
    let solved = sketch
        .solve(
            &|_| Err(caditor_expression::EvalError::ParameterMissing),
            &|| false,
        )
        .unwrap()
        .geometry;

    let tip = solved.toothed_outline(sprocket).unwrap().tip_radius();

    let (figure, exported) = Figure::of_sketch(&solved, Construction::OnLayer);
    let drawing = crate::parse_dxf(dxf::encode(&figure).as_bytes()).unwrap();
    let bounds = figure.bounds().unwrap();

    assert_eq!(exported.points, 0);
    assert_eq!(exported.construction, 3);
    assert_eq!(exported.curves, 19 * 4 + 1);
    assert_eq!(
        drawing.curves.len(),
        exported.curves + exported.construction
    );
    assert!((bounds.max().x - 5.0 - tip).abs() < 0.05, "{bounds:?}");
}

#[test]
fn construction_kept_goes_on_its_own_dashed_layer_and_reads_back_as_construction() {
    let sketch = drawn_sketch();

    let (figure, exported) = Figure::of_sketch(&sketch, Construction::OnLayer);
    let text = dxf::encode(&figure);
    let drawing = crate::parse_dxf(text.as_bytes()).unwrap();
    let image = svg::encode(&figure).unwrap();
    let only_construction = {
        let mut guides = Sketch::new(Plane::XY);

        let guide = guides.add_line(Point2::ZERO, Point2::new(10.0, 0.0));

        guides.set_construction(guide, true).unwrap();
        Figure::of_sketch(&guides, Construction::OnLayer).1
    };

    assert_eq!(
        exported,
        SketchExported {
            curves: 4,
            points: 1,
            construction: 1,
            construction_left_out: 0,
            sketches: 1,
            ..SketchExported::default()
        }
    );
    assert!(text.contains("  8\nConstruction\n  6\nDASHED\n"));
    assert_eq!(drawing.curves.len(), 6);
    assert_eq!(drawing.construction.len(), 1);

    let guide = drawing.construction.iter().next().copied().unwrap();

    assert!(matches!(
        drawing.curves[guide],
        crate::DrawingCurve::Line { start, .. } if start.distance(Point2::new(0.0, -10.0)) < 1e-9
    ));
    assert!(image.contains(r##"<g id="Construction" stroke="#808080" stroke-dasharray="1 0.5">"##));
    assert_eq!(only_construction.construction, 1);
}

#[test]
fn a_dxf_names_its_unit_so_importing_it_needs_no_conversion() {
    let text = dxf::encode(&Figure::of_sketch(&drawn_sketch(), Construction::LeftOut).0);

    assert!(text.contains("$INSUNITS\n 70\n4\n"));
    assert!(text.ends_with("  0\nEOF\n"));
}

#[test]
fn a_sketch_of_only_construction_has_nothing_to_export() {
    let mut sketch = Sketch::new(Plane::XY);

    let guide = sketch.add_line(Point2::ZERO, Point2::new(10.0, 0.0));

    sketch.set_construction(guide, true).unwrap();

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("guide.dxf");

    let result = export_sketch(
        &path,
        &sketch,
        SketchFormat::Dxf,
        Construction::LeftOut,
        &CancelToken::never(),
    );

    assert_eq!(result, Err(ExportError::NoCurves));
    assert!(!path.exists());
}

#[test]
fn exporting_a_sketch_writes_the_file_and_a_cancelled_one_writes_nothing() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("sketch.dxf");
    let cancelled = dir.path().join("cancelled.dxf");

    let exported = export_sketch(
        &path,
        &drawn_sketch(),
        SketchFormat::Dxf,
        Construction::LeftOut,
        &CancelToken::never(),
    )
    .unwrap();
    let refused = export_sketch(
        &cancelled,
        &drawn_sketch(),
        SketchFormat::Dxf,
        Construction::LeftOut,
        &CancelToken::new(|| true),
    );

    assert_eq!(exported.curves, 4);
    assert!(std::fs::read_to_string(&path).unwrap().contains("SPLINE"));
    assert_eq!(refused, Err(ExportError::Cancelled));
    assert!(!cancelled.exists());
}

#[test]
fn a_sketch_exports_to_an_svg_in_millimetres_with_y_pointing_down() {
    let sketch = drawn_sketch();

    let (figure, exported) = Figure::of_sketch(&sketch, Construction::LeftOut);
    let text = svg::encode(&figure).unwrap();

    assert_eq!(
        exported,
        SketchExported {
            curves: 4,
            points: 1,
            construction: 0,
            construction_left_out: 1,
            sketches: 1,
            ..SketchExported::default()
        }
    );
    assert!(text.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" width="#));
    assert!(text.contains(r#"<line x1="0" y1="0" x2="40" y2="0"/>"#));
    assert!(text.contains(r#"<circle cx="20" cy="-10" r="4"/>"#));
    assert!(text.contains(r#"<path d="M 10 0 A 10 10 0 0 0 0 -10"/>"#));
    assert!(text.contains("<polyline points=\"0,-20 "));
    assert!(text.trim_end().ends_with("</svg>"));
    assert!(!text.contains("-10 L"));
}

#[test]
fn an_svg_frames_the_drawing_with_a_margin_in_its_viewbox() {
    let mut sketch = Sketch::new(Plane::XY);

    sketch.add_line(Point2::new(0.0, 0.0), Point2::new(40.0, 20.0));

    let text = svg::encode(&Figure::of_sketch(&sketch, Construction::LeftOut).0).unwrap();

    assert!(
        text.contains(r#"width="42mm" height="22mm" viewBox="-1 -21 42 22""#),
        "{text}"
    );
}

#[test]
fn a_sketch_format_is_found_from_the_extension_in_any_case() {
    assert_eq!(
        SketchFormat::of(Path::new("a.dxf")),
        Some(SketchFormat::Dxf)
    );
    assert_eq!(
        SketchFormat::of(Path::new("a.SVG")),
        Some(SketchFormat::Svg)
    );
    assert_eq!(SketchFormat::of(Path::new("a.png")), None);
    assert_eq!(SketchFormat::of(Path::new("dxf")), None);
}

fn rounded_plate() -> Solid {
    let spline_back = ProfileCurve::spline(
        4,
        3,
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![
            Point2::new(0.0, 20.0),
            Point2::new(-10.0, 15.0),
            Point2::new(-10.0, 5.0),
            Point2::new(0.0, 0.0),
        ],
    );
    extruded(
        &[
            ProfileCurve::line(1, Point2::new(0.0, 0.0), Point2::new(40.0, 0.0)),
            ProfileCurve::arc(
                2,
                Point2::new(40.0, 10.0),
                Point2::new(40.0, 0.0),
                Point2::new(40.0, 20.0),
            ),
            ProfileCurve::line(3, Point2::new(40.0, 20.0), Point2::new(0.0, 20.0)),
            spline_back,
            ProfileCurve::circle(5, Point2::new(20.0, 10.0), 4.0),
        ],
        10.0,
    )
}

fn face_facing(solid: &Solid, normal: Vector3) -> FaceId {
    solid
        .faces()
        .map(|(id, _)| id)
        .find(|id| {
            caditor_document::face_plane(solid, *id)
                .is_some_and(|plane| plane.normal().distance(normal) < 1e-9)
        })
        .unwrap()
}

fn layer_of(drawing: &crate::Drawing, index: usize) -> &str {
    &drawing.layers[drawing.curve_layers[index]]
}

fn exported_drawing(solid: &Solid, face: FaceId) -> (crate::Drawing, FaceExported) {
    let (figure, exported) = outline::face_figure(solid, face).unwrap();
    let drawing = crate::parse_dxf(dxf::encode(&figure).as_bytes()).unwrap();
    (drawing, exported)
}

#[test]
fn a_flat_face_exports_its_outline_and_holes_exactly_on_layers_of_their_own() {
    let solid = rounded_plate();
    let near = |a: Point2, b: Point2| a.distance(b) < 1e-9;

    let (drawing, exported) = exported_drawing(&solid, face_facing(&solid, Vector3::Z));

    assert_eq!(
        exported,
        FaceExported {
            faces: 1,
            loops: 2,
            curves: 5,
            approximated: 0,
            too_wide: 0,
        }
    );
    assert!(
        drawing.notes.iter().all(|note| !note.contains("unit")),
        "{:?}",
        drawing.notes
    );
    assert_eq!(drawing.curves.len(), 5);

    for (index, curve) in drawing.curves.iter().enumerate() {
        let expected = match curve {
            crate::DrawingCurve::Circle { .. } => "Holes",
            _ => "Outline",
        };

        assert_eq!(layer_of(&drawing, index), expected);
    }

    assert!(drawing.curves.iter().any(|curve| matches!(
        curve,
        crate::DrawingCurve::Circle { center, radius }
            if near(*center, Point2::new(20.0, 10.0)) && (radius - 4.0).abs() < 1e-9
    )));
    assert!(drawing.curves.iter().any(|curve| matches!(
        curve,
        crate::DrawingCurve::Arc { center, start, end }
            if near(*center, Point2::new(40.0, 10.0))
                && near(*start, Point2::new(40.0, 0.0))
                && near(*end, Point2::new(40.0, 20.0))
    )));
    assert!(drawing.curves.iter().any(|curve| matches!(
        curve,
        crate::DrawingCurve::Line { start, end }
            if [*start, *end].iter().any(|point| near(*point, Point2::new(40.0, 0.0)))
                && [*start, *end].iter().any(|point| near(*point, Point2::ZERO))
    )));

    let spline = drawing
        .curves
        .iter()
        .find_map(|curve| match curve {
            crate::DrawingCurve::Spline { control_points } => Some(control_points),
            _ => None,
        })
        .unwrap();

    assert_eq!(spline.len(), 4);
    assert!(
        spline
            .iter()
            .any(|point| near(*point, Point2::new(-10.0, 15.0)))
    );
}

#[test]
fn a_flat_face_cut_through_a_torus_writes_each_traced_edge_as_one_spline() {
    let ring = caditor_kernel::revolve(
        &Plane::XZ,
        &Profile::new(&[ProfileCurve::circle(1, Point2::new(20.0, 0.0), 5.0)])
            .unwrap()
            .select(&Selection::EvenDepth)
            .unwrap(),
        caditor_kernel::Axis2::new(Point2::ZERO, Point2::new(0.0, 1.0)).unwrap(),
        caditor_kernel::AngularExtent::new(0.0, 2.0 * PI).unwrap(),
        1,
    )
    .unwrap();
    let slab = extruded(
        &[
            ProfileCurve::line(11, Point2::new(-40.0, -40.0), Point2::new(40.0, -40.0)),
            ProfileCurve::line(12, Point2::new(40.0, -40.0), Point2::new(40.0, 40.0)),
            ProfileCurve::line(13, Point2::new(40.0, 40.0), Point2::new(-40.0, 40.0)),
            ProfileCurve::line(14, Point2::new(-40.0, 40.0), Point2::new(-40.0, -40.0)),
        ],
        40.0,
    );
    let tilt = caditor_geometry::RigidTransform::rotation_about(
        Point3::new(0.0, 0.0, 1.0),
        Vector3::Y,
        0.15,
    )
    .unwrap();

    let cutter = slab.transformed(&tilt).unwrap();
    let cut = caditor_kernel::boolean(&ring, &cutter, caditor_kernel::BooleanOperation::Difference)
        .unwrap();
    let normal = tilt.apply_vector(Vector3::Z);

    let face = face_facing(&cut, normal);

    let (figure, exported) = outline::face_figure(&cut, face).unwrap();

    assert!(
        exported.approximated > 0,
        "{exported:?} {:?}",
        figure.shapes
    );
    assert!(
        figure
            .shapes
            .iter()
            .all(|(_, shape)| !matches!(shape, figure::Shape::Polyline(_))),
        "{:?}",
        figure.shapes
    );

    let drawing = crate::parse_dxf(dxf::encode(&figure).as_bytes()).unwrap();

    assert_eq!(drawing.curves.len(), exported.curves);
}

#[test]
fn several_faces_go_into_one_drawing_side_by_side() {
    let plate = rounded_plate();
    let other = block();
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("nest.dxf");

    let faces = [
        NamedFace {
            name: "Plate",
            solid: &plate,
            face: face_facing(&plate, Vector3::Z),
        },
        NamedFace {
            name: "Block",
            solid: &other,
            face: face_facing(&other, Vector3::Z),
        },
    ];

    let exported = export_faces(
        &path,
        &faces,
        SketchFormat::Dxf,
        &DrawingSheet::default(),
        &CancelToken::never(),
    )
    .unwrap();

    let single = outline::face_figure(&plate, faces[0].face).unwrap().1;
    let second = outline::face_figure(&other, faces[1].face).unwrap().1;

    assert_eq!(exported.faces, 2);
    assert_eq!(exported.curves, single.curves + second.curves);
    assert_eq!(exported.loops, single.loops + second.loops);

    let drawing = crate::parse_dxf(&std::fs::read(&path).unwrap()).unwrap();

    assert_eq!(drawing.curves.len(), exported.curves);

    let (first_part, second_part) = drawing.curves.split_at(single.curves);
    let reach = |curves: &[crate::DrawingCurve]| {
        curves
            .iter()
            .flat_map(|curve| match curve {
                crate::DrawingCurve::Point(point) => vec![*point],
                crate::DrawingCurve::Line { start, end } => vec![*start, *end],

                crate::DrawingCurve::Circle { center, radius } => {
                    vec![
                        *center - Vector2::splat(*radius),
                        *center + Vector2::splat(*radius),
                    ]
                }

                crate::DrawingCurve::Arc { center, start, .. } => {
                    let radius = center.distance(*start);
                    vec![
                        *center - Vector2::splat(radius),
                        *center + Vector2::splat(radius),
                    ]
                }

                crate::DrawingCurve::Spline { control_points } => control_points.clone(),
                crate::DrawingCurve::FitSpline { fit_points, .. } => fit_points.clone(),

                crate::DrawingCurve::Ellipse {
                    center,
                    major,
                    minor_radius,
                    ..
                } => {
                    let reach = major.length().max(*minor_radius);
                    vec![
                        *center - Vector2::splat(reach),
                        *center + Vector2::splat(reach),
                    ]
                }
            })
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), point| {
                (low.min(point.x), high.max(point.x))
            })
    };

    let (_, first_right) = reach(first_part);
    let (second_left, _) = reach(second_part);

    assert!(
        second_left >= first_right + 10.0 - 1e-6,
        "{first_right} {second_left}"
    );
}

#[test]
fn faces_are_drawn_as_seen_from_outside_with_z_or_y_up() {
    let solid = rounded_plate();
    let near = |a: Point2, b: Point2| a.distance(b) < 1e-9;
    let arc_center = |drawing: &crate::Drawing| {
        drawing.curves.iter().find_map(|curve| match curve {
            crate::DrawingCurve::Arc { center, .. } => Some(*center),
            _ => None,
        })
    };

    let (bottom, _) = exported_drawing(&solid, face_facing(&solid, Vector3::NEG_Z));
    let (front, front_exported) = exported_drawing(&solid, face_facing(&solid, Vector3::NEG_Y));

    assert!(near(arc_center(&bottom).unwrap(), Point2::new(-40.0, 10.0)));
    assert_eq!(front_exported.loops, 1);

    let corners: Vec<Point2> = front
        .curves
        .iter()
        .filter_map(|curve| match curve {
            crate::DrawingCurve::Line { start, end } => Some([*start, *end]),
            _ => None,
        })
        .flatten()
        .collect();

    for corner in [
        Point2::new(0.0, 0.0),
        Point2::new(40.0, 0.0),
        Point2::new(40.0, 10.0),
        Point2::new(0.0, 10.0),
    ] {
        assert!(
            corners.iter().any(|point| near(*point, corner)),
            "{corners:?}"
        );
    }
}

#[test]
fn a_face_exports_to_an_svg_grouping_its_outline_and_holes() {
    let solid = rounded_plate();
    let (figure, _) = outline::face_figure(&solid, face_facing(&solid, Vector3::Z)).unwrap();

    let text = svg::encode(&figure).unwrap();

    let outline = text.find(r#"<g id="Outline">"#).unwrap();
    let holes = text.find(r#"<g id="Holes">"#).unwrap();
    let circle = text.find(r#"<circle cx="20" cy="-10" r="4"/>"#).unwrap();

    assert!(outline < holes && holes < circle);
    assert!(text.contains(r#"<path d="M 40 0 A 10 10 0 "#), "{text}");
    assert!(text.contains(r#" 0 40 -20"/>"#), "{text}");
    assert_eq!(text.matches("<polyline ").count(), 1);
}

#[test]
fn a_curved_or_missing_face_writes_nothing() {
    let solid = rounded_plate();
    let curved = solid
        .faces()
        .map(|(id, _)| id)
        .find(|id| caditor_document::face_plane(&solid, *id).is_none())
        .unwrap();
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("curved.dxf");

    let result = export_face(
        &path,
        &solid,
        curved,
        SketchFormat::Dxf,
        &CancelToken::never(),
    );

    assert_eq!(result, Err(ExportError::FaceNotFlat));
    assert!(!path.exists());

    let top = face_facing(&solid, Vector3::Z);
    let cancelled = export_face(
        &path,
        &solid,
        top,
        SketchFormat::Svg,
        &CancelToken::new(|| true),
    );

    assert_eq!(cancelled, Err(ExportError::Cancelled));
    assert!(!path.exists());

    let written = export_face(&path, &solid, top, SketchFormat::Dxf, &CancelToken::never());

    assert_eq!(written.map(|exported| exported.curves), Ok(5));
    assert!(std::fs::read_to_string(&path).unwrap().contains("Holes"));
}

#[test]
fn an_elliptical_edge_keeps_its_arc_whichever_way_its_frame_faces() {
    let drawing = Plane::XY;
    let tilted = Vector3::new(1.0, 2.0, 0.0);
    let range = caditor_kernel::Interval::new(0.4, 2.5).unwrap();
    let near = |a: Point2, b: Point2| a.distance(b) < 1e-9;

    for normal in [Vector3::Z, Vector3::NEG_Z] {
        for (along_x, along_y) in [(8.0, 3.0), (3.0, 8.0)] {
            let frame = Plane::with_x_axis(Point3::new(5.0, -2.0, 0.0), normal, tilted).unwrap();
            let ellipse = caditor_kernel::Ellipse::new(frame, along_x, along_y).unwrap();
            let curve = caditor_kernel::Curve::Ellipse(ellipse);
            let on_drawing = |parameter: f64| drawing.to_local(curve.point(parameter));

            let arc =
                outline::ellipse_arc(&drawing, &frame, along_x, along_y, range, false).unwrap();

            assert!(arc.ratio <= 1.0);
            assert!((arc.major.length() - 8.0).abs() < 1e-12);

            let ends = [arc.point_at(arc.start), arc.point_at(arc.end)];

            for parameter in [range.start(), range.end()] {
                assert!(ends.iter().any(|end| near(*end, on_drawing(parameter))));
            }

            let middle = arc.point_at((arc.start + arc.end) / 2.0);

            assert!(near(middle, on_drawing(range.middle())));
        }
    }
}

fn bracket_properties() -> ModelProperties {
    ModelProperties {
        title: "Wall <bracket>".to_owned(),
        part_number: "BR-100".to_owned(),
        revision: "C".to_owned(),
        author: "Drafter".to_owned(),
        organisation: "Workshop".to_owned(),
        description: "Holds a shelf".to_owned(),
        notes: "Never exported".to_owned(),
    }
}

#[test]
fn a_3mf_carries_the_model_properties_it_has_names_for() {
    let block = block();
    let meshes = [mesh_of(&block, MeshResolution::Coarse)];

    let entries = unzip(&three_mf::encode(&meshes, &bracket_properties()).unwrap());
    let plain = unzip(&three_mf::encode(&meshes, &ModelProperties::default()).unwrap());

    let model = String::from_utf8(entries[MODEL_PATH].clone()).unwrap();
    let plain = String::from_utf8(plain[MODEL_PATH].clone()).unwrap();

    assert!(model.contains(r#"<metadata name="Title">Wall &lt;bracket&gt;</metadata>"#));
    assert!(model.contains(r#"<metadata name="Designer">Drafter</metadata>"#));
    assert!(model.contains(r#"<metadata name="Description">Holds a shelf</metadata>"#));
    assert!(model.contains(r#"<item objectid="1" partnumber="BR-100"/>"#));
    assert!(!model.contains("Never exported"));
    assert!(!plain.contains(r#"name="Title""#));
    assert!(plain.contains(r#"<item objectid="1"/>"#));
}

#[test]
fn a_3mf_of_several_bodies_leaves_the_part_number_off_its_items() {
    let block = block();
    let pin = pin();

    let meshes = [
        mesh_of(&block, MeshResolution::Coarse),
        mesh_of(&pin, MeshResolution::Coarse),
    ];

    let entries = unzip(&three_mf::encode(&meshes, &bracket_properties()).unwrap());

    let model = String::from_utf8(entries[MODEL_PATH].clone()).unwrap();

    assert!(!model.contains("partnumber"));
}

#[test]
fn a_glb_keeps_the_model_properties_in_its_asset_extras() {
    let block = block();
    let meshes = [mesh_of(&block, MeshResolution::Coarse)];

    let glb_with = glb(&gltf::encode(&meshes, &bracket_properties()).unwrap());
    let glb_without = glb(&gltf::encode(&meshes, &ModelProperties::default()).unwrap());

    let extras = &glb_with.json["asset"]["extras"];

    assert_eq!(extras["title"], "Wall <bracket>");
    assert_eq!(extras["partNumber"], "BR-100");
    assert_eq!(extras["revision"], "C");
    assert_eq!(extras["author"], "Drafter");
    assert_eq!(extras["organisation"], "Workshop");
    assert_eq!(extras["description"], "Holds a shelf");
    assert!(extras.get("notes").is_none());
    assert!(glb_without.json["asset"].get("extras").is_none());
}

#[test]
fn an_obj_names_the_model_properties_in_its_header() {
    let block = block();
    let meshes = [mesh_of(&block, MeshResolution::Coarse)];

    let text =
        String::from_utf8(obj::encode(&meshes, None, &bracket_properties()).unwrap()).unwrap();
    let header: Vec<&str> = text
        .lines()
        .take_while(|line| line.starts_with('#'))
        .collect();

    assert_eq!(
        header[1..],
        [
            "# Title: Wall <bracket>",
            "# Part number: BR-100",
            "# Revision: C",
            "# Author: Drafter",
            "# Organisation: Workshop",
            "# Description: Holds a shelf",
        ]
    );
}

#[test]
fn a_step_export_names_its_product_and_header_from_the_model_properties() {
    let dir = TempDir::new().unwrap();
    let block = block();
    let path = dir.path().join("bracket.step");
    let bodies = [ExportBody {
        name: "Extrude 1",
        solid: &block,
        look: None,
        group: None,
        threads: &[],
        faces: &[],
    }];

    export_bodies(
        &path,
        ExportFormat::Step,
        &MeshOptions {
            resolution: MeshResolution::Standard,
            ..MeshOptions::default()
        },
        &bodies,
        &bracket_properties(),
        &CancelToken::never(),
    )
    .unwrap();

    let step = std::fs::read_to_string(&path).unwrap();

    assert!(step.contains("FILE_DESCRIPTION(('Holds a shelf'),'2;1');"));
    assert!(step.contains(",('Drafter'),('Workshop'),"));
    assert!(step.contains("=PRODUCT('BR-100','Wall <bracket>','Holds a shelf',("));
    assert!(step.contains("=PRODUCT_DEFINITION_FORMATION('C','',"));
    assert!(!step.contains("Never exported"));
}

#[test]
fn sketches_and_faces_nest_into_one_drawing() {
    let plate = rounded_plate();
    let mut sketch = Sketch::new(Plane::XY);

    sketch.add_line(Point2::ZERO, Point2::new(30.0, 0.0));
    sketch.add_circle(Point2::new(15.0, 10.0), 5.0);

    let dir = TempDir::new().unwrap();
    let path = dir.path().join("mixed.dxf");
    let face = face_facing(&plate, Vector3::Z);
    let sheet = DrawingSheet {
        layout: SheetLayout::Nested(Nesting::new(200.0, 5.0, true).unwrap()),
        annotations: Annotations::Included,
        ..DrawingSheet::default()
    };

    let exported = export_drawing(
        &path,
        &[NamedSketch {
            name: "Bracket",
            sketch: &sketch,
        }],
        &[NamedFace {
            name: "Plate",
            solid: &plate,
            face,
        }],
        SketchFormat::Dxf,
        &sheet,
        &CancelToken::never(),
    )
    .unwrap();

    let outlined = outline::face_figure(&plate, face).unwrap().1;

    assert_eq!(exported.sketches.sketches, 1);
    assert_eq!(exported.sketches.curves, 2);
    assert_eq!(exported.faces.faces, 1);
    assert_eq!(exported.faces.curves, outlined.curves);
    assert_eq!(exported.too_wide, 0);

    let drawing = crate::parse_dxf(&std::fs::read(&path).unwrap()).unwrap();

    assert_eq!(drawing.curves.len(), 2 + outlined.curves);
    assert!(drawing.layers.iter().any(|layer| layer == "0"));
    assert!(drawing.layers.iter().any(|layer| layer == "Outline"));
    assert!(
        drawing.notes.iter().any(|note| note.contains("2 texts")),
        "{:?}",
        drawing.notes
    );
    assert_eq!(
        export_drawing(
            &path,
            &[],
            &[],
            SketchFormat::Dxf,
            &sheet,
            &CancelToken::never()
        ),
        Err(ExportError::NoCurves)
    );
}

fn thread_of(designation: &str, side: ThreadSide) -> ExportThread {
    ExportThread {
        designation: designation.to_owned(),
        side,
        pitch: 1.25,
        start: Point3::new(5.0, 5.0, 10.0),
        direction: -Vector3::Z,
        length: 8.5,
    }
}

#[test]
fn a_3mf_object_carries_its_threads_as_metadata_in_the_caditor_namespace() {
    let block = block();
    let pin = pin();
    let threads = [
        thread_of("M8x1.25-6H & <more>", ThreadSide::Internal),
        thread_of("M6-6g", ThreadSide::External),
    ];

    let mut meshes = [
        mesh_of(&block, MeshResolution::Coarse),
        mesh_of(&pin, MeshResolution::Coarse),
    ];

    meshes[0].threads = &threads;

    let entries = unzip(&three_mf::encode(&meshes, &ModelProperties::default()).unwrap());

    let model = String::from_utf8(entries[MODEL_PATH].clone()).unwrap();
    let document = roxmltree::Document::parse(&model).unwrap();
    let root = document.root_element();

    assert_eq!(
        root.lookup_namespace_uri(Some("caditor")),
        Some(three_mf::CADITOR_NAMESPACE)
    );
    assert_eq!(three_mf::CADITOR_NAMESPACE, "urn:caditor:3mf");

    let objects: Vec<_> = document
        .descendants()
        .filter(|node| node.has_tag_name("object"))
        .collect();

    assert_eq!(objects.len(), 2);

    let groups: Vec<_> = objects
        .iter()
        .map(|object| {
            object
                .children()
                .filter(|child| child.has_tag_name("metadatagroup"))
                .count()
        })
        .collect();

    assert_eq!(groups, [1, 0]);

    let children: Vec<_> = objects[0]
        .children()
        .filter(|child| child.is_element())
        .map(|child| child.tag_name().name())
        .collect();

    assert_eq!(children, ["metadatagroup", "mesh"]);

    let entries: Vec<(&str, &str)> = objects[0]
        .children()
        .find(|child| child.has_tag_name("metadatagroup"))
        .unwrap()
        .children()
        .filter(|child| child.is_element())
        .map(|entry| {
            assert!(entry.has_tag_name("metadata"));
            assert_eq!(entry.attribute("preserve"), Some("1"));
            (entry.attribute("name").unwrap(), entry.text().unwrap())
        })
        .collect();

    assert_eq!(
        entries,
        [
            ("caditor:thread.1.designation", "M8x1.25-6H & <more>"),
            ("caditor:thread.1.side", "internal"),
            ("caditor:thread.1.pitch", "1.25"),
            ("caditor:thread.1.length", "8.5"),
            ("caditor:thread.1.start", "5 5 10"),
            ("caditor:thread.1.direction", "0 0 -1"),
            ("caditor:thread.2.designation", "M6-6g"),
            ("caditor:thread.2.side", "external"),
            ("caditor:thread.2.pitch", "1.25"),
            ("caditor:thread.2.length", "8.5"),
            ("caditor:thread.2.start", "5 5 10"),
            ("caditor:thread.2.direction", "0 0 -1"),
        ]
    );

    let mut names: Vec<&str> = entries.iter().map(|(name, _)| *name).collect();

    names.sort_unstable();
    names.dedup();

    assert_eq!(names.len(), entries.len());
}

#[test]
fn a_3mf_without_threads_is_byte_for_byte_what_it_was() {
    let block = block();
    let threads = [thread_of("M6-6H", ThreadSide::Internal)];
    let plain = [mesh_of(&block, MeshResolution::Coarse)];
    let mut threaded = [mesh_of(&block, MeshResolution::Coarse)];

    threaded[0].threads = &threads;

    let without = three_mf::encode(&plain, &ModelProperties::default()).unwrap();
    let with = three_mf::encode(&threaded, &ModelProperties::default()).unwrap();
    let again = three_mf::encode(&plain, &ModelProperties::default()).unwrap();

    assert_eq!(without, again);

    let without = String::from_utf8(unzip(&without)[MODEL_PATH].clone()).unwrap();
    let with = String::from_utf8(unzip(&with)[MODEL_PATH].clone()).unwrap();

    assert!(!without.contains(three_mf::CADITOR_NAMESPACE));
    assert!(!without.contains("metadatagroup"));
    assert!(!without.contains("xmlns:"));

    let group_start = with.find("<metadatagroup>").unwrap();
    let group_end = with.find("</metadatagroup>").unwrap() + "</metadatagroup>".len();
    let declaration = format!(r#" xmlns:caditor="{}""#, three_mf::CADITOR_NAMESPACE);

    let stripped =
        format!("{}{}", &with[..group_start], &with[group_end..]).replace(&declaration, "");

    assert_eq!(stripped, without);
}

fn sheet_lines(
    drawing: &caditor_document::Drawing,
    solids: &[&Solid],
) -> Vec<caditor_document::ViewLines> {
    drawing
        .views
        .iter()
        .map(|view| caditor_document::drawing_view(*view, solids).unwrap())
        .chain(drawing.sections.iter().map(|section| {
            let cut = section
                .principal_cut(caditor_document::ResolvedPlace::Offset(20.0))
                .unwrap();
            caditor_document::section_view(section, cut, solids).unwrap()
        }))
        .collect()
}

#[test]
fn a_drawing_sheet_writes_its_views_and_title_block_as_pdf_svg_and_dxf() {
    let (block, pin) = (block(), pin());
    let drawing = caditor_document::Drawing::new(
        caditor_document::DrawingId::from_raw(0),
        "Sheet".to_owned(),
    );

    let lines = sheet_lines(&drawing, &[&block, &pin]);
    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let fields = caditor_document::TitleFields {
        title: "Bracket".to_owned(),
        ..caditor_document::TitleFields::default()
    };

    let plan = caditor_document::lay_out_sheet(&drawing, &fields, &extents, &BTreeMap::new());
    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .filter_map(|placed| {
            Some(SheetView {
                placed: *placed,
                lines: lines.iter().find(|lines| lines.view == placed.view)?,
            })
        })
        .collect();
    let folder = TempDir::new().unwrap();
    let path = |format: SheetFormat| folder.path().join(format!("sheet.{}", format.extension()));

    let written: Vec<SheetExported> = SheetFormat::ALL
        .into_iter()
        .map(|format| {
            export_sheet(
                &path(format),
                &plan,
                &views,
                true,
                format,
                &CancelToken::never(),
            )
            .unwrap()
        })
        .collect();
    let without_hidden = export_sheet(
        &path(SheetFormat::Svg),
        &plan,
        &views,
        false,
        SheetFormat::Svg,
        &CancelToken::never(),
    )
    .unwrap();
    let svg = std::fs::read_to_string(path(SheetFormat::Svg)).unwrap();
    let dxf = std::fs::read(path(SheetFormat::Dxf)).unwrap();
    let pdf = std::fs::read(path(SheetFormat::Pdf)).unwrap();
    let pdf_text = String::from_utf8_lossy(&pdf);
    let start_of_table: usize = pdf_text
        .rsplit("startxref\n")
        .next()
        .and_then(|rest| rest.lines().next())
        .and_then(|number| number.parse().ok())
        .unwrap();
    let read_back = crate::parse_dxf(&dxf).unwrap();

    let first = written[0];

    assert_eq!(first.views, 4);
    assert!(first.visible > 0 && first.hidden > 0);
    assert!(written.iter().all(|exported| *exported == first));
    assert_eq!(without_hidden.hidden, 0);
    assert_eq!(without_hidden.visible, first.visible);
    assert!(svg.contains(r#"width="420mm" height="297mm" viewBox="0 -297 420 297""#));
    assert!(!svg.contains(r#"id="Hidden""#));
    assert!(svg.contains(">Bracket</text>"));
    assert!(pdf.starts_with(b"%PDF-1.4"));
    assert!(pdf_text.ends_with("%%EOF\n"));

    let table = String::from_utf8(pdf[start_of_table..].to_vec()).unwrap();

    assert!(table.starts_with("xref"));

    for (index, line) in table.lines().skip(3).take(5).enumerate() {
        let offset: usize = line[..10].parse().unwrap();

        assert!(pdf[offset..].starts_with(format!("{} 0 obj", index + 1).as_bytes()));
    }

    assert!(read_back.layers.iter().any(|layer| layer == "Visible"));
    assert!(read_back.layers.iter().any(|layer| layer == "Frame"));
    assert!(!read_back.construction.is_empty());
}

fn sheet_written_as(
    drawing: &caditor_document::Drawing,
    solids: &[&Solid],
    folder: &Path,
) -> (caditor_document::SheetPlan, String, String, String) {
    let lines = sheet_lines(drawing, solids);
    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let fields = caditor_document::TitleFields::of(&ModelProperties::default(), "Bracket", drawing);

    let plan = caditor_document::lay_out_sheet(drawing, &fields, &extents, &BTreeMap::new());
    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .filter_map(|placed| {
            Some(SheetView {
                placed: *placed,
                lines: lines.iter().find(|lines| lines.view == placed.view)?,
            })
        })
        .collect();

    let read = |format: SheetFormat| {
        let path = folder.join(format!("sheet.{}", format.extension()));

        export_sheet(&path, &plan, &views, true, format, &CancelToken::never()).unwrap();
        String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned()
    };

    let (pdf, svg, dxf) = (
        read(SheetFormat::Pdf),
        read(SheetFormat::Svg),
        read(SheetFormat::Dxf),
    );
    (plan, pdf, svg, dxf)
}

#[test]
fn a_drawings_revision_table_is_written_above_the_title_block_as_pdf_svg_and_dxf() {
    let (block, pin) = (block(), pin());
    let mut drawing = caditor_document::Drawing::new(
        caditor_document::DrawingId::from_raw(0),
        "Sheet".to_owned(),
    );
    let folder = TempDir::new().unwrap();

    let (bare, bare_pdf, bare_svg, _) = sheet_written_as(&drawing, &[&block, &pin], folder.path());

    drawing.revisions = vec![
        caditor_document::DrawingRevision {
            mark: "A".to_owned(),
            description: "First issue".to_owned(),
            date: "2026-11-02".to_owned(),
            approved: "Lead".to_owned(),
        },
        caditor_document::DrawingRevision {
            mark: "B".to_owned(),
            description: "Bore widened".to_owned(),
            date: "2026-12-14".to_owned(),
            approved: String::new(),
        },
    ];

    let (plan, pdf, svg, dxf) = sheet_written_as(&drawing, &[&block, &pin], folder.path());
    let table = plan.revision_table.unwrap();
    let top_rule = format!(
        "{} {} m\n{} {} l\n",
        table.min().x,
        table.max().y,
        table.max().x,
        table.max().y
    );
    let fills = |pdf: &str| pdf.lines().filter(|line| *line == "f").count();
    let written: Vec<&str> = plan
        .texts
        .iter()
        .map(|text| text.content.as_str())
        .collect();

    assert_eq!(bare.revision_table, None);
    assert_eq!(
        (table.min().x, table.min().y, table.max().x, table.max().y),
        (230.0, 46.0, 410.0, 64.0)
    );

    for content in [
        "Rev.",
        "Description",
        "Date",
        "Approved",
        "First issue",
        "2026-11-02",
        "Lead",
        "Bore widened",
        "2026-12-14",
    ] {
        assert!(written.contains(&content), "{content}");
        assert!(svg.contains(&format!(">{content}</text>")), "{content}");
        assert!(dxf.contains(&format!("\n{content}\n")), "{content}");
        assert!(
            !bare_svg.contains(&format!(">{content}</text>")),
            "{content}"
        );
    }

    assert_eq!(
        written.iter().filter(|content| **content == "B").count(),
        2,
        "the newest mark stands in its row and in the title block"
    );
    assert!(pdf.contains(&top_rule), "{top_rule}");
    assert!(!bare_pdf.contains(&top_rule));
    assert!(fills(&pdf) > fills(&bare_pdf));
}

#[test]
fn a_section_view_is_written_hatched_with_its_cutting_line_on_its_parent() {
    let (block, pin) = (block(), pin());
    let mut drawing = caditor_document::Drawing::new(
        caditor_document::DrawingId::from_raw(0),
        "Sections".to_owned(),
    );

    drawing.sections = vec![caditor_document::SectionView {
        letter: 'A',
        parent: caditor_document::StandardView::Front,
        plane: caditor_document::SectionPlane::Yz,
        place: caditor_document::SectionPlace::offset(20.0),
        reversed: false,
        extent: caditor_document::SectionExtent::Full,
    }];

    let lines = sheet_lines(&drawing, &[&block, &pin]);
    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let cuts = lines
        .iter()
        .filter_map(|lines| match (lines.view, &lines.section) {
            (caditor_document::DrawnView::Section(letter), Some(section)) => {
                Some((letter, section.sheet_cut()))
            }

            _ => None,
        })
        .collect();

    let plan = caditor_document::lay_out_sheet(
        &drawing,
        &caditor_document::TitleFields::default(),
        &extents,
        &cuts,
    );
    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .filter_map(|placed| {
            Some(SheetView {
                placed: *placed,
                lines: lines.iter().find(|lines| lines.view == placed.view)?,
            })
        })
        .collect();
    let folder = TempDir::new().unwrap();
    let path = |format: SheetFormat| folder.path().join(format!("sheet.{}", format.extension()));

    let written: Vec<SheetExported> = SheetFormat::ALL
        .into_iter()
        .map(|format| {
            export_sheet(
                &path(format),
                &plan,
                &views,
                true,
                format,
                &CancelToken::never(),
            )
            .unwrap()
        })
        .collect();
    let svg = std::fs::read_to_string(path(SheetFormat::Svg)).unwrap();
    let dxf = std::fs::read(path(SheetFormat::Dxf)).unwrap();
    let dxf_text = String::from_utf8_lossy(&dxf);
    let pdf = std::fs::read(path(SheetFormat::Pdf)).unwrap();
    let pdf_text = String::from_utf8_lossy(&pdf);
    let read_back = crate::parse_dxf(&dxf).unwrap();

    assert_eq!(plan.cutting.len(), 1);
    assert!(plan.unmarked.is_empty());
    assert_eq!(written[0].views, 5);
    assert!(written[0].hatching > 0);
    assert!(written.iter().all(|exported| *exported == written[0]));
    assert!(svg.contains(r#"<g id="Hatching""#));
    assert!(svg.contains(r#"<g id="Cutting""#));
    assert!(svg.contains(">A\u{2013}A</text>"));
    assert!(dxf_text.contains("DASHDOT"));
    assert!(read_back.layers.iter().any(|layer| layer == "Hatching"));
    assert!(read_back.layers.iter().any(|layer| layer == "Cutting"));
    assert!(pdf_text.contains("[12 3 0.5 3] 0 d"));
}

#[test]
fn a_half_section_is_written_hatched_on_its_cut_half_with_its_symmetry_line_as_a_centre_line() {
    let block = block();
    let mut drawing = caditor_document::Drawing::new(
        caditor_document::DrawingId::from_raw(0),
        "Half section".to_owned(),
    );

    drawing.sections = vec![caditor_document::SectionView {
        letter: 'A',
        parent: caditor_document::StandardView::Front,
        plane: caditor_document::SectionPlane::Yz,
        place: caditor_document::SectionPlace::offset(20.0),
        reversed: false,
        extent: caditor_document::SectionExtent::Half(caditor_document::HalfSection::default()),
    }];

    let lines = sheet_lines(&drawing, &[&block]);
    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let cuts = lines
        .iter()
        .filter_map(|lines| match (lines.view, &lines.section) {
            (caditor_document::DrawnView::Section(letter), Some(section)) => {
                Some((letter, section.sheet_cut()))
            }

            _ => None,
        })
        .collect();

    let plan = caditor_document::lay_out_sheet(
        &drawing,
        &caditor_document::TitleFields::default(),
        &extents,
        &cuts,
    );
    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .filter_map(|placed| {
            Some(SheetView {
                placed: *placed,
                lines: lines.iter().find(|lines| lines.view == placed.view)?,
            })
        })
        .collect();
    let section = views
        .iter()
        .find(|view| view.placed.view == caditor_document::DrawnView::Section('A'))
        .unwrap();
    let axis_x = section.placed.on_sheet(Point2::new(10.0, 0.0)).x;

    let (figure, exported) = super::drawing_sheet::sheet_figure(&plan, &views, true);
    let on = |wanted: Layer| {
        figure
            .shapes
            .iter()
            .filter(move |(layer, _)| *layer == wanted)
            .filter_map(|(_, shape)| match shape {
                Shape::Line(from, to) => Some((*from, *to)),
                _ => None,
            })
    };
    let centre: Vec<(Point2, Point2)> = on(Layer::Centre).collect();
    let hatching: Vec<(Point2, Point2)> = on(Layer::Hatching).collect();
    let folder = TempDir::new().unwrap();
    let svg_path = folder.path().join("half.svg");

    export_sheet(
        &svg_path,
        &plan,
        &views,
        true,
        SheetFormat::Svg,
        &CancelToken::never(),
    )
    .unwrap();

    let svg = std::fs::read_to_string(&svg_path).unwrap();

    assert_eq!(centre.len(), 1);
    assert!((centre[0].0.x - axis_x).abs() < 1e-9 && (centre[0].1.x - axis_x).abs() < 1e-9);
    assert!(exported.hatching > 0);
    assert!(
        hatching
            .iter()
            .all(|(from, to)| from.x >= axis_x - 1e-9 && to.x >= axis_x - 1e-9)
    );
    assert_eq!(plan.cutting.len(), 1);
    assert!(svg.contains(r#"<g id="Centre lines""#));
}

#[test]
fn an_auxiliary_view_is_written_with_its_letter_and_the_arrow_on_its_parent() {
    let (block, pin) = (block(), pin());

    let solids = [&block, &pin];
    let slope = Vector3::new(1.0, 0.0, 1.0).normalize();
    let mut drawing = caditor_document::Drawing::new(
        caditor_document::DrawingId::from_raw(0),
        "Auxiliary".to_owned(),
    );
    let auxiliary = caditor_document::AuxiliaryView {
        letter: 'A',
        parent: caditor_document::StandardView::Front,
        face: caditor_document::FaceAttachment {
            body: caditor_document::FeatureId::from_raw(1),
            face: caditor_kernel::FaceReference::new(
                caditor_kernel::FaceName::from_digest(7),
                None,
                [],
            ),
        },
        partial: false,
    };
    let resolved = caditor_document::ResolvedAuxiliary {
        face: Plane::new(Point3::new(40.0, 0.0, 10.0), slope).unwrap(),
    };

    drawing.auxiliaries = vec![auxiliary.clone()];
    drawing.positions.insert(
        caditor_document::DrawnView::Auxiliary('A'),
        Point2::new(-120.0, -80.0),
    );

    let mut lines = sheet_lines(&drawing, &solids);

    let bodies = [
        (caditor_document::FeatureId::from_raw(1), &block),
        (caditor_document::FeatureId::from_raw(2), &pin),
    ];

    lines.push(caditor_document::auxiliary_view(&auxiliary, resolved, &bodies).unwrap());

    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let cuts = BTreeMap::from([('A', resolved.face.into())]);

    let plan = caditor_document::lay_out_sheet(
        &drawing,
        &caditor_document::TitleFields::default(),
        &extents,
        &cuts,
    );
    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .filter_map(|placed| {
            Some(SheetView {
                placed: *placed,
                lines: lines.iter().find(|lines| lines.view == placed.view)?,
            })
        })
        .collect();
    let folder = TempDir::new().unwrap();
    let path = |format: SheetFormat| folder.path().join(format!("sheet.{}", format.extension()));

    let written: Vec<SheetExported> = SheetFormat::ALL
        .into_iter()
        .map(|format| {
            export_sheet(
                &path(format),
                &plan,
                &views,
                true,
                format,
                &CancelToken::never(),
            )
            .unwrap()
        })
        .collect();
    let svg = std::fs::read_to_string(path(SheetFormat::Svg)).unwrap();
    let dxf = std::fs::read(path(SheetFormat::Dxf)).unwrap();
    let read_back = crate::parse_dxf(&dxf).unwrap();
    let pdf = std::fs::read(path(SheetFormat::Pdf)).unwrap();

    assert!(!plan.projection('A').unwrap().aligned);
    assert!(plan.unmarked.is_empty());
    assert_eq!(written[0].views, 5);
    assert!(written.iter().all(|exported| *exported == written[0]));
    assert_eq!(svg.matches(">A</text>").count(), 2);
    assert!(read_back.layers.iter().any(|layer| layer == "Visible"));
    assert!(pdf.starts_with(b"%PDF-1.4"));
}

fn chamfered_block() -> Solid {
    let corners = [
        Point2::new(0.0, 0.0),
        Point2::new(40.0, 0.0),
        Point2::new(40.0, 10.0),
        Point2::new(30.0, 20.0),
        Point2::new(0.0, 20.0),
    ];
    let lines: Vec<ProfileCurve> = (0..5)
        .map(|index| {
            ProfileCurve::line(
                index,
                corners[index as usize],
                corners[(index as usize + 1) % 5],
            )
        })
        .collect();
    extruded(&lines, 10.0)
}

fn sheet_of_auxiliary(
    auxiliary: &caditor_document::AuxiliaryView,
    resolved: caditor_document::ResolvedAuxiliary,
    solid: &Solid,
    folder: &Path,
) -> (SheetExported, String, Vec<u8>) {
    let mut drawing = caditor_document::Drawing::new(
        caditor_document::DrawingId::from_raw(0),
        "Partial".to_owned(),
    );

    drawing.views = [caditor_document::StandardView::Top].into_iter().collect();
    drawing.auxiliaries = vec![auxiliary.clone()];

    let mut lines = sheet_lines(&drawing, &[solid]);

    lines.push(
        caditor_document::auxiliary_view(auxiliary, resolved, &[(auxiliary.face.body, solid)])
            .unwrap(),
    );

    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let cuts = BTreeMap::from([('A', resolved.face.into())]);

    let plan = caditor_document::lay_out_sheet(
        &drawing,
        &caditor_document::TitleFields::default(),
        &extents,
        &cuts,
    );
    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .filter_map(|placed| {
            Some(SheetView {
                placed: *placed,
                lines: lines.iter().find(|lines| lines.view == placed.view)?,
            })
        })
        .collect();
    let svg_path = folder.join("sheet.svg");
    let dxf_path = folder.join("sheet.dxf");

    let exported = export_sheet(
        &svg_path,
        &plan,
        &views,
        true,
        SheetFormat::Svg,
        &CancelToken::never(),
    )
    .unwrap();

    export_sheet(
        &dxf_path,
        &plan,
        &views,
        true,
        SheetFormat::Dxf,
        &CancelToken::never(),
    )
    .unwrap();
    (
        exported,
        std::fs::read_to_string(svg_path).unwrap(),
        std::fs::read(dxf_path).unwrap(),
    )
}

#[test]
fn a_partial_auxiliary_view_is_written_with_its_break_lines_thin_on_their_own_layer() {
    let solid = chamfered_block();
    let body = caditor_document::FeatureId::from_raw(1);
    let slope = Vector3::new(1.0, 1.0, 0.0).normalize();

    let (face, _) = solid
        .faces()
        .filter_map(|(face, _)| caditor_document::FaceAttachment::capture(body, &solid, face))
        .find(|(_, plane)| (plane.normal() - slope).length() < 1e-9)
        .unwrap();
    let whole = caditor_document::AuxiliaryView {
        letter: 'A',
        parent: caditor_document::StandardView::Top,
        face,
        partial: false,
    };
    let partial = caditor_document::AuxiliaryView {
        partial: true,
        ..whole.clone()
    };
    let resolved = caditor_document::ResolvedAuxiliary {
        face: Plane::new(Point3::new(35.0, 15.0, 5.0), slope).unwrap(),
    };
    let folder = TempDir::new().unwrap();

    let (all, _, _) = sheet_of_auxiliary(&whole, resolved, &solid, folder.path());
    let (broken, svg, dxf) = sheet_of_auxiliary(&partial, resolved, &solid, folder.path());
    let read_back = crate::parse_dxf(&dxf).unwrap();
    let dxf = String::from_utf8(dxf).unwrap();
    let group = svg
        .split(r#"<g id="Break lines" stroke-width="0.25">"#)
        .nth(1)
        .and_then(|after| after.split("</g>").next())
        .unwrap();

    assert_eq!(all.breaks, 0);
    assert_eq!(broken.breaks, 2);
    assert!(broken.visible < all.visible);
    assert_eq!(group.matches("<polyline").count(), 2, "{svg}");
    assert!(dxf.contains("\n  2\nBreak lines\n"), "{dxf}");
    assert!(read_back.layers.iter().any(|layer| layer == "Break lines"));
}

#[test]
fn detail_views_are_written_clipped_with_their_circles_and_labels() {
    let (block, pin) = (block(), pin());

    let solids = [&block, &pin];
    let mut drawing = caditor_document::Drawing::new(
        caditor_document::DrawingId::from_raw(0),
        "Details".to_owned(),
    );

    drawing.sections = vec![caditor_document::SectionView {
        letter: 'A',
        parent: caditor_document::StandardView::Front,
        plane: caditor_document::SectionPlane::Yz,
        place: caditor_document::SectionPlace::offset(20.0),
        reversed: false,
        extent: caditor_document::SectionExtent::Full,
    }];

    let mut lines = sheet_lines(&drawing, &solids);
    let circle_in = |view: caditor_document::DrawnView| {
        let bounds = lines
            .iter()
            .find(|lines| lines.view == view)
            .and_then(|lines| lines.bounds)
            .unwrap();
        (bounds.center(), bounds.size().min_element() / 4.0)
    };
    let (front_centre, front_radius) = circle_in(caditor_document::DrawnView::Standard(
        caditor_document::StandardView::Front,
    ));
    let (section_centre, section_radius) = circle_in(caditor_document::DrawnView::Section('A'));

    drawing.details = vec![
        caditor_document::DetailView {
            letter: 'B',
            parent: caditor_document::DetailParent::Standard(caditor_document::StandardView::Front),
            centre: front_centre,
            radius: front_radius,
            scale: caditor_document::DetailScale::Enlarged,
        },
        caditor_document::DetailView {
            letter: 'C',
            parent: caditor_document::DetailParent::Section('A'),
            centre: section_centre,
            radius: section_radius,
            scale: caditor_document::DetailScale::Ratio(caditor_document::ScaleRatio::new(5, 1)),
        },
    ];

    for detail in &drawing.details {
        let parent = lines
            .iter()
            .find(|lines| lines.view == detail.parent.drawn())
            .unwrap();
        let enlarged = caditor_document::detail_view(detail, parent).unwrap();

        lines.push(enlarged);
    }

    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let cuts = lines
        .iter()
        .filter_map(|lines| match (lines.view, &lines.section) {
            (caditor_document::DrawnView::Section(letter), Some(section)) => {
                Some((letter, section.sheet_cut()))
            }

            _ => None,
        })
        .collect();

    let plan = caditor_document::lay_out_sheet(
        &drawing,
        &caditor_document::TitleFields::default(),
        &extents,
        &cuts,
    );
    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .filter_map(|placed| {
            Some(SheetView {
                placed: *placed,
                lines: lines.iter().find(|lines| lines.view == placed.view)?,
            })
        })
        .collect();
    let folder = TempDir::new().unwrap();
    let path = |format: SheetFormat| folder.path().join(format!("sheet.{}", format.extension()));

    let written: Vec<SheetExported> = SheetFormat::ALL
        .into_iter()
        .map(|format| {
            export_sheet(
                &path(format),
                &plan,
                &views,
                true,
                format,
                &CancelToken::never(),
            )
            .unwrap()
        })
        .collect();
    let svg = std::fs::read_to_string(path(SheetFormat::Svg)).unwrap();
    let dxf = std::fs::read(path(SheetFormat::Dxf)).unwrap();
    let pdf = std::fs::read(path(SheetFormat::Pdf)).unwrap();
    let read_back = crate::parse_dxf(&dxf).unwrap();
    let section_hatching = {
        let placed = plan
            .views
            .iter()
            .find(|placed| placed.view == caditor_document::DrawnView::Section('A'))
            .unwrap();
        let section = lines
            .iter()
            .find(|lines| lines.view == placed.view)
            .unwrap();
        caditor_document::drawn_hatching(section, placed, &plan.value_gaps()).len()
    };
    let label = drawing.details[0].label_at(plan.scale.factor());

    assert_eq!(written[0].views, 7);
    assert!(written.iter().all(|exported| *exported == written[0]));
    assert!(written[0].hatching > section_hatching);
    assert!(svg.contains(&format!(">{label}</text>")), "{svg}");
    assert!(svg.contains(">C (5:1)</text>"));
    assert!(svg.contains(">B</text>"));
    assert!(svg.matches("<circle").count() >= 4);
    assert!(pdf.starts_with(b"%PDF-1.4"));
    assert!(read_back.layers.iter().any(|layer| layer == "Hatching"));
}

fn sheet_written(
    drawing: &caditor_document::Drawing,
    lines: &[caditor_document::ViewLines],
    folder: &Path,
) -> (caditor_document::SheetPlan, Vec<SheetExported>, Aabb2) {
    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let cuts = lines
        .iter()
        .filter_map(|lines| match (lines.view, &lines.section) {
            (caditor_document::DrawnView::Section(letter), Some(section)) => {
                Some((letter, section.sheet_cut()))
            }

            _ => None,
        })
        .collect();

    let plan = caditor_document::lay_out_sheet(
        drawing,
        &caditor_document::TitleFields::default(),
        &extents,
        &cuts,
    );
    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .filter_map(|placed| {
            Some(SheetView {
                placed: *placed,
                lines: lines.iter().find(|lines| lines.view == placed.view)?,
            })
        })
        .collect();
    let front: Vec<SheetView<'_>> = views
        .iter()
        .filter(|view| {
            view.placed.view
                == caditor_document::DrawnView::Standard(caditor_document::StandardView::Front)
        })
        .copied()
        .collect();
    let bare = caditor_document::SheetPlan {
        marks: Vec::new(),
        texts: Vec::new(),
        cutting: Vec::new(),
        ..plan.clone()
    };

    let written = SheetFormat::ALL
        .into_iter()
        .map(|format| {
            export_sheet(
                &folder.join(format!("sheet.{}", format.extension())),
                &plan,
                &views,
                true,
                format,
                &CancelToken::never(),
            )
            .unwrap()
        })
        .collect();
    let front_bounds = super::drawing_sheet::sheet_figure(&bare, &front, true)
        .0
        .bounds()
        .unwrap();
    (plan, written, front_bounds)
}

#[test]
fn cropped_views_are_written_with_only_what_their_crops_keep() {
    let (block, pin) = (block(), pin());
    let mut drawing = caditor_document::Drawing::new(
        caditor_document::DrawingId::from_raw(0),
        "Cropped".to_owned(),
    );
    let front = caditor_document::DrawnView::Standard(caditor_document::StandardView::Front);

    drawing.views = [caditor_document::StandardView::Front]
        .into_iter()
        .collect();
    drawing.scale = caditor_document::DrawingScale::Ratio(caditor_document::ScaleRatio::new(1, 1));
    drawing.sections = vec![caditor_document::SectionView {
        letter: 'A',
        parent: caditor_document::StandardView::Front,
        plane: caditor_document::SectionPlane::Yz,
        place: caditor_document::SectionPlace::offset(20.0),
        reversed: false,
        extent: caditor_document::SectionExtent::Full,
    }];

    let whole = sheet_lines(&drawing, &[&block, &pin]);
    let mut cropped = Vec::new();

    for lines in &whole {
        let bounds = lines.bounds.unwrap();
        let crop =
            caditor_document::ViewCrop::spanning(bounds.min(), bounds.min() + bounds.size() * 0.6);

        drawing.crops.insert(lines.view, crop);
        cropped.push(caditor_document::cropped_view(lines, crop).unwrap());
    }

    let folder = TempDir::new().unwrap();
    let uncut = TempDir::new().unwrap();

    let (plan, written, front_bounds) = sheet_written(&drawing, &cropped, folder.path());
    let (_, whole_written, whole_front) = sheet_written(&drawing, &whole, uncut.path());

    let placed = plan.placed(front).unwrap().extent;
    let svg = std::fs::read_to_string(folder.path().join("sheet.svg")).unwrap();
    let dxf = std::fs::read(folder.path().join("sheet.dxf")).unwrap();
    let pdf = std::fs::read(folder.path().join("sheet.pdf")).unwrap();
    let close = |left: Point2, right: Point2| (left - right).length() < 1e-6;

    assert!(written.iter().all(|exported| *exported == written[0]));
    assert_eq!(written[0].views, 2);
    assert!(written[0].hatching < whole_written[0].hatching);
    assert!(written[0].hatching > 0);
    assert!(close(front_bounds.min(), placed.min()));
    assert!(close(front_bounds.max(), placed.max()));

    let crop = drawing.crops.get(&front).unwrap();
    let placed_front = plan.placed(front).unwrap();

    let crop_low = placed_front.on_sheet(crop.min) - Vector2::splat(1e-6);
    let crop_high = placed_front.on_sheet(crop.max) + Vector2::splat(1e-6);

    assert!(front_bounds.min().cmpge(crop_low).all() && front_bounds.max().cmple(crop_high).all());
    assert!(front_bounds.size().x < whole_front.size().x * 0.6 + 1e-6);
    assert!(front_bounds.size().y < whole_front.size().y * 0.6 + 1e-6);
    assert!(svg.contains(">A</text>"));
    assert!(pdf.starts_with(b"%PDF-1.4"));
    assert!(
        crate::parse_dxf(&dxf)
            .unwrap()
            .layers
            .iter()
            .any(|layer| layer == "Hatching")
    );
}

#[test]
fn a_sheet_is_written_with_its_views_where_they_were_placed_by_hand() {
    let (block, pin) = (block(), pin());
    let mut drawing = caditor_document::Drawing::new(
        caditor_document::DrawingId::from_raw(0),
        "Placed".to_owned(),
    );
    let isometric =
        caditor_document::DrawnView::Standard(caditor_document::StandardView::Isometric);
    let front = caditor_document::DrawnView::Standard(caditor_document::StandardView::Front);

    drawing
        .positions
        .insert(isometric, Point2::new(-150.0, 80.0));
    drawing.positions.insert(front, Point2::new(40.0, -30.0));

    let lines = sheet_lines(&drawing, &[&block, &pin]);
    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();

    let plan = caditor_document::lay_out_sheet(
        &drawing,
        &caditor_document::TitleFields::default(),
        &extents,
        &BTreeMap::new(),
    );
    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .filter_map(|placed| {
            Some(SheetView {
                placed: *placed,
                lines: lines.iter().find(|lines| lines.view == placed.view)?,
            })
        })
        .collect();

    let written_view = |view: caditor_document::DrawnView| {
        let single: Vec<SheetView<'_>> = views
            .iter()
            .filter(|sheet_view| sheet_view.placed.view == view)
            .copied()
            .collect();
        let empty = caditor_document::SheetPlan {
            marks: Vec::new(),
            texts: Vec::new(),
            cutting: Vec::new(),
            ..plan.clone()
        };
        super::drawing_sheet::sheet_figure(&empty, &single, true)
            .0
            .bounds()
            .unwrap()
    };
    let close = |left: Point2, right: Point2| (left - right).length() < 1e-6;

    let placed_isometric = plan.placed(isometric).unwrap().extent;
    let placed_front = plan.placed(front).unwrap().extent;

    assert!(close(
        placed_isometric.center(),
        plan.view_area.center() + Vector2::new(-150.0, 80.0)
    ));
    assert!(close(
        placed_front.center(),
        plan.view_area.center() + Vector2::new(40.0, -30.0)
    ));
    assert!(close(
        written_view(isometric).center(),
        placed_isometric.center()
    ));
    assert!(close(written_view(front).center(), placed_front.center()));
}

#[test]
fn dimensions_and_notes_are_written_in_every_sheet_format_and_a_lost_one_is_left_out() {
    use caditor_document::{
        AnnotationId, DimensionDirection, DimensionMeasure, DrawingDimension, DrawingNote,
        DrawnLines, DrawnView, EdgePoint, EdgeSpot, NoteLeader, StandardView,
    };
    use caditor_kernel::{Curve2, EdgeName, ViewSource};

    let block = block();
    let mut drawing = caditor_document::Drawing::new(
        caditor_document::DrawingId::from_raw(0),
        "Dimensioned".to_owned(),
    );

    drawing.views = [StandardView::Front].into_iter().collect();

    let lines = sheet_lines(&drawing, &[&block]);
    let front_lines = &lines[0];
    let top = front_lines
        .pieces
        .iter()
        .filter_map(|piece| match (piece.source, &piece.curve) {
            (ViewSource::Edge { name, .. }, Curve2::Line(_)) => Some((
                name,
                piece.curve.point(piece.range.start()),
                piece.curve.point(piece.range.end()),
            )),
            _ => None,
        })
        .max_by(|left, right| (left.1.y + left.2.y).total_cmp(&(right.1.y + right.2.y)))
        .map(|(name, ..)| name)
        .unwrap();
    let front = DrawnView::Standard(StandardView::Front);
    let length = DimensionMeasure::Linear {
        from: EdgePoint {
            edge: top,
            spot: EdgeSpot::Start,
        },
        to: EdgePoint {
            edge: top,
            spot: EdgeSpot::End,
        },
        direction: DimensionDirection::Horizontal,
    };

    drawing.dimensions = vec![
        DrawingDimension {
            id: AnnotationId::from_raw(0),
            view: front,
            measure: length,
            place: Point2::new(20.0, 40.0),
            decimals: 2,
            text_offset: 0.0,
            tolerance: None,
        },
        DrawingDimension {
            id: AnnotationId::from_raw(1),
            view: front,
            measure: DimensionMeasure::Radius(EdgeName::from_digest(0xdead)),
            place: Point2::new(-10.0, 0.0),
            decimals: 2,
            text_offset: 0.0,
            tolerance: None,
        },
    ];
    drawing.notes = vec![DrawingNote {
        id: AnnotationId::from_raw(2),
        text: "Deburr\nPaint grey".to_owned(),
        at: Point2::new(100.0, 60.0),
        leader: Some(NoteLeader {
            view: front,
            edge: top,
        }),
    }];

    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let laid_out = |drawing: &caditor_document::Drawing| {
        let mut plan = caditor_document::lay_out_sheet(
            drawing,
            &caditor_document::TitleFields::default(),
            &extents,
            &BTreeMap::new(),
        );

        plan.annotate(
            drawing,
            &DrawnLines::from([(front, front_lines)]),
            &caditor_document::CalloutTexts::new(),
        );
        plan
    };
    let plan = laid_out(&drawing);

    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .map(|placed| SheetView {
            placed: *placed,
            lines: front_lines,
        })
        .collect();
    let folder = TempDir::new().unwrap();
    let path = |format: SheetFormat| folder.path().join(format!("sheet.{}", format.extension()));

    let written: Vec<SheetExported> = SheetFormat::ALL
        .into_iter()
        .map(|format| {
            export_sheet(
                &path(format),
                &plan,
                &views,
                false,
                format,
                &CancelToken::never(),
            )
            .unwrap()
        })
        .collect();
    let svg = std::fs::read_to_string(path(SheetFormat::Svg)).unwrap();
    let dxf = std::fs::read_to_string(path(SheetFormat::Dxf)).unwrap();
    let pdf = std::fs::read(path(SheetFormat::Pdf)).unwrap();
    let pdf_text = String::from_utf8_lossy(&pdf);

    let first = written[0];

    assert!(written.iter().all(|exported| *exported == first));
    assert_eq!((first.dimensions, first.notes, first.left_out), (1, 1, 1));
    assert!(
        svg.contains(r#"<g id="Annotations" stroke-width="0.25">"#),
        "{svg}"
    );
    assert!(svg.contains(">40</text>"), "{svg}");
    assert!(svg.contains(">Deburr</text>"), "{svg}");
    assert!(svg.contains(">Paint grey</text>"), "{svg}");
    assert!(!svg.contains(">R?</text>"), "{svg}");
    assert!(
        dxf.contains("DIMENSION\n100\nAcDbEntity\n  8\nAnnotations"),
        "{dxf}"
    );
    assert!(dxf.contains("\n  1\n40\n"), "{dxf}");
    assert!(dxf.contains("\n  1\nDeburr\n"), "{dxf}");
    assert!(dxf.contains("\n  1\nPaint grey\n"), "{dxf}");
    assert!(dxf.contains("\n  2\nAnnotations\n"), "{dxf}");
    assert!(pdf_text.contains("0.25 w [] 0 d"));

    let mut one_line = drawing.clone();

    if let Some(note) = one_line.notes.first_mut() {
        note.text = "Deburr".to_owned();
    }

    let one_plan = laid_out(&one_line);
    let one_views: Vec<SheetView<'_>> = one_plan
        .views
        .iter()
        .map(|placed| SheetView {
            placed: *placed,
            lines: front_lines,
        })
        .collect();
    let one_path = folder.path().join("one-line.pdf");

    export_sheet(
        &one_path,
        &one_plan,
        &one_views,
        false,
        SheetFormat::Pdf,
        &CancelToken::never(),
    )
    .unwrap();

    let one_pdf = std::fs::read(&one_path).unwrap();
    let fills = |bytes: &[u8]| String::from_utf8_lossy(bytes).matches("\nf\n").count();

    assert_eq!(fills(&pdf), fills(&one_pdf) + 1);
}

#[test]
fn baseline_sets_are_written_as_dimensions_and_ordinate_sets_as_lines_and_values() {
    use caditor_document::{
        AnnotationId, DimensionSet, DimensionSetKind, DrawnLines, DrawnView, EdgePoint, EdgeSpot,
        SetAxis, StandardView,
    };
    use caditor_kernel::{Curve2, EdgeName, ViewSource};

    let block = block();
    let mut drawing =
        caditor_document::Drawing::new(caditor_document::DrawingId::from_raw(0), "Sets".to_owned());

    drawing.views = [StandardView::Front].into_iter().collect();

    let lines = sheet_lines(&drawing, &[&block]);
    let front_lines = &lines[0];
    let uprights: Vec<(EdgeName, f64)> = front_lines
        .pieces
        .iter()
        .filter_map(|piece| match (piece.source, &piece.curve) {
            (ViewSource::Edge { name, .. }, Curve2::Line(_)) => {
                let start = piece.curve.point(piece.range.start());
                let end = piece.curve.point(piece.range.end());
                ((start.x - end.x).abs() < 1e-9).then_some((name, start.x))
            }

            _ => None,
        })
        .collect();
    let at = |x: f64| EdgePoint {
        edge: uprights
            .iter()
            .find(|(_, at)| (at - x).abs() < 1e-9)
            .map(|(name, _)| *name)
            .unwrap(),
        spot: EdgeSpot::Start,
    };
    let front = DrawnView::Standard(StandardView::Front);

    let set = |id: u64, kind: DimensionSetKind, place: Point2| DimensionSet {
        id: AnnotationId::from_raw(id),
        view: front,
        kind,
        axis: SetAxis::Horizontal,
        origin: at(0.0),
        members: vec![
            at(40.0),
            EdgePoint {
                edge: EdgeName::from_digest(0xdead),
                spot: EdgeSpot::Start,
            },
        ],
        place,
        decimals: 2,
    };

    drawing.dimension_sets = vec![
        set(0, DimensionSetKind::Baseline, Point2::new(20.0, -10.0)),
        set(1, DimensionSetKind::Ordinate, Point2::new(20.0, 40.0)),
    ];

    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let mut plan = caditor_document::lay_out_sheet(
        &drawing,
        &caditor_document::TitleFields::default(),
        &extents,
        &BTreeMap::new(),
    );

    plan.annotate(
        &drawing,
        &DrawnLines::from([(front, front_lines)]),
        &caditor_document::CalloutTexts::new(),
    );

    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .map(|placed| SheetView {
            placed: *placed,
            lines: front_lines,
        })
        .collect();
    let folder = TempDir::new().unwrap();
    let path = |format: SheetFormat| folder.path().join(format!("sets.{}", format.extension()));

    let written: Vec<SheetExported> = SheetFormat::ALL
        .into_iter()
        .map(|format| {
            export_sheet(
                &path(format),
                &plan,
                &views,
                false,
                format,
                &CancelToken::never(),
            )
            .unwrap()
        })
        .collect();
    let svg = std::fs::read_to_string(path(SheetFormat::Svg)).unwrap();
    let dxf = std::fs::read_to_string(path(SheetFormat::Dxf)).unwrap();

    let first = written[0];

    assert!(written.iter().all(|exported| *exported == first));
    assert_eq!((first.dimensions, first.left_out), (3, 2));
    assert_eq!(
        dxf.matches("DIMENSION\n100\nAcDbEntity").count(),
        1,
        "{dxf}"
    );
    assert!(dxf.contains("\n  1\n40\n"), "{dxf}");
    assert!(dxf.contains("\n  1\n0\n"), "{dxf}");
    assert_eq!(svg.matches(">40</text>").count(), 2, "{svg}");
    assert!(svg.contains(">0</text>"), "{svg}");
    assert!(!svg.contains(">?</text>"), "{svg}");
}

#[test]
fn a_dimension_too_short_for_its_value_is_written_with_the_value_where_the_sheet_shows_it() {
    use caditor_document::{
        Annotation, AnnotationId, DimensionDirection, DimensionMeasure, DrawingDimension,
        DrawingScale, DrawnLines, DrawnView, EdgePoint, EdgeSpot, ScaleRatio, StandardView,
        text_corners,
    };
    use caditor_kernel::{Curve2, ViewSource};

    let corners = [
        Point2::new(0.0, 0.0),
        Point2::new(2.0, 0.0),
        Point2::new(2.0, 20.0),
        Point2::new(0.0, 20.0),
    ];
    let sides: Vec<ProfileCurve> = (0..4)
        .map(|index| {
            ProfileCurve::line(
                index,
                corners[index as usize],
                corners[(index as usize + 1) % 4],
            )
        })
        .collect();
    let bar = extruded(&sides, 10.0);
    let mut drawing = caditor_document::Drawing::new(
        caditor_document::DrawingId::from_raw(0),
        "Short".to_owned(),
    );

    drawing.views = [StandardView::Front].into_iter().collect();
    drawing.scale = DrawingScale::Ratio(ScaleRatio::new(1, 1));

    let lines = sheet_lines(&drawing, &[&bar]);
    let front_lines = &lines[0];
    let top = front_lines
        .pieces
        .iter()
        .find_map(|piece| match (piece.source, &piece.curve) {
            (ViewSource::Edge { name, .. }, Curve2::Line(_))
                if (piece.curve.point(piece.range.start()).y - 10.0).abs() < 1e-6
                    && (piece.curve.point(piece.range.end()).y - 10.0).abs() < 1e-6 =>
            {
                Some(name)
            }

            _ => None,
        })
        .unwrap();
    let front = DrawnView::Standard(StandardView::Front);
    let id = AnnotationId::from_raw(0);

    drawing.dimensions = vec![DrawingDimension {
        id,
        view: front,
        measure: DimensionMeasure::Linear {
            from: EdgePoint {
                edge: top,
                spot: EdgeSpot::Start,
            },
            to: EdgePoint {
                edge: top,
                spot: EdgeSpot::End,
            },
            direction: DimensionDirection::Horizontal,
        },
        place: Point2::new(8.0, 16.0),
        decimals: 2,
        text_offset: 0.0,
        tolerance: None,
    }];

    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let mut plan = caditor_document::lay_out_sheet(
        &drawing,
        &caditor_document::TitleFields::default(),
        &extents,
        &BTreeMap::new(),
    );

    plan.annotate(
        &drawing,
        &DrawnLines::from([(front, front_lines)]),
        &caditor_document::CalloutTexts::new(),
    );

    let placed = *plan.placed(front).unwrap();
    let laid = plan.annotation(Annotation::Dimension(id)).unwrap().clone();
    let shown = laid.texts[0].clone();
    let [low, _, high, _] = text_corners(&shown);
    let right_end = placed.on_sheet(Point2::new(2.0, 16.0)).x;

    assert_eq!(placed.scale, 1.0);
    assert_eq!(shown.content, "2");
    assert!(low.x.min(high.x) > right_end);

    let views = [SheetView {
        placed,
        lines: front_lines,
    }];
    let (figure, _) = super::drawing_sheet::sheet_figure(&plan, &views, false);
    let written = figure
        .shapes
        .iter()
        .find_map(|(_, shape)| match shape {
            Shape::Dimension(dimension) => Some(dimension.text.at),
            _ => None,
        })
        .unwrap();

    assert_eq!(written, shown.at);

    let folder = TempDir::new().unwrap();
    let path = |format: SheetFormat| folder.path().join(format!("short.{}", format.extension()));

    for format in SheetFormat::ALL {
        export_sheet(
            &path(format),
            &plan,
            &views,
            false,
            format,
            &CancelToken::never(),
        )
        .unwrap();
    }

    let svg = std::fs::read_to_string(path(SheetFormat::Svg)).unwrap();
    let dxf = std::fs::read_to_string(path(SheetFormat::Dxf)).unwrap();
    let pdf = String::from_utf8_lossy(&std::fs::read(path(SheetFormat::Pdf)).unwrap()).into_owned();
    let close = |x: f64, y: f64| (x - shown.at.x).abs() < 1e-4 && (y - shown.at.y).abs() < 1e-4;

    let svg_value = svg
        .lines()
        .find(|line| line.ends_with(">2</text>"))
        .unwrap();
    let attribute = |name: &str| -> f64 {
        let start = svg_value.find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
        let rest = &svg_value[start..];
        rest[..rest.find('"').unwrap()].parse().unwrap()
    };

    assert!(close(attribute("x"), -attribute("y")), "{svg_value}");

    let dimension = &dxf[dxf.find("DIMENSION\n100\nAcDbEntity").unwrap()..];
    let codes: Vec<&str> = dimension.lines().collect();
    let value_of = |code: &str| -> f64 {
        let at = codes.iter().position(|line| line.trim() == code).unwrap();
        codes[at + 1].trim().parse().unwrap()
    };

    assert!(close(value_of("11"), value_of("21")), "{dimension}");

    let (left, right) = (low.x.min(high.x), low.x.max(high.x));
    let (bottom, top) = (low.y.min(high.y), low.y.max(high.y));

    let lettered = pdf
        .lines()
        .filter_map(|line| {
            let mut words = line.split(' ');

            let x: f64 = words.next()?.parse().ok()?;
            let y: f64 = words.next()?.parse().ok()?;
            matches!(words.next(), Some("m" | "l")).then_some(Point2::new(x, y))
        })
        .filter(|point| {
            (left..=right).contains(&point.x) && (bottom - 0.5..=top + 0.5).contains(&point.y)
        })
        .count();

    assert!(
        lettered > 0,
        "no letter of the value is drawn beside the span"
    );
}

#[test]
fn a_diameter_dimension_keeps_its_sign_in_the_pdf_sheet() {
    use caditor_document::{
        AnnotationId, DimensionMeasure, DrawingDimension, DrawnLines, DrawnView, StandardView,
    };
    use caditor_kernel::{Curve2, ViewSource};

    let pin = pin();
    let mut drawing =
        caditor_document::Drawing::new(caditor_document::DrawingId::from_raw(0), "Pin".to_owned());

    drawing.views = [StandardView::Top].into_iter().collect();

    let lines = sheet_lines(&drawing, &[&pin]);
    let top_lines = &lines[0];
    let rim = top_lines
        .pieces
        .iter()
        .find_map(|piece| match (piece.source, &piece.curve) {
            (ViewSource::Edge { name, .. }, Curve2::Circle(_)) => Some(name),
            _ => None,
        })
        .unwrap();
    let top = DrawnView::Standard(StandardView::Top);

    drawing.dimensions = vec![DrawingDimension {
        id: AnnotationId::from_raw(0),
        view: top,
        measure: DimensionMeasure::Diameter(rim),
        place: Point2::new(110.0, 10.0),
        decimals: 2,
        text_offset: 0.0,
        tolerance: None,
    }];

    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let mut plan = caditor_document::lay_out_sheet(
        &drawing,
        &caditor_document::TitleFields::default(),
        &extents,
        &BTreeMap::new(),
    );

    plan.annotate(
        &drawing,
        &DrawnLines::from([(top, top_lines)]),
        &caditor_document::CalloutTexts::new(),
    );

    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .map(|placed| SheetView {
            placed: *placed,
            lines: top_lines,
        })
        .collect();
    let signless = {
        let mut signless = plan.clone();

        for text in signless
            .annotations
            .iter_mut()
            .flat_map(|annotation| &mut annotation.texts)
        {
            text.content = text.content.replace('\u{2300}', "");
        }
        signless
    };
    let folder = TempDir::new().unwrap();
    let with_sign = folder.path().join("with.pdf");
    let without_sign = folder.path().join("without.pdf");

    for (path, plan) in [(&with_sign, &plan), (&without_sign, &signless)] {
        export_sheet(
            path,
            plan,
            &views,
            false,
            SheetFormat::Pdf,
            &CancelToken::never(),
        )
        .unwrap();
    }

    let with_sign = std::fs::read(&with_sign).unwrap();
    let without_sign = std::fs::read(&without_sign).unwrap();
    let moves = |pdf: &[u8]| String::from_utf8_lossy(pdf).matches(" m\n").count();
    let sign_loops = {
        let laid = caditor_lettering::lettered(
            "\u{2300}",
            caditor_lettering::Style::default(),
            caditor_lettering::Alignment::Left,
        )
        .unwrap();
        let mut ends: Option<Point2> = None;
        let mut loops = 0;

        for segment in laid.segments() {
            let (from, to) = match segment {
                caditor_lettering::Segment::Line(from, to) => (*from, *to),
                caditor_lettering::Segment::Bezier(points) => (
                    points.first().copied().unwrap_or_default(),
                    points.last().copied().unwrap_or_default(),
                ),
            };

            if ends.is_none_or(|ends| ends.distance(from) > 1e-9) {
                loops += 1;
            }

            ends = Some(to);
        }
        loops
    };

    assert!(
        plan.annotations
            .iter()
            .flat_map(|annotation| &annotation.texts)
            .any(|text| text.content.starts_with('\u{2300}'))
    );
    assert_eq!(moves(&with_sign), moves(&without_sign) + sign_loops);
}

#[test]
fn a_diameter_across_a_cylinders_outline_is_written_as_a_linear_dimension_with_its_sign() {
    use caditor_document::{
        AnnotationId, DimensionMeasure, DrawingDimension, DrawnLines, DrawnView, StandardView,
    };
    use caditor_kernel::ViewSource;

    let pin = pin();
    let mut drawing =
        caditor_document::Drawing::new(caditor_document::DrawingId::from_raw(0), "Pin".to_owned());

    drawing.views = [StandardView::Front].into_iter().collect();

    let lines = sheet_lines(&drawing, &[&pin]);
    let front_lines = &lines[0];
    let outline = front_lines
        .pieces
        .iter()
        .find_map(|piece| match piece.source {
            ViewSource::Silhouette { name, .. } => Some(name),
            ViewSource::Edge { .. } | ViewSource::Crossing { .. } => None,
        })
        .unwrap();
    let front = DrawnView::Standard(StandardView::Front);

    drawing.dimensions = vec![DrawingDimension {
        id: AnnotationId::from_raw(0),
        view: front,
        measure: DimensionMeasure::CylinderDiameter(outline),
        place: Point2::new(100.0, 30.0),
        decimals: 2,
        text_offset: 0.0,
        tolerance: None,
    }];

    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let mut plan = caditor_document::lay_out_sheet(
        &drawing,
        &caditor_document::TitleFields::default(),
        &extents,
        &BTreeMap::new(),
    );

    plan.annotate(
        &drawing,
        &DrawnLines::from([(front, front_lines)]),
        &caditor_document::CalloutTexts::new(),
    );

    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .map(|placed| SheetView {
            placed: *placed,
            lines: front_lines,
        })
        .collect();
    let folder = TempDir::new().unwrap();
    let path = |format: SheetFormat| folder.path().join(format!("sheet.{}", format.extension()));

    let written: Vec<SheetExported> = [SheetFormat::Dxf, SheetFormat::Svg]
        .into_iter()
        .map(|format| {
            export_sheet(
                &path(format),
                &plan,
                &views,
                false,
                format,
                &CancelToken::never(),
            )
            .unwrap()
        })
        .collect();
    let dxf = std::fs::read_to_string(path(SheetFormat::Dxf)).unwrap();
    let svg = std::fs::read_to_string(path(SheetFormat::Svg)).unwrap();

    assert!(
        written
            .iter()
            .all(|exported| exported.dimensions == 1 && exported.left_out == 0)
    );
    assert!(dxf.contains("\n  1\n%%c10\n"), "{dxf}");
    assert!(dxf.contains("AcDbRotatedDimension"), "{dxf}");
    assert!(!dxf.contains("AcDbDiametricDimension"), "{dxf}");
    assert!(svg.contains(">\u{2300}10</text>"), "{svg}");
}

#[test]
fn centre_marks_callouts_and_toleranced_values_are_written_in_every_sheet_format() {
    use caditor_document::{
        AnnotationId, CalloutLine, CalloutPiece, CalloutSymbol, CalloutTexts, CentreMark,
        CentreTarget, DimensionMeasure, DimensionTolerance, DrawingCallout, DrawingDimension,
        DrawnLines, DrawnView, FeatureId, IsoFit, StandardView,
    };
    use caditor_kernel::{Curve2, ViewSource};

    let pin = pin();
    let mut drawing = caditor_document::Drawing::new(
        caditor_document::DrawingId::from_raw(0),
        "Marked".to_owned(),
    );

    drawing.views = [StandardView::Top].into_iter().collect();

    let lines = sheet_lines(&drawing, &[&pin]);
    let top_lines = &lines[0];
    let rim = top_lines
        .pieces
        .iter()
        .find_map(|piece| match (piece.source, &piece.curve) {
            (ViewSource::Edge { name, .. }, Curve2::Circle(_)) => Some(name),
            _ => None,
        })
        .unwrap();
    let top = DrawnView::Standard(StandardView::Top);
    let id = AnnotationId::from_raw;

    drawing.dimensions = vec![DrawingDimension {
        id: id(0),
        view: top,
        measure: DimensionMeasure::Diameter(rim),
        place: Point2::new(110.0, 10.0),
        decimals: 2,
        text_offset: 0.0,
        tolerance: Some(DimensionTolerance::Fit {
            fit: IsoFit::from_code("H7").unwrap(),
            deviations: true,
        }),
    }];
    drawing.centres = vec![CentreMark {
        id: id(1),
        view: top,
        target: CentreTarget::Circle(rim),
    }];
    drawing.callouts = vec![DrawingCallout {
        id: id(2),
        view: top,
        feature: FeatureId::from_raw(7),
        edge: rim,
        at: Point2::new(-80.0, 60.0),
    }];

    let texts = CalloutTexts::from([(
        id(2),
        Ok(vec![CalloutLine(vec![
            CalloutPiece::Symbol(CalloutSymbol::Diameter),
            CalloutPiece::Text("10".to_owned()),
            CalloutPiece::Symbol(CalloutSymbol::Depth),
            CalloutPiece::Text("20".to_owned()),
        ])]),
    )]);
    let extents = lines
        .iter()
        .filter_map(|lines| Some((lines.view, lines.bounds?)))
        .collect();
    let mut plan = caditor_document::lay_out_sheet(
        &drawing,
        &caditor_document::TitleFields::default(),
        &extents,
        &BTreeMap::new(),
    );

    plan.annotate(&drawing, &DrawnLines::from([(top, top_lines)]), &texts);

    let views: Vec<SheetView<'_>> = plan
        .views
        .iter()
        .map(|placed| SheetView {
            placed: *placed,
            lines: top_lines,
        })
        .collect();
    let folder = TempDir::new().unwrap();
    let path = |format: SheetFormat| folder.path().join(format!("sheet.{}", format.extension()));

    let written: Vec<SheetExported> = SheetFormat::ALL
        .into_iter()
        .map(|format| {
            export_sheet(
                &path(format),
                &plan,
                &views,
                false,
                format,
                &CancelToken::never(),
            )
            .unwrap()
        })
        .collect();
    let svg = std::fs::read_to_string(path(SheetFormat::Svg)).unwrap();
    let dxf = std::fs::read_to_string(path(SheetFormat::Dxf)).unwrap();
    let pdf = std::fs::read(path(SheetFormat::Pdf)).unwrap();
    let pdf_text = String::from_utf8_lossy(&pdf);

    let first = written[0];

    assert!(written.iter().all(|exported| *exported == first));
    assert_eq!(
        (
            first.dimensions,
            first.centres,
            first.callouts,
            first.left_out
        ),
        (1, 1, 1, 0)
    );
    assert!(svg.contains(r#"<g id="Centre lines""#), "{svg}");
    assert!(svg.contains(">\u{2300}10 H7</text>"), "{svg}");
    assert!(svg.contains(">+0.015</text>"), "{svg}");
    assert!(svg.contains(">20</text>"), "{svg}");
    assert!(dxf.contains("\n  2\nCentre lines\n"), "{dxf}");
    assert!(
        dxf.contains("LINE\n  8\nCentre lines\n  6\nDASHDOT"),
        "{dxf}"
    );
    assert!(dxf.contains("\n  1\n%%c10 H7 +0.015 0\n"), "{dxf}");
    assert!(dxf.contains("TEXT\n  8\nAnnotations"), "{dxf}");
    assert!(pdf_text.contains("[12 3 0.5 3] 0 d"), "{pdf_text}");
}
