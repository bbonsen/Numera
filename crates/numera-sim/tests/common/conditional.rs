//! Conditional subsystems, merge and bus models shared by their tests and the SIL tests.
//! `SOLVER` is replaced by the solver under test.
#![allow(dead_code)]

/// Two enabled subsystems driven by a pulse (on 0–1, off 1–2, on 2–3 …), each integrating
/// 1: one holds its state and output, the other resets both.
pub const ENABLED: &str = r#"{"name":"enabled","dt":0.01,"t_end":3.5,"solver":"SOLVER","blocks":[
 {"id":"one","type":"constant","value":1},
 {"id":"p","type":"pulse","period":2,"duty":0.5},
 {"id":"held","type":"subsystem","control":"enabled","blocks":[
   {"id":"u","type":"inport"},{"id":"i","type":"integrator"},{"id":"d","type":"unit_delay","ts":0.1},
   {"id":"y","type":"outport"},{"id":"yd","type":"outport"}],
  "connections":[["u","i"],["i","y"],["i","d"],["d","yd"]]},
 {"id":"fresh","type":"subsystem","control":"enabled","reset_states":true,"reset_outputs":true,"initial_outputs":[-1],"blocks":[
   {"id":"u","type":"inport"},{"id":"i","type":"integrator","x0":0.5},{"id":"y","type":"outport"}],
  "connections":[["u","i"],["i","y"]]},
 {"id":"h","type":"outport"},{"id":"hd","type":"outport"},{"id":"r","type":"outport"}],
 "connections":[["one","held:1"],["p","held:2"],["one","fresh:1"],["p","fresh:2"],["held:1","h"],["held:2","hd"],["fresh","r"]]}"#;

/// A triggered subsystem counting the rising edges of a sine and sampling a ramp at them;
/// an enabled-and-triggered one counting only while a step is on.
pub const TRIGGERED: &str = r#"{"name":"triggered","dt":0.01,"t_end":4.2,"solver":"SOLVER","blocks":[
 {"id":"w","type":"sine","frequency":1,"phase":0.5},
 {"id":"r","type":"ramp","slope":1},
 {"id":"en","type":"step","time":2,"before":0,"after":1},
 {"id":"cnt","type":"subsystem","control":"triggered","trigger":"rising","blocks":[
   {"id":"u","type":"inport"},{"id":"one","type":"constant","value":1},{"id":"s","type":"sum","signs":"++"},
   {"id":"d","type":"unit_delay"},{"id":"n","type":"outport"},{"id":"sample","type":"outport"}],
  "connections":[["one","s:1"],["d","s:2"],["s","d"],["s","n"],["u","sample"]]},
 {"id":"both","type":"subsystem","control":"enabled_triggered","trigger":"either","blocks":[
   {"id":"one","type":"constant","value":1},{"id":"s","type":"sum","signs":"++"},
   {"id":"d","type":"unit_delay"},{"id":"n","type":"outport"}],
  "connections":[["one","s:1"],["d","s:2"],["s","d"],["s","n"]]},
 {"id":"n","type":"outport"},{"id":"sample","type":"outport"},{"id":"m","type":"outport"}],
 "connections":[["r","cnt:1"],["w","cnt:2"],["cnt:1","n"],["cnt:2","sample"],["en","both:1"],["w","both:2"],["both","m"]]}"#;

/// A chart sends `tick` every 0.3 s; a function-call subsystem counts the calls.
pub const FUNCTION_CALL: &str = r#"{"name":"fcall","dt":0.01,"t_end":1.5,"solver":"SOLVER","blocks":[
 {"id":"s","type":"chart","outputs":["sent"],"ts":0.1,"events":[{"name":"tick","scope":"output"}],
  "states":[{"name":"S"}],
  "transitions":[{"from":"S","to":"S","every":0.3,"action":"send(tick);\nsent = sent + 1;"}]},
 {"id":"f","type":"subsystem","control":"triggered","trigger":"function_call","blocks":[
   {"id":"one","type":"constant","value":1},{"id":"s","type":"sum","signs":"++"},
   {"id":"d","type":"unit_delay"},{"id":"n","type":"outport"}],
  "connections":[["one","s:1"],["d","s:2"],["s","d"],["s","n"]]},
 {"id":"calls","type":"outport"},{"id":"sent","type":"outport"}],
 "connections":[["s:2","f"],["f","calls"],["s:1","sent"]]}"#;

