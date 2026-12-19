//! `xmip-system-test-external`: one far end outside the cluster, a process of
//! its own (the owner's node plan, 2026-11-22: *the [System Tests'] far ends,
//! processes of their own*; ADR-0028, amendment 2026-11-22). As local
//! processes the roll starts each the Reference Environment names in
//! `[environment.far_ends]`, from an image named for it,
//! `xmip-system-test-<cluster>-external-<name>`: a sender drops each file it
//! is handed into a Receive Location's folder, a receiver takes what the
//! Send Ports it is given deliver. It ends when its input does, as the run
//! ends or the roll with it. On a virtual machine of its own it serves as
//! the service `--install` registered, and the roll reaches it at the
//! address the deployed environment recorded (ADR-0028, amendment
//! 2026-11-25).
//!
//! **It audits** (ADR-0062) its start, with what declaring itself took, and
//! its stop, with how many files it sent or received and how long its start
//! was, and declares itself while it runs (ADR-0053), at
//! `xmip:///<cluster>/external/<name>`. What it does is the library's
//! `external/program.rs`; this file is its `main`.

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "a far end answers the roll on its console, its ports and an install said there, \
              and a refusal where a person who started it by hand reads it"
)]

use std::process::ExitCode;
use std::time::{Duration, Instant};

use xaudit::program_audit::ProgramAudit;
use xmip_core_test_system_test::external::command::{Does, Program};
use xmip_core_test_system_test::external::firewall::Guard;
use xmip_core_test_system_test::external::program;
use xmip_core_test_system_test::external::proxying;
use xmip_core_test_system_test::external::serving;
use xmip_core_test_system_test::{Error, cluster_name, cluster_root, image, process_audit};

const USAGE: &str = "\
usage: xmip-system-test-external --name EXTTX1 --sender [--firewall]
       xmip-system-test-external --name EXTRX1 --receiver --into <folder>
                                [--port <Send Port> <folder> <node> <path>]...
                                [--firewall]
       xmip-system-test-external --name PRX1 --proxy --door <address>
       xmip-system-test-external --name TX1 --serve --configuration <folder>
       xmip-system-test-external --name TX1 --install --configuration <folder>
       xmip-system-test-external --configuration <folder> --listening

One far end outside the cluster, started by the roll for each the
Reference Environment names in [environment.far_ends]. A sender reads, a line each,
a document, where it goes, a name, and the node and path it crosses to,
tab-separated, drops it there and answers `dropped` or `failed`. With
--firewall, as local processes, the Reference Environment's firewall stands
before it: what no opening lets through is refused and audited. A receiver moves each whole file a Send Port
delivers into its folder and says `arrived`, the Send Port, the file and
when. As local processes, --proxy runs a forward proxy the Reference
Environment's proxy settings name, as they reach it, on loopback, every
far end reached at --door, and says `ready` and `listening` with its
address. Each ends when its input does. On a machine of its own, --serve
serves the roll's sessions over Xmip's mutual TLS on port 7423, its
certificate node.pem, node.key and anchors.pem in --configuration, a
sender pushing to listening Receive Locations and a receiver serving its
Send Ports over SFTP on 7422; --install registers that as a service and
starts it; --listening says the two ports.";

