//! The kernel's entropy pool for user programs: no seed, no bytes; bounded requests; distinct output.
use net::rng::{EntropyError, EntropyPool, MAX_REQUEST};

fn seed(b: u8) -> [u8; 32] {
    core::array::from_fn(|i| (i as u8).wrapping_mul(7).wrapping_add(b))
}

#[test]
fn unseeded_pool_refuses_and_writes_nothing() {
    let mut p = EntropyPool::unseeded();
    assert!(!p.is_seeded());
    let mut out = [0xAAu8; 16];
    assert_eq!(p.fill(&mut out), Err(EntropyError::NoSource));
    assert_eq!(out, [0xAA; 16]);
}

#[test]
fn unhealthy_seeds_are_refused_and_leave_the_pool_empty() {
    let mut p = EntropyPool::unseeded();
    assert_eq!(p.seed([0; 32]), Err(EntropyError::UnhealthySeed));
    assert_eq!(p.seed([7; 32]), Err(EntropyError::UnhealthySeed));
    assert!(!p.is_seeded());
    let mut out = [0u8; 4];
    assert_eq!(p.fill(&mut out), Err(EntropyError::NoSource));
}

#[test]
fn request_length_is_bounded_and_output_does_not_repeat() {
    let mut p = EntropyPool::unseeded();
    p.seed(seed(1)).unwrap();
    assert!(p.is_seeded());
    assert_eq!(p.fill(&mut []), Err(EntropyError::BadLength));
    let mut big = [0u8; MAX_REQUEST + 1];
    assert_eq!(p.fill(&mut big), Err(EntropyError::BadLength));
    let mut a = [0u8; MAX_REQUEST];
    let mut b = [0u8; MAX_REQUEST];
    p.fill(&mut a).unwrap();
    p.fill(&mut b).unwrap();
    assert_ne!(a, b);
    assert_ne!(a, [0; MAX_REQUEST]);
}

#[test]
fn same_seed_same_stream_and_a_second_seed_does_not_replace_the_first() {
    let mut p = EntropyPool::unseeded();
    let mut q = EntropyPool::unseeded();
    p.seed(seed(1)).unwrap();
    q.seed(seed(1)).unwrap();
    q.seed(seed(2)).unwrap(); // ignored: the pool keeps its first seed
    let (mut a, mut b) = ([0u8; 40], [0u8; 40]);
    p.fill(&mut a).unwrap();
    q.fill(&mut b).unwrap();
    assert_eq!(a, b);
    let mut r = EntropyPool::unseeded();
    r.seed(seed(2)).unwrap();
    let mut c = [0u8; 40];
    r.fill(&mut c).unwrap();
    assert_ne!(a, c);
}
