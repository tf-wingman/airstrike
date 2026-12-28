//! Color depth is a presentation concern. Status labels and focus markers
//! stay visible with an unmodified terminal palette or NO_COLOR.

use airstrike_sdk::Theme;
use ratatui::style::{Color, Modifier, Style};
use std::{env, fs, io, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Mono,
    Basic,
    Indexed,
    TrueColor,
}

impl Depth {
    pub fn detect(no_color: bool) -> Self {
        let term = env::var("TERM").unwrap_or_default();
        let color = env::var("COLORTERM").unwrap_or_default();
        if no_color || env::var_os("NO_COLOR").is_some_and(|s| !s.is_empty()) || term == "dumb" {
            Self::Mono
        } else if term.contains("direct") || matches!(color.as_str(), "truecolor" | "24bit") {
            Self::TrueColor
        } else if term.contains("256color") {
            Self::Indexed
        } else {
            Self::Basic
        }
    }

    fn color(self, rgb: [u8; 3], basic: Color) -> Color {
        match self {
            Self::Mono => Color::Reset,
            Self::Basic => basic,
            Self::Indexed => Color::Indexed(nearest(rgb)),
            Self::TrueColor => Color::Rgb(rgb[0], rgb[1], rgb[2]),
        }
    }
}

fn nearest(rgb: [u8; 3]) -> u8 {
    const LEVELS: [i32; 6] = [0, 95, 135, 175, 215, 255];
    let [r, g, b] = rgb.map(i32::from);
    let [ir, ig, ib] = [r, g, b].map(|c| (0..6).min_by_key(|&i| (LEVELS[i] - c).abs()).unwrap());
    let cube = (LEVELS[ir] - r).pow(2) + (LEVELS[ig] - g).pow(2) + (LEVELS[ib] - b).pow(2);
    let gray = (((r + g + b) / 3 - 3) / 10).clamp(0, 23);
    let v = gray * 10 + 8;
    if (r - v).pow(2) + (g - v).pow(2) + (b - v).pow(2) < cube {
        232 + gray as u8
    } else {
        16 + (ir * 36 + ig * 6 + ib) as u8
    }
}

#[derive(Clone, Copy)]
pub struct Ink {
    pub base: Style,
    pub panel: Style,
    pub muted: Style,
    pub title: Style,
    pub focus: Style,
    pub badge: Style,
    pub border: Style,
    pub good: Style,
    pub warn: Style,
    pub fail: Style,
    pub idle: Style,
    pub live: Style,
}

impl Ink {
    pub fn new(theme: Theme, depth: Depth) -> Self {
        let p = theme.palette();
        let accent = match theme {
            Theme::MaterialLight | Theme::MaterialDark => Color::Blue,
            Theme::MonokaiLight | Theme::MonokaiDark => Color::Magenta,
            Theme::SolarizedLight | Theme::SolarizedDark => Color::Cyan,
        };
        let neutral = if theme.is_dark() {
            Color::White
        } else {
            Color::Black
        };
        let opposite = if theme.is_dark() {
            Color::Black
        } else {
            Color::White
        };
        let base = Style::default()
            .fg(depth.color(p.text, neutral))
            .bg(depth.color(p.bg, opposite));
        let fg = |rgb, basic| Style::default().fg(depth.color(rgb, basic));
        let emphasis = |rgb, basic| fg(rgb, basic).add_modifier(Modifier::BOLD);
        let title = emphasis(p.accent, accent);
        let (focus, badge) = if depth == Depth::Mono {
            let reverse = Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD);
            (reverse, reverse)
        } else {
            (
                base.bg(depth.color(p.hover, neutral))
                    .fg(depth.color(p.text, opposite)),
                emphasis(p.on_accent, Color::White).bg(depth.color(p.accent, accent)),
            )
        };
        Self {
            base,
            panel: base.bg(depth.color(p.surface, opposite)),
            muted: fg(p.muted, neutral),
            title,
            focus,
            badge,
            border: fg(p.border, Color::DarkGray),
            good: emphasis(p.green, Color::Green),
            warn: if depth == Depth::Basic {
                emphasis(p.yellow, Color::Yellow).bg(Color::Black)
            } else {
                emphasis(p.yellow, Color::Yellow)
            },
            fail: emphasis(p.red, Color::Red),
            // Hollow white lights need a visible outline even on a light background.
            idle: if theme.is_dark() {
                emphasis(p.white, Color::White)
            } else {
                emphasis(p.muted, neutral)
            },
            live: emphasis(p.blue, Color::Blue),
        }
    }
}

pub fn next(theme: Theme) -> Theme {
    let current = Theme::ALL.iter().position(|&t| t == theme).unwrap_or(0);
    Theme::ALL[(current + 1) % Theme::ALL.len()]
}

pub fn preference_file() -> Option<PathBuf> {
    let dir = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(dir.join("airstrike").join("tui-theme"))
}

pub fn load() -> Theme {
    preference_file()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| text.parse().ok())
        .unwrap_or_default()
}

pub fn remember(theme: Theme) -> io::Result<()> {
    let file = preference_file().ok_or_else(|| io::Error::other("No configuration directory"))?;
    let dir = file.parent().unwrap();
    fs::create_dir_all(dir)?;
    let name = theme.to_string().replace(' ', "-").to_ascii_lowercase();
    let temp = dir.join(format!("tui-theme-{}", uuid::Uuid::new_v4()));
    let write = || -> io::Result<()> {
        use io::Write;
        writeln!(fs::File::create_new(&temp)?, "{name}")?;
        fs::rename(&temp, &file)
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycle_keeps_visible_focus_at_every_depth() {
        let mut theme = Theme::default();
        for expected in Theme::ALL {
            assert_eq!(theme, expected);
            for depth in [Depth::Basic, Depth::Indexed, Depth::TrueColor] {
                let ink = Ink::new(theme, depth);
                assert_ne!(ink.base.fg, ink.base.bg);
                assert_ne!(ink.focus, ink.base);
                assert_ne!(ink.idle.fg, ink.base.bg);
            }
            let mono = Ink::new(theme, Depth::Mono);
            assert_eq!(mono.good.fg, Some(Color::Reset));
            assert!(mono.focus.add_modifier.contains(Modifier::REVERSED));
            theme = next(theme);
        }
        assert_eq!(theme, Theme::default());
    }

    #[test]
    fn indexed_text_can_use_the_gray_ramp() {
        assert_eq!(nearest([0, 0, 0]), 16);
        assert_eq!(nearest([255, 255, 255]), 231);
        assert_eq!(nearest([128, 128, 128]), 244);
    }
}
