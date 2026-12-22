//! An animation read a frame at a time (dil_frames.h).
//!
//! What GIF, animated WebP and animated AVIF come to: a canvas the size of the picture, and
//! a way to move it on to the next frame. Only the frame being made is held, so a long GIF
//! costs a canvas, not a canvas per frame. Going back means starting again from the first
//! frame, which is what rewind() is for.

/// A file's bytes, held: in the binary, or read while running and shared. What a reader that
/// outlives the call that opened it reads from (an AnimatedImage's, on the decode workers).
#[derive(Clone, Debug)]
pub enum Bytes {
    Static(&'static [u8]),
    Shared(std::sync::Arc<Vec<u8>>),
}

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        match self {
            Bytes::Static(b) => b,
            Bytes::Shared(b) => b,
        }
    }
}

/// What every reader keeps: its size, each frame's delay, the canvas, and which frame the
/// canvas holds (-1 before the first).
#[derive(Debug, Default)]
pub struct FrameState {
    pub width: i32,
    pub height: i32,
    pub delays: Vec<i32>,
    pub canvas: Vec<u8>,
    pub index: i32,
}

pub trait FrameReader {
    fn state(&self) -> &FrameState;

    /// Makes the next frame, or the first one again after the last. Err leaves the canvas
    /// not to be used.
    fn next(&mut self) -> Result<(), String>;

    /// Back to before the first frame: the next next() makes frame 0.
    fn rewind(&mut self);

    fn width(&self) -> i32 {
        self.state().width
    }
    fn height(&self) -> i32 {
        self.state().height
    }
    /// How many frames there are, known as soon as the reader is open.
    fn frame_count(&self) -> i32 {
        self.state().delays.len() as i32
    }
    fn delay_ms(&self, i: i32) -> i32 {
        usize::try_from(i).ok().and_then(|i| self.state().delays.get(i).copied()).unwrap_or(100)
    }
    /// The frame next() made last: width * height * 4 bytes of RGBA, already composed.
    /// Empty before the first next().
    fn canvas(&self) -> &[u8] {
        &self.state().canvas
    }
    fn index(&self) -> i32 {
        self.state().index
    }

    /// Moves on to frame `i`, rewinding first if it is behind. Frames in between are made
    /// and composed: that is the only way to know what frame `i` is.
    fn seek(&mut self, mut i: i32) -> Result<(), String> {
        if i < 0 || i >= self.frame_count() {
            i = 0;
        }
        if self.index() > i {
            self.rewind();
        }
        while self.index() != i {
            self.next()?;
        }
        Ok(())
    }
}

/// What every browser does with a frame delay too short to show: 100 ms. The one rule for
/// every format that animates.
pub fn shown_delay_ms(ms: i32) -> i32 {
    if ms <= 10 { 100 } else { ms }
}
