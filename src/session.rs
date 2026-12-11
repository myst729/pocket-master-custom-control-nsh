//! 会话层：串口收发 + 请求/响应配对 + 心跳 + 自动连接。
//! 从 Avalonia 版 Session.cs 移植。
//!
//! NSH 约束：signal 只能在引擎线程读写。因此后台串口线程只写普通
//! `Arc<Mutex<Shared>>`，由引擎线程的定时器把状态同步到 signal。

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nsh_core::prelude::Signal;
use serde_json::Value;
use serialport::{FlowControl, SerialPort, SerialPortInfo, SerialPortType};

use crate::protocol::*;

/// UI 传给后台线程的命令。
pub enum Command {
    /// 请求：JSON 行、是否回显日志、回复通道。
    Request {
        line: String,
        cmd: String,
        quiet: bool,
        reply: Sender<Option<Value>>,
    },
    /// 主动断开（进入暂停态：不再占用端口，等待手动重连或重新插拔）。
    Disconnect,
    /// 从暂停态恢复查找。
    Reconnect,
}

/// 日志环形缓冲上限（对齐 Web 版 MAX_LOG_LINES）。
pub const MAX_LOG_LINES: usize = 300;

/// 会话状态快照，供 UI 读取。
#[derive(Clone, Debug, PartialEq)]
pub struct SessionView {
    pub connected: bool,
    /// 暂停态：主动断开或休眠后不再扫描，按钮显示“连接设备”且可点击。
    pub paused: bool,
    pub status_color: String,
    pub status_text: String,
    pub verbose: bool,
}

impl Default for SessionView {
    fn default() -> Self {
        Self {
            connected: false,
            paused: false,
            status_color: "#9a9ea5".into(),
            status_text: "正在查找设备…".into(),
            verbose: false,
        }
    }
}

/// 一条带序号的日志（序号供 UI 的 each 做 key，保证唯一）。
pub type LogEntry = (u64, String, LogClass);

/// 后台线程与引擎线程之间的共享状态（普通互斥锁，跨线程安全）。
#[derive(Default)]
struct Shared {
    view: SessionView,
    logs: Vec<LogEntry>,
    log_seq: u64,
}

/// Session 句柄：UI 侧持有，发命令、读枚举端口。
#[derive(Clone)]
pub struct Session {
    shared: Arc<Mutex<Shared>>,
    cmd_tx: Sender<Command>,
}

impl Session {
    /// 创建会话并启动后台线程（负责自动连接与串口收发）。
    pub fn new() -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let sh = Arc::clone(&shared);
        std::thread::spawn(move || session_thread(cmd_rx, sh));
        Self { shared, cmd_tx }
    }

    /// 引擎线程调用：把后台状态同步到响应式 signal。
    /// 日志按序号增量追加并裁剪到 MAX_LOG_LINES 行（对齐 Web 版环形缓冲）。
    pub fn sync(&self, view: Signal<SessionView>, logs: Signal<Vec<LogEntry>>) {
        let sh = self.shared.lock().unwrap();
        if sh.view != view.get() {
            view.set(sh.view.clone());
        }
        let cur = logs.get();
        // 判断要不要更新，必须比较 UI 现有 signal 与后台缓冲；
        // 之前错拿合并后的 next 去比，而 next 本来就等于后台，条件永远为 false，
        // 导致后台日志从来进不了 UI（日志区一片空白）。
        if cur.len() != sh.logs.len() || cur.last().map(|e| e.0) != sh.logs.last().map(|e| e.0) {
            let last_seq = cur.last().map(|e| e.0).unwrap_or(0);
            let mut next = cur;
            next.extend(sh.logs.iter().filter(|e| e.0 > last_seq).cloned());
            if next.len() > MAX_LOG_LINES {
                let drop = next.len() - MAX_LOG_LINES;
                next.drain(..drop);
            }
            logs.set(next);
        }
    }

    /// 清空日志：同时清后台缓冲与 UI signal（对齐 Web 版“清空”）。
    pub fn clear_logs(&self, logs: Signal<Vec<LogEntry>>) {
        self.shared.lock().unwrap().logs.clear();
        logs.set(Vec::new());
    }

    /// 同步请求（供后台线程里调用）。UI 侧请用 `blocking()` 包住再 await。
    pub fn request_blocking(&self, line: String, cmd: String, quiet: bool) -> Option<Value> {
        let (tx, rx) = mpsc::channel();
        if self
            .cmd_tx
            .send(Command::Request { line, cmd, quiet, reply: tx })
            .is_err()
        {
            return None;
        }
        rx.recv_timeout(Duration::from_millis(1500)).ok().flatten()
    }

    pub fn disconnect(&self) {
        let _ = self.cmd_tx.send(Command::Disconnect);
    }

    /// 从暂停态恢复查找（对齐 Web 版“连接设备”按钮在暂停态的行为）。
    pub fn reconnect(&self) {
        let _ = self.cmd_tx.send(Command::Reconnect);
    }

    pub fn is_connected(&self) -> bool {
        self.shared.lock().unwrap().view.connected
    }

    /// 更新后台权威状态里的 verbose 标志（verbose 只改运行时，不写 NVS）。
    /// 必须同步更新这里，否则 sync() 每 80ms 会用旧的 sh.view 覆盖 UI signal，
    /// 表现为“详细日志按钮打开又变回关闭 / 关不掉”。
    pub fn set_verbose(&self, on: bool) {
        self.shared.lock().unwrap().view.verbose = on;
    }

    /// 上位机本地日志（如 debug 提示），也进统一日志流。
    pub fn push_log(&self, text: String, cls: LogClass) {
        emit(&self.shared, text, cls);
    }
}

