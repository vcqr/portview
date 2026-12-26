//! Right-side non-modal ProcessDrawer and LineageChain, faithful to
//! `ProcessDrawer.vue` and `LineageChain.vue`.

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};
use rust_i18n::t;

use crate::app::PortViewApp;
use crate::backend::{LineageNode, ProcessDetails};
use crate::format::{format_cpu_usage, format_date, format_memory_usage};
use crate::icon::render_process_icon;
use crate::state::{LineageSectionKind, is_lineage_root_dot, is_lineage_root_tag};
use crate::theme::{Palette, radius_md, radius_sm};
use crate::ui_common::{
    ICON_ALERT_TRIANGLE, ICON_ARROW_LEFT, ICON_CHECK, ICON_CHEVRON_DOWN, ICON_CLOCK, ICON_COPY,
    ICON_CPU, ICON_FOLDER_OPEN, ICON_GIT_BRANCH, ICON_GIT_FORK, ICON_MEMORY_STICK, ICON_REFRESH_CW,
    ICON_X, ghost_icon_button, icon, icon_rotated, icon_spinning, mini_button, text_tooltip,
    two_line_tooltip,
};

impl PortViewApp {
    pub(crate) fn render_drawer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.state.show_process_details {
            return None;
        }
        let palette = Palette::new(self.state.is_dark_mode);
        let width = self.state.drawer_width as f32;

