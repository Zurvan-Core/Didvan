use std::collections::HashSet;
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::IntoResponse;
use chrono::Utc;
use didvan_shared::{
    AlertEvent, AlertSeverity, HostMetricsSnapshot, StreamLogEntry, SupervisorState,
    WsClientCommand, WsServerEvent, ZurvanMetricsSnapshot,
};
use didvan_zurvan::ZurvanBridge;
use futures_util::{SinkExt, StreamExt};
use sysinfo::{Networks, System};
use tokio::sync::broadcast;
use tracing::{debug, info, warn};

use crate::auth::AuthContext;
use crate::state::AppState;

#[derive(Debug, Clone)]
pub struct EventBus {
    tx: broadcast::Sender<WsServerEvent>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(512)
    }
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity);
        Self { tx }
    }

    pub fn publish(&self, event: WsServerEvent) {
        let _ = self.tx.send(event);
    }

    pub fn publish_alert(&self, severity: AlertSeverity, title: impl Into<String>, message: impl Into<String>) {
        self.publish(WsServerEvent::Alert(AlertEvent {
            timestamp: Utc::now(),
            severity,
            title: title.into(),
            message: message.into(),
        }));
    }

    pub fn subscribe(&self) -> broadcast::Receiver<WsServerEvent> {
        self.tx.subscribe()
    }
}

