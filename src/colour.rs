//! Colours.

use std::fmt;

use crate::errors::{Error, Result};

/// A colour, used by roles and embeds.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Colour {
    /// The raw integer, `0xRRGGBB`.
    pub value: u32,
}

/// An alias for [`Colour`].
pub type Color = Colour;

macro_rules! named_colours {
    ($($($name:ident)+ = $value:literal, $doc:literal;)*) => {
        impl Colour { $($(
            #[doc = concat!($doc, ", `", stringify!($value), "`.")]
            pub const fn $name() -> Self { Self::new($value) }
        )+)*
            /// The constructor without arguments that has this name, for the converter.
            pub(crate) fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($( stringify!($name) => Some(Self::$name()), )+)*
                    "random" => Some(Self::random()),
                    "default" => Some(Self::default()),
                    _ => None,
                }
            }
        }
    };
}

named_colours! {
    teal = 0x1ABC9C, "Teal";
    dark_teal = 0x11806A, "Dark teal";
    brand_green = 0x57F287, "Discord's brand green";
    green = 0x2ECC71, "Green";
    dark_green = 0x1F8B4C, "Dark green";
    blue = 0x3498DB, "Blue";
    dark_blue = 0x206694, "Dark blue";
    purple = 0x9B59B6, "Purple";
    dark_purple = 0x71368A, "Dark purple";
    magenta = 0xE91E63, "Magenta";
    dark_magenta = 0xAD1457, "Dark magenta";
    gold = 0xF1C40F, "Gold";
    dark_gold = 0xC27C0E, "Dark gold";
    orange = 0xE67E22, "Orange";
    dark_orange = 0xA84300, "Dark orange";
    brand_red = 0xED4245, "Discord's brand red";
    red = 0xE74C3C, "Red";
    dark_red = 0x992D22, "Dark red";
    lighter_grey lighter_gray = 0x95A5A6, "Lighter grey";
    dark_grey dark_gray = 0x607D8B, "Dark grey";
    light_grey light_gray = 0x979C9F, "Light grey";
    darker_grey darker_gray = 0x546E7A, "Darker grey";
    og_blurple = 0x7289DA, "Discord's old blurple";
    blurple = 0x5865F2, "Discord's blurple";
    greyple = 0x99AAB5, "Greyple";
    ash_theme = 0x2E2E34, "The background of Discord's ash theme";
    dark_theme = 0x1A1A1E, "The background of Discord's dark theme";
    onyx_theme = 0x070709, "The background of Discord's onyx theme";
    light_theme = 0xFBFBFB, "The background of Discord's light theme";
    fuchsia = 0xEB459E, "Fuchsia";
    yellow = 0xFEE75C, "Yellow";
    ash_embed = 0x37373E, "The colour of embeds in Discord's ash theme, which hides the bar on the left";
    dark_embed = 0x242429, "The colour of embeds in Discord's dark theme, which hides the bar on the left";
    onyx_embed = 0x131416, "The colour of embeds in Discord's onyx theme, which hides the bar on the left";
    light_embed = 0xFFFFFF, "The colour of embeds in Discord's light theme, which hides the bar on the left";
    pink = 0xEB459F, "Pink";
}

impl Colour {
    /// Creates a colour from `0xRRGGBB`.
    pub const fn new(value: u32) -> Self {
        Self { value }
    }

    /// The red part.
    pub const fn r(self) -> u8 {
        (self.value >> 16) as u8
    }

    /// The green part.
    pub const fn g(self) -> u8 {
        (self.value >> 8) as u8
    }

    /// The blue part.
    pub const fn b(self) -> u8 {
        self.value as u8
    }

    /// The red, green and blue parts.
    pub const fn to_rgb(self) -> (u8, u8, u8) {
        (self.r(), self.g(), self.b())
    }

