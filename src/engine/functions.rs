//! The spreadsheet functions, and the names and signatures autocomplete shows.

use std::cmp::Ordering;

use super::date;
use super::eval::{Arg, Clock, Computed, Env, Res, Sum};
use super::parse::Expr;
use super::refs::{Pos, Rect};
use super::value::{ErrorKind, Format, Value, display, grouped, round_half_up, rounding_noise};

pub struct Function {
    pub name: &'static str,
    pub args: &'static str,
    pub help: &'static str,
}

macro_rules! functions {
    ($($name:literal $args:literal $help:literal;)*) => {
        &[$(Function { name: $name, args: $args, help: $help }),*]
    };
}

/// The functions people reach for most, offered before the rest while typing a name.
pub const COMMON: [&str; 12] = [
    "SUM", "AVERAGE", "COUNT", "IF", "MAX", "MIN", "ROUND", "TODAY", "COUNTIF", "SUMIF", "VLOOKUP",
    "XLOOKUP",
];

/// Alphabetical, so prefix matches read in order.
pub const FUNCTIONS: &[Function] = functions! {
    "ABS" "number" "Size of a number without its sign";
    "AND" "condition, …" "True when every condition is true";
    "AVERAGE" "range, …" "Mean of the numbers";
    "AVERAGEIF" "range, criterion, [average_range]" "Mean of the cells that match";
    "AVERAGEIFS" "average_range, range, criterion, …" "Mean of the cells that match every criterion";
    "CEILING" "number, [multiple]" "Rounds up to a multiple";
    "CHOOSE" "index, value1, …" "Picks a value by position";
    "COLUMN" "[cell]" "Column number of a cell";
    "COLUMNS" "range" "Number of columns in a range";
    "CONCAT" "text, …" "Joins text together";
    "CONCATENATE" "text, …" "Joins text together";
    "COS" "angle" "Cosine of an angle in radians";
    "COUNT" "range, …" "How many cells hold numbers";
    "COUNTA" "range, …" "How many cells aren’t empty";
    "COUNTBLANK" "range" "How many cells are empty";
    "COUNTIF" "range, criterion" "How many cells match";
    "COUNTIFS" "range, criterion, …" "How many rows match every criterion";
    "DATE" "year, month, day" "Makes a date";
    "DAY" "date" "Day of the month";
    "DAYS" "end, start" "Days between two dates";
    "EDATE" "date, months" "The same day some months away";
    "EOMONTH" "date, months" "Last day of a month";
    "EXACT" "text1, text2" "True when texts match exactly";
    "EXP" "power" "e raised to a power";
    "FIND" "search, text, [start]" "Position of text, matching case";
    "FLOOR" "number, [multiple]" "Rounds down to a multiple";
    "FV" "rate, periods, payment, [present_value]" "Future value of an investment";
    "HLOOKUP" "value, range, row, [sorted]" "Finds a value in the first row";
    "HOUR" "time" "Hour of a time";
    "IF" "condition, if_true, [if_false]" "Chooses between two values";
    "IFERROR" "value, fallback" "Replaces an error";
    "IFNA" "value, fallback" "Replaces #N/A";
    "IFS" "condition, value, …" "The first value whose condition is true";
    "INDEX" "range, row, [column]" "The cell at a position in a range";
    "INT" "number" "Rounds down to a whole number";
    "ISBLANK" "cell" "True for an empty cell";
    "ISERROR" "value" "True for an error";
    "ISNUMBER" "value" "True for a number";
    "ISTEXT" "value" "True for text";
    "LARGE" "range, n" "The nth largest number";
    "LEFT" "text, [count]" "The first characters";
    "LEN" "text" "How many characters";
    "LN" "number" "Natural logarithm";
    "LOG" "number, [base]" "Logarithm, base 10 by default";
    "LOG10" "number" "Base 10 logarithm";
    "LOWER" "text" "Makes text lowercase";
    "MATCH" "value, range, [type]" "Position of a value in a range";
    "MAX" "range, …" "Largest number";
    "MAXIFS" "max_range, range, criterion, …" "Largest number that matches";
    "MEDIAN" "range, …" "Middle number";
    "MID" "text, start, count" "Characters from the middle";
    "MIN" "range, …" "Smallest number";
    "MINIFS" "min_range, range, criterion, …" "Smallest number that matches";
    "MINUTE" "time" "Minute of a time";
    "MOD" "number, divisor" "Remainder after dividing";
    "MODE" "range, …" "Most common number";
    "MONTH" "date" "Month number";
    "NETWORKDAYS" "start, end" "Weekdays between two dates";
    "NOT" "condition" "Reverses true and false";
    "NOW" "" "Current date and time";
    "NPV" "rate, range, …" "Net present value of cash flows";
    "OR" "condition, …" "True when any condition is true";
    "PI" "" "3.14159…";
    "PMT" "rate, periods, present_value, [future_value]" "Payment on a loan";
    "POWER" "number, power" "Raises to a power";
    "PRODUCT" "range, …" "Multiplies the numbers";
    "PROPER" "text" "Capitalizes Each Word";
    "PV" "rate, periods, payment, [future_value]" "Present value of an investment";
    "RAND" "" "Random number from 0 to 1";
    "RANDBETWEEN" "low, high" "Random whole number";
    "RANK" "number, range, [ascending]" "Position when sorted";
    "REPT" "text, times" "Repeats text";
    "RIGHT" "text, [count]" "The last characters";
    "ROUND" "number, [places]" "Rounds to a number of places";
    "ROUNDDOWN" "number, [places]" "Rounds toward zero";
    "ROUNDUP" "number, [places]" "Rounds away from zero";
    "ROW" "[cell]" "Row number of a cell";
    "ROWS" "range" "Number of rows in a range";
    "SEARCH" "search, text, [start]" "Position of text, ignoring case";
    "SIGN" "number" "1, 0 or −1";
    "SIN" "angle" "Sine of an angle in radians";
    "SMALL" "range, n" "The nth smallest number";
    "SPARK" "range, …" "Draws the numbers as a small line";
    "SQRT" "number" "Square root";
    "STDEV" "range, …" "Standard deviation of a sample";
    "SUBSTITUTE" "text, search, replacement" "Replaces text";
    "SUM" "range, …" "Adds the numbers";
    "SUMIF" "range, criterion, [sum_range]" "Adds the cells that match";
    "SUMIFS" "sum_range, range, criterion, …" "Adds the cells that match every criterion";
    "SUMPRODUCT" "range1, range2, …" "Multiplies ranges together, then adds";
    "SWITCH" "value, case, result, …, [default]" "Matches a value against cases";
    "TAN" "angle" "Tangent of an angle in radians";
    "TEXT" "number, format" "Formats a number as text";
    "TEXTJOIN" "separator, skip_empty, text, …" "Joins text with a separator";
    "TODAY" "" "Today’s date";
    "TRIM" "text" "Removes extra spaces";
    "TRUNC" "number, [places]" "Cuts off decimals";
    "UPPER" "text" "Makes text uppercase";
    "VALUE" "text" "Turns text into a number";
    "VAR" "range, …" "Variance of a sample";
    "VLOOKUP" "value, range, column, [sorted]" "Finds a value in the first column";
    "WEEKDAY" "date, [type]" "Day of the week, Sunday is 1";
    "XLOOKUP" "value, lookup_range, result_range, [if_missing]" "Finds a value and returns its match";
    "YEAR" "date" "Year of a date";
};

