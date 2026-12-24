use std::{
    io,
    ops::ControlFlow,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use crossbeam_channel::Receiver;
use render::{GpuImage, Renderer};

/// Frames decoded ahead; keeps memory use constant for animations of any length.
const FRAMES_AHEAD: usize = 3;
const RETRY_DELAY: Duration = Duration::from_millis(5);

/// Plays an animation in a loop, decoding on its own thread while it is needed.
#[derive(Debug)]
pub struct Player {
    frames: Receiver<(GpuImage, Duration)>,
    next_due: Option<Instant>,
    paused: bool,
    frames_shown: usize,
}

impl Player {
    pub fn start(bytes: Vec<u8>, renderer: Arc<Renderer>) -> io::Result<Self> {
        let (sender, frames) = crossbeam_channel::bounded(FRAMES_AHEAD);
        thread::Builder::new()
            .name("animation".into())
            .spawn(move || {
                let mut playing = true;
                while playing {
                    let mut frame_count = 0_usize;
                    let result = codec::decode_animation(&bytes, |frame| {
                        frame_count += 1;
                        // Waits while enough frames are ready and fails once the player is gone.
                        playing = sender
                            .send((renderer.upload(&frame.pixels), frame.delay))
                            .is_ok();
                        if playing {
                            ControlFlow::Continue(())
                        } else {
                            ControlFlow::Break(())
                        }
                    });
                    // A damaged animation still loops through its readable frames.
                    if frame_count < 2 || (result.is_err() && frame_count == 0) {
                        playing = false;
                    }
                }
            })?;
        Ok(Self {
            frames,
            next_due: None,
            paused: false,
            frames_shown: 0,
        })
    }

    /// `None` until there is a second frame, since many GIFs have only one.
    pub fn paused(&self) -> Option<bool> {
        (self.frames_shown > 1).then_some(self.paused)
    }

    pub fn toggle_paused(&mut self) {
        self.paused = !self.paused;
        self.next_due = None;
    }

    /// The frame to show from now on, if it is time for a new one.
    pub fn advance(&mut self, now: Instant) -> Option<GpuImage> {
        if self.paused || self.next_due.is_some_and(|due| now < due) {
            return None;
        }
        match self.frames.try_recv() {
            Ok((frame, delay)) => {
                // Being a little late with one frame must not slow down the whole animation.
                let due = self.next_due.filter(|due| now - *due < delay);
                self.next_due = Some(due.unwrap_or(now) + delay);
                self.frames_shown = self.frames_shown.saturating_add(1);
                Some(frame)
            }
            Err(crossbeam_channel::TryRecvError::Empty) => {
                self.next_due = Some(now + RETRY_DELAY);
                None
            }
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                self.paused = true;
                None
            }
        }
    }

    pub fn next_wake(&self) -> Option<Instant> {
        if self.paused { None } else { self.next_due }
    }
}
