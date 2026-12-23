% cooling.m: how a cup of coffee cools in a room (Newton's law of cooling).
% Run it from the console: cd to this folder, then type  cooling

%% The data
room = 21;          % room temperature, °C
start = 90;         % coffee temperature at t = 0, °C
k = 0.045;          % cooling rate, 1/min
t = 0:5:60;         % minutes

%% The calculation
T = temperature(t, room, start, k);
ready = drinkable(room, start, k, 60);

%% The results
fprintf("%5s  %8s\n", "min", "°C");
fprintf("%5d  %8.1f\n", [t; T]);
fprintf("Drinkable (60 °C) after %.1f minutes\n", ready);

plot(t, T, "-o")
hold on
plot([0 60], [60 60], "--")
xlabel("time (min)"); ylabel("temperature (°C)")
title("A cup of coffee cooling")
legend("coffee", "drinkable")

% Functions in a script come after its code.
function T = temperature(t, room, start, k)
  % The temperature at times t: it falls towards room temperature.
  T = room + (start - room) * exp(-k * t);
end

function t = drinkable(room, start, k, limit)
  % The time at which the temperature reaches limit.
  if limit <= room || limit >= start
    error("The limit must lie between %g and %g °C", room, start);
  end
  t = -log((limit - room) / (start - room)) / k;
end
