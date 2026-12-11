//! 协议层：纯数据与纯函数，不碰串口、不碰 UI。
//! 从 Avalonia 版 Protocol.cs / Web 版 protocol.js 移植。

use serde::{Deserialize, Serialize};

pub const BAUD: u32 = 115_200;
pub const PRODUCT_ID: &str = "pocket-master-custom-control";
pub const VID_WCH: u16 = 0x1a86;        // CH343P / CH340（板载 CH343P）
pub const VID_ESPRESSIF: u16 = 0x303a;  // ESP32-C3 原生 USB CDC

pub const DISABLED_CC: i32 = 255; // 禁用：按下不发送 MIDI
pub const CYCLE_VALUE: i32 = 254; // 循环：cc=94 鼓机节奏型
pub const TOGGLE_VALUE: i32 = 255; // 切换：0/127 翻转

pub const HEARTBEAT_TIMEOUT_MS: u64 = 1200;
pub const HEARTBEAT_FAILS: u32 = 2;
pub const PING_RETRY_MS: u64 = 250;

#[derive(Clone, Debug, PartialEq)]
pub struct CbOption {
    pub value: i32,
    pub label: String,
}

impl CbOption {
    pub fn new(value: i32, label: impl Into<String>) -> Self {
        Self { value, label: label.into() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ValueKind {
    Select(Vec<CbOption>),
    Range(i32, i32),
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CcItem {
    pub cc: i32,
    pub name: String,
    pub kind: ValueKind,
}

impl CcItem {
    pub fn label(&self) -> String {
        format!("{} · {}", self.cc, self.name)
    }
}

fn on_off() -> Vec<CbOption> {
    vec![
        CbOption::new(0, "关"),
        CbOption::new(127, "开"),
        CbOption::new(TOGGLE_VALUE, "切换"),
    ]
}

/// 构建功能（CC）下拉表，顺序与固件/网页版一致。
pub fn build_cc_table() -> Vec<CcItem> {
    let mut v = Vec::new();
    macro_rules! push {
        ($cc:expr, $name:expr) => { v.push(CcItem { cc: $cc, name: $name.into(), kind: ValueKind::None }); };
        ($cc:expr, $name:expr, select = $opts:expr) => { v.push(CcItem { cc: $cc, name: $name.into(), kind: ValueKind::Select($opts) }); };
        ($cc:expr, $name:expr, range = $min:expr, $max:expr) => { v.push(CcItem { cc: $cc, name: $name.into(), kind: ValueKind::Range($min, $max) }); };
    }

    let mut preset = Vec::new();
    for i in 1..=50 { preset.push(CbOption::new(i, format!("P{i:02}"))); }
    for i in 1..=50 { preset.push(CbOption::new(i + 50, format!("F{i:02}"))); }
    push!(1, "预设选择", select = preset);
    push!(6, "总音量", range = 0, 100);
    push!(7, "预设音量", range = 0, 100);
    push!(22, "预设组 -");
    push!(23, "预设组 +");
    push!(24, "预设 -");
    push!(25, "预设 +");
    push!(43, "NR 模块开关", select = on_off());
    push!(44, "FX1 模块开关", select = on_off());
    push!(45, "DRV 模块开关", select = on_off());
    push!(46, "AMP 模块开关", select = on_off());
    push!(47, "IR 模块开关", select = on_off());
    push!(48, "EQ 模块开关", select = on_off());
    push!(49, "FX2 模块开关", select = on_off());
    push!(50, "DLY 模块开关", select = on_off());
    push!(51, "RVB 模块开关", select = on_off());
    push!(58, "调音表开关", select = on_off());
    push!(59, "乐句循环器开关", select = on_off());
    push!(60, "乐句循环器录制");
    push!(62, "乐句循环器播放 / 停止", select = vec![
        CbOption::new(0, "停止"), CbOption::new(127, "播放"), CbOption::new(TOGGLE_VALUE, "切换"),
    ]);
    push!(64, "清空乐句");
    push!(65, "乐句循环器录制音量", range = 0, 100);
    push!(66, "乐句循环器播放音量", range = 0, 100);
    push!(67, "乐句循环器位置", select = vec![
        CbOption::new(0, "后置"), CbOption::new(127, "前置"), CbOption::new(TOGGLE_VALUE, "切换"),
    ]);
    push!(92, "鼓机界面开关", select = on_off());
    push!(93, "鼓机播放 / 停止", select = vec![
        CbOption::new(0, "停止"), CbOption::new(127, "播放"), CbOption::new(TOGGLE_VALUE, "切换"),
    ]);

    let rhythms = ["1/4", "2/4", "3/4", "4/4", "5/4", "6/4", "7/4", "6/8", "7/8", "9/8"];
    let mut rhythm_vals: Vec<CbOption> = rhythms.iter().enumerate()
        .map(|(i, s)| CbOption::new(i as i32, *s)).collect();
    rhythm_vals.push(CbOption::new(CYCLE_VALUE, "循环"));
    push!(94, "鼓机节奏型", select = rhythm_vals);
    push!(95, "鼓机音量", range = 0, 100);
    push!(DISABLED_CC, "禁用");
    v
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyConfig {
    pub key: i32,
    pub cc: i32,
    pub value: i32,
    #[serde(default = "default_channel")]
    pub channel: i32,
}

fn default_channel() -> i32 { 1 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogClass { Fw, Err, Cfg, Key, Pwr, Ble, Tx, Rx, Ok, Info }

impl LogClass {
    pub fn classify(line: &str) -> Self {
        if line.contains("[固件]") { return Self::Fw; }
        if line.contains("错误") || line.contains("失败") || line.contains("超时")
            || line.to_lowercase().contains("error")
            || line.to_lowercase().contains("invalid")
            || line.to_lowercase().contains("unknown cmd") { return Self::Err; }
        if line.contains("[存储]") { return Self::Cfg; }
        if line.contains("[按键]") { return Self::Key; }
        if line.contains("[电源]") { return Self::Pwr; }
        if line.contains("[蓝牙]") || line.contains("Connected to:") || line.contains("Found MIDI Service") { return Self::Ble; }
        if line.contains("[串口]") { return Self::Tx; }
        if line.starts_with('{') { return Self::Rx; }
        Self::Info
    }

    pub fn color(self) -> &'static str {
        match self {
            Self::Err => "#ef5b5b",
            Self::Fw  => "#c792ea",
            Self::Cfg => "#ffcb6b",
            Self::Key => "#4dd0e1",
            Self::Pwr => "#ff9e64",
            Self::Ble => "#82d2ff",
            Self::Tx  => "#6fd39b",
            Self::Rx  => "#82d2ff",
            Self::Ok  => "#35c07a",
            Self::Info => "#b8bfca",
        }
    }
}

/// 增量分行器：串口数据可能在任意位置切断，缓存不完整的尾巴。
#[derive(Default)]
pub struct LineReader {
    buf: Vec<u8>,
}

impl LineReader {
    /// 串口数据可能在任意字节处切断，包括 UTF-8 多字节字符的中间。
    /// 必须按原始字节缓存，只在换行（ASCII）处切出完整行再解码；
    /// 若每块先 `from_utf8_lossy`，被切断的汉字会变成菱形乱码。
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(chunk);
        let mut lines = Vec::new();
        while let Some(idx) = self.buf.iter().position(|&b| b == b'\n') {
            let bytes: Vec<u8> = self.buf.drain(..=idx).collect();
            let raw: String = String::from_utf8_lossy(&bytes[..bytes.len() - 1])
                .chars().filter(|c| *c != '\r' && *c != '\0').collect();
            let raw = raw.trim().to_string();
            if !raw.is_empty() { lines.push(raw); }
        }
        lines
    }
}

/// 判断是否是协议响应行。
pub fn is_response_line(line: &str) -> bool {
    line.starts_with('{') && line.contains("\"ok\"")
}

/// 解析 get/reset 返回的 keys 数组（必须 8 项）。
pub fn parse_keys(v: &serde_json::Value) -> Option<Vec<KeyConfig>> {
    let arr = v.get("keys")?.as_array()?;
    let mut result = Vec::new();
    for (i, k) in arr.iter().enumerate() {
        if i >= 8 { return None; }
        let cc = k.get("cc")?.as_i64()? as i32;
        let value = k.get("value")?.as_i64()? as i32;
        let channel = k.get("channel").and_then(|c| c.as_i64()).unwrap_or(1) as i32;
        result.push(KeyConfig { key: (i + 1) as i32, cc, value, channel });
    }
    if result.len() == 8 { Some(result) } else { None }
}
