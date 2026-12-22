// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading what the host granted, so a module doesn't walk [`Grants`] itself.

use crate::host::{Grants, PortRangeProtocol};
use std::ops::RangeInclusive;

impl Grants {
    /// Whether the host granted this capability.
    pub fn granted(&self, capability: &str) -> bool {
        self.grants.iter().any(|g| g.capability == capability && g.granted)
    }

    /// The port ranges the host granted under a capability such as `network.listen.lan`, for one
    /// protocol. Empty when the capability isn't granted.
    pub fn ports(&self, capability: &str, protocol: PortRangeProtocol) -> Vec<RangeInclusive<u16>> {
        self.grants
            .iter()
            .filter(|g| g.capability == capability && g.granted)
            .flat_map(|g| &g.ports)
            .filter(|r| r.protocol == protocol)
            .filter_map(|r| Some(u16::try_from(r.from).ok()?..=u16::try_from(r.to).ok()?))
            .filter(|r| !r.is_empty())
            .collect()
    }

    /// The first port granted under a capability for one protocol: what a module that asked for
    /// one fixed port binds to. `None` when there is no grant.
    pub fn port(&self, capability: &str, protocol: PortRangeProtocol) -> Option<u16> {
        self.ports(capability, protocol).first().map(|r| *r.start())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{Grant, PortRange};

    fn range(protocol: PortRangeProtocol, from: i64, to: i64) -> PortRange {
        PortRange { protocol, from, to }
    }

    #[test]
    fn a_granted_port_is_read_back_by_protocol() {
        let g = Grants {
            grants: vec![
                Grant {
                    capability: "network.listen.lan".into(),
                    granted: true,
                    ports: vec![range(PortRangeProtocol::Tcp, 8100, 8101), range(PortRangeProtocol::Udp, 9100, 9100)],
                    ..Default::default()
                },
                Grant {
                    capability: "network.listen.local".into(),
                    granted: false,
                    ports: vec![range(PortRangeProtocol::Udp, 7000, 7000)],
                    ..Default::default()
                },
            ],
        };
        assert_eq!(g.port("network.listen.lan", PortRangeProtocol::Udp), Some(9100));
        assert_eq!(g.ports("network.listen.lan", PortRangeProtocol::Tcp), vec![8100..=8101]);
        assert_eq!(g.port("network.listen.local", PortRangeProtocol::Udp), None, "not granted");
        assert_eq!(g.port("network.listen.wan", PortRangeProtocol::Udp), None, "not asked for");
        assert!(g.granted("network.listen.lan") && !g.granted("network.listen.local"));
    }

    #[test]
    fn a_range_outside_the_port_numbers_is_left_out() {
        let g = Grants {
            grants: vec![Grant {
                capability: "c".into(),
                granted: true,
                ports: vec![
                    range(PortRangeProtocol::Udp, -1, 5),
                    range(PortRangeProtocol::Udp, 70000, 70001),
                    range(PortRangeProtocol::Udp, 9, 8),
                ],
                ..Default::default()
            }],
        };
        assert!(g.ports("c", PortRangeProtocol::Udp).is_empty());
    }
}
