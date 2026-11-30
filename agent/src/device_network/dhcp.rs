// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;

pub(super) fn reply(frame: &[u8]) -> Result<Option<Vec<u8>>> {
    use smoltcp::wire::{DhcpMessageType, DhcpPacket, DhcpRepr, Ipv4Repr, UdpPacket, UdpRepr};
    let ether = EthernetFrame::new_checked(frame)?;
    if ether.ethertype() != EthernetProtocol::Ipv4 {
        return Ok(None);
    }
    let ip = Ipv4Packet::new_checked(ether.payload())?;
    if ip.next_header() != IpProtocol::Udp {
        return Ok(None);
    }
    let udp = UdpPacket::new_checked(ip.payload())?;
    if udp.src_port() != 68 || udp.dst_port() != 67 {
        return Ok(None);
    }
    Ipv4Repr::parse(&ip, &ChecksumCapabilities::default())?;
    UdpRepr::parse(
        &udp,
        &ip.src_addr().into(),
        &ip.dst_addr().into(),
        &ChecksumCapabilities::default(),
    )?;
    let packet = DhcpPacket::new_checked(udp.payload())?;
    let mut request = DhcpRepr::parse(&packet)?;
    ensure!(
        request.client_hardware_address == ether.src_addr() && request.relay_agent_ip.is_unspecified(),
        "deviceNetwork.dhcpInvalid"
    );
    if request.server_identifier.is_some_and(|ip| ip != GATEWAY) {
        return Ok(None);
    }
    let message = match request.message_type {
        DhcpMessageType::Discover => DhcpMessageType::Offer,
        DhcpMessageType::Request if request.requested_ip.unwrap_or(request.client_ip) == GUEST => {
            DhcpMessageType::Ack
        }
        DhcpMessageType::Inform if request.client_ip == GUEST => DhcpMessageType::Ack,
        _ => return Ok(None),
    };
    request.message_type = message;
    request.your_ip = GUEST;
    request.server_ip = GATEWAY;
    request.server_identifier = Some(GATEWAY);
    request.router = Some(GATEWAY);
    request.subnet_mask = Some(Ipv4Address::new(255, 255, 255, 0));
    request.dns_servers = Some([DNS].into_iter().collect());
    request.lease_duration = Some(3600);
    request.renew_duration = Some(1800);
    request.rebind_duration = Some(3150);
    request.requested_ip = None;
    request.parameter_request_list = None;
    request.additional_options = &[];
    request.max_size = None;
    let length = request.buffer_len().max(300);
    let mut frame = vec![0; 14 + 20 + 8 + length];
    let mut ethernet = EthernetFrame::new_unchecked(&mut frame[..]);
    ethernet.set_dst_addr(EthernetAddress::BROADCAST);
    ethernet.set_src_addr(EthernetAddress([2, 0, 0, 0, 0, 2]));
    ethernet.set_ethertype(EthernetProtocol::Ipv4);
    let mut ip = Ipv4Packet::new_unchecked(ethernet.payload_mut());
    Ipv4Repr {
        src_addr: GATEWAY,
        dst_addr: Ipv4Address::BROADCAST,
        next_header: IpProtocol::Udp,
        payload_len: 8 + length,
        hop_limit: 64,
    }
    .emit(&mut ip, &ChecksumCapabilities::default());
    let mut udp = UdpPacket::new_unchecked(ip.payload_mut());
    UdpRepr {
        src_port: 67,
        dst_port: 68,
    }
    .emit(
        &mut udp,
        &GATEWAY.into(),
        &Ipv4Address::BROADCAST.into(),
        length,
        |payload| {
            request
                .emit(&mut DhcpPacket::new_unchecked(payload))
                .expect("bounded DHCP reply")
        },
        &ChecksumCapabilities::default(),
    );
    Ok(Some(frame))
}
