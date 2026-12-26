use super::snapshot::NetworkInterface;
use super::{join, rate, read};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Clone, Copy, Default)]
pub struct NetworkConfig {
    pub include_loopback: bool,
    pub include_virtual: bool,
}

fn is_virtual(name: &str) -> bool {
    name == "lo"
        || name.starts_with("docker")
        || name.starts_with("br-")
        || name.starts_with("veth")
        || name.starts_with("virbr")
        || name.starts_with("vet")
        || name.starts_with("cni")
        || name.starts_with("flannel")
        || name.starts_with("cali")
        || name.starts_with("tun")
        || name.starts_with("tap")
        || name.starts_with("wg")
        || name.starts_with("tailscale")
}

pub fn parse_net_dev(text: &str, cfg: NetworkConfig) -> Vec<(String, u64, u64)> {
    let mut out = Vec::new();
    for line in text.lines().skip(2) {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || (!cfg.include_loopback && name == "lo") {
            continue;
        }
        if !cfg.include_virtual && is_virtual(name) {
            continue;
        }
        let mut it = rest.split_whitespace();
        let Some(rx) = it.next().and_then(|v| v.parse().ok()) else {
            continue;
        };
        for _ in 0..7 {
            it.next();
        }
        let Some(tx) = it.next().and_then(|v| v.parse().ok()) else {
            continue;
        };
        out.push((name.to_string(), rx, tx));
    }
    out
}

pub struct NetworkCollector {
    pub proc_root: PathBuf,
    pub sys_root: PathBuf,
    pub cfg: NetworkConfig,
    prev: HashMap<String, (u64, u64, Instant)>,
}

impl Default for NetworkCollector {
    fn default() -> Self {
        Self {
            proc_root: PathBuf::from("/proc"),
            sys_root: PathBuf::from("/sys"),
            cfg: NetworkConfig::default(),
            prev: HashMap::new(),
        }
    }
}

impl NetworkCollector {
    pub fn collect(&mut self) -> Vec<NetworkInterface> {
        let text = match read(&join(&self.proc_root, &["net", "dev"])) {
            Some(t) => t,
            None => return Vec::new(),
        };
        let mut out = Vec::new();
        for (name, rx, tx) in parse_net_dev(&text, self.cfg) {
            // Bond slaves: only show the bond master (bond-master file exists).
            if join(&self.sys_root, &["class", "net", &name, "bond-master"]).exists() {
                continue;
            }
            let now = Instant::now();
            let (rx_bps, tx_bps) = match self.prev.get(&name) {
                Some((pr, pt, when)) => (
                    rate(*pr, rx, now.duration_since(*when)),
                    rate(*pt, tx, now.duration_since(*when)),
                ),
                None => (None, None),
            };
            self.prev.insert(name.clone(), (rx, tx, now));
            let base = join(&self.sys_root, &["class", "net", &name]);
            out.push(NetworkInterface {
                name,
                state: read(&base.join("operstate"))
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty()),
                rx_bytes: Some(rx),
                tx_bytes: Some(tx),
                rx_bps,
                tx_bps,
                speed_mbps: read(&base.join("speed"))
                    .and_then(|s| s.trim().parse().ok())
                    .filter(|v: &i64| *v > 0)
                    .map(|v| v as u64),
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = "Inter-|   Receive                                                |  Transmit\n\
        face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo frame compressed multicast\n\
        lo: 1000 10 0 0 0 0 0 0 2000 20 0 0 0 0 0 0\n\
        eth0: 3000 30 0 0 0 0 0 0 4000 40 0 0 0 0 0 0\n\
        docker0: 500 5 0 0 0 0 0 0 600 6 0 0 0 0 0 0\n\
        vethabc: 700 7 0 0 0 0 0 0 800 8 0 0 0 0 0 0\n";

    #[test]
    fn excludes_loopback_and_virtual_by_default() {
        let got = parse_net_dev(FIXTURE, NetworkConfig::default());
        assert_eq!(got, vec![("eth0".to_string(), 3000, 4000)]);
    }

    #[test]
    fn includes_virtual_when_configured() {
        let got = parse_net_dev(
            FIXTURE,
            NetworkConfig {
                include_loopback: true,
                include_virtual: true,
            },
        );
        assert_eq!(got.len(), 4);
    }
}
