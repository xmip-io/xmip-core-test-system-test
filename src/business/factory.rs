use super::exercise;

#[test]
fn a_quarantine_blocks_shipment_until_quality_releases_the_lot() {
    let source = include_str!("../../processes/Lot Release.bpmn");
    for (reply, outcome) in [
        ("release", "Release lot for shipment"),
        ("reject", "Block shipment and trace affected orders"),
    ] {
        exercise(source, |case| {
            case.expect(&[("QualityStatus", "quarantine")], "Quarantine lot");
            case.expect(&[("DecisionCode", reply)], outcome);
        });
    }
    exercise(source, |case| {
        case.expect(&[("QualityStatus", "released")], "Release lot for shipment");
    });
}

#[test]
fn repeated_orders_during_production_never_start_a_second_run() {
    exercise(
        include_str!("../../processes/Production Order.bpmn"),
        |case| {
            let job = [
                ("EventType", "order"),
                ("Item", "Steel plate"),
                ("Quantity", "5"),
            ];
            case.expect(&job, "Start production once");
            case.event(&job, None);
            case.event(&[("EventType", "started")], None);
            case.expect(
                &[("EventType", "completed"), ("Actual", "5")],
                "Report finished quantity",
            );
            case.refuse("case-42", &job, process::Refused::Ended);
        },
    );
}

#[test]
fn stale_and_replayed_readings_cannot_trigger_maintenance() {
    for (sequence, age, temperature, decision) in [
        ("42", "15", "80", "Record normal reading"),
        ("42", "15", "81", "Request maintenance review"),
        ("42", "16", "81", "Reject stale or repeated sample"),
        ("41", "0", "81", "Reject stale or repeated sample"),
        ("40", "1", "81", "Reject stale or repeated sample"),
        ("43", "-1", "81", "Reject stale or repeated sample"),
    ] {
        exercise(
            include_str!("../../processes/Machine Reading.bpmn"),
            |case| {
                case.expect(
                    &[
                        ("Sequence", sequence),
                        ("Previous", "41"),
                        ("Age", age),
                        ("MaximumAge", "15"),
                        ("Temperature", temperature),
                        ("Limit", "80"),
                    ],
                    decision,
                );
            },
        );
    }
}
