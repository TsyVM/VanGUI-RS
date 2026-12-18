//! `vangui::core::number_format` against the C++ runtime: every line of
//! `tests/golden/number_format.txt` (written by the C++ reference build) is a
//! format + value + what MSVC's `snprintf`, VanGUI's `detail::format_number`
//! or `std::from_chars` produced. The Rust port must produce the same.

use vangui::core::number_format::{format_number, sprintf, Arg, Scalar};

fn golden() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/number_format.txt");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

fn f64_of(hex: &str) -> f64 { f64::from_bits(u64::from_str_radix(hex, 16).expect("hex bits")) }
fn f32_of(hex: &str) -> f32 { f32::from_bits(u32::from_str_radix(hex, 16).expect("hex bits")) }

fn check_number<T: Scalar>(fmt: &str, v: T, expected: &str, line: usize, failures: &mut Vec<String>) {
    let got = format_number(fmt, v);
    if got != expected {
        failures.push(format!("line {line}: format_number({fmt:?}, {v:?}) = {got:?}, C++ {expected:?}"));
    }
}

fn check_parse<T: Scalar>(input: &str, ok: bool, value: Option<T>, line: usize, failures: &mut Vec<String>) {
    let got = T::from_chars(input);
    let same = match (got, value) {
        (None, None) => !ok,
        (Some(g), Some(e)) => ok && (g == e || (g.to_f64().is_nan() && e.to_f64().is_nan())) && g.to_f64().to_bits() == e.to_f64().to_bits(),
        _ => false,
    };
    if !same {
        failures.push(format!("line {line}: from_chars::<{}>({input:?}) = {got:?}, C++ {}", core::any::type_name::<T>(),
                              if ok { format!("{value:?}") } else { "error".into() }));
    }
}

#[test]
fn number_format_matches_msvc() {
    let text = golden();
    let mut failures = Vec::new();
    let mut checked = 0usize;
    for (n, line) in text.lines().enumerate() {
        let line_no = n + 1;
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        checked += 1;
        match f[0] {
            "F" => {
                let got = sprintf(f[1], &[Arg::F(f64_of(f[2]))]);
                if got != f[3] {
                    failures.push(format!("line {line_no}: sprintf({:?}, {:e}) = {got:?}, MSVC {:?}", f[1], f64_of(f[2]), f[3]));
                }
            }
            "I" => {
                let got = sprintf(f[1], &[Arg::I(f[2].parse().expect("i64"))]);
                if got != f[3] {
                    failures.push(format!("line {line_no}: sprintf({:?}, {}) = {got:?}, MSVC {:?}", f[1], f[2], f[3]));
                }
            }
            "U" => {
                let got = sprintf(f[1], &[Arg::U(f[2].parse().expect("u64"))]);
                if got != f[3] {
                    failures.push(format!("line {line_no}: sprintf({:?}, {}) = {got:?}, MSVC {:?}", f[1], f[2], f[3]));
                }
            }
            "N" => {
                let (ty, fmt, val, exp) = (f[1], f[2], f[3], f[4]);
                match ty {
                    "i8" => check_number(fmt, val.parse::<i8>().unwrap(), exp, line_no, &mut failures),
                    "u8" => check_number(fmt, val.parse::<u8>().unwrap(), exp, line_no, &mut failures),
                    "i16" => check_number(fmt, val.parse::<i16>().unwrap(), exp, line_no, &mut failures),
                    "u16" => check_number(fmt, val.parse::<u16>().unwrap(), exp, line_no, &mut failures),
                    "i32" => check_number(fmt, val.parse::<i32>().unwrap(), exp, line_no, &mut failures),
                    "u32" => check_number(fmt, val.parse::<u32>().unwrap(), exp, line_no, &mut failures),
                    "i64" => check_number(fmt, val.parse::<i64>().unwrap(), exp, line_no, &mut failures),
                    "u64" => check_number(fmt, val.parse::<u64>().unwrap(), exp, line_no, &mut failures),
                    "f32" => check_number(fmt, f32_of(val), exp, line_no, &mut failures),
                    "f64" => check_number(fmt, f64_of(val), exp, line_no, &mut failures),
                    other => panic!("line {line_no}: unknown type {other}"),
                }
            }
            "P" => {
                let (ty, input, ok, val) = (f[1], f[2], f[3] == "ok", f[4]);
                match ty {
                    "i32" => check_parse::<i32>(input, ok, val.parse().ok(), line_no, &mut failures),
                    "u8" => check_parse::<u8>(input, ok, val.parse().ok(), line_no, &mut failures),
                    "i8" => check_parse::<i8>(input, ok, val.parse().ok(), line_no, &mut failures),
                    "i64" => check_parse::<i64>(input, ok, val.parse().ok(), line_no, &mut failures),
                    "u64" => check_parse::<u64>(input, ok, val.parse().ok(), line_no, &mut failures),
                    "f32" => check_parse::<f32>(input, ok, ok.then(|| f32_of(val)), line_no, &mut failures),
                    "f64" => check_parse::<f64>(input, ok, ok.then(|| f64_of(val)), line_no, &mut failures),
                    other => panic!("line {line_no}: unknown type {other}"),
                }
            }
            other => panic!("line {line_no}: unknown kind {other}"),
        }
    }
    assert!(checked > 2500, "only {checked} vectors read");
    assert!(failures.is_empty(), "{} of {checked} vectors differ from C++:\n{}", failures.len(), failures.join("\n"));
}
