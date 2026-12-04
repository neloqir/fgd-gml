//! GDAL を使わない、最小限の GeoTIFF の書き出し。
//!
//! - 標高: 32 ビット浮動小数点・1 バンド、Deflate 圧縮（浮動小数点用の予測子 3）
//! - Terrain-RGB: 8 ビット・3 バンド（RGB）、Deflate 圧縮（水平差分の予測子 2）
//! - 座標参照系: JGD2011 の地理座標（EPSG:6668）、ピクセルは面（PixelIsArea）

use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::Write;

/// 画像の地理的な位置。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeoTransform {
    /// 左上の経度。
    pub west: f64,
    /// 左上の緯度。
    pub north: f64,
    /// 1 ピクセルの経度方向の大きさ（度）。
    pub pixel_lon: f64,
    /// 1 ピクセルの緯度方向の大きさ（度、正の値）。
    pub pixel_lat: f64,
    /// EPSG コード（地理座標系）。
    pub epsg: u16,
}

const ROWS_PER_STRIP: usize = 16;

enum Value {
    Short(Vec<u16>),
    Long(Vec<u32>),
    Double(Vec<f64>),
    Ascii(String),
}

struct Tag {
    id: u16,
    value: Value,
}

/// 32 ビット浮動小数点の標高を GeoTIFF にします。
pub fn write_f32(
    width: usize,
    height: usize,
    data: &[f32],
    nodata: f32,
    gt: &GeoTransform,
) -> std::io::Result<Vec<u8>> {
    assert_eq!(data.len(), width * height);
    let strips = (0..height).step_by(ROWS_PER_STRIP).map(|y0| {
        let rows = ROWS_PER_STRIP.min(height - y0);
        let mut raw = Vec::with_capacity(rows * width * 4);
        let mut plane = vec![0u8; width * 4];
        for y in y0..y0 + rows {
            let row = &data[y * width..(y + 1) * width];
            // 予測子 3: バイトを上位から順にまとめ、行の中で差分を取る（libtiff の fpDiff と同じ）
            for (i, v) in row.iter().enumerate() {
                let b = v.to_be_bytes();
                for k in 0..4 {
                    plane[k * width + i] = b[k];
                }
            }
            for j in (1..plane.len()).rev() {
                plane[j] = plane[j].wrapping_sub(plane[j - 1]);
            }
            raw.extend_from_slice(&plane);
        }
        raw
    });
    let extra = vec![
        Tag {
            id: 258,
            value: Value::Short(vec![32]),
        },
        Tag {
            id: 262,
            value: Value::Short(vec![1]),
        },
        Tag {
            id: 277,
            value: Value::Short(vec![1]),
        },
        Tag {
            id: 317,
            value: Value::Short(vec![3]),
        },
        Tag {
            id: 339,
            value: Value::Short(vec![3]),
        },
        Tag {
            id: 42113,
            value: Value::Ascii(format_nodata(nodata)),
        },
    ];
    build(width, height, strips, extra, gt)
}

/// 8 ビット RGB の画像（Terrain-RGB など）を GeoTIFF にします。`rgb` は画素ごとに R, G, B の順。
pub fn write_rgb8(
    width: usize,
    height: usize,
    rgb: &[u8],
    gt: &GeoTransform,
) -> std::io::Result<Vec<u8>> {
    assert_eq!(rgb.len(), width * height * 3);
    let strips = (0..height).step_by(ROWS_PER_STRIP).map(|y0| {
        let rows = ROWS_PER_STRIP.min(height - y0);
        let mut raw = Vec::with_capacity(rows * width * 3);
        for y in y0..y0 + rows {
            let row = &rgb[y * width * 3..(y + 1) * width * 3];
            let start = raw.len();
            raw.extend_from_slice(row);
            // 予測子 2: 同じバンドの左の画素との差
            for j in (3..row.len()).rev() {
                raw[start + j] = raw[start + j].wrapping_sub(raw[start + j - 3]);
            }
        }
        raw
    });
    let extra = vec![
        Tag {
            id: 258,
            value: Value::Short(vec![8, 8, 8]),
        },
        Tag {
            id: 262,
            value: Value::Short(vec![2]),
        },
        Tag {
            id: 277,
            value: Value::Short(vec![3]),
        },
        Tag {
            id: 317,
            value: Value::Short(vec![2]),
        },
        Tag {
            id: 339,
            value: Value::Short(vec![1, 1, 1]),
        },
    ];
    build(width, height, strips, extra, gt)
}

