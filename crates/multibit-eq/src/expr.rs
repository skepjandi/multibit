//! The expression language embedded in configuration files (`Eval:`, `If:`, `` `inline` ``).
//!
//! Types: bool, int, float, string, matrix. Operators by increasing precedence:
//! assignment, `?:`, `or`/`xor`, `and`, `|`, `&`, `== !=`, `< > <= >=`, `<< >>`, `+ - ||`,
//! `* /`, unary `- + not`, `^`, postfix `[i]`. `;` sequences expressions.

use regex::Regex;
use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Matrix(Vec<Value>),
}

impl Value {
    fn type_name(&self) -> &'static str {
        match self {
            Value::Bool(_) => "b",
            Value::Int(_) => "i",
            Value::Float(_) => "f",
            Value::Str(_) => "s",
            Value::Matrix(_) => "m",
        }
    }

    pub fn truthy(&self) -> Result<bool, ExprError> {
        match self {
            Value::Bool(b) => Ok(*b),
            Value::Int(i) => Ok(*i != 0),
            Value::Float(f) => Ok(*f != 0.0),
            other => Err(err(format!(
                "cannot convert type '{}' to boolean",
                other.type_name()
            ))),
        }
    }

    fn number(&self) -> Result<f64, ExprError> {
        match self {
            Value::Bool(b) => Ok(f64::from(u8::from(*b))),
            Value::Int(i) => Ok(*i as f64),
            Value::Float(f) => Ok(*f),
            other => Err(err(format!(
                "expected a number, got type '{}'",
                other.type_name()
            ))),
        }
    }

    fn integer(&self) -> Result<i64, ExprError> {
        match self {
            Value::Bool(b) => Ok(i64::from(*b)),
            Value::Int(i) => Ok(*i),
            Value::Float(f) if f.fract() == 0.0 => Ok(*f as i64),
            other => Err(err(format!(
                "expected an integer, got type '{}'",
                other.type_name()
            ))),
        }
    }

    fn string(&self) -> Result<&str, ExprError> {
        match self {
            Value::Str(s) => Ok(s),
            other => Err(err(format!(
                "expected a string, got type '{}'",
                other.type_name()
            ))),
        }
    }
}

/// Text form used when a value is embedded in a command line: integral floats print without a
/// decimal point so `sampleRate / 2` can feed `Fc`.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(i) => write!(f, "{i}"),
            Value::Float(v) => {
                if v.is_finite() && v.fract() == 0.0 && v.abs() < 1e15 {
                    write!(f, "{}", *v as i64)
                } else {
                    write!(f, "{v}")
                }
            }
            Value::Str(s) => write!(f, "{s}"),
            Value::Matrix(items) => {
                f.write_str("{")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, "{item}")?;
                }
                f.write_str("}")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct ExprError(pub String);

fn err(message: impl Into<String>) -> ExprError {
    ExprError(message.into())
}

/// Registry access for `readRegString` / `readRegDWORD`. Reads are recorded so the host can
/// reload the configuration when a watched value changes.
pub trait Registry {
    fn read_string(&self, key: &str, value: &str) -> Result<String, ExprError>;
    fn read_dword(&self, key: &str, value: &str) -> Result<i64, ExprError>;
}

/// The registry of an OS without one: both functions report an error the user can read.
pub struct NoRegistry;

impl Registry for NoRegistry {
    fn read_string(&self, _: &str, _: &str) -> Result<String, ExprError> {
        Err(err("readRegString is only available on Windows"))
    }
    fn read_dword(&self, _: &str, _: &str) -> Result<i64, ExprError> {
        Err(err("readRegDWORD is only available on Windows"))
    }
}

/// Variables and constants visible to expressions.
pub struct Scope<'a> {
    constants: HashMap<String, Value>,
    variables: HashMap<String, Value>,
    registry: &'a dyn Registry,
}

impl<'a> Scope<'a> {
    pub fn new(registry: &'a dyn Registry) -> Self {
        let mut constants = HashMap::new();
        constants.insert("e".into(), Value::Float(std::f64::consts::E));
        constants.insert("pi".into(), Value::Float(std::f64::consts::PI));
        Self {
            constants,
            variables: HashMap::new(),
            registry,
        }
    }

