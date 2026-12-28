//! One shape the `RoundTrip` test drives, and the transport's own far end behind it.
//!
//! The transports do not share a round-trip shape: file sends into a directory
//! and reads it back from the same place; tcp, http and smtp bind a listener,
//! accept one connection and read it while a sender connects; udp is
//! datagrams. The `Transport` trait in `xmip-core-transport` is send-and-take,
//! which fits file and not a listen/accept socket.
//!
//! So the scenario drives this smaller thing instead: [`RoundTrip::exchange`]
//! — hand it a payload, get back what returned, or why it could not. Until
//! 2026-09-11 each transport got an adapter here that did its own dance
//! behind that one method, forty-two of them. The dance belongs with the
//! protocol (ADR-0051): a technology implements [`Loopback`] in its own crate
//! — the far end, the near end, the ceiling, the refusals — and [`Looped`]
//! is the one adapter over all of them. A new transport is a `loopback()`
//! constructor in its crate and one line in [`all_transports`].

mod isolated;

use std::fmt;
use std::time::Duration;

use isolated::isolated;
use net::ceiling;
use transport::{LOOPBACK_TIMEOUT, Loopback};
use transport_file::FileTransport;
use transport_tcp::TcpTransport;
use transport_udp::UdpTransport;

/// What one round returned.
#[derive(Debug)]
pub enum Exchange {
    /// It came back. Compare to what was sent.
    Returned(Vec<u8>),
    /// The transport cannot round-trip on its own — one side only, or a shape
    /// the System Tests do not drive yet. Yellow, with the reason.
    OneSided(String),
    /// The round trip failed. Red, with the reason.
    Failed(String),
}

/// How long any adapter waits on its far end before the round is judged
/// rather than waited on. The capability's number, so a technology's far end
/// and the System Tests agree.
pub const TIMEOUT: Duration = LOOPBACK_TIMEOUT;

// The adapter retried a retryable failure for one afternoon of 2026-09-21 and
// the retry is gone, because it was the wrong answer to the failure that
// prompted it. A machine with no ephemeral port left is not having a blip; it
// is out of a resource the whole suite is competing for, and every retry asks
// for more of it. Three attempts with a rising pause turned a suite that ran
// in a hundred and fifty-five seconds into one that ran for six thousand nine
// hundred and eighty-one, with a single storm tick taking a hundred and
// fourteen minutes against a three-minute budget.
//
// Retry is right for a blip and wrong for exhaustion, and nothing here can
// tell them apart from one failure. What has to come down is the volume (the
// owner, 2026-09-21, whose first answer this was).

/// A transport the `RoundTrip` test can drive, behind one method. `Send`
/// and `Sync` so a schedule can drive pairs from several threads at once —
/// an adapter holds a directory or nothing, never a live socket.
pub trait RoundTrip: Send + Sync {
    /// The transport token, as it appears in a scope and a repository name.
    fn transport(&self) -> &'static str;

    /// Why this host cannot provide both endpoints, before any probe is sent.
    fn unavailable(&self) -> Option<String> {
        None
    }

    /// The largest payload this transport carries whole in one round, or
    /// `None` when it carries any. A datagram protocol has one — 65 507
    /// bytes of UDP, less what its own header takes — and above it the
    /// adapter answers a refusal with a reason, never a hang. The stress
    /// tests drive every edge payload under the ceiling and expect it back,
    /// and every one above it and expect the refusal.
    fn ceiling(&self) -> Option<usize> {
        None
    }

    /// Why this transport cannot carry `payload` as it is, or `None` when it
    /// can. A ceiling is about size; this is about content — a mail path
    /// canonicalises line endings, an MLLP block cannot hold its own
    /// terminator. A refusal is judged one-sided, yellow with the reason:
    /// the transport declares the shape it does not carry rather than
    /// changing the bytes and calling that delivered.
    fn refuses(&self, payload: &[u8]) -> Option<String> {
        let _ = payload;
        None
    }

