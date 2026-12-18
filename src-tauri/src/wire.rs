//! Minimal HTTP/1.1 client for the Riot player-data and game-state APIs.
//!
//! Riot's gateway matches the `X-Riot-Client*` header names **case-sensitively**:
//! the same request with lowercased names is answered `400 INVALID_HEADERS`. Every
//! general-purpose Rust HTTP client lowercases header names by design (HTTP/2
//! requires it), so these requests are written out as raw request bytes over TLS.
//!
//! Two consequences keep this cheap: the auth header block is serialized once per
//! token refresh and reused for every request, and one keep-alive connection per
//! host is pooled, so a poll cycle costs no TLS handshake.

use std::sync::Arc;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use serde::de::DeserializeOwned;
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio_rustls::client::TlsStream;
use tokio_rustls::TlsConnector;

use crate::error::{Error, Result, Scope};

/// Read size for response bodies; responses here are a few KiB at most.
const READ_CHUNK: usize = 4096;
/// Refuse to buffer more than this before the response headers end.
const MAX_HEAD: usize = 16 * 1024;
/// Refuse to buffer more than this for a single response body.
const MAX_BODY: usize = 1024 * 1024;
/// Connect attempts per request: one pooled connection, then one fresh dial.
const ATTEMPTS: usize = 2;

/// Request method, kept as a string so the request bytes are allocation free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    Get,
    Post,
}

impl Method {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }
    }
}

/// A pooled keep-alive connection to one API host.
#[derive(Debug)]
struct Conn {
    stream: TlsStream<TcpStream>,
    host: String,
    buffer: Vec<u8>,
}

/// One HTTP response, body already de-chunked.
struct Response {
    status: u16,
    body: Vec<u8>,
    keep_alive: bool,
}

/// Status line and framing headers of a response.
struct Head {
    status: u16,
    content_length: Option<usize>,
    chunked: bool,
    keep_alive: bool,
}

/// Exact-case HTTP/1.1 client shared by every remote call of one token refresh.
pub struct Wire {
    tls: TlsConnector,
    /// Pre-serialized `Authorization`/`X-Riot-*`/`Accept`/`User-Agent` block.
    headers: Vec<u8>,
    conn: Mutex<Option<Conn>>,
}

/// The process crypto provider, or the only one compiled in.
fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    if let Some(provider) = rustls::crypto::CryptoProvider::get_default() {
        return provider.clone();
    }
    // `ring` reaches the tree through reqwest, so it is always available; the
    // deprecation only refers to post-quantum key exchange suites.
    #[allow(deprecated)]
    Arc::new(rustls::crypto::ring::default_provider())
}

impl std::fmt::Debug for Wire {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Wire")
            .field("header_bytes", &self.headers.len())
            .finish_non_exhaustive()
    }
}

