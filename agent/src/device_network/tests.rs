// SPDX-License-Identifier: AGPL-3.0-or-later

use super::*;
fn query() -> Vec<u8> {
    let mut q = vec![1, 2, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 4];
    q.extend_from_slice(b"fury");
    q.extend_from_slice(&[7]);
    q.extend_from_slice(b"invalid");
    q.extend_from_slice(&[0, 0, 1, 0, 1]);
    q
}
#[test]
fn dns_question_is_bounded_and_refuses_reply_injection_or_compression() {
    let q = query();
    assert!(question(&q, false).is_ok());
    let mut reply = q.clone();
    reply[2] |= 0x80;
    assert!(question(&reply, true).is_ok());
    assert!(question(&reply, false).is_err());
    let mut q = q.clone();
    q[12] = 192;
    assert!(question(&q, false).is_err());
    assert!(question(&[0; 5000], false).is_err());
    assert!(question(&[], false).is_err());
}
#[tokio::test]
async fn direct_proxy_and_invalid_dns_never_create_a_route() {
    for input in [
        serde_json::json!({"proxy_url":"direct"}),
        serde_json::json!({"proxy_url":"http://127.0.0.1:9","dns_url":"http://dns.invalid"}),
        serde_json::json!({"proxy_url":"http://127.0.0.1:9","dns_url":"https://user:secret@dns.invalid"}),
    ] {
        assert!(serde_json::from_value::<Settings>(input)
            .unwrap()
            .prepare()
            .await
            .is_err());
    }
}
#[tokio::test]
async fn malformed_frame_ends_without_detached_workers() {
    let (mut client, server) = tokio::io::duplex(64);
    let task = tokio::spawn(serve(
        server,
        Upstream::Http {
            host: "127.0.0.1".into(),
            port: 9,
            auth: None,
            tls: false,
        },
        None,
    ));
    client.write_u32(65537).await.unwrap();
    drop(client);
    assert!(tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap()
        .is_err());
}
async fn guest_transfer(fail: bool) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let uploaded = vec![b'U'; 384 * 1024];
    let expected = vec![b'R'; 384 * 1024];
    let sent = uploaded.clone();
    let answer = expected.clone();
    let origin = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut b = [0];
            stream.read_exact(&mut b).await.unwrap();
            head.push(b[0]);
        }
        assert!(head.starts_with(b"CONNECT 203.0.113.81:8080 HTTP/1.1"));
        if fail {
            stream
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n")
                .await
                .unwrap();
            return;
        }
        stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
        let mut body = Vec::new();
        stream.read_to_end(&mut body).await.unwrap();
        assert_eq!(body, sent, "Guest half-close preserves every upload byte");
        stream.write_all(&answer).await.unwrap();
        stream.shutdown().await.unwrap();
    });
    let (guest, server) = tokio::io::duplex(256 * 1024);
    let adapter = tokio::spawn(serve(
        server,
        Upstream::Http {
            host: "127.0.0.1".into(),
            port,
            auth: None,
            tls: false,
        },
        None,
    ));
    let (reader, mut writer) = tokio::io::split(guest);
    let (send, mut incoming) = mpsc::channel(64);
    let reader = tokio::spawn(read_frames(reader, send));
    let mut wire = Wire::new(Medium::Ethernet, FRAME);
    let mut iface = Interface::new(
        Config::new(HardwareAddress::Ethernet(EthernetAddress([
            0x52, 0x54, 0, 0x12, 0x34, 0x56,
        ]))),
        &mut wire,
        Instant::now(),
    );
    iface.update_ip_addrs(|ips| {
        ips.push(IpCidr::new(GUEST.into(), 24)).unwrap();
    });
    iface.routes_mut().add_default_ipv4_route(GATEWAY).unwrap();
    let mut sockets = SocketSet::new(Vec::new());
    let socket = tcp::Socket::new(
        tcp::SocketBuffer::new(vec![0; BUFFER]),
        tcp::SocketBuffer::new(vec![0; BUFFER]),
    );
    let handle = sockets.add(socket);
    sockets
        .get_mut::<tcp::Socket>(handle)
        .connect(iface.context(), (Ipv4Address::new(203, 0, 113, 81), 8080), 40000)
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    let mut offset = 0;
    let mut received = Vec::new();
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "Synthetic TCP transfer completes under bounded time"
        );
        while let Ok(frame) = incoming.try_recv() {
            wire.inbound.push_back(frame.unwrap());
        }
        iface.poll(Instant::now(), &mut wire, &mut sockets);
        while let Some(frame) = wire.outbound.pop_front() {
            writer.write_u32(frame.len() as u32).await.unwrap();
            writer.write_all(&frame).await.unwrap();
        }
        let socket = sockets.get_mut::<tcp::Socket>(handle);
        if !fail && socket.can_send() && offset < uploaded.len() {
            offset += socket.send_slice(&uploaded[offset..]).unwrap();
        }
        if !fail && offset == uploaded.len() {
            socket.close();
        }
        if socket.can_recv() {
            let mut data = vec![0; CHUNK];
            let n = socket.recv_slice(&mut data).unwrap();
            received.extend_from_slice(&data[..n]);
        }
        if fail && !socket.is_open() {
            break;
        }
        if !fail && received.len() == expected.len() {
            assert_eq!(
                received, expected,
                "Backpressure retains full response after client FIN"
            );
            break;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    writer.shutdown().await.unwrap();
    drop(writer);
    let stats = tokio::time::timeout(Duration::from_secs(2), adapter)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    reader.abort();
    let _ = reader.await;
    tokio::time::timeout(Duration::from_secs(2), origin)
        .await
        .unwrap()
        .unwrap();
    assert!(stats.tcp > 0);
    if fail {
        assert_eq!(stats.refused, 1);
    }
}
#[tokio::test]
async fn real_stream_half_close_and_large_bidirectional_backpressure_are_lossless() {
    guest_transfer(false).await;
}
#[tokio::test]
async fn rejected_proxy_resets_the_guest_without_a_direct_retry() {
    guest_transfer(true).await;
}
#[tokio::test(start_paused = true)]
async fn partial_frame_times_out_and_releases_reader() {
    let (mut client, server) = tokio::io::duplex(64);
    let task = tokio::spawn(serve(
        server,
        Upstream::Http {
            host: "127.0.0.1".into(),
            port: 9,
            auth: None,
            tls: false,
        },
        None,
    ));
    client.write_all(&[0]).await.unwrap();
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(6)).await;
    assert!(task.await.unwrap().is_err());
}
#[tokio::test]
async fn absent_dns_service_drops_queries_without_opening_the_proxy() {
    let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (guest, server) = tokio::io::duplex(65536);
    let task = tokio::spawn(serve(
        server,
        Upstream::Http {
            host: "127.0.0.1".into(),
            port: proxy.local_addr().unwrap().port(),
            auth: None,
            tls: false,
        },
        None,
    ));
    let (reader, mut writer) = tokio::io::split(guest);
    let (send, mut input) = mpsc::channel(32);
    let read = tokio::spawn(read_frames(reader, send));
    let mut wire = Wire::new(Medium::Ethernet, FRAME);
    let mut iface = Interface::new(
        Config::new(HardwareAddress::Ethernet(EthernetAddress([
            0x52, 0x54, 0, 0x12, 0x34, 0x56,
        ]))),
        &mut wire,
        Instant::now(),
    );
    iface.update_ip_addrs(|ips| {
        ips.push(IpCidr::new(GUEST.into(), 24)).unwrap();
    });
    let mut sockets = SocketSet::new(Vec::new());
    let mut socket = udp::Socket::new(
        udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 4], vec![0; 4096]),
        udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 4], vec![0; 4096]),
    );
    socket.bind(53000).unwrap();
    socket.send_slice(&query(), (DNS, 53)).unwrap();
    let dns = sockets.add(socket);
    let deadline = std::time::Instant::now() + Duration::from_millis(200);
    while std::time::Instant::now() < deadline {
        while let Ok(frame) = input.try_recv() {
            wire.inbound.push_back(frame.unwrap());
        }
        iface.poll(Instant::now(), &mut wire, &mut sockets);
        while let Some(frame) = wire.outbound.pop_front() {
            writer.write_u32(frame.len() as u32).await.unwrap();
            writer.write_all(&frame).await.unwrap();
        }
        assert!(!sockets.get::<udp::Socket>(dns).can_recv());
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    writer.shutdown().await.unwrap();
    drop(writer);
    let stats = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    read.abort();
    let _ = read.await;
    assert_eq!(stats.dns, 1);
    assert_eq!(stats.dns_failed, 1);
    assert!(tokio::time::timeout(Duration::from_millis(20), proxy.accept())
        .await
        .is_err());
}
#[test]
fn dhcp_offer_and_ack_pin_gateway_dns_and_the_guest_address() {
    use smoltcp::wire::{DhcpMessageType, DhcpPacket, DhcpRepr, Ipv4Repr, UdpPacket, UdpRepr};
    let mac = EthernetAddress([0x52, 0x54, 0, 0x12, 0x34, 0x56]);
    let mut request = DhcpRepr {
        message_type: DhcpMessageType::Discover,
        transaction_id: 0x12345678,
        secs: 0,
        client_hardware_address: mac,
        client_ip: Ipv4Address::UNSPECIFIED,
        your_ip: Ipv4Address::UNSPECIFIED,
        server_ip: Ipv4Address::UNSPECIFIED,
        router: None,
        subnet_mask: None,
        relay_agent_ip: Ipv4Address::UNSPECIFIED,
        broadcast: true,
        requested_ip: None,
        client_identifier: Some(mac),
        server_identifier: None,
        parameter_request_list: Some(&[1, 3, 6]),
        dns_servers: None,
        max_size: Some(1400),
        lease_duration: None,
        renew_duration: None,
        rebind_duration: None,
        additional_options: &[],
    };
    let frame = |request: &DhcpRepr| {
        let len = request.buffer_len().max(300);
        let mut data = vec![0; 14 + 20 + 8 + len];
        let mut ether = EthernetFrame::new_unchecked(&mut data[..]);
        ether.set_src_addr(mac);
        ether.set_dst_addr(EthernetAddress::BROADCAST);
        ether.set_ethertype(EthernetProtocol::Ipv4);
        let mut ip = Ipv4Packet::new_unchecked(ether.payload_mut());
        Ipv4Repr {
            src_addr: Ipv4Address::UNSPECIFIED,
            dst_addr: Ipv4Address::BROADCAST,
            next_header: IpProtocol::Udp,
            payload_len: 8 + len,
            hop_limit: 64,
        }
        .emit(&mut ip, &ChecksumCapabilities::default());
        UdpRepr {
            src_port: 68,
            dst_port: 67,
        }
        .emit(
            &mut UdpPacket::new_unchecked(ip.payload_mut()),
            &Ipv4Address::UNSPECIFIED.into(),
            &Ipv4Address::BROADCAST.into(),
            len,
            |payload| request.emit(&mut DhcpPacket::new_unchecked(payload)).unwrap(),
            &ChecksumCapabilities::default(),
        );
        data
    };
    for message in [DhcpMessageType::Discover, DhcpMessageType::Request] {
        request.message_type = message;
        if message == DhcpMessageType::Request {
            request.requested_ip = Some(GUEST);
            request.server_identifier = Some(GATEWAY);
        }
        let bytes = frame(&request);
        let answer = dhcp::reply(&bytes).unwrap().unwrap();
        let ether = EthernetFrame::new_checked(&answer[..]).unwrap();
        let ip = Ipv4Packet::new_checked(ether.payload()).unwrap();
        let udp = UdpPacket::new_checked(ip.payload()).unwrap();
        let packet = DhcpPacket::new_checked(udp.payload()).unwrap();
        let reply = DhcpRepr::parse(&packet).unwrap();
        assert_eq!(reply.transaction_id, request.transaction_id);
        assert_eq!(reply.client_hardware_address, mac);
        assert_eq!(reply.your_ip, GUEST);
        assert_eq!(reply.router, Some(GATEWAY));
        assert_eq!(reply.dns_servers.unwrap().as_slice(), &[DNS]);
        assert_eq!(
            reply.message_type,
            if message == DhcpMessageType::Discover {
                DhcpMessageType::Offer
            } else {
                DhcpMessageType::Ack
            }
        );
    }
    request.requested_ip = Some(Ipv4Address::new(10, 0, 2, 99));
    assert!(dhcp::reply(&frame(&request)).unwrap().is_none());
    request.requested_ip = Some(GUEST);
    request.server_identifier = Some(Ipv4Address::new(10, 0, 2, 99));
    assert!(dhcp::reply(&frame(&request)).unwrap().is_none());
}