/// y = 2u for u > 0.5, −u for u < −0.5, else 0 (default action), with if-action subsystems
/// and a merge; the same with a switch case on round(3·sin).
pub const IF_MERGE: &str = r#"{"name":"ifmerge","dt":0.01,"t_end":3,"solver":"SOLVER","blocks":[
 {"id":"u","type":"sine","frequency":0.5,"amplitude":2},
 {"id":"c","type":"if","inputs":1,"conditions":["u1 > 0.5","u1 < -0.5"]},
 {"id":"pos","type":"subsystem","control":"action","blocks":[
   {"id":"x","type":"inport"},{"id":"g","type":"gain","k":2},{"id":"y","type":"outport"}],
  "connections":[["x","g"],["g","y"]]},
 {"id":"neg","type":"subsystem","control":"action","blocks":[
   {"id":"x","type":"inport"},{"id":"g","type":"gain","k":-1},{"id":"y","type":"outport"}],
  "connections":[["x","g"],["g","y"]]},
 {"id":"mid","type":"subsystem","control":"action","blocks":[
   {"id":"z","type":"constant","value":0},{"id":"y","type":"outport"}],
  "connections":[["z","y"]]},
 {"id":"m","type":"merge","inputs":3},
 {"id":"k","type":"gain","k":1.5},
 {"id":"sc","type":"switch_case","cases":[[1,2],-1]},
 {"id":"a","type":"subsystem","control":"action","blocks":[
   {"id":"c","type":"constant","value":10},{"id":"y","type":"outport"}],"connections":[["c","y"]]},
 {"id":"b","type":"subsystem","control":"action","blocks":[
   {"id":"c","type":"constant","value":20},{"id":"y","type":"outport"}],"connections":[["c","y"]]},
 {"id":"o","type":"subsystem","control":"action","reset_states":true,"blocks":[
   {"id":"i","type":"discrete_integrator","k":1},{"id":"one","type":"constant","value":1},{"id":"y","type":"outport"}],
  "connections":[["one","i"],["i","y"]]},
 {"id":"ms","type":"merge","inputs":3,"y0":-5},
 {"id":"y","type":"outport"},{"id":"ys","type":"outport"}],
 "connections":[["u","c"],["c:1","pos:2"],["c:2","neg:2"],["c:3","mid:1"],["u","pos:1"],["u","neg:1"],
   ["pos","m:1"],["neg","m:2"],["mid","m:3"],["m","y"],
   ["u","k"],["k","sc"],["sc:1","a:1"],["sc:2","b:1"],["sc:3","o:1"],["a","ms:1"],["b","ms:2"],["o","ms:3"],["ms","ys"]]}"#;

/// A nested bus into a subsystem, elements selected inside and outside, a bus outport and a
/// bus through a unit delay.
pub const BUS: &str = r#"{"name":"bus","dt":0.01,"t_end":1,"solver":"SOLVER","blocks":[
 {"id":"speed","type":"sine","frequency":1},
 {"id":"pos","type":"ramp","slope":2},
 {"id":"temp","type":"constant","value":[20, 21]},
 {"id":"motion","type":"bus_creator","inputs":2},
 {"id":"all","type":"bus_creator","inputs":2,"names":["motion","temps"]},
 {"id":"d","type":"unit_delay","x0":[0,0,0,0]},
 {"id":"sub","type":"subsystem","blocks":[
   {"id":"b","type":"inport"},{"id":"sel","type":"bus_selector","select":["motion.pos","temps"]},
   {"id":"g","type":"gain","k":3},{"id":"y","type":"outport"},{"id":"t","type":"outport"}],
  "connections":[["b","sel"],["sel:1","g"],["g","y"],["sel:2","t"]]},
 {"id":"pick","type":"bus_selector","select":["motion"]},
 {"id":"inner","type":"bus_selector","select":["speed"]},
 {"id":"scope","type":"scope"},
 {"id":"y","type":"outport"},{"id":"t","type":"outport"},{"id":"bus","type":"outport"},{"id":"late","type":"outport"},{"id":"sp","type":"outport"}],
 "connections":[["speed","motion:1"],["pos","motion:2"],["motion","all:1"],["temp","all:2"],["all","sub"],
   ["sub:1","y"],["sub:2","t"],["all","bus"],["all","d"],["d","late"],["all","pick"],["pick","inner"],["inner","sp"],["all","scope"]]}"#;

