//! # Display Module
//!
//! Safe access to the Paper Pro panel through the vendor e-paper engine: its
//! RGB32 framebuffer as [`Pixels`], and region refreshes with a waveform.
//! Using it requires the stock UI to be stopped (see [`super::takeover`]).

use anyhow::Result;
use stepanova_ui::geom::Area;
use stepanova_ui::pixels::Pixels;

use std::slice;

use super::vendor::Buffer;
use super::vendor::Engine;
use super::vendor::Rect;

/* ENUMERATIONS */

/// Waveform family used to refresh a region (the vendor's `EPScreenMode`).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Animation = 2,
    Content = 4,
    Mono = 1,
    Pen = 0,
    Ui = 3,
}

/// Kind of content being refreshed (the vendor's `EPContentType`).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Content {
    Color = 2,
    Mono = 0,
    Gray = 1,
}

/* API STRUCTURES */

/// The panel, owned by this process for its lifetime.
pub(crate) struct Display {
    buffer: Buffer,
    engine: Engine,
}

/* IMPLEMENTATIONS */

impl Display {
    /// Starts the vendor engine and takes over its framebuffer.
    pub(crate) fn open() -> Result<Self> {
        let engine = Engine::start()?;
        let buffer = engine.buffer();
        Ok(Self { buffer, engine })
    }

    /// A panel of `size` that shows nothing, for tests of what is drawn on
    /// it.
    #[cfg(test)]
    pub(crate) fn idle(size: (i32, i32)) -> Self {
        let engine = Engine::idle(size);
        let buffer = engine.buffer();
        Self { buffer, engine }
    }

    /// Width in pixels.
    pub(crate) fn width(&self) -> i32 {
        self.buffer.width as i32
    }

    /// Height in pixels.
    pub(crate) fn height(&self) -> i32 {
        self.buffer.height as i32
    }

    /// Area covering the whole panel.
    pub(crate) fn screen(&self) -> Area {
        Area::sized(0, 0, self.width(), self.height())
    }

    /// The framebuffer, for writing; nothing shows until [`Self::refresh`].
    pub(crate) fn pixels(&mut self) -> Pixels<'_> {
        let stride = self.buffer.stride / 4;
        let len = stride * self.buffer.height;
        let start = self.buffer.pixels.cast::<u32>();
        let data = unsafe { slice::from_raw_parts_mut(start, len) };
        Pixels::new(data, stride, self.screen())
    }

    /// Refreshes `area` on the panel. Returns the vendor's update token, or
    /// zero when nothing was submitted.
    pub(crate) fn refresh(
        &self,
        area: Area,
        mode: Mode,
        content: Content,
        full: bool,
    ) -> u64 {
        let Some((x0, y0, x1, y1)) = area.clip(self.screen()).bounds() else {
            return 0;
        };
        let rect = Rect::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1);
        self.engine
            .swap(rect, content as i32, mode as i32, full)
    }

    /// Runs pending vendor engine work; call once per loop iteration.
    pub(crate) fn pump(&self) {
        self.engine.pump();
    }
}
