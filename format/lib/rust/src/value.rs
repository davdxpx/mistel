//! Values of a document (what the TOML reader gives and the writer writes) and numbers with Python's semantics, so
//! that every comparison gives what the Python reference gives.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt;

/// A TOML value. Integers are wider than TOML's so that one type also holds the 64-bit unsigned values of the format
/// (written as `"0x..."` strings in a file).
#[derive(Clone, Debug)]
pub enum Value {
    Str(String),
    Int(i128),
    Float(f64),
    Bool(bool),
    /// A date or time: TOML has them, the format does not.
    Datetime(String),
    Array(Vec<Value>),
    Table(Table),
}

/// A table that keeps its keys in order.
#[derive(Clone, Debug, Default)]
pub struct Table {
    pairs: Vec<(String, Value)>,
    index: HashMap<String, usize>,
}

impl Table {
    pub fn new() -> Table {
        Table::default()
    }
    pub fn from_pairs(pairs: Vec<(String, Value)>) -> Table {
        let mut t = Table::new();
        for (k, v) in pairs {
            t.insert(k, v);
        }
        t
    }
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.index.get(key).map(|&i| &self.pairs[i].1)
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        let i = *self.index.get(key)?;
        Some(&mut self.pairs[i].1)
    }
    pub fn contains_key(&self, key: &str) -> bool {
        self.index.contains_key(key)
    }
    /// Sets a key: in its place where it is there, else at the end.
    pub fn insert(&mut self, key: impl Into<String>, value: Value) {
        let key = key.into();
        if let Some(&i) = self.index.get(&key) {
            self.pairs[i].1 = value;
        } else {
            self.index.insert(key.clone(), self.pairs.len());
            self.pairs.push((key, value));
        }
    }
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let i = self.index.remove(key)?;
        let (_, v) = self.pairs.remove(i);
        for j in self.index.values_mut() {
            if *j > i {
                *j -= 1;
            }
        }
        Some(v)
    }
    pub fn len(&self) -> usize {
        self.pairs.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.pairs.iter().map(|(k, _)| k.as_str())
    }
    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.pairs.iter().map(|(_, v)| v)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.pairs.iter().map(|(k, v)| (k.as_str(), v))
    }
    pub fn first_key(&self) -> Option<&str> {
        self.pairs.first().map(|(k, _)| k.as_str())
    }
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_table(&self) -> Option<&Table> {
        match self {
            Value::Table(t) => Some(t),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&Vec<Value>> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    /// A whole number that is not a bool (Python's `type(v) is int`).
    pub fn as_int(&self) -> Option<i128> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }
    /// A number as Python sees one: an int, a float or a bool.
    pub fn num(&self) -> Option<Num> {
        match self {
            Value::Int(i) => Some(Num::Int(*i)),
            Value::Float(f) => Some(Num::Float(*f)),
            Value::Bool(b) => Some(Num::Bool(*b)),
            _ => None,
        }
    }
    pub fn is_table(&self) -> bool {
        matches!(self, Value::Table(_))
    }
    /// An array that is not empty and holds only tables (an array of tables, as the writer sees one).
    pub fn is_table_array(&self) -> bool {
        matches!(self, Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_table))
    }
    /// A list of strings, or None.
    pub fn str_list(&self) -> Option<Vec<String>> {
        let a = self.as_array()?;
        a.iter().map(|x| x.as_str().map(str::to_string)).collect()
    }
}

impl From<Num> for Value {
    fn from(n: Num) -> Value {
        match n {
            Num::Int(i) => Value::Int(i),
            Num::Float(f) => Value::Float(f),
            Num::Bool(b) => Value::Bool(b),
        }
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::Str(s.to_string())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::Str(s)
    }
}

/// Equality as Python's `==` gives it: 1 == 1.0 == True, tables equal whatever their order.
pub fn py_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Datetime(x), Value::Datetime(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q)),
        (Value::Table(x), Value::Table(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| py_eq(v, w)))
        }
        _ => match (a.num(), b.num()) {
            (Some(x), Some(y)) => x.py_cmp(y) == Some(Ordering::Equal),
            _ => false,
        },
    }
}

/// Equality as Python's `repr` of both gives it: types count (1 and 1.0 and True differ), tables in their order.
pub fn repr_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Float(x), Value::Float(y)) => x.to_bits() == y.to_bits() || x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Datetime(x), Value::Datetime(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| repr_eq(p, q)),
        (Value::Table(x), Value::Table(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|((k, v), (l, w))| k == l && repr_eq(v, w))
        }
        _ => false,
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        repr_eq(self, other)
    }
}

impl PartialEq for Table {
    fn eq(&self, other: &Table) -> bool {
        self.len() == other.len() && self.iter().zip(other.iter()).all(|((k, v), (l, w))| k == l && repr_eq(v, w))
    }
}

/// A number as Python has them: an int (of any size the format needs), a float or a bool.
#[derive(Clone, Copy, Debug)]
pub enum Num {
    Int(i128),
    Float(f64),
    Bool(bool),
}

