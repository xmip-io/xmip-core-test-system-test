//! The remote cabinets: postgresql, aws-s3, azure-blob and google-cloud-storage,
//! each behind the same [`Cabinet`] the filing scenario drives.
//!
//! Every one of these has a server at the far end in production — a
//! database, a bucket, a container. The build box has none, so each adapter
//! binds its technology's own one-client `Session` — `PostgreSQL`'s from
//! `xmip-core-library-postgresql`, each object store's from its sibling
//! transport — on loopback for the length of one filing — a server's worth
//! of protocol, one secret, one store in memory — serves exactly what an
//! archive and a restore need, and joins it. The session runs on its own
//! thread and the filing on this one, so a far end that hangs is judged
//! within [`TIMEOUT`] rather than waited on: the same rule `Loopback::round`
//! keeps for the transports.

use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use xcore::lock::Locked;

use archive::ArchiveItem;
use archive::sql::SqlArchive;
use archive_aws_s3::S3Archive;
use archive_azure_blob::AzureBlobArchive;
use archive_google_cloud_storage::GcsArchive;
use archive_postgresql::PostgreSql;
use authenticate::present::{Form, Presenter};
use library_postgresql::{Answer, Session};
use sql::Delimiter;
use transport::Presenting;
use transport::error::protocol_error;
use transport::loopback::{both_ends, poke};
use transport::secured::{Kept, Secured};
use transport::socket;
use xcore::SecretKind;
use xmip_authenticate_aws_sigv4::{SigV4Authenticator, SigV4Inward, SigV4Presenter};
use xmip_authenticate_azure_shared_key::{
    SharedKeyAuthenticator, SharedKeyInward, SharedKeyPresenter,
};

use crate::cabinet::{Cabinet, Filed, file_through};
use crate::exchange::TIMEOUT;
use crate::login::proving;

/// The bucket or container every object cabinet files into, and the prefix
/// its items are laid out under.
const STORE: &str = "probe";
const PREFIX: &str = "filing";

/// The secrets the near end presents and the far end expects: an S3
/// access key in a region, an Azure account with its key in base64 as the
/// portal shows it, a Cloud Storage bearer token.
const REGION: &str = "eu-north-1";
const ACCESS_KEY: &str = "AKIDPROBE";
const SECRET_KEY: &str = "probe";
const ACCOUNT_KEY: &str = "cHJvYmU=";
const TOKEN: &str = "ya29.probe";

/// The names the S3 secret key and the Azure account key are held under.
const SECRET_KEY_NAME: &str = "probe.aws-s3";
const ACCOUNT_KEY_NAME: &str = "probe.azure-blob";

/// The secret `value`, held in memory as `name`: the one value the near end
/// signs with and the far end checks a signature against.
fn held(name: &str, value: &str) -> Secured {
    let kept = Arc::new(Kept::default());
    kept.set(name, SecretKind::Password, value);
    kept.secured(name)
}

/// The near end's own secret `value`, signed with by `presenter` in `form`,
/// the mechanism's own module, as a node's Send Location presents it.
fn presenting(name: &str, value: &str, presenter: Arc<dyn Presenter>, form: Form) -> Presenting {
    Presenting::own(held(name, value), vec![(presenter, form)])
}

/// An archive is two requests — the metadata, which claims the name, then
/// the bytes — and a restore is the same two back, the metadata first
/// (`archive::named`): what an object store's far end serves per filing,
/// one connection each.
const OBJECT_REQUESTS: usize = 4;

/// The row id the `PostgreSQL` far end answers every `INSERT` with.
const ROW_ID: u64 = 1;

/// The serve-and-file shape the four share: the far end serves on its own
/// thread, the filing runs on this one, and when the filing fails before the
/// far end has served its last request the listener is poked so the accept
/// returns and the round is judged rather than waited on forever — the
/// capability's `both_ends` and `poke`, which a loopback round is too.
pub(crate) fn serve_filing<S, F>(listener: TcpListener, address: &str, serve: S, file: F) -> Filed
where
    S: FnOnce(&TcpListener) -> transport::Result<()> + Send + 'static,
    F: FnOnce(&str) -> Filed,
{
    let (filed, served) = both_ends(
        move || serve(&listener),
        || match file(address) {
            Filed::Returned(item) => Ok(item),
            Filed::Failed(why) => Err(why),
        },
        || poke(address),
    );
    match (filed, served) {
        (Err(why), _) => Filed::Failed(why),
        (Ok(item), Ok(())) => Filed::Returned(item),
        (Ok(_), Err(error)) => Filed::Failed(format!("the far end failed: {error}")),
    }
}

