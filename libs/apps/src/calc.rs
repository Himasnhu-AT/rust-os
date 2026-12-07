//! Calculator: decimal arithmetic with six fractional digits on a typed expression.
//!
//! The grammar is strict: numbers (digits with an optional fraction of at most six digits),
//! `+ - * /`, unary minus and parentheses. Anything else, a division by zero, a result that
//! does not fit and an expression that is cut off are errors with a message, never a guess.
use alloc::{format, string::String};

/// Fixed-point scale: six decimal places.
const SCALE: i128 = 1_000_000;
/// Results and intermediate values stay below this many whole units.
const LIMIT: i128 = 1_000_000_000_000 * SCALE;
/// Longest expression the field takes.
pub const MAX_EXPR: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalcError {
    Empty,
    /// A character that is not part of the grammar, at this position.
    Unexpected(usize),
    /// The expression ends where a number or `)` was needed.
    Incomplete,
    DivideByZero,
    Overflow,
    /// A number with more than six decimals.
    TooManyDecimals(usize),
}

impl CalcError {
    pub fn message(&self) -> String {
        match self {
            CalcError::Empty => "nothing to calculate".into(),
            CalcError::Unexpected(p) => format!("unexpected character at {}", p + 1),
            CalcError::Incomplete => "the expression is incomplete".into(),
            CalcError::DivideByZero => "division by zero".into(),
            CalcError::Overflow => "the result is too large".into(),
            CalcError::TooManyDecimals(p) => format!("too many decimals at {}", p + 1),
        }
    }
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn skip(&mut self) {
        while self.peek() == Some(b' ') {
            self.i += 1;
        }
    }
    fn bound(v: i128) -> Result<i128, CalcError> {
        if v.abs() >= LIMIT {
            Err(CalcError::Overflow)
        } else {
            Ok(v)
        }
    }
    fn expr(&mut self) -> Result<i128, CalcError> {
        let mut v = self.term()?;
        loop {
            self.skip();
            match self.peek() {
                Some(b'+') => {
                    self.i += 1;
                    v = Self::bound(v + self.term()?)?;
                }
                Some(b'-') => {
                    self.i += 1;
                    v = Self::bound(v - self.term()?)?;
                }
                _ => return Ok(v),
            }
        }
    }
    fn term(&mut self) -> Result<i128, CalcError> {
        let mut v = self.unary()?;
        loop {
            self.skip();
            match self.peek() {
                Some(b'*') => {
                    self.i += 1;
                    let r = self.unary()?;
                    v = Self::bound(v.checked_mul(r).ok_or(CalcError::Overflow)? / SCALE)?;
                }
                Some(b'/') => {
                    self.i += 1;
                    let r = self.unary()?;
                    if r == 0 {
                        return Err(CalcError::DivideByZero);
                    }
                    v = Self::bound(v.checked_mul(SCALE).ok_or(CalcError::Overflow)? / r)?;
                }
                _ => return Ok(v),
            }
        }
    }
    fn unary(&mut self) -> Result<i128, CalcError> {
        self.skip();
        if self.peek() == Some(b'-') {
            self.i += 1;
            return Ok(-self.unary()?);
        }
        self.primary()
    }
    fn primary(&mut self) -> Result<i128, CalcError> {
        self.skip();
        match self.peek() {
            None => Err(CalcError::Incomplete),
            Some(b'(') => {
                self.i += 1;
                let v = self.expr()?;
                self.skip();
                match self.peek() {
                    Some(b')') => {
                        self.i += 1;
                        Ok(v)
                    }
                    None => Err(CalcError::Incomplete),
                    Some(_) => Err(CalcError::Unexpected(self.i)),
                }
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => self.number(),
            Some(_) => Err(CalcError::Unexpected(self.i)),
        }
    }
    fn number(&mut self) -> Result<i128, CalcError> {
        let start = self.i;
        let mut whole: i128 = 0;
        let mut digits = 0;
        while let Some(c) = self.peek().filter(u8::is_ascii_digit) {
            whole = whole
                .checked_mul(10)
                .and_then(|w| w.checked_add((c - b'0') as i128))
                .ok_or(CalcError::Overflow)?;
            if whole >= LIMIT / SCALE {
                return Err(CalcError::Overflow);
            }
            digits += 1;
            self.i += 1;
        }
        let mut frac: i128 = 0;
        if self.peek() == Some(b'.') {
            self.i += 1;
            let mut n = 0;
            while let Some(c) = self.peek().filter(u8::is_ascii_digit) {
                if n == 6 {
                    return Err(CalcError::TooManyDecimals(self.i));
                }
                frac = frac * 10 + (c - b'0') as i128;
                n += 1;
                digits += 1;
                self.i += 1;
            }
            for _ in n..6 {
                frac *= 10;
            }
        }
        if digits == 0 {
            return Err(CalcError::Unexpected(start));
        }
        Ok(whole * SCALE + frac)
    }
}

/// Evaluates an expression to a scaled integer (value times 10^6).
pub fn eval(s: &str) -> Result<i128, CalcError> {
    if s.trim().is_empty() {
        return Err(CalcError::Empty);
    }
    let mut p = P {
        s: s.as_bytes(),
        i: 0,
    };
    let v = p.expr()?;
    p.skip();
    if p.i < s.len() {
        return Err(CalcError::Unexpected(p.i));
    }
    Ok(v)
}

/// Formats a scaled value without trailing zeros.
pub fn format_value(v: i128) -> String {
    let sign = if v < 0 { "-" } else { "" };
    let a = v.abs();
    let (w, f) = (a / SCALE, a % SCALE);
    if f == 0 {
        return format!("{sign}{w}");
    }
    let frac = format!("{f:06}");
    format!("{sign}{w}.{}", frac.trim_end_matches('0'))
}

/// The keypad rows, as the labels on the buttons. `=` evaluates, `C` clears, `<` erases.
pub const KEYPAD: [[&str; 4]; 5] = [
    ["C", "(", ")", "/"],
    ["7", "8", "9", "*"],
    ["4", "5", "6", "-"],
    ["1", "2", "3", "+"],
    ["0", ".", "<", "="],
];

#[derive(Debug, Clone, Default)]
pub struct Calculator {
    pub expr: String,
    /// The last result, or why there is none; cleared by the next edit.
    pub shown: Option<Result<String, CalcError>>,
}

impl Calculator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Types one character of the expression; anything outside the grammar's alphabet is refused.
    pub fn type_char(&mut self, c: char) -> bool {
        if !matches!(c, '0'..='9' | '.' | '+' | '-' | '*' | '/' | '(' | ')' | ' ')
            || self.expr.len() >= MAX_EXPR
        {
            return false;
        }
        self.shown = None;
        self.expr.push(c);
        true
    }

