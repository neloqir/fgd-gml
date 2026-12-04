//! 基盤地図情報「数値標高モデル」（DEM1A・DEM5A〜C・DEM10A/B など）の読み込みと結合。

use quick_xml::events::Event;
use quick_xml::Reader;
use std::fmt;

/// 標高のない画素の値。
pub const NODATA: f32 = -9999.0;

/// エラー。
#[derive(Debug)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// DEM のタイル1つ（XML ファイル1つ）。
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    /// メッシュコード。
    pub mesh: String,
    /// 種類（`5mメッシュ（数値地形）` など）。
    pub kind: String,
    /// 南西の角（緯度, 経度）。
    pub lower: (f64, f64),
    /// 北東の角（緯度, 経度）。
    pub upper: (f64, f64),
    /// 横の画素数。
    pub width: usize,
    /// 縦の画素数。
    pub height: usize,
    /// 標高（北西から行ごと）。値がない画素は [`NODATA`]。
    pub data: Vec<f32>,
}

impl Tile {
    /// 1 画素の経度方向の大きさ（度）。
    pub fn pixel_lon(&self) -> f64 {
        (self.upper.1 - self.lower.1) / self.width as f64
    }

    /// 1 画素の緯度方向の大きさ（度）。
    pub fn pixel_lat(&self) -> f64 {
        (self.upper.0 - self.lower.0) / self.height as f64
    }

    /// XML を読みます。
    pub fn parse(xml: &[u8]) -> Result<Self, Error> {
        let mut reader = Reader::from_reader(xml);
        reader.config_mut().trim_text(true);
        let mut buf = Vec::new();
        let mut path: Vec<Vec<u8>> = Vec::new();
        let mut mesh = None;
        let mut kind = String::new();
        let (mut lower, mut upper, mut high, mut start) = (None, None, None, None);
        let mut tuples: Option<String> = None;

        loop {
            match reader
                .read_event_into(&mut buf)
                .map_err(|e| Error(format!("XML: {e}")))?
            {
                Event::Start(e) => path.push(e.local_name().as_ref().to_vec()),
                Event::End(_) => {
                    path.pop();
                }
                Event::Text(t) => {
                    let Some(last) = path.last() else { continue };
                    let in_dem = path.iter().any(|p| p == b"DEM");
                    if !in_dem {
                        continue;
                    }
                    let s = t.unescape().map_err(|e| Error(format!("XML: {e}")))?;
                    match last.as_slice() {
                        b"mesh" => mesh = Some(s.trim().to_string()),
                        b"type" => kind = s.trim().to_string(),
                        b"lowerCorner" => lower = Some(pair_f64(&s)?),
                        b"upperCorner" => upper = Some(pair_f64(&s)?),
                        b"high" => high = Some(pair_usize(&s)?),
                        b"startPoint" => start = Some(pair_usize(&s)?),
                        b"tupleList" => tuples.get_or_insert_with(String::new).push_str(&s),
                        _ => {}
                    }
                }
                Event::Eof => break,
                _ => {}
            }
            buf.clear();
        }
        let missing = |what: &str| Error(format!("DEM の XML に {what} がありません"));
        let (lower, upper) = (
            lower.ok_or_else(|| missing("lowerCorner"))?,
            upper.ok_or_else(|| missing("upperCorner"))?,
        );
        let high = high.ok_or_else(|| missing("gml:high"))?;
        let (width, height) = (high.0 + 1, high.1 + 1);
        let start = start.unwrap_or((0, 0));
        if start.0 >= width || start.1 >= height {
            return Err(Error(format!(
                "startPoint {start:?} が範囲 {width}x{height} の外です"
            )));
        }
        let mut data = vec![NODATA; width * height];
        // 北西の startPoint から右へ、行の終わりで次の行の左端へ（sequenceRule "+x-y" Linear）
        let mut idx = start.1 * width + start.0;
        for line in tuples.unwrap_or_default().lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if idx >= data.len() {
                return Err(Error("tupleList の値が格子の数より多いです".into()));
            }
            let v = line.rsplit(',').next().unwrap_or_default().trim();
            let v: f32 = v
                .parse()
                .map_err(|_| Error(format!("標高が数値ではありません: {line}")))?;
            data[idx] = if v <= -9998.0 { NODATA } else { v };
            idx += 1;
        }
        Ok(Tile {
            mesh: mesh.unwrap_or_default(),
            kind,
            lower,
            upper,
            width,
            height,
            data,
        })
    }
}

