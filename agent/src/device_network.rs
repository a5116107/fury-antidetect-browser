// SPDX-License-Identifier: AGPL-3.0-or-later
//! Device Ethernet TCP/DNS boundary. No host-route, resolver or direct fallback.
use crate::{
    packet_wire::Wire,
    relay::{Relay, Upstream},
};
use anyhow::{ensure, Result};
use serde::Serialize;
#[cfg(any(target_os="linux",test))]
use serde::Deserialize;
use smoltcp::{
    iface::{Config, Interface, SocketHandle, SocketSet},
    phy::{ChecksumCapabilities, Medium},
    socket::{tcp, udp},
    time::Instant,
    wire::{
        EthernetAddress, EthernetFrame, EthernetProtocol, HardwareAddress, IpAddress, IpCidr, IpEndpoint,
        IpProtocol, Ipv4Address, Ipv4Packet, TcpPacket, TcpRepr,
    },
};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{mpsc, oneshot},
    task::JoinSet,
};

mod dhcp;
pub(crate) mod dns;
#[cfg(test)]
mod tests;
use dns::{question, Resolver};

const FRAME: usize = 1514;
const CONNECTIONS: usize = 64;
const BUFFER: usize = 64 * 1024;
const CHUNK: usize = 8192;
const GATEWAY: Ipv4Address = Ipv4Address::new(10, 0, 2, 2);
const DNS: Ipv4Address = Ipv4Address::new(10, 0, 2, 3);
const GUEST: Ipv4Address = Ipv4Address::new(10, 0, 2, 15);

#[derive(Default, Debug, Serialize)]
pub struct Counters {
    pub frames: u64,
    pub malformed: u64,
    pub tcp: u64,
    pub refused: u64,
    pub dns: u64,
    pub dns_failed: u64,
    pub udp_blocked: u64,
    pub ipv6_blocked: u64,
    pub dhcp: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg(any(target_os="linux",test))]
pub struct Settings {
    proxy_url: String,
    #[serde(default)]
    front_url: Option<String>,
    #[serde(default)]
    dns_url: Option<String>,
    #[serde(default)]
    dns_ca_pem: Option<String>,
}

