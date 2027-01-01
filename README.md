# xmip-core-test-system-test

A node that keeps beating but stops completing rounds reports **Stressed**.
The first round has no progress deadline. After that the warning uses the
longer of the heartbeat silence allowance and twice the previous observed
round interval. Set `XMIP_SYSTEM_TEST_PROGRESS_MS` to a positive number of
milliseconds to override it. The next completed round clears the warning.
Only heartbeat loss triggers a restart.

**The Xmip System Tests.** One integration test — the **RoundTrip test** — over
the whole estate, over time. **Common Recommended Environment** is the primary test fixture.

The [business scenarios](processes/README.md) exercise Work Process decisions
and checkpoint recovery across the shipped environment configurations.
ConfiguredFlows carries all nine designs through the running nodes and checks
each delivery before the next event in that case. The separate `business_live`
test runs two passes through each selected cluster and reports receipts.
It also compares per-publisher Journey and byte counters from the real
consumers with the configured hand-overs in the live Operations drawing.
Before accepting a reading it reconciles remote Journey totals with
Subscription pickups at each publisher. Where the publisher can also
consume the work, only the remote share belongs on the map. Local work
creates no inter-node traffic.

Its scenario is a round trip: send a payload, catch it, check it came back
whole. It runs that over every transport by every content contract, on a
Schedule, and never stops. Each round folds into a running tally per pair, so a
pair is judged by its record over time — one failure among thousands stays
visible until a round passes again. Every pair rolls up to one state at
`xmip:///<node>/exercise`, so an operator sees one green or the one pair that
broke (architecture decision record ADR-0028).

RoundTrip is the scenario, not a protocol; the transport is what varies under
it. Xmip's own transports are both ends, so nothing external is stood up.

## The scenarios

The same suite accepts other cluster files in the configuration directory.
`Maximum Recommended Environment.xmip` (MRE): 5 RX, 5 WP, 5 TX, 15 external
senders and 20 external receivers, with WP2/WP5 serving the low-latency
paths, DS1/DS2 storage and a separate gatherer. Flows 3, 6 and 9 route
directly from RX to TX without a Work Process. This is the owner's layout
test case, not a measured capacity recommendation.

`Single computer Recommendation Environment.xmip` (SRE) places receiving, routing,
optional work processing, sending and monitoring on one server, XM1,
with storage on a separate DS1 server. A direct application and a processed
application share that message server and its external machines.

The `configuration_topology` example validates each node's slice and the
firewall crossings, then writes a configuration-only publication for a
snapshot surface: `cargo run -p xmip-core-test-system-test --example
configuration_topology -- <configuration.xmip> <preview.xmip>`. It starts
no nodes and invents no traffic.

### Running an environment

Omit `-ClusterFile` to search the current folder or supply a folder or file.
One environment loads automatically. With several, select by number or enter
a path. With none, enter a path. Enter alone cancels. Unattended runs require
an explicit file if the folder contains zero or multiple environments.
The file supplies the short name, nodes, Parties, subscriptions,
firewall and optional proxy settings. `-Path` sets the output directory.

```powershell
$file = './test/core/system-test/configuration/Single computer Recommendation Environment.xmip'
$run = @{
    Suite = 'Xmip.Test.System'
    ClusterFile = $file
    Test = 'ConfiguredFlows'
    Stress = 'Normal'
    Rounds = 3
    PassThru = $true
}
Start-XmipTest -Process @run
```

For containers use `Start-XmipTest -Container @run` on a prepared container host.
For VMs deploy the selected file with `Deploy-XmipEnvironment -Path $file`
before `Start-XmipTest -VirtualMachine @run`. The launcher verifies the deployed
file hash. Use Normal for a common baseline across all three placements.
Chaos and Panic require direct control over local child processes.

The sender reads EDI samples from the folder named for each Receive Location
under `stream`. Recipient filters ensure each order exercises a single
configured destination. The route test checks that every Send Port has input.

ADR-0028 keeps the decisions; this section is where the scenarios are
described.

RoundTrip is the first test, not the only one. Each scenario asks a different
question of the same estate over the same [`RoundTrip`] adapters, and publishes
under its own subtree of `xmip:///<cluster>`, merged into one snapshot so the
rollup covers them all and an operator drills scenario → detail → the failing
leaf. A test is called by its name everywhere (the owner, 2026-09-19), and its
scope segment is that name in kebab case (`round-trip`, `low-latency`,
`heavy-payload`, `retention`, `filing`, `exclusive-claim`, `daily-backlog`):

- **RoundTrip** — did it arrive whole and hold its contract, across the stages.
- **LowLatency** — did it arrive in time: round-trip latency against a per-transport
  budget, judged on the median and the 99th percentile (p50, p99) of recent
  rounds (cold-start rounds skipped).
- **HeavyPayload** — a large payload per pair (a megabyte by default, **gigabytes** on
  demand): did it arrive byte-for-byte and, below a parse ceiling, still validate
  at size; and at what throughput. Above the ceiling the structural contract is
  not parsed — a gigabyte parse allocates a second copy and proves nothing the
  byte check does not — so the claim is byte integrity at scale. A User
  Datagram Protocol (UDP) datagram
  cannot hold a megabyte, and that real ceiling shows as red with no injection.
  Peak memory is roughly twice the size per pair, pairs run one at a time; true
  multi-gigabyte without that doubling wants a streaming round trip, queued.
  All four stress levels use 1,048,576 bytes by default. Use
  `-Test HeavyPayload -LoadBytes 1000000000` for exactly 1 GB in a run
  with simulated nodes. This checks the transport round trip only.
- **Retention** — retention and archiving: retain, then archive by age, driving
  the estate's real `RetentionPolicy` and `ArchiveStore` over a logical clock; a
  missed sweep under pressure surfaces as a retention leak. There is no third
  act — Xmip retains and archives, it does not delete (ADR-0040).
- **Filing** — *added 2026-09-09.* Does the archive hold what it was handed:
  one probe item per contract filed through every archive technology on main
  — parquet, sqlite, file, sql, postgresql, mssql, mariadb, aws-s3, azure-blob,
  google-cloud-storage — archived and restored, judged equal or not, under
  `xmip:///system-test/filing/<technology>/<contract>`. Retention proves the
  lifecycle over one store; Filing proves every store. Each technology gets a
  `Cabinet` adapter the way each transport gets a `RoundTrip`, so a new archive
  technology is a new adapter, not a new scenario. Under pressure a filing is
  skipped now and then and reported as a fault.
- **storm** — *added 2026-09-09.* Every transport by every contract at a stress
  level, many pairs at once, harsh faults, the level's payloads cycling by
  round — and its subject is the invariants that must survive that: a tick
  finishes within its bound, every failure carries a reason, a red leaf
  reaches the root, nothing panics. RoundTrip proves the pair; storm proves the
  System Tests and the estate under them do not lie when leaned on.
