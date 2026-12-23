//! An FMU in a model: unpacked, its description read, its binary for this computer loaded (or
//! its C sources compiled into one), and instances that the FMU block drives — stepped at
//! its sample time (Co-Simulation), evaluated at the solver's points (Model Exchange), or
//! with their model partitions activated at the ticks of their clocks (FMI 3 Scheduled
//! Execution).

use super::desc::{Causality, Desc, Kind, Var, Version};
use super::dl::Lib;
use super::export::{build_shared, c_compiler, lib_ext, platform, scratch_dir};
use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};

/// The binary of an interface: in the FMU for this computer, or built from its C sources
/// the first time an instance needs it.
struct Binary {
    ident: String,
    found: Option<PathBuf>,
    sources: Vec<String>,
    built: std::sync::OnceLock<Result<PathBuf, String>>,
}

/// An unpacked FMU.
pub struct Fmu {
    pub desc: Desc,
    /// The `.fmu` file.
    pub file: PathBuf,
    /// Where it is unpacked.
    pub dir: PathBuf,
    /// The binary per interface (Co-Simulation, Model Exchange, Scheduled Execution).
    cs_lib: Option<Binary>,
    me_lib: Option<Binary>,
    se_lib: Option<Binary>,
    /// Which variables are the block's inputs and outputs (indices into `desc.vars`).
    pub inputs: Vec<usize>,
    pub outputs: Vec<usize>,
}

impl std::fmt::Debug for Fmu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Fmu({})", self.file.display())
    }
}

impl std::fmt::Debug for Instance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Instance(me: {}, time: {})", self.me, self.time)
    }
}

impl Drop for Fmu {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn unzip(file: &Path, dst: &Path) -> Result<(), String> {
    let bad = |e: &dyn std::fmt::Display| format!("cannot read `{}` as an FMU: {e}", file.display());
    let f = std::fs::File::open(file).map_err(|e| format!("cannot open `{}`: {e}", file.display()))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| bad(&e))?;
    for i in 0..z.len() {
        let mut entry = z.by_index(i).map_err(|e| bad(&e))?;
        let Some(rel) = entry.enclosed_name() else { continue };
        let out = dst.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| bad(&e))?;
            continue;
        }
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p).map_err(|e| bad(&e))?;
        }
        let mut w = std::fs::File::create(&out).map_err(|e| bad(&e))?;
        std::io::copy(&mut entry, &mut w).map_err(|e| bad(&e))?;
    }
    Ok(())
}

/// FMI 3's `sources/buildDescription.xml`: the source files of a model identifier.
fn build_description_sources(xml: &str, ident: &str) -> Vec<String> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let (mut mine, mut out) = (false, Vec::new());
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let get = |n: &str| e.try_get_attribute(n).ok().flatten().and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()));
                match e.local_name().as_ref() {
                    b"BuildConfiguration" => mine = get("modelIdentifier").is_none_or(|m| m == ident),
                    b"SourceFile" if mine => out.extend(get("name")),
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

impl Fmu {
    /// Unpack and read the FMU `file`; find or build its binaries.
    pub fn open(file: &Path) -> Result<Fmu, String> {
        let dir = scratch_dir("import")?;
        unzip(file, &dir)?;
        let xml = std::fs::read_to_string(dir.join("modelDescription.xml")).map_err(|_| format!("`{}` has no modelDescription.xml: is it an FMU?", file.display()))?;
        let desc = Desc::parse(&xml)?;
        let arrays: Vec<&str> = desc.vars.iter().filter(|v| v.array).map(|v| v.name.as_str()).collect();
        if !arrays.is_empty() {
            let more = if arrays.len() > 3 { format!(" and {} more", arrays.len() - 3) } else { String::new() };
            return Err(format!("`{}` has array variables ({}{more}): Numera runs FMUs of scalar variables only", file.display(), arrays[..arrays.len().min(3)].join(", ")));
        }
        let mut f = Fmu { inputs: Vec::new(), outputs: Vec::new(), cs_lib: None, me_lib: None, se_lib: None, file: file.to_path_buf(), dir, desc };
        // a triggered input clock is an input too: it ticks when that input rises
        let triggered = |v: &Var| v.clock.as_ref().is_some_and(|c| c.variability == "triggered");
        f.inputs = f.desc.of(Causality::Input).into_iter().filter(|&i| f.desc.vars[i].kind != Kind::Other || triggered(&f.desc.vars[i])).collect();
        f.outputs = f.desc.of(Causality::Output).into_iter().filter(|&i| f.desc.vars[i].kind != Kind::Other).collect();
        for which in [Iface::Cs, Iface::Me, Iface::Se] {
            let iface = match which {
                Iface::Cs => f.desc.cs.clone(),
                Iface::Me => f.desc.me.clone(),
                Iface::Se => f.desc.se.clone(),
            };
            let Some(iface) = iface else { continue };
            let b = f.binary(&iface.model_identifier, &iface.sources);
            if b.found.is_none() && b.sources.is_empty() {
                continue;
            }
            *match which {
                Iface::Cs => &mut f.cs_lib,
                Iface::Me => &mut f.me_lib,
                Iface::Se => &mut f.se_lib,
            } = Some(b);
        }
        if f.cs_lib.is_none() && f.me_lib.is_none() && f.se_lib.is_none() {
            let here = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
            return Err(format!("`{}` has no binary for this computer ({here}) and no C sources", file.display()));
        }
        Ok(f)
    }

    /// Where the binary of `ident` for this computer is, or which sources make it.
    fn binary(&self, ident: &str, sources2: &[String]) -> Binary {
        // FMI 2 names only `darwin64`; FMUs for Apple silicon (the Reference FMUs, FMPy's) use
        // FMI 3's `aarch64-darwin` there too
        let mut plats: Vec<&str> = platform(self.desc.version).into_iter().collect();
        if self.desc.version == Version::V2 && std::env::consts::OS == "macos" && std::env::consts::ARCH == "aarch64" {
            plats.insert(0, "aarch64-darwin");
        }
        let found = plats.iter().map(|plat| self.dir.join("binaries").join(plat).join(format!("{ident}.{}", lib_ext()))).find(|p| p.exists());
        let sources = match self.desc.version {
            Version::V2 => sources2.to_vec(),
            Version::V3 => std::fs::read_to_string(self.dir.join("sources").join("buildDescription.xml")).map(|x| build_description_sources(&x, ident)).unwrap_or_default(),
        };
        Binary { ident: ident.to_string(), found, sources, built: std::sync::OnceLock::new() }
    }

    /// The binary of an interface: found, or compiled from the sources (once).
    fn library(&self, iface: Iface) -> Result<PathBuf, String> {
        let b = match iface {
            Iface::Cs => self.cs_lib.as_ref(),
            Iface::Me => self.me_lib.as_ref(),
            Iface::Se => self.se_lib.as_ref(),
        }
        .ok_or_else(|| format!("the FMU has no {} interface", iface.name()))?;
        if let Some(p) = &b.found {
            return Ok(p.clone());
        }
        b.built
            .get_or_init(|| {
                let here = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
                let cc = c_compiler().ok_or_else(|| format!("`{}` has no binary for this computer ({here}); its C sources need a C compiler (cc, gcc or clang)", self.file.display()))?;
                // built under another name and renamed when complete: nothing loads half a binary
                let out = self.dir.join(format!("built_{}.{}", b.ident, lib_ext()));
                let part = self.dir.join(format!("building_{}.{}", b.ident, lib_ext()));
                build_shared(cc, &self.dir.join("sources"), &b.sources, &part).map_err(|e| format!("`{}`: compiling its sources: {e}", self.file.display()))?;
                std::fs::rename(&part, &out).map_err(|e| format!("`{}`: cannot place its built binary: {e}", self.file.display()))?;
                Ok(out)
            })
            .clone()
    }

    /// The interface a block with this `interface` (`"cs"`, `"me"`, `"se"` or none: the
    /// first of them the FMU has) runs.
    pub fn iface(&self, interface: Option<&str>) -> Result<Iface, String> {
        let has = |i: Iface| match i {
            Iface::Cs => self.cs_lib.is_some(),
            Iface::Me => self.me_lib.is_some(),
            Iface::Se => self.se_lib.is_some(),
        };
        let others = |not: Iface| {
            let v: Vec<String> = [Iface::Cs, Iface::Me, Iface::Se].into_iter().filter(|&i| i != not && has(i)).map(|i| format!("\"{}\"", i.code())).collect();
            if v.is_empty() { String::new() } else { format!(" (use interface {})", v.join(" or ")) }
        };
        match interface.map(str::trim) {
            None | Some("") => [Iface::Cs, Iface::Me, Iface::Se].into_iter().find(|&i| has(i)).ok_or_else(|| "the FMU has no interface Numera can run".into()),
            Some(i) => {
                let want = [Iface::Cs, Iface::Me, Iface::Se].into_iter().find(|w| i.eq_ignore_ascii_case(w.code())).ok_or_else(|| format!("the interface must be \"cs\", \"me\" or \"se\", not \"{i}\""))?;
                if has(want) {
                    Ok(want)
                } else {
                    Err(format!("the FMU has no {} interface{}", want.name(), others(want)))
                }
            }
        }
    }

    /// Whether a block with this `interface` uses Model Exchange.
    pub fn model_exchange(&self, interface: Option<&str>) -> Result<bool, String> {
        Ok(self.iface(interface)? == Iface::Me)
    }

    /// Whether the FMU runs Scheduled Execution.
    pub fn has_se(&self) -> bool {
        self.se_lib.is_some()
    }

    pub fn has(&self, me: bool) -> bool {
        if me {
            self.me_lib.is_some()
        } else {
            self.cs_lib.is_some()
        }
    }

    /// The number of continuous states (Model Exchange).
    pub fn n_states(&self) -> usize {
        self.desc.derivatives.len()
    }

    /// Whether output `k` of the block depends on input `p` at once (Model Exchange; a
    /// co-simulation's outputs come from its last step).
    pub fn feedthrough(&self, k: usize, p: usize) -> bool {
        let (o, i) = (self.outputs[k], self.inputs[p]);
        match self.desc.output_deps.iter().find(|(v, _)| *v == o) {
            Some((_, Some(deps))) => deps.contains(&i),
            _ => true,
        }
    }

    /// The type and value reference of a parameter (or another settable variable) by name.
    pub fn param_vr(&self, name: &str) -> Result<(Kind, u32), String> {
        let v = self.desc.vars.iter().find(|v| v.name == name).ok_or_else(|| {
            let ps: Vec<&str> = self.desc.vars.iter().filter(|v| v.causality == Causality::Parameter && v.kind != Kind::Other).map(|v| v.name.as_str()).collect();
            format!("the FMU has no variable `{name}` (its parameters: {})", if ps.is_empty() { "none".into() } else { ps.join(", ") })
        })?;
        // an input clock's interval (Kind::Other: checked when the FMU starts)
        if v.kind == Kind::Other && v.clock.is_none() {
            return Err(format!("`{name}` is not a Real, Integer or Boolean variable, or a clock"));
        }
        Ok((v.kind, v.vr))
    }

    /// The type of each of the block's inputs and outputs.
    pub fn input_kinds(&self) -> Vec<Kind> {
        self.inputs.iter().map(|&i| self.desc.vars[i].kind).collect()
    }
    pub fn output_kinds(&self) -> Vec<Kind> {
        self.outputs.iter().map(|&i| self.desc.vars[i].kind).collect()
    }
}

/// An FMU interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Iface {
    /// Co-Simulation: the FMU steps itself.
    Cs,
    /// Model Exchange: Numera's solver integrates the FMU's states.
    Me,
    /// FMI 3 Scheduled Execution: Numera activates the FMU's model partitions at the ticks of
    /// its input clocks.
    Se,
}

