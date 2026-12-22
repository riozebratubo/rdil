//! A `for` of ShapePaths inside a Shape (an app's glyph.dil, R19): the Shape's paths are
//! its own ShapePath and then each copy's, and they follow the repeated list; each copy's
//! path flattens to something.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-runtime-models-views/shape_for

use rdil_test::screen::Screen;
use rdil_test::{expect_compare, rdil_test, rdil_test_main};
use rdil_test_runtime_models_views::shape_for::ShapeForTest;
use rdil_ui::reflect::Value;

fn paths(s: &mut Screen<ShapeForTest>) -> Vec<rdil_ui::ItemId> {
    let id = s.find("#shape").item().expect("the Shape");
    s.cx().tree.shape(id).map(|sh| sh.paths().to_vec()).unwrap_or_default()
}

fn flattened(s: &mut Screen<ShapeForTest>, path: rdil_ui::ItemId) -> usize {
    s.cx().tree.flatten_shape_path(path, 1.0).map_or(0, |p| usize::from(!p.empty()) * 3)
}

rdil_test!(ShapeFor, copies_are_the_shapes_paths, {
    let mut s: Screen<ShapeForTest> = Screen::new();
    s.settle(50);
    expect_compare!(s.prop("#sroot", "opsCount"), "2");
    let p = paths(&mut s);
    expect_compare!(p.len(), 3);
    for &sp in &p {
        let n = flattened(&mut s, sp);
        assert!(n >= 3, "a path with {n} points");
    }

    s.set_prop("#sroot", "count", Value::Int(4));
    s.settle(50);
    expect_compare!(paths(&mut s).len(), 5);

    s.set_prop("#sroot", "count", Value::Int(1));
    s.settle(50);
    let p = paths(&mut s);
    expect_compare!(p.len(), 2);
    let last = *p.last().unwrap();
    assert!(flattened(&mut s, last) >= 3);
});

rdil_test_main!();
