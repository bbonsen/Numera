// Numera's built-in physical components, written in its Modelica-like component language.
// Each model that is not partial is a block type of its own (its name is the type).
// Sign conventions follow Modelica: a flow (current, force, torque) is positive into the
// component; mechanical flanges carry positions (s, phi), not speeds.

// ---------------------------------------------------------------- connectors

connector Pin "Electrical pin"
  Real v(unit = "V") "Potential";
  flow Real i(unit = "A") "Current into the component";
end Pin;

connector Flange "Translational flange"
  Real s(unit = "m") "Position";
  flow Real f(unit = "N") "Force on the component";
end Flange;

connector RotFlange "Rotational flange"
  Real phi(unit = "rad") "Angle";
  flow Real tau(unit = "N.m") "Torque on the component";
end RotFlange;

connector FluidPort "Hydraulic port"
  Real p(unit = "Pa") "Pressure (above the reference)";
  flow Real q(unit = "m3/s") "Volume flow into the component";
end FluidPort;

connector HeatPort "Thermal port"
  Real T(unit = "K") "Temperature";
  flow Real Q(unit = "W") "Heat flow into the component";
end HeatPort;

// ---------------------------------------------------------------- electrical

partial model OnePort "Two pins with the voltage across and the current through"
  Pin p, n;
  Real v(unit = "V") "Voltage p - n";
  Real i(unit = "A") "Current from p to n";
equation
  v = p.v - n.v;
  0 = p.i + n.i;
  i = p.i;
end OnePort;

model Ground "Electrical ground (0 V)"
  Pin p;
equation
  p.v = 0;
  annotation(icon = "ground", domain = "electrical");
end Ground;

model Resistor "Ideal linear resistor"
  extends OnePort;
  parameter Real R(unit = "Ohm") = 1 "Resistance";
equation
  v = R * i;
  annotation(icon = "resistor", label = R, domain = "electrical");
end Resistor;
model Conductor "Linear conductor: i = G v"
  extends OnePort;
  parameter Real G(unit = "S") = 1 "Conductance";
equation
  i = G * v;
  annotation(icon = "resistor", label = G, domain = "electrical");
end Conductor;

model Capacitor "Ideal capacitor"
  extends OnePort(v(start = v0));
  parameter Real C(unit = "F") = 1e-6 "Capacitance";
  parameter Real v0(unit = "V") = 0 "Initial voltage";
equation
  C * der(v) = i;
  annotation(icon = "capacitor", label = C, domain = "electrical");
end Capacitor;

model Inductor "Ideal inductor"
  extends OnePort(i(start = i0));
  parameter Real L(unit = "H") = 1e-3 "Inductance";
  parameter Real i0(unit = "A") = 0 "Initial current";
equation
  L * der(i) = v;
  annotation(icon = "inductor", label = L, domain = "electrical");
end Inductor;

model ConstantVoltage "Constant voltage source"
  extends OnePort;
  parameter Real V(unit = "V") = 1 "Voltage";
equation
  v = V;
  annotation(icon = "voltage_source", label = V, domain = "electrical");
end ConstantVoltage;

model SignalVoltage "Voltage source driven by a signal"
  Pin p, n;
  input Real v(unit = "V") "Voltage p - n";
  Real i(unit = "A") "Current from p to n";
equation
  v = p.v - n.v;
  0 = p.i + n.i;
  i = p.i;
  annotation(icon = "signal_voltage", domain = "electrical");
end SignalVoltage;

model ConstantCurrent "Constant current source"
  extends OnePort;
  parameter Real I(unit = "A") = 1 "Current";
equation
  i = I;
  annotation(icon = "current_source", label = I, domain = "electrical");
end ConstantCurrent;

model SignalCurrent "Current source driven by a signal"
  Pin p, n;
  input Real i(unit = "A") "Current from p to n";
  Real v(unit = "V") "Voltage p - n";
equation
  v = p.v - n.v;
  0 = p.i + n.i;
  i = p.i;
  annotation(icon = "signal_current", domain = "electrical");
end SignalCurrent;

model SineVoltage "Sine voltage source: offset + V sin(2 pi f (time - startTime) + phase) from startTime, offset before"
  extends OnePort;
  parameter Real V(unit = "V") = 1 "Amplitude";
  parameter Real f(unit = "Hz") = 1 "Frequency";
  parameter Real phase(unit = "rad") = 0 "Phase";
  parameter Real offset(unit = "V") = 0 "Offset";
  parameter Real startTime(unit = "s") = 0 "Start time";
equation
  v = offset + (if time < startTime then 0 else V * sin(2 * 3.141592653589793 * f * (time - startTime) + phase));
  annotation(icon = "sine_voltage", label = f, domain = "electrical");
end SineVoltage;

model StepVoltage "Step voltage source: offset before startTime, offset + V from startTime on"
  extends OnePort;
  parameter Real V(unit = "V") = 1 "Height of the step";
  parameter Real offset(unit = "V") = 0 "Offset";
  parameter Real startTime(unit = "s") = 0 "Time of the step";
equation
  v = offset + (if time < startTime then 0 else V);
  annotation(icon = "step_voltage", label = V, domain = "electrical");
end StepVoltage;

model SineCurrent "Sine current source: offset + I sin(2 pi f (time - startTime) + phase) from startTime, offset before"
  extends OnePort;
  parameter Real I(unit = "A") = 1 "Amplitude";
  parameter Real f(unit = "Hz") = 1 "Frequency";
  parameter Real phase(unit = "rad") = 0 "Phase";
  parameter Real offset(unit = "A") = 0 "Offset";
  parameter Real startTime(unit = "s") = 0 "Start time";
equation
  i = offset + (if time < startTime then 0 else I * sin(2 * 3.141592653589793 * f * (time - startTime) + phase));
  annotation(icon = "sine_current", label = f, domain = "electrical");
end SineCurrent;

model StepCurrent "Step current source: offset before startTime, offset + I from startTime on"
  extends OnePort;
  parameter Real I(unit = "A") = 1 "Height of the step";
  parameter Real offset(unit = "A") = 0 "Offset";
  parameter Real startTime(unit = "s") = 0 "Time of the step";
equation
  i = offset + (if time < startTime then 0 else I);
  annotation(icon = "step_current", label = I, domain = "electrical");
end StepCurrent;

model VoltageSensor "Measures the voltage between its pins"
  Pin p, n;
  output Real v(unit = "V") "Voltage p - n";
equation
  p.i = 0;
  n.i = 0;
  v = p.v - n.v;
  annotation(icon = "voltmeter", domain = "electrical");
end VoltageSensor;

model CurrentSensor "Measures the current from p to n"
  Pin p, n;
  output Real i(unit = "A") "Current from p to n";
equation
  p.v = n.v;
  p.i = i;
  n.i = -i;
  annotation(icon = "ammeter", domain = "electrical");
end CurrentSensor;
model PotentialSensor "Measures the potential of a pin (its voltage to ground)"
  Pin p;
  output Real phi(unit = "V") "Potential";
equation
  p.i = 0;
  phi = p.v;
  annotation(icon = "potential_sensor", domain = "electrical");
end PotentialSensor;
model PowerSensor "Measures the power v i: the current from pc to nc, the voltage between pv and nv"
  Pin pc, nc, pv, nv;
  output Real power(unit = "W") "Power";
equation
  pc.v = nc.v;
  0 = pc.i + nc.i;
  pv.i = 0;
  nv.i = 0;
  power = (pv.v - nv.v) * pc.i;
  annotation(icon = "power_sensor", domain = "electrical");
end PowerSensor;

model Diode "Ideal diode: conducts from p to n, blocks the other way"
  extends OnePort;
  parameter Real Ron(unit = "Ohm") = 1e-5 "Forward resistance";
  parameter Real Goff(unit = "S") = 1e-5 "Backward conductance";
  parameter Real Vf(unit = "V") = 0 "Forward voltage";
  Boolean off(start = true) "Blocking";
  Real s "Curve parameter: the voltage while blocking, the current while conducting";
equation
  off = s < 0;
  v = s * (if off then 1 else Ron) + Vf;
  i = s * (if off then Goff else 1) + Goff * Vf;
  annotation(icon = "diode", domain = "electrical");
end Diode;
model ZDiode "Zener diode: conducts from p to n, blocks the other way until the reverse voltage reaches Vz, then conducts backwards (a voltage reference, a clamp)"
  extends OnePort;
  parameter Real Ron(unit = "Ohm") = 1e-5 "Resistance when conducting (forward and in breakdown)";
  parameter Real Goff(unit = "S") = 1e-5 "Conductance when blocking";
  parameter Real Vf(unit = "V") = 0 "Forward voltage";
  parameter Real Vz(unit = "V") = 5.1 "Breakdown (Zener) voltage, positive";
  Boolean off(start = true) "Blocking (outside breakdown)";
  Integer zmode(start = 0) "0 forward or blocking, 1 in breakdown";
  Real s "Curve parameter: the current when conducting forward, the voltage while blocking, the current beyond the knee in breakdown (0 at the knee, negative)";
equation
  off = s < 0;
  zmode = if pre(zmode) == 0 then (if s < -(Vz + Vf) then 1 else 0) else (if s > 0 then 0 else 1);
  v = if zmode == 1 then -Vz + s * Ron elseif off then s + Vf else s * Ron + Vf;
  i = if zmode == 1 then -Goff * Vz + s elseif off then Goff * (s + Vf) else s + Goff * Vf;
  annotation(icon = "zener", domain = "electrical");
end ZDiode;

model IdealSwitch "Ideal switch, closed while its control signal is above 0.5 (a transistor in a converter)"
  extends OnePort;
  input Real control "Closed when above 0.5";
  parameter Real Ron(unit = "Ohm") = 1e-5 "Closed resistance";
  parameter Real Goff(unit = "S") = 1e-5 "Open conductance";
  Boolean closed(start = false) "Closed";
  Real s "Curve parameter: the current while closed, the voltage while open";
equation
  closed = control > 0.5;
  v = s * (if closed then Ron else 1);
  i = s * (if closed then 1 else Goff);
  annotation(icon = "switch", domain = "electrical");
end IdealSwitch;

model VariableResistor "Resistor whose resistance is a signal (a potentiometer, a sensor element)"
  extends OnePort;
  input Real R(unit = "Ohm") "Resistance";
equation
  v = R * i;
  annotation(icon = "variable_resistor", domain = "electrical");
end VariableResistor;

model IdealOpAmp "Ideal operational amplifier: no input current, no input voltage, any output current (use it with feedback)"
  // in_p: the non-inverting input, in_n: the inverting one; out's current comes from the supply
  Pin in_p, in_n, out;
equation
  in_p.i = 0;
  in_n.i = 0;
  in_p.v = in_n.v;
  annotation(icon = "opamp", domain = "electrical");
end IdealOpAmp;

model IdealTransformer "Ideal transformer: v1 = n v2, with no losses (n is the turns ratio N1 / N2)"
  Pin p1, n1, p2, n2;
  parameter Real n = 1 "Turns ratio N1 / N2";
  Real v1(unit = "V") "Primary voltage";
  Real v2(unit = "V") "Secondary voltage";
  Real i1(unit = "A") "Primary current";
  Real i2(unit = "A") "Secondary current";
