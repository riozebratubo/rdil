//! What a platform's audio device takes and gives (rdil-audio's backends: wasapi.rs,
//! android/aaudio.rs).

/// How fast and how far the stream is wanted (rdil-audio's Latency).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Latency {
    Normal,
    Low,
    PowerSaving,
}

/// What the stream got.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Granted {
    pub sample_rate: i32,
    pub channels: i32,
    pub buffer_frames: i32,
    pub latency_ms: f64,
}

/// Fills `frames` interleaved frames of `channels` (the buffer, frames, channels).
pub type RenderFn = Box<dyn FnMut(&mut [f32], usize, usize) + Send>;
/// Hears captured frames (the samples, frames, channels).
pub type CaptureFn = Box<dyn FnMut(&[f32], usize, usize) + Send>;

/// The stream's callbacks, on its own thread: render fills `frames` interleaved frames of
/// `channels`; capture hears them; moved hears the new numbers after a device change.
pub struct Callbacks {
    pub render: Option<RenderFn>,
    pub capture: Option<CaptureFn>,
    pub moved: Option<Box<dyn FnMut(Granted) + Send>>,
}