/// 枚举目标设备端口（VID 匹配 CH343P 或 ESP32-C3），返回端口名与显示名。
pub fn list_ports() -> Vec<(String, String)> {
    let ports = match serialport::available_ports() {
        Ok(p) => p,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    for SerialPortInfo { port_name, port_type } in ports {
        match port_type {
            SerialPortType::UsbPort(info) if info.vid == VID_WCH || info.vid == VID_ESPRESSIF => {
                let name = info.product.unwrap_or_else(|| port_name.clone());
                out.push((port_name, name));
            }
            _ => {}
        }
    }
    out
}

// ---- 共享状态写入（任意线程） ----

fn emit(sh: &Arc<Mutex<Shared>>, text: String, cls: LogClass) {
    let mut g = sh.lock().unwrap();
    g.log_seq += 1;
    let seq = g.log_seq;
    g.logs.push((seq, text, cls));
    if g.logs.len() > MAX_LOG_LINES {
        g.logs.remove(0);
    }
}

fn set_status(sh: &Arc<Mutex<Shared>>, color: &str, text: &str) {
    let mut g = sh.lock().unwrap();
    g.view.status_color = color.into();
    g.view.status_text = text.into();
}

fn set_connected(sh: &Arc<Mutex<Shared>>, on: bool) {
    sh.lock().unwrap().view.connected = on;
}

/// 后台会话线程：自动扫描端口 → 连接 → 读循环 + 心跳 + 请求配对。
fn session_thread(rx: Receiver<Command>, sh: Arc<Mutex<Shared>>) {
    let mut port: Option<Box<dyn SerialPort>> = None;
    let mut pending: Option<(String, bool, Sender<Option<Value>>, Instant)> = None;
    let mut reader = LineReader::default();
    let mut manual_disconnect = false;
    let mut last_scan = Instant::now() - Duration::from_secs(10); // 立即首次扫描
    let mut last_heartbeat = Instant::now();
    let mut heart_fails = 0u32;

    loop {
        // 非阻塞处理 UI 命令。
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                Command::Disconnect => {
                    manual_disconnect = true;
                    port.take();
                    set_connected(&sh, false);
                    {
                        let mut g = sh.lock().unwrap();
                        g.view.paused = true;
                        g.view.verbose = false;
                    }
                    set_status(&sh, "#9a9ea5", "连接已断开");
                    emit(&sh, "已断开设备，串口已释放".into(), LogClass::Info);
                }
                Command::Reconnect => {
                    manual_disconnect = false;
                    last_scan = Instant::now() - Duration::from_secs(10); // 立即重扫
                    {
                        let mut g = sh.lock().unwrap();
                        g.view.paused = false;
                    }
                    set_status(&sh, "#ffb547", "正在查找设备…");
                    emit(&sh, "正在重新连接设备…".into(), LogClass::Info);
                }
                Command::Request { line, cmd, quiet, reply } => {
                    if let Some(p) = port.as_mut() {
                        let bytes = format!("{}\n", line).into_bytes();
                        match p.write_all(&bytes) {
                            Ok(_) => {
                                if !quiet {
                                    emit(&sh, format!("→ {}", cmd), LogClass::Info);
                                }
                                // 覆盖旧 pending（协议层单请求）。
                                pending = Some((cmd.clone(), quiet, reply, Instant::now()));
                            }
                            Err(e) => {
                                emit(&sh, format!("写入失败：{}", e), LogClass::Err);
                                let _ = reply.send(None);
                            }
                        }
                    } else {
                        let _ = reply.send(None);
                    }
                }
            }
        }

        // 未连接且非手动断开：每 1.2s 扫描一次端口。
        if port.is_none() && !manual_disconnect && last_scan.elapsed() >= Duration::from_millis(1200) {
            last_scan = Instant::now();
            let found = list_ports().into_iter().next();
            if let Some((name, display)) = found {
                emit(&sh, format!("发现设备：{} ({})", display, name), LogClass::Info);
                set_status(&sh, "#ffb547", "正在连接设备…");
                match connect_port(&name) {
                    Ok(mut p) => {
                        emit(&sh, "已打开设备串口".into(), LogClass::Info);
                        // ping 探测（quiet），最多 2 次，间隔 250ms。
                        let mut ok = false;
                        for i in 0..2 {
                            let line = "{\"cmd\":\"ping\"}".to_string();
                            if p.write_all(format!("{}\n", line).as_bytes()).is_ok() {
                                if let Some(res) = read_response(&mut p, &mut reader, 1500) {
                                    if is_target(&res) {
                                        let verbose = res.get("verbose").and_then(|v| v.as_bool()).unwrap_or(false);
                                        // 对齐网页版 / Avalonia：校验通过后一条「已连接 <端口> · 已校验设备标识 <产品>」。
                                        emit(
                                            &sh,
                                            format!("已连接 {} · 已校验设备标识 {}", name, PRODUCT_ID),
                                            LogClass::Info,
                                        );
                                        {
                                            let mut g = sh.lock().unwrap();
                                            g.view.verbose = verbose;
                                        }
                                        ok = true;
                                        break;
                                    }
                                }
                            }
                            if i == 0 { std::thread::sleep(Duration::from_millis(PING_RETRY_MS)); }
                        }
                        if ok {
                            port = Some(p);
                            set_status(&sh, "#45d49a", "设备已连接");
                            set_connected(&sh, true);
                            {
                                let mut g = sh.lock().unwrap();
                                g.view.paused = false;
                            }
                            last_heartbeat = Instant::now();
                            heart_fails = 0;
                        } else {
                            emit(&sh, "设备未回应正确的 ping，可能不是目标固件".into(), LogClass::Err);
                            set_status(&sh, "#9a9ea5", "未找到设备");
                        }
                    }
                    Err(e) => {
                        emit(&sh, format!("连接失败：{}", e), LogClass::Err);
                        set_status(&sh, "#9a9ea5", "连接失败，重试中…");
                    }
                }
            } else {
                set_status(&sh, "#9a9ea5", "未找到设备");
            }
        }

        // 已连接：读串口数据。
        if let Some(p) = port.as_mut() {
            let mut buf = [0u8; 4096];
            match p.read(&mut buf) {
                Ok(n) if n > 0 => {
                    for line in reader.push(&buf[..n]) {
                        handle_line(&line, &mut pending, &sh);
                    }
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => {
                    emit(&sh, format!("读取错误：{}", e), LogClass::Err);
                    port.take();
                    set_connected(&sh, false);
                    set_status(&sh, "#9a9ea5", "设备已断开，正在重新查找…");
                    manual_disconnect = false;
                }
            }

            // 心跳：每 2s，有 pending 时跳过；超时 1200ms，连续 2 次失败断连。
            if last_heartbeat.elapsed() >= Duration::from_millis(2000) {
                last_heartbeat = Instant::now();
                if pending.is_none() {
                    if let Some(p) = port.as_mut() {
                        let line = "{\"cmd\":\"ping\"}".to_string();
                        if p.write_all(format!("{}\n", line).as_bytes()).is_ok() {
                            if let Some(res) = read_response(p, &mut reader, HEARTBEAT_TIMEOUT_MS) {
                                if is_target(&res) { heart_fails = 0; } else { heart_fails += 1; }
                            } else {
                                heart_fails += 1;
                            }
                        } else {
                            heart_fails += 1;
                        }
                        if heart_fails >= HEARTBEAT_FAILS {
                            emit(&sh, "心跳连续失败，设备已离线".into(), LogClass::Err);
                            port.take();
                            set_connected(&sh, false);
                            set_status(&sh, "#9a9ea5", "设备已离线，正在重新查找…");
                            manual_disconnect = false;
                            heart_fails = 0;
                        }
                    }
                }
            }

            // pending 超时处理。
            if let Some((cmd, quiet, reply, t)) = pending.take() {
                if t.elapsed() >= Duration::from_millis(1500) {
                    if !quiet {
                        emit(&sh, format!("← {} 超时", cmd), LogClass::Err);
                    }
                    let _ = reply.send(None);
                } else {
                    pending = Some((cmd, quiet, reply, t));
                }
            }
        }

        std::thread::sleep(Duration::from_millis(10));
    }
}

