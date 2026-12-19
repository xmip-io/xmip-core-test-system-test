//! The simulated cluster controls its own children through the same scheduler.

use super::Cluster;
use crate::Error;
use crate::chaos::Targets;

impl Targets for Cluster {
    fn names(&self) -> Vec<String> {
        self.names().map(str::to_string).collect()
    }

    fn capability(&self, index: usize) -> node::Capability {
        self.orders.capability(&self.nodes[index].name)
    }

    fn interrupt(&mut self, index: usize) -> Result<(), Error> {
        let member = &mut self.nodes[index];
        let child = member
            .child
            .as_mut()
            .ok_or_else(|| Error::refused("exited before its planned crash"))?;
        child.kill().map_err(Error::of)?;
        Ok(())
    }

    fn running(&mut self, index: usize) -> Result<bool, Error> {
        let member = &mut self.nodes[index];
        member.reap();
        Ok(member.alive())
    }

    fn restart(&mut self, index: usize) -> Result<(), Error> {
        if self.running(index)? {
            return Err(Error::refused(
                "refusing a second instance of a running node",
            ));
        }
        let member = &self.nodes[index];
        let beat = crate::heartbeat::beside(&member.path);
        if beat.exists() {
            std::fs::remove_file(beat).map_err(Error::of)?;
        }
        let child = self.start(&member.name, &member.path).map_err(Error::of)?;
        self.nodes[index].restarted(child);
        self.nodes[index].restarts += 1;
        Ok(())
    }

    fn ready(&mut self, index: usize) -> Result<bool, Error> {
        let member = &mut self.nodes[index];
        member.listen();
        Ok(member.beating())
    }
}
