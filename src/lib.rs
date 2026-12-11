//! Pocket Master Custom Control — Native Shell (Rust) 版。
//! 能力/视觉/交互对齐 Electron、Tauri 与 Avalonia 版。

mod protocol;
mod session;

use std::sync::OnceLock;
use std::time::Duration;

use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;
use serde_json::{json, Value};

use protocol::*;
use session::{LogEntry, Session, SessionView};

/// 深色主题颜色（固定，本项目只有深色）。
/// 取自 shadcn-nsh 的 NSH Gallery 主题 dark 档位（oklch → sRGB 精确换算）：
/// graphite 表面分层 + 单一 citrus 强调色，8px 控件 / 14px 卡片圆角。
mod ui {
    use super::*;

    // ---- 外观角色（theme.json 的 dark 值）----
    pub const PAGE: u32      = 0x16191f; // background
    pub const HEADER: u32    = 0x1f2228; // card（窗口 chrome 层）
    pub const CARD: u32      = 0x1f2228; // card
    pub const INPUT: u32     = 0x2a2d33; // muted（输入/日志的 field 层）
    pub const LINE: u32      = 0x31343a; // border
    pub const TEXT: u32      = 0xeeeff1; // foreground
    pub const MUTED: u32     = 0x9a9ea5; // muted-foreground
    pub const ACCENT: u32    = 0xc6ef6a; // primary：citrus lime（主题文档标注值）
    pub const ACCENT_FG: u32 = 0x13160c; // primary-foreground：青柠底上的深色字
    pub const LINK: u32      = 0xc8f26d; // brand
    pub const SURFACE: u32   = 0x33353b; // surface：hover / raised
    pub const RAISED: u32    = 0x3d4046; // surface 再亮一档：按下态
    pub const ERR: u32       = 0xff6170; // destructive
    pub const ERRBG: u32     = 0x3a1f24; // destructive 的暗底（主题未定义，配套深色）
    pub const WARNING: u32   = 0xffb547; // warning：未保存标记 / 查找中

    pub fn c(hex: u32) -> AdaptiveColor {
        let v = rgb(hex);
        AdaptiveColor { light: v.to_hsla(), dark: v.to_hsla() }
    }

    /// 弹层遮罩：半透明黑（主题 scrim = oklch(0 0 0 / 0.45)）。
    /// `rgb()` 会丢弃 alpha 位，必须用 rgba()。
    pub fn mask() -> AdaptiveColor {
        let v = rgba(0x00000073); // 0.45 * 255
        AdaptiveColor { light: v.to_hsla(), dark: v.to_hsla() }
    }

    pub fn card() -> View {
        view().bg(c(CARD)).border_1().border_color(c(LINE)).rounded(px(14.0))
    }

    /// 幽灵按钮：基于 nsh_base::button（自带禁用/焦点/无障碍行为），
    /// 外观由这里给：细边框、圆角，并有 hover / 按下 / 键盘焦点反馈。
    pub fn button(label: &'static str, enabled: impl Fn() -> bool + 'static,
                  on: impl Fn() + 'static) -> nsh_base::ButtonElement {
        nsh_base::button()
            .h(px(30.0)).px(px(12.0))
            .items_center().justify_center()
            .rounded(px(8.0)).border_1().border_color(c(LINE))
            .disabled(move || !enabled())
            .hover(|s| s.bg(c(SURFACE)))
            .active(|s| s.bg(c(RAISED)))
            .focus_visible(|s| s.border_color(c(ACCENT)))
            .on_press(move || on())
            .child(text(label).text_size(px(13.0)).text_color(c(TEXT)))
    }

    /// 主按钮：青柠实心、深色字（NSH Gallery primary = 保存修改）。
    pub fn primary_button(label: &'static str, enabled: impl Fn() -> bool + 'static,
                          on: impl Fn() + 'static) -> nsh_base::ButtonElement {
        nsh_base::button()
            .h(px(30.0)).px(px(12.0))
            .items_center().justify_center()
            .rounded(px(8.0)).bg(c(ACCENT))
            .disabled(move || !enabled())
            .hover(|s| s.bg(c(0xd4f586)))
            .active(|s| s.bg(c(0xa8cf54)))
            .focus_visible(|s| s.bg(c(ACCENT)).border_2().border_color(c(ACCENT_FG)))
            .on_press(move || on())
            .child(text(label).text_size(px(13.0)).text_color(c(ACCENT_FG)))
    }

    /// 危险按钮：红底红框红字（对齐 Button.danger = 恢复默认/清除配对）。
    pub fn danger_button(label: &'static str, enabled: impl Fn() -> bool + 'static,
                         on: impl Fn() + 'static) -> nsh_base::ButtonElement {
        nsh_base::button()
            .h(px(30.0)).px(px(12.0))
            .items_center().justify_center()
            .rounded(px(8.0)).bg(c(ERRBG)).border_1().border_color(c(0x8a3a44))
            .disabled(move || !enabled())
            .hover(|s| s.bg(c(0x4a252b)).border_color(c(ERR)))
            .active(|s| s.bg(c(0x5a2a32)))
            .focus_visible(|s| s.border_2().border_color(c(ERR)))
            .on_press(move || on())
            .child(text(label).text_size(px(13.0)).text_color(c(ERR)))
    }

    /// 目录按钮：左侧目录用，选中态高亮（细粒度响应式）。
    pub fn toc_button(label: String, selected: Signal<usize>, idx: usize,
                      on: impl Fn() + 'static) -> nsh_base::ButtonElement {
        let sel_bg = selected; let sel_fg = selected; let sel_tx = selected;
        nsh_base::button()
            .flex_none().h(px(34.0)).px(px(12.0)).w(px(170.0))
            // view/button 默认纵向：items_center=水平居中、justify_start=垂直贴顶。
            // 显式 flex_row 后才是「水平靠左 + 垂直居中」。
            .flex_row().items_center().justify_start()
            .rounded(px(8.0))
            .on_press(move || on())
            .bg(move || c(if sel_bg.get() == idx { SURFACE } else { INPUT }))
            .border_1().border_color(move || c(if sel_fg.get() == idx { ACCENT } else { LINE }))
            .hover(|s| s.bg(c(SURFACE)))
            .child(text(label)
                .text_size(px(13.0)).line_height(px(18.0))
                .text_color(move || c(if sel_tx.get() == idx { ACCENT } else { MUTED })))
    }
}

#[native_module("pocket-master-custom-control/native")]
fn native(registry: &mut Registry) { registry.register::<App>(); }

fn parse_hex(s: &str) -> u32 {
    u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(ui::MUTED)
}

fn default_keys() -> Vec<KeyConfig> {
    (1..=8).map(|i| KeyConfig { key: i, cc: 255, value: 0, channel: 1 }).collect()
}

/// 8 键位置图（对齐 Avalonia BuildKeyMapTip / 网页版 keyMapTpl）：
/// 上排 5 6 7 8，下排 1 2 3 4，当前键红色高亮。
fn keymap_card(active: i32) -> View {
    let row = |keys: [i32; 4]| -> View {
        view().flex_row().flex_none().gap(px(10.0))
            .children(keys.iter().map(|&n| {
                let on = n == active;
                view().w(px(24.0)).h(px(24.0)).items_center().justify_center()
                    .rounded(px(12.0))
                    .bg(ui::c(if on { ui::ERR } else { ui::INPUT }))
                    .border_1().border_color(ui::c(if on { ui::ERR } else { ui::LINE }))
                    .child(text(n.to_string())
                        .text_size(px(11.0))
                        .text_color(ui::c(ui::TEXT)))
            }).collect::<Vec<View>>())
    };
    ui::card().p(px(10.0)).gap(px(8.0))
        .child(row([5, 6, 7, 8]))
        .child(row([1, 2, 3, 4]))
}

/// 命令历史：记录一条（末尾去重，上限 50），游标移到末尾。
fn history_push(hist: Signal<Vec<String>>, idx: Signal<usize>, line: &str) {
    let line = line.trim().to_string();
    if line.is_empty() { idx.set(hist.get().len()); return; }
    let mut h = hist.get();
    if h.last().map(|s| s != &line).unwrap_or(true) {
        h.push(line);
        if h.len() > 50 { h.remove(0); }
    }
    idx.set(h.len());
    hist.set(h);
}

