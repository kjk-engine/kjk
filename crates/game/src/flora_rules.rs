//! The placement rules of an area's flora file (`flora`): small
//! expressions over a tuft's measures, such as
//! `max(0.7 * wet, 0.9 * shade) * group(2, 12, 0.5)`.
//!
//! An expression holds numbers, names, `+ - * /`, brackets and calls. A
//! name is one of the tuft's measures (`MEASURES`) or a value the file
//! defined before it (`vars`). The calls are:
//! - `smooth(a, b, x)`: 0 below `a`, 1 above `b`, a smooth step between
//!   (`a` may be above `b`, for a step down).
//! - `distance_xy(x, y)`: horizontal distance in metres to a game-space point.
//! - `drift(scale, seed)`: a smooth noise from 0 to 1 over the ground,
//!   `scale` metres to a wave.
//! - `group(seed, scale, share)`: 1 where `drift(scale, seed)` lies in its
//!   top `share`, with an edge of 0.12 of the noise's range.
//! - `step(edge, x)`: 0 below `edge`, 1 from it on.
//! - `min(a, b, ...)`, `max(a, b, ...)`, `clamp(x, low, high)`.

use bevy::math::{Vec2, Vec3};

/// The measures every expression can read, in the order `Measures` holds
/// them. `trunk` is the metres to the nearest foot of a trunk that a
/// generator made (`grass_blades::Fields::trunk`), 12 where there is none.
pub const MEASURES: [&str; 10] = [
    "water", "obstacle", "path", "up", "light", "walk", "gate", "track", "across", "trunk",
];

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Number(f32),
    /// A measure (`MEASURES`), or a value defined before, by its slot.
    Slot(usize),
    Add(Box<Node>, Box<Node>),
    Sub(Box<Node>, Box<Node>),
    Mul(Box<Node>, Box<Node>),
    Div(Box<Node>, Box<Node>),
    Neg(Box<Node>),
    Call(Call, Vec<Node>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Call {
    Smooth,
    DistanceXY,
    Drift,
    Group,
    Step,
    Min,
    Max,
    Clamp,
}

/// A parsed expression.
#[derive(Clone, Debug, PartialEq)]
pub struct Expr(Node);

/// The names an expression may use: the measures, then the values defined
/// so far.
#[derive(Clone, Debug, Default)]
pub struct Names(Vec<String>);

impl Names {
    pub fn new() -> Names {
        Names::from_measures(&MEASURES)
    }

    /// Names seeded with a custom list of measure names (for example, the
    /// hanging plants' 3D wall and trunk measures).
    pub fn from_measures(measures: &[&str]) -> Names {
        Names(measures.iter().map(|m| (*m).to_string()).collect())
    }

    /// Adds a defined value; its slot is returned.
    pub fn define(&mut self, name: &str) -> usize {
        self.0.push(name.to_string());
        self.0.len() - 1
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether `name` is a measure or a value defined before.
    pub fn knows(&self, name: &str) -> bool {
        self.slot(name).is_some()
    }

    fn slot(&self, name: &str) -> Option<usize> {
        // The latest definition wins.
        self.0.iter().rposition(|n| n == name)
    }
}

impl Expr {
    /// Parses `text` with the names `names` knows.
    pub fn parse(text: &str, names: &Names) -> Result<Expr, String> {
        let tokens = tokens(text)?;
        let mut parser = Parser {
            tokens: &tokens,
            at: 0,
            names,
        };
        let node = parser.sum()?;
        if parser.at != tokens.len() {
            return Err(format!("`{text}`: unexpected `{}`", tokens[parser.at]));
        }
        Ok(Expr(node))
    }

    /// The expression's value, with `slots` holding the measures and the
    /// values defined so far (`Names`'s order).
    pub fn eval(&self, slots: &[f32], at: Vec2) -> f32 {
        eval(&self.0, slots, at)
    }

    /// The expression's value at a 3D point, where `drift` and `group` sample
    /// smooth 3D noise (`drift3`) so vertical walls do not show vertical
    /// stripes.
    pub fn eval_3d(&self, slots: &[f32], at: Vec3) -> f32 {
        eval_3d(&self.0, slots, at)
    }

    /// Whether the expression reads any slot for which `read` is true.
    pub fn reads(&self, read: &dyn Fn(usize) -> bool) -> bool {
        fn walk(node: &Node, read: &dyn Fn(usize) -> bool) -> bool {
            match node {
                Node::Number(_) => false,
                Node::Slot(s) => read(*s),
                Node::Add(a, b) | Node::Sub(a, b) | Node::Mul(a, b) | Node::Div(a, b) => {
                    walk(a, read) || walk(b, read)
                }
                Node::Neg(a) => walk(a, read),
                Node::Call(_, args) => args.iter().any(|arg| walk(arg, read)),
            }
        }
        walk(&self.0, read)
    }
}

fn eval(node: &Node, slots: &[f32], at: Vec2) -> f32 {
    match node {
        Node::Number(n) => *n,
        Node::Slot(s) => slots.get(*s).copied().unwrap_or(0.0),
        Node::Add(a, b) => eval(a, slots, at) + eval(b, slots, at),
        Node::Sub(a, b) => eval(a, slots, at) - eval(b, slots, at),
        Node::Mul(a, b) => eval(a, slots, at) * eval(b, slots, at),
        Node::Div(a, b) => {
            let d = eval(b, slots, at);
            if d == 0.0 {
                0.0
            } else {
                eval(a, slots, at) / d
            }
        }
        Node::Neg(a) => -eval(a, slots, at),
        Node::Call(call, args) => {
            let v = |i: usize| eval(&args[i], slots, at);
            match call {
                Call::Smooth => smooth(v(0), v(1), v(2)),
                Call::DistanceXY => at.distance(Vec2::new(v(0), v(1))),
                Call::Drift => drift(at, v(0), v(1) as u32),
                Call::Group => {
                    let edge = 1.0 - v(2);
                    smooth(edge - 0.06, edge + 0.06, drift(at, v(1), v(0) as u32))
                }
                Call::Step => {
                    if v(1) >= v(0) {
                        1.0
                    } else {
                        0.0
                    }
                }
                Call::Min => (1..args.len()).fold(v(0), |m, i| m.min(v(i))),
                Call::Max => (1..args.len()).fold(v(0), |m, i| m.max(v(i))),
                Call::Clamp => v(0).clamp(v(1), v(2).max(v(1))),
            }
        }
    }
}

/// 0 below `edge0`, 1 above `edge1`, a smooth step between.
pub fn smooth(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `x.floor()`, which is a call into the C library on Windows. The plants'
/// rules ask for hundreds of millions of them in one area.
fn floor(x: f32) -> f32 {
    // Past 2^23 a number has no fraction.
    if x.is_nan() || x.abs() >= 8_388_608.0 {
        return x;
    }
    let whole = x as i32 as f32;
    if whole > x { whole - 1.0 } else { whole }
}

/// A smooth noise from 0 to 1 over the ground, `scale_m` metres to a wave.
pub fn drift(p: Vec2, scale_m: f32, seed: u32) -> f32 {
    let q = p / scale_m;
    let i = Vec2::new(floor(q.x), floor(q.y));
    let f = q - i;
    let corner = |x: f32, y: f32| {
        let h = ((x as i32 as u32).wrapping_mul(0x8da6_b343)
            ^ (y as i32 as u32).wrapping_mul(0xd816_3841)
            ^ seed.wrapping_mul(0xcb1a_b31f))
        .wrapping_mul(0x9e37_79b9);
        (h >> 8) as f32 / (1u32 << 24) as f32
    };
    let s = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let (a, b) = (corner(i.x, i.y), corner(i.x + 1.0, i.y));
    let (c, d) = (corner(i.x, i.y + 1.0), corner(i.x + 1.0, i.y + 1.0));
    let top = a + (b - a) * s.x;
    let bottom = c + (d - c) * s.x;
    top + (bottom - top) * s.y
}

fn eval_3d(node: &Node, slots: &[f32], at: Vec3) -> f32 {
    match node {
        Node::Number(n) => *n,
        Node::Slot(s) => slots.get(*s).copied().unwrap_or(0.0),
        Node::Add(a, b) => eval_3d(a, slots, at) + eval_3d(b, slots, at),
        Node::Sub(a, b) => eval_3d(a, slots, at) - eval_3d(b, slots, at),
        Node::Mul(a, b) => eval_3d(a, slots, at) * eval_3d(b, slots, at),
        Node::Div(a, b) => {
            let d = eval_3d(b, slots, at);
            if d == 0.0 {
                0.0
            } else {
                eval_3d(a, slots, at) / d
            }
        }
        Node::Neg(a) => -eval_3d(a, slots, at),
        Node::Call(call, args) => {
            let v = |i: usize| eval_3d(&args[i], slots, at);
            match call {
                Call::Smooth => smooth(v(0), v(1), v(2)),
                Call::DistanceXY => at.truncate().distance(Vec2::new(v(0), v(1))),
                Call::Drift => drift3(at, v(0), v(1) as u32),
                Call::Group => {
                    let edge = 1.0 - v(2);
                    smooth(edge - 0.06, edge + 0.06, drift3(at, v(1), v(0) as u32))
                }
                Call::Step => {
                    if v(1) >= v(0) {
                        1.0
                    } else {
                        0.0
                    }
                }
                Call::Min => (1..args.len()).fold(v(0), |m, i| m.min(v(i))),
                Call::Max => (1..args.len()).fold(v(0), |m, i| m.max(v(i))),
                Call::Clamp => v(0).clamp(v(1), v(2).max(v(1))),
            }
        }
    }
}

/// A smooth noise from 0 to 1 in 3D space, `scale_m` metres to a wave.
pub fn drift3(p: Vec3, scale_m: f32, seed: u32) -> f32 {
    let scale = scale_m.max(1.0e-4);
    let q = p / scale;
    let (i, f) = (q.floor(), q - q.floor());
    let corner = |x: f32, y: f32, z: f32| {
        let h = ((x as i32 as u32).wrapping_mul(0x8da6_b343)
            ^ (y as i32 as u32).wrapping_mul(0xd816_3841)
            ^ (z as i32 as u32).wrapping_mul(0x517c_c1b7)
            ^ seed.wrapping_mul(0xcb1a_b31f))
        .wrapping_mul(0x9e37_79b9);
        (h >> 8) as f32 / (1u32 << 24) as f32
    };
    let s = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let c000 = corner(i.x, i.y, i.z);
    let c100 = corner(i.x + 1.0, i.y, i.z);
    let c010 = corner(i.x, i.y + 1.0, i.z);
    let c110 = corner(i.x + 1.0, i.y + 1.0, i.z);
    let c001 = corner(i.x, i.y, i.z + 1.0);
    let c101 = corner(i.x + 1.0, i.y, i.z + 1.0);
    let c011 = corner(i.x, i.y + 1.0, i.z + 1.0);
    let c111 = corner(i.x + 1.0, i.y + 1.0, i.z + 1.0);
    let x00 = lerp(c000, c100, s.x);
    let x10 = lerp(c010, c110, s.x);
    let x01 = lerp(c001, c101, s.x);
    let x11 = lerp(c011, c111, s.x);
    lerp(lerp(x00, x10, s.y), lerp(x01, x11, s.y), s.z)
}

fn tokens(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || c == '.' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            out.push(chars[start..i].iter().collect());
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(chars[start..i].iter().collect());
        } else if "+-*/(),".contains(c) {
            out.push(c.to_string());
            i += 1;
        } else {
            return Err(format!("`{text}`: unexpected `{c}`"));
        }
    }
    Ok(out)
}

struct Parser<'a> {
    tokens: &'a [String],
    at: usize,
    names: &'a Names,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.at).map(String::as_str)
    }

    fn take(&mut self, token: &str) -> bool {
        if self.peek() == Some(token) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn sum(&mut self) -> Result<Node, String> {
        let mut left = self.product()?;
        loop {
            if self.take("+") {
                left = Node::Add(Box::new(left), Box::new(self.product()?));
            } else if self.take("-") {
                left = Node::Sub(Box::new(left), Box::new(self.product()?));
            } else {
                return Ok(left);
            }
        }
    }

    fn product(&mut self) -> Result<Node, String> {
        let mut left = self.unary()?;
        loop {
            if self.take("*") {
                left = Node::Mul(Box::new(left), Box::new(self.unary()?));
            } else if self.take("/") {
                left = Node::Div(Box::new(left), Box::new(self.unary()?));
            } else {
                return Ok(left);
            }
        }
    }

    fn unary(&mut self) -> Result<Node, String> {
        if self.take("-") {
            return Ok(Node::Neg(Box::new(self.unary()?)));
        }
        self.atom()
    }

    fn atom(&mut self) -> Result<Node, String> {
        let Some(token) = self.peek().map(str::to_string) else {
            return Err("the expression ends early".into());
        };
        self.at += 1;
        if token == "(" {
            let inner = self.sum()?;
            if !self.take(")") {
                return Err("a `(` is not closed".into());
            }
            return Ok(inner);
        }
        if let Ok(number) = token.parse::<f32>() {
            return Ok(Node::Number(number));
        }
        if self.take("(") {
            let call = match token.as_str() {
                "smooth" => (Call::Smooth, 3..=3),
                "distance_xy" => (Call::DistanceXY, 2..=2),
                "drift" => (Call::Drift, 2..=2),
                "group" => (Call::Group, 3..=3),
                "step" => (Call::Step, 2..=2),
                "min" => (Call::Min, 1..=16),
                "max" => (Call::Max, 1..=16),
                "clamp" => (Call::Clamp, 3..=3),
                other => return Err(format!("no call named `{other}`")),
            };
            let mut args = Vec::new();
            if !self.take(")") {
                loop {
                    args.push(self.sum()?);
                    if self.take(")") {
                        break;
                    }
                    if !self.take(",") {
                        return Err(format!("`{token}(`: a `,` or `)` is missing"));
                    }
                }
            }
            if !call.1.contains(&args.len()) {
                return Err(format!(
                    "`{token}` takes {:?} values, not {}",
                    call.1,
                    args.len()
                ));
            }
            return Ok(Node::Call(call.0, args));
        }
        match self.names.slot(&token) {
            Some(slot) => Ok(Node::Slot(slot)),
            None => Err(format!("no measure or value named `{token}`")),
        }
    }
}

#[cfg(test)]
mod floor_tests {
    #[test]
    fn floor_is_the_one_of_the_standard_library() {
        let mut state = 0x2545_f491_u32;
        for _ in 0..2_000_000 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            for x in [f32::from_bits(state), state as i32 as f32 / 1.0e6, (state % 99) as f32] {
                let (ours, theirs) = (super::floor(x), x.floor());
                assert!(ours == theirs || ours.is_nan() && theirs.is_nan(), "{x}");
            }
        }
    }
}