    /// Send `payload` and return what came back. The adapter does whatever its
    /// transport needs — a directory read-back, a listen-and-accept, a
    /// datagram — behind this one call.
    fn exchange(&self, payload: &[u8]) -> Exchange;
}

/// The one adapter over every transport that is its own far end: the
/// protocol's [`Loopback`] does the dance, this reports the outcome.
pub struct Looped<L: Loopback>(pub L);

impl<L: Loopback> fmt::Debug for Looped<L> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("Looped")
            .field(&self.0.name())
            .finish()
    }
}

impl<L: Loopback> RoundTrip for Looped<L> {
    fn transport(&self) -> &'static str {
        self.0.name()
    }

    fn ceiling(&self) -> Option<usize> {
        self.0.ceiling()
    }

    /// A payload over the ceiling is refused before anything is sent: the
    /// transport declared the size it carries, and a probe past it is
    /// one-sided with the reason, never a red for a fact about the protocol.
    fn refuses(&self, payload: &[u8]) -> Option<String> {
        if let Some(limit) = self.0.ceiling() {
            let carrier = format!("{} carries in one round", self.0.name());
            if let Err(refused) = ceiling::within(payload.len(), limit, &carrier) {
                return Some(refused.message);
            }
        }
        self.0.refuses(payload)
    }

    fn unavailable(&self) -> Option<String> {
        self.0.unavailable()
    }

    fn exchange(&self, payload: &[u8]) -> Exchange {
        if let Some(why) = self.unavailable() {
            return Exchange::OneSided(why);
        }
        match self.0.round(payload) {
            Ok(arrived) => Exchange::Returned(arrived.bytes),
            Err(error) => Exchange::Failed(error.message),
        }
    }
}

/// Every transport that is its own far end, each behind the one adapter —
/// the one list the scenarios share, so a new transport is wired in a single
/// place rather than in each scenario, under the family it belongs to.
/// `file_dir` is where the file transport round-trips and where sqlite keeps
/// its queue.
#[must_use]
pub fn all_transports(file_dir: impl Into<std::path::PathBuf>) -> Vec<Box<dyn RoundTrip>> {
    let file_dir = file_dir.into();
    let mut all = local(&file_dir);
    all.extend(internet());
    all.extend(messaging());
    all.extend(cloud());
    all.extend(databases());
    all.extend(field());
    all
}

/// Select the stress matrix from the adapters supplied by the caller.
/// Only a declared host limitation can exclude a transport. An exchange
/// failure or an unexpected one-sided result cannot remove a probe.
#[cfg(test)]
pub(crate) fn require_available(transports: &mut Vec<Box<dyn RoundTrip>>) {
    let total = transports.len();
    transports.retain(|transport| {
        let Some(reason) = transport.unavailable() else {
            return true;
        };
        assert!(
            !reason.trim().is_empty(),
            "missing reason for {}",
            transport.transport()
        );
        eprintln!("SKIPPED {} on this host: {reason}", transport.transport());
        false
    });
    eprintln!("{} of {total} transports available", transports.len());
    assert_ne!(transports.len(), 0, "no transports available on this host");
}

/// Where both ends are this machine's own objects: a directory, a database
/// file, an OS pipe or socket, a serial line.
fn local(file_dir: &std::path::Path) -> Vec<Box<dyn RoundTrip>> {
    vec![
        Box::new(Looped(FileTransport::loopback(file_dir))),
        Box::new(Looped(transport_sqlite::SqliteTransport::loopback(
            file_dir.join("sqlite"),
        ))),
        Box::new(Looped(transport_named_pipe::NamedPipeTransport::loopback())),
        Box::new(Looped(
            transport_unix_socket::UnixSocketTransport::loopback(),
        )),
        isolated(transport_serial::SerialTransport::loopback),
    ]
}

