//! The row component and its TestCase, compiled with reflection (`hooks`) so a test finds
//! elements and spies on callbacks: DIL's `dil_add_test(... DIL ui/habit_row.dil
//! habit_row.test.dil)`.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let opt = rdilc::build::Options { hooks: true, ..Default::default() };
    rdilc::build::app(&["../ui/habit_row.dil", "habit_row.test.dil"], &opt);
}
