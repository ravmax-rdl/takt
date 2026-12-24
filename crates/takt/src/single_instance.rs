//! One takt per user. A second launch asks the first to show its window and
//! exits, instead of starting a second sync process on the same cache.
//!
//! The first instance listens on a local socket (a named pipe on Windows, a
//! socket file elsewhere) named after the user. A newcomer that can connect
//! sends `show` and leaves. The message carries no data, so anything that can
//! reach the socket can at worst make takt raise its window.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};

use async_channel::{Receiver, Sender};
use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Stream};

const SHOW: &str = "show";

/// What starting takt found.
pub enum Instance {
    /// This is the first takt. Each message on the receiver is a request from
    /// a later launch to show the window.
    Primary(Receiver<()>),
    /// Another takt is running and was asked to show its window. Exit.
    Existing,
    /// The socket cannot be used (logged); run without single-instance.
    Unavailable,
}

/// The socket name for the signed-in user.
pub fn name_for_user() -> String {
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default();
    let user: String = user
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("takt-{user}")
}

fn connect(name: &str) -> std::io::Result<Stream> {
    Stream::connect(name.to_ns_name::<GenericNamespaced>()?)
}

fn ask_to_show(name: &str) -> bool {
    match connect(name) {
        Ok(mut stream) => stream
            .write_all(format!("{SHOW}\n").as_bytes())
            .and_then(|()| stream.flush())
            .is_ok(),
        Err(_) => false,
    }
}

/// Becomes the first instance, or asks the running one to show itself.
pub fn acquire(name: &str) -> Instance {
    if ask_to_show(name) {
        return Instance::Existing;
    }
    let listener = (|| {
        ListenerOptions::new()
            // A socket file a crashed takt left behind is replaced.
            .try_overwrite(true)
            .name(name.to_ns_name::<GenericNamespaced>()?)
            .create_sync()
    })();
    match listener {
        Ok(listener) => {
            let (shows, receiver) = async_channel::unbounded();
            std::thread::Builder::new()
                .name("takt-single-instance".into())
                .spawn(move || serve(listener, &shows))
                .map(|_| Instance::Primary(receiver))
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "cannot start the single-instance listener");
                    Instance::Unavailable
                })
        }
        // Two takts started at the same moment: the other one got the socket first.
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            if ask_to_show(name) {
                Instance::Existing
            } else {
                tracing::warn!(%error, "the single-instance socket is taken");
                Instance::Unavailable
            }
        }
        Err(error) => {
            tracing::warn!(%error, "cannot listen for a second takt");
            Instance::Unavailable
        }
    }
}

fn serve(listener: LocalSocketListener, shows: &Sender<()>) {
    for connection in listener.incoming() {
        let Ok(connection) = connection else { continue };
        // A client that connects and says nothing must not keep the next
        // launch waiting, so each one is read on its own thread.
        let shows = shows.clone();
        let _ = std::thread::Builder::new()
            .name("takt-single-instance-client".into())
            .spawn(move || {
                let mut line = String::new();
                // At most 16 bytes: the only valid message is "show\n".
                let mut reader = BufReader::new(connection).take(16);
                if reader.read_line(&mut line).is_ok() && line.trim() == SHOW {
                    let _ = shows.try_send(());
                }
            });
    }
}

type LocalSocketListener = interprocess::local_socket::Listener;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn unique_name() -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        format!("takt-test-{}-{nanos}", std::process::id())
    }

    #[test]
    fn the_second_launch_asks_the_first_to_show_and_leaves() {
        let name = unique_name();
        let Instance::Primary(shows) = acquire(&name) else {
            panic!("the first launch must become the primary instance");
        };
        assert!(shows.try_recv().is_err());
        assert!(matches!(acquire(&name), Instance::Existing));
        assert!(matches!(acquire(&name), Instance::Existing));
        let received = (0..100).any(|_| {
            if shows.try_recv().is_ok() {
                true
            } else {
                std::thread::sleep(Duration::from_millis(20));
                false
            }
        });
        assert!(received, "the primary instance heard the second launch");
    }

    #[test]
    fn a_connection_that_says_nothing_does_not_block_the_next_launch() {
        let name = unique_name();
        let Instance::Primary(shows) = acquire(&name) else {
            panic!("the first launch must become the primary instance");
        };
        // Connects and then neither writes nor closes.
        let _stuck = connect(&name).unwrap();
        assert!(matches!(acquire(&name), Instance::Existing));
        let received = (0..100).any(|_| {
            if shows.try_recv().is_ok() {
                true
            } else {
                std::thread::sleep(Duration::from_millis(20));
                false
            }
        });
        assert!(received, "the primary instance heard the second launch");
    }

    #[test]
    fn names_are_per_user_and_safe() {
        let name = name_for_user();
        assert!(name.starts_with("takt-"));
        assert!(
            name.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }
}