/// ↑↓ 翻历史：把游标处的命令写回输入框。
fn history_move(hist: Signal<Vec<String>>, idx: Signal<usize>,
                input: Signal<String>, delta: i32) {
    let h = hist.get();
    if h.is_empty() { return; }
    let next = (idx.get() as i32 + delta).clamp(0, h.len() as i32);
    idx.set(next as usize);
    input.set(if next < h.len() as i32 { h[next as usize].clone() } else { String::new() });
}

#[derive(Clone, Copy, PartialEq)]
enum ConfirmKind { Reset, Forget }

/// 上手引导四步（对齐 Web GUIDE_STEPS）：依次高亮连接 / 读取 / 保存 / 手册。
const GUIDE_STEPS: [(&str, &str); 4] = [
    ("连接设备", "连接控制器，首次使用请确认 USB 线已接好。"),
    ("读取配置", "配置工具会从设备读取当前保存的按键功能。"),
    ("保存改动", "调整好每个按键的功能和取值，保存后立刻生效。"),
    ("阅读用户手册", "了解更详细的用法和常见问题的解决办法。"),
];

/// 引导完成标记文件（等价 Web 版 localStorage pocket-master-guide-done）。
fn guide_done_path() -> Option<std::path::PathBuf> {
    let base = std::env::var("APPDATA")
        .or_else(|_| std::env::var("HOME")).ok()?;
    Some(std::path::PathBuf::from(base).join(".pocket-master-guide-done"))
}

fn guide_done_set() {
    if let Some(p) = guide_done_path() {
        let _ = std::fs::write(p, b"1");
    }
}

// ---- 异步命令：引擎线程发起，后台线程做串口，回调在引擎线程写 signal ----

fn push(session: &Session, text: String, cls: LogClass) {
    session.push_log(text, cls);
}

/// 发一条 JSON 请求并把响应交给 `then`（then 在引擎线程执行）。
fn request_async<F>(session: &Session, value: Value, then: F)
where
    F: FnOnce(Option<Value>) + 'static,
{
    let session = session.clone();
    let cmd = value.get("cmd").and_then(|c| c.as_str()).unwrap_or("").to_string();
    let line = value.to_string();
    spawn(async move {
        let res = blocking(move || session.request_blocking(line, cmd, false))
            .await.ok().flatten();
        then(res);
    });
}

fn do_get(session: &Session, keys: Signal<Vec<KeyConfig>>, baseline: Signal<Vec<KeyConfig>>) {
    let s_then = session.clone();
    request_async(session, json!({ "cmd": "get" }), move |res| {
        if let Some(v) = res {
            if let Some(ks) = parse_keys(&v) {
                baseline.set(ks.clone());
                keys.set(ks);
                push(&s_then, "已读取当前配置".into(), LogClass::Ok);
            } else {
                push(&s_then, "get 失败：按键表格式不对".into(), LogClass::Err);
            }
        } else {
            push(&s_then, "get 超时：设备未回应".into(), LogClass::Err);
        }
    });
}

fn do_reset(session: &Session, keys: Signal<Vec<KeyConfig>>, baseline: Signal<Vec<KeyConfig>>) {
    let s_then = session.clone();
    request_async(session, json!({ "cmd": "reset" }), move |res| {
        if let Some(v) = res {
            if let Some(ks) = parse_keys(&v) {
                baseline.set(ks.clone());
                keys.set(ks);
                push(&s_then, "已恢复默认配置，正在使配置生效…".into(), LogClass::Ok);
                let s2 = s_then.clone();
                request_async(&s_then, json!({ "cmd": "reload" }), move |r| {
                    if r.and_then(|x| x.get("ok").and_then(|o| o.as_bool())).unwrap_or(false) {
                        push(&s2, "默认配置已立即生效".into(), LogClass::Ok);
                    } else {
                        push(&s2, "配置即时生效失败（已写入，重启后生效）".into(), LogClass::Err);
                    }
                });
            } else {
                push(&s_then, "reset 失败：按键表格式不对".into(), LogClass::Err);
            }
        } else {
            push(&s_then, "reset 超时：设备未回应".into(), LogClass::Err);
        }
    });
}

fn do_forget(session: &Session) {
    let s_then = session.clone();
    request_async(session, json!({ "cmd": "forget" }), move |res| {
        if res.and_then(|x| x.get("ok").and_then(|o| o.as_bool())).unwrap_or(false) {
            push(&s_then, "已清除配对信息，设备正在重启".into(), LogClass::Ok);
            s_then.disconnect();
        } else {
            push(&s_then, "清除配对信息失败或超时".into(), LogClass::Err);
        }
    });
}

fn do_verbose(session: &Session, conn: Signal<SessionView>) {
    let next = !conn.get().verbose;
    let s_then = session.clone();
    request_async(session, json!({ "cmd": "verbose", "on": next }), move |res| {
        if let Some(on) = res.and_then(|x| x.get("on").and_then(|o| o.as_bool())) {
            // 后台同步权威状态也要改，否则 sync() 会用旧值覆盖 UI signal。
            s_then.set_verbose(on);
            let mut sv = conn.get();
            sv.verbose = on;
            conn.set(sv);
            push(&s_then,
                format!("蓝牙扫描详细日志已{}", if on { "开启" } else { "关闭" }),
                LogClass::Ok);
        } else {
            push(&s_then, "详细日志指令未收到确认".into(), LogClass::Err);
        }
    });
}

/// 保存修改：只写变更行，串行 set + reload（对齐 Web doSave / Avalonia）。
fn do_save(session: &Session, keys: Signal<Vec<KeyConfig>>, baseline: Signal<Vec<KeyConfig>>) {
    let rows = keys.get();
    let base = baseline.get();
    // 只挑出相对设备快照真正改动的行（对齐 Web isRowChanged）。
    let changed: Vec<KeyConfig> = rows.iter()
        .zip(base.iter())
        .filter(|(a, d)| a.cc != d.cc || a.value != d.value)
        .map(|(a, _)| a.clone())
        .collect();
    if changed.is_empty() {
        push(session, "没有需要保存的修改".into(), LogClass::Info);
        return;
    }
    // 越界校验：CC 与取值须在 0–127，或为特殊标记（禁用 255 / 循环 254 / 切换 255）。
    for item in &changed {
        let cc_ok = (0..=127).contains(&item.cc) || item.cc == DISABLED_CC;
        let val_ok = (0..=127).contains(&item.value)
            || item.value == CYCLE_VALUE || item.value == TOGGLE_VALUE;
        if !cc_ok || !val_ok {
            push(session, format!("KEY{} 取值越界，未发送（CC/值 0–127）", item.key), LogClass::Err);
            return;
        }
    }

    let owned = session.clone();
    spawn(async move {
        for item in &changed {
            let line = json!({
                "cmd": "set", "key": item.key, "cc": item.cc,
                "value": item.value, "channel": item.channel
            }).to_string();
            let s = owned.clone();
            let ok = blocking(move || s.request_blocking(line, "set".into(), false))
                .await.ok().flatten()
                .map(|v| v.get("ok").and_then(|o| o.as_bool()).unwrap_or(false))
                .unwrap_or(false);
            if !ok {
                push(&owned, format!("KEY{} 保存失败: 无有效响应", item.key), LogClass::Err);
                return;
            }
        }
        // 写入成功后更新基线：脏标记归零（对齐 Web/Avalonia 保存后重置 snapshot）。
        baseline.set(rows.clone());
        push(&owned, format!("已保存 {} 个按键，正在使配置生效…", changed.len()), LogClass::Ok);
        let s = owned.clone();
        let res = blocking(move || s.request_blocking(
            "{\"cmd\":\"reload\"}".into(), "reload".into(), false)).await.ok().flatten();
        if res.and_then(|x| x.get("ok").and_then(|o| o.as_bool())).unwrap_or(false) {
            push(&owned, format!("已保存 {} 个按键，新配置已立即生效", changed.len()), LogClass::Ok);
        } else {
            push(&owned, "新配置即时生效失败（配置已写入设备，重启后仍会生效）".into(), LogClass::Err);
        }
    });
}

