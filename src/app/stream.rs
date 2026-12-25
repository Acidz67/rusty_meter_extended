//! OBS overlay page and WebSocket on 127.0.0.1.
//!
//! One port serves the overlay page (`/`), its font (`/font.ttf`) and the
//! WebSocket (`/ws`). The socket pushes the live state as JSON and accepts
//! `set_mode`, `set_range` and `set_rate`, which take the same path as the
//! buttons in the window.

use std::sync::{Arc, RwLock, mpsc};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};
use tokio::time::{MissedTickBehavior, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};

use crate::agent_proto::{self, LineResponse};
use crate::helpers::is_meter_overload;
use crate::multimeter::MeterMode;

use super::agent::{self, CommandOrigin, Pending, Published, ShutdownOnDrop};
use super::{ConnectionState, MyApp};

const OVERLAY_HTML: &str = include_str!("../../assets/obs_overlay.html");
const PORT_LINE: &str = "const DEFAULT_PORT = 9750;";
const FONT: &[u8] = include_bytes!("../../assets/fonts/B612Mono-Bold.ttf");
const ALLOWED_OPS: [&str; 3] = ["set_mode", "set_range", "set_rate"];
/// At most about 30 state messages per second and client.
const PUSH_INTERVAL: Duration = Duration::from_millis(33);
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HEAD: usize = 16 * 1024;
const MAX_MESSAGE: usize = 64 * 1024;

type State = Arc<str>;

#[derive(Default)]
pub(super) enum StreamServer {
    #[default]
    Idle,
    /// The port that could not be opened. Not retried until it changes.
    Failed { port: u16 },
    /// Dropping `state` closes every client; dropping `_shutdown` the listener.
    Active {
        port: u16,
        state: watch::Sender<State>,
        ready: Option<oneshot::Receiver<Result<(), String>>>,
        _shutdown: ShutdownOnDrop,
    },
}

impl StreamServer {
    fn port(&self) -> Option<u16> {
        match self {
            Self::Idle => None,
            Self::Failed { port } | Self::Active { port, .. } => Some(*port),
        }
    }
}

impl MyApp {
    pub(super) fn poll_stream(&mut self) {
        let want = self.stream_listen.then_some(self.stream_port);
        if self.stream_server.port() != want {
            self.stream_server = StreamServer::Idle;
            self.stream_error = None;
            if let Some(port) = want {
                self.start_stream_server(port);
            }
        }
        self.poll_stream_bind();
        if let StreamServer::Active { state, .. } = &self.stream_server {
            let next = self.stream_state().to_string();
            state.send_if_modified(|current| {
                let changed = **current != *next;
                if changed {
                    *current = next.into();
                }
                changed
            });
        }
    }

    fn poll_stream_bind(&mut self) {
        let StreamServer::Active { port, ready, .. } = &mut self.stream_server else {
            return;
        };
        let port = *port;
        let Some(result) = ready.as_mut().map(|rx| rx.try_recv()) else {
            return;
        };
        let error = match result {
            Err(oneshot::error::TryRecvError::Empty) => return,
            Ok(Ok(())) => {
                *ready = None;
                return;
            }
            Ok(Err(err)) => err,
            Err(oneshot::error::TryRecvError::Closed) => "the server stopped".to_owned(),
        };
        self.stream_error = Some(error);
        self.stream_server = StreamServer::Failed { port };
    }

