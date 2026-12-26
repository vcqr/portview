//! Custom overlays: ContextMenu, AboutDialog, MessageBox and Notification Toast.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, Context, FontWeight, Image, ImageFormat, ImageSource,
    InteractiveElement, IntoElement, MouseButton, ParentElement, StatefulInteractiveElement as _,
    Styled, Window, div, img, px,
};
use rust_i18n::t;

use crate::app::PortViewApp;
use crate::state::ToastKind;
use crate::theme::{Palette, overlay_color, radius_lg, radius_md, radius_sm, white};
use crate::ui_common::{
    ICON_CIRCLE_X, ICON_FOLDER_OPEN, ICON_INFO, ICON_X, ghost_icon_button, icon,
};

fn about_logo() -> Option<Arc<Image>> {
    static LOGO: LazyLock<Option<Arc<Image>>> = LazyLock::new(|| {
        let bytes = include_bytes!("../assets/app-logo.png").to_vec();
        Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
    });
    LOGO.clone()
}

impl PortViewApp {
    pub(crate) fn render_context_menu(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.state.context_menu.show {
            return None;
        }
        let palette = Palette::new(self.state.is_dark_mode);
        let pos_x = self.state.context_menu.x;
        let pos_y = self.state.context_menu.y;

        let mut items = div().flex().flex_col();

        // 1. Process details — always shown, never visually disabled.
        items = items.child(context_menu_item(
            "ctx-details",
            ICON_INFO,
            t!("contextMenu.processDetails").to_string(),
            false,
            &palette,
            cx.listener(|this, _, window, cx| this.context_menu_show_details(window, cx)),
        ));

        // 2. Open containing folder — only when pid is truthy.
        if self.state.context_menu_shows_open_folder() {
            items = items.child(context_menu_item(
                "ctx-open-folder",
                ICON_FOLDER_OPEN,
                t!("contextMenu.openContainingFolder").to_string(),
                false,
                &palette,
                cx.listener(|this, _, window, cx| this.context_menu_open_folder(window, cx)),
            ));
        }

        // 3. Kill process — always shown, red danger item, no separator above it.
        items = items.child(context_menu_item(
            "ctx-kill",
            ICON_CIRCLE_X,
            t!("contextMenu.killProcess").to_string(),
            true,
            &palette,
            cx.listener(|this, _, window, cx| this.context_menu_kill_process(window, cx)),
        ));

        // No stopPropagation here: original <li> click bubbles to document click
        // (hideContextMenu), and clicking menu padding also closes it via document.
        let menu = div()
            .id("pv-context-menu")
            .occlude()
            .absolute()
            .left(px(pos_x))
            .top(px(pos_y))
            .min_w(px(180.))
            .p(px(4.))
            .bg(palette.bg_panel)
            .border_1()
            .border_color(palette.border)
            .rounded(radius_md())
            .shadow(palette.shadow_lg())
            .overflow_hidden()
            .child(items);

        Some(menu.into_any_element())
    }

    pub(crate) fn render_about_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.state.show_about {
            return None;
        }
        let palette = Palette::new(self.state.is_dark_mode);
        let vw: f32 = window.viewport_size().width.into();
        let vh: f32 = window.viewport_size().height.into();
        let card_w = (vw * 0.9).min(460.0);
        let max_h = vh * 0.8;

