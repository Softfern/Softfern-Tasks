//! Small building blocks shared by several screens.
//!
//! These compose Softfern UI components and tokens; they introduce no colours
//! or sizes of their own beyond what the theme provides.

use iced::widget::{Space, button as iced_button, container, progress_bar, row};
use iced::{Alignment, Background, Border, Color, Element, Length};
use softfern_core::icons::Icon;
use softfern_core::ui::theme::{ControlSize, RadiusToken, Space as Gap, Theme, with_alpha};
use softfern_core::ui::{styles, text};
use softfern_tasks_shared::Tag;

/// A small filled circle in a project or tag colour.
pub fn color_dot<'a, M: 'a>(theme: &Theme, color: Color, size: f32) -> Element<'a, M> {
    let radius = size / 2.0;
    let border = theme.ui_palette().border;
    container(Space::new())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                color: border,
                width: 0.0,
                radius: radius.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// A compact label for a tag, outlined in the tag colour.
pub fn tag_chip<'a, M: 'a>(theme: &Theme, tag: &Tag) -> Element<'a, M> {
    let color = crate::config::parse_color(&tag.color);
    let radius = theme.radius(RadiusToken::Pill);
    container(
        text::caption(theme, format!("#{}", tag.name)).color(theme.ui_palette().text_secondary),
    )
    .padding([1.0, theme.space(Gap::Sm)])
    .style(move |_| container::Style {
        background: Some(Background::Color(with_alpha(color, 0.12))),
        border: Border {
            color: with_alpha(color, 0.55),
            width: 1.0,
            radius: radius.into(),
        },
        ..container::Style::default()
    })
    .into()
}

/// A selectable chip, used for tag filters and the tag picker.
pub fn toggle_chip<'a, M: Clone + 'a>(
    theme: &Theme,
    label: String,
    color: Color,
    selected: bool,
    on_press: M,
) -> Element<'a, M> {
    let palette = theme.ui_palette();
    let radius = theme.radius(RadiusToken::Pill);
    let content = row![
        color_dot(theme, color, 8.0),
        text::caption(theme, label).color(if selected {
            palette.text
        } else {
            palette.text_secondary
        }),
    ]
    .spacing(theme.space(Gap::Xs))
    .align_y(Alignment::Center);
    iced_button(content)
        .padding([theme.space(Gap::Xs) * 0.75, theme.space(Gap::Sm)])
        .on_press(on_press)
        .style(move |_, status| {
            let hovered = matches!(
                status,
                iced_button::Status::Hovered | iced_button::Status::Pressed
            );
            iced_button::Style {
                background: Some(Background::Color(if selected {
                    palette.accent_subtle
                } else if hovered {
                    palette.surface_hover
                } else {
                    palette.surface
                })),
                text_color: palette.text,
                border: Border {
                    color: if selected {
                        palette.accent
                    } else {
                        palette.border
                    },
                    width: 1.0,
                    radius: radius.into(),
                },
                ..iced_button::Style::default()
            }
        })
        .into()
}

/// A slim progress bar in the accent colour (or `color`).
pub fn progress<'a, M: 'a>(theme: &Theme, ratio: f32, color: Option<Color>) -> Element<'a, M> {
    let palette = theme.ui_palette();
    let bar = color.unwrap_or(palette.accent);
    let radius = theme.radius(RadiusToken::Pill);
    progress_bar(0.0..=1.0, ratio.clamp(0.0, 1.0))
        .girth(Length::Fixed(6.0))
        .length(Length::Fill)
        .style(move |_| progress_bar::Style {
            background: Background::Color(palette.background_subtle),
            bar: Background::Color(bar),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
        })
        .into()
}

/// A bordered card container.
pub fn card<'a, M: 'a>(
    theme: &Theme,
    content: impl Into<Element<'a, M>>,
) -> container::Container<'a, M> {
    let card_theme = theme.clone();
    container(content)
        .padding(theme.space(Gap::Lg))
        .width(Length::Fill)
        .style(move |_| styles::card(&card_theme))
}

/// A list section heading with an optional count.
pub fn section_header<'a, M: 'a>(
    theme: &Theme,
    title: &str,
    count: Option<usize>,
) -> Element<'a, M> {
    let palette = theme.ui_palette();
    let mut header = row![text::label(theme, title.to_owned()).color(palette.text_secondary)]
        .spacing(theme.space(Gap::Sm))
        .align_y(Alignment::Center);
    if let Some(count) = count {
        header = header.push(text::caption(theme, count.to_string()).color(palette.text_muted));
    }
    header.into()
}

/// An icon followed by a caption, for task metadata.
pub fn meta<'a, M: 'a>(theme: &Theme, icon: Icon, label: String, color: Color) -> Element<'a, M> {
    row![
        Icon::view::<M>(
            icon,
            theme.control_icon_size(ControlSize::Small) * 0.85,
            color
        ),
        text::caption(theme, label).color(color),
    ]
    .spacing(theme.space(Gap::Xs))
    .align_y(Alignment::Center)
    .into()
}

/// A clickable surface that highlights on hover, used for list rows.
pub fn row_button<'a, M: Clone + 'a>(
    theme: &Theme,
    content: impl Into<Element<'a, M>>,
    selected: bool,
    on_press: M,
) -> Element<'a, M> {
    let palette = theme.ui_palette();
    let radius = theme.radius(RadiusToken::Md);
    iced_button(content)
        .width(Length::Fill)
        .padding([theme.space(Gap::Sm), theme.space(Gap::Md)])
        .on_press(on_press)
        .style(move |_, status| {
            let background = match status {
                _ if selected => palette.accent_subtle,
                iced_button::Status::Hovered => palette.surface_hover,
                iced_button::Status::Pressed => palette.surface_active,
                _ => Color::TRANSPARENT,
            };
            iced_button::Style {
                background: Some(Background::Color(background)),
                text_color: palette.text,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..iced_button::Style::default()
            }
        })
        .into()
}

/// A colour swatch button for colour pickers.
pub fn swatch<'a, M: Clone + 'a>(
    theme: &Theme,
    hex: &str,
    selected: bool,
    on_press: M,
) -> Element<'a, M> {
    let palette = theme.ui_palette();
    let color = crate::config::parse_color(hex);
    let size = theme.control_height(ControlSize::Small);
    let radius = theme.radius(RadiusToken::Pill);
    let mark: Element<'a, M> = if selected {
        Icon::view::<M>(
            Icon::CheckCircle,
            size * 0.55,
            softfern_core::ui::theme::readable_text(color),
        )
    } else {
        Space::new().into()
    };
    iced_button(
        container(mark)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(size))
    .height(Length::Fixed(size))
    .padding(0)
    .on_press(on_press)
    .style(move |_, status| iced_button::Style {
        background: Some(Background::Color(color)),
        text_color: palette.text,
        border: Border {
            color: if selected || matches!(status, iced_button::Status::Hovered) {
                palette.focus_ring
            } else {
                palette.border
            },
            width: if selected { 2.0 } else { 1.0 },
            radius: radius.into(),
        },
        ..iced_button::Style::default()
    })
    .into()
}

/// A flexible horizontal gap.
pub fn fill<'a, M: 'a>() -> Element<'a, M> {
    Space::new().width(Length::Fill).into()
}
