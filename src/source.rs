//! 入力ファイル（XML・zip・フォルダ）を集める。
//!
//! 基盤地図情報のダウンロードファイルは zip の中に XML が入っており、
//! zip の中に zip が入っていることもあるため、どちらも展開せずにメモリ上で読みます。

use std::io::Read;
use std::path::{Path, PathBuf};

/// 読み込んだ XML ファイル1つ分。
#[derive(Debug, Clone)]
pub struct Source {
    /// 表示用の名前（zip の中のファイルは `外側.zip!/中.xml`）。
    pub name: String,
    /// 内容。
    pub data: Vec<u8>,
}

/// フォルダ・zip・XML のパスから XML ファイルを集めます（名前順）。
pub fn collect(paths: &[PathBuf]) -> std::io::Result<Vec<Source>> {
    let mut out = Vec::new();
    for p in paths {
        collect_one(p, &mut out)?;
    }
    Ok(out)
}

fn collect_one(p: &Path, out: &mut Vec<Source>) -> std::io::Result<()> {
    if p.is_dir() {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(p)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        entries.sort();
        for e in entries {
            collect_one(&e, out)?;
        }
        return Ok(());
    }
    let name = p.display().to_string();
    match ext(&name).as_str() {
        "zip" => read_zip(&name, std::fs::read(p)?, out),
        "xml" => {
            out.push(Source {
                name,
                data: std::fs::read(p)?,
            });
            Ok(())
        }
        _ => Ok(()),
    }
}

fn ext(name: &str) -> String {
    name.rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn read_zip(name: &str, bytes: Vec<u8>, out: &mut Vec<Source>) -> std::io::Result<()> {
    let invalid = |e: zip::result::ZipError| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{name}: {e}"))
    };
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(invalid)?;
    let mut names: Vec<(usize, String)> = (0..zip.len())
        .filter_map(|i| zip.name_for_index(i).map(|n| (i, n.to_string())))
        .collect();
    names.sort_by(|a, b| a.1.cmp(&b.1));
    for (i, inner) in names {
        // macOS が作る余計なファイルは読まない
        if inner.starts_with("__MACOSX/")
            || inner
                .rsplit('/')
                .next()
                .is_some_and(|b| b.starts_with("._"))
        {
            continue;
        }
        let kind = ext(&inner);
        if kind != "xml" && kind != "zip" {
            continue;
        }
        let mut f = zip.by_index(i).map_err(invalid)?;
        let mut data = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut data)?;
        let full = format!("{name}!/{inner}");
        if kind == "zip" {
            read_zip(&full, data, out)?;
        } else {
            out.push(Source { name: full, data });
        }
    }
    Ok(())
}

/// XML の中身から、数値標高モデル（DEM）のファイルかどうかを判定します。
pub fn is_dem(data: &[u8]) -> bool {
    let head = &data[..data.len().min(4096)];
    head.windows(5).any(|w| w == b"<DEM ") || head.windows(5).any(|w| w == b"<DEM>")
}
