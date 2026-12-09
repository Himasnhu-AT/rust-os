use sandbox::Class;
use sandbox::quota::*;

#[test]
fn charge_stops_exactly_at_the_limit() {
    let m = Meter::new(10);
    assert_eq!(m.charge(4, 10_000, true), Ok(()));
    assert_eq!(m.charge(6, 10_000, true), Ok(()));
    assert_eq!(m.used(), 10);
    assert_eq!(m.charge(1, 10_000, true), Err(Refused::JobLimit));
    assert_eq!(m.used(), 10, "a refused charge takes nothing");
    m.credit(10);
    assert_eq!(m.used(), 0);
    assert_eq!(m.charge(11, 10_000, true), Err(Refused::JobLimit));
    assert_eq!(m.charge(usize::MAX, 10_000, false), Err(Refused::JobLimit));
}

#[test]
fn unprivileged_jobs_leave_the_frame_reserve() {
    let m = Meter::new(1000);
    assert_eq!(m.charge(1, FRAME_RESERVE + 1, true), Ok(()));
    assert_eq!(m.charge(1, FRAME_RESERVE, true), Err(Refused::FrameReserve));
    assert_eq!(m.charge(1, 0, true), Err(Refused::FrameReserve));
    // a system job is not held back by the reserve
    assert_eq!(m.charge(1, 1, false), Ok(()));
    assert_eq!(m.used(), 2);
}

#[test]
#[should_panic(expected = "quota credit")]
fn crediting_more_than_charged_is_a_bug() {
    let m = Meter::new(10);
    m.charge(1, 10_000, false).unwrap();
    m.credit(2);
}

#[test]
fn every_class_has_a_finite_nonzero_limit() {
    for c in [Class::Helper, Class::App, Class::Session, Class::System] {
        let l = page_limit(c);
        assert!(l > 0 && l < 1 << 20, "{c:?}");
    }
    assert!(page_limit(Class::Session) < page_limit(Class::System));
}

#[test]
fn concurrent_charges_never_exceed_the_limit() {
    let m = std::sync::Arc::new(Meter::new(100));
    let ok = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let hs: Vec<_> = (0..8)
        .map(|_| {
            let (m, ok) = (m.clone(), ok.clone());
            std::thread::spawn(move || {
                for _ in 0..50 {
                    if m.charge(1, 10_000, true).is_ok() {
                        ok.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    assert_eq!(ok.load(std::sync::atomic::Ordering::Relaxed), 100);
    assert_eq!(m.used(), 100);
}

#[test]
fn a_charge_returns_its_pages_when_dropped() {
    let m = std::sync::Arc::new(Meter::new(10));
    {
        let c = Charge::new(m.clone(), 6, 10_000, true).unwrap();
        assert_eq!((c.pages(), m.used()), (6, 6));
        assert!(Charge::new(m.clone(), 5, 10_000, true).is_err());
        let d = Charge::new(m.clone(), 4, 10_000, true).unwrap();
        assert_eq!(m.used(), 10);
        drop(d);
        assert_eq!(m.used(), 6);
    }
    assert_eq!(m.used(), 0);
}
