//! What the run gives each node it starts, as an environment gives a
//! machine's node (`super`): the bindings of the file's Applications, its
//! slice of the cluster's file with its addresses on loopback and the
//! Storage nodes' names resolved, and its certificate from the run's
//! authority.

use std::path::{Path, PathBuf};

use toml::{Table, Value};

use configure::placed::{self, Placed, Placement};
use node::{Capability, NodeRole};

use crate::Error;
use crate::carried::{Binding, Spot};
use crate::reference_environment::source as selected_cluster;

/// A port no one holds on loopback now.
fn free() -> Result<u16, Error> {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|error| Error::failed("no port on loopback", error))
}

/// Each Receive Location, Send Port and Work Process the file designs
/// placed over the run's nodes `declared` by what each declares
/// (`configure::placed`), a Receive Location a drop folder of its own, a
/// Send Port a folder the rig reads; work no node of the run satisfies
/// refused, as `xmip-service --slice --bind` refuses it.
pub(super) fn placed(
    declared: &[(String, Capability)],
    area: &Path,
) -> Result<Vec<Binding>, Error> {
    Ok(placed::placements(selected_cluster(), declared)
        .map_err(Error::told)?
        .into_iter()
        .map(|placement| {
            let under = match placement.placed {
                Placed::Receive => "drop",
                Placed::Send => "out",
                // Never made: the rig drops into and reads nothing of a
                // Work Process (`crate::carried`).
                Placed::Process => "process",
            };
            let folder = area.join(under).join(placement.folded());
            Binding {
                placement,
                spot: Spot::Folder(folder),
            }
        })
        .collect())
}

