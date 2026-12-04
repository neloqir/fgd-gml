//! 変換の結合テスト。DEM は実データと同じ形式の XML を小さな格子で作って確かめる。

use fgd_gml::{dem, geotiff, source, vector};
use std::io::{Read, Write};
use std::path::PathBuf;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/FG-GML-533946-sample.xml")
}

fn features(data: &[u8], classes: &[&str]) -> Vec<vector::Feature> {
    let opts = vector::Options {
        classes: classes.iter().map(|s| s.to_string()).collect(),
    };
    let mut v = Vec::new();
    vector::read_features(data, &opts, |f| v.push(f)).unwrap();
    v
}

#[test]
fn vector_all_classes() {
    let data = std::fs::read(fixture()).unwrap();
    let fs = features(&data, &[]);
    let classes: Vec<&str> = fs.iter().map(|f| f.class.as_str()).collect();
    assert_eq!(classes, ["AdmArea", "RdEdg", "ElevPt", "BldA", "Cntr"]);

    let adm = &fs[0];
    assert_eq!(adm.gml_id.as_deref(), Some("K1_1"));
    assert_eq!(adm.geometry_name.as_deref(), Some("area"));
    let prop = |f: &vector::Feature, k: &str| {
        f.properties
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(prop(adm, "admCode").as_deref(), Some("13101"));
    assert_eq!(prop(adm, "lfSpanFr").as_deref(), Some("2019-05-01"));
    let Some(vector::Geometry::Polygon(rings)) = &adm.geometry else {
        panic!("polygon")
    };
    assert_eq!(rings.len(), 2, "外周と穴");
    // 2つの曲線をつないだ外周: 重複点を除いて 4 点 + 閉じる点
    assert_eq!(rings[0].len(), 5);
    assert_eq!(rings[0][0], [139.75, 35.666666667]);

    let Some(vector::Geometry::LineString(l)) = &fs[1].geometry else {
        panic!("line")
    };
    assert_eq!(
        l,
        &vec![[139.751, 35.668], [139.752, 35.669], [139.75425, 35.6705]]
    );
    assert_eq!(prop(&fs[1], "name").as_deref(), Some(""));

    assert_eq!(
        fs[2].geometry,
        Some(vector::Geometry::Point([139.7583, 35.6721]))
    );
    assert_eq!(fs[2].to_geojson()["properties"]["alti"], 23.4);
    assert_eq!(prop(&fs[3], "name").as_deref(), Some("試験ビル & ホール"));
}

#[test]
fn vector_class_filter() {
    let data = std::fs::read(fixture()).unwrap();
    let fs = features(&data, &["BldA", "ElevPt"]);
    assert_eq!(fs.len(), 2);
}

#[test]
fn nested_zip_input() {
    let xml = std::fs::read(fixture()).unwrap();
    let mut inner = Vec::new();
    {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut inner));
        z.start_file(
            "FG-GML-533946-BldA.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        z.write_all(&xml).unwrap();
        z.finish().unwrap();
    }
    let path = std::env::temp_dir().join(format!("fgd-test-{}.zip", std::process::id()));
    {
        let f = std::fs::File::create(&path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("FG-GML-533946-ALL/FG-GML-533946.zip", o)
            .unwrap();
        z.write_all(&inner).unwrap();
        z.start_file("__MACOSX/._junk.xml", o).unwrap();
        z.write_all(b"junk").unwrap();
        z.start_file("readme.txt", o).unwrap();
        z.write_all(b"text").unwrap();
        z.finish().unwrap();
    }
    let files = source::collect(std::slice::from_ref(&path)).unwrap();
    std::fs::remove_file(&path).ok();
    assert_eq!(files.len(), 1);
    assert!(files[0]
        .name
        .ends_with("FG-GML-533946.zip!/FG-GML-533946-BldA.xml"));
    assert!(!source::is_dem(&files[0].data));
}

/// 実データと同じ形式の DEM の XML を作る。`values` は startPoint 以降の値（北西から）。
fn dem_xml(
    mesh: &str,
    lower: (f64, f64),
    upper: (f64, f64),
    w: usize,
    h: usize,
    start: (usize, usize),
    values: &[&str],
) -> Vec<u8> {
    let tuples: Vec<String> = values
        .iter()
        .map(|v| {
            if *v == "-9999." {
                "海水面,-9999.".to_string()
            } else {
                format!("地表面,{v}")
            }
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Dataset xmlns:gml="http://www.opengis.net/gml/3.2" xmlns="http://fgd.gsi.go.jp/spec/2008/FGD_GMLSchema" gml:id="Dataset1">
<gml:description>基盤地図情報メタデータ ID=fmdid:15-3101</gml:description>
<DEM gml:id="DEM001">
<fid>fgoid:10-00100-15-60101-{mesh}</fid>
<type>5mメッシュ（標高）</type>
<mesh>{mesh}</mesh>
<coverage gml:id="DEM001-3">
<gml:boundedBy><gml:Envelope srsName="fguuid:jgd2011.bl"><gml:lowerCorner>{} {}</gml:lowerCorner><gml:upperCorner>{} {}</gml:upperCorner></gml:Envelope></gml:boundedBy>
<gml:gridDomain><gml:Grid gml:id="DEM001-4" dimension="2"><gml:limits><gml:GridEnvelope><gml:low>0 0</gml:low><gml:high>{} {}</gml:high></gml:GridEnvelope></gml:limits><gml:axisLabels>x y</gml:axisLabels></gml:Grid></gml:gridDomain>
<gml:rangeSet><gml:DataBlock><gml:rangeParameters><gml:QuantityList uom="DEM構成点"/></gml:rangeParameters><gml:tupleList>
{}
</gml:tupleList></gml:DataBlock></gml:rangeSet>
<gml:coverageFunction><gml:GridFunction><gml:sequenceRule order="+x-y">Linear</gml:sequenceRule><gml:startPoint>{} {}</gml:startPoint></gml:GridFunction></gml:coverageFunction>
</coverage>
</DEM>
</Dataset>
"#,
        lower.0,
        lower.1,
        upper.0,
        upper.1,
        w - 1,
        h - 1,
        tuples.join("\n"),
        start.0,
        start.1
    )
    .into_bytes()
}

const N: f32 = dem::NODATA;

#[test]
fn dem_start_point_and_short_list() {
    // 3x2 の格子、startPoint (1, 0)、値は 4 つだけ（最後の 1 画素は値なし）
    let xml = dem_xml(
        "53394611",
        (35.0, 139.0),
        (35.2, 139.3),
        3,
        2,
        (1, 0),
        &["1.5", "2.5", "-9999.", "4.25"],
    );
    assert!(source::is_dem(&xml));
    let t = dem::Tile::parse(&xml).unwrap();
    assert_eq!((t.width, t.height, t.mesh.as_str()), (3, 2, "53394611"));
    assert_eq!(t.data, vec![N, 1.5, 2.5, N, 4.25, N]);
    assert!((t.pixel_lon() - 0.1).abs() < 1e-12);
    assert!((t.pixel_lat() - 0.1).abs() < 1e-12);
}

#[test]
fn dem_too_many_values_is_error() {
    let xml = dem_xml("1", (35.0, 139.0), (35.1, 139.1), 1, 1, (0, 0), &["1", "2"]);
    assert!(dem::Tile::parse(&xml).is_err());
}

#[test]
fn dem_mosaic_places_tiles() {
    // 西のタイルと東のタイル（それぞれ 2x2）、さらに南に1枚
    let w = dem::Tile::parse(&dem_xml(
        "a",
        (35.1, 139.0),
        (35.2, 139.1),
        2,
        2,
        (0, 0),
        &["1", "2", "3", "4"],
    ))
    .unwrap();
    let e = dem::Tile::parse(&dem_xml(
        "b",
        (35.1, 139.1),
        (35.2, 139.2),
        2,
        2,
        (0, 0),
        &["5", "6", "7", "8"],
    ))
    .unwrap();
    let s = dem::Tile::parse(&dem_xml(
        "c",
        (35.0, 139.0),
        (35.1, 139.1),
        2,
        2,
        (0, 0),
        &["9", "10", "11", "12"],
    ))
    .unwrap();
    let m = dem::mosaic(&[e, s, w]).unwrap();
    assert_eq!((m.width, m.height), (4, 4));
    assert_eq!((m.west, m.north), (139.0, 35.2));
    #[rustfmt::skip]
    assert_eq!(m.data, vec![
        1.0, 2.0, 5.0, 6.0,
        3.0, 4.0, 7.0, 8.0,
        9.0, 10.0, N, N,
        11.0, 12.0, N, N,
    ]);
}

#[test]
fn dem_mixed_resolution_is_error() {
    let a = dem::Tile::parse(&dem_xml(
        "a",
        (35.0, 139.0),
        (35.1, 139.1),
        2,
        2,
        (0, 0),
        &["1", "2", "3", "4"],
    ))
    .unwrap();
    let b = dem::Tile::parse(&dem_xml(
        "b",
        (35.0, 139.1),
        (35.1, 139.2),
        1,
        1,
        (0, 0),
        &["1"],
    ))
    .unwrap();
    assert!(dem::mosaic(&[a, b]).is_err());
}

/// 書き出した GeoTIFF を最小限に読み戻す（タグと、圧縮・予測子 3 を戻した値）。
fn read_tiff_f32(b: &[u8]) -> (u32, u32, Vec<f32>, Vec<u16>, String) {
    assert_eq!(&b[..4], b"II\x2a\0");
    let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let ifd = u32_at(4) as usize;
    let n = u16_at(ifd) as usize;
    let mut tags = std::collections::HashMap::new();
    for i in 0..n {
        let e = ifd + 2 + i * 12;
        let (id, typ, cnt) = (u16_at(e), u16_at(e + 2), u32_at(e + 4) as usize);
        let size = match typ {
            2 | 1 => 1,
            3 => 2,
            4 => 4,
            12 => 8,
            _ => panic!(),
        } * cnt;
        let off = if size <= 4 {
            e + 8
        } else {
            u32_at(e + 8) as usize
        };
        tags.insert(id, (typ, cnt, off));
    }
    let vals_u32 = |id: u16| {
        let (typ, cnt, off) = tags[&id];
        (0..cnt)
            .map(|i| {
                if typ == 3 {
                    u16_at(off + i * 2) as u32
                } else {
                    u32_at(off + i * 4)
                }
            })
            .collect::<Vec<_>>()
    };
    let (w, h) = (vals_u32(256)[0], vals_u32(257)[0]);
    assert_eq!(vals_u32(259), vec![8]);
    assert_eq!(vals_u32(317), vec![3]);
    let geokeys: Vec<u16> = vals_u32(34735).iter().map(|&v| v as u16).collect();
    let (_, cnt, off) = tags[&42113];
    let nodata = String::from_utf8(b[off..off + cnt - 1].to_vec()).unwrap();
    let mut data = Vec::new();
    for (o, c) in vals_u32(273).into_iter().zip(vals_u32(279)) {
        let mut raw = Vec::new();
        flate2::read::ZlibDecoder::new(&b[o as usize..(o + c) as usize])
            .read_to_end(&mut raw)
            .unwrap();
        for row in raw.chunks(w as usize * 4) {
            let mut r = row.to_vec();
            for j in 1..r.len() {
                r[j] = r[j].wrapping_add(r[j - 1]);
            }
            for i in 0..w as usize {
                let bytes = [
                    r[i],
                    r[w as usize + i],
                    r[2 * w as usize + i],
                    r[3 * w as usize + i],
                ];
                data.push(f32::from_be_bytes(bytes));
            }
        }
    }
    (w, h, data, geokeys, nodata)
}

#[test]
fn geotiff_roundtrip() {
    let (w, h) = (37usize, 21usize); // 帯（16 行）の境目をまたぐ大きさ
    let data: Vec<f32> = (0..w * h)
        .map(|i| {
            if i % 7 == 0 {
                N
            } else {
                i as f32 * 0.25 - 50.0
            }
        })
        .collect();
    let gt = geotiff::GeoTransform {
        west: 139.75,
        north: 35.75,
        pixel_lon: 1.0 / 18000.0,
        pixel_lat: 1.0 / 18000.0,
        epsg: 6668,
    };
    let b = geotiff::write_f32(w, h, &data, N, &gt).unwrap();
    let (rw, rh, back, geokeys, nodata) = read_tiff_f32(&b);
    assert_eq!((rw as usize, rh as usize), (w, h));
    assert_eq!(back, data);
    assert_eq!(nodata, "-9999");
    assert!(geokeys.windows(4).any(|k| k == [2048, 0, 1, 6668]));
}