equation
  v1 = p1.v - n1.v;
  v2 = p2.v - n2.v;
  i1 = p1.i;
  i2 = p2.i;
  0 = p1.i + n1.i;
  0 = p2.i + n2.i;
  v1 = n * v2;
  i2 = -n * i1;
  annotation(icon = "transformer", label = n, domain = "electrical");
end IdealTransformer;

model EMF "Electromotive force: an ideal DC machine between a circuit and a shaft"
  Pin p, n;
  RotFlange flange;
  parameter Real k(unit = "N.m/A") = 1 "Torque constant (also V·s/rad)";
  Real v(unit = "V"), i(unit = "A"), w(unit = "rad/s");
equation
  v = p.v - n.v;
  0 = p.i + n.i;
  i = p.i;
  w = der(flange.phi);
  v = k * w;
  flange.tau = -k * i;
  annotation(icon = "emf", label = k, domain = "electrical");
end EMF;

// ---------------------------------------------------------------- translational

partial model PartialCompliant "Two flanges with a force between them"
  Flange flange_a, flange_b;
  Real s_rel(unit = "m") "Elongation flange_b.s - flange_a.s";
  Real f(unit = "N") "Force from flange_a to flange_b";
equation
  s_rel = flange_b.s - flange_a.s;
  flange_b.f = f;
  flange_a.f = -f;
end PartialCompliant;

model Fixed "Fixed point (translational reference)"
  Flange flange;
  parameter Real s0(unit = "m") = 0 "Position";
equation
  flange.s = s0;
  annotation(icon = "fixed", domain = "translational");
end Fixed;

model Mass "Sliding mass"
  Flange flange_a, flange_b;
  parameter Real m(unit = "kg") = 1 "Mass";
  parameter Real s0(unit = "m") = 0 "Initial position";
  parameter Real v0(unit = "m/s") = 0 "Initial speed";
  Real s(unit = "m", start = s0) "Position";
  Real v(unit = "m/s", start = v0) "Speed";
equation
  s = flange_a.s;
  s = flange_b.s;
  v = der(s);
  m * der(v) = flange_a.f + flange_b.f;
  annotation(icon = "mass", label = m, domain = "translational");
end Mass;

model Spring "Linear spring"
  extends PartialCompliant;
  parameter Real c(unit = "N/m") = 1000 "Stiffness";
  parameter Real s_rel0(unit = "m") = 0 "Unstretched length";
equation
  f = c * (s_rel - s_rel0);
  annotation(icon = "spring", label = c, domain = "translational");
end Spring;

model Damper "Linear damper"
  extends PartialCompliant;
  parameter Real d(unit = "N.s/m") = 10 "Damping";
equation
  f = d * (der(flange_b.s) - der(flange_a.s));
  annotation(icon = "damper", label = d, domain = "translational");
end Damper;

model SpringDamper "Spring and damper in parallel"
  extends PartialCompliant;
  parameter Real c(unit = "N/m") = 1000 "Stiffness";
  parameter Real d(unit = "N.s/m") = 10 "Damping";
  parameter Real s_rel0(unit = "m") = 0 "Unstretched length";
equation
  f = c * (s_rel - s_rel0) + d * (der(flange_b.s) - der(flange_a.s));
  annotation(icon = "spring_damper", label = c, domain = "translational");
end SpringDamper;

model SineForce "Sine force source: offset + F sin(2 pi f (time - startTime) + phase) from startTime, offset before"
  Flange flange;
  Real force(unit = "N") "Force on the flange in the positive direction";
  parameter Real F(unit = "N") = 1 "Amplitude";
  parameter Real f(unit = "Hz") = 1 "Frequency";
  parameter Real phase(unit = "rad") = 0 "Phase";
  parameter Real offset(unit = "N") = 0 "Offset";
  parameter Real startTime(unit = "s") = 0 "Start time";
equation
  flange.f = -force;
  force = offset + (if time < startTime then 0 else F * sin(2 * 3.141592653589793 * f * (time - startTime) + phase));
  annotation(icon = "sine_force", label = f, domain = "translational");
end SineForce;

model StepForce "Step force source: offset before startTime, offset + F from startTime on"
  Flange flange;
  Real force(unit = "N") "Force on the flange in the positive direction";
  parameter Real F(unit = "N") = 1 "Height of the step";
  parameter Real offset(unit = "N") = 0 "Offset";
  parameter Real startTime(unit = "s") = 0 "Time of the step";
equation
  flange.f = -force;
  force = offset + (if time < startTime then 0 else F);
  annotation(icon = "step_force", label = F, domain = "translational");
end StepForce;

model Force "Force on a flange, from a signal"
  Flange flange;
  input Real f(unit = "N") "Force in the positive direction";
equation
  flange.f = -f;
  annotation(icon = "force", domain = "translational");
end Force;

model Position "Moves a flange to the position of a signal (a road, a shaker)"
  Flange flange;
  input Real s_ref(unit = "m") "Position";
equation
  flange.s = s_ref;
  annotation(icon = "position_source", domain = "translational");
end Position;

model SpeedSource "Moves a flange at the speed of a signal, followed through a first-order filter of cut-off f_crit (so that the load's acceleration is known)"
  Flange flange;
  input Real v_ref(unit = "m/s") "Speed";
  parameter Real f_crit(unit = "Hz") = 50 "Cut-off frequency of the speed's filter";
  parameter Real s0(unit = "m") = 0 "Initial position";
  parameter Real v0(unit = "m/s") = 0 "Initial speed";
  Real s(unit = "m", start = s0, stateSelect = StateSelect.prefer) "Position";
  Real v(unit = "m/s", start = v0, stateSelect = StateSelect.prefer) "Speed";
equation
  s = flange.s;
  v = der(s);
  der(v) = (v_ref - v) * 2 * 3.141592653589793 * f_crit;
  annotation(icon = "speed_source", domain = "translational");
end SpeedSource;

model HardStop "End stops: a stiff spring and damper push back while the flange is beyond them"
  Flange flange;
  parameter Real s_min(unit = "m") = 0 "Lower stop";
  parameter Real s_max(unit = "m") = 1 "Upper stop";
  parameter Real c(unit = "N/m") = 1e6 "Contact stiffness";
  parameter Real d(unit = "N.s/m") = 100 "Contact damping";
  Boolean low "Against the lower stop";
  Boolean high "Against the upper stop";
equation
  low = flange.s < s_min;
  high = flange.s > s_max;
  flange.f = if low then c * (flange.s - s_min) + d * der(flange.s) elseif high then c * (flange.s - s_max) + d * der(flange.s) else 0;
  annotation(icon = "hard_stop", domain = "translational");
end HardStop;

model Friction "Dry friction between two flanges: they stick until the force exceeds F_s, then slide against F_c"
  extends PartialCompliant;
  parameter Real F_s(unit = "N") = 10 "Static friction (break-away force)";
  parameter Real F_c(unit = "N") = 8 "Sliding (Coulomb) friction";
  parameter Real d(unit = "N.s/m") = 0 "Viscous friction";
  parameter Real v_small(unit = "m/s") = 1e-6 "Sliding speed above which it slides from the start (it starts stuck below)";
  constant Real unit_f(unit = "N") = 1;
  constant Real unit_a(unit = "m/s2") = 1;
  Real v_rel(unit = "m/s") "Sliding speed";
  Real a_rel(unit = "m/s2") "Sliding acceleration";
  Real sa "Curve parameter: the force (in N) while stuck, the sliding acceleration (in m/s2) while sliding";
  Integer mode(start = 0) "0 stuck, 1 forward, -1 backward, 2 and -2 starting";
equation
  v_rel = der(s_rel);
  a_rel = der(v_rel);
  mode = if pre(mode) == 0 then (if v_rel > v_small then 1 elseif v_rel < -v_small then -1 elseif sa * unit_f > F_s then 2 elseif sa * unit_f < -F_s then -2 else 0)
    elseif pre(mode) == 2 then (if v_rel > 0 then 1 elseif sa < 0 then 0 else 2)
    elseif pre(mode) == -2 then (if v_rel < 0 then -1 elseif sa > 0 then 0 else -2)
    elseif pre(mode) == 1 then (if v_rel < 0 then 0 else 1)
    else (if v_rel > 0 then 0 else -1);
  a_rel = if mode == 0 then 0 else sa * unit_a;
  f = if mode == 0 then sa * unit_f elseif mode > 0 then F_c + d * v_rel else -F_c + d * v_rel;
  annotation(icon = "friction", label = F_s, domain = "translational");
end Friction;

model PositionSensor "Measures the position of a flange"
  Flange flange;
  output Real s(unit = "m") "Position";
equation
  flange.f = 0;
  s = flange.s;
  annotation(icon = "position_sensor", domain = "translational");
end PositionSensor;

model SpeedSensor "Measures the speed of a flange"
  Flange flange;
  output Real v(unit = "m/s") "Speed";
equation
  flange.f = 0;
  v = der(flange.s);
  annotation(icon = "speed_sensor", domain = "translational");
end SpeedSensor;

model ForceSensor "Measures the force from flange_a to flange_b"
  Flange flange_a, flange_b;
  output Real f(unit = "N") "Force";
equation
  flange_a.s = flange_b.s;
  flange_a.f = f;
  flange_b.f = -f;
  annotation(icon = "force_sensor", domain = "translational");
end ForceSensor;

// ---------------------------------------------------------------- rotational

partial model PartialRotCompliant "Two flanges with a torque between them"
  RotFlange flange_a, flange_b;
  Real phi_rel(unit = "rad") "Twist flange_b.phi - flange_a.phi";
  Real tau(unit = "N.m") "Torque from flange_a to flange_b";
equation
  phi_rel = flange_b.phi - flange_a.phi;
  flange_b.tau = tau;
  flange_a.tau = -tau;
end PartialRotCompliant;

model RotationalFixed "Fixed shaft (rotational reference)"
  RotFlange flange;
  parameter Real phi0(unit = "rad") = 0 "Angle";
equation
  flange.phi = phi0;
  annotation(icon = "rotational_fixed", domain = "rotational");
end RotationalFixed;

model Inertia "Rotating inertia"
  RotFlange flange_a, flange_b;
  parameter Real J(unit = "kg.m2") = 1 "Moment of inertia";
  parameter Real phi0(unit = "rad") = 0 "Initial angle";
  parameter Real w0(unit = "rad/s") = 0 "Initial angular speed";
  Real phi(unit = "rad", start = phi0) "Angle";
  Real w(unit = "rad/s", start = w0) "Angular speed";
equation
  phi = flange_a.phi;
  phi = flange_b.phi;
  w = der(phi);
  J * der(w) = flange_a.tau + flange_b.tau;
  annotation(icon = "inertia", label = J, domain = "rotational");
end Inertia;

model TorsionSpring "Linear torsion spring"
  extends PartialRotCompliant;
  parameter Real c(unit = "N.m/rad") = 100 "Stiffness";
  parameter Real phi_rel0(unit = "rad") = 0 "Unstretched twist";
equation
  tau = c * (phi_rel - phi_rel0);
  annotation(icon = "torsion_spring", label = c, domain = "rotational");
end TorsionSpring;

model RotationalDamper "Linear rotational damper"
  extends PartialRotCompliant;
  parameter Real d(unit = "N.m.s/rad") = 0.1 "Damping";
equation
  tau = d * (der(flange_b.phi) - der(flange_a.phi));
  annotation(icon = "rotational_damper", label = d, domain = "rotational");