fn pair_f64(s: &str) -> Result<(f64, f64), Error> {
    let mut it = s.split_ascii_whitespace().map(|t| t.parse::<f64>());
    match (it.next(), it.next()) {
        (Some(Ok(a)), Some(Ok(b))) => Ok((a, b)),
        _ => Err(Error(format!("2つの数値ではありません: {s}"))),
    }
}

fn pair_usize(s: &str) -> Result<(usize, usize), Error> {
    let mut it = s.split_ascii_whitespace().map(|t| t.parse::<usize>());
    match (it.next(), it.next()) {
        (Some(Ok(a)), Some(Ok(b))) => Ok((a, b)),
        _ => Err(Error(format!("2つの整数ではありません: {s}"))),
    }
}

/// 複数のタイルを結合した標高。
#[derive(Debug, Clone, PartialEq)]
pub struct Mosaic {
    /// 西端の経度。
    pub west: f64,
    /// 北端の緯度。
    pub north: f64,
    /// 1 画素の経度方向の大きさ。
    pub pixel_lon: f64,
    /// 1 画素の緯度方向の大きさ。
    pub pixel_lat: f64,
    /// 横の画素数。
    pub width: usize,
    /// 縦の画素数。
    pub height: usize,
    /// 標高（北西から行ごと）。
    pub data: Vec<f32>,
}

/// 同じ解像度のタイルを1枚にまとめます。重なる部分は、値のあるタイルが優先されます。
pub fn mosaic(tiles: &[Tile]) -> Result<Mosaic, Error> {
    let first = tiles
        .first()
        .ok_or_else(|| Error("DEM のタイルがありません".into()))?;
    let (px, py) = (first.pixel_lon(), first.pixel_lat());
    for t in tiles {
        let close = |a: f64, b: f64| ((a - b) / b).abs() < 1e-6;
        if !close(t.pixel_lon(), px) || !close(t.pixel_lat(), py) {
            return Err(Error(format!(
                "解像度の違うタイルは結合できません（{} と {}）。種類ごとに分けて変換してください",
                first.kind, t.kind
            )));
        }
    }
    let west = tiles
        .iter()
        .map(|t| t.lower.1)
        .fold(f64::INFINITY, f64::min);
    let east = tiles
        .iter()
        .map(|t| t.upper.1)
        .fold(f64::NEG_INFINITY, f64::max);
    let south = tiles
        .iter()
        .map(|t| t.lower.0)
        .fold(f64::INFINITY, f64::min);
    let north = tiles
        .iter()
        .map(|t| t.upper.0)
        .fold(f64::NEG_INFINITY, f64::max);
    let width = ((east - west) / px).round() as usize;
    let height = ((north - south) / py).round() as usize;
    let cells = width
        .checked_mul(height)
        .filter(|&c| c <= 2_000_000_000)
        .ok_or_else(|| Error(format!("結合後の画像が大きすぎます（{width}x{height}）")))?;
    let mut data = vec![NODATA; cells];
    for t in tiles {
        let x0 = ((t.lower.1 - west) / px).round() as usize;
        let y0 = ((north - t.upper.0) / py).round() as usize;
        for y in 0..t.height {
            let src = &t.data[y * t.width..(y + 1) * t.width];
            let dst = &mut data[(y0 + y) * width + x0..(y0 + y) * width + x0 + t.width];
            for (d, &s) in dst.iter_mut().zip(src) {
                if s != NODATA {
                    *d = s;
                }
            }
        }
    }
    Ok(Mosaic {
        west,
        north,
        pixel_lon: px,
        pixel_lat: py,
        width,
        height,
        data,
    })
}

/// 標高を Mapbox Terrain-RGB の色にします（`height = -10000 + (R*65536 + G*256 + B) * 0.1`）。
/// 値のない画素は標高 0m の色にします。
pub fn terrain_rgb(data: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() * 3);
    for &h in data {
        let h = if h == NODATA { 0.0 } else { h as f64 };
        let v = ((h + 10000.0) * 10.0).round().clamp(0.0, 16_777_215.0) as u32;
        out.extend_from_slice(&[(v >> 16) as u8, (v >> 8) as u8, v as u8]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_encoding() {
        assert_eq!(terrain_rgb(&[0.0]), vec![1, 134, 160]);
        assert_eq!(terrain_rgb(&[NODATA]), vec![1, 134, 160]);
        let c = terrain_rgb(&[3776.2]);
        let h = -10000.0 + (c[0] as f64 * 65536.0 + c[1] as f64 * 256.0 + c[2] as f64) * 0.1;
        assert!((h - 3776.2).abs() < 0.051);
    }
}