    /// Creates a colour from its red, green and blue parts.
    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self::new((r as u32) << 16 | (g as u32) << 8 | b as u32)
    }

    /// Creates a colour from hue, saturation and value, each between 0 and 1.
    pub fn from_hsv(h: f64, s: f64, v: f64) -> Self {
        let sector = (h * 6.0).trunc();
        let fraction = h * 6.0 - sector;
        let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * fraction), v * (1.0 - s * (1.0 - fraction)));
        let (r, g, b) = match (sector as i64).rem_euclid(6) {
            0 => (v, t, p),
            1 => (q, v, p),
            2 => (p, v, t),
            3 => (p, q, v),
            4 => (t, p, v),
            _ => (v, p, q),
        };
        let byte = |part: f64| (part * 255.0) as u8;
        Self::from_rgb(byte(r), byte(g), byte(b))
    }

    /// Reads a colour from text.
    ///
    /// Accepts `0x<hex>`, `#<hex>`, `0x#<hex>` and `rgb(<number>, <number>, <number>)`. The hex part has
    /// three or six digits, and the numbers go from 0 to 255 or are percentages.
    ///
    /// ```
    /// use discord::Colour;
    /// assert_eq!(Colour::from_str("#f80")?, Colour::new(0xFF8800));
    /// assert_eq!(Colour::from_str("rgb(100%, 50%, 0%)")?, Colour::new(0xFF8000));
    /// # Ok::<(), discord::Error>(())
    /// ```
    #[allow(clippy::should_implement_trait)] // the name is discord.py's
    pub fn from_str(value: &str) -> Result<Self> {
        if let Some(hex) = value.strip_prefix('#') {
            return parse_hex_number(hex);
        }
        if let Some(hex) = value.strip_prefix("0x") {
            return parse_hex_number(hex.strip_prefix('#').unwrap_or(hex));
        }
        let lower = value.to_lowercase();
        match lower.strip_prefix("rgb") {
            Some(rest) => parse_rgb(rest),
            None => Err(Error::value("unknown colour format given")),
        }
    }

    /// A random bright colour.
    pub fn random() -> Self {
        Self::from_hsv(fastrand::f64(), 1.0, 1.0)
    }

    /// Like [`random`](Self::random), but the same seed always gives the same colour. It is not the
    /// colour that discord.py picks for that seed.
    pub fn random_with_seed(seed: u64) -> Self {
        Self::from_hsv(fastrand::Rng::with_seed(seed).f64(), 1.0, 1.0)
    }
}

fn parse_hex_number(argument: &str) -> Result<Colour> {
    let invalid = || Error::value("invalid hex digit given");
    if argument.is_empty() || !argument.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid());
    }
    let value = if argument.len() == 3 {
        u32::from_str_radix(&argument.chars().flat_map(|c| [c, c]).collect::<String>(), 16)
    } else {
        u32::from_str_radix(argument, 16)
    };
    value.ok().filter(|value| *value <= 0xFF_FFFF).map(Colour::new).ok_or_else(invalid)
}

fn parse_rgb_number(number: &str) -> Result<u8> {
    let invalid = || Error::value("invalid rgb syntax found");
    if let Some(percent) = number.strip_suffix('%') {
        let value: f64 = percent.parse().map_err(|_| invalid())?;
        if !(0.0..=100.0).contains(&value) {
            return Err(Error::value("rgb percentage can only be between 0 to 100"));
        }
        return Ok((255.0 * (value / 100.0)).round_ties_even() as u8);
    }
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    number.parse().map_err(|_| Error::value("rgb number can only be between 0 to 255"))
}

/// Reads what follows `rgb`: `(<number>, <number>, <number>)`.
fn parse_rgb(argument: &str) -> Result<Colour> {
    let numbers = argument.trim_start().strip_prefix('(').and_then(|rest| rest.split_once(')'));
    let parts: Vec<_> = numbers.map(|(inside, _)| inside.split(',').collect()).unwrap_or_default();
    let [r, g, b] = parts[..] else { return Err(Error::value("invalid rgb syntax found")) };
    Ok(Colour::from_rgb(
        parse_rgb_number(r.trim_end())?,
        parse_rgb_number(g.trim())?,
        parse_rgb_number(b.trim())?,
    ))
}

