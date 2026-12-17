//! The change gate for screen observation: frames are compared
//! tile by tile, and only a frame whose changed fraction clears a
//! threshold is worth sending onward. Pure and bounded — a frame's
//! size is capped, and the tile grid is derived, never stored per
//! pixel.

use std::fmt;

/// Largest accepted frame dimension (inclusive), per axis.
pub const MAX_FRAME_AXIS: u32 = 8_192;
/// Largest accepted frame size, in pixels.
pub const MAX_FRAME_PIXELS: u32 = 33_554_432;
/// Largest accepted tile size (inclusive), per axis.
pub const MAX_TILE: u32 = 1_024;

/// One RGBA frame, row-major, 4 bytes per pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Pixel bytes; exactly `width * height * 4` long.
    pub rgba: Vec<u8>,
}

/// A frame construction or comparison failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// A zero or over-bound dimension.
    BadDimensions,
    /// The byte length does not equal `width * height * 4`.
    BadLength {
        /// The length the dimensions require.
        expected: usize,
        /// The length supplied.
        actual: usize,
    },
    /// The two frames do not share dimensions.
    DimensionMismatch,
    /// The tile size is zero or over its bound.
    BadTile,
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::BadDimensions => write!(f, "frame dimensions out of bounds"),
            FrameError::BadLength { expected, actual } => {
                write!(f, "frame bytes: expected {expected}, got {actual}")
            }
            FrameError::DimensionMismatch => write!(f, "frame dimensions differ"),
            FrameError::BadTile => write!(f, "tile size out of bounds"),
        }
    }
}

impl std::error::Error for FrameError {}

impl Frame {
    /// Construct a frame, checking dimensions and byte length.
    ///
    /// # Errors
    /// [`FrameError::BadDimensions`] or [`FrameError::BadLength`].
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Frame, FrameError> {
        if width == 0 || height == 0 || width > MAX_FRAME_AXIS || height > MAX_FRAME_AXIS {
            return Err(FrameError::BadDimensions);
        }
        let pixels = u64::from(width) * u64::from(height);
        if pixels > u64::from(MAX_FRAME_PIXELS) {
            return Err(FrameError::BadDimensions);
        }
        let expected = (pixels * 4) as usize;
        if rgba.len() != expected {
            return Err(FrameError::BadLength {
                expected,
                actual: rgba.len(),
            });
        }
        Ok(Frame {
            width,
            height,
            rgba,
        })
    }
}

/// The change gate's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeGate {
    /// Tile edge length in pixels.
    pub tile: u32,
    /// A tile counts as changed when a channel differs by more than
    /// this. Zero means any difference counts.
    pub channel_epsilon: u8,
    /// The frame is significant when the changed share of tiles, in
    /// basis points (1/100 of a percent), reaches this.
    pub threshold_bps: u32,
}

/// The outcome of comparing two frames: which tiles changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeSet {
    /// Tiles across.
    pub tiles_x: u32,
    /// Tiles down.
    pub tiles_y: u32,
    /// Indices (`y * tiles_x + x`) of the changed tiles.
    pub changed: Vec<u32>,
}

impl ChangeSet {
    /// Total tiles in the grid.
    #[must_use]
    pub fn total_tiles(&self) -> u32 {
        self.tiles_x * self.tiles_y
    }

    /// The changed share of tiles, in basis points.
    #[must_use]
    pub fn changed_bps(&self) -> u32 {
        let total = u64::from(self.total_tiles());
        if total == 0 {
            return 0;
        }
        ((self.changed.len() as u64 * 10_000) / total) as u32
    }

    /// Whether this change clears the gate's threshold.
    #[must_use]
    pub fn admitted_by(&self, gate: &ChangeGate) -> bool {
        self.changed_bps() >= gate.threshold_bps
    }
}

/// Compare two frames tile by tile.
///
/// # Errors
/// [`FrameError::DimensionMismatch`] when the frames differ in size,
/// [`FrameError::BadTile`] for an out-of-bound tile.
pub fn diff(prev: &Frame, next: &Frame, gate: &ChangeGate) -> Result<ChangeSet, FrameError> {
    if prev.width != next.width || prev.height != next.height {
        return Err(FrameError::DimensionMismatch);
    }
    if gate.tile == 0 || gate.tile > MAX_TILE {
        return Err(FrameError::BadTile);
    }
    let tile = gate.tile;
    let tiles_x = prev.width.div_ceil(tile);
    let tiles_y = prev.height.div_ceil(tile);
    let eps = i16::from(gate.channel_epsilon);
    let mut changed = Vec::new();
    for ty in 0..tiles_y {
        for tx in 0..tiles_x {
            let x0 = tx * tile;
            let y0 = ty * tile;
            let x1 = (x0 + tile).min(prev.width);
            let y1 = (y0 + tile).min(prev.height);
            let mut differs = false;
            'tile: for y in y0..y1 {
                let row = (y * prev.width) as usize * 4;
                for x in x0..x1 {
                    let idx = row + (x as usize) * 4;
                    for ch in 0..4 {
                        let a = i16::from(prev.rgba[idx + ch]);
                        let b = i16::from(next.rgba[idx + ch]);
                        if (a - b).abs() > eps {
                            differs = true;
                            break 'tile;
                        }
                    }
                }
            }
            if differs {
                changed.push(ty * tiles_x + tx);
            }
        }
    }
    Ok(ChangeSet {
        tiles_x,
        tiles_y,
        changed,
    })
}
