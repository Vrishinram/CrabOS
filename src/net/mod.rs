use alloc::vec;
use alloc::vec::Vec;

use crate::arch::pit;
use crate::drivers::e1000;
use crate::sync::IrqSpinLock;
use crate::task::executor::sleep_ms;
use crate::kprintln;

pub const LOCAL_IP: [u8; 4] = [10, 0, 2, 15];
pub const SUBNET_MASK: [u8; 4] = [255, 255, 255, 0];
pub const GATEWAY_IP: [u8; 4] = [10, 0, 2, 2];

const ETH_TYPE_ARP: u16 = 0x0806;
const ETH_TYPE_IPV4: u16 = 0x0800;
const IP_PROTO_ICMP: u8 = 1;

#[derive(Clone, Copy)]
struct ArpEntry {
    ip: [u8; 4],
    mac: [u8; 6],
}

#[derive(Clone, Copy)]
struct PingReply {
    seq: u16,
    src_ip: [u8; 4],
    ttl: u8,
    bytes: usize,
    recv_ms: u64,
}

struct NetState {
    arp: Vec<ArpEntry>,
    last_reply: Option<PingReply>,
}

static NET: IrqSpinLock<NetState> = IrqSpinLock::new(NetState {
    arp: Vec::new(),
    last_reply: None,
});

#[inline]
fn be_u16(b: &[u8], off: usize) -> u16 {
    u16::from_be_bytes([b[off], b[off + 1]])
}

