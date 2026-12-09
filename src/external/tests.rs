//! The far ends a cluster file names.

use super::*;

/// The far ends are the Reference Environment's, in its
/// `[environment.far_ends]`: no file of their own.
#[test]
fn the_cluster_file_names_three_senders_and_three_receivers() {
    let named = named(CLUSTER).expect("the cluster file's far ends");
    assert_eq!((named.senders.len(), named.receivers.len()), (3, 3));
}

#[test]
fn a_file_naming_none_twice_or_what_no_process_can_be_called_is_refused() {
    let file = |senders: &str, receivers: &str| {
        format!("[environment.far_ends]\nsenders = [{senders}]\nreceivers = [{receivers}]\n")
    };
    let refused = named(&file("", "\"a\"")).expect_err("no sender");
    assert!(
        refused.contains("cluster.xmip's [environment.far_ends] names no senders"),
        "{refused}"
    );
    let twice = named(&file("\"a\"", "\"a\"")).expect_err("twice");
    assert!(twice.contains("names a twice"), "{twice}");
    let shapeless = named(&file("\"a b\"", "\"c\"")).expect_err("shape");
    assert!(
        shapeless.contains("letters, digits and hyphens"),
        "{shapeless}"
    );
    let none = named("[nodes]\n").expect_err("a file naming no far end");
    assert!(none.contains("names no senders"), "{none}");
}
