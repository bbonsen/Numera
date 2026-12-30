//! State-chart models shared by the chart tests and the SIL tests.
#![allow(dead_code)]

pub const HIERARCHY: &str = r#"{"name":"hier","dt":0.01,"t_end":4,"blocks":[
 {"id":"c","type":"chart","outputs":["seq"],"ts":0.1,"state_output":true,
  "states":[
   {"name":"Off"},
   {"name":"On","history":"shallow","entry":"seq = seq*10 + 1;","exit":"seq = seq*10 + 6;"},
   {"name":"Low","parent":"On","entry":"seq = seq*10 + 2;","exit":"seq = seq*10 + 5;"},
   {"name":"High","parent":"On","entry":"seq = seq*10 + 3;","exit":"seq = seq*10 + 4;"}],
  "transitions":[
   {"from":"Off","to":"On","after":0.5},
   {"from":"On","to":"Off","after":1.0},
   {"from":"Low","to":"High","after":0.3}]},
 {"id":"d","type":"chart","outputs":["unused"],"ts":0.1,"state_output":true,
  "states":[
   {"name":"Off"},
   {"name":"On","history":"HISTORY"},
   {"name":"Mid","parent":"On"},
   {"name":"X","parent":"Mid"},
   {"name":"Y","parent":"Mid"}],
  "transitions":[
   {"from":"Off","to":"On","after":0.3},
   {"from":"X","to":"Y","after":0.2},
   {"from":"On","to":"Off","after":0.6}]},
 {"id":"seq","type":"outport"},{"id":"n","type":"outport"},{"id":"nd","type":"outport"}],
 "connections":[["c:1","seq"],["c:2","n"],["d:2","nd"]]}"#;

pub const PARALLEL: &str = r#"{"name":"par","dt":0.01,"t_end":2,"blocks":[
 {"id":"p","type":"chart","outputs":["hits","b"],"ts":0.1,"parallel":true,
  "events":[{"name":"go","scope":"local"},{"name":"back","scope":"local"}],
  "states":[
   {"name":"A"},{"name":"A1","parent":"A"},{"name":"A2","parent":"A"},
   {"name":"B"},{"name":"B1","parent":"B","entry":"b = 1;"},{"name":"B2","parent":"B","entry":"b = 2;"}],
  "transitions":[
   {"from":"A1","to":"A2","after":0.2,"action":"send(go);"},
   {"from":"A2","to":"A1","after":0.2,"action":"send(back)"},
   {"from":"B1","to":"B2","event":"go","action":"hits = hits + 1;"},
   {"from":"B2","to":"B1","event":"back"}]},
 {"id":"hits","type":"outport"},{"id":"b","type":"outport"}],
 "connections":[["p:1","hits"],["p:2","b"]]}"#;

/// Transitions between parallel states: `A1 → B2` inside the parallel state P (which is
/// exited and entered again; `log` records the order, the first exit resets it), and
/// `X1 → Y2` between parallel top-level states (chart `q`).
pub const CROSS: &str = r#"{"name":"cross","dt":0.01,"t_end":1,"blocks":[
 {"id":"c","type":"chart","outputs":["log","nc"],"ts":0.1,
  "states":[
   {"name":"P","parallel":true,"entry":"log = log*16 + 8;","exit":"log = log*16 + 6;"},
   {"name":"A","parent":"P","entry":"log = log*16 + 9;","exit":"log = log*16 + 2;"},
   {"name":"A1","parent":"A","entry":"log = log*16 + 10;","exit":"log = log*16 + 1;"},
   {"name":"A2","parent":"A"},
   {"name":"B","parent":"P","entry":"log = log*16 + 11;","exit":"log = log*16 + 4;"},
   {"name":"B1","parent":"B","exit":"log = log*16 + 3;"},
   {"name":"B2","parent":"B","entry":"log = log*16 + 12;"},
   {"name":"C","parent":"P","entry":"log = log*16 + 13;","exit":"log = 5;","during":"nc = nc + 1;"}],
  "transitions":[{"from":"A1","to":"B2","after":0.2,"action":"log = log*16 + 7;"}]},
 {"id":"q","type":"chart","outputs":["x","w"],"ts":0.1,"parallel":true,
  "states":[
   {"name":"X"},{"name":"X1","parent":"X","entry":"x = x + 1;"},{"name":"X2","parent":"X"},
   {"name":"Y"},{"name":"Y1","parent":"Y"},{"name":"Y2","parent":"Y","entry":"w = w + 1;"}],
  "transitions":[{"from":"X1","to":"Y2","after":0.3}]},
 {"id":"log","type":"outport"},{"id":"nc","type":"outport"},{"id":"x","type":"outport"},{"id":"w","type":"outport"}],
 "connections":[["c:1","log"],["c:2","nc"],["q:1","x"],["q:2","w"]]}"#;

