//! 指标详情：右上核心区（标题 + 阈值签名面板 + 元信息条）与下方明细区
//! （考核方式 / 免考条件 / 引用来源）；省份地图卡片由 `province.rs` 提供在左上。
//!
//! 视觉约定（见 specs.md §9）：
//! - 全卡只有阈值面板一处强视觉；其余为克制的标签 + 正文。
//! - 阈值面板左侧 4px 靛蓝竖条 + 浅灰底，阈值本身用红色大号字（20px）。
//! - 类型尺度与 `layout.rs` 共用（未缩放基准，随设置字号按 `font_size / 16` 缩放）：
//!   标题 20 / 阈值 20 / 小标题 12 / 正文 14 / 注释 12。

use gpui_kit::component::{
    h_flex, link::Link, tag::Tag, theme::Theme, v_flex, Icon, IconName, Sizable as _,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    div, px, AnyElement, Font, FontWeight, Hsla, Pixels, SharedString, StyledText, TextRun,
};

use crate::html::{self, Line, MethodLine};
use crate::model::{Metric, Store};

const TITLE: f32 = crate::layout::TYPE_TITLE;
const THRESHOLD: f32 = crate::layout::TYPE_TITLE;
const BODY: f32 = crate::layout::TYPE_BODY;
const LABEL: f32 = crate::layout::TYPE_LABEL;
const NOTE: f32 = crate::layout::TYPE_CAPTION;

/// 显式文字尺寸：与 `layout.rs` 共用同一字号缩放因子（基准 16px）。
fn scale(theme: &Theme, base: f32) -> Pixels {
    px(base * crate::layout::scale_for_font_size(theme.font_size.as_f32()))
}

/// 考核值强调色：来自主题语义红 token（与原始 HTML 的 `#c52c32` 一致）。
fn threshold_color(theme: &Theme) -> Hsla {
    theme.red
}

/// 详情卡片表面：与 app.rs 卡片一致（圆角 + 细边框 + 轻阴影）。
fn card(theme: &Theme) -> gpui_kit::Div {
    div()
        .w_full()
        .min_w_0()
        .p(scale(theme, 16.))
        .rounded(scale(theme, crate::layout::RADIUS_LG))
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .shadow_md()
}

/// 指标核心区：标题行 + 阈值签名面板 + 三列元信息（右上栏）。
pub fn detail_core(
    metric: &Metric,
    region_name: &str,
    scene_label: &str,
    theme: &Theme,
) -> AnyElement {
    let mut card = v_flex().w_full().min_w_0().gap_4();

    // 1. 标题行
    card = card.child(
        h_flex()
            .items_center()
            .gap_3()
            .flex_wrap()
            .child(
                Tag::primary()
                    .text_size(scale(theme, NOTE))
                    .child(format!("指标 {}", metric.idx + 1)),
            )
            .child(
                div()
                    .text_size(scale(theme, TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(metric.title.clone()),
            )
            .child(
                div()
                    .text_size(scale(theme, LABEL))
                    .text_color(theme.muted_foreground)
                    .child(format!("{region_name} · {scene_label}")),
            ),
    );

    // 2. 阈值签名面板
    card = card.child(threshold_panel(metric.value_html.as_deref(), theme));

    // 3. 元信息条
    card = card.child(meta_strip(metric, theme));

    self::card(theme).child(card).into_any_element()
}

/// 指标明细区：考核方式 + 免考条件 + 引用来源（下方换行整行展示）。
pub fn detail_extras(
    metric: &Metric,
    region_id: &str,
    region_sort_order: i64,
    store: &Store,
    theme: &Theme,
) -> AnyElement {
    let mut card = v_flex().w_full().min_w_0().gap_4();

    // 4. 考核方式
    if let Some(html) = metric
        .method_html
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let lines = html::parse_method(html);
        if !lines.is_empty() {
            let mut block =
                v_flex()
                    .gap_2()
                    .child(icon_section_label(IconName::FileText, "考核方式", theme));
            for line in &lines {
                block = block.child(method_line(line, theme));
            }
            card = card.child(self::card(theme).child(block));
        }
    }

    // 5. 免考条件
    if let Some(html) = metric
        .exempt_html
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let lines = html::plain_lines(html);
        if !lines.is_empty() {
            let mut block =
                v_flex()
                    .gap_2()
                    .child(icon_section_label(IconName::Ban, "免考条件", theme));
            for line in &lines {
                block = block.child(
                    h_flex()
                        .items_start()
                        .gap_2()
                        .px(scale(theme, 10.))
                        .py(scale(theme, 8.))
                        .rounded(scale(theme, crate::layout::RADIUS))
                        .bg(theme.muted.opacity(0.7))
                        .child(
                            div()
                                .mt(scale(theme, 6.))
                                .size(scale(theme, 6.))
                                .rounded_full()
                                .bg(theme.primary.opacity(0.7))
                                .flex_none(),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(scale(theme, BODY))
                                .text_color(theme.foreground)
                                .child(line.clone()),
                        ),
                );
            }
            card = card.child(self::card(theme).child(block));
        }
    }

    // 6. 引用来源（文档名 + 页码 + 官方链接）
    card = card.child(self::card(theme).child(sources_block(
        metric,
        region_id,
        region_sort_order,
        store,
        theme,
    )));

    card.into_any_element()
}