/// The cluster's file as the run gives it to the nodes it starts: the
/// System Tests' own with the `bindings` the run placed, each node's roles as
/// the run declares them, each Storage node's name resolved to the address
/// on loopback it serves at, each node its own data folder, its local
/// endpoint named for the run's cluster, its operate listener on
/// loopback, and the account the run runs as its one relay, for the
/// tester's web host (`[operate] relay`), and the tester among its
/// operators, by that account and by its operator certificate ([`testers`]);
/// and, every connect of the run over loopback, where no SYN is lost, none
/// sent again (`[tuning] connect_retransmissions`), so a stopped node's
/// refusal is all a connect waits for. Machines of their own keep the
/// default, a network's.
pub(super) fn cluster_text(
    cluster: &str,
    declared: &[(String, Capability)],
    bindings: &[Binding],
) -> Result<String, Error> {
    let placements: Vec<Placement> = bindings.iter().map(|one| one.placement.clone()).collect();
    let firewall = crate::reference_environment::firewall()?;
    let peers: Vec<(Placement, configure::ExternalPeer)> = placements
        .iter()
        .filter_map(|placement| {
            use xfirewall::{Direction, Place};
            let direction = Direction::crossing(placement.placed)?;
            let far = firewall.far_end_at(
                &placement.node,
                direction,
                &Place::Path(placement.folded()),
            )?;
            Some(
                configure::ExternalPeer::of(selected_cluster(), far)
                    .map(|peer| (placement.clone(), peer)),
            )
        })
        .collect::<Result<_, _>>()
        .map_err(Error::told)?;
    let bound = placed::written(&placements, |placement| {
        let folder = bindings
            .iter()
            .find(|one| one.placement == *placement)
            .and_then(|one| match &one.spot {
                Spot::Folder(folder) => Some(folder.display().to_string().replace('\\', "/")),
                Spot::Listening(_) => None,
            });
        placed::Binding {
            address: folder.unwrap_or_default(),
            external_peer: peers
                .iter()
                .find(|(one, _)| one == placement)
                .map(|(_, peer)| peer.clone()),
            settings: if placement.placed == Placed::Send {
                vec![("receipts".into(), "journey".into())]
            } else {
                Vec::new()
            },
            secret: None,
            accepting: placement.placed == Placed::Receive,
        }
    });
    let mut file: Table = crate::reference_environment::bind(&bound)?
        .parse()
        .map_err(|error| Error::failed("the cluster's file", error))?;
    table(&mut file, &["tuning"]).insert("connect_retransmissions".to_string(), Value::Integer(0));
    let mut serving: Vec<(&str, String)> = Vec::new();
    for (name, declares) in declared {
        if declares
            .roles()
            .iter()
            .any(|role| matches!(role, NodeRole::Storage | NodeRole::Witness))
        {
            serving.push((name.as_str(), format!("127.0.0.1:{}", free()?)));
        }
    }
    let resolved = |listed: &str| {
        let host = listed.rsplit_once(':').map_or(listed, |(host, _)| host);
        serving
            .iter()
            .find(|(name, _)| *name == host)
            .map(|(_, at)| at.clone())
    };
    let storage = table(&mut file, &["storage"]);
    if let Some(Value::String(address)) = storage
        .get_mut("witness")
        .and_then(|witness| witness.get_mut("address"))
        && let Some(at) = resolved(address)
    {
        *address = at;
    }
    if let Some(Value::Array(nodes)) = storage.get_mut("nodes") {
        for listed in nodes.iter_mut() {
            if let Value::String(text) = listed
                && let Some(at) = resolved(text)
            {
                *text = at;
            }
        }
    }
    let tester = runtime::plane::local::running_as().map_err(Error::told)?;
    let certificates = testers()?;
    let cluster_tester = file
        .get_mut("operate")
        .and_then(Value::as_table_mut)
        .is_some_and(|operate| resolve_tester(operate, &tester));
    for (name, declares) in declared {
        let node = table(&mut file, &["nodes", name]);
        node.insert("roles".to_string(), Value::String(declares.words()));
        table(&mut file, &["nodes", name, "service"])
            .insert("data".to_string(), Value::String("data".to_string()));
        let operate = table(&mut file, &["nodes", name, "operate"]);
        operate.insert("local".to_string(), Value::String(endpoint(cluster, name)));
        operate.insert(
            "listen".to_string(),
            Value::String(format!("127.0.0.1:{}", free()?)),
        );
        // The tester's web host runs as the tester, as the run does, and
        // relays the tester's browser to the node, which decides by the
        // browser's own certificate (ADR-0009, amendment 2026-11-01). The
        // tester operates each node by name (amendment 2026-11-07): on its
        // local endpoint by the account it runs as, and in the browser by
        // the operator certificate the System Tests' authority signed it.
        operate.insert(
            "relay".to_string(),
            Value::Array(vec![Value::String(tester.clone())]),
        );
        let assigned = resolve_tester(operate, &tester) || cluster_tester;
        let operators = operate
            .entry("operators")
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or_else(|| Error::told("[operate] operators must be a list".to_string()))?;
        if !assigned {
            operators.push(Value::String(tester.clone()));
        }
        for certificate in &certificates {
            if !operators
                .iter()
                .any(|entry| entry.as_str() == Some(certificate))
            {
                operators.push(Value::String(certificate.clone()));
            }
        }
        if let Some((_, at)) = serving
            .iter()
            .find(|(serving, _)| *serving == name.as_str())
        {
            table(&mut file, &["nodes", name, "storage"])
                .insert("listen".to_string(), Value::String(at.clone()));
        }
    }
    toml::to_string(&file).map_err(|error| Error::failed("the cluster's file", error))
}

/// Only the local development and test harness expands a role marker.
fn resolve_tester(operate: &mut Table, tester: &str) -> bool {
    let mut assigned = false;
    for list in ["observers", "operators", "developers"] {
        if let Some(Value::Array(names)) = operate.get_mut(list) {
            for entry in names {
                let Value::String(name) = entry else { continue };
                if name.trim() == "*" {
                    *name = tester.to_string();
                }
                assigned |= name.trim() == tester;
            }
        }
    }
    assigned
}

/// The testers: every person whose operator certificate the System Tests'
/// authority signed and still stands — the one `New-XmipCertificate
/// -Request` has signed for the tester before the web host starts — each
/// `CN=<person>`, as `Start-XmipOperationWeb -Tester` names the tester to
/// the web host. None where the authority signed none.
///
/// # Errors
///
/// Where the authority's register cannot be read.
fn testers() -> Result<Vec<String>, Error> {
    let now = observe::now_unix_nanos() / 1_000_000_000;
    let register = provision::register::Register::at(&crate::environment::authority());
    let records = register
        .records()
        .map_err(|error| Error::failed("the System Tests' authority", error))?;
    Ok(records
        .into_iter()
        .filter(|record| record.purpose == provision::Purpose::Operator.word())
        .filter(|record| matches!(record.standing(now), "current" | "renewal due"))
        .map(|record| format!("CN={}", record.subject))
        .collect())
}

