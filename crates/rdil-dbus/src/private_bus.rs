//! A dbus-daemon of its own, for tests (DIL's dbus_test.cpp and linux_services_test.cpp
//! `Daemon`): a session bus nothing else is on, gone when this is dropped. Nothing in an
//! app reaches it.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

pub struct PrivateBus {
    /// what Connection::open takes
    pub address: String,
    child: Child,
}

impl PrivateBus {
    /// None when dbus-daemon is not there or does not start.
    pub fn start() -> Option<PrivateBus> {
        let mut child = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address=1"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let mut line = String::new();
        let read = child.stdout.take().map(|o| BufReader::new(o).read_line(&mut line));
        let address = line.trim().to_string();
        if !matches!(read, Some(Ok(_))) || address.is_empty() {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        Some(PrivateBus { address, child })
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