/// Continuous blocks in triggered subsystems: an integrator and a first-order lag of a ramp,
/// sampled at the rising edges of a pulse (0.5, 1.0, …); the same in an enabled-and-triggered
/// subsystem whose states only advance while a step is on (after t = 1.2).
pub const TRIGGERED_CONTINUOUS: &str = r#"{"name":"trigcont","dt":0.01,"t_end":2.2,"solver":"SOLVER","blocks":[
 {"id":"r","type":"ramp","slope":1},
 {"id":"p","type":"pulse","period":0.5,"duty":0.5},
 {"id":"en","type":"step","time":1.2},
 {"id":"s","type":"subsystem","control":"triggered","blocks":[
   {"id":"u","type":"inport"},{"id":"i","type":"integrator"},{"id":"lag","type":"transfer_fn","num":[1],"den":[0.5,1]},
   {"id":"y","type":"outport"},{"id":"l","type":"outport"}],
  "connections":[["u","i"],["u","lag"],["i","y"],["lag","l"]]},
 {"id":"e","type":"subsystem","control":"enabled_triggered","blocks":[
   {"id":"u","type":"inport"},{"id":"i","type":"integrator","x0":1},{"id":"y","type":"outport"}],
  "connections":[["u","i"],["i","y"]]},
 {"id":"y","type":"outport"},{"id":"l","type":"outport"},{"id":"ye","type":"outport"}],
 "connections":[["r","s:1"],["p","s:2"],["s:1","y"],["s:2","l"],["r","e:1"],["en","e:2"],["p","e:3"],["e","ye"]]}"#;

/// Transport delays (0.3 s) of a ramp in enabled subsystems driven by a pulse (on 0–1,
/// off 1–2, on 2–3): one holds, one starts again (initial output −1) when enabled; and one in
/// a triggered subsystem sampling at the rising edges of a faster pulse.
pub const DELAYS_IN_CONDITIONAL: &str = r#"{"name":"conddelay","dt":0.01,"t_end":3,"solver":"SOLVER","blocks":[
 {"id":"r","type":"ramp","slope":1},
 {"id":"p","type":"pulse","period":2,"duty":0.5},
 {"id":"q","type":"pulse","period":0.25,"duty":0.5},
 {"id":"held","type":"subsystem","control":"enabled","blocks":[
   {"id":"u","type":"inport"},{"id":"d","type":"transport_delay","delay":0.3},{"id":"y","type":"outport"}],
  "connections":[["u","d"],["d","y"]]},
 {"id":"fresh","type":"subsystem","control":"enabled","reset_states":true,"blocks":[
   {"id":"u","type":"inport"},{"id":"d","type":"transport_delay","delay":0.3,"initial":-1},{"id":"y","type":"outport"}],
  "connections":[["u","d"],["d","y"]]},
 {"id":"trig","type":"subsystem","control":"triggered","blocks":[
   {"id":"u","type":"inport"},{"id":"d","type":"transport_delay","delay":0.3},{"id":"y","type":"outport"}],
  "connections":[["u","d"],["d","y"]]},
 {"id":"h","type":"outport"},{"id":"f","type":"outport"},{"id":"tr","type":"outport"}],
 "connections":[["r","held:1"],["p","held:2"],["r","fresh:1"],["p","fresh:2"],["r","trig:1"],["q","trig:2"],["held","h"],["fresh","f"],["trig","tr"]]}"#;

