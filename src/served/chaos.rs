//! Lifecycle control holds the actual children and their original launch paths.

use std::sync::mpsc::TryRecvError;

use super::{Served, reason, spawned};
use crate::Error;
use crate::chaos::Targets;

impl Targets for Served {
    fn names(&self) -> Vec<String> {
        self.started.iter().map(|one| one.name.clone()).collect()
    }

    fn capability(&self, index: usize) -> node::Capability {
        self.started[index].capability.clone()
    }

    fn handover(&mut self, index: usize) -> Result<(), Error> {
        let one = &mut self.started[index];
        if !one.stores || one.child.try_wait().map_err(Error::of)?.is_some() {
            return Err(Error::refused("expected a running storage child"));
        }
        let input = one
            .child
            .stdin
            .take()
            .ok_or_else(|| Error::refused("already stopping"))?;
        drop(input);
        Ok(())
    }

    fn interrupt(&mut self, index: usize) -> Result<(), Error> {
        let one = &mut self.started[index];
        if one.child.try_wait().map_err(Error::of)?.is_some() {
            return Err(Error::refused("exited before its planned disruption"));
        }
        one.child.kill().map_err(Error::of)?;
        Ok(())
    }

    fn running(&mut self, index: usize) -> Result<bool, Error> {
        self.started[index]
            .child
            .try_wait()
            .map(|exit| exit.is_none())
            .map_err(Error::of)
    }

    fn restart(&mut self, index: usize) -> Result<(), Error> {
        if self.running(index)? {
            return Err(Error::refused(
                "refusing a second instance of a running node",
            ));
        }
        let one = &mut self.started[index];
        let (child, said) = spawned(&one.image, &one.configuration, &one.area)?;
        one.child = child;
        one.accepting = Some(said);
        Ok(())
    }

    fn reason(&self, index: usize) -> String {
        reason::of(&self.started[index].configuration)
    }

    fn ready(&mut self, index: usize) -> Result<bool, Error> {
        let one = &mut self.started[index];
        let Some(said) = one.accepting.as_ref() else {
            return Ok(runtime::running::activation::readiness(
                &one.configuration.to_string_lossy(),
            )
            .is_ok());
        };
        let accepts = format!("{} accepts work", one.scope);
        loop {
            match said.try_recv() {
                Ok(line) if line.contains(&accepts) => {
                    one.accepting = None;
                    return Ok(runtime::running::activation::readiness(
                        &one.configuration.to_string_lossy(),
                    )
                    .is_ok());
                }
                Ok(_) => {}
                // Output can close just before try_wait observes the exit. The
                // lifecycle retries exited children within the original deadline.
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return Ok(false),
            }
        }
    }
}
