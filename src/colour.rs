//! Colours.

use std::fmt;

/// A colour, used by roles and embeds.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Colour {
    /// The raw integer, `0xRRGGBB`.
    pub value: u32,
}

/// An alias for [`Colour`].
pub type Color = Colour;

impl Colour {
    /// Creates a colour from `0xRRGGBB`.
    pub const fn new(value: u32) -> Self {
        Self { value }
    }

    /// Discord's blurple, `0x5865F2`.
    pub const fn blurple() -> Self {
        Self::new(0x5865F2)
    }
}

impl From<u32> for Colour {
    fn from(value: u32) -> Self {
        Self { value }
    }
}

impl fmt::Display for Colour {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:06x}", self.value)
    }
}
impl fmt::Debug for Colour {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Colour value={}>", self.value)
    }
}
