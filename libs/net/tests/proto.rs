//! Wire-format tests: checksum, Ethernet, ARP, IPv4, ICMP, UDP, virtio-net framing. Each rejection
//! the parsers promise has its own test that fails when the check is removed.
mod common;
use common::*;
use net::{Error, arp, checksum, eth, icmp, ipv4, udp, virtio_net};

#[test]
fn checksum_rfc1071_example() {
    // RFC 1071 section 3: words 0001 f203 f4f5 f6f7 sum to ddf2, complement 220d
    let d = [0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7];
    assert_eq!(checksum::checksum(&d), 0x220d);
}

#[test]
fn checksum_odd_length_pads_with_zero_and_all_ff_is_zero() {
    assert_eq!(checksum::checksum(&[0x12]), !0x1200);
    assert_eq!(checksum::checksum(&[]), 0xffff);
    assert_eq!(checksum::checksum(&[0xff, 0xff, 0xff, 0xff]), 0);
    // a buffer plus its own checksum always verifies to 0
    let mut d = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let c = checksum::checksum(&d);
    d.extend_from_slice(&c.to_be_bytes());
    assert_eq!(checksum::checksum(&d), 0);
}

#[test]
fn checksum_does_not_overflow_on_maximum_input() {
    let d = vec![0xffu8; 65535];
    let _ = checksum::checksum(&d); // would panic in debug builds on u32 overflow
}

#[test]
fn eth_parse_ok_and_errors() {
    let f = eth_frame(US, GW_MAC, 0x0800, &[1, 2, 3]);
    let (h, p) = eth::parse(&f).unwrap();
    assert_eq!(
        (h.dst, h.src, h.ethertype, p),
        (US, GW_MAC, 0x0800, &[1u8, 2, 3][..])
    );
    assert_eq!(eth::parse(&f[..13]).unwrap_err(), Error::Truncated);
    assert_eq!(eth::parse(&[]).unwrap_err(), Error::Truncated);
    // group source address
    let f = eth_frame(US, [1, 0, 0, 0, 0, 0], 0x0800, &[]);
    assert_eq!(eth::parse(&f).unwrap_err(), Error::BadAddress);
    let f = eth_frame(US, net::MAC_BROADCAST, 0x0800, &[]);
    assert_eq!(eth::parse(&f).unwrap_err(), Error::BadAddress);
    // 802.3 length field, VLAN, QinQ
    for ty in [0x0000, 0x05ff, 0x8100, 0x88a8] {
        let f = eth_frame(US, GW_MAC, ty, &[0; 4]);
        assert_eq!(eth::parse(&f).unwrap_err(), Error::Unsupported, "{ty:#x}");
    }
    // IPv6 ethertype parses at this layer (the stack drops it)
    assert!(eth::parse(&eth_frame(US, GW_MAC, 0x86dd, &[])).is_ok());
}

#[test]
fn eth_emit_needs_room() {
    let h = eth::Header {
        dst: US,
        src: GW_MAC,
        ethertype: 0x800,
    };
    assert_eq!(eth::emit(&mut [0; 13], &h).unwrap_err(), Error::NoSpace);
}

fn arp_payload() -> Vec<u8> {
    arp_frame(1, GW_MAC, GW, [0; 6], IP)[14..].to_vec()
}

#[test]
fn arp_roundtrip_and_padding_ignored() {
    let mut p = arp_payload();
    let a = arp::parse(&p).unwrap();
    assert_eq!((a.op, a.sha, a.spa, a.tpa), (1, GW_MAC, GW, IP));
    p.extend_from_slice(&[0; 18]); // Ethernet minimum-size padding
    assert_eq!(arp::parse(&p).unwrap(), a);
}

#[test]
fn arp_rejections() {
    let good = arp_payload();
    assert_eq!(arp::parse(&good[..27]).unwrap_err(), Error::Truncated);
    for (i, v) in [
        (1, 6),
        (0, 1),
        (2, 0x86),
        (3, 0xdd),
        (4, 8),
        (5, 6),
        (7, 3),
        (7, 0),
        (6, 1),
    ] {
        let mut p = good.clone();
        p[i] = v;
        assert_eq!(
            arp::parse(&p).unwrap_err(),
            Error::Unsupported,
            "byte {i}={v}"
        );
    }
    let mut p = good.clone();
    p[8] = 0x01; // group sender hardware address
    assert_eq!(arp::parse(&p).unwrap_err(), Error::BadAddress);
    let mut p = good.clone();
    p[14..18].copy_from_slice(&[255; 4]);
    assert_eq!(arp::parse(&p).unwrap_err(), Error::BadAddress);
    let mut p = good;
    p[14..18].copy_from_slice(&[224, 0, 0, 1]);
    assert_eq!(arp::parse(&p).unwrap_err(), Error::BadAddress);
}

fn ip_good() -> Vec<u8> {
    ip_packet(GW, IP, ipv4::PROTO_UDP, 64, &[9; 12])
}