fn section_label(text: &str, theme: &Theme) -> AnyElement {
    div()
        .text_size(scale(theme, LABEL))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.muted_foreground)
        .child(text.to_string())
        .into_any_element()
}

/// 带图标的小标题；`value_line` 的冒号子标题仍用无图标的 [`section_label`]。
fn icon_section_label(icon: IconName, text: &str, theme: &Theme) -> AnyElement {
    h_flex()
        .items_center()
        .gap_2()
        .child(
            h_flex()
                .size(scale(theme, 22.))
                .items_center()
                .justify_center()
                .rounded(scale(theme, 6.))
                .bg(theme.primary.opacity(0.12))
                .child(Icon::new(icon).small().text_color(theme.primary)),
        )
        .child(
            div()
                .text_size(scale(theme, BODY))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(text.to_string()),
        )
        .into_any_element()
}

/// 阈值面板：唯一强视觉区域。空行转为节间距。
fn threshold_panel(html: Option<&str>, theme: &Theme) -> AnyElement {
    let lines = html::parse_value(html.unwrap_or(""));
    let mut body = v_flex().gap_2().flex_1().min_w_0();
    let panel = h_flex()
        .items_stretch()
        .gap_3()
        .p(scale(theme, 16.))
        .rounded(scale(theme, crate::layout::RADIUS_LG))
        .bg(theme.primary.opacity(0.08))
        .border_1()
        .border_color(theme.primary.opacity(0.18))
        .child(
            div()
                .w(scale(theme, 4.))
                .rounded_full()
                .bg(theme.primary)
                .flex_none(),
        );

    if lines.is_empty() {
        body = body.child(
            div()
                .text_size(scale(theme, BODY))
                .text_color(theme.muted_foreground)
                .child("未明确"),
        );
        return panel.child(body).into_any_element();
    }

    for line in &lines {
        if line.is_empty() {
            body = body.child(div().h(scale(theme, 6.)));
            continue;
        }
        body = body.child(value_line(line, theme));
    }

    panel.child(body).into_any_element()
}

fn ends_with_colon(text: &str) -> bool {
    text.trim_end().ends_with(['：', ':'])
}

