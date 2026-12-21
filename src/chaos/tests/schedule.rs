use super::*;

#[test]
fn panic_alone_interrupts_every_node_between_minute_handovers() {
    let (_directory, audit) = audit();
    for level in [Stress::Chaos, Stress::Panic] {
        let mut owned = Owned::new(5);
        owned.capabilities[3..].fill(node::Capability::of(&[node::NodeRole::Storage]));
        let mut drill = Failover::scheduled(Chaos::controller(level, 17), true);
        let mut switches = Vec::new();
        let mut blackouts = Vec::new();
        let mut down = false;
        for second in 0..=285 {
            let before = owned.switches;
            let roles = if before.is_multiple_of(2) {
                (3, 4)
            } else {
                (4, 3)
            };
            let pair = (owned.running[3] && owned.running[4]).then_some(roles);
            drill.sample(
                &mut owned,
                pair,
                Duration::ZERO,
                Duration::from_secs(second),
                &audit,
            );
            if before != owned.switches {
                switches.push(second);
            }
            let offline = !owned.running.iter().any(|running| *running);
            if offline && !down {
                blackouts.push(second);
            }
            down = offline;
        }
        assert_eq!(switches, [60, 120, 180, 240]);
        if level == Stress::Panic {
            assert_eq!(blackouts, [150, 270]);
        } else {
            assert_eq!(blackouts, [] as [u64; 0]);
        }
        drill
            .restore(&mut owned, &audit)
            .expect("all nodes recover");
        assert!(owned.running.iter().all(|running| *running));
    }
}