const BAD: ErrorKind = ErrorKind::Value;

/// Most text one formula may build, so `REPT` can't exhaust memory.
const MAX_TEXT: usize = 32_768;

/// Evaluated arguments with typed access. `a.num(1)?` reads the second as a number.
struct Args<'e, 'v> {
    env: &'e Env<'v>,
    args: &'e [Expr],
}

impl Args<'_, '_> {
    fn len(&self) -> usize {
        self.args.len()
    }

    fn has(&self, i: usize) -> bool {
        self.args
            .get(i)
            .is_some_and(|a| !matches!(a, Expr::Missing))
    }

    /// The scalar argument, errors included.
    fn raw(&self, i: usize) -> Res<Value> {
        self.args.get(i).map(|e| self.env.eval(e)).ok_or(BAD)
    }

    fn val(&self, i: usize) -> Res<Value> {
        match self.raw(i)? {
            Value::Err(e) => Err(e),
            v => Ok(v),
        }
    }

    fn num(&self, i: usize) -> Res<f64> {
        self.raw(i)?.as_num()
    }

    fn num_or(&self, i: usize, default: f64) -> Res<f64> {
        if self.has(i) {
            self.num(i)
        } else {
            Ok(default)
        }
    }

    /// A whole number that fits a count or a position.
    fn int(&self, i: usize) -> Res<i64> {
        let n = self.num(i)?.floor();
        if n.abs() < 1e9 {
            Ok(n as i64)
        } else {
            Err(ErrorKind::Num)
        }
    }

    fn text(&self, i: usize) -> Res<String> {
        Ok(self.raw(i)?.as_text()?.to_string())
    }

    fn range(&self, i: usize) -> Res<Rect> {
        match self.args.get(i).map(|e| self.env.arg(e)) {
            Some(Arg::Range(r)) => Ok(r),
            Some(Arg::Val(Value::Err(e))) => Err(e),
            _ => Err(BAD),
        }
    }

    /// The numbers in arguments `from..`. Text and booleans inside ranges are skipped; ones
    /// written as arguments are converted.
    fn each_num(&self, from: usize, mut visit: impl FnMut(f64)) -> Res<()> {
        for e in self.args.iter().skip(from) {
            match self.env.arg(e) {
                Arg::Missing => visit(0.0),
                Arg::Val(v) => visit(v.as_num()?),
                Arg::Range(r) => {
                    self.env.filled(r).try_for_each(|(_, v)| {
                        match v {
                            Value::Num(n) => visit(*n),
                            Value::Err(e) => return Err(*e),
                            _ => {}
                        }
                        Ok(())
                    })?;
                }
            }
        }
        Ok(())
    }

    fn nums(&self, from: usize) -> Res<Vec<f64>> {
        let mut out = Vec::new();
        self.each_num(from, |n| out.push(n))?;
        Ok(out)
    }

    fn reduce(&self, combine: impl Fn(f64, f64) -> f64) -> Res<Value> {
        let mut result = None;
        self.each_num(0, |n| result = Some(result.map_or(n, |r| combine(r, n))))?;
        Ok(Value::num(result.unwrap_or(0.0)))
    }

    /// Every value from arguments `from..`, row by row, skipping empty cells.
    fn values(&self, from: usize) -> Vec<Value> {
        let mut out = Vec::new();
        for e in self.args.iter().skip(from) {
            match self.env.arg(e) {
                Arg::Missing => out.push(Value::Empty),
                Arg::Val(v) => out.push(v),
                Arg::Range(r) => out.extend(self.row_order(r).cloned()),
            }
        }
        out
    }

    fn row_order(&self, r: Rect) -> impl Iterator<Item = &Value> {
        let mut cells: Vec<_> = self.env.filled(r).collect();
        cells.sort_by_key(|(p, _)| (p.row, p.col));
        cells.into_iter().map(|(_, v)| v)
    }

    fn join(&self, from: usize, sep: &str, skip: bool) -> Res<Value> {
        let mut out = String::new();
        let mut first = true;
        let mut push = |v: &Value| -> Res<()> {
            let s = v.as_text()?;
            if skip && s.is_empty() {
                return Ok(());
            }
            let between = if first { "" } else { sep };
            check_len(out.len() + between.len() + s.len())?;
            out.push_str(between);
            out.push_str(&s);
            first = false;
            Ok(())
        };
        for e in self.args.iter().skip(from) {
            match self.env.arg(e) {
                Arg::Missing => push(&Value::Empty)?,
                Arg::Val(v) => push(&v)?,
                // With a nonempty separator, even all blanks hit the length limit quickly.
                Arg::Range(r) if !skip && !sep.is_empty() => {
                    for p in r.iter() {
                        push(&self.env.get(p))?;
                    }
                }
                Arg::Range(r) if r.cols() == 1 || r.rows() == 1 => {
                    for (_, v) in self.env.filled(r) {
                        push(v)?;
                    }
                }
                Arg::Range(r) => {
                    for v in self.row_order(r) {
                        push(v)?;
                    }
                }
            }
        }
        Ok(Value::text(out))
    }