    fn start_stream_server(&mut self, port: u16) {
        let (Some(published), Some(cmd_tx)) =
            (self.agent_published.clone(), self.agent_cmd_tx.clone())
        else {
            return;
        };
        let (state, state_rx) = watch::channel(State::from(self.stream_state().to_string()));
        let (ready_tx, ready_rx) = oneshot::channel();
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            let listener = match TcpListener::bind(("127.0.0.1", port)).await {
                Ok(listener) => listener,
                Err(err) => {
                    let _ = ready_tx.send(Err(format!("Could not open port {port}: {err}")));
                    return;
                }
            };
            let _ = ready_tx.send(Ok(()));
            let shared = Shared {
                port,
                state: state_rx,
                published,
                cmd_tx,
            };
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    accepted = listener.accept() => match accepted {
                        Ok((socket, _)) => {
                            tokio::spawn(serve_connection(socket, shared.clone()));
                        }
                        Err(err) => {
                            log::warn!("stream accept failed: {err}");
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                    },
                }
            }
        });
        self.stream_server = StreamServer::Active {
            port,
            state,
            ready: Some(ready_rx),
            _shutdown: ShutdownOnDrop::new(shutdown_tx),
        };
    }

    /// The `state` message. Documented for client authors in `docs/stream.md`.
    fn stream_state(&self) -> Value {
        let connected = self.connection_state == ConnectionState::Connected;
        let is_dmm = connected && !self.scpi_is_psu;
        let writable = is_dmm && !self.is_read_only();
        let channels = if connected {
            self.stream_channels()
        } else {
            Vec::new()
        };
        let modes: Vec<Value> = MeterMode::ALL
            .into_iter()
            .filter(|mode| is_dmm && self.mode_visible_in_ui(*mode))
            .map(|mode| json!({ "mode": mode.agent_name(), "label": mode.button_label() }))
            .collect();
        let ranges: Vec<&str> = match &self.rangecmd {
            Some(cmd) if writable => (0..cmd.len()).map(|i| cmd.get_opt(i).0).collect(),
            _ => Vec::new(),
        };
        let rates: Vec<&str> = if writable {
            (0..self.ratecmd.len())
                .map(|i| self.ratecmd.get_opt(i).0)
                .collect()
        } else {
            Vec::new()
        };
        let meter = if !connected {
            String::new()
        } else if self.scpi_is_psu {
            self.psu_model.display_name()
        } else {
            self.curr_meter.clone()
        };
        let [r, g, b, _] = self.box_background_color.to_srgba_unmultiplied();
        json!({
            "type": "state",
            "v": 1,
            "connected": connected,
            "meter": meter,
            "read_only": self.is_read_only(),
            "control_enabled": self.stream_control,
            "is_psu": self.scpi_is_psu,
            "mode": if is_dmm { self.metermode.agent_name() } else { "" },
            "mode_label": if is_dmm {
                self.metermode.button_label()
            } else if connected {
                self.psu.run.label()
            } else {
                ""
            },
            "modes": modes,
            "range": if writable { self.range_label() } else { String::new() },
            "auto_range": self.meter_auto_range,
            "ranges": ranges,
            "rate": rates.get(self.curr_rate).copied().unwrap_or_default(),
            "rates": rates,
            "reading": channels.first(),
            "channels": channels,
            "recording": self.recording_active,
            "overlay": {
                "show_mode": self.overlay.show_mode,
                "show_range": self.overlay.show_range,
                "show_graph": self.overlay.show_graph,
                "graph_seconds": self.overlay.graph_seconds,
                "background": format!(
                    "rgba({r},{g},{b},{:.2})",
                    self.overlay.background_opacity.clamp(0.0, 1.0)
                ),
            },
        })
    }

    /// One entry for a meter, volts/amps/watts for a power supply.
    fn stream_channels(&self) -> Vec<Value> {
        if self.scpi_is_psu {
            return [
                (self.psu.meas_v, "V", self.graph_line_color),
                (self.psu.meas_i, "A", self.graph_line_color_secondary),
                (self.psu.meas_p, "W", self.graph_line_color_tertiary),
            ]
            .into_iter()
            .filter(|(value, ..)| value.is_finite())
            .map(|(value, unit, color)| {
                let (text, shown_unit) = crate::psu::format_qty(value, unit);
                channel(&text, &shown_unit, value, false, color)
            })
            .collect();
        }
        if self.curr_meas.is_nan() {
            return Vec::new();
        }
        let (text, unit) = self.display_reading();
        let overload = is_meter_overload(self.curr_meas, self.metermode);
        vec![channel(
            &text,
            &unit,
            self.curr_meas,
            overload,
            self.measurement_font_color,
        )]
    }

    pub(super) fn show_stream_window(&mut self, ctx: &egui::Context) {
        let mut open = self.stream_open;
        egui::Window::new("OBS / Stream Deck")
            .open(&mut open)
            .auto_sized()
            .show(ctx, |ui| self.stream_window_contents(ui));
        self.stream_open = open;
    }

    fn stream_window_contents(&mut self, ui: &mut egui::Ui) {
        // Separators would otherwise stretch the window across the app.
        ui.set_max_width(400.0);
        ui.checkbox(
            &mut self.stream_listen,
            "Serve the OBS overlay and WebSocket on 127.0.0.1",
        )
        .on_hover_text("Only programs on this computer can connect.");
        ui.horizontal(|ui| {
            ui.label("Port:");
            ui.add(egui::DragValue::new(&mut self.stream_port).range(1024..=65535));
        });
        ui.checkbox(
            &mut self.stream_control,
            "Allow mode changes (Stream Deck: mode, range, rate)",
        );
        match &self.stream_server {
            StreamServer::Active {
                state, ready: None, ..
            } => {
                // The listener itself holds one receiver.
                let clients = state.receiver_count().saturating_sub(1);
                ui.label(format!("Running, {clients} connected."));
            }
            StreamServer::Failed { .. } => {
                let text = self.stream_error.as_deref().unwrap_or("Could not start.");
                ui.colored_label(egui::Color32::from_rgb(220, 80, 80), text);
            }
            _ => {}
        }

        ui.separator();
        ui.strong("Add to OBS");
        ui.label("Save the overlay page, then add a Browser source in OBS with");
        ui.label("\"Local file\" ticked and pick that file. 640 x 300 fits well.");
        ui.horizontal(|ui| {
            if ui.button("Save overlay page…").clicked() {
                self.save_overlay_page();
            }
            if ui
                .button("Copy URL")
                .on_hover_text("Also works in OBS, but only if RustyMeter is started before OBS.")
                .clicked()
            {
                ui.ctx()
                    .copy_text(format!("http://127.0.0.1:{}/", self.stream_port));
            }
        });

        ui.separator();
        ui.strong("Overlay");
        ui.checkbox(&mut self.overlay.show_mode, "Mode");
        ui.checkbox(&mut self.overlay.show_range, "Range");
        ui.checkbox(&mut self.overlay.show_graph, "Graph");
        ui.add_enabled(
            self.overlay.show_graph,
            egui::Slider::new(&mut self.overlay.graph_seconds, 5..=300).text("Graph seconds"),
        );
        ui.add(
            egui::Slider::new(&mut self.overlay.background_opacity, 0.0..=1.0)
                .text("Background opacity"),
        );
        ui.label("Colors follow the main window's settings.");
    }

    fn save_overlay_page(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("rustymeter_overlay.html")
            .add_filter("HTML", &["html"])
            .save_file()
        else {
            return;
        };
        if let Err(err) = std::fs::write(&path, overlay_page(self.stream_port)) {
            self.profile_notice = Some(format!("Could not save the overlay page: {err}"));
        }
    }
}

