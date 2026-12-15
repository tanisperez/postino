//! Opening the TCP connection with Happy Eyeballs (RFC 8305, #306).
//!
//! A host can resolve to several addresses, `localhost` to `::1` and `127.0.0.1` for example.
//! `ureq`'s own `TcpConnector` tries them one after the other and only moves on when an attempt
//! fails. A server that only listens on IPv4 makes that slow on Windows: the connection to
//! `[::1]:8080` is not refused at once but retried for about 21 seconds, and only then does
//! `127.0.0.1` get its turn.
//!
//! [`HappyEyeballs`] replaces it. It orders the addresses alternating their families, starts
//! the first attempt, and starts the next one when the previous attempt fails or
//! [`ATTEMPT_DELAY`] goes by without an answer. The first connection that opens wins; the
//! attempts still running are left to finish on their threads and their sockets are closed.
//!
//! `ureq` keeps its `TcpTransport` private, so [`TcpTransport`] here is a copy of it (MIT or
//! Apache-2.0, like `ureq`), without the caching of socket timeouts.

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::mpsc;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use postino_core::{SkipReason, SkippedAddress};
use ureq::Timeout;
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, ShutdownHandle,
    Transport,
};

/// How long an attempt runs alone before the next address is tried as well (RFC 8305,
/// section 5, recommends 250 ms).
pub(crate) const ATTEMPT_DELAY: Duration = Duration::from_millis(250);

/// The TCP step of the connector chain: `ureq`'s `TcpConnector` with Happy Eyeballs.
#[derive(Debug, Default)]
pub(crate) struct HappyEyeballs;

impl<In: Transport> Connector<In> for HappyEyeballs {
    type Out = Either<In, TcpTransport>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        // A SOCKS or test connection before this step overrides it, as in `TcpConnector`.
        if chained.is_some() {
            return Ok(chained.map(Either::A));
        }
        let config = details.config;
        let budget = details.timeout.not_zero().map(|after| *after);
        let addrs: Vec<SocketAddr> = details.addrs.iter().copied().collect();
        let started = Instant::now();
        let won =
            race(&addrs, budget, ATTEMPT_DELAY, connect_one).map_err(|error| match error {
                RaceError::Timeout => ureq::Error::Timeout(details.timeout.reason),
                RaceError::Io(error) if error.kind() == io::ErrorKind::TimedOut => {
                    ureq::Error::Timeout(Timeout::Connect)
                }
                RaceError::Io(error) => ureq::Error::Io(error),
            })?;
        crate::timing::connected(won.addr, started.elapsed(), won.skipped);
        let stream = won.value;
        if config.no_delay() {
            stream.set_nodelay(true)?;
        }
        log::trace!("connected to {:?}", stream.peer_addr().ok());
        let transport = TcpTransport {
            stream: Arc::new(Socket(stream)),
            buffers: LazyBuffers::new(config.input_buffer_size(), config.output_buffer_size()),
        };
        let handle: Weak<dyn ShutdownHandle> = Arc::downgrade(&transport.stream) as _;
        (details.register_shutdown)(handle)?;
        Ok(Some(Either::B(transport)))
    }
}

/// The socket of a [`TcpTransport`], shared (weakly) with the agent so that `Agent::shutdown`
/// can interrupt it.
#[derive(Debug)]
struct Socket(TcpStream);

