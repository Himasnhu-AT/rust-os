//! The strict parsers and the whole stack against frames a real peer (QEMU slirp) produced.
mod common;
use common::slirp::{self, *};
use common::*;
use net::{Event, Stack, arp, dhcp, dns, eth, icmp, ipv4, udp};

fn payload(f: &[u8]) -> &[u8] {
    &f[14..]
}

#[test]
fn every_captured_frame_parses_under_the_strict_parsers() {
    for (name, h) in [("offer", OFFER), ("ack", ACK)] {
        let f = decode(h);
        let (eh, p) = eth::parse(&f).expect(name);
        assert_eq!(eh.dst, net::MAC_BROADCAST);
        let (ih, body) = ipv4::parse(p).expect(name);
        assert_eq!((ih.src, ih.proto), (GW, 17));
        let (uh, d) = udp::parse(body, ih.src, ih.dst).expect(name);
        assert_eq!((uh.src_port, uh.dst_port), (67, 68));
        let m = dhcp::parse(d).expect(name);
        assert_eq!(
            (m.yiaddr, m.server_id, m.mask, m.router, m.dns[0]),
            (IP, Some(GW), Some(MASK), Some(GW), Some(DNS))
        );
        assert_eq!(m.lease_s, Some(86400));
    }
    for h in [ARP_GATEWAY, ARP_DNS] {
        let f = decode(h);
        let (eh, p) = eth::parse(&f).unwrap();
        let a = arp::parse(p).unwrap();
        assert_eq!((eh.dst, a.op, a.tha, a.tpa), (US, 2, US, IP));
    }
    let f = decode(ECHO_REPLY);
    let (_, p) = eth::parse(&f).unwrap();
    let (ih, body) = ipv4::parse(p).unwrap();
    let e = icmp::parse(body).unwrap();
    assert_eq!((ih.src, e.reply, e.id, e.seq), (GW, true, 0x4645, 1));
    let f = decode(DNS_RESPONSE);
    let (_, p) = eth::parse(&f).unwrap();
    let (ih, body) = ipv4::parse(p).unwrap();
    let (uh, d) = udp::parse(body, ih.src, ih.dst).unwrap();
    assert_eq!(uh.src_port, 53);
    let id = u16::from_be_bytes([d[0], d[1]]);
    let a = dns::parse_response(d, id, b"example.com").unwrap();
    assert_ne!(a.addr, [0; 4]);
}

#[test]
fn stack_configures_from_the_real_dhcp_exchange_and_pings_the_real_gateway_reply() {
    let mut s = Stack::new(US, 42);
    let mut sent: Vec<Vec<u8>> = vec![];
    s.poll(0, &mut |f| sent.push(f.to_vec()));
    let discover = sent.pop().expect("DISCOVER");
    let xid = u32::from_be_bytes(
        discover[14 + 20 + 8 + 4..14 + 20 + 8 + 8]
            .try_into()
            .unwrap(),
    );
    // OFFER -> the stack answers with a REQUEST for the offered address from the offering server
    s.rx(5, &slirp::with_xid(&decode(OFFER), xid), &mut |f| {
        sent.push(f.to_vec())
    });
    s.poll(5, &mut |f| sent.push(f.to_vec()));
    let req = sent.pop().expect("REQUEST");
    let m = dhcp::parse(&payload(&req)[20 + 8..]).unwrap();
    assert_eq!(
        (m.msg_type, m.requested_ip, m.server_id),
        (dhcp::REQUEST, Some(IP), Some(GW))
    );
    s.rx(9, &slirp::with_xid(&decode(ACK), xid), &mut |_| {});
    assert!(matches!(s.take_event(), Some(Event::Lease(l)) if l.ip == IP && l.router == Some(GW)));
    assert_eq!(
        (s.ip(), s.gateway(), s.dns_server()),
        (IP, Some(GW), Some(DNS))
    );
    // ping: ARP request first, the captured gateway reply resolves it, then the captured echo reply matches
    s.ping(10, GW, 1000).unwrap();
    sent.clear();
    s.poll(10, &mut |f| sent.push(f.to_vec()));
    assert_eq!(sent.len(), 1);
    assert_eq!(arp::parse(payload(&sent[0])).unwrap().tpa, GW);
    s.rx(11, &decode(ARP_GATEWAY), &mut |_| {});
    sent.clear();
    s.poll(11, &mut |f| sent.push(f.to_vec()));
    assert_eq!(
        sent.len(),
        1,
        "echo request goes out once the gateway is known"
    );
    assert_eq!(sent[0][0..6], GW_MAC);
    s.rx(14, &decode(ECHO_REPLY), &mut |_| {});
    match s.take_event() {
        Some(Event::Ping {
            seq: 1,
            result: Ok(ok),
        }) => assert_eq!((ok.from, ok.rtt_ms), (GW, 3)),
        e => panic!("{e:?}"),
    }
}