    /// Constants cannot be reassigned by `Eval`.
    pub fn set_constant(&mut self, name: &str, value: Value) {
        self.constants.insert(name.to_string(), value);
    }

    pub fn variable(&self, name: &str) -> Option<&Value> {
        self.variables.get(name)
    }

    /// Evaluate `source`; the result is the value of the last `;`-separated expression.
    pub fn eval(&mut self, source: &str) -> Result<Value, ExprError> {
        let tokens = lex(source)?;
        let mut parser = Parser { tokens, pos: 0 };
        let ast = parser.sequence()?;
        if parser.pos != parser.tokens.len() {
            return Err(err(format!(
                "unexpected '{}' in expression",
                parser.tokens[parser.pos]
            )));
        }
        self.run(&ast)
    }

    fn run(&mut self, node: &Node) -> Result<Value, ExprError> {
        match node {
            Node::Lit(v) => Ok(v.clone()),
            Node::Var(name) => self
                .variables
                .get(name)
                .or_else(|| self.constants.get(name))
                .cloned()
                .ok_or_else(|| err(format!("undefined variable '{name}'"))),
            Node::Seq(items) => {
                let mut last = Value::Bool(false);
                for item in items {
                    last = self.run(item)?;
                }
                Ok(last)
            }
            Node::Assign(name, op, rhs) => {
                if self.constants.contains_key(name) {
                    return Err(err(format!("cannot assign to constant '{name}'")));
                }
                let rhs = self.run(rhs)?;
                let value = match op {
                    None => rhs,
                    Some(op) => {
                        let current = self
                            .variables
                            .get(name)
                            .cloned()
                            .ok_or_else(|| err(format!("undefined variable '{name}'")))?;
                        binary(*op, &current, &rhs)?
                    }
                };
                self.variables.insert(name.clone(), value.clone());
                Ok(value)
            }
            Node::Ternary(cond, a, b) => {
                if self.run(cond)?.truthy()? {
                    self.run(a)
                } else {
                    self.run(b)
                }
            }
            Node::Unary(op, inner) => unary(*op, &self.run(inner)?),
            Node::Cast(kind, inner) => cast(*kind, &self.run(inner)?),
            Node::Binary(Op::And, a, b) => {
                let left = self.run(a)?.truthy()?;
                Ok(Value::Bool(left && self.run(b)?.truthy()?))
            }
            Node::Binary(Op::Or, a, b) => {
                let left = self.run(a)?;
                if matches!(left, Value::Str(_)) {
                    return binary(Op::Or, &left, &self.run(b)?);
                }
                if left.truthy()? {
                    return Ok(Value::Bool(true));
                }
                let right = self.run(b)?;
                if matches!(right, Value::Str(_)) {
                    return binary(Op::Or, &left, &right);
                }
                Ok(Value::Bool(right.truthy()?))
            }
            Node::Binary(op, a, b) => binary(*op, &self.run(a)?, &self.run(b)?),
            Node::Index(base, index) => {
                let base = self.run(base)?;
                let index = self.run(index)?.integer()?;
                match base {
                    Value::Matrix(items) => usize::try_from(index)
                        .ok()
                        .and_then(|i| items.get(i).cloned())
                        .ok_or_else(|| err(format!("index {index} is out of range"))),
                    other => Err(err(format!("cannot index type '{}'", other.type_name()))),
                }
            }
            Node::Array(items) => items
                .iter()
                .map(|n| self.run(n))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Matrix),
            Node::Call(name, args) => {
                let args = args
                    .iter()
                    .map(|n| self.run(n))
                    .collect::<Result<Vec<_>, _>>()?;
                self.call(name, &args)
            }
        }
    }

    fn call(&self, name: &str, args: &[Value]) -> Result<Value, ExprError> {
        let one = |args: &[Value]| -> Result<f64, ExprError> {
            match args {
                [a] => a.number(),
                _ => Err(err(format!("{name} expects 1 argument"))),
            }
        };
        let float =
            |f: fn(f64) -> f64| -> Result<Value, ExprError> { Ok(Value::Float(f(one(args)?))) };
        match name {
            "abs" => match args {
                [Value::Int(i)] => Ok(Value::Int(i.abs())),
                _ => float(f64::abs),
            },
            "sin" => float(f64::sin),
            "cos" => float(f64::cos),
            "tan" => float(f64::tan),
            "sinh" => float(f64::sinh),
            "cosh" => float(f64::cosh),
            "tanh" => float(f64::tanh),
            "ln" | "log" => float(f64::ln),
            "log10" => float(f64::log10),
            "exp" => float(f64::exp),
            "sqrt" => float(f64::sqrt),
            "min" | "max" | "sum" => aggregate(name, args),
            "str2dbl" => match args {
                [s] => s
                    .string()?
                    .trim()
                    .parse::<f64>()
                    .map(Value::Float)
                    .map_err(|_| err(format!("cannot convert \"{}\" to a number", s))),
                _ => Err(err("str2dbl expects 1 argument")),
            },
            "strlen" => match args {
                [s] => Ok(Value::Int(s.string()?.chars().count() as i64)),
                _ => Err(err("strlen expects 1 argument")),
            },
            "tolower" => match args {
                [s] => Ok(Value::Str(s.string()?.to_lowercase())),
                _ => Err(err("tolower expects 1 argument")),
            },
            "toupper" => match args {
                [s] => Ok(Value::Str(s.string()?.to_uppercase())),
                _ => Err(err("toupper expects 1 argument")),
            },
            "sizeof" => match args {
                [Value::Matrix(items)] => Ok(Value::Int(items.len() as i64)),
                [Value::Str(s)] => Ok(Value::Int(s.chars().count() as i64)),
                _ => Err(err("sizeof expects a matrix")),
            },
            "regexSearch" => match args {
                [pattern, text] => regex_search(pattern.string()?, text.string()?),
                _ => Err(err("regexSearch expects 2 arguments")),
            },
            "regexReplace" => match args {
                [pattern, text, with] => {
                    let re = compile(pattern.string()?)?;
                    Ok(Value::Str(
                        re.replace_all(text.string()?, with.string()?).into_owned(),
                    ))
                }
                _ => Err(err("regexReplace expects 3 arguments")),
            },
            "readRegString" => match args {
                [key, value] => self
                    .registry
                    .read_string(key.string()?, value.string()?)
                    .map(Value::Str),
                _ => Err(err("readRegString expects 2 arguments")),
            },
            "readRegDWORD" => match args {
                [key, value] => self
                    .registry
                    .read_dword(key.string()?, value.string()?)
                    .map(Value::Int),
                _ => Err(err("readRegDWORD expects 2 arguments")),
            },
            other => Err(err(format!("unknown function '{other}'"))),
        }
    }
}

