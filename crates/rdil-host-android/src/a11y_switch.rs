//! TalkBack's bridge where the app asked for it (the `accessibility` feature), and nothing
//! at all where it did not.

#[cfg(feature = "accessibility")]
#[path = "a11y.rs"]
mod a11y;

#[cfg(feature = "accessibility")]
pub(crate) use a11y::{init, push};

/// No bridge: nothing reads `Accessible.name` or `.description`, so nothing works them out.
#[cfg(not(feature = "accessibility"))]
pub(crate) fn init() {}

#[cfg(not(feature = "accessibility"))]
pub(crate) fn push(cx: &mut rdil_ui::Cx, _: &rdil_ui::Ctx, _: &mut dyn rdil_ui::registry::AnyComponent) -> bool {
    if cx.tree.names_wanted() {
        cx.tree.set_names_wanted(false);
    }
    false
}
