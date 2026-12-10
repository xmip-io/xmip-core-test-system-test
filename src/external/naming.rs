//! The far ends a cluster file names in `[environment.far_ends]`, each by
//! a name its process is called by (ADR-0028, amendment 2026-11-22): its
//! senders, its receivers and the proxies its proxy settings name
//! (ADR-0079).

use crate::Error;

/// Where a cluster file names its far ends.
const FAR_ENDS: &str = "cluster.xmip's [environment.far_ends]";

/// The far ends a cluster file names, each by its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub senders: Vec<String>,
    pub receivers: Vec<String>,
    /// The proxies the proxy settings beside it name, each run as a far end
    /// of its own (ADR-0079); none where it names none.
    pub proxies: Vec<String>,
}

/// The far ends the cluster file `text` names in `[environment.far_ends]`:
/// its `senders`, its `receivers` and its `proxies`. The System Tests' is
/// `crate::reference_environment::CLUSTER`.
///
/// # Errors
///
/// REFUSED, in words, where the file does not read, names no sender or no
/// receiver, or names one no process can be called or one twice.
pub fn named(text: &str) -> Result<Named, Error> {
    let file: toml::Table = text
        .parse()
        .map_err(|error| Error::failed(format!("REFUSED: {FAR_ENDS}"), error))?;
    let table = file
        .get("environment")
        .and_then(|environment| environment.get("far_ends"));
    let listed = |key: &str| -> Vec<String> {
        table
            .and_then(|table| table.get(key))
            .and_then(toml::Value::as_array)
            .map_or_default(|names| {
                names
                    .iter()
                    .filter_map(|name| name.as_str().map(str::to_string))
                    .collect()
            })
    };
    let list = |key: &str| -> Result<Vec<String>, Error> {
        let names = listed(key);
        if names.is_empty() {
            return Err(Error::refused(format!(
                "REFUSED: {FAR_ENDS} names no {key}"
            )));
        }
        Ok(names)
    };
    let named = Named {
        senders: list("senders")?,
        receivers: list("receivers")?,
        proxies: listed("proxies"),
    };
    let mut seen: Vec<&String> = Vec::new();
    let every = named.senders.iter().chain(&named.receivers);
    for name in every.chain(&named.proxies) {
        if !crate::image::shaped(name) {
            return Err(Error::refused(format!(
                "REFUSED: {FAR_ENDS} names {name}: a far end's name is letters, digits and \
                 hyphens starting with a letter, since its process is named for it"
            )));
        }
        if seen.contains(&name) {
            return Err(Error::refused(format!(
                "REFUSED: {FAR_ENDS} names {name} twice"
            )));
        }
        seen.push(name);
    }
    Ok(named)
}