impl From<u32> for Colour {
    fn from(value: u32) -> Self {
        Self { value }
    }
}
impl From<Colour> for u32 {
    fn from(colour: Colour) -> Self {
        colour.value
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

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from discord.py's tests/test_colour.py.
    #[test]
    fn from_str() {
        for (value, expected) in [
            ("0xFF1294", 0xFF1294),
            ("0xff1294", 0xFF1294),
            ("0xFFF", 0xFFFFFF),
            ("0xfff", 0xFFFFFF),
            ("#abcdef", 0xABCDEF),
            ("#ABCDEF", 0xABCDEF),
            ("#ABC", 0xAABBCC),
            ("#abc", 0xAABBCC),
            ("rgb(68,36,59)", 0x44243B),
            ("rgb(26.7%, 14.1%, 23.1%)", 0x44243B),
            ("rgb(20%, 24%, 56%)", 0x333D8F),
            ("rgb(20%, 23.9%, 56.1%)", 0x333D8F),
            ("rgb(51, 61, 143)", 0x333D8F),
            ("0x#333D8F", 0x333D8F),
            ("RGB (51 , 61 , 143 ) and more", 0x333D8F),
        ] {
            assert_eq!(Colour::from_str(value).unwrap(), Colour::new(expected), "{value}");
        }
    }

    #[test]
    fn from_str_failures() {
        for value in [
            "",
            "not valid",
            "0xYEAH",
            "#YEAH",
            "#yeah",
            "yellow",
            "rgb(-10, -20, -30)",
            "rgb(30, -1, 60)",
            "invalid(a, b, c)",
            "rgb(",
            "#1000000",
            "#FFFFFFF",
            "rgb(101%, 50%, 50%)",
            "rgb(50%, -10%, 50%)",
            "rgb(50%, 50%, 150%)",
            "rgb(256, 100, 100)",
            "#",
            "#äöü",
            "rgb(1, 2)",
        ] {
            assert!(matches!(Colour::from_str(value), Err(Error::ValueError(_))), "{value}");
        }
        assert_eq!(
            Colour::from_str("rgb(256, 1, 1)").unwrap_err().to_string(),
            "rgb number can only be between 0 to 255"
        );
    }

    #[test]
    fn static_colours() {
        for (value, expected) in [
            (Colour::default(), 0x000000),
            (Colour::teal(), 0x1ABC9C),
            (Colour::dark_teal(), 0x11806A),
            (Colour::brand_green(), 0x57F287),
            (Colour::green(), 0x2ECC71),
            (Colour::dark_green(), 0x1F8B4C),
            (Colour::blue(), 0x3498DB),
            (Colour::dark_blue(), 0x206694),
            (Colour::purple(), 0x9B59B6),
            (Colour::dark_purple(), 0x71368A),
            (Colour::magenta(), 0xE91E63),
            (Colour::dark_magenta(), 0xAD1457),
            (Colour::gold(), 0xF1C40F),
            (Colour::dark_gold(), 0xC27C0E),
            (Colour::orange(), 0xE67E22),
            (Colour::dark_orange(), 0xA84300),
            (Colour::brand_red(), 0xED4245),
            (Colour::red(), 0xE74C3C),
            (Colour::dark_red(), 0x992D22),
            (Colour::lighter_grey(), 0x95A5A6),
            (Colour::lighter_gray(), 0x95A5A6),
            (Colour::dark_grey(), 0x607D8B),
            (Colour::dark_gray(), 0x607D8B),
            (Colour::light_grey(), 0x979C9F),
            (Colour::light_gray(), 0x979C9F),
            (Colour::darker_grey(), 0x546E7A),
            (Colour::darker_gray(), 0x546E7A),
            (Colour::og_blurple(), 0x7289DA),
            (Colour::blurple(), 0x5865F2),
            (Colour::greyple(), 0x99AAB5),
            (Colour::ash_theme(), 0x2E2E34),
            (Colour::dark_theme(), 0x1A1A1E),
            (Colour::onyx_theme(), 0x070709),
            (Colour::light_theme(), 0xFBFBFB),
            (Colour::fuchsia(), 0xEB459E),
            (Colour::yellow(), 0xFEE75C),
            (Colour::ash_embed(), 0x37373E),
            (Colour::dark_embed(), 0x242429),
            (Colour::onyx_embed(), 0x131416),
            (Colour::light_embed(), 0xFFFFFF),
            (Colour::pink(), 0xEB459F),
        ] {
            assert_eq!(value.value, expected);
        }
    }

    #[test]
    fn colour_properties() {
        assert_eq!(Colour::new(0x000000).r(), 0);
        assert_eq!(Colour::new(0xFFFFFF).g(), 255);
        assert_eq!(Colour::new(0xABCDEF).b(), 239);
        assert_eq!(Colour::new(0x44243B).to_rgb(), (68, 36, 59));
        assert_eq!(Colour::from_rgb(68, 36, 59), Colour::new(0x44243B));
        assert_eq!(Colour::new(0xAB).to_string(), "#0000ab");
    }

    #[test]
    fn hue_and_random() {
        // The results of colorsys.hsv_to_rgb.
        for (h, s, v, expected) in [
            (0.0, 1.0, 1.0, 0xFF0000),
            (0.5, 1.0, 1.0, 0x00FFFF),
            (0.3, 0.5, 0.8, 0x7ACC66),
            (0.9, 0.0, 1.0, 0xFFFFFF),
        ] {
            assert_eq!(Colour::from_hsv(h, s, v), Colour::new(expected));
        }
        // Full saturation and brightness: one part is at the maximum and one at zero.
        let (r, g, b) = Colour::random().to_rgb();
        assert!([r, g, b].contains(&255) && [r, g, b].contains(&0));
        assert_eq!(Colour::random_with_seed(7), Colour::random_with_seed(7));
    }
}