/// Every single-quoted literal in `sql`, in order, quotes undoubled. The
/// archive's `INSERT` carries five — `data_type`, `identifier`, the bytes in
/// bytea hex, the metadata, `archived_at` — and the far end keeps the first
/// four as the row it answers the `SELECT` with, so what comes back is what
/// went over the wire, not a canned copy.
pub(crate) fn literals(sql: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = sql;
    while let Some(at) = rest.find('\'') {
        let Ok((literal, after)) = Delimiter::STRING.unquote_prefix(&rest[at..]) else {
            break;
        };
        found.push(literal);
        rest = after;
    }
    found
}

/// `PostgreSQL`: bind a session, take the archive's one connection — the
/// `INSERT`, answered with a row id, its literals kept as the row — then the
/// restore's — the `SELECT`, answered with that row — and read each
/// Terminate so the goodbye is taken rather than written into a closed
/// socket.
#[derive(Debug)]
pub struct PostgresqlCabinet;

impl PostgresqlCabinet {
    fn serve(listener: &TcpListener) -> transport::Result<()> {
        let held: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
        let keep = Arc::clone(&held);
        let accept = || -> transport::Result<Session> {
            let (stream, _) = socket::accept_tcp(listener, Some(TIMEOUT))?;
            Ok(Session::accept(stream, None)?)
        };
        let mut inserting = accept()?.answering(move |sql| {
            if sql.starts_with("SELECT id ") {
                return Some(Answer::Rows {
                    columns: vec!["id".to_string()],
                    rows: Vec::new(),
                });
            }
            if !sql.starts_with("INSERT") {
                return None;
            }
            let row: Vec<Option<String>> = literals(sql).into_iter().take(4).map(Some).collect();
            *keep.locked() = row;
            Some(Answer::Rows {
                columns: vec!["id".to_string()],
                rows: vec![vec![Some(ROW_ID.to_string())]],
            })
        });
        while inserting.next_event()?.is_some() {}

        let row = std::mem::take(&mut *held.locked());
        let cells: Vec<Option<&str>> = row.iter().map(Option::as_deref).collect();
        let rows: [&[Option<&str>]; 1] = [&cells];
        let mut selecting =
            accept()?.with_table(&["data_type", "identifier", "bytes", "metadata"], &rows);
        while selecting.next_event()?.is_some() {}
        Ok(())
    }
}

impl Cabinet for PostgresqlCabinet {
    fn technology(&self) -> &'static str {
        "postgresql"
    }

    fn file(&self, item: ArchiveItem) -> Filed {
        let (listener, address) = match socket::bind_tcp("127.0.0.1:0") {
            Ok(bound) => bound,
            Err(error) => return Filed::Failed(format!("bind failed: {error}")),
        };
        serve_filing(listener, &address, Self::serve, |address| {
            let store = SqlArchive::<PostgreSql>::new(address, "system_test", "xmip")
                .timing_out_after(TIMEOUT);
            file_through(&store, item)
        })
    }
}

/// S3: bind a session admitting the access key through Signature Version 4's
/// own module, serve the two puts and the two gets of one filing from a
/// client signing as that key by the same module's presenter.
#[derive(Debug)]
pub struct S3Cabinet;

impl S3Cabinet {
    fn serve(listener: &TcpListener) -> transport::Result<()> {
        let secret = held(SECRET_KEY_NAME, SECRET_KEY).secret()?;
        let authenticator = SigV4Authenticator::new().holding(ACCESS_KEY, secret);
        let admit = proving(vec![Arc::new(SigV4Inward)], vec![Arc::new(authenticator)]);
        let mut session =
            transport_aws_s3::Session::new(REGION, Some(admit)).timing_out_after(Some(TIMEOUT));
        for _ in 0..OBJECT_REQUESTS {
            if let transport_aws_s3::Event::Refused(code) = session.serve_one(listener)? {
                return Err(protocol_error(format!("the session refused: {code}")));
            }
        }
        Ok(())
    }
}

impl Cabinet for S3Cabinet {
    fn technology(&self) -> &'static str {
        "aws-s3"
    }

    fn file(&self, item: ArchiveItem) -> Filed {
        let (listener, address) = match socket::bind_tcp("127.0.0.1:0") {
            Ok(bound) => bound,
            Err(error) => return Filed::Failed(format!("bind failed: {error}")),
        };
        serve_filing(listener, &address, Self::serve, |address| {
            let signing = presenting(
                SECRET_KEY_NAME,
                SECRET_KEY,
                Arc::new(SigV4Presenter),
                xmip_authenticate_aws_sigv4::present::AUTHORIZATION,
            );
            let store = S3Archive::new(format!("http://{address}"), REGION, STORE)
                .with_access_key(ACCESS_KEY)
                .presenting(signing)
                .with_prefix(PREFIX)
                .timing_out_after(TIMEOUT);
            file_through(&store, item)
        })
    }
}

