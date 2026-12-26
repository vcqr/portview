//! Custom `DropdownSelect` faithful to `src/components/DropdownSelect.vue`.

use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, StatefulInteractiveElement as _, Styled, Window, canvas, div, px,
};
use rust_i18n::t;

use crate::app::{OpenDropdownFromTrigger, PortViewApp};
use crate::state::{DropdownKind, STATE_FILTER_LABEL_KEYS, STATE_FILTER_VALUES};
use crate::theme::{Palette, radius_sm};
use crate::ui_common::{ICON_CHECK, icon, icon_rotated};

const INTERVALS: [u64; 5] = [1, 2, 3, 5, 10];

impl PortViewApp {
    pub(crate) fn dropdown_options(&self, kind: DropdownKind) -> Vec<(String, String)> {
        match kind {
            DropdownKind::State => STATE_FILTER_VALUES
                .iter()
                .zip(STATE_FILTER_LABEL_KEYS.iter())
                .map(|(v, k)| (v.to_string(), t!(*k).to_string()))
                .collect(),
            DropdownKind::Interval => INTERVALS
                .iter()
                .map(|n| {
                    let value = n.to_string();
                    let label = format!("{}{}", n, t!("menu.refreshInterval"));
                    (value, label)
                })
                .collect(),
            DropdownKind::Lang => vec![
                ("zh".to_string(), t!("zh").to_string()),
                ("en".to_string(), t!("en").to_string()),
            ],
        }
    }

    pub(crate) fn dropdown_current_value(&self, kind: DropdownKind) -> String {
        match kind {
            DropdownKind::State => self.state.filter_state.clone(),
            DropdownKind::Interval => self.state.selected_refresh_interval.to_string(),
            DropdownKind::Lang => {
                let loc = rust_i18n::locale();
                let loc_str: &str = &loc;
                if loc_str == "zh-CN" {
                    "zh".to_string()
                } else {
                    loc_str.to_string()
                }
            }
        }
    }

    pub(crate) fn dropdown_disabled(&self, kind: DropdownKind) -> bool {
        kind == DropdownKind::Interval && !self.state.auto_refresh
    }

    pub(crate) fn dropdown_display_label(&self, kind: DropdownKind) -> String {
        let cur = self.dropdown_current_value(kind);
        self.dropdown_options(kind)
            .into_iter()
            .find(|(v, _)| v == &cur)
            .map(|(_, l)| l)
            .unwrap_or(cur) // DropdownSelect falls back to raw modelValue
    }

    pub(crate) fn toggle_dropdown_by_kind(
        &mut self,
        kind: DropdownKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dropdown_disabled(kind) {
            return;
        }
        self.state.hide_context_menu();
        let options = self.dropdown_options(kind);
        let cur = self.dropdown_current_value(kind);
        let idx = options.iter().position(|(v, _)| v == &cur).unwrap_or(0);
        self.state.toggle_dropdown(kind, idx);
        // Focus the trigger when opening (or closing) so the keyboard focus path
        // runs through the root dropdown key_context (like an HTML <button>).
        window.focus(&self.dropdown_focus[kind.index()], cx);
        if self.state.open_dropdown == Some(kind) {
            self.dropdown_scroll[kind.index()].scroll_to_item(idx);
        }
        cx.notify();
    }

    pub(crate) fn step_dropdown_active(
        &mut self,
        down: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(kind) = self.state.open_dropdown else {
            return;
        };
        let count = self.dropdown_options(kind).len();
        if count == 0 {
            return;
        }
        let cur = self.state.dropdown_active[kind.index()].min(count - 1);
        let next = if down {
            (cur + 1) % count
        } else {
            (cur + count - 1) % count
        };
        self.state.dropdown_active[kind.index()] = next;
        self.dropdown_scroll[kind.index()].scroll_to_item(next);
        cx.notify();
    }

