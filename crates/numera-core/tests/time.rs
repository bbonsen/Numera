//! Datetimes and durations.

use numera_core::interp::Interpreter;

fn run(src: &str) -> String {
    let mut it = Interpreter::new();
    let (out, err) = it.run(src);
    assert!(err.is_none(), "{src}: {err:?}\n{out}");
    out
}

fn err(src: &str) -> numera_core::error::Error {
    let mut it = Interpreter::new();
    it.run(src).1.expect("an error")
}

#[test]
fn make_show_and_take_apart() {
    assert_eq!(run("t = datetime(\"2024-03-01 14:30\")"), "t = 2024-03-01 14:30\n");
    assert_eq!(run("t = datetime(2024, 2, 30); disp(t)"), "2024-03-01\n", "days roll over");
    assert_eq!(run("t = datetime(\"01-Mar-2024\"); disp([year(t) month(t) day(t) weekday(t)])"), "   2024      3      1      6\n");
    assert_eq!(run("t = datetime(\"05/03/24\", \"InputFormat\", \"dd/MM/yy\"); disp(t)"), "2024-03-05\n");
    assert_eq!(run("disp(datetime(0, \"ConvertFrom\", \"posixtime\"))"), "1970-01-01\n");
    assert_eq!(run("disp(datenum(datetime(2000, 1, 1)))"), "730486\n");
    assert_eq!(run("d = hours(1.5) + minutes(2)"), "d = 01:32:00\n");
    assert_eq!(run("disp(minutes(duration(\"01:30:00\")))"), "90\n");
    assert_eq!(run("disp(class(datetime(\"now\"))); disp(isduration(seconds(1)))"), "datetime\n1\n");
    let out = run("t = datetime([\"2024-01-01\" \"2024-01-02\"])");
    assert!(out.contains("1×2 datetime array") && out.contains("2024-01-02"), "{out}");
    assert_eq!(run("disp(datestr(datetime(\"2024-03-01 09:05\"), \"eee dd MMM yyyy, HH:mm\"))"), "Fri 01 Mar 2024, 09:05\n");
    assert_eq!(run("disp(dateshift(datetime(\"2024-03-17 10:00\"), \"start\", \"month\"))"), "2024-03-01\n");
}

#[test]
fn arithmetic_and_comparisons() {
    assert_eq!(run("d = datetime(\"2024-03-02\") - datetime(\"2024-03-01 12:00\"); disp(hours(d))"), "12\n");
    assert_eq!(run("t = datetime(\"2024-02-28\") + days(2); disp(t)"), "2024-03-01\n", "leap year");
    assert_eq!(run("t = datetime(\"2024-02-28\") + 1; disp(t)"), "2024-02-29\n", "numbers count as days");
    assert_eq!(run("d = 3 * minutes(20); disp(d)"), "01:00:00\n");
    assert_eq!(run("disp(hours(2) / minutes(30))"), "4\n");
    assert_eq!(run("d = -hours(1); disp(d)"), "-01:00:00\n");
    assert_eq!(run("t = datetime(2024, 1, 1:5); disp(sum(t > \"2024-01-03\"))"), "2\n");
    assert_eq!(run("t = datetime(2024, 1, [3 1 2]); disp(day(sort(t)))"), "   1   2   3\n");
    assert_eq!(run("t = datetime(2024, 1, [1 2 4]); disp(days(diff(t)))"), "   1   2\n");
    assert_eq!(run("t = datetime(2024, 1, 1:3); disp(max(t)); disp(mean(t))"), "2024-01-03\n2024-01-02\n");
    assert_eq!(run("d = [hours(1) minutes(30)]; disp(minutes(sum(d)))"), "90\n");
    assert!(err("datetime(\"2024-01-01\") + datetime(\"2024-01-02\")").message.contains("Cannot add two datetimes"));
    assert!(err("x = sin(datetime(\"2024-01-01\"))").hint.unwrap_or_default().contains("year(t)"));
    assert!(err("datetime(\"tomorrowish\")").hint.unwrap_or_default().contains("InputFormat"));
    assert!(err("datetime(\"2024-01-01\") < 3").message.contains("compare a datetime with a number"));
}