impl Iface {
    fn name(self) -> &'static str {
        match self {
            Iface::Cs => "Co-Simulation",
            Iface::Me => "Model Exchange",
            Iface::Se => "Scheduled Execution",
        }
    }
    /// The block's `interface` value.
    fn code(self) -> &'static str {
        match self {
            Iface::Cs => "cs",
            Iface::Me => "me",
            Iface::Se => "se",
        }
    }
}

// ---------------------------------------------------------------- the C interfaces

type Comp = *mut c_void;

#[repr(C)]
struct Callbacks2 {
    logger: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *const c_char, *const c_char),
    allocate: unsafe extern "C" fn(usize, usize) -> *mut c_void,
    free: unsafe extern "C" fn(*mut c_void),
    step_finished: *mut c_void,
    env: *mut c_void,
}

#[repr(C)]
#[derive(Default)]
struct EventInfo2 {
    new_discrete_states_needed: c_int,
    terminate: c_int,
    nominals_changed: c_int,
    values_changed: c_int,
    next_event_time_defined: c_int,
    next_event_time: f64,
}

extern "C" {
    fn calloc(n: usize, size: usize) -> *mut c_void;
    fn free(p: *mut c_void);
}

/// The FMU's messages, for the error of a failed call. FMI 2's logger is variadic: its
/// format string is kept as it is (Numera's FMUs give plain text).
unsafe extern "C" fn log2(env: *mut c_void, _name: *const c_char, status: c_int, _cat: *const c_char, msg: *const c_char) {
    log_to(env, status, msg)
}
unsafe extern "C" fn log3(env: *mut c_void, status: c_int, _cat: *const c_char, msg: *const c_char) {
    log_to(env, status, msg)
}
unsafe fn log_to(env: *mut c_void, status: c_int, msg: *const c_char) {
    if env.is_null() || msg.is_null() || status < 2 {
        return;
    }
    let cell = &(*(env as *const Env)).log;
    if let Ok(mut v) = cell.try_borrow_mut() {
        v.push(CStr::from_ptr(msg).to_string_lossy().into_owned());
    }
}

/// What the FMU's callbacks reach: its messages, and whether it announced a clock change
/// (Scheduled Execution's `clockUpdate`).
struct Env {
    log: RefCell<Vec<String>>,
    updated: Cell<bool>,
}

unsafe extern "C" fn clock_update(env: *mut c_void) {
    if !env.is_null() {
        (*(env as *const Env)).updated.set(true);
    }
}
/// Numera runs one model partition at a time, so nothing preempts one.
extern "C" fn no_preemption() {}

/// The functions of a loaded binary.
struct Api {
    v: Version,
    lib: Lib,
}

impl Api {
    fn f<T: Copy>(&self, name: &str) -> Result<T, String> {
        let p = self.lib.sym(name).ok_or_else(|| format!("the FMU's binary has no function {name}"))?;
        // SAFETY: T is the C function pointer type of `name` in the FMI standard.
        Ok(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&p) })
    }
}

/// A time-based input clock: it ticks at `base + k·interval`. A periodic one has its interval
/// from the description or the block; a changing one (and a tunable one) gets it from the FMU
/// after each tick (`ask`): from then on the ticks count from that tick, and while the FMU does
/// not know it yet the clock does not tick.
#[derive(Debug, Clone)]
struct ClockIn {
    vr: u32,
    interval: Option<f64>,
    base: f64,
    k: u64,
    priority: i64,
    ask: bool,
    /// A countdown clock in Co-Simulation: it ticks once for each interval the FMU gives.
    once: bool,
    name: String,
}

impl ClockIn {
    fn next(&self) -> f64 {
        match self.interval {
            Some(i) => self.base + self.k as f64 * i,
            None if self.k == 0 => self.base,
            None => f64::INFINITY,
        }
    }
}

/// Scheduled Execution: an input clock that ticks when block input `port` rises above 0.
#[derive(Debug, Clone)]
struct Triggered {
    vr: u32,
    port: usize,
    priority: i64,
    before: f64,
}

/// Scheduled Execution: an input clock the FMU schedules itself (it gives the interval from
/// the tick that sets it), and when it ticks next.
#[derive(Debug, Clone)]
struct Countdown {
    vr: u32,
    priority: i64,
    at: Option<f64>,
}

/// The clocks of an FMU that Numera runs: the periodic input clocks, the triggered and the
/// countdown ones (Scheduled Execution), and the output clocks.
#[derive(Debug, Default)]
struct ClockPlan {
    periodic: Vec<ClockIn>,
    triggered: Vec<Triggered>,
    countdown: Vec<Countdown>,
    outs: Vec<u32>,
}