        let header = div()
            .w_full()
            .px(px(20.))
            .py(px(14.))
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(palette.border)
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(palette.text_1)
                    .child(t!("about.title").to_string()),
            )
            .child(
                ghost_icon_button(
                    "about-close-x",
                    icon(ICON_X, 16., palette.text_3),
                    28.,
                    &palette,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.state.show_about = false;
                        cx.notify();
                    }),
                ),
            );

        let mut logo_box = div().w_full().flex().items_center().justify_center();
        if let Some(logo) = about_logo() {
            logo_box = logo_box.child(img(ImageSource::Image(logo)).size(px(88.)));
        }

        let info = div()
            .w_full()
            .flex()
            .flex_col()
            .child(about_info_row(
                t!("about.appName").to_string(),
                t!("appTitle").to_string(),
                &palette,
            ))
            .child(about_info_row(
                t!("about.version").to_string(),
                env!("CARGO_PKG_VERSION").to_string(),
                &palette,
            ))
            .child(about_info_row(
                t!("about.description").to_string(),
                t!("about.descriptionText").to_string(),
                &palette,
            ))
            .child(about_info_row(
                t!("about.author").to_string(),
                "vcyang".to_string(),
                &palette,
            ))
            .child(about_github_row(&palette));

        let content = div()
            .w_full()
            .flex_1()
            .px(px(20.))
            .py(px(24.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(logo_box)
            .child(info);

        let ok_btn = div()
            .id("about-ok-btn")
            .h(px(32.))
            .px(px(18.))
            .rounded(radius_sm())
            .bg(palette.accent)
            .text_color(white())
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(palette.accent_hover))
            .child(t!("about.okButton").to_string())
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.state.show_about = false;
                    cx.notify();
                }),
            );

        let footer = div()
            .w_full()
            .px(px(20.))
            .py(px(14.))
            .border_t_1()
            .border_color(palette.border)
            .flex()
            .justify_end()
            .child(ok_btn);

        let card = div()
            .id("about-dialog-card")
            .w(px(card_w))
            .max_h(px(max_h))
            .flex()
            .flex_col()
            .bg(palette.bg_panel)
            .border_1()
            .border_color(palette.border)
            .rounded(radius_lg())
            .shadow(palette.shadow_lg())
            .overflow_hidden()
            .text_color(palette.text_1)
            .child(header)
            .child(content)
            .child(footer);

        // Original About overlay has NO click-to-close and NO Esc handler.
        let overlay = div()
            .id("about-modal-overlay")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(overlay_color())
            .flex()
            .items_center()
            .justify_center()
            .child(card);

        Some(overlay.into_any_element())
    }

    pub(crate) fn render_message_box(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.state.message_box.visible {
            return None;
        }
        let palette = Palette::new(self.state.is_dark_mode);

        let header = div()
            .w_full()
            .px(px(20.))
            .py(px(14.))
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(palette.border)
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(palette.text_1)
                    .child(self.state.message_box.title.clone()),
            )
            .child(
                ghost_icon_button(
                    "msgbox-close-x",
                    icon(ICON_X, 16., palette.text_3),
                    28.,
                    &palette,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.state.close_message_box();
                        cx.notify();
                    }),
                ),
            );

        let content = div().w_full().flex().items_start().p(px(20.)).child(
            div()
                .flex_1()
                .whitespace_normal()
                .text_size(px(13.5))
                .line_height(px(21.))
                .text_color(palette.text_1)
                .child(self.state.message_box.content.clone()),
        );

        let confirm_btn = div()
            .id("msgbox-confirm-btn")
            .h(px(32.))
            .px(px(16.))
            .rounded(radius_sm())
            .bg(palette.accent)
            .text_color(white())
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(palette.accent_hover))
            // Original MessageBox confirmText default hardcoded '确定'.
            .child("确定")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.state.close_message_box();
                    cx.notify();
                }),
            );

        let footer = div()
            .w_full()
            .px(px(20.))
            .py(px(14.))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .child(confirm_btn);

        let card = div()
            .id("message-box-card")
            .min_w(px(320.))
            .max_w(px(500.))
            .bg(palette.bg_panel)
            .border_1()
            .border_color(palette.border)
            .rounded(radius_lg())
            .shadow(palette.shadow_lg())
            .overflow_hidden()
            .flex()
            .flex_col()
            // Equivalent to `@click.stop` on `.message-box`: clicks inside do
            // not reach overlay or document handlers.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(content)
            .child(footer);

        let overlay = div()
            .id("message-box-overlay")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(overlay_color())
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.state.close_message_box();
                    cx.notify();
                }),
            )
            .child(card);

        Some(overlay.into_any_element())
    }

    pub(crate) fn render_toast(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.state.notification.visible {
            return None;
        }
        let palette = Palette::new(self.state.is_dark_mode);
        let bar_color = match self.state.notification.kind {
            ToastKind::Success => palette.success,
            ToastKind::Error => palette.danger,
            ToastKind::Info => palette.chart_cyan,
        };

        let close_btn = div()
            .id("toast-close")
            .w(px(24.))
            .h(px(24.))
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_size(px(16.))
            .font_weight(FontWeight::BOLD)
            .text_color(palette.text_3)
            .hover(move |s| s.bg(palette.bg_hover).text_color(palette.text_1))
            .child("×")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.state.dismiss_notification();
                    cx.notify();
                }),
            );

        let inner = div()
            .w_full()
            .px(px(14.))
            .py(px(12.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .mr(px(10.))
                    .whitespace_normal()
                    .text_size(px(13.))
                    .text_color(palette.text_1)
                    .child(self.state.notification.message.clone()),
            )
            .child(close_btn);

        let card = div()
            .occlude()
            .relative()
            .min_w(px(300.))
            .max_w(px(500.))
            .bg(palette.bg_panel)
            .border_1()
            .border_color(palette.border)
            .rounded(radius_md())
            .shadow(palette.shadow_lg())
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(3.))
                    .bg(bar_color),
            )
            .child(inner);

        let animated = card.with_animation(
            "pv-toast-slide",
            Animation::new(Duration::from_millis(250))
                .with_easing(|t: f32| 1.0 - (1.0 - t).powi(2)),
            |el, delta| el.relative().left(px((1.0 - delta) * 320.0)).opacity(delta),
        );

        let positioned = div()
            .absolute()
            .top(px(16.))
            .right(px(16.))
            .min_w(px(300.))
            .max_w(px(500.))
            .child(animated);

        Some(positioned.into_any_element())
    }
}

