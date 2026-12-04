use fgd_gml::vector;
use std::time::Instant;
fn main() {
    let p = std::env::args().nth(1).unwrap();
    let data = std::fs::read(&p).unwrap();
    let t = Instant::now();
    let mut feats = Vec::new();
    vector::read_features(&data, &Default::default(), |f| feats.push(f)).unwrap();
    println!("解析 {:.3}s", t.elapsed().as_secs_f64());
    let t = Instant::now();
    let n: usize = feats.iter().map(|f| f.to_geojson().to_string().len()).sum();
    println!("GeoJSON 化 {:.3}s ({n} bytes)", t.elapsed().as_secs_f64());
}
