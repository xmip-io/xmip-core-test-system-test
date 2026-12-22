use super::exercise;

const JOIN: &str = include_str!("../../processes/Staff Onboarding.bpmn");
const LEAVE: &str = include_str!("../../processes/Staff Offboarding.bpmn");

#[test]
fn onboarding_requires_access_and_equipment() {
    for (card, clothing) in [
        ("missing", "pending"),
        ("issued", "pending"),
        ("issued", "issued"),
    ] {
        exercise(JOIN, |case| {
            case.expect(
                &[("Employee", "E42")],
                "Issue access card and enroll credentials",
            );
            let access = [("Card", card), ("Password", "enrolled")];
            if card != "issued" {
                case.expect(&access, "Escalate incomplete access");
                return;
            }
            case.expect(&access, "Issue clothing and equipment");
            let expected = if clothing == "issued" {
                "Ready to start"
            } else {
                "Follow up missing kit"
            };
            case.expect(&[("Equipment", "issued"), ("Clothing", clothing)], expected);
        });
    }
}

#[test]
fn offboarding_revokes_access_before_awaiting_returns() {
    for (account, laptop) in [
        ("active", "pending"),
        ("disabled", "missing"),
        ("disabled", "returned"),
    ] {
        exercise(LEAVE, |case| {
            case.expect(&[("Employee", "E42")], "Revoke access card and credentials");
            let access = [
                ("Card", "revoked"),
                ("Password", "revoked"),
                ("Account", account),
            ];
            if account == "active" {
                case.expect(&access, "Escalate active access");
                return;
            }
            case.expect(&access, "Recover clothing and equipment");
            let expected = if laptop == "returned" {
                "Offboarding complete"
            } else {
                "Open property recovery"
            };
            case.expect(&[("Clothing", "returned"), ("Equipment", laptop)], expected);
        });
    }
}

#[test]
fn disabled_account_alone_does_not_confirm_revocation() {
    for (card, password) in [("active", "revoked"), ("revoked", "active")] {
        exercise(LEAVE, |case| {
            case.expect(&[("Employee", "E42")], "Revoke access card and credentials");
            case.expect(
                &[
                    ("Card", card),
                    ("Password", password),
                    ("Account", "disabled"),
                ],
                "Escalate active access",
            );
        });
    }
}
