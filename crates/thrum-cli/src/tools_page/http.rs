//! Response headers shared by polling, replay and static page requests.
use std::{
    io::{self, Write as _},
    net::TcpStream,
};

pub(super) fn reply(
    socket: &mut TcpStream,
    status: &str,
    mime: &str,
    body: &str,
) -> io::Result<()> {
    reply_bytes(socket, status, mime, body.as_bytes())
}

pub(super) fn reply_bytes(
    socket: &mut TcpStream,
    status: &str,
    mime: &str,
    body: &[u8],
) -> io::Result<()> {
    write!(
        socket,
        "HTTP/1.1 {status}\r\nConnection: close\r\nCache-Control: no-store\r\nCross-Origin-Resource-Policy: same-origin\r\nContent-Type: {mime}\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'self'; frame-ancestors 'none'\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )?;
    socket.write_all(body)
}