end RotationalDamper;
model RotationalSpringDamper "Torsion spring and rotational damper in parallel (a flexible shaft, a coupling)"
  extends PartialRotCompliant;
  parameter Real c(unit = "N.m/rad") = 100 "Stiffness";
  parameter Real d(unit = "N.m.s/rad") = 0.1 "Damping";
  parameter Real phi_rel0(unit = "rad") = 0 "Unstretched twist";
equation
  tau = c * (phi_rel - phi_rel0) + d * der(phi_rel);
  annotation(icon = "rotational_spring_damper", label = c, domain = "rotational");
end RotationalSpringDamper;
model RotationalFriction "Dry friction between two flanges (a bearing, a brake held on): they stick until the torque exceeds tau_s, then slip against tau_c"
  extends PartialRotCompliant;
  parameter Real tau_s(unit = "N.m") = 1 "Static friction (break-away torque)";
  parameter Real tau_c(unit = "N.m") = 0.8 "Sliding (Coulomb) friction";
  parameter Real d(unit = "N.m.s/rad") = 0 "Viscous friction";
  parameter Real w_small(unit = "rad/s") = 1e-6 "Slip speed above which it slips from the start (it starts stuck below)";
  constant Real unit_tau(unit = "N.m") = 1;
  constant Real unit_a(unit = "rad/s2") = 1;
  Real w_rel(unit = "rad/s") "Slip speed";
  Real a_rel(unit = "rad/s2") "Slip acceleration";
  Real sa "Curve parameter: the torque (in N.m) while stuck, the slip acceleration (in rad/s2) while slipping";
  Integer mode(start = 0) "0 stuck, 1 forward, -1 backward, 2 and -2 starting";
equation
  w_rel = der(phi_rel);
  a_rel = der(w_rel);
  mode = if pre(mode) == 0 then (if w_rel > w_small then 1 elseif w_rel < -w_small then -1 elseif sa * unit_tau > tau_s then 2 elseif sa * unit_tau < -tau_s then -2 else 0)
    elseif pre(mode) == 2 then (if w_rel > 0 then 1 elseif sa < 0 then 0 else 2)
    elseif pre(mode) == -2 then (if w_rel < 0 then -1 elseif sa > 0 then 0 else -2)
    elseif pre(mode) == 1 then (if w_rel < 0 then 0 else 1)
    else (if w_rel > 0 then 0 else -1);
  a_rel = if mode == 0 then 0 else sa * unit_a;
  tau = if mode == 0 then sa * unit_tau elseif mode > 0 then tau_c + d * w_rel else -tau_c + d * w_rel;
  annotation(icon = "rotational_friction", label = tau_s, domain = "rotational");
end RotationalFriction;

model Brake "Brake: a shaft (flange_a and flange_b are one rigid shaft) held against the housing by a normal force fn = fn_max f_normalized from a signal; it holds until the torque exceeds peak mu cgeo fn, then slips against mu cgeo fn; no force (fn <= 0), no friction"
  RotFlange flange_a, flange_b;
  input Real f_normalized "Normal force over fn_max (0 to 1)";
  parameter Real mu = 0.5 "Sliding friction coefficient";
  parameter Real peak = 1.1 "Static over sliding friction (1 or more)";
  parameter Real cgeo(unit = "m") = 0.1 "Geometry: torque = cgeo mu fn (the mean radius times the number of friction surfaces)";
  parameter Real fn_max(unit = "N") = 100 "Normal force at f_normalized = 1";
  parameter Real w_small(unit = "rad/s") = 1e-6 "Speed above which it slips from the start (it starts held below)";
  constant Real unit_tau(unit = "N.m") = 1;
  constant Real unit_a(unit = "rad/s2") = 1;
  Real phi(unit = "rad") "Angle of the shaft";
  Real w(unit = "rad/s") "Speed of the shaft";
  Real a(unit = "rad/s2") "Acceleration of the shaft";
  Real fn(unit = "N") "Normal force";
  Real tau(unit = "N.m") "Friction torque, against the speed";
  Real sa "Curve parameter: the torque (in N.m) while held, the acceleration (in rad/s2) while slipping or free";
  Boolean free "No normal force";
  Integer mode(start = 0) "0 held, 1 forward, -1 backward, 2 and -2 starting, 3 free";
equation
  phi = flange_a.phi;
  phi = flange_b.phi;
  w = der(phi);
  a = der(w);
  flange_a.tau + flange_b.tau = tau;
  fn = fn_max * f_normalized;
  free = fn <= 0;
  mode = if free then 3
    elseif pre(mode) == 3 then (if w > w_small then 1 elseif w < -w_small then -1 else 0)
    elseif pre(mode) == 0 then (if w > w_small then 1 elseif w < -w_small then -1 elseif sa * unit_tau > peak * mu * cgeo * fn then 2 elseif sa * unit_tau < -peak * mu * cgeo * fn then -2 else 0)
    elseif pre(mode) == 2 then (if w > 0 then 1 elseif sa < 0 then 0 else 2)
    elseif pre(mode) == -2 then (if w < 0 then -1 elseif sa > 0 then 0 else -2)
    elseif pre(mode) == 1 then (if w < 0 then 0 else 1)
    else (if w > 0 then 0 else -1);
  a = if mode == 0 then 0 else sa * unit_a;
  tau = if mode == 0 then sa * unit_tau elseif mode == 3 then 0 elseif mode > 0 then mu * cgeo * fn else -mu * cgeo * fn;
  annotation(icon = "brake", label = fn_max, domain = "rotational");
end Brake;

model Clutch "Clutch: friction between two shafts pressed together by a normal force fn = fn_max f_normalized from a signal; they turn together until the torque exceeds peak mu cgeo fn, then slip against mu cgeo fn; no force (fn <= 0), no torque"
  extends PartialRotCompliant;
  input Real f_normalized "Normal force over fn_max (0 to 1)";
  parameter Real mu = 0.5 "Sliding friction coefficient";
  parameter Real peak = 1.1 "Static over sliding friction (1 or more)";
  parameter Real cgeo(unit = "m") = 0.1 "Geometry: torque = cgeo mu fn (the mean radius times the number of friction surfaces)";
  parameter Real fn_max(unit = "N") = 100 "Normal force at f_normalized = 1";
  parameter Real w_small(unit = "rad/s") = 1e-6 "Slip speed above which it slips from the start (it starts engaged below)";
  constant Real unit_tau(unit = "N.m") = 1;
  constant Real unit_a(unit = "rad/s2") = 1;
  Real w_rel(unit = "rad/s") "Slip speed";
  Real a_rel(unit = "rad/s2") "Slip acceleration";
  Real fn(unit = "N") "Normal force";
  Real sa "Curve parameter: the torque (in N.m) while engaged, the slip acceleration (in rad/s2) while slipping or open";
  Boolean free "No normal force (open)";
  Integer mode(start = 0) "0 engaged, 1 forward, -1 backward, 2 and -2 starting, 3 open";
equation
  w_rel = der(phi_rel);
  a_rel = der(w_rel);
  fn = fn_max * f_normalized;
  free = fn <= 0;
  mode = if free then 3
    elseif pre(mode) == 3 then (if w_rel > w_small then 1 elseif w_rel < -w_small then -1 else 0)
    elseif pre(mode) == 0 then (if w_rel > w_small then 1 elseif w_rel < -w_small then -1 elseif sa * unit_tau > peak * mu * cgeo * fn then 2 elseif sa * unit_tau < -peak * mu * cgeo * fn then -2 else 0)
    elseif pre(mode) == 2 then (if w_rel > 0 then 1 elseif sa < 0 then 0 else 2)
    elseif pre(mode) == -2 then (if w_rel < 0 then -1 elseif sa > 0 then 0 else -2)
    elseif pre(mode) == 1 then (if w_rel < 0 then 0 else 1)
    else (if w_rel > 0 then 0 else -1);
  a_rel = if mode == 0 then 0 else sa * unit_a;
  tau = if mode == 0 then sa * unit_tau elseif mode == 3 then 0 elseif mode > 0 then mu * cgeo * fn else -mu * cgeo * fn;
  annotation(icon = "clutch", label = fn_max, domain = "rotational");
end Clutch;

model AngularSpeedSource "Turns a flange at the angular speed of a signal, followed through a first-order filter of cut-off f_crit (an ideal speed-controlled motor)"
  RotFlange flange;
  input Real w_ref(unit = "rad/s") "Angular speed";
  parameter Real f_crit(unit = "Hz") = 50 "Cut-off frequency of the speed's filter";
  parameter Real phi0(unit = "rad") = 0 "Initial angle";
  parameter Real w0(unit = "rad/s") = 0 "Initial angular speed";
  Real phi(unit = "rad", start = phi0, stateSelect = StateSelect.prefer) "Angle";
  Real w(unit = "rad/s", start = w0, stateSelect = StateSelect.prefer) "Angular speed";
equation
  phi = flange.phi;
  w = der(phi);
  der(w) = (w_ref - w) * 2 * 3.141592653589793 * f_crit;
  annotation(icon = "angular_speed_source", domain = "rotational");
end AngularSpeedSource;

model SineTorque "Sine torque source: offset + tau0 sin(2 pi f (time - startTime) + phase) from startTime, offset before"
  RotFlange flange;
  Real tau(unit = "N.m") "Torque on the flange in the positive direction";
  parameter Real tau0(unit = "N.m") = 1 "Amplitude";
  parameter Real f(unit = "Hz") = 1 "Frequency";
  parameter Real phase(unit = "rad") = 0 "Phase";
  parameter Real offset(unit = "N.m") = 0 "Offset";
  parameter Real startTime(unit = "s") = 0 "Start time";
equation
  flange.tau = -tau;
  tau = offset + (if time < startTime then 0 else tau0 * sin(2 * 3.141592653589793 * f * (time - startTime) + phase));
  annotation(icon = "sine_torque", label = f, domain = "rotational");
end SineTorque;

model StepTorque "Step torque source: offset before startTime, offset + tau0 from startTime on"
  RotFlange flange;
  Real tau(unit = "N.m") "Torque on the flange in the positive direction";
  parameter Real tau0(unit = "N.m") = 1 "Height of the step";
  parameter Real offset(unit = "N.m") = 0 "Offset";
  parameter Real startTime(unit = "s") = 0 "Time of the step";
equation
  flange.tau = -tau;
  tau = offset + (if time < startTime then 0 else tau0);
  annotation(icon = "step_torque", label = tau0, domain = "rotational");
end StepTorque;

model Torque "Torque on a flange, from a signal"
  RotFlange flange;
  input Real tau(unit = "N.m") "Torque in the positive direction";
equation
  flange.tau = -tau;
  annotation(icon = "torque", domain = "rotational");
end Torque;
model LinearSpeedDependentTorque "Torque in proportion to the speed: tau = tau_nominal w / w_nominal (a negative tau_nominal is a load, a generator, a fan at low speed)"
  RotFlange flange;
  parameter Real tau_nominal(unit = "N.m") = -1 "Torque at the nominal speed (negative: a load)";
  parameter Real w_nominal(unit = "rad/s") = 100 "Nominal speed";
  Real w(unit = "rad/s") "Speed";
equation
  w = der(flange.phi);
  flange.tau = -tau_nominal * w / w_nominal;
  annotation(icon = "speed_torque", label = tau_nominal, domain = "rotational");
