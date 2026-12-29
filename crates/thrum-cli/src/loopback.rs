//! The game page and the tools page each own one loopback authority and
//! one launch key. Neither the marker, a URL nor the agent protocol carries it.
use std::io::{self, BufRead, Read};

pub(crate) struct Loopback {
    numeric: String,
    named: String,
    bearer: String,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent fields of an HTTP request"
)]
pub(crate) struct Headers {
    pub(crate) local_origin: bool,
    pub(crate) length: Option<usize>,
    pub(crate) dev_poll: bool,
    pub(crate) dev_joins: bool,
    pub(crate) authorized: bool,
    pub(crate) attach: bool,
}

impl Loopback {
    pub(crate) fn new(port: u16) -> io::Result<Self> {
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(io::Error::other)?;
        let bytes = u128::from_le_bytes(random);
        Ok(Self {
            numeric: format!("127.0.0.1:{port}"),
            named: format!("localhost:{port}"),
            bearer: format!("Bearer {bytes:032x}"),
        })
    }

    pub(crate) fn page(&self, document: &str) -> String {
        document.replace("__THRUM_AUTHORIZATION__", &self.bearer)
    }

    pub(crate) fn credential(&self) -> &str {
        &self.bearer
    }

    /// Reject ambiguous framing, repeated authority fields and unterminated
    /// blocks. The actual listening port is never taken from the request.
    pub(crate) fn headers(
        &self,
        reader: &mut impl BufRead,
        limit: usize,
    ) -> io::Result<Option<Headers>> {
        self.read_headers(reader, limit, None)
    }

    /// The tools document opens on a second port. Only the exact game
    /// paired at startup can initiate that browser navigation.
    pub(crate) fn read_headers(
        &self,
        reader: &mut impl BufRead,
        limit: usize,
        opener: Option<&str>,
    ) -> io::Result<Option<Headers>> {
        let mut result = Headers {
            local_origin: false,
            length: None,
            dev_poll: false,
            dev_joins: false,
            authorized: false,
            attach: false,
        };
        let mut authority = None;
        let mut origin = None;
        let mut site = None;
        let mut referer = None;
        let mut navigation = None;
        let mut document = None;
        let mut line = String::new();
        for _ in 0..96 {
            line.clear();
            (&mut *reader).take(8192).read_line(&mut line)?;
            if line == "\r\n" {
                let Some(host) = authority else {
                    return Ok(None);
                };
                if site == Some(true)
                    && !(origin.is_none()
                        && opener.is_some()
                        && referer == Some(true)
                        && navigation == Some(true)
                        && document == Some(true))
                {
                    return Ok(None);
                }
                if let Some(sent) = origin {
                    if sent != host {
                        return Ok(None);
                    }
                    result.local_origin = true;
                }
                return Ok(Some(result));
            }
            if !line.ends_with("\r\n") {
                return Ok(None);
            }
            let Some((name, value)) = line.split_once(':') else {
                return Ok(None);
            };
            if name.is_empty()
                || name
                    .bytes()
                    .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
            {
                return Ok(None);
            }
            let value = value.trim_matches([' ', '\t', '\r', '\n']);
            if name.eq_ignore_ascii_case("host") {
                let Some(host) = self.host(value) else {
                    return Ok(None);
                };
                if authority.replace(host).is_some() {
                    return Ok(None);
                }
            } else if name.eq_ignore_ascii_case("origin") {
                let Some(host) = value
                    .strip_prefix("http://")
                    .and_then(|host| self.host(host))
                else {
                    return Ok(None);
                };
                if origin.replace(host).is_some() {
                    return Ok(None);
                }
            } else if name.eq_ignore_ascii_case("sec-fetch-site") {
                if !matches!(value, "same-origin" | "none" | "same-site")
                    || site.replace(value == "same-site").is_some()
                {
                    return Ok(None);
                }
            } else if name.eq_ignore_ascii_case("referer") {
                if referer.replace(Some(value) == opener).is_some() {
                    return Ok(None);
                }
            } else if name.eq_ignore_ascii_case("sec-fetch-mode") {
                if navigation.replace(value == "navigate").is_some() {
                    return Ok(None);
                }
            } else if name.eq_ignore_ascii_case("sec-fetch-dest") {
                if document.replace(value == "document").is_some() {
                    return Ok(None);
                }
            } else if name.eq_ignore_ascii_case("authorization") {
                if result.authorized || value != self.bearer {
                    return Ok(None);
                }
                result.authorized = true;
            } else if name.eq_ignore_ascii_case("x-thrum-client") {
                result.attach = value == "mcp";
            } else if name.eq_ignore_ascii_case("x-thrum-dev") {
                result.dev_poll = value == "poll";
            } else if name.eq_ignore_ascii_case("x-thrum-page") {
                result.dev_joins = value == "new";
            } else if name.eq_ignore_ascii_case("content-length") {
                let Ok(length) = value.parse::<usize>() else {
                    return Ok(None);
                };
                if length > limit || result.length.replace(length).is_some() {
                    return Ok(None);
                }
            } else if name.eq_ignore_ascii_case("transfer-encoding") {
                return Ok(None);
            }
        }
        Ok(None)
    }