fn format_nodata(v: f32) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// 帯（strip）ごとの Deflate 圧縮を CPU のコア数のスレッドで行う。
fn compress_parallel(raw: Vec<Vec<u8>>) -> std::io::Result<Vec<Vec<u8>>> {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .max(1);
    let per = raw.len().div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = raw
            .chunks(per)
            .map(|chunk| {
                s.spawn(move || {
                    chunk
                        .iter()
                        .map(|r| {
                            let mut enc = ZlibEncoder::new(
                                Vec::with_capacity(r.len() / 2),
                                Compression::new(6),
                            );
                            enc.write_all(r)?;
                            enc.finish()
                        })
                        .collect::<std::io::Result<Vec<_>>>()
                })
            })
            .collect();
        let mut out = Vec::with_capacity(raw.len());
        for h in handles {
            out.extend(h.join().expect("compression thread panicked")?);
        }
        Ok(out)
    })
}

fn build(
    width: usize,
    height: usize,
    strips: impl Iterator<Item = Vec<u8>>,
    extra: Vec<Tag>,
    gt: &GeoTransform,
) -> std::io::Result<Vec<u8>> {
    let mut out: Vec<u8> = b"II\x2a\0\0\0\0\0".to_vec(); // IFD の位置は最後に書く
    let mut offsets = Vec::new();
    let mut counts = Vec::new();
    for c in compress_parallel(strips.collect())? {
        if out.len() % 2 == 1 {
            out.push(0);
        }
        offsets.push(out.len() as u64);
        counts.push(c.len() as u32);
        out.extend_from_slice(&c);
    }
    if out.len() > u32::MAX as usize - 1_000_000 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "出力が 4GB を超えます（BigTIFF には未対応）。範囲を分けて変換してください",
        ));
    }

    let to_u32 = |v: usize| u32::try_from(v).expect("image size fits in u32");
    let mut tags = vec![
        Tag {
            id: 256,
            value: Value::Long(vec![to_u32(width)]),
        },
        Tag {
            id: 257,
            value: Value::Long(vec![to_u32(height)]),
        },
        Tag {
            id: 259,
            value: Value::Short(vec![8]),
        },
        Tag {
            id: 273,
            value: Value::Long(offsets.iter().map(|&o| o as u32).collect()),
        },
        Tag {
            id: 278,
            value: Value::Long(vec![to_u32(ROWS_PER_STRIP.min(height))]),
        },
        Tag {
            id: 279,
            value: Value::Long(counts),
        },
        Tag {
            id: 284,
            value: Value::Short(vec![1]),
        },
        Tag {
            id: 33550,
            value: Value::Double(vec![gt.pixel_lon, gt.pixel_lat, 0.0]),
        },
        Tag {
            id: 33922,
            value: Value::Double(vec![0.0, 0.0, 0.0, gt.west, gt.north, 0.0]),
        },
        Tag {
            id: 34735,
            value: Value::Short(vec![
                1, 1, 0, 4, // 版, 改訂, 小改訂, キーの数
                1024, 0, 1, 2, // GTModelType = 地理座標
                1025, 0, 1, 1, // GTRasterType = PixelIsArea
                2048, 0, 1, gt.epsg, // GeographicType
                2054, 0, 1, 9102, // 角度の単位 = 度
            ]),
        },
    ];
    tags.extend(extra);
    tags.sort_by_key(|t| t.id);

    // IFD を書く
    if out.len() % 2 == 1 {
        out.push(0);
    }
    let ifd_pos = out.len();
    out[4..8].copy_from_slice(&(ifd_pos as u32).to_le_bytes());
    let ifd_len = 2 + tags.len() * 12 + 4;
    let mut data_area: Vec<u8> = Vec::new();
    let data_base = ifd_pos + ifd_len;
    let mut ifd: Vec<u8> = Vec::with_capacity(ifd_len);
    ifd.extend_from_slice(&(tags.len() as u16).to_le_bytes());
    for t in &tags {
        let (typ, n, bytes): (u16, usize, Vec<u8>) = match &t.value {
            Value::Short(v) => (3, v.len(), v.iter().flat_map(|x| x.to_le_bytes()).collect()),
            Value::Long(v) => (4, v.len(), v.iter().flat_map(|x| x.to_le_bytes()).collect()),
            Value::Double(v) => (
                12,
                v.len(),
                v.iter().flat_map(|x| x.to_le_bytes()).collect(),
            ),
            Value::Ascii(s) => {
                let mut b = s.as_bytes().to_vec();
                b.push(0);
                (2, b.len(), b)
            }
        };
        ifd.extend_from_slice(&t.id.to_le_bytes());
        ifd.extend_from_slice(&typ.to_le_bytes());
        ifd.extend_from_slice(&(n as u32).to_le_bytes());
        if bytes.len() <= 4 {
            let mut v = bytes.clone();
            v.resize(4, 0);
            ifd.extend_from_slice(&v);
        } else {
            if data_area.len() % 2 == 1 {
                data_area.push(0);
            }
            let off = data_base + data_area.len();
            ifd.extend_from_slice(&(off as u32).to_le_bytes());
            data_area.extend_from_slice(&bytes);
        }
    }
    ifd.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&ifd);
    out.extend_from_slice(&data_area);
    Ok(out)
}