#[test]
fn index_assign_and_loop() {
    assert_eq!(run("t = datetime(2024, 1, 1:5); disp(t(end)); u = t([1 3]); disp(day(u))"), "2024-01-05\n   1   3\n");
    assert_eq!(run("t = datetime(2024, 1, 1:3); t(2) = \"2025-06-01\"; disp(year(t))"), "   2024   2025   2024\n");
    assert_eq!(run("t = datetime(2024, 1, 1:2); t(4) = datetime(2024, 1, 9); disp(isnat(t))"), "   0   0   1   0\n"); assert_eq!(run("t = datetime(2024, 1, 1:2); t(3) = datetime(0, \"ConvertFrom\", \"posixtime\"); disp(isnat(t))"), "   0   0   0\n");
    assert_eq!(run("d = hours(1:3); s = 0; for x = d, s = s + minutes(x); end; disp(s)"), "360\n");
    assert_eq!(run("t = [datetime(2024, 1, 1), \"2024-01-02\"]; disp(day(t))"), "   1   2\n");
    assert!(err("x = [datetime(2024, 1, 1), hours(1)]").message.contains("datetime and a duration"));
}

#[test]
fn tables_and_csv() {
    let dir = std::env::temp_dir().join(format!("numera-time-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("log.csv");
    std::fs::write(&p, "when,took,v\n2024-03-01 08:00,00:01:30,1\n2024-03-02 09:30,,2\n,01:00:00,3\n").unwrap();
    let ps = p.display().to_string().replace('\\', "/");
    let out = run(&format!("T = readtable(\"{ps}\"); disp(class(T.when)); disp(class(T.took)); disp(isnat(T.when)'); disp(minutes(T.took(1)))"));
    assert_eq!(out, "datetime\nduration\n   0   0   1\n1.5000\n");
    let out = run(&format!("T = readtable(\"{ps}\"); T.when"));
    assert!(out.contains("2024-03-02 09:30"), "{out}");
    let shown = run(&format!("T = readtable(\"{ps}\")"));
    assert!(shown.contains("2024-03-01 08:00") && shown.contains("00:01:30"), "{shown}");
    // sort and filter by date, write and read back
    let q = dir.join("out.csv").display().to_string().replace('\\', "/");
    let out = run(&format!(
        "T = readtable(\"{ps}\"); T = sortrows(T, \"when\"); T.when(2)\nT.day = day(T.when); writetable(T, \"{q}\"); U = readtable(\"{q}\"); disp(class(U.when)); disp(U.took(1)); disp(isnat(U.when(3)))"
    ));
    assert!(out.contains("2024-03-02 09:30") && out.ends_with("datetime\n00:01:30\n1\n"), "{out}");
    let out = run("T = table(\"t\", datetime(2024, 1, 1:3)', \"x\", [1 2 3]'); summary(T)");
    assert!(out.contains("datetime min 2024-01-01  max 2024-01-03"), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn date_axes() {
    let mut it = Interpreter::new();
    let (_, err) = it.run("t = datetime(2024, 1, 1) + days(0:0.5:60); plot(t, sin(days(t - t(1)) / 5))");
    assert!(err.is_none(), "{err:?}");
    let svg = it.figures.last().unwrap().to_svg();
    assert!(svg.contains(r#"data-time="datetime -""#), "marker");
    assert!(svg.contains(">Jan 08<") || svg.contains(">Jan 15<"), "calendar ticks");
    let (_, err) = it.run("d = minutes(0:5:300); plot(d, d / hours(1))");
    assert!(err.is_none(), "{err:?}");
    let svg = it.figures.last().unwrap().to_svg();
    assert!(svg.contains(">1 h<") && svg.contains(r#"data-time="duration -""#), "duration ticks");
    let mut it = Interpreter::new();
    let (_, err) = it.run("plot(datetime(2024, 1, 1:3), [1 2 3]); hold on; plot(hours(1:3), [1 2 3])");
    assert!(err.is_none(), "{err:?}");
    // a table with a date column plots by name
    let (_, err) = it.run("hold off; T = table(\"t\", datetime(2024, 1:12, 1)', \"y\", (1:12)'); plot(T, \"t\", \"y\")");
    assert!(err.is_none(), "{err:?}");
    let svg = it.figures.last().unwrap().to_svg();
    assert!(svg.contains(">Mar 2024<") || svg.contains(">Apr 2024<"), "month ticks");
}

#[test]
fn times_in_cells_structs_and_switch() {
    let out = run("s.when = datetime(\"2024-03-01\"); s.when(3) = datetime(\"2024-03-05\"); c = {hours(2), 3};\n\
                   x = []; x(2) = datetime(\"2024-03-02\");\n\
                   disp(isnat(s.when(2))); disp(class(c{1})); disp(x(2));\n\
                   switch c{1}\n case hours(1)\n disp(\"one\")\n case {hours(2), hours(3)}\n disp(\"two or three\")\n end");
    assert_eq!(out.split_whitespace().collect::<Vec<_>>(), ["1", "duration", "2024-03-02", "two", "or", "three"], "{out}");
}

#[test]
fn time_zones() {
    // fixed offsets need no database
    assert_eq!(run("t = datetime(\"2024-07-01 12:00\", \"TimeZone\", \"+05:30\")"), "t = 2024-07-01 12:00 +05:30\n");
    assert_eq!(run("t = datetime(\"2024-07-01 12:00\", \"TimeZone\", \"UTC\"); t.TimeZone = \"-03:00\"; disp(hour(t)); disp(t.TimeZone)"), "9\n-03:00\n");
    assert_eq!(run("t = datetime(\"2024-07-01T12:00Z\", \"TimeZone\", \"+02:00\"); disp(t)"), "2024-07-01 14:00 +02:00\n", "an offset in the text wins");
    // the same instant in two zones is equal; differences are true elapsed time
    assert_eq!(run("a = datetime(\"2024-07-01 12:00\", \"TimeZone\", \"+02:00\"); b = datetime(\"2024-07-01 10:00\", \"TimeZone\", \"UTC\"); disp(a == b); disp(hours(a - b))"), "1\n0\n");
    assert_eq!(run("t = datetime(\"2024-07-01 12:00\", \"TimeZone\", \"+01:00\"); disp(t > \"2024-07-01 11:30\")"), "1\n", "text is a clock time in the zone");
    // removing the zone keeps the clock time; giving one keeps it too
    assert_eq!(run("t = datetime(\"2024-07-01 12:00\", \"TimeZone\", \"+01:00\"); t.TimeZone = \"\"; disp(t)"), "2024-07-01 12:00\n");
    assert_eq!(run("t = datetime(2024, 7, 1, 12, 0, 0); t.TimeZone = \"+01:00\"; disp(posixtime(t) - posixtime(datetime(2024, 7, 1, 11, 0, 0)))"), "0\n");
    assert_eq!(run("disp(datestr(datetime(\"2024-07-01 12:00\", \"TimeZone\", \"+05:30\"), \"HH:mm xxx\"))"), "12:00 +05:30\n");
    let e = err("a = datetime(\"2024-01-01\", \"TimeZone\", \"UTC\"); b = a - datetime(\"2024-01-01\")");
    assert!(e.hint.unwrap().contains("TimeZone"));
    let e = err("t = datetime(\"2024-01-01\", \"TimeZone\", \"Nowhere/Atlantis\")");
    // without a time zone database (Windows) the hint is to use a fixed offset
    let hint = e.hint.unwrap();
    assert!(hint.contains("Europe/Amsterdam") || hint.contains("fixed offset"), "{hint}");
    let e = err("d = hours(1); d.TimeZone = \"UTC\"");
    assert!(e.hint.is_some());
    // named zones, where the system has the database
    let mut it = Interpreter::new();
    if it.run("x = datetime(\"2024-01-01\", \"TimeZone\", \"Europe/Amsterdam\");").1.is_some() {
        return;
    }
    // 02:30 on the last Sunday of March does not exist in Amsterdam
    assert_eq!(run("t = datetime(\"2024-03-31 01:30\", \"TimeZone\", \"Europe/Amsterdam\") + hours(1); disp(t)"), "2024-03-31 03:30 CEST\n");
    assert_eq!(run("t = datetime(\"2024-07-01 12:00\", \"TimeZone\", \"Europe/Amsterdam\"); t.TimeZone = \"America/New_York\"; disp(t)"), "2024-07-01 06:00 EDT\n");
    assert_eq!(run("[o, d] = tzoffset(datetime([\"2024-01-15\" \"2024-07-15\"], \"TimeZone\", \"Europe/Amsterdam\")); disp(hours(o)); disp(hours(d))"), "   1   2\n   0   1\n");
    assert_eq!(run("t = dateshift(datetime(\"2024-07-01 12:00\", \"TimeZone\", \"Asia/Tokyo\"), \"start\", \"day\"); disp(hour(t))"), "0\n", "a local midnight");
    assert_eq!(run("disp(any(timezones(\"Europe\") == \"Europe/Amsterdam\"))"), "1\n");
}
