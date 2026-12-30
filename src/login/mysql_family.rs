//! The MySQL family's logins over a real loopback connection, with the
//! plugins' own modules on both ends: the near end presents through
//! `transport::sql::plugins`, as a node's Location does, and the far end
//! checks through what `Plugged::admitting` hands it, its claims passed
//! through real gates. `caching_sha2_password` in full, its password sealed
//! to the server's RSA key in the clear and as it is under TLS; the fast
//! login its cache then takes; a switch to `mysql_native_password`; and a
//! wrong password refused in words. Until 2026-12-04 these were the MySQL
//! transport's own, over its own copy of the plugin (ADR-0068, amendment
//! 2026-12-04).

use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

use identity::authenticate::admit::{Admit, Inward};
use identity::authenticate::present::{Presenter, Presenters};
use identity::authenticate::store::CredentialStore;
use identity_caching_sha2_password::{
    Cache, CachingSha2Authenticator, CachingSha2Inward, CachingSha2Presenter, PLUGIN, ServerKey,
};
use identity_mysql_native_password::{NativeAuthenticator, NativeInward, NativePasswordPresenter};
use identity_password::PasswordAuthenticator;
use library_mariadb::{Expecting, Session};
use transport::secured::Kept;
use transport::sql::family::{Plugged, accept_one, taken};
use transport::sql::plugins;
use transport::{Configured, Transport, TransportError};
use transport_mysql::MySqlTransport;
use xcore::SecretKind;

use super::proving;
use crate::support::joined;

const USER: &str = "xmip";
const WAIT: Duration = Duration::from_secs(10);

/// A far end's one account, `USER` with `password`, in both plugins: in
/// full by the password gate, from `cache` once it holds the account, and
/// in `mysql_native_password`. Its RSA key made before a client can reach
/// it.
fn account(password: &str, cache: &Arc<Cache>) -> Arc<dyn Admit> {
    ServerKey::ready();
    let mut native = NativeAuthenticator::new();
    native.insert(USER, password);
    let store = CredentialStore::from_entries(super::MINTED_ITERATIONS, [(USER, password)]);
    proving(
        vec![
            Arc::new(CachingSha2Inward::new(Arc::clone(cache))),
            Arc::new(NativeInward),
        ],
        vec![
            Arc::new(PasswordAuthenticator::new(store)),
            Arc::new(CachingSha2Authenticator::new(Arc::clone(cache))),
            Arc::new(native),
        ],
    )
}

/// A far end on a fresh port checking a login by `admit`.
fn bound(admit: Arc<dyn Admit>) -> (MySqlTransport, TcpListener, String) {
    let far_end = MySqlTransport::new("127.0.0.1:0", "orders", USER)
        .with_wire(Plugged::default().admitting(admit))
        .timing_out_after(WAIT);
    let (listener, address) = far_end.bind().expect("a loopback port should bind");
    (far_end, listener, address)
}

/// A near end on `address` presenting its own secret, `password`, in the
/// plugins MySQL's Location names, by the plugins' own presenters, as the
/// node hands them in.
fn near(address: &str, password: &str) -> MySqlTransport {
    let kept = Arc::new(Kept::default());
    kept.set("own.mysql", SecretKind::Password, password);
    let linked: Vec<Arc<dyn Presenter>> = vec![
        Arc::new(CachingSha2Presenter),
        Arc::new(NativePasswordPresenter),
    ];
    let presenting = kept
        .presenting("own.mysql")
        .own_in(MySqlTransport::OWN, &Presenters::new(linked))
        .expect("the secret should be presented in the plugins");
    MySqlTransport::new(address, "orders", USER)
        .timing_out_after(WAIT)
        .presenting(presenting)
        .expect("the near end should present it")
}

/// One client on `listener` logged in, its check what `far_end`'s wire is
/// handed: under TLS as `served` says where given, greeted in `greeting`
/// where given.
fn accepted(
    far_end: &MySqlTransport,
    listener: &TcpListener,
    served: Option<Arc<tls::ServerConfig>>,
    greeting: Option<&'static str>,
) -> Session {
    let verification =
        plugins::admitted(far_end.wire().admit()).expect("the far end should be handed a check");
    let mut expecting = Expecting::new(&verification);
    if let Some(served) = served {
        expecting = expecting.guarded(served);
    }
    if let Some(plugin) = greeting {
        expecting = expecting.greeting_in(plugin);
    }
    let (stream, _) =
        transport::socket::accept_tcp(listener, Some(WAIT)).expect("the client should be accepted");
    Session::accept(stream, &expecting).expect("the client should log in")
}

#[test]
fn a_first_login_is_full_its_password_sealed_to_the_servers_key_in_the_clear() {
    let cache = Arc::new(Cache::default());
    let (far_end, listener, address) = bound(account("secret", &cache));
    let sender =
        std::thread::spawn(move || near(&address, "secret").send("inbox/payload", b"sealed"));
    assert!(!cache.holds(USER), "a server just started holds no account");
    let mut session = accept_one(&far_end, &listener).expect("a full login should pass");
    assert!(!session.guarded(), "in the clear");
    assert_eq!(session.user(), USER);
    assert!(cache.holds(USER), "a full login the gates passed is cached");
    let insert = session.next_insert().expect("the insert should be read");
    let insert = insert.expect("one insert should come");
    assert_eq!(taken(&far_end, &session, insert).bytes, b"sealed");
    joined(sender.join()).expect("the near end should send");
}

