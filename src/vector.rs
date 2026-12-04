//! 基盤地図情報（基本項目）の GML を GeoJSON の地物に変換する。
//!
//! 地物の種類（`AdmArea`・`RdEdg`・`BldA`・`ElevPt` など）ごとの定義は持たず、
//! 「ルート直下の要素 = 地物」「地物の子要素 = 属性または形状」という基盤地図情報の
//! 共通の構造から読み取ります。そのため、仕様にある地物の種類はすべて変換できます。

use quick_xml::events::Event;
use quick_xml::Reader;
use serde_json::Value;
use std::fmt;

/// 変換時のエラー。
#[derive(Debug)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// 形状。座標は GeoJSON と同じ [経度, 緯度] の順です。
#[derive(Debug, Clone, PartialEq)]
pub enum Geometry {
    /// 点。
    Point([f64; 2]),
    /// 線。
    LineString(Vec<[f64; 2]>),
    /// 面（最初が外周、残りが穴）。
    Polygon(Vec<Vec<[f64; 2]>>),
}

impl Geometry {
    /// GeoJSON の geometry にします。
    pub fn to_geojson(&self) -> Value {
        let pts = |v: &[[f64; 2]]| {
            Value::Array(v.iter().map(|p| serde_json::json!([p[0], p[1]])).collect())
        };
        match self {
            Geometry::Point(p) => serde_json::json!({"type": "Point", "coordinates": [p[0], p[1]]}),
            Geometry::LineString(l) => {
                serde_json::json!({"type": "LineString", "coordinates": pts(l)})
            }
            Geometry::Polygon(rings) => serde_json::json!({
                "type": "Polygon",
                "coordinates": rings.iter().map(|r| pts(r)).collect::<Vec<_>>()
            }),
        }
    }
}

/// 地物。
#[derive(Debug, Clone, PartialEq)]
pub struct Feature {
    /// 地物の種類（`AdmArea` など）。
    pub class: String,
    /// `gml:id`。
    pub gml_id: Option<String>,
    /// 属性（要素名 → 値）。値は文字列のまま（`alti` だけは数値）。
    pub properties: Vec<(String, String)>,
    /// 形状の属性名（`area`・`loc`・`pos` など）。
    pub geometry_name: Option<String>,
    /// 形状。
    pub geometry: Option<Geometry>,
}

impl Feature {
    /// GeoJSON の Feature にします。
    pub fn to_geojson(&self) -> Value {
        let mut s = String::new();
        self.write_geojson(&mut s);
        serde_json::from_str(&s).expect("write_geojson writes valid JSON")
    }
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_num(out: &mut String, v: f64) {
    use std::fmt::Write;
    if v.is_finite() {
        // Rust の f64 の表示は、元の値に戻せる最短の表記
        let _ = write!(out, "{v}");
    } else {
        out.push_str("null");
    }
}

fn push_coords(out: &mut String, pts: &[[f64; 2]]) {
    out.push('[');
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('[');
        push_num(out, p[0]);
        out.push(',');
        push_num(out, p[1]);
        out.push(']');
    }
    out.push(']');
}

impl Feature {
    /// GeoJSON の Feature を1行の文字列として `out` に書き足します（[`Feature::to_geojson`] より速い）。
    pub fn write_geojson(&self, out: &mut String) {
        out.push_str("{\"type\":\"Feature\",\"properties\":{\"class\":");
        push_json_str(out, &self.class);
        if let Some(id) = &self.gml_id {
            out.push_str(",\"gml_id\":");
            push_json_str(out, id);
        }
        for (k, v) in &self.properties {
            out.push(',');
            push_json_str(out, k);
            out.push(':');
            match (NUMERIC_FIELDS.contains(&k.as_str()), v.parse::<f64>()) {
                (true, Ok(x)) if x.is_finite() => push_num(out, x),
                _ => push_json_str(out, v),
            }
        }
        out.push_str("},\"geometry\":");
        match &self.geometry {
            None => out.push_str("null"),
            Some(Geometry::Point(p)) => {
                out.push_str("{\"type\":\"Point\",\"coordinates\":[");
                push_num(out, p[0]);
                out.push(',');
                push_num(out, p[1]);
                out.push_str("]}");
            }
            Some(Geometry::LineString(l)) => {
                out.push_str("{\"type\":\"LineString\",\"coordinates\":");
                push_coords(out, l);
                out.push('}');
            }
            Some(Geometry::Polygon(rings)) => {
                out.push_str("{\"type\":\"Polygon\",\"coordinates\":[");
                for (i, r) in rings.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    push_coords(out, r);
                }
                out.push_str("]}");
            }
        }
        out.push('}');
    }
}

/// 数値として出力する属性（標高）。そのほかはコード値の先頭の 0 を保つため文字列のまま。
const NUMERIC_FIELDS: &[&str] = &["alti"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Point,
    Line,
    Polygon,
}

/// 形状を組み立てる途中の状態。
#[derive(Default)]
struct GeomBuilder {
    kind: Option<Kind>,
    rings: Vec<Vec<[f64; 2]>>,
    in_coords: bool,
    text: String,
}