#[test]
fn ipv4_parse_ok_trims_ethernet_padding() {
    let mut p = ip_good();
    p.extend_from_slice(&[0; 30]);
    let (h, body) = ipv4::parse(&p).unwrap();
    assert_eq!((h.src, h.dst, h.proto, h.ttl), (GW, IP, 17, 64));
    assert_eq!(body, &[9u8; 12][..]);
}

#[test]
fn ipv4_every_header_check_fires() {
    let good = ip_good();
    assert_eq!(ipv4::parse(&good[..19]).unwrap_err(), Error::Truncated);
    // total length longer than the data present
    assert_eq!(
        ipv4::parse(&good[..good.len() - 1]).unwrap_err(),
        Error::Truncated
    );
    let edit = |f: &dyn Fn(&mut Vec<u8>)| {
        let mut p = good.clone();
        f(&mut p);
        fix_ip_checksum(&mut p);
        ipv4::parse(&p).unwrap_err()
    };
    assert_eq!(edit(&|p| p[0] = 0x65), Error::BadVersion);
    assert_eq!(edit(&|p| p[0] = 0x44), Error::BadHeaderLen);
    assert_eq!(edit(&|p| p[0] = 0x4f), Error::Options);
    assert_eq!(edit(&|p| p[0] = 0x46), Error::Options);
    assert_eq!(edit(&|p| p[3] = 19), Error::BadLength);
    assert_eq!(edit(&|p| p[3] = 0), Error::BadLength);
    assert_eq!(edit(&|p| p[6] = 0x20), Error::Fragmented, "MF");
    assert_eq!(edit(&|p| p[7] = 1), Error::Fragmented, "offset 1");
    assert_eq!(
        edit(&|p| {
            p[6] = 0x3f;
            p[7] = 0xff
        }),
        Error::Fragmented
    );
    assert_eq!(edit(&|p| p[6] |= 0x80), Error::BadField, "reserved flag");
    assert_eq!(edit(&|p| p[8] = 0), Error::TtlExpired);
    assert_eq!(
        edit(&|p| p[12..16].copy_from_slice(&[224, 0, 0, 5])),
        Error::BadAddress
    );
    assert_eq!(
        edit(&|p| p[12..16].copy_from_slice(&[255; 4])),
        Error::BadAddress
    );
    assert_eq!(
        edit(&|p| p[12..16].copy_from_slice(&[0; 4])),
        Error::BadAddress
    );
    // bad checksum: change a byte without fixing it
    let mut p = good.clone();
    p[9] ^= 1;
    assert_eq!(ipv4::parse(&p).unwrap_err(), Error::BadChecksum);
    // DF alone is fine
    let mut p = good;
    p[6] = 0x40;
    fix_ip_checksum(&mut p);
    assert!(ipv4::parse(&p).is_ok());
}

#[test]
fn ipv4_fragment_rejected_before_payload_is_looked_at() {
    // a fragment whose payload would otherwise parse as a valid UDP datagram
    let u = udp_datagram(GW, IP, 67, 68, b"x");
    let mut p = ip_packet(GW, IP, ipv4::PROTO_UDP, 64, &u);
    p[6] = 0x20;
    fix_ip_checksum(&mut p);
    assert_eq!(ipv4::parse(&p).unwrap_err(), Error::Fragmented);
}

#[test]
fn ipv4_emit_limits() {
    let h = ipv4::Header {
        src: IP,
        dst: GW,
        proto: 1,
        ttl: 64,
        id: 1,
    };
    let mut b = [0u8; 20];
    assert!(ipv4::emit(&mut b, &h, 1480).is_ok());
    assert_eq!(ipv4::emit(&mut b, &h, 1481).unwrap_err(), Error::BadLength);
    assert_eq!(ipv4::emit(&mut [0; 19], &h, 0).unwrap_err(), Error::NoSpace);
    assert_eq!(b[6], 0x40, "DF set");
}

#[test]
fn icmp_echo_roundtrip_and_errors() {
    let mut b = [0u8; 64];
    let n = icmp::emit(
        &mut b,
        &icmp::Echo {
            reply: false,
            id: 0x1234,
            seq: 9,
            data: b"hello",
        },
    )
    .unwrap();
    let e = icmp::parse(&b[..n]).unwrap();
    assert_eq!(
        (e.reply, e.id, e.seq, e.data),
        (false, 0x1234, 9, &b"hello"[..])
    );
    // checksum
    let mut bad = b[..n].to_vec();
    bad[n - 1] ^= 1;
    assert_eq!(icmp::parse(&bad).unwrap_err(), Error::BadChecksum);
    assert_eq!(icmp::parse(&b[..7]).unwrap_err(), Error::Truncated);
    // non-zero code on an echo
    let mut bad = b[..n].to_vec();
    bad[1] = 1;
    assert_eq!(icmp::parse(&bad).unwrap_err(), Error::BadField);
    // other types (destination unreachable, type 3)
    let mut other = b[..n].to_vec();
    other[0] = 3;
    assert_eq!(icmp::parse(&other).unwrap_err(), Error::Unsupported);
    // payload limit
    let big = vec![0u8; icmp::MAX_ECHO_DATA + 1];
    assert_eq!(
        icmp::emit(
            &mut [0; 2000],
            &icmp::Echo {
                reply: true,
                id: 0,
                seq: 0,
                data: &big
            }
        )
        .unwrap_err(),
        Error::BadLength
    );
    assert_eq!(
        icmp::emit(
            &mut [0; 9],
            &icmp::Echo {
                reply: true,
                id: 0,
                seq: 0,
                data: b"ab"
            }
        )
        .unwrap_err(),
        Error::NoSpace
    );
}

