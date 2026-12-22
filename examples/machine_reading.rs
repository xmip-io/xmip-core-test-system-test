//! Machine Reading as a loadable unit of the live System Tests.
#[path = "interchange/fields.rs"]
mod interchange;

process::export_work_process!(
    flow = interchange::Business::open(
        include_bytes!(concat!(env!("OUT_DIR"), "/Machine Reading.program")),
        "Sequence Previous Age MaximumAge Temperature Limit",
    ),
    unit = "MachineReading",
    version = (0, 1, 0)
);
