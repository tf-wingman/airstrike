use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// The six themes offered by the web, desktop and terminal clients.
/// Persist the kebab-case value, e.g. "solarized-dark".
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    MaterialLight,
    MaterialDark,
    MonokaiLight,
    MonokaiDark,
    SolarizedLight,
    SolarizedDark,
}

/// sRGB colors matching the web app. Give white status lights an outline and
/// show a status label alongside every light for users who can't see color.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Palette {
    pub bg: [u8; 3],
    pub surface: [u8; 3],
    pub text: [u8; 3],
    pub muted: [u8; 3],
    pub accent: [u8; 3],
    pub on_accent: [u8; 3],
    pub border: [u8; 3],
    pub hover: [u8; 3],
    pub green: [u8; 3],
    pub yellow: [u8; 3],
    pub red: [u8; 3],
    pub white: [u8; 3],
    pub blue: [u8; 3],
}

const fn rgb(hex: u32) -> [u8; 3] {
    let [_, r, g, b] = hex.to_be_bytes();
    [r, g, b]
}

impl Theme {
    pub const ALL: [Self; 6] = [
        Self::MaterialLight,
        Self::MaterialDark,
        Self::MonokaiLight,
        Self::MonokaiDark,
        Self::SolarizedLight,
        Self::SolarizedDark,
    ];

    pub const fn is_dark(self) -> bool {
        matches!(
            self,
            Self::MaterialDark | Self::MonokaiDark | Self::SolarizedDark
        )
    }

    pub const fn palette(self) -> Palette {
        match self {
            Self::MaterialLight => Palette {
                bg: rgb(0xffffff),
                surface: rgb(0xf7f8fb),
                text: rgb(0x161922),
                muted: rgb(0x535d70),
                accent: rgb(0x4f46e5),
                on_accent: rgb(0xffffff),
                border: rgb(0xd8dce5),
                hover: rgb(0xeff1f6),
                green: rgb(0x0d7c55),
                yellow: rgb(0x935b00),
                red: rgb(0xc43145),
                white: rgb(0xffffff),
                blue: rgb(0x1664c0),
            },
            Self::MaterialDark => Palette {
                bg: rgb(0x191b21),
                surface: rgb(0x13141a),
                text: rgb(0xf1f2f8),
                muted: rgb(0xbcc0d2),
                accent: rgb(0xaca8ff),
                on_accent: rgb(0x1d1c42),
                border: rgb(0x3c414e),
                hover: rgb(0x272a34),
                green: rgb(0x54d8aa),
                yellow: rgb(0xf7c363),
                red: rgb(0xff8793),
                white: rgb(0xffffff),
                blue: rgb(0x79b5ff),
            },
            Self::MonokaiLight => Palette {
                bg: rgb(0xfffefa),
                surface: rgb(0xf6f5ed),
                text: rgb(0x292820),
                muted: rgb(0x5f5d50),
                accent: rgb(0xa82367),
                on_accent: rgb(0xffffff),
                border: rgb(0xd8d4c8),
                hover: rgb(0xf0ede4),
                green: rgb(0x46700a),
                yellow: rgb(0x8e6000),
                red: rgb(0xc32635),
                white: rgb(0xffffff),
                blue: rgb(0x04638c),
            },
            Self::MonokaiDark => Palette {
                bg: rgb(0x272822),
                surface: rgb(0x20211d),
                text: rgb(0xf8f8f2),
                muted: rgb(0xc8c9ba),
                accent: rgb(0xff669a),
                on_accent: rgb(0x29101f),
                border: rgb(0x4d4e41),
                hover: rgb(0x33342d),
                green: rgb(0xa6e22e),
                yellow: rgb(0xe6db74),
                red: rgb(0xff8279),
                white: rgb(0xffffff),
                blue: rgb(0x66d9ef),
            },
            Self::SolarizedLight => Palette {
                bg: rgb(0xfdf6e3),
                surface: rgb(0xeee8d5),
                text: rgb(0x073642),
                muted: rgb(0x435e65),
                accent: rgb(0x006e69),
                on_accent: rgb(0xffffff),
                border: rgb(0xcac5af),
                hover: rgb(0xe6e0cc),
                green: rgb(0x496601),
                yellow: rgb(0x825400),
                red: rgb(0xb12c28),
                white: rgb(0xffffff),
                blue: rgb(0x125f98),
            },
            Self::SolarizedDark => Palette {
                bg: rgb(0x002b36),
                surface: rgb(0x00242f),
                text: rgb(0xeee8d5),
                muted: rgb(0xaec0bf),
                accent: rgb(0x43c4b8),
                on_accent: rgb(0x00252e),
                border: rgb(0x2c5460),
                hover: rgb(0x0b3c49),
                green: rgb(0xb1ce4b),
                yellow: rgb(0xf0bf5d),
                red: rgb(0xff8581),
                white: rgb(0xffffff),
                blue: rgb(0x6dbbf2),
            },
        }
    }
}

impl fmt::Display for Theme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MaterialLight => "Material Light",
            Self::MaterialDark => "Material Dark",
            Self::MonokaiLight => "Monokai Light",
            Self::MonokaiDark => "Monokai Dark",
            Self::SolarizedLight => "Solarized Light",
            Self::SolarizedDark => "Solarized Dark",
        })
    }
}

impl FromStr for Theme {
    type Err = &'static str;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let name = input.trim().replace(['-', '_'], " ");
        Self::ALL
            .into_iter()
            .find(|theme| theme.to_string().eq_ignore_ascii_case(&name))
            .ok_or("unknown theme")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_names_and_persisted_settings_round_trip() {
        for theme in Theme::ALL {
            let json = serde_json::to_string(&theme).unwrap();
            assert_eq!(serde_json::from_str::<Theme>(&json).unwrap(), theme);
            assert_eq!(json.trim_matches('"').parse(), Ok(theme));
            assert_eq!(theme.to_string().parse(), Ok(theme));
        }
        assert_eq!("MONOKAI_dark".parse(), Ok(Theme::MonokaiDark));
        assert!("invalid".parse::<Theme>().is_err());
        assert_eq!(Theme::default(), Theme::MaterialLight);
    }

    #[test]
    fn text_and_light_colors_are_distinct_in_all_themes() {
        for theme in Theme::ALL {
            let p = theme.palette();
            assert_ne!(p.text, p.bg);
            assert_ne!(p.accent, p.on_accent);
            let mut lights = [p.red, p.green, p.yellow, p.white, p.blue];
            lights.sort_unstable();
            assert!(lights.windows(2).all(|pair| pair[0] != pair[1]));
        }
    }
}
