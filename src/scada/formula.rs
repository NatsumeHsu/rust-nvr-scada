//! Formulas of variables, such as `({1/2} + {1/3}) / 2`.
//!
//! Everything is a number: true is 1, and anything except 0 counts as true.
use super::valid_point;
use crate::Failure;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pair {
    Or,
    And,
    Ge,
    Le,
    Eq,
    Ne,
    Gt,
    Lt,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}
/// From the weakest to the strongest. A longer sign comes before its beginning.
const LEVELS: [&[(&str, Pair)]; 5] = [
    &[("||", Pair::Or)],
    &[("&&", Pair::And)],
    &[
        (">=", Pair::Ge),
        ("<=", Pair::Le),
        ("==", Pair::Eq),
        ("!=", Pair::Ne),
        ("<>", Pair::Ne),
        ("=", Pair::Eq),
        (">", Pair::Gt),
        ("<", Pair::Lt),
    ],
    &[("+", Pair::Add), ("-", Pair::Sub)],
    &[("*", Pair::Mul), ("/", Pair::Div), ("%", Pair::Rem)],
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Call {
    Min,
    Max,
    Sum,
    Avg,
    Abs,
    Sqrt,
    Round,
    If,
}
/// Each with the smallest and the largest number of arguments.
const CALLS: [(&str, Call, usize, usize); 8] = [
    ("min", Call::Min, 1, 50),
    ("max", Call::Max, 1, 50),
    ("sum", Call::Sum, 1, 50),
    ("avg", Call::Avg, 1, 50),
    ("abs", Call::Abs, 1, 1),
    ("sqrt", Call::Sqrt, 1, 1),
    ("round", Call::Round, 1, 2),
    ("if", Call::If, 3, 3),
];

#[derive(Debug, PartialEq)]
pub enum Formula {
    Number(f64),
    Point(String),
    Not(Box<Formula>),
    Pair(Pair, Box<(Formula, Formula)>),
    Call(Call, Vec<Formula>),
}

const DEPTH: usize = 40;

struct Reader<'a> {
    all: &'a str,
    rest: &'a str,
    depth: usize,
}
impl Reader<'_> {
    fn fault(&self, why: &str) -> Failure {
        let at = self.all.chars().count() - self.rest.trim_start().chars().count();
        format!("公式第 {} 個字{why}", at + 1).into()
    }
    fn take(&mut self, sign: &str) -> bool {
        let found = self.rest.trim_start().strip_prefix(sign);
        if let Some(rest) = found {
            self.rest = rest;
        }
        found.is_some()
    }
    fn level(&mut self, n: usize) -> Result<Formula, Failure> {
        let Some(signs) = LEVELS.get(n) else {
            return self.operand();
        };
        let mut left = self.level(n + 1)?;
        while let Some((_, pair)) = signs.iter().find(|(sign, _)| self.take(sign)) {
            let right = self.level(n + 1)?;
            left = Formula::Pair(*pair, Box::new((left, right)));
        }
        Ok(left)
    }
    fn operand(&mut self) -> Result<Formula, Failure> {
        if self.depth >= DEPTH {
            return Err(self.fault("的括號層數太多"));
        }
        self.depth += 1;
        let found = self.inner();
        self.depth -= 1;
        found
    }
    fn inner(&mut self) -> Result<Formula, Failure> {
        if self.take("-") {
            let zero = Formula::Number(0.);
            return Ok(Formula::Pair(Pair::Sub, Box::new((zero, self.operand()?))));
        }
        if self.take("!") {
            return Ok(Formula::Not(Box::new(self.operand()?)));
        }
        if self.take("(") {
            let found = self.level(0)?;
            return if self.take(")") {
                Ok(found)
            } else {
                Err(self.fault("缺少右括號"))
            };
        }
        if self.take("{") {
            let Some((id, rest)) = self.rest.split_once('}') else {
                return Err(self.fault("缺少 }"));
            };
            if !valid_point(id.trim()) {
                return Err(self.fault("不是點位，請用「插入點位」選取"));
            }
            let found = Formula::Point(id.trim().into());
            self.rest = rest;
            return Ok(found);
        }
        self.rest = self.rest.trim_start();
        let digits = |c: char| c.is_ascii_digit() || c == '.';
        let end = self.rest.find(|c| !digits(c)).unwrap_or(self.rest.len());
        if end > 0 {
            let Ok(number) = self.rest[..end].parse() else {
                return Err(self.fault("不是有效的數字"));
            };
            self.rest = &self.rest[end..];
            return Ok(Formula::Number(number));
        }
        let end = self
            .rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(self.rest.len());
        let name = self.rest[..end].to_ascii_lowercase();
        if let Some(flag) = ["false", "true"].iter().position(|n| *n == name) {
            self.rest = &self.rest[end..];
            return Ok(Formula::Number(flag as f64));
        }
        let Some((_, call, least, most)) = CALLS.iter().find(|c| c.0 == name) else {
            return Err(self.fault("看不懂，這裡應該是點位、數字或函式"));
        };
        self.rest = &self.rest[end..];
        if !self.take("(") {
            return Err(self.fault("缺少左括號"));
        }
        let mut list = vec![self.level(0)?];
        while self.take(",") {
            list.push(self.level(0)?);
        }
        if !self.take(")") {
            return Err(self.fault("缺少右括號"));
        }
        if !(*least..=*most).contains(&list.len()) {
            return Err(self.fault("前的函式參數數量不對"));
        }
        Ok(Formula::Call(*call, list))
    }
}

