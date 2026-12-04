//! # fgd-gml
//!
//! 国土地理院の基盤地図情報（ダウンロードデータ, JPGIS 2.1 GML 形式）を変換します。
//!
//! - [`vector`]: 基本項目（行政区画・道路縁・建築物・等高線・標高点など）→ GeoJSON の地物
//! - [`dem`]: 数値標高モデル（DEM）→ 結合した標高の格子、Terrain-RGB
//! - [`geotiff`]: GDAL を使わない GeoTIFF の書き出し
//! - [`source`]: XML・zip（入れ子の zip も）・フォルダから XML を集める
//!
//! ```no_run
//! use fgd_gml::{source, vector};
//! let files = source::collect(&["FG-GML-533946-ALL-20240101.zip".into()])?;
//! for f in &files {
//!     vector::read_features(&f.data, &vector::Options::default(), |feat| {
//!         println!("{}", feat.to_geojson());
//!     })?;
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod dem;
pub mod geotiff;
pub mod source;
pub mod vector;