/// The internet protocols: a socket, a listener, a request and its answer.
fn internet() -> Vec<Box<dyn RoundTrip>> {
    vec![
        Box::new(Looped(TcpTransport::loopback())),
        Box::new(Looped(UdpTransport::loopback())),
        Box::new(Looped(transport_http::HttpTransport::loopback())),
        Box::new(Looped(transport_smtp::SmtpTransport::loopback())),
        Box::new(Looped(transport_websocket::WebSocketTransport::loopback())),
        Box::new(Looped(transport_mllp::MllpTransport::loopback())),
        Box::new(Looped(transport_ftp::FtpTransport::loopback())),
        Box::new(Looped(transport_sftp::SftpTransport::loopback())),
        Box::new(Looped(transport_pop3::Pop3Transport::loopback())),
        Box::new(Looped(transport_imap::ImapTransport::loopback())),
        Box::new(Looped(transport_syslog::SyslogTransport::loopback())),
        Box::new(Looped(transport_coap::CoapTransport::loopback())),
        isolated(transport_dns::DnsTransport::loopback),
        Box::new(Looped(transport_ssdp::SsdpTransport::loopback())),
        Box::new(Looped(transport_mdns::MdnsTransport::loopback())),
        Box::new(Looped(transport_dhcp::DhcpTransport::loopback())),
        Box::new(Looped(transport_snmp::SnmpTransport::loopback())),
        Box::new(Looped(transport_webdav::WebDavTransport::loopback())),
        Box::new(Looped(transport_nfs::NfsTransport::loopback())),
        Box::new(Looped(transport_smb::SmbTransport::loopback())),
        Box::new(Looped(transport_as2::As2Transport::loopback())),
        Box::new(Looped(transport_as4::As4Transport::loopback())),
        Box::new(Looped(transport_peppol::PeppolTransport::loopback())),
        Box::new(Looped(transport_dicom::DicomTransport::loopback())),
    ]
}

/// The brokers and queues, each stood up as its own one-client session.
fn messaging() -> Vec<Box<dyn RoundTrip>> {
    vec![
        Box::new(Looped(transport_mqtt::MqttTransport::loopback())),
        Box::new(Looped(transport_nats::NatsTransport::loopback())),
        Box::new(Looped(transport_amqp::AmqpTransport::loopback())),
        Box::new(Looped(transport_kafka::KafkaTransport::loopback())),
        Box::new(Looped(transport_activemq::ActiveMqTransport::loopback())),
        Box::new(Looped(transport_rabbitmq::RabbitMqTransport::loopback())),
        Box::new(Looped(
            transport_nats_jetstream::JetStreamTransport::loopback(),
        )),
        Box::new(Looped(transport_redpanda::RedpandaTransport::loopback())),
        Box::new(Looped(
            transport_redis_streams::RedisStreamsTransport::loopback(),
        )),
        Box::new(Looped(transport_ibm_mq::IbmMqTransport::loopback())),
        Box::new(Looped(transport_msmq::MsmqTransport::loopback())),
    ]
}

/// The cloud APIs over http, each against an in-process far end.
fn cloud() -> Vec<Box<dyn RoundTrip>> {
    vec![
        Box::new(Looped(transport_aws_s3::S3Transport::loopback())),
        Box::new(Looped(transport_azure_blob::AzureBlobTransport::loopback())),
        Box::new(Looped(
            transport_google_cloud_storage::GcsTransport::loopback(),
        )),
        Box::new(Looped(transport_aws_sqs::SqsTransport::loopback())),
        Box::new(Looped(transport_aws_kinesis::KinesisTransport::loopback())),
        Box::new(Looped(transport_aws_sns::SnsTransport::loopback())),
        Box::new(Looped(
            transport_azure_service_bus::ServiceBusTransport::loopback(),
        )),
        Box::new(Looped(
            transport_azure_event_hubs::EventHubsTransport::loopback(),
        )),
        Box::new(Looped(
            transport_azure_event_grid::EventGridTransport::loopback(),
        )),
        Box::new(Looped(transport_google_pub_sub::PubSubTransport::loopback())),
    ]
}

/// What a MySQL-family wire's far end checks its probe's login by: the
/// probe's user, an account without a password, in the plugin's own
/// module.
fn probe_account<W: transport::sql::Wire>() -> std::sync::Arc<dyn transport::admit::Admit> {
    crate::login::plugin_account(W::PROBE.user)
}

