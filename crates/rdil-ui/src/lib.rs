// (a target with no operating system: the standard library is there, with a platform that
// does nothing behind it, and has to be asked for by name)
#![cfg_attr(target_os = "none", feature(restricted_std))]
//! rdil's device runtime (DIL's dil/runtime): everything a generated screen needs while it
//! runs -- the value types, the constraint-solving box model, the items, and what lays
//! them out and paints them.
//!
//! Built in slices. Here so far: the values, the item tree with its
//! incremental layout, and the containers that place each child where it says, anchors
//! included, the layouts, the positioners and StackLayout, painting with its caches, Text, Image with the shared
//! picture cache, and pointer input with TapHandler.

// Visual Studio and WinDbg read these types from the PDB (R15; LLDB has
// debugger/lldb/rdil_lldb.py).
#![debugger_visualizer(natvis_file = "../natvis/rdil_ui.natvis")]

// DIL's own shapes, kept (D2): `!(a > b)` says what a NaN does, and a function takes what
// its C++ counterpart takes.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::too_many_arguments)]

// (generated tables inside this crate name it as apps do: dynamic_kinds.rs)
extern crate self as rdil_ui;

pub mod builtins;
pub mod desktop;
pub mod container;
pub mod cx;
pub mod generated;
pub mod image;
pub mod drag;
pub mod fast;
pub mod flick;
pub mod fling;
pub mod focus;
mod frame_shown;
pub mod input;
pub mod model;
pub mod merge;
pub mod mousearea;
pub mod pinch;
pub mod spring;
pub mod animation;
pub mod anim;
pub mod easing;
pub mod mnemonic;
pub mod touch;
pub mod drop;
pub mod scrollbar;
pub mod shapes;
pub mod canvas;
pub mod custom;
pub mod painted;
pub mod grab;
pub mod dynamic;
mod dynamic_kinds;
pub mod layer;
pub mod loader;
pub mod created;
pub mod fontelems;
mod perspective;
pub mod globals;
pub mod side;
pub mod sight;
pub mod toast;
pub mod me;
pub mod call;
pub mod checkgroup;
/// LINKS / SHARE_IN: what other apps hand this one (R14h).
pub mod inbound;
pub mod swipe;
/// TASKBAR_PROGRESS: the progress bar on a window's taskbar button (R14h).
pub mod taskbar;
pub mod tip;
pub mod expressive;
pub mod colorpick;
pub mod glow;
pub mod nav;
pub mod navigator;
pub mod menubar;
pub mod phase;
/// What every host's frame loop does the same way: the frame log, the pace trace and the
/// debug switches.
pub mod hostloop;
pub mod pick;
pub mod file_dialog;
pub mod toolbar;
pub mod dyncolor;
pub mod signals;
/// rdil's log, for generated code's console.log
pub use rdil_core::keys;
pub use rdil_core::log;
pub use rdil_render::font::use_sdf_text;
pub mod reflect;
pub mod json_struct;
pub mod inspect;
pub mod registry;
pub mod screen;
pub mod popup;
pub mod settings;
pub mod window;
pub mod groupmodel;
pub mod treeproxy;
pub mod sortfilter;
pub use generated::Component;
pub mod item;
pub mod listview;
pub mod gridview;
pub mod tableview;
pub mod tablemodel;
pub mod treemodel;
pub mod pathview;
pub mod view_transition;
pub mod layouts;
pub mod paint;
pub mod pictures;
pub mod text;
pub mod textbuffer;
pub mod input_mask;
pub mod validator;
pub mod textinput;
pub mod textlink;
pub mod timer;
pub mod a11y;
pub mod app_window;
pub mod icons;
pub mod values;
pub mod value_types;

pub use container::{Container, Panel};
pub use cx::Cx;
pub use paint::{GradientDef, GradientStopDef, Matrix4x4, PaintCacheCounters, PaintMismatch, TransformStep, paint_mix};
pub mod tap;
pub use focus::{KeyEvent, KeyNavigation, KeysAttached, Shortcut};
pub mod wheel;
pub use input::{Args, DragHandler, Fire, Handler, HandlerId, HandlerKind, HoverHandler, InputEvent, InputKind, MouseArea, PinchHandler, PointerDevice, TapHandler, TapPolicy, WheelHandler, route_input};
pub use image::{Animated, Border, FillMode, Image, ImageId, TileMode};
pub use pictures::{ImageStatus, PictureId};
pub use text::{Capitalization, Markup, Text, TextId, TextStyle};
pub use layouts::{Axis, BoxLayout, Flow, Grid, GridLayout, Positioner, StackLayout};
pub use item::{AnchorLine, AnchorMotion, AnchorRef, AnchorTarget, Anchors, ItemId, Kind, LayoutAttached, LayoutEnv, LayoutMismatch, Node, Tree, UNSET_MARGIN};
pub use values::{Align, Color, Constraints, Ctx, Rect, SessionId, Size, SizeMode, TransformOrigin, UNBOUNDED, Vec2, affine, bounded, clampf, fit};
