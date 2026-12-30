//! What the System Tests' far ends ask of a login: the password a node
//! presents proven by `identity/password`, and a key whose signature
//! the server verified held to its user by `identity_ssh_key::authenticate` — the
//! gates a Receive Location's own are — handed to Xmip's SSH and FTP
//! servers as their check (`net::login::Check`); they link no
//! authenticator (open problem 59). Each password is minted here, with full
//! entropy, and the far end keeps only its salted verifier; each key is
//! enrolled for its one user.
//!
//! A far end of the MySQL family checks a login by the plugin's own module,
//! as a node's far end does (ADR-0068, amendment 2026-12-04):
//! `mysql_native_password`'s inward side, its claim proven by its
//! authenticator ([`plugin_account`]).

use std::sync::Arc;

use identity::authenticate::Authenticator;
use identity::authenticate::admit::{Admit, Gated, Inward, Proving};
use identity::authenticate::store::CredentialStore;
use identity_mysql_native_password::{NativeAuthenticator, NativeInward};
use identity_password::PasswordAuthenticator;
use identity_ssh_key::authenticate::{AuthorizedKey, Verifier};
use net::login::{Check, Offer};

/// The iterations a minted password's verifier is derived with: one. A
/// secret of full entropy needs no stretching against a guess, and a login
/// stays well under a millisecond.
const MINTED_ITERATIONS: u32 = 1;

/// A password of full entropy, as hexadecimal: 32 random bytes.
#[must_use]
pub fn minted() -> String {
    codec::hex::encode(&codec::random::array::<32>())
}

/// A check admitting each `(user, password)` of `passwords` alone, through
/// the password gate, and each of `keys` for the one user it is narrowed
/// to, through the ssh-key gate.
pub fn checking<'a>(
    passwords: impl IntoIterator<Item = (&'a str, &'a str)>,
    keys: Vec<AuthorizedKey>,
) -> Check {
    let password =
        PasswordAuthenticator::new(CredentialStore::from_entries(MINTED_ITERATIONS, passwords));
    let key = Verifier::new(keys);
    Arc::new(move |offer: &Offer<'_>| match offer {
        Offer::Password(offered) => password.admits(offered.user, offered.secret),
        Offer::Key(offered) => key.admits(offered.user, offered.key),
    })
}

/// What a far end of the MySQL family checks a login by: `user`, an
/// account without a password, in `mysql_native_password`, the plugin every
/// server of the family speaks.
#[must_use]
pub fn plugin_account(user: &str) -> Arc<dyn Admit> {
    let mut accounts = NativeAuthenticator::new();
    accounts.insert(user, "");
    proving(vec![Arc::new(NativeInward)], vec![Arc::new(accounts)])
}

/// The mechanisms' inward sides `inward`, each claim proven by the one of
/// `authenticators` that checks its mechanism (`admit::Proving`): the gates
/// as far as a far end standing in for a database server goes.
#[must_use]
pub fn proving(
    inward: Vec<Arc<dyn Inward>>,
    authenticators: Vec<Arc<dyn Authenticator>>,
) -> Arc<dyn Admit> {
    Arc::new(Gated::new(inward, Arc::new(Proving(authenticators))))
}

#[cfg(test)]
mod mysql_family;

#[cfg(test)]
mod tests {
    use super::*;
    use codec::writer::ByteWriter;
    use net::login::{Offered, OfferedKey};

    #[test]
    fn a_far_end_admits_the_minted_password_of_its_user_alone() {
        let (first, second) = (minted(), minted());
        assert_ne!(first, second, "drawn each time");
        assert_eq!(first.len(), 64);
        let check = checking(
            [("from-a", first.as_str()), ("to-a", second.as_str())],
            Vec::new(),
        );
        let offered = |user, secret| Offer::Password(Offered { user, secret });
        assert!(check(&offered("from-a", &first)));
        assert!(check(&offered("to-a", &second)));
        assert!(!check(&offered("from-a", &second)), "another user's");
        assert!(!check(&offered("from-b", &first)), "a user not enrolled");
    }

    #[test]
    fn a_far_end_admits_an_enrolled_key_for_its_user_alone() {
        let verifying = ed25519_dalek::SigningKey::from_bytes(&[7; 32]).verifying_key();
        // The key's blob as SSH writes it: two strings, each counted.
        let mut blob = Vec::new();
        for field in [&b"ssh-ed25519"[..], verifying.as_bytes()] {
            blob.u32_be(u32::try_from(field.len()).expect("a key's field should be short"));
            blob.extend_from_slice(field);
        }
        let line = format!("ssh-ed25519 {}", codec::base64::encode(&blob));
        let enrolled = AuthorizedKey::parse(&line)
            .expect("the line should be a key")
            .for_user("from-a");
        let check = checking([], vec![enrolled]);
        let offered = |user, key| Offer::Key(OfferedKey { user, key });
        assert!(check(&offered("from-a", &blob)));
        assert!(!check(&offered("to-a", &blob)), "another user");
        assert!(
            !checking([], Vec::new())(&offered("from-a", &blob)),
            "none enrolled"
        );
    }

    #[test]
    fn a_mysql_far_end_admits_its_account_without_a_password_alone() {
        use identity::authenticate::admit::{Answer, Opening};
        use identity::authenticate::present::Channel;
        let admit = plugin_account("xmip");
        assert_eq!(admit.mechanisms(), ["mysql_native_password"]);
        let nonce = [b'n'; 20];
        let step = |user: &str, said: &[u8]| {
            let opening = Opening::on(Channel::clear())
                .for_user(user)
                .with_nonce(&nonce);
            let mut exchange = admit
                .exchange("mysql_native_password", &opening)
                .expect("the plugin should be offered");
            exchange.step(said)
        };
        // An answer is no `Debug` (it may carry a secret), so its shape is
        // asserted with `matches!`.
        assert!(matches!(step("xmip", b""), Answer::Admitted { .. }));
        assert!(
            matches!(step("xmip", &[7; 20]), Answer::Refused(_)),
            "a password"
        );
        assert!(
            matches!(step("nobody", b""), Answer::Refused(_)),
            "another user"
        );
    }
}
