//! One watched item under 16 nested paint caches is one entry in each recording's watch
//! list (an app's phone OOM, 2026-10-18) -- DIL's
//! an app's suite, against screens/watch-probe.dil.
//! In DIL it FAILED without the innermost-only note_watch / note_watch_list: the outermost
//! list held 2^15 entries, and an app's deeper tree gigabytes. rdil-ui's paint.rs has
//! the same innermost-only noting, and a second guard DIL did not: a recording is not made
//! in the frame a recording under it was (one level a frame), so noting into every open
//! recording still keeps 1 here (checked 2026-12-13). The case guards the outcome.
//! docs/debugging/DEBUGGING_A_LAYOUT_BUG.md, step 12.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::watch_probe::WatchProbe;

rdil_test!(PaintWatch, one_entry_per_watched_item_however_deep, {
    rdil_test_controls::install_font();
    let mut s: Screen<WatchProbe> = Screen::with(ScreenOptions { width: 400.0, height: 300.0, scale: 1.0, ..Default::default() });
    // watch_max is the most since the counts started
    s.cx().tree.reset_paint_cache_counters();
    for i in 0..20 {
        s.call_with(|k, cx, c| k.set_tick(cx, c, i));
        s.frames(1);
    }
    let k = s.cx().tree.paint_cache_counters();
    println!("  recorded {}, replayed {}, most kept {}", k.recorded, k.replayed, k.watch_max);
    expect2!(k.recorded > 0, format!("the containers earned recordings ({} made)", k.recorded));
    expect2!((1..=2).contains(&k.watch_max), format!("a recording keeps the TextInput once (most kept: {})", k.watch_max));
});

rdil_test_main!();
