use fgd_gml::{dem, geotiff, source};
use std::time::Instant;
fn main() {
    let p = std::env::args().nth(1).unwrap();
    let t = Instant::now();
    let files = source::collect(&[p.into()]).unwrap();
    println!("zip 展開 {:.3}s", t.elapsed().as_secs_f64());
    let t = Instant::now();
    let tiles: Vec<_> = files
        .iter()
        .map(|f| dem::Tile::parse(&f.data).unwrap())
        .collect();
    println!("XML 解析 {:.3}s", t.elapsed().as_secs_f64());
    let t = Instant::now();
    let m = dem::mosaic(&tiles).unwrap();
    println!("結合 {:.3}s", t.elapsed().as_secs_f64());
    let gt = geotiff::GeoTransform {
        west: m.west,
        north: m.north,
        pixel_lon: m.pixel_lon,
        pixel_lat: m.pixel_lat,
        epsg: 6668,
    };
    let t = Instant::now();
    let b = geotiff::write_f32(m.width, m.height, &m.data, dem::NODATA, &gt).unwrap();
    println!(
        "GeoTIFF {:.3}s ({} bytes)",
        t.elapsed().as_secs_f64(),
        b.len()
    );
}
