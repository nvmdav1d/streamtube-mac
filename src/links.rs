//! A single running instance: a second launch (e.g. with a YouTube link on the
//! command line) hands its argument to the first and exits.
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

/// Turns a `streamtube:` link back into the YouTube URL it wraps.
/// Accepts `streamtube://open?url=<encoded>`, `streamtube:https://…` and
/// `streamtube://www.youtube.com/watch?v=…`; anything else is returned unchanged.
pub fn normalize(arg: &str) -> String {
    let a = arg.trim().trim_matches('"');
    let Some(rest) = a.strip_prefix("streamtube:").or_else(|| a.strip_prefix("STREAMTUBE:")) else {
        return a.to_string();
    };
    let rest = rest.trim_start_matches('/');
    if let Some(q) = rest.strip_prefix("open?").or_else(|| rest.strip_prefix("open/?")) {
        if let Some(u) = q.split('&').find_map(|kv| kv.strip_prefix("url=")) {
            return crate::api::http::urldecode(u);
        }
        if let Some(v) = q.split('&').find_map(|kv| kv.strip_prefix("v=")) {
            return format!("https://www.youtube.com/watch?v={v}");
        }
    }
    if rest.starts_with("http:") || rest.starts_with("https:") {
        // "https:/www…" when a browser collapsed the slashes
        let (scheme, tail) = rest.split_once(':').unwrap_or(("https", ""));
        return format!("{scheme}://{}", tail.trim_start_matches('/'));
    }
    format!("https://{rest}")
}

fn port_file() -> std::path::PathBuf {
    crate::store::data_dir().join("instance")
}

/// Whether another copy of the app is running, going by the file it wrote at start.
pub fn other_instance_running() -> bool {
    let Ok(s) = std::fs::read_to_string(port_file()) else { return false };
    let pid = s.split_whitespace().nth(1).and_then(|p| p.parse::<u32>().ok());
    pid.is_some_and(|p| p != std::process::id() && process_alive(p))
}

/// Hands `arg` to an already running instance. True when one took it (this process should exit).
pub fn forward_to_running(arg: &str) -> bool {
    let Ok(s) = std::fs::read_to_string(port_file()) else { return false };
    let mut parts = s.split_whitespace();
    let (Some(port), pid) = (parts.next().and_then(|p| p.parse::<u16>().ok()), parts.next().and_then(|p| p.parse::<u32>().ok())) else {
        return false;
    };
    // the running instance only takes links that carry the secret from this file
    let token = parts.next().unwrap_or_default();
    // left over from an instance that has exited: don't wait for its closed port
    if pid.is_some_and(|p| !process_alive(p)) {
        return false;
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(400)) else { return false };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
    let _ = pid;
    if stream.write_all(format!("STREAMTUBE {token} {}\n", arg.replace('\n', " ")).as_bytes()).is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

/// Whether a process with this id is running.
pub(crate) fn process_alive(pid: u32) -> bool {
    // signal 0 only checks that the process exists (EPERM: it does, but isn't ours)
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    const EPERM: i32 = 1;
    // SAFETY: signal 0 delivers nothing
    i32::try_from(pid).is_ok_and(|pid| unsafe { kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(EPERM))
}

/// Listens for links from later launches; each arrives on the returned channel.
pub fn listen() -> Option<futures::channel::mpsc::UnboundedReceiver<String>> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    // Any local process can reach a loopback port, so a link is only taken with this
    // secret. It lives in the profile folder, which only this user can read.
    let token = new_token();
    std::fs::write(port_file(), format!("{port} {} {token}", std::process::id())).ok()?;
    let (tx, rx) = futures::channel::mpsc::unbounded();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            // a link is short; don't let another local process feed us endless bytes
            let mut reader = BufReader::new(std::io::Read::take(&stream, 16 * 1024));
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            // only our own launches speak this, and know the secret
            let Some(arg) = parse_request(&line, &token) else { continue };
            let _ = (&stream).write_all(b"ok\n");
            if tx.unbounded_send(arg.to_string()).is_err() {
                break;
            }
        }
    });
    Some(rx)
}

fn parse_request<'a>(line: &'a str, token: &str) -> Option<&'a str> {
    let payload = line.trim_end_matches(['\r', '\n']).strip_prefix("STREAMTUBE ")?;
    check_token(payload, token)
}

/// A random secret for the loopback link port.
fn new_token() -> String {
    use rand::Rng;
    let mut rng = rand::rng();
    (0..32).map(|_| format!("{:02x}", rng.random::<u8>())).collect()
}

/// The link after "<token> " when the token matches (compared in constant time).
fn check_token<'a>(rest: &'a str, token: &str) -> Option<&'a str> {
    let (given, arg) = rest.split_once(' ')?;
    let same = given.len() == token.len() && given.bytes().zip(token.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
    same.then_some(arg)
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn links_need_the_token() {
        let token = super::new_token();
        assert_eq!(token.len(), 64);
        assert_eq!(super::check_token(&format!("{token} https://youtu.be/abc"), &token), Some("https://youtu.be/abc"));
        assert_eq!(super::check_token("https://youtu.be/abc", &token), None);
        assert_eq!(super::check_token(&format!("{} https://youtu.be/abc", "0".repeat(64)), &token), None);
        assert_ne!(super::new_token(), token);
    }

    #[test]
    fn launch_without_a_url_is_forwarded_to_the_running_instance() {
        let token = super::new_token();
        assert_eq!(super::parse_request(&format!("STREAMTUBE {token} \n"), &token), Some(""));
        assert_eq!(super::parse_request(&format!("STREAMTUBE {token}\n"), &token), None);
    }

    #[test]
    fn alive() {
        assert!(super::process_alive(std::process::id()));
        assert!(!super::process_alive(u32::MAX - 1));
    }

    #[test]
    fn scheme_links() {
        assert_eq!(normalize("streamtube://open?url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3Dabc"), "https://www.youtube.com/watch?v=abc");
        assert_eq!(normalize("streamtube:https://youtu.be/abc"), "https://youtu.be/abc");
        assert_eq!(normalize("streamtube://https:/youtu.be/abc"), "https://youtu.be/abc");
        assert_eq!(normalize("streamtube://www.youtube.com/watch?v=abc"), "https://www.youtube.com/watch?v=abc");
        assert_eq!(normalize("https://youtu.be/abc"), "https://youtu.be/abc");
    }
}
