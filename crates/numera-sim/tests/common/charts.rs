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
