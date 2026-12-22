use super::{Case, ScalarValue, exercise};

const ORDER: &str = include_str!("../../processes/Customer Order.bpmn");
const PURCHASE: &str = include_str!("../../processes/Procurement.bpmn");

#[test]
fn quote_stock_and_production_with_price_and_dates() {
    for stocked in [true, false] {
        exercise(ORDER, |case| {
            let item = ("Item", "Safety boot size 42");
            let answer = if stocked {
                case.expect(
                    &[
                        item,
                        ("Quantity", "4"),
                        ("Available", "4"),
                        ("StockPrice", "480 EUR"),
                        ("StockReady", "2027-01-03"),
                        ("StockDelivery", "2027-01-05"),
                    ],
                    "Ship from stock",
                )
            } else {
                case.expect(
                    &[item, ("Quantity", "4"), ("Available", "1")],
                    "Request production plan",
                );
                case.expect(
                    &[
                        item,
                        ("Capacity", "confirmed"),
                        ("QuotedPrice", "510 EUR"),
                        ("FinishDate", "2027-01-10"),
                        ("PromisedDate", "2027-01-12"),
                    ],
                    "Make to order",
                )
            };
            for (name, value) in [
                ("Product", item.1),
                ("Price", if stocked { "480 EUR" } else { "510 EUR" }),
                ("Ready", if stocked { "2027-01-03" } else { "2027-01-10" }),
                (
                    "Delivery",
                    if stocked { "2027-01-05" } else { "2027-01-12" },
                ),
            ] {
                assert_eq!(answer.get(name), Some(&ScalarValue::Text(value.into())));
            }
        });
    }
}

#[test]
fn unavailable_capacity_returns_a_reason_without_promising_a_date() {
    exercise(ORDER, |case| {
        let item = ("Item", "Custom workwear");
        case.expect(
            &[item, ("Quantity", "20"), ("Available", "0")],
            "Request production plan",
        );
        let answer = case.expect(
            &[item, ("Capacity", "none"), ("Explanation", "No fabric")],
            "Unable to fulfil",
        );
        assert_eq!(
            answer.get("Reason"),
            Some(&ScalarValue::Text("No fabric".into()))
        );
        assert!(answer.get("Delivery").is_none());
    });
}

fn approve(case: &mut Case<'_>) {
    case.expect(
        &[
            ("Item", "Steel plate"),
            ("Quantity", "5"),
            ("Limit", "800"),
            ("Approval", "approved"),
        ],
        "Request supplier confirmation",
    );
}

#[test]
fn supplier_and_invoice_cannot_override_the_approved_terms() {
    exercise(PURCHASE, |case| {
        case.expect(
            &[
                ("Approval", "rejected"),
                ("Quantity", "5"),
                ("Limit", "800"),
            ],
            "Purchase declined",
        );
    });
    for (reply, cost) in [("declined", "700"), ("confirmed", "801")] {
        exercise(PURCHASE, |case| {
            approve(case);
            case.expect(
                &[("Supplier", reply), ("Cost", cost)],
                "Review supplier response",
            );
        });
    }
    for (received, invoice, decision) in [
        ("5", "750", "Release payment"),
        ("4", "750", "Hold invoice for review"),
        ("5", "760", "Hold invoice for review"),
    ] {
        exercise(PURCHASE, |case| {
            approve(case);
            let accepted = case.expect(
                &[
                    ("Supplier", "confirmed"),
                    ("Cost", "750"),
                    ("PromisedDate", "2027-01-09"),
                ],
                "Confirm purchase",
            );
            assert_eq!(
                accepted.get("Delivery"),
                Some(&ScalarValue::Text("2027-01-09".into()))
            );
            case.expect(&[("Received", received), ("Invoiced", invoice)], decision);
        });
    }
}

#[test]
fn a_supplier_reply_for_another_order_cannot_authorise_payment() {
    exercise(PURCHASE, |case| {
        approve(case);
        let terms = [
            ("Supplier", "confirmed"),
            ("Cost", "750"),
            ("PromisedDate", "2027-01-09"),
        ];
        case.refuse("other-order", &terms, process::Refused::NotWaiting);
        case.expect(&terms, "Confirm purchase");
        let invoice = [("Received", "5"), ("Invoiced", "750")];
        case.refuse("other-order", &invoice, process::Refused::NotWaiting);
        case.expect(&invoice, "Release payment");
        case.refuse("case-42", &invoice, process::Refused::Ended);
    });
}
