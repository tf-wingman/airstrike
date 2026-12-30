//! Target workspaces remain accessible even with a narrow navigation rail.
use crate::appearance::accent;
use eframe::egui::{
    Align2, Color32, CursorIcon, FontId, Pos2, RichText, Role, Sense, Shape, Stroke, StrokeKind,
    Ui, WidgetInfo, vec2,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Overview,
    Hosts,
    Matrix,
    Cases,
    Campaigns,
    Plan,
    Runs,
    Results,
    Incidents,
    Agents,
    Programs,
    Settings,
}

pub(crate) const GROUPS: &[(&str, &[Page])] = &[
    ("", &[Page::Overview]),
    (
        "Test Design",
        &[Page::Hosts, Page::Matrix, Page::Cases, Page::Campaigns],
    ),
    (
        "Test Execution",
        &[Page::Runs, Page::Results, Page::Incidents],
    ),
    ("Automation", &[Page::Agents, Page::Programs]),
    ("", &[Page::Settings]),
];
pub fn icon() -> eframe::egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/airstrike.png"))
        .expect("bundled AirStrike icon is a PNG")
}

pub fn brand(ui: &mut Ui) {
    use eframe::egui::{ColorImage, Id, TextureHandle, TextureOptions};
    let id = Id::unique("airstrike-logo");
    let texture = ui
        .data(|data| data.get_temp::<TextureHandle>(id))
        .unwrap_or_else(|| {
            let icon = icon();
            let image = ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            );
            let texture = ui
                .ctx()
                .load_texture("AirStrike", image, TextureOptions::LINEAR);
            ui.data_mut(|data| data.insert_temp(id, texture.clone()));
            texture
        });
    ui.horizontal(|ui| {
        ui.image((texture.id(), vec2(32., 32.)));
        ui.label(RichText::new("AirStrike").size(21.).strong());
    });
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Hosts => "Resources",
            Self::Matrix => "Spec Matrices",
            Self::Cases => "Test Cases",
            Self::Campaigns => "Campaigns",
            Self::Plan => "Plan a run",
            Self::Runs => "Runs",
            Self::Results => "Results",
            Self::Incidents => "Incidents",
            Self::Agents => "Agents",
            Self::Programs => "Programs",
            Self::Settings => "Settings",
        }
    }

    /// Small line drawings in a 16-point square. Avoid relying on a particular
    /// platform's symbol fonts for the navigation icons.
    fn draw(self, ui: &Ui, center: Pos2, color: Color32) {
        let paint = ui.painter();
        let pos = |x: i8, y: i8| center + vec2(x as f32 - 8.0, y as f32 - 8.0);
        let stroke = Stroke::new(1.45, color);
        let path = |points: &[(i8, i8)]| {
            let vertices = points.iter().map(|&(x, y)| pos(x, y)).collect();
            paint.add(Shape::line(vertices, stroke));
        };
        let rect = |x, y, w, h| {
            paint.rect_stroke(
                eframe::egui::Rect::from_min_max(pos(x, y), pos(x + w, y + h)),
                1,
                stroke,
                StrokeKind::Middle,
            );
        };
        match self {
            Self::Overview | Self::Matrix => {
                rect(1, 1, 14, 14);
                path(&[(1, 6), (15, 6)]);
                path(&[(6, 1), (6, 15)]);
                if self == Self::Matrix {
                    path(&[(1, 10), (15, 10)]);
                    path(&[(10, 1), (10, 15)]);
                }
            }
            Self::Hosts => {
                for y in [2, 9] {
                    rect(1, y, 14, 5);
                    path(&[(3, y + 2), (5, y + 2)]);
                }
            }
            Self::Cases => {
                rect(2, 1, 12, 14);
                path(&[(5, 8), (7, 10), (11, 6)]);
            }
            Self::Campaigns => {
                path(&[
                    (2, 15),
                    (2, 1),
                    (8, 1),
                    (9, 3),
                    (14, 3),
                    (14, 10),
                    (9, 10),
                    (8, 8),
                    (2, 8),
                ]);
            }
            Self::Plan => {
                for y in [3, 8, 13] {
                    path(&[(6, y), (15, y)]);
                    paint.circle_filled(pos(2, y), 1.3, color);
                }
            }
            Self::Runs => {
                paint.circle_stroke(center, 7.0, stroke);
                paint.add(Shape::convex_polygon(
                    vec![pos(6, 4), pos(12, 8), pos(6, 12)],
                    color,
                    Stroke::NONE,
                ));
            }
            Self::Results => {
                for (x, y) in [(2, 10), (8, 4), (14, 7)] {
                    paint.line_segment([pos(x, y), pos(x, 14)], Stroke::new(2.6, color));
                }
            }
            Self::Incidents => {
                path(&[(8, 1), (15, 14), (1, 14), (8, 1)]);
                path(&[(8, 6), (8, 9)]);
                paint.circle_filled(pos(8, 11), 0.9, color);
            }
            Self::Agents => {
                paint.circle_stroke(pos(8, 5), 3.3, stroke);
                path(&[(2, 15), (2, 13), (5, 11), (11, 11), (14, 13), (14, 15)]);
            }
            Self::Programs => {
                path(&[(4, 4), (1, 8), (4, 12)]);
                path(&[(12, 4), (15, 8), (12, 12)]);
                path(&[(10, 2), (6, 14)]);
            }
            Self::Settings => {
                for (x, y) in [(5, 4), (11, 12)] {
                    path(&[(1, y), (x - 2, y)]);
                    path(&[(x + 2, y), (15, y)]);
                    paint.circle_stroke(pos(x, y), 2., stroke);
                }
            }
        }
    }

    fn button(self, ui: &mut Ui, active: bool) -> bool {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 33.), Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(Role::Button, ui.is_enabled(), active, self.title())
        });
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        let paint = ui.painter();
        if active {
            paint.rect_filled(rect, 6, accent(ui).gamma_multiply(0.11));
        } else if response.hovered() {
            paint.rect_filled(rect, 6, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        if response.has_focus() {
            paint.rect_stroke(rect, 6, Stroke::new(1., accent(ui)), StrokeKind::Inside);
        }
        let color = if active {
            accent(ui)
        } else {
            ui.visuals().text_color()
        };
        if rect.width() < 110. {
            self.draw(ui, rect.center(), color);
            return response.on_hover_text(self.title()).clicked();
        }
        self.draw(ui, rect.left_center() + vec2(19., 0.), color);
        paint.text(
            rect.left_center() + vec2(39., 0.),
            Align2::LEFT_CENTER,
            self.title(),
            FontId::proportional(14.),
            color,
        );
        response.clicked()
    }
}

