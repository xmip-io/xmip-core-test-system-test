//! Draw any cluster configuration through the runtime's one configured topology.

use std::error::Error;
use std::io::Write;
use std::path::Path;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [configuration, output] = arguments.as_slice() else {
        return Err("usage: configuration_topology <cluster.xmip> <preview.xmip>".into());
    };
    let source = std::fs::read_to_string(configuration)?;
    let publication = runtime::configured_topology::publication(Path::new(configuration), &source)?;
    publication.write(Path::new(output))?;
    writeln!(std::io::stdout(), "OK configured topology: {configuration}")?;
    Ok(())
}