impl ShutdownHandle for Socket {
    fn shutdown(&self) {
        // An error means the socket is already closed.
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

/// A plain TCP connection, as `ureq`'s own.
#[derive(Debug)]
pub(crate) struct TcpTransport {
    stream: Arc<Socket>,
    buffers: LazyBuffers,
}

/// `WouldBlock` is how some platforms report a socket timeout.
fn timed_out(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

impl Transport for TcpTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        let timeout = timeout.for_write();
        if timeout.after.is_zero() {
            return Err(ureq::Error::Timeout(timeout.reason));
        }
        let mut stream = &self.stream.0;
        stream.set_write_timeout(timeout.not_zero().map(|after| *after))?;
        let output = &self.buffers.output()[..amount];
        match stream.write_all(output) {
            Err(error) if timed_out(&error) => Err(ureq::Error::Timeout(timeout.reason)),
            result => Ok(result?),
        }
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        let timeout = timeout.for_read();
        if timeout.after.is_zero() {
            return Err(ureq::Error::Timeout(timeout.reason));
        }
        let limit = timeout.not_zero().map(|after| *after);
        let mut stream = &self.stream.0;
        stream.set_read_timeout(limit)?;
        let started = Instant::now();
        let input = self.buffers.input_append_buf();
        // Linux does not restart a socket read with a timeout that a signal interrupted: retry
        // with the time left, as `ureq` does.
        let amount = loop {
            match stream.read(input) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                    let Some(limit) = limit else {
                        return Err(error.into());
                    };
                    let left = limit.saturating_sub(started.elapsed());
                    if left.is_zero() {
                        return Err(ureq::Error::Timeout(timeout.reason));
                    }
                    stream.set_read_timeout(Some(left))?;
                }
                Err(error) if timed_out(&error) => {
                    return Err(ureq::Error::Timeout(timeout.reason));
                }
                result => break result?,
            }
        };
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    /// Whether a pooled connection can be reused: nothing to read and no error, without
    /// waiting.
    fn is_open(&mut self) -> bool {
        let mut stream = &self.stream.0;
        if stream.set_nonblocking(true).is_err() {
            return false;
        }
        let mut byte = [0];
        let open = matches!(stream.read(&mut byte), Err(error) if error.kind() == io::ErrorKind::WouldBlock);
        open && stream.set_nonblocking(false).is_ok()
    }
}

/// One connection attempt, limited to `timeout` when there is one.
fn connect_one(addr: SocketAddr, timeout: Option<Duration>) -> io::Result<TcpStream> {
    match timeout {
        Some(timeout) => TcpStream::connect_timeout(&addr, timeout.max(Duration::from_millis(1))),
        None => TcpStream::connect(addr),
    }
}

/// Why no address could be connected to.
#[derive(Debug)]
pub(crate) enum RaceError {
    /// The time budget ran out with attempts still running.
    Timeout,
    /// Every attempt failed; this is the error of the last one.
    Io(io::Error),
}

/// The connection that won a [`race`].
#[derive(Debug)]
pub(crate) struct Won<T> {
    /// The connection.
    pub value: T,
    /// The address it went to.
    pub addr: SocketAddr,
    /// The addresses tried before it, which failed or had not answered yet.
    pub skipped: Vec<SkippedAddress>,
}