end LinearSpeedDependentTorque;
model QuadraticSpeedDependentTorque "Torque with the square of the speed, against the motion for a negative tau_nominal: tau = tau_nominal (w / w_nominal) |w / w_nominal| (a fan, a pump, a propeller)"
  RotFlange flange;
  parameter Real tau_nominal(unit = "N.m") = -1 "Torque at the nominal speed (negative: a load)";
  parameter Real w_nominal(unit = "rad/s") = 100 "Nominal speed";
  Real w(unit = "rad/s") "Speed";
equation
  w = der(flange.phi);
  flange.tau = -tau_nominal * (w / w_nominal) * abs(w / w_nominal);
  annotation(icon = "speed_torque", label = tau_nominal, domain = "rotational");
end QuadraticSpeedDependentTorque;

model AngleSensor "Measures the angle of a flange"
  RotFlange flange;
  output Real phi(unit = "rad") "Angle";
equation
  flange.tau = 0;
  phi = flange.phi;
  annotation(icon = "angle_sensor", domain = "rotational");
end AngleSensor;

model AngularSpeedSensor "Measures the angular speed of a flange"
  RotFlange flange;
  output Real w(unit = "rad/s") "Angular speed";
equation
  flange.tau = 0;
  w = der(flange.phi);
  annotation(icon = "angular_speed_sensor", domain = "rotational");
end AngularSpeedSensor;

model TorqueSensor "Measures the torque from flange_a to flange_b"
  RotFlange flange_a, flange_b;
  output Real tau(unit = "N.m") "Torque";
equation
  flange_a.phi = flange_b.phi;
  flange_a.tau = tau;
  flange_b.tau = -tau;
  annotation(icon = "torque_sensor", domain = "rotational");
end TorqueSensor;

model IdealGear "Ideal gear: flange_a turns ratio times as fast as flange_b"
  RotFlange flange_a, flange_b;
  parameter Real ratio = 10 "Speed ratio w_a / w_b";
equation
  flange_a.phi = ratio * flange_b.phi;
  0 = ratio * flange_a.tau + flange_b.tau;
  annotation(icon = "gear", label = ratio, domain = "rotational");
end IdealGear;

model RackPinion "Rack and pinion: a shaft (flange_a) moves a rack (flange_b) by r per radian"
  RotFlange flange_a;
  Flange flange_b;
  parameter Real r(unit = "m") = 0.01 "Pinion radius";
equation
  flange_b.s = r * flange_a.phi;
  0 = flange_a.tau + r * flange_b.f;
  annotation(icon = "rack_pinion", label = r, domain = "rotational");
end RackPinion;

// ---------------------------------------------------------------- hydraulic
// Incompressible liquid at a gauge pressure (0 is the tank); a flow q is positive into the
// component. Chambers (Cylinder) and accumulators hold the compliance.

partial model FluidTwoPort "Two hydraulic ports with the pressure drop across and the flow through"
  FluidPort port_a, port_b;
  Real dp(unit = "Pa") "Pressure drop port_a.p - port_b.p";
  Real q(unit = "m3/s") "Flow from port_a to port_b";
equation
  dp = port_a.p - port_b.p;
  0 = port_a.q + port_b.q;
  q = port_a.q;
end FluidTwoPort;

model Tank "Tank at a constant pressure: the hydraulic reference"
  FluidPort port;
  parameter Real p0(unit = "Pa") = 0 "Pressure";
equation
  port.p = p0;
  annotation(icon = "tank", domain = "hydraulic");
end Tank;

model SignalPressure "Pressure source driven by a signal: port_b is dp above port_a"
  extends FluidTwoPort;
  input Real p_s(unit = "Pa") "Pressure rise from port_a to port_b";
equation
  dp = -p_s;
  annotation(icon = "pressure_source", domain = "hydraulic");
end SignalPressure;

model SignalFlow "Flow source driven by a signal: pushes q from port_a to port_b"
  extends FluidTwoPort;
  input Real q_s(unit = "m3/s") "Flow";
equation
  q = q_s;
  annotation(icon = "flow_source", domain = "hydraulic");
end SignalFlow;

model Pump "Fixed-displacement pump turned by a shaft: D per radian from port_a to port_b"
  extends FluidTwoPort;
  RotFlange flange;
  parameter Real D(unit = "m3/rad") = 1e-6 "Displacement";
  parameter Real k_leak(unit = "m3/(s.Pa)") = 0 "Leakage from port_b back to port_a";
  Real w(unit = "rad/s") "Shaft speed";
equation
  w = der(flange.phi);
  q = D * w + k_leak * dp;
  flange.tau = -D * dp;
  annotation(icon = "pump", label = D, domain = "hydraulic");
end Pump;

model Pipe "Pipe with laminar flow: dp = R q"
  extends FluidTwoPort;
  parameter Real R(unit = "Pa.s/m3") = 1e9 "Flow resistance";
equation
  dp = R * q;
  annotation(icon = "pipe", label = R, domain = "hydraulic");
end Pipe;

model Orifice "Fixed orifice: turbulent flow, q = Cd A sqrt(2 |dp| / rho), laminar below dp_tr"
  extends FluidTwoPort;
  parameter Real A(unit = "m2") = 1e-5 "Area";
  parameter Real Cd = 0.7 "Discharge coefficient";
  parameter Real rho(unit = "kg/m3") = 850 "Density of the liquid";
  parameter Real dp_tr(unit = "Pa") = 1e4 "Pressure drop where the flow turns laminar";
equation
  q = Cd * A * dp * sqrt(2 / (rho * sqrt(dp ^ 2 + dp_tr ^ 2)));
  annotation(icon = "orifice", label = A, domain = "hydraulic");
end Orifice;

model Valve "Valve: an orifice opened by a signal from 0 (closed, only the leak) to 1"
  extends FluidTwoPort;
  input Real opening "Opening, 0 to 1";
  parameter Real A(unit = "m2") = 1e-5 "Area when fully open";
  parameter Real A_leak(unit = "m2") = 1e-10 "Area when closed";
  parameter Real Cd = 0.7 "Discharge coefficient";
  parameter Real rho(unit = "kg/m3") = 850 "Density of the liquid";
  parameter Real dp_tr(unit = "Pa") = 1e4 "Pressure drop where the flow turns laminar";
equation
  q = Cd * (A * opening + A_leak) * dp * sqrt(2 / (rho * sqrt(dp ^ 2 + dp_tr ^ 2)));
  annotation(icon = "valve", domain = "hydraulic");
end Valve;

model ProportionalValve "Three-way proportional valve: u from 0 to 1 opens P to A, from 0 to -1 opens A to T"
  FluidPort P, A, T;
  input Real u "Spool position, -1 to 1";
  parameter Real A_max(unit = "m2") = 1e-5 "Area of each path when fully open";
  parameter Real A_leak(unit = "m2") = 1e-10 "Area of each path when closed";
  parameter Real Cd = 0.7 "Discharge coefficient";
  parameter Real rho(unit = "kg/m3") = 850 "Density of the liquid";
  parameter Real dp_tr(unit = "Pa") = 1e4 "Pressure drop where the flow turns laminar";
  Real dp_pa(unit = "Pa") "Pressure drop P to A";
  Real dp_at(unit = "Pa") "Pressure drop A to T";
  Real q_pa(unit = "m3/s") "Flow P to A";
  Real q_at(unit = "m3/s") "Flow A to T";
equation
  dp_pa = P.p - A.p;
  dp_at = A.p - T.p;
  q_pa = Cd * (A_max * (u + abs(u)) / 2 + A_leak) * dp_pa * sqrt(2 / (rho * sqrt(dp_pa ^ 2 + dp_tr ^ 2)));
  q_at = Cd * (A_max * (abs(u) - u) / 2 + A_leak) * dp_at * sqrt(2 / (rho * sqrt(dp_at ^ 2 + dp_tr ^ 2)));
  P.q = q_pa;
  T.q = -q_at;
  A.q = q_at - q_pa;
  annotation(icon = "proportional_valve", domain = "hydraulic");
end ProportionalValve;

model Cylinder "Single-acting cylinder: the pressure in its chamber pushes the rod (flange) out with p A"
  FluidPort port;
  Flange flange;
  parameter Real A(unit = "m2") = 1e-3 "Piston area";
  parameter Real V0(unit = "m3") = 1e-5 "Chamber volume at s = 0 (the dead volume)";
  parameter Real beta(unit = "Pa") = 1e9 "Bulk modulus of the liquid";
  parameter Real p0(unit = "Pa") = 0 "Initial pressure";
  Real p(unit = "Pa", start = p0) "Chamber pressure";
  Real s(unit = "m") "Rod position";
equation
  s = flange.s;
  p = port.p;
  (V0 + A * s) / beta * der(p) = port.q - A * der(s);
  flange.f = -p * A;
  annotation(icon = "cylinder", label = A, domain = "hydraulic");
end Cylinder;

model DirectionalValve "4/3 proportional directional valve, closed centre: u from 0 to 1 opens P to A and B to T, from 0 to -1 opens P to B and A to T"
  FluidPort P, T, A, B;
  input Real u "Spool position, -1 to 1";
  parameter Real A_max(unit = "m2") = 1e-5 "Area of each path when fully open";
  parameter Real A_leak(unit = "m2") = 1e-10 "Area of each path when closed";
  parameter Real Cd = 0.7 "Discharge coefficient";
  parameter Real rho(unit = "kg/m3") = 850 "Density of the liquid";
  parameter Real dp_tr(unit = "Pa") = 1e4 "Pressure drop where the flow turns laminar";
  Real q_pa(unit = "m3/s") "Flow P to A";
  Real q_bt(unit = "m3/s") "Flow B to T";
  Real q_pb(unit = "m3/s") "Flow P to B";
  Real q_at(unit = "m3/s") "Flow A to T";
equation
  q_pa = Cd * (A_max * (u + abs(u)) / 2 + A_leak) * (P.p - A.p) * sqrt(2 / (rho * sqrt((P.p - A.p) ^ 2 + dp_tr ^ 2)));
  q_bt = Cd * (A_max * (u + abs(u)) / 2 + A_leak) * (B.p - T.p) * sqrt(2 / (rho * sqrt((B.p - T.p) ^ 2 + dp_tr ^ 2)));
  q_pb = Cd * (A_max * (abs(u) - u) / 2 + A_leak) * (P.p - B.p) * sqrt(2 / (rho * sqrt((P.p - B.p) ^ 2 + dp_tr ^ 2)));
  q_at = Cd * (A_max * (abs(u) - u) / 2 + A_leak) * (A.p - T.p) * sqrt(2 / (rho * sqrt((A.p - T.p) ^ 2 + dp_tr ^ 2)));
  P.q = q_pa + q_pb;
  T.q = -(q_bt + q_at);
  A.q = q_at - q_pa;
  B.q = q_bt - q_pb;
  annotation(icon = "directional_valve", domain = "hydraulic");
end DirectionalValve;

