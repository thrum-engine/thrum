use crate::fs;
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use super::{
    build::{self, Built, SoundModule},
    edits::Edits,
    loops,
};
use crate::own::Session;
use crate::{
    Result,
    args::{GameCommand, Page},
    catalog::promotion::AssetWatch,
    engine::Stage,
    rules::Cargo,
    tools_page,
};

pub(super) mod candidate;
mod inputs;

const PAGE: &str = include_str!("../../support/play.html");
const ENTRY_LIMIT: usize = 512 * 1024;
const DEV_LIMIT: usize = 64 * 1024 * 1024;

struct Pending {
    number: u64,
    root: PathBuf,
    result: Option<Value>,
}

struct Edition {
    pending: Option<Pending>,
    outcome: Option<Value>,
    generation: u64,
    root: PathBuf,
    page: String,
    replay: Option<Arc<[u8]>>,
    resume: Option<String>,
    handoff: Option<String>,
    latest: Option<String>,
    sound: Option<Arc<SoundModule>>,
}

impl Edition {
    fn generation_message(&self) -> String {
        self.pending.as_ref().map_or_else(
            || self.generation.to_string(),
            |pending| format!("check-{}", pending.number),
        )
    }
    fn report(&mut self, validation: bool, generation: Option<u64>, value: Value) {
        if validation {
            if let Some(pending) = self.pending.as_mut()
                && generation == Some(pending.number)
            {
                pending.result = Some(value);
            }
        } else if generation == Some(self.generation) {
            self.outcome = Some(value);
        }
    }
    fn serve_candidate(&self, path: &str) -> io::Result<Option<(&'static str, Vec<u8>)>> {
        let Some(pending) = self.pending.as_ref() else {
            return Ok(None);
        };
        let Some(file) = path.strip_prefix("/__thrum/candidate") else {
            return Ok(None);
        };
        let mime = match file {
            "/" => {
                return Ok(Some((
                    "text/html",
                    include_bytes!("../../support/validate.html").to_vec(),
                )));
            }
            "/game.js" => "text/javascript",
            "/game_bg.wasm" => "application/wasm",
            "/pass.json" | "/content.json" => "application/json",
            snippet if bindgen_snippet(snippet) => "text/javascript",
            _ => return Ok(None),
        };
        Ok(Some((mime, fs::read(pending.root.join(&file[1..]))?)))
    }
}

