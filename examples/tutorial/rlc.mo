// The series RLC circuit of examples/tutorial/rlc.nsim, from Modelica Standard Library
// components. Read it as a block model with
//   importmodelica("rlc.mo", "rlc_mo.nsim")
// or  numera modelica rlc.mo
model RLC "A series RLC circuit driven by a 10 V step"
  parameter Real R = 10 "Resistance";
  parameter Real L = 0.1 "Inductance";
  parameter Real C = 1e-4 "Capacitance";
  Modelica.Blocks.Sources.Step step(height = 10, startTime = 0.01);
  Modelica.Electrical.Analog.Sources.SignalVoltage V;
  Modelica.Electrical.Analog.Basic.Resistor R1(R = R);
  Modelica.Electrical.Analog.Basic.Inductor L1(L = L);
  Modelica.Electrical.Analog.Basic.Capacitor C1(C = C);
  Modelica.Electrical.Analog.Basic.Ground G;
  Modelica.Electrical.Analog.Sensors.VoltageSensor v_C;
equation
  connect(step.y, V.v);
  connect(V.p, R1.p);
  connect(R1.n, L1.p);
  connect(L1.n, C1.p);
  connect(C1.n, G.p);
  connect(V.n, G.p);
  connect(v_C.p, C1.p);
  connect(v_C.n, G.p);
  annotation(experiment(StopTime = 0.15, Interval = 1e-4));
end RLC;