        // Left 6px resize handle straddling border (left: -3px).
        let handle = div()
            .id("drawer-resize-handle")
            .absolute()
            .left(px(-3.))
            .top_0()
            .bottom_0()
            .w(px(6.))
            .cursor_col_resize()
            .hover(move |s| s.bg(palette.accent_weak))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    this.drawer_resizing = true;
                    cx.stop_propagation();
                }),
            );

        let aside = div()
            .occlude()
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(px(width))
            .bg(palette.bg_panel)
            .border_l_1()
            .border_color(palette.border)
            .shadow(palette.shadow_lg())
            .text_color(palette.text_1)
            // This panel occludes (BlockMouse) the root container, which holds
            // the drag listeners: while shrinking (dragging right into the
            // panel) the root never receives mouse-move events. The original
            // listens on `document`, so register the same handlers here too —
            // the panel fires when the pointer is inside it, the root when
            // it is outside, and `end_root_drags` is idempotent.
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, window, cx| {
                this.handle_root_mouse_move(ev, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_root_drags(cx)),
            )
            .child(handle)
            .child(self.render_drawer_inner(window, cx));

        Some(aside.into_any_element())
    }

    fn render_drawer_inner(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = Palette::new(self.state.is_dark_mode);
        let details = self.state.process_details.clone();
        let mono = palette.mono_font().to_string();

        // ---------- Header ----------
        let icon_handle = self.state.target_icon();
        let name = details
            .as_ref()
            .map(|d| d.name.clone())
            .unwrap_or_else(|| t!("modal.processDetails").to_string());

        let mut header_info = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .w_full()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(palette.text_1)
                    .child(name),
            );

        if let Some(d) = &details {
            header_info = header_info.child(
                div().flex().child(
                    div()
                        .font_family(mono.clone())
                        .text_size(px(11.))
                        .text_color(palette.text_2)
                        .bg(palette.bg_subtle)
                        .border_1()
                        .border_color(palette.border)
                        .rounded_full()
                        .px(px(8.))
                        .py(px(1.))
                        .flex_shrink_0()
                        .child(format!("PID {}", d.pid)),
                ),
            );
        }

        let mut actions = div().flex().items_center().gap(px(4.)).flex_shrink_0();

        if self.state.can_go_back() {
            actions = actions.child(
                ghost_icon_button(
                    "drawer-back",
                    icon(ICON_ARROW_LEFT, 15., palette.text_3),
                    28.,
                    &palette,
                )
                .tooltip(text_tooltip(t!("lineage.back").to_string()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.go_back_in_drawer(window, cx)),
                ),
            );
        }

        let refresh_icon = if self.state.process_refreshing {
            icon_spinning(ICON_REFRESH_CW, 15., palette.accent, 800)
        } else {
            icon(ICON_REFRESH_CW, 15., palette.text_3)
        };
        actions = actions.child(
            ghost_icon_button("drawer-refresh", refresh_icon, 28., &palette)
                .tooltip(text_tooltip(t!("modal.refresh").to_string()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.refresh_process_details_manual(window, cx)
                    }),
                ),
        );
        actions = actions.child(
            ghost_icon_button(
                "drawer-close",
                icon(ICON_X, 16., palette.text_3),
                28.,
                &palette,
            )
            .tooltip(text_tooltip(t!("lineage.close").to_string()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_process_drawer(window, cx)),
            ),
        );

        let header = div()
            .w_full()
            .px(px(16.))
            .py(px(12.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_b_1()
            .border_color(palette.border)
            .flex_shrink_0()
            .child(render_process_icon(icon_handle.as_ref(), px(34.)))
            .child(header_info)
            .child(actions);

        let body: AnyElement = match &details {
            None => div()
                .flex_1()
                .min_h(px(0.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.5))
                .text_color(palette.text_3)
                .child(t!("lineage.loading").to_string())
                .into_any_element(),
            Some(d) => self.render_drawer_body(d, window, cx).into_any_element(),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_drawer_body(
        &mut self,
        details: &ProcessDetails,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let palette = Palette::new(self.state.is_dark_mode);
        let mono = palette.mono_font().to_string();

        let mut body = div().flex().flex_col();

        if self.state.process_gone {
            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .mb(px(14.))
                    .rounded(radius_sm())
                    .bg(palette.warning_weak)
                    .border_1()
                    .border_color(palette.warning)
                    .text_color(palette.warning)
                    .text_size(px(12.5))
                    .child(icon(ICON_ALERT_TRIANGLE, 14., palette.warning))
                    .child(t!("modal.processGone").to_string()),
            );
        }

        // 2x2 stats cards
        let card_mem = stat_card(
            ICON_MEMORY_STICK,
            t!("modal.memoryUsage").to_string(),
            format_memory_usage(details.memory_usage),
            &palette,
        );
        let card_cpu = stat_card(
            ICON_CPU,
            t!("modal.cpuUsage").to_string(),
            format_cpu_usage(details.cpu_usage),
            &palette,
        );
        let card_start = stat_card(
            ICON_CLOCK,
            t!("modal.startTime").to_string(),
            format_date(Some(details.start_time)),
            &palette,
        );
        let card_ppid = stat_card(
            ICON_GIT_FORK,
            t!("modal.parentPid").to_string(),
            details
                .parent_pid
                .map(|p| p.to_string())
                .unwrap_or_else(|| "-".to_string()),
            &palette,
        );

        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .mb(px(16.))
                .child(
                    div()
                        .flex()
                        .w_full()
                        .gap(px(10.))
                        .child(card_mem)
                        .child(card_cpu),
                )
                .child(
                    div()
                        .flex()
                        .w_full()
                        .gap(px(10.))
                        .child(card_start)
                        .child(card_ppid),
                ),
        );

        // Command line section
        let cmd = details.command_line.clone();
        let mut cmd_buttons = div().flex().gap(px(4.));
        if !cmd.is_empty() {
            let copied = self.state.copied_key == Some("cmd");
            let btn_icon = if copied {
                icon(ICON_CHECK, 13., palette.success)
            } else {
                icon(ICON_COPY, 13., palette.text_2)
            };
            cmd_buttons = cmd_buttons.child(
                mini_button("copy-cmd", btn_icon, copied, false, &palette)
                    .tooltip(text_tooltip(if copied {
                        t!("modal.copied").to_string()
                    } else {
                        t!("modal.copy").to_string()
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.copy_drawer_text(cmd.clone(), "cmd", cx);
                        }),
                    ),
            );
        }
        body = body.child(detail_section(
            section_header(
                div().child(t!("modal.commandLine").to_string()),
                cmd_buttons,
                &palette,
            ),
            code_block(
                "cmd-code",
                if details.command_line.is_empty() {
                    "-".to_string()
                } else {
                    details.command_line.clone()
                },
                &palette,
                &mono,
                &self.cmd_scroll,
            ),
            &palette,
        ));

        // Executable path section
        let path = details.executable_path.clone();
        let mut path_buttons = div().flex().gap(px(4.));
        if !path.is_empty() {
            let copied = self.state.copied_key == Some("path");
            let btn_icon = if copied {
                icon(ICON_CHECK, 13., palette.success)
            } else {
                icon(ICON_COPY, 13., palette.text_2)
            };
            path_buttons = path_buttons
                .child(
                    mini_button("copy-path", btn_icon, copied, false, &palette)
                        .tooltip(text_tooltip(if copied {
                            t!("modal.copied").to_string()
                        } else {
                            t!("modal.copy").to_string()
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.copy_drawer_text(path.clone(), "path", cx);
                            }),
                        ),
                )
                .child(
                    mini_button(
                        "open-path-folder",
                        icon(ICON_FOLDER_OPEN, 13., palette.text_2),
                        false,
                        false,
                        &palette,
                    )
                    .tooltip(text_tooltip(t!("modal.openFolder").to_string()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, _cx| {
                            this.open_drawer_executable_folder();
                        }),
                    ),
                );
        }
        body = body.child(detail_section(
            section_header(
                div().child(t!("modal.executablePath").to_string()),
                path_buttons,
                &palette,
            ),
            code_block(
                "path-code",
                if details.executable_path.is_empty() {
                    "-".to_string()
                } else {
                    details.executable_path.clone()
                },
                &palette,
                &mono,
                &self.path_scroll,
            ),
            &palette,
        ));

        // Lineage section
        let chain_text = self.state.chain_text();
        let mut chain_actions = div().flex().gap(px(4.));
        if !chain_text.is_empty() {
            let copied = self.state.copied_key == Some("chain");
            let btn_icon = if copied {
                icon(ICON_CHECK, 13., palette.success)
            } else {
                icon(ICON_COPY, 13., palette.text_2)
            };
            chain_actions = chain_actions.child(
                mini_button("copy-chain", btn_icon, copied, false, &palette)
                    .tooltip(text_tooltip(if copied {
                        t!("modal.copied").to_string()
                    } else {
                        t!("lineage.copyChain").to_string()
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.copy_drawer_text(chain_text.clone(), "chain", cx);
                        }),
                    ),
            );
        }
        let lineage_loading = self.state.lineage_loading;
        let retrace_icon = if lineage_loading {
            icon_spinning(ICON_REFRESH_CW, 12., palette.accent, 800)
        } else {
            icon(ICON_REFRESH_CW, 12., palette.text_2)
        };
        chain_actions = chain_actions.child(
            mini_button(
                "retrace-lineage",
                retrace_icon,
                false,
                lineage_loading,
                &palette,
            )
            .tooltip(text_tooltip(t!("lineage.refresh").to_string()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.retrace_process_lineage(cx)),
            ),
        );

        let lineage_label = div()
            .flex()
            .items_center()
            .gap(px(5.))
            .child(icon(ICON_GIT_BRANCH, 13., palette.text_3))
            .child(t!("lineage.title").to_string());

        let lineage_content: AnyElement = match self.state.lineage_section_kind() {
            LineageSectionKind::Chain => {
                let nodes = self
                    .state
                    .process_lineage
                    .as_ref()
                    .map(|l| l.nodes.clone())
                    .unwrap_or_default();
                let highlight_pid = self.state.lineage_highlight_pid;
                render_lineage_nodes(&nodes, highlight_pid, &palette, cx).into_any_element()
            }
            LineageSectionKind::Loading => {
                chain_placeholder(t!("lineage.loading").to_string(), &palette).into_any_element()
            }
            LineageSectionKind::Empty => {
                chain_placeholder(t!("lineage.empty").to_string(), &palette).into_any_element()
            }
        };

        body = body.child(detail_section(
            section_header(lineage_label, chain_actions, &palette),
            lineage_content,
            &palette,
        ));

        // Children section (only when children non-empty)
        let children = self
            .state
            .process_lineage
            .as_ref()
            .map(|l| l.children.clone())
            .unwrap_or_default();
        if !children.is_empty() {
            let show_children = self.state.show_children;
            let chevron = if show_children {
                icon(ICON_CHEVRON_DOWN, 14., palette.text_3)
            } else {
                icon_rotated(ICON_CHEVRON_DOWN, 14., palette.text_3, -90.0)
            };

            let header = div()
                .id("children-toggle")
                .flex()
                .items_center()
                .gap(px(5.))
                .mb(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text_3)
                .cursor_pointer()
                .hover(move |s| s.text_color(palette.text_1))
                .child(chevron)
                .child(format!("{} ({})", t!("lineage.children"), children.len()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.state.show_children = !this.state.show_children;
                        cx.notify();
                    }),
                );

            let mut section = div().w_full().mb(px(14.)).flex().flex_col().child(header);

            if show_children {
                let mut list = div().flex().flex_col().gap(px(4.));
                for (ix, child) in children.iter().enumerate() {
                    list = list.child(child_row(child, ix, &palette, &mono, cx));
                }
                section = section.child(list);
            }
            body = body.child(section);
        }

        div()
            .id("drawer-body-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&self.drawer_scroll)
            .px(px(16.))
            .pt(px(14.))
            .pb(px(16.))
            .child(body)
    }
}