fn value_line(line: &Line, theme: &Theme) -> AnyElement {
    let has_hot = line.iter().any(|r| r.hot);
    if !has_hot {
        // 单段纯文本行：小标题 / 加粗提示 / 普通说明。
        if line.len() == 1 {
            let run = &line[0];
            let text = run.text.trim();
            if ends_with_colon(text) {
                return section_label(text, theme).into_any_element();
            }
            return if run.bold {
                div()
                    .text_size(scale(theme, BODY))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(text.to_string())
                    .into_any_element()
            } else {
                div()
                    .text_size(scale(theme, BODY))
                    .text_color(theme.muted_foreground)
                    .child(text.to_string())
                    .into_any_element()
            };
        }
        // 多段但无阈值：统一按正文拼装（保留加粗）。
        return plain_runs_line(line, theme).into_any_element();
    }

    let mut row = h_flex().items_baseline().flex_wrap().gap_1p5();
    for run in line {
        let text = run.text.trim();
        if text.is_empty() {
            continue;
        }
        if run.hot {
            row = row.child(threshold_text(text, theme));
        } else if run.bold && !run.label {
            // 非阈值但加粗（如指标 38 的 ±20%）：保留强调，但明显弱于红色阈值。
            row = row.child(
                div()
                    .text_size(scale(theme, 16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(text.to_string()),
            );
        } else {
            row = row.child(
                div()
                    .text_size(scale(theme, BODY))
                    .text_color(theme.muted_foreground)
                    .child(text.to_string()),
            );
        }
    }
    row.into_any_element()
}

fn threshold_text(text: &str, theme: &Theme) -> AnyElement {
    div()
        .text_size(scale(theme, THRESHOLD))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(threshold_color(theme))
        .child(text.to_string())
        .into_any_element()
}

/// 同一字号下混合粗细/颜色（无阈值行）。
fn plain_runs_line(line: &Line, theme: &Theme) -> AnyElement {
    let mut text = String::new();
    let mut runs = Vec::new();
    for run in line {
        text.push_str(&run.text);
        runs.push(TextRun {
            len: run.text.len(),
            font: Font {
                family: theme.font_family.clone(),
                weight: if run.bold {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                },
                ..Default::default()
            },
            color: if run.bold {
                theme.foreground
            } else {
                theme.muted_foreground
            },
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    div()
        .text_size(scale(theme, BODY))
        .child(StyledText::new(SharedString::from(text)).with_runs(runs))
        .into_any_element()
}

/// 三列元信息：考核范围 / 采集分辨率 / 上报要求。
fn meta_strip(metric: &Metric, theme: &Theme) -> AnyElement {
    let range = plain_block(metric.range_html.as_deref(), theme);
    let resolution = resolution_block(metric.resolution.as_deref(), theme);
    let report = plain_block(metric.report.as_deref(), theme);

    let column = |label: &str, value: AnyElement, theme: &Theme| {
        v_flex()
            .flex_1()
            .min_w(scale(theme, 160.))
            .gap_1()
            .p(scale(theme, 12.))
            .rounded(scale(theme, crate::layout::RADIUS))
            .bg(theme.muted)
            .child(
                div()
                    .text_size(scale(theme, LABEL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    .child(label.to_string()),
            )
            .child(value)
    };

    div()
        .child(
            h_flex()
                .items_start()
                .flex_wrap()
                .gap_3()
                .child(column("考核范围", range, theme))
                .child(column("采集分辨率", resolution, theme))
                .child(column("上报要求", report, theme)),
        )
        .into_any_element()
}

fn plain_block(html: Option<&str>, theme: &Theme) -> AnyElement {
    let lines = html::plain_lines(html.unwrap_or(""));
    if lines.is_empty() {
        return muted_value("—", theme);
    }
    let mut col = v_flex().gap_1();
    for line in lines {
        col = col.child(
            div()
                .text_size(scale(theme, BODY))
                .text_color(theme.foreground)
                .child(line),
        );
    }
    col.into_any_element()
}

fn resolution_block(value: Option<&str>, theme: &Theme) -> AnyElement {
    let text = value.map(str::trim).unwrap_or("");
    if text.is_empty() {
        return muted_value("—", theme);
    }
    if text.contains("未明确") {
        return muted_value(text, theme);
    }
    div()
        .text_size(scale(theme, BODY))
        .text_color(theme.foreground)
        .child(text.to_string())
        .into_any_element()
}

fn muted_value(text: &str, theme: &Theme) -> AnyElement {
    div()
        .text_size(scale(theme, BODY))
        .text_color(theme.muted_foreground)
        .child(text.to_string())
        .into_any_element()
}

fn method_plain(line: &MethodLine) -> String {
    line.iter().map(|run| run.text.as_str()).collect()
}

fn method_step_number(line: &MethodLine) -> Option<String> {
    let first = line.first()?;
    if first.number {
        let digits: String = first
            .text
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !digits.is_empty() {
            return Some(digits);
        }
    }
    let text = method_plain(line);
    let digits: String = text.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let rest = text[digits.len()..].trim_start();
    if rest.starts_with(['.', '、', '．']) {
        Some(digits)
    } else {
        None
    }
}

fn method_step_body(line: &MethodLine) -> String {
    let text = method_plain(line);
    if let Some(number) = method_step_number(line) {
        let rest = text
            .strip_prefix(&number)
            .unwrap_or(&text)
            .trim_start_matches(['.', '、', '．', ' ']);
        rest.to_string()
    } else {
        text
    }
}

/// 考核方式一行：冒号引导行作小节标题，序号行用圆形序号徽章。
fn method_line(line: &MethodLine, theme: &Theme) -> AnyElement {
    let text = method_plain(line);
    if text.ends_with(['：', ':']) {
        return div()
            .pt(scale(theme, 2.))
            .text_size(scale(theme, BODY))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.foreground)
            .child(text)
            .into_any_element();
    }

    if let Some(number) = method_step_number(line) {
        return h_flex()
            .items_start()
            .gap_2()
            .px(scale(theme, 10.))
            .py(scale(theme, 8.))
            .rounded(scale(theme, crate::layout::RADIUS))
            .bg(theme.muted.opacity(0.55))
            .child(
                h_flex()
                    .size(scale(theme, 22.))
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(theme.primary.opacity(0.16))
                    .text_size(scale(theme, LABEL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.primary)
                    .child(number),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pt(scale(theme, 1.))
                    .text_size(scale(theme, BODY))
                    .text_color(theme.foreground)
                    .child(method_step_body(line)),
            )
            .into_any_element();
    }

    let mut styled = String::new();
    let mut runs = Vec::new();
    for run in line {
        styled.push_str(&run.text);
        runs.push(TextRun {
            len: run.text.len(),
            font: Font {
                family: theme.font_family.clone(),
                weight: if run.bold {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                },
                ..Default::default()
            },
            color: theme.foreground,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    div()
        .text_size(scale(theme, BODY))
        .child(StyledText::new(SharedString::from(styled)).with_runs(runs))
        .into_any_element()
}

/// 引用来源：每页一条（文档名 + 页码），其下是该区域的官方文件链接。
fn sources_block(
    metric: &Metric,
    region_id: &str,
    region_sort_order: i64,
    store: &Store,
    theme: &Theme,
) -> AnyElement {
    let sources = store.metric_sources(metric.id).unwrap_or_default();
    let links = store.source_links(region_sort_order).unwrap_or_default();

    let mut block =
        v_flex()
            .gap_2()
            .child(icon_section_label(IconName::BookOpen, "引用来源", theme));

    if sources.is_empty() {
        block = block.child(muted_value("无关联原文页", theme));
    } else {
        for (i, src) in sources.iter().enumerate() {
            let name = if src.doc_name.trim().is_empty() {
                src.doc_id.clone()
            } else {
                src.doc_name.clone()
            };
            block = block.child(
                h_flex()
                    .id(SharedString::from(format!(
                        "src-{region_id}-{}-{i}",
                        metric.id
                    )))
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px(scale(theme, 10.))
                    .py(scale(theme, 8.))
                    .rounded(scale(theme, crate::layout::RADIUS))
                    .bg(theme.muted.opacity(0.7))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(scale(theme, BODY))
                            .text_color(theme.foreground)
                            .child(name),
                    )
                    .child(
                        Tag::secondary()
                            .text_size(scale(theme, NOTE))
                            .child(format!("第 {} 页", src.page + 1)),
                    ),
            );
        }
    }

    if !links.is_empty() {
        block = block.child(
            h_flex()
                .items_center()
                .gap_1p5()
                .pt_1()
                .child(
                    Icon::new(IconName::ExternalLink)
                        .small()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .text_size(scale(theme, LABEL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child("官方文件"),
                ),
        );
        for (i, link) in links.iter().enumerate() {
            let label = if link.label.trim().is_empty() {
                link.url.clone()
            } else {
                link.label.clone()
            };
            block = block.child(
                div()
                    .px(scale(theme, 10.))
                    .py(scale(theme, 8.))
                    .rounded(scale(theme, crate::layout::RADIUS))
                    .bg(theme.muted.opacity(0.7))
                    .child(
                        Link::new(SharedString::from(format!("src-link-{region_id}-{i}")))
                            .href(SharedString::from(link.url.clone()))
                            .text_size(scale(theme, BODY))
                            .child(label),
                    ),
            );
        }
    }

    block.into_any_element()
}
