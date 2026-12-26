//! Measure real configuration projections separately from the repeated layout
//! of an already bound cluster. Neither measure represents payload throughput.

use observe::topology::layout::every_focus;
use std::path::Path;
use std::time::{Duration, Instant};
use xcore::latency::spread;

#[test]
fn configured_environments_keep_their_layout_within_a_millisecond() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("configuration");
    let mut files: Vec<_> = std::fs::read_dir(directory)
        .expect("environment directory")
        .map(|entry| entry.expect("configuration entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "xmip"))
        .collect();
    files.sort();
    assert_ne!(files, Vec::<std::path::PathBuf>::new());
    for path in files {
        let source = std::fs::read_to_string(&path).expect("configured cluster");
        let start = Instant::now();
        let publication = runtime::configured_topology::publication(&path, &source)
            .expect("bound configuration and matching firewall");
        let elapsed = start.elapsed();
        let topology = publication.topology.expect("configured nodes");
        let name = publication.node;
        println!(
            "{name}: projection {elapsed:?}, {} nodes, {} links, {} subscriptions",
            topology.nodes.len(),
            topology.links.len(),
            publication.subscriptions.len()
        );
        assert!(!topology.links.is_empty(), "{name}");
        let expected = every_focus(&topology);
        assert!(!expected.is_empty(), "{name}");
        let rounds = (0..100)
            .map(|_| {
                let at = Instant::now();
                let layout = every_focus(&topology);
                let took = at.elapsed();
                assert_eq!(layout, expected, "{name}");
                took
            })
            .collect();
        let time = spread(&format!("{name} all configured node positions"), rounds);
        assert!(
            time.fastest_of_five < Duration::from_millis(1),
            "{name}: {time:?}"
        );
    }
}
