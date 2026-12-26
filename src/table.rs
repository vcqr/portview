//! Connections table faithful to `src/components/ConnectionsTable.vue`.
//!
//! Replaces `gpui-component` DataTable so row height (24px), 2px dashed lineage
//! outline, CSS state precedence, strikethrough-on-deleted, 3px inset left bar,
//! header/cell padding quirk and custom right-edge resize all match the original.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement as _, Styled, Window, div, point, px, uniform_list,
};
use rust_i18n::t;

use crate::app::PortViewApp;
use crate::icon::render_process_icon;
use crate::state::{
    RowConnection, SortColumn, SortDirection, cell_display_texts, is_kernel_process_name,
};
use crate::theme::Palette;
use crate::ui_common::{ICON_GLOBE, icon, text_tooltip};

/// Original `td { height: 24px; padding: 2px ... }` uses CSS content-box default,
/// so rendered row pitch is 24 + 2*2 + 1px border = 29px (measured in original app).
pub const ROW_HEIGHT: f32 = 29.0;
const SKELETON_WIDTHS: [f32; 12] = [92., 38., 52., 68., 30., 60., 42., 78., 34., 64., 46., 72.];

pub struct ColResizeDrag {
    pub col_ix: usize,
    pub start_x: f32,
    pub start_width: f32,
    pub moved: bool,
}

fn lerp_l(a: gpui::Hsla, b: gpui::Hsla, t: f32) -> gpui::Hsla {
    gpui::Hsla {
        h: a.h,
        s: a.s,
        l: a.l + (b.l - a.l) * t.clamp(0.0, 1.0),
        a: a.a,
    }
}

impl PortViewApp {
    pub(crate) fn render_table_area(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = Palette::new(self.state.is_dark_mode);
        let rows = self.state.displayed_connections();
        let is_loading = self.state.is_loading;

        let container = div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .flex()
            .flex_col()
            .bg(palette.bg_panel);

        if is_loading && rows.is_empty() {
            return container
                .child(self.render_skeleton(&palette))
                .into_any_element();
        }
        if rows.is_empty() {
            return container
                .child(self.render_empty_state(&palette))
                .into_any_element();
        }

        let row_count = rows.len();
        let mut widths = [0.0_f32; 9];
        let mut prefix_x = [0.0_f32; 9];
        let mut acc = 0.0;
        for i in 0..9 {
            widths[i] = self.state.column_width(i);
            prefix_x[i] = acc;
            acc += widths[i];
        }
        let fixed_sum = acc;
        let viewport_w: f32 = window.viewport_size().width.into();
        let content_w = fixed_sum.max(viewport_w).max(1.0);
        let x_scroll = self.table_x_scroll.clone();
        let x_offset: f32 = x_scroll.offset().x.into();
        let col_resize_ix = self.col_resize.as_ref().map(|d| d.col_ix);

        // ---------- Sticky header ----------
        let mut header_row = div()
            .flex()
            .items_center()
            .h_full()
            .w(px(content_w))
            .ml(px(x_offset))
            .bg(palette.bg_subtle)
            .text_color(palette.text_2)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(12.));

