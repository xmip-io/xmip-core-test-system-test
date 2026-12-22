use super::exercise;

#[test]
fn a_partial_recall_stays_open_across_checkpoints() {
    let source = include_str!("../../processes/Product Recall.bpmn");
    exercise(source, |case| {
        case.expect(&[("Dispatched", "0")], "Block all remaining stock");
    });
    exercise(source, |case| {
        case.expect(
            &[("Dispatched", "11")],
            "Block stock and notify affected customers",
        );
        case.expect(
            &[("Recovered", "9"), ("Dispatched", "9")],
            "Trace missing units",
        );
        case.expect(&[("Recovered", "12")], "Trace missing units");
        case.expect(&[("Recovered", "11")], "Complete recall");
    });
}

const RETURN: &str = include_str!("../../processes/Customer Return.bpmn");

#[test]
fn invalid_or_previously_refunded_returns_do_not_reach_the_warehouse() {
    for (credit, refunded) in [("101", "0"), ("0", "0"), ("-1", "0"), ("100", "100")] {
        exercise(RETURN, |case| {
            case.expect(
                &[("Paid", "100"), ("Credit", credit), ("Refunded", refunded)],
                "Reject refund request",
            );
        });
    }
}

#[test]
fn a_refund_needs_the_right_warehouse_inspection() {
    for (inspection, outcome) in [
        ("failed", "Hold for inspection review"),
        ("passed", "Issue refund"),
    ] {
        exercise(RETURN, |case| {
            case.expect(
                &[("Paid", "100"), ("Credit", "100"), ("Refunded", "0")],
                "Request inspection",
            );
            let reply = [("Inspection", inspection)];
            case.refuse("other-return", &reply, process::Refused::NotWaiting);
            case.expect(&reply, outcome);
            case.refuse("case-42", &reply, process::Refused::Ended);
        });
    }
}
