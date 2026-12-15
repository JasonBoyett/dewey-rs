//! The socket server: one thread per connection, one JSON request per line.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;

use dewey_core::{FileSystem, Request, Response, ServerMessage};

use crate::daemon::Daemon;
use crate::watch::WatchMsg;

/// Accepts connections forever. `watch_tx`, when given, is told about settings changes so the
/// watcher can follow new scan roots.
pub fn serve<F>(
    listener: UnixListener,
    daemon: Arc<Daemon<F>>,
    watch_tx: Option<Sender<WatchMsg>>,
) -> std::io::Result<()>
where
    F: FileSystem + 'static,
{
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let daemon = daemon.clone();
                let watch_tx = watch_tx.clone();
                thread::spawn(move || handle_client(s, daemon, watch_tx));
            }
            Err(e) => eprintln!("accept failed: {e}"),
        }
    }
    Ok(())
}

fn send(w: &mut impl Write, msg: &ServerMessage) -> std::io::Result<()> {
    let line = serde_json::to_string(msg).map_err(std::io::Error::other)?;
    w.write_all(line.as_bytes())?;
    w.write_all(b"\n")
}

fn handle_client<F: FileSystem>(stream: UnixStream, daemon: Arc<Daemon<F>>, watch_tx: Option<Sender<WatchMsg>>) {
    let Ok(read_half) = stream.try_clone() else { return };
    let mut out = stream;
    for line in BufReader::new(read_half).lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Request>(&line) {
            Ok(Request::Subscribe) => {
                // Register before acknowledging, so nothing published after the ack is missed.
                let events = daemon.hub().subscribe();
                if send(&mut out, &ServerMessage::Response(Response::Ok)).is_err() {
                    return;
                }
                for ev in events {
                    if send(&mut out, &ServerMessage::Event(ev)).is_err() {
                        return;
                    }
                }
                return;
            }
            Ok(req) => {
                let settings_changed = matches!(req, Request::UpdateSettings(_));
                let response = daemon.handle(req);
                if settings_changed {
                    if let Some(tx) = &watch_tx {
                        let _ = tx.send(WatchMsg::Reconfigure);
                    }
                }
                if send(&mut out, &ServerMessage::Response(response)).is_err() {
                    return;
                }
            }
            Err(e) => {
                let msg = ServerMessage::Response(Response::Error(format!("bad request: {e}")));
                if send(&mut out, &msg).is_err() {
                    return;
                }
            }
        }
    }
}