        for col_ix in 0..9 {
            let col = SortColumn::from_index(col_ix).unwrap();
            let w = widths[col_ix];
            let sorted = self.state.sort_column == Some(col);
            let ascending = self.state.sort_direction == SortDirection::Asc;
            let title = t!(col.label_key()).to_string();
            let is_dragging_col = col_resize_ix == Some(col_ix);

            let mut handle_strip = div()
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(-5.))
                .w(px(10.))
                .cursor_col_resize();
            if is_dragging_col {
                // 2px accent line centered on the column edge (hot zone stays
                // 10px wide for the cursor).
                handle_strip = handle_strip.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(4.))
                        .w(px(2.))
                        .bg(palette.accent)
                        .opacity(0.8),
                );
            }

            let mut th_inner = div()
                .relative()
                .pr(px(18.))
                .min_w(px(0.))
                .overflow_hidden()
                .whitespace_nowrap()
                .cursor_pointer()
                .child(title);

            if sorted {
                let arrow = if ascending { " ▲" } else { " ▼" };
                th_inner = th_inner.child(
                    div()
                        .absolute()
                        .right(px(4.))
                        .text_color(palette.accent)
                        .text_size(px(9.6))
                        .child(arrow),
                );
            }

            let th = div()
                .id(("pv-th", col_ix))
                .relative()
                .w(px(w))
                .min_w(px(w))
                .max_w(px(w))
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .pl(px(if col_ix == 0 { 14.0 } else { 3.0 }))
                .pr(px(3.))
                .py(px(2.))
                .border_r_1()
                .border_color(palette.border_strong)
                .cursor_default()
                .child(th_inner)
                .child(handle_strip)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, _window, cx| {
                        let mouse_x: f32 = ev.position.x.into();
                        let cell_right = x_offset + prefix_x[col_ix] + w;
                        let distance_from_right = cell_right - mouse_x;
                        if distance_from_right <= 10.0 {
                            this.col_resize = Some(ColResizeDrag {
                                col_ix,
                                start_x: mouse_x,
                                start_width: w,
                                moved: false,
                            });
                        } else {
                            this.state.toggle_sort(col);
                            cx.notify();
                        }
                        cx.stop_propagation();
                    }),
                );

            header_row = header_row.child(th);
        }

        // Filler header cell: flexible width, bottom border from header row.
        header_row = header_row.child(div().flex_1().h_full().min_w(px(1.0)));

        let header_viewport = div()
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex_shrink_0()
            .overflow_hidden()
            .bg(palette.bg_subtle)
            .border_b_1()
            .border_color(palette.border_strong)
            .child(header_row);

        // ---------- Virtualized body inside horizontal scroll container ----------
        let processor = cx.processor(
            |this, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>| {
                let rows = this.state.displayed_connections();
                let mut w = [0.0_f32; 9];
                for (i, slot) in w.iter_mut().enumerate() {
                    *slot = this.state.column_width(i);
                }
                let fixed: f32 = w.iter().sum();
                let vw: f32 = window.viewport_size().width.into();
                let total_w = fixed.max(vw).max(1.0);
                let pal = Palette::new(this.state.is_dark_mode);
                let clicked = this.state.clicked_connection_id.clone();
                let hl_pid = this.state.lineage_highlight_pid;

                range
                    .filter_map(|ix| rows.get(ix).cloned().map(|row| (ix, row)))
                    .map(|(ix, row)| {
                        build_row_element(ix, row, w, total_w, &pal, clicked.as_deref(), hl_pid, cx)
                    })
                    .collect()
            },
        );

        let list = uniform_list("pv-connections-list", row_count, processor)
            .track_scroll(&self.table_list_scroll)
            .w(px(content_w))
            .h_full();

        let body_scroller = div()
            .id("table-body-x-scroll")
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .overflow_x_scroll()
            // Match the browser: a horizontal-only scroller must ignore vertical
            // wheel deltas, otherwise the sticky header drifts on every scroll.
            .restrict_scroll_to_axis()
            .track_scroll(&x_scroll)
            .child(list);

        container
            .child(header_viewport)
            .child(body_scroller)
            .into_any_element()
    }

    fn render_skeleton(&self, palette: &Palette) -> Div {
        let phase = self.shimmer_phase;
        let mut wrap = div().flex().flex_col().py(px(6.)).w_full();
        for (i, width_pct) in SKELETON_WIDTHS.iter().enumerate() {
            let stagger = if i % 3 == 0 {
                0.4
            } else if i % 2 == 1 {
                0.2
            } else {
                0.0
            };
            let angle = ((phase + stagger) % 1.4 / 1.4) * std::f32::consts::TAU;
            let t = (angle.sin() + 1.0) * 0.5;
            let bar_color = lerp_l(palette.bg_subtle, palette.bg_hover, t * 0.9);
            wrap = wrap.child(
                div()
                    .h(px(ROW_HEIGHT))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .h(px(12.))
                            .w(gpui::relative(*width_pct / 100.0))
                            .max_w(px(1100.))
                            .rounded(px(6.))
                            .bg(bar_color),
                    ),
            );
        }
        wrap
    }

    fn render_empty_state(&self, palette: &Palette) -> Div {
        div()
            .flex_1()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .py(px(80.))
            .px(px(16.))
            .gap(px(6.))
            .text_align(gpui::TextAlign::Center)
            .child(
                div()
                    .mb(px(8.))
                    .opacity(0.55)
                    .child(icon(ICON_GLOBE, 40., palette.text_3)),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(palette.text_2)
                    .child(t!("table.emptyTitle").to_string()),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(palette.text_3)
                    .child(t!("table.emptyHint").to_string()),
            )
    }

    /// Scrolls the first currently visible row matching `pid` to viewport center
    /// with a short ease-out animation. Returns whether a row was found.
    pub(crate) fn scroll_table_to_pid(
        &mut self,
        pid: u32,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let displayed = self.state.displayed_connections();
        let Some(ix) = self.state.first_row_index_for_pid(&displayed, pid) else {
            return false;
        };

        let base = self.table_list_scroll.0.borrow().base_handle.clone();
        let bounds = base.bounds();
        let viewport_h: f32 = bounds.size.height.into();
        let item_top = ix as f32 * ROW_HEIGHT;
        let target_top = item_top + ROW_HEIGHT / 2.0 - viewport_h / 2.0;
        let max_y: f32 = base.max_offset().y.into();
        let max_scroll = max_y.max(0.0);
        let target_y = (-target_top).clamp(-max_scroll, 0.0);

        let x_off: f32 = self.table_x_scroll.offset().x.into();
        let cur_y: f32 = base.offset().y.into();
        self.scroll_anim_task = Some(cx.spawn(async move |this, cx| {
            const STEPS: u32 = 12;
            for step in 1..=STEPS {
                let t = step as f32 / STEPS as f32;
                let eased = 1.0 - (1.0 - t).powi(3);
                let y = cur_y + (target_y - cur_y) * eased;
                let ok = this
                    .update(cx, |this, cx| {
                        let h = this.table_list_scroll.0.borrow().base_handle.clone();
                        h.set_offset(point(px(x_off), px(y)));
                        cx.notify();
                    })
                    .is_ok();
                if !ok {
                    return;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(15))
                    .await;
            }
        }));
        true
    }
}

