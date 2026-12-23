#![forbid(unsafe_code)]
#![allow(dead_code, non_snake_case, unused_parens, unused_variables, unused_mut)]

use std::fmt::{self, Display, Formatter};
use std::io::Write as _;

#[cold]
fn v_fail(message: &str) -> ! {
    eprintln!("Error[V0001] at 0:0: {message}");
    std::process::exit(1)
}

#[inline]
fn v_checked(value: Option<i64>) -> i64 {
    match value {
        Some(value) => value,
        None => v_fail("integer overflow"),
    }
}

fn v_neg(value: i64) -> i64 {
    v_checked(value.checked_neg())
}
fn v_not(value: bool) -> bool {
    !value
}
fn v_sub(a: i64, b: i64) -> i64 {
    v_checked(a.checked_sub(b))
}
fn v_mul(a: i64, b: i64) -> i64 {
    v_checked(a.checked_mul(b))
}

trait VAdd {
    fn add(self, right: Self) -> Self;
}

impl VAdd for i64 {
    fn add(self, right: Self) -> Self {
        v_checked(self.checked_add(right))
    }
}

impl VAdd for String {
    fn add(self, right: Self) -> Self {
        self + &right
    }
}

fn v_add<T: VAdd>(left: T, right: T) -> T {
    left.add(right)
}

fn v_div(a: i64, b: i64) -> i64 {
    if b == 0 {
        v_fail("division by zero");
    }
    v_checked(a.checked_div(b))
}

fn v_rem(a: i64, b: i64) -> i64 {
    if b == 0 {
        v_fail("remainder by zero");
    }
    v_checked(a.checked_rem(b))
}

fn v_eq<T: PartialEq>(a: T, b: T) -> bool {
    a == b
}
fn v_ne<T: PartialEq>(a: T, b: T) -> bool {
    a != b
}
fn v_lt(a: i64, b: i64) -> bool {
    a < b
}
fn v_le(a: i64, b: i64) -> bool {
    a <= b
}
fn v_gt(a: i64, b: i64) -> bool {
    a > b
}
fn v_ge(a: i64, b: i64) -> bool {
    a >= b
}

fn v_args() -> Vec<String> {
    std::env::args_os()
        .skip(1)
        .map(|arg| match arg.into_string() {
            Ok(text) => text,
            Err(_) => v_fail("Vanta program arguments must be UTF-8"),
        })
        .collect()
}

fn v_index(values: &[String], index: i64) -> String {
    usize::try_from(index)
        .ok()
        .and_then(|index| values.get(index))
        .cloned()
        .unwrap_or_else(|| {
            v_fail(&format!(
                "list index {index} is out of range for a list of {} item(s)",
                values.len()
            ))
        })
}

fn v_to_int(text: String) -> i64 {
    text.trim()
        .parse()
        .unwrap_or_else(|_| v_fail(&format!("`String.ToInt` could not read `{text}` as an int")))
}

trait VFormat {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result;
}

struct VDisplay<'a, T>(&'a T);

impl<T: VFormat> Display for VDisplay<'_, T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl VFormat for i64 {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(self, f)
    }
}

impl VFormat for bool {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(self, f)
    }
}

impl VFormat for String {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(self, f)
    }
}

impl VFormat for () {
    fn fmt(&self, _: &mut Formatter<'_>) -> fmt::Result {
        Ok(())
    }
}

impl VFormat for Vec<String> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("[")?;
        for (index, item) in self.iter().enumerate() {
            if index != 0 {
                f.write_str(", ")?;
            }
            f.write_str(item)?;
        }
        f.write_str("]")
    }
}

fn v_emit(value: impl VFormat) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{}", VDisplay(&value));
    let _ = stdout.flush();
}

fn v_emit_error(value: impl VFormat) {
    let _ = std::io::stdout().flush();
    eprintln!("{}", VDisplay(&value));
}

fn v_exit(code: i64) {
    let code =
        i32::try_from(code).unwrap_or_else(|_| v_fail("`Process.Exit` code is out of range"));
    let _ = std::io::stdout().flush();
    std::process::exit(code)
}