model DoubleActingCylinder "Double-acting cylinder: chamber A pushes the rod (flange) out with p_a A_a, chamber B on the rod side pushes it in with p_b A_b"
  FluidPort port_a, port_b;
  Flange flange;
  parameter Real A_a(unit = "m2") = 1e-3 "Piston area (chamber A)";
  parameter Real A_b(unit = "m2") = 5e-4 "Annulus area (chamber B, the rod side)";
  parameter Real L(unit = "m") = 0.2 "Stroke: chamber B is empty but for V0 at s = L";
  parameter Real V0(unit = "m3") = 1e-5 "Dead volume of each chamber";
  parameter Real beta(unit = "Pa") = 1e9 "Bulk modulus of the liquid";
  parameter Real p_a0(unit = "Pa") = 0 "Initial pressure in chamber A";
  parameter Real p_b0(unit = "Pa") = 0 "Initial pressure in chamber B";
  Real p_a(unit = "Pa", start = p_a0) "Pressure in chamber A";
  Real p_b(unit = "Pa", start = p_b0) "Pressure in chamber B";
  Real s(unit = "m") "Rod position";
equation
  s = flange.s;
  p_a = port_a.p;
  p_b = port_b.p;
  (V0 + A_a * s) / beta * der(p_a) = port_a.q - A_a * der(s);
  (V0 + A_b * (L - s)) / beta * der(p_b) = port_b.q + A_b * der(s);
  flange.f = p_b * A_b - p_a * A_a;
  annotation(icon = "double_cylinder", label = A_a, domain = "hydraulic");
end DoubleActingCylinder;

model Accumulator "Accumulator: stores volume C per pascal (a spring- or gas-loaded piston)"
  FluidPort port;
  parameter Real C(unit = "m3/Pa") = 1e-10 "Capacitance";
  parameter Real p0(unit = "Pa") = 0 "Initial pressure";
  Real p(unit = "Pa", start = p0) "Pressure";
equation
  p = port.p;
  C * der(p) = port.q;
  annotation(icon = "accumulator", label = C, domain = "hydraulic");
end Accumulator;

model PressureSensor "Measures the pressure at a port"
  FluidPort port;
  output Real p(unit = "Pa") "Pressure";
equation
  port.q = 0;
  p = port.p;
  annotation(icon = "pressure_sensor", domain = "hydraulic");
end PressureSensor;

model FlowSensor "Measures the flow from port_a to port_b"
  FluidPort port_a, port_b;
  output Real q(unit = "m3/s") "Flow";
equation
  port_a.p = port_b.p;
  port_a.q = q;
  port_b.q = -q;
  annotation(icon = "flow_sensor", domain = "hydraulic");
end FlowSensor;

// ---------------------------------------------------------------- pneumatic
// An ideal gas (air by default): pressures absolute in pascal, temperatures in kelvin. A port
// carries the mass flow and the enthalpy flow (cp T of the gas that passes) into the
// component. Orifices are isenthalpic (the energy flow is cp times the upstream temperature);
// volumes and chambers hold mass and internal energy cv m T. Put a volume, a reservoir or a
// source at each node: a node of orifices alone has no temperature when nothing flows.

connector GasPort "Pneumatic port"
  Real p(unit = "Pa") "Absolute pressure";
  Real T(unit = "K") "Temperature";
  flow Real mdot(unit = "kg/s") "Mass flow into the component";
  flow Real H(unit = "W") "Enthalpy flow into the component";
end GasPort;

model GasReservoir "Reservoir (the atmosphere, a supply): gas at a constant pressure and temperature"
  GasPort port;
  parameter Real p0(unit = "Pa") = 101325 "Absolute pressure";
  parameter Real T0(unit = "K") = 293.15 "Temperature";
equation
  port.p = p0;
  port.T = T0;
  annotation(icon = "gas_reservoir", label = p0, domain = "pneumatic");
end GasReservoir;

model GasPressureSource "Gas at the absolute pressure of a signal and a constant temperature (a pressure regulator)"
  GasPort port;
  input Real p_s(unit = "Pa") "Absolute pressure";
  parameter Real T0(unit = "K") = 293.15 "Temperature";
equation
  port.p = p_s;
  port.T = T0;
  annotation(icon = "gas_pressure_source", domain = "pneumatic");
end GasPressureSource;

model GasMassFlowSource "Pushes the mass flow of a signal into its node, at temperature T0 (taken out at the node's temperature when negative)"
  GasPort port;
  input Real m_s(unit = "kg/s") "Mass flow into the node";
  parameter Real T0(unit = "K") = 293.15 "Temperature of the gas pushed in";
  parameter Real R(unit = "J/(kg.K)") = 287.05 "Specific gas constant (air)";
  parameter Real cp(unit = "J/(kg.K)") = 1004.5 "Specific heat at constant pressure (air)";
equation
  port.mdot = -m_s;
  port.H = -cp * ((T0 + port.T) / 2 * m_s + (T0 - port.T) / 2 * abs(m_s));
  annotation(icon = "gas_flow_source", domain = "pneumatic");
end GasMassFlowSource;

model GasVolume "Rigid volume of gas (a tank, a pipe's volume): holds mass and energy; its heat port exchanges heat with the gas (adiabatic when not connected)"
  GasPort port;
  HeatPort heat;
  parameter Real V(unit = "m3") = 1e-3 "Volume";
  parameter Real p0(unit = "Pa") = 101325 "Initial absolute pressure";
  parameter Real T0(unit = "K") = 293.15 "Initial temperature";
  parameter Real R(unit = "J/(kg.K)") = 287.05 "Specific gas constant (air)";
  parameter Real cp(unit = "J/(kg.K)") = 1004.5 "Specific heat at constant pressure (air)";
  Real p(unit = "Pa", start = p0) "Absolute pressure";
  Real T(unit = "K", start = T0) "Temperature";
equation
  p = port.p;
  T = port.T;
  T = heat.T;
  V / R * (der(p) / T - p * der(T) / T ^ 2) = port.mdot;
  (cp - R) / R * V * der(p) = port.H + heat.Q;
  annotation(icon = "gas_volume", label = V, domain = "pneumatic");
end GasVolume;

model GasOrifice "Orifice for a gas: compressible flow from the higher pressure to the lower, choked (sonic) below the critical pressure ratio, laminar near equal pressures"
  GasPort port_a, port_b;
  parameter Real A(unit = "m2") = 1e-5 "Area";
  parameter Real Cd = 0.8 "Discharge coefficient";
  parameter Real pr_lam = 0.999 "Pressure ratio above which the flow is laminar (linear in the pressure drop)";
  parameter Real R(unit = "J/(kg.K)") = 287.05 "Specific gas constant (air)";
  parameter Real cp(unit = "J/(kg.K)") = 1004.5 "Specific heat at constant pressure (air)";
  Real pu_f(unit = "Pa") "Upstream pressure, port_a to port_b";
  Real pr_f "Pressure ratio (downstream / upstream, at least the critical ratio), port_a to port_b";
  Real F_f "Flow function of the pressure ratio, port_a to port_b";
  Real T_f(unit = "K") "Upstream temperature, port_a to port_b";
  Real m_f(unit = "kg/s") "Mass flow, port_a to port_b";
equation
  pu_f = (port_a.p + port_b.p + abs(port_a.p - port_b.p)) / 2;
  pr_f = (((port_a.p + port_b.p - abs(port_a.p - port_b.p)) / (2 * pu_f)) + (2 * (cp - R) / (2 * cp - R)) ^ (cp / R) + abs(((port_a.p + port_b.p - abs(port_a.p - port_b.p)) / (2 * pu_f)) - (2 * (cp - R) / (2 * cp - R)) ^ (cp / R))) / 2;
  F_f = pr_f ^ (2 * (cp - R) / cp) - pr_f ^ ((2 * cp - R) / cp);
  T_f = (port_a.T + port_b.T) / 2 + sign((port_a.p - port_b.p) / pu_f) * (port_a.T - port_b.T) / 2;
  m_f = Cd * (A) * sign((port_a.p - port_b.p) / pu_f) * pu_f * sqrt(2 * cp / (R ^ 2 * T_f)) * F_f / (F_f ^ 2 + (pr_lam ^ (2 * (cp - R) / cp) - pr_lam ^ ((2 * cp - R) / cp)) ^ 2) ^ 0.25;
  port_a.mdot = m_f;
  port_b.mdot = -m_f;
  port_a.H = cp * T_f * m_f;
  port_b.H = -cp * T_f * m_f;
  annotation(icon = "gas_orifice", label = A, domain = "pneumatic");
end GasOrifice;

model GasValve "Valve for a gas: an orifice opened by a signal from 0 (closed, only the leak) to 1"
  GasPort port_a, port_b;
  input Real opening "Opening, 0 to 1";
  parameter Real A(unit = "m2") = 1e-5 "Area when fully open";
  parameter Real A_leak(unit = "m2") = 1e-10 "Area when closed";
  parameter Real Cd = 0.8 "Discharge coefficient";
  parameter Real pr_lam = 0.999 "Pressure ratio above which the flow is laminar (linear in the pressure drop)";
  parameter Real R(unit = "J/(kg.K)") = 287.05 "Specific gas constant (air)";
  parameter Real cp(unit = "J/(kg.K)") = 1004.5 "Specific heat at constant pressure (air)";
  Real pu_f(unit = "Pa") "Upstream pressure, port_a to port_b";
  Real pr_f "Pressure ratio (downstream / upstream, at least the critical ratio), port_a to port_b";
  Real F_f "Flow function of the pressure ratio, port_a to port_b";
  Real T_f(unit = "K") "Upstream temperature, port_a to port_b";
  Real m_f(unit = "kg/s") "Mass flow, port_a to port_b";
equation
  pu_f = (port_a.p + port_b.p + abs(port_a.p - port_b.p)) / 2;
  pr_f = (((port_a.p + port_b.p - abs(port_a.p - port_b.p)) / (2 * pu_f)) + (2 * (cp - R) / (2 * cp - R)) ^ (cp / R) + abs(((port_a.p + port_b.p - abs(port_a.p - port_b.p)) / (2 * pu_f)) - (2 * (cp - R) / (2 * cp - R)) ^ (cp / R))) / 2;
  F_f = pr_f ^ (2 * (cp - R) / cp) - pr_f ^ ((2 * cp - R) / cp);
  T_f = (port_a.T + port_b.T) / 2 + sign((port_a.p - port_b.p) / pu_f) * (port_a.T - port_b.T) / 2;
  m_f = Cd * (A * opening + A_leak) * sign((port_a.p - port_b.p) / pu_f) * pu_f * sqrt(2 * cp / (R ^ 2 * T_f)) * F_f / (F_f ^ 2 + (pr_lam ^ (2 * (cp - R) / cp) - pr_lam ^ ((2 * cp - R) / cp)) ^ 2) ^ 0.25;
  port_a.mdot = m_f;
  port_b.mdot = -m_f;
  port_a.H = cp * T_f * m_f;
  port_b.H = -cp * T_f * m_f;
  annotation(icon = "gas_valve", domain = "pneumatic");
end GasValve;

