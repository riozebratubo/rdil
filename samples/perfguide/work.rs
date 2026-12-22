//! The slow "rank" job of step 5 (DIL's src/work.h and work.cpp): the same work on the
//! frame thread, and on a thread of its own. What it reports goes into the `Work` global
//! (perfguide.dil).

use crate::perfguide::Work;
use rdil_ui::Cx;
use std::time::Instant;

// Deliberately expensive: ten thousand rounds of hashing per row, a few hundred
// milliseconds for 2000 rows on a desktop.
pub fn score_all(query: &str, rows: i32) -> i64 {
    let mut total: i64 = 0;
    for r in 0..rows {
        let mut h: u32 = 2166136261 ^ r as u32;
        for _ in 0..10000 {
            for ch in query.bytes() {
                h ^= u32::from(ch);
                h = h.wrapping_mul(16777619);
            }
        }
        total += i64::from(h & 0xff);
    }
    total
}

fn ms_since(t0: Instant) -> f64 {
    t0.elapsed().as_secs_f64() * 1000.0
}

pub fn rank_blocking(cx: &mut Cx, query: &str, rows: i32) {
    let t0 = Instant::now();
    let score = score_all(query, rows);
    Work::set_score(cx, score as i32);
    Work::set_ms(cx, ms_since(t0));
}

pub fn rank_async(cx: &mut Cx, query: &str, rows: i32) {
    if Work::busy(cx) {
        return;
    }
    Work::set_busy(cx, true);
    let poster = rdil_core::PostHost::posted(cx).poster();
    let query = query.to_string();
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let score = score_all(&query, rows);
        let ms = ms_since(t0);
        // Back on the frame thread, at the top of the next frame.
        poster.post(move |cx: &mut Cx| {
            Work::set_score(cx, score as i32);
            Work::set_ms(cx, ms);
            Work::set_busy(cx, false);
        });
    });
}