    fn host(&self, value: &str) -> Option<&str> {
        [self.numeric.as_str(), self.named.as_str()]
            .into_iter()
            .find(|name| name.eq_ignore_ascii_case(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_paired_game_can_navigate_to_the_other_loopback_port() -> io::Result<()> {
        let tools = Loopback::new(9412)?;
        let game = "http://127.0.0.1:9413/";
        let request = format!(
            "Host: 127.0.0.1:9412\r\nSec-Fetch-Site: same-site\r\nSec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document\r\nReferer: {game}\r\n\r\n"
        );
        assert!(
            tools
                .read_headers(&mut request.as_bytes(), 64, Some(game))?
                .is_some()
        );
        // No route that lacks a paired opener can borrow this permission.
        assert!(tools.headers(&mut request.as_bytes(), 64)?.is_none());
        for other in [
            request.replace("9413", "9414"),
            request.replace("navigate", "cors"),
            request.replace("document", "iframe"),
            request.replace("Referer:", "Unknown:"),
            request.replace("Referer:", "Origin: http://127.0.0.1:9412\r\nReferer:"),
            request.replace("same-site", "cross-site"),
            request.replace("Referer:", "Referer: http://127.0.0.1:9414/\r\nReferer:"),
        ] {
            assert!(
                tools
                    .read_headers(&mut other.as_bytes(), 64, Some(game))?
                    .is_none()
            );
        }
        Ok(())
    }

    #[test]
    fn only_a_single_local_origin_and_this_launch_can_control_the_page() -> io::Result<()> {
        let here = Loopback::new(9412)?;
        let other = Loopback::new(9412)?;
        let ok = |headers: &str| -> bool {
            let text = format!("{headers}\r\n");
            here.headers(&mut text.as_bytes(), 64).unwrap().is_some()
        };
        for refused in [
            "",
            "Host: example.invalid:9412\r\n",
            "Host: localhost:9411\r\n",
            "Host: localhost:9412\r\nHost: localhost:9412\r\n",
            "Host: 127.0.0.1:9412\r\nOrigin: http://localhost:9412\r\n",
            "Host: 127.0.0.1:9412\r\nOrigin: null\r\n",
            "Host: localhost:9412\r\nSec-Fetch-Site: cross-site\r\n",
            "Host: localhost:9412\r\nSec-Fetch-Site: same-site\r\n",
            "Host: localhost:9412\r\nContent-Length: 1\r\nContent-Length: 1\r\n",
            "Host: localhost:9412\r\nTransfer-Encoding: chunked\r\n",
            "Host: localhost:9412\r\nContent-Length: 65\r\n",
            "Host: localhost:9412\r\nBroken\r\n",
        ] {
            assert!(!ok(refused), "{refused:?}");
        }
        assert!(ok("Host: localhost:9412\r\nSec-Fetch-Site: none\r\n"));
        assert!(!ok(&format!(
            "Host: localhost:9412\r\nAuthorization: {}\r\n",
            other.credential()
        )));
        let poll = format!(
            "host: 127.0.0.1:9412\r\nOrigin: http://127.0.0.1:9412\r\nSec-Fetch-Site: same-origin\r\nAuthorization: {}\r\nContent-Length: 64\r\n\r\n",
            here.credential()
        );
        let accepted = here.headers(&mut poll.as_bytes(), 64)?.unwrap();
        assert!(accepted.local_origin && accepted.authorized && accepted.length == Some(64));
        Ok(())
    }
}