/// The clocks of an FMU's interface that Numera can run: FMI 3 Co-Simulation with event
/// mode (periodic input clocks with their interval in the description) and Scheduled
/// Execution (also triggered and countdown input clocks). A clear error for the others.
///
/// `set`: the intervals the block gives its fixed and tunable input clocks (value reference,
/// seconds); `t0` the start time.
fn clock_plan(fmu: &Fmu, iface: Iface, event_mode: bool, set: &[(u32, f64)], t0: f64) -> Result<ClockPlan, String> {
    let clocks: Vec<&Var> = fmu.desc.vars.iter().filter(|v| v.clock.is_some()).collect();
    let mut plan = ClockPlan::default();
    if clocks.is_empty() {
        return Ok(plan);
    }
    let names = clocks.iter().take(3).map(|v| format!("`{}`", v.name)).collect::<Vec<_>>().join(", ");
    let se = iface == Iface::Se;
    if iface == Iface::Cs && !event_mode {
        return Err(format!("the FMU has clocks ({names}), but its Co-Simulation interface has no event mode (hasEventMode), which Numera needs to tick them"));
    }
    for &(vr, i) in set {
        let v = fmu.desc.vars.iter().find(|v| v.vr == vr && v.clock.is_some()).expect("a clock");
        let var = v.clock.as_ref().map_or("", |c| c.variability.as_str());
        if v.causality != Causality::Input || !matches!(var, "fixed" | "tunable") {
            return Err(format!("the interval of clock `{}` cannot be set: only input clocks with a fixed or tunable interval take one from the block (`{}` is {})", v.name, v.name, if v.causality != Causality::Input { "not an input clock".to_string() } else { var.to_string() }));
        }
        if !(i > 0.0 && i.is_finite()) {
            return Err(format!("the interval of clock `{}` must be a positive number of seconds, not {i}", v.name));
        }
    }
    for v in clocks {
        let c = v.clock.as_ref().expect("a clock");
        match v.causality {
            Causality::Input => {
                let given = set.iter().find(|s| s.0 == v.vr).map(|s| s.1);
                let ask = matches!(c.variability.as_str(), "tunable" | "changing");
                if let Some(interval) = given.or_else(|| c.periodic().map(|p| p.0)) {
                    plan.periodic.push(ClockIn { vr: v.vr, interval: Some(interval), base: t0 + c.shift, k: 0, priority: c.priority, ask, once: false, name: v.name.clone() });
                    continue;
                }
                if c.variability == "changing" {
                    // ticks first at its shift, then when the FMU says
                    plan.periodic.push(ClockIn { vr: v.vr, interval: None, base: t0 + c.shift, k: 0, priority: c.priority, ask, once: false, name: v.name.clone() });
                    continue;
                }
                let port = fmu.inputs.iter().position(|&i| fmu.desc.vars[i].vr == v.vr);
                match (c.variability.as_str(), port) {
                    ("triggered", Some(port)) if se => plan.triggered.push(Triggered { vr: v.vr, port, priority: c.priority, before: 0.0 }),
                    ("countdown", _) if se => plan.countdown.push(Countdown { vr: v.vr, priority: c.priority, at: None }),
                    // Co-Simulation: no tick until the FMU gives an interval (asked in each event mode)
                    ("countdown", _) => plan.periodic.push(ClockIn { vr: v.vr, interval: None, base: t0, k: 1, priority: c.priority, ask: true, once: true, name: v.name.clone() }),
                    (var, _) => {
                        if matches!(var, "fixed" | "tunable") {
                            return Err(format!("input clock `{}` has a {var} interval not given in the description: give it as a parameter of the block (`{} = seconds`)", v.name, v.name));
                        }
                        let why = if var == "constant" { "a constant interval not given in the description".to_string() } else { format!("a {} interval", if var.is_empty() { "missing" } else { var }) };
                        let in_ = if iface == Iface::Me { "with Model Exchange" } else { "in Co-Simulation" };
                        let what = if se {
                            "Numera ticks time-based input clocks (constant, fixed, tunable and changing), triggered ones (from an input of the block) and countdown ones".to_string()
                        } else if fmu.se_lib.is_some() {
                            format!("{in_} Numera ticks time-based input clocks (constant, fixed, tunable, changing and countdown): use interface \"se\" (Scheduled Execution) for triggered clocks")
                        } else {
                            format!("{in_} Numera ticks time-based input clocks (constant, fixed, tunable, changing and countdown); triggered input clocks need Scheduled Execution, which this FMU does not have")
                        };
                        return Err(format!("input clock `{}` has {why}: {what}", v.name));
                    }
                }
            }
            Causality::Output => plan.outs.push(v.vr),
            _ => {}
        }
    }
    Ok(plan)
}

