//! Independent one-shot request lane. It never enters the producer runtime
//! before acknowledging a bounded hardware call.
use super::socket;
use nacre_protocol::{framing, ErrorCode, Failure, Message, Reply, MAX_FRAME};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::{
        io::AsRawFd,
        net::{UnixListener, UnixStream},
    },
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

pub(super) struct Server {
    stop: Arc<AtomicBool>,
    // A duplicate of the listening socket, kept only to shut it down in stop().
    wake: UnixListener,
    thread: Option<JoinHandle<crate::Result<()>>>,
}

impl Server {
    pub(super) fn start(
        mut cleanup: socket::FastListener,
        requests: mpsc::Sender<Message>,
        audio: super::audio::Handle,
        safe_mode: bool,
    ) -> crate::Result<Self> {
        let listener = cleanup.take()?;
        let wake = listener.try_clone()?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let thread = thread::Builder::new()
            .name("nacre-fast-daemon".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                let _cleanup = cleanup;
                run(listener, thread_stop, requests, audio, safe_mode)
            })?;
        Ok(Self {
            stop,
            wake,
            thread: Some(thread),
        })
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Shutting down the listening socket returns the blocked accept even when
        // its path is gone or taken over; connecting to the path would not.
        let _ = nix::sys::socket::shutdown(self.wake.as_raw_fd(), nix::sys::socket::Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            match thread.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::warn!(%error, "Fast request lane stopped with an error"),
                Err(_) => tracing::warn!("Fast request lane panicked"),
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    listener: UnixListener,
    stop: Arc<AtomicBool>,
    requests: mpsc::Sender<Message>,
    audio: super::audio::Handle,
    safe_mode: bool,
) -> crate::Result<()> {
    let mut failing = false;
    loop {
        let (mut stream, _) = match listener.accept() {
            Ok(connection) => connection,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) if stop.load(Ordering::Acquire) => break,
            Err(error) if socket::retry_accept("fast", &error, &mut failing) => {
                thread::sleep(socket::ACCEPT_RETRY);
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        failing = false;
        if stop.load(Ordering::Acquire) {
            break;
        }
        let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
        let response = handle(&mut stream, &requests, &audio, safe_mode);
        if let Err(error) = response {
            tracing::debug!(%error, "One-shot daemon request failed");
        }
    }
    Ok(())
}

fn handle(
    stream: &mut UnixStream,
    requests: &mpsc::Sender<Message>,
    audio: &super::audio::Handle,
    safe_mode: bool,
) -> crate::Result<()> {
    let started = Instant::now();
    let peer = nix::sys::socket::getsockopt(stream, nix::sys::socket::sockopt::PeerCredentials)?;
    socket::check_uid(peer.uid())?;
    let frame = read_frame(stream)?;
    let message = framing::decode(&frame)?;
    let (id, reply, method) = match message {
        Message::FastCall { id, m, .. } if m == "daemon.ping" => (
            id,
            Reply::Ok {
                ok: serde_json::Value::Null,
            },
            m,
        ),
        request @ Message::FastCall { .. } => {
            let Message::FastCall { id, m, .. } = &request else {
                unreachable!()
            };
            let id = id.clone();
            let method = m.clone();
            let reject = if safe_mode && m != "daemon.ping" {
                Some(Failure::new(
                    ErrorCode::PermissionDenied,
                    "Hardware actions are disabled in safe mode",
                    false,
                ))
            } else if m == "audio.step" && !audio.connected() {
                Some(Failure::new(
                    ErrorCode::Unavailable,
                    "Audio backend is unavailable",
                    false,
                ))
            } else {
                None
            };
            if let Some(err) = reject {
                (id, Reply::Err { err }, method)
            } else if method == "audio.step" {
                let Message::FastCall { p, .. } = &request else {
                    unreachable!()
                };
                let step =
                    serde_json::from_value::<nacre_protocol::pill_controls::VolumeStep>(p.clone())
                        .map_err(|_| {
                            Failure::new(ErrorCode::Validation, "Invalid audio step", false)
                        })?;
                let delta = match step.direction {
                    nacre_protocol::pill_controls::VolumeDirection::Up => 0.05,
                    nacre_protocol::pill_controls::VolumeDirection::Down => -0.05,
                };
                if audio.send(super::audio::Command::Step {
                    delta,
                    key_ms: step.key_ms,
                    reply: None,
                }) {
                    (
                        id,
                        Reply::Ok {
                            ok: json!({"changed":true}),
                        },
                        method,
                    )
                } else {
                    (
                        id,
                        Reply::Err {
                            err: Failure::new(
                                ErrorCode::Unavailable,
                                "Audio client is stopping",
                                true,
                            ),
                        },
                        method,
                    )
                }
            } else {
                match requests.try_send(request) {
                    Ok(()) => (
                        id,
                        Reply::Ok {
                            ok: json!({"changed":true}),
                        },
                        method,
                    ),
                    Err(mpsc::error::TrySendError::Full(_)) => (
                        id,
                        Reply::Err {
                            err: Failure::new(ErrorCode::Busy, "Fast request queue is full", true),
                        },
                        method,
                    ),
                    Err(mpsc::error::TrySendError::Closed(_)) => (
                        id,
                        Reply::Err {
                            err: Failure::new(
                                ErrorCode::Unavailable,
                                "Fast request lane is stopping",
                                true,
                            ),
                        },
                        method,
                    ),
                }
            }
        }
        _ => {
            write_message(
                stream,
                &Message::Error {
                    err: Failure::new(ErrorCode::InvalidRequest, "Expected one-shot call", false),
                },
            )?;
            return Ok(());
        }
    };
    write_message(stream, &Message::Ret { id, reply })?;
    if std::env::var_os("NACRE_FAST_TRACE").is_some() {
        tracing::info!(
            method,
            server_us = started.elapsed().as_micros(),
            "FAST_CALL"
        );
    }
    Ok(())
}

fn read_frame(stream: &mut UnixStream) -> crate::Result<Vec<u8>> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut frame = Vec::with_capacity(256);
    let bytes = reader
        .by_ref()
        .take((MAX_FRAME + 1) as u64)
        .read_until(b'\n', &mut frame)?;
    if bytes == 0 || bytes > MAX_FRAME || frame.last() != Some(&b'\n') {
        return Err("Invalid one-shot request frame".into());
    }
    frame.pop();
    Ok(frame)
}

fn write_message(stream: &mut UnixStream, message: &Message) -> crate::Result<()> {
    stream.write_all(&framing::encode(message)?)?;
    stream.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nacre_protocol::Id;
    use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::{fs::PermissionsExt, net::UnixListener as StdListener},
    };