    pub fn backspace(&mut self) {
        self.shown = None;
        self.expr.pop();
    }

    pub fn clear(&mut self) {
        self.shown = None;
        self.expr.clear();
    }

    /// Evaluates the expression; on success it is replaced by its value so a calculation can go on.
    pub fn equals(&mut self) {
        match eval(&self.expr) {
            Ok(v) => {
                let t = format_value(v);
                self.expr = t.clone();
                self.shown = Some(Ok(t));
            }
            Err(e) => self.shown = Some(Err(e)),
        }
    }

    /// A keypad button or a key.
    pub fn press(&mut self, label: &str) {
        match label {
            "C" => self.clear(),
            "<" => self.backspace(),
            "=" => self.equals(),
            s => {
                for c in s.chars() {
                    self.type_char(c);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &str) -> Result<String, CalcError> {
        eval(s).map(format_value)
    }

    #[test]
    fn arithmetic_and_precedence() {
        assert_eq!(run("1+2*3"), Ok("7".into()));
        assert_eq!(run("(1+2)*3"), Ok("9".into()));
        assert_eq!(run("10/4"), Ok("2.5".into()));
        assert_eq!(run("-3 - -2"), Ok("-1".into()));
        assert_eq!(run("0.1+0.2"), Ok("0.3".into()));
        assert_eq!(run("1/3"), Ok("0.333333".into()));
        assert_eq!(run("2*-3"), Ok("-6".into()));
        assert_eq!(run(".5*4"), Ok("2".into()));
        assert_eq!(run("1.000001*1000000"), Ok("1000001".into()));
    }

    #[test]
    fn errors_are_reported_not_guessed() {
        assert_eq!(run(""), Err(CalcError::Empty));
        assert_eq!(run("1/0"), Err(CalcError::DivideByZero));
        assert_eq!(run("1+"), Err(CalcError::Incomplete));
        assert_eq!(run("(1+2"), Err(CalcError::Incomplete));
        assert_eq!(run("1 2"), Err(CalcError::Unexpected(2)));
        assert_eq!(run("1)"), Err(CalcError::Unexpected(1)));
        assert_eq!(run("a"), Err(CalcError::Unexpected(0)));
        assert_eq!(run("."), Err(CalcError::Unexpected(0)));
        assert_eq!(run("1.1234567"), Err(CalcError::TooManyDecimals(8)));
        assert_eq!(run("999999999999*999999999999"), Err(CalcError::Overflow));
        assert_eq!(
            run("99999999999999999999999999999999999999"),
            Err(CalcError::Overflow)
        );
        assert_eq!(run("1000000000000"), Err(CalcError::Overflow));
    }

    #[test]
    fn calculator_session() {
        let mut c = Calculator::new();
        for l in ["7", "*", "6", "="] {
            c.press(l);
        }
        assert_eq!(c.shown, Some(Ok("42".into())));
        assert_eq!(c.expr, "42");
        c.press("+");
        c.press("1");
        assert_eq!(c.shown, None);
        c.press("=");
        assert_eq!(c.expr, "43");
        c.press("/");
        c.press("0");
        c.press("=");
        assert_eq!(c.shown, Some(Err(CalcError::DivideByZero)));
        assert_eq!(c.expr, "43/0", "an error keeps the expression for editing");
        c.press("<");
        c.press("1");
        c.press("=");
        assert_eq!(c.expr, "43");
        assert!(!c.type_char('x'));
        c.press("C");
        assert!(c.expr.is_empty());
        for _ in 0..MAX_EXPR + 5 {
            c.type_char('1');
        }
        assert_eq!(c.expr.len(), MAX_EXPR);
    }
}
