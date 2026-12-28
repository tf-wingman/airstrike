//! Desktop appearance uses the shared palette. Store only a theme name on disk.
//! The eframe persistence feature is intentionally disabled.
use airstrike_sdk::Theme;
use directories::ProjectDirs;
use eframe::egui::{
    self, Button, Color32, ComboBox, Context, FontId, RichText, Stroke, Style, TextStyle, Ui,
    Visuals, vec2,
};
use std::{fs, io, path::PathBuf};

pub fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub fn accent(ui: &Ui) -> Color32 {
    ui.visuals().hyperlink_color
}

/// A keyboard-accessible action with the active palette's foreground.
pub fn primary(ui: &Ui, caption: impl Into<String>) -> Button<'static> {
    Button::new(RichText::new(caption).color(ui.visuals().selection.stroke.color))
        .fill(accent(ui))
        .stroke(Stroke::NONE)
        .min_size(vec2(92.0, 32.0))
}

fn style(theme: Theme) -> Style {
    let p = theme.palette();
    let mut visuals = if theme.is_dark() {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.panel_fill = rgb(p.bg);
    visuals.window_fill = rgb(p.bg);
    visuals.faint_bg_color = rgb(p.surface);
    visuals.extreme_bg_color = rgb(p.surface);
    visuals.code.bg_color = rgb(p.surface);
    visuals.text_edit_bg_color = Some(rgb(p.bg));
    visuals.weak_text_color = Some(rgb(p.muted));
    visuals.hyperlink_color = rgb(p.accent);
    visuals.error_fg_color = rgb(p.red);
    visuals.warn_fg_color = rgb(p.yellow);
    visuals.window_stroke = Stroke::new(1.0, rgb(p.border));
    visuals.selection.bg_fill = rgb(p.accent);
    visuals.selection.stroke = Stroke::new(1.0, rgb(p.on_accent));
    let widgets = &mut visuals.widgets;
    for (widget, fill, border) in [
        (&mut widgets.noninteractive, p.surface, p.border),
        (&mut widgets.inactive, p.bg, p.border),
        (&mut widgets.hovered, p.hover, p.accent),
        (&mut widgets.active, p.hover, p.accent),
        (&mut widgets.open, p.hover, p.accent),
    ] {
        widget.bg_fill = rgb(fill);
        widget.weak_bg_fill = rgb(fill);
        widget.bg_stroke = Stroke::new(1.0, rgb(border));
        widget.fg_stroke = Stroke::new(1.5, rgb(p.text));
        widget.corner_radius = 5.into();
        widget.expansion = 0.0;
    }
    let mut style = Style {
        visuals,
        ..Style::default()
    };
    style.spacing.item_spacing = vec2(8.0, 8.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.button_padding = vec2(10.0, 5.0);
    for (kind, size) in [
        (TextStyle::Body, 14.0),
        (TextStyle::Button, 14.0),
        (TextStyle::Heading, 23.0),
        (TextStyle::Small, 12.0),
    ] {
        style.text_styles.insert(kind, FontId::proportional(size));
    }
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::monospace(13.0));
    style
}

pub struct Appearance {
    pub theme: Theme,
    path: Option<PathBuf>,
    save_error: Option<String>,
}

impl Appearance {
    pub fn load(context: &Context) -> Self {
        let path = ProjectDirs::from("org", "AirStrike", "AirStrike")
            .map(|dirs| dirs.config_dir().join("desktop-theme.json"));
        Self::read(path, context)
    }

    pub(crate) fn read(path: Option<PathBuf>, context: &Context) -> Self {
        let theme = path
            .as_ref()
            .and_then(|file| fs::read(file).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let appearance = Self {
            theme,
            path,
            save_error: None,
        };
        appearance.apply(context);
        appearance
    }

    pub(crate) fn apply(&self, context: &Context) {
        let mode = if self.theme.is_dark() {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        };
        context.set_theme(mode);
        context.set_style_of(mode, style(self.theme));
    }

    fn persist(&self) -> io::Result<()> {
        let Some(file) = &self.path else {
            return Err(io::Error::other("Missing settings directory"));
        };
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(file, serde_json::to_vec(&self.theme)?)
    }

    pub fn picker(&mut self, ui: &mut Ui) {
        let previous = self.theme;
        ComboBox::from_id_salt("appearance")
            .width(158.0)
            .selected_text(self.theme.to_string())
            .show_ui(ui, |ui| {
                for theme in Theme::ALL {
                    ui.selectable_value(&mut self.theme, theme, theme.to_string());
                }
            })
            .response
            .on_hover_text("Color theme");
        if self.theme != previous {
            self.apply(ui.ctx());
            self.save_error = self
                .persist()
                .err()
                .map(|e| format!("Could not save theme. {e}"));
        }
        if let Some(error) = &self.save_error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_palette_applies_and_round_trips_without_working_data() {
        let context = Context::default();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings/theme.json");
        for theme in Theme::ALL {
            let mut appearance = Appearance::read(Some(path.clone()), &context);
            appearance.theme = theme;
            appearance.persist().unwrap();
            assert_eq!(
                fs::read(&path).unwrap(),
                serde_json::to_vec(&theme).unwrap()
            );
            let reloaded = Appearance::read(Some(path.clone()), &context);
            assert_eq!(reloaded.theme, theme);
            let visuals = &context.global_style().visuals;
            assert_eq!(visuals.dark_mode, theme.is_dark());
            assert_eq!(visuals.panel_fill, rgb(theme.palette().bg));
            assert_eq!(visuals.hyperlink_color, rgb(theme.palette().accent));
            assert_eq!(
                visuals.selection.stroke.color,
                rgb(theme.palette().on_accent)
            );
        }
        fs::write(&path, "broken").unwrap();
        assert_eq!(
            Appearance::read(Some(path), &context).theme,
            Theme::MaterialLight
        );
    }
}
