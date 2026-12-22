//! `std::sort` as Microsoft's STL does it (algorithm and __msvc_heap_algorithms.hpp, MSVC
//! 14.50; the STL is Apache-2.0 WITH LLVM-exception): introsort -- insertion sort up to 32
//! elements, a median guess (Tukey's ninther past 40) and a three-way partition about it, heap
//! sort after 1.5 log2(n) divisions.
//!
//! Not stable, and what it does with equal elements is this algorithm's own: DIL's path fill
//! sorts edges and crossings with ties, the order of the tied ones decides the trapezoids it
//! writes, and DIL's goldens come from its MSVC build. Re-written here step for step so the
//! same input comes out in the same order.

const ISORT_MAX: usize = 32;

/// Sorts `v` by `less`, as MSVC's std::sort(v.begin(), v.end(), less) would.
pub fn sort_by<T: Copy>(v: &mut [T], less: impl Fn(&T, &T) -> bool) {
    let n = v.len();
    if n <= ISORT_MAX {
        insertion_sort(v, 0, n, &less);
        return;
    }
    // More than that and it is places that are sorted, by the one copy of the rest there is:
    // each comparison is between the same two elements, so the order is the same.
    let mut at: Vec<u32> = (0..n as u32).collect();
    sort_places(&mut at, &|a, b| less(&v[*a as usize], &v[*b as usize]));
    let was = v.to_vec();
    for (to, from) in v.iter_mut().zip(at) {
        *to = was[from as usize];
    }
}

#[inline(never)]
fn sort_places(at: &mut [u32], less: &dyn Fn(&u32, &u32) -> bool) {
    let n = at.len();
    sort_unchecked(at, 0, n, n as isize, &|a: &u32, b: &u32| less(a, b));
}

fn insertion_sort<T: Copy>(v: &mut [T], first: usize, last: usize, less: &impl Fn(&T, &T) -> bool) {
    if first == last {
        return;
    }
    let mut mid = first + 1;
    while mid != last {
        let val = v[mid];
        if less(&val, &v[first]) {
            // a new earliest element: to the front
            v.copy_within(first..mid, first + 1);
            v[first] = val;
        } else {
            let mut hole = mid;
            let mut prev = hole - 1;
            while less(&val, &v[prev]) {
                v[hole] = v[prev];
                hole = prev;
                prev -= 1;
            }
            v[hole] = val;
        }
        mid += 1;
    }
}

fn med3<T: Copy>(v: &mut [T], first: usize, mid: usize, last: usize, less: &impl Fn(&T, &T) -> bool) {
    if less(&v[mid], &v[first]) {
        v.swap(mid, first);
    }
    if less(&v[last], &v[mid]) {
        v.swap(last, mid);
        if less(&v[mid], &v[first]) {
            v.swap(mid, first);
        }
    }
}

fn guess_median<T: Copy>(v: &mut [T], first: usize, mid: usize, last: usize, less: &impl Fn(&T, &T) -> bool) {
    let count = last - first;
    if 40 < count {
        let step = (count + 1) >> 3;
        let two_step = step << 1;
        med3(v, first, first + step, first + two_step, less);
        med3(v, mid - step, mid, mid + step, less);
        med3(v, last - two_step, last - step, last, less);
        med3(v, first + step, mid, last - step, less);
    } else {
        med3(v, first, mid, last, less);
    }
}

/// Partitions [first, last) by the pivot at `pfirst`: (start, end) of the run equal to it.
fn partition_by_pivot<T: Copy>(v: &mut [T], first: usize, mut pfirst: usize, last: usize, less: &impl Fn(&T, &T) -> bool) -> (usize, usize) {
    let mut plast = pfirst + 1;
    while first < pfirst && !less(&v[pfirst - 1], &v[pfirst]) && !less(&v[pfirst], &v[pfirst - 1]) {
        pfirst -= 1;
    }
    while plast < last && !less(&v[plast], &v[pfirst]) && !less(&v[pfirst], &v[plast]) {
        plast += 1;
    }
    let mut gfirst = plast;
    let mut glast = pfirst;
    loop {
        while gfirst < last {
            if less(&v[pfirst], &v[gfirst]) {
                gfirst += 1;
                continue;
            } else if less(&v[gfirst], &v[pfirst]) {
                break;
            } else if plast != gfirst {
                v.swap(plast, gfirst);
                plast += 1;
            } else {
                plast += 1;
            }
            gfirst += 1;
        }
        while first < glast {
            let glast_prev = glast - 1;
            if less(&v[glast_prev], &v[pfirst]) {
                glast -= 1;
                continue;
            } else if less(&v[pfirst], &v[glast_prev]) {
                break;
            } else {
                pfirst -= 1;
                if pfirst != glast_prev {
                    v.swap(pfirst, glast_prev);
                }
            }
            glast -= 1;
        }
        if glast == first && gfirst == last {
            return (pfirst, plast);
        }
        if glast == first {
            // no room at the bottom: the pivot goes up
            if plast != gfirst {
                v.swap(pfirst, plast);
            }
            plast += 1;
            v.swap(pfirst, gfirst);
            pfirst += 1;
            gfirst += 1;
        } else if gfirst == last {
            // no room at the top: the pivot goes down
            glast -= 1;
            pfirst -= 1;
            if glast != pfirst {
                v.swap(glast, pfirst);
            }
            plast -= 1;
            v.swap(pfirst, plast);
        } else {
            glast -= 1;
            v.swap(gfirst, glast);
            gfirst += 1;
        }
    }
}

