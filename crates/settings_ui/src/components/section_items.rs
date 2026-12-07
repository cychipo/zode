use gpui::{FontWeight, IntoElement, ParentElement, Styled};
use ui::design_metrics::settings as metrics;
use ui::prelude::*;

/// A section's name above its card: 11px, semibold, muted, in capitals.
#[derive(IntoElement)]
pub struct SettingsSectionHeader {
    icon: Option<IconName>,
    label: SharedString,
    no_padding: bool,
    first: bool,
}

impl SettingsSectionHeader {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            no_padding: false,
            first: false,
        }
    }

    /// The first header of a page sits a little lower, under the page title.
    pub fn first(mut self, first: bool) -> Self {
        self.first = first;
        self
    }

    /// The header the label is drawn as: capitals, since GPUI has no
    /// `text-transform`.
    pub fn display_label(&self) -> String {
        self.label.to_uppercase()
    }
}

impl RenderOnce for SettingsSectionHeader {
    fn render(self, _: &mut Window, _cx: &mut App) -> impl IntoElement {
        let label = Label::new(self.display_label())
            .size(LabelSize::Custom(rems_from_px(
                metrics::SECTION_HEADER_SIZE,
            )))
            .weight(FontWeight::SEMIBOLD)
            .color(Color::Muted);

        v_flex()
            .w_full()
            .when(!self.no_padding, |this| {
                this.px(rems_from_px(metrics::PAGE_PADDING_X))
            })
            .pt(rems_from_px(if self.first { 4. } else { 0. }))
            .pb(rems_from_px(12.))
            .map(|this| {
                if let Some(icon) = self.icon {
                    this.child(
                        h_flex()
                            .gap_1p5()
                            .child(Icon::new(icon).color(Color::Muted))
                            .child(label),
                    )
                } else {
                    this.child(label)
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_name_is_drawn_in_capitals() {
        assert_eq!(
            SettingsSectionHeader::new("Fonts & text").display_label(),
            "FONTS & TEXT"
        );
    }
}
