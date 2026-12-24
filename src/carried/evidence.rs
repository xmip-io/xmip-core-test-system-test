//! Stream one outstanding destination at a time without copying payloads.
use std::io::{self, Write};

use super::Carried;

impl Carried {
    pub(crate) fn pending_evidence(&self, out: &mut impl Write) -> io::Result<()> {
        for (stamp, drop) in &self.dropped {
            let from = &self.drops[drop.location].binding.placement;
            for port in &drop.ports {
                writeln!(out, "[[pending]]")?;
                for (key, value) in [
                    ("stamp", stamp),
                    ("file", &drop.name),
                    ("node", &from.node),
                    ("location", &from.name),
                    ("destination", port),
                ] {
                    writeln!(out, "{key} = {}", toml::Value::String(value.clone()))?;
                }
                writeln!(out, "age_ms = {}", drop.at.elapsed().as_millis())?;
            }
        }
        Ok(())
    }
}