#[cfg(any(target_os="linux",test))]
impl Settings {
    pub async fn prepare(self) -> Result<(Upstream, Option<Arc<Resolver>>)> {
        let exit = crate::parse_upstream(&self.proxy_url)
            .map_err(|_| anyhow::anyhow!("deviceNetwork.proxyInvalid"))?;
        ensure!(
            matches!(exit, Upstream::Http { .. } | Upstream::Socks5 { .. }),
            "deviceNetwork.proxyInvalid"
        );
        let front = self
            .front_url
            .as_deref()
            .map(crate::parse_upstream)
            .transpose()
            .map_err(|_| anyhow::anyhow!("deviceNetwork.proxyInvalid"))?;
        ensure!(
            front
                .as_ref()
                .is_none_or(|f| matches!(f, Upstream::Http { .. } | Upstream::Socks5 { .. })),
            "deviceNetwork.proxyInvalid"
        );
        let route = exit.with_front(front)?;
        ensure!(
            self.dns_url.is_some() || self.dns_ca_pem.is_none(),
            "deviceNetwork.dnsInvalid"
        );
        let resolver = match self.dns_url {
            Some(url) => Some(Arc::new(
                Resolver::new(route.clone(), &url, self.dns_ca_pem.as_deref()).await?,
            )),
            None => None,
        };
        Ok((route, resolver))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    peer: IpEndpoint,
    target: IpEndpoint,
}
struct Flow {
    key: Key,
    handle: SocketHandle,
    input: Option<mpsc::Sender<Vec<u8>>>,
    abort: tokio::task::AbortHandle,
    pending: Option<(Vec<u8>, usize, oneshot::Sender<()>)>,
    remote_eof: bool,
    last: std::time::Instant,
}
enum Event {
    Data(u64, Vec<u8>, oneshot::Sender<()>),
    Eof(u64),
    Failed(u64),
    Dns(udp::UdpMetadata, Result<Vec<u8>>),
}

async fn pipe(
    id: u64,
    relay: Arc<Relay>,
    key: Key,
    mut input: mpsc::Receiver<Vec<u8>>,
    events: mpsc::Sender<Event>,
) {
    let result = async {
        let host = key.target.addr.to_string();
        let stream =
            tokio::time::timeout(Duration::from_secs(15), relay.dial(&host, key.target.port)).await??;
        let (mut read, mut write) = tokio::io::split(stream);
        let receive = async {
            loop {
                let mut data = vec![0; CHUNK];
                let n = read.read(&mut data).await?;
                if n == 0 {
                    let _ = events.send(Event::Eof(id)).await;
                    break;
                }
                data.truncate(n);
                let (done, got) = oneshot::channel();
                if events.send(Event::Data(id, data, done)).await.is_err() || got.await.is_err() {
                    break;
                }
            }
            Ok::<_, std::io::Error>(())
        };
        let send = async {
            while let Some(data) = input.recv().await {
                tokio::time::timeout(Duration::from_secs(30), write.write_all(&data)).await??;
            }
            write.shutdown().await?;
            Ok::<_, std::io::Error>(())
        };
        tokio::try_join!(receive, send)?;
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if result.is_err() {
        let _ = events.send(Event::Failed(id)).await;
    }
}

enum Packet {
    Drop,
    Forward(Option<Key>),
}

fn classify(frame: &[u8], counts: &mut Counters) -> Result<Packet> {
    let ether = EthernetFrame::new_checked(frame)?;
    match ether.ethertype() {
        EthernetProtocol::Ipv6 => {
            counts.ipv6_blocked += 1;
            return Ok(Packet::Drop);
        }
        EthernetProtocol::Arp => return Ok(Packet::Forward(None)),
        EthernetProtocol::Ipv4 => {}
        _ => return Ok(Packet::Drop),
    }
    let ip = Ipv4Packet::new_checked(ether.payload())?;
    ensure!(
        ip.version() == 4
            && ip.src_addr() == GUEST
            && !ip.more_frags()
            && ip.frag_offset() == 0
            && ip.verify_checksum(),
        "deviceNetwork.packetInvalid"
    );
    match ip.next_header() {
        IpProtocol::Tcp => {
            let packet = TcpPacket::new_checked(ip.payload())?;
            TcpRepr::parse(
                &packet,
                &ip.src_addr().into(),
                &ip.dst_addr().into(),
                &ChecksumCapabilities::default(),
            )?;
            let address: Ipv4Addr = ip.dst_addr();
            if crate::relay::is_local_ip(IpAddr::V4(address))
                || address.is_multicast()
                || address.is_broadcast()
                || packet.dst_port() == 0
            {
                counts.refused += 1;
                return Ok(Packet::Drop);
            }
            counts.tcp += 1;
            Ok(Packet::Forward((packet.syn() && !packet.ack()).then_some(Key {
                peer: (ip.src_addr(), packet.src_port()).into(),
                target: (ip.dst_addr(), packet.dst_port()).into(),
            })))
        }
        IpProtocol::Udp => {
            let packet = smoltcp::wire::UdpPacket::new_checked(ip.payload())?;
            if ip.dst_addr() == DNS && packet.dst_port() == 53 {
                Ok(Packet::Forward(None))
            } else {
                counts.udp_blocked += 1;
                Ok(Packet::Drop)
            }
        }
        _ => Ok(Packet::Drop),
    }
}

async fn read_frames<R: AsyncRead + Unpin>(mut reader: R, send: mpsc::Sender<Result<Vec<u8>>>) -> Result<()> {
    loop {
        let mut header = [0; 4];
        let n = reader.read(&mut header[..1]).await?;
        if n == 0 {
            return Ok(());
        }
        tokio::time::timeout(Duration::from_secs(5), reader.read_exact(&mut header[1..])).await??;
        let length = u32::from_be_bytes(header) as usize;
        ensure!((14..=FRAME).contains(&length), "deviceNetwork.frameInvalid");
        let mut frame = vec![0; length];
        tokio::time::timeout(Duration::from_secs(5), reader.read_exact(&mut frame)).await??;
        if send.send(Ok(frame)).await.is_err() {
            return Ok(());
        }
    }
}

pub async fn serve<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    wire: S,
    route: Upstream,
    resolver: Option<Arc<Resolver>>,
) -> Result<Counters> {
    let proxy = |hop: &Upstream| matches!(hop, Upstream::Http { .. } | Upstream::Socks5 { .. });
    ensure!(
        proxy(&route) || matches!(&route,Upstream::Chained{front,exit} if proxy(front)&&proxy(exit)),
        "deviceNetwork.proxyInvalid"
    );
    let relay = Arc::new(Relay::new(route));
    let (reader, mut writer) = tokio::io::split(wire);
    let (incoming, mut frames) = mpsc::channel(64);
    let (outgoing, mut writes) = mpsc::channel::<Vec<u8>>(64);
    let mut jobs = JoinSet::new();
    jobs.spawn(async move {
        if let Err(error) = read_frames(reader, incoming.clone()).await {
            let _ = incoming.send(Err(error)).await;
        }
    });
    jobs.spawn(async move {
        while let Some(frame) = writes.recv().await {
            if !matches!(
                tokio::time::timeout(Duration::from_secs(10), async {
                    writer.write_u32(frame.len() as u32).await?;
                    writer.write_all(&frame).await
                })
                .await,
                Ok(Ok(()))
            ) {
                break;
            }
        }
    });
    let (events, mut messages) = mpsc::channel(128);
    let mut ethernet = Wire::new(Medium::Ethernet, FRAME);
    ethernet.output_limit = 64;
    let mut config = Config::new(HardwareAddress::Ethernet(EthernetAddress([2, 0, 0, 0, 0, 2])));
    config.random_seed = rand::random();
    let mut iface = Interface::new(config, &mut ethernet, Instant::now());
    iface.set_any_ip(true);
    iface.update_ip_addrs(|ips| {
        ips.push(IpCidr::new(GATEWAY.into(), 24)).unwrap();
        ips.push(IpCidr::new(DNS.into(), 24)).unwrap();
    });
    iface.routes_mut().add_default_ipv4_route(GATEWAY).unwrap();
    let mut sockets = SocketSet::new(Vec::new());
    let mut udp = udp::Socket::new(
        udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 16], vec![0; 65536]),
        udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 16], vec![0; 65536]),
    );
    udp.bind((DNS, 53)).unwrap();
    let dns = sockets.add(udp);
    let mut flows = HashMap::<u64, Flow>::new();
    let mut identity = 0u64;
    let mut pending_dns = 0usize;
    let mut counts = Counters::default();
    let mut tick = tokio::time::interval(Duration::from_millis(10));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let result=async {
        loop{
            tokio::select!{
                frame=frames.recv()=>{let Some(frame)=frame else{break;};let frame=frame?;counts.frames+=1;
                    match dhcp::reply(&frame){Ok(Some(answer))=>{counts.dhcp+=1;if ethernet.outbound.len()<64{ethernet.outbound.push_back(answer);}continue;},Ok(None)=>{},Err(_)=>{counts.malformed+=1;continue;}}
                    match classify(&frame,&mut counts){
                        Ok(Packet::Forward(Some(key))) if !flows.values().any(|f|f.key==key)=>{
                            if flows.len()>=CONNECTIONS{counts.refused+=1;continue;}
                            identity+=1;let id=identity;
                            let mut socket=tcp::Socket::new(tcp::SocketBuffer::new(vec![0;BUFFER]),tcp::SocketBuffer::new(vec![0;BUFFER]));
                            socket.set_timeout(Some(smoltcp::time::Duration::from_secs(120)));socket.listen(key.target).map_err(|_|anyhow::anyhow!("deviceNetwork.packetInvalid"))?;
                            let handle=sockets.add(socket);let (send,recv)=mpsc::channel(4);
                            let abort=jobs.spawn(pipe(id,relay.clone(),key,recv,events.clone()));
                            flows.insert(id,Flow{key,handle,input:Some(send),abort,pending:None,remote_eof:false,last:std::time::Instant::now()});
                        },Ok(Packet::Drop)=>continue,Ok(Packet::Forward(_))=>{},Err(_)=>{counts.malformed+=1;continue;}
                    }
                    ethernet.inbound.push_back(frame);
                },
                event=messages.recv()=>{match event{
                    Some(Event::Data(id,data,ack))=>if let Some(flow)=flows.get_mut(&id){flow.pending=Some((data,0,ack));flow.last=std::time::Instant::now();},
                    Some(Event::Eof(id))=>if let Some(flow)=flows.get_mut(&id){flow.remote_eof=true;},
                    Some(Event::Failed(id))=>if let Some(flow)=flows.get_mut(&id){sockets.get_mut::<tcp::Socket>(flow.handle).abort();counts.refused+=1;},
                    Some(Event::Dns(meta,response))=>{pending_dns=pending_dns.saturating_sub(1);match response{
                        Ok(data)=>{if sockets.get_mut::<udp::Socket>(dns).send_slice(&data,meta).is_err(){counts.dns_failed+=1;}},Err(_)=>counts.dns_failed+=1}},None=>break,
                }},
                _=tick.tick()=>{},
                _=jobs.join_next(),if !jobs.is_empty()=>{},
            }
            iface.poll(Instant::now(),&mut ethernet,&mut sockets);
            while let Some(frame)=ethernet.outbound.pop_front(){tokio::time::timeout(Duration::from_secs(10),outgoing.send(frame)).await
                .map_err(|_|anyhow::anyhow!("deviceNetwork.guestStalled"))?.map_err(|_|anyhow::anyhow!("deviceNetwork.guestClosed"))?;}
            while sockets.get::<udp::Socket>(dns).can_recv(){
                let (data,meta)=sockets.get_mut::<udp::Socket>(dns).recv()?;let data=data.to_vec();counts.dns+=1;
                if meta.endpoint.addr!=IpAddress::Ipv4(GUEST) || pending_dns>=8 || question(&data,false).is_err(){counts.dns_failed+=1;continue;}
                if let Some(resolver)=resolver.clone(){pending_dns+=1;let send=events.clone();jobs.spawn(async move{let answer=resolver.query(data).await;let _=send.send(Event::Dns(meta,answer)).await;});}
                else{counts.dns_failed+=1;}
            }
            let mut finished=Vec::new();
            for (id,flow) in &mut flows{
                let socket=sockets.get_mut::<tcp::Socket>(flow.handle);
                if flow.last.elapsed()>Duration::from_secs(120){socket.abort();}
                if let Some((data,offset,_))=&mut flow.pending{if socket.can_send(){let n=socket.send_slice(&data[*offset..])?;*offset+=n;}
                    if *offset==data.len(){if let Some((_,_,ack))=flow.pending.take(){let _=ack.send(());}}}
                if socket.can_recv(){if let Some(input)=&flow.input{if let Ok(permit)=input.try_reserve(){let mut data=vec![0;CHUNK];let n=socket.recv_slice(&mut data)?;data.truncate(n);permit.send(data);flow.last=std::time::Instant::now();}}}
                if socket.state()==tcp::State::CloseWait&&!socket.can_recv(){flow.input.take();}
                if flow.remote_eof&&flow.pending.is_none(){socket.close();}
                if !socket.is_open()||socket.state()==tcp::State::TimeWait{finished.push(*id);}
            }
            for id in finished{if let Some(flow)=flows.remove(&id){flow.abort.abort();sockets.remove(flow.handle);}}
        }
        Ok::<_,anyhow::Error>(())
    }.await;
    jobs.abort_all();
    while jobs.join_next().await.is_some() {}
    for (_, flow) in flows {
        flow.abort.abort();
    }
    result?;
    Ok(counts)
}

