use gpui::{AnyElement, App};
use ui::{
    Label, LabelSize, brand_on_solid, brand_primary_gradient, brand_solid_border, prelude::*,
};
use zode_account::AccountUser;

/// What the account block at the top of the menu says: the name (the email when
/// the account has none) and, under it, the plan. A plan that has not been read
/// yet shows the email instead, so the block never goes missing.
#[derive(Debug, PartialEq, Eq)]
pub struct AccountHeaderText {
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    pub initial: String,
}

pub fn account_header_text(
    user: &AccountUser,
    plan_line: Option<SharedString>,
) -> AccountHeaderText {
    let name = user.name.clone().filter(|name| !name.trim().is_empty());
    let title = name.clone().unwrap_or_else(|| user.email.clone());
    let subtitle = plan_line.or_else(|| name.map(|_| user.email.clone()));
    let initial = title
        .chars()
        .find(|character| character.is_alphanumeric())
        .map(|character| character.to_uppercase().collect())
        .unwrap_or_else(|| "?".to_string());
    AccountHeaderText {
        title,
        subtitle,
        initial,
    }
}

/// The avatar tile, name and plan at the top of the account menu.
pub fn account_menu_header(
    user: &AccountUser,
    plan_line: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    let text = account_header_text(user, plan_line);

    h_flex()
        .w_full()
        .gap(rems_from_px(10.))
        .pt(rems_from_px(8.))
        .pb(rems_from_px(10.))
        .debug_selector(|| "account-menu-header".into())
        .child(
            h_flex()
                .debug_selector(|| "account-menu-header-tile".into())
                .size(rems_from_px(30.))
                .flex_none()
                .justify_center()
                .rounded(rems_from_px(8.))
                .bg(brand_primary_gradient(cx))
                .border_1()
                .border_color(brand_solid_border(cx))
                .child(
                    Label::new(text.initial)
                        .size(LabelSize::Small)
                        .weight(gpui::FontWeight::SEMIBOLD)
                        .color(Color::Custom(brand_on_solid(cx))),
                ),
        )
        .child(
            v_flex()
                .min_w_0()
                .child(
                    Label::new(text.title)
                        .weight(gpui::FontWeight::SEMIBOLD)
                        .truncate(),
                )
                .children(text.subtitle.map(|subtitle| {
                    Label::new(subtitle)
                        .size(LabelSize::XSmall)
                        .color(Color::Muted)
                        .truncate()
                })),
        )
        .into_any_element()
}
