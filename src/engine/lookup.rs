//! Exact matches against a range shared by many formulas. All its dependencies have
//! finished when the first lookup runs. The indexes live for this calculation only.

use std::collections::HashMap;

use super::eval::{Clock, Env, Res};
use super::parse::Expr;
use super::refs::Rect;
use super::value::{ErrorKind, Value};

// On short ranges and sheets with just a few searches, scanning is cheaper.
const MIN_KEYS: u32 = 32;
const MIN_SEARCHES: u32 = 28;
const MAX_LABEL: usize = 4096;

pub(super) fn eligible(keys: Rect, want: &Value) -> bool {
    if keys.cols().max(keys.rows()) < MIN_KEYS {
        return false;
    }
    match want {
        Value::Text(s) => s.len() <= MAX_LABEL,
        Value::Num(_) => true,
        _ => false,
    }
}

#[derive(Default)]
struct Demand {
    expected: u32,
    searches: u32,
    distance: u32,
}

pub(super) struct Lookups {
    pending: HashMap<Rect, Demand>,
    // Remember failed builds too, so an oversized range is tried only once.
    indexes: HashMap<Rect, Option<Index>>,
    budget: usize,
}

impl Lookups {
    pub(super) fn new(cells: usize) -> Self {
        Self {
            pending: HashMap::new(),
            indexes: HashMap::new(),
            budget: cells
                .saturating_mul(192)
                .clamp(256 * 1024, 16 * 1024 * 1024),
        }
    }

    fn demand(&mut self, r: Rect) -> &mut Demand {
        // Sliding windows may use a different range in every row. Forgetting
        // these estimates can only delay indexing, never change a result.
        if self.pending.len() >= 512 && !self.pending.contains_key(&r) {
            self.pending.clear();
        }
        self.pending.entry(r).or_default()
    }

    /// Count simple calls while collecting formulas. Nested lookups can still
    /// earn an index through actual searches, without walking unused branches.
    pub(super) fn count(&mut self, expr: &Expr, used: (u32, u32)) {
        let Expr::Call(name, args, _) = expr else {
            return;
        };
        let Some(Expr::Ref(keys)) = args.get(1) else {
            return;
        };
        let mut r = keys.rect();
        let exact = |i: usize| matches!(args.get(i), Some(Expr::Num(0.0) | Expr::Bool(false)));
        match name.as_ref() {
            "XLOOKUP" => {}
            "MATCH" if exact(2) => {}
            "VLOOKUP" if exact(3) => r.max.col = r.min.col,
            "HLOOKUP" if exact(3) => r.max.row = r.min.row,
            _ => return,
        }
        match &args[0] {
            Expr::Num(_) | Expr::Ref(_) => {}
            Expr::Str(s) if s.len() <= MAX_LABEL && !s.contains(['*', '?']) => {}
            _ => return,
        }
        if let Some(r) = r.clip(used)
            && r.cols().max(r.rows()) >= MIN_KEYS
        {
            self.demand(r).expected += 1;
        }
    }

    pub(super) fn position(
        &mut self,
        env: &Env,
        r: Rect,
        want: &Value,
        scan: impl FnOnce() -> Res<u32>,
    ) -> Res<u32> {
        if let Some(index) = self.indexes.get(&r) {
            return index.as_ref().map_or_else(scan, |i| i.find(env, want));
        }
        if self.budget == 0 || self.indexes.len() >= 128 {
            return scan();
        }
        let span = r.cols().max(r.rows());
        let d = self.demand(r);
        // Require roughly four full scans of work. First-row hits contribute
        // no distance and don't mask subsequent expensive searches.
        if d.expected.max(d.searches) < MIN_SEARCHES || d.distance < 4 * span {
            let result = scan();
            let distance = result.map_or(span, |i| i + 1);
            if distance >= 8 {
                d.searches = d.searches.saturating_add(1);
                d.distance = d.distance.saturating_add(distance);
            }
            return result;
        }
        let index = Index::build(env, r, &mut self.budget);
        let result = index.as_ref().map_or_else(scan, |i| i.find(env, want));
        self.indexes.insert(r, index);
        result
    }
}

// A scan observes every nonempty cell through the first match, even cells
// of another type. A miss observes the whole range.
type Hit = (u32, Clock);

#[derive(Default)]
struct Index {
    text: HashMap<Box<str>, Hit>,
    numbers: Vec<(f64, Hit)>,
    clock: Clock,
}

impl Index {
    #[cold]
    fn build(env: &Env, r: Rect, budget: &mut usize) -> Option<Self> {
        let mut index = Self::default();
        let mut remaining = *budget;
        for (p, cell) in env.cells(r) {
            index.clock = index.clock.max(cell.clock);
            let hit = (p.row - r.min.row + (p.col - r.min.col), index.clock);
            // Charge space before allocating, including duplicates, spare
            // capacity, and potentially expanding lowercase text.
            let cost = match &cell.value {
                Value::Num(_) => 32,
                Value::Text(s) if s.len() <= MAX_LABEL => 128 + 3 * s.len(),
                Value::Text(_) => return None,
                _ => continue,
            };
            remaining = remaining.checked_sub(cost)?;
            match &cell.value {
                Value::Num(n) => index.numbers.push((*n, hit)),
                Value::Text(s) => {
                    index
                        .text
                        .entry(s.to_lowercase().into_boxed_str())
                        .or_insert(hit);
                }
                _ => unreachable!(),
            }
        }
        let nums = &mut index.numbers;
        nums.sort_unstable_by(|(a, i), (b, j)| a.total_cmp(b).then(i.cmp(j)));
        nums.dedup_by(|a, b| a.0.to_bits() == b.0.to_bits());
        if nums.len() < nums.capacity() / 2 {
            nums.shrink_to_fit();
        }
        *budget = remaining;
        Some(index)
    }

    fn find(&self, env: &Env, want: &Value) -> Res<u32> {
        let hit = match want {
            Value::Text(s) => self.text.get(s.to_lowercase().as_str()).copied(),
            Value::Num(_) => {
                // Tolerant equality isn't transitive. Keep distinct numbers,
                // then take the earliest row among all matches for this key.
                let start = self
                    .numbers
                    .partition_point(|(n, _)| Value::Num(*n).compare(want).is_lt());
                self.numbers[start..]
                    .iter()
                    .take_while(|(n, _)| Value::Num(*n).compare(want).is_eq())
                    .map(|&(_, hit)| hit)
                    .min()
            }
            _ => unreachable!(),
        };
        env.observe(hit.map_or(self.clock, |(_, clock)| clock));
        hit.map(|(i, _)| i).ok_or(ErrorKind::NA)
    }
}