/// The order of an integer and a float, exactly, as Python compares them; None where the float is NaN.
fn cmp_int_float(i: i128, f: f64) -> Option<Ordering> {
    if f.is_nan() {
        return None;
    }
    if f == f64::INFINITY {
        return Some(Ordering::Less);
    }
    if f == f64::NEG_INFINITY {
        return Some(Ordering::Greater);
    }
    // Every finite f64 below 2^127 in size has an exact floor that fits an i128.
    if f >= 1.7e38 {
        return Some(Ordering::Less);
    }
    if f <= -1.7e38 {
        return Some(Ordering::Greater);
    }
    let fl = f.floor();
    let fi = fl as i128;
    match i.cmp(&fi) {
        Ordering::Equal => {
            if f > fl {
                Some(Ordering::Less)
            } else {
                Some(Ordering::Equal)
            }
        }
        o => Some(o),
    }
}

impl Num {
    pub fn is_bool(self) -> bool {
        matches!(self, Num::Bool(_))
    }
    /// The number as an integer where it is one: ints and bools.
    pub fn int(self) -> Option<i128> {
        match self {
            Num::Int(i) => Some(i),
            Num::Bool(b) => Some(i128::from(b)),
            Num::Float(_) => None,
        }
    }
    pub fn as_f64(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Float(f) => f,
            Num::Bool(b) => f64::from(u8::from(b)),
        }
    }
    pub fn is_nan(self) -> bool {
        matches!(self, Num::Float(f) if f.is_nan())
    }
    /// Python's comparison of two numbers; None where one is NaN.
    pub fn py_cmp(self, other: Num) -> Option<Ordering> {
        match (self, other) {
            (Num::Float(a), Num::Float(b)) => a.partial_cmp(&b),
            (Num::Float(a), b) => cmp_int_float(b.int().expect("an int"), a).map(Ordering::reverse),
            (a, Num::Float(b)) => cmp_int_float(a.int().expect("an int"), b),
            (a, b) => Some(a.int().expect("an int").cmp(&b.int().expect("an int"))),
        }
    }
    pub fn lt(self, o: Num) -> bool {
        self.py_cmp(o) == Some(Ordering::Less)
    }
    pub fn gt(self, o: Num) -> bool {
        self.py_cmp(o) == Some(Ordering::Greater)
    }
    pub fn le(self, o: Num) -> bool {
        matches!(self.py_cmp(o), Some(Ordering::Less | Ordering::Equal))
    }
    pub fn ge(self, o: Num) -> bool {
        matches!(self.py_cmp(o), Some(Ordering::Greater | Ordering::Equal))
    }
    pub fn same(self, o: Num) -> bool {
        self.py_cmp(o) == Some(Ordering::Equal)
    }
}

/// A float as Python's `repr` writes it.
pub fn float_repr(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    // The shortest digits that read back as f, from Rust's scientific form: d.ddddde<exp>.
    let sci = format!("{:e}", f);
    let (mant, exp) = sci.split_once('e').expect("scientific form");
    let exp: i32 = exp.parse().expect("an exponent");
    let negative = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let sign = if negative { "-" } else { "" };
    if (-4..16).contains(&exp) {
        let n = digits.len() as i32;
        let body = if exp >= 0 {
            if n <= exp + 1 {
                format!("{}{}.0", digits, "0".repeat((exp + 1 - n) as usize))
            } else {
                format!("{}.{}", &digits[..(exp + 1) as usize], &digits[(exp + 1) as usize..])
            }
        } else {
            format!("0.{}{}", "0".repeat((-exp - 1) as usize), digits)
        };
        format!("{}{}", sign, body)
    } else {
        let m = if digits.len() > 1 { format!("{}.{}", &digits[..1], &digits[1..]) } else { digits.clone() };
        format!("{}{}e{}{:02}", sign, m, if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Num::Int(i) => write!(f, "{}", i),
            Num::Float(x) => write!(f, "{}", float_repr(*x)),
            Num::Bool(b) => write!(f, "{}", if *b { "True" } else { "False" }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_as_python_writes_them() {
        for (f, s) in [
            (1.5, "1.5"),
            (4.0, "4.0"),
            (1e16, "1e+16"),
            (1.25e-5, "1.25e-05"),
            (0.0001, "0.0001"),
            (123456789012345.0, "123456789012345.0"),
            (-2.5e300, "-2.5e+300"),
            (0.1, "0.1"),
        ] {
            assert_eq!(float_repr(f), s);
        }
    }

    #[test]
    fn numbers_compare_as_in_python() {
        assert!(Num::Int(1).same(Num::Float(1.0)));
        assert!(Num::Int(1).lt(Num::Float(1.5)));
        assert!(Num::Int((1 << 63) + 1).gt(Num::Float((1u64 << 63) as f64)));
        assert!(Num::Bool(true).same(Num::Int(1)));
        assert!(!Num::Int(0).same(Num::Float(f64::NAN)));
    }
}
