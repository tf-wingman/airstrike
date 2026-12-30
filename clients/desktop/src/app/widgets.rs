use super::*;
use airstrike_sdk::Light;
use eframe::egui::{Label, Stroke, vec2};

pub(super) fn title(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).size(24.).strong());
}

pub(super) fn section(ui: &mut Ui, caption: impl Into<String>) {
    ui.add_space(8.);
    ui.label(RichText::new(caption).size(17.).strong());
    ui.separator();
}

pub(super) fn provenance(ui: &mut Ui, origin: impl Into<Option<Origin>>) {
    match origin.into().unwrap_or(Origin::Manual) {
        Origin::Manual => ui.weak("Manual"),
        Origin::Inferred => ui
            .colored_label(ui.visuals().warn_fg_color, "Inferred")
            .on_hover_text("Suggested by an Agent. Review with the Coordinator."),
        Origin::Approved => ui
            .colored_label(ui.visuals().hyperlink_color, "Approved")
            .on_hover_text("Endorsed by a person. Execution permissions are separate."),
    };
}

pub(super) fn action(ui: &mut Ui, caption: &str, denial: Option<&str>) -> bool {
    let response = ui.add_enabled(denial.is_none(), Button::new(caption));
    if let Some(reason) = denial {
        response.on_disabled_hover_text(reason);
        false
    } else {
        response.clicked()
    }
}

pub(super) fn call(ui: &mut Ui, caption: &str, denial: Option<&str>) -> bool {
    let response = ui.add_enabled(denial.is_none(), primary(ui, caption));
    if let Some(reason) = denial {
        response.on_disabled_hover_text(reason);
        false
    } else {
        response.clicked()
    }
}

pub(super) fn clip(ui: &mut Ui, text: impl Into<String>, width: f32) {
    let text = display_text(&text.into());
    ui.allocate_ui_with_layout(
        vec2(width, 24.),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add(Label::new(RichText::new(&text).weak()).truncate())
                .on_hover_text(text);
        },
    );
}

pub(super) fn light(ui: &mut Ui, theme: Theme, light: Light, label: &str) {
    let palette = theme.palette();
    let text_color = if light == Light::White {
        palette.text
    } else {
        light.color(palette)
    };
    if light != Light::Dash {
        let (rect, _) = ui.allocate_exact_size(vec2(11., 11.), egui::Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 5., rgb(light.color(palette)));
        if light == Light::White {
            ui.painter()
                .circle_stroke(rect.center(), 5., Stroke::new(1., rgb(palette.muted)));
        }
    }
    ui.colored_label(rgb(text_color), format!("{} {label}", light.symbol()));
}

pub(super) fn quantity(n: usize, unit: &str) -> String {
    let suffix = if n == 1 { "" } else { "s" };
    format!("{n} {unit}{suffix}")
}

pub(super) fn details<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>()
        .join("   •   ")
}

pub(super) fn counts(c: &Counts) -> String {
    [
        (c.fail, "failed"),
        (c.error, if c.error == 1 { "error" } else { "errors" }),
        (c.blocked, "blocked"),
        (c.inconclusive, "inconclusive"),
        (c.running, "running"),
        (c.not_run, "not run"),
        (c.pass, "passed"),
    ]
    .into_iter()
    .filter(|(n, _)| *n != 0)
    .map(|(n, word)| format!("{n} {word}"))
    .collect::<Vec<_>>()
    .join("   ·   ")
}

pub(super) fn count_label(ui: &mut Ui, c: &Counts) {
    // An empty label in a wrapped row moves the next widget over the first.
    let text = counts(c);
    if !text.is_empty() {
        ui.label(text);
    }
}

pub(super) fn assessment_summary(ui: &mut Ui, theme: Theme, assessment: &Assessment) {
    light(
        ui,
        theme,
        airstrike_sdk::verdict_light(assessment.verdict),
        &assessment.verdict.to_string().replace('_', " "),
    );
    count_label(ui, &assessment.counts);
    let provisional = assessment.checks.iter().filter(|c| c.provisional).count();
    if provisional != 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            quantity(provisional, "provisional assertion"),
        );
    }
}

pub(super) fn short(id: Uuid) -> String {
    let value = id.simple().to_string();
    value[value.len() - 8..].into()
}

pub(super) fn json(ui: &mut Ui, value: &impl serde::Serialize) {
    let text = serde_json::to_string_pretty(value).unwrap_or_default();
    if ui.button("Copy JSON").clicked() {
        ui.ctx().copy_text(text.clone());
    }
    ui.monospace(text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_job_and_optional_metadata_have_clear_labels() {
        assert_eq!(quantity(1, "job"), "1 job");
        assert_eq!(quantity(0, "trial"), "0 trials");
        assert_eq!(details(["author", "", "  ", "4s"]), "author   •   4s");
        assert_eq!(
            counts(&Counts {
                error: 1,
                ..Default::default()
            }),
            "1 error"
        );
    }
}