/// The database wires, each against an in-process listener. Oracle Database's
/// is not among them: its transport speaks through Oracle's own client
/// library, to a real database alone.
fn databases() -> Vec<Box<dyn RoundTrip>> {
    use transport::sql::family::Plugged;
    use transport_mariadb::{MariaDb, MariaDbTransport};
    use transport_mysql::{MySql, MySqlTransport};
    vec![
        Box::new(Looped(transport_postgresql::PostgresTransport::loopback())),
        Box::new(Looped(transport_mssql::MssqlTransport::loopback())),
        Box::new(Looped(MariaDbTransport::loopback().with_wire(
            Plugged::default().admitting(probe_account::<Plugged<MariaDb>>()),
        ))),
        Box::new(Looped(MySqlTransport::loopback().with_wire(
            Plugged::default().admitting(probe_account::<Plugged<MySql>>()),
        ))),
        Box::new(Looped(transport_db2::Db2Transport::loopback())),
    ]
}

/// The field, vehicle, meter, wireless and building protocols, over
/// loopback buses, links and radios.
fn field() -> Vec<Box<dyn RoundTrip>> {
    vec![
        isolated(transport_modbus::ModbusTransport::loopback),
        isolated(transport_bacnet::BacnetTransport::loopback),
        isolated(transport_can_bus::CanTransport::loopback),
        isolated(transport_iec_60870_5_104::Iec104Transport::loopback),
        isolated(transport_dnp3::Dnp3Transport::loopback),
        isolated(transport_cotp::CotpTransport::loopback),
        isolated(transport_s7comm::S7Transport::loopback),
        isolated(transport_secs_gem::SecsGemTransport::loopback),
        isolated(transport_opc_ua::OpcUaTransport::loopback),
        isolated(transport_hart::HartTransport::loopback),
        isolated(transport_iso_tp::IsoTpTransport::loopback),
        isolated(transport_ethernet::EthernetTransport::loopback),
        isolated(transport_canopen::CanOpenTransport::loopback),
        isolated(transport_ethercat::EtherCatTransport::loopback),
        isolated(transport_ethernet_ip::EtherNetIpTransport::loopback),
        isolated(transport_profinet::ProfinetTransport::loopback),
        isolated(transport_io_link::IoLinkTransport::loopback),
        isolated(transport_iec_61850::Iec61850Transport::loopback),
        isolated(transport_j1939::J1939Transport::loopback),
        isolated(transport_obd_ii::ObdTransport::loopback),
        isolated(transport_uds::UdsTransport::loopback),
        isolated(transport_m_bus::MBusTransport::loopback),
        isolated(transport_wireless_m_bus::WirelessMBusTransport::loopback),
        isolated(transport_bluetooth::BluetoothTransport::loopback),
        isolated(transport_lorawan::LorawanTransport::loopback),
        isolated(transport_zigbee::ZigbeeTransport::loopback),
        isolated(transport_thread::ThreadTransport::loopback),
        isolated(transport_knx::KnxTransport::loopback),
        isolated(transport_wireless_hart::WirelessHartTransport::loopback),
        isolated(transport_dds::DdsTransport::loopback),
    ]
}

/// File over a directory: the file technology's own loopback, named here
/// because the scenarios' tests build it by directory.
#[derive(Debug)]
pub struct FileRoundTrip(Looped<FileTransport>);

impl FileRoundTrip {
    #[must_use]
    pub fn new(dir: impl Into<std::path::PathBuf>) -> Self {
        Self(Looped(FileTransport::loopback(dir)))
    }
}

impl RoundTrip for FileRoundTrip {
    fn transport(&self) -> &'static str {
        self.0.transport()
    }

    fn exchange(&self, payload: &[u8]) -> Exchange {
        self.0.exchange(payload)
    }
}

/// TCP: the tcp technology's own loopback, named here for the tests that
/// drive it by name.
#[derive(Debug)]
pub struct TcpRoundTrip;