/// A chart (counting its executions), a script with state (summing its input) and a
/// derivative block in an enabled subsystem that resets its states, and the same in a
/// triggered subsystem.
pub const USER_IN_CONDITIONAL: &str = r#"{"name":"condusr","dt":0.01,"t_end":3,"solver":"SOLVER","blocks":[
 {"id":"r","type":"ramp","slope":1},
 {"id":"p","type":"pulse","period":2,"duty":0.5},
 {"id":"q","type":"pulse","period":0.25,"duty":0.5},
 {"id":"en","type":"subsystem","control":"enabled","reset_states":true,"blocks":[INNER]},
 {"id":"tg","type":"subsystem","control":"triggered","blocks":[INNER]},
 {"id":"ne","type":"outport"},{"id":"se","type":"outport"},{"id":"de","type":"outport"},
 {"id":"nt","type":"outport"},{"id":"st","type":"outport"},{"id":"dt","type":"outport"}],
 "connections":[["r","en:1"],["p","en:2"],["r","tg:1"],["q","tg:2"],
  ["en:1","ne"],["en:2","se"],["en:3","de"],["tg:1","nt"],["tg:2","st"],["tg:3","dt"]]}"#;

/// The blocks inside the subsystems of [`USER_IN_CONDITIONAL`].
pub const USER_INNER: &str = r#"{"id":"u","type":"inport"},
   {"id":"c","type":"chart","outputs":["n"],"ts":0.1,"states":[{"name":"A","entry":"n = 0;","during":"n = n + 1;"}]},
   {"id":"s","type":"script","inputs":["u"],"outputs":["y"],"state":{"acc":0},"ts":0.1,"code":"acc = acc + u; y = acc;"},
   {"id":"d","type":"derivative"},
   {"id":"n","type":"outport"},{"id":"y","type":"outport"},{"id":"dy","type":"outport"}],
  "connections":[["u","s"],["u","d"],["c","n"],["s","y"],["d","dy"]"#;

/// [`USER_IN_CONDITIONAL`] with its subsystems filled in.
pub fn user_in_conditional() -> String {
    USER_IN_CONDITIONAL.replace("INNER]}", &format!("{USER_INNER}]}}"))
}

/// An exact chart in an enabled subsystem (on for [0, 1) and [2, 3)): it goes to B when the
/// ramp passes 0.437 (between its 0.1 s samples) and back to A past 1.5, which happens while
/// the subsystem is off, so it only goes back at t = 2.
pub const EXACT_IN_ENABLED: &str = r#"{"name":"condexact","dt":0.01,"t_end":3,"solver":"SOLVER","blocks":[
 {"id":"r","type":"ramp","slope":1},
 {"id":"p","type":"pulse","period":2,"duty":0.5},
 {"id":"en","type":"subsystem","control":"enabled","blocks":[
   {"id":"u","type":"inport"},
   {"id":"c","type":"chart","inputs":["u"],"outputs":["s","k"],"ts":0.1,"exact":true,
    "states":[{"name":"A","entry":"s = 0;"},{"name":"B","entry":"s = 1; k = k + 1;"}],
    "transitions":[{"from":"A","to":"B","guard":"u > 0.437 && u < 1"},{"from":"B","to":"A","guard":"u > 1.5"}]},
   {"id":"s","type":"outport"},{"id":"k","type":"outport"}],
  "connections":[["u","c"],["c:1","s"],["c:2","k"]]},
 {"id":"s","type":"outport"},{"id":"k","type":"outport"}],
 "connections":[["r","en:1"],["p","en:2"],["en:1","s"],["en:2","k"]]}"#;