pub const BETWEEN: &str = r#"{"name":"send","dt":0.01,"t_end":1.5,"blocks":[
 {"id":"s","type":"chart","outputs":["sent"],"ts":0.1,"events":[{"name":"tick","scope":"output"}],
  "states":[{"name":"S"}],
  "transitions":[{"from":"S","to":"S","every":0.3,"action":"send(tick); send(tick);\nsent = sent + 2;"}]},
 {"id":"r","type":"chart","outputs":["k","m"],"ts":1.0,"events":[{"name":"tick","trigger":"count"}],
  "states":[{"name":"R0","entry":"m = 0;"},{"name":"R1","entry":"m = 1;"}],
  "transitions":[{"from":"R0","to":"R1","event":"tick","action":"k = k + 1;"},
                 {"from":"R1","to":"R0","event":"tick","action":"k = k + 1;"}]},
 {"id":"k","type":"outport"},{"id":"m","type":"outport"},{"id":"sent","type":"outport"},{"id":"ticks","type":"outport"}],
 "connections":[["s:2","r"],["r:1","k"],["r:2","m"],["s:1","sent"],["s:2","ticks"]]}"#;

pub const EXACT: &str = r#"{"name":"exact","dt":0.01,"t_end":0.8,"solver":"SOLVER","blocks":[
 {"id":"u","type":"ramp","slope":1},
 {"id":"w","type":"sine","frequency":1,"phase":0.3},
 {"id":"e","type":"chart","inputs":["u"],"outputs":["t_on","t_ev","t_tm","runs"],"ts":0.1,"parallel":true,"exact":EXACT,
  "events":[{"name":"down","trigger":"falling"}],
  "states":[
   {"name":"G","during":"runs = runs + 1;"},{"name":"G0","parent":"G"},{"name":"G1","parent":"G","entry":"t_on = t;"},
   {"name":"E"},{"name":"E0","parent":"E"},{"name":"E1","parent":"E","entry":"t_ev = t;"},
   {"name":"T"},{"name":"T0","parent":"T"},{"name":"T1","parent":"T","entry":"t_tm = t;"}],
  "transitions":[
   {"from":"G0","to":"G1","guard":"u > 0.237"},
   {"from":"E0","to":"E1","event":"down"},
   {"from":"T0","to":"T1","after":0.137}]},
 {"id":"t_on","type":"outport"},{"id":"t_ev","type":"outport"},{"id":"t_tm","type":"outport"},{"id":"runs","type":"outport"}],
 "connections":[["u","e:1"],["w","e:2"],["e:1","t_on"],["e:2","t_ev"],["e:3","t_tm"],["e:4","runs"]]}"#;

/// Condition junctions: leaving Idle, a path through junctions picks Pos, Neg or Small from
/// the input (if / elseif / else, with backtracking from j2 to the last segment of j1).
pub const JUNCTIONS: &str = r#"{"name":"junc","dt":0.01,"t_end":3,"solver":"SOLVER","blocks":[
 {"id":"u","type":"sine","frequency":0.7,"phase":0.4},
 {"id":"c","type":"chart","inputs":["u"],"outputs":["k","n"],"ts":0.1,"state_output":true,"exact":EXACT,
  "states":[{"name":"Idle"},{"name":"Pos"},{"name":"Neg"},{"name":"Small"}],
  "junctions":[{"name":"j1"},{"name":"j2"}],
  "transitions":[
   {"from":"Idle","to":"j1","after":0.2,"action":"n = n + 1;"},
   {"from":"j1","to":"Pos","guard":"u > 0.5","action":"k = 1;"},
   {"from":"j1","to":"j2","guard":"u < 0","action":"k = k + 100;"},
   {"from":"j2","to":"Neg","guard":"u < -0.5","action":"k = k - 100; k = -1;"},
   {"from":"j1","to":"Small","action":"k = 0;"},
   {"from":"Pos","to":"Idle","after":0.3},
   {"from":"Neg","to":"Idle","after":0.3},
   {"from":"Small","to":"Idle","after":0.3}]},
 {"id":"k","type":"outport"},{"id":"n","type":"outport"},{"id":"s","type":"outport"},{"id":"uo","type":"outport"}],
 "connections":[["u","c"],["u","uo"],["c:1","k"],["c:2","n"],["c:3","s"]]}"#;

