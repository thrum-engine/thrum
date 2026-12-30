//! Loopback tools page and routing between browser clients and the launched game.

mod bridge;
mod broker;
mod changes;
mod http;
mod keep;
mod polls;
mod voice;
pub(crate) use broker::MAX_REQUESTS;
use keep::Keeper;

use crate::fs::{self, Run as _};
use std::{
    io::{self, BufRead as _, BufReader, Read as _, Write as _},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use crate::{
    Result,
    dev_link::{Client, Listener},
    refusal::Refusal,
    review::stage::Stage,
};
pub(crate) use bridge::Bridge;
use bridge::as_lines;
use http::{reply, reply_bytes};
use polls::TICK;

const PAGE: &str = include_str!("../support/tools.html");
const SCRIPT: &str = include_str!("../support/tools.js");
const POLL: &str = include_str!("../support/tools_poll.mjs");
const TIME: &str = include_str!("../support/time.js");
const CHANGES: &str = include_str!("../support/changes.js");
const STYLE: &str = include_str!("../support/tools.css");
const MARKER: &str = "target/.thrum-tools";
const HEALTH: &str = "Thrum tools ready";

pub(crate) use crate::process::Browser;

pub(super) struct Server {
    pub(super) address: String,
    pub(super) bridge: Bridge,
    pub(super) link: Option<Listener>,
    marker: PathBuf,
    /// The address that the marker had when this server started, of a game still open then.
    before: Option<String>,
    stop: Arc<AtomicBool>,
    workers: Vec<thread::JoinHandle<io::Result<()>>>,
}

impl Server {
    /// Name the files of a game whose tools keep their marker elsewhere, such as a replay's.
    pub(super) fn of(self, game: &Path) -> Self {
        let mut broker = self.bridge.0.lock().expect("tools broker");
        broker.sources = Some(crate::pointed::Sources::new(game));
        broker.changes.game = Some(game.to_owned());
        drop(broker);
        self
    }

    pub(super) fn start(game: &Path, web: bool, browser: &Browser) -> Result<Self> {
        let http = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let socket = http.local_addr()?;
        let address = format!("http://{socket}");
        let local = crate::loopback::Loopback::new(socket.port())?;
        http.set_nonblocking(true)?;
        let bridge = Bridge::default();
        {
            let mut broker = bridge.0.lock().expect("tools broker");
            broker.sources = Some(crate::pointed::Sources::new(game));
            broker.changes.game = Some(game.to_owned());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let marker = game.join(MARKER);
        let before = marked(&marker).map(|(socket, _)| format!("http://{socket}"));
        let named = !browser.beside || before.is_none();
        let mut server = Self {
            address,
            bridge,
            link: None,
            marker,
            before,
            stop,
            workers: Vec::new(),
        };
        if !web {
            let link = Listener::bind()?;
            server.workers.push(
                thread::Builder::new()
                    .name("tools game link".into())
                    .spawn({
                        let link = link.clone_listener()?;
                        let bridge = server.bridge.clone();
                        let stop = Arc::clone(&server.stop);
                        let address = server.address.clone();
                        let browser = browser.clone();
                        move || native(&link, &bridge, &address, &stop, &browser)
                    })?,
            );
            server.link = Some(link);
        }
        server
            .workers
            .push(thread::Builder::new().name("tools HTTP".into()).spawn({
                let bridge = server.bridge.clone();
                let stop = Arc::clone(&server.stop);
                let stage = Stage::default();
                let keeper = Keeper::new(game, &server.address, browser);
                move || serve(&http, &local, &bridge, &stop, stage, &keeper)
            })?);
        server
            .workers
            .push(thread::Builder::new().name("tools source".into()).spawn({
                let Bridge(broker, told) = server.bridge.clone();
                let stop = Arc::clone(&server.stop);
                move || {
                    changes::keeper::keep_on(&broker, &told, &stop);
                    Ok(())
                }
            })?);
        if named {
            fs::create_dir_all(game.join("target"))?;
            let staged = server
                .marker
                .with_extension(format!("tools-{}", std::process::id()));
            fs::write(&staged, &server.address)?;
            fs::rename(staged, &server.marker)?;
        }
        Ok(server)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for worker in self.workers.drain(..) {
            drop(worker.join());
        }
        if fs::read_to_string(&self.marker)
            .as_deref()
            .is_ok_and(|value| value == self.address)
        {
            drop(fs::remove_file(&self.marker));
            // The game that was meant before this one may still be open.
            if let Some(before) = &self.before
                && fs::write(&self.marker, before).is_ok()
                && marked(&self.marker).is_none()
            {
                drop(fs::remove_file(&self.marker));
            }
        }
    }
}

pub(super) fn open_running(game: &Path, browser: &Browser) -> Result<String> {
    let address = running_address(game)?;
    open(&format!("{address}/"), browser)?;
    Ok(address)
}

/// The tools server that a marker names, if one listens there.
fn marked(marker: &Path) -> Option<(SocketAddr, TcpStream)> {
    let address = fs::read_to_string(marker).ok()?;
    let socket = address
        .strip_prefix("http://")
        .and_then(|host| host.parse::<SocketAddr>().ok())
        .filter(|socket| socket.ip() == Ipv4Addr::LOCALHOST)?;
    let stream = TcpStream::connect_timeout(&socket, Duration::from_millis(300)).ok()?;
    Some((socket, stream))
}

/// Only attach to a loopback server that identifies itself as this game's tools.
pub(super) fn running_address(game: &Path) -> Result<String> {
    let absent = || {
        Refusal::new(
            "no-running-game",
            "no game running here; start one with thrum run",
        )
    };
    let (socket, mut stream) = marked(&game.join(MARKER)).ok_or_else(absent)?;
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    write!(
        stream,
        "GET /health HTTP/1.1\r\nHost: {socket}\r\nConnection: close\r\n\r\n"
    )?;
    let mut response = String::new();
    stream
        .take(4096)
        .read_to_string(&mut response)
        .map_err(|_| absent())?;
    if !response.ends_with(HEALTH) {
        return Err(absent().into());
    }
    Ok(format!("http://{socket}"))
}

fn open(address: &str, browser: &Browser) -> Result<()> {
    if browser.unattended && browser.program.is_none() {
        writeln!(io::stderr().lock(), "THRUM_TOOLS_URL={address}")?;
        return Ok(());
    }
    let mut command = if let Some(program) = &browser.program {
        Command::new(program)
    } else if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(target_os = "windows") {
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else {
        Command::new("xdg-open")
    };
    let status = command.arg(address).stdin(Stdio::null()).run()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("browser opener exited with {status}").into())
    }
}

fn native(
    listener: &Listener,
    bridge: &Bridge,
    address: &str,
    stop: &AtomicBool,
    browser: &Browser,
) -> io::Result<()> {
    while !stop.load(Ordering::Relaxed) {
        let Some(mut client) = listener.try_accept()? else {
            thread::sleep(TICK);
            continue;
        };
        if let Err(error) = native_session(&mut client, bridge, address, stop, browser) {
            let _reported = writeln!(io::stderr().lock(), "tools game link: {error}");
        }
        bridge.lose();
    }
    Ok(())
}

fn native_session(
    client: &mut Client,
    bridge: &Bridge,
    address: &str,
    stop: &AtomicBool,
    browser: &Browser,
) -> io::Result<()> {
    // A picture, step or read can arrive while we wait for unrelated
    // traffic in the other direction. Give this connection one writer
    // that sleeps on the broker and never holds its lock over socket I/O.
    client.set_timeouts(Duration::from_millis(100))?;
    let mut stream = client.request_stream()?;
    let finished = AtomicBool::new(false);
    thread::scope(|scope| {
        let writer = scope.spawn(|| {
            let result = forward(&mut stream, bridge, &finished, stop);
            if result.is_err() {
                let _closed = stream.shutdown(std::net::Shutdown::Both);
            }
            result
        });
        let result = read_game(client, bridge, address, stop, browser);
        finished.store(true, Ordering::Release);
        bridge.1.notify_all();
        writer.join().expect("tools writer")?;
        result
    })
}

fn forward(
    stream: &mut TcpStream,
    bridge: &Bridge,
    finished: &AtomicBool,
    stop: &AtomicBool,
) -> io::Result<()> {
    let active = || !finished.load(Ordering::Acquire) && !stop.load(Ordering::Relaxed);
    while active() {
        let outgoing = {
            let broker = bridge.0.lock().expect("tools broker");
            let (mut broker, _) = bridge
                .1
                .wait_timeout_while(broker, Duration::from_millis(100), |broker| {
                    active() && !broker.has_outgoing()
                })
                .expect("tools broker");
            if !active() {
                break;
            }
            broker.outgoing()
        };
        // One write, so that the game sees a trip's requests together and acts on them in one turn.
        stream.write_all(as_lines(outgoing).as_bytes())?;
    }
    Ok(())
}

fn read_game(
    client: &mut Client,
    bridge: &Bridge,
    address: &str,
    stop: &AtomicBool,
    browser: &Browser,
) -> io::Result<()> {
    let mut line = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        bridge.0.lock().expect("tools broker").heard();
        match client.read_line(&mut line) {
            Ok(Some(message)) if message["event"] == "open_tools" => {
                if let Err(error) = open(&format!("{address}/"), browser) {
                    let _reported = writeln!(io::stderr().lock(), "tools browser: {error}");
                }
            }
            Ok(Some(message)) => {
                bridge.0.lock().expect("tools broker").deliver(message);
                bridge.1.notify_all();
            }
            Ok(None) => break,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn serve(
    http: &TcpListener,
    local: &crate::loopback::Loopback,
    bridge: &Bridge,
    stop: &AtomicBool,
    mut stage: Stage,
    keeper: &Keeper,
) -> io::Result<()> {
    let mut pending = polls::Pending::default();
    while !stop.load(Ordering::Relaxed) {
        let keep = {
            let mut broker = bridge.0.lock().expect("tools broker");
            broker.expire();
            broker.expire_game();
            std::mem::take(&mut broker.keep)
        };
        if keep {
            keeper.by_key();
        }
        pending.respond(bridge);
        match http.accept() {
            Ok((socket, _)) => {
                drop(respond(
                    socket,
                    local,
                    bridge,
                    &mut pending,
                    &mut stage,
                    keeper,
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => pending.wait(bridge),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn respond(
    mut socket: TcpStream,
    local: &crate::loopback::Loopback,
    bridge: &Bridge,
    pending: &mut polls::Pending,
    stage: &mut Stage,
    keeper: &Keeper,
) -> io::Result<()> {
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_secs(1)))?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut reader = BufReader::new(&mut socket);
    let mut line = String::new();
    (&mut reader).take(8192).read_line(&mut line)?;
    let mut request = line.split_ascii_whitespace();
    let method = request.next().unwrap_or("").to_owned();
    let path = request.next().unwrap_or("").to_owned();
    let opener = if method == "GET" && path == "/" {
        bridge.0.lock().expect("tools broker").game_page.clone()
    } else {
        None
    };
    let Some(headers) = local.read_headers(&mut reader, 64 * 1024, opener.as_deref())? else {
        return reply(
            &mut socket,
            "403 Forbidden",
            "text/plain",
            "Unexpected local request",
        );
    };
    if method == "GET" && path == "/__thrum/launch" && headers.attach {
        return reply(&mut socket, "200 OK", "text/plain", local.credential());
    }
    if method == "GET" && path == "/" {
        return reply(
            &mut socket,
            "200 OK",
            "text/html; charset=utf-8",
            &local.page(PAGE),
        );
    }
    if method == "POST" && !(headers.local_origin && headers.authorized) {
        return reply(
            &mut socket,
            "403 Forbidden",
            "text/plain",
            "Expected this tools page",
        );
    }
    let length = headers.length.unwrap_or(usize::MAX);
    if (&*method, &*path) == ("POST", "/poll") && length <= 64 * 1024 {
        let mut payload = vec![0; length];
        reader.read_exact(&mut payload)?;
        return pending.poll(socket, bridge, &payload);
    }
    if (&*method, &*path) == ("POST", "/review/beside") && length <= 1024 {
        let mut payload = vec![0; length];
        reader.read_exact(&mut payload)?;
        stage.ask(serde_json::from_slice(&payload)?, |turns| {
            keeper.play(turns)
        });
        return reply(&mut socket, "200 OK", "application/json", "{}");
    }
    if (&*method, &*path) == ("POST", "/review/keep") && length <= 1024 {
        let mut payload = vec![0; length];
        reader.read_exact(&mut payload)?;
        keeper.for_the_page(socket, &serde_json::from_slice(&payload)?);
        return Ok(());
    }
    if method == "GET"
        && let Some((mime, body)) = stage
            .get(&path)
            .or_else(|| crate::review::page::get(keeper.game(), &path))
    {
        return reply_bytes(&mut socket, "200 OK", mime, &body);
    }
    let (mime, body) = match (&*method, &*path) {
        ("GET", "/tools.js") => ("text/javascript", SCRIPT),
        ("GET", "/tools_poll.mjs") => ("text/javascript", POLL),
        ("GET", "/time.js") => ("text/javascript", TIME),
        ("GET", "/changes.js") => ("text/javascript", CHANGES),
        ("GET", "/tools.css") => ("text/css", STYLE),
        ("GET", "/health") if bridge.0.lock().expect("tools broker").ready() => {
            ("text/plain", HEALTH)
        }
        _ => return reply(&mut socket, "404 Not Found", "text/plain", "Not found"),
    };
    reply(&mut socket, "200 OK", mime, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProcessEnvironment;
    use serde_json::{Value, json};
    use std::time::Instant;

    impl Bridge {
        /// Whether a tool outside this program has asked anything since then.
        pub(crate) fn asked_since(&self, then: Instant) -> bool {
            self.0.lock().expect("tools broker").asked_since(then)
        }
    }

    #[test]
    fn a_new_build_waits_for_a_page_whose_rule_hangs() {
        let bridge = Bridge::default();
        assert!(!bridge.page_ready());
        let fault = json!({"rule": "marsh::rules::sink", "tick": 7});
        let line = json!({"event": "hangs", "result": {"fault": fault}});
        bridge.told(line.to_string().as_bytes());
        assert_eq!(bridge.hanging().unwrap()["fault"]["tick"], 7);
        thread::scope(|scope| {
            let build = scope.spawn(|| bridge.page_ready());
            thread::sleep(Duration::from_millis(50));
            assert!(!build.is_finished());
            // The page stopped the rule, and asks again.
            assert_eq!(bridge.exchange(&[]), "");
            assert!(build.join().unwrap());
        });
    }

    #[test]
    fn the_page_of_an_agents_game_builds_with_what_the_tool_was_started_with() {
        let owner = ProcessEnvironment::from_vars([
            ("THRUM_BROWSER".into(), "a browser".into()),
            ("PATH".into(), "/usr/bin".into()),
        ]);
        let agent = owner.browser.for_agent();
        let (_, nested) = agent.review();
        assert_eq!(nested.path, owner.path);
        assert_eq!(nested.browser.program, owner.browser.program);
        assert!(agent.unattended && agent.program.is_none());
    }

    /// `attach` and `thrum tools` read the marker, and mean the game that a person plays.
    #[test]
    fn an_agents_game_leaves_the_marker_to_the_game_a_person_plays() {
        let game = std::env::temp_dir().join(format!("thrum-marker-{}", std::process::id()));
        let person = ProcessEnvironment::default().browser;
        let start = |browser: &Browser| Server::start(&game, false, browser).unwrap();
        let meant = || marked(&game.join(MARKER)).map(|(socket, _)| format!("http://{socket}"));
        fs::create_dir_all(&game).unwrap();

        let agent = start(&person.for_agent());
        assert_eq!(meant().unwrap(), agent.address);
        let played = start(&person);
        let second = start(&person.for_agent());
        assert_eq!(meant().unwrap(), played.address);
        drop(second);
        assert_eq!(meant().unwrap(), played.address);
        drop(played);
        assert_eq!(meant().unwrap(), agent.address);
        drop(agent);
        assert!(meant().is_none());
        fs::remove_dir_all(&game).unwrap();
    }

    #[test]
    fn native_requests_do_not_wait_for_an_unfinished_reply() -> io::Result<()> {
        let listener = Listener::bind()?;
        let stream = TcpStream::connect(listener.address()?)?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut client = listener.accept()?;
        let bridge = Bridge::default();
        let stop = AtomicBool::new(false);
        assert_eq!(bridge.exchange(&[]), "");
        thread::scope(|scope| {
            let mut game = BufReader::new(stream);
            let worker = scope.spawn(|| {
                native_session(
                    &mut client,
                    &bridge,
                    "",
                    &stop,
                    &ProcessEnvironment::default().browser,
                )
            });
            let poll = |requests: Value| {
                bridge
                    .poll(&json!({"client":"mcp", "requests":requests}))
                    .unwrap()
            };
            let mut line = String::new();
            for id in [42, 43] {
                let _received = poll(json!([{"id":id, "request":"status"}]));
                line.clear();
                game.read_line(&mut line)?;
                let request: Value = serde_json::from_str(&line)?;
                assert_eq!(request["request"], "status");
                if id == 42 {
                    write!(game.get_mut(), "{{\"id\":{},", request["id"])?;
                } else {
                    writeln!(game.get_mut(), "\"result\":\"first\"}}")?;
                    writeln!(
                        game.get_mut(),
                        "{}",
                        json!({"id":request["id"], "result":"second"})
                    )?;
                }
            }
            drop(game);
            worker.join().expect("native tools")?;
            let events = poll(json!([]));
            assert_eq!(events[0], json!({"id":42,"result":"first"}));
            assert_eq!(events[1], json!({"id":43,"result":"second"}));
            Ok(())
        })
    }
}
