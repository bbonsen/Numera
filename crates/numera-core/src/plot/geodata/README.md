# World outline for maps

`world.txt` is the land under `geoplot`, `geoscatter` and `geodensityplot` (read by
`plot/geo.rs`). It is written by `scripts/world-outline.py`:

- With no arguments, the script writes a coarse outline of the continents and large
  islands, drawn by hand for Numera (about 1000 points, no country borders). It is
  released under the project's licence. It is meant for maps of the world or of a
  continent; coastlines are rough at the scale of a single country.
- Given Natural Earth's 1:110m `ne_110m_land.geojson` and
  `ne_110m_admin_0_boundary_lines_land.geojson` (public domain,
  https://www.naturalearthdata.com), it converts those instead, with country borders.

Format: one shape per line, `L` (land ring) or `B` (border line), then `lon lat` pairs in
hundredths of a degree, each relative to the previous point (the first relative to 0 0).