fn main() -> ExitCode {
    // The name is the image's own, xmip-system-test-<cluster>-external-<name>
    // where the roll named one, so the declaration, the audit and the
    // process list agree (ADR-0053, amendment 2026-09-20).
    // Where its start went is said from here: its start record says what
    // declaring itself took, its stop record how long it was from here to
    // its start on the disk, so a start the roll waited long for says
    // whether the time was its own or before it ran (2026-11-25).
    let began = Instant::now();
    let called = image::this_process("xmip-system-test-external");
    let audit = process_audit::program(&called);
    audit.watch_panics();
    if std::env::var_os(xmip_core_test_system_test::environment::CLUSTER_FILE).is_some()
        && let Err(problem) = xmip_core_test_system_test::reference_environment::select()
    {
        eprintln!("{problem}");
        return ExitCode::FAILURE;
    }

    let started = match Program::parse(std::env::args().skip(1)) {
        Ok(started) => started,
        Err(problem) => {
            process_audit::fail(&audit, "start", format_args!("external: {problem}"));
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    // Its ports are said and nothing more: its machine's firewall asks.
    if started.does == Does::Listens {
        for line in serving::listening() {
            println!("{line}");
        }
        return ExitCode::SUCCESS;
    }
    let scope = format!("{}/external/{}", cluster_root(), started.name);
    audit.locate(&scope);
    let declaring = Instant::now();
    // In words: which far end, which way it carries, of which cluster, as
    // its image says it on Windows (ADR-0053, amendment 2026-12-06).
    let cluster = cluster_name().unwrap_or_default();
    let said = match started.does {
        Does::Sends => node::executable::far_end(&started.name, &cluster, true),
        Does::Receives { .. } => node::executable::far_end(&started.name, &cluster, false),
        _ => node::executable::SYSTEM_TEST_EXTERNAL.instance(&started.name, Some(&cluster)),
    };
    let declaration = node::Declaration::new(called, &scope, node::Purpose::Test)
        .map(|declaration| declaration.described(said.description))
        .and_then(|declaration| declaration.with("does", started.does.word()))
        .map_err(Error::told);
    let _declared = process_audit::declared_or_failed(
        &audit,
        format_args!("external {}", started.name),
        declaration,
    );
    let declared = millis(declaring.elapsed());
    process_audit::start(
        &audit,
        &[
            ("external", &started.name),
            ("does", started.does.word()),
            ("declared_ms", &declared),
        ],
    );
    let ready = millis(began.elapsed());

    let guard = match started.firewall.then(|| Guard::new(&started.name, &audit)) {
        Some(Err(problem)) => {
            process_audit::fail(&audit, "firewall", format!("external: {problem}"));
            return ExitCode::FAILURE;
        }
        Some(Ok(guard)) => Some(guard),
        None => None,
    };
    let input = std::io::stdin().lock();
    let carrying = match &started.does {
        Does::Serves { folder } => return served(&audit, &started.name, folder),
        Does::Installs { folder } => return installed(&audit, &started.name, folder),
        Does::Listens => return ExitCode::SUCCESS,
        Does::Sends => Ok(program::sending(
            input,
            &mut std::io::stdout().lock(),
            guard.as_ref(),
        )),
        Does::Proxies { door } => {
            let mut output = std::io::stdout().lock();
            proxying::proxying(&started.name, door, input, &mut output)
                .map_err(|problem| ("proxy", problem))
        }
        Does::Receives { into, ports } => {
            program::receiving(into, ports, input, std::io::stdout(), guard.as_ref())
                .map_err(|problem| ("receive", problem))
        }
    };
    let carried = match carrying {
        Ok(carried) => carried,
        Err((step, problem)) => {
            let problem = format!("external {}: {problem}", started.name);
            process_audit::fail(&audit, step, &problem);
            return ExitCode::FAILURE;
        }
    };
    process_audit::stop(
        &audit,
        &[
            ("external", &started.name),
            (started.does.counted(), &carried.to_string()),
            ("started_ms", &ready),
        ],
    );
    ExitCode::SUCCESS
}

/// `took` in milliseconds to the microsecond, as a record says it.
fn millis(took: Duration) -> String {
    format!("{:.3}", took.as_secs_f64() * 1000.0)
}

/// The far end `name` registered as a service on its machine and started,
/// its certificate in `folder`; what the registration said, or why not.
fn installed(audit: &ProgramAudit, name: &str, folder: &std::path::Path) -> ExitCode {
    match serving::install(name, folder) {
        Ok(said) => {
            println!("OK: {said}");
            ExitCode::SUCCESS
        }
        Err(problem) => {
            let problem = format!("external {name}: {problem}");
            process_audit::fail(audit, "install", &problem);
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

/// The far end `name` served on its machine, its certificate in `folder`:
/// each session audited as it ends, with what the far end was for it and
/// how many files it carried.
fn served(audit: &ProgramAudit, name: &str, folder: &std::path::Path) -> ExitCode {
    let (recording, named) = (audit.clone(), name.to_string());
    let ended = Box::new(move |session: Result<(String, u64), Error>| match session {
        Ok((what, carried)) => process_audit::stop(
            &recording,
            &[
                ("external", &named),
                ("session", &what),
                ("carried", &carried.to_string()),
            ],
        ),
        Err(problem) => process_audit::fail(
            &recording,
            "session",
            format_args!("external {named}: {problem}"),
        ),
    });
    match serving::run(name, folder, ended) {
        Ok(code) => ExitCode::from(code),
        Err(problem) => {
            process_audit::fail(audit, "serve", format_args!("external {name}: {problem}"));
            ExitCode::FAILURE
        }
    }
}