pub struct Instance {
    api: Api,
    comp: Comp,
    pub me: bool,
    /// Co-Simulation: the time the FMU has reached; Model Exchange: the time set last.
    pub time: f64,
    ins: Vec<(Kind, u32)>,
    /// Which inputs change only at events (Integer, Boolean, discrete Real).
    ins_discrete: Vec<bool>,
    /// The time the FMU asked to end the simulation at: from then on it is not called again,
    /// its outputs and states hold.
    pub ended: Option<f64>,
    last_out: Vec<f64>,
    /// After the end, the outputs were read once more and hold.
    out_frozen: bool,
    outs: Vec<(Kind, u32)>,
    nx: usize,
    /// Model Exchange events: the number of event indicators, their values at the last major
    /// point, the next time event, and the discrete inputs as set last (they change only in
    /// event mode).
    n_ind: usize,
    prev_ind: Vec<f64>,
    pub next_time: Option<f64>,
    discrete_u: Vec<f64>,
    /// FMI 3 Co-Simulation in event mode (the FMU has one).
    event_mode: bool,
    /// FMI 3 clocks: the periodic input clocks the importer ticks, the output clocks it reads,
    /// the clocks of each input and output (empty: not clocked), the inputs as set last (a
    /// clocked one goes to the FMU when its clock ticks) and the clocked outputs as read at
    /// their last tick (they hold between ticks).
    clocks_in: Vec<ClockIn>,
    clocks_out: Vec<u32>,
    /// Scheduled Execution: the instance activates model partitions instead of stepping;
    /// its triggered and countdown input clocks; whether initialization is over (inputs set
    /// before that tick nothing).
    se: bool,
    triggered: Vec<Triggered>,
    countdown: Vec<Countdown>,
    running: bool,
    ins_clocks: Vec<Vec<u32>>,
    outs_clocks: Vec<Vec<u32>>,
    last_u: Vec<f64>,
    clocked_out: Vec<f64>,
    env: Box<Env>,
    _cb: Box<Callbacks2>,
    _copy: PathBuf,
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            match self.api.v {
                Version::V2 => {
                    if let Ok(f) = self.api.f::<unsafe extern "C" fn(Comp) -> c_int>("fmi2Terminate") {
                        f(self.comp);
                    }
                    if let Ok(f) = self.api.f::<unsafe extern "C" fn(Comp)>("fmi2FreeInstance") {
                        f(self.comp);
                    }
                }
                Version::V3 => {
                    if let Ok(f) = self.api.f::<unsafe extern "C" fn(Comp) -> c_int>("fmi3Terminate") {
                        f(self.comp);
                    }
                    if let Ok(f) = self.api.f::<unsafe extern "C" fn(Comp)>("fmi3FreeInstance") {
                        f(self.comp);
                    }
                }
            }
        }
        if let Some(dir) = self._copy.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl Instance {
    /// Instantiate and initialize: Model Exchange (`me`) or Co-Simulation, starting at `t0`
    /// with the parameters `params` (value reference, value) and the inputs `u0`.
    pub fn new(fmu: &Fmu, me: bool, t0: f64, params: &[(Kind, u32, f64)], u0: &[f64]) -> Result<Instance, String> {
        Instance::start(fmu, if me { Iface::Me } else { Iface::Cs }, t0, params, u0)
    }

    /// Instantiate and initialize the interface `iface`, as [`Instance::new`].
    pub fn start(fmu: &Fmu, iface: Iface, t0: f64, params: &[(Kind, u32, f64)], u0: &[f64]) -> Result<Instance, String> {
        let me = iface == Iface::Me;
        let se = iface == Iface::Se;
        let src = fmu.library(iface)?;
        // each instance loads its own copy, so that FMUs keeping their state in static
        // variables (one instance per process) can run in several simulations at once
        let copy = scratch_dir("instance")?.join(src.file_name().unwrap_or_default());
        // copied under another name and renamed when complete
        let part = copy.with_extension("part");
        std::fs::copy(&src, &part).and_then(|_| std::fs::rename(&part, &copy)).map_err(|e| format!("cannot copy the FMU's binary: {e}"))?;
        let lib = Lib::open(&copy)?;
        let api = Api { v: fmu.desc.version, lib };
        let desc_iface = match iface {
            Iface::Cs => fmu.desc.cs.as_ref(),
            Iface::Me => fmu.desc.me.as_ref(),
            Iface::Se => fmu.desc.se.as_ref(),
        }
        .expect("checked");
        let name = CString::new(desc_iface.model_identifier.clone()).unwrap_or_default();
        let token = CString::new(fmu.desc.token.clone()).unwrap_or_default();
        let resources = fmu.dir.join("resources");
        let log: Box<Env> = Box::new(Env { log: RefCell::new(Vec::new()), updated: Cell::new(false) });
        let env = &*log as *const Env as *mut c_void;
        let cb = Box::new(Callbacks2 { logger: log2, allocate: calloc, free, step_finished: std::ptr::null_mut(), env });
        let event_mode = iface == Iface::Cs && api.v == Version::V3 && fmu.desc.cs.as_ref().is_some_and(|c| c.has_event_mode);
        // parameters that name clocks are their intervals
        let is_clock = |vr: u32| fmu.desc.vars.iter().any(|v| v.vr == vr && v.clock.is_some());
        let set_intervals: Vec<(u32, f64)> = params.iter().filter(|p| p.0 == Kind::Other && is_clock(p.1)).map(|p| (p.1, p.2)).collect();
        let plan = clock_plan(fmu, iface, event_mode, &set_intervals, t0)?;
        let comp = unsafe {
            match api.v {
                Version::V2 => {
                    let uri = CString::new(format!("file://{}{}", if resources.to_string_lossy().starts_with('/') { "" } else { "/" }, resources.to_string_lossy().replace('\\', "/"))).unwrap_or_default();
                    let f = api.f::<unsafe extern "C" fn(*const c_char, c_int, *const c_char, *const c_char, *const Callbacks2, c_int, c_int) -> Comp>("fmi2Instantiate")?;
                    f(name.as_ptr(), if me { 0 } else { 1 }, token.as_ptr(), uri.as_ptr(), &*cb, 0, 0)
                }
                Version::V3 => {
                    let path = CString::new(format!("{}{}", resources.to_string_lossy(), std::path::MAIN_SEPARATOR)).unwrap_or_default();
                    type Log3 = unsafe extern "C" fn(*mut c_void, c_int, *const c_char, *const c_char);
                    if me {
                        let f = api.f::<unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, bool, bool, *mut c_void, Log3) -> Comp>("fmi3InstantiateModelExchange")?;
                        f(name.as_ptr(), token.as_ptr(), path.as_ptr(), false, false, env, log3)
                    } else if se {
                        type Update = unsafe extern "C" fn(*mut c_void);
                        type Lock = extern "C" fn();
                        let f = api.f::<unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, bool, bool, *mut c_void, Log3, Update, Lock, Lock) -> Comp>("fmi3InstantiateScheduledExecution")?;
                        f(name.as_ptr(), token.as_ptr(), path.as_ptr(), false, false, env, log3, clock_update, no_preemption, no_preemption)
                    } else {
                        let f = api.f::<unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, bool, bool, bool, bool, *const u32, usize, *mut c_void, Log3, *mut c_void) -> Comp>(
                            "fmi3InstantiateCoSimulation",
                        )?;
                        // with event mode where the FMU has one (no early return: steps stop at
                        // its time events instead)
                        f(name.as_ptr(), token.as_ptr(), path.as_ptr(), false, false, event_mode, false, std::ptr::null(), 0, env, log3, std::ptr::null_mut())
                    }
                }
            }
        };
        if comp.is_null() {
            let msgs = log.log.borrow().join("; ");
            if let Some(dir) = copy.parent() {
                let _ = std::fs::remove_dir_all(dir);
            }
            return Err(format!("the FMU could not be instantiated{}", if msgs.is_empty() { String::new() } else { format!(": {msgs}") }));
        }
        let ins = fmu.inputs.iter().map(|&i| (fmu.desc.vars[i].kind, fmu.desc.vars[i].vr)).collect();
        let ins_discrete = fmu.inputs.iter().map(|&i| fmu.desc.vars[i].kind != Kind::Real || fmu.desc.vars[i].discrete).collect();
        let outs = fmu.outputs.iter().map(|&i| (fmu.desc.vars[i].kind, fmu.desc.vars[i].vr)).collect();
        let n_ind = if me { fmu.desc.n_event_indicators } else { 0 };
        let mut it = Instance {
            api,
            comp,
            me,
            time: t0,
            ins,
            ins_discrete,
            ended: None,
            last_out: Vec::new(),
            out_frozen: false,
            outs,
            nx: if me { fmu.n_states() } else { 0 },
            n_ind,
            prev_ind: Vec::new(),
            next_time: None,
            discrete_u: Vec::new(),
            event_mode,
            clocks_in: plan.periodic,
            clocks_out: plan.outs,
            se,
            triggered: plan.triggered,
            countdown: plan.countdown,
            running: false,
            ins_clocks: fmu.inputs.iter().map(|&i| fmu.desc.vars[i].clocks.clone()).collect(),
            outs_clocks: fmu.outputs.iter().map(|&i| fmu.desc.vars[i].clocks.clone()).collect(),
            last_u: u0.to_vec(),
            clocked_out: fmu.outputs.iter().map(|&i| fmu.desc.vars[i].start.unwrap_or(0.0)).collect(),
            env: log,
            _cb: cb,
            _copy: copy,
        };
        unsafe {
            match it.api.v {
                Version::V2 => {
                    let setup = it.api.f::<unsafe extern "C" fn(Comp, c_int, f64, f64, c_int, f64) -> c_int>("fmi2SetupExperiment")?;
                    it.check(setup(it.comp, 0, 0.0, t0, 0, 0.0), "fmi2SetupExperiment")?;
                    let enter = it.api.f::<unsafe extern "C" fn(Comp) -> c_int>("fmi2EnterInitializationMode")?;
                    it.check(enter(it.comp), "fmi2EnterInitializationMode")?;
                }
                Version::V3 => {
                    let enter = it.api.f::<unsafe extern "C" fn(Comp, bool, f64, f64, bool, f64) -> c_int>("fmi3EnterInitializationMode")?;
                    it.check(enter(it.comp, false, 0.0, t0, false, 0.0), "fmi3EnterInitializationMode")?;
                }
            }
        }
        for kind in [Kind::Real, Kind::Integer, Kind::Boolean] {
            let (pv, px): (Vec<u32>, Vec<f64>) = params.iter().filter(|p| p.0 == kind).map(|p| (p.1, p.2)).unzip();
            it.set_typed(kind, &pv, &px)?;
        }
        if !set_intervals.is_empty() {
            let (vr, iv): (Vec<u32>, Vec<f64>) = set_intervals.iter().copied().unzip();
            unsafe {
                let f = it.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *const f64) -> c_int>("fmi3SetIntervalDecimal")?;
                it.check(f(it.comp, vr.as_ptr(), vr.len(), iv.as_ptr()), "fmi3SetIntervalDecimal")?;
            }
        }
        it.set_inputs(u0)?;
        it.discrete_u = it.discrete_inputs(u0);
        unsafe {
            match it.api.v {
                Version::V2 => {
                    let exit = it.api.f::<unsafe extern "C" fn(Comp) -> c_int>("fmi2ExitInitializationMode")?;
                    it.check(exit(it.comp), "fmi2ExitInitializationMode")?;
                    if me {
                        it.event_iteration()?;
                    }
                }
                Version::V3 => {
                    let exit = it.api.f::<unsafe extern "C" fn(Comp) -> c_int>("fmi3ExitInitializationMode")?;
                    it.check(exit(it.comp), "fmi3ExitInitializationMode")?;
                    // Model Exchange, and Co-Simulation with event mode, start in event mode
                    if me || it.event_mode {
                        it.event_iteration()?;
                    }
                }
            }
        }
        if me {
            it.prev_ind = it.indicators()?;
        }
        for c in &mut it.triggered {
            c.before = u0.get(c.port).copied().unwrap_or(0.0);
        }
        it.running = true;
        Ok(it)
    }

    fn check(&self, status: c_int, what: &str) -> Result<(), String> {
        if status <= 1 {
            return Ok(());
        }
        let msgs = std::mem::take(&mut *self.env.log.borrow_mut());
        Err(format!("{what} failed{}", if msgs.is_empty() { String::new() } else { format!(": {}", msgs.join("; ")) }))
    }

    fn set_real(&mut self, vr: &[u32], v: &[f64]) -> Result<(), String> {
        if vr.is_empty() {
            return Ok(());
        }
        unsafe {
            match self.api.v {
                Version::V2 => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *const f64) -> c_int>("fmi2SetReal")?;
                    self.check(f(self.comp, vr.as_ptr(), vr.len(), v.as_ptr()), "fmi2SetReal")
                }
                Version::V3 => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *const f64, usize) -> c_int>("fmi3SetFloat64")?;
                    self.check(f(self.comp, vr.as_ptr(), vr.len(), v.as_ptr(), v.len()), "fmi3SetFloat64")
                }
            }
        }
    }

    fn get_real(&mut self, vr: &[u32]) -> Result<Vec<f64>, String> {
        let mut v = vec![0.0; vr.len()];
        if vr.is_empty() {
            return Ok(v);
        }
        unsafe {
            match self.api.v {
                Version::V2 => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *mut f64) -> c_int>("fmi2GetReal")?;
                    self.check(f(self.comp, vr.as_ptr(), vr.len(), v.as_mut_ptr()), "fmi2GetReal")?;
                }
                Version::V3 => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *mut f64, usize) -> c_int>("fmi3GetFloat64")?;
                    let n = v.len();
                    self.check(f(self.comp, vr.as_ptr(), vr.len(), v.as_mut_ptr(), n), "fmi3GetFloat64")?;
                }
            }
        }
        Ok(v)
    }

    /// Integer and Boolean values of one type, by value references (Integers rounded,
    /// Booleans true above 0.5).
    fn set_typed(&mut self, kind: Kind, vr: &[u32], v: &[f64]) -> Result<(), String> {
        if vr.is_empty() {
            return Ok(());
        }
        let ints: Vec<i32> = v.iter().map(|x| if kind == Kind::Boolean { (*x > 0.5) as i32 } else { x.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32 }).collect();
        let bools: Vec<bool> = v.iter().map(|x| *x > 0.5).collect();
        unsafe {
            match (self.api.v, kind) {
                (_, Kind::Real) => self.set_real(vr, v),
                (_, Kind::Other) => Ok(()),
                (Version::V2, _) => {
                    let name = if kind == Kind::Integer { "fmi2SetInteger" } else { "fmi2SetBoolean" };
                    let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *const i32) -> c_int>(name)?;
                    self.check(f(self.comp, vr.as_ptr(), vr.len(), ints.as_ptr()), name)
                }
                (Version::V3, Kind::Integer) => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *const i32, usize) -> c_int>("fmi3SetInt32")?;
                    self.check(f(self.comp, vr.as_ptr(), vr.len(), ints.as_ptr(), ints.len()), "fmi3SetInt32")
                }
                (Version::V3, _) => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *const bool, usize) -> c_int>("fmi3SetBoolean")?;
                    self.check(f(self.comp, vr.as_ptr(), vr.len(), bools.as_ptr(), bools.len()), "fmi3SetBoolean")
                }
            }
        }
    }

    fn get_typed(&mut self, kind: Kind, vr: &[u32]) -> Result<Vec<f64>, String> {
        if vr.is_empty() || kind == Kind::Other {
            return Ok(vec![0.0; vr.len()]);
        }
        if kind == Kind::Real {
            return self.get_real(vr);
        }
        let mut ints = vec![0i32; vr.len()];
        let mut bools = vec![false; vr.len()];
        unsafe {
            match (self.api.v, kind) {
                (Version::V2, _) => {
                    let name = if kind == Kind::Integer { "fmi2GetInteger" } else { "fmi2GetBoolean" };
                    let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *mut i32) -> c_int>(name)?;
                    self.check(f(self.comp, vr.as_ptr(), vr.len(), ints.as_mut_ptr()), name)?;
                    return Ok(ints.iter().map(|&i| if kind == Kind::Boolean { (i != 0) as i32 as f64 } else { i as f64 }).collect());
                }
                (Version::V3, Kind::Integer) => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *mut i32, usize) -> c_int>("fmi3GetInt32")?;
                    let n = ints.len();
                    self.check(f(self.comp, vr.as_ptr(), vr.len(), ints.as_mut_ptr(), n), "fmi3GetInt32")?;
                    return Ok(ints.iter().map(|&i| i as f64).collect());
                }
                (Version::V3, _) => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *mut bool, usize) -> c_int>("fmi3GetBoolean")?;
                    let n = bools.len();
                    self.check(f(self.comp, vr.as_ptr(), vr.len(), bools.as_mut_ptr(), n), "fmi3GetBoolean")?;
                }
            }
        }
        Ok(bools.iter().map(|&b| b as i32 as f64).collect())
    }

    /// Set the variables `vars` (type, value reference) to `v`, one call per type.
    fn set_vars(&mut self, vars: &[(Kind, u32)], v: &[f64], kinds: &[Kind]) -> Result<(), String> {
        for &kind in kinds {
            let (vr, x): (Vec<u32>, Vec<f64>) = vars.iter().zip(v).filter(|((k, _), _)| *k == kind).map(|((_, r), x)| (*r, *x)).unzip();
            self.set_typed(kind, &vr, &x)?;
        }
        Ok(())
    }

    /// Every input (a co-simulation takes discrete inputs at any time).
    pub fn set_inputs(&mut self, u: &[f64]) -> Result<(), String> {
        self.last_u = u.to_vec();
        if self.ended.is_some() {
            return Ok(());
        }
        // a clocked input goes to the FMU only when its clock ticks
        let vars: Vec<(Kind, u32)> = self.ins.iter().zip(&self.ins_clocks).map(|(&(k, r), c)| if c.is_empty() { (k, r) } else { (Kind::Other, r) }).collect();
        self.set_vars(&vars, u, &[Kind::Real, Kind::Integer, Kind::Boolean])?;
        if self.se && self.running {
            // the ticks of this time, with these inputs: the triggered input clocks whose input
            // rose above 0, and the periodic and countdown ones due now, all by priority
            let mut rose: Vec<(i64, u32)> = Vec::new();
            for c in &mut self.triggered {
                let now = u.get(c.port).copied().unwrap_or(0.0);
                if now > 0.0 && c.before <= 0.0 {
                    rose.push((c.priority, c.vr));
                }
                c.before = now;
            }
            let t = self.time;
            self.run_ticks(t, true, rose)?;
        }
        Ok(())
    }

    /// Scheduled Execution: run the model partition of input clock `vr` at `t`, with the
    /// inputs it clocks; read the outputs it clocks, and, when the FMU announced it, the output
    /// clocks that ticked (with their outputs) and the countdown clocks it set.
    fn activate(&mut self, vr: u32, t: f64) -> Result<(), String> {
        let vars: Vec<(Kind, u32)> = self.ins.iter().zip(&self.ins_clocks).map(|(&(k, r), c)| if c.contains(&vr) { (k, r) } else { (Kind::Other, r) }).collect();
        let u = self.last_u.clone();
        if u.len() == vars.len() {
            self.set_vars(&vars, &u, &[Kind::Real, Kind::Integer, Kind::Boolean])?;
        }
        unsafe {
            let f = self.api.f::<unsafe extern "C" fn(Comp, u32, f64) -> c_int>("fmi3ActivateModelPartition")?;
            self.check(f(self.comp, vr, t), "fmi3ActivateModelPartition")?;
        }
        let mut active = vec![vr];
        if self.env.updated.replace(false) {
            if !self.clocks_out.is_empty() {
                let mut on = vec![false; self.clocks_out.len()];
                unsafe {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *mut bool) -> c_int>("fmi3GetClock")?;
                    self.check(f(self.comp, self.clocks_out.as_ptr(), on.len(), on.as_mut_ptr()), "fmi3GetClock")?;
                }
                active.extend(self.clocks_out.iter().zip(&on).filter(|(_, &b)| b).map(|(&v, _)| v));
            }
            if !self.countdown.is_empty() {
                let vrs: Vec<u32> = self.countdown.iter().map(|c| c.vr).collect();
                let mut iv = vec![0.0; vrs.len()];
                let mut q: Vec<c_int> = vec![0; vrs.len()];
                unsafe {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *mut f64, *mut c_int) -> c_int>("fmi3GetIntervalDecimal")?;
                    self.check(f(self.comp, vrs.as_ptr(), vrs.len(), iv.as_mut_ptr(), q.as_mut_ptr()), "fmi3GetIntervalDecimal")?;
                }
                // fmi3IntervalChanged = 2: the clock ticks that long after this tick
                for (c, (&i, &q)) in self.countdown.iter_mut().zip(iv.iter().zip(&q)) {
                    if q == 2 {
                        if !(i >= 0.0 && i.is_finite()) {
                            return Err(format!("the FMU set countdown clock {} to an interval of {i}", c.vr));
                        }
                        c.at = Some(t + i);
                    }
                }
            }
        }
        self.read_outputs_of(&active)
    }

    /// Scheduled Execution: run every tick of the input clocks due before `t` (`at_t`: by
    /// `t`, with the triggered clocks `now` ticking at `t`), in time order and, at one time, by
    /// priority: the periodic clocks, and the countdown clocks the FMU set.
    fn run_ticks(&mut self, t: f64, at_t: bool, mut now: Vec<(i64, u32)>) -> Result<(), String> {
        let tol = 1e-12 * t.abs().max(1.0);
        for _ in 0..1_000_000 {
            if self.ended.is_some() {
                return Ok(());
            }
            let te = self.clocks_in.iter().map(|c| c.next()).chain(self.countdown.iter().filter_map(|c| c.at)).chain((!now.is_empty()).then_some(t)).reduce(f64::min);
            let Some(te) = te.filter(|&te| if at_t { te <= t + tol } else { te < t - tol }) else { return Ok(()) };
            let tol_e = 1e-12 * te.abs().max(1.0);
            let mut due: Vec<(i64, u32)> = Vec::new();
            if (te - t).abs() <= tol {
                due.append(&mut now);
            }
            for c in &mut self.clocks_in {
                if c.next() <= te + tol_e {
                    due.push((c.priority, c.vr));
                    c.k += 1;
                }
            }
            for c in &mut self.countdown {
                if c.at.is_some_and(|a| a <= te + tol_e) {
                    due.push((c.priority, c.vr));
                    c.at = None;
                }
            }
            due.sort();
            self.time = self.time.max(te);
            let ticked: Vec<u32> = due.iter().map(|d| d.1).collect();
            for (_, vr) in due {
                self.activate(vr, te)?;
            }
            self.ask_intervals(&ticked, te)?;
        }
        Err("the FMU's clocks tick without end at one time".into())
    }

    /// The next time an event is due: the FMU's next time event or the next tick of an input
    /// clock.
    fn next_event(&self) -> Option<f64> {
        self.clocks_in.iter().map(|c| c.next()).filter(|t| t.is_finite()).chain(self.next_time).reduce(f64::min)
    }

    /// FMI 3 clocks, in event mode before the discrete states are updated: tick the input
    /// clocks that are due (with their clocked inputs). The clocks that tick.
    fn tick_input_clocks(&mut self) -> Result<Vec<u32>, String> {
        let tol = 1e-12 * self.time.abs().max(1.0);
        let due: Vec<u32> = self.clocks_in.iter().filter(|c| c.next() <= self.time + tol).map(|c| c.vr).collect();
        if due.is_empty() {
            return Ok(due);
        }

        unsafe {
            let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *const bool) -> c_int>("fmi3SetClock")?;
            let on = vec![true; due.len()];
            self.check(f(self.comp, due.as_ptr(), due.len(), on.as_ptr()), "fmi3SetClock")?;
        }
        let vars: Vec<(Kind, u32)> = self.ins.iter().zip(&self.ins_clocks).map(|(&(k, r), c)| if c.iter().any(|v| due.contains(v)) { (k, r) } else { (Kind::Other, r) }).collect();
        let u = self.last_u.clone();
        if u.len() == vars.len() {
            self.set_vars(&vars, &u, &[Kind::Real, Kind::Integer, Kind::Boolean])?;
        }
        let time = self.time;
        for c in self.clocks_in.iter_mut().filter(|c| due.contains(&c.vr)) {
            if c.once {
                c.interval = None;
                c.k = 1;
                continue;
            }
            while c.next() <= time + tol {
                c.k += 1;
            }
        }
        Ok(due)
    }

    /// After the ticks of the input clocks `ticked` at `te`: the intervals the FMU gives its
    /// changing and tunable input clocks that ticked, those whose interval it did not know yet,
    /// and its countdown clocks (Co-Simulation) (fmi3GetIntervalDecimal: 2 changed, 1 unchanged,
    /// 0 not yet known).
    fn ask_intervals(&mut self, ticked: &[u32], te: f64) -> Result<(), String> {
        // countdown clocks (Co-Simulation) in every event mode, the FMU may set them in any
        let at: Vec<usize> = (0..self.clocks_in.len())
            .filter(|&k| {
                let c = &self.clocks_in[k];
                c.ask && (c.once || ticked.contains(&c.vr) || c.next().is_infinite())
            })
            .collect();
        if at.is_empty() {
            return Ok(());
        }
        let vrs: Vec<u32> = at.iter().map(|&k| self.clocks_in[k].vr).collect();
        let mut iv = vec![0.0; vrs.len()];
        let mut q: Vec<c_int> = vec![0; vrs.len()];
        unsafe {
            let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *mut f64, *mut c_int) -> c_int>("fmi3GetIntervalDecimal")?;
            self.check(f(self.comp, vrs.as_ptr(), vrs.len(), iv.as_mut_ptr(), q.as_mut_ptr()), "fmi3GetIntervalDecimal")?;
        }
        for (&k, (&i, &q)) in at.iter().zip(iv.iter().zip(&q)) {
            let c = &mut self.clocks_in[k];
            if c.once {
                // a countdown clock: ticks that long from now, once
                if q == 2 {
                    if !(i > 0.0 && i.is_finite()) {
                        return Err(format!(
                            "the FMU set countdown clock {} to an interval of {i}: in Co-Simulation Numera ticks a countdown clock after a positive interval (one that ticks at once runs in Scheduled Execution)",
                            c.vr
                        ));
                    }
                    c.interval = Some(i);
                    c.base = te;
                    c.k = 1;
                }
                continue;
            }
            match q {
                2 => {
                    if !(i > 0.0 && i.is_finite()) {
                        return Err(format!("the FMU gave input clock {} an interval of {i}", c.vr));
                    }
                    // the next tick is that long after this one
                    c.interval = Some(i);
                    c.base = te;
                    c.k = 1;
                }
                // not known yet: no tick until the FMU knows it (asked again at each tick)
                0 if c.interval.is_none() || ticked.contains(&c.vr) => {
                    c.interval = None;
                    c.base = te;
                    c.k = 1;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// FMI 3 clocks, in event mode: add the output clocks that tick to `active`, and read the
    /// clocked outputs of the clocks in it (they hold until their clock ticks again).
    fn read_clocked_outputs(&mut self, active: &mut Vec<u32>) -> Result<(), String> {
        if !self.clocks_out.is_empty() {
            let mut on = vec![false; self.clocks_out.len()];
            unsafe {
                let f = self.api.f::<unsafe extern "C" fn(Comp, *const u32, usize, *mut bool) -> c_int>("fmi3GetClock")?;
                self.check(f(self.comp, self.clocks_out.as_ptr(), on.len(), on.as_mut_ptr()), "fmi3GetClock")?;
            }
            active.extend(self.clocks_out.iter().zip(&on).filter(|(_, &b)| b).map(|(&v, _)| v));
        }
        let active = active.clone();
        self.read_outputs_of(&active)
    }

    /// Read the outputs clocked by the clocks in `active` (they hold until their clock ticks
    /// again).
    fn read_outputs_of(&mut self, active: &[u32]) -> Result<(), String> {
        if active.is_empty() {
            return Ok(());
        }
        for kind in [Kind::Real, Kind::Integer, Kind::Boolean] {
            let at: Vec<usize> = (0..self.outs.len()).filter(|&k| self.outs[k].0 == kind && self.outs_clocks[k].iter().any(|c| active.contains(c))).collect();
            let vr: Vec<u32> = at.iter().map(|&k| self.outs[k].1).collect();
            for (v, k) in self.get_typed(kind, &vr)?.into_iter().zip(at) {
                self.clocked_out[k] = v;
            }
        }
        Ok(())
    }

    /// The values of the inputs that change only at events among `u`.
    fn discrete_inputs(&self, u: &[f64]) -> Vec<f64> {
        u.iter().zip(&self.ins_discrete).filter(|(_, d)| **d).map(|(x, _)| *x).collect()
    }

    /// Set the inputs that change only at events (`discrete`) or the others.
    fn set_inputs_of(&mut self, u: &[f64], discrete: bool) -> Result<(), String> {
        // a clocked input goes to the FMU only when its clock ticks
        let vars: Vec<(Kind, u32)> = (0..self.ins.len()).map(|k| if self.ins_discrete[k] == discrete && self.ins_clocks[k].is_empty() { self.ins[k] } else { (Kind::Other, self.ins[k].1) }).collect();
        self.set_vars(&vars, u, &[Kind::Real, Kind::Integer, Kind::Boolean])
    }

    /// The FMU asked to end the simulation: note when, and call it no more.
    fn end(&mut self) {
        if self.ended.is_none() {
            self.ended = Some(self.time);
        }
    }

    pub fn outputs(&mut self) -> Result<Vec<f64>, String> {
        if self.out_frozen {
            return Ok(self.last_out.clone());
        }
        let mut out = vec![0.0; self.outs.len()];
        for kind in [Kind::Real, Kind::Integer, Kind::Boolean] {
            let at: Vec<usize> = (0..self.outs.len()).filter(|&k| self.outs[k].0 == kind && self.outs_clocks[k].is_empty()).collect();
            let vr: Vec<u32> = at.iter().map(|&k| self.outs[k].1).collect();
            match self.get_typed(kind, &vr) {
                Ok(vals) => {
                    for (v, k) in vals.into_iter().zip(at) {
                        out[k] = v;
                    }
                }
                // after the end the FMU may refuse: the last values hold
                Err(_) if self.ended.is_some() && self.last_out.len() == self.outs.len() => {
                    self.out_frozen = true;
                    return Ok(self.last_out.clone());
                }
                Err(e) => return Err(e),
            }
        }
        // clocked outputs: as read at their clock's last tick
        for k in 0..self.outs.len() {
            if !self.outs_clocks[k].is_empty() {
                out[k] = self.clocked_out[k];
            }
        }
        // the values at the end are read once, then hold
        self.out_frozen = self.ended.is_some();
        self.last_out = out.clone();
        Ok(out)
    }

    /// Model Exchange: the event indicators at the point set last.
    pub fn indicators(&mut self) -> Result<Vec<f64>, String> {
        let mut g = vec![0.0; self.n_ind];
        if self.n_ind == 0 {
            return Ok(g);
        }
        if self.ended.is_some() {
            return Ok(self.prev_ind.clone());
        }
        let name = if self.api.v == Version::V2 { "fmi2GetEventIndicators" } else { "fmi3GetEventIndicators" };
        unsafe {
            let f = self.api.f::<unsafe extern "C" fn(Comp, *mut f64, usize) -> c_int>(name)?;
            self.check(f(self.comp, g.as_mut_ptr(), self.n_ind), name)?;
        }
        Ok(g)
    }

    /// Model Exchange: the discrete-state iteration of event mode, then back to continuous
    /// time. Whether the states changed; the next time event is kept.
    fn event_iteration(&mut self) -> Result<bool, String> {
        let (mut changed, mut terminate) = (false, false);
        self.next_time = None;
        unsafe {
            match self.api.v {
                Version::V2 => {
                    let nds = self.api.f::<unsafe extern "C" fn(Comp, *mut EventInfo2) -> c_int>("fmi2NewDiscreteStates")?;
                    for _ in 0..1000 {
                        let mut e = EventInfo2::default();
                        self.check(nds(self.comp, &mut e), "fmi2NewDiscreteStates")?;
                        changed |= e.values_changed != 0;
                        terminate |= e.terminate != 0;
                        self.next_time = (e.next_event_time_defined != 0).then_some(e.next_event_time);
                        if e.new_discrete_states_needed == 0 || terminate {
                            break;
                        }
                    }
                    let ct = self.api.f::<unsafe extern "C" fn(Comp) -> c_int>("fmi2EnterContinuousTimeMode")?;
                    self.check(ct(self.comp), "fmi2EnterContinuousTimeMode")?;
                }
                Version::V3 => {
                    let upd = self.api.f::<unsafe extern "C" fn(Comp, *mut bool, *mut bool, *mut bool, *mut bool, *mut bool, *mut f64) -> c_int>("fmi3UpdateDiscreteStates")?;
                    let clocked = !self.clocks_in.is_empty() || !self.clocks_out.is_empty();
                    // input clocks tick in the first iteration; output clocks may tick in any
                    let mut active = if clocked { self.tick_input_clocks()? } else { Vec::new() };
                    let ticked = active.clone();
                    for _ in 0..1000 {
                        if clocked {
                            self.read_clocked_outputs(&mut active)?;
                            active.clear();
                        }
                        let (mut need, mut term, mut nom, mut val, mut def, mut next) = (false, false, false, false, false, 0.0);
                        self.check(upd(self.comp, &mut need, &mut term, &mut nom, &mut val, &mut def, &mut next), "fmi3UpdateDiscreteStates")?;
                        changed |= val;
                        terminate |= term;
                        self.next_time = def.then_some(next);
                        if !need || terminate {
                            break;
                        }
                    }
                    if clocked {
                        let te = self.time;
                        self.ask_intervals(&ticked, te)?;
                    }
                    // Model Exchange goes back to continuous time, Co-Simulation to its steps
                    if self.me || !terminate {
                        let name = if self.me { "fmi3EnterContinuousTimeMode" } else { "fmi3EnterStepMode" };
                        let ct = self.api.f::<unsafe extern "C" fn(Comp) -> c_int>(name)?;
                        self.check(ct(self.comp), name)?;
                    }
                }
            }
        }
        if terminate {
            self.end();
        }
        Ok(changed)
    }

    /// Model Exchange, at a major time point whose time, states and inputs were set last: if
    /// an event indicator changed sign, the time event is reached, the FMU asks for an event
    /// after the step, or a discrete input changed, run the event: the discrete inputs are set,
    /// the FMU updates its discrete states, and states it changed are written into `x`.
    /// Whether an event ran (its outputs may have changed, clocked ones at a tick, without its
    /// states changing: the model is evaluated again).
    pub fn major_point(&mut self, x: &mut [f64], u: &[f64]) -> Result<bool, String> {
        if self.ended.is_some() {
            return Ok(false);
        }
        // a fixed-step solver handles events at the end of its steps only: a tick inside a step
        // would come late
        let late = 1e-9 * self.time.abs().max(1.0);
        if let Some(c) = self.clocks_in.iter().find(|c| c.next() < self.time - late) {
            return Err(format!(
                "input clock `{}` ticks at {}, inside a step of the solver (to {}): with Model Exchange its ticks are time events, which an adaptive solver stops at; with a fixed-step one, use a step size dt that its times are whole multiples of",
                c.name,
                c.next(),
                self.time
            ));
        }
        let enter;
        unsafe {
            match self.api.v {
                Version::V2 => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, c_int, *mut c_int, *mut c_int) -> c_int>("fmi2CompletedIntegratorStep")?;
                    let (mut e, mut term) = (0, 0);
                    self.check(f(self.comp, 1, &mut e, &mut term), "fmi2CompletedIntegratorStep")?;
                    if term != 0 {
                        self.end();
                        return Ok(false);
                    }
                    enter = e != 0;
                }
                Version::V3 => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, bool, *mut bool, *mut bool) -> c_int>("fmi3CompletedIntegratorStep")?;
                    let (mut e, mut term) = (false, false);
                    self.check(f(self.comp, true, &mut e, &mut term), "fmi3CompletedIntegratorStep")?;
                    if term {
                        self.end();
                        return Ok(false);
                    }
                    enter = e;
                }
            }
        }
        let g = self.indicators()?;
        let crossed = g.iter().zip(&self.prev_ind).any(|(&now, &before)| (before > 0.0 && now <= 0.0) || (before < 0.0 && now >= 0.0));
        // the FMU's time events and the ticks of its input clocks
        let timed = self.next_event().is_some_and(|te| self.time >= te - 1e-12 * te.abs().max(1.0));
        let disc = self.discrete_inputs(u);
        if !(enter || crossed || timed || disc != self.discrete_u) {
            self.prev_ind = g;
            return Ok(false);
        }
        unsafe {
            let name = if self.api.v == Version::V2 { "fmi2EnterEventMode" } else { "fmi3EnterEventMode" };
            let f = self.api.f::<unsafe extern "C" fn(Comp) -> c_int>(name)?;
            self.check(f(self.comp), name)?;
        }
        self.set_inputs_of(u, true)?;
        self.last_u = u.to_vec();
        self.discrete_u = disc;
        let changed = self.event_iteration()?;
        if changed && self.nx > 0 && self.ended.is_none() {
            let s = self.states()?;
            x.copy_from_slice(&s);
        }
        self.prev_ind = self.indicators()?;
        Ok(true)
    }

    /// Model Exchange: the event indicators and the next time event (or tick of an input
    /// clock) as zero-crossing functions (the time one is `t - next`, or -1 without one).
    pub fn crossing_values(&mut self, t: f64) -> Result<Vec<f64>, String> {
        let mut g = self.indicators()?;
        g.push(self.next_event().map_or(-1.0, |te| t - te));
        Ok(g)
    }

    pub fn n_indicators(&self) -> usize {
        self.n_ind
    }

    /// Co-Simulation: advance from `self.time` to `t`. With event mode (FMI 3), the steps stop
    /// at the FMU's time events, and an event the FMU asks for at the end of a step is handled
    /// (its discrete states updated) before the next.
    pub fn step_to(&mut self, t: f64) -> Result<(), String> {
        if self.se {
            // the ticks before `t`; those at `t` run when its inputs are set
            self.run_ticks(t, false, Vec::new())?;
            self.time = self.time.max(t);
            return Ok(());
        }
        if self.event_mode {
            while self.ended.is_none() {
                let tol = 1e-12 * t.abs().max(1.0);
                let to = self.next_event().filter(|&te| te > self.time + tol && te < t - tol).unwrap_or(t);
                if to <= self.time + tol {
                    break;
                }
                let need = self.do_step3(to)?;
                let timed = self.next_event().is_some_and(|te| self.time >= te - tol);
                if need || timed {
                    unsafe {
                        let f = self.api.f::<unsafe extern "C" fn(Comp) -> c_int>("fmi3EnterEventMode")?;
                        self.check(f(self.comp), "fmi3EnterEventMode")?;
                    }
                    self.event_iteration()?;
                }
            }
            return Ok(());
        }
        let h = t - self.time;
        if h <= 1e-12 * t.abs().max(1.0) || self.ended.is_some() {
            return Ok(());
        }
        unsafe {
            match self.api.v {
                Version::V2 => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, f64, f64, c_int) -> c_int>("fmi2DoStep")?;
                    let status = f(self.comp, self.time, h, 1);
                    // fmi2Discard: the FMU may have asked to end the simulation
                    if status == 2 {
                        let gb = self.api.f::<unsafe extern "C" fn(Comp, c_int, *mut c_int) -> c_int>("fmi2GetBooleanStatus")?;
                        let mut terminated = 0;
                        // fmi2StatusKind: fmi2LastSuccessfulTime = 2, fmi2Terminated = 3
                        if gb(self.comp, 3, &mut terminated) <= 1 && terminated != 0 {
                            self.env.log.borrow_mut().clear();
                            let last = self.api.f::<unsafe extern "C" fn(Comp, c_int, *mut f64) -> c_int>("fmi2GetRealStatus")?;
                            let mut at = t;
                            if last(self.comp, 2, &mut at) > 1 {
                                at = t;
                            }
                            self.time = at;
                            self.end();
                            return Ok(());
                        }
                    }
                    self.check(status, "fmi2DoStep")?;
                }
                Version::V3 => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, f64, f64, bool, *mut bool, *mut bool, *mut bool, *mut f64) -> c_int>("fmi3DoStep")?;
                    let (mut ev, mut term, mut early, mut last) = (false, false, false, 0.0);
                    self.check(f(self.comp, self.time, h, true, &mut ev, &mut term, &mut early, &mut last), "fmi3DoStep")?;
                    if term {
                        self.time = if early { last } else { t };
                        self.end();
                        return Ok(());
                    }
                }
            }
        }
        self.time = t;
        Ok(())
    }

    /// FMI 3 Co-Simulation with event mode: one step to `t`; whether the FMU asks for an
    /// event at its end (`terminateSimulation` ends it).
    fn do_step3(&mut self, t: f64) -> Result<bool, String> {
        let h = t - self.time;
        let f = self.api.f::<unsafe extern "C" fn(Comp, f64, f64, bool, *mut bool, *mut bool, *mut bool, *mut f64) -> c_int>("fmi3DoStep")?;
        let (mut ev, mut term, mut early, mut last) = (false, false, false, 0.0);
        unsafe {
            self.check(f(self.comp, self.time, h, true, &mut ev, &mut term, &mut early, &mut last), "fmi3DoStep")?;
        }
        self.time = t;
        if term {
            self.end();
        }
        Ok(ev && !term)
    }

    /// Model Exchange: time, states and inputs into the FMU.
    pub fn set_point(&mut self, t: f64, x: &[f64], u: &[f64]) -> Result<(), String> {
        if self.ended.is_some() {
            return Ok(());
        }
        unsafe {
            match self.api.v {
                Version::V2 => {
                    let st = self.api.f::<unsafe extern "C" fn(Comp, f64) -> c_int>("fmi2SetTime")?;
                    self.check(st(self.comp, t), "fmi2SetTime")?;
                    if self.nx > 0 {
                        let sx = self.api.f::<unsafe extern "C" fn(Comp, *const f64, usize) -> c_int>("fmi2SetContinuousStates")?;
                        self.check(sx(self.comp, x.as_ptr(), x.len()), "fmi2SetContinuousStates")?;
                    }
                }
                Version::V3 => {
                    let st = self.api.f::<unsafe extern "C" fn(Comp, f64) -> c_int>("fmi3SetTime")?;
                    self.check(st(self.comp, t), "fmi3SetTime")?;
                    if self.nx > 0 {
                        let sx = self.api.f::<unsafe extern "C" fn(Comp, *const f64, usize) -> c_int>("fmi3SetContinuousStates")?;
                        self.check(sx(self.comp, x.as_ptr(), x.len()), "fmi3SetContinuousStates")?;
                    }
                }
            }
        }
        self.time = t;
        // discrete inputs change only in event mode
        self.set_inputs_of(u, false)
    }

    /// Model Exchange: the state derivatives at the point set last.
    pub fn derivatives(&mut self) -> Result<Vec<f64>, String> {
        let mut dx = vec![0.0; self.nx];
        if self.nx == 0 || self.ended.is_some() {
            return Ok(dx);
        }
        unsafe {
            let (name, f) = match self.api.v {
                Version::V2 => ("fmi2GetDerivatives", self.api.f::<unsafe extern "C" fn(Comp, *mut f64, usize) -> c_int>("fmi2GetDerivatives")?),
                Version::V3 => ("fmi3GetContinuousStateDerivatives", self.api.f::<unsafe extern "C" fn(Comp, *mut f64, usize) -> c_int>("fmi3GetContinuousStateDerivatives")?),
            };
            self.check(f(self.comp, dx.as_mut_ptr(), self.nx), name)?;
        }
        Ok(dx)
    }

    /// Model Exchange: the states after initialization.
    pub fn states(&mut self) -> Result<Vec<f64>, String> {
        let mut x = vec![0.0; self.nx];
        if self.nx == 0 {
            return Ok(x);
        }
        unsafe {
            let name = if self.api.v == Version::V2 { "fmi2GetContinuousStates" } else { "fmi3GetContinuousStates" };
            let f = self.api.f::<unsafe extern "C" fn(Comp, *mut f64, usize) -> c_int>(name)?;
            self.check(f(self.comp, x.as_mut_ptr(), self.nx), name)?;
        }
        Ok(x)
    }
}
