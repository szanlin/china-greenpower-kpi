//! 轻量 HTML 解析：保留考核值中的阈值/标签语义。
//!
//! 数据库里的 `*_html` 字段只用到一小撮标签（`br`/`b`/`strong`/`font`/`span`），
//! 但 `<font color="#c52c32">`、`span.final-threshold` 以及嵌套的
//! `font-weight: normal` 决定了“哪些片段是最终阈值、哪些是前缀标签”。
//! gpui 自带的富文本会丢掉这些差异，所以这里做最小化的标签栈解析。

/// 一行内的一段文本及其语义标记。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    /// 最终阈值（`strong.final-threshold`、红色 `<font>` 等）。
    pub hot: bool,
    /// 标签性前缀（`#24374a` 或 `font-weight: normal` 的片段）。
    pub label: bool,
}

pub type Line = Vec<Run>;

/// 考核方式的一行片段；`number` 标记 `.method-number`（序号/数字）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodRun {
    pub text: String,
    pub number: bool,
    pub bold: bool,
}

pub type MethodLine = Vec<MethodRun>;

#[derive(Debug, Clone, Copy, Default)]
struct Flags {
    bold: bool,
    hot: bool,
    label: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct Patch {
    bold: Option<bool>,
    hot: Option<bool>,
    label: Option<bool>,
}

impl Patch {
    fn apply(&self, flags: &mut Flags) {
        if let Some(v) = self.bold {
            flags.bold = v;
        }
        if let Some(v) = self.hot {
            flags.hot = v;
        }
        if let Some(v) = self.label {
            flags.label = v;
        }
    }
}

/// 解析考核值 HTML，返回按 `<br>` 切分的行；空行保留为节分隔。
pub fn parse_value(html: &str) -> Vec<Line> {
    let mut p = ValueParser {
        flags: Flags::default(),
        stack: Vec::new(),
        current: Vec::new(),
        lines: Vec::new(),
    };
    p.scan(html);
    p.finish()
}

struct ValueParser {
    flags: Flags,
    stack: Vec<(&'static str, Flags)>,
    current: Line,
    lines: Vec<Line>,
}

impl ValueParser {
    fn scan(&mut self, html: &str) {
        let mut i = 0;
        while i < html.len() {
            let rest = &html[i..];
            if let Some(stripped) = rest.strip_prefix('<') {
                if let Some(end) = stripped.find('>') {
                    self.handle_tag(&stripped[..end]);
                    i += end + 2;
                } else {
                    self.text(stripped);
                    break;
                }
            } else if let Some(lt) = rest.find('<') {
                self.text(&rest[..lt]);
                i += lt;
            } else {
                self.text(rest);
                break;
            }
        }
    }

    fn text(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        if let Some(last) = self.current.last_mut() {
            if last.bold == self.flags.bold
                && last.hot == self.flags.hot
                && last.label == self.flags.label
            {
                last.text.push_str(text);
                return;
            }
        }
        self.current.push(Run {
            text: text.to_string(),
            bold: self.flags.bold,
            hot: self.flags.hot,
            label: self.flags.label,
        });
    }

    fn handle_tag(&mut self, raw: &str) {
        let raw = raw.trim();
        if raw.is_empty() {
            return;
        }
        if let Some(close) = raw.strip_prefix('/') {
            let name = close.trim().to_ascii_lowercase();
            self.close(&name);
            return;
        }
        let mut parts = raw.splitn(2, char::is_whitespace);
        let name = parts.next().unwrap_or("").to_ascii_lowercase();
        let attrs = parts.next().unwrap_or("").to_ascii_lowercase();
        if name == "br" {
            self.flush_line();
            return;
        }
        let (tag, patch) = match name.as_str() {
            "b" => (
                "b",
                Patch {
                    bold: Some(true),
                    ..Default::default()
                },
            ),
            "strong" => (
                "strong",
                Patch {
                    bold: Some(true),
                    hot: attrs.contains("final-threshold").then_some(true),
                    ..Default::default()
                },
            ),
            "span" => {
                let mut patch = Patch::default();
                if attrs.contains("final-threshold") {
                    patch.hot = Some(true);
                }
                if style_weight(&attrs, "normal") {
                    patch.bold = Some(false);
                    patch.hot = Some(false);
                    patch.label = Some(true);
                }
                ("span", patch)
            }
            "font" => {
                let mut patch = Patch::default();
                if attrs.contains("#c52c32") {
                    patch.hot = Some(true);
                }
                if attrs.contains("#24374a") {
                    patch.hot = Some(false);
                    patch.label = Some(true);
                }
                if style_weight(&attrs, "bold") {
                    patch.bold = Some(true);
                }
                if style_weight(&attrs, "normal") {
                    patch.bold = Some(false);
                }
                ("font", patch)
            }
            _ => return,
        };
        if patch.bold.is_none() && patch.hot.is_none() && patch.label.is_none() {
            return;
        }
        self.stack.push((tag, self.flags));
        patch.apply(&mut self.flags);
    }

