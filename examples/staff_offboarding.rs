//! Staff Offboarding as a loadable unit of the live System Tests.
#[path = "interchange/fields.rs"]
mod interchange;

process::export_work_process!(
    flow = interchange::Business::open(
        include_bytes!(concat!(env!("OUT_DIR"), "/Staff Offboarding.program")),
        "Employee Card Password Account Clothing Equipment",
    ),
    unit = "StaffOffboarding",
    version = (0, 1, 0)
);
