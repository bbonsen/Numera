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
  Real v_rel(unit = "m/s") "Sliding speed";
  Real a_rel(unit = "m/s2") "Sliding acceleration";
  Real sa "Curve parameter: f / F_s while stuck, a_rel + 1 or a_rel - 1 while sliding";
  Integer mode(start = 0) "0 stuck, 1 forward, -1 backward, 2 and -2 starting";
equation
  v_rel = der(s_rel);
  a_rel = der(v_rel);
  mode = if pre(mode) == 0 then (if sa > 1 then 2 elseif sa < -1 then -2 else 0)
    elseif pre(mode) == 2 then (if v_rel > 0 then 1 elseif sa < 1 then 0 else 2)
    elseif pre(mode) == -2 then (if v_rel < 0 then -1 elseif sa > -1 then 0 else -2)
    elseif pre(mode) == 1 then (if v_rel < 0 then 0 else 1)
    else (if v_rel > 0 then 0 else -1);
  a_rel = if mode == 0 then 0 elseif mode > 0 then sa - 1 else sa + 1;
  f = if mode == 0 then F_s * sa elseif mode > 0 then F_c + d * v_rel else -F_c + d * v_rel;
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

model Torque "Torque on a flange, from a signal"
  RotFlange flange;
  input Real tau(unit = "N.m") "Torque in the positive direction";
equation
  flange.tau = -tau;
  annotation(icon = "torque", domain = "rotational");
end Torque;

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