/// Graphical functions: a saturation (branches), a factorial (a loop), two outputs, one
/// function calling another, and a guard calling one.
pub const FUNCTIONS: &str = r#"{"name":"gfun","dt":0.01,"t_end":2,"solver":"SOLVER","blocks":[
 {"id":"u","type":"sine","frequency":0.5},
 {"id":"c","type":"chart","inputs":["u"],"outputs":["y1","y2","q","r","y3"],"variables":{"m":0},"params":{"gain":3},"ts":0.1,"state_output":true,
  "functions":[
   {"name":"sat","inputs":["x","lo","hi"],"outputs":["y"],
    "junctions":[{"name":"a"},{"name":"b"}],
    "transitions":[{"from":"a","to":"b","guard":"x > hi","action":"y = hi;"},
                   {"from":"a","to":"b","guard":"x < lo","action":"y = lo;"},
                   {"from":"a","to":"b","action":"y = x;"}]},
   {"name":"fact","inputs":["n"],"outputs":["f"],
    "junctions":[{"name":"s"},{"name":"loop"}],
    "transitions":[{"from":"s","to":"loop","action":"f = 1; k = 1;"},
                   {"from":"loop","to":"loop","guard":"k <= n","action":"f = f * k; k = k + 1;"}]},
   {"name":"divmod","inputs":["a","b"],"outputs":["q","r"],"start":"init",
    "junctions":[{"name":"done"},{"name":"go"},{"name":"init"}],
    "transitions":[{"from":"init","to":"go","action":"rest = a;"},
                   {"from":"go","to":"go","guard":"rest >= b","action":"rest = rest - b; q = q + 1;"},
                   {"from":"go","to":"done","action":"r = rest;"}]},
   {"name":"twice","inputs":["x"],"outputs":["y"],
    "junctions":[{"name":"a"},{"name":"b"}],
    "transitions":[{"from":"a","to":"b","action":"y = 2 * sat(x * gain, -0.5, 0.5);"}]}],
  "states":[{"name":"A","during":"m = m + 1;\ny1 = sat(u * gain, -1, 1);\ny2 = fact(mod(m, 6));\n[q, r] = divmod(m + 7, 3);\ny3 = twice(u);"},
            {"name":"B","during":"m = m + 1; y1 = -sat(u * gain, -1, 1);"}],
  "transitions":[{"from":"A","to":"B","guard":"sat(u * gain, -1, 1) >= 1 && m > 3"},
                 {"from":"B","to":"A","guard":"u < 0"}]},
 {"id":"y1","type":"outport"},{"id":"y2","type":"outport"},{"id":"q","type":"outport"},{"id":"r","type":"outport"},{"id":"y3","type":"outport"},{"id":"s","type":"outport"}],
 "connections":[["u","c"],["c:1","y1"],["c:2","y2"],["c:3","q"],["c:4","r"],["c:5","y3"],["c:6","s"]]}"#;