/// Scaling leaves rounding errors behind.
pub fn equal(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.)
}

impl Formula {
    pub fn parse(text: &str) -> Result<Self, Failure> {
        if text.trim().is_empty() || text.chars().count() > 1000 {
            return Err("公式不可空白，最多 1000 個字".into());
        }
        // A Chinese keyboard types these.
        let mut plain = text.to_owned();
        for (wide, sign) in [
            ('（', "("),
            ('）', ")"),
            ('，', ","),
            ('＋', "+"),
            ('－', "-"),
            ('×', "*"),
            ('＊', "*"),
            ('÷', "/"),
            ('／', "/"),
            ('＝', "="),
            ('＞', ">"),
            ('＜', "<"),
            ('≥', ">="),
            ('≤', "<="),
            ('≠', "!="),
            ('！', "!"),
        ] {
            plain = plain.replace(wide, sign);
        }
        let mut reader = Reader {
            all: &plain,
            rest: &plain,
            depth: 0,
        };
        let found = reader.level(0)?;
        if reader.rest.trim().is_empty() {
            Ok(found)
        } else {
            Err(reader.fault("多餘或看不懂"))
        }
    }

    /// The points that this needs, some perhaps several times.
    pub fn points(&self) -> Vec<&str> {
        match self {
            Self::Number(_) => Vec::new(),
            Self::Point(id) => vec![id],
            Self::Not(part) => part.points(),
            Self::Pair(_, pair) => [pair.0.points(), pair.1.points()].concat(),
            Self::Call(_, list) => list.iter().flat_map(Self::points).collect(),
        }
    }

