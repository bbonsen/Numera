//! An FMU in a model: unpacked, its description read, its binary for this computer loaded (or
//! its C sources compiled into one), and instances that the FMU block drives — stepped at
//! its sample time (Co-Simulation) or evaluated at the solver's points (Model Exchange).

use super::desc::{Causality, Desc, Version};
use super::dl::Lib;
use super::export::{build_shared, c_compiler, lib_ext, platform, scratch_dir};
use std::cell::RefCell;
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
    /// The binary per interface (Co-Simulation, Model Exchange).
    cs_lib: Option<Binary>,
    me_lib: Option<Binary>,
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
        let mut f = Fmu { inputs: Vec::new(), outputs: Vec::new(), cs_lib: None, me_lib: None, file: file.to_path_buf(), dir, desc };
        f.inputs = f.desc.of(Causality::Input).into_iter().filter(|&i| f.desc.vars[i].real).collect();
        f.outputs = f.desc.of(Causality::Output).into_iter().filter(|&i| f.desc.vars[i].real).collect();
        for cs in [true, false] {
            let iface = if cs { f.desc.cs.clone() } else { f.desc.me.clone() };
            let Some(iface) = iface else { continue };
            let b = f.binary(&iface.model_identifier, &iface.sources);
            if b.found.is_none() && b.sources.is_empty() {
                continue;
            }
            if cs {
                f.cs_lib = Some(b);
            } else {
                f.me_lib = Some(b);
            }
        }
        if f.cs_lib.is_none() && f.me_lib.is_none() {
            let here = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
            return Err(format!("`{}` has no binary for this computer ({here}) and no C sources", file.display()));
        }
        Ok(f)
    }

    /// Where the binary of `ident` for this computer is, or which sources make it.
    fn binary(&self, ident: &str, sources2: &[String]) -> Binary {
        let found = platform(self.desc.version).map(|plat| self.dir.join("binaries").join(plat).join(format!("{ident}.{}", lib_ext()))).filter(|p| p.exists());
        let sources = match self.desc.version {
            Version::V2 => sources2.to_vec(),
            Version::V3 => std::fs::read_to_string(self.dir.join("sources").join("buildDescription.xml")).map(|x| build_description_sources(&x, ident)).unwrap_or_default(),
        };
        Binary { ident: ident.to_string(), found, sources, built: std::sync::OnceLock::new() }
    }

    /// The binary of an interface: found, or compiled from the sources (once).
    fn library(&self, me: bool) -> Result<PathBuf, String> {
        let b = if me { self.me_lib.as_ref() } else { self.cs_lib.as_ref() }.ok_or_else(|| format!("the FMU has no {} interface", if me { "Model Exchange" } else { "Co-Simulation" }))?;
        if let Some(p) = &b.found {
            return Ok(p.clone());
        }
        b.built
            .get_or_init(|| {
                let here = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
                let cc = c_compiler().ok_or_else(|| format!("`{}` has no binary for this computer ({here}); its C sources need a C compiler (cc, gcc or clang)", self.file.display()))?;
                let out = self.dir.join(format!("built_{}.{}", b.ident, lib_ext()));
                build_shared(cc, &self.dir.join("sources"), &b.sources, &out).map_err(|e| format!("`{}`: compiling its sources: {e}", self.file.display()))?;
                Ok(out)
            })
            .clone()
    }

    /// Whether a block with this `interface` (`"cs"`, `"me"` or none) uses Model Exchange.
    pub fn model_exchange(&self, interface: Option<&str>) -> Result<bool, String> {
        match interface.map(str::trim) {
            None | Some("") => {
                if self.has(false) {
                    Ok(false)
                } else if self.has(true) {
                    Ok(true)
                } else {
                    Err("the FMU has no interface Numera can run".into())
                }
            }
            Some(i) if i.eq_ignore_ascii_case("cs") => self.has(false).then_some(false).ok_or_else(|| "the FMU has no Co-Simulation interface (use interface \"me\")".into()),
            Some(i) if i.eq_ignore_ascii_case("me") => self.has(true).then_some(true).ok_or_else(|| "the FMU has no Model Exchange interface (use interface \"cs\")".into()),
            Some(i) => Err(format!("the interface must be \"cs\" or \"me\", not \"{i}\"")),
        }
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

    /// The value reference of a parameter (or another settable variable) by name.
    pub fn param_vr(&self, name: &str) -> Result<u32, String> {
        let v = self.desc.vars.iter().find(|v| v.name == name).ok_or_else(|| {
            let ps: Vec<&str> = self.desc.vars.iter().filter(|v| v.causality == Causality::Parameter && v.real).map(|v| v.name.as_str()).collect();
            format!("the FMU has no variable `{name}` (its parameters: {})", if ps.is_empty() { "none".into() } else { ps.join(", ") })
        })?;
        if !v.real {
            return Err(format!("`{name}` is not a Real variable"));
        }
        Ok(v.vr)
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
    let cell = &*(env as *const RefCell<Vec<String>>);
    if let Ok(mut v) = cell.try_borrow_mut() {
        v.push(CStr::from_ptr(msg).to_string_lossy().into_owned());
    }
}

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

/// A running instance of an FMU.
pub struct Instance {
    api: Api,
    comp: Comp,
    pub me: bool,
    /// Co-Simulation: the time the FMU has reached; Model Exchange: the time set last.
    pub time: f64,
    ins: Vec<u32>,
    outs: Vec<u32>,
    nx: usize,
    log: Box<RefCell<Vec<String>>>,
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
    pub fn new(fmu: &Fmu, me: bool, t0: f64, params: &[(u32, f64)], u0: &[f64]) -> Result<Instance, String> {
        let src = fmu.library(me)?;
        // each instance loads its own copy, so that FMUs keeping their state in static
        // variables (one instance per process) can run in several simulations at once
        let copy = scratch_dir("instance")?.join(src.file_name().unwrap_or_default());
        std::fs::copy(&src, &copy).map_err(|e| format!("cannot copy the FMU's binary: {e}"))?;
        let lib = Lib::open(&copy)?;
        let api = Api { v: fmu.desc.version, lib };
        let iface = if me { fmu.desc.me.as_ref() } else { fmu.desc.cs.as_ref() }.expect("checked");
        let name = CString::new(iface.model_identifier.clone()).unwrap_or_default();
        let token = CString::new(fmu.desc.token.clone()).unwrap_or_default();
        let resources = fmu.dir.join("resources");
        let log: Box<RefCell<Vec<String>>> = Box::new(RefCell::new(Vec::new()));
        let env = &*log as *const RefCell<Vec<String>> as *mut c_void;
        let cb = Box::new(Callbacks2 { logger: log2, allocate: calloc, free, step_finished: std::ptr::null_mut(), env });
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
                    } else {
                        let f = api.f::<unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, bool, bool, bool, bool, *const u32, usize, *mut c_void, Log3, *mut c_void) -> Comp>(
                            "fmi3InstantiateCoSimulation",
                        )?;
                        f(name.as_ptr(), token.as_ptr(), path.as_ptr(), false, false, false, false, std::ptr::null(), 0, env, log3, std::ptr::null_mut())
                    }
                }
            }
        };
        if comp.is_null() {
            let msgs = log.borrow().join("; ");
            if let Some(dir) = copy.parent() {
                let _ = std::fs::remove_dir_all(dir);
            }
            return Err(format!("the FMU could not be instantiated{}", if msgs.is_empty() { String::new() } else { format!(": {msgs}") }));
        }
        let ins = fmu.inputs.iter().map(|&i| fmu.desc.vars[i].vr).collect();
        let outs = fmu.outputs.iter().map(|&i| fmu.desc.vars[i].vr).collect();
        let mut it = Instance { api, comp, me, time: t0, ins, outs, nx: if me { fmu.n_states() } else { 0 }, log, _cb: cb, _copy: copy };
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
        let (pv, px): (Vec<u32>, Vec<f64>) = params.iter().copied().unzip();
        it.set_real(&pv, &px)?;
        it.set_inputs(u0)?;
        unsafe {
            match it.api.v {
                Version::V2 => {
                    let exit = it.api.f::<unsafe extern "C" fn(Comp) -> c_int>("fmi2ExitInitializationMode")?;
                    it.check(exit(it.comp), "fmi2ExitInitializationMode")?;
                    if me {
                        let nds = it.api.f::<unsafe extern "C" fn(Comp, *mut EventInfo2) -> c_int>("fmi2NewDiscreteStates")?;
                        for _ in 0..100 {
                            let mut e = EventInfo2::default();
                            it.check(nds(it.comp, &mut e), "fmi2NewDiscreteStates")?;
                            if e.new_discrete_states_needed == 0 {
                                break;
                            }
                        }
                        let ct = it.api.f::<unsafe extern "C" fn(Comp) -> c_int>("fmi2EnterContinuousTimeMode")?;
                        it.check(ct(it.comp), "fmi2EnterContinuousTimeMode")?;
                    }
                }
                Version::V3 => {
                    let exit = it.api.f::<unsafe extern "C" fn(Comp) -> c_int>("fmi3ExitInitializationMode")?;
                    it.check(exit(it.comp), "fmi3ExitInitializationMode")?;
                    if me {
                        let upd = it.api.f::<unsafe extern "C" fn(Comp, *mut bool, *mut bool, *mut bool, *mut bool, *mut bool, *mut f64) -> c_int>("fmi3UpdateDiscreteStates")?;
                        for _ in 0..100 {
                            let (mut need, mut term, mut nom, mut val, mut def, mut next) = (false, false, false, false, false, 0.0);
                            it.check(upd(it.comp, &mut need, &mut term, &mut nom, &mut val, &mut def, &mut next), "fmi3UpdateDiscreteStates")?;
                            if !need {
                                break;
                            }
                        }
                        let ct = it.api.f::<unsafe extern "C" fn(Comp) -> c_int>("fmi3EnterContinuousTimeMode")?;
                        it.check(ct(it.comp), "fmi3EnterContinuousTimeMode")?;
                    }
                }
            }
        }
        Ok(it)
    }

    fn check(&self, status: c_int, what: &str) -> Result<(), String> {
        if status <= 1 {
            return Ok(());
        }
        let msgs = std::mem::take(&mut *self.log.borrow_mut());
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

    pub fn set_inputs(&mut self, u: &[f64]) -> Result<(), String> {
        let vr = self.ins.clone();
        self.set_real(&vr, u)
    }

    pub fn outputs(&mut self) -> Result<Vec<f64>, String> {
        let vr = self.outs.clone();
        self.get_real(&vr)
    }

    /// Co-Simulation: advance from `self.time` to `t`.
    pub fn step_to(&mut self, t: f64) -> Result<(), String> {
        let h = t - self.time;
        if h <= 1e-12 * t.abs().max(1.0) {
            return Ok(());
        }
        unsafe {
            match self.api.v {
                Version::V2 => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, f64, f64, c_int) -> c_int>("fmi2DoStep")?;
                    self.check(f(self.comp, self.time, h, 1), "fmi2DoStep")?;
                }
                Version::V3 => {
                    let f = self.api.f::<unsafe extern "C" fn(Comp, f64, f64, bool, *mut bool, *mut bool, *mut bool, *mut f64) -> c_int>("fmi3DoStep")?;
                    let (mut ev, mut term, mut early, mut last) = (false, false, false, 0.0);
                    self.check(f(self.comp, self.time, h, true, &mut ev, &mut term, &mut early, &mut last), "fmi3DoStep")?;
                }
            }
        }
        self.time = t;
        Ok(())
    }

    /// Model Exchange: time, states and inputs into the FMU.
    pub fn set_point(&mut self, t: f64, x: &[f64], u: &[f64]) -> Result<(), String> {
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
        self.set_inputs(u)
    }

    /// Model Exchange: the state derivatives at the point set last.
    pub fn derivatives(&mut self) -> Result<Vec<f64>, String> {
        let mut dx = vec![0.0; self.nx];
        if self.nx == 0 {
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
