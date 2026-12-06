//! DNS query building, strict response parsing and the resolver's retry logic.
mod common;
use common::*;
use net::Error;
use net::dns::{self, Resolver};

const NAME: &str = "example.com";
const OK: u16 = 0x8180;

fn a(ip: [u8; 4]) -> Vec<u8> {
    ip.to_vec()
}

#[test]
fn query_bytes_match_the_rfc_layout() {
    let mut b = [0u8; 64];
    let n = dns::build_query(&mut b, 0xbeef, b"example.com").unwrap();
    let want: Vec<u8> = [
        &[0xbe, 0xef, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0][..],
        &[
            7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 3, b'c', b'o', b'm', 0, 0, 1, 0, 1,
        ][..],
    ]
    .concat();
    assert_eq!(&b[..n], &want[..]);
    // trailing dot is the same name
    let mut c = [0u8; 64];
    assert_eq!(
        dns::build_query(&mut c, 0xbeef, b"example.com.").unwrap(),
        n
    );
    assert_eq!(b[..n], c[..n]);
    assert_eq!(
        dns::build_query(&mut [0u8; 20], 1, b"example.com").unwrap_err(),
        Error::NoSpace
    );
}

#[test]
fn names_are_validated() {
    let long_label = "a".repeat(64);
    let ok_label = "a".repeat(63);
    let long_name = format!("{0}.{0}.{0}.{0}", "a".repeat(62)); // 251 chars
    let too_long = format!("{long_name}.bc"); // 254
    for bad in [
        "",
        ".",
        "..",
        "a..b",
        ".a",
        "a b",
        "a/b",
        "a\u{e9}.com",
        "a\0b",
        &long_label,
        &too_long,
    ] {
        assert_eq!(
            dns::validate_name(bad.as_bytes()),
            Err(Error::BadName),
            "{bad:?}"
        );
    }
    for good in [
        "a",
        "a.b",
        "my-host_1.example.com",
        &ok_label,
        &long_name,
        "x.",
        "1.2.3.4",
    ] {
        assert!(dns::validate_name(good.as_bytes()).is_ok(), "{good:?}");
    }
}

#[test]
fn simple_answer() {
    let r = dns_response(7, OK, NAME, &[(PTR_Q, 1, a([93, 184, 216, 34]))]);
    let ans = dns::parse_response(&r, 7, NAME.as_bytes()).unwrap();
    assert_eq!((ans.addr, ans.ttl), ([93, 184, 216, 34], 300));
}

#[test]
fn case_insensitive_and_cname_chain() {
    let r = dns_response(7, OK, "ExAmPle.COM", &[(PTR_Q, 1, a([1, 2, 3, 4]))]);
    assert_eq!(
        dns::parse_response(&r, 7, b"example.com").unwrap().addr,
        [1, 2, 3, 4]
    );
    // example.com CNAME www.example.net ; www.example.net A 9.9.9.9
    let target: Vec<u8> = vec![
        3, b'w', b'w', b'w', 7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 3, b'n', b'e', b't', 0,
    ];
    let r = dns_response(
        7,
        OK,
        NAME,
        &[(PTR_Q, 5, target.clone()), (&target, 1, a([9, 9, 9, 9]))],
    );
    assert_eq!(
        dns::parse_response(&r, 7, NAME.as_bytes()).unwrap().addr,
        [9, 9, 9, 9]
    );
    // an A record for an unrelated name is not an answer
    let r = dns_response(7, OK, NAME, &[(&target, 1, a([9, 9, 9, 9]))]);
    assert_eq!(
        dns::parse_response(&r, 7, NAME.as_bytes()).unwrap_err(),
        Error::NoAddress
    );
}

#[test]
fn cname_loop_is_bounded() {
    // the name is its own alias, repeated more than MAX_CNAME times
    let one = (PTR_Q, 5u16, vec![0xc0, 12]);
    let ans: Vec<_> = (0..20).map(|_| one.clone()).collect();
    let r = dns_response(7, OK, NAME, &ans);
    assert_eq!(
        dns::parse_response(&r, 7, NAME.as_bytes()).unwrap_err(),
        Error::Malformed
    );
}

