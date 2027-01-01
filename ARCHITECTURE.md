# Numera — architecture and roadmap

> Project name: Numera. Scripts use `.nm`, notebooks `.nmd`, models `.nsim`.

Numera is an open-source, cross-platform (Windows, macOS, Linux) environment for numerical and
symbolic math, written in Rust. It combines:

1. **A matrix language** close to MATLAB/Octave m-script, but friendlier.
2. **Notebooks** that mix prose, LaTeX math, code, results and plots, and export to papers.
3. **Symbolic math** (simplify, differentiate, integrate, solve, Laplace/Z transforms).
4. **A large plotting library** (2-D, 3-D, statistical, control-specific plots).
5. **Big-data analysis** (columnar tables, lazy queries, out-of-core files).
6. **A block-diagram simulator** (Simulink/Xcos-like) with ODE solvers.
7. **Model-based design**: generate complete C (later Rust) firmware for microcontrollers.
8. **A CLI and an MCP server**, so agents can use everything above.

---

## 1. Guiding principles

| Principle | What it means in practice |
|---|---|
| One kernel, many faces | GUI, CLI, notebooks and MCP all talk to the same `numera-core` interpreter. No feature lives only in the GUI. |
| Plain-text files | Scripts (`.nm`), notebooks (`.nmd`, Markdown) and models (`.nsim`) are diffable and git-friendly. |
| Friendlier than MATLAB | Clear error messages with the line and a hint; `help foo` everywhere; sensible defaults; no license manager; one installer. |
| M-script familiarity | 1-based indexing, `[1 2; 3 4]`, `A'`, `.*`, `end`, `;` to suppress output — so existing users and `.m` files carry over. |
| Pure Rust where possible | Easy cross-compilation, single static binary for the CLI, no Fortran toolchain required. |
| Deterministic codegen | The C generated from a model is readable, static-memory, MISRA-friendly and reproducible bit-for-bit. |

---

## 2. Workspace layout

```
numera/
├── crates/
│   ├── numera-core/      language: lexer, parser, interpreter, values, builtins   [MVP done]
│   │   ├── control/      LTI/MIMO models, delays, design, identification, reduction [phase 5 done]
│   │   └── signal/       FFT, filtering, IIR/FIR design, spectra                    [phase 1b]
│   ├── (plot)            plot spec + SVG renderer, 20+ plot types                  [phase 3: numera-core::plot]
│   ├── (notebook)        .nmd notebook format, execution, export                    [MVP: numera-core::notebook]
│   ├── numera-sim/       block diagrams, ODE solvers, C code generation             [MVP done]
│   ├── numera-mcp/       MCP server (JSON-RPC over stdio)                            [MVP done]
│   ├── numera-kernel/    JSON command API for the app and browser mode               [MVP done]
│   ├── numera-doc/       notebook export: PDF (Typst) and OpenDocument text            [done]
│   ├── numera-cli/       `numera` binary: repl, run, notebook, sim, codegen, mcp     [MVP done]
│   ├── numera-sym/       computer algebra system (no dependencies)                   [phase 4 done]
│   ├── (data)            tables, CSV IO, sort/group/join, dates (time.rs)           [phase 3: numera-core::data]
│   ├── numera-data/      Parquet, Arrow IPC, Excel .xlsx and MAT v5 files            [phase 3 done]
│   └── numera-app/       desktop GUI (Tauri 2; UI in /ui)                            [MVP done]
```

### Dependency direction

```
numera-app ─┐
numera-cli ─┼─► numera-mcp ─► numera-core ◄─ numera-sim
            │                  ▲  │  ▲
            └─► numera-notebook ┘  │  └── numera-data, numera-plot
                                   ▼
                               numera-sym
```

`numera-sym` is the exception: it is a pure engine with no dependencies, and `numera-core`
depends on it, because symbolic values are a `Value` variant (`Value::Sym`) whose operators,
display and indexing live in the interpreter. The glue (builtins, conversions) is
`numera-core::symbolic`.

`numera-core` never depends on GUI code. Everything else plugs in by registering builtins
(`interp.register("simulate", ...)`).

---

## 3. The language

### 3.1 Compatibility target
Run the common subset of Octave/MATLAB scripts unchanged: numeric matrices, strings,
logical indexing, `if/for/while/switch/try`, functions in files, anonymous functions
(`@(x) x.^2`), structs and cell arrays. Toolbox-specific functions are re-implemented in
Numera's standard library rather than emulated.

### 3.2 Friendlier additions (opt-in, never breaking m-compatibility)
- `x = 3 m/s` — optional **physical units** checked at runtime.
- `print "x = {x:.3f}"` — string interpolation instead of `fprintf` puzzles.
- `A |> sum |> sqrt` — pipelines for data work.
- Error messages show the source line, a caret, and a suggestion
  (e.g. *"Inner dimensions differ: 3×2 * 3×2. Did you mean `.*`?"*).

### 3.3 Implementation
- Hand-written lexer and Pratt/precedence-climbing parser → AST (MVP).
- Tree-walking interpreter first; later compile AST → register bytecode for speed, and
  vectorised builtins carry the heavy lifting anyway.
- **Linear algebra:** done by [`faer`](https://github.com/sarah-quinones/faer-rs) (pure Rust,
  BLAS-class speed) behind the `Matrix` API. `Matrix` keeps its elements column-major, which
  is faer's layout, so `Matrix::view()` hands them to faer without copying; element-wise work
  stays in `Matrix`. The elements are a `cow::Data`: shared by copies of the matrix until one
  of them is changed (writing through `&mut` copies first), with one element kept inline. It
  reads like a `[f64]`; `into_vec()` gives a `Vec<f64>` without copying when nothing shares it. faer provides products, partial-pivot LU (`A\b`, `det`, `inv`, `lu`),
  QR (least squares for tall systems, `qr`), Cholesky, SVD (`svd`, `rank`, `cond`, `pinv`,
  matrix 2-norm) and symmetric and general eigenvalues (`eig`, `roots`, `poly`). `expm` is
  Padé(6,6) scaling and squaring on top of these. faer keeps its Schur routines private, so
  `linalg.rs` has its own Householder QR (with column pivoting) and Hessenberg reduction, a
  Francis double-shift QR for the real Schur form (2×2 blocks standardized as LAPACK's
  `dlanv2`), a complex shifted QR, `rsf2csf`, and the matrix functions on the triangular
  Schur form: `sqrtm` (Björck–Hammarling), `logm` (inverse scaling and squaring) and `funm`
  (Davies–Higham Schur–Parlett with reordering). It works on a small complex matrix type
  whose real inputs stay exactly real. `qz` and `hess(A, B)` call faer's public generalized
  Hessenberg and QZ routines. Singular and rank-deficient systems are
  reported as errors that point to `pinv`, rather than returning Inf/NaN.
  `cargo run --release -p numera-core --example bench_linalg` times the main operations; on an
  Apple M5 Max, faer is about 26× faster than the old hand-written loops for a 1000×1000
  product (5.7 ms) and 14× faster for `A\b` (16 ms). Sparse matrices via `faer::sparse` later.
- **Types:** `Value` holds real and logical matrices, strings, function handles, struct
  arrays and cell arrays (`containers.rs`, column-major like `Matrix`), complex arrays
  (`complex.rs`: a pair of real matrices; results with no imaginary part turn real again),
  plus LTI systems, tables and symbolic values. Container indexing and assignment reuse the
  numeric code on a matrix of element positions, so growing, deleting and `end` behave the
  same everywhere. Assignment targets are paths (`s.a{2}(3) = v`) applied recursively.
  Complex linear algebra goes through the real 2n×2n form. `eig(A, "parts")` and
  `roots(p, "parts")` still give `[real, imaginary]` columns. Integer classes and `single`
  are `Value::Typed` (`numtype.rs`), N-D shapes live on `Matrix` (`nd.rs`). A typed array
  keeps its numbers as doubles; int64/uint64 values beyond 2^53 also keep an exact `i128`
  copy (`TypedArray::exact`), used by arithmetic, comparisons, display, `abs`/`mod`/`rem`,
  `idivide` and the bit functions. Indexing, assignment, concatenation and reshaping carry
  it with the element-positions trick (`numtype::Pool`); other builtins (`sum`, `sort`,
  `max`, `sprintf`, …) and MAT/HDF5 files still see the nearest double.
- **Scalars in loops:** there is no separate scalar value; a real scalar is a 1×1 `Matrix`.
  The interpreter avoids allocating one per operation instead: `eval_operand` carries real
  scalars through arithmetic, comparisons, `x(i)` and `s.f` reads as plain `f64`
  (`Operand::Real`), and assignments write a scalar into a variable's existing 1×1
  storage, into `x(i)` or into `s.f` in place. Statements such as `s = s + k * k` or
  `x(k) = x(k - 1) + 1` then allocate nothing. Element-wise builtins on real scalars
  (`abs`, `sqrt`, `max(a, b)`, `mod`, …; `scalar_fn` in `interp.rs`) are computed
  directly, unless a variable, user function or function file of that name shadows them,
  or the result is not real (`sqrt(-1)` goes to the builtin). Measure with
  `cargo run --release -p numera-core --example bench_interp`.
- **Octave's `+=`, `-=`, `*=`, `/=`, `^=`, `x++`, `x--`** parse to `StmtKind::OpAssign(target,
  value)`, where the value is already `x(i) + (e)`; the C code generator treats it as an
  assignment. The interpreter evaluates a subscript that could have side effects
  (`x(randi(3)) += 1`) once, into a hidden variable, so the element read is the one
  written. They are recognized only written as one operator (`+=`, no space) and
  `++`/`--` only right before the end of a statement, which no valid MATLAB code contains:
  `y = a ++b` and `[a --b]` keep MATLAB's meaning.
- **Errors** carry line, column, the source line (shown with a caret), the function stack and
  an identifier for `try/catch`. The interpreter parses with `Expr::At` column wrappers
  (`parse_with_positions`); plain `parse` stays wrapper-free for other users of the AST.
- **Function files:** a name that is not a variable or a defined function is looked up as
  `name.nm` or `name.m` in the current folder and then on the `addpath` search path, before
  builtins (as in MATLAB, a file shadows a builtin). Other functions in the file are local to
  it; a file without `function` is a script. Parsed files are cached by modification time,
  and the folders are listed again at the start of every top-level run, so new and edited
  files are found without a restart.
- **User folders** (`numera-core/src/locations.rs`, the one place every front end asks):
  `~/Numera` (or `$NUMERA_HOME`) holds `lib/` (function files, always on the path),
  `packages/` (installed packages), `blocks/` (user block libraries for the simulator) and
  `pathdef.txt` (folders kept with `savepath` or in Settings). `Interpreter::use_user_path()`
  sets the path the CLI, the kernel (app and browser mode) and the MCP server start with:
  saved folders, then `lib/`, then the packages that autoload, dependencies first.
- **Packages** (`packages.rs`): a folder of function files with an optional Octave-style
  `DESCRIPTION` (`Name`, `Version`, `Description`, `Depends`, `Autoload`). `pkg install`
  copies a folder or unpacks a `.zip` (entries outside the folder are skipped) into
  `packages/`; `pkg load`/`unload` change the session's path. No `+namespace` folders: names
  are global, which keeps lookup one hash probe and matches how Octave packages work.
- **Help for user functions** is the comment block right after the `function` line, or the
  comment block at the top of the file (Octave style; a `Copyright` header is skipped),
  shown in the built-in `sig — description` format by `help`, `doc` and the app's help
  window (kernel `functions` / `user_functions`; `path_settings` for Settings).

### 3.4 Units

Values can carry a physical unit, so `5 km / 20 min` is a speed and adding a length to a time
is an error. The design is small on purpose: a unit is a product of named units with integer
powers, checked by dimension, and the number is kept in the unit it was written in.

- **Value:** `Value::Quantity(Rc<units::Quantity>)` holds a real `Matrix` and a `Unit`. A
  `Unit` is a list of terms (symbol, integer power), for example `km¹ h⁻¹`; each symbol has a
  dimension (powers of the seven SI base units m, kg, s, A, K, mol, cd) and a scale to SI.
  What is shown is what is stored: `3 km/h` stays 3 km/h until converted. Only real double
  arrays carry units.
- **Making and converting:** `unit("km/h")` is 1 km/h, so `v = 90 * unit("km/h")`;
  `convert(v, "m/s")` (same dimension, else an error naming both), `convert(v, "SI")`
  (SI base units), `double(v)` (the number in its unit, a plain array) and `unitof(v)` (the unit
  as text). Unit text: symbols with SI prefixes (`mm`, `kN`, `µs` or `us`, `MΩ`), `*`, `·` or a
  space between factors, `/` for the next factor (or a parenthesised group), `^n` powers
  (`kg*m^2/s^2`, `1/s`). Symbols: the SI base and derived units (N, J, W, Pa, Hz, C, V, Ω or
  Ohm, F, H, Wb, T, S, rad, sr), g, L, min, h, d, bar, atm, eV, Wh, deg (or °), rpm, in, ft, mi,
  lb, lbf and psi. An exact symbol wins over a prefix (`min`, `cd`, `Pa`).
- **Arithmetic:** `+`, `-` and comparisons need the same dimension; the right operand is
  converted to the left one's unit, and a plain number only mixes with a dimensionless
  quantity. `*`, `/`, `.*`, `./` multiply units: powers of the same symbol add, and a term of
  the same dimension as one on the left is converted into it (so `km * m` is km², `km / m`
  is a plain number). A product without terms left is a plain number. `^`/`.^` by a scalar
  multiply the powers (they must stay integers, so `sqrt(m^2)` is m and `sqrt(m)` an error).
- **Functions:** indexing, assignment into a quantity, transpose, concatenation (into the
  first one's unit), unary minus, `size`/`numel`/`length`/`isempty`, and the same-unit
  functions `abs`, `sum`, `cumsum`, `diff`, `min`, `max`, `mean`, `median`, `sort`, `round`,
  `std`, `reshape`, `linspace`; `sqrt` halves powers. Any other function gets a dimensionless
  quantity as a plain number in SI (so `sin(30 * unit("deg"))` is 0.5) and refuses one with a
  dimension, with a hint to use `double` or `convert`. The hook is `units::overload`, called
  with the other overloads in `Interpreter::call_named`.
- **Display and typesetting:** `v = 25 m/s`; an array shows its unit after the name,
  `v (m/s) =`. `show`, `latex`, `typeset on` and `{{v}}` write `25\,\mathrm{m/s}`; a number
  format with a unit converts when the unit has the same dimension (`{{v:.1f km/h}}`) and `si`
  picks a prefix for a single unit (`{{R:si}}` → 4.7 kΩ).
- **Temperatures with an offset:** °C (`degC`, `℃`) and °F (`degF`, `℉`) are absolute
  temperatures: a term has an `offset` (the SI value of zero, 273.15 K for °C), and
  `Quantity::in_unit` converts with it (20 °C = 293.15 K = 68 °F; results are rounded to 12
  significant digits so offsets that are not exact in binary leave no noise). Such a unit stands
  alone: `J/°C` is an error that suggests `Δ°C` or K. Differences on those scales are units of
  their own, `Δ°C` and `Δ°F` (`delta` terms, scale only), and cannot become absolute
  temperatures, nor the reverse. `units::temperature` holds the rules: temperature − temperature
  is a difference in the left one's `Δ` unit; temperature ± difference (or K) is a temperature;
  two temperatures cannot be added; comparisons convert with offsets, K counting as absolute; a
  plain number may scale a temperature (that is how `20 * unit("°C")` is made) but no other
  unit may multiply it, and it has no powers. `diff` and `std` give a difference;
  `sum`, `cumsum` and `trapz` refuse. `Δ°C` merges with K in products, so
  `c * m * (T2 - T1)` with `c` in J/(kg·K) is in J.
- **Plots:** `plot`, `scatter`, `bar`, `stairs`, `area`, `stem`, `semilogx/y` and `loglog`
  take quantities (`units::overload` lets them through). `Figure` has `xunit`/`yunit`; the first
  quantity on an axis sets its unit and later ones of the same dimension are converted to it,
  in one call (`plot_cmds::on_axis`) and under `hold on` (`Figure::merge`); another dimension is
  an error (`check_hold_units` before merging). Plain numbers on a unit axis are taken as they
  are. `Figure::axis_label` draws "Time (s)" (or "(s)" without a label; a label already naming
  the unit as `(s)` or `[s]` is left alone). `xlim`/`ylim` (the functions and the options) take
  quantities in any unit of the axis.
- **Tables:** `Table::units` maps column names to units (like MATLAB's `VariableUnits`); the
  column itself stays `Column::Num`. `table("v", q)` and `T.v = q` store the unit, a plain
  assignment drops it, `T.v` reads a quantity back, row and column selections keep the units.
  The display and the typeset table show "v (km/h)"; `plot(T, "t", "v")` puts the units on the
  axes.
- **Combining tables** (`data::combine`): `[A; B]`/`vertcat` match columns by name and
  convert each column with a unit to the first table's unit (`Quantity::in_unit`); a column
  with a unit in one table and none in the other, or of another dimension, is an error naming
  the column. `[A, B]`/`horzcat` need equal row counts and distinct names, and keep both
  tables' units. `join`/`innerjoin` convert the second table's key columns to the first's
  unit before matching, and carry the units of its other columns (also when renamed `_right`).
- **CSV files:** `writetable` writes headings as `Table::heading` does, `v (km/h)`;
  `csv::parse` reads a unit from `v (km/h)` or `v [km/h]` (only when the bracket parses as a
  unit, so `price (EUR)` stays a name) or from a row of units under the header (every field
  empty or a unit that is not a number, the columns with a unit numeric below it).
  `readtable(..., "VariableUnits", [...])` sets them for any file type.
- **Other files** (numera-data): Excel writes an italic row of units under the bold header and
  reads one back (or `v (km/h)` in the header, as CSV); Parquet and Arrow put the unit text in
  each field's metadata under the key `unit` (`UNIT_KEY`), so lazy tables over Parquet see it
  too; MAT has no place for units in a plain struct, so `save` writes a struct `T_units`
  (one char field per column with a unit) beside a table `T` and `load` merges it back, and
  `writetable` writes a `VariableUnits` struct beside the columns. In MATLAB these are
  ordinary structs, which can fill `T.Properties.VariableUnits`.
- **groupsummary** (`data::summary_units`, also for lazy tables): keys keep their units;
  mean, median, min, max and sum keep the column's (a sum of °C has none); std and range are
  differences (°C → Δ°C); var is the square of that.
- **Reshaping** (`data::reshape`): `renamevars`, `addvars` (a quantity keeps its unit),
  `movevars` and `removevars` carry units and descriptions with their columns
  (`Table::rename_col`, `select_cols`); `stack` converts the stacked columns to the first
  one's unit (as `[A; B]`) and names the source in a text indicator column; `unstack` gives
  each new column the data column's unit (numbers in one cell are summed). Time bins in
  `groupsummary` move a key's unit to its new name (`hour_when`).
- **`T.Properties`** (`reshape::properties`/`set_properties`, reached through `T.Properties`
  in `get_column`/`with_column` when no column has that name): `VariableNames`,
  `VariableUnits` ("" for none), `VariableDescriptions` and `Description`, as string arrays;
  set whole or by element, with string arrays or cell arrays of text; also `RowNames`
  (`Table::row_names`: shown as a first column, kept by row selections, and `T("Oslo", :)`
  indexes by them in `index_table`), `DimensionNames` and `UserData`. `Table` keeps
  `descriptions`, `description`, `row_names`, `dim_names` and `user_data` beside `units`;
  `take_rows`/`select_cols` carry them; `[A; B]` joins the row names (all or none, unique);
  functions that build new tables (joins, summaries) do not. A lazy table's `L.Properties`
  comes from the plan: the file's units, through joins and group summaries. Setting
  `L.Properties.VariableUnits` (or `L.VariableUnits`) adds a `Units` step: the object
  cannot change, so `Object::replaced` gives the new plan and `handles::set_property` puts
  it in the handle. Other lazy properties cannot be set.
- **Time zones in tables:** a column holds clock times; `Table::zones` keeps the zone of a
  zoned datetime column, so `T.t` gives zoned datetimes back. `[A; B]` converts to the first
  table's zone; zoned and unzoned columns do not mix.
- **Properties in files:** Parquet and Arrow keep row names (a first text column named by
  the schema metadata `numera.row_names`), the description, `DimensionNames` and `UserData`
  (as JSON) in the schema metadata and column descriptions in the field metadata; a
  zoned datetime is a `Timestamp` with that zone (UTC instants, as Arrow defines it). MAT
  files (`save`, v5 and v7.3) get a `<name>_props` struct beside `<name>_units` (`writetable`:
  `Properties` beside `VariableUnits`), with `RowNames`, `Description`,
  `VariableDescriptions`, `DimensionNames`, `UserData` and `TimeZones`; zoned datetime
  columns, stored as datenums, come back as datetimes. CSV and Excel take MATLAB's
  `"WriteRowNames", true` and `"ReadRowNames", true` (a first column headed by the first
  dimension name).
- **`unstack` aggregation:** `"AggregationFunction"` takes a handle or a name and is called
  on each cell's values as `T.v` reads them (a quantity), so the result's unit is the
  function's; results must be scalars of one kind.
- **Timetables** (`data::rowtimes`): a timetable is a `Table` with `row_times` set, and
  its first column holds the row times. There is no separate type, so everything that works
  by column name works unchanged. A few places count variables instead of columns:
  - `width`, `size`, the display (`3×2 timetable`) and `class` ("timetable").
  - `TT(:, k)`, `TT{r, k}` and `T.Properties.VariableNames`; a row selection always keeps the row times.
  - `select_cols` keeps the flag only while column 0 stays first.
  - `TT(timerange(…), :)` (a `TimeRange` object) and `TT(times, :)` select rows by time.
  - `TT.Properties` adds RowTimes, StartTime, TimeStep and SampleRate; the first
    `DimensionNames` entry is the row times' name.
  - MAT files mark a timetable in the `_props` struct (`Timetable`), and `TimeKinds` brings
    datenum and seconds columns back as datetimes and durations.
  - `groupsummary` gives a table, as in MATLAB.
  - Parquet and Arrow files name the row times in the schema metadata (`numera.row_times`);
    reading gives a table, as MATLAB's `parquetread` does, unless `"OutputType"` is
    `"timetable"` or `"auto"`.
- **Functions over tables** (`data::apply`): `varfun` and `rowfun` call a function per
  variable, per row or per group, and stack the results with `combine::vcat` (so units and
  zones carry). `lag` needs regular row times. `outerjoin` sorts by the keys and names key
  columns after the input variables (`id_A`, `id_B`) unless `MergeKeys`. All three joins take
  `LeftKeys`/`RightKeys` (B's keys are renamed to A's before matching; outerjoin keeps B's
  name for its own key column) and `LeftVariables`/`RightVariables` (a filter on where each
  output column came from). Grouped `rowfun` may give a column per group: the group's keys
  are repeated on its rows.
  - `T{r, c}` gives the cells' values, for tables too.
- **Calendar durations** (`calendar.rs`): an `Object` with months, days and seconds, of one
  shape. Added to a datetime the months come first (a day past the month's end becomes its
  last day), then the days, then the time, all on the clock time, so `caldays` keeps the
  hour across a DST change. `retime`/`synchronize` with a calendar `TimeStep` compute each
  new time from the first (no drift at month ends); `lag` and `isregular(TT, unit)` find
  row times that are regular in months or calendar days. Objects now report their shape to
  `size`/`numel` (`Object::size`). `[a b]` and `cat` join them (durations join as their
  time), `c(k) = v` assigns. `between(t1, t2[, units])` counts whole months (or quarters,
  years) from t1 while they stay before t2, then whole days, then the time, on the clock
  times of t1's zone, so `t1 + between(t1, t2) == t2`; `caldiff(t)` is `between` of
  successive elements. A table column of them is text (`1y 2mo 3d 04:05:06.5`, seconds
  printed exactly enough to read back) with its name in `Table::caldurs`, so row operations
  need nothing new; `T.c` parses it back. Parquet/Arrow mark the text field
  (`numera.calendar_duration`), MAT files list them in the properties struct
  (`CalendarDurations`); CSV gives text, which `calendarDuration(text)` reads (a Numera
  extension, for `convertvars`). `split(c, units)` takes whole years, quarters and months
  from larger to smaller, then weeks and days, and the time as a duration; `time(c)` is the
  clock part. A new `Column` variant was avoided: it would touch every
  exhaustive match on `Column` (16 files, plots and notebook among them).
- **Categorical arrays** (`data/categorical.rs`): an `Object` with codes (0 = undefined) and a
  shared category list, optionally ordinal. `==` with text or categoricals, `<`/`>` only for
  ordinal ones (text outside the categories is an error there); `string`, `double`,
  `unique`, `ismember`, `isequal` and `summary` take them; `c(k) = "name"` must name a
  category. In a table the column is text with `Table::categories` beside it (as units and
  zones), kept by column selection, renames, joins and `[A; B]` (categories joined, unless
  ordinal and different); `groupsummary` (and grouped `varfun`/`rowfun`) list groups in
  category order and keep the key column categorical. `[a b]`, `cat`, `horzcat` and
  `vertcat` follow MATLAB: the categories of all the arrays, the first's first, text adding
  its own; ordinal arrays need the same categories in the same order (text must be one of
  them), and ordinal and non-ordinal arrays do not mix. In `[A; B]` a text column joined to
  a categorical one gives its values as categories. Files: Parquet/Arrow write a
  `Dictionary(Int32, Utf8)` column of all the categories, `dict_is_ordered` for ordinal,
  and the full list in the field metadata (`numera.categories`), because the Parquet
  reader rebuilds a dictionary in order of appearance and drops unused values; a foreign
  dictionary column (pandas, Polars) reads as categorical with the categories that occur.
  MAT: `writetable`/`save` of a table list each column's categories and the ordinal ones in
  the properties struct (`Categories`, `Ordinal`), and a saved categorical variable is its
  text plus a `<name>_categorical` struct, which `load` joins (as `_units`). Excel keeps the
  text on the first sheet (readable in any spreadsheet), a list check on each categorical
  column offering its categories, and a hidden sheet `NumeraTypes` with one row per column
  (name, `categorical`/`ordinal`/`calendarDuration`, the categories), which `readtable`
  applies; numeric-looking categories are turned back into text. CSV keeps the text;
  `convertvars(T, vars, type)` turns columns into any type again. `sort` and `sortrows` (so
  also a lazy table's sort) go by category order, undefined last. Lazy tables keep the
  categories through gather, where (row-group pruning on text is used only for `==`),
  grouping (the key stays categorical, in category order), joins and writing.
- **Tables over time** (`data::timetable`): `retime` and `synchronize` use a timetable's row
  times, or the first datetime/duration column of a table (or `"TimeVariable"`). They follow MATLAB's documentation (R2026b) where it is explicit:
  - The named methods skip missing values.
  - `EndValues` is `"extrap"` by default, so `linear`, `spline`, `pchip` and `makima`
    (`numeric::interp1d::interp_column`) extrapolate.
  - Interpolation needs unique row times. `previous` takes the last of duplicates and
    `next` the first.
  - Bins are `[tₖ, tₖ₊₁)`, and the last bin, as wide as a step, holds both edges.
    `IncludedEdge` `"right"` reverses this.
  - A step starts at the beginning of the unit that holds the first time. It ends with
    the step that holds the last time for an aggregation, or with the first step at or
    after it for any other method.
  - `synchronize` takes N tables and the bases `union`, `intersection`, `commonrange`,
    `first` and `last`. A clashing column name gets its input's variable name as a
    suffix (`input_names`).

  The documentation leaves some cases open, and these are Numera's choices:
  - A tie in `nearest` takes the later time, as `interp1` does.
  - An explicit last bin is as wide as the last gap.
  - Unsorted row times are sorted first.

  Zoned row times are compared as UTC instants. Day and longer steps follow the zone's
  clock; hour and shorter steps follow fixed lengths. `synchronize` uses the first table's
  zone. Units follow `summary_unit`; `count` and `prod` have none, and a function handle
  gives its result's unit (`reshape::aggregate`).
- **Later:** complex and integer quantities, units in generated C and in block diagrams.

---

## 4. Notebooks and papers

**Format (`.nmd`)**: Markdown with fenced ```` ```numera ```` cells. Outputs are written back into
the file below each cell inside marked blocks, so the file stays human-readable and
diffable — unlike Jupyter's JSON.

````markdown
# Step response of a mass-spring-damper

The transfer function is $G(s) = \frac{1}{ms^2 + cs + k}$.

```numera
m = 1; c = 0.4; k = 2;
t = linspace(0, 20, 400);
plot(t, exp(-0.2*t).*cos(1.4*t))
```
````

- **Execution:** cells run top-to-bottom in one kernel; the GUI can re-run a single cell.
- **Export:** HTML, Markdown, ODT and PDF via [Typst](https://typst.app) (a Rust typesetting
  engine — no LaTeX install needed), and LaTeX for journals and Overleaf (§4.2).
- **Math rendering:** KaTeX in the GUI; Typst math for PDF.
- **Citations:** BibTeX/CSL through Typst's bibliography support.

MVP: `numera notebook run paper.nmd` executes cells and writes `paper.out.md` with results
and SVG plots embedded.

### 4.1 Typeset formatting in the language (first part done)

Math written in code should look like the math in the text around it, through
LaTeX-style markup in strings and typeset output of results.

**Done** (`numera-core/src/tex.rs`): a small TeX-math typesetter that draws straight to SVG.
It parses a LaTeX math subset (Greek, operators and relations, `^`/`_`, `\frac`, `\sqrt[n]`,
`\left…\right`, `\text`, `\mathrm`/`\mathbf`/`\mathbb`/`\mathcal`, accents, `\sum`/`\int`/`\lim`
with limits, `matrix`/`pmatrix`/`bmatrix`/`vmatrix`/`cases`/`aligned`) and lays it out with TeX's
atom classes and spacing, using estimated glyph widths; bars, radicals, delimiters and
accents are drawn as shapes. Unknown commands are shown as written, never an error.

- `$…$` in plot titles, axis labels and legends is typeset (legends split on commas outside math).
- **TeX in plot text** (MATLAB's default `"Interpreter", "tex"`): outside `$…$`, `^`/`_` with one
  character or a `{…}` group, Greek letters and symbols (`\circ`, `\pm`, `\infty`, the LaTeX
  tables plus MATLAB's own), `\bf`/`\it`/`\rm`, `\fontsize{…}`, `\color{…}`/`\color[rgb]{…}`
  and the escapes `\_ \^ \{ \} \\`. A command name is matched by its longest known prefix, as
  MATLAB does (`^\circC` is °C). Text without TeX becomes one `<text>` as before; TeX text becomes
  `<tspan>`s in it (the browser and resvg measure the glyphs); TeX mixed with `$…$` is laid out
  with the math into one group. `"Interpreter", "none"` or `"latex"` is stored as an invisible
  mark at the start of the text (`tex::with_interpreter`, read by `svg_label`), so no text field
  needed a new flag; `tex::plain_text` gives the text as shown for hover readouts and the app's
  figure list, `tex::visible_len` its width for margins and legends.
- `show(f)`, `show(A)` and `show('A', A)` emit a typeset formula as an output figure (an SVG in
  `currentColor`, so it suits light and dark themes and is saved with the notebook like a plot).
- `latex(x)` / `latex(p, 's')` give LaTeX for numbers (`1.5 \times 10^{-6}`), matrices and polynomials.
- Backslashes stay as written inside `$…$` in double-quoted strings and `sprintf` formats, so
  `"$\theta$"` is not read as the escape `\t`. Single-quoted strings never use escapes.
- **Typeset values** (`notebook::values::value_latex_fmt`, one function for all of the
  below): numbers, complex, integer, logical and sparse arrays, text and string arrays,
  dates, structs (a brace of `field = value` lines), cell arrays (a braced grid), tables
  (a grid under bold names), transfer functions (SISO and matrices, with delays), zero-pole-gain
  models in factors (complex pairs as quadratics), state-space models as their equations
  (`\dot{x} = A x + B u`, `x_{k+1}` when discrete) and PID controllers in parallel or standard
  form. `show(x)`, `latex(x)` and `{{x}}` all use it; what cannot be typeset inside a struct or
  cell shows its one-line summary.
- **Number formats:** `.3f`, `.4g`, `.2e`, `%g` (C style), `eng`, `si` (an SI prefix) and `d`,
  with an optional unit after a space (`.1f m/s`, `si Ω`), in `{{x:fmt}}`, `show(x, fmt)`,
  `show('x', x, fmt)` and `latex(x, fmt)`; the format applies to every number in the value.
- **`%tex` in `sprintf`/`fprintf`:** puts a whole argument in as LaTeX, wrapped in `$…$` unless
  the format is already inside math there (`%.3tex` for three decimals).
- **Quantities** (§3.4) typeset with their unit (`25\,\mathrm{m/s}`); a format's unit converts
  them (`{{v:.1f km/h}}`, or a unit alone: `{{v:km/h}}`) and `si` puts the prefix on a single unit.
- **Typeset results:** `typeset on` shows every result (`A = …` without a semicolon) as a
  formula figure instead of text; values that cannot be typeset stay text. `typeset off` ends it.

**Still planned:**

- Better metrics: measure glyphs with a bundled math font so spacing is exact everywhere.
- **Output cells:** store `show()` output in `.nmd` as `$$…$$` Markdown math next to (or instead
  of) the SVG, so the file stays readable and PDF/ODT export can typeset it natively.

### 4.2 Document export: PDF and ODF (first part done)

`crates/numera-doc` turns a notebook into one document model (headings, paragraphs, inline
runs, LaTeX math, code, outputs, errors, figures, lists, quotes, tables), read either from
executed `.nmd` Markdown (`Document::from_markdown`, which recognises the `numera:output`
markers) or from the app's cells (`Document::from_cells`). `show()` figures carry their LaTeX
source, so every exporter typesets them as real formulas instead of pictures.

- **PDF** (`numera_doc::pdf`): the model becomes Typst markup (math through
  `tex::latex_to_typst`, code highlighted, outputs with a side bar, SVG figures as virtual
  files, their text turned into outlines in the same fonts as the PNG export so a figure
  looks the same everywhere) and compiles in-process with Typst 0.15 and fonts bundled in the binary (New
  Computer Modern): no TeX or Typst install, nothing downloaded.
- **ODF `.odt`** (`numera_doc::odt`): written directly as a zip of XML with named styles
  (Heading 1–6, Text body, Numera Code/Output/Error/Figure/Formula) so it is easy to restyle.
  Figures are embedded SVG (text as outlines, as in the PDF). Each formula is an embedded formula object holding MathML
  (`tex::latex_to_mathml`, with the LaTeX kept as an annotation) that LibreOffice can edit,
  plus an SVG picture of it for other programs. LibreOffice sizes the formula frames itself;
  inline formulas sit on the text baseline.
- **LaTeX** (`numera_doc::latex`): a `.tex` file plus figure files (SVG plots become
  one-page PDFs through `image::figure_pdf`; PNG and JPEG are kept), or the same in a `.zip`
  for Overleaf. Only standard packages (amsmath, graphicx, float, fancyvrb, enumitem, ulem,
  newunicodechar, hyperref, geometry), and `iftex` picks inputenc/T1 for pdflatex or fontspec
  for lualatex. Non-ASCII characters in the text and outputs (Ω, °, ─, Greek letters) are
  declared with `\newunicodechar`, only those the document uses. Figures, tables and equations
  keep Numera's numbers: `\setcounter` before each `\caption`, `\tag{n}` on equations, and
  references are `\hyperref[label]{Figure 2}` with the same text as elsewhere. Citations
  (`latex::Citations`, chosen in the Export dialog, `--citations` on the CLI, or
  `ExportOptions::citations`): BibTeX, the default, writes natbib `\citep`/`\citet` (one
  command per key with a locator, `\citep[ch.~5]{key}`) and the notebook's `.bib` source as
  `{stem}.bib`; numbered styles use `unsrtnat` (order of first citation, matching Numera's
  numbers), author-year styles `plainnat`, under the document's reference heading
  (`\refname`/`\bibname`). biblatex writes `\parencite`/`\textcite`, `\addbibresource` and
  `\printbibliography[title=…]` with `numeric-comp,sorting=none` or `authoryear` for Biber.
  Text (`--no-bibtex` too) writes the style's text linked to a reference list typeset in
  the file, so one engine run is enough. Templates: article (unnumbered `\section*`), report (title page,
  contents, `\chapter`), two-column (`twocolumn` with the title block across both).
  `latex.rs`'s tests compile the output with pdflatex and lualatex when one is installed
  (running bibtex between runs when it is there too).
- **Where:** `numera notebook export paper.nmd -o paper.pdf` (or `.odt`, `.html`, `.tex`, `.zip`;
  `--no-code` to leave the code out); the kernel's `export_document` command (format from
  the extension: pdf, odt, html or zip); the app's **Export…** button. Notebooks now run in their own folder from the CLI,
  as in the app, so relative paths to data and models work.
- **Values in text cells** (`numera_core::notebook::values`): `{{name}}` (or `{{ans}}`,
  `{{s.field}}`) in Markdown is replaced by the value's LaTeX — symbolic through
  `symbolic::latex`, numbers and matrices through `tex::latex_matrix` (four decimals, a
  `bmatrix`), complex numbers, SISO transfer functions as a fraction, text as `\text{}`. In
  running text it becomes `$…$`; inside `$…$`/`$$…$$` the LaTeX goes in as it is, so
  `$$f'(x) = {{df}}$$` is a display equation. Code spans, fenced blocks and `\{{` are left
  alone; only names are allowed, never expressions, so rendering has no side effects. The
  kernel's `render_markdown` with `values: true` uses the live workspace, marks names that
  cannot be shown (`<span class="md-missing">` plus a list of problems) and returns the text
  with the values in it. A text cell shows the values as of its place in the notebook: it reads
  the workspace only *in place* — when Run all reaches it, or right after the code cell above it
  ran (one run updates the text cells up to the next code cell). The values it got are returned
  as `values` and sent back as `pinned` on every other render (editing, opening, runs elsewhere,
  console), so a later reassignment never changes an earlier formula; only names without a
  pinned value are read from the workspace as it is. The app exports that baked text.
  `notebook::run` (CLI `run` and `export`) substitutes each text part after the cells above it
  ran, so the app and the CLI agree. `export_document`/`export_html` substitute any `{{…}}` left with the current
  workspace; unknown names stay as written.

- **Front matter, templates and bibliographies** (`numera_doc::front`, `numera_doc::bib`):
  `key: value` lines between `---` at the top of the notebook (the first text cell in the
  app) give a title block (title, subtitle, authors, date, abstract) and choose the template and
  bibliography; the app shows them as that title block. Templates: **article** (title block
  above the text, the default), **report** (title page, contents, numbered sections, each top
  section on a new page) and **two-column** (title block across the page). The template comes
  from the Export dialog, `--template` on the CLI or the front matter, in that order. A BibTeX
  file (`bibliography: refs.bib`, next to the notebook) is read by a small BibTeX reader;
  citations use Pandoc's syntax (`[@key]`, `[@key, p. 3]`, `[@a; @b]`, `@key` in the sentence;
  only known keys count, so e-mail addresses stay). The PDF hands the file to Typst
  (`#cite`, `#bibliography`, IEEE by default, any Typst style through `citation-style`); ODT and
  HTML follow the style: numbered styles number the cited entries in order of first citation
  and format them IEEE-like (`bib::format_entry`); author-year styles (`bib::is_author_year`:
  `apa`, `chicago-author-date`, `harvard-…`, …) cite as "(Kalman, 1960, p. 4)" or "Kalman (1960)",
  with 1960a/1960b for one author's entries of a year (decided over all cited keys first), and
  list the entries alphabetically, APA-like (`bib::format_entry_author_year`).
- **Figure and equation numbers** (`numera_doc::xref`): a label after an image
  (`![caption](f.png){#fig:id}`) or display math (`$$…$$ {#eq:id}`), or Quarto-style options at
  the top of a code cell (`%| label: fig:id`, `%| caption: …`, for its first figure; `eq:` on a
  `show()` formula numbers it as an equation). `Refs::scan` numbers figures and equations
  separately in document order from the sources, so the app (kernel `cross_refs`, then
  `render_markdown` with `refs`), the HTML export and the document model agree. In text,
  `@fig:id` reads "Figure 1", `@eq:id` "Equation (1)", `[-@eq:id]` "(1)"; an unknown label shows as
  `@fig:id??` in red. The model has `Figure::caption` and `Block::Equation`, and `Inline::Ref`
  for references: PDF writes `#figure(…, caption:)` and labelled equations with our own numbers
  and `#link(label(…))`; ODT a caption paragraph (style *Figure*), an equation line with a right
  tab and the number, bookmarks and links; HTML `<figure>`/`<figcaption>` and anchors. `%|` lines
  are left out of exported code.

- **Table captions:** a paragraph `Table: caption {#tbl:id}` right before a Markdown table (or,
  when no table follows, right after one; a blank line between) is its caption; the label is
  optional. A code cell with `%| label: tbl:…` gets its caption above its text output.
  `xref::table_captions` pairs captions with tables in the Markdown events (`Refs::scan` numbers
  them in `Refs::tables`, per part, apart from figures and equations), and the document builder
  pairs the same blocks (`caption_tables`), so every place agrees. The model has
  `Block::Captioned { caption, body }` (a table or an output) with `Caption::table`: PDF writes
  `#figure(…, kind: table, caption: figure.caption(position: top, …))` with our number and
  label, ODT a caption paragraph in the *Table* style above the table, HTML and the app a
  `<div class="table-figure">` with the caption first. `@tbl:id` reads "Table 1". The app sends
  each text cell's table numbers (`tables` in `render_markdown`, from `cross_refs`).

Still planned: PNG fallbacks for figures in `.odt`, the HTML export moving onto the same model,
and an `export_notebook` MCP tool.

---

## 5. Symbolic math (`numera-sym`)

Own CAS in Rust (open-source-compatible; avoid non-OSS engines):

- Expression DAG with hash-consing; canonical forms for sums/products.
- `syms x y`, `diff`, `int` (rule-based + Risch for exp/log/trig towers), `limit`, `series`, `simplify`,
  `expand`, `factor` (polynomials over ℚ), `solve` (polynomial + linear systems),
  `laplace`/`ilaplace`, `ztrans`, `subs`, `matlabFunction`-style lambdify to numeric.
- `latex(expr)` so notebook output renders as typeset math.
- Symbolic matrices for control derivations (e.g. `det(s*eye(n) - A)`).

Phase 1 is polynomials, rational functions and differentiation — enough for control design.

### 5.1 Done (phase 4, part 1)

- **Engine (`crates/numera-sym`, pure Rust, no dependencies).** Hash-consed expression DAG
  (per-thread intern table of weak references, so equal expressions are one allocation and
  compare in O(1)); exact rationals (`i128`) with a float fallback only on overflow or float
  input; constants π, e, i; `+ * ^` and sin, cos, tan, asin, acos, atan, sinh, cosh, tanh,
  log, abs, sign (`exp u = e^u`, `sqrt u = u^(1/2)`). Canonical ordering and automatic
  simplification: flattening, numeric folding, like terms, equal bases, `(x^a)^n`, exact
  roots (`sqrt(8) = 2·sqrt(2)`, `sqrt(-4) = 2i`), trig values at multiples of π/12 and their
  inverses, `log(e^u)`, odd/even symmetry.
- **Algebra.** `expand` (incl. sin/cos of sums), rational normal form (`cancel`) through a
  recursive multivariate polynomial GCD over ℚ (primitive PRS), `simplify` (picks the least
  complex of the normal form, factored form and Pythagorean rewrites), `collect`, `coeffs`,
  `subs`. `factor`: univariate over ℚ completely (Yun square-free decomposition, rational
  roots, then products of numeric root subsets checked by exact division); multivariate:
  content and repeated factors.
- **Calculus.** `diff` (all functions, `n`-th and mixed), `taylor`, `int`: polynomials,
  rational functions by partial fractions (linear and irreducible quadratic factors, any
  multiplicity), elementary functions of linear arguments, integration by parts for
  polynomial × exp/sin/cos/sinh/cosh/log, and substitution `∫ g(u)·u′`; definite integrals.
- **Solving.** One equation: linear and quadratic (symbolic coefficients), polynomials over ℚ
  factored first, then radicals up to degree 4 (Cardano, trigonometric form for three real
  roots, biquadratic and Ferrari when the resolvent has a rational root), numeric roots
  (Aberth) otherwise; equations solved by isolating the unknown (`exp(x) = 2`,
  `sin(x) = 1/2`). Linear systems by exact Gauss–Jordan.
- **Matrices.** `jacobian`, `hessian`, `det`, `inv`, `A\b`, `*`, `^`, indexing and indexed
  assignment, e.g. `det(s*eye(n) - A)`.
- **Language.** `syms x y` (command syntax), `sym("x")`, `sym("x^2 + 1")`, `sym(0.1) = 1/10`,
  `sym("a", [2 2])`, `str2sym`; operators and elementary functions build expressions; `==`
  makes equations (`isAlways`); `double`, `vpa`, `matlabFunction` (vectorised anonymous
  function, `'Vars'` order), `sym2poly`/`poly2sym`, `numden`, `symvar`; readable console
  display, `latex(f)` and `show(f)`; `tf(f)` turns a rational expression in one variable into
  a transfer function and `sym(G)` does the reverse. See `examples/symbolic.nmd`.

### 5.2 Done (phase 4, part 2)

- **New nodes.** Inequalities (`x > 0`, for `assume`/`isAlways`); undefined functions and
  their derivatives at a point (`y(t)`, `y'(t)`, `y'(0)` as `Ufun(name, arg, order)`, with the
  chain rule in `diff`); `heaviside`, `dirac` (derivatives print as `dirac(k, t)`) and
  `kroneckerDelta`.
- **Limits (`limit.rs`).** `x → a` becomes `t → 0+` (`x = a ± t`, `x = ±1/t` at infinity);
  the expression is expanded into a truncated Puiseux series `exp(Φ(t))·Σ c_k t^(e_k)` with
  rational exponents, an exponential scale `Φ` for `e^(1/t)` and `log t` kept as a symbol in
  the coefficients (`t·log t → 0`). The truncation is relative and retried longer when the
  leading terms cancel. Oscillation is tracked with a magnitude (`sin(x)/x → 0` at ∞,
  `sin(1/x)` at 0 → `NaN`, `e^-2t(e^t cos t − e^2t) → −1`). One-sided limits, `±Inf`,
  two-sided limits with differing sides are `NaN`; L'Hôpital is the fallback for quotients
  the series code cannot expand. The same series give `taylor` at removable singularities
  (`sin(x)/x`).
- **Transforms (`transform.rs`).** `laplace`: linearity, table for `t^k` (also half-integer
  powers via Γ), exp/sin/cos/sinh/cosh, frequency shift, `t^k` by `(-d/ds)^k`, products of
  trig functions by product-to-sum, `heaviside(t − τ)`/`dirac(t − τ)` by the shift theorem,
  and `y^(k)(t) → s^k·Y(s) − Σ s^(k−1−j) y^(j)(0)`. `ilaplace`: terms grouped by `e^(−τs)`
  (→ steps), polynomial part → δ, the rest by residues at exact poles (rational, radical or
  complex; conjugate pairs folded into `e^(at)·cos/sin(bt)`). `ztrans`/`iztrans` the same
  way (`a^n` scaling, `n^k` by `(−z d/dz)^k`, `kroneckerDelta` shifts; inverse by residues of
  `F(z)·z^(n−1)` and a Laurent part at 0 for deltas). `partfrac` over ℚ. `ilaplace`/`iztrans`
  accept transfer functions, so `ilaplace(G)` is the impulse response and
  `ilaplace(sym(G)/s)` the step response.
- **ODEs (`ode.rs`).** `dsolve` for linear equations with constant coefficients of any order
  (characteristic roots with multiplicity, complex pairs as damped sin/cos; particular
  solution by Laplace with zero initial state, else variation of parameters; homogeneous
  terms dropped from it), first-order linear by integrating factor, separable first-order
  equations solved for `y` (with equilibrium solutions), and linear constant-coefficient
  systems by Laplace transform. Initial conditions `y(t0) == v`, `Dy(t0) == v` fix
  `C1, C2, …` (wrong branches of nonlinear equations are dropped).
- **Assumptions (`assume.rs`).** Per-thread table of properties (real, integer, sign range);
  `range(e)` derives the sign of expressions from it. `simplify` uses it for
  `sqrt(x^2) → abs(x)` (real) `→ x` (positive), `abs`/`sign`/`heaviside` of known sign,
  `(a·b)^r → a^r·b^r` and `log(a·b) → log a + log b`, `log(a^r) → r·log a` for positive
  factors; `solve` drops solutions that violate them; `isAlways` decides inequalities.
  Constructors stay pure (assumptions never change how an expression is built).
- **Language.** `syms y(t)` and `f(x) = x^2 + 1` define symbolic functions (callable:
  `y(0)`, `f(3)`; `diff`, arithmetic and `simplify` keep them functions); `x > 0` etc. build
  conditions; `syms x positive|real|integer|negative|nonnegative` (and `syms x` clears);
  `assume`, `assumeAlso`, `assumptions`; `limit`, `laplace`, `ilaplace`, `ztrans`,
  `iztrans`, `partfrac`, `dsolve` (`[x, y] = dsolve(...)` for systems), `heaviside`,
  `dirac`, `kroneckerDelta` (numeric and symbolic).

### 5.3 Done (phase 4, parts 3 to 14)

- **ODEs.** Cauchy–Euler equations of any order (indicial polynomial, `t^r log(t)^j`,
  `t^a cos/sin(b log t)`); second-order linear equations with variable coefficients by
  reduction of order from a guessed first solution (powers, exponentials, `e^(kt²)`,
  `sin t/t`, or a polynomial of degree ≤ 8 found by undetermined coefficients: Hermite,
  Legendre, Laguerre); equations missing `y` and its first `m − 1` derivatives through
  `v = y^(m)` (linear or not, e.g. `y'' = y'^2`); first-order homogeneous `y' = F(y/t)`,
  Bernoulli, exact equations (with an integrating factor in `t` or `y`), implicit solutions
  `F(t, y(t)) == C1`. `dsolve` of a system with one output returns a struct.
- **Integration.** Heuristics after the table: sifting with `dirac`, `heaviside` cut-offs,
  trigonometric products and powers, `erf` for Gaussians, improper definite integrals through
  limits with a check for interior singularities.
- **Numbers.** `vpa(f, d)` in arbitrary precision (`bigfloat.rs`, base-10⁹ limbs; `digits`).
- **Rewriting.** `simplify(f, 'Steps', n, 'IgnoreAnalyticConstraints', true)` (beam
  search over rewrites), `rewrite(f, target)` (exp, sincos, tan, log, …), `combine`.
- **Limits of nested exponentials.** At ±∞ an expression with an exponential inside an
  exponent is rescaled `x = log u` (up to three levels) so every tower drops one level before
  the series expansion; series coefficients may contain `1/log t`, so Gruntz's
  `e^x(e^(1/x − e^(−x)) − e^(1/x)) → −1` works, as do `e^(x + e^(−x)) − e^x → 1` and
  `e^(e^x)/x^100 → ∞`.
- **Multivariate factorization (`hensel.rs`).** After content and square-free parts
  (square-freeness first checked on a univariate image, which skips the costly multivariate
  gcd), Wang-style Hensel lifting over ℚ: choose a main variable and an evaluation point
  that keeps its degree and a square-free image, factor the image, and lift a split of the
  image factors into two groups in all other variables at once (one total degree per step,
  Bézout coefficients of the two image factors). The leading coefficient `L` in the main
  variable is imposed on both factors (`L·q` is lifted), so the primitive parts are the
  true factors; splits that are not true factorizations fail the exact final check
  (`x³ + y³ + z³ − 3xyz = (x + y + z)(x² + y² + z² − xy − yz − zx)`, three factors of three
  variables in ~20 ms). Kronecker substitution remains the fallback when lifting cannot
  decide. Factors read with integer coefficients and a positive leading term.
- **Univariate robustness.** gcds through a primitive remainder sequence, with a modular
  coprimality test first (a gcd of 1 modulo a prime proves a gcd of 1 over ℚ); rational
  roots by exact trial division. Both used to overflow `i128` into floats for leading
  coefficients around 10⁵ and degree 8.
- **Gröbner bases (`gbasis.rs`).** Buchberger with the coprime and chain criteria and the
  normal selection strategy, fraction-free reduction with primitive integer polynomials,
  reduced bases; orders `'degreeInverseLexicographic'` (grevlex, the default) and
  `'lexicographic'`. A lex basis of a zero-dimensional ideal is computed by FGLM from the
  grevlex basis (direct lex overflows on Katsura-3). `gbasis(P, vars, 'MonomialOrder', …)`.
- **Nonlinear systems.** `solve([eqs], [vars])`: linear systems directly; polynomial
  systems with exact coefficients through their lexicographic Gröbner basis (triangular,
  so solved from the last unknown up; basis `1` means no solution, a basis that is not
  zero-dimensional means infinitely many and is reported as such); otherwise, or when the
  basis grows too large, substitution of an isolated unknown and elimination by resultants
  (Sylvester determinants). Every solution is checked. One output gives a struct (`S.x`),
  several outputs one column per unknown. Katsura-3 (4 unknowns, 8 solutions) takes ~0.1 s.
- **Boundary-value ODEs.** Conditions at two or more points (`y(0) == a, y(1) == b`, also on
  derivatives) fix the constants through the same linear system as initial conditions; at
  an eigenvalue of the problem the error says whether there is no solution or a family
  (`C2·sin(t)` for `y'' + y = 0`, `y(0) = y(π) = 0`).
- **Readable reduction of order.** Second solutions with logarithms are written as
  `Σ p_k·(log u_k ± …) + r` with integer polynomials (Legendre `n = 2`:
  `(3t² − 1)(log(t − 1) − log(t + 1)) + 6t`).
- **Functions of several variables.** `syms f(x, y)` makes an unknown function
  (`Pfun(name, args, orders)`): `diff` applies the chain rule over each argument and partial
  derivatives print as MATLAB does (`diff(f(x, y), x, y)`), in LaTeX as `∂²/∂x∂y`. Vector
  calculus: `gradient`, `divergence`, `curl`, `laplacian` (variables default to the
  function's own).

- **Exact numbers of any size (`bigint.rs`, part 6).** `Num` keeps an `i128` fraction as
  its fast path; a result that does not fit becomes a `BigRat` (`Num::Big(Rc<BigRat>)`, two
  `BigInt`s of 64-bit limbs: schoolbook and Karatsuba products, Knuth's division, Euclid's
  gcd, integer roots, decimal text) instead of a float, so Gröbner bases, Hensel lifts and
  `expand` stay exact. Every value has one form (`Big` only beyond `i128`), so hashing and
  equality stay structural; past 65 536 bits a number becomes a float. `Num` is no longer
  `Copy`. `sym('…')`/`str2sym` keep long integer literals exact. A cubic system in three
  unknowns whose lex basis has 120-digit coefficients (it used to stop with "grows too
  large") solves in ~0.1 s.
- **Numeric solutions through large bases.** A lex basis in shape position
  (`c·xᵢ + pᵢ(xₙ)`, `pₙ(xₙ)`) is solved per irreducible factor of `pₙ`: exactly up to degree
  4 (the `pᵢ` reduced modulo the factor), otherwise with the roots refined by Newton steps in
  arbitrary precision and the `pᵢ` evaluated there (in doubles their long coefficients
  cancel every digit). Other numeric solutions are polished by Newton steps on the original
  equations and checked relative to the size of the terms. `UPoly::roots` starts from
  Fujiwara's bound.
- **Parametric solutions (`conditions.rs`).** `solve(eqs, vars, 'ReturnConditions', true)`
  returns MATLAB's `[x, y, params, conds]` or a struct with `parameters` and `conditions`.
  Inverting `sin`, `cos`, `tan` and exponentials with a `Periods` context gives every
  solution with an integer parameter (`sin(x) == 0` → `pi*k`, `in(k, 'integer')`;
  `exp(x) == 2` → `log(2) + 2*pi*k*1i` unless `x` is real). A system with infinitely many
  solutions is solved for the first unknowns with the last ones as parameters `z`, `z1`, …
  (an unknown left without a value is free too); a parameter in a denominator gives the
  condition `d ~= 0`; other solutions have `symtrue`. `'PrincipalValue', true` keeps one
  solution.
- **Inverse Laplace transforms of non-rational functions.** After the rational part, in
  turn: shifts `F(s + a) ↔ e^(−at) f(t)` that turn `(s + a)^ν` into powers of `s`; a table for
  `e^(−a√s)`, `e^(−a√s)/s`, `e^(−a√s)/√s`; `F(s)/s ↔ ∫₀ᵗ f` (`1/(s√(s + 1)) → erf(√t)`);
  `L{t f(t)} = −F'(s)` (`atan(1/s)`, `log((s + a)/(s + b))`, `√(s + 1) − √s`), with nesting
  limited. Integration gained the substitution `x = u²` for half-integer powers
  (`∫ e^(−x)/√x dx = √π erf(√x)`).

- **Special functions (`special.rs`, part 7).** `besselj`/`bessely`/`besseli`/`besselk`
  are `Pfun`s of an order and an argument, built by `special::bessel` with MATLAB's rules
  (negative integer orders, the value at 0, the elementary forms of order ±1/2) and
  differentiated by the recurrences; numeric values come from `numera-core`'s real-order
  algorithms through a hook (`set_bessel_numeric`), since `numera-sym` cannot depend on
  `numera-core`. `sinint`/`cosint` are `Func`s with their own series and continued
  fraction. `int` knows `sin(ax)/x` and `cos(ax)/x`, `limit` knows Si and Ci at infinity,
  and the transforms cover `J₀`, `I₀` (with shifts `1/√(as² + bs + c)`), `Jₙ`, Si and Ci:
  `ilaplace(1/sqrt(s^2 + 1)) = besselj(0, t)`, `ilaplace(atan(1/s)/s) = sinint(t)`.
- **Berlekamp–Zassenhaus (`zassenhaus.rs`, part 7).** Univariate `factor` reduces modulo
  the best of five small primes (Cantor–Zassenhaus over `F_p`), lifts the factors past the
  Mignotte bound by quadratic Hensel steps along a binary tree (`ℤ/p^(2^j)` with exact
  numbers), and recombines subsets smallest first with a constant-term test and exact
  division. Coefficients of any size factor exactly; the numeric root-subset search is the
  fallback only (a budget on subsets).
- **Domain conditions (part 7).** With `'ReturnConditions'`, each inverse function on the
  way to the unknown adds its range as a condition on the other side: `sqrt` →
  `0 <= real(w)`, `log` → `-pi < imag(w) & imag(w) <= pi`, `asin`/`acos`/`atan` bound
  `real(w)`. Conditions that hold are dropped; one that fails leaves no solution (also in
  plain `solve`: `sqrt(x) == -1` is empty).
- **Separable PDEs (`pde.rs`, part 7).** `pdsolve(eq)` separates linear equations for
  `u(x, t)` with constant coefficients, second order in `x` and without mixed derivatives
  (heat, wave, Laplace, telegraph): `X(x)·T(t)` with the constant `lambda` chosen so `X`
  oscillates. With zero values or zero `x`-derivatives at both ends,
  `[u, params, conds] = pdsolve(eq, bc1, bc2)` gives the `n`-th mode and `in(n, 'integer')`.

- **Review fixes and numeric guards (`check.rs`, part 8).** The review of 0.5.0 found
  silent wrong answers in `limit`, definite `int` and `solve`; each result is now checked
  numerically before it is returned. `check::antiderivative` differentiates back at sample
  points, `check::root` substitutes a root into its equation, `check::definite` compares
  with adaptive Gauss–Kronrod quadrature (infinite ends mapped to a finite interval) and
  `check::limit` evaluates the function ever closer to the point. Each answers `Some(true)`,
  `Some(false)` or `None` (undecided), and only `Some(false)` rejects a result; tests run
  them over lists of expressions (`tests/symbolic_cross_checks.rs`). The fixes behind them:
  `sym(1)^Inf` is `NaN` and the substitution shortcut in `limit` is refused when a
  sub-expression becomes infinite (`(1 + x)^(1/x)` at 0 is `e`); definite integrals split
  the interval at every zero of a denominator, `log` argument or `cos` under `tan` of the
  integrand and antiderivative (periodic families enumerated) and sum one-sided limits, so
  a pole is reported and a jump of `atan(sin/cos)` is crossed correctly; `limit` decides
  from the sign of an exponential scale whether it grows or decays inside bounded
  functions (`atan(exp(x))`); `simplify` has a size budget and expands no angle sums
  inside trig arguments that hold trig functions. Assumptions keep interval bounds
  (`assume(x > 3)`; used by `solve`, `isAlways` and the sign rules), and every
  interpreter installs its own assumption table while it runs (`assume::swap_table`).
  Exact powers past the size limit stay unevaluated instead of becoming floats;
  `factorial` and `nchoosek` of symbolic numbers are exact; odd roots of negative numbers
  take the principal branch, as numeric code does (`(-8)^(1/3) = 2*(-1)^(1/3)`).

- **Fourier series, `symsum` and more elementary integrals (`sum.rs`, part 9).**
  `pdsolve` takes conditions in `t` (`u(x, 0) == f(x)`, and `subs(diff(u, t), t, 0) == g(x)`
  or a value at a second time for second order) together with the two boundary
  conditions. Each one is expanded in the eigenfunctions: terms that are single modes
  (`3*sin(pi*x)`) are read off, the rest is projected with `cₙ = 2/L·∫ f·Xₙ dx` while `n` is
  assumed a positive integer (`sin(n*pi) = 0`, `cos(n*pi) = (-1)^n`, a new rule in
  `assume::apply`). Integer poles of that formula (a mode hidden in `x·sin(πx)`) and the
  constant mode of two Neumann ends are worked out on their own. Each mode's `T` is fitted
  to the conditions (Cramer's rule on the two solutions of the `t` equation). Data made of
  modes give a finite sum; any other data give `explicit terms + symsum(term, n, n0, Inf)`.
  `symsum(f, n, a, b)` is exact for integer bounds up to 10000 terms apart; otherwise it is
  an unevaluated node that prints (`\sum` in TeX), differentiates term by term and
  evaluates numerically, adding a power-law tail of one sign in closed form
  (Euler–Maclaurin), so `double(symsum(1/k^2, k, 1, Inf))` is right to 1e-14.
  Definite integrals of `abs`, `sign` or `heaviside` split the interval where their
  arguments change sign.
  The integrator gained the rational case of the Risch algorithm for exponentials:
  `∫ R(x)·e^(q(x))` for a rational `R` and a polynomial `q` solves `y' + q'·y = R` for a
  rational `y` (the denominator is `gcd(D, D')`, the degree is fixed at infinity), and when
  that has no solution the integral is reported as not elementary. Also new: terms that
  only integrate together (`e^x·log(x) + e^x/x`, by parts with the remainders added up and
  cancelled), `x = e^u` for functions of `log(x)`, `u = e^a` inside `e^(a + b)`,
  polynomial-times-`h` by parts, `sinh`/`cosh`/`tanh` through exponentials, `p(x)/√Q` by the
  ansatz `r(x)·√Q + λ∫dx/√Q`, and the Weierstrass substitution `t = tan(u/2)` for rational
  functions of `sin u` and `cos u` (definite integrals add the jumps at its poles). Each
  case is checked by differentiating back (`tests/symbolic_cross_checks.rs`). **Where it
  stops:** this is not the full Risch algorithm. Towers of several exponentials or logs
  (`e^(e^x)·…` beyond the derivative-divides case, `log(log x)` mixed with exponentials),
  logarithmic extensions beyond by parts and `x = e^u`, algebraic functions other than
  square roots of quadratics, and exponentials with rational (not polynomial) exponents
  are still handled only by the heuristics; when they fail, `int` says it found no closed
  form without proving there is none.
  Definite results are tidied: `atan(tan(c))`, `asin(sin(c))` and `acos(cos(c))` of a
  real constant shift `c` into the principal range (`atan(tan(5)) = 5 - 2*pi`), and
  `simplify` folds `sin(u)² + cos(u)²` and rewrites `tan` of constants through `sin/cos`.
  The assumption table is installed at every entry point of an interpreter
  (`call_function`, `call_named`, `eval_expr`, `exec_source` as well as `run`), so UI
  callbacks and simulation scripts see their own interpreter's `assume` calls.

- **The Risch algorithm for exponential and logarithmic towers (`risch.rs`, part 10).**
  When the heuristics find no antiderivative, `int` runs the transcendental case of the
  Risch algorithm (Bronstein, *Symbolic Integration I*, chapters 5–8). The integrand is
  written in a tower `ℚ(x, t₁, …, tₙ)` where each `tᵢ` is `exp(u)`, `log(u)` or `atan(u)`
  of an element below it (hyperbolic functions and `b^u` become exponentials first). The
  structure theorem keeps the tower algebraically independent: an exponential whose
  argument's derivative is a ℚ-combination of the lower logarithmic derivatives
  (`exp(x + log(x))`, `exp(2x)` above `exp(x)`), or a logarithm whose derivative is one, is
  rewritten in terms of the others; constant shifts and factors (`exp(x + 10)`,
  `log(3x)`) become constants. Elements of each level are fractions of multivariate
  polynomials (`mpoly`), with one variable per level.
  `∫f` at the top level runs Hermite reduction, then Rothstein–Trager: the resultant
  `res_t(D, A − z·D')` must have constant roots (otherwise the integral is not elementary);
  rational roots give `c·log(gcd(D, A − c·D'))`, quadratic factors give a log plus an
  `atan` (worked in `ℚ(α)`). What remains is a polynomial (Laurent polynomial for an
  exponential) in `t`. For a logarithm its coefficients are integrated top-down, and each
  must have an elementary integral one level down whose `log` parts fold into `t`. For an
  exponential each coefficient `aₖ·tᵏ` needs a solution of the Risch differential
  equation `y' + k·u'·y = aₖ` in the field below. The RDE solver follows Bronstein:
  weak normalisation, the normal and special denominators, a degree bound per kind of
  level, the SPDE reduction, and the cancellation cases for exponentials and primitive
  levels. Every answer is verified by exact differentiation before it is returned.
  Answers are three-way: an antiderivative, a proof that none is elementary, or
  "undecided". `int` adds "(it has no elementary antiderivative)" to its error for a
  proof: `exp(x^2)`, `1/log(x)`, `log(log(x))`, `x^x`, `exp(exp(x))`, `exp(x)·log(x)`,
  `log(x)·log(x+1)`, `exp(x)/(exp(x) − x)`, `exp(1/x)`.
  **Covered:** towers of any depth of `exp`, `log` (and `atan` as an extension the
  answer may use) over `ℚ(x)` with rational coefficients and constants such as `π`,
  `e^10` and `log(3)`; residue factors of degree one and two.
  **Not covered** (the heuristics still run, and no proof is claimed): algebraic
  extensions beyond the square roots of quadratics that the heuristics handle (the
  algebraic and mixed Risch cases), trigonometric functions (only through the
  heuristics and the Weierstrass substitution), proofs when the integrand has symbolic
  parameters other than `π` or an `atan` level, residue factors of degree three and more
  (left undecided), exponentials that depend on others with fractional multiples
  (`exp(x/2)` with `exp(x)`), dependent arctangents, `x^c` for irrational `c`, and
  integrands that need more than 600 ms or 300 000 field operations (left undecided). A
  logarithm of a product is split (`log(x²) = 2·log(x)`), so some answers hold only on a
  part of the real line; the run-time numeric check of `int` rejects those, so `int`
  then reports no closed form. The heuristics' GCDs now stop after 3 s so that a hard
  case reaches the Risch step. Tests: random derivatives of elementary towers are
  integrated back and never reported non-elementary (`risch::tests`), and
  `tests/symbolic_cross_checks.rs` checks a list of found and proved cases numerically.

- **Risch for trigonometric functions, root sums and parameters (`risch.rs`, part 11).**
  `sin`, `cos` and `tan` are rewritten through `e^(i·u)`. Inside the algorithm `i` is a
  constant with `i² = −1`: every field element is reduced and kept with a real
  denominator (`n/d = n·d̄/(d·d̄)`), and GCDs in `K[t]` use Euclid over the field when `i`
  is present (the multivariate GCD over ℚ does not know `i² = −1`). An exponent
  `p + i·q` is split into `e^p·e^(i·q)`, so each trigonometric monomial is `t = e^(i·u)`
  with a real `u`. Residues are found in `ℚ(i)` from the factors of the norm `p·p̄`. The
  antiderivative `F` that comes out is complex; for a real integrand `Re F` is one too,
  and it is computed with the conjugation `σ: i → −i, t → 1/t`: an element fixed by `σ`
  is a Laurent polynomial `c₀ + Σ (c_j·t^j + σ(c_j)·t^(−j))` over a real denominator, which
  is `c₀ + Σ 2·(Re c_j·cos(j·u) − Im c_j·sin(j·u))`, and `Re(c·log v) = Re c·log(v·σv)/2 −
  Im c·atan(Im v/Re v)`. So `int(x^2*exp(x)*cos(x))`, `int(x*tan(x)^2)`, `int(sin(log(x)))`
  come out real, and `sin(x^2)`, `exp(x^2)*cos(x)`, `exp(x)*sin(x)/x` and `cos(x)/log(x)`
  are proved non-elementary (`sin(x)/x` and `log(x)*cos(x)` the heuristics already write
  with `sinint`).
  A fractional multiple of an exponential (`e^(x/2)` with `e^x`, `e^(x/2)` with `e^(x/3)`)
  rebuilds the tower with a common base (`t = e^(x/6)`), for any order of appearance.
  Residues that are the roots of an irreducible polynomial `f` of degree three or more
  give `rootsum(f(z), z, z·log(v(z, t)))`, the sum over the roots of `f`, with `v` the gcd
  of Rothstein–Trager computed in `K(α) = K[z]/(f)`; the remainder for the rest of the
  algorithm is the part of the integrand with those poles (and for an exponential `t`,
  `n·a'·Σα`). `rootsum` is a `Pfun` like `symsum` (`sum.rs`): it prints (`\sum_{z: f=0}` in
  TeX), differentiates under the sum and evaluates numerically from the roots of `f`, so
  such answers can be checked and evaluated. (`int` of a rational function still gets
  explicit radicals or floats from the heuristics, which run first; `rootsum` appears when
  they find nothing, as for many towers.)
  Proofs now allow symbolic parameters: the answer is for generic values, and `int`
  states the conditions, e.g. "no elementary antiderivative for generic values of a; the
  proof assumes a ≠ 0" for `exp(a*x^2)` and `log(x)/(x + a)`. The conditions are the
  parameter expressions the computation divided by, the ones that keep each monomial
  transcendental, and the resultants and discriminants of a coprime basis of the
  polynomials in `x` (so that no two roots meet). Zero tests inside the algorithm are not
  tracked, so the list may miss a special value; the message says "generic" for that
  reason. Floats are kept as constants of their own (`int(2.5*x*exp(x))` works); proofs
  are given only with `π` and symbols as constants, not with `e^10`, `log(3)` or floats,
  whose algebraic relations are not known to the algorithm. `exp(10)` typed in the
  language is a double before the symbolic engine sees it (as in MATLAB);
  `exp(sym(10))` stays exact.
  Tests: `risch::tests` (trig, fractional exponentials, parameters, root sums, random
  derivatives with `RISCH_TRIG=1`) and `tests/symbolic_round6.rs`.
- **Risch for inverse trigonometric functions and complex residues (`risch.rs`, part 12).**
  Residues that are not in `ℚ(i)` in a trigonometric tower (`1/(2 + cos(x))`,
  `1/(1 + cos(x)^2)`) and residue polynomials of degree three or more there
  (`sin(x)/(1 + sin(x)^3)`) now give real answers. Pairs and root sums are kept as data
  (`Extra`) until the end, and the real part uses `Re Σ α·log v_α = ½·Σ α·log(v_α·σv_α)`:
  the roots are closed under conjugation, and `v·σv` is fixed by `σ`. A pair of roots
  then gives a logarithm and an arctangent, and a `rootsum` keeps `z` as a formally
  real variable. `asin(u)`, `acos(u)` and powers of `√(κ·(1 − u²))`, with `u` linear in
  `x`, go through `u = sin θ`. The result is an integrand in `θ` with `sin θ` and
  `cos θ`, and the answer is mapped back (`sin θ = u`, `cos θ = √(1 − u²)`,
  `θ = asin u`, or `acos` when the integrand has only `acos`) and checked numerically.
  Elementary in `x` means elementary in `θ`, so `asin(x)/x` and `asin(x)/(1 + x^2)` are
  proved non-elementary, and `asin(x)^2`, `sqrt(4 - x^2)` and
  `1/((x + 2)*sqrt(1 - x^2))` are found. Proofs with arctangent levels now hold in
  towers without trigonometric functions. Over `ℂ`, `atan u` is a logarithm, and a
  sum of logarithms equal to `c·D(atan u)` plus a derivative must equal it exactly. So
  `atan(x)/x`, `atan(x)^2`, `atan(exp(x))` and `atan(x)*exp(x)` are proved, and a
  complex pair of logarithms folds into the level (`atan(x)/(1 + x^2)` gives
  `atan(x)^2/2`). `int` keeps an answer with floats only when the Risch algorithm has no
  exact one: `int(x/(x^4 + x + 1))` is now a `rootsum`.
  Tests: `risch::tests` (`trigonometric_residues`, `inverse_trigonometric_functions`,
  random derivatives with `RISCH_ARC=1`) and `tests/symbolic_round7.rs`.
- **Substitutions for quadratic radicals and `atan(tan x)` (`risch.rs`, part 13).** The
  substitution code is now one `Subst` (an integrand in a new variable, the way back,
  a numeric check), tried before the tower when the integrand has algebraic parts.
  `sqrt(a·x^2 + b·x + c)` with `a > 0` becomes `√κ·√(u² ± 1)` with `u` linear. Then
  `u = (t − 1/t)/2` or `(t + 1/t)/2` (Euler's substitution, `t = u + √(u² ± 1)`) makes
  the integrand rational in `t`. The answer goes back with `1/t = u − √(u² ± 1)`, and
  `log(t)` is the `asinh`/`acosh` in log form: `int(sqrt(x^2 + 1))` is
  `x*sqrt(x^2 + 1)/2 + log(x + sqrt(x^2 + 1))/2`. The map `x ↔ t` is birational, so
  proofs carry over (`exp(x)/sqrt(x^2 + 1)`, `log(x)/sqrt(x^2 + 1)`). For `asin(u)` or
  `acos(u)` with `u` a rational function that is not linear, `v = u(x)` is tried:
  `f/u'` must be written in `v` alone (`x*asin(x^2)` → `asin(v)/2`), and that is
  checked numerically. `x` is then algebraic in `v`, so `asin(x^2)/x` is proved
  non-elementary. In a trigonometric tower, `atan(u)` with
  `(1 + i·u)/(1 − i·u) = κ·Π t_j^(n_j)` is no new monomial. It is `Σ n_j·v_j/2 + c`
  with a constant `c` (`atan(tan x) = x + c`), and `c` goes back into the answer as
  `atan(u) − Σ n_j·v_j/2`. `c` is 0 on the central interval and a nonzero multiple of
  `π` elsewhere, so a proof needs `f = A + c·B` with `∫ A` non-elementary and `∫ B`
  elementary (`atan(tan(x))*cos(x) + sin(x^2)`). Otherwise the answer is "cannot tell":
  `atan(tan(x))*sin(x^2)` is elementary where `c = 0`. The random tests add square
  roots and `asin(x^2/k)` (`RISCH_ARC=1`), and `atan(tan(·))` (`RISCH_TRIG=1`).
  **Still not covered:** square roots of cubics and higher (elliptic and beyond), other
  roots (`x^(1/3)`), nested radicals, two different quadratic radicals in one
  integrand, `sqrt` of a non-quadratic `u(x)`, and the zero tests a generic proof
  makes on symbolic parameters (`sin(x) + a*sin(x)/x` is non-elementary only for
  `a ≠ 0`, which the conditions do not list).
  **Plan for the algebraic Risch algorithm (Trager), in steps that each stand alone:**
  (a) the function field `K(x)[y]/(F)` for one radical `y^n = g(x)`, with `g`
  square-free (a reduced basis: `y^k/d_k`), and arithmetic in it; (b) the integral basis
  and Hermite reduction in that basis, for the rational part (this alone decides `∫` of
  algebraic functions with no logarithmic part, such as `x/sqrt(x^3 + 1)^3`); (c)
  Rothstein–Trager for the residues at the finite places, via the resultant of the
  norm, with the places at infinity from `x = 1/z`; (d) a principal-divisor test for
  each residue divisor (its order in the divisor class group: for genus 1, point
  counting mod a few good primes bounds the torsion, and `x/sqrt(x^4 + 10x^2 − 96x −
  71)`-type cases need it). Steps (a)–(b) give answers without logarithms; (c)–(d) give
  logarithms and the proofs. A mixed tower (algebraic over exp/log) comes after that.
  Tests: `risch::tests` (`quadratic_radicals`, `arctangents_of_trigonometric_functions`)
  and `tests/symbolic_round8.rs`.
- **The algebraic Risch algorithm for one radical (`risch/algebraic.rs`, part 14).** Steps
  (a)–(c) of the plan above, and (d) for places with rational coordinates. The integrand
  lies in `K = ℚ(x)[Y]/(Yⁿ − G)`: one base `b` under fractional exponents with common
  denominator `n ≤ 12`, `b^(1/n) = σ·Y`, and `G` a polynomial with the `n`-th powers taken
  out and multiplicities coprime to `n` together (`Yⁿ − G` irreducible). In the basis
  `1, Y, …, Yⁿ⁻¹` the derivation is diagonal, `(a·Yᵏ)' = (a' + k·G'/(n·G)·a)·Yᵏ`, and the
  automorphism `Y ↦ ζ·Y` commutes with it. So each component of a Liouville form is one
  of the integrand: `k = 0` is a rational integral, and for `k ≥ 1` the rational part is
  the solution of `b' + k·G'/(n·G)·b = aₖ` in `ℚ(x)` (the existing RDE). That takes the
  place of Hermite reduction in the integral basis: the degree bounds of the RDE cover the
  ramified places and infinity too. Residues of `aₖ·Yᵏ·dx` are computed at the places
  over each irreducible factor of the denominator (Laurent series in `ℚ(α)`, the binomial
  series of `(G(x)/G(α))^(k/n)`) and over infinity; where `Yᵏ` has a fractional exponent
  in the local parameter there is none. A logarithmic differential whose residues are all
  0 is 0, so the logarithmic part is fixed by the residues. Hence:
  no solution of the RDE and no residues is a proof (`1/sqrt(x^3 + 1)`, `sqrt(1 − x^4)`,
  `sqrt(x^5 + x)`, `x/sqrt(x^6 + 1)`). For `n = 2` the logarithms are `c·log(v/v̄)`,
  `v = p + q·Y`: candidates are the sums with `Y` in the integrand (`log(√(x⁵ + 2) + 1)`,
  residues in `ℚ(α)`) and, when every residue sits at a place with rational coordinates,
  the function with zeros of order `m·q_P` there, found by linear algebra in a
  Riemann–Roch space (`m ≤ 12`, the torsion order of the divisor; `1/(x*sqrt(x^3 + 1))`,
  `x/sqrt(x^4 + 1)`, `(x + 1)/((x − 2)*sqrt(x^3 + 1))`). The constants `c` solve the
  residue equations. If the rest has no rational part either, the rest has no residues, so
  that is a proof too (`1/((x − 2)*sqrt(x^3 + 1))`: a logarithm plus an elliptic integral
  of the first kind). A radical of a linear fractional `b` (genus 0) goes through
  `t = b^(1/n)` to a rational integral (`x^(1/3)/(x + 1)`, `sqrt((x + 1)/(x − 1))`). Every
  answer is checked numerically, and the Euler substitutions of part 13 run first. The
  random tests add `RISCH_ALG=1` (seven radicals, logarithms of sums with them).
  **Still not covered:** logarithms for `n ≥ 3` (`(x^3 + 1)^(1/3)/x`, `1/(x^3 + 1)^(1/3)`);
  for `n = 2`, residues at places over irrational points that do not come from a sum in
  the integrand; `sqrt` with a leading coefficient that is not a square at a residue at
  infinity (`x/sqrt(1 − x^4)`); two different radicals; radicals inside `exp`/`log` (a
  mixed tower).
- **Closed forms of `symsum` (`sum.rs`, part 14).** For symbolic bounds or `Inf`:
  `p(n)·cⁿ` through the antidifference `q` with `c·q(n + 1) − q(n) = p(n)` (`c` may be
  symbolic; `c = 1` for polynomials); a rational term with simple rational poles whose
  residues add up to 0 in each class of poles that differ by integers (it telescopes, a
  finite sum of fractions is left); `p(n)·cⁿ/n!` to `Inf` through falling factorials
  (`Σ n^(i)·cⁿ/n! = cⁱ·e^c`); `1/n^(2m)` to `Inf` through Bernoulli numbers (`ζ(2m)`).
  A series to `Inf` needs `|c| < 1` for a numeric `c`. Each closed form is checked
  against the sum added up numerically at two sets of values. `factorial` of a
  nonnegative integer now evaluates numerically. Not covered: harmonic numbers
  (`Σ 1/k`), `ζ` at odd integers, sums with a symbolic `c` to `Inf` (they need a
  condition `|c| < 1`), and hypergeometric terms in general (Gosper).
  Tests: `risch::tests::algebraic_functions`, `sum::closed_tests`,
  `tests/symbolic_round9.rs`.

- **Several square roots, irrational places (`risch/algebraic.rs`, part 15).** Square
  roots of two or three different bases: in `ℚ(x)[Y₁, …, Yₘ]/(Yᵢ² − Gᵢ)` the basis is the
  products `Y_S = Π_{i∈S} Yᵢ`, the derivation is diagonal in it, and the sign changes
  `Yᵢ ↦ −Yᵢ` commute with it. So, as for one radical, each component `a_S·Y_S` of the
  integrand has an elementary integral when the integrand has one. When no product of the
  `Gᵢ` is a constant times a square, `Y_S = H_S·√(G_S)` and each component is an integrand
  of one radical (through `dispatch`, so the Euler substitutions apply). The sum of their
  integrals is the answer (written back with the integrand's own roots, so the branches
  match), and one component that is not elementary is a proof (`√x + 1/√(x³ + 1)`). The
  inverse of an element comes from multiplying by the conjugates one root at a time.
  Logarithms for `n = 2` now also have zeros at irrational places: when the residue `ρ·β`
  at a place over a root `α` of an irreducible factor is rational (the same at its
  conjugates), `β = r/ρ ∈ ℚ(α)` and the zero conditions of the Riemann–Roch search are
  linear over `ℚ(α)`, one row per coordinate. Random tests: `RISCH_ALG=2` (two of five
  square roots), about 62% found and no false proofs over 750 derivatives.
- **Gosper's algorithm and harmonic numbers (`risch/gosper.rs`, `sum.rs`, part 15).** A
  term with a rational ratio `t(k + 1)/t(k)` (read off its factors: `c^(a·k + b)`,
  `factorial` and `nchoosek` of arguments that step by integers, rational factors) is
  summed by Gosper: the form `a/b·c(k + 1)/c(k)` (the shifts `h` with `a(k)`, `b(k + h)`
  not coprime are found with the symbols set to numbers, and confirmed by an exact gcd),
  then a polynomial `x` with `a(k)·x(k + 1) − b(k − 1)·x(k) = c(k)` from a linear system
  over `ℚ(symbols)` (the risch `R` type). `Σ_{k=lo}^{hi} t = z(hi + 1) − z(lo)` with
  `z = b(k − 1)·x/c·t` (`k·k!`, `(−1)^k·nchoosek(m, k)`, `nchoosek(2k, k)/4^k`). The
  result is tidied (`factorial(u + i)/factorial(u + j)` as a product) and checked like the
  other closed forms. Rational terms whose residues do not telescope get harmonic numbers,
  `Σ A/(k + a) = A·(H(hi + a) − H(lo + a − 1))`, with the new function `harmonic` (exact for
  whole numbers, `ψ(x + 1) + γ` numerically). `nchoosek(n, k)` evaluates numerically for a
  whole `k`. Not covered: shifts that depend on a symbol, upper bound `Inf` for Gosper
  (it needs the limit of `z`), definite sums of non-summable terms (Zeilberger).
  Tests: `risch::tests::algebraic_functions`, `sum::closed_tests`,
  `tests/symbolic_round10.rs`.

- **Logarithms for cube and higher roots (`risch/algebraic.rs`, part 16).** For
  `n = 3, 4, 6` and a component `a·Yᵏ` whose residues all sit at places `(α, β)` with
  rational coordinates and have one sign (and `gcd(deg G, n) = 1`, so the one place over
  infinity is ramified and has no residue): a function `v = Σ pᵢ·Yⁱ` with zeros of order
  `m·q_P` at those places (the same Riemann–Roch search, `n·deg pᵢ + i·deg G ≤ M`) gives
  `L = c/m·Σⱼ ω^(−j·k)·log σʲ(v)`, `σ: Y ↦ ω·Y`. Only the `Yᵏ` component survives in `L'`,
  and its residue at `P` is `c·q_P`, so the rest goes through the RDE as before (a rest
  without a rational part and without residues is a proof). The conjugate terms `j`,
  `n − j` pair into `cos·log|σʲ v|² + 2·sin·atan(Im/Re)` (the angles are multiples of
  `π/3` and `π/2`), so answers are real: `int(1/(x*(x^2 + 1)^(1/3)))`,
  `int(1/(x*(x^3 + 1)^(1/4)))`, `int(1/(x*(x^5 + 1)^(1/6)))`; proofs such as
  `1/(x*(x^2 + 1)^(1/3)) + 1/(x^2 + 1)^(1/3)`.
- **Gosper to `Inf` and Zeilberger (`risch/gosper.rs`, `sum.rs`, part 16).** The Gosper
  core now solves for `x` and constants `λⱼ` together: `a(k)·x(k + 1) − b(k − 1)·x(k) =
  c(k)·Σ λⱼ·pⱼ(k)` (a null space over `ℚ(symbols)`). With one `λ` it is Gosper; solutions
  with all `λ = 0` (a rational term) lower the degree of `x`. To `Inf`, `Σ_{k≥lo} t = −z(lo)`
  when `z = y·t → 0`, read off the ratio of the terms (`t ~ C·Lᵏ·kˢ`: `|L| < 1`, or `L = ±1`
  and `deg y + s < 0`, or factorial decay); the finite identity is checked at sample upper
  bounds (`nchoosek(2k, k)/4^k` cannot be added up far enough). Zeilberger of order 1 for
  `S(n) = Σ_{k=lo}^{n+j} F(n, k)`: the telescoper `λ₀·F(n, k) + λ₁·F(n + 1, k)` (with
  `F(n + 1, k) = u/v·F(n, k)`, the term is `(λ₀·v + λ₁·u)·F/v`) gives
  `S(n + 1) = ρ(n)·S(n)`, `ρ = −λ₀/λ₁`, so `S(n) = S(n₀)·Π_{i=n₀}^{n−1} ρ(i)`. The product
  needs linear factors of `ρ` in `n`: exact for a linear numerator, otherwise roots fitted
  as affine functions of the other symbols from numeric specializations and confirmed by
  exact division. Each factor gives factorials (integer, half-integer through
  `Γ(x + 1/2) = (2x)!·√π/(4ˣ·x!)`, or symbolic roots as `(r − n₀)!/(r − n)!`), and
  `a!/(b!·(a − b)!)` is written `nchoosek(a, b)`: `Σ nchoosek(n, k) = 2^n`,
  `Σ nchoosek(n, k)^2 = nchoosek(2n, n)`, `Σ k·nchoosek(n, k) = 2^(n − 1)·n`,
  `Σ nchoosek(n, k)·nchoosek(m, j − k) = nchoosek(m + n, j)` (Vandermonde). The numeric
  checks use whole numbers for symbols inside factorials, at three sample points.
  `nchoosek(n, n + j)` is 0 for a whole `j > 0`. Gosper with a shift that depends on a
  symbol works for generic values of it (`Σ nchoosek(n + k, k)`). Recurrences of order 2
  or more and inhomogeneous ones: part 17.
  Tests: `risch::tests::algebraic_functions`, `sum::closed_tests`,
  `tests/symbolic_round11.rs`.

- **Several hypergeometric terms, places at infinity, ranges of powers (part 17).**
  Zeilberger now runs to order 3 and keeps the boundary terms:
  `Σⱼ λⱼ·S(m + j) = G(m, hi + 1) − G(m, lo) + Σⱼ λⱼ·Σ_{i=1}^{j} F(m + j, hi + i)`, with
  `G = num/den·F` taken one step in from a pole of `num/den`. The binomials at the
  boundary are made polynomials or 0 (for `m ≥ 0`), the right side is split into
  hypergeometric pieces (merged when their quotient is rational), and each piece with
  ratio `q` is removed by the operator `E − q`. The homogeneous recurrence goes to
  Petkovšek's Hyper (`risch::hyper`): `y(n + 1)/y(n) = Z·A(n)/B(n)·C(n + 1)/C(n)`, `A` and
  `B` monic divisors of the end coefficients (their roots by `linear_roots`), `Z` a
  rational root of the leading coefficients, `C` a polynomial from a null space. `S` is
  fitted as a combination of the solutions from its first values (by adding up) and
  checked at three more; otherwise there is no answer. `Σ nchoosek(n, k)/(k + 1) =
  (2^(n+1) − 1)/(n + 1)`, `Σ_{k≤n} nchoosek(2n, k) = nchoosek(2n, n)/2 + 4^n/2`,
  `Σ nchoosek(n, k)·x^k/(k + 1) = ((x + 1)^(n+1) − 1)/((n + 1)·x)`; `Σ nchoosek(n, k)^3`
  and `Σ (−1)^k·nchoosek(n, k)^2` stay (no hypergeometric solution, or one that needs `n`
  even). The answer must hold from the natural start (`n = 0`), so `Σ nchoosek(2n, 2k)`
  (`4^n/2` only for `n ≥ 1`) stays too. Gosper and Zeilberger start each call with a fresh
  failure flag, work count and clock: a failed integral earlier in the same thread no
  longer blocks them. For higher roots, `gcd(deg G, n) = 1` is no longer needed: when `n`
  divides `deg G` there are `n` unramified places over infinity (rational when the leading
  coefficient is an `n`-th power), a residue there is one more place (its zeros counted
  in `t = 1/x` from the common pole), and the torsion search allows equal poles of order
  `M = m·Σq/g` at the `g` places over infinity. Residues of both signs get one function per
  place, else one per sign (`v₊`, `v₋`). `int(x*(x^3 + 1)^(1/3))`,
  `int((x^3 + 1)^(1/3)/x)`, `int(x*(x^3 + 1)^(1/3) − 2*(x^3 + 1)^(1/3)/x)`,
  `int(x^4*(x^6 + 1)^(1/6))`. In `solve(..., 'ReturnConditions', true)`, `u^r == w` with
  `0 < |r| < 1` needs `−|r|·π < angle(w) <= |r|·π` (the principal branch; `0 <= w` for a
  real `w`, and `w ≠ 0` for `r < 0`), so `x^(1/3) == −2` has no solution.
  Tests: `sum::closed_tests`, `risch::tests::algebraic_functions`,
  `tests/symbolic_round12.rs`, `tests/symbolic_next.rs`.

- **First values of sums, residues in a number field, mixed towers (part 18).**
  Every closed form of a definite sum `Σ_{k=lo}^{a·m+b}` is compared with the sum added
  up at the first six whole `m ≥ 0`, from the empty sum (upper bound `lo − 1`) on. Up to
  four values that differ are mended with `kroneckerDelta(m − m₀)·(S(m₀) − g(m₀))`; a form
  that is wrong further on is dropped. `Σ (−1)^k·nchoosek(n, k)` was 0 and is now
  `kroneckerDelta(n)`; `Σ (−1)^k·k·nchoosek(n, k) = −kroneckerDelta(n − 1)`. The fit of a
  recurrence's solutions may start one or two values later, so sums that hold only from
  `n = 1` close too: `Σ nchoosek(2n, 2k) = 4^n/2 + kroneckerDelta(n)/2`. In the algebraic
  Risch algorithm, residues that are rational multiples of `cᵏ`, `c = s^(1/n)`, become
  rational with `Y = c·Y'`, `Y'ⁿ = G/s`, and `∫ a·Yᵏ = cᵏ·∫ a·Y'ᵏ`; the candidates for
  `s` are the values of `G` at the poles (also irrational ones where the value is
  rational), its leading coefficient, and for square roots the squares of the residues,
  without their `n`-th powers. `int(1/(x*sqrt(x^3 + 2)))`, `int(1/(x*(x^3 + 2)^(1/3)))`,
  `int(x^2/((x^3 − 2)*sqrt(x^3 + 1)))`; `(1/x + 1)/sqrt(x^3 + 2)` is proved
  non-elementary. A mixed tower with one radical whose base is linear fractional in `x`
  or in `e^(c·x)` goes through `t = b^(1/n)` (`risch::root_subst`): `x` (or `e^(c·x)`) is
  rational in `t`, the fields are the same, and the transcendental algorithm runs over
  `ℚ(t)`, proofs included. `int(log(sqrt(x + 1) + 1))`, `int(exp(x^(1/3)))`,
  `int(log(x^2 + 1)/sqrt(x))`, `int(sqrt(exp(x) + 1))`; `sqrt(x)*exp(x)`,
  `exp(sqrt(x))/x`, `1/log(x + sqrt(x))` proved non-elementary.
  Tests: `sum::closed_tests::small_values`, `risch::tests::algebraic_functions`,
  `risch::tests::radical_in_mixed_tower`, `tests/symbolic_round14.rs`.

- **A correctness sweep; non-torsion modulo primes; a logarithm next to a radical;
  Fibonacci sums (part 19).** `limit` (one-sided, jumps, parameters), `dsolve` (each
  solution put back into its equation and conditions), `laplace`/`ilaplace` (numeric
  integrals) and `ztrans`/`iztrans` (series) were compared with numbers over about 150
  cases. One wrong answer was found and fixed: `iztrans(z)` was 0 and
  `iztrans(z^2/(z − 1))` was 1; the polynomial part `zʲ` is now
  `kroneckerDelta(n + j)`. Also: `kroneckerDelta(n − c)` typesets as `δ_{n,c}`; dirac
  derivatives evaluate to 0 away from 0 in `double`; `str2sym` reads `factorial`,
  `harmonic`, `nchoosek(a, b)` and `kroneckerDelta(a, b)`. In the algebraic Risch
  algorithm, when no logarithm of order ≤ 12 is found for residues on one line over a
  curve `Y² = G` of genus 1 (`deg G` 3 or 4), the order of the divisor of the residues is
  computed in the reductions mod primes `p ≥ 3` of good reduction (`#E(F_p)` by counting
  points, then the least divisor `d` of it with `d·D` principal, by the same linear system
  over `F_p`). Torsion over ℚ maps one to one into these reductions, so two different
  orders prove that no logarithmic part exists: `1/((x^2 − 2)*sqrt(x^4 + 1))` (orders 4
  mod 7 and 10 mod 17), `1/((x + 1)*sqrt(x^3 + 2))`, `1/(x*sqrt(x^4 + x + 1))` are
  proved non-elementary. A logarithm `θ = log u` (`u` rational) next to a radical that is
  not a rational substitution: `∫ (A·θ + B) = c·θ² + Q·θ + (an integral in K)`, and the
  components `Yᵏ` stay apart, so for `k ≥ 1` the Risch equation for `Qₖ` decides
  (`risch::algebraic::log_radical`). `int(log(x)*x^2/sqrt(x^3 + 1))`,
  `int(log(x)*x^2/(x^3 + 1)^(1/3))`; `log(x)/(x*sqrt(x^3 + 1))` and
  `sqrt(x^3 + 1)*log(x)` proved non-elementary. Hyper also takes roots `p ± q·√d` of its
  `Z` polynomial: `Σ nchoosek(n − k, k)` is the Binet form of `F(n + 1)`.
  Not supported (an error, not a wrong answer): `laplace` of `log(t)`, `erf(t)`, `t^a`;
  `ztrans` of `1/factorial(n)`; `dsolve(Dy == y/(t + y))`. `ilaplace(1/(s^2 + a^2))` is
  right but in a complex form.
  Tests: `risch::tests::algebraic_functions`, `risch::tests::radical_in_mixed_tower`,
  `risch::gosper::hyper_tests`, `sum::closed_tests`, `transform` unit tests,
  `tests/symbolic_round15.rs`.

- **Everyday use: real forms, more transforms and `dsolve` types, a sweep of `solve`
  and definite `int` (part 20).** A quadratic whose discriminant is minus a positive
  multiple of a product of powers of polynomials has the roots `p ± i·w`
  (`transform::poles`), so `ilaplace(1/(s^2 + a^2)) = sin(a*t)/a` and
  `dsolve(D2y + a^2*y == 0) = C1*cos(a*t) + C2*sin(a*t)` (that call failed before);
  `e^((p ± w)t)` with a number `p` and a symbolic `w` become `cosh`/`sinh`
  (`ilaplace(1/(s^2 − a^2)) = sinh(a*t)/a`). `symsum` answers with complex roots of a
  real recurrence are put in real form when it agrees at the first values. New
  transforms: `laplace` of `log(b·t)` (with the constant `eulergamma`), `erf(b·t)` and
  `t^a` (with a symbolic `gamma`), also times `e^(kt)`; `ztrans` of `1/(n + j)!`,
  `1/(n + 1)` and `nchoosek(n, j)`; `iztrans(c*exp(k/z))`. `dsolve`: homogeneous
  equations with an implicit answer when `v` cannot be solved for
  (`y' = y/(t + y)`), exact equations written as `y' = M/N`, Riccati with a particular
  solution `α·tᵏ`, and `y' = F(k·t + y)`; `lhs` and `rhs`. `kroneckerDelta(m − n)` shows
  as `kroneckerDelta(m, n)` and `δ_{m,n}` when both sides have symbols. The sweep
  (each root put back, each inequality compared at many points, each integral against
  quadrature) found no wrong values but changed: divergent definite integrals are `Inf`,
  `-Inf` or `NaN` as in MATLAB (`int(1/x^2, −1, 1) = Inf`, `int(1/x, −1, 1) = NaN`), not
  errors; `0^(a + 1)` at an end needs `a + 1 > 0` known. New in `solve`: inequalities
  in one unknown (rational, and `exp`/`log`/`sqrt` of rational) as conditions,
  `x < 1 | 2 < x`; `P(e^(c·x)) = 0` with `cosh`/`sinh`/`tanh`; one square root by
  squaring, keeping only roots shown to satisfy the equation.
  Tests: `tests/symbolic_round16.rs`, `tests/symbolic_review.rs` (updated for Inf/NaN).

**Next:** residues that span more than one dimension
(`1/(√(x + 1) + √(x + 2) + √(x + 3))`: a search over a number field), non-torsion
proofs for genus above 1 and for higher roots; higher roots at irrational places or with
an irrational leading coefficient at infinity; several different higher roots; Hyper over
algebraic numbers of degree above 2; inequalities with parameters, `abs` and
trigonometric functions; `lambertw` for `x·e^x = c` and the `dsolve` answers that need it;
`int(atan(x)/x, 0, 1)` (Catalan's constant); Bessel functions at infinity in `limit` and in
`vpa` beyond double precision.
---

## 6. Plotting (`numera-plot`)

One **plot specification** (serialisable, Vega-Lite-like) is produced by builtins such as
`plot`, `scatter`, `bar`, `hist`, `surf`, `contour`, `bode`, `nyquist`, `rlocus`, `pzmap`,
`heatmap`, `boxplot`, `violin`, `polar`, `quiver`, `stem`, `stairs`, `errorbar`, `pie`.

- Interactive rendering in the GUI (pan, zoom, data cursor, WebGL for 10⁶+ points with
  min/max decimation).
- Static rendering in Rust (SVG, PNG via `tiny-skia`, PDF) for notebooks and the CLI —
  identical look in both.
- 3-D: `wgpu` renderer.

**Status (phase 3).** The specification is `numera_core::plot::Figure`; the SVG renderer is in
`numera-core/src/plot.rs` (cartesian axes) with one module per family under `plot/`:
`field` (contour, contourf, imagesc/heatmap, colorbar), `marks` (histogram, errorbar, boxplot,
quiver), `pie`, `polar`, `surface` (surf/mesh), `style` (line specs and markers), `colormap`
and `raster` (pixel images). The builtins and the figure state are in `plot_cmds.rs`, the image
functions in `imaging.rs`.

- Plot types: `plot`, `scatter`, `bar`, `stairs`, `area`, `stem`, `semilogx/y`, `loglog`,
  `histogram` (+ `histcounts`), `errorbar`, `pie`, `boxplot`, `contour`, `contourf`, `imagesc`,
  `heatmap`, `surf`, `mesh`, `plot3`, `scatter3`, `quiver`, `quiver3`, `contour3`, `triplot`, `trisurf`, `trimesh`, `polarplot`, and `bode`/`nyquist`/`rlocus`/`step` from the
  control toolbox.
- Figure options as name/value pairs or commands: `title`, `xlabel`, `ylabel`, `legend` (+
  `"location"`), `grid`, `xlim`, `ylim`, `zlim` (`[lo hi]` or `"auto"`; on `surf`/`mesh` they
  fix the box; faces and lines are cut at it, Sutherland–Hodgman and Liang–Barsky in
  `plot/surface.rs`), `zlabel`, `axis equal|tight|ij|[x0 x1 y0 y1]`
  or six values with z, `"size"` / `figure(w, h)`, MATLAB line specs (`"r--o"`) and
  `color`/`linestyle`/`marker`/`linewidth`/`markersize` (points, default 6; `Style::marker_size`
  scales each plot type's default marker radius), `view(az, el)`. `set(f, Name, Value, …)`
  applies these options to the current plot of figure `f` (`gcf`, `gca`).
- 3-D: `Layer::Surface` is a 3-D scene: an optional grid (`surf`/`mesh`) and `curves`
  (`Curve3`: `plot3` lines, `scatter3` points with sizes and values). Every 3-D layer of a
  figure (under `hold on`) is drawn in one box; faces, line pieces and markers are sorted far
  to near together. With `tri` set (`trisurf`, `trimesh`), x/y/z are points and the faces are
  those triangles. `quiver3` and `contour3` are curves: arrows and level lines as pieces split
  by NaN, a contour level's colour coming from its one value. `Figure::clim` fixes the colour
  scale of every layer (passed to the 2-D draw functions and used in 3-D); `clabel` labels
  the colorbar. `plot/tets.rs` turns a mesh of tetrahedra into such triangle layers: its outside
  (faces of one tetrahedron only) or a slice plane, with `cdata` (a value per point) colouring
  the faces instead of their height (10-node tetrahedra are split into eight). `tetramesh` and
  `pdeplot3D` use it; `plot_cmds::solid_plot` also draws `pdegplot`/`pdemesh` of a 3-D model,
  which the PDE functions hand over to it: one `fill` colour shaded by how each face turns to
  the viewer, dark edges between the `regions` (geometry faces, from `pde::boundary_surface`)
  and face `labels` that hide when their face is turned away. `axis equal` in 3-D stretches the
  box to the data's proportions (solids are drawn so).
- Line handles (`plot_handles.rs`): `h = plot(…)` gives one number per line, the figure's number
  + k/10000, so `figure(h)`/`saveas(h, …)` still work. `PlotState::handles` maps each to its
  figure, subplot cell and series, layer or 3-D curve, with a fingerprint of the line's data:
  a handle to a line a later plot replaced is refused. `set(h, …)` changes that line's style
  (plot properties go to its plot), `get(h, …)` reads them.
- `hold on` adds plots to the current figure and `subplot(m, n, k)` fills an m × n grid,
  within one script or notebook cell; at a prompt (`Interpreter::interactive`) they go on with
  the plot shown before. Figures leave the interpreter after each cell, but it keeps the last
  20 by number, so `title`, `xlim`… in a later cell change the current one, which is then shown
  again with the same number (the app reuses its window). `f = plot(…)` returns that number for
  `figure(f)` and `saveas(f, …)`. The
  control plots (`step`, `impulse`, `lsim`, `bode`, `margin`, `nyquist`, `rlocus`) follow both:
  held Bode diagrams merge panel by panel, and a Bode diagram in a subplot cell keeps its two
  stacked panels (the row grows to fit).
- Fields use viridis with a colorbar. Contours are traced on the two triangles of every grid
  cell (exact for the piecewise-linear surface, no case tables); filled bands are the
  triangles clipped to each band.
- `surf`/`mesh` project orthographically with a settable view and draw faces back to front
  (painter's algorithm); there is no lighting. In the app, dragging a 3-D plot turns it (below).
  Faces that cross (slice planes through a mesh, two surfaces under `hold on`, faces of one
  `patch` or `trisurf` through each other) are cut first along the plane of the face they cross
  (`plot/cross.rs`: candidate pairs from a grid of cells over the box, a real crossing test, at
  most 400 000 pairs), so each piece sorts on its own side; the cut edges are not outlined.
  Within one layer, faces that share a corner only meet, and a grid surface (a height field)
  is not tested against itself. `"FaceAlpha"` (`Surface::alpha`) fills faces with that opacity
  and no seam stroke; the same back-to-front order makes them blend right, and face labels
  behind see-through faces show. `patch` (`plot_patch.rs`) draws 2-D polygons as `fill` does
  and 3-D faces (columns of X, Y, Z or `"Faces"`/`"Vertices"`) as a triangle layer, each
  polygon a fan, outlined around the polygon. `pdegplot` of a 3-D model with no mesh draws an
  imported surface as it is, or a coarse mesh made only for the picture (`pde::geometry_surface`).
- **Annotations** (`plot/annot.rs`, builtins in `plot_annot.rs`): `xline`/`yline` (lines
  across the axes, with labels along or beside them), `xregion`/`yregion` (shaded bands), `text`
  (at data points, also in 3-D; not clipped, and not widening the axes), `subtitle` and
  `sgtitle`. They add to the current plot whether or not `hold` is on, as in MATLAB; lines and
  bands do widen the axes to be seen. `annotation` (`annot::Annotation`) draws lines, arrows,
  text arrows, text boxes, rectangles and ellipses over the whole figure in figure units,
  after everything else; annotations stay when a new plot replaces the figure's contents.
- **Two y axes** (`plot/yy.rs`, `yyaxis`, `plotyy`): the figure's own fields hold the active
  side (series, layers, styles, y label, limits, unit, scale, time kind, ticks), and
  `Figure::yy` keeps the other side; `yyaxis` swaps them, so every command that works on the y
  axis works on the active side unchanged. A plot without `hold` clears the active side only
  (`clear_side`, in `push_figure`/`draw_into_current`). Drawing splits the figure into a left
  and a right view that share the x axis (`side_views`, `draw_axes_with`); default colours are
  the palette's first two, and lines of one side take turns of line style. Zooming sends limits
  of the left axis; `set_view` moves the right one by the same fraction of its range
  (`ViewState::y2lim` keeps it for reset), and `pick` looks at both sides, giving `at_y` for a
  right-side point so the app can place it. Lines and bands across the y axis (`yline`,
  `yregion`) belong to the side that was active when they were made and swap with it; those
  across x stay with both. Line handles remember their side (`LineHandle::side`), so `set` and
  `get` reach a line on the inactive side too. `xticks`/`yticks`/`xticklabels`/`yticklabels` set
  `xticklabels`/`yticklabels` (fixed positions with text).
- **Parametric surfaces** (`Surface::pgrid`, `plot_shapes.rs`): `surf`/`mesh` of X, Y, Z of
  one size where X and Y are not a meshgrid keep the points row by row with their grid size;
  faces join each point to its neighbours, and such a surface is tested against itself for
  crossing faces (it may fold back, unlike a height field). `sphere`, `cylinder` and
  `ellipsoid` give those matrices or draw them. 3-D axes take datetimes and durations
  (`Figure::ztime` with `xtime`/`ytime`) and label them as 2-D time axes do.
- **Long series** (`plot/decimate.rs`): a line of more than 4000 points is cut to the view
  (plus one point beyond each edge) and, if its x values are sorted, reduced per pixel column
  to the first, lowest, highest and last point in their original order (min-max decimation),
  which keeps the envelope and every spike; unsorted lines keep one point per pixel cell.
  Markers keep one per 2×2-pixel cell and drop those outside the view. A 10⁶-point line
  with 10⁵ scatter points draws as a ~300 kB SVG in well under a second, and zooming in
  redraws from the full data, so detail comes back. No WebGL is needed for that.
- **Dates on axes**: plotting datetime or duration values (`plot(t, y)`, `plot(T, "date",
  "y")`) sets `Figure::xtime`/`ytime`; the axis then gets calendar ticks (seconds, minutes,
  hours, days, weeks starting Monday, months, quarters, years, chosen for about 7 ticks) with
  labels such as `Mar 2024`, `Jan 08` or `14:30`, and durations ticks in the largest unit
  that fits (`30 min`, `2 h`).
- Every plot type has a test that checks for well-formed SVG and the expected elements
  (`numera-core/tests/plots.rs`).
- **Files:** `saveas(gcf, "plot.png")`, `print -dpng plot.png` (devices `-dpng`, `-dpdf`,
  `-dsvg`, resolution `-r300`) and `exportgraphics(gcf, "plot.pdf", "Resolution", 300)`.
  numera-core writes SVG itself (`plot/export.rs`) and hands PNG and PDF to an exporter that
  `numera-doc` installs (`numera-doc/src/image.rs`), so numera-core gains no dependency:
  PNG through `resvg` (already in the build through Typst) with the system fonts plus Typst's
  bundled ones, PDF as a one-page Typst document. For the PDF, text is first turned into
  outlines with the same fonts as the PNG, because Typst would set SVG text in its own serif
  fonts; the PDF is vector graphics but its text cannot be selected. resvg cannot slant fonts,
  so a small font resolver picks a family with a real italic face for math letters.
- **Interactive plots in the app** (`ui/figures.js`): the renderer ends every cartesian plot
  area with an invisible `<rect class="nm-axes" data-path data-time="xkind ykind" data-axes="x0
  x1 y0 y1 xlog ylog yrev">` (`plot/interact.rs`), so the app maps the mouse to data values
  (shown as dates or hh:mm:ss on time axes); resvg, Typst and browsers ignore it. The kernel
  keeps the last 200 figures of the session, each once, with a `ViewState` of the limits and
  3-D views they were drawn with for the reset (no second copy of the data). `figure_view`
  redraws one with new limits, so ticks, labels and clipping are recomputed in Rust rather
  than faked with a CSS transform; stacked panels share x, so zooming a Bode magnitude plot
  zooms its phase plot too. `figure_pick` returns the nearest data point, or the value read
  off a line between samples. Gestures: hover for the readout, drag to zoom to a box (Shift+drag
  pans; the box-zoom button swaps the two), Ctrl/⌘+scroll or pinch to zoom at the cursor (plain
  scrolling still scrolls the notebook), double-click to step back one zoom (the page keeps the
  limits before each box or button zoom; limits typed in the edit dialog clear them), ⟲ to reset. This covers every plot made of cartesian axes,
  including `bode`, `step`, `nyquist`, `rlocus`, heatmaps and subplots. 3-D plots end with
  `<rect class="nm-3d" data-path data-view="az el">`; dragging over one turns it (half a degree
  per pixel, elevation within ±90°) through `figure_view` with `view: [az, el]`, redrawn in Rust.
  Pie and polar plots stay static. Figures in a notebook opened from disk are static until the cell is run
  again; the zoomed view is what a later save stores.

`violin` reuses the box layer: a mirrored Gaussian kernel density per group (Silverman's
bandwidth or `"bandwidth"`, one width scale for all groups, cut at the data range so the
bounds stay those of a box plot) with the quartiles as a bar and the median as a dot.
Colormaps are per figure (`colormap(name)` or the `"colormap"` option; `hold` keeps a
non-default one): viridis, plasma, inferno, magma, cividis, RdBu, BrBG (11-point tables,
interpolated), gray, hot, cool and jet (formulas); `_r` reverses. Fields, surfaces and
colorbars (21 gradient stops) take their colors from it.

`colormap(M)` takes an N×3 matrix (0–1); value t then gets row floor(t·N)+1, without blending,
as in MATLAB, and `M = colormap()` gives it back. `viridis(n)`, `gray(n)`, `jet(n)`… return the
named maps as n×3 matrices.

**Per-series styling.** `"Color"` takes a name, a letter, `"#rrggbb"`, `[r g b]` (0–1, or 0–255
when any value is above 1), `[r g b a]` (the series is drawn in a `<g opacity>`), or an N×3/N×4
matrix that colours series (then layers such as error bars) in turn. `"DisplayName"` labels the
series the call made (a string array labels them in turn); a legend appears once any series has
a name. A line spec after `plot(x1, y1, x2, y2, spec)` styles only the pair before it.

**Themes.** The renderer writes the chrome colours (text, ticks, grid, frame, background, 3-D
panes) as tokens such as `"nm:ink"` and `"nm:bg"`, and `Theme::apply` puts in the light or dark
palette as the last step, so data colours are never touched by mistake; only black and the
dark-grey palette colour (`"k"` lines, contour labels…) turn light in the dark theme. Which
theme: `Figure::theme` if set (`theme("dark")`, the `"theme"` option), else for the screen
(`Figure::to_svg`) the process-wide display theme the app sets with
`plot::set_display_theme`, and for files (`to_svg_export`: `saveas`, `print`, notebook
PDF/ODT, CLI, MCP) always light.

**Images** (`imaging.rs`, `plot/raster.rs`, `numera-data/src/images.rs`). As in MATLAB, a grey
image is an H×W array and a colour image an H×W×3 array (N-D `Matrix`), of class `uint8` or
`uint16` from `imread` (single for float TIFF, logical for 1-bit TIFF), or double/single in 0–1.
The class sets full white (255, 65535, else 1); functions that compute new pixels give the input's
class back, rounded and saturated (`imaging::Image::with`). Only `imaging::channels` and
`imaging::image_value` know the layout; `channels` also reads an old-style `{R, G, B}` cell as
uint8 (uint16) when its values are whole numbers up to 255 (65535), so old notebooks still run.
`imfinfo` (numera-data) gives Filename, FileModDate, FileSize, Format, Width, Height, BitDepth,
ColorType (indexed for palette PNG/BMP and GIF), NumberOfSamples and HasAlpha. `colorbar` /
`colorbar off` shows the scale of grey (`Pixels::Scaled`: lo–hi) and indexed images (one band per
colour of a custom map), contours and `imagesc`. `imshow`/`image` add a `Layer::Raster` drawn as one `<image>` with an embedded PNG
(written by a small encoder over `flate2`, `image-rendering: pixelated`); grey pixels are
coloured with the figure's colormap when drawn, so a later `colormap(...)` recolours them.
`imshow` hides the axes (`axis off`), keeps square pixels and puts row 1 at the top; `image`
keeps the axes and indexes the colormap directly. resvg (PNG) and Typst (PDF) both draw the
embedded image. Processing: `imresize` (nearest, bilinear, bicubic with Keys' kernel,
antialiased when shrinking like MATLAB), `imrotate` (exact for quarter turns, else inverse
mapping, black outside, `"crop"`), `rgb2gray` (MATLAB's weights, also for colormaps),
`im2double`, `conv2` (full/same/valid, separable form), `imfilter` (correlation or `"conv"`,
zero/value/symmetric/replicate/circular borders, `"full"`), `fspecial` (average, gaussian, log,
sobel, prewitt, laplacian, unsharp) and `imhist`. `imread`/`imwrite` read and write PNG, JPEG
(quality), GIF, BMP and WebP through the `image` crate (already in the tree through Typst;
TIFF support in it would need the `tiff` crate, which is not), and TIFF by hand: strips and
tiles, none/LZW (`weezl`)/Deflate/PackBits, horizontal predictor, 1/8/16-bit and 32-bit float,
grey, RGB(A), palette and WhiteIsZero; written as little-endian LZW strips, 8 or 16 bits.
Files from macOS `sips` read back exactly and `sips` reads ours.

**Maps** (`geo_cmds.rs`, `plot/geo.rs`, `numera-data/src/geojson.rs`). `geoplot`, `geoscatter`
and `geodensityplot` take latitude first and build ordinary figures with `Figure::geo` set: series
hold (longitude, latitude) in degrees and `ylim` is a latitude range, so `hold on`, limits and a
change of projection need nothing special. When drawn, `Figure::projected` makes the copy in map
units (x = longitude, y = latitude or Mercator's ln tan(45° + φ/2) in degrees, rasters resampled
to rows even in map y), with automatic limits (the data plus 10 %, at least 2°, within the world)
and equal scaling; the axes get degree ticks (30°N, 15°W) and the basemap goes under the grid: sea,
land (even-odd fill) and borders from `geodata/world.txt` (277 KB, 1422 land rings, 393 border
lines, 44 000 points). `scripts/world-outline.py` makes it from Natural Earth's public-domain 1:50m
land and country boundary GeoJSON (rounded to 0.01°, Douglas-Peucker at 0.02°: detailed enough for
one country, coarse below a few km); only rings and lines in view are drawn, and points within half a
pixel of the previous one are skipped, so a world map stays about 200 KB of SVG. Without arguments it writes
a coarse hand-drawn land outline instead, a fallback that needs no download.
`geodensityplot` sums a Gaussian of great-circle distance (σ = radius/2, cut at 1.5 radius) per
point onto a 240-column grid, transparent below 2 % of the peak, drawn at 75 % opacity in `hot_r`.
The axes marker carries `data-time="lon lat"` (or `"lon mercator"`) so the app's readout shows
latitude and longitude; zooming in the app sends map units, which `set_view` turns back into
latitude. `readgeojson` reads Points, Lines, Polygons, their Multi forms and GeometryCollections
into a struct array (Type, Lat, Lon with NaN between parts, Properties); `geoplot(S)` draws it. A
NaN in a line series now breaks the line, as in MATLAB.

`geoplot(S)` fills polygons with a `Layer::Polygons` (rings separated by NaN, even-odd so holes
stay open), drawn under the lines and points; `"ColorData"` (values or a property name) colours
them through the colormap. `fill(x, y, c)` uses the same layer on ordinary axes. Per-point
sizes and colours (`scatter(x, y, s, c)`, `geoscatter`) are a `Layer::Bubbles`: areas in
points² as MATLAB's `S`, colours as one colour, values through the colormap (with `colorbar`) or
RGB rows. Maps project both layers like series.

**GeoTIFF** (`numera-data/src/georaster.rs`). The TIFF reader gives the georeferencing tags
(ModelPixelScale and ModelTiepoint or ModelTransformation, the GeoKeyDirectory's model type,
raster type and EPSG code, GDAL's no-data text) and now also reads signed, 32-bit and 64-bit
float samples. `readgeoraster` returns the values in the file's class and a reference struct
with MATLAB's property names (`geo_cmds::RasterRef`: cells or postings, which edge row 1 is at);
`geotiffwrite` writes north-up float32 or uint8/uint16 files. `geoshow(A, R)` puts a raster
layer on a map; Web Mercator (EPSG:3857) rasters are resampled to rows even in latitude first
(`geo::from_web_mercator`), the projection's own resampling follows. `mapshow` shows other
projected rasters in their x and y.

**Tile backgrounds** (`plot/geo.rs`, `mod tiles`). `addCustomBasemap(name, "folder/{z}/{x}/{y}.png")`
registers a local Web Mercator tile pyramid (process-wide, like the file formats; web addresses
are refused, nothing is downloaded) and `Basemap::Tiles` uses it. Each drawing composes the
visible area at twice the plot's size: the zoom level is the one whose pixels are about that
size (coarser ones when tiles are missing, at most 144 tiles), and since tile x depends only on
longitude and tile y only on latitude, the columns and rows are mapped once each, through the
projection, so tiles line up on equirectangular maps too. Decoded tiles are cached; numera-core
has no image decoder, so numera-data installs one (`tiles::set_decoder`).

**Clicks from running code (`ginput`, `gtext`).** The interpreter has an optional click source
(`Interpreter::set_click_source`, `plot_clicks.rs`): given a `ClickAsk` (the whole current figure,
how many clicks or until Enter, a prompt) it returns `Click`s in data units with their panel path
and button. The kernel sets one only when the front end says it shows figures while code runs
(`eval` with `clicks: true`, which app.js sends when it polls `eval_progress`). The source puts the
figure's SVG into the live output (`eval_progress` → `click: { seq, svg, n, prompt }`) and waits,
checking the interrupt flag every 25 ms. The app shows the figure over the window
(`Figures.askClicks` in figures.js, using the same `nm-axes` marks as hover and zoom to turn a
click into data units) and answers `figure_click { seq, points }`. Like `interrupt` and
`eval_progress`, the front end answers that on its own thread (numera-app's `kernel` command and
numera-cli's web server call `numera_kernel::figure_click`), since the kernel's thread is waiting
in `ginput`. Enter sends the points so far; Esc and Stop set the interrupt flag, so the run ends
"Interrupted" with its variables kept. Request numbers keep rising across runs, so a late answer
never fits a new request. Without a click source (CLI, scripts, MCP) both functions fail at once.
`gtext` places its text with `text` in the panel clicked, which becomes the current subplot.
Values on time axes come back as datetimes or durations.
ginput and gtext refuse an animation (`movie`), whose frames carry no `nm-axes` marks; so does
the Edit plot dialog (`figure_props`, `figure_edit` in the kernel).

**Live figures (`drawnow`).** The same run with `clicks: true` also gets a figure sink
(`Interpreter::set_figure_sink`): `drawnow`, and `pause` before it waits, hand it the selected or
newest plot of the run (never reopening an older one). The kernel keeps only the newest copy in the
live output and draws it when `eval_progress` asks, on the front end's thread, so a fast loop is
not held up by drawing; the reply's `figure` is `{ number, svg }` or null. app.js shows it under
the printed text of the running cell or console entry until the reply's figures replace it.
Without a sink (CLI, scripts, MCP) `drawnow` does nothing.
When plots open in windows, the live figure and a click request (its `number` says which figure)
go to that figure's own window instead: the main window keeps polling `eval_progress`, which hands
each drawing out once, and relays both (`ui/figure-relay.js`: Tauri events in the app, a
BroadcastChannel in a browser). It opens a window for a figure that has none yet (`figure.html`
with `id` 0 and `number`); the run's result then lands in that window. The window sends
`figure_click` and, for Esc, `interrupt` itself. Its heartbeat in localStorage says it is open; a
newly opened window says hello and gets the current figure and click request again.

**Animated GIFs by appending.** `exportgraphics(f, "a.gif", "Append", true)` draws the figure as a
one-frame GIF through the existing encoder hook and splices its frame blocks in before the end of
the file (`export::append_gif`, which walks the GIF block structure), so each call costs one frame,
not the whole file. The logical screen must match: a frame of another size is refused and the file
left as it was. With no file yet it writes the new GIF (looping, 12 frames a second).

**Colorbar options.** `Figure::cbar` (`CbarStyle`) holds the side (`CbarLoc`: east, the default,
west, north, south), whether it is inside the axes (MATLAB's "east", "north", …) and optional
`Ticks` and `TickLabels` (each label stays with its tick when ticks outside the range drop out).
An inside bar takes no room: it sits 10 px in from its side (a lying one in by half its widest
label), is drawn as the opposite side so its ticks face in, on a light panel like an inside legend. `draw_axes_with` makes room on that side (70 px beside, 40 px above or under, 18
more with a label). `field::colorbar` draws upright or lying bars, with the ticks on the side away
from the plot. 3-D plots keep the bar on the right but use the ticks and labels. The style carries
over `hold on`.

**Colorbar handles.** `c = colorbar` gives a `ColorBar` object (`plot_cbar.rs`) holding the
figure number and subplot cell. An `Object` cannot reach the figures, so the interpreter asks
`plot_cbar` first where it reads `h.Name`, indexes `h.Name(…)` and assigns `h.Name = v` (also
`h.Label.String = v`) on a handle. Reading looks at the figure as it is (`Figure::colorbar_now`:
the range and ticks as drawn); setting calls `colorbar` with the matching option in that figure and
subplot, which become the current ones as with `set(h, …)`, so the checks are the same. `get` and
`set` take the handle too. Properties: Location, Ticks, TickLabels, Label (a struct with String),
Limits (as `clim`), Visible.

**Categorical data.** `histogram(C)` of a categorical array (data/categorical.rs, read through
`categorical::of` and left unchanged) counts each category and draws bars at 1…k with the names as
x tick labels, in category order. It takes a subset or order of categories, `DisplayOrder` by count,
and normalisation by count, probability or percentage; undefined values are not counted.
`bar(C, y)` maps C to the positions of its categories in category order (only those that occur;
each once) and labels them.
`plot` and `scatter` take a categorical x (first) or y (second; `plot(C)` alone is y): its category
numbers 1…n (undefined values a gap), all category names as tick labels and limits half a step past
the ends unless given. The hover pick reports the tick label at the point it found (`Pick::xname`,
`yname`), which the readout shows in place of the number, so categorical bars read by name.

**Common options: each works or is refused.** Every plot function was checked with Color,
LineWidth, LineStyle, Marker, MarkerSize, FaceColor, FaceAlpha, EdgeColor and DisplayName
(`tests/plot_options.rs`, table in the plots hand-over note). An option a function cannot draw is
refused with a hint (`refuse_options` in plot_cmds.rs), never silently dropped. Layers (quiver,
error bars, histogram bins, boxes, polygons, contour fields) keep a `Style` in
`Figure::layer_styles`; a builder pushes its layer *before* `apply_options`, so `set_colors` and
`style_all` (which now reaches layer styles too) find it, and `marks::draw` / `field::draw` take
the whole layer style: width and dash for arrows, lines and outlines, marker and size for error
bars. `Style::edge` is EdgeColor for bars and bins (`face_option` handles FaceColor, FaceAlpha,
EdgeColor). Surfaces keep `Surface::edge` ("none" or a colour), `edge_width` and a grid `fill`
(FaceColor); `surf(X, Y, Z, C)` / `surf(Z, C)` put C in `cdata` (laid out as `z`), which colours
the faces and sets the colour scale. `h.Prop` and `h.Prop = v` on a line handle (a number from
`plot`, `quiver`, …) go through `plot_handles::get`/`set`, as `get(h, "Prop")` does.
`quiver` returns handles and takes a line spec and `AutoScale`.

**Plot windows.** A click request in `eval_progress` carries the figure's `number`, as the live
figure does, so a front end with plot windows can show both in that figure's window (the UI
session owns that side).

Not done yet: `wgpu` 3-D with lighting, colorbar handle properties beyond the six above (Direction, FontSize), multi-page TIFF, `imread` of CMYK/JPEG-in-TIFF; maps: MBTiles files, compressed or rotated GeoTIFFs beyond what the TIFF reader takes.

---

## 7. Big data (`numera-data`)

- Table type backed by Apache Arrow; queries via [Polars](https://pola.rs) (lazy, multi-threaded,
  out-of-core streaming).
- Readers: CSV, Parquet, Arrow IPC, HDF5, MATLAB `.mat` (v5/v7.3), Excel.
- `T = readtable("data.parquet"); T |> where(T.speed > 3) |> groupby("id") |> mean`.
- Memory-mapped numeric arrays for files larger than RAM.

**Status (phase 3).** Tables are `Value::Table` (`numera_core::data::Table`): named columns
that hold numbers (`f64`, NaN for missing) or text. They live in numera-core, not in a separate
crate, because the language uses them directly (`T.col`, `T.col = v`, `T(mask, cols)`, plotting
from columns) and CSV needs no dependencies. Builtins: `readtable`/`writetable` (CSV and TSV,
quoted fields, delimiter auto-detection), `table`, `array2table`, `table2array`, `head`, `tail`,
`size`/`height`/`width`, `colnames`, `summary`, `sortrows`, `matches` (text filters),
`groupsummary` (mean, sum, min, max, median, std, var, range, count), `innerjoin`, `join` (left
join), `removevars`. Plot builtins accept `plot(T, "x", "y")`, and text columns become labelled
categories (`bar(T, "city", "pop")`, `boxplot(T, "v", "group")`, `heatmap(T, "a", "b")`).

**Parquet and Arrow IPC** are in the `numera-data` crate, which plugs a reader and a writer
into numera-core's format registry (`data::register_format`); `readtable`/`writetable` pick
them by extension (`.parquet`, `.arrow`, `.feather`, `.ipc`). Numeric, boolean and decimal
columns become numbers (null → NaN), text stays text (null → empty), Date32/Date64/Timestamp
become datetime columns (time zones converted to UTC) and Duration/Time32/Time64 duration
columns; other types are read as their text form. Tables are written as Float64, Utf8,
Timestamp(µs) and Duration(µs) columns, Parquet with zstd. Snappy, zstd, LZ4 and gzip Parquet files and LZ4/zstd Feather
files are read. The CLI, the kernel (app) and the MCP server register it.

**Files larger than memory** (`numera-data/src/lazy.rs`). `parquetinfo` reads only the footer.
`parquetread` passes the selected columns to the Parquet reader as a projection (only those
column chunks are read) and with `"RowFilter", @(T) …` reads batches of 100 000 rows, calls the
filter on each and keeps the matching rows. `scantable(file, fn)` streams a CSV (line by line,
a record ending where its quotes balance, each chunk parsed by the ordinary CSV parser) or a
Parquet file and stacks `fn`'s results. Chunks of one CSV file can disagree on a column's type
(numbers first, text later); appending turns both into text, and an all-missing chunk takes
the other's kind. On a 2-million-row, 53 MB CSV a filter peaks at 138 MB against 764 MB for
`readtable`.

**Lazy tables** (`numera-data/src/lazytable.rs`). `lazytable(file)` holds a file and a list of
steps (`where`, `select`, `head`, `tail`, `sortrows`, `groupsummary`, and `join`/`innerjoin`
with a table in memory); each step returns a new lazy table and reads nothing. Indexing adds
steps too: core's `Object::index` hook hands an argument that uses the variable itself to the
object as a function of it, so `L(L.x > 1, ["a" "b"])` becomes `where(L, @(L) L.x > 1)` then
a `select`, and `L(1:n, :)` a `head`. `gather` plans, then runs the steps chunk by chunk on the
reader above:
- *Columns*: walking back from the result, each step adds what it needs. A row filter's body
  is looked into: if the parameter `T` appears only as `T.name`, those are its columns;
  otherwise it needs every column. Parquet reads only the needed columns (a projection); CSV
  cuts each line down to the needed fields (a quote-aware scan) before the parser sees it, so
  the other fields are never parsed (one column of eleven: 3.4× faster than parsing all).
- *Row groups*: from filters before any `head`, `tail` or `groupsummary` (selections, sorts
  and joins in between are fine; after a join only columns that still hold the file's values
  count, not joined ones of the same name), the comparisons of a column
  with a constant joined by `&` (`T.x > 5`, `lim >= T.x` with `lim` captured, `T.s == "a"`)
  are checked against each Parquet row group's minimum and maximum (numbers and text, not
  dates or unsigned 32/64-bit columns, whose stored order differs); groups that cannot match
  are not read. The whole filter still runs on what is read.
- *Rows*: filters and joins run on each chunk as it is read; a full `head` stops the reading.
- *Groups*: `groupsummary` keeps running count, sum, mean and M2 (Welford), min and max per
  group and data column (and the values for `median`), merged chunk by chunk; the result is
  sorted by the group keys like the in-memory `groupsummary`.
- *Sorts and tails*: `sortrows` then `head(n)` keeps the first n rows in sorted order (the
  kept rows and each new chunk are stably sorted and cut to n, which equals sorting the whole
  file); `tail(n)` keeps the last n rows, and with only selections before it on a Parquet file
  reads only the last row groups that hold n rows.
`groupsummary`, `sortrows` and `tail` need every row: the steps after the first of them run
in memory on what was kept. A joined table's column units go with its columns.
`explain(L)` prints the steps and the plan. The lazy table is a `Handle::Object`: core's
extension point for value types defined in other crates (a trait with class, display and
properties; builtins find their type with `object_ref`).

It uses the `arrow` and `parquet` crates rather than Polars. Both build cleanly; measured on
the same machine, a fresh build of Polars with just `parquet`, `ipc` and the data types needs
350 crates, 35 s and 4.2 GB of `target/`, against 95 crates, 17 s and 1 GB for arrow-rs. Numera
only needs file I/O here (its own `Table` sorts, groups and joins), so Polars' query engine
would be weight without use. If lazy or out-of-core queries come, Polars can be added behind
a feature in this crate, reading into the same `Table`.

**String arrays** (`numera_core::strings`, `Value::Strs`): `["a" "b"]` makes a string array
when an element is a double-quoted literal or a string array (MATLAB's rule); a 1×1 one is a
plain string, and single-quoted pieces still concatenate as characters (`['ab' 'cd']`).
Indexing, assignment (`s(4) = "d"` grows it), transpose, `for`, `==`/`~=` (whole strings, with
broadcasting) and `+` (join), `string`, `strings`, `isstring`, `strcat`, `upper`, `lower`,
`strtrim`, `strlength`, `contains` (+ `"IgnoreCase"`), `startsWith`, `endsWith`,
`replace`/`strrep`, `split`/`strsplit`, `join`/`strjoin`, `str2double`. Text table columns read
as string arrays (`T(T.city == "Oslo", :)`, `contains(T.name, "an")`) and string arrays assign
as text columns; `legend` and plot labels accept them.

**Dates and durations** (`numera_core::time`, `Value::Time`): a `TimeArray` is a matrix of
seconds tagged datetime (since 1970-01-01, no time zone: text with `Z` or `+02:00` is converted
to UTC) or duration; NaN is NaT. Calendar conversion uses Howard Hinnant's day-count
algorithms (proleptic Gregorian, no table of months). `datetime` parses ISO 8601 and
`01-Mar-2024`, takes `"InputFormat"` (`dd/MM/yy HH:mm`…), parts (`datetime(y, m, d, h, mi, s)`,
days and months roll over) or `"ConvertFrom"` (posixtime, datenum, excel, yyyymmdd); `duration`,
`seconds`…`years` both make and measure durations. Arithmetic follows MATLAB: t2 − t1 is a
duration, t ± duration and t + number (days) a datetime, duration × number, duration /
duration a number, and comparisons accept date text (`t > "2024-01-01"`). Parts with
`year`…`second`, `weekday`; `datestr`, `dateshift`, `posixtime`, `datenum`, `exceltime`,
`isdatetime`, `isduration`, `isnat`, `NaT`. `sort`, `min`, `max`, `mean`, `median`, `diff`,
`sum`, `cumsum`, `unique`, `linspace`… keep the type by running on the seconds. Indexing,
assignment (growing fills with NaT), concatenation, `for` and display work as for matrices.
Tables have a `Column::Time`: CSV columns of ISO dates or `hh:mm:ss` are detected, sorting,
grouping, joins and `summary` handle them, and CSV/Parquet/Arrow/Excel write them back.

**Excel and MAT files** (`numera_data::xlsx`, `numera_data::mat`) plug into the same
registry. `.xlsx` is read and written with `zip` and `quick-xml` (both already in the build)
rather than `calamine` + `rust_xlsxwriter`, since a table needs cell values only: the first
sheet or `readtable(f, "Sheet", name|number)` (registered formats receive `readtable`'s
options), the first non-empty row as header, shared, inline and rich strings, cached formula
values, booleans, and number formats that show dates (built-in ids and custom codes) or
elapsed time (`[h]:mm:ss`) become datetime/duration columns; the 1904 date system is
honoured. Writing makes one sheet with a frozen bold header and date/time formats. MAT
v5 (compressed or not, either byte order) is read and written by hand with `flate2`:
numeric classes, logical, char (one row → string, more → string array), cell arrays of text
(string arrays) and 1×1 structs of equal-length columns (tables); sparse, complex, N-D arrays,
objects (MATLAB `string`, `datetime`, `table`) are skipped with a note. Datetimes are
written as datenums (clock times for zoned ones) and durations as seconds. Checked against `scipy.io` in both directions. `save`/`load` use a second registry of
variable formats (`data::register_var_format`); `readtable` on a `.mat` takes a struct
variable or the vectors of the most common length, and `writetable` writes one variable per
column.

**HDF5 and MAT v7.3** (`numera-data/src/hdf5.rs`) are read and written by hand too, with no
HDF5 library or new crate. The reader handles superblocks v0–v3, object headers v1/v2 with
continuations, symbol-table groups (B-tree v1 + local heap) and compact link groups,
compact/contiguous/chunked layouts (B-tree v1 chunk index, and the v4 single-chunk and
implicit indexes) with deflate, shuffle and Fletcher-32, and integer, float, fixed and
variable-length string (global heap), complex compound and object-reference types. On top
sit MATLAB's v7.3 conventions: dims reversed, `MATLAB_class`, UTF-16 `char`, uint8 logicals,
`MATLAB_empty`, cells as references into `/#refs#`, structs as groups (field order from
`MATLAB_fields`), struct arrays, and sparse matrices (made dense). Structs of equal-length
columns come back as tables, cells of text as string arrays, other cells as cells. Files
without `MATLAB_class` (h5py) are read by datatype with dims reversed like `h5read`; groups
become structs. Dense groups (fractal heaps), the fixed/extensible-array and B-tree v2 chunk
indexes and other filters (szip, blosc…) give a friendly error. `load` picks HDF5 by its
signature (at 0 or after a 512…4096-byte user block), so `.mat` of any version and `.h5`
work. `save(file, "-v7.3")` and `save("x.h5")` write superblock v0, v1 object headers,
symbol-table groups and contiguous datasets laid out like MATLAB's own files (plus a
`MATLAB_fields` global heap), after the 512-byte MAT header for `.mat`; they also keep
complex numbers, cells and structs, which v5 skips. Checked against a file written by
MATLAB 7.4 (scipy's `testhdf5_7.4_GLNX86.mat`, when scipy is installed) and a hand-built
chunked, shuffled and deflated dataset; no HDF5 library was at hand to read the written
files back, so MATLAB/h5py opening them is still unverified. The reader treats every file as
untrusted (review CR-4): addresses and lengths are read with checked slicing, an object reached
twice (shared children) is read once (memo per address, with a budget of visits), dataset sizes
are capped by the file's length and the array limit below, and zlib output is bounded. A test
reads 4,000 randomly damaged files without a panic.

**Time zones** (`numera-core/src/tz.rs`): a datetime may carry a zone, an IANA name read
from the system's TZif files (`/usr/share/zoneinfo` or `$TZDIR`, with the POSIX footer
rule for later years), a fixed offset or `"local"`. Its seconds are then UTC instants; the
zone gives the clock time shown, the parts (`hour`, `day`…), `dateshift` and `datestr`
(`z`, `Z`/`xxx` tokens). `t.TimeZone = z` converts, `""` drops the zone and keeps the clock
time; giving an unzoned datetime a zone keeps its clock time. Local times skipped by a DST
change move forward by the gap; repeated ones are the first. Zoned and unzoned datetimes do
not mix. `tzoffset` and `timezones` list offsets and names. Plots, table columns and MAT
files use the clock time. Windows has no TZif files: there the zones come from the ICU
library Windows ships (`icu.dll`, Windows 10 1903 and later; `tz/icu.rs`), loaded at run
time with no crate and no bundled data. Each change of offset from 1800 to 2400 is read
into the same transition list a TZif file gives. Names ICU does not know are an error,
never GMT. ICU has abbreviations only for the present rules (`CET`, `EDT`), and gives the
numeric form elsewhere (`+0530`). With neither source, named zones give an error with a
hint to use an offset. `NUMERA_TZ_SOURCE=icu` (or `none`) tests those paths on other
systems, and a unit test checks ICU against the TZif files on macOS.

Not done (checked against the code in round 12, updated in round 14): `.xls`/`.ods` files
(they give an error with a hint to save as `.xlsx` or CSV); out-of-core computation beyond
reading (lazy tables and `scantable` read in parts, but there are no tall arrays);
missing
strings in concatenation, files and tables (`missing` and `ismissing` exist; the language
session is on this). Done since this line was written: lazy queries, zones in table columns,
calendar durations (`calmonths`, `caldays`, …, also as table columns, with `between` and
`caldiff`), categorical arrays (concatenation; Parquet, Arrow, MAT and CSV), regular
expressions, string arrays in cells and structs.

---

## 8. Block-diagram simulation (`numera-sim`)

### 8.1 Model
- A model is a graph of **blocks** with typed **ports** and **connections**, plus subsystems,
  stored as `.nsim` (JSON inside). Files of the older `.nmodel.json` name still open
  everywhere (editor, CLI, `simulate`); the editor saves them under `.nsim`.
- Block library: sources (Constant, Step, Ramp, Sine, Pulse, FromData), math (Gain, Sum,
  Product, Function), continuous (Integrator, TransferFn, StateSpace, PID, Delay),
  discrete (UnitDelay, ZOH, DiscreteTF, DiscretePID), nonlinear (Saturation, DeadZone,
  RateLimiter, Relay, Lookup1D/2D), logic and state machines, sinks (Scope, ToWorkspace),
  and **user blocks written in Numera script**.

### 8.1a Block libraries (`library.rs`)
- A **library block** is a masked subsystem: a model document with a `mask` (title, icon text or
  SVG path data, description, parameters with defaults) and optional `init` code. A library is a
  folder of `<name>.nblock` files with an optional `library.json` manifest, or one `<id>.nlib` file
  holding the blocks; its id is the folder or file name. The format is documented in
  `crates/numera-sim/src/library.rs`.
- Libraries are searched in `blocks/` next to the model, the user library folder (default
  `~/Numera/blocks`, kept with extra folders in `libraries.json` in the configuration folder) and
  `NUMERA_BLOCKS_PATH`; the first library with an id wins.
- An instance (`"type": "library_block"`) names `library` and `block`, holds its `params` and a
  `copy` of the definition. **Link and copy**: when the library is found its definition replaces the
  copy (on open, check, simulate, codegen); when it is missing the copy runs and a warning says so;
  only an instance with neither is an error. Models stay shareable without their libraries, and
  libraries stay self-contained: inner parameters see only the mask parameters and `init` values
  (a workspace of their own), not the model's workspace.
- `prepare_model` links instances, evaluates their parameters in the model's workspace, and
  expands each into a plain subsystem, so the engine, linearization and code generation need no
  special case (inner ids `inst__block`). A block file opens, simulates (parameters at their
  defaults) and saves in the editor like a model; `file.nlib#block` addresses a block in a `.nlib`.
- **Typed parameters** (`library::ParamSpec`): `type` number/integer/boolean/choice, `min`, `max`,
  `unit`. `normalize` checks a definition's literal defaults; `prepare_model` checks every value
  after evaluating it (expressions included) and names the instance and parameter. The editor
  draws lists for booleans and choices and checks literal values as they are typed.
- **Versions**: `mask.version` and `mask.changes` (`{version, note}`); an instance records
  `version`, and `link` warns with the notes since an instance's version (the editor's *Mark as
  reviewed* updates it). **Locked** libraries (`"locked": true` in the manifest) refuse
  `save_block` and `write_document`; `open_model` returns `locked` so the editor says so. A
  **broken link** (`"linked": false`) keeps the instance's own `copy`: `link` leaves it alone, and
  the editor's subsystem navigation walks into `copy` (`kidOf`), so it is edited in place.
- `unknown_keys` checks instances (their keys, `params` against the mask, the blocks of the copy)
  and physical components (keys against the component's parameters).

### 8.2 Compilation and solving
1. Flatten subsystems (inner ids become `sub__block`; a subsystem's inports and outports become
   unit pass-throughs), resolve ports, check sample times.
2. Sort blocks by direct feedthrough (topological order); report algebraic loops clearly.
3. Gather continuous states into one vector `x` (`ẋ = f(t, x)`), discrete states into `xd`,
   and give every discontinuous block a *mode* and zero-crossing functions.
4. Solvers (`engine.rs`, steppers in `ode.rs`):
   - **Euler, RK4** — fixed step `dt`; the reference semantics for code generation.
   - **Dormand–Prince 4(5)** (`dopri45`) — adaptive, weighted RMS error control with
     `rtol`/`atol`, FSAL, 4th-order dense output.
   - **Rosenbrock 2(3)** (`rosenbrock`) — the L-stable W-method of Shampine & Reichelt (MATLAB's
     `ode23s`) for stiff systems at loose tolerances; forward-difference Jacobian, linear solves
     with faer's LU.
   - **Rodas4** (`rodas4`) — Hairer & Wanner's 6-stage, 4th-order, stiffly accurate L-stable
     Rosenbrock method with a 3rd-order embedded estimate and dense output, for stiff systems at
     tight tolerances (Robertson at rtol 1e-8: ~15× fewer steps than `rosenbrock`). It needs an
     accurate Jacobian, so it uses central differences. Like all Rosenbrock methods it loses order
     on Prothero–Robinson-type problems (stiff decay towards a time-dependent forcing): it is
     still accurate there, just with more steps than its order suggests.
   - **Zero crossings** — saturation, dead zone, switch, relay (with hysteresis), backlash,
     quantizer, sign, abs, min/max, relational and logic operators, lookup-table segments, step,
     pulse edges and integrator reset keep their mode frozen during an adaptive step. When a
     zero-crossing function changes sign, the crossing is located by bisection on the dense
     output, the step is cut there, modes are updated, resets applied, and both sides of the jump
     are recorded. Zero-crossing functions are also checked at each step's midpoint, so a signal
     that crosses a threshold and comes back within one step is caught; models without
     continuous states take steps of at most `dt`.
   - **Lookup tables** — each axis is divided into *regions* (for linear interpolation the
     intervals between breakpoints; for `nearest` the midpoints; for `previous` the breakpoints;
     with `extrap: clip` the ends are regions of their own). The region is a block mode, so a
     kink in the table is an event and the solver never steps across it with a stale segment.
     1-D tables interpolate within the region; 2-D tables are bilinear.
   - **Multirate discrete blocks** — unit delay, discrete integrator, zero-order hold and
     discrete transfer function each have a sample time `ts` (default `dt`). At a hit the block
     computes its output (with feedthrough for ZOH and biproper discrete TFs), holds it until the
     next hit, then updates its state. Adaptive solvers land exactly on every hit; fixed-step
     solvers need `ts` to be a whole multiple of `dt`.
   - **Dense-output accuracy** — the Rosenbrock interpolants are of lower order (2 for
     `rosenbrock`, 3 for `rodas4`) than the steps, so long steps would make output points and
     located events between steps inaccurate. After each step the interpolant is compared at
     the midpoint with the cubic Hermite interpolant through both ends; if they differ by more
     than the tolerance, the step is rejected and an automatic step-size cap is set, which
     relaxes by 1.2× per step while the difference stays below 0.3 of the tolerance. (A plain
     extra term in the error estimate made the controller oscillate: the interpolation error
     can grow by 100× when the step doubles.) Dormand–Prince's 4th-order interpolant needs no cap.
5. Results: the `dt` output grid (plus event times), events and solver statistics.

**Vector signals.** Every output port carries a signal with a *width*, inferred by a fixpoint
over the blocks (sources take the width of their parameters, element-wise blocks the widest
input, mux the sum and demux the split; a feedback loop is broken at the first state block,
which takes the width of its `x0`), then checked: inputs of an element-wise block must have the
same width or width 1 (scalars and scalar parameters broadcast). The signal vector `y` is flat;
each block's modes and zero crossings are per element. State space is MIMO (`b` n×m, `c` p×n,
`d` p×m). Scopes and the CLI show elements as `id[k]` (1-based).

**Live scopes.** `simulate_observed` calls an observer after each recorded output point; it can
stop the run. The kernel runs a simulation on a background thread (`simulate_model_start`),
keeps a snapshot updated every 100 ms, and `simulate_model_poll` returns the scope figures
rendered from it (x axis fixed at 0..`t_end`, at most 1500 points per trace) until the final
result is ready; `simulate_model_stop` stops the run.

Tests (`crates/numera-sim/tests/solvers.rs`, `blocks.rs`) check each solver against analytic or reference
solutions: harmonic oscillator, tolerance scaling, a stiff linear problem with exact solution
`cos t`, the Robertson chemical kinetics problem (Rodas4 to 1e-8 relative against the reference),
Rodas4's 4th-order convergence and dense output (`ode.rs`), a bouncing ball (impact times), saturation /
relay / switch event times, multirate discrete blocks and subsystem flattening; every
memoryless nonlinear block against its formula with all five solvers, pulse event times, rate
limiter, backlash, vector integrators, MIMO state space against separate transfer functions and
the width error messages.

**Workspace parameters.** Any parameter (and `t_end`, `dt`, …) may be a Numera expression
instead of a number, e.g. `"k": "2*Kp"` or `"data": "D(:, [1 3])"`. Before compiling,
`prepare_model` evaluates every string value — except identifiers and option names (`id`,
`type`, `solver`, `interp`, `op`, `code`, …) — in an interpreter: the app's workspace when the
kernel runs the model (so variables defined in the notebook or console are visible), otherwise
a fresh one. A model's `init` code runs there first. Saved files keep the expressions.

**Data sources.** `from_workspace` (`data`: rows `t u1 u2 …`, a matrix or a workspace
expression) and `from_file` (a CSV file, relative to the model file; header line allowed) play
a table over time with `linear`, `previous` or `nearest` interpolation and `clip`/`hold`/`linear`
extrapolation. They reuse the 1-D lookup machinery: the time segment is a mode with zero
crossings on `t`, so adaptive solvers stop at every breakpoint. In C the columns are
`static const` arrays.

**Script blocks.** `script` runs Numera code: named `inputs` and `outputs`, `params`
(numbers, vectors or expressions) and, for a sampled block (`ts`), `state` variables kept
between samples. The code becomes one Numera function `[outs…, state…] = f(ins…, state…,
params…, t)` defined once per run in the simulation thread's own interpreter (the
`Interpreter` is not `Send`; it lives in the run state). Without `ts` it is evaluated at every
solver stage like a memoryless block; with `ts` it executes at sample hits and holds its outputs.
Outputs may be vectors (`output_widths`). Errors in the code stop the run with the block's name.

**State machines.** `chart` is a Stateflow-like block, executed at its sample time `ts`
(default `dt`): named inputs, outputs and local `variables`, `params`, input `events` (each an
extra input port with a `rising`/`falling`/`either` trigger), `states` with `entry`, `during`
and `exit` actions, and `transitions` (`from`, `to`, optional `event`, `guard`, `after: T`,
`every: T`, `action`). Semantics, per execution: the first execution enters the initial state
(its entry action). Later, the transitions leaving the active state are tried in list order;
one is enabled when its event fired since the last execution, `after` time has elapsed in the
state, the `every` period has come round, its event has come `count` times (if given:
`after(n, E)`; the counter, kept with the `every` counters, counts the event while the state
is active and restarts when the state is entered), and its guard holds. A guard of a segment
leaving a state, the state's own actions and its flow may use `duration(C)`, the time the condition C has held in that state: each one
becomes a hidden chart variable with the time C became true (`Inf` while it does not hold) and
the guard reads `max(0, t - start)`. Entering the state sets the start to its entry time, and
each execution of the state first updates it (kept while C holds, `t` when C starts to hold,
`Inf` when it does not), so the clock counts from the entry if C holds at the next execution
(`ChartInfo::pre`, the same code in simulation and C). In an exact chart each condition is also
a trigger (`Trigger::Duration`, either edge, while the state is active), so the clock starts at
the instant C starts to hold, and entering sets the start only if C holds then. On a segment
leaving a junction it measures in the state the paths through the junction leave, or the
closest state that contains all of them (refused when that is the chart itself, and on default
paths, which run at entry). Taking it runs exit, action,
entry and resets the state's timers; a self-transition with `every` is *internal* (only the
action runs, the state is not re-entered). If none is enabled, the `during` action runs, then the state's `flow` if it has one (a flow with
`"when": "entry"` or `"exit"` runs after that action instead): junctions and
segments drawn inside the state, run as a graphical function's are (from the start junction, the
first segment whose guard holds, loops allowed, at most 100 000 junctions per run), but with the
state's actions' rights: they change outputs and variables and send events. It is compiled to
Numera code (`ChartInfo::flows`, a bounded `while` over hidden variables `nm__f*`), the same in
simulation and C; the simulator reports a flow that did not end. The
active state is part of the discrete state, so charts are deterministic and identical in
simulation and C. `state_output: true` adds an output with the active state's 1-based number.
Actions and guards are Numera code; the action functions are compiled once like script blocks.

*Hierarchy* (`chart.rs`). A state may have a `parent`; the substates of a state (and the
top-level states, with the chart's `parallel`) are exclusive — one active, entered at
`initial` (default the first) — or `parallel`, all active and executed in list order.
Executing a state: its outgoing transitions first (in order); if one fires it is taken,
otherwise the state's `during` action runs and then its active substates. A transition
leaves the source and enters the target below their closest common parent (the deepest
proper ancestor of both, so a self-transition exits and re-enters): the states it leaves are
exited innermost first (parallel ones in reverse order), then its action, then the target's
ancestors below that parent are entered outermost first (with the other regions of a
parallel ancestor in their default states), then the target's default substates. A
`history` junction (`shallow` / `deep`) on a state remembers the substate it left and enters
it again instead of the default (deep: at every level below). A transition between parallel
states (or states inside them) leaves their parallel parent and enters it again, as in SCXML:
its regions are exited (the last listed first), the action runs, and the parent is entered
with the target's region on the way to the target and the others in their default states;
between parallel top-level states, all top-level states are left and entered so (`Tr::whole`).
The regions of a parallel state not yet executed in that pass then do not execute (a flag
per parallel state and pass, `left` in the simulator and `nm_l<k>` in C). Every state has an active flag and an entry time in the chart state,
every state with substates a history slot.

*Events.* Input events (ports) trigger on `rising`/`falling`/`either` edges or `count` (an
input counting events: each increase is one event). `send(name)` in an action (rewritten to
an increment of a hidden counter variable) sends a `local` event — queued and processed after
the current pass, in the same execution, as another pass where only that event is present
(at most 64 per execution; more is an error in the simulator and stops in C) — or an `output`
event, an output port counting the events sent. A chart whose `count` input changes executes
at once, outside its sample hits, so an event sent by another chart (earlier in the
evaluation order) is taken in the same step.

*Exact triggers* (`exact: true`). The chart's edge input events, the guards of transitions
without an event (as ±1 while the source is active) and their `after`/`every` times
(`t − (entry + T)`) become zero-crossing functions of the solver. Adaptive solvers locate the
crossing by bisection and execute the chart at that instant (an extra sample hit, with the
located events present, committed at once); fixed-step solvers and the generated C execute it
at the step after the crossing (trigger values kept from the previous step, after its
update). Executions at sample hits then see no sampled edge events.

*Junctions* (`junctions`). A transition may lead from a state to a connective junction, and
segments leave junctions for states or other junctions. `ChartInfo::new` expands every path
from a state through junctions to a state into one transition (`Tr`), depth first in the
order the segments are listed: its guards are all the segment guards (each evaluated only
when the ones before it hold, NaN as false), its action the segment actions in order, and it
is taken only as a whole, so a junction with `[x > 0]`, `[x < 0]` and an unguarded segment is
an if / elseif / else, and a path that dead-ends falls back to the next segment (backtracking
without side effects, since guards do not change data). Only the segment leaving the state
can have an event, `after` or `every`. Loops through junctions, junctions with nothing
leaving them and more than 1000 paths are errors. Messages name the path (`transitions 1, 3
(Idle → j1 → Pos)`). A state's (or the chart's) `initial` may name a junction, a *default
transition* into it: entering the state by default (not through history), the paths from the
junction to its substates (`ChartInfo::defaults`, `DefaultPath`) are tried in order, the first
whose guards hold runs its actions and its substate is entered. The last path must have no
guard, so a substate is always entered (paths after it are never tried); a path to a state
that is not a substate, and a default junction of a parallel state, are errors. In C the
paths are an if / else chain at each place the state is entered.

*Graphical functions* (`functions`). A function is a flow graph of its own junctions and
segments with `inputs`, `outputs` and a `start` junction: from the start, at each junction
the first segment whose guard holds is taken and its action runs; the function returns at a
junction where none is (loops are allowed, at most 100 000 junctions per call: an error in
the simulator, a stop in C). Its code sees its inputs, outputs and own variables
and the chart's parameters, and reads (never changes) the chart's inputs, outputs and
variables, vectors too, and the time `t`; its inputs and outputs are vectors where its
`sizes` give a width (checked when called; in C a vector input is a `const real_t *`, a
vector output, the first too, is written through a pointer at the end, so `q = f(q)` is
safe; inside a vector expression, such as `q = 0.5 * f(q) + 1`, element k is
`<name>_e(…, k)`, a `static inline` wrapper that calls the function and returns that element,
which gives the simulator's values because functions do not change the chart's data); it calls only the functions listed before it. Calls in the chart's
code are rewritten to hidden names unique per chart (`nm__fn<k>_<name>`), so two charts may
both have a `clamp`, and get the chart data the function reads (itself or through the
functions it calls) as hidden first arguments (`GFn::reads`; in C `const` scalars and
`const real_t *` arrays). Renaming a function in the editor renames its calls. In the simulator a function is a Numera function looping over
its junctions; in C a `static real_t` function returning the first output and writing the
others through pointers, emitted only when something calls it.

*Vector data.* Inputs and outputs with a width in `sizes` (`"sizes": {"u": 3}`; a scalar
signal also drives a vector input) and variables and parameters with vector values are
vectors: the chart state holds their elements one after the other, and the code sees column
vectors. In C they are arrays: the translator (`script.rs`) handles `x(k)` and `x(end)`,
`x(:) = e`, `x = e` element by element (scalars apply to every element; matrix products of
two vectors are refused), `x = [a b c]`, and `sum`, `numel`, `length`, `min`, `max` of one
vector. An index outside the vector stops the simulation with an error; C clamps it.

*Animation.* `SimResult::charts` records the active states of every chart at each output time
they change (`{states, t, active}`); the kernel passes it with the results and with each poll
of a running simulation.

The C of a chart (`emit_c`) unrolls the state tree: the code for executing, exiting and
entering each state is generated once per place it is needed, with run-time tests only for
which substate is active and for history; the local-event queue is a fixed array of 64.
`emit_c_triggers` gives the trigger values of an exact chart, compared in `step()` with those
of the previous step. Tests: `tests/charts.rs` (entry/exit order, shallow and deep history,
parallel regions with local events, events between charts with two per step, exact triggers
with adaptive and fixed-step solvers against the sampled times, the traffic-light example,
structural errors, junction paths with backtracking, graphical functions with branches,
loops and two outputs, vector data) and every chart model compared with its generated C in
`tests/sil.rs`.

**Numera → C.** Script and chart code is translated to C by a small translator
(`script.rs`): scalar arithmetic, comparisons and logic, `if`/`elseif`/`else`, `for` over a
range, `while`, `break`/`continue`, and the elementwise math functions (`sin`, `exp`,
`sqrt`, `abs`, `floor`, `round`, `mod`, `rem`, `min`, `max`, `sign`, `atan2`, …) with Numera's
semantics (`mod(a,0) = a`, NaN-ignoring `min`/`max`), plus a chart's vector data and graphical
functions (above). Code outside that subset (matrices, vectors in script blocks, other
function calls) still simulates but is refused by `codegen` with the block and construct
named. Tests: `tests/user_blocks.rs` (expressions, data blocks, CSV files, script
blocks with every solver, sampled state, chart transitions with guards, timers and events,
error messages) and the generated C compared against the simulation in `tests/sil.rs`.

**Transport delay.** `transport_delay` (`delay`, `initial`) gives y(t) = u(t − delay). The
simulator keeps a history of the input at major time points (and at the output grid inside
adaptive steps) and interpolates it linearly; adaptive steps are at most the shortest delay and
fixed-step solvers need delay ≥ dt. The generated C keeps a ring buffer of the last
⌈delay/dt⌉ + 2 samples and interpolates the same way (checked against the simulator).

**Robustness (fixes from the 0.5.0 review).** Adaptive solvers take at most `t_end/50` per step
and, when there are zero crossings to watch, at most 1/8 of the period of every sine source; a
step looks for crossings at a quarter, half and three quarters of it. Fixed-step runs stop with an
error that names the block whose state became NaN or infinite, check Stop at every step, and
refuse more than 50 million steps; a physical network that cannot be solved at a major step (its
damped Newton iteration ends when the residual stays NaN) is an error. `Compiled::new` checks port
counts (1 to 10000) and pulse periods. The generated C keeps time in `double` also with
`REAL_T=float` (also the breakpoints of lookup tables and the derivative's memory), counts pulse edges with the simulator's rule (`sources.rs` holds the step, ramp,
sine and pulse computations and their C side by side, `lookup.rs` the lookup tables and
`rate.rs` the rate limiter, `timing.rs` the sample hits (fixed and variable step), the delay
reads and the bounds of variable delays, each checked bit for bit against its C; the
simulator's delays read their history with `timing::read_history`, the C's arithmetic on a
fixed-step run and the same rules on a variable-step one; the C keeps the index of the newest
sample stored, `TDN`, so a delay of a step or less reads that sample, as the simulator does,
and not an old one from the buffer), and has one **fault state**: a state or
output that is not finite, a singular ROS2 solve or a failed Newton solve sets `<model>_fault` and
stops the steps; board programs then call `board_safe_outputs()` (weak, so user code can replace
it) and report the code over live tuning (`f` message). Live tuning refuses a value that would put
a block's limits out of order (saturation, dead zone, relay). Names: the model's name is escaped in
C comments, a name such as `main` or `math` gets `_model` added, and C keywords cannot name
inports or outports. `.nsim` files carry `format_version` (1); a newer one is refused, and unknown
keys are reported by `unknown_keys` (open in the editor, `numera sim`, `numera codegen`). Tests:
`numera-sim/tests/review.rs` and the review section of `tests/sil.rs` (a 1-hour float-against-double
run, seeded random parameters per block, the fault codes); CI sets `NUMERA_REQUIRE_CC=1` so the C
comparisons cannot skip silently on Linux and macOS.

### 8.2a Linearization (`linearize.rs`)
- **Operating points** (`OpPoint`: time, continuous and discrete states, inport values, the
  outputs of the transport delays): the initial conditions; `findop(model, t)`, the state of a
  simulation at time t; or `trim` / `findop(model, spec)`, a steady state — derivatives zero,
  discrete states unchanged by an update, delays holding their input — with inport elements
  fixed or free (NaN), output targets and fixed states, solved by Levenberg–Marquardt on
  central-difference Jacobians. The residual is reported; `findop` fails unless asked for
  `[op, report]` when no steady state is found.
- **Per block** (`block_lin`): every block gets its own (A, B, C, D) at the operating point,
  with inputs and outputs addressed by their position in the signal vector. Exact for gains,
  sums, products (the other input's value), min/max (the selected input), abs, saturation and
  dead zone (the current branch), switches (the selected data input), 1-D/2-D lookup tables
  (the slope of the current segment or cell), backlash (1 when engaged), mux/demux,
  integrators, PID, transfer functions, state space, unit delays, discrete integrators,
  discrete TFs, ZOH and rate limiters (1 when not limiting). Sources, sinks, sign, relays,
  quantizers, relational and logic blocks have no signal-dependent output (zero), and so do
  state machines (noted). Script blocks, and any block without a rule, use central finite
  differences of that block alone (`Compiled::block_outputs`) with its modes frozen; sampled
  script blocks include their state update.
- **One sample time.** The result is continuous when no block is discrete, otherwise
  discrete at the slowest sample time (option `ts`, 0 for continuous). Continuous blocks
  are discretized with ZOH (or Tustin); a discrete block at a rate that divides the target
  is lifted exactly (Aʳ, (I + A + … + Aʳ⁻¹)B, input held); other rate changes go through
  d2c/c2d, falling back from ZOH to Tustin with a note. In continuous time a unit delay is an
  exact delay of its sample time. Transport delays stay exact: internal delays of an LFT model
  in continuous time, shift registers of whole samples in discrete time (an error names the
  block when the delay is not a whole number of samples).
- **Interconnection.** x' = A x + B y_c, y = C x + D y_c + F w, z = Z y_c, y_c = S y + E u,
  where y_c is what blocks read (S zeroes opened signals, E adds the inputs), w and z are the
  delay channels. Solving (I − D S) y = … gives the closed form (a singular matrix is an
  algebraic loop). Linearization points (`model.linearization`, or names given to
  `linearize`): `input` adds to a signal, `output` measures it, `open_input` / `open_output`
  also open the loop there, and `loop` gives the loop transfer with the sign for negative
  feedback, so `margin` applies directly. States that the inputs cannot reach or the outputs
  cannot see are dropped structurally (state names are kept; option `reduce`).
- **Frequency response by simulation** (`frest.rs`): `H = frestimate(model, w[, io])` adds
  `A·sin(ωt)` at the input point (a sum block on that signal) and simulates `settle` seconds
  plus `settle_periods + periods` periods per frequency; the first Fourier coefficient of each
  output over the last `periods` (trapezoids on the output grid, cut at the window's ends),
  minus that of the same run with A = 0, divided by that of the injected sine, is H(k, j).
  It sees what `linearize` approximates: saturation at that amplitude, charts, rate limits.
  Tested against 2e^{−0.1s}/(0.5s+1) with fixed-step and adaptive solvers, and with a
  saturating amplitude.
- Language: `op = findop(model[, t | spec])`, `op = trim(model, spec)`,
  `[sys, info] = linearize(model[, inputs, outputs | io][, op])`; `info` has the state, input
  and output names, the sample time and notes. Tests (`tests/linearize.rs`): a mass-spring
  system against its transfer function, a pendulum (script block) trimmed at an angle and
  its poles, every exact rule against finite differences of the whole model in several
  segments and branches, loop margins and closed-loop frequency response with a transport
  delay, a multirate model against the hand-built sampled system, snapshots, delays shifting
  signals with every solver, and `margin`, `lqr` and `pidtune` on the results.

Since round 2 `linearize(model[, op], "params", struct(...))` returns a cell array of systems,
one per point of the parameter grid (the first parameter fastest; `info` has the names, the
N×P values and the models), and `linearize(model[, op], "charts")` one per combination of
active chart states that a simulation visits, each linearized at the first instant it is
reached (a numeric `op` is a snapshot time); charts are held in their states, so the models
are those of the plant around each mode. A triggered subsystem's continuous states are
linearized as held (their inputs come from the held sample).

Checked in round 12: bus signals are done (virtual and nonvirtual buses, bus types, C structs:
§8.2 "Buses"). Since round 12, script blocks with vector inputs, outputs, parameters and state
generate C (C arrays through the chart translator, `script_c` in `codegen.rs`), and discrete
blocks take a **sample-time offset** (`ts_offset`: hits at `offset + k·ts`, `timing.rs`'s
`is_hit`/`c_hit`/`hit_time` with the offset, the adaptive solvers' rates keyed by sample time
and offset, the initial state of unit delays, discrete integrators and rate limiters held as
their output until the first hit; SIL tests `generated_c_matches_simulation_vector_scripts`,
`…_sample_time_offsets`; inside fixed-point subsystems too, in the
model's C and in the stand-alone C, where each rate and offset has its own counter). Not yet, for charts:
a graphical function's vector result used as a whole anywhere other than an assignment, a vector
expression or a reduction (`sum`, `min`, `max`, `numel` of a vector expression, such as
`sum(f(u))` or `max(u .* w)`, are unrolled over its elements in C since round 12).

### 8.3 Editor (GUI)
`ui/model-editor.js` / `.css`, opened for `.nsim` files (or **New model**). Palette with
drag-and-drop, wiring by dragging between ports, a properties panel for block parameters and
solver settings, subsystems (double-click to open, breadcrumb to go back), undo/redo, pan and
zoom, auto-layout for models without positions, **Simulate** (one plot per scope, outports
together; the plots update while the simulation runs and the button becomes **Stop**) and
**Generate C** (view and save the files). Vector parameters are typed as `1 2 3`, matrices as
`0 1; -2 -3`; any parameter field also accepts a workspace expression (`2*Kp`), which is kept as
text and evaluated when the model runs; the model panel has the `init` code. Script blocks get
a code editor, and parameters and state as `name = value` lines. Wires are routed
orthogonally with rounded corners: a forward wire picks the vertical channel between its ends
that crosses the fewest blocks, a feedback wire runs above or below the blocks it spans. A
dragged segment stores the route's corners (`{"points": …}`, the connection's third element);
physical links keep theirs the same way, and a route moves along when both its blocks move.

*Grid.* Blocks are placed with their ports, not their corner, on the 10-unit grid (`snapPos`):
every port of a block is a whole number of grid steps from its first port. Ordinary blocks
have sizes in whole grid steps (20 when not set by hand) and their ports 20 (or a multiple of
20) apart, centred and rounded to the grid; round and triangular blocks are whole steps of
20; component symbols (`physical.js`) keep all their ports, physical and signal, a whole
number of grid steps apart, which `tests/physical.test.mjs` checks for every symbol and
turn (`PH.gridOffset` gives a symbol's offset). Diagrams drawn before this move each block by
a few units once, when shown, and the model is then marked `"grid": "ports"` (an editor key
the simulator ignores), so that blocks placed freely afterwards stay put; the file changes
when it is next saved. The edge along which a block's ports are spread is whole steps of 20
also when sized by hand, so that they stay centred. Snapping is a preference (the **Grid**
button by the zoom buttons, `numera.snapToGrid`); holding Alt while dragging places or sizes
a block freely.

**Chart editor.** Double-click a state-machine block (or **Open chart**) to edit it in place of
the diagram: states are rounded boxes showing their actions and transitions are arrows labelled
`n: event [guard] after(T) every(T) / action` (n = priority when a state has several). States come
from the palette; dragging the dot on a state's edge onto another state (or itself) adds a
transition. The properties panel edits a state (name, entry/during/exit, initial) or a
transition (event menu, guard, timers, action, priority up/down); the chart block's own panel
edits its inputs, outputs, events, variables and parameters. Esc or the breadcrumb goes back.
Substates: a state dropped (from the palette) or dragged onto another becomes its substate, and
dragged out of it a substate of the state it lands in (or top level); a state with substates is
drawn around them (its actions in its header) and moves with them. Its panel sets the
substates exclusive or parallel (dashed borders), the initial substate and the history junction
(an H / H* badge); the initial substate of each exclusive state has the initial arrow. After a
simulation (and while one runs) the active states are highlighted from `SimResult::charts`; a
bar above the chart scrubs through the run or plays it in 3–10 s. Junctions (palette) are small
circles with the same dot for drawing segments; a segment leaving a junction has only a guard
and an action in its panel. Several segments between the same two junctions or states each get
their own bend (spread around the straight line, or on each side for both directions), so all
can be seen and picked. A graphical function (palette) is a box showing its signature;
double-click (or **Open function**) shows its junctions and segments in place of the chart, with
the breadcrumb `chart › f (function)`; its panel edits the name, inputs, outputs and start
junction (marked with the initial arrow). A chart's inputs and outputs are typed as
`u, pos[3]` (a vector of 3, kept in `sizes`), its variables and parameters may be vectors.
Kernel commands:
`open_model`, `save_model`, `check_model`, `simulate_model`, `simulate_model_start` /
`_poll` / `_stop`, `codegen_model`.

**Linearization in the editor.** Selecting a wire offers a *Linearization point* (input, output,
loop transfer, open input, open output), drawn as a badge at the start of the wire and kept in
the model. **Linearize** (toolbar) opens the *Linear* results tab: operating point (initial
state, steady state, or simulated up to t), sample time, workspace name; it shows the Bode
diagram, the margins of a SISO result, poles, notes and the matrices, and puts the system
(`linsys`) and its operating point (`linsys_op`) into the workspace. Kernel command
`linearize_model`.

**Copying and grouping.** Copied blocks (with the wires between them, JSON on the clipboard) paste
into any subsystem or diagram tab: where they were, or in the middle of the view when that place
is out of sight. *Make subsystem* (Ctrl/⌘ G) puts a selection in a subsystem, the wires crossing
its edge through new inports and outports (ordered top to bottom), the physical links through
new connection ports; *Expand subsystem* (Ctrl/⌘ Shift G) puts the blocks back and joins the
wires and links (`ui/subsystems.js`).

**Dashboard.** `ui/dashboard.js` / `.css`: the Diagram / Dashboard switch above the editor, a grid
of widgets that show signals (dial, bar, number, LED, scope) or change the model (knob, slider,
switch, push button, number entry, linked to a control block or a number parameter), and text
(a heading or a note). Stored as the model's `dashboard` key, which the simulator ignores:
`{ widgets }` for one page, `{ pages: [{ name, widgets }] }` for more (back to `{ widgets }` when
pages are removed down to one unnamed page, so older files are unchanged); widget ids are unique
over all pages. Values come from hidden `display` blocks added to the model sent to the run
(`probeModel`), or from the poll's `signals`; widgets redraw at screen rate, only when a value
changed. Copy, cut and paste of widgets share the editor's clipboard path (events and keys),
marked `numera-widgets` beside the blocks' `numera-blocks`. *Show on dashboard* in a block's or
wire's properties adds the matching widget (`dashChoices`); the panel's Copy button also writes
the system clipboard (`navigator.clipboard`), as the copy event does. Keyboard and screen readers:
dials and bars are `role="meter"`, controls are sliders, switches and buttons with their names; in
edit mode each widget is focusable with its type and grid place as its label, its own controls are
`inert`, and a hidden live region (`.db-live`) says what each key did. Pure helpers (layout,
zones, pages, paste) are tested in `ui/tests/dashboard.test.mjs`.

**Fit in the editor.** *Fit data* (toolbar) opens a dialog around physical's `simfit`: the parameters
are the free names of the blocks (`freeNames`, without names the workspace holds as more than one
number), started from the init code's plain assignments or the workspace; the data is a struct or
table variable whose columns are read with `eval`, each measured column matched to a recorded signal
(from the last run's `signals`), passed as `opts.outputs` (signal → column). Several experiments
become a cell array of structs (each with its `vars`), a recording is read with `nrecread`,
parameters ticked *Each* are given as `struct(..., "each", true)`, and weights go in `opts.weights`;
text goes in as single-quoted literals (no escapes, so a model's JSON and Windows paths stay
intact). The choices are kept per model. simfit runs as Numera
code through `eval`, its answer printed as JSON (temporary variables cleared after; Stop is
`interrupt`); an `OutputFcn` defined in that code prints a line per iteration, which the dialog
reads with `eval_progress` while the call blocks. A fit job off the interpreter's thread waits for
a kernel that can run the interpreter there. *Use these values* assigns the workspace variables and
rewrites the init code's plain assignments. The code and init helpers are `ui/sim-fit.js`, tested in
`ui/tests/sim-fit.test.mjs`.

**Block pictures.** A `pde2d` block shows its PDE model's mesh with the inputs and outputs
marked (PDE's `reduce::picture`), from the kernel's `pde2d_picture { model, block }` (sim's
`pde2d::block_picture`): it runs the model's init code in the workspace, as `check_model` with
`evaluate` does, and reads the block's keys as the simulator does. The editor
asks only once the model has run (trust settled), caches the picture by the block's keys and the
init code, and otherwise shows the text summary.

**Record, replay and units in the editor.** With Real time on, *● Record* asks for a `.nrec` path
and passes `record` to `simulate_model_start` for one run (the poll's `realtime.recording` drives
the REC count and the summary); *Replay…* shows `recording_info` in a dialog and starts with
`replay` (no real time, no grant). Every block with outputs has a *Unit* field (`unit`: text, or
one per output); when blocks have units, the check after each change (`checkBuses`, which asks
`check_model`) keeps the carried `units` per output for placeholders, wire properties and
dashboard widgets, and a unit error from the check is shown at the block it names. Format and
checks: the simulator's (sim's notes, `record-units-design.md`).

---

## 9. Code generation / model-based design

Goal: from a model, emit a **complete firmware project** for a microcontroller.

```
model ─► typed, discretised IR ─► C99 emitter ─► model.c/.h  (step function, static state)
                                            └──► target layer: main.c, HAL glue, timer ISR, build files
```

- Continuous blocks are discretised with the chosen fixed-step method (Euler/RK4/Tustin).
- Generated code: no `malloc`, no recursion, fixed-size arrays, `float` or fixed-point
  (Q15/Q31) per signal, deterministic order, readable names, traceability comments back
  to block names.
- **Target support packages** map I/O blocks (ADC, PWM, GPIO, CAN, UART) to vendor HALs:
  start with STM32 (CubeHAL/LL), RP2040/RP2350, ESP32 (ESP-IDF), a generic
  "bare `step()` function" target, and **desktop targets for Windows, Linux and macOS**
  (CMake project building a native executable or shared library, a high-resolution timer
  loop, I/O through CSV files, UDP or a serial port, and `SCHED_FIFO`/`timeBeginPeriod`
  for soft real time). Each package emits `main.c` with a timer-driven
  `model_step()` and a CMake/PlatformIO project.
- **The result is a whole program, not only a step function** (requirement for every target
  package): the generated folder compiles as it is, without adding or editing code, and runs the
  model on the board.

  | In the project | STM32 | Raspberry Pi |
  |---|---|---|
  | Start-up | clock tree, start-up file, linker script, interrupt vectors | `main()`, real-time priority, locked memory, clean stop on a signal |
  | Drivers | HAL/LL sources it uses, pins and peripherals set from the blocks | `libgpiod`, SocketCAN, `spidev`, `i2c-dev`, set from the blocks |
  | Model loop | timer interrupt calling `model_step()`, with an overrun check | timer thread calling `model_step()`, with an overrun check |
  | Safety | watchdog, safe output values on a fault | safe output values on exit or a fault |
  | Build and run | CMake with `arm-none-eabi-gcc`; flash with OpenOCD or STM32CubeProgrammer | CMake, on the Pi or cross-compiled; installed as a `systemd` service |

  The board (for example a Nucleo board, or a Pi 4/5) and the pins are chosen in the model, and
  clashes between pins or timers are reported before any code is made. Own code goes in marked
  files that are never overwritten. **Done means:** CI builds an example project for each
  supported board with the real compiler, and a blink, a PWM/ADC control loop and a CAN example
  have each been run on real hardware.
- **Hardware blocks** (planned): a library group per board, so a model reads and drives real
  I/O. The same blocks simulate on the desktop (an input plays back a signal, an output is a
  scope), so a model runs unchanged before it is flashed.

  | Blocks | STM32 | Raspberry Pi (Linux) |
  |---|---|---|
  | Digital in/out, edge interrupt | GPIO, EXTI | `libgpiod` |
  | PWM, servo | timers, with dead time for bridges | hardware PWM through sysfs |
  | Encoder, frequency/pulse capture | timer encoder and capture modes | GPIO edge events (slower) |
  | Analog in/out | ADC with DMA and timer trigger, DAC | external converters over SPI/I²C (no ADC on board) |
  | **CAN / CAN FD** send and receive | bxCAN, FDCAN | SocketCAN, with a CAN HAT such as MCP2515/MCP2518FD |
  | Serial, SPI, I²C | UART, SPI, I²C | `/dev/tty*`, `spidev`, `i2c-dev` |
  | Network | — at first | UDP send and receive |

  CAN blocks pack and unpack signals (start bit, length, byte order, scale, offset), and read
  them from a **DBC** file; receive blocks also give "new message" and time-out outputs, and
  the bus reports error states. The Raspberry Pi package builds on the Linux desktop target
  (cross-compiled or built on the Pi, `SCHED_FIFO` loop, installed over SSH); the Pico
  (RP2040/RP2350) is a bare-metal target like STM32. Order: GPIO, PWM, ADC and CAN on STM32;
  the same set on the Raspberry Pi; then encoders, serial buses and live tuning of parameters
  and scopes over serial, CAN or UDP (external mode).
- **First version (STM32F4: Nucleo-F446RE, STM32F4DISCOVERY)**, in `numera-sim/src/firmware`:
  hardware blocks are lowered to inports and outports before a model is compiled, so the
  simulator and the C emitter know nothing about them; for firmware, whatever reaches no output
  (a plant model wired to the inputs' simulation ports) is dropped. The project has its own
  register-level drivers instead of the vendor HAL: nothing to download, and tests run the
  drivers against simulated registers. CI builds the examples with `arm-none-eabi-gcc`. Still
  to do: **running on real hardware**, ADC through DMA, edge interrupts, reading DBC files (signals
  can be pasted in DBC notation), CAN bus error outputs, more boards.
- **First version (Raspberry Pi 4)**, in `firmware/rpi.rs`: the same blocks and checks, except
  analog inputs. A C99 program on the kernel's own interfaces (GPIO character device v2, PWM in
  sysfs, SocketCAN), without libraries; `SCHED_FIFO` loop, `systemd` service with watchdog, safe
  outputs on stop, crash and hang. Tests run the whole program with the system calls replaced, and
  CI builds it with the real Linux headers. Still to do: **running on a real Pi**, the Pi 5 (its PWM
  sits in another chip), installing over SSH.
- **Raspberry Pi Pico (RP2040)**, in `firmware/rp2040.rs`: a bare-metal project like the STM32
  one, with register-level drivers written from the data sheet (no Pico SDK): its own 256-byte
  second-stage boot loader (generic 03h read, CRC-32/MPEG-2 appended), clocks from the 12 MHz
  crystal (system 125 MHz, USB/ADC 48 MHz), the timer's alarm 0 for the step, the watchdog, PWM
  slices, the ADC, encoders on edge interrupts, two PL011 UARTs, the DesignWare I²C controller and
  the PL022 SPI. The project builds an `.elf`, `.bin` and `.uf2` (a small host tool in the project
  writes the UF2 file). Tests run the drivers against fake registers, check the boot loader's CRC
  and the UF2 blocks, and CI links the examples with `arm-none-eabi-gcc`. No CAN. Still to do:
  **running on a real Pico**, the second core, PIO, the RP2350.
- **ESP32-DevKitC**, in `firmware/esp32.rs`: an ESP-IDF (≥ 5.2) project on the vendor's drivers,
  since writing Wi-Fi-era Xtensa start-up by hand is not worth it: GPIO, LEDC (PWM; up to four
  frequencies), the one-shot ADC with line-fitting calibration, PCNT (encoders), TWAI (CAN), UART,
  the new I²C master and SPI master drivers. A `gptimer` alarm wakes the step task on core 1 at the
  highest priority; `app_main` keeps the task watchdog fed while steps go on. Tests compile the
  generated C against stand-ins for the ESP-IDF headers (`tests/esp_fake`) that print what the drivers
  are asked to do; a CI job builds the projects with `idf.py` in Espressif's container (allowed to fail
  until its first green run). Still to do: **a real board**, Wi-Fi/UDP for live tuning, the ESP32-S3.
- **CAN FD** (Linux targets): `can_fd` and `can_data_bitrate` in the target; messages of up to 64
  bytes in the lengths CAN FD allows, signals packed by the same helpers. SocketCAN with
  `CAN_RAW_FD_FRAMES` and `struct canfd_frame` (bit-rate switch on), the Pi's service sets
  `dbitrate … fd on`, and the desktop program's UDP datagrams grow to 72 bytes. Boards without a CAN FD
  controller (bxCAN, TWAI, RP2040) refuse it.
- **Device presets**: `ui/devices.js` holds ready-made settings of the I²C/SPI blocks for common chips
  (address, set-up register writes, register, signals in SI units); the editor's *Device* field fills a
  block from them and recognises them again. They are plain block settings, so the generated C carries
  the register sequences without a new block kind. A Rust test reads the same table and builds every
  preset for the Pico, running the MPU-6050 against fake registers.
- **Encoders and the serial port** (both targets): `encoder` uses a timer in encoder mode on the
  STM32 and edge events on the Pi; in simulation it samples and counts like the board.
  `serial_receive` and `serial_transmit` exchange lines of numbers as text, with conversions of
  their own (no `printf`); damaged or overrun lines are dropped. An `index` pin (Z) on the encoder
  resets the angle on every pulse, on the first (homing) or latches it (`index_mode`), with the
  outputs `homed` and `at_index`. Every board takes the count at the pulse itself through one
  function, `board_read_counts_index(k, &at, &index)`: the counts since the last read and those
  before the pulse, read together; the reset or latch is the same generated C for all boards. The
  STM32 reads the timer in an EXTI interrupt (one line per pin number, so index pins with equal
  numbers are refused), the Pico in its edge interrupt, the Pi among the encoder's edge events.
  The ESP32's GPIO interrupt only notes the pulse and the step takes the PCNT count then (`*at`
  = the counts of that step): nothing found on this machine says that ESP-IDF allows
  `pcnt_unit_get_count` in an interrupt, so the index there is up to one step's counts late. In simulation a sampled script block
  counts like the board and makes the pulse where the angle passes a whole turn.
- **A second serial port** (STM32, Pico, ESP32, Pi): with serial blocks and live tuning both on,
  live tuning gets a port of its own (`tuning_pins`, `tuning_baud`; by default the board's first
  pair, the blocks keep `serial_pins`). `serial_pairs` in `firmware/mod.rs` picks the pairs and
  refuses equal ones; each board refuses two pairs on one UART and pins in use. The second
  driver is the board's own serial driver with its names changed (`tuning_port`: `serial_…` →
  `tuning_serial_…`, `tuning_serial.c/.h`), and `tuning.c` is pointed at it, as the desktop
  target points it at UDP. On the Pi the second port is a device given at start (`--tuning`).
- **I²C and SPI** (both targets): `i2c_read`/`i2c_write` and `spi_read`/`spi_write` move up to 32
  bytes per transfer, with signals packed as in CAN messages (the same C helpers) and `setup`
  transfers once at start-up. The STM32 drivers are polled register code (the F4's I²C controller,
  with the read sequences of the reference manual and time-outs everywhere, so a missing device
  costs a step's share of time but never hangs the board); the Pi uses `i2c-dev` (`I2C_RDWR`, with a
  repeated start) and `spidev`. Chip select is any pin on the STM32, CE0/CE1 on the Pi. The check
  estimates bus time per step and refuses more than half of `dt`. Tests run the drivers against a
  simulated I²C device and SPI bus (fake registers, fake system calls). Still to do: **a real board**,
  DMA and interrupt-driven transfers so that slow buses do not hold up the step, reads every N steps,
  device blocks with their registers ready (ADS1115, MCP3008, MPU-6050, …), a second bus.
- **Live tuning** (external mode, both targets; `firmware/tuning.rs` describes the protocol): with
  `"tuning": true` the emitter puts the parameters in a struct instead of writing them as constants
  and copies all signals of a step. The board knows parameters and signals by number only; a
  fingerprint of the generated code, without the parameter values, ties them to the model. Lines
  carry a CRC-16 and values travel as the bits of a float. Commands are handled between two steps, and
  the board checks every value itself. `numera-kernel/src/tuning.rs` keeps the connection: it repeats
  what got lost, notices a restart and never rewrites values by itself. Tests run the generated C as a
  program behind a pseudo terminal, also with characters missing. Transfer functions (`transfer_fn`,
  `discrete_tf`) are tuned by their `num` and `den`: `codegen::TfLayout` fixes the realization's
  order and feedthrough when the code is generated, `<model>_params_changed()` computes the
  controllable canonical form (`TF<i>`: last row of A, C, D) from the parameter struct, and the
  tuning table pins the coefficients that would change the realization (per-element ranges,
  `Tunable::pinned`). In fixed-point subsystems the filter's direct-form coefficients are tunable
  integers `num[k] / den[lead]` with 4 bits of headroom. Still to do: **a real board**, Windows,
  a Pi over the network, lookup tables, CAN.
- **Capture on the board** (`t`/`q`/`g` commands, `T`/`b` replies in `firmware/tuning.rs`): a ring
  buffer of `CAPTURE_VALUES` floats (4096 STM32, 8192 Pico/ESP32, 65536 Pi/desktop) holds up to 8
  signals at every N-th step; the trigger (edge on a level, or none) counts only once the pre-trigger
  samples are there; after it the board records `depth − pre − 1` more and stops. The kernel arms it
  again after a restart, polls the state and fetches the samples in windows sized to the line,
  repeating what got lost; `tune_capture` and `capture_figures` give the Live tab its plot. Tested
  behind the pseudo terminal with characters missing.
- **Recordings through the firmware's C** (`firmware/replay.rs`, `numera replay MODEL RUN.nrec`):
  the model's C made as `generate_project` makes it (`lower` for firmware, `FixedCodegen`,
  `generate_versioned_with`; controls and `live_in` become inports, `live_out` an outport first),
  built with the computer's C compiler (`-ffp-contract=off`, `-DREAL_T=float` on single-precision
  boards) with a small `replay_main.c` that reads a line of inputs per step and prints the outputs.
  The inputs come from `record::replay` of the model with an extra outport on every signal the C
  takes (an `Io` port's block output, or the inport's own block) or gives (the source of a hardware
  output's input or a `live_out`'s), so the C gets exactly what the simulator's blocks gave and
  is compared step by step with what they put out. Parameter changes in the recording (whole
  models at a step) are applied the way live tuning applies them: the C is made with `tuning`
  on, each changed model goes through the same lowering, and its code version (the number
  `generate_versioned_with` gives apart from the tunable values, which the board's tuning checks)
  must equal the original's. Then the tunable values that differ are written into `<name>_P`
  before the step after the change, followed by `<name>_params_changed()`. The recording is
  replayed in the simulator with the tap outports added to its changed models as well, since
  the runner takes a change only with the same layout. Bus ports are filled and read per leaf
  (`port_struct`), converted to each field's data type as the desktop board's `ports_in` does.
  A double-precision model agrees bit for bit, also across parameter changes (tests
  `tests/replay.rs`).
- **Single precision** (`tests/single_precision.rs`): the pneumatic example (ROS2), a hydraulic
  network solved by Newton's method and a `pdeReduce` state-space model in `float` stay within
  1.5e-4, 1e-4 and 2.3e-5 of their largest values. Two constants were sized for double: the ROS2
  Jacobian's difference step (`codegen.rs`; in float the step vanished and the matrix was singular)
  and the Newton convergence test (`physical/network/c.rs`, 1e-12, which float cannot reach); both
  now depend on `sizeof(real_t)` and are unchanged in double. The C of a single-precision target
  is float throughout: `generate_versioned_with` sets a thread-local `FloatScope` for the whole
  generation (dropped at the end, also on an error), and the emitters ask it: `c_real` writes a
  constant with `f` (beyond float's range `INFINITY`), `c_math` picks `sqrtf`/`powf`/…, and
  `c_float_text` converts text written in C once for both (the network, tape and chart C, MATLAB
  Function blocks, the helpers) lexically: it adds `f` to real literals and to the math calls it
  knows, and leaves strings, comments, integers, hexadecimal and suffixed numbers and a literal
  after `(double)` alone (a literal float cannot hold becomes `INFINITY` or `0.0f`). Double stays,
  cast explicitly, for time (`c_time`, `c_time_var`: a chart's timers), lookup breakpoints and the
  whole-number bus conversion. A chart's entry times go to `static double CT[]` at `XD`'s places
  (`chart::entry_time`, copied along with the chart's pending state by `chart::c_copy_state`):
  kept in `real_t`, they would be rounded to float's step, 8 ms at 1e5 s, and `after(0.03)` at
  dt 10 ms lasted 3 or 4 steps (test `chart_timers_keep_time_on_a_long_run_in_float`). Outside
  a single-precision generation every helper returns what it did before, so the C for double is
  byte for byte the same (checked over 119 example variants). The board projects no longer need
  `-fsingle-precision-constant` and `tgmath.h` (which also made the time constants float); they
  build the model with `-Wdouble-promotion`, and the tests build every example in float with
  `-Werror=double-promotion`.
- **Test benches** (`firmware/hil.rs`, `numera hil MODEL --dut SUB`): `split` makes three models from one.
  The board's is `from_bench` (serial receive) → the subsystem as it is (fixed point, nesting and
  its hardware blocks kept) → `to_bench` (serial transmit). The bench's is the rest of the model for
  `"board": "desktop"` (double precision), with `to_<SUB>`/`from_<SUB>` where the subsystem was.
  The expected one is the model with a unit delay on each signal of the link. `generate_rig` runs
  the two generators and puts their projects in `board/` and `bench/`, so their checks (bandwidth
  of the serial port, pins) apply unchanged. There is no handshake: each side runs on its own
  clock and holds the newest line, which is about a step of delay each way. Refused: conditional
  subsystems, serial blocks on either side, and hardware blocks outside the subsystem. Live tuning
  is switched off on the board. The desktop serial code accepts a port without a speed
  (pseudo-terminals, `ENOTTY` from `IOSSIOSPEED`), so the test joins the two halves with two ptys.
  `Link::Can` puts two signed 32-bit signals in each message (a scale per signal, 1e-4 unless
  given). **Lock-step** is a desktop option, not a bench feature: `--lockstep` replaces the wait
  for the clock by a wait for every receive block's message (`serial_line_waiting()`, a peek into
  the serial buffer for a line feed; `can_all_waiting()`, which drains the socket into the
  mailboxes). `serial_receive` then takes one line at a time (`SERIAL_ONE_LINE`, 0 on the boards).
  A desktop program also sends an empty line when it opens the port and drops what arrived before
  it, as the receiver skips up to its first line end: without it the board lost the bench's first
  line and the inputs had two steps of delay.
- **Fixed-point C** (`firmware/fixed.rs`, `numera codegen --fixed SUB`): a subsystem with the rest of the
  model as test bench (a port with a nonvirtual bus is a member of the bus's raw struct type in
  `<prefix>_U`/`<prefix>_Y`, the typedefs in the header). Scopes on every signal of the flattened subsystem log the ranges; each signal
  gets a signed format of W bits with `frac = W − 1 − ⌈log2(margin·max|x|)⌉`; coefficients are 32-bit
  with their own fraction; products in 64 bits, results shifted with round-to-nearest and saturated;
  sums with 8 guard bits; the discrete integrator's state keeps 16 more fraction bits. A generated
  `_test.c` replays the simulation and checks each output within one LSB per rounding plus 2^(4−W) of its
  range (comparisons: flips at 0.5 % of steps). Tests at 16 and 32 bits with `-Wconversion -Werror`; the
  C also builds for `thumbv6m` (it needs `__aeabi_lmul` from libgcc). Vectors are per element (the format
  covers all elements); gain vectors, sum/min_max over one vector and mux; lookup1d with breakpoints and
  table in raw values, the interval found by comparison and the weight as a Q16 fraction (all four
  interpolation modes); the discrete TF in direct form I with 64-bit states; blocks at other rates
  (whole multiples of `dt`) hold their output between hits with per-rate counters. In a model
  (`"fixed_point": {"word", "margin"}` on a top-level subsystem) `FixedCodegen` plans the subsystems
  from the model before flattening and hooks into `codegen::generate_versioned_with`: inputs converted
  once per major step, members as integer statements, updates at their hits, outputs back to `real_t`;
  the board projects use it the same way. Refused when nested. A nonvirtual bus may cross the subsystem's border: its
  elements are planned per element (the simulation logs them by name, `id.a`), and a member whose
  output is such a bus also writes its floating-point signals, from which the model's C fills the
  bus's struct (round 8's struct-typed delays, switches and merges then work outside). Board projects call `use_bus_ports()` too. Each element of a bus has its own format (`FixedSignal::elements`,
  `Inp::at(k)`, `FxBlock::formats`; integer types frac 0 in their own word, overrides by dotted name),
  through the routing blocks and element-wise arithmetic (others refuse a bus). A unit
  delay of a bus inside keeps a struct of raw values (`<prefix>_<Bus>_q`, an `int8_t`/`int16_t`/`int32_t` per leaf
  as wide as that element's widest format, `<prefix>_D<slot>`), and each port of the subsystem with a bus has a conversion between the model's
  struct and the raw values (`FixedCodegen::bus_port`/`bus_port_c`: `<prefix>_in<k>(const Bus *)`,
  `<prefix>_out<k>(Bus *)`), which codegen.rs's hook calls in place
  of the numbers and the fill after `use_bus_ports()` (then `output` leaves those ports' numbers out
  of y, except with live tuning). lookup2d: the region per axis among
  its bounds, then a Q30 weight from `(x − breakpoint)` times a coefficient of the segment's inverse
  length (no division on an M0+), then the two blends in 64 bits. Per-signal formats
  (`fixed_point.signals`: word and/or fraction bits) override the ones from the ranges; tolerances use
  the smallest word. Live tuning: the tunable parameters of member blocks (constant, gain, saturation,
  switch threshold, discrete integrator gain) become `<sub>_fx_K[]`, set from the model's `_P` struct by
  `<model>_params_changed()` (at init, after every accepted write in `tuning.c` and the desktop
  library), rounded (a threshold up) and saturated; gains get 4 bits of headroom. Members are mirrored
  into the float signal array so they can be watched and captured. The version must not change when a
  value changes the simulated formats, so it is the fingerprint of the same code with the *shape* of the
  fixed-point code (`FixedCodegen::shape`: member ids only, no simulation); `TuningInfo` computes it
  the same way. The kernel's `fixed_formats` command gives the editor the formats, shown
  in the subsystem's properties and on its wires. Tests: standalone C of a rich subsystem (vectors,
  three lookups, filters at four rates) and the same in the generated C of the whole model; the Pico
  example against the fake board; live tuning end to end against the generated program (kernel
  `tests/tuning.rs`: version stays, gain and limit change, saturation at the format); the STM32 example
  on the fake chip against floating point, before and after a gain written over the tuning link. Still
  to do: tunable lookup tables and filter coefficients, formats chosen per signal from a target error.
- Verification: **software-in-the-loop** — compile the generated C on the host, run it
  against the simulator, and compare outputs automatically (back-to-back testing).
- Later emitters: Rust `no_std` (embedded-hal), and Python/Julia for portability.

Today: `numera codegen model.json` emits `<name>.c`/`<name>.h` with `<name>_init()` and a fixed-step
`<name>_step()` (Euler or RK4, as the model specifies), plus a host `main.c` test harness. It
supports every block kind (lookup tables as `static const` arrays), vector signals (flat
arrays; vector inports and outports are array fields), flattened subsystems and multirate discrete blocks (step counters
`K % N`); relays switch and integrator resets fire once per step, as in the fixed-step simulator.
Adaptive-solver models are refused. Software-in-the-loop tests compile the C and check it against
the simulator (≤ 1e-9), including a model with every block kind.

---

## 10. Interfaces

### 10.1 CLI (`numera`)
```
numera                         # interactive REPL
numera run script.nm           # run a script
numera -e "inv([2 1; 1 3])"    # evaluate one expression
numera notebook run paper.nmd  # execute a notebook, write paper.out.md
numera sim model.json          # simulate, print/CSV the scope signals
numera codegen model.json -o out/
numera mcp                     # start the MCP server on stdio
```

### 10.2 MCP server
JSON-RPC 2.0 over stdio, protocol `2025-06-18`. Tools:

| Tool | Purpose |
|---|---|
| `eval` | Run Numera code in a persistent session; returns printed output. |
| `get_variable` | Return a variable's value as JSON. |
| `list_variables` | Workspace listing with sizes. |
| `simulate` | Simulate a model (JSON) and return signals. |
| `codegen` | Generate C from a model; return the files. |
| *(planned)* `run_notebook`, `plot`, `symbolic` | |

Claude Desktop / Claude Code configuration:
```json
{ "mcpServers": { "numera": { "command": "numera", "args": ["mcp"] } } }
```

### 10.3 Desktop app (`numera-app`)
**Recommendation: [Tauri 2](https://tauri.app)** — Rust backend running the kernel,
web frontend for the UI. Reasons: notebooks need rich text, KaTeX math, code editing
and HTML export, which the web stack does best; Tauri produces small native installers for
Windows (MSI), macOS (DMG, notarised) and Linux (AppImage/deb/rpm).
Alternative considered: `egui` — simpler and pure Rust, but weak for rich text/math notebooks.

Layout ("simpler than MATLAB"): one window with a left sidebar (Files · Variables · Blocks),
a central tab area (notebook / script / model), and a bottom console. A command palette
(Ctrl/Cmd-K) replaces deep menus.

### 10.4 User interface track
The interface is plain JavaScript and CSS in `ui/`, shared by the desktop app and `numera web`.
The aim is a convenient, efficient desktop app: fewer clicks, keyboard shortcuts for what is
used often, one icon style everywhere, and a dark theme as good as the light one.

**Survey (December 2026).** What the interface had, and what got in the way:
- One notebook or script at a time: opening a file asked to discard the current one.
- Notebook and block diagram replaced each other. Side by side only with *Separate window*,
  which in the desktop app opens on top of the main window (offset 60 × 40 px), and in a
  browser only from a click (pop-up blocker).
- Plots had two hover buttons (⟲ reset, ? help): no saving, copying or editing from the app.
- The block editor's bar uses text buttons and ↶ ↷ ↗ ✕ characters, the cell tools ↑ ↓ ✕ and
  "→ Text", while the main toolbar has line icons; in a narrow window the block editor's bar
  wraps to two rows.
- No command palette (promised in §10.3), no shortcuts for Run all, Restart, the console or
  the sidebar; the sidebar has a fixed width and cannot be hidden.
- In the dark theme, plots and images are inverted with a CSS filter, which changes the
  colours a user picked; the hover readout stays white.
- In a narrow window the file name and the status text disappear from the toolbar.

**Track.**
- ✅ **Editor tabs:** several notebooks and scripts open at once, one tab each (dirty dot,
  close button, middle-click closes); opening a file already open shows its tab; an untouched
  *Untitled* tab is reused. Ctrl/⌘ Shift [ and ], Ctrl+PageUp/PageDown switch tabs. Tabs
  share the one workspace. The open files come back at the next start.
- ✅ **Side by side:** a *Both* view puts the notebook and the block diagram next to each other
  in the main window, with a draggable divider; keys act on the side that has the focus.
  *Separate window* still moves the diagram to its own window; the desktop app places that
  window beside the main one (or tiles the two halves of the screen) instead of on top of it.
  The view switch and the block editor's bar use labelled line icons like the main toolbar.
- ✅ **Plot tools:** an icon bar in plot windows and on inline plots: save (PNG, SVG, PDF),
  export the data (CSV), zoom in and out, a box-zoom switch (on: a drag zooms to the box drawn and
  Shift+drag pans; off: the other way round; double-click steps back one zoom, kept per plot in
  the page; 3-D plots turn on a drag and take limits from the dialog), reset the view, edit title and axis labels, edit line
  colour, width, style, markers and marker size (per line or all at once), the grid and the
  x/y (and on 3-D plots z) limits of each panel with an Auto button (limits set there are what
  the zoom's reset returns to), copy to the clipboard (PNG). Kernel commands
  `figure_save`, `figure_image`, `figure_data`, `figure_props`, `figure_edit`.
- ✅ **AI chat panel:** a panel on the right that talks to an AI of the user's choice, in the
  cloud or local. Settings › AI assistant: provider (OpenAI-compatible, which covers Ollama,
  LM Studio, OpenRouter and OpenAI itself, or Anthropic), base URL, model and API key. The key
  stays on the computer in Numera's own settings file (`ai.json` in the user's configuration
  folder, readable by the user only), never in notebooks, models or exports. The panel sends
  the current notebook or diagram only when the user ticks *Share the notebook/diagram*.
  Code blocks in answers get *Insert as cell* and *Run in console*. Local endpoints
  (`http://localhost`) go through the kernel (`ai_request`/`ai_poll`, loopback only, on a
  thread of its own), so no CORS set-up is needed; https providers are called from the page.
  Anthropic requests use server-side fallbacks after a refusal on the models that have them.
- ✅ **Consistency and efficiency:** a command palette (Ctrl/⌘ K) with every toolbar and menu
  action and the open tabs; shortcuts for Run all (Ctrl/⌘ Shift Enter), toggling the console
  (Ctrl/⌘ J), the sidebar (Ctrl/⌘ B) and the chat (Ctrl/⌘ Shift L); a resizable sidebar;
  icons in the block editor's bar and the cell tools.
- ✅ **Block editor:** smaller names in the block library and in blocks; icons as large as the
  block allows; Sum, Gain and Product can be round (`shape: "circle"`), a round block taking
  its second and third inputs on the bottom and top (`second_in: "top"` swaps them); the
  properties panel folds to a narrow bar and opens again with a click. Gain can also be a
  triangle (`shape: "triangle"`). Blocks turn in quarter turns (`rotation`: 90, 180, 270;
  R / Shift R): the ports move, names and icons stay upright. New blocks: multiport switch,
  Display (the latest value on the block, live during a run) and LED (on/off with a
  threshold, or a colour per value).
- ✅ **Several block diagrams** open in tabs above the diagram, like the editor tabs; each
  keeps its own undo, results and running simulation, and they move to a window together.
- ✅ **Selecting and copying blocks:** Shift or Ctrl/⌘ click and Shift drag select several
  blocks, Ctrl/⌘ A all; they move, turn and delete together. Ctrl/⌘ C / X / V copy, cut and
  paste them with the wires between them, as JSON text on the clipboard, so they paste into
  another tab, window or Numera.
- ✅ **Settings in a dialog:** File ▸ Settings… (Ctrl/⌘ ,) or the gear in the top bar,
  instead of a sidebar tab.
- ✅ **Keyboard cell navigation:** Esc leaves a cell's text for command mode (the cell keeps
  the focus); arrows or J/K move, Enter edits, Shift+Enter runs and moves on, Alt+Enter runs
  and inserts below, A/B insert, Alt+arrows move the cell, M/Y switch text/code, D D deletes
  and Z restores. In Help and the command palette.
- ✅ **The assistant edits block diagrams:** with a diagram shared, the system prompt lists the
  block types (ports, defaults) and a JSON format (`numera-diagram` block: add, remove, set,
  connect, disconnect, rename, optionally `in` a subsystem). The chat shows the proposal as a
  list checked against the diagram (`checkProposal`), with code-bearing parameters flagged;
  **Apply** (`applyProposal`) is one undo step, **Reject** changes nothing, and the next
  question tells the model which it was.
- ✅ **The assistant acts on open files (tool use):** with *Share* ticked, `ui/chat.js` offers the
  model tools defined in `ui/chat-tools.js`, in both providers' formats (Anthropic `tools` /
  `tool_use` / `tool_result`, OpenAI `tools` / `tool_calls` / `role: "tool"`), and loops — answer,
  tool calls, results — up to 16 steps per question. `list_open_files` and `read_file` look
  (cells with output and errors, a script also as one text, a diagram as JSON); `edit_file`
  (cell operations `edit`/`replace`/`insert`/`delete` by the numbers as read, or a script's whole
  `text`, planned by `planCells`) and `edit_diagram` (the operations above) show a card — a line
  diff per cell, or the checked list — and wait for **Apply** or **Reject**; `run_code`,
  `run_cells` and `simulate` run in the console, the notebook or the block editor and return the
  output, errors, or a summary of the signals (`summarizeSim`), asking first unless Settings ›
  AI assistant is *Run without asking* (`aiRun`). The editors make the change:
  `NumeraApp.assistant` (`app.js`: cells keep their results, new text goes in through the editor
  as an undo step, the tab is marked unsaved, the card's **Undo** restores the cells) and
  `NumeraModelEditor.assistant` (list, read, simulate and wait). Stop answers waiting cards as
  stopped, and the conversation stays valid for the next question. A model that refuses tools
  is asked again without them. Tests: `node --test ui/tests/` (Node's own runner).

- ✅ **Plots in the app's theme:** every window tells the kernel its light or dark theme
  (`set_theme` → `plot::set_display_theme`, from `ui/common.js`), so inline plots, the console,
  plot windows and the block editor's results are drawn in it, with no CSS filter. A plot that
  follows the display theme carries `data-plot-theme` (`figures::screen_svg`); on a theme change
  `figures.js` draws the plots in view again (`figure_svg` with a `theme`), and `app.js` those of
  the other tabs. A plot the kernel no longer has is inverted by CSS until it is drawn again. The
  hover readout follows the theme. Files stay light: save and copy use `to_svg_export`, and
  `export_document`/`export_html` draw the cells' plots again light by their `figure_ids`
  (`figures::light_svg` maps the colours back for plots no longer kept).
- ✅ **Window layout per screen:** `ui/layout.js` keeps the sidebar's width and tab, the chat
  panel's width, the console's height and the notebook/diagram divider for each screen size
  (`numera.layout` in localStorage); a new screen starts from the layout used last, fitted to the
  window, and moving the window to another screen applies that screen's layout. The open files
  come back at start as before (for every screen alike).
- ✅ **Block editor: copy between levels, subsystems both ways:** copied blocks paste into another
  subsystem or diagram tab where they were, or in the middle of the view when that is out of sight
  (`subsystems.js` `pasteOffset`). *Make subsystem* (Ctrl/⌘ G) orders the new inports and
  outports by the height of the blocks they serve; *Expand subsystem* (Ctrl/⌘ Shift G,
  `subsystems.js` `expand`) puts a subsystem's blocks back in its place and joins the wires
  through its ports (refused for conditional and masked subsystems).
- ✅ **Physical components inside subsystems:** a *Connection port* block makes a physical port
  of a subsystem (`sub.P1` outside, `P1.p` inside); `model::flatten` joins the links through
  the ports, so one network spans the levels for simulation, linearization and C
  (docs/PHYSICAL-MODELLING.md, "Networks across subsystems"). *Make subsystem* gives links across
  the edge connection ports, *Expand subsystem* joins them again, and components paste into
  subsystems.
- ✅ **Plot and diagram windows per screen:** the diagram's window and the plot windows keep their
  place and size (`windows` in the screen's layout, kept by `trackWindow` in each window) and
  open there again on that screen, fitted to it (`placeWindow`); further plot windows step down
  and right from there.

✅ Round 12: physical networks in conditional subsystems (paused and held, or reset, with the
subsystem; in simulation and generated C), connection ports on library blocks' symbols, Modelica
blocks with start values (as state spaces) and Ramp, TimeTable, Add3, Max, Min, SlewRateLimiter,
FixedDelay and LimIntegrator.

✅ Round 14: a **pneumatic library** (an ideal gas: reservoirs and sources, a volume with a heat
port, an orifice and a valve with choked and subsonic flow, a 5/2 valve, a double-acting cylinder,
sensors; in simulation and generated C, `examples/pneumatic_cylinder.nsim`), checked against
choked flow, adiabatic filling, the energy of two tanks, cooling through a wall and an isentropic
gas spring; **`simfit`**: fitting a model's parameters to measured signals with bounds through
`lsqnonlin`, with `compare`'s fit percentage, standard deviations, correlations and the parameters
the data cannot determine (`crates/numera-sim/src/fit.rs`).

✅ Round 15: **`simfit` for real use**: several experiments at once (a cell array of data, each
with its own workspace values such as the input a From Workspace block reads), parameters with one
value per experiment (`"each"`: initial conditions), a mapping from model signals to data columns
and weights; **pneumatics**: heat ports on the gas cylinder's chambers and a 4/3 gas valve, checked
against a chamber cooling exponentially and isentropic venting, in generated C; **physical networks
in triggered subsystems** (integrated between triggers with their inputs held, sampled at the
triggers: the exact zero-order-hold discretization, checked against it and in generated C); **more
of the Modelica Standard Library**: ZDiode, Conductor, PotentialSensor and PowerSensor
(electrical), RotationalSpringDamper, RotationalFriction (bearing friction) and the linear and
quadratic speed-dependent torques (mechanical), ThermalResistor, FixedHeatFlow and
RelativeTemperatureSensor (thermal), each against a hand calculation; friction that starts moving
now slides from the start.

✅ Round 16: **`time` in component equations** (a network that reads it gets the clock as one more
input, exact in simulation and in C; a comparison with it is an event the variable-step solvers
land on to rounding) and with it **SineVoltage, StepVoltage, SineCurrent, StepCurrent, SineForce,
StepForce, SineTorque and StepTorque** (the MSL ones imported); **Brake and Clutch** on stick/slip
friction whose curve parameter is the friction torque itself while stuck (a unit torque through a
new `constant` declaration), so it keeps its rank at zero normal force, where they are free;
Friction and RotationalFriction use it too (zero friction no longer leaves them singular);
**single precision**: the firmware session's float C design for the network code, this round's
networks checked in float (`tests/physical_float.rs`; a temperature near 300 K integrated in small
steps loses its increments in float, which no solver fixes); **messages when a network cannot be
solved**: sources that fix the same voltage, current, position or temperature twice are named with
the fix, start values that cannot all hold name the parameters, and a network that becomes singular
as it switches (ideal switches with `Ron = 0` or `Goff = 0`) names the switches, their modes and the
parameter, when it happens (`tests/start_values.rs`).

Next: a warning when a start value the user set is overridden by a source, Blocks.Tables, start
values of TransferFunction, time kept in double in float C (with the firmware session), the
Reference-FMU check once the download is allowed.

---

## 11. Roadmap

| Phase | Deliverable |
|---|---|
| **0 — Foundations** | ✅ Workspace, language MVP, REPL, script runner, Markdown notebook runner, SVG plots, MCP server, block simulator (RK4), C codegen MVP. |
| **1 — Language** | ✅ `faer` backend (LU, QR, Cholesky, SVD, eigenvalues, `expm`). ✅ Anonymous functions and `@name` handles, `help`. ✅ `switch`/`case`/`otherwise`, `try`/`catch err` with identifiers and `rethrow`. ✅ Error messages with a caret under the failing column. ✅ Structs (nested fields, dynamic fields, struct arrays) and cell arrays (`c{i}`, cs-lists, `cellfun`/`arrayfun`). ✅ Function files on a search path (`addpath`, local functions, scripts). ✅ A user library folder always on the path (`~/Numera/lib`, `userpath`), `genpath`/`savepath`/`which`/`exist` codes, `help`/`doc` from a file's leading comment, and packages (`pkg install` from a folder or zip, `list`/`load`/`unload`/`describe`/`uninstall`, `DESCRIPTION` manifest with dependencies), the same in the CLI, app and MCP server. ✅ Complex numbers (`3 + 4i`, arithmetic, linear algebra, `eig`/`roots`/`pole` return complex values). ✅ Octave-compatibility test suite (`tests/octave_compat.rs`). ✅ `varargin`/`varargout`. ✅ `'char'` vs `"string"` (`ischar`, `char`, char arithmetic). ✅ Complex elementary math (`sin`/`cos`/…/`asinh`, `log`, `sqrt` off the real line, `det`, `inv`). ✅ Handle objects: `containers.Map` (char or numeric keys, `keys`/`values`/`isKey`/`remove`) and `inputParser` (`addRequired`/`addOptional`/`addParameter`/`parse`, partial matching, validators, `KeepUnmatched`, `StructExpand`); a shared name-value helper for builtins. ✅ Type checks (`isnumeric`, `isscalar`, `isa`, …) and `mustBe*` validators. ✅ Complex values in symbolic expressions (`sym(2 - 3i)`, complex `double(...)`) and in tables (display, CSV/xlsx/Parquet as `3+4i`, native in MAT files). ✅ `do…until`, `unwind_protect`, `global`/`persistent`, `eval`/`evalin`/`assignin`, `narginchk`/`nargoutchk`, `nargin(f)`. ✅ Multi-row char matrices (`char('a', 'bcd')`, `cellstr`). ✅ Interpreter performance pass (`examples/bench_interp.rs`: element indexing in loops ~100× faster, scalar code 2–3×). ✅ No allocation per scalar in the interpreter's hot paths (scalars travel as plain numbers and are stored in place; scalar loops 3–4× fewer instructions, struct-field updates 6×). ✅ Octave's `+=`, `-=`, `*=`, `/=`, `^=`, `x++`, `x--`, also on `x(i)`, `s.f`, `c{i}`. ✅ Integer classes in the language: integer ranges (`int8(1):int8(3)`, `for` over them), integer indices (`v(int8(2))`), comparisons across integer classes, `isequal` across classes. ✅ Builtin calls on real scalars computed directly (`abs(-k) + max(k, 2)` 4.5× fewer instructions). ✅ Exact int64/uint64 beyond 2^53 (`intmax("int64") - 1`, arithmetic, comparisons, indexing, assignment, concatenation, bit functions). ✅ `{1, @(v) v + 1}` (a space after an anonymous function's parameters does not split the element), `c'` on cell and struct arrays. ✅ Review fixes of 0.5.0 (`crates/numera-core/tests/review_fixes.rs`): `end` inside brackets in an index (`x([1 end])`), `%{ … %}` block comments, function files without a closing `end`, depth limits in the parser and an iterative evaluator for long operator chains (deep input is an error, not a crash), lazy `for` ranges, exact range ends (`0:0.1:0.3`), `%x`/`%o`/`%*d`/C-style `%g` in `sprintf`, `t = tic; toc(t)`; the everyday builtins in `everyday.rs`, one spec per builtin (`flip`, `rot90`, `sub2ind`, `strfind`, `strtok`, `sscanf`, `dec2bin`, `gcd`, `primes`, `nthroot`, `sind`, `func2str`, `str2func`, `structfun`, `plus`/`times`/…, `assert`, `warning`, `input`, `pause`, `fileread`); `format long`/`shortG`/`longG`/`shortE`/`longE`; element assignment into cell, struct and integer arrays in place (filling one in a loop was quadratic) and deletion by mask in linear time; printed output reaches the console while a script runs (`set_output_sink`). A test checks that every name in the side lists (`RAW_CHAR`, `KEEP_CLASS`, …) is a registered builtin. `scripts/octave-oracle.py` runs a corpus of `.m` snippets (`tests/oracle/`) through Numera and GNU Octave and compares them; CI does this on Linux. ✅ Faster function calls: a call's workspace reuses the memory of earlier calls, `nargin`/`nargout` and captured values are read in place (user function ~12000 → ~6100 instructions per call, anonymous ~6500 → ~3200; `tests/benchmarks.rs`). ✅ Exact int64/uint64 in `sum`/`prod`/`cumsum`/`cumprod`/`max`/`min`/`sort` (`int64.rs`), `sprintf`/`fprintf`/`num2str`/`int2str` and MAT v5, v7.3 and HDF5 files. ✅ Output while a run is going in the app, browser mode (kernel `eval_progress`, answered while the code runs) and the MCP server (`notifications/progress` for a call with a `progressToken`). ✅ Struct arrays grow in place (`s(end + 1).f = v`, `s(end + 1) = t`, a new field on an element: 20,000 elements went from 113 s to 0.03 s in a debug build). ✅ `repmat`, `reshape`, `cat`/`horzcat`/`vertcat`, `permute`, `circshift` and `squeeze` on cell and struct arrays; `cell2struct`; `arrayfun`/`cellfun` returning 1×1 structs give a struct array; `[]` joins anything in `horzcat(1, [], 2)`. ✅ Exact int64/uint64 in `unique`, `diff`, `mean` (also `mean(x, "native")` for every integer class) and `%f`/`%e`/`%g`. ✅ Deep recursion is named once in an error message (`in d (256 times): …`). ✅ N-D cell and struct arrays (`cell(2,3,4)`, `cat(3, …)`, `s(1,2,3).a = 1`, indexing, deletion, `size`/`reshape`/`permute`/`squeeze`, `num2cell`/`arrayfun`/`cellfun` keep the shape, page-by-page display); `s(k) = t` with a struct of other fields is an error, as in MATLAB; `struct([])`. ✅ `classdef`, a first step (`classes.rs`): value classes (an object is a struct array tagged with its class) and handle classes (`< handle`, a shared `HandleObj`), in a classdef file on the path or in the running code; `properties` with defaults and `Constant`, the constructor, `methods (Static)`, `obj.m(args)` and `m(obj, args)`, operators through `plus`/`minus`/`mtimes`/`eq`/`uminus`/… methods, a `disp` method, inheritance of properties and methods from a user class; `class`/`isa`/`isobject`/`properties`/`methods`/`ismethod`/`isprop`/`struct(obj)`. ✅ More classdef: `obj = obj@Super(args)` in a constructor (a constructor that does not call it has it called with no arguments first; a class without a constructor passes its arguments to the nearest one above) and `m@Super(obj, …)` in a method; `get.x`/`set.x` methods and `Dependent` properties; validation (`x (1,3) double {mustBePositive, mustBeLessThan(x, 10)}`: size, class with conversion, validator functions); `GetAccess`/`SetAccess`/`Access` (`private`, `protected`, `immutable`) on properties and `Access` on methods, enforced (`MethodCtx` says which class's method is running); arrays of value objects (`p(3) = Point(…)` fills with `Point()`, `[p.x]`, `p(2).x = 1`, `[p1, p2]`, `repmat`/`reshape`, methods get the whole array, `1×3 Point array` display); `@Name` class folders with methods in their own files (also static ones, declared by signature); enumerations (`Color.Red`, members with constructor arguments, `==`, `switch`, `char`, `enumeration`); display shows the properties the caller may read, dependent ones computed (`tests/language_round7.rs`). ✅ MAT v5 saves and loads cell arrays and struct arrays of any contents; MAT v7.3 and HDF5 keep every dimension of N-D cells and struct arrays (`numera-data/tests/nd_containers.rs`). ✅ classdef, round 8 (`tests/language_round8.rs`): `properties`/`fieldnames`/`isprop` list only what the caller may read; arrays of handle objects (`[a, b]`, `h(3) = Sensor(…)`, `[h.value]`, `h(2).value = 5`, `h == b`, `repmat`, `arrayfun`, methods get the array; stored as a struct array tagged with the class, one handle per element, and one element alone is the handle itself; new elements share one default object); `events` blocks, `notify(obj, "E")` and `notify(obj, "E", data)` with data of a class derived from `event.EventData`, `addlistener`/`listener` (an `event.listener` with `Enabled`, `EventName`, `Source`, `Callback`; `delete(lh)` detaches it); several user superclasses (`classdef C < A & B`: `obj@A(…)` and `obj@B(…)`, methods looked up left to right). ✅ Objects in files (`numera-data/tests/objects_in_files.rs`): `save` writes a value or handle object (and arrays and enumeration members, also inside cells) as a struct of its properties tagged with its class: in MAT v5 an `mxOBJECT_CLASS` array, in v7.3 and HDF5 a struct with a `NUMERA_class` attribute; `load` makes the objects again (new handle objects for a handle class). MATLAB reads such files, but gets structs, not objects (a v5 object of a class it does not know as an old-style class loads as a struct with a warning; this was not tried in MATLAB here). ✅ classdef, round 9 (`tests/language_round9.rs`): property events (`properties (SetObservable)` fires `PreSet`/`PostSet`, `GetObservable` fires `PreGet`/`PostGet`; `addlistener(obj, "Prop", "PostSet", cb)`, `src.Name` and `evt.AffectedObject`; a listener's own use of the property fires nothing again); `delete(obj)` runs the class's `delete` methods (its own, then those above), fires `ObjectBeingDestroyed`, and ends the object: using it is an error, `isvalid` is false, it shows as `handle to deleted …`; `copy` for `matlab.mixin.Copyable` (shallow, or the class's `copyElement`, which can call `copyElement@matlab.mixin.Copyable(obj)`); `properties (Hidden)`; `classdef (Abstract)` and `methods (Abstract)` (no objects until a subclass defines them); `dynamicprops` and `addprop`; `metaclass(obj)` and `metaclass("Name")` (a struct tagged `meta.class` with `PropertyList`, `MethodList`, `EventList`). `save` calls a class's `saveobj` on each object and `load` its static `loadobj` (with the struct `saveobj` gave, or the object). ✅ Round 10: `?Name` (the class's `meta.class`), `classdef (Sealed)` and `methods (Sealed)`, `findobj(objs, "Prop", value, …)` and `findprop(obj, "name")`, one listener on an array of objects or on several properties (`addlistener(objs, {"a", "b"}, "PostSet", …)`); folders and files (`mkdir`, `rmdir`, `isfolder`, `isfile`, `filesep`, `pathsep`, `mustBeFile`, `mustBeFolder`; `everyday_text.rs`), cutting text (`extractBefore`, `extractAfter`, `extractBetween`, `insertBefore`, `insertAfter`, `splitlines`, `newline`), `isStringScalar`, `convertStringsToChars`, `convertCharsToStrings`, `mustBeTextScalar`, `mustBeNonzeroLengthText`; `mustBeText` takes a cell array of text, `display(x)` shows the variable's name, `genpath` gives character text ending in `pathsep` and `addpath`/`rmpath` skip empty entries. ✅ Round 11: `inputname` (calls of user functions note their argument names; a function keeps them only if it uses `inputname`), `mfilename` (the running file's path is kept in its `Origin`; `numera script.m` and `run` set it), `evalc`, `validatestring`, `count`, `reverse`, missing strings (`string(missing)`, `<missing>` in displays, `ismissing`, `strlength` NaN, `==` false, `+` missing; a string array grown by assignment fills with `<missing>`; `extractBefore`/`extractAfter` give it when the pattern is not found; stored as the reserved text `strings::MISSING`), `findobj` with `-or`, `-xor`, `-not` and `-regexp`; files: `dir` (with `*`, `?` and `**`), `ls`, `copyfile`, `movefile`, `delete` of files, `type`, `tempname`, `what`, `fileattrib` (and command syntax with paths for them); `fprintf`/`sprintf` take string arrays; a function file written while code runs is found. ✅ Round 12: `eraseBetween`, `replaceBetween` (patterns or positions, `"Boundaries"`); `set`/`get` for classes derived from `matlab.mixin.SetGet` (`get(h)` as a struct, `get(h, {…})`, `set(h)` listing, `set(h, s)` with a struct, partial names in any case, object arrays; through the usual property checks and set methods; graphics `set`/`get` unchanged); `inputname` in method calls, `obj.f(x)` and `f(obj, x)`, also when the method shares a builtin's name; `["a" NaN]` and `["a" missing]` give a missing string; missing strings round-trip through MAT files and are written as empty fields (CSV), empty cells (Excel) and null (Parquet, `jsonencode`), which read back as `""`. ✅ Round 14: `readtable(..., "TextType", "string")` reads empty text fields back as missing strings for every file type (categorical columns excepted), so missing strings survive CSV, Excel, Parquet and Arrow files; `string({"a", NaN, 2})` turns a cell of text and numbers into strings (NaN missing). ✅ Copy-on-write matrices: `Matrix::data` is a `cow::Data`, shared between copies until one of them changes it (one element kept inline, so a scalar needs no allocation); passing a large matrix to a function, `B = A` or putting it in a cell copies a reference (a 500×500 matrix through a function: about 95% fewer instructions per call; scalar loops unchanged within 2%, `examples/bench_interp.rs`). ✅ Ordering string arrays (`string_order.rs`): `sort` (stable, with indices, `"descend"`, `"MissingPlacement"`), `issorted` and `sortrows` on string arrays and cell arrays of text, and `<`, `<=`, `>`, `>=` between texts, all by character codes; missing strings sort last ascending and first descending, compare false, and are each distinct in `unique` and never members in `ismember`. Growing an array by `x(end+1) = v` appends in place when the data is not shared. ✅ Gap check, round 15: `erase`, `deblank`, `strjust`, `isstrprop`, `regexptranslate`, `isvarname`, `matlab.lang.makeValidName`/`makeUniqueStrings`, `dec2base`/`base2dec`, `readlines`/`writelines` (`everyday_text.rs`); `isequaln`, `builtin`, `colon`, `nthargout`, `celldisp`, `orderfields`, `validateattributes`, `MException`/`throw`/`throwAsCaller`/`getReport`, `lastwarn`, `getenv`/`setenv`, `ispc`/`isunix`/`ismac`/`computer`/`version`, `now`/`date`/`clock`/`etime` (`everyday_lang.rs`); a builtin with a dotted name (`matlab.lang.…`) is called when its first part is not a variable. ✅ Round 16: `dictionary` (`dict.rs`; a value, entries in insertion order, `keys`/`values`/`isKey`/`remove`/`insert`/`lookup`/`entries`/`types`/`configureDictionary`; a dictionary held by one variable takes new entries in place, so building one in a loop is linear), `onCleanup` (`cleanup.rs`: the object's `Drop` queues its function, run after the statement or when the function's workspace goes; `cancel`), `typecast`, `datenum(y, m, d, …)` and of date vectors, `fread`/`fwrite` (precisions, `=>` classes, skip, byte order) and `fscanf` in `fileio.rs`, `sscanf` with `[A, count, errmsg, nextindex]` and `[m n]` sizes; pattern objects (`pattern.rs`: `digitsPattern`, `lettersPattern`, `wildcardPattern`, boundaries, `optionalPattern`, `asManyOfPattern`, … joined with `+` and `|`) in `extract`, `contains`, `startsWith`, `endsWith`, `matches`, `count`, `replace`, `erase`, `split`, `extractBefore`/`After`/`Between`; a caught error is an `MException` object (a struct of that class: fields still read as before) with `cause`, `ME.rethrow()`, `ME.getReport()`, `addCause`. Next: from the gap check, still missing: `subsref`/`subsasgn`/`substruct`, `system`/`dos`/`unix` (waits for the user), `swapbytes`/`bitcmp`, `strvcat`, `cputime`, `isdiag`/`istril`/`istriu`, `localfunctions`, `keyboard`; `MException.stack` is a cell of function names, not MATLAB's struct array; `\n` in double-quoted strings (Numera turns it into a new line; MATLAB keeps it as written; waits for the user); `++`/`--` inside expressions stays out (it conflicts with MATLAB's `a ++b`). |
| **1b — Core numerics** | Everyday functions that m-script users expect; comes before phase 8 and the images and maps of phase 3. ✅ **signals** (`fft`/`ifft` of any length, `fft2`, `fftshift`, `filter`, `filtfilt`, `conv` shapes, `deconv`, `xcorr`, `butter`/`cheby1`/`cheby2`/`ellip`, `fir1`, `bilinear`, `freqz`/`freqs`, `periodogram`/`pwelch`/`spectrogram`, windows; in `numera-core/src/signal`). Next: ✅ **interpolation and fitting** (`interp1`, `interp2`, `spline`, `pchip`, `makima`, `ppval`, `griddedInterpolant` in 1-D and 2-D, `polyfit` with `S`/`mu`, `residue`, `polyder`, `polyint`; in `numera-core/src/numeric`), ✅ **integration and ODEs** (`integral` with infinite limits, `quadgk`, `integral2`, `integral3`, `cumtrapz`; `ode23`, `ode113` (variable-order Adams–Bashforth–Moulton, orders 1–12), stiff `ode15s` (Rodas4) and `ode23s` in the language on the simulator's solvers with `odeset`, events, mass matrices and Jacobians, `deval` (a degree-6 interpolant through each step's own dense output); in `numera-sim/src/lang_ode.rs`; `ode15i`, `decic` and singular mass matrices in `ode15s` on a variable-order BDF solver for index-1 DAEs (`numera-sim/src/dae.rs`, phase 9 M8); ✅ `interp3`, `interpn`, `ndgrid` and N-D `griddedInterpolant` (tensor-product linear, nearest, cubic, pchip, spline, makima; `numeric/interpn.rs`)), ✅ **root finding and optimization** (`fzero`, `fminbnd`, `fsolve`, `fminsearch`, `fminunc`, `lsqnonlin`, `lsqcurvefit`, `linprog`, `quadprog`, `fmincon`, with `optimset`/`optimget`/`optimoptions`, MATLAB's exit flags, output structs and multipliers; ✅ `intlinprog` (branch and bound on the simplex, `optim/milp.rs`), `fminimax` and `fgoalattain` (goal attainment on `fmincon`'s SQP, `optim/goal.rs`); next: interior-point `linprog`/`quadprog` for large sparse problems), ✅ **linear algebra** (`triu`/`tril`, `blkdiag`, `kron`; real and complex `schur`, `hess` incl. `hess(A,B)`, `qz` (complex and `"real"`), generalized `eig(A,B)`, `ldl` (Bunch–Kaufman), `balance`, pivoted and full/economy `qr`; `null` (incl. `"r"`), `orth`, `rref`, `logm`, `sqrtm`, `funm` (Schur–Parlett), `givens`, `subspace`; ✅ `ordschur` (Bai–Demmel swaps of real 2×2 blocks), `rcond`, `expm` of complex matrices (`linalg_more.rs`); solvers `linsolve`, `lsqminnorm`, `lsqnonneg`, `sylvester`; matrix builders `toeplitz`, `hankel`, `vander`, `circshift`, `compan`, `hilb`, `magic`; in `linalg.rs`/`linalg_cmds.rs`; ✅ `qz` eigenvector outputs `V`, `W` and `ordqz` (direct block swaps by a generalized Sylvester equation; `linalg_qz.rs`); the iterative solvers `pcg`/`gmres`/`bicgstab` are in phase 8), ✅ **sets and text** (`unique` with `"stable"`/`"rows"`/`[C, ia, ic]`, `ismember`, `union`, `intersect`, `setdiff`, `setxor` on numbers, text and table rows; `regexp`/`regexpi`/`regexprep` on `fancy-regex` with MATLAB's outputs and options; `pad`, `strip`; string functions take cell arrays of text), ✅ **statistics and special functions** (`randi`, `randperm`, `mode`, `prctile`, `quantile`, `iqr`, `skewness`, `kurtosis`, `zscore`, `cov`, `corrcoef`, `cummax`/`cummin`, `movmean` and the other moving windows, `regress` with intervals, `fitlm`; `gamma`, `gammaln`, `gammainc`, `beta`, `betainc`, `erfinv`, `factorial`, `nchoosek`, Bessel functions of real order; normal, t, chi-square, F, exponential, uniform, Poisson and binomial pdf/cdf/inv, tested against tabulated values; ✅ `accumarray`, `histc`, `grpstats`, `ttest`/`ttest2`, `anova1` (`stats/groups.rs`); ✅ `ranksum`/`signrank` (exact and normal, `stats/rank.rs`), `anovan` (type 1, 2 and 3 sums of squares, `stats/anovan.rs`), `grpstats` on tables and several grouping variables, `fitlm` with Wilkinson formulas and categorical predictors (`stats/fitlm.rs`); in `numera-core/src/stats/`. ✅ `compose` and `textscan` (on text; `textfmt.rs`). ✅ `kruskalwallis` (`stats/groups.rs`). ✅ Everyday numerics (`everyday_numeric.rs`): `range`, `bounds`, `mad`, `rescale`, `normalize`, `vecnorm`, `maxk`/`mink`, `issorted`, `perms`, `ismissing`/`rmmissing`/`fillmissing`, `islocalmax`/`islocalmin`, `detrend`, `discretize`, `pdist`/`pdist2`/`squareform`, `pagemtimes`/`pagetranspose`, `cbrt`, `sinc`, `polyvalm`; random numbers `normrnd`, `unifrnd`, `exprnd`, `binornd`, `poissrnd`, `randsample`, `gamrnd`, `betarnd`, `chi2rnd`, `trnd`, `lognrnd`; `evalfr` and `freqresp` (complex N-D) for LTI models. ✅ Data analysis (`everyday_data.rs`): `findpeaks` (prominence, width, height, threshold, distance), `smoothdata` (moving mean and median, Gaussian, lowess, loess, Savitzky–Golay), `isoutlier`/`filloutliers` (median, mean, quartiles, Grubbs, moving windows), `histcounts2`, `kmeans` (k-means++, replicates, city block), `pca`, `mvnpdf`, `griddata` (linear on a Delaunay triangulation, nearest, v4), `multcompare` after `anova1` (Tukey–Kramer on the studentized range, Bonferroni, Dunn–Šidák, Scheffé, LSD). ✅ Round 6: `delaunay`, `scatteredInterpolant` (linear, natural, nearest; extrapolation linear/nearest/none; settable properties) and `griddata` "natural" (Sibson) and "cubic" (Clough–Tocher as SciPy) on the PDE mesher's Delaunay triangulation (`scattered.rs`, `pde/mesh.rs::triangulate`); `fitdist`/`makedist` distribution objects (normal, lognormal, exponential, gamma, Weibull, beta, Rayleigh, Poisson, binomial, uniform) with `pdf`/`cdf`/`icdf`/`random`, `paramci`, `negloglik` and `mean`/`median`/`std`/`var`/`iqr` (`stats/fitdist.rs`); `fitlm`/`regress` on rank-deficient designs (column-pivoted QR, as MATLAB); `multcompare` after `kruskalwallis`; `resample` (MATLAB's Kaiser-windowed design); `isoutlier` "gesd"; `smoothdata` "rlowess"/"rloess". ✅ The numeric `gradient` (vectors, matrices, N-D arrays; scalar, per-dimension or coordinate spacing; `[FX, FY, FZ, …]` in MATLAB's order), with symbolic input still going to the symbolic `gradient`. ✅ Round 7: `del2` (MATLAB's edge extrapolation, any spacing), `delaunayTriangulation` (`Points`, `ConnectivityList`, `pointLocation`, `nearestNeighbor`, `convexHull`, `edges`, `neighbors`, `vertexAttachments`, `circumcenter`; `scattered.rs`), `multcompare` after `anovan` (population marginal means from the stored effect-coded coefficients and their covariance, `"Dimension"`), and `everyday_more.rs`: `cart2pol`/`pol2cart`/`cart2sph`/`sph2cart`, `polyarea`, `inpolygon`, `convhull`, `dsearchn`, `unwrap`, `rms`, `peak2peak`, `peak2rms`, the dB conversions, `hilbert`, `interpft`, `ecdf`, `bsxfun`, `quad`/`quadl`/`dblquad`/`triplequad`. ✅ Round 8: `normfit`, `lognfit`, `expfit`, `gamfit`, `wblfit`, `betafit`, `poissfit`, `raylfit`, `binofit`, `mle` (on `fitdist.rs`; gamma, Weibull and beta intervals from the exact observed information), `medfilt1`, `sgolay`/`sgolayfilt`, `findpeaks(y, Fs)`, constrained `delaunayTriangulation` (Sloan's edge insertion) with `isInterior`, and 3-D Delaunay (`delaunay(x, y, z)`, `delaunayn`, 3-D `delaunayTriangulation`; Bowyer–Watson with ghost tetrahedra in `delaunay3.rs`, public for the PDE mesher; the object lives in `deltri.rs`). ✅ Round 9: exact predicates in `delaunay3.rs` (a float filter with an error bound, exact expansion arithmetic when unsure; valid on grids, thin slabs and repeated points, which are listed in `skipped`), with `circumcenter`, so it can replace `pde/delaunay3.rs` (proposal in NOTES); 3-D `scatteredInterpolant` and `griddata(x, y, z, v, xq, yq, zq)` (linear and nearest, `scattered3.rs`); crossing constraints in `delaunayTriangulation` (the crossing point is added, as MATLAB does); `binofit` keeps the shape of x. ✅ Round 10: natural neighbours in 3-D (`griddata` and `scatteredInterpolant`, Sibson's volumes as convex hulls of Voronoi corners, `scattered3.rs`); `smoothdata`'s default window removes a quarter of the data's energy (MATLAB's documented aim), with `SmoothingFactor` and `Degree`; right-censored fits with frequencies (`normfit`, `lognfit`, `expfit`, `raylfit`, `gamfit`, `wblfit`, `mle`, `fitdist`); kernel distributions (`fitdist(x, "Kernel")`) and `truncate` (`stats/fitdist/kernel.rs`). ✅ Round 11: left-censored data and intervals [lower upper] in `mle`; `ksdensity` (pdf, cdf, icdf, survivor, cumulative hazard; weights; plots without outputs); `smoothdata` with `SamplePoints`; 3-D natural neighbours up to the faces of the hull (within 1e-5 of the data's size they are taken that far inside, plus the linear change, so values stay continuous and affine data exact). ✅ Round 12: censored `ksdensity` (Kaplan–Meier weights; the probability past a censored largest value is not placed), `isoutlier`/`filloutliers` with `SamplePoints` (windows in their units, fills at t), `fitdist`/`makedist` for the Logistic, Nakagami (gamma fit of x²), Rician and tLocationScale families (Newton's method; censoring too). Next: `fitdist` for the Burr, Birnbaum–Saunders, inverse Gaussian, generalized extreme value and Pareto families, `ksdensity` in 2-D, `smoothdata` with `SamplePoints` on datetime values; ✅ file identifiers (`fopen`, `fgetl`, `fgets`, `fprintf(fid, …)`, `textscan(fid, …)`, `fseek`, `fclose`; `fileio.rs`), `fullfile`/`fileparts`, `jsondecode`/`jsonencode` (`numera-data/src/json.rs`)), ✅ **arrays** (N-D arrays: creation, `cat`/`reshape`/`permute`/`squeeze`, N-D indexing and assignment, broadcasting, reductions along any dimension, Octave-style page display; integer classes `int8`…`uint64` with saturating arithmetic and MATLAB's mixing rules, `intmax`/`intmin`, `cast`, `idivide`, `bit*`; `single`; MAT v5 and HDF5 keep N-D shapes and classes. Shape lives on `Matrix` (`nd.rs`), classes in `Value::Typed` (`numtype.rs`). ✅ N-D `sort` and `circshift`. ✅ Exact int64/uint64 beyond 2^53 (phase 1). ✅ N-D complex arrays: arithmetic with N-D broadcasting, element functions, `cat`, `permute`, `squeeze`, `flip`, page display), ✅ **argument checks** (builtins reject extra arguments instead of ignoring them; every builtin declares its limit in `arity.rs`). Each function is checked in the Octave-compatibility suite, and the `octave` CI job (required since round 4) runs the corpus in `tests/oracle/` through GNU Octave with its control, signal and statistics packages. |
| **2 — Desktop app** | ✅ Tauri shell: notebook editor, console, variable browser, HTML export, browser mode. ✅ File browser. ✅ Icon toolbar, Help window (guides and function reference), Settings dialog (theme, sizes, start folder, function search path and installed packages). ✅ **Your functions** in the Files tab (function files on the path, click for help, double-click to open) and a "Your functions and packages" help guide. ✅ Export to PDF and ODT. ✅ CI (tests and clippy) and release builds of installers and CLI archives for macOS (Apple Silicon, Intel), Windows and Linux on GitHub Actions. ✅ **Stopping long runs**: Stop button, ⌘./Ctrl+., Esc in the editor, Ctrl+C in the console; the interpreter checks a flag at every block entry (each loop iteration) and function call, and the ODE solvers, optimisers and simulator once per step, ending with "Interrupted" and keeping the workspace (`try` does not catch it). The app and `numera web` answer `interrupt` outside the busy kernel thread; Ctrl+C at the `numera` prompt; a time limit per MCP `eval`. ✅ **Code editor** (`ui/editor.js`, no CodeMirror): line numbers, matching brackets and block keywords, auto-indent and dedent, comment/uncomment and indent/outdent of lines, find/replace across cells, every edit an undo step. ✅ **Code signing and notarization** in the release workflow (macOS Developer ID with notarization and stapling, Windows Authenticode by PFX or Azure Trusted Signing, GPG-signed checksums; `SIGNING_REQUIRED` refuses unsigned tag releases), switched on by repository secrets that are not set up yet (docs/RELEASING.md). ✅ **`numera update`** for the CLI: latest release from the GitHub API, archive checked against `SHA256SUMS.txt`, new binary run once before it replaces the old one; package-managed copies left alone. ✅ **Update manifest**: with the update-signing key secret the release workflow signs the updater artifacts and publishes `latest.json` (`.github/scripts/updater-manifest.mjs`); without it, it logs a notice and skips. ✅ **Automatic updates in the app** (`tauri-plugin-updater`; `updates.rs`, `ui/updates.js`): checks `latest.json` at startup (Settings switch) and from Help ▸ Check for Updates…, shows the notes, downloads and verifies against the public key in `tauri.conf.json` (`requireSignedVersion`), saves open work, installs and restarts. ✅ **File associations** for `.nmd`, `.nm`, `.nsim`, `.nblock` (owner) and `.mo`, `.fmu` (Open With; `.mo` not on Windows, where the installer would make Numera its default): both open as an unsaved diagram through the kernel's `import_model`, the same from a double-click, the Files tab and Open (nothing written until saved). ✅ **Document icons** per file type (`scripts/document-icons.py`): macOS `Info.plist` with the types and their `.icns`, a Windows NSIS hook setting each type's `DefaultIcon`, a Linux shared-mime-info file and hicolor mimetype icons in the `.deb`/`.rpm`; a test keeps them in step with `fileAssociations`. ✅ **One app at a time** (`tauri-plugin-single-instance`): a second start (a double-click on Windows and Linux, `numera-app file.nm` while it runs) hands its files to the running app, which opens them as a double-click would and comes to the front; macOS sends them as an Opened event. ✅ Quit (⌘Q) on macOS closes the main window first, so it asks about unsaved work (tao ends the app at once otherwise); Dock ▸ Quit and logout too (`quit.rs` adds `applicationShouldTerminate:` to tao's app delegate through libobjc: nothing unsaved quits at once, otherwise the quit is cancelled and the close question shown); on Windows the File menu's Quit and on Linux an added File ▸ Quit (Ctrl+Q) do the same; a Windows logout or shutdown asks too (a subclass of the main window answers `WM_QUERYENDSESSION`, which tao does not, and gives Windows a reason to show), while a Linux logout ends the app unasked and relies on the recovery copies. ✅ **Window menu** listing the open notebooks and scripts, block diagrams and plot windows (`window_menu.rs`, `ui/window-menu.js`; rebuilt as a whole on each change, since muda removes items by position and AppKit adds its own to a menu it takes for the windows menu; on Linux own Minimize, Maximize and Close Window items, since GTK greys out the predefined ones). ✅ The release workflow checks that each installer holds the document icons (macOS `.app` resources and Info.plist, the NSIS installer's `.ico` files, the `.deb`'s and `.rpm`'s mime file and postinst). ✅ **What's New** after an update (the notes of every version skipped, from GitHub's release list; offline, the notes of the update installed). ✅ Linux: Settings and Help say how a `.deb`/`.rpm` install updates (password) and that development builds and other installs cannot. ✅ Open block diagrams, the simulation view and the main window's place, size and maximized state come back after a restart (`ui/session.js`; notebook tabs and the other windows' places already did). ✅ The release workflow warns when a kind of signing has only some of its secrets (it is skipped then), naming the missing ones. ✅ macOS entitlements (`Entitlements.plist`, library validation off) for the app and CLI, so a signed or ad-hoc hardened build can still load FMUs; the release checks each signed app and CLI carries it. ✅ **Signing preflight** (`.github/workflows/preflight.yml`, the release's first job and a manual workflow; `.github/scripts/preflight-*`): the Apple certificate, identity and notarization credentials (Apple asked read-only), the GPG key and passphrase, and the update key against `tauri.conf.json`, in a minute, naming the secret at fault without printing it. ✅ **Live data connections** (round 13; `connections.rs`, `mqtt.rs`, `http.rs`, `tls.rs`, `live.rs` in numera-kernel, `ui/connections.js`): stored MQTT, HTTP, serial, UDP and CAN connections in `connections.json` (user-only, names in models, secrets never shown or exported, forgotten when the address changes), an MQTT 3.1.1 client (QoS 0/1, retained, keep-alive, reconnecting, resubscribing) and HTTP polling and sending on the standard library, `mqtts://`/`https://` with rustls (ring) and the system's trust store or a CA file, client certificates; the kernel's `LiveIo` for real-time runs, serving controls always and live blocks only as the run's read/write grant allows and only for trusted models (`live_plan`, `live_set`). ✅ `.github/scripts/updater-pubkey.mjs` writes the update key's public half into `tauri.conf.json` after checking it is one, and CI and the release check the key there. ✅ The update-signing key exists: its secrets are set, the preflight passed and its public half is in `tauri.conf.json` (after 0.9.0; 0.7.0 to 0.9.0 have an empty key, so their users install the first keyed release by hand). ✅ An update tried end to end on macOS with two local builds, a throwaway key and `latest.json` on 127.0.0.1 (docs/RELEASING.md, *Trying an update locally*), with the refusals of a wrong signature, a changed file, a downgrade and a version that is not the signed one. ✅ A `.deb`, `.rpm` or MSI copy is never offered another kind's installer (`artifact_fits` in `updates.rs`; the plugin falls back to the AppImage or NSIS entry): it is sent to the download page; the release fails when the app, NSIS, MSI or AppImage update has no signature and warns for the `.deb` and `.rpm`. ✅ The update dialog says in plain words why an update was refused (`failureText` in `ui/updates.js`). ✅ **Update test** workflow (`update-test.yml`, manual): the same check on Windows (setup and MSI) and Linux (AppImage) with a key made in the job, through the app's `update-selftest` cargo feature (never in releases). ✅ Install and Restart, and quitting, stop running simulations as their Stop button does and wait (`numera_kernel::Runs`, up to 15 s) until live outputs, CAN and serial have sent their safe values and recordings are written; the update asks first when code or a simulation runs (`update_busy`). ✅ **Start-up** measured (`NUMERA_STARTUP_LOG=<file>` writes when Rust setup is done and when the window is ready): a warm start of a release build takes about 0.9 s on an M-series Mac, of which Tauri's build about 0.13 s, the window and WebKit's processes about 0.3 s, loading the page about 0.3 s and Numera's own start (kernel calls, notebook) under 0.15 s; memory with one notebook about 145 MB, of which WebKit's page process 80 MB, its GPU process 22 MB, the app 38 MB (the kernel 2 MB). The help's scripts (a third of the page's code) load when the help is first opened (`ui/help-loader.js`; listed in `index.html` with `type="numera/help"`): 5 MB less, no measurable time. KaTeX loading on first math would save about 8 MB more. Next: run the Update test workflow, then try the first keyed release's update on macOS, Windows and Linux (`.deb`, `.rpm` with their password); check the Windows and Linux document icons on those systems after a release run (the workflow checks the files are in the installers; whether Explorer and the Linux desktops show them needs a look); document icons for the MSI (only the NSIS installer runs the hook; a WiX fragment needs a Windows machine to build and check); try the Windows logout question on Windows (compile-checked only). |
| **2b — User interface** | ✅ Editor tabs for several notebooks and scripts. ✅ Notebook and block diagram side by side in one window; diagram windows placed beside the main window. ✅ An icon bar on plots, inline and in plot windows (save, export data, zoom, reset, edit title, labels, line styles and grid, copy). ✅ An AI chat panel for cloud or local models (OpenAI-compatible such as Ollama and LM Studio, or Anthropic; the key kept on the computer). ✅ Command palette, shortcuts, a resizable and hideable sidebar, labelled icons in the toolbars, the block editor and the cell tools. ✅ Round Sum, Gain and Product blocks, a folding properties panel (§10.4). ✅ Tabs for several block diagrams. ✅ Keyboard cell navigation (command mode). ✅ An assistant that proposes block diagram changes, applied only on the user's click. ✅ Dark plot colours from the renderer (`plot::set_display_theme`; files stay light), wired to the app's theme in every window. ✅ The window layout (sidebar, chat, console, divider) remembered per screen. ✅ Block editor: paste into other subsystems and tabs, Make subsystem (Ctrl/⌘ G) and Expand subsystem (Ctrl/⌘ Shift G). ✅ Physical components inside subsystems (connection ports; one network across the levels). ✅ Plot and diagram windows open where they were on each screen. |
| **3 — Plots & data** | ✅ 20+ SVG plot types (histogram, area, errorbar, stem, pie, boxplot, contour/contourf, imagesc/heatmap with viridis colorbar, surf/mesh, quiver, polarplot), `subplot`, `hold on`, limits, `axis equal`, legend location, line specs, figure size (§6). ✅ Tables with CSV IO, column access, masks, `summary`, `sortrows`, `groupsummary`, joins, plotting from columns (§7). ✅ Parquet and Arrow IPC in `numera-data` (arrow-rs, not Polars: §7), string arrays, PNG/PDF/SVG files (`saveas`, `print`, `exportgraphics`), interactive plots in the app (hover readout, zoom, pan, reset; Bode and other control plots included) (§6). ✅ Dates and durations (`datetime`, `duration`, arithmetic, table columns from CSV/Parquet/Excel, date axes), Excel `.xlsx` and MAT v5 files, `save`/`load` (§7), min-max decimation so 10⁶-point plots stay quick, dragging to rotate 3-D plots, notebook PDF/ODT figures in the PNG fonts (§6). ✅ `violin` and eleven colormaps (`colormap`, `"colormap"` option, `_r`) (§6); time zones for datetimes (IANA zones from the system's TZif files, offsets, `t.TimeZone`, `tzoffset`), HDF5 and MAT v7.3 read and write by hand (`load`, `save -v7.3`, `.h5`) (§7). ✅ Per-series `"Color"` and `"DisplayName"`, dark plot theme, custom colormaps (`colormap(M)`, `jet(n)`…) (§6). ✅ **Images** (§6): `imread`/`imwrite` for PNG, JPEG, TIFF (by hand), GIF, BMP and WebP (8/16-bit), `imshow`/`image` with colormaps and true colour, `imresize`, `imrotate`, `rgb2gray`, `im2double`, `conv2`, `imfilter`, `fspecial`, `imhist`. ✅ Images as H×W×3 `uint8`/`uint16` arrays as in MATLAB (old `{R, G, B}` cells still read), `imfinfo`, `colorbar` on images (§6). ✅ **Maps** (§6): `geoplot`, `geoscatter`, `geodensityplot` with lat/lon axes on equirectangular and Mercator projections, `geobasemap`, `geolimits`, land, coastlines and borders from Natural Earth (bundled, public domain; 1:50m since round 2), GeoJSON import (`readgeojson`, `geoplot(S)`), lat/lon readout in the app. ✅ GeoTIFF (`readgeoraster`, `geotiffwrite`, `geoshow`/`mapshow`), sizes and colours per point (`scatter`/`geoscatter`), filled and value-coloured polygons (`geoplot(S)`, `fill`), tile backgrounds from a local folder (`addCustomBasemap`) (§6); chunked reading of large Parquet and CSV files (`parquetread` with column selection and row filter, `scantable`) (§7). ✅ A finer outline for country-scale maps (Natural Earth 1:50m, 277 KB). ✅ Lazy tables with a query planner: column and row-group pruning, filters and grouping while reading, early stop at `head` (§7). ✅ Lazy joins with a table in memory, `sortrows` (top rows while reading) and `tail` (last row groups) on lazy tables, indexing `L(L.x > 1, cols)` as plan steps, CSV fields that are not needed skipped unparsed (§7). ✅ 3-D plots of tetrahedral meshes and PDE solids (`tetramesh`, `pdeplot3D`, `pdegplot`/`pdemesh` in 3-D, slice planes). ✅ Annotations: `xline`, `yline`, `xregion`, `yregion`, `text` (2-D and 3-D), `subtitle`, `sgtitle`. ✅ `groupsummary` bins by numeric edges named as intervals (`[0, 10)`, …, `[20, 50]`), in memory and on lazy tables. ✅ One colour per tetrahedron (`tetramesh`, `pdeplot3D`'s `ColorMapData`), flat on the outside and on slices. ✅ Faces of different 3-D layers cut where they cross. ✅ `annotation` (arrows, lines, text boxes, rectangles, ellipses in figure units), `patch` (2-D polygons, 3-D faces, `Faces`/`Vertices`), `FaceAlpha` on solids and surfaces (back to front), `pdegplot` of a 3-D model before `generateMesh`, crossing faces within one layer cut too. ✅ TeX in all plot text as MATLAB's default interpreter (scripts, Greek, symbols, `\bf`/`\it`, `\fontsize`, `\color`) with `"Interpreter"` `tex`/`latex`/`none`; two y axes (`yyaxis`, `plotyy`) with zoom, pan and hover in the app; `xticks`, `yticks`, `xticklabels`, `yticklabels`. ✅ `yline`/`yregion` and line handles follow their `yyaxis` side; parametric `surf`/`mesh` with `sphere`, `cylinder`, `ellipsoid`; datetimes on 3-D axes. ✅ `ginput` and `gtext` (running code waits for clicks shown in the app; Stop and Esc end it; an error without a window), `colorbar` location, ticks and tick labels, `histogram` and `bar` of categorical arrays in category order (§6). ✅ colorbar handles (`c.Ticks`, `c.Label.String`) and inside places, categorical axes for `plot`/`scatter` with category names in the hover readout, live `drawnow` in the app, animated GIFs with `exportgraphics(…, "Append", true)` (§6). Next: `ginput` and `drawnow` in a plot's own window; more colorbar handle properties. |
| **4 — Symbolic** | ✅ Part 1: `numera-sym` engine (hash-consed DAG, simplification, `diff`, `int`, `taylor`, `factor`, `solve`, symbolic matrices) and its language bindings, `latex`/`show` of expressions, `tf` ↔ `sym` (§5.1). ✅ Part 2: `limit` (series, one-sided, at ±∞), `laplace`/`ilaplace`/`ztrans`/`iztrans`/`partfrac` (also of `tf`), `dsolve` (constant-coefficient linear of any order, first-order linear, separable, linear systems; initial conditions), assumptions used by `simplify`/`solve`, symbolic functions `syms y(t)` (§5.2). ✅ Parts 3–4: Cauchy–Euler, reduction of order, reducible and nonlinear first-order ODEs; integration heuristics, `erf`; `vpa` in arbitrary precision; `simplify` options, `rewrite`, `combine`; nested-exponential limits; multivariate `factor`; nonlinear systems in `solve` (struct output); `syms f(x, y)` with partial derivatives, `gradient`/`divergence`/`curl`/`laplacian` (§5.3). ✅ Part 5: boundary-value ODEs, Hensel lifting in `factor`, Gröbner bases (`gbasis`, FGLM) used by `solve` (§5.3). ✅ Part 6: exact numbers of any size, `solve` with `'ReturnConditions'` (parameters and conditions), `ilaplace` of non-rational functions (§5.3). ✅ Part 7: Bessel functions, `sinint`/`cosint` and their transforms, Berlekamp–Zassenhaus factoring, domain conditions in `solve`, separable PDEs (`pdsolve`) (§5.3). ✅ Part 8: review fixes (limits of `1^∞` forms, integrals across poles, exponentials in bounded functions, verified `solve` roots, exact powers, principal branch), numeric cross-checks of `int`/`solve`/`limit`, interval assumptions (§5.3). ✅ Part 9: Fourier series in `pdsolve`, `symsum`, rational Risch for exponentials and more elementary integrals, tidy definite results, assumptions at every interpreter entry point (§5.3). ✅ Part 10: Risch algorithm for towers of exponentials and logarithms, with proofs of non-elementary integrals (§5.3). ✅ Part 11: Risch for trigonometric functions (real answers), `rootsum` for residues of degree ≥ 3, proofs with symbolic parameters and their conditions, common bases for fractional exponentials (§5.3). ✅ Part 12: `asin`/`acos` and `√(1 − u²)` through `u = sin θ`, proofs with arctangents, complex and higher-degree residues with trigonometric functions, exact `rootsum` answers in place of floats (§5.3). ✅ Part 13: `sqrt` of quadratics through Euler substitutions, `asin`/`acos` of nonlinear arguments, `atan(tan x)` in trigonometric proofs (§5.3). ✅ Part 14: the algebraic Risch algorithm for one radical (rational part, logarithms at rational places and of sums in the integrand, proofs for elliptic and hyperelliptic integrals), closed forms of `symsum` (§5.3). ✅ Part 15: several square roots in the algebraic Risch algorithm, logarithms at irrational places, Gosper's algorithm and `harmonic` in `symsum` (§5.3). ✅ Part 16: logarithms for cube, fourth and sixth roots, Gosper sums to `Inf`, Zeilberger's algorithm for definite binomial sums (§5.3). ✅ Part 17: definite sums of several hypergeometric terms (Zeilberger to order 3 with Hyper), higher roots with places at infinity and residues of both signs, ranges of fractional powers in `solve` conditions. ✅ Part 18: closed forms of sums checked at their first values (`kroneckerDelta` where they differ), residues in a number field, one radical in a tower of `exp`/`log`. ✅ Part 19: a correctness sweep of `limit`, `dsolve` and the transforms, non-torsion proofs mod primes for genus 1, a logarithm next to a radical, Hyper over quadratic numbers (Fibonacci sums). ✅ Part 20: real forms of `ilaplace`/`dsolve`/sums, transforms of `log`, `erf`, `t^a`, `1/n!`, more first-order `dsolve` types, inequalities in `solve`, `Inf`/`NaN` for divergent definite integrals. Next: residues spanning more than one dimension, genus above 1 |
| **4b — Typesetting & export** | ✅ TeX-math typesetter: `$…$` in plot text, `show()`, `latex()` (§4.1). ✅ Notebook export to PDF via Typst and to ODF `.odt` with MathML formulas, from the CLI and the app (§4.2). ✅ Values in text cells: `{{name}}` typesets a workspace value (inline, or inside `$…$`/`$$…$$`), as computed above the cell, refreshed after runs and baked into exports (`numera_core::notebook::values`). ✅ Typeset results for structs, cells, tables, all LTI forms, complex/integer arrays; `typeset on`; number formats and units in `{{x:.3f}}`, `show`, `latex`; `%tex` in `sprintf`; export templates (article, report, two-column) with a title block from front matter; BibTeX bibliographies with citations in text cells (§4.1, §4.2). ✅ Figure and equation captions, numbers and `@fig:`/`@eq:` cross-references in the app and all exports; author-year citation styles in ODT and HTML (§4.2). ✅ Units, first part: quantities with units, checked arithmetic, conversion, display and typesetting (§3.4). ✅ Table captions and `@tbl:` references in the app and all exports (§4.2); units on plot axes and in table columns; °C and °F with offsets and Δ°C/Δ°F differences (§3.4). ✅ Units through stacking, joins and CSV files (§3.4); LaTeX export of notebooks (`.tex` or `.zip`) from the CLI and the app (§4.2). ✅ Units in Excel, Parquet/Arrow and MAT files and through `groupsummary` (§3.4); `\cite` with BibTeX (natbib and a `.bib` file) in the LaTeX export (§4.2). ✅ Units through `renamevars`, `addvars`, `movevars`, `removevars`, `stack`/`unstack` and `groupsummary` time bins; `T.Properties` (`VariableNames`, `VariableUnits`, `VariableDescriptions`, `Description`) (§3.4); citations in the LaTeX export as BibTeX, biblatex/Biber or written out, chosen in the Export dialog (§4.2). ✅ `unstack` with `AggregationFunction`; `RowNames`, `DimensionNames`, `UserData`; lazy tables' `Properties`; `retime` and `synchronize` with units (§3.4). ✅ `retime`/`synchronize` checked against MATLAB's documentation (methods, missing data, `EndValues`, `IncludedEdge`, bins, N tables, time zones); time zones kept in table columns; row names, descriptions, `UserData` and zones through Parquet, Arrow and MAT files, `WriteRowNames`/`ReadRowNames` for CSV and Excel; setting a lazy table's units (§3.4). ✅ Timetables (`timetable`, `table2timetable`, `timetable2table`, `readtimetable`, `timerange`, `isregular`, `TT.Properties.RowTimes`/`TimeStep`); `T{r, c}`; descriptions, zones and the table's description through `join` and `groupsummary`; datetime and duration columns back from MAT files (§3.4). ✅ Timetables through Parquet and Arrow files (`numera.row_times`; `parquetread`/`featherread` with `OutputType`, `parquetwrite`, `featherwrite`); `lag`, `outerjoin`, `varfun`, `rowfun` (`data::apply`) (§3.4). ✅ Calendar durations (`calmonths`, `caldays`, `calyears`, `calquarters`, `calweeks`, `calendarDuration`; `crate::calendar`) and calendar steps in `retime`, `synchronize`, `lag` and `isregular(TT, "months")`; joins with `LeftKeys`/`RightKeys` and `LeftVariables`/`RightVariables`; `rowfun` with several rows per group; categorical arrays (`categorical`, `categories`, `countcats`, `addcats`/`removecats`/`renamecats`/`mergecats`/`reordercats`, ordinal comparisons; categorical table columns; `data::categorical`) (§3.4). ✅ Concatenation of categoricals and calendar durations (MATLAB's rules for categories and ordinal ones, also in `[A; B]` of tables); categoricals in Parquet/Arrow (dictionary columns, ordered when ordinal), MAT (`writetable`, `save` v5 and v7.3) and CSV (text, with `convertvars`); calendar durations as table columns (all three formats), `between` and `caldiff` (§3.4). ✅ Categoricals and calendar durations in Excel files (text, the types on a hidden sheet) and in lazy tables (group, filter, join, write); `sort`/`sortrows` in category order; `split` and `time` of calendar durations (§3.4). ✅ Export check of this round's output: code and output keep with the figure after them (Typst `sticky`, ODF keep-with-next ending at a figure without a caption); `numera notebook export -o x.html` (the animation plays); colorbar tick labels stay with their ticks when some are out of range. ✅ Tables in exports: printed tables become real tables (`numera-doc/src/tables.rs`), long ones break over pages with the heading repeated (Typst `table.header`, ODF header rows, `longtable`), wide ones are set smaller or turned onto a landscape page; LaTeX export checked block by block; `groupsummary` of datetime and duration columns (eager and lazy), calendar durations back from CSV; alternative text for figures from the plot's title (`Figure::accessible_name`, an SVG `<title>`), the document language (`lang:` in front matter) in PDF, ODF, HTML and LaTeX, tagged headings in the PDF (§4.2). Next: `kroneckerDelta(m, n)` prints as `kroneckerDelta(m - n)` (symbolic session). |
| **5 — Control toolbox** | ✅ `numera-core::control`: LTI values (`tf`, `zpk`, `ss`, `pid`/`pidstd`; continuous/discrete) with conversions and `* + - / ^`, `series`/`parallel`/`feedback`/`minreal` (Krylov/Kalman-decomposition reduction for state space), `pole`/`zero`/`dcgain`, `c2d` (ZOH, FOH, Tustin with prewarping, matched; fractional input delays exact under ZOH; `c2dOptions`)/`d2c`, `step`/`impulse`/`lsim`/`stepinfo`, `bode`/`nyquist`/`nichols`/`sigma`/`pzmap`/`margin`/`rlocus`, `lqr`/`dlqr`/`care`/`dare`/`lyap`, `place` (Ackermann; Sylvester method for several inputs), `ctrb`/`obsv`. MIMO transfer-function matrices (`[G11 G12; G21 G22]`, `G(i,j)`, conversion to and from `ss`), transmission zeros (`tzero`, Rosenbrock pencil via QZ). Time delays (`exp(-T*s)`, `InputDelay`/`OutputDelay`/`IODelay`), exact in `step`/`impulse`/`lsim`/`bode`/`margin` (fractional-step ZOH), `pade`; delays inside loops are exact too (`control/delay.rs`: an LFT of a delay-free core and pure delays, closed-form frequency response, delay-differential simulation with first-order hold; discrete delays become z⁻ᵏ states). Kalman filter (`kalman`, `lqe`, with cross-covariance, continuous and discrete). `pidtune` (P…PIDF, continuous and discrete plants, loop shaping toward a crossover and phase margin). `allmargin` (every crossing, delay margins), `loopsens`. Identification: `arx` (least squares), `tfest` (output-error Levenberg–Marquardt from an ARX start), `oe`, `armax` (prediction-error minimisation), `compare`/`predict`/`resid`. Reduction: `hsvd`, `balred` (square-root balanced truncation, DC matching). Control plots work with the app's interactive zoom/hover. Log axes and stacked panels in the SVG renderer. `allmargin`/`loopsens` also return MATLAB-style structs. **Robust control** ✅: `norm(G, 2)`/`norm(G, Inf)`, `hinfnorm` (Hamiltonian two-step), `hankelsv`, `lft`; `hinfsyn` (Glover–Doyle central controller with γ-iteration, D12/D21 regularization), `h2syn`, `mixsyn`, `ncfsyn`. Uncertain systems (`control/uncertain.rs`): `ureal`, `ultidyn`, `uss` as an LFT of a state-space core and normalized blocks, closed under `* + - /`, `feedback`, `[ ]`, indexing, `tf(num, den)`/`uss(A, B, C, D)` with uncertain entries (improper intermediates such as `s + k` kept as rational forms), `usample`, `usubs`, `.NominalValue`, `c2d`; other functions use the nominal model. μ analysis (`control/mu.rs`): `mussv`, `robstab`, `robgain`, `wcgain` with D- and mixed real/complex G-scaling upper bounds on a frequency grid and lower bounds from perturbations that are closed into the model and verified (dynamic blocks realized as all-pass interpolants); `step`/`bode` of an uncertain system show the nominal model, random samples and the worst case. **Riccati** ✅: `care`/`dare`, generalized/indefinite `icare`/`idare`, Riccati differential equations for finite-horizon LQR (`lqrfinite`, Hamiltonian exponential with restarts; discrete `dlqrfinite`). **Noise** ✅: seeded `rng` (shared with `usample`), `wgn`, `awgn`, `colorednoise` (pink/brown/blue/violet), `mvnrnd`, process and measurement noise in `lsim`. Frequency-response data (`control/frd.rs`) ✅: `frd` from data (complex vector, cell of matrices for MIMO, Hz option) or from a system, `frdata`, fields; `bode`/`nyquist`/`nichols`/`sigma`/`margin`/`allmargin`/`diskmargin` on its own grid (log-magnitude and unwrapped phase interpolated in log ω), arithmetic, `feedback`, `[ ]` and indexing with LTI systems evaluated point by point, delays as phase factors; `tfest(H, np, nz)` (Sanathanan–Koerner iterations, stable poles, Levenberg–Marquardt; continuous or discrete). Disk margins (`control/disk.rs`) ✅: `diskmargin(L)`/`diskmargin(L, σ)`/`diskmargin(P, C)`, loop at a time and multiloop (μ with diagonal complex δ), `wcdiskmargin` (worst case over the uncertainty via `wcgain`). μ ✅: repeated `ultidyn` occurrences are one repeated block I⊗Δ (full D-scales, shared lower-bound perturbations), and occurrences that see the same signal are merged into one (a system used twice, as in `[Wp, -Wp*G; 1, -G]`); direct closed-loop stability checks for dynamic perturbations. `musyn` ✅ (`control/musyn.rs`): D–K iteration with `hinfsyn` and fitted stable minimum-phase scalings (order ≤ 2, Tustin for discrete plants), complex μ in the iteration, mixed μ for the reported robust performance; `lft` keeps the uncertainty. `c2d` of systems with internal delays ✅ (core discretized, delays as z⁻ᵏ shift registers, fractional samples interpolated). `balred`/`hsvd` of unstable systems ✅ (stable/unstable split by the matrix sign function; unstable modes kept, shown as Inf). `logspace`. Numerical robustness (review of 0.5.0, CT-1 to CT-5) ✅: state-space conversions, `minreal`, `dcgain` and frequency responses are independent of time scale and units (balancing, a staircase reduction with relative rank decisions, zeros from the system pencil and the gain from a direct evaluation of D + C(sI − A)⁻¹B), `eig` and `roots` balance first, `margin` counts crossovers at 0 rad/s and the Nyquist frequency and warns when the closed loop is unstable, `bode` phase is the exact factor sum (delays no longer wrapped), `pidtune` handles integrator chains and unstable plants; `tests/control_scale.rs` checks tf↔ss↔zpk round trips and margins against closed-loop poles at time scales from 1e-6 to 1e6. Identification ✅ (round 12): `iddata` (read-only properties, sample and channel selection); MIMO `arx` (diagonal A, or cross terms through a state-space realization; orders as [na nb nk], a ny×(ny+2nu) matrix or name-value) and `tfest` (each output on its own with all inputs together; per-entry poles and zeros). Round 14 ✅: identified models keep a noise model (`Lti::noise`, H with H(∞) = I; `arx` H = A⁻¹, `armax` H = C/A; other operations drop it; `sys.NoiseModel`); `oe` and `armax` (`control/polyest.rs`: each output on its own, ARX / Hannan–Rissanen starts, Levenberg–Marquardt on the prediction errors with F and C kept stable; MISO and diagonal MIMO orders); `compare`, `predict`, `resid` (`control/idpredict.rs`: the fit is MATLAB's NRMSE; models without a noise model predict by simulation, the others through the innovations form realised from [G H], k steps by Kalman prediction up to k − 1 samples back and simulation from there; initial state zero, given or estimated by least squares, default estimated as MATLAB; `resid` plots residual autocorrelation and input cross-correlation with 99 % bands, `R` as covariances); `tfest` with input delays (given, or NaN: whole samples from ARX scans, the fraction by a grid that moves to the minimum and golden-section search on the fit's error; one delay per input, the same for every output); multiloop `wcdiskmargin(L, "mimo")` (`disk.rs`: upper bound from the smallest multiloop margin over instances of the uncertainty (grid of the real parameters, random dynamics, golden-section refinement), lower bound by skewed μ (`mu::skewed_lower`: the disk blocks scaled by α, mixed-μ upper bound per frequency, bisection where it fails)). Checked against data simulated from known systems with noise (Octave's control package has none of these functions). Round 15 ✅: `bj` (Box–Jenkins, `polyest.rs`: D joins the prediction errors (D/C)(y − Σ B/F u); start from `oe` and an ARMA fit of its residuals), time-series models (`ar` by forward-backward or forward least squares, Yule–Walker or Burg; `armax(data, [na nc])` for ARMA; no inputs, shown as y = H e, the fit is the one-step prediction's); `compare` names its models by their variables (`compare` sees its arguments' names, as `table` does); IODelay matrices (`Lti::io_delay`, column-major like `TfMat`, continuous only: a discrete system takes z^-k into its transfer functions; set by hand it stays as given, out of `[…]`, indexing or `append` it becomes input/output delays where it reduces to them; `lft_like()` sends such systems through the exact LFT code of `delay.rs` (`pair_parts` realises each pair with its own delay channel) for step, lsim, freqresp, pade, feedback and products; `c2d` discretizes each pair with its delay; a sum with equal delays keeps them; balred and other delay-free methods refuse), so `tfest` keeps one delay per input-output pair (given or estimated per output). Statistics: `fitdist`/`makedist` for Burr, Birnbaum–Saunders, inverse Gaussian (closed-form fit), generalized extreme value and generalized Pareto (threshold "Theta" fixed, as MATLAB; there is no plain Pareto family, and the error says so); bivariate `ksdensity` (n×2 data: product kernel, bandwidth σ·n^(−1/6) per column, 30×30 grid as `[x1(:) x2(:)]` of meshgrid, pdf or cdf, support per column). The multiloop `wcdiskmargin` test is smaller (a static coupling, a parameter grid as the one-loop reference). Round 16 ✅: `step`, `impulse`, `bode` and `nyquist` of systems with several inputs draw a grid as MATLAB (`grid_layout`, one panel per output row and input column, "From uj to yi"; bode cells stack magnitude over phase) and return N-D arrays (time × outputs × inputs; outputs × inputs × frequencies); `sigma` already draws all singular values in one plot. Uncertain frd models (`control/ufrd.rs`): `frd(usys, w)` keeps the uncertain blocks and replaces the state-space core by its response (`Unc::data`); instances are F(Δ) = P22 + P21 Δ (I − P11 Δ)⁻¹ P12 per frequency (`usample`, `usubs` with every element, `NominalValue`, plots); `robstab`, `wcgain`, `robgain` use μ at the data's frequencies only (complex bound everywhere, mixed bound where it can still matter), as MATLAB does for ufrd; with real parameters alone the μ lower bound finds no destabilizing perturbation at single frequencies; operations on the core (products, feedback, `wcdiskmargin`) refuse with a hint. Recursive identification (`control/recursive.rs`): `recursiveARX` and `recursiveLS` objects (handle objects that are called like functions: `[A, B, yhat] = obj(y, u)` through `Object::call`, or `step(obj, y, u)`) with forgetting factor, Kalman filter, normalized and plain gradient updates, `EstimationEnabled`, `reset`; `rarx` for a whole data set. Nonlinear ARX (`control/nlarx.rs`): `nlarx(data, [na nb nk], fcn)` with a sigmoid network (`idSigmoidNetwork(n)`, the default here) or `idLinear`, fitted on the one-step prediction error (standardized regressors, least squares then Levenberg–Marquardt from units placed on data points, a fixed-seed start so results repeat); `compare` and `predict` take it (simulation from the measured first samples). `nlarx` rather than `nlhw`: its prediction fit is a regression on measured past values, reliable and fast, and NARX is the more used model; `nlhw` needs simulation-error fitting through two nonlinearities. Statistics: censored generalized Pareto fits (theta fixed, k > −1 where the likelihood has a maximum; covariance with zeros for theta); `ksdensity` of n×2 data with `"BoundaryCorrection", "reflection"` (the data mirrored about each finite support end, raw-scale bandwidth, the grid inside the support). Next: MATLAB's default nlarx output function (wavelet network) and `nlhw`; the "simulation" focus for `nlarx`; frame-based input for the recursive estimators; reflection for one-column `ksdensity`; MIMO `nlarx`; DG-K (real-parameter) μ-synthesis, full-matrix D-scales for repeated blocks in `musyn`. |
| **6 — Simulator** | ✅ Graphical editor, subsystems, adaptive (Dormand–Prince) & stiff (Rosenbrock 2(3), Rodas4) solvers, zero-crossing events, multirate discrete blocks, 1-D/2-D lookup tables, dead zone, rate limiter, pulse, backlash, quantizer, MinMax, relational and logic operators, vector signals (mux/demux, MIMO state space), live scopes, parameters as workspace expressions (with model `init` code), From Workspace / From File, script blocks in Numera code, orthogonal wire routing, **state-machine charts** (substates, parallel states, shallow/deep history, entry/during/exit, transitions with events, guards, actions, `after`/`every`, local and output events between states and charts, exactly located triggers, a chart editor with nesting and animation of the active states), codegen for all of them (a scalar subset of Numera translated to C). **Linearizing a diagram** (§8.2a): operating points from the initial state, a simulation snapshot or a steady-state search (`findop`/`trim` with free inputs, output targets and fixed states), `linearize(model, io, op)` between linearization points (input, output, loop transfer, loop openings) giving an `ss` for `bode`, `margin`, `lqr` and `pidtune`; exact derivatives per block, finite differences for script blocks and blocks without a rule, a new transport-delay block kept exact (internal delays), multirate models converted to one sample time; in the block editor linearization points are badges on wires and **Linearize** shows Bode, margins and poles. `frestimate`: frequency responses estimated by simulation (a sine at the input point, the first harmonic of the outputs). **Block libraries** (§8.1a): masked library blocks (`.nblock` files in library folders, or one `.nlib` file) with instance parameters, an icon and `init` code; each library is a palette section; instances link to the library and keep a copy, so models still run when it is missing; expanded into subsystems for the simulator, linearization and C/firmware code; "Make subsystem", "Save as library block" and editing a block in the editor; libraries found next to the model, in the user library folder (Settings) and extra folders. ✅ Charts: condition junctions (paths through junctions tried depth first, taken only as a whole), graphical functions (flow graphs of junctions with loops, called from actions and guards, C functions in the generated code), vector inputs, outputs, variables and parameters (C arrays), in the simulator, the editor and generated C. ✅ Transitions between parallel states (SCXML order: the parallel parent is left and entered again), graphical functions with vector inputs and outputs that read the time. ✅ Round 9: **counts of events** (`count` on a transition: `after(n, E)`) and **default transitions into junctions** (a state's initial substate picked by guarded paths). ✅ Round 10: `duration(C)` in transition guards (the time a condition has held in the state). ✅ Round 11: `duration` in state actions and exact charts (a trigger per condition), **flows inside states** (junctions run after `during`, changing the chart's data; Add flow in the editor), the editor's automatic layout of hand-written charts as a tree (`ui/chart-layout.js`). ✅ Round 12: flows on entry and exit (`"when"` on a state's flow, **Runs after** in the editor), `duration` on segments leaving junctions (it measures in the state the paths leave, or the closest state containing them all; refused on default paths), reductions of vector expressions in generated C, and an exact chart's trigger at an FMU communication point shown in the outputs there. ✅ **Conditional subsystems** (`model.rs` flattening into a hidden `condition` block per subsystem, `engine.rs` gating, `cond.rs` for If conditions): enabled (states and outputs held or reset when disabled, initial outputs), triggered on rising/falling/either edges (zero crossings under the adaptive solvers, exact once per edge), enabled-and-triggered, function-call subsystems driven by a chart's output event, If / Switch Case blocks with action subsystems, and Merge; in simulation, linearization (inactive actions drop out), generated C (gated blocks, held outputs, resets on enable) and the STM32/Raspberry Pi packages, checked by SIL tests. ✅ **Buses** (virtual: one wide signal with a compile-time element structure): Bus Creator (named or nested), Bus Selector (`a.b` paths), through subsystems, outports, unit delays, switches and merges; drawn as thick wires; scopes and logging show element names (`all.motion.pos`; a logged bus is a struct). ✅ Integrator resets under the adaptive solvers compare with the previous major step, so a reset by a Step fires. Examples: `enabled_subsystem`, `triggered_subsystem`, `function_call`, `if_action`, `switch_case`, `buses`, `integrator_reset`. ✅ Conditional subsystems, round 2: continuous states in triggered subsystems (integrating between triggers with the inputs held from the last one, the exact zero-order-hold discretization; linearized as held), transport and variable delays in enabled and triggered subsystems (history kept while inactive, cleared by a reset), in simulation and generated C. ✅ **Bus types** (`bus_types` in the model: elements with width, data type double/single/boolean/int8…uint32 or a nested bus type, unit, description): typed bus creators convert their inputs (integers truncated and saturated), typed inports and outports and subsystem ports are checked; **nonvirtual buses** become `typedef struct`s at the generated C's inports and outports; a bus types table in the model settings and type and ⇄ marks on wires in the editor (`examples/bus_types.nsim`). ✅ Linearization, round 2: **parameter sweeps** (`linearize(model, op, "params", struct(...))`, a cell array of models over the grid) and **linearizing across chart states** (`"charts"`: one model per active-state combination the simulation visits, at the moment it is first reached, charts held). ✅ **Truth tables** (`truth_table.rs`): a block with conditions, decisions (T/F/– per condition) and numbered actions, checked for missing cases and decisions that are never taken (overlaps noted), lowered to a one-state chart, so it simulates and generates C like one; a grid editor that checks as you edit (`examples/truth_table.nsim`). ✅ Round 3: **charts, script blocks and derivative blocks in conditional subsystems** (run while it runs, once per trigger in a triggered one, state kept otherwise and reset on enable; derivatives recorded at the adaptive solvers' trigger events); **nonvirtual buses as C structs inside the model** (a bus creator fills a static struct of the type, bus selectors read it, through subsystem ports; selectors of a typed inport read the input struct) and **at the desktop package's ports** (shadow arrays behind its tables of numbers, converted around each step); **linearization sweeps in the editor** (Sweep: a parameter grid of workspace variables or the chart states; one Bode diagram with a curve per model, a table of margins and stability; the systems as a cell array); **state transition tables** (`state_table.rs`: states as rows with their transitions in priority order, checked and lowered to a flat chart; a table editor; `examples/state_table.nsim`). ✅ Round 4: **exact charts in enabled and action subsystems** and **FMU blocks in conditional subsystems** (co-simulation catches up over the time off, one step per trigger in a triggered one; Model Exchange integrates and handles events only while it runs; exact charts and Model Exchange FMUs stay refused in triggered subsystems, which run only at their trigger); **nonvirtual buses as structs through delays, switches, merges and conditional subsystems** (every block putting one out fills its own struct); **events in state tables** (input, local and output, as a chart's); **sweep view**: a click on a row highlights that model's curves, or shows only them. ✅ Round 5: **struct-typed discrete state** in generated C (unit delays, zero-order holds and merges of a nonvirtual bus keep a static struct of its type, switches choose between structs; no copy back to numbers); **Model Exchange FMUs in triggered subsystems** (integrating between triggers with their own events, the inputs held, outputs taken at the triggers); **FMI 3 Co-Simulation event mode** (steps stop at the FMU's time events, eventHandlingNeeded handled in event mode); **`before`** on chart and state-table transitions (enabled only during the first seconds in the state). Exact charts stay refused in triggered subsystems: their triggers are instants located inside the run, while a triggered subsystem's blocks run only at its own trigger, so there is no instant at which such a trigger could be taken. ✅ Round 9: **FMI 3 clocks in Co-Simulation** (event mode: periodic input clocks ticked with their clocked inputs, output clocks read with `fmi3GetClock`, clocked outputs held between ticks; triggered, countdown and changing input clocks, clocks in Model Exchange and without event mode refused with what is missing); **struct-typed state inside conditional subsystems** (held outputs and resets as structs); **the firmware targets checked**: every board's project of models with struct buses runs its host harness like the simulation and compiles against the firmware tests' stand-ins, and a Model Exchange FMU in a triggered subsystem is refused by name for boards and runs in the desktop's real-time mode. ✅ Round 10: **FMI 3 Scheduled Execution** (interface `"se"`: the model partitions of periodic, triggered and countdown input clocks run in time order and by priority, a triggered clock is a port that ticks when its input rises, countdown clocks the FMU sets through `clockUpdate`, output clocks with their clocked outputs; the Reference FMU `Clocks` runs); **`stepinfo` as MATLAB's** (one struct of RiseTime, TransientTime, SettlingTime, SettlingMin/Max, Overshoot, Undershoot, Peak and PeakTime, options SettlingTimeThreshold and RiseTimeLimits, MIMO struct arrays, the data form `stepinfo(y, t, yfinal, yinit)`). ✅ Round 11: **FMI 3 changing input clocks and intervals set by the importer** (in Co-Simulation and Scheduled Execution: a changing clock ticks at its shift, then when the FMU says, asked with `fmi3GetIntervalDecimal` after each tick, tunable ones too; a fixed or tunable clock without an interval in the description takes it from the block's parameters, set with `fmi3SetIntervalDecimal` in initialization); **countdown clocks in Co-Simulation** (asked in each event mode, ticking once per interval set); **clocks in Model Exchange** (ticks as time events located by the adaptive solvers, a clear error when one falls inside a fixed step; an event of a Model Exchange FMU now always evaluates the model again, so outputs it changes without changing states, clocked ones among them, show at the event's own time); **struct-typed state in fixed-point subsystems**, with the firmware session (its `fixed.rs`: a bus delay inside keeps a struct of raw values, and each bus port of the subsystem has a C conversion), the model's C calling those conversions at the ports: an input port reads the model's struct of the bus into raw values, an output port fills a struct of its own from them (its numbers in y read from that struct), checked by a SIL test (`a_struct_bus_through_a_fixed_point_subsystem_is_converted_at_its_ports`). ✅ Round 12: **each element of a bus in its own fixed-point format**, with the firmware session (its `fixed.rs`, commit c9cf85b merged: a format per leaf from its own range, integer types in whole numbers, overrides by dotted name, raw struct members as wide as their format; buses in `numera codegen --fixed`); `codegen.rs`'s port hook needed no change, checked by a SIL test of a struct bus with a tiny and a large double, an int8, an int16 and a nested bus (`each_element_of_a_struct_bus_keeps_its_own_fixed_point_format_through_the_ports`: integers exact, the rest within each element's own step). Also in round 12: **script blocks with vector inputs, outputs, parameters and state in generated C** (C arrays); **sample-time offsets** (`ts_offset` on any discrete block: hits at offset + k·ts in the fixed-step and adaptive solvers and in C; a unit delay, discrete integrator or rate limiter puts out its initial state until its first hit; inside fixed-point subsystems too, with firmware's ce43e38 merged; not yet in the stand-alone `--fixed` C); **a PDE block, `heat1d`** (`heat.rs`: 1-D heat conduction with a temperature or heat-flux input at each end and an optional source, temperatures at the nodes or at points; pdepe's finite volumes for m = 0 on a uniform mesh give a linear system, so it runs, linearizes exactly and generates C as a state-space block; a fixed-step explicit solver too coarse for its stiffness is refused with the largest stable dt; `examples/heat_rod.nsim`). ✅ Round 13: **live data in real-time runs** (`live.rs`): dashboard controls `knob`, `slider`, `toggle` and `push_button` (tunable constants in a simulation and in C), `live_in` and `live_out` blocks naming a connection (topic, JSON field, initial value, timeout and `new`/`timed_out` status, or sent on change or every period), the model's `dashboard` key kept for the editor; the `LiveIo` trait that the program around the simulator implements (open, read the newest values, write what is due, close; never blocking), through which the CAN and serial blocks get live data too; `simulate_realtime_live` turns the served points into inports written between two steps (no new compilation, about 10 µs a step for 40 points in a debug build), with the unserved ones as in a simulation; `live::Loopback` (the connection `loopback`, no network); `simulate(..., "RealTime", 1)` in the language takes the program's live connections (`live::set_factory`) or the loopback (`"Live", false`: none); `examples/live_dashboard.nsim`. The MQTT/HTTP connections, the dashboard and live CAN/serial/UDP are the desktop, UI and firmware sessions' (design in the sessions' notes, `live-design.md`). ✅ Round 14: **recording and replay of live runs** (`record.rs`): a `Recorder` (to a file, or in memory up to 64 MB) writes what the steps took from live points, at their step, and the parameter changes taken while running, as JSON Lines (`.nrec`: a header of the live points and which were served, then `{k, p, v}` lines, the model at each change, the last step; never addresses or passwords; a step's values all or none); `record::replay` runs the model on it as fast as possible (the runner unpaced) through a `LiveIo` that serves the recorded points and sends nothing, so the signals equal the live run's; a model whose live points differ is refused, one whose parameters changed gets a note; read line by line, so long recordings never fill the memory; `simulate(..., "Record", file|true)` and `simulate(..., "Replay", file|text)` in the language, `record`/`replay` arguments of the kernel's `simulate_model_start` and `recording_info`. **Units on signals** (`units.rs`): a block's `unit` (one, or one per output port) read by the language's unit system, carried along connections (pass-through blocks, integrator ·s, derivative /s, product), checked when compiling with messages naming the connection and, for the same dimension on another scale, the gain to put in; no silent conversion; a model without units is not checked; `info.units` in the language and `units` in the kernel's `check_model`. Also: **the state_space block's fixed-step check** (eigenvalues of A against the Euler or RK4 stability region; a step too large for the fastest decaying mode is refused with the largest one that works), for the PDE session's reduced 2-D models (`pdeReduce` → `ss`). ✅ Round 15: **`nrecread`** reads a recording as data (`record::read_data`: `t`, one per step, and a column per served input point, held between its messages, NaN or the control's setting before the first) for `simfit`, `iddata` and `compare`; **a `pde2d` block** (`pde2d.rs`): a linear 2-D PDE model built by `init` and reduced by `pdeReduce` (value, flux and source inputs, output points, edges and faces, modes, static correction), rewritten into the `state_space` block of its reduced model when the parameters are evaluated (structurally a zero `state_space` of `modes` states), so the engine, linearization and C need nothing new; **speed of large models** (`examples/big_models.rs`, chains of 7 blocks, results bit for bit the same): maps keyed by block index hash with a multiply instead of SipHash (`BlockMap`), derivatives visit only blocks with states, recorded signals are pushed in name order without lookups, an inport looks for a live value only when there are any; 700 blocks rk4 20k steps 0.97 → 0.77 s, 2100 blocks and 300 scopes euler 10k steps 0.70 → 0.43 s, dopri45 0.41 → 0.29 s, ros2 (finite-difference Jacobian, one evaluation of every block per state) 4.7 → 3.3 s. Next for speed: a Jacobian from the block rules (as linearize has) or by coloring for ros2/rodas4, and evaluating only the blocks a state reaches. Next for PDE blocks: nonlinear k(T) and ρ·cp(T) (then no longer a state-space system), a banded C loop instead of the unrolled terms for many nodes, radial (cylinder, sphere: pdepe's m = 1, 2) and 2-D. ✅ Round 16: **`pde2d` on PDE's `reduce_value`** (a `Spec` built from the block's keys, ids checked against the geometry): 3-D models (points [x, y, z], `output_faces` a boundary mean, `output_cells`), systems (`input_equations`, `output_equations`), bit for bit as `pdeReduce` + `ssdata` in init; the kernel's `pde2d_picture` gives PDE's mesh picture and the block's sizes for its icon; a `state_space` column C or D from an expression is read as a column. **The stiff solvers' Jacobian by the model's structure** (`jacplan.rs`, `ode::Groups`): a state moves its block's outputs and those of the blocks it reaches through direct feedthrough, and the rows of the blocks with states that read them; columns without a common row are perturbed together (greedy colouring) and only the blocks a group moves are evaluated, the others keeping one evaluation at the unperturbed point; each entry is computed with the operations of its column alone, so results are bit for bit the same (checksums of `big_models` unchanged); models with conditional subsystems, FMUs, charts, state tables, script blocks or physical networks (Newton starts from the last solution, so fewer evaluations would change the last bits) keep column by column. A Jacobian of 30 or 100 independent loops costs 3 evaluations instead of 61 or 201: on a loaded machine ros2 30 loops 13–16 s → 1.6–2.5 s, ros2 200 states 21.4 → 1.3 s, rodas4 200 states 21.6 → 2.8 s. Next: the network's own sparsity through a per-block structure, with its Newton guess kept as part of the evaluation. **Replay of a changed model**: points matched by block name; each live input of the model must be in the recording, of the same kind and width (a control that was not recorded keeps its setting, recorded inputs the model lacks are noted); the recorded parameter changes apply to the blocks the model left as recorded; a recording keeps its model (connection and topic names replaced), and `simulate(..., "Replay", f, "Compare", true)` / the kernel's `compare` replay that model too: the recorded run and the largest difference of each signal. **Real-time mode:** run a model paced to the wall clock (or a multiple of it) instead of as fast as possible, with live scopes, changing parameters and switches while it runs, and an overrun report when a step takes longer than its sample time; with the serial, CAN and I/O blocks talking to real hardware from the desktop, for test benches and hardware in the loop. Next for libraries: versions and change notes per block, read-only (locked) libraries, parameter dialogs with types and ranges, breaking a link to edit one instance. ✅ Fixes from the 0.5.0 review (§8.2 "Robustness"): adaptive solvers no longer step over crossings of sine-driven signals, fixed-step runs stop with an error naming the block that blew up, malformed models and failed network solves give errors instead of panics or hangs, `.nsim` files have a format version and unknown keys are reported, and `analog_in` can model the 12-bit converter. ✅ Block libraries, round 2: typed and ranged mask parameters with a matching dialog, block versions with change notes shown to the models that use an older one, locked (read-only) libraries, and breaking (and restoring) the link of one instance to edit it in place. |
| **7 — Firmware** | ✅ Target packages for STM32 and Raspberry Pi: a complete project that compiles and runs on the board as it is, with GPIO, PWM, ADC, encoder, CAN (DBC signal packing), serial, I²C and SPI blocks (§9). ✅ Live tuning of parameters on the running board over the serial port. ✅ SIL back-to-back tests (generated C against the simulation). ✅ Desktop target package (macOS, Linux, Windows): a native program with a real-time loop on high-resolution timers, overrun counting, inports/outports over UDP, serial ports, CAN through SocketCAN or UDP, CSV logs and live tuning over UDP, plus a shared library with a `step()` API; built and checked against the simulation in CI on Linux (make, `-Werror`) and Windows (CMake, Visual Studio), and locally on macOS. ✅ Real-time mode in the simulator: fixed-step runs paced to the clock with a speed factor, live scopes, parameter changes taken while running, overrun counting (editor toggle and `simulate(…, "RealTime", speed)`). ✅ Raspberry Pi Pico (RP2040, bare metal, own boot loader and UF2) and ESP32-DevKitC (ESP-IDF) packages with host tests against fake registers and drivers; Arm builds of the STM32 and Pico projects in CI, an ESP-IDF build job. ✅ CAN FD on the Linux targets. ✅ Device presets for common I²C/SPI chips (TMP102, LM75, MCP9808, ADS1115, INA219, MPU-6050, MCP3008/3208, MAX31855, MCP4921). ✅ Scopes on the running target: a triggered capture on the board (ring buffer, up to 8 signals at every N-th step, level trigger with edge, pre-trigger samples, fetched over the tuning protocol), shown in the Live tab. ✅ Fixed-point (Q-format) C for a subsystem (`numera codegen --fixed`): formats from the simulated ranges, integer arithmetic with rounding and saturation, a generated replay test against the simulation within a stated tolerance (16 and 32 bits). ✅ Fixed point in the editor (a per-subsystem setting, the formats on the signals) and in the board projects, for vectors, 1-D lookup tables, discrete transfer functions and blocks at other sample rates. ✅ Live tuning of fixed-point subsystems (scaled integers made on the board from the values that arrive; a version that does not depend on the formats), a word or fraction bits per signal (the editor's table), lookup2d in fixed point, an STM32 fixed-point example. ✅ Live tuning of transfer-function coefficients (`num`/`den`, also in fixed point); nonvirtual buses into and out of fixed-point subsystems. ✅ Test benches (`numera hil`, `firmware/hil.rs`): a subsystem becomes the board's firmware, the rest of the model a real-time desktop program, linked over the serial port, with the expected result (the model with the link's delays); tested with both halves as desktop programs over two pseudo-terminals. ✅ Test benches in lock-step (`--lockstep`: the bench steps on the board's messages, the expected model has a delay on the inputs only; matches it to the link's resolution) and over CAN (`--link can`, a scale per signal). ✅ Round 12: fixed-point bus ports in the board projects and in the stand-alone C, each bus element in its own fixed-point format (integer types in whole numbers), a checklist for the real boards (`docs/HARDWARE-CHECKLIST.md`, with `examples/hil_nucleo.nsim`). Next: going through that checklist on the boards. ✅ Fixes from the 0.5.0 review: time in `double` on single-precision boards, the simulator's pulse edges in C, one fault state (`<model>_fault`, `board_safe_outputs()`, reported over live tuning), tuning checks a block's limits together, model names escaped in comments, reserved file names and C keywords handled; `sources.rs` is the first shared definition of blocks for simulator and C. ✅ Lookup breakpoints and the derivative block's memory in `double` on single-precision boards (times past 2^24 s stay apart); the lookup tables are the second group shared by simulator and C (`lookup.rs`, checked bit for bit). ✅ The rate limiter is the third shared group (`rate.rs`: the sample step, the per-sample bounds and their C, checked bit for bit); charts with junctions, graphical functions and vector data in the generated C. ✅ Sample hits and delays are the fourth (`timing.rs`: step divisors and hits, delay buffer lengths and reads, variable-delay bounds; checked bit for bit, and the C's delay buffer against the simulator's history). ✅ The variable-step hits go through `timing.rs` too, and a fixed-step simulation reads its delays with the C's arithmetic (bit for bit). |
| **8 — PDEs** | Partial differential equations. ✅ **Sparse matrices** (`numera-core/src/sparse/`): `Value::Sparse` (real CSC; the full matrix is built on first use and cached, so every other builtin accepts a sparse argument), `sparse`/`speye`/`spdiags`/`spalloc`/`full`/`issparse`/`nnz`/`nonzeros`/`find`/`spones`/`spfun`/`sprand(n)`/`sprandsym`, `numgrid`/`delsq`/`gallery("poisson"/"tridiag")`; `+ - * .* '`, scaling, indexing and indexed assignment/deletion, `kron`, `diag`, `tril`/`triu`, `sum`, `abs` keep the sparse form; `A\b` and `b/A` by faer's sparse Cholesky (symmetric, positive diagonal), LU, or QR least squares. ✅ **Iterative solvers** `pcg`, `gmres` (restarted, left preconditioned), `bicgstab` with MATLAB's arguments, flags and `[x, flag, relres, iter, resvec]`; A and preconditioners as sparse/full matrices or function handles; `ichol` (IC(0)) and `ilu` (ILU(0)). ✅ **Partial decompositions**: `eigs` (largest/smallest magnitude, largest/smallest real part via Gershgorin shifts, nearest σ by shift-invert with a sparse LU) and `svds` (largest, via the symmetric `[0 A; A' 0]`; smallest by the full SVD) on faer's Krylov–Schur; each pair is checked by its residual and symmetric runs from two start vectors are merged, because faer can repeat a pair and miss a copy of a repeated eigenvalue. ✅ **`pdepe`/`pdeval`** (`numera-sim/src/pdepe.rs`): MATLAB's interface for m = 0, 1, 2; second-order finite volumes in the spirit of Skeel–Berzins (midpoint c, f, s; flux balance per node), Dirichlet ends and c = 0 components as algebraic equations (consistent initial values by Newton), symmetry at r = 0; time stepping by Rodas4 for M·y' = G with a singular diagonal M (`ode::rodas4_mass_step`), banded Jacobian from 3·npde grouped central differences, faer sparse LU on a fixed band pattern. Tested against exp(−π²t) sin(πx) (second order in space), insulated ends, the sphere, a 1-D Poisson problem as an elliptic equation, and MATLAB's two-equation example. ✅ **Finite differences** on rectangular grids (heat, wave, Poisson, advection–diffusion) with sparse matrices and `ode15s`/`ode45`, documented in the help guide and `examples/pdes.nmd` (each checked against an exact solution, with surface and contour plots). ✅ **2-D finite elements** (`numera-core/src/pde/`, round "Next"): a `createpde` model as a handle object (`pde.PDEModel`, `Object::set_property` for `model.SolverOptions.…`); geometry (`geom.rs`) from `decsg` (circles, polygons, rectangles, ellipses as four arcs; set formulas with `+ - *` and parentheses; shapes nested or apart, crossing ones since round 9) or `geometryFromEdges`, edges as lines or elliptic arcs with left/right faces; meshes (`mesh.rs`) by Bowyer–Watson Delaunay with Ruppert-style refinement (encroached boundary segments split, circumcentres of bad or large triangles inserted; 20° minimum angle, `Hmax`), uniform red refinement, P2 midside nodes on curved edges (isoparametric elements); assembly and solvers (`fem.rs`) for m·u'' + d·u' − ∇·(c∇u) + a·u = f with 1/2/3/4-entry c, coefficients as numbers or functions of (location, state), Dirichlet by elimination, Neumann/Robin by edge quadrature; static (Picard iteration when coefficients depend on u), transient by L-stable SDIRK2 (Alexander) with an embedded first-order estimate and factorization reuse (second-order in time systems by the same stages), eigenvalues by Lanczos on (K − σM)⁻¹M with locking and a verification run (dense for ≤ 400 unknowns); `interpolateSolution`/`evaluateGradient` by a bucket-grid point locator, `findNodes`, legacy `initmesh`/`refinemesh`/`assema`; plots `pdeplot` (flat colours per sub-triangle, contours, mesh, `ZData` surfaces), `pdemesh`, `pdegplot` with labels (`Figure.texts`). Tested against exact solutions: P1 L2 error O(h²), P2 O(h³) on a square and an annulus with curved edges; Neumann/Robin, heat and wave modes, the square's eigenvalues π²(j² + k²), face-wise and nonlinear coefficients. ✅ **Sparse `ode15s`** (`numera-sim/src/lang_ode/sparse.rs`): with a sparse Jacobian (matrix or function), `JPattern` (greedy column colouring, grouped central differences) or a sparse `Mass`, Rodas4 factors M/(hγ) − J with faer's sparse LU (in variables scaled by AbsTol); tested on 1-D and 2-D reaction–diffusion with events and a finite-element mass matrix. ✅ **Generalized and function-handle `eigs`** (`sparse/eigs_gen.rs`, `sparse/geneig.rs`): `eigs(A, B, …)` — thick-restart Lanczos in the B inner product for symmetric A with positive definite B (shift-invert by a sparse LU of A − σB), Krylov–Schur Arnoldi with locking and a check run for repeated eigenvalues otherwise; `eigs(afun, n, …)` with `IsFunctionSymmetric`. ✅ **`minres`** (preconditioned Paige–Saunders) and **`lsqr`** (right preconditioner, `afun(x, "transp")`, `lsvec`); **`ichol`** type `"ict"` (left-looking, `droptol`, `diagcomp`) and **`ilu`** types `"crout"`/`"ilutp"` (row ILUT with MATLAB's dropping rules, `udiag`; no pivoting). ✅ **`pdepe`** events (`[sol, tsol, sole, te, ie]`, terminal events) and MATLAB's ξ-points for m > 0: u and uₓ from each interval's steady profile (ln x, 1/x, x² at the origin), node volumes split so that x² is exact too — ln r and 1/r are reproduced on any mesh and the origin keeps second order. ✅ Round 2: systems of equations (`createpde(N)`: MATLAB's coefficient-matrix forms, `EquationIndex`, `"mixed"` conditions; `pde/fem.rs`, tests `fem_systems.rs`), `adaptmesh` (residual indicator, longest-edge bisection; `mesh::refine_marked`, `fem::indicators`, tests `fem_adapt.rs`), the `m` term in `solvepdeeig` (λ²·m·u), complex sparse matrices (`Value::SparseComplex`, parts as two real sparse matrices, `\` through the real block system; `sparse/complex.rs`, tests `sparse_complex.rs`). ✅ Round 3: complex sparse in `eigs` (also a complex sigma) and `pcg`/`gmres`/`bicgstab`/`minres`/`lsqr` through the real form [R −I; I R] (eigenvectors [p; q] map to p + iq, conj(A)'s copies are dropped by complex Gram–Schmidt; `sparse/complex.rs`); `adaptmesh` on nonlinear problems (Picard from the previous round's solution carried to the refined mesh; `fem::solve_static_from`); **3-D** (`pde/solid.rs`, `pde/fem3.rs`, `pde/cmds3.rs`, tests `fem3d.rs`): `multicuboid`/`multicylinder`/`multisphere` geometries as `model.Geometry`, structured tetrahedral meshes (Kuhn's six-tetrahedron split of boxes; a cylinder as an extruded disk mesh with prisms cut by global vertex order; a ball as a cube mapped onto it with the octants mirrored so no tetrahedron has all four vertices on the sphere), linear tetrahedra for scalar equations with isotropic c (4-point rule for a, d, f; Neumann/Robin on faces), static (Picard), transient (SDIRK2) and eigenvalue solvers, `interpolateSolution`/`evaluateGradient` in x, y, z; tested against a linear solution (exact), Poisson in a block, cylinder and ball (O(h²) at the nodes), heat decay e^(−3π²t) and the cube's eigenvalues π²(j² + k² + l²). ✅ Round 4: a **general tetrahedral mesher** and **STL import** (`importGeometry`): `pde/delaunay3.rs` (Bowyer–Watson with a vertex at infinity, so the hull is exact; Morton-ordered insertion, visibility walk, cavities made star-shaped against near-coplanar faces; `tetrahedralize` is public for `delaunayn`), `pde/surface.rs` (closed triangle surfaces: vertex merging, manifold and orientation checks, faces split at 30° feature angles, signed distance by angle-weighted pseudo-normals on a bucket grid, ASCII/binary STL), `pde/mesh3.rs` (BCC lattice inside plus surface samples, Delaunay, tets kept by centroid sign, a conformity check that refines the surface sampling, circumcentre insertion for radius–edge ratio > 2, sliver repair by vertex jiggling); **systems, m ≠ 0, anisotropic c and quadratic tetrahedra in 3-D** (`pde/fem3.rs` rewritten: `Problem3` implements `fem::Disc`, the trait the 2-D solvers are now generic over, so static/Picard, SDIRK2 with second-order-in-time systems and λ/λ² eigenproblems are shared; c as 1, N, 3N, 6N, 9N, N(N+1)/2, N² or 9N² values; 10-node isoparametric tets with midside nodes snapped to spheres and cylinder sides, the default GeometricOrder as in MATLAB; 4-point/36-point collapsed Gauss rules, 6-point triangles); `pde::boundary_surface` gives plots the boundary triangles (6-node faces split in four) and face ids of a 3-D model, results or mesh. Tested: an L-prism from STL reproduces linear solutions, Poisson in an imported icosphere, P2 exact for quadratic solutions (also anisotropic with a Neumann face), a coupled two-equation system, the wave mode cos(√3πt) and natural frequency with m, P2 eigenvalues at O(h⁴). ✅ Round 5 (PDE round 9): **exact predicates** (`numera_core::predicates`: orientation and in-sphere signs by Shewchuk's error-bounded filter with an exact expansion-arithmetic fallback, checked against i128 arithmetic on near-degenerate inputs where plain floating point is wrong in 2.5% of cases) in the mesher's Delaunay (`pde/delaunay3.rs`), which no longer folds or leaves broken adjacency on degenerate input (cavities that cannot be filled are undone and retried; flat tets inside are kept, so the hull has no holes); the mesher (`pde/mesh3.rs`) checks the volume against the surface's, drops flat caps of coplanar surface points, removes the middle one of three collinear edge samples under a sliver, and tries four surface samplings. Quality survey (an ignored test) over a box, the L-prism, an icosphere and an STL torus: worst 12V/(√2·L³) about 0.05, smallest dihedral angle about 4–7°, volumes exact. Accuracy against exact solutions on imported geometry: quadratic u exact with P2 on the L-prism, ball and torus; a smooth u converges, with P2 errors 25–30× below P1. The duplicate 3-D Delaunay in `numera_core::delaunay3` and what the mesher needs from it are written up in NOTES.md. ✅ Round 6 (PDE round 10): the mesher runs on the exact `numera_core::delaunay3` (numerics), so `pde/delaunay3.rs` and `numera_core::predicates` are gone (same meshes, every 3-D test unchanged); **`eigs` on symmetric matrices** by its own thick-restart Lanczos (faer's symmetric Krylov–Schur could loop forever from n ≈ 1000: its re-orthogonalization waits for projections below max(j, 8)·ε·‖w‖, under the rounding of a length-n dot product), a subspace that grows when convergence stalls, and for eigenvalues clustered at an end of the spectrum shift-invert just beyond its Gershgorin bound (the 3 largest of a 100000×100000 tridiagonal [1 2 1], 1e-9 apart: 0.8 s, exact to 1e-15; they never finished before); a centred start vector and an O(n) norm estimate (it was O(n²)). ✅ Round 7 (PDE round 11): **non-symmetric `eigs` with clustered ends** gets the same fallback (a short Krylov–Schur try, then shift-invert just past the Gershgorin bound on Re λ; trusted when the eigenvalues found there are real, otherwise a full Krylov–Schur run decides): the 3 largest of a 10000×10000 tridiagonal [0.998 2 1.002] in 0.16 s, exact (flag 1 after 5.4 s before). Matrices like [0.8 2 1.2] at that size stay flag 1: their eigenvector condition, 1.2^(n/2), is beyond double precision (dense eig is wrong from n ≈ 400). Dense `eig(A, B)` works around a faer 0.24.4 bug in debug builds (an unsigned underflow in QZ's aggressive early deflation panicked for a 200×200 random pencil); its eigenvalues-only QZ cannot be used (it returns zeros). **Modified incomplete factorizations**: `ichol(A, struct("michol", "on"))` (no fill and `ict`) and `ilu(A, struct("milu", "row"|"col"))` (no fill, `crout`, `ilutp`) put the dropped entries on the diagonal so that L·L'·e = A·e, L·U·e = A·e or e'·L·U = e'·A exactly ("col" factors A' and transposes); MIC(0) takes 34 pcg iterations against IC(0)'s 48 on a 58×58 Poisson grid. ✅ Round 8 (PDE round 12): **3-D geometries with several cells** — `multicuboid` with vectors and `"ZOffset"` (stacked or nested blocks, Kuhn tetrahedra on one common grid so every tetrahedron lies in one cell; faces numbered cell by cell, a shared face once) and STL files whose closed parts nest (inclusions: the mesher keeps every cell's tetrahedra on its side of each interface and checks each cell's volume); `specifyCoefficients(…, "Cell", k)` with `location.subdomain` the cell; a two-layer conductor is exact to 1e-15. **`adaptmesh` in 3-D**: the residual indicator with flux jumps across faces, longest-edge bisection with closure (conforming; cells kept; new boundary nodes moved onto curved faces); a sharp Gaussian source ends with error 1.2e-2 on 34k tetrahedra against 3.2e-2 for a uniform 35k. **`ilu` type `ilutp` pivots rows** (column-pivoted ILUT of A', `thresh`): L·U = P·A exactly with droptol 0, |L| ≤ 1; gmres on a random 300×300 with a weak diagonal in 7 iterations. ✅ Round 9 (PDE round 14): **`decsg` with crossing shapes** (`pde/geom.rs` `decsg_crossing`): boundaries that cross or touch are cut where they meet (lines exactly, line–ellipse by the quadratic, ellipse–ellipse by bisection on the implicit function plus touching minima; shared sides kept once) and the minimal regions are the faces of that planar graph (half-edge cycles, holes assigned to the smallest face around them); faces numbered by the first shape containing them, then bottom to top; nested-or-apart shapes keep the old numbering; **`csgdel`** removes borders between faces. **pdeplot** `"ColorLimits"`/`"ZLim"` (fixed scales for frames). **`pdeReduce`** (`pde/reduce.rs`): a linear 2-D model reduced to an `ss` of its lowest modes (A diagonal; positions and velocities when m ≠ 0) with value inputs on edges (a stiff Robin condition q = 10⁶·c/h, so no input derivative), flux and source inputs, outputs at points or as means; the static correction makes the steady state exact through D; designed with the simulator so that its `state_space` block runs it (`[A, B, C, D] = ssdata(sys)` in the model's init) with no engine change. The simulator's `heat1d` block agrees with `pdepe` to 2e-7 on every mesh (`numera-sim/tests/heat_pdepe.rs`). **Animations** (with the plots session; `plot/frames.rs`, `plot_frames.rs`): `F(k) = getframe` in a loop, `movie(F, n, fps)` makes the current figure an animation — each frame its own SVG nested in one and switched by SMIL, so it plays inline in the app and in an SVG file; PNG/PDF show the last frame; `saveas(gcf, "a.gif")` rasterizes the frames and encodes an animated GIF (numera-data, through a hook in `plot/export.rs`); at most 300 frames, no zoom marks. ✅ Round 10 (PDE round 15): **`pdeReduce` for systems and 3-D** — inputs on boundary faces and cells, outputs at [x; y; z] and means over boundary faces or cells, `"InputEquations"`/`"OutputEquations"` for systems (checked against the full transient solve: two exchanging temperatures, a heated cube); a public Rust entry **`numera_core::pde::reduce`** (`Spec`, `reduce_value`, `picture` — a 160×110 SVG of the mesh with inputs and outputs marked, for a block icon) for the simulator's `pde2d` block. **STL parts that touch across faces are cells** (`surface.rs` `touching`): edges where three or more triangles meet are walked around (from a triangle to the one met first turning about the edge into the space behind it), positive shells are cells, the most negative the outside, filling the same shells/parent structure as nested parts; the shared face may be given in each part or once, with the same triangles; parts meeting only along an edge are refused. **Graded 3-D meshes** under STL triangles more than 5× finer than Hmax (`TriSurface::graded`): global levels of interior points, each 1.5× wider spaced and deeper, down to Hmax, then the lattice (a 5120-triangle sphere at Hmax 0.8: needle tetrahedra 98% → 0.1%). The simulator's `pde2d` block (sim, on its branch) calls `pdeReduce` when parameters are evaluated and becomes a `state_space` block. ✅ Round 11 (PDE round 16): **`pde::reduce::inline_model`** (`Inline`: geometry description matrix, set formula, Hmax, m/d/c/a and fixed edges) builds the model for `pde2d` files without an `init` script. **Shared STL faces triangulated differently** (`pde/overlay.rs`, what CAD exports of touching bodies give): coplanar overlapping triangles are cut along each other (each into its intersections with the others, by convex clipping, and the convex pieces of the rest; a shared piece fanned from its lowest vertex so both parts get the same triangles), T-junctions split, each triangle's pieces kept in its place so cell numbers still follow the file; `touching` then makes the cells. **Transient FEM** steps with Alexander's 3-stage L-stable SDIRK of order 3 and an embedded second-order estimate (O(h³); heat in a square: the error stays ~30× under RelTol and it is 3–8× faster than SDIRK2). **`pdepe`** integrates y' = G/M on the differential rows, so c may depend on u, ∂u/∂x and t within a step (error at RelTol 1e-3 on (1 + u²)u_t = u_xx + s: 2.7e-3 → 1.8e-4, the mesh's spatial error). **Structures and fields** set up with the general form; `elasticityC(E, nu[, "plane-stress"/"plane-strain"])` builds the 16/81-value c; `tests/fem_fields.rs` checks uniaxial tension (exact), Kirsch's hole, a twisted shaft (θ = TL/(GJ) to 1.2%) and a coaxial cable (C = 2πε/ln(b/a) to 3e-5). Static solves symmetrize a matrix symmetric to 1e-12 so Cholesky is used (3-D elasticity 2.4× faster). Next: incremental insertion instead of re-tetrahedralizing; `ilutp` drop tolerances relative to column norms; `solvepde` counts a boundary function of location only as nonlinear and solves twice (Picard); overlays of shared faces that are only nearly coplanar (the plane key is rounded to 1e-6 in the normal and 1e-7 of the size in the offset). |
| **9 — Physical modelling** | Plan and milestones: [docs/PHYSICAL-MODELLING.md](docs/PHYSICAL-MODELLING.md). Acausal (Simscape/Modelica-like) modelling in the block editor: components joined by physical ports instead of signal wires, each port carrying an across and a through variable (voltage and current, velocity and force, angular velocity and torque, pressure and flow, temperature and heat flow). **Domains and libraries:** electrical (resistor, capacitor, inductor, sources, diode, switch, op-amp, DC motor), translational and rotational mechanics (mass, inertia, spring, damper, friction, hard stop, gears), hydraulics (pump, pipe, orifice, valve, accumulator), thermal (mass, conduction, convection, radiation), with converters between domains and sensor/source blocks that join physical and signal parts of one model. **Equations:** components written as equations in a small text language (`v = R*i`, `C*der(v) = i`), checked for units; connection equations from the network; index reduction (Pantelides), tearing and alias elimination into a DAE solved by the stiff solvers with a consistent initialization; events for switches and hard stops. **Use:** simulation, `findop`/`linearize`, live scopes and real-time mode like other blocks; C code for the firmware and desktop targets; Modelica (`.mo`) import of a subset of the Standard Library and FMU (FMI 2/3) import and export for exchange with other tools (milestone M9). Needs DAE support (`ode15i`, singular mass matrices) from phase 1b. **Status:** M1–M8 built, then switching states in generated C, planar mechanics (bodies, revolute and prismatic joints, springs, dampers, a rolling wheel, sensors) and M9's FMU exchange: export as FMI 2.0/3.0 Co-Simulation (and Model Exchange for continuous models) from the generated C, import through the FMU block (Co-Simulation, and Model Exchange with state and time events; Real, Integer and Boolean variables), checked by exporting and importing Numera's own models, against a hand-written FMU with events, and against the Modelica Association's Reference FMUs (v0.0.42: co-simulation equal to their shipped results, Model Exchange to the models' exact solutions, Roberts at log-spaced output times, and the same models written in Modelica and imported equal to them to round-off; arrays refused; Clocks run in Scheduled Execution since round 10); Numera's FMI 2 exports pass the FMU Compliance Checker (2.0.4, built from source) and its FMI 3 exports fmusim 0.18's validator, simulating as Numera does (resets at a communication point included), with communication steps of any length (the model keeps its own grid; the outputs between its steps come from a shorter step of its own method); and Modelica import of a subset (models of Standard Library components joined by `connect`, models of the same file or folder used as components or extended, `within`/`import`, initial equations as start values or a steady start, arrays of components, variables and connectors connected element by element, whole or by ranges, `for` loops, `when … reinit` events with `and`/`or`/`not` conditions and `elsewhen`, records, equations linear in one unknown, also with `der` of expressions, systems of linear equations and algebraic loops solved together, if-expressions, `if` equations and `algorithm` sections with `for` loops, whole-array equations such as `der(x) = -k .* x` and `sum`), which also opens `.mo` and `.fmu` files in the editor as new diagrams; the electrical library also has a variable resistor, an ideal op-amp and an ideal transformer, the mechanics speed sources; the Modelica import also maps the conductor, heating resistor, `IdealGearR2T`, heat-flow sensor, thermal resistor, body radiation and the signal blocks Add, Feedback, Product, Limiter, FirstOrder, SecondOrder, TransferFunction, Derivative, PI, PID, Abs, Sign, DeadZone and Pulse, with start values since round 12 (as state spaces), and Ramp, TimeTable, Add3, Max, Min, SlewRateLimiter, FixedDelay and LimIntegrator; the hydraulic library has a double-acting cylinder and a 4/3 directional valve; a pneumatic library (ideal gas, choked flow, 5/2 and 4/3 valves, a cylinder with heat ports; rounds 14 and 15) and `simfit` to fit parameters to measured data (several experiments, initial conditions); networks run in enabled and action subsystems (paused, held or reset with them) and in triggered ones (sampled at the triggers), and library blocks have connection ports; round 15 added a Zener diode, power and potential sensors, a flexible coupling, bearing friction, speed-dependent loads, a thermal resistor and fixed heat flow; round 16 added `time` in component equations with sine and step sources (voltage, current, force, torque), a Brake and a Clutch on stick/slip friction that stays sound at zero normal force, and messages that name the components and equations behind a network that cannot be solved and what to change. |

---

## 12. Project hygiene

- **License:** Apache-2.0 (friendly to companies shipping generated firmware, with a patent grant;
  state explicitly that generated code belongs to the user).
- **CI:** GitHub Actions matrix (windows-latest, macos-latest, ubuntu-latest); `cargo test`,
  `clippy -D warnings`, `--locked`; the desktop app built with `tauri build --no-bundle` on all
  three systems for pull requests; releases with the Tauri bundler. Actions are pinned by
  commit, Dependabot keeps cargo, npm and the actions current, and release jobs restore no
  build cache. The code is not formatted with rustfmt, and CI does not check formatting.
- **Security:** reports go through GitHub's private vulnerability reporting
  ([SECURITY.md](SECURITY.md)); how to build and test is in [CONTRIBUTING.md](CONTRIBUTING.md).
- **Testing:** unit tests per crate; golden tests comparing script outputs with checked-in
  expectations; SIL tests compiling generated C with the host compiler. A small benchmark set
  (`numera-core/tests/benchmarks.rs`: scalar loop, element assignment, cell growth, a 1,000-step
  simulation, `simplify`) fails when one of them gets about 20 times slower.
- **Arrays too large for memory** (`numera-core/src/alloc.rs`, review CR-1/CR-2/CR-6): sizes are
  multiplied with overflow checks and capped at half the computer's memory per array
  (`NUMERA_MAX_ARRAY_BYTES` sets another limit); buffers are reserved with `try_reserve`, so
  `zeros(1e6)`, `x(1e17) = 1` or `cell(1e8)` give an error instead of ending the process.
  Builtins and array operators run under `alloc::guard`, which turns a panic into an error
  ("internal error …, please report it") rather than a crash.
  expectations; SIL tests compiling generated C with the host compiler (CI sets `NUMERA_REQUIRE_CC=1` on
  Linux and macOS, so that they fail rather than skip without one; seeded random parameters per block,
  a single-precision build and a one-hour drift run among them).
- **Docs:** mdBook site; every builtin has `help` text that is also the doc page.