fn internet_checksum(data: &[u8]) -> u16 {
    let mut sum = 0u32;
    let mut i = 0usize;
    while i + 1 < data.len() {
        sum += u16::from_be_bytes([data[i], data[i + 1]]) as u32;
        i += 2;
    }
    if i < data.len() {
        sum += (data[i] as u32) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

fn arp_insert(ip: [u8; 4], mac: [u8; 6]) {
    let mut st = NET.lock();
    if let Some(entry) = st.arp.iter_mut().find(|e| e.ip == ip) {
        entry.mac = mac;
    } else {
        if st.arp.len() >= 32 {
            st.arp.remove(0);
        }
        st.arp.push(ArpEntry { ip, mac });
    }
}

fn arp_lookup(ip: [u8; 4]) -> Option<[u8; 6]> {
    NET.lock().arp.iter().find(|e| e.ip == ip).map(|e| e.mac)
}

pub fn arp_table() -> Vec<([u8; 4], [u8; 6])> {
    NET.lock().arp.iter().map(|e| (e.ip, e.mac)).collect()
}

fn send_arp_request(target_ip: [u8; 4]) {
    let Some(my_mac) = e1000::mac() else {
        return;
    };
    let mut pkt = [0u8; 42];
    pkt[0..6].fill(0xFF); // Broadcast
    pkt[6..12].copy_from_slice(&my_mac);
    pkt[12..14].copy_from_slice(&ETH_TYPE_ARP.to_be_bytes());
    pkt[14..16].copy_from_slice(&1u16.to_be_bytes()); // HTYPE Ethernet
    pkt[16..18].copy_from_slice(&ETH_TYPE_IPV4.to_be_bytes());
    pkt[18] = 6; // HLEN
    pkt[19] = 4; // PLEN
    pkt[20..22].copy_from_slice(&1u16.to_be_bytes()); // Request
    pkt[22..28].copy_from_slice(&my_mac);
    pkt[28..32].copy_from_slice(&LOCAL_IP);
    pkt[32..38].fill(0);
    pkt[38..42].copy_from_slice(&target_ip);
    let _ = e1000::send_frame(&pkt);
}

fn send_arp_reply(dst_mac: [u8; 6], dst_ip: [u8; 4]) {
    let Some(my_mac) = e1000::mac() else {
        return;
    };
    let mut pkt = [0u8; 42];
    pkt[0..6].copy_from_slice(&dst_mac);
    pkt[6..12].copy_from_slice(&my_mac);
    pkt[12..14].copy_from_slice(&ETH_TYPE_ARP.to_be_bytes());
    pkt[14..16].copy_from_slice(&1u16.to_be_bytes());
    pkt[16..18].copy_from_slice(&ETH_TYPE_IPV4.to_be_bytes());
    pkt[18] = 6;
    pkt[19] = 4;
    pkt[20..22].copy_from_slice(&2u16.to_be_bytes()); // Reply
    pkt[22..28].copy_from_slice(&my_mac);
    pkt[28..32].copy_from_slice(&LOCAL_IP);
    pkt[32..38].copy_from_slice(&dst_mac);
    pkt[38..42].copy_from_slice(&dst_ip);
    let _ = e1000::send_frame(&pkt);
}

fn send_icmp_packet(dst_mac: [u8; 6], dst_ip: [u8; 4], icmp_type: u8, id: u16, seq: u16, payload: &[u8]) {
    let Some(my_mac) = e1000::mac() else {
        return;
    };
    let icmp_len = 8 + payload.len();
    let ip_len = 20 + icmp_len;
    let total_len = 14 + ip_len;
    let mut pkt = vec![0u8; total_len];

    // Ethernet II
    pkt[0..6].copy_from_slice(&dst_mac);
    pkt[6..12].copy_from_slice(&my_mac);
    pkt[12..14].copy_from_slice(&ETH_TYPE_IPV4.to_be_bytes());

    // IPv4 Header
    pkt[14] = 0x45; // v4, IHL=5
    pkt[15] = 0;
    pkt[16..18].copy_from_slice(&(ip_len as u16).to_be_bytes());
    pkt[18..20].copy_from_slice(&seq.to_be_bytes());
    pkt[20..22].copy_from_slice(&0u16.to_be_bytes());
    pkt[22] = 64; // TTL
    pkt[23] = IP_PROTO_ICMP;
    pkt[26..30].copy_from_slice(&LOCAL_IP);
    pkt[30..34].copy_from_slice(&dst_ip);
    let ip_csum = internet_checksum(&pkt[14..34]);
    pkt[24..26].copy_from_slice(&ip_csum.to_be_bytes());

    // ICMP
    pkt[34] = icmp_type;
    pkt[35] = 0;
    pkt[38..40].copy_from_slice(&id.to_be_bytes());
    pkt[40..42].copy_from_slice(&seq.to_be_bytes());
    pkt[42..42 + payload.len()].copy_from_slice(payload);
    let icmp_csum = internet_checksum(&pkt[34..34 + icmp_len]);
    pkt[36..38].copy_from_slice(&icmp_csum.to_be_bytes());

    let _ = e1000::send_frame(&pkt);
}

pub fn poll() {
    while let Some(frame) = e1000::recv_frame() {
        if frame.len() < 14 {
            continue;
        }
        let eth_type = be_u16(&frame, 12);
        match eth_type {
            ETH_TYPE_ARP if frame.len() >= 42 => {
                let op = be_u16(&frame, 20);
                let mut sender_mac = [0u8; 6];
                sender_mac.copy_from_slice(&frame[22..28]);
                let mut sender_ip = [0u8; 4];
                sender_ip.copy_from_slice(&frame[28..32]);
                let mut target_ip = [0u8; 4];
                target_ip.copy_from_slice(&frame[38..42]);

                arp_insert(sender_ip, sender_mac);
                if op == 1 && target_ip == LOCAL_IP {
                    send_arp_reply(sender_mac, sender_ip);
                }
            }
            ETH_TYPE_IPV4 if frame.len() >= 34 => {
                let ihl = ((frame[14] & 0x0F) as usize) * 4;
                if ihl < 20 || frame.len() < 14 + ihl + 8 {
                    continue;
                }
                let proto = frame[23];
                if proto != IP_PROTO_ICMP {
                    continue;
                }
                let ttl = frame[22];
                let mut src_ip = [0u8; 4];
                src_ip.copy_from_slice(&frame[26..30]);
                let mut dst_ip = [0u8; 4];
                dst_ip.copy_from_slice(&frame[30..34]);
                let mut src_mac = [0u8; 6];
                src_mac.copy_from_slice(&frame[6..12]);
                arp_insert(src_ip, src_mac);

                let ip_total = be_u16(&frame, 16) as usize;
                let icmp_off = 14 + ihl;
                let icmp_end = (14 + ip_total).min(frame.len());
                if icmp_end < icmp_off + 8 {
                    continue;
                }
                let icmp = &frame[icmp_off..icmp_end];
                let icmp_type = icmp[0];
                let id = be_u16(icmp, 4);
                let seq = be_u16(icmp, 6);
                let payload = &icmp[8..];

                if icmp_type == 8 && dst_ip == LOCAL_IP {
                    send_icmp_packet(src_mac, src_ip, 0, id, seq, payload);
                } else if icmp_type == 0 && id == 0x4352 {
                    NET.lock().last_reply = Some(PingReply {
                        seq,
                        src_ip,
                        ttl,
                        bytes: icmp.len(),
                        recv_ms: pit::uptime_ms(),
                    });
                }
            }
            _ => {}
        }
    }
}

fn next_hop(target_ip: [u8; 4]) -> [u8; 4] {
    let same_subnet = (0..4).all(|i| (target_ip[i] & SUBNET_MASK[i]) == (LOCAL_IP[i] & SUBNET_MASK[i]));
    if same_subnet { target_ip } else { GATEWAY_IP }
}

fn resolve_arp(ip: [u8; 4], timeout_ms: u64) -> Option<[u8; 6]> {
    if let Some(m) = arp_lookup(ip) {
        return Some(m);
    }
    let start = pit::uptime_ms();
    let mut last_send = 0u64;
    while pit::uptime_ms().saturating_sub(start) < timeout_ms {
        let now = pit::uptime_ms();
        if last_send == 0 || now.saturating_sub(last_send) >= 250 {
            send_arp_request(ip);
            last_send = now;
        }
        poll();
        if let Some(m) = arp_lookup(ip) {
            return Some(m);
        }
        core::hint::spin_loop();
    }
    None
}

pub fn parse_ipv4(s: &str) -> Option<[u8; 4]> {
    let mut parts = s.split('.');
    let a = parts.next()?.parse::<u8>().ok()?;
    let b = parts.next()?.parse::<u8>().ok()?;
    let c = parts.next()?.parse::<u8>().ok()?;
    let d = parts.next()?.parse::<u8>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some([a, b, c, d])
}

pub fn ping(target_ip: [u8; 4], count: u16, quiet: bool) -> Result<(u16, u16), &'static str> {
    if !e1000::is_present() {
        return Err("no Intel e1000 NIC detected");
    }
    let hop = next_hop(target_ip);
    let mac = resolve_arp(hop, 1500).ok_or("ARP timeout resolving next hop")?;

    let payload = b"CrabOS-ICMP-Echo-v1.0-PureRust!!";
    let mut received = 0u16;

    for seq in 1..=count {
        NET.lock().last_reply = None;
        let t0 = pit::uptime_ms();
        send_icmp_packet(mac, target_ip, 8, 0x4352, seq, payload);

        let mut got = None;
        while pit::uptime_ms().saturating_sub(t0) < 1200 {
            poll();
            if let Some(r) = NET.lock().last_reply.take() {
                if r.seq == seq {
                    got = Some(r);
                    break;
                }
            }
            core::hint::spin_loop();
        }

        if let Some(r) = got {
            received += 1;
            if !quiet {
                let rtt = r.recv_ms.saturating_sub(t0);
                kprintln!(
                    "{} bytes from {}.{}.{}.{}: icmp_seq={} ttl={} time={} ms",
                    r.bytes,
                    r.src_ip[0], r.src_ip[1], r.src_ip[2], r.src_ip[3],
                    r.seq,
                    r.ttl,
                    rtt
                );
            }
        } else if !quiet {
            kprintln!("Request timed out for icmp_seq={}", seq);
        }
    }

    Ok((count, received))
}

pub async fn net_task() {
    loop {
        sleep_ms(50).await;
        if e1000::is_present() {
            poll();
        }
    }
}
