#!/usr/bin/env python3
"""fgd dem の出力を GDAL（rasterio）で読み、XML から別に組み立てた格子と画素ごとに比べる。

使い方: python3 scripts/verify_with_gdal.py <入力.zip> <fgd の出力.tif> [<Terrain-RGB.tif>]
必要なもの: pip install rasterio numpy
"""
import re, sys, zipfile
import numpy as np
import rasterio

NODATA = -9999.0


def read_tiles(zpath):
    tiles = []
    with zipfile.ZipFile(zpath) as z:
        for n in sorted(z.namelist()):
            if not n.endswith(".xml"):
                continue
            s = z.read(n).decode("utf-8")
            g = lambda tag: re.search(rf"<gml:{tag}>([^<]*)</gml:{tag}>", s).group(1).split()
            lat0, lon0 = map(float, g("lowerCorner"))
            lat1, lon1 = map(float, g("upperCorner"))
            hx, hy = map(int, g("high"))
            sx, sy = map(int, g("startPoint"))
            body = re.search(r"<gml:tupleList>(.*)</gml:tupleList>", s, re.S).group(1).strip().split("\n")
            vals = [float(v.split(",")[1]) for v in body]
            nx, ny = hx + 1, hy + 1
            a = np.full((ny, nx), NODATA, np.float32)
            # MIERUNE convert_fgd_dem と同じ置き方（startPoint の行だけ途中から、あとは行頭から）
            i, x0 = 0, sx
            for y in range(sy, ny):
                for x in range(x0, nx):
                    if i >= len(vals):
                        break
                    a[y, x] = vals[i]
                    i += 1
                x0 = 0
            tiles.append((lat0, lon0, lat1, lon1, a))
    return tiles


def main():
    zpath, tif = sys.argv[1], sys.argv[2]
    tiles = read_tiles(zpath)
    west = min(t[1] for t in tiles); north = max(t[2] for t in tiles)
    px = (tiles[0][3] - tiles[0][1]) / tiles[0][4].shape[1]
    py = (tiles[0][2] - tiles[0][0]) / tiles[0][4].shape[0]
    with rasterio.open(tif) as ds:
        print("CRS:", ds.crs, " size:", ds.width, "x", ds.height, " nodata:", ds.nodata, " dtype:", ds.dtypes[0])
        print("transform:", tuple(round(v, 12) for v in ds.transform[:6]))
        assert ds.crs.to_epsg() == 6668, ds.crs
        assert ds.nodata == NODATA
        assert abs(ds.transform.c - west) < 1e-9 and abs(ds.transform.f - north) < 1e-9
        assert abs(ds.transform.a - px) < 1e-12 and abs(ds.transform.e + py) < 1e-12
        got = ds.read(1)
    exp = np.full_like(got, NODATA)
    for lat0, lon0, lat1, lon1, a in tiles:
        x = round((lon0 - west) / px); y = round((north - lat1) / py)
        sub = exp[y:y + a.shape[0], x:x + a.shape[1]]
        np.copyto(sub, a, where=a != NODATA)
    diff = np.abs(got.astype(np.float64) - exp.astype(np.float64))
    print("画素の不一致:", int((diff > 0).sum()), "/", got.size, " 最大差:", float(diff.max()))
    assert (diff == 0).all()
    if len(sys.argv) > 3:
        with rasterio.open(sys.argv[3]) as ds:
            r, g, b = (ds.read(i).astype(np.float64) for i in (1, 2, 3))
            assert ds.crs.to_epsg() == 6668 and ds.count == 3
        h = -10000 + (r * 65536 + g * 256 + b) * 0.1
        valid = exp != NODATA
        err = np.abs(h[valid] - exp[valid])
        print("Terrain-RGB の復元誤差: 最大", round(float(err.max()), 4), "m（0.05m 以内が正しい）")
        assert err.max() <= 0.0501
        assert np.allclose(h[~valid], 0.0, atol=0.05)
    print("OK")


if __name__ == "__main__":
    main()