    fn bools(&self) -> Res<Vec<bool>> {
        let vals = self.values(0);
        let out: Vec<bool> = vals
            .iter()
            .filter(|v| !matches!(v, Value::Text(_)))
            .map(Value::as_bool)
            .collect::<Res<_>>()?;
        if out.is_empty() { Err(BAD) } else { Ok(out) }
    }

    /// Aligned range and criterion pairs, starting at argument `from`.
    fn criteria(&self, from: usize) -> Res<Vec<(Rect, Criterion)>> {
        if self.len() <= from || !(self.len() - from).is_multiple_of(2) {
            return Err(BAD);
        }
        let mut pairs = Vec::new();
        for i in (from..self.len()).step_by(2) {
            pairs.push((self.range(i)?, Criterion::new(&self.val(i + 1)?)));
        }
        let shape = pairs[0].0;
        if pairs
            .iter()
            .any(|(r, _)| (r.cols(), r.rows()) != (shape.cols(), shape.rows()))
        {
            return Err(BAD);
        }
        Ok(pairs)
    }

    fn matches_at(&self, pairs: &[(Rect, Criterion)], base: Pos, p: Pos, v: &Computed) -> bool {
        pairs.iter().all(|(r, c)| {
            if r.min == base {
                return c.matches(self.env.read(v));
            }
            let at = Pos::new(
                r.min.col + (p.col - base.col),
                r.min.row + (p.row - base.row),
            );
            c.matches(&self.env.get(at))
        })
    }

    fn count_matching(&self) -> Res<usize> {
        let mut pairs = self.criteria(0)?;
        if let Some(i) = pairs.iter().position(|(_, c)| !c.matches(&Value::Empty)) {
            // Only filled cells in this range can match.
            let (r, c) = pairs.swap_remove(i);
            return Ok(self
                .env
                .cells(r)
                .filter(|(p, v)| {
                    c.matches(self.env.read(v)) && self.matches_at(&pairs, r.min, *p, v)
                })
                .count());
        }
        // Every blank matches, including those beyond the last used cell. Subtract
        // each position that fails at least one criterion just once.
        let r = pairs[0].0;
        let total = (r.cols() * r.rows()) as usize;
        if let [(r, c)] = &pairs[..] {
            return Ok(total - self.env.filled(*r).filter(|(_, v)| !c.matches(v)).count());
        }
        let mut misses = std::collections::HashSet::new();
        for (r, c) in pairs {
            for (p, v) in self.env.filled(r) {
                if !c.matches(v) {
                    misses.insert((p.col - r.min.col, p.row - r.min.row));
                }
            }
        }
        Ok(total - misses.len())
    }

    /// The numbers in the target at the offsets that match.
    fn matched_nums(&self, target: Rect, from: usize) -> Res<Vec<f64>> {
        let mut pairs = self.criteria(from)?;
        // SUMIF and AVERAGEIF use the target's top left as an anchor. The multi-
        // criterion functions require all ranges to be the same size.
        let range = target.sized_like(pairs[0].0);
        if from != 0 && target != range {
            return Err(BAD);
        }
        let number = |v: &Value| match v {
            Value::Num(n) => Some(Ok(*n)),
            Value::Err(e) => Some(Err(*e)),
            _ => None,
        };
        if let Some(i) = pairs.iter().position(|(_, c)| !c.matches(&Value::Empty)) {
            let (r, c) = pairs.swap_remove(i);
            let mut nums = Vec::new();
            for col in 0..r.cols() {
                // Walk both columns in order. Seek across long gaps, but
                // don't restart a tree search for every other row.
                const SEEK_GAP: u32 = 16;
                let column = |area: Rect, offset, last| {
                    let x = area.min.col + col;
                    self.env.values.range(
                        Pos::new(x, area.min.row + offset)..=Pos::new(x, area.min.row + last),
                    )
                };
                let end = r.rows() - 1;
                let mut amounts = column(range, 0, end).peekable();
                let Some((first, _)) = amounts.peek() else {
                    continue;
                };
                let Some((last, _)) = column(range, 0, end).next_back() else {
                    continue;
                };
                let start = first.row - range.min.row;
                let stop = last.row - range.min.row;
                // Cheap numeric checks can avoid walking a dense target.
                // Only compare text or run wildcards once the rows line up.
                let test_first = r == range
                    || (matches!(c.want, Value::Num(_))
                        && column(range, start, stop)
                            .zip(column(r, start, stop))
                            .nth(((stop - start) / SEEK_GAP) as usize)
                            .is_some());
                let matches = |offset| {
                    column(r, offset, stop)
                        .filter(|(_, cell)| !test_first || c.matches(self.env.read(cell)))
                };
                let mut candidates = matches(start);
                while let Some((&p, cell)) = candidates.next() {
                    let target = if r == range {
                        cell
                    } else {
                        let offset = p.row - r.min.row;
                        let row = range.min.row + offset;
                        while let Some((at, _)) = amounts.next_if(|(at, _)| at.row < row) {
                            if row - at.row > SEEK_GAP {
                                amounts = column(range, offset, end).peekable();
                                break;
                            }
                        }
                        let Some(&(at, amount)) = amounts.peek() else {
                            break;
                        };
                        if at.row > row {
                            if at.row - row > SEEK_GAP {
                                candidates = matches(at.row - range.min.row);
                            }
                            continue;
                        }
                        amounts.next();
                        amount
                    };
                    if (test_first || c.matches(self.env.read(cell)))
                        && self.matches_at(&pairs, r.min, p, cell)
                        && let Some(n) = number(self.env.read(target))
                    {
                        nums.push(n?);
                    }
                }
            }
            return Ok(nums);
        }
        let hits = self
            .env
            .cells(range)
            .filter(|(p, v)| self.matches_at(&pairs, range.min, *p, v))
            .filter_map(|(p, v)| Some((p, number(self.env.read(v))?)));
        if range.cols() > 1 {
            // When all criteria accept blanks, preserve the original row order.
            let mut hits: Vec<_> = hits.collect();
            hits.sort_unstable_by_key(|(p, _)| (p.row, p.col));
            return hits.into_iter().map(|(_, n)| n).collect();
        }
        hits.map(|(_, n)| n).collect()
    }

