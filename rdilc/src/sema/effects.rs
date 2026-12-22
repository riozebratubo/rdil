//! A ShaderEffect's kind of its own (dil_sema.cpp's EffectKindInfo and effect_kinds()):
//! what its shader declares, as properties of the kind `ShaderEffect#<n>`.
//!
//! Filled by canonical_kinds() (Sema::effect_kind) before anything looks a property up, and
//! never changed after, so the specs stay put for the run.

use super::*;
use crate::glsl::EffectIface;
use std::cell::RefCell;
use std::collections::BTreeMap;

/// What one ShaderEffect kind declares.
#[derive(Clone, Debug, Default)]
pub struct EffectKindInfo {
    pub iface: EffectIface,
    /// the fragment's text without its declarations
    pub stripped: String,
    /// ...and the vertex stage's
    pub vstripped: String,
    /// effect_interface()'s error, reported where the effect is checked
    pub error: String,
    pub error_loc: crate::diag::Loc,
    pub specs: Vec<SpecRef>,
}

thread_local! {
    static EFFECT_KINDS: RefCell<BTreeMap<String, &'static EffectKindInfo>> = const { RefCell::new(BTreeMap::new()) };
}

pub fn register_effect_kind(kind: &str, info: EffectKindInfo) {
    let info: &'static EffectKindInfo = Box::leak(Box::new(info));
    EFFECT_KINDS.with(|m| m.borrow_mut().insert(kind.to_string(), info));
}

pub fn effect_kind_info(kind: &str) -> Option<&'static EffectKindInfo> {
    EFFECT_KINDS.with(|m| m.borrow().get(kind).copied())
}

/// A property of a ShaderEffect kind of its own, by name.
pub fn effect_kind_spec(kind: &str, name: &str) -> Option<SpecRef> {
    effect_kind_info(kind).and_then(|k| k.specs.iter().copied().find(|p| p.name == name))
}

/// A string kept for the run (a spec's name or field, which dilc keeps in the kind).
pub fn keep(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}
