//! The match directory and launcher. Players connect to hosts directly.

mod config;
mod directory;
mod http;
mod invite;
mod launcher;
mod log;
mod rates;

pub use config::{Config, ConfigError, ProxyNetwork};

use std::{
    collections::HashMap,
    io,
    net::{IpAddr, Shutdown, TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use directory::Directory;
use http::{Head, Refusal, Reply, Request};
use log::Log;
use rates::Rates;
use serde::Deserialize;
use serde_json::json;

/// Who a limit counts: an IPv4 address, or the network a home or a phone is given, whose machines may take any of
/// 2^64 addresses in it.
fn client(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V4(_) => address,
        IpAddr::V6(address) => IpAddr::V6((u128::from(address) & (u128::MAX << 64)).into()),
    }
}

#[derive(Default)]
struct Admission {
    sockets: HashMap<u64, TcpStream>,
    next: u64,
    by_client: HashMap<IpAddr, usize>,
}

struct Lease<'a> {
    service: &'a Service,
    id: u64,
    client: Option<IpAddr>,
}

impl Lease<'_> {
    fn attribute(&mut self, client: IpAddr) -> Result<(), Refusal> {
        let mut pending = self.service.admission.lock().expect("admission");
        let count = pending.by_client.entry(client).or_default();
        if *count >= self.service.hosts.config.unfinished_per_ip {
            return Err(Refusal::Busy);
        }
        *count += 1;
        self.client = Some(client);
        Ok(())
    }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let mut pending = self.service.admission.lock().expect("admission");
        pending.sockets.remove(&self.id);
        if let Some(client) = self.client {
            let count = pending.by_client.get_mut(&client).expect("leased address");
            *count -= 1;
            if *count == 0 {
                pending.by_client.remove(&client);
            }
        }
    }
}

struct Service {
    hosts: Arc<Directory>,
    admission: Mutex<Admission>,
    creates: Mutex<Rates>,
    misses: Mutex<Rates>,
}

impl Service {
    fn admit(&self, socket: &TcpStream, direct: Option<IpAddr>) -> Result<Lease<'_>, Refusal> {
        let mut pending = self.admission.lock().expect("admission");
        let total = pending.sockets.len();
        if total >= self.hosts.config.unfinished {
            if self.hosts.config.request_logs {
                self.hosts
                    .log
                    .request(format!("request busy unfinished={total}"));
            }
            return Err(Refusal::Busy);
        }
        let cancel = socket.try_clone().map_err(|_| Refusal::Busy)?;
        if let Some(client) = direct {
            let count = pending.by_client.entry(client).or_default();
            if *count >= self.hosts.config.unfinished_per_ip {
                return Err(Refusal::Busy);
            }
            *count += 1;
        }
        let id = pending.next;
        pending.next = id.wrapping_add(1);
        pending.sockets.insert(id, cancel);
        Ok(Lease {
            service: self,
            id,
            client: direct,
        })
    }

    fn stop_requests(&self) {
        self.hosts.stop();
        for socket in self.admission.lock().expect("admission").sockets.values() {
            // Shutdown affects both handles and wakes a worker blocked on either
            // the head or body. The lease still owns admission until it returns.
            drop(socket.shutdown(Shutdown::Both));
        }
    }

    fn trusted(&self, address: IpAddr) -> bool {
        self.hosts
            .config
            .proxies
            .iter()
            .any(|net| net.contains(address))
    }

    fn forwarded(&self, peer: IpAddr, head: &Head) -> Result<IpAddr, Refusal> {
        let Some(value) = self
            .hosts
            .config
            .proxy_header
            .as_ref()
            .and_then(|name| head.field(name))
        else {
            return Ok(peer);
        };
        value
            .rsplit(',')
            .next()
            .and_then(|part| part.trim().parse::<IpAddr>().ok())
            .map(|address| address.to_canonical())
            .ok_or(Refusal::NotUnderstood)
    }

    fn create(&self, address: IpAddr, rule_set: String) -> Result<Reply, Refusal> {
        if self.hosts.stopping() {
            return Err(Refusal::Busy);
        }
        let now = (self.hosts.clock)();
        {
            let mut rates = self.creates.lock().expect("create rates");
            if !rates.available(address, now, self.hosts.config.creates_per_minute) {
                return Err(Refusal::TooManyRequests);
            }
            rates.count(address, now);
        }
        let (port, code) = self.hosts.reserve(rule_set.clone())?;
        let ticket = launcher::launch(&self.hosts, port, rule_set)?;
        let code = std::str::from_utf8(&code).expect("ASCII invite code");
        Ok(Reply::json(
            &json!({"code": code, "ticket": ticket.to_string()}),
        ))
    }

    fn resolve(&self, address: IpAddr, request: &Resolve) -> Result<Reply, Refusal> {
        let now = (self.hosts.clock)();
        {
            let mut rates = self.misses.lock().expect("resolve rates");
            if !rates.available(address, now, self.hosts.config.misses_per_minute) {
                return Err(Refusal::TooManyRequests);
            }
        }
        if let Some((rule_set, ticket)) = self.hosts.find(&request.code) {
            return if request.rule_set == rule_set {
                Ok(Reply::json(&json!({"ticket": ticket.to_string()})))
            } else {
                Err(Refusal::OtherBuild)
            };
        }
        let now = (self.hosts.clock)();
        let mut rates = self.misses.lock().expect("resolve rates");
        if !rates.available(address, now, self.hosts.config.misses_per_minute) {
            return Err(Refusal::TooManyRequests);
        }
        rates.count(address, now);
        Err(Refusal::NoSuchMatch)
    }

    fn dispatch(
        &self,
        address: IpAddr,
        head: &Head,
        request: &mut Request<'_>,
        origin: Option<&str>,
    ) -> Result<Reply, Refusal> {
        let length = head.length()?;
        if head.method == "OPTIONS" {
            return if origin.is_some()
                && length == 0
                && matches!(
                    (
                        head.path.as_str(),
                        head.field("access-control-request-method")
                    ),
                    ("/create" | "/resolve", Some("POST")) | ("/health", Some("GET"))
                ) {
                Ok(Reply::preflight())
            } else {
                Err(Refusal::NotUnderstood)
            };
        }
        let body = request.body(length)?;
        match (head.method.as_str(), head.path.as_str()) {
            ("POST", "/create") => {
                let body: Create =
                    serde_json::from_slice(&body).map_err(|_| Refusal::NotUnderstood)?;
                self.create(address, rule_set(body.rule_set)?)
            }
            ("POST", "/resolve") => {
                let mut body: Resolve =
                    serde_json::from_slice(&body).map_err(|_| Refusal::NotUnderstood)?;
                body.rule_set = rule_set(body.rule_set)?;
                self.resolve(address, &body)
            }
            ("GET", "/health") if body.is_empty() => Ok(Reply::json(
                &json!({"in_use": self.hosts.in_use(), "allowed": self.hosts.config.matches}),
            )),
            _ => Err(Refusal::NotUnderstood),
        }
    }

    fn handle(&self, socket: TcpStream, peer: IpAddr, mut lease: Lease<'_>, accepted: Duration) {
        let mut request = Request::new(
            socket,
            &*self.hosts.clock,
            accepted,
            self.hosts.config.request_wait,
            self.hosts.config.request_bytes,
        );
        let mut origin = None;
        let reply = request.head().and_then(|head| {
            origin = head.field("origin").and_then(|origin| {
                self.hosts
                    .config
                    .origins
                    .iter()
                    .find(|allowed| *allowed == origin)
                    .map(String::as_str)
            });
            let address = if let Some(client) = lease.client {
                client
            } else {
                let address = client(self.forwarded(peer, &head)?);
                lease.attribute(address)?;
                address
            };
            self.dispatch(address, &head, &mut request, origin)
        });
        if self.hosts.config.request_logs {
            let unfinished = self.admission.lock().expect("admission").sockets.len();
            self.hosts
                .log
                .request(format!("request answered unfinished={unfinished}"));
        }
        drop(
            reply
                .unwrap_or_else(Refusal::reply)
                .write(request.socket(), origin),
        );
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    rule_set: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resolve {
    code: String,
    rule_set: String,
}

fn rule_set(value: String) -> Result<String, Refusal> {
    if value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        Ok(value)
    } else {
        Err(Refusal::NotUnderstood)
    }
}