    /// Nothing when a point that is needed has no valid value, or when there is
    /// no result, as after a division by zero.
    pub fn value(&self, point: &dyn Fn(&str) -> Option<f64>) -> Option<f64> {
        let flag = |on: bool| f64::from(u8::from(on));
        let result = match self {
            Self::Number(n) => *n,
            Self::Point(id) => point(id)?,
            Self::Not(part) => flag(part.value(point)? == 0.),
            Self::Pair(pair, sides) => {
                let (a, b) = (sides.0.value(point)?, sides.1.value(point)?);
                match pair {
                    Pair::Or => flag(a != 0. || b != 0.),
                    Pair::And => flag(a != 0. && b != 0.),
                    Pair::Ge => flag(a >= b),
                    Pair::Le => flag(a <= b),
                    Pair::Eq => flag(equal(a, b)),
                    Pair::Ne => flag(!equal(a, b)),
                    Pair::Gt => flag(a > b),
                    Pair::Lt => flag(a < b),
                    Pair::Add => a + b,
                    Pair::Sub => a - b,
                    Pair::Mul => a * b,
                    Pair::Div => a / b,
                    Pair::Rem => a % b,
                }
            }
            // The other branch may well have no value.
            Self::Call(Call::If, list) => {
                let chosen = if list[0].value(point)? != 0. { 1 } else { 2 };
                list[chosen].value(point)?
            }
            Self::Call(call, list) => {
                let all = list
                    .iter()
                    .map(|part| part.value(point))
                    .collect::<Option<Vec<f64>>>()?;
                match call {
                    Call::Min => all.iter().copied().fold(f64::INFINITY, f64::min),
                    Call::Max => all.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                    Call::Sum => all.iter().sum(),
                    Call::Avg => all.iter().sum::<f64>() / all.len() as f64,
                    Call::Abs => all[0].abs(),
                    Call::Sqrt => all[0].sqrt(),
                    _ => {
                        let places = all.get(1).map_or(0., |n| n.clamp(0., 10.).trunc());
                        let factor = 10f64.powf(places);
                        (all[0] * factor).round() / factor
                    }
                }
            }
        };
        result.is_finite().then_some(result)
    }
}

#[test]
fn formulas() {
    let point = |id: &str| match id {
        "1/2" => Some(8.),
        "1/3" => Some(2.),
        "par/1" => Some(0.),
        _ => None,
    };
    let value = |text: &str| Formula::parse(text).unwrap().value(&point);
    for (text, result) in [
        ("1 + 2 * 3", 7.),
        ("(1 + 2) * 3", 9.),
        ("10 - 4 - 3", 3.),
        ("-{1/3} + 5", 3.),
        ("{1/2} / {1/3}", 4.),
        ("（{1/2} ＋ 2）× 3 ÷ 5", 6.),
        ("{1/2} >= 8 && {1/3} < 3", 1.),
        ("{1/2} = 8 || {nobody/x} > 1", f64::NAN),
        ("!{par/1}", 1.),
        ("0.1 + 0.2 == 0.3", 1.),
        ("{1/2} <> 8", 0.),
        ("7 % 4", 3.),
        ("max({1/2}, 3, min(20, 12))", 12.),
        ("avg(1, 2, 6) + sum(1, 2) + abs(0 - 4)", 10.),
        ("round(2.345, 2)", 2.35),
        ("IF({par/1}, {nobody/x}, sqrt(9))", 3.),
        ("true + False", 1.),
        ("{1/2} / {par/1}", f64::NAN),
        ("sqrt(0 - 1)", f64::NAN),
    ] {
        let result = (!result.is_nan()).then_some(result);
        let found = value(text);
        let same = match (found, result) {
            (Some(a), Some(b)) => equal(a, b),
            (a, b) => a == b,
        };
        assert!(same, "{text}: {found:?}");
    }
    let sum = Formula::parse("{1/2} + max({1/3}, !{par/1})").unwrap();
    assert_eq!(sum.points(), ["1/2", "1/3", "par/1"]);
    for (bad, at) in [
        ("", "不可空白"),
        ("1 +", "第 4 個字"),
        ("(1", "缺少右括號"),
        ("1 2", "第 3 個字多餘"),
        ("{1}", "不是點位"),
        ("{1/2", "缺少 }"),
        ("sin(1)", "第 1 個字看不懂"),
        ("min()", "看不懂"),
        ("if(1, 2)", "數量"),
        ("1.2.3", "數字"),
    ] {
        let why = Formula::parse(bad).unwrap_err().to_string();
        assert!(why.contains(at), "{bad}: {why}");
    }
    assert!(Formula::parse(&format!("{}1{}", "(".repeat(300), ")".repeat(300))).is_err());
}