/// Connects to the first of `addrs` that answers, the Happy Eyeballs way: in
/// [`interleave_families`] order, each attempt starting when the previous one failed or after
/// `delay`, whichever comes first. `budget` limits the whole race. `connect` gets the time left.
pub(crate) fn race<T, F>(
    addrs: &[SocketAddr],
    budget: Option<Duration>,
    delay: Duration,
    connect: F,
) -> Result<Won<T>, RaceError>
where
    T: Send + 'static,
    F: Fn(SocketAddr, Option<Duration>) -> io::Result<T> + Send + Sync + 'static,
{
    let started = Instant::now();
    let deadline = budget.map(|budget| started + budget);
    let left = move || deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
    let addrs = interleave_families(addrs);
    // One address needs no race, nor a thread.
    if let [addr] = addrs.as_slice() {
        return connect(*addr, budget)
            .map(|value| Won {
                value,
                addr: *addr,
                skipped: Vec::new(),
            })
            .map_err(RaceError::Io);
    }
    let connect = Arc::new(connect);
    let (sender, receiver) = mpsc::channel();
    let mut pending = addrs.into_iter();
    let mut running = 0usize;
    let mut last_error = None;
    // Every attempt started, in order: its address, when it began and how it failed.
    let mut attempts: Vec<(SocketAddr, Instant, Option<String>)> = Vec::new();
    let mut start_next =
        |running: &mut usize, attempts: &mut Vec<(SocketAddr, Instant, Option<String>)>| -> bool {
            let Some(addr) = pending.next() else {
                return false;
            };
            attempts.push((addr, Instant::now(), None));
            let connect = connect.clone();
            let sender = sender.clone();
            let timeout = left();
            std::thread::spawn(move || {
                // The receiver is gone once another attempt has won: this one is dropped.
                let _ = sender.send((addr, connect(addr, timeout)));
            });
            *running += 1;
            true
        };
    start_next(&mut running, &mut attempts);
    let mut next_at = Instant::now() + delay;
    loop {
        // Wait for an answer until the next attempt is due, or the deadline when every
        // address is already being tried.
        let now = Instant::now();
        let mut wait = next_at.saturating_duration_since(now);
        if let Some(deadline) = deadline {
            wait = wait.min(deadline.saturating_duration_since(now));
        }
        match receiver.recv_timeout(wait) {
            Ok((addr, Ok(value))) => {
                log::debug!("connected to {addr}");
                let now = Instant::now();
                let skipped = attempts
                    .iter()
                    .take_while(|(tried, ..)| *tried != addr)
                    .map(|(tried, began, failed)| SkippedAddress {
                        address: tried.to_string(),
                        reason: match failed {
                            Some(error) => SkipReason::Failed(error.clone()),
                            None => SkipReason::NoAnswer(now.duration_since(*began)),
                        },
                    })
                    .collect();
                return Ok(Won {
                    value,
                    addr,
                    skipped,
                });
            }
            Ok((addr, Err(error))) => {
                log::debug!("connection to {addr} failed: {error}");
                running -= 1;
                if let Some(attempt) = attempts.iter_mut().find(|(tried, ..)| *tried == addr) {
                    attempt.2 = Some(short_error(&error));
                }
                last_error = Some(error);
                // A failure starts the next attempt right away (RFC 8305, section 5).
                if start_next(&mut running, &mut attempts) {
                    next_at = Instant::now() + delay;
                } else if running == 0 {
                    return Err(RaceError::Io(last_error.unwrap_or_else(refused)));
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                    return Err(RaceError::Timeout);
                }
                if Instant::now() >= next_at {
                    start_next(&mut running, &mut attempts);
                    next_at = Instant::now() + delay;
                    if running == 0 {
                        return Err(RaceError::Io(last_error.unwrap_or_else(refused)));
                    }
                }
            }
            // Every sender is kept alive by `start_next`: this does not happen.
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(RaceError::Io(last_error.unwrap_or_else(refused)));
            }
        }
    }
}

/// The error of a failed attempt without the OS error number: "Connection refused" rather than
/// "Connection refused (os error 111)".
fn short_error(error: &io::Error) -> String {
    let text = error.to_string();
    match text.rfind(" (os error ") {
        Some(at) => text[..at].to_string(),
        None => text,
    }
}

fn refused() -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionRefused, "Connection refused")
}

