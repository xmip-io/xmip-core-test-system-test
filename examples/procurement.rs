//! Procurement as a loadable unit of the live System Tests.
#[path = "interchange/fields.rs"]
mod interchange;

process::export_work_process!(
    flow = interchange::Business::open(
        include_bytes!(concat!(env!("OUT_DIR"), "/Procurement.program")),
        "Item Quantity Limit Approval Supplier Cost PromisedDate Received Invoiced",
    ),
    unit = "Procurement",
    version = (0, 1, 0)
);