fn channel(text: &str, unit: &str, value: f64, overload: bool, color: egui::Color32) -> Value {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    json!({
        "text": text.trim(),
        "unit": unit,
        "value": (value.is_finite() && !overload).then_some(value),
        "overload": overload,
        "color": format!("#{r:02x}{g:02x}{b:02x}"),
    })
}

/// The saved copy is opened from disk, so it has to carry the port itself.
fn overlay_page(port: u16) -> String {
    OVERLAY_HTML.replace(PORT_LINE, &format!("const DEFAULT_PORT = {port};"))
}

#[derive(Clone)]
struct Shared {
    port: u16,
    state: watch::Receiver<State>,
    published: Arc<RwLock<Published>>,
    cmd_tx: mpsc::Sender<Pending>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    Full,
    ReadOnly,
    Denied,
}

/// Any web page may open a WebSocket to localhost, and the browser names that
/// page in `Origin`. Programs send none. Pages opened from disk (the saved OBS
/// overlay) can watch but not control.
fn origin_access(origin: Option<&str>, port: u16) -> Access {
    match origin {
        None => Access::Full,
        Some(origin) if is_own_host(origin.strip_prefix("http://"), port) => Access::Full,
        // OBS serves its "Local file" sources from http://absolute.
        Some("null" | "file://" | "http://absolute") => Access::ReadOnly,
        Some(_) => Access::Denied,
    }
}

fn is_own_host(host: Option<&str>, port: u16) -> bool {
    host.and_then(|host| host.rsplit_once(':'))
        .is_some_and(|(name, p)| matches!(name, "127.0.0.1" | "localhost") && p.parse() == Ok(port))
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
}

