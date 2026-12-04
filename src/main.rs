use fgd_gml::{dem, geotiff, source, vector};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "\
fgd — 国土地理院の基盤地図情報（GML）を変換する

使い方:
  fgd vector <XML・zip・フォルダ>... -o <出力>
        基本項目を GeoJSON にする。出力の拡張子で形式が決まる:
          .geojson  FeatureCollection
          .geojsonl / .geojsons / .ndjson / -（標準出力）  1行1地物（GeoJSONSeq）
      --class AdmArea,RdEdg   変換する地物の種類を絞る
      --split                 -o をフォルダとし、地物の種類ごとに <種類>.geojson を書く

  fgd dem <XML・zip・フォルダ>... -o <出力.tif> [--rgb <出力.tif>]
        数値標高モデルを結合して 1 枚の GeoTIFF（32bit 浮動小数点, EPSG:6668）にする
      --rgb <ファイル>         Terrain-RGB の GeoTIFF も書く

  fgd info <XML・zip・フォルダ>...
        ファイルごとの地物の種類と数、DEM のメッシュを表示する

共通:
  -j <数>   並列に処理するファイルの数（既定: CPU のコア数）
";

struct Args {
    inputs: Vec<PathBuf>,
    output: Option<PathBuf>,
    rgb: Option<PathBuf>,
    classes: Vec<String>,
    split: bool,
    jobs: usize,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut a = Args {
        inputs: Vec::new(),
        output: None,
        rgb: None,
        classes: Vec::new(),
        split: false,
        jobs: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
    };
    let mut it = args.iter();
    while let Some(x) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or(format!("{name} の値がありません"));
        match x.as_str() {
            "-o" | "--output" => a.output = Some(PathBuf::from(val("-o")?)),
            "--rgb" => a.rgb = Some(PathBuf::from(val("--rgb")?)),
            "--class" => {
                a.classes = val("--class")?
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .collect()
            }
            "--split" => a.split = true,
            "-j" | "--jobs" => a.jobs = val("-j")?.parse().map_err(|_| "-j は整数です")?,
            s if s.starts_with('-') && s != "-" => return Err(format!("不明なオプション: {s}")),
            _ => a.inputs.push(PathBuf::from(x)),
        }
    }
    a.jobs = a.jobs.max(1);
    if a.inputs.is_empty() {
        return Err("入力の XML・zip・フォルダを指定してください".into());
    }
    Ok(a)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str);
    if matches!(cmd, Some("-V" | "--version")) {
        println!("fgd {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let run = |f: fn(Args) -> Result<(), Box<dyn std::error::Error>>| match parse_args(&args[1..]) {
        Ok(a) => f(a),
        Err(e) => Err(e.into()),
    };
    let result = match cmd {
        Some("vector") => run(cmd_vector),
        Some("dem") => run(cmd_dem),
        Some("info") => run(cmd_info),
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("エラー: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `items` を `jobs` 個のスレッドで処理し、結果を元の順に `sink` へ渡す。
fn parallel_ordered<T: Sync, R: Send>(
    items: &[T],
    jobs: usize,
    work: impl Fn(&T) -> R + Sync,
    mut sink: impl FnMut(R) -> Result<(), Box<dyn std::error::Error>>,
) -> Result<(), Box<dyn std::error::Error>> {
    for chunk in items.chunks(jobs * 2) {
        let results: Vec<R> = std::thread::scope(|s| {
            let handles: Vec<_> = chunk.iter().map(|it| s.spawn(|| work(it))).collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("worker panicked"))
                .collect()
        });
        for r in results {
            sink(r)?;
        }
    }
    Ok(())
}

enum Out {
    Collection {
        w: BufWriter<Box<dyn Write>>,
        first: bool,
    },
    Seq(BufWriter<Box<dyn Write>>),
}

impl Out {
    fn open(path: &Path) -> std::io::Result<Self> {
        let s = path.to_string_lossy();
        let seq = s == "-"
            || [".geojsonl", ".geojsons", ".ndjson", ".jsonl"]
                .iter()
                .any(|e| s.ends_with(e));
        let raw: Box<dyn Write> = if s == "-" {
            Box::new(std::io::stdout())
        } else {
            Box::new(File::create(path)?)
        };
        let mut w = BufWriter::with_capacity(1 << 20, raw);
        if seq {
            Ok(Out::Seq(w))
        } else {
            w.write_all(b"{\"type\":\"FeatureCollection\",\"features\":[\n")?;
            Ok(Out::Collection { w, first: true })
        }
    }

    fn write(&mut self, line: &str) -> std::io::Result<()> {
        match self {
            Out::Seq(w) => {
                w.write_all(line.as_bytes())?;
                w.write_all(b"\n")
            }
            Out::Collection { w, first } => {
                if !*first {
                    w.write_all(b",\n")?;
                }
                *first = false;
                w.write_all(line.as_bytes())
            }
        }
    }

    fn finish(self) -> std::io::Result<()> {
        match self {
            Out::Seq(mut w) => w.flush(),
            Out::Collection { mut w, .. } => {
                w.write_all(b"\n]}\n")?;
                w.flush()
            }
        }
    }
}

type Converted = Result<Vec<(String, String)>, String>;

fn cmd_vector(a: Args) -> Result<(), Box<dyn std::error::Error>> {
    let output = a.output.clone().ok_or("-o <出力> を指定してください")?;
    let t = Instant::now();
    let files = source::collect(&a.inputs)?;
    let files: Vec<_> = files
        .into_iter()
        .filter(|f| !source::is_dem(&f.data))
        .collect();
    if files.is_empty() {
        return Err("基本項目の XML が見つかりません（DEM は fgd dem で変換します）".into());
    }
    let opts = vector::Options {
        classes: a.classes.clone(),
    };
    let mut outs: BTreeMap<String, Out> = BTreeMap::new();
    if a.split {
        std::fs::create_dir_all(&output)?;
    } else {
        outs.insert(String::new(), Out::open(&output)?);
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut emit = |class: String, line: &str| -> std::io::Result<()> {
        *counts.entry(class.clone()).or_default() += 1;
        let key = if a.split { class } else { String::new() };
        if !outs.contains_key(&key) {
            outs.insert(
                key.clone(),
                Out::open(&output.join(format!("{key}.geojson")))?,
            );
        }
        outs.get_mut(&key).expect("inserted").write(line)
    };
    if files.len() == 1 || a.jobs == 1 {
        // 1つずつ読み、地物ごとにそのまま書き出す（メモリを使わない）
        let mut line = String::new();
        for f in &files {
            let mut io_err = None;
            vector::read_features(&f.data, &opts, |feat| {
                if io_err.is_some() {
                    return;
                }
                line.clear();
                feat.write_geojson(&mut line);
                if let Err(e) = emit(feat.class, &line) {
                    io_err = Some(e);
                }
            })
            .map_err(|e| format!("{}: {e}", f.name))?;
            if let Some(e) = io_err {
                return Err(e.into());
            }
        }
    } else {
        parallel_ordered(
            &files,
            a.jobs,
            |f| -> Converted {
                let mut lines = Vec::new();
                vector::read_features(&f.data, &opts, |feat| {
                    let mut s = String::new();
                    feat.write_geojson(&mut s);
                    lines.push((feat.class, s));
                })
                .map_err(|e| format!("{}: {e}", f.name))?;
                Ok(lines)
            },
            |r| {
                for (class, line) in r? {
                    emit(class, &line)?;
                }
                Ok(())
            },
        )?;
    }
    for (_, o) in outs {
        o.finish()?;
    }
    let total: usize = counts.values().sum();
    eprintln!(
        "{} ファイル, {} 地物（{:.2} 秒）",
        files.len(),
        total,
        t.elapsed().as_secs_f64()
    );
    for (c, n) in &counts {
        eprintln!("  {c}: {n}");
    }
    Ok(())
}

fn cmd_dem(a: Args) -> Result<(), Box<dyn std::error::Error>> {
    let output = a.output.clone().ok_or("-o <出力.tif> を指定してください")?;
    let t = Instant::now();
    let files = source::collect(&a.inputs)?;
    let files: Vec<_> = files
        .into_iter()
        .filter(|f| source::is_dem(&f.data))
        .collect();
    if files.is_empty() {
        return Err("数値標高モデル（DEM）の XML が見つかりません".into());
    }
    let mut tiles = Vec::with_capacity(files.len());
    parallel_ordered(
        &files,
        a.jobs,
        |f| dem::Tile::parse(&f.data).map_err(|e| format!("{}: {e}", f.name)),
        |r| {
            tiles.push(r?);
            Ok(())
        },
    )?;
    let m = dem::mosaic(&tiles)?;
    drop(tiles);
    let gt = geotiff::GeoTransform {
        west: m.west,
        north: m.north,
        pixel_lon: m.pixel_lon,
        pixel_lat: m.pixel_lat,
        epsg: 6668,
    };
    std::fs::write(
        &output,
        geotiff::write_f32(m.width, m.height, &m.data, dem::NODATA, &gt)?,
    )?;
    if let Some(rgb) = &a.rgb {
        std::fs::write(
            rgb,
            geotiff::write_rgb8(m.width, m.height, &dem::terrain_rgb(&m.data), &gt)?,
        )?;
    }
    let valid = m.data.iter().filter(|&&v| v != dem::NODATA).count();
    eprintln!(
        "{} タイル → {}x{} 画素（値あり {:.1}%）→ {}（{:.2} 秒）",
        files.len(),
        m.width,
        m.height,
        100.0 * valid as f64 / m.data.len() as f64,
        output.display(),
        t.elapsed().as_secs_f64()
    );
    Ok(())
}

fn cmd_info(a: Args) -> Result<(), Box<dyn std::error::Error>> {
    let files = source::collect(&a.inputs)?;
    let opts = vector::Options::default();
    for f in &files {
        if source::is_dem(&f.data) {
            let t = dem::Tile::parse(&f.data)?;
            println!(
                "{}\tDEM\t{}\t{}\t{}x{}\t{:.6},{:.6} - {:.6},{:.6}",
                f.name,
                t.mesh,
                t.kind,
                t.width,
                t.height,
                t.lower.0,
                t.lower.1,
                t.upper.0,
                t.upper.1
            );
        } else {
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            vector::read_features(&f.data, &opts, |feat| {
                *counts.entry(feat.class).or_default() += 1
            })?;
            let s: Vec<String> = counts.iter().map(|(c, n)| format!("{c}={n}")).collect();
            println!("{}\tvector\t{}", f.name, s.join(" "));
        }
    }
    Ok(())
}
