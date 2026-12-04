#!/usr/bin/env python3
"""基盤地図情報「数値標高モデル」と同じ形式の XML を、合成した地形で作る（試験・ベンチマーク用）。

使い方:
  python3 scripts/make_dem.py <出力.zip> [--kind 5A|10B] [--mesh 533946] [--tiles 100]

5A: 3次メッシュごとに 225x150 画素のタイル（2次メッシュ1つで最大100タイル）
10B: 2次メッシュごとに 1125x750 画素のタイル
一部のタイルは startPoint を 0 以外にし、値の数を格子より少なくし、海（-9999）を含めます。
"""
import argparse, io, math, zipfile

TEMPLATE = """<?xml version="1.0" encoding="UTF-8"?>
<Dataset xsi:schemaLocation="http://fgd.gsi.go.jp/spec/2008/FGD_GMLSchema FGD_GMLSchema.xsd" xmlns:gml="http://www.opengis.net/gml/3.2" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns="http://fgd.gsi.go.jp/spec/2008/FGD_GMLSchema" gml:id="Dataset1">
<gml:description>基盤地図情報メタデータ ID=fmdid:15-3101</gml:description>
<gml:name>基盤地図情報ダウンロードデータ（GML版）</gml:name>
<DEM gml:id="DEM001">
<fid>fgoid:10-00100-15-60101-{mesh}</fid>
<lfSpanFr gml:id="DEM001-1"><gml:timePosition>2016-10-01</gml:timePosition></lfSpanFr>
<devDate gml:id="DEM001-2"><gml:timePosition>2016-10-01</gml:timePosition></devDate>
<orgGILvl>0</orgGILvl>
<orgMDId>H23H0040</orgMDId>
<type>{kind}</type>
<mesh>{mesh}</mesh>
<coverage gml:id="DEM001-3">
<gml:boundedBy>
<gml:Envelope srsName="fguuid:jgd2011.bl">
<gml:lowerCorner>{lat0:.9f} {lon0:.9f}</gml:lowerCorner>
<gml:upperCorner>{lat1:.9f} {lon1:.9f}</gml:upperCorner>
</gml:Envelope>
</gml:boundedBy>
<gml:gridDomain>
<gml:Grid gml:id="DEM001-4" dimension="2">
<gml:limits>
<gml:GridEnvelope>
<gml:low>0 0</gml:low>
<gml:high>{hx} {hy}</gml:high>
</gml:GridEnvelope>
</gml:limits>
<gml:axisLabels>x y</gml:axisLabels>
</gml:Grid>
</gml:gridDomain>
<gml:rangeSet>
<gml:DataBlock>
<gml:rangeParameters><gml:QuantityList uom="DEM構成点"/></gml:rangeParameters>
<gml:tupleList>
{tuples}
</gml:tupleList>
</gml:DataBlock>
</gml:rangeSet>
<gml:coverageFunction>
<gml:GridFunction>
<gml:sequenceRule order="+x-y">Linear</gml:sequenceRule>
<gml:startPoint>{sx} {sy}</gml:startPoint>
</gml:GridFunction>
</gml:coverageFunction>
</coverage>
</DEM>
</Dataset>
"""


def height(lat, lon):
    """合成の地形（丘と谷、東側は海）。"""
    h = 40 + 30 * math.sin(lat * 900) * math.cos(lon * 700) + 15 * math.sin((lat + lon) * 2500)
    return h if lon < 139.84 else -9999.0


def tile_xml(kind, mesh, lat0, lon0, dlat, dlon, nx, ny, start=(0, 0), truncate=0):
    rows = []
    for y in range(ny):
        for x in range(nx):
            if y < start[1] or (y == start[1] and x < start[0]):
                continue
            lat = lat0 + dlat - (y + 0.5) * dlat / ny
            lon = lon0 + (x + 0.5) * dlon / nx
            h = height(lat, lon)
            if h == -9999.0:
                rows.append("海水面,-9999.")
            else:
                rows.append(f"地表面,{h:.2f}")
    if truncate:
        rows = rows[:-truncate]
    return TEMPLATE.format(kind=kind, mesh=mesh, lat0=lat0, lon0=lon0, lat1=lat0 + dlat, lon1=lon0 + dlon,
                           hx=nx - 1, hy=ny - 1, tuples="\n".join(rows), sx=start[0], sy=start[1])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--kind", default="5A", choices=["5A", "10B"])
    ap.add_argument("--mesh", default="533946")
    ap.add_argument("--tiles", type=int, default=100)
    a = ap.parse_args()
    m = a.mesh
    lat2 = int(m[:2]) / 1.5 + int(m[4]) / 12
    lon2 = int(m[2:4]) + 100 + int(m[5]) / 8
    with zipfile.ZipFile(a.out, "w", zipfile.ZIP_DEFLATED) as z:
        if a.kind == "10B":
            xml = tile_xml("10mメッシュ（標高）", m, lat2, lon2, 1 / 12, 1 / 8, 1125, 750)
            z.writestr(f"FG-GML-{m[:4]}-{m[4:]}-dem10b-20161001.xml", xml)
            return
        n = 0
        for i in range(10):
            for j in range(10):
                if n >= a.tiles:
                    break
                code = f"{m}{i}{j}"
                start = (37, 2) if n == 1 else (0, 0)
                trunc = 500 if n == 2 else 0
                xml = tile_xml("5mメッシュ（標高）", code, lat2 + i / 120, lon2 + j / 80, 1 / 120, 1 / 80, 225, 150, start, trunc)
                z.writestr(f"FG-GML-{m[:4]}-{m[4:]}-{i}{j}-DEM5A-20161001.xml", xml)
                n += 1


if __name__ == "__main__":
    main()