- **ExclusiveClaim** — exclusive pickup: a dropped item is read by exactly one holder,
  under real thread contention, across the **execution style** it declares —
  Sequential, Parallel, Concurrent (runtime-model.md). Sequential additionally
  keeps order per key. The claim is the estate's (ADR-0024), taken by atomically
  creating a lock (`create_new`/`O_EXCL`, which is exclusive under concurrency
  where a rename to a per-reader name is not). Under pressure the atomic claim is
  dropped and a second reader takes the same item — a `Contended` red, the
  duplicate-pickup bug. It runs over the file substrate; **no protocol is named
  in the code** (the owner's rule) — any other pollable transport joins by adding
  a `RoundTrip` adapter. The File Transfer Protocol (FTP), FTP Secure (FTPS)
  and the Secure Shell File Transfer Protocol (SFTP) race for one server's
  files in the drop box instead (below).
- **DailyBacklog** — a day's backlog drained as fast as possible: many files arrive at
  once and a node clears what its capacity allows. When arrivals outpace it the
  backlog climbs and the scenario escalates as an operator would — first a
  **tweak** (raise the node's concurrency), then, if that only slows the rise,
  **add a node** to share the backlog through the claim. The board shows the
  backlog climb, names the action taken, and shows it fall. The backlog is real
  files in a folder, so the queue depth is a real count.

Each injects its own pressure (faults, latency spikes, dropped transfers, missed
sweeps, dropped claims) so the board is realistic rather than uniformly green;
`file` is left clean in every one.

## Two time limits bound any roll

Every roll honors two limits, one `Budget` shared by all scenarios rather than
per-scenario knobs. A **maximum time** is a wall-clock ceiling: when it is
reached the roll stops, whatever the round count — `XMIP_SYSTEM_TEST_MAX_SECONDS`.
The ceiling is checked between rounds, so a long tick runs to completion rather
than being cut mid-round; the maximum bounds how long a run lasts, not how long
a single round takes.

A **factor on time** stretches a **simulated clock** against real time:
`1.0` mimics real time — one simulated second per real second — and *retracting*
it below one runs simulated time faster than real, so a long horizon plays out in
a short run. Fifteen real minutes over three simulated years is `MAX_SECONDS=900`
with `TIME_FACTOR ≈ 9.5e-6` (900 real seconds ÷ three years) —
`XMIP_SYSTEM_TEST_TIME_FACTOR`. The round cadence stays real; the factor stretches
*simulated* time, not the wait between rounds. Scenarios that age on a clock —
the Retention test's lifecycle, retained 90 days then archived — read
simulated elapsed from the `Budget`, so an operator watches records born, live
out their retention, and cross into the archive over a horizon far longer than
the run. Rate- and latency-based scenarios ignore it; they answer in real time.

## Difficulty

### Storage ownership

SRE uses one local owner. The Common Recommended Environment and MRE each
configure a witness independent of both embedded Storage peers. Only the two
Storage peers count as data copies. A W ribbon identifies the witness in
Operations. Both call it WT1. Each listed Storage node has a link to the
configured witness.
The witness counts answered ownership claims and renewals by authenticated
caller. These control exchanges carry no application payload. Only a
measured rate moves the dots. A denied claim is still an exchange.
The Resilience
report names the endpoint and set. An election alone cannot restore writes
until both data copies can persist them. Database-managed clustering has
its own ownership rules. See ADR-0056.

### The stress level

Loopback never fails, one payload never surprises, one round at a time never
contends. **Normal** varies clean traffic across quiet and busy periods.
**Brutal**, **Chaos** and **Panic** raise the load within the available
capacity. All three exercise malformed XML or JSON and destination rejection
in scenario tests. They also exercise unroutable streams and temporary
Send Location write refusal on local configured file routes. The two
failure paths have separate evidence. Node counts always come from the cluster's
configuration. Chaos adds occasional isolated five-second node outages to
Brutal's workload. It waits for readiness after recovery, then leaves 20–40 healthy
seconds before the next random failure. Receiving and sending roles are selected
more often than work-processing roles. Configured operational and monitoring
roles are protected so Operations views remain accessible. Names never determine
eligibility. Only one node may be unavailable or recovering at a time. Storage
outages alternate through the configured Storage nodes; a sole Storage node is
protected, and the previous node must be ready before another is interrupted.
Interrupted nodes return with their original
configuration and persistent data. Recovery requires the node to accept work and
the runtime's readiness check to pass. Startup exits while dependencies recover
are retried within the original one-minute start bound, with each retry audited;
a refused restart or missed readiness bound fails the run.
Every disruption and recovery is audited. The logged random seed makes the disruption
sequence repeatable, and normal traffic continues between lifecycle actions.
Configured traffic runs continuously on its own producer, independently of monitor
sampling, gathering and drawing. Brutal, Chaos and Panic use bursts of 16 real
streams per configured Receive Location, cycling that Location's own stream
set; other levels use one. The outstanding window grows gradually within half the
CPU capacity left by other work, backs off when measured test CPU use exceeds that
budget, and bounds each Location separately. A stopped receiver therefore builds
a bounded real backlog while other flows continue. Health and activity snapshots
never wait for the producer's network I/O. The producer stops before recovery and
queue settlement at shutdown. Displayed counts and rates remain node measurements.

After the producer stops, only existing business cases can finish. Each intact
delivery to its expected Send Port or distinct expected DMQ confirmation renews
the wait. Receiver notifications wake the verifier. For DMQ it also samples
the cluster snapshot. The idle budget is twice the slowest recently verified
delivery across Locations, with a floor of 60 seconds. Set
`XMIP_SYSTEM_TEST_DRAIN_IDLE_MS` to a positive millisecond count to override
that budget. The drain also has a total limit: the idle budget and four times what
is left at the pace of the run before it. A run that passes either limit fails
with its remaining destinations.

On final verification, recovery or shutdown failure, read the roll error log
for the private evidence directory. It contains `run/` with the stopped local
stores and, for delivery runs, `pending.toml` with one row per outstanding
destination. Protect it like the original cluster data. It can contain test
credentials, Ledger keys and payloads. Remove it manually after review.
If the move fails, the runner marks the original directory and refuses to
reuse it until the failed run has been moved aside.

### Watch storage failover in Operations

The drill logs when Topology first reports the successor as primary.
This includes publication delay. The separate timing line splits the
stop and planned pause, restart until the old primary accepts work, and
the wait for both healthy roles to appear. Only the complete pair verifies
recovery. A missing report cannot confirm a switch.

Chaos and Panic schedule a handover every minute for a healthy pair of
dedicated Storage processes. The previous primary restarts after three
seconds and must return as standby before the next switch. An operator can
still request the separate storage drill on Normal by explicitly setting
`XMIP_SYSTEM_TEST_STORAGE_FAILOVER` to the exact cluster name.

Panic interrupts all owned node processes at 150 seconds and every 120
seconds thereafter. The controller stays up and starts recovery after five
seconds. It skips a blackout during an unconfirmed handover and waits for
readiness before resuming disruption. A successful restart alone does not
prove that every acknowledged Journey survived.

### Stress levels

New rolls default to Chaos, whether started through `Start-XmipTest` or directly
with `XMIP_SYSTEM_TEST_STRESS` unset (the owner, 2026-12-16; ADR-0059).
An unrecognized level is refused before startup. For old scripts, choose
Normal for clean traffic, Brutal for rejection tests under load, Chaos for
isolated outages or Panic for blackouts. Use `-Stress Normal` or
`-Stress Brutal` for virtual machines and containers.
Panic requires explicit selection and allows larger simultaneous outage bursts;
Chaos remains the default by the owner's explicit exception in ADR-0059.
Chaos controls only child processes owned by the run, including simulated nodes.
Service and simulated nodes both exercise abrupt process crashes and recovery. No
random crash uses an orderly shutdown. The scheduled Storage handover is a separate drill.
Chaos chooses its next target and healthy interval
randomly, and restores the interrupted node after five seconds.
Panic varies burst timing and outage lengths, allows overlapping widespread
failures, and can interrupt monitoring access. Replaying a logged seed reproduces
the choices. A delayed Chaos round never catches up with a burst of missed actions.
The Reference Environment scenario places ERP invoices and order responses on RX1 and Party-B
purchase responses on RX3, exercising direct RX1-to-TX1 and RX3-to-TX3 routing.
Approved orders go through WP1 to the ERP Send Port on TX1; WP2 keeps its other
flows. These placements and their firewall openings are configuration data.
Chaos and Panic on virtual-machine, container and externally managed nodes are
refused until their explicit lifecycle-control mechanism is implemented. Before
delivery is settled at shutdown, interrupted nodes are restored.

Every run that starts its own nodes holds the audit to what happened once they
have stopped, and says `Audit complete` or what is missing. At Panic that alone
decides whether the run passed; a Message or a node left for a person to act on
is said and does not fail it (ADR-0028, amendment 2026-12-27).

### The nodes are cluster.xmip

A roll spawns the nodes of the cluster file `XMIP_SYSTEM_TEST_CLUSTER_FILE`
names: every node under its `[nodes]` is one process, declaring the roles
its `roles` key says (`Roster::of_cluster`, over `configure::cluster::roles`),
and a roll told no file is REFUSED. `Start-XmipTest` writes the run's own
file, `<Path>/<cluster>.xmip`, from the Reference Environment,
[`configuration/Common Recommended Environment.xmip`](<configuration/Common Recommended Environment.xmip>):
the nodes `-Nodes` names, or, where it names none, every node of it, each
with the roles `-NodeRole` states or that file declares, and with the short
name that file declares, which names the cluster. Nothing is
counted or numbered (ADR-0056, amendment 2026-10-03). Where no node declares
a stage, each runs whole tests itself, and both the roll's first line and
`Start-XmipTest` say so.

### One file, simulated nodes and real ones, 2026-10-21

The owner: *one TOML file that can be run for tests regardless of node
faking or actual nodes.* `configuration/Common Recommended Environment.xmip` is
that file, the Reference Environment, Xmip's one definition of an environment (ADR-0028,
amendments 2026-10-21 and 2026-11-26). It declares the cluster's eleven
nodes and their roles, as the owner's node plan of 2026-11-22 lays them out
— RX1 to RX3 receiving,
WP1 work-processing, WP2 receiving, work-processing and sending, TX1 to TX3
sending, OP1 operational and monitoring, DS1 and DS2 storage (ADR-0028 and
ADR-0056, amendments 2026-11-22 and 2026-12-08) — the Node capabilities two
of them declare, WP1 Order
approval's module installed, `order-approval-module`, and WP2 Party-D's and
Party-E's firewall openings and a direct link to the enterprise resource
planning (ERP) system, which the work
placed on them requires (amendments 2026-11-24) —
where each that stores nothing reaches the Storage nodes, by name, where
every node is operated from, with its certificate's paths relative to its
configuration, the Parties and the Xmip Applications — and, in
`[environment]` at its end, the far ends it trades with and the virtual
machines it runs on, which slicing gives no node. It declares its short name
and no `cluster_name`, so its short name is the cluster's name
(`configure::cluster::cluster_name`), and it names no machine's address and
no absolute path. The run's node that declared process writes the bindings,
the run's own directories, slicing through `configure::slice_named` for the
name the file declares, as an environment does; on virtual
machines `Deploy-XmipEnvironment` gives each machine its node's slice of the
same file (`deploy/dsc`).

The Reference Environment runs in full as one suite,
`Xmip.Test.System` (ADR-0028, amendment 2026-12-08): the System
Tests, which test the internals, and the Systems Tests, which test how
nodes interact (the owner, 2026-11-25), are its one roll, through every
node, Receive Location, Send Port and transport the file declares. It runs
as local processes, on virtual machines or in containers, as
`Start-XmipTest -Process` (what runs where no switch is given),
`-VirtualMachine` or `-Container` chooses (ADR-0015 and ADR-0028,
amendments 2026-11-25). As local
processes every node is **simulated** — a process this run spawned — or
started here. On virtual machines every node is **real** (`src/real.rs`;
`XMIP_SYSTEM_TEST_MACHINES`): every node of the file is at the address of
the machine `Deploy-XmipEnvironment` recorded for it on this host, at the
port the file says that node is operated on, and no name is resolved. A node
with no machine is REFUSED, and none is spawned in its place. Each must
answer over its operate listener, its certificate checked for its name,
asked with the operator certificate that deployment made
(`XMIP_SYSTEM_TEST_CERTIFICATE`: `operator.pem`, `operator.key`,
`anchors.pem`), as that node of this cluster saying what it can do; it is
then **real**, runs by the roles it declared, and is never spawned,
configured or stopped. Anything else is REFUSED by name and nothing spawns;
the switch never makes or starts a virtual machine. In containers every
node is real the same way, each in a Linux container `Start-XmipTest
-Container` made for it, at that container's address on the cluster's
network, where the far ends reach it; this computer reaches no container's
own address, so `XMIP_SYSTEM_TEST_PUBLISHED` says where each listener the
roll asks is published here, `name:port=address:port`, and the roll asks
each node's operate listener and each far end's control port there
(`environment::Machines::reached`). The roll follows each real node's publication
through the runtime's one gatherer (`runtime::plane::gather`, over the
roll's roster as the cluster's membership, `xcluster::Membership`), told as it advances and never asking
again, and merges what was heard into the run's snapshot every round;
`<node>/reached`, the gatherer's rule, says it answered or why not; `[run]
real` names them, and the first lines and the board say where each
answered. The rollup at `<cluster>/node` the cluster process adds over its
simulated nodes is observe's one rule (`observe::rollup::nodes`), which the
gatherer calls too.

Every other node is **started**, a process of the assembled `xmip-service`,
where the run was given one — `Start-XmipTest` builds it as the
`personal-computer` site builds it, `XMIP_SYSTEM_TEST_SERVICE` — and one of
those nodes declares the Storage role, which the rest reach; else it is
simulated (`src/served.rs`; ADR-0028, amendment 2026-10-22). The run is
their environment: each its slice of the file, its certificate from the
System Tests' own authority, the one the web host is served under, kept
across runs in .local-work/system-test/authority (ADR-0028, amendment
2026-10-27), each plane on loopback — the Storage nodes' names in
`[storage] nodes` resolved to the addresses they serve at — and the
bindings that place the Applications on them, file Locations over the
run's folders, placed by configure's one placement (`configure::placed`)
by the stage each serves — a Work Process on every node serving its
stage — work no node of the run satisfies refused in words, as
`xmip-service --slice --bind` refuses it (ADR-0056, amendment
2026-11-13). DS1 and DS2 keep Xmip Storage, the primary
and its standby; every other node reaches them over Xmip's mutual Transport
Layer Security (TLS). The
roll reads each at its local endpoint, `xmip-<cluster>-<node>`, as a real
node, and **drives them** (`src/carried.rs`): the rig is the Parties and
the company's ERP, and each round drops into each bound Receive Location
the next of that Location's own streams — real United Nations Electronic
Data Interchange for Administration, Commerce and Transport (UN/EDIFACT) D.24A
interchanges in `stream/<Location>/` (`src/incoming.rs`), named
`<stream>-<number>.edi`, each stamped as it is dropped: its interchange
control reference, `UNB`'s fifth element and `UNZ`'s second, set to the
run's tag and the drop's number by Xmip's own `edi` path language
(`src/carried/stamp.rs`), so an arrival is paired with its drop by what the
stream says, whatever its file is called where it arrives — which the
cluster's Subscriptions route by their
message type and recipient, promoted from the stream (`message.edi("UNH/2/1")`,
`message.edi("UNB/3/1")`), to a Send Port another node sends. Beneath each
Receive Location on its node, by kind and name as its node publishes it,
`…/ReceivePort/<Port>/ReceiveLocation/<Location>/delivery` says how many
arrived whole where their route sends them, how long each took, and Done
for one lost, at another Send Port or with other bytes. One is lost a minute
after its turn came, not its drop: a Receive Location lets one stream through
at a time, and those before it are the run's own queue
(`src/carried/turn.rs`). Above Normal
every fifty seconds one Receive Location's Party also sends a stream no
Subscription takes (`stream/unrouted/`); the node keeps it in its Dead
Message Queue, and that Location's verdict is Stressed for the strike. As
local processes the same turn makes one placed Send Port's folder, chosen by
the turn alone, unwritable to the run's account for the same ten seconds
(`src/unwritable.rs`, `src/carried/struck.rs`; ADR-0028, amendment
2026-12-08): on Windows an entry denying everyone the folder's writes, on
Linux and macOS mode 0555, then the mode it had. The node's writes into it
are refused by the operating system, which the file transport counts
retryable, and the Send Port tries each again after its backoff, the
Reference Environment's `retry = { attempts = 8, backoff = "2s" }`, longer
than the strike; a file sent to it in the strike is held, said so, never
Stressed, and judged Delivered once it arrives. The folder is made writable
again as the ten seconds end and as the roll ends; while it holds, the strike
is recorded beneath the run's directory, `unwritable.toml`, so a roll stopped
in a strike is given back by `xmip-system-test-roll --writable <cluster>`,
which `Stop-XmipTest` asks, and by the cluster's next roll as it starts. A
run of such nodes runs nothing else: no scenario in the roll's own process,
`[run] tests` says only Carried, a test named for it is REFUSED, and so is
such a run with no Receive Location placed on its nodes; the 86-transport
matrix runs where nodes are simulated, and in the cargo tests (ADR-0028,
amendment 2026-11-11). Each round is assembled in one place,
`roll::round::assembled`: Carried's verdicts are recorded before the
drawing, so a struck Location is drawn as the Monitor shows it. A file
judged is taken off its Send Port's folder, and an arrival let go of, so
nothing the rig keeps grows with the run's age. The run ends their input to stop them,
once every file had its time to arrive. The cluster process is given the
simulated nodes alone, and only they carry the relayed scenarios.

**The far ends outside the cluster** carry the files, as local processes each
a process of its own here (src/external.rs, its program src/bin/external.rs;
ADR-0028, amendment 2026-11-22): three senders and three receivers, named in
the cluster's file, `[environment.far_ends]`, each run from an image of its
own, `xmip-system-test-<cluster>-external-<name>`. They stand behind the
Reference Environment's firewall,
`configuration/Common Recommended Environment.firewall` beside its file
(ADR-0028, amendment 2026-12-08; the owner, 2026-12-08: *The
External TXn's should send in to the Internal RXn's. Should be the same on
the TX side of Xmip. Just keep 1-2 so you can see that not every RX is
accepted on any node*): each Receive Location's stream goes through the
sender its opening names, which drops it as the rig did, and each Send Port
delivers to the receiver its opening names, which moves each file into a
folder of its own and tells the roll the Send Port, the file and when, and
Carried judges it there. Each far end is started with `--firewall` and asks
the firewall first, refusing and auditing as `firewall.refused` what no
opening lets through (src/external/firewall.rs, the one check
`xmip-core-firewall` makes); in a run's first round the roll tries every
pair it refuses once, and records each under `<cluster>/firewall/<from>/<to>`,
Fine where it was refused (src/external/crossing.rs). A run whose nodes the
firewall does not open for, `-Nodes` naming its own, has none between: the
next sender in turn, and the receiver of each Send Port's turn. Each ends
with its input and audits how many files it sent or received; the roll's
stop says each count after *carried*.

**The proxies** the Reference Environment's proxy settings name stand
beside the far ends, `configuration/Common Recommended Environment.proxy`
beside its file in `[environment] proxy` (ADR-0079; the owner, 2026-12-09:
*Xmip may reach, but firewall and proxy settings make the rules for reach
of Xmip*; *Reach or accept*): PRX1, an HTTP CONNECT proxy TX3 reaches its
far ends through, and WP2 too but for the one its `no_proxy` lets past;
PRX2, a SOCKS5 proxy TX2 reaches its far ends through; and RPX1, the
reverse proxy in front of RX1, which RX1's `[[proxy.trusted]]` names. As local processes PRX1 and PRX2 each run as a
far end of its own, the proxy library's stand-ins
(`src/external/proxying.rs`), and every far end they tunnel to is reached
at a door the roll holds open on loopback, since the far ends listen on no
network address of their own; in a run's first round the roll probes every
crossing the settings put through a proxy, through it, and records each
under `<cluster>/proxy/<node>/<far end>`, Fine where the probe met what
the settings say — a tunnel opened where the crossing is *reached
through*, refused where it is *blocked* (`src/external/proxied.rs`).
RPX1, writing the PROXY protocol v2, runs where the Xmip environment's
machines do; where its name does not resolve, RX1 trusts no address in
its stead and accepts its senders directly.

**The far ends on virtual machines of their own** (`src/external/serving.rs`
and `remote.rs`; ADR-0028, amendments 2026-11-22 and 2026-11-25) drive the
nodes on virtual machines: EXTTX1 to EXTTX3 and EXTRX1 to EXTRX3, named
apart from every node, each at the address `XMIP_SYSTEM_TEST_MACHINES` gives
it, a far end with none REFUSED by name; no node or far end is started
here beside them. Each runs as the
service `xmip-<name>` on its machine, `xmip-system-test-external --serve`,
which the environment registers through the far end's own `--install` and
the runtime's one registration of a service; the roll reaches it over Xmip's
mutual TLS on port 7423 with the tester's operator certificate, its
certificate checked for its name, and tells it the same lines as a local
process is told. In containers each far end is its container's own
process, `xmip-system-test-external --serve`, its port 7423 reached where
it is published on this computer, and each Receive Location is pushed to at
its node's container address. The nodes' Receive Locations listen over the
Hypertext Transfer Protocol (HTTP) on their nodes, as `xmip-service --slice --bind --listen` binds them,
and the sender its opening names pushes to each; each Send Port puts over
SFTP on the receiver its opening names, `configure::placed::far_ends::bound`,
and the machines' own firewall rules, written from the same file, refuse the
rest (`xmip-service --openings`), a user of
its own, served by Xmip's own SFTP server (`src/far_end.rs`). Each user logs
in by the password its Location's secret holds, `far-end.<user>`: the roll
mints it, sets it on the node that takes the Location through its operate
listener, and the far end keeps only its verifier, checked by the password
gate (`src/login.rs`; ADR-0019, amendment 2026-11-01). It enrolls no key:
the check's key half is the ssh-key gate's (`Verifier::admits`), holding a
key to the one user it is enrolled for, so a key is refused whatever user it
signed for. A receiver tells
each file put with its bytes, which the roll keeps where Carried judges it;
a listening Location names no file, so Carried pairs a drop with its
arrival by the stamp it carries.

### Every transport declares its ceiling

A `RoundTrip` adapter answers `ceiling()`: the largest payload its protocol
carries whole in one round, or none. Every adapter is judged on the edge
payloads — empty, one byte, every byte value, a NUL run, high bytes, a CRLF
storm, and the sizes above filled with a pattern a truncation or reorder would
show: under the ceiling they come back whole, above it the adapter refuses with
a reason, and no round exceeds three times the timeout. A ceiling is a fact
about the protocol, written where it comes from; it is never set to make a test
pass.

Parallel Round Trip probes use separate field, serial and DNS connections.
Each probe owns its receive queue so another worker cannot take its reply.
Brutal Round Trip and Low Latency ask each adapter whether it can run on
the host before scheduling work. Use `--nocapture` to see the available
count and each skipped adapter with its reason. A skipped adapter contributes
no measurements. An empty matrix fails. A failed connection during a probe
cannot remove its adapter from the matrix.

Brutal Round Trip rotates the first size by contract and alternates
transports across workers. Each pair sees all ten sizes six times.
Round Trip counts declared size and content refusals separately. Every available transport
must deliver at least one probe. A changed byte, a failed contract or an
unexpected refusal fails the run.

Run Brutal Round Trip twice in succession with the host's normal TCP port range.
The second run exercises the allocator while connections from the first run
can still be in `TIME_WAIT`. Each run must pass with the configured workers,
all edge sizes and no listener bind failures.

```sh
cargo test --locked --offline -p xmip-core-test-system-test --lib \
    round_trip::tests::brutal_sizes_over_every_transport -- --ignored --exact --nocapture