fn context_menu_item(
    id: &'static str,
    icon_path: &str,
    label: String,
    danger: bool,
    palette: &Palette,
    listener: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let fg = if danger {
        palette.danger
    } else {
        palette.text_1
    };
    let icon_color = if danger {
        palette.danger
    } else {
        palette.text_2
    };

    div()
        .id(id)
        .px(px(10.))
        .py(px(7.))
        .rounded(radius_sm())
        .flex()
        .items_center()
        .cursor_pointer()
        .text_size(px(13.))
        .line_height(px(15.6))
        .text_color(fg)
        .hover(move |s| {
            if danger {
                s.bg(palette.danger_weak)
            } else {
                s.bg(palette.bg_hover)
            }
        })
        .active(move |s| s.bg(palette.accent_weak))
        .child(
            div()
                .w(px(16.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .mr(px(10.))
                .child(icon(icon_path, 14., icon_color)),
        )
        .child(label)
        .on_mouse_down(MouseButton::Left, listener)
}

fn about_info_row(label: String, value: String, palette: &Palette) -> gpui::Div {
    div()
        .w_full()
        .mb(px(10.))
        .flex()
        .text_size(px(13.5))
        .line_height(px(21.))
        .text_color(palette.text_2)
        .child(
            div()
                .flex_shrink_0()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette.text_1)
                .child(format!("{}:", label)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .ml(px(4.))
                .whitespace_normal()
                .child(value),
        )
}

fn about_github_row(palette: &Palette) -> gpui::Div {
    let link = div()
        .id("about-github-link")
        .text_color(palette.accent)
        .cursor_pointer()
        .hover(move |s| s.underline())
        .child(t!("about.githubLink").to_string())
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.open_url("https://github.com/vcqr/portview");
        });
    div()
        .w_full()
        .mb(px(10.))
        .flex()
        .items_center()
        .text_size(px(13.5))
        .line_height(px(21.))
        .text_color(palette.text_2)
        .child(
            div()
                .flex_shrink_0()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette.text_1)
                .child(format!("{}:", t!("about.github"))),
        )
        .child(div().ml(px(4.)).child(link))
}