model GasValve52 "5/2 directional valve: u = 0 connects P to B and A to the exhaust EA, u = 1 connects P to A and B to the exhaust EB (in between, both partly)"
  GasPort P, A, B, EA, EB;
  input Real u "Spool position, 0 to 1";
  parameter Real A_max(unit = "m2") = 1e-5 "Area of each path when fully open";
  parameter Real A_leak(unit = "m2") = 1e-10 "Area of each path when closed";
  parameter Real Cd = 0.8 "Discharge coefficient";
  parameter Real pr_lam = 0.999 "Pressure ratio above which the flow is laminar (linear in the pressure drop)";
  parameter Real R(unit = "J/(kg.K)") = 287.05 "Specific gas constant (air)";
  parameter Real cp(unit = "J/(kg.K)") = 1004.5 "Specific heat at constant pressure (air)";
  Real pu_pa(unit = "Pa") "Upstream pressure, P to A";
  Real pr_pa "Pressure ratio (downstream / upstream, at least the critical ratio), P to A";
  Real F_pa "Flow function of the pressure ratio, P to A";
  Real T_pa(unit = "K") "Upstream temperature, P to A";
  Real m_pa(unit = "kg/s") "Mass flow, P to A";
  Real pu_pb(unit = "Pa") "Upstream pressure, P to B";
  Real pr_pb "Pressure ratio (downstream / upstream, at least the critical ratio), P to B";
  Real F_pb "Flow function of the pressure ratio, P to B";
  Real T_pb(unit = "K") "Upstream temperature, P to B";
  Real m_pb(unit = "kg/s") "Mass flow, P to B";
  Real pu_aea(unit = "Pa") "Upstream pressure, A to EA";
  Real pr_aea "Pressure ratio (downstream / upstream, at least the critical ratio), A to EA";
  Real F_aea "Flow function of the pressure ratio, A to EA";
  Real T_aea(unit = "K") "Upstream temperature, A to EA";
  Real m_aea(unit = "kg/s") "Mass flow, A to EA";
  Real pu_beb(unit = "Pa") "Upstream pressure, B to EB";
  Real pr_beb "Pressure ratio (downstream / upstream, at least the critical ratio), B to EB";
  Real F_beb "Flow function of the pressure ratio, B to EB";
  Real T_beb(unit = "K") "Upstream temperature, B to EB";
  Real m_beb(unit = "kg/s") "Mass flow, B to EB";
equation
  pu_pa = (P.p + A.p + abs(P.p - A.p)) / 2;
  pr_pa = (((P.p + A.p - abs(P.p - A.p)) / (2 * pu_pa)) + (2 * (cp - R) / (2 * cp - R)) ^ (cp / R) + abs(((P.p + A.p - abs(P.p - A.p)) / (2 * pu_pa)) - (2 * (cp - R) / (2 * cp - R)) ^ (cp / R))) / 2;
  F_pa = pr_pa ^ (2 * (cp - R) / cp) - pr_pa ^ ((2 * cp - R) / cp);
  T_pa = (P.T + A.T) / 2 + sign((P.p - A.p) / pu_pa) * (P.T - A.T) / 2;
  m_pa = Cd * (A_max * u + A_leak) * sign((P.p - A.p) / pu_pa) * pu_pa * sqrt(2 * cp / (R ^ 2 * T_pa)) * F_pa / (F_pa ^ 2 + (pr_lam ^ (2 * (cp - R) / cp) - pr_lam ^ ((2 * cp - R) / cp)) ^ 2) ^ 0.25;
  pu_pb = (P.p + B.p + abs(P.p - B.p)) / 2;
  pr_pb = (((P.p + B.p - abs(P.p - B.p)) / (2 * pu_pb)) + (2 * (cp - R) / (2 * cp - R)) ^ (cp / R) + abs(((P.p + B.p - abs(P.p - B.p)) / (2 * pu_pb)) - (2 * (cp - R) / (2 * cp - R)) ^ (cp / R))) / 2;
  F_pb = pr_pb ^ (2 * (cp - R) / cp) - pr_pb ^ ((2 * cp - R) / cp);
  T_pb = (P.T + B.T) / 2 + sign((P.p - B.p) / pu_pb) * (P.T - B.T) / 2;
  m_pb = Cd * (A_max * (1 - u) + A_leak) * sign((P.p - B.p) / pu_pb) * pu_pb * sqrt(2 * cp / (R ^ 2 * T_pb)) * F_pb / (F_pb ^ 2 + (pr_lam ^ (2 * (cp - R) / cp) - pr_lam ^ ((2 * cp - R) / cp)) ^ 2) ^ 0.25;
  pu_aea = (A.p + EA.p + abs(A.p - EA.p)) / 2;
  pr_aea = (((A.p + EA.p - abs(A.p - EA.p)) / (2 * pu_aea)) + (2 * (cp - R) / (2 * cp - R)) ^ (cp / R) + abs(((A.p + EA.p - abs(A.p - EA.p)) / (2 * pu_aea)) - (2 * (cp - R) / (2 * cp - R)) ^ (cp / R))) / 2;
  F_aea = pr_aea ^ (2 * (cp - R) / cp) - pr_aea ^ ((2 * cp - R) / cp);
  T_aea = (A.T + EA.T) / 2 + sign((A.p - EA.p) / pu_aea) * (A.T - EA.T) / 2;
  m_aea = Cd * (A_max * (1 - u) + A_leak) * sign((A.p - EA.p) / pu_aea) * pu_aea * sqrt(2 * cp / (R ^ 2 * T_aea)) * F_aea / (F_aea ^ 2 + (pr_lam ^ (2 * (cp - R) / cp) - pr_lam ^ ((2 * cp - R) / cp)) ^ 2) ^ 0.25;
  pu_beb = (B.p + EB.p + abs(B.p - EB.p)) / 2;
  pr_beb = (((B.p + EB.p - abs(B.p - EB.p)) / (2 * pu_beb)) + (2 * (cp - R) / (2 * cp - R)) ^ (cp / R) + abs(((B.p + EB.p - abs(B.p - EB.p)) / (2 * pu_beb)) - (2 * (cp - R) / (2 * cp - R)) ^ (cp / R))) / 2;
  F_beb = pr_beb ^ (2 * (cp - R) / cp) - pr_beb ^ ((2 * cp - R) / cp);
  T_beb = (B.T + EB.T) / 2 + sign((B.p - EB.p) / pu_beb) * (B.T - EB.T) / 2;
  m_beb = Cd * (A_max * u + A_leak) * sign((B.p - EB.p) / pu_beb) * pu_beb * sqrt(2 * cp / (R ^ 2 * T_beb)) * F_beb / (F_beb ^ 2 + (pr_lam ^ (2 * (cp - R) / cp) - pr_lam ^ ((2 * cp - R) / cp)) ^ 2) ^ 0.25;
  P.mdot = m_pa + m_pb;
  P.H = cp * (T_pa * m_pa + T_pb * m_pb);
  A.mdot = m_aea - m_pa;
  A.H = cp * (T_aea * m_aea - T_pa * m_pa);
  B.mdot = m_beb - m_pb;
  B.H = cp * (T_beb * m_beb - T_pb * m_pb);
  EA.mdot = -m_aea;
  EA.H = -cp * T_aea * m_aea;
  EB.mdot = -m_beb;
  EB.H = -cp * T_beb * m_beb;
  annotation(icon = "valve52", domain = "pneumatic");
end GasValve52;

model GasValve43 "4/3 directional valve for a gas, closed centre: u from 0 to 1 connects P to A and B to the exhaust E, from 0 to -1 P to B and A to E"
  GasPort P, A, B, E;
  input Real u "Spool position, -1 to 1";
  parameter Real A_max(unit = "m2") = 1e-5 "Area of each path when fully open";
  parameter Real A_leak(unit = "m2") = 1e-10 "Area of each path when closed";
  parameter Real Cd = 0.8 "Discharge coefficient";
  parameter Real pr_lam = 0.999 "Pressure ratio above which the flow is laminar (linear in the pressure drop)";
  parameter Real R(unit = "J/(kg.K)") = 287.05 "Specific gas constant (air)";
  parameter Real cp(unit = "J/(kg.K)") = 1004.5 "Specific heat at constant pressure (air)";
  Real pu_pa(unit = "Pa") "Upstream pressure, P to A";
  Real pr_pa "Pressure ratio (downstream / upstream, at least the critical ratio), P to A";
  Real F_pa "Flow function of the pressure ratio, P to A";
  Real T_pa(unit = "K") "Upstream temperature, P to A";
  Real m_pa(unit = "kg/s") "Mass flow, P to A";
  Real pu_br(unit = "Pa") "Upstream pressure, B to R";
  Real pr_br "Pressure ratio (downstream / upstream, at least the critical ratio), B to R";
  Real F_br "Flow function of the pressure ratio, B to R";
  Real T_br(unit = "K") "Upstream temperature, B to R";
  Real m_br(unit = "kg/s") "Mass flow, B to R";
  Real pu_pb(unit = "Pa") "Upstream pressure, P to B";
  Real pr_pb "Pressure ratio (downstream / upstream, at least the critical ratio), P to B";
  Real F_pb "Flow function of the pressure ratio, P to B";
  Real T_pb(unit = "K") "Upstream temperature, P to B";
  Real m_pb(unit = "kg/s") "Mass flow, P to B";
  Real pu_ar(unit = "Pa") "Upstream pressure, A to R";
  Real pr_ar "Pressure ratio (downstream / upstream, at least the critical ratio), A to R";
  Real F_ar "Flow function of the pressure ratio, A to R";
  Real T_ar(unit = "K") "Upstream temperature, A to R";
  Real m_ar(unit = "kg/s") "Mass flow, A to R";
