use crate::db::Database;
use crate::keys::load_private_key_for_droplet;
use crate::models::{Droplet, DropletStatus, MetricsSample, ProcessInfo};
use crate::ssh;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Clone, Default)]
struct PrevCounters {
    cpu_total: u64,
    cpu_idle: u64,
    net_rx: u64,
    net_tx: u64,
    timestamp_ms: i64,
}

#[derive(Clone, Default)]
pub struct MonitorCollector {
    prev: Arc<Mutex<HashMap<String, PrevCounters>>>,
}

impl MonitorCollector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Collect real Ubuntu guest metrics via a lightweight single SSH call.
    /// Explicitly returns `available: false` (never fake zeros) when VM is stopped or SSH is unavailable.
    pub async fn collect_droplet_sample(&self, db: &Database, droplet: &Droplet) -> MetricsSample {
        let now = Utc::now();
        if droplet.status != DropletStatus::Running {
            return MetricsSample {
                id: None,
                droplet_id: droplet.id.clone(),
                timestamp: now.to_rfc3339(),
                available: false,
                cpu_percent: None,
                mem_used_mb: None,
                mem_total_mb: None,
                disk_used_gb: None,
                disk_total_gb: None,
                net_rx_kbps: None,
                net_tx_kbps: None,
                uptime_secs: None,
                load_1m: None,
                load_5m: None,
                load_15m: None,
                processes: Vec::new(),
                reason: Some(format!("VM is {}", droplet.status.as_str())),
            };
        }

        let key_id = match droplet.ssh_key_id.as_deref() {
            Some(id) => id,
            None => {
                return unavailable_sample(&droplet.id, &now.to_rfc3339(), "No managed SSH key configured for monitoring");
            }
        };

        let kp = match load_private_key_for_droplet(db, key_id) {
            Ok(k) => k,
            Err(e) => {
                return unavailable_sample(&droplet.id, &now.to_rfc3339(), &e.to_string());
            }
        };

        let probe_cmd = concat!(
            "echo '===CPU==='; head -n 1 /proc/stat; ",
            "echo '===MEM==='; grep -E '^(MemTotal|MemAvailable):' /proc/meminfo; ",
            "echo '===DISK==='; df -B1 / | tail -n 1; ",
            "echo '===NET==='; awk 'NR>2 && $1 !~ /lo:/ {rx+=$2; tx+=$10} END {print rx, tx}' /proc/net/dev; ",
            "echo '===UPTIME==='; cat /proc/uptime; ",
            "echo '===LOAD==='; cat /proc/loadavg; ",
            "echo '===PS==='; ps -eo pid,comm,%cpu,%mem --sort=-%cpu --no-headers | head -n 8"
        );

        let out = match ssh::exec_remote(
            &droplet.ssh_host,
            droplet.ssh_port,
            &droplet.ssh_user,
            kp,
            probe_cmd,
            8,
        )
        .await
        {
            Ok(o) if o.exit_code == 0 => o.stdout,
            Ok(o) => {
                return unavailable_sample(
                    &droplet.id,
                    &now.to_rfc3339(),
                    &format!("Guest probe failed (code {})", o.exit_code),
                );
            }
            Err(e) => {
                return unavailable_sample(&droplet.id, &now.to_rfc3339(), &e.to_string());
            }
        };

        let sample = self
            .parse_probe_output(&droplet.id, now.timestamp_millis(), &now.to_rfc3339(), &out)
            .await;

        let _ = db.insert_metrics_sample(&sample);
        sample
    }

    async fn parse_probe_output(
        &self,
        droplet_id: &str,
        now_ms: i64,
        ts: &str,
        raw: &str,
    ) -> MetricsSample {
        let mut section = "";
        let mut cpu_total: u64 = 0;
        let mut cpu_idle: u64 = 0;
        let mut mem_total_kb: Option<u64> = None;
        let mut mem_avail_kb: Option<u64> = None;
        let mut disk_used_gb: Option<f64> = None;
        let mut disk_total_gb: Option<f64> = None;
        let mut net_rx: u64 = 0;
        let mut net_tx: u64 = 0;
        let mut uptime_secs: Option<u64> = None;
        let mut load_1m: Option<f64> = None;
        let mut load_5m: Option<f64> = None;
        let mut load_15m: Option<f64> = None;
        let mut processes = Vec::new();

        for line in raw.lines() {
            let t = line.trim();
            if t.starts_with("===") && t.ends_with("===") {
                section = t;
                continue;
            }
            if t.is_empty() {
                continue;
            }
            match section {
                "===CPU===" => {
                    let nums: Vec<u64> = t
                        .split_whitespace()
                        .skip(1)
                        .filter_map(|v| v.parse().ok())
                        .collect();
                    if nums.len() >= 4 {
                        cpu_total = nums.iter().sum();
                        cpu_idle = nums[3] + nums.get(4).copied().unwrap_or(0);
                    }
                }
                "===MEM===" => {
                    let mut parts = t.split_whitespace();
                    if let (Some(k), Some(v)) = (parts.next(), parts.next()) {
                        if let Ok(kb) = v.parse::<u64>() {
                            if k.starts_with("MemTotal") {
                                mem_total_kb = Some(kb);
                            } else if k.starts_with("MemAvailable") {
                                mem_avail_kb = Some(kb);
                            }
                        }
                    }
                }
                "===DISK===" => {
                    let parts: Vec<&str> = t.split_whitespace().collect();
                    if parts.len() >= 4 {
                        if let (Ok(total), Ok(used)) = (parts[1].parse::<u64>(), parts[2].parse::<u64>()) {
                            disk_total_gb = Some((total as f64 / 1_073_741_824.0 * 100.0).round() / 100.0);
                            disk_used_gb = Some((used as f64 / 1_073_741_824.0 * 100.0).round() / 100.0);
                        }
                    }
                }
                "===NET===" => {
                    let parts: Vec<&str> = t.split_whitespace().collect();
                    if parts.len() >= 2 {
                        net_rx = parts[0].parse().unwrap_or(0);
                        net_tx = parts[1].parse().unwrap_or(0);
                    }
                }
                "===UPTIME===" => {
                    if let Some(first) = t.split_whitespace().next() {
                        if let Ok(sec) = first.parse::<f64>() {
                            uptime_secs = Some(sec as u64);
                        }
                    }
                }
                "===LOAD===" => {
                    let parts: Vec<&str> = t.split_whitespace().collect();
                    if parts.len() >= 3 {
                        load_1m = parts[0].parse().ok();
                        load_5m = parts[1].parse().ok();
                        load_15m = parts[2].parse().ok();
                    }
                }
                "===PS===" => {
                    let parts: Vec<&str> = t.split_whitespace().collect();
                    if parts.len() >= 4 {
                        if let (Ok(pid), Ok(cpu), Ok(mem)) = (
                            parts[0].parse::<u32>(),
                            parts[2].parse::<f64>(),
                            parts[3].parse::<f64>(),
                        ) {
                            processes.push(ProcessInfo {
                                pid,
                                command: parts[1].to_string(),
                                cpu_percent: cpu,
                                mem_percent: mem,
                            });
                        }
                    }
                }
                _ => {}
            }
        }

        let mut prev_map = self.prev.lock().await;
        let (cpu_percent, net_rx_kbps, net_tx_kbps) = if let Some(prev) = prev_map.get(droplet_id) {
            let dt_secs = ((now_ms - prev.timestamp_ms) as f64 / 1000.0).max(0.5);
            let total_d = cpu_total.saturating_sub(prev.cpu_total);
            let idle_d = cpu_idle.saturating_sub(prev.cpu_idle);
            let cpu = if total_d > 0 {
                let busy = total_d.saturating_sub(idle_d) as f64;
                Some(((busy / total_d as f64) * 1000.0).round() / 10.0)
            } else {
                Some(0.0)
            };
            let rx_rate = ((net_rx.saturating_sub(prev.net_rx) as f64 / 1024.0) / dt_secs * 10.0).round() / 10.0;
            let tx_rate = ((net_tx.saturating_sub(prev.net_tx) as f64 / 1024.0) / dt_secs * 10.0).round() / 10.0;
            (cpu, Some(rx_rate), Some(tx_rate))
        } else {
            // First sample has no delta yet — report None rather than fake 0.0
            (None, None, None)
        };

        prev_map.insert(
            droplet_id.to_string(),
            PrevCounters {
                cpu_total,
                cpu_idle,
                net_rx,
                net_tx,
                timestamp_ms: now_ms,
            },
        );

        let mem_total_mb = mem_total_kb.map(|kb| kb / 1024);
        let mem_used_mb = match (mem_total_kb, mem_avail_kb) {
            (Some(t), Some(a)) => Some(t.saturating_sub(a) / 1024),
            _ => None,
        };

        MetricsSample {
            id: None,
            droplet_id: droplet_id.to_string(),
            timestamp: ts.to_string(),
            available: true,
            cpu_percent,
            mem_used_mb,
            mem_total_mb,
            disk_used_gb,
            disk_total_gb,
            net_rx_kbps,
            net_tx_kbps,
            uptime_secs,
            load_1m,
            load_5m,
            load_15m,
            processes,
            reason: None,
        }
    }
}

fn unavailable_sample(droplet_id: &str, ts: &str, reason: &str) -> MetricsSample {
    MetricsSample {
        id: None,
        droplet_id: droplet_id.to_string(),
        timestamp: ts.to_string(),
        available: false,
        cpu_percent: None,
        mem_used_mb: None,
        mem_total_mb: None,
        disk_used_gb: None,
        disk_total_gb: None,
        net_rx_kbps: None,
        net_tx_kbps: None,
        uptime_secs: None,
        load_1m: None,
        load_5m: None,
        load_15m: None,
        processes: Vec::new(),
        reason: Some(reason.to_string()),
    }
}
