# Business scenarios

Run the following from the workspace with the system test prerequisites installed.

```powershell
cargo test --locked --offline -p xmip-core-test-system-test --lib business::
cargo test --locked --offline -p xmip-core-runtime --features node --test ledger send_committed::
```

The first command discovers the cluster files in the configuration folder. Every
scenario starts once per configured Work Process node. The harness compiles the BPMN,
restores the binary checkpoint at each new Message and rotates through in-process
executors. It checks allowed and unknown Party identities and firewall peers in each
environment. Those checks do not establish live network access or authenticate a user.

| Work Process | Required result |
| --- | --- |
| Customer Order | Quote stock or production, with price and dates, or explain refusal. |
| Procurement | Match approval, supplier terms, receipt and invoice to the same order. |
| Production Order | Ignore duplicate starts and reject replay on the completed instance. |
| Lot Release | Hold quarantined stock until a quality decision. |
| Product Recall | Keep tracing until the original dispatched quantity is accounted for. |
| Machine Reading | Check sequence and age before requesting maintenance. |
| Customer Return | Check the refund against payment and require a matching inspection. |
| Staff Onboarding | Check card, credentials, workwear and equipment before declaring readiness. |
| Staff Offboarding | Verify access revocation before following up missing equipment. |

Prices, dates, readings and identity statuses are example inputs. No external
account, payment or machine is changed. The live stress roll has its own traffic.
These tests do not install the process files into a running cluster.

The second command kills a real sender after SQLite accepts the Stream. In one
case a simulated supplier has already processed the row. Another sender must
complete the Journey and leave exactly one order in that destination database.