equation
  pu_pa = (P.p + A.p + abs(P.p - A.p)) / 2;
  pr_pa = (((P.p + A.p - abs(P.p - A.p)) / (2 * pu_pa)) + (2 * (cp - R) / (2 * cp - R)) ^ (cp / R) + abs(((P.p + A.p - abs(P.p - A.p)) / (2 * pu_pa)) - (2 * (cp - R) / (2 * cp - R)) ^ (cp / R))) / 2;
  F_pa = pr_pa ^ (2 * (cp - R) / cp) - pr_pa ^ ((2 * cp - R) / cp);
  T_pa = (P.T + A.T) / 2 + sign((P.p - A.p) / pu_pa) * (P.T - A.T) / 2;
  m_pa = Cd * (A_max * (u + abs(u)) / 2 + A_leak) * sign((P.p - A.p) / pu_pa) * pu_pa * sqrt(2 * cp / (R ^ 2 * T_pa)) * F_pa / (F_pa ^ 2 + (pr_lam ^ (2 * (cp - R) / cp) - pr_lam ^ ((2 * cp - R) / cp)) ^ 2) ^ 0.25;
  pu_br = (B.p + E.p + abs(B.p - E.p)) / 2;
  pr_br = (((B.p + E.p - abs(B.p - E.p)) / (2 * pu_br)) + (2 * (cp - R) / (2 * cp - R)) ^ (cp / R) + abs(((B.p + E.p - abs(B.p - E.p)) / (2 * pu_br)) - (2 * (cp - R) / (2 * cp - R)) ^ (cp / R))) / 2;
  F_br = pr_br ^ (2 * (cp - R) / cp) - pr_br ^ ((2 * cp - R) / cp);
  T_br = (B.T + E.T) / 2 + sign((B.p - E.p) / pu_br) * (B.T - E.T) / 2;
  m_br = Cd * (A_max * (u + abs(u)) / 2 + A_leak) * sign((B.p - E.p) / pu_br) * pu_br * sqrt(2 * cp / (R ^ 2 * T_br)) * F_br / (F_br ^ 2 + (pr_lam ^ (2 * (cp - R) / cp) - pr_lam ^ ((2 * cp - R) / cp)) ^ 2) ^ 0.25;
  pu_pb = (P.p + B.p + abs(P.p - B.p)) / 2;
  pr_pb = (((P.p + B.p - abs(P.p - B.p)) / (2 * pu_pb)) + (2 * (cp - R) / (2 * cp - R)) ^ (cp / R) + abs(((P.p + B.p - abs(P.p - B.p)) / (2 * pu_pb)) - (2 * (cp - R) / (2 * cp - R)) ^ (cp / R))) / 2;
  F_pb = pr_pb ^ (2 * (cp - R) / cp) - pr_pb ^ ((2 * cp - R) / cp);
  T_pb = (P.T + B.T) / 2 + sign((P.p - B.p) / pu_pb) * (P.T - B.T) / 2;
  m_pb = Cd * (A_max * (abs(u) - u) / 2 + A_leak) * sign((P.p - B.p) / pu_pb) * pu_pb * sqrt(2 * cp / (R ^ 2 * T_pb)) * F_pb / (F_pb ^ 2 + (pr_lam ^ (2 * (cp - R) / cp) - pr_lam ^ ((2 * cp - R) / cp)) ^ 2) ^ 0.25;
  pu_ar = (A.p + E.p + abs(A.p - E.p)) / 2;
  pr_ar = (((A.p + E.p - abs(A.p - E.p)) / (2 * pu_ar)) + (2 * (cp - R) / (2 * cp - R)) ^ (cp / R) + abs(((A.p + E.p - abs(A.p - E.p)) / (2 * pu_ar)) - (2 * (cp - R) / (2 * cp - R)) ^ (cp / R))) / 2;
  F_ar = pr_ar ^ (2 * (cp - R) / cp) - pr_ar ^ ((2 * cp - R) / cp);
  T_ar = (A.T + E.T) / 2 + sign((A.p - E.p) / pu_ar) * (A.T - E.T) / 2;
  m_ar = Cd * (A_max * (abs(u) - u) / 2 + A_leak) * sign((A.p - E.p) / pu_ar) * pu_ar * sqrt(2 * cp / (R ^ 2 * T_ar)) * F_ar / (F_ar ^ 2 + (pr_lam ^ (2 * (cp - R) / cp) - pr_lam ^ ((2 * cp - R) / cp)) ^ 2) ^ 0.25;
  P.mdot = m_pa + m_pb;
  P.H = cp * (T_pa * m_pa + T_pb * m_pb);
  A.mdot = m_ar - m_pa;
  A.H = cp * (T_ar * m_ar - T_pa * m_pa);
  B.mdot = m_br - m_pb;
  B.H = cp * (T_br * m_br - T_pb * m_pb);
  E.mdot = -(m_br + m_ar);
  E.H = -cp * (T_br * m_br + T_ar * m_ar);
  annotation(icon = "valve43", domain = "pneumatic");
end GasValve43;

model GasCylinder "Double-acting pneumatic cylinder: chamber A pushes the rod (flange) out, chamber B on the rod side pushes it in; the rod's own area sees the ambient pressure; each chamber's heat port exchanges heat with its gas (adiabatic when not connected)"
  GasPort port_a, port_b;
  Flange flange;
  HeatPort heat_a, heat_b;
  parameter Real A_a(unit = "m2") = 8e-4 "Piston area (chamber A)";
  parameter Real A_b(unit = "m2") = 6e-4 "Annulus area (chamber B, the rod side)";
  parameter Real L(unit = "m") = 0.1 "Stroke: chamber B is empty but for V0 at s = L";
  parameter Real V0(unit = "m3") = 5e-6 "Dead volume of each chamber";
  parameter Real p_amb(unit = "Pa") = 101325 "Ambient pressure on the rod";
  parameter Real p_a0(unit = "Pa") = 101325 "Initial pressure in chamber A";
  parameter Real p_b0(unit = "Pa") = 101325 "Initial pressure in chamber B";
  parameter Real T0(unit = "K") = 293.15 "Initial temperature of both chambers";
  parameter Real R(unit = "J/(kg.K)") = 287.05 "Specific gas constant (air)";
  parameter Real cp(unit = "J/(kg.K)") = 1004.5 "Specific heat at constant pressure (air)";
  Real p_a(unit = "Pa", start = p_a0) "Pressure in chamber A";
  Real p_b(unit = "Pa", start = p_b0) "Pressure in chamber B";
  Real T_a(unit = "K", start = T0) "Temperature in chamber A";
  Real T_b(unit = "K", start = T0) "Temperature in chamber B";
  Real s(unit = "m") "Rod position";
equation
  s = flange.s;
  p_a = port_a.p;
  p_b = port_b.p;
  T_a = port_a.T;
  T_b = port_b.T;
  T_a = heat_a.T;
  T_b = heat_b.T;
  (der(p_a) * (V0 + A_a * s) + p_a * A_a * der(s)) / T_a - p_a * (V0 + A_a * s) * der(T_a) / T_a ^ 2 = R * port_a.mdot;
  (cp - R) / R * (der(p_a) * (V0 + A_a * s) + p_a * A_a * der(s)) = port_a.H - p_a * A_a * der(s) + heat_a.Q;
  (der(p_b) * (V0 + A_b * (L - s)) - p_b * A_b * der(s)) / T_b - p_b * (V0 + A_b * (L - s)) * der(T_b) / T_b ^ 2 = R * port_b.mdot;
  (cp - R) / R * (der(p_b) * (V0 + A_b * (L - s)) - p_b * A_b * der(s)) = port_b.H + p_b * A_b * der(s) + heat_b.Q;
  flange.f = p_b * A_b - p_a * A_a + p_amb * (A_a - A_b);
  annotation(icon = "gas_cylinder", label = A_a, domain = "pneumatic");
end GasCylinder;

model GasPressureSensor "Measures the absolute pressure and the temperature at a port"
  GasPort port;
  output Real p(unit = "Pa") "Absolute pressure";
  output Real T(unit = "K") "Temperature";
equation
  port.mdot = 0;
  port.H = 0;
  p = port.p;
  T = port.T;
  annotation(icon = "gas_pressure_sensor", domain = "pneumatic");
end GasPressureSensor;

model GasFlowSensor "Measures the mass flow from port_a to port_b"
  GasPort port_a, port_b;
  output Real mdot(unit = "kg/s") "Mass flow";
equation
  port_a.p = port_b.p;
  port_a.T = port_b.T;
  port_a.mdot = mdot;
  port_b.mdot = -mdot;
  port_a.H + port_b.H = 0;
  annotation(icon = "gas_flow_sensor", domain = "pneumatic");
end GasFlowSensor;

// ---------------------------------------------------------------- thermal
// Temperatures in kelvin; a heat flow Q is positive into the component.

partial model ThermalTwoPort "Two heat ports with the temperature difference across and the heat flow through"
  HeatPort port_a, port_b;
  Real dT(unit = "K") "port_a.T - port_b.T";
  Real Q(unit = "W") "Heat flow from port_a to port_b";
equation
  dT = port_a.T - port_b.T;
  0 = port_a.Q + port_b.Q;
  Q = port_a.Q;
end ThermalTwoPort;

model HeatCapacitor "Thermal mass: C joules per kelvin at one temperature"
  HeatPort port;
  parameter Real C(unit = "J/K") = 1000 "Heat capacity";
  parameter Real T0(unit = "K") = 293.15 "Initial temperature";
  Real T(unit = "K", start = T0) "Temperature";
equation
  T = port.T;
  C * der(T) = port.Q;
  annotation(icon = "heat_capacitor", label = C, domain = "thermal");
end HeatCapacitor;

model ThermalConductor "Heat conduction: Q = G dT"
  extends ThermalTwoPort;
  parameter Real G(unit = "W/K") = 1 "Thermal conductance";
equation
  Q = G * dT;
  annotation(icon = "thermal_conductor", label = G, domain = "thermal");
end ThermalConductor;
model ThermalResistor "Thermal resistance: dT = R Q"
  extends ThermalTwoPort;
  parameter Real R(unit = "K/W") = 1 "Thermal resistance";
equation
  dT = R * Q;
  annotation(icon = "thermal_conductor", label = R, domain = "thermal");
end ThermalResistor;

model Convection "Convection from a surface (port_a) to a fluid (port_b): Q = h A dT"
  extends ThermalTwoPort;
  parameter Real h(unit = "W/(m2.K)") = 10 "Heat transfer coefficient";
  parameter Real A(unit = "m2") = 1 "Area";
equation
  Q = h * A * dT;
  annotation(icon = "convection", label = h, domain = "thermal");
end Convection;

model Radiation "Radiation between two surfaces: Q = sigma eps A (T_a^4 - T_b^4)"
  extends ThermalTwoPort;
  parameter Real eps = 0.9 "Emissivity";
  parameter Real A(unit = "m2") = 1 "Area";
  parameter Real sigma(unit = "W/(m2.K4)") = 5.670374419e-8 "Stefan-Boltzmann constant";
equation
  Q = sigma * eps * A * (port_a.T ^ 4 - port_b.T ^ 4);
  annotation(icon = "radiation", label = eps, domain = "thermal");
end Radiation;

model FixedTemperature "A node at a fixed temperature (the surroundings): the thermal reference"
  HeatPort port;
  parameter Real T(unit = "K") = 293.15 "Temperature";
equation
  port.T = T;
  annotation(icon = "fixed_temperature", label = T, domain = "thermal");
end FixedTemperature;

model PrescribedTemperature "A node at the temperature of a signal"
  HeatPort port;
  input Real T(unit = "K") "Temperature";
equation
  port.T = T;
  annotation(icon = "prescribed_temperature", domain = "thermal");
end PrescribedTemperature;

model Heater "Heat flow into a node, from a signal (a heater, the sun, a load)"
  HeatPort port;
  input Real P(unit = "W") "Heat flow";
equation
  port.Q = -P;
  annotation(icon = "heater", domain = "thermal");
end Heater;
model FixedHeatFlow "Constant heat flow into a node"
  HeatPort port;
  parameter Real Q_flow(unit = "W") = 0 "Heat flow into the node";
equation
  port.Q = -Q_flow;
  annotation(icon = "fixed_heat_flow", label = Q_flow, domain = "thermal");
end FixedHeatFlow;

model HeatingResistor "Resistor that heats: its electrical power flows out of its heat port"
  extends OnePort;
  HeatPort heat;
  parameter Real R(unit = "Ohm") = 1 "Resistance at T_ref";
  parameter Real alpha(unit = "1/K") = 0 "Temperature coefficient";
  parameter Real T_ref(unit = "K") = 293.15 "Reference temperature";
equation
  v = R * (1 + alpha * (heat.T - T_ref)) * i;
  heat.Q = -v * i;
  annotation(icon = "heating_resistor", label = R, domain = "electrical");
end HeatingResistor;

model TemperatureSensor "Measures the temperature of a node"
  HeatPort port;
  output Real T(unit = "K") "Temperature";
equation
  port.Q = 0;
  T = port.T;
  annotation(icon = "temperature_sensor", domain = "thermal");
end TemperatureSensor;
model RelativeTemperatureSensor "Measures the temperature difference port_a - port_b"
  HeatPort port_a, port_b;
  output Real dT(unit = "K") "port_a.T - port_b.T";
equation
  port_a.Q = 0;
  port_b.Q = 0;
  dT = port_a.T - port_b.T;
  annotation(icon = "relative_temperature_sensor", domain = "thermal");
end RelativeTemperatureSensor;

model HeatFlowSensor "Measures the heat flow from port_a to port_b"
  HeatPort port_a, port_b;
  output Real Q(unit = "W") "Heat flow";