/// Bus types: `Motion` (speed, pos of width 2) nested in `Status` with an int8, a boolean and
/// a single element; a nonvirtual Status bus into a subsystem with a typed inport and out of
/// a typed top-level outport (a C struct); a typed top-level inport of type Motion.
pub const TYPED_BUS: &str = r#"{"name":"typedbus","dt":0.01,"t_end":2,"solver":"SOLVER",
 "bus_types":{
   "Motion":[{"name":"speed","unit":"m/s"},{"name":"pos","width":2}],
   "Status":[{"name":"motion","bus":"Motion"},{"name":"mode","type":"int8"},{"name":"on","type":"boolean"},{"name":"level","type":"single"}]},
 "blocks":[
 {"id":"speed","type":"sine","frequency":1,"amplitude":3},
 {"id":"r","type":"ramp","slope":0.5},
 {"id":"pos","type":"mux","inputs":2},
 {"id":"m","type":"bus_creator","inputs":2,"bus_type":"Motion"},
 {"id":"mode","type":"sine","frequency":0.7,"amplitude":200},
 {"id":"on","type":"sine","frequency":0.5,"amplitude":1},
 {"id":"level","type":"ramp","slope":0.123456789},
 {"id":"st","type":"bus_creator","inputs":4,"bus_type":"Status","nonvirtual":true},
 {"id":"sub","type":"subsystem","blocks":[
   {"id":"b","type":"inport","bus_type":"Status"},{"id":"sel","type":"bus_selector","select":["motion.speed","mode"]},
   {"id":"g","type":"gain","k":2},{"id":"y","type":"outport"},{"id":"md","type":"outport"}],
  "connections":[["b","sel"],["sel:1","g"],["g","y"],["sel:2","md"]]},
 {"id":"cmd","type":"inport","bus_type":"Motion","value":[1.5,2,3]},
 {"id":"pick","type":"bus_selector","select":["pos"]},
 {"id":"out","type":"outport","bus_type":"Status"},
 {"id":"y","type":"outport"},{"id":"md","type":"outport"},{"id":"cpos","type":"outport"}],
 "connections":[["speed","m:1"],["r","pos:1"],["speed","pos:2"],["pos","m:2"],
   ["m","st:1"],["mode","st:2"],["on","st:3"],["level","st:4"],["st","sub"],["st","out"],
   ["sub:1","y"],["sub:2","md"],["cmd","pick"],["pick","cpos"]]}"#;

/// A nonvirtual bus of type Pair (a double `a`, an int8 `n`) through a unit delay and a switch,
/// and made in two action subsystems whose outputs a merge block picks.
pub const BUS_THROUGH: &str = r#"{"name":"busthrough","dt":0.01,"t_end":3,"solver":"SOLVER",
 "bus_types":{"Pair":[{"name":"a"},{"name":"n","type":"int8"}]},
 "blocks":[
 {"id":"s","type":"sine","frequency":0.5,"amplitude":3},
 {"id":"r","type":"ramp","slope":60},
 {"id":"bc","type":"bus_creator","inputs":2,"bus_type":"Pair","nonvirtual":true},
 {"id":"d","type":"unit_delay","ts":0.05},
 {"id":"p","type":"pulse","period":0.4,"duty":0.5},
 {"id":"sw","type":"switch","threshold":0.5},
 {"id":"c","type":"if","inputs":1,"conditions":["u1 > 0"]},
 {"id":"pos","type":"subsystem","control":"action","blocks":[
   {"id":"x","type":"inport"},{"id":"k","type":"constant","value":7.6},
   {"id":"b","type":"bus_creator","inputs":2,"bus_type":"Pair","nonvirtual":true},{"id":"y","type":"outport"}],
  "connections":[["x","b:1"],["k","b:2"],["b","y"]]},
 {"id":"neg","type":"subsystem","control":"action","blocks":[
   {"id":"x","type":"inport"},{"id":"k","type":"constant","value":-7.6},{"id":"g","type":"gain","k":-1},
   {"id":"b","type":"bus_creator","inputs":2,"bus_type":"Pair","nonvirtual":true},{"id":"y","type":"outport"}],
  "connections":[["x","g"],["g","b:1"],["k","b:2"],["b","y"]]},
 {"id":"m","type":"merge","inputs":2},
 {"id":"sd","type":"bus_selector","select":["n"]},
 {"id":"ss","type":"bus_selector","select":["a","n"]},
 {"id":"sm","type":"bus_selector","select":["a","n"]},
 {"id":"dn","type":"outport"},{"id":"sa","type":"outport"},{"id":"sn","type":"outport"},
 {"id":"ma","type":"outport"},{"id":"mn","type":"outport"}],
 "connections":[["s","bc:1"],["r","bc:2"],["bc","d"],["bc","sw:1"],["p","sw:2"],["d","sw:3"],
   ["s","c"],["s","pos:1"],["s","neg:1"],["c:1","pos:2"],["c:2","neg:2"],["pos","m:1"],["neg","m:2"],
   ["d","sd"],["sw","ss"],["m","sm"],["sd","dn"],["ss:1","sa"],["ss:2","sn"],["sm:1","ma"],["sm:2","mn"]]}"#;

