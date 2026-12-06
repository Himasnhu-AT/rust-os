//! ARP cache limits: timeout, retry budget, negative caching, capacity and eviction.
use net::Error;
use net::arp::{self, Cache, Due, Lookup};

const M1: [u8; 6] = [2, 0, 0, 0, 0, 1];
const M2: [u8; 6] = [2, 0, 0, 0, 0, 2];
fn ip(n: u8) -> [u8; 4] {
    [10, 0, 0, n]
}

#[test]
fn miss_creates_pending_then_request_then_hit() {
    let mut c = Cache::new();
    assert_eq!(c.lookup(ip(1), 0).unwrap(), Lookup::Pending);
    assert_eq!(c.poll(0), Some(Due::Request(ip(1))));
    assert_eq!(c.poll(0), None, "one request per retry interval");
    c.learn(ip(1), M1, 10, false);
    assert_eq!(c.lookup(ip(1), 10).unwrap(), Lookup::Hit(M1));
    assert_eq!(c.poll(10_000), None, "nothing outstanding after resolution");
}

#[test]
fn entry_expires_after_ttl() {
    let mut c = Cache::new();
    c.learn(ip(1), M1, 100, true);
    assert_eq!(
        c.lookup(ip(1), 100 + arp::TTL_MS - 1).unwrap(),
        Lookup::Hit(M1)
    );
    assert_eq!(
        c.lookup(ip(1), 100 + arp::TTL_MS).unwrap(),
        Lookup::Pending,
        "expired: asks again"
    );
}

#[test]
fn requests_are_spaced_and_limited_then_failure_is_remembered() {
    let mut c = Cache::new();
    c.lookup(ip(1), 0).unwrap();
    let mut t = 0;
    for _ in 0..arp::MAX_REQUESTS {
        assert_eq!(c.poll(t), Some(Due::Request(ip(1))));
        assert_eq!(c.poll(t + arp::RETRY_MS - 1), None);
        t += arp::RETRY_MS;
    }
    assert_eq!(c.poll(t), Some(Due::GaveUp(ip(1))));
    assert_eq!(c.poll(t), None);
    // while failed, lookups say so and no new requests go out
    assert_eq!(c.lookup(ip(1), t + 1).unwrap(), Lookup::Failed);
    assert_eq!(c.poll(t + 1000), None);
    // after the negative-cache time the address may be tried again
    assert_eq!(c.lookup(ip(1), t + arp::FAIL_MS).unwrap(), Lookup::Pending);
    assert_eq!(c.poll(t + arp::FAIL_MS), Some(Due::Request(ip(1))));
}

#[test]
fn late_reply_resolves_a_failed_entry() {
    let mut c = Cache::new();
    c.lookup(ip(1), 0).unwrap();
    for _ in 0..4 {
        c.poll(10_000);
    }
    c.learn(ip(1), M1, 10_001, false);
    assert_eq!(c.lookup(ip(1), 10_002).unwrap(), Lookup::Hit(M1));
}

#[test]
fn unsolicited_entries_are_not_created_without_permission() {
    let mut c = Cache::new();
    c.learn(ip(9), M2, 0, false);
    assert!(
        c.is_empty(),
        "an unsolicited reply must not create an entry"
    );
    c.learn(ip(9), M2, 0, true);
    assert_eq!(c.len(), 1);
    // an update of an existing entry never needs permission
    c.learn(ip(9), M1, 1, false);
    assert_eq!(c.lookup(ip(9), 1).unwrap(), Lookup::Hit(M1));
}

#[test]
fn full_cache_evicts_resolved_entry_closest_to_expiry() {
    let mut c = Cache::new();
    for i in 0..arp::CACHE_SIZE as u8 {
        c.learn(ip(i + 1), M1, u64::from(i) * 10, true);
    }
    assert_eq!(c.len(), arp::CACHE_SIZE);
    // a ninth address evicts the oldest (ip 1), the rest survive
    c.learn(ip(100), M2, 1000, true);
    assert_eq!(c.len(), arp::CACHE_SIZE);
    assert_eq!(c.lookup(ip(100), 1000).unwrap(), Lookup::Hit(M2));
    assert_eq!(c.lookup(ip(2), 1000).unwrap(), Lookup::Hit(M1));
}

#[test]
fn cache_full_of_unresolved_entries_refuses_instead_of_evicting() {
    let mut c = Cache::new();
    for i in 0..arp::CACHE_SIZE as u8 {
        assert_eq!(c.lookup(ip(i + 1), 0).unwrap(), Lookup::Pending);
    }
    assert_eq!(c.lookup(ip(200), 0).unwrap_err(), Error::CacheFull);
    // creating via a peer's request is silently skipped, existing pending entries are kept
    c.learn(ip(201), M1, 0, true);
    assert_eq!(c.len(), arp::CACHE_SIZE);
    assert_eq!(c.lookup(ip(1), 0).unwrap(), Lookup::Pending);
}

#[test]
fn flood_of_forged_requests_cannot_evict_a_pending_gateway_lookup() {
    let mut c = Cache::new();
    assert_eq!(c.lookup(ip(1), 0).unwrap(), Lookup::Pending);
    for i in 0..200u8 {
        c.learn(ip(50 + i % 100), M2, u64::from(i), true);
    }
    assert!(c.len() <= arp::CACHE_SIZE);
    c.learn(ip(1), M1, 300, false);
    assert_eq!(c.lookup(ip(1), 300).unwrap(), Lookup::Hit(M1));
}

#[test]
fn clear_forgets_everything() {
    let mut c = Cache::new();
    c.learn(ip(1), M1, 0, true);
    c.clear();
    assert!(c.is_empty());
}