/// 切换功能时的取值默认值：下拉取第一项，范围取最小值，无取值取 0。
fn default_value_for(item: &CcItem) -> i32 {
    match &item.kind {
        ValueKind::Select(opts) => opts.first().map(|o| o.value).unwrap_or(0),
        ValueKind::Range(min, _) => *min,
        ValueKind::None => 0,
    }
}

/// 解析命令框输入（对齐 Web 版命令框的 debug 门控与指令写法）。
fn parse_command(raw: &str) -> Result<Value, String> {
    let text = raw.trim();
    if text.is_empty() { return Err(String::new()); }
    if text.starts_with('{') {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("JSON 解析失败：{}", e))?;
        if v.get("cmd").and_then(|c| c.as_str()).is_none() {
            return Err("JSON 请求必须包含字符串 \"cmd\" 字段".into());
        }
        return Ok(v);
    }
    let mut parts = text.splitn(2, char::is_whitespace);
    let cmd = parts.next().unwrap_or("");
    let extra = parts.next().unwrap_or("").trim();
    match cmd {
        "verbose" => {
            if extra.is_empty() { return Ok(json!({ "cmd": "verbose" })); }
            if extra == "on" { return Ok(json!({ "cmd": "verbose", "on": true })); }
            if extra == "off" { return Ok(json!({ "cmd": "verbose", "on": false })); }
            if extra.starts_with('{') {
                return serde_json::from_str(extra).map_err(|e| format!("JSON 解析失败：{}", e));
            }
            Err("用法：verbose on / verbose off / verbose {\"on\":true}".into())
        }
        _ => Ok(json!({ "cmd": cmd })),
    }
}

/// 命令框发送（回车与按钮共用）。debug 是本地开关，不下发设备。
fn submit_command(session: &Session, input: Signal<String>, dbg: Signal<bool>, raw: &str) {
    let text = raw.trim();
    if text.is_empty() { return; }
    input.set(String::new());

    if text == "debug" || text.starts_with("debug ") {
        let on = if text == "debug" {
            !dbg.get()
        } else {
            match text[6..].trim() {
                "on" => true,
                "off" => false,
                _ => !dbg.get(),
            }
        };
        dbg.set(on);
        push(session,
            if on { "命令工具已开启".into() } else { "命令工具已关闭".into() },
            LogClass::Info);
        return;
    }
    if !dbg.get() {
        push(session, "无效指令：先输入 debug 解锁".into(), LogClass::Err);
        return;
    }
    match parse_command(text) {
        Ok(v) => request_async(session, v, |_| {}),
        Err(msg) if !msg.is_empty() => push(session, msg, LogClass::Err),
        Err(_) => {}
    }
}

// ---- 手册：轻量 Markdown 渲染 + 章节目录 ----

/// 手册章节：标题 + 正文容器内的真实 y（由 h2 控件的 on_layout 回报）。
/// 用 Arc<Mutex> 是因为 on_layout 回调在引擎线程同步触发，TOC 点击读同一份。
struct Section {
    title: String,
    y: std::sync::Arc<std::sync::Mutex<f32>>,
}

/// 只把 h2（`##`）作为 TOC 锚点，对齐 Avalonia 版；h3 不单独进目录。
fn build_sections(md: &str) -> Vec<Section> {
    md.lines()
        .filter_map(|line| line.trim().strip_prefix("## "))
        .map(|title| Section {
            title: clean_inline(title.trim()),
            y: std::sync::Arc::new(std::sync::Mutex::new(0.0f32)),
        })
        .collect()
}

/// 去掉行内 Markdown 标记：**粗体**、`代码`、[文字](链接)。
fn clean_inline(s: &str) -> String {
    let mut out = s.replace("**", "").replace('`', "");
    while let Some(st) = out.find('[') {
        let Some(mid_rel) = out[st..].find("](") else { break; };
        let mid = st + mid_rel;
        let Some(end_rel) = out[mid..].find(')') else { break; };
        let end = mid + end_rel;
        let label = out[st + 1..mid].to_string();
        let url = out[mid + 2..end].to_string();
        out.replace_range(st..=end, &format!("{} ({})", label, url));
    }
    out
}

fn md_table_row(cells: Vec<&str>, header: bool) -> View {
    view().flex_row().flex_none().gap(px(8.0)).p(px(6.0))
        .bg(ui::c(if header { ui::SURFACE } else { ui::INPUT }))
        .rounded(px(8.0))
        .children(cells.into_iter().map(|cell| {
            text(clean_inline(cell))
                .flex_1().text_size(px(12.0)).line_height(px(17.0))
                .text_color(ui::c(if header { ui::TEXT } else { ui::MUTED }))
        }))
}

fn render_markdown(md: &str, anchors: &[std::sync::Arc<std::sync::Mutex<f32>>]) -> View {
    let lines: Vec<&str> = md.lines().collect();
    let mut nodes: Vec<View> = Vec::new();
    let mut h2_idx = 0usize;
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim();
        if t.is_empty() { i += 1; continue; }

        if t == "---" {
            nodes.push(view().flex_none().h(px(1.0)).bg(ui::c(ui::LINE)));
            i += 1;
            continue;
        }

        if t.starts_with("```") {
            let mut code: Vec<&str> = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code.push(lines[i]);
                i += 1;
            }
            i += 1;
            nodes.push(
                view().flex_none().bg(ui::c(ui::INPUT)).rounded(px(8.0)).p(px(10.0))
                    .child(text(code.join("\n"))
                        .text_size(px(12.0)).line_height(px(18.0))
                        .text_color(ui::c(ui::MUTED)))
            );
            continue;
        }

        if t.starts_with('|') {
            let mut rows: Vec<&str> = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with('|') {
                rows.push(lines[i].trim());
                i += 1;
            }
            for (idx, row) in rows.iter().enumerate() {
                if idx == 1 { continue; }
                let cells: Vec<&str> = row.trim_matches('|').split('|')
                    .map(|c| c.trim()).collect();
                nodes.push(md_table_row(cells, idx == 0));
            }
            continue;
        }

        // h2 是 TOC 锚点：用 on_layout 把标题在正文容器内的 y 记下来，供跳转/高亮用。
        if let Some(rest) = t.strip_prefix("## ") {
            let y_ref = anchors.get(h2_idx).cloned();
            if y_ref.is_some() { h2_idx += 1; }
            let mut node = view().flex_none().pt(px(14.0)).child(
                text(clean_inline(rest.trim()))
                    .text_size(px(17.0)).line_height(px(24.0))
                    .text_color(ui::c(ui::TEXT))
            );
            if let Some(y) = y_ref {
                node = node.on_layout(move |f: &Bounds<Points>| {
                    if let Ok(mut g) = y.lock() { *g = f.origin.y.0; }
                });
            }
            nodes.push(node);
            i += 1;
            continue;
        }
        let heading = |prefix: &str, size: f32, nodes: &mut Vec<View>| -> bool {
            if let Some(rest) = t.strip_prefix(prefix) {
                nodes.push(view().flex_none().child(
                    text(clean_inline(rest.trim()))
                        .text_size(px(size)).line_height(px(size + 6.0))
                        .text_color(ui::c(ui::TEXT))
                ));
                true
            } else { false }
        };
        if heading("### ", 14.5, &mut nodes) { i += 1; continue; }
        if heading("# ", 20.0, &mut nodes)  { i += 1; continue; }

        if let Some(rest) = t.strip_prefix("> ") {
            nodes.push(
                view().flex_none().border_1().border_color(ui::c(ui::LINE))
                    .rounded(px(8.0)).p(px(10.0))
                    .child(text(clean_inline(rest))
                        .text_size(px(12.0)).line_height(px(18.0))
                        .text_color(ui::c(ui::MUTED)))
            );
            i += 1;
            continue;
        }

        let list_item = t.strip_prefix("- ").or_else(|| {
            let dot = t.find(". ")?;
            if t[..dot].chars().all(|c| c.is_ascii_digit()) { Some(&t[dot + 2..]) } else { None }
        });
        if let Some(rest) = list_item {
            nodes.push(
                view().flex_row().flex_none().gap(px(6.0))
                    .child(text("•").text_size(px(12.0)).text_color(ui::c(ui::MUTED)))
                    .child(text(clean_inline(rest))
                        .flex_1().text_size(px(12.0)).line_height(px(18.0)))
            );
            i += 1;
            continue;
        }

        nodes.push(view().flex_none().child(
            text(clean_inline(t)).text_size(px(12.0)).line_height(px(19.0))
        ));
        i += 1;
    }
    view().flex_col().gap(px(7.0)).children(nodes)
}