impl GeomBuilder {
    fn start(&mut self, local: &[u8]) {
        match local {
            b"Point" => self.kind = self.kind.or(Some(Kind::Point)),
            b"Curve" | b"LineString" | b"OrientableCurve" => {
                self.kind = self.kind.or(Some(Kind::Line))
            }
            b"Surface" | b"Polygon" | b"PolygonPatch" => {
                self.kind = self.kind.or(Some(Kind::Polygon))
            }
            b"exterior" | b"interior" => self.rings.push(Vec::new()),
            b"posList" | b"pos" | b"coordinates" => {
                self.in_coords = true;
                self.text.clear();
            }
            _ => {}
        }
    }

    fn end(&mut self, local: &[u8]) -> Result<(), Error> {
        if matches!(local, b"posList" | b"pos" | b"coordinates") && self.in_coords {
            self.in_coords = false;
            let pts = parse_lat_lon(&self.text)?;
            if self.rings.is_empty() {
                self.rings.push(Vec::new());
            }
            let ring = self.rings.last_mut().expect("pushed");
            for p in pts {
                // 曲線をつないだときの重複点を省く
                if ring.last() != Some(&p) {
                    ring.push(p);
                }
            }
        }
        Ok(())
    }

    fn finish(self) -> Option<Geometry> {
        let kind = self.kind?;
        match kind {
            Kind::Point => self.rings.into_iter().flatten().next().map(Geometry::Point),
            Kind::Line => {
                let pts: Vec<[f64; 2]> = self.rings.into_iter().flatten().collect();
                (pts.len() >= 2).then_some(Geometry::LineString(pts))
            }
            Kind::Polygon => {
                let mut rings: Vec<Vec<[f64; 2]>> =
                    self.rings.into_iter().filter(|r| r.len() >= 3).collect();
                if rings.is_empty() {
                    return None;
                }
                for (i, r) in rings.iter_mut().enumerate() {
                    if r.first() != r.last() {
                        let first = r[0];
                        r.push(first);
                    }
                    // RFC 7946: 外周は反時計回り、穴は時計回り
                    let ccw = signed_area(r) > 0.0;
                    if (i == 0) != ccw {
                        r.reverse();
                    }
                }
                Some(Geometry::Polygon(rings))
            }
        }
    }
}

fn signed_area(r: &[[f64; 2]]) -> f64 {
    r.windows(2)
        .map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1])
        .sum::<f64>()
        / 2.0
}

/// 「緯度 経度 緯度 経度 …」を [経度, 緯度] の並びにする。
fn parse_lat_lon(s: &str) -> Result<Vec<[f64; 2]>, Error> {
    let mut nums = s
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|t| !t.is_empty());
    let mut out = Vec::new();
    while let Some(lat) = nums.next() {
        let lon = nums
            .next()
            .ok_or_else(|| Error(format!("座標の数が奇数です: {}", truncate(s))))?;
        let p = |t: &str| {
            t.parse::<f64>()
                .map_err(|_| Error(format!("座標が数値ではありません: {t}")))
        };
        out.push([p(lon)?, p(lat)?]);
    }
    Ok(out)
}

fn truncate(s: &str) -> String {
    s.chars().take(60).collect()
}

/// 変換の設定。
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// 変換する地物の種類（空ならすべて）。
    pub classes: Vec<String>,
}