equation
  port_a.T = port_b.T;
  port_a.Q = Q;
  port_b.Q = -Q;
  annotation(icon = "heat_flow_sensor", domain = "thermal");
end HeatFlowSensor;

// ---------------------------------------------------------------- planar mechanics
// Rigid bodies moving in the x-y plane (gravity along -y). A frame carries the position (x, y)
// and the angle phi of a point of a body, and the force (fx, fy, in the world's axes) and the
// torque tau on the component there. The joints keep their angle and travel as states
// (StateSelect.prefer), so a chain of bodies runs in joint coordinates.

connector Frame "Planar frame"
  Real x(unit = "m") "Position along x";
  Real y(unit = "m") "Position along y";
  Real phi(unit = "rad") "Angle";
  flow Real fx(unit = "N") "Force on the component along x";
  flow Real fy(unit = "N") "Force on the component along y";
  flow Real tau(unit = "N.m") "Torque on the component";
end Frame;

model PlanarFixed "Fixed frame (planar reference): the world"
  Frame frame;
  parameter Real x0(unit = "m") = 0 "Position along x";
  parameter Real y0(unit = "m") = 0 "Position along y";
  parameter Real phi0(unit = "rad") = 0 "Angle";
equation
  frame.x = x0;
  frame.y = y0;
  frame.phi = phi0;
  annotation(icon = "planar_fixed", domain = "planar");
end PlanarFixed;

model Body "Rigid body: mass and moment of inertia at its frame (the centre of mass), under gravity"
  Frame frame;
  parameter Real m(unit = "kg") = 1 "Mass";
  parameter Real J(unit = "kg.m2") = 0.1 "Moment of inertia about the centre of mass";
  parameter Real g(unit = "m/s2") = 9.81 "Gravity (along -y)";
  parameter Real x0(unit = "m") = 0 "Initial position along x";
  parameter Real y0(unit = "m") = 0 "Initial position along y";
  parameter Real phi0(unit = "rad") = 0 "Initial angle";
  parameter Real vx0(unit = "m/s") = 0 "Initial speed along x";
  parameter Real vy0(unit = "m/s") = 0 "Initial speed along y";
  parameter Real w0(unit = "rad/s") = 0 "Initial angular speed";
  Real x(unit = "m", start = x0) "Position along x";
  Real y(unit = "m", start = y0) "Position along y";
  Real phi(unit = "rad", start = phi0) "Angle";
  Real vx(unit = "m/s", start = vx0) "Speed along x";
  Real vy(unit = "m/s", start = vy0) "Speed along y";
  Real w(unit = "rad/s", start = w0) "Angular speed";
equation
  x = frame.x;
  y = frame.y;
  phi = frame.phi;
  vx = der(x);
  vy = der(y);
  w = der(phi);
  m * der(vx) = frame.fx;
  m * der(vy) = frame.fy - m * g;
  J * der(w) = frame.tau;
  annotation(icon = "body", label = m, domain = "planar");
end Body;

model FixedTranslation "Rigid bar without mass: frame_b at (rx, ry) from frame_a, in frame_a's axes"
  Frame frame_a, frame_b;
  parameter Real rx(unit = "m") = 1 "Offset along frame_a's x axis";
  parameter Real ry(unit = "m") = 0 "Offset along frame_a's y axis";
equation
  frame_b.x = frame_a.x + rx * cos(frame_a.phi) - ry * sin(frame_a.phi);
  frame_b.y = frame_a.y + rx * sin(frame_a.phi) + ry * cos(frame_a.phi);
  frame_b.phi = frame_a.phi;
  frame_a.fx + frame_b.fx = 0;
  frame_a.fy + frame_b.fy = 0;
  frame_a.tau + frame_b.tau + (frame_b.x - frame_a.x) * frame_b.fy - (frame_b.y - frame_a.y) * frame_b.fx = 0;
  annotation(icon = "bar", label = rx, domain = "planar");
end FixedTranslation;

model Revolute "Revolute joint: frame_b turns about frame_a's point by the angle phi"
  Frame frame_a, frame_b;
  parameter Real phi0(unit = "rad") = 0 "Initial angle";
  parameter Real w0(unit = "rad/s") = 0 "Initial angular speed";
  parameter Real d(unit = "N.m.s/rad") = 0 "Damping in the joint";
  Real phi(unit = "rad", start = phi0, stateSelect = StateSelect.prefer) "Angle frame_b.phi - frame_a.phi";
  Real w(unit = "rad/s", start = w0, stateSelect = StateSelect.prefer) "Angular speed";
  Real a(unit = "rad/s2") "Angular acceleration";
equation
  frame_b.x = frame_a.x;
  frame_b.y = frame_a.y;
  frame_b.phi = frame_a.phi + phi;
  w = der(phi);
  a = der(w);
  frame_a.fx + frame_b.fx = 0;
  frame_a.fy + frame_b.fy = 0;
  frame_a.tau + frame_b.tau = 0;
  frame_b.tau = d * w;
  annotation(icon = "revolute", domain = "planar");
end Revolute;

model Prismatic "Prismatic joint: frame_b slides by s along the direction (ex, ey) of frame_a"
  Frame frame_a, frame_b;
  parameter Real ex = 1 "Direction in frame_a's axes: x";
  parameter Real ey = 0 "Direction in frame_a's axes: y";
  parameter Real s0(unit = "m") = 0 "Initial travel";
  parameter Real v0(unit = "m/s") = 0 "Initial speed";
  parameter Real d(unit = "N.s/m") = 0 "Damping in the joint";
  Real s(unit = "m", start = s0, stateSelect = StateSelect.prefer) "Travel";
  Real v(unit = "m/s", start = v0, stateSelect = StateSelect.prefer) "Speed";
  Real a(unit = "m/s2") "Acceleration";
equation
  frame_b.x = frame_a.x + s * (ex * cos(frame_a.phi) - ey * sin(frame_a.phi)) / sqrt(ex^2 + ey^2);
  frame_b.y = frame_a.y + s * (ex * sin(frame_a.phi) + ey * cos(frame_a.phi)) / sqrt(ex^2 + ey^2);
  frame_b.phi = frame_a.phi;
  v = der(s);
  a = der(v);
  frame_a.fx + frame_b.fx = 0;
  frame_a.fy + frame_b.fy = 0;
  frame_a.tau + frame_b.tau + (frame_b.x - frame_a.x) * frame_b.fy - (frame_b.y - frame_a.y) * frame_b.fx = 0;
  (frame_b.fx * (ex * cos(frame_a.phi) - ey * sin(frame_a.phi)) + frame_b.fy * (ex * sin(frame_a.phi) + ey * cos(frame_a.phi))) / sqrt(ex^2 + ey^2) = d * v;
  annotation(icon = "prismatic", domain = "planar");
end Prismatic;

model PlanarSpringDamper "Spring and damper between the points of two frames, acting along the line between them"
  Frame frame_a, frame_b;
  parameter Real c(unit = "N/m") = 100 "Stiffness";
  parameter Real d(unit = "N.s/m") = 0 "Damping";
  parameter Real L0(unit = "m") = 0 "Unstretched length";
  Real len(unit = "m", start = 1) "Distance between the points";
  Real f(unit = "N") "Tension";
equation
  len = sqrt((frame_b.x - frame_a.x)^2 + (frame_b.y - frame_a.y)^2);
  f = c * (len - L0) + d * der(len);
  frame_b.fx = f * (frame_b.x - frame_a.x) / len;
  frame_b.fy = f * (frame_b.y - frame_a.y) / len;
  frame_a.fx = -frame_b.fx;
  frame_a.fy = -frame_b.fy;
  frame_a.tau = 0;
  frame_b.tau = 0;
  annotation(icon = "planar_spring", label = c, domain = "planar");
end PlanarSpringDamper;

model PlanarDamper "Damper between two frames: a force against their relative velocity and a torque against their relative angular speed"
  Frame frame_a, frame_b;
  parameter Real d(unit = "N.s/m") = 1 "Damping of the relative velocity";
  parameter Real dr(unit = "N.m.s/rad") = 0 "Damping of the relative angular speed";
equation
  frame_b.fx = d * (der(frame_b.x) - der(frame_a.x));
  frame_b.fy = d * (der(frame_b.y) - der(frame_a.y));
  frame_b.tau = dr * (der(frame_b.phi) - der(frame_a.phi));
  frame_a.fx = -frame_b.fx;
  frame_a.fy = -frame_b.fy;
  frame_a.tau + frame_b.tau + (frame_b.x - frame_a.x) * frame_b.fy - (frame_b.y - frame_a.y) * frame_b.fx = 0;
  annotation(icon = "planar_damper", label = d, domain = "planar");
end PlanarDamper;

model RollingWheel "Wheel of radius R rolling without slipping on a straight ground at the angle alpha; its frame is the wheel's centre"
  Frame frame;
  parameter Real R(unit = "m") = 0.3 "Radius";
  parameter Real alpha(unit = "rad") = 0 "Angle of the ground (positive: rising along x)";
  parameter Real s0(unit = "m") = 0 "Initial travel along the ground";
  parameter Real v0(unit = "m/s") = 0 "Initial speed along the ground";
  Real s(unit = "m", start = s0, stateSelect = StateSelect.prefer) "Travel along the ground";
  Real v(unit = "m/s", start = v0, stateSelect = StateSelect.prefer) "Speed along the ground";
  Real ft(unit = "N") "Friction force of the ground on the wheel, along the ground";
  Real fn(unit = "N") "Normal force of the ground on the wheel (negative: the wheel would lift off)";
equation
  frame.x = s * cos(alpha) - R * sin(alpha);
  frame.y = s * sin(alpha) + R * cos(alpha);
  v = der(s);
  v = -R * der(frame.phi);
  frame.fx = -(ft * cos(alpha) - fn * sin(alpha));
  frame.fy = -(ft * sin(alpha) + fn * cos(alpha));
  frame.tau = -R * ft;
  annotation(icon = "rolling_wheel", label = R, domain = "planar");
end RollingWheel;

model WorldForce "Force and torque on a frame, from signals (in the world's axes)"
  Frame frame;
  input Real fx(unit = "N") "Force along x";
  input Real fy(unit = "N") "Force along y";
  input Real tau(unit = "N.m") "Torque";
equation
  frame.fx = -fx;
  frame.fy = -fy;
  frame.tau = -tau;
  annotation(icon = "world_force", domain = "planar");
end WorldForce;

model FrameSensor "Measures the position and angle of a frame"
  Frame frame;
  output Real x(unit = "m") "Position along x";
  output Real y(unit = "m") "Position along y";
  output Real phi(unit = "rad") "Angle";
equation
  frame.fx = 0;
  frame.fy = 0;
  frame.tau = 0;
  x = frame.x;
  y = frame.y;
  phi = frame.phi;
  annotation(icon = "frame_sensor", domain = "planar");
end FrameSensor;

model FrameSpeedSensor "Measures the velocity and angular speed of a frame"
  Frame frame;
  output Real vx(unit = "m/s") "Speed along x";
  output Real vy(unit = "m/s") "Speed along y";
  output Real w(unit = "rad/s") "Angular speed";
equation
  frame.fx = 0;
  frame.fy = 0;
  frame.tau = 0;
  vx = der(frame.x);
  vy = der(frame.y);
  w = der(frame.phi);
  annotation(icon = "frame_speed_sensor", domain = "planar");
end FrameSpeedSensor;