impl Wire {
    /// Builds the client around an already serialized auth header block.
    pub fn new(headers: Vec<u8>) -> Result<Self> {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let provider = crypto_provider();
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| Error::Shape("tls protocol versions"))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Self {
            tls: TlsConnector::from(Arc::new(config)),
            headers,
            conn: Mutex::new(None),
        })
    }

    /// The serialized auth header block, in Riot casing.
    pub fn header_block(&self) -> &[u8] {
        &self.headers
    }

    /// `GET` a JSON document from `host`.
    pub async fn get<T: DeserializeOwned>(
        &self,
        scope: Scope,
        host: &str,
        path: &str,
    ) -> Result<T> {
        self.send(scope, host, Method::Get, path, None).await
    }

    /// `POST` a JSON body (the read-only name lookup) and decode the answer.
    pub async fn post<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        scope: Scope,
        host: &str,
        path: &str,
        body: &B,
    ) -> Result<T> {
        let body = serde_json::to_vec(body)?;
        self.send(
            scope,
            host,
            Method::Post,
            path,
            Some(("application/json", body)),
        )
        .await
    }

    /// `POST` a form-urlencoded body (the RSO token exchange) and decode the answer.
    pub async fn post_form<T: DeserializeOwned>(
        &self,
        scope: Scope,
        host: &str,
        path: &str,
        form: &[(&str, &str)],
    ) -> Result<T> {
        let body = crate::util::form_encode(form).into_bytes();
        self.send(
            scope,
            host,
            Method::Post,
            path,
            Some(("application/x-www-form-urlencoded", body)),
        )
        .await
    }

    async fn send<T: DeserializeOwned>(
        &self,
        scope: Scope,
        host: &str,
        method: Method,
        path: &str,
        body: Option<(&str, Vec<u8>)>,
    ) -> Result<T> {
        let request = self.request_bytes(
            host,
            method,
            path,
            body.as_ref()
                .map(|(content_type, bytes)| (*content_type, bytes.as_slice())),
        );
        let mut pool = self.conn.lock().await;
        let mut last_error = None;

        for attempt in 0..ATTEMPTS {
            if pool.as_ref().is_some_and(|conn| conn.host != host) {
                // A pooled socket only ever belongs to the host it dialed.
                *pool = None;
            }
            let mut conn = match pool.take() {
                Some(conn) => conn,
                None => self.connect(host).await?,
            };
            let exchange =
                tokio::time::timeout(crate::http::REQUEST_TIMEOUT, conn.exchange(&request)).await;
            match exchange {
                Err(_) => {
                    return Err(Error::Timeout {
                        path: path.to_string(),
                    })
                }
                Ok(Ok(response)) => {
                    if response.keep_alive {
                        *pool = Some(conn);
                    }
                    if !(200..300).contains(&response.status) {
                        return Err(Error::status(scope, response.status, path));
                    }
                    if response.body.is_empty() {
                        return Err(Error::Shape(crate::http::path_label(path)));
                    }
                    return Ok(serde_json::from_slice(&response.body)?);
                }
                // A pooled connection can be closed by the peer between polls:
                // redial once before giving up.
                Ok(Err(err)) if attempt + 1 < ATTEMPTS => last_error = Some(err),
                Ok(Err(err)) => return Err(err),
            }
        }

        Err(last_error.unwrap_or(Error::Shape("http request")))
    }

    fn request_bytes(
        &self,
        host: &str,
        method: Method,
        path: &str,
        body: Option<(&str, &[u8])>,
    ) -> Vec<u8> {
        let extra = body.map_or(0, |(_, bytes)| bytes.len());
        let mut out = Vec::with_capacity(96 + host.len() + path.len() + self.headers.len() + extra);
        out.extend_from_slice(method.as_str().as_bytes());
        out.push(b' ');
        out.extend_from_slice(path.as_bytes());
        out.extend_from_slice(b" HTTP/1.1\r\nHost: ");
        out.extend_from_slice(host.as_bytes());
        out.extend_from_slice(b"\r\n");
        out.extend_from_slice(&self.headers);
        if let Some((content_type, bytes)) = body {
            out.extend_from_slice(b"Content-Type: ");
            out.extend_from_slice(content_type.as_bytes());
            out.extend_from_slice(b"\r\nContent-Length: ");
            out.extend_from_slice(bytes.len().to_string().as_bytes());
            out.extend_from_slice(b"\r\n");
        }
        out.extend_from_slice(b"\r\n");
        if let Some((_, bytes)) = body {
            out.extend_from_slice(bytes);
        }
        out
    }

    async fn connect(&self, host: &str) -> Result<Conn> {
        let mut address = String::with_capacity(host.len() + 4);
        address.push_str(host);
        address.push_str(":443");
        let tcp = tokio::time::timeout(crate::http::CONNECT_TIMEOUT, TcpStream::connect(&address))
            .await
            .map_err(|_| Error::Timeout {
                path: address.clone(),
            })??;
        tcp.set_nodelay(true)?;
        let name =
            ServerName::try_from(host.to_string()).map_err(|_| Error::Shape("tls server name"))?;
        let stream = self.tls.connect(name, tcp).await?;
        Ok(Conn {
            stream,
            host: host.to_string(),
            buffer: Vec::with_capacity(READ_CHUNK),
        })
    }
}

impl Conn {
    async fn exchange(&mut self, request: &[u8]) -> Result<Response> {
        // A previously closed socket fails here; the caller redials once.
        self.buffer.clear();
        self.stream.write_all(request).await?;
        self.stream.flush().await?;
        self.read_response().await
    }

    async fn read_response(&mut self) -> Result<Response> {
        let head_end = loop {
            if let Some(position) = find(&self.buffer, b"\r\n\r\n") {
                break position;
            }
            if self.buffer.len() > MAX_HEAD {
                return Err(Error::Shape("http head too large"));
            }
            self.fill().await?;
        };
        let head = parse_head(&self.buffer[..head_end])?;
        let body_start = head_end + 4;

        let (body, keep_alive) = if head.status == 204 || head.status == 304 {
            (Vec::new(), head.keep_alive)
        } else if head.chunked {
            (self.read_chunked(body_start).await?, head.keep_alive)
        } else if let Some(length) = head.content_length {
            (self.read_sized(body_start, length).await?, head.keep_alive)
        } else {
            // No framing information: read to close, then redial next time.
            (self.read_to_close(body_start).await?, false)
        };

        Ok(Response {
            status: head.status,
            body,
            keep_alive,
        })
    }