    fn close(&mut self, name: &str) {
        let Some(pos) = self.stack.iter().rposition(|(tag, _)| *tag == name) else {
            return;
        };
        let (_, saved) = self.stack.remove(pos);
        // 正常嵌套时 pos 是栈顶；容错处理未闭合的内层标签。
        self.stack.truncate(pos);
        self.flags = saved;
    }

    fn flush_line(&mut self) {
        let line = normalize_runs(std::mem::take(&mut self.current));
        self.lines.push(line);
    }

    fn finish(mut self) -> Vec<Line> {
        self.flush_line();
        while self.lines.first().is_some_and(|l| l.is_empty()) {
            self.lines.remove(0);
        }
        while self.lines.last().is_some_and(|l| l.is_empty()) {
            self.lines.pop();
        }
        // 连续空行收敛成一行（作为节分隔）。
        let mut out: Vec<Line> = Vec::with_capacity(self.lines.len());
        for line in self.lines {
            if line.is_empty() && out.last().is_some_and(|l| l.is_empty()) {
                continue;
            }
            out.push(line);
        }
        out
    }
}

fn normalize_runs(mut runs: Line) -> Line {
    let mut out: Line = Vec::with_capacity(runs.len());
    for mut run in runs.drain(..) {
        let trimmed = run.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        run.text = trimmed.to_string();
        if let Some(last) = out.last_mut() {
            if last.bold == run.bold && last.hot == run.hot && last.label == run.label {
                last.text.push_str(&run.text);
                continue;
            }
        }
        out.push(run);
    }
    out
}

/// 检查属性里的 `font-weight` 是否为指定值（bold / normal）。
fn style_weight(attrs: &str, weight: &str) -> bool {
    let Some(pos) = attrs.find("font-weight") else {
        return false;
    };
    let tail: String = attrs[pos..].chars().take(48).collect();
    tail.contains(weight)
}

/// 解析考核方式 HTML：保留 `.method-number` 序号片段。
pub fn parse_method(html: &str) -> Vec<MethodLine> {
    let mut p = MethodParser {
        stack: Vec::new(),
        flags: (false, false),
        current: Vec::new(),
        lines: Vec::new(),
    };
    p.scan(html);
    p.finish()
}

struct MethodParser {
    stack: Vec<(String, (bool, bool))>,
    flags: (bool, bool),
    current: MethodLine,
    lines: Vec<MethodLine>,
}

impl MethodParser {
    fn scan(&mut self, html: &str) {
        let mut i = 0;
        while i < html.len() {
            let rest = &html[i..];
            if let Some(stripped) = rest.strip_prefix('<') {
                if let Some(end) = stripped.find('>') {
                    self.handle_tag(&stripped[..end]);
                    i += end + 2;
                } else {
                    self.text(stripped);
                    break;
                }
            } else if let Some(lt) = rest.find('<') {
                self.text(&rest[..lt]);
                i += lt;
            } else {
                self.text(rest);
                break;
            }
        }
    }

    fn text(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        let (number, bold) = self.flags;
        if let Some(last) = self.current.last_mut() {
            if last.number == number && last.bold == bold {
                last.text.push_str(text);
                return;
            }
        }
        self.current.push(MethodRun {
            text: text.to_string(),
            number,
            bold,
        });
    }

    fn handle_tag(&mut self, raw: &str) {
        let raw = raw.trim();
        if raw.is_empty() {
            return;
        }
        if let Some(close) = raw.strip_prefix('/') {
            let name = close.trim().to_ascii_lowercase();
            if let Some(pos) = self.stack.iter().rposition(|(tag, _)| *tag == name) {
                let (_, saved) = self.stack.remove(pos);
                self.stack.truncate(pos);
                self.flags = saved;
            }
            return;
        }
        let mut parts = raw.splitn(2, char::is_whitespace);
        let name = parts.next().unwrap_or("").to_ascii_lowercase();
        let attrs = parts.next().unwrap_or("").to_ascii_lowercase();
        if name == "br" {
            self.flush_line();
            return;
        }
        let mut flags = self.flags;
        match name.as_str() {
            "b" | "strong" => flags.1 = true,
            "span" if attrs.contains("method-number") => flags.0 = true,
            _ => return,
        }
        self.stack.push((name, self.flags));
        self.flags = flags;
    }

