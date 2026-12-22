//! The headless host (DIL's dil_test_host.cpp, and the host its tests run in): the frame
//! loop's context with no window, a fixed scale, and a clock that is either the machine's
//! steady one or one a test moves by hand.
//!
//! It is rdil's one context type itself (`rdil_ui::Cx`, DECISIONS D26): a host owns a
//! `Cx`, and this host adds nothing to it. Nothing sleeps here and nothing is woken:
//! whoever holds a [`Headless`] turns the loop itself (`rdil_test::host_loop::pump`), so
//! asking for a frame is a note taken, not a wake-up.

/// The context of a headless frame loop: [`Headless::new`] on the machine's steady clock,
/// [`Headless::manual`] on one a test moves.
pub type Headless = rdil_ui::Cx;
