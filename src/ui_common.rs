//! Small shared UI builders (Lucide icons, tooltips, 28px token inputs).

use std::time::Duration;

use gpui::{
    AnyView, App, Div, ElementId, Entity, Hsla, InteractiveElement as _, ParentElement,
    SharedString, Stateful, Styled, Window, div, px, svg,
};
use gpui_kit::component::{
    Sizable as _,
    input::{Input, InputState},
    tooltip::Tooltip,
};

use crate::theme::{Palette, radius_sm};

pub const ICON_REFRESH_CW: &str = "icons/refresh-cw.svg";
pub const ICON_SUN: &str = "icons/sun.svg";
pub const ICON_MOON: &str = "icons/moon.svg";
pub const ICON_WAYPOINTS: &str = "icons/waypoints.svg";
pub const ICON_GLOBE: &str = "icons/globe.svg";
pub const ICON_INFO: &str = "icons/info.svg";
pub const ICON_FOLDER_OPEN: &str = "icons/folder-open.svg";
pub const ICON_CIRCLE_X: &str = "icons/circle-x.svg";
pub const ICON_ALERT_TRIANGLE: &str = "icons/triangle-alert.svg";
pub const ICON_ARROW_LEFT: &str = "icons/arrow-left.svg";
pub const ICON_CHECK: &str = "icons/check.svg";
pub const ICON_CHEVRON_DOWN: &str = "icons/chevron-down.svg";
pub const ICON_CLOCK: &str = "icons/clock.svg";
pub const ICON_COPY: &str = "icons/copy.svg";
pub const ICON_CPU: &str = "icons/cpu.svg";
pub const ICON_GIT_BRANCH: &str = "icons/git-branch.svg";
pub const ICON_GIT_FORK: &str = "icons/git-fork.svg";
pub const ICON_MEMORY_STICK: &str = "icons/memory-stick.svg";
pub const ICON_X: &str = "icons/x.svg";

pub fn icon(path: &str, size: f32, color: Hsla) -> gpui::Svg {
    svg()
        .path(SharedString::from(path.to_string()))
        .size(px(size))
        .text_color(color)
        .flex_shrink_0()
}

pub fn icon_rotated(path: &str, size: f32, color: Hsla, degrees: f32) -> gpui::Svg {
    icon(path, size, color).with_transformation(gpui::Transformation::rotate(gpui::radians(
        degrees.to_radians(),
    )))
}

pub fn icon_spinning(path: &str, size: f32, color: Hsla, period_ms: u64) -> gpui::Svg {
    icon(path, size, color).with_timed_transformation(gpui::TimedTransformation::rotation(
        Duration::from_millis(period_ms),
        gpui::Transformation::default(),
    ))
}

/// Ghost icon button (no border, bg hover).
pub fn ghost_icon_button(
    id: impl Into<ElementId>,
    icon_el: gpui::Svg,
    size: f32,
    palette: &Palette,
) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .rounded(radius_sm())
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(palette.text_3)
        .hover(move |s| s.bg(palette.bg_hover).text_color(palette.text_1))
        .child(icon_el)
}

/// Mini 24x24 bordered button in drawer section headers.
pub fn mini_button(
    id: impl Into<ElementId>,
    icon_el: gpui::Svg,
    copied: bool,
    spinning: bool,
    palette: &Palette,
) -> Stateful<Div> {
    let border = if copied {
        palette.success
    } else {
        palette.border_strong
    };
    let bg = if copied {
        palette.success_weak
    } else {
        palette.bg_panel
    };
    let fg = if copied {
        palette.success
    } else if spinning {
        palette.accent
    } else {
        palette.text_2
    };
    div()
        .id(id)
        .w(px(24.))
        .h(px(24.))
        .flex_shrink_0()
        .rounded(radius_sm())
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| {
            s.border_color(palette.accent)
                .text_color(palette.accent)
                .bg(palette.accent_weak)
        })
        .child(icon_el)
}

pub fn text_tooltip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

pub fn two_line_tooltip(
    line1: String,
    line2: String,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| {
        let l1 = line1.clone();
        let l2 = line2.clone();
        Tooltip::element(move |_, _| {
            div()
                .flex()
                .flex_col()
                .max_w(px(520.))
                .child(div().whitespace_normal().child(l1.clone()))
                .child(div().text_size(px(11.)).child(l2.clone()))
        })
        .build(window, cx)
    }
}

/// Original MenuBar `.control-input` style wrapping gpui InputState with plain
/// text appearance (28px height, 6px radius, 8px horizontal padding, focus ring).
pub fn control_input(
    state: &Entity<InputState>,
    width: f32,
    palette: &Palette,
    mono: bool,
    focused: bool,
) -> Div {
    // Original `.control-input` is CSS content-box (no global border-box), so
    // outer width = declared width + 16px padding + 2px border = width + 18px.
    let mut wrapper = div()
        .w(px(width + 18.0))
        .h(px(28.))
        .flex_shrink_0()
        .rounded(radius_sm())
        .border_1()
        .border_color(if focused {
            palette.accent
        } else {
            palette.border_strong
        })
        .bg(palette.bg_panel)
        .items_center()
        .overflow_hidden()
        .text_size(px(12.))
        .text_color(palette.text_1);
    if mono {
        wrapper = wrapper.font_family(palette.mono_font());
    }
    if focused {
        wrapper = wrapper.shadow(palette.focus_ring());
    }
    wrapper.child(
        Input::new(state)
            .appearance(false)
            .small()
            .w_full()
            .px(px(8.))
            .text_size(px(12.)),
    )
}