/// Graphical functions that read the chart's data: `lead` reads a vector variable and a
/// scalar one, `scaled` reads a vector input and calls `lead` (so it reads those too); `lead`
/// is called without parentheses. Built on [`VECTORS`], with an output `z`.
pub fn reads(solver: &str) -> String {
    VECTORS
        .replace("SOLVER", solver)
        .replace(r#""outputs":["y","s","hi"]"#, r#""outputs":["y","s","hi","z"],
  "functions":[{"name":"lead","outputs":["v"],"junctions":[{"name":"a"},{"name":"b"}],"transitions":[{"from":"a","to":"b","action":"v = buf(1) + seen;"}]},
   {"name":"scaled","inputs":["x"],"outputs":["v"],"junctions":[{"name":"a"},{"name":"b"}],"transitions":[{"from":"a","to":"b","guard":"u(2) >= 0","action":"v = x * lead + u(2);"}]}]"#)
        .replace("seen = seen + 1;", "seen = seen + 1;\\nz = scaled(2);")
        .replace(r#"{"id":"st","type":"outport"}"#, r#"{"id":"st","type":"outport"},{"id":"z","type":"outport"}"#)
        .replace(r#"["c:4","st"]"#, r#"["c:5","st"],["c:4","z"]"#)
}

/// Graphical functions with vector inputs and outputs that read the time: `mix` returns a
/// vector and a scalar; in Hold it is called in place inside a vector expression
/// (`q = 0.5 * mix(q, -1) + 1`).
pub fn fnvec(solver: &str) -> String {
    VECTORS
        .replace("SOLVER", solver)
        .replace(r#""outputs":["y","s","hi"],"sizes":{"u":3,"y":3}"#, r#""outputs":["y","s","hi","q","r"],"sizes":{"u":3,"y":3,"q":3},
  "functions":[{"name":"mix","inputs":["x","k"],"outputs":["v","m"],"sizes":{"x":3,"v":3},"junctions":[{"name":"a"},{"name":"b"}],
    "transitions":[{"from":"a","to":"b","action":"v = x * k + t;\nm = sum(x) + t;"}]}]"#)
        .replace("seen = seen + 1;", "seen = seen + 1;\\n[q, r] = mix(u, 2);")
        .replace(r#""during":"y(end) = y(end) + min(buf);""#, r#""during":"y(end) = y(end) + min(buf);\nq = 0.5 * mix(q, -1) + 1;""#)
        .replace(r#"{"id":"st","type":"outport"}"#, r#"{"id":"st","type":"outport"},{"id":"q","type":"outport"},{"id":"r","type":"outport"}"#)
        .replace(r#"["c:4","st"]"#, r#"["c:6","st"],["c:4","q"],["c:5","r"]"#)
}

/// Vector data: a 3-element input and output, a 4-element moving window, a vector
/// parameter, element and whole-vector assignments, reductions.
pub const VECTORS: &str = r#"{"name":"vecs","dt":0.01,"t_end":2,"solver":"SOLVER","blocks":[
 {"id":"a","type":"sine","frequency":0.5},{"id":"b","type":"ramp","slope":0.5},{"id":"c0","type":"constant","value":-0.25},
 {"id":"mx","type":"mux","inputs":3},
 {"id":"c","type":"chart","inputs":["u"],"outputs":["y","s","hi"],"sizes":{"u":3,"y":3},
  "variables":{"buf":[0,0,0,0],"seen":0},"params":{"w":[1,2,3]},"ts":0.1,"state_output":true,
  "states":[{"name":"Fill","entry":"y(:) = -1;",
             "during":"for k = numel(buf):-1:2\n  buf(k) = buf(k - 1);\nend\nbuf(1) = u(1);\ny = u .* w + buf(end);\ns = sum(buf);\nhi = max(u);\nseen = seen + 1;"},
            {"name":"Hold","entry":"y = [s, -s, seen];","during":"y(end) = y(end) + min(buf);"}],
  "transitions":[{"from":"Fill","to":"Hold","guard":"sum(u) > 0.8 && numel(buf) == 4"},
                 {"from":"Hold","to":"Fill","after":0.3}]},
 {"id":"y","type":"outport"},{"id":"s","type":"outport"},{"id":"hi","type":"outport"},{"id":"st","type":"outport"}],
 "connections":[["a","mx:1"],["b","mx:2"],["c0","mx:3"],["mx","c"],["c:1","y"],["c:2","s"],["c:3","hi"],["c:4","st"]]}"#;

/// A state transition table with events: `stop` (an input event, from a pulse rising at 1,
/// 2, 3) halts it for 0.3 s, and each halt sends the output event `done`.
pub const STATE_TABLE_EVENTS: &str = r#"{"name":"stevents","dt":0.01,"t_end":3.5,"solver":"SOLVER","blocks":[
 {"id":"u","type":"ramp","slope":1},
 {"id":"b","type":"pulse","period":1,"duty":0.5},
 {"id":"tab","type":"state_table","inputs":["u"],"outputs":["y"],"ts":0.1,
  "events":[{"name":"stop"},{"name":"done","scope":"output"}],
  "states":[{"name":"Run","entry":"y = 1;"},{"name":"Halt","entry":"y = 0; send(done);"}],
  "transitions":[{"from":"Run","event":"stop","to":"Halt"},{"from":"Halt","after":0.3,"to":"Run"}]},
 {"id":"y","type":"outport"},{"id":"done","type":"outport"}],
 "connections":[["u","tab:1"],["b","tab:2"],["tab:1","y"],["tab:2","done"]]}"#;

/// `before`: from Wait (entered at 0) to Fast if u passes 0.5 within 1 s, else to Slow; the
/// ramp's slope is SLOPE.
pub const BEFORE: &str = r#"{"name":"before","dt":0.01,"t_end":3,"solver":"SOLVER","blocks":[
 {"id":"u","type":"ramp","slope":SLOPE},
 {"id":"c","type":"chart","inputs":["u"],"outputs":["y"],"ts":0.1,
  "states":[{"name":"Wait","entry":"y = 0;"},{"name":"Fast","entry":"y = 1;"},{"name":"Slow","entry":"y = 2;"}],
  "transitions":[{"from":"Wait","to":"Fast","guard":"u > 0.5","before":1},{"from":"Wait","to":"Slow","guard":"u > 0.5"}]},
 {"id":"y","type":"outport"}],
 "connections":[["u","c"],["c","y"]]}"#;

/// `count`: `press` rises at 1, 2, 3, …; from Idle the third press leads, through a
/// junction, to On (while u < 5) or Late; a press in On goes back to Idle, which starts
/// counting again. The two paths share one counter.
pub const COUNT: &str = r#"{"name":"count","dt":0.01,"t_end":8,"solver":"SOLVER","blocks":[
 {"id":"u","type":"ramp","slope":1},
 {"id":"b","type":"pulse","period":1,"duty":0.5},
 {"id":"c","type":"chart","inputs":["u"],"outputs":["y"],"ts":0.1,"events":[{"name":"press"}],
  "junctions":[{"name":"j1"}],
  "states":[{"name":"Idle","entry":"y = 0;"},{"name":"On","entry":"y = 1;"},{"name":"Late","entry":"y = 2;"}],
  "transitions":[{"from":"Idle","to":"j1","event":"press","count":3},{"from":"j1","to":"On","guard":"u < 5"},
   {"from":"j1","to":"Late"},{"from":"On","to":"Idle","event":"press"}]},
 {"id":"y","type":"outport"}],
 "connections":[["u","c:1"],["b","c:2"],["c","y"]]}"#;

