// A DC motor from Modelica Standard Library components. Read it as a block model with
//   importmodelica("modelica_motor.mo", "modelica_motor.nsim")
// or  numera modelica modelica_motor.mo
model ModelicaMotor "DC motor driven by a voltage step"
  import Modelica.Electrical.Analog.Basic;
  parameter Real k = 0.5 "Motor constant";
  Modelica.Blocks.Sources.Step step(height = 12, startTime = 0.1)
    annotation(Placement(transformation(origin = {-80, 40}, extent = {{-10, -10}, {10, 10}})));
  Modelica.Electrical.Analog.Sources.SignalVoltage V
    annotation(Placement(transformation(origin = {-50, 20}, extent = {{-10, -10}, {10, 10}})));
  Basic.Resistor Ra(R = 1)
    annotation(Placement(transformation(origin = {-20, 40}, extent = {{-10, -10}, {10, 10}})));
  Basic.Inductor La(L = 0.005)
    annotation(Placement(transformation(origin = {10, 40}, extent = {{-10, -10}, {10, 10}})));
  Basic.EMF emf(k = k)
    annotation(Placement(transformation(origin = {40, 20}, extent = {{-10, -10}, {10, 10}})));
  Basic.Ground G
    annotation(Placement(transformation(origin = {0, -20}, extent = {{-10, -10}, {10, 10}})));
  Modelica.Mechanics.Rotational.Components.Inertia rotor(J = 0.01)
    annotation(Placement(transformation(origin = {70, 20}, extent = {{-10, -10}, {10, 10}})));
  Modelica.Mechanics.Rotational.Sensors.SpeedSensor speed
    annotation(Placement(transformation(origin = {90, -10}, extent = {{-10, -10}, {10, 10}})));
equation
  connect(step.y, V.v);
  connect(V.p, Ra.p);
  connect(Ra.n, La.p);
  connect(La.n, emf.p);
  connect(emf.n, G.p);
  connect(V.n, G.p);
  connect(emf.flange, rotor.flange_a);
  connect(speed.flange, rotor.flange_b);
  annotation(experiment(StopTime = 0.5, Interval = 0.001));
end ModelicaMotor;
