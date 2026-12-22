//! One interchange per event. The expected decision stays at the test end.

pub(crate) struct Scenario {
    pub name: &'static str,
    pub module: &'static str,
    pub events: &'static [(&'static str, &'static str)],
}

pub(crate) const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "Customer Order",
        module: "customer-order",
        events: &[
            ("Safety boot+4+1", "Request production plan"),
            (
                "Safety boot+++confirmed+510 EUR+20270110+20270112",
                "Make to order",
            ),
        ],
    },
    Scenario {
        name: "Procurement",
        module: "procurement",
        events: &[
            (
                "Steel plate+5+800+approved",
                "Request supplier confirmation",
            ),
            ("++++confirmed+750+20270109", "Confirm purchase"),
            ("+++++++5+750", "Release payment"),
        ],
    },
    Scenario {
        name: "Production Order",
        module: "production-order",
        events: &[
            ("order+Steel plate+5", "Start production once"),
            ("completed+++5", "Report finished quantity"),
        ],
    },
    Scenario {
        name: "Lot Release",
        module: "lot-release",
        events: &[
            ("quarantine", "Quarantine lot"),
            ("+release", "Release lot for shipment"),
        ],
    },
    Scenario {
        name: "Product Recall",
        module: "product-recall",
        events: &[
            ("11", "Block stock and notify affected customers"),
            ("+9", "Trace missing units"),
            ("+11", "Complete recall"),
        ],
    },
    Scenario {
        name: "Machine Reading",
        module: "machine-reading",
        events: &[("42+41+15+15+81+80", "Request maintenance review")],
    },
    Scenario {
        name: "Customer Return",
        module: "customer-return",
        events: &[
            ("100+100+0", "Request inspection"),
            ("+++passed", "Issue refund"),
        ],
    },
    Scenario {
        name: "Staff Onboarding",
        module: "staff-onboarding",
        events: &[
            ("E42", "Issue access card and enroll credentials"),
            ("+issued+enrolled", "Issue clothing and equipment"),
            ("+++issued+issued", "Ready to start"),
        ],
    },
    Scenario {
        name: "Staff Offboarding",
        module: "staff-offboarding",
        events: &[
            ("E42", "Revoke access card and credentials"),
            (
                "+revoked+revoked+disabled",
                "Recover clothing and equipment",
            ),
            ("++++returned+returned", "Offboarding complete"),
        ],
    },
];
