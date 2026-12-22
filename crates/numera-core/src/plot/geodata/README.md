# World outline for maps

`world.txt` is the land, coastlines and country borders under `geoplot`, `geoscatter` and
`geodensityplot` (read by `plot/geo.rs`).

It is made with Natural Earth (https://www.naturalearthdata.com), which is in the public
domain: the 1:50m `ne_50m_land.geojson` and `ne_50m_admin_0_boundary_lines_land.geojson`
from https://github.com/nvkelso/natural-earth-vector (folder `geojson`), converted with

    python3 scripts/world-outline.py ne_50m_land.geojson ne_50m_admin_0_boundary_lines_land.geojson

(points rounded to 0.01°, simplified at 0.02°; `--tol` sets another tolerance). Run without arguments, the script writes a
coarse hand-drawn land outline instead, which needs no download.

Format: one shape per line, `L` (land ring) or `B` (border line), then `lon lat` pairs in
hundredths of a degree, each relative to the previous point (the first relative to 0 0).
Lines starting with `#` are comments.
