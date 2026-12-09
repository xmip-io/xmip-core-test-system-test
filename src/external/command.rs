//! A far end's command line, `xmip-system-test-external`'s
//! (`src/bin/external.rs`): its name and what it was started to do — on one
//! computer a sender or a receiver, on a machine of its own the service
//! that serves, its registration, or the ports it serves on. Split from
//! `program.rs` on 2026-11-22.

use std::path::PathBuf;

use super::program::Port;

/// What one far end was started to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Does {
    /// Drops what it is handed into Receive Locations.
    Sends,
    /// Takes what the Send Ports `ports`, each by its name, folder, node and
    /// path, deliver, into `into`.
    Receives { into: PathBuf, ports: Vec<Port> },
    /// On a machine of its own: serves the roll's sessions, its certificate
    /// in `folder` (`serving.rs`).
    Serves { folder: PathBuf },
    /// Registers itself as the service that serves, its certificate in
    /// `folder`, and starts it.
    Installs { folder: PathBuf },
    /// Says the ports it serves on, which its machine's firewall opens.
    Listens,
}

impl Does {
    /// What it does, in a word, as it declares and audits it.
    #[must_use]
    pub const fn word(&self) -> &'static str {
        match self {
            Self::Sends => "sends",
            Self::Receives { .. } => "receives",
            Self::Serves { .. } => "serves",
            Self::Installs { .. } => "installs",
            Self::Listens => "listens",
        }
    }

    /// What its count of files says, as its stop record says it.
    #[must_use]
    pub const fn counted(&self) -> &'static str {
        match self {
            Self::Sends => "sent",
            Self::Receives { .. } => "received",
            Self::Serves { .. } | Self::Installs { .. } | Self::Listens => "carried",
        }
    }
}

/// A far end's command line: its name, what it does, and whether the
/// Reference Environment's firewall stands before it, as local processes
/// (`crate::external::firewall`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    pub does: Does,
    pub firewall: bool,
}

impl Program {
    /// The command line `arguments`, the program's own name left out:
    /// `--name <name> --sender`, or `--name <name> --receiver --into
    /// <folder>` and `--port <Send Port> <folder> <node> <path>` for each Send
    /// Port, either with `--firewall` behind the firewall; on a
    /// machine of its own `--name <name> --serve` or `--install`, and
    /// `--listening`, each with `--configuration <folder>`, the folder of
    /// its certificate.
    ///
    /// # Errors
    ///
    /// What is missing or not understood, in words.
    pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut arguments = arguments.into_iter();
        let (mut name, mut into, mut folder) = (None, None, None);
        let (mut said, mut ports, mut firewall) = (Vec::new(), Vec::new(), false);
        while let Some(argument) = arguments.next() {
            let mut value = |what: &str| {
                arguments
                    .next()
                    .ok_or_else(|| format!("{argument} takes {what}"))
            };
            match argument.as_str() {
                "--name" => name = Some(value("a name")?),
                "--into" => into = Some(PathBuf::from(value("a folder")?)),
                "--configuration" => folder = Some(PathBuf::from(value("a folder")?)),
                "--port" => {
                    let what = "a Send Port's name, its folder, its node and its path";
                    let (name, folder) = (value(what)?, PathBuf::from(value(what)?));
                    let (node, path) = (value(what)?, value(what)?);
                    ports.push(Port {
                        name,
                        folder,
                        node,
                        path,
                    });
                }
                "--firewall" => firewall = true,
                "--sender" | "--receiver" | "--serve" | "--install" | "--listening" => {
                    said.push(argument);
                }
                other => return Err(format!("{other} is not understood")),
            }
        }
        let does = match (said.as_slice(), into, folder) {
            ([one], None, None) if one == "--sender" && ports.is_empty() => Does::Sends,
            ([one], Some(into), None) if one == "--receiver" => Does::Receives { into, ports },
            ([one], None, Some(folder)) if one == "--serve" => Does::Serves { folder },
            ([one], None, Some(folder)) if one == "--install" => Does::Installs { folder },
            ([one], None, Some(_)) if one == "--listening" => Does::Listens,
            _ => {
                return Err(
                    "a far end is --sender alone, --receiver with --into and its --port, or \
                     --serve, --install or --listening with --configuration"
                        .to_string(),
                );
            }
        };
        let name = match (name, &does) {
            (Some(name), _) => name,
            (None, Does::Listens) => String::new(),
            (None, _) => return Err("--name is missing".to_string()),
        };
        if firewall && !matches!(does, Does::Sends | Does::Receives { .. }) {
            return Err("--firewall stands before a sender or a receiver alone".to_string());
        }
        Ok(Self {
            name,
            does,
            firewall,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_says_a_sender_or_a_receiver_and_nothing_else() {
        let said = |line: &str| Program::parse(line.split(' ').map(str::to_string));
        assert_eq!(
            said("--name a --sender").expect("a sender").does,
            Does::Sends
        );
        let cluster = crate::support::test_cluster();
        let sending = &cluster.with_role("sending").name;
        let receiver = said(&format!(
            "--name b --receiver --into in --port p out {sending} p --firewall"
        ))
        .expect("a receiver");
        assert_eq!(
            receiver.does,
            Does::Receives {
                into: PathBuf::from("in"),
                ports: vec![Port {
                    name: "p".to_string(),
                    folder: PathBuf::from("out"),
                    node: sending.clone(),
                    path: "p".to_string(),
                }],
            }
        );
        assert!(receiver.firewall);
        assert_eq!(
            said("--name c --serve --configuration tls")
                .expect("a far end on a machine of its own")
                .does,
            Does::Serves {
                folder: PathBuf::from("tls")
            }
        );
        assert_eq!(
            said("--configuration tls --listening")
                .expect("its ports")
                .does,
            Does::Listens
        );
        for wrong in [
            "--sender",
            "--name a",
            "--name a --sender --receiver",
            "--name a --x",
            "--name a --serve",
            "--configuration tls --serve",
            "--name a --receiver --into in --port p out",
            "--name c --serve --configuration tls --firewall",
        ] {
            assert!(said(wrong).is_err(), "{wrong}");
        }
    }
}