/// Run the service on a bound socket until the stop observer returns true.
/// The supplied monotonic clock measures rate windows, request deadlines, local host lifetimes and log shutdown.
///
/// # Errors
/// The configuration is invalid or the listening socket fails.
///
/// # Panics
/// A request or host supervisor panicked while holding shared service state.
pub fn serve(
    listener: TcpListener,
    config: Config,
    stop: impl Fn() -> bool,
    clock: impl Fn() -> Duration + Send + Sync + 'static,
) -> io::Result<()> {
    config.validate().map_err(io::Error::other)?;
    listener.set_nonblocking(true)?;
    let (log, logs) = Log::open();
    let service = Service {
        hosts: Arc::new(Directory::new(config, Arc::new(clock), log)),
        admission: Mutex::default(),
        creates: Mutex::default(),
        misses: Mutex::default(),
    };
    service.hosts.try_ports();
    service
        .hosts
        .log
        .event(format!("listening {}", listener.local_addr()?));
    let result = thread::scope(|scope| {
        let result = loop {
            if stop() {
                break Ok(());
            }
            match listener.accept() {
                Ok((mut socket, peer)) => {
                    // On BSD the listener's nonblocking flag can be inherited.
                    // A request worker uses bounded blocking reads instead.
                    if socket.set_nonblocking(false).is_err() {
                        continue;
                    }
                    let accepted = (service.hosts.clock)();
                    let peer = peer.ip().to_canonical();
                    let direct = (!service.trusted(peer)).then(|| client(peer));
                    match service.admit(&socket, direct) {
                        Ok(lease) => {
                            let service = &service;
                            drop(thread::Builder::new().spawn_scoped(scope, move || {
                                service.handle(socket, peer, lease, accepted);
                            }));
                        }
                        Err(refusal) => drop(refusal.reply().write(&mut socket, None)),
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => break Err(error),
            }
        };
        let stopping = (service.hosts.clock)();
        drop(listener);
        service.stop_requests();
        (result, stopping)
    });
    while !service.hosts.is_empty() {
        thread::sleep(Duration::from_millis(10));
    }
    let clock = Arc::clone(&service.hosts.clock);
    drop(service);
    let (result, stopping) = result;
    logs.finish(stopping, &*clock);
    result
}