impl Request {
    fn parse(head: &str) -> Option<Self> {
        let mut lines = head.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let method = first.next()?.to_owned();
        let path = first.next()?.split('?').next()?.to_owned();
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
            .collect();
        Some(Self {
            method,
            path,
            headers,
        })
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

async fn read_head(socket: &mut TcpStream) -> std::io::Result<Option<Request>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = socket.read(&mut chunk).await?;
        if n == 0 || buf.len() + n > MAX_HEAD {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    Ok(Request::parse(&String::from_utf8_lossy(&buf)))
}

async fn serve_connection(mut socket: TcpStream, shared: Shared) {
    let _ = socket.set_nodelay(true);
    let Ok(Ok(Some(request))) = timeout(IO_TIMEOUT, read_head(&mut socket)).await else {
        return;
    };
    // A foreign Host means a web page reached us through DNS rebinding.
    if !is_own_host(request.header("host"), shared.port) {
        return respond(socket, "403 Forbidden", "text/plain", b"forbidden").await;
    }
    if request.method != "GET" {
        return respond(socket, "405 Method Not Allowed", "text/plain", b"use GET").await;
    }
    match request.path.as_str() {
        "/" => {
            let page = overlay_page(shared.port);
            respond(
                socket,
                "200 OK",
                "text/html; charset=utf-8",
                page.as_bytes(),
            )
            .await;
        }
        "/font.ttf" => respond(socket, "200 OK", "font/ttf", FONT).await,
        "/ws" => {
            let access = origin_access(request.header("origin"), shared.port);
            if access == Access::Denied {
                return respond(socket, "403 Forbidden", "text/plain", b"origin not allowed").await;
            }
            let Some(key) = request.header("sec-websocket-key") else {
                return respond(
                    socket,
                    "426 Upgrade Required",
                    "text/plain",
                    b"this address is a WebSocket",
                )
                .await;
            };
            let reply = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
                derive_accept_key(key.as_bytes())
            );
            if socket.write_all(reply.as_bytes()).await.is_err() {
                return;
            }
            let config = WebSocketConfig::default()
                .max_message_size(Some(MAX_MESSAGE))
                .max_frame_size(Some(MAX_MESSAGE));
            let ws = WebSocketStream::from_raw_socket(socket, Role::Server, Some(config)).await;
            serve_websocket(ws, shared, access).await;
        }
        _ => respond(socket, "404 Not Found", "text/plain", b"not found").await,
    }
}

async fn respond(mut socket: TcpStream, status: &str, content_type: &str, body: &[u8]) {
    // The overlay saved to disk loads the font from here, hence the CORS header.
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = timeout(IO_TIMEOUT, async {
        socket.write_all(head.as_bytes()).await?;
        socket.write_all(body).await?;
        socket.shutdown().await
    })
    .await;
}

async fn serve_websocket(mut ws: WebSocketStream<TcpStream>, shared: Shared, access: Access) {
    let mut state = shared.state.clone();
    state.mark_changed();
    let mut tick = tokio::time::interval(PUSH_INTERVAL);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let out = tokio::select! {
            _ = tick.tick() => match state.has_changed() {
                Ok(true) => state.borrow_and_update().to_string(),
                Ok(false) => continue,
                Err(_) => break,
            },
            incoming = ws.next() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    reply_to(&text, &shared, access).await.to_string()
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => continue,
            },
        };
        match timeout(IO_TIMEOUT, ws.send(Message::text(out))).await {
            Ok(Ok(())) => {}
            _ => return,
        }
    }
    let _ = timeout(IO_TIMEOUT, ws.close(None)).await;
}