    /// The index of a value along a one-dimensional range. `approx` finds the last value not
    /// greater than it, in ascending data.
    fn position(&self, want: &Value, r: Rect, approx: bool) -> Res<u32> {
        if r.cols() != 1 && r.rows() != 1 {
            return Err(ErrorKind::NA);
        }
        let r = self.env.clip(r).ok_or(ErrorKind::NA)?;
        let index = |(p, _): (Pos, &Value)| p.row - r.min.row + (p.col - r.min.col);
        let kind = std::mem::discriminant(want);
        let mut cells = self
            .env
            .filled(r)
            .filter(|(_, v)| std::mem::discriminant(*v) == kind);
        if approx {
            return cells
                .take_while(|(_, v)| v.compare(want).is_le())
                .last()
                .map(index)
                .ok_or(ErrorKind::NA);
        }
        let criterion = Criterion::equals(want);
        if criterion.pattern.is_some() {
            return cells
                .find(|(_, v)| criterion.matches(v))
                .map(index)
                .ok_or(ErrorKind::NA);
        }
        let mut scan = || {
            cells
                .find(|(_, v)| v.compare(want).is_eq())
                .map(index)
                .ok_or(ErrorKind::NA)
        };
        if super::lookup::eligible(r, want) {
            self.env
                .lookups
                .borrow_mut()
                .position(self.env, r, want, scan)
        } else {
            scan()
        }
    }
}