#[test]
fn error_codes_map_to_errors() {
    let nx = dns_response(7, 0x8183, NAME, &[]);
    assert_eq!(
        dns::parse_response(&nx, 7, NAME.as_bytes()).unwrap_err(),
        Error::NxDomain
    );
    for rc in [1u16, 2, 4, 5] {
        let r = dns_response(7, 0x8180 | rc, NAME, &[]);
        assert_eq!(
            dns::parse_response(&r, 7, NAME.as_bytes()).unwrap_err(),
            Error::ServerFailure(rc as u8)
        );
    }
    let tc = dns_response(7, 0x8380, NAME, &[]);
    assert_eq!(
        dns::parse_response(&tc, 7, NAME.as_bytes()).unwrap_err(),
        Error::DnsTruncated
    );
    let none = dns_response(7, OK, NAME, &[]);
    assert_eq!(
        dns::parse_response(&none, 7, NAME.as_bytes()).unwrap_err(),
        Error::NoAddress
    );
}

#[test]
fn header_and_question_must_match() {
    let good = dns_response(7, OK, NAME, &[(PTR_Q, 1, a([1, 1, 1, 1]))]);
    let q = NAME.as_bytes();
    assert!(dns::parse_response(&good, 7, q).is_ok());
    assert_eq!(
        dns::parse_response(&good, 8, q).unwrap_err(),
        Error::Malformed,
        "id"
    );
    assert_eq!(
        dns::parse_response(&good[..11], 7, q).unwrap_err(),
        Error::Truncated
    );
    let mut p = good.clone();
    p[2] = 0x01; // QR = 0: a query, not a response
    assert_eq!(dns::parse_response(&p, 7, q).unwrap_err(), Error::Malformed);
    let mut p = good.clone();
    p[2] |= 0x08; // opcode != 0
    assert_eq!(dns::parse_response(&p, 7, q).unwrap_err(), Error::Malformed);
    let mut p = good.clone();
    p[5] = 0; // qdcount 0
    assert_eq!(dns::parse_response(&p, 7, q).unwrap_err(), Error::Malformed);
    let mut p = good.clone();
    p[5] = 2;
    assert_eq!(dns::parse_response(&p, 7, q).unwrap_err(), Error::Malformed);
    // question for another name / type / class
    assert_eq!(
        dns::parse_response(&good, 7, b"example.org").unwrap_err(),
        Error::Malformed
    );
    let mut p = good.clone();
    p[12 + 13 + 1] = 28; // QTYPE AAAA
    assert_eq!(dns::parse_response(&p, 7, q).unwrap_err(), Error::Malformed);
    let mut p = good.clone();
    p[12 + 13 + 3] = 3; // QCLASS CH
    assert_eq!(dns::parse_response(&p, 7, q).unwrap_err(), Error::Malformed);
    // too many answers claimed
    let mut p = good.clone();
    p[7] = 33;
    assert_eq!(dns::parse_response(&p, 7, q).unwrap_err(), Error::BadLength);
    // bad query name passed by the caller
    assert_eq!(
        dns::parse_response(&good, 7, b"a..b").unwrap_err(),
        Error::BadName
    );
}

#[test]
fn truncation_anywhere_is_an_error_never_a_panic() {
    let good = dns_response(7, OK, NAME, &[(PTR_Q, 1, a([1, 1, 1, 1]))]);
    for n in 0..good.len() {
        assert!(
            dns::parse_response(&good[..n], 7, NAME.as_bytes()).is_err(),
            "prefix {n}"
        );
    }
}

#[test]
fn rdata_checks() {
    // A record with rdlength 3
    let r = dns_response(7, OK, NAME, &[(PTR_Q, 1, vec![1, 2, 3])]);
    assert_eq!(
        dns::parse_response(&r, 7, NAME.as_bytes()).unwrap_err(),
        Error::BadLength
    );
    // rdlength longer than the message
    let mut r = dns_response(7, OK, NAME, &[(PTR_Q, 1, vec![1, 2, 3, 4])]);
    let n = r.len();
    r[n - 5] = 0xff;
    assert_eq!(
        dns::parse_response(&r, 7, NAME.as_bytes()).unwrap_err(),
        Error::Truncated
    );
}