```

See [Transport](../../../module/core/capability/transport/README.md#loopback-listeners)
for how each worker reuses a port without sharing its connections.

### Tests at every level

Scenarios include clean checks and a `chaos` test over three
transports for the level's rounds, asserting the scenario's own invariant under
faults, contention and the edge payloads, and an ignored `brutal` test over the
whole matrix for the runner to fire. The default suite stays a suite — minutes,
not hours; the brutal runs are what a roll is for.

The tests that spawn the crate's binaries — a cluster's nodes, a cluster,
two nodes over one lane — are their own program, `tests/spawned`, so cargo
builds the binaries before it and no test runs cargo; it runs its tests one
at a time, each standing up processes that work every core they find, and
it reads what it needs beyond a roll's surface through `test-support`:

```powershell
cargo test --features test-support --test spawned
```

### The tests use half of what is free when they start, 2026-09-11

The stress level sized its heaviest roll to every core and to forty node
processes, the one below it to ten. The owner ruled on 2026-09-11, watching
one: the tests may use half of the resources left when they start. A machine a quarter
busy has three quarters free; the System Tests take half of that, three eighths
of the machine, and the other half of what was free stays with whatever else
the machine is doing — and that other work moves, so the measure is taken
again before every round. `headroom.rs` reads processor time less what the
roll and its nodes burn themselves — the Windows performance counters,
`/proc/stat` on Linux, free assumed elsewhere — and every count that would
take the whole machine is scaled to that budget, never below one.
Brutal, Chaos and Panic use the budgeted cores. Nodes are counted when
spawned; the pairs follow the budget round by round, and the roll prints the
budget beside each round.

### The far end moved into the transport, 2026-09-11

ADR-0028's decision 5 and *Every transport declares its ceiling* above are read through
ADR-0051 since 2026-09-11: the dance that makes a transport its own far end,
its ceiling and its refusals are written in the technology's crate as the
capability's `Loopback`, and the System Tests drive every transport through
one adapter over it. "A new transport is a new adapter, not a new scenario"
becomes "a new transport is its own loopback, and a line in the list".

### Nodes are processes, now

The library's own tests spawn those binaries too, and build them first:
once for the whole test process, both in one cargo call, made by the first
test that needs them while the others wait (`cluster/binary.rs`, a
once-guard), with `CARGO_BUILD_JOBS` where the run sets it and two jobs
else, so no build runs beside a timing test. What a test holds to a time —
`file` within its budget, a clean run green — is the timing program's
(`tests/measured/low_latency.rs`), run alone after every other test. There
LowLatency also runs with large traffic beside it — a HeavyPayload carrying
16 MiB at a time over file and the Transmission Control Protocol (TCP) on a
thread of its own the whole while —
and holds every budget: there is no latency switch (ADR-0018, amendment
2026-12-03; open problem 256).

ADR-0028's decision 2 has nodes run as System Processes. The **cluster**
spawns them (`cluster.rs`): `node`, a second binary, is
one emulated node that runs its part of the tests over a directory the whole
cluster shares and publishes its own snapshot under
`xmip:///<cluster>/node/<name>`; the cluster spawns one per name, or the level's
count of them, merges their snapshots each round, adds the rollup the surface
owes at `xmip:///<cluster>/node` (ADR-0027 decision 8; observe's one rule,
`observe::rollup::nodes`, since 2026-11-13), and kills and restarts a
node that stops beating — a recorded yellow, never silent. Liveness is beats,
not rounds (the owner, 2026-09-26: *if something takes more than a
millisecond, apart from load, something is wrong*; ADR-0052's amendment of
that day). A node's first beat is the first thing it does, within
milliseconds of its start, and then it beats every tenth of a second from a
thread of its own into `<name>.beat` beside its `<name>.xmip` — when, and how
many rounds it has finished (`heartbeat.rs`). A node that has not beaten is
starting for ten seconds and hung after, and one that has is hung after ten
seconds without a beat (`cluster/liveness.rs`). A brutal first round that
runs for minutes is a node at work: judging by rounds once restarted every
node into the same wait (2026-09-25). Exclusive
pickup and backlog draining are thereby contended by real processes, which is
the property ADR-0024's claim exists to prove and a thread could only imitate.
A cluster file with nodes puts them on the board beside the in-process
scenarios. What the cluster knows of a node's process —
alive, exited, restarted — is at `node/<name>/system-process`.