fn stat_card(icon_name: &str, label: String, value: String, palette: &Palette) -> gpui::Div {
    div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(12.))
        .py(px(10.))
        .bg(palette.bg_subtle)
        .border_1()
        .border_color(palette.border)
        .rounded(radius_md())
        .child(
            div()
                .size(px(28.))
                .flex_shrink_0()
                .rounded(radius_sm())
                .bg(palette.accent_weak)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(icon_name, 15., palette.accent)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .w_full()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(11.))
                        .text_color(palette.text_3)
                        .child(label),
                )
                .child(
                    div()
                        .w_full()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.text_1)
                        .child(value),
                ),
        )
}

fn detail_section(header: gpui::Div, content: impl IntoElement, _palette: &Palette) -> gpui::Div {
    div()
        .w_full()
        .mb(px(14.))
        .flex()
        .flex_col()
        .child(header)
        .child(content.into_any_element())
}

fn section_header(label: gpui::Div, actions: gpui::Div, palette: &Palette) -> gpui::Div {
    div()
        .w_full()
        .mb(px(6.))
        .flex()
        .items_center()
        .justify_between()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette.text_3)
        .child(label)
        .child(actions)
}

fn code_block(
    id: &'static str,
    text: String,
    palette: &Palette,
    mono: &str,
    scroll: &gpui::ScrollHandle,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w_full()
        .bg(palette.bg_inset)
        .border_1()
        .border_color(palette.border)
        .rounded(radius_sm())
        .px(px(10.))
        .py(px(8.))
        .font_family(mono.to_string())
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(palette.text_1)
        .max_h(px(96.))
        .overflow_y_scroll()
        .restrict_scroll_to_axis()
        .track_scroll(scroll)
        .child(div().w_full().whitespace_normal().child(text))
}

