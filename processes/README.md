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
account, payment or machine is changed.

The second command kills a real sender after SQLite accepts the Stream. In one
case a simulated supplier has already processed the row. Another sender must
complete the Journey and leave exactly one order in that destination database.

## Live business traffic

ConfiguredFlows includes the nine designs on the shipped SRE, Common Recommended
Environment and MRE clusters.
The test build compiles each BPMN file into a loadable unit. Each node receives
only its placed units. The test sender uses [inputs.toml](inputs.toml) to select
Receive Locations in the selected application. Bindings, Subscriptions, Send Ports
and network permissions come from the selected environment.

Each pass offers 21 business Streams alongside the usual documents. The test
interchange carries the scenario in UNB/3, a case reference in BGM/2, an event
number in BGM/3 and positional inputs in FTX. The module maps those inputs to
the business names. Its BPMN decisions select the outgoing Subscription.
The test receiver checks the control reference, destination and unchanged bytes.
Only a complete receipt releases the next event of that case. The sender starts
a fresh reference for the next case. The expected decision stays in the test
harness. A missing receipt fails delivery verification.

The live paths cover making an order to meet a shortage, a matched invoice,
production completion, quarantine release, a partial recall followed by full
recovery, a high temperature reading, a successful inspection and complete
staff onboarding and offboarding. The in-process tests above cover additional
rejection, replay and exception branches.

### Repeatable process test

From the workspace root, build the test binaries and examples with Cargo and
use a current Xmip service built for the personal-computer site. Set
`XMIP_SYSTEM_TEST_SERVICE` to its absolute executable path. In a fresh shell
run the following PowerShell commands. The test creates a private test authority
in each fresh area. Keep those directories private and dispose of them after
reviewing the service logs.

```powershell
cargo build --locked --offline -p xmip-core-test-system-test --bins --examples
if ($LASTEXITCODE) { throw 'Test build failed' }
Get-ChildItem test/core/system-test/configuration -Filter *.xmip | ForEach-Object {
    $env:XMIP_SYSTEM_TEST_CLUSTER_FILE = $_.FullName
    $env:XMIP_SYSTEM_TEST_AREA = [System.IO.Directory]::CreateTempSubdirectory().FullName
    $env:XMIP_RUNTIME_DIRECTORY = $env:XMIP_SYSTEM_TEST_AREA
    cargo test --locked --offline -p xmip-core-test-system-test --test business_live -- --nocapture
    if ($LASTEXITCODE) { throw "Delivery failed for $($_.Name)" }
}
```

The test starts real node and external processes, runs each case twice,
prints receipt counts and stops the processes. A test run on one host
checks the configured paths and the Ledger within that host. It cannot
establish resilience to losing the host or an external network.

### Recovery under load

Set `$env:XMIP_SYSTEM_TEST_RECOVERY_SECONDS = '95'` before the loop above
to run recovery instead of the two rounds. Use a fresh area for every run.
Remove the variable with `Remove-Item Env:XMIP_SYSTEM_TEST_RECOVERY_SECONDS`
to restore the two rounds. The loop stops on failure. Select a single
configuration to investigate another environment independently.

The test interrupts a worker, interrupts the primary where a standby is
available, then stops all test cluster processes together. External senders
and receivers stay up. Each restart uses the original data. The test
checks the same nine Instance IDs before and after each disruption. Machine
Reading can already be complete while the other processes await input.

The configured seconds cover only the following sustained phase. Normal
traffic runs with Chaos node disruptions, including scheduled Storage
handover where eligible. This isolates recovery from malformed input and
deliberate Send rejection. After draining, the test compares receipts with
expected deliveries, checks completed Send Journey counts per port, looks
for unfinished Journeys and reads business Instance states from the Ledger.
The final check counts raw external receipts after the senders stop, so
repeated deliveries under the same filename cannot share a single result.
A repeat fails the run even when every expected Stream arrived. Surplus
Send Journeys trigger a diagnostic comparison of Message and Journey IDs
for each repeated filename at the affected port.

The generated File Send bindings use `receipts = "journey"` in each
run's destination directories. The receiver still moves every delivered
file immediately and counts each arrival. It does not filter retries.
Use a fresh area for a new run and keep the original area for restarts
within that run, including `.xmip-receipts` under each output directory.