pub fn with_solver(m: &str, solver: &str) -> String {
    m.replace("SOLVER", solver)
}

/// A nonvirtual Pair bus through struct blocks inside conditional subsystems: an enabled one
/// that holds its outputs (a unit delay and a switch), one that resets its states and outputs
/// (a unit delay and a hold), and a triggered one (a unit delay).
pub const BUS_IN_CONDITIONAL: &str = r#"{"name":"buscond","dt":0.01,"t_end":3,"solver":"SOLVER",
 "bus_types":{"Pair":[{"name":"a"},{"name":"n","type":"int8"}]},
 "blocks":[
 {"id":"s","type":"sine","frequency":0.5,"amplitude":3},
 {"id":"r","type":"ramp","slope":60},
 {"id":"bc","type":"bus_creator","inputs":2,"bus_type":"Pair","nonvirtual":true},
 {"id":"p","type":"pulse","period":0.8,"duty":0.5},
 {"id":"q","type":"pulse","period":0.3,"duty":0.5},
 {"id":"sq","type":"sine","frequency":1.7,"amplitude":1},
 {"id":"held","type":"subsystem","control":"enabled","blocks":[
   {"id":"x","type":"inport","bus_type":"Pair"},{"id":"c","type":"inport"},
   {"id":"d","type":"unit_delay","ts":0.05,"x0":[1.5,3]},{"id":"sw","type":"switch","threshold":0},
   {"id":"y","type":"outport"},{"id":"z","type":"outport"}],
  "connections":[["x","d"],["x","sw:1"],["c","sw:2"],["d","sw:3"],["d","y"],["sw","z"]]},
 {"id":"fresh","type":"subsystem","control":"enabled","reset_states":true,"reset_outputs":true,"initial_outputs":[-2],"blocks":[
   {"id":"x","type":"inport","bus_type":"Pair"},
   {"id":"d","type":"unit_delay","ts":0.05,"x0":[0.5,-4]},{"id":"h","type":"zoh","ts":0.1},
   {"id":"y","type":"outport"},{"id":"z","type":"outport"}],
  "connections":[["x","d"],["x","h"],["d","y"],["h","z"]]},
 {"id":"trig","type":"subsystem","control":"triggered","blocks":[
   {"id":"x","type":"inport","bus_type":"Pair"},{"id":"d","type":"unit_delay"},{"id":"y","type":"outport"}],
  "connections":[["x","d"],["d","y"]]},
 {"id":"s1","type":"bus_selector","select":["a","n"]},
 {"id":"s2","type":"bus_selector","select":["a","n"]},
 {"id":"s3","type":"bus_selector","select":["a","n"]},
 {"id":"s4","type":"bus_selector","select":["a","n"]},
 {"id":"s5","type":"bus_selector","select":["a","n"]},
 {"id":"o1a","type":"outport"},{"id":"o1n","type":"outport"},{"id":"o2a","type":"outport"},{"id":"o2n","type":"outport"},
 {"id":"o3a","type":"outport"},{"id":"o3n","type":"outport"},{"id":"o4a","type":"outport"},{"id":"o4n","type":"outport"},
 {"id":"o5a","type":"outport"},{"id":"o5n","type":"outport"}],
 "connections":[["s","bc:1"],["r","bc:2"],
   ["bc","held:1"],["sq","held:2"],["p","held:3"],["bc","fresh:1"],["p","fresh:2"],["bc","trig:1"],["q","trig:2"],
   ["held:1","s1"],["held:2","s2"],["fresh:1","s3"],["fresh:2","s4"],["trig","s5"],
   ["s1:1","o1a"],["s1:2","o1n"],["s2:1","o2a"],["s2:2","o2n"],["s3:1","o3a"],["s3:2","o3n"],["s4:1","o4a"],["s4:2","o4n"],["s5:1","o5a"],["s5:2","o5n"]]}"#;