pub fn spawn_telemetry_tasks(
    events: EventBus,
    zurvan: ZurvanBridge,
    mut log_rx: broadcast::Receiver<StreamLogEntry>,
) {
    let host_bus = events.clone();
    tokio::spawn(async move {
        let mut sys = System::new_all();
        let mut networks = Networks::new_with_refreshed_list();
        let mut interval = tokio::time::interval(Duration::from_secs(1));

        loop {
            interval.tick().await;
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            networks.refresh(true);

            let mut rx_bps: u64 = 0;
            let mut tx_bps: u64 = 0;
            for (_name, net) in &networks {
                rx_bps = rx_bps.saturating_add(net.received());
                tx_bps = tx_bps.saturating_add(net.transmitted());
            }

            let load = System::load_average();
            let open_fds = count_open_fds();
            let cpus = sys.cpus();
            let cpu_brand = cpus
                .first()
                .map_or_else(|| "Unknown CPU".to_owned(), |c| c.brand().trim().to_owned());
            let cpu_logical_cores = cpus.len();
            let cpu_physical_cores = sys
                .physical_core_count()
                .filter(|&count| count > 0)
                .unwrap_or(cpu_logical_cores);
            let cpu_freq_mhz = cpus.first().map_or(0, sysinfo::Cpu::frequency);

            host_bus.publish(WsServerEvent::HostMetrics(HostMetricsSnapshot {
                timestamp: Utc::now(),
                cpu_usage_percent: sys.global_cpu_usage(),
                cpu_brand,
                cpu_physical_cores,
                cpu_logical_cores,
                cpu_freq_mhz,
                cpu_arch: std::env::consts::ARCH.to_owned(),
                memory_used_bytes: sys.used_memory(),
                memory_total_bytes: sys.total_memory(),
                swap_used_bytes: sys.used_swap(),
                swap_total_bytes: sys.total_swap(),
                load_one: load.one,
                load_five: load.five,
                load_fifteen: load.fifteen,
                net_rx_bytes_per_sec: rx_bps,
                net_tx_bytes_per_sec: tx_bps,
                uptime_secs: System::uptime(),
                open_fds,
            }));
        }
    });

    let zurvan_bus = events.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        let mut last_auto_restart: Option<std::time::Instant> = None;
        loop {
            interval.tick().await;
            let mut snap = zurvan.supervisor.snapshot().await;
            if snap.state == SupervisorState::Crashed
                && last_auto_restart
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(10))
            {
                last_auto_restart = Some(std::time::Instant::now());
                warn!(
                    last_error = ?snap.last_error,
                    "zurvan core crashed; attempting automatic restart"
                );
                match zurvan.supervisor.start().await {
                    Ok(restarted) => {
                        info!(pid = ?restarted.pid, "zurvan core auto-restarted after crash");
                        zurvan_bus.publish_alert(
                            AlertSeverity::Warning,
                            "Zurvan Core Auto-Restarted",
                            format!(
                                "Zurvan core exited unexpectedly ({}) and was automatically restarted",
                                snap.last_error.as_deref().unwrap_or("unknown error")
                            ),
                        );
                        snap = restarted;
                    }
                    Err(err) => {
                        warn!(error = %err, "automatic zurvan core restart failed");
                    }
                }
            }
            let health = zurvan.api.health().await.ok();
            let stats = zurvan.api.query_stats(false).await.ok();

            let (total_up, total_down) = stats.map_or((0, 0), |s| {
                s.inbounds.iter().fold((0_u64, 0_u64), |(u, d), item| {
                    (
                        u.saturating_add(item.bytes_up),
                        d.saturating_add(item.bytes_down),
                    )
                })
            });

            zurvan_bus.publish(WsServerEvent::ZurvanMetrics(ZurvanMetricsSnapshot {
                timestamp: Utc::now(),
                supervisor_state: snap.state,
                active_connections: health.as_ref().map_or(0, |h| h.active_connections),
                dynamic_users: health.as_ref().map_or(0, |h| h.dynamic_users),
                generation: health.as_ref().map_or(0, |h| h.generation),
                total_bytes_up: total_up,
                total_bytes_down: total_down,
            }));
        }
    });

    let log_bus = events;
    tokio::spawn(async move {
        loop {
            match log_rx.recv().await {
                Ok(entry) => log_bus.publish(WsServerEvent::Log(entry)),
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

fn count_open_fds() -> u64 {
    std::fs::read_dir("/proc/self/fd")
        .map_or(0, |entries| u64::try_from(entries.count()).unwrap_or(0))
}

pub async fn ws_handler(
    _auth: AuthContext,
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

fn event_topic(event: &WsServerEvent) -> &'static str {
    match event {
        WsServerEvent::HostMetrics(_) => "metrics",
        WsServerEvent::ZurvanMetrics(_) => "zurvan",
        WsServerEvent::Log(_) => "logs",
        WsServerEvent::Alert(_) => "alerts",
        WsServerEvent::Heartbeat { .. } => "heartbeat",
    }
}

async fn handle_socket(socket: WebSocket, state: AppState) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.events.subscribe();
    let mut topics: HashSet<String> = ["metrics", "zurvan", "logs", "alerts", "heartbeat"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut heartbeat = tokio::time::interval(Duration::from_secs(15));

    loop {
        tokio::select! {
            _ = heartbeat.tick() => {
                let hb = WsServerEvent::Heartbeat { timestamp: Utc::now() };
                if let Ok(text) = serde_json::to_string(&hb)
                    && sender.send(Message::Text(text.into())).await.is_err()
                {
                    break;
                }
            }
            ev = rx.recv() => {
                match ev {
                    Ok(event) => {
                        let topic = event_topic(&event);
                        if (topics.contains(topic) || topics.contains("*"))
                            && let Ok(text) = serde_json::to_string(&event)
                            && sender.send(Message::Text(text.into())).await.is_err()
                        {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        debug!(skipped, "websocket telemetry subscriber lagged");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(cmd) = serde_json::from_str::<WsClientCommand>(&text) {
                            match cmd {
                                WsClientCommand::Subscribe { topics: next } => {
                                    topics = next.into_iter().collect();
                                }
                                WsClientCommand::Ping => {
                                    let hb = WsServerEvent::Heartbeat { timestamp: Utc::now() };
                                    if let Ok(resp) = serde_json::to_string(&hb) {
                                        let _ = sender.send(Message::Text(resp.into())).await;
                                    }
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => {}
                }
            }
        }
    }
}
