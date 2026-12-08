#![no_std]
extern crate alloc;
use alloc::{format, string::String};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Subtract,
    Multiply,
    Divide,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Digit(u8),
    Decimal,
    Binary(Op),
    Equals,
    Clear,
    ClearEntry,
    Backspace,
    Negate,
    Percent,
    Root,
    Reciprocal,
    MemoryClear,
    MemoryRecall,
    MemoryStore,
    MemoryAdd,
    MemorySubtract,
}

pub struct Calculator {
    pub display: String,
    pub memory: f64,
    pub error: bool,
    accumulator: f64,
    pending: Option<Op>,
    repeat: Option<(Op, f64)>,
    entry: bool,
    typing: bool,
    current: f64,
}

fn calculate(a: f64, b: f64, op: Op) -> f64 {
    match op {
        Op::Add => a + b,
        Op::Subtract => a - b,
        Op::Multiply => a * b,
        Op::Divide => a / b,
    }
}

fn formatted(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let abs = value.abs();
    if !(0.00000001..1e13).contains(&abs) {
        return format!("{:.10e}", value);
    }
    let mut integer_digits = 1usize;
    let mut scaled = abs;
    while scaled >= 10.0 {
        scaled /= 10.0;
        integer_digits += 1;
    }
    let precision = 14usize.saturating_sub(integer_digits);
    let mut result = format!("{:.*}", precision, value);
    if result.contains('.') {
        while result.ends_with('0') {
            result.pop();
        }
        if result.ends_with('.') {
            result.pop();
        }
    }
    result
}

impl Default for Calculator {
    fn default() -> Self {
        Self::new()
    }
}
impl Calculator {
    pub fn new() -> Self {
        Self {
            display: "0".into(),
            memory: 0.0,
            error: false,
            accumulator: 0.0,
            pending: None,
            repeat: None,
            entry: false,
            typing: false,
            current: 0.0,
        }
    }
    fn value(&self) -> f64 {
        if self.typing {
            self.display.parse().unwrap_or(0.0)
        } else {
            self.current
        }
    }
    fn result(&mut self, value: f64) {
        self.entry = false;
        self.typing = false;
        self.current = value;
        if value.is_finite() {
            self.display = formatted(value);
        } else {
            self.display = "Invalid calculation".into();
            self.error = true;
            self.pending = None;
            self.repeat = None;
        }
    }
    fn clear(&mut self) {
        let memory = self.memory;
        *self = Self::new();
        self.memory = memory;
    }
    fn begin_entry(&mut self) {
        if !self.typing {
            self.display = "0".into();
            self.entry = true;
            self.typing = true;
            if self.pending.is_none() {
                self.repeat = None;
            }
        }
    }
    pub fn press(&mut self, key: Key) {
        if self.error {
            if matches!(
                key,
                Key::Clear | Key::ClearEntry | Key::Digit(_) | Key::Decimal
            ) {
                self.clear();
            } else {
                return;
            }
        }
        match key {
            Key::Digit(n) if n < 10 => {
                self.begin_entry();
                if self.display == "0" {
                    self.display.clear();
                }
                if self.display.len() < 15 {
                    self.display.push((b'0' + n) as char);
                }
            }
            Key::Decimal => {
                self.begin_entry();
                if !self.display.contains('.') {
                    self.display.push('.');
                }
            }
            Key::Binary(op) => {
                let value = self.value();
                if let Some(old) = self.pending {
                    if self.entry {
                        self.result(calculate(self.accumulator, value, old));
                    }
                }
                if !self.error {
                    self.accumulator = self.value();
                    self.result(self.accumulator);
                    self.pending = Some(op);
                    self.repeat = None;
                    self.entry = false;
                }
            }
            Key::Equals => {
                if let Some(op) = self.pending.take() {
                    let value = if self.entry {
                        self.value()
                    } else {
                        self.accumulator
                    };
                    self.repeat = Some((op, value));
                    self.result(calculate(self.accumulator, value, op));
                } else if let Some((op, value)) = self.repeat {
                    self.result(calculate(self.value(), value, op));
                }
            }
            Key::Clear => self.clear(),
            Key::ClearEntry => {
                self.display = "0".into();
                self.current = 0.0;
                self.entry = true;
                self.typing = true;
            }
            Key::Backspace => {
                if self.typing {
                    self.display.pop();
                    if self.display.is_empty() || self.display == "-" {
                        self.display = "0".into();
                    }
                }
            }
            Key::Negate => {
                if !self.typing {
                    self.result(-self.value());
                    self.entry = true;
                } else if self.value() != 0.0 {
                    if self.display.starts_with('-') {
                        self.display.remove(0);
                    } else {
                        self.display.insert(0, '-');
                    }
                }
            }
            Key::Percent => {
                let value = self.value() / 100.0;
                self.result(if matches!(self.pending, Some(Op::Add | Op::Subtract)) {
                    self.accumulator * value
                } else {
                    value
                });
                self.entry = true;
            }
            Key::Root => {
                let value = self.value();
                // SSE2 is part of DeadOS's x86-64 application ABI.
                let root = unsafe {
                    use core::arch::x86_64::*;
                    _mm_cvtsd_f64(_mm_sqrt_sd(_mm_setzero_pd(), _mm_set_sd(value)))
                };
                self.result(root);
                self.entry = true;
            }
            Key::Reciprocal => {
                self.result(1.0 / self.value());
                self.entry = true;
            }
            Key::MemoryClear => self.memory = 0.0,
            Key::MemoryRecall => {
                self.result(self.memory);
                self.entry = true;
            }
            Key::MemoryStore => self.memory = self.value(),
            Key::MemoryAdd => {
                let v = self.memory + self.value();
                if v.is_finite() {
                    self.memory = v;
                } else {
                    self.result(v);
                }
            }
            Key::MemorySubtract => {
                let v = self.memory - self.value();
                if v.is_finite() {
                    self.memory = v;
                } else {
                    self.result(v);
                }
            }
            _ => {}
        }
    }

