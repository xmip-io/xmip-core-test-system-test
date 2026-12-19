//! The far ends a cluster file names.

use super::*;

/// The far ends are the Reference Environment's, in its
/// `[environment.far_ends]`: no file of their own.
#[test]
fn the_cluster_file_names_three_senders_and_three_receivers() {
    let named = named(selected_cluster()).expect("the cluster file should name its far ends");
    assert_eq!((named.senders.len(), named.receivers.len()), (3, 3));
}

#[test]
fn a_file_naming_none_twice_or_what_no_process_can_be_called_is_refused() {
    let file = |senders: &str, receivers: &str| {
        format!("[environment.far_ends]\nsenders = [{senders}]\nreceivers = [{receivers}]\n")
    };
    let refused = |text: &str| named(text).expect_err("it should be refused").to_string();
    let empty = refused(&file("", "\"a\""));
    assert!(
        empty.contains("cluster.xmip's [environment.far_ends] names no senders"),
        "{empty}"
    );
    let twice = refused(&file("\"a\"", "\"a\""));
    assert!(twice.contains("names a twice"), "{twice}");
    let shapeless = refused(&file("\"a b\"", "\"c\""));
    assert!(
        shapeless.contains("letters, digits and hyphens"),
        "{shapeless}"
    );
    let none = refused("[nodes]\n");
    assert!(none.contains("names no senders"), "{none}");
}
