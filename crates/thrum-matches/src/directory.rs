//! A port stays reserved from admission until the launcher has reaped its host.
//! The launcher shares these reservations, never the request sockets or rate limits.

use std::{
    collections::HashMap,
    net::{SocketAddr, UdpSocket},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use thrum_transport::Ticket;

use crate::{config::Config, http::Refusal, invite, log::Log};

struct Match {
    code: [u8; 8],
    rule_set: String,
    ticket: Option<Ticket>,
}

#[derive(Default)]
struct Matches {
    by_port: HashMap<u16, Match>,
    by_code: HashMap<[u8; 8], u16>,
}

pub(super) struct Directory {
    pub(super) config: Config,
    pub(super) clock: Arc<dyn Fn() -> Duration + Send + Sync>,
    pub(super) log: Log,
    stop: AtomicBool,
    matches: Mutex<Matches>,
    /// Held by the one create that tries the ports, which nobody else waits for.
    probe: Mutex<()>,
    /// Ports in the range that another program held when they were last tried.
    foreign: AtomicUsize,
}

impl Directory {
    pub(super) fn new(
        config: Config,
        clock: Arc<dyn Fn() -> Duration + Send + Sync>,
        log: Log,
    ) -> Self {
        Self {
            config,
            clock,
            log,
            stop: AtomicBool::new(false),
            matches: Mutex::default(),
            probe: Mutex::default(),
            foreign: AtomicUsize::new(0),
        }
    }

    pub(super) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub(super) fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Try each port no match of ours holds: how many another program does, and the first free one.
    pub(super) fn try_ports(&self) -> Option<u16> {
        let ours: Vec<_> = {
            let matches = self.matches.lock().expect("matches");
            matches.by_port.keys().copied().collect()
        };
        let (mut foreign, mut first) = (0, None);
        for port in self.config.ports.clone() {
            if ours.contains(&port) {
                continue;
            }
            if UdpSocket::bind(SocketAddr::new(self.config.bind_ip, port)).is_ok() {
                first.get_or_insert(port);
            } else {
                foreign += 1;
            }
        }
        self.foreign.store(foreign, Ordering::Relaxed);
        first
    }

    pub(super) fn in_use(&self) -> usize {
        self.matches.lock().expect("matches").by_port.len() + self.foreign.load(Ordering::Relaxed)
    }

    pub(super) fn reserve(&self, rule_set: String) -> Result<(u16, [u8; 8]), Refusal> {
        // One create at a time, so that two never find the same port.
        let _probe = self.probe.lock().expect("port probe");
        let port = self.try_ports();
        let port = port
            .filter(|_| self.in_use() < self.config.matches)
            .ok_or(Refusal::Full)?;
        let mut matches = self.matches.lock().expect("matches");
        let code = invite::unique(|code| matches.by_code.contains_key(code))
            .map_err(|_| Refusal::HostDidNotStart)?;
        matches.by_port.insert(
            port,
            Match {
                rule_set,
                code,
                ticket: None,
            },
        );
        matches.by_code.insert(code, port);
        Ok((port, code))
    }

    pub(super) fn ready(&self, port: u16, ticket: &Ticket) {
        if let Some(host) = self.matches.lock().expect("matches").by_port.get_mut(&port) {
            host.ticket = Some(ticket.clone());
        }
    }

    pub(super) fn release(&self, port: u16) {
        let mut matches = self.matches.lock().expect("matches");
        if let Some(host) = matches.by_port.remove(&port) {
            matches.by_code.remove(&host.code);
        }
    }

    pub(super) fn find(&self, code: &str) -> Option<(String, Ticket)> {
        invite::normalize(code).and_then(|code| {
            let matches = self.matches.lock().expect("matches");
            let host = matches.by_port.get(matches.by_code.get(&code)?)?;
            Some((host.rule_set.clone(), host.ticket.clone()?))
        })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.matches.lock().expect("matches").by_port.is_empty()
    }
}