/// Default transitions into junctions: the chart starts in Wait (the guard to Run fails;
/// the else path adds 1 to k); Run is entered at 0.5 and 2.0 and picks Slow (u ≤ 1, adding
/// 10 to k) or Fast through its default junction j1.
pub const DEFAULT_JUNCTIONS: &str = r#"{"name":"defj","dt":0.01,"t_end":3,"solver":"SOLVER","blocks":[
 {"id":"u","type":"ramp","slope":1},
 {"id":"c","type":"chart","inputs":["u"],"outputs":["y","k"],"ts":0.1,"initial":"j0",
  "junctions":[{"name":"j0"},{"name":"j1"}],
  "states":[{"name":"Wait","entry":"y = 0;"},{"name":"Run","initial":"j1"},
   {"name":"Slow","parent":"Run","entry":"y = 1;"},{"name":"Fast","parent":"Run","entry":"y = 2;"}],
  "transitions":[{"from":"j0","to":"Run","guard":"u > 100"},{"from":"j0","to":"Wait","action":"k = k + 1;"},
   {"from":"j1","to":"Fast","guard":"u > 1"},{"from":"j1","to":"Slow","action":"k = k + 10;"},
   {"from":"Wait","to":"Run","after":0.5},{"from":"Run","to":"Wait","after":1}]},
 {"id":"y","type":"outport"},{"id":"k","type":"outport"}],
 "connections":[["u","c"],["c:1","y"],["c:2","k"]]}"#;