/// A `COUNTIF`-style test: `">=10"`, `"<>done"`, `"a*"`, or a plain value to equal.
struct Criterion {
    op: Ordering3,
    want: Value,
    pattern: Option<Vec<char>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Ordering3 {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Criterion {
    fn new(v: &Value) -> Self {
        let Value::Text(s) = v else {
            return Self::equals(v);
        };
        let ops = [
            ("<>", Ordering3::Ne),
            ("<=", Ordering3::Le),
            (">=", Ordering3::Ge),
            ("<", Ordering3::Lt),
            (">", Ordering3::Gt),
            ("=", Ordering3::Eq),
        ];
        let (op, rest) = ops
            .into_iter()
            .find_map(|(p, op)| s.strip_prefix(p).map(|r| (op, r)))
            .unwrap_or((Ordering3::Eq, s));
        Self {
            op,
            ..Self::equals(&super::value::parse_literal(rest).0)
        }
    }

    fn equals(want: &Value) -> Self {
        let pattern = match want {
            Value::Text(s) if s.contains(['*', '?']) => Some(s.to_lowercase().chars().collect()),
            _ => None,
        };
        Self {
            op: Ordering3::Eq,
            want: want.clone(),
            pattern,
        }
    }

    fn matches(&self, v: &Value) -> bool {
        if self.op == Ordering3::Eq && matches!(self.want, Value::Num(_)) {
            return matches!(v, Value::Num(_)) && v.compare(&self.want).is_eq();
        }
        let same = match (&self.pattern, v) {
            (Some(p), Value::Text(s)) => wildcard(p, &s.to_lowercase().chars().collect::<Vec<_>>()),
            (Some(_), _) => false,
            (None, Value::Text(s)) if s.is_empty() && self.want == Value::Empty => true,
            (None, Value::Empty) => {
                matches!(&self.want, Value::Empty)
                    || matches!(&self.want, Value::Text(s) if s.is_empty())
            }
            (None, _) => {
                std::mem::discriminant(v) == std::mem::discriminant(&self.want)
                    && v.compare(&self.want).is_eq()
            }
        };
        let ordered = |f: fn(Ordering) -> bool| {
            std::mem::discriminant(v) == std::mem::discriminant(&self.want)
                && f(v.compare(&self.want))
        };
        match self.op {
            Ordering3::Eq => same,
            Ordering3::Ne => !same,
            Ordering3::Lt => ordered(Ordering::is_lt),
            Ordering3::Le => ordered(Ordering::is_le),
            Ordering3::Gt => ordered(Ordering::is_gt),
            Ordering3::Ge => ordered(Ordering::is_ge),
        }
    }
}

/// `*` matches any run and `?` any one character.
fn wildcard(p: &[char], s: &[char]) -> bool {
    let (mut i, mut j) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while j < s.len() {
        if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if i < p.len() && (p[i] == '?' || p[i] == s[j]) {
            i += 1;
            j += 1;
        } else if let Some((si, sj)) = star {
            i = si + 1;
            j = sj + 1;
            star = Some((si, sj + 1));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

fn sum(ns: &[f64]) -> Sum {
    let mut sum = Sum::new();
    for &n in ns {
        sum.push(n);
    }
    sum
}

fn mean(ns: &[f64]) -> Res<f64> {
    if ns.is_empty() {
        Err(ErrorKind::Div0)
    } else {
        Ok(sum(ns).divided_by(ns.len()))
    }
}

fn variance(ns: &[f64]) -> Res<f64> {
    if ns.len() < 2 {
        return Err(ErrorKind::Div0);
    }
    let m = mean(ns)?;
    Ok(ns.iter().map(|n| (n - m) * (n - m)).sum::<f64>() / (ns.len() - 1) as f64)
}

/// Few enough numbers to draw in a cell, keeping the highs and lows of long runs.
fn thin(ns: Vec<f64>) -> Vec<f64> {
    const PARTS: usize = 100;
    if ns.len() <= 2 * PARTS {
        return ns;
    }
    let mut out = Vec::with_capacity(2 * PARTS + 1);
    for part in ns.chunks(ns.len().div_ceil(PARTS)) {
        let at = |i: &usize, j: &usize| part[*i].total_cmp(&part[*j]);
        let lo = (0..part.len()).min_by(at).unwrap_or(0);
        let hi = (0..part.len()).max_by(at).unwrap_or(0);
        out.extend([part[lo.min(hi)], part[lo.max(hi)]]);
    }
    out.push(ns[ns.len() - 1]);
    out
}

fn sorted(mut ns: Vec<f64>) -> Vec<f64> {
    ns.sort_by(f64::total_cmp);
    ns
}

/// Clears binary noise before a floor or ceiling, so `FLOOR(0.3, 0.1)` is 0.3.
fn steps(n: f64, step: f64) -> f64 {
    let q = n / step;
    let whole = q.round();
    if whole != 0.0 && (q - whole).abs() < 1e-9 && rounding_noise(q, whole) {
        whole
    } else {
        q
    }
}

/// Rounds in one direction at `places` decimals.
fn round_toward(n: f64, places: f64, away: bool) -> f64 {
    let scale = 10f64.powi(places.clamp(-300.0, 300.0) as i32);
    let q = steps(n.abs() * scale, 1.0);
    n.signum() * if away { q.ceil() } else { q.floor() } / scale
}

fn civil(serial: f64) -> Res<(i64, i64, i64)> {
    date::civil(serial).ok_or(ErrorKind::Num)
}

/// The same day `months` later, or the month's last day when it is shorter.
fn add_months(serial: f64, months: i64) -> Res<f64> {
    let (y, m, d) = civil(serial)?;
    let m0 = y * 12 + m - 1 + months;
    let (y, m) = (m0.div_euclid(12), m0.rem_euclid(12) + 1);
    Ok(date::serial(y, m, d.min(date::days_in_month(y, m))))
}

pub(super) fn check_len(n: usize) -> Res<()> {
    if n > MAX_TEXT { Err(BAD) } else { Ok(()) }
}

pub fn call(env: &Env<'_>, name: &str, args: &[Expr], slot: usize) -> Res<Value> {
    let a = Args { env, args };
    let select = |i| {
        let value = a.raw(i)?;
        let mut choices = env.choices.borrow_mut();
        if choices.len() <= slot {
            choices.resize(slot + 1, None);
        }
        choices[slot] = Some(i);
        Ok(value)
    };
    let num = |n: f64| Ok(Value::num(n));
    let count = |n: usize| Ok(Value::Num(n as f64));
    let text = |s: String| {
        check_len(s.len())?;
        Ok(Value::text(s))
    };
    match name {
        // Totals
        "PRODUCT" => a.reduce(|x, y| x * y),
        "MIN" => a.reduce(f64::min),
        "MAX" => a.reduce(f64::max),
        "SUM" | "AVERAGE" => {
            let (mut sum, mut n) = (Sum::new(), 0usize);
            a.each_num(0, |v| {
                sum.push(v);
                n += 1;
            })?;
            if name == "SUM" {
                num(sum.total())
            } else if n == 0 {
                Err(ErrorKind::Div0)
            } else {
                num(sum.divided_by(n))
            }
        }
        "COUNT" | "COUNTA" => {
            let keep = |v: &Value| name == "COUNTA" || matches!(v, Value::Num(_));
            let mut n = 0;
            for e in args {
                n += match env.arg(e) {
                    Arg::Missing => usize::from(keep(&Value::Empty)),
                    Arg::Val(v) => usize::from(keep(&v)),
                    Arg::Range(r) => env.filled(r).filter(|(_, v)| keep(v)).count(),
                };
            }
            count(n)
        }
        "COUNTBLANK" => {
            let r = a.range(0)?;
            let filled = env
                .filled(r)
                .filter(|(_, v)| !matches!(v, Value::Text(s) if s.is_empty()))
                .count();
            num(f64::from(r.cols()) * f64::from(r.rows()) - filled as f64)
        }
        "MEDIAN" => {
            let ns = sorted(a.nums(0)?);
            let mid = ns.len() / 2;
            match ns.len() {
                0 => Err(ErrorKind::Num),
                n if n % 2 == 1 => num(ns[mid]),
                _ => num((ns[mid - 1] + ns[mid]) / 2.0),
            }
        }
        "MODE" => {
            let ns = a.nums(0)?;
            // Count once, then keep the first number in input order in a tie.
            let key = |n: f64| if n == 0.0 { 0 } else { n.to_bits() };
            let mut counts = std::collections::HashMap::new();
            for &n in &ns {
                *counts.entry(key(n)).or_insert(0usize) += 1;
            }
            let mut best: Option<(f64, usize)> = None;
            for n in ns {
                let c = counts[&key(n)];
                if c > best.map_or(1, |b| b.1) {
                    best = Some((n, c));
                }
            }
            best.map(|b| Value::Num(b.0)).ok_or(ErrorKind::NA)
        }
        "SPARK" => Ok(Value::Spark(thin(a.nums(0)?).into())),
        "VAR" => num(variance(&a.nums(0)?)?),
        "STDEV" => num(variance(&a.nums(0)?)?.sqrt()),
        "LARGE" | "SMALL" => {
            let r = Args {
                env,
                args: &args[..args.len().min(1)],
            };
            let mut ns = sorted(r.nums(0)?);
            if name == "LARGE" {
                ns.reverse();
            }
            let i = a.int(1)?;
            if i < 1 {
                Err(ErrorKind::Num)
            } else {
                ns.get(i as usize - 1)
                    .map(|n| Value::Num(*n))
                    .ok_or(ErrorKind::Num)
            }
        }
        "RANK" => {
            let n = a.num(0)?;
            let ascending = a.num_or(2, 0.0)? != 0.0;
            let r = Args {
                env,
                args: args.get(1..2).ok_or(BAD)?,
            };
            let ns = r.nums(0)?;
            if !ns.contains(&n) {
                return Err(ErrorKind::NA);
            }
            count(
                1 + ns
                    .iter()
                    .filter(|m| if ascending { **m < n } else { **m > n })
                    .count(),
            )
        }
        "SUMPRODUCT" => {
            let rects: Vec<Rect> = (0..a.len()).map(|i| a.range(i)).collect::<Res<_>>()?;
            let first = *rects.first().ok_or(BAD)?;
            if rects
                .iter()
                .any(|r| (r.cols(), r.rows()) != (first.cols(), first.rows()))
            {
                return Err(BAD);
            }
            let mut sum = 0.0;
            for (p, _) in env.filled(first) {
                let (dc, dr) = (p.col - first.min.col, p.row - first.min.row);
                let mut product = 1.0;
                for r in &rects {
                    product *= match env.get(Pos::new(r.min.col + dc, r.min.row + dr)) {
                        Value::Num(n) => n,
                        Value::Err(e) => return Err(e),
                        _ => 0.0,
                    };
                }
                sum += product;
            }
            num(sum)
        }

        // Conditional totals
        "COUNTIF" if a.len() == 2 => count(a.count_matching()?),
        "COUNTIFS" => count(a.count_matching()?),
        "SUMIF" | "AVERAGEIF" if matches!(a.len(), 2 | 3) => {
            let target = a.range(if a.len() == 3 { 2 } else { 0 })?;
            let ns = Args {
                env,
                args: &args[..2],
            }
            .matched_nums(target, 0)?;
            num(if name == "SUMIF" {
                sum(&ns).total()
            } else {
                mean(&ns)?
            })
        }
        "SUMIFS" => num(sum(&a.matched_nums(a.range(0)?, 1)?).total()),
        "AVERAGEIFS" => num(mean(&a.matched_nums(a.range(0)?, 1)?)?),
        "MINIFS" => num(a
            .matched_nums(a.range(0)?, 1)?
            .into_iter()
            .reduce(f64::min)
            .unwrap_or(0.0)),
        "MAXIFS" => num(a
            .matched_nums(a.range(0)?, 1)?
            .into_iter()
            .reduce(f64::max)
            .unwrap_or(0.0)),

        // Arithmetic
        "ABS" => num(a.num(0)?.abs()),
        "SIGN" => {
            let n = a.num(0)?;
            num(if n == 0.0 { 0.0 } else { n.signum() })
        }
        "INT" => num(steps(a.num(0)?, 1.0).floor()),
        "ROUND" => num(round_half_up(
            a.num(0)?,
            a.num_or(1, 0.0)?.clamp(-300.0, 300.0) as i32,
        )),
        "ROUNDUP" => num(round_toward(a.num(0)?, a.num_or(1, 0.0)?, true)),
        "ROUNDDOWN" | "TRUNC" => num(round_toward(a.num(0)?, a.num_or(1, 0.0)?, false)),
        "CEILING" | "FLOOR" => {
            let (n, step) = (a.num(0)?, a.num_or(1, 1.0)?.abs());
            if step == 0.0 {
                return num(0.0);
            }
            let q = steps(n, step);
            num(if name == "CEILING" {
                q.ceil()
            } else {
                q.floor()
            } * step)
        }
        "MOD" => {
            let (n, d) = (a.num(0)?, a.num(1)?);
            if d == 0.0 {
                Err(ErrorKind::Div0)
            } else {
                num(n - d * (n / d).floor())
            }
        }
        "SQRT" => num(a.num(0)?.sqrt()),
        "POWER" => num(a.num(0)?.powf(a.num(1)?)),
        "EXP" => num(a.num(0)?.exp()),
        "LN" => num(a.num(0)?.ln()),
        "LOG10" => num(a.num(0)?.log10()),
        "LOG" => {
            let base = a.num_or(1, 10.0)?;
            num(if base == 10.0 {
                a.num(0)?.log10()
            } else {
                a.num(0)?.ln() / base.ln()
            })
        }
        "PI" => num(std::f64::consts::PI),
        "SIN" => num(a.num(0)?.sin()),
        "COS" => num(a.num(0)?.cos()),
        "TAN" => num(a.num(0)?.tan()),
        "RAND" => num(random(env)),
        "RANDBETWEEN" => {
            let (lo, hi) = (a.num(0)?.ceil(), a.num(1)?.floor());
            if lo > hi {
                Err(ErrorKind::Num)
            } else {
                num(lo + (random(env) * (hi - lo + 1.0)).floor())
            }
        }

        // Logic
        "IF" => {
            let branch = if a.val(0)?.as_bool()? { 1 } else { 2 };
            if branch == 2 && a.len() < 3 {
                Ok(Value::Bool(false))
            } else {
                zero_if_empty(select(branch)?)
            }
        }
        "IFS" => {
            for i in (0..a.len()).step_by(2) {
                if a.val(i)?.as_bool()? {
                    return zero_if_empty(select(i + 1)?);
                }
            }
            Err(ErrorKind::NA)
        }
        "SWITCH" => {
            let v = a.val(0)?;
            let mut i = 1;
            while i + 1 < a.len() {
                if a.val(i)?.compare(&v).is_eq() {
                    return select(i + 1);
                }
                i += 2;
            }
            if i < a.len() {
                select(i)
            } else {
                Err(ErrorKind::NA)
            }
        }
        "AND" => Ok(Value::Bool(a.bools()?.into_iter().all(|b| b))),
        "OR" => Ok(Value::Bool(a.bools()?.into_iter().any(|b| b))),
        "NOT" => Ok(Value::Bool(!a.val(0)?.as_bool()?)),
        "IFERROR" => match select(0)? {
            Value::Err(_) => select(1),
            v => zero_if_empty(v),
        },
        "IFNA" => match select(0)? {
            Value::Err(ErrorKind::NA) => select(1),
            v => zero_if_empty(v),
        },
        "ISBLANK" => Ok(Value::Bool(a.raw(0)? == Value::Empty)),
        "ISNUMBER" => Ok(Value::Bool(matches!(a.raw(0)?, Value::Num(_)))),
        "ISTEXT" => Ok(Value::Bool(matches!(a.raw(0)?, Value::Text(_)))),
        "ISERROR" => Ok(Value::Bool(matches!(a.raw(0)?, Value::Err(_)))),

        // Lookup
        "VLOOKUP" | "HLOOKUP" => {
            let vertical = name == "VLOOKUP";
            let (want, r, index) = (a.val(0)?, a.range(1)?, a.int(2)?);
            let approx = if a.has(3) { a.val(3)?.as_bool()? } else { true };
            let span = if vertical { r.cols() } else { r.rows() };
            if index < 1 {
                return Err(BAD);
            }
            if index > i64::from(span) {
                return Err(ErrorKind::Ref);
            }
            let k = index as u32 - 1;
            let (keys, at): (Rect, fn(Rect, u32, u32) -> Pos) = if vertical {
                (
                    Rect::new(r.min, Pos::new(r.min.col, r.max.row)),
                    |r, i, k| Pos::new(r.min.col + k, r.min.row + i),
                )
            } else {
                (
                    Rect::new(r.min, Pos::new(r.max.col, r.min.row)),
                    |r, i, k| Pos::new(r.min.col + i, r.min.row + k),
                )
            };
            let i = a.position(&want, keys, approx)?;
            zero_if_empty(env.get(at(r, i, k)))
        }
        "XLOOKUP" => {
            let (keys, results) = (a.range(1)?, a.range(2)?);
            if (keys.cols(), keys.rows()) != (results.cols(), results.rows()) {
                return Err(BAD);
            }
            match a.position(&a.val(0)?, keys, false) {
                Ok(i) => {
                    let (dc, dr) = if keys.cols() == 1 { (0, i) } else { (i, 0) };
                    zero_if_empty(env.get(Pos::new(results.min.col + dc, results.min.row + dr)))
                }
                Err(_) if a.has(3) => select(3),
                Err(e) => Err(e),
            }
        }
        "MATCH" => {
            let (want, r) = (a.val(0)?, a.range(1)?);
            let kind = a.num_or(2, 1.0)?;
            if kind >= 0.0 {
                return num(f64::from(a.position(&want, r, kind > 0.0)?) + 1.0);
            }
            // Descending data: the last value not less than it.
            let last = env
                .filled(r)
                .take_while(|(_, v)| v.compare(&want).is_ge())
                .last();
            let (p, _) = last.ok_or(ErrorKind::NA)?;
            num(f64::from(p.row - r.min.row + p.col - r.min.col) + 1.0)
        }
        "INDEX" => {
            let r = a.range(0)?;
            let (row, col) = if a.has(2) || r.rows() > 1 {
                (a.int(1)?, if a.has(2) { a.int(2)? } else { 1 })
            } else {
                (1, a.int(1)?)
            };
            if row < 1 || col < 1 || row > i64::from(r.rows()) || col > i64::from(r.cols()) {
                return Err(ErrorKind::Ref);
            }
            zero_if_empty(env.get(Pos::new(
                r.min.col + col as u32 - 1,
                r.min.row + row as u32 - 1,
            )))
        }
        "CHOOSE" => {
            let i = a.int(0)?;
            if i < 1 || i as usize >= a.len() {
                Err(BAD)
            } else {
                select(i as usize)
            }
        }
        "ROW" => num(f64::from(if a.has(0) {
            a.range(0)?.min.row
        } else {
            env.at.row
        }) + 1.0),
        "COLUMN" => num(f64::from(if a.has(0) {
            a.range(0)?.min.col
        } else {
            env.at.col
        }) + 1.0),
        "ROWS" => num(f64::from(a.range(0)?.rows())),
        "COLUMNS" => num(f64::from(a.range(0)?.cols())),

        // Text
        "CONCAT" | "CONCATENATE" => a.join(0, "", true),
        "TEXTJOIN" => a.join(2, &a.text(0)?, a.val(1)?.as_bool()?),
        "LEFT" | "RIGHT" => {
            let s: Vec<char> = a.text(0)?.chars().collect();
            let n = if a.has(1) { a.int(1)? } else { 1 };
            let n = usize::try_from(n).map_err(|_| BAD)?.min(s.len());
            text(
                if name == "LEFT" {
                    &s[..n]
                } else {
                    &s[s.len() - n..]
                }
                .iter()
                .collect(),
            )
        }
        "MID" => {
            let (start, n) = (a.int(1)?, a.int(2)?);
            if start < 1 || n < 0 {
                return Err(BAD);
            }
            text(
                a.text(0)?
                    .chars()
                    .skip(start as usize - 1)
                    .take(n as usize)
                    .collect(),
            )
        }
        "LEN" => count(a.text(0)?.chars().count()),
        "UPPER" => text(a.text(0)?.to_uppercase()),
        "LOWER" => text(a.text(0)?.to_lowercase()),
        "PROPER" => {
            let mut out = String::new();
            let mut start = true;
            for c in a.text(0)?.chars() {
                if start {
                    out.extend(c.to_uppercase());
                } else {
                    out.extend(c.to_lowercase());
                }
                start = !c.is_alphabetic();
            }
            text(out)
        }
        "TRIM" => text(a.text(0)?.split_whitespace().collect::<Vec<_>>().join(" ")),
        "SUBSTITUTE" => {
            let (s, from, to) = (a.text(0)?, a.text(1)?, a.text(2)?);
            if from.is_empty() {
                return text(s);
            }
            let hits = s.matches(&from).count();
            let kept = s.len() - hits * from.len();
            check_len(kept.saturating_add(hits.saturating_mul(to.len())))?;
            text(s.replace(&from, &to))
        }
        "REPT" => {
            let (s, n) = (a.text(0)?, usize::try_from(a.int(1)?).map_err(|_| BAD)?);
            check_len(s.len().saturating_mul(n))?;
            text(s.repeat(n))
        }
        "FIND" | "SEARCH" => {
            let fold = |s: String| {
                if name == "SEARCH" {
                    s.to_lowercase()
                } else {
                    s
                }
            };
            let (what, s) = (fold(a.text(0)?), fold(a.text(1)?));
            let start = if a.has(2) { a.int(2)? } else { 1 };
            if start < 1 {
                return Err(BAD);
            }
            let skip = start as usize - 1;
            let rest: String = s.chars().skip(skip).collect();
            let at = rest.find(&what).ok_or(BAD)?;
            count(skip + rest[..at].chars().count() + 1)
        }
        "EXACT" => Ok(Value::Bool(a.text(0)? == a.text(1)?)),
        "VALUE" => num(a.val(0)?.as_num()?),
        "TEXT" => {
            let v = a.val(0)?;
            let pat = a.text(1)?;
            match v.as_num() {
                Ok(n) => text(format_pattern(n, &pat)),
                Err(_) => text(v.as_text()?.to_string()),
            }
        }

        // Dates
        "TODAY" => {
            env.observe(Clock::Day);
            num(env.now.floor())
        }
        "NOW" => {
            env.observe(Clock::Second);
            num(env.now)
        }
        "DATE" => {
            let (y, m, d) = (a.int(0)?, a.int(1)?, a.int(2)?);
            let y = if (0..1900).contains(&y) { y + 1900 } else { y };
            if y.abs() > 9999 || m.abs() > 120_000 {
                return Err(ErrorKind::Num);
            }
            let s = date::serial(y, m, d);
            civil(s)?;
            num(s)
        }
        "YEAR" => num(civil(a.num(0)?)?.0 as f64),
        "MONTH" => num(civil(a.num(0)?)?.1 as f64),
        "DAY" => num(civil(a.num(0)?)?.2 as f64),
        "HOUR" => num(f64::from(date::minutes(a.num(0)?) / 60)),
        "MINUTE" => num(f64::from(date::minutes(a.num(0)?) % 60)),
        "WEEKDAY" => {
            let serial = a.num(0)?;
            civil(serial)?;
            let day = date::weekday(serial);
            match a.num_or(1, 1.0)? as i64 {
                1 => num((day + 1) as f64),
                2 => num(((day + 6) % 7 + 1) as f64),
                3 => num(((day + 6) % 7) as f64),
                _ => Err(ErrorKind::Num),
            }
        }
        "DAYS" => num(a.num(0)?.floor() - a.num(1)?.floor()),
        "EDATE" => num(add_months(a.num(0)?, a.int(1)?)?),
        "EOMONTH" => {
            let (y, m, _) = civil(add_months(a.num(0)?, a.int(1)?)?)?;
            num(date::serial(y, m + 1, 0))
        }
        "NETWORKDAYS" => {
            let (s, e) = (a.num(0)?.floor(), a.num(1)?.floor());
            let (lo, hi) = (s.min(e), s.max(e));
            civil(lo)?;
            civil(hi)?;
            let days = hi - lo + 1.0;
            let weeks = (days / 7.0).floor();
            let rest = (0..(days - weeks * 7.0) as i64)
                .filter(|i| !matches!(date::weekday(lo + *i as f64), 0 | 6))
                .count();
            num((weeks * 5.0 + rest as f64) * if s > e { -1.0 } else { 1.0 })
        }

        // Money
        "PMT" => {
            let (rate, n, pv, fv) = (a.num(0)?, a.num(1)?, a.num(2)?, a.num_or(3, 0.0)?);
            if n == 0.0 {
                return Err(ErrorKind::Num);
            }
            if rate == 0.0 {
                return num(-(pv + fv) / n);
            }
            let g = (1.0 + rate).powf(n);
            num(-rate * (pv * g + fv) / (g - 1.0))
        }
        "FV" => {
            let (rate, n, pmt, pv) = (a.num(0)?, a.num(1)?, a.num(2)?, a.num_or(3, 0.0)?);
            if rate == 0.0 {
                return num(-(pv + pmt * n));
            }
            let g = (1.0 + rate).powf(n);
            num(-(pv * g + pmt * (g - 1.0) / rate))
        }
        "PV" => {
            let (rate, n, pmt, fv) = (a.num(0)?, a.num(1)?, a.num(2)?, a.num_or(3, 0.0)?);
            if rate == 0.0 {
                return num(-(fv + pmt * n));
            }
            let g = (1.0 + rate).powf(n);
            num(-(fv + pmt * (g - 1.0) / rate) / g)
        }
        "NPV" => {
            let rate = a.num(0)?;
            if rate == -1.0 {
                return Err(ErrorKind::Div0);
            }
            num(a
                .nums(1)?
                .iter()
                .enumerate()
                .map(|(i, n)| n / (1.0 + rate).powi(i as i32 + 1))
                .sum())
        }
        // Known by name but called with the wrong number of arguments.
        "COUNTIF" | "SUMIF" | "AVERAGEIF" => Err(BAD),
        _ => Err(ErrorKind::Name),
    }
}

/// A formula that lands on an empty cell reads 0, as `=A1` does.
fn zero_if_empty(v: Value) -> Res<Value> {
    Ok(if v == Value::Empty {
        Value::Num(0.0)
    } else {
        v
    })
}

fn random(env: &Env<'_>) -> f64 {
    let mut x = env.seed.get() | 1;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    env.seed.set(x);
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// The common `TEXT` patterns: date codes, `0.00`, `#,##0`, `$`, and `%`.
fn format_pattern(n: f64, pat: &str) -> String {
    let lower = pat.to_ascii_lowercase();
    if lower.contains(['y', 'd']) || lower.contains("mm") {
        return date::pattern(n, pat)
            .unwrap_or_else(|| display(&Value::Num(n), Format::Auto, None));
    }
    let Some(start) = pat.find(['0', '#']) else {
        return display(&Value::Num(n), Format::Auto, None);
    };
    let end = pat.rfind(['0', '#']).map_or(start, |i| i + 1);
    let (prefix, digits, suffix) = (&pat[..start], &pat[start..end], &pat[end..]);
    let n = if suffix.contains('%') { n * 100.0 } else { n };
    let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
    let mut s = grouped(n.abs(), frac.len());
    if !whole.contains(',') {
        s = s.replace(',', "");
    }
    while frac.ends_with('#')
        && s.contains('.')
        && s.ends_with('0')
        && s.len() - s.find('.').unwrap_or(0) - 1 > frac.matches('0').count()
    {
        s.pop();
    }
    let s = s.trim_end_matches('.');
    let min = whole.matches('0').count();
    let have = s.split('.').next().map_or(0, str::len);
    let pad = "0".repeat(min.saturating_sub(have));
    let sign = if n < 0.0 && s.bytes().any(|b| matches!(b, b'1'..=b'9')) {
        "-"
    } else {
        ""
    };
    format!("{sign}{prefix}{pad}{s}{suffix}")
}