#[cfg(target_os = "linux")]
pub async fn cli(fd: i32) -> Result<()> {
    use std::os::fd::{AsRawFd, FromRawFd};
    ensure!(fd >= 3, "deviceNetwork.fdInvalid");
    let mut body = Vec::new();
    tokio::time::timeout(
        Duration::from_secs(5),
        tokio::io::stdin().take(65537).read_to_end(&mut body),
    ).await??;
    ensure!(body.len() <= 65536, "deviceNetwork.invalid");
    let settings: Settings =
        serde_json::from_slice(&body).map_err(|_| anyhow::anyhow!("deviceNetwork.invalid"))?;
    let (route, resolver) = settings
        .prepare()
        .await
        .map_err(|_| anyhow::anyhow!("deviceNetwork.invalid"))?;
    let socket = unsafe { std::os::unix::net::UnixStream::from_raw_fd(fd) };
    let mut kind: libc::c_int = 0;
    let mut length = std::mem::size_of_val(&kind) as libc::socklen_t;
    ensure!(
        unsafe {
            libc::getsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_TYPE,
                (&mut kind as *mut libc::c_int).cast(),
                &mut length,
            )
        } == 0
            && kind == libc::SOCK_STREAM,
        "deviceNetwork.fdInvalid"
    );
    socket.peer_addr()?;
    socket.set_nonblocking(true)?;
    let result = serve(tokio::net::UnixStream::from_std(socket)?, route, resolver).await?;
    println!("{}", serde_json::to_string(&result)?);
    Ok(())
}