fn push_heap_by_index<T: Copy>(v: &mut [T], base: usize, mut hole: usize, top: usize, val: T, less: &impl Fn(&T, &T) -> bool) {
    let mut idx = hole.wrapping_sub(1) >> 1;
    while top < hole && less(&v[base + idx], &val) {
        v[base + hole] = v[base + idx];
        hole = idx;
        idx = hole.wrapping_sub(1) >> 1;
    }
    v[base + hole] = val;
}

fn pop_heap_hole_by_index<T: Copy>(v: &mut [T], base: usize, mut hole: usize, bottom: usize, val: T, less: &impl Fn(&T, &T) -> bool) {
    let top = hole;
    let mut idx = hole;
    let max_non_leaf = (bottom - 1) >> 1;
    while idx < max_non_leaf {
        // the hole down to the larger child
        idx = 2 * idx + 2;
        if less(&v[base + idx], &v[base + idx - 1]) {
            idx -= 1;
        }
        v[base + hole] = v[base + idx];
        hole = idx;
    }
    if idx == max_non_leaf && bottom % 2 == 0 {
        // only a child at the bottom
        v[base + hole] = v[base + bottom - 1];
        hole = bottom - 1;
    }
    push_heap_by_index(v, base, hole, top, val, less);
}

fn make_heap<T: Copy>(v: &mut [T], first: usize, last: usize, less: &impl Fn(&T, &T) -> bool) {
    let bottom = last - first;
    let mut hole = bottom >> 1;
    while hole > 0 {
        hole -= 1;
        let val = v[first + hole];
        pop_heap_hole_by_index(v, first, hole, bottom, val, less);
    }
}

fn sort_heap<T: Copy>(v: &mut [T], first: usize, mut last: usize, less: &impl Fn(&T, &T) -> bool) {
    while last - first >= 2 {
        // pop *first to *(last - 1) and reheap
        last -= 1;
        let val = v[last];
        v[last] = v[first];
        pop_heap_hole_by_index(v, first, 0, last - first, val, less);
    }
}

fn sort_unchecked<T: Copy>(v: &mut [T], mut first: usize, mut last: usize, mut ideal: isize, less: &impl Fn(&T, &T) -> bool) {
    loop {
        if last - first <= ISORT_MAX {
            insertion_sort(v, first, last, less);
            return;
        }
        if ideal <= 0 {
            make_heap(v, first, last, less);
            sort_heap(v, first, last, less);
            return;
        }
        let mid = first + ((last - first) >> 1);
        guess_median(v, first, mid, last - 1, less);
        let (m0, m1) = partition_by_pivot(v, first, mid, last, less);
        ideal = (ideal >> 1) + (ideal >> 2); // 1.5 log2(N) divisions
        if m0 - first < last - m1 {
            sort_unchecked(v, first, m0, ideal, less);
            first = m1;
        } else {
            sort_unchecked(v, m1, last, ideal, less);
            last = m0;
        }
    }
}

/// std::push_heap: the last element of `v` into the heap before it.
pub fn push_heap<T: Copy>(v: &mut [T], less: impl Fn(&T, &T) -> bool) {
    let count = v.len();
    if count >= 2 {
        let val = v[count - 1];
        push_heap_by_index(v, 0, count - 1, 0, val, &less);
    }
}

/// std::pop_heap: the heap's top to the end of `v`, the rest a heap again.
pub fn pop_heap<T: Copy>(v: &mut [T], less: impl Fn(&T, &T) -> bool) {
    let last = v.len();
    if last >= 2 {
        let l = last - 1;
        let val = v[l];
        v[l] = v[0];
        pop_heap_hole_by_index(v, 0, 0, l, val, &less);
    }
}

/// std::unique: keeps the first of each run of equal neighbours.
pub fn unique_by<T: Copy>(v: &mut Vec<T>, eq: impl Fn(&T, &T) -> bool) {
    if v.is_empty() {
        return;
    }
    let mut w = 0usize;
    for r in 1..v.len() {
        if !eq(&v[w], &v[r]) {
            w += 1;
            v[w] = v[r];
        }
    }
    v.truncate(w + 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_like_a_sort() {
        let mut seed = 12345u64;
        for n in [0usize, 1, 2, 5, 31, 32, 33, 40, 41, 100, 1000, 5000] {
            let mut v: Vec<u32> = (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    (seed >> 40) as u32 % 50
                })
                .collect();
            let mut w = v.clone();
            sort_by(&mut v, |a, b| a < b);
            w.sort();
            assert_eq!(v, w, "n = {n}");
        }
    }
}
