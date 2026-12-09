//! Speed, pressure, fuel economy, energy and power; compound units (`km/h`, `m/s^2`, `Mb/s`); and the
//! calculator's functions and constants (`sqrt`, `log`, `ln`, `sin`…, `e`, `pi`). Run through the
//! real binary, with stdin not a terminal (as from the bar widget), so a function name first is
//! a value and stdin is not read.

use std::process::{Command, Output, Stdio};

fn aequalis(args: &[&str]) -> Output {
    // The plain number format, whatever the machine's locale.
    let mut command = Command::new(env!("CARGO_BIN_EXE_aequalis"));
    command.args(args).env("LC_ALL", "C").env("AEQUALIS_MACHINE", "plain").stdin(Stdio::null());
    // Again after a moment when the system has no process to spare (EAGAIN: the macOS runner, with
    // the tests of every file running at once).
    for _ in 0..20 {
        match command.output() {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(std::time::Duration::from_millis(250)),
            other => return other.expect("run aequalis"),
        }
    }
    command.output().expect("run aequalis")
}

fn out(args: &[&str]) -> String {
    let out = aequalis(args);
    assert!(out.status.success(), "{args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().trim_end().to_string()
}

fn err(args: &[&str]) -> (i32, String) {
    let out = aequalis(args);
    (out.status.code().unwrap(), String::from_utf8(out.stderr).unwrap().trim_end().to_string())
}

#[test]
fn new_categories() {
    assert_eq!(out(&["100", "km/h", "mph"]), "62.1371 mph");
    assert_eq!(out(&["100km/h", "m/s"]), "27.7778 m/s");
    assert_eq!(out(&["30", "knots", "km/h"]), "55.56 km/h");
    assert_eq!(out(&["1", "bar", "psi"]), "14.5038 psi");
    assert_eq!(out(&["1013.25", "hPa", "atm"]), "1 atm");
    assert_eq!(out(&["42", "kPa", "hPa"]), "420 hPa");
    assert_eq!(out(&["42 kPa hPa"]), "420 hPa");
    assert_eq!(out(&["5", "l/100km", "mpg"]), "47.0429 mpg");
    assert_eq!(out(&["40", "mpg", "l/100km"]), "5.8804 l/100km");
    assert_eq!(out(&["1", "kWh", "MJ"]), "3.6 MJ");
    assert_eq!(out(&["100", "hp", "kW"]), "74.57 kW");
    // Heart rate is not supported.
    assert_eq!(err(&["60", "bpm", "Hz"]).0, 1);
}

#[test]
fn compound_units() {
    assert_eq!(out(&["100", "kilometers/hour", "mi/h"]), "62.1371 mph");
    assert_eq!(out(&["9.81", "m/s^2", "ft/s2"]), "32.185 ft/s2");
    assert_eq!(out(&["100", "Mb/s", "MB/s"]), "12.5 MB/s");
    assert_eq!(out(&["20", "km/l", "mi/gal"]), "47.0429 mpg");
    // Piped, like any request.
    let mut child = Command::new(env!("CARGO_BIN_EXE_aequalis")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(b"100 km/h mph\n").unwrap();
    assert_eq!(String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap(), "62.1371 mph\n");
}

#[test]
fn connectors_between_the_units() {
    for connector in ["->", "in", "to", "TO"] {
        assert_eq!(out(&["1000", "ly", connector, "yd"]), "1.0346e19 yd", "{connector}");
        assert_eq!(out(&[&format!("1000 ly {connector} yd")]), "1.0346e19 yd", "{connector}");
    }
    assert_eq!(out(&["1000ly", "->", "yd"]), "1.0346e19 yd");
    assert_eq!(out(&["5", "+", "5", "km", "to", "mi"]), "6.2137 mi");
    // A last `in` is the inch; `to` or `->` last, the target comes next.
    assert_eq!(out(&["10", "ft", "in"]), "120 in");
    assert_eq!(out(&["10", "ft", "in", "in"]), "120 in");
    for connector in ["to", "->"] {
        let (code, msg) = err(&["10", "km", connector]);
        assert!(code != 0 && msg.contains("now the length unit to convert to"), "{connector}: {msg}");
    }
    assert_ne!(err(&["10", "km", "at", "mi"]).0, 0, "not a connector");
}

#[test]
fn not_misspelt_places() {
    // A calculation (`pi - pi`: not Dili) and a connector (`mpg in`: not Spain).
    assert_eq!(out(&["pi - pi"]), "0");
    assert_eq!(out(&["pi-pi"]), "0");
    assert_eq!(out(&["42 mpg in km/l"]), "17.856 km/l");
    assert_eq!(out(&["42", "mpg", "in", "l/100km"]), "5.6003 l/100km");
}

#[test]
fn units_and_currencies_dont_mix() {
    for (request, from, to) in
        [("3 d to USD", "d", "USD"), ("42 USD to ly", "USD", "ly"), ("42 USD ly", "USD", "ly"), ("3 ft -> euro", "ft", "euro"), ("10 km in eur", "km", "eur")]
    {
        assert_eq!(err(&[request]), (1, format!("aequalis: error: cannot convert `{from}` to `{to}`: a unit and a currency don't mix")), "{request}");
    }
}

#[test]
fn unit_errors() {
    assert_eq!(err(&["5", "foo/h", "mph"]), (1, "aequalis: error: unknown unit `foo` (see `aequalis --list`)".into()));
    assert_eq!(err(&["10", "C/s", "K/s"]), (1, "aequalis: error: `C` can't be part of a compound unit".into()));
    assert_eq!(err(&["1", "ha", "l/100km"]).0, 1);
    assert_eq!(err(&["0", "mpg", "l/100km"]), (1, "aequalis: error: undefined".into()));
    // A zero denominator: undefined, whatever the rest of the expression.
    for request in ["1/0", "0/0", "1/(1-1)", "0^-1", "1/0 * 0", "1/0 km mi"] {
        assert_eq!(err(&[request]), (1, "aequalis: error: undefined".into()), "{request}");
    }
    // A denominator too large to store: zero.
    assert_eq!(out(&["7 / [770^563 / -3]"]), "0");
    assert_eq!(out(&["7/1e400 + 2"]), "2");
    assert_eq!(out(&["7/[770^563]", "km", "mi"]), "0 mi");
}

#[test]
fn functions_and_constants() {
    assert_eq!(out(&["sqrt(16)"]), "4");
    assert_eq!(out(&["sqrt", "16"]), "4");
    assert_eq!(out(&["log(1000)"]), "3");
    assert_eq!(out(&["log10(1000)"]), "3");
    assert_eq!(out(&["ln(e)"]), "1");
    assert_eq!(out(&["loge(e^3)"]), "3");
    assert_eq!(out(&["e"]), "2.7183");
    assert_eq!(out(&["2", "x", "pi"]), "6.2832");
    assert_eq!(out(&["sin(30°)"]), "0.5");
    assert_eq!(out(&["cos(pi)"]), "-1");
    assert_eq!(out(&["tan(45deg)"]), "1");
    assert_eq!(out(&["sinh(1)", "--precision", "6"]), "1.175201");
    assert_eq!(out(&["cosh(1)"]), "1.5431");
    assert_eq!(out(&["tanh(1)"]), "0.7616");
    // With units.
    assert_eq!(out(&["sqrt(2)", "km", "mi"]), "0.8788 mi");
    // The JSON mode the widget uses.
    let json = String::from_utf8(aequalis(&["--json", "sqrt(16)"]).stdout).unwrap();
    assert!(json.starts_with(r#"{"ok":true,"result":"4","#), "{json}");
}

#[test]
fn function_errors() {
    assert_eq!(err(&["sqrt(-1)"]), (1, "aequalis: error: `sqrt` of a negative number (-1)".into()));
    assert_eq!(err(&["log(0)"]), (1, "aequalis: error: `log` of a number that is not positive (0)".into()));
}

// The device's region: the C locale's on every machine (`AEQUALIS_MACHINE=plain`, debug builds
// only; a Mac reads its own setting, not `LC_ALL`).
#[cfg(debug_assertions)]
#[test]
fn places_without_a_time_are_a_distance() {
    // Two places and nothing else: the distance along the Earth's surface.
    // Whole kilometres (or miles).
    assert_eq!(out(&["Rome", "to", "Doha"]), "4019 km");
    assert_eq!(out(&["Rome", "to", "Doha", "mi"]), "2497 mi");
    assert_eq!(out(&["Rome", "to", "Doha", "in", "mi"]), "2497 mi");
    assert_eq!(out(&["distance", "Rome", "to", "Doha"]), "4019 km");
    // With a time (or now): the time in Doha when it is that time in Rome, with AM / PM. On a day
    // of the summer time (`--now`): the offset between them depends on the date.
    let out = |args: &[&str]| out(&[&["--now", "1791800000"], args].concat());
    assert!(out(&["10:00", "Rome", "to", "Doha"]).ends_with(" 11:00 AM GMT+3 Doha"));
    assert!(out(&["10:00PM", "Rome", "to", "Doha"]).ends_with(" 11:00 PM GMT+3 Doha"));
    assert!(out(&["now", "Rome", "to", "Doha"]).ends_with(" GMT+3 Doha"));
    let now = out(&["now", "Rome", "to", "Doha"]);
    assert!(now.contains(" AM ") || now.contains(" PM "), "{now}");
}

// glibc's locales (`locale -a`, `LC_ALL=en_US.UTF-8`): Windows reads its Region settings instead.
#[cfg(unix)]
#[test]
fn distances_use_the_desktop_thousands_separator() {
    // Only where the locale is installed (`locale -a`).
    let installed = Command::new("locale").arg("-a").output().map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase()).unwrap_or_default();
    if !installed.contains("en_us.utf8") {
        return;
    }
    let run = |locale: &str, args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_aequalis")).args(args).env("LC_ALL", locale).stdin(Stdio::null()).output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim_end().to_string()
    };
    assert_eq!(run("en_US.UTF-8", &["Rome", "to", "Doha"]), "4,019 km");
    assert_eq!(run("en_US.UTF-8", &["Rome", "to", "Tokyo"]), "9,875 km");
    assert_eq!(run("C", &["Rome", "to", "Tokyo"]), "9875 km");
}
