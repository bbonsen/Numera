//! A model as an FMU: the generated C (`codegen.rs`) behind the FMI 2.0 or 3.0 C interface,
//! with its `modelDescription.xml`, zipped with its sources and, when a C compiler is found,
//! a binary for this computer.
//!
//! Co-Simulation steps the model's fixed-step solver (`dt`, RK4, Euler or ROS2) as many times
//! as a communication step holds. Model Exchange gives the model's derivatives to the
//! importer's solver; it is offered for models whose parts are all continuous (no sample
//! times, modes or events). The generated C keeps its state in static variables, so an FMU
//! has one instance at a time (`canBeInstantiatedOnlyOncePerProcess`).

use super::desc::Version;
use crate::codegen;
use crate::model::Model;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What to export.
#[derive(Clone, Debug)]
pub struct ExportOptions {
    pub version: Version,
    /// Offer Model Exchange as well as Co-Simulation (refused for models with discrete parts).
    pub model_exchange: bool,
    /// Compile a binary for this computer (when a C compiler is found).
    pub binary: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions { version: Version::V2, model_exchange: false, binary: true }
    }
}

/// An exported FMU: the bytes of the `.fmu` file, and notes (no binary built, …).
pub struct Exported {
    pub bytes: Vec<u8>,
    pub model_identifier: String,
    pub notes: Vec<String>,
}

/// One scalar of the generated inputs or outputs struct: its name in the FMU and its C lvalue.
struct Scalar {
    name: String,
    c: String,
}

/// The scalars of `typedef struct { … } <name>_<what>_t;` in the generated header.
fn fields(header: &str, name: &str, what: &str) -> Result<Vec<Scalar>, String> {
    let end = format!("}} {name}_{what}_t;");
    let stop = header.find(&end).ok_or("the generated header has no inputs or outputs struct")?;
    let start = header[..stop].rfind("typedef struct {").ok_or("the generated header has no inputs or outputs struct")?;
    let var = if what == "inputs" { format!("{name}_U") } else { format!("{name}_Y") };
    let mut out = Vec::new();
    for line in header[start..stop].lines().skip(1) {
        let l = line.trim();
        if l.contains("/* bus:") {
            return Err("a bus inport or outport cannot be an FMU variable: give the FMU scalar or vector ports".into());
        }
        let Some(decl) = l.strip_prefix("real_t ").and_then(|d| d.strip_suffix(';')) else { continue };
        match decl.split_once('[') {
            Some((f, w)) => {
                let w: usize = w.trim_end_matches(']').parse().map_err(|_| format!("cannot read the field `{l}`"))?;
                for k in 0..w {
                    out.push(Scalar { name: format!("{f}[{}]", k + 1), c: format!("{var}.{f}[{k}]") });
                }
            }
            None => out.push(Scalar { name: decl.to_string(), c: format!("{var}.{decl}") }),
        }
    }
    Ok(out)
}

/// FNV-1a, for a GUID that changes with the generated code.
fn guid(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    for b in text.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        h2 = (h2 ^ b as u64).wrapping_mul(0x100000001b3).rotate_left(5);
    }
    format!("{{{:08x}-{:04x}-{:04x}-{:04x}-{:012x}}}", h >> 32, (h >> 16) & 0xffff, h & 0xffff, h2 >> 48, h2 & 0xffff_ffff_ffff)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The platform folder of `binaries/` for this computer.
pub fn platform(v: Version) -> Option<&'static str> {
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    Some(match (v, os, arch) {
        (Version::V2, "macos", _) => "darwin64",
        (Version::V2, "linux", "x86_64") => "linux64",
        (Version::V2, "windows", "x86_64") => "win64",
        (Version::V3, "macos", "aarch64") => "aarch64-darwin",
        (Version::V3, "macos", "x86_64") => "x86_64-darwin",
        (Version::V3, "linux", "x86_64") => "x86_64-linux",
        (Version::V3, "linux", "aarch64") => "aarch64-linux",
        (Version::V3, "windows", "x86_64") => "x86_64-windows",
        _ => return None,
    })
}

/// The extension of a shared library here.
pub fn lib_ext() -> &'static str {
    match std::env::consts::OS {
        "macos" => "dylib",
        "windows" => "dll",
        _ => "so",
    }
}

/// The host's C compiler, if any.
pub fn c_compiler() -> Option<&'static str> {
    ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok())
}

/// Compile `sources` (in `dir`) into the shared library `out`.
pub fn build_shared(cc: &str, dir: &Path, sources: &[String], out: &Path) -> Result<(), String> {
    let mut cmd = Command::new(cc);
    cmd.args(["-shared", "-O2", "-std=c99"]);
    if std::env::consts::OS != "windows" {
        cmd.args(["-fPIC", "-fvisibility=hidden"]);
    }
    cmd.arg("-I").arg(dir).arg("-o").arg(out);
    for s in sources {
        cmd.arg(dir.join(s));
    }
    cmd.arg("-lm");
    let r = cmd.output().map_err(|e| format!("cannot run {cc}: {e}"))?;
    if !r.status.success() {
        return Err(format!("the C compiler failed:\n{}", String::from_utf8_lossy(&r.stderr)));
    }
    Ok(())
}

