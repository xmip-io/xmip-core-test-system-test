//! Customer Order as a loadable unit of the live System Tests.
#[path = "interchange/fields.rs"]
mod interchange;

process::export_work_process!(
    flow = interchange::Business::open(
        include_bytes!(concat!(env!("OUT_DIR"), "/Customer Order.program")),
        "Item Quantity Available Capacity QuotedPrice FinishDate PromisedDate",
    ),
    unit = "CustomerOrder",
    version = (0, 1, 0)
);