#[test]
fn compression_pointers_are_safe() {
    let q = NAME.as_bytes();
    // pointer to itself, forward pointer, pointer past the end, reserved label types
    for ptr in [
        &[0xc0u8, 12 + 13 + 4][..],
        &[0xc0, 0xff][..],
        &[0x40, 1][..],
        &[0x80, 1][..],
    ] {
        let mut r = dns_response(7, OK, NAME, &[(ptr, 1, a([1, 1, 1, 1]))]);
        r[7] = 1;
        let e = dns::parse_response(&r, 7, q).unwrap_err();
        assert!(
            matches!(e, Error::Malformed | Error::Truncated),
            "{ptr:?}: {e:?}"
        );
    }
}

#[test]
fn over_long_decoded_name_is_rejected() {
    // answer owner name made of many 63-byte labels through a long chain of labels
    let mut owner = Vec::new();
    for _ in 0..5 {
        owner.push(63);
        owner.extend(std::iter::repeat_n(b'a', 63));
    }
    owner.push(0);
    let r = dns_response(7, OK, NAME, &[(&owner, 1, a([1, 1, 1, 1]))]);
    assert_eq!(
        dns::parse_response(&r, 7, NAME.as_bytes()).unwrap_err(),
        Error::BadName
    );
}

// ---- resolver ----

fn query_id(r: &mut Resolver, now: u64) -> Option<(Vec<u8>, u16)> {
    let mut b = [0u8; 300];
    let n = r.poll(now, &mut b).unwrap()?;
    Some((b[..n].to_vec(), u16::from_be_bytes([b[0], b[1]])))
}

#[test]
fn resolver_sends_retries_and_times_out() {
    let mut r = Resolver::new(5);
    assert!(!r.is_active());
    r.start(NAME.as_bytes(), 0).unwrap();
    assert_eq!(r.start(b"other.com", 0).unwrap_err(), Error::Busy);
    let (_, id) = query_id(&mut r, 0).unwrap();
    assert_eq!(query_id(&mut r, 999), None);
    let (_, id2) = query_id(&mut r, 1000).unwrap();
    assert_eq!(id, id2, "same transaction on retransmit");
    assert!(query_id(&mut r, 3000).is_some());
    // third attempt was the last: after its timeout (4 s) the query fails
    let mut b = [0u8; 300];
    assert_eq!(r.poll(6999, &mut b).unwrap(), None);
    assert_eq!(r.poll(7000, &mut b).unwrap_err(), Error::Timeout);
    assert!(!r.is_active());
    // and a new query can start
    r.start(NAME.as_bytes(), 7000).unwrap();
    assert_ne!(r.src_port(), 0);
    assert!((49152..=65535).contains(&r.src_port()));
}

#[test]
fn resolver_ignores_wrong_ids_and_ends_on_the_real_answer() {
    let mut r = Resolver::new(9);
    r.start(NAME.as_bytes(), 0).unwrap();
    let (_, id) = query_id(&mut r, 0).unwrap();
    let wrong = dns_response(id ^ 1, OK, NAME, &[(PTR_Q, 1, a([6, 6, 6, 6]))]);
    assert!(r.handle(&wrong).is_none());
    assert!(r.handle(&[1]).is_none(), "shorter than the id");
    assert!(
        r.is_active(),
        "a spoof with the wrong id does not end the query"
    );
    let right = dns_response(id, OK, NAME, &[(PTR_Q, 1, a([7, 7, 7, 7]))]);
    assert_eq!(r.handle(&right).unwrap().unwrap().addr, [7, 7, 7, 7]);
    assert!(!r.is_active());
    assert!(r.handle(&right).is_none(), "a second copy is ignored");
}

#[test]
fn resolver_reports_nxdomain() {
    let mut r = Resolver::new(9);
    r.start(NAME.as_bytes(), 0).unwrap();
    let (_, id) = query_id(&mut r, 0).unwrap();
    let nx = dns_response(id, 0x8183, NAME, &[]);
    assert_eq!(r.handle(&nx).unwrap().unwrap_err(), Error::NxDomain);
}

#[test]
fn resolver_rejects_bad_names_at_start() {
    let mut r = Resolver::new(1);
    assert_eq!(r.start(b"", 0).unwrap_err(), Error::BadName);
    assert!(!r.is_active());
}