/// `count` with a reset: from A to B on the third rising edge of the pulse (period 0.25 s) after entering
/// A, back on the second in B; B's self-transition (a count of 1, once: while k < 1) adds one
/// to `k` and, entering B again, starts B's counts again.
pub const COUNT_RESET: &str = r#"{"name":"count","dt":0.01,"t_end":3,"solver":"SOLVER","blocks":[
 {"id":"p","type":"pulse","period":0.25,"duty":0.5},
 {"id":"c","type":"chart","outputs":["y","k"],"ts":0.05,
  "events":[{"name":"up","trigger":"rising"}],
  "states":[{"name":"A","entry":"y = 0;"},{"name":"B","entry":"y = 1;"}],
  "transitions":[{"from":"A","to":"B","event":"up","count":3},
   {"from":"B","to":"A","event":"up","count":2,"guard":"k >= 0"},
   {"from":"B","to":"B","event":"up","count":1,"guard":"k < 1","action":"k = k + 1;"}]},
 {"id":"y","type":"outport"},{"id":"k","type":"outport"}],
 "connections":[["p","c"],["c:1","y"],["c:2","k"]]}"#;

/// `duration`: `w` is high on [0, 2), [4, 6), …; Wait goes to Hot once `w` has been high for
/// 1.5 s (the first time counted from the chart's start, since w holds when Wait is entered),
/// Hot back to Wait once `w` has been low for 1 s. Two durations, one per state.
/// `duration` in an exact chart and in a state's `during` action: u = t crosses 0.237, so Hot
/// is entered 0.15 later; in Hot, `d` is how long u has been above 0.55.
pub const DURATION_EXACT: &str = r#"{"name":"durexact","dt":0.01,"t_end":0.85,"solver":"SOLVER","blocks":[
 {"id":"u","type":"ramp","slope":1},
 {"id":"c","type":"chart","inputs":["u"],"outputs":["t_hot","d"],"ts":0.1,"exact":EXACT,
  "states":[{"name":"Wait"},{"name":"Hot","entry":"t_hot = t; % duration(u) is not read in a comment","during":"d = duration(u > 0.55);"}],
  "transitions":[{"from":"Wait","to":"Hot","guard":"duration(u > 0.237) > 0.15"}]},
 {"id":"t_hot","type":"outport"},{"id":"d","type":"outport"}],
 "connections":[["u","c"],["c:1","t_hot"],["c:2","d"]]}"#;

/// A flow chart inside a state: if / elseif / else on u, a `duration` in a guard, a loop that
/// counts k to 3; it runs after Run's `during` and before its substate's (m adds up y).
pub const FLOW: &str = r#"{"name":"flow","dt":0.01,"t_end":1.2,"solver":"SOLVER","blocks":[
 {"id":"u","type":"ramp","slope":1},
 {"id":"c","type":"chart","inputs":["u"],"outputs":["y","k","n","m"],"ts":0.1,
  "states":[{"name":"Run","during":"n = n + 1;","flow":{"start":"j1","junctions":[{"name":"j0"},{"name":"j1"},{"name":"j2"},{"name":"j3"}],
   "transitions":[
    {"from":"j1","to":"j2","guard":"duration(u > 0.8) > 0.1","action":"y = 4;"},
    {"from":"j1","to":"j2","guard":"u < 0.3","action":"y = 1;"},
    {"from":"j1","to":"j2","guard":"u < 0.6","action":"y = 2;"},
    {"from":"j1","to":"j2","action":"y = 3;"},
    {"from":"j2","to":"j3","action":"k = 0;"},
    {"from":"j3","to":"j3","guard":"k < 3","action":"k = k + 1;"}]}},
   {"name":"Count","parent":"Run","during":"m = m + y;"}],
  "transitions":[]},
 {"id":"y","type":"outport"},{"id":"k","type":"outport"},{"id":"n","type":"outport"},{"id":"m","type":"outport"}],
 "connections":[["u","c"],["c:1","y"],["c:2","k"],["c:3","n"],["c:4","m"]]}"#;

