//! Measuring the phases of a request (#310): name resolution, TCP connection and TLS handshake.
//!
//! `ureq` runs the resolver and the connector chain on the thread that sends the request, so
//! the steps record into a thread local [`Phases`] that [`begin`] clears before the request and
//! [`take`] reads after it. An agent is shared by the requests of a client, so the phases
//! cannot live in it. A request on a pooled connection runs no step at all: its phases stay
//! empty, which is how a reused connection is told apart.

use std::cell::RefCell;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use postino_core::SkippedAddress;
use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{ConnectionDetails, Connector, NextTimeout, Transport};

/// What the connection steps of one request measured. Every connection the request opened
/// adds to it: a redirect to another host, or a TLS fallback that connects again.
#[derive(Debug, Default)]
pub(crate) struct Phases {
    pub dns: Duration,
    pub connect: Duration,
    pub tls: Duration,
    /// How many TCP connections were opened.
    pub connections: usize,
    /// How many of them got a TLS handshake.
    pub handshakes: usize,
    /// The address of the last connection.
    pub address: Option<SocketAddr>,
    /// The addresses left for another one, over every connection.
    pub skipped: Vec<SkippedAddress>,
    /// When the last TCP connection opened, until its TLS step ends.
    tcp_ready: Option<Instant>,
}

thread_local! {
    static PHASES: RefCell<Phases> = RefCell::default();
}

/// Starts measuring a request on this thread.
pub(crate) fn begin() {
    PHASES.with(|phases| *phases.borrow_mut() = Phases::default());
}

/// What was measured since [`begin`].
pub(crate) fn take() -> Phases {
    PHASES.with(|phases| std::mem::take(&mut *phases.borrow_mut()))
}

fn record(f: impl FnOnce(&mut Phases)) {
    PHASES.with(|phases| f(&mut phases.borrow_mut()));
}

/// A TCP connection opened to `address` after `elapsed`, leaving `skipped` behind.
pub(crate) fn connected(address: SocketAddr, elapsed: Duration, skipped: Vec<SkippedAddress>) {
    record(|phases| {
        phases.connect += elapsed;
        phases.connections += 1;
        phases.address = Some(address);
        phases.skipped.extend(skipped);
        phases.tcp_ready = Some(Instant::now());
    });
}

/// `ureq`'s resolver, timed.
#[derive(Debug, Default)]
pub(crate) struct TimedResolver(DefaultResolver);

impl Resolver for TimedResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let started = Instant::now();
        let result = self.0.resolve(uri, config, timeout);
        let elapsed = started.elapsed();
        record(|phases| phases.dns += elapsed);
        result
    }
}

/// The last step of a connector chain: once the TLS step is done, records how long it took.
#[derive(Debug, Default)]
pub(crate) struct TlsDone;

impl<In: Transport> Connector<In> for TlsDone {
    type Out = In;

    fn connect(
        &self,
        _details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        if let Some(transport) = &chained {
            let tls = transport.is_tls();
            record(|phases| {
                if let Some(ready) = phases.tcp_ready.take()
                    && tls
                {
                    phases.tls += ready.elapsed();
                    phases.handshakes += 1;
                }
            });
        }
        Ok(chained)
    }
}