    async fn read_sized(&mut self, start: usize, length: usize) -> Result<Vec<u8>> {
        if length > MAX_BODY {
            return Err(Error::Shape("http body too large"));
        }
        let end = start + length;
        while self.buffer.len() < end {
            self.fill().await?;
        }
        let body = self.buffer[start..end].to_vec();
        self.buffer.drain(..end);
        Ok(body)
    }

    async fn read_to_close(&mut self, start: usize) -> Result<Vec<u8>> {
        let mut chunk = [0u8; READ_CHUNK];
        loop {
            let read = self.stream.read(&mut chunk).await?;
            if read == 0 {
                break;
            }
            self.buffer.extend_from_slice(&chunk[..read]);
            if self.buffer.len() > MAX_BODY {
                return Err(Error::Shape("http body too large"));
            }
        }
        let body = self.buffer[start..].to_vec();
        self.buffer.clear();
        Ok(body)
    }

    async fn read_chunked(&mut self, start: usize) -> Result<Vec<u8>> {
        loop {
            if let Some((body, consumed)) = decode_chunked(&self.buffer[start..]) {
                let end = start + consumed;
                self.buffer.drain(..end);
                return Ok(body);
            }
            if self.buffer.len() > MAX_BODY {
                return Err(Error::Shape("http body too large"));
            }
            self.fill().await?;
        }
    }

    async fn fill(&mut self) -> Result<()> {
        let mut chunk = [0u8; READ_CHUNK];
        let read = self.stream.read(&mut chunk).await?;
        if read == 0 {
            return Err(Error::Shape("http connection closed"));
        }
        self.buffer.extend_from_slice(&chunk[..read]);
        Ok(())
    }
}

/// Parses the status line and the framing headers of a response head.
fn parse_head(raw: &[u8]) -> Result<Head> {
    let text = std::str::from_utf8(raw).map_err(|_| Error::Shape("http head not utf-8"))?;
    let mut lines = text.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or(Error::Shape("http status line"))?;
    let mut head = Head {
        status,
        content_length: None,
        chunked: false,
        keep_alive: true,
    };
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            head.content_length = value.parse::<usize>().ok();
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            head.chunked = value.eq_ignore_ascii_case("chunked");
        } else if name.eq_ignore_ascii_case("connection") {
            head.keep_alive = !value.eq_ignore_ascii_case("close");
        }
    }
    Ok(head)
}

/// Decodes a complete chunked body; `None` when more bytes are needed.
fn decode_chunked(data: &[u8]) -> Option<(Vec<u8>, usize)> {
    let mut position = 0;
    let mut out = Vec::new();
    loop {
        let line_end = position + find(&data[position..], b"\r\n")?;
        let size = std::str::from_utf8(&data[position..line_end])
            .ok()?
            .split(';')
            .next()?
            .trim();
        let size = usize::from_str_radix(size, 16).ok()?;
        position = line_end + 2;
        if size == 0 {
            // Terminating chunk; the empty line after it ends the body.
            let tail = find(&data[position..], b"\r\n")?;
            return Some((out, position + tail + 2));
        }
        let end = position.checked_add(size)?;
        if data.len() < end + 2 {
            return None;
        }
        out.extend_from_slice(&data[position..end]);
        position = end + 2;
    }
}

