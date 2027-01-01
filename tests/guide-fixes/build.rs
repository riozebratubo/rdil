//! DIL's tests/guide-fixes, compiled by rdilc: every `expect: ok` compiler case (DIL
//! syntax-checked their C++ with clang; here they are compiled), c09 with
//! --accessibility as its flags line says; the runtime probes (runtime/, with hooks and
//! accessibility: runtime_test.rs); and the DIL TestCases, c12's and delegate_tap's
//! (dil_cases.rs).

fn main() {
    use rdilc::build::{app, Options};
    // four apps, each in an OUT_DIR folder of its own (lib.rs and the test include them)
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=compiler/cases/lib/counter.dil");
    app(&["compiler/cases/c01_translate_in_text.dil", "compiler/cases/c02_animate_contenty.dil", "compiler/cases/c02b_behavior_contenty.dil", "compiler/cases/c03_twoway_row_no_index.dil", "compiler/cases/c04_log_in_called_function.dil", "compiler/cases/c04b_log_in_routed_function.dil", "compiler/cases/c05_language_prop.dil", "compiler/cases/c06_derived_slot.dil", "compiler/cases/c07_slot_only.dil", "compiler/cases/c07b_slot_nested.dil", "compiler/cases/c07c_struct_literal.dil", "compiler/cases/c11_state_ternary.dil", "compiler/cases/c13_slot_handler.dil", "compiler/cases/c13b_slot_changed.dil", "compiler/cases/c13c_guide_sync2.dil", "compiler/cases/c14_review_0101.dil"], &Options { out_sub: "plain".into(), ..Default::default() });
    app(&["compiler/cases/c09_instance_keeps_role.dil"], &Options { out_sub: "a11y".into(), accessibility: true, ..Default::default() });
    app(&["runtime/pages.dil", "runtime/elide_probe.dil", "runtime/tumbler_probe.dil", "runtime/limits_probe.dil", "runtime/populate.dil"], &Options { out_sub: "rt".into(), hooks: true, accessibility: true, ..Default::default() });
    app(&["compiler/cases/c12_testcase_inner_id.dil", "runtime/delegate_tap.test.dil"], &Options { out_sub: "tc".into(), hooks: true, ..Default::default() });
}