    fn flush_line(&mut self) {
        let mut out: MethodLine = Vec::new();
        for mut run in std::mem::take(&mut self.current) {
            let trimmed = run.text.trim();
            if trimmed.is_empty() {
                continue;
            }
            run.text = trimmed.to_string();
            if let Some(last) = out.last_mut() {
                if last.number == run.number && last.bold == run.bold {
                    last.text.push_str(&run.text);
                    continue;
                }
            }
            out.push(run);
        }
        if !out.is_empty() {
            self.lines.push(out);
        }
    }

    fn finish(mut self) -> Vec<MethodLine> {
        self.flush_line();
        self.lines
    }
}

/// 指标卡摘要：跳过“对某一目标日：”这类冒号引导行，取第一条实质考核步骤。
pub fn method_summary(html: &str) -> String {
    for line in parse_method(html) {
        let text: String = line.iter().map(|run| run.text.as_str()).collect();
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        if text.ends_with(['：', ':']) {
            continue;
        }
        let stripped = text
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start_matches(['.', '、', '．'])
            .trim();
        return if stripped.is_empty() {
            text.to_string()
        } else {
            stripped.to_string()
        };
    }
    String::new()
}

/// 纯文本字段（考核范围/上报要求/免考条件等）：按 `<br>` 分行、去标签、
/// 去尾部分号、丢空行。
pub fn plain_lines(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    for seg in split_br(html) {
        let text = strip_tags(&seg);
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let text = text.trim_end_matches(['；', ';']).trim_end();
        if !text.is_empty() {
            out.push(text.to_string());
        }
    }
    out
}

fn split_br(html: &str) -> Vec<String> {
    let mut segs = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while let Some(rel) = html[i..].find('<') {
        let at = i + rel;
        let rest = &html[at..];
        let Some(end) = rest.find('>') else {
            break;
        };
        let tag = rest[1..end].trim();
        let name = tag
            .trim_start_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if name == "br" {
            segs.push(html[start..at].to_string());
            start = at + end + 1;
        }
        i = at + end + 1;
    }
    segs.push(html[start..].to_string());
    segs
}

fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        if in_tag {
            if ch == '>' {
                in_tag = false;
            }
        } else if ch == '<' {
            in_tag = true;
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_text(line: &Line) -> String {
        line.iter().map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn metric_1_bold_label_plus_hot_threshold() {
        let lines =
            parse_value(r##"<b>日准确率</b><strong class="final-threshold">≥90%</strong>"##);
        assert_eq!(lines.len(), 1);
        assert_eq!(plain_text(&lines[0]), "日准确率≥90%");
        assert_eq!(lines[0].len(), 2);
        assert!(lines[0][0].bold && !lines[0][0].hot);
        assert_eq!(lines[0][1].text, "≥90%");
        assert!(lines[0][1].bold && lines[0][1].hot);
    }

    #[test]
    fn metric_4_blank_line_separates_sections() {
        let lines = parse_value(
            r##"<b>合格判定：</b><br>提前15min <strong class="final-threshold">≥97%</strong><br>提前45min <strong class="final-threshold">≥95%</strong><br>提前4h <strong class="final-threshold">≥87%</strong><br><br><b>月合格率</b><strong class="final-threshold">≥100%</strong>"##,
        );
        assert_eq!(lines.len(), 6);
        assert!(lines[4].is_empty());
        assert_eq!(lines[0][0].text, "合格判定：");
        let row = &lines[1];
        assert_eq!(row.len(), 2);
        assert_eq!(row[0].text, "提前15min");
        assert!(!row[0].hot);
        assert_eq!(row[1].text, "≥97%");
        assert!(row[1].hot);
        assert_eq!(plain_text(&lines[5]), "月合格率≥100%");
        assert!(lines[5][0].bold && lines[5][1].hot);
    }

    #[test]
    fn metric_29_semicolon_suffix_kept() {
        let lines = parse_value(
            r##"<b>允许误差带：</b><br>非受限时段<font color="#c52c32"><b>±20%</b></font>；<br>受限时段<font color="#c52c32"><b>±23%</b></font>；<br>最小<font color="#c52c32"><b>±1MW</b></font><br><br><b>偏差积分越小越好</b>"##,
        );
        assert_eq!(lines.len(), 6);
        let row = &lines[1];
        assert_eq!(row.len(), 3);
        assert_eq!(row[0].text, "非受限时段");
        assert!(!row[0].bold && !row[0].hot);
        assert_eq!(row[1].text, "±20%");
        assert!(row[1].bold && row[1].hot);
        assert_eq!(row[2].text, "；");
        assert!(lines[5][0].bold && !lines[5][0].hot);
    }

    #[test]
    fn metric_34_br_inside_b_still_splits() {
        let lines = parse_value(
            r##"<b>允许误差带：</b><br>提前1d<font color="#c52c32" style="font-weight: bold;">±20%</font><br>提前2d<b><font color="#c52c32">±22%</font></b><br>提前3d<font color="#c52c32" style=""><b>±25%</b></font><br><b><br>偏差积分越小越好</b><br>"##,
        );
        assert_eq!(lines.len(), 6);
        assert!(lines[4].is_empty());
        let tail = &lines[5];
        assert_eq!(tail.len(), 1);
        assert_eq!(tail[0].text, "偏差积分越小越好");
        assert!(tail[0].bold && !tail[0].hot);
        for (i, expected) in ["±20%", "±22%", "±25%"].iter().enumerate() {
            let row = &lines[1 + i];
            assert_eq!(row.len(), 2);
            assert_eq!(row[1].text, *expected);
            assert!(row[1].bold && row[1].hot, "row {i}");
        }
    }

    #[test]
    fn metric_36_red_font_without_style() {
        let lines = parse_value(
            r##"<b>合格判定：</b><br>提前10d <font color="#c52c32" style=""><b>＞75%</b></font><br><br><b>月平均合格率</b><strong class="final-threshold">≥70%</strong>"##,
        );
        assert_eq!(lines.len(), 4);
        assert!(lines[2].is_empty());
        let row = &lines[1];
        assert_eq!(row[0].text, "提前10d");
        assert_eq!(row[1].text, "＞75%");
        assert!(row[1].hot && row[1].bold);
    }

    #[test]
    fn metric_38_bold_without_threshold_is_not_hot() {
        let lines = parse_value(
            r##"<b>允许误差带：</b><br>提前1d<b>±20%</b><br>提前2d<b>±22%</b><br>提前3d<b>±25%<br><br>偏差积分越小越好</b>"##,
        );
        assert_eq!(lines.len(), 6);
        let row = &lines[1];
        assert_eq!(row.len(), 2);
        assert_eq!(row[0].text, "提前1d");
        assert!(!row[0].bold);
        assert_eq!(row[1].text, "±20%");
        assert!(row[1].bold && !row[1].hot);
        assert!(lines[4].is_empty());
        assert!(lines[5][0].bold && !lines[5][0].hot);
        assert_eq!(lines[5][0].text, "偏差积分越小越好");
    }

    #[test]
    fn metric_39_inner_normal_span_is_label_outer_is_hot() {
        let lines = parse_value(
            r##"<b>日准确率：<br></b><span class="final-threshold"><span style="font-weight: normal;"><font color="#24374a">提前4h</font></span>≥70%</span>"##,
        );
        assert_eq!(lines.len(), 2);
        let row = &lines[1];
        assert_eq!(row.len(), 2);
        assert_eq!(row[0].text, "提前4h");
        assert!(row[0].label && !row[0].hot && !row[0].bold);
        assert_eq!(row[1].text, "≥70%");
        assert!(row[1].hot);
    }

    #[test]
    fn metric_40_41_font_label_inside_threshold_span() {
        for (src, label, value) in [
            (
                r##"<b>日准确率：<br></b><span class="final-threshold"><font color="#24374a" style="font-weight: normal;">提前1d</font>≥65%</span>"##,
                "提前1d",
                "≥65%",
            ),
            (
                r##"<b>日准确率：<br></b><span class="final-threshold"><font color="#24374a" style="font-weight: normal;">提前4d</font>≥45%</span>"##,
                "提前4d",
                "≥45%",
            ),
        ] {
            let lines = parse_value(src);
            let row = &lines[1];
            assert_eq!(row[0].text, label);
            assert!(!row[0].hot && row[0].label);
            assert_eq!(row[1].text, value);
            assert!(row[1].hot);
        }
    }

    #[test]
    fn metric_42_normal_span_clears_hot_for_prefix() {
        let lines = parse_value(
            r##"<b>日准确率：<br></b><span class="final-threshold" style="font-weight: normal;"><font color="#24374a">提前4h</font></span><strong class="final-threshold">≥90%</strong>"##,
        );
        let row = &lines[1];
        assert_eq!(row.len(), 2);
        assert_eq!(row[0].text, "提前4h");
        assert!(!row[0].hot && row[0].label);
        assert_eq!(row[1].text, "≥90%");
        assert!(row[1].hot && row[1].bold);
    }

    #[test]
    fn metric_44_and_47_styles() {
        let lines = parse_value(r##"日准确率<strong class="final-threshold">≥87%</strong>"##);
        assert_eq!(lines[0].len(), 2);
        assert!(!lines[0][0].bold && !lines[0][0].hot);
        assert!(lines[0][1].hot);

        let lines = parse_value(
            r##"合格判定：<br>提前15min <strong class="final-threshold">≥97%</strong><br>提前45min <strong class="final-threshold">≥95%</strong><br>提前4h <strong class="final-threshold">≥87%</strong><br><br>月不合格点占比<strong class="final-threshold">≤0%</strong>"##,
        );
        assert_eq!(lines.len(), 6);
        assert!(lines[4].is_empty());
        let tail = &lines[5];
        assert_eq!(tail[0].text, "月不合格点占比");
        assert_eq!(tail[1].text, "≤0%");
        assert!(tail[1].hot);
    }

    #[test]
    fn metric_59_and_64_plain_headings() {
        let lines = parse_value(
            r##"准确率：<br>提前15min<strong class="final-threshold">≥93%</strong><br>准确率最小值：<br>提前2h<strong class="final-threshold">≥89%</strong>"##,
        );
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0][0].text, "准确率：");
        assert!(!lines[0][0].bold);
        assert_eq!(plain_text(&lines[1]), "提前15min≥93%");

        let lines = parse_value(
            r##"日合格率<strong class="final-threshold">＞80%</strong><br>单点合格判定：<br>1−nME<strong class="final-threshold">≥80%</strong>"##,
        );
        assert_eq!(lines.len(), 3);
        let row = &lines[2];
        assert_eq!(row[0].text, "1−nME");
        assert_eq!(row[1].text, "≥80%");
        assert!(row[1].hot);
    }

    #[test]
    fn metric_72_81_plain_prose() {
        let lines = parse_value(r##"曲线带外偏差积分越小越好<br>无固定合格阈值"##);
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().flatten().all(|r| !r.bold && !r.hot));
        assert_eq!(plain_text(&lines[0]), "曲线带外偏差积分越小越好");

        let lines = parse_value(r##"第1—3d曲线加权平均带外偏差电量越小越好<br>无固定合格阈值"##);
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().flatten().all(|r| !r.bold && !r.hot));
    }

    #[test]
    fn plain_lines_splits_and_strips_semicolons() {
        assert_eq!(
            plain_lines("15分钟—4小时；<br>起报时刻起"),
            vec!["15分钟—4小时", "起报时刻起"]
        );
        assert_eq!(
            plain_lines("每15分钟；<br>滚动上报"),
            vec!["每15分钟", "滚动上报"]
        );
        assert_eq!(plain_lines("未明确"), vec!["未明确"]);
        assert!(plain_lines("").is_empty());
    }

    #[test]
    fn method_lines_mark_numbers() {
        let lines = parse_method(
            r##"对某一目标日：<br><span class="method-number">1</span>.分别计算各目标时刻的平均预测功率<br>2.使用平均预测功率"##,
        );
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1][0].text, "1");
        assert!(lines[1][0].number);
        assert_eq!(lines[1][1].text, ".分别计算各目标时刻的平均预测功率");
        assert!(!lines[1][1].number);
        assert_eq!(lines[2][0].text, "2.使用平均预测功率");
        assert!(!lines[2][0].number);
    }

    #[test]
    fn method_summary_skips_colon_heading() {
        let summary = method_summary(
            r##"对某一目标日：<br><span class="method-number">1</span>.分别计算各目标时刻的平均预测功率<br>2.使用平均预测功率"##,
        );
        assert_eq!(summary, "分别计算各目标时刻的平均预测功率");
        assert!(method_summary("").is_empty());
    }
}
