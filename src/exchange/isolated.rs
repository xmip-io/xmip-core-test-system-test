//! A simulated wire owns its receive queue. Parallel probes sharing that wire
//! can take each other's frames, even when the queue itself is thread-safe.

use super::{Exchange, Loopback, Looped, RoundTrip};

pub(super) fn isolated<L: Loopback + 'static>(open: fn() -> L) -> Box<dyn RoundTrip> {
    Box::new(Isolated {
        profile: Looped(open()),
        open,
    })
}

struct Isolated<L: Loopback> {
    // Share only the protocol declarations. Open a private wire for each exchange.
    profile: Looped<L>,
    open: fn() -> L,
}

impl<L: Loopback> RoundTrip for Isolated<L> {
    fn transport(&self) -> &'static str {
        self.profile.transport()
    }

    fn unavailable(&self) -> Option<String> {
        self.profile.unavailable()
    }

    fn ceiling(&self) -> Option<usize> {
        self.profile.ceiling()
    }

    fn refuses(&self, payload: &[u8]) -> Option<String> {
        self.profile.refuses(payload)
    }

    fn exchange(&self, payload: &[u8]) -> Exchange {
        Looped((self.open)()).exchange(payload)
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Barrier, thread};

    use super::Exchange;

    #[test]
    fn parallel_can_probes_receive_their_own_frames() {
        let field = crate::exchange::field();
        let bus = field.iter().find(|t| t.transport() == "can-bus").unwrap();
        let start = Barrier::new(8);
        thread::scope(|scope| {
            for worker in 0..8_u8 {
                let start = &start;
                scope.spawn(move || {
                    start.wait();
                    for round in 0..50_u8 {
                        let tag = [worker, round];
                        let reply = bus.exchange(&tag);
                        assert!(
                            matches!(&reply, Exchange::Returned(bytes) if bytes == &tag),
                            "sent {tag:?}, received {reply:?}"
                        );
                    }
                });
            }
        });
    }
}