pub(super) fn serve(
    cargo: &Cargo<'_>,
    options: &GameCommand,
    output: &Path,
    wasm: &Built,
    watch: &AssetWatch,
    tools: Option<&tools_page::Browser>,
) -> Result<()> {
    let session = Session::new(output)?;
    let (tools, server, page) =
        initial(cargo, options, &session, &wasm.program, watch, tools, false)?;
    let mut edits = Edits::new(cargo, &wasm.reported)?;
    let mut generation = 1;
    loop {
        if server
            .thread
            .as_ref()
            .is_some_and(thread::JoinHandle::is_finished)
        {
            return Err("the game server stopped unexpectedly".into());
        }
        if let Some(rebuilt) = edits.ready(cargo, output, options, watch, &session)? {
            let next = generation + 1;
            let root = session.0.join(next.to_string());
            let rebuilt = rebuilt.and_then(|(wasm, assets)| {
                bind(
                    cargo,
                    &wasm,
                    &root,
                    tools.is_some() && !options.web_debug_names,
                    tools.is_some(),
                )?;
                let sound = build::sound_module(cargo, Stage::Making, &assets)?.map(Arc::new);
                let html = page.render(next, assets.has_sheets(), sound.as_deref())?;
                Ok((html, sound))
            });
            match rebuilt {
                Ok((page, sound)) => {
                    if let Some(tools) = &tools {
                        tell_prints(cargo, &tools.bridge)?;
                    }
                    let handoff = tools
                        .as_ref()
                        .filter(|tools| tools.bridge.ready())
                        .and_then(|tools| {
                            tools
                                .bridge
                                .reload_request(
                                    serde_json::json!({"request": "take_reload_handoff"}),
                                    Duration::from_secs(5),
                                )
                                .ok()
                        })
                        .and_then(|reply| {
                            reply
                                .get("result")
                                .and_then(|r| r.get("handoff"))
                                .and_then(|h| h.as_str().map(str::to_owned))
                        });
                    let mut edition = server.edition.lock().expect("game server edition");
                    let replay = edition.replay.clone();
                    let resume = edition.latest.take().or_else(|| edition.resume.take());
                    if let Some(tools) = &tools {
                        tools.bridge.reset();
                    }
                    *edition = Edition {
                        pending: None,
                        outcome: None,
                        generation: next,
                        root,
                        page,
                        replay,
                        resume,
                        handoff,
                        latest: None,
                        sound,
                    };
                    let _removed = fs::remove_dir_all(session.0.join(generation.to_string()));
                    generation = next;
                }
                Err(error) => {
                    let _reported = writeln!(io::stderr().lock(), "{error}");
                }
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[derive(Clone)]
struct GamePage {
    origin: Option<String>,
    tools_url: String,
    scene: String,
    paused: bool,
}

impl GamePage {
    fn render(
        &self,
        generation: u64,
        has_sheets: bool,
        sound: Option<&SoundModule>,
    ) -> Result<String> {
        let origin = serde_json::to_string(&self.origin.as_deref().filter(|_| has_sheets))?;
        Ok(PAGE
            .replace("__THRUM_ASSET_ORIGIN__", &origin)
            .replace(
                "__THRUM_SOUND__",
                if sound.is_some() { "true" } else { "false" },
            )
            .replace(
                "__THRUM_SOUND_SLOTS__",
                &sound.map_or(0, |module| module.slots).to_string(),
            )
            .replace("__THRUM_TOOLS_URL__", &self.tools_url)
            .replace("__THRUM_SCENE__", &self.scene)
            .replace(
                "__THRUM_DEV_PAUSED__",
                if self.paused { "data-dev-paused" } else { "" },
            )
            .replace("__THRUM_GENERATION__", &generation.to_string()))
    }
}

fn read_replay(path: &Path) -> Result<Arc<[u8]>> {
    const LIMIT: u64 = 128 * 1024 * 1024;
    let mut bytes = Vec::new();
    fs::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err("recording exceeds the file limit".into());
    }
    Ok(Arc::from(bytes))
}

fn initial(
    cargo: &Cargo<'_>,
    options: &GameCommand,
    session: &Session,
    wasm: &Path,
    watch: &AssetWatch,
    tools: Option<&tools_page::Browser>,
    paused: bool,
) -> Result<(Option<tools_page::Server>, Server, GamePage)> {
    let origin = watch.origin();
    let dev = tools.is_some();
    let tools = tools
        .map(|browser| {
            tools_page::Server::start(
                if options.trace_size.is_some() {
                    &session.0
                } else {
                    cargo.directory
                },
                true,
                browser,
            )
            .map(|tools| tools.of(cargo.directory))
        })
        .transpose()?;
    if let Some(tools) = &tools {
        tell_prints(cargo, &tools.bridge)?;
    }
    let tools_url =
        serde_json::to_string(&tools.as_ref().map(|server| format!("{}/", server.address)))?;
    let root = session.0.join("1");
    bind(cargo, wasm, &root, dev && !options.web_debug_names, dev)?;
    let mut scene = String::new();
    let asked = [
        ("scene", &options.scene),
        ("join", &options.join),
        ("log", &options.log),
    ];
    for (name, value) in asked {
        if let Some(value) = value {
            let value = value
                .replace('&', "&amp;")
                .replace('"', "&quot;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            write!(scene, " data-{name}=\"{value}\"")?;
        }
    }
    if let Some([width, height]) = options.trace_size {
        write!(scene, r#" style="width:{width}px;height:{height}px""#)?;
    }
    let sound = build::sound_module(cargo, Stage::Making, cargo.assets)?.map(Arc::new);
    let page = GamePage {
        origin,
        tools_url,
        scene,
        paused,
    };
    let replay = options
        .replay
        .as_ref()
        .map(|path| read_replay(&cargo.directory.join(path)))
        .transpose()?;
    if dev {
        let pass = crate::rules::warm::pass(cargo, session.0.parent().expect("game output"))?;
        inputs::write(cargo.directory, &root, &pass)?;
    }
    let initial = Edition {
        pending: None,
        outcome: None,
        generation: 1,
        root,
        page: page.render(1, cargo.assets.has_sheets(), sound.as_deref())?,
        replay,
        resume: None,
        handoff: None,
        latest: None,
        sound,
    };
    let server = Server::start(
        initial,
        tools.as_ref().map(|server| server.bridge.clone()),
        !options.mcp,
    )?;
    Ok((tools, server, page))
}

pub(super) fn development(
    cargo: &Cargo<'_>,
    command: &GameCommand,
    session: &Session,
    wasm: &Path,
    watch: &AssetWatch,
    browser: &tools_page::Browser,
) -> Result<(tools_page::Server, Server)> {
    let (tools, mut server, page) = initial(
        cargo,
        command,
        session,
        wasm,
        watch,
        Some(browser),
        command.mcp && command.page == Page::Launcher,
    )?;
    server.dev_page = Some(page);
    Ok((tools.expect("MCP uses the dev link"), server))
}

/// Tell the maker of lines that print, because what they print in a page is lost.
pub(super) fn tell_prints(cargo: &Cargo<'_>, bridge: &tools_page::Bridge) -> Result<()> {
    if let Some(note) = crate::rules::prints::note(cargo)? {
        bridge.notice(note);
    }
    Ok(())
}

/// The names of the crates that a game's makers write: its own and those it has by path.
fn own_crates(cargo: &Cargo<'_>) -> Vec<String> {
    let packages = cargo.metadata["packages"].as_array().into_iter().flatten();
    let own = packages.filter(|package| package["source"].is_null());
    let targets = own.flat_map(|package| package["targets"].as_array().into_iter().flatten());
    let names = targets.filter_map(|target| target["name"].as_str());
    let names = names.filter(|name| *name != "thrum" && !name.starts_with("thrum_"));
    names.map(str::to_owned).collect()
}

/// Make the page's module of this session's program, which then goes: the page loads what was made.
fn bind(cargo: &Cargo<'_>, made: &Path, root: &Path, compact: bool, dev: bool) -> Result<()> {
    fs::create_dir_all(root)?;
    // The validation document and the live tab both load this module.
    // A program that nobody edits here is played, and its loops stay as the compiler made them.
    let counted = root.join("counted.wasm");
    let program = fs::read(made).ok().filter(|_| dev);
    let wasm = match program.and_then(|program| loops::counted(&program, &own_crates(cargo))) {
        Some(program) => {
            fs::write(&counted, program)?;
            &counted
        }
        None => made,
    };
    // In a debug build the symbol names alone can exceed the code size.
    let bound = crate::bind::page(wasm, root, !compact);
    let _used = fs::remove_file(&counted);
    let _removed = fs::remove_file(made);
    bound
}

pub(super) struct Server {
    dev_page: Option<GamePage>,
    pub(super) address: String,
    edition: Arc<Mutex<Edition>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<io::Result<()>>>,
}

impl Server {
    pub(in crate::launch) fn serving(&self, number: u64) -> bool {
        self.edition.lock().expect("game server edition").generation == number
    }

    pub(in crate::launch) fn stopped(&self) -> bool {
        self.thread
            .as_ref()
            .is_some_and(thread::JoinHandle::is_finished)
    }

    pub(in crate::launch) fn refresh_content(
        &self,
        base: &Path,
        notify: impl FnOnce() -> Result<Value>,
    ) -> Result<Value> {
        let (root, previous) = {
            let edition = self.edition.lock().expect("game server edition");
            let previous = fs::read(edition.root.join(inputs::CONTENT))?;
            inputs::write_content(base, &edition.root)?;
            (edition.root.clone(), previous)
        };
        match notify() {
            Ok(reply) => Ok(reply),
            Err(error) => {
                // A tab opened after the refusal must still get the last
                // accepted content. Avoid holding the edition during a request.
                let _guard = self.edition.lock().expect("game server edition");
                fs::write(root.join(inputs::CONTENT), previous)?;
                Err(error)
            }
        }
    }

    pub(in crate::launch) fn store_shaders(&self, hooks: &BTreeMap<String, String>) -> Result<()> {
        let edition = self.edition.lock().expect("game server edition");
        fs::write(
            edition.root.join(inputs::SHADERS),
            serde_json::to_vec(hooks)?,
        )?;
        Ok(())
    }

    pub(in crate::launch) fn store_effects(&self, effects: &BTreeMap<String, Value>) -> Result<()> {
        let edition = self.edition.lock().expect("game server edition");
        fs::write(
            edition.root.join(inputs::EFFECTS),
            serde_json::to_vec(effects)?,
        )?;
        Ok(())
    }
}

impl Server {
    /// Serve the active, validated bytes on an independent origin. MCP
    /// serializes requests, so promotion cannot retire this edition while
    /// the private browser is using it. Never inherit a restart or handoff.
    pub(in crate::launch) fn replay(
        &self,
        tools: &tools_page::Server,
        has_sheets: bool,
        file: &Path,
        [width, height]: [u32; 2],
    ) -> Result<Self> {
        let replay = Some(read_replay(file)?);
        let mut page = self.dev_page.clone().ok_or("no development game page")?;
        page.tools_url = serde_json::to_string(&format!("{}/", tools.address))?;
        page.paused = true;
        page.scene = format!(r#" style="width:{width}px;height:{height}px""#);
        let (root, sound) = {
            let active = self.edition.lock().expect("game server edition");
            (active.root.clone(), active.sound.clone())
        };
        let initial = Edition {
            pending: None,
            outcome: None,
            generation: 1,
            root,
            page: page.render(1, has_sheets, sound.as_deref())?,
            replay,
            resume: None,
            handoff: None,
            latest: None,
            sound,
        };
        Self::start(initial, Some(tools.bridge.clone()), false)
    }

    fn start(edition: Edition, tools: Option<tools_page::Bridge>, announce: bool) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let local = crate::loopback::Loopback::new(listener.local_addr()?.port())?;
        let address = format!("http://{}", listener.local_addr()?);
        if let Some(bridge) = &tools {
            bridge.game_page(format!("{address}/"));
        }
        if announce {
            writeln!(io::stdout().lock(), "THRUM_GAME_URL={address}/")?;
        }
        let url = address;
        let edition = Arc::new(Mutex::new(edition));
        let current = Arc::clone(&edition);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("game web server".into())
            .spawn(move || {
                let mut served = Instant::now();
                while !stopping.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((socket, _)) => {
                            served = Instant::now();
                            if let Err(error) = respond(socket, &current, &local, tools.as_ref())
                                && !matches!(
                                    error.kind(),
                                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                                )
                            {
                                let _reported = writeln!(io::stderr().lock(), "game HTTP: {error}");
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            // One request seldom comes alone, and a tool waits for each of them.
                            let busy = served.elapsed() < Duration::from_millis(100);
                            thread::sleep(Duration::from_millis(if busy { 2 } else { 5 }));
                        }
                        Err(error) => return Err(error),
                    }
                }
                Ok(())
            })?;
        Ok(Self {
            dev_page: None,
            address: url,
            edition,
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.thread.take() {
            let _joined = worker.join();
        }
    }
}

fn respond(
    mut socket: TcpStream,
    edition: &Mutex<Edition>,
    local: &crate::loopback::Loopback,
    tools: Option<&tools_page::Bridge>,
) -> io::Result<()> {
    // Darwin can carry nonblocking mode from the listener to an accepted socket.
    // Wasm does not fit in the send buffer, so it needs blocking writes.
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    socket.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(&mut socket);
    let mut request = String::new();
    (&mut reader).take(8192).read_line(&mut request)?;
    let mut parts = request.split_ascii_whitespace();
    let method = parts.next();
    let url = parts.next();
    let (path, generation) = url.map_or(("", None), |url| {
        url.split_once('?').map_or((url, None), |(path, query)| {
            (
                path,
                query
                    .strip_prefix("generation=")
                    .and_then(|value| value.parse::<u64>().ok()),
            )
        })
    });
    let limit = if path == "/dev" {
        DEV_LIMIT
    } else {
        ENTRY_LIMIT
    };
    let Some(headers) = local.headers(&mut reader, limit)? else {
        return response(
            reader.get_mut(),
            "403 Forbidden",
            "text/plain",
            b"Unexpected local request",
        );
    };
    let input = inputs::Input::requested(path);
    if (input.is_some()
        || matches!(
            path,
            "/dev" | "/resume" | "/handoff" | "/replay" | "/generation"
        )
        || method == Some("POST"))
        && (!headers.authorized || method == Some("POST") && !headers.local_origin)
    {
        return response(
            reader.get_mut(),
            "403 Forbidden",
            "text/plain",
            b"Expected this game's page",
        );
    }
    if let (Some("GET"), Some(input)) = (method, input) {
        let bytes = input.read(&edition.lock().expect("game server edition").root)?;
        return response(reader.get_mut(), "200 OK", "application/json", &bytes);
    }
    if method == Some("POST") && matches!(path, "/__thrum/validated" | "/__thrum/outcome") {
        let Some(length) = headers.length.filter(|_| headers.local_origin) else {
            return response(
                reader.get_mut(),
                "400 Bad Request",
                "text/plain",
                b"Invalid game request",
            );
        };
        let mut bytes = vec![0; length];
        reader.read_exact(&mut bytes)?;
        if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
            edition.lock().expect("game server edition").report(
                path == "/__thrum/validated",
                generation,
                value,
            );
            return response(reader.get_mut(), "204 No Content", "text/plain", b"");
        }
        return response(
            reader.get_mut(),
            "400 Bad Request",
            "text/plain",
            b"Invalid report",
        );
    }
    if method == Some("POST")
        && path == "/__thrum/told"
        && let Some(tools) = tools
        && let Some(length) = headers.length.filter(|_| headers.local_origin)
    {
        let mut line = vec![0; length];
        reader.read_exact(&mut line)?;
        if generation == Some(edition.lock().expect("game server edition").generation) {
            tools.told(&line);
        }
        return response(reader.get_mut(), "204 No Content", "text/plain", b"");
    }
    if method == Some("POST") && path == "/entry" {
        return receive_entry(reader, edition, &headers, generation);
    }
    // The page polls an empty exchange by GET and sends a report by POST: Chrome keeps
    // every POST's resource until the page closes, and a page that polled by POST for
    // minutes lost its renderer when reloaded. A GET must carry the page's own header,
    // which another site cannot send without a preflight this server never answers.
    if matches!(method, Some("POST" | "GET"))
        && path == "/dev"
        && let Some(tools) = tools
    {
        let length = if method == Some("GET") {
            headers.dev_poll.then_some(0)
        } else {
            headers.length.filter(|_| headers.local_origin)
        };
        let Some(length) = length else {
            return response(
                reader.get_mut(),
                "400 Bad Request",
                "text/plain",
                b"Invalid game request",
            );
        };
        let mut bytes = vec![0; length];
        reader.read_exact(&mut bytes)?;
        // Compare and exchange under the same lock as reset. An old tab's
        // final exchange cannot attach the next generation or steal its poll.
        let current = edition.lock().expect("game server edition");
        let (status, update, result) = if generation == Some(current.generation) {
            if headers.dev_joins {
                tools.joined();
            }
            (
                "200 OK",
                current.generation_message(),
                tools.exchange(&bytes),
            )
        } else {
            // A stale tab must catch up with the live page. Only that page
            // should take part in validating a subsequent candidate.
            (
                "409 Conflict",
                current.generation.to_string(),
                "Game was replaced".into(),
            )
        };
        drop(current);
        return reply(
            reader.get_mut(),
            status,
            "text/plain",
            result.as_bytes(),
            Some(&update),
        );
    }
    drop(reader);
    serve_page(socket, edition, local, method, path, generation)
}

fn serve_page(
    mut socket: TcpStream,
    edition: &Mutex<Edition>,
    local: &crate::loopback::Loopback,
    method: Option<&str>,
    path: &str,
    generation: Option<u64>,
) -> io::Result<()> {
    let edition = edition.lock().expect("game server edition");
    let (mime, body) = match (method, path) {
        (Some("GET"), "/" | "/index.html") => ("text/html", edition.page.as_bytes().to_vec()),
        (Some("GET"), "/generation") => ("text/plain", edition.generation_message().into_bytes()),
        (Some("GET"), file) if file.starts_with("/__thrum/candidate/") => {
            let Some(data) = edition.serve_candidate(file)? else {
                return response(
                    &mut socket,
                    "404 Not Found",
                    "text/plain",
                    b"No pending build",
                );
            };
            data
        }
        (Some("GET"), "/resume") if generation == Some(edition.generation) => (
            "text/plain",
            edition.resume.as_deref().unwrap_or("").as_bytes().to_vec(),
        ),
        (Some("GET"), "/handoff") if generation == Some(edition.generation) => {
            if let Some(handoff) = &edition.handoff {
                ("application/json", handoff.as_bytes().to_vec())
            } else {
                return response(&mut socket, "204 No Content", "application/json", b"");
            }
        }
        (Some("GET"), "/replay") if generation == Some(edition.generation) => {
            if let Some(replay) = &edition.replay {
                ("application/octet-stream", replay.to_vec())
            } else {
                return response(
                    &mut socket,
                    "204 No Content",
                    "application/octet-stream",
                    b"",
                );
            }
        }
        (Some("GET"), "/game.js") => ("text/javascript", fs::read(edition.root.join("game.js"))?),
        (Some("GET"), script) if bindgen_snippet(script) => (
            "text/javascript",
            fs::read(edition.root.join(&script[1..]))?,
        ),
        (Some("GET"), "/sound/mix.wasm") if edition.sound.is_some() => (
            "application/wasm",
            fs::read(&edition.sound.as_ref().expect("sound").mix)?,
        ),
        (Some("GET"), script @ ("/sound/audio.mjs" | "/sound/port.mjs" | "/sound/worklet.mjs"))
            if edition.sound.is_some() =>
        {
            (
                "text/javascript",
                fs::read(
                    edition
                        .sound
                        .as_ref()
                        .expect("sound")
                        .scripts
                        .join(&script["/sound/".len()..]),
                )?,
            )
        }
        (Some("GET"), "/game_bg.wasm") => (
            "application/wasm",
            fs::read(edition.root.join("game_bg.wasm"))?,
        ),
        _ => return response(&mut socket, "404 Not Found", "text/plain", b"Not found"),
    };
    drop(edition);
    if mime == "text/html" {
        return response(
            &mut socket,
            "200 OK",
            mime,
            local.page(&String::from_utf8_lossy(&body)).as_bytes(),
        );
    }
    response(&mut socket, "200 OK", mime, &body)
}

fn receive_entry(
    mut reader: BufReader<&mut TcpStream>,
    edition: &Mutex<Edition>,
    headers: &crate::loopback::Headers,
    generation: Option<u64>,
) -> io::Result<()> {
    let Some(length) = headers.length.filter(|_| headers.local_origin) else {
        return response(
            reader.get_mut(),
            "400 Bad Request",
            "text/plain",
            b"Invalid scene entry",
        );
    };
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    if let Ok(value) = serde_json::from_slice::<Value>(&body)
        && let Some(record) = value["record"].as_str()
    {
        let mut edition = edition.lock().expect("game server edition");
        if generation == Some(edition.generation) {
            edition.latest = Some(record.to_owned());
            if let Some(warning) = value["warning"]
                .as_str()
                .filter(|text| !text.contains(['\n', '\r']))
            {
                let _reported = writeln!(io::stderr().lock(), "{warning}");
            }
        }
    }
    response(reader.get_mut(), "204 No Content", "text/plain", b"")
}

fn bindgen_snippet(path: &str) -> bool {
    path.strip_prefix("/snippets/").is_some_and(|script| {
        Path::new(script).extension().is_some_and(|ext| ext == "js")
            && !script.contains('%')
            && !script.contains('\\')
            && script
                .split('/')
                .all(|segment| !matches!(segment, "" | "." | ".."))
    })
}

fn response(socket: &mut TcpStream, status: &str, mime: &str, body: &[u8]) -> io::Result<()> {
    reply(socket, status, mime, body, None)
}

fn reply(
    socket: &mut TcpStream,
    status: &str,
    mime: &str,
    body: &[u8],
    update: Option<&str>,
) -> io::Result<()> {
    let mut header = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nCache-Control: no-store\r\nCross-Origin-Resource-Policy: same-origin\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: frame-ancestors 'self'\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n",
        body.len()
    );
    if let Some(update) = update {
        write!(header, "X-Thrum-Generation: {update}\r\n").expect("write to string");
    }
    header.push_str("\r\n");
    socket.write_all(header.as_bytes())?;
    socket.write_all(body)?;
    socket.shutdown(Shutdown::Write)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_game_page_sizes_the_audio_module_for_its_current_edition() {
        let page = GamePage {
            origin: None,
            tools_url: "null".into(),
            scene: String::new(),
            paused: false,
        };
        let module = SoundModule {
            slots: 336,
            mix: PathBuf::new(),
            scripts: PathBuf::new(),
        };
        let quiet = page.render(1, false, None).expect("a quiet page");
        assert!(quiet.contains("window.thrumSound = false"));
        let live = page
            .render(2, false, Some(&module))
            .expect("a page with sound");
        assert!(live.contains("window.thrumSound = true"));
        assert!(live.contains("sounds: 336"));
    }

    impl Server {
        pub(in crate::launch) fn at_rest(root: PathBuf) -> Self {
            let edition = Edition {
                pending: None,
                outcome: None,
                generation: 1,
                root,
                page: String::new(),
                replay: None,
                resume: None,
                handoff: None,
                latest: None,
                sound: None,
            };
            Self {
                dev_page: None,
                address: String::new(),
                edition: Arc::new(Mutex::new(edition)),
                stop: Arc::new(AtomicBool::new(false)),
                thread: None,
            }
        }
    }
}
