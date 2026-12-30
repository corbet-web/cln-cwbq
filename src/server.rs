//! The folder on a loopback port, answering as the host would: with the headers of `_headers`, so
//! the page runs under its own content policy. It serves only the bytes read by [`Folder`], so no
//! request can reach anything else on the machine.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::folder::Folder;
use crate::host::{Host, Resolved, content_type, percent_decode};
use crate::problem::Problem;

struct Served {
    folder: Arc<Folder>,
    host: Host,
}

/// Dropping the server ends the accept loop.
pub struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Status",
    }
}

fn respond(s: &mut TcpStream, status: u16, headers: &[(String, String)], body: &[u8], head: bool) {
    let mut out = format!(
        "HTTP/1.1 {status} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        reason(status),
        body.len()
    );
    for (name, value) in headers {
        // A line break would let a folder write its own response.
        if !name.contains(['\r', '\n']) && !value.contains(['\r', '\n']) {
            out.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    out.push_str("\r\n");
    let _ = s.write_all(out.as_bytes());
    if !head {
        let _ = s.write_all(body);
    }
    let _ = s.shutdown(Shutdown::Write);
}

fn serve_one(mut stream: TcpStream, served: &Served) {
    // A browser may open a connection it never uses; without a limit its thread would stay.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone.take(64 * 1024));
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() || line.is_empty() {
        return;
    }
    // The request headers are not needed; read them so that the browser's write completes.
    loop {
        let mut h = String::new();
        match reader.read_line(&mut h) {
            Ok(0) | Err(_) => break,
            Ok(_) if h.trim_end().is_empty() => break,
            Ok(_) => {}
        }
    }
    let mut words = line.split_whitespace();
    let method = words.next().unwrap_or("");
    let target = words.next().unwrap_or("/");
    let head = method == "HEAD";
    if method != "GET" && !head {
        respond(&mut stream, 405, &[], b"", head);
        return;
    }
    let path = percent_decode(target.split(['?', '#']).next().unwrap_or("/"));
    let mut headers = served.host.headers_for(&path);
    let has = |h: &[(String, String)], n: &str| h.iter().any(|(k, _)| k.eq_ignore_ascii_case(n));
    let (status, file) = match served.host.resolve(&served.folder, &path) {
        Resolved::File(f) => (200, Some(f)),
        Resolved::Redirect(status, to) => {
            headers.push(("Location".into(), to));
            respond(&mut stream, status, &headers, b"", head);
            return;
        }
        Resolved::NotFound => (
            404,
            served.folder.get("404.html").map(|_| "404.html".into()),
        ),
    };
    let body = file
        .as_deref()
        .and_then(|f| served.folder.get(f))
        .unwrap_or(b"not found");
    if !has(&headers, "content-type") {
        let kind = file.as_deref().map_or("text/plain", content_type);
        headers.push(("Content-Type".into(), kind.into()));
    }
    respond(&mut stream, status, &headers, body, head);
}

impl Server {
    pub fn start(folder: Arc<Folder>) -> Result<Self, Problem> {
        let fail = |e: std::io::Error| {
            Problem::new("server", "No local server could be started", e.to_string())
        };
        // Loopback only: the folder is not yet meant to be seen by anybody.
        let listener = TcpListener::bind("127.0.0.1:0").map_err(fail)?;
        let port = listener.local_addr().map_err(fail)?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let served = Arc::new(Served {
            host: Host::of(&folder),
            folder,
        });
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if flag.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(stream) = stream {
                    let served = served.clone();
                    std::thread::spawn(move || serve_one(stream, &served));
                }
            }
        });
        Ok(Self { port, stop })
    }

    /// `http://127.0.0.1:<port>`
    pub fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // One connection wakes the blocked accept so that the loop sees the flag.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(server: &Server, path: &str) -> String {
        let at = server.origin().trim_start_matches("http://").to_owned();
        let mut s = TcpStream::connect(at).expect("connect");
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
            .expect("write");
        let mut text = String::new();
        s.read_to_string(&mut text).expect("read");
        text
    }

    #[test]
    fn it_answers_like_the_host_and_keeps_to_the_folder() {
        let dir = std::env::temp_dir().join(format!("cwbq-serve-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("docs")).expect("dir");
        for (name, text) in [
            ("index.html", "home"),
            ("about.html", "about"),
            ("docs/index.html", "docs"),
            ("404.html", "gone"),
            ("_headers", "/*\n  X-Test: yes\n"),
            ("_redirects", "/old /about 301\n/p/* /docs/:splat 200\n"),
        ] {
            std::fs::write(dir.join(name), text).expect("file");
        }
        let server = Server::start(Arc::new(Folder::read(&dir).expect("folder"))).expect("server");
        let home = get(&server, "/");
        assert!(home.starts_with("HTTP/1.1 200") && home.ends_with("home"));
        assert!(home.contains("X-Test: yes") && home.contains("text/html"));
        assert!(get(&server, "/about").ends_with("about"));
        assert!(get(&server, "/docs").contains("Location: /docs/"));
        assert!(get(&server, "/about/").contains("Location: /about"));
        assert!(get(&server, "/old").contains("301"));
        assert!(get(&server, "/p/").ends_with("docs"));
        for hidden in ["/_headers", "/nothing", "/../etc/passwd", "/%2e%2e/x"] {
            let r = get(&server, hidden);
            assert!(r.starts_with("HTTP/1.1 404") && r.ends_with("gone"), "{r}");
        }
        std::fs::remove_dir_all(&dir).expect("clean");
    }
}