/// Azure Blob Storage: bind a session admitting the account key through
/// Shared Key's own module, serve the two puts and the two gets of one
/// filing from a client signing with that key by the same module's
/// presenter.
#[derive(Debug)]
pub struct AzureBlobCabinet;

impl AzureBlobCabinet {
    fn serve(listener: &TcpListener) -> transport::Result<()> {
        let secret = held(ACCOUNT_KEY_NAME, ACCOUNT_KEY).secret()?;
        let authenticator = SharedKeyAuthenticator::new().holding(STORE, secret);
        let admit = proving(
            vec![Arc::new(SharedKeyInward)],
            vec![Arc::new(authenticator)],
        );
        let mut session = transport_azure_blob::Session::new(Some(admit)).timing_out_after(TIMEOUT);
        for _ in 0..OBJECT_REQUESTS {
            if let transport_azure_blob::Event::Refused(code) = session.serve_one(listener)? {
                return Err(protocol_error(format!("the session refused: {code}")));
            }
        }
        Ok(())
    }
}

impl Cabinet for AzureBlobCabinet {
    fn technology(&self) -> &'static str {
        "azure-blob"
    }

    fn file(&self, item: ArchiveItem) -> Filed {
        let (listener, address) = match socket::bind_tcp("127.0.0.1:0") {
            Ok(bound) => bound,
            Err(error) => return Filed::Failed(format!("bind failed: {error}")),
        };
        serve_filing(listener, &address, Self::serve, |address| {
            let signing = presenting(
                ACCOUNT_KEY_NAME,
                ACCOUNT_KEY,
                Arc::new(SharedKeyPresenter),
                xmip_authenticate_azure_shared_key::present::AUTHORIZATION,
            );
            let store = AzureBlobArchive::new(format!("http://{address}"), STORE, STORE)
                .presenting(signing)
                .with_prefix(PREFIX)
                .timing_out_after(TIMEOUT);
            file_through(&store, item)
        })
    }
}

/// Cloud Storage: bind a session expecting the bearer token, serve the two
/// uploads and the two gets of one filing from a client presenting it.
#[derive(Debug)]
pub struct GcsCabinet;

impl GcsCabinet {
    fn serve(listener: &TcpListener) -> transport::Result<()> {
        let mut session =
            transport_google_cloud_storage::Session::new(TOKEN).timing_out_after(Some(TIMEOUT));
        for _ in 0..OBJECT_REQUESTS {
            if let transport_google_cloud_storage::Event::Refused(reason) =
                session.serve_one(listener)?
            {
                return Err(protocol_error(format!("the session refused: {reason}")));
            }
        }
        Ok(())
    }
}

impl Cabinet for GcsCabinet {
    fn technology(&self) -> &'static str {
        "google-cloud-storage"
    }

    fn file(&self, item: ArchiveItem) -> Filed {
        let (listener, address) = match socket::bind_tcp("127.0.0.1:0") {
            Ok(bound) => bound,
            Err(error) => return Filed::Failed(format!("bind failed: {error}")),
        };
        serve_filing(listener, &address, Self::serve, |address| {
            let authorization = transport_http::bearer::authorization(TOKEN);
            let store = GcsArchive::new(format!("http://{address}"), authorization, STORE)
                .with_prefix(PREFIX)
                .timing_out_after(TIMEOUT);
            file_through(&store, item)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::files_whole;

    #[test]
    fn postgresql_files_an_item_whole_through_a_session() {
        files_whole(&PostgresqlCabinet);
    }

    #[test]
    fn aws_s3_files_an_item_whole_through_a_session() {
        files_whole(&S3Cabinet);
    }

    #[test]
    fn azure_blob_files_an_item_whole_through_a_session() {
        files_whole(&AzureBlobCabinet);
    }

    #[test]
    fn google_cloud_storage_files_an_item_whole_through_a_session() {
        files_whole(&GcsCabinet);
    }

    #[test]
    fn the_literals_of_an_insert_come_out_in_order_with_quotes_undoubled() {
        let sql = "INSERT INTO \"archive\" (a, b, c) VALUES ('json', 'it''s #1', '') RETURNING id";
        assert_eq!(literals(sql), ["json", "it's #1", ""]);
        assert_eq!(literals("SELECT 1"), [] as [String; 0]);
    }
}