/// A `duration` on a segment leaving a junction that both substates of Run reach: it measures
/// in Run (A and B switch every 0.5 s; Done once w, high from 1, has held 0.7 s).
pub const JUNCTION_DURATION: &str = r#"{"name":"jdur","dt":0.01,"t_end":3,"solver":"SOLVER","blocks":[
     {"id":"w","type":"step","time":1,"before":0,"after":1},
     {"id":"c","type":"chart","inputs":["w"],"outputs":["y","t_done"],"ts":0.05,"exact":EXACT,
      "junctions":[{"name":"j1"}],
      "states":[{"name":"Run"},{"name":"A","parent":"Run","entry":"y = 1;"},{"name":"B","parent":"Run","entry":"y = 2;"},{"name":"Done","entry":"y = 0; t_done = t;"}],
      "transitions":[{"from":"A","to":"j1","guard":"w > 0.5"},{"from":"B","to":"j1","guard":"w > 0.5"},
       {"from":"j1","to":"Done","guard":"duration(w > 0.5) > 0.7"},
       {"from":"A","to":"B","after":0.5},{"from":"B","to":"A","after":0.5}]},
     {"id":"y","type":"outport"},{"id":"t_done","type":"outport"}],
     "connections":[["w","c"],["c:1","y"],["c:2","t_done"]]}"#;

/// Flows on entry and exit: A's flow runs after its entry action (y by u, counting the entries
/// in n), B's after its exit action (counting the exits in z). `plain` gives the same chart with
/// that logic in the actions themselves.
pub fn flow_when(solver: &str, plain: bool) -> String {
    let (a, b) = if plain {
        (r#"{"name":"A","entry":"n = n + 1;\nif u > 0.5\n  y = 10;\nelse\n  y = 1;\nend"}"#, r#"{"name":"B","exit":"w = z;\nz = z + 1;"}"#)
    } else {
        (
            r#"{"name":"A","entry":"n = n + 1;","flow":{"when":"entry","junctions":[{"name":"j0"},{"name":"j1"}],"transitions":[{"from":"j0","to":"j1","guard":"u > 0.5","action":"y = 10;"},{"from":"j0","to":"j1","action":"y = 1;"}]}}"#,
            r#"{"name":"B","exit":"w = z;","flow":{"when":"exit","junctions":[{"name":"j0"},{"name":"j1"}],"transitions":[{"from":"j0","to":"j1","action":"z = z + 1;"}]}}"#,
        )
    };
    format!(
        r#"{{"name":"flowwhen","dt":0.01,"t_end":1.5,"solver":"{solver}","blocks":[
 {{"id":"u","type":"ramp","slope":1}},
 {{"id":"c","type":"chart","inputs":["u"],"outputs":["y","n","z","w"],"ts":0.1,
  "states":[{a},{b}],
  "transitions":[{{"from":"A","to":"B","after":0.3}},{{"from":"B","to":"A","after":0.2}}]}},
 {{"id":"y","type":"outport"}},{{"id":"n","type":"outport"}},{{"id":"z","type":"outport"}},{{"id":"w","type":"outport"}}],
 "connections":[["u","c"],["c:1","y"],["c:2","n"],["c:3","z"],["c:4","w"]]}}"#
    )
}

pub const DURATION: &str = r#"{"name":"duration","dt":0.01,"t_end":8,"solver":"SOLVER","blocks":[
 {"id":"w","type":"pulse","period":4,"duty":0.5},
 {"id":"c","type":"chart","inputs":["w"],"outputs":["y"],"ts":0.1,
  "states":[{"name":"Wait","entry":"y = 0;"},{"name":"Hot","entry":"y = 1;"}],
  "transitions":[{"from":"Wait","to":"Hot","guard":"duration(w > 0.5) > 1.45"},
   {"from":"Hot","to":"Wait","guard":"duration(w < 0.5) > 0.95"}]},
 {"id":"y","type":"outport"}],
 "connections":[["w","c"],["c","y"]]}"#;