    pub(crate) fn confirm_dropdown_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.state.open_dropdown else {
            return;
        };
        let options = self.dropdown_options(kind);
        if options.is_empty() {
            self.state.close_dropdown();
            cx.notify();
            return;
        }
        let idx = self.state.dropdown_active[kind.index()].min(options.len() - 1);
        let value = options[idx].0.clone();
        self.select_dropdown_value(kind, value, window, cx);
    }

    pub(crate) fn select_dropdown_value(
        &mut self,
        kind: DropdownKind,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cur = self.dropdown_current_value(kind);
        self.state.close_dropdown();
        if value == cur {
            cx.notify();
            return; // Original never emits update when value unchanged.
        }
        match kind {
            DropdownKind::State => {
                self.state.filter_state = value;
                self.apply_local_filters_now(cx);
                self.load_connections(window, cx);
            }
            DropdownKind::Interval => {
                if let Ok(secs) = value.parse::<u64>() {
                    self.change_refresh_interval(secs, window, cx);
                }
            }
            DropdownKind::Lang => {
                self.change_language(&value, window, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn render_dropdown_trigger(
        &mut self,
        kind: DropdownKind,
        min_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = Palette::new(self.state.is_dark_mode);
        let open = self.state.open_dropdown == Some(kind);
        let disabled = self.dropdown_disabled(kind);
        let label = self.dropdown_display_label(kind);
        let focus_handle = self.dropdown_focus[kind.index()].clone();
        let focused = focus_handle.is_focused(window);
        let bounds_cell = self.dropdown_trigger_bounds[kind.index()].clone();

        let border_color = if focused || open {
            palette.accent
        } else {
            palette.border_strong
        };
        let chevron = if open {
            icon_rotated("icons/chevron-down.svg", 13., palette.text_3, 180.0)
        } else {
            icon("icons/chevron-down.svg", 13., palette.text_3)
        };

        let inner = div()
            .w_full()
            .min_w(px(min_width))
            .h(px(28.))
            .px(px(8.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .rounded(radius_sm())
            .border_1()
            .border_color(border_color)
            .bg(if disabled {
                palette.bg_subtle
            } else {
                palette.bg_panel
            })
            .text_size(px(12.))
            .text_color(if disabled {
                palette.text_3
            } else {
                palette.text_1
            })
            .hover(move |s| {
                if disabled {
                    s
                } else {
                    s.border_color(palette.accent)
                }
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(label),
            )
            .child(chevron);

        let bounds_for_canvas = bounds_cell.clone();
        let bounds_probe = canvas(
            move |bounds, _, _| {
                *bounds_for_canvas.borrow_mut() = bounds;
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let mut root = div()
            .id(ElementId::Name(SharedString::from(format!(
                "dropdown-trigger-{}",
                kind.index()
            ))))
            .relative()
            .min_w(px(min_width))
            .flex_shrink_0()
            .track_focus(&focus_handle)
            .tab_stop(!disabled)
            .opacity(if disabled { 0.55 } else { 1.0 })
            .cursor(if disabled {
                gpui::CursorStyle::OperationNotAllowed
            } else {
                gpui::CursorStyle::PointingHand
            })
            .child(inner)
            .child(bounds_probe);

        if self.state.open_dropdown.is_none() && !disabled {
            root = root.key_context("PortViewDropdownTrigger");
        }

        if disabled {
            root = root.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        } else {
            root = root
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.toggle_dropdown_by_kind(kind, window, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_action(
                    cx.listener(move |this, _: &OpenDropdownFromTrigger, window, cx| {
                        if this.state.open_dropdown.is_none() {
                            this.toggle_dropdown_by_kind(kind, window, cx);
                        }
                        cx.stop_propagation();
                    }),
                );
        }

        root.into_any_element()
    }

    pub(crate) fn render_dropdown_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let kind = self.state.open_dropdown?;
        let palette = Palette::new(self.state.is_dark_mode);
        let options = self.dropdown_options(kind);
        let cur = self.dropdown_current_value(kind);
        let active_index =
            self.state.dropdown_active[kind.index()].min(options.len().saturating_sub(1));

        let bounds = *self.dropdown_trigger_bounds[kind.index()].borrow();
        let trigger_w: f32 = bounds.size.width.into();
        let trigger_left: f32 = bounds.left().into();
        let trigger_bottom: f32 = bounds.bottom().into();
        let inner_w: f32 = window.viewport_size().width.into();

        // Approximate measured panel width for the right-edge clamp formula
        // (DropdownSelect.vue lines 109-115).
        let est_text_w = options
            .iter()
            .map(|(_, label)| {
                label
                    .chars()
                    .map(|c| if (c as u32) > 0x2e80 { 12.5 } else { 7.0 })
                    .sum::<f32>()
            })
            .fold(0.0_f32, f32::max);
        let panel_w = (est_text_w + 40.0).max(trigger_w);
        let max_left = inner_w - panel_w - 8.0;
        let final_left = if trigger_left > max_left {
            max_left.max(8.0)
        } else {
            trigger_left
        };
        let top = trigger_bottom + 4.0;

        let scroll_handle = self.dropdown_scroll[kind.index()].clone();

        let mut list = div()
            .id(("dropdown-scroll", kind.index()))
            .max_h(px(270.))
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&scroll_handle)
            .flex()
            .flex_col()
            .gap(px(1.))
            // Scrolling inside the panel must not bubble to root's close-on-scroll.
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        for (ix, (value, label)) in options.into_iter().enumerate() {
            let selected = value == cur;
            let active = ix == active_index;
            let row_bg = if active {
                palette.bg_hover
            } else {
                palette.bg_panel
            };
            let row_fg = if selected {
                palette.accent
            } else if active {
                palette.text_1
            } else {
                palette.text_2
            };
            let mut row = div()
                .id(("dropdown-option", ix + kind.index() * 100))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(4.))
                .bg(row_bg)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .whitespace_nowrap()
                .text_size(px(12.))
                .cursor_pointer()
                .text_color(row_fg)
                .hover(move |s| s.bg(palette.bg_hover).text_color(palette.text_1))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(label)
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        }),
                );

            if selected {
                row = row.child(icon(ICON_CHECK, 13., palette.accent));
            }

            let opt_value = value.clone();
            row = row
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.state.open_dropdown.is_some()
                        && this.state.dropdown_active[kind.index()] != ix
                    {
                        this.state.dropdown_active[kind.index()] = ix;
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.select_dropdown_value(kind, opt_value.clone(), window, cx);
                    }),
                );
            list = list.child(row);
        }

        let panel = div()
            .id(("dropdown-panel", kind.index()))
            .occlude()
            .absolute()
            .top(px(top))
            .left(px(final_left))
            .min_w(px(trigger_w))
            .max_h(px(280.))
            .p(px(4.))
            .rounded(radius_sm())
            .border_1()
            .border_color(palette.border_strong)
            .bg(palette.bg_panel)
            .shadow(palette.shadow_lg())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(list);

        Some(panel.into_any_element())
    }
}
