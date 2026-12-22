//! A model filled from a query's or a request's rows (DIL's dil_net_req_model.h, which
//! .req and .qry share): replaced whole ([`ReqModel::assign`]), or merged by a key so a
//! view keeps its place ([`merge_model`]: rows kept under the same key are moved and
//! updated, the rest inserted and removed).

/// What `merge_model` needs of a model.
pub trait MergeTarget<Row> {
    fn count(&self) -> usize;
    fn row(&self, i: usize) -> &Row;
    fn insert(&mut self, at: usize, row: Row);
    fn move_row(&mut self, from: usize, to: usize);
    fn set(&mut self, at: usize, row: Row);
    fn remove(&mut self, at: usize, n: usize);
}

/// A model a `result json array ... into model` fills: replaced whole without a `key`.
pub trait ReqModel<Row>: MergeTarget<Row> {
    fn assign(&mut self, rows: Vec<Row>);
}

/// The model becomes `rows`, keeping what it held under the same key (moved, updated)
/// rather than taking everything out and putting it back: a view keeps its place.
pub fn merge_model<Row: Clone, K: Ord + Clone, M: MergeTarget<Row>>(m: &mut M, rows: Vec<Row>, key: impl Fn(&Row) -> K) {
    use std::collections::BTreeMap;
    let n = rows.len();
    if n > 0 {
        let old = m.count();
        let mut of: BTreeMap<K, Vec<usize>> = BTreeMap::new();
        for r in 0..old {
            of.entry(key(m.row(r))).or_default().push(r);
        }
        let mut used: BTreeMap<K, usize> = BTreeMap::new();
        // a Fenwick tree of which old rows are still waiting below each index
        let mut t = vec![0i64; old + 1];
        for i in 1..=old {
            t[i] += 1;
            let up = i + (i & i.wrapping_neg());
            if up <= old {
                t[up] += t[i];
            }
        }
        let take = |t: &mut Vec<i64>, r: usize| {
            let mut i = r + 1;
            while i < t.len() {
                t[i] -= 1;
                i += i & i.wrapping_neg();
            }
        };
        let before = |t: &Vec<i64>, r: usize| {
            let (mut s, mut i) = (0i64, r);
            while i > 0 {
                s += t[i];
                i -= i & i.wrapping_neg();
            }
            s as usize
        };
        for (i, row) in rows.into_iter().enumerate() {
            let want = key(&row);
            let mut r = None;
            if let Some(list) = of.get(&want) {
                let u = used.entry(want.clone()).or_insert(0);
                if *u < list.len() {
                    r = Some(list[*u]);
                    *u += 1;
                }
            }
            let Some(r) = r else {
                m.insert(i, row);
                continue;
            };
            let at = i + before(&t, r);
            take(&mut t, r);
            if at != i {
                m.move_row(at, i);
            }
            m.set(i, row);
        }
    }
    if m.count() > n {
        let extra = m.count() - n;
        m.remove(n, extra);
    }
}

/// merge_model() for a key with `==` and no order (DIL's merge_scan, which C++ picks by
/// itself): each answer row looks for its key along the rest of the model. O(n * m).
pub fn merge_model_eq<Row: Clone, K: PartialEq, M: MergeTarget<Row>>(m: &mut M, rows: Vec<Row>, key: impl Fn(&Row) -> K) {
    let n = rows.len();
    for (i, row) in rows.into_iter().enumerate() {
        let want = key(&row);
        match (i..m.count()).find(|&j| key(m.row(j)) == want) {
            None => m.insert(i, row),
            Some(at) => {
                if at != i {
                    m.move_row(at, i);
                }
                m.set(i, row);
            }
        }
    }
    if m.count() > n {
        let extra = m.count() - n;
        m.remove(n, extra);
    }
}