fn chain_placeholder(text: String, palette: &Palette) -> gpui::Div {
    div()
        .w_full()
        .px(px(10.))
        .py(px(12.))
        .border_1()
        .border_dashed()
        .border_color(palette.border)
        .rounded(radius_md())
        .text_color(palette.text_3)
        .text_size(px(12.))
        .text_align(gpui::TextAlign::Center)
        .child(text)
}

fn pid_chip_small(pid: u32, mono: &str, palette: &Palette) -> gpui::Div {
    div()
        .font_family(mono.to_string())
        .text_size(px(10.5))
        .text_color(palette.text_2)
        .bg(palette.bg_inset)
        .border_1()
        .border_color(palette.border)
        .rounded_full()
        .px(px(7.))
        .py(px(0.))
        .flex_shrink_0()
        .whitespace_nowrap()
        .child(format!("PID {}", pid))
}

fn child_row(
    child: &LineageNode,
    ix: usize,
    palette: &Palette,
    mono: &str,
    cx: &mut Context<PortViewApp>,
) -> AnyElement {
    let child_pid = child.pid;
    let line1 = if child.command_line.is_empty() {
        child.name.clone()
    } else {
        child.command_line.clone()
    };
    let node_hint = t!("lineage.nodeHint").to_string();

    div()
        .id(("child-row", ix))
        .w_full()
        .min_w(px(0.))
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .py(px(4.))
        .border_1()
        .border_color(palette.border)
        .rounded(radius_md())
        .bg(palette.bg_subtle)
        .cursor_pointer()
        .hover(move |s| s.border_color(palette.accent).bg(palette.bg_hover))
        .tooltip(two_line_tooltip(line1, node_hint))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                if ev.click_count >= 2 {
                    this.inspect_process_from_drawer(child_pid, window, cx);
                } else {
                    this.highlight_pid_in_table(child_pid, window, cx);
                }
            }),
        )
        .child(render_process_icon(child.icon.as_ref(), px(16.)))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .text_size(px(12.))
                .text_color(palette.text_1)
                .child(child.name.clone()),
        )
        .child(pid_chip_small(child.pid, mono, palette))
        .into_any_element()
}