#[test]
fn a_full_login_under_tls_sends_the_password_inside_it() {
    let (anchor, secret) = tls::fixture::signed("localhost");
    let key = &secret[anchor.len()..];
    let served =
        tls::server_config(anchor.as_bytes(), key.as_bytes()).expect("the fixture should serve");
    let checked = tls::ClientSettings::anchored(anchor.as_bytes())
        .expect("the fixture should anchor")
        .named("localhost");
    let cache = Arc::new(Cache::default());
    let (far_end, listener, address) = bound(account("secret", &cache));
    let sender = std::thread::spawn(move || {
        near(&address, "secret")
            .with_wire(Plugged::guarded(checked))
            .send("inbox/payload", b"guarded")
    });
    let mut session = accepted(&far_end, &listener, Some(Arc::new(served)), None);
    assert!(session.guarded());
    assert!(cache.holds(USER), "the password came whole, inside TLS");
    let insert = session.next_insert().expect("the insert should be read");
    let insert = insert.expect("one insert should come");
    assert_eq!(taken(&far_end, &session, insert).bytes, b"guarded");
    joined(sender.join()).expect("the near end should send");
}

/// The second login is proven by the cache alone: a far end sharing the
/// first one's cache, with no password gate to check a full login by,
/// admits it, and one whose cache holds nothing refuses it.
#[test]
fn the_next_login_is_fast_from_the_cache() {
    let cache = Arc::new(Cache::default());
    let (far_end, listener, address) = bound(account("secret", &cache));
    let first = std::thread::spawn(move || {
        near(&address, "secret").connect()?.close()?;
        Ok::<_, TransportError>(())
    });
    accept_one(&far_end, &listener).expect("a full login should pass");
    joined(first.join()).expect("the first login should pass");
    let cache_only = |cache: &Arc<Cache>| {
        let inward: Vec<Arc<dyn Inward>> =
            vec![Arc::new(CachingSha2Inward::new(Arc::clone(cache)))];
        proving(
            inward,
            vec![Arc::new(CachingSha2Authenticator::new(Arc::clone(cache)))],
        )
    };
    for (held, admitted) in [(cache, true), (Arc::new(Cache::default()), false)] {
        let (far_end, listener, address) = bound(cache_only(&held));
        let next = std::thread::spawn(move || {
            near(&address, "secret").connect()?.close()?;
            Ok::<_, TransportError>(())
        });
        let session = accept_one(&far_end, &listener);
        assert_eq!(session.is_ok(), admitted, "{:?}", session.err());
        assert_eq!(joined(next.join()).is_ok(), admitted);
    }
}

/// A server greeting in `caching_sha2_password` that switches the account
/// to `mysql_native_password` is answered in it, with a fresh nonce.
#[test]
fn a_switch_to_the_native_password_is_answered_in_it() {
    let mut native = NativeAuthenticator::new();
    native.insert(USER, "secret");
    let switching = proving(vec![Arc::new(NativeInward)], vec![Arc::new(native)]);
    let (far_end, listener, address) = bound(switching);
    let sender =
        std::thread::spawn(move || near(&address, "secret").send("inbox/payload", b"native"));
    let mut session = accepted(&far_end, &listener, None, Some(PLUGIN));
    assert_eq!(session.user(), USER);
    let insert = session.next_insert().expect("the insert should be read");
    let insert = insert.expect("one insert should come");
    assert_eq!(taken(&far_end, &session, insert).bytes, b"native");
    joined(sender.join()).expect("the near end should send");
}

/// A wrong password is refused in words on both ends, never said, and
/// nothing of it is cached.
#[test]
fn a_wrong_password_is_refused_in_words_after_the_full_authentication() {
    let wrong = Kept::drawn();
    let cache = Arc::new(Cache::default());
    let (far_end, listener, address) = bound(account("secret", &cache));
    let presented = wrong.clone();
    let sender = std::thread::spawn(move || near(&address, &presented).send("inbox/payload", b"x"));
    let Err(error) = accept_one(&far_end, &listener) else {
        panic!("a wrong password admitted");
    };
    assert!(
        error.message.contains("Access denied for user 'xmip'"),
        "{error}"
    );
    assert!(error.message.contains("does not prove 'xmip'"), "{error}");
    assert!(!error.message.contains(&wrong), "{error}");
    assert!(!cache.holds(USER), "nothing cached of a refused login");
    let refused = joined(sender.join()).expect_err("a wrong password should be refused");
    assert!(!refused.retryable);
    assert!(refused.message.contains("1045 (28000)"), "{refused}");
    assert!(refused.message.contains("Access denied"), "{refused}");
    assert!(!refused.message.contains(&wrong), "{refused}");
}