    pub fn paste(&mut self, text: &str) -> bool {
        if let Ok(v) = text.trim().parse::<f64>() {
            if v.is_finite() {
                if self.error {
                    self.clear();
                }
                self.result(v);
                self.entry = true;
                if self.pending.is_none() {
                    self.repeat = None;
                }
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Key::*;
    #[test]
    fn chain_repeat_and_clear_entry() {
        let mut c = Calculator::new();
        for k in [
            Digit(2),
            Binary(Op::Add),
            Digit(3),
            Binary(Op::Multiply),
            Digit(9),
            ClearEntry,
            Digit(4),
            Equals,
        ] {
            c.press(k);
        }
        assert_eq!(c.display, "20");
        c.press(Equals);
        assert_eq!(c.display, "80");
    }
    #[test]
    fn arithmetic_and_errors() {
        let mut c = Calculator::new();
        for k in [
            Digit(5),
            Decimal,
            Digit(5),
            Binary(Op::Divide),
            Digit(2),
            Equals,
        ] {
            c.press(k);
        }
        assert_eq!(c.display, "2.75");
        for k in [Binary(Op::Divide), Digit(0), Equals] {
            c.press(k);
        }
        assert!(c.error);
        c.press(Digit(9));
        c.press(Root);
        assert_eq!(c.display, "3");
    }
    #[test]
    fn unary_results_replace_and_internal_precision() {
        let mut c = Calculator::new();
        c.press(Digit(9));
        c.press(Root);
        c.press(Digit(2));
        assert_eq!(c.display, "2");
        c.press(Clear);
        for k in [
            Digit(1),
            Binary(Op::Divide),
            Digit(3),
            Equals,
            Binary(Op::Multiply),
            Digit(3),
            Equals,
        ] {
            c.press(k);
        }
        assert_eq!(c.display, "1");
        c.paste("1e20");
        c.press(Decimal);
        c.press(Digit(5));
        assert_eq!(c.display, "0.5");
    }
    #[test]
    fn percentage_memory_and_paste() {
        let mut c = Calculator::new();
        assert!(c.paste("200"));
        c.press(Binary(Op::Add));
        c.press(Digit(1));
        c.press(Digit(0));
        c.press(Percent);
        c.press(Equals);
        assert_eq!(c.display, "220");
        c.press(MemoryStore);
        c.press(Clear);
        assert_eq!(c.memory, 220.0);
        c.press(MemoryRecall);
        assert_eq!(c.display, "220");
        assert!(!c.paste("NaN"));
    }
}
