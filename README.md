# fgd-gml

国土地理院の[基盤地図情報](https://service.gsi.go.jp/kiban/)（ダウンロードデータ, JPGIS 2.1 GML 形式）を変換する Rust 製のツールです。

- **基本項目 → GeoJSON**: 行政区画・道路縁・建築物・等高線・標高点など、すべての地物の種類
- **数値標高モデル（DEM）→ 1 枚の GeoTIFF**: 複数のタイルを結合（32bit 浮動小数点, EPSG:6668）、Terrain-RGB も出力可
- **実行ファイル 1 つ**: GDAL・Python 不要。Windows・macOS・Linux で動きます
- **zip のまま読める**: ダウンロードした zip（zip の中の zip も）をそのまま指定できます

国土地理院の「基盤地図情報ビューア」による変換は Windows 専用で、DEM の変換ツールは Python・GDAL や QGIS が必要なものが中心です。
このツールは、それらを入れずにコマンド 1 つで GIS で使える形式にすることを目的にしています。

## 使い方

```sh
cargo install --git https://github.com/neloqir/fgd-gml

# 基本項目（zip・XML・フォルダを指定できる）
fgd vector FG-GML-533946-ALL-20240101.zip -o tokyo.geojson
fgd vector FG-GML-533946-ALL-20240101.zip -o layers/ --split          # 地物の種類ごとのファイル
fgd vector ./downloads --class BldA,RdEdg -o bld_rd.geojsonl          # 1 行 1 地物（GeoJSONSeq）

# 数値標高モデル
fgd dem FG-GML-5339-46-DEM5A.zip FG-GML-5339-47-DEM5A.zip -o dem.tif
fgd dem ./dem5a/ -o dem.tif --rgb terrain-rgb.tif

# 中身の確認
fgd info FG-GML-533946-ALL-20240101.zip
```

### 出力の内容

**GeoJSON**
- 座標は [経度, 緯度]（元の GML は緯度・経度の順）。測地系は元データのまま（JGD2011。GeoJSON の WGS84 とは実用上ほぼ同じ）
- 面の向きは RFC 7946 に合わせます（外周は反時計回り、穴は時計回り）
- `properties` には `class`（地物の種類）、`gml_id` と、元の属性（`fid`・`lfSpanFr`・`type`・`name`・`admCode` など）がすべて入ります
- 値は文字列のままです（`admCode` などのコードの先頭の 0 を保つため）。標高 `alti` だけ数値にします

**GeoTIFF（DEM）**
- 32bit 浮動小数点・1 バンド、値のない画素は `-9999`（GDAL の NoData として設定）
- 座標参照系は JGD2011 の地理座標（EPSG:6668）、Deflate 圧縮
- 解像度の違うタイル（5m と 10m など）は結合できないため、種類ごとに分けて指定してください

**Terrain-RGB**
- Mapbox の形式（`標高 = -10000 + (R×65536 + G×256 + B) × 0.1`）、値のない画素は 0m の色
- 座標参照系は EPSG:6668 のままです。Web 地図のタイルにするには `gdalwarp -t_srs EPSG:3857` などで変換してください

### ライブラリとして

```rust
use fgd_gml::{source, vector};

for f in source::collect(&["FG-GML-533946-ALL-20240101.zip".into()])? {
    vector::read_features(&f.data, &vector::Options::default(), |feat| {
        println!("{} {:?}", feat.class, feat.geometry);
    })?;
}
```

## 確かめていること

- **DEM**: 基盤地図情報と同じ形式で作った 5m メッシュ 100 タイル（startPoint が 0 でないタイル、値が格子より少ないタイル、海の `-9999` を含む）と 10m メッシュを変換し、
  GDAL 3.12（rasterio）で読んだ結果を、XML から別に組み立てた格子（MIERUNE の [convert_fgd_dem](https://github.com/MIERUNE/convert_fgd_dem) と同じ置き方）と比べ、
  **全 421 万画素が一致**、座標参照系・位置・NoData も正しいことを確かめました（`scripts/verify_with_gdal.py`）
- **GeoJSON**: 30 万地物の出力の面を shapely で検査し、不正な形状はありませんでした

> 実際のダウンロードデータはログインが必要なため、テストには仕様に合わせて作ったデータを使っています。
> 実データで問題があれば Issue で知らせてください。

## 速度（2 コアの Linux VM で測定）

| 処理 | データ | 時間 |
|---|---|---|
| `fgd dem`（読み込み・結合・GeoTIFF 書き出しまで） | 5m メッシュ 100 タイル（2250×1500 画素） | 0.35 秒 |
| 参考: Python（正規表現＋NumPy）で XML を配列にするだけ | 同じ | 0.88 秒 |
| `fgd vector` | 30 万地物（232 MB の XML） | 1.27 秒 |
| 参考: Python の ElementTree で読むだけ（変換なし） | 同じ | 4.24 秒 |

Python の数値は比較用に書いた最小限の処理で、既存のツールそのものの速度ではありません。
コア数の多い環境では、複数のファイルを並列に処理するため速くなります（`-j` で指定）。

## 制限

- BigTIFF には未対応のため、4GB を超える GeoTIFF は書けません（範囲を分けてください）
- GeoTIFF の座標参照系の変換（投影）はしません
- 出力の形式は GeoJSON / GeoJSONSeq だけです（GeoPackage・FlatGeobuf は未対応）

## ライセンス

MIT または Apache-2.0 のどちらかを選べます。
