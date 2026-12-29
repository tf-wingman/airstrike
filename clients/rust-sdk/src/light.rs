use crate::{
    Palette,
    model::{Counts, Verdict},
};

/// Render the symbol and label alongside the color. A dash indicates no
/// selected result. It never counts as a pass or as queued work.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Light {
    Red,
    Green,
    Yellow,
    White,
    Blue,
    #[default]
    Dash,
}

impl Light {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Red => "×",
            Self::Green => "✓",
            Self::Yellow => "!",
            Self::White => "○",
            Self::Blue => "▶",
            Self::Dash => "–",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Red => "Fail",
            Self::Green => "Pass",
            Self::Yellow => "Needs attention",
            Self::White => "Not run",
            Self::Blue => "Running",
            Self::Dash => "No selection",
        }
    }

    pub fn color(self, palette: Palette) -> [u8; 3] {
        match self {
            Self::Red => palette.red,
            Self::Green => palette.green,
            Self::Yellow => palette.yellow,
            Self::White => palette.white,
            Self::Blue => palette.blue,
            Self::Dash => palette.muted,
        }
    }
}

pub fn verdict_light(verdict: Verdict) -> Light {
    match verdict {
        Verdict::Fail => Light::Red,
        Verdict::Pass => Light::Green,
        Verdict::Blocked | Verdict::Error | Verdict::Inconclusive => Light::Yellow,
        Verdict::NotRun => Light::White,
        Verdict::Running => Light::Blue,
    }
}

/// Summarize selected obligations. Retain a separate blue marker alongside
/// red when a failure is known and evaluation is still active.
pub fn light(counts: &Counts, active: bool) -> Light {
    if counts == &Counts::default() {
        Light::Dash
    } else if counts.fail > 0 {
        Light::Red
    } else if counts.running > 0 || active {
        Light::Blue
    } else if counts.blocked > 0
        || counts.error > 0
        || counts.inconclusive > 0
        || (counts.pass > 0 && counts.not_run > 0)
    {
        Light::Yellow
    } else if counts.pass > 0 {
        Light::Green
    } else {
        Light::White
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_work_and_empty_selections_do_not_pass() {
        let mut counts = Counts::default();
        assert_eq!(light(&counts, false), Light::Dash);
        assert_eq!(light(&counts, true), Light::Dash);
        counts.not_run = 10;
        assert_eq!(light(&counts, false), Light::White);
        counts.not_run = 1;
        counts.pass = 9;
        assert_eq!(light(&counts, false), Light::Yellow);
        counts.not_run = 0;
        assert_eq!(light(&counts, false), Light::Green);
        counts.blocked = 1;
        assert_eq!(light(&counts, false), Light::Yellow);
        assert_eq!(light(&counts, true), Light::Blue);
        counts.running = 1;
        assert_eq!(light(&counts, false), Light::Blue);
        counts.fail = 1;
        assert_eq!(light(&counts, true), Light::Red);
    }
}