### Even clusters are spawned as processes, 2026-09-19

The owner: *even clusters have to be spawned as processes during tests.* The
tree is three deep, and each of the three declares its name, location and
purpose Test where it starts (ADR-0053):

```text
xmip-system-test-roll                   the test: chooses scenarios, sets stress, judges, draws
└─ xmip-system-test-cluster <cluster>   the cluster: owns the shared store, spawns and watches
   ├─ xmip-system-test-node RX1         the nodes, one process each
   ├─ xmip-system-test-node WP1
   └─ xmip-system-test-node TX1
```

The **roll** keeps what a test driver owns: the scenarios that stay in its own
process (LowLatency, HeavyPayload, Retention, Filing, and RoundTrip when there
are no nodes declaring a stage), the board, the history, the activity, and
`<cluster>-snapshot.xmip` — the one file the prompt, the command line and
the web operations tool read, at the same path and in the same shape as before. It spawns exactly one
cluster process when nodes are named, merges the file that cluster publishes
into its own each round, and stops it when the rounds run out.

The **cluster** (`src/bin/cluster.rs`) is a [`Cluster`] and nothing else. It
takes `--name --shared --nodes --stress --rounds --snapshot`, with
`--capabilities`, `--scenarios` and `--interval-ms` optional; a value it cannot read
is REFUSED with exit code 2, naming what was wrong and what would be right
(ADR-0055). Its scope root is `XMIP_SYSTEM_TEST_CLUSTER`, which the roll sets
on it and which its own nodes inherit, so all three agree without being told
twice — and `--name` must be that same word. It publishes
`<cluster>-cluster.xmip` beside the roll's snapshot, atomically, each round,
exactly as a node publishes its own. The roll's snapshot says how its cluster
is named under `[cluster]`: the short name the Reference Environment
declares and its file (`reference_environment::naming`; ADR-0028, amendment
2026-11-28), which every surface shows for the cluster.

