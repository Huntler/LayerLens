//! What the tests of the updater share: a tiny web server on this computer, and folders to play in.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

/// A web server that knows a few paths; every other one is a 404. It ends with the test program.
pub struct Server {
    pub base: String,
}

impl Server {
    pub fn start(routes: Vec<(&'static str, Vec<u8>)>) -> Server {
        Server::serving(|_| routes.into_iter().map(|(p, b)| (p.to_string(), b)).collect())
    }

    /// Like [`Server::start`], for answers that name the server itself.
    pub fn serving(routes: impl FnOnce(&str) -> Vec<(String, Vec<u8>)>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        let routes = routes(&base);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream);
                let mut first = String::new();
                let mut line = String::new();
                let _ = reader.read_line(&mut first);
                while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                    line.clear();
                }
                let path = first.split_whitespace().nth(1).unwrap_or_default().split('?').next().unwrap_or_default().to_string();
                let found = routes.iter().find(|r| r.0 == path);
                let (status, body) = found.map_or(("404 Not Found", &[][..]), |r| ("200 OK", &r.1[..]));
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let mut stream = reader.into_inner();
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
            }
        });
        Server { base }
    }
}

/// A release as the API lists it, without assets.
pub fn release_json(tag: &str, draft: bool) -> String {
    format!(r#"{{"tag_name":"{tag}","draft":{draft},"body":"notes","html_url":"https://github.com/Huntler/LayerLens/releases","assets":[]}}"#)
}