#[test]
fn udp_parse_rules() {
    let good = udp_datagram(GW, IP, 67, 68, b"abc");
    let (h, d) = udp::parse(&good, GW, IP).unwrap();
    assert_eq!((h.src_port, h.dst_port, d), (67, 68, &b"abc"[..]));
    // wrong pseudo-header addresses make the checksum fail
    assert_eq!(
        udp::parse(&good, GW, [10, 0, 2, 16]).unwrap_err(),
        Error::BadChecksum
    );
    // flipped payload bit
    let mut bad = good.clone();
    bad[9] ^= 4;
    assert_eq!(udp::parse(&bad, GW, IP).unwrap_err(), Error::BadChecksum);
    // checksum 0 = none: accepted
    let mut none = good.clone();
    none[6] = 0;
    none[7] = 0;
    assert!(udp::parse(&none, GW, IP).is_ok());
    // length field below header / above data
    let mut l = good.clone();
    l[5] = 7;
    assert_eq!(udp::parse(&l, GW, IP).unwrap_err(), Error::BadLength);
    let mut l = good.clone();
    l[5] = 12;
    assert_eq!(udp::parse(&l, GW, IP).unwrap_err(), Error::Truncated);
    assert_eq!(
        udp::parse(&good[..7], GW, IP).unwrap_err(),
        Error::Truncated
    );
    // trailing bytes beyond the length field (IP padding) are ignored
    let mut pad = good.clone();
    pad.extend_from_slice(&[0xee; 5]);
    assert_eq!(udp::parse(&pad, GW, IP).unwrap().1, b"abc");
    // destination port 0
    let mut z = udp_datagram(GW, IP, 67, 1, b"abc");
    z[2] = 0;
    z[3] = 0;
    z[6] = 0;
    z[7] = 0;
    assert_eq!(udp::parse(&z, GW, IP).unwrap_err(), Error::BadAddress);
}

#[test]
fn udp_emit_never_writes_checksum_zero() {
    // find a datagram whose real checksum is 0 and check that 0xffff is sent instead
    let mut found = false;
    for x in 0..=u16::MAX {
        let d = x.to_be_bytes();
        let u = udp_datagram(GW, IP, 1, 2, &d);
        let c = u16::from_be_bytes([u[6], u[7]]);
        assert_ne!(c, 0);
        found |= c == 0xffff;
        assert!(udp::parse(&u, GW, IP).is_ok());
    }
    assert!(found, "no datagram hit the 0xffff case");
}

#[test]
fn udp_finish_rejects_oversize_and_tiny() {
    let h = udp::Header {
        src_port: 1,
        dst_port: 2,
    };
    assert_eq!(
        udp::finish(&mut [0; 7], GW, IP, &h).unwrap_err(),
        Error::BadLength
    );
    assert_eq!(
        udp::finish(&mut vec![0; 1481], GW, IP, &h).unwrap_err(),
        Error::BadLength
    );
    assert_eq!(
        udp::emit(&mut [0; 8], GW, IP, &h, b"x").unwrap_err(),
        Error::NoSpace
    );
}

#[test]
fn virtio_net_header_rules() {
    assert_eq!(virtio_net::header_len(false), 10);
    assert_eq!(virtio_net::header_len(true), 12);
    let frame = eth_frame(US, GW_MAC, 0x800, &[1, 2, 3, 4]);
    for modern in [false, true] {
        let hl = virtio_net::header_len(modern);
        let mut buf = vec![0u8; 2048];
        buf[hl..hl + frame.len()].copy_from_slice(&frame);
        let used = (hl + frame.len()) as u32;
        assert_eq!(
            virtio_net::rx_frame(&buf, used, modern).unwrap(),
            &frame[..]
        );
        // device-reported length is untrusted
        assert_eq!(
            virtio_net::rx_frame(&buf, 2049, modern).unwrap_err(),
            Error::BadLength
        );
        assert_eq!(
            virtio_net::rx_frame(&buf, u32::MAX, modern).unwrap_err(),
            Error::BadLength
        );
        assert_eq!(
            virtio_net::rx_frame(&buf, (hl + 13) as u32, modern).unwrap_err(),
            Error::Truncated
        );
        assert_eq!(
            virtio_net::rx_frame(&buf, 0, modern).unwrap_err(),
            Error::Truncated
        );
        // header asks for offload we never negotiated
        buf[0] = 1;
        assert_eq!(
            virtio_net::rx_frame(&buf, used, modern).unwrap_err(),
            Error::Unsupported
        );
        buf[0] = 0;
        buf[1] = 1;
        assert_eq!(
            virtio_net::rx_frame(&buf, used, modern).unwrap_err(),
            Error::Unsupported
        );
    }
}