fn compile(pattern: &str) -> Result<Regex, ExprError> {
    Regex::new(pattern).map_err(|e| err(format!("invalid regular expression: {e}")))
}

fn regex_search(pattern: &str, text: &str) -> Result<Value, ExprError> {
    let re = compile(pattern)?;
    Ok(Value::Matrix(match re.captures(text) {
        None => Vec::new(),
        Some(caps) => caps
            .iter()
            .map(|m| Value::Str(m.map_or(String::new(), |m| m.as_str().to_string())))
            .collect(),
    }))
}

fn aggregate(name: &str, args: &[Value]) -> Result<Value, ExprError> {
    let mut numbers = Vec::new();
    for arg in args {
        match arg {
            Value::Matrix(items) => {
                for item in items {
                    numbers.push(item.clone());
                }
            }
            other => numbers.push(other.clone()),
        }
    }
    if numbers.is_empty() {
        return Err(err(format!("{name} expects at least 1 argument")));
    }
    let all_int = numbers.iter().all(|v| matches!(v, Value::Int(_)));
    let floats = numbers
        .iter()
        .map(Value::number)
        .collect::<Result<Vec<_>, _>>()?;
    let result = match name {
        "min" => floats.iter().copied().fold(f64::INFINITY, f64::min),
        "max" => floats.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        _ => floats.iter().sum(),
    };
    Ok(if all_int {
        Value::Int(result as i64)
    } else {
        Value::Float(result)
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    And,
    Or,
    Xor,
    BitAnd,
    BitOr,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    Concat,
    Not,
    Neg,
    Plus,
}

fn unary(op: Op, v: &Value) -> Result<Value, ExprError> {
    match op {
        Op::Neg => match v {
            Value::Int(i) => Ok(Value::Int(-i)),
            other => Ok(Value::Float(-other.number()?)),
        },
        Op::Plus => match v {
            Value::Int(_) | Value::Float(_) => Ok(v.clone()),
            other => Ok(Value::Float(other.number()?)),
        },
        _ => Ok(Value::Bool(!v.truthy()?)),
    }
}

fn cast(kind: Cast, v: &Value) -> Result<Value, ExprError> {
    match (kind, v) {
        (Cast::Float, Value::Int(_) | Value::Float(_) | Value::Bool(_)) => {
            Ok(Value::Float(v.number()?))
        }
        (Cast::Int, Value::Int(_) | Value::Float(_) | Value::Bool(_)) => {
            Ok(Value::Int(v.number()?.trunc() as i64))
        }
        _ => Err(err(format!("cannot convert type '{}'", v.type_name()))),
    }
}

fn binary(op: Op, a: &Value, b: &Value) -> Result<Value, ExprError> {
    let is_str = matches!(a, Value::Str(_)) || matches!(b, Value::Str(_));
    match op {
        Op::Concat => Ok(Value::Str(format!("{a}{b}"))),
        Op::Or if is_str => Ok(Value::Str(format!("{a}{b}"))),
        Op::Add if is_str => Ok(Value::Str(format!("{a}{b}"))),
        Op::Eq | Op::Ne => {
            let equal = match (a, b) {
                (Value::Str(x), Value::Str(y)) => x == y,
                (Value::Matrix(x), Value::Matrix(y)) => x == y,
                (Value::Str(_), _)
                | (_, Value::Str(_))
                | (Value::Matrix(_), _)
                | (_, Value::Matrix(_)) => {
                    return Err(err(format!(
                        "cannot compare types '{}' and '{}'",
                        a.type_name(),
                        b.type_name()
                    )))
                }
                _ => a.number()? == b.number()?,
            };
            Ok(Value::Bool(equal == (op == Op::Eq)))
        }
        Op::Lt | Op::Gt | Op::Le | Op::Ge => {
            let ordering = match (a, b) {
                (Value::Str(x), Value::Str(y)) => x.cmp(y) as i32 as f64,
                _ => {
                    let (x, y) = (a.number()?, b.number()?);
                    if x < y {
                        -1.0
                    } else if x > y {
                        1.0
                    } else {
                        0.0
                    }
                }
            };
            Ok(Value::Bool(match op {
                Op::Lt => ordering < 0.0,
                Op::Gt => ordering > 0.0,
                Op::Le => ordering <= 0.0,
                _ => ordering >= 0.0,
            }))
        }
        Op::And => Ok(Value::Bool(a.truthy()? && b.truthy()?)),
        Op::Or => Ok(Value::Bool(a.truthy()? || b.truthy()?)),
        Op::Xor => Ok(Value::Bool(a.truthy()? ^ b.truthy()?)),
        Op::BitAnd => Ok(Value::Int(a.integer()? & b.integer()?)),
        Op::BitOr => Ok(Value::Int(a.integer()? | b.integer()?)),
        Op::Shl | Op::Shr => {
            let shift = u32::try_from(b.integer()?)
                .ok()
                .filter(|s| *s < 64)
                .ok_or_else(|| err("shift amount must be between 0 and 63"))?;
            let x = a.integer()?;
            Ok(Value::Int(if op == Op::Shl {
                x << shift
            } else {
                x >> shift
            }))
        }
        Op::Add | Op::Sub | Op::Mul => match (a, b) {
            (Value::Int(x), Value::Int(y)) => {
                let result = match op {
                    Op::Add => x.checked_add(*y),
                    Op::Sub => x.checked_sub(*y),
                    _ => x.checked_mul(*y),
                };
                result
                    .map(Value::Int)
                    .ok_or_else(|| err("integer overflow"))
            }
            _ => {
                let (x, y) = (a.number()?, b.number()?);
                Ok(Value::Float(match op {
                    Op::Add => x + y,
                    Op::Sub => x - y,
                    _ => x * y,
                }))
            }
        },
        Op::Div => {
            let (x, y) = (a.number()?, b.number()?);
            if y == 0.0 {
                return Err(err("division by zero"));
            }
            Ok(Value::Float(x / y))
        }
        Op::Pow => Ok(Value::Float(a.number()?.powf(b.number()?))),
        Op::Not | Op::Neg | Op::Plus => Err(err("not a binary operator")),
    }
}

#[derive(Debug, Clone, Copy)]
enum Cast {
    Float,
    Int,
}

#[derive(Debug)]
enum Node {
    Lit(Value),
    Var(String),
    Seq(Vec<Node>),
    Assign(String, Option<Op>, Box<Node>),
    Ternary(Box<Node>, Box<Node>, Box<Node>),
    Unary(Op, Box<Node>),
    Cast(Cast, Box<Node>),
    Binary(Op, Box<Node>, Box<Node>),
    Index(Box<Node>, Box<Node>),
    Array(Vec<Node>),
    Call(String, Vec<Node>),
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Num(Value),
    Str(String),
    Ident(String),
    Sym(&'static str),
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Token::Num(v) => write!(f, "{v}"),
            Token::Str(s) => write!(f, "\"{s}\""),
            Token::Ident(s) => write!(f, "{s}"),
            Token::Sym(s) => write!(f, "{s}"),
        }
    }
}

const SYMBOLS: [&str; 33] = [
    "<<", ">>", "==", "!=", "<=", ">=", "+=", "-=", "*=", "/=", "||", "//", "+", "-", "*", "/",
    "^", "=", "<", ">", "&", "|", "?", ":", ";", ",", "(", ")", "[", "]", "{", "}", "!",
];

fn lex(source: &str) -> Result<Vec<Token>, ExprError> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '"' {
            let mut text = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err(err("unterminated string")),
                    Some('"') => break,
                    Some('\\') => {
                        i += 1;
                        text.push(*chars.get(i).ok_or_else(|| err("unterminated string"))?);
                    }
                    Some(c) => text.push(*c),
                }
                i += 1;
            }
            i += 1;
            tokens.push(Token::Str(text));
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            let start = i;
            let mut is_float = false;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                is_float |= chars[i] == '.';
                i += 1;
            }
            if matches!(chars.get(i), Some('e' | 'E')) {
                let mut j = i + 1;
                if matches!(chars.get(j), Some('+' | '-')) {
                    j += 1;
                }
                if chars.get(j).is_some_and(char::is_ascii_digit) {
                    while chars.get(j).is_some_and(char::is_ascii_digit) {
                        j += 1;
                    }
                    is_float = true;
                    i = j;
                }
            }
            let text: String = chars[start..i].iter().collect();
            let value = if is_float {
                text.parse::<f64>().map(Value::Float).ok()
            } else {
                text.parse::<i64>().map(Value::Int).ok()
            };
            tokens.push(Token::Num(
                value.ok_or_else(|| err(format!("invalid number '{text}'")))?,
            ));
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            tokens.push(Token::Ident(chars[start..i].iter().collect()));
        } else {
            let rest: String = chars[i..chars.len().min(i + 2)].iter().collect();
            let symbol = SYMBOLS
                .iter()
                .find(|s| rest.starts_with(**s))
                .ok_or_else(|| err(format!("unexpected character '{c}'")))?;
            i += symbol.chars().count();
            tokens.push(Token::Sym(symbol));
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn peek_at(&self, offset: usize) -> Option<&Token> {
        self.tokens.get(self.pos + offset)
    }

    fn eat_sym(&mut self, sym: &str) -> bool {
        if matches!(self.peek(), Some(Token::Sym(s)) if *s == sym) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect_sym(&mut self, sym: &str) -> Result<(), ExprError> {
        if self.eat_sym(sym) {
            Ok(())
        } else {
            Err(err(format!("expected '{sym}'")))
        }
    }

    fn sequence(&mut self) -> Result<Node, ExprError> {
        let mut items = vec![self.assignment()?];
        while self.eat_sym(";") {
            if self.peek().is_none() {
                break;
            }
            items.push(self.assignment()?);
        }
        Ok(if items.len() == 1 {
            items.remove(0)
        } else {
            Node::Seq(items)
        })
    }

    fn assignment(&mut self) -> Result<Node, ExprError> {
        if let (Some(Token::Ident(name)), Some(Token::Sym(sym))) = (self.peek(), self.peek_at(1)) {
            let op = match *sym {
                "=" => Some(None),
                "+=" => Some(Some(Op::Add)),
                "-=" => Some(Some(Op::Sub)),
                "*=" => Some(Some(Op::Mul)),
                "/=" => Some(Some(Op::Div)),
                _ => None,
            };
            if let Some(op) = op {
                let name = name.clone();
                self.pos += 2;
                return Ok(Node::Assign(name, op, Box::new(self.assignment()?)));
            }
        }
        self.ternary()
    }

    fn ternary(&mut self) -> Result<Node, ExprError> {
        let cond = self.binary(0)?;
        if self.eat_sym("?") {
            let a = self.assignment()?;
            self.expect_sym(":")?;
            let b = self.assignment()?;
            return Ok(Node::Ternary(Box::new(cond), Box::new(a), Box::new(b)));
        }
        Ok(cond)
    }

    /// Operators per precedence level, lowest first.
    fn level(&self, level: usize) -> Option<Op> {
        let token = self.peek()?;
        let word = |w: &str| matches!(token, Token::Ident(i) if i == w);
        let sym = |s: &str| matches!(token, Token::Sym(x) if *x == s);
        match level {
            0 if word("or") => Some(Op::Or),
            0 if word("xor") => Some(Op::Xor),
            1 if word("and") => Some(Op::And),
            2 if sym("|") => Some(Op::BitOr),
            3 if sym("&") => Some(Op::BitAnd),
            4 if sym("==") => Some(Op::Eq),
            4 if sym("!=") => Some(Op::Ne),
            5 if sym("<") => Some(Op::Lt),
            5 if sym(">") => Some(Op::Gt),
            5 if sym("<=") => Some(Op::Le),
            5 if sym(">=") => Some(Op::Ge),
            6 if sym("<<") => Some(Op::Shl),
            6 if sym(">>") => Some(Op::Shr),
            7 if sym("+") => Some(Op::Add),
            7 if sym("-") => Some(Op::Sub),
            7 if sym("||") || sym("//") => Some(Op::Concat),
            8 if sym("*") => Some(Op::Mul),
            8 if sym("/") => Some(Op::Div),
            _ => None,
        }
    }

    fn binary(&mut self, level: usize) -> Result<Node, ExprError> {
        if level > 8 {
            return self.unary();
        }
        let mut left = self.binary(level + 1)?;
        while let Some(op) = self.level(level) {
            self.pos += 1;
            let right = self.binary(level + 1)?;
            left = Node::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Node, ExprError> {
        if self.eat_sym("-") {
            return Ok(Node::Unary(Op::Neg, Box::new(self.unary()?)));
        }
        if self.eat_sym("+") {
            return Ok(Node::Unary(Op::Plus, Box::new(self.unary()?)));
        }
        if self.eat_sym("!")
            || matches!(self.peek(), Some(Token::Ident(w)) if w == "not") && {
                self.pos += 1;
                true
            }
        {
            return Ok(Node::Unary(Op::Not, Box::new(self.unary()?)));
        }
        if let (Some(Token::Sym("(")), Some(Token::Ident(kind)), Some(Token::Sym(")"))) =
            (self.peek(), self.peek_at(1), self.peek_at(2))
        {
            let cast = match kind.as_str() {
                "float" => Some(Cast::Float),
                "int" => Some(Cast::Int),
                _ => None,
            };
            if let Some(cast) = cast {
                self.pos += 3;
                return Ok(Node::Cast(cast, Box::new(self.unary()?)));
            }
        }
        self.power()
    }

    fn power(&mut self) -> Result<Node, ExprError> {
        let base = self.postfix()?;
        if self.eat_sym("^") {
            let exponent = self.unary()?;
            return Ok(Node::Binary(Op::Pow, Box::new(base), Box::new(exponent)));
        }
        Ok(base)
    }

    fn postfix(&mut self) -> Result<Node, ExprError> {
        let mut node = self.primary()?;
        while self.eat_sym("[") {
            let index = self.assignment()?;
            self.expect_sym("]")?;
            node = Node::Index(Box::new(node), Box::new(index));
        }
        Ok(node)
    }

    fn primary(&mut self) -> Result<Node, ExprError> {
        let token = self
            .peek()
            .cloned()
            .ok_or_else(|| err("unexpected end of expression"))?;
        self.pos += 1;
        match token {
            Token::Num(v) => Ok(Node::Lit(v)),
            Token::Str(s) => Ok(Node::Lit(Value::Str(s))),
            Token::Ident(name) => match name.as_str() {
                "true" => Ok(Node::Lit(Value::Bool(true))),
                "false" => Ok(Node::Lit(Value::Bool(false))),
                _ if self.eat_sym("(") => {
                    let args = self.arguments(")")?;
                    Ok(Node::Call(name, args))
                }
                _ => Ok(Node::Var(name)),
            },
            Token::Sym("(") => {
                let inner = self.sequence()?;
                self.expect_sym(")")?;
                Ok(inner)
            }
            Token::Sym("{") => Ok(Node::Array(self.arguments("}")?)),
            other => Err(err(format!("unexpected '{other}' in expression"))),
        }
    }

    fn arguments(&mut self, close: &str) -> Result<Vec<Node>, ExprError> {
        let mut items = Vec::new();
        if self.eat_sym(close) {
            return Ok(items);
        }
        loop {
            items.push(self.assignment()?);
            if self.eat_sym(",") {
                continue;
            }
            self.expect_sym(close)?;
            return Ok(items);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(source: &str) -> Result<Value, ExprError> {
        Scope::new(&NoRegistry).eval(source)
    }

    fn text(source: &str) -> String {
        eval(source).map_or_else(|e| format!("error: {e}"), |v| v.to_string())
    }

    #[test]
    fn reference_examples() {
        assert_eq!(
            text("a=0; b=pi; a > b ? \"a is larger\" : \"b is larger\""),
            "b is larger"
        );
        assert_eq!(text("a=0; sin(a)^2 + cos(a)^2 == 1"), "true");
        assert_eq!(
            text("a=regexSearch(\"High Definition .*\", \"High Definition Audio\"); sizeof(a) > 0 ? \"found\" : \"not found\""),
            "found"
        );
        assert_eq!(
            text("linGain = 0.5; 20*log10(linGain)"),
            "-6.020599913279624"
        );
    }

    #[test]
    fn precedence_and_power() {
        assert_eq!(text("2 + 3 * 4"), "14");
        assert_eq!(text("-2^2"), "-4");
        assert_eq!(text("2^3^2"), "512");
        assert_eq!(text("1 << 4 | 1"), "17");
        assert_eq!(text("1 + 2 == 3 and not false"), "true");
        assert_eq!(text("true xor true"), "false");
    }

    #[test]
    fn assignment_operators_and_arrays() {
        assert_eq!(text("a=4; a*=2; a-=1; a"), "7");
        assert_eq!(text("m={10,20,30}; m[1] + sizeof(m)"), "23");
        assert_eq!(text("sum({1,2,3}) + max(1, 9, 4) + min(5, 2)"), "17");
        assert!(text("m={1}; m[3]").starts_with("error"));
    }

    #[test]
    fn strings_and_casts() {
        assert_eq!(text("\"a\" || 1 || \"b\""), "a1b");
        assert_eq!(text("toupper(\"ab\") + \"c\""), "ABc");
        assert_eq!(text("(int)3.9 + (float)2"), "5");
        assert_eq!(text("regexReplace(\"o+\", \"foo boo\", \"0\")"), "f0 b0");
        assert_eq!(text("strlen(\"héllo\")"), "5");
        assert_eq!(text("str2dbl(\"2.5\") * 2"), "5");
    }

    #[test]
    fn errors_are_reported() {
        assert!(text("1 / 0").starts_with("error"));
        assert!(text("undefinedName").starts_with("error"));
        assert!(text("pi = 3").starts_with("error"));
        assert!(text("readRegString(\"k\", \"v\")").contains("Windows"));
        assert!(text("1 +").starts_with("error"));
        assert!(text("\"x\" < 1").starts_with("error"));
    }

    #[test]
    fn constants_come_from_the_host() {
        let mut scope = Scope::new(&NoRegistry);
        scope.set_constant("sampleRate", Value::Int(48000));
        assert_eq!(scope.eval("sampleRate / 2").unwrap().to_string(), "24000");
    }
}