/// GML（基本項目）を読み、地物ごとに `f` を呼びます。読んだ地物の数を返します。
///
/// 数値標高モデル（`DEM`）の要素は読み飛ばします（[`crate::dem`] を使います）。
pub fn read_features(
    xml: &[u8],
    opts: &Options,
    mut f: impl FnMut(Feature),
) -> Result<usize, Error> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let mut count = 0usize;

    let mut feature: Option<Feature> = None;
    // 地物の子要素（属性または形状）
    let mut field: Option<String> = None;
    let mut field_text = String::new();
    let mut geom: Option<GeomBuilder> = None;

    let err = |e: quick_xml::Error, r: &Reader<&[u8]>| {
        Error(format!(
            "XML の読み込み（{} バイト目付近）: {e}",
            r.buffer_position()
        ))
    };

    loop {
        let ev = reader
            .read_event_into(&mut buf)
            .map_err(|e| err(e, &reader))?;
        match ev {
            Event::Start(e) => {
                depth += 1;
                let name = e.name();
                let local = e.local_name();
                let local = local.as_ref();
                let is_gml = name.as_ref().starts_with(b"gml:");
                match depth {
                    2 if !is_gml => {
                        let class = String::from_utf8_lossy(local).into_owned();
                        let skip = class == "DEM"
                            || (!opts.classes.is_empty() && !opts.classes.contains(&class));
                        if skip {
                            let end = e.to_end().into_owned();
                            reader
                                .read_to_end_into(end.name(), &mut Vec::new())
                                .map_err(|e| err(e, &reader))?;
                            depth -= 1;
                        } else {
                            let mut gml_id = None;
                            for a in e.attributes().flatten() {
                                if a.key.as_ref() == b"gml:id" {
                                    gml_id = Some(
                                        a.decode_and_unescape_value(reader.decoder())
                                            .map_err(|e| err(e, &reader))?
                                            .into_owned(),
                                    );
                                }
                            }
                            feature = Some(Feature {
                                class,
                                gml_id,
                                properties: Vec::new(),
                                geometry_name: None,
                                geometry: None,
                            });
                        }
                    }
                    3 if feature.is_some() => {
                        field = Some(String::from_utf8_lossy(local).into_owned());
                        field_text.clear();
                    }
                    d if d >= 4 && field.is_some() => {
                        if is_gml
                            && geom.is_none()
                            && matches!(
                                local,
                                b"Point"
                                    | b"Curve"
                                    | b"LineString"
                                    | b"Surface"
                                    | b"Polygon"
                                    | b"OrientableCurve"
                            )
                        {
                            geom = Some(GeomBuilder::default());
                        }
                        if let Some(g) = geom.as_mut() {
                            g.start(local);
                        }
                    }
                    _ => {}
                }
            }
            Event::Empty(e) => {
                // 地物の直下の <name/> のような空の属性
                if depth == 2 && field.is_none() {
                    if let Some(feat) = feature.as_mut() {
                        feat.properties.push((
                            String::from_utf8_lossy(e.local_name().as_ref()).into_owned(),
                            String::new(),
                        ));
                    }
                }
            }
            Event::Text(t) => {
                if field.is_some() {
                    let s = t.unescape().map_err(|e| err(e, &reader))?;
                    match geom.as_mut() {
                        Some(g) if g.in_coords => {
                            g.text.push_str(&s);
                            g.text.push(' ');
                        }
                        Some(_) => {}
                        None => field_text.push_str(&s),
                    }
                }
            }
            Event::End(e) => {
                let local = e.local_name();
                let local = local.as_ref();
                match depth {
                    2 => {
                        if let Some(feat) = feature.take() {
                            count += 1;
                            f(feat);
                        }
                    }
                    3 => {
                        if let (Some(feat), Some(name)) = (feature.as_mut(), field.take()) {
                            if let Some(g) = geom.take() {
                                if feat.geometry.is_none() {
                                    feat.geometry = g.finish();
                                    feat.geometry_name = Some(name);
                                }
                            } else {
                                feat.properties
                                    .push((name, std::mem::take(&mut field_text)));
                            }
                        }
                    }
                    d if d >= 4 => {
                        if let Some(g) = geom.as_mut() {
                            g.end(local)?;
                        }
                    }
                    _ => {}
                }
                depth = depth.saturating_sub(1);
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geojson_output() {
        let f = Feature {
            class: "BldA".into(),
            gml_id: Some("K\"1".into()),
            properties: vec![
                ("name".into(), "a\\b\n&\u{1}".into()),
                ("alti".into(), "20".into()),
                ("type".into(), "01".into()),
            ],
            geometry_name: Some("area".into()),
            geometry: Some(Geometry::Polygon(vec![vec![
                [139.0, 35.5],
                [139.1, 35.5],
                [139.1, 35.6],
                [139.0, 35.5],
            ]])),
        };
        let mut s = String::new();
        f.write_geojson(&mut s);
        assert_eq!(
            s,
            r#"{"type":"Feature","properties":{"class":"BldA","gml_id":"K\"1","name":"a\\b\n&\u0001","alti":20,"type":"01"},"geometry":{"type":"Polygon","coordinates":[[[139,35.5],[139.1,35.5],[139.1,35.6],[139,35.5]]]}}"#
        );
        let v = f.to_geojson();
        assert_eq!(v["properties"]["name"], "a\\b\n&\u{1}");
        let p = Feature {
            geometry: Some(Geometry::Point([139.25, 35.5])),
            properties: vec![],
            gml_id: None,
            ..f.clone()
        };
        assert_eq!(
            p.to_geojson()["geometry"],
            serde_json::json!({"type": "Point", "coordinates": [139.25, 35.5]})
        );
        let n = Feature {
            geometry: None,
            ..p
        };
        assert!(n.to_geojson()["geometry"].is_null());
    }

    #[test]
    fn lat_lon_order() {
        let p = parse_lat_lon("35.5 139.25\n35.6 139.3").unwrap();
        assert_eq!(p, vec![[139.25, 35.5], [139.3, 35.6]]);
        assert!(parse_lat_lon("35.5").is_err());
    }

    #[test]
    fn ring_orientation() {
        // 時計回りで与えた外周を反時計回りにする
        let mut g = GeomBuilder {
            kind: Some(Kind::Polygon),
            ..Default::default()
        };
        g.rings
            .push(vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]]);
        let Some(Geometry::Polygon(r)) = g.finish() else {
            panic!()
        };
        assert!(signed_area(&r[0]) > 0.0);
        assert_eq!(r[0].first(), r[0].last());
    }
}