/// 打开端口并设置关键时序：DTR 全程低，RTS 高 → 80ms → 低。
fn connect_port(name: &str) -> serialport::Result<Box<dyn SerialPort>> {
    let mut p = serialport::new(name, BAUD)
        .timeout(Duration::from_millis(30))
        .flow_control(FlowControl::None)
        .dtr_on_open(false)
        .open()?;
    std::thread::sleep(Duration::from_millis(250));
    let _ = p.write_request_to_send(true);
    std::thread::sleep(Duration::from_millis(80));
    let _ = p.write_request_to_send(false);
    Ok(p)
}

/// 同步读取一条协议响应（用于探测与心跳），在超时前轮询。
fn read_response(p: &mut Box<dyn SerialPort>, reader: &mut LineReader, timeout_ms: u64) -> Option<Value> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut buf = [0u8; 4096];
    while Instant::now() < deadline {
        match p.read(&mut buf) {
            Ok(n) if n > 0 => {
                for line in reader.push(&buf[..n]) {
                    if is_response_line(&line) {
                        if let Ok(v) = serde_json::from_str::<Value>(&line) { return Some(v); }
                    }
                }
            }
            Ok(_) => std::thread::sleep(Duration::from_millis(2)),
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => return None,
        }
    }
    None
}