async fn reply_to(text: &str, shared: &Shared, access: Access) -> Value {
    let response = match agent_proto::parse_request(text) {
        Err(err) => LineResponse::failure(0, err),
        Ok(request) if !ALLOWED_OPS.contains(&request.op.as_str()) => {
            LineResponse::failure(request.id, format!("unknown op '{}'", request.op))
        }
        Ok(request) if access != Access::Full => {
            LineResponse::failure(request.id, "this page can only read")
        }
        Ok(request) => {
            agent::handle_line(
                request,
                &shared.published,
                &shared.cmd_tx,
                CommandOrigin::Stream,
            )
            .await
        }
    };
    let mut value = serde_json::to_value(&response).unwrap_or_else(|_| json!({}));
    value["type"] = "response".into();
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected_app() -> MyApp {
        let mut app = MyApp::default();
        app.ensure_agent_io();
        app.connection_state = ConnectionState::Connected;
        app.curr_meas = 12.345;
        app
    }

    #[test]
    fn only_local_pages_and_programs_get_in() {
        assert_eq!(origin_access(None, 9750), Access::Full);
        assert_eq!(
            origin_access(Some("http://127.0.0.1:9750"), 9750),
            Access::Full
        );
        assert_eq!(origin_access(Some("file://"), 9750), Access::ReadOnly);
        for bad in [
            "https://example.com",
            "http://127.0.0.1:8080",
            "http://127.0.0.1.example.com:9750",
        ] {
            assert_eq!(origin_access(Some(bad), 9750), Access::Denied, "{bad}");
        }
    }

    #[test]
    fn state_matches_the_window() {
        let mut app = connected_app();
        let state = app.stream_state();
        assert_eq!(state["reading"]["text"], "12.3450");
        assert_eq!(state["reading"]["unit"], "VDC");
        assert_eq!(state["mode"], "Vdc");
        assert_eq!(state["range"], "auto");

        app.metermode = MeterMode::Res;
        app.curr_meas = 1e9;
        let state = app.stream_state();
        assert_eq!(state["reading"]["overload"], true);
        assert_eq!(state["reading"]["value"], Value::Null);

        app.connection_state = ConnectionState::Disconnected;
        let state = app.stream_state();
        assert_eq!(state["reading"], Value::Null);
        assert_eq!(state["modes"], json!([]));
    }

    #[test]
    fn saved_page_carries_the_port() {
        assert!(overlay_page(9760).contains("const DEFAULT_PORT = 9760;"));
        assert!(OVERLAY_HTML.contains(PORT_LINE));
    }

    /// Runs the app without a window, over a real socket.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mode_change_needs_the_opt_in_and_is_pushed_back() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut app = connected_app();
        app.stream_listen = true;
        app.stream_port = port;
        let ctx = egui::Context::default();

        let client = async {
            let socket = loop {
                match TcpStream::connect(("127.0.0.1", port)).await {
                    Ok(socket) => break socket,
                    Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
                }
            };
            let url = format!("ws://127.0.0.1:{port}/ws");
            let (mut ws, _) = tokio_tungstenite::client_async(url, socket).await.unwrap();
            let first = next_json(&mut ws, "state").await;
            assert_eq!(first["mode"], "Vdc");

            let ask = r#"{"id":1,"op":"set_mode","mode":"Vac"}"#;
            ws.send(Message::text(ask)).await.unwrap();
            let refused = next_json(&mut ws, "response").await;
            assert_eq!(refused["ok"], false);
            assert!(
                refused["error"]
                    .as_str()
                    .unwrap()
                    .contains("control is off")
            );

            ALLOW.store(true, std::sync::atomic::Ordering::SeqCst);
            loop {
                let state = next_json(&mut ws, "state").await;
                if state["control_enabled"] == true {
                    break;
                }
            }
            ws.send(Message::text(ask)).await.unwrap();
            loop {
                let state = next_json(&mut ws, "state").await;
                if state["mode"] == "Vac" {
                    break;
                }
            }
            ws.send(Message::text(r#"{"id":2,"op":"set_output","on":true}"#))
                .await
                .unwrap();
            assert_eq!(next_json(&mut ws, "response").await["ok"], false);
        };
        static ALLOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let app_loop = async {
            loop {
                app.stream_control = ALLOW.load(std::sync::atomic::Ordering::SeqCst);
                app.poll_agent(&ctx);
                app.poll_stream();
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            result = timeout(Duration::from_secs(10), client) => result.expect("timed out"),
            () = app_loop => {}
        }
        assert_eq!(app.metermode, MeterMode::Vac);
        assert!(!app.agent_control);
    }

    async fn next_json(ws: &mut WebSocketStream<TcpStream>, kind: &str) -> Value {
        loop {
            if let Message::Text(text) = ws.next().await.unwrap().unwrap() {
                let value: Value = serde_json::from_str(&text).unwrap();
                if value["type"] == kind {
                    return value;
                }
            }
        }
    }
}