pub fn rail(ui: &mut Ui, current: Page) -> Option<Page> {
    let mut selection = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.;
        for &(name, pages) in GROUPS {
            ui.add_space(12.);
            if !name.is_empty() && ui.available_width() >= 110. {
                ui.horizontal(|ui| {
                    ui.add_space(10.);
                    ui.label(RichText::new(name.to_uppercase()).size(10.5).weak());
                });
            }
            ui.add_space(4.);
            for &page in pages {
                let active = page == current || (page == Page::Runs && current == Page::Plan);
                if page.button(ui, active) {
                    selection = Some(page);
                }
            }
        }
    });
    selection
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;
    use eframe::egui::{Context, Event, Modifiers, PointerButton, RawInput};
    use std::collections::HashSet;

    #[test]
    fn the_target_rail_groups_design_execution_and_automation() {
        let groups: Vec<_> = GROUPS
            .iter()
            .map(|(name, pages)| {
                (
                    *name,
                    pages.iter().map(|page| page.title()).collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            groups,
            [
                ("", vec!["Overview"]),
                (
                    "Test Design",
                    vec!["Resources", "Spec Matrices", "Test Cases", "Campaigns"]
                ),
                ("Test Execution", vec!["Runs", "Results", "Incidents"]),
                ("Automation", vec!["Agents", "Programs"]),
                ("", vec!["Settings"]),
            ]
        );
    }

    #[test]
    fn every_page_has_a_distinct_label_and_keyboard_focus() {
        let mut labels = HashSet::new();
        for &(_, pages) in GROUPS {
            for &page in pages {
                assert!(labels.insert(page.title()));
                let ctx = Context::default();
                ctx.run_ui(RawInput::default(), |ui| {
                    assert!(!page.button(ui, false));
                })
                .textures_delta
                .clear();
                let key = |key| Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                };
                let mut clicked = false;
                for keypress in [eframe::egui::Key::Tab, eframe::egui::Key::Enter] {
                    ctx.run_ui(
                        RawInput {
                            events: vec![key(keypress)],
                            ..Default::default()
                        },
                        |ui| clicked |= page.button(ui, false),
                    )
                    .textures_delta
                    .clear();
                }
                assert!(clicked, "{}", page.title());
            }
        }
    }

    #[test]
    fn clicking_the_first_rail_item_opens_overview() {
        let ctx = Context::default();
        let point = pos2(40., 34.);
        let press = |pressed| Event::PointerButton {
            pos: point,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut next = None;
        for events in [
            vec![Event::PointerMoved(point)],
            vec![press(true)],
            vec![press(false)],
        ] {
            ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(193.);
                    if let Some(destination) = rail(ui, Page::Runs) {
                        next = Some(destination);
                    }
                },
            )
            .textures_delta
            .clear();
        }
        assert_eq!(next, Some(Page::Overview));
    }
}