/// The table at `path` in `file`, made where it is not.
#[expect(
    clippy::unreachable,
    reason = "each entry on the path is made a table the line before it is read as one"
)]
fn table<'a>(file: &'a mut Table, path: &[&str]) -> &'a mut Table {
    let mut at = file;
    for key in path {
        let entry = at
            .entry((*key).to_string())
            .or_insert_with(|| Value::Table(Table::new()));
        if !entry.is_table() {
            *entry = Value::Table(Table::new());
        }
        at = entry
            .as_table_mut()
            .unwrap_or_else(|| unreachable!("made a table"));
    }
    at
}

/// The local endpoint the run names the node `node` of `cluster`'s, so two
/// clusters' runs on one computer never meet on `xmip-<node>`.
#[must_use]
pub fn endpoint(cluster: &str, node: &str) -> String {
    format!("xmip-{cluster}-{node}")
}

/// `node`'s configuration, sliced from `text` under `cluster` into a folder
/// of its own in `area`, with its certificate from the System Tests'
/// authority (`environment::authority`) beside it: the configuration's
/// path.
pub(super) fn configured(
    text: &str,
    (cluster, node): (&str, &str),
    area: &Path,
) -> Result<PathBuf, Error> {
    let folder = area.join(node);
    std::fs::create_dir_all(&folder)
        .map_err(|error| Error::failed(folder.display().to_string(), error))?;
    let sliced = configure::slice_named(text, node, cluster).map_err(Error::told)?;
    let path = folder.join(format!("{node}.xmip"));
    let now = observe::now_unix_nanos() / 1_000_000_000;
    let authority = crate::environment::authority();
    let name = authority_name(&authority)?;
    let issuer = provision::host::authority(&authority, &name, now)
        .map_err(|error| Error::failed("the System Tests' authority", error))?;
    runtime::signed::delivered(&path, &issuer, text, &sliced).map_err(Error::told)?;
    unit_placed(&path, &folder)?;
    provision::node::issue_into(
        &authority,
        &name,
        node,
        &["127.0.0.1".to_string(), "localhost".to_string()],
        &folder.join("tls"),
        now,
    )
    .map_err(|error| Error::failed(format!("{node}'s certificate"), error))?;
    Ok(path)
}

/// The System Tests' Work Process unit copied beside the node's configuration
/// at `path`, in `folder`, where the node opens it: where a Work Process it
/// starts, its own or one its bindings give it, names the unit's module,
/// read as the node reads its slice (`runtime::start::read`, the execution
/// tree's `modules_to_start`), as an environment carries a module's library
/// to a machine's node. It is taken from beside the run's own program,
/// where the System Tests' build put it (`Invoke-XmipSystemTestBuild`), or a
/// test's, where cargo test built it. A slice the runtime does not build a
/// tree of is left to its node, which refuses it in its own words.
///
/// # Errors
///
/// Where the unit was not built, or it does not copy.
fn unit_placed(path: &Path, folder: &Path) -> Result<(), Error> {
    let declared = configure::Declarations::new();
    let Ok((document, applications, _)) = runtime::start::read(&path.display().to_string()) else {
        return Ok(());
    };
    let Ok((tree, _)) =
        runtime::execution_tree::build_execution_tree(document, &applications, &declared)
    else {
        return Ok(());
    };
    for module in &tree.modules_to_start {
        if module.name == crate::order_approval::ORIGIN.module
            || crate::carried::scenarios::SCENARIOS
                .iter()
                .any(|case| case.module == module.name)
        {
            copy_unit(folder, &module.name)?;
        }
    }
    Ok(())
}

fn copy_unit(folder: &Path, module: &str) -> Result<(), Error> {
    let file = process::generate::library_file(module);
    let built = file::built::found(Path::new("examples").join(&file)).ok_or_else(|| {
        Error::refused(format!(
            "the Work Process unit {file} was not built: Start-XmipTest builds it, \
             cargo build --examples in test/core/system-test"
        ))
    })?;
    std::fs::copy(&built, folder.join(&file))
        .map(drop)
        .map_err(|error| {
            Error::failed(
                format!("{} beside {}", built.display(), folder.display()),
                error,
            )
        })
}