/// Export `model` as an FMU (see the module docs).
pub fn export(model: &Model, opts: &ExportOptions) -> Result<Exported, String> {
    let mut m = model.clone();
    m.target = None;
    let code = codegen::generate_c(&m)?;
    let name = codegen::c_name(&m);
    let up = name.to_uppercase();
    let file = |f: &str| code.files.iter().find(|(n, _)| n == f).map(|(_, b)| b.clone()).ok_or_else(|| format!("the generated code has no {f}"));
    let (header, mut csrc) = (file(&format!("{name}.h"))?, file(&format!("{name}.c"))?);
    let ins = fields(&header, &name, "inputs")?;
    let outs = fields(&header, &name, "outputs")?;
    // the inputs keep what the importer sets: their start values are set once, at instantiation
    let init_at = csrc.find(&format!("void {name}_init(void)\n{{")).ok_or("the generated code has no init function")?;
    let init_end = init_at + csrc[init_at..].find("\n}\n").ok_or("the generated init function has no end")?;
    let mut u0 = String::new();
    let body: String = csrc[init_at..init_end]
        .lines()
        .filter(|l| {
            let reset = l.starts_with(&format!("    {name}_U."));
            if reset {
                u0.push_str(l);
                u0.push('\n');
            }
            !reset
        })
        .collect::<Vec<_>>()
        .join("\n");
    csrc.replace_range(init_at..init_end, &body);

    // Model Exchange: continuous parts only
    let compiled = crate::engine::Compiled::new(&m)?;
    let nx = compiled.n_states;
    if opts.model_exchange {
        let sampled = compiled.sample_time.iter().enumerate().find(|(_, s)| s.is_some()).map(|(i, _)| compiled.model.blocks[i].id.clone());
        if let Some(id) = sampled {
            return Err(format!("Model Exchange needs a model without sampled blocks ({id} has a sample time): export it for Co-Simulation"));
        }
        if compiled.n_modes > 0 || !compiled.zcs.is_empty() || compiled.n_dstates > 0 {
            return Err("Model Exchange needs a model without modes, events or discrete states: export it for Co-Simulation".into());
        }
    }
    let token = guid(&csrc);
    let (ni, no) = (ins.len(), outs.len());
    let me = opts.model_exchange;
    // value references: inputs, outputs, then (Model Exchange) the states and their derivatives
    let vr_list: Vec<String> = ins.iter().chain(&outs).map(|s| format!("&{}", s.c)).collect();
    let wrapper = match opts.version {
        Version::V2 => FMI2_C,
        Version::V3 => FMI3_C,
    }
    .replace("@N@", &name)
    .replace("@UP@", &up)
    .replace("@GUID@", &token)
    .replace("@NI@", &ni.to_string())
    .replace("@NO@", &no.to_string())
    .replace("@NX@", &nx.to_string())
    .replace("@ME@", if me { "1" } else { "0" })
    .replace("@VR@", &if vr_list.is_empty() { "0".to_string() } else { vr_list.join(", ") })
    .replace("@U0@", &u0)
    .replace("@SOLVER@", match compiled.model.solver {
        crate::model::Solver::Euler => "0",
        crate::model::Solver::Ros2 => "2",
        _ => "1",
    })
    .replace("@GAMMA@", &crate::codegen::c_num(crate::ode::ROS2_GAMMA));
    let wrapper_name = match opts.version {
        Version::V2 => "fmi2.c",
        Version::V3 => "fmi3.c",
    };

    // modelDescription.xml
    let dt = codegen::c_num(m.dt);
    let mut x = String::new();
    let tool = format!("Numera {}", env!("CARGO_PKG_VERSION"));
    let desc = xml_escape(&m.name);
    let ident = &name;
    let src_files = [format!("{name}.c"), wrapper_name.to_string()];
    match opts.version {
        Version::V2 => {
            let _ = writeln!(x, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
            let _ = writeln!(x, "<fmiModelDescription fmiVersion=\"2.0\" modelName=\"{desc}\" guid=\"{token}\" generationTool=\"{tool}\" variableNamingConvention=\"structured\" numberOfEventIndicators=\"0\">");
            let srcs = format!("\n    <SourceFiles>\n      <File name=\"{wrapper_name}\"/>\n    </SourceFiles>\n  ");
            if me {
                let _ = writeln!(x, "  <ModelExchange modelIdentifier=\"{ident}\" canBeInstantiatedOnlyOncePerProcess=\"true\" canNotUseMemoryManagementFunctions=\"true\">{srcs}</ModelExchange>");
            }
            let _ = writeln!(x, "  <CoSimulation modelIdentifier=\"{ident}\" canHandleVariableCommunicationStepSize=\"true\" canBeInstantiatedOnlyOncePerProcess=\"true\" canNotUseMemoryManagementFunctions=\"true\">{srcs}</CoSimulation>");
            let _ = writeln!(x, "  <DefaultExperiment startTime=\"0\" stopTime=\"{}\" stepSize=\"{dt}\"/>", codegen::c_num(m.t_end));
            let _ = writeln!(x, "  <ModelVariables>");
            let mut idx = 0;
            for (k, s) in ins.iter().enumerate() {
                idx += 1;
                let start = u0_value(&u0, &s.c).unwrap_or(0.0);
                let _ = writeln!(x, "    <ScalarVariable name=\"{}\" valueReference=\"{k}\" causality=\"input\" variability=\"continuous\"><Real start=\"{}\"/></ScalarVariable>  <!-- {idx} -->", xml_escape(&s.name), codegen::c_num(start));
            }
            let out_index: Vec<usize> = (0..no).map(|k| ni + k + 1).collect();
            for (k, s) in outs.iter().enumerate() {
                idx += 1;
                let _ = writeln!(x, "    <ScalarVariable name=\"{}\" valueReference=\"{}\" causality=\"output\" variability=\"continuous\" initial=\"calculated\"><Real/></ScalarVariable>  <!-- {idx} -->", xml_escape(&s.name), ni + k);
            }
            let (mut st_index, mut der_index) = (Vec::new(), Vec::new());
            if me {
                for k in 0..nx {
                    idx += 1;
                    st_index.push(idx);
                    let _ = writeln!(x, "    <ScalarVariable name=\"x[{}]\" valueReference=\"{}\" causality=\"local\" variability=\"continuous\" initial=\"calculated\"><Real/></ScalarVariable>  <!-- {idx} -->", k + 1, ni + no + k);
                }
                for (k, st) in st_index.iter().enumerate() {
                    idx += 1;
                    der_index.push(idx);
                    let _ = writeln!(x, "    <ScalarVariable name=\"der(x[{}])\" valueReference=\"{}\" causality=\"local\" variability=\"continuous\" initial=\"calculated\"><Real derivative=\"{st}\"/></ScalarVariable>  <!-- {idx} -->", k + 1, ni + no + nx + k);
                }
            }
            let _ = writeln!(x, "  </ModelVariables>\n  <ModelStructure>");
            if no > 0 {
                let _ = writeln!(x, "    <Outputs>");
                for i in &out_index {
                    let _ = writeln!(x, "      <Unknown index=\"{i}\"/>");
                }
                let _ = writeln!(x, "    </Outputs>");
            }
            if me && nx > 0 {
                let _ = writeln!(x, "    <Derivatives>");
                for i in &der_index {
                    let _ = writeln!(x, "      <Unknown index=\"{i}\"/>");
                }
                let _ = writeln!(x, "    </Derivatives>");
            }
            if no > 0 || (me && nx > 0) {
                let _ = writeln!(x, "    <InitialUnknowns>");
                let mut all: Vec<usize> = out_index.iter().chain(&st_index).chain(&der_index).copied().collect();
                all.sort_unstable();
                for i in all {
                    let _ = writeln!(x, "      <Unknown index=\"{i}\"/>");
                }
                let _ = writeln!(x, "    </InitialUnknowns>");
            }
            let _ = writeln!(x, "  </ModelStructure>\n</fmiModelDescription>");
        }
        Version::V3 => {
            let _ = writeln!(x, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
            let _ = writeln!(x, "<fmiModelDescription fmiVersion=\"3.0\" modelName=\"{desc}\" instantiationToken=\"{token}\" generationTool=\"{tool}\" variableNamingConvention=\"structured\">");
            if me {
                let _ = writeln!(x, "  <ModelExchange modelIdentifier=\"{ident}\" canBeInstantiatedOnlyOncePerProcess=\"true\"/>");
            }
            let _ = writeln!(x, "  <CoSimulation modelIdentifier=\"{ident}\" canHandleVariableCommunicationStepSize=\"true\" fixedInternalStepSize=\"{dt}\" canBeInstantiatedOnlyOncePerProcess=\"true\"/>");
            let _ = writeln!(x, "  <DefaultExperiment startTime=\"0\" stopTime=\"{}\" stepSize=\"{dt}\"/>", codegen::c_num(m.t_end));
            let _ = writeln!(x, "  <ModelVariables>");
            let time_vr = ni + no + 2 * nx;
            let _ = writeln!(x, "    <Float64 name=\"time\" valueReference=\"{time_vr}\" causality=\"independent\" variability=\"continuous\"/>");
            for (k, s) in ins.iter().enumerate() {
                let start = u0_value(&u0, &s.c).unwrap_or(0.0);
                let _ = writeln!(x, "    <Float64 name=\"{}\" valueReference=\"{k}\" causality=\"input\" variability=\"continuous\" start=\"{}\"/>", xml_escape(&s.name), codegen::c_num(start));
            }
            for (k, s) in outs.iter().enumerate() {
                let _ = writeln!(x, "    <Float64 name=\"{}\" valueReference=\"{}\" causality=\"output\" variability=\"continuous\" initial=\"calculated\"/>", xml_escape(&s.name), ni + k);
            }
            if me {
                for k in 0..nx {
                    let _ = writeln!(x, "    <Float64 name=\"x[{}]\" valueReference=\"{}\" causality=\"local\" variability=\"continuous\" initial=\"calculated\"/>", k + 1, ni + no + k);
                }
                for k in 0..nx {
                    let _ = writeln!(x, "    <Float64 name=\"der(x[{}])\" valueReference=\"{}\" causality=\"local\" variability=\"continuous\" initial=\"calculated\" derivative=\"{}\"/>", k + 1, ni + no + nx + k, ni + no + k);
                }
            }
            let _ = writeln!(x, "  </ModelVariables>\n  <ModelStructure>");
            for k in 0..no {
                let _ = writeln!(x, "    <Output valueReference=\"{}\"/>", ni + k);
            }
            if me {
                for k in 0..nx {
                    let _ = writeln!(x, "    <ContinuousStateDerivative valueReference=\"{}\"/>", ni + no + nx + k);
                }
            }
            for k in 0..no {
                let _ = writeln!(x, "    <InitialUnknown valueReference=\"{}\"/>", ni + k);
            }
            if me {
                // the states (initial = calculated) and their derivatives, as in FMI 2
                for k in 0..2 * nx {
                    let _ = writeln!(x, "    <InitialUnknown valueReference=\"{}\"/>", ni + no + k);
                }
            }
            let _ = writeln!(x, "  </ModelStructure>\n</fmiModelDescription>");
        }
    }

    // the files of the FMU
    let mut entries: Vec<(String, Vec<u8>)> = vec![
        ("modelDescription.xml".into(), x.into_bytes()),
        (format!("sources/{name}.c"), csrc.clone().into_bytes()),
        (format!("sources/{name}.h"), header.clone().into_bytes()),
        (format!("sources/{wrapper_name}"), wrapper.clone().into_bytes()),
    ];
    if opts.version == Version::V3 {
        let b = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<fmiBuildDescription fmiVersion=\"3.0\">\n  <BuildConfiguration modelIdentifier=\"{ident}\">\n    <SourceFileSet language=\"C99\">\n      <SourceFile name=\"{wrapper_name}\"/>\n    </SourceFileSet>\n  </BuildConfiguration>\n</fmiBuildDescription>\n"
        );
        entries.push(("sources/buildDescription.xml".into(), b.into_bytes()));
    }
    let _ = src_files;
    let mut notes = Vec::new();
    if opts.binary {
        match (platform(opts.version), c_compiler()) {
            (Some(plat), Some(cc)) => {
                let dir = scratch_dir("export")?;
                let res = (|| -> Result<Vec<u8>, String> {
                    for (n, body) in &entries {
                        if let Some(f) = n.strip_prefix("sources/") {
                            std::fs::write(dir.join(f), body).map_err(|e| e.to_string())?;
                        }
                    }
                    let out = dir.join(format!("{ident}.{}", lib_ext()));
                    build_shared(cc, &dir, &[wrapper_name.to_string()], &out)?;
                    std::fs::read(&out).map_err(|e| e.to_string())
                })();
                let _ = std::fs::remove_dir_all(&dir);
                entries.push((format!("binaries/{plat}/{ident}.{}", lib_ext()), res?));
            }
            (None, _) => notes.push(format!("no binary: FMI {} has no platform name for this computer; the FMU has its sources", if opts.version == Version::V2 { "2.0" } else { "3.0" })),
            (_, None) => notes.push("no binary: no C compiler was found (cc, gcc or clang); the FMU has its sources".into()),
        }
    }
    Ok(Exported { bytes: zip_files(&entries)?, model_identifier: name, notes })
}

/// The start value of an input from the init lines (`    m_U.u = 1.5;`).
fn u0_value(u0: &str, c: &str) -> Option<f64> {
    u0.lines().find_map(|l| l.trim().strip_prefix(&format!("{c} = ")).and_then(|v| v.trim_end_matches(';').trim().parse().ok()))
}

fn zip_files(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    use std::io::Write as _;
    use zip::write::SimpleFileOptions;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let err = |e: zip::result::ZipError| format!("cannot write the FMU: {e}");
    for (name, body) in entries {
        z.start_file(name.as_str(), opts).map_err(err)?;
        z.write_all(body).map_err(|e| e.to_string())?;
    }
    Ok(z.finish().map_err(err)?.into_inner())
}

/// A new empty folder for building or unpacking.
pub fn scratch_dir(what: &str) -> Result<PathBuf, String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!("numera_fmu_{what}_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).map_err(|e| format!("cannot make {}: {e}", d.display()))?;
    Ok(d)
}

// ---------------------------------------------------------------- the C interfaces
// @N@ the model's C name, @UP@ in capitals, @GUID@, @NI@/@NO@/@NX@ the numbers of inputs,
// outputs and states, @ME@ 1 when Model Exchange is offered, @VR@ the addresses of the
// inputs and outputs, @U0@ the inputs' start values.


const FMI2_C: &str = concat!(
    r#"/* FMI 2.0 interface of the model "@N@" (Co-Simulation, and Model Exchange when NM_ME is 1),
 * around its generated C. Generated by Numera. One instance at a time. */
#include "@N@.c"
"#,
    include_str!("common.c.in"),
    r#"
typedef void *fmi2Component;
typedef void *fmi2ComponentEnvironment;
typedef void *fmi2FMUstate;
typedef unsigned int fmi2ValueReference;
typedef double fmi2Real;
typedef int fmi2Integer;
typedef int fmi2Boolean;
typedef char fmi2Char;
typedef const fmi2Char *fmi2String;
typedef char fmi2Byte;
typedef enum { fmi2OK, fmi2Warning, fmi2Discard, fmi2Error, fmi2Fatal, fmi2Pending } fmi2Status;
typedef enum { fmi2ModelExchange, fmi2CoSimulation } fmi2Type;
typedef enum { fmi2DoStepStatus, fmi2PendingStatus, fmi2LastSuccessfulTime, fmi2Terminated } fmi2StatusKind;
typedef struct {
    void (*logger)(fmi2ComponentEnvironment, fmi2String, fmi2Status, fmi2String, fmi2String, ...);
    void *(*allocateMemory)(size_t, size_t);
    void (*freeMemory)(void *);
    void (*stepFinished)(fmi2ComponentEnvironment, fmi2Status);
    fmi2ComponentEnvironment componentEnvironment;
} fmi2CallbackFunctions;
typedef struct {
    fmi2Boolean newDiscreteStatesNeeded, terminateSimulation, nominalsOfContinuousStatesChanged, valuesOfContinuousStatesChanged, nextEventTimeDefined;
    fmi2Real nextEventTime;
} fmi2EventInfo;

static const fmi2CallbackFunctions *nm_cb;
static char nm_name[128];

static void nm_log(fmi2Status s, const char *msg)
{
    if (nm_cb && nm_cb->logger) nm_cb->logger(nm_cb->componentEnvironment, nm_name, s, "logStatusError", "%s", msg);
}

FMI_EXPORT const char *fmi2GetTypesPlatform(void) { return "default"; }
FMI_EXPORT const char *fmi2GetVersion(void) { return "2.0"; }
FMI_EXPORT fmi2Status fmi2SetDebugLogging(fmi2Component c, fmi2Boolean on, size_t n, const fmi2String cats[]) { (void)c; (void)on; (void)n; (void)cats; return fmi2OK; }

FMI_EXPORT fmi2Component fmi2Instantiate(fmi2String instanceName, fmi2Type type, fmi2String guid, fmi2String resources, const fmi2CallbackFunctions *functions, fmi2Boolean visible, fmi2Boolean loggingOn)
{
    (void)resources; (void)visible; (void)loggingOn;
    nm_cb = functions;
    strncpy(nm_name, instanceName ? instanceName : "@N@", sizeof nm_name - 1);
    if (nm_busy) { nm_log(fmi2Error, "this FMU has one instance at a time"); return NULL; }
    if (guid && strcmp(guid, NM_TOKEN) != 0) { nm_log(fmi2Error, "the GUID does not match the model description"); return NULL; }
    if (type == fmi2ModelExchange && !NM_ME) { nm_log(fmi2Error, "this FMU was exported for Co-Simulation only"); return NULL; }
    nm_me = type == fmi2ModelExchange;
    nm_busy = 1;
    nm_inputs0();
    nm_init();
    nm_time = 0.0;
    nm_dirty = 1;
    return (fmi2Component)&nm_busy;
}

FMI_EXPORT void fmi2FreeInstance(fmi2Component c) { (void)c; nm_busy = 0; }
FMI_EXPORT fmi2Status fmi2SetupExperiment(fmi2Component c, fmi2Boolean tolDefined, fmi2Real tol, fmi2Real start, fmi2Boolean stopDefined, fmi2Real stop)
{
    (void)c; (void)tolDefined; (void)tol; (void)stopDefined; (void)stop;
    if (!nm_me && start != 0.0) { nm_log(fmi2Error, "a co-simulation of this model starts at t = 0"); return fmi2Error; }
    nm_time = start;
    return fmi2OK;
}
FMI_EXPORT fmi2Status fmi2EnterInitializationMode(fmi2Component c) { (void)c; return fmi2OK; }
FMI_EXPORT fmi2Status fmi2ExitInitializationMode(fmi2Component c) { (void)c; nm_init(); nm_dirty = 1; return @N@_fault ? fmi2Error : fmi2OK; }
FMI_EXPORT fmi2Status fmi2Terminate(fmi2Component c) { (void)c; return fmi2OK; }
FMI_EXPORT fmi2Status fmi2Reset(fmi2Component c) { (void)c; nm_inputs0(); nm_init(); nm_dirty = 1; return fmi2OK; }

FMI_EXPORT fmi2Status fmi2GetReal(fmi2Component c, const fmi2ValueReference vr[], size_t n, fmi2Real v[])
{
    size_t k;
    (void)c;
    for (k = 0; k < n; ++k) if (!nm_get(vr[k], &v[k])) { nm_log(fmi2Error, "no such Real variable"); return fmi2Error; }
    return fmi2OK;
}
FMI_EXPORT fmi2Status fmi2SetReal(fmi2Component c, const fmi2ValueReference vr[], size_t n, const fmi2Real v[])
{
    size_t k;
    (void)c;
    for (k = 0; k < n; ++k) {
        if (vr[k] >= NM_NI) { nm_log(fmi2Error, "only the inputs can be set"); return fmi2Error; }
        *NM_VR[vr[k]] = (real_t)v[k];
    }
    nm_dirty = 1;
    return fmi2OK;
}
FMI_EXPORT fmi2Status fmi2GetInteger(fmi2Component c, const fmi2ValueReference vr[], size_t n, fmi2Integer v[]) { (void)c; (void)vr; (void)v; return n ? fmi2Error : fmi2OK; }
FMI_EXPORT fmi2Status fmi2GetBoolean(fmi2Component c, const fmi2ValueReference vr[], size_t n, fmi2Boolean v[]) { (void)c; (void)vr; (void)v; return n ? fmi2Error : fmi2OK; }
FMI_EXPORT fmi2Status fmi2GetString(fmi2Component c, const fmi2ValueReference vr[], size_t n, fmi2String v[]) { (void)c; (void)vr; (void)v; return n ? fmi2Error : fmi2OK; }
FMI_EXPORT fmi2Status fmi2SetInteger(fmi2Component c, const fmi2ValueReference vr[], size_t n, const fmi2Integer v[]) { (void)c; (void)vr; (void)v; return n ? fmi2Error : fmi2OK; }
FMI_EXPORT fmi2Status fmi2SetBoolean(fmi2Component c, const fmi2ValueReference vr[], size_t n, const fmi2Boolean v[]) { (void)c; (void)vr; (void)v; return n ? fmi2Error : fmi2OK; }
FMI_EXPORT fmi2Status fmi2SetString(fmi2Component c, const fmi2ValueReference vr[], size_t n, const fmi2String v[]) { (void)c; (void)vr; (void)v; return n ? fmi2Error : fmi2OK; }
FMI_EXPORT fmi2Status fmi2GetFMUstate(fmi2Component c, fmi2FMUstate *s) { (void)c; (void)s; return fmi2Error; }
FMI_EXPORT fmi2Status fmi2SetFMUstate(fmi2Component c, fmi2FMUstate s) { (void)c; (void)s; return fmi2Error; }
FMI_EXPORT fmi2Status fmi2FreeFMUstate(fmi2Component c, fmi2FMUstate *s) { (void)c; (void)s; return fmi2Error; }
FMI_EXPORT fmi2Status fmi2SerializedFMUstateSize(fmi2Component c, fmi2FMUstate s, size_t *n) { (void)c; (void)s; (void)n; return fmi2Error; }
FMI_EXPORT fmi2Status fmi2SerializeFMUstate(fmi2Component c, fmi2FMUstate s, fmi2Byte b[], size_t n) { (void)c; (void)s; (void)b; (void)n; return fmi2Error; }
FMI_EXPORT fmi2Status fmi2DeSerializeFMUstate(fmi2Component c, const fmi2Byte b[], size_t n, fmi2FMUstate *s) { (void)c; (void)b; (void)n; (void)s; return fmi2Error; }
FMI_EXPORT fmi2Status fmi2GetDirectionalDerivative(fmi2Component c, const fmi2ValueReference u[], size_t nu, const fmi2ValueReference z[], size_t nz, const fmi2Real dv[], fmi2Real dz[]) { (void)c; (void)u; (void)nu; (void)z; (void)nz; (void)dv; (void)dz; return fmi2Error; }

/* Co-Simulation */
FMI_EXPORT fmi2Status fmi2SetRealInputDerivatives(fmi2Component c, const fmi2ValueReference vr[], size_t n, const fmi2Integer order[], const fmi2Real v[]) { (void)c; (void)vr; (void)order; (void)v; return n ? fmi2Error : fmi2OK; }
FMI_EXPORT fmi2Status fmi2GetRealOutputDerivatives(fmi2Component c, const fmi2ValueReference vr[], size_t n, const fmi2Integer order[], fmi2Real v[]) { (void)c; (void)vr; (void)order; (void)v; return n ? fmi2Error : fmi2OK; }
FMI_EXPORT fmi2Status fmi2DoStep(fmi2Component c, fmi2Real t, fmi2Real h, fmi2Boolean noSetPrior)
{
    (void)c; (void)noSetPrior;
    if (!nm_do_step(t, h)) {
        nm_log(fmi2Error, @N@_fault ? "the model stopped (a value is not finite, or its equations could not be solved)" : "a step must start where the last one ended");
        return fmi2Error;
    }
    return fmi2OK;
}
FMI_EXPORT fmi2Status fmi2CancelStep(fmi2Component c) { (void)c; return fmi2Error; }
FMI_EXPORT fmi2Status fmi2GetStatus(fmi2Component c, const fmi2StatusKind s, fmi2Status *v) { (void)c; (void)s; (void)v; return fmi2Discard; }
FMI_EXPORT fmi2Status fmi2GetRealStatus(fmi2Component c, const fmi2StatusKind s, fmi2Real *v)
{
    (void)c;
    if (s != fmi2LastSuccessfulTime) return fmi2Discard;
    *v = nm_comm_time();
    return fmi2OK;
}
FMI_EXPORT fmi2Status fmi2GetIntegerStatus(fmi2Component c, const fmi2StatusKind s, fmi2Integer *v) { (void)c; (void)s; (void)v; return fmi2Discard; }
FMI_EXPORT fmi2Status fmi2GetBooleanStatus(fmi2Component c, const fmi2StatusKind s, fmi2Boolean *v) { (void)c; (void)s; (void)v; return fmi2Discard; }
FMI_EXPORT fmi2Status fmi2GetStringStatus(fmi2Component c, const fmi2StatusKind s, fmi2String *v) { (void)c; (void)s; (void)v; return fmi2Discard; }

/* Model Exchange */
FMI_EXPORT fmi2Status fmi2EnterEventMode(fmi2Component c) { (void)c; return fmi2OK; }
FMI_EXPORT fmi2Status fmi2NewDiscreteStates(fmi2Component c, fmi2EventInfo *e)
{
    (void)c;
    e->newDiscreteStatesNeeded = 0; e->terminateSimulation = 0; e->nominalsOfContinuousStatesChanged = 0;
    e->valuesOfContinuousStatesChanged = 0; e->nextEventTimeDefined = 0; e->nextEventTime = 0.0;
    return fmi2OK;
}
FMI_EXPORT fmi2Status fmi2EnterContinuousTimeMode(fmi2Component c) { (void)c; return fmi2OK; }
FMI_EXPORT fmi2Status fmi2CompletedIntegratorStep(fmi2Component c, fmi2Boolean noSetPrior, fmi2Boolean *enterEventMode, fmi2Boolean *terminate)
{
    (void)c; (void)noSetPrior;
    *enterEventMode = 0; *terminate = 0;
    return fmi2OK;
}
FMI_EXPORT fmi2Status fmi2SetTime(fmi2Component c, fmi2Real t) { (void)c; nm_time = t; nm_dirty = 1; return fmi2OK; }
FMI_EXPORT fmi2Status fmi2SetContinuousStates(fmi2Component c, const fmi2Real x[], size_t n)
{
    size_t k;
    (void)c; (void)x;
    if (n != NM_NX) return fmi2Error;
#if NM_NX > 0
    for (k = 0; k < n; ++k) X[k] = (real_t)x[k];
#else
    (void)k;
#endif
    nm_dirty = 1;
    return fmi2OK;
}
FMI_EXPORT fmi2Status fmi2GetDerivatives(fmi2Component c, fmi2Real dx[], size_t n)
{
    size_t k;
    (void)c;
    if (n != NM_NX) return fmi2Error;
#if NM_NX > 0
    {
        real_t d[NX_ALLOC];
        nm_derivatives(d);
        for (k = 0; k < n; ++k) dx[k] = (double)d[k];
    }
#else
    (void)k; (void)dx;
#endif
    return fmi2OK;
}
FMI_EXPORT fmi2Status fmi2GetEventIndicators(fmi2Component c, fmi2Real g[], size_t n) { (void)c; (void)g; return n ? fmi2Error : fmi2OK; }
FMI_EXPORT fmi2Status fmi2GetContinuousStates(fmi2Component c, fmi2Real x[], size_t n)
{
    size_t k;
    (void)c;
    if (n != NM_NX) return fmi2Error;
#if NM_NX > 0
    for (k = 0; k < n; ++k) x[k] = (double)X[k];
#else
    (void)k; (void)x;
#endif
    return fmi2OK;
}
FMI_EXPORT fmi2Status fmi2GetNominalsOfContinuousStates(fmi2Component c, fmi2Real x[], size_t n)
{
    size_t k;
    (void)c;
    for (k = 0; k < n; ++k) x[k] = 1.0;
    return fmi2OK;
}
"#
);

const FMI3_C: &str = concat!(
    r#"/* FMI 3.0 interface of the model "@N@" (Co-Simulation, and Model Exchange when NM_ME is 1),
 * around its generated C. Generated by Numera. One instance at a time. */
#include <stdbool.h>
#include <stdint.h>
#include "@N@.c"
"#,
    include_str!("common.c.in"),
    r#"
typedef void *fmi3Instance;
typedef void *fmi3InstanceEnvironment;
typedef unsigned int fmi3ValueReference;
typedef enum { fmi3OK, fmi3Warning, fmi3Discard, fmi3Error, fmi3Fatal } fmi3Status;
typedef void (*fmi3LogMessageCallback)(fmi3InstanceEnvironment, fmi3Status, const char *, const char *);

static fmi3LogMessageCallback nm_logger;
static fmi3InstanceEnvironment nm_env;

static void nm_log(fmi3Status s, const char *msg)
{
    if (nm_logger) nm_logger(nm_env, s, "logStatusError", msg);
}

static fmi3Instance nm_instantiate(const char *token, fmi3InstanceEnvironment env, fmi3LogMessageCallback log, int me)
{
    nm_logger = log;
    nm_env = env;
    if (nm_busy) { nm_log(fmi3Error, "this FMU has one instance at a time"); return NULL; }
    if (token && strcmp(token, NM_TOKEN) != 0) { nm_log(fmi3Error, "the instantiation token does not match the model description"); return NULL; }
    if (me && !NM_ME) { nm_log(fmi3Error, "this FMU was exported for Co-Simulation only"); return NULL; }
    nm_me = me;
    nm_busy = 1;
    nm_inputs0();
    nm_init();
    nm_time = 0.0;
    nm_dirty = 1;
    return (fmi3Instance)&nm_busy;
}

FMI_EXPORT const char *fmi3GetVersion(void) { return "3.0"; }
FMI_EXPORT fmi3Status fmi3SetDebugLogging(fmi3Instance c, bool on, size_t n, const char *const cats[]) { (void)c; (void)on; (void)n; (void)cats; return fmi3OK; }
FMI_EXPORT fmi3Instance fmi3InstantiateModelExchange(const char *name, const char *token, const char *resources, bool visible, bool loggingOn, fmi3InstanceEnvironment env, fmi3LogMessageCallback log)
{
    (void)name; (void)resources; (void)visible; (void)loggingOn;
    return nm_instantiate(token, env, log, 1);
}
FMI_EXPORT fmi3Instance fmi3InstantiateCoSimulation(const char *name, const char *token, const char *resources, bool visible, bool loggingOn, bool eventModeUsed, bool earlyReturnAllowed,
    const fmi3ValueReference required[], size_t nRequired, fmi3InstanceEnvironment env, fmi3LogMessageCallback log, void *intermediateUpdate)
{
    (void)name; (void)resources; (void)visible; (void)loggingOn; (void)eventModeUsed; (void)earlyReturnAllowed; (void)required; (void)nRequired; (void)intermediateUpdate;
    return nm_instantiate(token, env, log, 0);
}
FMI_EXPORT fmi3Instance fmi3InstantiateScheduledExecution(void) { return NULL; }
FMI_EXPORT void fmi3FreeInstance(fmi3Instance c) { (void)c; nm_busy = 0; }
FMI_EXPORT fmi3Status fmi3EnterInitializationMode(fmi3Instance c, bool tolDefined, double tol, double start, bool stopDefined, double stop)
{
    (void)c; (void)tolDefined; (void)tol; (void)stopDefined; (void)stop;
    if (!nm_me && start != 0.0) { nm_log(fmi3Error, "a co-simulation of this model starts at t = 0"); return fmi3Error; }
    nm_time = start;
    return fmi3OK;
}
FMI_EXPORT fmi3Status fmi3ExitInitializationMode(fmi3Instance c) { (void)c; nm_init(); nm_dirty = 1; return @N@_fault ? fmi3Error : fmi3OK; }
FMI_EXPORT fmi3Status fmi3EnterEventMode(fmi3Instance c) { (void)c; return fmi3OK; }
FMI_EXPORT fmi3Status fmi3Terminate(fmi3Instance c) { (void)c; return fmi3OK; }
FMI_EXPORT fmi3Status fmi3Reset(fmi3Instance c) { (void)c; nm_inputs0(); nm_init(); nm_dirty = 1; return fmi3OK; }

FMI_EXPORT fmi3Status fmi3GetFloat64(fmi3Instance c, const fmi3ValueReference vr[], size_t n, double v[], size_t nv)
{
    size_t k;
    (void)c;
    if (nv < n) return fmi3Error;
    for (k = 0; k < n; ++k) {
        if (vr[k] == NM_NI + NM_NO + 2 * NM_NX) { v[k] = nm_me ? nm_time : (double)K * @UP@_DT; continue; }
        if (!nm_get(vr[k], &v[k])) { nm_log(fmi3Error, "no such Float64 variable"); return fmi3Error; }
    }
    return fmi3OK;
}
FMI_EXPORT fmi3Status fmi3SetFloat64(fmi3Instance c, const fmi3ValueReference vr[], size_t n, const double v[], size_t nv)
{
    size_t k;
    (void)c;
    if (nv < n) return fmi3Error;
    for (k = 0; k < n; ++k) {
        if (vr[k] >= NM_NI) { nm_log(fmi3Error, "only the inputs can be set"); return fmi3Error; }
        *NM_VR[vr[k]] = (real_t)v[k];
    }
    nm_dirty = 1;
    return fmi3OK;
}
#define NM_NONE(f) FMI_EXPORT fmi3Status f(fmi3Instance c, const fmi3ValueReference vr[], size_t n) { (void)c; (void)vr; return n ? fmi3Error : fmi3OK; }
NM_NONE(fmi3GetFloat32) NM_NONE(fmi3GetInt8) NM_NONE(fmi3GetUInt8) NM_NONE(fmi3GetInt16) NM_NONE(fmi3GetUInt16) NM_NONE(fmi3GetInt32) NM_NONE(fmi3GetUInt32)
NM_NONE(fmi3GetInt64) NM_NONE(fmi3GetUInt64) NM_NONE(fmi3GetBoolean) NM_NONE(fmi3GetString) NM_NONE(fmi3GetBinary) NM_NONE(fmi3GetClock)
NM_NONE(fmi3SetFloat32) NM_NONE(fmi3SetInt8) NM_NONE(fmi3SetUInt8) NM_NONE(fmi3SetInt16) NM_NONE(fmi3SetUInt16) NM_NONE(fmi3SetInt32) NM_NONE(fmi3SetUInt32)
NM_NONE(fmi3SetInt64) NM_NONE(fmi3SetUInt64) NM_NONE(fmi3SetBoolean) NM_NONE(fmi3SetString) NM_NONE(fmi3SetBinary) NM_NONE(fmi3SetClock)
NM_NONE(fmi3GetIntervalDecimal) NM_NONE(fmi3GetIntervalFraction) NM_NONE(fmi3GetShiftDecimal) NM_NONE(fmi3GetShiftFraction)
NM_NONE(fmi3SetIntervalDecimal) NM_NONE(fmi3SetIntervalFraction) NM_NONE(fmi3SetShiftDecimal) NM_NONE(fmi3SetShiftFraction)
#define NM_ERROR(f) FMI_EXPORT fmi3Status f(fmi3Instance c) { (void)c; return fmi3Error; }
NM_ERROR(fmi3GetNumberOfVariableDependencies) NM_ERROR(fmi3GetVariableDependencies) NM_ERROR(fmi3GetFMUState) NM_ERROR(fmi3SetFMUState)
NM_ERROR(fmi3FreeFMUState) NM_ERROR(fmi3SerializedFMUStateSize) NM_ERROR(fmi3SerializeFMUState) NM_ERROR(fmi3DeserializeFMUState)
NM_ERROR(fmi3GetDirectionalDerivative) NM_ERROR(fmi3GetAdjointDerivative) NM_ERROR(fmi3EnterConfigurationMode) NM_ERROR(fmi3ExitConfigurationMode)
NM_ERROR(fmi3EvaluateDiscreteStates) NM_ERROR(fmi3GetOutputDerivatives) NM_ERROR(fmi3ActivateModelPartition) NM_ERROR(fmi3EnterStepMode)

FMI_EXPORT fmi3Status fmi3UpdateDiscreteStates(fmi3Instance c, bool *needUpdate, bool *terminate, bool *nominalsChanged, bool *valuesChanged, bool *nextDefined, double *next)
{
    (void)c;
    *needUpdate = false; *terminate = false; *nominalsChanged = false; *valuesChanged = false; *nextDefined = false; *next = 0.0;
    return fmi3OK;
}

/* Co-Simulation */
FMI_EXPORT fmi3Status fmi3DoStep(fmi3Instance c, double t, double h, bool noSetPrior, bool *eventNeeded, bool *terminate, bool *earlyReturn, double *lastTime)
{
    (void)c; (void)noSetPrior;
    *eventNeeded = false; *terminate = false; *earlyReturn = false;
    if (!nm_do_step(t, h)) {
        nm_log(fmi3Error, @N@_fault ? "the model stopped (a value is not finite, or its equations could not be solved)" : "a step must start where the last one ended");
        *lastTime = nm_comm_time();
        return fmi3Error;
    }
    *lastTime = t + h;
    return fmi3OK;
}

/* Model Exchange */
FMI_EXPORT fmi3Status fmi3EnterContinuousTimeMode(fmi3Instance c) { (void)c; return fmi3OK; }
FMI_EXPORT fmi3Status fmi3CompletedIntegratorStep(fmi3Instance c, bool noSetPrior, bool *enterEventMode, bool *terminate)
{
    (void)c; (void)noSetPrior;
    *enterEventMode = false; *terminate = false;
    return fmi3OK;
}
FMI_EXPORT fmi3Status fmi3SetTime(fmi3Instance c, double t) { (void)c; nm_time = t; nm_dirty = 1; return fmi3OK; }
FMI_EXPORT fmi3Status fmi3SetContinuousStates(fmi3Instance c, const double x[], size_t n)
{
    size_t k;
    (void)c; (void)x;
    if (n != NM_NX) return fmi3Error;
#if NM_NX > 0
    for (k = 0; k < n; ++k) X[k] = (real_t)x[k];
#else
    (void)k;
#endif
    nm_dirty = 1;
    return fmi3OK;
}
FMI_EXPORT fmi3Status fmi3GetContinuousStateDerivatives(fmi3Instance c, double dx[], size_t n)
{
    size_t k;
    (void)c;
    if (n != NM_NX) return fmi3Error;
#if NM_NX > 0
    {
        real_t d[NX_ALLOC];
        nm_derivatives(d);
        for (k = 0; k < n; ++k) dx[k] = (double)d[k];
    }
#else
    (void)k; (void)dx;
#endif
    return fmi3OK;
}
FMI_EXPORT fmi3Status fmi3GetEventIndicators(fmi3Instance c, double g[], size_t n) { (void)c; (void)g; return n ? fmi3Error : fmi3OK; }
FMI_EXPORT fmi3Status fmi3GetContinuousStates(fmi3Instance c, double x[], size_t n)
{
    size_t k;
    (void)c;
    if (n != NM_NX) return fmi3Error;
#if NM_NX > 0
    for (k = 0; k < n; ++k) x[k] = (double)X[k];
#else
    (void)k; (void)x;
#endif
    return fmi3OK;
}
FMI_EXPORT fmi3Status fmi3GetNominalsOfContinuousStates(fmi3Instance c, double x[], size_t n)
{
    size_t k;
    (void)c;
    for (k = 0; k < n; ++k) x[k] = 1.0;
    return fmi3OK;
}
FMI_EXPORT fmi3Status fmi3GetNumberOfEventIndicators(fmi3Instance c, size_t *n) { (void)c; *n = 0; return fmi3OK; }
FMI_EXPORT fmi3Status fmi3GetNumberOfContinuousStates(fmi3Instance c, size_t *n) { (void)c; *n = NM_NX; return fmi3OK; }
"#
);