fn is_target(v: &Value) -> bool {
    v.get("ok").and_then(|o| o.as_bool()).unwrap_or(false)
        && v.get("product").and_then(|p| p.as_str()) == Some(PRODUCT_ID)
}

/// 处理一行：协议响应回给 pending，其它行走日志。
fn handle_line(
    line: &str,
    pending: &mut Option<(String, bool, Sender<Option<Value>>, Instant)>,
    sh: &Arc<Mutex<Shared>>,
) {
    let is_resp = is_response_line(line);
    let value = if is_resp { serde_json::from_str::<Value>(line).ok() } else { None };

    if is_resp && pending.is_some() {
        let (cmd, quiet, reply, _) = pending.take().unwrap();
        if !quiet {
            // help 解析：取 text 字段打印成多行；其余原样。
            if cmd == "help" {
                if let Some(text) = value.as_ref().and_then(|v| v.get("text")).and_then(|t| t.as_str()) {
                    emit(sh, format!("← {}", cmd), LogClass::Rx);
                    emit(sh, text.to_string(), LogClass::Rx);
                } else {
                    emit(sh, line.to_string(), LogClass::Rx);
                }
            } else {
                emit(sh, line.to_string(), LogClass::Rx);
            }
        }
        let _ = reply.send(value);
    } else {
        emit(sh, line.to_string(), LogClass::classify(line));
    }
}
