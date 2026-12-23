//! Traffic counters of the network interfaces. Listing them is the expensive part of the PC
//! statistics on Windows (it collects addresses, gateways and so on), so that happens now and
//! then; in between only the counters of the known interfaces are read.

use std::time::{Duration, Instant};

use sysinfo::{InterfaceOperationalState, Networks};

use super::calc::{keep_iface, NetInput};

/// A new or removed interface is noticed after this time at the latest.
const LIST_EVERY: Duration = Duration::from_secs(15);

pub struct NetReader {
    nets: Option<Networks>,
    listed: Option<Instant>,
    /// The interfaces that count, with what the system calls them.
    known: Vec<(NetInput, counters::Id)>,
}

impl NetReader {
    pub fn new() -> Self {
        NetReader {
            nets: Networks::new().ok(),
            listed: None,
            known: Vec::new(),
        }
    }

    pub fn read(&mut self) -> Vec<NetInput> {
        let fresh = self.listed.is_some_and(|t| t.elapsed() < LIST_EVERY);
        if !(fresh
            && self
                .known
                .iter_mut()
                .all(|(n, id)| counters::read(id, n).is_some()))
        {
            self.list();
        }
        self.known.iter().map(|(n, _)| n.clone()).collect()
    }

    fn list(&mut self) {
        self.known.clear();
        let Some(nets) = self.nets.as_mut() else {
            return;
        };
        nets.refresh(true);
        self.listed = Some(Instant::now());
        for (name, d) in nets.iter() {
            let input = NetInput {
                name: name.to_string_lossy().into_owned(),
                rx_total: d.total_received(),
                tx_total: d.total_transmitted(),
                up: matches!(
                    d.operational_state(),
                    InterfaceOperationalState::Up | InterfaceOperationalState::Unknown
                ),
                loopback: d.ip_networks().iter().any(|ip| ip.addr.is_loopback()),
            };
            if keep_iface(&input) {
                self.known
                    .push((input.clone(), counters::find(&input.name)));
            }
        }
    }
}

#[cfg(windows)]
mod counters {
    use windows::core::HSTRING;
    use windows::Win32::NetworkManagement::IpHelper::{
        ConvertInterfaceAliasToLuid, GetIfEntry2, MIB_IF_ROW2,
    };
    use windows::Win32::NetworkManagement::Ndis::{IfOperStatusUp, NET_LUID_LH};

    use super::NetInput;

    pub type Id = Option<NET_LUID_LH>;

    pub fn find(name: &str) -> Id {
        let mut luid = NET_LUID_LH::default();
        // SAFETY: a NUL terminated name and a local result.
        unsafe { ConvertInterfaceAliasToLuid(&HSTRING::from(name), &mut luid) }
            .is_ok()
            .then_some(luid)
    }

    /// Update the counters; `None` when the interface has to be looked up again.
    pub fn read(id: &Id, n: &mut NetInput) -> Option<()> {
        let mut row = MIB_IF_ROW2 {
            InterfaceLuid: (*id)?,
            ..Default::default()
        };
        // SAFETY: the row names the interface and receives the answer.
        unsafe { GetIfEntry2(&mut row) }.ok().ok()?;
        if row.OperStatus != IfOperStatusUp {
            return None;
        }
        n.rx_total = row.InOctets;
        n.tx_total = row.OutOctets;
        Some(())
    }
}

/// Elsewhere listing is cheap.
#[cfg(not(windows))]
mod counters {
    pub struct Id;

    pub fn find(_: &str) -> Id {
        Id
    }

    pub fn read(_: &Id, _: &mut super::NetInput) -> Option<()> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_short_way_agrees_with_the_list() {
        let mut r = NetReader::new();
        let first = r.read();
        let listed = r.listed;
        let second = r.read();
        if cfg!(windows) && !first.is_empty() {
            assert_eq!(r.listed, listed, "counters only");
        }
        let names = |v: &[NetInput]| v.iter().map(|n| n.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&first), names(&second));
        for (a, b) in first.iter().zip(&second) {
            assert!(b.rx_total >= a.rx_total && b.tx_total >= a.tx_total);
        }
    }
}