Each program in `src/bin` keeps its `main`, and its parts are the library's:
the cluster's in `cluster.rs`, the roll's in `roll.rs` (the run's nodes, as
it sorts them, in `roll/nodes.rs`; each round, assembled, in
`roll/round.rs`), and a node's command line in
`node_arguments.rs`.

`stop` in the shared directory stops the whole tree: a node leaves between
rounds, and so does its cluster, which stops its own nodes before it goes.
`Stop-XmipTest` ends a run from the leaves up — nodes, then the cluster, then
the roll — so `Get-Process xmip-*` is empty afterwards and nothing is
orphaned. `Get-XmipProcess` shows all three kinds with the location and
purpose each declared, and `Get-XmipTestNode` reports a node's roll, which is
now its grandparent. A node also declares the flags it was started with —
`node`, `shared`, `stress`, `rounds`, `snapshot`, `interval_ms`, `role`,
`capabilities` — and `Get-XmipTestNode` reads those from its declaration through the
node's own reader, never from its command line (ADR-0053, amendment
2026-09-27).

**Each of the three says which cluster and which node it is** (ADR-0053,
amendment 2026-09-20). The owner, reading eleven identical rows: *these
process names do not tell an operator or developer much. … Cluster, Node
and test suite shall be incorporated in the process name.* So a roll of
the cluster `<cluster>`, the name its file declares, over nodes `RX1`, `WP1`
and `TX1`, names the tester chose — none of which mean anything to Xmip — is

```text
xmip-system-test-<cluster>-cluster
xmip-system-test-<cluster>-node-RX1
xmip-system-test-<cluster>-node-TX1
xmip-system-test-<cluster>-node-WP1
xmip-system-test-<cluster>-roll
```

A process name is its image file's name and a running process cannot be
renamed, so each of these is a **hard link** to the built binary, laid down
under `.local-work/system-test/image/<cluster>/` when `Start-XmipTest` starts
the roll and taken away when the roll ends. A copy is the fallback where a
link cannot be made. Nothing is written into the repository, and nothing is
copied that can be linked: the node binary is twenty-one megabytes and a
brutal level brings forty nodes.

A roll started by hand — `cargo run --bin xmip-system-test-roll` — names no
cluster's images, so it and its tree keep the plain names
`xmip-system-test-roll`, `xmip-system-test-cluster` and `xmip-system-test-node`,
as do this crate's own tests. Because a node's name is the last word of its
process name, it is a file name: the same shape a cluster's name takes, and
nothing further. A node may be called `roll` — the owner, 2026-09-20: *a node
is a node and can have one or more roles, roll is something different* — and
reads as `xmip-system-test-<cluster>-node-roll`, which is no roll of
anything. The marker is what keeps the kinds apart, so no name is refused to
make the shape convenient; only a name no file can carry is REFUSED before
anything spawns.

### Every node hears itself, 2026-09-29

Every node subscribes one Party twice in its own process, through
`xmip-core-cluster`'s hub (`delivery`) and nothing of its own (`src/eventing.rs`; ADR-0065,
amendment 2026-09-29). Being in the System Tests' process admits nobody: the
System Tests, the program hosting the hub, hand it the policy that allows
that Party — the identity capability's party technology, `PartyPolicy`
(`Hub::authorize_by`; amendment 2026-09-26). The Party is *operations*, and
a subscriber is the Party its proven caller resolves to, never one it names:
*operations* is declared holding the run's account as its
`peer-credentials` identity, which only the run knows, and the runtime's
`plane::caller::subscriber` proves the node's process runs as it (ADR-0019
and ADR-0065, amendments 2026-11-11). One account is one Party, so the one
Party hears every Event on the node and is called back, and hears the
failures and is drained each round. A node
raises an Event for each stage it serves whose failing pairs changed since
the round before, so a steady node is quiet. It records what its hub holds in
its snapshot, and the members of the cluster it does not hear, the cluster and the roll merge the Event subscriptions as they
merge health. The roll's snapshot is read and never acted on: an operator
acts on a node the run reads — started as `xmip-service`, or on a machine
of its own — at its door, over its operate listener, and the act reaches
its node through Xmip Storage (ADR-0014, amendment 2026-11-13); a
simulated node keeps no operate listener and takes no act. Every table of
a snapshot — health, counts,
Subscriptions, Event subscriptions, unheard members, the Dead Message
Queue and the failed Messages — reaches the roll's through observe's one
merge (`Snapshot::merge`), so what a surface shows is what the nodes
really hold.

### A node that processes routes by real Subscriptions, 2026-09-30

The RoundTrip test runs the Xmip Applications held as sections of the
Reference Environment,
[`configuration/Common Recommended Environment.xmip`](<configuration/Common Recommended Environment.xmip>)
(ADR-0064 and ADR-0031, amendments 2026-10-03): since 2026-10-13 two business flows an ERP runs with
its Parties, order to cash and procure to pay, their Receive Locations,
Send Ports and Subscriptions named by the streams they move and the Party
they move them with — sales orders, purchase order responses, goods
receipts, inventory reports and remittance advices in; order responses,
dispatch advices, invoices (a second Send Location for failover), purchase
orders, item master and payments out — and never by the protocol: that is
each Location's transport, which the operation tools show (the owner,
2026-10-13; ADR-0028, amendment 2026-10-13). Since 2026-11-11 the company's
ERP is in the flows too, two Receive Locations of its streams and five
Send Ports to it, and each Subscription picks up one kind of stream by its
message type and recipient, so every stream is picked up once; what a
work-processing node publishes for a relayed pair is the round's stream
itself, routed by its own bytes, the pair's bytes riding beside it to the
send stage unchanged (`src/incoming.rs`, `src/subscribing.rs`). Since
2026-11-21 every sales order passes a Work Process on its way to the ERP:
*Order approval*, the design
[`configuration/order-approval.bpmn`](configuration/order-approval.bpmn),
approves and publishes each order immediately. A second Subscription takes
it to the ERP. A five-second BPMN timer after publication keeps the approval
open until its scheduled close. This exercises active and completed Work
Processes without putting the timer on the delivery path. Both sales-order
Receive Locations use the `Sales order stream` Correlation keyed by
`journey.origin`. Each inbound Stream retains its own sequence until its
last Journey ends. A waiting approval therefore leaves the next independent
order free to start. Other Locations keep their configured sequencing.
Its unit is this crate's example `order_approval`, built with the
roll and copied beside each served node that opens it; the judge follows a
stream through it by what the design assigns, and the simulated node,
which runs no Work Process step, publishes the Message the Work Process
would (`src/order_approval.rs`; ADR-0028 and ADR-0066, amendments
2026-11-21). A
node that declared process writes the cluster's file with the run's names
and the bindings that place every Application on the run's nodes — read
from the sections, never named in the code — slices its own configuration from it as
deployment does, writes that into `<shared>/configuration` and reads it
back as a real node reads its configuration, through the runtime
(`src/subscribing.rs`; ADR-0013, amendment 2026-09-30). Every pair its process stage hands on is published
against them: a Subscription that picks it up hands it to the send stage; a
paused one holds it in the node's runtime store — persist over RocksDB under
`<shared>/store/<node>`, sealed under a key-encryption key of the machine's
key store in `<shared>/keys/<node>` — so it is counted as held, nothing is
lost, and a restarted node is still paused. A resume hands on what was held,
oldest first. The node publishes its Subscriptions with its snapshot; they
are added and removed in the Application's section of
`configuration/Common Recommended Environment.xmip`.

### Every process audits, 2026-09-25