#[allow(clippy::too_many_arguments)]
fn build_row_element(
    row_ix: usize,
    row: RowConnection,
    widths: [f32; 9],
    content_w: f32,
    palette: &Palette,
    clicked_id: Option<&str>,
    highlight_pid: Option<u32>,
    cx: &mut Context<PortViewApp>,
) -> AnyElement {
    let selected = clicked_id == Some(row.id.as_str());
    let lineage_hl = match (highlight_pid, row.conn.pid) {
        (Some(hp), Some(cp)) => hp == cp,
        _ => false,
    };
    let deleted = row.is_deleted;
    let has_status_bg = row.is_new || row.has_changed || deleted || selected || lineage_hl;

    // Exact CSS cascade order from ConnectionsTable.vue lines 656-719.
    let even = row_ix % 2 == 1;
    let mut bg = if even {
        palette.bg_subtle
    } else {
        palette.bg_panel
    };
    let mut bar_color = None;
    if row.is_new {
        bg = palette.success_weak;
        bar_color = Some(palette.success);
    }
    if row.has_changed {
        bg = palette.warning_weak;
        bar_color = Some(palette.warning);
    }
    if deleted {
        bg = palette.danger_weak;
        bar_color = Some(palette.danger);
    }
    if selected {
        bg = palette.accent_weak;
        bar_color = Some(palette.accent);
    }
    if lineage_hl {
        bg = palette.accent_weak;
        bar_color = Some(palette.accent);
    }

    let row_fg = palette.text_1;
    let deleted_fg = if selected {
        palette.text_1
    } else {
        palette.text_2
    };
    let texts = cell_display_texts(&row.conn);
    let row_id_for_click = row.id.clone();
    let row_for_open = row.clone();
    let row_for_menu = row.clone();

    let mut tr = div()
        .id(("pv-row", row_ix))
        .relative()
        .w(px(content_w))
        .h(px(ROW_HEIGHT))
        .flex()
        .items_center()
        .bg(bg)
        .text_color(row_fg)
        .text_size(px(13.))
        .line_height(px(15.6))
        .border_b_1()
        .border_color(palette.border)
        .cursor_default()
        .hover(move |s| {
            if has_status_bg {
                s
            } else {
                s.bg(palette.bg_hover)
            }
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                this.state.hide_context_menu();
                if this.state.open_dropdown.is_some() {
                    this.state.close_dropdown();
                }
                this.state.clicked_connection_id = Some(row_id_for_click.clone());
                if ev.click_count >= 2 {
                    this.open_process_details_for_row(&row_for_open, window, cx);
                } else {
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                let vw: f32 = window.viewport_size().width.into();
                let vh: f32 = window.viewport_size().height.into();
                this.state.open_context_menu(
                    &row_for_menu,
                    ev.position.x.into(),
                    ev.position.y.into(),
                    vw,
                    vh,
                );
                cx.notify();
            }),
        );

    if let Some(bar) = bar_color {
        tr = tr.child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(px(3.))
                .bg(bar),
        );
    }
    if lineage_hl {
        tr = tr.child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .w_full()
                .h_full()
                .border_2()
                .border_dashed()
                .border_color(palette.accent),
        );
    }

    for col_ix in 0..9 {
        let w = widths[col_ix];
        let is_first = col_ix == 0;
        let mut td = div()
            .id(("pv-td", row_ix * 16 + col_ix))
            .w(px(w))
            .min_w(px(w))
            .max_w(px(w))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .overflow_hidden()
            .py(px(2.))
            .px(px(if is_first { 8.0 } else { 3.0 }))
            .border_r_1()
            .border_color(palette.border_strong)
            .text_color(if deleted { deleted_fg } else { row_fg })
            .tooltip(text_tooltip(texts[col_ix].clone()));

        if deleted {
            td = td.line_through();
        }

        if is_first {
            let name_text = texts[0].clone();
            let name_el = if is_kernel_process_name(row.conn.process_name.as_deref()) {
                div()
                    .px(px(8.))
                    .py(px(1.))
                    .rounded_full()
                    .bg(palette.danger_weak)
                    .text_color(palette.danger)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .min_w(px(0.))
                    .child(name_text)
                    .into_any_element()
            } else {
                div()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .min_w(px(0.))
                    .flex_1()
                    .child(name_text)
                    .into_any_element()
            };

            td = td.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .w_full()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .child(render_process_icon(row.icon.as_ref(), px(16.)))
                    .child(name_el),
            );
        } else {
            td = td.child(
                div()
                    .w_full()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(texts[col_ix].clone()),
            );
        }

        tr = tr.child(td);
    }

    tr.child(div().flex_1().h_full().min_w(px(1.0)))
        .into_any_element()
}
