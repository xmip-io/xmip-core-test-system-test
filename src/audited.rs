//! Whether everything that happened is in the audit (the owner, 2026-12-27,
//! of the stress level Panic: *things still get Audited*; ADR-0028,
//! amendment 2026-12-27): read from the databases the run's Storage nodes
//! left, once every node has stopped: what the audit keeper kept and what
//! still waits for it (open problem 719).
//!
//! Each Storage node is held to itself: every Message a Receive Location
//! received has the audit record of its Publication, and every Journey a
//! Send Port sent or tried has one of a send. And the audit is held to what
//! was seen outside the cluster: at least as many deliveries are audited as
//! files arrived at the Parties, which the far ends counted and no node did.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use configure::placed::Placed;
use persist::storage::{Ask, Embedded, Query, Span, Step, XmipStorage};
use runtime::linked::{Linked, LinkedEngine, LinkedKeyStore};
use xaudit::audit_entry;

use crate::Error;
use crate::carried::Binding;

/// What a run that stopped left to be read: each Storage node's name and
/// configuration, and where each Location was placed.
#[derive(Debug)]
pub struct Stopped {
    pub stores: Vec<(String, PathBuf)>,
    pub bindings: Vec<Binding>,
}

/// What one Storage node's audit holds.
#[derive(Debug, Default)]
struct Audit {
    /// The Messages whose Publication is audited.
    published: HashSet<String>,
    /// The Journeys a send of is audited, whatever came of it.
    tried: HashSet<u128>,
    /// The sends audited as delivered.
    delivered: u64,
}

impl Stopped {
    /// Hold every Storage node's audit to what it did, and the fullest to
    /// the `arrived` files the far ends took. In words, how much was held.
    ///
    /// # Errors
    ///
    /// REFUSED, naming the node and up to three of what is missing; or
    /// where a node's databases cannot be read.
    pub fn verify(&self, arrived: u64) -> Result<String, Error> {
        let linked = linked();
        let mut most = 0;
        let mut words = Vec::new();
        for (name, configuration) in &self.stores {
            let audit = self.held(name, configuration, &linked)?;
            most = most.max(audit.delivered);
            words.push(format!(
                "{name}: {} received and {} deliveries audited",
                audit.published.len(),
                audit.delivered
            ));
        }
        if most < arrived {
            return Err(Error::refused(format!(
                "{arrived} files arrived and {most} deliveries are audited"
            )));
        }
        Ok(words.join("; "))
    }

    fn held(&self, name: &str, configuration: &Path, linked: &Linked) -> Result<Audit, Error> {
        let read = |why| Error::refused(format!("the audit of {name} was not read: {why}"));
        let node = runtime::storage::stopped(configuration, linked).map_err(read)?;
        let mut audit = Audit::default();
        node.written_audit(|facts, body| match facts.action.as_str() {
            "publish" => {
                let said = audit_entry::parse(&body).entries;
                audit.published.extend(
                    said.into_iter()
                        .filter_map(|mut one| one.properties.remove("message")),
                );
            }
            "send" => {
                audit.tried.extend(facts.journey);
                audit.delivered += u64::from(facts.phase == "Finished");
            }
            _ => {}
        })
        .map_err(Error::of)?;
        let mut missing = Vec::new();
        for one in &self.bindings {
            let step = match one.placement.placed {
                Placed::Receive => Step::Received,
                Placed::Send => Step::Sent,
                Placed::Process => continue,
            };
            for hop in hops(&node, step, &one.placement.name)? {
                let found = match step {
                    Step::Received => {
                        let message = xcore::XmipMessageId::new(hop.message).to_string();
                        audit.published.contains(&message)
                    }
                    _ => hop
                        .journey
                        .is_some_and(|journey| audit.tried.contains(&journey)),
                };
                if !found {
                    missing.push(format!(
                        "{} at {} of the Message {}",
                        step.word(),
                        one.placement.name,
                        xcore::XmipMessageId::new(hop.message)
                    ));
                }
            }
        }
        if missing.is_empty() {
            return Ok(audit);
        }
        Err(Error::refused(format!(
            "{name} did {} steps its audit does not hold: {}",
            missing.len(),
            missing[..missing.len().min(3)].join(", ")
        )))
    }
}

/// Every hop of `step` at the Location `definition`.
fn hops<R: persist::Engine + 'static, A: persist::Engine>(
    node: &Embedded<R, A>,
    step: Step,
    definition: &str,
) -> Result<Vec<persist::storage::HopRecord>, Error>
where
    Embedded<R, A>: XmipStorage,
{
    let asked = Query {
        ask: Ask::HopsAt {
            step,
            definition: definition.to_string(),
            at: Span::ALL,
        },
        most: u32::MAX,
        newest_first: false,
    };
    let mut found = Vec::new();
    for hop in node.query(&asked).map_err(Error::of)? {
        found.extend(node.read_hop(hop).map_err(Error::of)?);
    }
    Ok(found)
}

/// The engines and the key store the nodes keep their databases with, as
/// `xmip-service` links them.
fn linked() -> Linked {
    let sqlite: runtime::linked::OpenEngine = |at| Ok(Box::new(sqlite::Sqlite::open(at)?));
    let key_store = cfg_select! {
        windows => LinkedKeyStore::new("xmip-core-secret-dpapi", |at| {
            Box::new(secret::Held::new(secret_dpapi::Dpapi::new(at)))
        }),
        _ => LinkedKeyStore::new("xmip-core-secret-file", |at| {
            Box::new(secret::Held::new(secret_file::KeyFile::new(at)))
        }),
    };
    Linked {
        engine: Some(LinkedEngine::new(configure::store::ENGINE, |at| {
            Ok(Box::new(rocksdb::RocksDb::open(at)?))
        })),
        administration: Some(LinkedEngine::new(runtime::storage::ADMINISTRATION, sqlite)),
        key_stores: vec![key_store],
        ..Linked::default()
    }
}