impl RoundTrip for TcpRoundTrip {
    fn transport(&self) -> &'static str {
        "tcp"
    }

    fn exchange(&self, payload: &[u8]) -> Exchange {
        Looped(TcpTransport::loopback()).exchange(payload)
    }
}

/// UDP: the udp technology's own loopback, with the datagram ceiling it
/// declares.
#[derive(Debug)]
pub struct UdpRoundTrip;

impl RoundTrip for UdpRoundTrip {
    fn transport(&self) -> &'static str {
        "udp"
    }

    fn ceiling(&self) -> Option<usize> {
        UdpTransport::loopback().ceiling()
    }

    fn refuses(&self, payload: &[u8]) -> Option<String> {
        Looped(UdpTransport::loopback()).refuses(payload)
    }

    fn exchange(&self, payload: &[u8]) -> Exchange {
        Looped(UdpTransport::loopback()).exchange(payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::scratch;
    use std::assert_matches;

    #[test]
    fn file_round_trips_a_payload() {
        let dir = scratch("file");
        let rt = FileRoundTrip::new(&dir);

        match rt.exchange(b"over file") {
            Exchange::Returned(bytes) => assert_eq!(bytes, b"over file"),
            other => panic!("expected Returned, got {}", label(&other)),
        }
    }

    #[test]
    fn tcp_round_trips_a_payload_over_a_real_socket() {
        let rt = TcpRoundTrip;

        match rt.exchange(b"over tcp") {
            Exchange::Returned(bytes) => assert_eq!(bytes, b"over tcp"),
            other => panic!("expected Returned, got {}", label(&other)),
        }
    }

    #[test]
    fn tcp_carries_binary_unharmed() {
        let rt = TcpRoundTrip;
        let payload = [0x00u8, 0x01, 0xfe, 0xff];

        match rt.exchange(&payload) {
            Exchange::Returned(bytes) => assert_eq!(bytes, payload),
            other => panic!("expected Returned, got {}", label(&other)),
        }
    }

    #[test]
    fn udp_round_trips_a_datagram() {
        let rt = UdpRoundTrip;
        let payload = [0x00u8, 0x01, 0x02, 0xfd, 0xfe, 0xff];

        match rt.exchange(&payload) {
            Exchange::Returned(bytes) => assert_eq!(bytes, payload),
            other => panic!("expected Returned, got {}", label(&other)),
        }
    }

    #[test]
    fn a_looped_transport_reports_its_own_name_and_ceiling() {
        let looped = Looped(UdpTransport::loopback());
        assert_eq!(looped.transport(), "udp");
        assert_eq!(looped.ceiling(), Some(transport_udp::MAX_DATAGRAM));
        assert_eq!(
            Looped(transport_http::HttpTransport::loopback()).transport(),
            "http"
        );
        assert!(Looped(TcpTransport::loopback()).ceiling().is_none());
    }

    #[test]
    fn file_carries_the_edges() {
        let dir = scratch("file-edges");
        crate::support::carries_the_edges(&FileRoundTrip::new(&dir));
    }

    #[test]
    fn tcp_carries_the_edges() {
        crate::support::carries_the_edges(&TcpRoundTrip);
    }

    #[test]
    fn udp_carries_the_edges() {
        crate::support::carries_the_edges(&UdpRoundTrip);
        let ceiling = transport_udp::MAX_DATAGRAM;
        let brim = crate::stress::patterned(ceiling);
        assert_matches!(UdpRoundTrip.exchange(&brim), Exchange::Returned(back) if back == brim);
        let over = vec![0u8; ceiling + 1];
        assert_matches!(UdpRoundTrip.exchange(&over), Exchange::Failed(_));
    }

    fn label(exchange: &Exchange) -> String {
        match exchange {
            Exchange::Returned(_) => "Returned".to_string(),
            Exchange::OneSided(why) => format!("OneSided({why})"),
            Exchange::Failed(why) => format!("Failed({why})"),
        }
    }
}