The roll, the cluster and every node record through `xmip-core-audit`
(ADR-0062), each under its own process name: `start` with what it was
started as (cluster, stress, tests, nodes and their capabilities, rounds,
the paths it publishes to), `stop` when it ends as it meant to, a refusal
at the door as the failure to `start`, a failed `declare`, `publish`,
`spawn-cluster` or `spawn-nodes` as a failure, and every panic as
`unhandled`. Each hands its audit, as it starts, the file sink and its
platform's operating system's log (`process_audit::program`), so the records
go to `audit.toml` in `XMIP_AUDIT_DIRECTORY`, or to that log where none is
set; `src/process_audit.rs` is the one place the three say it, and the
audit capability writes every record. Under `cargo test` the variable is `target/audit`
(`.cargo/config.toml`), so no test writes to `.local-work/audit` or the
operating system's log.

Since 2026-09-29 each says whose it is on every record: the location it
declares — `xmip:///<cluster>` for the roll and its cluster,
`xmip:///<cluster>/node/RX1` for a node — through `ProgramAudit::locate`
where it declares itself, so the Audit view, `xmip audit` and
`Get-XmipAudit` group a run's records by cluster and node and never read a
process name (ADR-0062, amendment 2026-09-29).

### A cluster and its nodes: a node declares what it can do, 2026-09-19

The owner: *Fleet is what I see in topology when running test, I would like to
see cluster, nodes, receive, process, send.* What the System Tests spawn is a
cluster and its nodes, and the word it used until then is retired (ADR-0028).

**A node declares its roles** (`node::Capability`, `roster.rs`; ADR-0056,
amendments 2026-10-01 and 2026-12-08). A node is started with its roles —
`--role receiving`, `--role work-processing,sending`,
`--role receiving,work-processing,sending` — and serves the stages of the
message path its roles serve, no more and no fewer: receiving,
work-processing and sending one each, and a node declaring all three serves
them in one process, the low-latency choice, which keeps each pair it
received to the end with no process hop. A
node serving no stage behaves as every node did before: it runs the
shared-directory tests whole and no part of RoundTrip. Two of ADR-0056's four
kinds are modeled here, the roles and the Node capabilities, `online` among
them (`--capabilities`, ADR-0045; ADR-0056, amendment 2026-11-24); authentication and runtime capability are not, and the node's own
capability record says so rather than leaving it to be guessed.

The words are not the System Tests'. `node::NodeRole` (`xmip-core-node`) is
the one declaration and `NodeRole::declared` the one parse: `--role`,
`--nodes` and a published capability record all read through it, and
`node::Stage` is the message-path stage every verdict, hop and scope here
uses. The declaration itself — the evidence a node publishes and the
`RX1=receiving` entry a run lists — is `node::Capability`; `capability.rs`
keeps only the `--role`/`--capabilities` flags the cluster starts a node process
with. A word is lowercase exactly (the owner, 2026-09-24), and an unknown
word is REFUSED by name, never dropped (open problem 25, row i). Placement —
which node receives a pair and which one it is handed to — is the roster's
(`roster.rs`).

The rig read a node's stage out of the first letter of its name for one
afternoon on 2026-09-19, until the owner said *I know, so why do you break
it!* — ADR-0009 already had it that what a node does is its configuration, and
ADR-0022 that placement must satisfy node capability. `Start-XmipTest` kept
one shorthand at the operator's door for a day longer, and on 2026-09-20 the
owner struck that too: *Rn, Pn and Sn are arbitrary node names* (ADR-0056,
amendment). **Nowhere in Xmip is a node's name read.** A named node carries
what `-NodeRole @{ RX1 = 'receiving' }` states for it and nothing else; a
node given none declares none, and `Start-XmipTest` says so in words before it
spawns anything. Omit `-Nodes` and the Reference Environment,
`Common Recommended Environment.xmip`, declares them. What leaves PowerShell is a cluster
file, `[nodes.RX1] roles = "receiving"` — a declaration, not a name.
The examples here name nodes `RX1`, `WP1`, `TX1`, as the owner names them
(ADR-0056, amendments 2026-11-12 and 2026-12-08), and write the cluster `<cluster>`, the
name its file declares: the letters remind the person, and the declaration
beside it is all Xmip reads.