/// `addrs` alternating address families, starting with the family of the first one, each
/// family in its own order (RFC 8305, section 4). `[::1, 127.0.0.1]` stays as it is,
/// `[v6a, v6b, v4a]` becomes `[v6a, v4a, v6b]`.
pub(crate) fn interleave_families(addrs: &[SocketAddr]) -> Vec<SocketAddr> {
    let Some(first) = addrs.first() else {
        return Vec::new();
    };
    let (mut preferred, mut other): (Vec<SocketAddr>, Vec<SocketAddr>) = addrs
        .iter()
        .copied()
        .partition(|addr| addr.is_ipv6() == first.is_ipv6());
    preferred.reverse();
    other.reverse();
    let mut ordered = Vec::with_capacity(addrs.len());
    while !preferred.is_empty() || !other.is_empty() {
        ordered.extend(preferred.pop());
        ordered.extend(other.pop());
    }
    ordered
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::Mutex;

    fn addr(text: &str) -> SocketAddr {
        text.parse().unwrap()
    }

    #[test]
    fn families_alternate_from_the_first_one() {
        let (v6a, v6b, v4a, v4b) = (
            addr("[::1]:80"),
            addr("[::2]:80"),
            addr("127.0.0.1:80"),
            addr("127.0.0.2:80"),
        );
        assert_eq!(
            interleave_families(&[v6a, v6b, v4a, v4b]),
            vec![v6a, v4a, v6b, v4b]
        );
        assert_eq!(interleave_families(&[v4a, v6a, v6b]), vec![v4a, v6a, v6b]);
        assert_eq!(interleave_families(&[v6a, v4a]), vec![v6a, v4a]);
        assert!(interleave_families(&[]).is_empty());
    }

    /// The case of #306: the first address hangs, the second answers. The race must not wait
    /// for the first one to give up.
    #[test]
    fn a_hanging_first_address_does_not_delay_the_second() {
        let hanging = addr("[::1]:8080");
        let answering = addr("127.0.0.1:8080");
        let started = Instant::now();
        let winner = race(
            &[hanging, answering],
            Some(Duration::from_secs(30)),
            Duration::from_millis(50),
            move |addr, _| {
                if addr == hanging {
                    std::thread::sleep(Duration::from_secs(5));
                    Err(io::Error::from(io::ErrorKind::TimedOut))
                } else {
                    Ok(addr)
                }
            },
        )
        .unwrap();
        assert_eq!(winner.value, answering);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(winner.skipped.len(), 1);
        assert_eq!(winner.skipped[0].address, "[::1]:8080");
        assert!(matches!(
            winner.skipped[0].reason,
            SkipReason::NoAnswer(waited) if waited >= Duration::from_millis(50)
        ));
    }

    #[test]
    fn a_refused_address_starts_the_next_one_at_once() {
        let refused_addr = addr("[::1]:8080");
        let answering = addr("127.0.0.1:8080");
        let started = Instant::now();
        let winner = race(
            &[refused_addr, answering],
            None,
            Duration::from_secs(10),
            move |addr, _| {
                if addr == refused_addr {
                    Err(refused())
                } else {
                    Ok(addr)
                }
            },
        )
        .unwrap();
        assert_eq!(winner.value, answering);
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(matches!(
            &winner.skipped[..],
            [SkippedAddress {
                reason: SkipReason::Failed(_),
                ..
            }]
        ));
    }

    #[test]
    fn the_first_address_wins_when_it_answers_in_time() {
        let tried = Arc::new(Mutex::new(Vec::new()));
        let log = tried.clone();
        let first = addr("[::1]:8080");
        let winner = race(
            &[first, addr("127.0.0.1:8080")],
            None,
            Duration::from_secs(10),
            move |addr, _| {
                log.lock().unwrap().push(addr);
                Ok(addr)
            },
        )
        .unwrap();
        assert_eq!(winner.value, first);
        assert!(winner.skipped.is_empty());
        assert_eq!(*tried.lock().unwrap(), vec![first]);
    }

    #[test]
    fn every_address_failing_reports_the_last_error() {
        let error = race(
            &[addr("[::1]:8080"), addr("127.0.0.1:8080")],
            None,
            Duration::from_millis(10),
            |_, _| -> io::Result<()> { Err(refused()) },
        )
        .unwrap_err();
        assert!(
            matches!(error, RaceError::Io(error) if error.kind() == io::ErrorKind::ConnectionRefused)
        );
    }

    #[test]
    fn the_budget_ends_the_race() {
        let started = Instant::now();
        let error = race(
            &[addr("[::1]:8080"), addr("127.0.0.1:8080")],
            Some(Duration::from_millis(200)),
            Duration::from_millis(50),
            |_, _| -> io::Result<()> {
                std::thread::sleep(Duration::from_secs(5));
                Err(refused())
            },
        )
        .unwrap_err();
        assert!(matches!(error, RaceError::Timeout));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn connects_to_a_real_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let open = listener.local_addr().unwrap();
        // Nothing listens on port 1 of the loopback: refused at once.
        let closed = addr("127.0.0.1:1");
        let stream = race(
            &[closed, open],
            Some(Duration::from_secs(5)),
            ATTEMPT_DELAY,
            connect_one,
        )
        .unwrap();
        assert_eq!(stream.value.peer_addr().unwrap(), open);
        assert_eq!(stream.addr, open);
    }
}