#[component]
pub fn App() -> impl IntoElement {
    static SESSION: OnceLock<Session> = OnceLock::new();
    let session = SESSION.get_or_init(Session::new).clone();

    // 后台状态 → signal：引擎线程定时同步。
    let conn = signal(SessionView::default());
    let logs = signal(Vec::<LogEntry>::new());
    {
        let s = session.clone();
        let v = conn;
        let l = logs;
        set_interval(Duration::from_millis(80), move || s.sync(v, l));
    }

    // 连接状态变化：自动读取配置 / 断开清空。
    // baseline 是"设备上已保存配置"的快照，keys 是用户正在编辑的值；二者逐行对比得脏标记。
    let keys = signal(default_keys());
    let baseline = signal(default_keys());
    {
        let s = session.clone();
        let k = keys;
        let b = baseline;
        let prev = signal(false);
        set_interval(Duration::from_millis(80), move || {
            let now = conn.get().connected;
            if now && !prev.get() { do_get(&s, k, b); }
            if !now && prev.get() {
                k.set(default_keys());
                b.set(default_keys());
            }
            prev.set(now);
        });
    }

    let cc_table: Vec<CcItem> = build_cc_table();
    let show_log = signal(false);
    let show_help = signal(false);
    let debug_enabled = signal(false);
    let cmd_input = signal(String::new());
    let cmd_history = signal(Vec::<String>::new());
    let cmd_hist_idx = signal(0usize);
    let log_scroll = element_ref();
    // 日志追加后自动滚到底（对齐 Web/Avalonia）。只在条数变化时滚，避免每次 sync 都滚。
    {
        let l = logs;
        let r = log_scroll;
        let last = signal(0usize);
        set_interval(Duration::from_millis(80), move || {
            let n = l.get().len();
            if n > last.get() {
                r.scroll_to_end(true);
            }
            last.set(n);
        });
    }
    let confirm = signal(None::<(String, String, String, ConfirmKind)>);
    let active_section = signal(0usize);
    // 仅用于“打开手册时重置一次”：用普通 Cell 而不是 signal，避免把重置状态
    // 变成 dynamic 的依赖，导致点 TOC 高亮变化时整层被重建（表现为跳转闪动）。
    let help_reset = std::rc::Rc::new(std::cell::Cell::new(false));
    // 程序化跳转期间锁定 TOC 高亮：on_scroll 在滚动动画里逐帧触发，
    // 不锁会让途经的每个章节标题依次闪一下。用普通 Cell 不进响应式依赖。
    let help_jump = std::rc::Rc::new(std::cell::Cell::new(None::<usize>));
    let help_scroll = element_ref();
    // 上手引导：-1 未显示，0..3 当前步骤；首次进入自动弹，完成后写标记。
    let guide_step = signal(if guide_done_path().map(|p| !p.exists()).unwrap_or(false) { 0i32 } else { -1i32 });
    // 引导四步目标按钮的 ref：overlay().anchor(&ref) 让引擎把卡片锚定到目标按钮，
    // 坐标与边界翻转由引擎处理，不依赖手动 measure（page 坐标在滚动/偏移时会算错）。
    let guide_refs: [nsh_core::element::ElementRef; 4] =
        [element_ref(), element_ref(), element_ref(), element_ref()];

    let content = move || {
        let session = session.clone();
        let cc_table = cc_table.clone();

        view()
            .flex_1()
            .flex_col()
            .bg(ui::c(ui::PAGE))
            .text_color(ui::c(ui::TEXT))
            // ===== 顶栏：状态点+文字 | 下载 + 手册 + 日志 + 连接设备 =====
            .child(
                view().flex_row().flex_none().h(px(52.0)).items_center().px(px(16.0))
                    .bg(ui::c(ui::HEADER)).border_b_1().border_color(ui::c(ui::LINE))
                    .child(
                        view().w(px(8.0)).h(px(8.0)).rounded(px(4.0))
                            .bg(move || ui::c(parse_hex(&conn.get().status_color)))
                    )
                    .child(text(move || conn.get().status_text.clone())
                        .text_size(px(13.0)).ml(px(10.0)))
                    .child(view().flex_1())
                    .child(nsh_base::link()
                        .href("https://github.com/myst729/pocket-master-custom-control/releases/latest")
                        .open_with(nsh_base::LinkOpenWith::App)
                        .on_open(move |_: &SharedString| {
                            let _ = open_url("https://github.com/myst729/pocket-master-custom-control/releases/latest");
                        })
                        .hover(|s| s.text_color(ui::c(ui::LINK)))
                        .child(text("下载").text_size(px(13.0)).text_color(ui::c(ui::LINK))))
                    // 向导第 4 步高亮：青柠描边，随 guide_step 响应式切换。
                    .child(ui::button("手册", || true, {
                        let sh = show_help; move || { sh.set(true); }
                    }).ml(px(10.0))
                        .border_2()
                        .border_color({
                            let g = guide_step;
                            move || ui::c(if g.get() == 3 { ui::ACCENT } else { ui::LINE })
                        })
                        .element_ref(&guide_refs[3]))
                    .child(ui::button("日志", || true, {
                        let sl = show_log; move || { sl.update(|v| *v = !*v); }
                    }).ml(px(10.0)))
                    // 连接按钮三态（对齐 Web syncConnectionButton）：
                    // 已连接 → “断开设备”；暂停态 → “连接设备”（可点重连）；
                    // 查找中（未连接且非暂停）→ 禁用，文案“连接设备”。
                    .child({
                        let cs = session.clone(); let lb = conn; let en = conn;
                        nsh_base::button()
                            .h(px(30.0)).px(px(12.0)).ml(px(10.0))
                            .items_center().justify_center()
                            .rounded(px(8.0))
                            // 向导第 1 步高亮连接按钮：青柠加粗描边，随 guide_step 切换。
                            .border_2().border_color({
                                let g = guide_step;
                                move || ui::c(if g.get() == 0 { ui::ACCENT } else { ui::LINE })
                            })
                            .disabled(move || {
                                let v = en.get();
                                !v.connected && !v.paused
                            })
                            .hover(|s| s.bg(ui::c(ui::SURFACE)))
                            .active(|s| s.bg(ui::c(ui::RAISED)))
                            .focus_visible(|s| s.border_color(ui::c(ui::ACCENT)))
                            .on_press(move || {
                                if cs.is_connected() { cs.disconnect(); } else { cs.reconnect(); }
                            })
                            .child(text(move || {
                                let v = lb.get();
                                if v.connected { "断开设备" } else { "连接设备" }
                            }).text_size(px(13.0)).text_color(ui::c(ui::TEXT)))
                            .element_ref(&guide_refs[0])
                    })
            )
            // ===== 主区：整体滚动 =====
            .child(scroll().flex_1().child(
            view().flex_col().p(px(16.0)).gap(px(10.0))
            // ===== 标题：可点击大标题 + ? 重看引导 =====
            .child(
                view().flex_row().flex_none().items_center().mb(px(4.0))
                    .child(nsh_base::link()
                        .href("https://github.com/myst729/pocket-master-custom-control")
                        .open_with(nsh_base::LinkOpenWith::App)
                        .on_open(move |_: &SharedString| {
                            let _ = open_url("https://github.com/myst729/pocket-master-custom-control");
                        })
                        .child(text("Pocket Master Custom Control")
                            .text_size(px(26.0)).text_color(ui::c(ui::TEXT))))
                    .child(text("↗").text_size(px(13.0)).text_color(ui::c(ui::MUTED)).ml(px(4.0)))
                    // 未连接时显示“?”，点击重看上手引导（对齐 Web startTip）。
                    .child(dynamic({
                        let c = conn; let g = guide_step;
                        move || {
                            if c.get().connected { return view().into_element(); }
                            let gs = g;
                            nsh_base::button()
                                .w(px(18.0)).h(px(18.0)).ml(px(8.0))
                                .items_center().justify_center()
                                .rounded(px(9.0)).border_1().border_color(ui::c(ui::LINE))
                                .hover(|s| s.bg(ui::c(ui::SURFACE)))
                                .on_press(move || gs.set(0))
                                .child(text("?").text_size(px(11.0)).text_color(ui::c(ui::MUTED)))
                                .into_element()
                        }
                    }))
            ) // 闭合标题块 .child(
            // ===== 操作区卡片：读取 + 保存(primary) | 恢复默认 + 清除配对(danger) =====
            .child(
                ui::card().flex_none().p(px(16.0)).child(
                    view().flex_row().items_center().gap(px(8.0))
                        // 向导第 2 步高亮读取配置按钮。
                        .child(ui::button("读取配置", { let c = conn; move || c.get().connected }, {
                            let s = session.clone(); let k = keys; let b = baseline;
                            move || do_get(&s, k, b)
                        }).border_2().border_color({
                            let g = guide_step;
                            move || ui::c(if g.get() == 1 { ui::ACCENT } else { ui::LINE })
                        }).element_ref(&guide_refs[1]))
                        // 向导第 3 步高亮保存修改按钮（primary 青柠底，改用深色描边区分高亮）。
                        .child(ui::primary_button("保存修改", { let c = conn; move || c.get().connected }, {
                            let s = session.clone(); let k = keys; let b = baseline;
                            move || do_save(&s, k, b)
                        }).border_2().border_color({
                            let g = guide_step;
                            move || ui::c(if g.get() == 2 { ui::ACCENT_FG } else { ui::ACCENT })
                        }).element_ref(&guide_refs[2]))
                        // 脏标记：对齐网页版 dirtyHint / Avalonia DirtyText。
                        // 逐行对比 keys 与 baseline，细粒度闭包随 signal 自动刷新。
                        .child(text({
                            let k = keys; let b = baseline;
                            move || {
                                let cur = k.get();
                                let base = b.get();
                                let n = cur.iter().zip(base.iter())
                                    .filter(|(a, d)| a.cc != d.cc || a.value != d.value || a.channel != d.channel)
                                    .count();
                                if n > 0 { format!("{} 个按键有未保存修改", n) } else { String::new() }
                            }
                        }).text_size(px(12.0)).text_color(ui::c(ui::WARNING)))
                        .child(view().flex_1())
                        .child(ui::danger_button("恢复默认", { let c = conn; move || c.get().connected }, {
                            let cf = confirm; move || { cf.set(Some(("恢复默认配置".into(),
                                "确定要恢复默认的按键配置？该操作会重置设备内已保存的按键功能，新配置将立即生效。".into(),
                                "恢复默认".into(), ConfirmKind::Reset))); }
                        }))
                        .child(ui::danger_button("清除配对信息", { let c = conn; move || c.get().connected }, {
                            let cf = confirm; move || { cf.set(Some(("清除配对信息".into(),
                                "确定要清除配对信息？该操作会删除设备已配对的 Pocket Master 蓝牙地址，设备将自动重启并重新搜索附近的 Pocket Master 蓝牙信号。已保存的按键配置不受影响。".into(),
                                "清除".into(), ConfirmKind::Forget))); }
                        }))
                )
            )
            // ===== 按键表：值走细粒度闭包，signal 变化自动刷新 =====
            .child(
                ui::card().flex_none().p(px(14.0)).gap(px(6.0))
                    .child(
                        view().flex_row().flex_none().h(px(26.0)).items_center()
                            .child(view().w(px(0.0)).flex_grow(2.0).flex_shrink(1.0)
                                .child(text("按键").text_size(px(12.0)).text_color(ui::c(ui::MUTED))))
                            .child(view().w(px(0.0)).flex_grow(5.0).flex_shrink(1.0)
                                .child(text("功能").text_size(px(12.0)).text_color(ui::c(ui::MUTED))))
                            .child(view().w(px(0.0)).flex_grow(3.0).flex_shrink(1.0)
                                .child(text("取值").text_size(px(12.0)).text_color(ui::c(ui::MUTED))))
                    )
                    .children((0..8).map(|i| {
                        let ks = keys;
                        let tbl = cc_table.clone();

                        // 功能格：nsh_base::select，自带浮层定位/键盘/搜索/点外面关闭。
                        // value 用 CC 号的字符串；on_change 写回 keys 并重置取值默认值。
                        let cc_cell = {
                            let ks2 = ks;
                            let items: Vec<nsh_base::SelectItem> = tbl.iter()
                                .map(|x| nsh_base::SelectItem::new(x.cc.to_string(), x.label()))
                                .collect();
                            // 由选中 CC 找到对应条目，取其取值默认值。
                            let tbl_change = tbl.clone();
                            let ks_change = ks;
                            nsh_base::select()
                                .items(items)
                                // 不启用搜索：功能列表本身只有 8 项，搜索框只会占一行。
                                .flex_1().h(px(30.0))
                                // 弹层从格子下方展开并左对齐格子。不设宽度的 popup_class：
                                // nsh-base 默认让弹层与 trigger 等宽，手动 w-[360px] 反而更窄。
                                .placement(Placement::Bottom).align(Align::Start)
                                .popup_class(Some("max-h-[240px]".into()))
                                .value(move || {
                                    let cc = ks2.get().get(i).map(|x| x.cc.to_string()).unwrap_or_default();
                                    nsh_base::SelectValue::Controlled(Some(cc.into()))
                                })
                                .on_change(move |v: &Option<SharedString>| {
                                    if let Some(cc) = v.as_ref().and_then(|s| s.parse::<i32>().ok()) {
                                        let item = tbl_change.iter().find(|x| x.cc == cc);
                                        let dv = item.map(default_value_for).unwrap_or(0);
                                        let mut vec = ks_change.get();
                                        if let Some(row) = vec.get_mut(i) {
                                            row.cc = cc;
                                            row.value = dv;
                                        }
                                        ks_change.set(vec);
                                    }
                                })
                                .trigger(
                                    view().flex_1().h(px(30.0)).px(px(10.0)).flex_row().items_center().justify_start()
                                        .bg(ui::c(ui::INPUT)).rounded(px(8.0))
                                        .hover(|s| s.bg(ui::c(ui::SURFACE)))
                                        .child(text({
                                            let ks3 = ks; let tbl3 = tbl.clone();
                                            move || {
                                                let k = ks3.get().get(i).cloned().unwrap_or(KeyConfig { key: (i+1) as i32, cc: 255, value: 0, channel: 1 });
                                                tbl3.iter().find(|x| x.cc == k.cc).map(|x| x.label())
                                                    .unwrap_or_else(|| format!("{} · 未在对照表中", k.cc))
                                            }
                                        }).text_size(px(12.5)).line_height(px(18.0)))
                                )
                                .popup_style(|s: nsh_core::element::StyleRefinement| {
                                    s.bg(ui::c(ui::CARD)).border_1().border_color(ui::c(ui::LINE)).rounded(px(12.0))
                                })
                                .list_style(|s: nsh_core::element::StyleRefinement| {
                                    s.bg(ui::c(ui::CARD))
                                })
                                .render_item(|e: &nsh_base::SelectEntry| {
                                    // 行高固定 30，文字由外层 view 垂直居中；直接给 text 加
                                    // line_height + padding 在 NSH 里会贴顶，不是居中。
                                    view().h(px(30.0)).flex_row().items_center().justify_start().px(px(10.0))
                                        .child(text(e.title.clone())
                                            .text_size(px(12.5)).text_color(ui::c(ui::TEXT)))
                                })
                        };

                        // 取值格：类型随 cc 变化，用 dynamic 切换控件。
                        let value_cell: AnyElement = {
                            let ks2 = ks; let tbl2 = tbl.clone();
                            dynamic(move || {
                                let k = ks2.get().get(i).cloned()
                                    .unwrap_or(KeyConfig { key: (i+1) as i32, cc: 255, value: 0, channel: 1 });
                                let item = tbl2.iter().find(|x| x.cc == k.cc);
                                let kind = item.map(|x| x.kind.clone()).unwrap_or(ValueKind::None);
                                match kind {
                                    ValueKind::Select(opts) => {
                                        // nsh_base::select：自带浮层/键盘/点外面关闭，选项少无需搜索。
                                        let items: Vec<nsh_base::SelectItem> = opts.iter()
                                            .map(|o| nsh_base::SelectItem::new(o.value.to_string(), o.label.clone()))
                                            .collect();
                                        let ks_change = ks2;
                                        nsh_base::select()
                                            .items(items)
                            .placement(Placement::Bottom).align(Align::Start)
                            .popup_class(Some("max-h-[180px]".into()))
                                            .flex_1().h(px(30.0))
                                            .value({
                                                let kk = ks2;
                                                move || {
                                                    let v = kk.get().get(i).map(|x| x.value.to_string()).unwrap_or_default();
                                                    nsh_base::SelectValue::Controlled(Some(v.into()))
                                                }
                                            })
                                            .on_change(move |v: &Option<SharedString>| {
                                                if let Some(val) = v.as_ref().and_then(|s| s.parse::<i32>().ok()) {
                                                    let mut vec = ks_change.get();
                                                    if let Some(row) = vec.get_mut(i) { row.value = val; }
                                                    ks_change.set(vec);
                                                }
                                            })
                                            .trigger(
                                                view().flex_1().h(px(30.0)).px(px(10.0)).flex_row().items_center().justify_start()
                                                    .bg(ui::c(ui::INPUT)).rounded(px(8.0))
                                                    .hover(|s| s.bg(ui::c(ui::SURFACE)))
                                                    .child(text({
                                                        let kk = ks2;
                                                        let tbl_lbl = tbl2.clone();
                                                        move || {
                                                            let cur = kk.get().get(i).cloned()
                                                                .unwrap_or(KeyConfig { key: (i+1) as i32, cc: 255, value: 0, channel: 1 });
                                                            let it = tbl_lbl.iter().find(|x| x.cc == cur.cc);
                                                            it.and_then(|x| match &x.kind {
                                                                    ValueKind::Select(o) => o.iter().find(|q| q.value == cur.value).map(|q| q.label.clone()),
                                                                    _ => None,
                                                                })
                                                                .unwrap_or_else(|| format!("{} · 固定值", cur.value))
                                                        }
                                                    }).text_size(px(12.0)).line_height(px(18.0)))
                                            )
                                            .popup_style(|s: nsh_core::element::StyleRefinement| {
                                                s.bg(ui::c(ui::CARD)).border_1().border_color(ui::c(ui::LINE)).rounded(px(12.0))
                                            })
                                            .list_style(|s: nsh_core::element::StyleRefinement| s.bg(ui::c(ui::CARD)))
                                            .render_item(|e: &nsh_base::SelectEntry| {
                                                view().h(px(30.0)).flex_row().items_center().justify_start().px(px(10.0))
                                                    .child(text(e.title.clone())
                                                        .text_size(px(12.5)).text_color(ui::c(ui::TEXT)))
                                            })
                                            .into_element()
                                    }
                                    ValueKind::Range(lo, hi) => {
                                        // 按 shadcn-nsh 的用法：<Slider> 自带轨道 + 数值列（children），
                                        // 不在外面另拼 text。nsh_base 的 Slider 根默认是纵向，
                                        // 必须显式 flex_row，track 也必须 flex_1 才有命中宽度。
                                        let kk = ks2;
                                        let lo_f = lo as f64;
                                        let hi_f = hi as f64;
                                        let init = kk.get().get(i).map(|x| x.value as f64).unwrap_or(lo_f);
                                        // 拖动中的值先放本地 signal：on_change 只更新它。若每帧写 keys，
                                        // 外层 dynamic 会因 keys 变化重建、slider 被销毁，表现为拖不动。
                                        // 松手时 on_change_end 才写回配置。
                                        let drag = signal(init);
                                        nsh_base::slider()
                                            .flex_1().flex_row().h(px(30.0)).items_center().gap(px(8.0))
                                            .px(px(10.0)).bg(ui::c(ui::INPUT)).rounded(px(8.0))
                                            .min(lo_f).max(hi_f).step(1.0)
                                            .value(move || nsh_base::SliderValue::Single(drag.get()))
                                            .on_change(move |v: &nsh_base::SliderValue| {
                                                if let nsh_base::SliderValue::Single(n) = v { drag.set(*n); }
                                            })
                                            .on_change_end({
                                                let kk = kk;
                                                move |v: &nsh_base::SliderValue| {
                                                    if let nsh_base::SliderValue::Single(n) = v {
                                                        let mut vec = kk.get();
                                                        if let Some(row) = vec.get_mut(i) {
                                                            row.value = (*n).round() as i32;
                                                        }
                                                        kk.set(vec);
                                                    }
                                                }
                                            })
                                            // 官方写法：track 拿到宽度并让 rail 居中；
                                            // indicator 有实际 bounds 后点击/拖动才算得出值。
                                            .track_style(|s: nsh_core::element::StyleRefinement| {
                                                s.flex_1().h(px(20.0)).justify_center().bg(ui::c(ui::INPUT))
                                            })
                                            // shadcn-nsh: 下沉轨道 + 青柠填充 + 圆头 thumb + 聚焦环。
                                            .indicator_style(|s| s.w(relative(1.0)).h(px(6.0))
                                                .rounded_full().bg(ui::c(ui::LINE)))
                                            .range_style(|s| s.rounded_full().bg(ui::c(ui::ACCENT)))
                                            .thumb_style(|s| s.size(px(14.0)).rounded_full()
                                                .bg(ui::c(ui::ACCENT))
                                                .border_2().border_color(ui::c(ui::CARD)))
                                            .child(
                                                view().w(px(34.0)).flex_none().flex_row().items_center().justify_end()
                                                    .child(text({
                                                        let d = drag;
                                                        move || format!("{}", d.get().round() as i32)
                                                    }).text_size(px(12.0)).text_color(ui::c(ui::TEXT)))
                                            )
                                            .into_element()
                                    }
                                    ValueKind::None => {
                                        view().flex_1().h(px(30.0)).flex_row().items_center().justify_center()
                                            .child(text("—").text_size(px(12.0)).text_color(ui::c(ui::MUTED)))
                                            .into_element()
                                    }
                                }
                            })
                        };

                        view().flex_row().flex_none().h(px(30.0)).items_center().gap(px(4.0))
                            .child({
                                let kc = keys; let bc = baseline;
                                view().w(px(0.0)).flex_grow(2.0).flex_shrink(1.0)
                                    .flex_row().items_center().gap(px(6.0))
                                    .child(text(format!("KEY{}", i + 1))
                                        .text_size(px(13.0)).line_height(px(18.0))
                                        // 变更行 KEY 文字变警示黄（对齐 Web tr.changed td:first-child）。
                                        .text_color(move || {
                                            let cur = kc.get(); let base = bc.get();
                                            let changed = cur.get(i).zip(base.get(i))
                                                .map(|(a, d)| a.cc != d.cc || a.value != d.value)
                                                .unwrap_or(false);
                                            ui::c(if changed { ui::WARNING } else { ui::TEXT })
                                        }))
                                    // 问号圆圈：悬浮显示该键在实物上的位置图（对齐网页版
                                    // key-help / hover 提示，锚定在 ? 上方，只有键位图没有多余文案）
                                    .child(
                                        nsh_base::button()
                                            .w(px(16.0)).h(px(16.0)).items_center().justify_center()
                                            .rounded(px(8.0)).bg(ui::c(ui::CARD))
                                            .border_1().border_color(ui::c(ui::LINE))
                                            .hover(|s| s.bg(ui::c(ui::SURFACE)))
                                            .tooltip(
                                                nsh_base::tooltip()
                                                    .delay(100.0)
                                                    .placement(Placement::Top)
                                                    .align(Align::Center)
                                                    .offset(px(6.0))
                                                    .child(keymap_card((i + 1) as i32))
                                            )
                                            .child(text("?").text_size(px(10.0)).text_color(ui::c(ui::MUTED)))
                                    )
                                })
                            .child(view().w(px(0.0)).flex_grow(5.0).flex_shrink(1.0)
                                .flex_row().items_center().child(cc_cell))
                            .child(view().w(px(0.0)).flex_grow(3.0).flex_shrink(1.0)
                                .flex_row().items_center().child(value_cell))
                    }))
                    // 表下说明（对齐网页版 note，其中产品名是可点外链）
                    .child(view().flex_row().flex_wrap().items_center().mt(px(8.0))
                        .child(text("可选功能与取值来自 ")
                            .text_size(px(12.0)).text_color(ui::c(ui::MUTED)))
                        .child(nsh_base::link()
                            .href("https://sonicake.net/product/pocket-master/")
                            .open_with(nsh_base::LinkOpenWith::App)
                            .on_open(move |_: &SharedString| {
                                let _ = open_url("https://sonicake.net/product/pocket-master/");
                            })
                            .hover(|s| s.text_color(ui::c(ui::LINK)))
                            .child(text("Sonicake Pocket Master")
                                .text_size(px(12.0)).text_color(ui::c(ui::LINK))))
                        .child(text(" 用户手册的 MIDI 对照表。保存后配置立即生效，无需重启设备。")
                            .text_size(px(12.0)).text_color(ui::c(ui::MUTED))))
            )
            // ===== 日志区 + 命令框（可开关） =====
            .child(dynamic({
                let sess = session.clone();
                move || {
                    if !show_log.get() { return view().into_element(); }
                    let i = cmd_input;
                    let d = debug_enabled;
                    let hist = cmd_history;
                    let hidx = cmd_hist_idx;
                    let l = logs;
                    let ls = log_scroll;
                    let s = sess.clone();
                    let cmd_ref = nsh_core::element::element_ref();

                    // 发送：与按钮共用；记录历史 → debug 门控 → 下发。
                    let submit: std::rc::Rc<dyn Fn(String)> = std::rc::Rc::new({
                        let sc = s.clone(); let ii = i; let dd = d;
                        let hh = hist; let hi = hidx;
                        move |raw: String| {
                            history_push(hh, hi, &raw);
                            submit_command(&sc, ii, dd, &raw);
                        }
                    });

                    // 固定高度：主区整体是 scroll，scroll 内的 flex_1 拿不到确定高度会塌缩成内容高度，
                    // 日志列表 scroll().flex_1() 跟着塌成一行。给卡片固定高度，内部列表才有可见空间。
                    ui::card().flex_none().h(px(260.0)).p(px(12.0)).gap(px(6.0))
                        // 标题行：日志 + 详细日志状态 + 清空
                        .child(
                            view().flex_row().flex_none().items_center().gap(px(8.0))
                                .child(text("日志").text_size(px(13.0)).text_color(ui::c(ui::MUTED)))
                                .child(view().flex_1())
                                // 文字用独立 text 闭包，随 verbose 变化只刷新标签本身；
                                // 不能再写死静态串放在 dynamic 顶层读 conn，否则切换会重建整个日志区、丢失输入焦点。
                                .child({
                                    let sc = s.clone();
                                    let c_dis = conn; let c_lbl = conn; let c_on = conn;
                                    let c_bg = conn; let c_bd = conn;
                                    nsh_base::button()
                                        .h(px(30.0)).px(px(12.0)).items_center().justify_center()
                                        .rounded(px(8.0)).border_1()
                                        .border_color(move || {
                                            ui::c(if c_bd.get().verbose { ui::ACCENT } else { ui::LINE })
                                        })
                                        .bg(move || {
                                            let v = c_bg.get();
                                            ui::c(if v.verbose { ui::SURFACE } else { ui::CARD })
                                        })
                                        .disabled(move || !c_dis.get().connected)
                                        .hover(|s| s.bg(ui::c(ui::SURFACE)))
                                        .on_press(move || do_verbose(&sc, c_on))
                                        .child(text(move || format!("详细日志：{}",
                                            if c_lbl.get().verbose { "开" } else { "关" }))
                                            .text_size(px(13.0)).text_color(ui::c(ui::TEXT)))
                                })
                                .child(ui::button("清空", || true, {
                                    let sc = s.clone(); let ll = l;
                                    move || sc.clear_logs(ll)
                                }))
                        )
                        // 日志列表单独 dynamic：logs 变化只重建列表本身。
                        // 若 each 直接放在外层，追加日志会重建整张卡片，命令框输入框
                        // 随之被销毁重建，表现为回车发送后焦点丢失。
                        .child(dynamic({
                            let ll = l; let lls = ls;
                            move || {
                                scroll().flex_1()
                                    .bg(ui::c(ui::INPUT)).rounded(px(8.0)).p(px(8.0))
                                    .element_ref(&lls)
                                    .child(each(
                                        ll,
                                        |entry: &LogEntry| entry.0,
                                        |item: ReadSignal<LogEntry>, _| {
                                            let (_, t, cls) = item.get();
                                            text(t).text_size(px(12.0)).line_height(px(18.0))
                                                .font_family("Consolas, monospace")
                                                .text_color(ui::c(parse_hex(cls.color())))
                                        },
                                    ))
                                    .into_element()
                            }
                        }))
                        // 命令框：回车发送，↑↓ 翻历史
                        .child({
                            let ii = i; let hh = hist; let hi = hidx;
                            let sub = submit.clone();
                            view().flex_row().flex_none().gap(px(8.0))
                                .child(
                                    // NSH Gallery field 规范：face=background、edge=input(1px)、
                                    // focus=primary 3px halo ring 且底色不变（field.focus.face=none）。
                                    nsh_core::element::input()
                                        .flex_1().h(px(28.0)).px(px(10.0))
                                        .bg(ui::c(ui::PAGE))
                                        .border_1().border_color(ui::c(ui::LINE))
                                        .rounded(px(8.0)).text_size(px(12.0))
                                        .text_color(ui::c(ui::TEXT))
                                        .focus(|s| s.ring(px(3.0)).ring_color(ui::c(ui::ACCENT)))
                                        .placeholder("输入 debug 解锁后发送命令，↑↓ 翻历史")
                                        .element_ref(&cmd_ref)
                                        .value(move || ii.get())
                                        .on_change(move |v: &str| ii.set(v.to_string()))
                                        .on_submit({
                                            let sub = sub.clone();
                                            let rf = cmd_ref;
                                            move |v: &str| {
                                                sub(v.to_string());
                                                // 提交会清空受控 value，显式把焦点要回来。
                                                rf.focus();
                                            }
                                        })
                                        .on_key_press(move |key: &str| {
                                            if key == "ArrowUp" || key == "Up" {
                                                history_move(hh, hi, ii, -1);
                                            } else if key == "ArrowDown" || key == "Down" {
                                                history_move(hh, hi, ii, 1);
                                            }
                                        })
                                )
                                .child(ui::button("发送", || true, {
                                    let sub = submit;
                                    move || sub(ii.get())
                                }))
                        })
                        .into_element()
                }
            }))
            )) // 闭合 scroll 的 .child( + 外层 .child(
            // 键位提示已改用 nsh_base::tooltip 锚定到每行的 ? 上，无全屏遮罩、无多余文案。
            // 功能/取值下拉改用 nsh_base::select 组件（见表格行内），浮层定位、
            // 键盘导航、搜索、点外面关闭均由组件负责，不再手搓 overlay。
            // ===== 手册覆盖层：左侧 TOC + 右侧正文，点目录跳转 + 滚动高亮 =====
            .child(dynamic({
                let hs = help_scroll;
                let hr = help_reset.clone();
                let hj = help_jump.clone();
                let body_md = include_str!("../../pocket-master-custom-control/USAGE.md");
                let secs: std::sync::Arc<Vec<Section>> =
                    std::sync::Arc::new(build_sections(body_md));
                move || {
                    if !show_help.get() { hr.set(false); return view().into_element(); }
                    // 只在“这次打开”的第一帧重置高亮；新构建的 scroll 本身就在顶部，
                    // 不必再 scroll_to(0)。原来每次重建都 set(0)+scroll_to(0)，点 TOC
                    // 改高亮时会把正文拉回顶部再滚回去，这就是跳转闪动的来源。
                    if !hr.get() {
                        hr.set(true);
                        active_section.set(0);
                    }

                    let toc_items: Vec<_> = secs.iter().enumerate().map(|(idx, sec)| {
                        let a = active_section;
                        let h = hs;
                        let y = sec.y.clone();
                        let hj_btn = hj.clone();
                        ui::toc_button(sec.title.clone(), a, idx, move || {
                            a.set(idx);
                            // 滚动动画期间锁住高亮，途经章节不依次闪过。
                            hj_btn.set(Some(idx));
                            let hj_done = hj_btn.clone();
                            set_timeout(Duration::from_millis(450), move || hj_done.set(None));
                            let off = y.lock().map(|v| *v).unwrap_or(0.0);
                            // h2 锚点记录的是含 14px 上 padding 的外层 view 顶部；
                            // 再减 16 会把上一节末行露出来，直接滚到锚点即可。
                            h.scroll_to(Point::new(px(0.0), px(off.max(0.0))), true);
                        })
                    }).collect();

                    let anchors: Vec<std::sync::Arc<std::sync::Mutex<f32>>> =
                        secs.iter().map(|s| s.y.clone()).collect();
                    let a_scroll = active_section;
                    let body_anchors = anchors.clone();
                    let hj_scroll = hj.clone();
                    let hs_close = show_help;
                    // 遮罩单独一层：点遮罩才关闭。若把 on_press 挂在 overlay 根上，
                    // 卡片内任何点击都会冒泡到根，导致点正文/滚动条就关掉手册。
                    overlay().inset_0()
                        .items_center().justify_center()
                        .child(view().absolute().inset_0().bg(ui::mask())
                            .on_press(move |_: &PressEvent| hs_close.set(false)))
                        .child(ui::card().w(px(860.0)).h(px(520.0)).p(px(18.0)).gap(px(14.0))
                            .child(
                                view().flex_row().flex_none().items_center()
                                    .child(text("Pocket Master Custom Control · 用户手册")
                                        .text_size(px(16.0)).flex_1())
                                    .child(ui::button("关闭", || true, {
                                        let sh = show_help; move || { sh.set(false); }
                                    }))
                            )
                            .child(view().flex_row().flex_1().gap(px(14.0))
                                .child(
                                    scroll().w(px(190.0)).flex_none()
                                        .bg(ui::c(ui::INPUT)).rounded(px(8.0)).p(px(8.0))
                                        .child(view().flex_col().gap(px(4.0)).children(toc_items))
                                )
                                .child(
                                    scroll().flex_1()
                                        .bg(ui::c(ui::INPUT)).rounded(px(8.0)).p(px(16.0))
                                        .element_ref(&hs)
                                        .on_scroll(move |e: &ScrollEvent| {
                                            // 程序化跳转期间只显示目标章节，不随动画逐帧改高亮。
                                            if let Some(target) = hj_scroll.get() {
                                                if a_scroll.get_untracked() != target { a_scroll.set(target); }
                                                return;
                                            }
                                            // 判定线取视口顶部下方 1/6，最后越过它的章节为当前。
                                            let line = (e.size.height.0 / 6.0).max(60.0);
                                            let mut active = 0usize;
                                            for (i, y_ref) in body_anchors.iter().enumerate() {
                                                let y = y_ref.lock().map(|v| *v).unwrap_or(0.0);
                                                if y - e.offset.y.0 <= line { active = i; }
                                            }
                                            // 滚到底时强制高亮末节：末节标题下方内容不足一屏，
                                            // 标题永远到不了判定线，否则最后一节永远不会激活。
                                            let at_bottom = e.offset.y.0 + e.size.height.0
                                                >= e.content_size.height.0 - 4.0;
                                            if at_bottom {
                                                active = body_anchors.len().saturating_sub(1);
                                            }
                                            // 只有真的换了章节才通知，避免滚动动画中重复 set
                                            // 让 TOC 按钮反复重绘。
                                            if a_scroll.get_untracked() != active {
                                                a_scroll.set(active);
                                            }
                                        })
                                        .child(render_markdown(body_md, &anchors))
                                ))
                        )
                        .into_element()
                }
            }))
            // ===== 确认覆盖层 =====
            .child(dynamic({
                let sess = session.clone();
                move || {
                    let c = confirm.get();
                    if c.is_none() { return view().into_element(); }
                    let (title, message, ok_text, kind) = c.unwrap();
                    let (t, m, o, k) = (title.clone(), message.clone(), ok_text.clone(), kind);
                    let sc = sess.clone();
                    overlay().inset_0().bg(ui::mask())
                        .items_center().justify_center()
                        .child(ui::card().w(px(420.0)).p(px(20.0)).gap(px(16.0))
                            .child(text(t).text_size(px(15.0)))
                            .child(text(m).text_size(px(13.0)).line_height(px(19.0)))
                            .child(view().flex_row().justify_end().gap(px(10.0))
                                .child(ui::button("取消", || true, {
                                    let cf = confirm; move || { cf.set(None); }
                                }))
                                .child(ui::danger_button(Box::leak(o.into_boxed_str()), || true, {
                                    let cf = confirm; let s = sc.clone(); let kk = keys;
                                    move || {
                                        cf.set(None);
                                        match k {
                                            ConfirmKind::Reset => do_reset(&s, kk, baseline),
                                            ConfirmKind::Forget => do_forget(&s),
                                        }
                                    }
                                }))))
                        .into_element()
                }
            }))
            // ===== 上手引导覆盖层：四步（连接/读取/保存/手册），进度+上一步/下一步/跳过/完成 =====
            // 只用单个锚定到目标按钮下方的卡片浮层。绝不铺全屏 overlay 遮罩：
            // overlay 是平台原生浮层，pointer_events 对它无效，全屏遮罩会吞掉主界面所有点击
            // （下拉打不开、按钮点不动）。卡片只占目标附近一小块，不遮挡按键表/下拉。
            .child(dynamic({
                let gs = guide_step;
                let refs = guide_refs;
                move || {
                    let step = gs.get();
                    if step < 0 { return view().into_element(); }
                    let idx = (step as usize).min(GUIDE_STEPS.len() - 1);
                    let (title, desc) = GUIDE_STEPS[idx];
                    let is_last = idx == GUIDE_STEPS.len() - 1;

                    let prev_step = gs; let next_step = gs;
                    let skip_step = gs; let sh_help = show_help;

                    // 外层全屏遮罩挡住下方控件（对齐 web 的 guide 遮罩），
                    // 内层锚定卡片仍用 anchor(&ref) 定位到目标按钮下方。
                    let target_ref = refs[idx];
                    overlay().inset_0().bg(ui::mask())
                        .child(overlay()
                        .anchor(&target_ref)
                        .placement(Placement::Bottom)
                        .align(Align::End)
                        .child(ui::card().w(px(320.0)).p(px(16.0)).gap(px(12.0))
                            .border_2().border_color(ui::c(ui::ACCENT))
                            .child(view().flex_row().flex_none().items_center()
                                .child(text(format!("{} / {}", idx + 1, GUIDE_STEPS.len()))
                                    .text_size(px(12.0)).text_color(ui::c(ui::MUTED)).flex_1())
                                .child(ui::button("跳过", || true, move || {
                                    guide_done_set();
                                    skip_step.set(-1);
                                })))
                            .child(text(title).text_size(px(15.0)).text_color(ui::c(ui::TEXT)))
                            .child(text(desc).text_size(px(12.0)).line_height(px(19.0))
                                .text_color(ui::c(ui::MUTED)))
                            .child(view().flex_row().flex_none().justify_end().gap(px(10.0))
                                .child(ui::button("上一步", move || idx > 0, move || {
                                    prev_step.update(|v| *v = (*v - 1).max(0));
                                }))
                                .child(ui::primary_button(
                                    if is_last { "完成" } else { "下一步" }, || true, move || {
                                        if is_last {
                                            guide_done_set();
                                            next_step.set(-1);
                                            sh_help.set(true);
                                        } else {
                                            next_step.update(|v| *v = (*v + 1).min(GUIDE_STEPS.len() as i32 - 1));
                                        }
                                    }))
                            ))
                        )
                        .into_element()
                }
            }))
    };

    app_window().id("main").content(content)
}