**Nodes run the test that was named.** The roll passes the scenarios it was
given to every node (`--scenarios`, with every node's name in `--nodes`), and a
node runs its part of those and nothing else: ExclusiveClaim and DailyBacklog
only when they were chosen, or when nothing was, which means all. A name that is
no scenario is REFUSED, by the roll and by a node alike, with exit code 2 and
the scenarios there are; it is never dropped. LowLatency, HeavyPayload, Retention
and Filing stay in the roll's own process, at the cluster's level.

**RoundTrip across nodes is the message path between processes**
(`relay.rs`). The (transport x contract) matrix is split across the nodes that
declared `receive`, a pair's index modulo their count, and a bounded slice of
each share rotates through the rounds so a round still lands in seconds. Per
pair:

- the receiving node lets the Stream arrive through the transport and
  publishes `xmip:///<cluster>/node/<name>/ReceiveLocation/<transport>/<contract>`,
  the identity steps beneath it, then hands what arrived to a node that
  declared `process`;
- that node holds the content contract over it, publishes
  `.../node/<name>/Subscription/<transport>/<contract>`, and hands it to a node
  that declared `send`;
- that node sends it out through the same transport, publishes
  `.../node/<name>/SendPort/<transport>/<contract>` with the identity presentation
  beneath it, and closes the verdict: bytes are counted here.

Each verdict stands at the kind its stage configures (`Stage::configured`;
ADR-0027, amendment 2026-12-09): a Receive Location, a Subscription, a Send
Port.

The node a pair goes to next is a stable hash of the stage and the pair over
the nodes that declared it, so every sender agrees without asking. A node that
declared two stages runs one relay per stage, each with its own inbox. Each
stage takes the same injected faults the schedule does, scaled to the level,
the table's decided by the round the receiving node took the pair in and the
rotation's by the second the stage judges it; a stage that fails
hands nothing on. The tally, the standing between a pair's turns and the counts
are the schedule's own (`schedule/ledger.rs`), not a copy; each count sits at
the stage and transport that took it, at the kind its stage configures,
`<node>/ReceiveLocation/<transport>` — Streams at receive, Journeys at
process, Messages and Bytes at send, Failed at each — and the roll publishes
every count where it was recorded, so a surface sums a node, a stage or the
cluster from one file. When any node
declares a stage and RoundTrip was chosen the roll does not also run it
in-process; when a stage of the path is declared by nobody the roll is REFUSED
at the start, naming the **role** that went undeclared, and
`Start-XmipTest` says the same before anything is spawned.

**The handoff** (`handoff.rs`) is a file in the cluster's shared directory, one
inbox per node per stage, `<shared>/handoff/<node>/<stage>/`: written under a
temporary name and renamed into place, claimed by the receiver by rename, so a
file has one holder (the semantics ADR-0024's claim rests on). Every delivered
handoff is a hop, counted per link with the stage at either end and the time of
the last one, published in the node's file and drawn as a link. The Node
capability `online` gates what is outside the cluster only: a node declaring
none takes handoffs like any other. This rehearses option A of `doc/planning/closed-problems.md`
problem 17 in the rig; it rules nothing for the runtime.

**The topology** (`topology.rs` composes it; the model, its words, and the
drawing of the cluster, its nodes, stages, endpoints and Parties are
`observe::topology`'s, the one drawing a running node's publication uses
too; this crate draws only its handoffs and its shared store) a roll
publishes is the cluster (kind
`cluster`), its nodes (`node`), the stages each runs (`stage`), and under a
receive or a send stage one endpoint per transport it reported on (`endpoint`).
A node's stages are the ones its **declared** roles serve, read from the
capability record it publishes, and any it has reported on — never its name. The links are the
handoffs, receive stage to process stage to send stage, for every pair of
stages the roster configures when the run hands RoundTrip along declared
stages, and every pair that exchanged any — pattern `send-receive`, protocol
`handoff`, origin `configured` for a path nothing has crossed yet (volume
zero, and its evidence says so), `both` once it has carried a hop and
`observed` for a hop no configuration declares, volume the hops, rate their
rise per second over the roll's window of the last thirty seconds
(`observe::topology::window`, which states every drawn thing's activity too,
what moved through it per second; ADR-0052, amendment 2026-11-10),
mood the worst leaf at either end — and the shared store with its
ExclusiveClaim and DailyBacklog links only when those tests ran on a node.
Outside the nodes are the Parties (`party`; ADR-0052, amendment 2026-09-29;
ADR-0028, amendment 2026-10-13): every Party of the configuration's
`[[parties]]`, each drawn once as a sender linked to every receive stage it
sends into and once as a receiver linked from every send stage that
delivers to it — never a box per transport far end. Each link's volume is
what its stage counted over the Party's own transports (Streams at receive,
Messages at send; the ledger counts per transport, `<node>/ReceiveLocation/<transport>`
and `<node>/SendPort/<transport>`,
and a stage's figure is their sum), its mood the worst leaf beneath the
Party's endpoints, and its evidence names that leaf's transport.

### Parties, 2026-10-13

The owner, watching a run: *You have not Implemented more Parties than
Party-X. It is better, but not good enough.* The Parties are
`configuration/Common Recommended Environment.xmip`'s `[[parties]]` — `Party-A` to `Party-E` as
shipped, each with its id, a universally unique identifier (UUID) of
version 7 written once with it, and the
certificate subject it presents as a `mutual-tls` identity for `receive`
(the owner, 2026-10-19) — read by `configure`'s one reading of them;
nothing in the code names one, so a Party is renamed there, and a verified
subject resolves to the Party whose identity holds it under the mechanism
that verified it, by that id. `src/parties.rs` spreads them over the transports in
both directions: the Party at a transport's place in the list sends into its
Receive Locations, the next Party is delivered to over its Send Locations, so
every Party sends and receives, over different transports, every stream of a
transport its. The identity pipeline runs per Party: an arrival claims its
Party's subject, the Receive Location accepts that Party alone and resolves
the claim through every Party's identities, and a Send Location presents the
same (`src/identity.rs`, `src/identity/gates.rs`). The roll's first lines
and its `start` record name the Parties and how many transports each
sends in and is delivered to over.

**The fault every fifty seconds** (`src/rotation.rs`; ADR-0028, amendment
2026-10-06): in Chaos and Panic each turn of fifty wall-clock seconds strikes one
target for its first ten — one Party's transport, every stream over it, on
one turn, one stream of the next Party's on the next — going round the
Parties in order and alternating the side they send into with the side
delivered to, with a transport, addressing or contract fault. The
turn is the clock's, so every node agrees on it, and the target is the
turn's alone, so a test asserts it. `file` carries no fault at any level.
Where Carried drives nodes as local processes, the same turn also makes one
placed Send Port's folder unwritable for its ten seconds, as Carried says.

**The drop box** (`src/drop_box.rs`). The owner, 2026-10-13: *induce
multiple files for FILE and (S)FTP(S) so I can see that it holds up*, and
*only one Rn should win.* Each Party has one directory per protocol that
every receiving node shares: its own file Receive Location,
`<shared>/drop-box/in/file/<party>`, and an FTP, an FTPS and an SFTP server
of its own, which the roll stands up for the whole roll
(`src/drop_box/far_ends.rs`) — the transports' own server sides, serving
every node at once, FTPS over Xmip's TLS with a certificate from the
estate's own self-signed source — writing where each listens under
`<shared>/drop-box/servers`, and beside it the password each admits the
Party with, minted as it starts and checked by the password gate, no key
enrolled (`src/login.rs`; ADR-0019, amendment 2026-11-01). The roll drops a burst of eight files for each
Party over each protocol through that transport's send — every round over
file, every fifth over the servers, since each FTP transfer and listing
spends a local port — and every node that declared receive reads each
Party's directory over each protocol through the same transport's receive,
on a thread of its own (`src/drop_box/taker.rs`), resting between two
receives as a node's Receive Location rests where its `[tuning]` says
nothing (`schedule::pace`): not at all after a receive that took something,
a second after one that found nothing, five after one that failed. None
waits on the node's round or on another directory: until 2026-12-06 a node
read them all once a round, FTP and FTPS every second, and on a test
computer of four processors a burst waited past its ten seconds (open
problem 285). Their claim is the file family's turn and rename (ADR-0024,
amendment 2026-10-13), so one node's rename wins each file. The winner signs
it, each node counts what it took at `<node>/drop-box/<protocol>/<party>`,
and the roll judges every file from ten seconds after its drop, by when its
signature was written: `<root>/drop-box/<protocol>` and the roll's `stop`
record say, per protocol, *every file taken by exactly one receiving node*
with the split between the nodes and the slowest take, Fine where every
file was taken within the ten seconds; a file taken later is *taken late*,
with how late, and one not taken yet *waits*, both Stressed; and one taken
twice, or not taken a minute after its drop, is named, with who took it,
and Done.

**The run says what it was started with** (`run.rs` fills `observe::Run`): the snapshot carries a
`[run]` table — `cluster`, `tests`, `nodes`, `roles`, `capabilities`, `stress` —
that a reader which does not know it skips, and the web operations tool shows as one line
on every view. `roles` is what each node was started with, `RX1=receiving` or
`WP1=work-processing+sending`, a node that declared nothing listed by name alone;
`capabilities` is each node's Node capabilities, `RX1=online+erp-direct`, a
node declaring none left out (ADR-0056, amendment 2026-11-24).

## Running it

Nothing here starts on its own. Xmip provides its tests as suites, and the
System Tests are the first: a person starts a run of them (a roll), a set of
emulated nodes or the web monitor, sees what is running, and stops it — Start,
Get and Stop for each, from the estate's PowerShell module. The commands and
what each one does are the estate's [README](../../../README.md) (*Beginner*,
*Operator* and *The estate module*), and `Get-Help Start-XmipTest -Full` explains every
parameter; this file does not repeat them, but walks a first roll
(*A first roll, watched*, below). A suite is named
`<Provider>.<Name>` (ADR-0011, ADR-0059), in full: a bare name is refused,
saying the full name, and `Xmip` is the provider reserved for Xmip. This
crate runs `Xmip.Test.System`, the Reference Environment run in
full (ADR-0028, amendment 2026-12-08), the default, as local processes on
this computer, `-Process`, on the virtual machines `Deploy-XmipEnvironment` deployed, `-VirtualMachine`,
or in containers, `-Container` (ADR-0028, amendment 2026-11-25). Xmip's
other two are `Xmip.Test.Estate`, its Pester suite, and `Xmip.Test.Module`, the
modules' own tests, an installation's one Core and one Internal suite
(ADR-0059, amendment 2026-12-08). `-Suite` takes wildcards as `-Test` does:
`-Suite *` is every suite this estate knows but `Xmip.Test.Module`, started by
its name alone. A third party's own suite, `<Provider>.Xmip.<Purpose>`,
joins by a signed declaration in `test/suite`, never by an edit to Xmip.

The roll's tests, by the name a person asks for and the scope segment the
roll publishes under: RoundTrip is `round-trip`, LowLatency is `low-latency`,
HeavyPayload is `heavy-payload`, Retention is `retention`, Filing is `filing`,
ExclusiveClaim is `exclusive-claim`, DailyBacklog is `daily-backlog`; beside
them, the checks over the roll, Coverage, Web, Desktop and Extension (*The
checks over the roll*, below). `-Test` tab-completes them, and the estate's
Pester files when the suite is `Xmip.Test.Estate`. Omit `-Test` and the whole
suite runs, every test and every check, and `-Test *` says the same;
`-Test Round*` is RoundTrip. Wildcards, not regular expressions
(ADR-0059), and a pattern that matches nothing is refused before the roll
starts.

Every Start and Stop takes `-WhatIf`. A roll's switches reach it through its
own environment, never yours: `-Stress` is `XMIP_SYSTEM_TEST_STRESS`
(`normal`, `brutal`, `chaos`, `panic`), `-Test` is
`XMIP_SYSTEM_TEST_SCENARIOS` (the scope segments above; unset means all),
`-Nodes` and `-NodeRole` are the run's cluster file, `<Path>/<cluster>.xmip`,
which `XMIP_SYSTEM_TEST_CLUSTER_FILE` names (the nodes to simulate, one
process each, each declaring the roles `-NodeRole` gives it —
`[nodes.RX1] roles = "receiving"`; a node it does not name declares nothing,
and nothing here is worked out from a name; an empty list is a cluster of no
nodes; omitted, the file holds every node the System Tests' own file declares,
and the run record says the nodes and the file), `-VirtualMachine` is
`XMIP_SYSTEM_TEST_MACHINES`, each node's and far end's `name=address` as
the deployed environment recorded them, and `XMIP_SYSTEM_TEST_CERTIFICATE`,
the operator certificate that deployment made, which a real node is asked
with, `-Container` the same two of the containers the run made and
`XMIP_SYSTEM_TEST_PUBLISHED`, each listener's `name:port=address:port`
where it is published on this computer, `-NodeCapability` is each node's `capabilities = [...]` in the run's
cluster file (its Node capabilities, `online` among them where it may assume
the internet, ADR-0045; ADR-0056, amendment 2026-11-24), `-Duration` is
`XMIP_SYSTEM_TEST_MAX_SECONDS`, `-TimeFactor` is `XMIP_SYSTEM_TEST_TIME_FACTOR`
and `-LoadBytes` is `XMIP_SYSTEM_TEST_LOAD_BYTES`. A roll started by hand —
`cargo run --bin xmip-system-test-roll [rounds]` with those variables set — is the same roll,
and `Get-XmipTestStatus` lists it too.