/// The name the System Tests' authority kept in `place` was made under, read
/// from its certificate: `Initialize-XmipSystemTestAuthority` alone names
/// it, and makes it before a run starts any node.
///
/// # Errors
///
/// Where no authority is kept there, or its certificate names nothing.
fn authority_name(place: &Path) -> Result<String, Error> {
    let path = place.join(provision::issuer::CERTIFICATE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        Error::refused(format!(
            "no System Tests authority at {}: {error}; Start-XmipTest makes it",
            path.display()
        ))
    })?;
    tls::certificate::Certificate::first(&text)
        .and_then(|parsed| parsed.common_name())
        .map_err(|error| Error::failed(path.display().to_string(), error))?
        .ok_or_else(|| {
            Error::refused(format!(
                "the System Tests' authority at {} names nothing",
                path.display()
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scenario_places_direct_and_processed_flows_on_their_declared_access_paths() {
        let declared = configure::cluster::capabilities(selected_cluster()).expect("cluster");
        let placements = placed::placements(selected_cluster(), &declared).expect("placements");
        for (name, access) in [
            ("Sales orders to ERP", "firewall-sales-orders-erp"),
            ("Order to cash documents from ERP", "firewall-erp-documents"),
            ("Purchase order responses from Party-B", "firewall-party-b"),
        ] {
            let placement = placements
                .iter()
                .find(|placed| placed.name == name)
                .expect("scenario artifact");
            let owner = declared
                .iter()
                .find(|(node, _)| node == &placement.node)
                .expect("configured node");
            assert!(owner.1.declared().iter().any(|word| word == access));
        }
        crate::reference_environment::firewall().expect("every placement has its opening");
        crate::reference_environment::proxies().expect("proxy settings agree");
    }

    #[test]
    fn only_the_requested_test_role_gets_the_current_account() {
        for role in ["observers", "operators", "developers"] {
            let mut roles = Table::new();
            roles.insert(
                role.to_string(),
                Value::Array(vec![Value::String("*".into())]),
            );
            assert!(resolve_tester(&mut roles, "tester"));
            assert_eq!(roles.len(), 1);
            assert_eq!(roles[role][0].as_str(), Some("tester"));
        }
    }

    #[test]
    fn two_runs_issue_their_nodes_under_the_one_system_test_authority() {
        // Every node the System Tests' own file declares, as it declares
        // them: a Location is placed by the Node capabilities a node
        // declares, the firewall's among them, so no fewer place the work
        // (ADR-0028 and ADR-0056, amendments 2026-12-08 and 2026-11-24); and
        // the test cluster's name.
        let declared = configure::cluster::capabilities(selected_cluster())
            .expect("the file's roles should be read");
        let cluster = crate::cluster_name().expect("the test cluster should be named");
        let base = crate::support::scratch("given");
        let now = observe::now_unix_nanos() / 1_000_000_000;
        let issuer = provision::Issuer::kept_or_made(
            &crate::environment::authority(),
            "Xmip System Tests test authority",
            now,
            3600,
        )
        .expect("the authority Start-XmipTest makes should be kept or made");
        let mut anchors = Vec::new();
        let mut nodes = Vec::new();
        for run in ["first", "second"] {
            let area = base.join(run);
            let work = placed(&declared, &area).expect("the work should be placed");
            let text = cluster_text(&cluster, &declared, &work)
                .expect("the cluster's text should be written");
            for (node, _) in &declared {
                let at = configured(&text, (&cluster, node), &area);
                nodes.push(at.expect("the node should be configured"));
                let tls = area.join(node).join("tls");
                let anchor = std::fs::read(tls.join(provision::node::ANCHORS_FILE));
                anchors.push(anchor.expect("the node's anchors should be read"));
            }
        }
        let authority = crate::environment::authority().join(provision::issuer::CERTIFICATE);
        let kept = std::fs::read(authority).expect("the System Tests' authority should be read");
        assert!(
            anchors.iter().all(|anchor| *anchor == kept),
            "one authority for every run"
        );

        // The tester's operator certificate, signed by that same authority as
        // `New-XmipCertificate -Request` has it signed, is one every node the
        // runs started relays for the tester's web host, which runs as the
        // run does (ADR-0009, the second amendment of 2026-11-01).
        let asked =
            provision::operator::request("tester@example.org").expect("a request should be made");
        let der = codec::pem::decode(provision::operator::REQUEST_LABEL, &asked.request)
            .expect("the request should decode")
            .remove(0);
        let chain = issuer
            .sign(&der, provision::Purpose::Operator, now - 60, now + 3600)
            .expect("the request should be signed");
        let leaf = codec::pem::decode("CERTIFICATE", &chain)
            .expect("the chain should decode")
            .remove(0);
        // And the web host's listener, which `Start-XmipOperationWeb` has the
        // same authority issue, is one each node's anchors hold, as the
        // browser's handshake is checked against (ADR-0009, amendment
        // 2026-11-02).
        let place = crate::environment::authority();
        let host = provision::host::issue_into(
            &place,
            &authority_name(&place).expect("the authority should be named"),
            "127.0.0.1",
            &base.join("host"),
            now,
        )
        .expect("the host's certificate should be issued");
        let host = std::fs::read_to_string(host.certificate)
            .expect("the host's certificate should be read");
        let host = codec::pem::decode("CERTIFICATE", &host)
            .expect("the host's chain should decode")
            .remove(0);
        let tester =
            runtime::plane::local::running_as().expect("the run's account should be known");
        for path in &nodes {
            assert!(
                relayed(path, &tester, &leaf, &host),
                "{} relays the tester",
                path.display()
            );
            // Over loopback no SYN is lost: no connect of the run sends one
            // again, each node's own slice says.
            assert_eq!(retransmissions(path), Some(0), "{}", path.display());
        }

        // A run started once the tester holds that certificate lists the
        // tester an operator on every node, by the run's account and by the
        // certificate's subject (ADR-0009, amendment 2026-11-07).
        let later = base.join("third");
        let work = placed(&declared, &later).expect("the work should be placed");
        let text =
            cluster_text(&cluster, &declared, &work).expect("the cluster's text should be written");
        let file: Table = text.parse().expect("the file should be TOML");
        for (node, _) in &declared {
            let operators = file["nodes"][node]["operate"]["operators"]
                .as_array()
                .expect("each node should list its operators");
            for name in [tester.as_str(), "CN=tester@example.org"] {
                assert!(
                    operators.iter().any(|it| it.as_str() == Some(name)),
                    "{name}"
                );
            }
        }
    }

    /// The System Tests' Work Process unit is beside each node of a run that
    /// opens it, the nodes the placement runs the Work Process on, and
    /// beside no other: the run gives a node what its own reading of its
    /// slice starts.
    #[test]
    fn the_work_process_unit_is_placed_beside_each_node_that_opens_it_and_no_other() {
        let declared = configure::cluster::capabilities(selected_cluster())
            .expect("the file's roles should be read");
        let running: Vec<String> = placed::placements(selected_cluster(), &declared)
            .expect("the work should be placed")
            .into_iter()
            .filter(|placement| placement.placed == Placed::Process)
            .map(|placement| placement.node)
            .collect();
        let cluster = crate::cluster_name().expect("the test cluster should be named");
        let base = crate::support::scratch("given-unit");
        let now = observe::now_unix_nanos() / 1_000_000_000;
        provision::Issuer::kept_or_made(
            &crate::environment::authority(),
            "Xmip System Tests test authority",
            now,
            3600,
        )
        .expect("the authority Start-XmipTest makes should be kept or made");
        let area = base.join("run");
        let text = cluster_text(
            &cluster,
            &declared,
            &placed(&declared, &area).expect("the work should be placed"),
        )
        .expect("the cluster's text should be written");
        let file = crate::order_approval::library_file();
        let mut beside = Vec::new();
        for (node, _) in &declared {
            configured(&text, (&cluster, node), &area).expect("the node should be configured");
            let placed = area.join(node).join(&file).is_file();
            assert_eq!(placed, running.contains(node), "{node}: the unit beside it");
            if placed {
                beside.push(node.clone());
            }
        }
        assert!(
            !beside.is_empty(),
            "some node of the file runs the Work Process"
        );
    }

    /// The owner's node plan, 2026-11-22, held over the System Tests' own
    /// files as a run places them, every node found by what it declares:
    /// every node serving a stage takes work; the Work Process runs on every
    /// work processing node; a node serving every stage receives documents
    /// and sends them on itself, no Work Process between; other documents go
    /// from a receiving node to a sending one; and every Location placed
    /// crosses the firewall at an opening of its own, each far end reaching
    /// one or two nodes of the kind it meets and never every one (the owner,
    /// 2026-12-08: *Just keep 1-2 so you can see that not every RX is
    /// accepted on any node. The inverted goes for the TX side*).
    #[test]
    fn the_system_test_files_put_every_node_and_far_end_of_the_plan_to_work() {
        use crate::external::named;
        use std::collections::BTreeSet;
        use xfirewall::{Direction, Opening, Place};
        let declared = configure::cluster::capabilities(selected_cluster())
            .expect("the file's roles should be read");
        let roles = |node: &str| {
            let found = declared.iter().find(|(name, _)| name == node);
            let (_, capability) = found.expect("the node should be declared");
            capability.roles().to_vec()
        };
        let placements =
            placed::placements(selected_cluster(), &declared).expect("the work should be placed");
        let of = |kind: Placed| placements.iter().filter(move |one| one.placed == kind);
        for (node, declares) in &declared {
            let serves = !declares.stages().is_empty();
            let works = placements.iter().any(|one| one.node == *node);
            assert_eq!(works, serves, "{node} takes work where it serves a stage");
        }
        let running: Vec<&str> = of(Placed::Process).map(|one| one.node.as_str()).collect();
        let processing = declared.iter().filter(|(_, declares)| {
            declares.roles().contains(&NodeRole::WorkProcessing) && !declares.serves_every_stage()
        });
        for (node, _) in processing {
            assert!(
                running.contains(&node.as_str()),
                "the Work Process on {node}"
            );
        }
        let documents =
            crate::documents::Documents::shipped().expect("the shipped documents should be read");
        let sending = |port: &str| {
            let found = of(Placed::Send).find(|one| one.name == port);
            let send = found.expect("the port should be a placed Send Port");
            send.node.clone()
        };
        let (mut in_one, mut across) = (BTreeSet::new(), BTreeSet::new());
        for location in of(Placed::Receive) {
            for document in documents
                .of(&location.name, &location.folded())
                .expect("each location's own documents should be read")
            {
                let processed =
                    documents.processed(&document.bytes) != context::MessageContext::new();
                for port in documents.routed(&document.bytes) {
                    let to = sending(&port);
                    if to == location.node && !processed {
                        in_one.insert(location.node.clone());
                    } else if to != location.node {
                        across.insert((location.node.clone(), to));
                    }
                }
            }
        }
        assert!(
            in_one
                .iter()
                .any(|node| NodeRole::serve_every_stage(&roles(node))),
            "a node serving every stage receives and sends a route itself: {in_one:?}"
        );
        assert!(
            across
                .iter()
                .any(|(from, to)| roles(from).contains(&NodeRole::Receiving)
                    && roles(to).contains(&NodeRole::Sending)),
            "documents go from a receiving node to a sending one: {across:?}"
        );
        let far = named(selected_cluster()).expect("the far ends should be named");
        let firewall = crate::reference_environment::firewall().expect("the firewall should read");
        let crossing = of(Placed::Receive)
            .map(|one| (one, Direction::Inbound))
            .chain(of(Placed::Send).map(|one| (one, Direction::Outbound)));
        for (placement, direction) in crossing {
            let place = Place::Path(placement.folded());
            let opened = firewall.far_end_at(&placement.node, direction, &place);
            assert!(
                opened.is_some(),
                "an opening carries {} on {}",
                placement.name,
                placement.node
            );
        }
        let sides = [
            (&far.senders, Direction::Inbound, Placed::Receive),
            (&far.receivers, Direction::Outbound, Placed::Send),
        ];
        for (names, direction, kind) in sides {
            let meeting: BTreeSet<&str> = of(kind).map(|one| one.node.as_str()).collect();
            for name in names {
                let reached: BTreeSet<&str> = firewall
                    .openings()
                    .iter()
                    .filter(|one| one.direction == direction && one.far_end() == name)
                    .map(Opening::node)
                    .collect();
                assert!(
                    !reached.is_empty()
                        && reached.is_subset(&meeting)
                        && reached.len() < meeting.len(),
                    "{name} reaches a configured subset of {meeting:?}, not all: {reached:?}"
                );
            }
        }
    }

    /// The plan's work runs where the file says its environment is: the
    /// Work Process where its module is installed, on the work processing
    /// node alone and on no node serving every stage, and each piece of work
    /// only on a node
    /// declaring every Node capability it requires (ADR-0056, amendment
    /// 2026-11-24).
    #[test]
    fn the_plan_s_work_runs_on_the_nodes_declaring_what_it_requires() {
        let declared = configure::cluster::capabilities(selected_cluster())
            .expect("the file's roles should be read");
        let of = |node: &str| {
            let found = declared.iter().find(|(name, _)| name == node);
            found.expect("the node should be declared").1.clone()
        };
        let designed = configure::applications(selected_cluster())
            .expect("the file's Applications should be read");
        let requires = |placement: &Placement| -> Vec<String> {
            let application = designed
                .iter()
                .find(|one| one.name == placement.application);
            let application = application.expect("each placement's Application should be designed");
            let named = |name: &String| *name == placement.name;
            match placement.placed {
                Placed::Receive => application
                    .receive_locations
                    .iter()
                    .find(|one| named(&one.name))
                    .map(|one| one.requires.clone()),
                Placed::Send => application
                    .send_ports
                    .iter()
                    .find(|one| named(&one.name))
                    .map(|one| one.requires.clone()),
                Placed::Process => application
                    .work_processes
                    .iter()
                    .find(|one| named(&one.name))
                    .map(|one| one.requires.clone()),
            }
            .expect("each placement should be designed")
        };
        let placements =
            placed::placements(selected_cluster(), &declared).expect("the work should be placed");
        assert!(
            placements.iter().any(|one| !requires(one).is_empty()),
            "some work requires"
        );
        for placement in &placements {
            let node = of(&placement.node);
            for word in requires(placement) {
                assert!(
                    node.declared().contains(&word),
                    "{placement:?} on a node declaring {word}"
                );
            }
        }
        let running: Vec<&Placement> = placements
            .iter()
            .filter(|one| one.placed == Placed::Process)
            .collect();
        assert!(!running.is_empty(), "the Work Process runs");
        for placement in running {
            let node = of(&placement.node);
            assert!(
                node.roles().contains(&NodeRole::WorkProcessing),
                "{placement:?}"
            );
            assert!(
                !node.serves_every_stage(),
                "no node serving every stage runs it: {placement:?}"
            );
        }
    }

    /// The `[tuning] connect_retransmissions` the node configured at `path`
    /// says, if it says one.
    fn retransmissions(path: &Path) -> Option<i64> {
        let text = std::fs::read_to_string(path).expect("the node's configuration should be read");
        let table: Table = text.parse().expect("the file should be TOML");
        table
            .get("tuning")
            .and_then(|tuning| tuning.get("connect_retransmissions"))
            .and_then(Value::as_integer)
    }

    // Whether the node configured at `path` relays for `through` the caller
    // `leaf` (DER) proves, met at the web host's listener `host` (DER): its
    // own `[operate] relay` and `anchors`, read as the node reads them, and
    // its own verification of both (`plane::vouched::verified`, as
    // `plane::possessed` asks it).
    fn relayed(path: &Path, through: &str, leaf: &[u8], host: &[u8]) -> bool {
        let text = std::fs::read_to_string(path).expect("the node's configuration should be read");
        let table: Table = text.parse().expect("the file should be TOML");
        let operate = table["operate"]
            .as_table()
            .expect("the node should have [operate]");
        let relay: Vec<String> = operate["relay"]
            .as_array()
            .expect("[operate] should list relay")
            .iter()
            .filter_map(|named| named.as_str().map(str::to_string))
            .collect();
        let anchors = path
            .parent()
            .expect("the configuration should be in a folder")
            .join(
                operate["anchors"]
                    .as_str()
                    .expect("[operate] should name anchors"),
            );
        let anchors = std::fs::read_to_string(anchors).expect("the node's anchors should be read");
        let clock = std::sync::Arc::new(xcore::SystemClock);
        let relaying = runtime::plane::vouched::Relaying::new(relay, &anchors, clock)
            .expect("relaying should be read");
        let verified = |certificate: &[u8], usage| {
            runtime::plane::vouched::verified(&relaying, &[certificate.to_vec()], usage).is_ok()
        };
        relaying.relays(through)
            && verified(leaf, authenticate::x509::Usage::ClientAuth)
            && verified(host, authenticate::x509::Usage::Any)
    }
}