/// Offset of `needle` in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire() -> Wire {
        Wire::new(b"Authorization: Bearer t\r\n".to_vec()).unwrap()
    }

    #[test]
    fn request_bytes_keep_host_and_path_on_one_line() {
        let wire = wire();
        let request = wire.request_bytes("pd.eu.a.pvp.net", Method::Get, "/mmr/v1/players/x", None);
        let text = String::from_utf8(request).unwrap();
        assert!(
            text.starts_with("GET /mmr/v1/players/x HTTP/1.1\r\n"),
            "{text}"
        );
        assert!(text.contains("\r\nHost: pd.eu.a.pvp.net\r\n"), "{text}");
        assert!(text.ends_with("\r\n\r\n"), "{text}");
    }

    #[test]
    fn post_requests_carry_a_length_and_body() {
        let wire = wire();
        let request = wire.request_bytes(
            "pd.eu.a.pvp.net",
            Method::Post,
            "/name-service/v2/players",
            Some(("application/json", &br#"["a","b"]"#[..])),
        );
        let text = String::from_utf8(request).unwrap();
        assert!(text.starts_with("POST "), "{text}");
        assert!(text.contains("Content-Length: 9\r\n"), "{text}");
        assert!(text.ends_with("\r\n\r\n[\"a\",\"b\"]"), "{text}");
    }

    #[test]
    fn form_posts_carry_the_form_content_type() {
        let wire = wire();
        let body =
            crate::util::form_encode(&[("grant_type", "authorization_code"), ("code", "a b")]);
        let request = wire.request_bytes(
            "auth.riotgames.com",
            Method::Post,
            "/token",
            Some(("application/x-www-form-urlencoded", body.as_bytes())),
        );
        let text = String::from_utf8(request).unwrap();
        assert!(text.starts_with("POST /token HTTP/1.1\r\n"), "{text}");
        assert!(text.contains("Host: auth.riotgames.com\r\n"), "{text}");
        assert!(
            text.contains("Content-Type: application/x-www-form-urlencoded\r\n"),
            "{text}"
        );
        assert!(
            text.contains(&format!("Content-Length: {}\r\n", body.len())),
            "{text}"
        );
        assert!(
            text.ends_with("\r\n\r\ngrant_type=authorization_code&code=a+b"),
            "{text}"
        );
    }

    #[test]
    fn parse_head_reads_framing() {
        let head =
            parse_head(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: keep-alive\r\n\r\n")
                .unwrap();
        assert_eq!(head.status, 200);
        assert_eq!(head.content_length, Some(12));
        assert!(!head.chunked);
        assert!(head.keep_alive);

        let chunked = parse_head(
            b"HTTP/1.1 400 Bad\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
        )
        .unwrap();
        assert_eq!(chunked.status, 400);
        assert!(chunked.chunked);
        assert!(!chunked.keep_alive);

        assert!(parse_head(b"garbage\r\n\r\n").is_err());
    }

    #[test]
    fn decode_chunked_assembles_the_body() {
        let (body, consumed) = decode_chunked(b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n").unwrap();
        assert_eq!(body, b"hello world");
        assert_eq!(consumed, 26);
    }

    #[test]
    fn decode_chunked_waits_for_the_rest() {
        assert!(decode_chunked(b"5\r\nhel").is_none());
        assert!(decode_chunked(b"5\r\nhello\r\n6\r\n wor").is_none());
        assert!(decode_chunked(b"zz\r\n").is_none());
    }

    #[test]
    fn find_locates_the_header_terminator() {
        assert_eq!(find(b"a\r\n\r\nb", b"\r\n\r\n"), Some(1));
        assert_eq!(find(b"abc", b"\r\n\r\n"), None);
        assert_eq!(find(b"", b"\r\n"), None);
    }

    /// Opt-in check that the game-state probe reaches the right host with the
    /// right header casing. `cargo test -- --ignored live_` runs it.
    #[tokio::test]
    #[ignore = "needs a running, signed-in Valorant client and network access"]
    async fn live_state_probe_reaches_the_game_state_api() {
        let lockfile = crate::lockfile::read().await.unwrap();
        let http = crate::http::Http::new().unwrap();
        let local = crate::http::LocalAuth::new(&lockfile.password).unwrap();
        let (session, tokens) =
            crate::auth::refresh(&http, lockfile.port, &local, crate::util::unix_now())
                .await
                .unwrap();
        let version: serde_json::Value = http
            .assets_get(crate::endpoints::path::VERSION)
            .await
            .unwrap();
        let client_version = crate::assets::parse_version(&version).unwrap();
        let auth =
            crate::http::RiotAuth::new(&tokens.access, &tokens.entitlements, &client_version)
                .unwrap();
        let probe = http
            .glz_get::<serde_json::Value>(
                "eu",
                &crate::endpoints::path::coregame_player(&session.puuid),
                &auth,
            )
            .await;
        match probe {
            Ok(value) => assert!(value.get("MatchID").is_some(), "{value}"),
            // A 404 is the documented "not in a match" answer.
            Err(err) => assert!(err.is_not_found(), "unexpected glz failure: {err}"),
        }
    }
}