`Start-XmipTest` returns at once, before the build: the roll, cluster and node
binaries are built in a pwsh of its own, detached, which then spawns the roll
(ADR-0028, amendment 2026-10-13: the owner, of `Start-XmipTest` holding his
console during the first build). Until the roll's nodes start,
`Get-XmipTestStatus` lists the run as kind `build`, state `building`, with how
many crates cargo has compiled and the last of them; a build that fails is
listed `FAILED` with cargo's first error as the reason, until that cluster is
started again. `Stop-XmipTest` stops a build — its pwsh, cargo and the
compilers beneath it — as it stops a roll, and a cluster still building is
refused a second start as a rolling one is.

Everything a run writes on this machine goes under `.local-work/system-test`
at the repository root: `<cluster>-snapshot.xmip`, `<cluster>-history.toml`
and `<cluster>-activity.toml` for the monitors (their shapes are `observe::Publication`'s, `observe::Curve`'s and `observe::Recent`'s), named for the cluster
its file declares, `roll-<pid>.toml` saying what
each roll was started with, `build-<start time>.toml` and `.log` for a roll
still building or whose build failed, the roll's own lines in `roll-<start time>.log`,
under `node/` each hand-started node's snapshot and log, and under `target/`
the roll, cluster and node binaries' own build directory, their `measured`
build: a running roll holds them open, so they never share the estate's
build directory a landing builds in (ADR-0028, amendment 2026-11-20). The
folder is device-local and ignored by git.

### A first roll, watched

A roll needs no network and no other software. Start the Reference
Environment's cluster with three nodes, one per stage: receive, process,
send. Its name is the short name the Reference Environment declares,
`[service] short_name`, written `<cluster>` here.

```powershell
Start-XmipTest -Suite Xmip.Test.System -Test RoundTrip `
    -Nodes RX1, WP1, TX1 `
    -NodeRole @{ RX1 = 'receiving'; WP1 = 'work-processing'; TX1 = 'sending' } `
    -NodeCapability @{ RX1 = 'online' }
Get-XmipTestStatus
```

`-NodeRole` states each node's roles — receiving, work-processing and
sending one stage each, or `receiving,work-processing,sending` for all three
in one process, the low-latency choice ([ADR-0056](../../../doc/decision/ADR-0056-a-node-declares-what-it-can-do.md)).
A node named with no `-NodeRole` takes the roles the Reference Environment
declares for it; a node given no role declares none and runs the
shared-directory tests whole, which `Start-XmipTest` says in words before it
starts anything. `-NodeCapability @{ RX1 = 'online' }` gives RX1 the Node
capability `online`: it may assume a route to the internet and the others
may not. The switch permits; nothing in the System Tests reaches out.
`Get-XmipTestStatus` says `building`, then `running`, or `FAILED` with the
first error, and its `Cluster` is the cluster's name.

The System Tests inject faults on purpose, of the kinds real integrations
suffer: a reset connection, an unresolved host, content that fails its
contract. Expect the cluster to be Holding and some leaves Done; the file
transport is the one path kept fault-free. Watch it on each surface, the
PowerShell operator module imported as its README says:

```powershell
Get-XmipTestResult -Path .local-work/system-test/<cluster>-snapshot.xmip -Worst
Get-XmipHealth -Scope xmip:///<cluster>
Get-XmipScope -Scope xmip:///<cluster>/*
cargo run --manifest-path module/core/operation/cli/Cargo.toml -- show xmip:///<cluster>
cargo run --manifest-path module/core/operation/cli/Cargo.toml -- measure xmip:///<cluster>
Start-XmipOperationWeb -Snapshot .local-work/system-test/<cluster>-snapshot.xmip
Start-XmipOperationWeb -Desktop -Snapshot .local-work/system-test/<cluster>-snapshot.xmip
```

The web view, at the address `Start-XmipOperationWeb` says, opens on the
Monitor view, the board that follows receive, process and send as the
cluster moves; beside it are Configuration, the classic tree of the whole
cluster, and Topology, the cluster's own communication. On Windows,
`-Desktop` starts the Desktop operations app over the same snapshot. Over a
roll it is told the System Tests' tester directory, as the web host is, so
the account it runs as may pause, replay, retry and dismiss.

Run with `-Nodes` left out, every node of the Reference Environment runs,
DS1 and DS2 keeping Xmip Storage (*One file, simulated nodes and real ones*,
above). `Get-XmipTestResult -Test Carried` then says whether every stream
the rig dropped arrived whole where its route sends it, and
`xmip:///<cluster>/node/RX1/storage` says which Storage node RX1 reaches
and whether it answered, of each standby whether its primary says it
follows it now, and at DS1 which it is, the primary or a standby:

```powershell
Start-XmipTest -Suite Xmip.Test.System
Get-XmipTestResult -Test Carried
Get-XmipHealth -Scope xmip:///<cluster>/node/RX1/storage
```

`Get-XmipProcess` lists every process a run started, with what each
declared. Stop the run and the web view when you are done:

```powershell
Stop-XmipTest
Stop-XmipOperationWeb
```

Where anything is left, one line stops every Xmip process, whatever started
it: `Get-Process -Name xmip-* | Stop-Process -Force`.

## The checks over the roll

The owner's demo is on 2026-12-18 and runs from `main`, and what it shows
is what `Xmip.Test.System` proves (ADR-0028, amendments
2026-11-10 and 2026-12-08). Beside the roll's tests the suite has four
checks, tests of it as RoundTrip is, made over the roll the same
`Start-XmipTest` started; omitted, `-Test` runs every one:

```powershell
Start-XmipTest -Tester alice@example.org       # the roll, every test and check
Get-XmipTestStatus                             # the roll, and the check it is on
Get-XmipTestResult -Suite Xmip.Test.System  # every check, in words
Stop-XmipTest -Suite Xmip.Test.System       # the roll, and what the checks started
```

The roll is started first, then the checks, detached in a `pwsh` of their
own, their record `check-<start time>.toml` and its log beside it under
`.local-work/check`, in order:

| Check | What it does | OK when |
| --- | --- | --- |
| Coverage | follows the roll this `Start-XmipTest` started, its build waited for as load, and reads what its snapshot publishes | the snapshot is published within the bound a fresh roll has for its first round, every node the Reference Environment declares runs, and every Receive Location and Send Port it declares carries streams within two minutes; one left unexercised is FAILED by name |
| Web | `Start-XmipOperationWeb` over that snapshot with `-Tester` | its address answers https with a certificate that reaches the System Tests' authority's anchor, within a minute |
| Desktop | `Start-XmipOperationWeb -Desktop` over that snapshot, as an operator starts it: it builds the Desktop operations app, writes the `gui.toml` deployed beside its executable, never the source, naming the snapshot and, over a roll, `Directory = "tester"`, and starts it | the deployed `gui.toml` names the tester directory, and the app stays up for a minute and declares it reads that snapshot: its process declaration's location, by the one rule both hosts declare by (ADR-0028, amendments 2026-11-21 and 2026-12-05) |
| Extension | `Build-XmipService -Extension VsCode`; `xmip-lsp` built by cargo in the extension's crate, in the estate's one workspace; and the runtime library the server loads, built from this tree by `Build-XmipRuntimeLibrary -Fresh` | the extension package (VSIX) exists, and the server, told that library, answers `initialize` over standard input and output with its capabilities, then validates the Reference Environment through that library |
| Stop | ends the web host and the desktop app, each only while it is still what the run started, and gives the deployed `gui.toml` back as the build deploys it; never the roll, which rolls until `Stop-XmipTest`, `-Rounds` or `-Duration` ends it | every one is stopped; one that is not is FAILED and the rest are still stopped |

Web and Desktop are SKIPPED, saying so, where the roll published no
snapshot; naming either in `-Test` brings Coverage, and `-Test Extension`
alone rolls nothing. The run is OK where no check FAILED, and a run that
breaks off is FAILED. `-Tester` is the Web check's and is refused where no
Web check runs; a second run of the checks while one runs is refused too.
A run whose `pwsh` was killed before its Stop ran is listed FAILED, and
`Stop-XmipTest -Id <its pid>`, or the next start of the checks, stops what
its record says it started. Not covered: the runtime's native library the
web host and the desktop app load. The Extension check builds that library
after both have started; they load the one `XMIP_RUNTIME_LIBRARY`, their
configuration or their own folder names.

**Two computers.** The Desktop and the Extension are built and started at
Idle priority on Windows, so a run on the Windows computer leaves it to
what else runs there; on Linux and macOS the Desktop is SKIPPED, saying so,
since the app is built for Windows alone. `Xmip.Test.Estate` and `Xmip.Test.Module`
run on the Linux or macOS test computer beside it by `-ComputerName`. The
roll runs where it is started, as processes or on the machines or
containers it is given; checks on the Windows computer following a roll
on the test computer are open problem 449.

The Common Recommended Environment's `[environment.far_ends.parties]` table
names the Parties served by each external machine. Its firewall chooses the
machine for each Location's binding, carried as `external_peer` into the
node's slice. Topology shows that machine's name with its associated Parties
beneath it on both sides; no Reference Environment name is embedded in the drawing code
(ADR-0052, amendment 2026-12-15).
