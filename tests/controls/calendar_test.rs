//! MonthGrid and DayOfWeekRow drawn as recorded, in the app's language (DIL's
//! tests/controls-core/calendar_dtest.cpp), against screens/calendar-test.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{rdil_test, rdil_test_main, verify2};
use rdil_test_controls::style::calendar_test::CalendarTest;
use rdil_ui::{Cx, ItemId};

fn kids(cx: &Cx, it: ItemId) -> Vec<ItemId> {
    (0..).map_while(|i| cx.tree.child_at(it, i)).collect()
}

fn text(cx: &Cx, it: Option<ItemId>) -> String {
    it.and_then(|t| cx.tree.text(t)).map_or_else(String::new, |t| t.text.clone())
}

/// The text a month cell shows: its Rectangle's first child.
fn day_text(cx: &Cx, cell: ItemId) -> String {
    text(cx, cx.tree.child_at(cell, 0))
}

/// The days the grid shows, as "30 31 1 2 ..." -- the same six rows are recorded.
fn days(s: &mut Screen<CalendarTest>) -> String {
    let grid = s.month_grid();
    let cx = s.cx();
    kids(cx, grid).into_iter().map(|c| day_text(cx, c)).collect::<Vec<_>>().join(" ")
}

fn names(s: &mut Screen<CalendarTest>) -> String {
    let row = s.weekdays();
    let cx = s.cx();
    kids(cx, row).into_iter().map(|c| text(cx, Some(c))).collect::<Vec<_>>().join(" ")
}

fn heading(s: &mut Screen<CalendarTest>) -> String {
    let h = s.heading();
    text(s.cx(), Some(h))
}

/// Every cell as wide as the others and every row as tall, seven to a row, side by side and
/// one row below the other. Empty when it holds; what failed otherwise.
fn cells_wrong(s: &mut Screen<CalendarTest>, what: &str) -> Option<String> {
    let grid = s.month_grid();
    let cx = s.cx();
    let cells: Vec<_> = kids(cx, grid).into_iter().map(|c| cx.tree.frame(c)).collect();
    if cells.len() != 42 {
        return None;
    }
    let first = cells[0];
    let mut equal = true;
    let mut placed = true;
    for (i, r) in cells.iter().enumerate() {
        equal = equal && (r.w - first.w).abs() < 0.01 && (r.h - first.h).abs() < 0.01;
        placed = placed && (r.x - first.x - (i % 7) as f32 * first.w).abs() < 0.05 && (r.y - first.y - (i / 7) as f32 * first.h).abs() < 0.05;
    }
    if !equal {
        return Some(format!("{what}: every cell the same size"));
    }
    if !placed {
        return Some(format!("{what}: seven to a row, six rows"));
    }
    if (first.w * 7.0 - 420.0).abs() >= 0.1 {
        return Some(format!("{what}: the seven cells fill the width ({})", first.w));
    }
    if first.h < 20.0 {
        return Some(format!("{what}: a cell is as tall as the delegate wants"));
    }
    None
}

rdil_test!(Calendar, month_grid, {
    rdil_text::i18n::set_language("en");
    rdil_test_controls::install_font();
    let mut s: Screen<CalendarTest> = Screen::with(ScreenOptions { width: 420.0, height: 400.0, scale: 1.0, dt: 0.016, start: 0.0 });
    s.frames(6);

    // September 2026 begins on a Tuesday; Sunday is the first day of the week in English,
    // so two days of August come first.
    let grid = s.month_grid();
    verify2!(kids(s.cx(), grid).len() == 42, "six weeks of cells");
    let d = days(&mut s);
    verify2!(d == "30 31 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 1 2 3 4 5 6 7 8 9 10", format!("September 2026, Sunday first (got '{d}')"));
    let n = names(&mut s);
    verify2!(n == "Sun Mon Tue Wed Thu Fri Sat", format!("the weekdays, Sunday first (got '{n}')"));
    let h = heading(&mut s);
    verify2!(h == "September 2026", format!("the month's name (got '{h}')"));
    let wrong = cells_wrong(&mut s, "September 2026");
    verify2!(wrong.is_none(), wrong.unwrap_or_default());
    // The grid with no month of its own shows this one, whichever it is.
    let this = s.this_month();
    verify2!(kids(s.cx(), this).len() == 42, "the grid left to itself has its cells");

    // German starts on Monday: the 1st is the second cell.
    rdil_text::i18n::set_language("de");
    s.frames(4);
    let n = names(&mut s);
    verify2!(n == "Mo Di Mi Do Fr Sa So", format!("the weekdays, Monday first (got '{n}')"));
    let d = days(&mut s);
    verify2!(d.get(..14) == Some("31 1 2 3 4 5 6"), format!("September 2026, Monday first (got '{d}')"));
    let h = heading(&mut s);
    verify2!(h == "September 2026", format!("the month's name in German (got '{h}')"));
    let wrong = cells_wrong(&mut s, "German");
    verify2!(wrong.is_none(), wrong.unwrap_or_default());

    // Brazilian Portuguese starts on Sunday.
    rdil_text::i18n::set_language("pt_BR");
    s.frames(4);
    let n = names(&mut s);
    verify2!(n == "dom. seg. ter. qua. qui. sex. sáb.", format!("the weekdays in Portuguese (got '{n}')"));
    let h = heading(&mut s);
    verify2!(h == "setembro 2026", format!("the month's name in Portuguese (got '{h}')"));
    rdil_text::i18n::set_language("en");
    s.frames(4);

    // February 2026 begins on a Sunday: a whole week of January comes before it, so that
    // there is always a day of the month before.
    s.call_with(|k, cx, c| {
        k.set_shown_month(cx, c, 1);
        k.set_shown_year(cx, c, 2026);
    });
    let d = days(&mut s);
    verify2!(d.get(..20) == Some("25 26 27 28 29 30 31"), format!("February 2026 has a week of January first (got '{d}')"));
    verify2!(kids(s.cx(), grid).len() == 42, "still six weeks");
    let h = heading(&mut s);
    verify2!(h == "February 2026", format!("the heading follows the month (got '{h}')"));
    let wrong = cells_wrong(&mut s, "February 2026");
    verify2!(wrong.is_none(), wrong.unwrap_or_default());

    // December: month + 1 of the shown one is January of the next year, and a grid that
    // shows it ends in the next year's days.
    s.call_with(|k, cx, c| {
        k.set_shown_month(cx, c, 11);
        k.set_shown_year(cx, c, 2026);
    });
    let d = days(&mut s);
    verify2!(d.ends_with("29 30 31 1 2 3 4 5 6 7 8 9"), format!("December 2026 ends in January (got '{d}')"));

    // A tap on a cell selects its date.
    s.call_with(|k, cx, c| {
        k.set_shown_month(cx, c, 8);
        k.set_shown_year(cx, c, 2026);
    });
    let cell = kids(s.cx(), grid)[2]; // the 1st
    let t = day_text(s.cx(), cell);
    verify2!(t == "1", format!("the cell tapped is the 1st (got '{t}')"));
    let f = s.cx().tree.frame(cell);
    let (x, y) = (f.x + f.w * 0.5, f.y + f.h * 0.5);
    s.press(1, x, y);
    s.frame();
    s.release(1, x, y);
    s.frames(2);
    verify2!(s.taps() == 1, format!("the tap arrived ({})", s.taps()));
    let sel = s.selected().clone();
    verify2!(sel.valid() && sel.day() == 1, format!("the 1st is what was chosen ({}-{}-{})", sel.year(), sel.month() + 1, sel.day()));
});

rdil_test_main!();