    fn exchange(path: &std::path::Path, request: &Message) -> Message {
        let mut stream = UnixStream::connect(path).unwrap();
        let peer = getsockopt(&stream, PeerCredentials).unwrap();
        assert_eq!(peer.uid(), nix::unistd::getuid().as_raw());
        stream
            .write_all(&framing::encode(request).unwrap())
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        framing::decode(line.trim_end().as_bytes()).unwrap()
    }

    /// Drops a started server on a helper thread so a regression fails instead of hanging.
    fn assert_drop_is_prompt(prepare: impl FnOnce(&std::path::Path)) -> crate::Result<()> {
        let temp = tempfile::tempdir()?;
        let directory = temp.path().join("nacre");
        std::fs::create_dir(&directory)?;
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))?;
        let main_path = directory.join("daemon.sock");
        let _main = StdListener::bind(&main_path)?;
        std::fs::set_permissions(&main_path, std::fs::Permissions::from_mode(0o600))?;
        let fast_path = socket::fast_path_for(&main_path)?;
        let listener = socket::FastListener::acquire(&main_path)?;
        let (send, _receive) = mpsc::channel(4);
        let (audio, _commands) = super::super::audio::Handle::fake(|_| Ok(()));
        let server = Server::start(listener, send, audio, false)?;
        // Let the thread block in accept().
        thread::sleep(Duration::from_millis(100));
        prepare(&fast_path);
        let (done, finished) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let started = Instant::now();
            drop(server);
            let _ = done.send(started.elapsed());
        });
        let elapsed = finished
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "dropping the fast server hung")?;
        assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
        Ok(())
    }

    #[test]
    fn dropping_the_server_after_its_socket_file_was_unlinked_is_prompt() -> crate::Result<()> {
        assert_drop_is_prompt(|path| std::fs::remove_file(path).unwrap())
    }

    #[test]
    fn dropping_the_server_after_another_listener_took_the_path_is_prompt() -> crate::Result<()> {
        let taker = std::sync::Mutex::new(None);
        let result = assert_drop_is_prompt(|path| {
            std::fs::remove_file(path).unwrap();
            *taker.lock().unwrap() = Some(StdListener::bind(path).unwrap());
        });
        drop(taker);
        result
    }

    #[test]
    fn one_shot_ping_is_direct_and_hardware_calls_are_queued() -> crate::Result<()> {
        let temp = tempfile::tempdir()?;
        let directory = temp.path().join("nacre");
        std::fs::create_dir(&directory)?;
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))?;
        let main_path = directory.join("daemon.sock");
        let _main = StdListener::bind(&main_path)?;
        std::fs::set_permissions(&main_path, std::fs::Permissions::from_mode(0o600))?;
        let fast_path = socket::fast_path_for(&main_path)?;
        let listener = socket::FastListener::acquire(&main_path)?;
        let (send, mut receive) = mpsc::channel(4);
        let (audio, commands) = super::super::audio::Handle::fake(|_| Ok(()));
        let server = Server::start(listener, send, audio, false)?;

        assert_eq!(
            exchange(
                &fast_path,
                &Message::FastCall {
                    proto: nacre_protocol::VERSION,
                    id: Id::Integer(1),
                    m: "daemon.ping".into(),
                    p: json!({}),
                },
            ),
            Message::Ret {
                id: Id::Integer(1),
                reply: Reply::Ok {
                    ok: serde_json::Value::Null
                },
            }
        );
        let queued = Message::FastCall {
            proto: nacre_protocol::VERSION,
            id: Id::Integer(2),
            m: "brightness.adjust".into(),
            p: json!({"delta":5}),
        };
        assert_eq!(
            exchange(&fast_path, &queued),
            Message::Ret {
                id: Id::Integer(2),
                reply: Reply::Ok {
                    ok: json!({"changed":true})
                },
            }
        );
        assert_eq!(receive.blocking_recv(), Some(queued));
        let audio = Message::FastCall {
            proto: nacre_protocol::VERSION,
            id: Id::Integer(3),
            m: "audio.step".into(),
            p: json!({"direction":"up","key_ms":99}),
        };
        assert_eq!(
            exchange(&fast_path, &audio),
            Message::Ret {
                id: Id::Integer(3),
                reply: Reply::Ok {
                    ok: json!({"changed":true})
                },
            }
        );
        assert_eq!(commands.lock().unwrap().as_slice(), ["step 0.05"]);
        drop(server);
        assert!(!fast_path.exists());
        Ok(())
    }
}