fn render_lineage_nodes(
    nodes: &[LineageNode],
    highlight_pid: Option<u32>,
    palette: &Palette,
    cx: &mut Context<PortViewApp>,
) -> gpui::Div {
    let mono = palette.mono_font();
    let mut list = div().flex().flex_col();

    for (index, node) in nodes.iter().enumerate() {
        let is_target = node.is_target;
        let is_located = highlight_pid == Some(node.pid);
        let show_link = index < nodes.len() - 1 || node.parent_exited;

        let dot = if is_target {
            div()
                .size(px(10.))
                .rounded_full()
                .bg(palette.accent)
                .border_2()
                .border_color(palette.accent)
                .shadow(Palette::spread_halo(palette.accent_weak, 3.0))
        } else if is_lineage_root_dot(node) {
            div()
                .size(px(10.))
                .rounded_full()
                .bg(palette.bg_subtle)
                .border_2()
                .border_color(palette.text_3)
        } else {
            div()
                .size(px(10.))
                .rounded_full()
                .bg(palette.bg_subtle)
                .border_2()
                .border_color(palette.accent)
        };

        let mut rail = div()
            .flex()
            .flex_col()
            .items_center()
            .w(px(16.))
            .flex_shrink_0()
            .pt(px(10.))
            .child(dot);

        if show_link {
            let link = if node.parent_exited {
                div()
                    .w(px(2.))
                    .mt(px(2.))
                    .flex_1()
                    .border_l_2()
                    .border_dashed()
                    .border_color(palette.warning)
            } else {
                div()
                    .w(px(2.))
                    .mt(px(2.))
                    .flex_1()
                    .bg(palette.border_strong)
            };
            rail = rail.child(link);
        }

        let line1 = if node.command_line.is_empty() {
            node.name.clone()
        } else {
            node.command_line.clone()
        };
        let node_hint = t!("lineage.nodeHint").to_string();
        let node_pid = node.pid;

        let mut card = div()
            .id(("lineage-node", index))
            .tab_index(0)
            .w_full()
            .min_w(px(0.))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(5.))
            .rounded(radius_md())
            .border_1()
            .bg(if is_target {
                palette.accent_weak
            } else {
                palette.bg_subtle
            })
            .border_color(if is_target {
                palette.accent
            } else {
                palette.border
            })
            .cursor_pointer()
            .hover(move |s| {
                if is_target {
                    s.border_color(palette.accent).bg(palette.accent_weak)
                } else {
                    s.border_color(palette.accent).bg(palette.bg_hover)
                }
            })
            .tooltip(two_line_tooltip(line1, node_hint))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                    if ev.click_count >= 2 {
                        this.inspect_process_from_drawer(node_pid, window, cx);
                    } else {
                        this.highlight_pid_in_table(node_pid, window, cx);
                    }
                }),
            )
            .key_context("PortViewLineageNode")
            .on_action(
                cx.listener(move |this, _: &crate::app::LineageActivate, window, cx| {
                    this.highlight_pid_in_table(node_pid, window, cx);
                    cx.stop_propagation();
                }),
            );

        if is_located {
            card = card.border_dashed().border_color(palette.accent);
        }

        card = card
            .child(render_process_icon(node.icon.as_ref(), px(18.)))
            .child(
                div()
                    .min_w(px(0.))
                    .flex_shrink(1.0)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(palette.text_1)
                    .child(node.name.clone()),
            )
            .child(pid_chip_small(node.pid, mono, palette));

        if let Some(user) = node.user.as_deref().filter(|u| !u.is_empty()) {
            card = card.child(
                div()
                    .min_w(px(0.))
                    .flex_shrink(1.0)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_size(px(11.))
                    .text_color(palette.text_3)
                    .child(user.to_string()),
            );
        }

        if is_lineage_root_tag(node, index) {
            card = card.child(
                div()
                    .text_size(px(10.))
                    .text_color(palette.text_3)
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.bg_inset)
                    .rounded(px(4.))
                    .px(px(6.))
                    .py(px(1.))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .child(t!("lineage.rootTag").to_string()),
            );
        }

        if is_located {
            card = card.child(
                div()
                    .text_size(px(10.))
                    .text_color(palette.accent)
                    .border_1()
                    .border_color(palette.accent)
                    .bg(palette.accent_weak)
                    .rounded(px(4.))
                    .px(px(6.))
                    .py(px(1.))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .child(t!("lineage.locatedTag").to_string()),
            );
        }

        let mut body = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .pb(px(4.))
            .child(card);

        if node.parent_exited {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .ml(px(8.))
                    .my(px(4.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(radius_sm())
                    .bg(palette.warning_weak)
                    .text_color(palette.warning)
                    .text_size(px(11.5))
                    .child(icon(ICON_ALERT_TRIANGLE, 12., palette.warning))
                    .child(t!("lineage.parentExited").to_string()),
            );
        }

        list = list.child(
            div()
                .flex()
                .items_stretch()
                .min_h(px(30.))
                .w_full()
                .child(rail)
                .child(body),
        );
    }

    list
}
